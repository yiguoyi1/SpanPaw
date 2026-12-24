"""Compare equal file outcomes, including the shortest direct calls.

Use an empty disposable workspace under --temp-dir. No model, network service,
or source checkout modifications are required. Optional --tokens uses tiktoken.
"""
from __future__ import annotations

import argparse
import hashlib
import inspect
import json
import math
import os
import platform
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def encode(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode("utf8")


def duplicate_and_diff(first, second):
    import shutil

    with open(first, "rb") as src, open(second, "xb") as dst:
        shutil.copyfileobj(src, dst)
    with open(first, "rb") as a, open(second, "rb") as b:
        while True:
            x, y = a.read(65536), b.read(65536)
            if x != y:
                raise ValueError("Copies differ")
            if not x:
                break


def reference(source, first, second, job):
    # A fully scripted, single-call baseline. Preserve input bytes, bypass
    # reserialization and copy only complete records into exclusive new files.
    import json

    def matches(row):
        if job in ("log", "log_two"):
            return b"ERROR" in row
        record = json.loads(row)
        if job == "nested":
            record = record["http"]
        return record["status"] >= 500

    count = 0
    with open(source, "rb") as src, open(first, "xb") as dst:
        for row in src:
            if matches(row):
                dst.write(row)
                count += 1
    if job in ("two", "log_two"):
        duplicate_and_diff(first, second)
    elif job != "single":
        with open(first, "rb") as dst:
            checked = (sum(matches(row) for row in dst) if job == "log" else
                       sum(isinstance(json.loads(row), dict) for row in dst))
            if checked != count:
                raise ValueError("Count mismatch")
    return count


class Server:
    def __init__(self, exe, root, *, tools="query,search,write,diff,pipeline", allow_edit=False):
        args = [exe, "mcp", "--root", ".", "--write-root", "out", "--structured-only",
                "--tools", tools]
        if allow_edit:
            args.append("--allow-edit")
        self.child = subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.seq = 0

    def __enter__(self):
        self.send("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                 "clientInfo": {"name": "file-check", "version": "1"}})
        self.child.stdin.write(encode({"jsonrpc": "2.0", "method": "notifications/initialized"}) + b"\n")
        self.child.stdin.flush()
        return self

    def __exit__(self, *_):
        self.child.stdin.close()
        try:
            code = self.child.wait(timeout=30)
            if code:
                raise RuntimeError(f"MCP exited with code {code}")
        except subprocess.TimeoutExpired:
            self.child.kill()
            self.child.wait()
            raise
        finally:
            self.child.stdout.close()

    def send(self, method, params):
        self.seq += 1
        req = {"jsonrpc": "2.0", "id": self.seq, "method": method, "params": params}
        self.child.stdin.write(encode(req) + b"\n")
        self.child.stdin.flush()
        frame = json.loads(self.child.stdout.readline())
        assert frame["id"] == self.seq and "result" in frame, frame
        return frame["result"]

    def call(self, op, args):
        params = {"name": "io_" + op, "arguments": args}
        response = self.send("tools/call", params)
        assert not response.get("isError"), response
        return params, response["structuredContent"]


def fixture(root, rows, log, nested=False):
    name = "events.log" if log else ("nested.jsonl" if nested else "events.jsonl")
    data = bytearray()
    hits = bytearray()
    for i in range(rows):
        selected = i % 16 == 0
        if log:
            row = f"{i:08d} {'ERROR' if selected else 'DEBUG'} ".encode()
            row = row.ljust(255, b"z") + b"\n"
        else:
            # Fixed width, LF, whitespace and an integer outside binary64's
            # consecutive integer range. All implementations retain the raw row.
            row = b'{ "id":' + str(9007199254740993 + i).encode()
            status = b'"status":' + (b"503" if selected else b"200")
            if nested:
                status = b'"http":{' + status + b'}'
            row += b', ' + status + b', "text":"'
            row = row.ljust(252, b"x") + b'" }\n'
        assert len(row) == 256
        data += row
        if selected:
            hits += row
    (root / name).write_bytes(data)
    return name, bytes(hits)


def pipeline(job, source, first, second):
    pick = {"id": "hits", "op": "query", "resource": source,
            "where": ["status>=500"], "return": "ref"}
    check = {"id": "check", "op": "query", "resource": first,
             "count": True, "expect_count": "hits"}
    if job == "nested":
        pick.update(pointers=True, where=["/http/status>=500"])
    if job in ("log", "log_two"):
        del pick["where"]
        pick.update(op="search", contains="ERROR")
        check.update(op="search", contains="ERROR")
    steps = [pick, {"id": "save", "op": "write", "resource": first, "from_ref": "hits"}]
    if job in ("two", "log_two"):
        steps += [{"id": "copy", "op": "write", "resource": second, "from_ref": "hits"},
                  {"id": "check", "op": "diff", "resource": first, "other": second,
                   "expect_equal": True}]
    elif job != "single":
        steps.append(check)
    return {"steps": steps}


def direct(job, source, first, second, call):
    args = {"resource": first, "from": source, "all_matches": True}
    if job in ("log", "log_two"):
        args["contains"] = "ERROR"
    elif job == "nested":
        args.update(pointers=True, where=["/http/status>=500"])
    else:
        args["where"] = ["status>=500"]
    saved = call("write", args)
    assert saved["committed"]
    if job in ("two", "log_two"):
        # Use a source-version-guarded copy of the small result. Repeating the
        # predicate on the entire source would penalize the direct baseline.
        other = call("write", {"resource": second, "from": first, "if_source_version": saved["version"]})
        checked = call("diff", {"resource": first, "other": second, "compact": True})
        assert other["committed"] and checked["state"] == "done" and not checked["items"]
        assert (checked["version"], checked["other_version"]) == (saved["version"], other["version"])
    elif job != "single":
        args = {"resource": first, "count": True, "compact": True}
        if job == "log":
            args.update(contains="ERROR")
        checked = call("search" if job == "log" else "query", args)
        assert checked["exact"] and checked["count"] == saved["matches"]
        assert checked["version"] == saved["version"]
    return saved["matches"]


def summary(values):
    rank = math.ceil(len(values) * .95)
    out = {"median": round(statistics.median(values), 4), "p95": round(sorted(values)[rank - 1], 4),
           "samples": [round(v, 4) for v in values]}
    if len(values) >= 100:
        out["p99"] = round(sorted(values)[math.ceil(len(values) * .99) - 1], 4)
    return out


def measure(opts, server, root, rows, job, source, expected, count_tokens):
    first, second = "out/a" + Path(source).suffix, "out/b" + Path(source).suffix
    paths = [root / first] + ([root / second] if job in ("two", "log_two") else [])
    plan = pipeline(job, source, first, second)
    packet = encode(plan)
    count = len(expected) // 256
    script = inspect.getsource(duplicate_and_diff) + inspect.getsource(reference) + "\nimport sys\nprint(reference(*sys.argv[1:]))"
    args = [source, first, second, job]

    def command(argv, data=None, dest=None):
        result = subprocess.run(argv, cwd=root, input=data, stdout=dest or subprocess.PIPE,
                                check=True, timeout=120)
        return result.stdout

    def invoke(op, params):
        argv = [opts.exe, op, params["resource"]]
        if "other" in params:
            argv.append(params["other"])
        for key, value in params.items():
            if key in {"resource", "other"}:
                continue
            flag = "--" + key.replace("_", "-")
            if value is True:
                argv.append(flag)
            elif isinstance(value, list):
                argv.extend(f"{flag}={s}" for s in value)
            else:
                argv.append(f"{flag}={value}")
        return json.loads(command(argv))

    def checked(body):
        assert body["state"] == "done" and body["completed"] == len(plan["steps"])
        assert body["committed"] == (["save", "copy"] if job in ("two", "log_two") else ["save"])
        if job in ("two", "log_two"):
            assert body["results"]["check"]["equal"]
        elif job == "single":
            assert body["results"]["save"]["matches"] == count
        else:
            result = body["results"]["check"]
            assert result["exact"] and result["count"] == count

    def mcp(use_plan):
        trace = []

        def call(op, params):
            request, result = server.call(op, params)
            trace.append((request, result))
            return result

        if use_plan:
            checked(call("pipeline", plan))
        else:
            assert direct(job, source, first, second, call) == count
        return trace

    def ripgrep():
        common = [opts.rg, "--no-config", "-a", "-F", "--color", "never", "--no-heading",
                  "--no-filename", "--no-line-number"]
        with paths[0].open("xb") as dst:
            command([*common, "ERROR", source], dest=dst)
        if job == "log_two":
            duplicate_and_diff(*paths)
        else:
            assert int(command([*common, "-c", "ERROR", first])) == count

    def jq():
        with paths[0].open("xb") as dst:
            path = ".http.status" if job == "nested" else ".status"
            command([opts.jq, "-bRr", f"select(fromjson{path} >= 500)", source], dest=dst)
        if job in ("checked", "nested"):
            assert int(command([opts.jq, "-n", "reduce inputs as $r (0; . + 1)", first])) == count

    # Each entry includes creation and verification. Oracle checks and
    # removal are performed outside the measured interval for every variant.
    variants = {
        "mcp_direct": lambda: mcp(False), "mcp_pipeline": lambda: mcp(True),
        "cli_direct": lambda: direct(job, source, first, second, invoke),
        "cli_pipeline": lambda: checked(json.loads(command([opts.exe, "pipeline", "--stdin"], packet))),
        "python_cli": lambda: int(command([sys.executable, "-B", "-I", "-S", "-c", script, *args])),
        "python_warm": lambda: reference(root / source, root / first, root / second, job),
    }
    if job in ("log", "log_two") and opts.rg:
        variants["rg_cli"] = ripgrep
    if job in ("single", "checked", "nested") and opts.jq:
        variants["jq_cli"] = jq
    timings = {k: [] for k in variants}
    delivered = {k: [] for k in variants}
    context = {k: [] for k in ("mcp_direct", "mcp_pipeline")}
    reads = {k: [] for k in context}
    writes = {k: [] for k in context}
    cpu = {k: [] for k in context}
    rng = random.Random(5101 + rows)
    for iteration in range(-opts.warm, opts.rounds):
        order = list(variants)
        rng.shuffle(order)
        for key in order:
            before = process_counters(server.child) if key in reads and iteration >= 0 else None
            start = time.perf_counter_ns()
            result = variants[key]()
            reply = time.perf_counter_ns()
            # Also time a separate consumer opening and reading every output.
            # Do not insert the counter probe or the byte checks between clocks.
            materialized = [p.read_bytes() for p in paths]
            consumed = time.perf_counter_ns()
            if before is not None:
                after = process_counters(server.child)
                reads[key].append(after["read_transfer_bytes"] - before["read_transfer_bytes"])
                writes[key].append(after["write_transfer_bytes"] - before["write_transfer_bytes"])
                cpu[key].append(after["cpu_ms"] - before["cpu_ms"])
            assert all(data == expected for data in materialized), (job, key)
            del materialized
            if key.startswith("python") or key == "cli_direct":
                assert result == count
            for p in paths:
                p.unlink()
            if iteration >= 0:
                timings[key].append((reply - start) / 1e6)
                delivered[key].append((consumed - start) / 1e6)
                if key in context:
                    request = [encode(r) for r, _ in result]
                    response = [encode(r) + b"\n" for _, r in result]
                    item = {"calls": len(request), "request_bytes": sum(map(len, request)),
                            "reply_bytes": sum(map(len, response))}
                    if count_tokens:
                        item.update(request_tokens=sum(map(count_tokens, request)),
                                    reply_tokens=sum(map(count_tokens, response)))
                        item["total_tokens"] = item["request_tokens"] + item["reply_tokens"]
                    context[key].append(item)
    metrics = {k: {field: statistics.median(s[field] for s in samples) for field in samples[0]}
               for k, samples in context.items()}
    return {"job": job, "rows": rows, "source_bytes": rows * 256, "hits": count,
            "bytes_per_output": len(expected), "output_sha256": hashlib.sha256(expected).hexdigest(),
            "context": metrics,
            "milliseconds": {k: summary(t) for k, t in timings.items()},
            "through_read_ms": {k: summary(t) for k, t in delivered.items()},
            "read_transfer_bytes": {k: summary(t) for k, t in reads.items() if t},
            "write_transfer_bytes": {k: summary(t) for k, t in writes.items() if t},
            # The Windows process CPU clock can be coarser than one task.
            "cpu_ms_total": {k: round(sum(t), 4) for k, t in cpu.items() if t}}


def process_counters(child):
    """Windows process I/O includes pipes and cached reads. This is not disk traffic."""
    if os.name != "nt":
        return None
    import ctypes as ct

    class Counts(ct.Structure):
        _fields_ = [(k, ct.c_uint64) for k in
                    ("reads", "writes", "other", "read_bytes", "write_bytes", "other_bytes")]

    counters = Counts()
    get = ct.WinDLL("kernel32", use_last_error=True).GetProcessIoCounters
    get.argtypes = [ct.c_void_p, ct.POINTER(Counts)]
    get.restype = ct.c_int
    if not get(int(child._handle), ct.byref(counters)):
        raise ct.WinError(ct.get_last_error())
    clock = ct.WinDLL("kernel32", use_last_error=True).GetProcessTimes
    clock.argtypes = [ct.c_void_p] + [ct.POINTER(ct.c_uint64)] * 4
    clock.restype = ct.c_int
    created, exited, kernel, user = (ct.c_uint64() for _ in range(4))
    if not clock(int(child._handle), ct.byref(created), ct.byref(exited), ct.byref(kernel), ct.byref(user)):
        raise ct.WinError(ct.get_last_error())
    return {"read_transfer_bytes": counters.read_bytes, "write_transfer_bytes": counters.write_bytes,
            "cpu_ms": (kernel.value + user.value) / 10_000}


def peak_working_set(child):
    """Read the Windows high-water mark via the process handle retained by Popen."""
    if os.name != "nt":
        return None
    import ctypes as ct

    class Counters(ct.Structure):
        _fields_ = [("cb", ct.c_uint32), ("faults", ct.c_uint32), ("peak", ct.c_size_t),
                    ("rest", ct.c_size_t * 7)]

    counters = Counters()
    counters.cb = ct.sizeof(counters)
    info = ct.WinDLL("psapi", use_last_error=True).GetProcessMemoryInfo
    info.argtypes = [ct.c_void_p, ct.POINTER(Counters), ct.c_uint32]
    info.restype = ct.c_int
    if not info(int(child._handle), ct.byref(counters), counters.cb):
        raise ct.WinError(ct.get_last_error())
    return counters.peak


def independent(source, output):
    """One Python process, raw copies, a second selection and direct byte comparison."""
    import json
    count = 0
    with open(source, "rb") as src, open(output, "xb") as dst:
        for line in src:
            if json.loads(line)["status"] >= 500:
                dst.write(line)
                count += 1
    with open(source, "rb") as src, open(output, "rb") as dst:
        for line in src:
            if json.loads(line)["status"] >= 500 and line != dst.readline():
                raise ValueError("Wrong bytes")
        if dst.read(1):
            raise ValueError("Extra bytes")
    return count


def indexed_copy(source, output):
    """Preserve raw lines. Keep compact byte offsets and avoid a second JSON parse."""
    import array
    import json

    offsets = array.array("Q")
    position = 0
    with open(source, "rb") as src, open(output, "xb") as dst:
        for line in src:
            if json.loads(line)["status"] >= 500:
                offsets.append(position)
                offsets.append(len(line))
                dst.write(line)
            position += len(line)
    with open(source, "rb", buffering=65536) as src, open(output, "rb") as dst:
        for i in range(0, len(offsets), 2):
            src.seek(offsets[i])
            length = offsets[i + 1]
            if src.read(length) != dst.read(length):
                raise ValueError("Wrong bytes")
        if dst.read(1):
            raise ValueError("Extra bytes")
    return len(offsets) // 2


def large_copy(opts, root, count_tokens):
    size = 16 * 1024
    source, output = "large.jsonl", "out/large.jsonl"
    expected = hashlib.sha256()
    rows = opts.large_mib * (1024 * 1024 // size)
    with (root / source).open("xb") as f:
        for i in range(rows):
            status = 503 if i % 2 else 200
            row = f'{{"id":{i},"status":{status},"payload":"'.encode()
            row = row.ljust(size - 4, b"p") + b'"}\r\n'
            f.write(row)
            if status == 503:
                expected.update(row)
    # All three receive one command. Test both a rescan and offset reuse.
    # An independent digest check runs outside the timed interval.
    plan = {"steps": [
        {"id": "errors", "op": "query", "resource": source, "where": ["status>=500"],
         "expect_count": rows // 2, "return": "ref"},
        {"id": "export", "op": "write", "resource": output, "from_ref": "errors"},
        {"id": "verify", "op": "diff", "resource": output, "from_ref": "errors", "expect_equal": True}
    ], "return": ["errors", "export", "verify"], "max_tokens": 256}
    apps = {"pipeline": ([opts.exe, "pipeline", "--stdin"], encode(plan))}
    for name, baseline in (("python", independent), ("python_offsets", indexed_copy)):
        script = inspect.getsource(baseline) + "\nimport sys\nprint(" + baseline.__name__ + "(*sys.argv[1:]))"
        apps[name] = ([sys.executable, "-I", "-S", "-B", "-c", script, source, output], None)
    samples = {name: [] for name in apps}
    report = {"source_bytes": rows * size, "selected_bytes": rows * size // 2,
              "ranges": rows // 2, "sha256": expected.hexdigest(), "samples": samples}
    for i in range(opts.large_runs):
        order = list(apps)
        start_at = i % len(order)
        for name in order[start_at:] + order[:start_at]:
            args, data = apps[name]
            start = time.perf_counter_ns()
            with subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
                try:
                    raw, err = child.communicate(data, timeout=180)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.communicate()
                    raise
                elapsed = (time.perf_counter_ns() - start) / 1e6
                assert child.returncode == 0, (name, raw[:512], err[:512])
                sample = {"ms": round(elapsed, 4), "peak_working_set": peak_working_set(child)}
                sample.update(process_counters(child) or {})
            if name == "pipeline":
                receipt = json.loads(raw)
                results = receipt["results"]
                assert receipt["committed"] == ["export"] and results["verify"]["equal"]
                assert results["errors"]["ranges"] == rows // 2 == results["errors"]["count"]
                assert results["export"]["bytes_written"] == report["selected_bytes"]
                assert results["verify"]["version"] == results["export"]["version"]
                assert b"payload" not in raw
                sample["reply_bytes"] = len(raw)
                if count_tokens:
                    sample["reply_tokens"] = count_tokens(raw)
                    assert sample["reply_tokens"] <= 256
            else:
                assert int(raw) == rows // 2
            with (root / output).open("rb") as f:
                assert hashlib.file_digest(f, "sha256").digest() == expected.digest()
            (root / output).unlink()
            samples[name].append(sample)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--rows", type=int, nargs="+", default=[64, 32768])
    parser.add_argument("--rounds", type=int, default=11)
    parser.add_argument("--warm", type=int, default=2)
    parser.add_argument("--tokens", action="store_true")
    parser.add_argument("--bulk-mib", type=int, default=0, help="Also compare two verified log copies, 1..256 MiB")
    parser.add_argument("--large-mib", type=int, default=0, help="Also check a large exact copy, 1..256 MiB")
    parser.add_argument("--large-runs", type=int, default=3)
    parser.add_argument("--rg", type=Path, help="Optional ripgrep executable")
    parser.add_argument("--jq", type=Path, help="Optional jq executable")
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    parser.add_argument("--output", type=Path)
    opts = parser.parse_args()
    if not __debug__:
        parser.error("Run with Python assertions enabled to verify every output")
    if min(opts.rows) < 1 or max(opts.rows) > 1_048_576 or opts.rounds < 1 or opts.warm < 0:
        parser.error("Use 1..1048576 rows, positive rounds and nonnegative warmups")
    if not 0 <= opts.large_mib <= 256 or not 0 <= opts.bulk_mib <= 256 or opts.large_runs < 1:
        parser.error("Use 0..256 MiB and at least one large run")
    versions = {"python": platform.python_version(), "platform": platform.system() + "-" + platform.machine()}
    for name in ("exe", "rg", "jq"):
        path = getattr(opts, name)
        if path:
            if name != "exe" and not path.is_file():
                found = shutil.which(str(path))
                if not found:
                    parser.error(f"Cannot find {name}")
                path = Path(found)
            path = path.resolve(strict=True)
            setattr(opts, name, path)
            versions[name] = subprocess.check_output([path, "--version"]).decode().splitlines()[0]
    tokens = None
    if opts.tokens:
        from importlib.metadata import version
        import tiktoken
        tokenizer = tiktoken.get_encoding("o200k_base")
        versions["tiktoken"] = version("tiktoken")
        versions["encoding"] = tokenizer.name

        def tokens(data):
            return len(tokenizer.encode_ordinary(data.decode("utf8")))

    report = {"versions": versions, "sha256": hashlib.sha256(opts.exe.read_bytes()).hexdigest(),
              "warmups": opts.warm, "rounds": opts.rounds, "cases": []}
    if tokens:
        report["help"] = {}
        for key, flags in (("agent", ["help", "--agent"]), ("full", ["--help"])):
            text = subprocess.check_output([opts.exe, *flags])
            report["help"][key] = {"bytes": len(text), "tokens": tokens(text)}
    with tempfile.TemporaryDirectory(dir=opts.temp_dir, prefix="spanpaw-compare-") as temp:
        root = Path(temp).resolve()
        (root / "out").mkdir()
        with Server(opts.exe, root) as server:
            tools = server.send("tools/list", {})["tools"]
            schema = encode(next(tool for tool in tools if tool["name"] == "io_pipeline"))
            report["pipeline_schema_bytes"] = len(schema)
            if tokens:
                report["pipeline_schema_tokens"] = tokens(schema)
            for rows in opts.rows:
                records = fixture(root, rows, False)
                for job in ("single", "checked", "two", "log", "nested"):
                    if job in ("log", "nested"):
                        source, expected = fixture(root, rows, job == "log", job == "nested")
                    else:
                        source, expected = records
                    case = measure(opts, server, root, rows, job, source, expected, tokens)
                    report["cases"].append(case)
            if opts.bulk_mib:
                rows = opts.bulk_mib * 4096
                source, expected = fixture(root, rows, True)
                report["cases"].append(measure(opts, server, root, rows, "log_two", source, expected, tokens))
        if opts.large_mib:
            report["large"] = large_copy(opts, root, tokens)
    report["verified"] = True
    text = json.dumps(report, ensure_ascii=False, indent=2)
    if opts.output:
        opts.output.write_text(text + "\n", encoding="utf8")
    else:
        print(text)


if __name__ == "__main__":
    main()
