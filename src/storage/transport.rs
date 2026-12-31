use super::{Config, Store};
use crate::{Error, Result, files::Snapshot};
use aws_sigv4::{http_request::*, sign::v4};
use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, Method, Request, Response, Uri},
};
use futures_util::stream;
use http_body_util::{BodyExt, Limited};
use hyper::{body::Incoming, client::conn::http1};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::connect::{HttpConnector, proxy::Tunnel};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use serde::Deserialize;
use std::{
    io::{Read, Seek},
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::time::timeout;
use tower_service::Service;

const ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
pub(super) fn encode(s: &str) -> String {
    utf8_percent_encode(s, ESCAPE).to_string()
}

fn config_error() -> Error {
    Error::new(
        "E_INVALID_CONFIG",
        "S3 端点、代理、存储桶、区域或证书配置无效",
    )
}
pub(super) fn timeout_error() -> Error {
    let mut e = Error::new(
        "E_TIMEOUT",
        "S3 操作超时。写请求可能已到达服务端，请先核实目标",
    );
    e.retryable = true;
    e
}
pub(super) fn network() -> Error {
    let mut e = Error::new(
        "E_NETWORK",
        "S3 连接或传输失败。写请求可能已到达服务端，请先核实目标",
    );
    e.retryable = true;
    e
}
fn tls(ca: Option<&Path>) -> Result<ClientConfig> {
    let builder =
        ClientConfig::builder_with_provider(Arc::new(rustls_provider_rustcrypto_pq::provider()))
            .with_safe_default_protocol_versions()
            .map_err(|_| config_error())?;
    // Evaluate just the peer chain. Explicit trust stores still replace system roots.
    #[cfg(target_os = "macos")]
    if ca.is_none()
        && std::env::var_os("SSL_CERT_FILE").is_none()
        && std::env::var_os("SSL_CERT_DIR").is_none()
    {
        use rustls_platform_verifier::BuilderVerifierExt;
        return Ok(builder
            .with_platform_verifier()
            .map_err(|_| config_error())?
            .with_no_client_auth());
    }
    let mut roots = RootCertStore::empty();
    if let Some(path) = ca {
        let bytes = std::fs::read(path).map_err(|_| config_error())?;
        if bytes.starts_with(b"-----BEGIN") {
            for cert in CertificateDer::pem_slice_iter(&bytes) {
                roots
                    .add(cert.map_err(|_| config_error())?)
                    .map_err(|_| config_error())?;
            }
        } else {
            roots.add(bytes.into()).map_err(|_| config_error())?;
        }
    } else {
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    }
    if roots.is_empty() {
        return Err(config_error());
    }
    Ok(builder.with_root_certificates(roots).with_no_client_auth())
}
fn parse_endpoint(s: &str) -> Result<Uri> {
    let uri: Uri = s.parse().map_err(|_| config_error())?;
    if s.contains(['#', '?', '@'])
        || uri.host().is_none_or(str::is_empty)
        || uri.path() != "/"
        || !matches!(uri.scheme_str(), Some("http" | "https"))
    {
        return Err(config_error());
    }
    Ok(uri)
}
impl<'a> Store<'a> {
    pub(super) fn new(cfg: &'a Config) -> Result<Self> {
        if [
            &cfg.credentials.access_key_id(),
            &cfg.credentials.secret_access_key(),
            &cfg.credentials.session_token().unwrap_or("none"),
        ]
        .iter()
        .any(|v| v.is_empty() || !v.bytes().all(|c| c.is_ascii_graphic()))
        {
            return Err(Error::new("E_INVALID_CREDENTIALS", "S3 凭据格式无效"));
        }
        let started = std::time::Instant::now();
        if cfg.region.is_empty()
            || !cfg
                .region
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || cfg.max_attempts == 0
        {
            return Err(config_error());
        }
        let (origin, plain) = address(&cfg.endpoint, &cfg.bucket, cfg.path_style)?;
        let proxy = cfg.proxy.as_deref().map(parse_endpoint).transpose()?;
        if proxy
            .as_ref()
            .is_some_and(|p| plain || p.scheme_str() != Some("http"))
        {
            return Err(config_error());
        }
        let tls = if plain {
            None
        } else {
            Some(tls(cfg.ca.as_deref())?)
        };
        Ok(Self {
            started,
            origin,
            cfg,
            tls,
            sender: None,
            proxy,
        })
    }
    async fn connect(&self, uri: Uri) -> Result<http1::SendRequest<Body>> {
        let mut http = HttpConnector::new();
        http.set_nodelay(true);
        let (sender, connection) = if let Some(cfg) = &self.tls {
            http.enforce_http(false);
            let builder = HttpsConnectorBuilder::new()
                .with_tls_config(cfg.clone())
                .https_only()
                .enable_http1();
            let socket = if let Some(proxy) = &self.proxy {
                builder
                    .wrap_connector(Tunnel::new(proxy.clone(), http))
                    .call(uri)
                    .await
            } else {
                builder.wrap_connector(http).call(uri).await
            }
            .map_err(|_| network())?;
            http1::handshake(socket).await.map_err(|_| network())?
        } else {
            let socket = http.call(uri).await.map_err(|_| network())?;
            let (sender, c) = http1::handshake(socket).await.map_err(|_| network())?;
            tokio::spawn(c);
            return Ok(sender);
        };
        tokio::spawn(connection);
        Ok(sender)
    }
    pub(super) async fn send(
        &mut self,
        method: Method,
        suffix: &str,
        headers: &HeaderMap,
        upload: Option<&Snapshot>,
    ) -> Result<Response<Incoming>> {
        self.check_deadline()?;
        let url = format!("{}{suffix}", self.origin);
        let uri: Uri = url.parse().map_err(|_| config_error())?;
        let mut req = Request::builder()
            .method(method.clone())
            .uri(uri.path_and_query().unwrap().clone())
            .header("host", uri.authority().unwrap().as_str())
            .body(Body::empty())
            .map_err(|_| config_error())?;
        req.headers_mut().extend(headers.clone());
        let mut ready = None;
        let payload = if let Some(snap) = upload {
            let len = snap.source.meta.len();
            req.headers_mut()
                .insert("content-length", HeaderValue::from(len));
            if len != 0 {
                let (tx, rx) = tokio::sync::oneshot::channel();
                ready = Some(rx);
                let mut file = snap.file.try_clone()?;
                file.rewind()?;
                // Only one attempt reads the snapshot at a time. Stream bounded chunks.
                *req.body_mut() = Body::from_stream(stream::try_unfold(
                    (file, len, Some(tx)),
                    |(mut file, left, mut tx)| async move {
                        if left == 0 {
                            return Ok::<_, std::io::Error>(None);
                        }
                        let mut data = vec![0; left.min(65536) as usize];
                        file.read_exact(&mut data)?;
                        let rest = left - data.len() as u64;
                        if rest == 0 {
                            let _ = tx.take().unwrap().send(());
                        }
                        Ok(Some((data, (file, rest, tx))))
                    },
                ));
            }
            SignableBody::Precomputed(snap.sha256.clone())
        } else {
            SignableBody::Bytes(&[])
        };
        let identity = self.cfg.credentials.clone().into();
        let mut settings = SigningSettings::default();
        settings.percent_encoding_mode = PercentEncodingMode::Single;
        settings.uri_path_normalization_mode = UriPathNormalizationMode::Disabled;
        settings.payload_checksum_kind = PayloadChecksumKind::XAmzSha256;
        let params = v4::SigningParams::builder()
            .identity(&identity)
            .region(&self.cfg.region)
            .name("s3")
            .time(SystemTime::now())
            .settings(settings)
            .build()
            .map_err(|_| config_error())?
            .into();
        let items = req
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str(), v.to_str().expect("validated ASCII headers")));
        let signable = SignableRequest::new(method.as_str(), url.as_str(), items, payload)
            .map_err(|_| config_error())?;
        let (instructions, _) = sign(signable, &params)
            .map_err(|_| config_error())?
            .into_parts();
        instructions.apply_to_request_http1x(&mut req);
        // Keep-alive is opportunistic. A closed or still busy connection must
        // not delay the next page, conditional PUT, or verification HEAD.
        let mut sender = match self.sender.take().filter(|s| s.is_ready()) {
            Some(sender) => sender,
            None => timeout(self.cfg.connect_timeout, self.connect(uri))
                .await
                .map_err(|_| timeout_error())??,
        };
        let mut call = Box::pin(sender.send_request(req));
        if let Some(rx) = ready {
            tokio::select! {
                response=&mut call=>return response.map_err(|_|network()),
                _=rx=>{}
            }
        }
        let response = timeout(self.cfg.header_timeout, call)
            .await
            .map_err(|_| timeout_error())?
            .map_err(|_| network())?;
        self.sender = Some(sender);
        Ok(response)
    }
    pub(super) async fn request(
        &mut self,
        method: Method,
        suffix: &str,
        headers: &HeaderMap,
        upload: Option<&Snapshot>,
    ) -> Result<Response<Incoming>> {
        let mut uncertain = false;
        for attempt in 1..=self.cfg.max_attempts {
            let mut err = match self.send(method.clone(), suffix, headers, upload).await {
                Ok(response) if response.status().is_success() => return Ok(response),
                Ok(response) => {
                    provider_error(
                        response,
                        method == Method::PUT && headers.contains_key("if-none-match"),
                    )
                    .await
                }
                Err(e) => e,
            };
            if err.http_status == Some(412) && uncertain {
                // A previous write may have succeeded. A later 412 is not evidence of a skip.
                err.code = "E_NETWORK";
                err.message = "前次条件写入结果未知，请核实远端对象".into();
                err.retryable = false;
                return Err(err);
            }
            if !err.retryable || attempt == self.cfg.max_attempts {
                return Err(err);
            }
            uncertain |= upload.is_some() && err.code != "E_THROTTLED";
            backoff(attempt).await;
        }
        unreachable!()
    }
}
pub(super) async fn backoff(attempt: u32) {
    tokio::time::sleep(Duration::from_millis(50 << (attempt - 1).min(5))).await;
}

