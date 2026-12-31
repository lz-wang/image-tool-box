use crate::{
    Cancel, Error, Result, check,
    files::{Snapshot, Target, hex, stream},
    geometry,
    image::{self, Format, Raster},
    jpeg, pixels, pngout, watermark, webp,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Seek,
    path::{Path, PathBuf},
    time::Instant,
};

pub enum Operation {
    Compress,
    Resize(geometry::Resize),
    Crop(geometry::Crop),
    Rotate(f64),
    Convert,
    Grayscale { levels: usize, dither: String },
    Watermark(watermark::Options),
}
impl Operation {
    fn name(&self) -> &'static str {
        match self {
            Self::Compress => "compress",
            Self::Resize(_) => "resize",
            Self::Crop(_) => "crop",
            Self::Rotate(_) => "rotate",
            Self::Convert => "convert",
            Self::Grayscale { .. } => "grayscale",
            Self::Watermark(_) => "watermark",
        }
    }
    fn suffix(&self) -> Result<&'static str> {
        Ok(match self {
            Self::Compress => "_compressed",
            Self::Resize(_) => "_resized",
            Self::Crop(_) => "_cropped",
            Self::Rotate(_) => "_rotated",
            Self::Convert => return Err(Error::argument("convert 需要用 -o 指定目标及扩展名")),
            Self::Grayscale { .. } => "_grayscale",
            Self::Watermark(_) => "_watermarked",
        })
    }
    pub(crate) fn size(&self, w: usize, h: usize) -> Result<(usize, usize)> {
        match self {
            Self::Resize(opt) => geometry::resize_size(w, h, opt),
            Self::Crop(opt) => geometry::crop_size(w, h, opt),
            Self::Rotate(a) => geometry::rotate_size(w, h, *a),
            _ => Ok((w, h)),
        }
    }
    fn transform(
        &self,
        mut im: Raster,
        bg: [u8; 4],
        plan: &Target<'_>,
        cancel: &Cancel,
    ) -> Result<Raster> {
        match self {
            Self::Resize(o) => geometry::resize(im, o, cancel),
            Self::Crop(o) => geometry::crop(im, o, cancel),
            Self::Rotate(a) => geometry::rotate(im, *a, cancel),
            Self::Watermark(o) => watermark::apply(im, o, plan, cancel),
            Self::Grayscale { levels, dither } => {
                pixels::grayscale(&mut im, *levels, dither, bg, cancel)?;
                Ok(im)
            }
            _ => Ok(im),
        }
    }
}

pub struct Options {
    pub operation: Operation,
    pub quality: u8,
    pub output: Option<PathBuf>,
    pub in_place: bool,
    pub replace: bool,
    pub lossless: bool,
    pub effort: Option<u8>,
    pub legacy: bool,
    pub background: String,
}

pub(crate) fn extension(path: &Path) -> Result<Format> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    [Format::Png, Format::Jpeg, Format::Webp]
        .into_iter()
        .find(|f| f.matches(&format!(".{ext}")))
        .ok_or_else(|| Error::argument("目标扩展名须为 .jpg、.jpeg、.png 或 .webp"))
}

impl Options {
    pub fn destination(&self, input: &Path) -> Result<PathBuf> {
        if self.in_place {
            if !matches!(self.operation, Operation::Compress)
                || self.replace
                || self.output.is_some()
            {
                return Err(Error::argument("只有 compress 支持单独指定 --in-place"));
            }
            return Ok(input.to_owned());
        }
        if let Some(path) = &self.output {
            return Ok(path.clone());
        }
        let mut name = input
            .file_stem()
            .ok_or_else(|| Error::argument("缺少输入文件名"))?
            .to_owned();
        name.push(self.operation.suffix()?);
        name.push(".");
        if matches!(self.operation, Operation::Grayscale { .. }) {
            name.push("png");
        } else {
            name.push(
                input
                    .extension()
                    .ok_or_else(|| Error::argument("无扩展名的输入需要指定 -o"))?,
            );
        }
        Ok(input.with_file_name(name))
    }

