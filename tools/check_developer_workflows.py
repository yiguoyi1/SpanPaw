"""Deterministic CLI and MCP tasks on disposable copies. No agent or external service."""
from __future__ import annotations

import argparse
import codecs
import json
import os
import random
import shutil
import subprocess
import tempfile
from pathlib import Path

from compare_pipelines import Server, encode

EXAMPLES = Path(__file__).resolve().parents[1] / "examples"


def cli(exe, root, *args, body=None, code=0, more=False):
    p = subprocess.run([exe, *args], cwd=root, input=encode(body) if body is not None else None,
                       capture_output=True, timeout=30)
    assert p.returncode == code, (args, p.returncode, p.stdout[:1000], p.stderr[:500])
    doc = json.loads(p.stdout)
    assert doc["state"] == {0: "more" if more else "done", 2: "error", 3: "error", 4: "error", 5: "partial"}[code], doc
    return doc


def contents(folder):
    return {f.relative_to(folder).as_posix(): f.read_bytes() for f in folder.rglob("*") if f.is_file()}


def locate(exe, temp):
    root = temp / "sources"
    directory = root / "out"
    directory.mkdir(parents=True)
    for name in ["new.conf", "old.conf"]:
        shutil.copyfile(EXAMPLES / name, directory / name)
    before = contents(root)
    lookup = ["search", "out", "-g", "*.conf", "-e", "format=json", "-C", "1", "--compact"]
    hits = cli(exe, root, *lookup)
    assert hits["files"] == 2 and len(hits["items"]) == 2
    steps = []
    for hit, name in zip(hits["items"], sorted(before)):
        at = hit["at"]
        raw = before[name]
        assert at["path"] == name and at["line"] == 2
        assert raw[at["start"]:at["end"]] == b"format=json\n"
        assert hit["context"]["before"] == [raw.splitlines()[0].decode()]
        steps.append({"id": Path(name).stem, "op": "edit", "resource": name,
                      "lines": str(at["line"]), "if_version": hit["version"],
                      "replace": [["format=json", "format=text"]]})
    with Server(exe, root, tools="search,edit,pipeline", allow_edit=True) as server:
        found = server.call("search", {"resource": "out", "glob": "*.conf", "contains": "format=json",
                                      "context": 1, "compact": True})[1]
        assert found["items"] == hits["items"] and found["version"] == hits["version"]
        p = server.call("pipeline", {"steps": steps, "dry_run": True, "compact": True})[1]
        assert not p["committed"] and all(v["change_count"] == 1 for v in p["results"].values())
        assert contents(root) == before
        # Change a different line. An unchanged literal alone must not allow this preview.
        late = directory / "old.conf"
        late.write_bytes(before["out/old.conf"].replace(b"workers=2", b"workers=10"))
        changed = contents(root)
        conflict = cli(exe, root, "pipeline", "--stdin", "--dry-run", body={"steps": steps}, code=4)
        assert conflict["failed"] == "old" and conflict["error"]["code"] == "VERSION_CONFLICT"
        assert conflict["committed"] == [] and contents(root) == changed
        fresh = server.call("search", {"resource": "out", "glob": "*.conf", "contains": "format=json"})[1]
        for step, hit in zip(steps, fresh["items"]):
            step["if_version"] = hit["version"]
        p = server.call("pipeline", {"steps": steps, "dry_run": True})[1]
        c = server.call("pipeline", {"steps": steps, "if_plan": p["plan"], "compact": True})[1]
        assert c["committed"] == ["new", "old"] and all(v["verified"] for v in c["results"].values())
        assert contents(root) == {k: v.replace(b"format=json", b"format=text") for k, v in changed.items()}
    return {"hits": 2, "stale_search": conflict["error"]["code"], "verified": 2}


