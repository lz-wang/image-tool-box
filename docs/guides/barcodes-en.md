# Barcode generation and decoding

## Generate PNG

```sh
itb barcode encode qr 'https://example.org' --error-correction H --module-size 8 --border 4 -o qr.png --json
itb barcode encode code128 'ITB-123' --module-width 3 --module-height 90 -o labels/item.png
itb barcode encode code39 'BOX-42' --no-draw-text -o box.png
itb barcode encode ean13 690123456789 -o ean13.png
itb barcode encode ean8 1234567 -o ean8.png
```

Pass `TYPE DATA` in that order. Specify `-o`. The command creates parent directories. Only use `--if-exists replace` after approval. `--json` still reports `itb.barcode.generate.v1`.

| Option | Default | Description |
| --- | --- | --- |
| `--error-correction` | M | QR correction level L, M, Q or H. |
| `--module-size` | 10 | QR module side in pixels. |
| `--border` | 4 | QR quiet zone in modules. Zero is valid. |
| `--module-width` / `--module-height` | 2 / 80 | Linear module width and bar height in pixels. |
| `--no-draw-text` | false | Hide the text below linear bars. |

QR accepts UTF-8. Code128 accepts 1 to 80 ASCII characters. Use standard uppercase characters for Code39. EAN13 and EAN8 accept 12 and 7 digits respectively. You can append a valid check digit. Keep leading zeros.

## Decode and check

```sh
itb barcode decode qr.png --json
itb barcode decode labels/item.png --type code128 --type code39 --json
itb barcode decode ean13.png --type ean13 --json
```

- Static JPEG, PNG and WebP use EXIF orientation and a white background before grayscale conversion. For animations, first extract a still with `anim frame`. The five formats above plus the decode-only `micro-qr` and `rmqr` are active by default. Repeat `--type` to narrow the search.
- `itb.barcode.decode.v1` returns `input` and `codes`. Each result includes `text`, `symbology` and `points`. Corners follow clockwise order in the oriented image. Identical data can occur at different positions. An empty array means no detection. Decode generated images to check the data.
- CLI decoding allows 32,768 pixels per side and 67,108,864 pixels overall. The working budget is 512 MiB. Large progressive JPEGs can need 64 MiB of additional temporary storage. HTTP limits also apply to the service.
