//! IGES 里的零件。文件是一张张 80 列的卡片：目录两行一条，参数另外排着。

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::geom::{Bridge, Curve, Frame, P, Place, Sheet, Spline, Surface, dist, sub};
use super::mesh::Face;
use super::{Colour, FINE, Model, Shape, TURN, Use};

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Num(f64),
    Str(String),
    None,
}

/// 目录里的一条和它的参数。
#[derive(Debug)]
struct Entity {
    kind: u32,
    form: i32,
    place: usize,
    colour: i64,
    hidden: bool,
    args: Vec<Val>,
}

impl Entity {
    fn num(&self, i: usize) -> f64 {
        if let Some(Val::Num(n)) = self.args.get(i) {
            *n
        } else {
            0.0
        }
    }
    fn count(&self, i: usize) -> usize {
        self.num(i).max(0.0) as usize
    }
    fn point(&self, i: usize) -> P {
        [self.num(i), self.num(i + 1), self.num(i + 2)]
    }
    fn nums(&self, from: usize, n: usize) -> Option<Vec<f64>> {
        (from + n <= self.args.len()).then(|| (from..from + n).map(|i| self.num(i)).collect())
    }
}

/// 一段有头有尾的曲线。
type Piece = (Curve, f64, f64);

struct File {
    list: HashMap<usize, Entity>,
    order: Vec<usize>,
    /// 一个单位多少毫米。
    unit: f64,
    title: Option<String>,
    system: Option<String>,
}

/// 自由格式的参数：数字、`5Hhello` 这样的字符串。返回停在哪儿。
fn values(b: &[u8], mut at: usize, comma: u8, end: u8, stop: bool) -> (Vec<Val>, usize) {
    let mut o = vec![];
    loop {
        while b.get(at) == Some(&b' ') {
            at += 1;
        }
        let from = at;
        while b.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        let v = if at > from && b.get(at) == Some(&b'H') {
            let n: usize = std::str::from_utf8(&b[from..at])
                .ok()
                .and_then(|t| t.parse().ok())
                .unwrap_or(0);
            let s = &b[(at + 1).min(b.len())..(at + 1 + n).min(b.len())];
            at = (at + 1 + n).min(b.len());
            Val::Str(super::p21::words(s))
        } else {
            at = from;
            while b.get(at).is_some_and(|c| *c != comma && *c != end) {
                at += 1;
            }
            let t: String = String::from_utf8_lossy(&b[from..at])
                .trim()
                .replace(['D', 'd'], "E");
            t.parse().map_or(Val::None, Val::Num)
        };
        o.push(v);
        while b.get(at).is_some_and(|c| *c != comma && *c != end) {
            at += 1;
        }
        match b.get(at) {
            Some(c) if *c == comma => at += 1,
            Some(_) if stop => return (o, at + 1),
            _ => return (o, at),
        }
    }
}

impl File {
    fn parse(b: &[u8]) -> Option<File> {
        let mut section: [Vec<&[u8]>; 3] = [vec![], vec![], vec![]];
        for l in b.split(|c| *c == b'\n') {
            let l = l.strip_suffix(b"\r").unwrap_or(l);
            let Some(k) = l.get(72) else { continue };
            match k {
                b'G' => section[0].push(&l[..72]),
                b'D' => section[1].push(&l[..72]),
                b'P' => section[2].push(&l[..64]),
                _ => {}
            }
        }
        let [global, dir, data] = section;
        if dir.len() < 2 {
            return None;
        }
        let global = global.concat();
        // 分隔符自己也写在里面：`1H,,1H;,`，都省掉时是逗号和分号。
        let mark = |at: usize| global.get(at..at + 2) == Some(b"1H");
        let comma = if mark(0) { *global.get(2)? } else { b',' };
        let second = if mark(0) { 4 } else { 1 };
        let end = if mark(second) {
            *global.get(second + 2)?
        } else {
            b';'
        };
        let start = second + if mark(second) { 4 } else { 1 };
        let (g, _) = values(&global, start, comma, end, true);
        let text = |i: usize| {
            if let Some(Val::Str(s)) = g.get(i) {
                Some(s.trim().to_owned()).filter(|s| !s.is_empty())
            } else {
                None
            }
        };
        let num = |i: usize| {
            if let Some(Val::Num(n)) = g.get(i) {
                *n
            } else {
                0.0
            }
        };
        // 从第三项起：产品、文件、系统……第十三项是比例，第十四项是单位。
        let unit = match num(11) as i32 {
            2 => 1.0,
            4 => 304.8,
            5 => 1_609_344.0,
            6 => 1000.0,
            7 => 1e6,
            8 => 0.0254,
            9 => 1e-3,
            10 => 10.0,
            11 => 2.54e-5,
            3 if text(12).is_some_and(|t| t.eq_ignore_ascii_case("MM")) => 1.0,
            _ => 25.4,
        };
        let scale = Some(num(10)).filter(|s| *s > 0.0).unwrap_or(1.0);
        let mut f = File {
            list: HashMap::new(),
            order: vec![],
            unit: unit / scale,
            title: text(0),
            system: text(2),
        };
        for (i, two) in dir.chunks_exact(2).enumerate() {
            let field = |l: usize, n: usize| {
                std::str::from_utf8(&two[l][n * 8..n * 8 + 8])
                    .unwrap_or("")
                    .trim()
            };
            let int = |l, n| field(l, n).parse::<i64>().unwrap_or(0);
            let (from, lines) = (int(0, 1).max(1) as usize - 1, int(1, 3).max(1) as usize);
            let Some(cards) = data.get(from..(from + lines).min(data.len())) else {
                continue;
            };
            let mut args = values(&cards.concat(), 0, comma, end, true).0;
            if args.is_empty() {
                continue;
            }
            args.remove(0);
            let at = i * 2 + 1;
            let status = format!("{:0>8}", field(0, 8).replace(' ', "0"));
            let e = Entity {
                kind: int(0, 0) as u32,
                form: int(1, 4) as i32,
                place: int(0, 6).max(0) as usize,
                colour: int(1, 2),
                hidden: status.starts_with("01"),
                args,
            };
            f.order.push(at);
            f.list.insert(at, e);
        }
        Some(f)
    }
}

