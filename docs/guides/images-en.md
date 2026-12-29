# Image processing and inspection

[中文](images.md) · [English](images-en.md) · [README](../../README.en.md)

For multi-frame GIF, animated WebP or APNG, see [Animation processing](animation-en.md). A `.png` target keeps the animation. Use `convert --frame 0` for a still.

## Compress images

Auto-detects the image format (PNG/JPEG or animation) and compresses it, keeping the original file by default:

```bash
# Compress a PNG (writes photo_compressed.png)
./itb compress photo.png

# Compress a JPEG (writes photo_compressed.jpg)
./itb compress photo.jpg

# Specify the output file
./itb compress photo.png compressed.png

# Overwrite the original (cannot be used with a destination path)
./itb compress --in-place photo.jpg

# Specify compression quality (1-100, default 80)
./itb compress -q 90 photo.jpg

# Machine-readable JSON output (contract itb.compress.v1)
./itb compress -q 80 source.png output.png --format json
```

Compression output uses **safe commit**: the result is staged to a temporary
file in the destination directory and, once the pipeline succeeds and the
output validates (non-empty, correct format), atomically renamed to the target
path. Any failure removes the temporary file — an existing destination stays
untouched and no partial content ever appears at the target path.

`--format json` emits the `itb.compress.v1` contract:

```json
{
  "schema_version": "itb.compress.v1",
  "input":  {"path": "source.png", "format": "png", "size": 120000, "sha256": "..."},
  "output": {"path": "output.png", "format": "png", "size": 80000, "sha256": "..."},
  "quality": 80,
  "processor": "pngquant+oxipng",
  "elapsed_ms": 123
}
```

For stills, `processor` is `pngquant+oxipng` (PNG) or `djpeg+cjpeg` (JPEG); the
input/output `sha256` is computed in a single streaming pass by the shared
`internal/filehash` package, with observable change detection on the input
side (a source modified mid-read fails with `E_SOURCE_CHANGED`).

<details>
<summary>Options & compression pipeline</summary>

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Input image file path |
| `[dst]` | `*_compressed.*` | Output path; appends `_compressed` to the original name when omitted |
| `--in-place` | `false` | Overwrite the input file (cannot be used with `[dst]`) |
| `-q, --quality` | `80` | Compression quality 1-100 |
| `--format` | `table` | Output format: `table` / `json` (JSON contract `itb.compress.v1`) |

**Compression pipeline**

- **PNG**: `pngquant` → `oxipng` (lossy + lossless, two-stage compression)
- **JPEG**: `djpeg` → `cjpeg` (libjpeg-turbo decode + encode)

</details>

## Crop images

Keep a region of the image by anchor and percentage.

```bash
# Keep the left 40% of the width
./itb crop --anchor left --width 40% a.jpg

# Keep the right 40% of the width
./itb crop --anchor right --width 40% a.jpg

# Keep the top-left 40% x 40% region
./itb crop --anchor top-left --width 40% --height 40% a.jpg

# Keep the center 40% x 40% region
./itb crop --anchor center --width 40% --height 40% a.jpg
```

<details>
<summary>Options & rules</summary>

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Input image path |
| `[dst]` | `*_cropped.*` | Output path; appends `_cropped` to the original name when omitted |
| `--anchor` | (required) | Crop anchor: `left` / `right` / `top` / `bottom` / `top-left` / `top-right` / `bottom-left` / `bottom-right` / `center` |
| `--width` | | Crop width as a percentage, e.g. `40%` |
| `--height` | | Crop height as a percentage, e.g. `40%` |

**Rules**

- Only the percentage format is supported, in the range `(0, 100]`
- `left` / `right` require `--width` and must not provide `--height`
- `top` / `bottom` require `--height` and must not provide `--width`
- `top-left` / `top-right` / `bottom-left` / `bottom-right` / `center` require both `--width` and `--height`

</details>

## Resize images

Resize by width/height, by percentage, or using different modes.

```bash
# Specify the width, scale proportionally
./itb resize --width 1200 photo.jpg

# Specify a box, preserve aspect ratio (fit)
./itb resize --width 1200 --height 630 --mode fit photo.jpg

# Specify a box and crop to fill
./itb resize --width 1200 --height 630 --mode fill --anchor top photo.jpg

# Scale by percentage
./itb resize --percent 50% photo.png
```

