"""Render the README diagrams and offline demo data from verified example runs."""

import argparse
from html import escape
import json
from pathlib import Path

from readme_charts import illustrations

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "examples/multiformat-v0.7.1.json"
OUT = ROOT / "docs/assets"
INK, SOFT, LINE = "#50352d", "#735548", "#e2cbb3"
BLUE = ("#225787", "#deefff", "#77acd9")
PINK = ("#983750", "#ffdee4", "#e97997")
GOLD = ("#814808", "#ffefbd", "#f2bd52")
FIELDS = [
    ("DOCX", "paragraph", "段落", "Paragraph", BLUE),
    ("PDF", "page", "页码", "Pages", PINK),
    ("PPTX", "slide", "幻灯片", "Slides", GOLD),
    ("XLSX", "row", "表格行", "Rows", PINK),
    ("JSONL", "line", "日志行", "Lines", BLUE),
]


def render(data, zh, mobile):
    positions = data["verified"]["positions"]
    value = data["verified"]["failure"]["value"]
    row = data["verified"]["failure"]["at"]["row"]
    total = sum(map(len, positions.values()))
    width, height = (420, 407) if mobile else (920, 264)
    title = f"搜索 web · 5 个文件 · {total} 处命中" if zh else f"Search web · 5 files · {total} hits"
    result = (f"请求 {value['request']}  ·  HTTP {value['status']}" if zh
              else f"Request {value['request']}  ·  HTTP {value['status']}")
    origin = (f"Excel 第 {row} 行  →  日志第 {value['source_line']} 行" if zh
              else f"Excel row {row}  →  log line {value['source_line']}")
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
           f'viewBox="0 0 {width} {height}" role="img" aria-labelledby="title desc">',
           f'<title id="title">{title}</title>', f'<desc id="desc">{result}. {origin}</desc>',
           "<style>text{font-family:'Segoe UI','Microsoft YaHei','PingFang SC',sans-serif}</style>"]

    def rect(x, y, w, h, r, fill, stroke="none"):
        out.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" '
                   f'fill="{fill}" stroke="{stroke}" stroke-width="1.5"/>')

    def label(x, y, copy, size, color=INK, align="middle", weight=650):
        out.append(f'<text x="{x}" y="{y}" font-size="{size}" text-anchor="{align}" '
                   f'font-weight="{weight}" fill="{color}">{escape(str(copy))}</text>')

    rect(1, 1, width - 2, height - 2, 22, "#fff9ef", LINE)
    rect(18, 14, 120, 36, 18, "white", LINE)
    out.extend([f'<circle cx="40" cy="30" r="7" fill="none" stroke="{INK}" stroke-width="3"/>',
                f'<path d="M45 35l6 6" stroke="{INK}" stroke-width="3" stroke-linecap="round"/>'])
    label(89, 38, "web", 21, BLUE[0], weight=750)
    count = f"5 个文件  ·  {total} 处命中" if zh else f"5 files  ·  {total} hits"
    label(width - 23, 38, count, 18 if mobile else 21, INK, "end")
    if not mobile:
        label(159, 38, "search   --locations", 18, SOFT, "start", 500)
    for i, (ext, unit, cn, en, colors) in enumerate(FIELDS):
        numbers = positions[unit]
        if not numbers or numbers != list(range(numbers[0], numbers[-1] + 1)):
            raise ValueError(f"Expected a continuous interval of {unit}s")
        span = str(numbers[0]) if len(numbers) == 1 else f"{numbers[0]}–{numbers[-1]}"
        dark, pale, accent = colors
        if mobile:
            y = 62 + i * 50
            rect(17, y, 386, 44, 12, "white", LINE)
            rect(24, y + 6, 85, 32, 9, pale)
            label(67, y + 28, ext, 17, dark, weight=750)
            label(124, y + 28, cn if zh else en, 16, SOFT, "start", 500)
            label(308, y + 29, span, 22, dark, "end", 750)
            x, baseline = 338, y + 22
        else:
            cx = 104 + i * 178
            rect(cx - 84, 63, 168, 121, 16, "white", LINE)
            rect(cx - 47, 71, 94, 29, 11, pale)
            label(cx, 92, ext, 17, dark, weight=750)
            label(cx, 121, cn if zh else en, 16, SOFT, weight=500)
            label(cx, 156, span, 26, dark, weight=750)
            x, baseline = cx - 7 * (len(numbers) - 1), 173
        for n in range(len(numbers)):
            out.append(f'<circle cx="{x + 14 * n}" cy="{baseline}" r="4.5" fill="{accent}"/>')
    rect(17, height - (88 if mobile else 66), width - 34,
         73 if mobile else 50, 14, "#ffefbd")
    if mobile:
        label(210, 347, result, 20, PINK[0], weight=750)
        label(210, 376, origin, 18)
    else:
        label(40, 230, "筛选 5xx" if zh else "Filter 5xx", 19, GOLD[0], "start")
        label(326, 230, result, 22, PINK[0], weight=750)
        label(875, 230, origin, 20, INK, "end")
    return "\n".join([*out, "</svg>", ""])


