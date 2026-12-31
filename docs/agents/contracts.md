# 操作与输出契约

参见[模块边界](development.md)和[验证步骤](testing.md)。使用 `itb <命令> --help` 核对参数。脚本升级时先读[迁移说明](../../README.md)。

## 文件与像素

- [静图](../guides/images.md)按内容识别格式。验证尺寸和资源上限后解码。几何变换按显示方向操作。旋转正数逆时针。指定宽高的 `fit` 不放大小图。输出路径使用 `-o`。
- 输出默认不覆盖。允许替换时仍拒绝输出与输入同一文件，包括等价路径、硬链接、符号链接和水印。普通压缩与 `--in-place` 分开测试。
- 处理 PNG 时检查调色板、透明度、色彩配置和解码像素。精确调色板保留零透明度下的 RGB。质量低于门槛时不能提交文件。
- 普通 WebP 使用标准规则解码。完整解码时核对实际 Alpha。无法判断历史像素时保留原件。禁止按画面外观自动猜测预测规则。见[历史 WebP 核验](../../tools/webp-compat/README.md)。
- [动画](../guides/animation.md)按画布、帧延时、播放次数和合成后的像素验证。覆盖局部帧、透明背景、处置方式、损坏尾帧和累计像素上限。拆帧失败不能留下部分正式输出。
- [条码](../guides/barcodes.md)按整数模块生成。校验码制、尺寸、静区、校验位和文字布局。测试生成后回读、多码、方向、反色、EXIF 和大图。Micro QR 和 rMQR 仅支持识别。

## 机器输出

- `--json` 成功时输出单个对象。检查 `schema_version` 和本操作所需字段。失败时读取 stdout 的 `itb.error.v1`。不要将终端颜色、提示或进度混入 JSON。
- 完整检查使用 `inspect --strict --full-decode --json`。检查为 `itb.inspect.v3`，比较为 `itb.compare.v1`，压缩为 `itb.compress.v2`。按各自契约处理缺失字段、无穷 PSNR 和警告。
- [S3](../guides/s3.md) 的 CLI 使用 `put`、`get`、`stat`、`list` 和 `rm`。上传下载的 schema 沿用 upload 和 download 命名。验证跳过、覆盖、并发创建、校验失败和续页。
- [HTTP v1](../guides/api.md) 沿用表单字段和 HTTP 状态。拒绝本地输出路径。分别验证 JSON、二进制正文、MIME、建议文件名、认证失败、请求限制与取消。
