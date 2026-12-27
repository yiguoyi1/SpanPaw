"""Execute the skill's JSON examples against an isolated copy of the fixtures.

Only named SpanPaw tools are called. The Markdown never supplies shell commands,
the executable, the workspace or the server's authorizations.
"""
import argparse
import json
import os
import re
import shutil
import tempfile
from pathlib import Path

from check_edits import Workspace, structured_session


ROOT = Path(__file__).resolve().parents[1]
SKILL = ROOT / "skills/query-local-files"
READ = {"io_inspect", "io_read", "io_query", "io_search", "io_diff"}
ALL = READ | {"io_write", "io_edit", "io_pipeline", "io_status"}


def examples(folder):
    main = (folder / "SKILL.md").read_text("utf8")
    refs = re.findall(r"\]\((references/[\w-]+\.md)\)", main)
    assert set(refs) == {"references/reading.md", "references/writing.md"}
    for page in ["SKILL.md", *dict.fromkeys(refs)]:
        text = (folder / page).read_text("utf8")
        for block in re.findall(r"^```json\n(.*?)\n```$", text, re.M | re.S):
            spec = json.loads(block)
            assert set(spec) == {"name", "arguments"} and spec["name"] in ALL, spec
            yield spec["name"], spec["arguments"]


def check(ws, skill):
    fixtures = ("jobs.csv", "settings.json", "incident.zip", "incident.pdf", "incident.pptx",
                "incident.docx", "traffic.xlsx", "traffic.jsonl", "traffic.jsonl.gz",
                "build.log", "old.conf", "new.conf", "latency.ipynb")
    for name in fixtures:
        shutil.copyfile(ROOT / "examples" / name, ws.root / name)
    out = ws.root / "out"
    out.mkdir()
    shutil.copytree(ROOT / 'examples' / 'canary', out / 'canary')
    grants = "inspect,read,query,search,diff,write,edit,pipeline,status"
    with tempfile.TemporaryDirectory(prefix="spanpaw-receipts-", dir=ws.root.parent) as receipts:
        flags = ("--write-root", "out", "--allow-edit", "--receipt-dir", receipts, "--tools", grants)
        with structured_session(ws.binary, ws.root, *flags) as session, structured_session(
            ws.binary, ws.root, "--tools", "inspect,query,pipeline"
        ) as worksheet:
            report = replay(ws, skill, session, worksheet, fixtures, out)
        # The same grants in a fresh process must recover the commit even though the file now exists.
        specs = list(examples(skill))
        write, = [args for tool, args in specs if tool == "io_write" and args.get("idempotency_key")]
        lookup, = [args for tool, args in specs if tool == "io_status"]
        assert lookup == {"idempotency_key": write["idempotency_key"], "check": write["resource"]}
        with structured_session(ws.binary, ws.root, *flags) as reconnected:
            status = reconnected("io_status", lookup)
            assert status["receipt"]["committed"] is True and status["observed"]["state"] == "version_matches"
            retry = reconnected("io_write", write)
            assert retry["replayed"] is True and retry["version"] == status["observed"]["version"]
        assert (out / "summary.txt").read_bytes() == b"ready\n"
        return {**report, "reconnected": True}


