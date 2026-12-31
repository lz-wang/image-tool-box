"""Compare displayed frames, timelines and inspection metadata across decoders."""

import json
import os
import signal
import struct
import subprocess
import tempfile
import time
import zlib
from contextlib import chdir
from pathlib import Path

from accept import BIN, invoke, machine
from PIL import Image, ImageDraw

SIZE = (173, 169)
DELAYS = [50, 100, 150]


def frames(path):
    with Image.open(path) as im:
        start = int(im.info.get("default_image", False))
        result = []
        for i in range(start, im.n_frames):
            im.seek(i)
            result.append(im.convert("RGBA").tobytes())
        return result


def inspection(path):
    return machine("inspect", path, "--frames", "--strict", "--no-hash")["image"]


def fixtures():
    ims = []
    for i in range(3):
        im = Image.new("RGBA", SIZE, (0, 0, 0, 0))
        ImageDraw.Draw(im).rectangle(
            (32 + 10 * i, 12, 53 + 10 * i, 126), fill=(210, 60 * i, 120, 255)
        )
        ims.append(im)
    for ext in ["png", "webp", "gif"]:
        ims[0].save(
            "clip." + ext,
            save_all=True,
            append_images=ims[1:],
            loop=2,
            duration=DELAYS,
            lossless=True,
        )
    Image.new("RGB", SIZE, "yellow").save(
        "poster.png",
        save_all=True,
        append_images=ims,
        default_image=True,
        loop=4,
        duration=DELAYS,
    )
    ims[0].save("still.png")
    ims[0].save("one.gif")


def compression16():
    def chunk(tag, payload):
        return (
            struct.pack(">I", len(payload))
            + tag
            + payload
            + struct.pack(">I", zlib.crc32(tag + payload))
        )

    def fc(i):
        return chunk(b"fcTL", struct.pack(">IIIIIHHBB", i, 2, 2, 0, 0, 1, 10, 0, 0))

    def scan(v):
        return zlib.compress((b"\0" + struct.pack(">HHHH", v, 300, 97, 65535) * 2) * 2)

    src = Path("deep.png")
    src.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 16, 6, 0, 0, 0))
        + chunk(b"acTL", struct.pack(">II", 2, 1))
        + fc(0)
        + chunk(b"IDAT", scan(99))
        + fc(1)
        + chunk(b"fdAT", struct.pack(">I", 2) + scan(50000))
        + chunk(b"IEND", b"")
    )
    before = src.read_bytes()
    v = machine("compress", src, "--in-place")
    assert v["preserved_original"] and src.read_bytes() == before


def timeline():
    for ext in ["gif", "png", "webp"]:
        src = "clip." + ext
        meta = inspection(src)
        assert meta["frame_count"] == 3 and meta["frame_delays_ms"] == DELAYS
        expected = frames(src)
        if ext == "webp":
            # Pillow can omit the VP8X alpha bit for opaque subrectangles.
            # The ANIM background still specifies a transparent canvas.
            expected = frames("clip.png")
        assert len(expected) == 3
        for i, t in enumerate(["0s", "50ms", ".15s"]):
            out = f"{ext}-{i}.png"
            v = machine("anim", "frame", src, "--at", t, "-o", out)
            assert v["index"] == i and frames(out) == [expected[i]], (src, i)
        for op, flags, ds in [
            ("speed", ["--factor", "0.5"], [100, 200, 300]),
            ("reverse", [], DELAYS[::-1]),
            ("loop", ["--plays", "4"], DELAYS),
            ("trim", ["--start", "25ms", "--duration", "150ms"], [25, 100, 25]),
        ]:
            dst = f"{ext}-{op}.png"
            v = machine("anim", op, src, *flags, "-o", dst)
            assert v["schema_version"] == f"itb.anim.{op}.v1"
            m = inspection(dst)
            assert m["frame_delays_ms"] == ds
            assert m["loop_count"] == (4 if op == "loop" else meta["loop_count"])
            assert frames(dst) == (expected[::-1] if op == "reverse" else expected), (
                src,
                op,
            )
        dst = "single." + ext
        machine("anim", "trim", src, "--duration", "30ms", "-o", dst)
        m = inspection(dst)
        assert (
            m["frame_count"] == 1
            and m["duration_ms"] == 30
            and m["animated"] == (ext != "gif")
        )
        copy = Path("small." + ext)
        v = machine("compress", src, "-o", copy)
        assert v["schema_version"] == "itb.compress.v2"
        assert copy.stat().st_size <= Path(src).stat().st_size
        assert (copy.read_bytes() == Path(src).read_bytes()) == v["preserved_original"]
        assert inspection(copy)["frame_delays_ms"] == DELAYS
        broken = Path("broken." + ext)
        broken.write_bytes(Path(src).read_bytes()[:-2])
        invoke("inspect", broken, "--frames", "--strict", code=1)
        bad = machine("inspect", broken, "--frames")
        assert "frames" not in bad.get("image", {}) and "frame_count" not in bad.get(
            "image", {}
        )
        invoke("anim", "split", broken, "-o", "should-not-exist", code=1)
        assert not Path("should-not-exist").exists()
    machine(
        "anim", "frame", "clip.png", "--index", "1", "--lossless", "-o", "pick.webp"
    )
    assert frames("pick.webp") == [frames("clip.png")[1]]
    machine(
        "anim",
        "frame",
        "clip.png",
        "--index",
        "1",
        "-q",
        "100",
        "--background",
        "#000",
        "-o",
        "pick.jpg",
    )
    assert Image.open("pick.jpg").getpixel((0, 0)) == (0, 0, 0)
    for flags in [
        [],
        ["--index", "1", "--at", "0s"],
        ["--at", "300ms"],
        ["--index", "3"],
        ["--at", "-1ms"],
    ]:
        invoke("anim", "frame", "clip.png", *flags, "-o", "missing.png", code=1)
        assert not Path("missing.png").exists()
    for op, flags in [
        ("loop", ["--plays", "65536"]),
        ("trim", ["--duration", "0s"]),
        ("speed", ["--factor", "nan"]),
        ("speed", ["--factor", "1000"]),
    ]:
        invoke("anim", op, "clip.gif", *flags, "-o", "bad.gif", code=1)
        assert not Path("bad.gif").exists()
    assert not inspection("one.gif")["animated"]
    invoke("convert", "one.gif", "-o", "bad.png", code=1)
    machine("anim", "frame", "one.gif", "--index", "0", "-o", "ok.png")
    assert inspection("poster.png")["frame_count"] == 3
    machine("anim", "reverse", "poster.png", "-o", "flipped.png")
    assert frames("flipped.png") == frames("poster.png")[::-1]
    with Image.open("flipped.png") as im:
        assert im.info["default_image"] and im.convert("RGB").getpixel((0, 0)) == (
            255,
            255,
            0,
        )
    compression16()
    print(
        "Timeline, extraction, APNG poster, 16-bit passthrough, corrupt tails and one-frame containers passed"
    )


