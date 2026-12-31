//! Static WebP. Legacy-compatible output avoids the two incompatible coding
//! choices. No decoder can infer the original VP8L predictor dialect from RIFF.
use crate::{
    Cancel, Error, Result, check,
    image::{Format, Header, Raster, orient},
};
use std::{
    fs::File,
    io::{BufReader, Read, Write},
};
use zencodec::decode::{DecodeJob, DecodeRowSink, DecoderConfig, RowStrip, SinkError};
use zenpixels::{PixelFormat, PixelViewMut, SampleLayout};
use zenwebp::{
    DecodeConfig, DecodeRequest, EncodeRequest, Limits, LossyConfig, PixelLayout, WebPDecoder,
    encoder::{Vp8lConfig, Vp8lQuality, encode_vp8l},
    mux::{BlendMethod, DisposeMethod, MuxFrame, WebPDemuxer, WebPMux},
    zencodec::WebpDecoderConfig,
};

const MAX_BYTES: u64 = 256 << 20;

struct Stop<'a>(&'a Cancel);
impl enough::Stop for Stop<'_> {
    fn check(&self) -> std::result::Result<(), enough::StopReason> {
        check(self.0).map_err(|_| enough::StopReason::Cancelled)
    }
}

fn input_len(file: &File) -> Result<usize> {
    let len = file.metadata()?.len();
    if len > MAX_BYTES {
        return Err(Error::limit("WebP 文件超过 256 MiB"));
    }
    Ok(len as usize)
}

fn vp8l(payload: &[u8]) -> Option<(usize, usize, bool)> {
    let [0x2f, a, b, c, d, ..] = *payload else {
        return None;
    };
    let bits = u32::from_le_bytes([a, b, c, d]) as usize;
    (bits >> 29 == 0).then_some((
        1 + (bits & 0x3fff),
        1 + ((bits >> 14) & 0x3fff),
        bits & (1 << 28) != 0,
    ))
}

fn exif_orientation(mut raw: Vec<u8>) -> Result<u32> {
    if raw.starts_with(b"Exif\0\0") {
        raw.drain(..6);
    }
    let exif = exif::Reader::new().read_raw(raw).map_err(Error::read)?;
    let value = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1);
    if !(1..=8).contains(&value) {
        return Err(Error::read("EXIF 方向无效"));
    }
    Ok(value)
}

