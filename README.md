# Image Tool Box 图像工具箱

[![codecov](https://codecov.io/gh/lz-wang/image-tool-box/graph/badge.svg?token=UW9vZvWwxY)](https://codecov.io/gh/lz-wang/image-tool-box)
[![skills.sh](https://skills.sh/b/lz-wang/image-tool-box)](https://skills.sh/lz-wang/image-tool-box)

[English](./README.en.md)

`itb` 是用 Rust 编写的命令行工具和 HTTP 服务。它可以批量检查和处理图片、编辑动画、比较画质、生成和识别条码，还能通过命令行管理 S3 兼容存储中的对象。

## 从 v0.12.x 升级

**v0.13.0 更改了命令行和部分 JSON 契约。** 升级前先迁移脚本，在副本上验证。使用 `itb --version`、`--json` 和 `-o FILE`。默认拒绝覆盖。HTTP v1 保留原表单字段。

| v0.12.x | v0.13.0 |
| --- | --- |
| `itb resize a.jpg b.jpg --width 800 --height 600 --mode fill` | `itb resize a.jpg --size 800x600 --fit fill -o b.jpg` |
| `itb convert --frame 0 a.gif b.png` | `itb anim frame a.gif --index 0 -o b.png` |
| `animation extract --time 1s` | `anim frame --at 1s` |
| `barcode generate` | `barcode encode` |
| `s3 upload / download / delete` | `s3 put / get / rm` |
| `itb.compress.v1` | `itb.compress.v2` |

参见[脚本迁移表](docs/guides/images.md#cli)和[S3 策略](docs/guides/s3.md)。旧版生成的 WebP 可能丢失透明度或产生不同的像素。保留原件，先对照可信源图。

## 安装

macOS 和 Linux 可使用 Homebrew。

```sh
brew tap lz-wang/tap
brew install lz-wang/tap/itb
itb --version
```

也可从 [GitHub Releases](https://github.com/lz-wang/image-tool-box/releases) 下载 amd64 或 arm64 发行包及同名 `.sha256`。核对摘要后解压到新目录。macOS、Linux 使用 `.tar.gz`，Windows 使用 `.zip`。将 `itb` 或 `itb.exe` 所在目录加入 PATH。发行包含 shell 补全文件。压缩与条码识别直接在进程内执行，无需额外安装编解码工具。Linux 发行版使用静态链接的 musl。

从源码构建需要 Rust 1.101 或更高版本。`make build` 在仓库根目录生成 `itb`。也可直接用 Cargo。

```sh
cargo build --release --locked
./target/release/itb --help
```

开发时先运行 `make setup` 准备锁定依赖并检查工具。用 `make check` 检查格式和 Clippy，用 `make test` 运行测试。其他入口和覆盖率依赖见[构建与打包](docs/agents/build.md)。

## 快速使用

默认在 stdout 显示键值摘要。脚本请显式使用 `--json`，检查退出码并单独保留 stderr。管道和重定向不会自动切换到 JSON。详见[终端与脚本输出](docs/guides/images.md#cli)。

在含示例输入的目录执行各条命令。新输出使用未占用的文件名。只有 `compress --in-place` 可以替换输入。

```sh
itb inspect photo.png --strict --full-decode --json
itb compress photo.png -q 80 -o small.png
itb resize photo.png --width 320 -o thumbnail.png
itb convert photo.png --lossless -o photo.webp
itb resize input.gif --width 320 -o small.webp
itb anim frame input.gif --index 0 -o poster.png
itb barcode encode qr 'https://example.org' -o qr.png
itb barcode decode qr.png --json
```

- [静图、检查、质量比较与脚本迁移](docs/guides/images.md)
- [动图转换、编辑与校验](docs/guides/animation.md)
- [条码生成与解码](docs/guides/barcodes.md)
- [S3 兼容存储](docs/guides/s3.md)
- [HTTP 服务](docs/guides/server.md) · [HTTP API](docs/guides/api.md) · [部署](docs/guides/deployment.md)

## 图片工具箱 Skill

中文 [image-tool-box Skill](skills/image-tool-box/SKILL.md) 与程序分别安装。使用 Node.js 和 [Skills CLI](https://github.com/vercel-labs/skills) 时，按需选择安装、检查更新或更新命令。

```sh
npx skills add lz-wang/image-tool-box --skill image-tool-box
npx skills check image-tool-box
npx skills update image-tool-box
```

固定版本时，从对应标签复制完整的 `skills/image-tool-box/` 目录。参见[安装与升级](skills/image-tool-box/references/installation.md)和[近期变化](skills/image-tool-box/references/changes.md)。

## 许可证

项目自有代码采用 [MITNC-1.0](LICENSE)。另见[第三方许可](LICENSE-THIRD-PARTY.md)。
