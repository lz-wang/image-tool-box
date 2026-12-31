"""Run with TEST_ALIAS, TEST_HOST and TEST_BUCKET set for the isolated Silo bucket."""

import hashlib
import json
import os
import secrets
import subprocess as sp
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("ITB_RUST", ROOT / "target/release/itb")).resolve()


def storage():
    import re

    bucket = os.environ["TEST_BUCKET"]
    alias = os.environ["TEST_ALIAS"]
    host = os.environ["TEST_HOST"]
    if not re.fullmatch("itb-rust-test-[a-f0-9]{10}", bucket):
        raise ValueError("Expected a dedicated itb-rust-test bucket")
    settings = json.loads(sp.check_output(["mcli", "alias", "export", alias]))
    endpoint = "https://" + host
    if settings["url"].rstrip("/") != endpoint:
        raise ValueError("Unexpected S3 endpoint")
    return {
        "ITB_S3_ENDPOINT": endpoint,
        "ITB_S3_ACCESS_KEY_ID": settings["accessKey"],
        "ITB_S3_SECRET_ACCESS_KEY": settings["secretKey"],
        "ITB_S3_BUCKET": bucket,
        "ITB_S3_REGION": "us-east-1",
        "ITB_S3_FORCE_PATH_STYLE": "true",
        "TEST_PREFIX": secrets.token_hex(12) + "/",
    }


