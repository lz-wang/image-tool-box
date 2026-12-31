//! Translate only the v1 wire fields. Size and transform decisions use the image domains.
use super::{
    Config, Failure, Output, Result,
    form::{Form, Upload},
};
use crate::{
    Cancel, Error, animation, barcode, geometry, image, inspect, sequence, watermark,
    write::{self, Operation},
};
use std::{fs::File, io::Read, path::Path};
use tempfile::TempDir;

impl Config {
    fn dimensions(&self, (w, h): (usize, usize)) -> Result<usize> {
        if w == 0 || h == 0 {
            return Err(Failure::Invalid);
        }
        if w > self.max_dimension.min(16384)
            || h > self.max_dimension.min(16384)
            || w * h > self.max_pixels.min(50_000_000)
        {
            return Err(Failure::Image);
        }
        Ok(w * h)
    }

    fn working(&self, bytes: usize) -> Result<()> {
        if bytes > self.max_working {
            Err(Failure::Image)
        } else {
            Ok(())
        }
    }
}

struct Source {
    kind: &'static str,
    animated: bool,
    width: usize,
    height: usize,
}

fn probe(upload: &Upload, cfg: &Config) -> Result<Source> {
    let mut f = File::open(&upload.path)?;
    let mut magic = [0u8; 24];
    let n = f.read(&mut magic)?;
    if n < 8 {
        return Err(Failure::Unsupported);
    }
    if magic.starts_with(b"\x89PNG\r\n\x1a\n") && n == 24 {
        // A decoder can reject a very large IHDR before exposing its dimensions.
        cfg.dimensions((
            u32::from_be_bytes(magic[16..20].try_into().unwrap()) as usize,
            u32::from_be_bytes(magic[20..24].try_into().unwrap()) as usize,
        ))?;
    }
    let anim = sequence::detect(&mut f)?;
    let (kind, (width, height)) = if let Some(kind) = anim {
        (kind, sequence::header(&mut f)?)
    } else {
        let info = image::header(&mut f)?;
        (info.format.name(), info.size())
    };
    cfg.dimensions((width, height))?;
    Ok(Source {
        kind,
        animated: anim.is_some(),
        width,
        height,
    })
}

fn inspect_upload(f: &Form, input: &Upload, cfg: &Config, cancel: &Cancel) -> Result<Output> {
    let detail = f.boolean("detail", true)?;
    let full = f.boolean("full-decode", false)?;
    let frames = f.boolean("frames", false)?;
    let options = inspect::Options {
        no_detail: f.boolean("no-detail", false)? || !detail,
        no_hash: f.boolean("no-hash", false)?,
        strict: f.boolean("strict", false)?,
        full_decode: full,
        frames,
        ..Default::default()
    };
    let admission = |w, h| {
        let pixels = cfg
            .dimensions((w, h))
            .map_err(|_| Error::limit("图片尺寸超限"))?;
        if full || frames {
            cfg.working(pixels * 24)
                .map_err(|_| Error::limit("检查工作集超限"))?;
        }
        Ok(())
    };
    let mut report = inspect::inspect_bounded(
        &input.path,
        Path::new(&input.original),
        options,
        cancel,
        Some(&admission),
    )
    .map_err(|e| match Failure::from(e) {
        Failure::Unsupported => Failure::Invalid,
        other => other,
    })?;
    for key in ["path", "name"] {
        report["file"][key] = input.original.clone().into()
    }
    report["file"]["abs_path"] = "".into();
    // Reader diagnostics may contain private paths or input fragments.
    if report.get("error").is_some() {
        report["error"]["message"] = "invalid image data".into()
    }
    if report["image"]["full_decode_ok"] == false {
        report["warnings"] = serde_json::json!(["image decode failed"]);
    }
    Ok(Output::Json(report))
}

fn generate(form: &Form, dir: &TempDir, cfg: &Config, cancel: &Cancel) -> Result<Output> {
    let plan = barcode::plan(barcode::Options {
        symbology: form.value("symbology", ""),
        data: form.value("data", ""),
        error_correction: form.value("error-correction", "M"),
        module_size: form.parse("module-size")?.unwrap_or(10),
        border: form.parse("border")?.unwrap_or(4),
        module_width: form.parse("module-width")?.unwrap_or(2),
        module_height: form.parse("module-height")?.unwrap_or(80),
        draw_text: !form.boolean("no-draw-text", false)?,
    })?;
    cfg.dimensions(plan.size())?;
    cfg.working(plan.working_bytes)?;
    let path = dir.path().join("barcode.png");
    let report = plan.write(&path, false, cancel)?;
    Ok(Output::Download {
        file: File::open(path)?,
        name: "barcode.png".into(),
        mime: "image/png",
        input_bytes: 0,
        operation: "barcode.generate",
        symbology: report["symbology"].as_str().map(str::to_owned),
    })
}

