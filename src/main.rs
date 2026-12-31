#![forbid(unsafe_code)]
mod anim_cli;
mod barcode_cli;
mod barcode_command;
mod command;
mod output;
mod s3_cli;
mod s3_command;
mod serve_cli;
mod serve_command;

use clap::{ArgMatches, error::ErrorKind};
use itb::{Cancel, Error, Result, compare, geometry, inspect, watermark, write};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Arc, atomic::Ordering},
};

fn execute(op: &str, args: &ArgMatches, cancel: &Cancel) -> Result<Value> {
    let path = |key: &str| args.get_one::<PathBuf>(key).unwrap().as_path();
    let validate = |path: &Path| -> Result<()> {
        if args.get_flag("json")
            && (path.to_str().is_none() || std::path::absolute(path)?.to_str().is_none())
        {
            return Err(Error::argument("JSON 路径必须能够无损表示为 UTF-8"));
        }
        Ok(())
    };
    match op {
        "s3" => s3_cli::execute(args, cancel),
        "barcode" => barcode_cli::execute(args, cancel),
        "anim" => anim_cli::execute(args, cancel),
        "inspect" => {
            let input = path("FILE");
            validate(input)?;
            let mut hashes: Vec<_> = args
                .get_many::<String>("hash")
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            if args.get_flag("plain") {
                if hashes.iter().any(|s| s != "sha256") {
                    return Err(Error::argument("--plain 只支持 --hash sha256"));
                }
                hashes = vec!["sha256".into()];
            }
            inspect::inspect(
                input,
                inspect::Options {
                    frames: args.get_flag("frames"),
                    full_decode: args.get_flag("full-decode"),
                    no_detail: args.get_flag("no-detail"),
                    strict: args.get_flag("strict"),
                    no_hash: args.get_flag("no-hash"),
                    hashes,
                },
                cancel,
            )
        }
        "compare" => {
            let (a, b) = (path("LEFT"), path("RIGHT"));
            validate(a)?;
            validate(b)?;
            let mut metrics = compare::Metrics::default();
            for m in args.get_many::<String>("metrics").into_iter().flatten() {
                match m.as_str() {
                    "psnr" => metrics.psnr = true,
                    "ssim" => metrics.ssim = true,
                    "ms-ssim" => metrics.ms_ssim = true,
                    _ => unreachable!(),
                }
            }
            compare::compare(a, b, metrics, cancel)
        }
        _ => {
            use write::Operation::*;
            let input = path("FILE");
            validate(input)?;
            let s = |name: &str| args.get_one::<String>(name).unwrap().clone();
            let operation = match op {
                "compress" => Compress,
                "resize" => {
                    let (width, height) = if let Some(size) = args.get_one::<String>("size") {
                        let bad = || Error::argument("--size 须为宽x高，例如 1200x630");
                        let (w, h) = size.split_once('x').ok_or_else(bad)?;
                        (
                            Some(w.parse().map_err(|_| bad())?),
                            Some(h.parse().map_err(|_| bad())?),
                        )
                    } else {
                        (
                            args.get_one::<usize>("width").copied(),
                            args.get_one::<usize>("height").copied(),
                        )
                    };
                    Resize(geometry::Resize {
                        width,
                        height,
                        scale: args.get_one::<String>("scale").cloned(),
                        fit: s("fit"),
                        anchor: s("anchor"),
                        filter: s("filter"),
                    })
                }
                "crop" => Crop(geometry::Crop {
                    width: args.get_one::<String>("width").cloned(),
                    height: args.get_one::<String>("height").cloned(),
                    anchor: s("anchor"),
                }),
                "rotate" => Rotate(*args.get_one("angle").unwrap()),
                "convert" => Convert,
                "grayscale" => Grayscale {
                    levels: *args.get_one("levels").unwrap(),
                    dither: s("dither"),
                },
                "watermark" => {
                    let font = args.get_one::<PathBuf>("font").cloned();
                    let image = args.get_one::<PathBuf>("image").cloned();
                    for p in font.iter().chain(&image) {
                        validate(p)?;
                    }
                    let repeat = s("mode") == "repeat";
                    if !repeat && (args.contains_id("space") || args.contains_id("angle")) {
                        return Err(Error::argument("--angle 和 --space 需要 --mode repeat"));
                    }
                    Watermark(watermark::Options {
                        max_working_bytes: usize::MAX,
                        text: args.get_one::<String>("text").cloned(),
                        image,
                        font,
                        font_size: args.get_one::<usize>("font-size").copied().unwrap_or(0),
                        color: args.get_one::<String>("text-color").cloned(),
                        scale: args.get_one::<f64>("scale").copied().unwrap_or(0.2),
                        margin: *args.get_one("margin").unwrap(),
                        opacity: *args.get_one("opacity").unwrap(),
                        position: s("position"),
                        repeat,
                        angle: args.get_one::<i32>("angle").copied().unwrap_or(30),
                        space: args.get_one::<u32>("space").copied().unwrap_or(0),
                    })
                }
                _ => unreachable!(),
            };
            let convert = matches!(op, "convert" | "grayscale");
            let opts = write::Options {
                operation,
                quality: if convert || op == "compress" {
                    *args.get_one("quality").unwrap()
                } else {
                    100
                },
                output: args.get_one::<PathBuf>("output").cloned(),
                replace: args
                    .get_one::<String>("if-exists")
                    .is_some_and(|s| s == "replace"),
                in_place: op == "compress" && args.get_flag("in-place"),
                lossless: convert && args.get_flag("lossless"),
                effort: if convert {
                    args.get_one("effort").copied()
                } else {
                    None
                },
                legacy: convert && args.get_flag("legacy-compatible"),
                background: if convert {
                    s("background")
                } else {
                    "#fff".into()
                },
            };
            validate(&opts.destination(input)?)?;
            write::run(input, opts, cancel)
        }
    }
}

