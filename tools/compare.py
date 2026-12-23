"""Run matched CLI and resident MCP trials against two local SpanPaw executables."""
from __future__ import annotations

import argparse
import base64
from contextlib import contextmanager
import json
import math
import os
from pathlib import Path
import random
import shutil
import statistics
import subprocess
import tempfile

from benchmark import LAST, LINE, MIB, cli, fixture, peak_working_set, timed

REPORT = Path(__file__).resolve().parents[1] / "examples/bench-v0.1.0.jsonl"


def compare(case, calls, runs, rng, expected_items=None, *, check=None):
    """Warm both paths, then alternate which one goes first. Compare the entire payload."""
    expected = None
    timings, peaks = [[], []], [[], []]
    order = [0, 1]
    rng.shuffle(order)
    for i in range(-1, runs):
        order.reverse()
        for k in order:
            payload, elapsed, peak = timed(calls[k])
            if i == -1 and expected is None:
                valid = (check(payload) if check else
                         payload["state"] == "done" and payload["next"] is None
                         and payload["items"] == expected_items)
                if not valid:
                    raise ValueError((case, str(payload)[:512]))
                expected = payload
            if payload != expected:
                raise ValueError((case, k, str(payload)[:512], str(expected)[:512]))
            if i >= 0:
                timings[k].append(elapsed)
                if peak is not None:
                    peaks[k].append(peak)
    row = {"case": case, "runs": runs}
    for k, key in enumerate(("before", "after")):
        samples = sorted(timings[k])
        row[key + "_ms"] = round(statistics.median(samples), 4)
        row[key + "_p95_ms"] = round(samples[math.ceil(.95 * runs) - 1], 4)
        if peaks[k]:
            row[key + "_peak_mib"] = round(max(peaks[k]) / MIB, 3)
    row["speedup"] = round(row["before_ms"] / row["after_ms"], 2)
    print(json.dumps(row), flush=True)
    return row, timings


