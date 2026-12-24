"""Check whether advertising io_pipeline changes ordinary read-only MCP calls.

Use both server start orders. Compare one count, repeated independent counts,
a batch, a sequential plan and optional ripgrep. No model is involved.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import shutil
import subprocess
import tempfile
from time import perf_counter_ns

from compare_file_groups import Peer, count_table, fixtures, verify
from compare_pipelines import encode, summary


def server(exe, root, enabled):
    tools = "search,pipeline" if enabled else "search"
    return Peer([exe, "mcp", "--root", ".", "--structured-only", "--tools", tools], root)


def measure(opts, codec, root, expected, plain, enabled):
    names = list(expected)
    defs = {"contains": "ERROR", "count": True}
    single = [dict(resource=f, compact=True, **defs) for f in names]
    steps = [dict(op="search", id="s" + str(i), resource=f, **defs) for i, f in enumerate(names)]
    plan = {"steps": steps, "return": [s["id"] for s in steps]}
    group = dict(resource=names, compact=True, max_bytes=131072, **defs)
    cases = {
        "separate": lambda: [plain.call("search", q) for q in single],
        "enabled": lambda: [enabled.call("search", q) for q in single],
        "plan": lambda: [enabled.call("pipeline", plan)],
    }
    if len(names) > 1:
        cases["batch"] = lambda: [plain.call("search", group)]
        cases["enabled_batch"] = lambda: [enabled.call("search", group)]
    if opts.rg:
        command = [opts.rg, "--no-config", "--color", "never", "--no-heading", "--text",
                   "--include-zero", "--with-filename", "-F", "-c", "ERROR", *names]
        cases["rg"] = lambda: count_table(subprocess.check_output(command, cwd=root))
    rng = random.Random(3141 + len(names))
    samples = {method: [] for method in cases}
    # All rounds use the same paths and verified file versions within this group.
    # Tokenize one representative exchange outside timing.
    context = {}
    versions = None
    for turn in range(-opts.warm, opts.rounds):
        for k in rng.sample(list(cases), len(cases)):
            start = perf_counter_ns()
            messages = cases[k]()
            ms = (perf_counter_ns() - start) / 1e6
            if turn >= 0:
                samples[k].append(ms)
            if k == "rg":
                assert messages == expected
                continue
            if k == "plan":
                result = messages[0][1]
                assert result["state"] == "done" and result["completed"] == len(names)
                rows = [result["results"][s["id"]] for s in steps]
            elif k.endswith("batch"):
                result = messages[0][1]
                verify(result, "spanpaw", expected, False)
                rows = result["items"]
            else:
                rows = [r for q, r in messages]
                assert all(r["state"] == "done" for r in rows)
            assert all(r["exact"] for r in rows)
            assert [r["count"] for r in rows] == list(expected.values())
            current = [r["version"] for r in rows]
            if versions is None:
                versions = current
            assert versions == current
            if turn == 0:
                context[k] = {"calls": len(messages)}
                if codec:
                    context[k]["total_tokens"] = sum(
                        len(codec.encode_ordinary(encode(q).decode("utf8"))) +
                        len(codec.encode_ordinary(encode(r).decode("utf8") + "\n")) for q, r in messages)
    for k in ("enabled", "enabled_batch"):
        if k in context:
            assert context[k] == context[{"enabled": "separate", "enabled_batch": "batch"}[k]]
    return dict(files=len(names), source_bytes=sum((root/f).stat().st_size for f in names),
                matches=sum(expected.values()), ms={k: summary(a) for k, a in samples.items()}, context=context)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--temp-dir", default=os.environ.get("TEST_TMPDIR"), type=Path)
    parser.add_argument("--rounds", type=int, default=101)
    parser.add_argument("--warm", type=int, default=4)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--rg", help="Optional ripgrep executable")
    parser.add_argument("--tokens", action="store_true", help="Count exchanges with tiktoken")
    opts = parser.parse_args()
    if not __debug__ or opts.rounds < 1 or opts.warm < 0:
        parser.error("Use assertions, positive rounds and nonnegative warmups")
    opts.exe = opts.exe.resolve(strict=True)
    versions = {"platform": platform.system() + "-" + platform.machine(),
                "python": platform.python_version()}
    if opts.rg:
        opts.rg = Path(shutil.which(opts.rg) or opts.rg).resolve(strict=True)
    for name in ("exe", "rg"):
        tool = getattr(opts, name)
        if tool:
            versions[name] = subprocess.check_output([tool, "--version"]).decode().splitlines()[0]
    codec = None
    if opts.tokens:
        from importlib.metadata import version
        import tiktoken
        codec = tiktoken.get_encoding("o200k_base")
        versions["tiktoken"] = version("tiktoken")
    report = dict(sha256=hashlib.sha256(opts.exe.read_bytes()).hexdigest(), versions=versions,
                  warmups=opts.warm, rounds=opts.rounds, cases=[], tokenizer=codec.name if codec else None)
    with tempfile.TemporaryDirectory(dir=opts.temp_dir, prefix="spanpaw-dispatch-") as wd:
        root = Path(wd).resolve()
        generated = fixtures(root, False, 4)
        (root / "small.log").write_bytes((b"ERROR twice ERROR\r\n" * 2).ljust(1022, b"a") + b"\r\n")
        fixed = [{"small.log": 2}, dict(list(generated.items())[-1:]), generated]
        for first in (True, False):
            with server(opts.exe, root, first) as a, server(opts.exe, root, not first) as b:
                plain, enabled = (b, a) if first else (a, b)
                base = {t["name"]: t for t in plain.send("tools/list", {})["tools"]}
                extra = {t["name"]: t for t in enabled.send("tools/list", {})["tools"]}
                descriptor = encode(extra.pop("io_pipeline"))
                assert base == extra and set(base) == {"io_search"}
                report["pipeline_schema_bytes"] = len(descriptor)
                if codec:
                    report["pipeline_schema_tokens"] = len(codec.encode_ordinary(descriptor.decode("utf8")))
                for want in (fixed if first else reversed(fixed)):
                    case = measure(opts, codec, root, want, plain, enabled)
                    case["enabled_first"] = first
                    report["cases"].append(case)
    report["verified"] = True
    data = json.dumps(report, indent=2) + "\n"
    if opts.output:
        opts.output.write_bytes(data.encode("utf8"))
    else:
        print(data, end="")


if __name__ == "__main__":
    main()
