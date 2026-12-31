//! JPEG transcoding and verification use the same strict, full-resolution decoder.
use crate::{
    Cancel, Error, Result, check,
    image::{self, Format, Header, Raster},
};
use std::{
    fs::File,
    io::{Read, Seek, Write},
};
use zenjpeg::encoder::{
    BytesEncoder, ChromaSubsampling, EncoderConfig, MozjpegTables, PixelLayout, QuantTableConfig,
    QuantTablePreset, YCbCrPlanes,
};
use zune_jpeg::{RawImcuRowStatus, ScanlineReadStatus, ScanlineStatus};

struct Stop<'a>(&'a Cancel);
impl enough::Stop for Stop<'_> {
    fn check(&self) -> std::result::Result<(), enough::StopReason> {
        check(self.0).map_err(|_| enough::StopReason::Cancelled)
    }
}

fn config(quality: u8, gray: bool) -> Result<EncoderConfig> {
    if !(1..=100).contains(&quality) {
        return Err(Error::argument("JPEG 质量范围为 1–100"));
    }
    let tables = MozjpegTables::generate_ex(quality, QuantTablePreset::JpegAnnexK, true);
    let cfg = if gray {
        EncoderConfig::grayscale(quality)
    } else {
        EncoderConfig::ycbcr(quality, ChromaSubsampling::Quarter)
    };
    Ok(cfg
        .progressive(true)
        .auto_optimize(false)
        .aq_enabled(false)
        .deringing(false)
        .separate_chroma_tables(false)
        .quant_table_config(QuantTableConfig::Custom(tables)))
}

fn encoder((w, h): (usize, usize), quality: u8, layout: PixelLayout) -> Result<BytesEncoder> {
    config(quality, layout == PixelLayout::Gray8Srgb)?
        .encode_from_bytes(w as u32, h as u32, layout)
        .map_err(|e| Error::new("E_INTERNAL", e))
}

fn push(encoder: &mut BytesEncoder, bytes: &[u8], cancel: &Cancel) -> Result<()> {
    let pushed = encoder.push_packed(bytes, Stop(cancel));
    check(cancel)?;
    pushed.map_err(|e| Error::new("E_INTERNAL", e))
}

fn finish(encoder: BytesEncoder, out: &mut File, cancel: &Cancel) -> Result<()> {
    check(cancel)?;
    encoder
        .finish_to(out)
        .map_err(|e| Error::new("E_FILE_WRITE", e))?;
    check(cancel)
}

// A progressive input and a progressive output each require a full set of DCT
// coefficients. Stage only the visible samples in MCU-row order so the decoder
// can be dropped before the encoder is allocated. Keep each plane separate
// so EXIF transforms need at most one plane at a time.
struct Bands {
    data: [tempfile::SpooledTempFile; 3],
    cols: usize,
    rows: usize,
    gray: bool,
}

pub(crate) type Raw<'a, 'b> = zune_jpeg::RawDecodeSession<'a, std::io::BufReader<&'b mut File>>;

// Rotate the actual sample grid, not a full RGB raster. Keep one byte
// per sample of a single component plus a narrow strip for the transpose.
fn orient_plane(
    f: &mut tempfile::SpooledTempFile,
    w: usize,
    h: usize,
    orientation: u32,
    cancel: &Cancel,
) -> Result<()> {
    check(cancel)?;
    let mut src = vec![0; w * h];
    f.read_exact(&mut src)?;
    f.rewind()?;
    check(cancel)?;
    if !(5..=8).contains(&orientation) {
        match orientation {
            2 => src.chunks_exact_mut(w).for_each(<[u8]>::reverse),
            3 => src.reverse(),
            4 => {
                src.reverse();
                src.chunks_exact_mut(w).for_each(<[u8]>::reverse);
            }
            _ => return Err(Error::read("EXIF 方向无效")),
        }
        return f.write_all(&src).map_err(Error::write);
    }
    let mut strip = vec![0; h * 16];
    let reverse_x = matches!(orientation, 6 | 7);
    let reverse_y = matches!(orientation, 7 | 8);
    for start in (0..w).step_by(16) {
        check(cancel)?;
        let n = (w - start).min(16);
        let left = if reverse_y { w - start - n } else { start };
        let dst = &mut strip[..h * n];
        for (y, row) in src.chunks_exact(w).enumerate() {
            let x = if reverse_x { h - 1 - y } else { y };
            for (i, &b) in row[left..left + n].iter().enumerate() {
                let j = if reverse_y { n - 1 - i } else { i };
                dst[j * h + x] = b;
            }
        }
        f.write_all(dst).map_err(Error::write)?;
    }
    Ok(())
}