def replay(ws, skill, session, worksheet, fixtures, out):
    values, results = {}, []

    def call(tool, args):
        # Run the three worksheet examples with their documented read-only grants.
        limited = (args.get("resource") == "traffic.xlsx" and (args.get("fields") or args.get("packed"))
                   or tool == "io_pipeline" and any(s.get("resource") == "traffic.xlsx" for s in args["steps"]))
        if limited:
            assert tool in {"io_inspect", "io_query", "io_pipeline"}, f"{tool} outside worksheet grants"
        reply = (worksheet if limited else session)(tool, args)
        assert reply.get("state") in {"done", "more"}, (tool, args, reply)
        return reply

    def resolve(obj):
        if isinstance(obj, list):
            return [resolve(x) for x in obj]
        if isinstance(obj, dict):
            return {k: resolve(v) for k, v in obj.items()}
        return values[obj] if isinstance(obj, str) and obj.startswith("<") else obj

    for tool, spec in examples(skill):
        args = resolve(spec)
        reply = call(tool, args)
        results.append((tool, args, reply))
        if tool == "io_pipeline" and args.get("dry_run"):
            assert reply["committed"] == [] and reply["plan"] and reply["apply_scan_bytes"] > 0
            assert set(reply["results"]) == {"routes", "deploy", "worker"}
            assert all(row["change_count"] == 1 and row["bytes_written"] == 0
                       for row in reply["results"].values())
            for path in (ROOT / "examples" / "canary").iterdir():
                assert (out / "canary" / path.name).read_bytes() == path.read_bytes()
        elif tool == "io_pipeline" and args["steps"][0]["op"] == "edit":
            change = reply["results"]["change"]
            if args["steps"][0].get("dry_run"):
                assert reply["committed"] == [] and change["change_count"] == 1
                assert change["bytes_written"] == 0 and not (out / "watch.before").exists()
                assert (out / "watch.log").read_bytes() == b"ready\nstep=43\n"
                values["<change.plan>"] = change["plan"]
            else:
                check = reply["results"]["check"]
                assert reply["committed"] == ["change"] and change["verified"]
                assert check["count"] == 1 and check["exact"] and check["version"] == change["version"]
                assert (out / "watch.before").read_bytes() == b"ready\nstep=43\n"
        if tool == "io_read" and args.get("since") == "end":
            assert reply["start"] == reply["end"] == 6 and reply["text"] == ""
            values["<log.version>"] = reply["version"]
            values["<log.checkpoint>"] = reply["checkpoint"]
        elif tool == "io_write" and args.get("strategy") == "direct":
            assert reply["range_verified"] and reply["committed"]
            assert reply["previous_bytes"] == 6 and reply["bytes_written"] == 8
            values["<append.version>"] = reply["version"]
        elif tool == "io_read" and "since" in args:
            assert reply["version"] == values["<append.version>"]
            assert (reply["start"], reply["end"], reply["text"]) == (6, 14, "step=42\n")
        if tool == "io_read" and args["resource"] == "incident.zip" and "cells" in args:
            values["<read.version>"] = reply["version"]
        if tool in {"io_edit", "io_write"} and args.get("dry_run"):
            assert reply["committed"] is False and reply["bytes_written"] == 0
            if args.get("replace"):
                assert reply["change_count"] == len(args["replace"]) == 2
                assert reply["spans"] == [[34, 43, 7], [74, 79, 4]]
            elif reply["mode"] == "image":
                assert (reply["width"], reply["height"], reply["change_count"]) == (4, 6, 3)
                assert reply["format"] == "webp" and not reply["metadata_copied"]
            else:
                assert reply["change_count"] == 1, (args, reply)
            if "output" in args:
                assert not (ws.root / args["output"]).exists()
            if "backup" in args:
                assert not (ws.root / args["backup"]).exists()
            values["<preview.plan>"] = reply["plan"]
        elif tool in {"io_edit", "io_write"}:
            assert reply["committed"] is True and reply["version"]
            if args.get("verify"):
                assert reply["verified"]
            if "backup" in args:
                assert reply["changed"] and reply["backup_version"]
                values["<edit.version>"] = reply["version"]
                values["<edit.backup_version>"] = reply["backup_version"]
        elif args.get("full"):
            assert reply["state"] == "more"
            version = reply["version"]
            data = bytearray()
            while True:
                assert reply["version"] == version and reply["start"] == len(data)
                data.extend(reply["text"].encode())
                assert reply["end"] == len(data) and reply["end"] > reply["start"]
                if reply["state"] == "done":
                    break
                reply = call(tool, dict(args, cursor=reply["next"]))
            assert data == (ws.root / args["resource"]).read_bytes()

    def find(tool, **criteria):
        match, = [r for t, a, r in results if t == tool and criteria.items() <= a.items()]
        return match

    assert (out / "watch.log").read_bytes() == b"ready\nstep=44\n"
    assert {t for t, _, _ in results} == ALL
    receipt = find("io_status", check="out/summary.txt")
    saved = find("io_write", resource="out/summary.txt")
    assert receipt["receipt"]["committed"] is True and receipt["receipt"]["state"] == "done"
    assert receipt["observed"] == {"state": "version_matches", "version": saved["version"]}
    log = find("io_read", resource="build.log", packed=True)
    assert log["first_line"] == 2 and log["state"] == "done"
    assert log["items"] == (ws.root / "build.log").read_text("utf8").splitlines()[1:4]
    packed = find("io_query", resource="traffic.jsonl", packed=True)
    assert packed["columns"] == ["row", "value"]
    assert packed["value_fields"] == ["request", "/http/status", "service"]
    assert packed["items"][0] == [1, [0, 503, "api"]]
    assert len(packed["items"]) == 24 and packed["state"] == "done"
    updated = find("io_edit", reuse=True, verify=True)
    assert updated["resource"] == "out/build.log" and updated["verified"]
    original_log = (ws.root / "build.log").read_bytes()
    assert (out / "build.log").read_bytes() == original_log.replace(b"ERROR", b"WARN").replace(b"telemetry", b"metrics")
    counted = find("io_pipeline", **{"return": ["failed", "recent", "web"]})
    assert counted["completed"] == 3 and counted["committed"] == []
    assert {k: v["count"] for k, v in counted["results"].items()} == {"failed": 6, "recent": 2, "web": 1}
    assert all(v["exact"] and v["version"] for v in counted["results"].values())
    assert len({v["version"] for v in counted["results"].values()}) == 1
    flow = find("io_pipeline", **{"return": ["save", "check"]})
    assert flow["committed"] == ["save"] and flow["completed"] == 3
    saved = flow["results"]["save"]
    compared = flow["results"]["check"]
    assert saved["matches"] == 6 and saved["bytes_written"] == 321
    assert compared["equal"] and compared["version"] == saved["version"]
    assert (out / "failed.jsonl").read_bytes() == b"".join(
        row for row in (ws.root / "traffic.jsonl").read_bytes().splitlines(keepends=True)
        if json.loads(row)["http"]["status"] >= 500)
    assert find("io_read", resource=".")["items"][0]["kind"] == "file"
    assert find("io_inspect", resource="jobs.csv", fields=True)["fields"]["status"] == ["string"]
    book = find("io_inspect", resource="traffic.xlsx", capabilities=True)
    assert book["sheet"] == "Requests" and book["sheets_not_scanned"] == 1
    assert book["fields"]["status"] == ["number"] and "query" in book["operations"]
    assert book["packed_views"] == {"query": ["records"]}
    assert book["operations"]["pipeline"]["query"] == ["count", "sheet"]
    packed_book = find("io_query", resource="traffic.xlsx", packed=True)
    assert packed_book["columns"] == ["row", "value"]
    assert packed_book["items"] == [[22, {"request": 20, "service": "web", "status": 503, "source_line": 21}]]
    sheet_counts = find("io_pipeline", compact=True)
    assert sheet_counts["committed"] == [] and sheet_counts["completed"] == 2
    anchor = sheet_counts["results"]["failure"]
    assert anchor["count"] == 6 and anchor["exact"] and anchor["version"]
    assert anchor["sheet"] == "Requests" and anchor["sheets_not_scanned"] == 1
    assert sheet_counts["results"]["webOnly"] == {"count": 1, "exact": True, "source_ref": "failure"}
    tree = find("io_search", glob="*.conf")
    assert tree["files"] == 2 and tree["state"] == "done"
    assert [(hit["at"]["path"], hit["at"]["line"]) for hit in tree["items"]] == [
        ("new.conf", 2), ("old.conf", 2)]
    assert all(hit["version"] and hit["context"]["before"] for hit in tree["items"])
    totals = find("io_search", count=True, contains="failed")["items"]
    assert [r["resource"] for r in totals] == ["traffic.jsonl", "jobs.csv"]
    assert all(r["state"] == "done" and r["exact"] and r["version"] for r in totals)
    assert [r["count"] for r in totals] == [0, 1]
    batch = find("io_search", locations=True)["items"]
    assert all(r["state"] == "done" for r in batch)
    assert [len(r["items"]) for r in batch] == [1, 2, 2, 4, 4]
    assert find("io_read", cells="A1:D1")["items"][0]["value"]["C"] == "status"
    assert find("io_read", rows="2")["items"][0]["value"]["request"] == 0
    assert find("io_read", path="/paths/reports~1daily")["items"][0]["value"] == "artifacts"
    line = find("io_read", lines="21")["items"][0]
    assert line["at"]["line"] == 21 and json.loads(line["value"])["http"]["status"] == 503
    assert find("io_search", reverse=True)["items"][0]["at"]["from_end"] == 3
    counts = find("io_query", count_by="service")
    assert counts["exact"] and (counts["count"], counts["missing"], counts["other"]) == (6, 0, 1)
    assert find("io_read", full=True)["state"] == "more"
    assert find("io_diff", resource="old.conf")["items"][0]["at"] == {"start": 8, "end": 9}
    cells = [r["items"][0]["value"]["C"] for t, a, r in results
             if t == "io_read" and a.get("cells") == "C22"]
    assert cells == [503, 200], cells
    review = find("io_edit", dry_run=True, output="out/review.zip")
    assert review["changes"] == [{"before": 503, "after": 200, "sheet": "Requests", "cell": "C22"}]
    assert review["recalculation_required"] and review["formula_cells"] == 9
    row = find("io_write", resource="out/failed.txt")
    start, end = row["at"]["start"], row["at"]["end"]
    assert row["matches"] == 1 and row["value"] == {"job": "build-cli", "code": "E0308"}
    assert (out / "failed.txt").read_bytes() == (ws.root / "jobs.csv").read_bytes()[start:end]
    assert find("io_edit", output="out/reviewed.csv")["changes"][0]["row"] == 2
    assert find("io_read", path="/targets/0/name")["items"][0]["value"] == "canary"
    for ext, selector in (("docx", "paragraphs"), ("pptx", "slides"), ("pdf", "pages")):
        second = call("io_read", {"resource": f"out/notes.{ext}", selector: "2"})
        assert "Status 503" in second["items"][0]["value"], second
    typed = call("io_read", {"resource": "out/new.xlsx", "sheet": "清单", "cells": "A1:D1"})
    assert typed["items"][0]["value"] == {"A": "001", "B": "=1+1", "C": True, "D": 123.5}
    restored = find("io_diff", resource="out/settings.json")
    assert restored["state"] == "done" and not restored["items"]
    original = (ws.root / "settings.json").read_bytes()
    assert (out / "before.json").read_bytes() == (out / "settings.json").read_bytes() == original
    for name in fixtures:
        assert (ws.root / name).read_bytes() == (ROOT / "examples" / name).read_bytes()
    return {"examples": len(results), "tools": sorted(ALL), "restored": True, "cells": cells}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--skill", type=Path, default=SKILL)
    parser.add_argument("--temp-dir", default=os.getenv("TEST_TMPDIR"))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="spanpaw-skill-", dir=args.temp_dir) as tmp:
        report = check(Workspace(Path(tmp), args.binary.resolve(strict=True)), args.skill)
    if args.skill.resolve() == SKILL.resolve():
        n = report["examples"]
        for page, label in (("README.md", f"{n} 个 Skill 示例"),
                            ("README.en.md", f"{n} tested skill examples")):
            if f"[{label}](tools/check_skill.py)" not in (ROOT / page).read_text("utf8"):
                raise ValueError(f"{page}: expected the current skill example count ({n})")
    print(json.dumps(report))


if __name__ == "__main__":
    main()
