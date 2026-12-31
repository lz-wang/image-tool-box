use clap::{Arg, ArgAction, ColorChoice, Command, value_parser};
use std::path::PathBuf;

fn flag(name: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .help(help)
        .action(ArgAction::SetTrue)
}
fn input(name: &'static str) -> Arg {
    Arg::new(name)
        .help(match name {
            "LEFT" => "参考图路径",
            "RIGHT" => "待比较图路径",
            _ => "输入文件路径",
        })
        .required(true)
        .value_parser(value_parser!(PathBuf))
}

pub fn command() -> Command {
    Command::new("itb")
        .version(concat!("v", env!("CARGO_PKG_VERSION")))
        .about("Image Tool Box")
        .subcommand_required(true)
        .subcommand(crate::s3_command::command())
        .subcommand(crate::serve_command::command())
        .disable_help_subcommand(true)
        .color(ColorChoice::Never)
        .max_term_width(100)
        .arg(flag("json", "输出单个 JSON 对象，错误也写入 stdout").global(true))
        .arg(
            flag("quiet", "不显示进度和普通成功消息")
                .global(true)
                .conflicts_with("verbose"),
        )
        .arg(flag("verbose", "在 stderr 显示诊断信息").global(true))
        .arg(flag("no-progress", "关闭终端进度").global(true))
        .arg(
            Arg::new("color")
                .long("color")
                .global(true)
                .value_parser(["auto", "always", "never"])
                .default_value("auto")
                .help("终端颜色"),
        )
        .subcommand(
            Command::new("inspect")
                .arg(flag(
                    "frames",
                    "完整解码，列出动画每帧的位置、时长和处置方式",
                ))
                .about("按内容识别图片，报告尺寸、动画时间轴和摘要")
                .arg(input("FILE"))
                .arg(flag("plain", "只输出 SHA-256").conflicts_with_all(["json", "no-hash"]))
                .arg(flag("strict", "无法识别或解码时返回失败"))
                .arg(flag("full-decode", "完整解码并报告检查结果"))
                .arg(flag("no-detail", "省略详细文件头"))
                .arg(flag("no-hash", "不计算文件摘要").conflicts_with("hash"))
                .arg(
                    Arg::new("hash")
                        .long("hash")
                        .action(ArgAction::Append)
                        .value_parser(["sha256", "sha1", "md5", "crc32"])
                        .help("可重复，默认计算四种摘要"),
                )
                .after_help("示例  itb inspect a.jpg --hash sha256 --json"),
        )
        .subcommand(animation())
        .subcommand(crate::barcode_command::command())
        .subcommand(
            Command::new("compare")
                .about("比较同尺寸静图或同时间轴动画的画质")
                .arg(input("LEFT"))
                .arg(input("RIGHT"))
                .arg(
                    Arg::new("metrics")
                        .long("metrics")
                        .value_delimiter(',')
                        .value_parser(["psnr", "ssim", "ms-ssim"])
                        .help("逗号分隔，默认 psnr,ms-ssim。SSIM 短边 ≥11，MS-SSIM 短边 ≥161"),
                )
                .after_help("示例  itb compare a.png b.png --metrics psnr,ssim"),
        )
        .subcommand(
            writer(
                "compress",
                "压缩 JPEG、PNG 或动画，默认 <name>_compressed.<ext>",
                "itb compress a.png -q 80 -o small.png",
            )
            .arg(quality("80"))
            .arg(
                flag("in-place", "替换输入。重新编码会移除元数据")
                    .conflicts_with_all(["output", "if-exists"]),
            ),
        )
        .subcommand(
            writer(
                "resize",
                "调整尺寸，默认 <name>_resized.<ext>",
                "itb resize a.jpg --size 1200x630 --fit fill --anchor top -o cover.jpg",
            )
            .arg(
                opt("size", "目标尺寸，如 1200x630")
                    .conflicts_with_all(["width", "height", "scale"]),
            )
            .arg(
                opt("width", "目标宽度（像素）")
                    .value_parser(value_parser!(usize))
                    .conflicts_with_all(["height", "scale"]),
            )
            .arg(
                opt("height", "目标高度（像素）")
                    .value_parser(value_parser!(usize))
                    .conflicts_with("scale"),
            )
            .arg(opt("scale", "缩放百分比，如 50%"))
            .arg(
                opt("fit", "双边缩放策略")
                    .value_parser(["fit", "fill", "stretch"])
                    .default_value("fit"),
            )
            .arg(anchor().default_value("center"))
            .arg(
                opt("filter", "重采样滤镜")
                    .value_parser(["nearest", "linear", "mitchell", "catmullrom", "lanczos"])
                    .default_value("lanczos"),
            ),
        )
        .subcommand(
            writer(
                "crop",
                "按锚点裁剪，默认 <name>_cropped.<ext>",
                "itb crop a.png --width 40% --anchor right -o part.png",
            )
            .arg(anchor().required(true))
            .arg(opt("width", "保留宽度百分比，如 40%"))
            .arg(opt("height", "保留高度百分比，如 60%")),
        )
        .subcommand(
            writer(
                "rotate",
                "旋转图片，默认 <name>_rotated.<ext>",
                "itb rotate a.png --angle -90 -o right.png",
            )
            .arg(
                opt(
                    "angle",
                    "角度范围 (-360, 360)，正数逆时针，负数顺时针，不可为 0",
                )
                .required(true)
                .allow_negative_numbers(true)
                .value_parser(value_parser!(f64)),
            ),
        )
        .subcommand(conversion(
            writer(
                "convert",
                "按 -o 的扩展名转码，必须指定目标",
                "itb convert a.png -o a.webp --lossless --effort 80",
            )
            .mut_arg("output", |a| a.required(true)),
            "80",
        ))
        .subcommand(conversion(
            writer(
                "grayscale",
                "转为灰度，默认 <name>_grayscale.png",
                "itb grayscale a.png --levels 4 --dither ordered -o ink.png",
            )
            .arg(
                opt("levels", "灰阶数 2/4/16/256")
                    .value_parser(value_parser!(usize))
                    .default_value("256"),
            )
            .arg(
                opt("dither", "低灰阶抖动")
                    .value_parser(["none", "fs", "ordered"])
                    .default_value("none"),
            ),
            "90",
        ))
        .subcommand(
            writer(
                "watermark",
                "文字或图片水印，默认 <name>_watermarked.<ext>",
                "itb watermark a.png --text Demo --text-color '#fff' -o marked.png",
            )
            .arg(
                opt("text", "文字水印")
                    .short('t')
                    .required_unless_present("image")
                    .conflicts_with("image"),
            )
            .arg(
                opt("image", "静态图片水印")
                    .value_parser(value_parser!(PathBuf))
                    .required_unless_present("text"),
            )
            .arg(opt("text-color", "文字颜色 #RGB、#RRGGBB 或 #RRGGBBAA").requires("text"))
            .arg(
                opt("font", "显式 TTF、OTF 或 TTC 字体")
                    .value_parser(value_parser!(PathBuf))
                    .requires("text"),
            )
            .arg(
                opt("font-size", "字号（像素），0 表示自动")
                    .value_parser(value_parser!(usize))
                    .requires("text"),
            )
            .arg(
                opt("mode", "定位或平铺文字")
                    .short('m')
                    .value_parser(["position", "repeat"])
                    .default_value("position"),
            )
            .arg(
                opt("position", "定位模式的水印位置")
                    .value_parser([
                        "bottom-right",
                        "bottom-left",
                        "top-left",
                        "top-right",
                        "center",
                    ])
                    .default_value("bottom-right"),
            )
            .arg(
                opt("opacity", "不透明度，范围 0–1")
                    .value_parser(value_parser!(f64))
                    .default_value("0.5"),
            )
            .arg(
                opt("margin", "边距占底图短边的比例")
                    .value_parser(value_parser!(f64))
                    .default_value("0.04"),
            )
            .arg(
                opt("scale", "图片水印与底图短边的比例，默认 0.2")
                    .requires("image")
                    .value_parser(value_parser!(f64)),
            )
            .arg(
                opt("angle", "平铺角度，默认 30 度")
                    .allow_negative_numbers(true)
                    .value_parser(value_parser!(i32))
                    .requires("text"),
            )
            .arg(
                opt("space", "平铺间距，0 表示自动")
                    .value_parser(value_parser!(u32))
                    .requires("text"),
            ),
        )
}

