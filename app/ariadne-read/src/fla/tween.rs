//! 中间的画面：快慢、挪动、旋转、沿着引导线走，和补间动画自己的一条条曲线。

use super::swf::{Matrix, Tint, moved};
use crate::office::xml::El;

/// 快慢：0 到 1 换成 0 到 1。
#[derive(Clone, Debug, PartialEq)]
pub enum Ease {
    /// -100 先快后慢，100 先慢后快。
    Plain(f64),
    /// 一段接一段的三次曲线。
    Custom(Vec<(f64, f64)>),
}

impl Ease {
    /// 帧上写着的，按管什么分开：`position`、`rotation`、`scale`、`color`、`all`。
    pub fn read(f: &El) -> Vec<(String, Ease)> {
        let mut out = Vec::new();
        for e in f.kid("tweens").iter().flat_map(|t| &t.kids) {
            let to = e.at("target").unwrap_or("all").to_owned();
            if e.is("CustomEase") {
                let of = |p: &El| (p.num("x").unwrap_or(0.0), p.num("y").unwrap_or(0.0));
                let points: Vec<_> = e.all("Point").map(of).collect();
                if points.len() >= 4 {
                    out.push((to, Ease::Custom(points)));
                }
            } else if let Some(v) = e.num("intensity") {
                out.push((to, Ease::Plain(-v)));
            }
        }
        if out.is_empty()
            && let Some(a) = f.num("acceleration").filter(|a| *a != 0.0)
        {
            out.push(("all".into(), Ease::Plain(a)));
        }
        out
    }

    pub fn at(&self, t: f64) -> f64 {
        match self {
            Ease::Plain(a) => t - a.clamp(-100.0, 100.0) / 100.0 * t * (1.0 - t),
            Ease::Custom(p) => {
                for c in p.windows(4).step_by(3) {
                    if t <= c[3].0 || c[3] == p[p.len() - 1] {
                        return bent([c[0], c[1], c[2], c[3]], t);
                    }
                }
                t
            }
        }
    }
}

/// 三次曲线上横坐标是 `x` 的地方有多高。
fn bent(c: [(f64, f64); 4], x: f64) -> f64 {
    let of = |t: f64, k: [f64; 4]| {
        let u = 1.0 - t;
        u * u * u * k[0] + 3.0 * u * u * t * k[1] + 3.0 * u * t * t * k[2] + t * t * t * k[3]
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = f64::midpoint(lo, hi);
        if of(mid, c.map(|p| p.0)) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    of(f64::midpoint(lo, hi), c.map(|p| p.1))
}

/// 按管什么找快慢；没有单独写的用 `all`。
pub fn eased(all: &[(String, Ease)], what: &str, t: f64) -> f64 {
    let of = |k: &str| all.iter().find(|e| e.0 == k);
    of(what).or_else(|| of("all")).map_or(t, |e| e.1.at(t))
}

/// 矩阵拆成两个方向的角度和长短。
#[derive(Clone, Copy, Debug)]
struct Parts {
    x: f64,
    y: f64,
    long: (f64, f64),
}

fn parts(m: Matrix) -> Parts {
    let long = (m[0].hypot(m[1]), m[2].hypot(m[3]));
    let x = m[1].atan2(m[0]);
    let y = (-m[2]).atan2(m[3]);
    Parts {
        x: if long.0 == 0.0 { y } else { x },
        y: if long.1 == 0.0 { x } else { y },
        long,
    }
}

fn made(p: Parts, center: (f64, f64), at: (f64, f64)) -> Matrix {
    let mut m = [
        p.long.0 * p.x.cos(),
        p.long.0 * p.x.sin(),
        -p.long.1 * p.y.sin(),
        p.long.1 * p.y.cos(),
        0.0,
        0.0,
    ];
    let c = moved(m, center);
    (m[4], m[5]) = (at.0 - c.0, at.1 - c.1);
    m
}

/// 走近路的角度差。
fn short(d: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    let d = d.rem_euclid(TAU);
    if d > PI { d - TAU } else { d }
}

/// 一头的样子：矩阵和绕着转的点。
pub type End = (Matrix, (f64, f64));

/// 引导线，和要不要跟着它转。
pub struct Rail<'a> {
    pub line: &'a [(f64, f64)],
    pub along: bool,
}

