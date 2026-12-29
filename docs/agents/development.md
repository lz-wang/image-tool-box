# 模块边界与适配器

先读[文件安全与访问边界](../../AGENTS.md#实现边界)。图像处理与 JSON 输出见[操作与输出契约](contracts.md)。

## 命令与参数

- `internal/cmd` 负责命令、选项、文件 I/O 和结果输出。Action 用 `operationError("<op>", err)` 标记错误。请求 `--format json` 时，`ExecuteArgs` 只向 stdout 写一份 `itb.error.v1` 并返回 `ErrReported`。main 不再向 stderr 重复打印。
- 领域函数接收 `Options`、图像或文件路径，不得依赖 `urfave/cli`。
- 在 `internal/cmd/<name>.go` 定义包内构造函数 `newXxxCommand() *cli.Command`。在 `root.go` 的 `New(version)` 显式组装命令树。`main.go` 调用 `Execute(ctx, version)`，版本由 `-ldflags "-X main.version=..."` 注入。
- 禁止在 cmd 包使用包级可变状态或 `init()` 注册。Action 用 `cmd.String()`、`cmd.Int()` 或 `cmd.Bool()` 读取选项。
- CLI 图片操作用 `<src>` 与 `[dst]`。HTTP 用 multipart 的 `input` 接收源文件，不接受 `output` 和 `in-place`。HTTP convert 仅在适配层按 `to` 生成临时路径。领域层只看输出扩展名。`itb compare <src> <dst>` 的两项均为输入，允许自比较，不调用 `RejectSameFile`。
- 用 `upload <src> [key]`、`download <key> [dst]`、`stat <key>`、`delete <key>` 和 `list [prefix]`。连接与执行配置用选项或环境变量。不要恢复 `--input`、`--output`、`--key` 或 `--prefix`。
- `internal/cmd/s3.go` 通过 CLI 的 `Sources` 解析 `ITB_S3_*`。命令行选项优先于环境变量，环境变量优先于默认值。`internal/s3` 不读环境变量。

## HTTP 请求

- HTTP API 只暴露 `compress`、`resize`、`crop`、`rotate`、`convert`、`grayscale`、`watermark`、`inspect`、`barcode/generate` 和 `barcode/decode`；S3 管理能力只由 CLI 暴露。
- 不提供远程 Shell、WebUI、工作流、用户系统、数据库、会话、任务队列或 TLS/ACME。
- `serve` 管理服务生命周期。`internal/httpapi` 只实现标准库 HTTP 适配器，接口前缀为 `/api/v1`。
- 每个 handler 独立构造领域 `Options`，不得共享 CLI 状态。
- 图片端点使用 `multipart/form-data`，选项沿用 CLI 长名称。图片响应返回二进制流、`Content-Disposition` 和 `X-ITB-*-Size`。`inspect` 和条码解码返回 JSON。条码生成只收标量字段，不传文件。
- 每个请求用 `os.MkdirTemp` 创建独立目录，用 `defer` 清理。
- 上传文件名经 `sanitizeFilename` 清洗，防止路径穿越。

## 共享实现

- 静图编解码集中在 `internal/imageio`。动图使用 `imageio.AnimationFormat` 检测容器，`internal/animation` 负责解码、合成、时间轴、资源检查与写出校验。禁止绕过 `OpenStatic` 的动画保护。复用 `NormalizeFormat`、`FormatFromPath`、`Save`、`SaveWithFormat`、`Encode`、`Flatten` 和 `ParseHexColor`。
- `compress.DetectFormat(io.ReadSeeker)`：基于文件头，返回小写格式名（`"png"`/`"jpeg"`），用于压缩命令分流。
- `imageio.DetectFormat(path)`/`FormatFromPath`：返回 `Format` 枚举，供通用编解码使用。改动格式支持时两者都要顾及。
- inspect 的选择性哈希、压缩报告和 S3 上传快照共用 `internal/filehash` 的单遍多摘要及 `VerifyUnchanged`。不新增哈希命令。
- 压缩和 S3 上传使用 `internal/stablefile`。一次复制到私有临时文件并计算 SHA-256，再用 `VerifyUnchanged` 检查变化。实际处理快照，确保摘要对应处理内容。不新增快照命令。
- `watermark.AddFile` 是文件级水印领域入口。渲染 helper 必须保持包私有，CLI/HTTP adapter 不得绕过该入口。
- `internal/nativebin` 统一注册、按需提取和原子写入缓存。条码模块不得复制压缩器提取逻辑。
- 启动时由 main 调用 `nativebin.Init(embed.FS)`。保留 compress 的 `InitBinaries` 和 `EnsureBinary` 兼容入口。
- `nativebin.Ensure(ID)` 按工具用 `sync.Once` 提取当前系统与架构的文件。用户缓存路径为 `itb/bins/<platform>/<sha256>/<tool>`。临时写入并同步后原子替换，复用前校验 SHA-256。条码生成不提取 reader。
- 新增平台或工具时同步更新 `internal/nativebin/registry.go` 的 `binaryPaths`。按[原生构建指南](build-bins.md)写入 `bins/<os>-<arch>/`。Windows 工具名带 `.exe`。
