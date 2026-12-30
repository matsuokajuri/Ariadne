//! 不直接写成路径、只写几个数的形状：箭头、星形、圆角矩形、多边形、气泡。两种存法是一样的。

use specular_drawpage::kurbo::{BezPath, Shape};

use super::model::{Path, Seg};

/// 四分之一圆弧用三次曲线画的系数。
const ARC: f64 = 0.552_284_75;

fn lines(size: (f64, f64), all: &[(f64, f64)]) -> Path {
    let mut segs: Vec<Seg> = all
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i == 0 {
                Seg::Move(p.0, p.1)
            } else {
                Seg::Line(p.0, p.1)
            }
        })
        .collect();
    segs.push(Seg::Close);
    Path { size, segs }
}

pub fn rounded((w, h): (f64, f64), radius: f64) -> Path {
    let r = radius.max(0.0).min(w / 2.0).min(h / 2.0);
    let k = r * (1.0 - ARC);
    let segs = vec![
        Seg::Move(r, 0.0),
        Seg::Line(w - r, 0.0),
        Seg::Curve([w - k, 0.0, w, k, w, r]),
        Seg::Line(w, h - r),
        Seg::Curve([w, h - k, w - k, h, w - r, h]),
        Seg::Line(r, h),
        Seg::Curve([k, h, 0.0, h - k, 0.0, h - r]),
        Seg::Line(0.0, r),
        Seg::Curve([0.0, k, k, 0.0, r, 0.0]),
        Seg::Close,
    ];
    Path { size: (w, h), segs }
}

/// 正多边形，一个角朝上，撑满整个框。
pub fn polygon(size: (f64, f64), sides: f64) -> Path {
    let n = sides.round().clamp(3.0, 100.0) as usize;
    let all: Vec<_> = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            (a.sin(), -a.cos())
        })
        .collect();
    fill(size, &all)
}

/// 星形：几个角，里面的点离中心多远。
pub fn star(size: (f64, f64), points: f64, inner: f64) -> Path {
    let n = points.round().clamp(3.0, 100.0) as usize;
    let all: Vec<_> = (0..n * 2)
        .map(|i| {
            let a = std::f64::consts::PI * i as f64 / n as f64;
            let r = if i % 2 == 0 {
                1.0
            } else {
                inner.clamp(0.01, 1.0)
            };
            (a.sin() * r, -a.cos() * r)
        })
        .collect();
    fill(size, &all)
}

/// 拉到刚好撑满框。
fn fill(size: (f64, f64), all: &[(f64, f64)]) -> Path {
    let edge = |f: fn(&(f64, f64)) -> f64| {
        let (a, b) = all
            .iter()
            .fold((f64::MAX, f64::MIN), |m, p| (m.0.min(f(p)), m.1.max(f(p))));
        (a, (b - a).max(1e-9))
    };
    let (x, y) = (edge(|p| p.0), edge(|p| p.1));
    let all: Vec<_> = all
        .iter()
        .map(|p| ((p.0 - x.0) / x.1 * size.0, (p.1 - y.0) / y.1 * size.1))
        .collect();
    lines(size, &all)
}

/// 箭头：头有多长（按高度的几倍算），杆的边离框边有多宽（0 到 0.5 高）。
pub fn arrow(size: (f64, f64), long: f64, stem: f64, left: bool, both: bool) -> Path {
    let (w, h) = size;
    let head = long.abs().clamp(0.0, if both { w / 2.0 } else { w });
    let gap = (stem.clamp(0.0, 1.0) * h / 2.0).min(h / 2.0);
    let (top, low) = (gap, h - gap);
    let all = if both {
        vec![
            (0.0, h / 2.0),
            (head, 0.0),
            (head, top),
            (w - head, top),
            (w - head, 0.0),
            (w, h / 2.0),
            (w - head, h),
            (w - head, low),
            (head, low),
            (head, h),
        ]
    } else {
        vec![
            (0.0, top),
            (w - head, top),
            (w - head, 0.0),
            (w, h / 2.0),
            (w - head, h),
            (w - head, low),
            (0.0, low),
        ]
    };
    let all: Vec<_> = if left {
        all.iter().map(|p| (w - p.0, p.1)).collect()
    } else {
        all
    };
    lines(size, &all)
}

