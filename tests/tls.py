"""Real handshakes with private test roots. Never install those roots."""

import http.server
import select
import socket
import subprocess as sp
from pathlib import Path


def openssl(*args):
    sp.run(["openssl", *args], check=True, capture_output=True)


def chain(kind):
    key = (
        ["-newkey", "rsa:2048"]
        if kind == "RSA"
        else ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256"]
    )
    openssl(
        "req",
        "-x509",
        "-nodes",
        *key,
        "-subj",
        "/CN=Probe Root",
        "-days",
        "2",
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-keyout",
        "ca.key",
        "-out",
        "ca.pem",
    )
    openssl("x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der")
    openssl(
        "req",
        "-new",
        "-nodes",
        *key,
        "-subj",
        "/CN=localhost",
        "-keyout",
        "leaf.key",
        "-out",
        "leaf.csr",
    )
    Path("index").write_text("")
    Path("index.attr").write_text("unique_subject = no\n")
    Path("serial").write_text("01\n")
    Path("ca.cnf").write_text(
        "[ca]\ndefault_ca=local\n[local]\ndatabase=index\nserial=serial\n"
        "certificate=ca.pem\nprivate_key=ca.key\nnew_certs_dir=.\ndefault_md=sha256\n"
        "policy=policy\nx509_extensions=ext\n[policy]\ncommonName=supplied\n"
        "[ext]\nsubjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\n"
    )
    for name, year in [("valid", None), ("expired", "2001"), ("future", "2099")]:
        dates = (
            ["-days", "1"]
            if not year
            else ["-startdate", year + "0101000000Z", "-enddate", year + "0201000000Z"]
        )
        openssl(
            "ca",
            "-batch",
            "-notext",
            "-config",
            "ca.cnf",
            "-in",
            "leaf.csr",
            *dates,
            "-out",
            name,
        )


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(204)
        self.end_headers()

    def log_message(self, *args):
        pass


class Proxy(Handler):
    def do_CONNECT(self):
        if self.path != f"localhost:{self.server.destination}":
            self.send_error(403)
            return
        with socket.create_connection(
            ("127.0.0.1", self.server.destination), timeout=3
        ) as origin:
            self.send_response(200)
            self.end_headers()
            while True:
                ready, _, _ = select.select([origin, self.connection], [], [], 3)
                if not ready:
                    return
                for source in ready:
                    data = source.recv(65536)
                    if not data:
                        return
                    (origin if source is self.connection else self.connection).sendall(
                        data
                    )
