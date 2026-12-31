use super::*;
use gif::{DisposalMethod, Repeat};
use std::collections::HashMap;

fn table(flags: u8) -> i64 {
    if flags & 128 == 0 {
        0
    } else {
        6 << (flags & 7)
    }
}

// A transparent index on any frame changes the logical background, including
// the *first* frame. Count descriptors before allocating a canvas.
fn layout(s: &mut Sequence, file: &mut File, cancel: &Cancel) -> Result<bool> {
    let mut r = BufReader::new(file);
    let mut h = [0; 13];
    r.read_exact(&mut h)?;
    r.seek_relative(table(h[10]))?;
    let mut transparent = false;
    let mut frames = 0;
    let mut total = 0;
    s.loops = 1;
    loop {
        check(cancel)?;
        r.read_exact(&mut h[..1])?;
        let mut application = false;
        match h[0] {
            0x3b => return Ok(transparent),
            0x21 => {
                r.read_exact(&mut h[..1])?;
                if h[0] == 0xf9 {
                    r.read_exact(&mut h[..6])?;
                    if h[0] != 4 || h[5] != 0 {
                        return Err(invalid());
                    }
                    transparent |= h[1] & 1 != 0;
                    total += u64::from(u16::from_le_bytes([h[2], h[3]])) * 10 * MS;
                    if total > HOUR {
                        return Err(limit());
                    }
                    continue;
                }
                application = h[0] == 0xff;
            }
            0x2c => {
                frames += 1;
                admit(s.w, s.h, frames)?;
                r.read_exact(&mut h[..9])?;
                r.seek_relative(table(h[8]) + 1)?;
            }
            _ => return Err(invalid()),
        }
        loop {
            r.read_exact(&mut h[..1])?;
            let n = h[0];
            if n == 0 {
                break;
            }
            if application && n == 11 {
                r.read_exact(&mut h[..11])?;
                if matches!(&h[..11], b"NETSCAPE2.0" | b"ANIMEXTS1.0") {
                    r.read_exact(&mut h[..4])?;
                    if h[..2] != [3, 1] {
                        return Err(invalid());
                    }
                    let repeats = u16::from_le_bytes([h[2], h[3]]);
                    s.loops = if repeats == 0 {
                        0
                    } else {
                        u32::from(repeats) + 1
                    };
                }
            } else {
                r.seek_relative(i64::from(n))?;
            }
            application = false;
        }
    }
}

pub(super) fn read(s: &mut Sequence, file: &mut File, cancel: &Cancel) -> Result<()> {
    let transparent = layout(s, file, cancel)?;
    file.rewind()?;
    let mut opts = gif::DecodeOptions::new();
    opts.check_frame_consistency(true);
    // Keep GIF's interoperable end-code handling. The optional strict mode rejects some
    // complete Pillow streams. Validate all sub-blocks, palettes and decoded lengths.
    let mut r = opts.read_info(file).map_err(Error::read)?;
    let global = r.global_palette().unwrap_or_default().to_owned();
    let mut bg = [0; 4];
    if !transparent
        && let Some(i) = r.bg_color()
        && let Some(rgb) = global.get(i * 3..i * 3 + 3)
    {
        bg[..3].copy_from_slice(rgb);
        bg[3] = 255;
    }
    let mut canvas = Canvas::new(s, bg);
    while let Some(frame) = r.read_next_frame().map_err(Error::read)? {
        check(cancel)?;
        let mut f = Frame::full(
            frame.width.into(),
            frame.height.into(),
            u64::from(frame.delay) * 10 * MS,
        );
        f.x = frame.left.into();
        f.y = frame.top.into();
        f.blend = "over";
        f.disposal = match frame.dispose {
            DisposalMethod::Previous => "previous",
            DisposalMethod::Background => "background",
            _ => "none",
        };
        f.validate(s)?;
        let pal = frame
            .palette
            .as_deref()
            .unwrap_or(&global)
            .as_chunks::<3>()
            .0;
        let mut rgba = Vec::with_capacity(f.w * f.h * 4);
        for &index in frame.buffer.iter() {
            if Some(index) == frame.transparent {
                rgba.extend_from_slice(&[0; 4])
            } else {
                rgba.extend_from_slice(pal.get(index as usize).ok_or_else(invalid)?);
                rgba.push(255);
            }
        }
        canvas.render(s, f, &rgba, cancel)?;
    }
    Ok(())
}

// Use exact opaque colors whenever the frame fits into a local palette.
// Otherwise use the same bounded color grid or gray ramp as the stable CLI.
fn indexed(im: &Raster, quality: u8) -> gif::Frame<'static> {
    let pixels = im.rgba.as_chunks::<4>().0;
    let mut indices = vec![0; pixels.len()];
    let mut colors = HashMap::new();
    let mut palette = vec![0; 3];
    let max = (32 + 3 * usize::from(quality)).min(255);
    let mut levels = 0usize;
    for pass in 0..2 {
        colors.clear();
        palette.truncate(3);
        // Flat fills and repeated runs only need a lookup on color changes.
        let mut last = None;
        for (&[r, g, b, a], idx) in pixels.iter().zip(&mut indices) {
            if a < 128 {
                continue;
            }
            if let Some((color, index)) = last
                && color == [r, g, b]
            {
                *idx = index;
                continue;
            }
            let mut rgb = [r, g, b];
            if levels > 0 {
                for c in &mut rgb {
                    *c = (((usize::from(*c) * (levels - 1) + 127) / 255) * 255 / (levels - 1)) as u8
                }
            }
            *idx = *colors.entry(rgb).or_insert_with(|| {
                let index = palette.len() / 3;
                palette.extend_from_slice(&rgb);
                index as u8
            });
            last = Some(([r, g, b], *idx));
            if pass == 0 && colors.len() > max {
                break;
            }
        }
        if colors.len() <= max || pass == 1 {
            break;
        }
        levels = if pixels
            .iter()
            .all(|&[r, g, b, a]| a < 128 || r == g && g == b)
        {
            max
        } else {
            (3 + usize::from(quality) / 25).min(6)
        };
    }
    gif::Frame {
        width: im.w as u16,
        height: im.h as u16,
        dispose: DisposalMethod::Background,
        transparent: Some(0),
        palette: Some(palette),
        buffer: indices.into(),
        ..Default::default()
    }
}

pub(super) fn write(
    s: &Sequence,
    out: &mut File,
    times: &[u64],
    q: u8,
    cancel: &Cancel,
) -> Result<()> {
    let mut w = gif::Encoder::new(&*out, s.w as u16, s.h as u16, &[0; 6]).map_err(encode_error)?;
    w.set_repeat(if s.loops == 0 {
        Repeat::Infinite
    } else {
        Repeat::Finite((s.loops - 1) as u16)
    })
    .map_err(encode_error)?;
    for (i, t) in times.iter().enumerate() {
        check(cancel)?;
        let mut f = indexed(&s.frame(i)?, q);
        f.delay = (t / (10 * MS)) as u16;
        w.write_frame(&f).map_err(encode_error)?;
        if out.metadata()?.len() > MAX_BYTES {
            return Err(limit());
        }
    }
    w.into_inner().map_err(encode_error)?;
    Ok(())
}
