"""Check vision delivery, optional local OCR and scan pagination.

Requires Pillow, reportlab and pypdf. For OCR use --ocr windows or
--ocr tesseract. Configure the language and backend in the server
environment. Supply --cjk-font for an additional mixed-script check.
"""
import argparse
import base64
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import Image, ImageDraw, ImageFont
from pypdf import PdfReader, PdfWriter
from reportlab.lib.utils import ImageReader
from reportlab.pdfgen import canvas


META = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}}


def fixtures(root, args):
    source = Image.new("RGB", (1800, 900), "#f4f6fa")
    draw = ImageDraw.Draw(source)
    for i in range(44):
        draw.rectangle((24 + i * 39, 16 + i * 16, 52 + i * 39, 820),
                       fill=(40 + i, 120, 220 - i))
    exif = Image.Exif()
    exif[270] = "fixture-only-private-metadata"
    source.save(root / "photo.jpg", exif=exif, quality=93)
    if not args.ocr:
        return
    latin = ImageFont.truetype(str(args.font), 66) if args.font else ImageFont.load_default(size=66)
    cjk = ImageFont.truetype(str(args.cjk_font), 60) if args.cjk_font else None
    scan = root / "扫描 测试.pdf"
    pdf = canvas.Canvas(str(scan), pagesize=(750, 270), invariant=True)
    for i in range(1, 4):
        page = Image.new("RGB", (1500, 540), "white")
        draw = ImageDraw.Draw(page)
        if i < 3:
            if cjk:
                draw.text((80, 50), "服务报告   故障记录", font=cjk, fill="black")
            draw.text((80, 190), f"REQUEST  {19 + i}     STATUS  503", font=latin, fill="black")
            draw.text((80, 328), f"ORDER  {73120 + i}", font=latin, fill="black")
        page.save(root / f"scan{i}.png", dpi=(150, 150))
        page.save(root / f"scan{i}.jpg", quality=92)
        pdf.drawImage(ImageReader(page), 0, 0, 750, 270)
        pdf.showPage()
    pdf.save()
    reader = PdfReader(scan)
    assert not any(p.extract_text().strip() for p in reader.pages)
    if args.long_scan:
        # Reuse known image-only pages. The last window crosses page eight.
        writer = PdfWriter()
        for i in (0, 1, 2, 2, 2, 2, 2, 0, 1, 2):
            writer.add_page(reader.pages[i])
        writer.write(root / "long-scan.pdf")


