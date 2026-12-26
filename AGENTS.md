# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 项目概述

`itb`（imagetoolbox）是一个用 Go 编写的图片处理 CLI 工具箱，基于 `urfave/cli/v3`。模块路径为 `imagetoolbox`，Go 版本见 `go.mod`（当前 1.26.x）。原生压缩工具（pngquant、oxipng、libjpeg-turbo 的 cjpeg/djpeg）和 ZXing-C++ reader 均以内嵌二进制形式分发。条码生成使用纯 Go；运行时无需 Python/uv 或外装 ZXing，Go 主程序保持 CGO-free。

## 常用命令

```bash
make go-check           # go mod verify + go vet（make check 为旧入口别名）
make go-test            # go test ./...（make test 为旧入口别名）
make go-build           # go build ./...，仅编译不产出二进制
make fmt                # gofmt 格式化全部 Go 文件
make fmt-check          # 仅检查 gofmt 差异，不修改文件
make build              # 编译 itb（注入 version ldflags）
make serve              # make build 后启动 HTTP API
make test-unit          # 跳过真实 MinIO integration/CLI E2E 的单元测试
make clean              # 删除 itb 构建产物
go test ./internal/resize -run TestApplyPercent -v   # 运行单个测试
go vet ./...            # 静态检查
```

构建产物为根目录的 `itb`（已被 gitignore）。CI 中固定使用 `CGO_ENABLED=0`，本地无需 CGO。

## 架构

### 适配器与领域层边界

- Domain 包是图片操作参数的唯一 Normalize/Validate 与业务规则来源。CLI 和 HTTP 只能将传输参数映射为领域 `Options`，不得通过调用 `cli.Command` 或复制业务分派来复用逻辑。
- HTTP API 只暴露 `compress`、`resize`、`crop`、`rotate`、`convert`、`grayscale`、`watermark`、`inspect`、`barcode/generate` 和 `barcode/decode`；S3 管理能力只由 CLI 暴露。
- CLI 图像命令以 `<src>` / `[dst]` operand 传递本地路径；HTTP 的 `input` 是对应 `<src>` 的 multipart 上传文件，操作选项通常沿用 CLI long flag 名称，`output` 与 `in-place` 不属于 HTTP 参数。HTTP `convert` 保留 transport-only `to`，由 adapter 构造临时输出路径；`internal/convert` 始终只从 outputPath 扩展名确定目标格式。`itb compare <src> <dst>` 是只读分析命令：两个 operand 都是输入（`dst` 是比较目标而非输出文件），因此 compare 绝不调用 `RejectSameFile`，同一文件自我比较合法。
- File-transform domain APIs own file-safety invariants. An output path must not resolve to the same underlying file as any input resource, including equivalent paths, hard links, and symlinks. In image-watermark mode the watermark image is also an input resource. In-place mutation must use an explicit temporary-file + atomic replacement workflow; adapters must not bypass this rule.
- HTTP API 是可信远程服务而非远程 Shell：不提供 WebUI、工作流、用户系统、数据库、任务队列、TLS/ACME 或 API S3 管理能力。
- S3 CLI resource operands use positional arguments: `upload <src> [key]`, `download <key> [dst]`, `stat/delete <key>`, and `list [prefix]`. Connection configuration and execution behavior remain flags/environment variables; do not reintroduce `--input`, `--output`, `--key`, or `--prefix`.
- `serve` 负责 HTTP server 生命周期；`internal/httpapi` 只负责 HTTP adapter。每个请求必须有独立临时目录并在结束时清理。

### 分层与依赖方向

```
main.go ──→ internal/cmd（CLI）──→ 各领域包 (compress/resize/convert/crop/rotate/watermark/...)
   │                                │
   └──→ internal/httpapi（HTTP API）┴──→ internal/imageio（共享的编解码/格式/铺底/取色层）
```

