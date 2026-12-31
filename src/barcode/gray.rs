//! Decode directly into the single Gray8 plane scanned by rxing. Do not
//! allocate a full RGBA canvas alongside a full sized PNG or JPEG decoder.
use crate::{
    Cancel, Error, Result, check,
    image::{self, Format, Header},
};
use std::{
    fs::File,
    io::{Read, Seek, Write},
};

const STRIP_ROWS: usize = 32;

fn luma(r: u8, g: u8, b: u8, a: u8) -> u8 {
    let channel = |c: u8| u32::from(c) * 257 * u32::from(a) / 255 + u32::from(255 - a) * 257;
    (((299 * channel(r) + 587 * channel(g) + 114 * channel(b) + 500) / 1000) >> 8) as u8
}

fn append_rgb(gray: &mut Vec<u8>, data: &[u8], alpha: bool) {
    if alpha {
        gray.extend(
            data.as_chunks::<4>()
                .0
                .iter()
                .map(|&[r, g, b, a]| luma(r, g, b, a)),
        );
    } else {
        gray.extend(
            data.as_chunks::<3>()
                .0
                .iter()
                .map(|&[r, g, b]| luma(r, g, b, 255)),
        );
    }
}

fn packed(data: &[u8], info: &Header, alpha: bool, cancel: &Cancel) -> Result<Vec<u8>> {
    let stride = info.w * if alpha { 4 } else { 3 };
    if data.len() != stride * info.h {
        return Err(Error::read("条码像素数错误"));
    }
    let mut gray = Vec::with_capacity(info.w * info.h);
    if info.orientation == 1 {
        for row in data.chunks_exact(stride) {
            check(cancel)?;
            append_rgb(&mut gray, row, alpha);
        }
    } else {
        gray.resize(info.w * info.h, 0);
        let mut strip = Vec::with_capacity(info.w * STRIP_ROWS);
        for (i, part) in data.chunks(stride * STRIP_ROWS).enumerate() {
            check(cancel)?;
            strip.clear();
            append_rgb(&mut strip, part, alpha);
            place_strip(&mut gray, &strip, i * STRIP_ROWS, info)?;
        }
    }
    Ok(gray)
}

fn png(file: &mut File, info: &Header, cancel: &Cancel) -> Result<Vec<u8>> {
    use png::{ColorType, InterlaceInfo};
    let mut reader = image::png_reader(file)?;
    let (kind, depth) = reader.output_color_type();
    if depth != png::BitDepth::Eight || kind == ColorType::Indexed {
        return Err(Error::read("无法展开条码 PNG 像素"));
    }
    let (w, h) = info.size();
    let mut gray = vec![0; w * h];
    let mut row = Vec::with_capacity(w);
    let mut offset = 0;
    while let Some(input) = reader.next_interlaced_row().map_err(Error::read)? {
        check(cancel)?;
        row.clear();
        let data = input.data();
        match kind {
            ColorType::Grayscale => row.extend_from_slice(data),
            ColorType::GrayscaleAlpha => row.extend(
                data.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&[v, a]| luma(v, v, v, a)),
            ),
            ColorType::Rgb | ColorType::Rgba => append_rgb(&mut row, data, kind == ColorType::Rgba),
            _ => unreachable!(),
        }
        match input.interlace() {
            InterlaceInfo::Null(_) => gray[offset..offset + row.len()].copy_from_slice(&row),
            InterlaceInfo::Adam7(pass) => png::expand_interlaced_row(&mut gray, w, &row, pass, 8),
        }
        offset += row.len();
    }
    reader.finish().map_err(Error::read)?;
    if offset != gray.len() {
        return Err(Error::read("PNG 条码像素数据不完整"));
    }
    Ok(gray)
}

