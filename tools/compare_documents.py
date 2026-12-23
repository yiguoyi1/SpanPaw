"""Compare local document tasks, checking the answer on every run.

--office adds a 25,000-row Excel sheet and an editable PowerPoint table.
It requires openpyxl. All Python readers run in a warm Python process.

Requires python-docx, Pillow, pypdf and reportlab. Use --pdftotext for Poppler.
--windows compiles MeasureNative.cs with the OS .NET Framework into the
temporary fixture folder, then times the warm ZIP/XML and WIC calls.
"""
import argparse
import json
import math
import os
from pathlib import Path
import platform
import random
import statistics
import subprocess
import tempfile
import time
import xml.etree.ElementTree as ET
import zipfile

import docx
import PIL
from PIL import Image
import pypdf
import reportlab
from reportlab.pdfgen.canvas import Canvas

META = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}}


def fixtures(root):
    doc = docx.Document()
    for n in range(1, 1025):
        p = doc.add_paragraph()
        p.add_run("部署前的检查 ").bold = True
        p.add_run("record ").italic = True
        p.add_run(f"{n} & build #42\t中英文 <正文>\n下一行")
    doc.save(root / "long.docx")
    Image.new("RGB", (640, 360), (78, 137, 191)).save(root / "preview.jpg")
    for i in range(40):
        Image.new("RGB", (640 + i, 360 + i), (78, 137, 191 + i)).save(root / f"img-{i}.jpg")
    pdf = Canvas(str(root / "large.pdf"), pagesize=(595, 842), invariant=True, pageCompression=1)
    for i in range(160):
        pdf.setFont("Helvetica", 20)
        pdf.drawString(56, 751, f"Example task report {i + 1}")
        pdf.setFont("Helvetica", 12)
        for j in range(30):
            pdf.drawString(56, 716 - j * 20, f"Job {i * 30 + j} reference output line with the same schema.")
        pdf.showPage()
    pdf.save()


def run(root, command):
    return subprocess.check_output(command, cwd=root, timeout=60)


def native(root, rounds):
    fx = Path(os.environ["WINDIR"]) / "Microsoft.NET/Framework64/v4.0.30319"
    sources = ["System.Xaml.dll", "System.IO.Compression.dll", "System.IO.Compression.FileSystem.dll",
               "WPF/PresentationCore.dll", "WPF/WindowsBase.dll"]
    exe = root / "MeasureNative.exe"
    run(root, [fx / "csc.exe", "/nologo", "/optimize+", f"/out:{exe}",
               *[f"/r:{fx / item}" for item in sources], Path(__file__).resolve().with_name("MeasureNative.cs")])
    rows = run(root, [exe, str(rounds)]).splitlines()
    docx_times, jpeg_times, batch_times, parallel, eight = zip(*(map(float, row.split()) for row in rows))
    return {"docx.windows_zip_xml": docx_times, "jpeg.windows_wic": jpeg_times,
            "jpeg_batch.windows_wic": batch_times, "jpeg_batch.windows_wic_4": parallel,
            "jpeg_batch.windows_wic_8": eight}


