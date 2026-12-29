//! OpenCASCADE 的形状文件（.brep、.brp），FreeCAD 也用它存形状。照公开的“BRep Format”写。
//!
//! 先是一张张表（位置、曲线、曲面、三角形），再是形状：每个只写它由哪几个组成，用编号
//! 指过去；编号是倒着数的。有文字和二进制两种，内容一样，只是数的写法不同：见 [`Feed`]。

use std::collections::HashMap;
use std::sync::Arc;

use specular_mesh::curved::mesh::Patch;

use super::geom::{Curve, Frame, P, Place, Sheet, Spline, Surface, cross, dist, dot, mul, unit};
use super::{Face, Model, Shape, Use};

/// 形状一层套一层，最多多深。
const DEEPEST: u32 = 60;

const MARK: &[u8] = b"CASCADE Topology V";

pub fn sniff(b: &[u8]) -> bool {
    memchr::memmem::find(&b[..b.len().min(4096)], MARK).is_some()
}

pub fn read(b: &[u8]) -> Option<Model> {
    let at = memchr::memmem::find(b, MARK)?;
    let version = b.get(at + MARK.len())?.checked_sub(b'0')?;
    let from = at + memchr::memchr(b'\n', &b[at..])? + 1;
    let t = if b[..at].ends_with(b"Open ") {
        Feed::Raw { b, at: from }
    } else {
        Feed::Text(
            std::str::from_utf8(&b[from..])
                .ok()?
                .split_ascii_whitespace(),
        )
    };
    let mut r = Reader {
        t,
        version,
        o: Tables::default(),
    };
    r.all()?;
    let roots: Vec<Sub> = r.subs(true);
    let mut m = Maker {
        t: &r.o,
        lines: HashMap::new(),
        made: HashMap::new(),
        out: Model {
            system: Some("OpenCASCADE".into()),
            ..Model::default()
        },
    };
    for s in roots {
        m.node(s, &Place::SAME, false, 0);
    }
    Some(m.out)
}

/// 指着另一个形状：第几个、放在哪里、反不反过来。
#[derive(Clone, Copy, Debug)]
struct Sub {
    to: usize,
    place: usize,
    back: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Vertex,
    Edge,
    Wire,
    Face,
    /// 壳和实体：当成一个零件。
    Body,
    Group,
}

#[derive(Debug)]
struct Topo {
    kind: Kind,
    subs: Vec<Sub>,
    /// 顶点在哪里。
    at: P,
    /// 边：曲线、位置、从哪到哪；两头缩成一点的没有。
    curve: Option<(usize, usize, f64, f64)>,
    /// 边在曲面上的样子：平面曲线、曲面、位置、从哪到哪。
    flat: Option<(usize, usize, usize, f64, f64)>,
    /// 边或面的三角形：第几份、位置。
    ready: Option<(usize, usize)>,
    /// 面：哪个曲面、位置。
    surface: Option<(usize, usize)>,
    /// 缩成一点的边。
    point: bool,
}

/// 曲线，和它的参数换成这里的要乘多少。
#[derive(Debug)]
struct Line {
    c: Curve,
    k: f64,
}

/// 曲面；`flip`：天然的朝向和这里的相反；`left`：左手的坐标。
struct Skin {
    s: Surface,
    flip: bool,
    left: bool,
}

#[derive(Default)]
struct Tables {
    places: Vec<Place>,
    flats: Vec<Option<Line>>,
    curves: Vec<Option<Line>>,
    /// 曲面读两遍太费事：放到每个地方时挪的是这一份。
    skins: Vec<Option<Skin>>,
    ready: Vec<Patch>,
    topo: Vec<Topo>,
}