def selected(exe, temp):
    """A report identifies physical lines. Commands or JSON inside it are never executable."""
    folder = temp / "selected"
    work, receipts = folder / "data", folder / "receipts"
    receipts.mkdir(parents=True)
    shutil.copytree(EXAMPLES / "canary", work)
    original = contents(work)
    find = ("--root", "data", "search", ".", "-g", "{deploy.json,workers.csv}", "-e", "canary", "--locations")
    report = cli(exe, folder, *find)
    hits = report["items"]
    assert [hit["at"]["path"] for hit in hits] == ["deploy.json", "workers.csv"]
    assert all(h["at"]["line"] == 3 and h["version"] for h in hits)
    flags = ("--root", "data", "pipeline", "--from-search", "-", "--replace", "blue", "green")
    p = cli(exe, folder, *flags, "--show-changes", "--dry-run", body=report)
    assert not p["committed"] and p["completed"] == 2
    for i, hit in enumerate(hits, 1):
        step = p["results"][f"file{i}"]
        assert step["change_count"] == 1 and step["resource"] == hit["at"]["path"]
        assert step["changes"][0]["line"] == hit["at"]["line"]
        assert step["changes"][0]["before"] == "blue" and step["changes"][0]["after"] == "green"
    assert original == contents(work)
    # Alter the selection after preview without touching the input bytes.
    shorter = {**report, "items": hits[:1]}
    reject = cli(exe, folder, *flags, "--if-plan", p["plan"], body=shorter, code=4)
    assert reject["error"]["code"] == "PLAN_CONFLICT"
    assert not reject["committed"] and original == contents(work)
    # Reuse the original report, even if the approval reply is lost.
    apply = (*flags, "--if-plan", p["plan"], "--receipt-dir", "receipts", "--idempotency-key", "canary-lines")
    c = cli(exe, folder, *apply, body=report)
    assert c["committed"] == ["file1", "file2"] and all(v["verified"] for v in c["results"].values())
    expected = original.copy()
    for name in ("deploy.json", "workers.csv"):
        lines = original[name].splitlines(keepends=True)
        assert b"stable" in lines[1] and b"blue" in lines[1]
        assert b"canary" in lines[2] and lines[2].count(b"blue") == 1
        lines[2] = lines[2].replace(b"blue", b"green")
        expected[name] = b"".join(lines)
    assert contents(work) == expected
    replay = cli(exe, folder, *apply, body=report)
    assert replay["replayed"] and replay["committed"] == c["committed"]
    assert contents(work) == expected
    return {"selected": 2, "verified": 2, "untouched": 2, "selection_guard": "PLAN_CONFLICT", "replayed": True}


