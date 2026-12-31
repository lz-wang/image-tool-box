use super::*;
use png::{BlendOp, ColorType, DisposeOp};

// The png reader tolerates a second acTL and stops after the declared count.
// Require exactly that many controls and one terminal IEND.
fn preflight(s: &Sequence, file: &mut File, cancel: &Cancel) -> Result<usize> {
    let total = file.metadata()?.len();
    file.seek(SeekFrom::Start(8))?;
    let mut r = BufReader::new(file);
    let mut count = 0;
    let mut frames = 0;
    let mut end = 8;
    let mut idat = false;
    let mut have_data = false;
    while end < total {
        check(cancel)?;
        let mut h = [0; 8];
        r.read_exact(&mut h)?;
        let n = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        end += n + 12;
        if end > total {
            return Err(invalid());
        }
        match &h[4..] {
            b"acTL" => {
                if count != 0 || n != 8 || idat {
                    return Err(invalid());
                }
                let mut buf = [0; 4];
                r.read_exact(&mut buf)?;
                count = u32::from_be_bytes(buf) as usize;
                admit(s.w, s.h, count)?;
                r.seek_relative(8)?;
                continue;
            }
            b"fcTL" => {
                if (frames > 0 && !have_data) || frames >= count || n != 26 {
                    return Err(invalid());
                }
                frames += 1;
                have_data = false;
            }
            b"IDAT" => {
                idat = true;
                have_data = true
            }
            b"fdAT" => {
                if !idat || frames == 0 || n < 4 {
                    return Err(invalid());
                }
                have_data = true;
            }
            b"IEND" if n == 0 && end == total && count > 0 && frames == count && have_data => {
                return Ok(count);
            }
            b"IEND" => return Err(invalid()),
            _ => (),
        }
        r.seek_relative(n as i64 + 4)?;
    }
    Err(invalid())
}

pub(super) fn read(s: &mut Sequence, file: &mut File, cancel: &Cancel) -> Result<()> {
    let count = preflight(s, file, cancel)?;
    file.rewind()?;
    let mut cfg = png::DecodeOptions::default();
    cfg.set_ignore_text_chunk(true);
    cfg.set_ignore_iccp_chunk(true);
    cfg.set_skip_ancillary_crc_failures(false);
    cfg.set_ignore_adler32(false);
    let mut decoder = png::Decoder::new_with_options(BufReader::new(file), cfg);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = decoder.read_info().map_err(Error::read)?;
    let meta = r.info();
    let actl = meta.animation_control.ok_or_else(invalid)?;
    if (meta.width as usize, meta.height as usize) != (s.w, s.h)
        || actl.num_frames as usize != count
        || actl.num_plays > i32::MAX as u32
    {
        return Err(invalid());
    }
    s.high_depth = meta.bit_depth == png::BitDepth::Sixteen;
    s.loops = actl.num_plays;
    let poster = meta.frame_control.is_none();
    let mut buf = vec![0; r.output_buffer_size().ok_or_else(limit)?];
    let mut canvas = Canvas::new(s, [0; 4]);
    for i in 0..count + usize::from(poster) {
        check(cancel)?;
        let out = r.next_frame(&mut buf).map_err(Error::read)?;
        let (w, h) = (out.width as usize, out.height as usize);
        if i == 0 && (w, h) != (s.w, s.h) {
            return Err(invalid());
        }
        let pixels = &buf[..out.buffer_size()];
        let mut expanded = Vec::new();
        let rgba = if out.color_type == ColorType::Rgba {
            pixels
        } else {
            expanded.reserve(w * h * 4);
            for p in pixels.chunks_exact(out.color_type.samples()) {
                let pixel = match *p {
                    [r, g, b] => [r, g, b, 255],
                    [v, a] => [v, v, v, a],
                    [v] => [v, v, v, 255],
                    _ => return Err(invalid()),
                };
                expanded.extend_from_slice(&pixel)
            }
            &expanded
        };
        if i == 0 && poster {
            s.set_poster(&Raster {
                w,
                h,
                rgba: rgba.to_vec(),
            })?;
            continue;
        }
        let c = r.info().frame_control.ok_or_else(invalid)?;
        let den = if c.delay_den == 0 { 100 } else { c.delay_den };
        let mut f = Frame::full(w, h, u64::from(c.delay_num) * SECOND / u64::from(den));
        f.fraction = Some((c.delay_num, den));
        f.x = c.x_offset as usize;
        f.y = c.y_offset as usize;
        f.blend = match c.blend_op {
            BlendOp::Source => "source",
            BlendOp::Over => "over",
        };
        f.disposal = match c.dispose_op {
            DisposeOp::None => "none",
            DisposeOp::Previous => "previous",
            DisposeOp::Background => "background",
        };
        canvas.render(s, f, rgba, cancel)?;
    }
    r.finish().map_err(Error::read)
}

// Keep an unchanged APNG fraction exact. Also recover integral frame rates
// from nanoseconds before approximating a long or fractional duration.
pub(super) fn fraction(f: &Frame) -> (u16, u16) {
    let d = f.delay;
    if let Some((n, den)) = f.fraction
        && SECOND * u64::from(n) / u64::from(den) == d
    {
        return (n, den);
    }
    if d == 0 {
        return (0, 1000);
    }
    let hz = (SECOND + d / 2) / d;
    if (1..=65535).contains(&hz) && (SECOND / hz).abs_diff(d) <= 1 {
        return (1, hz as u16);
    }
    let (mut a, mut b) = (d, SECOND);
    while b != 0 {
        (a, b) = (b, a % b)
    }
    if d / a <= 65535 && SECOND / a <= 65535 {
        return ((d / a) as u16, (SECOND / a) as u16);
    }
    let denominator = (65535 * SECOND / d).min(65535);
    (
        ((d * denominator + SECOND / 2) / SECOND).max(1) as u16,
        denominator as u16,
    )
}

pub(super) fn write(s: &Sequence, out: &mut File, cancel: &Cancel) -> Result<()> {
    let mut e = png::Encoder::new(&*out, s.w as u32, s.h as u32);
    e.set_color(ColorType::Rgba);
    e.set_animated(s.frames.len() as u32, s.loops)
        .map_err(encode_error)?;
    e.set_sep_def_img(s.poster.is_some())
        .map_err(encode_error)?;
    let mut writer = e.write_header().map_err(encode_error)?;
    if let Some(im) = s.poster()? {
        writer.write_image_data(&im.rgba).map_err(encode_error)?
    }
    let mut prev = None;
    for (i, frame) in s.frames.iter().enumerate() {
        check(cancel)?;
        let im = s.frame(i)?;
        let (x, y, patch) = changed(&im, prev.as_ref(), false);
        prev = Some(im);
        let (n, d) = fraction(frame);
        writer.set_frame_delay(n, d).map_err(encode_error)?;
        writer.reset_frame_position().map_err(encode_error)?;
        writer
            .set_frame_dimension(patch.w as u32, patch.h as u32)
            .map_err(encode_error)?;
        writer
            .set_frame_position(x as u32, y as u32)
            .map_err(encode_error)?;
        writer.write_image_data(&patch.rgba).map_err(encode_error)?;
        if out.metadata()?.len() > MAX_BYTES {
            return Err(limit());
        }
    }
    writer.finish().map_err(encode_error)
}
