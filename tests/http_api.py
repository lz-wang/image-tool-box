"""Exercise the release binary on an ephemeral loopback port. No external credentials."""

import http.client
import io
import json
import os
import random
import re
import signal
import socket
import subprocess as sp
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from pathlib import Path

from PIL import Image

BIN = Path(
    os.environ.get(
        "ITB_RUST", Path(__file__).resolve().parents[1] / "target/release/itb"
    )
).resolve()
TOKEN = "test-only-http-v1"
AUTH = "Bearer " + TOKEN
MIME = "multipart/form-data; boundary=itb-test"
ROOT = "/api/v1/"


def png(size=(32, 16), color="blue"):
    buf = io.BytesIO()
    Image.new("RGB", size, color).save(buf, "PNG")
    return buf.getvalue()


def animation():
    buf = io.BytesIO()
    images = [Image.new("RGB", (32, 16), c) for c in ("blue", "green", "red")]
    images[0].save(
        buf,
        "GIF",
        save_all=True,
        append_images=images[1:],
        duration=[70, 80, 150],
        loop=2,
    )
    return buf.getvalue()


def multipart(fields):
    data = bytearray()
    for name, value in fields:
        data.extend(
            f'--itb-test\r\nContent-Disposition: form-data; name="{name}"'.encode()
        )
        if isinstance(value, tuple):
            filename, body = value
            data.extend(
                f'; filename="{filename}"\r\nContent-Type: application/octet-stream'.encode()
            )
        else:
            body = str(value).encode()
        data.extend(b"\r\n\r\n" + body + b"\r\n")
    return bytes(data) + b"--itb-test--\r\n"


def call(
    port,
    endpoint,
    fields=(),
    status=200,
    code=None,
    *,
    method="POST",
    token=AUTH,
    mime=MIME,
    body=None,
    chunked=False,
):
    headers = {"Content-Type": mime}
    if token is not None:
        headers["Authorization"] = token
    if body is None:
        body = multipart(fields)
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        c.request(method, ROOT + endpoint, body, headers, encode_chunked=chunked)
        r = c.getresponse()
        data = r.read()
        assert r.status == status, (endpoint, r.status, data[:260], status)
        if r.getheader("Content-Type") == "application/json":
            assert b"itb-api-" not in data and TOKEN.encode() not in data
            info = json.loads(data)
            if status != 200:
                assert set(info) == {"error"} and set(info["error"]) == {
                    "code",
                    "message",
                }, info
                assert info["error"]["code"] == code and isinstance(
                    info["error"]["message"], str
                ), info
            return r.headers, info
        assert status == 200 and int(r.getheader("X-ITB-Output-Size")) == len(data)
        assert int(r.getheader("Content-Length")) == len(data)
        assert r.getheader("Content-Disposition").startswith("attachment; filename=")
        assert r.getheader("X-ITB-Operation") == endpoint.replace("/", ".")
        assert int(r.getheader("X-ITB-Input-Size")) == sum(
            len(v[1]) for k, v in fields if k == "input"
        )
        return r.headers, data
    finally:
        c.close()


def clean(d):
    for _ in range(250):
        if not list(d.iterdir()):
            return
        time.sleep(0.01)
    raise AssertionError(list(d.iterdir()))


@contextmanager
def server(*flags):
    with tempfile.TemporaryDirectory() as d, tempfile.TemporaryFile() as log:
        env = {
            "TMPDIR": d,
            "TEMP": d,
            "TMP": d,
            "PATH": os.environ["PATH"],
            "ITB_API_TOKEN": TOKEN,
        }
        p = sp.Popen(
            [BIN, "serve", "--addr", "127.0.0.1:0", *flags],
            env=env,
            stdout=sp.DEVNULL,
            stderr=log,
        )
        try:
            for _ in range(500):
                message = os.pread(log.fileno(), 512, 0)
                m = re.search(rb"127\.0\.0\.1:(\d+)/api/v1/health", message)
                if m:
                    break
                assert p.poll() is None, message
                time.sleep(0.01)
            assert m, message
            yield int(m.group(1)), Path(d), p
            clean(Path(d))
        finally:
            if p.poll() is None:
                p.send_signal(signal.SIGINT)
                assert p.wait(12) == 0
            log.seek(0)
            content = log.read()
            assert (
                TOKEN.encode() not in content
                and b"itb-api-" not in content
                and b"panicked" not in content
            ), content[-400:]


