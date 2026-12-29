//! ACIS 的实体（`.sat`、`.sab`，以及 Autodesk 自己的 `.smt`、`.smb`）；DWG 里的三维实体
//! 也是这样存的，图纸上只画它的棱。

use std::collections::HashSet;
use std::sync::Arc;

use acadrust::entities::acis::{
    SabReader, SatAttribute, SatBody, SatCoedge, SatConeSurface, SatDocument, SatEdge,
    SatEllipseCurve, SatFace, SatIntCurve, SatLoop, SatPlaneSurface, SatPoint, SatPointer,
    SatRecord, SatShell, SatSphereSurface, SatSplineSurface, SatStraightCurve, SatTorusSurface,
    SatVertex, Sense,
};

use super::geom::{Curve, Frame, P, Place, Sheet, Spline, Surface, dist, dot, sub};
use super::mesh::Face;
use super::{Colour, Model, Shape, Use};

const FINE: f64 = 0.002;
const TURN: f64 = 0.1;
/// 一圈里最多走这么多条棱，指错了也不会转个没完。
const MOST: usize = 1 << 20;

pub fn sniff(b: &[u8]) -> bool {
    if b.starts_with(b"ACIS BinaryFile") || b.starts_with(b"ASM BinaryFile") {
        return true;
    }
    // 第一行是三四个数：版本、记录数、实体数、有没有历史。
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]).into_owned();
    let mut lines = head.lines();
    let first: Option<Vec<i64>> = lines.next().map_or(Some(vec![]), |l| {
        l.split_ascii_whitespace().map(|w| w.parse().ok()).collect()
    });
    let numbers =
        first.is_some_and(|n| (3..=4).contains(&n.len()) && (100..100_000).contains(&n[0]));
    numbers
        && ["body $", "asmheader $", "transform $", "-0 "]
            .iter()
            .any(|w| head.contains(w))
}

/// `None`：读不懂。
pub fn read(b: &[u8]) -> Option<Model> {
    let d = if b.starts_with(b"A") {
        SabReader::read(b).ok()?
    } else {
        SatDocument::parse(&String::from_utf8_lossy(b)).ok()?
    };
    // 文件头第三行的头一个数：一个单位是多少毫米；没写明的是 -1。
    let unit = d.header.spatial_resolution;
    let unit = if unit > 0.0 && unit.is_finite() {
        unit
    } else {
        1.0
    };
    let made = &d.header.product_id;
    let mut m = Model {
        system: Some(made.trim().to_owned()).filter(|s| !s.is_empty()),
        ..Model::default()
    };
    for r in &d.records {
        let Some(body) = SatBody::from_record(r) else {
            continue;
        };
        let mut shape = Shape::default();
        m.missed += Reader { d: &d }.body(&body, &mut shape);
        if shape.is_empty() {
            continue;
        }
        let own = d.resolve(body.transform()).and_then(place);
        let place = Place::scale(unit).after(&own.unwrap_or(Place::scale(1.0)));
        let (colour, name) = traits(&d, r.attribute);
        m.uses.push(Use {
            shape: m.shapes.len(),
            place,
            colour,
            name,
        });
        m.shapes.push(shape);
    }
    Some(m)
}

fn p(v: (f64, f64, f64)) -> P {
    [v.0, v.1, v.2]
}

/// 实体放在哪儿：三行转法、移到哪儿、放大几倍。
fn place(r: &SatRecord) -> Option<Place> {
    if !r.is_a("transform") {
        return None;
    }
    let mut v = Vec::with_capacity(13);
    for t in &r.tokens {
        if let Some((c, n)) = t.coordinate_components() {
            v.extend_from_slice(&c[..n]);
        } else if let Some(f) = t.as_float() {
            v.push(f);
        } else if let Some(s) = t.as_string() {
            // 有的二进制文件把整个矩阵写成一串字。
            let words = s.split_ascii_whitespace();
            v.extend(words.map_while(|w| w.parse::<f64>().ok()));
        }
    }
    let v = v.get(..13)?;
    let k = v[12];
    let row = |i: usize| [v[i] * k, v[i + 1] * k, v[i + 2] * k];
    v.iter().all(|v| v.is_finite()).then(|| Place {
        m: [row(0), row(3), row(6)],
        t: [v[9], v[10], v[11]],
    })
}