/// 一个个数从哪里来：文字里是空白隔开的，二进制的各有各的长度，表名还是文字。
enum Feed<'a> {
    Text(std::str::SplitAsciiWhitespace<'a>),
    Raw { b: &'a [u8], at: usize },
}

impl<'a> Feed<'a> {
    fn is_raw(&self) -> bool {
        matches!(self, Feed::Raw { .. })
    }

    /// 二进制的几个字节；文字的不会走到这里。
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let Feed::Raw { b, at } = self else {
            return None;
        };
        let v = b.get(*at..*at + N)?.try_into().ok()?;
        *at += N;
        Some(v)
    }

    fn word(&mut self) -> Option<&'a str> {
        match self {
            Feed::Text(t) => t.next(),
            Feed::Raw { b, at } => {
                while b.get(*at)?.is_ascii_whitespace() {
                    *at += 1;
                }
                let own = &b[*at..];
                let n = own.iter().position(u8::is_ascii_whitespace)?;
                *at += n;
                std::str::from_utf8(&own[..n]).ok()
            }
        }
    }

    fn num(&mut self) -> Option<f64> {
        match self {
            Feed::Text(t) => t.next()?.parse().ok(),
            Feed::Raw { .. } => self.bytes().map(f64::from_le_bytes),
        }
    }

    fn signed(&mut self) -> Option<i64> {
        match self {
            Feed::Text(t) => t.next()?.parse().ok(),
            Feed::Raw { .. } => self.bytes().map(|b| i64::from(i32::from_le_bytes(b))),
        }
    }

    /// 编号和个数。
    fn int(&mut self) -> Option<usize> {
        let v = self.signed()?;
        (0..1_000_000_000).contains(&v).then_some(v as usize)
    }

    /// 次数：二进制里占两个字节。
    fn degree(&mut self) -> Option<usize> {
        let v = match self {
            Feed::Text(_) => return self.int().filter(|n| *n < 64),
            Feed::Raw { .. } => self.bytes().map(u16::from_le_bytes)?,
        };
        (v < 64).then_some(usize::from(v))
    }

    /// 哪一种、是不是：二进制里占一个字节。
    fn code(&mut self) -> Option<usize> {
        match self {
            Feed::Text(_) => self.int(),
            Feed::Raw { .. } => self.bytes().map(|[b]| usize::from(b)),
        }
    }

    fn yes(&mut self) -> Option<bool> {
        self.code().map(|v| v != 0)
    }
}

struct Reader<'a> {
    t: Feed<'a>,
    version: u8,
    o: Tables,
}

pub fn inverse(p: &Place) -> Option<Place> {
    let [a, b, c] = p.m;
    let d = dot(cross(a, b), c);
    if d.abs() < 1e-300 {
        return None;
    }
    // 三行就是另外两列的叉积。
    let (x, y, z) = (cross(b, c), cross(c, a), cross(a, b));
    let m = [0, 1, 2].map(|i| [x[i] / d, y[i] / d, z[i] / d]);
    let back = Place { m, t: [0.0; 3] };
    let t = mul(back.turn(p.t), -1.0);
    Some(Place { m, t })
}

/// 结点和重数铺开；首尾相接的，前后各接上一段。`None`：数目不对。
fn spread(p: usize, knots: &[(f64, usize)], n: usize, round: bool) -> Option<(Vec<f64>, usize)> {
    let mut flat: Vec<f64> = Vec::new();
    for (k, m) in knots {
        flat.extend(std::iter::repeat_n(*k, *m));
    }
    if !round {
        return (flat.len() == n + p + 1).then_some((flat, n));
    }
    let (first, last) = (knots.first()?, knots.last()?);
    let turn = last.0 - first.0;
    let one = flat.len().checked_sub(last.1)?;
    if one != n || first.1 > p || turn <= 0.0 {
        return None;
    }
    let more = p + 1 - first.1;
    let at = |i: isize| {
        let n = one as isize;
        flat[i.rem_euclid(n) as usize] + turn * i.div_euclid(n) as f64
    };
    let total = (n + 2 * p + 2 - first.1) as isize;
    let all = (0..total).map(|i| at(i - more as isize)).collect();
    Some((all, n + more))
}

/// 贝塞尔曲线的结点。
fn plain(p: usize) -> Vec<f64> {
    let mut k = vec![0.0; p + 1];
    k.extend(vec![1.0; p + 1]);
    k
}