pub fn read(b: &[u8]) -> Option<Model> {
    let f = File::parse(b)?;
    let r = Reader {
        f: &f,
        missed: Cell::new(0),
    };
    let mut m = r.draw(false);
    // 全藏起来的，或者只有图块定义、没有摆出来的图库：有什么画什么。
    if m.uses.is_empty() {
        r.missed.set(0);
        m = r.draw(true);
    }
    if r.missed.get() > 0 {
        m.notes.push(crate::partial::own(tf!(
            "{n} 个面的类型不受支持，未显示",
            n = r.missed.get()
        )));
    }
    m.title = f.title.clone();
    m.system = f.system.clone();
    Some(m)
}

struct Reader<'a> {
    f: &'a File,
    missed: Cell<usize>,
}

/// 带自然边界的曲面。
struct Bounded {
    surface: Surface,
    /// 两个参数各从哪儿到哪儿；没有边的平面是空的。
    rect: Option<[(f64, f64); 2]>,
}

impl Bounded {
    /// 自然边界的四条边。
    fn ring(&self) -> Option<Vec<P>> {
        let [(x, y), (z, w)] = self.rect?;
        let s = &self.surface;
        let tol = s.size().max(1e-9) * FINE;
        let across = |a: f64, b: f64, v: f64| {
            s.stops(0, a, b, (v, v), tol, TURN)
                .into_iter()
                .map(move |u| s.at(u, v))
                .collect::<Vec<_>>()
        };
        let along = |a: f64, b: f64, u: f64| {
            s.stops(1, a, b, (u, u), tol, TURN)
                .into_iter()
                .map(move |v| s.at(u, v))
                .collect::<Vec<_>>()
        };
        let (mut top, mut left) = (across(x, y, w), along(z, w, x));
        top.reverse();
        left.reverse();
        let mut o = across(x, y, z);
        for side in [along(z, w, y), top, left] {
            o.extend(side.into_iter().skip(1));
        }
        o.pop();
        o.dedup_by(|a, b| dist(*a, *b) < tol * 1e-6);
        Some(o)
    }
    /// 封闭的曲面整个都要，就不用边界。
    fn whole(&self) -> bool {
        let Some(r) = self.rect else { return false };
        let s = &self.surface;
        (0..2).all(|a| {
            s.range(a)
                .is_some_and(|q| (q.0 - r[a].0).abs() + (q.1 - r[a].1).abs() < 1e-9 * (q.1 - q.0))
        })
    }
}

