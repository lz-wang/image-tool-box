"""Check the release binary with local synthetic inputs and independent decoders."""

import hashlib
import os
import subprocess as sp
import tempfile
import zlib
from pathlib import Path

from accept import BIN
from PIL import Image, ImageChops, ImageStat


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_edges(d, env):
    # Odd widths, final partial iMCUs, neutral chroma and EXIF fallback.
    for mode in ("444", "422", "420", "gray"):
        for size in [(1, 1), (9, 8), (17, 17), (33, 31), (397, 261)]:
            src = d / "source.jpg"
            dst = d / "result.jpg"
            photo = Image.new(
                "L" if mode == "gray" else "RGB",
                size,
                149 if mode == "gray" else (33, 70, 196),
            )
            sub = {"444": 0, "422": 1, "420": 2, "gray": 0}[mode]
            exif = Image.Exif()
            if size == (33, 31):
                exif[274] = 6
            photo.save(src, progressive=True, subsampling=sub, quality=96, exif=exif)
            args = [
                BIN,
                "compress",
                src,
                "-o",
                dst,
                "--quiet",
                "--if-exists",
                "replace",
            ]
            sp.run(args, env=env, check=True)
            with Image.open(dst) as im:
                assert im.size == (size[::-1] if exif else size)
                expected = Image.new(
                    "RGB", im.size, photo.convert("RGB").getpixel((0, 0))
                )
                assert (
                    max(
                        ImageStat.Stat(
                            ImageChops.difference(im.convert("RGB"), expected)
                        ).rms
                    )
                    < 6
                )
            old = digest(dst)
            src.write_bytes(src.read_bytes()[:-10])
            assert (
                sp.run(args, env=env, capture_output=True, check=False).returncode == 1
            )
            assert digest(dst) == old

    # More than 16 colors and at least 64 Ki pixels, with partial transparency.
    src = d / "alpha.png"
    im = Image.new("RGBA", (257, 257))
    im.putdata([(x % 64 * 4, 12, 4, x % 32 * 8 + 7) for x in range(257 * 257)])
    im.save(src)
    dst = d / "palette.png"
    sp.run([BIN, "compress", src, "-o", dst, "--quiet"], env=env, check=True)
    with Image.open(dst) as out:
        assert out.mode == "P" and len(out.palette.colors) > 16
        assert out.convert("RGBA").tobytes() == im.tobytes()


def verify(d, bits, width):
    env = {"HOME": str(d), "TMPDIR": str(d), "PATH": os.environ["PATH"]}
    colors = 1 << bits
    src, dst = d / "source.png", d / "result.png"
    pic = Image.new("P", (width, 1024))
    pic.putpalette(bytes(i % 256 for i in range(colors * 3)))
    pic.frombytes(bytes((x // 16) % colors for x in range(width)) * pic.height)
    pic.save(src)
    sp.run(
        [BIN, "compress", src, "-q", "80", "-o", dst, "--quiet"], check=True, env=env
    )
    with Image.open(dst) as decoded:
        assert (
            decoded.size == pic.size
            and decoded.convert("RGBA").tobytes() == pic.convert("RGBA").tobytes()
        )
    raw = dst.read_bytes()
    assert raw[24] == bits and raw[25] == 3
    pos = 8
    parts = []
    while pos < len(raw):
        size = int.from_bytes(raw[pos : pos + 4], "big")
        if raw[pos + 4 : pos + 8] == b"IDAT":
            parts.append(raw[pos + 8 : pos + 8 + size])
        pos += 12 + size
    assert pos == len(raw) and len(parts) > 1
    stream = zlib.decompressobj()
    payload = stream.decompress(b"".join(parts))
    assert stream.eof and not stream.unused_data and not stream.unconsumed_tail
    assert len(payload) == pic.height * (1 + (width * bits + 7) // 8)
    assert len(parts) == (5 if len(payload) >= 2 * 1024**2 else 4)


def nonflat_hidden(d):
    # Alternating indices must preserve the RGB values under zero alpha
    # even when the flat-run heuristic does not select segmented encoding.
    env = {"HOME": str(d), "TMPDIR": str(d), "PATH": os.environ["PATH"]}
    src, dst = d / "source.png", d / "result.png"
    pic = Image.new("P", (1024, 1024))
    pic.putpalette(bytes(range(256)) * 3)
    pic.frombytes(bytes(range(256)) * 4096)
    pic.save(src, transparency=bytes([0, 0, *range(2, 256)]))
    sp.run(
        [BIN, "compress", src, "-q", "100", "-o", dst, "--quiet"], check=True, env=env
    )
    with Image.open(src) as original, Image.open(dst) as result:
        assert original.size == result.size
        assert original.convert("RGBA").tobytes() == result.convert("RGBA").tobytes()


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Enable Python assertions")
    with tempfile.TemporaryDirectory() as tmp:
        check_edges(Path(tmp), {"HOME": tmp, "TMPDIR": tmp, "PATH": os.environ["PATH"]})
    for bits, width in [(1, 1025), (2, 1027), (4, 1029), (8, 1031), (8, 2061)]:
        with tempfile.TemporaryDirectory() as tmp:
            verify(Path(tmp), bits, width)
    with tempfile.TemporaryDirectory() as tmp:
        nonflat_hidden(Path(tmp))
    print(
        "JPEG orientation and error preservation, PNG palettes, DEFLATE boundaries and hidden colors passed"
    )