/// 附在实体、面上的颜色和名字。
fn traits(d: &SatDocument, first: SatPointer) -> (Option<Colour>, Option<String>) {
    let (mut colour, mut name) = (None, None);
    let mut next = first;
    for _ in 0..64 {
        let Some(a) = d.resolve(next).and_then(SatAttribute::from_record) else {
            break;
        };
        let kind = a.record().entity_type.as_str();
        let said = a.payload();
        if kind.starts_with("rgb_color") {
            let mut v: Vec<f64> = said.iter().filter_map(|t| t.as_float()).collect();
            for t in said {
                if let Some((c, 3)) = t.coordinate_components() {
                    v = c.to_vec();
                }
            }
            if let [.., r, g, b] = v[..]
                && [r, g, b].iter().all(|v| (0.0..=1.0).contains(v))
            {
                colour = Some([r as f32, g as f32, b as f32, 1.0]);
            }
        } else if kind.starts_with("adesk-truecolor") {
            // 最高一个字节说的是哪种颜色，0xC2 是直接写的红绿蓝。
            let v = said.iter().rev().find_map(|t| t.as_integer());
            if let Some(v) = v.filter(|v| (v >> 24) & 0xFF == 0xC2) {
                let part = |s: u32| ((v >> s) & 0xFF) as f32 / 255.0;
                colour = Some([part(16), part(8), part(0), 1.0]);
            }
        } else if kind.contains("name_attrib") {
            let word = said.iter().rev().find_map(|t| t.as_string());
            name = word.map(|w| w.trim().to_owned()).filter(|w| !w.is_empty());
        }
        next = a.next();
    }
    (colour, name)
}

struct Reader<'a> {
    d: &'a SatDocument,
}

