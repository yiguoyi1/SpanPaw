"""Verify Codex discovery in an extracted portable SpanPaw package.

Uses an isolated project and settings folder. By default checks discovery only.
Use --exercise-counts to check the query and pipeline profile on its own.
Use --exercise for all five read-only tools or --exercise-edits to verify approved
changes to disposable copies in a separate profile. No model turn is sent.
Requires Python 3.11+ and a trusted local Codex CLI with app-server support.
"""

import argparse
import base64
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import tempfile
import threading
import time
import tomllib


def require(test, message):
    if not test:
        raise ValueError(message)


def isolated_environment(home):
    allowed = ("PATH", "SYSTEMROOT", "COMSPEC", "PATHEXT", "WINDIR", "SYSTEMDRIVE",
               "PROCESSOR_ARCHITECTURE", "LANG", "LC_ALL")
    env = {k: os.environ[k] for k in allowed if k in os.environ}
    for key in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME",
                "XDG_CACHE_HOME", "TMP", "TEMP", "TMPDIR"):
        env[key] = str(home)
    env.update(CODEX_HOME=str(home / "codex"), NO_COLOR="1", NODE_DISABLE_COMPILE_CACHE="1")
    return env


def exercise_sample(request, project):
    """Call the read-only tools via Codex without starting a model turn."""
    started = request(4, "thread/start", {
        "cwd": str(project), "ephemeral": True, "sandbox": "read-only", "approvalPolicy": "never",
    })

    def call(number, name, arguments):
        reply = request(number, "mcpServer/tool/call", {
            "threadId": started["thread"]["id"], "server": "spanpaw",
            "tool": name, "arguments": {"resource": "traffic.jsonl", **arguments},
        })
        require(not reply.get("isError") and "structuredContent" in reply, f"{name} failed")
        data = reply["structuredContent"]
        require(data["state"] == "done", f"Incomplete {name} response")
        if arguments.get("view") == "image" or "max_edge" in arguments:
            block, = [b for b in reply["content"] if b["type"] == "image"]
            require(block["mimeType"] == "image/png" and "data_b64" not in data, "Missing image block")
            image = base64.b64decode(block["data"], validate=True)
            if "max_edge" in arguments:
                dims = (int.from_bytes(image[16:20], "big"), int.from_bytes(image[20:24], "big"))
                require(image.startswith(b"\x89PNG\r\n\x1a\n") and data["preview"]
                        and dims == (data["width"], data["height"]) == (480, 160)
                        and len(image) == data["image_bytes"] < data["size_bytes"], "Bad preview")
            else:
                require(image == (project / "cover.png").read_bytes(), "Image changed in transit")
        return data

    schema = call(5, "io_inspect", {"fields": True})
    require(schema["coverage"] == "all" and not schema["truncated"] and schema["rows_sampled"] == 24,
            "Unexpected coverage for the sample")
    require(schema["fields"]["/http/status"] == ["number"]
            and schema["fields"]["/service"] == ["string"], "Unexpected sample fields")
    rank = call(6, "io_query", {
        "pointers": True, "where": ["/http/status >= 500"], "count_by": "service",
        "limit": 2, "compact": True, "max_tokens": 128,
    })
    require(rank["version"] == schema["version"], "Sample changed between calls")
    sample = {key: rank[key] for key in ("count", "items", "other", "missing", "exact")}
    require(sample == {"count": 6, "items": [{"value": "api", "count": 3},
                                             {"value": "worker", "count": 2}],
                       "other": 1, "missing": 0, "exact": True}, "Wrong 5xx ranking")
    full = call(7, "io_read", {"full": True})
    require(full["text"].encode() == (project / "traffic.jsonl").read_bytes()
            and full["end"] == full["size_bytes"] and full["start"] == 0, "Incomplete raw text")
    pdf = call(8, "io_read", {"resource": "incident.pdf", "pages": "2"})
    require("Request 20 is the only web failure" in pdf["items"][0]["value"], "Wrong PDF page")
    word = call(9, "io_read", {"resource": "incident.docx", "paragraphs": "8-10"})
    require([e["value"] for e in word["items"]] == ["api", "3", "0, 4, 8"], "Wrong DOCX cells")
    image = call(10, "io_read", {"resource": "cover.png", "view": "image"})
    preview = call(11, "io_read", {"resource": "cover.png", "max_edge": 480})
    multi = call(12, "io_inspect", {"resource": ["traffic.xlsx", "incident.pptx",
                                                 "incident.zip", "traffic.jsonl.gz"]})
    require([item["format"] for item in multi["items"]] == ["xlsx", "pptx", "zip", "gzip"],
            "Unexpected batch order or format")
    rows = call(13, "io_query", {"resource": "traffic.xlsx", "sheet": "Requests",
                                 "where": ["service = web", "status >= 500"],
                                 "select": ["request", "status", "source_line"]})
    row, = rows["items"]
    require(row["at"] == {"row": 22} and row["value"] == {
        "request": 20, "status": 503, "source_line": 21}, "Unexpected Excel query")
    slides = call(14, "io_read", {"resource": "incident.pptx", "slides": "3"})
    require("20\t503\t21\t22" in slides["items"][0]["value"], "Slide evidence changed")
    member = call(15, "io_read", {"resource": "incident.zip", "member": "reports/traffic.xlsx",
                                  "cells": "A22:D22"})
    require(member["items"] == [{"at": {"row": 22}, "value": {
        "A": 20, "B": "web", "C": 503, "D": 21}}], "Unexpected archive sample")
    zipped = call(16, "io_query", {"resource": "traffic.jsonl.gz", "pointers": True,
                                   "where": ["/http/status >= 500"], "count": True})
    require(zipped["exact"] and zipped["count"] == rank["count"], "Compressed log disagrees")
    resources = ["incident.docx", "incident.pdf", "incident.pptx", "traffic.xlsx", "traffic.jsonl"]
    matches = call(17, "io_search", {"resource": resources, "contains": "web",
                                     "locations": True, "compact": True})
    require([item["resource"] for item in matches["items"]] == resources, "Unexpected search order")
    positions = {}
    for result, key in zip(matches["items"], ("paragraph", "page", "slide", "row", "line"), strict=True):
        require(result["state"] == "done" and all(set(item) == {"at"} for item in result["items"]),
                "Incomplete location search")
        positions[key] = [item["at"][key] for item in result["items"]]
    require(positions == {"paragraph": [14], "page": [1, 2], "slide": [2, 3],
                          "row": [22, 23, 24, 25], "line": [21, 22, 23, 24]},
            "Unexpected hit locations")
    diff = call(18, "io_diff", {"resource": "old.bin", "other": "new.bin",
                                "packed": True, "compact": True})
    item, = diff["items"]
    require(item["at"]["offsets"] == [0, 2, 4]
            and base64.b64decode(item["left_b64"], validate=True) == b"abc"
            and base64.b64decode(item["right_b64"], validate=True) == b"xyz",
            "Unexpected packed differences")
    packed = call(19, "io_query", {"pointers": True, "packed": True, "compact": True,
                                   "select": ["request", "/http/status", "service"]})
    require(packed["columns"] == ["row", "value"]
            and packed["value_fields"] == ["request", "/http/status", "service"]
            and packed["version"] == schema["version"] and len(packed["items"]) == 24
            and packed["items"][20] == [21, [20, 503, "web"]], "Wrong packed row")
    lines = call(55, "io_read", {"lines": "2-4", "packed": True, "compact": True})
    require(lines["first_line"] == 2 and lines["items"] == full["text"].splitlines()[1:4],
            "Lost physical line positions")
    book = call(56, "io_inspect", {"resource": "traffic.xlsx", "fields": True, "capabilities": True})
    require(book["fields"]["status"] == ["number"] and book["sheet"] == "Requests"
            and book["packed_views"]["read"] == ["records"] and "pipeline" not in book["operations"],
            "Incorrect worksheet discovery or tool grants")
    packed_book = call(57, "io_read", {"resource": "traffic.xlsx", "sheet": book["sheet"],
                                       "view": book["packed_views"]["read"][0], "rows": "22", "packed": True})
    require(packed_book["version"] == book["version"] and packed_book["columns"] == ["row", "value"]
            and packed_book["items"][0][0] == 22 and packed_book["items"][0][1]["status"] == 503,
            "The discovered layout does not reproduce the expected row")
    return {"rows": schema["rows_sampled"], **sample, "full_bytes": full["end"],
            "packed_sheet": packed_book["sheet"],
            "packed_rows": len(packed["items"]), "first_line": lines["first_line"],
            "locations": positions, "changed_offsets": item["at"]["offsets"],
            "excel_row": row["at"]["row"], "slide": slides["items"][0]["at"]["slide"],
            "member": member["member"], "gzip_count": zipped["count"],
            "preview": [preview["width"], preview["height"]],
            "pdf_page": pdf["items"][0]["at"]["page"], "word_cells": len(word["items"]),
            "image": [image["width"], image["height"]]}