- `internal/cmd`：所有 `cli.Command` 定义、flag 绑定、文件 IO 与错误打印。命令逻辑只做参数解析和编排，真正处理委托给领域包。失败输出统一经 `ExecuteArgs`：请求 `--format json` 时任何失败在 stdout 输出恰好一份 `itb.error.v1` 文档并返回 `ErrReported`（main 不再向 stderr 重复打印）；Action 以 `operationError("<op>", err)` 标注操作名。
- 领域包（`resize`、`convert`、`grayscale`、`crop`、`rotate`、`watermark`、`compress`、`compare`、`s3`、`inspect`）：接受 `Options` 结构体、操作 `image.Image` 或文件路径，**不依赖 urfave/cli**。这种解耦使 Web API 能直接复用领域包的处理函数。
- `internal/imageio`：跨领域共享的格式归一化（`NormalizeFormat`/`FormatFromPath`）、保存（`Save`/`SaveWithFormat`）、编码（`Encode`，含 JPEG/PNG/WEBP）、透明图铺底（`Flatten`）、十六进制颜色解析（`ParseHexColor`）。新增格式编解码应集中在这里。
- `internal/s3`：存储后端，通过 `cmd/s3.go` 暴露为子命令。`ITB_S3_*` 环境变量由 CLI 层（urfave/cli 的 `Sources`）解析注入，优先级为 CLI flag > 环境变量 > 默认值；`internal/s3` 是纯领域包，自身不读取环境变量。注意：存储后端仅暴露为 CLI 子命令，HTTP API 不提供任何存储相关 API。
- `internal/filehash`：跨命令共享的文件哈希 utility（单遍流式多算法摘要 + 读取后可观察变化检测 `VerifyUnchanged`）。inspect/selective hashing、compress 报告与 S3 上传快照共用；不提供 CLI 命令。
- `internal/stablefile`：内部"稳定源快照"原语（复制到私有临时文件 + 单遍 SHA-256 + `VerifyUnchanged`）。compress 与 S3 upload 共用，保证报告摘要与实际处理内容严格对应（消除 hash 后源被替换的 TOCTOU）；不提供 CLI 命令，不扩大功能边界。
- `internal/httpapi`：`itb serve` 的标准库 HTTP API（`/api/v1`），直接调用领域包而非 CLI 子进程。
- `internal/nativebin`：共享内嵌原生工具注册、按工具惰性提取、SHA-256 内容寻址缓存与原子写入；不得在 barcode 复制 compress 提取逻辑。
- `internal/barcode`：纯 Go PNG 生成及 Gray8 → reader 解码领域层，独占参数校验、像素计划、文件原子提交与公开 schema；无 CLI/HTTP 依赖。
- `watermark.AddFile` 是文件级水印领域入口。渲染 helper 必须保持包私有，CLI/HTTP adapter 不得绕过该入口。

### 命令注册约定

每个命令位于 `internal/cmd/<name>.go`，导出一个 `newXxxCommand() *cli.Command` constructor。根命令在 `root.go` 的 `New(version)` 中一次性显式拼装命令树，`Execute(ctx, version)` 由 `main.go` 调用并注入版本号（`-ldflags "-X main.version=..."`）。

**注意**：`cmd` 包内**禁止包级可变状态**——flag 值一律通过 Action 内的 `cmd.String()`/`cmd.Int()`/`cmd.Bool()` 读取，不引入包级 flag 变量或 `init()` 注册。

### HTTP API 约束（internal/httpapi）

- Web handler 直接构造领域 `Options`，与 CLI 命令参数状态完全隔离，保证并发 HTTP 请求互不污染。
- 图片处理端点统一 `multipart/form-data`，使用 CLI long flag 名称；图片结果以二进制流返回并带 `Content-Disposition` 与 `X-ITB-*-Size` 头，inspect/条码解码返回 JSON。条码生成仅接受 scalar 字段，没有 input 文件。
- 每个请求使用独立临时目录（`os.MkdirTemp`），`defer` 清理；不引入数据库/session/任务系统。
- 安全边界：默认只绑定 `127.0.0.1`；远程部署必须使用 `ITB_API_TOKEN` Bearer token 和反向代理保护。`--no-auth` 仅限 loopback 开发。
- 上传文件名经 `sanitizeFilename` 清洗，防止路径穿越。

### 内嵌二进制机制（核心约束）

`main.go` 通过 `//go:embed bins/**` 把 `bins/<os>-<arch>/` 下的原生工具嵌入二进制（平台目录被 gitignore，由 CI 构建注入；`bins/README.md` 是 embed 的兜底匹配文件，必须保留在 git 中，否则全新 checkout 无法编译）：

1. `nativebin.Init(embed.FS)` 在 `main` 启动时注入 FS（避免领域包直接依赖 `main`）。compress 的 `InitBinaries` / `EnsureBinary` 保留为兼容 facade。
2. 首次 `nativebin.Ensure(ID)` 按工具独立 `sync.Once`，按 `runtime.GOOS-GOARCH` 读取对应平台工具，提取到用户缓存 `itb/bins/<platform>/<sha256>/<tool>`。复用前校验内容 SHA-256；临时写入、同步、原子替换确保完整缓存。条码生成不会提取 reader。
3. 平台映射在 `internal/nativebin/registry.go` 的 `binaryPaths`。**新增平台或工具必须同步更新该映射**，并按 `docs/agents/build-bins.md` 的约定把产物放入 `bins/<os>-<arch>/`（Windows 一律带 `.exe`）。