impl Reader<'_> {
    /// 收下一个实体的面和单独的线，返回有几个面读不懂。
    fn body(&self, b: &SatBody, out: &mut Shape) -> usize {
        let d = self.d;
        let mut missed = 0;
        let mut seen = HashSet::new();
        let mut lump = b.lump();
        while let Some(l) = d
            .resolve(lump)
            .filter(|r| r.is_a("lump") && seen.insert(r.index))
        {
            let l = acadrust::entities::acis::SatLump::from_record(l).expect("a lump");
            let mut shell = l.shell();
            while let Some(s) = d
                .resolve(shell)
                .filter(|r| r.is_a("shell") && seen.insert(r.index))
            {
                let s = SatShell::from_record(s).expect("a shell");
                missed += self.faces(s.face(), &mut seen, out);
                self.wires(s.wire(), &mut seen, out);
                // 面多的外壳再分成小块，一块里还能有小块。
                let mut parts = vec![s.subshell()];
                while let Some(at) = parts.pop() {
                    let Some(r) = d
                        .resolve(at)
                        .filter(|r| r.is_a("subshell") && seen.insert(r.index))
                    else {
                        continue;
                    };
                    for to in r.pointers() {
                        match d.resolve(to) {
                            Some(r) if r.is_a("subshell") => parts.push(to),
                            Some(r) if r.is_a("face") => missed += self.faces(to, &mut seen, out),
                            Some(r) if r.is_a("wire") => self.wires(to, &mut seen, out),
                            _ => {}
                        }
                    }
                }
                shell = s.next_shell();
            }
            lump = l.next_lump();
        }
        self.wires(b.wire_body(), &mut seen, out);
        missed
    }

    fn faces(&self, first: SatPointer, seen: &mut HashSet<i32>, out: &mut Shape) -> usize {
        let (mut next, mut missed) = (first, 0);
        while let Some(r) = self.d.resolve(next).filter(|r| seen.insert(r.index)) {
            let Some(f) = SatFace::from_record(r) else {
                break;
            };
            match self.face(&f) {
                Some(face) => out.faces.push((face, traits(self.d, f.attribute()).0)),
                None => missed += 1,
            }
            next = f.next_face();
        }
        missed
    }

    fn face(&self, f: &SatFace) -> Option<Face> {
        let d = self.d;
        let mut loops = Vec::new();
        let mut next = f.first_loop();
        for _ in 0..MOST {
            let Some(l) = d.resolve(next).and_then(SatLoop::from_record) else {
                break;
            };
            let ring = self.ring(l.first_coedge())?;
            // 缩成一点的一圈（球的一极）不算边界。
            if ring.len() > 1 {
                loops.push(ring);
            }
            next = l.next_loop();
        }
        let (surface, inside) = surface(d, d.resolve(f.surface())?, &loops)?;
        Some(Face {
            surface: Arc::new(surface),
            loops,
            flip: inside != matches!(f.sense(), Sense::Reversed),
        })
    }

    /// 一圈边界的点，头一个不重复。
    fn ring(&self, first: SatPointer) -> Option<Vec<P>> {
        let mut out: Vec<P> = Vec::new();
        let mut next = first;
        for _ in 0..MOST {
            let c = SatCoedge::from_record(self.d.resolve(next)?)?;
            let e = SatEdge::from_record(self.d.resolve(c.edge())?)?;
            // 没有曲线的棱缩成了一点。
            if self.d.resolve(e.curve()).is_some() {
                let mut l = edge(self.d, &e)?;
                if matches!(c.sense(), Sense::Reversed) {
                    l.reverse();
                }
                out.extend_from_slice(&l[usize::from(!out.is_empty()).min(l.len())..]);
            }
            next = c.next();
            if next == first || next.is_null() {
                break;
            }
        }
        let size = specular_mesh::curved::extent(out.iter()).max(1e-300);
        if out.len() > 1 && dist(out[0], out[out.len() - 1]) < size * 1e-4 {
            out.pop();
        }
        out.dedup();
        Some(out)
    }

    /// 不围着面的线。
    fn wires(&self, first: SatPointer, seen: &mut HashSet<i32>, out: &mut Shape) {
        let mut next = first;
        while let Some(w) = self
            .d
            .resolve(next)
            .filter(|r| r.is_a("wire") && seen.insert(r.index))
        {
            let to = w.pointers();
            let mut left: Vec<SatPointer> = to.clone();
            while let Some(c) = left.pop() {
                let Some(r) = self.d.resolve(c) else { continue };
                let Some(c) = SatCoedge::from_record(r).filter(|_| seen.insert(r.index)) else {
                    continue;
                };
                let e = self.d.resolve(c.edge()).and_then(SatEdge::from_record);
                if let Some(l) = e.and_then(|e| edge(self.d, &e)).filter(|l| l.len() > 1) {
                    out.lines.push((l, None));
                }
                left.extend([c.next(), c.prev()]);
            }
            let more = |p: &&SatPointer| self.d.resolve(**p).is_some_and(|r| r.is_a("wire"));
            next = to.iter().find(more).copied().unwrap_or(SatPointer::NULL);
        }
    }
}

