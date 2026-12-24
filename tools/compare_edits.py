"""Time real file edits and verify outputs outside the clock (Python 3.11+).

The default uses a small disposable log. --documents adds 1,000 independent
edits plus JSON, Word, Excel and ZIP fixtures and requires python-docx,
openpyxl and XlsxWriter. --mib 1024 writes tens of GiB across multiple runs.
--pipeline includes the two reviewed-backup cases and a grouped edit with
a post-commit check. --transfers adds file replacement, rejected lengths,
empty appends and 15-byte slices. Use sufficient space. Windows I/O counters
include pipes, metadata and cache traffic. They do not measure SSD traffic.
"""

import argparse
import base64
import contextlib
import ctypes as ct
import hashlib
import json
import math
import os
import platform
import random
import shutil
import statistics as st
import subprocess as sp
import sys
import tempfile
import time
import zipfile
from collections import defaultdict
from ctypes import wintypes as w
from pathlib import Path

META = {
    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
    "io.modelcontextprotocol/clientCapabilities": {},
}
tick = time.perf_counter_ns


def elapsed(a, b):
    return (b - a) * 1.0e-6


def stats(a):
    return {
        "n": len(a),
        "p50": round(st.median(a), 6),
        "mean": round(st.mean(a), 6),
        "sd": round(st.stdev(a), 6) if len(a) > 1 else 0.0,
        "p95": round(sorted(a)[math.ceil(0.95 * len(a)) - 1], 6),
        "raw": [round(x, 6) for x in a],
    }


def callid(i, op, args):
    if op == "ping":
        return {"jsonrpc": "2.0", "id": i, "method": "ping"}
    return {
        "jsonrpc": "2.0",
        "id": i,
        "method": "tools/call",
        "params": {"_meta": META, "name": "io_" + op, "arguments": args},
    }


class Server:
    def __init__(self, pipeline=False):
        self.seq = 0
        env = {k: v for k, v in os.environ.items() if not k.startswith("SPANPAW_")}
        (D / "out").mkdir(exist_ok=True)
        args = [E, "mcp", "--root", ".", "--write-root", "out", "--allow-edit"]
        if pipeline:
            args.extend(["--tools", "write,inspect,edit,diff,pipeline"])
        self.p = sp.Popen(args, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE, cwd=D, env=env)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.p.stdin.close()
        try:
            self.p.wait(timeout=20)
        except sp.TimeoutExpired:
            self.p.kill()
            self.p.wait()
            raise
        if self.p.returncode:
            raise RuntimeError((E, self.p.returncode, self.p.stderr.read()[-350:]))
        self.p.stdout.close()
        self.p.stderr.close()

    def call(self, op, args=None, err=False):
        self.seq += 1
        t0 = tick()
        packet = (
            json.dumps(callid(self.seq, op, args), ensure_ascii=False, separators=(",", ":")) + "\n"
        ).encode()
        t1 = tick()
        self.p.stdin.write(packet)
        self.p.stdin.flush()
        data = self.p.stdout.readline()
        t2 = tick()
        if not data:
            raise RuntimeError(self.p.stderr.read()[-400:])
        frame = json.loads(data)
        t3 = tick()
        assert frame["id"] == self.seq, frame.keys()
        info = {
            "total": elapsed(t0, t3),
            "wire": elapsed(t1, t2),
            "client_json": elapsed(t2, t3),
            "encode": elapsed(t0, t1),
            "bytes": len(data),
        }
        if op == "ping":
            assert "result" in frame, frame
            return {}, info
        assert "result" in frame, frame
        res = frame["result"]
        if err is not None and bool(res.get("isError")) != err:
            raise ValueError((op, args, str(res)[:520]))
        return res, info


def timed(fn):
    a = tick()
    r = fn()
    return r, elapsed(a, tick())


def cli(*args, rc=0, raw=False):
    run = sp.run([E, *args], cwd=D, capture_output=True, timeout=90, check=False)
    if run.returncode != rc:
        raise RuntimeError((args, run.returncode, run.stdout[:300], run.stderr[:240]))
    if raw:
        return run.stdout
    return json.loads(run.stdout)


def rounds(cases, num, warm=3, seed=581, runner=None):
    """Time separately in shuffled paired rounds; exclude checking the result."""
    rng = random.Random(seed)
    results = defaultdict(lambda: defaultdict(list))
    keys = list(cases)
    for rep in range(-warm, num):
        rng.shuffle(keys)
        for key in keys:
            rec = runner(key, cases[key], rep) if runner else cases[key]()
            if rep >= 0:
                for k, v in rec.items():
                    results[key][k].append(v)
    return {
        key: {k: stats(a) for k, a in result.items()} for key, result in sorted(results.items())
    }