impl Bands {
    fn read(mut raw: Raw<'_, '_>, info: &Header, cancel: &Cancel) -> Result<Option<Self>> {
        let layout = raw
            .layout()
            .ok_or_else(|| Error::read("JPEG 分量布局无效"))?;
        let gray = info.color == "Gray";
        let cols = layout[0].horizontal_sampling_factor;
        let rows = layout[0].vertical_sampling_factor;
        let standard = if gray {
            raw.num_components() == Some(1) && (cols, rows) == (1, 1)
        } else {
            info.color == "YCbCr"
                && raw.component_ids().as_deref() == Some(&[1, 2, 3])
                && matches!((cols, rows), (2, 2) | (2, 1) | (1, 1))
                && layout[1..3]
                    .iter()
                    .all(|p| p.horizontal_sampling_factor == 1 && p.vertical_sampling_factor == 1)
        };
        if !standard {
            return Ok(None);
        }
        // Flipping a partial chroma group shifts its sample centre. Keep the RGB
        // path for rotations where a reversed axis has an unpaired edge.
        if (!info.w.is_multiple_of(cols) && matches!(info.orientation, 2 | 3 | 7 | 8))
            || (!info.h.is_multiple_of(rows) && matches!(info.orientation, 3 | 4 | 6 | 7))
        {
            return Ok(None);
        }
        let count = if gray { 1 } else { 3 };
        let size: usize = layout[..count].iter().map(|p| p.width * p.height).sum();
        let threshold = if size > 1 << 20 { 0 } else { 1 << 20 };
        let mut data = std::array::from_fn(|_| tempfile::spooled_tempfile(threshold));
        read_rows(&mut raw, cancel, |planes, n| {
            for (i, p) in planes.iter().enumerate() {
                if i > 0 && n[i] != n[0].div_ceil(rows) {
                    return Err(Error::read("JPEG 色度分量高度异常"));
                }
                data[i]
                    .write_all(&p[..n[i] * layout[i].width])
                    .map_err(Error::write)?;
            }
            Ok(())
        })?;

        Ok(Some(Self {
            data,
            cols,
            rows,
            gray,
        }))
    }

    fn encode(mut self, info: &Header, quality: u8, out: &mut File, cancel: &Cancel) -> Result<()> {
        for (i, f) in self
            .data
            .iter_mut()
            .take(if self.gray { 1 } else { 3 })
            .enumerate()
        {
            f.rewind()?;
            if info.orientation != 1 {
                let w = if i == 0 {
                    info.w
                } else {
                    info.w.div_ceil(self.cols)
                };
                let h = if i == 0 {
                    info.h
                } else {
                    info.h.div_ceil(self.rows)
                };
                orient_plane(f, w, h, info.orientation, cancel)?;
                f.rewind()?;
            }
        }
        let (w, h) = info.size();
        if matches!(info.orientation, 5..=8) {
            std::mem::swap(&mut self.cols, &mut self.rows);
        }
        if self.gray {
            let mut enc = encoder((w, h), quality, PixelLayout::Gray8Srgb)?;
            let mut bytes = vec![0; 16 * w];
            for y in (0..h).step_by(16) {
                let band = &mut bytes[..(h - y).min(16) * w];
                self.data[0].read_exact(band)?;
                push(&mut enc, band, cancel)?;
            }
            return finish(enc, out, cancel);
        }
        let mut enc = config(quality, false)?
            .encode_from_ycbcr_planar(w as u32, h as u32)
            .map_err(|e| Error::new("E_INTERNAL", e))?;
        let band = self.rows * 8;
        let mut bytes = vec![0; band * w];
        let subsampled = self.rows == 2 && self.cols == 2;
        let chroma_stride = if subsampled { w.div_ceil(2) } else { w };
        let chroma_len = chroma_stride * if subsampled { band / 2 } else { band };
        let mut samples = [
            vec![0.; band * w],
            vec![0.; chroma_len],
            vec![0.; chroma_len],
        ];
        for y in (0..h).step_by(band) {
            check(cancel)?;
            let n = (h - y).min(band);
            for (i, dst) in samples.iter_mut().enumerate() {
                let width = if i == 0 { w } else { w.div_ceil(self.cols) };
                let height = if i == 0 { n } else { n.div_ceil(self.rows) };
                let src = &mut bytes[..width * height];
                self.data[i].read_exact(src)?;
                // zenjpeg 0.9.1 adds 128 to all three input planes, including Y.
                if i != 0 && self.rows == 2 && !subsampled {
                    // Transposed 4:2:2 has half-height, full-width chroma.
                    for (y, row) in dst.chunks_exact_mut(w).take(n).enumerate() {
                        for (val, &byte) in row.iter_mut().zip(src[y / 2 * w..].iter()) {
                            *val = f32::from(byte) - 128.;
                        }
                    }
                } else if i != 0 && self.cols == 2 && !subsampled {
                    // The full-resolution API handles vertical reduction for 4:2:2.
                    for (line, input) in dst.chunks_exact_mut(w).zip(src.chunks_exact(width)) {
                        for (x, val) in line.iter_mut().enumerate() {
                            *val = f32::from(input[x / 2]) - 128.;
                        }
                    }
                } else {
                    for (val, &byte) in dst.iter_mut().zip(src.iter()) {
                        *val = f32::from(byte) - 128.;
                    }
                }
            }
            let planes = YCbCrPlanes {
                y: &samples[0],
                y_stride: w,
                cb: &samples[1],
                cb_stride: chroma_stride,
                cr: &samples[2],
                cr_stride: chroma_stride,
            };
            let result = if subsampled {
                enc.push_subsampled(&planes, n, Stop(cancel))
            } else {
                enc.push(&planes, n, Stop(cancel))
            };
            check(cancel)?;
            result.map_err(|e| Error::new("E_INTERNAL", e))?;
        }
        drop(samples);
        drop(bytes);
        drop(self);
        check(cancel)?;
        enc.finish_to(out)
            .map_err(|e| Error::new("E_FILE_WRITE", e))?;
        check(cancel)
    }
}

