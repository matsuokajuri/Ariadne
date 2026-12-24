//! 把轮廓变成一格格深浅，和让它变虚。

use rayon::prelude::*;
use specular_drawpage::kurbo::{BezPath, PathEl, Point, Shape, flatten};

/// 一块深浅，255 是全满。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mask {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
    pub a: Vec<u8>,
}

/// 画面上的一个框：左、上、右、下。
pub type Area = [i32; 4];

pub fn meet(a: Area, b: Area) -> Option<Area> {
    let r = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

/// 一条边盖住了多少，累加起来就是每一格的深浅。
struct Sums {
    w: usize,
    h: usize,
    a: Vec<f32>,
}

impl Sums {
    fn line(&mut self, a: (f64, f64), b: (f64, f64)) {
        if a.1 == b.1 {
            return;
        }
        let (sign, a, b) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
        let slope = (b.0 - a.0) / (b.1 - a.1);
        let h = self.h as f64;
        if b.1 <= 0.0 || a.1 >= h {
            return;
        }
        let (mut y, last) = (a.1.max(0.0), b.1.min(h));
        let mut x = a.0 + (y - a.1) * slope;
        while y < last {
            let row = y as usize;
            let end = last.min((row + 1) as f64);
            let next = x + (end - y) * slope;
            self.span(row, (end - y) * sign, x, next);
            (x, y) = (next, end);
        }
    }

    /// 一行里的一小段：高 `d`，横着从 `x0` 到 `x1`，右边的都算盖住。
    fn span(&mut self, row: usize, d: f64, x0: f64, x1: f64) {
        let w = self.w as f64;
        let (l, r) = (x0.min(x1).clamp(0.0, w), x0.max(x1).clamp(0.0, w));
        let line = &mut self.a[row * (self.w + 2)..][..self.w + 2];
        let first = l as usize;
        let cells = (r.ceil() as usize).max(first + 1) - first;
        if cells == 1 {
            let mid = (l + r) / 2.0 - first as f64;
            line[first] += (d * (1.0 - mid)) as f32;
            line[first + 1] += (d * mid) as f32;
            return;
        }
        // 每一格左边界以右盖住的面积，前后相减。
        let slope = d / (r - l);
        let mut before = 0.0;
        for i in 0..cells {
            let end = r.min((first + i + 1) as f64);
            let from = l.max((first + i) as f64);
            // 这一格里经过的高，和经过的地方离右边界平均多远。
            let passed = (end - from) * slope;
            let mid = (end + from) / 2.0 - (first + i) as f64;
            let area = passed * (1.0 - mid);
            line[first + i] += (before + area) as f32;
            before = passed - area;
        }
        line[first + cells] += before as f32;
    }
}

/// 填满轮廓里面。`room` 以外的不画。
pub fn fill(p: &BezPath, room: Area) -> Option<Mask> {
    if p.elements().is_empty() {
        return None;
    }
    let b = p.bounding_box();
    if !b.is_finite() {
        return None;
    }
    let near = |v: f64| v.clamp(-1e6, 1e6);
    let own = [
        near(b.x0).floor() as i32,
        near(b.y0).floor() as i32,
        near(b.x1).ceil() as i32,
        near(b.y1).ceil() as i32,
    ];
    let [x, y, x1, y1] = meet(own, room)?;
    let (w, h) = ((x1 - x) as usize, (y1 - y) as usize);
    let mut s = Sums {
        w,
        h,
        a: vec![0.0; (w + 2) * h],
    };
    let at = |p: Point| (p.x - f64::from(x), p.y - f64::from(y));
    let (mut start, mut now) = ((0.0, 0.0), (0.0, 0.0));
    flatten(p.elements().iter().copied(), 0.02, |e| match e {
        PathEl::MoveTo(q) => {
            s.line(now, start);
            start = at(q);
            now = start;
        }
        PathEl::LineTo(q) => {
            s.line(now, at(q));
            now = at(q);
        }
        PathEl::ClosePath => {
            s.line(now, start);
            now = start;
        }
        _ => {}
    });
    s.line(now, start);
    let mut a = vec![0u8; w * h];
    for (out, sums) in a.chunks_exact_mut(w).zip(s.a.chunks_exact(w + 2)) {
        let mut sum = 0.0f32;
        for (o, d) in out.iter_mut().zip(sums) {
            sum += d;
            *o = (sum.abs().min(1.0) * 255.0 + 0.5) as u8;
        }
    }
    Some(Mask { x, y, w, h, a })
}

impl Mask {
    pub fn area(&self) -> Area {
        [
            self.x,
            self.y,
            self.x + self.w as i32,
            self.y + self.h as i32,
        ]
    }

    pub fn at(&self, x: i32, y: i32) -> u8 {
        let (x, y) = (x - self.x, y - self.y);
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return 0;
        }
        self.a[y as usize * self.w + x as usize]
    }

    /// 四周多留一圈。
    fn padded(self, n: usize) -> Mask {
        let (w, h) = (self.w + 2 * n, self.h + 2 * n);
        let mut a = vec![0; w * h];
        for (from, to) in self
            .a
            .chunks_exact(self.w)
            .zip(a[n * w..].chunks_exact_mut(w))
        {
            to[n..n + self.w].copy_from_slice(from);
        }
        Mask {
            x: self.x - n as i32,
            y: self.y - n as i32,
            w,
            h,
            a,
        }
    }

    /// 两块合成一块，深的算数。
    pub fn join(self, o: &Mask) -> Mask {
        let (a, b) = (self.area(), o.area());
        let [x, y, x1, y1] = [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ];
        let (w, h) = ((x1 - x) as usize, (y1 - y) as usize);
        let mut out = Mask {
            x,
            y,
            w,
            h,
            a: vec![0; w * h],
        };
        for m in [&self, o] {
            let left = (m.x - x) as usize;
            for (from, to) in
                m.a.chunks_exact(m.w)
                    .zip(out.a[(m.y - y) as usize * w..].chunks_exact_mut(w))
            {
                for (f, t) in from.iter().zip(&mut to[left..]) {
                    *t = (*t).max(*f);
                }
            }
        }
        out
    }

    /// `\be`：和旁边的平均，来 `n` 遍。
    pub fn soften(self, n: usize) -> Mask {
        if n == 0 {
            return self;
        }
        let m = self.padded(n);
        let (w, h) = (m.w, m.h);
        let mut a: Vec<f32> = m.a.iter().map(|v| f32::from(*v)).collect();
        let mut b = vec![0.0f32; w * h];
        for _ in 0..n {
            for (from, to) in a.chunks_exact(w).zip(b.chunks_exact_mut(w)) {
                for x in 0..w {
                    let (l, r) = (
                        if x > 0 { from[x - 1] } else { 0.0 },
                        from.get(x + 1).copied().unwrap_or(0.0),
                    );
                    to[x] = (l + 2.0 * from[x] + r) / 4.0;
                }
            }
            for y in 0..h {
                for x in 0..w {
                    let up = if y > 0 { b[(y - 1) * w + x] } else { 0.0 };
                    let down = if y + 1 < h { b[(y + 1) * w + x] } else { 0.0 };
                    a[y * w + x] = (up + 2.0 * b[y * w + x] + down) / 4.0;
                }
            }
        }
        Mask {
            a: a.iter().map(|v| (v + 0.5) as u8).collect(),
            ..m
        }
    }

    /// 高斯模糊，横竖可以不一样（像素）。
    pub fn blur(self, sx: f64, sy: f64) -> Mask {
        if sx.max(sy) < 0.05 {
            return self;
        }
        let reach = |s: f64| (s * 3.2).ceil() as usize;
        let m = self.padded(reach(sx.max(sy)));
        let (w, h) = (m.w, m.h);
        let mut a: Vec<f32> = m.a.iter().map(|v| f32::from(*v)).collect();
        rows(&mut a, w, sx);
        // 竖着的一样算，先躺倒。
        let mut t = vec![0.0f32; w * h];
        lay(&a, &mut t, w, h);
        rows(&mut t, h, sy);
        lay(&t, &mut a, h, w);
        Mask {
            a: a.iter()
                .map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)
                .collect(),
            ..m
        }
    }
}

