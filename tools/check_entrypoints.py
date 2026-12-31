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
RECIPES = ["docs/recipes.zh-CN.md", "docs/recipes.md"]
REPORTS = ["docs/results.zh-CN.md", "docs/results.md"]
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
# Fixed argv for the examples in both languages. Never run input read from Markdown.
MANUAL = {
    "intro_read": "read examples/build.log --lines 1-3",
    "intro_search": "search examples/build.log --contains ERROR --first",
    "samples": "inspect examples/traffic.jsonl --fields --sample-rows 3",
    "latest": "search examples/build.log --contains ERROR --reverse --first --context 1",
    "snippet": "search examples/build.log --contains E0308 --snippet 6",
    "first": "read examples/build.log --limit 2 --save-next build-p2.spanpaw",
    "resume": "next build-p2.spanpaw",
    "folder": "write reports --kind directory --dry-run",
    "binary": "write sample.bin --base64 QUJD --max-input-bytes 3 --dry-run",
    "text": "write note.txt --text OK --encoding utf-16le --bom --dry-run",
    "csv": "write failed.csv --from examples/jobs.csv --where status=failed --expect-matches 1 --include-header --dry-run",
    "remove": "edit examples/build.log --lines 4 --delete --dry-run",
    "pipe": "pipeline --stdin --max-ranges 1",
    "parallel": "mcp --root examples --tools read,search --parallel-reads --print-config",
    "diff": "diff examples/old.conf examples/new.conf --packed --compact",
}
FIND_PLAN = {"steps": [{"id": "hits", "op": "search", "resource": "examples/build.log",
                        "contains": "ERROR", "return": "ref", "expect_count": 1}]}
PACKED = {
    "lines": "read examples/build.log --lines 2-4 --packed --compact",
    "hits": "search examples/build.log --contains ERROR --offsets --packed --compact",
    "table": "query examples/traffic.jsonl --pointers --select request,/http/status,service --packed --compact",
    "edit": "edit examples/build.log --replace ERROR WARN --replace telemetry metrics --compact --dry-run",
}
EDIT_PLAN = {"steps": [{"id": "fix", "op": "edit", "resource": "examples/build.log",
                        "replace": [["ERROR", "WARN"], ["telemetry", "metrics"]],
                        "compact": True, "dry_run": True}]}

MCP_QUERY = {"name": "io_query", "arguments": {
    "resource": "traffic.xlsx", "where": ["service = web", "status >= 500"],
    "select": ["request", "status", "source_line"], "compact": True}}
PROFILES = {
    "default": [], "read": ["--tools", "read"], "query": ["--tools", "query"],
    "create": ["--write-root", "out"], "edit": ["--write-root", "out", "--allow-edit"],
    "find": ["--tools", "read,search", "--structured-only"],
    "edit_only": ["--write-root", "out", "--allow-edit", "--tools", "edit", "--structured-only"],
    "verified_export": ["--write-root", "out", "--tools", "query,diff,write,pipeline"],
    "recover": ["--write-root", "out", "--tools", "write,status", "--receipt-dir", "receipts"],
}


