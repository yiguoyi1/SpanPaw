"""End-to-end pagination over one nested JSON array, with a resident Python baseline.

Each sequence starts with a fresh, initialized worker. Time from writing the
request through parsing the response. The Python baseline parses once, retains
the document and serves slices over the same stdio framing. It is specific to
this projection and does not implement file permissions or source locations.
"""
from __future__ import annotations

import argparse
import hashlib
import inspect
import json
import os
import platform
import random
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from compare_pipelines import Server, encode, peak_working_set, process_counters, summary

HEAD = b'{"info":"page benchmark","rows":[\r\n'
STEP = 1024


def fixture(path, rows):
    with path.open("xb") as f:
        f.write(HEAD)
        for i in range(rows):
            record = b' {"id":%d,"status":%d,"msg":"' % (i, 503 if i % 13 == 0 else 200)
            f.write(record.ljust(STEP - 5, b"x") + b'"}')
            f.write(b',\r\n' if i < rows - 1 else b'\r\n')
        f.write(b'], "after":[2,3]}')


def python_worker():
    import json
    import os
    import sys
    rows = None
    for raw in sys.stdin.buffer:
        message = json.loads(raw)
        if "id" not in message:
            continue
        if message["method"] == "initialize":
            result = {}
        else:
            args = message["params"]["arguments"]
            file = args["resource"]
            info = os.stat(file)
            stamp = (info.st_ino, info.st_mtime_ns, info.st_size)
            if rows is None:
                with open(file, encoding="utf8") as f:
                    rows = json.load(f)["rows"]
                current = stamp
            assert current == stamp
            first = int(args.get("cursor", 0))
            end = first + args["limit"]
            data = [{"at": {"row": i}, "value": {"id": row["id"], "status": row["status"]}}
                    for i, row in enumerate(rows[first:end], start=first + 1)]
            more = end < len(rows)
            result = {"structuredContent": {"state": "more" if more else "done", "version": str(stamp[1]),
                                            "items": data, "next": str(end) if more else None, "v": 1}}
        response = {"jsonrpc": "2.0", "id": message["id"], "result": result}
        print(json.dumps(response, separators=(",", ":")), flush=True)


class Reader(Server):
    def __init__(self, exe, root, baseline):
        if baseline:
            script = inspect.getsource(python_worker) + "\npython_worker()"
            args = [sys.executable, "-B", "-I", "-S", "-c", script]
        else:
            args = [exe, "mcp", "--root", ".", "--tools", "query", "--structured-only"]
        self.child = subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.seq = 0


def sequence(exe, root, rows, pages, limit, group):
    args = {"resource": "events.json", "array": "/rows", "limit": limit, "max_bytes": 131072,
            "compact": True, "select": ["id", "status"]}
    if group == "spanpaw_offsets":
        args["offsets"] = True
    durations = []
    digest = hashlib.sha256()
    with Reader(exe, root, group == "python_cached") as server:
        before = process_counters(server.child)
        for page in range(pages):
            start = time.perf_counter_ns()
            _, body = server.call("query", args)
            durations.append((time.perf_counter_ns() - start) / 1e6)
            # A separate oracle checks every projected value and raw location.
            size = min(limit, rows - page * limit)
            assert len(body["items"]) == size
            for i, item in enumerate(body["items"], start=page * limit):
                at = {"row": i + 1}
                if group == "spanpaw_offsets":
                    pos = len(HEAD) + STEP * i
                    at.update(start=pos + 1, end=pos + STEP - 3)
                assert item == {"at": at, "value": {"id": i, "status": 503 if i % 13 == 0 else 200}}
                digest.update(encode(item["value"]))
            if page == 0:
                stamp = body["version"]
            assert stamp and body["version"] == stamp
            if (page + 1) * limit < rows:
                assert body["state"] == "more" and body["next"]
                args["cursor"] = body["next"]
            else:
                assert body["state"] == "done" and not body.get("next")
        stats = {"total_ms": sum(durations), "first_ms": durations[0]}
        if before is not None:
            after = process_counters(server.child)
            stats.update({key: after[key] - before[key] for key in before})
            stats["peak_working_set"] = peak_working_set(server.child)
    return stats, durations[1:], digest.hexdigest()


def compare(opts, root, rows, pages, limit):
    groups = ("python_cached", "spanpaw", "spanpaw_offsets")
    samples = {name: [] for name in groups}
    later = {name: [] for name in groups}
    rng = random.Random(2049 + limit)
    digest = None
    for iteration in range(-opts.warm, opts.rounds):
        order = list(groups)
        rng.shuffle(order)
        for name in order:
            measured, tail, checksum = sequence(opts.exe, root, rows, pages, limit, name)
            if digest is None:
                digest = checksum
            assert digest == checksum
            if iteration >= 0:
                samples[name].append(measured)
                later[name].extend(tail)
    report = {"pages": pages, "limit": limit, "projected_rows": min(rows, pages * limit),
              "projection_sha256": digest, "groups": {}}
    for name in groups:
        series = samples[name]
        metrics = {key: summary([s[key] for s in series]) for key in series[0]}
        tail = summary(later[name])
        tail["observations"] = len(tail.pop("samples"))
        metrics["subsequent_ms"] = tail
        report["groups"][name] = metrics
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--mib", type=int, default=30)
    parser.add_argument("--rounds", type=int, default=11)
    parser.add_argument("--warm", type=int, default=1)
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--output", type=Path)
    opts = parser.parse_args()
    if not __debug__:
        parser.error("Run with assertions enabled to verify every page")
    if not 2 <= opts.mib <= 31 or opts.rounds < 1 or opts.warm < 0:
        parser.error("Use 2..31 MiB, positive rounds and nonnegative warmups")
    if "SPANPAW_NO_CACHE" in os.environ:
        parser.error("Unset SPANPAW_NO_CACHE to measure verified session continuations")
    opts.exe = opts.exe.resolve(strict=True)
    version = subprocess.check_output([opts.exe, "--version"]).decode().splitlines()[0]
    report = {"versions": {"exe": version, "python": platform.python_version(),
                            "platform": platform.system() + "-" + platform.machine()},
              "sha256": hashlib.sha256(opts.exe.read_bytes()).hexdigest(),
              "warmups": opts.warm, "rounds": opts.rounds, "rows": opts.mib * 1024}
    with tempfile.TemporaryDirectory(dir=opts.temp_dir, prefix="spanpaw-pages-") as temp:
        root = Path(temp).resolve()
        path = root / "events.json"
        rows = report["rows"]
        fixture(path, rows)
        report["source_bytes"] = path.stat().st_size
        report["cases"] = [compare(opts, root, rows, 100, 1),
                           compare(opts, root, rows, 100, 20),
                           compare(opts, root, rows, rows // 256, 256)]
    data = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    if opts.output:
        opts.output.write_bytes(data.encode("utf8"))
    else:
        print(data, end="")


if __name__ == "__main__":
    main()
