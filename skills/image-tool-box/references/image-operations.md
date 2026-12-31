# 图片处理

## 输入和输出

- 静图变换接受普通文件中的 JPEG、PNG、WebP。单边最多 16,384 像素，总计最多 5,000 万像素。拒绝 CMYK JPEG。WebP 输入最多 256 MiB，有损 WebP 单边最多 16,383 像素。多帧处理见[动图指南](animation.md)。
- JPEG 和 WebP 按 EXIF 方向校正像素。静图重新编码会移除元数据。只有 PNG 转 PNG 的 `convert` 保留 16 位样本。其他变换使用 8 位通道。
- 用 `-o FILE` 或 `--output FILE` 指定目标，扩展名决定输出格式。默认拒绝覆盖。替换其他可写普通文件须显式使用 `--if-exists replace`。Windows 上先关闭占用目标的应用。
- 输出不得与输入、水印或字体文件相同。硬链接别名和符号链接目标也会遭到拒绝。提交前先在目标目录暂存并验证。仅 `compress --in-place` 可原地替换。

## 机器可读输出

`--json` 在 stdout 写入一个 JSON 对象。路径需可用 UTF-8 表示。`--plain` 仅供 `inspect` 和 `s3 list` 使用，不能与 `--json` 组合。`--quiet` 和 `--verbose` 互斥。`--no-progress` 关闭进度。`--color auto|always|never` 控制终端颜色。

检查退出码，再按 `schema_version` 分流。普通变换使用 `itb.<命令>.v1`，例如 `itb.resize.v1`。成功报告包含 `input`、`output`、`encoder`、`width`、`height` 和 `elapsed_ms`。

| 退出码 | 含义 |
| --- | --- |
| 0 | 成功。非严格检查仍须查看 `error` 和 `warnings` |
| 1 | 失败。JSON 错误使用 `itb.error.v1`，读取 `error.code` 和 `error.retryable` |
| 3 | 已提交但报告失败。先检查目标，不直接重试 |
| 130 | 取消。重试前先复核文件状态 |

## 压缩图片

```sh
itb compress photo.png
itb compress photo.jpg -q 85 -o smaller.jpg --json
itb compress photo.png -q 80 -o smaller.png --json
```

### 参数、压缩过程和工作空间

保留格式。仅支持静态 JPEG、PNG 和受支持的动画。静态 WebP 请用 `convert`。默认输出 `<name>_compressed.<ext>`。`-q` 或 `--quality` 取 1–100，默认 80。小图可能变大。`itb.compress.v2` 用 `encoder` 和 `preserved_original` 标明编码器及是否保留原字节。

经授权后可用 `itb compress copy.jpg --in-place` 原子替换输入路径，不能指定 `-o` 或 `--if-exists`。其他硬链接仍指向旧文件。先备份原图和元数据。

- JPEG 使用渐进式编码。处理 4K 渐进式 JPEG 时，分量暂存还需约 12 MiB（4:2:0）或 24 MiB（4:4:4）临时磁盘空间。
- 对静态 PNG，质量值是量化下限。`E_QUALITY_TOO_LOW` 表示未达下限，保留原件。仅静态 PNG 压缩按已解码的 RGB ICC 配置转换至 sRGB。配置和颜色查找表各限 4 MiB。没有单独的 gAMA 校正。量化可能改变 Alpha。
- 从 1,048,576 像素起，若转换后至多有 256 种 RGBA 值，直接生成精确调色板，保留全透明像素中的 RGB。其他图片继续量化。重复索引较多的大图可能并行压缩。调色板顺序、文件大小和摘要可能变化。


## 图像裁剪

```sh
itb crop photo.jpg --anchor right --width 47% -o poster.jpg
itb crop photo.jpg --anchor top --height 60% -o header.jpg
itb crop photo.jpg --anchor top-left --width 40% --height 40% -o corner.jpg
itb crop photo.jpg --anchor center --width 50% --height 70% -o center.jpg
```

`--anchor` 必填。`left`、`right` 仅指定宽度。`top`、`bottom` 仅指定高度。`center` 和四角同时指定两边。百分比表示保留比例。默认输出 `<name>_cropped.<ext>`。

## 图像缩放