def compact(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode()


def rpc(exe, root, options, *calls):
    req = b"".join(compact({"jsonrpc": "2.0", "id": i, "method": method,
                            "params": {"_meta": META, **params}}) + b"\n"
                   for i, (method, params) in enumerate(calls, 1))
    data = "."
    if "--receipt-dir" in options:
        data = "data"
        (root / data / "out").mkdir(parents=True, exist_ok=True)
        (root / "receipts").mkdir(exist_ok=True)
    frames = command(exe, root, "mcp", "--root", data, *options, stdin=req)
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


def verify_manual(exe, root):
    """Check v0.8-compatible commands in a fresh workspace, including a real bookmark."""
    def run(key, *, stdin=None):
        return json.loads(command(exe, root, *MANUAL[key].split(), stdin=stdin))

    sample = run("samples")
    check(sample["coverage"] == "sample" and sample["rows_sampled"] == 3
          and sample["fields"]["/http/status"] == ["number"], "Unexpected JSONL sample")
    log = root / "examples/build.log"
    source = log.read_bytes()
    first = run("intro_read")
    found = run("intro_search")
    check([row["value"] for row in first["items"]] == [
        "INFO build started", "INFO compiling telemetry", "WARN using the default target"],
        "First three lines in the quick start changed")
    check(len(found["items"]) == 1 and found["items"][0]["at"]["line"] == 4
          and "E0308" in found["items"][0]["value"] and log.read_bytes() == source,
          "Quick start should find the first error without changing the example")
    lines = source.decode().splitlines()
    latest, = run("latest")["items"]
    context = latest["context"]
    check(latest["at"]["from_end"] == 3 and context["before"] == lines[2:3]
          and context["after"] == lines[4:5], "Wrong reverse search context")
    excerpt, = run("snippet")["items"]
    check(excerpt["truncated"] and excerpt["value"] == "error[E0308] expe"
          and source[excerpt["hit"]["start"]:excerpt["hit"]["end"]] == b"E0308", "Wrong snippet")
    first = run("first")
    check(first["state"] == "more" and (root / "build-p2.spanpaw").is_file(), "Missing bookmark")
    existing = cli(exe, root, *MANUAL["first"].split(), status=4)
    check(existing["error"]["code"] == "EXISTS", "Refuse to overwrite the first bookmark")
    second = run("resume")
    check([item["at"]["line"] for item in second["items"]] == [3, 4]
          and [item["value"] for item in second["items"]] == lines[2:4], "Wrong bookmark page")
    for key, size in (("folder", None), ("binary", 3), ("text", 6), ("csv", 400), ("remove", 120)):
        preview = run(key)
        check(preview["dry_run"] and not preview["committed"] and preview.get("result_bytes") == size,
              f"Wrong preview for {key}")
        if key == "folder":
            check(preview["kind"] == "directory" and "plan" not in preview, "Wrong directory preview")
        if key == "csv":
            check(preview["matches"] == 1 and preview["include_header"], "Missing CSV header")
    check(log.read_bytes() == source and not any((root / p).exists() for p in
          ("reports", "sample.bin", "note.txt", "failed.csv")), "Manual previews changed the workspace")
    plan = run("pipe", stdin=compact(FIND_PLAN))
    match = plan["results"]["hits"]
    check(not plan["committed"] and (match["count"], match["ranges"], match["bytes"]) == (1, 1, 66),
          "Wrong stdin plan selection")
    diff = cli(exe, ROOT, *MANUAL["diff"].split())
    check([x["at"] for x in diff["items"]] == [{"start": 8, "end": 9}, {"start": 22, "end": 30}],
          "Wrong byte ranges in the configuration diff")
    flags = run("parallel")["mcpServers"]["spanpaw"]["args"]
    check("--parallel-reads" in flags and "--write-root" not in flags, "Expected a read-only profile")
    return {"commands": len(MANUAL), "bookmark_lines": [item["at"]["line"] for item in second["items"]],
            "selection_bytes": match["bytes"]}


def verify_log_example(exe, root):
    """Replay the linked log examples on a fresh file, without running Markdown."""
    name = "watch.log"
    created = cli(exe, root, "write", name, "--text", "ready\n")
    mark = cli(exe, root, "read", name, "--since", "end")
    check(created["committed"] and mark["end"] == 6 and not mark["text"],
          "Expected an empty checkpoint after ready")
    saved = cli(exe, root, "write", name, "--mode", "append", "--strategy", "direct",
                "--if-version", mark["version"], "--text", "step=42\n")
    delta = cli(exe, root, "read", name, "--since", mark["checkpoint"], "--compact")
    check(saved["committed"] and saved["range_verified"] and saved["version"] == delta["version"]
          and saved["previous_version"] == mark["version"] and delta["state"] == "done"
          and (delta["start"], delta["end"], delta["text"]) == (6, 14, "step=42\n"),
          "Unexpected bytes or version after direct append")
    preview = cli(exe, root, "edit", name, "--bytes", "11:13", "--text", "43",
                  "--if-version", saved["version"], "--dry-run", "--show-changes")
    change, = preview["changes"]
    check(not preview["committed"] and preview["bytes_written"] == 0 and preview["change_count"] == 1
          and (change["start"], change["end"]) == (11, 13)
          and base64.b64decode(change["before_b64"], validate=True) == b"42"
          and base64.b64decode(change["after_b64"], validate=True) == b"43"
          and (root / name).read_bytes() == b"ready\nstep=42\n", "Unexpected log preview or side effect")
    return {"delta": [delta["start"], delta["end"]], "preview": [change["start"], change["end"]]}


def verify_first_calls(exe, root):
    """Replay the actual first-call table with only the three cited fixtures and read access."""
    manual = (ROOT / "docs/agent-use.md").read_text("utf8")
    section = manual.split("## 第一次调用 · First call", 1)[-1].split("\n## ", 1)[0]
    entries = re.findall(r"\x60(io_\w+)\x60 · \x60(\{.*?\})\x60", section)
    archive = "examples/incident.zip"
    expected = [
        ("io_read", {"resource": "examples/settings.json", "path": "/targets/0/name"}),
        ("io_query", {"resource": "examples/settings.json", "array": "/targets", "count": True}),
        ("io_query", {"resource": "examples/jobs.csv", "where": ["status=failed"], "select": ["job", "code"]}),
        ("io_read", {"resource": archive, "cells": "Requests!C22"}),
        ("io_read", {"resource": archive, "slides": "3"}),
        ("io_query", {"resource": archive, "sheet": "Requests", "where": ["service=web", "status>=500"],
                      "select": ["request", "status"]}),
        ("io_search", {"resource": archive, "view": "pages", "contains": "web", "count": True}),
    ]
    check([(name, compact(json.loads(raw))) for name, raw in entries] ==
          [(name, compact(args)) for name, args in expected], "Unexpected first-call examples or arguments")
    samples = root / "examples"
    samples.mkdir(parents=True)
    for name in ("settings.json", "jobs.csv", "incident.zip"):
        shutil.copyfile(ROOT / "examples" / name, samples / name)
    calls = [("tools/call", {"name": name, "arguments": args}) for name, args in expected]
    replies = rpc(exe, root, ["--tools", "read,query,search"], *calls)
    check(all(not r["isError"] and r["structuredContent"]["state"] == "done" for r in replies),
          "A documented first call failed or required continuation")
    node, count, rows, cell, slide, failures, pages = [r["structuredContent"] for r in replies]
    check(node["items"] == [{"at": {"path": "/targets/0/name"}, "value": "desktop"}]
          and count["exact"] and count["count"] == 2, "Check the JSON value and array examples")
    check(rows["items"] == [{"at": {"row": 2}, "value": {"job": "build-cli", "code": "E0308"}}],
          "Check the selected CSV columns")
    check(cell == cli(exe, root, "read", archive, "--cells", "Requests!C22")
          and cell["member"] == "reports/traffic.xlsx" and cell["sheet"] == "Requests"
          and cell["items"] == [{"at": {"row": 22}, "value": {"C": 503}}],
          "The CLI and MCP cell examples must agree on provenance and value")
    check(slide["member"] == "reports/incident.pptx" and slide["items"][0]["at"]["slide"] == 3
          and "Request 20" in slide["items"][0]["value"], "Check the ZIP slide citation")
    check(failures == cli(exe, root, "query", archive, "--sheet", "Requests", "--where", "service=web",
                          "--where", "status>=500", "--select", "request,status")
          and failures["version"] == cell["version"] and failures["member"] == cell["member"]
          and failures["sheet"] == cell["sheet"]
          and failures["items"] == [{"at": {"row": 22}, "value": {"request": 20, "status": 503}}],
          "Filter, cell and source version must agree")
    names = cli(exe, root, "search", archive, "-e", "web", "--count", "--compact")
    check(names["names_only"] and names["count"] == 0 and names["exact"]
          and pages == cli(exe, root, "search", archive, "--view", "pages", "-e", "web", "--count")
          and pages["member"] == "reports/incident.pdf" and pages["count"] == 2 and pages["exact"]
          and not pages.get("names_only"), "Keep ZIP names separate from PDF text")
    return len(replies)


def verify_short_calls(exe, root):
    """Replay the development recipes on disposable copies of the bundled samples."""
    samples = root / "examples"
    source = (samples / "build.log").read_bytes()
    page = cli(exe, root, *PACKED["lines"].split())
    check(page["first_line"] == 2 and page["items"] == source.decode().splitlines()[1:4]
          and page["state"] == "done", "Guide line numbers changed")
    hits = cli(exe, root, *PACKED["hits"].split())
    check(hits["columns"] == ["line", "start", "end", "value"]
          and hits["items"] == [[4, 74, 140, source[74:140].decode().rstrip("\n")]],
          "Packed search lost its original byte range")
    table = cli(exe, root, *PACKED["table"].split())
    rows = [json.loads(line) for line in (samples / "traffic.jsonl").read_bytes().splitlines()]
    check(table["columns"] == ["row", "value"] and table["value_fields"] == ["request", "/http/status", "service"]
          and table["items"] == [[i, [r["request"], r["http"]["status"], r["service"]]]
                                 for i, r in enumerate(rows, 1)], "Changed projected column order")
    counts_file = "examples/overlapping-counts.json"
    counts_raw = (ROOT / counts_file).read_bytes()
    plan = json.loads(counts_raw)
    check(all(s["op"] == "query" and s["resource"] == "examples/traffic.jsonl"
              and s["count"] for s in plan["steps"]), "Expected a read-only counting plan")
    (root / counts_file).write_bytes(counts_raw)
    totals = cli(exe, root, "pipeline", "--file", counts_file)
    reply, = rpc(exe, root, ["--tools", "query,pipeline", "--structured-only"],
                 ("tools/call", {"name": "io_pipeline", "arguments": plan}))
    failed = [r for r in rows if r["http"]["status"] >= 500]
    counts = {"failed": len(failed), "recent": sum(r["request"] >= 16 for r in failed),
              "web": sum(r["service"] == "web" for r in failed)}
    results = totals["results"]
    check(reply["structuredContent"] == totals and totals["state"] == "done"
          and totals["completed"] == 3 and not totals["committed"]
          and {k: v["count"] for k, v in results.items()} == counts == {"failed": 6, "recent": 2, "web": 1}
          and all(v["version"] and v["exact"] for v in results.values())
          and len({v["version"] for v in results.values()}) == 1,
          "CLI and read-only MCP must agree on overlapping counts")
    direct = cli(exe, root, *PACKED["edit"].split())
    chain = json.loads(command(exe, root, "pipeline", "--stdin", stdin=compact(EDIT_PLAN)))
    fix = chain["results"]["fix"]
    check(not chain["committed"] and not direct["committed"] and fix["bytes_written"] == 0
          and fix["spans"] == direct["spans"] == [[34, 43, 7], [74, 79, 4]]
          and fix["plan"] == direct["plan"] and (samples / "build.log").read_bytes() == source,
          "Pipeline preview and direct edit disagree")
    for name in ("pipeline.md", "pipeline.zh-CN.md"):
        doc = (ROOT / "docs" / name).read_text("utf8")
        plans = [json.loads(block) for block in re.findall(r"^\x60{3}json\n(.*?)\n\x60{3}$", doc, re.M | re.S)]
        check(EDIT_PLAN in plans, f"Missing batch preview in {name}")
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
    return {"lines": len(page["items"]), "projected_rows": len(rows), "preview_spans": len(fix["spans"]),
            "verified_copy_bytes": len(expected), "overlapping_counts": counts}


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
                       ("recover", " ".join(PROFILES["recover"])),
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


def code_blocks(text, page):
    blocks = re.findall(r"^\x60{3}([\w-]*)\n(.*?)\n\x60{3}$", text, re.M | re.S)
    check(blocks and text.count("\x60" * 3) == len(blocks) * 2, f"Unpaired code fence in {page}")
    return blocks


def flatten(text):
    return re.sub(r"\s*[\x60\\]\n\s+", " ", text)


def check_pages(snapshot):
    for zh, en in (RECIPES, REPORTS):
        check(code_blocks((ROOT / zh).read_text("utf8"), zh) ==
              code_blocks((ROOT / en).read_text("utf8"), en), f"Examples differ in {zh} and {en}")
    baseline = None
    for page in (*PAGES, "llms.txt"):
        raw = (ROOT / page).read_text("utf8")
        flat = flatten(raw)
        prefix = "spanpaw " if page == "llms.txt" else ".\\spanpaw.exe "
        for args in (QUERY, CELL, LINE):
            check(prefix + args in flat, f"Missing quickstart command in {page}: {args}")
        if page == "llms.txt":
            continue
        for args in (COPY, DEFAULT, SECOND, CONFIG, HINT, "help --agent"):
            check(prefix + args in flat, f"Missing example in {page}: {args}")
        for args in (*MANUAL.values(), *PACKED.values()):
            check(prefix + args in flat, f"Missing manual command in {page}: {args}")
        check(compact(FIND_PLAN).decode() in raw, f"Missing stdin plan in {page}")
        blocks = code_blocks(raw, page)
        quick_start = "\n".join(prefix + MANUAL[k] for k in ("intro_read", "intro_search"))
        check(blocks[0] == ("powershell", quick_start), f"Start {page} with reading and searching")
        check(raw.index(quick_start) < raw.index(prefix + "write ") < raw.index('<a id="proof">'),
              f"Explain basic commands before the pipeline in {page}")
        if baseline is None:
            baseline = blocks
        check(blocks == baseline, "Code samples differ between the two homepages")
        snippets = [json.loads(s) for lang, s in blocks if lang == "json"]
        check(MCP_QUERY in snippets, f"Missing MCP example in {page}")
        if snapshot:
            index = PAGES.index(page)
            recipes, results = RECIPES[index], REPORTS[index]
            check(recipes in raw and results in raw, f"Missing guides in {page}")
            check("--if-version', $done.version, '--if-source-version', $done.backup_version" in raw,
                  f"Guard both files during restore in {page}")
            howto = (ROOT / recipes).read_text("utf8")
            measured = (ROOT / results).read_text("utf8")
            report = f"examples/agent-interface-v{snapshot['version']}.json"
            start = howto.find("read " + report)
            intro = howto[howto.rfind("\n## ", 0, start):start].split("\x60\x60\x60", 1)[0]
            check(start >= 0 and f"v{snapshot['version']}" in intro,
                  f"Name the kit that supplies {report} in {recipes}")
            selection = ('$hits = ' + prefix + 'search examples/canary -g "{deploy.json,workers.csv}" '
                         '-e canary --locations\n$hits | ' + prefix
                         + 'pipeline --from-search - --replace blue green --dry-run --show-changes --compact')
            check(("powershell", selection) in blocks, f"Missing search-to-preview example in {page}")
            for args in ("pipeline --file examples/overlapping-counts.json",
                         "read $log --since end",
                         'write $log --mode append --strategy direct --if-version $mark.version --text "step=42`n"',
                         "read $log --since $mark.checkpoint --compact",
                         "edit $log --bytes 11:13 --text 43 --if-version $saved.version --dry-run --show-changes"):
                check(prefix + args in flat, f"Missing repository example in {page}: {args}")
            for args in ("search README.md README.en.md --contains 'Requests!C22' --first --locations --compact",
                         f"read {report} --path /costs/agent/tokens --compact"):
                check(prefix + args in flatten(howto), f"Missing repository example in {recipes}: {args}")
            query = ("query examples/scaling-v0.9.5-dev.1.json --array /cases --pointers "
                     '--where "/job = json_edit_64" --select /rows,/changes,/milliseconds/spanpaw_cli/median '
                     '--offsets --compact')
            check(prefix + query in flatten(measured), f"Missing example in {results}: {query}")
            for key in ("agent", "skill", "default", "read", "create", "edit", "find", "edit_only",
                        "pipeline_search", "pipeline_export"):
                n = snapshot["costs"][key]["tokens"]
                check(re.search(rf"(?<!\d){n} tokens?\b", measured), f"Stale {key} cost in {results}")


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
    report = "examples/edits-v0.9.5-dev.1.json"
    edits = json.loads((ROOT / report).read_bytes())["documents"]["results"]
    for key, stage in [("xlsx/sp_version", "including_inspect"), ("xlsx/py_stage", "total")]:
        expected = edits[key][stage]["p50"]
        scalar(report, f"/documents/results/{key.replace('/', '~1')}/{stage}/p50", expected)
        for page in REPORTS:
            check(f"\x60{expected}\x60" in (ROOT / page).read_text("utf8"), f"Stale p50 in {page}")

    report = "examples/scaling-v0.9.5-dev.1.json"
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
    for name in REPORTS:
        raw = (ROOT / name).read_text("utf8")
        check(any(str(median) in line and f"{case['rows']:,}" in line
                  and str(case["changes"]) in line and str(row) in line
                  for line in raw.splitlines()), f"Stale scaling example in {name}")
    return {"lines": locations, "record": row, "milliseconds": median}


def verify_edit_walkthrough(exe, root):
    """Replay the fixed quickstart examples only on disposable copies."""
    folder = root / "walkthrough"
    samples = folder / "examples"
    samples.mkdir(parents=True)
    source = {}
    for name in ("jobs.csv", "old.conf", "settings.json"):
        source[name] = (ROOT / "examples" / name).read_bytes()
        (samples / name).write_bytes(source[name])

    def run(*args):
        return cli(exe, folder, *args)

    doc = run("write", "notes.docx", "--text", "Launch notes", "--dry-run")
    sheet = run("write", "tasks.xlsx", "--sheet", "Tasks", "--text", "ID\tStatus\n001\tDone", "--dry-run")
    csv_edit = run("edit", "examples/jobs.csv", "--where", "status=failed", "--field", "status",
                   "--text", "reviewed", "--dry-run", "--show-changes")
    insert = run("edit", "examples/old.conf", "--lines", "2", "--insert", "before",
                 "--text", "log=true", "--dry-run", "--show-changes")
    for result in (doc, sheet, csv_edit, insert):
        check(result["dry_run"] and not result["committed"] and not result["bytes_written"],
              "A documentation preview must leave the file untouched")
    change, = csv_edit["changes"]
    added, = insert["changes"]
    check(doc["paragraph_count"] == 1 and sheet["rows_written"] == 2 and sheet["sheet"] == "Tasks"
          and (change["row"], change["before"], change["after"]) == (2, "failed", "reviewed")
          and (added["first"], added["insert"], added["after"]) == (2, "before", "log=true\n"),
          "Unexpected document, record or line preview")
    check(all((samples / n).read_bytes() == b for n, b in source.items())
          and not any((folder / n).exists() for n in ("notes.docx", "tasks.xlsx")),
          "Preview changed the workspace")

    path = "/paths/reports~1daily"
    copy = run("write", "scratch.json", "--from", "examples/settings.json")
    edit = ["edit", "scratch.json", "--path", path, "--text", "archived", "--backup", "scratch.bak",
            "--if-version", copy["version"]]
    preview = run(*edit, "--dry-run", "--show-changes")
    check(preview["change_count"] == 1 and not (folder / "scratch.bak").exists(),
          "Expected one preview and no backup yet")
    saved = run(*edit, "--if-plan", preview["plan"], "--verify")
    check(saved["committed"] and saved["verified"]
          and run("read", "scratch.json", "--path", path)["items"][0]["value"] == "archived",
          "Wrong reviewed value")
    undo = ["write", "scratch.json", "--mode", "replace", "--from", saved["backup"],
            "--if-version", saved["version"], "--if-source-version", saved["backup_version"]]
    restored = run(*undo)
    diff = run("diff", "examples/settings.json", "scratch.json", "--compact")
    check(restored["committed"] and diff["state"] == "done" and not diff["items"]
          and (folder / "scratch.json").read_bytes() == source["settings.json"], "Restore lost bytes")
    stale = cli(exe, folder, *undo, status=4)
    check(stale["error"]["code"] == "VERSION_CONFLICT", "Reusing a stale restore should fail")
    return {"previews": 4, "restored": True, "stale": stale["error"]["code"]}


def verify_selection(exe, root):
    """Run the two fixed README commands on copies. Feed the raw search reply to stdin."""
    sample = root / "selection"
    fixtures = sample / "examples/canary"
    shutil.copytree(ROOT / "examples/canary", fixtures)
    names = ["examples/canary/deploy.json", "examples/canary/workers.csv"]

    def files():
        return {p.relative_to(sample).as_posix(): p.read_bytes()
                for p in sample.rglob("*") if p.is_file()}

    original = files()
    raw = command(exe, sample, "search", "examples/canary", "-g", "{deploy.json,workers.csv}",
                  "-e", "canary", "--locations")
    page = json.loads(raw)
    check(page["state"] == "done" and page["next"] is None and len(page["items"]) == 2,
          "Expected two location hits on one page")
    result = json.loads(command(exe, sample, "pipeline", "--from-search", "-", "--replace",
                                "blue", "green", "--dry-run", "--show-changes", "--compact", stdin=raw))
    check(result["state"] == "done" and result["dry_run"] and result["plan"]
          and result["completed"] == 2 and result["committed"] == [] and original == files(),
          "The search example should preview both edits without writing")
    for i, (name, hit) in enumerate(zip(names, page["items"]), 1):
        edit = result["results"][f"file{i}"]
        change, = edit["changes"]
        text = original[name]
        rows = text.splitlines(keepends=True)
        start = change["start"]
        check(hit["at"]["path"] == edit["resource"] == name and edit["change_count"] == 1
              and edit["previous_version"] == hit["version"] and hit["at"]["line"] == change["line"] == 3
              and b"blue" in rows[1] and b"stable" in rows[1] and b"canary" in rows[2]
              and start == len(rows[0]) + len(rows[1]) + rows[2].index(b"blue")
              and text[start:change["end"]] == b"blue"
              and change["before"] == "blue" and change["after"] == "green",
              f"Wrong source bytes in {name} preview")
    return {"files": names, "lines": [3, 3], "committed": []}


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
    check((small["width"], small["height"]) == (480, 160) and original_image["size_bytes"] == (root / image).stat().st_size,
          "Unexpected preview dimensions or source size")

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
    actions.add_argument("--published", action="store_true", help="Check shared examples with v0.10.0, v0.9.9, v0.9.8, v0.9.7, v0.9.6, v0.9.5, v0.9.0, v0.8.0 or v0.7.1")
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
            check(version in {"0.10.0", "0.9.9", "0.9.8", "0.9.7", "0.9.6", "0.9.5", "0.9.0", "0.8.0", "0.7.1"}, "Use v0.10.0, v0.9.9, v0.9.8, v0.9.7, v0.9.6, v0.9.5, v0.9.0, v0.8.0 or v0.7.1 for --published")
        else:
            recorded, snapshot = interfaces(exe, root, version, args.tokens or args.measure)
            if args.measure:
                print(json.dumps(snapshot, indent=2))
                return
            check(snapshot == json.loads(recorded.read_bytes()), "Agent entry points changed. Review --measure.")
        report = try_examples(exe, root, args.rg and args.rg.resolve(strict=True),
                              args.jq and args.jq.resolve(strict=True), args.office)
        if version != "0.7.1":
            report["manual"] = verify_manual(exe, root)
        check_pages(snapshot)
        if snapshot:
            check_costs(snapshot)
            report["first_calls"] = verify_first_calls(exe, root / "first-calls")
            report["repository"] = verify_repository(exe, snapshot)
            report["selection"] = verify_selection(exe, root)
            report["walkthrough"] = verify_edit_walkthrough(exe, root)
        if snapshot or version in {"0.10.0", "0.9.9", "0.9.8", "0.9.7", "0.9.6", "0.9.5", "0.9.0"}:
            report["short_calls"] = verify_short_calls(exe, root)
        if snapshot or version in {"0.10.0", "0.9.9", "0.9.8", "0.9.7", "0.9.6", "0.9.5"}:
            report["log"] = verify_log_example(exe, root)
        print(json.dumps({"version": version, "verified": report}, sort_keys=True))


if __name__ == "__main__":
    main()
