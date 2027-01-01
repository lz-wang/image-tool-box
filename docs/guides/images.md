# 图片处理、检查和质量比较

## CLI

v0.13.0 重新设计了 CLI。下表用于迁移脚本。HTTP v1 仍保留原表单字段。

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

### 输入和输出

- 静图变换接受普通文件中的 JPEG、PNG、WebP。单边最多 16,384 像素，总计最多 5,000 万像素。拒绝 CMYK JPEG。WebP 输入最多 256 MiB，有损 WebP 单边最多 16,383 像素。多帧处理见[动图指南](animation.md)。
- JPEG 和 WebP 按 EXIF 方向校正像素。静图重新编码会移除元数据。只有 PNG 转 PNG 的 `convert` 保留 16 位样本。其他变换使用 8 位通道。
- 用 `-o FILE` 或 `--output FILE` 指定目标，扩展名决定输出格式。默认拒绝覆盖。替换其他可写普通文件须显式使用 `--if-exists replace`。Windows 上先关闭占用目标的应用。
- 输出不得与输入、水印或字体文件相同。硬链接别名和符号链接目标也会遭到拒绝。提交前先在目标目录暂存并验证。仅 `compress --in-place` 可原地替换。

### 终端输出

默认报告在 stdout 显示操作状态和键值摘要。长路径会按终端宽度换行，窄屏也保留完整路径。管道和文件重定向保留原格式，不按终端宽度折行。

- `--color auto` 分别判断 stdout 和 stderr 是否连接终端。设置 `NO_COLOR` 或 `TERM=dumb` 会关闭自动着色。`--color always` 强制着色，`--color never` 关闭着色。
- 普通模式下，错误诊断和 `--verbose` 信息写到 stderr。耗时操作可在交互终端的 stderr 显示进度。`--no-progress` 关闭进度。
- `--quiet` 抑制已写入操作的成功报告，仍可读取查询结果。不能与 `--verbose` 同用。

### 机器可读输出

`--json` 在 stdout 写入单个 JSON 对象。业务错误也使用 stdout。颜色和进度不会混入 JSON。脚本应分别读取 stdout 和 stderr。路径需可用 UTF-8 表示。`--plain` 仅供 `inspect` 和 `s3 list` 使用，不能与 `--json` 组合。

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

<details>
<summary>参数、压缩过程和工作空间</summary>

保留格式。仅支持静态 JPEG、PNG 和受支持的动画。静态 WebP 请用 `convert`。默认输出 `<name>_compressed.<ext>`。`-q` 或 `--quality` 取 1–100，默认 80。小图可能变大。`itb.compress.v2` 用 `encoder` 和 `preserved_original` 标明编码器及是否保留原字节。

经授权后可用 `itb compress copy.jpg --in-place` 原子替换输入路径，不能指定 `-o` 或 `--if-exists`。其他硬链接仍指向旧文件。先备份原图和元数据。

- JPEG 使用渐进式编码。处理 4K 渐进式 JPEG 时，分量暂存还需约 12 MiB（4:2:0）或 24 MiB（4:4:4）临时磁盘空间。
- 对静态 PNG，质量值是量化下限。`E_QUALITY_TOO_LOW` 表示未达下限，保留原件。仅静态 PNG 压缩按已解码的 RGB ICC 配置转换至 sRGB。配置和颜色查找表各限 4 MiB。没有单独的 gAMA 校正。量化可能改变 Alpha。
- 从 1,048,576 像素起，若转换后至多有 256 种 RGBA 值，直接生成精确调色板，保留全透明像素中的 RGB。其他图片继续量化。重复索引较多的大图可能并行压缩。调色板顺序、文件大小和摘要可能变化。

</details>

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

仅在旧版程序需要读取新静态 WebP 时用 `--legacy-compatible`。透明图可能明显变大。此选项无法修复旧文件。旧版无损图可能解出不同的像素，透明有损图可能无法读取。保留旧文件，核对可信原图和历史摘要。参见[独立恢复工具](../../tools/webp-compat/)。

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

## 图片质量比较

```sh
itb compare photo.jpg smaller.jpg --json
itb compare photo.jpg smaller.jpg --metrics psnr,ssim,ms-ssim --json
itb compare photo.png smaller.png --metrics psnr
```

要求显示尺寸一致。默认计算 PSNR 和 MS-SSIM。显式指定 `--metrics` 时只计算所选项。SSIM 和 MS-SSIM 的短边至少为 11 和 161 像素。更小的图片只选 PSNR。透明图比较预乘 RGB 和 Alpha。`itb.compare.v1` 用 `psnr_infinite=true` 表示无穷大，此时省略 `psnr`。工作集按每像素 24 字节估算，限 512 MiB。

## 图片检查

```sh
itb inspect photo.jpg
itb inspect photo.jpg --plain
itb inspect photo.jpg --hash sha256 --hash crc32 --no-detail --json
itb inspect photo.jpg --no-hash --json
itb inspect photo.webp --strict --full-decode --json
itb inspect input.gif --strict --frames --json
```

- 按内容识别。还可检查 BMP、TIFF 和 SVG。SVG 只解析 XML，不渲染或加载外部资源。默认计算 SHA-256、SHA-1、MD5 和 CRC32。`--plain` 只输出 SHA-256。`--hash` 可重复指定，不能与 `--no-hash` 同用。
- 读取 `itb.inspect.v3`，先检查 `content.recognized`、`content.format`、`error` 和 `warnings`。`--strict` 使解析失败返回非零。`--full-decode` 检查所有像素，适合确认无损 WebP 透明度。`--frames` 还列出动画时间轴。判断动画前先检查 `image.animation_known`。
