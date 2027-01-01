# HTTP service

[中文](server.md) · [English](server-en.md) · [README](../../README.en.md)

## Start the service

Supply `ITB_API_TOKEN` through a secure environment. Run the service behind an HTTPS reverse proxy. Use Bearer authentication and keep tokens out of logs. Reserve `--no-auth` for local loopback development. Health checks require no authentication. See [deployment](deployment.md).

```sh
itb serve --addr 127.0.0.1:8080
```

## Operations

`GET /api/v1/health` returns `{"status":"ok"}`. Other operations use multipart `POST /api/v1/<operation>`. Choose `compress`, `resize`, `crop`, `rotate`, `convert`, `grayscale`, `watermark`, `inspect`, `barcode/generate` or `barcode/decode`. Use the CLI for sequence editing, quality comparison and S3.

HTTP v1 keeps `percent`, `mode`, `color`, `frame` and `symbology`. Lossless WebP uses `quality` for encoding effort. Do not send server paths, overwrite options or in-place requests. See [fields and responses](api.md).

```sh
API=http://127.0.0.1:8080/api/v1
curl -fsS "$API/health"
printf 'Authorization: Bearer %s\n' "$ITB_API_TOKEN" |
  curl -fsS --header @- -F 'input=@photo.jpg' -F strict=true -F full-decode=true "$API/inspect"
```

## Service limits

| Option | Default | Description |
| --- | --- | --- |
| `--addr` | `127.0.0.1:8080` | Listener address. |
| `--max-upload` | `64MiB` | Entire multipart request. |
| `--max-pixels` | `50000000` | Pixels per image including planned outputs and overlays. |
| `--max-dimension` | `16384` | Maximum side including barcodes. |
| `--max-concurrent` | `2` | Concurrent operations. |
| `--max-working-bytes` | `512MiB` | Estimated working set per operation. |
| `--timeout` | `2m` | From receiving the request body until the response is ready. |
| `--no-auth` | false | Loopback development only. |

The service streams results from separate temporary files. Downloads retain their concurrency slots. Working set estimates do not cap process memory. HTTP 429 means all slots are busy. After HTTP 504, operations can still hold resources until cleanup finishes.

## Build from source

See [Build and packaging (Chinese)](../agents/build.md) for prerequisites and packaging instructions for each platform.

```sh
cargo build --release --locked
./target/release/itb serve --help
```

On Unix, run `make test-integration` to build and test the server. The tests check HTTP operations, concurrency and resource limits on loopback. To test an existing trusted binary, run `make test-contracts ITB_RUST=/absolute/path/to/itb`. Keep the filename `itb` for the help text check. See [Verification and release (Chinese)](../agents/testing.md) for prerequisites and test coverage.
