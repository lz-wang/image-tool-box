"""Local S3 protocol and TLS checks. The fixture uses fake credentials."""

import hashlib
import http.server
import json
import os
import ssl
import subprocess as sp
import tempfile
import threading
import time
from contextlib import chdir, contextmanager
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from tls import Proxy, chain

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("ITB_RUST", ROOT / "target/release/itb")).resolve()
DATA = b"sample content"
SHA = hashlib.sha256(DATA).hexdigest()
REQUESTS = []


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, data=b"", **headers):
        self.send_response(status)
        if "Content-Length" not in headers:
            self.send_header("Content-Length", str(len(data)))
        for k, v in headers.items():
            self.send_header(k, v)
        self.end_headers()
        if self.command != "HEAD":
            try:
                self.wfile.write(data)
            except (ConnectionError, ssl.SSLError):
                pass

    def record(self):
        REQUESTS.append((self.command, self.path))
        assert self.headers.get("x-amz-security-token") == "fake-token"
        assert "/eu-local-1/s3/aws4_request" in self.headers["authorization"]
        assert "x-amz-content-sha256" in self.headers

    def do_HEAD(self):
        self.record()
        if self.path.endswith("/invalid"):
            return self.reply(400)
        if self.path.endswith("/redirect"):
            return self.reply(307, Location="http://another.invalid/private?fake-token")
        if self.path.endswith("/timeout"):
            time.sleep(0.12)
        if self.path.endswith("/forbidden"):
            return self.reply(403)
        if self.path.endswith("/absent") or "/put-" in self.path:
            return self.reply(404)
        if self.path.endswith("/error"):
            return self.reply(503)
        self.reply(
            200, DATA, **{"content-type": "text/plain", "x-amz-meta-itb-sha256": SHA}
        )

    def do_PUT(self):
        self.record()
        data = self.rfile.read(int(self.headers["Content-Length"]))
        assert data == DATA
        assert (
            self.headers["x-amz-content-sha256"] == SHA
            and self.headers.get("If-None-Match") == "*"
        )
        if self.path.endswith("-retry") and REQUESTS.count(("PUT", self.path)) == 1:
            Path("sample").write_bytes(b"new content")
            return self.reply(503, b"<Error><Code>SlowDown</Code></Error>")
        if self.path.endswith("-unsupported"):
            return self.reply(501, b"<Error><Code>NotImplemented</Code></Error>")
        if self.path.endswith("-conflict"):
            return self.reply(409)
        if self.path.endswith("-exists"):
            return self.reply(412)
        if self.path.endswith("-lost"):
            return self.reply(500 if REQUESTS.count(("PUT", self.path)) == 1 else 412)
        self.reply(200)

    def do_GET(self):
        self.record()
        if "list-type=2" in self.path:
            q = parse_qs(urlsplit(self.path).query)
            prefix = q["prefix"][0]
            token = q.get("continuation-token", [""])[0]
            if prefix == "broken":
                return self.reply(200, b"<ListBucketResult>")
            if prefix == "other":
                return self.reply(
                    200, b"<Other><IsTruncated>false</IsTruncated></Other>"
                )
            if prefix == "later" and token:
                return self.reply(403)
            if prefix == "newline":
                return self.reply(
                    200,
                    b"<ListBucketResult><EncodingType>url</EncodingType><IsTruncated>false</IsTruncated><Contents><Key>newline%0Aa+%2B%25</Key><Size>1</Size><LastModified>2026-01-01T00:00:00Z</LastModified></Contents></ListBucketResult>",
                )
            nxt = {"": "one", "one": "two", "two": "one"}.get(token, "one")
            part = (
                f"<NextContinuationToken>{nxt}</NextContinuationToken>"
                if prefix != "missing"
                else ""
            )
            return self.reply(
                200,
                f"<ListBucketResult><IsTruncated>true</IsTruncated>{part}</ListBucketResult>".encode(),
            )
        if self.path.endswith("denied"):
            return self.reply(
                403,
                b"<Error><Code>AccessDenied</Code><Message>fake-token</Message></Error>",
            )
        if self.path.endswith("skew"):
            return self.reply(403, b"<Error><Code>RequestTimeTooSkewed</Code></Error>")
        if self.path.endswith("unknown"):
            return self.reply(403, b"<Error><Code>fake-token</Code></Error>")
        if self.path.endswith("short"):
            return self.reply(200, b"x", **{"Content-Length": "100"})
        if self.path.endswith("wrong"):
            return self.reply(200, DATA, **{"x-amz-meta-itb-sha256": "f" * 64})
        if self.path.endswith("retry") and REQUESTS.count(("GET", self.path)) == 1:
            return self.reply(200, b"short", **{"Content-Length": "500"})
        self.reply(
            200,
            DATA,
            **{
                "Content-Type": "text/plain; charset=utf-8",
                "x-amz-meta-itb-sha256": SHA,
            },
        )


