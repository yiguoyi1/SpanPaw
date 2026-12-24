"""Replay the bundled incident under CLI and MCP using disposable inputs only."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from check_edits import structured_session


EXAMPLES = Path(__file__).resolve().parents[1] / "examples"
PLAN = "examples/prove-20.json"
GUARDED = "examples/check-citation.json"
OUTPUT = "request-20.jsonl"
TOOLS = "inspect,read,search,query,write,diff,pipeline"
RECORD = b'{"request":20,"service":"web","http":{"status":503}}\n'
# State, number completed, failed step, error code, committed step IDs.
CASES = {
    "match": ("done", 13, None, None, ["save"]),
    "cell": ("error", 4, "sheet", "MATCH_COUNT", []),
    "id": ("error", 8, "event", "MATCH_COUNT", []),
    "order": ("partial", 12, "by_line", "CONTENT_MISMATCH", ["save"]),
    "exists": ("error", 10, "save", "EXISTS", []),
}


def inputs(exe, root, case, name=PLAN):
    folder = root / "examples"
    folder.mkdir()
    shutil.copyfile(EXAMPLES / Path(name).name, root / name)
    log = (EXAMPLES / "traffic.jsonl").read_bytes()
    rows = log.splitlines(keepends=True)
    assert rows[20] == RECORD and len(RECORD) == 53
    if case == "id":
        rows[20] = RECORD.replace(b'"request":20,', b'"request":90,')
    if case == "order":
        rows[20], rows[21] = rows[21], rows[20]
    assert sum(json.loads(row)["http"]["status"] == 503 for row in rows) == 6
    (folder / "traffic.jsonl").write_bytes(b"".join(rows))
    archive = EXAMPLES / "incident.zip"
    if case == "cell":
        # Introduce a disagreement in a temporary copy. Keep the packaged ZIP intact.
        shutil.copyfile(archive, root / "input.zip")
        args = [exe, "edit", "input.zip", "--member", "reports/traffic.xlsx",
                "--sheet", "Requests", "--cells", "C22", "--json", "200",
                "--output", "examples/incident.zip"]
        dry = json.loads(subprocess.check_output([*args, "--dry-run", "--show-changes"], cwd=root))
        assert not dry["committed"] and dry["changes"] == [
            {"before": 503, "after": 200, "sheet": "Requests", "cell": "C22"}]
        saved = json.loads(subprocess.check_output([*args, "--if-plan", dry["plan"], "--verify"], cwd=root))
        assert saved["verified"] and saved["committed"]
        assert (root / "input.zip").read_bytes() == archive.read_bytes()
    else:
        shutil.copyfile(archive, folder / "incident.zip")


def replay(exe, root, case, mcp, before_write=False):
    root.mkdir()
    path = GUARDED if before_write else PLAN
    inputs(exe, root, case, path)
    plan = json.loads((root / path).read_bytes())
    expected = CASES[case]
    checks = ["by_id", "by_line"]
    if before_write:
        assert plan["steps"][9]["expect_same_ranges"] == "event"
        checks = ["by_id"]
        if case == "match":
            expected = ("done", 12, None, None, ["save"])
        elif case == "order":
            expected = ("error", 9, "line21", "RANGE_MISMATCH", [])
    assert len(plan["steps"]) == 11 + len(checks) and plan["max_tokens"] == 256
    original = [s["resource"] for s in plan["steps"]]
    assert original == ["examples/incident.zip"] * 6 + ["examples/traffic.jsonl"] * 4 + [OUTPUT] * (1 + len(checks))
    assert [s["op"] for s in plan["steps"]] == [
        "inspect", "search", "search", "search", "query", "query", "query",
        "query", "query", "read", "write"] + ["diff"] * len(checks)
    if mcp:
        (root / "out").mkdir()
        for step in plan["steps"][10:]:
            step["resource"] = "out/" + OUTPUT
    dest = root / plan["steps"][-1]["resource"]
    if case == "exists":
        dest.write_bytes(b"keep me\n")
    before = {p: p.read_bytes() for p in root.rglob("*") if p.is_file()}
    code = expected[3]
    if mcp:
        with structured_session(exe, root, "--tools", TOOLS, "--write-root", "out") as call:
            data = call("io_pipeline", plan, code)
    else:
        run = subprocess.run([exe, "pipeline", "--file", path], cwd=root, capture_output=True, timeout=40)
        data = json.loads(run.stdout)
        assert (run.returncode == 0) == (code is None), (case, data)
    actual = data["state"], data["completed"], data.get("failed"), data.get("error", {}).get("code"), data["committed"]
    assert actual == expected, (path, case, mcp, actual)
    if data["committed"]:
        before[dest] = RECORD
    assert before == {p: p.read_bytes() for p in root.rglob("*") if p.is_file()}
    if code is None:
        results = data["results"]
        assert set(results) == {"save", *checks}
        receipt = results["save"]
        assert receipt["matches"] == 1 and receipt["committed"] and receipt["bytes_written"] == len(RECORD)
        for key in checks:
            check = results[key]
            assert check["equal"] and check["version"] == receipt["version"]
            assert check["other_version"] == receipt["source"]["version"]
    summary = {key: data[key] for key in ("state", "completed", "committed")}
    if code:
        summary.update(failed=data["failed"], error=data["error"]["code"])
    else:
        summary["bytes"] = data["results"]["save"]["bytes_written"]
    return summary


def check(exe, root, before_write=False):
    results = {}
    for case in CASES:
        results[case] = replay(exe, root / ("cli-" + case), case, False, before_write)
        assert replay(exe, root / ("mcp-" + case), case, True, before_write) == results[case]
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.getenv("TEST_TMPDIR"))
    parser.add_argument("--before-write", action="store_true", help="Exercise the 12-step position check before writing (v0.9.7+)")
    options = parser.parse_args()
    if not __debug__:
        parser.error("Enable Python assertions to validate results")
    with tempfile.TemporaryDirectory(dir=options.temp_dir, prefix="spanpaw-proof-") as tmp:
        print(json.dumps(check(options.binary.resolve(strict=True), Path(tmp), options.before_write)))
