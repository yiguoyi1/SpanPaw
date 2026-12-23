"""Replay the six README examples and check when a plausible answer is wrong.

Uses only bundled, synthetic inputs. Writes stay in a private temporary folder.
Optional flags add independent token counts, a jq comparison or local OCR.
The report omits cursors, absolute paths, raw file versions and document text.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from check_workflow import check

ROOT = Path(__file__).resolve().parents[1]
META = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}}


def command(exe, cwd, *args, status=0, stdin=None):
    result = subprocess.run([exe, *args], cwd=cwd, input=stdin, capture_output=True, timeout=90)
    check(result.returncode == status and not result.stderr, f"Unexpected result in {args[0]}")
    return result.stdout


def cli(exe, cwd, *args, status=0):
    return json.loads(command(exe, cwd, *args, status=status))


def positions(exe):
    def item(*args):
        return cli(exe, ROOT, "read", *args, "--compact")["items"][0]

    first = item("examples/brand", "--limit", "2")
    head = item("examples/diagnostic.bin", "--bytes", "0:8")
    line = item("examples/build.log", "--lines", "4-4")
    row = item("examples/traffic.jsonl", "--rows", "21")
    node = item("examples/settings.json", "--path", "/paths/reports~1daily")
    raw = base64.b64decode(head["data_b64"], validate=True)
    check(raw == (ROOT / "examples/diagnostic.bin").read_bytes()[:8], "Header mismatch")
    check("E0308" in line["value"] and "src/report.rs:27" in line["value"]
          and line["at"]["line"] == 4, "Unexpected error line")
    check(first["name"] == "spanpaw-cover.png" and row["value"]["request"] == 20
          and row["value"]["http"]["status"] == 503 and node["value"] == "artifacts", "Wrong source location")
    return {"entry": first["name"], "header_hex": raw.hex(), "line": line["at"]["line"],
            "row": row["at"]["row"], "request": row["value"]["request"], "pointer": node["value"]}


def budgets(exe, enc):
    sizes = {}
    for field in ("zh", "en"):
        args = ["query", "examples/gallery.jsonl", "--where", "done = false", "--select", field,
                "--limit", "2", "--max-bytes", "512", "--max-tokens", "160"]
        data = (ROOT / "examples/gallery.jsonl").read_bytes().splitlines()
        seen, pages, extra = [], [], []
        for state in ("more", "done"):
            raw = command(exe, ROOT, *args, *extra)
            r = json.loads(raw)
            check(r["state"] == state and len(raw) <= 512, "Budget, state or cursor changed")
            n = len(enc.encode_ordinary(raw.decode())) if enc else None
            check(n is None or n <= 160, "Token limit exceeded")
            for item in r["items"]:
                index = item["at"]["row"]
                check(item["value"] == {field: json.loads(data[index-1])[field]}, "Field mismatch")
                seen.append(index)
            pages.append({"bytes": len(raw), "tokens": n})
            extra = ["--cursor", r["next"]]
        check(seen == [2, 4, 5], "Lost or duplicate gallery tasks")
        sizes[field] = pages
    return sizes


def reply_caps(exe, enc):
    """Measure the effect of each cap without imposing a per-page row limit."""
    base = ["read", "examples/traffic.jsonl", "--rows", "1-6"]
    reference = cli(exe, ROOT, *base)["items"]
    check([x["at"]["row"] for x in reference] == list(range(1, 7)), "Unexpected input records")
    runs = {}
    for name, caps in [("default", []), ("bytes", ["--max-bytes", "512"]),
                       ("both", ["--max-bytes", "512", "--max-tokens", "130"])]:
        pages, items, cursor = [], [], []
        for _ in range(6):
            raw = command(exe, ROOT, *base, *caps, *cursor)
            reply = json.loads(raw)
            n = len(enc.encode_ordinary(raw.decode())) if enc else None
            check(reply["items"] and (not caps or len(raw) <= 512), "Empty or oversize page")
            check(n is None or name != "both" or n <= 130, "Token cap violated")
            pages.append({"rows": len(reply["items"]), "bytes": len(raw), "tokens": n})
            items.extend(reply["items"])
            if reply["state"] == "done":
                break
            check(reply["state"] == "more" and reply["next"], "Missing next page")
            cursor = ["--cursor", reply["next"]]
        check(items == reference and reply["state"] == "done", "Reply cap changed selected data")
        runs[name] = pages
    return runs


def fragments(exe):
    args = ["read", "examples/jobs.csv", "--rows", "2", "--offsets"]
    reference, = cli(exe, ROOT, *args)["items"]
    assembled, pages, cursor = bytearray(), [], []
    version = None
    for _ in range(10):
        raw = command(exe, ROOT, *args, "--max-bytes", "512", *cursor)
        r = json.loads(raw)
        f = r["fragment"]
        version = version or r["version"]
        check(r["version"] == version and len(raw) <= 512 and f["offset"] == len(assembled)
              and f["at"] == reference["at"],
              "Fragment gap or changed version")
        pages.append({"offset": f["offset"], "wire_bytes": len(raw)})
        assembled.extend(base64.b64decode(f["data_b64"], validate=True))
        if f["last"]:
            check(r["state"] == "done", "Final page incomplete")
            break
        check(r["state"] == "more" and r["next"], "Missing continuation")
        cursor = ["--cursor", r["next"]]
    else:
        raise ValueError("Missing final fragment")
    check(json.loads(assembled) == reference, "Fragments changed the selected item")
    at = reference["at"]
    return {"pages": pages, "item_bytes": len(assembled), "original_bytes": at["end"] - at["start"]}


def original(exe, tmp, jq):
    original = (ROOT / "examples/settings.json").read_bytes()
    (tmp / "settings.json").write_bytes(original)
    r = cli(exe, tmp, "write", "server-copy.json", "--from", "settings.json", "--path", "/targets/1")
    saved = (tmp / "server-copy.json").read_bytes()
    at = r["at"]
    check(r["committed"] and saved == original[at["start"]:at["end"]], "Changed node bytes")
    compact = json.dumps(json.loads(original)["targets"][1], separators=(",", ":")).encode()
    if jq:
        other = command(jq, tmp, "-bcj", ".targets[1]", "settings.json")
        check(other == compact, "jq produced a different representation")
    check(json.loads(saved) == json.loads(compact) and saved != compact, "Expected equal JSON values")
    return {"at": at, "original_bytes": len(saved), "compact_bytes": len(compact),
            "source_and_copy_sha256": hashlib.sha256(saved).hexdigest(),
            "compact_sha256": hashlib.sha256(compact).hexdigest()}


def live_pipe(exe, tmp):
    with subprocess.Popen([exe, "query", "-", "--as", "jsonl", "--where", "ok = false",
                           "--select", "id", "--first"], cwd=tmp, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        try:
            proc.stdin.write(b'{"id":"001","ok":true}\n{"id":"002","ok":false}\n')
            proc.stdin.flush()
            # The reply is tiny. Waiting for exit before closing the writer makes
            # a reader that requires EOF fail this test.
            check(proc.wait(timeout=12) == 0 and not proc.stdin.closed, "Waited for EOF")
            r = json.loads(proc.stdout.read())
            check(not proc.stderr.read() and r["first"] and r["items"][0]["value"] == {"id": "002"},
                  "Wrong first hit")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
    # Downstream file readers receive raw bytes. The supervisor gets a receipt.
    output = subprocess.run([exe, "write", "-", "--from", "examples/build.log",
                             "--lines", "4-4", "--receipt"],
                            cwd=ROOT, capture_output=True, timeout=20, check=True)
    receipt = json.loads(output.stderr)
    check(output.stdout == (ROOT / "examples/build.log").read_bytes().splitlines(True)[3]
          and receipt["state"] == "done" and receipt["bytes_written"] == len(output.stdout) == 66,
          "Stream data and receipt were not separated")
    return {"returned_before_eof": True, "id": "002", "stdout_bytes": len(output.stdout),
            "stderr_receipt": True}


def permissions(exe, tmp):
    shutil.copyfile(ROOT / "examples/jobs.csv", tmp / "jobs.csv")
    (tmp / "out").mkdir()

    def frames(args, calls):
        wire = b"".join((json.dumps({"id": i, "method": op, "jsonrpc": "2.0",
                                     "params": {"_meta": META, **params}}) + "\n").encode()
                        for i, (op, params) in enumerate(calls, 1))
        answers = [json.loads(s) for s in command(exe, tmp, "mcp", "--root", ".", *args,
                                                   stdin=wire).splitlines()]
        check([a["id"] for a in answers] == list(range(1, len(calls)+1)), "Missing MCP response")
        return [a["result"] for a in answers]

    listing, = frames([], [("tools/list", {})])
    check("io_write" not in {t["name"] for t in listing["tools"]}, "Default write tool exposed")

    def save(name):
        return "tools/call", {"name": "io_write", "arguments": {
            "resource": name, "from": "jobs.csv", "where": ["status = failed"],
            "report_fields": ["job", "code"]}}

    out = "out/failed.txt"
    first, again, outside = frames(["--write-root", "out"], [save(out), save(out), save("blocked.txt")])
    check(first["structuredContent"]["committed"] and (tmp / out).read_bytes() ==
          (ROOT / "examples/failed.txt").read_bytes(), "Authorized copy differs")
    for result, code in [(again, "EXISTS"), (outside, "ACCESS_DENIED")]:
        check(result["isError"] and result["structuredContent"]["error"]["code"] == code,
              "Incorrect write scope")
    check(not (tmp / "blocked.txt").exists(), "Write escaped its grant")
    return {"default_read_only": True, "bytes": (tmp / out).stat().st_size,
            "duplicate": "EXISTS", "outside": "ACCESS_DENIED"}


def moving_record(exe, tmp):
    """An equally long and well-formed replacement defeats a length-only check."""
    source = tmp / "events.jsonl"
    before = (ROOT / "examples/traffic.jsonl").read_bytes()
    source.write_bytes(before)
    page = cli(exe, tmp, "query", source.name, "--where", "service = web", "--select", "request",
               "--offsets", "--limit", "1", "--compact", "--save-next", "page.spanpaw")
    hit, = page["items"]
    at, version = hit["at"], page["version"]
    start, end = at["start"], at["end"]
    expected = before[start:end]
    substitute = expected.replace(b'"request":20,', b'"request":99,').replace(b"503", b"200")
    check(hit["value"]["request"] == 20 and len(expected) == len(substitute)
          and json.loads(substitute)["request"] == 99, "Fixture mismatch")
    source.write_bytes(before[:start] + substitute + before[start:])
    args = ["--from", source.name, "--bytes", f"{start}:{end}", "--expect-bytes", str(end-start)]
    without = cli(exe, tmp, "write", "by-size.jsonl", *args)
    copied = (tmp / "by-size.jsonl").read_bytes()
    check(without["committed"] and copied == substitute, "Length-only control did not match")
    stale = cli(exe, tmp, "next", "page.spanpaw", status=4)
    guarded = cli(exe, tmp, "write", "protected.jsonl", *args, "--if-source-version=" + version, status=4)
    check(stale["error"]["code"] == "STALE_CURSOR" and guarded["error"]["code"] == "VERSION_CONFLICT"
          and not guarded["committed"] and not (tmp / "protected.jsonl").exists(), "Stale data accepted")
    fresh = cli(exe, tmp, "write", "recovered.jsonl", "--from", source.name,
                "--where", "request = 20", "--report-fields", "request")
    check(fresh["value"] == hit["value"] and fresh["matches"] == 1 and fresh["committed"]
          and fresh["at"]["row"] == at["row"] + 1
          and (tmp / "recovered.jsonl").read_bytes() == expected, "Recovery changed the record")
    return {"before": at, "after": fresh["at"], "bytes": len(expected),
            "length_only_request": json.loads(copied)["request"],
            "bookmark": stale["error"]["code"], "guard": guarded["error"]["code"],
            "wrong_file_created_by_guard": False, "recovered_request": fresh["value"]["request"]}


def incomplete(exe):
    args = ["query", "examples/traffic.jsonl", "--pointers", "--where", "/http/status >= 500",
            "--count-by", "service", "--compact"]
    partial = cli(exe, ROOT, *args, "--max-scan-bytes", "1024", status=5)
    full = cli(exe, ROOT, *args)
    check(partial["state"] == "partial" and not partial["exact"] and partial["count"] == 5,
          "Unfinished count reported as exact")
    check(full["state"] == "done" and full["exact"] and full["count"] == 6, "Final count mismatch")
    check(not any(x["value"] == "web" for x in partial["items"])
          and {"value": "web", "count": 1} in full["items"], "Expected a late service")
    return [{k: item[k] for k in ("state", "exact", "count", "items")} for item in (partial, full)]


def batch(exe, tmp):
    # Do not rely on a particular name being absent in the user's checkout.
    shutil.copyfile(ROOT / "examples/build.log", tmp / "build.log")
    result = cli(exe, tmp, "search", "build.log", "no-such-file.txt", "--contains", "ERROR",
                 "--locations", "--compact", status=5)
    good, bad = result["items"]
    hit, = good["items"]
    check(result["state"] == "partial" and good["state"] == "done" and hit["at"]["line"] == 4
          and bad["state"] == "error" and bad["error"]["code"] == "NOT_FOUND",
          "Failed search hid a result or reported a complete batch")
    return {"state": result["state"], "hit": hit["at"], "failed": bad["error"]["code"]}


def encoding(exe, tmp):
    record = '002,failed,"前半行\r\n第二行：注意 ""引号"""\r\n'
    shutil.copyfile(ROOT / "examples/windows-jobs.csv", tmp / "source.csv")
    loc = cli(exe, tmp, "write", "part.csv", "--from", "source.csv", "--where", "status = failed",
              "--report-fields", "id,status")
    raw = (tmp / "part.csv").read_bytes()
    codec = loc["source"]["encoding"]
    check(raw == record.encode("utf-16-le") and codec == "utf-16le", "Encoding mismatch")
    row, = cli(exe, tmp, "read", "part.csv", "--encoding", codec, "--no-header")["items"]
    check(row["value"] == {"col1": "002", "col2": "failed", "col3": '前半行\r\n第二行：注意 "引号"'},
          "Failed to reopen a headerless, BOM-less record")
    return {"at": loc["at"], "encoding": codec, "bytes": len(raw), "id": row["value"]["col1"]}


