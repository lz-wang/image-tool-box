use clap::ArgMatches;
use itb::{
    Cancel, Error, Result, animation,
    httpapi::{self, Config},
};
use std::{num::NonZeroUsize, time::Duration};

fn bytes(s: &str) -> Result<usize> {
    let upper = s.trim().to_ascii_uppercase();
    [("KIB", 1 << 10), ("MIB", 1 << 20), ("GIB", 1 << 30)]
        .into_iter()
        .find_map(|(unit, scale)| {
            upper
                .strip_suffix(unit)?
                .trim()
                .parse::<NonZeroUsize>()
                .ok()?
                .get()
                .checked_mul(scale)
        })
        .ok_or_else(|| Error::argument("大小须为带 KiB、MiB 或 GiB 单位的正整数"))
}

pub fn run(args: &ArgMatches, cancel: &Cancel) -> Result<()> {
    let string = |name: &str| args.get_one::<String>(name).unwrap().as_str();
    let number = |name: &str| args.get_one::<NonZeroUsize>(name).unwrap().get();
    let config = Config {
        token: if args.get_flag("no-auth") {
            None
        } else {
            Some(
                std::env::var("ITB_API_TOKEN")
                    .map_err(|_| Error::argument("请设置 ITB_API_TOKEN"))?,
            )
        },
        max_upload: bytes(string("max-upload"))?,
        max_working: bytes(string("max-working-bytes"))?,
        max_concurrent: number("max-concurrent"),
        max_pixels: number("max-pixels"),
        max_dimension: number("max-dimension"),
        timeout: Duration::from_nanos(animation::duration(string("timeout"))?),
        quiet: args.get_flag("quiet") || args.get_flag("json"),
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(httpapi::serve(string("addr"), config, cancel))
}
