"""Verify Codex discovery in an extracted portable SpanPaw package.

Uses an isolated project and settings folder. By default checks discovery only.
Use --exercise to call five read-only tools in an ephemeral thread. No model turn is sent.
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
    return {"rows": schema["rows_sampled"], **sample, "full_bytes": full["end"],
            "locations": positions, "changed_offsets": item["at"]["offsets"],
            "excel_row": row["at"]["row"], "slide": slides["items"][0]["at"]["slide"],
            "member": member["member"], "gzip_count": zipped["count"],
            "preview": [preview["width"], preview["height"]],
            "pdf_page": pdf["items"][0]["at"]["page"], "word_cells": len(word["items"]),
            "image": [image["width"], image["height"]]}


def check(app, codex, home, exercise=False):
    exe = (app / ("spanpaw.exe" if os.name == "nt" else "spanpaw")).resolve(strict=True)
    project = home / "project"
    project.mkdir()
    skill = Path(".agents/skills/query-local-files")
    require((app / skill / "SKILL.md").is_file(), "No project skill in the extracted folder")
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
    tools = "inspect,read,query,search,diff"
    config = subprocess.check_output(
        [exe, "mcp", "--root", project, "--tools", tools, "--print-config", "--client", "codex"],
        cwd=home, env=env, timeout=15)
    server = tomllib.loads(config.decode())["mcp_servers"]["spanpaw"]
    require(Path(server["command"]).samefile(exe), "Unexpected binary path")
    require(len(server["args"]) == 5 and server["args"][:2] == ["mcp", "--root"]
            and Path(server["args"][2]).samefile(project), "Unexpected read root")
    require(server["args"][-2:] == ["--tools", tools], "Profile changed")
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
        status = request(3, "mcpServerStatus/list", {"serverName": "spanpaw", "detail": "full"})
        entry, = [s for s in status["data"] if s["name"] == "spanpaw"]
        require(set(entry["tools"]) == {"io_" + v for v in tools.split(",")}, "Tool selection mismatch")
        require(entry.get("serverCapabilities") is not None, "SpanPaw was not initialized")
        report = {"client": version.decode().strip(), "skill": found[0]["name"],
                  "scope": found[0]["scope"], "tools": sorted(entry["tools"])}
        if exercise:
            report["sample"] = exercise_sample(request, project)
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
    parser.add_argument("--exercise", action="store_true",
                        help="Check all five read-only tools on mixed files via Codex")
    args = parser.parse_args()
    binary = shutil.which(args.codex)
    if not binary:
        parser.error("Cannot find the Codex CLI")
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-client-") as folder:
        check(args.app.resolve(strict=True), Path(binary).resolve(strict=True), Path(folder).resolve(),
              exercise=args.exercise)
