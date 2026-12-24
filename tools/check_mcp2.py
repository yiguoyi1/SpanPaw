"""Verify MCP auto-discovery and real read/write behavior using Python mcp 2.x."""

import argparse
import asyncio
import base64
import json
import os
import shutil
import tempfile
from pathlib import Path

from mcp import Client, StdioServerParameters

EXAMPLES = Path(__file__).resolve().parents[1] / "examples"


async def exercise(program, root, writable):
    args = ["mcp", "--root", str(root)]
    if writable:
        args.extend(["--write-root", "out"])
    env = {k: os.environ[k] for k in ("TEMP", "TMP", "TMPDIR") if k in os.environ}
    server = StdioServerParameters(command=str(program), args=args, env=env)
    async with Client(server, read_timeout_seconds=15) as client:
        assert client.protocol_version == "2026-07-28"
        assert client.server_info.name == "spanpaw"
        listing = await client.list_tools()
        tools = {t.name for t in listing.tools}
        expected = {"io_read", "io_query", "io_inspect", "io_search", "io_diff"}
        assert tools == (expected | {"io_write"} if writable else expected)

        async def call(name, arguments, error=False):
            reply = await client.call_tool(name, arguments)
            assert reply.is_error == error, reply
            assert reply.structured_content == json.loads(reply.content[0].text)
            return reply.structured_content

        if not writable:
            full = await call("io_read", {"resource": "jobs.csv", "full": True})
            assert full["state"] == "done" and full["text"].encode() == (root / "jobs.csv").read_bytes()
            page = await call("io_read", {"resource": "incident.pdf", "pages": "2"})
            assert page["page_count"] == 2 and "Request 20" in page["items"][0]["value"]
            word = await call("io_read", {"resource": "incident.docx", "paragraphs": "8-10"})
            assert [item["value"] for item in word["items"]] == ["api", "3", "0, 4, 8"]
            image = await client.call_tool("io_read", {"resource": "demo.png", "view": "image"})
            assert not image.is_error and "data_b64" not in image.structured_content
            assert len(image.content) == 2 and json.loads(image.content[0].text) == image.structured_content
            assert image.content[1].type == "image" and image.structured_content["mime_type"] == "image/png"
            assert base64.b64decode(image.content[1].data, validate=True) == (root / "demo.png").read_bytes()
            preview = await client.call_tool("io_read", {"resource": "demo.png", "max_edge": 480})
            assert preview.structured_content["preview"] and len(preview.content) == 2
            pixels = base64.b64decode(preview.content[1].data, validate=True)
            assert pixels.startswith(b"\x89PNG\r\n\x1a\n")
            assert len(pixels) == preview.structured_content["image_bytes"] < len((root / "demo.png").read_bytes())
            mixed = await call("io_search", {"resource": ["incident.pdf", "incident.docx", "incident.pptx",
                                                       "traffic.xlsx", "traffic.jsonl.gz"],
                                               "contains": "web", "locations": True})
            assert mixed["state"] == "done"
            assert [len(part["items"]) for part in mixed["items"]] == [2, 1, 2, 4, 4]
            excel = await call("io_query", {"resource": "incident.zip", "member": "reports/traffic.xlsx",
                                            "where": ["status >= 500", "service = web"],
                                            "select": ["request", "source_line"], "first": True})
            assert excel["items"] == [{"at": {"row": 22}, "value": {"request": 20, "source_line": 21}}]
            packed = await call("io_diff", {"resource": "left.bin", "other": "right.bin", "packed": True})
            assert packed["items"] == [{"at": {"offsets": [0, 2, 4]}, "left_b64": "YWNl", "right_b64": "MTM1"}]
            print("Verified full CSV, PDF, Office, ZIP/gzip, five-file search, packed diff and both image blocks")
        query = {"resource": "gallery.jsonl", "where": ["done = false"], "select": ["zh"],
                 "limit": 2, "max_bytes": 512, "max_tokens": 160}
        first = await call("io_query", query)
        assert first["state"] == "more"
        last = await call("io_query", dict(query, cursor=first["next"]))
        assert last["state"] == "done"
        assert [r["at"]["row"] for r in first["items"] + last["items"]] == [2, 4, 5]
        log = await call("io_read", {"resource": "build.log", "lines": "2-4", "packed": True, "compact": True})
        assert log["first_line"] == 2 and log["items"] == (root / "build.log").read_text("utf8").splitlines()[1:4]
        packed = await call("io_query", dict(query, packed=True, compact=True, limit=3, max_tokens=512))
        assert packed["state"] == "done" and packed["columns"] == ["row", "value"]
        assert packed["value_fields"] == ["zh"]
        assert packed["items"] == [[r["at"]["row"], [r["value"]["zh"]]] for r in first["items"] + last["items"]]
        short = await call("io_search", {"resource": "build.log", "contains": "ERROR",
                                         "max_scan_bytes": 64}, error=True)
        assert short["state"] == "partial" and not short["items"]
        page = await call("io_query", {"resource": "jobs.csv", "where": ["status = failed"],
                                       "select": ["job", "code"], "offsets": True, "max_tokens": 128})
        assert page["state"] == "done" and len(page["items"]) == 1
        item = page["items"][0]
        assert item["value"] == {"job": "build-cli", "code": "E0308"}
        if writable:
            start, end = item["at"]["start"], item["at"]["end"]
            copy = {"resource": "out/failed.txt", "from": "jobs.csv", "bytes": f"{start}:{end}",
                    "if_source_version": page["version"], "expect_bytes": end - start}
            receipt = await call("io_write", copy)
            assert receipt["committed"] and receipt["bytes_written"] == 380
            assert (root / "out/failed.txt").read_bytes() == (root / "jobs.csv").read_bytes()[46:426]
            duplicate = await call("io_write", copy, error=True)
            assert duplicate["error"]["code"] == "EXISTS"
            denied = await call("io_write", dict(copy, resource="blocked.txt"), error=True)
            assert denied["error"]["code"] == "ACCESS_DENIED"
            assert not (root / "blocked.txt").exists()
        print(f"MCP {client.protocol_version} verified {len(tools)} tools with write grant {writable}")


