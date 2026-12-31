"""Static end-to-end tests. Use synthetic files and isolated local output directories."""

import hashlib
import json
import os
import random
import struct
import tempfile
import zlib
from contextlib import chdir
from io import BytesIO
from pathlib import Path

from accept import invoke, machine
from PIL import Image, ImageChops, ImageCms, PngImagePlugin

ROOT = Path(__file__).resolve().parents[1]


def decoded(path):
    with Image.open(path) as im:
        im.load()
        return im.convert("RGBA")


def render(op, src, dst, *args):
    v = machine(op, src, *args, "-o", dst, "--if-exists", "replace")
    assert v["schema_version"] == f"itb.{op}.v{2 if op == 'compress' else 1}"
    assert v["operation"] == op
    for k, p in [("input", Path(src)), ("output", Path(dst))]:
        assert (
            v[k]["sha256"] == hashlib.sha256(p.read_bytes()).hexdigest()
            and v[k]["size"] == p.stat().st_size
        )
    im = decoded(dst)
    assert (v["width"], v["height"]) == im.size
    return im


def geometry():
    for w, h in [(13, 7), (100, 157), (103, 100)]:
        data = random.Random(2).randbytes(w * h * 4)
        source = Image.frombytes("RGBA", (w, h), data)
        source.save("rgb.png")

        def result(op, *args):
            return render(op, "rgb.png", "out.png", *args)

        for angle in [-90, 90, 180, 270]:
            rotated = result("rotate", "--angle", str(angle))
            expected = source.rotate(angle, expand=True)
            assert (
                rotated.size == expected.size
                and rotated.tobytes() == expected.tobytes()
            )
        for kernel in ["nearest", "linear", "catmullrom", "mitchell", "lanczos"]:
            for mode in ["stretch", "fit", "fill"]:
                out = result(
                    "resize",
                    "--filter",
                    kernel,
                    "--fit",
                    mode,
                    "--size",
                    "17x27",
                    "--anchor",
                    "bottom-right",
                )
                if mode == "fit":
                    assert (
                        out.size
                        == {
                            (13, 7): (13, 7),
                            (100, 157): (17, 26),
                            (103, 100): (17, 16),
                        }[source.size]
                    )
                else:
                    assert out.size == (17, 27)
        for anchor in ("top-left", "top-right", "bottom-left", "bottom-right"):
            out = result(
                "crop", "--width", "45%", "--height", "82%", "--anchor", anchor
            )
            x = w - out.width if anchor.endswith("right") else 0
            y = h - out.height if anchor.startswith("bottom") else 0
            assert (
                out.tobytes()
                == source.crop((x, y, x + out.width, y + out.height)).tobytes()
            )
    assert result("resize", "--scale", "50%").size == (52, 50)


def png_chunk(name, payload):
    return (
        struct.pack(">I", len(payload))
        + name
        + payload
        + struct.pack(">I", zlib.crc32(name + payload))
    )


def png_profile():
    # Replace all three tone curves with gamma 1.8, keeping the primaries.
    profile = bytearray(
        ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    )
    for i in range(struct.unpack_from(">I", profile, 128)[0]):
        tag, offset, length = struct.unpack_from(">4sII", profile, 132 + 12 * i)
        if tag in (b"rTRC", b"gTRC", b"bTRC"):
            assert length >= 16
            profile[offset : offset + 16] = struct.pack(
                ">4s8xI", b"para", round(1.8 * 65536)
            )
    fixture = Image.new("RGBA", (96, 48), (60, 108, 160, 255))
    fixture.paste((128, 55, 83, 107), (48, 0, 96, 48))
    fixture.save("tagged.png", icc_profile=bytes(profile))
    expected = ImageCms.profileToProfile(
        fixture,
        ImageCms.ImageCmsProfile(BytesIO(profile)),
        ImageCms.createProfile("sRGB"),
        outputMode="RGBA",
    )
    assert expected.getpixel((0, 0))[0] - fixture.getpixel((0, 0))[0] > 5
    actual = render("compress", "tagged.png", "mapped.png")
    delta = ImageChops.difference(actual, expected).getextrema()
    assert max(high for _, high in delta[:3]) <= 1 and delta[3] == (0, 0), delta
    with Image.open("mapped.png") as saved:
        assert "icc_profile" not in saved.info
    assert (
        render("convert", "tagged.png", "unchanged.png").tobytes() == fixture.tobytes()
    )
    fixture.save("broken-icc.png", icc_profile=b"invalid ICC")
    machine(
        "compress",
        "broken-icc.png",
        "-o",
        "failed-icc.png",
        error="E_UNSUPPORTED_CAPABILITY",
    )
    assert not Path("failed-icc.png").exists()


