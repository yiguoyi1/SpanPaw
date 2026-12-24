"""Differential checks for one installed SpanPaw build, no external services."""
import argparse
import csv
import gzip
import io
import json
import os
from pathlib import Path
import random
import subprocess
import tempfile
import zipfile

from check_edits import structured_session


def datasets(root, seed):
    """Same logical records in several physical layouts, including multiline cells."""
    rng = random.Random(seed)
    rows = [{"request": i, "service": rng.choice(["web", "api", "worker", "文档"]),
             "status": rng.choice([200, 204, 429, 500, 503, 599]),
             "note": rng.choice(['a,\r\n"b"', "", "事件💬\t二", "web"])}
            for i in range(93)]
    lines = [json.dumps(r, ensure_ascii=False).encode() for r in rows]
    raw = b"\r\n".join(lines)
    (root / "events.jsonl").write_bytes(raw)
    (root / "doc.json").write_bytes(json.dumps({"events": rows}, ensure_ascii=False).encode())
    (root / "events.jsonl.gz").write_bytes(gzip.compress(raw, mtime=0))
    with zipfile.ZipFile(root / "logs.zip", "w", compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr("logs/events.jsonl", raw)
    inputs = [{"resource": "events.jsonl"}, {"resource": "doc.json", "array": "/events"},
              {"resource": "events.jsonl.gz"}, {"resource": "logs.zip", "member": "logs/events.jsonl"}]
    for ext, enc, delim in (("csv", "utf-8-sig", ","), ("tsv", "utf-16-le", "\t"),
                            ("csv", "utf-16-be", ";")):
        stream = io.StringIO(newline="")
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]), delimiter=delim)
        writer.writeheader()
        writer.writerows(rows)
        text = stream.getvalue().removesuffix("\r\n")
        file = root / f"events-{enc}.{ext}"
        file.write_bytes((("\ufeff" if enc.startswith("utf-16") else "") + text).encode(enc))
        inputs.append({"resource": file.name, **({"delimiter": delim} if delim == ";" else {})})
    book = Path(__file__).resolve().parents[1] / "examples"
    for f in ("traffic.xlsx", "incident.zip"):
        (root / f).write_bytes((book / f).read_bytes())
    known = [json.loads(line) for line in (book / "traffic.jsonl").read_bytes().splitlines()]
    expected = [{**r, "status": r["http"]["status"]} for r in known]
    for args in inputs:
        yield args, rows
    for file in ({"resource": "traffic.xlsx"},
                 {"resource": "incident.zip", "member": "reports/traffic.xlsx"}):
        yield {**file, "sheet": "Requests"}, expected


def expand(plan, result):
    assert result["state"] == "done" and not result["committed"]
    assert result["completed"] == len(plan["steps"])
    assert set(result["results"]) == set(plan["return"])
    full = {}
    for step in plan["steps"]:
        key = step["id"]
        if key not in result["results"]:
            continue
        row = result["results"][key]
        if "source_ref" in row:
            ref = row["source_ref"]
            assert ref in full and "version" in result["results"][ref]
            assert set(row) == {"count", "exact", "source_ref"}
            row = {**full[ref], "count": row["count"], "exact": row["exact"]}
        assert row["exact"] and row["version"]
        full[key] = row
    return full


def cli_plan(exe, root, plan):
    raw = subprocess.check_output([exe, "pipeline", "--stdin"], cwd=root,
                                  input=json.dumps(plan, ensure_ascii=False).encode())
    return json.loads(raw)


