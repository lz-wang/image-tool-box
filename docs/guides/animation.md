# 动图处理

## 保留动画与提取静图

多帧 GIF、动画 WebP 和 APNG 默认保留动画。`resize`、`crop`、`rotate`、`convert`、`grayscale`、`watermark` 和 `compress` 都接受这些输入。`.png` 和 `.apng` 都产生 APNG。单帧 GIF 请先抽帧。

```sh
itb inspect clip.gif --strict --frames --json
itb resize clip.gif --width 480 -o thumb.webp
itb convert clip.gif --lossless -o clip.webp
itb anim frame clip.gif --index 0 -o still.png
itb anim frame clip.gif --at 150ms -o timed.jpg -q 100
```

抽帧选 `--index` 或 `--at` 之一。序号从 0 开始，时刻在一轮内，含起点不含终点。输出静态 JPEG、PNG 或 WebP。示例使用三帧、每帧 100 ms 的 GIF。

## 动画命令

```sh
itb anim split clip.gif -o frames/ --json
itb anim create frames/ --fps 12 --plays 0 -o built.webp
itb anim speed clip.gif --factor 2 -o fast.gif
itb anim loop clip.gif --plays 3 -o repeat.gif
itb anim trim clip.gif --start 50ms --duration 100ms -o part.apng
itb anim reverse clip.gif -o reversed.gif
```

- `split` 只接受新目录。合成帧从 `frame-000000.png` 开始编号。低色数帧可生成索引 PNG。请比较解码后的 RGBA。
- `create` 按文件名排序，取目录顶层至少两张同尺寸 JPEG、PNG 或 WebP 静图。`--fps` 默认 10，须大于 0 且不超过 1000。重组会重设时间轴。
- `--plays` 是含首次的总播放次数，0 表示无限，最多 65,535 次。`create` 默认无限。`--factor` 必须为正，2 表示两倍速。倒放同时反转画面和帧时长。
- `trim` 默认从 0s 开始，`--duration` 必须为正。仅保留重合时长。支持 ns、us、µs、ms、s、m 和 h，可组合为 `1s500ms`。

## 检查、压缩与比较

```sh
itb compress clip.gif -o compact.gif --json
itb inspect compact.gif --strict --full-decode --json
itb compare clip.gif clip.webp --metrics psnr --json
```

动画编辑报告使用 `itb.anim.<操作>.v1`。压缩保留原格式。16 位 APNG 或无体积收益时原样复制并设置 `preserved_original=true`。比较要求画布、帧数、每帧时长及播放次数相同。不要混合比较静图与动图。

## 精度与资源限制

GIF 只支持二值透明，Alpha 小于 128 时变为透明。GIF 和 WebP 分别按 10 ms 和 1 ms 取整。APNG 使用分数时长。正时长取整变为零时操作失败。动画 WebP 不接受 `--legacy-compatible`。

每个输入最多 256 MiB、10,000 帧、单轮 1 小时及累计 5 亿画布像素。工作集按每画布像素 24 字节估算，上限 512 MiB。每个序列为临时磁盘预留约 4 × 宽 × 高 × 帧数字节。变换和验证期间可能同时保留三个序列，另需快照和输出空间。
