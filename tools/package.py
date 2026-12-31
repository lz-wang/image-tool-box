"""Package Cargo build artifacts and verify each archive before publication."""

import argparse
import csv
import gzip
import hashlib
import io
import json
import re
import subprocess as sp
import tarfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target"
DIST = OUT / "dist"
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
SHELLS = ("itb.bash", "_itb", "itb.fish", "_itb.ps1")
TARGETS = {
    "macos": "apple-darwin",
    "linux": "unknown-linux-musl",
    "windows": "pc-windows-gnullvm",
}
ARCHES = {"arm64": "aarch64", "amd64": "x86_64"}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def validate_binary(binary, system, cpu):
    def run(*args):
        return sp.check_output([*args, binary], text=True)

    if system == "macos":
        assert run("lipo", "-archs").strip() == (
            "arm64" if cpu == "arm64" else "x86_64"
        )
        for line in run("otool", "-L").splitlines()[1:]:
            assert line.strip().startswith(("/usr/lib/", "/System/Library/")), line
        assert "LC_RPATH" not in run("otool", "-l")
    elif system == "linux":
        header = run("llvm-readelf", "-h")
        assert ("AArch64" if cpu == "arm64" else "X86-64") in header
        assert "NEEDED" not in run("llvm-readelf", "-d")
        phdr = run("llvm-readelf", "-lW")
        assert "INTERP" not in phdr
        assert "RWE" not in next(
            line for line in phdr.splitlines() if "GNU_STACK" in line
        )
    else:
        pe = run("llvm-readobj", "--file-headers", "--coff-imports")
        assert "IMAGE_FILE_MACHINE_" + cpu.upper() in pe
        deps = re.findall(
            r"^\s*Name: (.+\.dll)$", pe.lower(), re.MULTILINE | re.IGNORECASE
        )
        assert deps
        for dll in deps:
            assert dll in {
                "kernel32.dll",
                "advapi32.dll",
                "bcrypt.dll",
                "user32.dll",
                "userenv.dll",
                "ole32.dll",
                "shell32.dll",
                "ucrtbase.dll",
                "synchronization.dll",
                "secur32.dll",
                "ntdll.dll",
                "bcryptprimitives.dll",
                "crypt32.dll",
                "ws2_32.dll",
            } or re.fullmatch(r"api-ms-win-(core|crt)-[\w-]+\.dll", dll), dll


def archive(files, windows):
    buf = io.BytesIO()
    if windows:
        with zipfile.ZipFile(buf, "w") as z:
            for name, data in files.items():
                z.writestr(
                    zipfile.ZipInfo(name), data, compress_type=zipfile.ZIP_DEFLATED
                )
        buf.seek(0)
        with zipfile.ZipFile(buf) as z:
            assert z.namelist() == list(files)
            assert all(z.read(f) == data for f, data in files.items())
    else:
        with (
            gzip.GzipFile(fileobj=buf, mode="wb", mtime=0) as gz,
            tarfile.open(fileobj=gz, mode="w") as tar,
        ):
            for name, data in files.items():
                entry = tarfile.TarInfo(name)
                entry.mode = 0o755 if name.endswith("/itb") else 0o644
                entry.size = len(data)
                tar.addfile(entry, io.BytesIO(data))
        buf.seek(0)
        with tarfile.open(fileobj=buf) as tar:
            assert tar.getnames() == list(files)
            assert all(tar.extractfile(f).read() == data for f, data in files.items())
    return buf.getvalue()


