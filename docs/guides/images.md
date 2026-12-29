# 图片压缩、变换、质量比较与检查

[中文](images.md) · [English](images-en.md) · [README](../../README.md)

## 压缩图片

自动检测图片格式（PNG/JPEG）并压缩，默认保留原文件：

```bash
# 压缩 PNG 图片（输出 photo_compressed.png）
./itb compress photo.png

# 压缩 JPEG 图片（输出 photo_compressed.jpg）
./itb compress photo.jpg

# 指定输出文件
./itb compress photo.png compressed.png

# 覆盖原文件（不能同时提供输出路径）
./itb compress --in-place photo.jpg

# 指定压缩质量（1-100，默认 80）
./itb compress -q 90 photo.jpg

# 机器可读 JSON 输出（契约 itb.compress.v1）
./itb compress -q 80 source.png output.png --format json
```

压缩输出采用**安全提交**：结果先写入目标目录下的临时文件，成功并校验
（非空、格式正确）后原子 rename 到目标路径。任何失败都会清理临时文件，
已存在的目标保持原状，目标路径不会出现 partial 内容。

`--format json` 输出契约 `itb.compress.v1`：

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

`processor` 固定为 `pngquant+oxipng`（PNG）或 `djpeg+cjpeg`（JPEG）；
输入/输出的 `sha256` 由共享的 `internal/filehash` 单遍流式计算，输入侧
附带可观察变化检测（读取期间源文件被修改时以 `E_SOURCE_CHANGED` 失败）。

<details>
<summary>命令参数与压缩管道</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `<src>` | (必填) | 输入图片文件路径 |
| `[dst]` | `*_compressed.*` | 输出路径，省略时在原文件名后加 `_compressed` |
| `--in-place` | `false` | 覆盖输入文件（不能同时提供 `[dst]`） |
| `-q, --quality` | `80` | 压缩质量 1-100 |
| `--format` | `table` | 输出格式：`table` / `json`（JSON 契约 `itb.compress.v1`） |

**压缩管道**

- **PNG**: `pngquant` → `oxipng`（有损 + 无损双重压缩）
- **JPEG**: `djpeg` → `cjpeg`（libjpeg-turbo 解码 + 编码）

</details>

## 图像裁剪

按锚点和百分比保留图片区域。

```bash
# 保留左侧 40% 宽度
./itb crop --anchor left --width 40% a.jpg

# 保留右侧 40% 宽度
./itb crop --anchor right --width 40% a.jpg

# 保留左上角 40% x 40% 区域
./itb crop --anchor top-left --width 40% --height 40% a.jpg

# 保留中心 40% x 40% 区域
./itb crop --anchor center --width 40% --height 40% a.jpg
```

<details>
<summary>命令参数与规则</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `<src>` | (必填) | 输入图片路径 |
| `[dst]` | `*_cropped.*` | 输出路径，省略时在原文件名后加 `_cropped` |
| `--anchor` | (必填) | 裁剪锚点：`left` / `right` / `top` / `bottom` / `top-left` / `top-right` / `bottom-left` / `bottom-right` / `center` |
| `--width` | | 裁剪宽度百分比，例如 `40%` |
| `--height` | | 裁剪高度百分比，例如 `40%` |

**参数规则**

- 仅支持百分比格式，范围为 `(0, 100]`
- `left` / `right` 必须提供 `--width`，且不能提供 `--height`
- `top` / `bottom` 必须提供 `--height`，且不能提供 `--width`
- `top-left` / `top-right` / `bottom-left` / `bottom-right` / `center` 必须同时提供 `--width` 和 `--height`

</details>

## 图像缩放

支持按宽高、百分比和不同模式调整图片尺寸。

```bash
# 指定宽度，按比例缩放
./itb resize --width 1200 photo.jpg

# 指定宽高框，保持比例适配
./itb resize --width 1200 --height 630 --mode fit photo.jpg

# 指定宽高框并裁切填满
./itb resize --width 1200 --height 630 --mode fill --anchor top photo.jpg

# 按百分比缩放
./itb resize --percent 50% photo.png
```

<details>
<summary>命令参数</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `<src>` | (必填) | 输入图片路径 |
| `[dst]` | `*_resized.*` | 输出路径 |
| `--width` | | 目标宽度（像素） |
| `--height` | | 目标高度（像素） |
| `--percent` | | 按百分比精确缩放，例如 `50%`；支持放大如 `200%` |
| `--mode` | `fit` | 缩放模式：`fit` / `fill` / `stretch` |
| `--anchor` | `center` | `fill` 模式的锚点 |
| `--filter` | `lanczos` | 采样器：`nearest` / `linear` / `mitchell` / `catmullrom` / `lanczos` |

