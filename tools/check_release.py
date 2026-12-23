"""Smoke-test trusted, host-native SpanPaw release artifacts in a fresh directory."""

import argparse
import base64
import hashlib
import json
import os
import re
import stat
import sys
import subprocess
import tempfile
import tomllib
import zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]


def check_license(manifest, license_bytes):
    package = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["package"]
    identifier = "LicenseRef-MITNC-1.0"
    assert manifest["license"] == identifier, "MCPB has a stale project license"
    assert "license" not in package and package["license-file"] == "LICENSE"
    assert license_bytes == (ROOT / package["license-file"]).read_bytes()
    assert f"SPDX-License-Identifier: {identifier}" in license_bytes.decode("utf8").splitlines()


def check_example_tables(root):
    """Require the same measurements in each language and in the recorded runs."""
    examples = root / "examples"
    cases = json.loads((examples / "edge-cases-v0.7.1.json").read_bytes())
    handoff = json.loads((examples / "handoff-v0.7.1.json").read_bytes())
    node = cases["verified"]["node_copy"]
    for name in ("README.md", "README.en.md"):
        text = (root / name).read_text("utf8")
        # Strip Markdown emphasis and ignore translated labels and units.
        rows = {
            tuple(tuple(re.findall(r"\d+(?:\.\d+)?", cell)) for cell in line.split("|")[2:-1])
            for line in text.splitlines() if line.startswith("|") and line.endswith("|")
        }
        for key in ("default", "bytes", "both"):
            pages = cases["budget_pages"][key]
            first = pages[0]
            expected = ((str(first["bytes"]), str(first["tokens"])),
                        tuple(str(p["rows"]) for p in pages),
                        (str(sum(p["tokens"] for p in pages)),))
            if expected not in rows:
                raise ValueError(f"Stale budget table for {key} in {name}")
        for key in ("spanpaw", "python"):
            result = handoff["results"][key]
            args, output = result["arg_tokens"], result["median_tokens"]
            expected = ((str(args),), (str(output),), (str(args + output),),
                        (f"{result['median_ms']:.2f}",))
            if expected not in rows:
                raise ValueError(f"Stale 1 MiB measurement for {key} in {name}")
        for digest in ("source_and_copy_sha256", "compact_sha256"):
            if node[digest][:12] not in text:
                raise ValueError(f"Missing JSON byte comparison in {name}")


def development(version):
    return re.fullmatch(r"(\d+\.\d+\.\d+)-dev\.\d+", version)


def check_downloads(root, repository, version):
    base = f"{repository}/releases"
    # Local development kits keep both front pages on the same published
    # release. A real release must link every artifact at its own version.
    if dev := development(version):
        home = (root / "README.md").read_text("utf8")
        match = re.search(re.escape(base) + r'/tag/v(\d+\.\d+\.\d+)(?=[")])', home)
        if not match or tuple(map(int, match[1].split("."))) >= tuple(map(int, dev[1].split("."))):
            raise ValueError("Expected a published version preceding the development kit")
        for name in ("README.md", "README.en.md"):
            page = (root / name).read_text("utf8")
            if (f"v{version}" not in page or f"{base}/download/v{version}" in page
                    or f"{base}/tag/v{version}" in page):
                raise ValueError(f"Missing development note or unpublished link in {name}")
        version = match[1]
    stem = f"SpanPaw-v{version}"
    kit = f"{stem}-windows-x86_64"
    for name in ("README.md", "README.en.md"):
        text = (root / name).read_text("utf8")
        links = set(re.findall(r'(?:href="|\]\()(https://[^"\s)]+)', text))
        expected = {f"{base}/tag/v{version}"}
        for file in [kit + ".zip", kit + ".zip.sha256", kit + ".mcpb", stem + "-source.zip", "SHA256SUMS"]:
            expected.add(f"{base}/download/v{version}/{file}")
        if not expected <= links:
            raise ValueError(f"Missing preview downloads in {name}: {sorted(expected - links)}")