/// 一个面所在的曲面；`true`：它的法线和我们的相反。
fn surface(d: &SatDocument, r: &SatRecord, loops: &[Vec<P>]) -> Option<(Surface, bool)> {
    if let Some(s) = SatPlaneSurface::from_record(r) {
        let f = Frame::new(p(s.root_point()), p(s.normal()), Some(p(s.u_direction())))?;
        return Some((Surface::Plane(f), false));
    }
    if let Some(s) = SatConeSurface::from_record(r) {
        let (o, axis, long) = (p(s.center()), p(s.axis()), p(s.major_axis()));
        let f = Frame::new(o, axis, Some(long))?;
        let (a, ratio) = (dist(long, [0.0; 3]), s.ratio());
        let (sin, cos) = (s.sin_half_angle(), s.cos_half_angle());
        // 余弦是负的：材料在外面，这是个孔。
        let inside = cos < 0.0;
        let grow = if sin.abs() < 1e-12 { 0.0 } else { sin / cos };
        if (ratio - 1.0).abs() < 1e-9 {
            let s = if grow == 0.0 {
                Surface::Cylinder(f, a)
            } else {
                Surface::Cone(f, a, grow)
            };
            return Some((s, inside));
        }
        if grow == 0.0 {
            let c = Curve::Round { f, a, b: a * ratio };
            return Some((Surface::Pull(c, f.z), inside));
        }
        // 椭圆的锥：高低两圈用直线连起来，写成有理样条。
        let heights = loops.iter().flatten().map(|q| dot(sub(*q, f.o), f.z));
        let (lo, hi) = heights.fold((f64::MAX, f64::MIN), |(a, b), h| (a.min(h), b.max(h)));
        let k = std::f64::consts::FRAC_1_SQRT_2;
        let turn = [
            (1.0, 0.0, 1.0),
            (1.0, 1.0, k),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, k),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, k),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, k),
            (1.0, 0.0, 1.0),
        ];
        let (mut at, mut w) = (Vec::new(), Vec::new());
        for (x, y, k) in turn {
            for h in [lo, hi] {
                let long = a + h * grow;
                at.push(f.at(long * x, long * ratio * y, h));
                w.push(k);
            }
        }
        let quarters = [0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0];
        let knots = [quarters.to_vec(), vec![lo, lo, hi, hi]];
        let s = Sheet::new([2, 1], knots, [9, 2], &at, Some(&w)).filter(|_| hi > lo)?;
        return Some((Surface::Sheet(s), inside));
    }
    if let Some(s) = SatSphereSurface::from_record(r) {
        let f = Frame::new(p(s.center()), p(s.pole()), Some(p(s.u_direction())))?;
        return Some((Surface::Sphere(f, s.radius().abs()), s.radius() < 0.0));
    }
    if let Some(s) = SatTorusSurface::from_record(r) {
        let f = Frame::new(p(s.center()), p(s.normal()), Some(p(s.u_direction())))?;
        let (a, b) = (s.major_radius(), s.minor_radius());
        return Some((Surface::Torus(f, a, b.abs()), b < 0.0));
    }
    let s = SatSplineSurface::from_record(r)?;
    let back = matches!(s.sense(), Sense::Reversed);
    if let Some(net) = s.bspline(d) {
        return Some((Surface::Sheet(fitting(&net, loops)?), back));
    }
    if let Some(((degree, knots, poles), o, axis)) = s.revolution_in(d) {
        let (s, turned) = Surface::spin(Curve::Spline(spline(degree, knots, &poles)?), o, axis)?;
        return Some((s, back != turned));
    }
    let (net, by) = s.offset_in(d)?;
    Some((
        Surface::Offset(Box::new(Surface::Sheet(sheet(&net)?)), by),
        back,
    ))
}

/// 带权的控制点分成点和权。
fn split(poles: &[[f64; 4]]) -> (Vec<P>, Vec<f64>) {
    let at = |p: &[f64; 4]| [p[0] / p[3], p[1] / p[3], p[2] / p[3]];
    (
        poles.iter().map(at).collect(),
        poles.iter().map(|p| p[3]).collect(),
    )
}

fn spline(degree: usize, knots: Vec<f64>, poles: &[[f64; 4]]) -> Option<Spline> {
    let (at, w) = split(poles);
    Spline::new(degree, knots, &at, Some(&w))
}

