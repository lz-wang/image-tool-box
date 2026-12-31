//! S3 object operations. Callers supply configuration and authorization for replacement.
mod listing;
mod transfer;
mod transport;
use crate::{Cancel, Error, Result, check};
use aws_credential_types::Credentials;
use axum::http::{HeaderMap, Method, Uri};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use transport::{encode, timeout_error};

pub struct Config {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub credentials: Credentials,
    pub path_style: bool,
    pub max_attempts: u32,
    pub connect_timeout: Duration,
    pub header_timeout: Duration,
    pub operation_timeout: Duration,
    pub ca: Option<PathBuf>,
    pub proxy: Option<String>,
}

#[derive(PartialEq, Eq, Default, Clone, Copy)]
pub enum Policy {
    #[default]
    Fail,
    Skip,
    Verify,
    Replace,
}

#[derive(Default)]
pub struct Put {
    pub file: PathBuf,
    pub policy: Policy,
    pub verify: bool,
    pub skip_unchanged: bool,
    pub skip_matching: bool,
    pub content_type: Option<String>,
    pub cache_control: Option<String>,
    pub disposition: Option<String>,
    pub encoding: Option<String>,
    pub metadata: Vec<String>,
}
#[derive(Default)]
pub struct Get {
    pub output: PathBuf,
    pub policy: Policy,
    pub verify: bool,
    pub sha256: Option<String>,
    pub size: Option<u64>,
    pub content_type: Option<String>,
}
pub struct List {
    pub page_size: usize,
    pub limit: usize,
    pub token: Option<String>,
    pub all: bool,
}
pub enum Action {
    Put(Put),
    Get(Get),
    Stat,
    List(List),
    Remove,
}

struct Store<'a> {
    cfg: &'a Config,
    origin: String,
    started: std::time::Instant,
    tls: Option<rustls::ClientConfig>,
    proxy: Option<Uri>,
    // One command, one origin. Never share sockets across credentials or endpoints.
    sender: Option<hyper::client::conn::http1::SendRequest<axum::body::Body>>,
}

fn object_path(key: &str) -> String {
    key.split('/').map(encode).collect::<Vec<_>>().join("/")
}

fn header<'a>(map: &'a HeaderMap, key: &str) -> Option<&'a str> {
    map.get(key)?.to_str().ok()
}
fn size(map: &HeaderMap) -> Result<u64> {
    header(map, "content-length")
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::new("E_NETWORK", "服务未返回有效对象大小"))
}
impl Store<'_> {
    fn check_deadline(&self) -> Result<()> {
        let limit = self.cfg.operation_timeout;
        if !limit.is_zero() && self.started.elapsed() >= limit {
            return Err(timeout_error());
        }
        Ok(())
    }
    async fn head(&mut self, key: &str) -> Result<HeaderMap> {
        let response = self
            .request(Method::HEAD, &object_path(key), &HeaderMap::new(), None)
            .await?;
        if response.status() != 200 {
            return Err(Error::new("E_NETWORK", "HEAD 返回状态异常"));
        }
        Ok(response.into_parts().0.headers)
    }
    async fn stat(&mut self, key: &str) -> Result<Value> {
        let map = self.head(key).await?;
        let last = header(&map, "last-modified")
            .and_then(|v| httpdate::parse_http_date(v).ok())
            .and_then(|t| {
                time::OffsetDateTime::from(t)
                    .format(&time::format_description::well_known::Rfc3339)
                    .ok()
            });
        let mut v = json!({"schema_version":"itb.s3.stat.v1","key":key,"size":size(&map)?,
            "etag":header(&map,"etag").unwrap_or_default(),"last_modified":last.as_deref().unwrap_or("0001-01-01T00:00:00Z")});
        for name in [
            "content-type",
            "cache-control",
            "content-disposition",
            "content-encoding",
            "x-amz-storage-class",
            "x-amz-version-id",
        ] {
            if let Some(value) = header(&map, name) {
                v[name.trim_start_matches("x-amz-").replace('-', "_")] = value.into();
            }
        }
        for (name, value) in &map {
            if let Some(k) = name.as_str().strip_prefix("x-amz-meta-") {
                v["metadata"][k] = value
                    .to_str()
                    .map_err(|_| Error::unsupported("对象元数据无法安全表示"))?
                    .into()
            }
        }
        Ok(v)
    }
    async fn execute(&mut self, key: &str, action: &Action, cancel: &Cancel) -> Result<Value> {
        match action {
            Action::Put(opts) => self.put(key, opts, cancel).await,
            Action::Get(opts) => self.get(key, opts, cancel).await,
            Action::List(opts) => self.list(key, opts, cancel).await,
            Action::Stat => self.stat(key).await,
            Action::Remove => {
                let r = self
                    .request(Method::DELETE, &object_path(key), &HeaderMap::new(), None)
                    .await?;
                if !matches!(r.status().as_u16(), 200 | 204) {
                    return Err(Error::new("E_NETWORK", "DELETE 返回状态异常"));
                }
                Ok(json!({"schema_version":"itb.s3.delete.v1","key":key,"status":"deleted"}))
            }
        }
    }
}
pub async fn run(cfg: &Config, key: &str, action: &Action, cancel: &Cancel) -> Result<Value> {
    check(cancel)?;
    if !matches!(action, Action::List(_))
        && (key.is_empty() || key.len() > 1024 || key.contains('\0'))
    {
        return Err(Error::argument("对象键须为 1 至 1024 字节，且不能含 NUL"));
    }
    let mut client = Store::new(cfg)?;
    let started = client.started;
    let guard = async {
        loop {
            tokio::time::sleep(Duration::from_millis(25)).await;
            check(cancel)?;
        }
    };
    let work = client.execute(key, action, cancel);
    let result = async {
        if cfg.operation_timeout.is_zero() {
            work.await
        } else {
            tokio::time::timeout(
                cfg.operation_timeout.saturating_sub(started.elapsed()),
                work,
            )
            .await
            .map_err(|_| timeout_error())?
        }
    };
    tokio::select! {biased; v=guard=>v, v=result=>v}
}
