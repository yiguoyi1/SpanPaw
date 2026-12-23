"""Compare ordinary requests to two local SpanPaw builds on the same synthetic files."""
from __future__ import annotations

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import random
import subprocess
import tempfile

from compare import server


def check(old, new, root, large, seed):
    rng = random.Random(seed)
    counts = Counter()

    def probe(method, **args):
        # A cursor contains source-version information. Both processes read
        # one file, then receive the same cursor and original selection.
        for _ in range(2):
            frames = [call("io_" + method, args) for call in (before, after)]
            if frames[0] != frames[1]:
                raise ValueError((method, args, frames[0][:512], frames[1][:512]))
            reply = json.loads(frames[0])["result"]
            if "structuredContent" not in reply:
                if not reply["isError"]:
                    raise ValueError(reply)
                counts["tiny"] += 1
                return
            data = reply["structuredContent"]
            text = reply["content"][0]["text"]
            if json.loads(text) != data or len(text.encode()) + 1 > args.get("max_bytes", 8192):
                raise ValueError((method, args, text[:512]))
            counts[data["state"]] += 1
            if data["state"] != "more":
                return
            args["cursor"] = data["next"]

    def raw(name, lines, *extra):
        outputs = []
        for exe in (old, new):
            command = [exe, "write", "-", "--from", name, "--lines", lines, "--receipt", *extra]
            result = subprocess.run(command, cwd=root, capture_output=True, timeout=90)
            outputs.append((result.returncode, result.stdout, result.stderr))
        if outputs[0] != outputs[1]:
            raise ValueError((name, lines, extra, "raw output differs"))
        counts["raw"] += 1

    with server(old, root, frames=True) as before, server(new, root, frames=True) as after:
        for codec in ["utf-8", "utf-16-le", "utf-16-be"]:
            def save(name, content):
                data = ("\ufeff" + content).encode(codec)
                (root / name).write_bytes(data)
                return len(data)

            line = "worker-123 中文 进度 🚀 \u010a\u0a00 \t\"quote\"\\ end\r\n"
            rows = 30000
            length = save("job.log", line * rows + "FINAL")
            save("other.log", line * (rows - 2) + "changed\n" + line + "FINAL!")
            probe("search", resource="job.log", contains="FINAL")
            for start in [1, 1234, 14009, rows - 3, rows, rows + 2]:
                selection = f"{start}-{start + 5}"
                probe("read", resource="job.log", lines=selection, limit=2)
                probe("read", resource="job.log", lines=selection, max_scan_bytes=65535)
            for view in ["bytes", "lines"]:
                for size in [260, 512, 8192]:
                    probe("diff", resource="job.log", other="other.log", view=view, max_bytes=size)
            for _ in range(40):
                probe("search", resource="job.log", contains=rng.choice(["🚀", "FINAL", "absent"]),
                      max_scan_bytes=rng.choice([500, 65537, length]),
                      max_bytes=rng.choice([120, 340, 1400]), max_tokens=rng.choice([60, 127, 260]))
            raw("job.log", "2-29001")
            raw("job.log", "2-29001", "--max-input-bytes", "200001")
            raw("job.log", f"{rows}-{rows + 2}")
            # Move a newline and restore the old mtime on the same object.
            path = root / "job.log"
            saved = path.stat()
            save("job.log", line.replace("wo", "w\n", 1) + line * (rows - 1) + "FINAL")
            os.utime(path, ns=(saved.st_atime_ns, saved.st_mtime_ns))
            probe("read", resource=path.name, lines=f"{rows}-{rows + 2}")

            for sep, ext in [(",", "csv"), ("\t", "tsv")]:
                name = "data." + ext
                header = f"id{sep}message\r\n"
                item = f'1{sep}"worker, ""hello""\r\n你好 completed"\r\n'
                save(name, header + item * rows + f"2{sep}done")
                probe("query", resource=name, where=["id > 1.00"], select=["message"])
                probe("read", resource=name, rows=f"{rows}-{rows + 1}", limit=1)
                probe("read", resource=name, lines=f"{rows}-{rows + 1}")
                probe("query", resource=name, rows=str(rows), max_scan_bytes=30000)
                for bad in ['"unterminated', 'a"b', '"a"b', 'a' + sep + 'extra']:
                    save(name, header + item * 3 + f"1{sep}{bad}")
                    probe("query", resource=name, where=["id > 3"])

            for value in ['{"x":0,"x":1}', '{"x":"\\u4e2d"}', '{"x":[]}', '{"x":1e9}',
                          '{"x":1,"y":"\\ud800"}', '{"x":1,"y":[1,]}', 'true', '{', '']:
                save("data.jsonl", '{"x":1}\n' + value + '\n{"x":2}\n')
                probe("query", resource="data.jsonl", where=["x > 4"])
                probe("read", resource="data.jsonl", rows="3")
            skip = '{"n":17,"msg":"\\u4e2d","v":[true,null]},' * 2000
            save("tree.json", '{"a/b":[' + skip + '{"~":false,"~":true}]}')
            for key in ["/a~1b/2000/~0", "/a~1b/0/v/1", "/a~1b/01", "/a~1b/199"]:
                probe("read", resource="tree.json", path=key)
            save("tree.json", '{"a/b":[' + skip + '{"~":0}],"later":"\\ud800"}')
            probe("read", resource="tree.json", path="/a~1b/2000/~0")

            if large:
                count = 40 * 1024 * 1024 // len(line.encode(codec))
                save("large.log", line * count + "FINAL")
                probe("search", resource="large.log", contains="FINAL")
                probe("search", resource="large.log", contains="absent")
                probe("read", resource="large.log", lines=f"{count-2}-{count+1}")
                raw("large.log", f"{count-2}-{count+1}")
                with (root / "large.log").open("r+b") as f:
                    f.seek(9 * 1024 * 1024)
                    f.write({"utf-8": b"\xff", "utf-16-le": b"\x00\xd8",
                             "utf-16-be": b"\xd8\x00"}[codec])
                probe("search", resource="large.log", contains="absent")

        (root / "blob.bin").write_bytes(rng.randbytes(2 * 1024 * 1024))
        (root / "text.log").write_bytes(('文本🚀 "a"\t \x01' * 1000 + "\n").encode() * 40)
        for name, view in [("blob.bin", "bytes"), ("text.log", "lines")]:
            for _ in range(60):
                probe("read", resource=name, view=view, max_bytes=rng.choice([320, 900, 4096, 1048576]),
                      max_tokens=rng.choice([60, 128, 240, 4096, 12000]))
        probe("read", resource=".", limit=3)
    raw_count = counts.pop("raw")
    print(json.dumps({"matching_frames": sum(counts.values()), "matching_transfers": raw_count,
                      "states": counts, "seed": seed, "large": large}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--seed", type=int, default=20261222)
    parser.add_argument("--large", action="store_true", help="Include large uncapped file scans")
    options = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="spanpaw-parity-", dir=options.temp_dir) as folder:
        check(options.before.resolve(strict=True), options.after.resolve(strict=True),
              Path(folder), options.large, options.seed)
