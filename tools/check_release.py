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
HOMES = ("README.md", "README.en.md")
REPORTS = ("docs/results.zh-CN.md", "docs/results.md")
RECIPES = ("docs/recipes.zh-CN.md", "docs/recipes.md")
EXTRA_DOCS = (*REPORTS, *RECIPES, "docs/agent-history.md")


def check_license(manifest, license_bytes):
    package = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["package"]
    identifier = "LicenseRef-MITNC-1.0"
    assert manifest["license"] == identifier, "MCPB has a stale project license"
    assert "license" not in package and package["license-file"] == "LICENSE"
    assert license_bytes == (ROOT / package["license-file"]).read_bytes()
    assert f"SPDX-License-Identifier: {identifier}" in license_bytes.decode("utf8").splitlines()


def check_development_runs(root, reports, name, text, rows):
    """Cross-check published task costs, independently of language and release host."""
    pipeline, pages, groups, edits, overlap, scaling, routes, full, large = reports
    # The image comparisons use a separate archived executable.
    previews = json.loads((root / "examples/previews-v0.8.0-dev.1.json").read_bytes())
    if previews["sha256"] not in (root / "docs/benchmarks.md").read_text("utf8"):
        raise ValueError("Missing historical preview build")
    digest = pipeline["sha256"]
    if (not re.fullmatch("[0-9a-f]{64}", digest)
            or any(data["sha256"] != digest for data in reports)
            or digest not in (root / "docs/benchmarks.md").read_text("utf8")):
        raise ValueError("Inconsistent development benchmark executables")

    def require(case, *cells):
        expected = tuple(c if isinstance(c, tuple) else (c,) for c in cells)
        if expected not in rows:
            raise ValueError(f"Stale {case} measurement in {name}, expected {expected}")

    def elapsed(case, key, through=False):
        phases = ("milliseconds", "through_read_ms") if through else ("milliseconds",)
        return tuple(f'{case[phase][key]["median"]:.2f}' for phase in phases)

    if (not routes["verified"] or routes["rounds"] != 101 or routes["warmups"] != 5
            or [g["matches"] for g in routes["cases"]] != [2, 960, 7680, 7680, 960, 2]):
        raise ValueError("Incomplete route measurements")
    if (pipeline["rounds"] != 11 or pages["rounds"] != 9 or groups["rounds"] != 21
            or overlap["rounds"] != 101 or overlap["view"] != "packed_lines"
            or full["rounds"] != 101 or full["view"] != "full"
            or full["config_sha256"] != overlap["config_sha256"]):
        raise ValueError("Incomplete paging, file group or overlap measurements")
    for i, case in enumerate(routes["cases"]):
        if (case["enabled_first"] != (i < 3)
                or any(len(v["samples"]) != routes["rounds"] for v in case["ms"].values())
                or case["context"]["enabled"] != case["context"]["separate"]):
            raise ValueError("Inconsistent direct calls or server order")
        batch = ()
        if case["files"] == 16:
            if case["context"]["enabled_batch"] != case["context"]["batch"]:
                raise ValueError("Inconsistent batch reply overhead")
            batch = tuple(f'{case["ms"][k]["median"]:.3f}' for k in ("batch", "enabled_batch"))
        require("search routes", *(f'{case["ms"][k]["median"]:.3f}'
                                   for k in ("separate", "enabled", "plan")),
                batch, f'{case["ms"]["rg"]["median"]:.3f}')
    schema = str(routes["pipeline_schema_tokens"])
    if not re.search(rf"(?<!\d){schema} tokens?\b", text):
        raise ValueError("Missing read-only plan schema cost")

    must_cover = {"single", "checked", "two"}
    for case in pipeline["cases"]:
        if case["rows"] == 32768 and case["job"] in must_cover:
            require("first independent read " + case["job"],
                    *(elapsed(case, k, True) for k in ("cli_direct", "cli_pipeline",
                                                      "mcp_direct", "mcp_pipeline", "python_warm")))
            must_cover.remove(case["job"])
    if must_cover:
        raise ValueError("Missing delivery measurements")

    expected_jobs = ["csv_group", "jsonl_group", "json_group", "dense_lines", "sparse_lines",
                     "log_terms", "nested_counts", "json_edit_1", "json_edit_64"]
    if ([c["job"] for c in scaling["cases"]] != expected_jobs
            or not scaling["verified"] or scaling["rounds"] != 11):
        raise ValueError("Incomplete scaling measurements")
    for case in scaling["cases"]:
        job = case["job"]
        if job.endswith("_group") or job in ("nested_counts", "log_terms"):
            io = case["windows_process_read_bytes"]
            size = case["source_bytes"]
            if (case["count_steps"] != case["groups"]
                    or not size <= io["counts_mcp"] < size + 8192
                    or not 0 <= io["direct_counts_mcp"] - size * case["count_steps"] < 8192):
                raise ValueError(f"Unexpected scan volumes for {job}")
        if job in ("nested_counts", "log_terms"):
            if job == "nested_counts":
                assert case["counts"] == {"failed": 16384, "web": 5462, "slow": 11144, "both": 2786}
                others = ("duckdb_cli", "jq_cli")
            else:
                assert case["matches"] == 526336
                others = ("rg_cli_per_term",)
            require(job, *elapsed(case, "counts_cli"),
                    tuple(elapsed(case, key)[0] for key in others),
                    tuple(str(round(io[key] / 1024**2)) for key in ("direct_counts_mcp", "counts_mcp")))
            continue
        if job.endswith("_group"):
            keys = ("spanpaw_cli", "spanpaw_mcp", "python_warm", "duckdb_cli", "jq_cli")
            if (case["rows"], case["groups"], case["matches"]) != (65536, 8, 32768):
                raise ValueError("Mismatched grouped input")
        elif job.endswith("_lines"):
            keys = ("spanpaw_cli", "rg_cli", "python_warm", "spanpaw_mcp", "pipeline_mcp")
            if case["rows"] != 524288 or case["matches"] * case["stride"] != case["rows"]:
                raise ValueError("Mismatched log input")
        else:
            keys = ("spanpaw_cli", "spanpaw_mcp", "python_warm", "jq_cli")
            if case["rows"] != 125000 or str(case["changes"]) != job.split("_")[-1]:
                raise ValueError("Mismatched JSON input")
        require(job, *(elapsed(case, k, job.startswith("json_edit_"))
                       if (job, k) != ("csv_group", "jq_cli") else () for k in keys))
    for source in ("scene2.jpg", "scene12.jpg", "scene12-fat.jpg", "scene2.png", "cover.png"):
        series = previews["preview"]
        revisit = previews["revisit"][source]["same"]["total"]
        require("preview " + source,
                *(f'{series[source + "::" + key][metric]["p50"]:.2f}'
                  for key, metric in (("span", "total"), ("wic", "total"), ("pil", "core"))),
                f'{revisit["p50"]:.2f}')
    for n in (1, 64):
        require("dimensions", *(f'{previews["dim_paired"][f"{k}_{n:02}"]["total"]["p50"]:.2f}'
                                for k in ("span", "wic")))

    for case in pages["cases"]:
        both = [case["groups"][k] for k in ("spanpaw", "python_cached")]
        require("page sequence", *(f'{s["total_ms"]["median"]:.2f}' for s in both),
                *(f'{s["peak_working_set"]["median"] / 1024**2:.1f}' for s in both))
    for case in groups["cases"]:
        series = case["groups"]
        keys = ("spanpaw_cli", "python_cli", "rg_cli", "spanpaw_mcp", "python_stdio")
        require("multi-file " + case["op"],
                *(f'{series[k]["ms"]["median"]:.2f}' if k in series else () for k in keys))

    for key in ("spanpaw_serial", "spanpaw_parallel", "python_thread", "python_rg"):
        entry = overlap["groups"][key]
        require("concurrent read " + key, (str(entry["config_first"]), str(overlap["rounds"])),
                *(f'{entry["config_ms"][p]:.2f}' for p in ("median", "p95", "p99")),
                f'{entry["total_ms"]["median"]:.2f}')

    def median(task, method, metric="total"):
        suite = edits["log" if task in ("append", "edit") else "documents"]
        return f'{suite["results"][task + "/" + method][metric]["p50"]:.2f}'

    for task in ("edit", "append", "offsets", "literal", "json", "xlsx", "docx", "zip"):
        other = "py_stage_sync" if task in ("append", "edit") else "py_stage"
        values = (median(task, other),)
        if task == "json":
            values += (median(task, "jq"),)
        require(task, median(task, "sp_version"), median(task, "sp_version", "including_inspect"),
                median(task, "sp_plan"), values)
    transfers = edits["transfers"]["results"]
    if (edits["log"]["size_mib"] != 32 or edits["transfers"]["size_mib"] != 32
            or large["log"]["size_mib"] != 1024):
        raise ValueError("Wrong write benchmark inputs")
    for key in ("same/sp_cli", "same/cmp_cli", "last/sp_version", "last/py_compare_stage"):
        value = transfers[key]["total"]
        if value["n"] != 11 or f'{value["p50"]:.2f}' not in text:
            raise ValueError(f"Missing transfer measurement for {key} in {name}")
    for key in ("append/sp_version", "append/win32_sync"):
        value = large["log"]["results"][key]["total"]
        if value["n"] != 1 or f'{value["p50"]:,.2f}' not in text:
            raise ValueError(f"Missing single observation for {key} in {name}")
    for v in (median("offsets", "sp_pipeline"), median("append", "win32_sync"),
              median("edit", "win32_sync"), str(pipeline["pipeline_schema_tokens"])):
        if v not in text:
            raise ValueError(f"Missing measurement {v} in {name}")


