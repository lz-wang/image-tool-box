# S3 storage

[中文](s3.md) · [English](s3-en.md) · [README](../../README.en.md)

## S3-compatible storage

S3 object/file operands use positional arguments: `upload <src> [key]`, `download <key> [dst]`, `stat/delete <key>`, and `list [prefix]`. Connection settings and execution behavior remain flags or `ITB_S3_*` environment variables.

Supports any S3-protocol-compatible storage: AWS S3, MinIO, Alibaba Cloud OSS, Tencent Cloud COS, etc.

Output convention: **stdout carries formal results only** (switch with
`--format table|json`; upload/download/stat/list JSON all carry a `schema_version`
contract — list uses `itb.s3.list.v2`), while
progress hints and diagnostics go to **stderr** — scripts can safely pipe stdout JSON.

### Machine-readable error contract (itb.error.v1)

When any command that requested `--format json` fails, stdout carries exactly one
`itb.error.v1` JSON document and stderr does not repeat the same error (non-JSON
mode is unchanged: error text goes to stderr):

```json
{
  "schema_version": "itb.error.v1",
  "operation": "s3.download",
  "error": {
    "code": "E_CHECKSUM_MISMATCH",
    "message": "downloaded content does not match the expected SHA-256",
    "retryable": false,
    "http_status": null,
    "provider_code": null
  }
}
```

Stable error code list:

| Code | Meaning |
|--------|------|
| `E_INVALID_ARGUMENT` | Invalid arguments (flag parse errors, operand count and flag combination conflicts, unsupported image formats) |
| `E_INVALID_CONFIG` | Incomplete connection configuration (endpoint/bucket, etc.) |
| `E_FILE_NOT_FOUND` | Local file does not exist |
| `E_FILE_READ` | Local file read failure (permissions, etc.) |
| `E_SOURCE_CHANGED` | Source file observably changed while being read |
| `E_OBJECT_NOT_FOUND` | Object does not exist |
| `E_BUCKET_NOT_FOUND` | Bucket does not exist |
| `E_ACCESS_DENIED` | Access denied (insufficient permissions) |
| `E_INVALID_CREDENTIALS` | Credentials missing, incomplete, or rejected by the provider (InvalidAccessKeyId/SignatureDoesNotMatch/ExpiredToken) |
| `E_TIMEOUT` | Operation or network timeout |
| `E_NETWORK` | Network communication failure |
| `E_THROTTLED` | Server-side throttling/overload (SlowDown, Throttling, etc.) |
| `E_CHECKSUM_MISMATCH` | Downloaded content does not match the expected SHA-256 |
| `E_TARGET_CONFLICT` | Target object exists and differs from the expected state |
| `E_UNSUPPORTED_CAPABILITY` | Provider does not support the required capability |
| `E_INCOMPLETE_LIST` | Listing could not be continued reliably |
| `E_NATIVE_DEPENDENCY` | A bundled native compressor is missing a runtime dynamic-library dependency (dyld load failure, missing glibc symbols); deterministic failure, not retryable, the message carries the tool name and a repair hint |
| `E_NATIVE_UNAVAILABLE` | A bundled native compressor cannot start (architecture mismatch, unusable executable); not retryable |
| `E_INTERNAL` | itb internal error |

Security boundary: S3 provider errors expose only the `http_status` and
`provider_code` fields with a fixed summary `message`; Authorization,
SecretAccessKey, SessionToken, signed URLs, and raw provider error text never
enter this output.

MinIO compatibility is continuously verified in CI: a real MinIO container
started via `docker run` in a step (GitHub Actions service containers do
not support container commands, so `server /data` cannot be passed) runs
the integration test (`internal/s3/minio_test.go`) covering
upload / stat / download / skip-existing / skip-unchanged / skip-matching /
metadata / cache-control / overwrite / verify / delete / list pagination /
conditional upload (If-None-Match) / expectation checks / local-copy reuse,
and path-style addressing.
CI sets `ITB_REQUIRE_MINIO=1` (strict mode: the test fails instead of
skipping when MinIO is unavailable). Local `go test` skips it when MinIO
is unreachable; point `ITB_TEST_MINIO_ENDPOINT` (and friends) at your own
instance to run it.
The MinIO-independent compiled-binary E2E (`internal/cmd/e2e_test.go`) locks
the inspect content-recognition contract (PNG/JPEG/GIF/WebP/BMP/TIFF/SVG plus
disguised and corrupted samples), the `itb.error.v1` single-JSON-document
stdout/stderr semantics, and compress never leaving partial output on failure.

