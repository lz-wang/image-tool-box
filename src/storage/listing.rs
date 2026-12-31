use super::*;
use http_body_util::{BodyExt, Limited};
use percent_encoding::percent_decode_str;
use quick_xml::{Reader, events::Event};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
struct Page {
    #[serde(rename = "IsTruncated")]
    more: bool,
    #[serde(rename = "NextContinuationToken")]
    next: Option<String>,
    #[serde(rename = "EncodingType")]
    encoding: Option<String>,
    #[serde(rename = "KeyCount")]
    count: Option<usize>,
    #[serde(default, rename = "Contents")]
    entries: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "Key")]
    key: String,
    #[serde(rename = "Size")]
    size: u64,
    #[serde(rename = "ETag", default)]
    etag: String,
    #[serde(rename = "LastModified")]
    modified: String,
    #[serde(rename = "StorageClass", default)]
    storage: String,
}
fn bad() -> Error {
    Error::new(
        "E_INCOMPLETE_LIST",
        "列表响应无效或分页未前进，未输出部分结果",
    )
}
fn parse(bytes: &[u8]) -> Result<Page> {
    // Deserialize only after validating the root and the complete document.
    let mut r = Reader::from_reader(bytes);
    let mut depth = 0;
    let mut seen = false;
    loop {
        match r.read_event().map_err(|_| bad())? {
            Event::Empty(_) if depth == 0 => return Err(bad()),
            Event::Start(ref e) if depth == 0 => {
                if seen || e.local_name().as_ref() != b"ListBucketResult" {
                    return Err(bad());
                }
                seen = true;
                depth = 1;
            }
            Event::Start(_) => {
                depth += 1;
                if depth > 64 {
                    return Err(bad());
                }
            }
            Event::End(_) => depth -= 1,
            Event::DocType(_) => return Err(bad()),
            Event::Eof => break,
            Event::Text(t) if depth == 0 && !t.iter().all(u8::is_ascii_whitespace) => {
                return Err(bad());
            }
            Event::CData(_) | Event::GeneralRef(_) if depth == 0 => return Err(bad()),
            _ => (),
        }
    }
    if !seen || depth != 0 {
        return Err(bad());
    }
    quick_xml::de::from_reader(bytes).map_err(|_| bad())
}
impl Store<'_> {
    pub(super) async fn list(
        &mut self,
        prefix: &str,
        opts: &List,
        cancel: &Cancel,
    ) -> Result<Value> {
        if !(1..=1000).contains(&opts.page_size) {
            return Err(Error::argument("page-size 必须在 1–1000 之间"));
        }
        let mut token = opts.token.clone();
        let mut seen = HashSet::new();
        let mut objects = Vec::new();
        let mut pages = 0;
        loop {
            check(cancel)?;
            let quota = if opts.limit == 0 {
                opts.page_size
            } else {
                opts.page_size.min(opts.limit - objects.len())
            };
            let mut query = format!(
                "?list-type=2&encoding-type=url&prefix={}&max-keys={quota}",
                encode(prefix)
            );
            if let Some(t) = &token {
                if t.is_empty() || !seen.insert(t.clone()) {
                    return Err(bad());
                }
                query.push_str("&continuation-token=");
                query.push_str(&encode(t))
            }
            let resp = self
                .request(Method::GET, &query, &HeaderMap::new(), None)
                .await
                .map_err(|mut e| {
                    if pages > 0 {
                        e.code = "E_INCOMPLETE_LIST";
                        e.message = bad().message
                    } else if e.code == "E_OBJECT_NOT_FOUND" {
                        e.code = "E_BUCKET_NOT_FOUND";
                        e.message = "存储桶不存在".into()
                    }
                    e
                })?;
            if resp.status() != 200 {
                return Err(bad());
            }
            let data = Limited::new(resp.into_body(), 8 << 20)
                .collect()
                .await
                .map_err(|_| bad())?
                .to_bytes();
            let page = parse(&data)?;
            let n = page.entries.len();
            if n > quota
                || page.count.is_some_and(|c| c != n)
                || page.encoding.as_deref().is_some_and(|e| e != "url")
            {
                return Err(bad());
            }
            for item in page.entries {
                let key = if page.encoding.is_some() {
                    if item.key.split('%').skip(1).any(|part| {
                        part.len() < 2 || !part.as_bytes()[..2].iter().all(u8::is_ascii_hexdigit)
                    }) {
                        return Err(bad());
                    }
                    // Silo encodes a space as '+' and a literal plus as %2B.
                    percent_decode_str(&item.key.replace('+', " "))
                        .decode_utf8()
                        .map_err(|_| bad())?
                        .into_owned()
                } else {
                    item.key
                };
                if key.is_empty() || !key.starts_with(prefix) {
                    return Err(bad());
                }
                objects.push(json!({"key":key,"size":item.size,"etag":item.etag,"last_modified":item.modified,"storage_class":item.storage}));
            }
            pages += 1;
            token = if page.more {
                Some(
                    page.next
                        .filter(|t| !t.is_empty() && !seen.contains(t))
                        .ok_or_else(bad)?,
                )
            } else {
                None
            };
            if !opts.all || token.is_none() || opts.limit != 0 && objects.len() == opts.limit {
                break;
            }
        }
        let mut out = json!({"schema_version":"itb.s3.list.v2","bucket":self.cfg.bucket,"prefix":prefix,"complete":token.is_none(),"pages":pages,"count":objects.len(),"objects":objects});
        if let Some(t) = token {
            out["next_continuation_token"] = t.into()
        }
        Ok(out)
    }
}