fn emit(text: &str, committed: bool) -> ExitCode {
    let mut out = io::stdout().lock();
    if out
        .write_all(text.as_bytes())
        .and_then(|_| out.flush())
        .is_ok()
    {
        return ExitCode::SUCCESS;
    }
    if committed {
        let _ = writeln!(
            io::stderr(),
            "写入已提交，但报告写入失败。请检查目标，勿直接重试。"
        );
        return ExitCode::from(3);
    }
    ExitCode::FAILURE
}

fn fail(op: &str, e: Error, machine: bool, style: &str) -> ExitCode {
    if machine {
        let doc = json!({"schema_version":"itb.error.v1","operation":op,
        "error":{"code":e.code,"message":e.message,"retryable":e.retryable,"http_status":e.http_status,"provider_code":e.provider_code}});
        let _ = emit(&format!("{doc}\n"), false);
    } else {
        output::diagnostic(&e.message, style)
    }
    if e.code == "E_CANCELLED" {
        ExitCode::from(130)
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let argv: Vec<OsString> = std::env::args_os().collect();
    // Errors may occur before clap reaches --json. Never scan operands after --.
    let flags = argv.iter().skip(1).take_while(|arg| *arg != "--");
    let machine = flags.clone().any(|arg| arg == "--json");
    let matches = match command::command().try_get_matches_from(&argv) {
        Ok(m) => m,
        Err(e) if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) => {
            return emit(&e.to_string(), false);
        }
        Err(e) => {
            let mut words = flags.filter_map(|s| s.to_str());
            let tree = command::command();
            let op = words.find_map(|word| tree.find_subcommand(word));
            let label = op.map_or_else(
                || "itb".to_owned(),
                |cmd| {
                    let name = cmd.get_name();
                    match words.find_map(|word| cmd.find_subcommand(word)) {
                        Some(sub) => format!("{name}.{}", sub.get_name()),
                        None => name.to_owned(),
                    }
                },
            );
            return fail(
                &label,
                if label.starts_with("s3")
                    && argv.iter().any(|v| {
                        v.to_str().is_some_and(|s| {
                            [
                                "-a",
                                "-s",
                                "--secret-key",
                                "--access-key",
                                "--session-token",
                                "--endpoint",
                                "--proxy",
                                "-e",
                            ]
                            .iter()
                            .any(|p| s.starts_with(p))
                        })
                    })
                {
                    Error::argument("S3 参数无效，建议通过环境变量注入凭据")
                } else {
                    Error::argument(e.to_string().trim())
                },
                machine,
                "never",
            );
        }
    };
    let (op, args) = matches.subcommand().unwrap();
    let style = args.get_one::<String>("color").unwrap();
    let writing = !matches!(op, "inspect" | "compare")
        && !(op == "barcode" && args.subcommand_name() == Some("decode"));
    let label = args
        .subcommand_name()
        .map_or_else(|| op.to_owned(), |sub| format!("{op}.{sub}"));
    let plain = op == "inspect" && args.get_flag("plain")
        || label == "s3.list" && args.subcommand().unwrap().1.get_flag("plain");
    let quiet = args.get_flag("quiet");
    // clap validates conflicts per command before propagating global values.
    let colors = flags
        .filter(|s| *s == "--color" || s.to_str().is_some_and(|v| v.starts_with("--color=")))
        .count();
    let conflict = if machine && plain {
        Some("--json 与 --plain 互斥")
    } else if quiet && args.get_flag("verbose") {
        Some("--quiet 与 --verbose 互斥")
    } else if colors > 1 {
        Some("只能指定一次 --color")
    } else {
        None
    };
    if let Some(msg) = conflict {
        return fail(&label, Error::argument(msg), machine, "never");
    }
    let show = !machine && !plain && !quiet;
    if show && args.get_flag("verbose") {
        let _ = writeln!(io::stderr(), "itb v{} · {op}", env!("CARGO_PKG_VERSION"));
    }
    let cancel = Arc::new(Cancel::new(false));
    let signal = cancel.clone();
    if let Err(e) = ctrlc::set_handler(move || signal.store(true, Ordering::Relaxed)) {
        return fail(&label, Error::new("E_INTERNAL", e), machine, style);
    }
    if op == "serve" {
        return match serve_cli::run(args, &cancel) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(op, e, machine, style),
        };
    }
    let slow = op != "inspect" || args.get_flag("full-decode") || args.get_flag("frames");
    let result = output::progress(slow && show && !args.get_flag("no-progress"), op, || {
        execute(op, args, &cancel)
    });
    let report = match result {
        Ok(doc) => doc,
        Err(e) => return fail(&label, e, machine, if plain { "never" } else { style }),
    };
    let writing = writing
        && !matches!(label.as_str(), "s3.stat" | "s3.list")
        && !matches!(report["status"].as_str(), Some("skipped" | "reused"));
    let text = if machine {
        format!("{report}\n")
    } else if plain && label == "s3.list" {
        match s3_cli::plain(&report) {
            Ok(s) => s,
            Err(e) => return fail(&label, e, false, "never"),
        }
    } else if plain {
        format!("{}\n", report["hashes"]["sha256"].as_str().unwrap())
    } else if quiet && writing {
        return ExitCode::SUCCESS;
    } else {
        output::human(&label, &report, style)
    };
    emit(&text, writing)
}