def check_large_io_tables(root):
    """Keep local measurements reproducible without requiring the same filesystem."""
    import math
    import statistics
    log = json.loads((root / "examples/large-io-v0.9.5.json").read_bytes())
    assert log["version"] == "0.9.5" and log["append_bytes"] == 100
    assert log["delta_bytes"] == 12288 and log["poll_scan_cap"] == 16384
    assert [case["size_mib"] for case in log["cases"]] == [32, 1024]
    table = (root / "docs/benchmarks.md").read_text("utf8").split('<a id="large-io"></a>')[1]
    table = table.split('<a id="v095"></a>')[0]
    for group, n in (("results", 21), ("range_edits", 5)):
        for key in log["cases"][0][group]:
            row = []
            for case in log["cases"]:
                result = case[group][key]
                times = sorted(result["samples_ms"])
                assert len(times) == result["n"] == n * (3 if key == "mcp_end" else 1)
                assert result["p50_ms"] == round(statistics.median(times), 4)
                assert result["p95_ms"] == round(times[math.ceil(0.95 * len(times)) - 1], 4)
                cell = f"{result['p50_ms']:.3f}"
                if group == "results":
                    cell += f" / {result['p95_ms']:.3f}"
                row.append(cell)
            assert "| " + " | ".join(row) + " |" in table, key
    for locale in REPORTS:
        text = (root / locale).read_text("utf8").split('<a id="log-polling"></a>')[1]
        for key in ("mcp_direct", "python_sync", "mcp_since"):
            assert f"{log['cases'][1]['results'][key]['p50_ms']:.2f} ms" in text, key