/// 行列对调。
fn lay(from: &[f32], to: &mut [f32], w: usize, h: usize) {
    to.par_chunks_exact_mut(h).enumerate().for_each(|(x, col)| {
        for (y, c) in col.iter_mut().enumerate() {
            *c = from[y * w + x];
        }
    });
}

fn rows(a: &mut [f32], w: usize, s: f64) {
    if s < 0.05 {
        return;
    }
    if s > 8.0 {
        // 很虚的时候连着做四遍平均，和高斯几乎一样，多虚都一样快。
        let r = ((12.0 * s * s / 4.0 + 1.0).sqrt() - 1.0) / 2.0;
        a.par_chunks_exact_mut(w).for_each(|line| {
            let mut spare = vec![0.0; w];
            for _ in 0..4 {
                average(line, &mut spare, r);
                line.copy_from_slice(&spare);
            }
        });
        return;
    }
    let n = (s * 3.2).ceil() as usize;
    let mut k: Vec<f32> = (0..=n)
        .map(|i| (-((i * i) as f64) / (2.0 * s * s)).exp() as f32)
        .collect();
    let sum = k[0] + 2.0 * k[1..].iter().sum::<f32>();
    k.iter_mut().for_each(|v| *v /= sum);
    a.par_chunks_exact_mut(w).for_each(|line| {
        let mut wide = vec![0.0; w + 2 * n];
        wide[n..n + w].copy_from_slice(line);
        for (x, o) in line.iter_mut().enumerate() {
            let c = x + n;
            let mut v = wide[c] * k[0];
            for (i, k) in k.iter().enumerate().skip(1) {
                v += (wide[c - i] + wide[c + i]) * k;
            }
            *o = v;
        }
    });
}