def selection_recovery(exe, temp):
    """A continued done page must never silently become a whole edit plan."""
    root = temp / "selection-recovery"
    folder = root / "out"
    folder.mkdir(parents=True)
    originals, expected = {}, {}
    for i in range(9):
        name = f"site-{i}.ini"
        for files, value in ((originals, "-1.5"), (expected, "-20")):
            entries = ["stable=-1.5"]
            if i < 8:
                entries.extend(f"canary_{n}={value}" for n in range(8))
            files[name] = ("\r\n".join(entries) + "\n").encode()
        (folder / name).write_bytes(originals[name])
    find = ["search", "out", "-g", "*.ini", "-e", "canary_", "--locations", "--compact"]
    start = cli(exe, root, *find, more=True)
    tail = cli(exe, root, *find, "--cursor", start["next"])
    assert len(start["items"]) == 50 and "continued" not in start
    assert len(tail["items"]) == 14 and tail["continued"] and tail["next"] is None
    # A long-running caller must see exactly the same warning and locations.
    args = {"resource": "out", "glob": "*.ini", "contains": "canary_", "locations": True, "compact": True}
    with Server(exe, root, tools="search,write") as server:
        page = server.call("search", args)[1]
        assert page == start
        assert server.call("search", {**args, "cursor": page["next"]})[1] == tail
        # Exercise the normal budget fitter with the continuation marker.
        # Compare the sequence, including per-file versions, across every page.
        for cap in ({"max_bytes": 1400}, {"max_tokens": 430}):
            rows, cursor = [], None
            for _ in range(64):
                request = {**args, **cap}
                if cursor:
                    request["cursor"] = cursor
                bounded = server.call("search", request)[1]
                assert bool(bounded.get("continued")) == bool(cursor)
                assert bounded["items"] and len(encode(bounded)) + 1 <= cap.get("max_bytes", 65536)
                rows.extend(bounded["items"])
                cursor = bounded["next"]
                assert bounded["state"] == ("more" if cursor else "done")
                if not cursor:
                    break
            assert not cursor and rows == start["items"] + tail["items"]
    change = ["pipeline", "--from-search", "-", "--replace", "-1.5", "-20", "--summary"]
    for page in [start, tail]:
        for flags in (["--dry-run"], ["--if-plan", "unapproved"]):
            denied = cli(exe, root, *change, *flags, body=page, code=2)
            assert denied["error"]["code"] == "INVALID_ARGUMENT" and not denied["committed"]
            assert "--limit" in denied["error"]["message"] and contents(folder) == originals
    complete = cli(exe, root, *find, "--limit", "128")
    assert "continued" not in complete and len(complete["items"]) == 64
    p = cli(exe, root, *change, "--dry-run", body=complete)
    assert not p["committed"] and p["completed"] == 8 and contents(folder) == originals
    changed = "site-7.ini"
    originals[changed] += b"# another edit\n"
    expected[changed] += b"# another edit\n"
    (folder / changed).write_bytes(originals[changed])
    conflict = cli(exe, root, *change, "--if-plan", p["plan"], body=complete, code=4)
    assert conflict["error"]["code"] == "VERSION_CONFLICT" and not conflict["committed"]
    assert contents(folder) == originals
    fresh = cli(exe, root, *find, "--limit", "128")
    review = cli(exe, root, *change, "--dry-run", body=fresh)
    assert review["plan"] != p["plan"] and not review["committed"]
    approved = cli(exe, root, *change, "--if-plan", review["plan"], body=fresh)
    assert approved["committed"] == [f"file{n}" for n in range(1, 9)]
    assert all(r["verified"] and r["change_count"] == 8 for r in approved["results"].values())
    assert contents(folder) == expected
    return {"pages": [50, 14], "cli_mcp_equal": True, "rejected_pages": 2, "stale_commit": False,
            "recovered": 64, "verified": 8, "stable_lines": 9, "concurrent_edit_kept": True}


def scoped(exe, temp):
    root = temp / "literals"
    root.mkdir()
    source = root / "roles.ini"
    raw = b"\xef\xbb\xbf[stable]\r\nchannel=blue\r\n[canary]\nchannel=blue # blue\n"
    source.write_bytes(raw)
    hits = cli(exe, root, "search", source.name, "-e", "blue", "--count")
    assert hits["exact"] and hits["count"] == 2
    args = ("edit", source.name, "--replace", "blue", "green")
    default = cli(exe, root, *args, "--dry-run", code=4)
    assert default["error"]["code"] == "MATCH_COUNT"
    all_hits = cli(exe, root, *args, "--all-matches", "--dry-run")
    assert not all_hits["committed"] and all_hits["change_count"] == 3
    narrow = (*args, "--all-matches", "--lines", "4")
    p = cli(exe, root, *narrow, "--dry-run", "--show-changes")
    assert p["change_count"] == 2 and source.read_bytes() == raw
    c = cli(exe, root, *narrow, "--if-plan", p["plan"], "--verify")
    assert c["verified"] and c["committed"]
    assert contents(root) == {source.name: raw.replace(b"blue # blue", b"green # green")}
    return {"matching_lines": 2, "occurrences": 3, "changed": 2, "bom_and_mixed_endings": True}


