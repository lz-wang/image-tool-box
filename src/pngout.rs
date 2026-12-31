use crate::{Cancel, Error, Result, check, image::Raster};
use libdeflate_nrp::{Compressor, Level, deflate_compress_bound, zlib_compress_bound};
use std::{fs::File, io::BufWriter};

fn write_error(e: impl ToString) -> Error {
    Error::new("E_FILE_WRITE", e)
}

// Paeth predicts each channel from its left, top and top-left neighbours.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let x = a as i16 - c as i16;
    let y = b as i16 - c as i16;
    let d = (x + y).abs();
    if y.abs() <= x.abs() && y.abs() <= d {
        a
    } else if x.abs() <= d {
        b
    } else {
        c
    }
}

// Apply Paeth to packed output rows with a fixed channel count. A zero
// previous row gives the same prediction for the top edge as Sub.
fn filter_rgba<const N: usize>(im: &Raster, raw: &mut [u8], cancel: &Cancel) -> Result<()> {
    let top = vec![0; im.w * 4];
    let mut prev = top.as_slice();
    for (row, src) in raw
        .chunks_exact_mut(im.w * N + 1)
        .zip(im.rgba.chunks_exact(im.w * 4))
    {
        check(cancel)?;
        row[0] = 4;
        let mut left = &[0; 4];
        let mut prev_left = &[0; 4];
        for ((out, pixel), above) in row[1..]
            .as_chunks_mut::<N>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0)
            .zip(prev.as_chunks::<4>().0)
        {
            for k in 0..N {
                out[k] = pixel[k].wrapping_sub(paeth(left[k], above[k], prev_left[k]));
            }
            left = pixel;
            prev_left = above;
        }
        prev = src;
    }
    Ok(())
}

pub fn encode(im: &Raster, gray: bool, out: &mut File, cancel: &Cancel) -> Result<()> {
    let mut enc = png::Encoder::new(BufWriter::new(out), im.w as u32, im.h as u32);
    let (mode, channels) = if gray {
        (png::ColorType::Grayscale, 1)
    } else if im.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
        (png::ColorType::Rgb, 3)
    } else {
        (png::ColorType::Rgba, 4)
    };
    enc.set_color(mode);
    let stride = channels * im.w + 1;
    let mut raw = vec![0; stride * im.h];
    match channels {
        1 => {
            for (row, src) in raw
                .chunks_exact_mut(stride)
                .zip(im.rgba.chunks_exact(im.w * 4))
            {
                check(cancel)?;
                for (out, p) in row[1..].iter_mut().zip(src.as_chunks::<4>().0) {
                    *out = p[0];
                }
            }
        }
        3 => filter_rgba::<3>(im, &mut raw, cancel)?,
        _ => filter_rgba::<4>(im, &mut raw, cancel)?,
    }
    deflate(
        enc,
        &raw,
        if gray {
            4
        } else if channels == 4 {
            6
        } else {
            5
        },
        cancel,
    )
}

