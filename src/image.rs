//! Static decoder for JPEG, PNG and WebP. Do not silently take an animation's first frame.
use crate::{Cancel, Error, Result, check};
use std::{
    fs::File,
    io::{BufReader, Read, Seek},
};
use zune_core::{colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::JpegDecoder;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Jpeg,
    Png,
    Webp,
}
impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => ".jpg",
            Self::Png => ".png",
            Self::Webp => ".webp",
        }
    }
    pub fn matches(self, ext: &str) -> bool {
        ext.eq_ignore_ascii_case(self.ext())
            || self == Self::Jpeg && ext.eq_ignore_ascii_case(".jpeg")
    }
}

#[derive(Debug)]
pub struct Header {
    pub format: Format,
    pub w: usize,
    pub h: usize,
    pub color: &'static str,
    pub alpha: bool,
    pub orientation: u32,
    pub depth: u8,
}

impl Header {
    pub fn size(&self) -> (usize, usize) {
        if matches!(self.orientation, 5..=8) {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        }
    }
    fn admit(&self) -> Result<()> {
        if self.w == 0
            || self.h == 0
            || self.w > 16384
            || self.h > 16384
            || self.w * self.h > 50_000_000
        {
            return Err(Error::limit("尺寸超限，单边最多 16384，最多 5000 万像素"));
        }
        Ok(())
    }
}

pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

pub(crate) fn jpeg(file: &mut File) -> JpegDecoder<BufReader<&mut File>> {
    jpeg_with_limit(file, 16384)
}

pub(crate) fn jpeg_with_limit(file: &mut File, side: usize) -> JpegDecoder<BufReader<&mut File>> {
    let opts = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(side)
        .set_max_height(side)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    JpegDecoder::new_with_options(BufReader::new(file), opts)
}

pub(crate) fn png_reader(file: &mut File) -> Result<png::Reader<BufReader<&mut File>>> {
    png_reader_with_profile(file, false)
}

fn png_reader_with_profile(
    file: &mut File,
    profile: bool,
) -> Result<png::Reader<BufReader<&mut File>>> {
    let mut d = png::Decoder::new(BufReader::new(file));
    d.set_ignore_text_chunk(true);
    d.set_ignore_iccp_chunk(!profile);
    d.set_transformations(png::Transformations::normalize_to_color8());
    d.read_info().map_err(Error::read)
}

pub fn header(file: &mut File) -> Result<Header> {
    let header = read_header(file, 16384)?;
    header.admit()?;
    Ok(header)
}

pub(crate) const BARCODE_SIDE: usize = 32768;

pub(crate) fn barcode_header(file: &mut File) -> Result<Header> {
    let info = read_header(file, u16::MAX as usize)?;
    if info.w == 0
        || info.h == 0
        || info.w > BARCODE_SIDE
        || info.h > BARCODE_SIDE
        || info.w * info.h > 64 << 20
    {
        return Err(Error::unsupported(
            "条码解码单边最多 32768 像素，总计最多 64 Mi 像素",
        ));
    }
    Ok(info)
}

fn read_header(file: &mut File, side: usize) -> Result<Header> {
    file.rewind()?;
    let mut buf = [0; 8];
    file.read_exact(&mut buf)?;
    file.rewind()?;
    let header = if buf.starts_with(&[255, 216, 255]) {
        let mut d = jpeg_with_limit(file, side);
        d.decode_headers().map_err(Error::read)?;
        let i = d.info().ok_or_else(|| Error::read("JPEG 文件头不完整"))?;
        let orientation = match d.exif() {
            Some(bytes) => {
                let exif = exif::Reader::new()
                    .read_raw(bytes.clone())
                    .map_err(Error::read)?;
                exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
                    .and_then(|field| field.value.get_uint(0))
                    .unwrap_or(1)
            }
            None => 1,
        };
        let color = match d.input_colorspace() {
            Some(ColorSpace::Luma) => "Gray",
            Some(ColorSpace::RGB) => "RGB",
            Some(ColorSpace::YCbCr) => "YCbCr",
            _ => return Err(Error::unsupported("仅支持灰度和三通道 JPEG")),
        };
        Header {
            format: Format::Jpeg,
            w: i.width.into(),
            h: i.height.into(),
            color,
            alpha: false,
            orientation,
            depth: 8,
        }
    } else if buf == *b"\x89PNG\r\n\x1a\n" {
        let r = png_reader(file)?;
        let i = r.info();
        if i.animation_control.is_some() {
            return Err(Error::unsupported("需要静图，不能隐式选择 APNG 首帧"));
        }
        let color = match i.color_type {
            png::ColorType::Rgb => "RGB",
            png::ColorType::Rgba => "RGBA",
            png::ColorType::Grayscale => "Gray",
            png::ColorType::GrayscaleAlpha => "Gray+Alpha",
            png::ColorType::Indexed => "Indexed",
        };
        Header {
            format: Format::Png,
            w: i.width as usize,
            h: i.height as usize,
            color,
            alpha: matches!(
                i.color_type,
                png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
            ) || i.trns.is_some(),
            orientation: 1,
            depth: i.bit_depth as u8,
        }
    } else if buf.starts_with(b"RIFF") {
        crate::webp::header(file)?
    } else {
        return Err(Error::unsupported("仅支持静态 JPEG、PNG 和 WebP"));
    };
    Ok(header)
}

pub(crate) fn source_pixel(
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    orientation: u32,
) -> Result<(usize, usize)> {
    Ok(match orientation {
        1 => (x, y),
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, w - 1 - x),
        7 => (h - 1 - y, w - 1 - x),
        8 => (h - 1 - y, x),
        _ => return Err(Error::read("EXIF 方向无效")),
    })
}

