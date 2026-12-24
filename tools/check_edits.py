"""Verify guarded edits using disposable files and an independent byte oracle.

The default workflow crosses CLI and MCP and restores the reviewed original.
--stress also exercises six encodings and selectors near a 256 KiB boundary.
No network, extra Python packages or changes to client settings are required.
"""
import argparse
import base64
import csv
import hashlib
import io
import json
import os
import subprocess
import tempfile
from pathlib import Path


class Workspace:
    def __init__(self, root, binary):
        self.root = root
        self.binary = binary

    def cli(self, *args, expect=0, data=b""):
        proc = subprocess.run([self.binary, *args], cwd=self.root, input=data,
                              capture_output=True, timeout=45)
        if proc.returncode != expect:
            raise RuntimeError(f"{args[0]} returned {proc.returncode}, expected {expect}: "
                               f"{proc.stdout[:512]!r} {proc.stderr[:200]!r}")
        assert proc.stdout.count(b"\n") == 1
        reply = json.loads(proc.stdout)
        if expect:
            assert reply["committed"] is False
        else:
            assert reply["state"] == "done"
        return reply

    def mcp(self, *calls, pipeline=False):
        meta = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {}}
        wire = b"".join(json.dumps({"id": i, "jsonrpc": "2.0", "method": "tools/call",
                                    "params": {"_meta": meta, "name": tool, "arguments": args}},
                                   ensure_ascii=False).encode() + b"\n"
                        for i, (tool, args) in enumerate(calls, 1))
        grant = ["--tools", "query,write,diff,pipeline"] if pipeline else ["--allow-edit"]
        reply = subprocess.check_output([self.binary, "mcp", "--root", ".", "--write-root", "out",
                                         *grant, "--structured-only"],
                                        cwd=self.root, input=wire, timeout=45)
        frames = [json.loads(line) for line in reply.splitlines()]
        assert [f["id"] for f in frames] == list(range(1, len(calls) + 1))
        return [f["result"]["structuredContent"] for f in frames]


def review_and_restore(ws):
    out = ws.root / "out"
    out.mkdir()
    path = out / "settings.json"
    backup = out / "reviewed.json"
    initial = ('\ufeff{\r\n  "jobs": [{"id":"2", "ms": 1.00}, {"id":2, "ms": 1.00}],\r\n'
               '  "long": "' + "keep" * (256 * 1024) + '"\r\n}\r\n').encode("utf-8")
    desired = initial.replace(b'"id":2, "ms": 1.00', b'"id":2, "ms": 45')
    path.write_bytes(initial)
    args = ["edit", "out/settings.json", "--array", "/jobs", "--where", "id === 2",
            "--path", "/ms", "--json", "45", "--backup", "out/reviewed.json"]
    preview = ws.cli(*args, "--dry-run", "--show-changes")
    assert preview["change_count"] == 1 and not preview["committed"]
    assert path.read_bytes() == initial and not backup.exists()
    change = preview["changes"][0]
    assert initial[change["start"]:change["end"]] == b"1.00"
    assert change["row"] == 2 and change["after"] == "45"
    refused = ws.cli(*args, "--if-plan", "different", expect=4)
    assert refused["error"]["code"] == "PLAN_CONFLICT"
    assert path.read_bytes() == initial and not backup.exists()
    edit = {"resource": "out/settings.json", "array": "/jobs",
            "where": [{"field": "id", "op": "===", "value": 2}], "path": "/ms",
            "json": "45", "backup": "out/reviewed.json", "if_plan": preview["plan"]}
    replaced, stale, after = ws.mcp(
        ("io_edit", edit),
        ("io_write", {"resource": edit["resource"], "mode": "append", "text": "unsafe retry",
                      "if_version": preview["previous_version"]}),
        ("io_read", {"resource": edit["resource"], "path": "/jobs/1/ms"}))
    assert replaced["committed"] and replaced["version"] == after["version"]
    assert stale["error"]["code"] == "VERSION_CONFLICT" and stale["committed"] is False
    assert after["items"][0]["value"] == 45
    assert path.read_bytes() == desired and backup.read_bytes() == initial
    # Reproduce a standard parse / modify / serialize workflow for the same
    # typed selection. Compare data separately from source-level fidelity.
    document = json.loads(initial)
    target, = [item for item in document["jobs"] if type(item["id"]) is int and item["id"] == 2]
    target["ms"] = 45
    serialized = json.dumps(document)
    assert json.loads(serialized) == json.loads(path.read_bytes())
    assert '"ms": 1.0}' in serialized and '"ms": 1.00}' not in serialized
    assert b'"ms": 1.00}' in path.read_bytes()
    assert path.read_bytes() == initial[:change["start"]] + b"45" + initial[change["end"]:]
    restored = ws.cli("write", edit["resource"], "--mode", "replace", "--from", replaced["backup"],
                      "--if-source-version", replaced["backup_version"],
                      "--if-version", replaced["version"])
    assert restored["committed"] and path.read_bytes() == backup.read_bytes() == initial
    assert sorted(p.name for p in out.iterdir()) == ["reviewed.json", "settings.json"]
    return {"source_bytes": len(initial), "removed_bytes": change["end"] - change["start"],
            "inserted_bytes": change["insert_bytes"], "row": change["row"],
            "restored_sha256": hashlib.sha256(initial).hexdigest(),
            "stale_retry": stale["error"]["code"]}