impl Reader<'_> {
    fn get(&self, id: usize) -> Option<&Entity> {
        self.f.list.get(&id)
    }

    fn draw(&self, all: bool) -> Model {
        let f = self.f;
        // 被别的东西用到的曲面不单独画。
        let mut used: HashSet<usize> = HashSet::new();
        for e in f.list.values() {
            let mut take = |i: usize| {
                used.insert(e.count(i));
            };
            match e.kind {
                144 | 143 => (0..2).for_each(&mut take),
                142 | 118 => (1..4).for_each(&mut take),
                141 => take(2),
                120 | 122 | 510 | 408 | 420 => take(0),
                140 => take(4),
                186 => (0..=e.count(2)).for_each(|i| take(if i == 0 { 0 } else { 1 + i * 2 })),
                514 => (0..e.count(0)).for_each(|i| take(1 + i * 2)),
                308 | 320 => (0..e.count(2)).for_each(|i| take(3 + i)),
                102 => (0..e.count(0)).for_each(|i| take(1 + i)),
                108 => take(4),
                504 => (0..e.count(0)).for_each(|i| take(1 + i * 5)),
                _ => {}
            }
        }
        let mut m = Model::default();
        let home = Place::scale(f.unit);
        let mut loose = Shape::default();
        let mut blocks: HashMap<usize, Option<usize>> = HashMap::new();
        for id in &f.order {
            let e = &f.list[id];
            if used.contains(id) || (e.hidden && !all) {
                continue;
            }
            match e.kind {
                408 | 420 => self.block(*id, &home, &mut blocks, &mut m, 0),
                308 | 320 if all => self.instance(*id, &home, None, &mut blocks, &mut m, 0),
                186 => {
                    let mut s = Shape::default();
                    self.add(*id, None, &mut s);
                    if !s.faces.is_empty() {
                        m.shapes.push(s);
                        m.uses.push(Use {
                            shape: m.shapes.len() - 1,
                            place: home,
                            colour: None,
                            name: None,
                        });
                    }
                }
                _ => self.add(*id, None, &mut loose),
            }
        }
        if !loose.is_empty() {
            m.shapes.push(loose);
            m.uses.push(Use {
                shape: m.shapes.len() - 1,
                place: home,
                colour: None,
                name: None,
            });
        }
        m
    }

    /// 子图块放在一处。
    fn block(
        &self,
        id: usize,
        outer: &Place,
        blocks: &mut HashMap<usize, Option<usize>>,
        m: &mut Model,
        depth: u32,
    ) {
        let Some(e) = self.get(id) else { return };
        if depth > 20 || m.uses.len() > 200_000 {
            return;
        }
        let k = Some(e.num(4)).filter(|k| *k > 0.0).unwrap_or(1.0);
        let own = Place {
            t: e.point(1),
            ..Place::scale(k)
        };
        let place = outer.after(&self.place(e.place, 0)).after(&own);
        self.instance(e.count(0), &place, self.colour(e), blocks, m, depth);
    }

    fn instance(
        &self,
        def: usize,
        place: &Place,
        colour: Option<Colour>,
        blocks: &mut HashMap<usize, Option<usize>>,
        m: &mut Model,
        depth: u32,
    ) {
        let Some(d) = self.get(def).filter(|d| matches!(d.kind, 308 | 320)) else {
            return;
        };
        let list: Vec<usize> = (0..d.count(2)).map(|i| d.count(3 + i)).collect();
        for i in &list {
            if self
                .get(*i)
                .is_some_and(|e| matches!(e.kind, 408 | 420) && !e.hidden)
            {
                self.block(*i, place, blocks, m, depth + 1);
            }
        }
        let shape = *blocks.entry(def).or_insert_with(|| {
            let mut s = Shape::default();
            list.iter()
                .filter(|i| self.get(**i).is_some_and(|e| !e.hidden))
                .for_each(|i| self.add(*i, None, &mut s));
            (!s.is_empty()).then(|| {
                m.shapes.push(s);
                m.shapes.len() - 1
            })
        });
        if let Some(shape) = shape {
            m.uses.push(Use {
                shape,
                place: *place,
                colour,
                name: if let Some(Val::Str(n)) = d.args.get(1) {
                    Some(n.clone())
                } else {
                    None
                },
            });
        }
    }

    fn place(&self, id: usize, depth: u32) -> Place {
        let Some(e) = self.get(id).filter(|e| e.kind == 124 && depth < 20) else {
            return Place::SAME;
        };
        let row = |i: usize| [e.num(i * 4), e.num(i * 4 + 1), e.num(i * 4 + 2)];
        let (a, b, c) = (row(0), row(1), row(2));
        let own = Place {
            m: [[a[0], b[0], c[0]], [a[1], b[1], c[1]], [a[2], b[2], c[2]]],
            t: [e.num(3), e.num(7), e.num(11)],
        };
        self.place(e.place, depth + 1).after(&own)
    }

    fn colour(&self, e: &Entity) -> Option<Colour> {
        if e.colour < 0 {
            let c = self
                .get(e.colour.unsigned_abs() as usize)
                .filter(|c| c.kind == 314)?;
            return Some([
                c.num(0) as f32 / 100.0,
                c.num(1) as f32 / 100.0,
                c.num(2) as f32 / 100.0,
                1.0,
            ]);
        }
        // 黑和白是“没指定”的另一种说法。
        Some(match e.colour {
            2 => [1.0, 0.0, 0.0, 1.0],
            3 => [0.0, 1.0, 0.0, 1.0],
            4 => [0.0, 0.0, 1.0, 1.0],
            5 => [1.0, 1.0, 0.0, 1.0],
            6 => [1.0, 0.0, 1.0, 1.0],
            7 => [0.0, 1.0, 1.0, 1.0],
            _ => return None,
        })
    }

    /// 把一个东西的面收进来；不是面的不管。
    fn add(&self, id: usize, colour: Option<Colour>, out: &mut Shape) {
        let Some(e) = self.get(id) else { return };
        let colour = self.colour(e).or(colour);
        match e.kind {
            186 => {
                let mut shells = vec![(e.count(0), e.num(1) != 0.0)];
                shells
                    .extend((0..e.count(2)).map(|i| (e.count(3 + i * 2), e.num(4 + i * 2) != 0.0)));
                for (s, same) in shells {
                    self.shell(s, same, colour, out);
                }
            }
            514 => self.shell(id, true, colour, out),
            510 => self.keep(self.face(id, true), colour, out),
            144 => {
                let under = self.get(e.count(0)).and_then(|s| self.colour(s));
                self.keep(self.trimmed(e), colour.or(under), out);
            }
            143 => self.keep(self.cut(e), colour, out),
            // 平面只有带了边界才画得出来。
            108 if e.count(4) == 0 || e.form < 0 => {}
            108 => {
                let f = || {
                    let s = self.surface(id, 0)?;
                    let ring = self.path(e.count(4), &s.surface)?;
                    Some(Face {
                        surface: Arc::new(s.surface),
                        loops: vec![ring],
                        flip: false,
                    })
                };
                self.keep(f(), colour, out);
            }
            114 | 118 | 120 | 122 | 128 | 140 | 196 | 198 => {
                let f = || {
                    let s = self.surface(id, 0)?;
                    let loops = if s.whole() { vec![] } else { vec![s.ring()?] };
                    Some(Face {
                        surface: Arc::new(s.surface),
                        loops,
                        flip: false,
                    })
                };
                self.keep(f(), colour, out);
            }
            100 | 102 | 104 | 110 | 112 | 126 => out
                .lines
                .extend(self.trace(id, &Surface::Plane(PLAIN)).map(|l| (l, colour))),
            // 剖面线之类的标注是一对一对的点，不是连着的线。
            106 if matches!(e.form, 11..=13 | 20 | 21 | 40 | 63) => out
                .lines
                .extend(self.trace(id, &Surface::Plane(PLAIN)).map(|l| (l, colour))),
            _ => {}
        }
    }

    fn keep(&self, f: Option<Face>, colour: Option<Colour>, out: &mut Shape) {
        match f {
            Some(f) => out.faces.push((f, colour)),
            None => self.missed.set(self.missed.get() + 1),
        }
    }

    fn shell(&self, id: usize, same: bool, colour: Option<Colour>, out: &mut Shape) {
        let Some(e) = self.get(id) else { return };
        for i in 0..e.count(0) {
            let f = e.count(1 + i * 2);
            let own = self.get(f).and_then(|f| self.colour(f)).or_else(|| {
                self.get(f)
                    .and_then(|f| self.get(f.count(0)))
                    .and_then(|s| self.colour(s))
            });
            self.keep(
                self.face(f, (e.num(2 + i * 2) != 0.0) == same),
                own.or(colour),
                out,
            );
        }
    }

    /// 实体上的一个面：边引用共用的顶点表和边表。
    fn face(&self, id: usize, same: bool) -> Option<Face> {
        let e = self.get(id)?;
        let s = self.surface(e.count(0), 0)?;
        let mut loops = vec![];
        for i in 0..e.count(1) {
            let l = self.get(e.count(3 + i))?;
            let mut at = 1;
            let mut ring: Vec<P> = vec![];
            for _ in 0..l.count(0) {
                let (vertex, list, n, forward, k) = (
                    l.num(at) != 0.0,
                    l.count(at + 1),
                    l.count(at + 2),
                    l.num(at + 3) != 0.0,
                    l.count(at + 4),
                );
                at += 5 + k * 2;
                if vertex {
                    continue;
                }
                let t = self.get(list)?;
                let j = 1 + n.checked_sub(1)? * 5;
                let point = |i: usize| -> Option<P> {
                    let v = self.get(t.count(i))?;
                    let n = t.count(i + 1).checked_sub(1)?;
                    (n < v.count(0)).then(|| v.point(1 + n * 3))
                };
                let (c, _, _) = self.curve(t.count(j), 0)?;
                let (a, b) = (point(j + 1)?, point(j + 3)?);
                let tol = c.size().max(dist(a, b)).max(1e-9) * FINE;
                let mut p = c.edge(a, b, true, tol, TURN, 12);
                if !forward {
                    p.reverse();
                }
                if !ring.is_empty() {
                    p.remove(0);
                }
                ring.append(&mut p);
            }
            ring.pop();
            ring.dedup();
            if ring.len() > 1 {
                loops.push(ring);
            }
        }
        Some(Face {
            surface: Arc::new(s.surface),
            loops,
            flip: !same,
        })
    }

    fn trimmed(&self, e: &Entity) -> Option<Face> {
        let s = self.surface(e.count(0), 0)?;
        let mut loops = vec![];
        if e.num(1) == 0.0 {
            if !s.whole() || e.count(2) > 0 {
                loops.push(s.ring()?);
            }
        } else {
            loops.push(self.on_surface(e.count(3), &s.surface)?);
        }
        for i in 0..e.count(2) {
            loops.push(self.on_surface(e.count(4 + i), &s.surface)?);
        }
        self.settle(
            Face {
                surface: Arc::new(s.surface),
                loops,
                flip: false,
            },
            e.place,
        )
    }

    fn cut(&self, e: &Entity) -> Option<Face> {
        let s = self.surface(e.count(1), 0)?;
        let mut loops = vec![];
        for i in 0..e.count(2) {
            let b = self.get(e.count(3 + i)).filter(|b| b.kind == 141)?;
            let mut at = 4;
            let mut pieces = vec![];
            for _ in 0..b.count(3) {
                pieces.push(self.trace(b.count(at), &s.surface)?);
                at += 3 + b.count(at + 2);
            }
            loops.push(join(pieces)?);
        }
        self.settle(
            Face {
                surface: Arc::new(s.surface),
                loops,
                flip: false,
            },
            e.place,
        )
    }

    fn settle(&self, f: Face, place: usize) -> Option<Face> {
        if place == 0 {
            return Some(f);
        }
        let m = self.place(place, 0);
        Some(Face {
            surface: Arc::new(f.surface.moved(&m)?),
            loops: f
                .loops
                .into_iter()
                .map(|l| l.into_iter().map(|p| m.at(p)).collect())
                .collect(),
            flip: f.flip != m.flips(),
        })
    }

    /// 曲面上的一条封闭曲线：先用空间里的那条，没有就从参数平面上的那条算。
    fn on_surface(&self, id: usize, s: &Surface) -> Option<Vec<P>> {
        let e = self.get(id)?;
        if e.kind != 142 {
            return self.path(id, s);
        }
        if e.count(3) > 0
            && let Some(p) = self.path(e.count(3), s)
        {
            return Some(p);
        }
        // 只有样条曲面的参数和我们的一样。
        if !matches!(s, Surface::Sheet(_)) {
            return None;
        }
        let (c, a, b) = self.curve(e.count(2), 0)?;
        let on = |t: f64| {
            let q = c.at(t);
            s.at(q[0], q[1])
        };
        let mut stops = c.walk(a, b, c.size().max(1e-9) * 0.002, 0.2);
        while stops.len() < 48 {
            let last = stops.last().copied();
            stops = stops
                .windows(2)
                .flat_map(|w| [w[0], f64::midpoint(w[0], w[1])])
                .chain(last)
                .collect();
        }
        let mut p: Vec<P> = stops.into_iter().map(on).collect();
        p.pop();
        p.dedup();
        (p.len() > 2).then_some(p)
    }

    fn path(&self, id: usize, s: &Surface) -> Option<Vec<P>> {
        let e = self.get(id)?;
        let list: Vec<usize> = if e.kind == 102 && e.place == 0 {
            (0..e.count(0)).map(|i| e.count(1 + i)).collect()
        } else {
            vec![id]
        };
        // 复合曲线里夹着的点不算。
        let list = list
            .into_iter()
            .filter(|i| self.get(*i).is_some_and(|e| e.kind != 116 && e.kind != 132));
        join(list.map(|i| self.trace(i, s)).collect::<Option<Vec<_>>>()?)
    }

    /// 一段曲线的折线。
    fn trace(&self, id: usize, s: &Surface) -> Option<Vec<P>> {
        let (c, a, b) = self.curve(id, 0)?;
        let chord = dist(c.at(a), c.at(b));
        let size = c.size().max(chord);
        let mut stops = c.walk(a, b, size.max(1e-9) * FINE, TURN);
        let least: usize = if matches!(
            s,
            Surface::Plane(_) | Surface::Cylinder(..) | Surface::Cone(..) | Surface::Pull(..)
        ) {
            1
        } else {
            12
        };
        let each = least.div_ceil(stops.len() - 1);
        if each > 1 {
            stops = stops
                .windows(2)
                .flat_map(|w| (0..each).map(move |i| w[0] + (w[1] - w[0]) * i as f64 / each as f64))
                .chain([b])
                .collect();
        }
        Some(stops.into_iter().map(|t| c.at(t)).collect())
    }

    fn curve(&self, id: usize, depth: u32) -> Option<Piece> {
        let e = self.get(id)?;
        if depth > 12 {
            return None;
        }
        let (c, a, b) = self.plain_curve(e, depth)?;
        let c = if e.place > 0 {
            c.moved(&self.place(e.place, 0))?
        } else {
            c
        };
        Some((c, a, b))
    }

    fn plain_curve(&self, e: &Entity, depth: u32) -> Option<Piece> {
        let whole = |c: Curve| {
            let (a, b) = c.range()?;
            Some((c, a, b))
        };
        match e.kind {
            100 => {
                let o = [e.num(1), e.num(2), e.num(0)];
                let (s, t) = ([e.num(3), e.num(4), o[2]], [e.num(5), e.num(6), o[2]]);
                let f = Frame::new(o, [0.0, 0.0, 1.0], Some([1.0, 0.0, 0.0]))?;
                let r = dist(o, s);
                let angle = |p: P| (p[1] - o[1]).atan2(p[0] - o[0]);
                let (a, mut b) = (angle(s), angle(t));
                if b <= a + 1e-9 || dist(s, t) < r * 1e-7 {
                    b += std::f64::consts::TAU;
                }
                (r > 0.0).then_some((Curve::Round { f, a: r, b: r }, a, b))
            }
            102 => {
                let list = (0..e.count(0))
                    .map(|i| self.curve(e.count(1 + i), depth + 1))
                    .collect::<Option<Vec<_>>>()?;
                (!list.is_empty()).then_some(())?;
                whole(Curve::Chain(list))
            }
            104 => {
                // 圆锥曲线，只认摆正了的椭圆；别的极少见。
                let (a, b, c, d, g, h) =
                    (e.num(0), e.num(1), e.num(2), e.num(3), e.num(4), e.num(5));
                if b.abs() + d.abs() + g.abs() > 1e-9 * (a.abs() + c.abs())
                    || -h / a <= 0.0
                    || -h / c <= 0.0
                {
                    return None;
                }
                let f = Frame::new([0.0, 0.0, e.num(6)], [0.0, 0.0, 1.0], Some([1.0, 0.0, 0.0]))?;
                let c = Curve::Round {
                    f,
                    a: (-h / a).sqrt(),
                    b: (-h / c).sqrt(),
                };
                let (s, mut t) = (
                    c.find([e.num(7), e.num(8), e.num(6)]),
                    c.find([e.num(9), e.num(10), e.num(6)]),
                );
                if t <= s + 1e-9 {
                    t += std::f64::consts::TAU;
                }
                Some((c, s, t))
            }
            106 => {
                let n = e.count(1);
                let step = [2, 3, 6].get(e.count(0).checked_sub(1)?).copied()?;
                let from = if step == 2 { 3 } else { 2 };
                if n < 2 || from + n * step > e.args.len() {
                    return None;
                }
                let at = |i: usize| {
                    let p = from + i * step;
                    if step == 2 {
                        [e.num(p), e.num(p + 1), e.num(2)]
                    } else {
                        e.point(p)
                    }
                };
                let mut p: Vec<P> = (0..n).map(at).collect();
                if e.form == 63 && p[0] != p[n - 1] {
                    p.push(p[0]);
                }
                whole(Curve::Poly(p))
            }
            110 => {
                let (a, b) = (e.point(0), e.point(3));
                (dist(a, b) > 0.0).then(|| (Curve::Line { o: a, d: sub(b, a) }, 0.0, 1.0))
            }
            112 => {
                // 分段三次多项式，每段换成贝塞尔。
                let n = e.count(3);
                let t = e.nums(4, n + 1)?;
                let mut points: Vec<P> = vec![];
                for i in 0..n {
                    let c = e.nums(5 + n + i * 12, 12)?;
                    let h = t[i + 1] - t[i];
                    let b = [0, 1, 2].map(|a| {
                        bernstein([
                            c[a * 4],
                            c[a * 4 + 1] * h,
                            c[a * 4 + 2] * h * h,
                            c[a * 4 + 3] * h * h * h,
                        ])
                    });
                    points.extend((usize::from(i > 0)..4).map(|j| [b[0][j], b[1][j], b[2][j]]));
                }
                whole(Curve::Spline(Spline::new(3, triple(&t), &points, None)?))
            }
            126 => {
                let (k, m) = (e.count(0), e.count(1));
                let knots = e.nums(6, k + m + 2)?;
                let w = e.nums(8 + k + m, k + 1)?;
                let p = e.nums(9 + 2 * k + m, 3 * (k + 1))?;
                let p: Vec<P> = p.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
                let c = Curve::Spline(Spline::new(m, knots, &p, Some(&w))?);
                let (a, b) = c.range()?;
                let at = 12 + 5 * k + m;
                let (x, y) = (e.num(at).clamp(a, b), e.num(at + 1).clamp(a, b));
                Some(if y - x > 1e-9 * (b - a) {
                    (c, x, y)
                } else {
                    (c, a, b)
                })
            }
            _ => None,
        }
    }

    fn surface(&self, id: usize, depth: u32) -> Option<Bounded> {
        let e = self.get(id)?;
        if depth > 8 {
            return None;
        }
        let s = self.plain_surface(e, depth)?;
        if e.place == 0 {
            return Some(s);
        }
        Some(Bounded {
            surface: s.surface.moved(&self.place(e.place, 0))?,
            ..s
        })
    }

    fn plain_surface(&self, e: &Entity, depth: u32) -> Option<Bounded> {
        let whole = |s: Surface| {
            let rect = s.range(0).zip(s.range(1)).map(|(a, b)| [a, b]);
            Some(Bounded { surface: s, rect })
        };
        let point = |i: usize| Some(self.get(e.count(i))?.point(0));
        let frame = |axis: usize, x: usize| Frame::new(point(0)?, point(axis)?, point(x));
        match e.kind {
            108 => {
                let n = e.point(0);
                let k = e.num(3) / (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]);
                whole(Surface::Plane(Frame::new(n.map(|v| v * k), n, None)?))
            }
            114 => {
                let (m, n) = (e.count(2), e.count(3));
                let (tu, tv) = (e.nums(4, m + 1)?, e.nums(5 + m, n + 1)?);
                let (rows, cols) = (3 * m + 1, 3 * n + 1);
                let mut points = vec![[0.0; 3]; rows * cols];
                for i in 0..m {
                    for j in 0..n {
                        let c = e.nums(6 + m + n + (i * (n + 1) + j) * 48, 48)?;
                        let (hu, hv) = (tu[i + 1] - tu[i], tv[j + 1] - tv[j]);
                        for a in 0..3 {
                            // 先沿 u 换，再沿 v 换。
                            let part = |r: usize| {
                                let q = &c[a * 16 + r * 4..];
                                bernstein([q[0], q[1] * hu, q[2] * hu * hu, q[3] * hu * hu * hu])
                            };
                            let r = [part(0), part(1), part(2), part(3)];
                            for x in 0..4 {
                                let b = bernstein([
                                    r[0][x],
                                    r[1][x] * hv,
                                    r[2][x] * hv * hv,
                                    r[3][x] * hv * hv * hv,
                                ]);
                                for y in 0..4 {
                                    points[(i * 3 + x) * cols + j * 3 + y][a] = b[y];
                                }
                            }
                        }
                    }
                }
                whole(Surface::Sheet(Sheet::new(
                    [3, 3],
                    [triple(&tu), triple(&tv)],
                    [rows, cols],
                    &points,
                    None,
                )?))
            }
            118 => {
                let (a, mut b) = (
                    self.curve(e.count(0), depth + 1)?,
                    self.curve(e.count(1), depth + 1)?,
                );
                if e.num(2) != 0.0 {
                    b = (b.0, b.2, b.1);
                }
                whole(Surface::Bridge(Bridge { a, b }))
            }
            120 => {
                let (axis, x, y) = self.curve(e.count(0), depth + 1)?;
                let (c, a, b) = self.curve(e.count(1), depth + 1)?;
                let (o, p) = (axis.at(x), axis.at(y));
                let ends = (c.at(a), c.at(b));
                let (from, to) = (e.num(2), e.num(3));
                let (s, _) = Surface::spin(
                    if matches!(c, Curve::Line { .. }) {
                        c
                    } else {
                        Curve::Chain(vec![(c, a, b)])
                    },
                    o,
                    sub(p, o),
                )?;
                // 直线转出来的面换了参数，重新找两头在哪儿。
                let v = if matches!(s, Surface::Spin(..)) {
                    (0.0, 1.0)
                } else {
                    (s.find(ends.0, None)[1], s.find(ends.1, None)[1])
                };
                let u = if matches!(s, Surface::Spin(..)) {
                    0.0
                } else {
                    s.find(
                        if dist(ends.0, o) > dist(ends.1, o) {
                            ends.0
                        } else {
                            ends.1
                        },
                        None,
                    )[0]
                };
                if matches!(s, Surface::Plane(_)) {
                    // 转出来的圆片：平面的参数不是角度，还按转的来。
                    let half = Curve::Chain(vec![(
                        Curve::Line {
                            o: ends.0,
                            d: sub(ends.1, ends.0),
                        },
                        0.0,
                        1.0,
                    )]);
                    return Some(Bounded {
                        surface: Surface::Spin(half, Frame::new(o, sub(p, o), None)?),
                        rect: Some([(from, to), (0.0, 1.0)]),
                    });
                }
                Some(Bounded {
                    surface: s,
                    rect: Some([(u + from, u + to), (v.0.min(v.1), v.0.max(v.1))]),
                })
            }
            122 => {
                let (c, a, b) = self.curve(e.count(0), depth + 1)?;
                let d = sub(e.point(1), c.at(a));
                let line = matches!(c, Curve::Line { .. });
                let end = c.at(b);
                let s = Surface::pull(c, d)?;
                if line {
                    let q = s.find(super::geom::add(end, d), None);
                    let (p, r) = (s.find(end, None), s.find(e.point(1), None));
                    // 斜着拖的平面不是矩形，交给四个角点。
                    let square = (p[1]).abs() + (r[0]).abs() < 1e-9 * (q[0].abs() + q[1].abs());
                    return square.then_some(Bounded {
                        surface: s,
                        rect: Some([(0.0, q[0]), (0.0f64.min(q[1]), 0.0f64.max(q[1]))]),
                    });
                }
                Some(Bounded {
                    surface: s,
                    rect: Some([(a.min(b), a.max(b)), (0.0, 1.0)]),
                })
            }
            128 => {
                let (k1, k2, m1, m2) = (e.count(0), e.count(1), e.count(2), e.count(3));
                let (n1, n2) = (k1 + 1, k2 + 1);
                let s = e.nums(9, n1 + m1 + 1)?;
                let t = e.nums(10 + n1 + m1, n2 + m2 + 1)?;
                let at = 11 + n1 + m1 + n2 + m2;
                let w = e.nums(at, n1 * n2)?;
                let p = e.nums(at + n1 * n2, 3 * n1 * n2)?;
                // 文件里 u 走得快，我们要 v 走得快。
                let (mut points, mut weights) =
                    (Vec::with_capacity(n1 * n2), Vec::with_capacity(n1 * n2));
                for i in 0..n1 {
                    for j in 0..n2 {
                        let n = j * n1 + i;
                        points.push([p[n * 3], p[n * 3 + 1], p[n * 3 + 2]]);
                        weights.push(w[n]);
                    }
                }
                let s = Surface::Sheet(Sheet::new(
                    [m1, m2],
                    [s, t],
                    [n1, n2],
                    &points,
                    Some(&weights),
                )?);
                let end = at + 4 * n1 * n2;
                let own = [
                    (e.num(end), e.num(end + 1)),
                    (e.num(end + 2), e.num(end + 3)),
                ];
                let rect = [0, 1].map(|a| {
                    let r = s.range(a).unwrap_or_default();
                    let o = (own[a].0.clamp(r.0, r.1), own[a].1.clamp(r.0, r.1));
                    if o.1 - o.0 > 1e-9 * (r.1 - r.0) { o } else { r }
                });
                Some(Bounded {
                    surface: s,
                    rect: Some(rect),
                })
            }
            140 => {
                let s = self.surface(e.count(4), depth + 1)?;
                let toward = e.point(0);
                let (u, v) = s.rect.map_or((0.0, 0.0), |r| {
                    (f64::midpoint(r[0].0, r[0].1), f64::midpoint(r[1].0, r[1].1))
                });
                let n = s.surface.normal(u, v);
                let k = if super::geom::dot(n, toward) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                Some(Bounded {
                    surface: Surface::Offset(Box::new(s.surface), e.num(3) * k),
                    rect: s.rect,
                })
            }
            190 => whole(Surface::Plane(frame(1, 2)?)),
            192 => whole(Surface::Cylinder(frame(1, 3)?, e.num(2))),
            194 => whole(Surface::Cone(
                frame(1, 4)?,
                e.num(2),
                e.num(3).to_radians().tan(),
            )),
            196 => whole(Surface::Sphere(
                if e.count(2) > 0 {
                    frame(2, 3)?
                } else {
                    Frame::new(point(0)?, [0.0, 0.0, 1.0], None)?
                },
                e.num(1),
            )),
            198 => whole(Surface::Torus(frame(1, 4)?, e.num(2), e.num(3))),
            _ => None,
        }
    }
}

