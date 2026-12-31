"""Create a private copy of image-webp for an isolated legacy reader."""

import hashlib
import sys
import tarfile
import tempfile
import urllib.request
from pathlib import Path

root = Path(__file__).resolve().parent / "vendor"
root.mkdir(exist_ok=True)
name = "image-webp-0.2.5"
archive = Path(sys.argv[1]) if len(sys.argv) > 1 else root / (name + ".crate")
if not archive.exists():
    if len(sys.argv) > 1:
        raise FileNotFoundError(archive)
    urllib.request.urlretrieve(
        "https://static.crates.io/crates/image-webp/" + archive.name, archive
    )
if (
    hashlib.sha256(archive.read_bytes()).hexdigest()
    != "7c8d2831f3eb9706eeac62164959a288f12c047a3c53b353c6c00d5d60eb5c7f"
):
    raise SystemExit("Unexpected image-webp archive")
with tempfile.TemporaryDirectory(dir=root) as tmp:
    with tarfile.open(archive) as tar:
        tar.extractall(tmp, filter="data")
    source = Path(tmp) / name
    path = source / "src/lossless/decoder/reverse_transform.rs"
    data = path.read_bytes()
    needle = b"if predict_left < predict_top {"
    if data.count(needle) != 1:
        raise SystemExit("Unexpected predictor implementation")
    # github.com/deepteams/webp v1.2.1 selects top when left's cost is lower.
    path.write_bytes(data.replace(needle, b"if predict_left > predict_top {"))
    destination = root / name
    if destination.exists():
        for entry in source.rglob("*"):
            if (
                entry.is_file()
                and entry.read_bytes()
                != (destination / entry.relative_to(source)).read_bytes()
            ):
                raise SystemExit("Legacy reader copy differs from pinned sources")
    else:
        source.rename(destination)
