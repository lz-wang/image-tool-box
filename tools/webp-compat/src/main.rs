//! Evidence-gated static WebP migration. Never guess the source dialect.
#![forbid(unsafe_code)]
mod proof;
use proof::{Input, Proof, check_hash};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsStr,
    io::{Cursor, Write},
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_BYTES: u64 = 64 << 20;
const MAX_PIXELS: u64 = 8 << 20;

fn chunk<'a>(input: &mut &'a [u8], tag: &[u8; 4]) -> Result<&'a [u8]> {
    let header = input.get(..8).ok_or("truncated chunk")?;
    if header[..4] != *tag {
        return Err("unsupported chunk layout".into());
    }
    let n = u32::from_le_bytes(header[4..].try_into()?) as usize;
    let data = input.get(8..8 + n).ok_or("short chunk")?;
    if n % 2 == 1 && input.get(8 + n) != Some(&0) {
        return Err("invalid chunk padding".into());
    }
    *input = input.get(8 + n + n % 2..).ok_or("missing padding")?;
    Ok(data)
}

fn push(output: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) -> Result<()> {
    output.extend_from_slice(tag);
    output.extend_from_slice(&u32::try_from(data.len())?.to_le_bytes());
    output.extend_from_slice(data);
    if data.len() % 2 == 1 {
        output.push(0)
    }
    Ok(())
}

fn lossy(header: &[u8], alpha: &[u8], vp8: &[u8]) -> Result<Vec<u8>> {
    let mut body = b"WEBP".to_vec();
    push(&mut body, b"VP8X", header)?;
    push(&mut body, b"ALPH", alpha)?;
    push(&mut body, b"VP8 ", vp8)?;
    let mut out = Vec::new();
    push(&mut out, b"RIFF", &body)?;
    Ok(out)
}

fn size(vp8l: &[u8]) -> Result<(u32, u32)> {
    if vp8l.first() != Some(&0x2f) {
        return Err("missing legacy VP8L header".into());
    }
    let bits = u32::from_le_bytes(vp8l.get(1..5).ok_or("short VP8L header")?.try_into()?);
    if bits >> 29 != 0 {
        return Err("unsupported VP8L version".into());
    }
    Ok(((bits & 16383) + 1, ((bits >> 14) & 16383) + 1))
}

// Both decoder builds are identical except for the mode-11 select predicate.
fn decode(bytes: &[u8], go: bool, dims: (u32, u32)) -> Result<Vec<u8>> {
    let (w, h) = dims;
    let area = u64::from(w) * u64::from(h);
    if area > MAX_PIXELS {
        return Err("over fixture budget".into());
    }
    // VP8L bit 28 is only a hint. Force RGBA in the decoder's private
    // input so a false hint cannot hide alpha when comparing trusted pixels.
    let mut hinted;
    let bytes = if bytes.get(12..16) == Some(b"VP8L") && bytes.get(24).is_some_and(|b| b & 16 == 0)
    {
        hinted = bytes.to_vec();
        hinted[24] |= 16;
        &hinted[..]
    } else {
        bytes
    };
    macro_rules! read {
        ($lib:ident) => {{
            let mut d = $lib::WebPDecoder::new(Cursor::new(bytes))?;
            d.set_memory_limit(MAX_BYTES as usize);
            if d.is_animated() || d.dimensions() != dims {
                return Err("unexpected canvas".into());
            }
            let channels = if d.has_alpha() { 4 } else { 3 };
            let mut buf = vec![0; area as usize * channels];
            d.read_image(&mut buf)?;
            if channels == 4 {
                buf
            } else {
                buf.as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2], 255])
                    .collect()
            }
        }};
    }
    Ok(if go { read!(legacy) } else { read!(image_webp) })
}

enum Still<'a> {
    Lossless((u32, u32)),
    Alpha {
        dims: (u32, u32),
        header: &'a [u8],
        alpha: &'a [u8],
        vp8: &'a [u8],
    },
}