def formats():
    png_profile()
    width, height = 113, 101
    data = bytearray(random.Random(124).randbytes(width * height * 4))
    data[3] = 0
    img = Image.frombytes("RGBA", (width, height), bytes(data))
    meta = PngImagePlugin.PngInfo()
    meta.add(b"gAMA", struct.pack(">I", 45455))
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    img.save("source.png", pnginfo=meta, icc_profile=profile)
    assert (
        Image.open("source.png").info.get("icc_profile") == profile
        and Image.open("source.png").info.get("gamma") == 0.45455
    )
    out = render("convert", "source.png", "exact.png")
    assert out.tobytes() == data
    assert "icc_profile" not in Image.open("exact.png").info
    # Adam7 passes with no filter. Include an exact 16-bit down-conversion case separately.
    adam = bytearray()
    for x, y, dx, dy in [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ]:
        for j in range(y, height, dy):
            adam.append(0)
            for i in range(x, width, dx):
                pos = 4 * (j * width + i)
                adam += data[pos : pos + 4]
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 1)
    Path("adam.png").write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", header)
        + png_chunk(b"IDAT", zlib.compress(adam))
        + png_chunk(b"IEND", b"")
    )
    assert decoded("adam.png").tobytes() == data
    assert render("convert", "adam.png", "plain.png").tobytes() == data
    Image.frombytes("I;16", (3, 1), struct.pack("<3H", 0, 0x8899, 65535)).save(
        "deep.png"
    )
    render("convert", "deep.png", "retained.png", "--lossless")
    with Image.open("retained.png") as saved:
        assert (
            saved.mode == "I;16" and saved.tobytes() == Image.open("deep.png").tobytes()
        )
    for mode in [[], ["--legacy-compatible"]]:
        assert (
            render(
                "convert",
                "source.png",
                "exact.webp",
                "--lossless",
                "--effort",
                "80",
                *mode,
            ).tobytes()
            == data
        )
        assert render("convert", "exact.webp", "copy.png").tobytes() == data
        assert (
            render("convert", "source.png", "lossy.webp", *mode)
            .getchannel("A")
            .tobytes()
            == data[3::4]
        )
        assert machine("inspect", "exact.webp", "--full-decode", "--strict")["image"][
            "full_decode_ok"
        ]
        assert machine("compare", "source.png", "exact.webp", "--metrics", "psnr")[
            "psnr_infinite"
        ]
    for n in [1, 2, 3, 4, 5, 16, 17, 128]:
        im = Image.new("RGBA", (137, 15))
        im.putdata([(i % n, 63, 31, (i % n) * 2 + 1) for i in range(137 * 15)])
        im.save("palette.png")
        packed = render("compress", "palette.png", "opt.png", "-q", "1")
        assert Image.open("opt.png").mode == "P" and packed.size == im.size
    Image.new("RGBA", (31, 43), (12, 34, 56, 0)).save("invisible.png")
    jpg = render("convert", "invisible.png", "flat.jpg", "--background", "#0f0")
    assert max(abs(a - b) for a, b in zip(jpg.getpixel((0, 0)), (0, 255, 0, 255))) <= 3
    for levels in [2, 4, 16, 256]:
        for method in ["none"] if levels == 256 else ["none", "fs", "ordered"]:
            flags = [
                "--levels",
                str(levels),
                "--dither",
                method,
                "--background",
                "#cba",
            ]
            render("grayscale", "source.png", "gray.png", *flags)
            with Image.open("gray.png") as gray:
                assert (
                    gray.mode == "L"
                    and gray.size == img.size
                    and 1 < len(set(gray.tobytes())) <= levels
                ), (levels, method)
    print(
        "ICC/gAMA, Adam7, 16-bit, WebP, palette, background and 10 grayscale pairs ok"
    )


def marks():
    im = Image.new("RGBA", (320, 240), (0, 10, 20, 255))
    im.save("base.png")
    Image.new("RGBA", (30, 20), (255, 0, 0, 255)).save("logo.png")
    for pos, (x, y) in [
        ("top-left", (10, 10)),
        ("top-right", (300, 10)),
        ("center", (160, 120)),
        ("bottom-left", (10, 220)),
        ("bottom-right", (300, 220)),
    ]:
        out = render(
            "watermark",
            "base.png",
            "logoed.png",
            "--image",
            "logo.png",
            "--position",
            pos,
            "--scale",
            "0.1",
            "--margin",
            "0",
            "--opacity",
            "1",
        )
        assert out.getpixel((x, y)) == (255, 0, 0, 255)
    font = ROOT / "fonts/Go-Regular.ttf"
    for angle in [0, -45, 90, 360]:
        out = render(
            "watermark",
            "base.png",
            "tile.png",
            "--text",
            "ABC",
            "--text-color",
            "#ab4499cc",
            "--mode",
            "repeat",
            "--angle",
            str(angle),
            "--font-size",
            "18",
            "--space",
            "20",
            "--font",
            font,
        )
        assert out.tobytes() != im.tobytes()
    out = render(
        "watermark", "base.png", "blank.png", "--text", "ABC", "--opacity", "0"
    )
    assert out.tobytes() == im.tobytes()
    out = render("watermark", "base.png", "auto.png", "--text", "Demo")
    assert out.tobytes() != im.tobytes()
    cjk = Path("/System/Library/Fonts/Hiragino Sans GB.ttc")
    if cjk.is_file():
        for suffix in [["--font", cjk], []]:
            out = render(
                "watermark",
                "base.png",
                "中文.png",
                "--text",
                "图片水印",
                "--font-size",
                "24",
                *suffix,
            )
            assert out.tobytes() != im.tobytes()
        print("CJK discovery and explicit font ok")
    machine(
        "watermark",
        "base.png",
        "--text",
        "中文",
        "--font",
        font,
        error="E_INVALID_ARGUMENT",
    )
    for path in ("logo.png", "local.ttf"):
        if path.endswith("ttf"):
            Path(path).write_bytes(font.read_bytes())
        alias = Path("alias-" + path + ".png")
        os.link(path, alias)
        old = alias.read_bytes()
        flags = (
            ["--image", path]
            if path.endswith("png")
            else ["--text", "X", "--font", path]
        )
        machine(
            "watermark",
            "base.png",
            *flags,
            "-o",
            alias,
            "--if-exists",
            "replace",
            error="E_TARGET_CONFLICT",
        )
        assert alias.read_bytes() == old
    print(
        "watermark placement, rotation, fonts, opacity and secondary input aliases ok"
    )


