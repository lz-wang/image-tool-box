"""Check the project Skill in an isolated Codex installation."""
import argparse
import base64
import json
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
NAME = "image-tool-box"
SOURCE = ROOT / "skills" / NAME


def verify(work, tag, binary, offline):
    env = dict(os.environ, HOME=str(work / "home"), CODEX_HOME=str(work / "codex"),
               XDG_CONFIG_HOME=str(work / "config"), DISABLE_TELEMETRY="1", NO_COLOR="1")
    Path(env["HOME"]).mkdir()

    def run(*args):
        return subprocess.run(args, cwd=work, env=env, text=True, stdout=subprocess.PIPE,
                              check=True, timeout=120).stdout.strip()

    def skills(*args):
        return run("npx", "--yes", "skills@1.13.1", "add", ROOT, *args)

    installed = SOURCE
    if not offline:
        listing = skills("--list")
        if not re.search(r"Found 1 skill\b", listing) or not re.search(r"(?m)^│ +image-tool-box$", listing):
            raise SystemExit(f"Unexpected Skill discovery result: {listing}")
        skills("--skill", NAME, "-a", "codex", "-y")
        installed = work / ".agents" / "skills" / NAME
        for path in SOURCE.rglob("*"):
            if path.is_file() and (installed / path.relative_to(SOURCE)).read_bytes() != path.read_bytes():
                raise SystemExit(f"Installed file differs: {path.relative_to(SOURCE)}")
    for path in installed.rglob("*.md"):
        for link in re.findall(r"\]\(([^)]+)\)", path.read_text(encoding="utf-8")):
            if link.startswith(("https://", "http://", "#")):
                continue
            target = (path.parent / link.split("#")[0]).resolve()
            if not target.is_relative_to(installed) or not target.exists():
                raise SystemExit(f"Broken Skill link in {path.name}: {link}")

    text = (installed / "SKILL.md").read_text(encoding="utf-8")
    versions = re.findall(r'^  version: "(\d+\.\d+\.\d+)"$', text.split("---", 2)[1], re.M)
    if len(versions) != 1:
        raise SystemExit("Expected one metadata.version in SKILL.md")
    version = "v" + versions[0]
    manifest = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    if not re.search(rf'^version = "{re.escape(versions[0])}"$', manifest, re.M):
        raise SystemExit("Skill and Cargo package versions differ")
    if tag:
        release = re.search(r"^## \[(v[^\]]+)\]", (ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), re.M)
        if version != tag or not release or release[1] != tag or run(binary, "--version") != f"itb {tag}":
            raise SystemExit("Skill, latest changelog entry, release tag and itb must match")
        sample = work / "sample.gif"
        sample.write_bytes(base64.b64decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="))
        result = json.loads(run(binary, "inspect", "--no-hash", "--strict", "--json", sample))
        if result["schema_version"] != "itb.inspect.v3" or result["image"]["format"] != "gif":
            raise SystemExit("Unexpected itb inspect output")
        print(f"Verified {tag} and itb inspect")
        target = work / "qr.png"
        encode = json.loads(run(binary, "barcode", "encode", "qr", "itb", "-o", target, "--json"))
        decode = json.loads(run(binary, "barcode", "decode", target, "--type", "qr", "--json"))
        if (encode["schema_version"] != "itb.barcode.generate.v1"
                or decode["schema_version"] != "itb.barcode.decode.v1"
                or [c["text"] for c in decode["codes"]] != ["itb"]):
            raise SystemExit("Unexpected QR round trip")
    checks = "local links" if offline else "discovery, installation and links"
    print(f"Verified {NAME} {version} {checks}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--offline", action="store_true", help="Skip npx discovery and installation")
    parser.add_argument("--tag")
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    if bool(args.tag) != bool(args.binary):
        parser.error("--tag and --binary must be used together")
    with TemporaryDirectory() as tmp:
        verify(Path(tmp).resolve(), args.tag, args.binary.resolve() if args.binary else None, args.offline)