def showcase(data):
    """Keep display values tied to the offline reports included in the kit."""
    def report(stem):
        return json.loads((ROOT / f"examples/{stem}-v0.7.1.json").read_bytes())

    def table(stem):
        rows = report(stem)["results"]
        return next(item for item in rows if item["file"] == "examples/traffic.jsonl")

    documents = report("compare-documents")
    tasks = report("cli-tasks")
    full, small = table("full-read"), table("bounded-400")
    if (documents["verified"]["mixed_hits"] != list(data["verified"]["positions"].values())
            or full["sha256"] != small["sha256"]):
        raise ValueError("Inconsistent example reports")

    def timing(task, readers):
        rows = []
        for name, reader in readers:
            r = documents["results"][task + "." + reader]
            rows.append([name, r["median_ms"], r["p95_ms"]])
        return rows

    def tokens(group, task):
        return [[r["tool"], r["median"]["stdout_tokens"]] for r in tasks[group]["results"]
                if r["task"] == task]

    # Compare two paths on the same 8 MiB input. Keep the extra schema
    # separate so a client can model how often it actually sends it.
    plans = json.loads((ROOT / "examples/pipelines-v0.8.0-dev.1.json").read_bytes())
    costs = {}
    if not plans["verified"] or plans["versions"]["encoding"] != "o200k_base":
        raise ValueError("Expected a measured, verified MCP pipeline report")
    for case in plans["cases"]:
        if case["source_bytes"] != 8 * 1024**2:
            continue
        ctx = case["context"]
        ms = case["milliseconds"]
        costs[case["job"]] = {
            "paths": [[ctx[k]["calls"], ctx[k]["total_tokens"], ms[k]["median"]]
                      for k in ("mcp_direct", "mcp_pipeline")],
            "cli": {k: ms[k]["median"] for k in ("cli_pipeline", "python_cli", "jq_cli", "rg_cli")
                    if k in ms},
        }
    if set(costs) != {"two", "checked", "single", "nested", "log"}:
        raise ValueError("Missing comparable pipeline tasks")

    common = [("SpanPaw CLI", "spanpaw_cli"), ("SpanPaw MCP", "spanpaw_mcp")]
    result = {
        "versions": data["versions"], "checks": data["verified"], "preview": data["preview"],
        "bytes": full["bytes"], "pages": small["pages"], "limited": small["spanpaw"]["tokens"],
        "files": documents["verified"]["mixed_files"],
        "times": {
            "mixed": timing("mixed", [*common, ("Python", "python_readers")]),
            "xlsx": timing("xlsx_last", [*common, ("Python ZIP/XML", "python_zip_xml"),
                                         ("openpyxl", "openpyxl")]),
            "pdf": timing("pdf_search", [*common, ("pdftotext + Python", "pdftotext_cli")]),
            "jpeg": timing("jpeg", [*common, ("Windows WIC", "windows_wic"), ("Pillow", "pillow")]),
        },
        "tokens": {
            "isolated": tokens("scattered", "byte_diff"),
            "consecutive": tokens("standard", "byte_diff"),
            "ranking": tokens("standard", "rank"),
            "full": [[k, full[k]["tokens"]] for k in ("spanpaw", "cat", "jq")],
        },
        "rank_input": report("workflow")["cost"]["traffic_input"]["tokens"]["median"],
        "pipeline": {"tasks": costs, "rounds": plans["rounds"],
                     "schema": plans["pipeline_schema_tokens"], "version": plans["versions"]["exe"]},
    }
    return json.dumps(result, ensure_ascii=False, separators=(",", ":")).replace("<", r"\u003c")


def sync_showcase(data, check):
    path = ROOT / "showcase.html"
    start = '<script id="measurements" type="application/json">'
    text = path.read_text("utf8")
    if text.count(start) != 1:
        raise ValueError("Expected one embedded report in showcase.html")
    prefix, rest = text.split(start)
    _, close, suffix = rest.partition("</script>")
    if not close:
        raise ValueError("Missing end of embedded report")
    page = prefix + start + showcase(data) + close + suffix
    if page != text:
        if check:
            raise SystemExit("Outdated showcase.html. Run tools/render_evidence.py")
        path.write_text(page, encoding="utf8", newline="\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Report stale diagrams without writing files")
    args = parser.parse_args()
    data = json.loads(DATA.read_bytes())
    sync_showcase(data, args.check)
    figures = dict(illustrations())
    for zh in (True, False):
        for mobile in (True, False):
            name = "evidence" + ".mobile" * mobile + ".zh-CN" * zh + ".svg"
            figures[name] = render(data, zh, mobile)
    for name, svg in figures.items():
        path = OUT / name
        if args.check:
            if not path.is_file() or path.read_text("utf8") != svg:
                raise SystemExit(f"Outdated diagram {path.name}. Run tools/render_evidence.py")
        else:
            path.write_text(svg, encoding="utf8", newline="\n")


if __name__ == "__main__":
    main()
