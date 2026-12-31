use crate::{Cancel, Error, Result, check, image::Raster};

pub fn color(value: &str) -> Result<[u8; 4]> {
    let s = value.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    let invalid = || Error::argument("颜色须为 #RGB、#RRGGBB 或 #RRGGBBAA");
    if !s.as_bytes().iter().all(u8::is_ascii_hexdigit) {
        return Err(invalid());
    }
    let mut c = [255; 4];
    match s.len() {
        3 => {
            for (i, b) in s.chars().enumerate() {
                c[i] = b.to_digit(16).unwrap() as u8 * 17;
            }
        }
        6 | 8 => {
            for (i, b) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
                c[i] = u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16)
                    .map_err(|_| invalid())?;
            }
        }
        _ => return Err(invalid()),
    }
    Ok(c)
}

pub fn opaque(value: &str) -> Result<[u8; 4]> {
    let c = color(value)?;
    if c[3] != 255 {
        return Err(Error::argument("背景色必须完全不透明"));
    }
    Ok(c)
}

pub fn flatten(im: &mut Raster, bg: [u8; 4]) {
    for p in im.rgba.as_chunks_mut::<4>().0 {
        if p[3] != 255 {
            let a = p[3] as u32;
            for i in 0..3 {
                p[i] = ((a * p[i] as u32 + (255 - a) * bg[i] as u32 + 127) / 255) as u8;
            }
            p[3] = 255;
        }
    }
}

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

pub fn grayscale(
    im: &mut Raster,
    levels: usize,
    dither: &str,
    bg: [u8; 4],
    cancel: &Cancel,
) -> Result<()> {
    if !matches!(levels, 2 | 4 | 16 | 256)
        || !matches!(dither, "fs" | "ordered" | "none")
        || (levels == 256 && dither != "none")
    {
        return Err(Error::argument(
            "灰阶只支持 2、4、16、256。256 级不支持抖动",
        ));
    }
    let fs = dither == "fs";
    let n = (levels - 1) as f64;
    let mut cur = vec![0.; if fs { im.w + 2 } else { 0 }];
    let mut next = cur.clone();
    for (y, row) in im.rgba.chunks_exact_mut(4 * im.w).enumerate() {
        check(cancel)?;
        let back = fs && y % 2 == 1;
        for col in 0..im.w {
            let x = if back { im.w - 1 - col } else { col };
            let p = &mut row[4 * x..4 * x + 4];
            let a = p[3] as f64 / 255.;
            let c = |i: usize| a * p[i] as f64 + (1. - a) * bg[i] as f64;
            let mut v = (0.299 * c(0) + 0.587 * c(1) + 0.114 * c(2)).round();
            if fs {
                v += cur[x + 1];
            }
            if dither == "ordered" {
                v += ((BAYER[y % 4][x % 4] as f64 + 0.5) / 16. - 0.5) * 255. / n;
            }
            v = v.clamp(0., 255.);
            let q = if levels == 256 {
                v
            } else {
                ((v * n / 255.).round() * 255. / n).round()
            };
            if fs {
                let (before, after) = if back { (x + 2, x) } else { (x, x + 2) };
                let err = v - q;
                cur[after] += err * 7. / 16.;
                next[before] += err * 3. / 16.;
                next[x + 1] += err * 5. / 16.;
                next[after] += err / 16.;
            }
            p.copy_from_slice(&[q as u8, q as u8, q as u8, 255]);
        }
        if fs {
            std::mem::swap(&mut cur, &mut next);
            next.fill(0.);
        }
    }
    Ok(())
}

#[test]
fn checked_color() {
    assert_eq!(color("#Bf0").unwrap(), [187, 255, 0, 255]);
    assert_eq!(color("11223344").unwrap(), [17, 34, 51, 68]);
    assert!(opaque("#000000fe").is_err());
    assert!(color("字").is_err());
}
