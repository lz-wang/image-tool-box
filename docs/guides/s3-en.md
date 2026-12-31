# S3-compatible storage

## Connection settings

`itb s3` operates only through the CLI. Inject credentials through a secure environment. Keep keys, signatures, session tokens and signed URLs out of logs. Options take precedence over environment variables. Check the endpoint, bucket and key. Use these examples only in an approved isolated bucket with a new prefix.

| Option | Default | Description |
| --- | --- | --- |
| `-e` / `--endpoint` | `ITB_S3_ENDPOINT` | Required. Include scheme, host and optional port. |
| `-b` / `--bucket` | `ITB_S3_BUCKET` | Required. |
| `-r` / `--region` | `ITB_S3_REGION` | Defaults to `us-east-1`. |
| `-a` / `--access-key` | `ITB_S3_ACCESS_KEY_ID` | Required. |
| `-s` / `--secret-key` | `ITB_S3_SECRET_ACCESS_KEY` | Required. |
| `--session-token` | `ITB_S3_SESSION_TOKEN` | For temporary credentials. |
| `--force-path-style` | `ITB_S3_FORCE_PATH_STYLE` | Loopback or port 9000 selects path style. Other endpoints default to virtual hosts. |
| `--ca-file` | `ITB_S3_CA_FILE` | Trust only the specified PEM or DER root. |
| `--proxy` | `ITB_S3_PROXY` | Use an HTTP CONNECT proxy without authentication for HTTPS. |

The default uses system trust, including the system trust policy on macOS. `SSL_CERT_FILE` or `SSL_CERT_DIR` selects alternative roots. Only loopback endpoints allow HTTP. Redirects fail. Select an HTTPS endpoint for your region, such as `https://s3.amazonaws.com`. For local isolation, use `http://127.0.0.1:9000`.

## Upload and replacement

```sh
key="${TEST_PREFIX:?}photo.png"
itb s3 put photo.png "$key" --content-type image/png --metadata source=demo --cache-control 'public, max-age=3600' --verify --json
itb s3 stat "$key" --json
itb s3 put photo.png "$key" --content-type image/png --metadata source=demo --cache-control 'public, max-age=3600' --if-exists verify --json
```

Set `TEST_PREFIX` to a new prefix ending in `/`. Omit the key to use the filename. Specify it to avoid naming conflicts. `stat` sends HEAD for the exact key. Read size, content type and metadata from `itb.s3.stat.v1`.

| `put --if-exists` | Existing object |
| --- | --- |
| `fail` | Reject by default. |
| `skip` | Skip without checking contents. |
| `verify` | Reuse only if size, digest, type and requested headers match. Fail on differences. |
| `replace` | Overwrite only with approval. Optional skip policies follow. |

- Use `fail` or `verify` for immutable originals. Check atomic conditional writes on isolated objects first. Creation uses conditional PUT. Never switch automatically to `replace` after a conflict.
- Reserve `replace` for replaceable documents. `--skip-unchanged` compares only `itb-sha256`. `--skip-matching` checks full state and allows metadata refresh. Choose at most one with `replace`.
- Repeat `--metadata key=value` for more fields. Reserve `itb-sha256` for the program. Use `--content-type`, `--cache-control`, `--content-disposition` and `--content-encoding` with printable ASCII values. After upload, `--verify` checks size, type, metadata and specified headers with HEAD. It does not download the file.
- `itb.s3.upload.v2` reports `uploaded`, `skipped` or `reused` in `status`. A skip cannot establish equality. Do not use ETag as SHA-256.

## Check downloads and reuse local copies

```sh
itb s3 get "$key" -o copy.png --verify --expect-content-type image/png --json
itb s3 get "$key" -o copy.png --if-exists verify --verify-sha256 "${EXPECTED_SHA256:?}" --expect-size "${EXPECTED_BYTES:?}" --json
```

- Without `-o`, the last key component supplies a safe filename. The default is `fail`. Only `--if-exists replace` permits overwrite. `--if-exists verify` requires matching evidence for reuse. `itb.s3.download.v2` reports `downloaded` or `reused`.
- `--verify` checks downloaded bytes against remote `itb-sha256`. `--verify-sha256` uses an independent trusted hash. `--expect-size` uses bytes. Local reuse can work offline with a trusted digest alone. Remote hash or type checks require HEAD.

## Listing and pagination

```sh
itb s3 list "$TEST_PREFIX" --json
itb s3 list "$TEST_PREFIX" --all --page-size 100 --limit 500 --json
itb s3 list "$TEST_PREFIX" --continuation-token "${NEXT_TOKEN:?}" --json
itb s3 list "$TEST_PREFIX" --plain
```

The default lists one page. `--page-size` accepts 1–1,000 and defaults to 1,000. `--all` continues across pages. `--limit` caps the total count. The default 0 means unlimited. Use batches for large buckets because results accumulate in memory. Check `count`, `pages` and `complete` in `itb.s3.list.v2`. Resume with `next_continuation_token`. `--plain` prints one key per line. Use `--json` for keys with newlines.

## Deletion and errors

Delete only a single literal key with explicit approval. Check the bucket and key. Use `itb s3 rm "$key"` interactively. Non-interactive deletion requires `--yes`. Use this example only on the test object you created. Success reports use `itb.s3.delete.v1`.

```sh
itb s3 rm "${key:?}" --yes --json
```

`--max-attempts` defaults to 3 including the first request. `--connect-timeout` and `--response-header-timeout` default to 30s. `--operation-timeout` includes verification and paging. Zero means unlimited by default. One operation can reuse connections. Read `error.code` and `error.retryable` in `itb.error.v1`. Check remote state after a write timeout.
