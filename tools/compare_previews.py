"""Benchmark 480px previews on synthetic fixtures and check each result.

Windows x64 with the .NET Framework C# compiler, Pillow and NumPy required.
MCP and WIC totals include the client round trip with base64 payloads.
Pillow runs in process. Pixel checks run outside the timer.
"""

import argparse
import base64
import contextlib
import hashlib
import io
import json
import math
import os
import shutil
import subprocess as sp
import sys
import tempfile
from pathlib import Path

import numpy as np
import PIL
from compare_edits import callid, digest, elapsed, rounds, tick
from PIL import Image, ImageOps

ROOT = Path(__file__).resolve().parent.parent


def generate():

    rng = np.random.default_rng(47293)

    def source(w, h, ns=7):
        yy, xx = np.ogrid[:h, :w]
        plane = (
            np.sin(xx / 51) * 34 + np.cos(yy / 35) * 35 + np.sin((xx - yy) / 377) * 34 + 119
        ).astype(np.int16)
        planes = []
        for c in range(3):
            noise = rng.integers(-ns, ns + 1, (h, w), dtype=np.int16)
            planes.append(
                np.clip(np.roll(plane, 127 * c, axis=0) + noise + 6 * c, 0, 255).astype(np.uint8)
            )
        return Image.fromarray(np.stack(planes, axis=2))

    Image.new("RGB", (640, 360), (78, 137, 191)).save("preview.jpg")
    for k in range(64):
        Image.new("RGB", (640 + k, 360 + k), (78, 137, 191 + k)).save(f"img-{k}.jpg")
    meta = Image.Exif()
    meta[0x112] = 6
    meta[0x010E] = "test-only orientation fixture"
    medium = source(1920, 1080)
    medium.save("scene2.jpg", quality=88, subsampling=2)
    medium.save("scene2-rotate.jpg", quality=88, subsampling=2, exif=meta)
    medium.save("scene2-progressive.jpg", quality=88, subsampling=2, progressive=True)
    medium.save("scene2.png", compress_level=2)
    medium.save("scene2.webp", quality=84, method=3)
    large = source(4000, 3000)
    large.save("scene12.jpg", quality=85, subsampling=2)
    large.save("scene12-fat.jpg", quality=96, subsampling=0)
    shutil.copyfile(ROOT / "examples" / "brand" / "spanpaw-cover.png", "cover.png")


class Server:
    def __init__(self, cache=True):
        self.seq = 0
        env = {k: v for k, v in os.environ.items() if not k.startswith("SPANPAW_")}
        if not cache:
            env["SPANPAW_NO_CACHE"] = "1"
        self.p = sp.Popen([E, "mcp", "--root", "."], stdin=sp.PIPE, stdout=sp.PIPE, cwd=D, env=env)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.p.stdin.close()
        assert self.p.wait(timeout=20) == 0
        self.p.stdout.close()

    def call(self, op, args):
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
        frame = json.loads(data)
        t3 = tick()
        assert frame["id"] == self.seq and not frame["result"].get("isError")
        return frame["result"], {
            "total": elapsed(t0, t3),
            "wire": elapsed(t1, t2),
            "client_json": elapsed(t2, t3),
            "encode": elapsed(t0, t1),
            "bytes": len(data),
        }


def validate_image(res, edge=None, raw=None):
    m = res["structuredContent"]
    (img,) = [p for p in res["content"] if p["type"] == "image"]
    assert "data_b64" not in m and img["mimeType"] == m["mime_type"]
    b = base64.b64decode(img["data"], validate=True)
    assert m["state"] == "done"
    if edge is not None:
        assert max(m["width"], m["height"]) <= edge and m["preview"] and m["image_bytes"] == len(b)
    if raw:
        assert b == Path(raw).read_bytes()
    with Image.open(io.BytesIO(b)) as f:
        assert f.size == (m["width"], m["height"])
        if edge is not None:
            assert not f.getexif()
    with Image.open(io.BytesIO(b)) as f:
        f.verify()
    return b


def timed(fn):
    a = tick()
    r = fn()
    return r, elapsed(a, tick())


class Wic:
    def __init__(self):
        self.p = sp.Popen([S / "wic.exe"], cwd=D, stdin=sp.PIPE, stdout=sp.PIPE)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.p.stdin.close()
        assert self.p.wait(timeout=20) == 0
        self.p.stdout.close()

    def run(self, cmd):
        start = tick()
        self.p.stdin.write((cmd + "\n").encode("ascii"))
        self.p.stdin.flush()
        line = self.p.stdout.readline().rstrip(b"\r\n")
        t = tick()
        assert line and not line.startswith(b"ERR"), (cmd, line[:256])
        timing, v = line.split(b" ", 1)
        return v, {"core": float(timing), "total": elapsed(start, t), "bytes": len(v)}


def build():
    net = Path(os.environ["WINDIR"]) / "Microsoft.NET/Framework64/v4.0.30319"
    sp.run(
        [
            net / "csc.exe",
            "/nologo",
            "/optimize+",
            f"/out:{S / 'wic.exe'}",
            *[
                f"/r:{net / x}"
                for x in ("System.Xaml.dll", "WPF/PresentationCore.dll", "WPF/WindowsBase.dll")
            ],
            ROOT / "tools" / "PreviewNative.cs",
        ],
        cwd=S,
        check=True,
        stdout=sys.stderr,
    )


def canonical(f, edge):
    with Image.open(D / f) as s:
        p = ImageOps.exif_transpose(s)
        p.thumbnail((edge, edge), Image.Resampling.LANCZOS, reducing_gap=None)
        return np.array(p.convert("RGB"), dtype=np.float32)


