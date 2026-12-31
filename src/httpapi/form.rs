use super::{Failure, Result};
use axum::http::{Request, header};
use futures_util::StreamExt;
use http_body_util::{BodyExt, LengthLimitError, Limited};
use hyper::body::Incoming;
use std::{collections::HashMap, path::PathBuf, str::FromStr};
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;

const OPS: &[(&str, &[&str])] = &[
    ("health", &[]),
    ("compress", &["quality"]),
    (
        "resize",
        &["width", "height", "percent", "mode", "anchor", "filter"],
    ),
    ("crop", &["anchor", "width", "height"]),
    ("rotate", &["angle"]),
    (
        "convert",
        &["to", "quality", "lossless", "background", "frame"],
    ),
    (
        "grayscale",
        &[
            "levels",
            "dither",
            "background",
            "to",
            "quality",
            "lossless",
        ],
    ),
    (
        "watermark",
        &[
            "text",
            "mode",
            "color",
            "space",
            "angle",
            "opacity",
            "font-size",
            "position",
            "margin",
            "scale",
        ],
    ),
    (
        "inspect",
        &[
            "detail",
            "no-detail",
            "no-hash",
            "strict",
            "full-decode",
            "frames",
        ],
    ),
    (
        "barcode/generate",
        &[
            "symbology",
            "data",
            "error-correction",
            "module-size",
            "border",
            "module-width",
            "module-height",
            "no-draw-text",
        ],
    ),
    ("barcode/decode", &["symbology"]),
];
pub(super) fn route(path: &str) -> Option<&'static str> {
    let suffix = path.strip_prefix("/api/v1/")?;
    OPS.iter()
        .find(|(name, _)| *name == suffix)
        .map(|(name, _)| *name)
}

pub(super) struct Upload {
    pub path: PathBuf,
    pub original: String,
    pub size: u64,
}
#[derive(Default)]
pub(super) struct Form {
    pub values: HashMap<String, String>,
    pub files: HashMap<String, Upload>,
}
impl Form {
    pub fn value<'a>(&'a self, field: &str, default: &'a str) -> &'a str {
        self.values.get(field).map_or(default, String::as_str)
    }
    pub fn parse<T: FromStr>(&self, field: &str) -> Result<Option<T>> {
        self.values
            .get(field)
            .map(|s| s.parse().map_err(|_| Failure::Invalid))
            .transpose()
    }
    pub fn boolean(&self, field: &str, default: bool) -> Result<bool> {
        match self.values.get(field).map(String::as_str) {
            None => Ok(default),
            Some("1" | "t" | "T" | "true" | "TRUE" | "True") => Ok(true),
            Some("0" | "f" | "F" | "false" | "FALSE" | "False") => Ok(false),
            _ => Err(Failure::Invalid),
        }
    }
}

fn sanitize(raw: &str) -> String {
    let name=raw.rsplit(['/', '\\']).next().unwrap_or_default()
        .trim().trim_start_matches('.').chars()
        .filter(|c| !c.is_control() && !matches!(c,'"'|':'|'<'|'>'|'?'|'*'|'|'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(180).collect::<String>();
    if name.is_empty() {
        "input.bin".into()
    } else {
        name
    }
}

impl From<multer::Error> for Failure {
    fn from(e: multer::Error) -> Self {
        match e {
            multer::Error::StreamReadFailed(e) if e.is::<LengthLimitError>() => Self::Upload,
            _ => Self::Invalid,
        }
    }
}

pub(super) async fn parse(
    op: &str,
    request: Request<Incoming>,
    dir: &TempDir,
    limit: usize,
) -> Result<Form> {
    let (parts, body) = request.into_parts();
    if parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|n| n.to_str().ok()?.parse::<u64>().ok())
        .is_some_and(|n| n > limit as u64)
    {
        return Err(Failure::Upload);
    }
    let mut types = parts.headers.get_all(header::CONTENT_TYPE).iter();
    let mime = types
        .next()
        .and_then(|v| v.to_str().ok())
        .ok_or(Failure::Invalid)?;
    let boundary = multer::parse_boundary(mime)?;
    if types.next().is_some() || boundary.is_empty() || boundary.len() > 70 {
        return Err(Failure::Invalid);
    }
    let mut stream = Limited::new(body, limit).into_data_stream();
    let mut multipart = multer::Multipart::new(&mut stream, boundary);
    let mut form = Form::default();
    let (_, scalars) = OPS
        .iter()
        .find(|(name, _)| *name == op)
        .ok_or(Failure::NotFound)?;
    while let Some(mut field) = multipart.next_field().await? {
        let name = field.name().ok_or(Failure::Invalid)?.to_owned();
        if form.values.contains_key(&name)
            || form.files.contains_key(&name)
            || field
                .headers()
                .get_all(header::CONTENT_DISPOSITION)
                .iter()
                .count()
                != 1
        {
            return Err(Failure::Invalid);
        }
        let file = (name == "input" && op != "barcode/generate")
            || (op == "watermark" && matches!(name.as_str(), "image" | "font"));
        if file {
            let original = sanitize(
                field
                    .file_name()
                    .filter(|s| !s.is_empty())
                    .ok_or(Failure::Invalid)?,
            );
            let path = dir.path().join(&name);
            let mut upload = tokio::fs::OpenOptions::new();
            #[cfg(unix)]
            upload.mode(0o600);
            let mut writer = upload.write(true).create_new(true).open(&path).await?;
            let mut size = 0;
            while let Some(chunk) = field.chunk().await? {
                writer.write_all(&chunk).await?;
                size += chunk.len() as u64;
            }
            writer.flush().await?;
            form.files.insert(
                name,
                Upload {
                    path,
                    original,
                    size,
                },
            );
        } else {
            if field.file_name().is_some() || !scalars.contains(&name.as_str()) {
                return Err(Failure::Invalid);
            }
            let max = if name == "text" { 16384 } else { 4096 };
            let mut bytes = vec![];
            while let Some(chunk) = field.chunk().await? {
                if bytes.len() + chunk.len() > max {
                    return Err(Failure::Upload);
                }
                bytes.extend_from_slice(&chunk);
            }
            form.values.insert(
                name,
                String::from_utf8(bytes).map_err(|_| Failure::Invalid)?,
            );
        }
    }
    // Count the entire HTTP body, including epilogues following the MIME terminator.
    drop(multipart);
    while let Some(chunk) = stream.next().await {
        chunk.map_err(|e| {
            if e.is::<LengthLimitError>() {
                Failure::Upload
            } else {
                Failure::Invalid
            }
        })?;
    }
    if op != "barcode/generate" && !form.files.contains_key("input") {
        return Err(Failure::Missing);
    }
    Ok(form)
}
