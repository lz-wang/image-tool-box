use clap::{Arg, ArgAction, Command, value_parser};
use std::path::PathBuf;

pub fn command() -> Command {
    let dimension = |key: &'static str, default: &'static str, help: &'static str| {
        Arg::new(key)
            .long(key)
            .help(help)
            .value_parser(value_parser!(u32))
            .default_value(default)
    };
    Command::new("barcode")
        .about("生成或读取条码，返回条码的四个角点")
        .subcommand_required(true)
        .subcommand(Command::new("encode")
            .about("生成 QR、Code128、Code39、EAN13 或 EAN8 的 PNG")
            .arg(Arg::new("TYPE").required(true).value_parser(["qr","code128","code39","ean13","ean8"]).ignore_case(true))
            .arg(Arg::new("DATA").required(true).help("QR UTF-8、Code128 1–80 个 ASCII、Code39 大写标准字符或 EAN 数字"))
            .arg(Arg::new("output").short('o').long("output").required(true).value_parser(value_parser!(PathBuf)).help("PNG 目标路径，自动创建父目录"))
            .arg(Arg::new("if-exists").long("if-exists").default_value("fail").value_parser(["fail","replace"]).help("目标存在时的处理方式"))
            .arg(Arg::new("error-correction").long("error-correction").default_value("M").value_parser(["L","M","Q","H"]).ignore_case(true).help("QR 纠错级别"))
            .arg(dimension("module-size","10","QR 每个模块的边长，单位 px"))
            .arg(dimension("border","4","QR 静区的模块数，可以为 0"))
            .arg(dimension("module-width","2","一维码每个模块的宽度，单位 px"))
            .arg(dimension("module-height","80","一维码条高，单位 px"))
            .arg(Arg::new("no-draw-text").long("no-draw-text").action(ArgAction::SetTrue).help("省略一维码的底部文字"))
            .after_help("示例\n  itb barcode encode qr '你好' -o code.png\n  itb barcode encode ean13 690123456789 -o item.png --json"))
        .subcommand(Command::new("decode")
            .about("读取静态 JPEG、PNG 或 WebP 内的条码，未检出时返回空数组")
            .arg(Arg::new("FILE").required(true).value_parser(value_parser!(PathBuf)).help("条码图片路径"))
            .arg(Arg::new("type").long("type").action(ArgAction::Append).value_parser(["qr","micro-qr","rmqr","code128","code39","ean13","ean8"]).ignore_case(true).help("只查找这些码制，可以重复指定"))
            .after_help("示例\n  itb barcode decode code.png --type qr --json"))
}
