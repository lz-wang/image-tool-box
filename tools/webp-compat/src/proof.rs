use crate::{MAX_BYTES, MAX_PIXELS, Result};
use same_file::Handle;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Cursor, Read},
    path::Path,
    time::SystemTime,
};

// Keep the original handle live to prevent an inode from being recycled between
// the first read and the final identity check. Never open a FIFO as image data.
pub(crate) struct Input<'a> {
    path: &'a Path,
    handle: Handle,
    modified: SystemTime,
    pub bytes: Vec<u8>,
}

fn open(path: &Path) -> Result<File> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err("expected a regular file up to 64 MiB".into());
    }
    Ok(File::open(path)?)
}

impl<'a> Input<'a> {
    pub fn read(path: &'a Path) -> Result<Self> {
        let mut f = open(path)?;
        let meta = f.metadata()?;
        let mut bytes = Vec::new();
        (&mut f).take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != meta.len() || meta.len() > MAX_BYTES || !meta.is_file() {
            return Err("invalid or unstable input".into());
        }
        Ok(Self {
            path,
            handle: Handle::from_file(f)?,
            modified: meta.modified()?,
            bytes,
        })
    }

    pub fn check(&self) -> Result<()> {
        let mut f = open(self.path)?;
        let mut buf = [0; 64 << 10];
        for original in self.bytes.chunks(buf.len()) {
            let now = &mut buf[..original.len()];
            f.read_exact(now)?;
            if original != now {
                return Err("input changed before commit".into());
            }
        }
        let meta = f.metadata()?;
        if self.handle != Handle::from_file(f)?
            || self.handle != Handle::from_file(open(self.path)?)?
            || meta.modified()? != self.modified
            || meta.len() != self.bytes.len() as u64
        {
            return Err("input changed before commit".into());
        }
        Ok(())
    }
}

pub(crate) fn check_hash(data: Sha256, digest: &str) -> Result<()> {
    use std::fmt::Write;
    let mut actual = String::with_capacity(64);
    for b in data.finalize() {
        write!(&mut actual, "{b:02x}")?;
    }
    if actual != digest {
        return Err("quarantine: unverified reference".into());
    }
    Ok(())
}

pub(crate) enum Proof<'a> {
    Digest(&'a str),
    Original {
        png: &'a [u8],
        source_pinned: bool,
        both: bool,
    },
}

impl Proof<'_> {
    // Lossy color has no exact inverse. Require a separately trusted digest for
    // the original packet, either within the P1 reference or for the whole file.
    pub fn verify(&self, dims: (u32, u32), rgba: &[u8], vp8: &[u8]) -> Result<()> {
        let lossless = vp8.is_empty();
        match self {
            Self::Digest(expected) => {
                let mut hash = Sha256::new();
                hash.update(dims.0.to_le_bytes());
                hash.update(dims.1.to_le_bytes());
                if lossless {
                    hash.update(rgba);
                } else {
                    let alpha: Vec<u8> = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
                    hash.update(alpha);
                    hash.update(vp8);
                }
                check_hash(hash, expected)
            }
            Self::Original {
                png, source_pinned, ..
            } => {
                if !lossless && !source_pinned {
                    return Err("lossy input requires a trusted --source-sha256".into());
                }
                check_png(png, dims, rgba, lossless)
            }
        }
    }
}

fn check_png(png: &[u8], dims: (u32, u32), rgba: &[u8], lossless: bool) -> Result<()> {
    use png::{BitDepth, ColorType};
    let mut cursor = Cursor::new(png);
    let mut decoder = png::Decoder::new(&mut cursor);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    if (info.width, info.height) != dims
        || info.animation_control.is_some()
        || info.bit_depth == BitDepth::Sixteen
    {
        return Err("need a matching still PNG with at most 8 bits per sample".into());
    }
    let n = reader
        .output_buffer_size()
        .filter(|&n| n as u64 <= MAX_PIXELS * 4)
        .ok_or("oversize PNG")?;
    let mut decoded = vec![0; n];
    let frame = reader.next_frame(&mut decoded)?;
    reader.finish()?;
    drop(reader);
    if cursor.position() != png.len() as u64
        || frame.buffer_size() != n
        || frame.bit_depth != BitDepth::Eight
    {
        return Err("invalid PNG reference".into());
    }
    let channels = match frame.color_type {
        ColorType::Grayscale => 1,
        ColorType::GrayscaleAlpha => 2,
        ColorType::Rgb => 3,
        ColorType::Rgba => 4,
        ColorType::Indexed => return Err("unexpanded PNG palette".into()),
    };
    if decoded.len() * 4 != rgba.len() * channels {
        return Err("wrong reference length".into());
    }
    for (p, pixel) in decoded.chunks_exact(channels).zip(rgba.as_chunks::<4>().0) {
        let reference = match *p {
            [l] => [l, l, l, 255],
            [l, a] => [l, l, l, a],
            [r, g, b] => [r, g, b, 255],
            [r, g, b, a] => [r, g, b, a],
            _ => unreachable!(),
        };
        if reference[3] != pixel[3] || (lossless && *pixel != reference) {
            return Err("quarantine: pixel mismatch with trusted PNG".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swapped_or_mutated_input_aborts_even_when_length_is_unchanged() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path().join("sample");
        fs::write(&p, b"source")?;
        let snapshot = Input::read(&p)?;
        fs::write(&p, b"edited")?;
        assert!(snapshot.check().is_err());
        let snapshot = Input::read(&p)?;
        fs::rename(&p, dir.path().join("previous"))?;
        fs::write(&p, b"edited")?;
        assert!(snapshot.check().is_err());
        Ok(())
    }
}
