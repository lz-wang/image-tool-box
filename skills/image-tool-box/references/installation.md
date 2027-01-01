# 安装与环境

仅在缺少 `itb`、需要升级、安装 Skill 或排查运行环境时读取。

## 先检查已有程序

```bash
command -v itb
itb --version
itb --help
```

工作区已有构建产物时，使用 `./itb --version` 和 `./itb --help`。Windows 可使用 `Get-Command itb` 与 `itb.exe --version`。

使用 `itb --version` 查看版本。同一机器可能有多个版本。例如 PATH 中的旧版没有 `anim`，而 `./itb` 已支持。分别查看两者的 `inspect --help` 和 `animation --help`。后续操作统一使用选定的程序。已有程序满足需求时无需安装或升级。

## Homebrew 安装与升级

macOS 或 Linux 用户可通过 Homebrew 安装。

```bash
brew tap lz-wang/tap
brew install lz-wang/tap/itb
itb --version
```

已有 Homebrew 版本时可直接升级。

```bash
brew update
brew upgrade lz-wang/tap/itb
itb --version
```

## 下载官方发行包

没有 Homebrew 或使用 Windows 时，从 [官方发布页](https://github.com/lz-wang/image-tool-box/releases) 选择所需版本，下载对应平台归档及同名 `.sha256` 文件。版本号写入归档名时不带前导 `v`。

| 操作系统 | 处理器 | 归档名称 |
|----------|--------|----------|
| macOS | Intel / Apple Silicon | `itb_<版本>_macos_amd64.tar.gz` / `itb_<版本>_macos_arm64.tar.gz` |
| Linux | x86-64 / ARM64 | `itb_<版本>_linux_amd64.tar.gz` / `itb_<版本>_linux_arm64.tar.gz` |
| Windows | x86-64 / ARM64 | `itb_<版本>_windows_amd64.zip` / `itb_<版本>_windows_arm64.zip` |

在下载目录中先校验归档。Linux 使用 `sha256sum -c <归档名>.sha256`，macOS 使用 `shasum -a 256 -c <归档名>.sha256`。Windows 使用 `Get-FileHash <归档名> -Algorithm SHA256`，对照校验文件中的摘要。校验失败时停止安装。

macOS/Linux 使用 `tar -xzf <归档名>`。归档中的目录为 `itb-<平台>-<架构>/`，程序在其中。将 `itb` 放入 PATH 中的目录，例如 `~/.local/bin/`，并确保可执行权限。Windows 使用 `Expand-Archive <归档名> -DestinationPath <目标目录>`，将含 `itb.exe` 的目录加入 PATH。最后运行 `itb --version` 和 `itb --help` 验证。

v0.13.0 发行包包含程序、补全文件和许可说明。Linux 使用静态链接的 musl。压缩与条码识别直接在程序内运行，无须下载或提取其他工具。

## 从源码构建

需要开发或尚未发布的功能时，使用 Rust 1.101 或更高版本。在仓库根目录构建。

```sh
cargo build --release --locked
./target/release/itb --version
./target/release/itb --help
```

也可用 `make build` 在根目录生成 `./itb`。

开发分支的 Make 入口以 `make help` 为准。提供 `make setup` 时，可用它下载锁定依赖并检查 rustfmt 和 Clippy。运行 `make check` 检查格式和 Clippy，再用 `make test` 验证辅助脚本和 Rust 调试构建。安装发行包无需执行这些步骤。

## 安装与更新本 Skill

使用 [Skills CLI](https://github.com/vercel-labs/skills) 时，在需要 Skill 的项目目录中按需执行一条命令。三行依次用于首次安装、检查可用更新和仅更新本 Skill。运行前确认 Node.js 和 `npx` 可用。

```sh
npx skills add lz-wang/image-tool-box --skill image-tool-box
npx skills check image-tool-box
npx skills update image-tool-box
```

首次使用或遇到命令不兼容时先检查本地版本。日常处理不查询远端。只有用户要求检查更新、询问新能力或本地帮助不足以判断兼容性时，才查[发行记录](https://github.com/lz-wang/image-tool-box/releases)。

更新前确认用户授权、安装渠道和项目或全局范围。检查本地改动，先备份旧版和定制文件。符号链接先确认源目录。按原渠道更新 CLI 和 Skill。不要把手动复制的目录直接交给 Skills CLI 覆盖。完成后重新加载代理，核对 `SKILL.md` 的版本、[近期变化](changes.md)和 `itb --version`，再用 `itb inspect --help` 核对选项。

### 手动获取或固定版本

从[官方仓库](https://github.com/lz-wang/image-tool-box)下载源码。需要固定版本时，在 Tags 中选择对应的 `vX.Y.Z` 标签，下载并解压源码包。不要使用平台发行包来安装 Skill。

Skill 文件与 `itb` 程序分别安装。将本仓库的完整 `skills/image-tool-box/` 目录复制到目标代理配置的 Skill 搜索目录，保留 `SKILL.md`、`agents/` 和 `references/` 的相对位置。

以下示例从仓库根目录安装到 Codex 的用户 Skill 目录。若目标已有同名目录，先检查并备份。不要直接合并新旧文件。

```bash
skill_dir="${CODEX_HOME:-$HOME/.codex}/skills"
target="$skill_dir/image-tool-box"
test ! -e "$target" && test ! -L "$target" &&
  mkdir -p "$skill_dir" &&
  cp -R skills/image-tool-box "$target"
```

此示例若发现已有目标或符号链接，会返回非零状态并保留原目录。升级时先确认替换范围，保留本地定制和备份。如果还装有旧名 `itb` 的 Skill，核对来源，避免重复加载。重新加载代理或开启新会话后，使用 `$image-tool-box` 调用。

## 常见环境问题

- 命令不匹配时先确认 PATH 和 `--version`。用绝对路径重新执行。v0.13.0 更改了 CLI，请先迁移脚本。
- 选择与操作系统和架构匹配的包。核对摘要与来源。不要为运行未知文件而关闭系统安全防护。
- 处理大图或动图前检查临时目录空间。Windows 替换文件前先关闭占用目标的应用。
