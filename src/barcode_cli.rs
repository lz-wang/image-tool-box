use clap::ArgMatches;
use itb::{Cancel, Error, Result, barcode};
use serde_json::Value;
use std::path::PathBuf;

pub fn execute(args: &ArgMatches, cancel: &Cancel) -> Result<Value> {
    let (op, m) = args.subcommand().unwrap();
    let path = m
        .get_one::<PathBuf>(if op == "encode" { "output" } else { "FILE" })
        .unwrap();
    if args.get_flag("json")
        && (path.to_str().is_none() || std::path::absolute(path)?.to_str().is_none())
    {
        return Err(Error::argument("JSON 路径必须能够无损表示为 UTF-8"));
    }
    if op == "decode" {
        let types = m
            .get_many::<String>("type")
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>();
        return barcode::decode(path, &types, cancel);
    }
    let number = |key: &str| *m.get_one::<u32>(key).unwrap() as usize;
    let arg = |key: &str| m.get_one::<String>(key).unwrap().as_str();
    barcode::plan(barcode::Options {
        symbology: arg("TYPE"),
        data: arg("DATA"),
        error_correction: arg("error-correction"),
        module_size: number("module-size"),
        border: number("border"),
        module_width: number("module-width"),
        module_height: number("module-height"),
        draw_text: !m.get_flag("no-draw-text"),
    })?
    .write(path, arg("if-exists") == "replace", cancel)
}
