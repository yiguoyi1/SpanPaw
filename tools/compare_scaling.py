"""Repeatable, checked grouping and JSON editing costs (Python 3.11+).

Each variant does all the work from the same file. Compare fresh CLI
invocations and warm processes separately. Uses no model or external service.
"""
from __future__ import annotations

import argparse
import csv
import hashlib
import io
import json
import os
import platform
import random
import shutil
import subprocess
import tempfile
import time
from collections import Counter
from pathlib import Path

from compare_pipelines import Server, encode, summary


def sha(data):
    return hashlib.sha256(data).hexdigest()


def timed(opts, job, source, variants, expected, output=None):
    # Randomize in blocks. A warmup still has to pass the same oracle.
    rng = random.Random(7919)
    samples = {key: [] for key in variants}
    delivered = {key: [] for key in variants}
    before = sha(source.read_bytes())
    for trial in range(-opts.warm, opts.rounds):
        for key in rng.sample(list(variants), len(variants)):
            start = time.perf_counter_ns()
            result = variants[key]()
            reply = time.perf_counter_ns()
            if output:
                raw = output.read_bytes()
                consumed = time.perf_counter_ns()
                assert raw == expected, (job, key, len(raw), len(expected))
                del raw
                if key.startswith("spanpaw"):
                    assert result["state"] == "done" and result["committed"], result
                    assert result["bytes_written"] == len(expected), result
                assert sha(source.read_bytes()) == before, (job, key, "modified input")
                output.unlink()
            else:
                assert result == expected, (job, key, result)
            if trial >= 0:
                samples[key].append((reply - start) / 1e6)
                if output:
                    delivered[key].append((consumed - start) / 1e6)
    assert sha(source.read_bytes()) == before, job
    report = {"job": job, "source_bytes": source.stat().st_size, "source_sha256": before,
              "milliseconds": {k: summary(v) for k, v in samples.items()}}
    if output:
        report.update(output_bytes=len(expected), output_sha256=sha(expected),
                      through_read_ms={k: summary(v) for k, v in delivered.items()})
    elif isinstance(expected, int):
        report.update(output_sha256=sha(encode(expected)), matches=expected)
    else:
        report.update(output_sha256=sha(encode(sorted(expected.items()))),
                      groups=len(expected), matches=sum(expected.values()))
    return report


def run(root, argv, data=None, dest=None):
    return subprocess.run(argv, cwd=root, input=data, stdout=dest or subprocess.PIPE,
                          check=True, timeout=120).stdout