def cross_check(exe, root, call, args, rows):
    """Compare adjacent counts to direct calls, isolated steps and a Python oracle."""
    cases = [
        ("all", [], lambda r: True),
        ("fail", ["status >= 500"], lambda r: r["status"] >= 500),
        ("web", ["status >= 500", "service = web"], lambda r: r["status"] >= 500 and r["service"] == "web"),
        ("old", ["request < 16"], lambda r: r["request"] < 16),
        ("last", ["request >= 16", "status >= 500"], lambda r: r["request"] >= 16 and r["status"] >= 500),
        ("none", ["status > 599"], lambda r: False),
    ]
    expected = {key: sum(test(r) for r in rows) for key, _, test in cases}
    steps = []
    direct = {}
    for key, conditions, _ in cases:
        query = {**args, "count": True, **({"where": conditions} if conditions else {})}
        item = call("io_query", query)
        assert item["exact"] and item["count"] == expected[key], (key, item)
        direct[key] = item
        steps.append({"op": "query", "id": key, **query, "expect_count": expected[key],
                      **({"if_version_ref": "all"} if steps else {})})
    grouped = {"steps": steps, "return": list(expected)}
    separate = []
    for index, step in enumerate(steps):
        if index:
            separate.append({"op": "inspect", "id": f"barrier{index}", "resource": args["resource"]})
        separate.append(step)
    reference = call("io_pipeline", {**grouped, "steps": separate})["results"]
    for compact in (False, True):
        plan = {**grouped, "compact": compact}
        reply = call("io_pipeline", plan)
        assert cli_plan(exe, root, plan) == reply
        expanded = expand(plan, reply)
        assert expanded == reference
        for key, row in expanded.items():
            for field in ("count", "exact", "version", "sheet", "sheets_not_scanned", "formula_mode", "member"):
                assert row.get(field) == direct[key].get(field), (key, field, row, direct[key])
    # With the first step hidden the remaining group must still be self-contained.
    hidden = {**grouped, "compact": True, "return": list(reversed(list(expected)[1:]))}
    actual = expand(hidden, call("io_pipeline", hidden))
    assert actual == {key: reference[key] for key in hidden["return"]}
    return len(cases)


def verified_edit(root, call):
    source = root / "out/events.jsonl"
    data = (root / "events.jsonl").read_bytes()
    source.write_bytes(data)
    first = json.loads(data.splitlines()[0])
    before = f'"status": {first["status"]}'.encode()
    start = data.index(before) + len(b'"status": ')
    changed = data[:start] + b"418" + data[start + 3:]
    request = {"id": "fix", "op": "edit", "resource": "out/events.jsonl",
               "edits": [{"bytes": f"{start}:{start+3}", "text": "418"}], "backup": "out/original.jsonl"}
    preview = call("io_pipeline", {"steps": [{**request, "dry_run": True}]})
    assert not preview["committed"] and source.read_bytes() == data
    save = {**request, "if_plan": preview["results"]["fix"]["plan"], "verify": True}
    refused = call("io_pipeline", {"steps": [save], "max_scan_bytes": 3 * len(data) - 1}, "SCAN_LIMIT")
    assert not refused["committed"] and source.read_bytes() == data
    assert not (root / "out/original.jsonl").exists()
    result = call("io_pipeline", {"steps": [
        save, {"id": "hits", "op": "query", "resource": "out/events.jsonl",
               "where": ["status = 418"], "return": "ref", "expect_count": 1},
        {"id": "copy", "op": "write", "resource": "out/changed.jsonl", "from_ref": "hits"},
        {"id": "check", "op": "diff", "resource": "out/changed.jsonl", "from_ref": "hits", "expect_equal": True}
    ], "return": ["fix", "copy", "check"]})
    assert result["committed"] == ["fix", "copy"] and result["completed"] == 4
    assert result["results"]["fix"]["verified"] and result["results"]["check"]["equal"]
    assert result["results"]["copy"]["version"] == result["results"]["check"]["version"]
    assert source.read_bytes() == changed and (root / "out/original.jsonl").read_bytes() == data
    assert (root / "out/changed.jsonl").read_bytes() == changed.splitlines(keepends=True)[0]


def check(exe, root, seed):
    (root / "out").mkdir()
    count = sources = 0
    with structured_session(exe, root, "--tools", "inspect,query,search,edit,write,diff,pipeline",
                            "--allow-edit", "--write-root", "out") as call:
        for args, rows in datasets(root, seed):
            try:
                count += cross_check(exe, root, call, args, rows)
            except Exception as exc:
                raise AssertionError(f"Cross-check failed for {args}") from exc
            sources += 1
        verified_edit(root, call)
    return {"seed": seed, "sources": sources, "counts": count,
            "routes": ["direct", "separated", "adjacent", "compact", "hidden_first"],
            "cli_and_mcp": True, "verified_edit_backup_and_export": True}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.getenv("TEST_TMPDIR"))
    parser.add_argument("--seed", type=int, default=96)
    options = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="spanpaw-contract-", dir=options.temp_dir) as tmp:
        print(json.dumps(check(options.binary.resolve(strict=True), Path(tmp), options.seed)))