@contextmanager
def serve(handler, context=None):
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as s:
        if context:
            s.socket = context.wrap_socket(s.socket, server_side=True)
        threading.Thread(target=s.serve_forever, args=(0.02,), daemon=True).start()
        try:
            yield s
        finally:
            s.shutdown()


def cli(*args, endpoint, error=None, plain=False, trust=None):
    env = {
        "PATH": os.environ["PATH"],
        "ITB_S3_ENDPOINT": endpoint,
        "ITB_S3_REGION": "eu-local-1",
        "ITB_S3_BUCKET": "fixture",
        "ITB_S3_ACCESS_KEY_ID": "fake-id",
        "ITB_S3_SECRET_ACCESS_KEY": "fake-secret",
        "ITB_S3_SESSION_TOKEN": "fake-token",
        **(trust or {}),
    }
    p = sp.run(
        [BIN, "s3", *args, "--plain" if plain else "--json"],
        capture_output=True,
        check=False,
        env=env,
        timeout=8,
    )
    assert all(
        k not in p.stdout + p.stderr
        for k in [b"fake-token", b"fake-secret", b"fake-id"]
    )
    if plain:
        assert p.returncode == 1 and not p.stdout
        return
    assert p.stderr == b"", p.stderr[:120]
    v = json.loads(p.stdout)
    if error:
        assert p.returncode == 1 and v["error"]["code"] == error, (args, error, v)
        return v["error"]
    assert p.returncode == 0, (args, v)
    return v


def protocol():
    with serve(Handler) as s:

        def run(*a, **kw):
            return cli(*a, endpoint=f"http://127.0.0.1:{s.server_port}", **kw)

        Path("sample").write_bytes(DATA)
        run("stat", "a//b +?%&中", "--bucket", "override")
        assert REQUESTS[-1] == ("HEAD", "/override/a//b%20%2B%3F%25%26%E4%B8%AD")
        run("stat", "redirect", error="E_INVALID_CONFIG")
        run("stat", "invalid", error="E_INVALID_ARGUMENT")
        run(
            "put",
            "sample",
            "put-timeout",
            "--operation-timeout",
            "1ns",
            error="E_TIMEOUT",
        )
        run("stat", "forbidden", error="E_ACCESS_DENIED")
        run("stat", "absent", error="E_OBJECT_NOT_FOUND")
        run("stat", "error", "--max-attempts", "2", error="E_NETWORK")
        assert REQUESTS.count(("HEAD", "/fixture/error")) == 2
        for opt in ("--response-header-timeout", "--operation-timeout"):
            run(
                "stat", "timeout", opt, "10ms", "--max-attempts", "1", error="E_TIMEOUT"
            )
        for case, error in [
            ("unsupported", "E_UNSUPPORTED_CAPABILITY"),
            ("conflict", "E_TARGET_CONFLICT"),
            ("exists", "E_TARGET_CONFLICT"),
            ("lost", "E_NETWORK"),
        ]:
            run("put", "sample", "put-" + case, error=error)
        assert REQUESTS.count(("PUT", "/fixture/put-lost")) == 2
        assert not any(path.endswith("put-timeout") for _, path in REQUESTS)
        run("put", "sample", "put-retry")
        assert REQUESTS.count(("PUT", "/fixture/put-retry")) == 2
        Path("sample").write_bytes(DATA)
        before = len(REQUESTS)
        run("put", "sample", "existing", error="E_TARGET_CONFLICT")
        assert REQUESTS[before:] == [("HEAD", "/fixture/existing")]
        for item in ["itb-SHA256=x", "bad", "a=b\\nc".replace("\\n", "\n")]:
            run("put", "sample", "item", "--metadata", item, error="E_INVALID_ARGUMENT")
        for key in ["..", "a/", "NUL", "a/dir\\file", "C:bad"]:
            run("get", key, error="E_INVALID_ARGUMENT")
        res = run(
            "get",
            "reuse",
            "-o",
            "sample",
            "--if-exists",
            "verify",
            "--verify-sha256",
            SHA,
        )
        assert res["status"] == "reused" and len(REQUESTS) == before + 1
        run(
            "get",
            "reuse",
            "-o",
            "sample",
            "--if-exists",
            "verify",
            error="E_UNSUPPORTED_CAPABILITY",
        )
        run(
            "get",
            "reuse",
            "-o",
            "sample",
            "--if-exists",
            "verify",
            "--verify",
            "--expect-content-type",
            "TEXT/PLAIN",
        )
        assert REQUESTS[-1][0] == "HEAD"
        for key, err in [
            ("denied", "E_ACCESS_DENIED"),
            ("unknown", "E_ACCESS_DENIED"),
            ("skew", "E_INVALID_CREDENTIALS"),
            ("short", "E_NETWORK"),
            ("wrong", "E_CHECKSUM_MISMATCH"),
        ]:
            e = run(
                "get",
                key,
                "-o",
                "sample",
                "--if-exists",
                "replace",
                "--verify-sha256",
                SHA,
                error=err,
            )
            assert Path("sample").read_bytes() == DATA and not list(
                Path().glob(".itb-stage-*")
            )
            if key == "denied":
                assert e["provider_code"] == "AccessDenied" and e["http_status"] == 403
        run("get", "retry", "--verify-sha256", SHA)
        assert Path("retry").read_bytes() == DATA
        for prefix in ["broken", "other", "later", "missing", "cycle"]:
            run("list", prefix, "--all", error="E_INCOMPLETE_LIST")
        run("list", "newline", plain=True)
        assert run("list", "newline")["objects"][0]["key"] == "newline\na +%"
    cli("stat", "x", endpoint="http://example.invalid", error="E_INVALID_CONFIG")
    print(
        "Signature headers, token, retry, overwrite protection, timeout, reuse, XML, redaction, stream cleanup passed"
    )


