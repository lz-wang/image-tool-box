//! Dimension planning and straight RGBA transforms. Inputs use display orientation.
use crate::{Cancel, Error, Result, check, image::Raster};
use std::{f64::consts::PI, thread};

#[derive(Debug, Default)]
pub struct Resize {
    pub width: Option<usize>,
    pub height: Option<usize>,
    pub scale: Option<String>,
    pub fit: String,
    pub anchor: String,
    pub filter: String,
}

#[derive(Debug, Default)]
pub struct Crop {
    pub width: Option<String>,
    pub height: Option<String>,
    pub anchor: String,
}

type Size = (usize, usize);

fn admit((w, h): Size) -> Result<Size> {
    if w == 0 || h == 0 {
        return Err(Error::argument("图片宽高必须大于 0"));
    }
    if w > 16384 || h > 16384 || w * h > 50_000_000 {
        return Err(Error::limit("尺寸超限，单边最多 16384，最多 5000 万像素"));
    }
    Ok((w, h))
}

fn source(im: &Raster, cancel: &Cancel) -> Result<Size> {
    check(cancel)?;
    let size = admit((im.w, im.h))?;
    if im.rgba.len() != im.w * im.h * 4 {
        return Err(Error::argument("RGBA 缓冲区与图片尺寸不符"));
    }
    Ok(size)
}

fn percentage(side: usize, text: &str, crop: bool) -> Result<usize> {
    let p = text
        .strip_suffix('%')
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|p| p.is_finite() && *p > 0. && (!crop || *p <= 100.))
        .ok_or_else(|| {
            Error::argument(if crop {
                "裁剪百分比必须在 (0%, 100%] 范围内"
            } else {
                "缩放比例必须为正百分比，例如 50%"
            })
        })?;
    Ok(((side as f64 * p / 100.).round() as usize).max(1))
}

// Each coordinate represents the number of half-margins from the start edge.
#[derive(Clone, Copy)]
struct Anchor(usize, usize);

impl Anchor {
    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "top-left" => Self(0, 0),
            "top" => Self(1, 0),
            "top-right" => Self(2, 0),
            "left" => Self(0, 1),
            "center" => Self(1, 1),
            "right" => Self(2, 1),
            "bottom-left" => Self(0, 2),
            "bottom" => Self(1, 2),
            "bottom-right" => Self(2, 2),
            _ => return Err(Error::argument(format!("不支持的锚点 {s}"))),
        })
    }
}

fn crop_plan(w: usize, h: usize, opt: &Crop) -> Result<(Size, Anchor)> {
    admit((w, h))?;
    let anchor = Anchor::parse(&opt.anchor)?;
    let dim = |value: &Option<String>, side| match value {
        Some(text) => percentage(side, text, true),
        None => Ok(side),
    };
    match anchor {
        Anchor(1, 0 | 2) if opt.height.is_none() || opt.width.is_some() => {
            return Err(Error::argument("上下裁剪只能指定 --height"));
        }
        Anchor(0 | 2, 1) if opt.width.is_none() || opt.height.is_some() => {
            return Err(Error::argument("左右裁剪只能指定 --width"));
        }
        Anchor(1, 0 | 2) | Anchor(0 | 2, 1) => (),
        _ if opt.width.is_none() || opt.height.is_none() => {
            return Err(Error::argument(
                "中心和四角裁剪必须同时指定 --width 和 --height",
            ));
        }
        _ => (),
    }
    Ok(((dim(&opt.width, w)?, dim(&opt.height, h)?), anchor))
}

pub fn crop_size(w: usize, h: usize, opt: &Crop) -> Result<Size> {
    Ok(crop_plan(w, h, opt)?.0)
}

pub fn crop(im: Raster, opt: &Crop, cancel: &Cancel) -> Result<Raster> {
    source(&im, cancel)?;
    let (size, anchor) = crop_plan(im.w, im.h, opt)?;
    clip(im, size, anchor, cancel)
}

fn clip(mut im: Raster, (w, h): Size, anchor: Anchor, cancel: &Cancel) -> Result<Raster> {
    if (im.w, im.h) == (w, h) {
        return Ok(im);
    }
    let left = (im.w - w) * anchor.0 / 2;
    let top = (im.h - h) * anchor.1 / 2;
    for y in 0..h {
        check(cancel)?;
        let start = ((y + top) * im.w + left) * 4;
        im.rgba.copy_within(start..start + 4 * w, y * 4 * w);
    }
    im.rgba.truncate(w * h * 4);
    Ok(Raster {
        w,
        h,
        rgba: im.rgba,
    })
}

