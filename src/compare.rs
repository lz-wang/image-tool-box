use crate::{
    Cancel, Error, Result, check, files,
    image::{self, Raster},
};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Copy, Default)]
pub struct Metrics {
    pub psnr: bool,
    pub ssim: bool,
    pub ms_ssim: bool,
}

pub fn compare(left: &Path, right: &Path, mut metrics: Metrics, cancel: &Cancel) -> Result<Value> {
    if !metrics.psnr && !metrics.ssim && !metrics.ms_ssim {
        metrics.psnr = true;
        metrics.ms_ssim = true;
    }
    let mut a = files::open(left)?;
    let mut b = files::open(right)?;
    use crate::sequence;
    match (sequence::detect(&mut a)?, sequence::detect(&mut b)?) {
        (Some(_), Some(_)) => {
            let x = sequence::decode(&mut a, cancel)?;
            let y = sequence::decode(&mut b, cancel)?;
            if (x.w, x.h, x.loops) != (y.w, y.h, y.loops)
                || !x
                    .frames
                    .iter()
                    .map(|f| f.delay)
                    .eq(y.frames.iter().map(|f| f.delay))
            {
                return Err(Error::argument(
                    "动画画布、播放次数、帧数和每帧时长必须一致",
                ));
            }
            validate(x.w, x.h, metrics)?;
            let mut sums = Scores::default();
            for i in 0..x.frames.len() {
                check(cancel)?;
                sums.add(&x.frame(i)?, &y.frame(i)?, metrics, cancel)?;
            }
            let mut v = sums.report(x.w, x.h, metrics);
            v["frame_count"] = x.frames.len().into();
            return Ok(v);
        }
        (None, None) => (),
        _ => return Err(Error::argument("静图和动画不能直接比较")),
    }
    let ha = image::header(&mut a)?;
    let hb = image::header(&mut b)?;
    let (w, h) = ha.size();
    if hb.size() != (w, h) {
        return Err(Error::argument("两张图片的显示尺寸必须一致"));
    }
    validate(w, h, metrics)?;
    let x = image::decode(&mut a, &ha, cancel)?;
    let y = image::decode(&mut b, &hb, cancel)?;
    measure(&x, &y, metrics, cancel)
}

fn validate(w: usize, h: usize, metrics: Metrics) -> Result<()> {
    if metrics.ms_ssim && w.min(h) < 161 {
        return Err(Error::argument(
            "MS-SSIM 短边至少 161 像素。小图请用 --metrics psnr,ssim",
        ));
    }
    if metrics.ssim && w.min(h) < 11 {
        return Err(Error::argument(
            "SSIM 短边至少 11 像素。小图请用 --metrics psnr",
        ));
    }
    // Two RGBA rasters, two channel planes, pyramid and decoder workspace.
    if w * h > 512 * 1024 * 1024 / 24 {
        return Err(Error::unsupported("比较工作集超过 512 MiB"));
    }
    Ok(())
}

fn channel(im: &Raster, c: usize) -> Vec<f32> {
    im.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            if c == 3 {
                return p[3] as f32;
            }
            // Match the high byte of Go's 16-bit premultiplied channel.
            ((p[c] as u32 * 257 * p[3] as u32 / 255) >> 8) as f32
        })
        .collect()
}

fn measure(x: &Raster, y: &Raster, m: Metrics, cancel: &Cancel) -> Result<Value> {
    let mut sums = Scores::default();
    sums.add(x, y, m, cancel)?;
    Ok(sums.report(x.w, x.h, m))
}

#[derive(Default)]
struct Scores {
    squared: f64,
    samples: usize,
    ssim: f64,
    ms: f64,
    frames: usize,
}

