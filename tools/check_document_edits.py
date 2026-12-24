"""Verify native writes using packaged samples and disposable files.

The default check needs only Python 3.10+. Pass --independent to additionally
open results with python-docx, openpyxl, python-pptx, pypdf, pypdfium2 and Pillow.
Neither mode starts Office, touches original examples or requires a network.
"""
import argparse
import gzip
import json
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "examples"


def require(ok, reason):
    if not ok:
        raise AssertionError(reason)


def part(path, name):
    with ZipFile(path) as archive:
        return archive.read(name)


def unchanged_members(original, result, allowed):
    with ZipFile(original) as before, ZipFile(result) as after:
        require(after.testzip() is None, "Bad output ZIP CRC")
        require(before.namelist() == after.namelist(), "Part order or names changed")
        changed = {name for name in before.namelist() if before.read(name) != after.read(name)}
        require(changed == set(allowed), f"Unexpected changed parts {changed}")
        for key in changed:
            ET.fromstring(after.read(key))
        return len(before.namelist()) - len(changed)


def verify(exe, work):
    counters = {"cli_calls": 0, "unchanged_office_parts": 0, "preview_bytes": {}}

    def cli(*args, error=None):
        result = subprocess.run([exe, *args], cwd=work, capture_output=True, timeout=45)
        counters["cli_calls"] += 1
        data = json.loads(result.stdout)
        if error:
            require(result.returncode and data["error"]["code"] == error
                    and data.get("committed") is False, f"Expected {error}")
        else:
            require(result.returncode == 0 and data.get("state") == "done",
                    f"{args[0]} failed {data.get('error')}")
        return data, len(result.stdout)

    def apply(name, output, *args):
        src = work / name
        before = src.read_bytes()
        base = ("edit", name, *args, "--output", output)
        plan, size = cli(*base, "--dry-run")
        counters["preview_bytes"][output] = size
        require(not plan["committed"] and not (work / output).exists(), "Preview created output")
        require("before" not in plan["changes"][0], "Unrequested snippet")
        saved, _ = cli(*base, "--if-plan", plan["plan"], "--verify")
        require(saved["verified"], "Result was not read back")
        require(saved["committed"] and saved["bytes_written"] == (work / output).stat().st_size,
                "Wrong output size")
        require(src.read_bytes() == before, "Source modified")
        return saved

    for filename in ["incident.docx", "incident.pdf", "incident.pptx", "traffic.xlsx",
                     "incident.zip", "traffic.jsonl.gz"]:
        (work / filename).write_bytes((EXAMPLES / filename).read_bytes())

    for ext, key, n, old, new, entries in [
        ("docx", "paragraphs", "14", "web", "前台", ["word/document.xml"]),
        ("pptx", "slides", "2", "web", "前台", ["ppt/slides/slide2.xml"]),
        ("pdf", "pages", "1", "OVERVIEW", "REVIEWED", []),
    ]:
        src, dest = f"incident.{ext}", f"review.{ext}"
        apply(src, dest, "--" + key, n, "--old", old, "--new", new)
        data, _ = cli("read", dest, "--" + key, n)
        require(new in data["items"][0]["value"], f"{ext} readback differs")
        if entries:
            counters["unchanged_office_parts"] += unchanged_members(
                work / src, work / dest, entries)

    edit = ("--sheet", "Requests", "--cells", "C22", "--json", "200")
    saved = apply("traffic.xlsx", "review.xlsx", *edit)
    require(saved["recalculation_required"] and saved["formula_cells"] == 9,
            "Cross-sheet formulas were not invalidated")
    counters["unchanged_office_parts"] += unchanged_members(
        work / "traffic.xlsx", work / "review.xlsx",
        ["xl/workbook.xml", "xl/worksheets/sheet1.xml", "xl/worksheets/sheet2.xml"])
    sheet = "xl/worksheets/sheet2.xml"
    old = ET.fromstring(part(work / "traffic.xlsx", sheet))
    new = ET.fromstring(part(work / "review.xlsx", sheet))
    require([f.text for f in old.iterfind(".//{*}f")] == [f.text for f in new.iterfind(".//{*}f")],
            "Formula text changed")
    require(not any(c.find("{*}f") is not None and c.find("{*}v") is not None
                    for c in new.iterfind(".//{*}c")), "Stale cached value")
    cli("edit", "traffic.xlsx", "--sheet", "Services", "--cells", "B2",
        "--json", "10", "--output", "blocked.xlsx", error="UNSUPPORTED")
    require(not (work / "blocked.xlsx").exists(), "A rejected edit created output")
    member = "reports/traffic.xlsx"
    apply("incident.zip", "review.zip", "--member", member, *edit)
    with ZipFile(work / "incident.zip") as a, ZipFile(work / "review.zip") as b:
        require(a.namelist() == b.namelist() and b.testzip() is None, "ZIP mismatch")
        require(all(a.read(k) == b.read(k) for k in a.namelist() if k != member),
                "Unselected member changed")
        require(b.read(member) == (work / "review.xlsx").read_bytes(), "Nested edit mismatch")

    apply("traffic.jsonl.gz", "review.jsonl.gz", "--where", "request === 20",
          "--path", "/http/status", "--json", "200")
    raw = gzip.decompress((work / "traffic.jsonl.gz").read_bytes())
    after = gzip.decompress((work / "review.jsonl.gz").read_bytes())
    lines = raw.splitlines(keepends=True)
    lines[20] = lines[20].replace(b"503", b"200", 1)
    require(b"".join(lines) == after, "Unrelated gzip payload changed")

    for ext in ["docx", "pptx", "pdf"]:
        target = f"new.{ext}"
        created, _ = cli("write", target, "--text", "交付清单\n状态 503")
        old_bytes = (work / target).read_bytes()
        backup = f"before.{ext}"
        saved, _ = cli("edit", target, "--old", "503", "--new", "200",
                       "--backup", backup, "--if-version", created["version"])
        require((work / backup).read_bytes() == old_bytes, "Backup differs")
        cli("write", target, "--mode", "append", "--text", "完成",
            "--if-version", saved["version"])
        data, _ = cli("read", target)
        text = "\n".join(item["value"] for item in data["items"])
        require("交付清单" in text and "200" in text and "完成" in text and "503" not in text,
                f"{ext} create/edit/append failed")

    cli("write", "new.xlsx", "--sheet", "清单", "--json", '[["001","=1+1",true,123.5]]')
    cli("write", "tile.png", "--json", '{"size":[10,8],"background":"#245593"}')
    cli("edit", "tile.png", "--output", "crop.webp", "--json",
        '{"crop":[1,2,6,4],"rotate":90,"rects":[[0,1,2,2,"#ff0033"]]}')
    tile, _ = cli("inspect", "crop.webp")
    require((tile["width"], tile["height"]) == (4, 6), "Image dimensions differ")
    return counters