def check_example_tables(root):
    """Require the same measurements in each language and in the recorded runs."""
    examples = root / "examples"
    cases = json.loads((examples / "edge-cases-v0.7.1.json").read_bytes())
    handoff = json.loads((examples / "handoff-v0.7.1.json").read_bytes())
    node = cases["verified"]["node_copy"]
    reports = [json.loads((examples / f"{key}-v0.9.5-dev.1.json").read_bytes())
               for key in ("pipelines", "json-pages", "file-groups", "edits", "overlap", "scaling",
                           "routes", "overlap-full", "edits-1g")]
    pipeline = reports[0]
    # Test our CRLF guarantees independently of external tool versions.
    crlf = json.loads((examples / "crlf-windows.json").read_bytes())
    actual, source = crlf["spanpaw"], crlf["original"]
    assert actual["exact"] and source["exact"]
    for field in ("bytes", "crlf", "last_line_start", "sha256"):
        assert source[field] == actual[field], field
    assert actual["range"] == [source["last_line_start"], source["bytes"]]
    assert actual["exported_bytes"] == source["bytes"] - source["last_line_start"]
    for name in REPORTS:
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
        check_development_runs(root, reports, name, text, rows)
        jobs = set()
        for case in pipeline["cases"]:
            if case["source_bytes"] != 8 * 1024**2:
                continue
            methods = ("mcp_direct", "mcp_pipeline")
            stats = case["context"]
            expected = (tuple(str(stats[m]["calls"]) for m in methods),
                        tuple(str(stats[m]["total_tokens"]) for m in methods),
                        tuple(f'{case["milliseconds"][m]["median"]:.1f}' for m in methods))
            if expected not in rows:
                raise ValueError(f"Stale pipeline measurement for {case['job']} in {name}")
            jobs.add(case["job"])
        assert jobs == {"single", "checked", "two", "log", "nested", "log_two"}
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
            raise ValueError(f"Missing release downloads in {name}: {sorted(expected - links)}")


def check_sheet_tables(root):
    """Keep workbook timings and round-trip counts tied to the same recording."""
    ref = "examples/sheet-counts-v0.9.6.json"
    data = json.loads((root / ref).read_bytes())
    assert data["version"] == "0.9.6" and data["rounds"] >= 21 and data["rows"] == 25000
    assert data["verified"] == {"failed": 3573, "recent": 144, "web": 1190}
    assert data["method"]["tokens"] == "o200k_base" and re.fullmatch("[a-f0-9]{64}", data["exe_sha256"])
    report = (root / "docs/benchmarks.md").read_text("utf8")
    for key in ("pipeline_cli", "pipeline_mcp", "three_cli", "three_mcp", "zip_xml", "openpyxl"):
        stats = data["milliseconds"][key]
        assert len(stats["samples"]) == data["rounds"] and all(s > 0 for s in stats["samples"])
        assert f'| {stats["median"]:.2f} | {stats["p95"]:.2f} |' in report, key
    for key, result in data["mcp_context"].items():
        assert result["calls"] == (3 if key == "separate" else 1)
        assert result["total_tokens"] == result["input_tokens"] + result["output_tokens"]
        assert "| " + " | ".join(str(result[k]) for k in (
            "calls", "input_tokens", "output_tokens", "total_tokens")) + " |" in report, key
    for home, name in zip(HOMES, REPORTS):
        page = (root / name).read_text("utf8")
        assert ref in page
        assert "examples/cross-format-counts.json" in (root / home).read_text("utf8")
        for method in ("pipeline_mcp", "three_mcp", "zip_xml", "openpyxl"):
            assert f'{data["milliseconds"][method]["median"]:.2f} ms' in page, (name, method)
        for values in data["mcp_context"].values():
            assert f'{values["total_tokens"]} token' in page, name