    fn validate(&self, src: Format, dst: Format) -> Result<[u8; 4]> {
        if !(1..=100).contains(&self.quality)
            || self.effort.is_some_and(|q| !(1..=100).contains(&q))
        {
            return Err(Error::argument("质量和无损编码工作量范围为 1–100"));
        }
        if matches!(self.operation, Operation::Compress) && (src != dst || src == Format::Webp) {
            return Err(Error::unsupported(
                "静图压缩仅支持同格式 JPEG 或 PNG。请用 convert 转码 WebP",
            ));
        }
        if self.lossless && dst == Format::Jpeg {
            return Err(Error::argument("JPEG 不支持 --lossless"));
        }
        if self.effort.is_some() && (dst != Format::Webp || !self.lossless) {
            return Err(Error::argument("--effort 仅适用于无损 WebP"));
        }
        if self.legacy && dst != Format::Webp {
            return Err(Error::argument("--legacy-compatible 只适用于 WebP 输出"));
        }
        pixels::opaque(&self.background)
    }
}

struct Rendered {
    stage: tempfile::NamedTempFile,
    src: Format,
    format: Format,
    size: (usize, usize),
    encoder: &'static str,
}

fn render_static(
    source: &mut File,
    dst: &Path,
    opts: &Options,
    plan: &Target<'_>,
    cancel: &Cancel,
) -> Result<Rendered> {
    let info = image::header(source)?;
    let format = if opts.in_place {
        info.format
    } else {
        extension(dst)?
    };
    let bg = opts.validate(info.format, format)?;
    let (iw, ih) = info.size();
    let (w, h) = opts.operation.size(iw, ih)?;
    let compress = matches!(opts.operation, Operation::Compress);
    let effort = opts.effort.unwrap_or(80);
    let q = opts.quality;
    let mut expected = None;
    let mut deep = None;
    let mut stage = plan.stage()?;
    let output = stage.as_file_mut();
    let encoder = if matches!(opts.operation, Operation::Convert)
        && info.depth == 16
        && format == Format::Png
    {
        deep = Some(pngout::deep(source, Some(output), cancel)?);
        "png"
    } else if compress && format == Format::Jpeg {
        jpeg::transcode(source, &info, q, output, cancel)?;
        "zenjpeg"
    } else {
        let raster =
            image::decode_for_write(source, &info, compress && format == Format::Png, cancel)?;
        let mut im = opts.operation.transform(raster, bg, plan, cancel)?;
        if (im.w, im.h) != (w, h) || im.rgba.len() != w * h * 4 {
            return Err(Error::new("E_INTERNAL", "操作结果与计划尺寸不符"));
        }
        check(cancel)?;
        match format {
            Format::Jpeg => {
                pixels::flatten(&mut im, bg);
                jpeg::encode(&im, q, output, cancel)?;
                "zenjpeg"
            }
            Format::Png => {
                if compress {
                    pngout::compress(&mut im, q, output, cancel)?;
                } else {
                    pngout::encode(
                        &im,
                        matches!(opts.operation, Operation::Grayscale { .. }),
                        output,
                        cancel,
                    )?;
                }
                expected = Some(im);
                if compress {
                    "imagequant+libdeflate_nrp"
                } else {
                    "png+libdeflate_nrp"
                }
            }
            Format::Webp => {
                let encoder =
                    webp::encode(&im, q, opts.lossless, effort, opts.legacy, output, cancel)?;
                expected = Some(im);
                encoder
            }
        }
    };
    check(cancel)?;
    let mut saved = stage.reopen().map_err(Error::write)?;
    verify(
        &mut saved,
        format,
        (w, h),
        deep,
        expected.as_ref(),
        opts.lossless,
        cancel,
    )?;
    drop(saved);
    Ok(Rendered {
        stage,
        src: info.format,
        format,
        size: (w, h),
        encoder,
    })
}

// HTTP owns the completed upload and its private request directory. Stream the
// verified temporary file directly. No client-visible path needs publication.
pub(crate) fn static_download(input: &Path, opts: Options, cancel: &Cancel) -> Result<File> {
    check(cancel)?;
    let dst = opts.destination(input)?;
    let mut source = crate::files::open(input)?;
    let plan = Target::new_output(&dst, false)?;
    let rendered = render_static(&mut source, &dst, &opts, &plan, cancel)?;
    check(cancel)?;
    let mut file = rendered.stage.into_file();
    file.rewind()?;
    Ok(file)
}

