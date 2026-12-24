"""Exercise guarded direct appends and bounded polling on disposable local files."""

import argparse
import base64
import json
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Barrier
import subprocess
import tempfile
import unittest

from check_edits import structured_session


class LargeIO(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="spanpaw-large-io-", dir=TEMP)
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.p = self.root / "run.log"
        self.p.write_bytes(b"start\r\n")

    def cli(self, *args, error=None):
        run = subprocess.run(
            [EXE, *args], cwd=self.root, capture_output=True, timeout=20
        )
        out = run.stdout or run.stderr
        self.assertTrue(out, (args, run.returncode))
        r = json.loads(out)
        if error:
            self.assertNotEqual(run.returncode, 0, (args, r))
            self.assertEqual(r["error"]["code"], error, (args, r))
        else:
            self.assertEqual(run.returncode, 0, (args, r))
        return r

    def version(self):
        return self.cli("inspect", self.p.name)["version"]

    def append(self, version, *args, error=None):
        return self.cli(
            "write", self.p.name, "--mode", "append", "--strategy", "direct",
            "--if-version", version, *args, error=error,
        )

    def delta(self, mark, *args, error=None):
        return self.cli("read", self.p.name, "--since", mark, *args, error=error)

    def test_append_identity_receipt_replay_and_default(self):
        old = self.version()
        identity = self.p.stat().st_ino
        r = self.append(old, "--text", "结果\r\n", "--expect-bytes", "15")
        self.assertEqual(self.p.read_bytes(), "start\r\n结果\r\n".encode())
        self.assertEqual(identity, self.p.stat().st_ino)
        self.assertTrue(r["committed"] and r["range_verified"])
        self.assertEqual(r["strategy"], "direct")
        self.assertEqual((r["previous_bytes"], r["result_bytes"], r["bytes_written"]), (7, 15, 8))
        self.assertEqual((r["previous_version"], r["version"]), (old, self.version()))
        self.append(old, "--text", "again", error="VERSION_CONFLICT")
        self.assertEqual(self.p.stat().st_size, 15)
        r = self.cli("write", self.p.name, "--mode", "append", "--if-version",
                     self.version(), "--text", "ok")
        self.assertTrue(r["committed"])
        self.assertNotEqual(identity, self.p.stat().st_ino)
        self.assertEqual(self.p.read_bytes(), "start\r\n结果\r\nok".encode())

    def test_one_writer_per_version(self):
        # Starting the processes together exercises both the path lock and
        # the stale-version path. A winner is never chosen in advance.
        with ThreadPoolExecutor(max_workers=6) as pool:
            for i in range(5):
                start = self.delta("end")
                gate = Barrier(6, timeout=20)

                def write(idx):
                    data = f"round {i} writer {idx}\n"
                    gate.wait()
                    p = subprocess.run(
                        [EXE, "write", self.p.name, "--mode", "append",
                         "--strategy", "direct", "--if-version", start["version"],
                         "--text", data], cwd=self.root, capture_output=True, timeout=30,
                    )
                    return data, p.returncode, json.loads(p.stdout or p.stderr)

                results = list(pool.map(write, range(6)))
                won = [(data, reply) for data, code, reply in results if code == 0]
                self.assertEqual(len(won), 1, results)
                for _, code, reply in results:
                    if code:
                        self.assertEqual(reply["error"]["code"], "VERSION_CONFLICT", results)
                        self.assertFalse(reply.get("committed"))
                data, receipt = won[0]
                self.assertTrue(receipt["committed"] and receipt["range_verified"])
                delta = self.delta(start["checkpoint"])
                self.assertEqual((delta["text"], delta["version"]), (data, receipt["version"]))

    def test_append_preflight(self):
        v = self.version()
        for extra, err in [
            (["--dry-run"], "INVALID_ARGUMENT"),
            (["--if-plan", "staged"], "INVALID_ARGUMENT"),
            (["--backup", "b"], "INVALID_ARGUMENT"),
            (["--expect-bytes", "77"], "INVALID_DATA"),
            (["--max-input-bytes", "1"], "INPUT_LIMIT"),
            (["--max-bytes", "120"], "BUDGET_TOO_SMALL"),
            (["--max-tokens", "80"], "BUDGET_TOO_SMALL"),
            (["--encoding", "utf-16le"], "INVALID_ARGUMENT"),
        ]:
            self.append(v, "--text", "extra", *extra, error=err)
        self.append(v, "--from", self.p.name, error="INVALID_ARGUMENT")
        for mode in ("create", "replace", "append"):
            self.cli("write", self.p.name, "--strategy", "direct", "--mode",
                     mode, "--text", "unsafe", error="INVALID_ARGUMENT")
        self.assertEqual(self.p.read_bytes(), b"start\r\n")
        self.assertEqual(self.version(), v)
        self.assertEqual(list(self.root.iterdir()), [self.p])

    def test_since_joins_chunks_without_duplicates(self):
        mark = self.delta("end")
        self.assertEqual((mark["start"], mark["end"], mark["text"]), (7, 7, ""))
        raw = "雪\r\n".encode()
        for data, want in [(raw[:2], ""), (raw[2:]+b"part", "雪\r\npart"), (b"ial\n", "ial\n"), (b"", "")]:
            with self.p.open("ab") as fp:
                fp.write(data)
            prev = mark
            mark = self.delta(prev["checkpoint"])
            self.assertEqual((mark["text"], mark["start"]), (want, prev["end"]))
            self.assertEqual(mark["end"] - mark["start"], len(want.encode()))
        self.assertEqual(mark["end"], self.p.stat().st_size)
        self.assertEqual(self.delta("start")["text"], self.p.read_bytes().decode())

    def test_since_refuses_changed_boundaries(self):
        mark = self.delta("end")["checkpoint"]
        p = self.p
        self.delta(mark + "a", error="STALE_CHECKPOINT")
        self.delta(mark, "--as", "binary", error="STALE_CHECKPOINT")
        p.write_bytes(b"short")
        self.delta(mark, error="STALE_CHECKPOINT")
        p.write_bytes(b"rewrite plus more")
        self.delta(mark, error="STALE_CHECKPOINT")
        mark = self.delta("end")["checkpoint"]
        p.rename(self.root / "old.log")
        p.write_bytes(b"rewrite plus more additional content")
        self.delta(mark, error="STALE_CHECKPOINT")

    def test_since_direct_composition(self):
        r = self.delta("end")
        self.append(r["version"], "--text", "fresh\n")
        chunk = self.delta(r["checkpoint"])
        self.assertEqual(chunk["text"], "fresh\n")
        self.assertEqual(chunk["version"], self.version())
        self.cli("write", self.p.name, "--mode", "append", "--if-version",
                 chunk["version"], "--text", "staged\n")
        self.delta(chunk["checkpoint"], error="STALE_CHECKPOINT")

    def test_direct_guarded_raw_and_empty(self):
        self.p.write_bytes(b"\xff\xfeA\x00")
        v = self.version()
        self.append(v, "--text", "x", error="INVALID_DATA")
        r = self.append(v, "--base64", "")
        self.assertFalse(r["committed"] or r["changed"] or r["range_verified"])
        self.assertEqual(self.version(), v)
        r = self.append(v, "--base64", "AP8=", "--max-tokens", "180")
        self.assertEqual((r["bytes_written"], self.p.read_bytes()), (2, b"\xff\xfeA\x00\x00\xff"))
        self.p.write_bytes(b"\xe9\x9b")
        self.append(self.version(), "--text", "x", error="INVALID_DATA")
        self.assertEqual(self.p.read_bytes(), b"\xe9\x9b")

    def test_delta_small_pages_and_scan_cap(self):
        self.p.write_bytes((b"old\n" * 262144))
        mark = self.delta("end", "--max-scan-bytes", "4096")["checkpoint"]
        start = self.p.stat().st_size
        extra = ("🚀\r\n雪\t" * 29).encode()
        with self.p.open("ab") as f:
            f.write(extra)
        self.delta(mark, "--max-scan-bytes", "4096", error="SCAN_LIMIT")
        self.delta(mark, "--max-bytes", "96", error="BUDGET_TOO_SMALL")
        found = bytearray()
        for _ in range(100):
            chunk = self.delta(mark, "--max-bytes", "312", "--max-scan-bytes", "4148", "--max-tokens", "180")
            self.assertEqual(chunk["start"], start + len(found))
            self.assertTrue(chunk["text"])
            found.extend(chunk["text"].encode())
            self.assertEqual(chunk["end"], start + len(found))
            mark = chunk["checkpoint"]
            if chunk["state"] == "done":
                break
            self.assertEqual(chunk["state"], "more")
        self.assertEqual(found, extra)
        self.assertEqual(self.delta(mark)["text"], "")
        with self.p.open("r+b") as f:
            f.write(b"new")
            f.seek(0, 2)
            f.write(b"and more")
        self.delta(mark, error="STALE_CHECKPOINT")

    def test_binary_poll_on_mcp_and_cli(self):
        self.p.write_bytes(b"")
        mark = self.delta("end", "--as", "binary")["checkpoint"]
        expected = bytes(range(256)) * 24
        self.p.write_bytes(expected)
        out = bytearray()
        with structured_session(EXE, self.root) as call:
            for _ in range(100):
                part = call("io_read", {"resource": self.p.name, "since": mark,
                                       "as": "binary", "max_bytes": 512, "compact": True})
                self.assertEqual(part["start"], len(out))
                out += base64.b64decode(part["data_b64"], validate=True)
                mark = part["checkpoint"]
                if part["state"] == "done":
                    break
        self.assertEqual(out, expected)
        self.assertEqual(self.delta(mark, "--as", "binary")["data_b64"], "")
        self.delta("start", error="INVALID_DATA")

    def test_direct_mcp_access(self):
        location = self.root / "out"
        location.mkdir()
        copy = location / "copy.log"
        copy.write_bytes(b"")
        args = {"resource": "out/copy.log", "mode": "append", "strategy": "direct",
                "text": "❄\n", "if_version": self.cli("inspect", "out/copy.log")["version"]}
        with structured_session(EXE, self.root, "--write-root", "out") as call:
            call("io_write", args, "ACCESS_DENIED")
        with structured_session(EXE, self.root, "--write-root", "out", "--allow-edit") as call:
            call("io_write", dict(args, resource=self.p.name, if_version=self.version()), "ACCESS_DENIED")
            checkpoint = call("io_read", {"resource": "out/copy.log", "since": "end"})
            r = call("io_write", args)
            self.assertTrue(r["committed"] and r["range_verified"])
            call("io_write", args, "VERSION_CONFLICT")
            poll = call("io_read", {"resource": "out/copy.log", "since": checkpoint["checkpoint"]})
            self.assertEqual((poll["text"], poll["version"]), ("❄\n", r["version"]))
        self.assertEqual(self.p.read_bytes(), b"start\r\n")
        self.assertEqual(copy.read_bytes(), "❄\n".encode())

    def test_unsupported_inputs_fail_closed(self):
        for options in [
            ["--full"], ["--lines", "1"], ["--rows", "1"], ["--view", "lines"],
            ["--cursor", "cursor"], ["--save-next", "book"], ["--as", "csv"],
            ["--limit", "2"], ["--member", "text.log"], ["--reverse"], ["--encoding", "gbk"],
        ]:
            self.delta("end", *options, error="INVALID_ARGUMENT")
        self.cli("read", self.p.name, self.p.name, "--since", "end", error="INVALID_ARGUMENT")
        self.cli("read", ".", "--since", "end", error="INVALID_ARGUMENT")
        self.cli("read", "-", "--since", "end", error="INVALID_ARGUMENT")
        self.assertEqual(list(self.root.iterdir()), [self.p])

    def test_direct_and_old_page_cursors_remain_distinct(self):
        self.p.write_bytes(b"a\nb\n")
        page = self.cli("read", self.p.name, "--limit", "1")
        end = self.delta("end")
        self.append(page["version"], "--text", "only new\n")
        self.cli("read", self.p.name, "--limit", "1", "--cursor", page["next"], error="STALE_CURSOR")
        self.assertEqual(self.delta(end["checkpoint"])["text"], "only new\n")
        self.delta(page["next"], error="STALE_CHECKPOINT")
        now = self.delta("end")
        self.cli("read", self.p.name, "--cursor", now["checkpoint"], error="STALE_CURSOR")
        self.assertEqual(self.delta(now["checkpoint"])["checkpoint"], now["checkpoint"])

    def test_direct_preserves_guards_and_links(self):
        self.p.write_bytes(b"seed\n")
        v = self.version()
        self.cli("write", self.p.name, "--mode", "append", "--strategy", "unknown",
                 "--text", "x", "--if-version", v, error="INVALID_ARGUMENT")
        old = self.p.stat().st_ino
        for bad in (["--kind", "directory"], ["--member", "child"], ["--bom"], ["--json", "true"]):
            self.append(v, "--text", "x", *bad, error="INVALID_ARGUMENT")
        self.assertEqual(self.p.stat().st_ino, old)
        link = self.root / "linked.log"
        link.hardlink_to(self.p)
        self.append(self.version(), "--text", "x", error="UNSUPPORTED")
        self.assertEqual(link.read_bytes(), b"seed\n")
        link.unlink()
        self.cli("write", self.p.name, "--mode", "append", "--strategy", "staged",
                 "--text", "x", "--if-version", self.version())
        self.assertEqual(self.p.read_bytes(), b"seed\nx")
        self.assertNotEqual(self.p.stat().st_ino, old)

    def test_staged_ranges_preserve_every_unedited_byte(self):
        location = self.root / "out"
        location.mkdir()
        path = location / "record.bin"
        seed = bytes(range(256)) * 32768 + b"unaligned tail"
        path.write_bytes(seed)
        old = path.stat().st_ino
        name = "out/record.bin"
        before = self.cli("inspect", name)["version"]
        expected = bytearray(seed)
        patches = []
        for start in (0, 262139, len(seed) // 2, len(seed) - 10):
            data = b"0123456789"
            expected[start:start + 10] = data
            patches.append({"bytes": f"{start}:{start + 10}", "text": data.decode()})
        base = {"resource": name, "edits": patches}
        with structured_session(EXE, self.root, "--write-root", "out", "--allow-edit") as call:
            call("io_edit", dict(base, if_version=before, max_bytes=160), "BUDGET_TOO_SMALL")
            self.assertEqual(path.read_bytes(), seed)
            self.assertEqual(path.stat().st_ino, old)
            done = call("io_edit", dict(base, if_version=before, backup="out/original.bin"))
            self.assertTrue(done["committed"])
            self.assertEqual(done["bytes_written"], len(seed))
            self.assertEqual((location / "original.bin").read_bytes(), seed)
            self.assertEqual(path.read_bytes(), expected)
            saved = path.stat().st_ino
            self.assertNotEqual(saved, old)
            call("io_edit", dict(base, if_version=before), "VERSION_CONFLICT")
            noop = call("io_edit", dict(base, if_version=done["version"]))
            self.assertFalse(noop["committed"] or noop["changed"])
            self.assertEqual(path.stat().st_ino, saved)
            # All earlier ranges already match. Only the last one changes.
            patches[-1]["text"] = "ABCDEFGHIJ"
            preview = call("io_edit", dict(base, dry_run=True))
            self.assertEqual(path.read_bytes(), expected)
            self.assertEqual(preview["change_count"], 4)
            final = call("io_edit", dict(base, if_plan=preview["plan"], verify=True))
            self.assertTrue(final["committed"] and final["verified"])
            expected[-10:] = b"ABCDEFGHIJ"
            self.assertEqual(path.read_bytes(), expected)
            self.assertEqual(sorted(p.name for p in location.iterdir()), ["original.bin", "record.bin"])

    def test_since_crosses_sampling_boundaries(self):
        for initial in (0, 1, 254, 256, 3838, 3840, 4095, 4096, 4100, 16384):
            data = b"x" * initial
            self.p.write_bytes(data)
            old = self.delta("end", "--max-scan-bytes", "4096")
            for extra in (b"z", b"y" * 11, b"r" * 4097):
                with self.p.open("ab") as target:
                    target.write(extra)
                now = self.delta(old["checkpoint"], "--max-scan-bytes", str(4096+len(extra)))
                self.assertEqual(now["text"].encode(), extra)
                self.assertEqual(now["checkpoint"], self.delta("end")["checkpoint"])
                old = now
        with self.p.open("r+b") as f:
            f.seek(-2, 2)
            f.write(b"oops\n")
        self.delta(old["checkpoint"], error="STALE_CHECKPOINT")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("exe", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    args, tests = parser.parse_known_args()
    EXE = args.exe.resolve(strict=True)
    TEMP = args.temp_dir
    unittest.main(argv=[__file__, *tests], verbosity=2)
