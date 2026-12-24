"""Optional verification with the Python MCP SDK and an independent tokenizer."""
from __future__ import annotations

import argparse
import asyncio
import base64
import json
import os
from pathlib import Path
import subprocess
import tempfile

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
import tiktoken


async def review_report(session: ClientSession, root: Path, enc) -> None:
    """Run a real query, hand off the exact slice, then reject stale evidence."""
    fixture = Path(__file__).resolve().parents[1] / "examples" / "bench-v0.1.0.jsonl"
    raw = fixture.read_bytes()
    assert len(raw) == 4174 and raw.startswith(b"\xff\xfe")
    report = root / "bench-final.jsonl"
    report.write_bytes(raw)
    args = {
        "resource": report.name, "where": ["size_mib = 2048"],
        "select": ["case", "p95_ms", "max_peak_mib"], "max_bytes": 480, "max_tokens": 180,
    }
    answer = await session.call_tool("io_query", args)
    body = answer.structuredContent
    assert not answer.isError and body["state"] == "done", answer
    text = answer.content[0].text + "\n"
    tokens = len(enc.encode_ordinary(text))
    assert tokens <= 180 and len(text.encode()) <= 480
    assert [r["at"]["row"] for r in body["items"]] == [11, 12, 13]
    assert [r["value"]["p95_ms"] for r in body["items"]] == [11.347, 860.241, 107.642]
    # Only one-record-per-line JSONL allows this direct row-to-line mapping.
    dest = "out/evidence.jsonl"
    write = {"resource": dest, "from": report.name, "lines": "11-13",
             "if_source_version": body["version"], "expect_bytes": 862}
    result = await session.call_tool("io_write", write)
    receipt = result.structuredContent
    assert not result.isError and receipt["committed"] and receipt["bytes_written"] == 862
    expected = "".join(raw.decode("utf-16").splitlines(keepends=True)[10:13]).encode("utf-16le")
    assert (root / dest).read_bytes() == expected
    followup = await session.call_tool("io_query", {
        "resource": dest, "select": args["select"], "encoding": receipt["source"]["encoding"]
    })
    assert not followup.isError
    assert [r["value"] for r in followup.structuredContent["items"]] == [r["value"] for r in body["items"]]
    report.write_bytes(raw + "{}\r\n".encode("utf-16le"))
    stale = await session.call_tool("io_write", {**write, "resource": "out/stale.jsonl"})
    assert stale.isError and stale.structuredContent["error"]["code"] == "VERSION_CONFLICT"
    assert not (root / "out/stale.jsonl").exists()
    print(f"Report: {len(enc.encode_ordinary(raw.decode('utf-16')))} tokens full, "
          f"{tokens} tokens queried, {len(expected)} bytes copied exactly. Stale copy blocked.")


async def check_boundaries(session: ClientSession, root: Path, enc) -> None:
    """An exact cap must keep the whole payload. A cap one lower must not."""
    samples = [
        "你好，世界 🇨🇳  Привет 한국어 ภาษาไทย العربية १२३ ١٢٣", "a" * 1025, " " * 2049,
        "ID_903: 're WE'VE don't 👩‍🚀 e\u0301\n第二行\n第三行",
        "data=AQIDBAUGBwgJ+/==" * 64, "<|endoftext|><|endofprompt|> 🛠️ " * 30,
        ' \t \n\\\\" abc\r\n:1e-10, 0987654321/---\n' * 20,
    ]
    for sample in samples:
        (root / "edge.log").write_bytes(sample.encode())
        args = dict(resource="edge.log", max_bytes=16384, limit=100)
        full = await session.call_tool("io_read", args)
        assert not full.isError and full.structuredContent["state"] == "done"
        payload = full.content[0].text + "\n"
        n = len(enc.encode_ordinary(payload))
        for cap in (n, n - 1):
            trial = await session.call_tool("io_read", {**args, "max_tokens": cap})
            actual = trial.content[0].text + "\n"
            assert len(enc.encode_ordinary(actual)) <= cap
            assert (payload == actual) == (cap == n), (n, cap, payload[:64], actual[:64])
    print("Verified", len(samples) * 2, "exact acceptance and rejection boundaries")