def check_developer_tables(root):
    """Both languages must reflect the same verified local measurement."""
    ref = "examples/developer-workflows-v0.9.8.json"
    data = json.loads((root / ref).read_bytes())
    assert data["version"] == "0.9.8" and data["tokenizer"] == "o200k_base"
    assert data["warmups"] == 2 and data["rounds"] == 31
    assert re.fullmatch("[a-f0-9]{64}", data["exe_sha256"])
    report = (root / "docs/benchmarks.md").read_text("utf8")
    assert ref in report and 'id="developer-workflows"' in report
    cases = {case["job"]: case for case in data["cases"]}
    assert len(cases) == len(data["cases"]) == 7
    selected = cases["selected_lines"]
    assert (selected["candidates"], selected["files"], selected["changes"]) == (9, 8, 64)
    assert selected["result_sha256"] != selected["source_sha256"]
    for case in cases.values():
        assert re.fullmatch("[a-f0-9]{64}", case["source_sha256"])
        assert case["milliseconds"].keys() == case["reply_bytes"].keys() == case["reply_tokens"].keys()
        for key, metrics in case["milliseconds"].items():
            times = sorted(metrics["samples"])
            assert len(times) == 31 and times[0] > 0
            assert times[15] == metrics["median"] and times[29] == metrics["p95"]
            row = f'| {times[15]:.2f} | {times[29]:.2f} | {case["reply_tokens"][key]:,} |'
            assert row in report, (case["job"], key)
    assert cases["locate_lines"]["source_sha256"] == cases["count_lines"]["source_sha256"]
    assert cases["locate_lines"]["hits"] == 3 and cases["locate_512"]["hits"] == 16
    for result in data["group_approval"].values():
        preview, commit = result["tokens"]
        row = f'| {preview:,} | {commit:,} | {preview+commit:,} | {result["bytes"][1]:,} |'
        assert row in report
        for name in HOMES:
            assert f'{preview+commit:,}' in (root / name).read_text("utf8")
    for home, name in zip(HOMES, REPORTS):
        highlights = (root / home).read_text("utf8")
        assert ref in highlights and "docs/benchmarks.md#developer-workflows" in highlights
        assert name in highlights
        page = (root / name).read_text("utf8")
        assert ref in page and "benchmarks.md#developer-workflows" in page
        for job in ("locate_lines", "locate_512", "scoped_literals", "scoped_large", "eight_files"):
            ms = cases[job]["milliseconds"]
            if job.startswith("locate"):
                keys = ("rg_lines", "spanpaw_packed", "mcp_packed")
            elif job == "eight_files":
                keys = ("python_cli", "spanpaw_cli_summary", "spanpaw_mcp_summary")
            else:
                keys = ("python_cli", "spanpaw_cli", "spanpaw_mcp")
            expected = " | ".join(f'{ms[k]["median"]:.2f} ms' for k in keys) + " |"
            assert expected in page, (name, job)
            if job == "eight_files":
                # The short table uses the resident Python comparison.
                keys = ("python_in_process", *keys[1:])
                expected = " | ".join(f'{ms[k]["median"]:.2f} ms' for k in keys) + " |"
            if job.startswith("locate") or job == "eight_files":
                assert expected in highlights, (home, job)
        for key in ("spanpaw_cli_summary", "python_cli", "python_in_process"):
            assert f'{selected["milliseconds"][key]["median"]:.2f} ms' in page, (name, key)
        for job in ("scoped_literals", "scoped_large", "eight_files"):
            assert f'{cases[job]["milliseconds"]["python_in_process"]["median"]:.2f}' in page, (name, job)
        assert f'{cases["locate_512"]["reply_tokens"]["spanpaw_packed"]:,} token' in page, name
        for key in ("spanpaw_cli_summary", "python_cli"):
            assert f'{cases["eight_files"]["reply_tokens"][key]:,} token' in page, name


def check_docs(root):
    check_developer_tables(root)
    check_sheet_tables(root)
    check_example_tables(root)
    check_large_io_tables(root)
    pattern = re.compile(r"(?i)(?<![a-z0-9:/])[a-z]:[\\/]")
    for name in [*HOMES, *EXTRA_DOCS, "docs/guide.md", "docs/guide.zh-CN.md",
                 "docs/tool-comparison.md", "docs/tool-comparison.zh-CN.md",
                 "skills/query-local-files/agents/openai.yaml",
                 "docs/pipeline.md", "docs/pipeline.zh-CN.md", "docs/agent-use.md", "docs/benchmarks.md", "docs/agent-trials.md",
                 "docs/roadmap.md", "docs/recovery.md", "docs/recovery.zh-CN.md",
                 "AGENTS.md", "skills/query-local-files/SKILL.md",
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


def check_proof(app, exe, temp):
    """Compare the five offline replay cards with actual CLI and MCP receipts."""
    payload = subprocess.check_output(
        [sys.executable, "-B", "tools/check_proof.py", exe, "--temp-dir", temp], cwd=app, timeout=100)
    runs = json.loads(payload)
    assert set(runs) == {"match", "cell", "id", "order", "exists"}
    plan = json.loads((app / "examples/prove-20.json").read_bytes())
    guarded = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_proof.py", exe, "--temp-dir", temp, "--before-write"],
        cwd=app, timeout=100))
    assert guarded["match"]["completed"] == 12 and guarded["match"]["bytes"] == 53
    assert guarded["order"]["error"] == "RANGE_MISMATCH" and not guarded["order"]["committed"]
    page = (app / "showcase.html").read_text("utf8")
    line = (app / "examples/traffic.jsonl").read_bytes().splitlines(keepends=True)[20]
    assert line.endswith(b"\n") and len(line) == runs["match"]["bytes"]
    citation = json.loads((app / "examples/check-citation.json").read_bytes())
    for key, steps, results in [("proof-data", plan, runs), ("citation-data", citation, guarded)]:
        marker = f'<script id="{key}" type="application/json">'
        assert page.count(marker) == 1, f"Missing replay for {key}"
        shown = json.loads(page.split(marker)[1].split("</script>", 1)[0])
        assert shown == {"plan": steps, "runs": results, "record": line[:-1].decode("utf8")}, key
    for filename in ("README.md", "README.en.md", "docs/pipeline.md", "docs/pipeline.zh-CN.md", "showcase.html"):
        content = (app / filename).read_text("utf8")
        for example in ("prove-20", "check-citation"):
            assert f"pipeline --file examples/{example}.json" in content, (filename, example)


