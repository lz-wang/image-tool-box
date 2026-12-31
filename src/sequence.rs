//! Large animation canvases spill to a private temporary file. Frame order
//! can change independently of source offsets, disposal and blending.
mod apng;
mod gif_codec;
mod webp_codec;

use crate::{Cancel, Error, Raster, Result, check};
use std::{
    cell::RefCell,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom, Write},
};

const MAX_BYTES: u64 = 256 << 20;
const SECOND: u64 = 1_000_000_000;
const MS: u64 = SECOND / 1000;
const HOUR: u64 = 3600 * SECOND;

fn invalid() -> Error {
    Error::read("动画容器、帧或时间轴无效")
}
fn limit() -> Error {
    Error::limit("动画尺寸、帧数、累计像素、时间或工作集超限")
}
fn encode_error(e: impl ToString) -> Error {
    Error::new("E_FILE_WRITE", e)
}

fn admit(w: usize, h: usize, count: usize) -> Result<()> {
    if w == 0 || h == 0 || count == 0 {
        return Err(invalid());
    }
    if w > 16384
        || h > 16384
        || count > 10_000
        || w * h > 500_000_000 / count
        || w * h * 24 > 512 << 20
    {
        return Err(limit());
    }
    Ok(())
}

pub(crate) fn detect(file: &mut File) -> Result<Option<&'static str>> {
    file.rewind()?;
    let mut h = [0; 21];
    let n = file.metadata()?.len().min(h.len() as u64) as usize;
    file.read_exact(&mut h[..n])?;
    if matches!(&h[..6], b"GIF87a" | b"GIF89a") {
        return Ok(Some("gif"));
    }
    if &h[..4] == b"RIFF" && &h[8..16] == b"WEBPVP8X" && h[20] & 2 != 0 {
        return Ok(Some("webp"));
    }
    if &h[..8] == b"\x89PNG\r\n\x1a\n" {
        file.seek(SeekFrom::Start(8))?;
        let mut r = BufReader::new(file);
        loop {
            r.read_exact(&mut h[..8])?;
            match &h[4..8] {
                b"acTL" => return Ok(Some("apng")),
                b"IDAT" | b"IEND" => break,
                _ => r.seek_relative(u32::from_be_bytes(h[..4].try_into().unwrap()) as i64 + 4)?,
            }
        }
    }
    Ok(None)
}

pub(crate) fn header(file: &mut File) -> Result<(usize, usize)> {
    let kind = detect(file)?.ok_or_else(invalid)?;
    let mut b = [0; 30];
    file.rewind()?;
    let n = match kind {
        "gif" => 13,
        "apng" => 29,
        _ => 30,
    };
    file.read_exact(&mut b[..n])?;
    let size = match kind {
        "gif" => (
            u16::from_le_bytes([b[6], b[7]]) as usize,
            u16::from_le_bytes([b[8], b[9]]) as usize,
        ),
        "apng" if &b[8..16] == b"\0\0\0\rIHDR" => (
            u32::from_be_bytes(b[16..20].try_into().unwrap()) as usize,
            u32::from_be_bytes(b[20..24].try_into().unwrap()) as usize,
        ),
        "webp" if &b[16..20] == b"\x0a\0\0\0" => {
            (webp_codec::u24(&b[24..]) + 1, webp_codec::u24(&b[27..]) + 1)
        }
        _ => return Err(invalid()),
    };
    if size.0 == 0 || size.1 == 0 {
        return Err(invalid());
    }
    Ok(size)
}

