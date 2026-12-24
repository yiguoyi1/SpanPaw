"""Verify ordered multi-file reads and per-file line counts against standard tools.

CLI times include process startup. Resident times include request and response
JSON over stdio. Python only implements the fixture tasks. It returns the same
file names and values without versions, grants or continuation metadata.
Run with Python 3.11+ and an optional path to ripgrep.
"""
from __future__ import annotations

import argparse
import hashlib
import inspect
import json
import os
import platform
import random
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from compare_pipelines import Server, encode, peak_working_set, process_counters, summary


def worker():
    import json
    import sys

    def run(op, files):
        def one(name):
            with open(name, "rb") as file:
                return (file.read().decode("utf8") if op == "io_read" else
                        sum(b"ERROR" in line for line in file))
        return {name: one(name) for name in files}

    def reply(value):
        print(json.dumps(value, ensure_ascii=False, separators=(",", ":")), flush=True)

    if len(sys.argv) > 1:
        reply(run(sys.argv[1], sys.argv[2:]))
        return
    for raw in sys.stdin.buffer:
        msg = json.loads(raw)
        if "id" not in msg:
            continue
        result = {}
        if msg["method"] == "tools/call":
            p = msg["params"]
            result["structuredContent"] = run(p["name"], p["arguments"]["resource"])
        reply({"jsonrpc": "2.0", "id": msg["id"], "result": result})