**参数规则**

- 必须指定 `--percent`，或至少指定 `--width` / `--height` 之一
- `--percent` 不能与 `--width` / `--height` 同时使用
- `fit` 支持仅指定宽度或高度，并保持宽高比
- `fill` 必须同时指定宽度和高度
- `stretch` 同时指定宽高时不保持原始宽高比

**采样器选择**

- `nearest`：最快，不做抗锯齿，适合像素画、mask 等离散像素图像
- `linear`：双线性插值，速度快，输出较平滑
- `mitchell`：Mitchell-Netravali cubic filter，输出较平滑，相比 Catmull-Rom 更少出现 ringing
- `catmullrom`：锐利的 cubic filter，在质量与性能之间取得平衡
- `lanczos`：默认值，适合照片等需要高细节保持的高质量缩放

</details>

## 图片旋转

按任意角度旋转图片：正角度逆时针、负角度顺时针；精确 `90/180/270` 不做插值，任意角度使用双线性插值并按 imaging 的旋转包围盒规则调整输出画布，避免常规角度下裁掉主体内容。

```bash
# 逆时针 90 度（输出 photo_rotated.jpg）
./itb rotate --angle 90 photo.jpg

# 顺时针 90 度
./itb rotate --angle -90 photo.jpg clockwise.jpg

# 任意角度（画布按需调整，PNG 保留透明）
./itb rotate --angle 45 transparent.png result.png

# 小数角度
./itb rotate --angle 22.5 photo.webp rotated.webp
```

<details>
<summary>命令参数</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `<src>` | (必填) | 输入图片路径（仅 `jpg` / `jpeg` / `png` / `webp`） |
| `[dst]` | `*_rotated.*` | 输出路径，省略时在原文件名后加 `_rotated` |
| `--angle` | (必填) | 旋转角度（度）：正数逆时针、负数顺时针；支持小数，范围 `(-360, 360)` 且不能为 `0` |

</details>

旋转语义：

- 输入遵循统一的 transform 契约：仅 JPEG/PNG/WebP，JPEG 的 EXIF Orientation 先归一化，再执行本次旋转
- 任意角度按 imaging 的旋转包围盒规则调整输出画布，避免常规角度下裁掉主体内容；未覆盖区域 PNG/WebP 保持透明，JPEG 铺白色背景
- `<dst>` 不得与 `<src>` 指向同一实际文件（等价路径、hard link、symlink 均拒绝）；HTTP API 同样暴露 `rotate`

## 图像格式转换

支持 `jpg/jpeg/png/webp` 互转，输出格式完全由必填 `<dst>` 的扩展名指定。输入仅接受 `jpg/jpeg/png/webp`；转换时 **JPEG** 的 EXIF Orientation 会应用到实际像素（WebP 携带的 orientation 元数据当前不处理），输出不保留 EXIF/GPS/XMP 等 metadata。

**输入格式与 Orientation 统一契约**（适用于 `convert` / `resize` / `crop` / `rotate` / `watermark`）：
所有变换命令的输入都严格限定 `JPEG/PNG/WebP`（GIF/BMP/TIFF 一律拒绝，杜绝 animated GIF 被静默处理首帧），并且 **JPEG EXIF Orientation 一律烘焙进像素**——`resize`/`crop`/`rotate`/`watermark` 的计划推导与资源准入基于应用旋转后的逻辑尺寸，与最终输出一致。

```bash
# 转为 WebP
./itb convert photo.png photo.webp

# 透明 PNG 转 JPG，指定铺底颜色
./itb convert photo.png photo.jpg --background "#FFFFFF"

# 指定输出路径
./itb convert photo.jpg output.png
```

转换语义按目标格式固定：

| 目标格式 | quality | lossless | Alpha | background |
|---------|---------|----------|-------|------------|
| JPEG | 生效 | 不支持（报错） | 按背景色铺底 | 生效 |
| PNG | 忽略 | 始终无损（参数无额外影响） | 保留 | 忽略 |
| WebP | 生效（无损模式下为压缩强度） | 切换无损编码 | 保留（有损/无损均不丢失） | 忽略 |

