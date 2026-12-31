use super::{
    FORMATS, Format, format,
    locate::{self, Corners, Point},
};
use crate::{Cancel, Error, Result, check, files::Snapshot, image};
use rxing::{
    BinaryBitmap, DecodeHints, Luma8Source, RXingResult,
    common::{HybridBinarizer, LineOrientation},
    multi::MultipleBarcodeReader,
    oned::{MultiFormatOneDReader, OneDReader},
    qrcode::cpp_port::QrReader,
};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path};

fn record(v: &RXingResult, corners: Corners) -> Result<Value> {
    let &(symbology, _) = FORMATS
        .iter()
        .find(|(_, kind)| kind == v.getBarcodeFormat())
        .ok_or_else(|| Error::read("未知条码类型"))?;
    Ok(json!({
        "symbology": symbology, "text": v.getText(),
        "points": corners.map(|[x,y]|json!({"x":x,"y":y})),
    }))
}
fn point(p: &rxing::Point) -> Point {
    [p.x.floor() as i32, p.y.floor() as i32]
}

// A scan near a tilted corner may see only a short prefix (especially
// Code39) or a different valid EAN. For predominantly tilted labels, use
// the long Sobel edges to align the bars before trying the row readers.
fn tilt(data: &[u8], w: usize, h: usize, cancel: &Cancel) -> Result<f64> {
    let (mut sum, mut xx, mut xy) = (0i64, 0i64, 0i64);
    for y in 1..h - 1 {
        check(cancel)?;
        for x in 1..w - 1 {
            let k = y * w + x;
            let p = |i: usize| i64::from(data[i]);
            let a = p(k + w + 1) - p(k - w - 1);
            let b = p(k - w + 1) - p(k + w - 1);
            let u = a + b + 2 * (p(k + 1) - p(k - 1));
            let v = a - b + 2 * (p(k + w) - p(k - w));
            xx += u * u - v * v;
            xy += 2 * u * v;
            sum += u * u + v * v;
        }
    }
    let angle = 0.5 * (xy as f64).atan2(xx as f64).to_degrees();
    if (xx as f64).hypot(xy as f64) > sum as f64 * 0.5 && (14.0..=76.0).contains(&angle.abs()) {
        Ok(angle)
    } else {
        Ok(0.)
    }
}

// Estimate the long axis of an isolated rectangular symbol. This is
// only a fallback for the rMQR detector on noticeably tilted images.
fn rectangular_angle(plane: &[u8], w: usize) -> Option<f64> {
    let (mut count, mut sx, mut sy, mut xx, mut xy, mut yy) = (0., 0., 0., 0., 0., 0.);
    for (i, &pixel) in plane.iter().enumerate() {
        if pixel >= 128 {
            continue;
        }
        let (x, y) = ((i % w) as f64, (i / w) as f64);
        count += 1.;
        sx += x;
        sy += y;
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    if count < 80. || count > plane.len() as f64 * 0.5 {
        return None;
    }
    xx -= sx * sx / count;
    yy -= sy * sy / count;
    xy -= sx * sy / count;
    let angle = 0.5 * (2. * xy).atan2(xx - yy).to_degrees();
    ((xx - yy).hypot(2. * xy) > 0.5 * (xx + yy) && (2.0..=88.0).contains(&angle.abs()))
        .then_some(angle)
}

fn aligned(
    plane: &[u8],
    w: usize,
    h: usize,
    angle: f64,
    scale: usize,
    cancel: &Cancel,
) -> Result<(Vec<u8>, usize, usize)> {
    let im = crate::Raster {
        w,
        h,
        rgba: plane.iter().flat_map(|&g| [g, g, g, 255]).collect(),
    };
    let im = if scale == 1 {
        im
    } else {
        crate::geometry::resize(
            im,
            &crate::geometry::Resize {
                width: Some(w * scale),
                height: Some(h * scale),
                fit: "stretch".into(),
                anchor: "center".into(),
                filter: "nearest".into(),
                scale: None,
            },
            cancel,
        )?
    };
    let img = crate::geometry::rotate(im, angle, cancel)?;
    let rotated = img
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[0].saturating_add(255 - p[3]))
        .collect::<Vec<_>>();
    Ok((rotated, img.w, img.h))
}

