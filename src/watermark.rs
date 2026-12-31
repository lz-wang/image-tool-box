use crate::{
    Cancel, Error, Result, check,
    files::{self, Target},
    geometry,
    image::{self, Raster},
    pixels,
};
use ab_glyph::{Font, FontArc, ScaleFont, point};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

pub struct Options {
    pub text: Option<String>,
    pub image: Option<PathBuf>,
    pub font: Option<PathBuf>,
    pub position: String,
    pub repeat: bool,
    pub opacity: f64,
    pub margin: f64,
    pub scale: f64,
    pub font_size: usize,
    pub color: Option<String>,
    pub space: u32,
    pub angle: i32,
    pub max_working_bytes: usize,
}

fn font(o: &Options, text: &str, plan: &Target<'_>) -> Result<FontArc> {
    let read = |path: &Path| -> Result<FontArc> {
        let file = files::open(path)?;
        plan.protect(&file)?;
        let mut data = Vec::new();
        const LIMIT: u64 = 64 * 1024 * 1024;
        file.take(LIMIT + 1).read_to_end(&mut data)?;
        if data.len() as u64 > LIMIT {
            return Err(Error::argument("字体文件超过 64 MiB"));
        }
        FontArc::try_from_vec(data)
            .map_err(|_| Error::argument("无法读取字体，请指定有效的 TTF、OTF 或 TTC"))
    };
    let covers = |f: &FontArc| text.chars().all(|c| f.glyph_id(c).0 != 0);
    if let Some(path) = &o.font {
        let f = read(path)?;
        if !covers(&f) {
            return Err(Error::argument("指定字体缺少所需字形"));
        }
        return Ok(f);
    }
    let bundled = FontArc::try_from_slice(include_bytes!("../fonts/Go-Regular.ttf"))
        .map_err(|e| Error::new("E_INTERNAL", e))?;
    for name in [
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/usr/share/fonts/truetype/msttcorefonts/Arial.ttf",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        r"C:\Windows\Fonts\msyh.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    ] {
        let path = Path::new(name);
        if path.is_file() {
            match read(path) {
                Ok(f) if covers(&f) => return Ok(f),
                Err(e) if e.code == "E_TARGET_CONFLICT" => return Err(e),
                _ => (),
            }
        }
    }
    if covers(&bundled) {
        Ok(bundled)
    } else {
        Err(Error::argument(
            "系统字体及 Go Regular 缺少字形，请用 --font 指定字体",
        ))
    }
}

fn over(dst: &mut [u8], src: &[u8], opacity: f64) {
    let a = (src[3] as f64 * opacity).round() as u32;
    if a == 0 {
        return;
    }
    let b = dst[3] as u32 * (255 - a);
    let total = a * 255 + b;
    for i in 0..3 {
        dst[i] = ((src[i] as u32 * a * 255 + dst[i] as u32 * b + total / 2) / total) as u8;
    }
    dst[3] = ((total + 127) / 255) as u8;
}

