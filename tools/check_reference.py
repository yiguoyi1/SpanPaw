"""Generate and verify the command and option tables in both languages.

Run without flags to check an installed kit or a checkout. --update refreshes
only the marked regions in a checkout, with SpanPaw's own guarded editor.
Descriptions are in reference_notes.tsv. Availability comes from the binary.
"""
from __future__ import annotations

import argparse
from collections import defaultdict
import difflib
import json
from pathlib import Path
import re
import tempfile

from check_examples import META, ROOT, command
from check_workflow import check


def notes():
    """The three columns are name, Chinese and English."""
    commands, fields, group = {}, {}, None
    for line in (Path(__file__).with_name("reference_notes.tsv")).read_text("utf8").splitlines():
        if not line or line.startswith("#"):
            continue
        key, zh, en = line.split("\t")
        if key == "@":
            group = zh, en
            continue
        table = commands if group is None else fields
        check(key not in table and zh and en, f"Duplicate or incomplete reference entry for {key}")
        table[key] = (group, zh, en)
    return commands, fields


def same_keys(actual, documented, section):
    new = sorted(set(actual) - set(documented))
    stale = sorted(set(documented) - set(actual))
    check(not (new or stale), f"{section}: missing documentation {new}, obsolete {stale}")


def flags(text):
    return set(re.findall(r"^ +(?:-[a-zA-Z], )?--([a-z0-9-]+)(?=\s|$)", text, re.M))


def tools(exe, folder, *options, root="."):
    params = {"jsonrpc": "2.0", "method": "tools/list", "params": {"_meta": META}, "id": 1}
    raw = command(exe, folder, "mcp", "--root", root, *options,
                  stdin=(json.dumps(params) + "\n").encode())
    entries = json.loads(raw)["result"]["tools"]
    return {t["name"].removeprefix("io_"): t["inputSchema"]["properties"] for t in entries}


def inventory(exe, folder):
    commands, fields = notes()
    top = command(exe, folder, "--help").decode()
    panel = top.split("Commands:\n", 1)[1].split("\n\n", 1)[0]
    available = re.findall(r"^  ([a-z0-9-]+) +", panel, re.M)
    same_keys(available, commands, "CLI commands")
    cli = {name: flags(command(exe, folder, name, "--help").decode())
           for name in available if name != "help"}
    check("help --agent" in top and command(exe, folder, "help", "--agent"), "Missing agent help")
    cli["help"] = {"agent"}
    cli["*"] = flags(top)
    same_keys(set.union(*cli.values()), fields, "CLI options")

    basic = {"inspect", "read", "search", "query", "diff"}
    create = basic | {"write"}
    writable = create | {"edit"}
    full = writable | {"pipeline"}
    (folder / "out").mkdir()
    grant = ("--write-root", "out")
    same_keys(tools(exe, folder), basic, "Read-only MCP")
    new_files = tools(exe, folder, *grant)
    same_keys(new_files, create, "Create-only MCP")
    check(new_files["write"]["mode"]["enum"] == ["create"], "Unexpected create-only modes")
    same_keys(tools(exe, folder, *grant, "--allow-edit"), writable, "Editable MCP")
    mcp = tools(exe, folder, *grant, "--allow-edit", "--tools", ",".join(sorted(full)))
    same_keys(mcp, full, "Opt-in MCP tools")
    for name in ("write", "edit", "pipeline"):
        check("idempotency_key" not in mcp[name], f"Unconfigured receipt argument on {name}")
    (folder / "data" / "out").mkdir(parents=True)
    (folder / "receipts").mkdir()
    full.add("status")
    mcp = tools(exe, folder, *grant, "--allow-edit", "--tools", ",".join(sorted(full)),
                "--receipt-dir", "receipts", root="data")
    same_keys(mcp, full, "MCP with a private receipt store")
    # Check per-command correspondence, including the few intentional differences.
    for name, schema in mcp.items():
        keys = {key.replace("-", "_") for key in cli[name]
                if key not in {"help", "root", "save-next", "receipt", "file", "stdin", "from-search", "receipt-dir"}}
        if name == "status":
            keys.add("idempotency_key")
        elif name == "pipeline":
            # Path-list and search CLI flags expand into ordinary edit steps on the wire.
            shorthand = {"lines", "replace", "all_matches", "show_changes"}
            step_keys = set(schema["steps"]["items"]["properties"])
            check(shorthand <= keys & step_keys, "Missing group edit shortcut or step argument")
            keys.difference_update(shorthand)
            keys.update({"steps", "return", "reuse"})
        else:
            keys.add("resource")
            if name in {"read", "search", "query", "diff"}:
                keys.add("range")
            if name == "diff":
                keys.add("other")
            if name == "edit":
                keys.add("reuse")  # MCP-only, per-session previews.
        same_keys(schema, keys, f"io_{name} arguments")
    return commands, fields, cli, mcp


