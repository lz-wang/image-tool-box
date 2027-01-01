# 验证与发布

## 本地短测

1. 在仓库根目录运行 `make setup`。首次准备环境时参见[构建与打包](build.md)。运行 `make check` 检查格式和 Clippy。
2. 准备 Python 3.12 或更高版本。`make test` 先运行发布和归档脚本测试，再运行 Rust 调试测试。可用 `make test-scripts` 单独验证脚本。`make test-release` 运行 Rust 优化测试。默认跳过独立性能测试及真实对象存储。
3. 在 Unix 上准备 Pillow 和 OpenSSL。运行 `make test-integration`。它构建程序，使用临时目录和回环端口检查终端、静图、动画、压缩、HTTP、S3、TLS 和 Skill。勿禁用 Python 断言。
4. 使用 `python3 scripts/verify-skill.py --tag vX.Y.Z --binary ./itb` 核对待发布标签、程序、变更日志及 Skill。此命令还使用 npx 检查隔离安装。离线时加 `--offline`，另行验证安装。
5. 修改历史 WebP 核验工具后，按[工具说明](../../tools/webp-compat/README.md)单独测试。验证所有改动后运行 `git diff --check`。不要把原始业务文件、密钥和本机路径提交到仓库。

`make ci` 依次运行 ci-install、check、test 和 test-integration。已有可信的候选程序时，用 `make test-contracts ITB_RUST=/absolute/path/to/itb` 对同一文件运行集成验证，跳过构建。此目标默认使用根目录的 `./itb`。保留文件名 `itb`，因为帮助文本快照包含程序名。

`make coverage` 运行脚本测试和带 LLVM 插桩的 Rust 调试测试。仅在报告含源码记录时写入 `coverage.lcov`。失败时不要上传旧报告。发行构建单独执行，不复用插桩程序。

主分支构建必须传递并校验同一次运行的报告。下载失败、制品 ID 缺失或报告没有源码记录时，覆盖率任务失败。外部 Codecov 上传失败不阻断构建。仅在上传成功后显示报告链接。

仅运行单项用例时可使用 `cargo test --locked --test cli options_and_errors`。
内存内核短测使用 `ITB_KERNEL_FULL=0`，将 `ITB_KERNEL_CSV` 指向新的输出文件后运行 `cargo test --release --locked --test kernel -- --ignored`。长测须事先取得同意。

## Silo 集成

只在已授权的私有空测试桶执行。核对 mcli 别名、HTTPS 主机、无锁和未开启版本控制的状态。设置 TEST_ALIAS、TEST_HOST 和 TEST_BUCKET。禁止将别名导出结果写入日志。

运行 `python3 tests/silo.py` 验证 CLI。要同时测试领域接口，运行 `cargo test --release --locked --test storage --no-run`。把输出的测试程序绝对路径作为脚本第一个参数。脚本只操作随机前缀，包含零字节和 16 MiB 对象。完成后核对前缀和空桶。清理遇到未知键时停止检查，禁止递归清空桶。

## 发布

1. 在 Cargo.toml 和 Cargo.lock 更新版本。同步 CHANGELOG、双语指南、Skill 与示例。明确列出不兼容变更。通过本地短测。
2. 按[构建与打包](build.md)制作六个归档。执行 `python3 .github/scripts/release_assets.py target/dist X.Y.Z`。核对每份归档和同名 SHA-256 文件。在有可用环境的目标上执行原生测试，记录缺口。
3. 复核提交内容，推送 main 与附注标签 `vX.Y.Z`。确认远端标签对应通过测试的提交。使用当前版本变更日志生成发行说明。
4. 本地使用上述校验脚本，追加 `--repo lz-wang/image-tool-box --tag vX.Y.Z --notes-file FILE`。脚本会下载核验远端附件。重试时只补齐缺失文件。发现摘要不同立即停止。
5. 再次核对最新正式版。使用 `python3 tools/formula.py --dist target/dist --current /path/to/tap/Formula/itb.rb --output FILE` 检查现有配方。FILE 使用新建的临时路径。仅在输出 `publish=true` 时复核四个归档摘要并更新 Tap 的 Formula/itb.rb。内容相同或 Tap 版本更新时跳过。同版本内容不同或有额外改动时停止，人工核对差异。工作流补跑使用主分支工具和已验证的 `--version X.Y.Z`。
6. 从发布渠道验证安装、版本、补全和图像读写。出现异常时停止写入并回退程序和调用脚本。已写文件与存储对象需要单独核对。

[Release](../../.github/workflows/release.yml) 是从 main 手动触发的备用路径，不随标签重复发布。它核对标签及 Cargo 版本，复用六平台检查和打包任务。工作流从 Secrets 读取共享 Tap 凭据和可选的归档及通知配置。