def exercise_edits(request, project):
    """Exercise the opt-in grant with disposable data, including refusal paths."""
    started = request(20, "thread/start", {"cwd": str(project), "ephemeral": True})

    def call(number, name, args, error=None):
        reply = request(number, "mcpServer/tool/call", {
            "threadId": started["thread"]["id"], "server": "spanpaw",
            "tool": name, "arguments": args,
        })
        data = reply.get("structuredContent", {})
        if error:
            require(reply.get("isError") and data.get("error", {}).get("code") == error
                    and data.get("committed") is False, f"Expected {error}")
        else:
            require(not reply.get("isError") and data.get("state") == "done", f"{name} failed")
        return data

    source = "traffic.jsonl"
    original = (project / source).read_bytes()
    target = "out/sample.jsonl"
    backup = "out/before.jsonl"
    copied = call(21, "io_write", {"resource": target, "from": source})
    require(copied["committed"] and (project / target).read_bytes() == original, "Copy failed")
    patch = {"resource": target, "where": ["request === 20"], "path": "/http/status",
             "json": "200", "backup": backup}
    call(22, "io_edit", dict(patch, resource=source, dry_run=True), "ACCESS_DENIED")
    preview = call(23, "io_edit", dict(patch, dry_run=True, show_changes=True))
    hit, = preview["changes"]
    require(hit["before"] == "503" and hit["after"] == "200" and not preview["committed"]
            and not (project / backup).exists(), "Incorrect preview")
    call(24, "io_edit", dict(patch, if_plan=preview["plan"], json="201"), "PLAN_CONFLICT")
    done = call(25, "io_edit", dict(patch, if_plan=preview["plan"]))
    expected = original[:hit["start"]] + b"200" + original[hit["end"]:]
    require(done["committed"] and (project / target).read_bytes() == expected
            and (project / backup).read_bytes() == original, "Unexpected changed bytes")
    call(26, "io_write", {"resource": target, "mode": "append", "text": "stale",
                           "if_version": copied["version"]}, "VERSION_CONFLICT")
    restored = call(27, "io_write", {"resource": target, "mode": "replace", "from": done["backup"],
                                     "if_source_version": done["backup_version"],
                                     "if_version": done["version"]})
    require(restored["committed"] and (project / source).read_bytes() == original
            and (project / target).read_bytes() == original, "Restore mismatch")
    # These calls use the actual stdio server, with a separate read-only source
    # and writable copies. Only changed positions are sent back to the client.
    sheet = {"resource": "incident.zip", "member": "reports/traffic.xlsx",
             "sheet": "Requests", "cells": "C22", "json": "200", "output": "out/fixed.zip"}
    planned = call(28, "io_edit", dict(sheet, dry_run=True, show_changes=True))
    change, = planned["changes"]
    require(not planned["committed"] and change["before"] == 503 and change["after"] == 200
            and not (project / sheet["output"]).exists(), "ZIP member preview mismatch")
    saved = call(29, "io_edit", dict(sheet, if_plan=planned["plan"]))
    require(saved["committed"] and saved.get("recalculation_required"), "Worksheet guard mismatch")
    def status(number, name):
        data = call(number, "io_read", {"resource": name, "member": sheet["member"],
                                        "sheet": sheet["sheet"], "cells": "C22"})
        return data["items"][0]["value"]["C"]

    require(status(30, sheet["output"]) == 200 and status(31, sheet["resource"]) == 503,
            "Wrong workbook cell or original archive changed")
    doc = "out/brief.docx"
    draft = call(32, "io_write", {"resource": doc, "text": "检查结果\n待确认"})
    patch = {"resource": doc, "paragraphs": "2", "old": "待确认", "new": "已确认"}
    call(33, "io_edit", dict(patch, if_version=draft["version"]))
    revised = call(34, "io_read", {"resource": doc, "paragraphs": "2"})
    require(revised["items"][0]["value"] == "已确认", "Word edit mismatch")
    for number, ext, section, key in [(35, "pdf", "pages", "1"), (38, "pptx", "slides", "2")]:
        path = f"out/note.{ext}"
        body = "总计 503" if ext == "pdf" else "第一页\f总计 503"
        fresh = call(number, "io_write", {"resource": path, "text": body})
        call(number+1, "io_edit", {"resource": path, section: key, "old": "503", "new": "200",
                                   "if_version": fresh["version"]})
        updated = call(number+2, "io_read", {"resource": path, section: key})
        require("总计 200" in updated["items"][0]["value"], f"Incorrect {ext} text")
    tile = call(41, "io_write", {"resource": "out/tile.png", "json": '{"size":[8,6]}'})
    call(42, "io_edit", {"resource": "out/tile.png", "if_version": tile["version"],
                         "json": '{"crop":[0,0,5,4],"rotate":90}', "output": "out/crop.webp"})
    pixel = call(43, "io_inspect", {"resource": "out/crop.webp"})
    require((pixel["width"], pixel["height"]) == (4, 5), "Unexpected crop size")
    gz = call(44, "io_edit", {"resource": "traffic.jsonl.gz", "where": ["request === 20"],
                              "path": "/http/status", "json": "200", "output": "out/result.jsonl.gz"})
    require(gz["member"] == "traffic.jsonl" and gz["change_count"] == 1, "gzip edit mismatch")
    require((project / "out/result.jsonl.gz").is_file(), "Missing gzip output")
    # A read-only source can be copied, but an in-place template would be unusable.
    ask = {"resource": sheet["resource"], "member": sheet["member"],
           "edit_hints": True, "capabilities": True}
    source_info = call(45, "io_inspect", ask)
    hint = source_info["edit_hint"]
    require(source_info["operations"]["edit"]["target"] == "output_only"
            and "preview" not in hint and hint["write_root"] == "out" and "output" in hint["next"],
            "Hint went outside the write grant")
    matched = call(46, "io_edit", dict(sheet, output="out/from-hint.zip",
                                        if_version=source_info["version"], dry_run=True))
    require(not matched["committed"] and matched["changes"][0]["cell"] == "C22"
            and not (project / "out/from-hint.zip").exists(), "Member version did not bind")
    hints = call(47, "io_inspect", dict(ask, resource=sheet["output"]))
    template = hints["edit_hint"]["preview"]
    require(template["cells"] == "A1" and template["if_version"] == hints["version"]
            and template["resource"] == sheet["output"] and template["member"] == sheet["member"]
            and template["dry_run"] and hints["archive_version"] != hints["version"], "Bad member hint")
    reviewed = dict(template, sheet=sheet["sheet"], cells="C22", json="503", show_changes=True)
    del reviewed["text"]
    reverted = call(48, "io_edit", reviewed)
    require(not reverted["committed"] and reverted["changes"][0]["before"] == 200
            and reverted["changes"][0]["after"] == 503 and status(49, sheet["output"]) == 200,
            "Previewing the suggested edit changed the writable copy")
    note = "out/log.txt"
    call(50, "io_write", {"resource": note, "text": "alpha beta"})
    plan = call(51, "io_edit", {"resource": note, "replace": [["alpha", "甲"], ["beta", "乙"]],
                                "dry_run": True, "reuse": True, "compact": True})
    require(not plan["committed"] and plan["spans"] == [[0, 5, 3], [6, 10, 3]]
            and (project / note).read_bytes() == b"alpha beta", "Wrong saved preview")
    approval = {"resource": note, "reuse": True, "if_plan": plan["plan"], "verify": True}
    verified = call(52, "io_edit", approval)
    require(verified["committed"] and verified["verified"]
            and (project / note).read_bytes() == "甲 乙".encode(), "Wrong result on approval")
    call(53, "io_edit", approval, "PLAN_EXPIRED")
    return {"native": ["docx", "pdf", "pptx", "xlsx", "zip", "gzip", "png", "webp"],
            "verified_reuse": verified["verified"],
            "member_hint": True, "output_only_hint": True,
            "row": hit["row"], "edits": preview["change_count"], "restored_bytes": len(original),
            "blocked": ["ACCESS_DENIED", "PLAN_CONFLICT", "VERSION_CONFLICT", "PLAN_EXPIRED"]}