def directories():
    def split():
        return subprocess.Popen(
            [BIN, "anim", "split", "clip.png", "-o", "frames/", "--json"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )

    a, b = split(), split()
    for p in [a, b]:
        stdout, stderr = p.communicate(timeout=10)
        assert not stderr
        assert json.loads(stdout)["schema_version"] == (
            "itb.anim.split.v1" if p.returncode == 0 else "itb.error.v1"
        )
    assert sorted([a.returncode, b.returncode]) == [0, 1]
    files = sorted(Path("frames").iterdir())
    assert [p.name for p in files] == [f"frame-{i:06}.png" for i in range(3)]
    assert [frames(p)[0] for p in files] == frames("clip.png")
    Path("existing").mkdir()
    invoke("anim", "split", "clip.png", "-o", "existing", code=1)
    assert not list(Path("existing").iterdir())
    for ext in ["gif", "webp", "apng"]:
        dst = "made." + ext
        machine("anim", "create", "frames", "--fps", "12", "--plays", "0", "-o", dst)
        m = inspection(dst)
        assert abs(m["duration_ms"] - 250) < 1e-4 and m["loop_count"] == 0
        assert m["frame_count"] == 3
        assert frames(dst) == frames("clip.png")
    assert inspection("made.gif")["frame_delays_ms"] == [80, 90, 80]
    assert inspection("made.webp")["frame_delays_ms"] == [83, 84, 83]
    for func in [os.link, os.symlink]:
        func(files[0], "alias.png")
        machine(
            "anim",
            "create",
            "frames",
            "-o",
            "alias.png",
            "--if-exists",
            "replace",
            error="E_TARGET_CONFLICT",
        )
        Path("alias.png").unlink()
    Image.new("RGB", (1, 1)).save("frames/mismatch.png")
    invoke("anim", "create", "frames", "-o", "bad.png", code=1)
    assert not Path("bad.png").exists()
    assert not list(Path(".").glob(".itb-*"))
    print(
        "Sorted create, cumulative rounding, concurrent split, alias and failure cleanup passed"
    )


def chunk(tag, data):
    return (
        struct.pack(">I", len(data))
        + tag
        + data
        + struct.pack(">I", zlib.crc32(tag + data))
    )


def packet(w, h, n):
    with open("animation.png", "wb") as f:
        f.write(
            b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">II5B", w, h, 8, 6, 0, 0, 0))
        )
        f.write(chunk(b"acTL", struct.pack(">II", n, 3)))
        q = 0
        for i in range(n):
            a, b = (w, h) if i == 0 else (1, 1)
            f.write(
                chunk(
                    b"fcTL",
                    struct.pack(">IIIIIHHBB", q, a, b, i % w, i % h, 1, 24, 0, 0),
                )
            )
            q += 1
            data = zlib.compress((b"\0" + bytes([i & 255, 43, 88, 255]) * a) * b)
            if i == 0:
                f.write(chunk(b"IDAT", data))
            else:
                f.write(chunk(b"fdAT", struct.pack(">I", q) + data))
                q += 1
        f.write(chunk(b"IEND", b""))


