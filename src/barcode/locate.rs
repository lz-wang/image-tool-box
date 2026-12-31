//! A linear reader reports two points on a scanline, sometimes both near
//! the start guard. Reconstruct outer bar edges from connected strokes.
use crate::{Cancel, Error, Result, check};
pub(super) type Point = [i32; 2];
pub(super) type Corners = [Point; 4];

struct Stroke {
    top: Point,
    bottom: Point,
    width: i32,
}
impl Stroke {
    fn height(&self) -> i32 {
        self.bottom[1] - self.top[1] + 1
    }
    fn mid(&self) -> Point {
        [
            (self.top[0] + self.bottom[0]) / 2,
            (self.top[1] + self.bottom[1]) / 2,
        ]
    }
}

fn invalid() -> Error {
    Error::read("无法确定条码的四个独立角点")
}

fn cross([x, y]: Point, [u, v]: Point, [a, b]: Point) -> i32 {
    (u - x) * (b - y) - (v - y) * (a - x)
}

pub(super) fn validate(corners: &Corners, w: usize, h: usize) -> Result<()> {
    for (i, &p) in corners.iter().enumerate() {
        if !(0..=w as i32).contains(&p[0])
            || !(0..=h as i32).contains(&p[1])
            || cross(p, corners[(i + 1) % 4], corners[(i + 2) % 4]) <= 0
        {
            return Err(invalid());
        }
    }
    Ok(())
}

// Only erase the decoded polygon. A bounding box would also erase nearby
// symbols in rotated or perspective views.
pub(super) fn mask(plane: &mut [u8], w: usize, corners: &Corners) {
    let h = plane.len() / w;
    let min_x = corners.iter().map(|p| p[0]).min().unwrap() as usize;
    let min_y = corners.iter().map(|p| p[1]).min().unwrap() as usize;
    let max_x = corners.iter().map(|p| p[0]).max().unwrap() as usize;
    let max_y = corners.iter().map(|p| p[1]).max().unwrap() as usize;
    // Remove the two-pixel fringe left by blurred bars. Otherwise the
    // binarizer can read a second copy along the edge of the erased area.
    let limit = std::array::from_fn::<_, 4, _>(|i| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        -2 * ((a[0] - b[0]).abs() + (a[1] - b[1]).abs())
    });
    for y in min_y.saturating_sub(2)..=(max_y + 2).min(h - 1) {
        for x in min_x.saturating_sub(2)..=(max_x + 2).min(w - 1) {
            if (0..4)
                .all(|i| cross(corners[i], corners[(i + 1) % 4], [x as i32, y as i32]) >= limit[i])
            {
                plane[y * w + x] = 255;
            }
        }
    }
}