#[derive(Deserialize)]
struct Provider {
    #[serde(rename = "Code")]
    code: String,
}
pub(super) async fn provider_error(response: Response<Incoming>, conditional: bool) -> Error {
    let s = response.status().as_u16();
    let provider = Limited::new(response.into_body(), 65536)
        .collect()
        .await
        .ok()
        .and_then(|b| quick_xml::de::from_reader::<_, Provider>(b.to_bytes().as_ref()).ok())
        .map(|v| v.code);
    // Do not reflect arbitrary XML text from a remote provider.
    let p = provider.as_deref().unwrap_or("");
    let (code, message, retry) = match (s, p) {
        (
            _,
            "InvalidAccessKeyId"
            | "SignatureDoesNotMatch"
            | "ExpiredToken"
            | "InvalidToken"
            | "RequestTimeTooSkewed",
        )
        | (401, _) => (
            "E_INVALID_CREDENTIALS",
            "S3 身份验证失败，请核对凭据、区域和时钟",
            false,
        ),
        (400, _) if !conditional => (
            "E_INVALID_ARGUMENT",
            "S3 服务拒绝请求，请检查对象键和参数",
            false,
        ),
        (403, _) => ("E_ACCESS_DENIED", "S3 拒绝访问", false),
        (404, "NoSuchBucket") => ("E_BUCKET_NOT_FOUND", "存储桶不存在", false),
        (404, _) => ("E_OBJECT_NOT_FOUND", "对象不存在", false),
        (409, _) => ("E_TARGET_CONFLICT", "并发写入冲突，请核实目标", false),
        (412, _) => ("E_TARGET_CONFLICT", "目标已存在", false),
        (400 | 405 | 501, _) if conditional => (
            "E_UNSUPPORTED_CAPABILITY",
            "服务未接受条件写入，已停止",
            false,
        ),
        (429, _) | (_, "SlowDown" | "Throttling" | "ThrottlingException") => {
            ("E_THROTTLED", "S3 服务限流", true)
        }
        (408 | 504, _) => ("E_TIMEOUT", "S3 请求超时", true),
        (500 | 502 | 503, _) => ("E_NETWORK", "S3 服务暂不可用", true),
        (300..=399, _) => ("E_INVALID_CONFIG", "S3 请求被重定向，已拒绝转发凭据", false),
        _ => ("E_NETWORK", "S3 请求失败", false),
    };
    let mut e = Error::new(code, message);
    e.retryable = retry;
    e.http_status = Some(s);
    if matches!(
        p,
        "AccessDenied"
            | "NoSuchBucket"
            | "NoSuchKey"
            | "SlowDown"
            | "Throttling"
            | "ThrottlingException"
            | "PreconditionFailed"
            | "ConditionalRequestConflict"
            | "InvalidArgument"
            | "InvalidRequest"
            | "NotImplemented"
            | "InvalidAccessKeyId"
            | "SignatureDoesNotMatch"
            | "ExpiredToken"
            | "InvalidToken"
            | "RequestTimeTooSkewed"
            | "InternalError"
            | "ServiceUnavailable"
            | "RequestTimeout"
            | "PermanentRedirect"
            | "MethodNotAllowed"
            | "NotFound"
            | "BadDigest"
    ) {
        e.provider_code = provider;
    }
    e
}