class Peer(Server):
    def __init__(self, cmd, root):
        self.child = subprocess.Popen(cmd, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.seq = 0


def fixtures(root, small, mib):
    expected = {}
    for i in range(64 if small else 16):
        name = f"sample-{i:02}.txt"
        if small:
            raw = f"file {i:02} 🐾\r\n".encode()
            raw = raw.ljust(1022, b"x") + b"\r\n"
            expected[name] = raw.decode("utf8")
        else:
            row = f"INFO {i:02} ".encode().ljust(254, b"x") + b"\r\n"
            hit = b"ERROR twice ERROR".ljust(254, b"y") + b"\r\n"
            unit = [row] * 256
            # Include a zero-hit file. Count matching lines, not occurrences.
            for j in range(i):
                unit[(j * 37 + i) % 256] = hit
            raw = b"".join(unit) * (mib * 16)
            expected[name] = i * mib * 16
        (root / name).write_bytes(raw)
    return expected


def verify(value, key, expected, small):
    if key.startswith("pipeline"):
        assert value["state"] == "done" and value["committed"] == []
        assert value["completed"] == len(expected)
        rows = value["results"]
        assert len(rows) == len(expected)
        assert all(row["exact"] and row["version"] for row in rows.values())
        value = {name: rows[f"n{i}"]["count"] for i, name in enumerate(expected)}
    elif key.startswith("spanpaw"):
        assert value["state"] == "done" and len(value["items"]) == len(expected)
        rows = value["items"]
        assert [row["resource"] for row in rows] == list(expected)
        assert all(row["state"] == "done" and row["version"] for row in rows)
        assert small or all(row["exact"] for row in rows)
        value = {row["resource"]: row["text" if small else "count"] for row in rows}
    assert value == expected, key


def count_table(raw):
    result = {}
    for line in raw.decode("utf8").splitlines():
        name, n = line.rsplit(":", 1)
        assert name not in result
        result[name] = int(n)
    return result


def measure(opts, root, small):
    expected = fixtures(root, small, opts.mib)
    files = list(expected)
    op = "read" if small else "search"
    extra = {"full": True} if small else {"contains": "ERROR", "count": True}
    args = {"resource": files, "compact": True, "max_bytes": 131072, **extra}
    flags = ["--full"] if small else ["--contains", "ERROR", "--count"]
    script = inspect.getsource(worker) + "\nworker()"
    python = [sys.executable, "-B", "-I", "-S", "-X", "utf8", "-c", script]
    commands = {
        "python_cli": [*python, "io_" + op, *files],
        "spanpaw_cli": [opts.exe, op, *files, "--compact", "--max-bytes", "131072", *flags],
    }
    if not small and opts.rg:
        commands["rg_cli"] = [opts.rg, "--no-config", "--color", "never", "--no-heading",
                              "--text", "--include-zero", "--with-filename", "-F", "-c",
                              "ERROR", *files]
    plan = None
    if not small and opts.pipeline:
        steps = [dict(id=f"n{i}", op=op, resource=name, **extra) for i, name in enumerate(files)]
        plan = {"steps": steps, "return": [s["id"] for s in steps]}
        commands["pipeline_cli"] = [opts.exe, "pipeline", "--stdin"]
    tools = op + ",pipeline" if plan else op
    mcp = [opts.exe, "mcp", "--root", ".", "--tools", tools, "--structured-only"]
    seed = random.Random(147 + len(files))
    with Peer(mcp, root) as sp, Peer(python, root) as py:
        servers = {"spanpaw_mcp": sp, "python_stdio": py}
        if plan:
            servers["pipeline_mcp"] = sp
        packet = encode(plan) if plan else None
        samples = {k: [] for k in [*commands, *servers]}
        for rep in range(-opts.warm, opts.rounds):
            for key in seed.sample(list(samples), len(samples)):
                peer = servers.get(key)
                before = process_counters(peer.child) if peer else None
                t0 = time.perf_counter_ns()
                if peer:
                    child = peer.child
                    _, data = peer.call("pipeline", plan) if key == "pipeline_mcp" else peer.call(op, args)
                else:
                    raw = packet if key == "pipeline_cli" else None
                    child = subprocess.Popen(commands[key], cwd=root, stdout=subprocess.PIPE,
                                             stdin=subprocess.PIPE if raw else None)
                    output, _ = child.communicate(raw)
                    assert child.returncode == 0
                    data = count_table(output) if key == "rg_cli" else json.loads(output)
                elapsed = (time.perf_counter_ns() - t0) / 1e6
                after = process_counters(child)
                verify(data, key, expected, small)
                if rep >= 0:
                    row = {"ms": elapsed}
                    if after:
                        row.update({k: v - (before or {}).get(k, 0) for k, v in after.items()})
                        row["peak_working_set"] = peak_working_set(child)
                    samples[key].append(row)
    groups = {k: {m: summary([item[m] for item in group]) for m in group[0]}
              for k, group in samples.items()}
    return {"op": op, "files": len(files), "bytes_per_file": (root / files[0]).stat().st_size,
            "expected_sha256": hashlib.sha256(encode(expected)).hexdigest(),
            "hits": None if small else sum(expected.values()), "groups": groups}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--mib", type=int, default=4, help="MiB per log file (1..32)")
    parser.add_argument("--rounds", type=int, default=21)
    parser.add_argument("--warm", type=int, default=3)
    parser.add_argument("--rg", help="Optional ripgrep executable")
    parser.add_argument("--pipeline", action="store_true", help="Include one ordered count per log")
    parser.add_argument("--output", type=Path)
    opts = parser.parse_args()
    if not __debug__ or not 1 <= opts.mib <= 32 or opts.rounds < 1 or opts.warm < 0:
        parser.error("Run with assertions, 1..32 MiB, positive rounds and nonnegative warmups")
    opts.exe = opts.exe.resolve(strict=True)
    versions = {"python": platform.python_version(), "platform": platform.system() + "-" + platform.machine()}
    if opts.rg:
        if not (rg := shutil.which(opts.rg)):
            parser.error("Cannot find ripgrep")
        opts.rg = Path(rg).resolve()
    for k, exe in (("exe", opts.exe), ("rg", opts.rg)):
        if exe:
            versions[k] = subprocess.check_output([exe, "--version"]).decode().splitlines()[0]
    cases = []
    for small in (True, False):
        with tempfile.TemporaryDirectory(dir=opts.temp_dir, prefix="spanpaw-batch-") as d:
            cases.append(measure(opts, Path(d).resolve(), small))
    data = json.dumps({"versions": versions, "rounds": opts.rounds,
                       "sha256": hashlib.sha256(opts.exe.read_bytes()).hexdigest(),
                       "warmups": opts.warm, "cases": cases}, indent=2) + "\n"
    if opts.output:
        opts.output.write_bytes(data.encode("utf8"))
    else:
        print(data, end="")


if __name__ == "__main__":
    main()