pub fn run(input: &Path, opts: Options, cancel: &Cancel) -> Result<Value> {
    let start = Instant::now();
    let dst = opts.destination(input)?;
    let mut snapshot = Snapshot::capture(input, cancel)?;
    let plan = Target::plan(&dst, &snapshot.source, opts.replace, opts.in_place)?;
    if crate::sequence::detect(&mut snapshot.file)?.is_some() {
        return animate(input, &opts, snapshot, plan, &dst, start, cancel);
    }
    let Rendered {
        stage,
        src,
        format,
        size: (w, h),
        encoder,
    } = render_static(&mut snapshot.file, &dst, &opts, &plan, cancel)?;
    let compress = matches!(opts.operation, Operation::Compress);
    let q = opts.quality;
    let input_size = snapshot.source.meta.len();
    // For in-place output the plan still owns the handle used for the last check.
    #[cfg(windows)]
    drop(snapshot.source);
    let (size, sha) = publish(plan, stage, cancel)?;
    let op = opts.operation.name();
    let mut v = json!({
        "schema_version":if compress{"itb.compress.v2".to_owned()}else{format!("itb.{op}.v1")},
        "operation":op,"encoder":encoder,
        "input":{"path":input.to_string_lossy(),"format":src.name(),"size":input_size,"sha256":snapshot.sha256},
        "output":{"path":dst.to_string_lossy(),"format":format.name(),"size":size,"sha256":sha},
        "width":w,"height":h,"elapsed_ms":start.elapsed().as_millis() as u64
    });
    if compress {
        v["preserved_original"] = false.into();
    }
    if compress || format == Format::Jpeg || (format == Format::Webp && !opts.lossless) {
        v["quality"] = q.into();
    }
    if format == Format::Webp {
        v["lossless"] = opts.lossless.into();
        v["legacy_compatible"] = opts.legacy.into();
        if opts.lossless {
            v["effort"] = opts.effort.unwrap_or(80).into();
        }
    }
    Ok(v)
}

pub(crate) fn verify(
    saved: &mut File,
    format: Format,
    (w, h): (usize, usize),
    deep: Option<(png::ColorType, [u8; 32])>,
    expected: Option<&Raster>,
    lossless: bool,
    cancel: &Cancel,
) -> Result<()> {
    let verified = image::header(saved)?;
    if verified.format != format || verified.size() != (w, h) {
        return Err(Error::read("暂存结果的格式或尺寸不符"));
    }
    if format == Format::Jpeg {
        jpeg::verify(saved, &verified, cancel)?;
    } else if let Some(samples) = deep {
        if samples != pngout::deep(saved, None, cancel)? {
            return Err(Error::new(
                "E_CHECKSUM_MISMATCH",
                "暂存 PNG 的 16 位样本不符",
            ));
        }
    } else if let Some(expected) = expected {
        let decoded = image::decode(saved, &verified, cancel)?;
        let valid = if format == Format::Png || lossless {
            decoded.rgba == expected.rgba
        } else {
            decoded
                .rgba
                .iter()
                .skip(3)
                .step_by(4)
                .eq(expected.rgba.iter().skip(3).step_by(4))
        };
        if !valid {
            return Err(Error::new(
                "E_CHECKSUM_MISMATCH",
                "暂存结果回读像素或透明度不符",
            ));
        }
    }
    Ok(())
}

fn publish(
    plan: Target<'_>,
    stage: tempfile::NamedTempFile,
    cancel: &Cancel,
) -> Result<(u64, String)> {
    let saved = stage.as_file();
    let mut sha = Sha256::new();
    stream(saved, cancel, |chunk| {
        sha.update(chunk);
        Ok(())
    })?;
    let size = saved.metadata()?.len();
    plan.commit(stage, cancel)?;
    Ok((size, hex(&sha.finalize())))
}