const PLAIN: Frame = Frame {
    o: [0.0; 3],
    x: [1.0, 0.0, 0.0],
    y: [0.0, 1.0, 0.0],
    z: [0.0, 0.0, 1.0],
};

/// 幂的系数换成贝塞尔的控制点。
fn bernstein(c: [f64; 4]) -> [f64; 4] {
    [
        c[0],
        c[0] + c[1] / 3.0,
        c[0] + (2.0 * c[1] + c[2]) / 3.0,
        c[0] + c[1] + c[2] + c[3],
    ]
}

/// 三次贝塞尔拼起来的节点。
fn triple(t: &[f64]) -> Vec<f64> {
    let n = t.len();
    t.iter()
        .enumerate()
        .flat_map(|(i, k)| std::iter::repeat_n(*k, if i == 0 || i == n - 1 { 4 } else { 3 }))
        .collect()
}

/// 几段折线接成一圈；方向写反了的掉个头。
fn join(mut p: Vec<Vec<P>>) -> Option<Vec<P>> {
    p.retain(|p| p.len() > 1);
    if p.is_empty() {
        return None;
    }
    let ends = |v: &Vec<P>| (v[0], v[v.len() - 1]);
    if p.len() > 1 {
        let ((a, b), (c, d)) = (ends(&p[0]), ends(&p[1]));
        if dist(a, c).min(dist(a, d)) < dist(b, c).min(dist(b, d)) {
            p[0].reverse();
        }
    }
    let mut out = p.remove(0);
    for mut q in p {
        let last = out[out.len() - 1];
        let (a, b) = ends(&q);
        if dist(last, b) < dist(last, a) {
            q.reverse();
        }
        out.pop();
        out.append(&mut q);
    }
    out.pop();
    out.dedup();
    (out.len() > 1).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 按卡片格式写一个文件。
    fn file(list: &[(u32, i64, &str)]) -> Vec<u8> {
        let (mut dir, mut data) = (String::new(), String::new());
        let mut line = 1;
        for (i, (kind, colour, args)) in list.iter().enumerate() {
            let text = format!("{kind},{args};");
            let cards: Vec<&str> = text
                .as_bytes()
                .chunks(64)
                .map(|c| std::str::from_utf8(c).unwrap())
                .collect();
            let de = i * 2 + 1;
            dir += &format!(
                "{kind:8}{line:8}{:8}{:8}{:8}{:8}{:8}{:8}{:>8}D{de:7}\n",
                0, 0, 0, 0, 0, 0, "00000000"
            );
            dir += &format!(
                "{kind:8}{:8}{colour:8}{:8}{:8}{:32}D{:7}\n",
                0,
                cards.len(),
                0,
                "",
                de + 1
            );
            for c in cards {
                data += &format!("{c:64}{de:8}P{line:7}\n");
                line += 1;
            }
        }
        let global = "1H,,1H;,4Hpart,5Ha.igs,3Hsys,3Hpre,32,38,6,308,15,4Hpart,1.0,2,2HMM;";
        format!(
            "{:72}S      1\n{global:72}G      1\n{dir}{data}{:72}T      1\n",
            "test", "S      1G      1"
        )
        .into_bytes()
    }

    #[test]
    fn trimmed_plane_and_revolved_line() {
        let b = file(&[
            (110, 0, "0.,0.,0.,0.,0.,1."),
            (110, 0, "2.,0.,0.,2.,0.,5."),
            (120, 3, "1,3,0.,6.283185307179586"),
            (
                128,
                0,
                "1,1,1,1,0,0,1,0,0,0.,0.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,0.,0.,0.,10.,0.,0.,0.,10.,0.,10.,10.,0.,0.,1.,0.,1.",
            ),
            (100, 0, "0.,5.,5.,7.,5.,7.,5."),
            (142, 0, "0,7,0,9,2"),
            (144, 2, "7,0,1,0,11"),
        ]);
        let m = read(&b).unwrap();
        assert_eq!(
            (m.title.as_deref(), m.uses.len(), m.notes.len()),
            (Some("part"), 1, 0)
        );
        let area = |f: &Face| {
            let p = super::super::mesh::mesh(f, 0.002, 0.3).unwrap();
            let t = p.tri.iter().map(|t| t.map(|i| p.at[i as usize]));
            t.map(|[a, b, c]| {
                super::super::geom::len(super::super::geom::cross(sub(b, a), sub(c, a))) * 0.5
            })
            .sum::<f64>()
        };
        let f = &m.shapes[0].faces;
        assert_eq!(
            (f[0].1, f[1].1),
            (Some([0.0, 1.0, 0.0, 1.0]), Some([1.0, 0.0, 0.0, 1.0]))
        );
        assert!((area(&f[0].0) - 62.83).abs() < 0.5, "{}", area(&f[0].0));
        assert!((area(&f[1].0) - 87.43).abs() < 0.2, "{}", area(&f[1].0));
    }
}
