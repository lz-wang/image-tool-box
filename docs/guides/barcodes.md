# 条码生成与解码

[中文](barcodes.md) · [English](barcodes-en.md) · [README](../../README.md)

## 条码生成与解码

```bash
itb barcode generate qr 'https://example.com' code.png --format json
itb barcode generate code128 ABC123 label.png --module-width 2 --module-height 80
itb barcode decode code.png --symbology qr --symbology micro-qr --symbology rmqr --format json
```

生成支持 `qr/code128/code39/ean13/ean8`；`micro-qr/rmqr` 仅解码。生成使用纯 Go，目标必须为 `.png`，自动创建不存在的父目录，完整写入同目录临时文件后提交；Unix 输出 PNG 权限统一为 `0644`。默认原子 no-clobber，已有文件需 `--force` 才替换。强制替换在 Unix 上使用同目录原子 rename，Windows 不保证原子替换；失败会清理暂存文件，不留下 partial。尺寸为整数像素，没有 DPI、毫米或系统字体依赖。

| 码制 | 生成输入 | 解码 |
|------|----------|------|
| `qr` | UTF-8 文本，L/M/Q/H 纠错 | ✅ |
| `micro-qr` / `rmqr` | 不支持生成 | ✅ |
| `code128` | 1–80 个 ASCII 字符 | ✅ |
| `code39` | 大写 A–Z、0–9、空格及 `-.$/+%`，无 checksum | ✅ |
| `ean13` | 12 位数字自动补校验位，或验证完整 13 位 | ✅ |
| `ean8` | 7 位数字自动补校验位，或验证完整 8 位 | ✅ |

<details>
<summary>条码参数、尺寸与 JSON 契约</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `--error-correction` | `M` | QR：`L/M/Q/H` |
| `--module-size` | `10` | QR 每个模块的像素边长 |
| `--border` | `4` | QR 每边 quiet zone 的模块数，允许 `0` |
| `--module-width` | `2` | 一维码最窄模块的像素宽度 |
| `--module-height` | `80` | 一维码条的像素高度，不含文字和留白 |
| `--no-draw-text` | `false` | 关闭一维码下方的固定字体文字 |
| `--force` | `false` | 完整暂存后替换已有生成目标（Unix 原子替换，Windows 不保证原子性） |
| `--symbology` | 全部七种 | decode 筛选，可重复；generate 的码制为 operand |
| `--format` | `table` | CLI 成功输出：`table/json` |

QR 输出边长为 `(矩阵模块数 + 2 × border) × module-size`。一维码居中，左右至少各留 10 个模块的 quiet zone，上下各留 10 px；文字默认开启，使用内置 `basicfont.Face7x13`，额外增加 20 px 高度。输出宽度取条码（含 quiet zone）与完整文字（左右各 10 px 留白）所需宽度的最大值，长文本不会裁剪。EAN 的 `data` 保留调用方输入，`encoded_text` 是包含校验位的实际编码文本。

```json
{
  "schema_version": "itb.barcode.generate.v1",
  "symbology": "ean13",
  "data": "690123456789",
  "encoded_text": "6901234567892",
  "draw_text": true,
  "output": {"path": "label.png", "format": "png", "width": 230, "height": 120, "size_bytes": 1234}
}
```

`size_bytes` 随实际编码结果变化；QR 结果另带 `error_correction`、`module_size` 与 `border`。生成工作集上限为 512 MiB。

解码接受 JPEG/PNG/WebP，经 JPEG EXIF Orientation 归一化并将透明区域铺白后扫描。默认搜索全部七种码制，返回多个码；相同文本在不同位置出现时保留各自结果。坐标基于归一化输入的左上角像素坐标，四点顺序为 top-left、top-right、bottom-right、bottom-left。输入最多 64 Mi 像素，单边最多 32768 px。

```json
{
  "schema_version": "itb.barcode.decode.v1",
  "input": {"path": "code.png", "width": 290, "height": 290},
  "codes": [{"text": "hello", "symbology": "qr", "points": [{"x":40,"y":40},{"x":250,"y":40},{"x":250,"y":250},{"x":40,"y":250}]}]
}
```

未检出码时仍成功退出并返回 `"codes": []`；损坏图片、无效码制或不可用的 reader 会失败。CLI 的 `--format json` 失败沿用 `itb.error.v1`，stdout 恰好一份 JSON、stderr 不重复。完整限制见 `itb barcode generate --help` / `decode --help`。

`internal/nativebin` 统一管理内嵌工具的按需提取与 SHA-256 缓存；解码通过内嵌 ZXing-C++ v3.1.1 reader，无需 Python、uv、CGO 或独立部署的 ZXing 文件。发行包仍只有 `itb`。

</details>
