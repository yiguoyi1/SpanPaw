"""Matched end-to-end workloads for two installed SpanPaw versions, standard library only."""
from __future__ import annotations

import argparse
import base64
import fnmatch
import itertools
import json
import os
from pathlib import Path
import random
import subprocess
import tempfile

from benchmark import LAST, LINE, MIB, cli, fixture, peak_working_set
from compare import compare, server


def raw(exe, root, command):
    with subprocess.Popen([exe, *command], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
        out, err = p.communicate(timeout=180)
        if p.returncode:
            raise RuntimeError((p.returncode, err[:512]))
        return out, peak_working_set(p)


def table(path, rows, kind, *, first=False):
    """One hit at the requested end. Quoted fields include embedded CRLF."""
    if kind in ("jsonl", "escaped"):
        common = {"id": "job-007", "service": "worker", "stage": "compile", "region": "华北",
                  "state": "ok", "ms": 17, "tags": ["rust", "test"], "meta": {"result": True},
                  "note": "all checks passed", "trace": "v1/spanpaw/01234567"}
        def record(state, ms):
            return json.dumps(dict(common, state=state, ms=ms), separators=(",", ":"),
                              ensure_ascii=kind == "escaped").encode() + b"\n"
        header = b""
    else:
        sep = "\t" if kind == "tsv" else ","
        header = (sep.join(("id", "service", "stage", "region", "state", "ms", "tags",
                            "ok", "note", "trace")) + "\r\n").encode()
        note = '"all, ""checks""\r\npassed"' if kind == "quoted" else "all checks passed"
        def record(state, ms):
            return (sep.join(("job-007", "worker", "compile", "华北", state, str(ms), "rust", "true",
                              note, "v1/spanpaw/01234567")) + "\r\n").encode()
    normal = record("ok", 17)
    block = normal * 4096
    with path.open("xb") as f:
        f.write(header)
        if first:
            f.write(record("error", 812))
        for _ in range((rows - 1) // 4096):
            f.write(block)
        f.write(normal * ((rows - 1) % 4096))
        if not first:
            f.write(record("error", 812))


def early_log(path, mib):
    fixture(path, mib)
    with path.open("r+b") as f:
        f.write(LAST)
        f.seek(-len(LINE), os.SEEK_END)
        f.write(LINE)


def run(args, root):
    rng = random.Random(800)
    exes = [args.before.resolve(strict=True), args.after.resolve(strict=True)]

    def want(label):
        return any(fnmatch.fnmatchcase(label, pattern) for pattern in args.only)

    def commands(label, command, items=None, *, check=None, execute=cli):
        if want(label):
            calls = [lambda exe=e: execute(exe, root, command) for e in exes]
            compare(label, calls, args.runs, rng, items, check=check)

    def first_match(label, command, expected):
        # Only the first match is wanted. The older page-size approach
        # also checks for a following result. Both fixtures have one hit.
        def fetch(i):
            options = ["--limit", "1"] if i == 0 else ["--first"]
            reply, peak = cli(exes[i], root, [*command, *options])
            if i and reply.pop("first", None) is not True:
                raise ValueError(reply)
            return reply, peak

        compare(label, [lambda: fetch(0), lambda: fetch(1)], args.runs, rng, expected)

    if want("first_log"):
        early_log(root / "early.log", args.mib)
        first_match("first_log", ["search", "early.log", "--contains", "FINAL_MARKER"],
                    [{"at": {"line": 1}, "value": LAST[:-1].decode()}])
    for kind in ("csv", "jsonl"):
        label = "first_" + kind
        if want(label):
            name = "early." + kind
            table(root / name, args.rows, kind, first=True)
            first_match(label, ["query", name, "--where", "state = error", "--select", "id,ms"],
                        [{"at": {"row": 1},
                          "value": {"id": "job-007", "ms": "812" if kind == "csv" else 812}}])

    if want("dir_inspect") or want("dir_page"):
        parent = root / "项目 files"
        parent.mkdir()
        names = [f"job-{i:05d}.log" for i in range(4096)]
        for name in reversed(names):
            (parent / name).touch()
        commands("dir_inspect", ["inspect", parent.name],
                 check=lambda v: v["state"] == "done" and v["entries"] == len(names))
        expected = [{"at": {"entry": i}, "kind": "file", "name": n,
                     "path": f"{parent.name}/{n}"} for i, n in enumerate(names[:20], 1)]
        commands("dir_page", ["read", parent.name, "--limit", "20"],
                 check=lambda v: v["state"] == "more" and v["next"] and v["items"] == expected)

    if want("jsonl_escaped"):
        name = "escaped.jsonl"
        table(root / name, args.rows, "escaped")
        commands("jsonl_escaped", ["query", name, "--where", "state = error", "--select", "id,ms"],
                 [{"at": {"row": args.rows}, "value": {"id": "job-007", "ms": 812}}])

    if want("node_first") or want("node_last"):
        # Stay below the 32 MiB document limit even for large --rows.
        rows = min(args.rows, 100000)
        row = '{"name":"worker","tags":["中文","test"],"success":true,"ms":17}'.encode()
        document = root / "jobs.json"
        with document.open("xb") as f:
            f.write(b'{"jobs":[')
            f.write((row + b",") * (rows - 1))
            f.write(b'{"name":"final","ms":812}]}')
        for case, i, answer in [("node_first", 0, "worker" if rows > 1 else "final"),
                                 ("node_last", rows - 1, "final")]:
            pointer = f"/jobs/{i}/name"
            commands(case, ["read", document.name, "--path", pointer],
                     [{"at": {"path": pointer}, "value": answer}])

    for kind in ["csv", "tsv", "quoted", "jsonl"]:
        followup = "mcp_" + kind + "_row"
        if not want(followup) and not any(want(kind + suffix) for suffix in ("_eq", "_numeric", "_row")):
            continue
        name = kind + (".csv" if kind == "quoted" else "." + kind)
        table(root / name, args.rows, kind)
        expected = [{"at": {"row": args.rows},
                     "value": {"id": "job-007", "ms": 812 if kind == "jsonl" else "812"}}]
        for suffix, test in [("_eq", ["--where", "state = error"]),
                             ("_numeric", ["--where", "ms > 100.00"]),
                             ("_row", ["--rows", str(args.rows)])]:
            commands(kind + suffix, ["query", name, "--select", "id,ms", *test], expected)
        if want(followup):
            # Same file and record view, different operation. The first query
            # selects just two fields. The timed read returns the full record.
            query = dict(resource=name, where=["state = error"], select=["id", "ms"])
            with server(exes[0], root) as a, server(exes[1], root) as b:
                for invoke in [a, b]:
                    match = invoke("io_query", query)[0]
                    if match["state"] != "done" or match["items"] != expected:
                        raise ValueError(match)
                options = dict(resource=name, rows=str(args.rows))

                def one_full_row(response):
                    row = response["items"][0]
                    return (response["state"] == "done" and response["next"] is None
                            and len(response["items"]) == 1 and row["at"] == {"row": args.rows}
                            and row["value"]["state"] == "error" and len(row["value"]) == 10)

                compare(followup, [lambda: a("io_read", options), lambda: b("io_read", options)],
                        args.runs, rng, check=one_full_row)

    if any(want(k) for k in ("diff_lines", "diff_bytes", "copy_tail", "save_hit",
                              "mcp_tail", "mcp_search")):
        log = root / "build.log"
        fixture(log, args.mib)
        count = args.mib * MIB // len(LINE)
        span = f"{count - 2}-{count}"
        context = [{"at": {"line": n}, "value": (LAST if n == count else LINE)[:-1].decode()}
                   for n in range(count - 2, count + 1)]
        commands("copy_tail", ["write", "-", "--from", log.name, "--lines", span],
                 check=lambda result: result == LINE * 2 + LAST, execute=raw)
        if want("save_hit"):
            destinations = itertools.count()

            def save_hit(exe, offsets):
                # The earlier CLI can copy a match by line. With offsets the
                # second invocation seeks straight to the original byte range.
                command = ["search", log.name, "--contains", "FINAL_MARKER"]
                if offsets:
                    command.append("--offsets")
                page, search_peak = cli(exe, root, command)
                if page["state"] != "done" or len(page["items"]) != 1:
                    raise ValueError(page)
                item = page["items"][0]
                at = item["at"]
                if at["line"] != count or item["value"] != context[-1]["value"]:
                    raise ValueError(item)
                target = f"hit-{next(destinations)}.log"
                selection = (["--bytes", f"{at['start']}:{at['end']}"] if offsets
                             else ["--lines", str(at["line"])])
                receipt, write_peak = cli(exe, root, [
                    "write", target, "--from", log.name, "--if-source-version", page["version"],
                    "--expect-bytes", str(len(LAST)), *selection])
                if (not receipt["committed"] or receipt["source"]["version"] != page["version"]
                        or receipt["bytes_written"] != len(LAST)):
                    raise ValueError(receipt)
                peak = max(search_peak, write_peak) if search_peak is not None else None
                return (root / target).read_bytes(), peak

            compare("save_hit", [lambda: save_hit(exes[0], False), lambda: save_hit(exes[1], True)],
                    args.runs, rng, check=lambda data: data == LAST)
        if want("diff_lines") or want("diff_bytes"):
            other = root / "other.log"
            fixture(other, args.mib)
            with other.open("r+b") as f:
                f.seek(-len(LAST), os.SEEK_END)
                f.write(b"X")
            commands("diff_lines", ["diff", log.name, other.name, "--view", "lines"],
                     [{"at": {"line": count}, "left": LAST[:-1].decode(), "right": "X" + LAST[1:-1].decode()}])
            start = args.mib * MIB - len(LAST)
            commands("diff_bytes", ["diff", log.name, other.name, "--view", "bytes"],
                     [{"at": {"start": start, "end": start + 1}, "left_b64": "RQ==", "right_b64": "WA=="}])
        if want("mcp_tail") or want("mcp_search"):
            with server(exes[0], root) as a, server(exes[1], root) as b:
                search = dict(resource=log.name, contains="FINAL_MARKER")
                for invoke in [a, b]:
                    match = invoke("io_search", search)[0]
                    if match["state"] != "done" or match["items"] != context[-1:]:
                        raise ValueError(match)
                if want("mcp_tail"):
                    locate = dict(resource=log.name, lines=span)
                    compare("mcp_tail", [lambda: a("io_read", locate), lambda: b("io_read", locate)],
                            args.runs, rng, context)
                if want("mcp_search"):
                    compare("mcp_search", [lambda: a("io_search", search), lambda: b("io_search", search)],
                            args.runs, rng, context[-1:])

    if any(want(k) for k in ("many_bytes", "many_tokens", "many_copy", "many_raw", "many_binary")):
        # A high item limit is legitimate even if the final response has
        # a small token allowance. Check every returned position and value.
        line = "job finished on worker 1"
        (root / "many.log").write_bytes((line.encode() + b"\n") * 100001)

        def check_page(v):
            return (v["state"] == "more" and v["next"] and len(v["items"]) > 0
                    and all(item == {"at": {"line": i}, "value": line}
                            for i, item in enumerate(v["items"], 1)))

        command = ["read", "many.log", "--limit", "100000"]
        commands("many_bytes", [*command, "--max-bytes", str(MIB)], check=check_page)
        commands("many_tokens", [*command, "--max-bytes", str(16 * MIB),
                                 "--max-tokens", "180"], check=check_page)
        if any(want(k) for k in ("many_copy", "many_raw", "many_binary")):
            data = (line.encode() + b"\n") * 100000
            names = itertools.count()

            def transfer(exe, folder, selection):
                target = folder / f"copy-{next(names)}.bin"
                receipt, peak = cli(exe, folder, ["write", target.name, "--from", "many.log",
                                                   "--expect-bytes", str(len(data)), *selection])
                if not receipt["committed"] or receipt["bytes_written"] != len(data):
                    raise ValueError(receipt)
                return target.read_bytes(), peak

            def correct(got):
                return got == data

            lines = ["--lines", "1-100000"]
            commands("many_copy", lines, check=correct, execute=transfer)
            commands("many_binary", ["--bytes", f"0:{len(data)}"], check=correct, execute=transfer)
            commands("many_raw", ["write", "-", "--from", "many.log", *lines],
                     check=correct, execute=raw)
    if any(want(k) for k in ("bytes_page", "bytes_tokens", "bytes_tokens_large", "mcp_fit")):
        blob = random.Random(109).randbytes(2 * MIB)
        (root / "blob.bin").write_bytes(blob)

        def check_bytes(v):
            decoded = base64.b64decode(v["items"][0]["data_b64"], validate=True)
            return (v["state"] == "more" and v["next"] and len(decoded) > 0
                    and v["items"][0]["at"] == {"start": 0, "end": len(decoded)}
                    and blob.startswith(decoded))

        command = ["read", "blob.bin", "--view", "bytes", "--max-bytes", str(MIB)]
        commands("bytes_page", command, check=check_bytes)
        commands("bytes_tokens", [*command, "--max-tokens", "4096"], check=check_bytes)
        commands("bytes_tokens_large", [*command, "--max-tokens", "32768"], check=check_bytes)
        if want("mcp_fit"):
            with server(exes[0], root) as a, server(exes[1], root) as b:
                args_read = dict(resource="blob.bin", view="bytes", max_bytes=MIB, max_tokens=4096)
                compare("mcp_fit", [lambda: a("io_read", args_read), lambda: b("io_read", args_read)],
                        args.runs, rng, check=check_bytes)
    if want("long_line") or want("long_tokens"):
        data = b"source/main.rs:19: warning " * 150000
        (root / "long.log").write_bytes(data + b"\n")

        def check_fragment(v):
            prefix = base64.b64decode(v["fragment"]["data_b64"], validate=True)
            return (v["state"] == "more" and v["next"] and v["fragment"]["offset"] == 0
                    and len(prefix) > 100 and (b'{"at":{"line":1},"value":"' + data).startswith(prefix))

        command = ["read", "long.log", "--max-bytes", "65536"]
        commands("long_line", command, check=check_fragment)
        commands("long_tokens", [*command, "--max-tokens", "1800"], check=check_fragment)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--runs", type=int, default=10)
    parser.add_argument("--rows", type=int, default=100000)
    parser.add_argument("--mib", type=int, default=64)
    parser.add_argument("--only", nargs="+", default=["*"], help="Select case names or glob patterns")
    parser.add_argument("--temp-dir", type=Path, default=os.environ.get("TEST_TMPDIR"))
    opts = parser.parse_args()
    if min(opts.runs, opts.rows, opts.mib) < 1:
        parser.error("Sizes and repetitions must be positive.")
    with tempfile.TemporaryDirectory(prefix="spanpaw-workloads-", dir=opts.temp_dir) as folder:
        run(opts, Path(folder))
