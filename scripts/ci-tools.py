"""Stage only verified CI tools. Never restore a build tree into the workspace."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess


TOOLS = {
    "native": ("pngquant", "oxipng", "cjpeg-static", "djpeg-static", "zxing-reader"),
    "writer": ("zxing-test-writer",),
    "minio": ("minio",),
}


def key(kind, target):
    # The hosted image revision covers the compiler, SDK and system packages.
    # Include the workflow itself for inline Windows recipes and matrix flags.
    inputs = ["scripts/ci-tools.py", ".github/workflows/build-binaries.yml"]
    if kind == "native":
        inputs += ["scripts/build-*-bins*.sh", "Makefile", "native/zxing-reader/**/*"]
    elif kind == "writer":
        inputs += ["native/zxing-test-writer/**/*"]
    else:
        inputs += ["scripts/start-ci-minio.sh"]
    digest = hashlib.sha256()
    for pattern in inputs:
        for path in sorted(Path(".").glob(pattern)):
            if path.is_file():
                digest.update(path.as_posix().encode() + b"\0")
                digest.update(hashlib.sha256(path.read_bytes()).digest())
    # Rust stable can change independently of the runner image.
    if kind == "native" and not target.startswith("linux-"):
        digest.update(subprocess.run(["rustc", "-Vv"], check=True, capture_output=True).stdout)
    if kind == "minio":
        digest.update(subprocess.run(["go", "version"], check=True, capture_output=True).stdout)
    image = os.environ.get("ImageVersion") or os.environ["GITHUB_RUN_ID"]
    return f"itb-{kind}-{target}-{image}-{digest.hexdigest()}"


def checksums(directory, names):
    result = {}
    for name in names:
        path = directory / name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size or not os.access(path, os.X_OK):
            raise ValueError(f"Invalid tool: {name}")
        result[name] = hashlib.sha256(path.read_bytes()).hexdigest()
    return result


def restore(stage, dest, names):
    try:
        manifest = json.loads((stage / "checksums.json").read_text())
        if checksums(stage, names) != manifest:
            raise ValueError("Checksum mismatch")
        dest.mkdir(parents=True, exist_ok=True)
        for name in names:
            shutil.copy2(stage / name, dest / name)
        return True
    except (OSError, ValueError) as error:
        print(f"::warning::Invalid tool cache, rebuilding ({error})")
        return False


def save(stage, dest, names):
    stage.mkdir(parents=True, exist_ok=True)
    for name in names:
        shutil.copy2(dest / name, stage / name)
    (stage / "checksums.json").write_text(json.dumps(checksums(stage, names)))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("operation", choices=["key", "restore", "save"])
    parser.add_argument("kind", choices=TOOLS)
    parser.add_argument("target")
    args = parser.parse_args()
    temp = Path(os.environ["RUNNER_TEMP"])
    stage = temp / f"itb-cache-{args.kind}"
    windows = args.target.startswith("windows-")
    names = [name + (".exe" if windows else "") for name in TOOLS[args.kind]]
    dest = {
        "native": Path("bins") / args.target,
        "writer": temp / "itb-zxing-test" / ("Release" if windows else ""),
        "minio": temp / "itb-minio",
    }[args.kind]
    if args.operation == "save":
        save(stage, dest, names)
        return
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        if args.operation == "key":
            print(f"key={key(args.kind, args.target)}", file=output)
        else:
            hit = os.getenv("CACHE_HIT") == "true" and restore(stage, dest, names)
            print(f"hit={str(hit).lower()}", file=output)


if __name__ == "__main__":
    main()
