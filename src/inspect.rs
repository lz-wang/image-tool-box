use crate::{
    Cancel, Error, Result,
    files::{self, hex},
    image,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::{Read, Seek},
    path::Path,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Default)]
pub struct Options {
    pub strict: bool,
    pub full_decode: bool,
    pub frames: bool,
    pub no_detail: bool,
    pub no_hash: bool,
    pub hashes: Vec<String>,
}

fn hash(file: &File, selected: &[String], cancel: &Cancel) -> Result<Value> {
    let wants = |name: &str| selected.is_empty() || selected.iter().any(|s| s == name);
    let mut sha = wants("sha256").then(Sha256::new);
    let mut sha1 = wants("sha1").then(sha1::Sha1::new);
    let mut md5 = wants("md5").then(md5::Md5::new);
    let mut crc = wants("crc32").then(crc32fast::Hasher::new);
    files::stream(file, cancel, |buf| {
        if let Some(h) = &mut sha {
            h.update(buf)
        }
        if let Some(h) = &mut sha1 {
            h.update(buf)
        }
        if let Some(h) = &mut md5 {
            h.update(buf)
        }
        if let Some(h) = &mut crc {
            h.update(buf)
        }
        Ok(())
    })?;
    let mut hashes = json!({});
    if let Some(h) = sha {
        hashes["sha256"] = hex(&h.finalize()).into()
    }
    if let Some(h) = sha1 {
        hashes["sha1"] = hex(&h.finalize()).into()
    }
    if let Some(h) = md5 {
        hashes["md5"] = hex(&h.finalize()).into()
    }
    if let Some(h) = crc {
        hashes["crc32"] = format!("{:08x}", h.finalize()).into()
    }
    Ok(hashes)
}

#[cfg(unix)]
fn mode(m: &Metadata) -> String {
    use std::os::unix::fs::PermissionsExt;
    let bits = m.permissions().mode();
    let mut s = String::from("-");
    for (i, c) in "rwxrwxrwx".chars().enumerate() {
        s.push(if bits & (1 << (8 - i)) != 0 { c } else { '-' })
    }
    s
}
#[cfg(not(unix))]
fn mode(m: &Metadata) -> String {
    if m.permissions().readonly() {
        "-r--r--r--"
    } else {
        "-rw-rw-rw-"
    }
    .into()
}

fn gcd(mut x: usize, mut y: usize) -> usize {
    while y != 0 {
        (x, y) = (y, x % y)
    }
    x
}

pub fn inspect(path: &Path, opts: Options, cancel: &Cancel) -> Result<Value> {
    inspect_bounded(path, path, opts, cancel, None)
}

type Admission<'a> = Option<&'a dyn Fn(usize, usize) -> Result<()>>;
pub(crate) fn inspect_bounded(
    path: &Path,
    display_name: &Path,
    opts: Options,
    cancel: &Cancel,
    admit: Admission<'_>,
) -> Result<Value> {
    if opts.no_hash && !opts.hashes.is_empty()
        || opts
            .hashes
            .iter()
            .any(|h| !matches!(h.as_str(), "sha256" | "md5" | "crc32" | "sha1"))
    {
        return Err(Error::argument(
            "摘要参数无效。示例 itb inspect a.jpg --hash sha256",
        ));
    }
    let mut file = files::open(path)?;
    let identity = files::Identity::capture(&file)?;
    let meta = &identity.meta;
    let abs = std::path::absolute(path)?;
    let ext = display_name
        .extension()
        .map(|x| format!(".{}", x.to_string_lossy()))
        .unwrap_or_default();
    let mut buf = Vec::new();
    (&mut file).take(32).read_to_end(&mut buf)?;
    let magic = |len: usize| hex(&buf[..len.min(buf.len())]);
    let modified = OffsetDateTime::from(meta.modified()?)
        .format(&Rfc3339)
        .map_err(Error::read)?;
    let kind = if buf.starts_with(&[255, 216, 255]) {
        "jpeg"
    } else if buf.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if buf.starts_with(b"RIFF") && buf.get(8..12) == Some(b"WEBP") {
        "webp"
    } else if buf.starts_with(b"GIF87a") || buf.starts_with(b"GIF89a") {
        "gif"
    } else if buf.starts_with(b"BM") {
        "bmp"
    } else if buf.starts_with(b"II*\0") || buf.starts_with(b"MM\0*") {
        "tiff"
    } else if svg(&mut file, true, cancel)? {
        "svg"
    } else {
        ""
    };
    let mime = if kind.is_empty() {
        "application/octet-stream".to_owned()
    } else if kind == "svg" {
        "image/svg+xml".to_owned()
    } else {
        format!("image/{kind}")
    };
    let mut result = json!({"schema_version":"itb.inspect.v3",
        "file":{"path":path.to_string_lossy(),"abs_path":abs.to_string_lossy(),"name":path.file_name().unwrap_or_default().to_string_lossy(),
            "ext":ext,"size_bytes":meta.len(),"mode":mode(meta),"modified_at":modified,"mime_type":mime,"magic_hex":magic(4)},
        "content":content(kind,&ext)});
    let full = opts.full_decode || opts.frames;
    let status = if kind == "svg" {
        if full {
            result["warnings"] = json!(["SVG 仅检查 XML 结构，不支持像素解码"])
        }
        svg(&mut file, false, cancel).and_then(|ok| {
            if ok {
                Ok(())
            } else {
                Err(Error::read("SVG 结构无效"))
            }
        })
    } else if kind.is_empty() {
        Err(Error::unsupported("无法按文件头识别图片"))
    } else {
        inspect_raster(&mut file, kind, &ext, &opts, admit, &mut result, cancel)
    };
    if let Err(e) = status {
        if opts.strict || e.code == "E_CANCELLED" || (admit.is_some() && e.limit) {
            return Err(e);
        }
        if result.get("image").is_some() {
            result["image"]["full_decode_ok"] = false.into();
            result["warnings"] = json!([e.message]);
        } else {
            result["error"] = json!({"code":if kind=="svg"{"structure_invalid"}else{"decode_config_failed"},"message":e.message});
        }
    }
    if !opts.no_detail {
        result["detail"] = json!({"magic_bytes":magic(10),"header_bytes":magic(32),
            "extension_matches_format":result["content"]["extension_matches"]});
        if !kind.is_empty() {
            result["detail"]["detected_by"] =
                if kind == "svg" { "svg.parse" } else { "magic" }.into()
        }
    }
    if !opts.no_hash {
        result["hashes"] = hash(&file, &opts.hashes, cancel)?
    }
    identity.verify(path)?;
    Ok(result)
}

