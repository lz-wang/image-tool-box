use super::*;
use crate::files::{self, Identity, Snapshot, Target};
use axum::http::{HeaderName, HeaderValue};
use http_body_util::BodyExt;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::Path,
};

const HASH: &str = "x-amz-meta-itb-sha256";

fn mime(data: &[u8], path: &Path) -> &'static str {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if data.starts_with(b"\xff\xd8\xff") {
        return "image/jpeg";
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return "image/webp";
    }
    if data.starts_with(b"BM") {
        return "image/bmp";
    }
    if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") {
        return "image/tiff";
    }
    if data.starts_with(b"%PDF-") {
        return "application/pdf";
    }
    if data.starts_with(b"PK\x03\x04") {
        return "application/zip";
    }
    if !data.iter().any(|&b| matches!(b,0..=8|11|14..=26|28..=31)) {
        let text = String::from_utf8_lossy(data);
        let s = text.trim_start_matches('\u{feff}').trim_start();
        if s.starts_with('<') {
            let mut r = quick_xml::Reader::from_str(s);
            loop {
                match r.read_event() {
                    Ok(quick_xml::events::Event::Start(e) | quick_xml::events::Event::Empty(e)) => {
                        if e.local_name().as_ref() == b"svg" {
                            return "image/svg+xml";
                        }
                        break;
                    }
                    Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                    _ => (),
                }
            }
            if s.starts_with("<?xml") {
                return "text/xml; charset=utf-8";
            }
            if [
                "<!doctype html",
                "<html",
                "<head",
                "<body",
                "<script",
                "<title",
                "<div",
                "<!--",
                "<iframe",
                "<p>",
                "<h1",
                "<style",
                "<table",
            ]
            .iter()
            .any(|p| s.to_ascii_lowercase().starts_with(p))
            {
                return "text/html; charset=utf-8";
            }
        }
        if s.starts_with(['{', '['])
            && (serde_json::from_str::<Value>(s).is_ok()
                || data.len() >= 512 && s[1..].trim_start().starts_with(['"', '}', ']', '{']))
        {
            return "application/json";
        }
        return "text/plain; charset=utf-8";
    }
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpeg" | "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "txt" => "text/plain",
        "html" => "text/html",
        "css" => "text/css",
        "js" => "application/javascript",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}
