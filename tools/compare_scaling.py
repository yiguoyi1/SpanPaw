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

from compare_pipelines import Server, encode, process_counters, summary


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


def count_plan(opts, server, root, path, op, predicates, expected, variants):
    """Equal fixture answers for one pipeline and N direct calls. Windows I/O
    includes the request pipe and cached file reads. Measure it outside timing.
    """
    calls = {k: {"resource": path.name, "count": True, **args} for k, args in predicates.items()}
    steps = [dict(id=k, op=op, **args) for k, args in calls.items()]
    plan = {"steps": steps, "return": list(calls)}
    packet = encode(plan)

    def extract(results):
        assert results.keys() == calls.keys()
        assert all(v["exact"] and v["version"] for v in results.values())
        assert len({v["version"] for v in results.values()}) == 1
        return {k: v["count"] for k, v in results.items()}

    def decode(body):
        assert body["state"] == "done" and not body["committed"]
        assert body["completed"] == len(calls)
        return extract(body["results"])

    def direct():
        return extract({k: server.call(op, args)[1] for k, args in calls.items()})

    cmd = [opts.exe, "pipeline", "--stdin"]
    variants["counts_cli"] = lambda: decode(json.loads(run(root, cmd, packet)))
    variants["counts_mcp"] = lambda: decode(server.call("pipeline", plan)[1])
    variants["direct_counts_mcp"] = direct
    io = {}
    for key in ("counts_mcp", "direct_counts_mcp"):
        before = process_counters(server.child)
        assert variants[key]() == expected
        after = process_counters(server.child)
        if before is not None:
            io[key] = after["read_transfer_bytes"] - before["read_transfer_bytes"]
    return {"count_steps": len(steps), "windows_process_read_bytes": io}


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
    details = {}
    if opts.counts:
        # Known labels in this synthetic fixture only. In general a grouped
        # query can also discover unexpected values and report missing fields.
        predicates = {f"s{i}": {"where": ["status>=500", f"service=s{i}"]} for i in range(8)}
        details = count_plan(opts, server, root, path, "query", predicates, expected, variants)
    job = fmt + "_group"
    return dict(timed(opts, job, path, variants, expected), rows=opts.rows, **details)


def nested_counts(opts, server, root):
    """Overlapping filters across two levels, including a missing latency."""
    src = root / "traffic.jsonl"
    expected = dict(failed=0, web=0, slow=0, both=0)
    with src.open("xb") as dst:
        for i in range(opts.rows):
            web, failed = i % 3 == 0, i % 4 == 0
            latency = i % 1000 if i % 7 else None
            slow = latency is not None and latency >= 800
            expected["failed"] += failed
            expected["web"] += failed and web
            expected["slow"] += slow
            expected["both"] += slow and failed
            http = {"status": 503 if failed else 200}
            if latency is not None:
                http["ms"] = latency
            row = encode({"request": i, "service": "web" if web else "api", "http": http})
            assert len(row) < 120
            dst.write((row[:-1] + b',"note":"').ljust(125, b"x") + b'"}\n')

    def python():
        values = dict.fromkeys(expected, 0)
        with src.open("rb") as f:
            for row in map(json.loads, f):
                failed = row["http"]["status"] >= 500
                slow = row["http"].get("ms", 0) >= 800
                values["failed"] += failed
                values["web"] += failed and row["service"] == "web"
                values["slow"] += slow
                values["both"] += slow and failed
        return values

    variants = {"python_warm": python}
    if opts.jq:
        expression = (
            "reduce inputs as $r ({failed:0,web:0,slow:0,both:0}; "
            "($r.http.status >= 500) as $f | ($r.http.ms >= 800) as $s | "
            "if $f then .failed += 1 else . end | "
            'if ($f and $r.service == "web") then .web += 1 else . end | '
            "if $s then .slow += 1 else . end | if ($s and $f) then .both += 1 else . end)"
        )
        variants["jq_cli"] = lambda: json.loads(run(root, [opts.jq, "-bnc", expression, src.name]))
    if opts.duckdb:
        sql = (
            "SELECT count(*) FILTER (WHERE http.status>=500), "
            "count(*) FILTER (WHERE http.status>=500 AND service='web'), "
            "count(*) FILTER (WHERE http.ms>=800), "
            "count(*) FILTER (WHERE http.ms>=800 AND http.status>=500) "
            "FROM read_json('traffic.jsonl', format='newline_delimited', "
            "columns={service:'VARCHAR',http:'STRUCT(status INTEGER, ms INTEGER)'})"
        )

        def duckdb():
            raw = run(root, [opts.duckdb, "-init", "empty.sql", "-csv", "-noheader", ":memory:", sql])
            return dict(zip(expected, map(int, raw.split(b",")), strict=True))

        variants["duckdb_cli"] = duckdb
    failed, slow = "/http/status >= 500", "/http/ms >= 800"
    filters = {"failed": [failed], "web": [failed, "/service = web"],
               "slow": [slow], "both": [slow, failed]}
    predicates = {key: {"pointers": True, "where": tests} for key, tests in filters.items()}
    details = count_plan(opts, server, root, src, "query", predicates, expected, variants)
    return dict(timed(opts, "nested_counts", src, variants, expected),
                rows=opts.rows, counts=expected, **details)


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


def log_terms(opts, server, root):
    # log_count has just generated the last fixture with one hit per 256 lines.
    source = root / "events.log"
    rows = opts.rows * 8
    hits = (rows + 255) // 256
    expected = {"ERROR": hits, "ERR": hits, "INFO": rows - hits, "WARN": 0}
    needles = {term: {"contains": term} for term in expected}

    def python():
        keys = {k: k.encode() for k in needles}
        counts = dict.fromkeys(keys, 0)
        with source.open("rb") as log:
            for line in log:
                for k, needle in keys.items():
                    counts[k] += needle in line
        return counts

    def rg():
        result = {}
        for term in needles:
            cmd = [opts.rg, "--no-config", "--color", "never", "--include-zero",
                   "-aFc", term, source.name]
            process = subprocess.run(cmd, cwd=root, stdout=subprocess.PIPE, timeout=120)
            assert process.returncode in (0, 1)
            result[term] = int(process.stdout)
        return result

    variants = {"python_warm": python}
    if opts.rg:
        variants["rg_cli_per_term"] = rg
    details = count_plan(opts, server, root, source, "search", needles, expected, variants)
    return dict(timed(opts, "log_terms", source, variants, expected), rows=rows, **details)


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
    parser.add_argument("--counts", action="store_true", help="Also check adjacent pipeline counts")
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
            if opts.counts:
                report["cases"].append(log_terms(opts, server, root))
                report["cases"].append(nested_counts(opts, server, root))
            report["cases"].extend(edit(opts, server, root, n) for n in (1, 64))
    report["verified"] = True
    raw = json.dumps(report, indent=2)
    if opts.output:
        opts.output.write_text(raw + "\n", encoding="utf8")
    else:
        print(raw)


if __name__ == "__main__":
    main()