fn mark(form: &Form, cfg: &Config, src: &Source) -> Result<watermark::Options> {
    let repeat = match form.value("mode", "position") {
        "position" => false,
        "repeat" => true,
        _ => return Err(Failure::Invalid),
    };
    let scale = form.parse("scale")?.unwrap_or(0.2);
    let mut bytes = src.width * src.height * 4;
    if let Some(logo) = form.files.get("image") {
        let info = probe(logo, cfg)?;
        if info.animated {
            return Err(Failure::Unsupported);
        }
        let size = watermark::logo_size(src.width.min(src.height), info.width, info.height, scale)?;
        bytes += 12 * (cfg.dimensions(size)? + info.width * info.height);
    }
    let font_bytes = form.files.get("font").map_or(0, |font| font.size as usize);
    cfg.working(bytes + font_bytes)?;
    Ok(watermark::Options {
        text: form.values.get("text").cloned(),
        font: form.files.get("font").map(|file| file.path.clone()),
        image: form.files.get("image").map(|file| file.path.clone()),
        color: form.values.get("color").cloned(),
        position: form.value("position", "bottom-right").to_owned(),
        repeat,
        opacity: form.parse("opacity")?.unwrap_or(0.5),
        margin: form.parse("margin")?.unwrap_or(0.04),
        font_size: form.parse("font-size")?.unwrap_or(0),
        angle: form.parse("angle")?.unwrap_or(30),
        space: form.parse("space")?.unwrap_or(0),
        scale,
        max_working_bytes: cfg.max_working - font_bytes,
    })
}

fn transform(
    op: &'static str,
    f: &Form,
    cfg: &Config,
    src: &Source,
) -> Result<(Operation, &'static str)> {
    Ok(match op {
        "compress" => (Operation::Compress, ""),
        "resize" => (
            Operation::Resize(geometry::Resize {
                width: f.parse("width")?,
                height: f.parse("height")?,
                scale: f.values.get("percent").cloned(),
                fit: f.value("mode", "fit").to_owned(),
                anchor: f.value("anchor", "center").to_owned(),
                filter: f.value("filter", "lanczos").to_owned(),
            }),
            "_resized",
        ),
        "crop" => (
            Operation::Crop(geometry::Crop {
                width: f.values.get("width").cloned(),
                height: f.values.get("height").cloned(),
                anchor: f.value("anchor", "").to_owned(),
            }),
            "_cropped",
        ),
        "rotate" => (
            Operation::Rotate(f.parse("angle")?.ok_or(Failure::Invalid)?),
            "_rotated",
        ),
        "convert" => (Operation::Convert, "_converted"),
        "grayscale" => (
            Operation::Grayscale {
                levels: f.parse("levels")?.unwrap_or(256),
                dither: f.value("dither", "none").to_owned(),
            },
            "_grayscale",
        ),
        "watermark" => (Operation::Watermark(mark(f, cfg, src)?), "_watermarked"),
        _ => return Err(Failure::NotFound),
    })
}

fn target(
    op: &str,
    f: &Form,
    input: &Upload,
    src: &Source,
) -> Result<(&'static str, &'static str)> {
    let requested = matches!(op, "grayscale" | "convert");
    let ext = if requested {
        let to = f.value("to", "");
        if op == "grayscale" && to.is_empty() {
            "png".to_owned()
        } else {
            let to = to.trim();
            to.strip_prefix('.').unwrap_or(to).to_ascii_lowercase()
        }
    } else {
        // Do not make a disguised upload select an encoder or its MIME type.
        let original = Path::new(&input.original)
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match (src.kind, original.as_str()) {
            ("jpeg", "jpg") | ("apng", "png") => original,
            _ => src.kind.to_owned(),
        }
    };
    Ok(match ext.as_str() {
        "jpg" if !requested => ("jpg", "image/jpeg"),
        "jpeg" | "jpg" => ("jpeg", "image/jpeg"),
        "png" => ("png", "image/png"),
        "webp" => ("webp", "image/webp"),
        "apng" => ("apng", "image/apng"),
        "gif" => ("gif", "image/gif"),
        _ if op == "convert" => return Err(Failure::Unsupported),
        _ => return Err(Failure::Invalid),
    })
}

