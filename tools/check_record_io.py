"""Cross-check SpanPaw counts, locations, continuation files and byte exports.

Optional development check using Python 3.9+ and its standard library.
SpanPaw parses CSV and TSV in Rust without invoking this script.
All inputs and outputs are disposable.
"""

from __future__ import annotations

import argparse
import csv
import io
import json
from pathlib import Path
import random
import subprocess
import tempfile


def require(condition, detail):
    if not condition:
        raise AssertionError(detail)


def fixtures(kind, seed, size, separator=None, no_header=False, codec="utf-8"):
    rng = random.Random(seed)
    header = ""
    delimiter = separator or ("," if kind == "csv" else "\t")
    if kind in ("csv", "tsv") and not no_header:
        header = delimiter.join(("id", "state", "note")) + "\r\n"
    records = []
    for i in range(1, size + 1):
        match = i % 7 == 2 or i in (size - 1, size) or (no_header and i == 1)
        pad = rng.choice([1, 5, 35, 201])
        if i in (2, 9, 15, size) or (no_header and i == 1):
            pad = rng.choice([32763, 65534, 65535, 65537, 131105])
        scripts = {"gbk": ("中文世界", "缓存故障", "αβγ"),
                   "windows-1252": ("café €", "ö ’", "façade")}
        text = rng.choice([*scripts.get(codec, ("中文🚀", "🧵", "αβγ")), 'quoted, "field"', "xx/yy\tzz", "a"])
        note = "x" * pad + text
        ending = "\r\n" if rng.randrange(2) else "\n"
        if kind in ("csv", "tsv"):
            # Exercise all three terminators together on the --dialects path.
            if no_header or separator:
                ending = ("\r", "\r\n", "\n")[(i - 1) % 3]
                note += "\rinside"
            buf = io.StringIO(newline="")
            # Force quoting for embedded CR, LF and delimiters even if the
            # record itself happens to use an LF terminator.
            writer = csv.writer(buf, delimiter=delimiter, lineterminator="\r\n")
            if separator:
                note += separator + '"quoted"'
            writer.writerow([f"{i:05d}", "failed" if match else "ok",
                             f"failed\r\n{note}\nend"])
            row = buf.getvalue()[:-2]
        elif kind == "jsonl":
            flag = False if match else rng.choice(["false", None, 0, True])
            row = json.dumps({"id": i, "a/b": [{"~ok": flag}], "note": note,
                              "a.b": "failed"}, ensure_ascii=False)
        else:
            row = note + (" danger HIT tail" if match else " OK")
        records.append(row + (ending if i < size else ""))
    return header, records


def chosen(kind, text, separator=None, no_header=False):
    if kind in ("csv", "tsv"):
        rows = csv.DictReader(io.StringIO(text, newline=""),
                              fieldnames=["id", "state", "note"] if no_header else None,
                              delimiter=separator or ("," if kind == "csv" else "\t"))
        return [i for i, row in enumerate(rows, 1) if row["state"] == "failed"]
    if kind == "jsonl":
        return [i for i, row in enumerate(text.splitlines(), 1)
                if json.loads(row)["a/b"][0]["~ok"] is False]
    return [i for i, row in enumerate(text.splitlines(), 1) if "HIT" in row]