def exercise(root, args):
    def cli(*argv):
        data = subprocess.check_output([args.exe, *argv], cwd=root, timeout=90)
        return json.loads(data)

    def verify_text(item, number):
        text = "".join(item["value"].split())
        assert str(number) in text and "503" in text, text[:180]
        if args.cjk_font:
            for phrase in ("服务报告","故障记录"):
                raw = item["value"] if args.ocr == "windows" else text
                assert phrase in raw, raw[:180]

    def verify_engine(reply):
        assert reply["ocr"] and reply["text_only"] and reply["engine"] == args.ocr
        assert reply["language"]
        return reply

    def preview(raw):
        with Image.open(io.BytesIO(raw)) as image:
            image.load()
            assert image.size == (360, 180)
            assert not image.getexif()
        assert b"fixture-only-private-metadata" not in raw
        return hashlib.sha256(raw).hexdigest()

    fixtures(root, args)
    photo = (root / "photo.jpg").read_bytes()
    raw = cli("read", "photo.jpg", "--view", "image")
    assert base64.b64decode(raw["data_b64"], validate=True) == photo
    thumb = cli("read", "photo.jpg", "--max-edge", "360")
    thumb_bytes = base64.b64decode(thumb["data_b64"], validate=True)
    expected = preview(thumb_bytes)
    assert thumb["preview"] and thumb["source_width"] == 1800 and len(thumb_bytes) < len(photo)
    verified = {"original_bytes": len(photo), "preview_bytes": len(thumb_bytes),
                "preview": [360, 180], "exif_removed": True, "exact_original": True}
    if args.ocr:
        for i, ext in enumerate(("png", "jpg"), 1):
            got = verify_engine(cli("read", f"scan{i}.{ext}", "--ocr"))
            verify_text(got["items"][0], 73120 + i)
        pdf = "扫描 测试.pdf"
        plain = cli("read", pdf, "--pages", "2")
        assert "ocr" not in plain and plain["items"][0]["no_text"]
        cli_ocr = verify_engine(cli("read", pdf, "--pages", "2-3", "--ocr"))
        verify_text(cli_ocr["items"][0], 73122)
        assert cli_ocr["items"][1]["no_text"] and cli_ocr["items"][1]["at"]["page"] == 3
        verified.update(engine=got["engine"], language=got["language"], blank_page=3,
                        numbers=[73121, 73122], no_implicit_ocr=True, mixed_script=bool(args.cjk_font))

    with subprocess.Popen([args.exe, "mcp", "--root", "."], cwd=root, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as proc:
        seq = 0

        def mcp(**options):
            nonlocal seq
            seq += 1
            msg = {"jsonrpc": "2.0", "id": seq, "method": "tools/call",
                   "params": {"_meta": META, "name": "io_read", "arguments": options}}
            proc.stdin.write((json.dumps(msg) + "\n").encode())
            proc.stdin.flush()
            result = json.loads(proc.stdout.readline())["result"]
            assert not result["isError"], str(result)[:260]
            return result

        image = mcp(resource="photo.jpg", max_edge=360)
        blocks = [b for b in image["content"] if b["type"] == "image"]
        assert len(blocks) == 1 and blocks[0]["mimeType"] == "image/jpeg"
        assert preview(base64.b64decode(blocks[0]["data"], validate=True)) == expected
        assert "data_b64" not in image["structuredContent"]
        verified["native_image_blocks"] = len(blocks)
        if args.ocr:
            options = dict(resource=pdf, pages="1-3", ocr=True)
            start = time.perf_counter()
            reply = verify_engine(mcp(**options)["structuredContent"])
            verified["mcp_three_pages_ms"] = round((time.perf_counter() - start) * 1000, 3)
            for i in (1, 2):
                verify_text(reply["items"][i - 1], 73120 + i)
            assert reply["items"][2]["no_text"]
            assert reply["items"][1:] == cli_ocr["items"]
            start = time.perf_counter()
            items = []
            options["limit"] = 1
            for i in range(1, 4):
                part = verify_engine(mcp(**options)["structuredContent"])
                assert len(part["items"]) == 1 and part["items"][0]["at"]["page"] == i
                items.extend(part["items"])
                if i < 3:
                    assert part["state"] == "more"
                    options["cursor"] = part["next"]
                else:
                    assert part["state"] == "done"
            assert items == reply["items"]
            verified["mcp_three_cursor_calls_ms"] = round((time.perf_counter() - start) * 1000, 3)
            verified["pages_roundtrip"] = [1, 2, 3]
            if args.long_scan:
                request = {"resource": "long-scan.pdf", "ocr": True, "limit": 50}
                first = verify_engine(mcp(**request)["structuredContent"])
                assert first["state"] == "more" and first["page_count"] == 10
                assert len(first["items"]) == 8
                verify_text(first["items"][-1], 73121)
                last = verify_engine(mcp(**request, cursor=first["next"])["structuredContent"])
                assert last["state"] == "done" and len(last["items"]) == 2
                verify_text(last["items"][0], 73122)
                assert last["items"][1]["no_text"]
                seen = [p["at"]["page"] for p in first["items"] + last["items"]]
                assert seen == list(range(1, 11))
                verified["long_scan_pages"] = seen
                verified["long_scan_calls"] = 2
        proc.stdin.close()
        assert proc.wait(timeout=15) == 0
    return verified


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--ocr", choices=("windows", "tesseract"))
    parser.add_argument("--long-scan", action="store_true", help="Also verify OCR continuation beyond page 8")
    parser.add_argument("--font", type=Path)
    parser.add_argument("--cjk-font", type=Path)
    options = parser.parse_args()
    options.exe = options.exe.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="spanpaw-vision-", dir=options.temp_dir) as directory:
        print(json.dumps(exercise(Path(directory), options), ensure_ascii=False, indent=2))
