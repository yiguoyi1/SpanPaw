"""Build a native portable ZIP and an MCPB from a tested SpanPaw executable.

Run from a Git checkout after cargo build --release --locked. No network access
or publication is performed. CI uses a clean checkout per target.
"""

import argparse
import hashlib
import io
import json
import platform
import re
import stat
import subprocess
import sys
import tomllib
import zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["package"]
VERSION = PACKAGE["version"]


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf8").strip()


def encoded(data):
    return (json.dumps(data, ensure_ascii=False, indent=2) + "\n").encode()


def notices():
    target = next(s.split(": ", 1)[1] for s in command("rustc", "-vV").splitlines()
                  if s.startswith("host: "))
    packages = json.loads(command("cargo", "metadata", "--locked", "--offline",
                                  "--format-version", "1", "--filter-platform", target))["packages"]
    index = [f"SpanPaw {VERSION} / {target}", "Third-party software notices", ""]
    texts = {}
    for p in sorted(packages, key=lambda v: (v["name"], v["version"])):
        if p["source"] is None:
            continue
        name = p["name"] + "-" + p["version"]
        index.append(f"{name} | {p['license']} | {p['repository'] or ''}")
        directory = Path(p["manifest_path"]).parent
        files = sorted(f for f in directory.iterdir() if f.is_file() and
                       f.name.lower().startswith(("license", "licence", "copying", "copyright", "notice", "unlicense")))
        if p.get("license_file"):
            named = directory / p["license_file"]
            if named not in files:
                files.append(named)
        # The pinned tiktoken-rs crate omits the workspace-level license.
        if name == "tiktoken-rs-0.12.1" and not files:
            files = [ROOT / "packaging/licenses/tiktoken-rs-0.12.1.txt"]
        if not files:
            raise ValueError(f"Review missing license for {name}")
        for path in files:
            content = path.read_text("utf-8-sig").strip()
            texts.setdefault(content, []).append(f"{name} / {path.name}")

    tokenizer = (ROOT / "packaging/licenses/tiktoken.txt").read_text("utf8").strip()
    texts.setdefault(tokenizer, []).append("tiktoken / https://github.com/openai/tiktoken")
    symbol = (ROOT / "packaging/licenses/adobe-symbol.txt").read_text("utf8").strip()
    texts.setdefault(symbol, []).append("Adobe Symbol / https://www.unicode.org/Public/MAPPINGS/VENDORS/ADOBE/symbol.txt")
    for content, sources in texts.items():
        index.extend(["", "-" * 78, *sources, "", content])
    files = {"notices/THIRD-PARTY.txt": ("\n".join(index) + "\n").encode()}
    rust = Path(command("rustc", "--print", "sysroot")) / "share/doc/rust"
    copyright_file = rust / "COPYRIGHT-library.html"
    if not copyright_file.is_file():
        copyright_file = rust / "COPYRIGHT.html"
    files["notices/rust/" + copyright_file.name] = copyright_file.read_bytes()
    for path in sorted((rust / "licenses").glob("*.txt")):
        files["notices/rust/licenses/" + path.name] = path.read_bytes()
    return files


def archive(path, files, executable):
    # Fixed metadata makes the same input files produce the same archive.
    with zipfile.ZipFile(path, "w") as bundle:
        for name, data in sorted(files.items()):
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.external_attr = (0o100755 if name == executable else 0o100644) << 16
            bundle.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    path.with_name(path.name + ".sha256").write_text(
        f"{digest}  {path.name}\n", "ascii", newline="\n")
    print(path.name, path.stat().st_size, "bytes", digest)
    return digest


def source_files():
    """Return committed file bytes, independent of checkout line endings and history."""
    subprocess.run(["git", "diff", "--quiet", "HEAD", "--"], cwd=ROOT, check=True)
    # A Git commit archive embeds its commit ID in the ZIP comment. Read only
    # the tree, then repackage with fixed timestamps and no Git metadata.
    tree = command("git", "rev-parse", "HEAD^{tree}")
    raw = subprocess.check_output(["git", "archive", "--format=zip", tree], cwd=ROOT)
    tracked = subprocess.check_output(["git", "ls-tree", "-rz", "--name-only", tree], cwd=ROOT)
    names = {p.decode("utf8") for p in tracked.split(b"\0") if p}
    files = {}
    with zipfile.ZipFile(io.BytesIO(raw)) as zf:
        for entry in zf.infolist():
            if entry.is_dir():
                continue
            name = entry.filename
            path = PurePosixPath(name)
            if (name not in names or name in files or path.is_absolute() or ".." in path.parts
                    or ".git" in path.parts or "\\" in name or ":" in name
                    or stat.S_ISLNK(entry.external_attr >> 16)):
                raise ValueError(f"Unexpected source entry {name}")
            files[name] = zf.read(entry)
    if (names != files.keys() or
            tomllib.loads(files["Cargo.toml"].decode())["package"]["version"] != VERSION):
        raise ValueError("Source tree mismatch")
    return {f"SpanPaw-v{VERSION}/{name}": body for name, body in files.items()}