fn text_mark(
    base: &Raster,
    o: &Options,
    text: &str,
    sz: usize,
    plan: &Target<'_>,
    cancel: &Cancel,
) -> Result<Raster> {
    if text.trim().is_empty() || text.chars().count() > 4096 || text.chars().any(char::is_control) {
        return Err(Error::argument("水印需要 1–4096 个单行可显示字符"));
    }
    let face = font(o, text, plan)?;
    let scale =
        face.as_scaled(sz as f32 * face.height_unscaled() / face.units_per_em().unwrap_or(1000.));
    let mut x = 0.;
    let mut prev = None;
    let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let mut glyphs = Vec::new();
    for c in text.chars() {
        check(cancel)?;
        let mut glyph = scale.scaled_glyph(c);
        if let Some(last) = prev {
            x += scale.kern(last, glyph.id);
        }
        prev = Some(glyph.id);
        glyph.position = point(x, 0.);
        x += scale.h_advance(glyph.id);
        if !x.is_finite() || x.abs() > 32768. {
            return Err(Error::argument("水印文字过宽"));
        }
        if let Some(outline) = face.outline_glyph(glyph) {
            let rect = outline.px_bounds();
            left = left.min(rect.min.x as i32);
            top = top.min(rect.min.y as i32);
            right = right.max(rect.max.x as i32);
            bottom = bottom.max(rect.max.y as i32);
            glyphs.push(outline);
        }
    }
    if glyphs.is_empty() {
        return Err(Error::argument("水印文字没有可见字形"));
    }
    let border = if o.repeat { 0 } else { 2usize };
    let w = (right as i64 - left as i64) as usize + 2 * border;
    let h = (bottom as i64 - top as i64) as usize + 2 * border;
    if w > 16384 || h > 16384 || w * h > 16_000_000 {
        return Err(Error::limit("水印文字尺寸超限"));
    }
    // Check the actual glyph bounds before allocating the mask and the repeat canvases.
    let mut working = 4 * base.w * base.h + 5 * w * h;
    if o.repeat {
        let side = tile_side(base, w, h)?;
        let rotated = if o.angle % 360 == 0 {
            0
        } else {
            let (rw, rh) = geometry::rotate_size(side, side, o.angle as f64)?;
            rw * rh
        };
        working += 4 * (side * side + rotated);
    }
    if working > o.max_working_bytes {
        return Err(Error::limit("文字水印工作集超过限制"));
    }
    let mut mask = vec![0u8; w * h];
    for g in glyphs {
        check(cancel)?;
        let bounds = g.px_bounds();
        let ox = (bounds.min.x as i32 - left) as usize + border;
        let oy = (bounds.min.y as i32 - top) as usize + border;
        g.draw(|x, y, c| {
            let p = &mut mask[(oy + y as usize) * w + ox + x as usize];
            *p = (*p).max((c * 255.).round() as u8);
        });
    }
    let mut ink = if let Some(s) = &o.color {
        pixels::color(s)?
    } else {
        let red = base.rgba.iter().step_by(4).map(|&v| v as u64).sum::<u64>();
        if red > 128 * (base.w * base.h) as u64 {
            [0, 0, 0, 255]
        } else {
            [255; 4]
        }
    };
    let alpha = ink[3] as f64 / 255.;
    let edge = if ink[0] as u32 + ink[1] as u32 + ink[2] as u32 > 382 {
        0
    } else {
        255
    };
    let mut mark = Raster {
        w,
        h,
        rgba: vec![0; w * h * 4],
    };
    if border != 0 {
        for (i, &m) in mask.iter().enumerate() {
            if m == 0 {
                continue;
            }
            for dy in 0..=4 {
                let j = i + (dy * w) - 2 * w - 2;
                for px in mark.rgba[j * 4..(j + 5) * 4].as_chunks_mut::<4>().0 {
                    let a = (alpha * 0.6 * m as f64).round() as u8;
                    if px[3] < a {
                        px.copy_from_slice(&[edge, edge, edge, a]);
                    }
                }
            }
        }
    }
    for (p, m) in mark.rgba.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
        ink[3] = m;
        over(p, &ink, alpha);
    }
    Ok(mark)
}

fn paste(
    base: &mut Raster,
    mark: &Raster,
    ox: i64,
    oy: i64,
    opacity: f64,
    cancel: &Cancel,
) -> Result<()> {
    for y in oy.max(0)..(oy + mark.h as i64).min(base.h as i64) {
        check(cancel)?;
        for x in ox.max(0)..(ox + mark.w as i64).min(base.w as i64) {
            let dst = (y as usize * base.w + x as usize) * 4;
            let src = ((y - oy) as usize * mark.w + (x - ox) as usize) * 4;
            over(
                &mut base.rgba[dst..dst + 4],
                &mark.rgba[src..src + 4],
                opacity,
            );
        }
    }
    Ok(())
}