MiB = 1024 * 1024
WINDOWS = sys.platform == "win32"
if WINDOWS:
    win = ct.WinDLL("kernel32", use_last_error=True)

    def func(name, ret, *types):
        f = getattr(win, name)
        f.restype = ret
        f.argtypes = types
        return f

    get_current = func("GetCurrentProcess", w.HANDLE)

    class Counts(ct.Structure):
        _fields_ = [(s, ct.c_ulonglong) for s in ("rc", "wc", "oc", "rb", "wb", "ob")]

    counter = func("GetProcessIoCounters", w.BOOL, w.HANDLE, ct.POINTER(Counts))
    open_file = func(
        "CreateFileW",
        w.HANDLE,
        w.LPCWSTR,
        w.DWORD,
        w.DWORD,
        ct.c_void_p,
        w.DWORD,
        w.DWORD,
        w.HANDLE,
    )
    set_pos = func("SetFilePointerEx", w.BOOL, w.HANDLE, ct.c_longlong, ct.c_void_p, w.DWORD)
    write_file = func(
        "WriteFile", w.BOOL, w.HANDLE, ct.c_void_p, w.DWORD, ct.POINTER(w.DWORD), ct.c_void_p
    )
    flush_file = func("FlushFileBuffers", w.BOOL, w.HANDLE)
    close_file = func("CloseHandle", w.BOOL, w.HANDLE)

    def ok(v):
        if not v:
            raise ct.WinError(ct.get_last_error())
        return v

    def win32(path, data, offset=None, sync=True):
        h = open_file(str(path), 4 if offset is None else 0x40000000, 1 | 2 | 4, None, 3, 128, None)
        if h == ct.c_void_p(-1).value:
            raise ct.WinError(ct.get_last_error())
        try:
            if offset is not None:
                ok(set_pos(h, offset, None, 0))
            n = w.DWORD()
            ok(write_file(h, data, len(data), ct.byref(n), None))
            assert n.value == len(data)
            if sync:
                ok(flush_file(h))
        finally:
            ok(close_file(h))

    def counters(handle):
        c = Counts()
        ok(counter(int(handle), ct.byref(c)))
        return {"read_B": c.rb, "write_B": c.wb, "reads": c.rc, "writes": c.wc}

else:

    def counters(handle):
        return {}


def measure(fn, handle=None):
    if WINDOWS and handle is None:
        handle = get_current()
    a = counters(handle)
    v, t = timed(fn)
    m = {k: y - a[k] for k, y in counters(handle).items()}
    return v, dict(total=t, **m)


def command(cmd, cwd, input=None, dest=None):
    """CLI from spawn to exit including stdout redirection/close, except the caller's rename."""
    h = None
    try:
        t0 = tick()
        if dest:
            h = dest.open("xb")
        p = sp.Popen(
            cmd,
            cwd=cwd,
            stdin=sp.PIPE if input is not None else sp.DEVNULL,
            stdout=h if h else sp.PIPE,
            stderr=sp.PIPE,
        )
        try:
            out, err = p.communicate(input, timeout=180)
        except sp.TimeoutExpired:
            p.kill()
            p.communicate()
            raise
        if h:
            h.close()
        took = elapsed(t0, tick())
        if p.returncode:
            raise ValueError((cmd[0], p.returncode, err[-500:]))
        return out, dict(total=took, **counters(getattr(p, "_handle", None)))
    finally:
        if h:
            h.close()


def sum_two(a, b):
    return {
        **{k: a[k] + b[k] for k in a if k in b},
        **{"dry_" + k: v for k, v in a.items()},
        **{"apply_" + k: v for k, v in b.items()},
    }


def request(s, op, args, **kw):
    r, m = measure(lambda: s.call(op, dict(**args, **kw)), getattr(s.p, "_handle", None))
    (res, t) = r
    v = res["structuredContent"]
    assert v["state"] == "done"
    m["total"] = t["total"]
    m["reply_B"] = t["bytes"]
    return v, m


