# HTTP 服务

[中文](server.md) · [English](server-en.md) · [README](../../README.md)

## HTTP API（itb serve）

除本地 CLI 外，`itb serve` 提供 `/api/v1` HTTP API，直接调用领域包而不执行 CLI 子进程。API 面向可信的个人 VPS 部署，不提供 WebUI、S3 管理、工作流或用户系统。

```bash
# 启动 HTTP API（默认 http://127.0.0.1:8080）
./itb serve

# 指定监听地址
./itb serve --addr 127.0.0.1:9000

```

### 功能范围

- **图片操作**：`compress`、`resize`、`crop`、`rotate`、`convert`、`grayscale`、`watermark`、`inspect`、`barcode/generate`、`barcode/decode`
- **不提供**：S3 管理、WebUI、工作流、用户系统、数据库或任务队列

条码生成和解码使用 `POST /api/v1/barcode/generate` / `decode`，请求均为 multipart。生成字段为 `symbology`、`data` 和 CLI 同名选项，返回 PNG；解码上传 `input` 并可提供逗号分隔的 `symbology`，返回 `itb.barcode.decode.v1` JSON。两者复用认证、并发、超时和上传限制，并在像素分配之前检查计划尺寸与工作内存。

### 安全边界

默认只监听 `127.0.0.1`。`ITB_API_TOKEN` 是生产环境必需的 Bearer Token；生产部署应由 Nginx/Caddy 在 HTTPS 下反向代理至 localhost。仅本地开发可以使用 `--no-auth`，且它只能绑定 loopback 地址。

<details>
<summary>命令参数与 HTTP API</summary>

| 参数 | 默认值 | 说明 |
|------|--------|------|
| `--addr` | `127.0.0.1:8080` | 监听地址 |
| `--max-upload` | `64MiB` | 最大 multipart 请求大小 |
| `--max-pixels` | `50000000` | 最大图片像素数（含上传图片、水印图与计划输出尺寸） |
| `--max-dimension` | `16384` | 最大图片单边尺寸（含上传图片、水印图与计划输出尺寸） |
| `--max-concurrent` | `2` | 最大并发图片操作数 |
| `--max-working-bytes` | `512MiB` | 单个操作工作集内存上限（含动画解码与变换、watermark、rotate、grayscale、条码生成和解码） |
| `--timeout` | `2m` | 单个图片操作超时 |
| `--no-auth` | `false` | 仅 loopback 本地开发时禁用认证 |

API 统一前缀 `/api/v1`，例如健康检查：

```bash
curl http://127.0.0.1:8080/api/v1/health
```

图片处理端点使用与 CLI long flag 同名的 `multipart/form-data` 字段；图片结果以流式二进制响应返回，inspect 和条码解码返回 JSON。条码生成不上传 input。完整参数与部署说明见 [API 文档](api.md) 和 [VPS 部署文档](deployment.md)。

Multipart 字段按类型严格校验：`input` 必须上传文件，只有水印接口的 `image` 和 `font` 可作为辅助文件；其余选项（如灰度的 `levels`、`quality`、`dither`、`to`）必须为标量。错误类型返回 `400 invalid_argument`，不会静默回退为默认值。条码生成仅接受标量字段。

```bash
curl -H "Authorization: Bearer $ITB_API_TOKEN" \
  -F 'input=@photo.png' \
  -F 'to=webp' \
  -F 'quality=80' \
  https://itb.example.com/api/v1/convert -o photo.webp
```

</details>

<details>
<summary>从源码构建</summary>

```bash
make help        # 列出本地目标
make setup       # 准备 Go 依赖
make ci          # 准备依赖、执行检查和 test-unit、构建 itb
make build       # 编译 itb
make serve       # 构建并启动 HTTP API
make check       # 校验模块并运行 go vet
make test        # 使用隔离的 MinIO 服务运行全部测试
make coverage    # 生成 coverage.out，排除 MinIO 测试
make test-race   # 执行指定包的竞态测试
```

本地构建嵌入 `bins/` 中已有的工具。Linux 可用 `make build-full` 在编译前构建并校验工具。各平台要求见[原生工具指南](../agents/build-bins.md)。

</details>
