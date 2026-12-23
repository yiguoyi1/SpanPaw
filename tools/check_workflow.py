"""Verify the record handoff in the tool comparison on a temporary report copy.

Python 3.10+ and spanpaw suffice. Pass --rg, --jq and --tokens to measure the
other command outputs and count ordinary o200k_base tokens with tiktoken.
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


REPORT = "examples/tool-comparison-v0.1.3.jsonl"
CASE = "rg_last_buffered"
FIELDS = ["case", "tool_median_ms", "tool_p95_ms"]
QUERY = ["query", REPORT, "--select", ",".join(FIELDS), "--offsets"]
PAGED = [*QUERY, "--max-bytes", "512", "--max-tokens", "224"]
FIND = [*QUERY, "--where", f"case = {CASE}", "--max-tokens", "128"]


def check(condition, message):
    if not condition:
        raise ValueError(message)


def run(root, command, code=0):
    proc = subprocess.run(command, cwd=root, capture_output=True, timeout=20)
    if proc.returncode != code or proc.stderr:
        raise RuntimeError((command[0], proc.returncode, proc.stderr[:500], proc.stdout[:500]))
    return proc.stdout


def expected_rows(data):
    rows = []
    start = 0
    for row, line in enumerate(data.splitlines(keepends=True), 1):
        obj = json.loads(line)
        at = {"row": row, "start": start, "end": start + len(line)}
        rows.append({"at": at, "value": {field: obj[field] for field in FIELDS}})
        start += len(line)
    return rows


def measure(raw, enc, cap=None):
    sizes = {"bytes": len(raw)}
    if enc:
        sizes["tokens"] = len(enc.encode_ordinary(raw.decode("utf-8")))
        check(cap is None or sizes["tokens"] <= cap, "Token budget exceeded")
    return sizes


def project_jq(root, jq):
    query = f'select(.case=="{CASE}") | {{row:input_line_number,{",".join(FIELDS)}}}'
    return run(root, [jq, "-bc", query, REPORT])


def captured(raw, enc, cap=None):
    return {**measure(raw, enc, cap), "stdout": raw.decode("utf-8")}


def short_lookup(root, args, enc):
    settings = "examples/settings.json"
    data = (Path(__file__).resolve().parents[1] / settings).read_bytes()
    (root / settings).write_bytes(data)
    expected = json.loads(data)["targets"][0]["features"]
    raw = run(root, [args.executable, "read", settings, "--view", "node",
                     "--path", "/targets/0/features", "--max-tokens", "128"])
    page = json.loads(raw)
    check(page["state"] == "done" and len(page["items"]) == 1
          and page["items"][0]["value"] == expected, "Wrong JSON field")
    results = {"spanpaw": captured(raw, enc, 128)}
    if args.jq:
        raw = run(root, [args.jq, "-bc", ".targets[0].features", settings])
        check(json.loads(raw) == expected, "jq JSON field mismatch")
        results["jq"] = captured(raw, enc)
    return results


def compare(root, args, enc, raw, item, original):
    at = item["at"]
    results = {"spanpaw": captured(raw, enc, 128)}
    if args.rg:
        pattern = f'"case":"{CASE}"'
        line = run(root, [args.rg, "--no-config", "--color", "never", "--no-heading",
                          "--no-filename", "-n", "-b", "-F", "--", pattern, REPORT])
        check(line == f"{at['row']}:{at['start']}:".encode() + original, "rg line mismatch")
        results["rg"] = captured(line, enc)
    if args.jq:
        line = project_jq(root, args.jq)
        check(json.loads(line) == {"row": at["row"], **item["value"]}, "jq field mismatch")
        results["jq"] = captured(line, enc)
    return results


def paginate(root, exe, enc, expected, version):
    pages, rows, cursors = [], [], []
    while True:
        extra = ["--cursor", cursors[-1]] if cursors else []
        raw = run(root, [exe, *PAGED, *extra])
        page = json.loads(raw)
        check(len(raw) <= 512 and page["version"] == version, "Page size or version mismatch")
        check("fragment" not in page and page["items"], "Expected complete records")
        rows.extend(page["items"])
        check(rows == expected[:len(rows)], "Missing, repeated or altered records")
        pages.append({**measure(raw, enc, 224), "rows": [i["at"]["row"] for i in page["items"]],
                      "state": page["state"]})
        if page["state"] == "done":
            check(page["next"] is None and rows == expected, "Incomplete final page")
            break
        check(page["state"] == "more" and page["next"] and page["next"] not in cursors,
              "Missing or repeated cursor")
        cursors.append(page["next"])
    check(cursors, "Expected multiple pages")
    return pages, cursors[0]


def verify(root, args, enc):
    exe = args.executable
    data = (Path(__file__).resolve().parents[1] / REPORT).read_bytes()
    source = root / REPORT
    source.parent.mkdir()
    source.write_bytes(data)
    rows = expected_rows(data)
    check(len(rows) == 16, "Expected the bundled 16-case timing report")
    hit, = (item for item in rows if item["value"]["case"] == CASE)

    def spanpaw(command, code=0):
        return json.loads(run(root, [exe, *command], code))

    raw = run(root, [exe, *FIND])
    page = json.loads(raw)
    check(page["state"] == "done" and page["items"] == [hit], "Wrong source record")
    at = page["items"][0]["at"]
    record = data[at["start"]:at["end"]]
    outputs = compare(root, args, enc, raw, hit, record)
    pages, cursor = paginate(root, exe, enc, rows, page["version"])
    limited = spanpaw([*FIND, "--max-scan-bytes", "2048"], 5)
    absent = spanpaw([*QUERY, "--where", "case = no_such_case"])
    check(limited["state"] == "partial" and limited["items"] == [] and limited["next"] is None,
          "Incomplete scan reported as conclusive")
    check(absent["state"] == "done" and absent["items"] == [], "Expected a complete miss")

    def copy(name, code=0):
        command = [exe, "write", name, "--from", REPORT, "--bytes", f"{at['start']}:{at['end']}",
                   "--if-source-version=" + page["version"],
                   "--expect-bytes", str(at["end"] - at["start"])]
        return run(root, command, code)

    receipt_raw = copy("row.jsonl")
    receipt = json.loads(receipt_raw)
    copied = (root / "row.jsonl").read_bytes()
    check(receipt["committed"] and copied == record, "Copied bytes differ")
    obj = json.loads(copied)
    # The archived 0.1.3 report retains its original column names.
    for key in ("tool", "agentio"):
        values = obj[key + "_ms"]
        check(len(values) == 30 and round(statistics.median(values), 4) == obj[key + "_median_ms"],
              "Could not reproduce a median from the copied samples")

    existing = json.loads(copy("row.jsonl", 4))
    check(existing["error"]["code"] == "EXISTS" and not existing["committed"]
          and (root / "row.jsonl").read_bytes() == record, "Existing copy changed")
    # Prepend one record only inside this temporary directory.
    source.write_bytes(b'{"case":"preface"}\n' + data)
    stale = spanpaw([*PAGED, "--cursor", cursor], 4)
    conflict = json.loads(copy("stale.jsonl", 4))
    check(stale["error"]["code"] == "STALE_CURSOR", "Old page cursor accepted")
    check(conflict["error"]["code"] == "VERSION_CONFLICT" and not conflict["committed"]
          and not (root / "stale.jsonl").exists(), "Stale copy was published")
    new_hit, = spanpaw(FIND)["items"]
    check(new_hit["at"]["row"] == at["row"] + 1 and new_hit["value"] == hit["value"],
          "Fresh query did not find the shifted record")
    result = {
        "executable": run(root, [exe, "--version"]).decode("utf-8").strip(),
        "control": short_lookup(root, args, enc),
        "input": {"path": REPORT, "sha256": hashlib.sha256(data).hexdigest(), **measure(data, enc)},
        "case": CASE, "outputs": outputs, "pages": pages,
        "scan": {"first_2048_bytes": limited["state"], "absent_full_scan": absent["state"]},
        "copy": {**at, "bytes": len(copied), "identical": copied == record,
                 "timings": len(obj["tool_ms"]) + len(obj["agentio_ms"]),
                 "existing_destination": existing["error"]["code"],
                 "receipt": captured(receipt_raw, enc)},
        "after_insert": {"cursor": stale["error"]["code"], "copy": conflict["error"]["code"],
                         "created": (root / "stale.jsonl").exists(), "fresh_row": new_hit["at"]["row"]},
    }
    if enc:
        # These are separate responses. Count each one with its own trailing newline.
        result["copy"]["query_and_receipt_tokens"] = (
            outputs["spanpaw"]["tokens"] + result["copy"]["receipt"]["tokens"]
        )
    if args.jq:
        lookup = f"select(input_line_number=={at['row']}) | .case"
        old = json.loads(run(root, [args.jq, "-bc", lookup, REPORT]))
        check(old == rows[at["row"] - 2]["value"]["case"], "Unexpected case at old row number")
        result["after_insert"]["jq_by_old_row"] = old
        fresh = json.loads(project_jq(root, args.jq))
        check(fresh == {"row": new_hit["at"]["row"], **hit["value"]}, "Fresh jq query mismatch")
        result["after_insert"]["jq_by_case_row"] = fresh["row"]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--temp-dir", type=Path, help="Parent of the disposable test directory")
    parser.add_argument("--rg", help="Path or command name for ripgrep")
    parser.add_argument("--jq", help="Path or command name for jq")
    parser.add_argument("--tokens", action="store_true", help="Count output with tiktoken")
    args = parser.parse_args()
    args.executable = args.executable.resolve(strict=True)
    for name in ("rg", "jq"):
        value = getattr(args, name)
        if value:
            located = shutil.which(value)
            if not located:
                parser.error(f"Cannot find {value}")
            setattr(args, name, Path(located).resolve(strict=True))
    enc = None
    if args.tokens:
        import tiktoken
        enc = tiktoken.get_encoding("o200k_base")
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-check-") as tmp:
        result = verify(Path(tmp), args, enc)
    if enc:
        result["tokenizer"] = {"encoding": enc.name, "tiktoken": tiktoken.__version__}
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
