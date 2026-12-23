"""Compare complete CLI tasks with installed tools on identical local inputs.

Python 3.10+. Requires tiktoken for --tokens and DuckDB CLI 2.x for --duckdb.
Timings include process launch, file I/O, and stdout capture. Validation, token
counting, fixture generation and cleanup run outside the timed interval.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import platform
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from benchmark import MIB, peak_working_set
from check_agent_workflows import LOG, LOG_BYTES, NEEDLE, incident_data
from check_workflow import check

ROOT = Path(__file__).resolve().parents[1]
SEED = 20261222
PYTHON = ["-I", "-B", "-S", "-c"]
DUCK = ["-no-agent", "-no-init", "-batch", "-jsonlines", ":memory:"]
PRICE = """import json,sys
with open("catalog.json","rb") as f:
    x=next(r for r in json.load(f) if r["id"]==int(sys.argv[1]))
print(json.dumps({"price":x["price"]},separators=(",",":")))"""
COPY = """import csv,json
with open("jobs.csv","rb") as f:
    lines=f.readlines()
rows=csv.DictReader(b.decode() for b in lines)
start=1
hits=[]
for r in rows:
    if r["status"]=="failed":
        hits.append((r,b"".join(lines[start:rows.line_num])))
    start=rows.line_num
(row,raw),=hits
with open("failed.csv","xb") as f:
    f.write(raw)
