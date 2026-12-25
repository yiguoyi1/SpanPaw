"""Check literal search and reviewed edits against ripgrep and Python 3.11+.

Requires the Rust source checkout for the search input. All measured operations
run on disposable copies. No model or service is used. A round includes both
requests for edits plus any initial search. User review, fixture reset and final judging are excluded.
"""
from __future__ import annotations

import argparse
import hashlib
import inspect
import json
import os
import platform
import random
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from check_developer_workflows import group_approval
from compare_pipelines import Server, encode, summary


def python_edit(spec, plan):
    """Standalone reference for these specific tasks, on disposable copies."""
    import hashlib
    import os
    import tempfile

    proof = hashlib.sha256()
    changes = []
    marker = spec.get("selector")
    files = (sorted("out/" + n for n in os.listdir("out") if n.endswith(".ini"))
             if marker else spec["files"])
    for name in files:
        with open(name, "rb") as f:
            src = f.read()
        if marker:
            needle = marker.encode()
            old, new = (v.encode() for v in spec["replace"])
            lines = src.splitlines(keepends=True)
            n = 0
            for i, line in enumerate(lines):
                if needle in line:
                    if line.count(old) != 1:
                        raise ValueError("non-unique literal on a selected line")
                    lines[i] = line.replace(old, new)
                    n += 1
            if not n:
                continue
            dst = b"".join(lines)
        elif "edits" in spec:
            lines = src.splitlines(keepends=True)
            for edit in spec["edits"]:
                i = int(edit["lines"]) - 1
                old = edit["old"].encode()
                if lines[i].count(old) != 1:
                    raise ValueError("non-unique literal")
                lines[i] = lines[i].replace(old, edit["new"].encode())
            dst, n = b"".join(lines), len(spec["edits"])
        else:
            old, new = (v.encode() for v in spec["replace"])
            n = src.count(old)
            if not n:
                raise ValueError("missing literal")
            dst = src.replace(old, new)
        for part in (name.encode(), src, dst):
            proof.update(hashlib.sha256(part).digest())
        changes.append((name, src, dst, n))
    key = proof.hexdigest()
    if plan is not None:
        if key != plan:
            raise ValueError("changed since review")
        for name, src, dst, _ in changes:
            with open(name, "rb") as f:
                if f.read() != src:
                    raise ValueError("changed during approval")
            with tempfile.NamedTemporaryFile(dir=os.path.dirname(name), delete=False) as f:
                f.write(dst)
                f.flush()
                os.fsync(f.fileno())
            try:
                os.replace(f.name, name)
            finally:
                if os.path.exists(f.name):
                    os.unlink(f.name)
            with open(name, "rb") as f:
                if f.read() != dst:
                    raise ValueError("readback failed")
    return {"plan": key, "counts": [row[3] for row in changes], "verified": plan is not None}


def run(folder, argv, data=None):
    return subprocess.run(argv, input=data, stdout=subprocess.PIPE, cwd=folder,
                          check=True, timeout=90).stdout


def digest(files):
    d = hashlib.sha256()
    for name, content in sorted(files.items()):
        d.update(name.encode() + b"\0" + hashlib.sha256(content).digest())
    return d.hexdigest()