// Preserve imaging's order of operations. Small inputs are resized before
// cropping to avoid rounding the source crop to only a few pixels.
struct ResizePlan {
    before: Size,
    scaled: Size,
    output: Size,
    anchor: Anchor,
    filter: Filter,
}

fn derived(side: usize, other: usize, target: usize) -> usize {
    ((side as f64 * target as f64 / other as f64 + 0.5) as usize).max(1)
}

fn resize_plan(w: usize, h: usize, opt: &Resize) -> Result<ResizePlan> {
    let input = admit((w, h))?;
    let filter = Filter::parse(&opt.filter)?;
    let name = opt.anchor.trim().to_ascii_lowercase();
    let anchor = Anchor::parse(if name.is_empty() { "center" } else { &name })?;
    let fit = match opt.fit.as_str() {
        "" => "fit",
        mode @ ("fit" | "stretch" | "fill") => mode,
        _ => return Err(Error::argument("不支持的 --fit")),
    };
    let mut before = input;
    let mut output = match (opt.width, opt.height, opt.scale.as_deref()) {
        (None, None, Some(p)) => (percentage(w, p, false)?, percentage(h, p, false)?),
        (_, _, Some(_)) => return Err(Error::argument("--scale 不能与指定尺寸一起使用")),
        (Some(0), _, _) | (_, Some(0), _) => return Err(Error::argument("目标宽高必须大于 0")),
        (Some(x), Some(y), _) => (x, y),
        _ if fit == "fill" => return Err(Error::argument("fill 必须同时指定宽和高")),
        (Some(x), None, _) => (x, derived(h, w, x)),
        (None, Some(y), _) => (derived(w, h, y), y),
        _ => return Err(Error::argument("请指定目标尺寸或 --scale")),
    };
    let mut scaled = output;
    if let (Some(x), Some(y)) = (opt.width, opt.height) {
        let ratio = w as f64 / h as f64;
        let target = x as f64 / y as f64;
        match fit {
            "fit" => {
                // A two-sided fit only shrinks. Truncate the short side.
                output = if w <= x && h <= y {
                    input
                } else if ratio > target {
                    (x, ((x as f64 / ratio) as usize).max(1))
                } else {
                    (((y as f64 * ratio) as usize).max(1), y)
                };
                scaled = output;
            }
            "fill" => {
                admit(output)?;
                if w >= 100 && h >= 100 {
                    before = if ratio < target {
                        (w, derived(w, x, y))
                    } else {
                        (derived(h, y, x), h)
                    };
                } else {
                    scaled = if ratio < target {
                        (x, derived(h, w, x))
                    } else {
                        (derived(w, h, y), y)
                    };
                }
            }
            _ => (),
        }
    }
    admit(scaled)?;
    if !matches!(filter, Filter::Nearest) {
        admit((scaled.0, before.1))?;
    }
    Ok(ResizePlan {
        before,
        scaled,
        output,
        anchor,
        filter,
    })
}

pub fn resize_size(w: usize, h: usize, opt: &Resize) -> Result<Size> {
    Ok(resize_plan(w, h, opt)?.output)
}

// Separable filters retain a horizontal intermediate before rendering the final rows.
// A fill can use a much larger intermediate than its cropped destination.
pub(crate) fn resize_working_bytes(w: usize, h: usize, opt: &Resize) -> Result<usize> {
    let plan = resize_plan(w, h, opt)?;
    let largest = (w * h).max(plan.scaled.0 * plan.scaled.1);
    let horizontal = if matches!(plan.filter, Filter::Nearest) {
        0
    } else {
        plan.scaled.0 * plan.before.1
    };
    Ok((12 * largest).max(4 * (largest + horizontal)))
}

pub fn resize(im: Raster, opt: &Resize, cancel: &Cancel) -> Result<Raster> {
    source(&im, cancel)?;
    let plan = resize_plan(im.w, im.h, opt)?;
    let im = clip(im, plan.before, plan.anchor, cancel)?;
    let im = resample(im, plan.scaled, plan.filter, cancel)?;
    clip(im, plan.output, plan.anchor, cancel)
}