@contextmanager
def server(exe, root, *, frames=False):
    """Optionally expose complete tool frames, including expected error responses."""
    with subprocess.Popen([exe, "mcp", "--root", root], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p:
        seq = 0

        def rpc(method, params, notify=False):
            nonlocal seq
            seq += 1
            message = dict(jsonrpc="2.0", method=method, params=params)
            if not notify:
                message["id"] = seq
            p.stdin.write(json.dumps(message).encode() + b"\n")
            p.stdin.flush()
            if not notify:
                frame = p.stdout.readline()
                reply = json.loads(frame)
                if reply["id"] != seq:
                    raise ValueError(reply)
                return frame if frames else reply["result"]

        def invoke(name, args):
            reply = rpc("tools/call", {"name": name, "arguments": args})
            if frames:
                return reply
            if reply["isError"]:
                raise ValueError(reply)
            return reply["structuredContent"], peak_working_set(p)

        try:
            rpc("initialize", dict(protocolVersion="2025-11-25", capabilities={},
                clientInfo=dict(name="compare", version="1")))
            rpc("notifications/initialized", {}, notify=True)
            yield invoke
        finally:
            p.stdin.close()
            if p.wait(timeout=10):
                raise RuntimeError("MCP process failed")


def run(args, root):
    rng = random.Random(300)
    exes = [args.before.resolve(strict=True), args.after.resolve(strict=True)]
    name = "bench-final.jsonl"
    shutil.copyfile(REPORT, root / name)
    fields = ["case", "p95_ms", "max_peak_mib"]
    where = "size_mib = 2048"
    selection = ["query", name, "--where", where, "--select", ",".join(fields), "--max-bytes", "480"]
    request = dict(resource=name, where=[where], select=fields, max_bytes=480)
    actual = (root / name).read_text(encoding="utf-16").splitlines()
    wanted = [{"at": {"row": n}, "value": {f: row[f] for f in fields}}
              for n, row in enumerate(map(json.loads, actual), 1) if row.get("size_mib") == 2048]
    if len(wanted) != 3:
        raise ValueError("Unexpected report fixture")

    def commands(case, command, items):
        calls = [lambda exe=exe: cli(exe, root, command) for exe in exes]
        compare(case, calls, args.runs, rng, items)

    commands("cli_bytes", selection, wanted)
    commands("cli_tokens", selection + ["--max-tokens", "180"], wanted)
    with server(exes[0], root) as a, server(exes[1], root) as b:
        def resident(label, tool, options, items):
            compare(label, [lambda: a(tool, options), lambda: b(tool, options)], args.runs, rng, items)

        for label, options in [("mcp_bytes", request), ("mcp_tokens", dict(request, max_tokens=180))]:
            resident(label, "io_query", options, wanted)

        for label, line, rows, cap in [
            ("repeat", "a" * 65536, 1, 9000),
            ("mixed", "你好🧩拼接 数据 project:build:12345 ok", 500, 15000),
        ]:
            path = root / f"{label}.log"
            path.write_bytes((line + "\n").encode() * rows)
            options = dict(resource=path.name, max_tokens=cap, max_bytes=100000, limit=500)
            items = [{"at": {"line": n}, "value": line} for n in range(1, rows + 1)]
            resident("mcp_" + label, "io_read", options, items)

        binary = random.Random(1152).randbytes(32768)
        (root / "binary.bin").write_bytes(binary)
        options = dict(resource="binary.bin", max_tokens=34000, max_bytes=100000)
        resident("mcp_binary", "io_read", options, [{
            "at": {"start": 0, "end": len(binary)}, "data_b64": base64.b64encode(binary).decode("ascii")
        }])

    if args.mixed_mib:
        line = "2026-12-22T12:32:25.090Z  INFO 连接池已建立，正在等待任务 🔧 状态=成功，持续时间 1.23ms\n"
        hit = "关键步骤失败 💭 最终"
        for codec in ["utf-8", "utf-16le", "utf-16be"]:
            path = root / "mixed.log"
            record = line.encode(codec)
            rows = args.mixed_mib * MIB // len(record)
            with path.open("wb") as log:
                if codec.startswith("utf-16"):
                    log.write("\ufeff".encode(codec))
                batch = record * 4096
                for _ in range(rows // 4096):
                    log.write(batch)
                log.write(record * (rows % 4096))
                log.write((hit + "\n").encode(codec))
            result = [{"at": {"line": rows + 1}, "value": hit}]
            commands(f"mixed_{codec}_{args.mixed_mib}",
                     ["search", path.name, "--contains", "步骤失败"], result)

    for size in args.sizes:
        log = root / "build.log"
        fixture(log, size)
        count = size * MIB // len(LINE)
        first = [{"at": {"line": n}, "value": LINE[:-1].decode()} for n in range(1, 21)]
        last = [{"at": {"line": count}, "value": LAST[:-1].decode()}]
        commands(f"head_{size}", ["read", log.name, "--lines", "1-20"], first)
        commands(f"line_{size}", ["read", log.name, "--lines", str(count)], last)
        commands(f"last_{size}", ["search", log.name, "--contains", "FINAL_MARKER"], last)
        commands(f"missing_{size}", ["search", log.name, "--contains", "NEVER_FOUND"], [])
        log.unlink()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--runs", type=int, default=30)
    parser.add_argument("--sizes", type=int, nargs="*", default=[200, 2048], help="Log sizes in MiB")
    parser.add_argument("--mixed-mib", type=int, default=20, help="Approximate multilingual log size, 0 to skip")
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    opts = parser.parse_args()
    if opts.runs < 1 or opts.mixed_mib < 0 or any(n < 1 for n in opts.sizes):
        parser.error("Runs and sizes must be positive.")
    with tempfile.TemporaryDirectory(prefix="spanpaw-compare-", dir=opts.temp_dir) as folder:
        run(opts, Path(folder))
