"""Check Cargo's resolved trees, package bytes and build events after package.py.

The audit covers the selected Rust packages. It does not inspect rustc, platform
SDK archives or arbitrary inline machine instructions. package.py checks imports.
"""

import argparse
import csv
import hashlib
import json
import re
import subprocess as sp
import tarfile
import tomllib
from collections import defaultdict
from pathlib import Path

from package import ARCHES, OUT, ROOT, TARGETS

REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
OBJECT_SUFFIX = {
    ".a",
    ".o",
    ".obj",
    ".lib",
    ".dylib",
    ".so",
    ".dll",
    ".exe",
    ".wasm",
    ".bc",
    ".rlib",
}
SOURCE_SUFFIX = {".c", ".cxx", ".cc", ".cpp", ".asm", ".s", ".m", ".mm"}
MAGIC = (
    b"\x7fELF",
    b"!<arch>\n",
    b"MZ",
    b"\0asm",
    b"BC\xc0\xde",
    b"\xca\xfe\xba\xbe",
    b"\xce\xfa\xed\xfe",
    b"\xcf\xfa\xed\xfe",
    b"\xfe\xed\xfa\xce",
    b"\xfe\xed\xfa\xcf",
)
NATIVE = {
    "cc",
    "cmake",
    "ring",
    "aws-lc-rs",
    "aws-lc-sys",
    "openssl",
    "openssl-sys",
    "libdeflater",
    "libdeflate-sys",
    "libwebp-sys",
    "libz-sys",
    "zlib-sys",
    "mozjpeg-sys",
    "nasm-rs",
    "pkg-config",
}
# Exact source locations reviewed in these releases. No compiler input in this build.
EXAMPLES = {
    "nix@0.32.0": "test/test_kmod/hello_mod/",
    "rxing@0.9.4": "src/qrcode/cpp_port/test/",
    "ttf-parser@0.25.1": "testing-tools/font-view/",
}
NOTES = {
    "openssl-probe": "Certificate locations only",
    "schannel": "Windows system root store via rustls-native-certs",
    "security-framework": "Apple system trust settings via rustls-native-certs",
    "security-framework-sys": "Apple Security framework bindings",
    "core-foundation-sys": "Apple CoreFoundation framework bindings",
    "objc2": "Apple Objective-C runtime bindings",
    "libc": "Platform C ABI declarations",
    "linux-raw-sys": "Linux kernel ABI declarations",
    "windows-link": "Windows import declarations",
    "windows-sys": "Windows system API bindings",
    "rustls-provider-rustcrypto-pq": "TLS provider",
    "itb": "Shell completion generation",
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def scan(files):
    objects = []
    sources = []
    for path in files:
        suffix = path.suffix.lower()
        with path.open("rb") as f:
            head = f.read(8)
        if suffix in OBJECT_SUFFIX or head.startswith(MAGIC):
            objects.append(path)
        elif suffix in SOURCE_SUFFIX:
            sources.append(path)
    return objects, sources


def verify_sources(pkg, lock):
    base = Path(pkg["manifest_path"]).parent
    if pkg["source"] is None:
        if base != ROOT:
            raise ValueError("unexpected local dependency")
        files = [
            base / "build.rs",
            *(p for p in (base / "src").rglob("*") if p.is_file()),
        ]
    else:
        if pkg["source"] != REGISTRY:
            raise ValueError("unrecognized package source")
        crate = (
            base.parent.parent.parent
            / "cache"
            / base.parent.name
            / (base.name + ".crate")
        )
        if digest(crate) != lock["checksum"]:
            raise ValueError(f"archive checksum mismatch {base.name}")
        files = {p for p in base.rglob("*") if p.is_file() and p != base / ".cargo-ok"}
        remaining = files.copy()
        # Compare to the actual build inputs without extracting or following archive links.
        with tarfile.open(crate, mode="r|gz") as tar:
            for member in tar:
                if member.isdir():
                    continue
                path = base.parent / member.name
                if (
                    not member.isfile()
                    or path not in remaining
                    or path.is_symlink()
                    or path.read_bytes() != tar.extractfile(member).read()
                ):
                    raise ValueError(f"changed dependency files in {base.name}")
                remaining.remove(path)
        if remaining:
            raise ValueError(f"unexpected dependency files in {base.name}")
    objects, sources = scan(files)
    return len(objects), [p.relative_to(base).as_posix() for p in sources]


def event_risks(events):
    flags = set()
    for e in events:
        if e["linked_libs"] or e["linked_paths"]:
            flags.add("link directive")
        out = Path(e["out_dir"])
        stdout = out.parent / "run/stdout"
        if not stdout.exists():
            stdout = out.parent / "output"
        if re.search(r"^cargo::?rustc-(link|flags)", stdout.read_text(), re.MULTILINE):
            flags.add("link flags")
        if not out.is_dir():
            raise ValueError("missing build output")
        if any(scan(f for f in out.rglob("*") if f.is_file())):
            flags.add("native build output")
    return flags


def audit_target(row, packages, scans, active, details):
    target = row["target"]
    tree = OUT / (target + ".packages")
    features = (OUT / (target + ".features")).read_text()
    events = list(
        map(json.loads, (OUT / (target + ".build.jsonl")).read_text().splitlines())
    )
    if events[-1] != {"reason": "build-finished", "success": True}:
        raise ValueError(f"incomplete build {target}")
    builds = defaultdict(list)
    compiled = defaultdict(set)
    proc_macros = set()
    binaries = []
    for event in events:
        if event["reason"] == "compiler-artifact":
            key = event["package_id"]
            compiled[key].update(event["features"])
            if "proc-macro" in event["target"]["kind"]:
                proc_macros.add(key)
            if event["executable"]:
                binaries.append(Path(event["executable"]))
        elif event["reason"] == "build-script-executed":
            builds[event["package_id"]].append(event)
    expected = set(tree.read_text().splitlines())
    feature_nodes = set(re.findall(r"([\w.-]+ v[\w.+-]+)", features))
    artifacts = {packages[k]["name"] + " v" + packages[k]["version"] for k in compiled}
    declared = {
        k
        for k in compiled
        if any("custom-build" in t["kind"] for t in packages[k]["targets"])
    }
    if (
        digest(tree) != row["tree_sha256"]
        or expected != feature_nodes
        or artifacts != expected
        or declared != set(builds)
    ):
        raise ValueError(f"tree, features and compiler events disagree for {target}")
    if (
        len(binaries) != 1
        or digest(binaries[0]) != row["exe_sha256"]
        or target not in binaries[0].parts
    ):
        raise ValueError(f"candidate binary mismatch for {target}")
    active.update(compiled)
    risks = links = prebuilt = nonrust = 0
    link_scripts = native_outputs = 0
    for k in sorted(compiled):
        pkg = packages[k]
        name = pkg["name"]
        label = name + "@" + pkg["version"]
        objects, sources = scans[k]
        reports = builds.get(k, [])
        flags = event_risks(reports)
        link_scripts += bool(flags & {"link flags", "link directive"})
        native_outputs += "native build output" in flags
        notes = [NOTES[name]] if name in NOTES else []
        if pkg["links"]:
            links += 1
            if label == "rayon-core@1.13.0" and pkg["links"] == "rayon-core":
                notes.append("Version uniqueness marker only")
            else:
                flags.add("links declaration")
        if name in NATIVE or (name.endswith("-sys") and name not in NOTES):
            flags.add("native dependency")
        if name == "rustls":
            notes.append("features " + " ".join(sorted(compiled[k])))
            if compiled[k] & {"ring", "aws_lc_rs", "aws-lc-rs"}:
                flags.add("native TLS provider")
        prebuilt += objects
        nonrust += len(sources)
        if objects:
            flags.add("bundled objects")
        if sources:
            if label in EXAMPLES and all(
                s.startswith(EXAMPLES[label]) for s in sources
            ):
                notes.append("Test sources only " + EXAMPLES[label])
            else:
                flags.add("native sources")
        if flags or notes or reports:
            details.append(
                [
                    target,
                    label,
                    len(reports),
                    pkg["links"],
                    objects,
                    len(sources),
                    "review" if flags else "observed",
                    " | ".join([*sorted(flags), *notes]),
                ]
            )
        risks += bool(flags)
    return [
        target,
        len(compiled),
        len(proc_macros),
        len(builds),
        sum(map(len, builds.values())),
        links,
        link_scripts,
        native_outputs,
        prebuilt,
        nonrust,
        risks,
        row["tree_sha256"],
        row["exe_sha256"],
        digest(ROOT / "Cargo.lock"),
    ]


def main(output):
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())
    records = {(p["name"], p["version"], p.get("source")): p for p in lock["package"]}
    meta = json.loads(
        sp.check_output(
            ["cargo", "metadata", "--offline", "--locked", "--format-version", "1"],
            cwd=ROOT,
        )
    )
    packages = {p["id"]: p for p in meta["packages"]}
    if len(records) != len(packages):
        raise ValueError("lock and metadata count mismatch")
    scans = {
        k: verify_sources(p, records[p["name"], p["version"], p["source"]])
        for k, p in packages.items()
    }
    with (OUT / "manifest.csv").open() as f:
        rows = list(csv.DictReader(f))
    if len(rows) != 6 or {r["target"] for r in rows} != {
        a + "-" + t for a in ARCHES.values() for t in TARGETS.values()
    }:
        raise ValueError("missing target in candidate manifest")
    active = set()
    details = []
    summary = [audit_target(row, packages, scans, active, details) for row in rows]
    for k in sorted(packages.keys() - active):
        p = packages[k]
        objects, sources = scans[k]
        if objects or p["links"] or p["name"] in NATIVE:
            details.append(
                [
                    "none",
                    p["name"] + "@" + p["version"],
                    0,
                    p["links"],
                    objects,
                    len(sources),
                    "inactive",
                    "In the lockfile but inactive on all six targets",
                ]
            )
    output.mkdir(parents=True, exist_ok=True)
    with (output / "dependency_summary.csv").open("w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(
            [
                "target",
                "packages",
                "proc_macros",
                "build_script_packages",
                "build_events",
                "links",
                "script_link_packages",
                "native_output_packages",
                "bundled_objects",
                "native_sources",
                "review_packages",
                "tree_sha256",
                "exe_sha256",
                "lock_sha256",
            ]
        )
        writer.writerows(summary)
    with (output / "dependency_findings.csv").open("w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(
            [
                "target",
                "package",
                "build_events",
                "links",
                "bundled_objects",
                "native_sources",
                "status",
                "notes",
            ]
        )
        writer.writerows(details)
    print(len(packages), "locked packages,", len(active), "active across six targets")
    if any(r[-2] == "review" for r in details):
        raise SystemExit("Review dependency_findings.csv before proceeding")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, nargs="?", default=OUT / "audit")
    main(parser.parse_args().output)
