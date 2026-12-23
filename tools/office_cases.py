"""Optional XLSX/PPTX cases for compare_documents.py, with independent readers.

The generated OOXML fixture exists only in the benchmark's temporary directory.
No workbook in the repository is rewritten. Use --office to enable these cases.
"""
from collections import Counter
from contextlib import closing
from pathlib import Path
import posixpath
import shutil
import xml.etree.ElementTree as ET
import zipfile

import openpyxl
import pypdf

S = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PKG = "http://schemas.openxmlformats.org/package/2006/relationships"
P = "http://schemas.openxmlformats.org/presentationml/2006/main"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
ROWS = 25_000
MIXED = ["incident.docx", "incident.pdf", "incident.pptx", "traffic.xlsx", "traffic.jsonl"]
POSITION_KEYS = ["paragraph", "page", "slide", "row", "line"]


def synthetic_sheet(path):
    # Known physical positions. The first and last data rows are both failures.
    # Plain inline strings avoid a shared-string decoding bias in the XML baseline.
    def text(cell, value):
        return f'<c r="{cell}" t="inlineStr"><is><t>{value}</t></is></c>'

    def num(cell, value):
        return f'<c r="{cell}"><v>{value}</v></c>'

    def rel(typ, target):
        return (f'<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/{typ}" '
                f'Target="{target}"/></Relationships>')

    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as z:
        typ = "application/vnd.openxmlformats-officedocument.spreadsheetml"
        z.writestr("[Content_Types].xml",
                   '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                   '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                   f'<Override PartName="/xl/workbook.xml" ContentType="{typ}.sheet.main+xml"/>'
                   f'<Override PartName="/xl/worksheets/sheet1.xml" ContentType="{typ}.worksheet+xml"/></Types>')
        z.writestr("_rels/.rels", rel("officeDocument", "xl/workbook.xml"))
        z.writestr("xl/_rels/workbook.xml.rels", rel("worksheet", "worksheets/sheet1.xml"))
        z.writestr("xl/workbook.xml", f'<workbook xmlns="{S}" xmlns:r="{R}"><sheets>'
                   '<sheet name="Events" sheetId="1" r:id="rId1"/></sheets></workbook>')
        with z.open("xl/worksheets/sheet1.xml", "w") as part:
            part.write((f'<worksheet xmlns="{S}"><dimension ref="A1:C{ROWS+1}"/><sheetData>'
                        '<row r="1">' + text("A1", "id") + text("B1", "service") +
                        text("C1", "status") + '</row>').encode())
            for i in range(ROWS):
                n = i + 2
                service = ("api", "worker", "web")[i % 3]
                status = 503 if i % 7 == 0 or i == ROWS - 1 else 200
                part.write((f'<row r="{n}">' + num(f"A{n}", i) + text(f"B{n}", service) +
                            num(f"C{n}", status) + "</row>").encode())
            part.write(b"</sheetData></worksheet>")


def pptx_xml(path, index=2):
    """Return one slide as words or all slides as text in presentation order."""
    with zipfile.ZipFile(path) as z:
        rels = ET.fromstring(z.read("ppt/_rels/presentation.xml.rels"))
        main = ET.fromstring(z.read("ppt/presentation.xml"))
        slides = main.find(f"{{{P}}}sldIdLst")

        def extract(elt):
            slide = elt.get(f"{{{R}}}id")
            target = next(e.get("Target") for e in rels if e.get("Id") == slide)
            part = posixpath.normpath(posixpath.join("ppt", target)).lstrip("/")
            tree = ET.fromstring(z.read(part))
            return " ".join(e.text or "" for e in tree.iter(f"{{{A}}}t"))

        return [extract(elt) for elt in slides] if index is None else extract(slides[index]).split()


def mixed_search(root, term):
    """Independent readers for these known files, with no model or CLI startup."""
    word, pdf, slides, book, log = (root / name for name in MIXED)

    def positions(values):
        return [i for i, text in enumerate(values, 1) if term in text]

    with zipfile.ZipFile(word) as package:
        tree = ET.fromstring(package.read("word/document.xml"))
        paragraphs = positions("".join(p.itertext()) for p in tree.iter(
            "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}p"))
    pages = positions(page.extract_text() for page in pypdf.PdfReader(pdf).pages)
    slide_hits = positions(pptx_xml(slides, None))
    with closing(openpyxl.load_workbook(book, read_only=True, data_only=True)) as workbook:
        rows = positions("\t".join(map(str, cells)) for cells in
                         workbook["Requests"].iter_rows(values_only=True))
    return [paragraphs, pages, slide_hits, rows, positions(log.read_text("utf8").splitlines())]


def read_xlsx(path, row=None):
    with closing(openpyxl.load_workbook(path, read_only=True, data_only=True)) as workbook:
        sheet = workbook["Events"]
        if row is not None:
            return next(sheet.iter_rows(min_row=row, max_row=row, values_only=True))
        counts = Counter(service for _, service, status in sheet.iter_rows(min_row=2, values_only=True)
                         if status >= 500)
        return dict(counts)