// Inspect chunk headers without loading compressed pixels or silently
// treating a one-frame animation as a still.
pub(crate) fn header(file: &mut File) -> Result<Header> {
    let len = input_len(file)?;
    let mut r = BufReader::new(file);
    let mut riff = [0; 12];
    r.read_exact(&mut riff)?;
    if len < 12
        || &riff[..4] != b"RIFF"
        || &riff[8..] != b"WEBP"
        || u32::from_le_bytes(riff[4..8].try_into().unwrap()) as usize != len - 8
    {
        return Err(Error::read("WebP RIFF 长度或标记无效"));
    }
    let mut remaining = len - 12;
    let mut canvas = None;
    let mut expects_alpha = false;
    let mut alpha = false;
    let mut frame = None;
    let mut orientation = None;
    let animation = || Error::unsupported("WebP 动画不能隐式选择首帧");
    while remaining > 0 {
        let mut chunk = [0; 8];
        r.read_exact(&mut chunk)?;
        let n = u32::from_le_bytes(chunk[4..].try_into().unwrap()) as usize;
        if n > remaining.saturating_sub(8) || 8 + n + n % 2 > remaining {
            return Err(Error::read("WebP 数据块被截断"));
        }
        let first = remaining == len - 12;
        remaining -= 8 + n + n % 2;
        let mut prefix = [0; 10];
        let prefix = &mut prefix[..n.min(10)];
        r.read_exact(prefix)?;
        match &chunk[..4] {
            b"ANIM" | b"ANMF" => return Err(animation()),
            b"VP8X" if first && n == 10 => {
                if prefix[0] & 2 != 0 {
                    return Err(animation());
                }
                let side = |i| {
                    1 + u32::from_le_bytes([prefix[i], prefix[i + 1], prefix[i + 2], 0]) as usize
                };
                canvas = Some((side(4), side(7)));
                if side(4) > 16384 || side(7) > 16384 {
                    return Err(Error::limit("WebP 画布最长边超过 16384"));
                }
                expects_alpha = prefix[0] & 0x10 != 0;
            }
            b"ALPH" if canvas.is_some() && frame.is_none() && !alpha && n >= 2 => {
                if prefix[0] & 3 == 1 && vp8l(&prefix[1..]).map(|(w, h, _)| (w, h)) == canvas {
                    return Err(Error::unsupported(
                        "疑似旧 Go WebP 的 ALPH 头。请保留原件并用可信摘要验证回退副本",
                    ));
                }
                if prefix[0] & 3 > 1
                    || (prefix[0] & 3 == 0 && canvas.is_some_and(|(w, h)| n != 1 + w * h))
                {
                    return Err(Error::read("WebP Alpha 压缩模式或缓冲长度无效"));
                }
                alpha = true;
            }
            b"VP8L" if frame.is_none() && !alpha && n > 5 => {
                frame = Some(vp8l(prefix).ok_or_else(|| Error::read("无效 VP8L 头"))?);
            }
            b"VP8 "
                if frame.is_none()
                    && n > 10
                    && prefix[0] & 1 == 0
                    && prefix[3..6] == [0x9d, 1, 0x2a] =>
            {
                let side = |i| usize::from(u16::from_le_bytes([prefix[i], prefix[i + 1]]) & 0x3fff);
                if alpha != expects_alpha {
                    return Err(Error::read("WebP 透明度标记与 ALPH 数据不符"));
                }
                frame = Some((side(6), side(8), alpha));
            }
            b"EXIF" if orientation.is_none() && n <= 4 << 20 => {
                let mut raw = vec![0; n];
                raw[..prefix.len()].copy_from_slice(prefix);
                r.read_exact(&mut raw[prefix.len()..])?;
                orientation = Some(exif_orientation(raw)?);
                r.seek_relative((n % 2) as i64)?;
                continue;
            }
            b"VP8X" | b"ALPH" | b"VP8L" | b"VP8 " | b"EXIF" => {
                return Err(Error::read("WebP 数据块非法、超限或重复"));
            }
            _ => {}
        }
        r.seek_relative((n + n % 2 - prefix.len()) as i64)?;
    }
    let (w, h, alpha) = frame.ok_or_else(|| Error::read("WebP 没有图像"))?;
    if w == 0 || h == 0 || canvas.is_some_and(|dims| dims != (w, h)) {
        return Err(Error::read("WebP 画布与像素尺寸不同"));
    }
    Ok(Header {
        format: Format::Webp,
        w,
        h,
        alpha,
        color: if alpha { "RGBA" } else { "RGB" },
        orientation: orientation.unwrap_or(1),
        depth: 8,
    })
}

fn load(file: &mut File, info: &Header, cancel: &Cancel) -> Result<(Vec<u8>, DecodeConfig)> {
    check(cancel)?;
    let mut input = vec![0; input_len(file)?];
    for chunk in input.chunks_mut(128 << 10) {
        check(cancel)?;
        file.read_exact(chunk)?;
    }
    let config = DecodeConfig::default().limits(
        Limits::default()
            .max_dimensions(16384, 16384)
            .max_total_pixels((info.w * info.h) as u64)
            .max_file_size(MAX_BYTES)
            .max_memory((512 << 20) - input.len() as u64),
    );
    Ok((input, config))
}

fn validate<'a>(input: &'a [u8], config: &DecodeConfig, info: &Header) -> Result<WebPDecoder<'a>> {
    let d = WebPDecoder::new_with_config(input, config).map_err(Error::read)?;
    if d.is_animated() || d.dimensions() != (info.w as u32, info.h as u32) {
        return Err(Error::read("WebP 解码结果与静图尺寸不一致"));
    }
    Ok(d)
}

// The decoder fills a borrowed strip. Consume it before lending the storage
// again, and explicitly flush the last strip after a successful decode.
const STRIP_ROWS: u32 = 16;
struct Strips<'a, F> {
    info: &'a Header,
    cancel: &'a Cancel,
    rgba: bool,
    y: usize,
    pixels: Vec<u8>,
    consume: F,
}

impl<F: FnMut(usize, &[u8], bool) -> Result<()>> Strips<'_, F> {
    fn flush(&mut self) -> Result<()> {
        check(self.cancel)?;
        if !self.pixels.is_empty() {
            (self.consume)(self.y, &self.pixels, self.rgba)?;
            self.y += self.pixels.len() / (self.info.w * if self.rgba { 4 } else { 3 });
        }
        Ok(())
    }
}