/// 左右各 `r` 格的平均，`r` 可以带小数。
fn average(from: &[f32], to: &mut [f32], r: f64) {
    let n = r as usize;
    let part = (r - n as f64) as f32;
    let scale = 1.0 / (2.0 * r as f32 + 1.0);
    let at = |i: isize| {
        usize::try_from(i)
            .ok()
            .and_then(|i| from.get(i))
            .copied()
            .unwrap_or(0.0)
    };
    let n = n as isize;
    let mut sum: f64 = (0..=n).map(|i| f64::from(at(i))).sum();
    for (x, o) in to.iter_mut().enumerate() {
        let x = x as isize;
        *o = ((sum as f32) + part * (at(x - n - 1) + at(x + n + 1))) * scale;
        sum += f64::from(at(x + n + 1)) - f64::from(at(x - n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_drawpage::kurbo::{Circle, Rect};

    const ROOM: Area = [0, 0, 100, 100];

    fn sum(m: &Mask) -> f64 {
        m.a.iter().map(|v| f64::from(*v)).sum::<f64>() / 255.0
    }

    #[test]
    fn covers_what_is_inside() {
        let m = fill(&Rect::new(1.5, 2.0, 4.0, 5.25).to_path(0.1), ROOM).unwrap();
        assert_eq!((m.x, m.y, m.w, m.h), (1, 2, 3, 4));
        assert_eq!(&m.a[..3], [128, 255, 255]);
        assert_eq!(&m.a[9..], [32, 64, 64]);
        // 圆的面积对得上；一半在画面外面的只有一半。
        let c = |x: f64| Circle::new((x, 40.0), 20.0).to_path(0.01);
        let whole = sum(&fill(&c(50.0), ROOM).unwrap());
        assert!(
            (whole - 400.0 * std::f64::consts::PI).abs() < 3.0,
            "{whole}"
        );
        let half = sum(&fill(&c(0.0), ROOM).unwrap());
        assert!((half * 2.0 - whole).abs() < 6.0, "{half}");
        let right = sum(&fill(&c(100.0), ROOM).unwrap());
        assert!((right * 2.0 - whole).abs() < 6.0, "{right}");
        assert!(fill(&c(200.0), ROOM).is_none());
    }

    #[test]
    fn blurs_keep_the_ink() {
        let m = fill(&Rect::new(30.0, 30.0, 60.0, 50.0).to_path(0.1), ROOM).unwrap();
        for s in [0.5, 3.0, 7.9, 8.1, 15.0] {
            let b = m.clone().blur(s, s);
            assert!((sum(&b) - 600.0).abs() < 25.0, "{s}：{}", sum(&b));
        }
        // 两种算法接得上。
        let (a, b) = (m.clone().blur(7.99, 7.99), m.clone().blur(8.01, 8.01));
        let gap = |x, y| i32::from(a.at(x, y)).abs_diff(i32::from(b.at(x, y)));
        let most = (0..80).map(|x| gap(x, 40).max(gap(45, x))).max().unwrap();
        assert!(most <= 6, "{most}");
        assert!((sum(&m.clone().soften(3)) - 600.0).abs() < 5.0);
        assert_eq!(m.clone().blur(0.0, 0.0), m);
    }
}
