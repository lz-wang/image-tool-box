# Image Tool Box 协作约定

命令示例见[中文 README](README.md) 和 [English README](README.en.md)。

## 代码探索

- 优先用 CodeGraph 理解代码结构、定位符号和追踪调用关系。`rg` 和直接阅读源码仅用于补充或核实。
- 缺少索引时可直接建索引。索引过期或结果不完整时可强制同步。
- 若 CodeGraph 的 MCP 工具和 CLI 均不可用，先询问用户是否安装并使用，获同意后再安装。
- MCP 用 `codegraph_explore` 或 `codegraph_node`。CLI 用 `codegraph explore "<问题或符号>"` 或 `codegraph node <符号或文件>`。

## 按任务阅读

- 修改 CLI、HTTP 或存储逻辑前，先读[模块边界与命令注册](docs/agents/development.md)。
- 修改图像算法、条码或 JSON 输出前，先读[操作与输出契约](docs/agents/contracts.md)。
- 修改测试或准备发布前，先读[验证与发布](docs/agents/testing.md)。

## 实现边界

- `itb` 使用 Go 和 `urfave/cli/v3`。模块名与 Go 版本以 [go.mod](go.mod) 为准。Go 主程序保持 `CGO_ENABLED=0`。原生压缩器和 ZXing reader 随主程序分发。条码生成只用 Go，运行时无需另装 ZXing、Python 或 uv。
- CLI 和 HTTP 只将输入映射为领域 `Options`。归一化、校验与业务分派由领域包负责。HTTP 不得调用 CLI。
- 领域层拒绝输出与任一输入指向同一文件，包括等价路径、硬链接、符号链接和图片水印。显式原地修改必须用临时文件原子替换。适配器不得绕过检查。
- HTTP 默认监听 `127.0.0.1`。`--no-auth` 仅用于回环开发。远程部署必须同时使用 `ITB_API_TOKEN` Bearer 认证和反向代理。
- 保留 [bins/README.md](bins/README.md)，确保干净检出时 `//go:embed bins/**` 仍能匹配。平台二进制由 CI 注入，不入库。
- 构建前阅读[原生工具构建指南](docs/agents/build-bins.md)。

## 验证与交付

- `make go-check` 执行模块校验与 vet，别名为 `make check`。
- `make go-test` 执行全包测试，别名为 `make test`。先核对 MinIO 测试环境。
- 无需真实 MinIO 时用 `make test-unit`。它仍执行其他 CLI 端到端测试。
- `make go-build` 只编译包。
- 用 `make build` 在根目录生成带版本号的 `itb`。
- 脚本按 `schema_version` 判断版本。修改任何输出字段前评估兼容性，并在 [CHANGELOG](CHANGELOG.md) 记录。

## 文档

- 中英文 README 页首保持互链。
- 功能、命令、选项、参数、示例、环境变量或目录结构变化时，同步更新两份 README 和对应的双语指南。
- 两种语言的小节和 `<details>` 一一对应，增删或改名同步进行。
- 只翻译说明文字。保留命令、选项、参数名和代码块。英文表头用 Option / Default / Description。

## Skill 同步

- 新增、修改或移除任何用户可见特性时，必须在同一变更中同步更新[中文 Skill](skills/image-tool-box/SKILL.md)。即使 CLI 参数不变，HTTP API、图像处理、条码、S3、安装方式、默认值、限制或输出契约的变化也适用。
- `SKILL.md` 只保留任务路由、共用流程和约束。具体用法、示例和验证步骤写入按需读取的[专题参考](skills/image-tool-box/references/)。按影响范围更新对应文件。若界面描述或默认提示受影响，同步更新[界面元数据](skills/image-tool-box/agents/openai.yaml)。
- 保留 Skill 名 `image-tool-box`、程序名 `itb` 和入库规则。
- 交付前对照实际行为验证受影响的示例，检查入口链接和专题引用。未同步更新 Skill 的特性变更不得视为完成。
