"""Verify local delivery of a 1 MiB CSV record with a short CLI or MCP receipt.

The fixture is synthetic and generated in a temporary directory. No source
paths, records, versions or cursors are put in the report. Requires Python
3.10+ and optionally tiktoken for --tokens. No network or model is required
for the default run.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import random
import statistics
import subprocess
import sys
import tempfile
import time

from check_workflow import check
from compare_tasks import COPY, PYTHON

MIB = 1024 * 1024
MARKER = b"SYNTHETIC_PAYLOAD_ONLY"
PREFIX = b'job,status,code,log\r\nfmt,passed,,ok\r\n'
SUFFIX = b'test,skipped,,waiting\r\n'
ANSWER = {"job": "build-cli", "code": "E0308"}
FILTER = ["--from", "jobs.csv", "--where", "status = failed", "--report-fields", "job,code"]
CAP = 160
SEED = 231206


def record():
    """Keep a marker, CRLF, embedded quotes, commas and UTF-8 inside one field."""
    first = b'build-cli,failed,E0308,"' + MARKER + b"\r\n"
    last = b'"\r\n'
    line = 'event 00000, expected ""u64"", got ""String"" | 生成报告失败\r\n'.encode()
    count, gap = divmod(MIB - len(first) - len(last), len(line))
    body = b"".join(line.replace(b"00000", f"{i:05d}".encode()) for i in range(count))
    return first + body + b"." * gap + last


def verify_receipt(receipt):
    check(receipt["state"] == "done" and receipt["committed"] is True, "Not committed")
    check(receipt["matches"] == 1 and receipt["bytes_written"] == MIB, "Wrong count")
    check(receipt["at"] == {"row": 2, "start": len(PREFIX), "end": len(PREFIX) + MIB},
          "Source range mismatch")
    check(receipt["value"] == ANSWER and receipt["source"]["version"] and receipt["version"],
          "Fields or version mismatch")


def run(command, root, wire=None):
    started = time.perf_counter_ns()
    p = subprocess.run(command, input=wire, cwd=root, capture_output=True, timeout=45)
    ms = (time.perf_counter_ns() - started) / 1_000_000
    check(MARKER not in p.stdout + p.stderr and not p.stderr, "Unexpected payload or stderr")
    return p.returncode, p.stdout, round(ms, 4)


def rpc(exe, root, expected):
    (root / "out").mkdir()
    frame = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                  "io.modelcontextprotocol/clientCapabilities": {}},
        "name": "io_write", "arguments": {
            "resource": "out/failed.csv", "from": "jobs.csv", "where": ["status = failed"],
            "report_fields": ["job", "code"], "max_tokens": CAP}}}
    status, wire, _ = run([exe, "mcp", "--root", root, "--write-root", "out"],
                          root, (json.dumps(frame) + "\n").encode())
    check(status == 0, "MCP process failed")
    verify_receipt(json.loads(wire)["result"]["structuredContent"])
    check((root / "out/failed.csv").read_bytes() == expected, "MCP copy differs")
    return wire


def refusals(exe, root, row, version):
    source = root / "jobs.csv"
    target = root / "blocked.csv"
    observed = {}

    def reject(case, error, *args):
        status, wire, _ = run([exe, "write", target.name, *FILTER, *args], root)
        result = json.loads(wire)
        check(status != 0 and result["state"] == "error" and not result["committed"],
              "Unexpected commit")
        check(result["error"]["code"] == error, f"Unexpected error for {case}")
        check(not target.exists(), "A rejected copy left a file")
        observed[case] = error

    reject("insufficient_reply", "BUDGET_TOO_SMALL", "--max-tokens", "64")
    # Ensure the same-size edit is detectable on low-resolution filesystems.
    previous = source.stat().st_mtime_ns
    source.write_bytes(PREFIX + row.replace(b"E0308", b"E0001") + SUFFIX)
    os.utime(source, ns=(source.stat().st_atime_ns, previous + 4_000_000_000))
    reject("changed_source", "VERSION_CONFLICT", "--if-source-version=" + version)
    source.write_bytes(PREFIX + row * 2 + SUFFIX)
    reject("multiple", "MATCH_COUNT")
    source.write_bytes(PREFIX + SUFFIX)
    reject("none", "MATCH_COUNT")
    source.write_bytes(PREFIX + row + SUFFIX)
    target.write_bytes(b"keep")
    rc, wire, _ = run([exe, "write", target.name, *FILTER], root)
    result = json.loads(wire)
    check(rc != 0 and result["error"]["code"] == "EXISTS" and not result["committed"]
          and target.read_bytes() == b"keep", "Existing target changed")
    observed["preexisting"] = "EXISTS"
    return observed


def compare(options, root, enc):
    exe = options.executable.resolve(strict=True)
    row = record()
    check(len(row) == MIB, "Unexpected fixture size")
    (root / "jobs.csv").write_bytes(PREFIX + row + SUFFIX)
    # The existing stdlib comparison retains the physical lines consumed
    # by csv.DictReader. Raise its field limit for the larger synthetic record.
    script = "import csv\ncsv.field_size_limit(8*1024*1024)\n" + COPY
    calls = {"spanpaw": [exe, "write", "failed.csv", *FILTER, "--max-tokens", str(CAP)],
             "python": [sys.executable, *PYTHON, script]}
    samples = {k: [] for k in calls}
    order = list(calls)
    rng = random.Random(SEED)
    version = None
    output = root / "failed.csv"

    def tokens(raw):
        return len(enc.encode_ordinary(raw.decode())) if enc is not None else None

    for i in range(options.rounds + 1):
        rng.shuffle(order)
        for tool in order:
            status, wire, ms = run(calls[tool], root)
            check(status == 0 and output.read_bytes() == row, "Original bytes differ")
            output.unlink()
            answer = json.loads(wire)
            count = tokens(wire)
            if tool == "spanpaw":
                verify_receipt(answer)
                check(count is None or count <= CAP, "Reply exceeds token cap")
                version = answer["source"]["version"]
            else:
                check(answer == ANSWER, "Python projection differs")
            if i:
                samples[tool].append({"ms": ms, "stdout_bytes": len(wire), "tokens": count})
    mcp = rpc(exe, root, row)
    results = {}
    for tool, runs in samples.items():
        elapsed = sorted(r["ms"] for r in runs)
        args = calls[tool][1:]
        results[tool] = {"args": args,
                         "arg_tokens": tokens(json.dumps(args, separators=(",", ":")).encode()),
                         "median_ms": statistics.median(elapsed),
                         "p95_ms": elapsed[math.ceil(0.95 * len(elapsed)) - 1],
                         "median_tokens": statistics.median(r["tokens"] for r in runs) if enc else None,
                         "runs": runs}
    return {
        "versions": {"spanpaw": subprocess.check_output([exe, "--version"]).decode().strip(),
                     "python": platform.python_version(), "platform": platform.system(),
                     "architecture": platform.machine(), "tokenizer": enc.name if enc else None},
        "verified": {"fields": ANSWER, "bytes": len(row), "physical_lines": row.count(b"\n"),
                     "sha256": hashlib.sha256(row).hexdigest(), "cli_and_mcp_byte_match": True,
                     "marker_in_cli_or_mcp_output": False,
                     "refusals": refusals(exe, root, row, version)},
        "stored_record_tokens": tokens(row),
        "mcp_full_reply_tokens_once": tokens(mcp),
        "rounds": options.rounds, "warmups": 1, "shuffle_seed": SEED, "cli_cap": CAP,
        "method": "Fresh processes. Launch, I/O and stdout capture timed. Validation and tokenization excluded. "
                  "UTF-8 stdout includes LF. Python prints two fields. SpanPaw also reports the source range, "
                  "versions and commit status. Argument counts exclude the executable.",
        "results": results,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--tokens", action="store_true")
    parser.add_argument("--rounds", type=int, default=1)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    enc = None
    if args.tokens:
        import tiktoken
        enc = tiktoken.get_encoding("o200k_base")
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-handoff-") as folder:
        report = compare(args, Path(folder).resolve(), enc)
    if enc:
        report["versions"]["tiktoken"] = tiktoken.__version__
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
