# HTTP API

## 选择服务与认证

已有服务时使用用户指定的地址。只有需要启动服务时才运行 `itb serve`。默认监听 `127.0.0.1:8080`，可用 `--addr` 指定地址。通过安全环境向服务和调用方注入 `ITB_API_TOKEN`。

- 远程部署使用 Bearer 认证和 HTTPS 反向代理。通常让 Nginx 或 Caddy 转发到本机回环地址。`--no-auth` 只允许回环开发。不要在日志或命令历史中写入真实令牌。
- `GET /api/v1/health` 无需认证，成功返回 `{"status":"ok"}`。它只验证服务可达。
- 以下操作均使用 `POST /api/v1/<操作>`。服务不提供 `anim` 命令组、`compare` 或 S3 管理接口。需要这些功能时使用 CLI。

## 选择请求字段

HTTP v1 保留原表单字段。不能照搬新版 CLI 参数。WebP 无损工作量用 `quality`。转换时必须指定 `to`，不支持的格式返回 415。灰度的 `to` 为空时默认 PNG。

使用 `multipart/form-data`。除 `barcode/generate` 外，所有操作都需要文件字段 `input`。下表只列额外字段。仅 `watermark` 还允许上传 `image` 和 `font` 文件。其余字段均为标量。

| 操作 | 字段 | 选择要点 |
|---|---|---|
| `compress` | `quality` | 默认 80，保持输入格式 |
| `resize` | `width`、`height`、`percent`、`mode`、`anchor`、`filter` | 宽高用像素，百分比与宽高互斥 |
| `crop` | `anchor`、`width`、`height` | 宽高用带 `%` 的百分比，按锚点选择一边或两边 |
| `rotate` | `angle` | 可用小数，正值逆时针 |
| `convert` | `to`、`quality`、`lossless`、`background`、`frame` | 指定 `to`。仅输出 JPEG 时用背景色 |
| `grayscale` | `levels`、`dither`、`background`、`to`、`quality`、`lossless` | 默认 PNG、256 灰阶、无抖动、白底、质量 90。所有目标都合成不透明背景 |
| `watermark` | `text`、`image`、`font`、`font-size`、`mode`、`color`、`opacity`、`position`、`margin`、`scale`、`angle`、`space` | 文字或静图二选一。平铺只支持文字，角度用整数 |
| `inspect` | `detail`、`no-detail`、`no-hash`、`strict`、`full-decode`、`frames` | 返回 JSON。省略详情用 `no-detail=true`。单独选择哈希算法仅限 CLI |
| `barcode/generate` | `symbology`、`data`、`error-correction`、`module-size`、`border`、`module-width`、`module-height`、`no-draw-text` | 必填码制和内容。只接受标量，返回 PNG |
| `barcode/decode` | `symbology` | 上传静图。多个码制用逗号分隔，返回 JSON |

不要重复字段或传 `format`、`output`、`force`、`in-place` 等 CLI 选项。不要把标量作为文件上传。普通标量上限 4 KiB，`text` 上限 16 KiB。对可能以 `@` 或 `<` 开头的文字使用 curl 的 `--form-string`。

## 请求与保存

以下 Bash 示例使用启用认证的服务。将 `API` 设为已确认的服务地址。先在调用方配置令牌，关闭 shell 命令跟踪。示例共用 `work` 和 `itb_post`，通过标准输入传递认证头。

```bash
API=http://127.0.0.1:8080/api/v1
curl --fail-with-body --silent --show-error "$API/health"
work=$(mktemp -d "${TMPDIR:-/tmp}/itb.XXXXXXXX") || exit 1
itb_post() {
  test -n "${ITB_API_TOKEN:-}" || return 1
  printf 'Authorization: Bearer %s\n' "$ITB_API_TOKEN" |
    curl --fail-with-body --silent --show-error --header @- "$@"
}
```

图片响应包含 `Content-Disposition`、`X-ITB-Operation`、`X-ITB-Input-Size` 和 `X-ITB-Output-Size`。先保存到临时目录。`--fail-with-body` 也会保存错误正文。仅在请求成功、类型和尺寸检查通过后才交付文件。出错时检查临时文件中的 JSON，保留用户已有的目标文件。

```bash
itb_post "$API/resize" -F 'input=@photo.jpg' -F 'width=1200' -F 'mode=fit' \
  -o "$work/resized.jpg" &&
  itb_post "$API/inspect" -F "input=@$work/resized.jpg" -F 'strict=true' -F 'full-decode=true'

itb_post "$API/grayscale" -F 'input=@photo.jpg' -F 'levels=16' \
  -F 'dither=fs' -F 'to=png' -o "$work/eink.png"
```

灰度的 `levels` 和 `quality` 省略时才使用默认值，空值和零值会失败。静态 PNG 输出 Gray8。参数组合见[图片处理](image-operations.md)。

## 动图与检查

动图使用现有图片端点。先读[动图处理](animation.md)。`convert` 和 `grayscale` 保留动画时用 `to=gif`、`webp`、`apng` 或 `png`。两个 PNG 目标均生成 APNG。仅需要静图时给 `convert` 传从 0 开始的 `frame` 和静图目标。

```bash
itb_post "$API/inspect" -F 'input=@input.gif' -F 'strict=true' -F 'frames=true'
itb_post "$API/convert" -F 'input=@input.gif' -F 'to=webp' \
  -F 'lossless=true' -o "$work/animated.webp"
itb_post "$API/convert" -F 'input=@input.gif' -F 'to=jpeg' \
  -F 'frame=0' -o "$work/poster.jpg"
```

`frames=true` 包含完整解码。非严格模式下 HTTP 200 也可能包含解析错误或解码警告。按[检查结果](analysis.md#检查图片)核对 `image.full_decode_ok`、动画状态和帧数。

## 条码接口

```bash
itb_post "$API/barcode/generate" -F 'symbology=qr' \
  --form-string 'data=https://example.com' -o "$work/code.png" &&
  itb_post "$API/barcode/decode" -F "input=@$work/code.png" -F 'symbology=qr,micro-qr,rmqr'
```

解码返回 `itb.barcode.decode.v1`。`input.path` 是清洗后的客户端文件名。空数组 `codes: []` 表示未检出。码制、内容限制及坐标见[二维码与条码](barcode.md)。

## 资源限制与错误

| 服务参数 | 默认值 | 范围 |
|---|---|---|
| `--max-upload` | `64MiB` | 整个 multipart 请求 |
| `--max-pixels` / `--max-dimension` | `50000000` / `16384` | 单图像素数和单边像素数，含水印和计划输出 |
| `--max-working-bytes` | `512MiB` | 单操作工作集估算，进程总内存可能更高 |
| `--max-concurrent` / `--timeout` | `2` / `2m` | 并发操作数和每次操作的时限 |

错误响应读取 HTTP 状态和 JSON 中的 `error.code`、`error.message`。不要按 CLI 的 `itb.error.v1` 解析。

- 400 检查必填项、字段名、类型、重复字段和参数值。401 检查令牌。404 和 405 检查路径和方法。
- 413 区分 `payload_too_large`（请求或字段）与 `image_too_large`（尺寸、像素、工作集等）。415 检查输入格式，尤其是单帧 GIF 或动态水印。
- 429 表示繁忙，降低并发。504 表示超时。500 检查服务端存储、编码器或资源限制。超时后已有操作仍可能占用并发名额。仅在原因可能消失时有限重试。