def keep_alive():
    # Test both persistent and deliberately short-lived HTTP/1.1 connections.
    class Persistent(Handler):
        protocol_version = "HTTP/1.1"

        def record(self):
            super().record()
            ports.append(self.client_address[1])

        def reply(self, status, data=b"", **headers):
            if close:
                headers["Connection"] = "close"
            super().reply(status, data, **headers)

        def do_HEAD(self):
            self.record()
            if len(ports) == 1:
                self.reply(404)
            else:
                self.reply(
                    200,
                    DATA,
                    **{"content-type": "text/plain", "x-amz-meta-itb-sha256": SHA},
                )

    Path("sample").write_bytes(DATA)
    for close in (False, True):
        ports = []
        with serve(Persistent) as s:
            v = cli(
                "put",
                "sample",
                "check",
                "--verify",
                "--content-type",
                "text/plain",
                "--max-attempts",
                "1",
                endpoint=f"http://127.0.0.1:{s.server_port}",
            )
            assert v["status"] == "uploaded"
            assert [m for m, _ in REQUESTS[-3:]] == ["HEAD", "PUT", "HEAD"]
            assert len(ports) == 3 and len(set(ports)) == (3 if close else 1), ports
    print(
        "Conditional upload and verification reuse one connection or honor Connection: close"
    )


def tls():
    for kind in ["RSA", "ECDSA"]:
        chain(kind)
        Path("anchors").mkdir(exist_ok=True)
        Path("anchors/ca.pem").write_bytes(Path("ca.pem").read_bytes())
        for version in [ssl.TLSVersion.TLSv1_2, ssl.TLSVersion.TLSv1_3]:
            for cert in ["valid", "expired", "future"]:
                ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
                ctx.minimum_version = ctx.maximum_version = version
                ctx.load_cert_chain(cert, "leaf.key")
                with serve(Handler, ctx) as s:

                    def check(*args, host="localhost", error=None, trust=None):
                        cli(
                            "stat",
                            "key",
                            "--max-attempts",
                            "1",
                            *args,
                            endpoint=f"https://{host}:{s.server_port}",
                            error=error,
                            trust=trust,
                        )

                    if cert == "valid":
                        check("--ca-file", "ca.pem")
                        check(trust={"SSL_CERT_FILE": "ca.pem"})
                        check(trust={"SSL_CERT_DIR": "anchors"})
                        missing = {"SSL_CERT_FILE": "missing.pem"}
                        check(trust=missing, error="E_INVALID_CONFIG")
                        check("--ca-file", "ca.pem", trust=missing)
                        with serve(Proxy) as proxy:
                            proxy.destination = s.server_port
                            check(
                                "--ca-file",
                                "ca.der",
                                "--proxy",
                                f"http://127.0.0.1:{proxy.server_port}",
                            )
                        check(
                            "--ca-file", "ca.der", host="127.0.0.1", error="E_NETWORK"
                        )
                        check(error="E_NETWORK")
                    else:
                        check("--ca-file", "ca.der", error="E_NETWORK")
            print(
                kind,
                version.name,
                "private CA, SSL_CERT_FILE/DIR, CONNECT, hostname, unknown CA, expired, not yet valid passed",
            )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d, chdir(d):
        protocol()
        keep_alive()
        tls()