def check_docs(root):
    check_example_tables(root)
    pattern = re.compile(r"(?i)(?<![a-z0-9:/])[a-z]:[\\/]")
    for name in ["README.md", "README.en.md", "docs/guide.md", "docs/guide.zh-CN.md",
                 "docs/agent-use.md", "AGENTS.md", "skills/query-local-files/SKILL.md",
                 "skills/query-local-files/references/reading.md",
                 "skills/query-local-files/references/writing.md",
                 "llms.txt", "SECURITY.md", "showcase.html"]:
        text = (root / name).read_text("utf8")
        for number, line in enumerate(text.splitlines(), 1):
            if re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]", line):
                raise ValueError(f"Unexpected control character in {name} at line {number}")
            if pattern.search(line):
                raise ValueError(f"Machine-specific path in {name} at line {number}")
        for ref in re.findall(r'\]\(([^()\s]+)\)|(?:src|srcset|href)="([^"]+)"', text):
            target = "".join(ref).partition("#")[0]
            if not target or target.startswith(("https://", "http://", "mailto:")):
                continue
            path = ((root / name).parent / target).resolve()
            if not path.is_relative_to(root) or not path.is_file():
                raise ValueError(f"Broken local link in {name} to {target}")


def check_source(archive, version, tree="HEAD"):
    """Compare all source files with their Git blobs, without extracting the ZIP."""
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    line = archive.with_name(archive.name + ".sha256").read_text("ascii").strip()
    assert line == f"{digest}  {archive.name}", "Source checksum mismatch"
    raw = subprocess.check_output(["git", "ls-tree", "-rz", "--full-tree", tree], cwd=ROOT)
    expected = {}
    for record in raw.rstrip(b"\0").split(b"\0"):
        header, path = record.split(b"\t", 1)
        mode, kind, oid = header.split()
        assert kind == b"blob" and mode in (b"100644", b"100755"), "Non-regular source"
        name = path.decode("utf8")
        assert not (PurePosixPath(name).is_absolute()
                    or {".git", ".."}.intersection(name.split("/"))
                    or "\\" in name or ":" in name), name
        expected[f"SpanPaw-v{version}/{name}"] = oid
    with zipfile.ZipFile(archive) as source:
        assert not source.comment and source.testzip() is None
        assert len(source.namelist()) == len(expected) and set(source.namelist()) == expected.keys()
        with subprocess.Popen(["git", "cat-file", "--batch"], cwd=ROOT,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as blobs:
            try:
                for entry in source.infolist():
                    name = entry.filename
                    assert not entry.comment and not entry.extra and stat.S_ISREG(entry.external_attr >> 16)
                    blobs.stdin.write(expected[name] + b"\n")
                    blobs.stdin.flush()
                    oid, kind, size = blobs.stdout.readline().split()
                    assert oid == expected[name] and kind == b"blob"
                    raw = blobs.stdout.read(int(size))
                    assert blobs.stdout.read(1) == b"\n"
                    content = source.read(entry)
                    if name.endswith(".cmd"):
                        content = content.replace(b"\r\n", b"\n")
                    assert content == raw, f"Source differs from committed blob at {name}"
            finally:
                blobs.stdin.close()
            assert blobs.wait(timeout=15) == 0
    print(f"Verified {archive.name} against {len(expected)} Git blobs, including binary examples")


def unpack(archive, directory):
    with zipfile.ZipFile(archive) as zf:
        assert len(set(zf.namelist())) == len(zf.namelist())
        assert zf.testzip() is None
        for item in zf.infolist():
            path = PurePosixPath(item.filename)
            assert not path.is_absolute() and ".." not in path.parts
            assert "\\" not in item.filename and ":" not in item.filename
            assert not stat.S_ISLNK(item.external_attr >> 16)
            if item.is_dir():
                continue
            target = directory / path
            assert target.resolve().is_relative_to(directory)
            target.parent.mkdir(exist_ok=True, parents=True)
            with target.open("xb") as f:
                f.write(zf.read(item))
            if item.external_attr >> 16 & 0o111:
                target.chmod(0o755)


def rpc(command, cwd):
    meta = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {}}
    calls = [
        ("server/discover", {}),
        ("tools/list", {}),
        ("tools/call", {"name": "io_query", "arguments": {
            "resource": "jobs.csv", "where": ["status = failed"],
            "select": ["job", "code"], "max_tokens": 128}}),
        ("tools/call", {"name": "io_query", "arguments": {
            "resource": "traffic.jsonl", "pointers": True, "where": ["/http/status >= 500"],
            "count_by": "service", "limit": 2, "compact": True, "max_tokens": 128}}),
        ("tools/call", {"name": "io_inspect", "arguments": {
            "resource": "traffic.jsonl", "fields": True}}),
        ("tools/call", {"name": "io_search", "arguments": {
            "resource": "build.log", "reverse": True, "first": True, "snippet": 20,
            "contains": "ERROR", "context": 1, "compact": True, "max_tokens": 180}}),
        ("tools/call", {"name": "io_query", "arguments": {
            "resource": "settings.json", "array": "/targets", "where": ["name = server"],
            "offsets": True, "select": ["features"], "compact": True}}),
        ("tools/call", {"name": "io_query", "arguments": {
            "resource": "probes.csv", "no_header": True, "delimiter": ";",
            "where": ["col2 >= 500"], "select": ["col1", "col2"], "compact": True}}),
        ("tools/call", {"name": "io_inspect", "arguments": {
            "resource": "latency.ipynb", "fields": True}}),
        ("tools/call", {"name": "io_search", "arguments": {
            "resource": ["incident.pdf", "incident.docx", "incident.pptx", "traffic.xlsx",
                         "traffic.jsonl.gz"], "contains": "web", "locations": True, "compact": True}}),
        ("tools/call", {"name": "io_read", "arguments": {
            "resource": "incident.zip", "member": "reports/traffic.xlsx", "cells": "A22:D22"}}),
        ("tools/call", {"name": "io_query", "arguments": {
            "resource": "traffic.xlsx", "where": ["service = web", "status >= 500"],
            "first": True, "select": ["request", "status", "source_line"]}}),
        ("tools/call", {"name": "io_read", "arguments": {
            "resource": "incident.pptx", "slides": "3"}}),
    ]
    frames = [{"id": i, "jsonrpc": "2.0", "method": op, "params": dict(p, _meta=meta)}
              for i, (op, p) in enumerate(calls, 1)]
    data = "".join(json.dumps(f) + "\n" for f in frames).encode()
    out = subprocess.check_output(command, cwd=cwd, input=data, timeout=30)
    responses = [json.loads(s) for s in out.splitlines()]
    assert [r["id"] for r in responses] == list(range(1, len(calls) + 1))
    info, listing, answer, ranking, schema, log, node, probes, notebook, *extra = [
        r["result"] for r in responses]
    mixed, inside, first, deck = [v["structuredContent"] for v in extra]
    assert mixed["state"] == "done"
    assert [[p["at"][key] for p in part["items"]]
            for part, key in zip(mixed["items"], ["page", "paragraph", "slide", "row", "line"],
                                 strict=True)] == [[1, 2], [14], [2, 3], [22, 23, 24, 25], [21, 22, 23, 24]]
    assert inside["member"] == "reports/traffic.xlsx"
    assert inside["items"][0]["value"] == {"A": 20, "B": "web", "C": 503, "D": 21}
    assert first["first"] and first["items"] == [{"at": {"row": 22}, "value": {
        "request": 20, "status": 503, "source_line": 21}}]
    assert "20\t503\t21\t22" in deck["items"][0]["value"]
    assert probes["structuredContent"]["items"] == [
        {"at": {"row": 1}, "value": {"col1": "api", "col2": "503"}},
        {"at": {"row": 3}, "value": {"col1": "worker", "col2": "502"}}]
    assert notebook["structuredContent"]["fields"]["/cells/1/source/0"] == ["string"]
    rank = ranking["structuredContent"]
    assert rank["count"] == 6 and rank["exact"] and rank["other"] == 1
    assert rank["items"] == [{"value": "api", "count": 3}, {"value": "worker", "count": 2}]
    assert schema["structuredContent"]["fields"]["/http/status"] == ["number"]
    line, = log["structuredContent"]["items"]
    assert line["hit"] == {"start": 74, "end": 79} and line["at"]["from_end"] == 3
    assert line["context"] == {"before": ["WARN using the default target"],
                               "after": ["INFO writing diagnostic.bin"], "start": 44, "end": 168}
    item, = node["structuredContent"]["items"]
    assert item["at"] == {"row": 2, "start": 74, "end": 113}
    assert item["value"] == {"features": ["mcp"]}
    assert "2026-07-28" in info["supportedVersions"]
    assert {t["name"] for t in listing["tools"]} == {
        "io_read", "io_query", "io_diff", "io_search", "io_inspect"}
    assert answer["structuredContent"]["items"][0]["value"] == {"job": "build-cli", "code": "E0308"}
    server = info["_meta"]["io.modelcontextprotocol/serverInfo"]
    assert server["name"] == "spanpaw"
    return server["version"]