impl<F: FnMut(usize, &[u8], bool) -> Result<()>> DecodeRowSink for Strips<'_, F> {
    fn max_buffer_rows(&self) -> std::num::NonZeroU32 {
        std::num::NonZeroU32::new(STRIP_ROWS).unwrap()
    }

    fn provide_next_buffer(
        &mut self,
        strip: RowStrip,
        format: &PixelFormat,
    ) -> std::result::Result<PixelViewMut<'_>, SinkError> {
        self.flush().map_err(|e| e.message)?;
        let layout = if self.rgba {
            SampleLayout::RGBA8
        } else {
            SampleLayout::RGB8
        };
        if format.layout() != layout
            || strip.width as usize != self.info.w
            || strip.y as usize != self.y
            || !(1..=STRIP_ROWS).contains(&strip.height)
            || self.y + strip.height as usize > self.info.h
        {
            return Err("WebP 解码行与静图尺寸或通道不一致".into());
        }
        let stride = self.info.w * layout.bytes_per_pixel();
        self.pixels.resize(stride * strip.height as usize, 0);
        Ok(PixelViewMut::new(
            &mut self.pixels,
            strip.width,
            strip.height,
            stride,
            format.clone(),
        )?)
    }
}

// For inspect and barcode, avoid an entire output canvas on top of the
// decoder's VP8L history. EXIF transformations are handled by the consumer.
pub(crate) fn read_strips(
    file: &mut File,
    info: &Header,
    cancel: &Cancel,
    mut consume: impl FnMut(usize, &[u8], bool) -> Result<()>,
) -> Result<()> {
    let (mut input, config) = load(file, info, cancel)?;
    let mut d = validate(&input, &config, info)?;
    // The row adapter copies metadata for both the native and portable
    // image descriptors. Use the packed decoder for unusually large blobs.
    // EXIF is already bounded by header(). This limit only probes metadata.
    const MAX_METADATA: usize = 4 << 20;
    d.set_memory_limit(MAX_METADATA);
    if input.len() > MAX_METADATA && (d.icc_profile().is_err() || d.xmp_metadata().is_err()) {
        let pixels = decode_rgba(&input, &config, info, cancel)?;
        for (i, rows) in pixels.chunks(STRIP_ROWS as usize * info.w * 4).enumerate() {
            check(cancel)?;
            consume(i * STRIP_ROWS as usize, rows, true)?;
        }
        return Ok(());
    }
    let lossless = !d.is_lossy();
    if lossless {
        // zenwebp 0.6 fills alpha with 255 in its row API if the first
        // chunk advertises opaque pixels. Set the advisory bit on the
        // validated private copy only. VP8L samples remain unchanged.
        let offset = match input.get(12..16) {
            Some(b"VP8L") => 24,
            Some(b"VP8X") => 20,
            _ => return Err(Error::read("无效 VP8L 头")),
        };
        *input
            .get_mut(offset)
            .ok_or_else(|| Error::read("无效 VP8L 头"))? |= 0x10;
    }
    let mut decoder = WebpDecoderConfig::new();
    *decoder.inner_mut() = config;
    let mut sink = Strips {
        info,
        cancel,
        rgba: lossless || info.alpha,
        y: 0,
        pixels: Vec::new(),
        consume,
    };
    let result = decoder
        .job()
        .push_decoder(std::borrow::Cow::Borrowed(&input), &mut sink, &[]);
    check(cancel)?;
    result.map_err(Error::read)?;
    sink.flush()?;
    if sink.y != info.h {
        return Err(Error::read("WebP 像素数据不完整"));
    }
    Ok(())
}

fn decode_rgba(
    input: &[u8],
    config: &DecodeConfig,
    info: &Header,
    cancel: &Cancel,
) -> Result<Vec<u8>> {
    let stop = Stop(cancel);
    let result = DecodeRequest::new(config, input).stop(&stop).decode_rgba();
    check(cancel)?;
    let pixels = result
        .map_err(Error::read)?
        .into_vec::<u8>()
        .map_err(Error::read)?;
    if pixels.len() != info.w * info.h * 4 {
        return Err(Error::read("WebP 像素缓冲与尺寸不符"));
    }
    Ok(pixels)
}