```sh
itb resize photo.jpg --width 800 -o preview.jpg
itb resize photo.jpg --height 400 -o short.jpg
itb resize photo.jpg --size 1200x630 --fit fill --anchor top -o cover.jpg
itb resize photo.jpg --size 800x600 --fit fit --filter mitchell -o box.jpg
itb resize photo.jpg --scale 50% -o half.jpg
```

`--width`、`--height`、`--size` 和 `--scale` 四选一。单边保持比例。默认输出 `<name>_resized.<ext>`。

| 参数 | 默认值 | 说明 |
| --- | --- | --- |
| `--fit` | `fit` | 双边时 `fit` 放入框内且不放大，`fill` 填满后裁剪，`stretch` 拉伸 |
| `--anchor` | `center` | `fill` 的裁剪位置，可选中心、各边或四角 |
| `--filter` | `lanczos` | `nearest`、`linear`、`mitchell`、`catmullrom`、`lanczos` |

## 图片旋转

```sh
itb rotate photo.jpg --angle 90 -o left.jpg
itb rotate photo.jpg --angle -90 -o right.jpg
itb rotate photo.png --angle 22.5 -o tilted.png
```

正数逆时针，负数顺时针。角度绝对值大于 0 且小于 360。直角旋转无需重采样。默认输出 `<name>_rotated.<ext>`。

## 图片格式转换

```sh
itb convert photo.png -o compressed.webp -q 80
itb convert photo.png -o flat.jpg --background '#ffffff'
itb convert photo.png -o exact.webp --lossless --effort 80
itb convert photo.png -o legacy.webp --lossless --legacy-compatible
```

`-o` 必填。JPEG 背景须不透明，默认白色。PNG 始终无损。WebP 有损质量默认 80。无损 WebP 用 `--effort` 选择工作量 1–100，默认 80。不要与 `-q` 同用。

仅在旧版程序需要读取新静态 WebP 时用 `--legacy-compatible`。透明图可能明显变大。此选项无法修复旧文件。旧版无损图可能解出不同的像素，透明有损图可能无法读取。保留旧文件，核对可信原图和历史摘要。

## 灰度转换

```sh
itb grayscale photo.png --levels 4 --dither ordered -o eink.png
itb grayscale photo.png --levels 16 --dither fs --background '#fff' -o gray.png
itb grayscale photo.jpg -o gray.webp --lossless --json
```

默认输出 `<name>_grayscale.png`。所有格式先合成不透明背景，默认白色。`--levels` 支持 2、4、16、256，默认 256。低灰阶可选 `--dither none`、`fs` 或 `ordered`。静态 PNG 始终为 Gray8。有损质量默认 90，可能改变离散灰阶。

## 图像水印

```sh
itb watermark photo.jpg --text Demo --position center --opacity 0.4 -o tagged.jpg
itb watermark photo.jpg --image logo.png --scale 0.2 -o logoed.jpg
itb watermark photo.jpg --text Proof --mode repeat --angle 30 --space 2 --text-color '#888' -o tiled.jpg
```

选择 `--text` 或 `--image`。默认输出 `<name>_watermarked.<ext>`。图片水印必须是静图。文字缺字时用 `--font` 指定覆盖全文的 TTF、OTF 或 TTC 文件，最大 64 MiB。最多 4,096 个字符。不提供复杂文字塑形。

| 参数 | 默认值 | 说明 |
| --- | --- | --- |
| `--mode` | `position` | 定位或文字平铺 `repeat` |
| `--position` | `bottom-right` | 定位时选 `center` 或四角 |
| `--margin` | 0.04 | 边距占底图短边的比例 |
| `--scale` | 0.2 | 图片水印与底图的短边比例 |
| `--opacity` | 0.5 | 0–1 |
| `--text-color` | 自动 | `#RGB`、`#RRGGBB` 或 `#RRGGBBAA` |
| `--font-size` | 0 | 自动，最多 4096 像素 |
| `--angle` / `--space` | 30 / 2 | 平铺旋转角度和字距倍数 |

## 常见组合流程

- 网页缩略图先按目标尺寸缩放，再按所需格式转码。中间步骤尽量使用新建的 PNG，避免多次有损编码。
- 电子纸先裁剪再缩放，最后用目标灰阶和抖动方式输出。用 [检查与比较](analysis.md) 确认尺寸、位深和结果。
- 遇到疑似旧 WebP，先按[近期变化](changes.md)核对来源。不要原地写入。
