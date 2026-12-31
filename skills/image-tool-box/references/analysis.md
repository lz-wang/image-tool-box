# 图片检查与质量比较

## 检查图片

`inspect` 只读。按要回答的问题选择检查深度。

```bash
# 识别格式、读取尺寸和元数据，跳过文件摘要
itb inspect --no-hash --json photo.jpg
# 只输出 SHA-256，适合和可信摘要比对
itb inspect --plain photo.jpg
# 仅计算选定的摘要
itb inspect --hash sha256 --hash crc32 --no-detail --json photo.jpg
# 上传前检查整个文件，解析或解码失败时退出码非零
itb inspect --strict --full-decode --json photo.png
```

- 默认输出人类可读报告，包含详细信息和所有摘要。`--no-detail` 省略详细信息。`--hash` 可重复选择 `sha256`、`sha1`、`md5` 或 `crc32`，与 `--no-hash` 互斥。`plain` 要求计算 SHA-256。
- 默认检查不解码全部像素。`--strict` 决定解析失败是否中止，`--full-decode` 决定解码深度。需要逐帧时长和局部矩形时用 `--frames`，它已包含完整解码。见[动图处理](animation.md)。
- 确认无损 WebP 的透明度需完整解码。只有头部信息时，不能据此判断所有像素是否不透明。

### 读取 itb.inspect.v3

| 判断目标 | 读取字段与处理方式 |
|---|---|
| 文件信息 | `file.size_bytes` 是文件字节数。按算法读取 `hashes.sha256` 等字段。缺少摘要时检查调用参数 |
| 真实格式 | 先看 `content.recognized`，再读 `content.format`、`canonical_extension`、`mime_type` 和 `extension_matches`。扩展名不符时以内容为准 |
| 能否解码 | `content.decode_supported` 和 `content.full_decode_supported` 表示能力。PNG、APNG、JPEG、GIF、WebP、BMP、TIFF 可解码。SVG 只校验 XML 结构，可能没有显式宽高 |
| 解码结果 | 检查 `image.decode_config_ok`、`image.width`、`image.height`。未执行完整解码时省略 `image.full_decode_ok`。非严格模式下即使退出成功，也检查 `error`、`warnings` 和完整解码结果 |
| 是否为动图 | 仅在 `image.animation_known=true` 时判断 `image.animated`。GIF 需完整解码才能确定。不要把缺失的帧数当作单帧 |

识别成功不保证能变换。静图格式限制见[图片处理](image-operations.md#输入和输出)。

## 质量比较

文件是否逐字节一致可用摘要检查。要评估重编码后的像素差异，用 `compare`。两个路径均为只读输入，允许同文件自比。两图应用 JPEG 和 WebP EXIF 方向后的尺寸必须相同。不要为得到分数而自动缩放、裁剪或补边。

```bash
itb compare original.jpg compressed.jpg
itb compare --metrics psnr small.png small.webp
itb compare --metrics psnr,ssim,ms-ssim --json original.png compressed.webp
```

| 短边 | 可选指标 |
|---|---|
| 1–10 像素 | 仅 `--metrics psnr` |
| 11–160 像素 | `--metrics psnr`、`--metrics ssim` |
| 至少 161 像素 | 还可用 `--metrics ms-ssim`。默认计算 PSNR 和 MS-SSIM |

- 用 `--metrics` 指定逗号分隔的指标列表。小图先按短边选择指标。每像素按 24 字节估算工作集，限 512 MiB。
- `--json` 返回 `itb.compare.v1`。PSNR 单位是 dB。若 `psnr_infinite=true`，结果中省略 `psnr`。
- 透明图按预乘 RGB 和 Alpha 比较。完全透明区域的隐藏颜色差异可能不影响分数。
- 两段动画须有相同的画布尺寸、帧数、每帧时长和播放次数。不能混合比较静图和动图。HTTP 不提供比较接口。
