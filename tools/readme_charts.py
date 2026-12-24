"""Data-driven light and dark README illustrations, rendered by render_evidence.py."""
from html import escape
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Art:
    def __init__(self, w, h, title, desc):
        self.lines = [
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" '
            f'viewBox="0 0 {w} {h}" role="img" aria-labelledby="title desc">',
            f'<title id="title">{escape(title)}</title><desc id="desc">{escape(desc)}</desc>',
            """<style>
svg{--paper:#fff9ef;--ink:#50352d;--note:#735348;--line:#e6ccae;--card:#fffefa;
    --rose:#ffe3eb;--berry:#8f3353;--pink:#e57596;--sky:#e0efff;--blue:#23547f;
    --denim:#659ed2;--honey:#ffedba;--amber:#80500e;--rail:#f1e8df;
    font-family:'Segoe UI','Microsoft YaHei','Noto Sans CJK SC',sans-serif}
path{stroke-linejoin:round;stroke-linecap:round}
@media(prefers-color-scheme:dark){
svg{--paper:#272029;--ink:#ffede4;--note:#ecd3c6;--line:#6c535c;--card:#372b34;
    --rose:#5a3045;--berry:#ffd1df;--pink:#ffa0bc;--sky:#223f5e;--blue:#d2eaff;
    --denim:#97c7fd;--honey:#543818;--amber:#ffdd91;--rail:#53404b}}
</style>"""]
        self.box(1, 1, w - 2, h - 2, 22, "paper", "line")

    def box(self, x, y, w, h, r, color, border=None):
        stroke = f' stroke="var(--{border})" stroke-width="1.5"' if border else ""
        self.lines.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" '
                          f'fill="var(--{color})"{stroke}/>')

    def text(self, x, y, value, size=18, color="ink", weight=600, anchor="start"):
        self.lines.append(f'<text x="{x}" y="{y}" font-size="{size}" fill="var(--{color})" '
                          f'font-weight="{weight}" text-anchor="{anchor}">{escape(value)}</text>')

    def path(self, d, color="note", thickness=3):
        self.lines.append(f'<path d="{d}" fill="none" stroke="var(--{color})" '
                          f'stroke-width="{thickness}"/>')

    def svg(self):
        return "\n".join([*self.lines, "</svg>", ""])