fn tile_side(base: &Raster, w: usize, h: usize) -> Result<usize> {
    let side = (base.w as f64).hypot(base.h as f64) as usize + w.max(h) * 2;
    if side > 16384 || side * side > 32_000_000 {
        return Err(Error::limit("平铺水印画布超过工作集上限"));
    }
    Ok(side)
}

pub(crate) fn logo_size(short: usize, w: usize, h: usize, scale: f64) -> Result<(usize, usize)> {
    if !scale.is_finite() || scale <= 0. {
        return Err(Error::argument("水印缩放比例须为正数"));
    }
    let k = (short as f64 * scale).round().max(1.) / w.min(h) as f64;
    let (nw, nh) = (
        (w as f64 * k).round() as usize,
        (h as f64 * k).round() as usize,
    );
    if nw > 16384 || nh > 16384 || nw * nh > 50_000_000 {
        return Err(Error::limit("图片水印缩放后尺寸超限"));
    }
    Ok((nw, nh))
}

pub(crate) fn apply(
    mut base: Raster,
    o: &Options,
    plan: &Target<'_>,
    cancel: &Cancel,
) -> Result<Raster> {
    if !(0.0..=1.0).contains(&o.opacity)
        || !o.scale.is_finite()
        || o.scale <= 0.
        || !o.margin.is_finite()
        || o.margin < 0.
        || o.margin > 16384.
        || o.font_size > 4096
        || !(-360..=360).contains(&o.angle)
    {
        return Err(Error::argument("水印尺寸、边距、旋转角或不透明度无效"));
    }
    let short = base.w.min(base.h);
    let sz = if o.font_size == 0 {
        (short / 25).max(16)
    } else {
        o.font_size
    };
    let mark = match (&o.text, &o.image) {
        (Some(text), None) => text_mark(&base, o, text, sz, plan, cancel)?,
        (None, Some(path)) if !o.repeat => {
            let mut f = files::open(path)?;
            plan.protect(&f)?;
            let header = image::header(&mut f)?;
            let (w, h) = header.size();
            let (nw, nh) = logo_size(short, w, h, o.scale)?;
            let logo = image::decode(&mut f, &header, cancel)?;
            geometry::resize_exact(logo, nw, nh, "lanczos", cancel)?
        }
        _ => return Err(Error::argument("水印必须指定一种来源，平铺只支持文字")),
    };
    if o.repeat {
        let gap = if o.space == 0 {
            sz * 2
        } else {
            o.space as usize
        };
        let (dx, dy) = (mark.w + gap, mark.h + gap);
        let side = tile_side(&base, mark.w, mark.h)?;
        let mut tile = Raster {
            w: side,
            h: side,
            rgba: vec![0; side * side * 4],
        };
        for (row, y) in (0..side).step_by(dy).enumerate() {
            let shift = (dx / 2) * (row % 2);
            for x in (0..side + shift).step_by(dx) {
                paste(
                    &mut tile,
                    &mark,
                    x as i64 - shift as i64,
                    y as i64,
                    o.opacity,
                    cancel,
                )?;
            }
        }
        if o.angle % 360 != 0 {
            tile = geometry::rotate(tile, o.angle as f64, cancel)?;
        }
        let ox = (base.w as i64 - tile.w as i64) / 2;
        let oy = (base.h as i64 - tile.h as i64) / 2;
        paste(&mut base, &tile, ox, oy, 1., cancel)?;
    } else {
        let m = (short as f64 * o.margin) as i64;
        let x = base.w as i64 - mark.w as i64;
        let y = base.h as i64 - mark.h as i64;
        let (ox, oy) = match o.position.as_str() {
            "top-left" => (m, m),
            "top-right" => (x - m, m),
            "bottom-right" => (x - m, y - m),
            "bottom-left" => (m, y - m),
            "center" => (x / 2, y / 2),
            _ => return Err(Error::argument("水印位置无效")),
        };
        paste(&mut base, &mark, ox, oy, o.opacity, cancel)?;
    }
    Ok(base)
}