def measure(root, args):
    fixtures(root)
    doc = root / "long.docx"
    jpeg = root / "preview.jpg"
    pdf = root / "large.pdf"
    expected_page = pypdf.PdfReader(pdf).pages[89].extract_text().split()
    if len(expected_page) < 250 or expected_page[:4] != ["Example", "task", "report", "90"]:
        raise ValueError("PDF fixture")
    needle = "Job 10"
    hits = sorted({n // 30 + 1 for n in range(4800) if f"Job {n}".startswith(needle)})
    expected = {"docx": 11, "jpeg": (640, 360), "pdf": expected_page, "pdf_search": hits}

    names = [f"img-{n}.jpg" for n in range(40)]
    paths = [root / name for name in names]
    expected["jpeg_batch"] = [(640 + n, 360 + n) for n in range(40)]

    def xml_count():
        with zipfile.ZipFile(doc) as package:
            tree = ET.fromstring(package.read("word/document.xml"))
        tag = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}p"
        return sum("record 101" in "".join(p.itertext()) for p in tree.iter(tag))

    def size(path=jpeg):
        with Image.open(path) as image:
            return image.size

    calls = {
        "docx.python_docx": lambda: sum("record 101" in p.text for p in docx.Document(doc).paragraphs),
        "docx.python_zip_xml": xml_count,
        "pdf.pypdf": lambda: pypdf.PdfReader(pdf).pages[89].extract_text().split(),
        "jpeg.pillow": size,
        "jpeg_batch.pillow": lambda: [size(path) for path in paths],
    }
    options = {
        "docx": ("search", ["long.docx", "--contains", "record 101", "--count"],
                 {"resource": "long.docx", "contains": "record 101", "count": True}),
        "pdf": ("read", ["large.pdf", "--pages", "90"], {"resource": "large.pdf", "pages": "90"}),
        "pdf_search": ("search", ["large.pdf", "--contains", needle, "--locations"],
                       {"resource": "large.pdf", "contains": needle, "locations": True}),
        "jpeg": ("inspect", ["preview.jpg"], {"resource": "preview.jpg"}),
        "jpeg_batch": ("inspect", names, {"resource": names}),
    }
    versions = {"spanpaw": run(root, [args.exe, "--version"]).decode().strip(),
                "python": platform.python_version(), "python-docx": docx.__version__,
                "pypdf": pypdf.__version__, "pillow": PIL.__version__, "reportlab": reportlab.Version}
    if args.pdftotext:
        proc = subprocess.run([args.pdftotext, "-v"], cwd=root, capture_output=True, check=True, timeout=15)
        versions["pdftotext"] = (proc.stderr + proc.stdout).decode().splitlines()[0]
        calls["pdf.pdftotext_cli"] = lambda: run(root, [args.pdftotext, "-f", "90", "-l", "90", "-enc",
                                                       "UTF-8", "large.pdf", "-"]).decode().split()

        def search_pdf():
            text = run(root, [args.pdftotext, "-enc", "UTF-8", "large.pdf", "-"]).decode()
            return [i for i, page in enumerate(text.split("\f"), 1) if needle in page]

        calls["pdf_search.pdftotext_cli"] = search_pdf

    extras = {}
    if args.office:
        import office_cases
        extras = office_cases.cases(root, versions, expected, calls, options)

    def answer(case, body):
        if body["state"] != "done":
            raise ValueError(case)
        if case == "docx" and body["exact"]:
            return body["count"]
        if case == "pdf" and body["items"][0]["at"]["page"] == 90:
            return body["items"][0]["value"].split()
        if case == "pdf_search":
            return [item["at"]["page"] for item in body["items"]]
        if case == "jpeg_batch":
            if [v["resource"] for v in body["items"]] != names:
                raise ValueError("File order")
            return [(v["width"], v["height"]) for v in body["items"]]
        if case == "jpeg":
            return body["width"], body["height"]
        if args.office:
            return office_cases.answer(case, body)
        raise ValueError(case)

    samples = {}
    def session(reuse):
        env = os.environ.copy()
        if reuse:
            env.pop("SPANPAW_NO_CACHE", None)
        else:
            env["SPANPAW_NO_CACHE"] = "1"
        return subprocess.Popen([args.exe, "mcp", "--root", "."], cwd=root, env=env,
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    with session(False) as server:
        seq = 0

        def through_mcp(case):
            nonlocal seq
            seq += 1
            op, _, arguments = options[case]
            frame = {"jsonrpc": "2.0", "id": seq, "method": "tools/call",
                     "params": {"_meta": META, "name": f"io_{op}", "arguments": arguments}}
            server.stdin.write((json.dumps(frame) + "\n").encode())
            server.stdin.flush()
            reply = json.loads(server.stdout.readline())
            if reply["id"] != seq or reply["result"]["isError"]:
                raise ValueError(case)
            return answer(case, reply["result"]["structuredContent"])

        def through_cli(case):
            op, cli_args, _ = options[case]
            return answer(case, json.loads(run(root, [args.exe, op, *cli_args])))

        for kind in options:
            calls[kind + ".spanpaw_cli"] = lambda kind=kind: through_cli(kind)
            calls[kind + ".spanpaw_mcp"] = lambda kind=kind: through_mcp(kind)
        order = list(calls)
        rng = random.Random(71)
        for i in range(args.rounds + 1):
            rng.shuffle(order)
            for key in order:
                start = time.perf_counter_ns()
                actual = calls[key]()
                elapsed = (time.perf_counter_ns() - start) / 1e6
                if actual != expected[key.split(".")[0]]:
                    raise ValueError(f"Result mismatch for {key}")
                if i:
                    samples.setdefault(key, []).append(elapsed)
        server.stdin.close()
        if server.wait(timeout=10):
            raise RuntimeError("MCP exit")

    # Explicitly separate parsing on each call from same-file followups.
    # Never mix the two in a single median. Both include the MCP round trip.
    with session(True) as server:
        for case in options:
            if case in ("jpeg", "jpeg_batch"):
                continue
            key = f"{case}.spanpaw_revisit"
            for i in range(args.rounds + 1):
                start = time.perf_counter_ns()
                actual = through_mcp(case)
                elapsed = (time.perf_counter_ns() - start) / 1e6
                if actual != expected[case]:
                    raise ValueError(key)
                if i:
                    samples.setdefault(key, []).append(elapsed)
        server.stdin.close()
        if server.wait(timeout=10):
            raise RuntimeError("MCP exit")
    if args.windows:
        samples.update(native(root, args.rounds))
        versions["windows"] = platform.version()

    def summary(values):
        return {"median_ms": round(statistics.median(values), 4),
                "p95_ms": round(sorted(values)[math.ceil(len(values) * .95) - 1], 4),
                "milliseconds": [round(v, 5) for v in values]}

    return {"versions": versions, "rounds": args.rounds,
            "method": {"spanpaw_cli": "new process", "spanpaw_mcp": "stdio, parsed text cache disabled",
                       "spanpaw_revisit": "stdio, repeated on the same source after a warmup",
                       "windows_wic_4": "in-process, up to four workers",
                       "windows_wic_8": "in-process, up to eight workers",
                       "spanpaw_inspect": "single batch, up to eight workers",
                       "python_readers": "warm Python process, ZIP/XML + pypdf + openpyxl + splitlines",
                       "timing": "warm OS file cache"},
            "verified": {"paragraphs": 1024, "matches": 11, "jpeg": [640, 360], "jpeg_batch": 40,
                         "pdf_pages": 160, "selected_page": 90, "words": len(expected_page),
                         "matching_pages": hits, **extras},
            "results": {k: summary(samples[k]) for k in sorted(samples)}}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--pdftotext", help="Poppler pdftotext executable on PATH or absolute path")
    parser.add_argument("--rounds", type=int, default=21, choices=range(1, 102))
    parser.add_argument("--windows", action="store_true")
    parser.add_argument("--office", action="store_true")
    options = parser.parse_args()
    options.exe = options.exe.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="spanpaw-docs-", dir=options.temp_dir) as folder:
        print(json.dumps(measure(Path(folder).resolve(), options), indent=2))
