"""Verify the candidate on its native Unix host. The test driver only needs Python 3.9+."""

import argparse
import hashlib
import http.client
import json
import os
import platform
import re
import signal
import subprocess as sp
import tarfile
import tempfile
import time
from pathlib import Path


def fixtures(dest):
    # Prepare on the build host. No user files or credentials are transferred.
    import segno
    from PIL import Image, ImageOps
    from rmqrcode import ErrorCorrectionLevel, QRImage, rMQR

    dest.mkdir(exist_ok=False)
    segno.make_micro("12345").save(str(dest / "micro.png"), scale=10, border=4)
    code = rMQR("R11x43", ErrorCorrectionLevel.M)
    code.add_segment("12345")
    code.make()
    QRImage(code, module_size=6).save(str(dest / "rm.png"))
    with Image.open(dest / "rm.png") as im:
        rm = ImageOps.expand(im.convert("L"), 40, 255)
    rm.save(dest / "rm.png")
    frames = [
        Image.new("RGB", (160, 90), color) for color in ("orange", "blue", "green")
    ]
    frames[0].save(dest / "blank.png")
    frames[0].save(
        dest / "frame.gif",
        save_all=True,
        append_images=frames[1:],
        duration=[50, 100, 150],
        loop=2,
    )
    (dest / "bad.jpg").write_bytes(b"\xff\xd8\xff\xe0\0\x0eJFIF")


def api(exe, env, d):
    with tempfile.TemporaryFile() as log:
        p = sp.Popen(
            [exe, "serve", "--addr", "127.0.0.1:0", "--no-auth"],
            cwd=d,
            env=env,
            stderr=log,
        )
        try:
            for _ in range(400):
                match = re.search(
                    rb"127\.0\.0\.1:(\d+)/api/v1/health", os.pread(log.fileno(), 512, 0)
                )
                if match:
                    break
                assert p.poll() is None, "serve exited"
                time.sleep(0.025)
            assert match
            c = http.client.HTTPConnection("127.0.0.1", int(match[1]), timeout=5)
            c.request("GET", "/api/v1/health")
            assert json.load(c.getresponse()) == {"status": "ok"}
            payload = (
                b'--itb\r\nContent-Disposition: form-data; name="input"; filename="a.png"\r\n\r\n'
                + (d / "blank.png").read_bytes()
                + b"\r\n--itb--\r\n"
            )
            c.request(
                "POST",
                "/api/v1/inspect",
                payload,
                {"Content-Type": "multipart/form-data; boundary=itb"},
            )
            assert json.load(c.getresponse())["image"]["width"] == 160
            c.close()
        finally:
            if p.poll() is None:
                p.send_signal(signal.SIGINT)
                assert p.wait(12) == 0


def check(archive, expected, data):
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    assert digest == expected
    system = {"Darwin": "macos", "Linux": "linux"}[platform.system()]
    arch = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "amd64"}[platform.machine()]
    base = "itb-" + system + "-" + arch
    if system == "macos":
        assert (
            sp.run(
                ["/usr/sbin/sysctl", "-in", "sysctl.proc_translated"],
                capture_output=True,
                check=False,
            ).stdout.strip()
            != b"1"
        )
    version = archive.name.split("_")[1]
    assert archive.name == f"itb_{version}_{system}_{arch}.tar.gz"
    with tempfile.TemporaryDirectory(dir=Path.cwd()) as td:
        d = Path(td).resolve()
        install = d / "只读安装"
        install.mkdir()
        exe = install / "itb"
        with tarfile.open(archive) as tf:
            names = tf.getnames()
            assert len(names) == len(set(names))
            for member in tf:
                name = Path(member.name)
                assert (
                    member.isfile() and name.parts[0] == base and ".." not in name.parts
                )
                target = install / name.relative_to(base)
                target.parent.mkdir(exist_ok=True)
                target.write_bytes(tf.extractfile(member).read())
                target.chmod(0o555 if target == exe else 0o444)
        for script in ["itb.bash", "_itb", "itb.fish", "_itb.ps1"]:
            assert (install / "completions" / script).stat().st_size > 100
        for f in ("rm.png", "micro.png", "bad.jpg", "blank.png", "frame.gif"):
            (d / f).write_bytes((data / f).read_bytes())
        cache = d / "cache"
        cache.mkdir(mode=0o500)
        env = {
            "HOME": td,
            "TMPDIR": td,
            "PATH": "",
            "XDG_CACHE_HOME": str(cache),
            "LC_ALL": "C",
        }

        def run(*args, fail=False):
            p = sp.run(
                [exe, *args, "--json"],
                capture_output=True,
                check=False,
                env=env,
                cwd=d,
                timeout=15,
            )
            assert p.returncode == int(fail), (args, p.returncode, p.stdout, p.stderr)
            return json.loads(p.stdout)

        install.chmod(0o555)
        try:
            start = time.perf_counter()
            assert (
                sp.check_output([exe, "--version"], cwd=d, env=env).strip().decode()
                == "itb v" + version
            )
            ms = round((time.perf_counter() - start) * 1000, 3)
            out = "相册-测试.png"
            run("barcode", "encode", "qr", "中文测试", "-o", out)
            for f, sym, text in [
                (out, "qr", "中文测试"),
                ("micro.png", "micro-qr", "12345"),
                ("rm.png", "rmqr", "12345"),
            ]:
                [code] = run("barcode", "decode", f)["codes"]
                assert (code["symbology"], code["text"], len(code["points"])) == (
                    sym,
                    text,
                    4,
                )
            assert run("barcode", "decode", "blank.png")["codes"] == []
            run("inspect", "bad.jpg", "--strict", "--full-decode", fail=True)
            assert (
                run("inspect", "frame.gif", "--frames", "--strict")["image"][
                    "frame_count"
                ]
                == 3
            )
            run("anim", "frame", "frame.gif", "--index", "1", "-o", "提取.png")
            run("convert", "提取.png", "-o", "image.webp", "--lossless")
            assert (
                run("inspect", "image.webp", "--full-decode", "--strict")["image"][
                    "width"
                ]
                == 160
            )
            run("resize", out, "--width", "100", "-o", "提取.png", fail=True)
            run(
                "resize",
                out,
                "--width",
                "100",
                "-o",
                "提取.png",
                "--if-exists",
                "replace",
            )
            assert run("inspect", "提取.png")["image"]["width"] == 100
            run("compress", "blank.png", "--in-place")
            before = (d / "提取.png").read_bytes()
            run(
                "resize",
                "bad.jpg",
                "--width",
                "30",
                "-o",
                "提取.png",
                "--if-exists",
                "replace",
                fail=True,
            )
            assert before == (d / "提取.png").read_bytes()
            assert run("s3", "list", fail=True)["error"]["code"] == "E_INVALID_CONFIG"
            api(exe, env, d)
            assert not list(cache.iterdir())
            print(
                json.dumps(
                    {
                        "target": base,
                        "system": platform.mac_ver()[0] or platform.release(),
                        "archive": digest,
                        "first_ms": ms,
                        "version": version,
                        "cache_bytes": 0,
                        "tests": "cli barcode animation webp conflict replace in-place failed-replace http s3-config",
                    },
                    sort_keys=True,
                )
            )
        finally:
            install.chmod(0o755)
            cache.chmod(0o700)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Remove -O")
    p = argparse.ArgumentParser()
    p.add_argument("data", type=Path)
    p.add_argument("archive", type=Path, nargs="?")
    p.add_argument("sha256", nargs="?")
    a = p.parse_args()
    if a.archive is None:
        fixtures(a.data)
    else:
        check(a.archive, a.sha256, a.data)