fn sheet(s: &acadrust::entities::acis::SatBSplineSurface) -> Option<Sheet> {
    let (nu, nv) = (s.control_count_u, s.control_count_v);
    if s.control_points.len() != nu.checked_mul(nv)? {
        return None;
    }
    // 文件里先沿 u 排，我们先沿 v。
    let turned: Vec<[f64; 4]> = (0..nu)
        .flat_map(|u| (0..nv).map(move |v| s.control_points[v * nu + u]))
        .collect();
    let (at, w) = split(&turned);
    Sheet::new(
        [s.degree_u, s.degree_v],
        [s.u_knots.clone(), s.v_knots.clone()],
        [nu, nv],
        &at,
        Some(&w),
    )
}

/// 边界一定在曲面上；离得远的是读错了，不能当真的画出来。
fn fitting(net: &acadrust::entities::acis::SatBSplineSurface, loops: &[Vec<P>]) -> Option<Sheet> {
    let s = Surface::Sheet(sheet(net)?);
    let size = specular_mesh::curved::extent(loops.iter().flatten());
    let off = loops
        .iter()
        .flat_map(|l| l.iter().step_by((l.len() / 4).max(1)));
    let far = off
        .map(|q| {
            let [u, v] = s.find(*q, None);
            dist(s.at(u, v), *q)
        })
        .fold(0.0, f64::max);
    match s {
        Surface::Sheet(s) if far <= size * 0.02 => Some(s),
        _ => None,
    }
}

fn vertex(d: &SatDocument, at: SatPointer) -> Option<P> {
    let v = SatVertex::from_record(d.resolve(at)?)?.point();
    Some(p(SatPoint::from_record(d.resolve(v)?)?.position()))
}

/// 图纸是从上往下看的，画出实体的棱线就够认了。
pub fn edges(d: &SatDocument) -> Vec<Vec<P>> {
    let place = d.records.iter().find_map(place);
    let all = d
        .records
        .iter()
        .filter_map(SatEdge::from_record)
        .filter_map(|e| edge(d, &e));
    all.map(|l| {
        if let Some(m) = &place {
            l.into_iter().map(|p| m.at(p)).collect()
        } else {
            l
        }
    })
    .collect()
}

/// 一条棱上的点，从起点到终点。
fn edge(d: &SatDocument, e: &SatEdge) -> Option<Vec<P>> {
    let (a, b) = (vertex(d, e.start_vertex()), vertex(d, e.end_vertex()));
    // 缩成一点的棱（球的两极）没有曲线。
    let r = d.resolve(e.curve())?;
    let forward = !matches!(e.sense(), Sense::Reversed);
    if let Some(c) = SatEllipseCurve::from_record(r) {
        let x = p(c.major_axis());
        let long = dist(x, [0.0; 3]);
        let f = Frame::new(p(c.center()), p(c.normal()), Some(x))?;
        let c = Curve::Round {
            f,
            a: long,
            b: long * c.ratio(),
        };
        return Some(c.edge(a?, b?, forward, long * FINE, TURN, 1));
    }
    if let Some(i) = SatIntCurve::from_record(r) {
        let (degree, knots, poles) = i.bspline_in(d)?;
        let c = Curve::Spline(spline(degree, knots, &poles)?);
        let (a, b) = (a?, b?);
        let size = c.size();
        let along = forward != matches!(i.sense(), Sense::Reversed);
        if dist(a, b) < size * 1e-9 {
            let mut l = c.whole()?;
            if !along {
                l.reverse();
            }
            return Some(l);
        }
        // 绕一圈的曲线两头都走得到，得听它说的方向；别的看两头的点在哪儿就知道。
        let along = if c.period().is_some() {
            along
        } else {
            c.find(a) < c.find(b)
        };
        return Some(c.edge(a, b, along, size * FINE, TURN, 1));
    }
    SatStraightCurve::from_record(r)?;
    Some(vec![a?, b?]).filter(|l| l[0] != l[1])
}