async def structured(program, root):
    env = {k: os.environ[k] for k in ("TEMP", "TMP", "TMPDIR") if k in os.environ}
    args = ["mcp", "--root", str(root), "--tools", "inspect,query,write,pipeline",
            "--write-root", "out", "--structured-only"]
    server = StdioServerParameters(command=str(program), args=args, env=env)
    async with Client(server, read_timeout_seconds=15) as client:
        listing = await client.list_tools()
        assert {t.name for t in listing.tools} == {"io_inspect", "io_query", "io_write", "io_pipeline"}

        async def call(name, options, error=False):
            reply = await client.call_tool(name, options)
            assert reply.is_error == error and not reply.content, reply
            return reply.structured_content

        assert (await call("io_inspect", {"resource": "."}))["write_root"] == "out"
        info = await call("io_inspect", {"resource": "gallery.jsonl", "fields": True})
        assert info["fields"]["/done"] == ["boolean"]
        opts = {"resource": "gallery.jsonl", "where": [{"field": "done", "op": "===", "value": False}]}
        total = await call("io_query", dict(opts, count=True))
        assert total["count"] == 3 and total["exact"]
        loc = await call("io_query", dict(opts, locations=True, compact=True))
        assert [i["at"]["row"] for i in loc["items"]] == [2, 4, 5]
        write = {"resource": "out/unfinished.jsonl", "from": opts["resource"], "where": opts["where"]}
        refusal = await call("io_write", write, error=True)
        assert not refusal["committed"] and refusal["error"]["code"] == "MATCH_COUNT"
        assert not (root / write["resource"]).exists()
        receipt = await call("io_write", dict(write, expect_matches=3))
        data = (root / opts["resource"]).read_bytes()
        ranges = [i["at"] for i in loc["items"]]
        expected = b"".join(data[r["start"]:r["end"]] for r in ranges)
        assert receipt["matches"] == 3 and receipt["bytes_written"] == len(expected)
        assert (root / write["resource"]).read_bytes() == expected
        steps = [
            {**opts, "id": "pick", "op": "query", "return": "ref"},
            {"id": "save", "op": "write", "resource": "out/evidence.jsonl", "from_ref": "pick"},
            {"id": "check", "op": "query", "resource": "out/evidence.jsonl",
             "count": True, "expect_count": "pick"},
        ]
        proof = await call("io_pipeline", {"steps": steps})
        assert proof["committed"] == ["save"] and set(proof["results"]) == {"check"}
        assert proof["results"]["check"]["count"] == 3
        assert (root / "out/evidence.jsonl").read_bytes() == expected
        # A failed check after a committed creation is visible as a tool error.
        steps[1]["resource"] = steps[2]["resource"] = "out/published.jsonl"
        steps[2]["expect_count"] = 4
        failure = await call("io_pipeline", {"steps": steps}, error=True)
        assert failure["state"] == "partial" and failure["error"]["code"] == "MATCH_COUNT"
        assert failure["failed"] == "check" and failure["committed"] == ["save"]
        assert (root / "out/published.jsonl").read_bytes() == expected
        print(f"MCP {client.protocol_version} verified disjoint exports and pipeline outcomes")