pub fn resize_exact(
    im: Raster,
    w: usize,
    h: usize,
    filter: &str,
    cancel: &Cancel,
) -> Result<Raster> {
    resize(
        im,
        &Resize {
            width: Some(w),
            height: Some(h),
            fit: "stretch".into(),
            filter: filter.into(),
            ..Resize::default()
        },
        cancel,
    )
}

thread_local! {
    static SERIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// A bounded executor can already run multiple image operations concurrently.
// Avoid creating an additional worker pool per operation, including on unwind.
pub(crate) fn serial<T>(op: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SERIAL.set(self.0);
        }
    }
    let _guard = Restore(SERIAL.replace(true));
    op()
}

// Each worker owns disjoint output rows. Small images stay single-threaded.
fn render(
    (w, h): Size,
    cancel: &Cancel,
    draw: impl Fn(usize, &mut [[u8; 4]]) + Sync,
) -> Result<Raster> {
    check(cancel)?;
    let mut rgba = vec![0; w * h * 4];
    let workers = if SERIAL.get() || w * h < 65536 {
        1
    } else {
        thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8)
            .min(h)
    };
    let rows = h.div_ceil(workers);
    let run = |start: usize, buf: &mut [u8]| -> Result<()> {
        for (i, line) in buf.chunks_exact_mut(w * 4).enumerate() {
            check(cancel)?;
            draw(start + i, line.as_chunks_mut::<4>().0);
        }
        Ok(())
    };
    if workers == 1 {
        run(0, &mut rgba)?;
    } else {
        thread::scope(|scope| -> Result<()> {
            let mut jobs = Vec::with_capacity(workers);
            for (i, buf) in rgba.chunks_mut(rows * w * 4).enumerate() {
                let run = &run;
                jobs.push(thread::Builder::new().spawn_scoped(scope, move || run(i * rows, buf))?);
            }
            for job in jobs {
                job.join()
                    .map_err(|_| Error::new("E_INTERNAL", "图像变换线程异常退出"))??;
            }
            Ok(())
        })?;
    }
    check(cancel)?;
    Ok(Raster { w, h, rgba })
}

#[derive(Clone, Copy)]
enum Filter {
    Nearest,
    Linear,
    Mitchell,
    CatmullRom,
    Lanczos,
}

impl Filter {
    fn parse(s: &str) -> Result<Self> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "nearest" => Self::Nearest,
            "linear" => Self::Linear,
            "mitchell" => Self::Mitchell,
            "catmullrom" => Self::CatmullRom,
            "" | "lanczos" => Self::Lanczos,
            _ => return Err(Error::argument(format!("不支持的滤镜 {s}"))),
        })
    }

    // Mitchell-Netravali family with parameters (1/3, 1/3) and (0, 1/2).
    fn kernel(self, x: f64) -> f64 {
        match self {
            Self::Nearest => unreachable!(),
            Self::Linear => (1. - x).max(0.),
            Self::Lanczos => {
                let sinc = |v: f64| (PI * v).sin() / (PI * v);
                if x == 0. {
                    1.
                } else if x < 3. {
                    sinc(x) * sinc(x / 3.)
                } else {
                    0.
                }
            }
            Self::Mitchell | Self::CatmullRom => {
                let (b, c) = if matches!(self, Self::Mitchell) {
                    (1. / 3., 1. / 3.)
                } else {
                    (0., 0.5)
                };
                if x < 1. {
                    ((12. - 9. * b - 6. * c) * x * x * x
                        + (-18. + 12. * b + 6. * c) * x * x
                        + (6. - 2. * b))
                        / 6.
                } else if x < 2. {
                    ((-b - 6. * c) * x * x * x
                        + (6. * b + 30. * c) * x * x
                        + (-12. * b - 48. * c) * x
                        + (8. * b + 24. * c))
                        / 6.
                } else {
                    0.
                }
            }
        }
    }

    fn weights(self, src: usize, dst: usize) -> Vec<Vec<(usize, f64)>> {
        let ratio = src as f64 / dst as f64;
        let scale = ratio.max(1.);
        let radius = (scale
            * match self {
                Self::Linear => 1.,
                Self::Lanczos => 3.,
                _ => 2.,
            })
        .ceil();
        (0..dst)
            .map(|d| {
                let center = (d as f64 + 0.5).mul_add(ratio, -0.5);
                let start = (center - radius).ceil() as usize;
                let end = ((center + radius) as usize).min(src - 1);
                let mut taps = Vec::with_capacity(end + 1 - start);
                let mut sum = 0.;
                for i in start..=end {
                    let weight = self.kernel((i as f64 - center).abs() / scale);
                    if weight != 0. {
                        taps.push((i, weight));
                        sum += weight;
                    }
                }
                for (_, weight) in &mut taps {
                    *weight /= sum;
                }
                taps
            })
            .collect()
    }
}

