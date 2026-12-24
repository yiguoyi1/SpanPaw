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


def layout_checks(exe, root, call):
    """Use the on-disk records as an independent oracle for later step references."""
    expected = "1;失败\r\n2;失败".encode("utf-16-le")
    original = b"\xff\xfe" + "id;state\r\n".encode("utf-16-le") + expected
    (root / "input.csv").write_bytes(original)
    request = {"id": "pick", "resource": "input.csv", "op": "query", "delimiter": ";",
               "where": ["state = 失败"], "return": "ref", "expect_count": 2}
    for transport in ("cli", "mcp"):
        name = f"out/{transport}.data"
        copy = {"id": "copy", "resource": name, "op": "write", "from_ref": "pick", "include_header": False}
        a = {"id": "first", "resource": name, "op": "query", "count": True}
        invalid = call("io_pipeline", {"steps": [request, copy, dict(a, pointers=True)]}, "INVALID_ARGUMENT")
        assert invalid["completed"] == 0 and invalid["committed"] == [] and not (root / name).exists()
        plan = {"steps": [request, copy, a, {"op": "inspect", "id": "info", "resource": name},
                          dict(a, id="second", if_version_ref="info", where=["col2 = 失败"]),
                          dict(a, id="third", if_version_ref="second")],
                "return": ["copy", "first", "second", "third"]}
        result = cli_plan(exe, root, plan) if transport == "cli" else call("io_pipeline", plan)
        assert result["committed"] == ["copy"] and result["completed"] == 6
        answers = result["results"]
        assert all(answers[k]["exact"] and answers[k]["count"] == 2
                   and answers[k]["version"] == answers["copy"]["version"] for k in ("first", "second", "third"))
        assert (root / name).read_bytes() == expected

    change = {"id": "update", "op": "edit", "resource": "out/mcp.data", "backup": "out/before.data",
              "as": "csv", "no_header": True, "delimiter": ";", "encoding": "utf-16le",
              "where": ["col1 = 1"], "field": "col2", "text": "完成"}
    preview = call("io_pipeline", {"steps": [dict(change, dry_run=True)]})
    save = dict(change, if_plan=preview["results"]["update"]["plan"], verify=True)
    wanted = {"id": "after", "op": "query", "resource": "out/mcp.data", "count": True,
              "where": ["col2 = 完成"], "expect_count": 1}
    old = dict(wanted, id="before", resource=change["backup"], where=["col2 = 失败"], expect_count=2)
    result = call("io_pipeline", {"steps": [save, wanted, old], "return": ["update", "after", "before"]})
    assert result["committed"] == ["update"]
    answers = result["results"]
    assert answers["update"]["verified"]
    assert answers["update"]["backup_version"] == answers["before"]["version"]
    assert answers["update"]["version"] == answers["after"]["version"]
    assert (root / change["backup"]).read_bytes() == expected
    assert (root / change["resource"]).read_bytes() == "1;完成\r\n2;失败".encode("utf-16-le")
    assert (root / "input.csv").read_bytes() == original


def worksheet_receipt(root, call):
    """Implicit sheet names must fit a realistic budget, without weakening tiny ones."""
    out = "out/evidence.csv"
    body = {"steps": [
        {"id": "rows", "op": "query", "resource": "input.csv", "delimiter": ";", "return": "ref"},
        {"id": "save", "op": "write", "resource": out, "from_ref": "rows"},
        {"id": "log", "op": "query", "resource": "traffic.xlsx", "count": True},
        {"id": "web", "op": "query", "resource": "traffic.xlsx", "where": ["service = web", "status >= 500"],
         "count": True, "if_version_ref": "log"}
    ], "return": ["save", "log", "web"]}
    refused = call("io_pipeline", dict(body, max_bytes=245), "BUDGET_TOO_SMALL")
    assert not refused["committed"] and not (root / out).exists()
    result = call("io_pipeline", dict(body, max_bytes=1200, max_tokens=430))
    assert result["committed"] == ["save"] and result["completed"] == 4
    total, web = (result["results"][k] for k in ("log", "web"))
    assert total["count"] == 24 and web["count"] == 1 and total["version"] == web["version"]
    assert total["sheet"] == web["sheet"] == "Requests" and web["sheets_not_scanned"] == 1
    assert (root / out).read_bytes() == (root / "input.csv").read_bytes()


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
        layout_checks(exe, root, call)
        worksheet_receipt(root, call)
    return {"seed": seed, "sources": sources, "counts": count,
            "routes": ["direct", "separated", "adjacent", "compact", "hidden_first"],
            "cli_and_mcp": True, "verified_edit_backup_and_export": True,
            "reopened_headerless_and_backup": True, "implicit_sheet_budget": True}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.getenv("TEST_TMPDIR"))
    parser.add_argument("--seed", type=int, default=96)
    options = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="spanpaw-contract-", dir=options.temp_dir) as tmp:
        print(json.dumps(check(options.binary.resolve(strict=True), Path(tmp), options.seed)))