def independent(work):
    from docx import Document
    from openpyxl import load_workbook
    from PIL import Image
    from pptx import Presentation
    from pypdf import PdfReader
    import pypdfium2 as pdfium

    doc = Document(work / "review.docx")
    require(any(c.text == "前台" for t in doc.tables for row in t.rows for c in row.cells),
            "Word table mismatch")
    require([p.text for p in Document(work / "new.docx").paragraphs]
            == ["交付清单", "状态 200", "完成"], "Word append mismatch")
    deck = Presentation(work / "review.pptx")
    require(any(cell.text == "前台" for shape in deck.slides[1].shapes if shape.has_table
                for cell in shape.table.iter_cells()), "Slide table mismatch")
    require(Presentation(work / "new.pptx").slides[1].shapes[0].text == "完成",
            "Appended slide mismatch")
    sheet = load_workbook(work / "new.xlsx").active
    require(sheet.title == "清单" and sheet["B1"].data_type == "s" and
            [cell.value for cell in sheet[1]] == ["001", "=1+1", True, 123.5],
            "A literal became a formula or changed type")
    book = load_workbook(work / "review.xlsx")
    require(book["Requests"]["C22"].value == 200 and book["Services"]["C2"].data_type == "f",
            "Formula or cell mismatch")
    require(load_workbook(work / "review.xlsx", data_only=True)["Services"]["C2"].value is None,
            "Stale Excel cache")
    for stem, text in [("new", "交付清单"), ("review", "REVIEWED")]:
        path = work / (stem + ".pdf")
        require(text in PdfReader(str(path), strict=True).pages[0].extract_text(),
                "PDF text differs in pypdf")
        with pdfium.PdfDocument(path.read_bytes()) as pdf:
            require(text in pdf[0].get_textpage().get_text_bounded(), "PDF text differs in PDFium")
            if stem == "review":
                with pdfium.PdfDocument((EXAMPLES / "incident.pdf").read_bytes()) as original:
                    def raster(f):
                        return f[1].render(scale=1).to_pil().tobytes()
                    require(raster(pdf) == raster(original), "Unselected PDF page looks different")
    with Image.open(work / "crop.webp") as tile:
        rgb = tile.convert("RGB")
        require(rgb.getpixel((0, 1)) == (255, 0, 51) and rgb.getpixel((3, 5)) == (36, 85, 147),
                "WebP pixels differ")
    return ["python-docx", "python-pptx", "openpyxl", "pypdf", "PDFium", "Pillow"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--independent", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="spanpaw-native-", dir=args.temp_dir) as folder:
        work = Path(folder).resolve()
        counters = verify(args.executable.resolve(strict=True), work)
        if args.independent:
            counters["independent"] = independent(work)
    print(json.dumps(counters, sort_keys=True))


if __name__ == "__main__":
    main()