async def copy_multiline_record(session: ClientSession, root: Path, enc) -> None:
    """A projected row can identify the exact input bytes, including CRLF."""
    prefix = '\ufeffid,message\r\n1,ok\r\n'.encode('utf-16le')
    hit = '2,"构建, failed\r\n""retry"" 🔎"\r\n'.encode('utf-16le')
    source = root / "events.csv"
    source.write_bytes(prefix + hit + "3,ok".encode("utf-16le"))
    result = await session.call_tool("io_query", {
        "resource": source.name, "where": ["id = 2"], "select": ["id"],
        "offsets": True, "max_tokens": 160, "max_bytes": 500,
    })
    assert not result.isError
    page = result.structuredContent
    payload = result.content[0].text + "\n"
    assert len(enc.encode_ordinary(payload)) <= 160 and len(payload.encode()) <= 500
    assert json.loads(payload) == page and page["state"] == "done"
    at = page["items"][0]["at"]
    assert at == {"row": 2, "start": len(prefix), "end": len(prefix) + len(hit)}
    target = "out/single-record.bin"
    copy = await session.call_tool("io_write", {
        "resource": target, "from": source.name, "if_source_version": page["version"],
        "bytes": f"{at['start']}:{at['end']}", "expect_bytes": len(hit),
    })
    assert not copy.isError and copy.structuredContent["committed"]
    assert (root / target).read_bytes() == hit
    print("Verified multiline UTF-16LE record offsets and a guarded", len(hit), "byte copy")


async def compact_fragments(session, root, enc):
    """Validate UTF-8 boundaries and the full wire limit over every page."""
    expected = {"at": {"line": 1}, "value": (root / "long.log").read_text("utf8")}
    args = {"resource": "long.log", "compact": True, "max_tokens": 128, "max_bytes": 512}
    parts = bytearray()
    for page in range(1, 500):
        result = await session.call_tool("io_read", args)
        assert not result.isError, result
        raw = result.content[0].text + "\n"
        assert len(enc.encode_ordinary(raw)) <= 128
        assert len(raw.encode("utf8")) <= 512
        data = result.structuredContent
        assert data == json.loads(raw)
        piece = data["fragment"]
        assert piece["offset"] == len(parts)
        parts.extend(piece["text"].encode("utf8"))
        if data["state"] == "done":
            assert piece["last"] and not data["next"]
            break
        assert data["state"] == "more" and not piece["last"]
        args["cursor"] = data["next"]
    else:
        raise AssertionError("Compact fragments did not terminate")
    assert json.loads(parts) == expected
    print(f"Reassembled {len(parts)} JSON bytes across {page} individually bounded UTF-8 pieces")


async def structured(exe, root, env):
    """Exercise allowlisting and a model client consuming one structured result."""
    args = ["mcp", "--root", str(root), "--tools", "inspect,query,write,diff,pipeline",
            "--structured-only", "--write-root", "out"]
    server = StdioServerParameters(command=str(exe), args=args, env=env)
    (root / "data.jsonl").write_bytes(
        b'{"r":{"ok":false},"id":"a","detail":"private"}\r\n'
        b'{"r":{"ok":"false"},"id":"b"}\r\n')
    async with stdio_client(server) as channels:
        async with ClientSession(*channels) as client:
            await client.initialize()
            assert {t.name for t in (await client.list_tools()).tools} == {
                "io_inspect", "io_query", "io_write", "io_diff", "io_pipeline"}

            async def call(name, options, fail=False):
                response = await client.call_tool(name, options)
                assert response.isError == fail and not response.content, response
                data = response.structuredContent
                assert "private" not in json.dumps(data)
                return data

            schema = await call("io_inspect", {"resource": "data.jsonl", "fields": True})
            assert schema["fields"]["/r/ok"] == ["boolean", "string"]
            params = {"pointers": True, "where": [{"field": "/r/ok", "op": "===", "value": False}]}
            stats = await call("io_query", dict(params, resource="data.jsonl", count=True))
            assert stats["count"] == 1 and stats["exact"]
            save = dict(params, resource="out/one.jsonl", report_fields=["id"])
            save["from"] = "data.jsonl"
            receipt = await call("io_write", save)
            assert receipt["value"] == {"id": "a"} and receipt["matches"] == 1
            assert (root / "out/one.jsonl").read_bytes() == (
                root / "data.jsonl").read_bytes().splitlines(keepends=True)[0]
            error = await call("io_query", {"resource": "data.jsonl", "where": ["r.ok = false"]}, True)
            assert error["error"]["code"] == "FIELD_NOT_FOUND"
            # A filtered export can carry a private field on disk. The
            # client sees only the selected receipts and byte proof.
            steps = [
                {"id": "hits", "op": "query", "resource": "data.jsonl", **params,
                 "return": "ref", "expect_count": 1},
                {"id": "save", "op": "write", "resource": "out/checked.jsonl", "from_ref": "hits"},
                {"id": "check", "op": "diff", "resource": "out/checked.jsonl", "from_ref": "hits",
                 "expect_equal": True},
            ]
            proof = await call("io_pipeline", {"steps": steps, "return": ["save", "check"]})
            assert proof["committed"] == ["save"] and proof["completed"] == 3
            saved, checked = proof["results"]["save"], proof["results"]["check"]
            assert checked["equal"] and checked["version"] == saved["version"]
            collision = await call("io_pipeline", {"steps": steps}, True)
            assert collision["error"]["code"] == "EXISTS" and collision["committed"] == []
            assert (root / "out/checked.jsonl").read_bytes() == (root / "out/one.jsonl").read_bytes()
            error = await call("io_pipeline", {"steps": [dict(steps[0], expect_count=0)]}, True)
            assert error["failed"] == "hits" and error["committed"] == []
            print("Structured-only discovery, type checks, guarded export and pipeline verified")


