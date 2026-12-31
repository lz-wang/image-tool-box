use clap::{Arg, ArgAction, Command, value_parser};

pub fn command() -> Command {
    let option = |name, default, help| Arg::new(name).long(name).default_value(default).help(help);
    let number = |name, default, help| {
        option(name, default, help).value_parser(value_parser!(std::num::NonZeroUsize))
    };
    Command::new("serve")
        .about("启动 HTTP v1 服务，默认要求 ITB_API_TOKEN")
        .arg(option("addr", "127.0.0.1:8080", "监听地址和端口"))
        .arg(option("max-upload", "64MiB", "整个 multipart 请求上限，支持 KiB、MiB 或 GiB"))
        .arg(number("max-pixels", "50000000", "输入和输出图片的最大像素数"))
        .arg(number("max-dimension", "16384", "图片单边最大像素数"))
        .arg(number("max-concurrent", "2", "最大并发操作数"))
        .arg(option("max-working-bytes", "512MiB", "每个操作的工作集上限"))
        .arg(option("timeout", "2m", "从接收请求体到准备好响应的超时，如 30s"))
        .arg(Arg::new("no-auth").long("no-auth").action(ArgAction::SetTrue).help("仅在回环地址关闭认证"))
        .after_help("远程访问须配置 ITB_API_TOKEN 并使用 HTTPS 反向代理。\n  itb serve --addr 127.0.0.1:8080")
}