def guarded(s, op, args, plan=False, preview_check=None):
    if plan:
        v, dm = request(s, op, args, dry_run=True)
        assert not v["committed"] and v["bytes_written"] == 0 and v["plan"]
        if preview_check:
            preview_check(v)
        done, m = request(s, op, args, if_plan=v["plan"])
        assert v["result_bytes"] == done["bytes_written"]
        return done, sum_two(dm, m)
    if "output" in args:
        return request(s, op, args)
    v, inspect = request(s, "inspect", {"resource": args["resource"]})
    done, m = request(s, op, args, if_version=v["version"])
    m.update(inspect_ms=inspect["total"], including_inspect=inspect["total"] + m["total"])
    return done, m


def digest(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


@contextlib.contextmanager
def folder(prefix):
    r = (D / "out").resolve()
    assert r.parent == D and not (D / "out").is_symlink()
    r.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=prefix, dir=r) as d:
        yield Path(d)


def sync_copy(stage, fn):
    with stage.open("xb") as f:
        fn(f)
        f.flush()
        os.fsync(f.fileno())


def py_append(p, b, pos=None):
    with p.open("ab" if pos is None else "r+b", buffering=0) as f:
        if pos is not None:
            assert f.seek(pos) == pos
        assert f.write(b) == len(b)
        os.fsync(f.fileno())


def staged(p, b, pos=None):
    stage = p.with_suffix(".working")

    def copy(dest):
        with p.open("rb") as src:
            loc = 0
            while chunk := src.read(MiB):
                if pos is not None and loc <= pos < loc + len(chunk):
                    off = pos - loc
                    assert off + len(b) <= len(chunk)
                    chunk = chunk[:off] + b + chunk[off + len(b) :]
                dest.write(chunk)
                loc += len(chunk)
        if pos is None:
            dest.write(b)

    sync_copy(stage, copy)
    os.replace(stage, p)


PATCH = b"XY98765432"
APP = b"2030-01-01 INFO task=789 status=done".ljust(99, b".") + b"\n"
assert len(APP) == 100 and len(PATCH) == 10


