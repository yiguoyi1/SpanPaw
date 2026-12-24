"""Count actual tool payloads for numbered reads and approved edits.

Run in a checkout or portable kit with Python 3.10+ and tiktoken. Pass --rg
and --jq for ripgrep and jq. Only synthetic guides in a temporary directory are edited.
A run is a replay of fixed actions, with no model, network service or billing.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile

import tiktoken

from check_edits import structured_session
from check_examples import META, ROOT, command
from check_workflow import check


def compact(data):
    return json.dumps(data, ensure_ascii=False, separators=(",", ":"))


def tokens(text):
    return len(ENC.encode_ordinary(text))


def pages(exe, args, packed, cap):
    """Count the actual LF-terminated CLI reply and each following CLI input."""
    flags = ["--compact"] + (["--packed"] if packed else [])
    if cap:
        flags += ["--max-tokens", str(cap)]
    rows, seen, next_args = [], set(), []
    requests = responses = 0
    version = None
    while True:
        argv = [*args, *flags, *next_args]
        requests += tokens("spanpaw " + " ".join(argv))
        raw = command(exe, ROOT, *argv).decode("utf8")
        check(not cap or tokens(raw) <= cap, "Reply exceeded the requested token budget")
        responses += tokens(raw)
        v = json.loads(raw)
        check("fragment" not in v, "Use a larger cap for this fixture")
        check(v.get("version") and version in (None, v["version"]), "File changed during replay")
        version = v["version"]
        position = "row" if args[0] == "query" else "line"
        if packed and position == "line":
            check(v["first_line"] == len(rows) + 1, "Non-contiguous lines")
            rows.extend([n, text] for n, text in enumerate(v["items"], v["first_line"]))
        elif packed:
            check(v["columns"] == [position, "value"], "Unexpected layout")
            if "value_fields" in v:
                fields = v["value_fields"]
                check(fields == args[args.index("--select") + 1].split(","), "Unexpected projection order")
                rows.extend([i, dict(zip(fields, value, strict=True)) if isinstance(value, list) else value]
                            for i, value in v["items"])
            else:
                rows.extend(v["items"])
        else:
            rows.extend([x["at"][position], x["value"]] for x in v["items"])
        if v["state"] == "done":
            break
        check(v["state"] == "more" and v["next"] not in seen, "Incomplete or stalled read")
        seen.add(v["next"])
        next_args = ["--cursor", v["next"]]
    return rows, {"calls": 1 + len(seen), "input": requests, "output": responses,
                  "total": requests + responses}


def read_cases(exe, rg, jq):
    cases = {}
    # Include a portable file and, when run in a checkout, a Rust source.
    for path in ("tools/check_examples.py", "src/read.rs"):
        if not (ROOT / path).is_file():
            continue
        lines = (ROOT / path).read_text("utf8").splitlines()[:50]
        expected = [[i, s] for i, s in enumerate(lines, 1)]
        args = ["read", path, "--lines", "1-50"]
        case = {"args": args, "items": len(lines)}
        for cap in (None, 350):
            for packed in (False, True):
                actual, cost = pages(exe, args, packed, cap)
                check(actual == expected, "Source lines or positions changed")
                label = "packed" if packed else "objects"
                case[label + ("_350" if cap else "")] = cost
        check(case["packed"]["output"] < case["objects"]["output"], "Packing did not help")
        if rg:
            flags = ["-n", "-m", "50", "^", path]
            raw = command(rg, ROOT, *flags).decode("utf8")
            check(raw.splitlines() == [f"{n}:{s}" for n, s in expected], "Different rg lines")
            sent = tokens("rg -n -m 50 '^' " + path)
            case["rg"] = {"calls": 1, "input": sent, "output": tokens(raw), "total": sent + tokens(raw)}
        cases[path] = case
    path = "examples/traffic.jsonl"
    records = [json.loads(line) for line in (ROOT / path).read_bytes().splitlines()]
    expected = [[i, {"request": v["request"], "service": v["service"], "/http/status": v["http"]["status"]}]
                for i, v in enumerate(records, 1)]
    args = ["query", path, "--pointers", "--select", "request,/http/status,service"]
    case = {"args": args, "items": len(expected)}
    for packed in (False, True):
        actual, cost = pages(exe, args, packed, None)
        check(actual == expected, "Projected data changed")
        case["packed" if packed else "objects"] = cost
    if jq:
        expr = "[input_line_number,[.request,.http.status,.service]]"
        raw = command(jq, ROOT, "-c", expr, path).decode("utf8")
        check([json.loads(line) for line in raw.splitlines()] ==
              [[i, [d["request"], d["/http/status"], d["service"]]] for i, d in expected],
              "Different jq rows")
        sent = tokens(f"jq -c '{expr}' {path}")
        case["jq"] = {"calls": 1, "input": sent, "output": tokens(raw), "total": sent + tokens(raw)}
    cases[path] = case
    return cases


def mcp_case(exe):
    """Compare the same 24 records. Count actual JSON-RPC lines separately."""
    path = "examples/traffic.jsonl"
    records = [json.loads(line) for line in (ROOT / path).read_bytes().splitlines()]
    fields = ["request", "/http/status", "service"]
    expected = [[i, [v["request"], v["http"]["status"], v["service"]]] for i, v in enumerate(records, 1)]
    costs = {}
    for packed in (False, True):
        args = {"resource": path, "pointers": True, "select": fields, "compact": True}
        if packed:
            args["packed"] = True
        base = {"name": "io_query", "arguments": args}
        frame = compact({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"_meta": META, **base}})
        payload = None
        for one_copy in (False, True):
            flags = ["--structured-only"] if one_copy else []
            raw = command(exe, ROOT, "mcp", "--root", ".", "--tools", "query", *flags,
                          stdin=(frame + "\n").encode())
            response = json.loads(raw)["result"]
            data = response["structuredContent"]
            check(not response["isError"] and data["state"] == "done" and data.get("version"),
                  "Incomplete query")
            if one_copy:
                check(response["content"] == [] and data == payload, "Structured data changed")
            else:
                check(json.loads(response["content"][0]["text"]) == data, "Text and data differ")
                payload = data
            if packed:
                check(data["columns"] == ["row", "value"] and data["value_fields"] == fields, "Wrong field order")
                actual = data["items"]
            else:
                actual = [[r["at"]["row"], [r["value"][k] for k in fields]] for r in data["items"]]
            check(actual == expected, "MCP and input disagree")
            key = ("packed" if packed else "objects") + ("_structured" if one_copy else "")
            costs[key] = {"input": tokens(compact(base)), "structured": tokens(compact(data)),
                          "reply_bytes": len(raw), "reply_tokens": tokens(raw.decode("utf8"))}
    check(costs["packed_structured"]["reply_bytes"] < costs["objects"]["reply_bytes"], "Unexpected wire size")
    return costs


def guide(size):
    # Independent, pre-approved strings from this project's bilingual CLI
    # reference. A shared prefix or version bump would need only one literal.
    notes = (ROOT / "tools/reference_notes.tsv").read_text("utf8").splitlines()
    records = [line.split("\t") for line in notes if line and not line.startswith(("#", "@"))]
    pairs = [[english, chinese] for _, chinese, english in records[:size]]
    check(len(pairs) == size, "Insufficient reference entries")

    def render(index):
        return ("# 文档\r\n" + "".join(f"* {p[index]}\r\n" for p in pairs)).encode()

    before = render(0)
    check(all(before.count(old.encode()) == 1 for old, _ in pairs), "Expected distinct literals")
    return pairs, before, render(1)


def cost(first, reply, second, receipt):
    stats = {"preview_input": tokens(first), "preview_output": tokens(reply),
             "apply_input": tokens(second), "apply_output": tokens(receipt)}
    return {**stats, "total": sum(stats.values())}


def edit(exe, root, pairs, original, expected, method):
    """Two actual calls in a fresh session. Deliver the approval after checking the preview."""
    path = root / "guide.md"
    path.write_bytes(original)
    opts = ["--write-root", ".", "--allow-edit", "--tools", "edit"]
    changes = ({"edits": [{"old": old, "new": new} for old, new in pairs]}
               if method == "edits" else {"replace": pairs})
    reuse = method in {"reuse", "compact"}

    with structured_session(exe, root, *opts) as call:
        first = {"resource": path.name, **changes, "dry_run": True}
        if reuse:
            first["reuse"] = True
        if method == "compact":
            first["compact"] = True
        preview = call("io_edit", first)
        check(preview["change_count"] == len(pairs) and not preview["committed"] and preview["changed"]
              and preview["result_bytes"] == len(expected) and path.read_bytes() == original, "Bad preview")
        entries = preview["spans"] if method == "compact" else [
            [c["start"], c["end"], c["insert_bytes"]] for c in preview["changes"]]
        check(len(entries) == min(8, len(pairs)) and
              preview.get("changes_omitted", 0) == len(pairs) - len(entries), "Incomplete preview accounting")
        for (lo, hi, n), (old, new) in zip(entries, pairs):
            check(original[lo:hi] == old.encode() and n == len(new.encode()), "Wrong byte range")
        second = {"resource": path.name, "if_plan": preview["plan"], "verify": True}
        second.update({"reuse": True} if reuse else changes)
        receipt = call("io_edit", second)
        check(receipt["committed"] and receipt["verified"] and path.read_bytes() == expected, "Bad commit")
    return cost(compact({"name": "io_edit", "arguments": first}), compact(preview),
                compact({"name": "io_edit", "arguments": second}), compact(receipt))


# Two cells in a persistent Python process. The second cell reuses everything
# prepared by the first. Only fixed code and our own synthetic pairs are sent.
PREPARE = """from pathlib import Path
import os, tempfile
p = Path('guide.md')
before = p.read_bytes()
spans = []
for old, new in pairs:
    old = old.encode()
    i = before.find(old)
    assert i >= 0 and before.find(old, i+1) < 0
    spans.append((i, i+len(old), new.encode()))
