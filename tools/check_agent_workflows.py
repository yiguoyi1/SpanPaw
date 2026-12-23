"""Replay practical SpanPaw tasks and independently verify bytes, counts and positions.

Python 3.10+ with no package dependencies by default. Pass --tokens for
tiktoken, --jq jq and --rg rg for comparisons. No external servers are used.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile

from check_workflow import CASE, FIELDS, REPORT, check, expected_rows, measure, project_jq, run


ROOT = Path(__file__).resolve().parents[1]
JOBS = "examples/jobs.csv"
NEEDLE = "failure"
LOG = "pass " * 40_000 + "中文 🚀 failure id=96 (RPC_TIMEOUT) 30s after request"
LOG_BYTES = (LOG + "\r\n").encode()
SERVICES = ["api", "api", "api", "worker", "worker", "web"]


def incident_data(rows=12_000):
    records = []
    for i in range(rows):
        failed = i % 4 == 0
        obj = {"request": i, "service": SERVICES[(i // 4) % 6],
               "http": {"status": 503 if failed else 200}}
        records.append(json.dumps(obj, separators=(",", ":")) + "\n")
    return "".join(records).encode()


def command(root, args, costs, key, *argv, cap):
    raw = run(root, [args.executable, *argv, "--max-tokens", str(cap)])
    costs[key] = measure(raw, args.enc, cap)
    value = json.loads(raw)
    check(value["state"] == "done", f"Expected complete {key} result")
    return value


def copy(root, args, costs, key, src, dest, condition, fields, at, expected):
    receipt = command(root, args, costs, key, "write", dest, "--from", src, "--where", condition,
                      "--report-fields", ",".join(fields), cap=160)
    check(receipt["committed"] and receipt["matches"] == 1 and receipt["at"] == at,
          "Mismatched receipt")
    check(receipt["value"] == expected and receipt["source"]["version"] and receipt["version"],
          "Incorrect projection or missing version")
    original = (root / src).read_bytes()[at["start"]:at["end"]]
    check(receipt["bytes_written"] == len(original) and (root / dest).read_bytes() == original,
          "Raw byte range mismatch")
    return {"at": at, "value": expected, "bytes": len(original), "identical": True,
            "sha256": hashlib.sha256(original).hexdigest()}


def compare_records(root, args, costs):
    report = (root / REPORT).read_bytes()
    costs["report_input"] = measure(report, args.enc)
    hit, = [row for row in expected_rows(report) if row["value"]["case"] == CASE]
    record = copy(root, args, costs, "report_export", REPORT, "case.jsonl", f"case = {CASE}",
                  FIELDS, hit["at"], hit["value"])
    if args.jq:
        result = project_jq(root, args.jq)
        check(json.loads(result) == {"row": hit["at"]["row"], **hit["value"]}, "jq mismatch")
        costs["jq_projection"] = measure(result, args.enc)
    if args.rg:
        raw = run(root, [args.rg, "--no-config", "--no-heading", "--no-filename", "--color",
                         "never", "-n", "-b", "-F", "--", f'"case":"{CASE}"', REPORT])
        at = hit["at"]
        check(raw == f"{at['row']}:{at['start']}:".encode() + (root / "case.jsonl").read_bytes(),
              "rg mismatch")
        costs["rg_report_line"] = measure(raw, args.enc)
    csv = (root / JOBS).read_bytes()
    expected_bytes = (ROOT / "examples/failed.txt").read_bytes()
    start = csv.index(expected_bytes)
    job = copy(root, args, costs, "csv_export", JOBS, "failed.txt", "status = failed",
               ["job", "code"], {"row": 2, "start": start, "end": start + len(expected_bytes)},
               {"job": "build-cli", "code": "E0308"})
    check((root / "failed.txt").read_bytes() == expected_bytes, "Expected the entire multiline CSV row")
    return {"report": record, "csv": job}


def compare_log(root, args, costs):
    (root / "r.log").write_bytes(LOG_BYTES)
    result = command(root, args, costs, "snippet", "search", "r.log", "--contains",
                     NEEDLE, "--snippet", "16", "--compact", cap=110)
    item, = result["items"]
    i = LOG.index(NEEDLE)
    expected = LOG[i - 16:i + len(NEEDLE) + 16]
    begin = LOG_BYTES.index(NEEDLE.encode())
    check(item["value"] == expected and item["truncated"], "Wrong Unicode snippet")
    check(item["hit"] == {"start": begin, "end": begin + len(NEEDLE)}
          and item["at"] == {"line": 1, "start": 0, "end": len(LOG_BYTES)}, "Wrong raw range")
    if args.rg:
        base = [args.rg, "--no-config", "--no-heading", "--no-filename", "--color", "never", "-n"]
        line = run(root, [*base, "-F", "--", NEEDLE, "r.log"])
        short = run(root, [*base, "-o", "--", ".{0,16}failure.{0,16}", "r.log"])
        check(line.rstrip(b"\r\n") == b"1:" + LOG.encode(), "rg line mismatch")
        check(short.decode().rstrip("\r\n") == "1:" + expected, "rg snippet mismatch")
        costs["rg_full_line"] = measure(line, args.enc)
        costs["rg_snippet"] = measure(short, args.enc)
    return item


def compare_counts(root, args, costs):
    check((ROOT / "examples/traffic.jsonl").read_bytes() == incident_data(24),
          "Short tutorial and benchmark inputs diverged")
    data = incident_data()
    (root / "traffic.jsonl").write_bytes(data)
    costs["traffic_input"] = measure(data, args.enc)
    result = command(root, args, costs, "rank", "query", "traffic.jsonl", "--pointers",
                     "--where", "/http/status >= 500", "--count-by", "service", "--limit", "2",
                     "--compact", cap=128)
    expected = [{"value": "api", "count": 1500}, {"value": "worker", "count": 1000}]
    check(result["items"] == expected and result["count"] == 3000 and result["other"] == 500
          and result["distinct"] == 3 and result["missing"] == 0 and result["exact"],
          "Incorrect frequency or tail")
    if args.jq:
        expr = ("map(select(.http.status >= 500)) | group_by(.service) | "
                "map({value: .[0].service, count: length}) | sort_by(-.count) | .[:2]")
        raw = run(root, [args.jq, "-bcs", expr, "traffic.jsonl"])
        check(json.loads(raw) == expected, "jq ranking mismatch")
        costs["jq_rank"] = measure(raw, args.enc)
    return {k: result[k] for k in ("items", "count", "other", "exact", "missing", "distinct")}


def compare_mcp(root, args, costs):
    meta = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {}}
    query = {"resource": "jobs.csv", "where": ["status = failed"], "select": ["job", "code"],
             "offsets": True, "max_tokens": 160}
    requests = [{"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {"_meta": meta}},
                {"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                 "params": {"_meta": meta, "name": "io_query", "arguments": query}}]
    data = "".join(json.dumps(v) + "\n" for v in requests).encode()
    previous = None
    for name, options in [("default", []), ("query", ["--tools", "query"]),
                          ("structured", ["--tools", "query", "--structured-only"])]:
        proc = subprocess.run([args.executable, "mcp", "--root", "examples", *options],
                              cwd=root, input=data, capture_output=True, check=True, timeout=20)
        listing, call = proc.stdout.splitlines(keepends=True)
        tools = json.loads(listing)["result"]["tools"]
        check(len(tools) == (5 if not options else 1), "Unexpected tool count")
        reply = json.loads(call)["result"]
        inner = reply["structuredContent"]
        check(not reply["isError"] and inner["items"][0]["value"] == {"job": "build-cli", "code": "E0308"},
              "Unexpected tool reply")
        check(previous is None or inner == previous, "Tool results diverge")
        check(bool(reply["content"]) == (name != "structured"), "Unexpected MCP text block")
        previous = inner
        costs[f"mcp_{name}_list"] = measure(listing, args.enc)
        costs[f"mcp_{name}_reply"] = measure(call, args.enc)
    inner_bytes = (json.dumps(previous, ensure_ascii=False, separators=(",", ":")) + "\n").encode()
    costs["mcp_inner"] = measure(inner_bytes, args.enc, 160)


def replay(root, args):
    (root / "examples").mkdir()
    for path in (REPORT, JOBS):
        shutil.copyfile(ROOT / path, root / path)
    costs = {}
    evidence = compare_records(root, args, costs)
    evidence["line"] = compare_log(root, args, costs)
    evidence["ranking"] = compare_counts(root, args, costs)
    compare_mcp(root, args, costs)
    return evidence, costs


def summary(rounds):
    def series(values):
        return {"min": min(values), "median": statistics.median(values), "max": max(values)}
    return {case: {metric: series([v[case][metric] for v in rounds]) for metric in first}
            for case, first in rounds[0].items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--rounds", type=int, default=1, choices=range(1, 32))
    parser.add_argument("--fixtures", type=Path, help="Save traffic.jsonl and r.log in a new folder")
    parser.add_argument("--rg", help="Path or command for ripgrep")
    parser.add_argument("--jq", help="Path or command for jq")
    parser.add_argument("--tokens", action="store_true", help="Count ordinary o200k_base tokens")
    args = parser.parse_args()
    args.executable = args.executable.resolve(strict=True)
    versions = {"spanpaw": run(ROOT, [args.executable, "--version"]).decode().strip()}
    args.enc = None
    if args.tokens:
        import tiktoken
        args.enc = tiktoken.get_encoding("o200k_base")
        versions.update({"tiktoken": tiktoken.__version__, "encoding": args.enc.name})
    for name in ("jq", "rg"):
        command_name = getattr(args, name)
        if command_name:
            path = shutil.which(command_name)
            if not path:
                parser.error(f"Cannot find {command_name}")
            binary = Path(path).resolve(strict=True)
            setattr(args, name, binary)
            versions[name] = run(ROOT, [binary, "--version"]).decode().splitlines()[0]
    if args.fixtures is not None:
        args.fixtures.mkdir()
        (args.fixtures / "traffic.jsonl").write_bytes(incident_data())
        (args.fixtures / "r.log").write_bytes(LOG_BYTES)
    rounds, evidence = [], None
    for _ in range(args.rounds):
        with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-tasks-") as folder:
            facts, stats = replay(Path(folder), args)
        check(evidence is None or facts == evidence, "Evidence changed between runs")
        evidence = facts
        rounds.append(stats)
    report = {"versions": versions, "rounds": args.rounds, "verified": evidence,
              "cost": summary(rounds), "samples": rounds}
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
