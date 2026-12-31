"""Validate the exact release file set and publish without overwriting assets."""
import argparse
import hashlib
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path


def archives(version):
    return {
        f"itb_{version}_{system}_{arch}." + ("zip" if system == "windows" else "tar.gz")
        for system in ("linux", "macos", "windows")
        for arch in ("amd64", "arm64")
    }


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(chunk)
    return result.hexdigest()


def validate(folder, version):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise SystemExit("Invalid release version")
    names = archives(version)
    expected = names | {name + ".sha256" for name in names}
    if {path.name for path in folder.iterdir()} != expected:
        raise SystemExit("Missing or unexpected release files")
    files = [folder / name for name in sorted(expected)]
    if any(p.is_symlink() or not p.is_file() or not p.stat().st_size for p in files):
        raise SystemExit("Invalid release file")
    for name in names:
        line = f"{digest(folder / name)}  {name}"
        if (folder / (name + ".sha256")).read_text().splitlines() != [line]:
            raise SystemExit(f"Checksum mismatch for {name}")
    return files


def existing(repo, tag):
    result = subprocess.run(
        ["gh", "api", f"repos/{repo}/releases/tags/{tag}"], capture_output=True, text=True
    )
    if result.returncode:
        if "(HTTP 404)" in result.stderr:
            return None
        raise SystemExit("Cannot read the release")
    release = json.loads(result.stdout)
    if release["tag_name"] != tag or release["draft"] or release["prerelease"]:
        raise SystemExit("Unexpected release state")
    return release


def missing(files, release, repo, tag):
    local = {path.name: path for path in files}
    remote = {asset["name"] for asset in release["assets"]}
    if remote - local.keys() or len(remote) != len(release["assets"]):
        raise SystemExit("Unexpected remote release files")
    if remote:
        with tempfile.TemporaryDirectory() as tmp:
            subprocess.run(["gh", "release", "download", tag, "--repo", repo, "--dir", tmp], check=True)
            if {p.name for p in Path(tmp).iterdir()} != remote:
                raise SystemExit("Remote release changed during verification")
            for name in remote:
                if digest(Path(tmp) / name) != digest(local[name]):
                    raise SystemExit(f"Refusing to replace {name}")
    return [path for path in files if path.name not in remote]


def publish(files, repo, tag, options):
    release = existing(repo, tag)
    if release is None:
        subprocess.run(["gh", "release", "create", tag, "--repo", repo, *options, *files], check=True)
    else:
        pending = missing(files, release, repo, tag)
        if not pending:
            print("Verified existing release")
            return
        subprocess.run(["gh", "release", "upload", tag, "--repo", repo, *pending], check=True)
    release = existing(repo, tag)
    if release is None or missing(files, release, repo, tag):
        raise SystemExit("Incomplete upload")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("version")
    parser.add_argument("--tag")
    parser.add_argument("--repo", default=os.getenv("GITHUB_REPOSITORY"))
    parser.add_argument("--title")
    notes = parser.add_mutually_exclusive_group()
    notes.add_argument("--notes-file")
    notes.add_argument("--notes")
    args = parser.parse_args()
    files = validate(args.folder, args.version)
    if args.tag:
        if args.tag != f"v{args.version}" or not args.repo:
            parser.error("Release tag or repository does not match")
        options = ["--title", args.title or args.tag]
        if args.notes_file:
            options.extend(["--notes-file", args.notes_file])
        elif args.notes:
            options.extend(["--notes", args.notes])
        else:
            parser.error("Release notes required")
        options.append("--verify-tag")
        publish(files, args.repo, args.tag, options)