def delivery(data, zh, mobile):
    x = data["verified"]
    if (x["bytes"] != 1 << 20 or x["marker_in_cli_or_mcp_output"]
            or not x["cli_and_mcp_byte_match"]):
        raise ValueError("Cannot verify the 1 MiB handoff")
    job, code = x["fields"]["job"], x["fields"]["code"]
    count = data["results"]["spanpaw"]["median_tokens"]
    lines = f"{x['physical_lines']:,}"
    intro = "一条跨行 CSV 记录" if zh else "One multiline CSV record"
    receipt = f"命令行回执中位数 {count} 个 token" if zh else f"Median CLI receipt of {count} tokens"
    copy = "本地副本逐字节一致" if zh else "Local copy verified byte for byte"
    w, h = (404, 392) if mobile else (920, 258)
    g = Art(w, h, intro, f"{job} / {code}. {receipt}. {copy}.")
    # One record, two destinations. The diagram does not depict the raw CSV.
    x0, y0, width = (16, 15, 372) if mobile else (20, 29, 290)
    g.box(x0, y0, width, 102 if mobile else 200, 16, "card", "line")
    if mobile:
        g.box(31, 32, 63, 67, 9, "honey")
        for i in range(3):
            g.path(f"M44 {50 + i * 14}h{35 if i != 2 else 20}", "amber", 4)
        g.text(112, 56, intro, 18)
        g.text(112, 87, "1 MiB  ·  " + (f"{lines} 行" if zh else f"{lines} lines"), 20, "amber", 700)
        g.path("M48 117v195q0 12 12 12h8m-8-7 8 7-8 7M48 192h20m-8-7 8 7-8 7")
    else:
        g.box(40, 48, 96, 30, 15, "honey")
        g.text(88, 69, "jobs.csv", 17, "amber", 700, "middle")
        g.text(40, 112, intro, 20)
        g.text(40, 148, "1 MiB  ·  " + (f"{lines} 行" if zh else f"{lines} lines"), 23, "amber", 720)
        for i, width in enumerate([241, 197, 221]):
            g.box(40, 169 + i * 13, width, 6, 3, "rail")
        g.path("M311 129h40m0 0v-47q0-14 14-14h33m-8-8 8 8-8 8"
               "M351 129v47q0 14 14 14h33m-8-8 8 8-8 8")
        g.box(345, 123, 12, 12, 6, "note")
    for i, (bg, fg, tag, text, note) in enumerate([
        ("rose", "berry", "CLI", f"{job}   ·   {code}", receipt),
        ("sky", "blue", "CSV", "failed.csv   ·   1 MiB", copy),
    ]):
        x1 = 78 if mobile else 410
        y1 = (134 + i * 132) if mobile else (17 + i * 122)
        g.box(x1, y1, w - x1 - 16, 112 if mobile else 102, 16, "card", "line")
        if mobile:
            g.box(x1 + 14, y1 + 10, 58, 24, 12, bg)
            g.text(x1 + 43, y1 + 28, tag, 15, fg, 750, "middle")
            g.text(x1 + 14, y1 + 63, text, 21, fg, 700)
            g.text(x1 + 14, y1 + 91, note, 16, "ink", 500)
        else:
            g.box(x1 + 16, y1 + 19, 76, 64, 14, bg)
            g.text(x1 + 54, y1 + 58, tag, 21, fg, 760, "middle")
            g.text(x1 + 111, y1 + 44, text, 24, fg, 700)
            g.text(x1 + 111, y1 + 74, note, 19, "ink", 500)
    return g.svg()