fn parse(bytes: &[u8]) -> Result<Still<'_>> {
    let mut file = bytes;
    let mut riff = chunk(&mut file, b"RIFF")?
        .strip_prefix(b"WEBP")
        .ok_or("not WebP")?;
    if !file.is_empty() {
        return Err("trailing RIFF data".into());
    }
    if riff.starts_with(b"VP8L") {
        let dims = size(chunk(&mut riff, b"VP8L")?)?;
        if !riff.is_empty() {
            return Err("metadata or extra chunks".into());
        }
        return Ok(Still::Lossless(dims));
    }
    let header = chunk(&mut riff, b"VP8X")?;
    if header.len() != 10 || header[..4] != [0x10, 0, 0, 0] {
        return Err("expected alpha-only VP8X still".into());
    }
    let side = |i| u32::from_le_bytes([header[i], header[i + 1], header[i + 2], 0]) + 1;
    let dims = (side(4), side(7));
    let alpha = chunk(&mut riff, b"ALPH")?;
    let vp8 = chunk(&mut riff, b"VP8 ")?;
    // Preserve the filter bits. This probe does not accept preprocessed
    // alpha, reserved bits or unsupported compression methods.
    let flags = *alpha.first().ok_or("empty alpha")?;
    if !riff.is_empty() || flags & !0x0d != 0 {
        return Err("unsupported alpha layout".into());
    }
    let raw_input = flags & 1 == 0;
    if raw_input && (alpha.len() - 1) as u64 != u64::from(dims.0) * u64::from(dims.1) {
        return Err("wrong alpha length".into());
    }
    if vp8.len() <= 10 || vp8[0] & 1 != 0 || vp8[3..6] != [0x9d, 1, 0x2a] {
        return Err("not a VP8 key frame".into());
    }
    let side = |i| u32::from(u16::from_le_bytes([vp8[i], vp8[i + 1]]) & 0x3fff);
    if (side(6), side(8)) != dims {
        return Err("VP8 size mismatch".into());
    }
    Ok(Still::Alpha {
        dims,
        header,
        alpha,
        vp8,
    })
}

// A difference proves a reader conflict, never which encoder wrote the file.
fn audit(bytes: &[u8]) -> Result<&'static str> {
    match parse(bytes)? {
        Still::Lossless(dims) => {
            let pixels = decode(bytes, false, dims)?;
            if bytes[24] & 16 == 0 && pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
                return Ok("alpha-hint-mismatch");
            }
            if pixels == decode(bytes, true, dims)? {
                Ok("lossless-agree")
            } else {
                Ok("lossless-conflict")
            }
        }
        Still::Alpha { dims, alpha, .. } => {
            if alpha[0] & 1 != 0 && size(&alpha[1..]).is_ok_and(|d| d == dims) {
                return Ok("possible-legacy-alpha");
            }
            decode(bytes, false, dims)?;
            Ok(if alpha[0] & 1 == 0 {
                "raw-alpha"
            } else {
                "compressed-alpha"
            })
        }
    }
}

