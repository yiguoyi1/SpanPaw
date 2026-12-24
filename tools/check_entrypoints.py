"""Check first-run examples and the cost of the current agent interfaces.

All writes are made in a fresh temporary directory. Never execute commands
from Markdown. Only the fixed arguments below are run. --tokens independently
recounts the checked snapshot. --measure prints a candidate snapshot on stdout.
"""
from __future__ import annotations

import argparse
import base64
import csv
import hashlib
import io
import json
from pathlib import Path
import re
import shutil
import tempfile
import zipfile

from check_examples import META, ROOT, cli, command, moving_record, original
from check_workflow import check

PAGES = ["README.md", "README.en.md"]
SKILL = ROOT / "skills/query-local-files"
QUERY = ('query examples/traffic.xlsx --where "service = web" --where "status >= 500" '
         '--select request,status,source_line --compact')
CELL = 'read examples/incident.zip --member reports/traffic.xlsx --cells A22:D22 --compact'
HINT = 'inspect examples/incident.zip --member reports/traffic.xlsx --edit-hints'
LINE = 'read examples/traffic.jsonl.gz --lines 21 --offsets --compact'
COPY = 'write failed.txt --from examples/jobs.csv --where "status = failed" --report-fields job,code --max-tokens 160'
DEFAULT = 'search examples/traffic.xlsx --contains error_rate --count --compact'
SECOND = 'search examples/traffic.xlsx --sheet Services --contains error_rate --locations --compact'
CONFIG = 'mcp --root examples --print-config --client codex'
MEMBER = "reports/traffic.xlsx"
MCP_QUERY = {"name": "io_query", "arguments": {
    "resource": "traffic.xlsx", "where": ["service = web", "status >= 500"],
    "select": ["request", "status", "source_line"], "compact": True}}
PROFILES = {
    "default": [], "read": ["--tools", "read"], "query": ["--tools", "query"],
    "create": ["--write-root", "out"], "edit": ["--write-root", "out", "--allow-edit"],
    "find": ["--tools", "read,search", "--structured-only"],
    "edit_only": ["--write-root", "out", "--allow-edit", "--tools", "edit", "--structured-only"],
    "verified_export": ["--write-root", "out", "--tools", "query,diff,write,pipeline"],
}


