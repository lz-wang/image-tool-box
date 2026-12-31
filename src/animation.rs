//! Animation edits work on displayed canvases. Only explicit extraction
//! and split convert them into still images.
use crate::{
    Cancel, Error, Raster, Result, check,
    files::{self, Snapshot, Target},
    image::{self, Format},
    jpeg, pixels, pngout,
    sequence::{self, Sequence},
    webp, write,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::Path,
};

const HOUR: u64 = 3_600_000_000_000;

pub enum Selection {
    Index(usize),
    At(u64),
}
pub enum Edit {
    Frame {
        selection: Selection,
        quality: u8,
        lossless: bool,
        effort: Option<u8>,
        legacy: bool,
        background: String,
    },
    Split,
    Create {
        fps: f64,
        plays: u16,
    },
    Speed(f64),
    Loop(u16),
    Trim {
        start: u64,
        duration: u64,
    },
    Reverse,
}

// Parse nonnegative Go-style durations, with integer nanosecond precision.
pub fn duration(mut s: &str) -> Result<u64> {
    let bad = || Error::argument("时间须为非负时长，例如 150ms 或 1.5s");
    s = s.strip_prefix('+').unwrap_or(s);
    if s == "0" {
        return Ok(0);
    }
    if s.is_empty() {
        return Err(bad());
    }
    let mut total = 0u64;
    while !s.is_empty() {
        let n = s
            .bytes()
            .take_while(|c| c.is_ascii_digit() || *c == b'.')
            .count();
        let (number, tail) = s.split_at(n);
        let (whole, frac) = number.split_once('.').unwrap_or((number, ""));
        if whole.is_empty() && frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let whole = if whole.is_empty() {
            0
        } else {
            whole.parse::<u64>().map_err(|_| bad())?
        };
        let (unit, rest) = [
            ("ms", 1_000_000u64),
            ("us", 1000),
            ("µs", 1000),
            ("μs", 1000),
            ("ns", 1),
            ("s", 1_000_000_000),
            ("m", 60_000_000_000),
            ("h", HOUR),
        ]
        .into_iter()
        .find_map(|(suffix, m)| tail.strip_prefix(suffix).map(|t| (m, t)))
        .ok_or_else(bad)?;
        let f = &frac[..frac.len().min(18)];
        let fraction =
            f.parse::<u64>().unwrap_or(0) as u128 * unit as u128 / 10u128.pow(f.len() as u32);
        total = whole
            .checked_mul(unit)
            .and_then(|v| v.checked_add(fraction as u64))
            .and_then(|v| v.checked_add(total))
            .filter(|n| *n <= i64::MAX as u64)
            .ok_or_else(bad)?;
        s = rest;
    }
    Ok(total)
}

pub(crate) fn kind(dst: &Path) -> Result<&'static str> {
    match dst
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" | "apng" => Ok("apng"),
        "gif" => Ok("gif"),
        "webp" => Ok("webp"),
        _ => Err(Error::unsupported(
            "动画目标须为 .gif、.webp、.png 或 .apng。提取静图请用 anim frame",
        )),
    }
}

fn create(
    dir: &Path,
    plan: &Target<'_>,
    fps: f64,
    plays: u16,
    cancel: &Cancel,
) -> Result<Sequence> {
    if !fps.is_finite() || fps <= 0. || fps > 1000. {
        return Err(Error::argument("帧率须大于 0 且不超过 1000"));
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        check(cancel)?;
        let entry = entry?;
        let p = entry.path();
        if entry.file_type()?.is_dir() || write::extension(&p).is_err() {
            continue;
        }
        if paths.len() >= 10_000 {
            return Err(Error::unsupported("帧数超过 10000"));
        }
        paths.push(p);
    }
    paths.sort();
    if paths.len() < 2 {
        return Err(Error::argument("目录顶层至少需要两张静图"));
    }
    if paths.len() as f64 / fps > 3600. {
        return Err(Error::unsupported("单轮时长超过 1 小时"));
    }
    let mut result: Option<Sequence> = None;
    let time = |i: usize| (i as f64 * 1e9 / fps).round() as u64;
    for (i, path) in paths.iter().enumerate() {
        check(cancel)?;
        let mut file = files::open(path)?;
        plan.protect(&file)?;
        let id = files::Identity::capture(&file)?;
        if id.meta.len() > 256 << 20 {
            return Err(Error::unsupported("单帧文件超过 256 MiB"));
        }
        let info = image::header(&mut file)?;
        let (w, h) = info.size();
        if let Some(seq) = &result {
            if (seq.w, seq.h) != (w, h) {
                return Err(Error::argument("组装动画的所有输入须同尺寸"));
            }
        } else {
            if w * h * paths.len() > 500_000_000 {
                return Err(Error::unsupported("累计画布超过 5 亿像素"));
            }
            result = Some(Sequence::new(w, h, plays.into())?);
        }
        let frame = image::decode(&mut file, &info, cancel)?;
        id.verify(path)?;
        result
            .as_mut()
            .unwrap()
            .push(&frame, time(i + 1) - time(i))?;
    }
    Ok(result.unwrap())
}