fn original(
    w: usize,
    h: usize,
    width: usize,
    height: usize,
    angle: f64,
    scale: f64,
) -> impl Fn(Point) -> Point {
    let (sin, cos) = angle.to_radians().sin_cos();
    move |[x, y]: Point| {
        let a = f64::from(x) - (width - 1) as f64 * 0.5;
        let b = f64::from(y) - (height - 1) as f64 * 0.5;
        [
            ((a * cos - b * sin) / scale + (w - 1) as f64 * 0.5).round() as i32,
            ((a * sin + b * cos) / scale + (h - 1) as f64 * 0.5).round() as i32,
        ]
    }
}

// For an isolated, tilted rMQR the main finder can miss the sub-pattern.
// Observe the outer bounds after deskew, sample the module centres and let
// rxing validate the format bits, data and error correction.
fn rectangular(
    plane: &[u8],
    w: usize,
    h: usize,
    cancel: &Cancel,
) -> Result<Option<(RXingResult, Corners)>> {
    use rxing::qrcode::{
        common::{RMQR_VERSIONS, Version},
        cpp_port::{Type, decoder::Decode},
    };
    let Some(angle) = rectangular_angle(plane, w) else {
        return Ok(None);
    };
    if !crate::geometry::rotate_size(w, h, angle).is_ok_and(|(a, b)| a * b <= 4_000_000) {
        return Ok(None);
    }
    let (pixels, width, height) = aligned(plane, w, h, angle, 1, cancel)?;
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (i, &p) in pixels.iter().enumerate() {
        if p < 128 {
            left = left.min(i % width);
            right = right.max(i % width + 1);
            top = top.min(i / width);
            bottom = bottom.max(i / width + 1);
        }
    }
    if left >= right || top >= bottom {
        return Ok(None);
    }
    let (dx, dy) = (right - left, bottom - top);
    for v in RMQR_VERSIONS.iter() {
        let size = Version::SymbolSize(v.getVersionNumber(), Type::RectMicro);
        let (cols, rows) = (size.x as usize, size.y as usize);
        if dx < cols || dy < rows || (dx * rows).abs_diff(dy * cols) > 3 * (rows + cols) {
            continue;
        }
        for reverse in [false, true] {
            let pixel = |x: usize, y: usize| {
                let (x, y) = if reverse {
                    (cols - 1 - x, rows - 1 - y)
                } else {
                    (x, y)
                };
                let px = left + (2 * x + 1) * dx / (2 * cols);
                let py = top + (2 * y + 1) * dy / (2 * rows);
                pixels[py * width + px] < 128
            };
            // The 7x7 finder has a solid perimeter. Do not send arbitrary
            // elongated objects to the payload decoder.
            if !(0..7).all(|x| pixel(x, 0) && pixel(0, x) && pixel(x, 6) && pixel(6, x)) {
                continue;
            }
            let mut bits =
                rxing::common::BitMatrix::new(cols as u32, rows as u32).map_err(Error::read)?;
            for y in 0..rows {
                for x in 0..cols {
                    if pixel(x, y) {
                        bits.set(x as u32, y as u32);
                    }
                }
            }
            if let Ok(value) = Decode(&bits)
                && value.isValid()
            {
                let mut corners = [[left, top], [right, top], [right, bottom], [left, bottom]]
                    .map(|p| p.map(|v| v as i32))
                    .map(original(w, h, width, height, angle, 1.));
                if reverse {
                    corners.rotate_left(2);
                }
                let result =
                    RXingResult::with_decoder_result(value, &[], Format::RECTANGULAR_MICRO_QR_CODE);
                return Ok(Some((result, corners)));
            }
        }
    }
    Ok(None)
}

