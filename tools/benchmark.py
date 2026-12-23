"""Repeatable hot-cache CLI and local MCP measurements. Uses only the Python standard library."""
from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time

MIB = 1 << 20
BLOCK = 1 << 16
LINE = b"INFO task=build stage=compile status=ok".ljust(127) + b"\n"
LAST = b"ERROR FINAL_MARKER".ljust(127) + b"\n"


def peak_working_set(process):
    if os.name != "nt":
        return None

    class Counters(ctypes.Structure):
        _fields_ = [("cb", ctypes.c_uint32), ("faults", ctypes.c_uint32)] + [
            (field, ctypes.c_size_t)
            for field in ("peak", "current", "p1", "p2", "p3", "p4", "p5", "p6")
        ]

    memory = Counters()
    memory.cb = ctypes.sizeof(memory)
    success = ctypes.windll.psapi.GetProcessMemoryInfo(
        ctypes.c_void_p(int(process._handle)), ctypes.byref(memory), memory.cb
    )
    if not success:
        raise ctypes.WinError()
    return memory.peak


def timed(action):
    start = time.perf_counter_ns()
    result, memory = action()
    ms = (time.perf_counter_ns() - start) / 1_000_000
    return result, ms, memory


def measure(label, repeats, action, check, **extra):
    # One unmeasured run to warm the file cache or resident tokenizer.
    value, _ = action()
    assert check(value), value
    times, peaks = [], []
    for _ in range(repeats):
        value, ms, peak = timed(action)
        assert check(value), value
        times.append(ms)
        if peak is not None:
            peaks.append(peak)
    row = dict(case=label, runs=repeats, median_ms=round(statistics.median(times), 3),
               p95_ms=round(sorted(times)[math.ceil(.95 * repeats)-1], 3), **extra)
    if peaks:
        row["max_peak_mib"] = round(max(peaks) / MIB, 3)
    print(json.dumps(row), flush=True)


def fixture(path, mb):
    block = LINE * (MIB // len(LINE))
    with path.open("xb") as f:
        for _ in range(mb - 1):
            f.write(block)
        f.write(block[:-len(LINE)] + LAST)
    assert path.stat().st_size == mb * MIB


def cli(exe, root, args):
    with subprocess.Popen([exe, *args], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
        data, diag = p.communicate(timeout=180)
        if p.returncode:
            raise RuntimeError((p.returncode, data[:512], diag[:512]))
        peak = peak_working_set(p)
    return json.loads(data), peak


def resident(exe, root, name, repeats):
    with subprocess.Popen([exe, "mcp", "--root", root], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p:
        def call(method, params, request_id=2):
            msg = dict(jsonrpc="2.0", method=method, params=params)
            if request_id is not None:
                msg["id"] = request_id
            p.stdin.write(json.dumps(msg).encode()+b"\n")
            p.stdin.flush()
            if request_id is not None:
                return json.loads(p.stdout.readline())["result"]

        call("initialize", dict(protocolVersion="2025-11-25", capabilities={},
             clientInfo=dict(name="benchmark", version="1")), 1)
        call("notifications/initialized", {}, None)
        for cap in (None, 1024):
            args = dict(resource=name, lines="1-20")
            if cap:
                args["max_tokens"] = cap
            def read():
                reply = call("tools/call", dict(name="io_read", arguments=args))
                return reply["structuredContent"], peak_working_set(p)
            measure("mcp_first20", repeats, read, check_head, max_tokens=cap)
        p.stdin.close()
        assert p.wait(timeout=10) == 0


def check_head(v):
    return v["state"] == "done" and len(v["items"]) == 20 and v["items"][19]["at"]["line"] == 20


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").digest()


def transfers(exe, root, source):
    """Single full-size integrity checks. No throughput claim for these one-off copies."""
    expected = digest(source)
    size = source.stat().st_size
    for case in ("file", "stdin", "stdout"):
        dest = root / ("copy-" + case)
        args = [exe, "write", "-" if case == "stdout" else dest.name, "--from",
                "-" if case == "stdin" else source.name]
        if case == "stdout":
            args += ["--receipt"]
        else:
            args += ["--expect-bytes", str(size), "--max-input-bytes", str(size)]
        start = time.perf_counter_ns()
        with subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE if case == "stdin" else None,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
            if case == "stdin":
                with source.open("rb") as stream:
                    shutil.copyfileobj(stream, p.stdin, BLOCK)
                p.stdin.close()
            if case == "stdout":
                checksum = hashlib.file_digest(p.stdout, "sha256").digest()
                receipt = p.stderr.read()
            else:
                receipt = p.stdout.read()
            assert p.wait(timeout=180) == 0, receipt
            peak = peak_working_set(p)
        elapsed_ms = (time.perf_counter_ns()-start)/1_000_000
        assert json.loads(receipt)["bytes_written"] == size
        if case != "stdout":
            checksum = digest(dest)
            dest.unlink()  # Exclusively created inside this run's TemporaryDirectory.
        assert checksum == expected
        print(json.dumps(dict(case=case, verified_bytes=size, ms=round(elapsed_ms, 3),
                              peak_mib=round(peak/MIB, 3) if peak else None)), flush=True)


def run(exe, root, sizes, repeats, copy):
    for mb in sizes:
        path = root / f"log-{mb}.log"
        fixture(path, mb)
        head = ["read", path.name, "--lines", "1-20"]
        measure("cli_first20", repeats, lambda: cli(exe, root, head), check_head,
                size_mib=mb, source_bytes_read=BLOCK)
        def search():
            return cli(exe, root, ["search", path.name, "--contains", "FINAL_MARKER"])
        measure("cli_last", repeats, search,
                lambda v: v["state"]=="done" and v["items"][0]["at"]["line"]==mb*MIB//len(LINE),
                size_mib=mb, source_bytes_read=mb*MIB)
        if mb == max(sizes):
            measure("cli_tokens", repeats, lambda: cli(exe, root, head + ["--max-tokens", "1024"]),
                    check_head, size_mib=mb, max_tokens=1024)
            resident(exe, root, path.name, repeats)
        if copy:
            transfers(exe, root, path)
        path.unlink()
    (root / "records.csv").write_bytes(b"id,latency\n" + b"item,1\n"*9999 + b"match,900\n")
    measure("cli_csv", repeats, lambda: cli(exe, root, ["query","records.csv","--where","latency >= 500"]),
            lambda v: v["items"][0]["at"]["row"] == 10000, records=10000)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--sizes", type=int, nargs="+", default=[20, 200, 2048], help="MiB")
    parser.add_argument("--runs", type=int, default=30)
    parser.add_argument("--transfers", action="store_true", help="Also verify three full transfers per size")
    options = parser.parse_args()
    if min(options.sizes) < 1 or options.runs < 1:
        parser.error("Positive sizes and run count required")
    with tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR")) as folder:
        run(options.executable.resolve(strict=True), Path(folder), options.sizes, options.runs, options.transfers)
