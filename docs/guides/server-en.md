# HTTP server

[中文](server.md) · [English](server-en.md) · [README](../../README.en.md)

## HTTP API (itb serve)

Alongside the local CLI, `itb serve` provides a `/api/v1` HTTP API that calls domain packages directly rather than spawning CLI subprocesses. It is intended for trusted personal VPS deployments, not a WebUI, S3-management, workflow, or user-management service.

```bash
# Start the HTTP API (default http://127.0.0.1:8080)
./itb serve

# Custom listen address
./itb serve --addr 127.0.0.1:9000

```

### Feature scope

- **Image operations**: `compress`, `resize`, `crop`, `rotate`, `convert`, `grayscale`, `watermark`, `inspect`, `barcode/generate`, and `barcode/decode`
- **Not exposed**: S3 management, WebUI, workflows, user management, databases, or job queues

Barcode generation and decoding use `POST /api/v1/barcode/generate` / `decode` with multipart requests. Generation accepts `symbology`, `data` and options named after CLI flags and returns PNG. Decoding accepts an `input` upload and optional comma-separated `symbology`, returning `itb.barcode.decode.v1` JSON. Both reuse authentication, concurrency, timeout and upload limits, with planned dimensions and working memory checked before pixel allocation.

### Security boundary

The server binds to `127.0.0.1` by default. `ITB_API_TOKEN` is the required production Bearer token; use Nginx/Caddy to reverse proxy HTTPS traffic to localhost. `--no-auth` is only for local development and only permits loopback addresses.

<details>
<summary>Command options and HTTP API</summary>

| Option | Default | Description |
|------|--------|------|
| `--addr` | `127.0.0.1:8080` | Listen address |
| `--max-upload` | `64MiB` | Maximum multipart request size |
| `--max-pixels` | `50000000` | Maximum image pixel count (applies to uploads, watermark images, and planned output sizes) |
| `--max-dimension` | `16384` | Maximum image dimension (applies to uploads, watermark images, and planned output sizes) |
| `--max-concurrent` | `2` | Maximum concurrent image operations |
| `--max-working-bytes` | `512MiB` | Per-operation working-memory limit (including animation decoding and transforms, watermark, rotate, grayscale and barcode operations) |
| `--timeout` | `2m` | Per-image operation timeout |
| `--no-auth` | `false` | Disable authentication only for loopback development |

The API uses the `/api/v1` prefix, for example the health check:

```bash
curl http://127.0.0.1:8080/api/v1/health
```

Image endpoints accept `multipart/form-data` fields named after CLI long flags. Image results stream binary responses; inspect and barcode decoding return JSON. Barcode generation has no input upload. See the complete [API reference](api.md) and [VPS deployment guide](deployment.md).

Multipart field types are strictly validated: `input` must be a file upload, and only the watermark endpoint accepts auxiliary `image` and `font` files. All other options (such as grayscale `levels`, `quality`, `dither` and `to`) must be scalar fields. Wrong types return `400 invalid_argument` instead of silently falling back to defaults. Barcode generation accepts scalar fields only.

```bash
curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@photo.png' \
  -F 'to=webp' \
  -F 'quality=80' \
  https://itb.example.com/api/v1/convert -o photo.webp
```

</details>

<details>
<summary>Building from source</summary>

```bash
make help        # List local targets
make setup       # Resolve Go dependencies
make ci          # Install, check, run test-unit and build itb
make build       # Compile itb
make serve       # Build and start the HTTP API
make check       # Verify modules and run go vet
make test        # Run all tests with an isolated MinIO service
make coverage    # Write coverage.out without MinIO tests
make test-race   # Run the selected race tests
```

The local build embeds tools already present in `bins/`. For Linux, `make build-full` builds and checks the tools before compilation. See [Native tools](../agents/build-bins.md) for platform requirements.

</details>
