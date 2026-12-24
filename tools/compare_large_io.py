"""Compare guarded direct appends and checkpoint reads on independent log samples.

Requires a local v0.9.5+ executable. All data lives in a temporary directory.
No model calls. The Python comparison opens the same path in a warm interpreter.
"""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
from time import perf_counter_ns

from check_edits import structured_session


MIB = 1 << 20
LINE = "2030-01-01 INFO task=789 status=done".ljust(99, ".") + "\n"
DATA = LINE.encode()
BLOCK = b"".join(
    (f"INFO task={i:08d}".encode() + b" sample" * 16)[:127].ljust(127, b".") + b"\n"
    for i in range(8192)
)
DELTA = BLOCK[: 12 * 1024]
assert len(BLOCK) == MIB and len(DATA) == 100


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def metrics(observations):
    return {
        "n": len(observations),
        "p50_ms": round(statistics.median(observations), 4),
        "p95_ms": round(sorted(observations)[math.ceil(0.95 * len(observations)) - 1], 4),
        "samples_ms": observations,
    }


def observed(times, name, run, record):
    t = perf_counter_ns()
    result = run()
    dt = perf_counter_ns() - t
    if record:
        times.setdefault(name, []).append(round(dt / 1_000_000, 6))
    return result


def compare_ranges(path, call, name, size, rounds, shuffle, original, reflink=None):
    """Change ten middle bytes, with the same durable sibling workflow on both sides."""
    length = size * MIB
    offset = length // 2
    index, within = divmod(offset, MIB)
    change = b"0123456789"
    previous = BLOCK[within:within + len(change)]
    assert previous != change and len(previous) == 10
    block = BLOCK[:within] + change + BLOCK[within + len(change):]
    h = hashlib.sha256()
    for i in range(size):
        h.update(block if i == index else BLOCK)
    expected = h.hexdigest()
    sample = {}

    def python_stage():
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
            with path.open("rb") as src:
                for i in range(size):
                    buf = src.read(MIB)
                    if len(buf) != MIB:
                        raise OSError("Short read")
                    if i == index:
                        buf = buf[:within] + change + buf[within + len(change):]
                    out.write(buf)
            out.flush()
            os.fsync(out.fileno())
        os.replace(out.name, path)

    def python_reflink():
        # Explicit Linux baseline. A failed clone must never become a copy sample.
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
            with path.open("rb") as src:
                reflink.ioctl(out.fileno(), reflink.FICLONE, src.fileno())
            out.seek(offset)
            if out.write(change) != len(change):
                raise OSError("Short write")
            out.flush()
            os.fsync(out.fileno())
        os.replace(out.name, path)

    def python_check():
        with path.open("rb") as f:
            f.seek(offset)
            return f.read(10)

    baselines = {"python_staged": python_stage, "python_equal": python_check}
    if reflink is not None:
        baselines["python_reflink"] = python_reflink
    for i in range(-1, rounds):
        order = ["mcp_staged", "python_staged", "mcp_equal", "python_equal"]
        if reflink is not None:
            order.append("python_reflink")
        shuffle.shuffle(order)
        for mode in order:
            same = mode.endswith("equal")
            identity = path.stat().st_ino
            version = call("io_read", {"resource": name, "since": "end"})["version"]
            req = {"resource": name, "bytes": f"{offset}:{offset + 10}",
                   "if_version": version, "text": (previous if same else change).decode()}
            run = (lambda: call("io_edit", req)) if mode.startswith("mcp") else baselines[mode]
            result = observed(sample, mode, run, i >= 0)
            if mode.startswith("mcp"):
                assert result["committed"] == result["changed"] == (not same)
                assert result["bytes_written"] == (0 if same else length)
                assert result["previous_version"] == version
            elif same:
                assert result == previous
            assert (path.stat().st_ino == identity) == same and path.stat().st_size == length
            assert python_check() == (previous if same else change)
            if not same:
                assert digest(path) == expected
                with path.open("r+b", buffering=0) as f:
                    f.seek(offset)
                    assert f.write(previous) == len(previous)
                    os.fsync(f.fileno())
                assert digest(path) == original
            if mode == "mcp_equal":
                assert result["version"] == version
    assert digest(path) == original
    return {k: metrics(v) for k, v in sorted(sample.items())}


