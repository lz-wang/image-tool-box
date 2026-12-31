use aws_credential_types::Credentials;
use clap::ArgMatches;
use itb::{
    Cancel, Error, Result,
    storage::{self, Action, Config, Get, List, Policy, Put},
};
use serde_json::Value;
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    time::Duration,
};

fn config(a: &ArgMatches) -> Result<Config> {
    let get = |k: &str, e: &str| {
        a.get_one::<String>(k)
            .cloned()
            .or_else(|| env::var(e).ok())
            .filter(|s| !s.is_empty())
    };
    let time = |k: &str| -> Result<Duration> {
        let t = itb::animation::duration(a.get_one::<String>(k).unwrap())?;
        if t == 0 && k != "operation-timeout" {
            return Err(Error::argument("连接与响应超时必须大于零"));
        }
        Ok(Duration::from_nanos(t))
    };
    let missing = || Error::new("E_INVALID_CONFIG", "请设置 S3 端点和存储桶");
    let path_style = match a.get_one::<bool>("force-path-style") {
        Some(v) => *v,
        None => match env::var("ITB_S3_FORCE_PATH_STYLE")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "true" | "1" => true,
            "false" | "" | "0" => false,
            _ => return Err(Error::new("E_INVALID_CONFIG", "路径寻址配置无效")),
        },
    };
    let endpoint = get("endpoint", "ITB_S3_ENDPOINT").ok_or_else(missing)?;
    let bucket = get("bucket", "ITB_S3_BUCKET").ok_or_else(missing)?;
    let invalid = || Error::new("E_INVALID_CREDENTIALS", "请检查 S3 凭据配置");
    let access = get("access-key", "ITB_S3_ACCESS_KEY_ID").ok_or_else(invalid)?;
    let secret = get("secret-key", "ITB_S3_SECRET_ACCESS_KEY").ok_or_else(invalid)?;
    let token = get("session-token", "ITB_S3_SESSION_TOKEN");
    Ok(Config {
        endpoint,
        bucket,
        path_style,
        region: get("region", "ITB_S3_REGION").unwrap_or_else(|| "us-east-1".into()),
        ca: a
            .get_one::<PathBuf>("ca-file")
            .cloned()
            .or_else(|| env::var_os("ITB_S3_CA_FILE").map(PathBuf::from)),
        proxy: get("proxy", "ITB_S3_PROXY"),
        credentials: Credentials::new(access, secret, token, None, "itb"),
        max_attempts: *a.get_one("max-attempts").unwrap(),
        connect_timeout: time("connect-timeout")?,
        header_timeout: time("response-header-timeout")?,
        operation_timeout: time("operation-timeout")?,
    })
}
fn default_name(key: &str) -> Result<PathBuf> {
    let s = key.rsplit('/').next().unwrap_or("");
    let stem = s.split('.').next().unwrap_or_default().to_ascii_uppercase();
    if s.is_empty()
        || s.ends_with(['.', ' '])
        || s.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        || s.chars().any(char::is_control)
        || matches!(stem.as_str(), "NUL" | "CON" | "AUX" | "PRN")
        || ["LPT", "COM"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        })
    {
        return Err(Error::argument(
            "不能安全地从对象键生成文件名，请用 -o 指定路径",
        ));
    }
    Ok(PathBuf::from(s))
}
pub fn execute(a: &ArgMatches, cancel: &Cancel) -> Result<Value> {
    let (op, m) = a.subcommand().unwrap();
    let s = |n: &str| m.get_one::<String>(n).cloned();
    let policy = || match s("if-exists").unwrap().as_str() {
        "verify" => Policy::Verify,
        "skip" => Policy::Skip,
        "replace" => Policy::Replace,
        _ => Policy::Fail,
    };
    let valid = |p: &Path| -> Result<()> {
        if a.get_flag("json") && p.to_str().is_none() {
            return Err(Error::argument("JSON 路径必须为 UTF-8"));
        }
        Ok(())
    };
    let mut key = if op == "list" { s("PREFIX") } else { s("KEY") };
    let action = match op {
        "list" => Action::List(List {
            page_size: usize::from(*m.get_one::<u16>("page-size").unwrap()),
            limit: *m.get_one("limit").unwrap(),
            all: m.get_flag("all"),
            token: s("continuation-token"),
        }),
        "stat" => Action::Stat,
        "rm" => {
            if !m.get_flag("yes") {
                if a.get_flag("json")
                    || a.get_flag("quiet")
                    || !io::stdin().is_terminal()
                    || !io::stderr().is_terminal()
                {
                    return Err(Error::argument("非交互删除必须显式提供 --yes"));
                }
                eprint!(
                    "确认删除 {:?} 中的 {:?}？ [y/N] ",
                    config(a)?.bucket,
                    key.as_deref().unwrap()
                );
                io::stderr().flush()?;
                let mut line = String::new();
                io::stdin().read_line(&mut line)?;
                if !matches!(line.trim().to_ascii_lowercase().as_str(), "yes" | "y") {
                    return Err(Error::new("E_CANCELLED", "未删除对象"));
                }
            }
            Action::Remove
        }
        "put" => {
            let file = m.get_one::<PathBuf>("FILE").unwrap().clone();
            valid(&file)?;
            if key.is_none() {
                key = file.file_name().and_then(|s| s.to_str()).map(String::from)
            }
            Action::Put(Put {
                file,
                policy: policy(),
                verify: m.get_flag("verify"),
                skip_unchanged: m.get_flag("skip-unchanged"),
                skip_matching: m.get_flag("skip-matching"),
                content_type: s("content-type"),
                cache_control: s("cache-control"),
                encoding: s("content-encoding"),
                disposition: s("content-disposition"),
                metadata: m
                    .get_many::<String>("metadata")
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect(),
            })
        }
        "get" => {
            let output = match m.get_one::<PathBuf>("output") {
                Some(v) => v.clone(),
                None => default_name(key.as_deref().unwrap())?,
            };
            valid(&output)?;
            Action::Get(Get {
                output,
                policy: policy(),
                verify: m.get_flag("verify"),
                sha256: s("verify-sha256"),
                size: m.get_one("expect-size").copied(),
                content_type: s("expect-content-type"),
            })
        }
        _ => unreachable!(),
    };
    let key = key.ok_or_else(|| Error::argument("必须指定有效的对象键"))?;
    let cfg = config(a)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(storage::run(&cfg, &key, &action, cancel))
}
pub fn plain(v: &Value) -> Result<String> {
    let mut text = String::new();
    for row in v["objects"].as_array().unwrap() {
        let key = row["key"].as_str().unwrap();
        if key.contains(['\n', '\r']) {
            return Err(Error::argument("对象键含换行，请改用 --json"));
        }
        text.push_str(key);
        text.push('\n')
    }
    Ok(text)
}