def errors():
    target = Path("old.png")
    target.write_bytes(b"do not replace")
    for op, flags in [
        ("resize", ["--size", "17000x10000", "--fit", "stretch"]),
        ("resize", ["--size", "16000x16000", "--fit", "stretch"]),
        ("resize", ["--width", "1", "--scale", "40%"]),
        ("resize", ["--scale", "NaN%"]),
        ("resize", ["--width", "18446744073709551615"]),
        ("resize", ["--size", "0x2"]),
        ("rotate", ["--angle", "0"]),
        ("rotate", ["--angle", "NaN"]),
        ("rotate", ["--angle", "-360"]),
        ("grayscale", ["--levels", "256", "--dither", "fs"]),
        ("grayscale", ["--background", "#ffffff00"]),
        ("crop", ["--anchor", "top", "--width", "50%"]),
        ("convert", ["--lossless", "--effort", "10"]),
        ("convert", ["--legacy-compatible"]),
        ("convert", ["--in-place"]),
        ("watermark", ["--font-size", "4097", "--text", "x"]),
        ("watermark", ["--opacity", "NaN", "--text", "x"]),
        ("watermark", ["--image", "logo.png", "--mode", "repeat"]),
        ("watermark", ["--image", "logo.png", "--scale", "1e99"]),
        ("watermark", ["--text", "A", "--image", "logo.png"]),
        ("watermark", ["--text", "ABC", "--font", "bad.ttf"]),
    ]:
        p = invoke(
            op,
            "source.png",
            *flags,
            "-o",
            target,
            "--if-exists",
            "replace",
            "--json",
            code=1,
        )
        assert not p.stderr and json.loads(p.stdout)["schema_version"] == "itb.error.v1"
        assert target.read_bytes() == b"do not replace"
    machine(
        "compress",
        "source.png",
        "-o",
        target,
        "-q",
        "100",
        "--if-exists",
        "replace",
        error="E_QUALITY_TOO_LOW",
    )
    assert target.read_bytes() == b"do not replace"
    for name in ("exact.webp", "flat.jpg", "source.png"):
        src = Path(name)
        small = src.read_bytes()
        Path("broken").write_bytes(small[: len(small) // 2])
        p = invoke(
            "convert",
            "broken",
            "--json",
            "-o",
            target,
            "--if-exists",
            "replace",
            code=1,
        )
        assert json.loads(p.stdout)["error"]["code"] == "E_FILE_READ"
        assert target.read_bytes() == b"do not replace"
        machine(
            "convert",
            src,
            "-o",
            src,
            "--if-exists",
            "replace",
            error="E_TARGET_CONFLICT",
        )
        assert src.read_bytes() == small
    for ext in ("png", "webp"):
        im = Image.new("RGB", (12, 15), "red")
        im.save(
            "anim." + ext,
            save_all=True,
            append_images=[Image.new("RGB", im.size, "green")],
        )
        # Animated inputs never turn into a static JPEG implicitly.
        still = Path("guard.jpg")
        still.write_bytes(b"do not replace")
        machine(
            "convert",
            "anim." + ext,
            "-o",
            still,
            "--if-exists",
            "replace",
            error="E_UNSUPPORTED_CAPABILITY",
        )
        assert still.read_bytes() == b"do not replace"
    Image.new("L", (16385, 1)).save("wide.png")
    machine("convert", "wide.png", "-o", "denied.png", error="E_UNSUPPORTED_CAPABILITY")
    assert not Path("denied.png").exists()
    assert not list(Path(".").glob(".itb-stage-*"))
    print("dimensions, aliases, quality refusal, corrupt inputs and animation guard ok")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp, chdir(temp):
        os.environ.update(HOME=temp, TMPDIR=temp)
        geometry()
        formats()
        marks()
        errors()