pub(crate) fn decode(file: &mut File, info: &Header, cancel: &Cancel) -> Result<Raster> {
    let (input, config) = load(file, info, cancel)?;
    validate(&input, &config, info)?;
    let pixels = decode_rgba(&input, &config, info, cancel)?;
    drop(input);
    let (w, h) = info.size();
    let rgba = if info.orientation != 1 {
        orient(&pixels, info, 4, cancel)?
    } else {
        pixels
    };
    Ok(Raster { w, h, rgba })
}

fn codec_error(e: impl ToString) -> Error {
    Error::new("E_INTERNAL", e)
}

fn assemble(im: &Raster, bitstream: Vec<u8>, alpha_data: Option<Vec<u8>>) -> Result<Vec<u8>> {
    let (width, height) = (im.w as u32, im.h as u32);
    let mut mux = WebPMux::new(width, height);
    mux.set_image(MuxFrame {
        x_offset: 0,
        y_offset: 0,
        width,
        height,
        duration_ms: 0,
        dispose: DisposeMethod::None,
        blend: BlendMethod::Overwrite,
        bitstream,
        is_lossless: alpha_data.is_none(),
        alpha_data,
    });
    mux.assemble().map_err(codec_error)
}

pub(crate) fn lossless_bytes(
    im: &Raster,
    effort: u8,
    legacy: bool,
    cancel: &Cancel,
) -> Result<(Vec<u8>, &'static str)> {
    let (w, h) = (im.w as u32, im.h as u32);
    // Keep the measured Q30 M1 at the default effort 80. Quality affects
    // search depth only. Do not quantize or clear hidden colors at any effort.
    let quality = if effort <= 80 {
        Vp8lQuality {
            quality: (u16::from(effort) * 3).div_ceil(8) as u8,
            method: 1,
        }
    } else {
        Vp8lQuality {
            quality: 30 + (effort - 80) * 7 / 2,
            method: 4,
        }
    };
    let config = Vp8lConfig {
        quality,
        use_predictor: !legacy,
        use_cross_color: false,
        exact: true,
        near_lossless: 100,
        ..Default::default()
    };
    let stream = encode_vp8l(&im.rgba, w, h, true, &config, &Stop(cancel));
    check(cancel)?;
    let encoded = assemble(im, stream.map_err(codec_error)?, None)?;
    if !legacy {
        return Ok((encoded, "zenwebp"));
    }
    // Neither choice uses predictor 11. image-webp 0.2.5 uses fixed mode 2,
    // which is often smaller for photos than disabling every predictor.
    check(cancel)?;
    let mut top = Vec::new();
    image_webp::WebPEncoder::new(&mut top)
        .encode(&im.rgba, w, h, image_webp::ColorType::Rgba8)
        .map_err(codec_error)?;
    Ok(if top.len() < encoded.len() {
        (top, "image-webp")
    } else {
        (encoded, "zenwebp")
    })
}

pub(crate) fn lossy_bytes(
    im: &Raster,
    quality: u8,
    legacy: bool,
    cancel: &Cancel,
) -> Result<Vec<u8>> {
    // On smaller images a single VP8 segment offsets the cost of M3
    // search. For larger frames M2 keeps encoding time bounded.
    let config = LossyConfig::new()
        .with_quality(quality.into())
        .with_alpha_quality(100);
    let config = if im.w * im.h <= 512 * 1024 {
        config.with_method(3).with_segments(1)
    } else {
        config.with_method(2)
    };
    let result = EncodeRequest::lossy(
        &config,
        &im.rgba,
        PixelLayout::Rgba8,
        im.w as u32,
        im.h as u32,
    )
    .with_stop(&Stop(cancel))
    .encode();
    check(cancel)?;
    let data = result.map_err(codec_error)?;
    if !legacy || im.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
        return Ok(data);
    }
    // Go v0.12.1 and standard readers agree on raw, unfiltered alpha.
    let demux = WebPDemuxer::new(&data).map_err(codec_error)?;
    let frame = demux
        .frame(1)
        .ok_or_else(|| Error::read("WebP 缺少 VP8 帧"))?;
    let mut alpha = Vec::with_capacity(1 + im.w * im.h);
    alpha.push(0);
    alpha.extend(im.rgba.iter().skip(3).step_by(4));
    assemble(im, frame.bitstream.to_vec(), Some(alpha))
}

