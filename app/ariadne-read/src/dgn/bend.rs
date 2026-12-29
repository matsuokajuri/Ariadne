//! 曲线：穿过各点的光滑曲线，B 样条曲线和曲面。

use super::write::Look;
use super::{P3, half};

/// 带权的点：坐标都乘过权。
type P4 = [f64; 4];

/// 穿过各点的曲线：前后各两个点只管两端往哪儿走。
pub fn akima(all: &[P3]) -> Vec<P3> {
    let n = all.len();
    if n < 6 {
        return all.to_vec();
    }
    let gap = |i: usize| {
        let d: f64 = (0..3).map(|k| (all[i + 1][k] - all[i][k]).powi(2)).sum();
        d.sqrt()
    };
    let slope: Vec<P3> = (0..n - 1)
        .map(|i| {
            let d = gap(i);
            std::array::from_fn(|k| {
                if d > 0.0 {
                    (all[i + 1][k] - all[i][k]) / d
                } else {
                    0.0
                }
            })
        })
        .collect();
    let lean = |i: usize| -> P3 {
        std::array::from_fn(|k| {
            let m = |j: usize| slope[j][k];
            let (a, b) = ((m(i + 1) - m(i)).abs(), (m(i - 1) - m(i - 2)).abs());
            if a + b > 0.0 {
                (a * m(i - 1) + b * m(i)) / (a + b)
            } else {
                f64::midpoint(m(i - 1), m(i))
            }
        })
    };
    let mut out = vec![all[2]];
    for i in 2..n - 3 {
        let (d, s0, s1) = (gap(i), lean(i), lean(i + 1));
        for step in 1..=12 {
            let t = f64::from(step) / 12.0;
            let (t2, t3) = (t * t, t * t * t);
            out.push(std::array::from_fn(|k| {
                (2.0 * t3 - 3.0 * t2 + 1.0) * all[i][k]
                    + (t3 - 2.0 * t2 + t) * d * s0[k]
                    + (3.0 * t2 - 2.0 * t3) * all[i + 1][k]
                    + (t3 - t2) * d * s1[k]
            }));
        }
    }
    out
}

/// 一个方向上的样条。
#[derive(Clone, Copy)]
struct Way {
    order: usize,
    closed: bool,
    poles: usize,
    knots: usize,
    /// 画几条线。
    rules: usize,
}

impl Way {
    fn new(b: &[u8], at: usize, closed: u8) -> Option<Way> {
        Some(Way {
            order: usize::from(b.get(at)? & 15) + 2,
            closed: b.get(at)? & closed != 0,
            poles: half(b, at + 2)?,
            knots: half(b, at + 4)?,
            rules: half(b, at + 6).unwrap_or(0),
        })
    }
}

/// 正在读的曲线或者曲面：控制点、节点、权在后面的图元里。
pub struct Bend {
    pub look: Look,
    /// 只有一个是曲线，两个是曲面。
    ways: Vec<Way>,
    rational: bool,
    pub poles: Vec<P3>,
    /// 每个图元里有几个点。
    pub rows: Vec<usize>,
    pub knots: Vec<f64>,
    pub weights: Vec<f64>,
    /// 图元写着自己占的地方：左、下、右、上。
    pub range: Option<[f64; 4]>,
}

impl Bend {
    pub fn new(surface: bool, b: &[u8], look: Look) -> Option<Bend> {
        let mut ways = vec![Way::new(b, 40, 0x80)?];
        if surface {
            ways.push(Way::new(b, 48, 0x80)?);
        } else {
            // 曲线的这个位置不是“几条线”。
            ways[0].rules = 0;
        }
        Some(Bend {
            look,
            ways,
            rational: b.get(40)? & 0x40 != 0,
            poles: Vec::new(),
            rows: Vec::new(),
            knots: Vec::new(),
            weights: Vec::new(),
            range: None,
        })
    }

    /// 要画的线。
    pub fn lines(self) -> Vec<Vec<P3>> {
        let heavy = self.rational && self.weights.len() >= self.poles.len();
        let own = self.drawn(heavy, false);
        let Some(range) = self.range.filter(|_| heavy) else {
            return own;
        };
        // 控制点有的已经乘过权，看哪一种和写着的范围对得上。
        let off = |all: &[Vec<P3>]| -> f64 {
            let side = |k: usize, up: bool| {
                let all = all.iter().flatten().map(|p| p[k]);
                if up {
                    all.fold(f64::MIN, f64::max)
                } else {
                    all.fold(f64::MAX, f64::min)
                }
            };
            (0..4).map(|i| (side(i % 2, i > 1) - range[i]).abs()).sum()
        };
        let other = self.drawn(heavy, true);
        if off(&other) < off(&own) { other } else { own }
    }

