"""Require an actual Linux FICLONE in a versioned edit on a capable volume."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile


def check(exe, parent):
    with tempfile.TemporaryDirectory(prefix="spanpaw-clone-", dir=parent) as folder:
        root = Path(folder)
        target = root / "sample.bin"
        original = bytes(range(256)) * 65536 + b"unaligned trailer"
        target.write_bytes(original)
        before = json.loads(subprocess.check_output(
            [exe, "read", target.name, "--since", "end", "--as", "binary"], cwd=root))
        start = (len(original) // 2) - 3
        end = start + 10
        replacement = b"0123456789"
        trace = root / "calls.log"
        with target.open("rb") as held:
            saved = json.loads(subprocess.check_output(
                ["strace", "-qq", "-o", trace, "-e", "trace=ioctl", exe, "edit", target.name,
                 "--bytes", f"{start}:{end}", "--text", replacement.decode(),
                 "--if-version", before["version"]], cwd=root))
            calls = trace.read_text(encoding="utf8")
            if not re.search(r"ioctl\(.*(?:FICLONE\b|BTRFS_IOC_CLONE\b|0x40049409).*=\s*0\s*$",
                             calls, re.MULTILINE):
                raise RuntimeError("No successful FICLONE. The ordinary copy path cannot pass this test.")
            assert saved["committed"] and saved["previous_version"] == before["version"]
            assert saved["bytes_written"] == len(original)
            assert held.read() == original
            assert target.read_bytes() == original[:start] + replacement + original[end:]
            assert saved["version"] != before["version"]
        print(f"FICLONE verified. Staged {len(original)} bytes, changed 10, old handle intact.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--temp-dir", type=Path, required=True)
    args = parser.parse_args()
    if not __debug__:
        parser.error("Enable Python assertions to verify copy-on-write behavior")
    check(args.exe.resolve(strict=True), args.temp_dir.resolve(strict=True))