/// 加号：横竖两条杆，缺口有多大。
pub fn plus(size: (f64, f64), x: f64, y: f64) -> Path {
    let (w, h) = size;
    let (a, b) = (x.clamp(0.0, 1.0) * w / 2.0, y.clamp(0.0, 1.0) * h / 2.0);
    lines(
        size,
        &[
            (a, 0.0),
            (w - a, 0.0),
            (w - a, b),
            (w, b),
            (w, h - b),
            (w - a, h - b),
            (w - a, h),
            (a, h),
            (a, h - b),
            (0.0, h - b),
            (0.0, b),
            (a, b),
        ],
    )
}

/// 往右的尖角。
pub fn chevron(size: (f64, f64), depth: f64) -> Path {
    let (w, h) = size;
    let d = depth.clamp(0.0, 1.0) * w;
    lines(
        size,
        &[
            (0.0, 0.0),
            (w - d, 0.0),
            (w, h / 2.0),
            (w - d, h),
            (0.0, h),
            (d, h / 2.0),
        ],
    )
}

/// 说话的气泡：尾巴尖在哪里，多宽，圆角多大。尾巴在正中的是引出线那种。
pub fn bubble(size: (f64, f64), tail: (f64, f64), wide: f64, radius: f64, center: bool) -> Path {
    let (w, h) = size;
    let r = radius.max(0.0).min(w / 2.0).min(h / 2.0);
    let k = r * (1.0 - ARC);
    let half = (wide / 2.0).clamp(1.0, (w.min(h) / 2.0 - r).max(1.0));
    // 尾巴从哪一边出来：看它偏得最厉害的是哪边。
    let (dx, dy) = (
        (tail.0 - w / 2.0) / w.max(1e-6),
        (tail.1 - h / 2.0) / h.max(1e-6),
    );
    let inside = (0.0..=w).contains(&tail.0) && (0.0..=h).contains(&tail.1);
    let side = if inside {
        4
    } else if dx.abs() > dy.abs() {
        if dx > 0.0 { 1 } else { 3 }
    } else if dy > 0.0 {
        2
    } else {
        0
    };
    let mut segs = vec![Seg::Move(r, 0.0)];
    let spike = |segs: &mut Vec<Seg>, edge: usize| {
        if edge != side {
            return;
        }
        let flat = edge.is_multiple_of(2);
        let all = if flat { w } else { h };
        let at = if center {
            all / 2.0
        } else {
            let want = if flat { tail.0 } else { tail.1 };
            want.clamp((r + half).min(all / 2.0), (all - r - half).max(all / 2.0))
        };
        let put = |v: f64| match edge {
            0 => Seg::Line(v, 0.0),
            1 => Seg::Line(w, v),
            2 => Seg::Line(v, h),
            _ => Seg::Line(0.0, v),
        };
        let (a, b) = if edge < 2 {
            (at - half, at + half)
        } else {
            (at + half, at - half)
        };
        segs.extend([put(a), Seg::Line(tail.0, tail.1), put(b)]);
    };
    spike(&mut segs, 0);
    segs.extend([Seg::Line(w - r, 0.0), Seg::Curve([w - k, 0.0, w, k, w, r])]);
    spike(&mut segs, 1);
    segs.extend([
        Seg::Line(w, h - r),
        Seg::Curve([w, h - k, w - k, h, w - r, h]),
    ]);
    spike(&mut segs, 2);
    segs.extend([Seg::Line(r, h), Seg::Curve([k, h, 0.0, h - k, 0.0, h - r])]);
    spike(&mut segs, 3);
    segs.extend([
        Seg::Line(0.0, r),
        Seg::Curve([0.0, k, k, 0.0, r, 0.0]),
        Seg::Close,
    ]);
    Path { size, segs }
}

