# HTTP 服务

[中文](server.md) · [English](server-en.md) · [README](../../README.md)

## 启动服务

生产中通过环境安全注入 `ITB_API_TOKEN`，在 HTTPS 反向代理后运行服务。请求使用 Bearer 认证。避免记录令牌。仅本机回环开发可用 `--no-auth`。健康检查免认证。参见[部署](deployment.md)。

```sh
itb serve --addr 127.0.0.1:8080
```

## 功能范围

`GET /api/v1/health` 返回 `{"status":"ok"}`。其他操作使用 `POST /api/v1/<operation>`，请求为 multipart。支持 `compress`、`resize`、`crop`、`rotate`、`convert`、`grayscale`、`watermark`、`inspect`、`barcode/generate` 和 `barcode/decode`。动画编辑、画质比较和 S3 操作仅支持 CLI。

HTTP v1 保留 `percent`、`mode`、`color`、`frame` 和 `symbology` 等字段。无损 WebP 使用 `quality` 控制工作量。禁止传服务器路径、覆盖选项和原地修改字段。详见[表单和响应](api.md)。

```sh
API=http://127.0.0.1:8080/api/v1
curl -fsS "$API/health"
printf 'Authorization: Bearer %s\n' "$ITB_API_TOKEN" |
  curl -fsS --header @- -F 'input=@photo.jpg' -F strict=true -F full-decode=true "$API/inspect"
```

## 服务限制

| 参数 | 默认值 | 说明 |
| --- | --- | --- |
| `--addr` | `127.0.0.1:8080` | 监听地址 |
| `--max-upload` | `64MiB` | 整个 multipart 请求 |
| `--max-pixels` | `50000000` | 单图像素，含计划输出和水印 |
| `--max-dimension` | `16384` | 单边上限，含条码 |
| `--max-concurrent` | `2` | 并发操作数 |
| `--max-working-bytes` | `512MiB` | 每个操作的工作集估算 |
| `--timeout` | `2m` | 从接收请求体到准备好响应 |
| `--no-auth` | false | 仅回环开发 |

服务用独立临时文件传输结果。下载期间仍占用并发名额。工作集估算不能限制进程总内存。429 表示并发名额已满。504 表示超时，已有操作可能仍在释放资源。

## 从源码构建

构建环境和各平台的打包步骤见[构建与打包](../agents/build.md)。

```sh
cargo build --release --locked
./target/release/itb serve --help
```

在 Unix 上用 `make test-integration` 构建并验证服务。测试会在回环地址检查 HTTP 操作、并发和资源限制。已有可信的候选程序时，用 `make test-contracts ITB_RUST=/absolute/path/to/itb` 跳过构建。保留文件名 `itb`，以便核对帮助文本。依赖和测试范围见[验证与发布](../agents/testing.md)。