<details>
<summary>Options</summary>

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Input image path |
| `[dst]` | `*_resized.*` | Output path |
| `--width` | | Target width (pixels) |
| `--height` | | Target height (pixels) |
| `--percent` | | Scale exactly by percentage, e.g. `50%`; upscaling like `200%` works |
| `--mode` | `fit` | Resize mode: `fit` / `fill` / `stretch` |
| `--anchor` | `center` | Anchor for `fill` mode |
| `--filter` | `lanczos` | Resampler: `nearest` / `linear` / `mitchell` / `catmullrom` / `lanczos` |

**Rules**

- Either `--percent` or at least one of `--width` / `--height` must be provided
- `--percent` cannot be combined with `--width` / `--height`
- `fit` accepts a single dimension and preserves the aspect ratio
- `fill` requires both width and height
- `stretch` does not preserve the aspect ratio when both dimensions are given

**Choosing a resampler**

- `nearest`: fastest, no antialiasing; useful for pixel art and masks
- `linear`: fast bilinear interpolation with smooth output
- `mitchell`: Mitchell-Netravali cubic filter; smoother output with less ringing than Catmull-Rom
- `catmullrom`: sharp cubic filter with a good quality/performance balance
- `lanczos`: default high-quality filter for photographic images where maximum detail retention matters

</details>

## Rotate images

Rotate by any angle: positive angles rotate counter-clockwise, negative angles clockwise; exact `90/180/270` are interpolation-free, while arbitrary angles use bilinear interpolation and adjust the output canvas following imaging's rotated bounding-box rules, avoiding cropping the subject at common angles.

```bash
# 90 degrees counter-clockwise (writes photo_rotated.jpg)
./itb rotate --angle 90 photo.jpg

# 90 degrees clockwise
./itb rotate --angle -90 photo.jpg clockwise.jpg

# Arbitrary angle (canvas adjusts as needed; PNG keeps transparency)
./itb rotate --angle 45 transparent.png result.png

# Fractional angle
./itb rotate --angle 22.5 photo.webp rotated.webp
```

<details>
<summary>Options</summary>

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Input image file path (still or animated) |
| `[dst]` | `*_rotated.*` | Output path; appends `_rotated` to the original name when omitted |
| `--angle` | (required) | Rotation angle (degrees): positive = counter-clockwise, negative = clockwise; fractional values allowed, range `(-360, 360)` and must not be `0` |

</details>

Rotation semantics:

- Rotate the full animation canvas. Apply JPEG EXIF orientation before rotation
- Arbitrary angles adjust the output canvas following imaging's rotated bounding-box rules, avoiding cropping the subject at common angles; uncovered areas stay transparent for PNG/WebP and are flattened onto white for JPEG
- `<dst>` must not resolve to the same file as `<src>` (equivalent paths, hard links, and symlinks are rejected); the HTTP API exposes `rotate` as well

## Format conversion

Convert between `jpg/jpeg/png/webp`; the output format is determined only by the required `<dst>` extension. Animations also support `.gif` and `.apng`. The EXIF orientation of **JPEG** inputs is applied to the actual pixels during conversion (orientation metadata embedded in WebP files is not processed), and EXIF/GPS/XMP metadata is not carried over to the output.

**Input and orientation**. Transforms accept JPEG, PNG and WebP stills, multi-frame GIFs, animated WebP and APNG. JPEG orientation applies before size planning and pixel processing.

```bash
# Convert to WebP
./itb convert photo.png photo.webp

# Transparent PNG → JPG with a custom background color
./itb convert photo.png photo.jpg --background "#FFFFFF"

# Specify the output path
./itb convert photo.jpg output.png
```

Conversion semantics are fixed per target format:

| Target | quality | lossless | Alpha | background |
|--------|---------|----------|-------|------------|
| JPEG | applies | unsupported (error) | flattened onto the background | applies |
| PNG | ignored | always lossless (no extra effect) | preserved | ignored |
| WebP | applies (compression effort in lossless mode) | switches to lossless encoding | preserved (kept in both lossy and lossless modes) | ignored |

