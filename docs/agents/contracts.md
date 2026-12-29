# 操作与输出契约

修改前核对[领域边界](development.md)及[文件安全规则](../../AGENTS.md#实现边界)。验证见[测试与发布](testing.md)。

## 条码

- `internal/barcode` 独占参数校验、像素计划、文件提交和公开 schema。生成 PNG，解码经 Gray8 调用 reader，不依赖 CLI 或 HTTP。
- 纯 Go 生成器固定 `boombuler/barcode v1.1.0`。仅用整数像素生成 QR、Code128、Code39、EAN13、EAN8 的 PNG。禁止引入 DPI、毫米或系统字体。Micro QR 和 rMQR 只解码。
- QR 支持 L/M/Q/H，默认 M、每模块 10 px、边框 4 模块。线性码默认每模块 2 px，条高 80 px，左右各留 10 模块，上下各留 10 px。默认文字用 `basicfont.Face7x13`，另占 20 px。Code39 使用大写标准字符集且无校验和。EAN 接受载荷或带正确校验码的完整输入，保留 `data` 并另报 `encoded_text`。
- 领域层限制 Code128 为 1 至 80 个 ASCII 字符。线性码宽度须容纳完整固定字体文字和左右各 10 px 留白。条码居中，两侧各留至少 10 模块静区。
- 分配画布前由 `GeneratePlan` 返回 Width、Height、WorkingBytes。`WriteFile` 创建父目录并在同目录写完临时 PNG。默认原子提交且不覆盖。force 使用 rename，Unix 原子替换，Windows 不保证原子性。失败清理暂存，提交前失败保留旧文件。
- `DecodeFile` 用 `imageio.Probe` 和 `OpenStatic` 读取 JPEG、PNG、WebP。归一化 JPEG EXIF，铺白并转 Gray8。支持七码制、多结果及四点定位。不同位置的相同文本不得去重。未检出时成功返回 `codes: []`。
- 按照[原生工具约束](build-bins.md)使用 ZXing-C++ v3.1.1 的只读 helper。保持 Linux 静态链接与 ABI 白名单。用 `exec.CommandContext` 传递取消和超时。stdin 使用 ITBZ v1 Gray8 帧，stdout 只返回内部 JSON。限制 stdout 和 stderr 大小。
- HTTP 生成使用标量字段和 `GeneratePlan` 检查完整输出。解码先 Probe，再检查输入。两者均在像素分配前检查尺寸、像素数和工作集。解码通过后才执行 `OpenStatic`。JSON 的 path 只含清洗过的客户端文件名。
- 六平台 CI 必测 Micro QR 和 rMQR。`native/zxing-test-writer` 仅为测试生成临时样本，不得安装、嵌入或发布。

## 动图

- `internal/animation` 在分配画布前检查尺寸、帧数、累计像素和工作集。每次读取的画布仅在下次 `Next` 前有效。先按偏移、混合与处置方式合成，再调用单帧变换。
- 默认保留动画。仅 `convert --frame` 和 `animation extract` 显式输出静图。单帧 GIF 仍不走常规变换。水印素材和条码解码只接受静图。
- `inspect --frames` 隐含完整解码。所有帧成功后才能发布帧数和时间轴字段。APNG 独立默认图像不计入帧数。播放次数含首次，0 为无限。
- 动画编码完成后复查尺寸、播放次数、帧数、量化后的逐帧时长及可解码性。`compress` 基于快照操作，16 位 APNG 或无体积收益时保留原字节。见[动图处理](../guides/animation.md)。

## 图像比较

- 保持 `internal/compare` 的指标数学定义。不得按图像大小或兼容需求隐式更改。
- `DefaultMetrics` 为 PSNR 和 MS-SSIM。CLI 的 `resolveCompareMetrics` 在用户指定任意指标时只计算明确启用的项，全部关闭时报错。
- SSIM 固定 11×11 高斯窗口、sigma 1.5、K1=0.01、K2=0.03、L=255，'valid' 窗口，不做自动 downsample，最小 11×11。
- MS-SSIM 固定五尺度和 Wang 权重，按 2×2 均值降采样，半除向上取整。短边至少 161 像素，禁止对小图自动减少尺度。
- 尺寸不同直接报错，不隐式缩放、裁切或补边。图像相同时 PSNR 输出 `+Inf`。
- 两图不透明时比较 RGB。任一像素 alpha 不等于 255 时，比较预乘 RGB 和 A。
- 只通过 CLI 提供比较。静图用 `imageio.OpenStatic` 读取并归一化 JPEG EXIF 方向。两段动画的画布及时间轴必须一致。PSNR 汇总所有帧的平方误差和样本数，SSIM 与 MS-SSIM 取帧平均。

## 灰度转换

- `internal/grayscale` 负责默认值、校验、BT.601 风格非线性亮度、透明度合成、量化与抖动。输出零原点的 `*image.Gray`，逻辑尺寸不变。
- 默认 256 灰阶、不透明白底、无抖动。2、4、16 灰阶支持蛇形 FS（两行 float64 误差缓存）和固定 Bayer 4×4。静态 PNG 始终使用 Gray8。有损编码可能改变离散灰度值。
- CLI 和 HTTP 都经 `ConvertFile` 处理 JPEG、PNG、WebP，归一化 EXIF 并合成不透明背景。拒绝同文件和链接别名。按最终扩展名编码，在同目录完整暂存，再替换目标。提交前失败保留旧目标。
- HTTP 的 `to` 只供适配层使用，默认 png。Probe 后、完整解码前用 `ResolveWorkingSet` 估算 `12WH`，FS 另加 `16(W+2)`。该估算不限制进程总内存。CLI 默认输出 `<name>_grayscale.png`，成功返回文本，`--format json` 只改变失败输出。

## 旋转

- 正角逆时针，负角顺时针，与水印的 `imaging.Rotate` 一致。
- 任意角度使用 imaging 的旋转包围盒，不承诺完整容纳。
- 编码前未覆盖像素保持透明。
- JPEG 由 `imageio.Save` 铺白，旋转不增加背景选项。
- 测试须断言 `Resolve(bounds)` 的尺寸等于 `Apply(img).Bounds()` 的尺寸。升级 imaging 后复核 `rotatedSize` 与原 v1.6.2 计算规则。
- HTTP 先 Probe 逻辑尺寸，再调用 `rotate.Resolve` 和 `validateImageSize` 检查计划输出。仅当 `Plan.WorkingBytes` 不超过 `MaxWorkingBytes` 才可分配。

## 机器可读输出

字段兼容要求见[验证与交付](../../AGENTS.md#验证与交付)。

| Schema | 输出面 | 要点 |
|--------|--------|------|
| `itb.error.v1` | 所有命令 `--format json` 失败时的 stdout | `schema_version` / `operation` / `error{code,message,retryable,http_status,provider_code}`；稳定 `E_*` 错误码清单见 `internal/cmd/error.go`；stdout 恰好一份 JSON，stderr 不重复 |
| `itb.inspect.v3` | `inspect --format json` | 新增 `content` 内容识别对象（format/canonical_extension/mime_type/recognized/decode_supported/full_decode_supported/extension_matches）；保留 `decode_config_ok`/`full_decode_ok`/`frame_count`/`animation_known`/`animated`。完整解码可含时长、播放次数、帧率等，`--frames` 增加逐帧信息 |
| `itb.compress.v1` | `compress --format json` | input/output（path/format/size/sha256）、quality、processor（静图 `pngquant+oxipng` / `djpeg+cjpeg`，动图 `animation-gif` / `animation-webp` / `animation-apng` / `animation-original`）、elapsed_ms |
| `itb.barcode.generate.v1` | `barcode generate --format json` | symbology/data/encoded_text/draw_text、QR 选项、output（path/format/width/height/size_bytes） |
| `itb.barcode.decode.v1` | `barcode decode --format json`、HTTP decode | input（path/width/height）、codes（text/symbology/points）；空数组成功 |
| `itb.s3.list.v2` | `s3 list --format json` | 结构化对象（bucket/prefix/complete/count/pages/next_continuation_token/objects）；v1 为裸数组 |
| `itb.s3.upload.v2` | `s3 upload --format json` | 新增 `status`（uploaded/skipped/reused）；`skipped`/`reason` 兼容保留 |
| `itb.s3.download.v2` | `s3 download --format json` | 新增 `status`（downloaded/reused）与 `content_type` |

`itb.s3.stat.v1` 维持 v1 不变。