def notices(target, events):
    # Only include crates actually compiled for this archive, including build tools.
    active = {e["package_id"] for e in events if e["reason"] == "compiler-artifact"}
    host = next(
        line.removeprefix("host: ")
        for line in sp.check_output(["rustc", "-vV"], text=True).splitlines()
        if line.startswith("host: ")
    )
    data = json.loads(
        sp.check_output(
            [
                "cargo",
                "metadata",
                "--format-version",
                "1",
                "--locked",
                "--offline",
                "--filter-platform",
                target,
                "--filter-platform",
                host,
            ],
            cwd=ROOT,
        )
    )
    packages = {p["id"]: p for p in data["packages"]}
    blocks = {}
    entries = []
    for key in sorted(active):
        p = packages[key]
        if not p["source"]:
            continue
        ident = f"{p['name']} {p['version']}"
        entries.append(
            f"{ident}   {p['license'] or p['license_file']}   https://crates.io/crates/{p['name']}/{p['version']}"
        )
        for file in sorted(Path(p["manifest_path"]).parent.iterdir()):
            if file.is_file() and file.name.upper().startswith(
                ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE")
            ):
                body = file.read_text(encoding="utf-8", errors="replace").strip()
                if body:
                    blocks.setdefault(body, []).append(f"{ident} / {file.name}")
    sections = ["Rust packages compiled for " + target, *entries]
    for body, sources in blocks.items():
        sections.extend(["", "=" * 68, *sources, "", body])
    return ("\n".join(sections) + "\n").encode()


def package(target, dist):
    arch, platform = target.split("-", 1)
    cpu = next(name for name, value in ARCHES.items() if value == arch)
    system = next(
        name
        for name, value in TARGETS.items()
        if value == platform.replace("windows-msvc", "windows-gnullvm")
    )
    lines = [
        json.loads(s)
        for s in (OUT / (target + ".build.jsonl"))
        .read_text(encoding="utf-8-sig")
        .splitlines()
    ]
    if lines[-1] != {"reason": "build-finished", "success": True}:
        raise ValueError("Incomplete Cargo build")
    reports = [
        item for item in lines if item.get("package_id", "").endswith("#itb@" + VERSION)
    ]
    [binary] = [Path(item["executable"]) for item in reports if item.get("executable")]
    [completions] = [
        Path(item["out_dir"])
        for item in reports
        if item["reason"] == "build-script-executed"
    ]
    if binary.parent.name != "release" or binary.parent.parent.name != target:
        raise ValueError("Wrong profile or target")
    if binary.name != ("itb.exe" if system == "windows" else "itb"):
        raise ValueError("Unexpected binary")
    validate_binary(binary, system, cpu)
    windows = system == "windows"
    base = "" if windows else f"itb-{system}-{cpu}/"
    suffix = ".zip" if windows else ".tar.gz"
    name = f"itb_{VERSION}_{system}_{cpu}{suffix}"
    files = {base + binary.name: binary.read_bytes()}
    files.update(
        {base + "completions/" + f: (completions / f).read_bytes() for f in SHELLS}
    )
    for f in ["LICENSE", "LICENSE-THIRD-PARTY.md"]:
        files[base + f] = (ROOT / f).read_bytes()
    files[base + "INSTALL.md"] = (ROOT / "INSTALL.md").read_bytes()
    files[base + "THIRD-PARTY.txt"] = notices(target, lines)
    data = archive(files, windows)
    (dist / name).write_bytes(data)
    assert digest((dist / name).read_bytes()) == digest(data)
    (dist / (name + ".sha256")).write_text(f"{digest(data)}  {name}\n", newline="\n")
    return [
        target,
        name,
        len(data),
        digest(data),
        binary.stat().st_size,
        digest(binary.read_bytes()),
        sum(map(len, files.values())),
        digest((OUT / (target + ".packages")).read_bytes())
        if (OUT / (target + ".packages")).is_file()
        else "",
    ]


def main():
    if not __debug__:
        raise SystemExit("Enable validation. Remove -O.")
    targets = [
        arch + "-" + platform
        for platform in TARGETS.values()
        for arch in ARCHES.values()
    ]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--target", choices=targets + [a + "-pc-windows-msvc" for a in ARCHES.values()]
    )
    parser.add_argument("--dist", type=Path, default=DIST)
    args = parser.parse_args()
    args.dist.mkdir(parents=True, exist_ok=True)
    if args.target:
        print("Verified", package(args.target, args.dist)[1])
        return
    rows = [package(t, args.dist) for t in targets]
    with (OUT / "manifest.csv").open("w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(
            [
                "target",
                "archive",
                "bytes",
                "sha256",
                "exe_bytes",
                "exe_sha256",
                "installed_bytes",
                "tree_sha256",
            ]
        )
        writer.writerows(rows)
    print("Verified", len(rows), "archives in", args.dist)


if __name__ == "__main__":
    main()
