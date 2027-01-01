"""POSIX presentation, metadata and file publication checks."""

import fcntl
import hashlib
import json
import os
import pty
import select
import signal
import struct
import subprocess as sp
import sys
import tempfile
import termios
import time
from contextlib import chdir
from pathlib import Path

from PIL import Image, ImageChops, ImageOps, ImageStat

HERE = Path(__file__).resolve().parent
BIN = Path(os.getenv("ITB_RUST", HERE.parent / "target/release/itb")).resolve()
NAME = "相册-山海🌅长文件名-测试.png"


def invoke(*args, code=0):
    p = sp.run(
        [BIN, *args], capture_output=True, stdin=sp.DEVNULL, timeout=10, check=False
    )
    assert p.returncode == code, (args, p.returncode, p.stdout, p.stderr)
    return p


def machine(*args, error=None):
    p = invoke(*args, "--json", code=int(error is not None))
    assert not p.stderr and b"\x1b" not in p.stdout and p.stdout.count(b"\n") == 1
    v = json.loads(p.stdout)
    if error:
        assert v["schema_version"] == "itb.error.v1" and v["error"]["code"] == error, v
    return v


def snapshot(name, text):
    if sys.argv[1:] == ["--record"]:
        (HERE / name).write_text(text)
    assert text == (HERE / name).read_text(), text


def terminal(cols, *args, **env):
    master, slave = pty.openpty()
    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, cols, 0, 0))
        p = sp.run(
            [BIN, *args],
            stdout=slave,
            stderr=sp.PIPE,
            stdin=sp.DEVNULL,
            env=dict(os.environ, **env),
            timeout=5,
            check=False,
        )
        assert p.returncode == 0 and not p.stderr, p
        data = (
            bytearray(os.read(master, 4096))
            if select.select([master], [], [], 1)[0]
            else bytearray()
        )
        while select.select([master], [], [], 0)[0]:
            data.extend(os.read(master, 4096))
        return data.decode().replace("\r\n", "\n")
    finally:
        os.close(slave)
        os.close(master)


def presentation():
    help_text = "".join(
        invoke(*cmd, "--help").stdout.decode()
        for cmd in [
            [],
            ["inspect"],
            ["compare"],
            ["compress"],
            ["resize"],
            ["crop"],
            ["rotate"],
            ["convert"],
            ["grayscale"],
            ["watermark"],
            ["anim"],
            *[
                ["anim", op]
                for op in (
                    "frame",
                    "split",
                    "create",
                    "speed",
                    "loop",
                    "trim",
                    "reverse",
                )
            ],
            ["barcode"],
            ["barcode", "encode"],
            ["barcode", "decode"],
            ["s3"],
            *[["s3", name] for name in ("put", "get", "stat", "list", "rm")],
            ["serve"],
        ]
    )
    snapshot("help.txt", help_text)
    Image.new("RGB", (1, 1)).save(NAME, compress_level=0)
    args = ["inspect", NAME, "--no-hash"]
    text = ""
    for w, env in [
        (20, {}),
        (40, {"NO_COLOR": "1"}),
        (60, {"TERM": "dumb"}),
        (80, {}),
        (100, {}),
        (120, {}),
    ]:
        value = terminal(w, *args, **env)
        assert ("\x1b" in value) == (not env), (w, env, value)
        assert NAME in value.replace("\n  ", "")
        text += f"[{w} {env}]\n" + value.replace("\x1b", "<ESC>")
    snapshot("tty.txt", text)
    assert "\x1b" not in terminal(80, *args, "--color", "never")
    assert b"\x1b" in invoke(*args, "--color", "always").stdout
    assert b"\x1b" not in invoke(*args).stdout
    assert b"itb v" in invoke(*args, "--verbose").stderr
    # Quiet suppresses write reports, not query results.
    assert invoke(*args, "--quiet").stdout == invoke(*args).stdout
    long_name = "组图" * 28 + "e\u0301🌁.png"
    Path(long_name).write_bytes(Path(NAME).read_bytes())
    assert long_name.encode() in invoke("inspect", long_name, "--no-hash").stdout
    assert long_name in terminal(20, "inspect", long_name, "--no-hash").replace(
        "\n  ", ""
    )
    path = "bad\n\x1b[31m.png"
    Path(path).write_bytes(Path(NAME).read_bytes())
    out = invoke("inspect", path).stdout
    assert b"\x1b" not in out and b"bad\\n" in out
    machine(*args, "--color", "always", "--verbose")
    snapshot(
        "pipe.txt",
        invoke(*args).stdout.decode()
        + invoke("inspect", "--plain", NAME).stdout.decode()
        + invoke(
            "inspect", "--plain", "--no-hash", NAME, "--json", code=1
        ).stdout.decode(),
    )


