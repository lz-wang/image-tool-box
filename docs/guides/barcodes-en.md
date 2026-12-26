# Barcodes

[中文](barcodes.md) · [English](barcodes-en.md) · [README](../../README.en.md)

## Barcode generation and decoding

```bash
itb barcode generate qr 'https://example.com' code.png --format json
itb barcode generate code128 ABC123 label.png --module-width 2 --module-height 80
itb barcode decode code.png --symbology qr --symbology micro-qr --symbology rmqr --format json
```

Generation supports `qr/code128/code39/ean13/ean8`; `micro-qr/rmqr` are decode-only. Generation uses pure Go and requires a `.png` destination. Missing parent directories are created automatically. A complete PNG is staged in the destination directory before committing; output PNG permissions on Unix are set to `0644`. Atomic no-clobber is the default. Replacing an existing file requires `--force`: same-directory rename is atomic on Unix, while Windows replacement is not guaranteed to be atomic. Failures clean up staged files and leave no partial output. Dimensions use integer pixels, with no DPI, millimeter or system-font dependency.

| Symbology | Generation input | Decode |
|------|----------|------|
| `qr` | UTF-8 text, L/M/Q/H error correction | ✅ |
| `micro-qr` / `rmqr` | Generation unsupported | ✅ |
| `code128` | 1–80 ASCII characters | ✅ |
| `code39` | Uppercase A–Z, 0–9, space and `-.$/+%`, without checksum | ✅ |
| `ean13` | 12 digits with computed checksum, or validated full 13 digits | ✅ |
| `ean8` | 7 digits with computed checksum, or validated full 8 digits | ✅ |

<details>
<summary>Barcode options, dimensions and JSON contracts</summary>

| Option | Default | Description |
|------|--------|------|
| `--error-correction` | `M` | QR: `L/M/Q/H` |
| `--module-size` | `10` | QR module side length in pixels |
| `--border` | `4` | QR quiet zone per side in modules; `0` allowed |
| `--module-width` | `2` | Narrowest linear module width in pixels |
| `--module-height` | `80` | Linear bar height in pixels, excluding text and margins |
| `--no-draw-text` | `false` | Omit fixed-font text below linear codes |
| `--force` | `false` | Replace an existing generation target after complete staging (atomic on Unix; not guaranteed on Windows) |
| `--symbology` | All seven | Repeatable decode filter; generation uses an operand |
| `--format` | `table` | CLI success output: `table/json` |

QR output side length is `(matrix modules + 2 × border) × module-size`. Linear codes are centered with at least a ten-module quiet zone on each horizontal side and 10 px top/bottom margins. Text is enabled by default, uses the embedded `basicfont.Face7x13`, and adds 20 px to the height. Output width is the larger of the barcode width (including quiet zones) and the complete text width (with 10 px margins on each side), so long text is not clipped. For EAN, `data` preserves caller input while `encoded_text` contains the actual code including its checksum.

```json
{
  "schema_version": "itb.barcode.generate.v1",
  "symbology": "ean13",
  "data": "690123456789",
  "encoded_text": "6901234567892",
  "draw_text": true,
  "output": {"path": "label.png", "format": "png", "width": 230, "height": 120, "size_bytes": 1234}
}
```

`size_bytes` varies with the encoded output; QR results also contain `error_correction`, `module_size` and `border`. Generation has a 512 MiB working-memory bound.

Decoding accepts JPEG/PNG/WebP, normalizes JPEG EXIF Orientation and composites transparent regions onto white before scanning. All seven formats are searched by default and multiple codes are returned; identical text at different positions remains separate. Coordinates use pixels from the top-left of the normalized input, in top-left, top-right, bottom-right, bottom-left order. Inputs are limited to 64 Mi pixels and 32768 px per dimension.

```json
{
  "schema_version": "itb.barcode.decode.v1",
  "input": {"path": "code.png", "width": 290, "height": 290},
  "codes": [{"text": "hello", "symbology": "qr", "points": [{"x":40,"y":40},{"x":250,"y":40},{"x":250,"y":250},{"x":40,"y":250}]}]
}
```

No detected codes is still success and returns `"codes": []`; damaged images, invalid symbologies and unavailable readers fail. CLI failures with `--format json` use `itb.error.v1`, exactly one JSON document on stdout with no duplicate on stderr. See `itb barcode generate --help` / `decode --help` for full constraints.

`internal/nativebin` manages lazy extraction and SHA-256 caching of embedded tools. Decoding uses an embedded ZXing-C++ v3.1.1 reader, without Python, uv, CGO or a separately deployed ZXing file. Release archives still contain only `itb`.

</details>
