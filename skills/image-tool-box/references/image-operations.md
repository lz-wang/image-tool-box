# 图片处理

只读取当前操作对应的小节。精确参数以选定程序的 `itb <command> --help` 为准。

## 输入与输出

- 静图变换支持 JPEG、PNG 和 WebP。JPEG 会先按 EXIF 方向调整像素，裁剪和缩放使用显示方向的尺寸。WebP 方向元数据不生效。不要依赖转换保留 EXIF、GPS 或 XMP。
- 多帧 GIF、动态 WebP 和 APNG 先读[动图处理](animation.md)。单帧 GIF、BMP、TIFF 和 SVG 可用 [`inspect` 检查](analysis.md#检查图片)，不能直接用于常规变换。
- 使用 `itb <command> [options] <src> [dst]`。`convert` 必须给出目标。其他命令省略目标时在原文件名中添加 `_compressed`、`_cropped`、`_resized`、`_rotated`、`_watermarked` 或 `_grayscale`。灰度默认写 PNG。已有独立目标可能被替换。

## 压缩

`compress` 保持输入格式。质量默认 80，范围 1–100。仅在明确要求覆盖原图时使用 `--in-place`，此时不能传目标路径。

| 输入 | 选择与结果 |
|---|---|
| 静态 PNG、JPEG | 使用 `compress`，对应的 `processor` 为 `pngquant+oxipng`、`djpeg+cjpeg` |
| 静态 WebP | `compress` 不支持。若允许有损重编码，可用 `convert -q` 写入另一个 WebP，再比较大小和画质 |
| 多帧 GIF、动态 WebP、APNG | 使用 `compress`，核对时间轴。处理器和原始字节保留规则见[动图压缩](animation.md#压缩与验证) |

```bash
itb compress photo.png
itb compress -q 80 --format json photo.jpg compressed.jpg
itb convert -q 75 photo.webp candidate.webp
```

读取 `itb.compress.v1` 的 `input` 和 `output`，两者均有 `path`、`format`、`size`、`sha256`。另有 `quality`、`processor` 和 `elapsed_ms`。按实际字节数报告变化。若有体积上限，检查结果是否达标。质量参数不保证文件大小。画质检查见[质量比较](analysis.md#质量比较)。

结果先写同目录临时文件，再原子提交。失败时保留已有目标。遇到 `E_NATIVE_DEPENDENCY`（缺少动态库等）或 `E_NATIVE_UNAVAILABLE`（无法启动或架构不匹配）时，按[安装与环境](installation.md)检查发行包。这两种错误的 `retryable` 均为 `false`。

## 裁剪

按锚点和百分比裁剪。需要固定宽高且允许裁切时，用 [`resize --mode fill`](#缩放)。

```bash
# 保留左侧 40%
itb crop --anchor left --width 40% photo.jpg left.jpg
# 以中心为锚点，保留宽高各 40%
itb crop --anchor center --width 40% --height 40% photo.jpg center.jpg
```

- 百分比范围为 `(0, 100]`。
- `left` / `right` 只提供 `--width`。`top` / `bottom` 只提供 `--height`。
- `top-left`、`top-right`、`bottom-left`、`bottom-right`、`center` 同时提供宽高。

## 缩放

```bash
itb resize --width 1200 photo.jpg wide.jpg
itb resize --width 1200 --height 630 --mode fit photo.jpg fitted.jpg
itb resize --width 1200 --height 630 --mode fill --anchor top photo.jpg filled.jpg
itb resize --width 1200 --height 630 --mode stretch photo.jpg stretched.jpg
itb resize --percent 50% photo.png half.png
```

| 参数 | 默认值 | 用途 |
|------|--------|------|
| `--width` / `--height` | 未指定 | 目标像素尺寸。仅指定一边时保留比例 |
| `--percent` | 未指定 | 按正百分比缩放，例如 `200%`。不与宽高同时使用 |
| `--mode` | `fit` | `fit` 等比适配边界，`fill` 等比缩放后裁满，`stretch` 拉伸到指定尺寸 |
| `--anchor` | `center` | `fill` 模式的裁剪锚点 |
| `--filter` | `lanczos` | `nearest`、`linear`、`mitchell`、`catmullrom`、`lanczos` |

- 只给一边时，`fit` 和 `stretch` 按比例推算另一边。两边都给时，`fit` 只缩小，不放大框内的小图。`stretch` 强制输出指定宽高，可能改变比例。
- `fill` 需要目标宽高。使用 `--anchor` 选择保留区域，支持与裁剪相同的九个锚点。
- 通常保留 `lanczos`。需要平滑边缘并减弱振铃时选 `mitchell`。

## 旋转

```bash
itb rotate --angle 90 photo.jpg counterclockwise.jpg
itb rotate --angle -90 photo.jpg clockwise.jpg
itb rotate --angle 45 transparent.png angle45.png
itb rotate --angle 22.5 photo.webp angle.webp
```

`--angle` 必填，支持小数，范围为 `(-360, 360)` 且不能为 `0`。正角度逆时针，负角度顺时针。

精确 `90/180/270` 不做插值。任意角度使用双线性插值，按旋转包围盒规则调整画布，不保证严格完整容纳。未覆盖区域在 PNG/WebP 中透明，在 JPEG 中铺白。JPEG 和有损 WebP 仍会重新编码，不能称为文件级无损旋转。

## 格式转换

```bash
itb convert -q 85 photo.jpg converted.webp
itb convert --lossless transparent.png transparent.webp
itb convert --background "#FFFFFF" transparent.png flat.jpg
itb convert photo.jpg converted.png
```

静图输出和 `convert --frame` 提帧使用 `.jpg`、`.jpeg`、`.png` 或 `.webp`。CLI 由目标扩展名决定格式，没有 `--to`。保留动图时还可输出 `.gif` 和 `.apng`，此时 `.png` 也生成 APNG。

- `-q, --quality` 默认为 80，范围 1–100。该选项控制 JPEG 和有损 WebP 的画质，或无损 WebP 的编码强度。PNG 忽略它。
- `--lossless` 启用无损 WebP。PNG 本身无损。JPEG 和 GIF 不接受此选项。
- `--background` 默认为 `#FFFFFF`，只用于转 JPEG 时给透明区域铺不透明底色。PNG/WebP 保留透明度。

## 灰度转换

制作墨水屏图片时，先缩放到目标尺寸，再量化和抖动。照片可先试 16 灰阶配合 FS，文字或漫画可先试无抖动。在目标设备上检查结果。

```bash
itb grayscale photo.jpg
itb grayscale --levels 16 --dither fs photo.jpg photo-eink.png
itb grayscale --levels 4 --dither ordered photo.png ordered.png
itb grayscale --background '#FFFFFF' transparent.webp gray.png
itb resize --width 800 photo.jpg resized.png
itb grayscale --levels 16 --dither fs resized.png eink.png
```

- 默认 `<name>_grayscale.png`、256 灰阶、无抖动，保持逻辑尺寸。静图目标扩展名决定 PNG/JPEG/WebP 编码。动图默认输出 APNG。
- `--levels` 可选 2、4、16 或 256。`--dither` 可选 `none`、`fs`（蛇形误差扩散）或 `ordered`（4×4 Bayer）。抖动要求少于 256 灰阶。
- 所有输出格式均先将透明度合成到 `--background`（默认白色），颜色必须不透明。静态 PNG 输出 Gray8，16 灰阶不代表 Gray4 打包。
- `-q, --quality` 默认 90，范围 1–100，PNG 忽略。`--lossless` 启用无损 WebP，对 PNG 无额外效果，JPEG 拒绝。有损编码可能改变离散灰度值，需要精确灰阶时使用 PNG 或无损 WebP。
- 显式传入 `--levels 0` 或 `--quality 0` 会报错。`--format json` 仅令失败返回 `itb.error.v1`，成功仍输出文本。不支持的格式返回 `E_INVALID_ARGUMENT`。
- Unix 新输出权限为 0600，受 umask 限制。替换已有普通文件时保留权限。提交前失败保留原内容和权限。Unix 原子替换，Windows 不保证原子性。
- 无设备预设、亮度或对比度调整、硬件像素打包功能。

## 水印

文字与图片水印二选一。中文请指定包含相应字形的单字体文件，如 TTF。替换示例中的字体路径。若字体加载失败，程序可能回退到 Go Regular 并成功退出。检查警告和实际字形，尤其是使用 TTC 字体集合时。

```bash
# 单点文字水印
itb watermark -t "版权声明" --font /path/to/chinese-font.ttf photo.jpg marked.jpg
# 重复文字水印
itb watermark -t "草稿" --font /path/to/chinese-font.ttf \
  --mode repeat --angle 45 --opacity 0.3 photo.png draft.png
# 图片水印
itb watermark --image logo.png --scale 0.2 --position bottom-right photo.jpg with-logo.jpg
```

| 参数 | 默认值 | 用途 |
|------|--------|------|
| `-t, --text` / `--image` | 未指定 | 文字内容或水印图片路径，必须且只能选一种 |
| `-m, --mode` | `position` | `position` 单点放置。`repeat` 仅支持文字平铺 |
| `--color` | 自动 | 自动选黑白。可用 `#RGB` / `#RRGGBB` / `#RRGGBBAA` |
| `--opacity` | `0.5` | 透明度，范围 `[0, 1]` |
| `--font` | 自动 | 文字字体文件 |
| `--font-size` | `0` | `0` 自动，最大 `4096` 像素 |
| `--scale` | `0.2` | 图片水印尺寸相对于原图短边的比例 |
| `--position` | `bottom-right` | `bottom-right` / `bottom-left` / `top-right` / `top-left` / `center` |
| `--margin` | `0.04` | 单点模式边距相对于短边的比例，须非负 |
| `--angle` | `30` | 重复文字角度，范围 `[-360, 360]` |
| `--space` | `0` | 重复文字间距，`0` 自动 |

图片水印只接受静态 JPEG、PNG 或 WebP，只支持 `position` 模式。输出不得与 `--image` 指向同一实际文件。

## 常见组合流程

将横图等比缩小到指定边界内，再编码为 WebP。用 PNG 作中间文件，避免先重编码为有损 JPEG。

```bash
mkdir -p output
itb resize --width 1200 --height 630 --mode fit photo.jpg output/resized.png
itb convert -q 85 output/resized.png output/final.webp
itb inspect --strict --full-decode --format json output/final.webp
```

只需要改尺寸和格式时，可直接指定 `resize` 的输出扩展名。需要指定编码质量时使用上述两步。发布到对象存储前读取 [S3 兼容存储](s3.md)。