def baseline():
    size = (165, 173)
    raw = bytes((i * 7 + i // 37) % 256 for i in range(4 * size[0] * size[1]))
    a = Image.frombytes("RGBA", size, raw)
    a.save("a.png")
    b = a.copy()
    b.paste((23, 44, 66, 128), (5, 8, 34, 40))
    b.save("b.png")
    for src in ["a.png", "photo.one.jpg"]:
        v = machine("inspect", src, "--strict", "--full-decode")
        assert (
            v["hashes"]["sha256"] == hashlib.sha256(Path(src).read_bytes()).hexdigest()
        )
        assert (
            v["schema_version"] == "itb.inspect.v3"
            and v["file"]["size_bytes"] == Path(src).stat().st_size
        )
    v = machine("compare", "a.png", "b.png", "--metrics", "psnr,ssim,ms-ssim")
    assert v["schema_version"] == "itb.compare.v1"
    for metric, expected in [
        ("psnr", 24.214417),
        ("ssim", 0.965395),
        ("ms_ssim", 0.982026),
    ]:
        assert abs(v[metric] - expected) < 1e-5, (metric, v)


def jpeg():
    src = Path("photo.one.jpg")
    old = src.read_bytes()
    dst = Path("photo.one_compressed.jpg")
    out = machine("compress", src)
    assert out["schema_version"] == "itb.compress.v2" and out["encoder"] == "zenjpeg"
    assert not out["preserved_original"] and out["quality"] == 80
    for key, name in [("input", src), ("output", dst)]:
        assert out[key]["path"] == str(name)
        assert out[key]["sha256"] == hashlib.sha256(name.read_bytes()).hexdigest()
    with Image.open(dst) as im:
        im.load()
        assert im.size == (212, 180) and im.info["progressive"]
    conflict = "E_TARGET_CONFLICT"
    machine("compress", src, error=conflict)
    os.symlink(src, "link.jpg")
    os.link(src, "hard.jpg")
    for target in [src, "./photo.one.jpg", "hard.jpg", "link.jpg"]:
        machine("compress", src, "-o", target, "--if-exists", "replace", error=conflict)
    machine("compress", "link.jpg", "--in-place", error=conflict)
    bad = os.fsdecode(b"bad\xff.jpg")
    machine("compress", src, "-o", bad, error="E_INVALID_ARGUMENT")
    assert not Path(bad).exists()
    assert src.read_bytes() == old
    dst.write_bytes(b"old")
    dst.chmod(0o440)
    machine(
        "compress", src, "-o", dst, "--if-exists", "replace", error="E_ACCESS_DENIED"
    )
    assert dst.read_bytes() == b"old"
    dst.chmod(0o640)
    machine("compress", src, "-o", dst, "--if-exists", "replace")
    assert dst.stat().st_mode & 0o777 == 0o640
    Path("bad.jpg").write_bytes(old[: len(old) // 3])
    machine(
        "compress", "bad.jpg", "-o", dst, "--if-exists", "replace", error="E_FILE_READ"
    )
    assert hashlib.sha256(dst.read_bytes()).hexdigest() == out["output"]["sha256"]
    machine("compress", NAME, "-o", "x.jpg", error="E_UNSUPPORTED_CAPABILITY")
    assert not Path("x.jpg").exists()
    for q in [1, 100]:
        p = invoke("compress", "-q", str(q), src, "--quiet", "-o", f"q{q}.jpg")
        assert p.stdout == p.stderr == b""
    src.chmod(0o640)
    machine("compress", src, "--in-place")
    assert (
        src.stat().st_mode & 0o777 == 0o640
        and src.read_bytes() == dst.read_bytes() != old
    )
    assert Path("hard.jpg").read_bytes() == old
    for i in range(1, 9):
        path = f"orient{i}.jpg"
        with Image.open(src) as im:
            exif = Image.Exif()
            exif[274] = i
            im.save(path, exif=exif, quality=96)
        with Image.open(path) as im:
            ref = ImageOps.exif_transpose(im)
        machine("compress", path, "--in-place")
        with Image.open(path) as im:
            assert im.size == ref.size and 274 not in im.getexif()
            assert max(ImageStat.Stat(ImageChops.difference(ref, im)).mean) < 8


def edges():
    Image.new("L", (37, 81)).save("gray.jpg")
    Image.new("CMYK", (40, 60)).save("cmyk.jpg")
    assert machine("compress", "gray.jpg")["width"] == 37
    machine("compress", "cmyk.jpg", error="E_UNSUPPORTED_CAPABILITY")
    im = Image.open("a.png")
    im.save("anim.png", save_all=True, append_images=[Image.open("b.png")])
    Image.new("I;16", (20, 20)).save("16.png")
    assert machine("inspect", "16.png", "--strict", "--full-decode")["image"][
        "full_decode_ok"
    ]
    assert (
        machine("inspect", "--strict", "--frames", "anim.png")["image"]["frame_count"]
        == 2
    )
    truncated = Path("trunc.png")
    truncated.write_bytes(Path("a.png").read_bytes()[:-10])
    assert not machine("inspect", truncated, "--full-decode")["image"]["full_decode_ok"]
    machine("inspect", truncated, "--strict", "--full-decode", error="E_FILE_READ")
    args = [BIN, "compress", "photo.one.jpg", "--json", "-o"]
    for n in range(4):
        target = f"race{n}.jpg"
        ps = [
            sp.Popen([*args, target], stdout=sp.PIPE, stderr=sp.PIPE) for _ in range(2)
        ]
        reports = [json.loads(p.communicate(timeout=5)[0]) for p in ps]
        assert sorted(p.returncode for p in ps) == [0, 1]
        assert (
            next(v for v in reports if "error" in v)["error"]["code"]
            == "E_TARGET_CONFLICT"
        )
        assert (
            next(v for v in reports if "output" in v)["output"]["sha256"]
            == hashlib.sha256(Path(target).read_bytes()).hexdigest()
        )
    r, w = os.pipe()
    os.close(r)
    try:
        p = sp.run([*args, "pipe.jpg"], stdout=w, stderr=sp.PIPE, check=False)
        assert p.returncode == 3 and "已提交" in p.stderr.decode()
        Image.open("pipe.jpg").load()
    finally:
        os.close(w)
    # Send a real interrupt during compression. The Rust unit test also cancels at commit.
    Image.new("RGB", (3840, 2160)).save("cancel.jpg")
    Path("snapshots").mkdir()
    p = sp.Popen(
        [BIN, "compress", "cancel.jpg", "-o", "stopped.jpg", "--json"],
        stdout=sp.PIPE,
        stderr=sp.PIPE,
        env=dict(os.environ, TMPDIR=str(Path("snapshots").resolve())),
    )
    # The staging file is created after signal handler installation. A fixed
    # startup delay can miss compression entirely on a fast machine.
    try:
        end = time.monotonic() + 5
        while not any(Path(".").glob(".itb-stage-*")):
            assert p.poll() is None and time.monotonic() < end, "missed staging"
            time.sleep(0.001)
        p.send_signal(signal.SIGINT)
        stdout, stderr = p.communicate(timeout=5)
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()
    assert (
        p.returncode == 130
        and not stderr
        and json.loads(stdout)["error"]["code"] == "E_CANCELLED"
    ), (p.returncode, stdout, stderr)
    assert not Path("stopped.jpg").exists() and not list(Path("snapshots").iterdir())
    assert not list(Path(".").glob(".itb-stage-*"))


def main():
    with tempfile.TemporaryDirectory() as directory, chdir(directory):
        os.environ.update(HOME=directory, TMPDIR=directory, TERM="xterm")
        os.environ.pop("NO_COLOR", None)
        im = Image.new("RGB", (212, 180), "#887766")
        im.paste((255, 0, 0), (20, 10, 100, 75))
        im.save("photo.one.jpg", quality=96)
        for case in [presentation, baseline, jpeg, edges]:
            case()
            print(case.__name__, "ok")


if __name__ == "__main__":
    main()