<details>
<summary>Options</summary>

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Input image path (still or animated) |
| `--frame` | — | Extract the displayed frame at a zero-based index |
| `<dst>` | (required) | Output path; its `.jpg` / `.jpeg` / `.png` / `.webp` / `.gif` / `.apng` extension determines the target format |
| `-q, --quality` | `80` | JPEG/WebP output quality; compression effort in lossless WebP mode; ignored for PNG |
| `--lossless` | `false` | Use lossless WebP encoding; PNG is always lossless, so this has no extra effect on PNG |
| `--background` | `#FFFFFF` | Background color for transparent areas when converting to JPEG (must be opaque) |

</details>

## Grayscale conversion

`grayscale <src> [dst]` converts stills and animations to opaque grayscale, applying JPEG EXIF orientation before background compositing, BT.601-style luma calculation and quantization. Dimensions stay unchanged. Output must not alias the input file.

```bash
itb grayscale photo.jpg
itb grayscale --levels 16 --dither fs photo.jpg eink.png
itb grayscale --levels 4 --dither ordered photo.png output.png
itb grayscale --background "#FFFFFF" transparent.webp output.png
itb resize --width 800 photo.jpg resized.png
itb grayscale --levels 16 --dither fs resized.png eink.png
```

| Option | Default | Description |
|--------|---------|-------------|
| `[dst]` | `<name>_grayscale.png` | Output path; extension selects the still or animated format |
| `--levels` | `256` | `2` / `4` / `16` / `256` gray levels |
| `--dither` | `none` | `none` / `fs` (serpentine Floyd–Steinberg) / `ordered` (4×4 Bayer); dithering requires fewer than 256 levels |
| `--background` | `#FFFFFF` | Opaque compositing background for every output format; accepts `#RGB` / `#RRGGBB` / `#RRGGBBAA` |
| `-q, --quality` | `90` | JPEG/lossy WebP quality, 1–100; encoding effort for lossless WebP, ignored for PNG |
| `--lossless` | `false` | Use lossless WebP; PNG is always lossless, JPEG rejects this flag |
| `--format` | `text` | `text` / `json`; controls failures only, success remains text; errors use existing `itb.error.v1` |

Defaults apply only when parameters are omitted; explicitly supplying `levels=0` or `quality=0` through CLI/API returns an argument error.

On Unix, new outputs use private permissions (0600, further restricted by umask); replacing an existing regular file preserves its permissions. Replacing a symlink keeps private permissions and leaves its target untouched. Failures retain the old file's content and permissions. Windows permissions follow the operating system's model.

Image-transform commands return CLI `E_INVALID_ARGUMENT` for unsupported input/output formats; barcode decoding retains its domain contract `E_FILE_READ` for invalid images. The grayscale HTTP endpoint returns `400 invalid_argument` for an invalid `to` parameter, `415 unsupported_format` for unsupported input media, and `500 internal_error` for server-side output creation, encoding, close or commit failures, without exposing internal paths.

Static PNG always uses single-channel Gray8: `--levels 16` restricts pixel values to 16 levels, without Gray4 packing. JPEG/WebP do not promise single-channel encoding, and lossy encoding may change quantized values; use PNG or lossless WebP to preserve the exact levels. Output is fully staged in the destination directory before replacement, preserving existing targets on pre-commit failures; Unix rename replacement is atomic, Windows does not guarantee atomicity.

For e-ink photos, try 16 levels + FS; try no dithering for text/comics. Resize before dithering so interpolation does not alter the discrete gray distribution, and check results on the target device. Defaults are 256 levels without dithering. Device profiles, brightness/contrast enhancement and hardware pixel packing are outside this command's scope.

## Watermark

Add text or image watermarks to images; text watermarks support two modes — position (single point) and repeated tile — while image watermarks support the position mode only. For image watermarks, `<dst>` must not alias the file passed to `--image`.

### Position watermark (position)

Adds a single watermark at the specified position. The text color (black/white) is chosen automatically based on background brightness, with an outline for readability.

```bash
# Default: bottom-right
./itb watermark -t "© Author" photo.jpg

# Specify the position
./itb watermark -t "Copyright" --position center photo.png

# Adjust opacity
./itb watermark -t "Author" --opacity 0.8 photo.png

# Specify the output path
./itb watermark -t "Author" photo.jpg output.jpg

# Image watermark
./itb watermark --image logo.png --scale 0.2 --position bottom-right photo.jpg
```

### Repeated tile watermark (repeat)

Text is tiled across the whole image, with adjustable rotation angle and spacing.

