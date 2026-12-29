//! 形状的轮廓：顶点和线段的两种写法，换成 SVG 的路径。

use std::fmt::Write as _;

use crate::office::xml::El;

/// `x' = a x + c y + e`，`y' = b x + d y + f`。
pub type Place = [f64; 6];
type P = (f64, f64);

pub const HOME: Place = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
/// 四分之一个圆用一段曲线画，两个控制点有多远。
const ROUND: f64 = 0.552_284_75;

pub fn place(text: &str) -> Option<Place> {
    let all: Vec<f64> = (text.split_whitespace())
        .map(|v| v.parse().ok().filter(|v: &f64| v.is_finite()))
        .collect::<Option<_>>()?;
    all.try_into().ok()
}

pub fn times(m: Place, n: Place) -> Place {
    let p = by(m, (n[4], n[5]));
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        p.0,
        p.1,
    ]
}

pub fn by(m: Place, (x, y): P) -> P {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// 一个顶点，和从它出去、到它这里来的控制点。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vert {
    at: P,
    out: Option<P>,
    into: Option<P>,
}

/// 一段：从第几个顶点到第几个，是不是曲线。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prim(usize, usize, bool);

/// `<V vx="…" vy="…" c0x="…" c0y="…"/>`。
pub fn vert(e: &El) -> Vert {
    let n = |k: &str| e.num(k).filter(|v| v.is_finite());
    Vert {
        at: (n("vx").unwrap_or(0.0), n("vy").unwrap_or(0.0)),
        out: n("c0x").zip(n("c0y")),
        into: n("c1x").zip(n("c1y")),
    }
}

/// `<P T="B" p0="0" p1="1"/>`。
pub fn prim(e: &El) -> Option<Prim> {
    let n = |k: &str| e.at(k)?.parse().ok();
    Some(Prim(n("p0")?, n("p1")?, e.at("T") == Some("B")))
}

/// 开头的一个数，和后面的。
fn number(s: &str) -> Option<(f64, &str)> {
    let s = s.trim_start();
    let b = s.as_bytes();
    let mut n = 0;
    while n < b.len() {
        let sign = b"+-".contains(&b[n]) && (n == 0 || b"eE".contains(&b[n - 1]));
        if !(sign || b[n].is_ascii_digit() || b[n] == b'.' || n > 0 && b"eE".contains(&b[n])) {
            break;
        }
        n += 1;
    }
    let v: f64 = s[..n].parse().ok()?;
    v.is_finite().then_some((v, &s[n..]))
}

/// `V1.5 2c0x1c1x1V…`：只写了 x 的控制点是占位的。
pub fn verts(text: &str) -> Vec<Vert> {
    let mut all = Vec::new();
    for one in text.split('V').skip(1) {
        let Some((x, rest)) = number(one) else { break };
        let Some((y, mut rest)) = number(rest) else {
            break;
        };
        let mut handles = [None; 4];
        while let Some(tail) = rest.trim_start().strip_prefix('c') {
            let slot = match tail.get(..2) {
                Some("0x") => 0,
                Some("0y") => 1,
                Some("1x") => 2,
                Some("1y") => 3,
                _ => break,
            };
            let Some((v, after)) = number(&tail[2..]) else {
                break;
            };
            handles[slot] = Some(v);
            rest = after;
        }
        all.push(Vert {
            at: (x, y),
            out: handles[0].zip(handles[1]),
            into: handles[2].zip(handles[3]),
        });
    }
    all
}

/// `L0 1B1 2`；或者只写 `LineClosed`：所有顶点依次连起来。
pub fn prims(text: &str, count: usize) -> Vec<Prim> {
    let text = text.trim();
    if text.starts_with("Line") || text.is_empty() {
        let mut all: Vec<Prim> = (1..count).map(|i| Prim(i - 1, i, false)).collect();
        if text.contains("Closed") && count > 1 {
            all.push(Prim(count - 1, 0, false));
        }
        return all;
    }
    let mut all = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['L', 'B']) {
        let curved = rest.as_bytes()[at] == b'B';
        let Some((a, tail)) = number(&rest[at + 1..]) else {
            break;
        };
        let Some((b, tail)) = number(tail) else { break };
        all.push(Prim(a.max(0.0) as usize, b.max(0.0) as usize, curved));
        rest = tail;
    }
    all
}