fn add(map: &mut HeaderMap, k: &str, v: &str) -> Result<()> {
    let invalid = || Error::argument("对象头或元数据格式无效，请使用可打印 ASCII");
    if v.trim() != v || !v.bytes().all(|b| (32..127).contains(&b)) {
        return Err(invalid());
    }
    let key = HeaderName::from_bytes(k.as_bytes()).map_err(|_| invalid())?;
    if map
        .insert(key, HeaderValue::from_str(v).map_err(|_| invalid())?)
        .is_some()
    {
        return Err(Error::argument("对象元数据键重复或被保留"));
    }
    Ok(())
}
fn headers(o: &Put, snap: &Snapshot) -> Result<HeaderMap> {
    let mut h = HeaderMap::new();
    add(&mut h, HASH, &snap.sha256)?;
    let mut data = [0; 512];
    let n = (&snap.file).read(&mut data)?;
    let kind = o
        .content_type
        .as_deref()
        .unwrap_or_else(|| mime(&data[..n], &o.file));
    if kind.is_empty() {
        return Err(Error::argument("内容类型不能为空"));
    }
    add(&mut h, "content-type", kind)?;
    for (k, val) in [
        ("content-disposition", &o.disposition),
        ("content-encoding", &o.encoding),
        ("cache-control", &o.cache_control),
    ] {
        if let Some(v) = val {
            add(&mut h, k, v)?
        }
    }
    for item in &o.metadata {
        let (k, v) = item
            .split_once('=')
            .ok_or_else(|| Error::argument("元数据格式应为 KEY=VALUE"))?;
        if k.trim().is_empty() {
            return Err(Error::argument("元数据键不能为空"));
        }
        add(&mut h, &format!("x-amz-meta-{}", k.trim()), v)?
    }
    Ok(h)
}
fn conflict() -> Error {
    Error::conflict("对象或本地文件与预期不符")
}
fn checksum() -> Error {
    Error::new(
        "E_CHECKSUM_MISMATCH",
        "内容的 SHA-256 与预期不一致或缺少有效摘要",
    )
}
fn matching(expected: &HeaderMap, remote: &HeaderMap, len: u64) -> bool {
    size(remote).ok() == Some(len) && expected.iter().all(|(key, v)| remote.get(key) == Some(v))
}
fn sha_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
impl Store<'_> {
    pub(super) async fn put(&mut self, key: &str, o: &Put, cancel: &Cancel) -> Result<Value> {
        if (o.skip_matching || o.skip_unchanged)
            && (o.policy != Policy::Replace || o.skip_matching && o.skip_unchanged)
        {
            return Err(Error::argument("两项跳过优化互斥且仅可用于 replace"));
        }
        let snap = Snapshot::capture_checked(&o.file, cancel, || self.check_deadline())?;
        let len = snap.source.meta.len();
        let expected = headers(o, &snap)?;
        let result = |status: &str, reason: &str| {
            let mut v = json!({"schema_version":"itb.s3.upload.v2","status":status,"skipped":status!="uploaded","key":key,"size":len,"sha256":snap.sha256});
            if !reason.is_empty() {
                v["reason"] = reason.into()
            }
            v
        };
        let existing = |remote: &HeaderMap| -> Result<Value> {
            match o.policy {
                Policy::Skip => Ok(result("skipped", "object already exists")),
                Policy::Verify if matching(&expected, remote, len) => Ok(result(
                    "reused",
                    "object already exists with the expected state",
                )),
                _ => Err(Error::conflict("目标对象已存在或状态不匹配")),
            }
        };
        let conditional = o.policy != Policy::Replace;
        // HEAD also avoids writing to an existing key on a nonconforming server.
        // It cannot make a race atomic. Keep If-None-Match on every attempt.
        if conditional || o.skip_matching || o.skip_unchanged {
            match self.head(key).await {
                Ok(h) if conditional => return existing(&h),
                Ok(h) if o.skip_matching && matching(&expected, &h, len) => {
                    return Ok(result(
                        "reused",
                        "remote object state matches (sha256/size/content-type/headers)",
                    ));
                }
                Ok(h) if o.skip_unchanged && header(&h, HASH) == Some(&snap.sha256) => {
                    return Ok(result("skipped", "content unchanged (itb-sha256 match)"));
                }
                Ok(_) => (),
                Err(e) if e.code == "E_OBJECT_NOT_FOUND" => (),
                Err(e) => return Err(e),
            }
        }
        let mut h = expected.clone();
        if conditional {
            add(&mut h, "if-none-match", "*")?
        }
        check(cancel)?;
        match self
            .request(Method::PUT, &object_path(key), &h, Some(&snap))
            .await
        {
            Ok(r) if r.status() == 200 => (),
            Ok(_) => return Err(Error::new("E_NETWORK", "PUT 返回状态异常，请核实目标")),
            Err(e)
                if e.http_status == Some(412) && conditional && e.code == "E_TARGET_CONFLICT" =>
            {
                if o.policy == Policy::Skip {
                    return Ok(result("skipped", "object already exists"));
                }
                if o.policy == Policy::Verify {
                    return existing(&self.head(key).await?);
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        }
        if o.verify
            && !matching(
                &expected,
                &self.head(key).await.map_err(|mut e| {
                    e.message = "PUT 成功，但 HEAD 校验失败，请核对远端对象".to_owned();
                    e.retryable = false;
                    e
                })?,
                len,
            )
        {
            return Err(Error::conflict(
                "已写入，但 HEAD 结果与预期不符，请核对远端对象",
            ));
        }
        Ok(result("uploaded", ""))
    }
    pub(super) async fn get(&mut self, key: &str, o: &Get, cancel: &Cancel) -> Result<Value> {
        if o.policy == Policy::Skip
            || o.sha256.as_deref().is_some_and(|s| !sha_ok(s))
            || o.content_type
                .as_deref()
                .is_some_and(|s| base_mime(s).is_empty())
        {
            return Err(Error::argument("下载策略、摘要或内容类型无效"));
        }
        let report = |status: &str, len: u64, sha: String, mime: Option<&str>| {
            let mut v = json!({"schema_version":"itb.s3.download.v2","key":key,"output_path":o.output.to_string_lossy(),"status":status,"size":len,"sha256":sha});
            if let Some(kind) = mime {
                v["content_type"] = kind.into()
            }
            v
        };
        if o.policy == Policy::Verify && o.output.try_exists()? {
            if !o.output.symlink_metadata()?.is_file() {
                return Err(conflict());
            }
            let file = files::open(&o.output)?;
            let id = Identity::capture(&file)?;
            let len = id.meta.len();
            if o.size.is_some_and(|n| n != len) {
                return Err(conflict());
            }
            let mut want = o.sha256.as_deref();
            let mut kind = None;
            let head;
            if o.verify || o.content_type.is_some() {
                head = self.head(key).await?;
                if size(&head)? != len {
                    return Err(conflict());
                }
                want = expectations(o, &head)?;
                kind = header(&head, "content-type");
            }
            let want =
                want.ok_or_else(|| Error::unsupported("复用本地文件需要 --verify 或可信摘要"))?;
            let mut hash = Sha256::new();
            files::stream(&file, cancel, |chunk| {
                self.check_deadline()?;
                hash.update(chunk);
                Ok(())
            })?;
            let sha = files::hex(&hash.finalize());
            id.verify(&o.output)?;
            if !want.eq_ignore_ascii_case(&sha) {
                return Err(conflict());
            }
            return Ok(report("reused", len, sha, kind));
        }
        let target = Target::new_output(&o.output, o.policy == Policy::Replace)?;
        for attempt in 1..=self.cfg.max_attempts {
            let mut tmp = target.stage()?;
            match self.fetch(key, o, tmp.as_file_mut(), cancel).await {
                Ok((len, sha, kind)) => {
                    self.check_deadline()?;
                    target.commit(tmp, cancel)?;
                    return Ok(report("downloaded", len, sha, kind.as_deref()));
                }
                Err(e) if e.retryable && attempt < self.cfg.max_attempts => {
                    transport::backoff(attempt).await
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }
    async fn fetch(
        &mut self,
        key: &str,
        o: &Get,
        file: &mut std::fs::File,
        cancel: &Cancel,
    ) -> Result<(u64, String, Option<String>)> {
        let r = self
            .send(Method::GET, &object_path(key), &HeaderMap::new(), None)
            .await?;
        if r.status() != 200 {
            return Err(transport::provider_error(r, false).await);
        }
        let (parts, mut body) = r.into_parts();
        let declared = size(&parts.headers)?;
        let want = expectations(o, &parts.headers)?;
        let mut hash = Sha256::new();
        let mut actual = 0;
        while let Some(frame) = body.frame().await {
            check(cancel)?;
            self.check_deadline()?;
            let frame = frame.map_err(|_| transport::network())?;
            if let Some(chunk) = frame.data_ref() {
                actual += chunk.len() as u64;
                if actual > declared {
                    return Err(conflict());
                }
                file.write_all(chunk).map_err(Error::write)?;
                hash.update(chunk);
            }
        }
        if actual != declared {
            return Err(conflict());
        }
        let sha = files::hex(&hash.finalize());
        if want.is_some_and(|s| !s.eq_ignore_ascii_case(&sha)) {
            return Err(checksum());
        }
        Ok((
            actual,
            sha,
            header(&parts.headers, "content-type").map(String::from),
        ))
    }
}
fn base_mime(s: &str) -> &str {
    s.split(';').next().unwrap_or_default().trim()
}
fn expectations<'a>(o: &'a Get, h: &'a HeaderMap) -> Result<Option<&'a str>> {
    if o.size.is_some_and(|n| size(h).ok() != Some(n))
        || o.content_type.as_deref().is_some_and(|s| {
            !base_mime(s).eq_ignore_ascii_case(base_mime(header(h, "content-type").unwrap_or("")))
        })
    {
        return Err(conflict());
    }
    let expected = o.sha256.as_deref();
    let remote = header(h, HASH);
    if let (Some(a), Some(b)) = (expected, remote)
        && !a.eq_ignore_ascii_case(b)
    {
        return Err(checksum());
    }
    if o.verify {
        return remote.filter(|s| sha_ok(s)).map(Some).ok_or_else(checksum);
    }
    Ok(expected)
}