/// 从 `a` 到 `b` 走了 `t`（0 到 1）时的矩阵。
pub fn between(
    (a, ca): End,
    (b, cb): End,
    t: f64,
    ease: &[(String, Ease)],
    turns: Option<i32>,
    rail: Option<&Rail>,
) -> Matrix {
    let (p, q) = (parts(a), parts(b));
    let e = |k: &str| eased(ease, k, t);
    let (go, turn, grow) = (e("position"), e("rotation"), e("scale"));
    let mix = |x: f64, y: f64, t: f64| x + (y - x) * t;
    let mut dx = short(q.x - p.x);
    // 另一个方向跟着转，歪的部分单独变。
    let lean = short((q.y - q.x) - (p.y - p.x));
    if let Some(n) = turns {
        use std::f64::consts::TAU;
        dx = if n >= 0 {
            dx.rem_euclid(TAU) + TAU * f64::from(n)
        } else {
            dx.rem_euclid(TAU) - TAU * f64::from(-n)
        };
    }
    let mut now = Parts {
        x: p.x + dx * turn,
        y: p.y + dx * turn + lean * turn,
        long: (mix(p.long.0, q.long.0, grow), mix(p.long.1, q.long.1, grow)),
    };
    let (from, to) = (moved(a, ca), moved(b, cb));
    let mut at = (mix(from.0, to.0, go), mix(from.1, to.1, go));
    if let Some(r) = rail
        && let Some((p, d)) = ride(r.line, from, to, go)
    {
        at = p;
        if r.along {
            now.x += d;
            now.y += d;
        }
    }
    let center = (mix(ca.0, cb.0, go), mix(ca.1, cb.1, go));
    made(now, center, at)
}

/// 沿着引导线从离 `from` 最近的地方走到离 `to` 最近的地方：现在在哪，方向比开头转了多少。
fn ride(
    line: &[(f64, f64)],
    from: (f64, f64),
    to: (f64, f64),
    t: f64,
) -> Option<((f64, f64), f64)> {
    if line.len() < 2 {
        return None;
    }
    let mut long = vec![0.0];
    for w in line.windows(2) {
        long.push(long[long.len() - 1] + (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1));
    }
    let near = |p: (f64, f64)| {
        let mut best = (f64::MAX, 0.0);
        for (i, w) in line.windows(2).enumerate() {
            let (d, e) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let n = d * d + e * e;
            let k = if n == 0.0 {
                0.0
            } else {
                (((p.0 - w[0].0) * d + (p.1 - w[0].1) * e) / n).clamp(0.0, 1.0)
            };
            let far = (w[0].0 + d * k - p.0).hypot(w[0].1 + e * k - p.1);
            if far < best.0 {
                best = (far, long[i] + (long[i + 1] - long[i]) * k);
            }
        }
        best
    };
    let (a, b) = (near(from), near(to));
    // 离线太远的不是照它走的。
    if a.0 > 40.0 || b.0 > 40.0 {
        return None;
    }
    let spot = |s: f64| {
        let i = long.partition_point(|l| *l < s).clamp(1, line.len() - 1);
        let (p, q) = (line[i - 1], line[i]);
        let k = (s - long[i - 1]) / (long[i] - long[i - 1]).max(1e-9);
        let way = (q.1 - p.1).atan2(q.0 - p.0);
        ((p.0 + (q.0 - p.0) * k, p.1 + (q.1 - p.1) * k), way)
    };
    let (p, way) = spot(a.1 + (b.1 - a.1) * t);
    Some((p, short(way - spot(a.1).1)))
}