def exercise_counts(request, project, app):
    """Try the shipped, read-only plan through Codex and enforce its logical scan limit."""
    path = "examples/traffic.jsonl"
    plan = json.loads((app / "examples/overlapping-counts.json").read_bytes())
    expected = {"failed": 6, "recent": 2, "web": 1}
    steps = plan["steps"]
    require([step["id"] for step in steps] == list(expected)
            and all(step["op"] == "query" and step["resource"] == path and step["count"] for step in steps)
            and all(step["if_version_ref"] == "failed" for step in steps[1:]),
            "Unexpected read-only plan")
    source = (app / path).read_bytes()
    target = project / path
    target.parent.mkdir()
    target.write_bytes(source)
    started = request(4, "thread/start", {
        "cwd": str(project), "ephemeral": True, "sandbox": "read-only", "approvalPolicy": "never",
    })

    def call(number, name, args, error=None):
        reply = request(number, "mcpServer/tool/call", {
            "threadId": started["thread"]["id"], "server": "spanpaw", "tool": name, "arguments": args,
        })
        data = reply.get("structuredContent", {})
        if error:
            require(reply.get("isError") and data.get("error", {}).get("code") == error,
                    f"Expected {error} through Codex")
        else:
            require(not reply.get("isError") and data.get("state") == "done", f"{name} failed")
        return data

    query = {key: steps[0][key] for key in ("resource", "pointers", "where", "count")}
    first = call(5, "io_query", query)
    require(first["exact"] and first["count"] == expected["failed"] and first["version"],
            "Unexpected direct count")
    result = call(6, "io_pipeline", dict(plan, max_scan_bytes=3 * len(source)))
    counts = {key: step["count"] for key, step in result["results"].items()}
    require(counts == expected and result["completed"] == 3 and result["committed"] == []
            and all(s["exact"] and s["version"] == first["version"] for s in result["results"].values()),
            "Plan lost a count or file version")
    short = call(7, "io_pipeline", dict(plan, max_scan_bytes=2 * len(source)), "SCAN_LIMIT")
    require(short["state"] == "partial" and short["completed"] == 2 and short["failed"] == "web"
            and short["committed"] == [], "The third scan exceeded its budget")
    compact = call(8, "io_pipeline", dict(plan, compact=True))["results"]
    require(compact["failed"] == result["results"]["failed"] and all(
        compact[key] == {"count": expected[key], "exact": True, "source_ref": "failed"}
        for key in ("recent", "web")), "Count metadata references changed")
    cross = json.loads((app / "examples/cross-format-counts.json").read_bytes())
    names = ["traffic.jsonl", "traffic.jsonl.gz", "traffic.xlsx", "incident.zip"]
    require([step["resource"] for step in cross["steps"]] == ["examples/" + n for n in names]
            and all(step["op"] == "query" and step.get("count") for step in cross["steps"]),
            "Unexpected cross-format plan")
    for name in names[1:]:
        shutil.copyfile(project / name, target.parent / name)
    combined = call(9, "io_pipeline", cross)
    outputs = combined["results"]
    require(combined["completed"] == 4 and combined["committed"] == []
            and set(outputs) == {"log", "gzip", "book", "member"}
            and all(s["exact"] and s["count"] == 1 and s["version"] for s in outputs.values())
            and outputs["book"]["sheets_not_scanned"] == 1
            and outputs["member"]["member"] == "reports/traffic.xlsx",
            "Cross-format counts or logical coverage changed")
    require(all((target.parent / n).read_bytes() == (app / "examples" / n).read_bytes() for n in names),
            "A read-only sample changed")
    return {"counts": counts, "same_version": True, "limited_after": short["completed"],
            "compact_source": compact["web"]["source_ref"], "cross_format": len(outputs),
            "blocked": short["error"]["code"]}