def prepare(p, mib):
    assert shutil.disk_usage(p.parent).free > mib * MiB * 3 + 512 * MiB
    off = (mib // 2) * MiB + 270
    block = b"".join(
        (f"2026-01-01 INFO task={i:08} data=abcdefghij ".encode() + b"abcdefghijklmnop" * 6)[:127]
        + b"\n"
        for i in range(8192)
    )
    assert len(block) == MiB
    before, after = hashlib.sha256(), hashlib.sha256()
    old = block[270:280]
    assert old != PATCH
    with p.open("xb") as f:
        for i in range(mib):
            f.write(block)
            before.update(block)
            after.update(block if i != mib // 2 else block[:270] + PATCH + block[280:])
        f.flush()
        os.fsync(f.fileno())
    original = before.hexdigest()
    before.update(APP)
    assert p.stat().st_size == mib * MiB and digest(p) == original
    return off, old, original, {"edit": after.hexdigest(), "append": before.hexdigest()}


def io_suite(mib, num):
    with folder("large-") as root, Server() as s:
        p = root / "app.log"
        off, old, original, expected = prepare(p, mib)
        backup = p.with_suffix(".orig")
        new = p.with_suffix(".new")
        rel = lambda p: p.relative_to(D).as_posix()
        methods = ["py_sync", "py_stage_sync", "sp_version", "sp_plan", "sp_backup"]
        if options.pipeline:
            methods.append("sp_backup_plan")
        if WINDOWS:
            methods += ["win32", "win32_sync"]
        if options.dd:
            methods += ["dd_sync"]
        cases = {op + "/" + method: (op, method) for op in ("append", "edit") for method in methods}
        cases.update(
            {"edit/sp_output": ("edit", "sp_output"), "append/sp_raw": ("append", "sp_raw")}
        )
        if mib <= 64:
            cases.update(
                {
                    "edit/sp_noop": ("edit", "sp_noop"),
                    "append/sp_backup_plan": ("append", "sp_backup_plan"),
                }
            )
        s.call("ping")

        def run(key, case, i):
            op, method = case
            append = op == "append"
            data = APP if append else PATCH
            pos = None if append else off
            obj = new if method == "sp_output" else p
            noop = method == "sp_noop"
            if method.startswith("sp_"):
                args = {"resource": rel(p)}
                if append:
                    args["mode"] = "append"
                    if method == "sp_raw":
                        args["base64"] = base64.b64encode(APP).decode()
                    else:
                        args["text"] = APP.decode()
                else:
                    args.update(
                        bytes=f"{off}:{off + len(data)}", text=(old if noop else PATCH).decode()
                    )
                if method.startswith("sp_backup"):
                    args["backup"] = rel(backup)
                if method == "sp_output":
                    args["output"] = rel(new)
                st0 = p.stat()

                def check(v):
                    st = p.stat()
                    assert (st.st_ino, st.st_mtime_ns, st.st_size) == (
                        st0.st_ino,
                        st0.st_mtime_ns,
                        st0.st_size,
                    )
                    assert not new.exists() and not backup.exists()

                v, m = guarded(
                    s,
                    "write" if append else "edit",
                    args,
                    plan=method.endswith("_plan"),
                    preview_check=check,
                )
                assert v["committed"] == (not noop)
                assert v["bytes_written"] == (0 if noop else obj.stat().st_size)
                m["receipt_B"] = v["bytes_written"]
                if append:
                    assert v["input_bytes"] == len(data)
                else:
                    assert v["change_count"] == 1
                if noop:
                    assert not v["changed"] and p.stat().st_ino == st0.st_ino
                if "backup" in args:
                    assert (
                        v["backup"] == rel(backup)
                        and v["backup_version"]
                        and digest(backup) == original
                    )
                    backup.unlink()
            elif method.startswith("win32"):
                _, m = measure(lambda: win32(p, data, pos, method == "win32_sync"))
            elif method == "py_sync":
                _, m = measure(lambda: py_append(p, data, pos))
            elif method == "py_stage_sync":
                _, m = measure(lambda: staged(p, data, pos))
            elif method == "dd_sync":
                _, m = command(
                    [
                        options.dd,
                        "of=" + p.name,
                        "bs=" + str(len(data)),
                        "iflag=fullblock",
                        "conv=notrunc,fsync",
                        "status=none",
                        *(["oflag=append"] if append else ["oflag=seek_bytes", "seek=" + str(off)]),
                    ],
                    root,
                    input=data,
                )
            else:
                raise ValueError(method)
            assert obj.stat().st_size == mib * MiB + (len(APP) if append else 0)
            assert digest(obj) == (original if noop else expected[op]), (op, method)
            if obj == new:
                assert digest(p) == original
                new.unlink()
            elif not noop:
                with p.open("r+b") as f:
                    if append:
                        f.truncate(mib * MiB)
                    else:
                        f.seek(off)
                        f.write(old)
                    f.flush()
                    os.fsync(f.fileno())
            assert p.stat().st_size == mib * MiB and set(root.iterdir()) == {p}
            return m

        results = rounds(cases, num, 0 if mib >= 1024 else 1, 991, run)
        return {
            "size_mib": mib,
            "offset": off,
            "before": original,
            "after": expected,
            "results": results,
        }


def transfer_suite(mib, num):
    """Compare equal-length files before replacing. Check both files after each round."""
    with folder("replace-") as root, Server() as server:
        src, dst, stage = (root / name for name in ("src.bin", "dst.bin", "stage.bin"))
        _, _, original, _ = prepare(src, mib)
        size = src.stat().st_size
        shutil.copyfile(src, dst)
        offsets = {"first": 0, "middle": size // 2, "last": size - 1}
        cases = {
            op + "/" + method: (op, method)
            for op in ("same", *offsets) for method in ("sp_version", "py_compare_stage")
        }
        for op in ("reject", "empty_append", "slice"):
            cases[op + "/sp_version"] = (op, "sp_version")
        cases["slice/py_sync"] = ("slice", "py_sync")
        if options.cmp:
            cases["same/cmp_cli"] = ("same", "cmp_cli")
        cases["same/sp_cli"] = ("same", "sp_cli")
        server.call("ping")

        def compared_copy():
            with src.open("rb") as a, dst.open("rb") as b:
                while block := a.read(MiB):
                    if block != b.read(MiB):
                        a.seek(0)
                        sync_copy(stage, lambda dest: shutil.copyfileobj(a, dest, MiB))
                        break
                else:
                    assert b.read(1) == b""
                    return False
            os.replace(stage, dst)
            return True

        def copy15():
            with src.open("rb") as f:
                f.seek(2)
                sync_copy(stage, lambda dest: dest.write(f.read(15)))

        with src.open("rb") as f:
            f.seek(2)
            selected = f.read(15)

        def run(key, case, i):
            op, method = case
            change = op in offsets
            if change:
                with dst.open("r+b") as f:
                    f.seek(offsets[op])
                    assert f.write(b"!") == 1
                    f.flush()
                    os.fsync(f.fileno())
                assert digest(dst) != original
            before = dst.stat()
            if method == "cmp_cli":
                _, m = command([options.cmp, "-s", src.name, dst.name], root)
            elif method == "py_compare_stage":
                changed, m = measure(compared_copy)
                assert changed == change
            elif method == "py_sync":
                _, m = measure(copy15)
            elif op == "slice":
                args = {"resource": rel(stage), "from": rel(src), "bytes": "2:17"}
                done, m = request(server, "write", args)
                assert done["committed"] and done["bytes_written"] == 15
            else:
                info, inspect = request(server, "inspect", {"resource": rel(dst)})
                args = {"resource": rel(dst), "if_version": info["version"]}
                if op == "empty_append":
                    args.update(mode="append", base64="")
                else:
                    args.update({"mode": "replace", "from": rel(src)})
                if op == "reject":
                    args["expect_bytes"] = size + 1
                    (error, _), m = measure(
                        lambda: server.call("write", args, err=True), getattr(server.p, "_handle", None)
                    )
                    assert error["structuredContent"]["error"]["code"] == "INVALID_DATA"
                else:
                    if method == "sp_cli":
                        out, m = command(
                            [E, "write", rel(dst), "--from", rel(src), "--mode", "replace",
                             "--if-version", info["version"]], D
                        )
                        done = json.loads(out)
                    else:
                        done, m = request(server, "write", args)
                    assert done["committed"] == done["changed"] == change, key
                    assert done["bytes_written"] == (size if change else 0)
                    m["receipt_B"] = done["bytes_written"]
                m.update(inspect_ms=inspect["total"], including_inspect=inspect["total"] + m["total"])
            if op == "slice":
                assert stage.read_bytes() == selected
                stage.unlink()
            if not change:
                after = dst.stat()
                assert (before.st_ino, before.st_mtime_ns) == (after.st_ino, after.st_mtime_ns)
            assert set(root.iterdir()) == {src, dst}
            assert digest(dst) == digest(src) == original
            return m

        return {"size_mib": mib, "source": original, "results": rounds(
            cases, num, 0 if mib >= 1024 else 1, 193, run
        )}


N_JSON = 125000
N_XLSX = 10000
N_DOCX = 2000
N_ZIP = 16
N_EDIT = 1000
LINE = 4096
STATUS = "review-pending"
CHANGED = "review-cleared"
assert len(STATUS) == len(CHANGED)
OLD = STATUS.encode()
NEW = CHANGED.encode()
SHEET = "Requests"
PT = 1801
XCELL = "C9001"
MEMBER = "reports/state.txt"


def jsrow(i):
    return {
        "id": i,
        "status": 200,
        "service": "api-v2",
        "path": f"/v1/job/{i:07d}",
        "pad": "a1bc2309" * 6,
    }


def textrow(i):
    prefix = f"{i:05d}: ".encode()
    return (prefix + OLD + b" " + b"z" * LINE)[: LINE - 1] + b"\n"


def unique(i):
    return f"change-{i:07d}".encode()


def positions():
    for i in range(N_EDIT):
        offset = i * LINE + 7
        yield offset, unique(i)


def make(f):
    batch = f / "matches.txt"
    batch.write_bytes(b"".join(map(textrow, range(N_EDIT))))
    with (f / "data.json").open("wb") as out:
        out.write(b'{  "ratio": 1.2300, "rows" : [\n')
        for i in range(N_JSON):
            if i:
                out.write(b",\n")
            out.write(json.dumps(jsrow(i), separators=(",", ":")).encode())
        out.write(b"\n] }\n")
    with xlsxwriter.Workbook(f / "requests.xlsx", {"constant_memory": True}) as w:
        sheet = w.add_worksheet(SHEET)
        fmt = w.add_format({"bold": True})
        sheet.write_row(0, 0, ["id", "service", "status", "metric"], fmt)
        for i in range(1, N_XLSX + 1):
            sheet.write_row(i, 0, [i, f"api-{i % 20}", 200, i * 2])
        side = w.add_worksheet("Other")
        side.write(0, 0, "preserve")
        side.write_formula("B1", "=1+2", None, 3)
    d = docx.Document()
    for i in range(1, N_DOCX + 1):
        p = d.add_paragraph()
        item = p.add_run(f"Request {i:06d} status={STATUS} detail=" + ("details " * 8))
        if i == 1:
            item.bold = True
    d.save(f / "notes.docx")
    rng = random.Random(1235)
    with zipfile.ZipFile(f / "members.zip", "w", compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr(MEMBER, b"status=" + OLD + b"\n")
        for i in range(N_ZIP):
            z.writestr(f"data/{i:03d}.bin", rng.randbytes(MiB // 4))


def zipped(p):
    with zipfile.ZipFile(p) as z:
        return {
            n: (z.getinfo(n).compress_type, hashlib.sha256(z.read(n)).hexdigest())
            for n in z.namelist()
        }


def expected(f):
    text = (f / "matches.txt").read_bytes()
    multiple = bytearray(text)
    for i, v in positions():
        assert multiple[i : i + len(v)] == OLD
        multiple[i : i + len(v)] = v
    raw = (f / "data.json").read_bytes()
    assert len(raw) < 32 * MiB
    a = raw.rfind(b'"status":200')
    assert a > 0
    exact = raw[:a] + raw[a:].replace(b'"status":200', b'"status":503', 1)
    z = zipped(f / "members.zip")
    z[MEMBER] = (zipfile.ZIP_DEFLATED, hashlib.sha256(b"status=" + NEW + b"\n").hexdigest())
    return {
        "literal": hashlib.sha256(text.replace(OLD, NEW)).hexdigest(),
        "offsets": hashlib.sha256(multiple).hexdigest(),
        "json": hashlib.sha256(exact).hexdigest(),
        "json_value": json.loads(exact),
        "zip": z,
    }


def validate(task, p, targets, sp_result):
    extra = {"result_B": p.stat().st_size}
    if task in ("literal", "offsets"):
        assert digest(p) == targets[task]
    elif task == "json":
        exact = digest(p) == targets["json"]
        if sp_result:
            assert exact
        assert exact or json.loads(p.read_bytes()) == targets["json_value"]
        extra["exact_text"] = int(exact)
    elif task == "zip":
        assert zipped(p) == targets["zip"]
        with zipfile.ZipFile(p) as z:
            assert len(z.namelist()) == N_ZIP + 1
    elif task == "docx":
        d = docx.Document(p)
        pars = d.paragraphs
        assert len(pars) == N_DOCX and pars[0].runs[0].bold
        assert all(
            v.text
            == f"Request {i:06d} status={CHANGED if i == PT else STATUS} detail=" + ("details " * 8)
            for i, v in enumerate(pars, 1)
        )
    elif task == "xlsx":
        w = openpyxl.load_workbook(p, read_only=True)
        try:
            assert w.sheetnames == [SHEET, "Other"]
            other = w["Other"]
            assert other["A1"].value == "preserve" and other["B1"].value == "=1+2"
            ws = w[SHEET]
            assert ws["A1"].font.bold
            rows = iter(ws.values)
            assert next(rows) == ("id", "service", "status", "metric")
            for i in range(1, N_XLSX + 1):
                assert next(rows) == (i, f"api-{i % 20}", 503 if i == 9000 else 200, i * 2)
            assert next(rows, None) is None
        finally:
            w.close()
    else:
        raise ValueError(task)
    return extra


def definition(task):
    return {
        "literal": ("matches.txt", {"old": STATUS, "new": CHANGED, "expect_matches": N_EDIT}),
        "offsets": ("matches.txt", None),
        "json": ("data.json", {"path": f"/rows/{N_JSON - 1}/status", "json": "503"}),
        "docx": ("notes.docx", {"paragraphs": str(PT), "old": STATUS, "new": CHANGED}),
        "xlsx": ("requests.xlsx", {"sheet": SHEET, "cells": XCELL, "json": "503"}),
        "zip": ("members.zip", {"member": MEMBER, "old": STATUS, "new": CHANGED}),
    }[task]


def rewrite(task, p, q, variant):
    if task == "literal":
        a = p.read_bytes()
        assert a.count(OLD) == N_EDIT
        q.write_bytes(a.replace(OLD, NEW))
    elif task == "offsets":
        if variant == "py_direct":
            with p.open("r+b") as fp:
                for i, v in positions():
                    fp.seek(i)
                    fp.write(v)
                fp.flush()
                os.fsync(fp.fileno())
            return
        a = bytearray(p.read_bytes())
        for i, v in positions():
            a[i : i + len(v)] = v
        q.write_bytes(a)
    elif task == "json":
        j = json.loads(p.read_bytes())
        j["rows"][-1]["status"] = 503
        q.write_bytes(json.dumps(j, separators=(",", ":")).encode())
    elif task == "xlsx":
        w = openpyxl.load_workbook(p)
        try:
            w[SHEET][XCELL] = 503
            w.save(q)
        finally:
            w.close()
    elif task == "docx":
        d = docx.Document(p)
        r = d.paragraphs[PT - 1].runs[0]
        r.text = r.text.replace(STATUS, CHANGED)
        d.save(q)
    elif task == "zip":
        with zipfile.ZipFile(p) as src, zipfile.ZipFile(q, "w") as dest:
            for item in src.infolist():
                b = src.read(item)
                if item.filename == MEMBER:
                    assert b.count(OLD) == 1
                    b = b.replace(OLD, NEW)
                dest.writestr(item, b)
    else:
        raise ValueError(task)
    if variant == "py_output":
        return
    with q.open("r+b") as out:
        os.fsync(out.fileno())
    os.replace(q, p)


def rel(p):
    return p.relative_to(D).as_posix()


def jq(p, q):
    cmd = [options.jq, "-c", "-b", "-j", ".rows[-1].status=503", p.name]
    _, m = command(cmd, p.parent, dest=q)

    def install():
        with q.open("r+b") as out:
            os.fsync(out.fileno())
        os.replace(q, p)

    _, t = measure(install)
    return {k: x + t[k] for k, x in m.items()}


def sp_cli(args, p):
    version = cli("inspect", rel(p))["version"]
    options = ["--if-version", version]
    for k, v in args.items():
        if k not in ("resource",):
            options += ["--" + k.replace("_", "-"), str(v)]
    v, m = command([str(E), "edit", rel(p), *options], D)
    return json.loads(v), m


def reviewed_group(s, path, edits, backup, original):
    """Separate preview and commit on a synthetic fixture. No human review time."""
    step = {"id": "apply", "op": "edit", "resource": rel(path),
            "edits": edits, "backup": rel(backup)}
    preview, a = request(s, "pipeline", {"steps": [dict(step, dry_run=True)]})
    proposed = preview["results"]["apply"]
    assert not preview["committed"] and proposed["change_count"] == N_EDIT
    assert not backup.exists() and digest(path) == original
    check = {"id": "check", "op": "diff", "resource": rel(path),
             "other": rel(backup), "expect_equal": False}
    params = {"steps": [dict(step, if_plan=proposed["plan"]), check],
              "return": ["apply", "check"]}
    done, b = request(s, "pipeline", params)
    assert done["committed"] == ["apply"] and not done["results"]["check"]["equal"]
    assert digest(backup) == original
    backup.unlink()
    return done["results"]["apply"], sum_two(a, b)


def suite(n):
    tasks = ("literal", "offsets", "json", "xlsx", "docx", "zip")
    with folder("edit-") as r, Server(pipeline=options.pipeline) as s:
        f = r / "fixtures"
        f.mkdir()
        make(f)
        targets = expected(f)
        files = {p.name: {"size": p.stat().st_size, "sha256": digest(p)} for p in f.iterdir()}
        tasks = list(tasks)
        random.Random(32).shuffle(tasks)
        res = {}
        for task in tasks:
            name, params = definition(task)
            p = r / name
            q = r / ("new-" + name)
            source = f / name
            methods = ["sp_version", "sp_plan", "py_stage"]
            if task != "offsets":
                methods += ["sp_output", "py_output", "sp_cli"]
            if task == "literal" and options.sed:
                methods += ["sed"]
            if task == "json" and options.jq:
                methods += ["jq"]
            if task == "offsets":
                methods += ["py_direct"]
                if options.pipeline:
                    methods += ["sp_pipeline"]

            def run(
                key, method, i, *, task=task, p=p, q=q, params=params, name=name, source=source
            ):
                assert not p.exists() and not q.exists()
                shutil.copyfile(source, p)
                if method.startswith("sp_"):
                    if task == "offsets":
                        edits = [
                            {"bytes": f"{off}:{off + len(data)}", "text": data.decode()}
                            for off, data in positions()
                        ]
                        if method == "sp_pipeline":
                            v, m = reviewed_group(s, p, edits, q, files[name]["sha256"])
                        else:
                            v, m = guarded(
                                s,
                                "edit",
                                {"resource": rel(p), "edits": edits},
                                plan=method == "sp_plan",
                            )
                        assert v["committed"] and v["change_count"] == N_EDIT
                    else:
                        args = dict(resource=rel(p), **params)
                        if method == "sp_output":
                            args["output"] = rel(q)
                        if method == "sp_cli":
                            v, m = sp_cli(args, p)
                        else:
                            v, m = guarded(s, "edit", args, plan=method == "sp_plan")
                        assert v["committed"]
                        if task == "literal":
                            assert v["change_count"] == N_EDIT
                        m["receipt_B"] = v["bytes_written"]
                elif method.startswith("py_"):
                    _, m = measure(lambda: rewrite(task, p, q, method))
                elif method == "sed":
                    _, m = command([options.sed, "-b", "-i", f"s/{STATUS}/{CHANGED}/g", p.name], r)
                elif method == "jq":
                    m = jq(p, q)
                else:
                    raise ValueError(key)
                m.update(
                    validate(
                        task,
                        q if method.endswith("_output") else p,
                        targets,
                        method.startswith("sp_"),
                    )
                )
                if method.endswith("_output"):
                    assert digest(p) == files[name]["sha256"]
                    q.unlink()
                p.unlink()
                assert set(r.iterdir()) == {f}
                return m

            group = rounds({task + "/" + v: v for v in methods}, n, 1, 452 + tasks.index(task), run)
            res.update(group)
        return {"files": files, "results": res}


def parse():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("exe", type=Path)
    p.add_argument("--temp-dir", type=Path, default=os.getenv("TEST_TMPDIR"))
    p.add_argument("--mib", type=int, default=8, help="size of generated log, 0 skips this test")
    p.add_argument("--runs", type=int, default=3, help="paired rounds for the log")
    p.add_argument("--documents", action="store_true")
    p.add_argument("--transfers", action="store_true", help="Check replace, short transfers and rejected lengths")
    p.add_argument("--cmp", help="optional GNU cmp path for --transfers")
    p.add_argument("--pipeline", action="store_true", help="also time reviewed backups and, with --documents, a grouped pipeline edit")
    p.add_argument("--rounds", type=int, default=5, help="paired rounds for the document suite")
    p.add_argument("--jq", help="optional jq path")
    p.add_argument("--sed", help="optional GNU sed path")
    p.add_argument("--dd", help="optional GNU dd path")
    args = p.parse_args()
    if not __debug__:
        p.error("Run without -O to keep the correctness checks")
    if not 0 <= args.mib <= 4096 or (not args.mib and not args.documents):
        p.error("Use 1..4096 MiB or 0 with --documents")
    if min(args.runs, args.rounds) < 1:
        p.error("At least one run required")
    if args.transfers and not args.mib:
        p.error("--transfers needs a positive --mib")
    if args.cmp and not args.transfers:
        p.error("--cmp needs --transfers")
    for key in ("jq", "dd", "sed", "cmp"):
        name = getattr(args, key)
        if name:
            tool = shutil.which(name)
            if tool is None:
                p.error(f"Cannot find {key}")
            setattr(args, key, str(Path(tool).resolve()))
    return args


if __name__ == "__main__":
    options = parse()
    E = options.exe.resolve(strict=True)
    report = {
        "tool": sp.check_output([E, "--version"], text=True).strip(),
        "sha256": digest(E),
        "platform": platform.system(),
        "arch": platform.machine(),
        "python": platform.python_version(),
        "units": {"total": "ms", "read_B": "process bytes", "write_B": "process bytes"},
        "method": "Fixed shuffled order, p50 and nearest-rank p95. Includes client JSON for MCP. Source inspection measured separately.",
    }
    if options.jq:
        report["jq"] = sp.check_output([options.jq, "--version"], text=True).strip()
    if options.documents:
        import docx
        import openpyxl
        import xlsxwriter

        report["libraries"] = {
            "python-docx": docx.__version__,
            "openpyxl": openpyxl.__version__,
            "XlsxWriter": xlsxwriter.__version__,
        }
    with tempfile.TemporaryDirectory(prefix="spanpaw-edits-", dir=options.temp_dir) as tmp:
        D = Path(tmp).resolve()
        if options.mib:
            if options.mib >= 1024:
                io_suite(2, 1)
            report["log"] = io_suite(options.mib, options.runs)
            if options.transfers:
                report["transfers"] = transfer_suite(options.mib, options.runs)
        if options.documents:
            report["documents"] = suite(options.rounds)
    print(json.dumps(report, ensure_ascii=False, indent=2))
