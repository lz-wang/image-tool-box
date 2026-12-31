use super::*;
use crate::webp;

pub(super) fn u24(p: &[u8]) -> usize {
    u32::from_le_bytes([p[0], p[1], p[2], 0]) as usize
}
fn put24(n: usize) -> [u8; 3] {
    [n as u8, (n >> 8) as u8, (n >> 16) as u8]
}

fn riff(file: &mut File, w: usize, h: usize, flags: u8, size: u32) -> Result<()> {
    file.write_all(b"RIFF")?;
    file.write_all(&size.to_le_bytes())?;
    file.write_all(b"WEBPVP8X\x0a\0\0\0")?;
    file.write_all(&[flags, 0, 0, 0])?;
    file.write_all(&put24(w - 1))?;
    file.write_all(&put24(h - 1))?;
    Ok(())
}

// Rewrap a single ANMF patch for the strict static decoder. Reuse one
// scratch file to avoid retaining all compressed frames in the working set.
fn read_patch(
    s: &Sequence,
    r: &mut BufReader<&mut File>,
    n: u64,
    patch: &mut File,
    cancel: &Cancel,
) -> Result<(Frame, Raster)> {
    if n < 24 || n % 2 != 0 {
        return Err(invalid());
    }
    let mut b = [0; 16];
    r.read_exact(&mut b)?;
    if b[15] & !3 != 0 {
        return Err(invalid());
    }
    let mut f = Frame::full(
        u24(&b[6..]) + 1,
        u24(&b[9..]) + 1,
        u24(&b[12..]) as u64 * MS,
    );
    f.x = u24(&b) * 2;
    f.y = u24(&b[3..]) * 2;
    if b[15] & 2 == 0 {
        f.blend = "over"
    }
    if b[15] & 1 != 0 {
        f.disposal = "background"
    }
    f.validate(s)?;
    if n + 24 * (s.w * s.h) as u64 > 512 << 20 {
        return Err(limit());
    }
    let mut tag = [0; 4];
    r.read_exact(&mut tag)?;
    patch.rewind()?;
    patch.set_len(0)?;
    match &tag {
        b"ALPH" => riff(patch, f.w, f.h, 0x10, (n + 6) as u32)?,
        b"VP8L" | b"VP8 " => {
            patch.write_all(b"RIFF")?;
            patch.write_all(&((n - 12) as u32).to_le_bytes())?;
            patch.write_all(b"WEBP")?;
        }
        _ => return Err(invalid()),
    }
    patch.write_all(&tag)?;
    let mut left = n - 20;
    let mut block = [0; 16384];
    while left > 0 {
        check(cancel)?;
        let len = left.min(block.len() as u64) as usize;
        r.read_exact(&mut block[..len])?;
        patch.write_all(&block[..len]).map_err(Error::write)?;
        left -= len as u64;
    }
    patch.rewind()?;
    let info = webp::header(patch)?;
    if info.orientation != 1 || (info.w, info.h) != (f.w, f.h) {
        return Err(invalid());
    }
    patch.rewind()?;
    Ok((f, webp::decode(patch, &info, cancel)?))
}

pub(super) fn read(s: &mut Sequence, file: &mut File, cancel: &Cancel) -> Result<()> {
    let len = file.metadata()?.len();
    let mut r = BufReader::new(file);
    let mut h = [0; 30];
    r.read_exact(&mut h)?;
    if u32::from_le_bytes(h[4..8].try_into().unwrap()) as u64 + 8 != len {
        return Err(invalid());
    }
    let mut canvas = None;
    let mut patch = tempfile::tempfile()?;
    let mut end = 30;
    while end < len {
        check(cancel)?;
        r.read_exact(&mut h[..8])?;
        let n = u32::from_le_bytes(h[4..8].try_into().unwrap()) as u64;
        end += 8 + n + n % 2;
        if end > len {
            return Err(invalid());
        }
        match &h[..4] {
            b"ANIM" if n == 6 && canvas.is_none() => {
                r.read_exact(&mut h[..6])?;
                s.loops = u16::from_le_bytes([h[4], h[5]]) as u32;
                canvas = Some(Canvas::new(s, [h[2], h[1], h[0], h[3]]));
            }
            b"ANMF" => {
                let c = canvas.as_mut().ok_or_else(invalid)?;
                let (f, im) = read_patch(s, &mut r, n, &mut patch, cancel)?;
                c.render(s, f, &im.rgba, cancel)?;
            }
            b"ANIM" | b"VP8X" | b"ALPH" | b"VP8L" | b"VP8 " => return Err(invalid()),
            _ => r.seek_relative((n + n % 2) as i64)?,
        }
    }
    Ok(())
}

pub(super) fn write(
    s: &Sequence,
    out: &mut File,
    times: &[u64],
    quality: u8,
    lossless: bool,
    effort: u8,
    cancel: &Cancel,
) -> Result<()> {
    // zenwebp's high-level animation encoder drops ANIM for one frame.
    // Stream one ANMF per presentation, including identical consecutive frames.
    if s.w * s.h * 40 > 512 << 20 {
        return Err(limit());
    }
    riff(out, s.w, s.h, 2, 0)?;
    out.write_all(b"ANIM\x06\0\0\0\0\0\0\0")?;
    out.write_all(&(s.loops as u16).to_le_bytes())?;
    let mut prev = None;
    let mut alpha = false;
    for (i, &t) in times.iter().enumerate() {
        check(cancel)?;
        let im = s.frame(i)?;
        alpha |= im.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
        let (x, y, patch) = if lossless {
            let rect = changed(&im, prev.as_ref(), true);
            prev = Some(im);
            rect
        } else {
            (0, 0, im)
        };
        let bytes = if lossless {
            webp::lossless_bytes(&patch, effort, false, cancel)?.0
        } else {
            // Store the original alpha plane; old readers misdecode compressed alpha.
            webp::lossy_bytes(&patch, quality, true, cancel)?
        };
        let from = if bytes.get(12..16) == Some(b"VP8X") {
            30
        } else {
            12
        };
        let data = bytes.get(from..).ok_or_else(invalid)?;
        if data.len() < 8 || !matches!(&data[..4], b"VP8L" | b"ALPH" | b"VP8 ") {
            return Err(invalid());
        }
        if out.stream_position()? + 24 + data.len() as u64 > MAX_BYTES {
            return Err(limit());
        }
        out.write_all(b"ANMF")?;
        out.write_all(&(16 + data.len() as u32).to_le_bytes())?;
        for n in [x / 2, y / 2, patch.w - 1, patch.h - 1, (t / MS) as usize] {
            out.write_all(&put24(n))?;
        }
        out.write_all(&[2])?;
        out.write_all(data)?;
    }
    let len = out.stream_position()?;
    out.seek(SeekFrom::Start(4))?;
    out.write_all(&((len - 8) as u32).to_le_bytes())?;
    if alpha {
        out.seek(SeekFrom::Start(20))?;
        out.write_all(&[0x12])?;
    }
    Ok(())
}