def comparisons(docs, tasks, full, zh, mobile):
    def cli(key, tool, group="standard", metric="stdout_tokens"):
        row, = [r for r in tasks[group]["results"] if r["task"] == key and r["tool"] == tool]
        return row["median"][metric]

    def xlsx(tool):
        return docs["results"]["xlsx_last." + tool]["median_ms"]

    def working_set(tool):
        return cli("price_last", tool, metric="peak_mib")

    traffic, = [r for r in full["results"] if r["file"] == "examples/traffic.jsonl"]
    values = [
        ("Excel 找末行 · 2.5 万条" if zh else "Last of 25,000 Excel records",
         "ms", "openpyxl", xlsx("spanpaw_cli"), xlsx("openpyxl")),
        ("JSON 查末项 · 峰值工作集" if zh else "JSON lookup · peak working set",
         "MiB", "jq", working_set("spanpaw"), working_set("jq")),
        ("还原 250 处分散改动" if zh else "Recover 250 scattered byte edits",
         "tokens", "cmp -l", cli("byte_diff", "spanpaw", "scattered"), cli("byte_diff", "cmp", "scattered")),
        ("读完一份短日志" if zh else "Read a short log in full",
         "tokens", "cat", traffic["spanpaw"]["tokens"], traffic["cat"]["tokens"]),
    ]

    def number(v, unit):
        return (f"{v:,}" if unit == "tokens" else f"{v:.2f}") + " " + unit

    w, h = (404, 604) if mobile else (920, 332)
    title = "四项任务，各组数值越小越好" if zh else "Four tasks. Lower is better within each pair."
    desc = " / ".join(f"{name} · SpanPaw {number(a, unit)} · {other} {number(b, unit)}"
                      for name, unit, other, a, b in values)
    g = Art(w, h, title, desc)
    for i, (name, unit, other, a, b) in enumerate(values):
        x = 12 if mobile else 16 + (i % 2) * 452
        y = (12 + i * 147) if mobile else (16 + (i // 2) * 156)
        width, height = (380, 138) if mobile else (436, 144)
        g.box(x, y, width, height, 15, "card", "line")
        g.text(x + 17, y + 32, name, 18 if mobile else 20, "ink", 700)
        rail = width - (227 if mobile else 250)
        for j, (tool, v, fg, color) in enumerate([("SpanPaw", a, "berry", "pink"),
                                                (other, b, "blue", "denim")]):
            cy = y + 66 + j * 39
            g.text(x + 17, cy + 6, tool, 17 if mobile else 18, fg, 650)
            g.box(x + 105, cy - 7, rail, 14, 7, "rail")
            g.box(x + 105, cy - 7, round(v / max(a, b) * rail, 2), 14, 7, color)
            g.text(x + width - 16, cy + 6, number(v, unit), 16 if mobile else 18, "ink", 650, "end")
    return g.svg()


def moved(data, zh, mobile):
    x = data["verified"]["changed_source"]
    if (x["before"]["end"] != x["after"]["start"] or x["wrong_file_created_by_guard"]
            or x["guard"] != "VERSION_CONFLICT"):
        raise ValueError("Unexpected moved record result")
    title = "同样的字节数，不同的请求" if zh else "Same length, different request"
    ok, bad = x["recovered_request"], x["length_only_request"]
    w, h = (404, 348) if mobile else (920, 235)
    g = Art(w, h, title, f"{x['bytes']} bytes. {ok} → {bad} → {ok}. {x['guard']}.")
    rows = [
        ("查到目标" if zh else "Reviewed", x["before"], ok, "sky", "blue"),
        ("插行后沿用旧位置" if zh else "Old range after insert", x["before"], bad, "rose", "berry"),
        ("按编号重新定位" if zh else "Find by ID again", x["after"], ok, "sky", "blue"),
    ]
    for i, (stage, at, request, bg, fg) in enumerate(rows):
        col = f"第 {at['row']} 行" if zh else f"Row {at['row']}"
        coord = f"[{at['start']}, {at['end']})"
        value = f"请求 {request}" if zh else f"Request {request}"
        label = f"{x['bytes']} B"
        if mobile:
            y = 12 + 91 * i
            g.box(12, y, 380, 82, 13, "card", "line")
            g.text(27, y + 29, stage, 17, "ink", 650)
            g.text(27, y + 61, col + "   " + coord, 16, "note", 500)
            g.box(243, y + 9, 136, 64, 12, bg)
            g.text(311, y + 35, value, 19, fg, 700, "middle")
            g.text(311, y + 58, label, 16, fg, 550, "middle")
        else:
            x0 = 16 + i * 305
            g.box(x0, 15, 277, 153, 16, "card", "line")
            g.text(x0 + 139, 49, stage, 19, "ink", 650, "middle")
            g.box(x0 + 15, 65, 247, 47, 12, bg)
            g.text(x0 + 139, 96, value + "   ·   " + label, 22, fg, 720, "middle")
            g.text(x0 + 139, 145, col + "   " + coord, 18, "note", 500, "middle")
            if i < 2:
                g.path(f"M{x0 + 284} 90h14m-6-6 6 6-6 6", "note", 2.5)
    bottom = ("版本不符，停止写入" if zh else "Stale write blocked") + "  ·  " + x["guard"]
    g.text(w // 2, h - 23, bottom, 16 if mobile else 21, "berry", 660, "middle")
    return g.svg()


def verified_pipeline(report, zh, mobile):
    """Follow one real job from raw JSONL to its bounded CLI receipt."""
    from statistics import median

    case = report["large"]
    samples = case["samples"]["pipeline"]
    mib = 1024 ** 2
    if (not report["verified"] or not samples or not case["ranges"]
            or case["source_bytes"] % mib or case["selected_bytes"] % mib
            or not all(0 < row["reply_tokens"] <= 256 for row in samples)):
        raise ValueError("Missing verified pipeline samples")
    source = f'{case["source_bytes"] // mib} MiB'
    output = f'{case["selected_bytes"] // mib} MiB'
    receipt = f'{median(row["reply_tokens"] for row in samples):g} tokens'
    count = f'{case["ranges"]:,}'
    labels = [
        ("本地 JSONL" if zh else "Local JSONL", source,
         "按状态码筛选" if zh else "Filter by status", "sky", "blue"),
        ("原样导出" if zh else "Original bytes", output,
         f"{count} 段原文" if zh else f"{count} source spans", "rose", "berry"),
        ("核验回执" if zh else "Verified receipt", receipt,
         "回读原文，逐字节相符" if zh else "Source bytes match", "honey", "amber"),
    ]
    title = "筛选、导出、核验，只需一次调用" if zh else "Filter, export and verify in one call"
    desc = " / ".join(" · ".join(row[:3]) for row in labels)
    w, h = (404, 410) if mobile else (920, 244)
    g = Art(w, h, title, desc)
    g.text(w // 2, 34 if mobile else 39, title, 19 if mobile else 25, "ink", 700, "middle")
    for i, (label, value, info, bg, fg) in enumerate(labels):
        x, y = (16, 50 + 114 * i) if mobile else (18 + 308 * i, 58)
        cw, ch = (372, 96) if mobile else (268, 138)
        g.box(x, y, cw, ch, 16, "card", "line")
        a, b = x + 17, y + (23 if mobile else 16)
        g.box(a, b, 50, 50, 14, bg)
        if i == 0:
            g.path(f"M{a+14} {b+10} h15 l8 8 v22 h-23 z M{a+29} {b+10} v9 h8", fg, 2.2)
            for dy in (25, 31):
                g.path(f"M{a+20} {b+dy} h11", fg, 2.3)
        elif i == 1:
            for j in range(3):
                g.box(a + 11, b + 11 + j * 11, 28, 6, 3, fg if j != 1 else "pink")
        else:
            g.path(f"M{a+11} {b+26} l10 10 18 -22", fg, 4.5)
        if mobile:
            g.text(x + 82, y + 24, label, 16, fg)
            g.text(x + 82, y + 54, value, 26, "ink", 700)
            g.text(x + 82, y + 80, info, 16, "note", 500)
            if i < 2:
                g.path(f"M202 {y+99} v11 m-5 -5 l5 5 5 -5", "note", 2)
        else:
            g.text(x + 79, y + 48, label, 20, fg)
            g.text(x + 21, y + 94, value, 31, "ink", 700)
            g.text(x + 21, y + 121, info, 18, "note", 500)
            if i < 2:
                g.path(f"M{x+277} 127 h21 m-7 -7 l7 7 -7 7", "note", 2.8)
    n = len(samples)
    footer = (f"CLI 回执中位数 · {n} 轮 · o200k_base" if zh else
              f"Median CLI reply · {n} runs · o200k_base")
    g.text(w // 2, h - (13 if mobile else 17), footer, 14 if mobile else 17, "note", 500, "middle")
    return g.svg()


def illustrations():
    def load(name):
        return json.loads((ROOT / "examples" / f"{name}-v0.7.1.json").read_bytes())

    pipeline = json.loads((ROOT / "examples/pipelines-v0.8.0-dev.1.json").read_bytes())
    data = load("handoff")
    cases = load("edge-cases")
    docs, tasks, full = load("compare-documents"), load("cli-tasks"), load("full-read")
    for zh in (True, False):
        for mobile in (True, False):
            suffix = ".mobile" * mobile + ".zh-CN" * zh + ".svg"
            yield "pipeline" + suffix, verified_pipeline(pipeline, zh, mobile)
            yield "moving" + suffix, moved(cases, zh, mobile)
            yield "delivery" + suffix, delivery(data, zh, mobile)
            yield "comparisons" + suffix, comparisons(docs, tasks, full, zh, mobile)