fn writer(name: &'static str, about: &'static str, example: &str) -> Command {
    Command::new(name)
        .about(about)
        .arg(input("FILE"))
        .arg(
            opt("output", "目标文件，默认拒绝覆盖")
                .value_name("FILE")
                .short('o')
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(
            opt("if-exists", "默认 fail，replace 允许替换其他可写普通文件")
                .value_parser(["fail", "replace"]),
        )
        .after_help(format!(
            "示例  {example}\n静态输出移除元数据。历史 Go WebP 文件须先核对来源和像素。"
        ))
}
fn opt(name: &'static str, desc: &'static str) -> Arg {
    Arg::new(name).long(name).help(desc)
}
fn anchor() -> Arg {
    opt("anchor", "锚点").value_parser([
        "center",
        "left",
        "right",
        "top",
        "bottom",
        "top-left",
        "top-right",
        "bottom-left",
        "bottom-right",
    ])
}
fn quality(q: &'static str) -> Arg {
    opt("quality", "编码质量 1–100，PNG 压缩时为最低质量")
        .short('q')
        .value_parser(value_parser!(u8).range(1..=100))
        .default_value(q)
}
fn conversion(cmd: Command, q: &'static str) -> Command {
    cmd.arg(quality(q))
        .arg(flag("lossless", "无损 WebP，PNG 始终无损").conflicts_with("quality"))
        .arg(
            opt("effort", "无损 WebP 编码工作量 1–100，默认 80")
                .value_parser(value_parser!(u8).range(1..=100))
                .requires("lossless"),
        )
        .arg(flag(
            "legacy-compatible",
            "写出兼容旧 Go 读端的 WebP，可能显著增大体积",
        ))
        .arg(opt("background", "灰度或 JPEG 铺底色，必须不透明").default_value("#fff"))
}
fn animation() -> Command {
    let edit =
        |name, about, example| writer(name, about, example).mut_arg("output", |a| a.required(true));
    let plays = || opt("plays", "播放总次数，0 表示无限").value_parser(value_parser!(u16));
    Command::new("anim")
        .subcommand_required(true)
        .about("编辑 GIF、动画 WebP 和 APNG。仅 frame 和 split 提取静图")
        .subcommand(
            conversion(
                edit(
                    "frame",
                    "按序号或单轮时间提取一帧静图",
                    "itb anim frame a.webp --at 150ms -o still.png",
                ),
                "80",
            )
            .arg(
                opt("index", "从 0 开始的帧序号")
                    .value_parser(value_parser!(usize))
                    .required_unless_present("at")
                    .conflicts_with("at"),
            )
            .arg(opt("at", "单轮时间，如 1.5s，含起点不含终点").required_unless_present("index")),
        )
        .subcommand(
            Command::new("split")
                .about("将完整画面写入新目录")
                .arg(input("FILE"))
                .arg(
                    opt("output", "新目录，按 frame-000000.png 编号")
                        .required(true)
                        .short('o')
                        .value_parser(value_parser!(PathBuf)),
                )
                .after_help("示例  itb anim split a.gif -o frames/"),
        )
        .subcommand(
            edit(
                "create",
                "按文件名排序，合成至少两张同尺寸静图",
                "itb anim create frames/ --fps 12 --plays 0 -o a.webp",
            )
            .mut_arg("FILE", |a| a.help("包含 JPEG、PNG 或 WebP 的目录"))
            .arg(
                opt("fps", "每秒帧数，大于 0 且不超过 1000")
                    .value_parser(value_parser!(f64))
                    .default_value("10"),
            )
            .arg(plays().default_value("0")),
        )
        .subcommand(
            edit(
                "speed",
                "按倍数改变速度",
                "itb anim speed a.gif --factor 2 -o fast.gif",
            )
            .arg(
                opt("factor", "正数，2 表示两倍速")
                    .required(true)
                    .value_parser(value_parser!(f64)),
            ),
        )
        .subcommand(
            edit(
                "loop",
                "设置播放次数",
                "itb anim loop a.gif --plays 3 -o repeat.gif",
            )
            .arg(plays().required(true)),
        )
        .subcommand(
            edit(
                "trim",
                "按时间区间裁切，保留动画容器",
                "itb anim trim a.gif --start 1s --duration 2s -o clip.gif",
            )
            .arg(opt("start", "起点，含该时刻").default_value("0s"))
            .arg(opt("duration", "正时长，如 1s500ms").required(true)),
        )
        .subcommand(edit(
            "reverse",
            "倒转画面和对应的帧时长",
            "itb anim reverse a.gif -o reversed.gif",
        ))
}