def canary(exe, temp):
    folder = temp / "deployment"
    work = folder / "data"
    receipts = folder / "receipts"
    receipts.mkdir(parents=True)
    shutil.copytree(EXAMPLES / "canary", work)
    paths = ("routes.ini", "deploy.json", "workers.csv")
    original = contents(work)
    assert set(original) == {*paths, "review.json"}
    base = ("--root", "data", "pipeline", "--file", "review.json", "--compact")
    initial = cli(exe, folder, *base, "--dry-run")
    assert initial["committed"] == [] and initial["completed"] == 3
    assert all(v["change_count"] == 1 for v in initial["results"].values())
    assert contents(work) == original
    late = work / paths[-1]
    late.write_bytes(late.read_bytes().replace(b"web-01", b"web-03"))
    changed = contents(work)
    conflict = cli(exe, folder, *base, "--if-plan", initial["plan"], code=4)
    assert conflict["error"]["code"] == "PLAN_CONFLICT" and conflict["committed"] == []
    assert contents(work) == changed
    p = cli(exe, folder, *base, "--dry-run")
    assert p["plan"] != initial["plan"] and contents(work) == changed
    limited = cli(exe, folder, *base, "--if-plan", p["plan"], "--max-scan-bytes",
                  str(p["apply_scan_bytes"] - 1), code=5)
    assert limited["error"]["code"] == "SCAN_LIMIT" and limited["committed"] == []
    assert contents(work) == changed
    apply = (*base, "--if-plan", p["plan"], "--receipt-dir", "receipts",
             "--idempotency-key", "demo-switch")
    c = cli(exe, folder, *apply)
    assert c["committed"] == ["routes", "deploy", "worker"]
    assert all(v["verified"] for v in c["results"].values())
    expected = changed.copy()
    # Independent byte oracle: the last blue in each fixture is the canary.
    for name in paths:
        left, right = changed[name].rsplit(b"blue", 1)
        assert b"blue" in left
        expected[name] = left + b"green" + right
    assert contents(work) == expected
    repeat = cli(exe, folder, *apply)
    assert repeat["replayed"] and contents(work) == expected
    return {"verified": 3, "stale_preview": "PLAN_CONFLICT", "short_scan": "SCAN_LIMIT",
            "unchanged_stable": True, "replayed": True}


def bulk(exe, temp):
    """Maximum group, exact counts, one unchanged file and a lost reply."""
    folder = temp / "bulk"
    root = folder / "data"
    root.mkdir(parents=True)
    (folder / "receipts").mkdir()
    files = [f"{n:02}_应用.ini" for n in range(16)]
    for n, name in enumerate(files, 1):
        line = "host=old.local" + ("\r\n" if n % 2 else "\n")
        (root / name).write_bytes(codecs.BOM_UTF8 + (line * n).encode())
    before = contents(root)
    # Shorthand covers all matches per file, without posting 16 different plans.
    preview = cli(exe, folder, "--root", "data", "pipeline", *files, "--replace", "old.local",
                  "new.local", "--all-matches", "--summary", "--dry-run", "--max-bytes", "2048")
    assert not preview["committed"] and contents(root) == before
    for i, path in enumerate(files, 1):
        assert preview["results"][f"file{i}"] == {"resource": path, "change_count": i, "changed": True}
    steps = [{"id": f"file{i}", "op": "edit", "resource": name,
              "replace": [["old.local", "new.local"]], "all_matches": True}
             for i, name in enumerate(files, 1)]
    steps[-1]["replace"][0][1] = "old.local"
    body = {"steps": steps, "summary": True}
    base = ("--root", "data", "pipeline", "--stdin")
    stale = cli(exe, folder, *base, "--if-plan", preview["plan"], body=body, code=4)
    assert stale["committed"] == [] and stale["error"]["code"] == "PLAN_CONFLICT"
    assert contents(root) == before
    p = cli(exe, folder, *base, "--dry-run", body=body)
    assert p["results"]["file16"]["changed"] is False and contents(root) == before
    args = (*base, "--if-plan", p["plan"], "--receipt-dir", "receipts",
            "--idempotency-key", "bulk-switch")
    c = cli(exe, folder, *args, body=body)
    assert c["committed"] == [step["id"] for step in steps[:-1]]
    assert len(c["results"]) == len(files)
    assert all(r["verified"] and r["version"] for r in c["results"].values())
    expected = {f: b.replace(b"old.local", b"new.local") if f != files[-1] else b
                for f, b in before.items()}
    assert contents(root) == expected
    again = cli(exe, folder, *args, body=body)
    assert again["replayed"] and again["committed"] == c["committed"] and contents(root) == expected
    return {"files": len(files), "committed": len(c["committed"]), "verified": len(c["results"]),
            "replayed": True}