def errors(port, src):
    for name in (
        "compress",
        "crop",
        "rotate",
        "resize",
        "convert",
        "grayscale",
        "watermark",
        "inspect",
        "barcode/decode",
        "barcode/generate",
    ):
        h, _ = call(port, name, [], 401, "unauthorized", token=None)
        assert h["WWW-Authenticate"] == "Bearer"
        h, _ = call(port, name, [], 405, "method_not_allowed", method="GET")
        assert h["Allow"] == "POST"
        call(port, name, [("output", "bad.png")], 400, "invalid_argument")
        call(port, name, [("input", "not-a-file")], 400, "invalid_argument")
    for token in [TOKEN, "bearer " + TOKEN, "Bearer wrong", "Bearer  " + TOKEN]:
        call(port, "inspect", src, 401, "unauthorized", token=token)
    assert call(port, "health", [], 405, "method_not_allowed")[0]["Allow"] == "GET"
    for route in ["s3/list", "compare", "health/", "unknown", "anim/frame"]:
        call(port, route, [], 404, "not_found")
    call(port, "inspect", [], 400, "missing_input", body=b"--itb-test--\r\n")
    for extra in [
        [("no-hash", 1), ("no-hash", 0)],
        src,
        [("full-decode", src[0][1])],
        [("in-place", 1)],
        [("strict", "yes")],
    ]:
        call(port, "inspect", src + extra, 400, "invalid_argument")
    call(port, "inspect", src, 400, "invalid_argument", mime="application/json")
    call(port, "inspect", src, 400, "invalid_argument", body=multipart(src)[:-8])
    call(port, "barcode/generate", src, 400, "invalid_argument")
    call(
        port,
        "barcode/decode",
        src + [("symbology", "qr,unsupported")],
        400,
        "invalid_argument",
    )
    for op, opts in [
        ("rotate", {"angle": "NaN"}),
        ("grayscale", {"levels": 0}),
        ("grayscale", {"quality": ""}),
        ("grayscale", {"background": "#ffffff00"}),
        ("grayscale", {"to": "jpg", "lossless": 1}),
        ("convert", {"to": "jpg", "background": "invalid"}),
        ("convert", {"to": "webp", "frame": 0}),
        ("watermark", {"text": "x", "font": "local.ttf"}),
        ("watermark", {"text": "a", "scale": "inf"}),
        ("watermark", {"image": "x.png"}),
        ("resize", {"width": 15, "percent": "30%"}),
    ]:
        call(port, op, src + list(opts.items()), 400, "invalid_argument")
    for key in ["quality", "levels", "to", "lossless", "dither", "background"]:
        call(port, "grayscale", src + [(key, src[0][1])], 400, "invalid_argument")
    call(port, "resize", src + [("width", "x" * 4097)], 413, "payload_too_large")
    call(port, "watermark", src + [("text", "x" * 16385)], 413, "payload_too_large")
    call(port, "watermark", src + [("text", "x" * 16384)], 400, "invalid_argument")
    call(
        port,
        "watermark",
        src + [("text", "m"), ("mode", "repeat"), ("font-size", 4096)],
        413,
        "image_too_large",
    )
    call(
        port,
        "barcode/generate",
        [("symbology", "qr"), ("data", "hello"), ("module-size", 1000000)],
        413,
        "image_too_large",
    )
    for junk in [b"junk", b"0123456789"]:
        fields = [("input", ("x.jpg", junk))]
        call(port, "rotate", fields + [("angle", 90)], 415, "unsupported_format")
        call(port, "inspect", fields + [("strict", 1)], 400, "invalid_argument")
        assert "error" in call(port, "inspect", fields)[1]


