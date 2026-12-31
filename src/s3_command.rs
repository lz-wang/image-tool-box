use clap::{Arg, ArgAction, Command, value_parser};
use std::path::PathBuf;
fn opt(n: &'static str, h: &'static str) -> Arg {
    Arg::new(n).long(n).help(h)
}
fn flag(n: &'static str, h: &'static str) -> Arg {
    opt(n, h).action(ArgAction::SetTrue)
}
fn key() -> Arg {
    Arg::new("KEY").required(true).help("按字面处理的对象键")
}
pub fn command() -> Command {
    Command::new("s3")
        .about("S3 对象存储，默认拒绝覆盖")
        .subcommand_required(true)
        .args(
            [
                opt("endpoint", "端点 URL，默认读取 ITB_S3_ENDPOINT").short('e'),
                opt("region", "签名区域，默认 us-east-1").short('r'),
                opt("bucket", "存储桶名称，默认读取 ITB_S3_BUCKET").short('b'),
                opt("access-key", "建议用 ITB_S3_ACCESS_KEY_ID").short('a'),
                opt("secret-key", "建议用 ITB_S3_SECRET_ACCESS_KEY").short('s'),
                opt("session-token", "建议用 ITB_S3_SESSION_TOKEN"),
                opt("force-path-style", "使用路径寻址")
                    .num_args(0..=1)
                    .require_equals(true)
                    .default_missing_value("true")
                    .value_parser(value_parser!(bool)),
                opt("ca-file", "信任指定 PEM 或 DER 根证书").value_parser(value_parser!(PathBuf)),
                opt("proxy", "通过 HTTP CONNECT 代理访问 HTTPS 端点"),
                opt("max-attempts", "单次请求尝试次数，含首次")
                    .value_parser(value_parser!(u32).range(1..))
                    .default_value("3"),
                opt("connect-timeout", "连接超时").default_value("30s"),
                opt("response-header-timeout", "等待响应头的超时").default_value("30s"),
                opt("operation-timeout", "总超时，0 表示不限").default_value("0"),
            ]
            .map(|a| a.global(true)),
        )
        .subcommand(
            Command::new("put")
                .about("上传本地文件，默认条件创建")
                .arg(
                    Arg::new("FILE")
                        .help("输入文件路径")
                        .required(true)
                        .value_parser(value_parser!(PathBuf)),
                )
                .arg(key().required(false))
                .arg(
                    opt("if-exists", "已存在时的处理策略")
                        .value_parser(["fail", "skip", "verify", "replace"])
                        .default_value("fail"),
                )
                .arg(flag("verify", "写入后用 HEAD 检查对象状态"))
                .arg(
                    flag("skip-unchanged", "仅配合 replace，摘要相同则跳过")
                        .conflicts_with("skip-matching"),
                )
                .arg(flag("skip-matching", "仅配合 replace，状态匹配则复用"))
                .arg(opt("metadata", "KEY=VALUE，可重复指定").action(ArgAction::Append))
                .arg(opt("content-type", "覆盖自动检测的内容类型"))
                .arg(opt("cache-control", "缓存指令"))
                .arg(opt("content-disposition", "内容处置"))
                .arg(opt("content-encoding", "内容编码")),
        )
        .subcommand(
            Command::new("get")
                .about("下载并在提交前校验对象")
                .arg(key())
                .arg(
                    opt("output", "目标路径，默认使用安全的对象文件名")
                        .short('o')
                        .value_parser(value_parser!(PathBuf)),
                )
                .arg(
                    opt("if-exists", "本地文件存在时的处理策略")
                        .value_parser(["fail", "verify", "replace"])
                        .default_value("fail"),
                )
                .arg(flag("verify", "对照对象 itb-sha256 元数据校验"))
                .arg(opt("verify-sha256", "可信的 64 位十六进制 SHA-256"))
                .arg(opt("expect-size", "期望字节数").value_parser(value_parser!(u64)))
                .arg(opt("expect-content-type", "期望的内容类型")),
        )
        .subcommand(
            Command::new("stat")
                .about("查询对象属性和元数据")
                .arg(key()),
        )
        .subcommand(
            Command::new("list")
                .about("列出指定前缀的对象")
                .arg(Arg::new("PREFIX").default_value("").help("对象键前缀"))
                .arg(flag("plain", "每行仅输出一个键，含换行的键需改用 JSON"))
                .arg(
                    opt("page-size", "单页对象数")
                        .value_parser(value_parser!(u16).range(1..=1000))
                        .default_value("1000"),
                )
                .arg(
                    opt("limit", "总数上限，0 表示不限")
                        .value_parser(value_parser!(usize))
                        .default_value("0"),
                )
                .arg(opt("continuation-token", "从上次输出的令牌继续"))
                .arg(flag("all", "读取后续分页，直到末页或总数上限")),
        )
        .subcommand(
            Command::new("rm")
                .about("仅删除一个字面对象键")
                .arg(key())
                .arg(flag("yes", "确认删除该键")),
        )
}