def check(portable, temp, rebuilt=None):
    check_docs(ROOT)
    unpack(portable, temp)
    app = temp / "SpanPaw"
    exe = app / ("spanpaw.exe" if os.name == "nt" else "spanpaw")
    if rebuilt is not None:
        if exe.read_bytes() != rebuilt.read_bytes():
            raise ValueError("The independently rebuilt executable differs from the kit")
        print("Independent executable matches the kit byte-for-byte")

    def cli(*args):
        return json.loads(subprocess.check_output([exe, *args], cwd=app, timeout=30))

    if os.name == "nt":
        demo = subprocess.check_output([os.environ["COMSPEC"], "/D", "/C", "demo.cmd --no-pause"],
                                       cwd=app, timeout=45)
        replies = [json.loads(s) for s in demo.splitlines() if s.startswith(b"{")]
        assert len(replies) == 5 and all(v["state"] == "done" for v in replies)
        assert replies[0]["items"][0]["value"]["status"] == 503
        assert replies[1]["items"][0]["value"]["D"] == 21
        assert replies[2]["items"][0]["at"]["slide"] == 3
        assert replies[3]["items"][0]["value"]["request"] == 20
        assert replies[4]["count"] == 6 and replies[4]["exact"]

    # A stale ZIP can contain the correct executable. Exercise documented inputs.
    full = cli("read", "examples/traffic.jsonl", "--full", "--compact")
    assert full["state"] == "done" and full["text"].encode() == (app / "examples/traffic.jsonl").read_bytes()
    pdf = cli("read", "examples/incident.pdf", "--pages", "2")
    assert pdf["text_only"] and pdf["items"][0]["at"] == {"page": 2}
    assert "Request 20 is the only web failure" in pdf["items"][0]["value"]
    word = cli("read", "examples/incident.docx", "--paragraphs", "8-10")
    assert word["story"] == "main" and [item["value"] for item in word["items"]] == ["api", "3", "0, 4, 8"]
    opts = ["--no-header", "--delimiter", ";"]
    table = cli("inspect", "examples/probes.csv", "--fields", *opts)
    assert table["header"] is False and table["delimiter"] == ";"
    assert set(table["fields"]) == {"col1", "col2", "col3"}
    assert cli("query", "examples/probes.csv", "--count", *opts)["count"] == 3
    first = cli("write", "probe.csv", "--from", "examples/probes.csv", "--rows", "1", *opts)
    assert first["committed"] and (app / "probe.csv").read_bytes() == b"api;503;edge-a\n"
    result = cli("query", "examples/latency.ipynb", "--array", "/cells", "--where",
                 "cell_type = code", "--select", "source", "--compact")
    assert result["items"] == [{"at": {"row": 2}, "value": {
        "source": ["latency_ms = [12, 48, 210]\n", "max(latency_ms)"]}}]
    page = cli("query", "examples/jobs.csv", "--where", "status = failed",
               "--select", "job,code", "--offsets", "--max-tokens", "128")
    assert page["state"] == "done" and len(page["items"]) == 1
    item = page["items"][0]
    assert item["value"] == {"job": "build-cli", "code": "E0308"}
    assert (item["at"]["start"], item["at"]["end"]) == (46, 426)
    saved = cli("write", "failed.txt", "--from", "examples/jobs.csv", "--bytes", "46:426",
                "--if-source-version=" + page["version"], "--expect-bytes", "380")
    assert saved["committed"]
    assert (app / "failed.txt").read_bytes() == (app / "examples/jobs.csv").read_bytes()[46:426]
    args = ["query", "examples/gallery.jsonl", "--where", "done = false", "--select", "zh",
            "--limit", "2", "--max-bytes", "512", "--max-tokens", "160"]
    page = cli(*args)
    assert page["state"] == "more"
    assert cli(*args, "--cursor", page["next"])["state"] == "done"
    brand = "examples/brand"
    cover = f"{brand}/spanpaw-cover.png"
    listing = cli("read", brand, "--limit", "3")
    assert listing["state"] == "more"
    assert [entry["name"] for entry in listing["items"]] == [
        "spanpaw-cover.png", "spanpaw-kit.svg", "spanpaw-match.svg"]
    image = cli("inspect", cover)
    assert (image["format"], image["width"], image["height"]) == ("png", 2172, 724)
    preview = cli("read", cover, "--max-edge", "480")
    image_bytes = base64.b64decode(preview["data_b64"], validate=True)
    assert image_bytes.startswith(b"\x89PNG\r\n\x1a\n")
    assert preview["preview"] and preview["image_bytes"] == len(image_bytes) < image["size_bytes"]
    saved = cli("write", "cover-copy.png", "--from", cover,
                "--if-source-version=" + image["version"], "--expect-bytes", str(image["size_bytes"]))
    assert saved["committed"] and saved["bytes_written"] == image["size_bytes"]
    assert (app / "cover-copy.png").read_bytes() == (app / cover).read_bytes()
    for readme in ("README.md", "README.en.md"):
        text = (app / readme).read_text("utf8")
        assert cover in text and f"bytes_written: {image['size_bytes']}" in text
    assert cli("search", "examples/build.log", "--contains", "ERROR")["items"][0]["at"]["line"] == 4
    assert cli("query", "examples/traces.jsonl", "--where", "ms >= 200",
               "--select", "id", "--first")["items"][0]["value"]["id"] == "002"
    # Verify one-call local delivery and refusal to overwrite or publish partial output.
    chosen = ["--from", "examples/jobs.csv", "--where", "status = failed",
              "--report-fields", "job,code", "--max-tokens", "160"]
    copy = cli("write", "first.txt", *chosen)
    assert copy["committed"] and copy["matches"] == 1 and copy["value"] == item["value"]
    assert copy["bytes_written"] == 380 and copy["at"] == item["at"]
    assert (app / "first.txt").read_bytes() == (app / "examples/failed.txt").read_bytes()
    for target, params, code, reason in [
            ("first.txt", chosen, 4, "EXISTS"),
            ("many.txt", ["--from", "examples/traffic.jsonl", "--pointers",
                          "--where", "/http/status >= 500"], 4, "MATCH_COUNT"),
            ("partial.txt", [*chosen, "--max-scan-bytes", "64"], 5, "SCAN_LIMIT")]:
        refused = subprocess.run([exe, "write", target, *params], cwd=app,
                                 capture_output=True, timeout=30)
        error = json.loads(refused.stdout)
        assert refused.returncode == code and error["error"]["code"] == reason
        assert error["committed"] is False
    assert (app / "first.txt").read_bytes() == (app / "examples/failed.txt").read_bytes()
    assert not (app / "many.txt").exists() and not (app / "partial.txt").exists()
    assert cli("write", "node.json", "--from", "examples/settings.json",
               "--path", "/targets/1")["bytes_written"] == 39
    assert (app / "node.json").read_bytes() == (app / "examples/settings.json").read_bytes()[74:113]
    assert cli("write", "record.txt", "--from", "examples/jobs.csv", "--rows", "2")["committed"]
    assert (app / "record.txt").read_bytes() == (app / "first.txt").read_bytes()
    first = cli("query", "examples/gallery.jsonl", "--where", "done === false", "--select", "en",
                "--limit", "2", "--compact", "--save-next", "resume.spanpaw")
    assert first["state"] == "more" and "resource" not in first
    tail = cli("next", "resume.spanpaw")
    assert tail["state"] == "done" and tail["items"][0]["at"]["row"] == 5
    config = ["mcp", "--root", "examples", "--print-config", "--tools", "inspect,query", "--client"]
    codex = tomllib.loads(subprocess.check_output(
        [exe, *config, "codex"], cwd=app, timeout=30).decode("utf8"))["mcp_servers"]["spanpaw"]
    assert Path(codex["command"]).samefile(exe)
    assert codex["args"][-2:] == ["--tools", "inspect,query"]
    for key, client in (("servers", "vscode"), ("mcpServers", "claude")):
        assert cli(*config, client)[key]["spanpaw"]["args"] == codex["args"]
    check_docs(app)
    brief = subprocess.check_output([exe, "help", "--agent"], cwd=app, timeout=15)
    assert brief.count(b"\nspanpaw ") == 15
    assert all(item in brief for item in (b"--if-plan", b"--cursor", b"partial"))
    sizes = json.loads((app / "examples/edits-v0.7.1.json").read_bytes())["checks"]["brief"]
    assert sizes["agent"]["bytes"] == len(brief) and 300 <= sizes["agent"]["tokens"] <= 500
    assert sizes["agent"]["tokens"] < sizes["full"]["tokens"]
    # The visible copy is for manual installation. The project-local copy
    # is discoverable even in an extracted folder with no Git metadata.
    skill = Path("skills/query-local-files")
    expected = {f.relative_to(ROOT / skill) for f in (ROOT / skill).rglob("*") if f.is_file()}
    for folder in (app / skill, app / ".agents" / skill):
        assert {f.relative_to(folder) for f in folder.rglob("*") if f.is_file()} == expected
        for leaf in expected:
            assert (folder / leaf).read_bytes() == (ROOT / skill / leaf).read_bytes(), leaf
    assert (app / "tools/check_codex.py").read_bytes() == (ROOT / "tools/check_codex.py").read_bytes()
    for name in ["README.md", "README.en.md", "AGENTS.md", "LICENSE", "SECURITY.md", "llms.txt", "showcase.html",
                 "tools/check_skill.py",
                 "docs/guide.md", "docs/guide.zh-CN.md", "docs/agent-use.md",
                 "tools/check_agent_workflows.py", "tools/check_workflow.py",
                 "tools/check_log_window.py", "tools/check_record_io.py", "tools/compare_tasks.py", "tools/compare_edits.py",
                 "tools/baselines.py", "tools/workloads.py", "tools/compare.py", "tools/benchmark.py",
                 "tools/check_interop.py", "tools/check_mcp2.py",
                 "examples/cli-search-v0.7.1.jsonl", "examples/large-io-v0.7.1.jsonl",
                 "tools/check_full_read.py", "tools/compare_documents.py", "tools/MeasureNative.cs",
                 "tools/compare_previews.py", "tools/PreviewNative.cs",
                 "examples/workflow-v0.4.1.json", "examples/cli-tasks-v0.4.0.json", "examples/traffic.jsonl",
                 "tools/check_multiformat.py", "tools/check_vision.py", "tools/office_cases.py",
                 "tools/render_evidence.py", "tools/readme_charts.py", "tools/check_handoff.py",
                 "tools/check_examples.py", "tools/check_edits.py", "tools/check_document_edits.py",
                 "examples/handoff-v0.7.1.json", "examples/multiformat-v0.7.1.json",
                 "examples/edge-cases-v0.7.1.json", "examples/scanned-tickets.pdf", "examples/windows-jobs.csv",
                 "examples/bounded-400-v0.7.1.json", "examples/cli-tasks-v0.7.1.json",
                 "examples/compare-documents-v0.7.1.json", "examples/full-read-v0.7.1.json",
                 "examples/record-io-v0.7.1.json", "examples/vision-v0.6.0.json",
                 "examples/edits-v0.7.1.json", "examples/previews-v0.7.1.json",
                 "examples/workflow-v0.7.1.json",
                 "examples/incident.pdf", "examples/incident.docx", "examples/incident.pptx",
                 "examples/traffic.xlsx", "examples/incident.zip", "examples/traffic.jsonl.gz",
                 "examples/compare-documents-v0.5.0.json", "examples/full-read-v0.5.0.json",
                 "examples/workflow-v0.5.0.json",
                 "examples/probes.csv", "examples/latency.ipynb"]:
        assert (app / name).read_bytes() == (ROOT / name).read_bytes(), name
    for name in ["README.md", "README.en.md"]:
        text = (app / name).read_text("utf8")
        for asset in re.findall(r'(?:src|srcset)="((?:docs/assets|examples/brand)/[^"]+)"', text):
            assert (app / asset).read_bytes() == (ROOT / asset).read_bytes(), asset
    # Catch a missing local Python import even when optional baseline tools are absent.
    for script in ("baselines", "workloads", "benchmark"):
        subprocess.run([sys.executable, "-B", f"tools/{script}.py", "--help"],
                       cwd=app, stdout=subprocess.DEVNULL, check=True, timeout=15)
    # The documented checks also need to run entirely from the extracted kit.
    subprocess.run([sys.executable, "-B", "tools/render_evidence.py", "--check"],
                   cwd=app, check=True, timeout=15)
    skill_report = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_skill.py", exe, "--skill", app / ".agents" / skill,
         "--temp-dir", temp], cwd=app, timeout=120))
    assert skill_report["restored"] and skill_report["cells"] == [503, 200]
    multi = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_multiformat.py", exe], cwd=app, timeout=90))
    assert multi["verified"]["positions"] == {"paragraph": [14], "page": [1, 2], "slide": [2, 3],
                                               "row": [22, 23, 24, 25], "line": [21, 22, 23, 24]}
    assert multi["verified"]["failure"]["value"]["request"] == 20
    assert multi["preview"]["dimensions"] == [480, 160]
    full_report = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_full_read.py", exe], cwd=app, timeout=90))
    assert full_report["files"] == 6 and full_report["cli_mcp_pairs"] >= 6
    edit = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_edits.py", exe, "--temp-dir", temp],
        cwd=app, timeout=90))
    assert edit == {
        "source_bytes": 1048658, "removed_bytes": 4, "inserted_bytes": 2, "row": 2,
        "stale_retry": "VERSION_CONFLICT",
        "restored_sha256": "c406c5292d17e1f009edd7828b06f89ee9dd680c933bc3aba08ddf97037390f9",
    }
    documents = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_document_edits.py", exe, "--temp-dir", temp],
        cwd=app, timeout=90))
    assert documents["unchanged_office_parts"] == 76
    assert set(documents["preview_bytes"]) == {
        "review.docx", "review.xlsx", "review.pptx", "review.pdf", "review.jsonl.gz", "review.zip",
    }
    assert all(0 < size <= 512 for size in documents["preview_bytes"].values())
    for script, report in [("check_handoff", "handoff"), ("check_examples", "edge-cases")]:
        result = json.loads(subprocess.check_output(
            [sys.executable, "-B", f"tools/{script}.py", exe, "--temp-dir", temp],
            cwd=app, timeout=90))
        baseline = json.loads((app / f"examples/{report}-v0.7.1.json").read_bytes())
        assert result["verified"] == baseline["verified"], report
    workflow = subprocess.check_output(
        [sys.executable, "-B", "tools/check_agent_workflows.py", exe, "--temp-dir", temp],
        cwd=app, timeout=60)
    assert json.loads(workflow)["verified"] == json.loads(
        (app / "examples/workflow-v0.7.1.json").read_bytes())["verified"]
    # No third-party tools are needed to replay the three Python comparisons.
    tasks = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/compare_tasks.py", exe, "--rounds", "1", "--temp-dir", temp],
        cwd=app, timeout=90))
    recorded = json.loads((app / "examples/cli-tasks-v0.7.1.json").read_bytes())["standard"]
    pairs = {(r["task"], r["tool"]) for r in tasks["results"]}
    assert pairs == {(task, tool) for task in ("price_early", "price_last", "csv_copy")
                     for tool in ("spanpaw", "python")}
    assert tasks["verified"] == {k: recorded["verified"][k]
                                 for k in ("price_early", "price_last", "csv_copy", "copied_sha256")}
    window = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_log_window.py", exe, "--small", "--temp-dir", temp],
        cwd=app, timeout=60))
    assert window["saved_bytes"] == 124 and window["max_scan_bytes"] == 4096
    assert window["outside_window"] == "partial" and window["changed_source"] == "VERSION_CONFLICT"
    cfg = cli("mcp", "--root", "examples", "--print-config")["mcpServers"]["spanpaw"]
    version = rpc([cfg["command"], *cfg["args"]], temp)
    package = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["package"]
    assert package["name"] == "spanpaw" and package["version"] == version
    assert subprocess.check_output([exe, "--version"], cwd=app, timeout=30).decode().strip() == f"spanpaw {version}"
    bundle = portable.with_suffix(".mcpb")
    base = temp / "MCP bundle"
    unpack(bundle, base)
    manifest = json.loads((base / "manifest.json").read_bytes())
    assert manifest["version"] == version and manifest["name"] == "spanpaw"
    assert manifest["display_name"].startswith("SpanPaw")
    assert manifest["repository"]["url"] == package["repository"]
    check_license(manifest, (base / "LICENSE").read_bytes())
    picker = manifest["user_config"]["root"]
    assert picker["required"] is True and picker["type"] == "directory" and "default" not in picker
    assert (base / manifest["server"]["entry_point"]).read_bytes() == exe.read_bytes()
    for directory in [app, base]:
        notes = (directory / "notices/THIRD-PARTY.txt").read_text("utf8")
        assert "tiktoken-rs" in notes and "OpenAI" in notes
        assert "Adobe Symbol Encoding to Unicode" in notes and "1991-2011 Unicode, Inc." in notes
    cfg = manifest["server"]["mcp_config"]
    assert cfg == {"command": "${__dirname}/" + manifest["server"]["entry_point"],
                   "args": ["mcp", "--root", "${user_config.root}"]}
    invocation = [s.replace("${__dirname}", str(base)).replace("${user_config.root}", str(app / "examples"))
                  for s in [cfg["command"], *cfg["args"]]]
    assert rpc(invocation, temp) == version
    if portable.name.endswith("-windows-x86_64.zip"):
        check_downloads(app, package["repository"], version)
        descriptor = portable.parent / "server.json"
        if development(version):
            assert not descriptor.exists(), "Local development kits must omit registry links"
        else:
            meta = json.loads(descriptor.read_bytes())
            assert meta["version"] == version
            assert meta["name"] == "io.github.yiguoyi1/spanpaw"
            assert meta["repository"]["url"] == package["repository"]
            pkg, = meta["packages"]
            assert pkg["identifier"] == f"{package['repository']}/releases/download/v{version}/{bundle.name}"
            assert pkg["fileSha256"] == hashlib.sha256(bundle.read_bytes()).hexdigest()
    source = portable.with_name(f"SpanPaw-v{version}-source.zip")
    if source.exists():
        check_source(source, version)
    for artifact in [portable, bundle]:
        digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
        assert (artifact.with_name(artifact.name + ".sha256")).read_text("ascii").strip() == f"{digest}  {artifact.name}"
    print(f"Verified {portable.name}, {bundle.name}, exact copies, refusal paths, configs, MCP, workflows and checksums")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("portable", type=Path)
    parser.add_argument("--rebuilt", type=Path, help="Compare the kit with a separate local build")
    options = parser.parse_args()
    if not __debug__:
        parser.error("Run with Python assertions enabled")
    with tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR"), prefix="spanpaw 验证 ") as folder:
        check(options.portable.resolve(strict=True), Path(folder).resolve(), options.rebuilt)