def positive(port, src):
    assert call(port, "health", method="GET", token=None)[1] == {"status": "ok"}
    h, data = call(
        port,
        "inspect",
        [
            ("input", ("../folder\\图.png", png())),
            ("detail", "false"),
            ("strict", 1),
            ("no-hash", "True"),
        ],
    )
    assert data["file"]["path"] == "图.png" and not data["file"]["abs_path"]
    assert "hashes" not in data and "detail" not in data
    assert (
        data["schema_version"] == "itb.inspect.v3"
        and data["content"]["extension_matches"]
    )
    assert not call(port, "inspect", [("input", ("a.jpg", png()))])[1]["content"][
        "extension_matches"
    ]
    for op, values, suffix, size in [
        ("compress", {}, "a.png", (32, 16)),
        ("resize", {"percent": "50%"}, "a_resized.png", (16, 8)),
        (
            "resize",
            {
                "width": 10,
                "height": 10,
                "mode": "fill",
                "filter": "nearest",
                "anchor": "center",
            },
            "a_resized.png",
            (10, 10),
        ),
        ("crop", {"width": "50%", "anchor": "left"}, "a_cropped.png", (16, 16)),
        ("rotate", {"angle": -90}, "a_rotated.png", (16, 32)),
        (
            "convert",
            {"to": "webp", "quality": 80, "lossless": "true", "background": "ignored"},
            "a_converted.webp",
            (32, 16),
        ),
        ("grayscale", {"levels": 4, "dither": "fs"}, "a_grayscale.png", (32, 16)),
        (
            "watermark",
            {"text": "hello", "color": "#fff", "mode": "repeat"},
            "a_watermarked.png",
            (32, 16),
        ),
        (
            "watermark",
            {"image": ("a.png", png((8, 8), "red"))},
            "a_watermarked.png",
            (32, 16),
        ),
    ]:
        h, b = call(port, op, src + list(values.items()))
        assert h["Content-Disposition"] == f'attachment; filename="{suffix}"'
        with Image.open(io.BytesIO(b)) as img:
            img.load()
            assert img.size == size
            if op == "grayscale":
                assert img.mode == "L"
    h, b = call(
        port, "rotate", [("input", ("../folder\\photo.exe", png())), ("angle", 90)]
    )
    assert h["Content-Disposition"] == 'attachment; filename="photo_rotated.png"'
    assert h["Content-Type"] == "image/png" and b.startswith(b"\x89PNG")
    h, b = call(port, "rotate", [("input", ("../../图.png", png())), ("angle", 90)])
    assert "filename*=UTF-8''" in h["Content-Disposition"]
    assert not call(port, "barcode/decode", src)[1]["codes"]
    h, b = call(
        port,
        "barcode/generate",
        [("symbology", "qr"), ("data", "hello"), ("module-size", 6)],
    )
    assert h["X-ITB-Barcode-Symbology"] == "qr"
    _, v = call(
        port,
        "barcode/decode",
        [("input", ("../../code.png", b)), ("symbology", "qr,micro-qr")],
    )
    assert (
        v["input"]["path"] == "code.png"
        and v["schema_version"] == "itb.barcode.decode.v1"
    )
    assert [x["text"] for x in v["codes"]] == ["hello"]
    print("health, ten HTTP operations, headers, MIME, names and QR round trip passed")


def animated(port):
    src = [("input", ("clip.gif", animation()))]
    for op, opts in [
        ("compress", {}),
        ("resize", {"width": 16}),
        ("crop", {"anchor": "right", "width": "50%"}),
        ("rotate", {"angle": 90}),
        ("convert", {"to": "webp", "lossless": 1}),
        ("convert", {"to": "apng"}),
        ("grayscale", {}),
        ("watermark", {"image": ("clip.gif", png((3, 4)))}),
    ]:
        _h, b = call(port, op, src + list(opts.items()))
        assert Image.open(io.BytesIO(b)).n_frames == 3
        _, doc = call(
            port,
            "inspect",
            [("input", ("result.png", b)), ("frames", "true"), ("strict", 1)],
        )
        assert doc["image"]["duration_ms"] == 300 and doc["image"]["loop_count"] == 3
    _, still = call(port, "convert", src + [("frame", 1), ("to", "png")])
    assert Image.open(io.BytesIO(still)).convert("RGB").getpixel((0, 0)) == (0, 128, 0)
    call(port, "convert", src + [("to", "jpg")], 415, "unsupported_format")
    call(port, "watermark", src + [("image", src[0][1])], 415, "unsupported_format")
    bad = [("input", ("bad.gif", animation()[:-4])), ("frames", 1)]
    call(port, "inspect", bad + [("strict", 1)], 400, "invalid_argument")
    assert not call(port, "inspect", bad)[1]["image"]["full_decode_ok"]
    print("animation transforms, frame selection, timing and truncated input passed")