def sample(b, base, n):
    with Image.open(io.BytesIO(b)) as v:
        assert v.size == (base.shape[1], base.shape[0]), (n, v.size, base.shape)
        assert not v.getexif()
        delta = np.array(v.convert("RGB"), dtype=np.float32) - base
        mse = float((delta * delta).mean())
        return {
            "width": v.width,
            "height": v.height,
            "image_bytes": len(b),
            "digest": hashlib.sha256(b).hexdigest(),
            "mae": float(np.abs(delta).mean()),
            "psnr": round(10 * math.log10(255**2 / mse), 3) if mse else None,
        }


def pillow(f, edge):
    with Image.open(D / f) as v:
        v.thumbnail((edge, edge), Image.Resampling.LANCZOS)
        out = io.BytesIO()
        if f.endswith(".jpg"):
            v.save(out, "JPEG", quality=85)
        else:
            v.save(out, "PNG", compress_level=1)
        return base64.b64encode(out.getvalue())


def one(w, m, mode, f, edge):
    if mode == "span":
        res, t = m.call("read", {"resource": f, "max_edge": edge})
        b = validate_image(res, edge=edge)
    elif mode.startswith("wic"):
        act = "full" if mode == "wic_full" else "resize"
        base, t = w.run(f"{act} {f} {edge} 85")
        b = base64.b64decode(base, validate=True)
    elif mode == "pil":
        base, ms = timed(lambda: pillow(f, edge))
        t = {"core": ms, "bytes": len(base)}
        b = base64.b64decode(base, validate=True)
    else:
        raise AssertionError
    return b, t


def real():
    quality = {}
    inputs = [
        "preview.jpg",
        "scene2.jpg",
        "scene12.jpg",
        "scene2.png",
        "scene2-progressive.jpg",
        "cover.png",
        "scene12-fat.jpg",
        "scene2-rotate.jpg",
        "scene2.webp",
    ]
    ref = {f: canonical(f, 480) for f in inputs}
    with Wic() as w, Server(cache=False) as m:
        a = {}
        for f in inputs:
            modes = (
                ["span"]
                if f.endswith(("rotate.jpg", ".webp"))
                else ["span", "wic", "pil"]
                + (["wic_full"] if f in ("scene2.jpg", "scene12.jpg") else [])
            )
            for label in modes:
                a[f + "::" + label] = (label, f, 480)

        def check(key, v, i):
            b, t = one(w, m, *v)
            if key not in quality:
                quality[key] = sample(b, ref[v[1]], key)
            assert hashlib.sha256(b).hexdigest() == quality[key]["digest"], (key, i)
            return t

        b = rounds(a, options.rounds, 2, 3493, check)
        return b, quality


def dimensions():
    with Wic() as w, Server() as m:

        def check(cmd, expect):
            v, t = w.run(cmd)
            assert v == expect
            return t

        def measure(s, n):
            result, t = s.call(
                "inspect",
                {"resource": "preview.jpg" if n == 1 else [f"img-{i}.jpg" for i in range(n)]},
            )
            vals = result["structuredContent"]
            rows = vals["items"] if n > 1 else [vals]
            assert [(v["width"], v["height"]) for v in rows] == [
                (640 + i, 360 + i) for i in range(n)
            ]
            return t

        a = {}
        for n in [1, 8, 40, 64]:
            expect = ",".join(f"{640 + i}x{360 + i}" for i in range(n)).encode()
            a[f"wic_{n:02}"] = lambda n=n, exp=expect: check(
                "dim preview.jpg" if n == 1 else f"batch {n} 8", exp
            )
            a[f"span_{n:02}"] = lambda n=n: measure(m, n)
        b = rounds(a, 81 if options.rounds == 21 else options.rounds, 8, 1145)
        return b


def revisits():
    report = {}
    for f in ("scene2.jpg", "scene12.jpg", "scene2.png", "cover.png", "scene12-fat.jpg"):
        with Server() as cached, Server() as varying, Server(cache=False) as cold:

            def read_one(s, edge, f=f):
                v, t = s.call("read", {"resource": f, "max_edge": edge})
                m = v["structuredContent"]
                assert m["width"] == edge and m["preview"]
                return t

            for s in [cached, varying, cold]:
                read_one(s, 480)

            def exercise(k, v, i):
                if k == "alt":
                    read_one(v, 240)  # disturb the key, time only the same 480 request
                return read_one(v, 480)

            b = rounds(
                {"same": cached, "alt": varying, "off": cold},
                19 if options.rounds == 21 else options.rounds,
                3,
                311,
                exercise,
            )
            report[f] = b
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--temp-dir", type=Path, default=os.getenv("TEST_TMPDIR"))
    parser.add_argument(
        "--rounds",
        type=int,
        default=21,
        help="default profile uses 21 preview, 19 revisit and 81 metadata rounds",
    )
    options = parser.parse_args()
    if not __debug__ or os.name != "nt" or options.rounds < 1:
        parser.error("Run on Windows with assertions and at least one round")
    E = options.exe.resolve(strict=True)
    report = {
        "tool": sp.check_output([E, "--version"], text=True).strip(),
        "sha256": digest(E),
        "numpy": np.__version__,
        "pillow": PIL.__version__,
    }
    with tempfile.TemporaryDirectory(prefix="spanpaw-vision-", dir=options.temp_dir) as tmp:
        D = Path(tmp).resolve()
        S = D / "native"
        S.mkdir()
        build()
        with contextlib.chdir(D):
            generate()
            report["inputs"] = {f.name: digest(f) for f in D.glob("scene*")}
            report["preview"], report["quality"] = real()
            report["revisit"] = revisits()
            report["dim_paired"] = dimensions()
    print(json.dumps(report, indent=2))
