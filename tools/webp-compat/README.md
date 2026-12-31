# 历史 WebP 核验工具

仅用于核对静态 WebP 和生成独立副本。此工具独立于主程序，未打入 itb。
保留只读原件。缺少可信依据时暂停转码，不能按显示效果猜测原始像素。

在本目录用 Python 3.12 或更高版本和 Rust 构建。准备脚本校验固定版本的 image-webp 源码摘要，将旧预测规则放入独立副本。可把已下载的 image-webp-0.2.5.crate 路径作为参数指定。不要提交 vendor 目录。

```sh
python3 prepare.py
cargo test --locked
cargo build --release --locked
./target/release/webp-compat audit input.webp
```

检查成功时 stdout 输出一个分类。退出码为零只表示完成分类。解码错误、超限、不支持的容器或输入变化会使检查失败。检查不写文件。

| 分类 | 含义与处理 |
| --- | --- |
| `lossless-agree` | 两种预测规则得到相同 RGBA。还需核对业务原图 |
| `lossless-conflict` | 两种预测规则得到不同 RGBA。隔离文件，等待可信参考 |
| `alpha-hint-mismatch` | 无损头未提示透明度，实际包含透明像素。不要丢弃 Alpha |
| `possible-legacy-alpha` | 压缩 Alpha 的前缀和画布尺寸符合旧布局。该标记不证明来源或负载有效 |
| `compressed-alpha` | 标准读端能读取压缩 Alpha，旧 Go 仍可能失败 |
| `raw-alpha` | 标准读端能读取原始 Alpha 平面 |

需要新旧读端共同读取时，使用下列命令生成独立副本。无损图要求可信、尺寸一致的静态 PNG。透明有损图还要求预先独立记录的源 WebP 文件 SHA-256。不得用刚下载的可疑文件生成信任依据。

```sh
./target/release/webp-compat recover old.webp --original original.png dual.webp
./target/release/webp-compat recover alpha.webp --original original.png --source-sha256 "$TRUSTED_FILE_SHA256" dual-alpha.webp
```

recover 先按标准规则核验，不能通过时再尝试旧 Go 规则。只有符合参考且能通过两种预测规则复核的结果才可写到新路径。此流程无需预先声明来源，也不输出来源猜测。无损图核对全部 RGBA。透明有损图只校验 Alpha 和源文件摘要，保留原 VP8 负载并输出原始 Alpha 平面。原始平面可能显著增加体积。仅供回退的副本应与正常分发的副本分开。

输入、参考和结果各不超过 64 MiB，画布不超过 8,388,608 像素。动画、带额外元数据的文件和 16 位 PNG 参考不适用。两个预测器来自同一实现，不能替代目标读端验收。用实际 Go、Rust 和独立解码器核对副本，再决定是否使用。

早期版本可能已经丢弃透明度或全透明像素的 RGB。即使两个解码器结果一致，也无法证明编码前的信息完整。此时只能从可信原图重建。