print(json.dumps({k:row[k] for k in ("job","code")},separators=(",",":")))"""


def fixtures(root, scattered=False):
    """Build all inputs once, outside the timed loop."""
    for name in ("jobs.csv", "settings.json"):
        shutil.copyfile(ROOT / "examples" / name, root / name)
    (root / "traffic.jsonl").write_bytes(incident_data())
    (root / "r.log").write_bytes(LOG_BYTES)
    prices = [{"id": i, "price": f"${(7 * i) % 1300}.{13 * i % 100:02d}"} for i in range(100_000)]
    (root / "catalog.json").write_bytes(json.dumps(prices, separators=(",", ":")).encode())
    with (root / "tasks.csv").open("wb") as f:
        f.write(b"job,status,code,note\r\n")
        for i in range(99_999):
            note = b'"line one\r\nline two"' if i % 100 == 0 else b'"pass, no issues"'
            f.write(f"task-{i:06},passed,,".encode() + note + b"\r\n")
        f.write(b'task-099999,failed,E042,"timeout, retry"\r\n')
    a = random.Random(SEED).randbytes(65_700)
    b = bytearray(a)
    differences = []
    offsets = range(65_400, 65_650) if not scattered else range(131, 65_500, 262)
    check(len(offsets) == 250, "Expected 250 changes")
    for i in offsets:
        b[i] ^= 0xA5
        differences.append((i, a[i], b[i]))
    (root / "a.bin").write_bytes(a)
    (root / "b.bin").write_bytes(b)
    start = LOG.index(NEEDLE)
    return {
        "settings": ["mcp"],
        "price_early": {"price": prices[731]["price"]},
        "price_last": {"price": prices[-1]["price"]},
        "csv_last": {"job": "task-099999", "code": "E042"},
        "rank": [{"value": "api", "count": 1500}, {"value": "worker", "count": 1000}],
        "snippet": (1, LOG[start - 16:start + len(NEEDLE) + 16]),
        "byte_diff": differences,
        "csv_copy": {"job": "build-cli", "code": "E0308"},
    }


def commands():
    yield "settings", "spanpaw", ["read", "settings.json", "--path", "/targets/1/features", "--compact"]
    yield "settings", "jq", ["-bc", ".targets[1].features", "settings.json"]
    for task, ident in (("price_early", 731), ("price_last", 99999)):
        yield task, "spanpaw", ["query", "catalog.json", "--where", f"id === {ident}",
                            "--select", "price", "--first", "--compact"]
        yield task, "jq", ["-bc", f"first(.[] | select(.id == {ident}) | {{price}})", "catalog.json"]
        yield task, "python", [*PYTHON, PRICE, str(ident)]
    yield "csv_last", "spanpaw", ["query", "tasks.csv", "--where", "status = failed",
                              "--select", "job,code", "--compact"]
    yield "csv_last", "duckdb", [*DUCK, "SELECT job, code FROM read_csv('tasks.csv', "
                                "header=true, all_varchar=true, delim=',') WHERE status='failed'"]
    yield "rank", "spanpaw", ["query", "traffic.jsonl", "--pointers", "--where", "/http/status >= 500",
                          "--count-by", "service", "--limit", "2", "--compact"]
    yield "rank", "jq", ["-bnc", "reduce inputs as $r ({}; if $r.http.status >= 500 then "
                         ".[$r.service] += 1 else . end) | to_entries | sort_by(-.value) | "
                         ".[:2] | map({value:.key,count:.value})", "traffic.jsonl"]
    yield "snippet", "spanpaw", ["search", "r.log", "--contains", NEEDLE, "--snippet", "16", "--compact"]
    yield "snippet", "rg", ["-no", ".{0,16}failure.{0,16}", "r.log"]
    yield "byte_diff", "spanpaw", ["diff", "a.bin", "b.bin", "--compact"]
    yield "byte_diff", "cmp", ["-l", "a.bin", "b.bin"]
    yield "byte_diff", "fc", ["/b", "a.bin", "b.bin"]
    yield "csv_copy", "spanpaw", ["write", "failed.csv", "--from", "jobs.csv", "--where",
                              "status = failed", "--report-fields", "job,code"]
    yield "csv_copy", "python", [*PYTHON, COPY]


def decoded_differences(items):
    changes = []
    for row in items:
        at = row["at"]
        if "offsets" in at:
            offsets = at["offsets"]
            check(set(at) == {"offsets"} and offsets == sorted(set(offsets)), "Invalid offsets")
        else:
            offsets = range(at["start"], at["end"])
        left, right = [base64.b64decode(row[k], validate=True) for k in ("left_b64", "right_b64")]
        check(len(left) == len(right) == len(offsets) > 0, "Invalid diff span")
        changes.extend(zip(offsets, left, right, strict=True))
    return changes


def answer(task, tool, data):
    if tool == "cmp":
        return [(int(i) - 1, int(a, 8), int(b, 8))
                for i, a, b in (line.split() for line in data.splitlines())]
    if tool == "fc":
        # fc /b uses zero-based hexadecimal offsets. The first line is localized.
        return [(int(i.rstrip(b":"), 16), int(a, 16), int(b, 16))
                for i, a, b in (line.split() for line in data.splitlines()[1:] if line.strip())]
    if tool == "rg":
        line, excerpt = data.decode("utf8").rstrip("\r\n").split(":", 1)
        return int(line), excerpt
    value = json.loads(data)
    if tool != "spanpaw":
        return value
    check(value["state"] == "done" and not value.get("fragment"), "Incomplete reply")
    if task == "csv_copy":
        check(value["committed"] and value["matches"] == 1 and value["bytes_written"] == 380,
              "Invalid copy receipt")
        return value["value"]
    if task == "byte_diff":
        return decoded_differences(value["items"])
    if task == "rank":
        check(value["exact"] and value["count"] == 3000 and value["other"] == 500
              and value["missing"] == 0, "Incorrect ranking metadata")
        return value["items"]
    item, = value["items"]
    if task == "snippet":
        return item["at"]["line"], item["value"]
    return item["value"]


def capture(argv, root, tool):
    start = time.perf_counter_ns()
    with subprocess.Popen(argv, cwd=root, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        try:
            data, error = proc.communicate(timeout=90)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
            raise
        elapsed = (time.perf_counter_ns() - start) / 1_000_000
        memory = peak_working_set(proc)
        # On Git for Windows, cmp -l can print all 250 differences and exit 0.
        # Each triple is independently validated before a sample is accepted.
        codes = {"cmp": (0, 1), "fc": (1,)}.get(tool, (0,))
        check(proc.returncode in codes and not error,
              f"{Path(argv[0]).name} exit {proc.returncode}: {error[:300]!r}")
    return data, round(elapsed, 3), round(memory / MIB, 3) if memory is not None else None, proc.returncode


def compare(root, args):
    paths = {"spanpaw": args.executable.resolve(strict=True), "python": sys.executable}
    if args.fc and os.name != "nt":
        raise ValueError("--fc requires Windows fc.exe")
    os.environ.pop("RIPGREP_CONFIG_PATH", None)
    for tool in ("jq", "rg", "duckdb", "cmp", "fc"):
        chosen = getattr(args, tool)
        if chosen:
            paths[tool] = shutil.which(chosen)
            check(paths[tool], f"Cannot find {tool}")
    versions = {}
    for key, exe in paths.items():
        if key == "fc":
            versions[key] = f"Windows fc.exe / {platform.version()}"
        else:
            flags = ["-no-agent", "--version"] if key == "duckdb" else ["--version"]
            versions[key] = subprocess.check_output([exe, *flags], cwd=root, timeout=30).decode().splitlines()[0]
    encoder = None
    if args.tokens:
        import tiktoken
        encoder = tiktoken.get_encoding("o200k_base")
        versions.update(tiktoken=tiktoken.__version__, encoding=encoder.name)
    expected = fixtures(root, args.scattered)
    if args.scattered:
        check("cmp" in paths or "fc" in paths, "--scattered needs --cmp or --fc")
        expected = {"byte_diff": expected["byte_diff"]}
    original = (ROOT / "examples/failed.txt").read_bytes()
    output = root / "failed.csv"
    inputs = {p.name: {"bytes": p.stat().st_size, "sha256": hashlib.sha256(p.read_bytes()).hexdigest()}
              for p in sorted(root.iterdir()) if p.is_file()}
    specs = [s for s in commands() if s[1] in paths]
    if args.scattered:
        # Ask for the exact positions and both byte values, including gaps
        # in the source positions. Charge for the explicit packing option.
        specs = [(task, tool, opts + (["--packed"] if tool == "spanpaw" else []))
                 for task, tool, opts in specs if task == "byte_diff"]
    active = {task for task, tool, _ in specs if tool != "spanpaw"}
    specs = [s for s in specs if s[0] in active]
    results = {}
    for task, tool, options in specs:
        argv = [tool, *options]
        results[task, tool] = {"task": task, "tool": tool, "argv": argv, "calls": 1, "samples": []}
        if encoder:
            normalized = json.dumps(argv, ensure_ascii=False, separators=(",", ":"))
            results[task, tool]["argv_tokens"] = len(encoder.encode_ordinary(normalized))
    rng = random.Random(SEED)
    for iteration in range(args.rounds + 1):
        rng.shuffle(specs)
        for task, tool, options in specs:
            raw, ms, mib, code = capture([paths[tool], *options], root, tool)
            check(answer(task, tool, raw) == expected[task], f"Wrong answer for {task} / {tool}")
            if task == "csv_copy":
                check(output.read_bytes() == original, f"Copy differs for {tool}")
                output.unlink()
            if iteration:
                record = results[task, tool]
                check(record.setdefault("exit_code", code) == code, f"Inconsistent exit code for {tool}")
                sample = {"ms": ms, "bytes": len(raw)}
                if mib is not None:
                    sample["peak_mib"] = mib
                if encoder:
                    text = raw.decode("oem" if tool == "fc" else "utf8")
                    sample["stdout_tokens"] = len(encoder.encode_ordinary(text))
                record["samples"].append(sample)
    for r in results.values():
        samples = r["samples"]
        r["median"] = {key: statistics.median(row[key] for row in samples) for key in samples[0]}
        r["p95_ms"] = sorted(row["ms"] for row in samples)[(95 * len(samples) - 1) // 100]
    verified = {task: result for task, result in expected.items() if task in active}
    if "byte_diff" in active:
        changes = verified["byte_diff"]
        verified["byte_diff"] = {"start": changes[0][0], "end": changes[-1][0] + 1,
                                 "mismatches": len(changes)}
        if args.scattered:
            verified["byte_diff"]["stride"] = 262
    if "csv_copy" in active:
        verified["copied_sha256"] = hashlib.sha256(original).hexdigest()
    return {"versions": versions, "system": platform.system(), "machine": platform.machine(),
            "warmups": 1, "rounds": args.rounds, "shuffle_seed": SEED, "inputs": inputs,
            "verified": verified, "results": list(results.values())}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--rounds", type=int, default=15, choices=range(1, 102))
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--tokens", action="store_true")
    parser.add_argument("--scattered", action="store_true",
                        help="Only compare 250 isolated byte changes, with --cmp or --fc")
    for name in ("jq", "rg", "duckdb", "cmp", "fc"):
        parser.add_argument(f"--{name}", help=f"Command name or path for {name}")
    options = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=options.temp_dir, prefix="spanpaw-tasks-") as folder:
        print(json.dumps(compare(Path(folder), options), ensure_ascii=True, indent=2))
