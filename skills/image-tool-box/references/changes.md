# 近期变化

本 Skill 要求 `itb v0.13.0` 或更高版本。先用 `itb --version` 和子命令的 `--help` 核对程序。旧版需要对应版本的 Skill。升级前先读[安装与环境](installation.md)。完整历史见[更新日志](https://github.com/lz-wang/image-tool-box/blob/main/CHANGELOG.md)。

## v0.13.0

v0.13.0 重新设计了 CLI。下表用于迁移脚本。HTTP v1 仍保留原表单字段。

| v0.12.x | v0.13.0 |
| --- | --- |
| `itb version` | `itb --version` |
| `--format json` / `--format plain` | `--json` / `--plain` |
| `itb compress a.jpg b.jpg` | `itb compress a.jpg -o b.jpg` |
| `resize --percent 50%` | `resize --scale 50%` |
| `resize --width 640 --height 480 --mode fill` | `resize --size 640x480 --fit fill` |
| `convert --lossless -q 80` | `convert --lossless --effort 80` |
| `watermark --color` | `watermark --text-color` |
| `compare --psnr --ssim` | `compare --metrics psnr,ssim` |
| `animation extract --frame 0` / `convert --frame 0` | `anim frame --index 0` |
| `animation extract --time 1s` | `anim frame --at 1s` |
| `barcode generate --force` | `barcode encode --if-exists replace` |
| `s3 upload` / `s3 download` / `s3 delete` | `s3 put` / `s3 get` / `s3 rm` |

压缩结果改用 `itb.compress.v2`。比较结果用 `itb.compare.v1`。根据 `schema_version` 分流，不复用旧版 `processor` 字段。命令默认拒绝覆盖。S3 读写和分页见[存储策略](s3.md)。

旧版 WebP 即使能解码，像素也可能不同。只在有可信原图时核验。透明有损图还需编码时独立留存的 SHA-256。已丢失透明信息时只能从原图生成新副本。需要旧读端读取新静态 WebP 时加 `--legacy-compatible`，逐份验证输出。

## v0.12.0

多帧 GIF、动画 WebP 和 APNG 开始默认保留动画。PNG 动图输出为 APNG。请用 [动图处理](animation.md) 中的新版抽帧语法。

## v0.11.2

`inspect --full-decode` 开始检查动画 WebP 的全部帧。自动验收仍要加 `--strict` 并检查退出码。
