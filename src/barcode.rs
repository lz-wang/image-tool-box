//! Module plans do not allocate output pixels. An adapter may apply tighter
//! admission limits to a finished plan before rendering.
mod font;
mod gray;
mod locate;
mod scan;
pub use scan::decode;

use crate::{Cancel, Error, Result, check, files::Target};
use rxing::{BarcodeFormat as Format, EncodeHints, MultiFormatWriter, Writer, common::BitMatrix};
use serde_json::{Value, json};
use std::{io::BufReader, path::Path};

/// Full progressive JPEG has up to three 8×8 blocks per 64 pixels,
/// each with 64 i16 coefficients and a u64 mask. Add the Gray8 plane,
/// MCU padding and scratch space. The scan starts after dropping the
/// decoder. WebP also caps its own workspace against compressed input.
pub fn decode_working_bytes(w: usize, h: usize) -> usize {
    w.checked_mul(h)
        .and_then(|n| n.checked_mul(59))
        .map_or(usize::MAX, |n| n.div_ceil(8) + (40 << 20))
}

const FORMATS: [(&str, Format); 7] = [
    ("qr", Format::QR_CODE),
    ("micro-qr", Format::MICRO_QR_CODE),
    ("rmqr", Format::RECTANGULAR_MICRO_QR_CODE),
    ("code128", Format::CODE_128),
    ("code39", Format::CODE_39),
    ("ean13", Format::EAN_13),
    ("ean8", Format::EAN_8),
];
fn format(name: &str) -> Result<(&'static str, Format)> {
    FORMATS
        .into_iter()
        .find(|(label, _)| label.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| Error::argument("不支持的条码类型"))
}

pub struct Options<'a> {
    pub symbology: &'a str,
    pub data: &'a str,
    pub error_correction: &'a str,
    pub module_size: usize,
    pub border: usize,
    pub module_width: usize,
    pub module_height: usize,
    pub draw_text: bool,
}

pub struct Plan<'a> {
    width: usize,
    height: usize,
    pub working_bytes: usize,
    options: Options<'a>,
    encoded: String,
    matrix: BitMatrix,
}

fn ean(data: &str, digits: usize) -> Result<String> {
    if !(digits - 1..=digits).contains(&data.len()) || !data.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Error::argument(format!(
            "EAN{digits} 需要 {} 或 {digits} 位数字",
            digits - 1
        )));
    }
    let payload = &data[..digits - 1];
    let sum = payload
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, d)| usize::from(d - b'0') * if i % 2 == 0 { 3 } else { 1 })
        .sum::<usize>();
    let encoded = format!("{payload}{}", (10 - sum % 10) % 10);
    if data.len() == digits && data != encoded {
        return Err(Error::argument("EAN 校验位无效"));
    }
    Ok(encoded)
}

// rxing limits a single Code39 writer call to 80 characters. Join standard
// Code39 chunks at the one-module gap, keeping only the two outer guards.
fn code39(data: &str) -> Result<BitMatrix> {
    use rxing::oned::{Code39Writer, OneDimensionalCodeWriter};
    if !data
        .chars()
        .all(|ch| "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%".contains(ch))
    {
        return Err(Error::argument("Code39 只接受大写标准字符集"));
    }
    let mut result = BitMatrix::new((data.len() * 13 + 25) as u32, 1).map_err(Error::argument)?;
    let mut x = 0;
    let parts = data.as_bytes().chunks(80);
    let count = parts.len();
    for (i, chunk) in parts.enumerate() {
        let bits = Code39Writer
            .encode_oned(std::str::from_utf8(chunk).map_err(Error::argument)?)
            .map_err(Error::argument)?;
        let start = if i == 0 { 0 } else { 13 };
        let end = if i + 1 == count {
            bits.len()
        } else {
            bits.len() - 12
        };
        for bit in &bits[start..end] {
            if *bit {
                result.set(x, 0);
            }
            x += 1;
        }
    }
    Ok(result)
}

