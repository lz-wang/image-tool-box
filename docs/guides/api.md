# HTTP API

`itb serve` exposes a trusted, versioned image-processing API at `/api/v1`.
The service has no S3, sequence editing, quality comparison or user management endpoints.

With authentication enabled, all image operations require `Authorization: Bearer $ITB_API_TOKEN`. `GET /api/v1/health` does not require authentication and returns `{"status":"ok"}`.

Use `multipart/form-data` for each POST. The table below defines the fields. HTTP v1 retains `percent`, `mode`, `frame`, `color` and `symbology` after the CLI changes in v0.13.0. Do not substitute CLI flags. Image downloads include `Content-Disposition`, `X-ITB-Input-Size`, `X-ITB-Output-Size` and `X-ITB-Operation`. Inspection and barcode decoding return JSON.

Each scalar field allows 4 KiB, except `text`, which allows 16 KiB. Larger fields return `413 payload_too_large`. The server assigns temporary filenames independently of client filenames.

Send `input` as a file except for barcode generation, which accepts only scalar fields. Only `watermark` accepts additional file fields `image` and `font`. All other fields must be scalar. Wrong types return `400 invalid_argument`. Never send server paths, CLI output options or in-place flags.

## Operations

| Endpoint | Multipart fields |
| --- | --- |
| `POST /api/v1/compress` | `input`, `quality` (default `80`) |
| `POST /api/v1/resize` | `input`, `width`, `height`, `percent`, `mode`, `anchor`, `filter` |
| `POST /api/v1/crop` | `input`, `anchor`, `width`, `height` |
| `POST /api/v1/rotate` | `input`, `angle` |
| `POST /api/v1/convert` | `input`, `to`, `quality`, `lossless`, `background`, `frame` |
| `POST /api/v1/grayscale` | `input`, `levels`, `dither`, `background`, `to`, `quality`, `lossless` |
| `POST /api/v1/watermark` | `input`, `text`, `image`, `mode`, `color`, `space`, `angle`, `opacity`, `font`, `font-size`, `position`, `margin`, `scale` |
| `POST /api/v1/inspect` | `input`, `detail`, `no-detail`, `no-hash`, `strict`, `full-decode`, `frames` |
| `POST /api/v1/barcode/generate` | `symbology`, `data`, `error-correction`, `module-size`, `border`, `module-width`, `module-height`, `no-draw-text` (no file upload) |
| `POST /api/v1/barcode/decode` | `input`, optional comma-separated `symbology` |

With `strict` absent or false, inspection can return HTTP 200 with `error` or `warnings`. Use `strict=true` for validation. Set `detail=false` or `no-detail=true` to omit detail. An opaque RGB image reports no alpha channel.

`full-decode=true` decodes the entire image, including every frame of a GIF, animated WebP or APNG.
The `itb.inspect.v3` response reports `image.frame_count` for these formats only after all frames pass.
Check `image.animation_known` before using `image.animated`. The response omits `image.full_decode_ok` if the decoder did not run.
With `strict=true`, a decoding failure returns HTTP 400. Otherwise, a full decode failure produces `warnings` and `image.full_decode_ok=false`.

For resize, send integer `width` and `height` or a percentage such as `percent=50%`. For crop, send percentages such as `width=47%`. Use integers for quality, watermark angle, space and font size. Rotation angle, opacity, margin and scale support decimals. Use `true`, `false`, `1` or `0` for booleans.

For `resize`, `filter` accepts `nearest`, `linear`, `mitchell`, `catmullrom` or `lanczos`. The default is `lanczos`. Choose `mode=fit`, `fill` or `stretch` for two dimensions.

### Animations

`resize`, `crop`, `rotate`, `convert`, `grayscale`, `watermark` and `compress` process multi-frame GIF, animated WebP and APNG. For animated conversion or grayscale, use `to=gif`, `webp`, `apng` or `png`. Both PNG targets produce APNG. For a still, send a zero-based `frame` and a still target to `convert`. For example, `frame=0` and `to=jpeg` select the first displayed frame. An animated logo or single-frame GIF can fail with `415 unsupported_format`.

For inspection, `frames=true` enables full decoding and adds frame timing, positions, blend and disposal information. See [animation processing](animation-en.md) for limits, rounding and compression behavior.

### Still images

Transforms accept JPEG, PNG and WebP stills. JPEG and WebP transforms apply EXIF orientation before geometric operations. File contents take precedence over misleading filenames. Same-format operations retain the case of a matching extension. Conversion requires a supported `to` field. A missing, empty or unsupported value returns `415 unsupported_format`. Use at most one leading dot. Use an opaque `background` for JPEG conversion. Other conversion targets ignore this field.

Rotation uses degrees between −360 and 360, excluding zero and both endpoints. Positive angles rotate counterclockwise. Right angles require no resampling. Other angles can enlarge the canvas. PNG and WebP retain transparent corners. JPEG uses a white background. Inputs or outputs over the limits return `413 image_too_large`.