def worksheet_scope(exe):
    file = "examples/traffic.xlsx"
    args = ["--contains", "error_rate", "--locations", "--compact"]
    first = cli(exe, ROOT, "search", file, *args)
    listing = cli(exe, ROOT, "read", file, "--view", "sheets", "--compact")
    names = [item["value"] for item in listing["items"]]
    check(listing["state"] == "done" and names == ["Requests", "Services"], "Unexpected sheets")
    check(first["state"] == "done" and first["sheet"] == names[0] and not first["items"]
          and first["sheets_not_scanned"] == 1, "Empty first sheet result must identify its scope")
    other = cli(exe, ROOT, "search", file, "--sheet", names[1], *args)
    hit, = other["items"]
    check(other["state"] == "done" and other["sheet"] == names[1] and hit["at"]["row"] == 1
          and other["sheets_not_scanned"] == 1, "Missing match on the other sheet")
    return {"default_sheet": first["sheet"], "sheets_not_scanned": first["sheets_not_scanned"],
            "match_sheet": other["sheet"], "row": hit["at"]["row"]}


def damaged_record(exe, tmp):
    source = b'{"id":1}\n{broken\n{"id":3}\n'
    result = json.loads(command(exe, tmp, "query", "-", "--as", "jsonl", "--rows", "3", "--compact",
                                status=3, stdin=source))
    check(result["state"] == "error" and result["error"]["code"] == "INVALID_DATA"
          and "row 2" in result["error"]["message"], "Malformed record was silently skipped")
    raw = json.loads(command(exe, tmp, "read", "-", "--as", "jsonl", "--lines", "3", "--compact",
                             stdin=source))
    item, = raw["items"]
    check(raw["state"] == "done" and item["at"]["line"] == 3 and item["value"] == '{"id":3}',
          "Expected the literal third line")
    return {"query_error": result["error"]["code"], "malformed_row": 2, "raw_line": item["at"]["line"]}