pub fn plan(mut opts: Options<'_>) -> Result<Plan<'_>> {
    let (name, kind) = format(opts.symbology)?;
    opts.symbology = name;
    if !(1..=8192).contains(&opts.data.len()) {
        return Err(Error::argument("条码内容须为 1 至 8192 个 UTF-8 字节"));
    }
    let positive = |n| (1..=1_000_000).contains(&n);
    let mut hints = EncodeHints {
        Margin: Some("0".into()),
        ..Default::default()
    };
    if kind == Format::QR_CODE {
        let level = opts.error_correction.trim().to_ascii_uppercase();
        if !matches!(level.as_str(), "L" | "M" | "Q" | "H")
            || !positive(opts.module_size)
            || opts.border > 1_000_000
        {
            return Err(Error::argument("QR 需要 L/M/Q/H、正模块大小和非负边框"));
        }
        hints.ErrorCorrection = Some(level);
        if !opts.data.is_ascii() {
            hints.CharacterSet = Some("UTF-8".into());
        }
        opts.draw_text = false;
    } else if !positive(opts.module_width) || !positive(opts.module_height) {
        return Err(Error::argument("一维码模块宽度和高度须为 1 至 1000000"));
    }
    let encoded = match kind {
        Format::EAN_13 => ean(opts.data, 13)?,
        Format::EAN_8 => ean(opts.data, 8)?,
        Format::CODE_128 if !opts.data.is_ascii() || opts.data.len() > 80 => {
            return Err(Error::argument("Code128 需要 1 至 80 个 ASCII 字符"));
        }
        Format::CODE_128 | Format::CODE_39 | Format::QR_CODE => opts.data.to_owned(),
        _ => return Err(Error::argument("Micro QR 和 rMQR 仅支持读取")),
    };
    let matrix = if kind == Format::CODE_39 {
        code39(&encoded)?
    } else {
        MultiFormatWriter
            .encode_with_hints(&encoded, &kind, 0, 0, &hints)
            .map_err(Error::argument)?
    };
    let modules = matrix.getWidth() as usize;
    let (width, height) = if kind == Format::QR_CODE {
        let side = (modules + 2 * opts.border) * opts.module_size;
        (side, side)
    } else {
        let bars = (modules + 20) * opts.module_width;
        if opts.draw_text {
            (bars.max(7 * encoded.len() + 20), opts.module_height + 40)
        } else {
            (bars, opts.module_height + 20)
        }
    };
    if width > 16384 || height > 16384 || width * height > 50_000_000 {
        return Err(Error {
            limit: true,
            ..Error::argument("条码单边最多 16384，最多 5000 万像素")
        });
    }
    let working_bytes = 2 * width * height + (1 << 20);
    Ok(Plan {
        width,
        height,
        working_bytes,
        options: opts,
        encoded,
        matrix,
    })
}

impl Plan<'_> {
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn render(&self, cancel: &Cancel) -> Result<Vec<u8>> {
        check(cancel)?;
        let opt = &self.options;
        let width = self.width;
        let mut img = vec![255; width * self.height];
        let cols = self.matrix.getWidth() as usize;
        let (sx, sy, top) = if opt.symbology == "qr" {
            (
                opt.module_size,
                opt.module_size,
                opt.border * opt.module_size,
            )
        } else {
            (opt.module_width, opt.module_height, 10)
        };
        let left = (width - cols * sx) / 2;
        for y in 0..self.matrix.getHeight() {
            check(cancel)?;
            let offset = (top + y as usize * sy) * width;
            for x in 0..self.matrix.getWidth() {
                if self.matrix.get(x, y) {
                    let i = offset + left + x as usize * sx;
                    img[i..i + sx].fill(0);
                }
            }
            for row in 1..sy {
                img.copy_within(offset..offset + width, offset + row * width);
            }
        }
        if opt.draw_text {
            let start = (width - self.encoded.len() * 7) / 2;
            for (i, ch) in self.encoded.bytes().enumerate() {
                let glyph = if (32..=126).contains(&ch) {
                    ch - 32
                } else {
                    95
                };
                for (j, &bits) in font::GLYPHS[glyph as usize].iter().enumerate() {
                    let pos = (15 + sy + j) * width + start + 7 * i;
                    for x in 0..6 {
                        if bits & (1 << x) != 0 {
                            img[pos + x] = 0;
                        }
                    }
                }
            }
        }
        Ok(img)
    }

    pub fn write(&self, path: &Path, replace: bool, cancel: &Cancel) -> Result<Value> {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            return Err(Error::argument("条码输出必须为 PNG"));
        }
        let target = Target::new_output(path, replace)?;
        let gray = self.render(cancel)?;
        let mut tmp = target.stage()?;
        let (w, h) = (self.width as u32, self.height as u32);
        let mut enc = png::Encoder::new(tmp.as_file_mut(), w, h);
        enc.set_color(png::ColorType::Grayscale);
        let failure = |e: png::EncodingError| Error::new("E_FILE_WRITE", e);
        let mut writer = enc.write_header().map_err(failure)?;
        writer.write_image_data(&gray).map_err(failure)?;
        writer.finish().map_err(failure)?;
        check(cancel)?;
        let mut reader = png::Decoder::new(BufReader::new(tmp.reopen()?))
            .read_info()
            .map_err(Error::read)?;
        let mut pixels = vec![0; gray.len()];
        let frame = reader.next_frame(&mut pixels).map_err(Error::read)?;
        reader.finish().map_err(Error::read)?;
        if (frame.width, frame.height) != (w, h) || pixels != gray {
            return Err(Error::new("E_FILE_WRITE", "条码 PNG 校验失败"));
        }
        let size = tmp.as_file().metadata()?.len();
        let opt = &self.options;
        let mut v = json!({
            "schema_version": "itb.barcode.generate.v1",
            "symbology": opt.symbology,
            "data": opt.data,
            "encoded_text": self.encoded,
            "draw_text": opt.draw_text,
            "output": {
                "path": path.to_string_lossy(),
                "format": "png", "width": w, "height": h,
                "size_bytes": size,
            },
        });
        if opt.symbology == "qr" {
            v["error_correction"] = json!(opt.error_correction.trim().to_ascii_uppercase());
            v["module_size"] = json!(opt.module_size);
            v["border"] = json!(opt.border);
        }
        target.commit(tmp, cancel)?;
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options<'a>(symbology: &'a str, data: &'a str) -> Options<'a> {
        Options {
            symbology,
            data,
            error_correction: "M",
            module_size: 10,
            border: 4,
            draw_text: true,
            module_width: 2,
            module_height: 80,
        }
    }
    #[test]
    fn checks_and_bounds_precede_allocation() {
        let barcode = plan(options("ean13", "690123456789")).unwrap();
        assert_eq!(barcode.encoded, "6901234567892");
        assert_eq!(barcode.size(), (230, 120));
        assert!(plan(options("ean13", "6901234567890")).is_err());
        assert!(plan(options("code39", "lower")).is_err());
        assert!(plan(options("code128", &"1".repeat(81))).is_err());
        assert!(
            plan(Options {
                border: 1_000_000,
                ..options("qr", "abc")
            })
            .is_err()
        );
    }

    #[test]
    fn long_code39_and_cancelled_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("code.png");
        let text = "A".repeat(90);
        let code = plan(options("code39", &text)).unwrap();
        assert_eq!(code.size(), (2430, 120));
        let cancel = Cancel::new(false);
        code.write(&path, false, &cancel).unwrap();
        assert_eq!(
            decode(&path, &["code39"], &cancel).unwrap()["codes"][0]["text"],
            text
        );
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            code.write(&path, true, &Cancel::new(true))
                .unwrap_err()
                .code,
            "E_CANCELLED"
        );
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}
