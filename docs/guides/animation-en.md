# Animation processing

## Keep animations or extract stills

Multi-frame GIF, animated WebP and APNG retain animation by default. Use `resize`, `crop`, `rotate`, `convert`, `grayscale`, `watermark` or `compress`. Both `.png` and `.apng` produce APNG. Extract a still first from a single-frame GIF.

```sh
itb inspect clip.gif --strict --frames --json
itb resize clip.gif --width 480 -o thumb.webp
itb convert clip.gif --lossless -o clip.webp
itb anim frame clip.gif --index 0 -o still.png
itb anim frame clip.gif --at 150ms -o timed.jpg -q 100
```

Use either `--index` or `--at`. Indices start at zero. Times include the start and exclude the end of one play. Select JPEG, PNG or WebP for the still. The example GIF has three frames of 100 ms each.

## Animation commands

```sh
itb anim split clip.gif -o frames/ --json
itb anim create frames/ --fps 12 --plays 0 -o built.webp
itb anim speed clip.gif --factor 2 -o fast.gif
itb anim loop clip.gif --plays 3 -o repeat.gif
itb anim trim clip.gif --start 50ms --duration 100ms -o part.apng
itb anim reverse clip.gif -o reversed.gif
```

- `split` requires a new directory. Composited frames start at `frame-000000.png`. Frames with few colors can use indexed PNG. Check the decoded RGBA values.
- `create` sorts files by name in the top directory. Supply at least two JPEG, PNG or WebP stills with matching dimensions. `--fps` defaults to 10 and accepts values above 0 through 1,000. Creation resets the timeline.
- `--plays` counts all plays including the first. Zero means continuous playback, the default for `create`. The maximum is 65,535. `--factor` must be positive. Use 2 for double speed. Reversal reverses both frames and durations.
- `trim` starts at 0s by default. `--duration` must be positive. Only overlapping time remains. Combine units ns, us, µs, ms, s, m and h as in `1s500ms`.

## Inspect, compress and compare

```sh
itb compress clip.gif -o compact.gif --json
itb inspect compact.gif --strict --full-decode --json
itb compare clip.gif clip.webp --metrics psnr --json
```

Animation reports use `itb.anim.<operation>.v1`. Compression retains the format. For 16-bit APNG or no size savings, compression copies the original bytes and sets `preserved_original=true`. Compare animations with identical canvas dimensions, frame counts, durations and play counts. Do not compare stills with animations.

## Precision and limits

GIF uses binary transparency. Alpha below 128 becomes transparent. GIF and WebP round durations to 10 ms and 1 ms respectively. APNG uses fractions. A positive duration that rounds to zero fails. Animated WebP rejects `--legacy-compatible`.

Each input allows 256 MiB, 10,000 frames, one hour per play and 500 million cumulative canvas pixels. The working set allows 512 MiB at 24 bytes per canvas pixel. Reserve about 4 × width × height × frame count bytes of temporary storage per sequence. Processing and verification can retain three sequences plus snapshots and outputs.