impl Reader<'_> {
    fn num(&mut self) -> Option<f64> {
        self.t.num()
    }

    fn int(&mut self) -> Option<usize> {
        self.t.int()
    }

    fn point(&mut self) -> Option<P> {
        Some([self.num()?, self.num()?, self.num()?])
    }

    /// 平面上的点。
    fn dot(&mut self) -> Option<P> {
        Some([self.num()?, self.num()?, 0.0])
    }

    /// 走到写着 `name` 的地方，后面是有几个。
    fn table(&mut self, name: &str) -> Option<usize> {
        while self.t.word()? != name {}
        let n = self.t.word()?.parse().ok()?;
        if let Feed::Raw { at, .. } = &mut self.t {
            // 表名那一行的换行。
            *at += 1;
        }
        Some(n)
    }

    fn all(&mut self) -> Option<()> {
        for _ in 0..self.table("Locations")? {
            let p = self.place()?;
            self.o.places.push(p);
        }
        for _ in 0..self.table("Curve2ds")? {
            let c = self.curve(true, 0)?;
            self.o.flats.push(c);
        }
        for _ in 0..self.table("Curves")? {
            let c = self.curve(false, 0)?;
            self.o.curves.push(c);
        }
        // 折线用不着：曲线自己分得更细。
        for _ in 0..self.table("Polygon3D")? {
            let (n, more) = (self.int()?, self.t.yes()?);
            let more = if more { n } else { 0 };
            for _ in 0..=3 * n + more {
                self.num()?;
            }
        }
        for _ in 0..self.table("PolygonOnTriangulations")? {
            let n = self.int()?;
            for _ in 0..n {
                self.int()?;
            }
            // 误差、有没有参数；文字的前面还有一个 `p`。
            if !self.t.is_raw() {
                self.t.word()?;
            }
            self.num()?;
            for _ in 0..if self.t.yes()? { n } else { 0 } {
                self.num()?;
            }
        }
        for _ in 0..self.table("Surfaces")? {
            let s = self.skin(0)?;
            self.o.skins.push(s);
        }
        for _ in 0..self.table("Triangulations")? {
            let p = self.triangles()?;
            self.o.ready.push(p);
        }
        for _ in 0..self.table("TShapes")? {
            let t = self.topo()?;
            self.o.topo.push(t);
        }
        Some(())
    }

    fn place(&mut self) -> Option<Place> {
        if self.t.code()? == 1 {
            let mut v = [0.0; 12];
            for v in &mut v {
                *v = self.num()?;
            }
            return Some(Place {
                m: [0, 1, 2].map(|c| [v[c], v[4 + c], v[8 + c]]),
                t: [v[3], v[7], v[11]],
            });
        }
        // 几个乘在一起的：先写的先用。
        let mut all = Place::SAME;
        loop {
            let i = self.int()?;
            if i == 0 {
                return Some(all);
            }
            let n = self.t.signed()?;
            let own = *self.o.places.get(i - 1)?;
            let own = if n < 0 { inverse(&own)? } else { own };
            for _ in 0..n.unsigned_abs().min(10_000) {
                all = own.after(&all);
            }
        }
    }

    /// 外面的 `None` 是读不下去了，里面的是这一条理不顺。
    fn curve(&mut self, flat: bool, depth: u32) -> Option<Option<Line>> {
        if depth > 8 {
            return None;
        }
        let point = |r: &mut Self| if flat { r.dot() } else { r.point() };
        let kind = self.t.code()?;
        let c = match kind {
            1 => {
                let (o, d) = (point(self)?, point(self)?);
                Some(Curve::Line { o, d })
            }
            2..=5 => {
                let o = point(self)?;
                let z = if flat { None } else { Some(self.point()?) };
                let (x, y) = (point(self)?, point(self)?);
                let z = z.unwrap_or_else(|| cross(x, y));
                let a = self.num()?;
                let b = if matches!(kind, 3 | 5) {
                    self.num()?
                } else {
                    a
                };
                let f = unit(z).zip(unit(x)).zip(unit(y));
                let f = f.map(|((z, x), y)| Frame { o, x, y, z });
                return Some(f.map(|f| match kind {
                    // 抛物线的参数差一个焦距的倍数。
                    4 => Line {
                        c: Curve::Parabola { f, a },
                        k: 0.5 / a,
                    },
                    5 => Line {
                        c: Curve::Hyperbola { f, a, b },
                        k: 1.0,
                    },
                    _ => Line {
                        c: Curve::Round { f, a, b },
                        k: 1.0,
                    },
                }));
            }
            6 => {
                let rational = self.t.yes()?;
                let p = self.t.degree()?;
                let (points, w) = self.poles(p + 1, rational, flat)?;
                Spline::new(p, plain(p), &points, w.as_deref()).map(Curve::Spline)
            }
            7 => {
                let (rational, round) = (self.t.yes()?, self.t.yes()?);
                let (p, n, k) = (self.t.degree()?, self.int()?, self.int()?);
                let (points, w) = self.poles(n, rational, flat)?;
                let knots = self.knots(k)?;
                spread(p, &knots, n, round).and_then(|(k, total)| {
                    let wrap = |i: usize| i % n;
                    let points: Vec<P> = (0..total).map(|i| points[wrap(i)]).collect();
                    let w = w.map(|w| (0..total).map(|i| w[wrap(i)]).collect::<Vec<_>>());
                    Spline::new(p, k, &points, w.as_deref()).map(Curve::Spline)
                })
            }
            8 => {
                self.num()?;
                self.num()?;
                return self.curve(flat, depth + 1);
            }
            9 => {
                self.num()?;
                if !flat {
                    self.point()?;
                }
                self.curve(flat, depth + 1)?;
                None
            }
            _ => return None,
        };
        Some(c.map(|c| Line { c, k: 1.0 }))
    }

    #[allow(clippy::type_complexity)]
    fn poles(&mut self, n: usize, heavy: bool, flat: bool) -> Option<(Vec<P>, Option<Vec<f64>>)> {
        let (mut at, mut w) = (Vec::new(), Vec::new());
        for _ in 0..n {
            at.push(if flat { self.dot()? } else { self.point()? });
            if heavy {
                w.push(self.num()?);
            }
        }
        Some((at, heavy.then_some(w)))
    }

    fn knots(&mut self, n: usize) -> Option<Vec<(f64, usize)>> {
        let mut out = Vec::new();
        for _ in 0..n {
            out.push((self.num()?, self.int()?));
        }
        Some(out)
    }

    fn skin(&mut self, depth: u32) -> Option<Option<Skin>> {
        if depth > 8 {
            return None;
        }
        let kind = self.t.code()?;
        let made = |s: Option<Surface>| {
            s.map(|s| Skin {
                s,
                flip: false,
                left: false,
            })
        };
        Some(match kind {
            1..=5 => {
                let (o, z) = (self.point()?, self.point()?);
                let (x, y) = (self.point()?, self.point()?);
                let r = if kind > 1 { self.num()? } else { 0.0 };
                let b = if matches!(kind, 3 | 5) {
                    self.num()?
                } else {
                    0.0
                };
                let f = Frame::new(o, z, Some(x));
                let left = dot(cross(x, y), z) < 0.0;
                f.map(|f| Skin {
                    s: match kind {
                        1 => Surface::Plane(f),
                        2 => Surface::Cylinder(f, r),
                        3 => Surface::Cone(f, r, b.tan()),
                        4 => Surface::Sphere(f, r),
                        _ => Surface::Torus(f, r, b),
                    },
                    // 左手的坐标，天然的朝向也反过来。
                    flip: left,
                    left,
                })
            }
            6 => {
                let d = self.point()?;
                let c = self.curve(false, 0)?;
                made(c.and_then(|c| Surface::pull(c.c, d)))
            }
            7 => {
                let (o, d) = (self.point()?, self.point()?);
                let c = self.curve(false, 0)?;
                let s = c.and_then(|c| Surface::spin(c.c, o, d));
                s.map(|(s, flip)| Skin {
                    s,
                    flip,
                    left: false,
                })
            }
            8 | 9 => {
                let heavy = [self.t.yes()?, self.t.yes()?];
                let round = if kind == 9 {
                    [self.t.yes()?, self.t.yes()?]
                } else {
                    [false; 2]
                };
                let p = [self.t.degree()?, self.t.degree()?];
                let (n, k) = if kind == 9 {
                    let n = [self.int()?, self.int()?];
                    (n, [self.int()?, self.int()?])
                } else {
                    ([p[0] + 1, p[1] + 1], [0; 2])
                };
                let heavy = heavy[0] || heavy[1];
                let count = n[0].checked_mul(n[1]).filter(|n| *n < 1 << 26)?;
                let (points, w) = self.poles(count, heavy, false)?;
                let made_of = |a: usize, k: &[(f64, usize)]| {
                    if kind == 8 {
                        return Some((plain(p[a]), n[a]));
                    }
                    spread(p[a], k, n[a], round[a])
                };
                let (ku, kv) = (self.knots(k[0])?, self.knots(k[1])?);
                let both = made_of(0, &ku).zip(made_of(1, &kv));
                made(both.and_then(|((ku, nu), (kv, nv))| {
                    let at = |i: usize| i / nv % n[0] * n[1] + i % nv % n[1];
                    let all: Vec<P> = (0..nu * nv).map(|i| points[at(i)]).collect();
                    let w = w.map(|w| (0..nu * nv).map(|i| w[at(i)]).collect::<Vec<_>>());
                    Sheet::new(p, [ku, kv], [nu, nv], &all, w.as_deref()).map(Surface::Sheet)
                }))
            }
            10 => {
                for _ in 0..4 {
                    self.num()?;
                }
                self.skin(depth + 1)?
            }
            11 => {
                let d = self.num()?;
                self.skin(depth + 1)?.map(|s| Skin {
                    s: Surface::Offset(Box::new(s.s), if s.flip { -d } else { d }),
                    ..s
                })
            }
            _ => return None,
        })
    }

    fn triangles(&mut self) -> Option<Patch> {
        let (n, t, uv) = (self.int()?, self.int()?, self.t.yes()?);
        let first = if self.t.is_raw() { 4 } else { 3 };
        let normals = self.version >= first && self.t.yes()?;
        self.num()?;
        let mut p = Patch::default();
        for _ in 0..n {
            p.at.push(self.point()?);
        }
        for _ in 0..if uv { 2 * n } else { 0 } {
            self.num()?;
        }
        for _ in 0..t {
            let mut one = [0; 3];
            for v in &mut one {
                *v = self.int()?.checked_sub(1).filter(|v| *v < n)? as u32;
            }
            p.tri.push(one);
        }
        for _ in 0..if normals { n } else { 0 } {
            p.normal.push(if self.t.is_raw() {
                let mut one = || self.t.bytes().map(|b| f64::from(f32::from_le_bytes(b)));
                [one()?, one()?, one()?]
            } else {
                self.point()?
            });
        }
        if p.normal.is_empty() {
            p.normal = smooth(&p.at, &p.tri);
        }
        Some(p)
    }

    fn topo(&mut self) -> Option<Topo> {
        let raw = self.t.is_raw();
        let kind = if raw {
            match self.t.code()? {
                0 => Kind::Group,
                1..=3 => Kind::Body,
                4 => Kind::Face,
                5 => Kind::Wire,
                6 => Kind::Edge,
                7 => Kind::Vertex,
                _ => return None,
            }
        } else {
            match self.t.word()? {
                "Ve" => Kind::Vertex,
                "Ed" => Kind::Edge,
                "Wi" => Kind::Wire,
                "Fa" => Kind::Face,
                "Sh" | "So" | "CS" => Kind::Body,
                "Co" => Kind::Group,
                _ => return None,
            }
        };
        let mut t = Topo {
            kind,
            subs: Vec::new(),
            at: [0.0; 3],
            curve: None,
            flat: None,
            ready: None,
            surface: None,
            point: false,
        };
        match kind {
            Kind::Vertex => {
                self.num()?;
                t.at = self.point()?;
                // 在哪几条线、哪几个面上：点已经有了，用不着。
                loop {
                    if !raw {
                        self.num()?;
                    }
                    let kind = self.t.code()?;
                    if kind == 0 {
                        break;
                    }
                    if raw {
                        self.num()?;
                    }
                    if kind == 3 {
                        self.num()?;
                    }
                    for _ in 0..if kind == 2 { 3 } else { 2 } {
                        self.int()?;
                    }
                }
            }
            Kind::Edge => self.edge(&mut t)?,
            Kind::Face => {
                self.t.code()?;
                self.num()?;
                let (s, l) = (self.int()?, self.int()?);
                t.surface = (s > 0).then_some((s, l));
                // 后面可能写着用哪一份三角形；文字的不写，就直接是下面的七个开关。
                let next = if raw {
                    self.t.code()? == 2
                } else {
                    let Feed::Text(t) = &self.t else { return None };
                    let more = t.clone().next()? == "2";
                    if more {
                        self.t.word()?;
                    }
                    more
                };
                if next {
                    t.ready = Some((self.int()?, 0));
                }
            }
            _ => {}
        }
        // 七个开关：文字的连着写成一个词。
        if raw {
            self.t.bytes::<7>()?;
        } else {
            self.t.word()?;
        }
        t.subs = self.subs(false);
        Some(t)
    }

    fn edge(&mut self, t: &mut Topo) -> Option<()> {
        let raw = self.t.is_raw();
        self.num()?;
        self.t.yes()?;
        self.t.yes()?;
        t.point = self.t.yes()?;
        loop {
            match self.t.code()? {
                0 => return Some(()),
                1 => {
                    let (c, l) = (self.int()?, self.int()?);
                    let (a, b) = (self.num()?, self.num()?);
                    if c > 0 {
                        t.curve = Some((c, l, a, b));
                    }
                }
                k @ (2 | 3) => {
                    let c = self.int()?;
                    // 第二条曲线，和两边接得多顺滑：文字的常常连着写（`2CN`）。
                    if k == 3 && raw {
                        self.int()?;
                        self.t.code()?;
                    } else if k == 3 {
                        let own = self.t.word()?;
                        if own.bytes().all(|c| c.is_ascii_digit()) {
                            self.t.word()?;
                        }
                    }
                    let (s, l) = (self.int()?, self.int()?);
                    let (a, b) = (self.num()?, self.num()?);
                    // 两头在平面上的位置。
                    if self.version == 2 || raw && self.version == 3 {
                        for _ in 0..4 {
                            self.num()?;
                        }
                    }
                    t.flat = Some((c, s, l, a, b));
                }
                4 => {
                    if raw {
                        self.t.code()?;
                    } else {
                        self.t.word()?;
                    }
                    for _ in 0..4 {
                        self.int()?;
                    }
                }
                5 => {
                    self.int()?;
                    self.int()?;
                }
                k @ (6 | 7) => {
                    for _ in 0..if k == 7 { 4 } else { 3 } {
                        self.int()?;
                    }
                }
                _ => return None,
            }
        }
    }

    /// `+5 0 -4 0 *`：由哪几个组成。最外面的那个后面没有星号。
    fn subs(&mut self, one: bool) -> Vec<Sub> {
        let mut out = Vec::new();
        let count = self.o.topo.len();
        loop {
            let next = if self.t.is_raw() {
                let sign = self.t.code().filter(|c| *c < 4);
                sign.and_then(|s| Some((s, self.int()?)))
            } else {
                let w = self.t.word();
                w.and_then(|w| {
                    let sign = "+-ie".find(w.get(..1)?)?;
                    Some((sign, w[1..].parse().ok()?))
                })
            };
            let Some((sign, to)) = next else { break };
            let place = self.int().unwrap_or(0);
            // 在里面的和在外面的，不是边界。
            if sign < 2 && to > 0 {
                out.push(Sub {
                    to,
                    place,
                    back: sign == 1,
                });
            }
            if one {
                break;
            }
        }
        // 编号是从最后一个往前数的，读完才知道一共几个。
        if one {
            out.retain(|s| s.to <= count);
        }
        out
    }
}