fn address(url: &str, bucket: &str, path_style: bool) -> Result<(String, bool)> {
    let endpoint = parse_endpoint(url)?;
    let host = endpoint.host().unwrap();
    let local = host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    let plain = endpoint.scheme_str() == Some("http");

    if (plain && !local)
        || bucket.is_empty()
        || bucket.len() > 63
        || bucket == "."
        || bucket == ".."
        || !bucket
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
    {
        return Err(config_error());
    }
    let origin = if path_style || local || endpoint.port_u16() == Some(9000) {
        format!(
            "{}://{}/{bucket}/",
            endpoint.scheme_str().unwrap(),
            endpoint.authority().unwrap()
        )
    } else {
        format!("https://{bucket}.{}/", endpoint.authority().unwrap())
    };
    Ok((origin, plain))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_addressing_and_literal_key() {
        let url = "https://s3.example.org:9443";
        assert_eq!(
            address(url, "assets", false).unwrap().0,
            "https://assets.s3.example.org:9443/"
        );
        assert_eq!(
            address(url, "assets", true).unwrap().0,
            "https://s3.example.org:9443/assets/"
        );
        assert_eq!(
            address("http://127.0.0.1:9000", "assets", false).unwrap().0,
            "http://127.0.0.1:9000/assets/"
        );
        assert_eq!(
            super::super::object_path("a// +?&%中"),
            "a//%20%2B%3F%26%25%E4%B8%AD"
        );
    }
    #[test]
    fn no_implicit_downgrade_or_userinfo() {
        for url in [
            "http://nonlocal.example",
            "http://localhost.example",
            "https://a@host",
            "https://host/a",
            "https://host?secret",
            "file:///",
        ] {
            assert!(address(url, "assets", true).is_err());
        }
    }
}