### barcode 契约

- 生成 `qr/code128/code39/ean13/ean8`，Micro QR/rMQR 仅解码。纯 Go generator 固定 `boombuler/barcode v1.1.0`；PNG-only、整数像素，没有 DPI/mm 或系统字体行为。
- QR 默认 M、module-size=10 px、border=4 modules，支持 L/M/Q/H。线性码 module-width=2 px、bar height=80 px、左右各 10 modules quiet zone、上下各 10 px；默认 `basicfont.Face7x13` 文字另占 20 px。Code39 大写标准字符集、无 checksum；EAN 接受 payload 或正确完整校验码，保留 `data` 并另报 `encoded_text`。
- Code128 的 1..80 ASCII 字符限制由领域层校验。线性码计划宽度须容纳完整固定字体文字及左右各 10 px 留白，条码居中并保留至少十模块 quiet zone；HTTP 按完整输出计划准入。
- `GeneratePlan` 在大画布分配前返回 Width/Height/WorkingBytes。`WriteFile` 自动创建父目录，PNG 完整写入同目录临时文件后提交；非 force 使用原子 no-clobber，force 使用 rename（Unix 原子替换，Windows 不保证原子性）。失败清理暂存文件，提交前失败保留旧文件。
- `DecodeFile` 通过 `imageio.Probe` / `OpenStatic` 接受 JPEG/PNG/WebP，JPEG EXIF 归一化，Go 铺白并转 Gray8。七码制、多个结果与四点定位；相同文本不同位置不得按文本去重，未检出码是成功 `codes: []`。
- ZXing-C++ 固定 v3.1.1，`native/zxing-reader` reader-only（无 writer/codec/path/network）。stdin 私有 ITBZ v1 Gray8 帧，stdout 内部严格 JSON；`exec.CommandContext` 跟随取消/超时，stdout/stderr 有界。Linux 固定 manylinux_2_28 完全静态链接，原 ABI allowlist 不放宽。
- HTTP 生成 scalar → GeneratePlan → 输出尺寸/像素/工作集准入；解码 Probe → 输入尺寸/像素/工作集准入 → OpenStatic，禁止在准入前分配像素。decode JSON 的 path 是清洗后的客户端文件名，不能泄漏临时目录。
- 原生 CI 在六个平台强制测试 Micro QR/rMQR。`native/zxing-test-writer` 的 NEW/experimental writer 仅生成临时 fixture，绝不 embed、安装或发布。

### 两套格式检测

- `compress.DetectFormat(io.ReadSeeker)`：基于文件头，返回小写格式名（`"png"`/`"jpeg"`），用于压缩命令分流。
- `imageio.DetectFormat(path)`/`FormatFromPath`：返回 `Format` 枚举，供通用编解码使用。改动格式支持时两者都要顾及。

### compare 指标契约

`internal/compare` 是只读分析领域包，指标数学定义锁死，不得为小图或兼容性悄悄改变：

- 默认指标为 PSNR + MS-SSIM（`DefaultMetrics`）；CLI 一旦显式提供任意指标 flag，只计算显式选择的指标（transport 语义在 `cmd/compare.go` 的 `resolveCompareMetrics`，全部显式关闭直接报错）。
- SSIM 固定 11×11 高斯窗口、sigma 1.5、K1=0.01、K2=0.03、L=255，'valid' 窗口，不做自动 downsample，最小 11×11。
- MS-SSIM 固定五尺度与 Wang 权重，2×2 均值降采样（ceil 半除），短边 >= 161；**绝不为了小图自动减少 scale 数**——那样同一数值会代表不同的数学定义。
- 尺寸不一致直接报错，绝不隐式 resize/crop/pad；identical 的 PSNR 输出 `+Inf`，不用有限数值替代。
- 颜色契约：都不透明比较 R/G/B；任一图存在 alpha != 255 时切换为 premultiplied R/G/B + A（itb 自定义 alpha-aware 变体）。
- 仅由 CLI 暴露，不进入 HTTP API；输入统一走 `imageio.OpenStatic`（JPEG EXIF Orientation 已归一化）。

### grayscale 契约