// Reorder the quantized palette without changing any pixels. Count pairs of
// neighbouring indices and give frequent neighbours nearby codes. Reversing
// [a,b] preserves every internal distance, so only the two boundaries matter.
fn reorder(
    pal: &mut [imagequant::RGBA],
    pixels: &mut [u8],
    width: usize,
    cancel: &Cancel,
) -> Result<()> {
    const NEAR: usize = 4;
    let mut counts = vec![[0_i32; 256]; 256];
    let mut add = |a: u8, b: u8| {
        counts[a as usize][b as usize] += 1;
        counts[b as usize][a as usize] += 1;
    };
    for (i, row) in pixels.chunks_exact(width).enumerate() {
        check(cancel)?;
        for pair in row.windows(2) {
            add(pair[0], pair[1]);
        }
        if i > 0 {
            for (&a, &b) in row.iter().zip(&pixels[(i - 1) * width..]) {
                add(a, b);
            }
        }
    }
    let n = pal.len();
    let mut order = (0..n).collect::<Vec<_>>();
    for _ in 0..6 {
        check(cancel)?;
        let mut changed = false;
        for a in 0..n {
            for b in a + 1..n {
                let count = |x: usize, y: usize| counts[order[x]][order[y]];
                let mut gain = 0i64;
                for gap in 0..NEAR {
                    let weight = (NEAR - gap) as i64;
                    for k in 0..=gap.min(b - a) {
                        let left = a + k;
                        let right = b - k;
                        let offset = 1 + gap - k;
                        if a >= offset {
                            let i = a - offset;
                            gain += i64::from(count(i, right) - count(i, left)) * weight;
                        }
                        if b + offset < n {
                            let i = b + offset;
                            gain += i64::from(count(i, left) - count(i, right)) * weight;
                        }
                    }
                }
                if gain > 0 {
                    order[a..=b].reverse();
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let old = pal.to_vec();
    let mut map = [0; 256];
    for (i, &j) in order.iter().enumerate() {
        pal[i] = old[j];
        map[j] = i as u8;
    }
    for p in pixels {
        *p = map[*p as usize];
    }
    Ok(())
}

// For equal-length rows, maximizing sum(n*log2(n)) minimizes symbol entropy.
fn filter(row: &mut [u8], src: &[u8], prev: &[u8], trial: &mut [u8], entropy: &[f64]) {
    let mut score = -1.;
    for f in 0..=4 {
        let mut freq = [0_u32; 256];
        let mut prev_left = 0;
        let mut left = 0;
        for ((value, &p), &above) in trial.iter_mut().zip(src).zip(prev) {
            let prediction = match f {
                0 => 0,
                1 => left,
                2 => above,
                3 => ((left as u16 + above as u16) / 2) as u8,
                _ => paeth(left, above, prev_left),
            };
            *value = p.wrapping_sub(prediction);
            freq[*value as usize] += 1;
            left = p;
            prev_left = above;
        }
        let candidate = freq.into_iter().map(|v| entropy[v as usize]).sum::<f64>();
        if candidate > score {
            row[0] = f;
            row[1..].copy_from_slice(trial);
            score = candidate;
        }
    }
}

// Estimate repeated sequences with a bitmap of hashed four-byte windows.
// Fewer distinct windows suggests more opportunities for DEFLATE matches.
// Hash collisions only affect filter selection, never the encoded pixels.
fn distinct_windows(data: &[u8]) -> u32 {
    let mut seen = [0u64; 1024];
    for &bytes in data.array_windows::<4>() {
        let hash = u32::from_le_bytes(bytes).wrapping_mul(0x9e37_79b9);
        let index = (hash >> 16) as usize;
        seen[index / 64] |= 1 << (index % 64);
    }
    seen.iter().map(|bits| bits.count_ones()).sum()
}

// Row entropy misses repeated sequences across rows. Compare the adaptive
// choice to uniform Sub on whole rows within one DEFLATE window.
fn refine_filter(raw: &mut [u8], indices: &[u8], width: usize, cancel: &Cancel) -> Result<()> {
    let stride = width + 1;
    let rows = (32 * 1024) / stride;
    if rows == 0 {
        return Ok(());
    }
    let mut sub = vec![0; rows * stride];
    for (block, pixels) in raw
        .chunks_mut(rows * stride)
        .zip(indices.chunks(rows * width))
    {
        check(cancel)?;
        if block.chunks_exact(stride).all(|row| row[0] == 1) {
            continue;
        }
        let candidate = &mut sub[..block.len()];
        for (row, src) in candidate
            .chunks_exact_mut(stride)
            .zip(pixels.chunks_exact(width))
        {
            row[0] = 1;
            let mut left = 0;
            for (out, &index) in row[1..].iter_mut().zip(src) {
                *out = index.wrapping_sub(left);
                left = index;
            }
        }
        if distinct_windows(candidate) < distinct_windows(block) {
            block.copy_from_slice(candidate);
        }
    }
    Ok(())
}

// Repeated palette runs can survive DEFLATE better without differencing.
// Probe four DEFLATE windows at a time at level 3. Compare whole rows so
// subsequent filters still see the same decoded pixels. Compress the final
// stream once at the original level, independent of the probe boundaries.
fn try_unfiltered(raw: &mut [u8], indices: &[u8], width: usize, cancel: &Cancel) -> Result<()> {
    let stride = width + 1;
    let rows = (128 * 1024 / stride).max(1);
    let mut plain = vec![0; rows * stride];
    let mut probe = Compressor::new(Level::new(3).unwrap());
    let mut buf = vec![0; deflate_compress_bound(plain.len())];
    let mut size = |data: &[u8]| {
        probe
            .deflate_compress_into(data, &mut buf)
            .map_err(|e| Error::new("E_INTERNAL", format!("PNG DEFLATE {e:?}")))
    };
    for (block, pixels) in raw
        .chunks_mut(rows * stride)
        .zip(indices.chunks(rows * width))
    {
        check(cancel)?;
        let candidate = &mut plain[..block.len()];
        for (row, src) in candidate
            .chunks_exact_mut(stride)
            .zip(pixels.chunks_exact(width))
        {
            row[1..].copy_from_slice(src);
        }
        if size(candidate)? < size(block)? {
            block.copy_from_slice(candidate);
        }
    }
    Ok(())
}

fn quant_error(e: imagequant::Error) -> Error {
    if matches!(e, imagequant::Error::QualityTooLow) {
        Error::new(
            "E_QUALITY_TOO_LOW",
            "PNG 调色板无法达到最低质量，未写入文件",
        )
    } else {
        Error::new("E_INTERNAL", e)
    }
}

type Palette = (Vec<imagequant::RGBA>, Vec<u8>);

const LARGE: usize = 1024 * 1024;

// Preserve each distinct RGBA color, including RGB under zero alpha.
pub(crate) fn exact_palette(
    frame: &Raster,
    max_colors: usize,
    cancel: &Cancel,
) -> Result<Option<Palette>> {
    let mut colors = std::collections::HashMap::new();
    let mut palette = Vec::new();
    let mut indices = Vec::with_capacity(frame.w * frame.h);
    for row in frame.rgba.as_chunks::<4>().0.chunks_exact(frame.w) {
        check(cancel)?;
        for run in row.chunk_by(|a, b| a == b) {
            let pixel = run[0];
            let index = colors.entry(pixel).or_insert_with(|| {
                let [r, g, b, a] = pixel;
                palette.push(imagequant::RGBA::new(r, g, b, a));
                palette.len() - 1
            });
            if *index >= max_colors.min(256) {
                return Ok(None);
            }
            indices.resize(indices.len() + run.len(), *index as u8);
        }
    }
    Ok(Some((palette, indices)))
}

// Keep exact post-quantization pixels for staged validation. When a
// large image already fits a palette, avoid the float image and maps.
pub fn compress(im: &mut Raster, q: u8, out: &mut File, cancel: &Cancel) -> Result<()> {
    if im.w * im.h >= LARGE
        && let Some(palette) = exact_palette(im, 256, cancel)?
    {
        return indexed(im, palette, out, true, cancel);
    }
    let palette = quantize(im, q, cancel)?;
    indexed(im, palette, out, false, cancel)
}

fn quantize(im: &mut Raster, q: u8, cancel: &Cancel) -> Result<Palette> {
    let mut attr = imagequant::new();
    attr.set_speed(1).map_err(quant_error)?;
    attr.set_quality(q, 100).map_err(quant_error)?;
    let px = im
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| imagequant::RGBA::new(p[0], p[1], p[2], p[3]))
        .collect::<Vec<_>>();
    // imagequant owns a complete source copy. Release the original during
    // quantization and rebuild the expected pixels after dropping its buffers.
    im.rgba = Vec::new();
    let mut img = attr.new_image(px, im.w, im.h, 0.).map_err(quant_error)?;
    let mut quant = attr.quantize(&mut img).map_err(quant_error)?;
    check(cancel)?;
    quant.set_dithering_level(1.).map_err(quant_error)?;
    let (pal, indices) = quant.remapped(&mut img).map_err(quant_error)?;
    drop(img);
    drop(quant);
    check(cancel)?;
    im.rgba = indices
        .iter()
        .flat_map(|&index| {
            let c = pal[index as usize];
            [c.r, c.g, c.b, c.a]
        })
        .collect();
    Ok((pal, indices))
}

fn flat_runs(indices: &[u8]) -> bool {
    indices.len() >= LARGE
        && indices.windows(2).filter(|p| p[0] == p[1]).count() >= indices.len() * 3 / 4
}

// Unfiltered rows begin with a zero byte. Assign zero to the color most
// common at row boundaries so runs of that color can cross the filter byte.
fn zero_edges(
    pal: &mut [imagequant::RGBA],
    indices: &mut [u8],
    width: usize,
    cancel: &Cancel,
) -> Result<()> {
    let mut edges = [0usize; 256];
    for row in indices.chunks_exact(width) {
        edges[row[0] as usize] += 1;
        edges[row[width - 1] as usize] += 1;
    }
    let edge = (0..pal.len()).max_by_key(|&i| edges[i]).unwrap();
    if edges[edge] > edges[0] {
        pal.swap(0, edge);
        for row in indices.chunks_exact_mut(width) {
            check(cancel)?;
            for index in row {
                if *index == 0 {
                    *index = edge as u8;
                } else if *index == edge as u8 {
                    *index = 0;
                }
            }
        }
    }
    Ok(())
}

// Restrict the search to byte-wide indices. On small images, palette
// optimization can cost more than encoding the entire stream.
fn optimize_palette(pal: &[imagequant::RGBA], indices: &[u8]) -> bool {
    pal.len() > 16 && indices.len() >= 64 * 1024
}

// Small animation frames use the same exact palette path at level 5.
pub(crate) fn indexed(
    im: &Raster,
    (mut pal, mut indices): Palette,
    out: &mut File,
    exact: bool,
    cancel: &Cancel,
) -> Result<()> {
    let flat = flat_runs(&indices);
    let optimize = optimize_palette(&pal, &indices);
    let level = if exact && indices.len() < LARGE {
        5
    } else if optimize {
        10
    } else {
        11
    };
    let adaptive = !flat && optimize;
    if adaptive {
        reorder(&mut pal, &mut indices, im.w, cancel)?;
    } else if flat && optimize {
        zero_edges(&mut pal, &mut indices, im.w, cancel)?;
    }
    let mut enc = png::Encoder::new(BufWriter::new(out), im.w as u32, im.h as u32);
    enc.set_color(png::ColorType::Indexed);
    let depth = match pal.len() {
        1..=2 => png::BitDepth::One,
        3..=4 => png::BitDepth::Two,
        5..=16 => png::BitDepth::Four,
        _ => png::BitDepth::Eight,
    };
    enc.set_depth(depth);
    enc.set_palette(pal.iter().flat_map(|c| [c.r, c.g, c.b]).collect::<Vec<_>>());
    if let Some(last) = pal.iter().rposition(|c| c.a != 255) {
        enc.set_trns(pal[..=last].iter().map(|c| c.a).collect::<Vec<_>>());
    }
    // Indexed rows have a one-byte filter prefix, then MSB-first packed indices.
    let bits = depth as usize;
    let stride = (im.w * bits).div_ceil(8) + 1;
    let mut raw = vec![0; stride * im.h];
    let empty = vec![0; im.w];
    let mut trial = vec![0; im.w];
    let mut prev = empty.as_slice();
    // Each frequency lies in 0..=width. All five filters share this table.
    let entropy = if adaptive {
        (0..=im.w)
            .map(|v| (v as f64) * (v.max(1) as f64).log2())
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    for (row, src) in raw.chunks_exact_mut(stride).zip(indices.chunks_exact(im.w)) {
        check(cancel)?;
        if adaptive {
            filter(row, src, prev, &mut trial, &entropy);
            prev = src;
        } else if bits == 8 {
            row[1..].copy_from_slice(src);
        } else {
            for (i, &idx) in src.iter().enumerate() {
                row[1 + i * bits / 8] |= idx << (8 - bits - i * bits % 8);
            }
        }
    }
    if adaptive {
        refine_filter(&mut raw, &indices, im.w, cancel)?;
        // Limit the extra probes to large, byte-wide index streams.
        if indices.len() >= LARGE {
            try_unfiltered(&mut raw, &indices, im.w, cancel)?;
        }
    }
    drop(indices);
    if flat {
        return flat_deflate(enc, &raw, level, exact, cancel);
    }
    deflate(enc, &raw, level, cancel)
}

fn deflate(
    enc: png::Encoder<'_, BufWriter<&mut File>>,
    raw: &[u8],
    level: u8,
    cancel: &Cancel,
) -> Result<()> {
    check(cancel)?;
    let mut compressed = vec![0; zlib_compress_bound(raw.len())];
    let len = Compressor::new(Level::new(level).unwrap())
        .zlib_compress_into(raw, &mut compressed)
        .map_err(|e| Error::new("E_INTERNAL", format!("PNG DEFLATE {e:?}")))?;
    check(cancel)?;
    let mut writer = enc.write_header().map_err(write_error)?;
    writer
        .write_chunk(png::chunk::IDAT, &compressed[..len])
        .map_err(write_error)?;
    writer.finish().map_err(write_error)
}

// Plain PNG conversion retains the original 16-bit samples. Compare the full
// decoded values after publishing to the stage, not just the RGBA8 high bytes.
pub fn deep(
    file: &mut File,
    out: Option<&mut File>,
    cancel: &Cancel,
) -> Result<(png::ColorType, [u8; 32])> {
    use sha2::{Digest, Sha256};
    use std::io::{BufReader, Seek};
    file.rewind()?;
    let mut d = png::Decoder::new(BufReader::new(file));
    d.set_ignore_iccp_chunk(true);
    d.set_ignore_text_chunk(true);
    d.set_transformations(png::Transformations::EXPAND);
    let mut reader = d.read_info().map_err(Error::read)?;
    let len = reader
        .output_buffer_size()
        .filter(|&n| n <= 400_000_000)
        .ok_or_else(|| Error::unsupported("16 位 PNG 的解码缓冲超限"))?;
    let mut samples = vec![0; len];
    let frame = reader.next_frame(&mut samples).map_err(Error::read)?;
    reader.finish().map_err(Error::read)?;
    if frame.bit_depth != png::BitDepth::Sixteen || frame.buffer_size() != len {
        return Err(Error::read("PNG 位深或缓冲尺寸不符"));
    }
    check(cancel)?;
    if let Some(file) = out {
        let mut enc = png::Encoder::new(BufWriter::new(file), frame.width, frame.height);
        enc.set_depth(frame.bit_depth);
        enc.set_color(frame.color_type);
        let mut writer = enc.write_header().map_err(write_error)?;
        writer.write_image_data(&samples).map_err(write_error)?;
        writer.finish().map_err(write_error)?;
    }
    Ok((frame.color_type, Sha256::digest(&samples).into()))
}

// Clear BFINAL on the last block of one independent DEFLATE stream, then
// append an empty stored block. The three zero header bits and alignment
// padding let the next stream start on a byte boundary. Keep decoded bytes
// for back-references across internal block boundaries.
fn continue_stream(data: &mut Vec<u8>, raw: &[u8]) -> Result<()> {
    use miniz_oxide::inflate::{
        TINFLStatus,
        core::{
            BlockBoundaryState, DecompressorOxide, decompress,
            inflate_flags::{
                TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY, TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
            },
        },
    };
    let invalid = || Error::new("E_INTERNAL", "PNG DEFLATE block boundary");
    let mut decoded = vec![0; raw.len() + 1];
    let (mut read, mut written) = (0usize, 0usize);
    let mut state = BlockBoundaryState::default();
    loop {
        let pos = read * 8 - usize::from(state.num_bits);
        let header = data.get_mut(pos / 8).ok_or_else(invalid)?;
        let mask = 1 << (pos % 8);
        let last = *header & mask != 0;
        *header &= !mask;
        // The header bit may already be buffered from the previous block.
        state.bit_buf &= !1;
        let mut decoder = DecompressorOxide::from_block_boundary_state(&state);
        let (status, n, m) = decompress(
            &mut decoder,
            &data[read..],
            &mut decoded,
            written,
            TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY | TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
        );
        if status != TINFLStatus::BlockBoundary {
            return Err(invalid());
        }
        read += n;
        written += m;
        state = decoder.block_boundary_state().ok_or_else(invalid)?;
        if last {
            break;
        }
    }
    if read != data.len() || &decoded[..written] != raw {
        return Err(invalid());
    }
    data[read - 1] &= 0xff >> state.num_bits;
    if state.num_bits < 3 {
        data.push(0);
    }
    data.extend_from_slice(&[0, 0, 0xff, 0xff]);
    Ok(())
}

// Independent streams lose the previous 32 KiB of match history. For an
// exact palette, spend part of the saved quantization memory on longer
// streams. Otherwise keep worker scratch small after quantization.
fn flat_deflate(
    enc: png::Encoder<'_, BufWriter<&mut File>>,
    raw: &[u8],
    level: u8,
    exact: bool,
    cancel: &Cancel,
) -> Result<()> {
    check(cancel)?;
    let compress = |region: &[u8], last: bool| -> Result<Vec<u8>> {
        let mut encoder = Compressor::new(Level::new(level).unwrap());
        let mut result = Vec::new();
        let block = if exact { 1536 * 1024 } else { 128 * 1024 };
        let size = region.len().div_ceil(region.len().div_ceil(block));
        let mut chunks = region.chunks(size);
        while let Some(chunk) = chunks.next() {
            check(cancel)?;
            let mut compressed = encoder.deflate_compress(chunk);
            check(cancel)?;
            if !last || chunks.len() > 0 {
                continue_stream(&mut compressed, chunk)?;
            }
            if result.is_empty() {
                result = compressed;
            } else {
                result.extend_from_slice(&compressed);
            }
        }
        Ok(result)
    };
    let lanes = if raw.len() >= 2 * 1024 * 1024 { 3 } else { 2 };
    let parts = std::thread::scope(|scope| -> Result<Vec<Vec<u8>>> {
        let mut pieces = raw.chunks(raw.len().div_ceil(lanes));
        let last = pieces.next_back().unwrap();
        let mut jobs = Vec::new();
        let compress = &compress;
        for piece in pieces {
            jobs.push(
                std::thread::Builder::new()
                    .spawn_scoped(scope, move || compress(piece, false))
                    .map_err(|e| Error::new("E_INTERNAL", e))?,
            );
        }
        let right = compress(last, true);
        let mut parts = Vec::with_capacity(lanes);
        for job in jobs {
            parts.push(
                job.join()
                    .map_err(|_| Error::new("E_INTERNAL", "PNG DEFLATE thread"))??,
            );
        }
        parts.push(right?);
        Ok(parts)
    })?;
    check(cancel)?;
    let mut writer = enc.write_header().map_err(write_error)?;
    // One zlib envelope for all IDAT chunks. 32 KiB window, no dictionary.
    writer
        .write_chunk(png::chunk::IDAT, &[0x78, 0xda])
        .map_err(write_error)?;
    for part in parts {
        writer
            .write_chunk(png::chunk::IDAT, &part)
            .map_err(write_error)?;
    }
    writer
        .write_chunk(
            png::chunk::IDAT,
            &libdeflate_nrp::adler32(raw).to_be_bytes(),
        )
        .map_err(write_error)?;
    writer.finish().map_err(write_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_palette_preserves_hidden_colors_and_falls_back() -> Result<()> {
        let mut im = Raster {
            w: 257,
            h: 1,
            rgba: (0..=255)
                .flat_map(|i| [i, 0, 1, 0])
                .chain([0, 0, 1, 0])
                .collect(),
        };
        let cancel = Cancel::new(false);
        let (pal, indices) = exact_palette(&im, 256, &cancel)?.unwrap();
        assert_eq!(pal.len(), 256);
        assert_eq!(indices[256], 0);
        assert_eq!(pal[255], imagequant::RGBA::new(255, 0, 1, 0));
        im.rgba[256 * 4 + 3] = 255;
        assert!(exact_palette(&im, 256, &cancel)?.is_none());
        assert_eq!(
            exact_palette(&im, 256, &Cancel::new(true))
                .unwrap_err()
                .code,
            "E_CANCELLED"
        );
        Ok(())
    }

    #[test]
    fn unfiltered_row_boundaries_use_zero() -> Result<()> {
        let mut palette: Vec<_> = (0..3).map(|x| imagequant::RGBA::new(x, 2, 3, 0)).collect();
        let mut indices = [1, 2, 1, 0, 1, 1];
        zero_edges(&mut palette, &mut indices, 3, &Cancel::new(false))?;
        assert_eq!(indices, [0, 2, 0, 1, 0, 0]);
        assert_eq!(palette[0].r, 1);
        assert_eq!(palette[1].r, 0);
        Ok(())
    }

    #[test]
    fn join_stored_fixed_and_dynamic_blocks() -> Result<()> {
        use libdeflate_nrp::{deflate_compress, deflate_decompress_vec};
        // Vary the final symbol and padding. Include stored multi-block data
        // and back-references which cross the compressor's split point.
        let mut joined = Vec::new();
        let mut expected = Vec::new();
        let mut types = [false; 3];
        for n in 1..=8 {
            let mut src = vec![0; 64];
            src.extend(190..190 + n);
            let mut part = deflate_compress(&src, Level::L6);
            types[((part[0] >> 1) & 3) as usize] = true;
            continue_stream(&mut part, &src)?;
            joined.extend_from_slice(&part);
            expected.extend_from_slice(&src);
        }
        let data: Vec<_> = (0..330_000).map(|i| (i % 241) as u8).collect();
        for level in [Level::L0, Level::L8] {
            let mut part = deflate_compress(&data, level);
            types[((part[0] >> 1) & 3) as usize] = true;
            continue_stream(&mut part, &data)?;
            joined.extend_from_slice(&part);
            expected.extend_from_slice(&data);
        }
        assert_eq!(types, [true; 3]);
        joined.extend(deflate_compress(b"end", Level::L6));
        expected.extend_from_slice(b"end");
        assert_eq!(
            deflate_decompress_vec(&joined, expected.len()).unwrap(),
            expected
        );
        assert!(continue_stream(&mut vec![], b"").is_err());
        Ok(())
    }

    #[test]
    fn flat_png_roundtrip_and_cancellation() -> Result<()> {
        let mut raster = Raster {
            w: 1025,
            h: 1024,
            rgba: vec![0; 1025 * 1024 * 4],
        };
        let palette: Vec<_> = (0..32)
            .map(|c| imagequant::RGBA::new(c, 0, 255 - c, c * 8))
            .collect();
        let indices: Vec<_> = (0..raster.w * raster.h)
            .map(|i| ((i / 32) % 32) as u8)
            .collect();
        for (pixel, &index) in raster.rgba.as_chunks_mut::<4>().0.iter_mut().zip(&indices) {
            let c = palette[usize::from(index)];
            *pixel = [c.r, c.g, c.b, c.a];
        }
        let mut file = tempfile::tempfile()?;
        let cancel = Cancel::new(false);
        indexed(&raster, (palette, indices), &mut file, true, &cancel)?;
        let info = crate::image::header(&mut file)?;
        assert_eq!(
            crate::image::decode(&mut file, &info, &cancel)?.rgba,
            raster.rgba
        );
        let mut file = tempfile::tempfile()?;
        let enc = png::Encoder::new(BufWriter::new(&mut file), 1025, 1024);
        let e = flat_deflate(enc, &raster.rgba, 10, true, &Cancel::new(true)).unwrap_err();
        assert_eq!(e.code, "E_CANCELLED");
        assert_eq!(file.metadata()?.len(), 0);
        Ok(())
    }
}
