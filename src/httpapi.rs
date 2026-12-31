//! HTTP v1 adapter. Uploads and transforms share one admission permit.
//! Each request owns a private directory. Paths never come from form values.
mod form;
mod operations;
#[cfg(test)]
mod tests;

use crate::{Cancel, Error};
use axum::{
    Json,
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    io::Write,
    net::SocketAddr,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tempfile::TempDir;
use tokio::{
    net::TcpListener,
    sync::{OwnedSemaphorePermit, Semaphore},
    task::JoinSet,
    time,
};
use tokio_util::io::ReaderStream;

pub struct Config {
    pub token: Option<String>,
    pub max_upload: usize,
    pub max_pixels: usize,
    pub max_dimension: usize,
    pub max_concurrent: usize,
    pub max_working: usize,
    pub timeout: Duration,
    pub quiet: bool,
}

impl Config {
    fn validate(&self, addr: SocketAddr) -> crate::Result<()> {
        if let Some(t) = &self.token {
            if t.is_empty() || !t.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(Error::argument(
                    "ITB_API_TOKEN 必须是无空白的可打印 ASCII 字符串",
                ));
            }
        } else if !addr.ip().is_loopback() {
            return Err(Error::argument("--no-auth 仅允许回环地址"));
        }
        if [
            self.max_pixels,
            self.max_dimension,
            self.max_upload,
            self.max_concurrent,
            self.max_working,
        ]
        .contains(&0)
            || self.max_concurrent > Semaphore::MAX_PERMITS
            || self.timeout.is_zero()
            || Instant::now().checked_add(self.timeout).is_none()
        {
            return Err(Error::argument(
                "HTTP 并发数、资源上限和超时必须在有效范围内",
            ));
        }
        Ok(())
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        let Some(token) = &self.token else {
            return true;
        };
        let mut values = headers.get_all(header::AUTHORIZATION).iter();
        let Some(value) = values
            .next()
            .and_then(|h| h.as_bytes().strip_prefix(b"Bearer "))
        else {
            return false;
        };
        values.next().is_none() && bool::from(value.ct_eq(token.as_bytes()))
    }
}

struct State {
    config: Config,
    slots: Arc<Semaphore>,
}

#[derive(Clone, Copy, Debug)]
enum Failure {
    Missing,
    Invalid,
    Unauthorized,
    Unsupported,
    Upload,
    Image,
    Busy,
    Timeout,
    NotFound,
    Method(&'static str),
    Internal,
}
type Result<T> = std::result::Result<T, Failure>;

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        if e.limit {
            return Self::Image;
        }
        match e.code {
            "E_CANCELLED" => Self::Timeout,
            "E_UNSUPPORTED_CAPABILITY" => Self::Unsupported,
            "E_INVALID_ARGUMENT" | "E_FILE_READ" | "E_QUALITY_TOO_LOW" => Self::Invalid,
            _ => Self::Internal,
        }
    }
}
impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self::Internal
    }
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            Self::Missing => (
                StatusCode::BAD_REQUEST,
                "missing_input",
                "input is required",
            ),
            Self::Invalid => (
                StatusCode::BAD_REQUEST,
                "invalid_argument",
                "invalid image or multipart parameters",
            ),
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "valid bearer token is required",
            ),
            Self::Unsupported => (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_format",
                "unsupported image format",
            ),
            Self::Upload => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                "request or field exceeds the upload limit",
            ),
            Self::Image => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "image_too_large",
                "image exceeds configured limits",
            ),
            Self::Busy => (
                StatusCode::TOO_MANY_REQUESTS,
                "busy",
                "too many image operations in progress",
            ),
            Self::Timeout => (
                StatusCode::GATEWAY_TIMEOUT,
                "timeout",
                "image operation timed out",
            ),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found", "route not found"),
            Self::Method(_) => (
                StatusCode::METHOD_NOT_ALLOWED,
                "method_not_allowed",
                "method is not allowed for this route",
            ),
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "internal server error",
            ),
        };
        let mut response = (
            status,
            Json(json!({"error":{"code":code,"message":message}})),
        )
            .into_response();
        match self {
            Self::Busy => {
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, "1".parse().unwrap());
            }
            Self::Unauthorized => {
                response
                    .headers_mut()
                    .insert(header::WWW_AUTHENTICATE, "Bearer".parse().unwrap());
            }
            Self::Method(name) => {
                response
                    .headers_mut()
                    .insert(header::ALLOW, name.parse().unwrap());
            }
            _ => {}
        }
        response
    }
}

struct Session {
    dir: TempDir,
    _permit: OwnedSemaphorePermit,
}

