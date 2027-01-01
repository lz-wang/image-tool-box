"""Run the binary from one locally created archive on its target runner."""

import hashlib
import json
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path


def smoke(folder, target, version):
    suffix = "zip" if target.startswith("windows-") else "tar.gz"
    name = f"itb_{version}_{target.replace('-', '_')}.{suffix}"
    archive = folder / name
    checksum = (folder / (name + ".sha256")).read_text().splitlines()
    if checksum != [f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {name}"]:
        raise SystemExit("Invalid archive checksum")
    if suffix == "zip":
        with zipfile.ZipFile(archive) as package:
            binary = package.read("itb.exe")
    else:
        with tarfile.open(archive) as package:
            member = package.getmember(f"itb-{target}/itb")
            if not member.isfile() or member.mode & 0o111 != 0o111:
                raise SystemExit("Missing executable permissions")
            binary = package.extractfile(member).read()

    with tempfile.TemporaryDirectory() as tmp:
        exe = Path(tmp) / ("itb.exe" if suffix == "zip" else "itb")
        exe.write_bytes(binary)
        exe.chmod(0o755)

        def run(*args):
            return subprocess.check_output([exe, *args], cwd=tmp, timeout=30)

        if run("--version").decode().strip() != "itb v" + version:
            raise SystemExit("Unexpected packaged version")
        if b"Usage:" not in run("--help"):
            raise SystemExit("Missing packaged help")
        run("barcode", "encode", "qr", "中文测试", "-o", "sample.png", "--json")
        run("compress", "sample.png", "-o", "small.png", "--json")
        run("convert", "small.png", "--lossless", "-o", "code.webp", "--json")
        run("inspect", "code.webp", "--strict", "--full-decode", "--json")
        [code] = json.loads(run("barcode", "decode", "code.webp", "--json"))["codes"]
        if code["symbology"] != "qr" or code["text"] != "中文测试":
            raise SystemExit("QR round trip failed")
    print(f"Verified {name}")


if __name__ == "__main__":
    smoke(
        Path(sys.argv[1]),
        sys.argv[2],
        tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"],
    )