def check(app, codex, home, exercise=False, edits=False, structured_only=False, counts=False):
    exe = (app / ("spanpaw.exe" if os.name == "nt" else "spanpaw")).resolve(strict=True)
    project = home / "project"
    project.mkdir()
    skill = Path(".agents/skills/query-local-files")
    for leaf in ("SKILL.md", "agents/openai.yaml", "references/reading.md", "references/writing.md"):
        require((app / skill / leaf).is_file(), f"Missing project skill file {leaf}")
    shutil.copytree(app / skill, project / skill)
    for name in ("traffic.jsonl", "incident.pdf", "incident.docx", "traffic.xlsx",
                 "incident.pptx", "incident.zip", "traffic.jsonl.gz"):
        shutil.copyfile(app / "examples" / name, project / name)
    shutil.copyfile(app / "examples/brand/spanpaw-cover.png", project / "cover.png")
    (project / "old.bin").write_bytes(b"a-b-c")
    (project / "new.bin").write_bytes(b"x-y-z")
    env = isolated_environment(home)
    product = subprocess.check_output([exe, "--version"], cwd=home, env=env, timeout=15).decode().strip()
    require(product.startswith("spanpaw "), "Unexpected program version")
    tools = "query,pipeline" if counts else "inspect,read,query,search,diff"
    grant = []
    if edits:
        (project / "out").mkdir()
        tools += ",write,edit"
        grant = ["--write-root", "out", "--allow-edit"]
    extra = ["--structured-only"] if structured_only else []
    config = subprocess.check_output(
        [exe, "mcp", "--root", project, *grant, "--tools", tools, *extra, "--print-config", "--client", "codex"],
        cwd=home, env=env, timeout=15)
    server = tomllib.loads(config.decode())["mcp_servers"]["spanpaw"]
    require(Path(server["command"]).samefile(exe), "Unexpected binary path")
    require(len(server["args"]) == 5 + len(grant) + len(extra) and server["args"][:2] == ["mcp", "--root"]
            and Path(server["args"][2]).samefile(project), "Unexpected read root")
    require(server["args"][3:] == [*grant, "--tools", tools, *extra], "Profile changed")
    config_dir = Path(env["CODEX_HOME"])
    config_dir.mkdir()
    (config_dir / "config.toml").write_bytes(config)
    # A temporary CODEX_HOME can disable PATH helpers. The discovery
    # check uses absolute paths and never needs those helpers.
    version = subprocess.run([codex, "--version"], cwd=project, env=env, timeout=20,
                             check=True, capture_output=True).stdout
    proc = subprocess.Popen([codex, "app-server"], cwd=project, env=env,
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    replies = queue.Queue()

    def receive():
        try:
            for line in proc.stdout:
                replies.put(json.loads(line))
        finally:
            replies.put(None)

    def request(number, method, params):
        frame = {"jsonrpc": "2.0", "method": method, "params": params}
        if number is not None:
            frame["id"] = number
        proc.stdin.write((json.dumps(frame) + "\n").encode())
        proc.stdin.flush()
        if number is None:
            return None
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            try:
                reply = replies.get(timeout=max(0.01, deadline - time.monotonic()))
            except queue.Empty:
                break
            require(reply is not None, f"Codex exited during {method}")
            if reply.get("id") == number:
                require("result" in reply, f"Codex did not accept {method}")
                return reply["result"]
        raise TimeoutError(method)

    reader = threading.Thread(target=receive, daemon=True)
    reader.start()
    try:
        request(1, "initialize", {"clientInfo": {"name": "spanpaw_check", "title": "SpanPaw",
                                                "version": product.removeprefix("spanpaw ")},
                                  "capabilities": {"experimentalApi": True}})
        request(None, "initialized", {})
        listing = request(2, "skills/list", {"cwds": [str(project)], "forceReload": True})
        found = [s for chunk in listing["data"] for s in chunk["skills"]
                 if s["name"] == "query-local-files" and s["enabled"] and s["scope"] == "repo"]
        require(len(found) == 1, "Codex did not enable the packaged project skill")
        entrypoint = project / skill / "SKILL.md"
        require(Path(found[0]["path"]).samefile(entrypoint), "Codex loaded a different skill")
        description = next(line.removeprefix("description: ") for line in
                           entrypoint.read_text("utf8").splitlines() if line.startswith("description: "))
        require(found[0]["description"] == description, "Stale skill description")
        status = request(3, "mcpServerStatus/list", {"serverName": "spanpaw", "detail": "full"})
        entry, = [s for s in status["data"] if s["name"] == "spanpaw"]
        require(set(entry["tools"]) == {"io_" + v for v in tools.split(",")}, "Tool selection mismatch")
        require(entry.get("serverCapabilities") is not None, "SpanPaw was not initialized")
        report = {"client": version.decode().strip(), "skill": found[0]["name"],
                  "scope": found[0]["scope"], "tools": sorted(entry["tools"]), "structured_only": structured_only}
        if exercise:
            report["sample"] = exercise_sample(request, project)
        if edits:
            report["edits"] = exercise_edits(request, project)
        if counts:
            report["plan"] = exercise_counts(request, project, app)
        print(json.dumps(report))
    finally:
        proc.stdin.close()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait(timeout=5)
        reader.join(timeout=1)
        proc.stdout.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path, help="Extracted folder containing spanpaw and .agents")
    parser.add_argument("--codex", default="codex", help="Trusted local Codex CLI")
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--structured-only", action="store_true",
                        help="Ask SpanPaw to omit the redundant JSON text block")
    parser.add_argument("--exercise", action="store_true",
                        help="Check all five read-only tools on mixed files via Codex")
    parser.add_argument("--exercise-edits", action="store_true",
                        help="Test guarded edits and undo in a disposable output folder via Codex")
    parser.add_argument("--exercise-counts", action="store_true",
                        help="Check overlapping and cross-format counts, compact replies and a scan refusal")
    args = parser.parse_args()
    if args.exercise_counts and (args.exercise or args.exercise_edits):
        parser.error("Run the query,pipeline profile separately from other exercises")
    binary = shutil.which(args.codex)
    if not binary:
        parser.error("Cannot find the Codex CLI")
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-client-") as folder:
        check(args.app.resolve(strict=True), Path(binary).resolve(strict=True), Path(folder).resolve(),
              exercise=args.exercise, edits=args.exercise_edits, structured_only=args.structured_only,
              counts=args.exercise_counts)
