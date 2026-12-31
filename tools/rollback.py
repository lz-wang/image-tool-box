"""Rehearse switching between verified releases in a disposable Unix prefix."""

import argparse
import hashlib
import json
import os
import subprocess as sp
import tarfile
import tempfile
from pathlib import Path

from package import VERSION


def unpack(src, checksum, d, base):
    actual = hashlib.sha256(src.read_bytes()).hexdigest()
    if actual != checksum:
        raise ValueError("Untrusted archive")
    with tarfile.open(src) as tar:
        member = tar.getmember(base + "/itb")
        if not member.isfile():
            raise ValueError("Expected a regular binary")
        d.write_bytes(tar.extractfile(member).read())
    d.chmod(0o555)


def exercise(a, d):
    base = "itb-" + a.platform
    go = d / "stable"
    rust = d / "candidate"
    unpack(a.stable, a.stable_sha, go, base)
    unpack(a.rust, a.rust_sha, rust, base)
    exe = d / "itb"
    env = {"PATH": "", "HOME": str(d), "TMPDIR": str(d), "XDG_CACHE_HOME": str(d)}

    def check(*args):
        return sp.check_output([exe, *args], cwd=d, env=env, timeout=15)

    for i, program in enumerate([go, rust, go]):
        tmp = d / "pending"
        tmp.symlink_to(program.name)
        os.replace(tmp, exe)
        if program == go:
            assert check("version").strip() == b"itb version v0.12.1"
            if i == 0:
                check("barcode", "generate", "qr", "ROLLBACK", "input.png")
            doc = json.loads(check("inspect", "input.png", "--format", "json"))
        else:
            assert check("--version").strip().decode() == "itb v" + VERSION
            doc = json.loads(check("inspect", "input.png", "--json"))
            check(
                "convert",
                "input.png",
                "-o",
                "test.webp",
                "--lossless",
                "--legacy-compatible",
            )
        assert (
            doc["schema_version"] == "itb.inspect.v3"
            and doc["image"]["format"] == "png"
        )
    check("convert", "test.webp", "back.png")
    from PIL import Image

    with Image.open(d / "input.png") as orig, Image.open(d / "back.png") as back:
        assert (
            orig.size == back.size
            and orig.convert("RGBA").tobytes() == back.convert("RGBA").tobytes()
        )
    print(
        a.platform,
        a.stable_sha,
        a.rust_sha,
        "stable -> candidate -> stable, inspect schema, compatible WebP pixels OK",
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "platform", choices=("macos-arm64", "macos-amd64", "linux-arm64", "linux-amd64")
    )
    p.add_argument("stable", type=Path)
    p.add_argument("stable_sha")
    p.add_argument("rust", type=Path)
    p.add_argument("rust_sha")
    if not __debug__:
        p.error("Remove -O")
    with tempfile.TemporaryDirectory() as folder:
        exercise(p.parse_args(), Path(folder))