async def verify(exe: Path, root: Path) -> None:
    (root / "out").mkdir()
    (root / "sample.log").write_bytes(
        ('进度 25% 🛠️ "quoted"\t<|endoftext|> \\end\n' * 120).encode()
    )
    (root / "long.log").write_bytes(("详情😀" * 1600).encode())
    (root / "items.csv").write_bytes(b"key,ms\r\n001,9\r\n002,12\r\n")
    enc = tiktoken.get_encoding("o200k_base")
    env = {k: os.environ[k] for k in ("TEMP", "TMP", "TMPDIR") if k in os.environ}
    server = StdioServerParameters(
        command=str(exe), args=["mcp", "--root", str(root), "--write-root", "out"], env=env
    )
    async with stdio_client(server) as (incoming, outgoing):
        async with ClientSession(incoming, outgoing) as session:
            handshake = await session.initialize()
            assert handshake.serverInfo.name == "spanpaw"
            tools = await session.list_tools()
            assert {tool.name for tool in tools.tools} == {
                "io_inspect", "io_read", "io_search", "io_query", "io_diff", "io_write"
            }
            print("MCP", handshake.protocolVersion, "tools", len(tools.tools))
            cover = Path(__file__).resolve().parents[1] / "examples/brand/spanpaw-cover.png"
            (root / "demo.png").write_bytes(cover.read_bytes())
            image = await session.call_tool("io_read", {"resource": "demo.png", "view": "image"})
            assert not image.isError and "data_b64" not in image.structuredContent
            assert len(image.content) == 2 and json.loads(image.content[0].text) == image.structuredContent
            block = image.content[1]
            assert block.type == "image" and block.mimeType == "image/png"
            assert base64.b64decode(block.data, validate=True) == cover.read_bytes()
            preview = await session.call_tool("io_read", {"resource": "demo.png", "max_edge": 480})
            assert not preview.isError and preview.structuredContent["width"] == 480
            assert preview.content[1].type == "image"
            assert len(base64.b64decode(preview.content[1].data, validate=True)) == preview.structuredContent["image_bytes"]
            samples = Path(__file__).resolve().parents[1] / "examples"
            for name in ["incident.pptx", "incident.zip", "traffic.xlsx", "traffic.jsonl.gz"]:
                (root / name).write_bytes((samples / name).read_bytes())
            found = await session.call_tool("io_search", {
                "resource": ["incident.pptx", "traffic.xlsx", "traffic.jsonl.gz"],
                "contains": "web", "locations": True})
            assert not found.isError and found.structuredContent["state"] == "done"
            assert [len(v["items"]) for v in found.structuredContent["items"]] == [2, 4, 4]
            given = await session.call_tool("io_read", {
                "resource": "incident.zip", "member": "reports/traffic.xlsx", "cells": "A22:D22"})
            assert given.structuredContent["items"][0]["value"] == {"A": 20, "B": "web", "C": 503, "D": 21}
            full = await session.call_tool("io_read", {"resource": "sample.log", "full": True})
            assert not full.isError and full.structuredContent["state"] == "done"
            assert full.structuredContent["text"].encode() == (root / "sample.log").read_bytes()
            sample = await session.call_tool("io_read", {
                "resource": "sample.log", "lines": "9-13", "packed": True, "compact": True})
            data = sample.structuredContent
            assert not sample.isError and data["first_line"] == 9 and data["state"] == "done"
            assert data["items"] == full.structuredContent["text"].splitlines()[8:13]
            assert json.loads(sample.content[0].text) == data
            print("Verified full and packed reads, ZIP, Office, gzip, original and reduced PNG blocks")
            checked = 0
            for resource, options in (
                ("sample.log", {}), ("sample.log", {"view": "bytes"}), ("long.log", {})
            ):
                for limit in (96, 112, 128, 150, 160, 190, 240, 256, 384, 512, 1024):
                    args = dict(resource=resource, max_tokens=limit, max_bytes=4096, **options)
                    result = await session.call_tool("io_read", args)
                    payload = result.content[0].text + "\n"
                    count = len(enc.encode_ordinary(payload))
                    assert count <= limit, (resource, limit, count)
                    assert len(payload.encode()) <= 4096
                    assert json.loads(payload) == result.structuredContent
                    if result.isError:
                        assert result.structuredContent["error"]["code"] == "BUDGET_TOO_SMALL"
                    else:
                        assert result.structuredContent["state"] in ("more", "done")
                    if limit == 256:
                        command = [str(exe), "read", resource, "--max-tokens", "256", "--max-bytes", "4096"]
                        if options:
                            command += ["--view", options["view"]]
                        assert subprocess.check_output(command, cwd=root) == payload.encode()
                    checked += 1
            result = await session.call_tool("io_query", {
                "resource": "items.csv",
                "where": [{"field": "ms", "op": ">", "value": 10}],
                "select": ["key"]
            })
            assert result.structuredContent["items"] == [{"at": {"row": 2}, "value": {"key": "002"}}]
            copy = await session.call_tool("io_write", {"resource": "out/result", "from": "items.csv", "lines": "3"})
            assert not copy.isError and (root / "out/result").read_bytes() == b"002,12\r\n"
            denied = await session.call_tool("io_write", {"resource": "outside", "text": "x"})
            assert denied.isError and not (root / "outside").exists()
            print("Verified", checked, "token budgets, CLI parity, query and write scope")
            await check_boundaries(session, root, enc)
            await review_report(session, root, enc)
            await copy_multiline_record(session, root, enc)
            await compact_fragments(session, root, enc)
    await structured(exe, root, env)
    await guarded_edit(exe, root, env)
    await concurrent_reads(exe, root, env)