struct Signal(Arc<Cancel>);
impl Drop for Signal {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

enum Output {
    Json(Value),
    Download {
        file: std::fs::File,
        name: String,
        mime: &'static str,
        input_bytes: u64,
        operation: &'static str,
        symbology: Option<String>,
    },
}
impl Output {
    fn respond(self, session: Session) -> Result<Response> {
        let (file, name, mime, input_bytes, operation, symbology) = match self {
            Self::Json(v) => return Ok(Json(v).into_response()),
            Self::Download {
                file,
                name,
                mime,
                input_bytes,
                operation,
                symbology,
            } => (file, name, mime, input_bytes, operation, symbology),
        };
        let len = file.metadata()?.len();
        let disposition = if name.is_ascii() {
            format!("attachment; filename=\"{name}\"")
        } else {
            let ext = name.rsplit('.').next().unwrap();
            format!(
                "attachment; filename=\"download.{ext}\"; filename*=UTF-8''{}",
                utf8_percent_encode(&name, NON_ALPHANUMERIC)
            )
        };
        let mut response = Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, len)
            .header(header::CONTENT_DISPOSITION, disposition)
            .header("X-ITB-Input-Size", input_bytes)
            .header("X-ITB-Output-Size", len)
            .header("X-ITB-Operation", operation);
        if let Some(kind) = symbology {
            response = response.header("X-ITB-Barcode-Symbology", kind)
        }
        // Keep the permit and directory alive while streaming a download.
        let stream = ReaderStream::with_capacity(tokio::fs::File::from_std(file), 64 * 1024).map(
            move |part| {
                let _ = &session;
                part
            },
        );
        response
            .body(Body::from_stream(stream))
            .map_err(|_| Failure::Internal)
    }
}

async fn job(
    session: Session,
    task: impl FnOnce(&TempDir, &Cancel) -> Result<Output> + Send + 'static,
) -> Result<Response> {
    // Dropping this future signals cancellation. Only the actual worker can release its slot.
    let signal = Signal(Arc::new(Cancel::new(false)));
    let flag = signal.0.clone();
    let (output, session) = tokio::task::spawn_blocking(move || {
        crate::check(&flag)?;
        let output = crate::geometry::serial(|| task(&session.dir, &flag))?;
        crate::check(&flag)?;
        Ok::<_, Failure>((output, session))
    })
    .await
    .map_err(|_| Failure::Internal)??;
    output.respond(session)
}

async fn dispatch(state: Arc<State>, req: Request<Incoming>, op: &'static str) -> Result<Response> {
    if op == "health" {
        if req.method() != Method::GET {
            return Err(Failure::Method("GET"));
        }
        return Ok(Json(json!({"status":"ok"})).into_response());
    }
    if op.is_empty() {
        return Err(Failure::NotFound);
    }
    if req.method() != Method::POST {
        return Err(Failure::Method("POST"));
    }
    if !state.config.authorized(req.headers()) {
        return Err(Failure::Unauthorized);
    }
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| Failure::Busy)?;
    let deadline = time::Instant::now() + state.config.timeout;
    let response = time::timeout_at(deadline, async move {
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let session = Session {
            dir: builder.prefix("itb-api-").tempdir()?,
            _permit: permit,
        };
        let form = form::parse(op, req, &session.dir, state.config.max_upload).await?;
        job(session, move |dir, cancel| {
            operations::process(op, form, dir, &state.config, cancel)
        })
        .await
    })
    .await
    .map_err(|_| Failure::Timeout)??;
    if time::Instant::now() >= deadline {
        return Err(Failure::Timeout);
    }
    Ok(response)
}

async fn handle(
    state: Arc<State>,
    req: Request<Incoming>,
) -> std::result::Result<Response, Infallible> {
    let start = Instant::now();
    let op = form::route(req.uri().path()).unwrap_or("");
    let quiet = state.config.quiet;
    let response = dispatch(state, req, op).await.into_response();
    if !quiet {
        let _ = writeln!(
            std::io::stderr(),
            "http_request operation={} status={} duration_ms={}",
            op,
            response.status().as_u16(),
            start.elapsed().as_millis()
        );
    }
    Ok(response)
}

pub async fn serve(addr: &str, config: Config, cancel: &Cancel) -> crate::Result<()> {
    // Resolve exactly once. Never bind an unchecked address in development mode.
    let addr = tokio::net::lookup_host(addr)
        .await
        .map_err(|_| Error::argument("监听地址无效"))?
        .next()
        .ok_or_else(|| Error::argument("缺少监听地址"))?;
    config.validate(addr)?;
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| Error::new("E_INTERNAL", format!("无法监听 HTTP 地址：{e}")))?;
    if !config.quiet {
        let _ = writeln!(
            std::io::stderr(),
            "HTTP http://{}/api/v1/health",
            listener.local_addr()?
        );
    }
    let state = Arc::new(State {
        slots: Arc::new(Semaphore::new(config.max_concurrent)),
        config,
    });
    let mut tasks = JoinSet::new();
    let mut interval = time::interval(Duration::from_millis(50));
    let (shutdown, _) = tokio::sync::watch::channel(false);
    loop {
        tokio::select! {
            _ = interval.tick()=>if cancel.load(Ordering::Relaxed){break},
            _ = tasks.join_next(), if !tasks.is_empty()=>{},
            conn=listener.accept()=>{
                let (stream,_)=conn?;
                let st=state.clone();
                let mut closed=shutdown.subscribe();
                tasks.spawn(async move{
                    let mut builder=http1::Builder::new();
                    builder.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
                    let conn=builder.serve_connection(TokioIo::new(stream),service_fn(move |req| handle(st.clone(),req)));
                    tokio::pin!(conn);
                    tokio::select! {
                        _=&mut conn=>{},
                        _=closed.changed()=>{conn.as_mut().graceful_shutdown();let _=conn.await;}
                    }
                });
            }
        }
    }
    drop(listener);
    let _ = shutdown.send(true);
    let _ = time::timeout(Duration::from_secs(10), async {
        while tasks.join_next().await.is_some() {}
    })
    .await;
    Ok(())
}