def compare(exe, size, repeats, root, edit_rounds, reflink=None):
    name = "out/run.log"
    path = root / name
    base = size * MIB
    if shutil.disk_usage(root).free < base * (2 if edit_rounds else 1) + 256 * MIB:
        raise RuntimeError("Insufficient space for the log and safety margin")
    path.parent.mkdir()
    original = hashlib.sha256()
    with path.open("xb") as f:
        for _ in range(size):
            f.write(BLOCK)
            original.update(BLOCK)
        f.flush()
        os.fsync(f.fileno())
    assert digest(path) == original.hexdigest()
    expected = original.copy()
    expected.update(DATA)
    identity = path.stat().st_ino
    samples = {}
    shuffle = random.Random(9502)

    def append_python():
        with path.open("ab", buffering=0) as f:
            if f.write(DATA) != len(DATA):
                raise OSError("Short write")
            os.fsync(f.fileno())

    def read_python():
        with path.open("rb") as f:
            f.seek(base)
            return f.read()

    def reset():
        with path.open("r+b", buffering=0) as f:
            f.truncate(base)
            os.fsync(f.fileno())

    with structured_session(exe, root, "--write-root", "out", "--allow-edit") as call:
        def anchor():
            return call("io_read", {"resource": name, "since": "end", "max_scan_bytes": 4096})

        for i in range(-2, repeats):
            order = ["python_sync", "mcp_direct", "cli_direct"]
            shuffle.shuffle(order)
            for mode in order:
                # An identical pre-read for every contender avoids charging the
                # first data open after truncate only to a subset of methods.
                mark = observed(samples, "mcp_end", anchor, i >= 0)
                assert mark["start"] == mark["end"] == base and mark["text"] == ""
                version = mark["version"]
                args = {"resource": name, "mode": "append", "strategy": "direct",
                        "text": LINE, "if_version": version}

                def cli():
                    raw = subprocess.check_output(
                        [exe, "write", name, "--mode", "append", "--strategy", "direct",
                         "--text", LINE, "--if-version", version], cwd=root, timeout=30
                    )
                    return json.loads(raw)

                write = {"python_sync": append_python, "cli_direct": cli,
                         "mcp_direct": lambda: call("io_write", args)}
                r = observed(samples, mode, write[mode], i >= 0)
                if mode != "python_sync":
                    assert r["committed"] and r["range_verified"] and r["strategy"] == "direct"
                    assert r["bytes_written"] == 100 and r["previous_version"] == version
                    assert r["previous_bytes"] == base and r["result_bytes"] == base + len(DATA)
                assert path.stat().st_ino == identity and path.stat().st_size == base + len(DATA)
                chunk = call("io_read", {"resource": name, "since": mark["checkpoint"],
                                         "max_scan_bytes": 4096 + len(DATA)})
                assert chunk["text"] == LINE and chunk["state"] == "done"
                assert chunk["start"] == base and chunk["end"] == base + len(DATA)
                if r is not None:
                    assert chunk["version"] == r["version"]
                if i == repeats - 1:
                    assert digest(path) == expected.hexdigest()
                reset()
        assert digest(path) == original.hexdigest()
        old = anchor()
        with path.open("ab", buffering=0) as f:
            if f.write(DELTA) != len(DELTA):
                raise OSError("Short write")
            os.fsync(f.fileno())

        def poll():
            return call("io_read", {"resource": name, "since": old["checkpoint"],
                                    "max_bytes": 32768, "max_scan_bytes": 4096 + len(DELTA)})

        for i in range(-2, repeats):
            order = ["python_seek", "mcp_since"]
            shuffle.shuffle(order)
            for mode in order:
                result = observed(samples, mode, read_python if mode == "python_seek" else poll, i >= 0)
                if mode == "mcp_since":
                    assert result["state"] == "done" and result["start"] == base
                    assert result["end"] == base + len(DELTA)
                    result = result["text"].encode()
                assert result == DELTA
        last = poll()
        idle = call("io_read", {"resource": name, "since": last["checkpoint"],
                                "max_scan_bytes": 4096})
        assert idle["text"] == "" and idle["checkpoint"] == last["checkpoint"]
        reset()
        call("io_read", {"resource": name, "since": last["checkpoint"]}, "STALE_CHECKPOINT")
        assert digest(path) == original.hexdigest()
        result = {"size_mib": size, "results": {k: metrics(v) for k, v in sorted(samples.items())}}
        if edit_rounds:
            result["range_edits"] = compare_ranges(
                path, call, name, size, edit_rounds, shuffle, original.hexdigest(), reflink)
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--mib", type=int, nargs="+", default=[32])
    parser.add_argument("--rounds", type=int, default=21)
    parser.add_argument("--edit-rounds", type=int, default=0,
                        help="Optional ten-byte staged edit rounds. Needs a second full file.")
    parser.add_argument("--reflink", action="store_true",
                        help="Also stage edits with Python FICLONE on a compatible Linux volume.")
    args = parser.parse_args()
    reflink = None
    if args.reflink:
        if not args.edit_rounds or sys.platform != "linux":
            parser.error("--reflink requires Linux and a positive --edit-rounds")
        import fcntl
        if not hasattr(fcntl, "FICLONE"):
            parser.error("--reflink requires Python with fcntl.FICLONE")
        reflink = fcntl
    if any(n <= 0 for n in args.mib) or args.rounds < 1 or args.edit_rounds < 0:
        parser.error("Use positive file sizes and round counts")
    if not __debug__:
        parser.error("Enable Python assertions to validate results")
    exe = args.binary.resolve(strict=True)
    report = {
        "version": subprocess.check_output([exe, "--version"]).decode().strip().split()[1],
        "sha256": digest(exe), "platform": platform.system(), "arch": platform.machine(),
        "python": sys.version.split()[0], "append_bytes": len(DATA), "delta_bytes": len(DELTA),
        "poll_scan_cap": 4096 + len(DELTA), "warmups": 2, "rounds": args.rounds,
        "method": [
            "Local warm file cache. Shuffled contenders, same pre-read. Given version for each append.",
            "All appenders open, append 100 bytes, explicitly sync and close. Python has no guards.",
            "SpanPaw also checks the file version and reads the appended range back.",
            "MCP includes local structured-only stdio and client JSON. CLI includes process startup.",
            "mcp_end times the pre-read before every append. Poll repeatedly reads the same 12 KiB delta.",
            "Python seek knows the previous offset, returns bytes and does not check file continuity.",
            "Size, suffix, stamp and full digest checks separate from timings. No model calls."
        ],
        "cases": [],
    }
    if args.edit_rounds:
        report["edit_rounds"] = args.edit_rounds
        report["method"] += [
            "Separate ten-byte middle edit with one warmup. Same known version pre-read.",
            "Staged edits sync a fresh sibling and replace the original. Python copy uses 1 MiB blocks.",
            "Equal input keeps the original file. Python reads just the ten bytes at a known position.",
            "Byte-for-byte digest and restore checks are outside the timer. No backup or plan."
        ]
    if reflink is not None:
        report["method"].append("Python reflink uses FICLONE, seeks, writes ten bytes, syncs and replaces.")
    for mib in args.mib:
        with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-log-") as d:
            report["cases"].append(compare(exe, mib, args.rounds, Path(d), args.edit_rounds, reflink))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