#[derive(Default)]
struct Sum {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}
impl Sum {
    fn add(&mut self, [r, g, b, a]: [u8; 4], weight: f64) {
        let alpha = a as f64 * weight;
        // Go/arm64 fuses these operations. Keep plain multiplies on targets
        // without hardware FMA to avoid a software call per channel.
        if cfg!(any(target_arch = "aarch64", target_feature = "fma")) {
            self.r = (r as f64).mul_add(alpha, self.r);
            self.g = (g as f64).mul_add(alpha, self.g);
            self.b = (b as f64).mul_add(alpha, self.b);
            self.a = (a as f64).mul_add(weight, self.a);
        } else {
            self.r += r as f64 * alpha;
            self.g += g as f64 * alpha;
            self.b += b as f64 * alpha;
            self.a += alpha;
        }
    }

    fn rgba(self) -> [u8; 4] {
        if self.a == 0. {
            return [0; 4];
        }
        let inv = 1. / self.a;
        let byte = |x: f64| (x + 0.5) as u8;
        [
            byte(self.r * inv),
            byte(self.g * inv),
            byte(self.b * inv),
            byte(self.a),
        ]
    }
}

fn resample(mut im: Raster, (w, h): Size, filter: Filter, cancel: &Cancel) -> Result<Raster> {
    if (im.w, im.h) == (w, h) {
        return Ok(im);
    }
    if matches!(filter, Filter::Nearest) {
        let dx = im.w as f64 / w as f64;
        let dy = im.h as f64 / h as f64;
        let pixels = im.rgba.as_chunks::<4>().0;
        return render((w, h), cancel, |y, row| {
            let base = ((y as f64 + 0.5) * dy) as usize * im.w;
            for (x, p) in row.iter_mut().enumerate() {
                *p = pixels[base + ((x as f64 + 0.5) * dx) as usize];
            }
        });
    }
    // Round back to straight 8-bit RGBA between passes to match Go's output.
    if im.w != w {
        let weights = filter.weights(im.w, w);
        let pixels = im.rgba.as_chunks::<4>().0;
        im = render((w, im.h), cancel, |y, row| {
            let src = &pixels[y * im.w..(y + 1) * im.w];
            for (p, taps) in row.iter_mut().zip(&weights) {
                let mut sum = Sum::default();
                for &(x, weight) in taps {
                    sum.add(src[x], weight);
                }
                *p = sum.rgba();
            }
        })?;
    }
    if im.h != h {
        let weights = filter.weights(im.h, h);
        let pixels = im.rgba.as_chunks::<4>().0;
        im = render((w, h), cancel, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                // One output row can cover the entire source on a very tall reduction.
                if x % 64 == 0 && check(cancel).is_err() {
                    return;
                }
                let mut sum = Sum::default();
                for &(sy, weight) in &weights[y] {
                    sum.add(pixels[sy * w + x], weight);
                }
                *p = sum.rgba();
            }
        })?;
    }
    Ok(im)
}

fn rotation(w: usize, h: usize, angle: f64) -> Result<(Size, f64)> {
    admit((w, h))?;
    if !angle.is_finite() || angle == 0. || angle.abs() >= 360. {
        return Err(Error::argument(
            "角度必须是 (-360, 360) 范围内的非零有限数值",
        ));
    }
    let angle = angle.rem_euclid(360.);
    let size = match angle {
        90. | 270. => (h, w),
        180. => (w, h),
        _ => {
            // Bounding box of the four pixel centers, with the Go 0.1 px tolerance.
            let (sin, cos) = (PI * angle / 180.).sin_cos();
            let extent = |a: f64, b: f64| {
                let len = (w - 1) as f64 * a.abs() + (h - 1) as f64 * b.abs() + 1.;
                len as usize + usize::from(len.fract() > 0.1)
            };
            admit((extent(cos, sin), extent(sin, cos)))?
        }
    };
    Ok((size, angle))
}