def build(exe, output, source=False):
    if command(str(exe), "--version") != f"spanpaw {VERSION}":
        raise ValueError("Rebuild the executable for the current package version")
    output.mkdir(parents=True, exist_ok=True)
    if source:
        archive(output / f"SpanPaw-v{VERSION}-source.zip", source_files(), None)
    os_name = {"win32": "windows", "darwin": "macos", "linux": "linux"}[sys.platform]
    machine = platform.machine().lower()
    arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(machine, machine)
    target = f"{os_name}-{arch}"
    stem = f"SpanPaw-v{VERSION}-{target}"
    binary = "spanpaw.exe" if sys.platform == "win32" else "spanpaw"
    files = {"LICENSE": (ROOT / "LICENSE").read_bytes(), **notices()}
    cli = {binary: exe.read_bytes(), **files}
    paths = command("git", "ls-files", "-z", "--", "examples", "docs/assets").strip("\0").split("\0")
    # Keep the documented tasks reproducible after extraction, including offline.
    # Only include the named docs and scripts, never local build or test directories.
    for name in [*paths, "AGENTS.md", "README.md", "README.en.md", "SECURITY.md", "llms.txt", "showcase.html",
                 "skills/query-local-files/SKILL.md", "skills/query-local-files/agents/openai.yaml",
                 "skills/query-local-files/references/reading.md",
                 "skills/query-local-files/references/writing.md", "tools/check_skill.py",
                 "tools/check_entrypoints.py", "tools/check_reference.py", "tools/reference_notes.tsv",
                 "docs/guide.md", "docs/guide.zh-CN.md", "docs/agent-use.md", "docs/benchmarks.md",
                 "docs/recipes.md", "docs/recipes.zh-CN.md", "docs/results.md", "docs/results.zh-CN.md",
                 "docs/agent-history.md",
                 "docs/roadmap.md", "docs/recovery.md", "docs/recovery.zh-CN.md", "tools/check_recovery.py",
                 "docs/tool-comparison.md", "docs/tool-comparison.zh-CN.md",
                 "docs/pipeline.md", "docs/pipeline.zh-CN.md", "tools/compare_pipelines.py", "tools/compare_scaling.py",
                 "tools/compare_json_pages.py", "tools/compare_file_groups.py", "tools/compare_overlap.py",
                 "tools/compare_routes.py", "tools/compare_sheet_counts.py", "tools/check_contract.py",
                 "tools/check_developer_workflows.py", "tools/compare_developer_workflows.py",
                 "tools/check_proof.py", "tools/check_large_io.py", "tools/check_reflink.py", "tools/compare_large_io.py",
                 "tools/agent_trials.py", "docs/agent-trials.md",
                 "tools/check_multiformat.py", "tools/office_cases.py", "tools/check_vision.py",
                 "tools/render_evidence.py", "tools/readme_charts.py", "tools/check_handoff.py",
                 "tools/check_examples.py", "tools/check_edits.py", "tools/check_document_edits.py",
                 "tools/check_codex.py", "tools/check_agent_cost.py", "tools/check_agent_workflows.py", "tools/check_workflow.py",
                 "tools/check_log_window.py", "tools/check_record_io.py", "tools/compare_tasks.py", "tools/compare_edits.py",
                 "tools/check_full_read.py", "tools/check_crlf.py", "tools/compare_documents.py", "tools/MeasureNative.cs",
                 "tools/compare_previews.py", "tools/PreviewNative.cs",
                 "tools/baselines.py", "tools/compare.py", "tools/workloads.py",
                 "tools/check_interop.py", "tools/check_mcp2.py", "tools/benchmark.py"]:
        path = ROOT / name
        if not path.is_file() or path.is_symlink():
            raise ValueError(f"Invalid package input {name}")
        cli[name] = path.read_bytes()
        if name.startswith("skills/query-local-files/"):
            # Codex discovers repo skills under .agents/skills. The ordinary
            # folder remains usable by clients that import skills manually.
            cli[".agents/" + name] = cli[name]
    if os_name == "windows":
        cli["demo.cmd"] = (ROOT / "demo.cmd").read_text("ascii").replace("\n", "\r\n").encode("ascii")
    archive(output / (stem + ".zip"), {"SpanPaw/" + k: v for k, v in cli.items()}, "SpanPaw/" + binary)

    manifest = json.loads((ROOT / "packaging/manifest.json").read_bytes())
    entry = "server/" + binary
    manifest["version"] = VERSION
    manifest["compatibility"] = {"platforms": [sys.platform]}
    manifest["server"]["entry_point"] = entry
    manifest["server"]["mcp_config"]["command"] = "${__dirname}/" + entry
    bundle = output / (stem + ".mcpb")
    digest = archive(bundle, {"manifest.json": encoded(manifest), entry: cli[binary], **files}, entry)
    # Generate a candidate descriptor only for the designated distribution.
    # Rebuilding any bundle changes its hash. Publish only after checking the URL.
    if target == "windows-x86_64" and not re.fullmatch(r"\d+\.\d+\.\d+-dev\.\d+", VERSION):
        meta = json.loads((ROOT / "packaging/registry.json").read_bytes())
        meta["version"] = VERSION
        meta["packages"] = [{
            "registryType": "mcpb", "fileSha256": digest, "transport": {"type": "stdio"},
            "identifier": f"{PACKAGE['repository']}/releases/download/v{VERSION}/{bundle.name}",
        }]
        (output / "server.json").write_bytes(encoded(meta))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--source", action="store_true",
                        help="Include a separate history-free source ZIP from a clean commit")
    options = parser.parse_args()
    build(options.executable.resolve(strict=True), options.output.resolve(), options.source)