pub(crate) fn transcode(
    file: &mut File,
    info: &Header,
    quality: u8,
    out: &mut File,
    cancel: &Cancel,
) -> Result<()> {
    check(cancel)?;
    if info.format != Format::Jpeg {
        return Err(Error::unsupported("需要 JPEG 输入"));
    }
    file.rewind()?;
    let mut decoder = image::jpeg(file);
    decoder.decode_headers().map_err(Error::read)?;
    if decoder.output_dimensions() != Some((info.w, info.h)) {
        return Err(Error::read("JPEG 解码尺寸不一致"));
    }
    let rgb_encoder = || encoder(info.size(), quality, PixelLayout::Rgb8Srgb);
    let buffered = decoder.buffers_all_coefficients() == Some(true);
    if info.orientation != 1 || buffered {
        if buffered && let Some(bands) = Bands::read(decoder.raw_output(), info, cancel)? {
            drop(decoder);
            return bands.encode(info, quality, out, cancel);
        }
        // Keep baseline rotations, misaligned chroma and unusual layouts on the RGB path.
        drop(decoder);
        let pixels = image::rgb(file, info, cancel)?;
        check(cancel)?;
        let mut enc = rgb_encoder()?;
        push(&mut enc, &pixels, cancel)?;
        drop(pixels);
        return finish(enc, out, cancel);
    }
    let mut enc = rgb_encoder()?;
    let mut reader = decoder.scanline_output();
    let stride = info.w * 3;
    if reader.start().map_err(Error::read)? != ScanlineStatus::Ready
        || reader.output_row_bytes() != Some(stride)
        || reader.output_height() != Some(info.h)
    {
        return Err(Error::read("JPEG 解码尺寸不一致"));
    }
    let mut batch = vec![0; stride * info.h.min(32)];
    while reader.output_scanline() < info.h {
        check(cancel)?;
        match reader
            .read_scanlines(&mut batch, stride)
            .map_err(Error::read)?
        {
            ScanlineReadStatus::RowsProcessed { rows } if rows > 0 => {
                push(&mut enc, &batch[..rows * stride], cancel)?
            }
            _ => return Err(Error::read("JPEG 像素数据不完整")),
        }
    }
    if reader.output_scanline() != info.h
        || reader.finish().map_err(Error::read)? != ScanlineStatus::Complete
    {
        return Err(Error::read("JPEG 数据不完整"));
    }
    finish(enc, out, cancel)
}

// The caller has already composited alpha onto the selected background.
pub(crate) fn encode(im: &Raster, quality: u8, out: &mut File, cancel: &Cancel) -> Result<()> {
    check(cancel)?;
    if im.w.checked_mul(im.h).and_then(|n| n.checked_mul(4)) != Some(im.rgba.len()) {
        return Err(Error::new("E_INTERNAL", "JPEG 输入像素缓冲与尺寸不一致"));
    }
    let mut enc = encoder((im.w, im.h), quality, PixelLayout::Rgba8Srgb)?;
    push(&mut enc, &im.rgba, cancel)?;
    finish(enc, out, cancel)
}

