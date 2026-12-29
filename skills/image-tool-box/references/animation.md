# 动图处理

处理多帧 GIF、动态 WebP 或 APNG 前读取本页。先用 `itb inspect --strict --frames --format json input.gif` 检查。确认 `full_decode_ok=true`，记录 `format`、`canvas_width`、`canvas_height`、`frame_count`、`duration_ms`、`frame_delays_ms` 和 `loop_count`。0 次表示无限播放。旧版本缺少 `--frames` 时，先核对帮助，不要将动图交给旧版静图变换。

## 保留动画

- `resize`、`crop`、`rotate`、`grayscale`、`watermark` 和 `convert` 对完整显示画面逐帧执行。图片水印使用静图。单帧 GIF 不用于常规变换。
- 目标使用 `.gif`、`.webp`、`.png` 或 `.apng`。动图转 `.png` 保留为 APNG。GIF 会量化颜色和透明度。WebP 转换要保留像素时加 `--lossless`。动图画布每通道 8 位。
- `compress` 同格式压缩。`animation-original` 表示保留原始字节。只有用户明确要求时才用 `--in-place`。比较两段动画用 `compare`，画布、帧数、每帧时长和播放次数必须相同。

## 提帧、合成和时间轴

```bash
itb convert --frame 0 input.webp poster.jpg
itb animation extract --time 150ms input.gif preview.png
itb animation split input.gif frames/
itb animation create --fps 12 --loop 0 frames/ new.webp
itb animation speed --factor 2 input.gif fast.gif
itb animation loop --loop 3 input.gif three.gif
itb animation trim --start 1s --duration 3s input.webp clip.webp
itb animation reverse input.png reversed.apng
```

- 仅在明确需要静图时使用 `--frame` 或 `--time`。序号从 0 开始，时间按单轮播放计算。
- 拆帧必须使用新目录。合成按文件名读取同尺寸 JPEG、PNG、WebP 静图，至少两张。输出路径不得指向任一输入。固定帧率不能还原变帧率时间轴。
- 完成后再用 `inspect --strict --frames` 验证目标。核对期望的帧数、播放次数和总时长。GIF 与 WebP 分别按 10 ms 和 1 ms 取整。超限或解码失败时报告失败，不要自动提取首帧。
