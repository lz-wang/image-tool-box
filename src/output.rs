use serde_json::Value;
use std::io::{self, IsTerminal, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

fn interactive(tty: bool) -> bool {
    tty && !std::env::var("TERM").is_ok_and(|s| s == "dumb")
}

pub fn paint(style: &str, tty: bool) -> bool {
    style == "always"
        || (style == "auto" && interactive(tty) && std::env::var_os("NO_COLOR").is_none())
}

fn escape(text: &str) -> String {
    let mut s = String::new();
    for ch in text.chars() {
        if ch.is_control() || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
            s.extend(ch.escape_default())
        } else {
            s.push(ch)
        }
    }
    s
}

fn width() -> usize {
    if !io::stdout().is_terminal() {
        return usize::MAX;
    }
    terminal_size::terminal_size_of(io::stdout())
        .map(|(w, _)| usize::from(w.0))
        .filter(|n| *n > 0)
        .unwrap_or(80)
        .max(12)
}

pub fn line(text: &str, style: &str, color: bool) -> String {
    if color {
        format!("\x1b[{style}m{text}\x1b[0m")
    } else {
        text.to_owned()
    }
}

fn bytes(n: u64) -> String {
    let mut value = n as f64;
    let mut unit = "B";
    for next in ["KiB", "MiB", "GiB", "TiB"] {
        if value < 1024.0 {
            break;
        }
        unit = next;
        value /= 1024.0;
    }
    if unit == "B" {
        format!("{n} B")
    } else {
        format!("{value:.2} {unit}")
    }
}

fn row(s: &mut String, label: &str, value: &str, limit: usize) {
    let pad = 10usize.saturating_sub(label.width());
    s.push_str(label);
    s.push_str(&" ".repeat(pad));
    let mut col = 10;
    for g in escape(value).graphemes(true) {
        if col + g.width() > limit {
            s.push_str("\n  ");
            col = 2;
        }
        s.push_str(g);
        col += g.width();
    }
    s.push('\n');
}