pub(crate) fn orient(
    pixels: &[u8],
    header: &Header,
    channels: usize,
    cancel: &Cancel,
) -> Result<Vec<u8>> {
    let (w, h) = header.size();
    if pixels.len() != w * h * channels {
        return Err(Error::read("像素缓冲与尺寸不一致"));
    }
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..h {
        check(cancel)?;
        for x in 0..w {
            let (sx, sy) = source_pixel(x, y, w, h, header.orientation)?;
            let offset = (sy * header.w + sx) * channels;
            out.extend_from_slice(&pixels[offset..offset + channels]);
        }
    }
    Ok(out)
}

pub fn rgb(file: &mut File, info: &Header, cancel: &Cancel) -> Result<Vec<u8>> {
    if info.format != Format::Jpeg {
        return Err(Error::unsupported("此 RGB 解码路径仅支持 JPEG"));
    }
    check(cancel)?;
    file.rewind()?;
    let pixels = jpeg(file).decode().map_err(Error::read)?;
    if pixels.len() != info.w * info.h * 3 {
        return Err(Error::read("JPEG 解码尺寸不一致"));
    }
    if info.orientation == 1 {
        Ok(pixels)
    } else {
        orient(&pixels, info, 3, cancel)
    }
}

// A compressed PNG loses its profile. Transform RGB before quantization.
// Other operations retain their sample-space contract, including 16-bit conversion.
fn rgb_to_srgb(rgba: &mut [u8], width: usize, profile: &[u8], cancel: &Cancel) -> Result<()> {
    use moxcms::{ColorProfile, DataColorSpace, Layout, ParsingOptions};
    let invalid = |_| Error::unsupported("无法将 PNG 的 ICC 颜色转换为 sRGB");
    let src = ColorProfile::new_from_slice_with_options(
        profile,
        ParsingOptions {
            max_profile_size: (4 << 20) + 1,
            max_allowed_clut_size: 4 << 20,
            ..Default::default()
        },
    )
    .map_err(invalid)?;
    if src.color_space != DataColorSpace::Rgb {
        return Err(Error::unsupported("PNG 颜色通道与 ICC 配置不符"));
    }
    let transform = src
        .create_transform_f32(
            Layout::Rgba,
            &ColorProfile::new_srgb(),
            Layout::Rgba,
            Default::default(),
        )
        .map_err(invalid)?;
    // Round only the final RGB values. The 8-bit transform rounds
    // intermediate values on dark colors. Leave alpha unchanged.
    let mut input = vec![0.0; 4 * width];
    let mut output = vec![0.0; 4 * width];
    for pixels in rgba.chunks_exact_mut(input.len()) {
        check(cancel)?;
        for (dst, &src) in input.iter_mut().zip(pixels.iter()) {
            *dst = f32::from(src) / 255.0;
        }
        transform.transform(&input, &mut output).map_err(invalid)?;
        for (dst, src) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(output.as_chunks::<4>().0)
        {
            for i in 0..3 {
                dst[i] = (src[i] * 255.0).round() as u8;
            }
        }
    }
    Ok(())
}

pub fn decode(file: &mut File, info: &Header, cancel: &Cancel) -> Result<Raster> {
    decode_for_write(file, info, false, cancel)
}

pub(crate) fn decode_for_write(
    file: &mut File,
    info: &Header,
    compress_png: bool,
    cancel: &Cancel,
) -> Result<Raster> {
    check(cancel)?;
    let (w, h) = info.size();
    let mut rgba = Vec::new();
    match info.format {
        Format::Webp => {
            file.rewind()?;
            return crate::webp::decode(file, info, cancel);
        }
        Format::Jpeg => {
            rgba.reserve_exact(w * h * 4);
            let pixels = rgb(file, info, cancel)?;
            for p in pixels.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        Format::Png => {
            file.rewind()?;
            let mut reader = png_reader_with_profile(file, compress_png)?;
            let mut buf = vec![
                0;
                reader
                    .output_buffer_size()
                    .filter(|n| *n <= w * h * 4)
                    .ok_or_else(|| Error::read("PNG 缓冲过大"))?
            ];
            let output = reader.next_frame(&mut buf).map_err(Error::read)?;
            reader.finish().map_err(Error::read)?;
            if output.width as usize != w
                || output.height as usize != h
                || output.bit_depth != png::BitDepth::Eight
            {
                return Err(Error::read("PNG 解码尺寸或位深不一致"));
            }
            if output.color_type != png::ColorType::Rgba {
                rgba.reserve_exact(w * h * 4);
            }
            match output.color_type {
                png::ColorType::Rgba => rgba = buf,
                png::ColorType::Rgb => {
                    for p in buf.as_chunks::<3>().0 {
                        rgba.extend_from_slice(&[p[0], p[1], p[2], 255])
                    }
                }
                png::ColorType::Grayscale => {
                    for p in buf {
                        rgba.extend_from_slice(&[p, p, p, 255])
                    }
                }
                png::ColorType::GrayscaleAlpha => {
                    for &[v, a] in buf.as_chunks::<2>().0 {
                        rgba.extend_from_slice(&[v, v, v, a])
                    }
                }
                _ => return Err(Error::read("无法展开调色板")),
            }
            if compress_png
                && matches!(
                    output.color_type,
                    png::ColorType::Rgba | png::ColorType::Rgb
                )
                && let Some(profile) = reader.info().icc_profile.as_deref()
            {
                rgb_to_srgb(&mut rgba, w, profile, cancel)?;
            }
        }
    }
    if rgba.len() != w * h * 4 {
        return Err(Error::read("解码像素数不一致"));
    }
    Ok(Raster { w, h, rgba })
}