def check_trial_pack(app, exe, temp):
    """Use a fresh task root for each plan. Keep the grader outside it."""
    for case in ("incident", "multiline", "edit"):
        folder = temp / ("run-" + case)
        command = [sys.executable, "-B", str(app / "tools/agent_trials.py")]
        args = [case, str(folder), "--seed", "73", "--lang", "en"]
        prompt = subprocess.check_output([*command, "prepare", *args], timeout=20)
        assert prompt.strip()

        def grade(want):
            job = subprocess.run([*command, "grade", *args], stdout=subprocess.PIPE, timeout=20)
            assert job.returncode == (0 if want else 1)
            assert json.loads(job.stdout)["ok"] is want

        def execute(steps):
            payload = json.dumps({"steps": steps}).encode()
            report = json.loads(subprocess.check_output(
                [exe, "pipeline", "--stdin"], cwd=folder, input=payload, timeout=25))
            assert report["state"] == "done"
            return report

        grade(False)
        if case == "edit":
            operation = {"id": "fix", "op": "edit", "resource": "out/settings.json",
                         "backup": "out/before.json",
                         "edits": [{"path": "/service/timeout", "json": "45"},
                                   {"path": "/service/region", "text": "canary"}]}
            dry = execute([{**operation, "dry_run": True}])
            assert dry["committed"] == []
            done = execute([{**operation, "if_plan": dry["results"]["fix"]["plan"], "verify": True}])
            assert done["committed"] == ["fix"]
            assert done["results"]["fix"]["verified"] is True
        else:
            if case == "incident":
                pick = {"resource": "events.jsonl", "pointers": True,
                        "where": ["/http/status>=500", "/http/status<600"]}
                targets = [{"resource": "out/failures.jsonl"}, {"resource": "out/evidence.jsonl"}]
            else:
                pick = {"resource": "jobs.csv", "where": ["status=failed"]}
                targets = [{"resource": "out/report.csv"},
                           {"resource": "out/rows.csv", "include_header": False}]
            steps = [{"id": "pick", "op": "query", "return": "ref", **pick}]
            steps += [{"id": f"send{i}", "op": "write", "from_ref": "pick", **target}
                      for i, target in enumerate(targets)]
            steps += [{"id": f"verify{i}", "op": "diff", "from_ref": "pick",
                       "expect_equal": True, **target} for i, target in enumerate(targets)]
            assert execute(steps)["committed"] == ["send0", "send1"]
        grade(True)
        (folder / "out/unplanned.txt").write_bytes(b"extra")
        grade(False)


def check_build_paths(exe):
    """Look for this machine's roots without echoing private paths on failure."""
    roots = {"checkout": ROOT, "home": Path.home()}
    for key in ("CARGO_HOME", "RUSTUP_HOME", "CARGO_TARGET_DIR", "CARGO_BUILD_BUILD_DIR",
                "TEMP", "TMP", "TMPDIR"):
        if os.environ.get(key):
            roots[key] = Path(os.environ[key])
    binary = exe.read_bytes().lower()
    for label, path in roots.items():
        # Ignore filesystem roots and very short shared directories like /tmp.
        for name in {path.absolute(), path.resolve()}:
            if name.parent == name or len(str(name)) < 6:
                continue
            for spelling in {str(name), name.as_posix()}:
                if any(spelling.encode(codec).lower() in binary for codec in ("utf8", "utf-16le")):
                    raise ValueError(f"Executable contains a local {label} path. Rebuild with --remap-path-prefix.")


