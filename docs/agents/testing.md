# 验证与发布

## 本地检查

- 用 `make help` 查看命令。用 `make setup` 或 `make ci-install` 按现有 go.mod 和 go.sum 准备依赖。
- `make ci` 顺序执行依赖准备、静态检查、不含 MinIO 的测试和本地构建。它不会构建原生工具。用 `make version` 查看默认注入版本。
- `make coverage` 对 test-unit 的范围生成非空 `coverage.out`。Build 使用这一轮测试，不重复运行 test-unit。用 `make test-race` 单独运行指定包的竞态测试。所有 Go 测试目标均使用 `-count=1` 禁用测试结果缓存。
- 用 `python3 -B -m unittest discover -s .github/scripts` 离线验证归档和发布脚本。

- `make fmt` 用 gofmt 改写全部 Go 文件。
- 只读检查格式用 `make fmt-check`。
- `make serve` 先构建，再启动 HTTP API。
- `make clean` 删除构建产物。
- 只运行指定用例时，用完整名称匹配，例如 `go test ./internal/resize -run ^TestApplyPercent$ -v`。
- 表驱动 + `t.Run`，测试文件与被测代码同包（如 `package resize`）。
- 不使用 `testdata/`，测试中用 `image.NewNRGBA` 等就地合成图片，避免二进制 fixture。
- 根目录的 `test-images/` 仅作手动验证（已 gitignore），不要在测试里引用。
- 纯 Go 单元测试不依赖内嵌工具。压缩与条码解码的原生集成测试另行验证。
- `make test-unit` 包含 `internal/cmd/e2e_test.go`。检查 PNG、JPEG、GIF、WebP、BMP、TIFF、SVG、伪装 SVG、损坏 TIFF、选择性 SHA-256、单份错误 JSON 和压缩失败清理。
- 动图回归见 `internal/animation`、`internal/cmd/animation_e2e_test.go` 和 `internal/httpapi/animation_test.go`。验证局部帧、透明度、时间轴、损坏帧、资源限制及失败时保留原文件。
- `internal/barcode/native_test.go` 验证七码制、往返、多码、旋转、反色、EXIF 和协议。`internal/cmd/barcode_e2e_test.go` 测试编译后的程序。普通测试缺 reader 时仅跳过原生项。CI 按[原生验收步骤](build-bins.md#原生测试与-fixture)指定测试 writer，并用 `ITB_REQUIRE_BARCODE_NATIVE=1` 将缺失工具视为失败。

## MinIO 验证

- 先准备隔离的 MinIO。分别运行 `make test-minio` 和 `make test-minio-cli`。服务不可用时两项均报错。

- 使用隔离实例。测试默认探测 `http://127.0.0.1:9000`。可用 `ITB_TEST_MINIO_ENDPOINT`、`ITB_TEST_MINIO_ACCESS_KEY`、`ITB_TEST_MINIO_SECRET_KEY` 指定实例及测试凭据。普通模式不可达时可跳过。CI 用 `scripts/start-ci-minio.sh` 从固定提交构建临时回环服务，设置 `ITB_REQUIRE_MINIO=1`，测试后清理。
- `internal/s3/minio_test.go` 分别执行领域集成和编译后 CLI 端到端测试。核对上传、查询、下载、跳过、元数据、缓存控制、覆盖、校验、删除、路径寻址和分页。覆盖匹配跳过、条件上传、期望值校验、本地复用及 stdout/stderr 单 JSON 契约。

## Build 缓存

- 只有 main 上的推送和手动 Build 在对应检查通过后保存工具。Release 仍从源码构建，PR 不写入工具缓存。
- [工具缓存](../../.github/actions/tool-cache/action.yml)分别保存 MinIO 可执行文件、每个平台的五个原生工具及测试 writer。writer 始终留在临时目录。禁止缓存服务数据、测试结果和发布归档。
- [缓存脚本](../../scripts/ci-tools.py)按目标平台、Runner 镜像版本、构建脚本、工作流和对应源码生成精确键。MinIO 额外使用 Go 版本，非 Linux 原生工具使用实际 Rust 版本。Linux 容器 digest、固定 Rust 版本和上游提交由构建脚本指定。
- 未命中、缺文件或 SHA-256 不符时重新构建。损坏的不可变缓存需要删除对应条目或更新键。校验和只检测损坏。不要放宽写入范围或接收其他分支的二进制。
- 每轮重新启动隔离 MinIO，验证平台依赖、条码契约和压缩行为，并重新构建 itb。每种缓存仅有一个命中或未命中步骤执行。按相同提交比较首次和预热后的耗时，核对测试均实际执行。

## 构建报告和通知

- 主分支推送和主分支手动构建通过临时制品传递覆盖率。只有 Codecov 上传任务使用 OIDC。报告生成失败会阻断构建，传输失败不阻断。PR 执行相同测试，不上传覆盖率或 WebDAV 归档，也不发送通知。
- 构建和发布通过 `notify.yml` 分别发送一条 Pushover 汇总。汇总包含本次尝试的起止时间、耗时和阶段结果。未分配 Runner 且没有执行步骤就取消的任务仍计入整体耗时，但不计入 Runner 累计用时和最慢任务。Build 还汇总缓存命中次数。只有上传成功才附 Codecov 链接。缺任一通知凭据时跳过。
- 手动发布按标签检出并锁定提交。测试、构建和发布使用同一 SHA。发布前复核标签指向。Linux 使用 `make bins` 和 `make verify-bins`。Unix 优先使用 Makefile 的 MinIO 测试、原生测试和带版本号的构建目标。旧标签缺少相应目标或输出路径参数时，工作流继续运行原有 Go 命令。Windows 保留 PowerShell 和 Go 命令。

## Skill 验证

修改 `skills/` 后执行 `python3 scripts/verify-skill.py`。需要 Python 3.10+、Node.js 24 和 npm。脚本用 `npx` 获取固定版本 `skills@1.13.1`，禁用安装遥测。它在临时工作目录和独立用户目录中验证本地候选版本的发现、Codex 安装、文件内容和相对链接。独立的 Skill 工作流也覆盖仅修改 Skill 文档的提交。

从 v0.12.1 起，Release 在 Linux amd64 打包前追加参数 `--tag "$RELEASE_TAG" --binary dist/itb-linux-amd64/itb`。脚本核对标签、最新变更日志、Skill 和实际程序版本，并检查只读图片识别结果。更新最低版本时，单独验证该版本的示例。发布后另用 README 的命令核对远端分发，不以本地检出结果代替。

## 发布

- 发布前运行 `make check`、`make test` 和 `git diff --check`。确认 `HOMEBREW_TAP_TOKEN` 对 `lz-wang/homebrew-tap` 有 Contents 读写权限。WebDAV 凭据和可选 Pushover 通知使用 Actions Secrets，禁止写入仓库。
- `build-binaries.yml` 与 `release.yml` 按[原生构建指南](build-bins.md)从源码构建工具并注入 bins。macOS、Linux、Windows 各构建 amd64 和 arm64。前两者使用 tar.gz，Windows 使用 zip。每个发行包包含对应平台的 itb 程序、LICENSE 和 LICENSE-THIRD-PARTY.md。每个平台都解压实际发行包，逐项比对文件并运行 `itb version`。
- 发布使用 `vX.Y.Z` 附注标签。工作流先运行 `make check`、`make test-unit`，再运行两层 MinIO 测试。手动发布旧标签时，发布和归档脚本取自工作流的提交。
- 发布前用 [release_assets.py](../../.github/scripts/release_assets.py) 检查六个发行包和六个同名 `.sha256` 文件。缺少文件、多出文件、文件名或摘要不符时停止发布。重试时先下载现有附件。仅补传缺失文件，同名文件内容不符时停止。上传后再次下载并核对摘要。
- GitHub Release 验证通过后，工作流尝试将这 12 个文件归档到 WebDAV 的 `/Shares/github/<owner>/<repo>/<version>/`。归档失败不阻断 Homebrew 更新。
- 创建 GitHub Release 后，Ubuntu 上的 Homebrew 任务检查发布标签是否仍对应最新版本。若标签不是最新版本，或现有配方的版本更高，工作流跳过更新。此时通知将 Homebrew 标为 `SKIPPED`，不影响发布成功状态。更新前，任务下载 macOS 和 Linux 各两个架构的发行包。核对实际 SHA-256 与对应校验文件后，任务生成 `Formula/itb.rb`。仅在配方有变更时提交并推送到 `lz-wang/homebrew-tap`。发布任务不运行 `brew` 命令。
- 推送附注标签后，核对 GitHub Release 的六份归档及六份 `.sha256`，并核对 Homebrew 配方。