```bash
# Basic usage
./itb watermark -t "WATERMARK" --mode repeat photo.png

# Custom angle and opacity
./itb watermark -t "DRAFT" --mode repeat --angle 45 --opacity 0.3 photo.png

# Custom color
./itb watermark -t "CONFIDENTIAL" --mode repeat --color "#FF0000" photo.png
```

<details>
<summary>Options</summary>

**Common options**

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Input image path |
| `-t, --text` | Required unless using `--image` | Watermark text |
| `[dst]` | `*_watermarked.*` | Output path; appends `_watermarked` to the original name when omitted |
| `-m, --mode` | `position` | Watermark mode: `position` / `repeat` |
| `--color` | (auto) | Watermark color (`#RGB` / `#RRGGBB` / `#RRGGBBAA`); empty = auto black/white |
| `--opacity` | `0.5` | Opacity, range 0–1 |
| `--font-size` | `0` | Font size; `0` = computed from the image; max `4096` |
| `--font` | (auto) | Font file path; empty = auto-selects an available default font |
| `--image` | Required unless using `--text` | Image watermark path |
| `--scale` | `0.2` | Image watermark scale, relative to the shorter side of the base image |

**position mode options**

| Option | Default | Description |
|------|--------|------|
| `--position` | `bottom-right` | Position: `bottom-right` / `bottom-left` / `top-right` / `top-left` / `center` |
| `--margin` | `0.04` | Margin ratio, relative to the shorter side of the image; must be `>= 0` |

**repeat mode options**

| Option | Default | Description |
|------|--------|------|
| `--angle` | `30` | Rotation angle (degrees), range `-360` to `360` |
| `--space` | `0` | Tile spacing; `0` = auto-computed from font size |

</details>

## Image quality comparison

Read-only comparison of two images using objective quality metrics (PSNR / SSIM / MS-SSIM), implemented in pure Go with no external tools.

```bash
# Default: PSNR + MS-SSIM
./itb compare original.jpg compressed.jpg

# SSIM only
./itb compare original.jpg compressed.jpg --ssim

# All metrics
./itb compare original.jpg compressed.jpg \
  --psnr --ssim --ms-ssim
```

<details>
<summary>Options</summary>

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Reference image |
| `<dst>` | (required) | Image to compare |
| `--psnr` | - | Compute PSNR (peak signal-to-noise ratio in dB; `+Inf` when identical) |
| `--ssim` | - | Compute SSIM (structural similarity, standard 11×11 Gaussian window) |
| `--ms-ssim` | - | Compute MS-SSIM (fixed five scales; short edge must be ≥ 161 pixels) |

</details>

> When no metric flag is given, PSNR and MS-SSIM are computed by default; once any metric flag is provided, only the explicitly selected metrics are computed.

Comparison semantics:

- Compare two stills or two animations with identical timelines. JPEG EXIF orientation is normalized, so the comparison targets the actual visual pixels
- Both images must share identical logical dimensions (`1920×1080` vs `1280×720` fails immediately); there is no implicit resize / crop / pad
- `<src>` and `<dst>` are both read-only inputs; comparing a file with itself is a valid sanity check (prints `PSNR: +Inf dB`)
- SSIM requires both sides to be ≥ 11×11; MS-SSIM uses a fixed five-scale definition and requires a short edge ≥ 161 pixels — use `--psnr` or `--ssim` for smaller images
- Images with alpha use an itb-defined alpha-aware variant (premultiplied RGB plus A compared together); values are not expected to match third-party tools that compare RGB only
- Output order is fixed as PSNR, SSIM, MS-SSIM, for example:

```text
PSNR: 42.318274 dB
SSIM: 0.976391
MS-SSIM: 0.987423
```

This capability is exposed through the CLI only and is not part of the HTTP API.

## Image inspection

Read file info, content-recognition results, basic image info, detailed metadata, and file hash.

**Content recognition (since `itb.inspect.v3`)**: the format is recognized from
the **file content** (magic sniffing plus streamed XML parsing for SVG), never
from the extension. PNG / APNG / JPEG / GIF / WebP / BMP / TIFF / SVG are recognized:
BMP and TIFF are fully raster-decodable (via `golang.org/x/image`); SVG is
recognized as an image (`recognized=true`) but is **never raster-decoded**
(`decode_supported=false`) — that is a capability boundary, not corruption, and
SVG files without explicit width/height are valid. After recognition SVG gets a
**full XML structure validation** (parse to EOF, single root, no dangling
content): truncated or malformed SVG reports `error.structure_invalid` by
default and fails under `--strict`.

