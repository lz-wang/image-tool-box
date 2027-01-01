# Image processing, inspection and quality

## CLI

v0.13.0 changes the CLI. Use this table to migrate scripts. HTTP v1 keeps its original form fields.

| v0.12.x | v0.13.0 |
| --- | --- |
| `itb version` | `itb --version` |
| `--format json` / `--format plain` | `--json` / `--plain` |
| `itb compress a.jpg b.jpg` | `itb compress a.jpg -o b.jpg` |
| `resize --percent 50%` | `resize --scale 50%` |
| `resize --width 640 --height 480 --mode fill` | `resize --size 640x480 --fit fill` |
| `convert --lossless -q 80` | `convert --lossless --effort 80` |
| `watermark --color` | `watermark --text-color` |
| `compare --psnr --ssim` | `compare --metrics psnr,ssim` |
| `animation extract --frame 0` / `convert --frame 0` | `anim frame --index 0` |
| `animation extract --time 1s` | `anim frame --at 1s` |
| `barcode generate --force` | `barcode encode --if-exists replace` |
| `s3 upload` / `s3 download` / `s3 delete` | `s3 put` / `s3 get` / `s3 rm` |

### Input and output

- Use regular JPEG, PNG or WebP files. Limits are 16,384 pixels per side and 50 million pixels in total. CMYK JPEG fails. WebP input has a 256 MiB limit. Lossy WebP allows 16,383 pixels per side. See [animations](animation-en.md).
- Transforms apply JPEG and WebP EXIF orientation to pixels. Static re-encoding removes metadata. Only PNG-to-PNG `convert` preserves 16-bit samples. Other transforms use 8-bit channels.
- Specify the destination with `-o FILE` or `--output FILE`. The extension selects the format. Existing targets fail by default. Use `--if-exists replace` only to replace another writable regular file. On Windows, close applications that use it first.
- Outputs must differ from inputs, watermarks and fonts. Hard-link aliases and symlink targets fail. The program stages and checks output in the destination directory. Only `compress --in-place` can replace its input.

### Terminal output

By default, stdout shows the operation status and labeled values. Long paths wrap at the terminal width. Narrow screens retain the full path. Pipes and redirected files keep the selected format without terminal wrapping.

- `--color auto` checks stdout and stderr separately for a terminal. Setting `NO_COLOR` or `TERM=dumb` disables automatic color. Use `--color always` to force color or `--color never` to disable it.
- In normal mode, diagnostics and `--verbose` messages go to stderr. Slow operations can show progress on an interactive stderr. Use `--no-progress` to suppress progress.
- `--quiet` suppresses success reports for completed writes. Queries still return results. Do not combine `--quiet` with `--verbose`.

### Machine output

`--json` writes one JSON object to stdout, including on operation errors. JSON contains no color codes or progress messages. Capture stdout and stderr separately. Paths must support UTF-8. Only `inspect` and `s3 list` accept `--plain`. Do not combine it with `--json`.

Check the exit code, then read `schema_version`. Ordinary transforms use `itb.<command>.v1`, such as `itb.resize.v1`. Successful reports include `input`, `output`, `encoder`, `width`, `height` and `elapsed_ms`.

| Exit | Meaning |
| --- | --- |
| 0 | Success. Check `error` and `warnings` on non-strict inspection. |
| 1 | Failure. Read `error.code` and `error.retryable` in `itb.error.v1`. |
| 3 | The write succeeded but the report failed. Check the destination before retrying. |
| 130 | Cancellation. Check files before retrying. |

## Compress images

```sh
itb compress photo.png
itb compress photo.jpg -q 85 -o smaller.jpg --json
itb compress photo.png -q 80 -o smaller.png --json
```

<details>
<summary>Options, compression and workspace</summary>

Preserve the format. Use JPEG, PNG or supported animations. For static WebP, use `convert`. The default output is `<name>_compressed.<ext>`. `-q` or `--quality` accepts 1–100 and defaults to 80. Small files can grow. `itb.compress.v2` reports `encoder` and `preserved_original`.

After approval, use `itb compress copy.jpg --in-place` for atomic replacement. Omit `-o` and `--if-exists`. Other hard links retain the old file. Back up originals and metadata first.

- JPEG uses progressive encoding. For a progressive 4K JPEG, allow about 12 MiB (4:2:0) or 24 MiB (4:4:4) of extra temporary storage.
- PNG quality sets a minimum for quantization. Keep the original on `E_QUALITY_TOO_LOW`. Only static PNG compression converts decoded RGB ICC profiles to sRGB. The profile and color table each have a 4 MiB limit. There is no separate gAMA correction. Quantization can change alpha.
- From 1,048,576 pixels, images with up to 256 distinct converted RGBA values use an exact palette that preserves hidden RGB. Other images still undergo quantization. Large repetitive images can compress in parallel. Palette order, size and hashes can change.

</details>

## Crop

```sh
itb crop photo.jpg --anchor right --width 47% -o poster.jpg
itb crop photo.jpg --anchor top --height 60% -o header.jpg
itb crop photo.jpg --anchor top-left --width 40% --height 40% -o corner.jpg
itb crop photo.jpg --anchor center --width 50% --height 70% -o center.jpg
```

Specify `--anchor`. For `left` and `right`, specify only width. For `top` and `bottom`, specify only height. For `center` and corners, specify both. Percentages describe the retained area. The default output is `<name>_cropped.<ext>`.

## Resize