pub(crate) fn encode(
    im: &Raster,
    quality: u8,
    lossless: bool,
    effort: u8,
    legacy: bool,
    out: &mut File,
    cancel: &Cancel,
) -> Result<&'static str> {
    check(cancel)?;
    let limit = if lossless { 16384 } else { 16383 };
    if !(1..=limit).contains(&im.w)
        || !(1..=limit).contains(&im.h)
        || im.w * im.h > 50_000_000
        || im.rgba.len() != im.w * im.h * 4
    {
        return Err(Error::unsupported(
            "WebP 尺寸或像素缓冲无效。有损单边最多 16383，无损最多 16384",
        ));
    }
    if !(1..=100).contains(&(if lossless { effort } else { quality })) {
        return Err(Error::argument("WebP 质量或无损计算投入须为 1–100"));
    }
    let (bytes, encoder) = if lossless {
        lossless_bytes(im, effort, legacy, cancel)?
    } else {
        (lossy_bytes(im, quality, legacy, cancel)?, "zenwebp")
    };
    check(cancel)?;
    out.write_all(&bytes).map_err(Error::write)?;
    Ok(encoder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Seek;

    fn sample() -> Raster {
        let mut rgba = Vec::new();
        for i in 0..17 * 19 {
            rgba.extend_from_slice(&[(i * 13) as u8, (i * 31) as u8, 143, i as u8]);
        }
        Raster { w: 17, h: 19, rgba }
    }

    fn read(bytes: &[u8]) -> Result<Raster> {
        let mut file = tempfile::tempfile()?;
        file.write_all(bytes)?;
        file.rewind()?;
        let info = header(&mut file)?;
        file.rewind()?;
        decode(&mut file, &info, &Cancel::new(false))
    }

    #[test]
    fn exact_even_for_hidden_rgb_and_extreme_efforts() -> Result<()> {
        let im = sample();
        for legacy in [false, true] {
            for effort in [1, 80, 100] {
                let (data, _) = lossless_bytes(&im, effort, legacy, &Cancel::new(false))?;
                assert_eq!(read(&data)?.rgba, im.rgba);
            }
        }
        Ok(())
    }

    #[test]
    fn alpha_hint_does_not_override_actual_samples() -> Result<()> {
        let mut im = sample();
        // Only the final partial strip contains transparency and hidden RGB.
        for p in im.rgba[..16 * im.w * 4].as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        *im.rgba.last_mut().unwrap() = 0;
        let cancel = Cancel::new(false);
        let (mut data, _) = lossless_bytes(&im, 80, false, &cancel)?;
        assert_eq!(&data[12..16], b"VP8L");
        data[24] &= !0x10;
        assert_eq!(read(&data)?.rgba, im.rgba);
        assert_eq!(strip_pixels(&data)?, im.rgba);

        // Both the VP8X and VP8L flags can be clear. Include a large XMP
        // chunk to check the packed fallback on exactly the same samples.
        let mut extended = data[..12].to_vec();
        extended.extend_from_slice(b"VP8X\x0a\0\0\0\0\0\0\0\x10\0\0\x12\0\0");
        extended.extend_from_slice(&data[12..]);
        for size in [0, (4 << 20) + 2] {
            if size > 0 {
                extended[20] |= 4;
                extended.extend_from_slice(b"XMP ");
                extended.extend_from_slice(&(size as u32).to_le_bytes());
                extended.resize(extended.len() + size, b' ');
            }
            let len = extended.len() as u32 - 8;
            extended[4..8].copy_from_slice(&len.to_le_bytes());
            assert_eq!(strip_pixels(&extended)?, im.rgba);
        }
        Ok(())
    }

    fn strip_pixels(bytes: &[u8]) -> Result<Vec<u8>> {
        let mut f = tempfile::tempfile()?;
        f.write_all(bytes)?;
        f.rewind()?;
        let info = header(&mut f)?;
        f.rewind()?;
        let mut pixels = Vec::new();
        read_strips(&mut f, &info, &Cancel::new(false), |y, data, alpha| {
            assert_eq!(y * info.w * 4, pixels.len());
            if alpha {
                pixels.extend_from_slice(data);
            } else {
                for &[r, g, b] in data.as_chunks::<3>().0 {
                    pixels.extend_from_slice(&[r, g, b, 255]);
                }
            }
            Ok(())
        })?;
        Ok(pixels)
    }

    #[test]
    fn strips_match_packed_pixels_and_reject_incomplete_data() -> Result<()> {
        let cancel = Cancel::new(false);
        let mut im = sample();
        for opaque in [false, true] {
            if opaque {
                for p in im.rgba.as_chunks_mut::<4>().0 {
                    p[3] = 255;
                }
            }
            let lossless = lossless_bytes(&im, 80, false, &cancel)?.0;
            for encoded in [
                lossy_bytes(&im, 80, false, &cancel)?,
                lossy_bytes(&im, 80, true, &cancel)?,
                lossless,
            ] {
                assert_eq!(strip_pixels(&encoded)?, read(&encoded)?.rgba);
            }
        }
        let mut broken = lossless_bytes(&im, 80, false, &cancel)?.0;
        // Keep a valid RIFF container and VP8L header but no decodable image.
        broken.truncate(26);
        broken[4..8].copy_from_slice(&18u32.to_le_bytes());
        broken[16..20].copy_from_slice(&6u32.to_le_bytes());
        assert_eq!(strip_pixels(&broken).unwrap_err().code, "E_FILE_READ");
        Ok(())
    }

    #[test]
    fn raw_alpha_preserves_vp8_and_the_original_alpha() -> Result<()> {
        let im = sample();
        let stop = Cancel::new(false);
        let standard = lossy_bytes(&im, 80, false, &stop)?;
        let compat = lossy_bytes(&im, 80, true, &stop)?;
        let frame = |data| WebPDemuxer::new(data).unwrap().frame(1).unwrap();
        assert_eq!(frame(&standard).bitstream, frame(&compat).bitstream);
        assert_eq!(frame(&compat).alpha_data.unwrap()[0], 0);
        for data in [&standard, &compat] {
            let pixels = read(data)?.rgba;
            assert!(
                pixels
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .eq(im.rgba.iter().skip(3).step_by(4))
            );
        }
        Ok(())
    }

    #[test]
    fn exif_rotation_normalizes_hidden_rgb() -> Result<()> {
        let im = sample();
        // Big endian TIFF, Orientation = 6 (clockwise 90 degrees).
        let exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut data = Vec::new();
        let mut encoder = image_webp::WebPEncoder::new(&mut data);
        encoder.set_exif_metadata(exif.to_vec());
        encoder
            .encode(&im.rgba, 17, 19, image_webp::ColorType::Rgba8)
            .map_err(codec_error)?;
        let decoded = read(&data)?;
        assert_eq!((decoded.w, decoded.h), (19, 17));
        assert_eq!(&decoded.rgba[18 * 4..19 * 4], &im.rgba[..4]);
        Ok(())
    }

    #[test]
    fn reject_animation_old_alpha_and_invalid_sizes() -> Result<()> {
        let im = sample();
        let mut data = lossy_bytes(&im, 80, true, &Cancel::new(false))?;
        assert!(read(&data[..data.len() - 1]).is_err());
        assert_eq!(&data[12..16], b"VP8X");
        data[20] |= 2;
        assert_eq!(read(&data).err().unwrap().code, "E_UNSUPPORTED_CAPABILITY");
        data[20] &= !2;
        assert_eq!(&data[30..34], b"ALPH");
        data[38..40].copy_from_slice(&[1, 0x2f]);
        data[40..44].copy_from_slice(&((16u32) | (18 << 14)).to_le_bytes());
        assert!(read(&data).err().unwrap().message.contains("ALPH"));
        let mut file = tempfile::tempfile()?;
        let wide = Raster {
            w: 16384,
            h: 1,
            rgba: vec![0; 16384 * 4],
        };
        assert!(encode(&wide, 80, false, 80, false, &mut file, &Cancel::new(false)).is_err());
        assert_eq!(
            encode(&im, 80, true, 80, true, &mut file, &Cancel::new(true))
                .unwrap_err()
                .code,
            "E_CANCELLED"
        );
        assert_eq!(file.metadata()?.len(), 0);
        let (data, _) = lossless_bytes(&wide, 80, false, &Cancel::new(false))?;
        assert_eq!(read(&data)?.rgba, wide.rgba);
        Ok(())
    }
}
