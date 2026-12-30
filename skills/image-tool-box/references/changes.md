# 近期变化

本页列出最近三个影响图片处理的版本。完整历史见[更新日志](https://github.com/lz-wang/image-tool-box/blob/main/CHANGELOG.md)和[发行记录](https://github.com/lz-wang/image-tool-box/releases)。

本 Skill 的完整命令集要求 `itb v0.12.0` 或更高版本。使用旧版时，先核对所需命令的 `--help`。保留兼容的操作，指出无法执行的步骤。需要升级时，按[安装与环境](installation.md)处理。新版也要核对帮助和输出契约，特别是 JSON 的 `schema_version`。

## v0.12.0

- 多帧 GIF、动态 WebP 和 APNG 默认保留动画。转成 PNG 会得到 APNG。只要首帧时显式使用 `itb convert --frame 0`。按时间抽帧、合成或改速使用 [animation](animation.md)。旧版遇到动图时停止转换，避免只保留首帧。
- 用 `itb inspect --frames` 检查帧时长和画布。比较动图前先确认两者的画布、循环次数、帧数和各帧时长一致。

## v0.11.2

`inspect --full-decode` 开始检查动态 WebP 的全部帧。旧版首帧解码成功不能证明整个文件有效。自动验收时加 `--strict`，检查退出码。

## v0.11.1

PNG/JPEG 压缩失败时先检查 `E_NATIVE_DEPENDENCY` 或 `E_NATIVE_UNAVAILABLE`。这两类错误不能靠重复执行解决。先核对平台、依赖和程序来源。
