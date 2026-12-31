#![forbid(unsafe_code)]
//! Image operations, object storage and the HTTP v1 adapter.
pub mod animation;
pub mod barcode;
pub mod compare;
pub mod geometry;
pub mod httpapi;
mod jpeg;
mod pixels;
mod pngout;
mod sequence;
pub mod storage;
pub mod watermark;
mod webp;
pub mod write;
pub use image::Raster;
mod files;
mod image;
pub mod inspect;

use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
    pub http_status: Option<u16>,
    pub provider_code: Option<String>,
    pub(crate) limit: bool,
}

impl Error {
    pub fn new(code: &'static str, message: impl ToString) -> Self {
        Self {
            code,
            message: message.to_string(),
            retryable: false,
            http_status: None,
            provider_code: None,
            limit: false,
        }
    }
    pub fn argument(message: impl ToString) -> Self {
        Self::new("E_INVALID_ARGUMENT", message)
    }
    fn changed() -> Self {
        Self::new("E_SOURCE_CHANGED", "输入文件在处理期间发生变化，已放弃写入")
    }
    fn conflict(message: impl ToString) -> Self {
        Self::new("E_TARGET_CONFLICT", message)
    }
    fn read(message: impl ToString) -> Self {
        Self::new("E_FILE_READ", message)
    }
    fn limit(message: impl ToString) -> Self {
        let mut e = Self::unsupported(message);
        e.limit = true;
        e
    }
    fn unsupported(message: impl ToString) -> Self {
        Self::new("E_UNSUPPORTED_CAPABILITY", message)
    }
    fn write(err: io::Error) -> Self {
        match err.kind() {
            io::ErrorKind::AlreadyExists => {
                Self::conflict("目标已存在。请指定新路径，或显式使用 --if-exists replace")
            }
            io::ErrorKind::PermissionDenied => Self::new("E_ACCESS_DENIED", err),
            _ => Self::new("E_FILE_WRITE", err),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound => Self::new("E_FILE_NOT_FOUND", e),
            io::ErrorKind::PermissionDenied => Self::new("E_ACCESS_DENIED", e),
            _ => Self::read(e),
        }
    }
}

pub type Cancel = AtomicBool;
fn check(cancel: &Cancel) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::new("E_CANCELLED", "操作已取消"));
    }
    Ok(())
}