def run(d):
    env = storage() | {"PATH": os.environ["PATH"], "HOME": str(d), "TMPDIR": str(d)}
    prefix = env["TEST_PREFIX"]

    def call(*args, error=None):
        p = sp.run(
            [BIN, "s3", *args, "--json"],
            capture_output=True,
            check=False,
            cwd=d,
            env=env,
            timeout=30,
        )
        assert not p.stderr, ("unexpected diagnostics", p.returncode)
        v = json.loads(p.stdout)
        if error:
            assert p.returncode == 1 and v["error"]["code"] == error, (
                error,
                v.get("error"),
            )
        else:
            assert p.returncode == 0, (args[0], v.get("error"))
        return v

    def objects(*args):
        return call("list", prefix, *args)

    assert objects("--all")["count"] == 0
    a, b, c, empty, big, race, domain = [
        prefix + x
        for x in ["A +%&中文", "a", "nested/item", "empty", "large", "race", "domain"]
    ]
    owned = {a, b, c, empty, big, race, domain}
    start = time.monotonic()
    try:
        if len(sys.argv) > 1:
            p = sp.run(
                [Path(sys.argv[1]).resolve(), "--ignored", "--exact", "isolated_store"],
                cwd=d,
                env=env,
                capture_output=True,
                check=False,
                timeout=50,
            )
            if p.returncode or b"1 passed" not in p.stdout:
                print(
                    "domain failed",
                    p.returncode,
                    [
                        line[:80]
                        for line in p.stdout.decode().splitlines()
                        if line.startswith("thread ")
                    ],
                )
                raise RuntimeError("domain test did not pass")
            print(
                "domain: concurrent conditional create, verification and all five operations passed"
            )
        source = d / "sample"
        source.write_bytes(b'{"test":123}')
        sha = hashlib.sha256(source.read_bytes()).hexdigest()
        options = [
            "--metadata",
            "Purpose=fixture",
            "--cache-control",
            "no-cache",
            "--content-disposition",
            "inline",
            "--content-encoding",
            "identity",
        ]

        def upload(*args, **kw):
            return call("put", source, a, *options, *args, **kw)

        assert upload("--verify")["status"] == "uploaded"
        upload(error="E_TARGET_CONFLICT")
        assert upload("--if-exists", "skip")["status"] == "skipped"
        assert upload("--if-exists", "verify")["status"] == "reused"
        assert (
            upload("--if-exists", "replace", "--skip-unchanged")["status"] == "skipped"
        )
        assert upload("--if-exists", "replace", "--skip-matching")["status"] == "reused"
        m = call("stat", a)
        assert (
            m["content_type"] == "application/json"
            and m["metadata"]["itb-sha256"] == sha
            and m["metadata"]["purpose"] == "fixture"
            and m["cache_control"] == "no-cache"
            and m["content_encoding"] == "identity"
            and m["content_disposition"] == "inline"
        )
        out = d / "nested" / "output"
        args = [
            "get",
            a,
            "-o",
            out,
            "--verify",
            "--verify-sha256",
            sha,
            "--expect-size",
            "12",
            "--expect-content-type",
            "APPLICATION/JSON",
        ]
        assert call(*args)["status"] == "downloaded"
        assert call(*args, "--if-exists", "verify")["status"] == "reused"
        call(
            "get",
            a,
            "-o",
            out,
            "--if-exists",
            "replace",
            "--verify-sha256",
            "0" * 64,
            error="E_CHECKSUM_MISMATCH",
        )
        call(
            "get",
            a,
            "-o",
            out,
            "--if-exists",
            "replace",
            "--expect-size",
            "0",
            error="E_TARGET_CONFLICT",
        )
        assert out.read_bytes() == source.read_bytes()
        source.write_bytes(b"changed")
        upload("--if-exists", "verify", error="E_TARGET_CONFLICT")
        assert (
            upload("--if-exists", "replace", "--skip-matching", "--verify")["status"]
            == "uploaded"
        )
        for key in (b, c):
            call("put", source, key)
        source.write_bytes(b"")
        call("put", source, empty, "--verify")
        assert (
            call("get", empty, "-o", "zero", "--verify", "--expect-size", "0")["size"]
            == 0
        )
        with source.open("wb") as f:
            for _ in range(16):
                f.write(bytes(range(256)) * 4096)
        v = call("put", source, big, "--verify")
        assert (
            v["size"] == 16 << 20
            and call("get", big, "-o", "big", "--verify")["sha256"] == v["sha256"]
        )
        source.write_bytes(b"race")

        def race_put(_):
            return call("put", source, race, "--if-exists", "verify")["status"]

        with ThreadPoolExecutor(2) as pool:
            assert sorted(pool.map(race_put, range(2))) == ["reused", "uploaded"]
        first = objects("--page-size", "2", "--limit", "3", "--all")
        assert not first["complete"] and first["count"] == 3 and first["pages"] == 2
        second = objects(
            "--continuation-token",
            first["next_continuation_token"],
            "--page-size",
            "2",
            "--all",
        )
        assert second["complete"] and second["count"] == 3 and second["pages"] == 2
        assert [r["key"] for r in first["objects"] + second["objects"]] == sorted(
            owned - {domain}
        )
        call("rm", race, error="E_INVALID_ARGUMENT")
        assert call("stat", race)["size"] == 4
        call("rm", race, "--yes")
        call("stat", race, error="E_OBJECT_NOT_FOUND")
        # EncodingType=url distinguishes literal plus, space, percent, newline and slash.
        for suffix in ("p/q", "p%2Fq", "p+q", "p q", "p\nq"):
            name = prefix + suffix
            owned.add(name)
            call("put", source, name, "--verify")
        listed = objects("--all")
        assert [r["key"] for r in listed["objects"]] == sorted(owned - {race, domain})
        call("stat", prefix + "p//q", error="E_INVALID_ARGUMENT")
        print("literal keys passed, Silo rejects repeated slash")
        print(
            "cli: six write policies, headers, mixed-case and special keys, checksum, zero and 16 MiB, race, four pages and resume passed"
        )
    finally:
        left = objects("--all")["objects"]
        assert all(r["key"] in owned for r in left), "unexpected keys, cleanup stopped"
        for item in left:
            call("rm", item["key"], "--yes")
        assert objects("--all")["count"] == 0
        print(
            "prefix empty after verification", round(time.monotonic() - start, 2), "s"
        )


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Remove -O")
    with tempfile.TemporaryDirectory() as d:
        run(Path(d))