def compact(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode()


def rpc(exe, root, options, *calls):
    req = b"".join(compact({"jsonrpc": "2.0", "id": i, "method": method,
                            "params": {"_meta": META, **params}}) + b"\n"
                   for i, (method, params) in enumerate(calls, 1))
    frames = command(exe, root, "mcp", "--root", ".", *options, stdin=req)
    replies = [json.loads(line) for line in frames.splitlines()]
    check([r["id"] for r in replies] == list(range(1, len(calls) + 1)), "Missing MCP reply")
    return [reply["result"] for reply in replies]


def interfaces(exe, root, version, recount):
    recorded = ROOT / "examples" / f"agent-interface-v{version}.json"
    if recount:
        import tiktoken
        enc = tiktoken.get_encoding("o200k_base")
    else:
        previous = json.loads(recorded.read_bytes())

    def metric(label, raw):
        digest = hashlib.sha256(raw).hexdigest()
        if recount:
            tokens = len(enc.encode_ordinary(raw.decode("utf8")))
        else:
            tokens = previous["costs"][label]["tokens"]
        return {"bytes": len(raw), "sha256": digest, "tokens": tokens}

    brief = command(exe, root, "help", "--agent")
    costs = {"agent": metric("agent", brief),
             "skill": metric("skill", (SKILL / "SKILL.md").read_bytes()),
             "llms": metric("llms", (ROOT / "llms.txt").read_bytes())}
    profiles = {}
    for key, options in PROFILES.items():
        listed, info = rpc(exe, root, options, ("tools/list", {}), ("server/discover", {}))
        tools = listed["tools"]
        names = [t["name"] for t in tools]
        profiles[key] = {"args": options, "tools": names}
        check(("io_pipeline" in names) == (key == "verified_export"), key)
        if "--tools" in options:
            selected = options[options.index("--tools") + 1].split(",")
            check(sorted(names) == sorted("io_" + op for op in selected), f"Wrong grants for {key}")
        else:
            check(("io_write" in names) == ("--write-root" in options), key)
        check(("io_edit" in names) == ("--allow-edit" in options), key)
        costs[key] = metric(key, compact(tools))
        costs[key + "_instructions"] = metric(key + "_instructions", info["instructions"].encode())
    # Keep the price of the extra tool distinct from the full array or a request.
    for key, grants in {
        "pipeline_search": ["--tools", "search,pipeline"],
        "pipeline_export": ["--write-root", "out", "--tools", "query,search,write,diff,pipeline"],
    }.items():
        options = [*grants, "--structured-only"]
        listed, = rpc(exe, root, options, ("tools/list", {}))
        descriptor, = [t for t in listed["tools"] if t["name"] == "io_pipeline"]
        profiles[key] = {"args": options, "measured_tool": "io_pipeline"}
        costs[key] = metric(key, compact(descriptor))
    check(300 <= costs["agent"]["tokens"] <= 500, "Agent brief outside its budget")
    check(costs["skill"]["tokens"] <= 700, "Move detailed skill recipes to references")
    check(costs["default"]["tokens"] <= 2500 and costs["edit"]["tokens"] <= 4096,
          "Check MCP tool descriptions and schema sizes")
    check(costs["find"]["tokens"] < costs["default"]["tokens"] * .6
          and costs["edit_only"]["tokens"] < costs["edit"]["tokens"] * .35,
          "Review the small tool sets for search or guarded edits")
    return recorded, {"version": version, "encoding": "o200k_base",
                      "templates": brief.count(b"\nspanpaw "), "profiles": profiles, "costs": costs}


def verify_short_calls(exe, root):
    """Replay the development recipes on disposable copies of the bundled samples."""
    samples = root / "examples"
    source = (samples / "build.log").read_bytes()
    page = cli(exe, root, "read", "examples/build.log", "--lines", "2-4", "--packed", "--compact")
    check(page["first_line"] == 2 and page["items"] == source.decode().splitlines()[1:4]
          and page["state"] == "done", "Guide line numbers changed")
    args = ["edit", "examples/build.log", "--output", "reviewed.log", "--replace", "ERROR", "WARN",
            "--replace", "telemetry", "metrics", "--compact"]
    preview = cli(exe, root, *args, "--dry-run")
    copy = root / "reviewed.log"
    check(not copy.exists() and not preview["committed"] and preview["change_count"] == 2
          and preview["spans"] == [[34, 43, 7], [74, 79, 4]] and preview["result_bytes"] == 183,
          "Unexpected two-pair preview")
    receipt = cli(exe, root, *args, "--if-plan", preview["plan"], "--verify")
    expected = source.replace(b"ERROR", b"WARN").replace(b"telemetry", b"metrics")
    check(receipt["verified"] and receipt["committed"] and copy.read_bytes() == expected
          and (samples / "build.log").read_bytes() == source, "Wrong copy after reviewed edit")
    for profile in ("find", "edit_only"):
        flags = PROFILES[profile]
        config = command(exe, root, "mcp", "--root", "examples", *flags, "--print-config", "--client", "codex")
        check(all(compact(flag) in config for flag in flags), f"Incomplete {profile} configuration")
    return {"lines": len(page["items"]), "verified_copy_bytes": len(expected)}


def check_payloads(snapshot, table):
    version = snapshot["version"]
    path = ROOT / "examples" / f"agent-cost-v{version}.json"
    data = json.loads(path.read_bytes())
    check(data["version"] == version and data["encoding"] == snapshot["encoding"]
          and data["edit_calls"] == 2 and data["edit_rounds"] >= 5, "Stale tool payload report")

    def row(entries):
        text = "| " + " | ".join(map(str, entries)) + " |"
        check(text in table, f"Stale measurement in docs/benchmarks.md. Expected {text}")

    for file, tool in (("tools/check_examples.py", "rg"), ("src/read.rs", "rg"), ("examples/traffic.jsonl", "jq")):
        r = data["reads"][file]
        row([f"`{file}`", r["items"], r["objects"]["total"], r["packed"]["total"], f"`{tool}` {r[tool]['total']}"])
        if tool == "rg":
            values = [r[k + "_350"] for k in ("objects", "packed")]
            row([f"`{file}`", *[f"{v['calls']} / {v['total']}" for v in values]])
    for label, result in data["mcp_query"].items():
        row([f"`{label}`", result["input"], result["structured"], result["reply_bytes"], result["reply_tokens"]])
    for n in ("1", "8", "24", "64"):
        e = data["edits"][n]
        row([n, e["python"]["total"], e["edits"]["total"], e["pairs"]["total"],
             e["reuse"]["total"], e["compact"]["total"], e["compact"]["apply_input"]])


def check_costs(snapshot):
    table = (ROOT / "docs/benchmarks.md").read_text("utf8")
    check_payloads(snapshot, table)
    costs = snapshot["costs"]
    for key, label in (("agent", "help --agent"), ("skill", "skills/query-local-files/SKILL.md"),
                       ("llms", "llms.txt"), ("read", "--tools read"), ("query", "--tools query"),
                       ("default", None), ("create", "--write-root out"),
                       ("edit", "--write-root out --allow-edit"),
                       ("find", " ".join(PROFILES["find"])),
                       ("edit_only", " ".join(PROFILES["edit_only"])),
                       ("verified_export", "--write-root out --tools query,diff,write,pipeline")):
        title = f"\x60{label}\x60" if label else "默认只读 / Default read-only"
        extra = costs.get(key + "_instructions", {}).get("tokens", "—")
        expected = f"| {title} | {costs[key]['tokens']} | {extra} |"
        check(expected in table, f"Stale interface table in docs/benchmarks.md. Expected {expected}")
    for key in ("pipeline_search", "pipeline_export"):
        options = " ".join(snapshot["profiles"][key]["args"])
        expected = f"| \x60{options}\x60 | {costs[key]['bytes']} | {costs[key]['tokens']} |"
        check(expected in table, f"Stale tool cost in docs/benchmarks.md. Expected {expected}")
    agent = (ROOT / "docs/agent-use.md").read_text("utf8")
    check(len(re.findall(rf"(?<!\d){costs['agent']['tokens']} tokens?\b", agent)) >= 2,
          "Check the bilingual agent brief sizes in docs/agent-use.md")


def check_pages(snapshot):
    baseline = None
    for page in (*PAGES, "llms.txt"):
        raw = (ROOT / page).read_text("utf8")
        flat = re.sub(r"\s*[\x60\\]\n\s+", " ", raw)
        prefix = "spanpaw " if page == "llms.txt" else ".\\spanpaw.exe "
        for args in (QUERY, CELL, LINE):
            check(prefix + args in flat, f"Missing quickstart command in {page}: {args}")
        if page == "llms.txt":
            continue
        for args in (COPY, DEFAULT, SECOND, CONFIG, HINT, "help --agent"):
            check(prefix + args in flat, f"Missing example in {page}: {args}")
        blocks = re.findall(r"^\x60{3}([\w-]*)\n(.*?)\n\x60{3}$", raw, re.M | re.S)
        check(blocks and raw.count("\x60" * 3) == len(blocks) * 2, f"Unpaired code fence in {page}")
        if baseline is None:
            baseline = blocks
        check(blocks == baseline, "Code samples differ between the two homepages")
        snippets = [json.loads(s) for lang, s in blocks if lang == "json"]
        check(MCP_QUERY in snippets, f"Missing MCP example in {page}")
        if snapshot:
            for args in ("search README.md README.en.md --contains 'Requests!C22' --first --locations --compact",
                         f"read examples/agent-interface-v{snapshot['version']}.json --path /costs/agent/tokens --compact",
                         "query examples/scaling-v0.8.0-dev.1.json --array /cases --pointers "
                         '--where "/job = json_edit_64" --select /rows,/changes,/milliseconds/spanpaw_cli/median '
                         '--offsets --compact'):
                check(prefix + args in flat, f"Missing repository example in {page}: {args}")
            for key in ("agent", "skill", "default", "read", "create", "edit", "find", "edit_only",
                        "pipeline_search", "pipeline_export"):
                n = snapshot["costs"][key]["tokens"]
                check(re.search(rf"(?<!\d){n} tokens?\b", raw), f"Stale {key} cost in {page}")


def verify_repository(exe, snapshot):
    """Cross-check the two homepages and the cited reports against the original bytes."""
    result = cli(exe, ROOT, "search", *PAGES, "--contains", "Requests!C22", "--first",
                 "--locations", "--compact")
    check(result["state"] == "done" and [x["resource"] for x in result["items"]] == PAGES,
          "Missing README search results")
    locations = {}
    for hit in result["items"]:
        name = hit["resource"]
        raw = (ROOT / name).read_bytes()
        item, = hit["items"]
        at = item["at"]
        start, end = at["start"], at["end"]
        first = raw.index(b"Requests!C22")
        check(hit["state"] == "done" and hit["version"] and hit["first"]
              and start <= first < end and at["line"] == raw[:first].count(b"\n") + 1
              and raw[start:end] == raw.splitlines(keepends=True)[at["line"] - 1],
              f"First location is wrong in {name}")
        locations[name] = at["line"]

    def scalar(report, pointer, expected):
        page = cli(exe, ROOT, "read", report, "--path", pointer, "--compact")
        check(page["state"] == "done" and page["items"] == [{"at": {"path": pointer}, "value": expected}],
              f"Unexpected value in {report} at {pointer}")

    scalar(f"examples/agent-interface-v{snapshot['version']}.json", "/costs/agent/tokens",
           snapshot["costs"]["agent"]["tokens"])
    report = "examples/edits-v0.8.0-dev.1.json"
    edits = json.loads((ROOT / report).read_bytes())["documents"]["results"]
    for key, stage in [("xlsx/sp_version", "including_inspect"), ("xlsx/py_stage", "total")]:
        expected = edits[key][stage]["p50"]
        scalar(report, f"/documents/results/{key.replace('/', '~1')}/{stage}/p50", expected)
        for page in PAGES:
            check(f"\x60{expected}\x60" in (ROOT / page).read_text("utf8"), f"Stale p50 in {page}")

    report = "examples/scaling-v0.8.0-dev.1.json"
    fields = "/rows,/changes,/milliseconds/spanpaw_cli/median"
    page = cli(exe, ROOT, "query", report, "--array", "/cases", "--pointers",
               "--where", "/job = json_edit_64", "--select", fields, "--offsets", "--compact")
    record, = page["items"]
    at = record["at"]
    raw = (ROOT / report).read_bytes()
    cases = json.loads(raw)["cases"]
    (row, case), = [(n, c) for n, c in enumerate(cases, 1) if c["job"] == "json_edit_64"]
    median = case["milliseconds"]["spanpaw_cli"]["median"]
    check(page["state"] == "done" and at["row"] == row
          and json.loads(raw[at["start"]:at["end"]]) == case
          and record["value"] == {"/rows": case["rows"], "/changes": case["changes"],
                                  "/milliseconds/spanpaw_cli/median": median},
          "Lost row, fields or original bytes in the benchmark query")
    for name in PAGES:
        raw = (ROOT / name).read_text("utf8")
        check(any(str(median) in line and f"{case['rows']:,}" in line
                  and str(case["changes"]) in line and str(row) in line
                  for line in raw.splitlines()), f"Stale scaling example in {name}")
    return {"lines": locations, "record": row, "milliseconds": median}


def read_examples(exe):
    """The read-only calls use the same examples root as the first-run config."""
    files = ["incident.docx", "incident.pdf", "incident.pptx", "traffic.xlsx", "traffic.jsonl"]
    image = "brand/spanpaw-cover.png"
    calls = [
        ("search", files, {"contains": "web", "locations": True, "compact": True}),
        ("read", files[4], {"full": True, "compact": True}),
        ("read", files[1], {"pages": "2"}),
        ("read", files[0], {"paragraphs": "8-10"}),
        ("read", files[2], {"slides": "3"}),
        ("read", "incident.zip", {"member": MEMBER, "cells": "A22:D22"}),
        ("read", image, {"max_edge": 480}),
        ("read", image, {"view": "image"}),
    ]
    requests = [{"name": "io_" + op, "arguments": {"resource": path, **options}}
                for op, path, options in calls]
    root = ROOT / "examples"
    replies = rpc(exe, root, [], *(("tools/call", req) for req in requests))
    check(all(not r["isError"] and r["structuredContent"]["state"] == "done" for r in replies),
          "Unexpected read error in the guides")
    matches, log, pdf, doc, deck, book, small, original_image = [r["structuredContent"] for r in replies]
    check([m["resource"] for m in matches["items"]] == files
          and [len(m["items"]) for m in matches["items"]] == [1, 2, 2, 4, 4], "Unexpected file hits")
    check(log["text"].encode() == (root / files[4]).read_bytes() and pdf["items"][0]["at"]["page"] == 2
          and [p["value"] for p in doc["items"]] == ["api", "3", "0, 4, 8"]
          and deck["items"][0]["at"]["slide"] == 3 and book["items"][0]["value"]["C"] == 503,
          "Incorrect document positions")
    check((small["width"], small["height"]) == (480, 160) and original_image["size_bytes"] == 1987922,
          "Image sizes changed")

    def image_bytes(reply):
        block, = [part for part in reply["content"] if part["type"] == "image"]
        return base64.b64decode(block["data"], validate=True)

    preview, full = map(image_bytes, replies[-2:])
    check(preview.startswith(b"\x89PNG\r\n\x1a\n") and len(preview) == small["image_bytes"],
          "Expected a preview image block")
    check(full == (root / image).read_bytes(), "The original image bytes changed")
    return requests


def verify_guides(exe, root):
    """Replay the guides under the three documented MCP profiles."""
    for name in ("build.log", "traffic.jsonl", "events.csv", "probes.csv"):
        shutil.copyfile(ROOT / "examples" / name, root / name)
    out = root / "out"
    out.mkdir()
    export = ["--write-root", "out", "--tools", "query,write"]
    edit = ["--write-root", "out", "--allow-edit", "--tools", "inspect,edit"]
    calls = read_examples(exe)

    def call(profile, tool, target, *, version=None, **options):
        args = {"resource": target, **options}
        request = {"name": "io_" + tool, "arguments": args}
        calls.append(request)
        if version is not None:
            request = {"name": request["name"], "arguments": {**args, "if_source_version": version}}
        reply, = rpc(exe, root, profile, ("tools/call", request))
        result = reply["structuredContent"]
        check(not reply["isError"] and result["state"] == "done", f"Guide call failed: {tool} {target}")
        return result

    probes = call([], "query", "probes.csv", no_header=True, delimiter=";",
                  where=["col2 >= 500"], select=["col1", "col2"])
    check([item["at"]["row"] for item in probes["items"]] == [1, 3], "Headerless first row was lost")
    groups = call([], "query", "traffic.jsonl", where=["/http/status >= 500"], pointers=True,
                  count_by="service", limit=2, compact=True)
    check(groups["exact"] and groups["count"] == 6 and groups["other"] == 1
          and groups["items"] == [{"count": 3, "value": "api"}, {"count": 2, "value": "worker"}],
          "Wrong 5xx ranking")
    log = call([], "read", "build.log", view="lines", range={"first": 3, "last": 5}, max_bytes=512)
    check([item["at"]["line"] for item in log["items"]] == [3, 4, 5]
          and "error[E0308]" in log["items"][1]["value"], "Unexpected log range")
    copy = call(export, "write", "out/failed.txt", **{"from": "jobs.csv"},
                where=["status = failed"], report_fields=["job", "code"])
    check(copy["committed"] and copy["matches"] == 1 and copy["bytes_written"] == 380
          and (out / "failed.txt").read_bytes() == (root / "jobs.csv").read_bytes()[46:426], "CSV export")
    event = call(export, "query", "events.csv", where=["stage = build"], select=["run"],
                 offsets=True, max_bytes=512)
    check(event["items"] == [{"at": {"row": 2, "start": 34, "end": 91}, "value": {"run": "a18"}}],
          "Unexpected event range")
    saved = call(export, "write", "out/selected.csv", **{"from": "events.csv"}, bytes="34:91",
                 if_source_version="<query.version>", version=event["version"], expect_bytes=57)
    check(saved["committed"] and saved["bytes_written"] == 57
          and (out / "selected.csv").read_bytes() == (root / "events.csv").read_bytes()[34:91],
          "Event bytes differ")
    preview = call(edit, "edit", "jobs.csv", where=["job = build-cli"], field="status", text="reviewed",
                   output="out/reviewed.csv", dry_run=True, show_changes=True)
    check(preview["changes"][0]["before"] == "failed" and preview["changes"][0]["after"] == "reviewed"
          and preview["bytes_written"] == 0 and not preview["committed"] and not (out / "reviewed.csv").exists(),
          "Unexpected preview")
    for name in ("guide.md", "guide.zh-CN.md"):
        doc = (ROOT / "docs" / name).read_text("utf8")
        samples = [json.loads(x) for x in re.findall(r"^\x60{3}json\n(.*?)\n\x60{3}$", doc, re.M | re.S)]
        check(len(samples) == len(calls) and all(item in samples for item in calls),
              f"Guide MCP requests changed in {name}. Check the replay cases.")
        for flags in (export, edit):
            config = "mcp --root examples " + " ".join(flags) + " --print-config"
            check(config in doc, f"Missing profile in {name}: {config}")
    return {"profiles": 3, "calls": len(calls), "copy_bytes": saved["bytes_written"]}


def try_examples(exe, root, rg, jq, office):
    import shlex

    def run(template):
        # Only split the fixed constants above, never user or document input.
        return cli(exe, root, *shlex.split(template))

    samples = root / "examples"
    samples.mkdir()
    for name in ("traffic.xlsx", "traffic.jsonl.gz", "incident.zip", "jobs.csv"):
        shutil.copyfile(ROOT / "examples" / name, samples / name)
    report = {}
    found = run(QUERY)
    sheet, = found["items"]
    check(found["state"] == "done" and found["sheet"] == "Requests"
          and sheet == {"at": {"row": 22}, "value": {"request": 20, "status": 503, "source_line": 21}},
          "Unexpected workbook result")
    via_mcp, = rpc(exe, samples, [], ("tools/call", MCP_QUERY))
    check(via_mcp["structuredContent"]["items"] == [sheet], "CLI and MCP disagree")
    cell, = run(CELL)["items"]
    line, = run(LINE)["items"]
    check(cell["value"] == {"A": 20, "B": "web", "C": 503, "D": 21}
          and line["at"] == {"start": 1074, "end": 1127, "line": 21}
          and json.loads(line["value"]) == {"http": {"status": 503}, "request": 20, "service": "web"},
          "ZIP or gzip position mismatch")
    first, second = run(DEFAULT), run(SECOND)
    check(first["state"] == "done" and first["count"] == 0 and first["exact"]
          and first["sheet"] == "Requests" and first["sheets_not_scanned"] == 1
          and second["sheet"] == "Services" and second["items"] == [{"at": {"row": 1}}],
          "Unexpected sheet coverage")
    report["trace"] = {"request": 20, "cell": "Requests!C22", "line": 21, "status": 503}
    config = command(exe, root, *CONFIG.split())
    check(b"spanpaw" in config and b"--root" in config and b"--allow-edit" not in config,
          "Unexpected config")
    jobs = (samples / "jobs.csv").read_bytes()
    receipt = run(COPY)
    data = (root / "failed.txt").read_bytes()
    # csv.reader.line_num gives physical record boundaries for this UTF-8 LF fixture.
    parts = jobs.splitlines(keepends=True)
    rows = csv.DictReader(io.StringIO(jobs.decode(), newline=""))
    _ = rows.fieldnames
    start = rows.line_num
    hits = []
    for row in rows:
        if row["status"] == "failed":
            hits.append((row, b"".join(parts[start:rows.line_num])))
        start = rows.line_num
    (row, expected), = hits
    check(receipt["committed"] and receipt["matches"] == 1
          and receipt["value"] == {k: row[k] for k in ("job", "code")}
          and "mismatched types" not in str(receipt) and receipt["bytes_written"] == len(data) == 380
          and data == expected == jobs[46:426] and data.count(b"\n") == 11, "CSV evidence mismatch")
    report["csv"] = {"physical_lines": 11, "bytes": len(data), "fields": receipt["value"],
                     "sha256": hashlib.sha256(data).hexdigest()}
    if rg:
        raw = command(rg, root, "--no-config", "failed", "examples/jobs.csv")
        check(raw == data.splitlines(keepends=True)[0] and len(raw) == 55, "Unexpected rg output")
        report["csv"]["rg"] = {"version": command(rg, root, "--version").decode().splitlines()[0],
                               "bytes": len(raw)}
    report["json"] = original(exe, root, jq)
    if jq:
        report["json"]["jq"] = command(jq, root, "--version").decode().strip()
    report["guard"] = moving_record(exe, root)
    metadata = run(HINT)
    hint = metadata["edit_hint"]["preview"]
    check(hint["if_version"] == metadata["version"] and hint["member"] == MEMBER
          and hint["dry_run"] and hint["cells"] == "A1" and hint["text"] == "<text>",
          "Unexpected ZIP edit template")
    report["zip"] = workbook(exe, root, office)
    report["guide"] = verify_guides(exe, samples)
    return report


def workbook(exe, root, office):
    archive = root / "examples/incident.zip"
    before = archive.read_bytes()
    out = root / "review.zip"
    args = ["edit", "examples/incident.zip", "--member", MEMBER, "--sheet", "Requests",
            "--cells", "C22", "--json", "200", "--output", out.name]
    preview = cli(exe, root, *args, "--dry-run", "--show-changes")
    check(not preview["committed"] and not out.exists() and preview["bytes_written"] == 0
          and preview["change_count"] == 1 and preview["formula_cells"] == 9
          and preview["recalculation_required"]
          and preview["changes"] == [{"before": 503, "after": 200, "sheet": "Requests", "cell": "C22"}],
          "Incorrect ZIP preview")
    receipt = cli(exe, root, *args, "--if-plan", preview["plan"])
    check(receipt["committed"] and archive.read_bytes() == before, "Original ZIP changed")
    selected = cli(exe, root, "read", out.name, "--member", MEMBER, "--sheet", "Requests", "--cells", "C22")
    check(selected["items"][0]["value"]["C"] == 200, "Saved cell is not numeric 200")
    with zipfile.ZipFile(archive) as src, zipfile.ZipFile(out) as dst:
        others = set(src.namelist()) - {MEMBER}
        check(len(others) == 4 and set(src.namelist()) == set(dst.namelist())
              and all(src.read(n) == dst.read(n) for n in others), "Unexpected ZIP changes")
        result = {"old": 503, "new": 200, "unchanged_members": 4, "formula_cells": 9}
        if office:
            import openpyxl

            def inspect(data, cached):
                book = openpyxl.load_workbook(io.BytesIO(data), data_only=cached)
                try:
                    return (book["Requests"]["C22"].value,
                            {c.coordinate: c.value for row in book["Services"] for c in row})
                finally:
                    book.close()

            old, a = inspect(src.read(MEMBER), False)
            new, b = inspect(dst.read(MEMBER), False)
            _, cached = inspect(dst.read(MEMBER), True)
            formulas = [k for k, v in a.items() if str(v).startswith("=")]
            check((old, new) == (503, 200) and len(formulas) == 9 and a == b
                  and all(cached[k] is None for k in formulas), "Unexpected Excel data or formula cache")
            result["openpyxl"] = openpyxl.__version__
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--rg", type=Path, help="Optional ripgrep executable")
    parser.add_argument("--jq", type=Path, help="Optional jq executable")
    parser.add_argument("--office", action="store_true", help="Read back the ZIP with openpyxl")
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument("--tokens", action="store_true", help="Recount using tiktoken")
    actions.add_argument("--measure", action="store_true", help="Print interface snapshot only, needs tiktoken")
    actions.add_argument("--published", action="store_true", help="Only check shared examples with v0.7.1")
    args = parser.parse_args()
    exe = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="spanpaw-start-", dir=args.temp_dir) as tmp:
        root = Path(tmp)
        (root / "out").mkdir()
        name, version = command(exe, root, "--version").decode().split()
        check(name == "spanpaw" and re.fullmatch(r"\d+\.\d+\.\d+(?:-dev\.\d+)?", version),
              "Unexpected version")
        snapshot = None
        if args.published:
            check(version == "0.7.1", "Use the v0.7.1 executable for --published")
        else:
            recorded, snapshot = interfaces(exe, root, version, args.tokens or args.measure)
            if args.measure:
                print(json.dumps(snapshot, indent=2))
                return
            check(snapshot == json.loads(recorded.read_bytes()), "Agent entry points changed. Review --measure.")
        report = try_examples(exe, root, args.rg and args.rg.resolve(strict=True),
                              args.jq and args.jq.resolve(strict=True), args.office)
        check_pages(snapshot)
        if snapshot:
            check_costs(snapshot)
            report["repository"] = verify_repository(exe, snapshot)
            report["short_calls"] = verify_short_calls(exe, root)
        print(json.dumps({"version": version, "verified": report}, sort_keys=True))


if __name__ == "__main__":
    main()