/// 补间动画（CS4 起）：每个属性一条曲线。
#[derive(Clone, Debug, Default)]
pub struct Core {
    scale: f64,
    props: Vec<(String, Vec<Key>, Option<f64>)>,
    tint: Option<[u8; 4]>,
}

#[derive(Clone, Copy, Debug)]
struct Key {
    at: f64,
    v: f64,
    /// 前后的把手：离开多少时间、多高。
    back: (f64, f64),
    on: (f64, f64),
}

impl Core {
    pub fn read(e: &El) -> Option<Core> {
        let mut found = Vec::new();
        e.find_all("AnimationCore", &mut found);
        let core = *found.first()?;
        let maps: Vec<f64> = core
            .all("TimeMap")
            .map(|m| m.num("strength").unwrap_or(0.0))
            .collect();
        let mut out = Core {
            scale: core
                .num("TimeScale")
                .filter(|s| *s > 0.0)
                .unwrap_or(24000.0),
            ..Core::default()
        };
        let mut props = Vec::new();
        core.find_all("Property", &mut props);
        for p in props {
            let Some(id) = p.at("id") else { continue };
            let pair = |s: Option<&str>| {
                let (a, b) = s?.split_once(',')?;
                Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
            };
            let mut keys = Vec::new();
            for k in p.all("Keyframe") {
                let Some((_, v)) = pair(k.at("anchor")) else {
                    if id == "Tint_Color" {
                        out.tint = Some(super::figure::color(k.at("anchor"), None));
                    }
                    continue;
                };
                let v: f64 = v;
                keys.push(Key {
                    at: k.num("timevalue").unwrap_or(0.0),
                    v,
                    back: pair(k.at("previous")).unwrap_or((0.0, v)),
                    on: pair(k.at("next")).unwrap_or((0.0, v)),
                });
            }
            keys.sort_by(|a: &Key, b| a.at.total_cmp(&b.at));
            if keys.is_empty() {
                continue;
            }
            let plain = p.flag("ignoreTimeMap") == Some(true);
            let which = p.num("TimeMapIndex").unwrap_or(0.0).max(0.0) as usize;
            let map = maps.get(which).copied().filter(|s| !plain && *s != 0.0);
            out.props.push((id.to_owned(), keys, map));
        }
        (!out.props.is_empty()).then_some(out)
    }

    fn value(&self, id: &str, time: f64) -> Option<f64> {
        let (_, keys, map) = self.props.iter().find(|p| p.0 == id)?;
        let mut time = time;
        if let Some(s) = map
            && let Some(l) = keys.last().filter(|l| l.at > 0.0)
        {
            time = Ease::Plain(-s).at((time / l.at).clamp(0.0, 1.0)) * l.at;
        }
        let i = keys.partition_point(|k| k.at <= time);
        if i == 0 {
            return Some(keys[0].v);
        }
        let a = keys[i - 1];
        let Some(b) = keys.get(i) else {
            return Some(a.v);
        };
        let c = [
            (a.at, a.v),
            (a.at + a.on.0, a.on.1),
            (b.at + b.back.0, b.back.1),
            (b.at, b.v),
        ];
        Some(bent(c, time))
    }