- `internal/grayscale` 独占 Options 默认值、校验、BT.601 风格非线性 luma、透明度合成、量化与抖动；输出 `*image.Gray`、零原点、不改变逻辑尺寸。
- 默认 256 灰阶、白色不透明背景、无抖动；2/4/16 灰阶支持蛇形 FS（两行 float64 误差缓存）和固定 Bayer 4×4。PNG 始终 Gray8，不按灰阶数打包 Gray4/Gray1；有损编码可能改变离散灰度值。
- `ConvertFile` 是 CLI/HTTP 文件入口：JPEG/PNG/WebP + EXIF 归一化，拒绝同文件/硬链接/符号链接，按最终目标扩展名编码，同目录完整暂存后替换；提交前失败保留旧目标。所有格式均先合成不透明背景。
- HTTP `grayscale` 与 `convert` 一样保留 transport-only `to`；默认 png。Probe 后、完整解码前调用 `ResolveWorkingSet`，按 `12WH` + FS 的 `16(W+2)` 估算准入（非进程内存硬上限）。CLI 默认 `<name>_grayscale.png`；`--format json` 仅改变失败输出，成功为文本。

### rotate 契约

`internal/rotate` 是图像旋转领域包，以下语义锁死：

- positive angle = CCW（正角度逆时针，负角度顺时针，与 watermark 的 `imaging.Rotate` 语义一致）
- arbitrary rotations follow imaging's rotated bounding-box canvas, not a strict full-containment guarantee（任意角度按 imaging 旋转包围盒规则调整画布，非严格完整容纳保证）
- uncovered pixels are transparent before encoding（未覆盖像素在编码前保持透明）
- JPEG therefore flattens to white through `imageio.Save`（JPEG 最终由 imageio.Save 铺白色，rotate 自身不引入背景参数）
- Resolve dimensions must equal Apply output bounds（`Resolve(bounds).size == Apply(img).Bounds().size`，测试锁定；`rotatedSize` 复刻 imaging v1.6.2 的推导语义，升级依赖后漂移会立即暴露）
- HTTP performs output admission before allocation（HTTP 先 Probe 逻辑尺寸 → `rotate.Resolve` → `validateImageSize` 计划输出准入 → `Plan.WorkingBytes` 不超过 `MaxWorkingBytes` 工作集准入，再执行分配）

## 稳定机器可读 schema

脚本消费方以 `schema_version` 判断契约版本，修改任何字段前必须评估破坏性并在 CHANGELOG 记录：

| Schema | 输出面 | 要点 |
|--------|--------|------|
| `itb.error.v1` | 所有命令 `--format json` 失败时的 stdout | `schema_version` / `operation` / `error{code,message,retryable,http_status,provider_code}`；稳定 `E_*` 错误码清单见 `internal/cmd/error.go`；stdout 恰好一份 JSON，stderr 不重复 |
| `itb.inspect.v3` | `inspect --format json` | 新增 `content` 内容识别对象（format/canonical_extension/mime_type/recognized/decode_supported/full_decode_supported/extension_matches）；保留 `decode_config_ok`/`full_decode_ok`/`frame_count`/`animation_known`/`animated` |
| `itb.compress.v1` | `compress --format json` | input/output（path/format/size/sha256）、quality、processor（`pngquant+oxipng` / `djpeg+cjpeg` 固定命名）、elapsed_ms |
| `itb.barcode.generate.v1` | `barcode generate --format json` | symbology/data/encoded_text/draw_text、QR 选项、output（path/format/width/height/size_bytes） |
| `itb.barcode.decode.v1` | `barcode decode --format json`、HTTP decode | input（path/width/height）、codes（text/symbology/points）；空数组成功 |
| `itb.s3.list.v2` | `s3 list --format json` | 结构化对象（bucket/prefix/complete/count/pages/next_continuation_token/objects）；v1 为裸数组 |
| `itb.s3.upload.v2` | `s3 upload --format json` | 新增 `status`（uploaded/skipped/reused）；`skipped`/`reason` 兼容保留 |
| `itb.s3.download.v2` | `s3 download --format json` | 新增 `status`（downloaded/reused）与 `content_type` |

`itb.s3.stat.v1` 维持 v1 不变。

## 测试约定