fn animate(
    input: &Path,
    opts: &Options,
    mut snap: Snapshot,
    plan: Target<'_>,
    dst: &Path,
    start: Instant,
    cancel: &Cancel,
) -> Result<Value> {
    use crate::sequence::{self, Sequence};
    let src = sequence::decode(&mut snap.file, cancel)?;
    if src.kind == "gif" && src.frames.len() == 1 {
        return Err(Error::unsupported("单帧 GIF 请用 anim frame 提取后再处理"));
    }
    let source_kind = src.kind;
    let count = src.frames.len();
    let format = if opts.in_place {
        src.kind
    } else {
        crate::animation::kind(dst)?
    };
    let compress = matches!(opts.operation, Operation::Compress);
    if compress && format != src.kind {
        return Err(Error::argument("动画压缩必须保持容器格式"));
    }
    if opts.legacy
        || (opts.lossless && format == "gif")
        || opts
            .effort
            .is_some_and(|e| !opts.lossless || format != "webp" || !(1..=100).contains(&e))
        || !(1..=100).contains(&opts.quality)
    {
        return Err(Error::argument(
            "动画质量或无损参数无效。--legacy-compatible 仅适用于静态 WebP",
        ));
    }
    let (w, h) = opts.operation.size(src.w, src.h)?;
    if w * h * src.frames.len() > 500_000_000 || w * h * 24 > 512 << 20 {
        return Err(Error::limit("动画输出累计像素或工作集超限"));
    }
    let bg = pixels::opaque(&opts.background)?;
    let mut stage = plan.stage()?;
    let mut keep = compress && src.kind == "apng" && src.high_depth;
    let lossless = opts.lossless
        || !matches!(
            opts.operation,
            Operation::Convert | Operation::Grayscale { .. } | Operation::Compress
        );
    let effort = opts.effort.unwrap_or(80);
    if !keep {
        let seq = if matches!(opts.operation, Operation::Compress | Operation::Convert) {
            src
        } else {
            let mut seq = Sequence::new(w, h, src.loops)?;
            let apply = |im| opts.operation.transform(im, bg, &plan, cancel);
            if format == "apng"
                && let Some(poster) = src.poster()?
            {
                seq.set_poster(&apply(poster)?)?
            }
            for (index, f) in src.frames.iter().enumerate() {
                check(cancel)?;
                seq.push_transformed(&apply(src.frame(index)?)?, f)?;
            }
            seq
        };
        seq.encode(
            stage.as_file_mut(),
            format,
            opts.quality,
            lossless,
            effort,
            cancel,
        )?;
        keep = compress && stage.as_file().metadata()?.len() >= snap.source.meta.len();
    }
    if keep {
        use std::io::{Seek, Write};
        let file = stage.as_file_mut();
        file.set_len(0).map_err(Error::write)?;
        file.rewind().map_err(Error::write)?;
        stream(&snap.file, cancel, |chunk| {
            file.write_all(chunk).map_err(Error::write)
        })?;
        let mut hash = Sha256::new();
        stream(file, cancel, |chunk| {
            hash.update(chunk);
            Ok(())
        })?;
        if hex(&hash.finalize()) != snap.sha256 {
            return Err(Error::new("E_CHECKSUM_MISMATCH", "保留原动画时摘要不符"));
        }
    }
    let input_size = snap.source.meta.len();
    // For in-place output the plan still owns the handle used for the last check.
    #[cfg(windows)]
    drop(snap.source);
    let (size, sha) = publish(plan, stage, cancel)?;
    let op = opts.operation.name();
    let mut v = json!({
        "schema_version":if compress{"itb.compress.v2".to_owned()}else{format!("itb.{op}.v1")},
        "operation":op,"encoder":if keep{"original"}else{match format{"gif"=>"gif","apng"=>"png",_=>"zenwebp"}},
        "input":{"path":input.to_string_lossy(),"format":source_kind,"size":input_size,"sha256":snap.sha256},
        "output":{"path":dst.to_string_lossy(),"format":format,"size":size,"sha256":sha},
        "width":w,"height":h,"frame_count":count,"elapsed_ms":start.elapsed().as_millis() as u64
    });
    if compress {
        v["preserved_original"] = keep.into()
    }
    if compress || format == "gif" || format == "webp" && !lossless {
        v["quality"] = opts.quality.into()
    }
    if format == "webp" && !keep {
        v["lossless"] = lossless.into();
        if lossless {
            v["effort"] = effort.into()
        }
    }
    Ok(v)
}
