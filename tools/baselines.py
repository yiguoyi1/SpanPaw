"""Compare shared CLI results with ripgrep, Python and optionally jq and DuckDB.

For compatibility, console columns use "before" for the selected tool and "after"
for SpanPaw. Use --samples to save per-run milliseconds with explicit tool names.
Only shared fields are checked for equality, not the additional SpanPaw metadata.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile

from benchmark import LAST, LINE, MIB, cli, fixture, peak_working_set
from compare import compare
from workloads import early_log, table


PYTHON_FILTER = """
import csv, json, sys
name = sys.argv[1]
with open(name, encoding="utf-8", newline="") as f:
    if name.endswith(".csv"):
        source = csv.reader(f)
        header = next(source)
        state, ident, ms = (header.index(k) for k in ("state", "id", "ms"))
    else:
        source = map(json.loads, f)
        state, ident, ms = "state", "id", "ms"
    hits = [{"at": {"row": i}, "value": {"id": row[ident], "ms": row[ms]}}
            for i, row in enumerate(source, 1) if row[state] == "error"]
print(json.dumps(hits, separators=(",", ":")))
"""


def capture(root, args, codes=(0,)):
    with subprocess.Popen(args, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        output, error = proc.communicate(timeout=180)
        if proc.returncode not in codes or error:
            raise RuntimeError((proc.returncode, error[:512]))
        return output, peak_working_set(proc)


def positioned(row, start, content):
    # This benchmark generates only LF-terminated UTF-8 lines without a BOM.
    return {"at": {"line": row, "start": start, "end": start + len(content) + 1},
            "value": content.decode("utf-8")}


def variable_log(path, mib):
    """Seeded LF records of varying lengths with multilingual text."""
    rng = random.Random(79)
    lines = []
    for i in range(4096):
        text = rng.choice(("running", "连接成功", "deploy 🧪", "écriture terminée"))
        suffix = rng.randbytes(rng.randrange(8, 144)).hex()
        lines.append(f"INFO worker-{i} {text} trace={suffix}\n".encode())
    block = b"".join(lines)
    blocks, tail = divmod(mib * MIB, len(block))
    with path.open("xb") as out:
        for _ in range(blocks):
            out.write(block)
        count = blocks * len(lines)
        for line in lines:
            if len(line) > tail:
                break
            out.write(line)
            count += 1
            tail -= len(line)
        at = out.tell()
        hit = "ERROR 最后一步失败，任务中止 🧯".encode()
        out.write(hit + b"\n")
    return [positioned(count + 1, at, hit)]


def program(name):
    path = shutil.which(name)
    if not path:
        raise FileNotFoundError(f"CLI executable not found: {name}")
    return Path(path).resolve(strict=True)


def run(args, root):
    exe = args.executable.resolve(strict=True)
    rg = program(args.rg)
    jq = program(args.jq) if args.jq else None
    duckdb = program(args.duckdb) if args.duckdb else None
    samples = []
    rng = random.Random(179)
    log = "build.log"
    fixture(root / log, args.mib)
    rows = args.mib * MIB // len(LINE)

    def agent(command, state):
        page, peak = cli(exe, root, command)
        if page["state"] != state or not page["version"] or bool(page["next"]) != (state == "more"):
            raise ValueError(page)
        return page["items"], peak

    def pair(case, tool, name, baseline, command, expected, state="done"):
        stats, times = compare(case, [baseline, lambda: agent(command, state)], args.runs, rng,
                               check=lambda result: result == expected)
        if args.samples:
            record = dict(case=case, tool=tool, input_bytes=(root / name).stat().st_size,
                          runs=args.runs)
            for label, key, values in zip(("tool", "spanpaw"), ("before", "after"), times):
                record[label + "_ms"] = [round(v, 6) for v in values]
                record[label + "_median_ms"] = stats[key + "_ms"]
                record[label + "_p95_ms"] = stats[key + "_p95_ms"]
                if key + "_peak_mib" in stats:
                    record[label + "_peak_mib"] = stats[key + "_peak_mib"]
            samples.append(record)

    def grep(name, needle, limit, buffered):
        command = [rg, "--no-config", "--color", "never", "--no-heading", "--no-filename",
                   "--line-number", "--byte-offset", "--fixed-strings"]
        if buffered:
            command.append("--no-mmap")
        if limit:
            command.extend(["--max-count", str(limit)])
        output, peak = capture(root, [*command, "--", needle, name], (0, 1))
        items = []
        for line in output.splitlines():
            row, start, value = line.split(b":", 2)
            items.append(positioned(int(row), int(start), value))
        return items, peak

    first = [positioned(i + 1, i * len(LINE), LINE[:-1]) for i in range(3)]
    last = [positioned(rows, (rows - 1) * len(LINE), LAST[:-1])]
    early_log(root / "early.log", args.mib)
    early = [positioned(1, 0, LAST[:-1])]
    variable = variable_log(root / "variable.log", args.mib)
    for label, name, needle, limit, expected in [
            ("rg_first", log, "INFO", 3, first),
            ("rg_early", "early.log", "FINAL_MARKER", 1, early),
            ("rg_last", log, "FINAL_MARKER", None, last),
            ("rg_missing", log, "NEVER_FOUND", None, []),
            ("rg_variable", "variable.log", "任务中止", None, variable)]:
        command = ["search", name, "--contains", needle, "--offsets"]
        if limit == 1:
            command.append("--first")
        elif limit:
            command.extend(["--limit", str(limit)])
        for buffered in (False, True):
            case = label + ("_buffered" if buffered else "")
            pair(case, "rg --no-mmap" if buffered else "rg", name,
                 lambda: grep(name, needle, limit, buffered), command, expected,
                 "more" if limit == 3 else "done")

    def script(name):
        value, peak = capture(root, [sys.executable, "-I", "-B", "-S", "-c", PYTHON_FILTER, name])
        return json.loads(value), peak

    def projected(cmd):
        # Both tools emit one compact JSON object per hit. Preserve row IDs and value types.
        data, peak = capture(root, cmd)
        records = (json.loads(line) for line in data.splitlines() if line)
        return [{"at": {"row": row.pop("row_id")}, "value": row} for row in records], peak

    def sql(kind):
        # Give DuckDB the requested JSON columns and types up front. No extension or index.
        scan = ("read_csv('sample.csv', header=true, all_varchar=true, delim=',')"
                if kind == "csv" else
                "read_ndjson('sample.jsonl', columns={id:'VARCHAR',state:'VARCHAR',ms:'BIGINT'})")
        query = (f"SELECT ordinality AS row_id, id, ms FROM {scan} WITH ORDINALITY "
                 "WHERE state = 'error'")
        return projected([duckdb, "-no-agent", "-no-init", "-batch", "-jsonlines",
                          ":memory:", query])

    for kind in ("csv", "jsonl"):
        name = "sample." + kind
        table(root / name, args.rows, kind)
        command = ["query", name, "--where", "state = error", "--select", "id,ms"]
        expected = [{"at": {"row": args.rows},
                     "value": {"id": "job-007", "ms": "812" if kind == "csv" else 812}}]
        pair("python_" + kind, "Python", name, lambda: script(name), command, expected)
        if duckdb:
            pair("duckdb_" + kind, "DuckDB", name, lambda: sql(kind), command, expected)
        if jq and kind == "jsonl":
            filt = 'select(.state == "error") | {row_id: input_line_number, id, ms}'
            pair("jq_jsonl", "jq", name, lambda: projected([jq, "-c", filt, name]),
                 command, expected)

    if jq:
        name = "settings.json"
        shutil.copyfile(Path(__file__).resolve().parents[1] / "examples" / name, root / name)
        pointer = "/targets/0/name"

        def field():
            output, peak = capture(root, [jq, "-c", ".targets[0].name", name])
            return [{"at": {"path": pointer}, "value": json.loads(output)}], peak

        pair("jq_field", "jq", name, field, ["read", name, "--path", pointer],
             [{"at": {"path": pointer}, "value": "desktop"}])

    if args.samples:
        with args.samples.open("x", encoding="utf-8", newline="\n") as output:
            for row in samples:
                print(json.dumps(row, separators=(",", ":")), file=output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--rg", default="rg")
    parser.add_argument("--jq", help="Also compare jq on JSON and JSONL.")
    parser.add_argument("--duckdb", help="Also compare DuckDB CLI 2.0 on CSV and JSONL.")
    parser.add_argument("--samples", type=Path, help="New JSONL file for all measured pairs.")
    parser.add_argument("--runs", type=int, default=30)
    parser.add_argument("--rows", type=int, default=100000)
    parser.add_argument("--mib", type=int, default=200)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    options = parser.parse_args()
    if min(options.runs, options.rows, options.mib) < 1:
        parser.error("Sizes and repetitions must be positive.")
    if options.samples and options.samples.exists():
        parser.error("--samples requires a new path.")
    with tempfile.TemporaryDirectory(prefix="spanpaw-baselines-", dir=options.temp_dir) as folder:
        run(options, Path(folder))