- 表驱动 + `t.Run`，测试文件与被测代码同包（如 `package resize`）。
- 不使用 `testdata/`，测试中用 `image.NewNRGBA` 等就地合成图片，避免二进制 fixture。
- 根目录的 `test-images/` 仅作手动验证（已 gitignore），不要在测试里引用。
- 纯 Go 单测不依赖内嵌的原生二进制；涉及 `compress` 的集成测试才会触发解压流程。
- `internal/s3/minio_test.go` 包含真实 MinIO 的领域集成测试和编译后 `itb` 二进制 CLI E2E（upload/stat/download/skip/metadata/cache-control/overwrite/verify/delete + path-style，以及 list 分页、skip-matching、条件上传、期望值校验、本地复用与 stdout/stderr 单 JSON 文档契约）。CI 通过 `scripts/start-ci-minio.sh` 从固定 release commit 构建临时 loopback 服务，分别执行两层测试并清理；本地默认跳过，可用 `ITB_TEST_MINIO_ENDPOINT`（默认 `http://127.0.0.1:9000`）、`ITB_TEST_MINIO_ACCESS_KEY`/`ITB_TEST_MINIO_SECRET_KEY`（默认 `minioadmin`）指向自建实例运行。
- `internal/cmd/e2e_test.go` 是不依赖 MinIO 的编译后二进制 E2E：inspect 内容识别契约（PNG/JPEG/GIF/WebP/BMP/TIFF/SVG/伪装 SVG/损坏 TIFF、`--hash sha256` 选择性哈希）、`itb.error.v1` stdout/stderr 单文档契约与 compress 失败不留 partial，随 `make test-unit` 真实执行。
- `internal/barcode/native_test.go` 覆盖真实七码制、roundtrip、多码、旋转/反色、EXIF 与协议；`internal/cmd/barcode_e2e_test.go` 覆盖 compiled CLI。缺失 reader 时仅原生测试跳过；CI 设置 `ITB_REQUIRE_BARCODE_NATIVE=1` 与测试 writer 路径，缺失直接失败。

## 文档约定

- 仓库维护双语 README：中文 `README.md`、英文 `README.en.md`，两者页首通过互链相互引用（中文顶部链向英文版，英文顶部链向中文版）。
- 任何对功能、命令、flag、参数、示例、环境变量或目录结构的变更，**必须同步更新两个 README**，严禁只改其一。
- 两个文件的小节结构与 `<details>` 折叠块应一一对应；新增、删除、重命名内容时同步处理两侧。
- 翻译时命令、flag、参数名、代码块保持原样，只翻译说明性文字；表头在英文版用 Option / Default / Description。

## 外部工具与 CI

构建前阅读[原生工具构建指南](docs/agents/build-bins.md)。命令示例从 [README](README.md) 进入。修改功能时同步核对中英文指南。

`docs/agents/build-bins.md` 记录 pngquant（3.0.3）、oxipng（v10.1.0）、libjpeg-turbo（3.1.3）、ZXing-C++（v3.1.1）的版本与平台构建方式。`.github/workflows/build-binaries.yml` 与 `release.yml` 在 CI 中从源码构建这些原生工具，注入 `bins/`，最后用 `CGO_ENABLED=0` 构建 darwin/linux/windows × amd64/arm64；macOS/Linux 打 `.tar.gz`，Windows 打 `.zip`。Release 会发布六个平台归档及各自 SHA-256 校验和。原生工具通过 `go:embed` 编入 `itb`；最终发行归档只包含 `itb`，无需独立携带 `bins/` 目录。

## Release and Homebrew publishing

发布标签必须是 `vX.Y.Z`。`release.yml` 会先执行 `make check` 与 `make test-unit`，再分别执行真实 MinIO 领域集成测试和 CLI E2E，然后构建六个平台归档、创建 GitHub Release、上传归档及校验和到 `/Shares/github/<owner>/<repo>/<version>/`，最后从已发布资产读取四个 macOS/Linux 校验和，生成、审计、安装并测试 `lz-wang/homebrew-tap` 的 `Formula/itb.rb` 后才推送 Formula。

发布前运行 `make check`、`make test` 与 `git diff --check`；推送带注释标签后，确认 GitHub Release 的六个归档和六个 `.sha256` 文件，以及 Homebrew Formula 提交均已完成。`HOMEBREW_TAP_TOKEN` 必须对 `lz-wang/homebrew-tap` 具有 Contents 读写权限；WebDAV 凭据与可选 Pushover 通知均通过 GitHub Actions Secrets 配置，绝不写入仓库。

## skills/image-tool-box

`skills/image-tool-box/` 是随仓库签入的中文 Skill（`.gitignore` 中显式 `!skills/image-tool-box/**` 保留），名称为 `image-tool-box`，可执行程序仍叫 `itb`。入口只保留共用流程与约束，安装方式、图片处理、条码、S3 和 HTTP API 用法按需从 `references/` 加载。修改 CLI 行为时同步检查其 `SKILL.md` 与相关参考文档是否需要更新。

## 开发约定（来自全局规则）

- Go 代码统一使用 **Tab** 缩进；使用内置 Edit 工具时 `old_string`/`new_string` 必须用 Tab 匹配。
- 文件读写只用 Read/Write/Edit，禁止 `sed`/`awk`/`cat` 等编辑文件内容。
