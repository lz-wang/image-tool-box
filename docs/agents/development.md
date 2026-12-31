# 模块边界与命令注册

先核对[实现边界](../../AGENTS.md#实现边界)与[操作和输出契约](contracts.md)。

## 命令行

- [src/command.rs](../../src/command.rs) 组装 clap 命令树。条码、S3 和服务命令分别在同目录的 `barcode_command.rs`、`s3_command.rs` 和 `serve_command.rs` 定义。
- [build.rs](../../build.rs) 在编译期复用命令定义，生成四种 shell 的补全。增减命令时同步检查帮助、示例、补全和 `tests/help.txt`。只在核对变化后更新快照。
- [src/main.rs](../../src/main.rs) 解析命令并分派。各 `*_cli.rs` 只做参数映射和输出适配。把领域校验放在 CLI 和 HTTP 共同调用的模块中。不要另建一份 HTTP 命令树。
- 使用 Cargo 包版本。普通输出和终端样式由 [src/output.rs](../../src/output.rs) 处理。脚本只解析 JSON。更改字段前检查调用方和错误路径。

## 图像与文件

- [src/write.rs](../../src/write.rs) 处理静图输出和压缩。几何、文字水印和编解码分别在 `geometry`、`watermark`、`image` 及各格式模块。检查和比较使用 `inspect` 和 `compare`。
- [src/sequence.rs](../../src/sequence.rs) 处理多帧容器和显示帧。[src/animation.rs](../../src/animation.rs) 处理时间轴和帧输出。条码逻辑在 [src/barcode.rs](../../src/barcode.rs) 及相应子模块。
- [src/files.rs](../../src/files.rs) 负责普通文件、内容快照、身份核对和暂存提交。保持默认不覆盖。保护主输入、水印和其他辅助输入。提交前复核取消信号、文件身份和输出冲突。失败时清理暂存文件。
- `compare` 的两个路径都是输入，可以指向同一文件。显式原地压缩使用同目录暂存和原子替换。

## 服务与存储

- [src/httpapi.rs](../../src/httpapi.rs) 处理认证、并发、超时和响应。表单解析与操作分派见 `httpapi/form.rs` 和 `httpapi/operations.rs`。只给处理任务分配私有路径。客户端断开或超时时，后台任务释放资源后再归还容量。
- [src/storage.rs](../../src/storage.rs) 负责 S3 请求和结果。传输、列表和 TLS 分别在 `storage/transfer.rs`、`storage/listing.rs` 和 `storage/transport.rs`。对象键不能按本机文件路径归一化。
- 私有 CA、代理与凭据通过配置注入。不得记录签名、令牌、密钥或含敏感查询参数的 URL。只用隔离测试桶执行写入测试。
