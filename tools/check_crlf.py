"""Compare raw byte positions on a CRLF copy of demo.cmd, without executing it.

Run with a trusted SpanPaw executable. Pass --jq PATH once per optional jq
binary. Only SpanPaw's invariants are required. Other tools may preserve or
translate newlines, depending on their version, platform and input mode.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def probe(root, exe, comparators):
    # .cmd files in a Git blob or source ZIP may have LF even on Windows.
    raw = (ROOT / "demo.cmd").read_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
    (root / "demo.cmd").write_bytes(raw)
    rows = raw.splitlines(keepends=True)
    last = rows[-1]
    start = len(raw) - len(last)
    marker = last.removesuffix(b"\r\n")

    def run(*args, data=b""):
        return subprocess.check_output(args, cwd=root, input=data, timeout=30)

    def stats(data):
        return {"bytes": len(data), "crlf": data.count(b"\r\n"),
                "last_line_start": data.rfind(marker), "exact": data == raw,
                "sha256": hashlib.sha256(data).hexdigest()}

    def cli(*args):
        return json.loads(run(exe, *args))

    line = cli("read", "demo.cmd", "--lines", str(len(rows)), "--offsets", "--compact")
    item, = line["items"]
    at = item["at"]
    full = cli("read", "demo.cmd", "--full", "--compact")
    copy = full["text"].encode("utf8")
    if (line["state"] != "done" or full["state"] != "done" or line["version"] != full["version"]
            or at != {"line": len(rows), "start": start, "end": len(raw)}
            or item["value"].encode("utf8") != marker or copy != raw):
        raise ValueError("Line or full read diverged from the original")
    receipt = cli("write", "last.txt", "--from", "demo.cmd", "--bytes", f"{at['start']}:{at['end']}",
                  "--if-source-version", line["version"], "--expect-bytes", str(len(last)))
    if not receipt["committed"] or (root / "last.txt").read_bytes() != last:
        raise ValueError("Byte range export diverged from source")
    report = {"platform": platform.system() + "-" + platform.machine(),
              "fixture": "demo.cmd", "line": len(rows), "original": stats(raw),
              "spanpaw": {"version": run(exe, "--version").decode().strip(), **stats(copy),
                          "range": [at["start"], at["end"]], "exported_bytes": len(last)},
              **({"jq": []} if comparators else {})}
    for path in comparators:
        entry = {"version": run(path, "--version").decode().strip(),
                 "binary_sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
        for flag in ("-bRs", "-Rs"):
            # Decode the JSON string before counting bytes. The final newline
            # of the jq output and JSON escaping never enter the measurement.
            named = json.loads(run(path, flag, ".", "--", "demo.cmd")).encode("utf8")
            piped = json.loads(run(path, flag, ".", data=raw)).encode("utf8")
            entry[flag] = {"path": stats(named), "stdin": stats(piped)}
        report["jq"].append(entry)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--jq", type=Path, action="append", default=[])
    parser.add_argument("--temp-dir", type=Path, default=os.getenv("TEST_TMPDIR"))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="spanpaw-crlf-") as folder:
        result = probe(Path(folder), args.exe.resolve(strict=True),
                       [p.resolve(strict=True) for p in args.jq])
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