// Fully reconstruct every stored sample, including both chroma planes. In
// zune-jpeg 0.5.19 RGB scanline output retains an extra progressive scan
// checkpoint. Raw iMCU output needs only one set of coefficient buffers.
pub(crate) fn verify(file: &mut File, info: &Header, cancel: &Cancel) -> Result<()> {
    check(cancel)?;
    file.rewind()?;
    let mut decoder = image::jpeg(file);
    decoder.decode_headers().map_err(Error::read)?;
    if decoder.output_dimensions() != Some((info.w, info.h)) {
        return Err(Error::read("暂存 JPEG 的尺寸不符"));
    }
    let mut raw = decoder.raw_output();
    read_rows(&mut raw, cancel, |_, _| Ok(()))
}

pub(crate) fn read_rows(
    raw: &mut Raw<'_, '_>,
    cancel: &Cancel,
    mut consume: impl FnMut(&[&mut [u8]], &[usize]) -> Result<()>,
) -> Result<()> {
    raw.set_input_complete();
    let layout = raw
        .layout()
        .ok_or_else(|| Error::read("JPEG 分量布局无效"))?;
    let count = raw
        .num_components()
        .ok_or_else(|| Error::read("JPEG 分量数无效"))?;
    let layout = &layout[..count];
    let strides: Vec<_> = layout.iter().map(|p| p.width).collect();
    let mut remaining: Vec<_> = layout.iter().map(|p| p.height).collect();
    let mut storage: Vec<_> = layout
        .iter()
        .map(|p| vec![0; p.width * p.vertical_sampling_factor * 8])
        .collect();
    let mut planes: Vec<_> = storage.iter_mut().map(Vec::as_mut_slice).collect();
    loop {
        check(cancel)?;
        match raw
            .decode_next_imcu_row(&mut planes, &strides)
            .map_err(Error::read)?
        {
            RawImcuRowStatus::RowReady { rows_written } => {
                for (left, n) in remaining.iter_mut().zip(rows_written) {
                    *left = left
                        .checked_sub(n)
                        .ok_or_else(|| Error::read("JPEG 分量高度异常"))?;
                }
                consume(&planes, &rows_written)?;
            }
            RawImcuRowStatus::Complete if remaining.iter().all(|&n| n == 0) => {
                return check(cancel);
            }
            _ => return Err(Error::read("JPEG 像素数据不完整")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempfile;

    #[test]
    fn component_orientation_matches_raster_for_partial_strips() {
        let cancel = Cancel::new(false);
        for (w, h) in [(1, 3), (16, 9), (35, 49)] {
            let src: Vec<_> = (0..w * h).map(|i| (i % 251) as u8).collect();
            for orientation in 2..=8 {
                let header = Header {
                    format: Format::Jpeg,
                    w,
                    h,
                    color: "Gray",
                    alpha: false,
                    orientation,
                    depth: 8,
                };
                let expected = image::orient(&src, &header, 1, &cancel).unwrap();
                let mut f = tempfile::spooled_tempfile(256);
                f.write_all(&src).unwrap();
                f.rewind().unwrap();
                orient_plane(&mut f, w, h, orientation, &cancel).unwrap();
                f.rewind().unwrap();
                let mut actual = Vec::new();
                f.read_to_end(&mut actual).unwrap();
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn readback_checks_every_plane_and_rejects_truncation() {
        let cancel = Cancel::new(false);
        let mut file = tempfile().unwrap();
        let im = Raster {
            w: 37,
            h: 33,
            rgba: [45, 119, 196, 255].repeat(37 * 33),
        };
        encode(&im, 80, &mut file, &cancel).unwrap();
        let mut info = image::header(&mut file).unwrap();
        assert_eq!(info.size(), (im.w, im.h));
        verify(&mut file, &info, &cancel).unwrap();
        let rgb = image::rgb(&mut file, &info, &cancel).unwrap();
        for pixel in rgb.as_chunks::<3>().0 {
            assert!(pixel.iter().zip(&im.rgba).all(|(a, b)| a.abs_diff(*b) <= 3));
        }
        assert_eq!(
            verify(&mut file, &info, &Cancel::new(true))
                .unwrap_err()
                .code,
            "E_CANCELLED"
        );
        info.w += 1;
        assert_eq!(
            verify(&mut file, &info, &cancel).unwrap_err().code,
            "E_FILE_READ"
        );
        info.w -= 1;
        let size = file.metadata().unwrap().len();
        for len in [size - 1, size - 2, size * 3 / 4] {
            file.set_len(len).unwrap();
            assert_eq!(
                verify(&mut file, &info, &cancel).unwrap_err().code,
                "E_FILE_READ"
            );
        }
    }
}