fn trim(seq: &mut Sequence, start: u64, duration: u64) -> Result<()> {
    if duration == 0 || start >= seq.duration() {
        return Err(Error::argument("裁切起点必须在单轮内，时长必须为正"));
    }
    let end = start.saturating_add(duration).min(seq.duration());
    let mut next = 0;
    seq.frames.retain_mut(|f| {
        let pos = next;
        next += f.delay;
        if pos < end && (next > start || f.delay == 0 && pos >= start) {
            f.delay = next.min(end) - pos.max(start);
            true
        } else {
            false
        }
    });
    Ok(())
}

fn select(seq: &Sequence, s: &Selection) -> Result<usize> {
    let mut end = 0;
    match s {
        Selection::Index(i) => Some(*i).filter(|i| *i < seq.frames.len()),
        Selection::At(t) => seq.frames.iter().position(|f| {
            end += f.delay;
            *t < end
        }),
    }
    .ok_or_else(|| Error::argument("帧序号或时间超出单轮范围"))
}

// Small animation frames often consist of flat runs. Assign an exact
// palette entry to each RGBA value, including RGB under zero alpha.
fn encode_png(frame: &Raster, out: &mut File, cancel: &Cancel) -> Result<()> {
    let n = frame.w * frame.h;
    if !(256..64 * 1024).contains(&n) {
        return pngout::encode(frame, false, out, cancel);
    }
    // Budget one palette entry per 256 pixels (at least two).
    // Smooth gradients can be cheaper as Paeth-filtered truecolor.
    let max_colors = (n / 256).clamp(2, 256);
    let Some(palette) = pngout::exact_palette(frame, max_colors, cancel)? else {
        return pngout::encode(frame, false, out, cancel);
    };
    pngout::indexed(frame, palette, out, true, cancel)
}

fn save_png(frame: &Raster, out: &mut File, cancel: &Cancel) -> Result<()> {
    encode_png(frame, out, cancel)?;
    write::verify(
        out,
        Format::Png,
        (frame.w, frame.h),
        None,
        Some(frame),
        true,
        cancel,
    )
}

fn split(seq: &Sequence, dst: &Path, cancel: &Cancel) -> Result<()> {
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(Error::write)?;
    let temp = tempfile::Builder::new()
        .prefix(".itb-frames-")
        .tempdir_in(parent)
        .map_err(Error::write)?;
    for i in 0..seq.frames.len() {
        check(cancel)?;
        let path = temp.path().join(format!("frame-{i:06}.png"));
        let mut out = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(Error::write)?;
        save_png(&seq.frame(i)?, &mut out, cancel)?;
        // All files are staged on one volume. On macOS the final sync_all
        // requests F_FULLFSYNC, which also flushes the device cache for
        // earlier fsync'd files (fcntl(2)). Check each file for I/O errors.
        #[cfg(target_os = "macos")]
        if i + 1 < seq.frames.len() {
            rustix::fs::fsync(&out).map_err(|e| Error::write(e.into()))?;
            continue;
        }
        out.sync_all().map_err(Error::write)?;
    }
    check(cancel)?;
    // rename() on Unix can replace an empty directory. Use exclusive
    // rename at the commit point, even after an earlier absence check.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, temp.path(), CWD, dst, RenameFlags::NOREPLACE)
            .map_err(|e| Error::write(e.into()))?;
    }
    #[cfg(windows)]
    fs::rename(temp.path(), dst).map_err(Error::write)?;
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    return Err(Error::unsupported("此平台不支持独占提交目录"));
    let _ = temp.keep();
    Ok(())
}