def limits(src):
    with server("--max-dimension", "32", "--max-pixels", "600") as (port, _, _):
        for op, more in [
            ("rotate", [("angle", 45)]),
            ("resize", [("percent", "200%")]),
            ("resize", [("width", 100000)]),
            ("watermark", [("image", ("a.png", png((50, 20))))]),
            ("watermark", [("image", ("a.png", png((4, 4)))), ("scale", 5)]),
        ]:
            call(port, op, src + more, 413, "image_too_large")
        call(
            port,
            "inspect",
            [("input", ("a.png", png((24, 26))))],
            413,
            "image_too_large",
        )
        call(
            port,
            "barcode/generate",
            [("symbology", "qr"), ("data", "hello")],
            413,
            "image_too_large",
        )
    with server("--max-working-bytes", "6KiB") as (port, _, _):
        call(port, "rotate", src + [("angle", 90)])
        call(port, "grayscale", src)
        call(
            port,
            "grayscale",
            src + [("levels", 4), ("dither", "fs")],
            413,
            "image_too_large",
        )
        call(port, "rotate", src + [("angle", 45)], 413, "image_too_large")
        call(port, "barcode/decode", src, 413, "image_too_large")
        call(
            port,
            "inspect",
            [("input", ("clip.gif", animation())), ("frames", 1)],
            413,
            "image_too_large",
        )
    with server("--max-working-bytes", "64KiB") as (port, _, _):
        # The 128x128 horizontal pass alone needs 64 KiB.
        fields = [
            ("input", ("a.png", png((2, 128)))),
            ("width", 128),
            ("height", 2),
            ("mode", "stretch"),
        ]
        call(port, "resize", fields, 413, "image_too_large")
        call(port, "resize", fields + [("filter", "nearest")])
    with server("--max-upload", "1KiB", "--no-auth") as (port, _, _):
        call(port, "inspect", src, token=None)
        payload = multipart(src).ljust(1536, b" ")
        call(port, "inspect", src, 413, "payload_too_large", body=payload)
        call(
            port,
            "inspect",
            src,
            413,
            "payload_too_large",
            body=iter([payload[:500], payload[500:]]),
            chunked=True,
        )
    print(
        "input, output, auxiliary, working set, fixed and chunked upload limits passed"
    )


def parallel_downloads(port):
    # Same name, different contents. Each response spans multiple 64 KiB reads.
    def round_trip(seed):
        size = (321, 257)
        pixels = random.Random(seed).randbytes(size[0] * size[1] * 3)
        buf = io.BytesIO()
        Image.frombytes("RGB", size, pixels).save(buf, "PNG")
        fields = [("input", ("same.png", buf.getvalue())), ("to", "png")]
        _, data = call(port, "convert", fields)
        assert len(data) > 2 * 65536
        with Image.open(io.BytesIO(data)) as im:
            assert im.size == size and im.convert("RGB").tobytes() == pixels

    with ThreadPoolExecutor(2) as pool:
        list(pool.map(round_trip, [1, 2]))
    print("Concurrent multi-chunk responses preserved both images")


def hold_upload(port):
    s = socket.create_connection(("127.0.0.1", port), timeout=3)
    s.sendall(
        f"POST /api/v1/inspect HTTP/1.1\r\nHost: localhost\r\nAuthorization: {AUTH}\r\nContent-Type: {MIME}\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n--itb-test\r\n".encode()
    )
    return s


def timeout(src):
    with server("--timeout", "400ms") as (port, d, _):
        with hold_upload(port) as a, hold_upload(port) as b:
            for _ in range(60):
                if len(list(d.iterdir())) == 2:
                    break
                time.sleep(0.005)
            if os.name == "posix":
                dirs = list(d.iterdir())
                assert len(dirs) == 2 and all(
                    not x.stat().st_mode & 0o077 for x in dirs
                )
            assert call(port, "inspect", src, 429, "busy")[0]["Retry-After"] == "1"
            call(port, "health", method="GET", token=None)
            for s in [a, b]:
                r = http.client.HTTPResponse(s)
                r.begin()
                assert (
                    r.status == 504
                    and json.loads(r.read())["error"]["code"] == "timeout"
                )
        clean(d)
        call(port, "inspect", src)
        with hold_upload(port):
            time.sleep(0.02)
        clean(d)
    print(
        "two concurrent uploads, HTTP 429/504, disconnect, cleanup and subsequent success passed"
    )


def startup():
    for opts in [
        [],
        ["--no-auth", "--addr", "0.0.0.0:0"],
        ["--no-auth", "--addr", "[::]:0"],
        ["--no-auth", "--timeout", "0s"],
        ["--no-auth", "--max-working-bytes", "1"],
        ["--no-auth", "--max-concurrent", "0"],
    ]:
        p = sp.run(
            [BIN, "serve", "--json", *opts],
            check=False,
            env={"PATH": os.environ["PATH"]},
            capture_output=True,
            timeout=3,
        )
        assert p.returncode == 1 and "error" in json.loads(p.stdout) and not p.stderr, p


if __name__ == "__main__":
    startup()
    src = [("input", ("a.png", png()))]
    with server() as (port, d, _):
        positive(port, src)
        errors(port, src)
        animated(port)
        parallel_downloads(port)
    limits(src)
    timeout(src)
