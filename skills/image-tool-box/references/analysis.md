# 图片检查与质量比较

## 检查图片

`inspect` 只读。按要回答的问题选择检查深度。

```bash
# 识别格式、读取尺寸和元数据，跳过文件摘要
itb inspect --no-hash --format json photo.jpg
# 只输出 SHA-256，适合和可信摘要比对
itb inspect --format plain photo.jpg
# 仅计算选定的摘要
itb inspect --hash sha256 --hash crc32 --no-detail --format json photo.jpg
# 上传前检查整个文件，解析或解码失败时退出码非零
itb inspect --strict --full-decode --format json photo.png
```

- 默认输出表格，包含详细信息和所有摘要。`--no-detail` 省略详细信息。`--hash` 可重复选择 `sha256`、`sha1`、`md5` 或 `crc32`，与 `--no-hash` 互斥。`plain` 要求计算 SHA-256。
- 默认检查不解码全部像素。`--strict` 决定解析失败是否中止，`--full-decode` 决定解码深度。需要逐帧时长和局部矩形时用 `--frames`，它已包含完整解码。见[动图处理](animation.md)。
- 文件在计算摘要时发生可检测的变化会触发 `E_SOURCE_CHANGED`。等待文件稳定后重新检查。

### 读取 itb.inspect.v3

| 判断目标 | 读取字段与处理方式 |
|---|---|
| 文件信息 | `file.size_bytes` 是文件字节数。按算法读取 `hashes.sha256` 等字段。缺少摘要时检查调用参数 |
| 真实格式 | 先看 `content.recognized`，再读 `content.format`、`canonical_extension`、`mime_type` 和 `extension_matches`。扩展名不符时以内容为准 |
| 能否解码 | `content.decode_supported` 和 `content.full_decode_supported` 表示能力。PNG、APNG、JPEG、GIF、WebP、BMP、TIFF 可解码。SVG 只校验 XML 结构，可能没有显式宽高 |
| 解码结果 | 检查 `image.decode_config_ok`、`image.width`、`image.height`。未执行完整解码时省略 `image.full_decode_ok`。非严格模式下即使退出成功，也检查 `error`、`warnings` 和完整解码结果 |
| 是否为动图 | 仅在 `image.animation_known=true` 时判断 `image.animated`。GIF 需完整解码才能确定。不要把缺失的帧数当作单帧 |

识别成功不保证能变换。静图格式限制见[图片处理](image-operations.md#输入与输出)。

## 质量比较

文件是否逐字节一致可用摘要检查。要评估重编码后的像素差异，用 `compare`。两个路径均为只读输入，允许同文件自比。两图应用 JPEG EXIF 方向后的尺寸必须相同。不要为得到分数而自动缩放、裁剪或补边。

```bash
itb compare original.jpg compressed.jpg
itb compare --psnr small.png small.webp
itb compare --psnr --ssim --ms-ssim original.png compressed.webp
```

| 短边 | 可选指标 |
|---|---|
| 1–10 像素 | 仅 `--psnr` |
| 11–160 像素 | `--psnr`、`--ssim` |
| 至少 161 像素 | 还可用 `--ms-ssim`。默认计算 PSNR 和 MS-SSIM |

- 只要指定任一指标选项（含 `=false`），就只计算显式启用的项。全部关闭会报错。小图需显式选择可用指标。
- PSNR 以 dB 表示，有效通道相同输出 `+Inf`。SSIM 使用固定 11×11 高斯有效窗口，σ=1.5、K1=0.01、K2=0.03、L=255，不自动降采样。MS-SSIM 使用固定五尺度，权重依次为 0.0448、0.2856、0.3001、0.2363、0.1333。尺度间取 2×2 均值，尺寸减半后向上取整。
- 两图不透明时比较 RGB。任一像素不透明度低于 255 时比较预乘 RGB 和 Alpha。完全透明区域的隐藏颜色差异可能不影响分数。
- 两段动画必须有相同的画布尺寸、帧数、逐帧时长和播放次数。PSNR 汇总所有帧的平方误差和样本数。SSIM 和 MS-SSIM 取逐帧算术平均。不能混合比较静图和动图。
- 结果按 PSNR、SSIM、MS-SSIM 顺序输出文本，有限值保留六位小数。没有 JSON 或 HTTP 比较接口。
