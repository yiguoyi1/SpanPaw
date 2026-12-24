"""Measure a small config read submitted with a longer exact log count.

Both requests are ready before either response is read. Use JSON-RPC ids to
correlate them. Python's resident worker returns only the requested values.
The optional rg baseline launches one ripgrep process per log scan. No model,
network, writes to user files or guessed per-inference costs are involved.
"""
import argparse
import contextlib
import hashlib
import inspect
import json
import os
from pathlib import Path
import platform
import random
import shutil
import subprocess
import sys
import tempfile
import time

from compare_pipelines import Server, encode, summary


def python_peer():
    import json
    import subprocess
    import sys
    import threading
    from concurrent.futures import ThreadPoolExecutor

    emit = threading.Lock()

    def reply(msg, result):
        with emit:
            print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result},
                             separators=(",", ":"), ensure_ascii=False), flush=True)

    def count(msg):
        args = msg["params"]["arguments"]
        if len(sys.argv) > 1:
            cmd = [sys.argv[1], "--no-config", "--color", "never", "--text", "--include-zero",
                   "--no-filename", "-F", "-c", args["contains"], args["resource"]]
            value = int(subprocess.check_output(cmd, timeout=60))
        else:
            needle = args["contains"].encode()
            with open(args["resource"], "rb") as file:
                value = sum(needle in line for line in file)
        reply(msg, {"structuredContent": {"count": value}})

    def safe_count(msg):
        try:
            count(msg)
        except Exception:
            reply(msg, {"isError": True})

    with ThreadPoolExecutor(max_workers=1) as worker:
        for wire in sys.stdin.buffer:
            msg = json.loads(wire)
            if "id" not in msg:
                continue
            if msg["method"] != "tools/call":
                reply(msg, {})
            elif msg["params"]["name"] == "io_search":
                worker.submit(safe_count, msg)
            else:
                with open(msg["params"]["arguments"]["resource"], "rb") as file:
                    value = file.read().decode("utf8")
                args = msg["params"]["arguments"]
                data = ({"items": value.splitlines()[:3], "first_line": 1}
                        if args.get("packed") else {"text": value})
                reply(msg, {"structuredContent": data})


class Peer(Server):
    def __init__(self, command, root):
        self.child = subprocess.Popen(command, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.seq = 0

    def pair(self, expected_count, config, packed=False):
        def call(index, name, args):
            return encode({"jsonrpc": "2.0", "id": index, "method": "tools/call",
                           "params": {"name": name, "arguments": args}}) + b"\n"

        self.seq += 2
        scan, read = self.seq - 1, self.seq
        raw = call(scan, "io_search", {"resource": "events.log", "contains": "ERROR",
                                       "count": True, "compact": True})
        view = {"lines": "1-3", "packed": True} if packed else {"full": True}
        raw += call(read, "io_read", {"resource": "config.txt", "compact": True, **view})
        replies = {}
        start = time.perf_counter_ns()
        self.child.stdin.write(raw)
        self.child.stdin.flush()
        for _ in range(2):
            frame = json.loads(self.child.stdout.readline())
            elapsed = (time.perf_counter_ns() - start) / 1e6
            assert frame["id"] not in replies and not frame["result"].get("isError"), frame
            replies[frame["id"]] = (elapsed, frame["result"]["structuredContent"])
        assert set(replies) == {read, scan}
        read_ms, data = replies[read]
        scan_ms, count = replies[scan]
        if packed:
            assert data["first_line"] == 1 and data["items"] == config.decode("utf8").splitlines()
        else:
            assert data["text"].encode() == config
        assert count["count"] == expected_count
        if "state" in count:
            assert data["state"] == count["state"] == "done" and count["exact"] is True
            assert data["version"] and count["version"]
        return {"config_ms": read_ms, "scan_ms": scan_ms, "total_ms": max(read_ms, scan_ms)}


def run(opts, root):
    plain = b"INFO service=store".ljust(254, b"x") + b"\r\n"
    hit = b"ERROR twice ERROR".ljust(254, b"y") + b"\r\n"
    chunk = (hit + plain * 15) * 256
    assert len(chunk) == 1024**2
    with (root / "events.log").open("wb") as out:
        for _ in range(opts.mib):
            out.write(chunk)
    config = "region=上海\r\nmode=read-only\r\n".encode().ljust(1022, b" ") + b"\r\n"
    (root / "config.txt").write_bytes(config)
    expected = 256 * opts.mib
    mcp = [opts.exe, "mcp", "--root", ".", "--tools", "search,read", "--structured-only"]
    code = inspect.getsource(python_peer) + "\npython_peer()"
    python = [sys.executable, "-B", "-I", "-S", "-X", "utf8", "-c", code]
    commands = {"spanpaw_serial": mcp, "spanpaw_parallel": [*mcp, "--parallel-reads"],
                "python_thread": python}
    if opts.rg:
        commands["python_rg"] = [*python, opts.rg]
    samples = {k: [] for k in commands}
    rng = random.Random(710)
    with contextlib.ExitStack() as stack:
        peers = {k: stack.enter_context(Peer(cmd, root)) for k, cmd in commands.items()}
        for rep in range(-opts.warm, opts.rounds):
            for key in rng.sample(list(peers), len(peers)):
                measured = peers[key].pair(expected, config, opts.packed_lines)
                if rep >= 0:
                    samples[key].append(measured)
    groups = {k: {field: summary([s[field] for s in series]) for field in series[0]}
              for k, series in samples.items()}
    for key, series in samples.items():
        groups[key]["config_first"] = sum(s["config_ms"] < s["scan_ms"] for s in series)
    return {"log_mib": opts.mib, "lines": opts.mib * 4096, "matching_lines": expected,
            "config_bytes": len(config), "config_sha256": hashlib.sha256(config).hexdigest(),
            "view": "packed_lines" if opts.packed_lines else "full", "groups": groups}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--mib", type=int, default=128)
    parser.add_argument("--rounds", type=int, default=21)
    parser.add_argument("--warm", type=int, default=3)
    parser.add_argument("--rg")
    parser.add_argument("--packed-lines", action="store_true", help="Read lines 1-3 with packed and compact")
    parser.add_argument("--output", type=Path)
    opts = parser.parse_args()
    if not __debug__ or not 1 <= opts.mib <= 1024 or opts.rounds < 1 or opts.warm < 0:
        parser.error("Use assertions, 1..1024 MiB, positive rounds and nonnegative warmups")
    opts.exe = opts.exe.resolve(strict=True)
    if opts.rg:
        path = shutil.which(opts.rg)
        if not path:
            parser.error("ripgrep executable missing")
        opts.rg = str(Path(path).resolve(strict=True))
    versions = {"platform": platform.system() + "-" + platform.machine(), "python": platform.python_version()}
    for name, exe in (("exe", opts.exe), ("rg", opts.rg)):
        if exe:
            versions[name] = subprocess.check_output([exe, "--version"]).decode().splitlines()[0]
    with tempfile.TemporaryDirectory(prefix="spanpaw-overlap-", dir=opts.temp_dir) as tmp:
        data = run(opts, Path(tmp))
    report = {"versions": versions, "sha256": hashlib.sha256(opts.exe.read_bytes()).hexdigest(),
              "warmups": opts.warm, "rounds": opts.rounds, **data}
    text = json.dumps(report, ensure_ascii=False, indent=2) + "\n"
    if opts.output:
        opts.output.write_bytes(text.encode("utf8"))
    else:
        print(text, end="")


if __name__ == "__main__":
    main()
