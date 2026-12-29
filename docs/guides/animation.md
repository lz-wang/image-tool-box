# 动图处理

[中文](animation.md) · [English](animation-en.md) · [README](../../README.md)

## 保留动画与提取静图

多帧 GIF、动态 WebP 和 APNG 支持 `resize`、`crop`、`rotate`、`convert`、`grayscale`、`watermark`、`compress` 和 `compare`。程序按内容检测动图。APNG 可以使用 `.png` 或 `.apng` 扩展名。常规变换仍拒绝单帧 GIF。图片水印只接受静态 JPEG、PNG 或 WebP。

程序先把局部帧合成完整画布，再逐帧变换。动图输出使用 `.gif`、`.webp`、`.png` 或 `.apng`。动图转 `.png` 会写出 APNG。灰度转换默认写入 `<name>_grayscale.png`。要生成静图，请显式指定 `convert --frame` 或使用 `animation extract`。输出路径不能指向输入文件或图片水印。仅 `compress --in-place` 允许替换原文件。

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

## 动画命令

| 选项 | 默认值 | 说明 |
|---|---|---|
| `extract --frame` 或 `--time` | 二选一 | 按从 0 开始的帧序号或单轮内的时间提取完整画面。输出 JPEG、PNG 或 WebP。时间区间含起点，不含终点 |
| `split` | 无 | 将完整画面写入新目录，文件从 `frame-000000.png` 开始。目标目录不能已存在 |
| `create --fps` | `10` | 按文件名排序，读取目录顶层至少两张同尺寸的静态 JPEG、PNG 或 WebP。帧率必须大于 0 且不超过 1000，目标格式还须能表示帧时长 |
| `create --loop` | `0` | 播放总次数，0 表示无限次。拆帧所得 PNG 不携带原时间轴，合成使用指定的固定帧率 |
| `speed --factor` | 必填 | 正数。2 表示两倍速，0.5 表示半速 |
| `loop --loop` | 必填 | 设置播放总次数，范围 0 到 65535 |
| `trim --start` | `0s` | 起点必须在单轮播放范围内 |
| `trim --duration` | 必填 | 正时长。首尾帧按所选区间缩短，终点最多到单轮结束 |
| `reverse` | 无 | 同时倒转画面和各帧时长。临时文件约需宽 × 高 × 帧数 × 4 字节的磁盘空间 |

## 检查、压缩与比较

- `inspect --full-decode` 完整检查所有帧。成功后，`itb.inspect.v3` 的 `image` 包含 `frame_count`、`duration_ms`、`loop_count`、`canvas_width`、`canvas_height` 和 `variable_frame_rate`。时长为正时另有 `average_fps`。播放次数统一包含第一次播放。GIF 的额外重复次数会换算为播放总次数。
- `--frames` 启用完整解码，并在 JSON 中增加 `frame_delays_ms` 和 `frames`。每帧有 `index`、`x`、`y`、`width`、`height`、`delay_ms`、`blend` 和 `disposal`。APNG 的独立默认图像会校验，但不计入动画帧数。批处理时加 `--strict`，使解码失败返回非零退出码。
- `compress` 保留输入格式。`--quality` 影响 GIF 调色板和 WebP 有损质量。APNG 忽略此参数。GIF 使用调色板量化，WebP 使用有损编码，APNG 使用无损压缩。`itb.compress.v1` 的 `processor` 为 `animation-gif`、`animation-webp` 或 `animation-apng`。重编码没有减小体积，或输入为 16 位 APNG 时，返回 `animation-original` 并保留已校验的原始字节。
- `compare` 要求两端都是动画，且画布尺寸、播放次数、帧数和每帧时长相同。PSNR 汇总所有帧的平方误差和有效样本数。SSIM 和 MS-SSIM 对各帧分数取算术平均。单帧指标的尺寸和透明度规则不变。

## 精度与资源限制

- 动画处理使用每通道 8 位的 RGBA 画布。变换可能丢失高位深和原始元数据。APNG 和无损 WebP 只重写变化区域。`convert` 和 `grayscale` 输出 WebP 时用 `--lossless` 选择无损编码。有损 WebP 直接存储透明通道，文件可能增大。
- GIF 最多保留 255 种不透明颜色及一个透明索引。透明度小于 128 的像素变为透明。GIF 和 WebP 分别按 10 ms 和 1 ms 对累计时间取整。正时长若舍入为零，编码失败。GIF 每帧最多 655.35 秒。
- 每个序列的上限为 10,000 帧、5 亿累计画布像素和单轮 1 小时。动图文件上限为 256 MiB。默认工作集预算为 512 MiB。工作集估算包含压缩数据与画布，不保证进程总内存。HTTP 还受上传、尺寸、并发和超时设置约束。
- CLI 独有 `animation` 命令组和 `compare`。现有 HTTP 图片端点共享动画处理逻辑。见 [HTTP API](api.md)。