fn scan_matrix(
    plane: &[u8],
    w: usize,
    h: usize,
    hints: &DecodeHints,
) -> Result<Vec<(RXingResult, Corners)>> {
    let source = Luma8Source::new_with_slice(plane, w as u32, h as u32).map_err(Error::read)?;
    let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
    let mut out = vec![];
    for result in QrReader
        .decode_multiple_with_hints(&mut bitmap, hints)
        .map_err(Error::read)?
    {
        let [a, b, d, c] = result.getPoints() else {
            return Err(Error::read("二维码角点数量错误"));
        };
        let corners = [point(a), point(b), point(c), point(d)];
        out.push((result, corners));
    }
    Ok(out)
}

// The generic reader rotates a complete Gray8 image to scan columns. Keep
// the scanline algorithm but request columns directly. This also avoids
// missing narrow labels on tall images when the default step exceeds 32 px.
fn scan_lines(
    data: &[u8],
    width: usize,
    height: usize,
    hints: &DecodeHints,
    remaining: &mut usize,
    cancel: &Cancel,
) -> Result<Option<RXingResult>> {
    let source =
        Luma8Source::new_with_slice(data, width as u32, height as u32).map_err(Error::read)?;
    let bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
    let mut reader = MultiFormatOneDReader::new(hints);
    for (dir, lines, length) in [
        (LineOrientation::Row, height, width),
        (LineOrientation::Column, width, height),
    ] {
        let step = (lines / 256).clamp(1, 32);
        let vertical = dir == LineOrientation::Column;
        for k in 0..=lines.div_ceil(step) {
            check(cancel)?;
            let delta = k.div_ceil(2) * step;
            let Some(i) = (if k % 2 == 0 {
                (lines / 2).checked_sub(delta)
            } else {
                Some(lines / 2 + delta)
            }) else {
                break;
            };
            if i >= lines {
                continue;
            }
            let line = if vertical { lines - i - 1 } else { i };
            *remaining = remaining
                .checked_sub(length)
                .ok_or_else(|| Error::unsupported("条码扫描工作量超限"))?;
            let Ok(mut row) = bitmap.get_black_line(line, dir) else {
                continue;
            };
            for backwards in [false, true] {
                if backwards {
                    row.to_mut().reverse()
                }
                if let Ok(mut found) = reader.decode_row(line as u32, &row, hints) {
                    for p in found.getPointsMut() {
                        if backwards {
                            p.x = length as f32 - 1.0 - p.x
                        }
                        if vertical {
                            std::mem::swap(&mut p.x, &mut p.y)
                        }
                    }
                    return Ok(Some(found));
                }
            }
        }
    }
    Ok(None)
}

fn scan_bars(
    plane: &mut [u8],
    w: usize,
    h: usize,
    hints: &DecodeHints,
    cancel: &Cancel,
) -> Result<Vec<(RXingResult, Corners)>> {
    let mut codes = vec![];
    let mut remaining = 500_000_000usize;
    let angle = if plane.len() <= 8_000_000 {
        tilt(plane, w, h, cancel)?
    } else {
        0.
    };
    let scale = if w.max(h) < 3000 && w * h <= 1_000_000 {
        2
    } else {
        1
    };
    let mut rotated;
    let (data, width, height, angle, scale) = if angle != 0.
        && crate::geometry::rotate_size(w * scale, h * scale, angle)
            .is_ok_and(|(a, b)| a * b <= 16_000_000)
    {
        let (buffer, width, height) = aligned(plane, w, h, angle, scale, cancel)?;
        rotated = buffer;
        let data = rotated.as_mut_slice();
        // Suppress single-row aliasing that can yield valid but wrong
        // EAN checksums on a twice-resampled barcode.
        let mut column = vec![0usize; height + 1];
        for x in 0..width {
            check(cancel)?;
            for y in 0..height {
                column[y + 1] = column[y] + usize::from(data[y * width + x]);
            }
            for y in 4..height - 4 {
                data[y * width + x] = ((column[y + 5] - column[y - 4]) / 9) as u8;
            }
        }
        (data, width, height, angle, scale as f64)
    } else {
        (&mut *plane, w, h, 0., 1.)
    };
    let original = original(w, h, width, height, angle, scale);
    loop {
        check(cancel)?;
        if codes.len() > 255 {
            return Err(Error::unsupported("条码扫描工作量超限"));
        }
        let Some(result) = scan_lines(data, width, height, hints, &mut remaining, cancel)? else {
            break;
        };
        let [a, b, ..] = result.getPoints() else {
            return Err(Error::read("一维码扫描线不完整"));
        };
        let corners = locate::linear(
            data,
            width,
            point(a),
            point(b),
            *result.getBarcodeFormat() == Format::CODE_39,
            &mut remaining,
            cancel,
        )?;
        locate::validate(&corners, width, height)?;
        locate::mask(data, width, &corners);
        codes.push((result, corners.map(&original)));
    }
    Ok(codes)
}