enum Step {
    Start(P),
    Line(P),
    Curve(P, P, P),
    Close,
}

#[derive(Default)]
pub struct Outline(Vec<Step>);

impl Outline {
    pub fn start(&mut self, p: P) {
        self.0.push(Step::Start(p));
    }

    pub fn line(&mut self, p: P) {
        self.0.push(Step::Line(p));
    }

    /// 从一点拐到另一点，`by` 是中间的角。
    fn bend(&mut self, from: P, by: P, to: P) {
        let near = |p: P| {
            let part = |a: f64, b: f64| a + (b - a) * ROUND;
            (part(p.0, by.0), part(p.1, by.1))
        };
        self.0.push(Step::Curve(near(from), near(to), to));
    }

    pub fn rect(&mut self, w: f64, h: f64, r: f64) {
        let (x, y) = (w / 2.0, h / 2.0);
        // 负的是往里凹的圆角，照直角画。
        let r = r.clamp(0.0, x.min(y).max(0.0));
        let corners = [(x, -y), (x, y), (-x, y), (-x, -y)];
        self.start((-x + r, -y));
        for (i, c) in corners.into_iter().enumerate() {
            let next = corners[(i + 1) % 4];
            let last = corners[(i + 3) % 4];
            let off = |to: P| {
                let d = (to.0 - c.0, to.1 - c.1);
                let l = (d.0 * d.0 + d.1 * d.1).sqrt().max(1e-12);
                (c.0 + d.0 / l * r, c.1 + d.1 / l * r)
            };
            self.line(off(last));
            if r > 0.0 {
                self.bend(off(last), c, off(next));
            }
        }
        self.0.push(Step::Close);
    }

    pub fn ellipse(&mut self, x: f64, y: f64) {
        let y = if y == 0.0 { x } else { y };
        self.start((x, 0.0));
        self.bend((x, 0.0), (x, y), (0.0, y));
        self.bend((0.0, y), (-x, y), (-x, 0.0));
        self.bend((-x, 0.0), (-x, -y), (0.0, -y));
        self.bend((0.0, -y), (x, -y), (x, 0.0));
        self.0.push(Step::Close);
    }

    pub fn polygon(&mut self, n: usize, r: f64) {
        let n = n.clamp(3, 1000);
        for i in 0..n {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            let p = (r * a.cos(), r * a.sin());
            if i == 0 { self.start(p) } else { self.line(p) }
        }
        self.0.push(Step::Close);
    }

    pub fn joined(&mut self, verts: &[Vert], prims: &[Prim]) {
        let mut first = usize::MAX;
        let mut last = usize::MAX;
        for Prim(a, b, curved) in prims {
            let (Some(from), Some(to)) = (verts.get(*a), verts.get(*b)) else {
                continue;
            };
            if *a != last {
                self.start(from.at);
                first = *a;
            }
            if *curved {
                let (p, q) = (from.out.unwrap_or(from.at), to.into.unwrap_or(to.at));
                self.0.push(Step::Curve(p, q, to.at));
            } else {
                self.line(to.at);
            }
            last = *b;
            if last == first {
                self.0.push(Step::Close);
                last = usize::MAX;
            }
        }
    }

    /// 写成 SVG 的路径，和经过的点（算大小用，控制点也算进去）。
    pub fn written(&self, m: Place) -> (String, Vec<P>) {
        let mut o = String::new();
        let mut all = Vec::new();
        for s in &self.0 {
            let (c, points): (char, &[P]) = match s {
                Step::Start(p) => ('M', std::slice::from_ref(p)),
                Step::Line(p) => ('L', std::slice::from_ref(p)),
                Step::Curve(p, q, r) => ('C', &[*p, *q, *r]),
                Step::Close => {
                    o.push('Z');
                    continue;
                }
            };
            o.push(c);
            for (i, p) in points.iter().enumerate() {
                let p = by(m, *p);
                let gap = if i > 0 { " " } else { "" };
                let _ = write!(o, "{gap}{:.4} {:.4}", p.0, p.1);
                all.push(p);
            }
        }
        (o, all)
    }
}