def group_approval(exe, temp, enc=None):
    """Same two-file task, with either repeated or retained edit arguments."""
    counts = {}
    for keep in (False, True):
        key = "reuse" if keep else "resend"
        root = temp / key
        (root / "out").mkdir(parents=True)
        steps, targets, expected = [], [], {}
        for i in range(2):
            path = f"out/node-{i}.ini"
            target = {"id": f"node{i}", "op": "edit", "resource": path}
            source = [f"node_{j}=8080\r\n" for j in range(64)]
            (root / path).write_bytes(codecs.BOM_UTF8 + "".join(source).encode())
            edits = []
            for j in range(i, len(source), 2):
                port = 9000 + j
                edits.append({"lines": str(j + 1), "old": "8080", "new": str(port)})
                source[j] = f"node_{j}={port}\r\n"
            expected[path] = codecs.BOM_UTF8 + "".join(source).encode()
            targets.append(target)
            steps.append({**target, "edits": edits})
        original = contents(root)
        with Server(exe, root, tools="edit,pipeline", allow_edit=True) as server:
            args = {"summary": True}
            if keep:
                args["reuse"] = True
            sent, preview = server.call("pipeline", {**args, "dry_run": True, "steps": steps})
            assert contents(root) == original and not preview["committed"]
            assert [preview["results"][t["id"]]["change_count"] for t in targets] == [32, 32]
            commit, result = server.call("pipeline", {
                **args, "if_plan": preview["plan"], "steps": targets if keep else steps})
            assert result["committed"] == ["node0", "node1"]
            assert all(result["results"][t["id"]]["verified"] for t in targets)
            if keep:
                retry = server.send("tools/call", commit)
                assert retry["structuredContent"]["error"]["code"] == "PLAN_EXPIRED"
        assert contents(root) == expected
        pair = [encode(msg) for msg in (sent, commit)]
        counts[key] = {"bytes": list(map(len, pair))}
        if enc:
            counts[key]["tokens"] = [len(enc.encode_ordinary(s.decode())) for s in pair]
    assert counts["reuse"]["bytes"][1] < counts["resend"]["bytes"][1]
    return counts


def matrix(exe, temp):
    """Repeatable byte and pagination oracle independent of SpanPaw cursors."""
    stats = dict(files=0, tree_pages=0, text_pages=0, reverse_pages=0, hits=0, commits=0,
                 selected_files=0, selected_lines=0)
    for seed in range(897, 901):
        root = temp / f"matrix-{seed}"
        (root / "out/s").mkdir(parents=True)
        with Server(exe, root, tools="search,edit", allow_edit=True) as server:
            files = run_matrix(random.Random(seed), root, server, stats)
        selected_matrix(exe, root, files, stats, seed)
    return stats


