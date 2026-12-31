"""Upload explicitly selected files to a WebDAV collection."""
import argparse
import os
from base64 import b64encode
from http.client import HTTPException
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import quote, urlsplit
from urllib.request import Request, urlopen


def send(method, url, auth, data=None):
    try:
        request = Request(url, method=method, data=data)
        request.add_unredirected_header("Authorization", auth)
        if method == "PROPFIND":
            request.add_header("Depth", "0")
        if data is not None:
            request.add_header("Content-Length", str(os.fstat(data.fileno()).st_size))
            request.add_header("Content-Type", "application/octet-stream")
        with urlopen(request, timeout=120) as response:
            return response.status
    except HTTPError as error:
        error.close()
        return error.code
    except (OSError, HTTPException, ValueError):
        raise SystemExit(f"WebDAV {method} failed") from None


def upload(remote, files):
    directory = os.environ["WEBDAV_SERVER"].rstrip("/")
    user = os.environ["WEBDAV_USERNAME"]
    password = os.environ["WEBDAV_PASSWORD"]
    if not (directory and user and password):
        raise SystemExit("Missing WebDAV configuration")
    server = urlsplit(directory)
    if server.scheme not in ("http", "https") or not server.hostname or server.username or server.query or server.fragment:
        raise SystemExit("Invalid WebDAV server")
    parts = remote.strip("/").split("/")
    if any(part in ("", ".", "..") for part in parts):
        raise SystemExit("Invalid WebDAV directory")
    if not files or any(path.is_symlink() or not path.is_file() for path in files):
        raise SystemExit("Invalid WebDAV input files")
    auth = "Basic " + b64encode(f"{user}:{password}".encode()).decode()
    for part in parts:
        directory += "/" + quote(part, safe="")
        status = send("PROPFIND", directory + "/", auth)
        if status == 404:
            status = send("MKCOL", directory + "/", auth)
            if status == 405:  # A parallel job may have created it.
                status = send("PROPFIND", directory + "/", auth)
        if not 200 <= status < 300:
            raise SystemExit(f"WebDAV directory check failed (HTTP {status})")
    for path in files:
        with path.open("rb") as data:
            status = send("PUT", directory + "/" + quote(path.name, safe=""), auth, data)
        if not 200 <= status < 300:
            raise SystemExit(f"WebDAV upload failed (HTTP {status})")
        print(f"Uploaded {path.name} (HTTP {status})")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("remote")
    parser.add_argument("files", type=Path, nargs="+")
    args = parser.parse_args()
    upload(args.remote, args.files)