fn jpeg(file: &mut File, info: &Header, cancel: &Cancel) -> Result<Vec<u8>> {
    let mut decoder = image::jpeg_with_limit(file, image::BARCODE_SIDE);
    decoder.decode_headers().map_err(Error::read)?;
    if decoder.output_dimensions() != Some((info.w, info.h)) {
        return Err(Error::read("JPEG 条码解码尺寸不一致"));
    }
    // JPEG lossless has no raw iMCU interface. It also does not need
    // the progressive DCT coefficient store.
    if decoder.info().is_some_and(|image| image.sof.is_lossless()) {
        let rgb = decoder.decode().map_err(Error::read)?;
        return packed(&rgb, info, false, cancel);
    }
    let buffered = decoder.buffers_all_coefficients() == Some(true);
    let mut raw = decoder.raw_output();
    let count = raw
        .num_components()
        .ok_or_else(|| Error::read("JPEG 条码分量数无效"))?;
    let layout = raw
        .layout()
        .ok_or_else(|| Error::read("JPEG 条码分量布局无效"))?;
    let rgb = info.color == "RGB";
    if layout[..if rgb { count } else { 1 }]
        .iter()
        .any(|component| component.width != info.w || component.height != info.h)
    {
        return Err(Error::unsupported("JPEG 条码的分量尺寸不受支持"));
    }
    // Each buffered component keeps two bytes per sample until the final row.
    // Stage just the visible luma when the coefficients alone exceed 256 MiB.
    // A 64 Mi pixel 4:4:4 scan then needs no simultaneous 64 MiB Gray8 plane.
    let samples: usize = layout[..count].iter().map(|p| p.width * p.height).sum();
    let mut staged = (buffered && samples > 128 << 20)
        .then(tempfile::tempfile)
        .transpose()
        .map_err(Error::write)?;
    let size = info.w * info.h;
    let mut gray = if staged.is_none() {
        vec![0; size]
    } else {
        Vec::new()
    };
    let mut converted = Vec::new();
    let mut y0 = 0;
    crate::jpeg::read_rows(&mut raw, cancel, |planes, n| {
        let len = n[0] * info.w;
        // Validate all components but keep only Y for full-range YCbCr.
        // Convert true RGB JPEG samples into a reusable luma strip.
        let strip = if rgb {
            if count != 3 || n[1] != n[0] || n[2] != n[0] {
                return Err(Error::read("JPEG 彩色条码分量不一致"));
            }
            converted.clear();
            converted.extend((0..len).map(|i| luma(planes[0][i], planes[1][i], planes[2][i], 255)));
            &converted[..]
        } else {
            &planes[0][..len]
        };
        if let Some(f) = &mut staged {
            f.write_all(strip).map_err(Error::write)?;
        } else {
            place_strip(&mut gray, strip, y0, info)?;
        }
        y0 += n[0];
        Ok(())
    })?;
    if let Some(mut f) = staged {
        drop(raw);
        drop(decoder);
        f.rewind()?;
        // macOS may cache an entire freed DCT plane. Request its size class
        // so Gray8 can reuse that memory. Only initialize the visible pixels.
        // Failure of this optional reservation falls back to a normal resize.
        #[cfg(target_os = "macos")]
        let _ = gray.try_reserve_exact(info.w.next_multiple_of(8) * info.h.next_multiple_of(8) * 2);
        gray.resize(size, 0);
        let mut strip = vec![0; info.w * STRIP_ROWS];
        for y in (0..info.h).step_by(STRIP_ROWS) {
            check(cancel)?;
            let data = &mut strip[..info.w * (info.h - y).min(STRIP_ROWS)];
            f.read_exact(data)?;
            place_strip(&mut gray, data, y, info)?;
        }
    }
    Ok(gray)
}

// Transpose a strip at a time so the data for one destination row stays hot.
fn place_strip(dst: &mut [u8], src: &[u8], y0: usize, info: &Header) -> Result<()> {
    let (w, h) = (info.w, info.h);
    match info.orientation {
        1 => dst[y0 * w..y0 * w + src.len()].copy_from_slice(src),
        2..=4 => {
            for (i, row) in src.chunks_exact(w).enumerate() {
                let y = if info.orientation == 2 {
                    y0 + i
                } else {
                    h - 1 - y0 - i
                };
                let out = &mut dst[y * w..(y + 1) * w];
                out.copy_from_slice(row);
                if info.orientation != 4 {
                    out.reverse();
                }
            }
        }
        5..=8 => {
            let reverse_x = matches!(info.orientation, 6 | 7);
            let reverse_y = matches!(info.orientation, 7 | 8);
            let rows = src.len() / w;
            let left = if reverse_x { h - y0 - rows } else { y0 };
            for (j, row) in dst.chunks_exact_mut(h).enumerate() {
                let x = if reverse_y { w - j - 1 } else { j };
                let out = &mut row[left..left + rows];
                for (v, line) in out.iter_mut().zip(src.chunks_exact(w)) {
                    *v = line[x];
                }
                if reverse_x {
                    out.reverse();
                }
            }
        }
        _ => return Err(Error::read("EXIF 方向无效")),
    }
    Ok(())
}

pub(super) fn read(file: &mut File, info: Header, cancel: &Cancel) -> Result<Vec<u8>> {
    check(cancel)?;
    file.rewind()?;
    match info.format {
        Format::Png => png(file, &info, cancel),
        Format::Jpeg => jpeg(file, &info, cancel),
        Format::Webp => {
            // Apply EXIF to the single-channel result, not to whole RGBA images.
            let mut gray = vec![0; info.w * info.h];
            let mut strip = Vec::new();
            crate::webp::read_strips(file, &info, cancel, |y, data, alpha| {
                strip.clear();
                append_rgb(&mut strip, data, alpha);
                place_strip(&mut gray, &strip, y, &info)
            })?;
            Ok(gray)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_strips_match_full_raster_for_all_orientations() {
        let cancel = Cancel::new(false);
        for (w, h) in [(1, 7), (3, 1), (37, 65)] {
            let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i % 251) as u8).collect();
            let mut gray = Vec::new();
            append_rgb(&mut gray, &rgba, true);
            for orientation in 1..=8 {
                let info = Header {
                    format: Format::Webp,
                    w,
                    h,
                    color: "RGBA",
                    alpha: true,
                    orientation,
                    depth: 8,
                };
                assert_eq!(
                    packed(&rgba, &info, true, &cancel).unwrap(),
                    image::orient(&gray, &info, 1, &cancel).unwrap()
                );
            }
        }
    }
}