pub(super) fn process(
    op: &'static str,
    f: Form,
    dir: &TempDir,
    cfg: &Config,
    cancel: &Cancel,
) -> Result<Output> {
    if op == "barcode/generate" {
        return generate(&f, dir, cfg, cancel);
    }
    let input = f.files.get("input").ok_or(Failure::Missing)?;
    if op == "inspect" {
        return inspect_upload(&f, input, cfg, cancel);
    }
    let src = probe(input, cfg)?;
    let (w, h) = (src.width, src.height);
    if op == "barcode/decode" {
        if src.animated {
            return Err(Failure::Unsupported);
        }
        cfg.working(barcode::decode_working_bytes(w, h))?;
        let kinds: Vec<_> = f
            .values
            .get("symbology")
            .into_iter()
            .flat_map(|v| v.split(',').map(str::trim))
            .collect();
        let mut report = barcode::decode(&input.path, &kinds, cancel)?;
        report["input"]["path"] = input.original.clone().into();
        return Ok(Output::Json(report));
    }
    let (operation, suffix) = transform(op, &f, cfg, &src)?;
    let pixels = cfg.dimensions(operation.size(w, h)?)?;
    let bytes = match &operation {
        Operation::Rotate(_) => 4 * (w * h + pixels),
        Operation::Grayscale { dither, .. } => {
            12 * pixels + if dither == "fs" { 16 * (w + 2) } else { 0 }
        }
        Operation::Resize(opt) => geometry::resize_working_bytes(w, h, opt)?,
        _ => 12 * (w * h).max(pixels),
    };
    cfg.working(if src.animated {
        bytes.max(24 * (w * h).max(pixels))
    } else {
        bytes
    })?;
    let (ext, mime) = target(op, &f, input, &src)?;
    let quality = f.parse::<u8>("quality")?.unwrap_or(match op {
        "compress" | "convert" => 80,
        "grayscale" => 90,
        _ => 100,
    });
    if !(1..=100).contains(&quality) {
        return Err(Failure::Invalid);
    }
    let lossless = f.boolean("lossless", false)?;
    let effort = (lossless && ext == "webp").then_some(quality);
    let background = if op == "grayscale" || ext == "jpeg" {
        f.value("background", "#fff")
    } else {
        "#fff"
    }
    .to_owned();
    let path = dir.path().join(format!("result.{ext}"));
    let file = if let Some(index) = f.parse("frame")? {
        if !src.animated || !matches!(ext, "jpeg" | "png" | "webp") {
            return Err(Failure::Invalid);
        }
        let edit = animation::Edit::Frame {
            selection: animation::Selection::Index(index),
            quality,
            lossless,
            effort,
            legacy: false,
            background,
        };
        animation::run(&input.path, &path, edit, false, cancel)?;
        File::open(&path)?
    } else {
        if src.animated && ext == "jpeg" || !src.animated && matches!(ext, "gif" | "apng") {
            return Err(Failure::Unsupported);
        }
        let options = write::Options {
            operation,
            quality,
            output: Some(path.clone()),
            replace: false,
            in_place: false,
            lossless,
            effort,
            legacy: false,
            background,
        };
        if src.animated {
            write::run(&input.path, options, cancel)?;
            File::open(&path)?
        } else {
            write::static_download(&input.path, options, cancel)?
        }
    };
    let original = Path::new(&input.original);
    // Preserve case only for a matching extension on same-format operations.
    let ext = original
        .extension()
        .and_then(|name| name.to_str())
        .filter(|name| !matches!(op, "convert" | "grayscale") && name.eq_ignore_ascii_case(ext))
        .unwrap_or(ext);
    let stem = original
        .file_stem()
        .and_then(|x| x.to_str())
        .unwrap_or("input");
    Ok(Output::Download {
        file,
        name: format!("{stem}{suffix}.{ext}"),
        mime,
        input_bytes: input.size,
        operation: op,
        symbology: None,
    })
}