pub(super) fn linear(
    data: &[u8],
    w: usize,
    p: Point,
    q: Point,
    code39: bool,
    remaining: &mut usize,
    cancel: &Cancel,
) -> Result<Corners> {
    if [p, q]
        .iter()
        .any(|&[x, y]| x < 0 || x as usize >= w || y < 0 || y as usize >= data.len() / w)
    {
        return Err(invalid());
    }
    let (dx, dy) = ((q[0] - p[0]).signum(), (q[1] - p[1]).signum());
    if dx.abs() + dy.abs() != 1 {
        return Err(invalid());
    }
    let project = |i: usize| {
        let (x, y) = ((i % w) as i32 - p[0], (i / w) as i32 - p[1]);
        [x * dx + y * dy, -x * dy + y * dx]
    };
    // Estimate contrast on the actual scan, including inverted or dim labels.
    let mut lo = 255;
    let mut hi = 0;
    for t in 0..=(p[0] - q[0]).abs() + (p[1] - q[1]).abs() {
        let (x, y) = ((p[0] + dx * t) as usize, (p[1] + dy * t) as usize);
        lo = lo.min(data[y * w + x]);
        hi = hi.max(data[y * w + x]);
    }
    let cut = lo.midpoint(hi);
    let mut seen = vec![0u64; data.len().div_ceil(64)];
    let mut bars = Vec::new();
    let mut stack = Vec::new();
    // The scan must cross every guard and bar. Start components only
    // along this line, so unrelated objects elsewhere cannot distort the
    // bounds or force a full-canvas component pass for each detected code.
    let (start, step) = if dx != 0 {
        (p[1] as usize * w, 1)
    } else {
        (p[0] as usize, w)
    };
    let end = if dx != 0 { start + w } else { data.len() };
    for seed in (start..end).step_by(step) {
        check(cancel)?;
        if (seen[seed / 64] >> (seed % 64)) & 1 != 0 || data[seed] > cut {
            continue;
        }
        let mut top = project(seed);
        let mut bottom = top;
        seen[seed / 64] |= 1 << (seed % 64);
        stack.push(seed as u32);
        let mut area = 0;
        while let Some(i) = stack.pop() {
            let i = i as usize;
            area += 1;
            if area % 65536 == 0 {
                check(cancel)?;
            }
            let [x, y] = project(i);
            if (y, x) < (top[1], top[0]) {
                top = [x, y];
            }
            if (y, x) > (bottom[1], bottom[0]) {
                bottom = [x, y];
            }
            for xx in (i % w).saturating_sub(1)..=(i % w + 1).min(w - 1) {
                for yy in (i / w).saturating_sub(1)..=(i / w + 1).min(data.len() / w - 1) {
                    let j = yy * w + xx;
                    if xx != i % w && yy != i / w {
                        continue;
                    }
                    if (seen[j / 64] >> (j % 64)) & 1 == 0 && data[j] <= cut {
                        stack.push(j as u32);
                        seen[j / 64] |= 1 << (j % 64);
                    }
                }
            }
        }
        *remaining = remaining
            .checked_sub(area as usize)
            .ok_or_else(|| Error::unsupported("条码定位工作量超限"))?;
        let h = bottom[1] - top[1] + 1;
        let width = (area + h / 2) / h;
        if h >= 4 && width >= 1 && h >= width {
            bars.push(Stroke { top, bottom, width });
        }
    }
    let distance = |b: &&Stroke| {
        let [x, y] = b.mid();
        x.abs() + y.abs()
    };
    let seed = bars.iter().min_by_key(distance).ok_or_else(invalid)?;
    let h = seed.height();
    let tilt = f64::from(seed.bottom[0] - seed.top[0] - seed.width + 1) / f64::from(h);
    let across = |b: &Stroke| f64::from(b.mid()[0]) - tilt * f64::from(b.mid()[1]);
    bars.retain(|b| {
        b.height() * 2 > h
            && b.height() < 2 * h
            && (f64::from(b.mid()[1]) + tilt * f64::from(b.mid()[0])).abs() < f64::from(h)
    });
    bars.sort_by(|a, b| across(a).total_cmp(&across(b)));
    let mut left = bars
        .iter()
        .enumerate()
        .min_by_key(|(_, b)| distance(b))
        .ok_or_else(invalid)?
        .0;
    let mut right = left;
    // On diagonal labels a single narrow bar can lose half a module
    // when sampled back onto the pixel grid. Estimate from nearby strokes.
    let mut widths = bars[left.saturating_sub(8)..(left + 9).min(bars.len())]
        .iter()
        .map(|b| b.width)
        .collect::<Vec<_>>();
    widths.sort_unstable();
    let module = widths[widths.len() / 4];
    let gap = |a: &Stroke, b: &Stroke| {
        across(b) - across(a) > f64::from(5 * module + (a.width + b.width) / 2)
    };
    while left > 0 && !gap(&bars[left - 1], &bars[left]) {
        left -= 1;
    }
    while right + 1 < bars.len() && !gap(&bars[right], &bars[right + 1]) {
        right += 1;
    }
    if right - left < 8 {
        return Err(invalid());
    }
    let (l, r) = (&bars[left], &bars[right]);
    let inverse = |[x, y]: Point| [p[0] + dx * x - dy * y, p[1] + dy * x + dx * y];
    let mut result = [
        l.top,
        [r.top[0] + r.width - 1, r.top[1]],
        r.bottom,
        [l.bottom[0] - l.width + 1, l.bottom[1]],
    ]
    .map(inverse);
    if code39 && across(l).abs() > across(r).abs() {
        result.rotate_left(2);
    }
    Ok(result)
}
