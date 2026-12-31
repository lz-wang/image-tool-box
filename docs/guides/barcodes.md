# 条码生成与解码

## 生成 PNG

```sh
itb barcode encode qr 'https://example.org' --error-correction H --module-size 8 --border 4 -o qr.png --json
itb barcode encode code128 'ITB-123' --module-width 3 --module-height 90 -o labels/item.png
itb barcode encode code39 'BOX-42' --no-draw-text -o box.png
itb barcode encode ean13 690123456789 -o ean13.png
itb barcode encode ean8 1234567 -o ean8.png
```

按 `TYPE DATA` 顺序传参。`-o` 必填，自动创建父目录。仅经授权时用 `--if-exists replace` 替换已有文件。`--json` 报告仍使用 `itb.barcode.generate.v1`。

| 参数 | 默认值 | 说明 |
| --- | --- | --- |
| `--error-correction` | M | QR 纠错等级 L、M、Q、H |
| `--module-size` | 10 | QR 模块边长，单位为像素 |
| `--border` | 4 | QR 静区模块数，可为 0 |
| `--module-width` / `--module-height` | 2 / 80 | 一维码模块宽度和条高，单位为像素 |
| `--no-draw-text` | false | 隐藏一维码下方的文字 |

QR 接受 UTF-8。Code128 接受 1 至 80 个 ASCII 字符。Code39 使用大写标准字符。EAN13 和 EAN8 接受 12 或 7 位数字，可额外提供正确的校验位。保留前导零。

## 识别和验证

```sh
itb barcode decode qr.png --json
itb barcode decode labels/item.png --type code128 --type code39 --json
itb barcode decode ean13.png --type ean13 --json
```

- 静态 JPEG、PNG 和 WebP 在校正 EXIF 方向、铺白底后转为灰度。动图先用 `anim frame` 抽帧。默认搜索上述五码制及仅能识别的 `micro-qr` 和 `rmqr`。可重复指定 `--type`。
- `itb.barcode.decode.v1` 返回 `input` 和 `codes`。每项含 `text`、`symbology` 和 `points`。角点沿校正后图像顺时针排列。同一文本可出现在多处。空数组表示未检出。生成后建议回读并核对实际内容。
- CLI 解码单边最多 32,768 像素，总计最多 67,108,864 像素。工作集预算 512 MiB。大幅渐进式 JPEG 还可能需要 64 MiB 临时磁盘空间。HTTP 另有服务限制。