fn content(kind: &str, ext: &str) -> Value {
    let mut v = json!({"recognized":false,"decode_supported":false,"full_decode_supported":false,"extension_matches":false});
    if !kind.is_empty() {
        let canonical = if kind == "jpeg" {
            ".jpg".to_owned()
        } else {
            format!(".{kind}")
        };
        let matches = ext.eq_ignore_ascii_case(&canonical)
            || matches!(
                (kind, ext.to_ascii_lowercase().as_str()),
                ("jpeg", ".jpeg" | ".jfif" | ".jpe") | ("tiff", ".tif") | ("apng", ".png")
            );
        v = json!({"format":kind,"canonical_extension":canonical,
            "mime_type":if kind=="svg"{"image/svg+xml".into()}else{format!("image/{kind}")},
            "recognized":true,"decode_supported":kind!="svg","full_decode_supported":kind!="svg","extension_matches":matches});
    }
    v
}

fn config(kind: &str, w: usize, h: usize, color: &str, alpha: bool) -> Result<Value> {
    if w == 0 || h == 0 || w > 16384 || h > 16384 || w * h > 50_000_000 {
        return Err(Error::limit("图片尺寸超限"));
    }
    let g = gcd(w, h);
    Ok(
        json!({"format":kind,"width":w,"height":h,"aspect_ratio":format!("{}:{}",w/g,h/g),
        "megapixels":(w*h) as f64/1e6,"color_model":color,"has_alpha":alpha,"decode_config_ok":true,
        "animation_known":kind!="gif","animated":kind=="apng"}),
    )
}