pub fn rotate_size(w: usize, h: usize, angle: f64) -> Result<Size> {
    Ok(rotation(w, h, angle)?.0)
}

pub fn rotate(im: Raster, angle: f64, cancel: &Cancel) -> Result<Raster> {
    source(&im, cancel)?;
    let ((w, h), angle) = rotation(im.w, im.h, angle)?;
    let pixels = im.rgba.as_chunks::<4>().0;
    let (sin, cos) = (PI * angle / 180.).sin_cos();
    render((w, h), cancel, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            *p = match angle {
                90. => pixels[x * im.w + im.w - 1 - y],
                180. => pixels[pixels.len() - 1 - y * w - x],
                270. => pixels[(im.h - 1 - x) * im.w + y],
                _ => {
                    let u = x as f64 - (w - 1) as f64 * 0.5;
                    let v = y as f64 - (h - 1) as f64 * 0.5;
                    let sx = u * cos - v * sin + (im.w - 1) as f64 * 0.5;
                    let sy = u * sin + v * cos + (im.h - 1) as f64 * 0.5;
                    let x0 = sx.floor() as isize;
                    let y0 = sy.floor() as isize;
                    let dx = sx - x0 as f64;
                    let dy = sy - y0 as f64;
                    let mut sum = Sum::default();
                    for (yy, wy) in [(y0, 1. - dy), (y0 + 1, dy)] {
                        for (xx, wx) in [(x0, 1. - dx), (x0 + 1, dx)] {
                            if (xx as usize) < im.w && (yy as usize) < im.h {
                                sum.add(pixels[yy as usize * im.w + xx as usize], wx * wy);
                            }
                        }
                    }
                    sum.rgba()
                }
            };
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(w: usize, h: usize) -> Raster {
        Raster {
            w,
            h,
            rgba: (0..w * h)
                .flat_map(|i| [i as u8, 21, 22, if i == 0 { 0 } else { 255 }])
                .collect(),
        }
    }

    #[test]
    fn crop_anchor_positions_and_axis_rules() {
        let cancel = Cancel::new(false);
        for (anchor, first) in [
            ("top-left", 0),
            ("top", 0),
            ("top-right", 3),
            ("left", 0),
            ("center", 6),
            ("right", 3),
            ("bottom-left", 15),
            ("bottom", 15),
            ("bottom-right", 18),
        ] {
            let mut opt = Crop {
                anchor: anchor.into(),
                width: (!matches!(anchor, "top" | "bottom")).then(|| "40%".into()),
                height: (!matches!(anchor, "left" | "right")).then(|| "40%".into()),
            };
            let size = crop_size(5, 5, &opt).unwrap();
            let im = crop(pattern(5, 5), &opt, &cancel).unwrap();
            assert_eq!((im.w, im.h), size);
            assert_eq!(im.rgba[0], first);
            if matches!(anchor, "top" | "bottom") {
                opt.width = Some("100%".into());
            } else if matches!(anchor, "left" | "right") {
                opt.height = Some("100%".into());
            } else {
                opt.height = None;
            }
            assert!(crop_size(5, 5, &opt).is_err());
        }
        let mut opt = Crop {
            anchor: "left".into(),
            width: Some("0.01%".into()),
            height: None,
        };
        assert_eq!(crop_size(11, 7, &opt).unwrap(), (1, 7));
        for bad in ["40", "0%", "NaN%", "101%", "-1%"] {
            opt.width = Some(bad.into());
            assert!(crop_size(11, 7, &opt).is_err());
        }
    }

    #[test]
    fn fit_and_scale_have_different_enlargement_and_rounding_rules() {
        let mut opt = Resize {
            width: Some(20),
            height: Some(30),
            ..Resize::default()
        };
        assert_eq!(resize_size(7, 4, &opt).unwrap(), (7, 4));
        opt.width = Some(5);
        assert_eq!(resize_size(7, 4, &opt).unwrap(), (5, 2));
        opt.height = None;
        assert_eq!(resize_size(7, 4, &opt).unwrap(), (5, 3));
        opt.scale = Some("150%".into());
        assert!(resize_size(7, 4, &opt).is_err());
        opt.width = None;
        assert_eq!(resize_size(7, 4, &opt).unwrap(), (11, 6));
        opt.scale = Some("inf%".into());
        assert!(resize_size(7, 4, &opt).is_err());
    }

    #[test]
    fn fill_uses_both_sides_of_the_100_pixel_cutoff() {
        let opt = Resize {
            width: Some(17),
            height: Some(27),
            anchor: "bottom-right".into(),
            fit: "fill".into(),
            filter: "nearest".into(),
            ..Resize::default()
        };
        let small = resize_plan(99, 100, &opt).unwrap();
        assert_eq!(small.scaled, (27, 27));
        let big = resize_plan(100, 100, &opt).unwrap();
        assert_eq!(big.before, (63, 100));
        for w in [99, 100] {
            let out = resize(pattern(w, 100), &opt, &Cancel::new(false)).unwrap();
            assert_eq!((out.w, out.h), resize_size(w, 100, &opt).unwrap());
            assert_eq!(out.rgba[0], if w == 99 { 137 } else { 138 });
        }
    }

    #[test]
    fn filters_do_not_mix_in_hidden_red() {
        let cancel = Cancel::new(false);
        for name in ["nearest", "linear", "catmullrom", "mitchell", "lanczos"] {
            let input = Raster {
                w: 2,
                h: 1,
                rgba: vec![255, 0, 0, 0, 0, 0, 255, 255],
            };
            let out = resize_exact(input, 1, 1, name, &cancel).unwrap();
            assert_eq!(&out.rgba[..3], &[0, 0, 255], "{name}");
            assert_eq!(out.rgba[3], if name == "nearest" { 255 } else { 128 });
        }
        assert!(resize_exact(pattern(1, 1), 1, 1, "unknown", &cancel).is_err());
    }

    #[test]
    fn orthogonal_rotation_preserves_hidden_rgb_and_direction() {
        let cancel = Cancel::new(false);
        for (angle, order) in [
            (90., [2, 5, 1, 4, 0, 3]),
            (-90., [3, 0, 4, 1, 5, 2]),
            (180., [5, 4, 3, 2, 1, 0]),
        ] {
            let src = pattern(3, 2);
            let expected: Vec<u8> = order
                .into_iter()
                .flat_map(|i| src.rgba[i * 4..i * 4 + 4].iter().copied())
                .collect();
            let out = rotate(src, angle, &cancel).unwrap();
            assert_eq!(rotate_size(3, 2, angle).unwrap(), (out.w, out.h));
            assert_eq!(out.rgba, expected);
        }
    }

    #[test]
    fn nonorthogonal_rotation_uses_transparent_edges_and_pixel_centers() {
        let out = rotate(pattern(9, 9), 45., &Cancel::new(false)).unwrap();
        assert_eq!((out.w, out.h), (13, 13));
        assert_eq!(&out.rgba[..4], &[0; 4]);
        assert_eq!(&out.rgba[84 * 4..85 * 4], &[40, 21, 22, 255]);
        assert!(
            out.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0 && p[3] < 255)
        );
        assert_eq!(rotate_size(1, 1, -5.).unwrap(), (1, 1));
    }

    #[test]
    fn reject_bad_dimensions_intermediates_and_cancellation() {
        for a in [0., 360., -360., f64::NAN, f64::INFINITY] {
            assert!(rotate_size(3, 2, a).is_err());
        }
        assert!(rotate_size(7000, 7000, 45.).is_err());
        assert!(
            resize_size(
                100,
                100,
                &Resize {
                    width: Some(usize::MAX),
                    ..Resize::default()
                }
            )
            .is_err()
        );
        let opt = Resize {
            width: Some(16000),
            height: Some(1),
            fit: "stretch".into(),
            ..Resize::default()
        };
        assert!(resize_size(1, 16000, &opt).is_err());
        let cancel = Cancel::new(true);
        assert_eq!(
            rotate(pattern(2, 1), 90., &cancel).err().unwrap().code,
            "E_CANCELLED"
        );
        assert!(crop(pattern(2, 1), &Crop::default(), &cancel).is_err());
        assert!(resize(pattern(2, 1), &opt, &cancel).is_err());
    }
}