<details>
<summary>命令参数</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `<src>` | (必填) | 输入图片路径（仅 `jpg` / `jpeg` / `png` / `webp`） |
| `<dst>` | (必填) | 输出路径；目标格式由 `.jpg` / `.jpeg` / `.png` / `.webp` 扩展名决定 |
| `-q, --quality` | `80` | JPEG/WebP 输出质量；WebP 无损模式下表示压缩强度，PNG 忽略该参数 |
| `--lossless` | `false` | 使用 WebP 无损编码；PNG 始终为无损格式，该参数对 PNG 无额外影响 |
| `--background` | `#FFFFFF` | 输出 JPEG 时透明区域使用的背景色（必须为不透明颜色） |

</details>

## 灰度转换

`grayscale <src> [dst]` 将 JPEG/PNG/WebP 转为不透明灰度图，先应用 JPEG EXIF 方向，再合成背景、计算 BT.601 风格 luma 并量化。尺寸保持不变，输入输出不能指向同一实际文件。

```bash
itb grayscale photo.jpg
itb grayscale --levels 16 --dither fs photo.jpg eink.png
itb grayscale --levels 4 --dither ordered photo.png output.png
itb grayscale --background "#FFFFFF" transparent.webp output.png
itb resize --width 800 photo.jpg resized.png
itb grayscale --levels 16 --dither fs resized.png eink.png
```

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `[dst]` | `<name>_grayscale.png` | 输出路径；扩展名决定 PNG/JPEG/WebP 编码 |
| `--levels` | `256` | `2` / `4` / `16` / `256` 个灰阶 |
| `--dither` | `none` | `none` / `fs`（蛇形 Floyd–Steinberg）/ `ordered`（Bayer 4×4）；抖动要求灰阶少于 256 |
| `--background` | `#FFFFFF` | 所有输出格式均先合成此不透明背景，支持 `#RGB` / `#RRGGBB` / `#RRGGBBAA` |
| `-q, --quality` | `90` | JPEG/有损 WebP 质量，范围 1–100；无损 WebP 为编码努力程度，PNG 忽略 |
| `--lossless` | `false` | 启用无损 WebP；PNG 始终无损，JPEG 不接受此开关 |
| `--format` | `text` | `text` / `json`；只控制失败输出，成功仍为文本，错误 JSON 使用现有 `itb.error.v1` |

只有省略参数时才应用默认值；CLI/API 显式传入 `levels=0` 或 `quality=0` 会报参数错误。

Unix 上新输出使用私有权限（0600，再受 umask 限制），替换已有普通文件时保留其权限；替换符号链接时保持私有权限且不修改链接目标。失败保留旧文件的内容和权限。Windows 的权限按操作系统模型处理。

灰度等图片变换命令不支持的输入/目标格式返回 CLI `E_INVALID_ARGUMENT`；条码解码的非法图像保留其领域契约 `E_FILE_READ`。HTTP 灰度接口的非法 `to` 参数返回 `400 invalid_argument`，不支持的输入媒体返回 `415 unsupported_format`；服务端输出创建、编码、关闭或提交失败返回 `500 internal_error`，响应不泄漏内部路径。

PNG 固定输出 Gray8 单通道，`--levels 16` 表示仅使用 16 个灰度值，不是 Gray4 打包。JPEG/WebP 不承诺单通道编码，有损编码也可能改变离散灰度值；需要精确保留灰阶时使用 PNG 或无损 WebP。输出先在同目录完整暂存后替换，提交前失败保留旧目标；Unix rename 原子替换，Windows 不保证原子性。

墨水屏照片可先试 16 灰阶 + FS，文字/漫画先试不抖动。先缩放、后抖动，避免插值破坏灰阶分布；最终效果需在目标设备检查。默认 256 灰阶无抖动。不提供设备 Profile、亮度/对比度增强或硬件像素打包。

## 图像水印

为图片添加文字或图片水印；文字水印支持两种模式：位置水印（单点）和重复平铺水印，图片水印仅支持位置水印。图片水印模式下，`<dst>` 也不得与 `--image` 指向同一文件。

### 位置水印（position）

在指定位置添加单个水印，自动根据背景亮度选择黑/白文字颜色，并添加描边提高可读性。

```bash
# 默认右下角
./itb watermark -t "© Author" photo.jpg

# 指定位置
./itb watermark -t "Copyright" --position center photo.png

# 调整透明度
./itb watermark -t "Author" --opacity 0.8 photo.png

# 指定输出路径
./itb watermark -t "Author" photo.jpg output.jpg

# 添加图片水印
./itb watermark --image logo.png --scale 0.2 --position bottom-right photo.jpg
```

