# GO 图像工具箱

[![codecov](https://codecov.io/gh/lz-wang/image-tool-box/graph/badge.svg?token=UW9vZvWwxY)](https://codecov.io/gh/lz-wang/image-tool-box)
[![skills.sh](https://skills.sh/b/lz-wang/image-tool-box)](https://skills.sh/lz-wang/image-tool-box)

> **English**: [README.en.md](./README.en.md)

> 外部依赖说明见 [原生工具构建](docs/agents/build-bins.md)。
>
> CI 当前会并行构建以下平台：
>
> - macOS amd64 / arm64
> - Linux amd64 / arm64
> - Windows amd64 / arm64
>
> Release 产物中，macOS / Linux 使用 `.tar.gz`，Windows 使用 `.zip`；Windows 可执行文件和内置压缩工具均带 `.exe` 扩展名。

用 `make help` 查看本地命令。用 `make ci` 执行[本地检查、测试和构建](docs/guides/server.md)，无需启动 MinIO。

## Linux 兼容性

CI 的 S3 验收通过 `scripts/start-ci-minio.sh` 从固定 MinIO release 源码构建临时测试服务；官方镜像不可用时仍执行真实集成测试与 CLI E2E，不依赖第三方镜像替代品。

官方 Linux amd64 / arm64 原生组件按项目的 **glibc 2.28 兼容基线**构建和验证；`compress` 压缩工具要求 glibc >= 2.28，条码 reader 则完全静态链接，不依赖动态 glibc 符号。Go 实现的其他功能不在启动时强制检查此条件。Alpine Linux / musl 当前不受支持。

| 系统 | `compress` 支持情况 |
|------|---------------------|
| CentOS 7（glibc 2.17） | ❌ |
| Ubuntu 18.04（glibc 2.27） | ❌ |
| Rocky / AlmaLinux 8（glibc 2.28） | ✅ |
| Debian 10+ | ✅ |
| Ubuntu 20.04+ | ✅ |

CI 使用 `manylinux_2_28` 构建 Linux 内置压缩器，并校验其最高 `GLIBC_*` 符号版本及动态库依赖。发行包只包含单个 `itb` 文件；压缩器仍内嵌在其中，并在首次使用时按需解压到用户缓存目录。

## 安装

新版本发布后，可通过 Homebrew（macOS / Linux）安装：

```bash
brew tap lz-wang/tap
brew install lz-wang/tap/itb
```

安装完成后可运行 `itb --version`（或 `itb version`）验证。

> [!WARNING]
> **macOS 运行提示**
>
> 如果在 macOS 上运行二进制时提示“无法验证开发者”，并且每次都需要到“安全性与隐私”里手动放行，内部使用场景下可以在下载或解压后先移除 `quarantine` 标记：
>
> ```bash
> xattr -d com.apple.quarantine your_binary
> ```

> **文件安全**：显式提供 `<dst>` 时，输出不得与任何输入资源指向同一实际文件（包括等价路径、hard link 和 symlink）。`resize`、`crop`、`rotate`、`watermark` 等命令可省略 `[dst]` 以使用默认派生输出路径；`convert` 必须显式提供 `<dst>`。原地压缩请使用 `compress --in-place`。

## 图片工具箱 Skill

中文 [`image-tool-box` Skill](skills/image-tool-box/SKILL.md) 帮助代理按任务选择 `itb` 命令或 HTTP 接口。代理按需读取安装、静图处理、[动图处理](skills/image-tool-box/references/animation.md)、[图片检查与质量比较](skills/image-tool-box/references/analysis.md)、条码、S3 和 HTTP API 的参考文档。

Skill 和 `itb` 分别安装。使用 Node.js 和 [Skills CLI](https://github.com/vercel-labs/skills) 时，按需执行下列命令之一。三行依次用于安装、检查更新和仅更新本 Skill。

```sh
npx skills add lz-wang/image-tool-box --skill image-tool-box
npx skills check image-tool-box
npx skills update image-tool-box
```

手动安装或固定版本时，从对应 Git 标签复制完整的 `skills/image-tool-box/` 目录到代理的 Skill 搜索目录。详见[安装与升级](skills/image-tool-box/references/installation.md)和[近期变化](skills/image-tool-box/references/changes.md)。

## 快速使用

运行 `itb compress photo.png` 生成 `photo_compressed.png` 并保留原图。

上传前可用 `itb inspect --strict --full-decode --format json animation.webp` 逐帧检查GIF、动态 WebP 或 APNG。任一帧解码失败时，命令返回非零退出码。

用 `itb resize --width 320 input.gif small.webp` 缩放并保留动画。用 `itb convert --frame 0 input.gif poster.png` 提取首帧静图。

- [动图转换、编辑与校验](docs/guides/animation.md)
- [图片压缩、变换、质量比较与检查](docs/guides/images.md)
- [条码生成与解码](docs/guides/barcodes.md)
- [HTTP 服务](docs/guides/server.md)
- [S3 兼容存储](docs/guides/s3.md)
- [HTTP API](docs/guides/api.md) · [部署](docs/guides/deployment.md)

## 许可证

本项目的自有代码采用 [MITNC-1.0](./LICENSE)（MIT + NO CLAUDE License）。内置的第三方工具请参阅 [LICENSE-THIRD-PARTY.md](./LICENSE-THIRD-PARTY.md)。