pub(crate) fn decode(file: &mut File, cancel: &Cancel) -> Result<Sequence> {
    check(cancel)?;
    let kind = detect(file)?.ok_or_else(invalid)?;
    if file.metadata()?.len() > MAX_BYTES {
        return Err(limit());
    }
    let (w, h) = header(file)?;
    let mut seq = Sequence::new(w, h, 0)?;
    seq.kind = kind;
    file.rewind()?;
    match kind {
        "apng" => apng::read(&mut seq, file, cancel)?,
        "gif" => gif_codec::read(&mut seq, file, cancel)?,
        "webp" => webp_codec::read(&mut seq, file, cancel)?,
        _ => return Err(invalid()),
    }
    if seq.frames.is_empty() {
        return Err(invalid());
    }
    check(cancel)?;
    Ok(seq)
}

#[derive(Clone, Debug)]
pub(crate) struct Frame {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    /// Unclamped presentation time in nanoseconds.
    pub delay: u64,
    pub blend: &'static str,
    pub disposal: &'static str,
    slot: u64,
    fraction: Option<(u16, u16)>,
}
impl Frame {
    fn full(w: usize, h: usize, delay: u64) -> Self {
        Self {
            x: 0,
            y: 0,
            w,
            h,
            delay,
            blend: "source",
            disposal: "none",
            slot: 0,
            fraction: None,
        }
    }
    fn validate(&self, s: &Sequence) -> Result<()> {
        if self.w == 0 || self.h == 0 || self.x + self.w > s.w || self.y + self.h > s.h {
            return Err(invalid());
        }
        admit(s.w, s.h, s.frames.len() + 1)
    }
}

pub(crate) struct Sequence {
    pub w: usize,
    pub h: usize,
    pub kind: &'static str,
    pub loops: u32,
    pub high_depth: bool,
    pub frames: Vec<Frame>,
    storage: RefCell<tempfile::SpooledTempFile>,
    poster: Option<u64>,
}

impl Sequence {
    pub fn new(w: usize, h: usize, loops: u32) -> Result<Self> {
        admit(w, h, 1)?;
        if loops > i32::MAX as u32 {
            return Err(invalid());
        }
        Ok(Self {
            w,
            h,
            loops,
            frames: vec![],
            kind: "",
            high_depth: false,
            // Keep small animations in memory. After 256 KiB the whole
            // spool moves to a private file, including its current offset.
            storage: RefCell::new(tempfile::spooled_tempfile(256 << 10)),
            poster: None,
        })
    }

    pub fn duration(&self) -> u64 {
        self.frames
            .iter()
            .fold(0, |sum, f| sum.saturating_add(f.delay))
    }

    fn store(&mut self, im: &Raster) -> Result<u64> {
        if (im.w, im.h) != (self.w, self.h) || im.rgba.len() != self.w * self.h * 4 {
            return Err(Error::argument("帧尺寸与画布不匹配"));
        }
        let storage = self.storage.get_mut();
        let offset = storage.seek(SeekFrom::End(0))?;
        storage.write_all(&im.rgba).map_err(Error::write)?;
        Ok(offset)
    }

    fn append(&mut self, im: &Raster, mut frame: Frame) -> Result<()> {
        frame.validate(self)?;
        if self.duration().saturating_add(frame.delay) > HOUR {
            return Err(limit());
        }
        frame.slot = self.store(im)?;
        self.frames.push(frame);
        Ok(())
    }
    pub fn push(&mut self, im: &Raster, delay: u64) -> Result<()> {
        self.append(im, Frame::full(self.w, self.h, delay))
    }
    // Geometry changes replace the rectangle, but do not change a source
    // APNG's rational delay (for example 1001/30000 seconds).
    pub fn push_transformed(&mut self, im: &Raster, source: &Frame) -> Result<()> {
        let mut frame = Frame::full(self.w, self.h, source.delay);
        frame.fraction = source.fraction;
        self.append(im, frame)
    }