    fn drawn(&self, heavy: bool, weighed: bool) -> Vec<Vec<P3>> {
        let poles: Vec<P4> = self
            .poles
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let w = if heavy { self.weights[i] } else { 1.0 };
                let w = if w > 1e-9 { w } else { 1.0 };
                let k = if weighed { 1.0 } else { w };
                [p[0] * k, p[1] * k, p[2] * k, w]
            })
            .collect();
        let plain = |l: Vec<P4>| -> Vec<P3> {
            l.into_iter()
                .map(|p| [p[0] / p[3], p[1] / p[3], p[2] / p[3]])
                .collect()
        };
        match self.ways[..] {
            [w] => {
                let w = Way {
                    poles: poles.len(),
                    ..w
                };
                vec![plain(curve(&w, &poles, &self.knots))]
            }
            [u, v] => {
                // 一行一行存着，每行沿着 u 走。
                let wide = if self.rows.first() == Some(&v.poles) && u.poles != v.poles {
                    v.poles
                } else {
                    u.poles
                };
                if wide < 2 || poles.len() / wide < 2 {
                    return Vec::new();
                }
                let rows: Vec<Vec<P4>> = poles.chunks_exact(wide).map(<[P4]>::to_vec).collect();
                let across: Vec<Vec<P4>> = (0..wide)
                    .map(|i| rows.iter().map(|r| r[i]).collect())
                    .collect();
                let own = u.knots.min(self.knots.len());
                let (one, two) = self.knots.split_at(own);
                let u = Way { poles: wide, ..u };
                let v = Way {
                    poles: rows.len(),
                    ..v
                };
                let mut out = Vec::new();
                for (along, side, lines, knots, other) in
                    [(&u, &v, &across, one, two), (&v, &u, &rows, two, one)]
                {
                    let n = side.rules.clamp(2, 64);
                    for i in 0..n {
                        let t = i as f64 / (n - 1) as f64;
                        let own: Vec<P4> = lines.iter().map(|l| at(side, l, other, t)).collect();
                        out.push(plain(curve(along, &own, knots)));
                    }
                }
                out
            }
            _ => Vec::new(),
        }
    }
}

/// 控制点、节点、从哪儿画到哪儿、几次。
type Spread = (Vec<P4>, Vec<f64>, [f64; 2], usize);

/// 展开的控制点、节点和参数的范围。
fn spread(w: &Way, poles: &[P4], inner: &[f64]) -> Option<Spread> {
    let n = poles.len();
    if n < 2 {
        return None;
    }
    let order = w.order.min(if w.closed { usize::MAX } else { n });
    if w.closed {
        // 首尾相接：开头的几个点再来一遍。
        let all: Vec<P4> = poles.iter().cycle().take(n + order - 1).copied().collect();
        let knots = (0..all.len() + order).map(|i| i as f64).collect();
        return Some((
            all,
            knots,
            [(order - 1) as f64, (n + order - 1) as f64],
            order,
        ));
    }
    let many = n - order;
    let mut middle: Vec<f64> = if inner.len() >= many && inner[..many].is_sorted() {
        inner[..many].iter().map(|k| k.clamp(0.0, 1.0)).collect()
    } else {
        (1..=many).map(|i| i as f64 / (many + 1) as f64).collect()
    };
    let mut knots = vec![0.0; order];
    knots.append(&mut middle);
    knots.extend(vec![1.0; order]);
    Some((poles.to_vec(), knots, [0.0, 1.0], order))
}

fn blend(all: &[P4], knots: &[f64], order: usize, t: f64) -> P4 {
    let last = all.len() - 1;
    let span = knots.partition_point(|k| *k <= t).saturating_sub(1);
    let span = span.clamp(order - 1, last);
    let mut d: Vec<P4> = all[span + 1 - order..=span].to_vec();
    for r in 1..order {
        for j in (r..order).rev() {
            let i = span + 1 - order + j;
            let (a, b) = (knots[i], knots[i + order - r]);
            let k = if b > a { (t - a) / (b - a) } else { 0.0 };
            d[j] = std::array::from_fn(|c| d[j - 1][c] * (1.0 - k) + d[j][c] * k);
        }
    }
    d[order - 1]
}

fn at(w: &Way, poles: &[P4], inner: &[f64], t: f64) -> P4 {
    match spread(w, poles, inner) {
        Some((all, knots, [a, b], order)) => blend(&all, &knots, order, a + (b - a) * t),
        None => poles.first().copied().unwrap_or([0.0, 0.0, 0.0, 1.0]),
    }
}

fn curve(w: &Way, poles: &[P4], inner: &[f64]) -> Vec<P4> {
    let Some((all, knots, [a, b], order)) = spread(w, poles, inner) else {
        return poles.to_vec();
    };
    if order == 2 && !w.closed {
        return all;
    }
    let n = (w.poles * 8).clamp(16, 4000);
    (0..=n)
        .map(|i| blend(&all, &knots, order, a + (b - a) * i as f64 / n as f64))
        .collect()
}