/// 带把手的点（进来的把手、点、出去的把手）连成的曲线。
pub fn joined(points: &[[(f64, f64); 3]], closed: bool, out: &mut Vec<Seg>) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    out.push(Seg::Move(first[1].0, first[1].1));
    let mut join = |a: &[(f64, f64); 3], b: &[(f64, f64); 3]| {
        out.push(if a[2] == a[1] && b[0] == b[1] {
            Seg::Line(b[1].0, b[1].1)
        } else {
            Seg::Curve([a[2].0, a[2].1, b[0].0, b[0].1, b[1].0, b[1].1])
        });
    };
    for w in points.windows(2) {
        join(&w[0], &w[1]);
    }
    if closed {
        join(last, first);
        out.push(Seg::Close);
    }
}

/// 坐标可以按任意大小写，摆的时候拉到框那么大：量出占了多大，挪到左上角。
pub fn snug(mut segs: Vec<Seg>) -> Option<Path> {
    while matches!(segs.last(), Some(Seg::Move(..))) {
        segs.pop();
    }
    let mut b = BezPath::new();
    for s in &segs {
        if b.elements().is_empty() && !matches!(s, Seg::Move(..)) {
            return None;
        }
        match *s {
            Seg::Move(x, y) => b.move_to((x, y)),
            Seg::Line(x, y) => b.line_to((x, y)),
            Seg::Quad([a, c, x, y]) => b.quad_to((a, c), (x, y)),
            Seg::Curve([a, c, d, e, x, y]) => b.curve_to((a, c), (d, e), (x, y)),
            Seg::Close => b.close_path(),
        }
    }
    if segs.is_empty() {
        return None;
    }
    let r = b.bounding_box();
    let (dx, dy) = (r.x0, r.y0);
    let shift = |v: &mut [f64]| {
        for (i, v) in v.iter_mut().enumerate() {
            *v -= if i % 2 == 0 { dx } else { dy };
        }
    };
    for s in &mut segs {
        match s {
            Seg::Move(x, y) | Seg::Line(x, y) => {
                *x -= dx;
                *y -= dy;
            }
            Seg::Quad(v) => shift(v),
            Seg::Curve(v) => shift(v),
            Seg::Close => {}
        }
    }
    Some(Path {
        size: (r.width(), r.height()),
        segs,
    })
}

/// 就是一个方框。
pub fn is_box(p: &Path) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3 * (p.size.0 + p.size.1).max(1e-9);
    let corner =
        |x: f64, y: f64| (near(x, 0.0) || near(x, p.size.0)) && (near(y, 0.0) || near(y, p.size.1));
    let [Seg::Move(a, b), rest @ ..] = &p.segs[..] else {
        return false;
    };
    let mut at = (*a, *b);
    let mut turns = 0;
    let sides = rest.iter().all(|s| match *s {
        Seg::Line(x, y) => {
            // 一次只走横的或竖的，不走对角。
            let straight = near(x, at.0) != near(y, at.1);
            at = (x, y);
            turns += 1;
            straight && corner(x, y)
        }
        Seg::Close => true,
        _ => false,
    });
    sides && corner(*a, *b) && (3..=4).contains(&turns) && p.closed()
}

/// `M 0 0 L 100 0 C … Z` 这样写的路径。
pub fn path(text: &str, size: (f64, f64)) -> Option<Path> {
    let mut segs = Vec::new();
    let mut words = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .peekable();
    let mut kind = "";
    while let Some(w) = words.peek().copied() {
        if w.starts_with(|c: char| c.is_ascii_alphabetic()) {
            kind = w;
            words.next();
        } else if kind.is_empty() || kind == "Z" || kind == "z" {
            return None;
        }
        let mut next = || words.next().and_then(super::super::xml::number);
        segs.push(match kind {
            "M" => Seg::Move(next()?, next()?),
            "L" => Seg::Line(next()?, next()?),
            "Q" => Seg::Quad([next()?, next()?, next()?, next()?]),
            "C" => Seg::Curve([next()?, next()?, next()?, next()?, next()?, next()?]),
            "Z" | "z" => Seg::Close,
            _ => return None,
        });
        if segs.len() > 200_000 {
            return None;
        }
    }
    // 收尾常多写一个没有用的 M。
    while matches!(segs.last(), Some(Seg::Move(..))) {
        segs.pop();
    }
    (!segs.is_empty()).then_some(Path { size, segs })
}
