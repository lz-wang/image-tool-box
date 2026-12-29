# Animation processing

[中文](animation.md) · [English](animation-en.md) · [README](../../README.en.md)

## Keep an animation or extract a still

Multi-frame GIF, animated WebP and APNG support `resize`, `crop`, `rotate`, `convert`, `grayscale`, `watermark`, `compress` and `compare`. The program detects animations from file content. APNG accepts `.png` or `.apng`. Standard transforms still reject single-frame GIFs. A watermark image must be a still JPEG, PNG or WebP.

The program composites each patch on the canvas before it transforms the displayed frame. Use `.gif`, `.webp`, `.png` or `.apng` for animation output. A `.png` target produces APNG for animated input. Grayscale defaults to `<name>_grayscale.png`. To get a still image, specify `convert --frame` or use `animation extract`. The output must not refer to an input or watermark file. Only `compress --in-place` can replace the input.

```bash
itb inspect --strict --frames --format json input.gif
itb resize --width 320 input.gif small.webp
itb convert --lossless input.gif output.webp
itb convert input.webp output.apng
itb convert --frame 0 input.webp poster.jpg
itb animation extract --time 150ms input.gif preview.png
itb animation split input.gif frames/
itb animation create --fps 12 --loop 0 frames/ new.webp
itb animation speed --factor 2 input.gif fast.gif
itb animation loop --loop 3 input.gif three.gif
itb animation trim --start 1s --duration 3s input.webp clip.webp
itb animation reverse input.png reversed.apng
itb compress --format json input.webp smaller.webp
itb compare --psnr input.webp smaller.webp
```

## Animation commands

| Option | Default | Description |
|---|---|---|
| `extract --frame` or `--time` | Choose one | Select a displayed frame by zero-based index or time within one play. The interval includes its start and excludes its end. Output JPEG, PNG or WebP |
| `split` | None | Write full frames to a new directory, starting at `frame-000000.png`. The directory must not exist |
| `create --fps` | `10` | Read at least two equal-sized JPEG, PNG or WebP stills in filename order. Skip subdirectories. Use a positive rate up to 1000 fps that the output format can represent |
| `create --loop` | `0` | Total plays. Zero means infinite playback. Split PNGs omit timing. Creation uses the specified constant rate |
| `speed --factor` | Required | Positive playback multiplier. Use 2 for double speed or 0.5 for half speed |
| `loop --loop` | Required | Set total plays from 0 through 65535 |
| `trim --start` | `0s` | Start within one play |
| `trim --duration` | Required | Specify a positive duration. The program clips boundary frames and stops at the end of one play |
| `reverse` | None | Reverse the displayed frames and their durations. The temporary file uses approximately width × height × frame count × 4 bytes of disk space |

## Inspect, compress and compare

- `inspect --full-decode` checks all frames. On success, `itb.inspect.v3` includes `frame_count`, `duration_ms`, `loop_count`, `canvas_width`, `canvas_height` and `variable_frame_rate` in `image`. Positive durations also give `average_fps`. Total plays include the first play. The program converts GIF repeat counts to total plays.
- `--frames` enables full decoding and adds `frame_delays_ms` and `frames` to JSON. Each frame includes `index`, `x`, `y`, `width`, `height`, `delay_ms`, `blend` and `disposal`. The decoder checks a separate APNG poster and excludes it from the frame count. Add `--strict` to return a nonzero exit code on decode failure.
- `compress` keeps the input format. `--quality` controls the GIF palette and lossy WebP quality. APNG ignores this option. It uses palette quantization for GIF, lossy encoding for WebP and lossless compression for APNG. The `itb.compress.v1` field `processor` reports `animation-gif`, `animation-webp` or `animation-apng`. For 16-bit APNG or no size reduction, the program retains the original bytes after a full check and reports `animation-original`.
- `compare` requires two animations with identical canvas dimensions, play counts, frame counts and frame durations. PSNR pools squared errors and active sample counts across frames. SSIM and MS-SSIM use the arithmetic mean of frame scores. The per-frame size and alpha rules still apply.

## Precision and resource limits

- Animation processing uses an RGBA canvas with 8 bits per channel. Transforms can discard higher precision and metadata. APNG and lossless WebP update only changed areas. Select `--lossless` for lossless WebP output from `convert` or `grayscale`. Lossy WebP stores raw alpha, which can increase file size.
- GIF stores up to 255 opaque colors and one transparent index. Pixels with alpha below 128 become transparent. GIF and WebP round cumulative time to 10 ms and 1 ms respectively. Encoding fails if a positive frame duration rounds to zero. GIF permits at most 655.35 seconds per frame.
- Each sequence allows 10,000 frames, 500 million cumulative canvas pixels and one hour per play. The animation file limit is 256 MiB. The default working budget is 512 MiB. Estimates include compressed data and canvas buffers. They do not cap total process memory. HTTP upload, size, concurrency and timeout limits also apply.
- The CLI provides the `animation` command group and `compare`. Existing HTTP image endpoints share animation processing. See [HTTP API](api.md).