def publication():
    # Exercise commit-time conflict and SIGINT after several staged frames.

    packet(320, 240, 80)
    for action in ("cancel", "conflict"):
        p = subprocess.Popen(
            [BIN, "anim", "split", "animation.png", "-o", action, "--json"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        try:
            end = time.monotonic() + 10
            while not list(Path(".").glob(".itb-frames-*/frame-000002.png")):
                assert p.poll() is None and time.monotonic() < end
                time.sleep(0.001)
            if action == "cancel":
                p.send_signal(signal.SIGINT)
            else:
                Path(action).mkdir()
            out, err = p.communicate(timeout=10)
            assert not err and p.returncode == (130 if action == "cancel" else 1), (
                out,
                err,
            )
            v = json.loads(out)
            assert v["operation"] == "anim.split"
            if action == "cancel":
                assert v["error"]["code"] == "E_CANCELLED" and not Path(action).exists()
            else:
                assert v["error"]["code"] == "E_TARGET_CONFLICT" and not list(
                    Path(action).iterdir()
                )
            assert not list(Path(".").glob(".itb-frames-*"))
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    print("Staged directory cancellation and late conflict passed")


def transforms():
    for op, flags, expected in [
        ("resize", ["--width", "86"], (86, 84)),
        ("rotate", ["--angle", "90"], SIZE[::-1]),
        ("crop", ["--anchor", "right", "--width", "50%"], (87, 169)),
        ("convert", ["--lossless"], SIZE),
        ("grayscale", ["--levels", "4", "--dither", "fs"], SIZE),
        ("watermark", ["--text", "itb", "--font-size", "21"], SIZE),
        ("watermark", ["--image", "still.png"], SIZE),
    ]:
        dst = f"out-{op}.png" if op != "convert" else "out.webp"
        v = machine(op, "clip.png", *flags, "-o", dst, "--if-exists", "replace")
        assert (v["width"], v["height"]) == expected, (op, v, expected)
        assert inspection(dst)["frame_delays_ms"] == DELAYS
        assert len(frames(dst)) == 3
    assert frames("out.webp") == frames("clip.png")
    assert machine("compare", "clip.png", "out.webp")["psnr_infinite"]
    machine("convert", "clip.png", "-o", "lossy.webp", "-q", "85")
    for x, y in zip(frames("clip.png"), frames("lossy.webp"), strict=True):
        assert x[3::4] == y[3::4]
    for other in ["png-loop.png", "png-reverse.png", "out-resize.png", "still.png"]:
        invoke("compare", "clip.png", other, code=1)
    a, b = "clip.png", "out-grayscale.png"
    v = machine("compare", a, b, "--metrics", "psnr,ssim,ms-ssim")
    for metric, expected in [
        ("psnr", 0.36447534),
        ("ssim", -0.00256442),
        ("ms_ssim", 0.08594301),
    ]:
        assert abs(v[metric] - expected) < 1e-5, (metric, v)
    assert "ssim" not in machine("compare", a, b, "--metrics", "psnr")
    print(
        "Seven transforms, lossless RGBA, lossy alpha, aggregate metrics and timeline rejection passed",
        v,
    )


def extra_formats():
    for fmt, ext in [("TIFF", "tif"), ("BMP", "bmp")]:
        dst = Path("photo." + ext)
        Image.new("RGB", SIZE).save(dst, format=fmt)
        v = machine("inspect", dst, "--strict", "--frames")
        assert (
            v["content"]["format"] == fmt.lower() and v["content"]["extension_matches"]
        )
        assert v["image"]["full_decode_ok"] and not v["image"]["animated"]
        dst.write_bytes(dst.read_bytes()[:30])
        assert machine("inspect", dst)["content"]["recognized"]
        invoke("inspect", dst, "--strict", "--full-decode", code=1)
    dst = Path("vector.jpg")
    dst.write_text(
        '\ufeff<?xml version="1.0"?><!--abc--><!DOCTYPE svg><svg><text>A &amp; B</text></svg>'
    )
    v = machine("inspect", dst, "--strict", "--full-decode")
    assert v["content"]["format"] == "svg" and not v["content"]["extension_matches"]
    assert not v["content"]["decode_supported"] and "image" not in v and "warnings" in v
    for text in [
        "<svg><g>",
        "<svg></g>",
        "<svg/><svg/>",
        "<svg/>junk",
        "<svg>&foo;</svg>",
    ]:
        dst.write_text(text)
        assert machine("inspect", dst)["error"]["code"] == "structure_invalid"
        invoke("inspect", dst, "--strict", code=1)
    for text in [
        "<html><svg/></html>",
        "oops<svg/>",
        "<!-- <svg/> -->",
        " " * 65536 + "<svg/>",
    ]:
        dst.write_text(text)
        assert not machine("inspect", dst)["content"]["recognized"]
    print("BMP, TIFF, SVG recognition, malformed XML and extension mismatch passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp, chdir(tmp):
        fixtures()
        extra_formats()
        timeline()
        directories()
        publication()
        transforms()