def timed(opts, variants, check, reset=lambda: None):
    rng = random.Random(107)
    samples = {name: [] for name in variants}
    sizes = {name: [] for name in variants}
    tokens = {name: [] for name in variants}
    for i in range(-opts.warm, opts.rounds):
        for name in rng.sample(list(variants), len(variants)):
            reset()
            start = time.perf_counter_ns()
            replies = variants[name]()
            end = time.perf_counter_ns()
            check(name, replies)
            if i < 0:
                continue
            samples[name].append((end - start) / 1e6)
            sizes[name].append(sum(map(len, replies)))
            if opts.enc:
                tokens[name].append(sum(len(opts.enc.encode_ordinary(r.decode("utf8"))) for r in replies))
    stats = {"milliseconds": {k: summary(v) for k, v in samples.items()},
             "reply_bytes": {k: sorted(v)[len(v) // 2] for k, v in sizes.items()}}
    if opts.enc:
        stats["reply_tokens"] = {k: sorted(v)[len(v) // 2] for k, v in tokens.items()}
    return stats


def search(opts, cwd, server, files, needle, count):
    hits = sorted((name, no, text) for name, raw in files.items()
                  for no, text in enumerate(raw.decode("utf8").splitlines(), 1) if needle in text)
    assert hits
    rg = [opts.rg, "--no-config", "-F", "-g", "*.rs", "--path-separator", "/"]
    sp = [opts.exe, "search", "src", "--glob", "*.rs", "--contains", needle, "--compact"]
    args = {"resource": "src", "glob": "*.rs", "contains": needle, "compact": True}
    if count:
        args["count"] = True

        def rg_sum():
            # A resident caller can sum the per-file counts before handing a
            # single integer to a model. Time that reduction as well.
            rows = run(cwd, [*rg, "-I", "-c", needle, "src"]).splitlines()
            return [encode(sum(map(int, rows)))]

        variants = {
            "rg_sum_in_process": rg_sum,
            "rg_counts": lambda: [run(cwd, [*rg, "-c", needle, "src"])],
            "spanpaw_count": lambda: [run(cwd, [*sp, "--count"])],
            "mcp_count": lambda: [encode(server.call("search", args)[1])],
        }
    else:
        args["packed"] = True
        variants = {
            "rg_lines": lambda: [run(cwd, [*rg, "-n", needle, "src"])],
            "rg_json": lambda: [run(cwd, [*rg, "--json", needle, "src"])],
            "spanpaw_hits": lambda: [run(cwd, sp)],
            "spanpaw_packed": lambda: [run(cwd, [*sp, "--packed"])],
            "mcp_packed": lambda: [encode(server.call("search", args)[1])],
        }

    def check(key, replies):
        raw, = replies
        if key == "rg_sum_in_process":
            assert int(raw) == len(hits)
            return
        if key == "rg_counts":
            rows = [s.rsplit(":", 1) for s in raw.decode().splitlines()]
            assert sum(int(n) for _, n in rows) == len(hits)
            assert {p: int(n) for p, n in rows} == {p: sum(h[0] == p for h in hits) for p, _, _ in hits}
            return
        if key == "rg_lines":
            rows = [line.split(":", 2) for line in raw.decode().splitlines()]
            got = [(p, int(n), s) for p, n, s in rows]
        elif key == "rg_json":
            events = (json.loads(line) for line in raw.splitlines())
            rows = [e["data"] for e in events if e["type"] == "match"]
            got = [(e["path"]["text"].replace("\\", "/"), e["line_number"],
                    e["lines"]["text"].rstrip("\r\n")) for e in rows]
        else:
            r = json.loads(raw)
            assert r["state"] == "done" and r["files"] == len(files) and r["version"]
            if count:
                assert r["exact"] and r["count"] == len(hits)
                return
            if "columns" in r:
                assert r["columns"] == ["path", "line", "value"]
                got = [tuple(row) for row in r["items"]]
            else:
                assert all(t["version"] for t in r["items"])
                got = [(t["at"]["path"], t["at"]["line"], t["value"]) for t in r["items"]]
            assert got == sorted(got)
        assert sorted(got) == hits, (key, got[:3], hits[:3])

    return {"job": "count_lines" if count else "locate_lines", "needle": needle, "hits": len(hits),
            "files": len(files), "source_bytes": sum(map(len, files.values())),
            "source_sha256": digest(files), **timed(opts, variants, check)}


def edit_inputs(group, large):
    before, after = {}, {}
    if group:
        counts = list(range(2, 10))
        for i, n in enumerate(counts):
            path = f"out/site-{i}.ini"
            eol = "\r\n" if i % 2 else "\n"
            head = ("\ufeff" if i % 3 == 0 else "") + "# 线路" + eol
            for dest, host in ((before, "old.local"), (after, "new.local")):
                data = head + "".join(f"[site{j}]{eol}host={host}{eol}" for j in range(n))
                dest[path] = data.encode()
        spec = {"files": list(before), "replace": ["old.local", "new.local"]}
    else:
        path = "out/listeners.ini"
        edits = []
        original = changed = "\ufeff# 节点\r\n"
        # Same logical task with 32 KiB of comments before each section.
        padding = ("# " + "x" * 124 + "\r\n") * (256 if large else 0)
        for i in range(64):
            original += padding
            changed += padding
            old, new = "port=8080", f"port={9000 + i}" if i % 2 else "port=8080"
            original += f"[site{i}]\r\n{old}\r\n"
            changed += f"[site{i}]\r\n{new}\r\n"
            if old != new:
                edits.append({"lines": str(i * 2 + 3 + (i + 1) * padding.count("\n")), "old": old, "new": new})
        before[path], after[path] = original.encode(), changed.encode()
        spec = {"files": [path], "edits": edits}
        counts = [len(edits)]
    return spec, before, after, counts


def selected_inputs():
    """Nine files have identical literals. Only the 64 canary lines in eight files move."""
    before, after = {}, {}
    for i in range(9):
        path = f"out/site-{i}.ini"
        start = b"\xef\xbb\xbf" if i % 3 == 0 else b""
        eol = b"\r\n" if i % 2 else b"\n"
        for dest, channel in ((before, b"blue"), (after, b"green")):
            rows = [b"# channels"]
            for j in range(8):
                rows.append(f"stable_{j}=blue".encode())
                if i < 8:
                    rows.append(f"canary_{j}=".encode() + channel)
            dest[path] = start + eol.join(rows) + (eol if i % 2 else b"")
    return {"selector": "canary_", "replace": ["blue", "green"]}, before, after, [8] * 8


def edits(opts, cwd, server, group, large=False, selected=False):
    spec, before, after, counts = selected_inputs() if selected else edit_inputs(group, large)
    paths = [k for k in before if before[k] != after[k]]
    # The same reference runs in a minimal fresh interpreter and in-process.
    script = (inspect.getsource(python_edit) + "\nimport json,sys\n"
              "print(json.dumps(python_edit(*json.load(sys.stdin)), separators=(',',':')))")
    python = [sys.executable, "-I", "-B", "-S", "-c", script]
    if group:
        op = "pipeline"
        if selected:
            argv = [opts.exe, op, "--from-search", "-", "--replace", *spec["replace"]]
        else:
            argv = [opts.exe, op, *paths, "--replace", *spec["replace"], "--all-matches", "--compact"]
        args = {"steps": [{"id": f"file{i}", "op": "edit", "resource": path,
                           "replace": [spec["replace"]], "all_matches": True}
                          for i, path in enumerate(paths, 1)], "compact": True}
        data = None
    else:
        op = "edit"
        argv = [opts.exe, op, paths[0], "--edits", "-", "--compact"]
        args = {"resource": paths[0], "edits": spec["edits"], "compact": True}
        data = encode(spec["edits"])

    def spanpaw_cli(summary=False):
        flags = ["--summary"] if summary else []
        body = data
        if selected:
            # The report is passed directly as bytes to each invocation.
            # Count only the preview and commit visible to a caller.
            body = run(cwd, [opts.exe, "search", "out", "-g", "*.ini", "-e", spec["selector"],
                             "--locations", "--limit", "128", "--max-bytes", "32768"])
        preview = run(cwd, [*argv, *flags, "--dry-run"], body)
        apply = [*argv, *flags, "--if-plan", json.loads(preview)["plan"]]
        if not group:
            apply.append("--verify")
        return [preview, run(cwd, apply, body)]

    def spanpaw_mcp(summary=False):
        arguments = {**args, "summary": True} if summary else args
        preview = server.call(op, {**arguments, "dry_run": True})[1]
        commit = {**arguments, "if_plan": preview["plan"]}
        if not group:
            commit["verify"] = True
        return [encode(preview), encode(server.call(op, commit)[1])]

    def fresh():
        preview = run(cwd, python, encode([spec, None]))
        return [preview, run(cwd, python, encode([spec, json.loads(preview)["plan"]]))]

    def warm():
        preview = python_edit(spec, None)
        return [encode(preview), encode(python_edit(spec, preview["plan"]))]

    def reset():
        for name, content in before.items():
            (cwd / name).write_bytes(content)

    def check(key, replies):
        p, c = map(json.loads, replies)
        if key.startswith("python"):
            assert p["counts"] == c["counts"] == counts and not p["verified"] and c["verified"]
        else:
            assert p["state"] == c["state"] == "done" and not p["committed"] and c["committed"]
            if group:
                ids = [s["id"] for s in args["steps"]]
                assert c["committed"] == ids
                assert [p["results"][k]["change_count"] for k in ids] == counts
                for k, path, n in zip(ids, paths, counts):
                    a, b = p["results"][k], c["results"][k]
                    assert b["verified"] and b["version"] and b["change_count"] == n
                    assert a["resource"] == b["resource"] == path
                    if key.endswith("summary"):
                        assert set(a) == {"change_count", "changed", "resource"}
                    else:
                        assert a["previous_version"] and a["spans"]
            else:
                assert p["change_count"] == counts[0] and c["verified"]
        actual = {f"out/{p.name}": p.read_bytes() for p in (cwd / "out").iterdir()}
        assert actual == after, (key, group, actual.keys() ^ after.keys(),
                                 [p for p in after if actual.get(p) != after[p]])

    if selected:
        name = "selected_lines"
        variants = {"spanpaw_cli_summary": lambda: spanpaw_cli(True),
                    "python_cli": fresh, "python_in_process": warm}
    else:
        variants = {"spanpaw_cli": spanpaw_cli, "python_cli": fresh,
                    "spanpaw_mcp": spanpaw_mcp, "python_in_process": warm}
        if group:
            variants["spanpaw_cli_summary"] = lambda: spanpaw_cli(True)
            variants["spanpaw_mcp_summary"] = lambda: spanpaw_mcp(True)
        name = "eight_files" if group else ("scoped_large" if large else "scoped_literals")
    return {"job": name, "files": len(paths), "candidates": len(before),
            "changes": sum(counts), "source_sha256": digest(before), "result_sha256": digest(after),
            "source_bytes": sum(map(len, before.values())), **timed(opts, variants, check, reset)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--rg", default="rg")
    parser.add_argument("--checkout", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--rounds", type=int, default=21)
    parser.add_argument("--warm", type=int, default=2)
    parser.add_argument("--tokens", action="store_true")
    parser.add_argument("--stress", action="store_true", help="Also check 512 sources, 32 scoped edits in 2 MiB and 64 selected lines")
    parser.add_argument("--temp-dir", type=Path)
    opts = parser.parse_args()
    opts.exe = opts.binary.resolve(strict=True)
    opts.rg = shutil.which(opts.rg)
    if not __debug__ or not opts.rg or opts.rounds < 1 or opts.warm < 0:
        parser.error("Enable assertions, provide ripgrep, positive rounds and nonnegative warmups.")
    opts.enc = None
    if opts.tokens:
        import tiktoken
        opts.enc = tiktoken.get_encoding("o200k_base")
    checkout = opts.checkout.resolve()
    tree = checkout / "src"
    files = {f.relative_to(checkout).as_posix(): f.read_bytes() for f in sorted(tree.rglob("*.rs"))
             if not f.is_symlink() and f.is_file() and f.resolve().is_relative_to(tree)}
    if not files:
        parser.error("Use --checkout to point to a SpanPaw source tree.")
    report = {"version": run(checkout, [opts.exe, "--version"]).decode().split()[1],
              "exe_sha256": hashlib.sha256(opts.exe.read_bytes()).hexdigest(),
              "platform": platform.system() + " " + platform.machine(),
              "python": platform.python_version(), "rg": run(checkout, [opts.rg, "--version"]).decode().splitlines()[0],
              "rounds": opts.rounds, "warmups": opts.warm, "tokenizer": opts.enc.name if opts.enc else None,
              "replies": "CLI stdout or compact structured MCP content. Both phases for edits.",
              "cases": []}
    original = Path.cwd()
    with tempfile.TemporaryDirectory(prefix="spanpaw-dev-", dir=opts.temp_dir) as tmp:
        cwd = Path(tmp).resolve()
        for name, data in files.items():
            (cwd / name).parent.mkdir(exist_ok=True, parents=True)
            (cwd / name).write_bytes(data)
        (cwd / "out").mkdir()
        try:
            os.chdir(cwd)
            with Server(opts.exe, cwd, tools="search,write") as server:
                for needle, count in [("validate_key(", False), ("Fault::arg", True)]:
                    report["cases"].append(search(opts, cwd, server, files, needle, count))
            if opts.stress:
                wide = cwd / "many"
                (wide / "out").mkdir(parents=True)
                # 16 subdirectories with one hit each, 512 files total.
                generated = {}
                for i in range(512):
                    name = f"src/mod_{i // 32:02}/unit_{i:03}.rs"
                    raw = (b"// " + b"a" * 124 + b"\n") * 128
                    if i % 32 == 31:
                        raw += b"fn marker() {}\n"
                    (wide / name).parent.mkdir(parents=True, exist_ok=True)
                    (wide / name).write_bytes(raw)
                    generated[name] = raw
                with Server(opts.exe, wide, tools="search,write") as server:
                    case = search(opts, wide, server, generated, "fn marker(", False)
                    case["job"] = "locate_512"
                    report["cases"].append(case)
                assert all((wide / name).read_bytes() == data for name, data in generated.items())
            for group, large in [(False, False), (True, False)] + ([(False, True)] if opts.stress else []):
                edit_dir = cwd / ("group" if group else "large" if large else "single")
                (edit_dir / "out").mkdir(parents=True)
                os.chdir(edit_dir)
                with Server(opts.exe, edit_dir, tools="edit,pipeline", allow_edit=True) as server:
                    report["cases"].append(edits(opts, edit_dir, server, group, large))
            if opts.stress:
                selected = cwd / "selected"
                (selected / "out").mkdir(parents=True)
                os.chdir(selected)
                report["cases"].append(edits(opts, selected, None, True, selected=True))
            # Separate, untimed check. Count both tools/call parameter objects.
            report["group_approval"] = group_approval(opts.exe, cwd / "approval", opts.enc)
            assert all((cwd / name).read_bytes() == data for name, data in files.items())
        finally:
            os.chdir(original)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