fn copy(bytes: &[u8], go: bool, proof: Proof<'_>) -> Result<Vec<u8>> {
    let standard_only = matches!(proof, Proof::Original { both: false, .. });
    let (out, dims, rgba) = match parse(bytes)? {
        Still::Lossless(dims) => {
            let rgba = decode(bytes, go, dims)?;
            proof.verify(dims, &rgba, &[])?;
            // Already compatible input needs no transcode.
            let hidden = bytes[24] & 16 == 0 && rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
            if !hidden
                && ((standard_only && !go)
                    || decode(bytes, !go, dims).is_ok_and(|other| other == rgba))
            {
                return Ok(bytes.to_vec());
            }
            let mut output = Vec::new();
            image_webp::WebPEncoder::new(&mut output).encode(
                &rgba,
                dims.0,
                dims.1,
                image_webp::ColorType::Rgba8,
            )?;
            (output, dims, rgba)
        }
        Still::Alpha {
            dims,
            header,
            alpha,
            vp8,
        } => {
            let flags = alpha[0];
            let normalized = if flags & 1 == 0 {
                bytes.to_vec()
            } else if go {
                if size(&alpha[1..])? != dims {
                    return Err("wrong legacy alpha dimensions".into());
                }
                let mut payload = vec![flags];
                payload.extend_from_slice(&alpha[6..]);
                lossy(header, &payload, vp8)?
            } else {
                bytes.to_vec()
            };
            let rgba = decode(&normalized, go, dims)?;
            proof.verify(dims, &rgba, vp8)?;
            // Standard readers can often use the compact ALPH stream as-is
            // once the five-byte legacy prefix has been removed.
            if standard_only && (!go || decode(&normalized, false, dims).is_ok_and(|p| p == rgba)) {
                return Ok(normalized);
            }
            let mut raw = vec![0];
            raw.extend(rgba.iter().skip(3).step_by(4));
            let output = lossy(header, &raw, vp8)?;
            (output, dims, rgba)
        }
    };
    if (!standard_only && decode(&out, true, dims)? != rgba) || decode(&out, false, dims)? != rgba {
        return Err("failed exact round trip".into());
    }
    Ok(out)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let usage = "usage: webp-compat audit SOURCE | <go-v0.12.1|standard> SOURCE <TRUSTED_SHA256 | --original PNG [--source-sha256 TRUSTED_FILE_SHA256]> NEW_FILE | recover SOURCE --original PNG [--source-sha256 TRUSTED_FILE_SHA256] NEW_FILE";
    if let [op, path] = args.as_slice()
        && op == "audit"
    {
        let source = Input::read(Path::new(path))?;
        let status = audit(&source.bytes)?;
        source.check()?;
        println!("{status}");
        return Ok(());
    }

    let [origin, source, evidence @ .., target] = args.as_slice() else {
        return Err(usage.into());
    };
    let recover = origin == "recover";
    let go = match origin.to_str() {
        Some("go-v0.12.1") => true,
        Some("standard" | "recover") => false,
        _ => return Err("unknown provenance".into()),
    };
    let digest = |d: &OsStr| -> Result<String> {
        d.to_str()
            .filter(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
            .map(String::from)
            .ok_or_else(|| "invalid SHA-256".into())
    };
    let source = Input::read(Path::new(source))?;
    let mut original = None;
    let out = match evidence {
        [key] if !recover => copy(&source.bytes, go, Proof::Digest(&digest(key)?))?,
        [opt, png, pin @ ..] if opt == "--original" => {
            let source_pinned = match pin {
                [] => false,
                [flag, key] if flag == "--source-sha256" => {
                    check_hash(Sha256::new().chain_update(&source.bytes), &digest(key)?)?;
                    true
                }
                _ => return Err(usage.into()),
            };
            let reference = original.insert(Input::read(Path::new(png))?);
            let attempt = |legacy| {
                copy(
                    &source.bytes,
                    legacy,
                    Proof::Original {
                        png: &reference.bytes,
                        source_pinned,
                        both: recover,
                    },
                )
            };
            if recover {
                // Either interpretation must independently match the trusted
                // PNG. Both output readers must then reproduce those pixels.
                attempt(false)
                    .or_else(|_| attempt(true))
                    .map_err(|_| "quarantine: cannot verify a dual-reader copy")?
            } else {
                attempt(go)?
            }
        }
        _ => return Err(usage.into()),
    };
    if out.len() as u64 > MAX_BYTES {
        return Err("copy exceeds size limit".into());
    }
    let dir = Path::new(target)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&out)?;
    tmp.as_file().sync_all()?;
    if let Some(png) = original {
        png.check()?;
    }
    source.check()?;
    tmp.persist_noclobber(target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn already_compatible_hidden_pixel_is_preserved() -> Result<()> {
        let mut data = Vec::new();
        image_webp::WebPEncoder::new(&mut data).encode(
            &[10, 20, 30, 0],
            1,
            1,
            image_webp::ColorType::Rgba8,
        )?;
        let reference = "894fc48791d4458bae1f2c89025ae8f2034d14f1c2cb856618f7d27015f55c4a";
        for go in [true, false] {
            assert_eq!(copy(&data, go, Proof::Digest(reference))?, data);
            assert!(copy(&data, go, Proof::Digest("untrusted")).is_err());
        }
        assert_eq!(audit(&data)?, "lossless-agree");
        data[24] &= !16;
        assert_eq!(audit(&data)?, "alpha-hint-mismatch");
        assert_eq!(decode(&data, false, (1, 1))?, [10, 20, 30, 0]);
        let corrected = copy(&data, false, Proof::Digest(reference))?;
        assert_eq!(audit(&corrected)?, "lossless-agree");
        assert_ne!(corrected[24] & 16, 0);
        Ok(())
    }

    #[test]
    fn malformed_length_or_missing_padding_is_rejected() {
        for bad in [
            b"RIFF\x01\0\0\0a".as_slice(),
            b"RIFF\xff\xff\xff\xff",
            b"WEBP",
        ] {
            assert!(copy(bad, false, Proof::Digest("")).is_err());
        }
        assert!(decode(&[], false, (16384, 16384)).is_err());
    }

    #[test]
    fn legacy_alpha_requires_matching_dimensions() -> Result<()> {
        // VP8X canvas 2x1, embedded VP8L header 1x1.
        let stream = lossy(
            &[16, 0, 0, 0, 1, 0, 0, 0, 0, 0],
            &[1, 47, 0, 0, 0, 0],
            &[0, 0, 0, 0x9d, 1, 0x2a, 2, 0, 1, 0, 0],
        )?;
        assert_eq!(
            copy(&stream, true, Proof::Digest(""))
                .unwrap_err()
                .to_string(),
            "wrong legacy alpha dimensions"
        );
        Ok(())
    }
}