async def edits(program, root):
    args = ["mcp", "--root", str(root), "--write-root", "out", "--allow-edit",
            "--tools", "inspect,edit", "--structured-only"]
    env = {k: os.environ[k] for k in ("TEMP", "TMP", "TMPDIR") if k in os.environ}
    server = StdioServerParameters(command=str(program), args=args, env=env)
    async with Client(server, read_timeout_seconds=15) as client:
        listing = await client.list_tools()
        assert {t.name for t in listing.tools} == {"io_inspect", "io_edit"}

        async def edit(options, error=False):
            reply = await client.call_tool("io_edit", options)
            assert reply.is_error == error and not reply.content, reply
            return reply.structured_content

        original = (root / "jobs.csv").read_bytes()
        opts = {"resource": "jobs.csv", "where": ["job = build-cli"],
                "field": "status", "text": "reviewed"}
        denied = await edit(dict(opts, dry_run=True), error=True)
        assert denied["error"]["code"] == "ACCESS_DENIED"
        args = dict(opts, output="out/reviewed.csv")
        draft = await edit(dict(args, dry_run=True, show_changes=True, reuse=True, compact=True))
        hit, = draft["changes"]
        assert (hit["row"], hit["start"], hit["end"], hit["before"]) == (2, 56, 62, "failed")
        assert not (root / args["output"]).exists()
        bad = await edit(dict(args, if_plan=draft["plan"], text="other"), error=True)
        assert bad["error"]["code"] == "PLAN_CONFLICT"
        done = await edit({"resource": args["resource"], "output": args["output"],
                           "if_plan": draft["plan"], "verify": True, "reuse": True})
        assert done["verified"]
        assert done["committed"] and done["bytes_written"] == 464
        assert (root / "jobs.csv").read_bytes() == original
        assert (root / args["output"]).read_bytes() == original[:56] + b"reviewed" + original[62:]
        print(f"MCP {client.protocol_version} verified scoped edits, plan conflict and saved CSV")


async def concurrent_reads(program, root):
    env = {k: os.environ[k] for k in ("TEMP", "TMP", "TMPDIR") if k in os.environ}
    server = StdioServerParameters(command=str(program), env=env, args=[
        "mcp", "--root", str(root), "--parallel-reads", "--tools", "inspect,read,search"])
    async with Client(server, read_timeout_seconds=15) as client:
        assert {t.name for t in (await client.list_tools()).tools} == {"io_read", "io_inspect", "io_search"}
        for _ in range(4):
            scan, read, meta = await asyncio.gather(
                client.call_tool("io_search", {"resource": "build.log", "contains": "ERROR", "count": True}),
                client.call_tool("io_read", {"resource": "jobs.csv", "full": True}),
                client.call_tool("io_inspect", {"resource": "jobs.csv"}))
            for result in (scan, read, meta):
                assert not result.is_error
                assert json.loads(result.content[0].text) == result.structured_content
            assert scan.structured_content["count"] == 1
            assert read.structured_content["text"].encode() == (root / "jobs.csv").read_bytes()
            assert meta.structured_content["version"] == read.structured_content["version"]
        print(f"MCP {client.protocol_version} verified concurrent read-only calls")


async def main(binary):
    with tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR")) as temp:
        root = Path(temp).resolve()
        shutil.copyfile(EXAMPLES.parent / "examples/brand/spanpaw-cover.png", root / "demo.png")
        (root / "left.bin").write_bytes(b"abcde")
        (root / "right.bin").write_bytes(b"1b3d5")
        for filename in ["jobs.csv", "build.log", "gallery.jsonl", "incident.pdf", "incident.docx",
                         "incident.zip", "traffic.xlsx", "incident.pptx", "traffic.jsonl.gz"]:
            shutil.copyfile(EXAMPLES / filename, root / filename)
        (root / "out").mkdir()
        await exercise(binary, root, False)
        await concurrent_reads(binary, root)
        await exercise(binary, root, True)
        await structured(binary, root)
        await edits(binary, root)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    if not __debug__:
        parser.error("Run with Python assertions enabled")
    asyncio.run(main(args.binary.resolve(strict=True)))