    /// 过了 `n` 帧时的样子；没有写的照 `from` 原来的。
    pub fn at(&self, n: usize, rate: f64, (from, center): End) -> (Matrix, Tint) {
        let time = n as f64 / rate * self.scale;
        let of = |k: &str| self.value(k, time);
        let mut p = parts(from);
        let lean = p.y - p.x;
        if let Some(r) = of("Rotation_Z") {
            p.x = r.to_radians();
        }
        p.y = p.x + of("Skew_X").map_or(lean, f64::to_radians);
        if let Some(s) = of("Skew_Y") {
            p.x += s.to_radians();
        }
        if let Some(s) = of("Scale_X") {
            p.long.0 = s / 100.0;
        }
        if let Some(s) = of("Scale_Y") {
            p.long.1 = s / 100.0;
        }
        let at = moved(from, center);
        let at = (
            at.0 + of("Motion_X").unwrap_or(0.0),
            at.1 + of("Motion_Y").unwrap_or(0.0),
        );
        let mut t = Tint::NONE;
        if let Some(a) = of("Alpha_Amount") {
            t.mul[3] = a / 100.0;
        }
        for (i, c) in ["R", "G", "B", "A"].iter().enumerate() {
            if let Some(v) = of(&format!("AdvClr_{c}_Pct")) {
                t.mul[i] = v / 100.0;
            }
            if let Some(v) = of(&format!("AdvClr_{c}_Offset")) {
                t.add[i] = v;
            }
        }
        if let Some(b) = of("Brightness_Amount") {
            let b = (b / 100.0).clamp(-1.0, 1.0);
            for i in 0..3 {
                t.mul[i] = 1.0 - b.abs();
                t.add[i] = b.max(0.0) * 255.0;
            }
        }
        if let (Some(k), Some(c)) = (of("Tint_Amount"), self.tint) {
            let k = (k / 100.0).clamp(0.0, 1.0);
            for (i, c) in c.iter().take(3).enumerate() {
                t.mul[i] = 1.0 - k;
                t.add[i] = f64::from(*c) * k;
            }
        }
        (made(p, center, at), t)
    }
}

/// 调整颜色的四个数换成 4 行 5 列。
pub fn adjusted(v: &[f64]) -> [f64; 20] {
    let get = |i: usize| v.get(i).copied().unwrap_or(0.0);
    let (light, contrast, full, hue) = (get(0), get(1), get(2), get(3));
    // 对比度按十个一档写着的表。
    const STEPS: [f64; 11] = [0.0, 0.12, 0.25, 0.44, 0.71, 1.0, 1.6, 2.37, 4.0, 7.3, 10.0];
    let c = contrast.clamp(-100.0, 100.0);
    let k = if c < 0.0 {
        1.0 + c / 100.0
    } else {
        let i = ((c / 10.0) as usize).min(9);
        1.0 + STEPS[i] + (STEPS[i + 1] - STEPS[i]) * (c / 10.0 - i as f64)
    };
    let shift = light + 127.0 * 0.5 * (1.0 - k);
    let s = full.clamp(-100.0, 100.0);
    let s = 1.0 + if s > 0.0 { 3.0 * s / 100.0 } else { s / 100.0 };
    let w = [0.3086, 0.6094, 0.082];
    let (sin, cos) = hue.to_radians().sin_cos();
    let l = [0.213, 0.715, 0.072];
    let turn = [
        [
            l[0] + cos * (1.0 - l[0]) - sin * l[0],
            l[1] - cos * l[1] - sin * l[1],
            l[2] - cos * l[2] + sin * (1.0 - l[2]),
        ],
        [
            l[0] - cos * l[0] + sin * 0.143,
            l[1] + cos * (1.0 - l[1]) + sin * 0.14,
            l[2] - cos * l[2] - sin * 0.283,
        ],
        [
            l[0] - cos * l[0] - sin * (1.0 - l[0]),
            l[1] - cos * l[1] + sin * l[1],
            l[2] + cos * (1.0 - l[2]) + sin * l[2],
        ],
    ];
    let mut out = [0.0; 20];
    for (r, row) in turn.iter().enumerate() {
        for c in 0..3 {
            // 先饱和度，再色相，最后对比度和亮度。
            let of = |j: usize| (1.0 - s) * w[c] + if j == c { s } else { 0.0 };
            out[r * 5 + c] = k * (0..3).map(|j| row[j] * of(j)).sum::<f64>();
        }
        out[r * 5 + 4] = shift;
    }
    out[18] = 1.0;
    out
}