    pub fn set_poster(&mut self, im: &Raster) -> Result<()> {
        self.poster = Some(self.store(im)?);
        Ok(())
    }
    fn load(&self, offset: u64) -> Result<Raster> {
        let mut file = self.storage.borrow_mut();
        file.seek(SeekFrom::Start(offset))?;
        let mut rgba = vec![0; self.w * self.h * 4];
        file.read_exact(&mut rgba)?;
        Ok(Raster {
            w: self.w,
            h: self.h,
            rgba,
        })
    }
    pub fn frame(&self, index: usize) -> Result<Raster> {
        self.load(
            self.frames
                .get(index)
                .ok_or_else(|| Error::argument("帧序号超出范围"))?
                .slot,
        )
    }
    pub fn poster(&self) -> Result<Option<Raster>> {
        self.poster.map(|offset| self.load(offset)).transpose()
    }

    pub fn encode(
        &self,
        out: &mut File,
        kind: &str,
        quality: u8,
        lossless: bool,
        effort: u8,
        cancel: &Cancel,
    ) -> Result<()> {
        check(cancel)?;
        admit(self.w, self.h, self.frames.len())?;
        if self.duration() > HOUR {
            return Err(limit());
        }
        if self.loops
            > if kind == "apng" {
                i32::MAX as u32
            } else if kind == "gif" {
                65536
            } else {
                65535
            }
        {
            return Err(Error::argument("目标格式无法表示指定播放次数"));
        }
        let times = self.timeline(kind)?;
        out.rewind()?;
        out.set_len(0)?;
        match kind {
            "apng" => apng::write(self, out, cancel)?,
            "gif" => gif_codec::write(self, out, &times, quality, cancel)?,
            "webp" => webp_codec::write(self, out, &times, quality, lossless, effort, cancel)?,
            _ => return Err(Error::argument("动图输出须为 GIF、WebP 或 APNG")),
        }
        out.flush().map_err(Error::write)?;
        let actual = decode(out, cancel)?;
        if actual.kind != kind
            || (actual.w, actual.h, actual.loops) != (self.w, self.h, self.loops)
            || !actual.frames.iter().map(|f| f.delay).eq(times)
        {
            return Err(encode_error("动图回读尺寸、帧数或时间轴发生变化"));
        }
        if kind == "apng" && actual.poster()?.map(|p| p.rgba) != self.poster()?.map(|p| p.rgba) {
            return Err(encode_error("APNG 默认画面校验失败"));
        }
        if kind != "gif" {
            for i in 0..self.frames.len() {
                check(cancel)?;
                let a = self.frame(i)?.rgba;
                let b = actual.frame(i)?.rgba;
                let ok = if kind == "webp" && !lossless {
                    a.iter().skip(3).step_by(4).eq(b.iter().skip(3).step_by(4))
                } else {
                    a == b
                };
                if !ok {
                    return Err(encode_error(format!("动图第 {i} 帧像素或透明度校验失败")));
                }
            }
        }
        check(cancel)
    }

    fn timeline(&self, kind: &str) -> Result<Vec<u64>> {
        let unit = if kind == "gif" { 10 * MS } else { MS };
        let mut elapsed = 0;
        let mut encoded = 0;
        self.frames
            .iter()
            .map(|f| {
                if kind == "apng" {
                    if f.delay > 0 && f.delay < SECOND / 65535 {
                        return Err(Error::argument("APNG 无法表示小于 1/65535 秒的正时长"));
                    }
                    let (n, d) = apng::fraction(f);
                    return Ok(SECOND * u64::from(n) / u64::from(d));
                }
                elapsed += f.delay;
                let end = (elapsed + unit / 2) / unit * unit;
                let d = end - encoded;
                encoded = end;
                if (f.delay > 0 && d == 0) || (kind == "gif" && d / unit > 65535) {
                    return Err(Error::argument("目标格式无法表示此帧时长"));
                }
                Ok(d)
            })
            .collect()
    }
}

struct Canvas {
    im: Raster,
    bg: [u8; 4],
}