/// 没有写法线的三角形：每个点取周围几个面的平均。
pub fn smooth(at: &[P], tri: &[[u32; 3]]) -> Vec<P> {
    let mut out = vec![[0.0; 3]; at.len()];
    for t in tri {
        let [a, b, c] = t.map(|i| at[i as usize]);
        let n = cross(super::geom::sub(b, a), super::geom::sub(c, a));
        for i in t {
            let o = &mut out[*i as usize];
            *o = super::geom::add(*o, n);
        }
    }
    let unit = |n: P| unit(n).unwrap_or([0.0, 0.0, 1.0]);
    out.into_iter().map(unit).collect()
}

struct Maker<'a> {
    t: &'a Tables,
    /// 每条边分好的点：两边的面用同一份。
    lines: HashMap<usize, Option<Arc<Vec<P>>>>,
    /// 哪个形状、反不反 → 已经做好的第几个。
    made: HashMap<(usize, bool), usize>,
    out: Model,
}

impl Maker<'_> {
    fn topo(&self, i: usize) -> Option<&Topo> {
        self.t.topo.get(self.t.topo.len().checked_sub(i)?)
    }

    fn place(&self, i: usize) -> Place {
        let p = i.checked_sub(1).and_then(|i| self.t.places.get(i));
        p.copied().unwrap_or(Place::SAME)
    }

    fn node(&mut self, s: Sub, up: &Place, back: bool, depth: u32) {
        let Some(t) = self.topo(s.to).filter(|_| depth < DEEPEST) else {
            return;
        };
        let place = up.after(&self.place(s.place));
        let back = back != s.back;
        if t.kind == Kind::Group {
            for k in t.subs.clone() {
                self.node(k, &place, back, depth + 1);
            }
            return;
        }
        let shape = match self.made.get(&(s.to, back)) {
            Some(i) => *i,
            None => {
                let mut shape = Shape::default();
                let own = Sub { place: 0, ..s };
                let turned = back != s.back;
                self.gather(own, &Place::SAME, turned, &mut shape, depth);
                self.out.shapes.push(shape);
                self.made.insert((s.to, back), self.out.shapes.len() - 1);
                self.out.shapes.len() - 1
            }
        };
        if self.out.shapes[shape].is_empty() {
            return;
        }
        self.out.uses.push(Use {
            shape,
            place,
            colour: None,
            name: None,
        });
    }

    /// 一个零件里的面和单独的边。
    fn gather(&mut self, s: Sub, up: &Place, back: bool, out: &mut Shape, depth: u32) {
        let Some(t) = self.topo(s.to).filter(|_| depth < DEEPEST) else {
            return;
        };
        let place = up.after(&self.place(s.place));
        let back = back != s.back;
        match t.kind {
            Kind::Vertex => {}
            Kind::Edge => {
                if let Some(l) = self.line(s.to) {
                    out.lines
                        .push((l.iter().map(|p| place.at(*p)).collect(), None));
                }
            }
            Kind::Face => self.face(s.to, &place, back, out),
            _ => {
                for k in t.subs.clone() {
                    self.gather(k, &place, back, out, depth + 1);
                }
            }
        }
    }

    fn face(&mut self, i: usize, place: &Place, back: bool, out: &mut Shape) {
        let Some(t) = self.topo(i) else { return };
        let Some((s, l)) = t.surface else {
            // 没有曲面的，只有现成的三角形。
            let ready = t.ready.and_then(|r| self.t.ready.get(r.0.checked_sub(1)?));
            match ready {
                Some(p) => {
                    let mut p = p.clone();
                    let turn = back != place.flips();
                    for q in &mut p.at {
                        *q = place.at(*q);
                    }
                    for n in &mut p.normal {
                        let v = place.turn_normal(*n);
                        *n = if back { mul(v, -1.0) } else { v };
                    }
                    for t in p.tri.iter_mut().filter(|_| turn) {
                        t.swap(1, 2);
                    }
                    out.ready.push((p, None));
                }
                None => self.out.missed += 1,
            }
            return;
        };
        let skin = s.checked_sub(1).and_then(|s| self.t.skins.get(s)?.as_ref());
        let there = place.after(&self.place(l));
        let made = skin.and_then(|s| Some((s.s.moved(&there)?, s.flip)));
        let wires = t.subs.clone();
        let mut loops = Vec::new();
        let mut whole = made.is_some();
        for w in wires {
            match self.ring(w, place, back) {
                Some(r) if r.len() > 1 => loops.push(r),
                Some(_) => {}
                None => whole = false,
            }
        }
        match made.filter(|_| whole) {
            Some((s, flip)) => out.faces.push((
                Face {
                    surface: Arc::new(s),
                    loops,
                    flip: flip != back,
                },
                None,
            )),
            None => self.out.missed += 1,
        }
    }

    /// 一圈边界。边不一定按次序写，照两头的点接起来。
    fn ring(&mut self, w: Sub, up: &Place, back: bool) -> Option<Vec<P>> {
        let t = self.topo(w.to)?;
        if t.kind != Kind::Wire {
            return Some(Vec::new());
        }
        let place = up.after(&self.place(w.place));
        let back = back != w.back;
        let mut left: Vec<Vec<P>> = Vec::new();
        for e in t.subs.clone() {
            if self.topo(e.to)?.point {
                continue;
            }
            let own = place.after(&self.place(e.place));
            let line = self.line(e.to)?;
            let mut l: Vec<P> = line.iter().map(|p| own.at(*p)).collect();
            if back != e.back {
                l.reverse();
            }
            left.push(l);
        }
        if back {
            left.reverse();
        }
        let size = specular_mesh::curved::extent(left.iter().flatten()).max(1e-300);
        if left.is_empty() {
            return Some(Vec::new());
        }
        let mut out = left.remove(0);
        while !left.is_empty() {
            let end = *out.last()?;
            // 自己绕一圈的先接上，不然就剩在外面了；一样近的，照写的次序。
            let far = |l: &Vec<P>| {
                let gap = dist(l[0], end);
                let round = dist(l[0], l[l.len() - 1]) < size * 1e-6;
                (gap, !round)
            };
            let near = |a: f64| if a < size * 1e-5 { 0.0 } else { a };
            let next = (0..left.len()).min_by(|a, b| {
                let (a, b) = (far(&left[*a]), far(&left[*b]));
                near(a.0).total_cmp(&near(b.0)).then(a.1.cmp(&b.1))
            })?;
            let l = left.remove(next);
            out.extend_from_slice(&l[1..]);
        }
        if out.len() > 1 && dist(out[0], out[out.len() - 1]) < size * 1e-4 {
            out.pop();
        }
        out.dedup();
        Some(out)
    }

    /// 一条边分成的点，照它自己的方向。
    fn line(&mut self, i: usize) -> Option<Arc<Vec<P>>> {
        if let Some(l) = self.lines.get(&i) {
            return l.clone();
        }
        let l = self.cut(i).filter(|l| l.len() > 1).map(Arc::new);
        self.lines.insert(i, l.clone());
        l
    }

    fn cut(&self, i: usize) -> Option<Vec<P>> {
        let t = self.topo(i)?;
        let mut points = match t.curve {
            Some((c, l, a, b)) => {
                let c = self.t.curves.get(c - 1)?.as_ref()?;
                let place = self.place(l);
                let (a, b) = (a * c.k, b * c.k);
                let size = match &c.c {
                    Curve::Round { a, b, .. } => a.max(*b),
                    c => dist(c.at(a), c.at(b)).max(dist(c.at(a), c.at(f64::midpoint(a, b)))),
                };
                let tol = size.max(1e-9) * super::FINE;
                let walk = c.c.walk(a, b, tol, super::TURN);
                walk.iter().map(|t| place.at(c.c.at(*t))).collect()
            }
            // 只写了在曲面上怎么走的。
            None => self.drawn(t)?,
        };
        // 两头用顶点，几条边接得上。
        let n = points.len();
        let size = specular_mesh::curved::extent(&points);
        for v in &t.subs {
            let Some(at) = self.topo(v.to).filter(|v| v.kind == Kind::Vertex) else {
                continue;
            };
            let at = self.place(v.place).at(at.at);
            let end = if v.back {
                &mut points[n - 1]
            } else {
                &mut points[0]
            };
            if dist(*end, at) < size * 1e-2 {
                *end = at;
            }
        }
        Some(points)
    }

    fn drawn(&self, t: &Topo) -> Option<Vec<P>> {
        let (c, s, l, a, b) = t.flat?;
        let c = self.t.flats.get(c.checked_sub(1)?)?.as_ref()?;
        let s = self.t.skins.get(s.checked_sub(1)?)?.as_ref()?;
        let place = self.place(l);
        let on = |t: f64| {
            let [mut u, mut v, _] = c.c.at(t * c.k);
            match &s.s {
                Surface::Plane(_) if s.left => v = -v,
                // 圆锥的第二个参数是沿着斜边量的。
                Surface::Cone(_, _, k) => v /= (1.0 + k * k).sqrt(),
                _ => {}
            }
            if s.left && !matches!(s.s, Surface::Plane(_)) {
                u = -u;
            }
            place.at(s.s.at(u, v))
        };
        let n = 48;
        let at = |i: i32| a + (b - a) * f64::from(i) / f64::from(n);
        Some((0..=n).map(|i| on(at(i))).collect())
    }
}
