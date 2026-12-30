---
name: image-tool-box
description: 用 Image Tool Box（itb）处理静图和动图（GIF、动态 WebP、APNG）。适用于压缩、缩放、裁剪、旋转、转码、墨水屏灰度与抖动、水印、抽帧、合成和时间轴编辑，以及检查元数据和哈希、比较画质、生成或识别二维码与条码。也用于安装 itb、编写 itb 批处理脚本、操作 S3 兼容存储或接入 itb HTTP API。
metadata:
  repository: "https://github.com/lz-wang/image-tool-box"
  skill-path: "skills/image-tool-box"
  version: "0.12.1"
  cli: "itb"
  min-cli-version: "0.12.0"
---

# 图片工具箱

本 Skill 随[官方项目](https://github.com/lz-wang/image-tool-box)发行。完整流程支持最低版本 `itb v0.12.0`。使用其他版本或迁移旧命令前，先读[近期变化](references/changes.md)。检查更新不代表用户已授权安装或覆盖文件。

## 选择工具与参考

优先使用用户指定的程序或服务。本地任务先检查 `itb version` 和目标命令的 `--help`，例如 `itb animation trim --help`。工作区程序用 `./itb`。多版本共存时始终调用支持所需功能的同一份程序。接入已有 HTTP 服务无需本地安装。

按任务读取对应参考。一个任务涉及多步时，按需补读下一步的说明。

| 任务 | 选择 | 执行前阅读 |
|---|---|---|
| 安装、升级程序或 Skill，排查缺失命令和内嵌工具 | `version`、`--version`、`--help` | [安装与环境](references/installation.md) |
| 识别真实格式、查尺寸、元数据、哈希或损坏 | `inspect` | [检查图片](references/analysis.md#检查图片) |
| 比较压缩前后画质、选择 PSNR 或 SSIM 指标 | `compare` | [质量比较](references/analysis.md#质量比较) |
| 减小文件体积或改变格式 | PNG、JPEG 或动图压缩用 `compress`，静态 WebP 重编码或转码用 `convert` | [图片处理](references/image-operations.md) |
| 调整尺寸、构图、方向、灰阶或水印 | `resize`、`crop`、`rotate`、`grayscale`、`watermark` | [图片处理](references/image-operations.md) |
| 保留动画、检查帧、抽帧、拆分、合成、调速、循环、剪辑或倒放 | `inspect --frames`、图片命令、`convert --frame` 或 `animation` | [动图处理](references/animation.md) |
| 生成二维码或条码、识别一个或多个码 | `barcode generate`、`barcode decode` | [二维码与条码](references/barcode.md) |
| 上传、下载、查对象、分页或删除 | `s3 upload`、`s3 download`、`s3 stat`、`s3 list`、`s3 delete` | [S3 兼容存储](references/s3.md) |
| 启动服务、调用接口或排查 HTTP 错误 | `serve`、`/api/v1` | [HTTP API](references/http-api.md) |

## 执行与核验

1. 图片格式或动画状态不明时，先用 `inspect` 按内容检查。不要只看扩展名。涉及动图的任务先读[动图处理](references/animation.md)。默认保留动画，仅在要求静图时提帧。
2. 默认保留原件。输出不得指向任一输入，包括等价路径、硬链接、符号链接和水印素材。检查已有目标和批量输出重名。中间文件放入独立临时目录。只有明确要求原地压缩时才用 `compress --in-place`。
3. 通过环境注入凭据，不回显令牌或密钥。只在授权范围内上传、覆盖、删除或启动服务。
4. 脚本先检查退出码。`inspect`、`compress`、`barcode` 和除 `delete` 外的 `s3` 子命令支持 `--format json`。`grayscale` 仅失败时输出 JSON。按 `schema_version` 解析 CLI 结果。JSON 模式失败时从 stdout 读取单份 `itb.error.v1`，检查 `error.code` 和 `error.retryable`。HTTP 错误另按接口契约处理。
5. 核对实际输出的格式、尺寸和任务要求。向用户交付路径或对象键，说明验证结果。压缩报告前后字节数，批处理列出失败项，画面变更在可行时预览。
