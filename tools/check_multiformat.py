"""Reproduce the cross-format incident shown on both SpanPaw home pages.

No network or third-party packages are required. Optional --tokens uses an
installed tiktoken with o200k_base. Optional --jq checks the same JSONL ranking.
"""

import argparse
import base64
from collections import Counter
import gzip
import json
from pathlib import Path
import subprocess
import zipfile

ROOT = Path(__file__).resolve().parents[1]
LOG = "examples/traffic.jsonl"
BOOK = "examples/traffic.xlsx"
DECK = "examples/incident.pptx"
BUNDLE = "examples/incident.zip"
IMAGE = "examples/brand/spanpaw-cover.png"
FILES = ["examples/incident.docx", "examples/incident.pdf", DECK, BOOK, LOG]


def check(condition, detail):
    if not condition:
        raise ValueError(detail)


def run(*args):
    return subprocess.check_output(args, cwd=ROOT, timeout=30)


def verify(exe, tokens=False, jq=None):
    versions = {"spanpaw": run(exe, "--version").decode().strip()}
    sizes = {}
    if tokens:
        import tiktoken
        encoder = tiktoken.get_encoding("o200k_base")
        versions.update(encoding=encoder.name, tiktoken=tiktoken.__version__)

    def measure(label, wire):
        sizes[label] = {"bytes": len(wire)}
        if tokens:
            sizes[label]["tokens"] = len(encoder.encode_ordinary(wire.decode("utf8")))

    def cli(label, *args):
        wire = run(exe, *args)
        value = json.loads(wire)
        check(value["state"] == "done", f"{label} needs another page")
        if label:
            measure(label, wire)
        return value

    raw = (ROOT / LOG).read_bytes()
    measure("jsonl_source", raw)
    rows = [json.loads(line) for line in raw.splitlines()]
    failures = [row for row in rows if row["http"]["status"] >= 500]
    rank = Counter(row["service"] for row in failures)
    check(rank == {"api": 3, "worker": 2, "web": 1}, "Source ranking changed")
    check(gzip.decompress((ROOT / (LOG + ".gz")).read_bytes()) == raw, "Stale gzip log")
    with zipfile.ZipFile(ROOT / BUNDLE) as bundle:
        check(bundle.testzip() is None and len(bundle.namelist()) == len(FILES), "Invalid package")
        for path in FILES:
            entry = ("logs/" if path == LOG else "reports/") + Path(path).name
            check(bundle.read(entry) == (ROOT / path).read_bytes(), f"Stale ZIP member {entry}")
    if jq:
        versions["jq"] = run(jq, "--version").decode().strip()
        wire = run(jq, "-bcs", "map(select(.http.status >= 500)) | group_by(.service)"
                   " | map({value:.[0].service, count:length}) | sort_by(-.count,.value)", LOG)
        check(json.loads(wire) == [{"value": k, "count": v} for k, v in rank.most_common()],
              "jq result changed")
        measure("jq_ranking", wire)
    for suffix, label in [("", "jsonl_ranking"), (".gz", "gzip_ranking")]:
        result = cli(label, "query", LOG + suffix, "--pointers", "--where", "/http/status >= 500",
                     "--count-by", "service", "--compact")
        check(result["exact"] and result["count"] == len(failures)
              and not result["other"] and not result["missing"], "Incomplete ranking")
        check([(item["value"], item["count"]) for item in result["items"]] == rank.most_common(),
              "Error counts differ from original JSONL")
    hit = cli("five_file_locations", "search", *FILES, "--contains", "web", "--locations", "--compact")
    check([item["resource"] for item in hit["items"]] == FILES, "Batch order changed")
    positions = {}
    for page, key, expected in zip(hit["items"], ["paragraph", "page", "slide", "row", "line"],
                                   [[14], [1, 2], [2, 3], [22, 23, 24, 25], [21, 22, 23, 24]], strict=True):
        check(page["state"] == "done" and all(set(v) == {"at"} for v in page["items"]), page["resource"])
        positions[key] = [v["at"][key] for v in page["items"]]
        check(positions[key] == expected, f"Unexpected {key} numbers")
    answer = cli("excel_failure", "query", BOOK, "--where", "service = web",
                 "--where", "status >= 500", "--select", "request,status,source_line", "--compact")
    row, = answer["items"]
    check(answer["sheet"] == "Requests" and row == {"at": {"row": 22},
          "value": {"request": 20, "source_line": 21, "status": 503}}, "Wrong Excel row")
    line = row["value"]["source_line"]
    check(rows[line - 1] == {"request": 20, "http": {"status": 503}, "service": "web"},
          "Workbook and source disagree")
    cells = cli("zip_cells", "read", BUNDLE, "--member", "reports/traffic.xlsx",
                "--cells", "A22:D22", "--compact")
    check(cells["items"] == [{"at": row["at"], "value": {
        "A": 20, "B": "web", "C": 503, "D": line}}], "Wrong embedded cells")
    slide = cli("slide_3", "read", DECK, "--slides", "3", "--compact")
    check("20\t503\t21\t22" in slide["items"][0]["value"], "Slide table changed")
    pdf = cli("page_2", "read", FILES[1], "--pages", "2", "--compact")
    check("Request 20 is the only web failure" in pdf["items"][0]["value"], "PDF text changed")
    image = cli(None, "read", IMAGE, "--max-edge", "480")
    png = base64.b64decode(image["data_b64"], validate=True)
    dims = [int.from_bytes(png[16:20], "big"), int.from_bytes(png[20:24], "big")]
    check(image["preview"] and png.startswith(b"\x89PNG\r\n\x1a\n")
          and image["size_bytes"] == (ROOT / IMAGE).stat().st_size
          and image["image_bytes"] == len(png) < image["size_bytes"]
          and [image["width"], image["height"]] == dims == [480, 160], "Unexpected preview")
    return {"versions": versions, "verified": {"positions": positions, "ranking": rank, "failure": row,
            "embedded_cells": cells["items"][0]["value"], "slide": 3, "pdf_page": 2},
            "preview": {"source": [image["source_width"], image["source_height"]],
                        "source_bytes": image["size_bytes"], "dimensions": dims, "png_bytes": len(png)},
            "method": "UTF-8 stdout including LF. SpanPaw includes state and version. "
                      "Version strings vary per file. Image sizes are binary bytes, not vision tokens.",
            "cost": sizes}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--tokens", action="store_true")
    parser.add_argument("--jq", help="Optional jq command")
    args = parser.parse_args()
    print(json.dumps(verify(args.exe.resolve(strict=True), args.tokens, args.jq), indent=2))