pub fn run(input: &Path, dst: &Path, op: Edit, replace: bool, cancel: &Cancel) -> Result<Value> {
    if replace && matches!(op, Edit::Split) {
        return Err(Error::argument("split 只支持新目录"));
    }
    let mut seq;
    let plan;
    if let Edit::Create { fps, plays } = op {
        kind(dst)?;
        plan = Target::new_output(dst, replace)?;
        seq = create(input, &plan, fps, plays, cancel)?;
    } else {
        if fs::metadata(input)?.len() > 256 << 20 {
            return Err(Error::unsupported("动图超过 256 MiB"));
        }
        let mut snap = Snapshot::capture(input, cancel)?;
        plan = Target::plan(dst, &snap.source, replace, false)?;
        if sequence::detect(&mut snap.file)?.is_none() {
            return Err(Error::argument("需要 GIF、动画 WebP 或 APNG 输入"));
        }
        seq = sequence::decode(&mut snap.file, cancel)?;
    }
    let report = |op: &str, s: &Sequence| {
        json!({
            "operation":format!("anim.{op}"),"schema_version":format!("itb.anim.{op}.v1"),
            "input":{"path":input.to_string_lossy()},"output":{"path":dst.to_string_lossy()},
            "width":s.w,"height":s.h,"frame_count":s.frames.len(),
        })
    };
    let name = match op {
        Edit::Frame {
            selection,
            quality,
            lossless,
            effort,
            legacy,
            background,
        } => {
            let index = select(&seq, &selection)?;
            let format = write::extension(dst)?;
            if !(1..=100).contains(&quality)
                || effort.is_some_and(|v| !(1..=100).contains(&v))
                || lossless && format == Format::Jpeg
                || (effort.is_some() && !lossless)
                || ((legacy || effort.is_some()) && format != Format::Webp)
            {
                return Err(Error::argument("提帧质量、无损参数或目标格式组合无效"));
            }
            let bg = pixels::opaque(&background)?;
            let mut im = seq.frame(index)?;
            let mut stage = plan.stage()?;
            let out = stage.as_file_mut();
            match format {
                Format::Png => save_png(&im, out, cancel)?,
                Format::Jpeg => {
                    pixels::flatten(&mut im, bg);
                    jpeg::encode(&im, quality, out, cancel)?;
                    write::verify(out, format, (im.w, im.h), None, None, false, cancel)?;
                }
                Format::Webp => {
                    webp::encode(
                        &im,
                        quality,
                        lossless,
                        effort.unwrap_or(80),
                        legacy,
                        out,
                        cancel,
                    )?;
                    write::verify(out, format, (im.w, im.h), None, Some(&im), lossless, cancel)?;
                }
            }
            plan.commit(stage, cancel)?;
            let mut v = report("frame", &seq);
            v["index"] = index.into();
            v["output"]["format"] = format.name().into();
            return Ok(v);
        }
        Edit::Split => {
            split(&seq, dst, cancel)?;
            return Ok(report("split", &seq));
        }
        Edit::Create { .. } => "create",
        Edit::Speed(factor) => {
            if !factor.is_finite() || factor <= 0. {
                return Err(Error::argument("变速倍数须为有限正数"));
            }
            for f in &mut seq.frames {
                let ns = f.delay as f64 / factor;
                if ns > HOUR as f64 || f.delay > 0 && ns < 1. {
                    return Err(Error::argument("速度超出可表示范围"));
                }
                f.delay = ns.round() as u64;
            }
            if seq.duration() > HOUR {
                return Err(Error::unsupported("单轮时长超过 1 小时"));
            }
            "speed"
        }
        Edit::Loop(plays) => {
            seq.loops = plays.into();
            "loop"
        }
        Edit::Trim { start, duration } => {
            trim(&mut seq, start, duration)?;
            "trim"
        }
        Edit::Reverse => {
            seq.frames.reverse();
            "reverse"
        }
    };
    let format = kind(dst)?;
    let mut stage = plan.stage()?;
    seq.encode(stage.as_file_mut(), format, 100, true, 80, cancel)?;
    plan.commit(stage, cancel)?;
    let mut v = report(name, &seq);
    v["output"]["format"] = format.into();
    v["loop_count"] = seq.loops.into();
    Ok(v)
}

#[test]
fn parse_durations() {
    assert_eq!(duration("1m2.3s40ms").unwrap(), 62_340_000_000);
    assert_eq!(duration(".5ms").unwrap(), 500_000);
    for s in ["", "-1ms", "s", "1.2.3s", "1", "2x", "999999999999999h"] {
        assert!(duration(s).is_err())
    }
}

#[test]
fn frame_png_preserves_hidden_colors_and_falls_back_for_gradients() -> Result<()> {
    let cancel = Cancel::new(false);
    let mut im = Raster {
        w: 63,
        h: 64,
        rgba: [1, 2, 3, 0].repeat(63 * 64),
    };
    im.rgba[4..12].copy_from_slice(&[7, 8, 9, 0, 1, 2, 3, 127]);
    let mut out = tempfile::tempfile()?;
    save_png(&im, &mut out, &cancel)?;
    let info = image::header(&mut out)?;
    assert_eq!(info.color, "Indexed");
    assert_eq!(image::decode(&mut out, &info, &cancel)?.rgba, im.rgba);

    for (i, pixel) in im.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *pixel = [(i % im.w) as u8, 0, 0, 255];
    }
    let mut out = tempfile::tempfile()?;
    save_png(&im, &mut out, &cancel)?;
    assert_eq!(image::header(&mut out)?.color, "RGB");
    Ok(())
}