```sh
itb resize photo.jpg --width 800 -o preview.jpg
itb resize photo.jpg --height 400 -o short.jpg
itb resize photo.jpg --size 1200x630 --fit fill --anchor top -o cover.jpg
itb resize photo.jpg --size 800x600 --fit fit --filter mitchell -o box.jpg
itb resize photo.jpg --scale 50% -o half.jpg
```

Choose one of `--width`, `--height`, `--size` or `--scale`. One side preserves the aspect ratio. The default output is `<name>_resized.<ext>`.

| Option | Default | Description |
| --- | --- | --- |
| `--fit` | `fit` | For two sides, `fit` stays inside without enlargement. `fill` fills and crops. `stretch` changes the aspect ratio. |
| `--anchor` | `center` | Crop position for `fill`. Choose the center, a side or a corner. |
| `--filter` | `lanczos` | `nearest`, `linear`, `mitchell`, `catmullrom`, `lanczos` |

## Rotate

```sh
itb rotate photo.jpg --angle 90 -o left.jpg
itb rotate photo.jpg --angle -90 -o right.jpg
itb rotate photo.png --angle 22.5 -o tilted.png
```

Positive angles turn counterclockwise. Negative angles turn clockwise. Absolute angles must exceed 0 and stay below 360 degrees. Right angles require no resampling. The default output is `<name>_rotated.<ext>`.

## Convert formats

```sh
itb convert photo.png -o compressed.webp -q 80
itb convert photo.png -o flat.jpg --background '#ffffff'
itb convert photo.png -o exact.webp --lossless --effort 80
itb convert photo.png -o legacy.webp --lossless --legacy-compatible
```

Specify `-o`. JPEG needs an opaque background and defaults to white. PNG is lossless. Lossy WebP quality defaults to 80. For lossless WebP, choose `--effort` from 1–100. The default is 80. Omit `-q`.

Use `--legacy-compatible` only for new static WebP files that older readers need. Transparent files can grow substantially. This option cannot repair historical files. Old lossless files can decode differently. Old lossy files with transparency can fail to decode. Retain the files and compare against trusted originals and historical hashes. See the [separate recovery tool](../../tools/webp-compat/).

## Grayscale

```sh
itb grayscale photo.png --levels 4 --dither ordered -o eink.png
itb grayscale photo.png --levels 16 --dither fs --background '#fff' -o gray.png
itb grayscale photo.jpg -o gray.webp --lossless --json
```

The default output is `<name>_grayscale.png`. All formats use an opaque background, white by default. `--levels` supports 2, 4, 16 and 256. The default is 256. Lower levels support `--dither none`, `fs` and `ordered`. Static PNG uses Gray8. Lossy quality defaults to 90 and can change discrete levels.

## Watermark

```sh
itb watermark photo.jpg --text Demo --position center --opacity 0.4 -o tagged.jpg
itb watermark photo.jpg --image logo.png --scale 0.2 -o logoed.jpg
itb watermark photo.jpg --text Proof --mode repeat --angle 30 --space 2 --text-color '#888' -o tiled.jpg
```

Choose `--text` or `--image`. The default output is `<name>_watermarked.<ext>`. Use a still image for the overlay. For missing glyphs, specify a TTF, OTF or TTC font with `--font`. The font limit is 64 MiB. The text limit is 4,096 characters. Complex script shaping is unavailable.

| Option | Default | Description |
| --- | --- | --- |
| `--mode` | `position` | Place a mark or tile text with `repeat`. |
| `--position` | `bottom-right` | Select `center` or a corner for placement. |
| `--margin` | 0.04 | Margin as a fraction of the shorter side. |
| `--scale` | 0.2 | Ratio of the shorter sides of the overlay and base image. |
| `--opacity` | 0.5 | 0–1 |
| `--text-color` | auto | `#RGB`, `#RRGGBB` or `#RRGGBBAA` |
| `--font-size` | 0 | Automatic. Maximum 4,096 pixels. |
| `--angle` / `--space` | 30 / 2 | Tile angle in degrees and spacing in font sizes. |

## Compare quality

```sh
itb compare photo.jpg smaller.jpg --json
itb compare photo.jpg smaller.jpg --metrics psnr,ssim,ms-ssim --json
itb compare photo.png smaller.png --metrics psnr
```

Use matching display dimensions. The defaults are PSNR and MS-SSIM. `--metrics` selects specific metrics. SSIM requires at least 11 pixels on the shorter side. MS-SSIM requires 161. For smaller images, select only PSNR. Transparent images use premultiplied RGB and alpha. `itb.compare.v1` signals infinity with `psnr_infinite=true` and omits `psnr`. The estimated working set uses 24 bytes per pixel with a 512 MiB limit.

## Inspect images

```sh
itb inspect photo.jpg
itb inspect photo.jpg --plain
itb inspect photo.jpg --hash sha256 --hash crc32 --no-detail --json
itb inspect photo.jpg --no-hash --json
itb inspect photo.webp --strict --full-decode --json
itb inspect input.gif --strict --frames --json
```

- Detection uses file contents. Inspection also supports BMP, TIFF and SVG. SVG checks parse XML without rendering or fetching external resources. Default hashes are SHA-256, SHA-1, MD5 and CRC32. `--plain` prints only SHA-256. Repeat `--hash` to select algorithms. Omit `--no-hash` when selecting hashes.
- In `itb.inspect.v3`, check `content.recognized`, `content.format`, `error` and `warnings` first. `--strict` fails on parse errors. `--full-decode` checks all pixels, including lossless WebP transparency. `--frames` also lists the animation timeline. Check `image.animation_known` before relying on `image.animated`.