pub fn human(op: &str, v: &Value, style: &str) -> String {
    let color = paint(style, io::stdout().is_terminal());
    let mut s = line(&op.to_uppercase(), "1;36", color);
    let warn = v.get("error").is_some() || v.get("warnings").is_some();
    s.push_str("  ");
    s.push_str(&if warn {
        line("警告", "33", color)
    } else {
        line("完成", "32", color)
    });
    s.push('\n');
    let limit = width();
    let mut field = |label: &str, value: &str| row(&mut s, label, value, limit);
    match op {
        "s3.list" => {
            field("存储桶", v["bucket"].as_str().unwrap());
            field(
                "范围",
                if v["complete"] == true {
                    "完整清单"
                } else {
                    "部分清单"
                },
            );
            field("页数", &v["pages"].to_string());
            field("对象数", &v["count"].to_string());
            for item in v["objects"].as_array().unwrap() {
                field(
                    "对象",
                    &format!(
                        "{}  {}  {}",
                        item["key"].as_str().unwrap(),
                        bytes(item["size"].as_u64().unwrap()),
                        item["last_modified"].as_str().unwrap()
                    ),
                );
            }
            if let Some(t) = v["next_continuation_token"].as_str() {
                field("继续令牌", t)
            }
        }
        "s3.put" | "s3.get" | "s3.stat" | "s3.rm" => {
            field("对象", v["key"].as_str().unwrap());
            if let Some(n) = v["size"].as_u64() {
                field("大小", &bytes(n))
            }
            for (k, label) in [
                ("status", "状态"),
                ("reason", "原因"),
                ("output_path", "输出"),
                ("content_type", "类型"),
                ("sha256", "SHA-256"),
                ("etag", "ETag"),
                ("last_modified", "修改时间"),
                ("cache_control", "缓存"),
                ("content_encoding", "编码"),
                ("content_disposition", "内容处置"),
                ("storage_class", "存储类别"),
                ("version_id", "版本"),
            ] {
                if let Some(value) = v[k].as_str() {
                    field(label, value)
                }
            }
            if let Some(map) = v["metadata"].as_object() {
                for (k, val) in map {
                    field("元数据", &format!("{}={}", k, val.as_str().unwrap()))
                }
            }
        }
        "compress" | "resize" | "crop" | "rotate" | "watermark" | "grayscale" | "convert" => {
            field("输入", v["input"]["path"].as_str().unwrap());
            field("输出", v["output"]["path"].as_str().unwrap());
            field("尺寸", &format!("{} × {}", v["width"], v["height"]));
            let n = v["input"]["size"].as_u64().unwrap();
            let m = v["output"]["size"].as_u64().unwrap();
            field("大小", &format!("{} → {}", bytes(n), bytes(m)));
            field(
                if m <= n { "节省" } else { "增加" },
                &format!(
                    "{} ({:.1}%)",
                    bytes(n.abs_diff(m)),
                    100.0 * n.abs_diff(m) as f64 / n as f64
                ),
            );
            field("耗时", &format!("{} ms", v["elapsed_ms"]));
        }
        "barcode.encode" => {
            field("输出", v["output"]["path"].as_str().unwrap_or(""));
            field("内容", v["encoded_text"].as_str().unwrap_or(""));
            field(
                "尺寸",
                &format!("{} × {}", v["output"]["width"], v["output"]["height"]),
            );
        }
        "barcode.decode" => {
            if let Some(codes) = v["codes"].as_array() {
                field("码数", &codes.len().to_string());
                for code in codes {
                    field("类型", code["symbology"].as_str().unwrap_or(""));
                    field("内容", code["text"].as_str().unwrap_or(""));
                    field("位置", &code["points"].to_string());
                }
            }
        }
        name if name.starts_with("anim.") => {
            field("输出", v["output"]["path"].as_str().unwrap_or(""));
            field("尺寸", &format!("{} × {}", v["width"], v["height"]));
            if let Some(i) = v.get("index") {
                field("帧序号", &i.to_string())
            } else {
                field("帧数", &v["frame_count"].to_string())
            }
            if let Some(n) = v.get("loop_count") {
                field("播放次数", &n.to_string())
            }
        }
        "inspect" => {
            field("文件", v["file"]["path"].as_str().unwrap());
            field("大小", &bytes(v["file"]["size_bytes"].as_u64().unwrap()));
            if let Some(msg) = v["error"]["message"].as_str() {
                field("错误", msg)
            }
            if let Some(im) = v.get("image") {
                field("格式", im["format"].as_str().unwrap());
                field("尺寸", &format!("{} × {}", im["width"], im["height"]));
                field("颜色", im["color_model"].as_str().unwrap());
                if v["content"]["extension_matches"] == false {
                    field("扩展名", "与文件内容不符");
                }
                if let Some(ok) = im["full_decode_ok"].as_bool() {
                    field("完整解码", if ok { "通过" } else { "失败" });
                }
            } else if let Some(name) = v["content"]["format"].as_str() {
                field("格式", name)
            }
            if let Some(warnings) = v["warnings"].as_array() {
                for w in warnings {
                    field("警告", w.as_str().unwrap_or(""))
                }
            }
            if let Some(im) = v.get("image")
                && let Some(n) = im.get("frame_count")
            {
                field("帧数", &n.to_string());
                field("单轮时长", &format!("{} ms", im["duration_ms"]));
                field("播放次数", &im["loop_count"].to_string());
                if let Some(frames) = im["frames"].as_array() {
                    for f in frames {
                        field(
                            "帧",
                            &format!(
                                "#{} {} ms · {}×{} +{},{} · {} / {}",
                                f["index"],
                                f["delay_ms"],
                                f["width"],
                                f["height"],
                                f["x"],
                                f["y"],
                                f["blend"].as_str().unwrap_or(""),
                                f["disposal"].as_str().unwrap_or("")
                            ),
                        );
                    }
                }
            }
            if let Some(hashes) = v["hashes"].as_object() {
                for (name, val) in hashes {
                    field(&name.to_uppercase(), val.as_str().unwrap())
                }
            }
        }
        "compare" => {
            if v["psnr_infinite"] == true {
                field("PSNR", "+Inf dB");
            }
            if let Some(x) = v["psnr"].as_f64() {
                field("PSNR", &format!("{x:.6} dB"))
            }
            if let Some(x) = v["ssim"].as_f64() {
                field("SSIM", &format!("{x:.9}"))
            }
            if let Some(x) = v["ms_ssim"].as_f64() {
                field("MS-SSIM", &format!("{x:.9}"))
            }
        }
        _ => unreachable!(),
    }
    s
}

pub fn diagnostic(msg: &str, style: &str) {
    let _ = writeln!(
        io::stderr(),
        "{} {}",
        line("错误", "31", paint(style, io::stderr().is_terminal())),
        escape(msg)
    );
}

pub fn progress<T>(show: bool, op: &str, run: impl FnOnce() -> T) -> T {
    if !show || !interactive(io::stderr().is_terminal()) {
        return run();
    }
    std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel::<()>();
        scope.spawn(move || {
            let start = Instant::now();
            let mut visible = false;
            while rx
                .recv_timeout(Duration::from_millis(300))
                .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout)
            {
                let _ = write!(io::stderr(), "\r{op} {:.1}s", start.elapsed().as_secs_f32());
                visible = true;
            }
            if visible {
                let _ = write!(io::stderr(), "\r                    \r");
            }
        });
        let out = run();
        drop(tx);
        out
    })
}