def run_matrix(rng, root, server, stats):
    encodings = [(b"", "utf-8"), (codecs.BOM_UTF8, "utf-8"),
                 (codecs.BOM_UTF16_LE, "utf-16le"), (codecs.BOM_UTF16_BE, "utf-16be")]
    needle = "@x."
    samples = ["", needle, "a@x.b", "雪", "@x.雪@x.", "a一二三☁", "😀简@x.", "abcdef", needle, "abcde", ""]
    files = {}
    for k in range(16):
        bom, codec = rng.choice(encodings)
        path = "out/" + ("s/" if k % 2 else "") + f"source-{k:02}.txt"
        n = rng.randint(5, 45)
        text, starts, ends = [], [], []
        raw = bom
        for i in range(n):
            # The first physical range includes any marker. A literal hit never does.
            starts.append(len(raw) if i else 0)
            value = rng.choice(samples)
            eol = rng.choice(["\n", "\r\n"])
            if i == n - 1 and rng.random() < 0.5 and value:
                eol = ""
            text.append(value)
            raw += (value + eol).encode(codec)
            ends.append(len(raw))
        (root / path).write_bytes(raw)
        files[path] = text, bom, codec, raw, starts, ends
        stats["files"] += 1

    def expected(path, radius, reverse=False, tree=False):
        text, bom, codec, _, starts, ends = files[path]
        out = []
        for i, value in enumerate(text):
            if needle not in value:
                continue
            hit = (starts[i] if i else len(bom)) + len(value[:value.index(needle)].encode(codec))
            pos = {"start": starts[i], "end": ends[i]}
            if tree:
                pos["path"] = path
            if reverse:
                pos["from_end"] = len(text) - i
            else:
                pos["line"] = i + 1
            lo, hi = max(0, i - radius), min(len(text), i + radius + 1)
            out.append({"at": pos, "value": value, "truncated": False,
                        "hit": {"start": hit, "end": hit + len(needle.encode(codec))},
                        "context": {"before": text[lo:i], "after": text[i + 1:hi],
                                    "start": starts[lo], "end": ends[hi - 1]}})
        return out[::-1] if reverse else out

    def judge(args, kind, wanted):
        cursor, version, actual = {}, None, []
        for _ in range(len(wanted) + 1):
            reply = server.call("search", {**args, **cursor})[1]
            stats[kind + "_pages"] += 1
            version = version or reply["version"]
            assert version == reply["version"]
            for item in reply["items"]:
                if kind == "tree":
                    assert item.pop("version")
                actual.append(item)
            if reply["state"] == "done":
                break
            assert reply["state"] == "more" and reply["next"] != cursor.get("cursor")
            cursor = {"cursor": reply["next"]}
        else:
            raise AssertionError("Pagination did not converge")
        assert actual == wanted, (args, len(actual), len(wanted))
        stats["hits"] += len(actual)

    for path in files:
        radius = rng.choice([1, 2, 4, 8, 12])
        for reverse in [False, True]:
            args = {"resource": path, "contains": needle, "context": radius,
                    "compact": bool(rng.choice([0, 1])), "limit": rng.randint(1, 5)}
            if reverse:
                args["reverse"] = True
            judge(args, "reverse" if reverse else "text", expected(path, radius, reverse))
    for radius in [1, 4, 12]:
        args = {"resource": "out", "glob": "*.txt", "contains": needle, "context": radius,
                "compact": True, "limit": 11}
        judge(args, "tree", [row for name in sorted(files) for row in expected(name, radius, tree=True)])

    for path, (text, _, codec, raw, starts, ends) in files.items():
        indices = [i for i, value in enumerate(text) if needle in value]
        if not indices:
            continue
        targets = sorted(rng.sample(indices, max(1, len(indices) // 2)), reverse=True)
        changes = []
        wanted = bytearray(raw)
        for i in targets:
            new = f"雪-{i}"
            changes.append({"lines": str(i + 1), "old": needle, "new": new, "expect_matches": text[i].count(needle)})
            word = raw[starts[i]:ends[i]].decode(codec)
            wanted[starts[i]:ends[i]] = word.replace(needle, new).encode(codec)
        args = {"resource": path, "edits": changes}
        p = server.call("edit", {**args, "dry_run": True})[1]
        assert not p["committed"] and (root / path).read_bytes() == raw
        assert p["change_count"] == sum(c["expect_matches"] for c in changes)
        c = server.call("edit", {**args, "if_plan": p["plan"], "verify": True})[1]
        assert c["verified"] and (root / path).read_bytes() == wanted
        stats["commits"] += 1
    return files


def selected_matrix(exe, root, files, stats, seed):
    """Two text encodings and both UTF-16 orders, immutable per-file byte oracles."""
    alt = root / "selected"
    alt.mkdir()
    originals, expected, locations = {}, {}, {}
    for path, (text, _, codec, raw, starts, ends) in files.items():
        name = "灰度-" + Path(path).name
        originals[name] = raw
        (alt / name).write_bytes(raw)
        wanted = bytearray(raw)
        lines = [i for i, value in enumerate(text) if "😀简" in value]
        if lines:
            locations[name] = [i + 1 for i in lines]
        for i in reversed(lines):
            line = raw[starts[i]:ends[i]].decode(codec)
            assert line.count("@x.") == 1
            wanted[starts[i]:ends[i]] = line.replace("@x.", "变更").encode(codec)
        expected[name] = bytes(wanted)
    opts = ("--locations", "--compact") if seed % 2 else ("--context", "1")
    page = cli(exe, alt, "search", ".", "-g", "*.txt", "-e", "😀简",
               "--limit", "1024", "--max-bytes", "131072", *opts)
    assert [(h["at"]["path"], h["at"]["line"]) for h in page["items"]] == [
        (name, line) for name, numbers in sorted(locations.items()) for line in numbers]
    action = ("pipeline", "--from-search", "-", "--replace", "@x.", "变更", "--max-bytes", "32768")
    preview = cli(exe, alt, *action, "--show-changes", "--dry-run", body=page)
    assert not preview["committed"] and preview["completed"] == len(locations)
    for step in preview["results"].values():
        selected = locations[step["resource"]]
        assert step["change_count"] == len(selected)
        assert [row["line"] for row in step["changes"]] == selected[:8]
    assert contents(alt) == originals
    approved = (*action, "--if-plan", preview["plan"])
    cost = preview["apply_scan_bytes"]
    blocked = cli(exe, alt, *approved, "--max-scan-bytes", str(cost - 1), body=page, code=5)
    assert blocked["error"]["code"] == "SCAN_LIMIT" and not blocked["committed"]
    assert contents(alt) == originals
    receipt = cli(exe, alt, *approved, "--max-scan-bytes", str(cost), body=page)
    assert len(receipt["committed"]) == len(locations)
    assert all(row["verified"] for row in receipt["results"].values())
    assert contents(alt) == expected
    stats["selected_files"] += len(locations)
    stats["selected_lines"] += len(page["items"])


def limits(exe, temp):
    """Opt-in tree and approval boundaries. Keep large fixture creation out of smoke tests."""
    root = temp / "limits"
    markers = {0, 1, 127, 128, 129, 511, 1023, 1024, 2047, 2048, 3072, 3967, 3968, 4094, 4095}
    rows, size = [], 0
    for i in range(4096):
        name = f"src/m{i // 128:02}/f{i:04}.rs"
        path = root / name
        if i % 128 == 0:
            path.parent.mkdir(parents=True)
        eol = "\r\n" if i % 2 else "\n"
        text = f"let flag_{i} = true; // 单元{eol}"
        if i in markers:
            line = f"// keep__needle__{i:04}"
            rows.append((name, 2, line))
            text += line + eol
        raw = text.encode()
        path.write_bytes(raw)
        size += len(raw)

    search = ("search", "src", "-g", "*.rs", "-e", "keep__needle__", "--compact")
    full = cli(exe, root, *search)
    assert full["files"] == 4096
    assert [(v["at"]["path"], v["at"]["line"], v["value"]) for v in full["items"]] == rows
    exact = cli(exe, root, *search, "--count", "--max-scan-bytes", str(size))
    short = cli(exe, root, *search, "--count", "--max-scan-bytes", str(size - 1), code=5)
    assert exact["count"] == len(rows) and exact["exact"] and not short["exact"]
    assert exact["version"] == short["version"] == full["version"]
    hits, cursor = [], []
    for i in range(5):
        page = cli(exe, root, *search, "--limit", "3", *cursor, more=i < 4)
        assert page["version"] == full["version"] and page["files"] == 4096
        hits.extend(page["items"])
        cursor = ["--cursor", page["next"]]
        if i == 2:
            middle = cursor
    assert hits == full["items"]
    (root / rows[-1][0]).write_bytes(b"// changed\n")
    stale = cli(exe, root, *search, "--limit", "3", *middle, code=4)
    assert stale["error"]["code"] == "STALE_CURSOR"
    (root / "src/extra.rs").write_bytes(b"// extra\n")
    assert cli(exe, root, *search, code=3)["error"]["code"] == "INPUT_LIMIT"

    directory = root / "settings"
    directory.mkdir()
    originals, expected = {}, {}
    formats = [(b"", "utf8"), (codecs.BOM_UTF8, "utf8"),
               (codecs.BOM_UTF16_LE, "utf-16-le"), (codecs.BOM_UTF16_BE, "utf-16-be")]
    for i in range(16):
        name = f"配置-{i:02}.ini"
        bom, codec = formats[i % len(formats)]
        for dest, color in ((originals, "blue"), (expected, "green")):
            lines = [f"[service{i}]"] + [f"prod{j}=blue\ncanary_{j}={color}" for j in range(64)]
            dest[name] = bom + "\r\n".join(lines).encode(codec)
        (directory / name).write_bytes(originals[name])
    cap = ("--max-bytes", "1048576")
    page = cli(exe, root, "search", "settings", "-g", "*.ini", "-e", "canary_",
               "--locations", "--limit", "1024", *cap)
    assert [(h["at"]["path"], h["at"]["line"]) for h in page["items"]] == [
        (f"settings/{name}", 3 + 2 * j) for name in sorted(originals) for j in range(64)]
    action = ("pipeline", "--from-search", "-", "--replace", "blue", "green", "--summary", *cap)
    p = cli(exe, root, *action, "--dry-run", body=page)
    assert not p["committed"] and p["completed"] == 16 and contents(directory) == originals
    assert all(row["change_count"] == 64 for row in p["results"].values())
    required = p["apply_scan_bytes"]
    approved = (*action, "--if-plan", p["plan"], "--max-scan-bytes")
    low = cli(exe, root, *approved, str(required - 1), body=page, code=5)
    assert low["error"]["code"] == "SCAN_LIMIT" and low["committed"] == []
    assert contents(directory) == originals
    done = cli(exe, root, *approved, str(required), body=page)
    assert done["committed"] == [f"file{i}" for i in range(1, 17)]
    assert all(row["verified"] for row in done["results"].values()) and contents(directory) == expected
    return {"files": full["files"], "matched": len(hits), "pages": 5, "exact_scan": size,
            "selected_lines": len(page["items"]), "verified_files": len(done["committed"]),
            "apply_scan_bytes": required, "one_byte_short": low["error"]["code"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.getenv("TEST_TMPDIR"))
    parser.add_argument("--matrix", action="store_true",
                        help="Check mixed encodings, line endings and pagination with four fixed seeds")
    parser.add_argument("--limits", action="store_true",
                        help="Create a temporary 4096-file tree and verify 1024 selected edits in 16 files")
    opts = parser.parse_args()
    if not __debug__:
        parser.error("Assertions must be enabled")
    exe = opts.binary.resolve(strict=True)
    before = contents(EXAMPLES / "canary")
    with tempfile.TemporaryDirectory(prefix="spanpaw-checked-", dir=opts.temp_dir) as tmp:
        cases = [locate, selected, selection_recovery, scoped, canary, bulk, group_approval]
        tasks = {case.__name__: case(exe, Path(tmp)) for case in cases}
        if opts.matrix:
            tasks["matrix"] = matrix(exe, Path(tmp))
        if opts.limits:
            tasks["limits"] = limits(exe, Path(tmp))
    assert contents(EXAMPLES / "canary") == before
    print(json.dumps(tasks))


if __name__ == "__main__":
    main()
