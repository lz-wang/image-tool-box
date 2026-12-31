use clap::ArgMatches;
use itb::{
    Cancel, Error, Result,
    animation::{self, Edit, Selection},
};
use serde_json::Value;
use std::path::PathBuf;

pub fn execute(parent: &ArgMatches, cancel: &Cancel) -> Result<Value> {
    let (sub, args) = parent.subcommand().unwrap();
    let path = |name: &str| args.get_one::<PathBuf>(name).unwrap().as_path();
    let input = path("FILE");
    let output = path("output");
    if args.get_flag("json") {
        for path in [input, output] {
            if path.to_str().is_none() || std::path::absolute(path)?.to_str().is_none() {
                return Err(Error::argument("JSON 路径必须能够无损表示为 UTF-8"));
            }
        }
    }
    let plays = || *args.get_one::<u16>("plays").unwrap();
    let duration = |name: &str| animation::duration(args.get_one::<String>(name).unwrap());
    let op = match sub {
        "create" => Edit::Create {
            fps: *args.get_one("fps").unwrap(),
            plays: plays(),
        },
        "split" => Edit::Split,
        "speed" => Edit::Speed(*args.get_one("factor").unwrap()),
        "loop" => Edit::Loop(plays()),
        "reverse" => Edit::Reverse,
        "trim" => Edit::Trim {
            start: duration("start")?,
            duration: duration("duration")?,
        },
        "frame" => Edit::Frame {
            selection: if let Some(index) = args.get_one::<usize>("index") {
                Selection::Index(*index)
            } else {
                Selection::At(duration("at")?)
            },
            quality: *args.get_one("quality").unwrap(),
            lossless: args.get_flag("lossless"),
            effort: args.get_one("effort").copied(),
            legacy: args.get_flag("legacy-compatible"),
            background: args.get_one::<String>("background").unwrap().clone(),
        },
        _ => unreachable!(),
    };
    let replace = sub != "split"
        && args
            .get_one::<String>("if-exists")
            .is_some_and(|s| s == "replace");
    animation::run(input, output, op, replace, cancel)
}