### Environment variables

```bash
ITB_S3_ENDPOINT           # S3 endpoint URL
ITB_S3_ACCESS_KEY_ID      # Access Key ID
ITB_S3_SECRET_ACCESS_KEY  # Secret Access Key
ITB_S3_SESSION_TOKEN      # Session token for temporary credentials (optional)
ITB_S3_REGION             # Region (default us-east-1)
ITB_S3_BUCKET             # Bucket name (can omit -b)
ITB_S3_FORCE_PATH_STYLE   # Force path-style URL (true/false)
```

Priority: CLI flag > `ITB_S3_*` environment variables > defaults; environment variables satisfy the required checks for `--endpoint` / `--access-key` / `--secret-key` / `--bucket`.

For temporary credentials (access key + secret key + session token), prefer
injecting them all via environment variables so the session token never
lands in your shell history.

<details>
<summary>Common options</summary>

All S3 subcommands share the following options:

| Option | Default | Description |
|------|--------|------|
| `-e, --endpoint` | (required) | S3 endpoint URL (or `ITB_S3_ENDPOINT`) |
| `-a, --access-key` | (required) | Access Key ID (or `ITB_S3_ACCESS_KEY_ID`) |
| `-s, --secret-key` | (required) | Secret Access Key (or `ITB_S3_SECRET_ACCESS_KEY`) |
| `--session-token` | (empty) | Session token for temporary credentials (or `ITB_S3_SESSION_TOKEN`; prefer the env var) |
| `-r, --region` | `us-east-1` | Region |
| `-b, --bucket` | (required) | Bucket name (or `ITB_S3_BUCKET`) |
| `--force-path-style` | `false` | Force path-style URL (required by MinIO; or `ITB_S3_FORCE_PATH_STYLE`; auto-enabled for loopback / `:9000` endpoints) |
| `--max-attempts` | `3` | Maximum S3 API attempts per operation, including the first (AWS SDK standard retryer) |
| `--connect-timeout` | `30s` | Timeout for establishing the TCP connection |
| `--response-header-timeout` | `30s` | Timeout waiting for a response header (body transfer is not limited) |
| `--operation-timeout` | `0` (disabled) | Total duration limit for the whole operation (all list pages / upload + verify / download); an explicit limit may interrupt large transfers |

Network timeout notes: no total HTTP request timeout is set — large GET/PUT
transfer time depends on file size and network conditions;
`--response-header-timeout` only limits waiting for the response header, while
`--operation-timeout` applies to the whole operation (including the upload
snapshot and the `--verify` read-back) via context; `0` disables it.

</details>

### Upload file

```bash
# Upload a file to the bucket
./itb s3 upload -b my-bucket -e http://localhost:9000 photo.jpg

# Specify the object key (defaults to the file name)
./itb s3 upload -b my-bucket photo.jpg images/photo.jpg

# Specify the Content-Type
./itb s3 upload -b my-bucket --content-type application/json data.json

# Attach user metadata (key=value, repeatable; keys are lowercased, itb-sha256 is reserved)
./itb s3 upload -b my-bucket image.webp image/xx.webp \
  --metadata source-sha256=abc123 --metadata width=1920 --metadata height=1080

# Set standard HTTP response headers (stable-URL publishing)
./itb s3 upload -b my-bucket --cache-control no-cache image.webp

# Skip when an object with the same key already exists (one HEAD instead of a full upload)
./itb s3 upload -b my-bucket --skip-existing photo.jpg

# Skip only when content is unchanged (compares itb-sha256 metadata, not ETag)
./itb s3 upload -b my-bucket --skip-unchanged photo.jpg

# Skip (status reused) only when the remote object's complete state matches
./itb s3 upload -b my-bucket --skip-matching photo.jpg \
  --metadata source-sha256=abc123 --cache-control no-cache

# Immutable conditional upload (If-None-Match, for sha256/xxx-style keys)
./itb s3 upload -b my-bucket --if-exists verify original.png sha256/xxx.png

# Follow the PUT with one HEAD to verify the stored object matches this upload
./itb s3 upload -b my-bucket --verify photo.jpg
```