fn scan(
    mut plane: Vec<u8>,
    w: usize,
    h: usize,
    formats: HashSet<Format>,
    cancel: &Cancel,
) -> Result<Vec<Value>> {
    let qr = FORMATS[..3].iter().any(|(_, f)| formats.contains(f));
    let linear = FORMATS[3..].iter().any(|(_, f)| formats.contains(f));
    let rmqr = formats.contains(&Format::RECTANGULAR_MICRO_QR_CODE);
    let hints = DecodeHints {
        TryHarder: Some(true),
        PossibleFormats: Some(formats),
        ..Default::default()
    };
    let mut codes = vec![];

    // Normalize reduced contrast before the local threshold pass. On uniform
    // input there is no barcode and inverting the bitmap adds no evidence.
    let lo = *plane.iter().min().unwrap();
    let hi = *plane.iter().max().unwrap();
    if hi == lo || w.min(h) < 3 {
        return Ok(codes);
    }
    if hi - lo < 160 {
        for x in &mut plane {
            *x = (u16::from(*x - lo) * 255 / u16::from(hi - lo)) as u8;
        }
    }
    for inverted in [false, true] {
        if inverted {
            for x in &mut plane {
                *x = 255 - *x;
            }
        }
        check(cancel)?;
        if qr {
            let mut results = scan_matrix(&plane, w, h, &hints)?;
            if rmqr
                && plane.len() <= 1_000_000
                && (results.is_empty()
                    || results.len() == 1
                        && *results[0].0.getBarcodeFormat() == Format::RECTANGULAR_MICRO_QR_CODE)
                && let Some(found) = rectangular(&plane, w, h, cancel)?
                && (results.is_empty() || results[0].0.getText() == found.0.getText())
            {
                results = vec![found];
            }
            for (result, corners) in results {
                locate::validate(&corners, w, h)?;
                codes.push(record(&result, corners)?);
                locate::mask(&mut plane, w, &corners);
            }
        }
        // The generic recursive reader collapses equal payloads and can return
        // points from clipped scanlines. Locate and mask one symbol at a time.
        if linear {
            for (result, corners) in scan_bars(&mut plane, w, h, &hints, cancel)? {
                locate::validate(&corners, w, h)?;
                codes.push(record(&result, corners)?);
                locate::mask(&mut plane, w, &corners);
            }
        }
        if codes.len() > 255 {
            return Err(Error::unsupported("条码数量超过 255"));
        }
    }
    Ok(codes)
}

pub fn decode(path: &Path, types: &[&str], cancel: &Cancel) -> Result<Value> {
    let formats = if types.is_empty() {
        FORMATS.into_iter().map(|(_, f)| f).collect()
    } else {
        types
            .iter()
            .map(|name| format(name).map(|(_, f)| f))
            .collect::<Result<HashSet<_>>>()?
    };
    let mut snap = Snapshot::capture(path, cancel)?;
    let info = image::barcode_header(&mut snap.file)?;
    let (w, h) = info.size();
    if super::decode_working_bytes(w, h) > 512 << 20 {
        return Err(Error::unsupported("条码解码工作集超过 512 MiB"));
    }
    let plane = super::gray::read(&mut snap.file, info, cancel)?;
    let codes = scan(plane, w, h, formats, cancel)?;
    check(cancel)?;
    Ok(json!({
        "schema_version": "itb.barcode.decode.v1",
        "input": {"path": path.to_string_lossy(), "width": w, "height": h},
        "codes": codes,
    }))
}