spans.sort()
result = bytearray()
pos = 0
for i, j, new in spans:
    assert i >= pos
    result.extend(before[pos:i])
    result.extend(new)
    pos = j
result.extend(before[pos:])
print(len(spans), len(result), [(i,j,len(v)) for i,j,v in spans[:8]])"""

COMMIT = """with tempfile.NamedTemporaryFile(dir=p.parent, delete=False) as f:
    f.write(result)
    f.flush()
    os.fsync(f.fileno())
try:
    assert p.read_bytes() == before
    os.replace(f.name, p)
finally:
    Path(f.name).unlink(missing_ok=True)
assert p.read_bytes() == result
print('committed, verified')"""


def python_edit(root, pairs, original, expected):
    path = root / "guide.md"
    path.write_bytes(original)
    first = "pairs = " + compact(pairs) + "\n" + PREPARE
    # The handshake simulates a pause for review, outside the measured code.
    program = first + "\nassert input() == 'apply'\n" + COMMIT
    with subprocess.Popen([sys.executable, "-I", "-B", "-u", "-c", program], cwd=root,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
        try:
            preview = process.stdout.readline().decode()
            check(preview.startswith(f"{len(pairs)} {len(expected)} ") and path.read_bytes() == original,
                  "Bad Python preview")
            receipt = process.communicate(b"apply\n", timeout=10)[0].decode()
            check(process.returncode == 0 and receipt.strip() == "committed, verified"
                  and path.read_bytes() == expected, "Bad Python result")
        finally:
            if process.poll() is None:
                process.kill()
    return cost(first, preview, COMMIT, receipt)


def edit_cases(exe, root, rounds):
    cases = {}
    for n in (1, 8, 24, 64):
        pairs, original, expected = guide(n)
        case = {"count": n, "source_bytes": len(original), "python": python_edit(root, pairs, original, expected)}
        for method in ("edits", "pairs", "reuse", "compact"):
            results = [edit(exe, root, pairs, original, expected, method) for _ in range(rounds)]
            case[method] = {k: statistics.median(row[k] for row in results) for k in results[0]}
        if n >= 8:
            check(case["compact"]["total"] < case["reuse"]["total"] < case["edits"]["total"],
                  "Expected lower token use on a batch of edits")
        cases[str(n)] = case
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--rg", help="Optional path or name of ripgrep")
    parser.add_argument("--jq", help="Optional path or name of jq")
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    check(args.rounds >= 1 and args.rounds % 2, "Use a positive odd round count")
    os.environ.pop("RIPGREP_CONFIG_PATH", None)
    exe = args.binary.resolve(strict=True)
    global ENC
    ENC = tiktoken.get_encoding("o200k_base")
    summary = {
        "version": command(exe, ROOT, "--version").decode().strip().split()[1],
        "encoding": "o200k_base",
        "python": sys.version.split()[0],
        "rg": command(args.rg, ROOT, "--version").decode().splitlines()[0] if args.rg else None,
        "jq": command(args.jq, ROOT, "--version").decode().strip() if args.jq else None,
        "reads": read_cases(exe, args.rg, args.jq),
        "mcp_query": mcp_case(exe),
        "edit_rounds": args.rounds,
        "edit_calls": 2,
        "notes": [
            "Read inputs count CLI text including cursors. Outputs count complete stdout including LF.",
            "Edit inputs count name and arguments. Outputs count structuredContent once. Python counts two cells and stdout.",
            "Synthetic guide with the first N English entries from tools/reference_notes.tsv replaced with existing Chinese labels.",
            "Each edit metric is a median. Tokens vary with file versions and plan IDs. Totals are medians of sums.",
            "MCP query counts name and arguments, structuredContent alone and the complete reply line separately.",
            "Task totals exclude discovery, RPC framing, shell wrappers, reasoning and retries. No model fees or latency inferred.",
            "Python keeps state and checks bytes. It does not enforce SpanPaw path grants, file identity or reply budgets.",
        ],
    }
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-cost-") as tmp:
        summary["edits"] = edit_cases(exe, Path(tmp), args.rounds)
    print(json.dumps(summary, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