def check(binary, directory, kind, codec, bom, seed, size, separator=None, no_header=False):
    src = "data." + kind
    header, rows = fixtures(kind, seed, size, separator, no_header, codec)
    marker = "\ufeff" if bom else ""
    data = (marker + header + "".join(rows)).encode(codec)
    (directory / src).write_bytes(data)
    decoded = data.decode(codec).removeprefix("\ufeff")
    keys = chosen(kind, decoded, separator, no_header)
    require(keys, "No selections in fixture")
    initial = (marker + header).encode(codec) if header else b""
    start = len(initial)
    locations, parts = [], []
    for i, line in enumerate(rows, 1):
        raw = ((marker if not header and i == 1 else "") + line).encode(codec)
        if i in keys:
            unit = "line" if kind == "log" else "row"
            locations.append({unit: i, "start": start, "end": start + len(raw)})
            parts.append(raw)
        require(data[start:start + len(raw)] == raw, "Fixture position drift")
        start += len(raw)
    require(start == len(data), "Fixture length mismatch")

    def cli(*args, code=0):
        out = subprocess.run([binary, *args], cwd=directory, capture_output=True, timeout=20)
        require(out.returncode == code and not out.stderr,
                (kind, codec, args[:7], out.returncode, out.stdout[:350], out.stderr[:120]))
        return json.loads(out.stdout)

    hints = ["--encoding", codec] if not bom and codec != "utf-8" else []
    if separator:
        hints.extend(["--delimiter", separator])
    if no_header:
        hints.append("--no-header")
    state = "col2" if no_header else "state"
    filters = {
        "log": ["--contains", "HIT"],
        "jsonl": ["--pointers", "--where", "/a~1b/0/~0ok === false"],
    }.get(kind, ["--where", f"{state} = failed"])
    filters.extend(hints)
    base = ["search" if kind == "log" else "query", src, *filters]
    counter = cli(*base, "--count", "--compact")
    require(counter["exact"] and counter["count"] == len(keys), counter)
    partial = cli(*base, "--count", "--max-scan-bytes", str(len(data) // 2), code=5)
    require(not partial["exact"] and partial["count"] <= len(keys), partial)
    items = []
    call = [*base, "--compact", "--locations", "--limit", "3",
            "--max-tokens", "180", "--max-bytes", "550"]
    for i in range(1, len(keys) + 2):
        path = f"next-{i}.spanpaw"
        page = cli(*call, "--save-next", path)
        require(page["version"] == counter["version"], page)
        require(all(set(item) == {"at"} for item in page["items"]), "Value in locations")
        items.extend(item["at"] for item in page["items"])
        if page["state"] == "done":
            require(not (directory / path).exists(), "Extra bookmark at EOF")
            break
        require(page["state"] == "more" and (directory / path).is_file(), page)
        call = ["next", path]
    require(items == locations, (codec, kind, items, locations))

    if kind == "log":
        newest = cli(*base, "--reverse", "--first", "--snippet", "4", "--compact")
        item, = newest["items"]
        at = locations[-1]
        require(item["at"] == {"from_end": size - at["line"] + 1,
                               "start": at["start"], "end": at["end"]}, item)
        hit = item["hit"]
        require(data[hit["start"]:hit["end"]] == "HIT".encode(codec), item)
        raw_line = rows[at["line"] - 1].rstrip("\r\n")
        pos = raw_line.index("HIT")
        require(item["value"] == raw_line[max(0, pos - 4):pos + 7], item)
        # Use short, distinct neighbors around a match in a separate sample.
        message = "é HIT error" if codec == "windows-1252" else "新 HIT error"
        mini = ["past", "before", message, "after", "ending"]
        around = marker + "\r\n".join(mini)
        (directory / "incident.log").write_bytes(around.encode(codec))
        page = cli("search", "incident.log", "--contains", "HIT", "--first", "--reverse",
                   "--context", "1", "--compact", "--max-tokens", "180", *hints)
        context = page["items"][0]["context"]
        require(context["before"] == [mini[1]] and context["after"] == [mini[3]], context)
        sliced = around.encode(codec)[context["start"]:context["end"]]
        require(sliced == ("\r\n".join(mini[1:4]) + "\r\n").encode(codec), "Context byte drift")
    else:
        bounds = (2, min(15, size))
        chunk = "".join(rows[bounds[0] - 1:bounds[1]]).encode(codec)
        copied = cli("write", "range", "--from", src, "--rows", f"{bounds[0]}-{bounds[1]}",
                     "--if-source-version=" + counter["version"], *hints)
        require((directory / "range").read_bytes() == chunk, (codec, kind, "range drift"))
        at = copied["at"]
        require(data[at["start"]:at["end"]] == chunk, "Range differs from receipt")
        if kind in ("csv", "tsv"):
            require(counter["header"] == (not no_header) and
                    counter["delimiter"] == (separator or ("," if kind == "csv" else "\t")), counter)
            info = cli("inspect", src, "--fields", *hints)
            expected_names = ["col1", "col2", "col3"] if no_header else ["id", "state", "note"]
            require(info["fields"] == {name: ["string"] for name in expected_names}, info)
            counts = cli("query", src, "--count-by", state, "--limit", "1", *hints)
            require(counts["count"] == len(rows) and counts["distinct"] == 2
                    and counts["other"] == len(keys) and counts["exact"]
                    and counts["items"] == [{"value": "ok", "count": len(rows) - len(keys)}], counts)
        else:
            # Reuse the same data in a formatted document with escaped keys.
            objects = [line.rstrip("\r\n") for line in rows]
            label = {"gbk": "猫", "windows-1252": "été"}.get(codec, "猫😀")
            before = marker + '{"note":"' + label + '","report/1":[\r\n  '
            src_doc = before + ",\n  ".join(objects) + '\r\n]}\n'
            payload = src_doc.encode(codec)
            (directory / "doc.json").write_bytes(payload)
            query = cli("query", "doc.json", "--array", "/report~11", *filters,
                        "--count-by", "/a~1b/0/~0ok", "--compact")
            require(query["exact"] and query["count"] == len(keys)
                    and query["items"] == [{"value": False, "count": len(keys)}], query)
            index = keys[-1] - 1
            path = f"/report~11/{index}"
            copy = cli("write", "node", "--from", "doc.json", "--path", path, *hints)
            target = objects[index].encode(codec)
            require((directory / "node").read_bytes() == target, "JSON node drift")
            at = copy["at"]
            require(payload[at["start"]:at["end"]] == target, at)
            read = cli("read", "doc.json", "--path", path, "--offsets", "--max-bytes", "512", *hints)
            returned = read["fragment"] if "fragment" in read else read["items"][0]
            require(returned["at"] == at, "Read and copy disagree")

    branch = ["--from", src, *filters, "--if-source-version=" + counter["version"]]
    mismatch = cli("write", "ambiguous", *branch, code=4)
    require(mismatch["error"]["code"] == "MATCH_COUNT" and not mismatch["committed"], mismatch)
    limited = cli("write", "partial", *branch, "--all-matches", "--max-scan-bytes",
                  str(len(data) // 2), code=5)
    require(limited["error"]["code"] == "SCAN_LIMIT" and not limited["committed"], limited)
    expected = b"".join(parts)
    report = cli("write", "exact", *branch, "--expect-matches", str(len(parts)),
                 "--expect-bytes", str(len(expected)), "--max-input-bytes", str(len(expected)))
    require(report["matches"] == len(parts) and report["committed"], report)
    require((directory / "exact").read_bytes() == expected, (codec, kind, "wrong bytes"))
    if no_header or separator:
        for receipt in (copied, report):
            require(receipt["format"] == kind and receipt["header"] is False and
                    receipt["delimiter"] == counter["delimiter"] and
                    receipt.get("encoding", "utf-8") == codec, receipt)
    if header:
        full = cli("write", "with-header", *branch, "--all-matches", "--include-header")
        if separator:
            require(full["header"] is True and full["delimiter"] == separator, full)
        require((directory / "with-header").read_bytes() == initial + expected, "Header drift")
    with (directory / src).open("ab") as file:
        file.write("\n".encode(codec))
    stale = cli("write", "stale", *branch, "--all-matches", code=4)
    require(stale["error"]["code"] == "VERSION_CONFLICT" and not stale["committed"], stale)
    for name in ["ambiguous", "partial", "stale"]:
        require(not (directory / name).exists(), f"Created {name}")
    require(not list(directory.glob(".spanpaw-*")), "Leaked a staging file")
    return len(data), len(items), len(expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--seed", type=int, default=71)
    parser.add_argument("--dialects", action="store_true",
                        help="Also verify headerless rows, custom separators and mixed line endings")
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--rows", type=int, default=55)
    args = parser.parse_args()
    if args.rows < 16 or args.rounds < 1:
        parser.error("Use at least 16 rows and one round")
    binary = args.executable.resolve(strict=True)
    csv.field_size_limit(8 * 1024 * 1024)
    total = {"cases": 0, "bytes": 0, "ranges": 0, "exported_bytes": 0}
    cases = [(kind, None, False) for kind in ("csv", "tsv", "jsonl", "log")]
    if args.dialects:
        cases.extend([("csv", ";", False), ("csv", ";", True),
                      ("tsv", "|", True), ("tsv", None, True)])
    for i in range(args.rounds):
        for kind, separator, no_header in cases:
            for codec in ["utf-8", "utf-16le", "utf-16be", "gbk", "gb18030", "windows-1252"]:
                for bom in ((False, True) if codec.startswith("utf-") else (False,)):
                    with tempfile.TemporaryDirectory(dir=args.temp_dir) as folder:
                        n, count, saved = check(binary, Path(folder), kind, codec, bom,
                                                args.seed + i, args.rows, separator, no_header)
                    total["cases"] += 1
                    total["bytes"] += n
                    total["ranges"] += count
                    total["exported_bytes"] += saved
    print(json.dumps(total, sort_keys=True))


if __name__ == "__main__":
    main()