Unknown fields, duplicate fields and legacy `file`, `watermark` or `options` fields return HTTP 400.

### Grayscale conversion

An empty or omitted grayscale `to` selects PNG. Unsupported targets return `400 invalid_argument`. Unsupported input media return `415 unsupported_format`. Internal storage and encoding errors return `500 internal_error`.

The defaults for `levels` and `quality` are 256 and 90 respectively. Zero or an empty value for either field returns `400 invalid_argument`.

Grayscale preserves dimensions. It composites onto an opaque background before luma conversion. The default is white. Choose 2, 4, 16 or 256 levels. The default dither is `none`. For fewer than 256 levels, choose `fs` or `ordered` to enable dithering.

Still targets include `png`, `jpg`, `jpeg` and `webp`. Static PNG uses Gray8 at every level count. Lossy encoding can change the levels. Quality accepts 1–100. For lossless WebP, HTTP uses `quality` for encoder effort. JPEG rejects `lossless=true`. The default attachment name is `<name>_grayscale.png`.

The grayscale working estimate includes 12 bytes per pixel and 16 × (width + 2) bytes for FS row buffers. Animations require a separate canvas estimate.

```bash
curl --fail-with-body -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@photo.jpg' -F 'levels=16' -F 'dither=fs' -F 'to=png' \
  "$API/grayscale" -o eink.png
```

### Barcode generation and decoding

Generation requires `symbology` and `data`. Choose `qr`, `code128`, `code39`, `ean13` or `ean8`. Only decoding supports `micro-qr` and `rmqr`. See [barcode options and defaults](barcodes-en.md) for input restrictions, dimensions and checksums.

Generation returns the PNG attachment `barcode.png`. Headers include `X-ITB-Operation: barcode.generate`, `X-ITB-Barcode-Symbology`, `X-ITB-Input-Size: 0` and `X-ITB-Output-Size`. The service checks the planned size before rendering.

Decoding accepts static JPEG, PNG and WebP. It normalizes orientation and composites on white. The default search includes all seven formats. Restrict it with `symbology=qr,micro-qr,rmqr`, for example. The `itb.barcode.decode.v1` response contains `input` and `codes`. The input path is the sanitized client filename. Each code includes `text`, `symbology` and four clockwise `points`. Multiple positions can have the same text. No detection returns HTTP 200 with `codes: []`.

The HTTP limits apply to both operations. Decoding also limits inputs to 67,108,864 pixels and 32,768 pixels per dimension. Limit failures return `413 image_too_large`.

```bash
curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'symbology=qr' -F 'data=https://example.com' \
  -F 'error-correction=H' -F 'module-size=8' \
  "$API/barcode/generate" -o code.png

curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@code.png' -F 'symbology=qr,micro-qr,rmqr' \
  "$API/barcode/decode"
```

### Examples

```bash
export ITB_API_TOKEN='replace-with-a-long-random-token'
API=https://itb.example.com/api/v1

curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@photo.jpg' \
  -F 'width=1920' \
  -F 'height=1080' \
  -F 'mode=fill' \
  -F 'anchor=center' \
  -F 'filter=lanczos' \
  "$API/resize" -o result.jpg

curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@photo.png' \
  -F 'to=webp' \
  -F 'quality=80' \
  "$API/convert" -o photo.webp

curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@photo.jpg' \
  -F 'text=Confidential' \
  -F 'mode=repeat' \
  -F 'opacity=0.35' \
  "$API/watermark" -o watermarked.jpg

curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@photo.png' \
  -F 'angle=45' \
  "$API/rotate" -o rotated.png

curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@photo.jpg' \
  -F 'detail=true' \
  "$API/inspect"
```

## Errors and limits

Error responses use this JSON structure.

```json
{
  "error": {
    "code": "invalid_argument",
    "message": "invalid image or multipart parameters"
  }
}
```

Codes are `invalid_argument`, `missing_input`, `unsupported_format`, `payload_too_large`, `image_too_large`, `unauthorized`, `busy`, `timeout`, `not_found`, `method_not_allowed`, and `internal_error`. Router-level errors (unknown routes, wrong methods) use the same JSON shape.

The defaults allow 64 MiB per request, 50 million pixels per image and 16,384 pixels per side. The estimated working set defaults to 512 MiB per operation. Two operations can run concurrently. The default timeout is two minutes.

HTTP 413 signals a request or image limit. HTTP 429 means all slots are busy. HTTP 504 signals a timeout. Processing can retain a slot until cancellation completes. Downloads also retain their slots until completion or disconnect.

The service checks inputs, planned outputs and watermark dimensions. `--max-working-bytes` controls admission estimates for each operation. It does not cap total process memory.

### Example server configuration

```bash
itb serve \
  --addr 127.0.0.1:8080 \
  --max-upload 64MiB \
  --max-pixels 50000000 \
  --max-dimension 16384 \
  --max-concurrent 2 \
  --timeout 2m
```