fn inspect_raster(
    file: &mut File,
    kind: &str,
    ext: &str,
    opts: &Options,
    admit: Admission<'_>,
    result: &mut Value,
    cancel: &Cancel,
) -> Result<()> {
    use crate::sequence;
    let full = opts.frames || opts.full_decode;
    let check_size = |w, h| admit.map_or(Ok(()), |f| f(w, h));
    file.rewind()?;
    if matches!(kind, "bmp" | "tiff") {
        use ::image::{ImageDecoder, ImageFormat, ImageReader, Limits};
        let format = if kind == "bmp" {
            ImageFormat::Bmp
        } else {
            ImageFormat::Tiff
        };
        let mut reader = ImageReader::with_format(std::io::BufReader::new(file), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(256 << 20);
        reader.limits(limits);
        let decoder = reader.into_decoder().map_err(Error::read)?;
        let (w, h) = decoder.dimensions();
        check_size(w as usize, h as usize)?;
        let color = decoder.color_type();
        result["image"] = config(
            kind,
            w as usize,
            h as usize,
            &format!("{color:?}"),
            color.has_alpha(),
        )?;
        if full {
            crate::check(cancel)?;
            if decoder.total_bytes() > 256 << 20 {
                return Err(Error::limit("解码缓冲超过 256 MiB"));
            }
            let mut data = vec![0; decoder.total_bytes() as usize];
            decoder.read_image(&mut data).map_err(Error::read)?;
            crate::check(cancel)?;
        }
    } else if let Some(anim) = sequence::detect(file)? {
        result["content"] = content(anim, ext);
        let (w, h) = sequence::header(file)?;
        check_size(w, h)?;
        let (color, alpha) = match anim {
            "gif" => ("Indexed", false),
            "webp" => ("RGBA", true),
            _ => {
                file.rewind()?;
                let mut d = png::Decoder::new(std::io::BufReader::new(&mut *file));
                d.set_ignore_iccp_chunk(true);
                d.set_ignore_text_chunk(true);
                let reader = d.read_info().map_err(Error::read)?;
                let info = reader.info();
                let alpha = info.trns.is_some()
                    || matches!(
                        info.color_type,
                        png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
                    );
                (
                    match info.color_type {
                        png::ColorType::Grayscale => "Gray",
                        png::ColorType::GrayscaleAlpha => "Gray+Alpha",
                        png::ColorType::Rgb => "RGB",
                        png::ColorType::Rgba => "RGBA",
                        png::ColorType::Indexed => "Indexed",
                    },
                    alpha,
                )
            }
        };
        let mut im = config(anim, w, h, color, alpha)?;
        im["animated"] = (anim != "gif").into();
        result["image"] = im;
        if full {
            let s = sequence::decode(file, cancel)?;
            let im = &mut result["image"];
            let ms = s.duration() as f64 / 1e6;
            let n = s.frames.len();
            im["frame_count"] = n.into();
            im["animated"] = (s.kind != "gif" || n > 1).into();
            im["animation_known"] = true.into();
            im["canvas_width"] = s.w.into();
            im["canvas_height"] = s.h.into();
            im["loop_count"] = s.loops.into();
            im["duration_ms"] = ms.into();
            if ms > 0. {
                im["average_fps"] = (1000. * n as f64 / ms).into()
            }
            im["variable_frame_rate"] =
                s.frames.windows(2).any(|p| p[0].delay != p[1].delay).into();
            if opts.frames {
                im["frame_delays_ms"] = s
                    .frames
                    .iter()
                    .map(|f| Value::from(f.delay as f64 / 1e6))
                    .collect();
                im["frames"] = s
                    .frames
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        json!({
                            "index":i,"x":f.x,"y":f.y,"width":f.w,"height":f.h,
                            "blend":f.blend,"disposal":f.disposal,"delay_ms":f.delay as f64/1e6
                        })
                    })
                    .collect();
            }
        }
    } else {
        let info = image::header(file)?;
        check_size(info.w, info.h)?;
        result["image"] = config(info.format.name(), info.w, info.h, info.color, info.alpha)?;
        if full && info.format == image::Format::Webp {
            file.rewind()?;
            let mut alpha = info.alpha;
            crate::webp::read_strips(file, &info, cancel, |_, data, rgba| {
                if !alpha && rgba {
                    alpha = data.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
                }
                Ok(())
            })?;
            if !info.alpha && alpha {
                result["image"]["has_alpha"] = true.into();
                result["image"]["color_model"] = "RGBA".into();
            }
        } else if full {
            image::decode(file, &info, cancel)?;
        }
    }
    if full {
        result["image"]["full_decode_ok"] = true.into()
    }
    Ok(())
}

// Sniff only the first root. Once recognized, validate to EOF without
// following external resources, expanding DTD entities or rendering pixels.
fn svg(file: &mut File, sniff: bool, cancel: &Cancel) -> Result<bool> {
    use quick_xml::{Reader, events::Event};
    file.rewind()?;
    if !sniff && file.metadata()?.len() > 64 << 20 {
        return Err(Error::limit("SVG 超过 64 MiB"));
    }
    let mut reader = Reader::from_reader(std::io::BufReader::new(file.take(if sniff {
        65536
    } else {
        64 << 20
    })));
    reader.config_mut().check_comments = true;
    let mut buf = vec![];
    let mut depth = 0usize;
    let mut seen = false;
    loop {
        crate::check(cancel)?;
        buf.clear();
        let event = match reader.read_event_into(&mut buf) {
            Ok(e) => e,
            Err(_) if sniff => return Ok(false),
            Err(e) => return Err(Error::read(e)),
        };
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if depth == 0 {
                    if seen || e.local_name().as_ref() != b"svg" {
                        return Ok(false);
                    }
                    if sniff {
                        return Ok(true);
                    }
                    seen = true;
                }
                for a in e.attributes() {
                    a.map_err(Error::read)?
                        .decode_and_unescape_value(reader.decoder())
                        .map_err(Error::read)?;
                }
                if !empty {
                    depth += 1;
                }
                if depth > 4096 {
                    return Err(Error::limit("SVG 嵌套超过 4096 层"));
                }
            }
            Event::End(_) => {
                if depth == 0 {
                    return Ok(false);
                }
                depth -= 1;
            }
            Event::Text(t) => {
                if !t
                    .decode()
                    .is_ok_and(|text| depth > 0 || text.trim().is_empty())
                {
                    return Ok(false);
                }
            }
            Event::GeneralRef(r) => {
                if depth == 0
                    || (!matches!(&*r, b"lt" | b"gt" | b"amp" | b"quot" | b"apos")
                        && r.resolve_char_ref().map_err(Error::read)?.is_none())
                {
                    return Ok(false);
                }
            }
            Event::CData(_) if depth == 0 => return Ok(false),
            Event::DocType(_) | Event::Decl(_) if seen => return Ok(false),
            Event::Eof => return Ok(seen && depth == 0),
            _ => (),
        }
    }
}