def grouped(opts, server, root, fmt):
    table = fmt == "csv"
    array = fmt == "json"
    path = root / ("wide.csv" if table else "events." + fmt)
    expected = Counter()
    with path.open("xb") as dst:
        if table:
            dst.write(b"service," + b"".join(f"c{i},".encode() for i in range(126)) + b"status\r\n")
        if array:
            dst.write(b"[")
        for i in range(opts.rows):
            service = f"s{i // 2 % 8}"
            status = 503 if i % 2 == 0 else 200
            if status == 503:
                expected[service] += 1
            if table:
                # A skipped column sometimes contains a real quoted newline.
                note = b'"a,b\r\nc""d"' if i % 101 == 0 else b"abc"
                dst.write(service.encode() + b"," + b"xyz," * 63 + note + b"," +
                          b"xyz," * 62 + str(status).encode() + b"\r\n")
            else:
                row = f'{{"service":"{service}","status":{status},"id":{i},"note":"'.encode()
                if array and i:
                    dst.write(b",")
                dst.write(row.ljust(125, b"x") + b'"}' + (b"" if array else b"\n"))
        if array:
            dst.write(b"]")

    def python():
        with path.open("r", encoding="utf8", newline="") as src:
            if table:
                reader = csv.reader(src)
                next(reader)
                return Counter(r[0] for r in reader if int(r[-1]) >= 500)
            records = json.load(src) if array else map(json.loads, src)
            return Counter(r["service"] for r in records if r["status"] >= 500)

    def decode(receipt):
        assert receipt["state"] == "done" and receipt["exact"] and not receipt["other"], receipt
        assert receipt["missing"] == 0 and receipt["distinct"] == len(receipt["items"])
        result = {r["value"]: r["count"] for r in receipt["items"]}
        assert len(result) == receipt["distinct"] and sum(result.values()) == receipt["count"]
        return result

    def duckdb():
        layout = "array" if array else "newline_delimited"
        source = ("read_csv('wide.csv', header=true, all_varchar=true)" if table else
                  f"read_json('{path.name}', format='{layout}', "
                  "columns={service:'VARCHAR', status:'INTEGER'})")
        sql = f"SELECT service, count(*) FROM {source} WHERE CAST(status AS INTEGER)>=500 GROUP BY 1"
        raw = run(root, [opts.duckdb, "-init", "empty.sql", "-csv", "-noheader", ":memory:", sql])
        return {s: int(n) for s, n in csv.reader(io.StringIO(raw.decode()))}

    args = {"resource": path.name, "where": ["status>=500"], "count_by": "service",
            "compact": True, "limit": 16}
    cmd = [opts.exe, "query", path.name, "--where", "status>=500", "--count-by", "service",
           "--compact", "--limit", "16"]
    variants = {
        "spanpaw_cli": lambda: decode(json.loads(run(root, cmd))),
        "spanpaw_mcp": lambda: decode(server.call("query", args)[1]),
        "python_warm": python,
    }
    if opts.duckdb:
        variants["duckdb_cli"] = duckdb
    if opts.jq and not table:
        items = ".[]" if array else "inputs"
        expr = f"reduce {items} as $r " + "({}; if $r.status >= 500 then .[$r.service] += 1 else . end)"
        flags = "-bc" if array else "-bnc"
        variants["jq_cli"] = lambda: json.loads(run(root, [opts.jq, flags, expr, path.name]))
    job = fmt + "_group"
    return dict(timed(opts, job, path, variants, expected), rows=opts.rows)


def log_count(opts, server, root, stride):
    source = root / "events.log"
    rows = opts.rows * 8
    hit = b"ERROR and ERROR".ljust(30, b".") + b"\r\n"
    skip = b"INFO".ljust(30, b".") + b"\r\n"
    with source.open("wb") as log:
        for i in range(rows):
            log.write(hit if i % stride == 0 else skip)
    expected = (rows + stride - 1) // stride
    args = {"resource": source.name, "contains": "ERROR", "count": True}
    cmd = [opts.exe, "search", source.name, "--contains", "ERROR", "--count"]
    plan = {"steps": [{"id": "n", "op": "search", **args}]}

    def count(receipt):
        assert receipt["exact"]
        return receipt["count"]

    def python():
        with source.open("rb") as log:
            return sum(1 for line in log if b"ERROR" in line)

    def pipeline():
        body = server.call("pipeline", plan)[1]
        assert body["state"] == "done" and body["completed"] == 1
        return count(body["results"]["n"])

    variants = {
        "spanpaw_mcp": lambda: count(server.call("search", args)[1]),
        "pipeline_mcp": pipeline,
        "spanpaw_cli": lambda: count(json.loads(run(root, cmd))),
        "python_warm": python,
    }
    if opts.rg:
        rg = [opts.rg, "--no-config", "--color", "never", "-aFc", "ERROR", source.name]
        variants["rg_cli"] = lambda: int(run(root, rg))
    job = "dense_lines" if stride == 2 else "sparse_lines"
    return dict(timed(opts, job, source, variants, expected), rows=rows, stride=stride)