Every upload stores the local file's SHA-256 in object user metadata
(`x-amz-meta-itb-sha256`), which `--skip-unchanged` compares against;
the default behavior remains unconditional overwrite. `--skip-existing`,
`--skip-unchanged`, and `--skip-matching` are three mutually exclusive upload
strategies; combining any of them is rejected as a flag error.

**`--skip-matching` (complete state matching)**: skips (JSON `status=reused`)
only when the remote object's complete state matches this upload's
expectations. **SHA-256, Content-Length, and Content-Type** are always
compared; explicitly requested `--cache-control` / `--content-disposition` /
`--content-encoding` / `--metadata` must match too — with **requested subset
matching**: every requested metadata key must be present and equal, extra
remote metadata does not affect matching, and unspecified headers mean
"don't care", not "must be empty". Request contract: a hit is a single
`HEAD`; a miss is `HEAD → PUT` (plus a final `HEAD` with `--verify`, at most
two HEADs).

**`--if-exists verify` (immutable conditional upload)**: implemented with a
true conditional write (`PutObject IfNoneMatch="*"`) for "write only if
absent": when the object is absent the upload proceeds; when it exists the
provider answers 412 and itb HEADs the object and matches it against the full
expected state (`matchesExpectedState`, the same source of truth as
`--skip-matching`) — a match yields `status=reused`, a difference fails with
`E_TARGET_CONFLICT`. **The core is the provider's atomic conditional write;
it is never simulated with "HEAD + check + PUT"** (which has a TOCTOU race).
Concurrent conditional-write conflicts (AWS-defined 409
`ConditionalRequestConflict`) are registered as retryable with the SDK
retryer, and retries re-read the same stable snapshot; a provider that
explicitly does not support conditional headers (501 `NotImplemented`) fails
with `E_UNSUPPORTED_CAPABILITY` and is **never degraded automatically**.
The default `--if-exists replace` keeps unconditional overwrite.

**Stable snapshot semantics**: before uploading, the source file is copied to
a private temporary snapshot (0600, removed afterwards) whose SHA-256 is
computed in the same read, followed by observable change detection on the
source (`os.SameFile` + size/modtime). This guarantees the `itb-sha256`
metadata strictly matches the actual PUT body, SDK retries re-read the same
stable data, and any later change to the source never affects the in-flight
upload; if the source is modified/replaced/deleted during the snapshot, the
whole upload fails with `E_SOURCE_CHANGED` instead of uploading inconsistent
data. Content-Type is detected from the snapshot contents, while the extension
fallback still uses the original file name.

`--metadata` entries must be `key=value` (repeatable); keys are lowercased,
must be non-empty, and may not contain control characters. Duplicate keys
and the reserved key `itb-sha256` are rejected before any network request.

When `--content-type` is omitted, the MIME type is detected from the **file
content** (magic sniffing covers JPEG/PNG/GIF/WebP/PDF/ZIP/HTML/JSON/SVG);
the extension is only a fallback — an HTML error page renamed to `error.jpg`
uploads as `text/html`, not `image/jpeg`.

<details>
<summary>upload options</summary>

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Local file path |
| `[key]` | file name | Object key |
| `--content-type` | content-detected | Content type (explicit value is used verbatim) |
| `--metadata` | (empty) | Object user metadata `KEY=VALUE` (repeatable) |
| `--cache-control` | (empty) | Cache-Control response header (e.g. `no-cache`, `max-age=31536000`) |
| `--content-disposition` | (empty) | Content-Disposition response header |
| `--content-encoding` | (empty) | Content-Encoding response header |
| `--skip-existing` | `false` | Skip upload when the object key already exists |
| `--skip-unchanged` | `false` | Skip upload only when content is unchanged (compares itb-sha256 metadata) |
| `--skip-matching` | `false` | Skip only when the remote object's complete state matches (sha256/size/Content-Type + explicitly requested headers/metadata, `status=reused`) |
| `--if-exists` | `replace` | Write policy: `replace` (unconditional overwrite) / `verify` (immutable conditional upload via If-None-Match) |
| `--verify` | `false` | After PUT, issue one HEAD to verify remote size/Content-Type/HTTP headers/metadata match this upload |
| `--format` | `table` | Output format: `table` / `json` (JSON contract `itb.s3.upload.v2`) |

</details>

The `--format json` contract is `itb.s3.upload.v2` with a new `status` field:
`uploaded` / `skipped` (skip-existing or skip-unchanged hit) / `reused`
(complete state match, remote object reused); the legacy `skipped`/`reason`
fields are kept for compatibility.

