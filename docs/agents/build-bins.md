# Rust 构建与打包

使用 Rust 1.101.0 和已提交的 Cargo.lock。程序运行时无需外部编解码器。水印字体保存在 fonts。条码内置字形与该字体分开。不要提交本地构建产物、工具链或测试图片。

## 本机

```sh
cargo build --release --locked
./target/release/itb --version
```

`make build` 另在根目录生成 `./itb`。Windows 可直接运行 Cargo，产物为 `target\release\itb.exe`。
[build.rs](../../build.rs) 在 Cargo 的 OUT_DIR 中生成 Bash、Zsh、Fish 和 PowerShell 补全。

## 本地六平台打包

在 Apple Silicon Mac 上准备 Python 3.12 或更高版本、Xcode 命令行工具和 LLVM-MinGW UCRT。把 LLVM_MINGW 指向包含 bin 的工具链根目录。使用新的检出目录，确保 target/dist 中没有上一版附件。

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl aarch64-pc-windows-gnullvm x86_64-pc-windows-gnullvm
cargo fetch --locked
make package
```

- [cross.sh](../../tools/cross.sh) 在本地离线构建六个目标。macOS 使用系统框架，Linux 静态链接 musl，Windows 使用 LLVM-MinGW。保留 Cargo 构建事件，供打包及依赖检查使用。
- [package.py](../../tools/package.py) 核对架构、外部库和压缩包内容。它从本次构建事件定位程序与补全。每个归档含安装说明、项目许可和第三方说明。制作清单前先解包比对。依赖检查见 [audit.py](../../tools/audit.py)。
- 发行附件只取 target/dist 内的六个压缩包和同名校验文件。target/manifest.csv 和 target/audit 用于本地检查。禁止上传包含本地路径的构建日志。
- [共享工作流](../../.github/workflows/rust.yml) 使用各目标的原生运行器。Windows 使用 MSVC 及静态 CRT。不要假定不同工具链的归档摘要相同。禁止替换已发布的同名附件。
- [native.py](../../tools/native.py) 用 Pillow、segno 和 rmqrcode 生成合成测试数据。Unix 目标用该脚本读取归档，Windows 目标用 [native.ps1](../../tools/native.ps1)。只复制测试数据和对应的归档。先独立核对摘要，不传存储凭据。