def check_home_options(fields):
    """Every option needs a use or explanation before the performance reports."""
    for name, heading in (("README.md", "## 实测对照"), ("README.en.md", "## Benchmarks")):
        intro, marker, _ = (ROOT / name).read_text("utf8").partition("\n" + heading + "\n")
        check(marker, f"{name}: missing benchmark boundary")
        code = re.findall(r"^\x60{3}[\w-]*\n(.*?)\n\x60{3}$|\x60([^\x60\n]+)\x60", intro, re.M | re.S)
        seen = {flag for block, inline in code
                for flag in re.findall(r"(?<![\w-])--([a-z][a-z0-9-]*)\b", block or inline)}
        missing = sorted(set(fields) - seen)
        check(not missing, f"{name}: missing option examples or usage notes {missing}")


def check_snippets(cli, mcp):
    """Check literal calls in documentation without interpreting shell input."""
    common = ("README.md", "README.en.md", "docs/guide.zh-CN.md", "docs/guide.md",
              "docs/pipeline.zh-CN.md", "docs/pipeline.md", "docs/agent-use.md", "llms.txt",
              "docs/recipes.zh-CN.md", "docs/recipes.md", "docs/results.zh-CN.md", "docs/results.md",
              "docs/agent-history.md", "skills/query-local-files/SKILL.md", "AGENTS.md",
              "docs/recovery.zh-CN.md", "docs/recovery.md",
              "skills/query-local-files/references/reading.md",
              "skills/query-local-files/references/writing.md")
    # Skip variables and splatted argument arrays. The workflow tests exercise those cases.
    direct = re.compile(r"(?:^|[=|])\s*(?:\.\\spanpaw\.exe|(?:\./)?spanpaw|& \$(?:sp|exe)) +"
                        r"(?:--root +\S+ +)?([a-z][a-z0-9-]*)\b(.*)")
    counts = {"cli_examples": 0, "mcp_examples": 0}
    for path in common:
        text = (ROOT / path).read_text("utf8")
        for lang, block in re.findall(r"^\x60{3}([\w-]*)\n(.*?)\n\x60{3}$", text, re.M | re.S):
            if lang == "json":
                obj = json.loads(block)
                if not isinstance(obj, dict) or "arguments" not in obj:
                    continue
                tool = obj["name"]
                op = tool.removeprefix("io_")
                check(tool.startswith("io_") and op in mcp, f"{path}: unknown tool {tool}")
                unknown = set(obj["arguments"]) - set(mcp[op])
                check(not unknown, f"{path}: unknown {tool} fields {sorted(unknown)}")
                counts["mcp_examples"] += 1
            elif lang in {"sh", "powershell", "console"}:
                for line in re.sub(r"[\x60\\]\n\s*", " ", block).splitlines():
                    match = direct.search(line)
                    if not match:
                        continue
                    name, rest = match.groups()
                    check(name in cli, f"{path}: unknown command {name}")
                    used = set(re.findall(r"(?<!\S)--([a-z][a-z0-9-]*)", rest.split("|")[0]))
                    unknown = used - cli[name]
                    check(not unknown, f"{path}: invalid {name} options {sorted(unknown)}")
                    counts["cli_examples"] += 1
    return counts