impl Canvas {
    fn new(s: &Sequence, bg: [u8; 4]) -> Self {
        Self {
            im: Raster {
                w: s.w,
                h: s.h,
                rgba: bg.repeat(s.w * s.h),
            },
            bg,
        }
    }
    // Dispose immediately after saving the composed canvas to the spool.
    fn render(&mut self, s: &mut Sequence, f: Frame, rgba: &[u8], cancel: &Cancel) -> Result<()> {
        f.validate(s)?;
        if rgba.len() != 4 * f.w * f.h {
            return Err(invalid());
        }
        let mut backup = Vec::new();
        for row in 0..f.h {
            check(cancel)?;
            let i = ((row + f.y) * s.w + f.x) * 4;
            let dst = &mut self.im.rgba[i..i + f.w * 4];
            let src = &rgba[row * f.w * 4..(row + 1) * f.w * 4];
            if f.disposal == "previous" {
                backup.extend_from_slice(dst)
            }
            if f.blend == "source" {
                dst.copy_from_slice(src)
            } else {
                for (a, b) in dst
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<4>().0)
                {
                    over(a, *b);
                }
            }
        }
        s.append(&self.im, f.clone())?;
        if f.disposal != "none" {
            for row in 0..f.h {
                let i = ((row + f.y) * s.w + f.x) * 4;
                let dst = &mut self.im.rgba[i..i + f.w * 4];
                if f.disposal == "previous" {
                    dst.copy_from_slice(&backup[row * f.w * 4..(row + 1) * f.w * 4]);
                } else {
                    for pixel in dst.as_chunks_mut::<4>().0 {
                        *pixel = self.bg
                    }
                }
            }
        }
        Ok(())
    }
}

// Match the 16-bit premultiplied intermediates of image/draw. Only the
// OVER operator blends. SOURCE copies hidden RGB without conversion.
fn over(dst: &mut [u8; 4], src: [u8; 4]) {
    if src[3] == 255 {
        *dst = src;
        return;
    }
    if src[3] == 0 && dst[3] == 255 {
        return;
    }
    let a = u32::from(src[3]) * 257;
    let b = u32::from(dst[3]) * 257;
    let alpha = a + b * (65535 - a) / 65535;
    if alpha == 0 {
        *dst = [0; 4];
        return;
    }
    for k in 0..3 {
        let fg = u32::from(src[k]) * a / 255;
        let bg = u32::from(dst[k]) * b / 255;
        let v = fg + bg * (65535 - a) / 65535;
        dst[k] = ((v * 65535 / alpha) >> 8) as u8;
    }
    dst[3] = (alpha >> 8) as u8;
}

// Source replacement includes changes to RGB beneath zero alpha. WebP offsets
// must be even, and a repeated canvas still needs a nonempty timed patch.
fn changed(im: &Raster, prev: Option<&Raster>, even: bool) -> (usize, usize, Raster) {
    let (mut x, mut y, mut x2, mut y2) = (0, 0, im.w, im.h);
    if let Some(p) = prev {
        (x, y, x2, y2) = (im.w, im.h, 0, 0);
        for j in 0..im.h {
            let range = j * im.w * 4..(j + 1) * im.w * 4;
            let a = &im.rgba[range.clone()];
            let b = &p.rgba[range];
            if a == b {
                continue;
            }
            y = y.min(j);
            y2 = j + 1;
            for (i, (l, r)) in a
                .as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0)
                .enumerate()
            {
                if l != r {
                    x = x.min(i);
                    x2 = x2.max(i + 1)
                }
            }
        }
        if x2 == 0 {
            (x, y, x2, y2) = (0, 0, 1, 1)
        }
        if even {
            x &= !1;
            y &= !1
        }
    }
    let (w, h) = (x2 - x, y2 - y);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for j in y..y2 {
        rgba.extend_from_slice(&im.rgba[(j * im.w + x) * 4..(j * im.w + x2) * 4]);
    }
    (x, y, Raster { w, h, rgba })
}

#[cfg(test)]
mod tests;
