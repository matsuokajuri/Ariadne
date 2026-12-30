//! 把图形裁到一个长方形里。

use specular_drawpage::kurbo::{BezPath, PathEl, Point, Rect, flatten};

/// `closed`：当成一块块的面，不然当成线。
pub fn path(p: &BezPath, to: Rect, closed: bool) -> BezPath {
    let near = (to.width().hypot(to.height()) * 1e-5).max(1e-9);
    let mut parts: Vec<Vec<Point>> = Vec::new();
    flatten(p, near, |e| match e {
        PathEl::MoveTo(p) => parts.push(vec![p]),
        PathEl::LineTo(p) => {
            if let Some(l) = parts.last_mut() {
                l.push(p);
            }
        }
        PathEl::ClosePath => {
            if let Some(l) = parts.last_mut() {
                l.push(l[0]);
            }
        }
        _ => {}
    });
    let mut out = BezPath::new();
    for l in parts {
        if closed {
            let l = face(l, to);
            if l.len() > 2 {
                out.move_to(l[0]);
                l[1..].iter().for_each(|p| out.line_to(*p));
                out.close_path();
            }
            continue;
        }
        let mut last = None;
        for w in l.windows(2) {
            let Some((a, b)) = segment(w[0], w[1], to) else {
                continue;
            };
            if last != Some(a) {
                out.move_to(a);
            }
            out.line_to(b);
            last = Some(b);
        }
    }
    out
}

/// 线段在长方形里的一截。
fn segment(a: Point, b: Point, r: Rect) -> Option<(Point, Point)> {
    let d = b - a;
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-d.x, a.x - r.x0),
        (d.x, r.x1 - a.x),
        (-d.y, a.y - r.y0),
        (d.y, r.y1 - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            from = from.max(q / p);
        } else {
            to = to.min(q / p);
        }
    }
    (from < to).then(|| {
        let at = |t: f64| match t {
            0.0 => a,
            1.0 => b,
            t => a + d * t,
        };
        (at(from), at(to))
    })
}

/// 一条边：点离它多远、边在哪儿、哪一侧算里面。
type Side = (fn(Point) -> f64, f64, f64);

/// 一圈点依次被四条边裁。
fn face(mut l: Vec<Point>, r: Rect) -> Vec<Point> {
    let sides: [Side; 4] = [
        (|p| p.x, r.x0, 1.0),
        (|p| p.x, r.x1, -1.0),
        (|p| p.y, r.y0, 1.0),
        (|p| p.y, r.y1, -1.0),
    ];
    for (of, at, sign) in sides {
        let deep = |p: Point| (of(p) - at) * sign;
        let mut out = Vec::with_capacity(l.len() + 4);
        for (i, b) in l.iter().enumerate() {
            let a = l[(i + l.len() - 1) % l.len()];
            let (da, db) = (deep(a), deep(*b));
            if (da < 0.0) != (db < 0.0) {
                out.push(a.lerp(*b, da / (da - db)));
            }
            if db >= 0.0 {
                out.push(*b);
            }
        }
        l = out;
        if l.is_empty() {
            break;
        }
    }
    l
}

/// 用一组平行线填满：与水平方向成 `turned` 度，相隔 `gap`。
pub fn ruled(p: &BezPath, turned: f64, gap: f64) -> BezPath {
    use specular_drawpage::kurbo::{Affine, Shape};
    const MOST: f64 = 4000.0;
    let back = Affine::rotate(turned.to_radians());
    let own = back.inverse() * p.clone();
    let all = own.bounding_box();
    let mut out = BezPath::new();
    let gap = gap.max(all.height() / MOST);
    if !(gap > 0.0 && gap.is_finite()) {
        return out;
    }
    let mut sides = Vec::new();
    let (mut first, mut last) = (Point::ZERO, Point::ZERO);
    flatten(&own, gap * 0.05, |e| match e {
        PathEl::MoveTo(p) => (first, last) = (p, p),
        PathEl::LineTo(p) => {
            sides.push((last, p));
            last = p;
        }
        PathEl::ClosePath => {
            sides.push((last, first));
            last = first;
        }
        _ => {}
    });
    let mut y = (all.y0 / gap).ceil() * gap;
    // 太密的填充画出来也是一片，坏了的文件里还会密得没有尽头。
    let mut lines = 20_000;
    while y <= all.y1 && lines > 0 {
        lines -= 1;
        let cross = |(a, b): &(Point, Point)| {
            ((a.y <= y) != (b.y <= y)).then(|| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
        };
        let mut at: Vec<f64> = sides.iter().filter_map(cross).collect();
        at.sort_by(f64::total_cmp);
        for w in at.chunks_exact(2) {
            out.move_to(back * Point::new(w[0], y));
            out.line_to(back * Point::new(w[1], y));
        }
        y += gap;
    }
    out
}
