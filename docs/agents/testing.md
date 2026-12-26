# 验证与发布

## 本地检查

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
- `internal/barcode/native_test.go` 验证七码制、往返、多码、旋转、反色、EXIF 和协议。`internal/cmd/barcode_e2e_test.go` 测试编译后的程序。普通测试缺 reader 时仅跳过原生项。CI 按[原生验收步骤](build-bins.md#原生测试与-fixture)指定测试 writer，并用 `ITB_REQUIRE_BARCODE_NATIVE=1` 将缺失工具视为失败。

## MinIO 验证

- 使用隔离实例。测试默认探测 `http://127.0.0.1:9000`。可用 `ITB_TEST_MINIO_ENDPOINT`、`ITB_TEST_MINIO_ACCESS_KEY`、`ITB_TEST_MINIO_SECRET_KEY` 指定实例及测试凭据。普通模式不可达时可跳过。CI 用 `scripts/start-ci-minio.sh` 从固定提交构建临时回环服务，设置 `ITB_REQUIRE_MINIO=1`，测试后清理。
- `internal/s3/minio_test.go` 分别执行领域集成和编译后 CLI 端到端测试。核对上传、查询、下载、跳过、元数据、缓存控制、覆盖、校验、删除、路径寻址和分页。覆盖匹配跳过、条件上传、期望值校验、本地复用及 stdout/stderr 单 JSON 契约。

## 发布

- 发布前运行 `make check`、`make test` 和 `git diff --check`。确认 `HOMEBREW_TAP_TOKEN` 对 `lz-wang/homebrew-tap` 有 Contents 读写权限。WebDAV 凭据和可选 Pushover 通知使用 Actions Secrets，禁止写入仓库。
- `build-binaries.yml` 与 `release.yml` 按[原生构建指南](build-bins.md)从源码构建工具并注入 bins。macOS、Linux、Windows 各构建 amd64 和 arm64。前两者使用 tar.gz，Windows 使用 zip。每个发行包只含对应平台的 itb 程序。
- 发布使用 `vX.Y.Z` 附注标签。工作流先运行 `make check`、`make test-unit`，再运行两层 MinIO 测试。构建后上传归档和校验和到 WebDAV 的 `/Shares/github/<owner>/<repo>/<version>/`。创建 GitHub Release 后，读取 macOS 与 Linux 四份校验和。生成、审计、安装并测试 `Formula/itb.rb`，通过后才推送公式。
- 推送附注标签后，核对 GitHub Release 的六份归档及六份 `.sha256`，并确认 Homebrew 公式提交。