### 重复平铺水印（repeat）

文字以平铺方式覆盖整张图片，支持旋转角度和间距调整。

```bash
# 基本用法
./itb watermark -t "WATERMARK" --mode repeat photo.png

# 自定义旋转角度和透明度
./itb watermark -t "DRAFT" --mode repeat --angle 45 --opacity 0.3 photo.png

# 自定义颜色
./itb watermark -t "CONFIDENTIAL" --mode repeat --color "#FF0000" photo.png
```

<details>
<summary>命令参数</summary>

**通用参数**

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `<src>` | (必填) | 输入图片路径 |
| `-t, --text` | 与 `--image` 二选一 | 水印文字 |
| `[dst]` | `*_watermarked.*` | 输出路径，省略时在原文件名后加 `_watermarked` |
| `-m, --mode` | `position` | 水印模式：`position`（位置）/ `repeat`（平铺） |
| `--color` | (自动) | 水印颜色（`#RGB` / `#RRGGBB` / `#RRGGBBAA`）；空则自动选择黑/白 |
| `--opacity` | `0.5` | 透明度，范围 0~1 |
| `--font-size` | `0` | 字体大小，`0` 表示根据图片自动计算，上限 4096 |
| `--font` | (自动) | 字体文件路径，空则自动使用可用的默认字体 |
| `--image` | 与 `--text` 二选一 | 图片水印路径 |
| `--scale` | `0.2` | 图片水印缩放比例，基于底图短边 |

**position 模式参数**

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `--position` | `bottom-right` | 水印位置：`bottom-right` / `bottom-left` / `top-right` / `top-left` / `center` |
| `--margin` | `0.04` | 边距比例，基于图片短边计算，不能为负 |

**repeat 模式参数**

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `--angle` | `30` | 旋转角度（度），范围 -360~360 |
| `--space` | `0` | 平铺间距，`0` 表示根据字体大小自动计算 |

</details>

## 图片质量比较

只读比较两张图片的客观质量指标（PSNR / SSIM / MS-SSIM），纯 Go 实现，不依赖外部工具。

```bash
# 默认：PSNR + MS-SSIM
./itb compare original.jpg compressed.jpg

# 仅 SSIM
./itb compare original.jpg compressed.jpg --ssim

# 全部指标
./itb compare original.jpg compressed.jpg \
  --psnr --ssim --ms-ssim
```

<details>
<summary>命令参数</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `<src>` | (必填) | 基准图片 |
| `<dst>` | (必填) | 待比较图片 |
| `--psnr` | - | 计算 PSNR（峰值信噪比，单位 dB；完全一致为 `+Inf`） |
| `--ssim` | - | 计算 SSIM（结构相似性，11×11 高斯窗口标准参数） |
| `--ms-ssim` | - | 计算 MS-SSIM（固定五尺度，短边需 ≥ 161 像素） |

</details>

> 未指定任何指标 flag 时默认计算 PSNR 和 MS-SSIM；一旦指定任意指标 flag，只计算显式选择的指标。

比较语义：

- 支持 JPEG / PNG / WebP；JPEG 的 EXIF Orientation 已归一化，比较的是实际视觉像素
- 两张图片的逻辑尺寸必须完全一致（`1920×1080` 与 `1280×720` 会直接报错），不会隐式 resize / crop / pad
- `<src>` 与 `<dst>` 都是只读输入，同一文件自我比较是合法的 sanity check（输出 `PSNR: +Inf dB`）
- SSIM 要求两边均 ≥ 11×11；MS-SSIM 固定五尺度，要求短边 ≥ 161 像素，小图请改用 `--psnr` 或 `--ssim`
- 含 Alpha 的图片使用 itb 定义的 alpha-aware 变体（premultiplied RGB + A 共同参与比较），数值不应要求与只比较 RGB 的第三方工具逐位一致
- 输出顺序固定为 PSNR、SSIM、MS-SSIM，例如：

```text
PSNR: 42.318274 dB
SSIM: 0.976391
MS-SSIM: 0.987423
```

该能力仅通过 CLI 暴露，不进入 HTTP API。

## 图片检查

读取图片文件信息、内容识别结论、图像基本信息、详细元数据和文件 hash。