def sections(data, en):
    commands, fields, cli, mcp = data

    def pick(zh, english):
        return english if en else zh

    table = [pick("| 要做的事 | CLI | MCP |", "| Task | CLI | MCP |"), "| --- | --- | --- |"]
    for name, (_, zh, english) in commands.items():
        counterpart = f"`io_{name}`" if name in mcp else "—"
        table.append(f"| {pick(zh, english)} | `{name}` | {counterpart} |")
    command_table = "\n".join(table)

    usage = defaultdict(list)
    for name in commands:
        for flag in cli[name]:
            usage[flag].append(name)
    options = []
    current = None
    for flag, (group, zh, english) in fields.items():
        if group != current:
            current = group
            options += ["", "### " + pick(*group), "",
                        pick("| CLI 参数 | 适用命令 | MCP 字段 | 用法 |",
                             "| CLI option | Commands | MCP field | Usage |"),
                        "| --- | --- | --- | --- |"]
        if flag in {"root", "help"}:
            scope = pick("全局", "Global")
        elif flag in cli["*"]:
            scope = "spanpaw"
        else:
            scope = ", ".join(usage[flag])
        key = flag.replace("-", "_")
        wire = f"`{key}`" if any(key in props for props in mcp.values()) else "—"
        options.append(f"| `--{flag}` | {scope} | {wire} | {pick(zh, english)} |")
        if flag == "if-plan" and "reuse" in mcp["edit"]:
            note = pick("仅 MCP。预览时明确启用，在同一进程内保留参数 5 分钟。获批后用相同路径、reuse 和 if_plan 提交一次",
                        "MCP only. Opt in on preview to keep arguments in memory for 5 minutes. After approval repeat the paths with reuse and if_plan once")
            options.append(f"| — | io_edit | `reuse` | {note} |")
            group = pick("仅 MCP 整组审批。两次都启用，批准时按原序逐步重发 id、op、resource 和原有的 backup，省略修改内容",
                         "MCP group review only. Opt in twice. On approval repeat each id, op, resource and any backup in order without the edit text")
            options.append(f"| — | io_pipeline | `reuse` | {group} |")
    return {"commands": command_table, "options": command_table + "\n\n" + "\n".join(options).strip()}


def replace_section(text, key, block):
    start = f"<!-- spanpaw:{key} -->"
    end = f"<!-- /spanpaw:{key} -->"
    check(text.count(start) == text.count(end) == 1 and text.index(start) < text.index(end),
          f"Missing or ambiguous markup for {key}")
    before, rest = text.split(start)
    _, after = rest.split(end)
    return before + start + "\n\n" + block + "\n\n" + end + after


def update_page(exe, path, old, new):
    """Preview and commit one known documentation file. No shell or user examples."""
    rel = path.relative_to(ROOT).as_posix()
    check(path.resolve() == path and not path.is_symlink(), f"Unexpected path: {rel}")
    status = json.loads(command(exe, ROOT, "inspect", rel))
    check(path.read_bytes() == old, f"Concurrent change in {rel}")
    body = json.dumps([{"bytes": f"0:{len(old)}", "text": new}], ensure_ascii=False).encode()
    args = ("edit", rel, "--edits", "-", "--expect-bytes", str(len(new.encode())))
    preview = json.loads(command(exe, ROOT, *args, "--dry-run",
                                 "--if-version=" + status["version"], stdin=body))
    check(not preview["committed"] and preview["change_count"] == 1, f"Preview failed for {rel}")
    receipt = json.loads(command(exe, ROOT, *args, "--if-plan=" + preview["plan"], "--verify", stdin=body))
    check(receipt["committed"] and receipt["verified"] and path.read_bytes() == new.encode(),
          f"Check {rel} before retrying")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--update", action="store_true", help="Rewrite only the generated tables in the checkout")
    args = parser.parse_args()
    exe = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="spanpaw-reference-", dir=args.temp_dir) as temp:
        data = inventory(exe, Path(temp))
    check_home_options(data[1])
    examples = check_snippets(data[2], data[3])
    changes = []
    for en, home, guide in [(False, "README.md", "docs/guide.zh-CN.md"),
                            (True, "README.en.md", "docs/guide.md")]:
        for key, block in sections(data, en).items():
            page = ROOT / (home if key == "commands" else guide)
            raw = page.read_bytes()
            original = raw.decode()
            expected = replace_section(original, key, block)
            if expected != original:
                changes.append((page, raw, expected))
    if changes and not args.update:
        for page, raw, expected in changes:
            delta = difflib.unified_diff(raw.decode().splitlines(), expected.splitlines(),
                                         fromfile=page.name, tofile="expected", lineterm="", n=1)
            print("\n".join(delta))
        raise SystemExit("Review reference_notes.tsv and run check_reference.py with --update")
    if changes:
        check((ROOT / "Cargo.toml").is_file(), "--update requires a source checkout")
        for page, raw, expected in changes:
            update_page(exe, page, raw, expected)
    commands, fields, cli, mcp = data
    print(json.dumps({"commands": len(commands), "flags": len(fields), "mcp_tools": len(mcp),
                      "language_pairs": 2, "updated": len(changes), **examples}))


if __name__ == "__main__":
    main()