Request contract of `--verify`: a plain upload is `PUT`; `--verify` makes it
`PUT → HEAD`; a `--skip-existing` hit is a single `HEAD` (a miss with
`--verify` is `HEAD → PUT → HEAD`); a `--skip-unchanged` hit is a single
`HEAD`. The HEAD check only proves the stored headers/metadata match — it is
**not** a body SHA-256 check; body integrity is covered by
`download --verify` / `--verify-sha256`.

Field semantics of a skipped JSON result: on a `--skip-existing` hit, `size`
carries the local input file's byte count (`sha256` was not computed and is
empty); on a `--skip-unchanged` hit, both `size` and `sha256` carry the exact
local file values.

### Download file

```bash
# Download a file
./itb s3 download -b my-bucket photo.jpg ./photo.jpg

# Without [dst], saves to the current directory using the last segment of the key (photo.jpg)
./itb s3 download -b my-bucket images/photo.jpg

# Verify while downloading (reads the object's itb-sha256 metadata, single pass)
./itb s3 download -b my-bucket --verify photo.jpg

# Verify against a known hash (provider-neutral integrity check; combinable with --verify)
./itb s3 download -b my-bucket --verify-sha256 "$SOURCE_SHA256" sha256/xxx /tmp/original.png

# Expected size and Content-Type validation
./itb s3 download -b my-bucket --expect-size 123456 \
  --expect-content-type image/png photo.jpg

# Reuse a provably identical local copy (skips GET, status=reused)
./itb s3 download -b my-bucket --verify-sha256 "$SOURCE_SHA256" \
  --if-exists verify sha256/xxx /tmp/original.png
```

Downloads stream into a temp file in the output directory and rename into place
on success; any failure (network interruption, write error, checksum mismatch)
removes the temp file, so the target path never holds a partial file. A hash
mismatch fails with `ErrChecksumMismatch` — this is the real body-integrity
check (upload `--verify` only checks headers/metadata). `--verify-sha256` must
be a valid SHA-256 digest (64 hex characters / 32 bytes); anything else fails
with `ErrInvalidSHA256` before any network request is made.

**Expectation checks**: `--expect-size` (pointer semantics — `0` is a valid
object size, not "unspecified") and `--expect-content-type` (comparison ignores
`; charset=...` parameters and case) are checked against the GET response
headers **before** the target file is created, and against the actual written
bytes after the download; any mismatch fails with `E_TARGET_CONFLICT`
(`ErrExpectationMismatch`) and leaves no file behind.

**Local reuse (`--if-exists verify`)**: the default `replace` always performs a
GET and overwrites (matching v0.9.x). `verify` skips the GET only when the
caller provides a verification basis (`--verify-sha256`, or `--verify`, which
first HEADs the remote itb-sha256): a local copy whose size/SHA-256 provably
matches is reused (JSON `status=reused`); a present-but-divergent copy fails
with `E_TARGET_CONFLICT`; a missing copy downloads normally. With no
verification basis at all it fails immediately with `E_INVALID_ARGUMENT` —
"the file exists" is never sufficient. Reuse never weakens verification:
`--verify` and `--expect-content-type` stay enforced on the reuse path (one
HEAD comparing the remote itb-sha256 / Content-Type; a remote metadata value
contradicting an explicit digest fails immediately); only `--verify-sha256`
(plus optional `--expect-size`) reuses with truly zero network access.

The `--format json` contract is `itb.s3.download.v2` with new `status`
(`downloaded` / `reused`) and `content_type` fields.

<details>
<summary>download options</summary>

| Option | Description |
|------|------|
| `<key>` | Object key (required) |
| `[dst]` | Local output path (defaults to the current directory, file name taken from the last segment of the object key) |
| `--verify` | Read the object's itb-sha256 metadata and compare the SHA-256 computed while streaming |
| `--verify-sha256` | Expected SHA-256 (64 hex characters), independent of object metadata |
| `--expect-size` | Expected object size in bytes (checked against response headers and actual bytes) |
| `--expect-content-type` | Expected Content-Type (parameter and case insensitive) |
| `--if-exists` | Policy when the target exists: `replace` (default, always GET and overwrite) / `verify` (reuse a provably identical local copy) |
| `--format` | Output format: `table` / `json` (JSON contract `itb.s3.download.v2`) |

</details>