def boundary_cases(ws):
    tested = 0
    for codec in ("utf-8", "utf-16le", "utf-16be", "windows-1252", "gbk", "gb18030"):
        wide = codec.startswith("utf-16")
        hints = [] if codec.startswith("utf") else ["--encoding", codec]
        marker = "\ufeff" if codec.startswith("utf") else ""
        letter = {"windows-1252": "é", "gbk": "猫"}.get(codec, "🐾")
        width = 2 if wide else 1
        file = ws.root / "boundary.txt"
        for gap in range(-4, 5):
            pad = "a" * ((256 * 1024) // width + gap)
            old = "q" + letter + "rst"
            value = f"{marker}{pad}{old}\r\nline two\r\nlast"
            file.write_bytes(value.encode(codec))
            steps = [{"lines": "2", "text": "A\nB"}, {"old": old, "new": letter + "!"},
                     {"lines": "3", "insert": "after", "text": letter + "\nend"}]
            body = json.dumps(steps, ensure_ascii=False).encode()
            receipt = ws.cli("edit", file.name, *hints, "--edits", "-", "--dry-run", data=body)
            assert receipt["changes"][0]["start"] == len((marker + pad).encode(codec))
            ws.cli("edit", file.name, *hints, "--edits", "-", "--if-plan", receipt["plan"], data=body)
            expected = f"{marker}{pad}{letter}!\r\nA\r\nB\r\nlast\r\n{letter}\r\nend"
            assert file.read_bytes() == expected.encode(codec)
            tested += 1

        for sep in (",", "\t", ";"):
            content = io.StringIO(newline="")
            rows = [["key", "note", "x"], ["one", 'line\r\n"quoted"', "1.20"],
                    ["two", letter, "001"], ["three", letter, "1e+03"]]
            csv.writer(content, delimiter=sep).writerows(rows)
            path = ws.root / "table.csv"
            path.write_bytes((marker + content.getvalue()).encode(codec))
            rows[2][1] = f'new{sep}"{letter}"\nend'
            receipt = ws.cli("edit", path.name, *hints, "--delimiter", "tab" if sep == "\t" else sep,
                             "--field", "note", "--where", "key = two", "--text", rows[2][1],
                             "--if-version", ws.cli("inspect", path.name)["version"])
            expected = io.StringIO(newline="")
            csv.writer(expected, delimiter=sep).writerows(rows)
            assert receipt["change_count"] == 1
            assert path.read_bytes() == (marker + expected.getvalue()).encode(codec)
            tested += 1
    original = bytes(range(256)) * 256
    edits = [{"bytes": f"{i}:{i+1}", "base64": base64.b64encode(bytes([i, 0])).decode()}
             for i in range(0, 256, 4)]
    data = json.dumps(list(reversed(edits))).encode()
    source = ws.root / "raw.bin"
    source.write_bytes(original)
    ws.cli("edit", source.name, "--edits", "-", "--output", "patched.bin", data=data)
    expected = b"".join(bytes([b, 0]) if i < 256 and i % 4 == 0 else bytes([b])
                        for i, b in enumerate(original))
    assert (ws.root / "patched.bin").read_bytes() == expected
    assert source.read_bytes() == original
    return tested + 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--stress", action="store_true")
    args = parser.parse_args()
    if not __debug__:
        parser.error("Run with Python assertions enabled")
    binary = args.executable.resolve(strict=True)
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-edit-") as folder:
        ws = Workspace(Path(folder), binary)
        report = review_and_restore(ws)
        if args.stress:
            report["boundary_cases"] = boundary_cases(ws)
        print(json.dumps(report, sort_keys=True))


if __name__ == "__main__":
    main()
