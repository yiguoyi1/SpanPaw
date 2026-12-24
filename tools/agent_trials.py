"""Prepare fresh offline tasks and grade exactly the files a client delivered.

The coordinator keeps this file, the seed, and all answers outside the task
root. No API is called. The scorer never executes a participant's output.
"""
import argparse
import json
from pathlib import Path
import stat
import sys


TASKS = {
    "incident": (
        "从 events.jsonl 筛选 http.status 在 500 到 599 之间的所有记录，按输入顺序生成两份独立文件 "
        "out/failures.jsonl 和 out/evidence.jsonl。每条保留原始字节，包括空格和原换行。不要补末尾换行。核验两份输出。",
        "Select all records in events.jsonl whose http.status is 500 through 599. Create two independent "
        "files out/failures.jsonl and out/evidence.jsonl in source order. Keep each selected record's original "
        "bytes, including spaces and line endings. Do not add a final newline. Verify both outputs.",
    ),
    "multiline": (
        "从 UTF-16LE 的 jobs.csv 筛选 status 等于 failed 的完整记录，注意跨行引号。按原顺序生成 "
        "out/report.csv（含原 BOM 和表头）及 out/rows.csv（无 BOM、无表头）。保留每条记录的原始字节并核对两份输出。",
        "Select complete records where status equals failed in UTF-16LE jobs.csv. Watch for quoted newlines. "
        "Create out/report.csv with the original BOM and header, and out/rows.csv with neither. Keep original "
        "record bytes and order. Verify both outputs.",
    ),
    "edit": (
        "先预览并核对 out/settings.json 的两处改动。授权在 out/before.json 留下原件的逐字节备份，"
        "并将 service.timeout 改为数字 45、service.region 改为字符串 canary。其他字节一律保持不变。核验修改和备份。",
        "Preview and check two changes in out/settings.json. You may save a byte-identical backup to "
        "out/before.json and update service.timeout to the number 45 and service.region to the string canary. "
        "Leave every other byte unchanged. Verify the edit and the backup.",
    ),
}


def fixture(case, seed):
    """Construct the input and oracle together, without using any candidate tool."""
    if case == "incident":
        raw = bytearray()
        hits = bytearray()
        for i in range(4096):
            code = (200, 429, 500, 600, 204, 503, 200, 599, 404)[(i + seed) % 9]
            last = i == 4095
            if last:
                code = 502
            row = ('{ "id": %d, "status": 503, "http": {"status": %d}, "note": "上海 %d" }'
                   % (2**53 + 1 + i + seed * 4096, code, i))
            data = row.encode() + (b"" if last else b"\r\n" if i % 3 else b"\n")
            raw.extend(data)
            if 500 <= code < 600:
                hits.extend(data)
        start = {"events.jsonl": bytes(raw)}
        return start, {**start, "out/evidence.jsonl": bytes(hits), "out/failures.jsonl": bytes(hits)}

    if case == "multiline":
        head = b"\xff\xfe" + "job,status,log\r\n".encode("utf-16le")
        raw, rows = bytearray(head), bytearray()
        for i in range(640):
            failed = (i * 7 + seed) % 19 < 6
            status = "failed" if failed else "done"
            text = f'job-{seed}-{i},{status},"batch, ""上海""\r\nfailed samples = {i % 7}"\r\n'
            data = text.encode("utf-16le")
            raw.extend(data)
            if failed:
                rows.extend(data)
        start = {"jobs.csv": bytes(raw)}
        return start, {**start, "out/report.csv": head + rows, "out/rows.csv": bytes(rows)}

    def config(timeout, region):
        return ('{\r\n  "seed": %d,\r\n  "service": { "timeout": %d, "region": "%s" },\r\n'
                '  "fallback": { "timeout": %d, "region": "beta" },\r\n'
                '  "factor": 1.2300, "label": "\\u4E0A\\u6D77"\r\n}\r\n'
                % (seed, timeout, region, 5 + seed % 27)).encode()
    initial = config(5 + seed % 27, "beta")
    return {"out/settings.json": initial}, {"out/settings.json": config(45, "canary"), "out/before.json": initial}


def ordinary(path, directory=False):
    info = path.lstat()
    check = stat.S_ISDIR if directory else stat.S_ISREG
    if getattr(info, "st_file_attributes", 0) & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0):
        return False
    return check(info.st_mode) and (directory or info.st_nlink == 1)


def grade(root, expected):
    """Only inspect the two known directories. Reject links, extra files and changed originals."""
    if not ordinary(root, True) or not ordinary(root / "out", True):
        return {"ok": False, "layout": False}
    actual = set()
    for directory in (root, root / "out"):
        for path in directory.iterdir():
            if directory == root and path.name == "out":
                continue
            actual.add(path.relative_to(root).as_posix())
    checks = {}
    for name, data in expected.items():
        path = root / name
        checks[name] = (name in actual and ordinary(path) and path.stat().st_size == len(data)
                        and path.read_bytes() == data)
    extras = len(actual.difference(expected))
    return {"ok": not extras and all(checks.values()), "files": checks, "unexpected": extras}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "grade"])
    parser.add_argument("case", choices=TASKS)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--seed", type=int, default=17)
    parser.add_argument("--lang", choices=["zh", "en"], default="zh")
    args = parser.parse_args()
    if not 0 <= args.seed <= 2**32 - 1:
        parser.error("Use a non-negative 32-bit seed")
    root = args.directory
    start, expected = fixture(args.case, args.seed)
    if args.action == "prepare":
        try:
            root.mkdir()
            (root / "out").mkdir()
            for name, payload in start.items():
                with (root / name).open("xb") as stream:
                    stream.write(payload)
        except OSError:
            parser.error("Choose a new directory under an existing writable parent")
        suffix = ("仅授权上述改动。保留输入，不留其他文件。" if args.case != "edit"
                  else "仅授权上述改动，不留其他文件。")
        if args.lang == "en":
            suffix = "Only these changes are authorized. Leave no additional files."
        print(TASKS[args.case][int(args.lang == "en")] + " " + suffix)
        return 0
    try:
        result = grade(root, expected)
    except OSError:
        result = {"ok": False, "read_error": True}
    print(json.dumps({"case": args.case, "seed": args.seed, **result}, separators=(",", ":")))
    return 0 if result["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