### Delete object

```bash
# Delete an object (confirmation required)
./itb s3 delete -b my-bucket photo.jpg

# Force delete (no confirmation)
./itb s3 delete -b my-bucket -f photo.jpg
```

<details>
<summary>delete options</summary>

| Option | Description |
|------|------|
| `<key>` | Object key (required) |
| `-f, --force` | Force delete without confirmation |

</details>

### List objects

```bash
# List all objects
./itb s3 list -b my-bucket

# Filter by prefix
./itb s3 list -b my-bucket images/

# JSON output
./itb s3 list -b my-bucket --format json

# Full pagination: keep paginating until the listing is complete
./itb s3 list -b my-bucket image/ --all --format json

# Control the per-request page size and the total output limit
./itb s3 list -b my-bucket image/ --page-size 500 --limit 5000 --format json

# Resume a previous listing from its continuation token
./itb s3 list -b my-bucket image/ --continuation-token TOKEN --format json
```

By default list requests a single page (`MaxKeys` up to 1000, matching the
v0.9.x single-page behavior); only `--all` keeps paginating until the
traversal finishes.

The JSON contract version is `itb.s3.list.v2` (as of v2 the JSON output is a
structured object instead of a bare object array):

```json
{
  "schema_version": "itb.s3.list.v2",
  "bucket": "my-bucket",
  "prefix": "image/",
  "complete": true,
  "count": 2,
  "pages": 1,
  "next_continuation_token": "...",
  "objects": [
    {"key": "image/a.png", "size": 123, "last_modified": "...", "etag": "\"...\"", "storage_class": "STANDARD"}
  ]
}
```

`complete=true` only means **the traversal from this run's starting token
finished normally**:

- When a single-page listing has more server-side pages, or `--limit`
  truncates the output, `complete=false` and `next_continuation_token` is
  returned for `--continuation-token` resumption;
- `--limit` truncation happens on S3 request boundaries (the final request's
  `MaxKeys` shrinks to the remaining quota), so resuming never skips objects;
- If the server reports more objects but the continuation token is missing,
  repeated, or not advancing, the whole command fails with
  `E_INCOMPLETE_LIST` instead of returning a partial result;
- If any middle page request fails, the whole command fails and no partial
  JSON is emitted either.

<details>
<summary>list options</summary>

| Option | Default | Description |
|------|--------|------|
| `[prefix]` | | Object key prefix |
| `--page-size` | `1000` | `MaxKeys` per ListObjectsV2 request (1-1000); `--max-keys` is kept as a v0.9.x alias |
| `--all` | `false` | Keep paginating until the listing is complete (default: one page only) |
| `--limit` | `0` | Total object output limit (`0` = unlimited); truncated results set `complete=false` and carry a resumption token |
| `--continuation-token` | (empty) | Resume a previous listing from its token |
| `--format` | `table` | Output format: `table` / `json` / `plain` (JSON contract `itb.s3.list.v2`) |

</details>

### Stat object metadata

```bash
# Show full metadata of a single object (one HEAD request, no content transfer)
./itb s3 stat -b my-bucket images/photo.jpg

# JSON output
./itb s3 stat -b my-bucket --format json images/photo.jpg
```

stat always queries by the exact object key and never falls back to list
inference when the object does not exist. The returned metadata includes
Size, ETag, Content-Type, Storage Class, Cache-Control, Version ID and
user metadata.

`--format json` carries the machine-readable contract version
`schema_version: itb.s3.stat.v1`:

```json
{
  "schema_version": "itb.s3.stat.v1",
  "key": "...",
  "size": 123,
  "content_type": "...",
  "metadata": {}
}
```

Scripts should branch on `schema_version` instead of parsing terminal text.

<details>
<summary>stat options</summary>

| Option | Default | Description |
|------|--------|------|
| `<key>` | (required) | Object key |
| `--format` | `table` | Output format: `table` / `json` |

</details>

<details>
<summary>Cloud provider configuration examples</summary>

| Provider | Endpoint example | ForcePathStyle |
|---------|---------------|----------------|
| AWS S3 | `https://s3.amazonaws.com` | `false` |
| MinIO | `http://localhost:9000` | `true` |
| Alibaba Cloud OSS | `https://oss-cn-hangzhou.aliyuncs.com` | `false` |
| Tencent Cloud COS | `https://cos.ap-guangzhou.myqcloud.com` | `false` |

</details>