```bash
# Default table output; computes all hashes; prints detailed data
./itb inspect photo.jpg

# JSON output
./itb inspect --format json photo.jpg

# Print only sha256
./itb inspect --format plain photo.jpg

# Disable detailed data
./itb inspect --no-detail photo.jpg

# Skip hash computation
./itb inspect --no-hash photo.jpg

# Compute only selected algorithms (repeatable)
./itb inspect --hash sha256 --hash crc32 --no-detail --format json photo.jpg

# Check every frame of GIF, animated WebP and APNG files before upload
./itb inspect --strict --full-decode --format json image.png
```

<details>
<summary>Options</summary>

| Option | Default | Description |
|------|--------|------|
| `<src>` | (required) | Input image path |
| `--format` | `table` | Output format: `table` / `json` / `plain` (`plain` prints only the SHA-256) |
| `--no-detail` | `false` | Skip detailed metadata |
| `--detail` | `true` | Kept for compatibility (hidden from help); equivalent to not passing `--no-detail` |
| `--hash` | (all) | Compute only the specified algorithms (repeatable: `sha256` / `sha1` / `md5` / `crc32`); all are computed when omitted |
| `--no-hash` | `false` | Skip file hash computation (mutually exclusive with `--hash`) |
| `--strict` | `false` | Return an error immediately if image parsing fails |
| `--frames` | `false` | Decode all frames and report their individual timing and layout |
| `--full-decode` | `false` | Decode the entire image. Check every frame of GIF, animated WebP and APNG files and report the count on success |

</details>

Hashing is implemented by the shared `internal/filehash` package using a
**single streaming pass followed by change detection**: after hashing, the file
is re-checked (`os.SameFile` + size/modtime). If an observable change happened
during the read (in-place modification, replacement, or deletion), the command
fails with `E_SOURCE_CHANGED` instead of emitting a questionable digest;
malicious concurrent modifications that preserve size and modtime cannot be
detected. The `plain` output requires sha256 to be in the computed set
(combinations like `--hash crc32` are rejected as argument errors).

The JSON contract version is `itb.inspect.v3`. v3 adds the `content`
recognition object:

```json
{
  "content": {
    "format": "jpeg",
    "canonical_extension": ".jpg",
    "mime_type": "image/jpeg",
    "recognized": true,
    "decode_supported": true,
    "full_decode_supported": true,
    "extension_matches": true
  }
}
```

| Field | Description |
|------|------|
| `format` / `canonical_extension` / `mime_type` | Recognized canonical format name, canonical extension, and authoritative MIME (from the format registry); omitted when unrecognized |
| `recognized` | Whether the file content is recognized as a supported format (including SVG) |
| `decode_supported` | Whether a raster decoder exists; `false` for SVG (capability boundary, not corruption) |
| `full_decode_supported` | Whether `--full-decode` is supported; `false` for SVG (using it on SVG records a warning) |
| `extension_matches` | Whether the file extension matches the recognized format (aliases like `.jpeg`/`.tif` also match) |

Detection runs in three stages: **content recognition → structure validation
(`image.DecodeConfig`; SVG uses full XML structure validation instead) →
optional full decode**. Unrecognized content keeps the v2 behavior
(`error.decode_config_failed`, error under `--strict`); content recognized as
SVG whose document is structurally broken reports `error.structure_invalid`
(error under `--strict`).

The default check skips pixel decoding and can miss damage in later frames.
With `--full-decode`, `inspect` decodes every frame of GIF, animated WebP and APNG files.
If any frame fails to decode, `--strict` makes the command fail.
Without `--strict`, the result includes `warnings` and `full_decode_ok=false` and omits the partial count.

| Field | Description |
|------|------|
| `full_decode_ok` | Omitted if the decoder did not run. A full decode sets this field to `true` on success or `false` on failure |
| `frame_count` | Number of frames after a successful full decode of a GIF, animated WebP or APNG. Static WebP files omit this field |
| `animation_known` | Check before using `animated`. GIF requires full decoding. WebP uses VP8X. PNG uses the animation control chunk |
| `animated` | Animation state, meaningful only when `animation_known=true` |