def first_web_failure(path):
    with closing(openpyxl.load_workbook(path, read_only=True, data_only=True)) as workbook:
        rows = workbook["Events"].iter_rows(min_row=2, values_only=True)
        for row, (number, service, status) in enumerate(rows, 2):
            if service == "web" and status >= 500:
                return row, number, status
    raise ValueError("missing web failure")


def xml_xlsx(path, row):
    # Fast path for the known synthetic layout. No type or relationship discovery.
    with zipfile.ZipFile(path) as z, z.open("xl/worksheets/sheet1.xml") as xml:
        for _, elt in ET.iterparse(xml):
            if elt.tag == f"{{{S}}}row":
                if elt.get("r") == str(row):
                    a, b, c = ("".join(cell.itertext()) for cell in elt)
                    return int(a), b, int(c)
                elt.clear()
    raise ValueError("row not found")


def cases(root, versions, expected, calls, options):
    versions["openpyxl"] = openpyxl.__version__
    book = root / "events.xlsx"
    slides = root / "incident.pptx"
    for name in MIXED:
        shutil.copyfile(Path(__file__).resolve().parents[1] / "examples" / name, root / name)
    expected["mixed"] = [[14], [1, 2], [2, 3], [22, 23, 24, 25], [21, 22, 23, 24]]
    options["mixed"] = ("search", [*MIXED, "--contains", "web", "--locations", "--compact"],
                        {"resource": MIXED, "contains": "web", "locations": True, "compact": True})
    calls["mixed.python_readers"] = lambda: mixed_search(root, "web")
    synthetic_sheet(book)
    expected["pptx"] = ("Request 20 was the only web failure See line 21 in traffic.jsonl and row 22 "
                        "on the Requests sheet in traffic.xlsx Request ID HTTP status Log line Worksheet row "
                        "20 503 21 22 21 200 22 23 22 200 23 24 23 200 24 25").split()
    options["pptx"] = ("read", [slides.name, "--slides", "3"],
                       {"resource": slides.name, "view": "slides", "range": {"first": 3, "last": 3}})
    calls["pptx.python_zip_xml"] = lambda: pptx_xml(slides)
    for name, n in (("xlsx_early", 2), ("xlsx_last", ROWS + 1)):
        expected[name] = (n - 2, "api", 503)
        cells = f"A{n}:C{n}"
        options[name] = ("read", [book.name, "--cells", cells], {"resource": book.name, "cells": cells})
        calls[name + ".openpyxl"] = lambda n=n: read_xlsx(book, n)
        calls[name + ".python_zip_xml"] = lambda n=n: xml_xlsx(book, n)
    expected["xlsx_first"] = (16, 14, 503)
    options["xlsx_first"] = (
        "query", [book.name, "--where", "service = web", "--where", "status >= 500",
                  "--first", "--select", "id,status"],
        {"resource": book.name, "where": ["service = web", "status >= 500"],
         "first": True, "select": ["id", "status"]})
    calls["xlsx_first.openpyxl"] = lambda: first_web_failure(book)
    expected["xlsx_count"] = dict(Counter(("api", "worker", "web")[i % 3] for i in range(ROWS)
                                          if i % 7 == 0 or i == ROWS - 1))
    options["xlsx_count"] = ("query", [book.name, "--where", "status >= 500", "--count-by", "service"],
                             {"resource": book.name, "where": ["status >= 500"], "count_by": "service"})
    calls["xlsx_count.openpyxl"] = lambda: read_xlsx(book)
    return {"mixed_files": MIXED, "mixed_term": "web", "mixed_hits": expected["mixed"],
            "xlsx_first_row_id_status": expected["xlsx_first"],
            "xlsx_rows": ROWS, "xlsx_cell_rows": [2, ROWS+1], "xlsx_count": expected["xlsx_count"],
            "pptx_slide": 3, "pptx_words": len(expected["pptx"])}


def answer(case, body):
    if case == "mixed":
        if [item["resource"] for item in body["items"]] != MIXED:
            raise ValueError("Mixed batch order")
        return [[v["at"][key] for v in item["items"]]
                for item, key in zip(body["items"], POSITION_KEYS, strict=True)]
    if case == "pptx":
        item, = body["items"]
        if item["at"] == {"slide": 3} and "20\t503\t21\t22" in item["value"]:
            return item["value"].split()
    if case == "xlsx_first" and body["first"]:
        item, = body["items"]
        return item["at"]["row"], item["value"]["id"], item["value"]["status"]
    if case in ("xlsx_early", "xlsx_last"):
        item, = body["items"]
        if item["at"]["row"] == (2 if case == "xlsx_early" else ROWS + 1):
            return tuple(item["value"][col] for col in "ABC")
    if case == "xlsx_count" and body["exact"] and not body["other"] and not body["missing"]:
        return {item["value"]: item["count"] for item in body["items"]}
    raise ValueError(case)