impl Scores {
    fn add(&mut self, x: &Raster, y: &Raster, m: Metrics, cancel: &Cancel) -> Result<()> {
        let channels = if [x, y]
            .iter()
            .any(|im| im.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255))
        {
            4
        } else {
            3
        };
        let (mut sum, mut ssim, mut ms) = (0.0, 0.0, 0.0);
        for c in 0..channels {
            check(cancel)?;
            let (mut a, mut b) = (channel(x, c), channel(y, c));
            if m.psnr {
                sum += a
                    .iter()
                    .zip(&b)
                    .map(|(&u, &v)| (u as f64 - v as f64).powi(2))
                    .sum::<f64>();
            }
            if m.ssim || m.ms_ssim {
                let (mut w, mut h) = (x.w, x.h);
                let mut product = 1.0;
                for (i, weight) in [0.0448, 0.2856, 0.3001, 0.2363, 0.1333]
                    .into_iter()
                    .enumerate()
                {
                    let (score, cs) = plane(&a, &b, w, h, cancel)?;
                    if i == 0 {
                        ssim += score;
                    }
                    if !m.ms_ssim {
                        break;
                    }
                    product *= if i == 4 { score } else { cs }.max(0.0).powf(weight);
                    if i < 4 {
                        a = half(&a, w, h);
                        b = half(&b, w, h);
                        w = w.div_ceil(2);
                        h = h.div_ceil(2);
                    }
                }
                ms += product;
            }
        }
        self.squared += sum;
        self.samples += x.w * x.h * channels;
        self.ssim += ssim / channels as f64;
        self.ms += ms / channels as f64;
        self.frames += 1;
        Ok(())
    }
    fn report(&self, w: usize, h: usize, m: Metrics) -> Value {
        let mut v = json!({"schema_version":"itb.compare.v1","width":w,"height":h});
        if m.psnr {
            v["psnr_infinite"] = (self.squared == 0.).into();
            if self.squared != 0. {
                v["psnr"] = (10. * (65025. * self.samples as f64 / self.squared).log10()).into()
            }
        }
        if m.ssim {
            v["ssim"] = (self.ssim / self.frames as f64).into()
        }
        if m.ms_ssim {
            v["ms_ssim"] = (self.ms / self.frames as f64).into()
        }
        v
    }
}

fn half(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut q = Vec::with_capacity(w.div_ceil(2) * h.div_ceil(2));
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let mut sum = 0.0;
            let mut n = 0;
            for row in y..(y + 2).min(h) {
                for col in x..(x + 2).min(w) {
                    sum += p[row * w + col];
                    n += 1;
                }
            }
            q.push(sum / n as f32);
        }
    }
    q
}

// Separable 11×11 Gaussian. Keep only the eleven most recent horizontal rows.
fn plane(a: &[f32], b: &[f32], w: usize, h: usize, cancel: &Cancel) -> Result<(f64, f64)> {
    let mut kernel: [f64; 11] =
        std::array::from_fn(|i| (-0.5 * ((i as f64 - 5.0) / 1.5).powi(2)).exp());
    let norm = kernel.iter().sum::<f64>();
    for k in &mut kernel {
        *k /= norm;
    }
    let mut rows = vec![[0.0; 5]; 11 * (w - 10)];
    let (mut total, mut contrast) = (0.0, 0.0);
    for y in 0..h {
        check(cancel)?;
        for x in 0..w - 10 {
            let mut s = [0.0; 5];
            for (i, k) in kernel.iter().enumerate() {
                let pos = y * w + x + i;
                let (u, v) = (a[pos] as f64, b[pos] as f64);
                for (j, z) in [u, v, u * u, v * v, u * v].into_iter().enumerate() {
                    s[j] += k * z;
                }
            }
            rows[y % 11 * (w - 10) + x] = s;
            if y < 10 {
                continue;
            }
            let mut t = [0.0; 5];
            for (i, k) in kernel.iter().enumerate() {
                let row = rows[(y - 10 + i) % 11 * (w - 10) + x];
                for j in 0..5 {
                    t[j] += k * row[j];
                }
            }
            let [u, v, uu, vv, uv] = t;
            let cs = (2.0 * (uv - u * v) + 58.5225) / (uu - u * u + vv - v * v + 58.5225);
            contrast += cs;
            total += cs * (2.0 * u * v + 6.5025) / (u * u + v * v + 6.5025);
        }
    }
    let n = ((w - 10) * (h - 10)) as f64;
    Ok((total / n, contrast / n))
}

#[test]
fn reference_gradient() {
    let mut a = Raster {
        w: 512,
        h: 512,
        rgba: Vec::new(),
    };
    let mut b = Raster {
        w: 512,
        h: 512,
        rgba: Vec::new(),
    };
    for y in 0..512 {
        for x in 0..512 {
            let (r, g) = (x * 255 / 511, y * 255 / 511);
            let sign = if (x + y) % 2 == 0 { 1 } else { -1 };
            a.rgba.extend([r as u8, g as u8, (x + y) as u8, 255]);
            b.rgba.extend([
                (r + 8 * sign).clamp(0, 255) as u8,
                (g - 4 * sign).clamp(0, 255) as u8,
                (x + y) as u8,
                255,
            ]);
        }
    }
    let v = measure(
        &a,
        &b,
        Metrics {
            psnr: true,
            ssim: true,
            ms_ssim: true,
        },
        &Cancel::new(false),
    )
    .unwrap();
    for (field, target) in [
        ("psnr", 33.9615395392),
        ("ssim", 0.7585984850),
        ("ms_ssim", 0.9859134186),
    ] {
        assert!((v[field].as_f64().unwrap() - target).abs() < 1e-6, "{v}");
    }
}