async def concurrent_reads(exe, root, env):
    server = StdioServerParameters(command=str(exe), env=env, args=[
        "mcp", "--root", str(root), "--parallel-reads", "--structured-only",
        "--tools", "inspect,read,search,pipeline"])
    async with stdio_client(server) as channels:
        async with ClientSession(*channels) as client:
            await client.initialize()
            assert {t.name for t in (await client.list_tools()).tools} == {
                "io_read", "io_inspect", "io_search", "io_pipeline"}
            step = {"id": "errors", "op": "search", "resource": "sample.log",
                    "contains": "quoted", "count": True, "expect_count": 120}
            for _ in range(4):
                scan, read, meta = await asyncio.gather(
                    client.call_tool("io_pipeline", {"steps": [step]}),
                    client.call_tool("io_read", {"resource": "items.csv", "full": True}),
                    client.call_tool("io_inspect", {"resource": "items.csv"}))
                assert all(not v.isError and not v.content for v in (scan, read, meta))
                assert scan.structuredContent["results"]["errors"]["count"] == 120
                assert read.structuredContent["text"].encode() == (root / "items.csv").read_bytes()
                assert meta.structuredContent["version"] == read.structuredContent["version"]
            print("Verified concurrent read-only pipeline, full read and inspect")


async def guarded_edit(exe: Path, root: Path, env: dict) -> None:
    server = StdioServerParameters(command=str(exe), env=env, args=[
        "mcp", "--root", str(root), "--write-root", "out", "--allow-edit",
        "--tools", "inspect,edit,write"])
    async with stdio_client(server) as streams:
        async with ClientSession(*streams) as session:
            await session.initialize()
            tools = (await session.list_tools()).tools
            assert {t.name for t in tools} == {"io_inspect", "io_edit", "io_write"}

            async def call(name, args, error=False):
                reply = await session.call_tool(name, args)
                assert reply.isError == error, reply
                assert json.loads(reply.content[0].text) == reply.structuredContent
                return reply.structuredContent

            target = "out/review.txt"
            backup = "out/original.txt"
            create = await call("io_write", {"resource": target, "text": "one\r\ntwo"})
            edit = {"resource": target, "backup": backup,
                    "edits": [{"old": "one", "new": "一"}, {"lines": "2", "text": "two!"}]}
            draft = await call("io_edit", dict(edit, dry_run=True, reuse=True))
            assert not draft["committed"] and draft["change_count"] == 2
            assert "before" not in draft["changes"][0] and not (root / backup).exists()
            done = await call("io_edit", {"resource": target, "backup": backup, "reuse": True,
                                          "if_plan": draft["plan"], "verify": True})
            assert done["verified"]
            assert done["committed"] and (root / target).read_bytes() == "一\r\ntwo!".encode()
            update = {"resource": target, "mode": "append", "text": "!"}
            stale = await call("io_write", dict(update, if_version=create["version"]), error=True)
            assert stale["error"]["code"] == "VERSION_CONFLICT"
            add = await call("io_write", dict(update, if_version=done["version"]))
            assert (root / target).read_bytes() == "一\r\ntwo!!".encode()
            restore = {"resource": target, "mode": "replace", "from": done["backup"],
                       "if_version": add["version"], "if_source_version": done["backup_version"]}
            restored = await call("io_write", restore)
            assert restored["committed"]
            assert (root / target).read_bytes() == (root / backup).read_bytes() == b"one\r\ntwo"
            print("Verified two edits, append, stale refusal and byte-identical restore")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    params = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR")) as folder:
        asyncio.run(verify(params.executable.resolve(strict=True), Path(folder)))