def scan(exe, ocr):
    file = "examples/scanned-tickets.pdf"
    result = cli(exe, ROOT, "search", file, "--contains", "73122", "--locations", "--compact")
    empty, = cli(exe, ROOT, "read", file, "--pages", "2")["items"]
    check(empty["no_text"] and result["text_only"] and not result["items"] and result["state"] == "done"
          and result["pages_without_text"] == result["page_count"] == 3, "Unexpected PDF layer")
    if ocr:
        reply = cli(exe, ROOT, "read", file, "--ocr", "--pages", "1-3")
        hits = [x["at"]["page"] for x in reply["items"] if "73122" in "".join(x["value"].split())]
        check(reply["ocr"] and reply["state"] == "done" and hits == [2], "Check OCR against page 2")
        return {"engine": reply["engine"], "ticket": 73122, "pages": hits}
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--tokens", action="store_true", help="Count complete output with tiktoken")
    parser.add_argument("--jq", help="Check compact JSON against this jq executable")
    parser.add_argument("--ocr", action="store_true", help="Requires a configured local OCR engine")
    options = parser.parse_args()
    exe = options.executable.resolve(strict=True)
    enc = None
    if options.tokens:
        import tiktoken
        enc = tiktoken.get_encoding("o200k_base")
    jq = None
    if options.jq:
        jq = shutil.which(options.jq)
        check(jq is not None, "Cannot locate jq")
        jq = Path(jq).resolve(strict=True)
    with tempfile.TemporaryDirectory(dir=options.temp_dir, prefix="spanpaw-examples-") as folder:
        tmp = Path(folder).resolve()
        page_sizes = budgets(exe, enc)
        capped = reply_caps(exe, enc)
        ocr = scan(exe, options.ocr)
        facts = {"positions": positions(exe), "gallery_rows": [2, 4, 5], "fragments": fragments(exe),
                 "node_copy": original(exe, tmp, jq), "pipe": live_pipe(exe, tmp),
                 "permissions": permissions(exe, tmp), "changed_source": moving_record(exe, tmp),
                 "counts": incomplete(exe), "batch": batch(exe, tmp), "utf16": encoding(exe, tmp),
                 "worksheet_scope": worksheet_scope(exe), "damaged_jsonl": damaged_record(exe, tmp),
                 "scan": {"text_matches": 0, "pages_without_text": 3}}
    print(json.dumps({"version": subprocess.check_output([exe, "--version"]).decode().strip(),
                      "verified": facts, "gallery_pages": page_sizes, "budget_pages": capped,
                      "tokenizer": enc.name if enc else None, "ocr": ocr,
                      "jq": subprocess.check_output([jq, "--version"]).decode().strip() if jq else None},
                     indent=2))


if __name__ == "__main__":
    main()
