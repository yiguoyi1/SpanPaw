"""Recover the latest failure from a generated 128 MiB log under a 4 KiB scan cap.

Use --small for a 1 MiB smoke test. Optionally check the last three lines
of a complete ripgrep context search with --rg rg. No model is involved.
"""

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import tempfile

from check_workflow import check, run


SAMPLE = Path(__file__).resolve().parents[1] / "examples/build.log"
MIB = 1 << 20
CAP = 4096


def generate(path, blocks):
    head = b"INFO earlier\nERROR earlier\nINFO retry\n"
    line = b"INFO done\n"
    chunk = (head + line * (MIB // len(line)))[:MIB - 1] + b"\n"
    sample = SAMPLE.read_bytes()
    lines = sample.splitlines(keepends=True)
    check(len(lines) == 6 and lines[3].startswith(b"ERROR "), "Unexpected log fixture")
    with path.open("xb") as out:
        for _ in range(blocks - 1):
            out.write(chunk)
        out.write(chunk[:MIB - len(sample) - 1] + b"\n" + sample)
    check(path.stat().st_size == blocks * MIB, "Wrong input size")
    return lines, blocks * MIB - len(sample)


def replay(root, binary, blocks, rg):
    source = root / "app.log"
    lines, base = generate(source, blocks)
    start = base + len(b"".join(lines[:2]))
    expected = b"".join(lines[2:5])
    end = start + len(expected)

    def search(needle, code):
        return json.loads(run(root, [
            binary, "search", source.name, "--contains", needle, "--reverse", "--first",
            "--context", "1", "--compact", "--max-scan-bytes", str(CAP), "--max-tokens", "180",
        ], code))

    page = search("ERROR", 0)
    check(page["state"] == "done" and page["first"] and page["version"], page)
    item, = page["items"]
    context = item["context"]
    check(item["at"]["from_end"] == 3 and not item["truncated"], item)
    check((context["start"], context["end"]) == (start, end), "Window shifted")
    shown = [*context["before"], item["value"], *context["after"]]
    check(shown == expected.decode().splitlines(), "Wrong line ordering")

    def save(name, code):
        return json.loads(run(root, [
            binary, "write", name, "--from", source.name, "--bytes", f"{start}:{end}",
            "--if-source-version=" + page["version"], "--expect-bytes", str(len(expected)),
        ], code))

    receipt = save("incident.log", 0)
    check(receipt["committed"] and receipt["bytes_written"] == len(expected), receipt)
    check((root / "incident.log").read_bytes() == expected, "Saved bytes differ")
    partial = search("ERROR earlier", 5)
    check(partial["state"] == "partial" and not partial["items"], partial)
    result = {"input_bytes": source.stat().st_size, "max_scan_bytes": CAP,
              "from_end": item["at"]["from_end"], "start": start, "end": end,
              "saved_bytes": len(expected), "saved_sha256": hashlib.sha256(expected).hexdigest(),
              "outside_window": partial["state"]}
    if rg:
        raw = run(root, [rg, "--no-config", "--no-heading", "--no-filename", "--color", "never",
                         "--no-line-number", "-F", "-C", "1", "--no-context-separator",
                         "--", "ERROR", source.name])
        check(raw.splitlines()[-3:] == expected.splitlines(), "ripgrep context differs")
        result["rg_last_window_matches"] = True
    with source.open("ab") as out:
        out.write(b"INFO appended\n")
    stale = save("stale.log", 4)
    check(stale["error"]["code"] == "VERSION_CONFLICT" and not stale["committed"], stale)
    check(not (root / "stale.log").exists(), "Stale file was created")
    result["changed_source"] = stale["error"]["code"]
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--small", action="store_true")
    parser.add_argument("--rg", help="Optional path or command for ripgrep")
    args = parser.parse_args()
    binary = args.executable.resolve(strict=True)
    rg = shutil.which(args.rg) if args.rg else None
    if args.rg and not rg:
        parser.error("Cannot find ripgrep")
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-log-") as folder:
        result = replay(Path(folder), binary, 1 if args.small else 128, Path(rg).resolve() if rg else None)
    print(json.dumps(result, indent=2))