**内容识别（`itb.inspect.v3` 起）**：格式从**文件内容**识别（magic 嗅探 + SVG 流式
XML 解析），从不依赖扩展名。支持识别 PNG / JPEG / GIF / WebP / BMP / TIFF / SVG：
其中 BMP、TIFF 可完整光栅解码（基于 `golang.org/x/image`）；SVG 会被识别为图片
（`recognized=true`）但**不做光栅解码**（`decode_supported=false`）——这是能力边界
而非文件损坏，没有显式 width/height 的 SVG 同样合法。SVG 识别后会做**完整 XML
结构校验**（解析到 EOF、单一根、无悬挂内容）：截断或结构损坏的 SVG 默认输出
`error.structure_invalid`，`--strict` 直接失败。

```bash
# 默认表格输出，默认计算所有 hash，默认输出详细数据
./itb inspect photo.jpg

# JSON 输出
./itb inspect --format json photo.jpg

# 只输出 sha256
./itb inspect --format plain photo.jpg

# 关闭详细数据
./itb inspect --no-detail photo.jpg

# 不计算 hash
./itb inspect --no-hash photo.jpg

# 只计算指定算法（可重复指定）
./itb inspect --hash sha256 --hash crc32 --no-detail --format json photo.jpg

# 上传前完整解码，逐帧检查 GIF 和动态 WebP
./itb inspect --strict --full-decode --format json image.png
```

<details>
<summary>命令参数</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `<src>` | (必填) | 输入图片路径 |
| `--format` | `table` | 输出格式：`table` / `json` / `plain`（`plain` 仅输出 SHA-256） |
| `--no-detail` | `false` | 不输出详细元数据 |
| `--detail` | `true` | 兼容保留（已从 help 隐藏），等价于不传 `--no-detail` |
| `--hash` | (全部) | 只计算指定算法（可重复：`sha256` / `sha1` / `md5` / `crc32`）；未指定时计算全部 |
| `--no-hash` | `false` | 不计算文件 hash（与 `--hash` 互斥） |
| `--strict` | `false` | 图像解析失败时直接返回错误 |
| `--full-decode` | `false` | 完整解码图片。逐帧检查 GIF 和动态 WebP，成功后报告帧数 |

</details>

哈希计算由共享的 `internal/filehash` 实现，采用**单次流式读取 + 读取后变化检测**：
hash 完成后复查文件（`os.SameFile` + size/modtime），检测到读取期间发生可观察变化
（就地修改、被替换或删除）时以 `E_SOURCE_CHANGED` 失败，不输出可信度存疑的摘要；
无法检测保留 size 与 modtime 的恶意并发修改。`plain` 输出要求 sha256 在计算集合中
（`--hash crc32` 之类的组合会报参数错误）。

JSON 契约版本为 `itb.inspect.v3`。v3 新增 `content` 内容识别对象：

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

| 字段 | 说明 |
|------|------|
| `format` / `canonical_extension` / `mime_type` | 识别出的规范格式名、规范扩展名与权威 MIME（来自格式注册表）；未识别时省略 |
| `recognized` | 文件内容是否被识别为受支持格式（含 SVG） |
| `decode_supported` | 是否存在光栅解码器；SVG 为 `false`（能力边界，非损坏） |
| `full_decode_supported` | 是否支持 `--full-decode`；SVG 为 `false`（对其使用该 flag 记录 warning） |
| `extension_matches` | 文件扩展名是否与识别出的格式一致（`.jpeg`/`.tif` 等 alias 也算匹配） |

检测流程分三个阶段：**内容识别 → 结构校验（`image.DecodeConfig`，SVG 以 XML
结构校验代替）→ 可选完整解码**。未识别内容保留 v2 行为
（`error.decode_config_failed`，`--strict` 报错）；已识别为 SVG 但文档结构损坏
的文件输出 `error.structure_invalid`（`--strict` 报错）。

默认检查不解码像素，可能漏掉后续帧的损坏。加上 `--full-decode` 后，`inspect` 逐帧解码 GIF 和动态 WebP。任一帧解码失败时，`--strict` 使命令失败。未启用 `--strict` 时，结果包含 `warnings` 和 `full_decode_ok=false`，不返回部分帧数。

| 字段 | 说明 |
|------|------|
| `full_decode_ok` | 未尝试时省略。完整解码成功为 `true`，失败为 `false` |
| `frame_count` | GIF 和动态 WebP 完整解码成功后的帧数。静态 WebP 省略此字段 |
| `animation_known` | `animated` 是否可信：JPEG/PNG/BMP/TIFF 恒为 `true`；GIF 需要 `--full-decode`；WebP 来自 VP8X 头嗅探 |
| `animated` | 动画状态，仅在 `animation_known=true` 时有意义 |
