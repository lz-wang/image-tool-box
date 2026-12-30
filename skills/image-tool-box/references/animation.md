# 动图处理

## 确认输入和目标

从 v0.12.0 开始，`itb` 支持多帧 GIF、动态 WebP 和 APNG 的逐帧变换和时间轴编辑。先确认 `itb inspect --help` 提供 `--frames`。缺少所需能力时查看[安装与环境](installation.md)，不要用旧版静图命令处理动图。

已有动图先检查输入。合成新动画时直接从[拆帧与合成](#拆帧与合成)开始。HTTP 请求使用 [`inspect` 接口](http-api.md#动图与检查)。

```bash
itb inspect --strict --frames --no-hash --format json input.gif
```

读取 `itb.inspect.v3` 的 `content.format` 和 `image`。确认 `image.full_decode_ok=true`。先看 `animation_known`，再看 `animated`。单帧 GIF 不用于常规变换。APNG 的独立默认图像会接受校验，但不计入动画帧数。

| 目标 | 做法 |
|---|---|
| 缩放、裁剪、旋转、灰度或水印 | 使用[图片命令](image-operations.md)。程序先合成完整画面，再逐帧处理。图片水印只能用静图 |
| 转换格式并保留动画 | 用 `convert`，省略 `--frame`。动图目标支持 `.gif`、`.webp`、`.apng` 和 `.png`。后两者都写 APNG |
| 提取一张静图 | 用 `convert --frame`，或用 `animation extract` 指定 `--frame` 或 `--time`，二选一。静图输出可选 JPEG、PNG 或 WebP |
| 保留原时间轴 | 直接变换动图。拆帧后的 PNG 不携带播放次数和帧时长，按平均帧率重新合成会丢失变帧率信息 |

```bash
itb resize --width 480 input.gif small.webp
itb convert --lossless input.gif output.webp
itb convert input.gif output.png
itb convert --frame 0 input.gif poster.png
itb animation extract --time 150ms input.gif preview.png
```

帧序号从 0 开始。时间按单轮计算，含每帧起点，不含终点。例如首帧持续 150 ms 时，`--time 150ms` 选择下一帧。

## 拆帧与合成

```bash
itb animation split input.gif frames/
itb animation create --fps 12 --loop 0 frames/ new.webp
```

- `split` 要求目标目录尚不存在。输出从 `frame-000000.png` 开始，每张都是完整画面。
- `create` 按文件名排序，读取目录顶层至少两张同尺寸的静态 JPEG、PNG 或 WebP。用等宽数字编号控制顺序。将输出放到输入目录之外，避免下一次合成读入旧结果。
- `--fps` 默认为 10，范围为 `(0, 1000]`，还要符合目标格式的时间精度。`--loop` 默认为 0，表示无限播放。

## 编辑时间轴

```bash
itb animation speed --factor 2 input.gif fast.gif
itb animation loop --loop 3 input.gif three.gif
itb animation trim --start 1s --duration 3s input.webp clip.webp
itb animation reverse input.png reversed.apng
```

- `speed` 需要正数倍速。2 表示两倍速，0.5 表示半速。
- `loop` 需要总播放次数，范围 0–65535。正数包含首次播放，3 表示总共播放 3 次。
- `trim` 需要正的 `--duration`。`--start` 默认 0s，须在单轮内。程序截短边界帧，终点最多到本轮结束。
- `reverse` 同时倒转画面和各帧时长。临时磁盘空间约需宽 × 高 × 帧数 × 4 字节。

## 压缩与验证

```bash
itb compress -q 80 --format json input.gif smaller.gif
itb inspect --strict --frames --no-hash --format json smaller.gif
itb compare --psnr input.gif smaller.gif
```

1. `compress` 保留格式。`itb.compress.v1` 的 `processor` 为 `animation-gif`（调色板量化）、`animation-webp`（有损）或 `animation-apng`（无损，忽略质量）。重编码没有减小体积或输入为 16 位 APNG 时，`animation-original` 表示保留已校验的原始字节。不要将它报告为体积缩小。
2. 对动图输出复查 `image` 下的 `canvas_width`、`canvas_height`、`frame_count`、`duration_ms`、`loop_count` 和 `frame_delays_ms`。按请求核对允许发生的变化。提帧结果改按[静图检查](analysis.md#检查图片)。
3. 检查变帧率时读取 `variable_frame_rate`。时长为正时才有 `average_fps`。排查局部帧时查看 `frames[]` 中的 `index`、`x`、`y`、`width`、`height`、`delay_ms`、`blend` 和 `disposal`。
4. 仅在两段动画的画布和时间轴一致时使用 [`compare`](analysis.md#质量比较)。解码或验证失败时报告原因，不要改为输出首帧。

## 精度和预算

- 动画使用每通道 8 位的 RGBA 画布。变换可能丢失高位深和元数据。`convert` 或 `grayscale` 输出 WebP 时可用 `--lossless` 避免有损编码。
- GIF 最多保留 255 个不透明颜色和一个透明索引，Alpha 小于 128 的像素变透明。GIF 和 WebP 分别按 10 ms 和 1 ms 对累计时间取整。正时长舍入为零时编码失败。GIF 每帧最多 655.35 秒。
- 单个输入文件上限 256 MiB。每个序列最多 10,000 帧、5 亿累计画布像素、单轮 1 小时。默认工作集预算为 512 MiB，进程总内存可能更高。HTTP 另有请求大小和运行限制。