def check(portable, temp, rebuilt=None, check_paths=False):
    check_docs(ROOT)
    unpack(portable, temp)
    app = temp / "SpanPaw"
    exe = app / ("spanpaw.exe" if os.name == "nt" else "spanpaw")
    if check_paths:
        check_build_paths(exe)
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
    for readme, recipes in zip(HOMES, RECIPES):
        text = (app / readme).read_text("utf8")
        assert cover in text and f"read {cover} --max-edge 480" in text
        assert f"bytes_written: {image['size_bytes']}" in (app / recipes).read_text("utf8")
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
    assert brief == (ROOT / "src/agent_help.txt").read_bytes()
    # The versioned snapshot below pins the exact count, length and digest.
    templates = [line for line in brief.splitlines() if line.startswith(b"spanpaw ")]
    assert len(set(templates)) == len(templates)
    assert any(line.startswith(b'spanpaw search examples --glob "*.log"') for line in templates)
    assert b"spanpaw read examples/settings.json --path /targets/0/name" in templates
    assert b"spanpaw query examples/settings.json --array /targets --count" in templates
    assert b"spanpaw read examples/incident.zip --cells Requests!C22" in templates
    assert b"spanpaw pipeline examples/old.conf examples/new.conf --replace" in brief
    assert b"spanpaw pipeline --file examples/verified-export.json" in brief
    assert b"spanpaw pipeline --file examples/overlapping-counts.json" in brief
    assert all(item in brief for item in (b"--if-plan", b"--cursor", b"partial",
                                          b"--packed", b"--replace", b"--verify"))
    measured = json.loads((app / "examples/pipelines-v0.8.0-dev.1.json").read_bytes())
    assert measured["verified"] and measured["versions"]["encoding"] == "o200k_base"
    sizes = measured["help"]
    # Keep the historical timing run intact and verify the current kit's
    # help against the exact fingerprint for its package version.
    assert sizes["agent"]["bytes"] == 1759 and 300 <= sizes["agent"]["tokens"] <= 500
    package = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["package"]
    interface = f"examples/agent-interface-v{package['version']}.json"
    current = json.loads((app / interface).read_bytes())
    assert current["version"] == package["version"]
    agent = current["costs"]["agent"]
    assert current["templates"] == len(templates) and current["encoding"] == "o200k_base"
    assert agent["bytes"] == len(brief) and 300 <= agent["tokens"] <= 500
    assert agent["sha256"] == hashlib.sha256(brief).hexdigest()
    assert sizes["agent"]["tokens"] < sizes["full"]["tokens"]
    counts = cli("pipeline", "--file", "examples/overlapping-counts.json")
    assert not counts["committed"] and counts["completed"] == 3
    assert {k: v["count"] for k, v in counts["results"].items()} == {"failed": 6, "recent": 2, "web": 1}
    pipeline = cli("pipeline", "--file", "examples/verified-export.json")
    assert pipeline["state"] == "done" and pipeline["committed"] == ["export"]
    saved, checked = pipeline["results"]["export"], pipeline["results"]["verify"]
    assert checked["equal"] and checked["version"] == saved["version"] and saved["matches"] == 6
    traffic = (app / "examples/traffic.jsonl").read_bytes().splitlines(keepends=True)
    assert (app / "failed.jsonl").read_bytes() == b"".join(
        line for line in traffic if json.loads(line)["http"]["status"] >= 500)
    pair = cli("pipeline", "--file", "examples/verified-csv.json")
    assert pair["state"] == "done" and pair["committed"] == ["report", "rows"]
    assert pair["results"]["check_report"]["equal"] and pair["results"]["check_rows"]["equal"]
    jobs = (app / "examples/jobs.csv").read_bytes()
    assert (app / "failed-jobs.csv").read_bytes() == jobs[:20] + jobs[46:426]
    assert (app / "failed-rows.csv").read_bytes() == jobs[46:426]
    wide = cli("pipeline", "--file", "examples/verified-utf16.json")
    source = (app / "examples/bench-v0.1.0.jsonl").read_bytes().decode("utf-16")
    runs = [r for r in source.splitlines(keepends=True) if json.loads(r).get("size_mib") == 2048]
    output = (app / "bench-2g.jsonl").read_bytes()
    assert len(runs) == 3 and output == "".join(runs).encode("utf-16le")
    assert wide["results"]["export"]["encoding"] == "utf-16le"
    assert wide["results"]["check"]["count"] == 3 and wide["results"]["proof"]["equal"]
    objects = cli("pipeline", "--file", "examples/verified-json.json")
    assert objects["committed"] == ["save", "extract"]
    assert objects["results"]["proof"]["equal"] and objects["results"]["total"]["count"] == 2
    assert objects["results"]["extract"]["bytes_written"] == 39
    settings = (app / "examples/settings.json").read_bytes()
    targets = (app / "targets.json").read_bytes()
    assert targets in settings and json.loads(targets) == json.loads(settings)["targets"]
    server = (app / "server.json").read_bytes()
    assert server in targets and json.loads(server)["name"] == "server"
    routes = cli("inspect", "examples/traffic.xlsx", "--capabilities", "--fields")
    assert routes["operations"]["pipeline"]["query"] == ["count", "sheet"]
    assert routes["fields"]["status"] == ["number"] and routes["sheets_not_scanned"] == 1
    cross = cli("pipeline", "--file", "examples/cross-format-counts.json")
    assert cross["completed"] == 4 and cross["committed"] == []
    assert set(cross["results"]) == {"log", "gzip", "book", "member"}
    assert all(r["count"] == 1 and r["exact"] and r["version"] for r in cross["results"].values())
    assert cross["results"]["member"]["member"] == "reports/traffic.xlsx"
    assert cross["results"]["book"]["sheet"] == "Requests"
    compact = cli("pipeline", "--file", "examples/overlapping-counts.json", "--compact")
    assert compact["results"]["web"]["source_ref"] == "failed"
    preview = cli("pipeline", "--file", "examples/preview-edits.json")
    assert preview["committed"] == [] and preview["results"]["update"]["change_count"] == 2
    assert preview["results"]["update"]["plan"] and preview["results"]["update"]["bytes_written"] == 0
    assert (app / "targets.json").read_bytes() == targets and not (app / "targets.before.json").exists()
    # The visible copy is for manual installation. The project-local copy
    # is discoverable even in an extracted folder with no Git metadata.
    skill = Path("skills/query-local-files")
    expected = {f.relative_to(ROOT / skill) for f in (ROOT / skill).rglob("*") if f.is_file()}
    for folder in (app / skill, app / ".agents" / skill):
        assert {f.relative_to(folder) for f in folder.rglob("*") if f.is_file()} == expected
        for leaf in expected:
            assert (folder / leaf).read_bytes() == (ROOT / skill / leaf).read_bytes(), leaf
    assert (app / "tools/check_codex.py").read_bytes() == (ROOT / "tools/check_codex.py").read_bytes()
    for name in [*HOMES, *EXTRA_DOCS, "AGENTS.md", "LICENSE", "SECURITY.md", "llms.txt", "showcase.html",
                 "tools/check_developer_workflows.py", "tools/compare_developer_workflows.py",
                 "examples/canary/review.json", "examples/canary/routes.ini", "examples/canary/deploy.json",
                 "examples/canary/workers.csv",
                 "tools/check_skill.py", "tools/check_entrypoints.py", "tools/check_reference.py", "tools/reference_notes.tsv",
                 interface, f"examples/agent-cost-v{package['version']}.json",
                 "examples/cross-format-counts.json", "examples/sheet-counts-v0.9.6.json",
                 "examples/prove-20.json", "tools/check_proof.py", "examples/check-citation.json",
                 "docs/recovery.md", "docs/recovery.zh-CN.md", "docs/roadmap.md", "tools/check_recovery.py",
                 "tools/compare_pipelines.py", "tools/compare_scaling.py", "tools/compare_sheet_counts.py", "tools/check_contract.py", "docs/pipeline.md", "docs/pipeline.zh-CN.md",
                 "examples/verified-export.json", "examples/verified-utf16.json", "examples/verified-csv.json",
                 "examples/pipelines-v0.8.0-dev.1.json", "examples/crlf-windows.json", "docs/benchmarks.md",
                 "tools/compare_json_pages.py", "tools/compare_file_groups.py",
                 "examples/verified-json.json", "examples/preview-edits.json",
                 "examples/json-pages-v0.8.0-dev.1.json", "examples/file-groups-v0.8.0-dev.1.json",
                 "examples/edits-v0.8.0-dev.1.json", "examples/overlap-v0.8.0-dev.1.json",
                 "examples/scaling-v0.8.0-dev.1.json", "examples/previews-v0.8.0-dev.1.json",
                 "examples/routes-v0.8.0-dev.1.json",
                 "tools/compare_overlap.py", "tools/compare_routes.py", "tools/agent_trials.py", "docs/agent-trials.md",
                 "docs/guide.md", "docs/guide.zh-CN.md", "docs/agent-use.md",
                 "tools/check_agent_cost.py", "tools/check_agent_workflows.py", "tools/check_workflow.py",
                 "tools/check_large_io.py", "tools/check_reflink.py", "tools/compare_large_io.py",
                 "tools/check_log_window.py", "tools/check_record_io.py", "tools/compare_tasks.py", "tools/compare_edits.py",
                 "tools/baselines.py", "tools/workloads.py", "tools/compare.py", "tools/benchmark.py",
                 "tools/check_interop.py", "tools/check_mcp2.py",
                 "examples/cli-search-v0.7.1.jsonl", "examples/large-io-v0.7.1.jsonl",
                 "tools/check_full_read.py", "tools/check_crlf.py", "tools/compare_documents.py", "tools/MeasureNative.cs",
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
    for name in (*HOMES, *EXTRA_DOCS):
        text = (app / name).read_text("utf8")
        for asset in re.findall(r'(?:src|srcset)="([^"]+)"', text):
            if asset.startswith(("https://", "http://")):
                continue
            bundled = ((app / name).parent / asset).resolve()
            relative = bundled.relative_to(app.resolve())
            assert bundled.read_bytes() == (ROOT / relative).read_bytes(), asset
    # Catch a missing local Python import even when optional baseline tools are absent.
    for script in ("baselines", "workloads", "benchmark", "compare_pipelines", "compare_scaling",
                   "compare_json_pages", "compare_file_groups", "compare_overlap", "compare_routes", "compare_edits",
                   "compare_large_io", "compare_sheet_counts"):
        subprocess.run([sys.executable, "-B", f"tools/{script}.py", "--help"],
                       cwd=app, stdout=subprocess.DEVNULL, check=True, timeout=15)
    # The documented checks also need to run entirely from the extracted kit.
    check_trial_pack(app, exe, temp)
    check_proof(app, exe, temp)
    # Leave the timing-sensitive hard interruptions to the dedicated fault suite.
    recovery = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_recovery.py", exe, "--temp-dir", temp, "--workers", "4", "--smoke"],
        cwd=app, timeout=100))
    assert recovery["citation"]["bytes"] == 53 and recovery["citation"]["replayed_without_source"]
    result, = recovery["cases"]
    assert result["same"]["first"] == result["different"]["first"] == 1
    assert result["direct"]["copies"] == result["staged"]["copies"] == 1
    contract = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_contract.py", exe, "--temp-dir", temp], cwd=app, timeout=120))
    assert contract["sources"] == 9 and contract["counts"] == 54 and len(contract["routes"]) == 5
    assert contract["cli_and_mcp"] and contract["verified_edit_backup_and_export"]
    assert contract["reopened_headerless_and_backup"] and contract["implicit_sheet_budget"]
    subprocess.run([sys.executable, "-B", "tools/check_large_io.py", exe, "--temp-dir", temp],
                   cwd=app, check=True, timeout=120)
    subprocess.run([sys.executable, "-B", "tools/render_evidence.py", "--check"],
                   cwd=app, check=True, timeout=15)
    reference = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_reference.py", exe, "--temp-dir", temp],
        cwd=app, timeout=120))
    assert reference["language_pairs"] == 2 and reference["updated"] == 0
    start = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_entrypoints.py", exe, "--temp-dir", temp],
        cwd=app, timeout=120))
    assert start["verified"]["guard"]["guard"] == "VERSION_CONFLICT"
    assert start["verified"]["first_calls"] == 7
    skill_report = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_skill.py", exe, "--skill", app / ".agents" / skill,
         "--temp-dir", temp], cwd=app, timeout=120))
    assert skill_report["restored"] and skill_report["cells"] == [503, 200]
    assert skill_report["reconnected"] and "io_status" in skill_report["tools"]
    developer = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_developer_workflows.py", exe,
         "--temp-dir", temp], cwd=app, timeout=120))
    assert developer["bulk"] == {"files": 16, "committed": 15, "verified": 16, "replayed": True}
    approval = developer["group_approval"]
    assert approval["reuse"]["bytes"][1] < approval["resend"]["bytes"][1]
    assert developer["locate"]["verified"] == 2
    assert developer["selected"] == {"selected": 2, "verified": 2, "untouched": 2,
                                     "selection_guard": "PLAN_CONFLICT", "replayed": True}
    assert developer["selection_recovery"] == {
        "pages": [50, 14], "cli_mcp_equal": True, "rejected_pages": 2, "stale_commit": False,
        "recovered": 64, "verified": 8, "stable_lines": 9, "concurrent_edit_kept": True,
    }
    assert developer["scoped"]["changed"] == 2
    assert developer["canary"]["replayed"] and developer["canary"]["verified"] == 3
    multi = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_multiformat.py", exe], cwd=app, timeout=90))
    assert multi["verified"]["positions"] == {"paragraph": [14], "page": [1, 2], "slide": [2, 3],
                                               "row": [22, 23, 24, 25], "line": [21, 22, 23, 24]}
    assert multi["verified"]["failure"]["value"]["request"] == 20
    assert multi["preview"]["dimensions"] == [480, 160]
    full_report = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_full_read.py", exe], cwd=app, timeout=90))
    assert full_report["files"] == 6 and full_report["cli_mcp_pairs"] >= 6
    if os.name == "nt":  # Only Windows kits ship demo.cmd.
        crlf = json.loads(subprocess.check_output(
            [sys.executable, "-B", "tools/check_crlf.py", exe, "--temp-dir", temp], cwd=app, timeout=45))
        assert crlf["spanpaw"]["exact"] and crlf["original"]["crlf"] == crlf["line"]
        recorded = json.loads((app / "examples/crlf-windows.json").read_bytes())
        assert crlf["original"] == recorded["original"]
    edit = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/check_edits.py", exe, "--temp-dir", temp],
        cwd=app, timeout=90))
    assert edit == {
        "source_bytes": 1048658, "removed_bytes": 4, "inserted_bytes": 2, "row": 2,
        "reviewed_pairs": True,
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
    smoke = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/compare_pipelines.py", exe, "--rows", "64", "--bulk-mib", "1",
         "--rounds", "1", "--warm", "0", "--temp-dir", temp], cwd=app, timeout=60))
    assert smoke["verified"] and len(smoke["cases"]) == 6
    assert all(c["context"]["mcp_pipeline"]["calls"] == 1 for c in smoke["cases"])
    for case in smoke["cases"]:
        assert case["milliseconds"].keys() == case["through_read_ms"].keys()
        for name, measured in case["milliseconds"].items():
            delivered = case["through_read_ms"][name]
            assert len(measured["samples"]) == len(delivered["samples"]) == smoke["rounds"]
            assert all(a <= b for a, b in zip(measured["samples"], delivered["samples"]))
    routes = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/compare_routes.py", exe,
         "--rounds", "1", "--warm", "0", "--temp-dir", temp], cwd=app, timeout=90))
    assert routes["sha256"] == smoke["sha256"] and routes["verified"]
    assert [r["matches"] for r in routes["cases"]] == [2, 960, 7680, 7680, 960, 2]
    for i, route in enumerate(routes["cases"]):
        assert route["enabled_first"] == (i < 3)
        assert all(len(series["samples"]) == 1 for series in route["ms"].values())
        calls = {k: context["calls"] for k, context in route["context"].items()}
        expected = {"separate": route["files"], "enabled": route["files"], "plan": 1}
        if route["files"] > 1:
            expected.update(batch=1, enabled_batch=1)
        assert calls == expected
    scaling = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/compare_scaling.py", exe, "--counts", "--rows", "257", "--json-rows", "128",
         "--rounds", "1", "--warm", "0", "--temp-dir", temp], cwd=app, timeout=60))
    assert scaling["sha256"] == smoke["sha256"]
    assert scaling["verified"]
    assert [c["job"] for c in scaling["cases"]] == [
        "csv_group", "jsonl_group", "json_group", "dense_lines", "sparse_lines",
        "log_terms", "nested_counts", "json_edit_1", "json_edit_64"
    ]
    for case in scaling["cases"]:
        if "count_steps" in case:
            assert case["count_steps"] == case["groups"]
            assert set(case["milliseconds"]) >= {"counts_cli", "counts_mcp", "direct_counts_mcp"}
            if case["job"] in ("nested_counts", "log_terms"):
                assert case["count_steps"] == 4 and len(case["output_sha256"]) == len(case["source_sha256"]) == 64
                continue
        assert set(case["milliseconds"]) >= {"spanpaw_cli", "spanpaw_mcp", "python_warm"}
        assert len(case["output_sha256"]) == len(case["source_sha256"]) == 64
        if case["job"].startswith("json_edit"):
            assert case["source_sha256"] != case["output_sha256"]
            assert case["through_read_ms"].keys() == case["milliseconds"].keys()
            for name, measured in case["milliseconds"].items():
                assert case["through_read_ms"][name]["median"] >= measured["median"]
        elif case["job"].endswith("_lines"):
            assert "pipeline_mcp" in case["milliseconds"]
            assert case["matches"] == (1028 if case["job"] == "dense_lines" else 9)
        else:
            assert case["matches"] == 129 and case["groups"] == 8
    for script in ("compare_json_pages", "compare_file_groups", "compare_overlap"):
        flags = {"compare_overlap": ["--packed-lines"], "compare_file_groups": ["--pipeline"]}
        checked = json.loads(subprocess.check_output(
            [sys.executable, "-B", f"tools/{script}.py", exe, *flags.get(script, []), "--mib", "2",
             "--rounds", "1", "--warm", "0", "--temp-dir", temp], cwd=app, timeout=90))
        assert checked["sha256"] == smoke["sha256"]
        if script == "compare_overlap":
            assert checked["matching_lines"] == 512 and checked["view"] == "packed_lines"
            assert set(checked["groups"]) == {"spanpaw_serial", "spanpaw_parallel", "python_thread"}
        elif script == "compare_json_pages":
            assert [case["limit"] for case in checked["cases"]] == [1, 20, 256]
        else:
            assert len(checked["cases"]) == 2
            assert {"pipeline_cli", "pipeline_mcp"} <= checked["cases"][1]["groups"].keys()
    edits = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/compare_edits.py", exe, "--pipeline", "--transfers", "--mib", "1",
         "--runs", "1", "--temp-dir", temp], cwd=app, timeout=90))
    assert edits["sha256"] == smoke["sha256"] and "edit/sp_backup_plan" in edits["log"]["results"]
    assert {"last/sp_version", "reject/sp_version", "slice/sp_version"} <= edits["transfers"]["results"].keys()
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
    parser.add_argument("--check-build-paths", action="store_true",
                        help="Reject checkout, home, Cargo, target or temp paths from the local build host")
    options = parser.parse_args()
    if not __debug__:
        parser.error("Run with Python assertions enabled")
    with tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR"), prefix="spanpaw 验证 ") as folder:
        check(options.portable.resolve(strict=True), Path(folder).resolve(), options.rebuilt,
              check_paths=options.check_build_paths)