def edit(opts, server, root, count):
    source = root / "rows.json"
    output = root / "out" / "edited.json"
    targets = [opts.json_rows - 1 - j * opts.json_rows // count for j in range(count)]
    assert len(set(targets)) == count
    edits = [{"path": f"/rows/{i}/status", "json": "503"} for i in targets]
    packet = encode(edits)
    args = {"resource": source.name, "output": "out/edited.json", "edits": edits}
    cmd = [opts.exe, "edit", source.name, "--edits", "-", "--output", args["output"]]
    # All variants can produce exactly the same bytes on this compact input.
    # Compute expected output from the generator, independently of the edits.
    def fixture(indexes):
        out = bytearray(b'{"rows":[')
        for i in range(opts.json_rows):
            if i:
                out += b","
            status = 503 if i in indexes else 200
            row = f'{{"id":{i},"status":{status},"note":"'.encode()
            out += row.ljust(123, b"x") + b'"}'
        return bytes(out + b"]}")

    source.write_bytes(fixture(set()))
    expected = fixture(set(targets))

    def python():
        parsed = json.loads(source.read_bytes())
        for index in targets:
            parsed["rows"][index]["status"] = 503
        with output.open("xb") as dst:
            dst.write(encode(parsed))

    def jq():
        # Assign to the selected paths together instead of re-parsing per edit.
        expr = ".rows[" + ",".join(map(str, targets)) + "].status = 503"
        with output.open("xb") as dst:
            run(root, [opts.jq, "-bcj", expr, source.name], dest=dst)

    variants = {
        "spanpaw_cli": lambda: json.loads(run(root, cmd, packet)),
        "spanpaw_mcp": lambda: server.call("edit", args)[1],
        "python_warm": python,
    }
    if opts.jq:
        variants["jq_cli"] = jq
    return dict(timed(opts, f"json_edit_{count}", source, variants, expected, output),
                rows=opts.json_rows, changes=count)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--rows", type=int, default=32768)
    parser.add_argument("--json-rows", type=int, default=125000)
    parser.add_argument("--rounds", type=int, default=11)
    parser.add_argument("--warm", type=int, default=2)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--jq", type=Path)
    parser.add_argument("--rg", type=Path)
    parser.add_argument("--duckdb", type=Path)
    parser.add_argument("--output", type=Path)
    opts = parser.parse_args()
    if not __debug__:
        parser.error("Run with assertions enabled to verify every result")
    # The bracketed array is 128 * rows + 1 bytes, subject to the 32 MiB document limit.
    if not (16 <= opts.rows <= 262143 and 64 <= opts.json_rows <= 125000):
        parser.error("Use 16..262143 records and 64..125000 JSON array rows")
    if opts.rounds < 1 or opts.warm < 0:
        parser.error("Use positive rounds and nonnegative warmups")
    versions = {"platform": platform.system() + "-" + platform.machine(),
                "python": platform.python_version()}
    for key in ("exe", "jq", "duckdb", "rg"):
        path = getattr(opts, key)
        if path:
            tool = (path if path.is_file() else Path(shutil.which(str(path)) or path)).resolve(strict=True)
            setattr(opts, key, tool)
            versions[key] = subprocess.check_output([tool, "--version"]).decode().splitlines()[0]
    report = {"versions": versions, "sha256": sha(opts.exe.read_bytes()),
              "rounds": opts.rounds, "warmups": opts.warm}
    with tempfile.TemporaryDirectory(dir=opts.temp_dir, prefix="spanpaw-scale-") as temp:
        root = Path(temp).resolve()
        (root / "out").mkdir()
        (root / "empty.sql").touch()
        with Server(opts.exe, root, tools="query,edit,search,pipeline", allow_edit=True) as server:
            report["cases"] = [grouped(opts, server, root, fmt) for fmt in ("csv", "jsonl", "json")]
            report["cases"].extend(log_count(opts, server, root, stride) for stride in (2, 256))
            report["cases"].extend(edit(opts, server, root, n) for n in (1, 64))
    report["verified"] = True
    raw = json.dumps(report, indent=2)
    if opts.output:
        opts.output.write_text(raw + "\n", encoding="utf8")
    else:
        print(raw)


if __name__ == "__main__":
    main()
