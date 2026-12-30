//! STEP（AP203、AP214、AP242）里的零件：曲面、边界、装配位置、颜色和名字。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::geom::{
    Curve, Frame, P, Place, Sheet, Spline, Surface, cross, dist, dot, len, sub, unit,
};
use super::mesh::{Face, Patch};
use super::p21::{File, Val};
use super::{Colour, Model, Shape, Use};

/// 一套几何用的单位。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Unit {
    /// 一个长度单位是多少毫米。
    length: f64,
    /// 一个角度单位是多少弧度。
    angle: f64,
}

const PLAIN: Unit = Unit {
    length: 1.0,
    angle: 1.0,
};

pub fn read(b: &[u8]) -> Option<Model> {
    let f = File::parse(b)?;
    let mut r = Reader {
        dense: dense(&f),
        colours: colours(&f),
        units: RefCell::default(),
        shapes: HashMap::new(),
        at: HashMap::new(),
        missed: 0,
        m: Model::default(),
        f: &f,
    };
    r.run();
    r.remarks();
    let mut m = r.m;
    m.told = super::tolerances::read(&f);
    m.missed = r.missed;
    if r.missed > 0 {
        m.notes.push(crate::partial::own(tf!(
            "{n} 个面的类型不受支持，未显示",
            n = r.missed
        )));
    }
    for h in &f.header {
        if h.name == "FILE_NAME" {
            m.system = h
                .args
                .get(5)
                .and_then(Val::text)
                .or_else(|| h.args.get(4).and_then(Val::text));
            m.title = m
                .title
                .take()
                .or_else(|| h.args.first().and_then(Val::text));
        }
    }
    Some(m)
}

struct Reader<'a> {
    f: &'a File<'a>,
    colours: HashMap<u64, Colour>,
    units: RefCell<HashMap<u64, Unit>>,
    /// 实体编号 → 读好的形状。
    shapes: HashMap<u64, Option<usize>>,
    /// 形状表示放在哪些地方。
    at: HashMap<u64, Vec<Place>>,
    missed: usize,
    m: Model,
    /// 挨着自由曲面的边。这种面沿直边也在变，直边只留两头的话，中间全错位了。
    dense: HashSet<u64>,
}

/// 能画的东西的名字。
const DRAWN: [&str; 17] = [
    "MANIFOLD_SOLID_BREP",
    "BREP_WITH_VOIDS",
    "FACETED_BREP",
    "SHELL_BASED_SURFACE_MODEL",
    "FACE_BASED_SURFACE_MODEL",
    "OPEN_SHELL",
    "CLOSED_SHELL",
    "GEOMETRIC_SET",
    "GEOMETRIC_CURVE_SET",
    "EDGE_BASED_WIREFRAME_MODEL",
    "CONNECTED_EDGE_SET",
    "GEOMETRICALLY_BOUNDED_SURFACE_SHAPE_REPRESENTATION",
    "TESSELLATED_SOLID",
    "TESSELLATED_SHELL",
    "TRIANGULATED_FACE",
    "COMPLEX_TRIANGULATED_FACE",
    "TRIANGULATED_SURFACE_SET",
];

impl Reader<'_> {
    fn run(&mut self) {
        let f = self.f;
        let arg = |id: u64, i: usize| f.args(id).get(i).and_then(Val::id);
        // 产品 → 形状表示；表示之间“是同一个东西”的连线。
        let mut reps: HashMap<u64, Vec<u64>> = HashMap::new();
        for id in f.kind("SHAPE_DEFINITION_REPRESENTATION") {
            if let (Some(def), Some(rep)) = (arg(id, 0), arg(id, 1)) {
                let product = arg(def, 2).unwrap_or(def);
                reps.entry(product).or_default().push(rep);
            }
        }
        let mut same: HashMap<u64, Vec<u64>> = HashMap::new();
        let mut placed: HashMap<u64, u64> = HashMap::new();
        for (id, e) in f.all() {
            if let [e] = e
                && e.name.ends_with("REPRESENTATION_RELATIONSHIP")
                && let (Some(a), Some(b)) = (arg(id, 2), arg(id, 3))
            {
                same.entry(a).or_default().push(b);
                same.entry(b).or_default().push(a);
            }
            if let [e] = e
                && e.name == "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"
                && let (Some(rel), Some(usage)) = (arg(id, 0), arg(id, 1).and_then(|d| arg(d, 2)))
            {
                placed.insert(usage, rel);
            }
        }
        // 装配：上级产品 → 下级产品和它放在哪儿。
        let mut kids: HashMap<u64, Vec<(u64, u64)>> = HashMap::new();
        let mut child = HashSet::new();
        for id in f.kind("NEXT_ASSEMBLY_USAGE_OCCURRENCE") {
            if let (Some(up), Some(down)) = (arg(id, 3), arg(id, 4)) {
                kids.entry(up).or_default().push((down, id));
                child.insert(down);
            }
        }
        let mut roots: Vec<u64> = reps
            .keys()
            .chain(kids.keys())
            .copied()
            .filter(|p| !child.contains(p))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        roots.sort_unstable();
        self.m.title = roots
            .first()
            .and_then(|r| self.product(*r))
            .filter(|t| !t.starts_with("Open CASCADE"));
        let tree = Tree {
            reps,
            same,
            kids,
            placed,
        };
        for r in roots {
            self.product_at(&tree, r, &Place::SAME, 0);
        }
        if self.m.uses.is_empty() {
            // 没写产品结构的：把所有能画的东西画出来。
            let mut reps: Vec<u64> = f
                .all()
                .filter(|(_, e)| e.iter().any(|e| e.name.ends_with("SHAPE_REPRESENTATION")))
                .map(|e| e.0)
                .collect();
            let mapped: HashSet<u64> = f
                .kind("REPRESENTATION_MAP")
                .filter_map(|m| arg(m, 1))
                .collect();
            reps.retain(|r| !mapped.contains(r));
            for r in reps {
                self.rep_at(r, &Place::SAME, None, 0);
            }
        }
        if self.m.uses.is_empty() {
            let mut inside = HashSet::new();
            for (_, e) in f
                .all()
                .filter(|(_, e)| e.iter().any(|e| DRAWN.contains(&e.name)))
            {
                for v in e.iter().flat_map(|e| &e.args) {
                    v.each_ref(&mut |r| {
                        inside.insert(r);
                    });
                }
            }
            let loose: Vec<u64> = f
                .all()
                .filter(|(id, e)| !inside.contains(id) && e.iter().any(|e| DRAWN.contains(&e.name)))
                .map(|e| e.0)
                .collect();
            for id in loose {
                self.item_at(id, PLAIN, &Place::SAME, None, 0);
            }
        }
    }

    /// 产品的名字。
    fn product(&self, definition: u64) -> Option<String> {
        let arg = |id: u64, i: usize| self.f.args(id).get(i).and_then(Val::id);
        let p = arg(arg(definition, 2)?, 2)?;
        let a = self.f.args(p);
        a.get(1)
            .and_then(Val::text)
            .or_else(|| a.first().and_then(Val::text))
    }

    fn product_at(&mut self, t: &Tree, product: u64, place: &Place, depth: u32) {
        if depth > 60 || self.m.uses.len() > 400_000 {
            return;
        }
        let mut seen: Vec<u64> = t.reps.get(&product).cloned().unwrap_or_default();
        let own = seen.clone();
        let mut i = 0;
        while let Some(r) = seen.get(i).copied() {
            for n in t.same.get(&r).into_iter().flatten() {
                if !seen.contains(n) {
                    seen.push(*n);
                }
            }
            i += 1;
        }
        let name = self.product(product);
        for r in &seen {
            self.rep_at(*r, place, name.as_ref(), 0);
        }
        for (down, usage) in t.kids.get(&product).into_iter().flatten() {
            let at = t
                .placed
                .get(usage)
                .and_then(|rel| self.joint(*rel, &own, t.reps.get(down)))
                .unwrap_or(Place::SAME);
            self.product_at(t, *down, &place.after(&at), depth + 1);
        }
    }

    /// 装配关系里写的位置：从下级的坐标到上级的坐标。
    fn joint(&self, rel: u64, up: &[u64], down: Option<&Vec<u64>>) -> Option<Place> {
        let f = self.f;
        let r = f.part(rel, "REPRESENTATION_RELATIONSHIP")?;
        // 合写时名字和说明在前面。
        let refs: Vec<u64> = r.iter().filter_map(Val::id).collect();
        let (&a, &b) = (refs.first()?, refs.get(1)?);
        let w = f
            .get(rel)
            .iter()
            .find(|e| e.name == "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")?
            .args
            .iter()
            .find_map(Val::id)?;
        let items: Vec<u64> = f.args(w).iter().filter_map(Val::id).collect();
        let (&i, &j) = (items.first()?, items.get(1)?);
        let (ka, kb) = (self.unit(a).length, self.unit(b).length);
        let into = |id: u64, k: f64| -> Option<Frame> {
            let g = self.frame(id)?;
            Some(Frame {
                o: g.o.map(|v| v * k),
                ..g
            })
        };
        let swapped = up.contains(&a) && !up.contains(&b)
            || down.is_some_and(|d| d.contains(&b) && !d.contains(&a));
        Some(if swapped {
            Place::of(&into(i, ka)?).after(&Place::into(&into(j, kb)?))
        } else {
            Place::of(&into(j, kb)?).after(&Place::into(&into(i, ka)?))
        })
    }

    fn unit(&self, rep: u64) -> Unit {
        if let Some(u) = self.units.borrow().get(&rep) {
            return *u;
        }
        let f = self.f;
        let mut u = PLAIN;
        let context = f
            .get(rep)
            .iter()
            .find_map(|e| e.args.iter().rev().find_map(Val::id));
        let list = context.and_then(|c| {
            f.get(c)
                .iter()
                .find(|e| e.name == "GLOBAL_UNIT_ASSIGNED_CONTEXT")
        });
        for id in list
            .into_iter()
            .flat_map(|e| e.args.iter().flat_map(Val::list))
            .filter_map(Val::id)
        {
            let k = self.measure(id, 0);
            if let Some(k) = k {
                if f.is(id, "LENGTH_UNIT") {
                    u.length = k;
                } else if f.is(id, "PLANE_ANGLE_UNIT") {
                    u.angle = k;
                }
            }
        }
        self.units.borrow_mut().insert(rep, u);
        u
    }

    /// 一个单位合多少毫米（或者弧度）。
    fn measure(&self, id: u64, depth: u32) -> Option<f64> {
        let f = self.f;
        for e in f.get(id) {
            if e.name == "SI_UNIT" {
                let n = e.args.len();
                let prefix = match e.args.get(n.checked_sub(2)?)? {
                    Val::Enum("KILO") => 1e3,
                    Val::Enum("CENTI") => 1e-2,
                    Val::Enum("DECI") => 1e-1,
                    Val::Enum("MILLI") => 1e-3,
                    Val::Enum("MICRO") => 1e-6,
                    Val::Enum("NANO") => 1e-9,
                    _ => 1.0,
                };
                return Some(if matches!(e.args[n - 1], Val::Enum("METRE")) {
                    prefix * 1e3
                } else {
                    prefix
                });
            }
            if e.name == "CONVERSION_BASED_UNIT" && depth < 8 {
                let with = e.args.iter().rev().find_map(Val::id)?;
                let m = f.get(with).iter().find(|e| e.args.len() >= 2)?;
                return Some(
                    m.args[0].num()? * m.args[1].id().and_then(|b| self.measure(b, depth + 1))?,
                );
            }
        }
        None
    }

    fn rep_at(&mut self, rep: u64, place: &Place, name: Option<&String>, depth: u32) {
        let f = self.f;
        let u = self.unit(rep);
        let Some(items) = f
            .get(rep)
            .iter()
            .find_map(|e| e.args.iter().find(|a| matches!(a, Val::List(_))))
        else {
            return;
        };
        self.at.entry(rep).or_default().push(*place);
        for id in items.list().iter().filter_map(Val::id) {
            self.item_at(id, u, place, name, depth);
        }
    }

    /// 画在零件旁边的尺寸、公差和文字（AP242、AP203e2 的图形标注）：引线、框和笔画。
    fn remarks(&mut self) {
        let f = self.f;
        // 标注所在的图样 → 它说的是哪个形状。
        let mut of: HashMap<u64, Vec<u64>> = HashMap::new();
        for id in f.kind("MECHANICAL_DESIGN_AND_DRAUGHTING_RELATIONSHIP") {
            let refs: Vec<u64> = f.args(id).iter().filter_map(Val::id).collect();
            if let [a, b, ..] = refs[..] {
                of.entry(a).or_default().push(b);
            }
        }
        let mut seen = HashSet::new();
        let models: Vec<u64> = f.kind("DRAUGHTING_MODEL").collect();
        let mut letters = 0;
        for model in models {
            let u = self.unit(model);
            let list = f.get(model).iter().flat_map(|e| &e.args);
            let mut todo: Vec<u64> = list
                .flat_map(|a| a.list().iter().filter_map(Val::id))
                .collect();
            let mut shape = Shape::default();
            let mut i = 0;
            while let Some(id) = todo.get(i).copied() {
                i += 1;
                if !seen.insert(id) || todo.len() > 1_000_000 {
                    continue;
                }
                let is = |end: &str| f.get(id).iter().any(|e| e.name.ends_with(end));
                if is("CALLOUT") || is("ANNOTATION_PLANE") {
                    let list = f.get(id).iter().flat_map(|e| &e.args);
                    todo.extend(list.flat_map(|a| a.list().iter().filter_map(Val::id)));
                } else if is("TEXT_OCCURRENCE") {
                    letters += 1;
                } else if ["OCCURRENCE", "_CURVE", "TERMINATOR"].iter().any(|n| is(n)) {
                    let ink = ink(f, id, 0);
                    let own = f.get(id);
                    let own = own.iter().find(|e| e.name == "STYLED_ITEM").or(own.first());
                    let item = own.and_then(|e| e.args.iter().find_map(Val::id));
                    if let Some(item) = item {
                        self.strokes(item, u, ink, &mut shape, 0);
                    }
                }
            }
            if shape.is_empty() {
                continue;
            }
            let mut at = of.get(&model).into_iter().flatten();
            let at = at.find_map(|r| self.at.get(r)).cloned();
            self.m.remarks.push((
                shape,
                at.unwrap_or_else(|| vec![Place::SAME])
                    .iter()
                    .map(|p| p.after(&Place::scale(u.length)))
                    .collect(),
            ));
        }
        if letters > 0 {
            let told = tf!("{n} 处文字标注未显示", n = letters);
            self.m.notes.push(crate::partial::own(told));
        }
    }

    /// 一处标注的笔画：曲线、折线，和填满的字。
    fn strokes(&mut self, id: u64, u: Unit, ink: Option<Colour>, out: &mut Shape, depth: u32) {
        let f = self.f;
        if depth > 8 {
            return;
        }
        let from = (out.lines.len(), out.ready.len());
        for e in f.get(id) {
            match e.name {
                "TESSELLATED_CURVE_SET" => out.lines.extend(chains(f, &e.args, ink)),
                n if n.contains("TRIANGULATED") => {
                    let own = triangles(f, &e.args, n.starts_with("COMPLEX"));
                    out.ready.extend(own.map(|p| (p, ink)));
                }
                "GEOMETRIC_SET"
                | "GEOMETRIC_CURVE_SET"
                | "ANNOTATION_FILL_AREA"
                | "TESSELLATED_GEOMETRIC_SET" => {
                    let list = e
                        .args
                        .iter()
                        .flat_map(|a| a.list().iter().filter_map(Val::id));
                    list.for_each(|r| self.strokes(r, u, ink, out, depth + 1));
                }
                "REPOSITIONED_TESSELLATED_ITEM" | "REPOSITIONED_TESSELLATED_GEOMETRIC_SET" => {}
                "CARTESIAN_POINT" => {}
                _ if f.get(id).len() == 1 => {
                    let line = self.curve(id, u, 0).and_then(|c| c.whole());
                    out.lines.extend(line.map(|l| (l, ink)));
                }
                _ => {}
            }
        }
        // 挪过位置的：里面的坐标是在自己的那块平面上写的。
        let moved = f
            .get(id)
            .iter()
            .find(|e| e.name.starts_with("REPOSITIONED"));
        let to = moved.and_then(|e| e.args.iter().rev().find_map(Val::id));
        if let Some(g) = to.and_then(|a| self.frame(a)) {
            let to = Place::of(&g);
            for (l, _) in &mut out.lines[from.0..] {
                l.iter_mut().for_each(|p| *p = to.at(*p));
            }
            for (p, _) in &mut out.ready[from.1..] {
                p.at.iter_mut().for_each(|q| *q = to.at(*q));
                p.normal.iter_mut().for_each(|n| *n = to.turn_normal(*n));
            }
        }
    }

    fn item_at(&mut self, id: u64, u: Unit, place: &Place, name: Option<&String>, depth: u32) {
        let f = self.f;
        if f.is(id, "MAPPED_ITEM") {
            if depth > 40 {
                return;
            }
            let a = f.part(id, "MAPPED_ITEM").unwrap_or(&[]);
            let (Some(map), Some(to)) = (a.first().and_then(Val::id), a.get(1).and_then(Val::id))
            else {
                return;
            };
            let m = f.args(map);
            let (Some(from), Some(rep)) = (m.first().and_then(Val::id), m.get(1).and_then(Val::id))
            else {
                return;
            };
            let k = self.unit(rep).length;
            let scaled = |g: Frame, k: f64| Frame {
                o: g.o.map(|v| v * k),
                ..g
            };
            let (Some(from), Some(to)) = (self.frame(from), self.frame(to)) else {
                return;
            };
            let at = place
                .after(&Place::of(&scaled(to, u.length)))
                .after(&Place::into(&scaled(from, k)));
            return self.rep_at(rep, &at, name, depth + 1);
        }
        if let Some(s) = self.shape(id, u) {
            let place = place.after(&Place::scale(u.length));
            self.m.uses.push(Use {
                shape: s,
                place,
                colour: self.colours.get(&id).copied(),
                name: name.cloned(),
            });
        }
    }

    fn shape(&mut self, id: u64, u: Unit) -> Option<usize> {
        if let Some(s) = self.shapes.get(&id) {
            return *s;
        }
        let mut s = Shape::default();
        self.collect(id, u, false, None, &mut s, 0);
        let n = (!s.is_empty()).then(|| {
            self.m.shapes.push(s);
            self.m.shapes.len() - 1
        });
        self.shapes.insert(id, n);
        n
    }

    /// 把实体、壳、面集合里的面都收进来。
    fn collect(
        &mut self,
        id: u64,
        u: Unit,
        flip: bool,
        colour: Option<Colour>,
        out: &mut Shape,
        depth: u32,
    ) {
        if depth > 12 {
            return;
        }
        let f = self.f;
        let colour = self.colours.get(&id).copied().or(colour);
        let Some(e) = f.get(id).iter().find(|e| {
            matches!(
                e.name,
                "ADVANCED_FACE"
                    | "FACE_SURFACE"
                    | "FACE"
                    | "CONNECTED_FACE_SET"
                    | "ORIENTED_CLOSED_SHELL"
                    | "ORIENTED_OPEN_SHELL"
                    | "CURVE_BOUNDED_SURFACE"
                    | "RECTANGULAR_TRIMMED_SURFACE"
                    | "COMPLEX_TRIANGULATED_SURFACE_SET"
            ) || DRAWN.contains(&e.name)
        }) else {
            // 剩下的只可能是线。
            let line = if f.is(id, "EDGE_CURVE") {
                self.edge(id, u)
            } else {
                self.curve(id, u, 0).and_then(|c| c.whole())
            };
            out.lines.extend(line.map(|l| (l, colour)));
            return;
        };
        match e.name {
            "ADVANCED_FACE" | "FACE_SURFACE" | "FACE" => match self.face(id, u, flip) {
                Some(face) => out.faces.push((face, colour)),
                None => self.missed += 1,
            },
            "ORIENTED_CLOSED_SHELL" | "ORIENTED_OPEN_SHELL" => {
                let back = !e.args.last().is_none_or(Val::yes);
                if let Some(s) = e.args.iter().find_map(Val::id) {
                    self.collect(s, u, flip != back, colour, out, depth + 1);
                }
            }
            "CURVE_BOUNDED_SURFACE" | "RECTANGULAR_TRIMMED_SURFACE" => match self.bounded(id, u) {
                Some(face) => out.faces.push((face, colour)),
                None => self.missed += 1,
            },
            n if n.contains("TRIANGULATED") => {
                if let Some(p) = triangles(f, &e.args, n.starts_with("COMPLEX")) {
                    out.ready.push((p, colour));
                }
            }
            _ => {
                let mut list = vec![];
                e.args
                    .iter()
                    .for_each(|a| a.each_ref(&mut |r| list.push(r)));
                for r in list {
                    self.collect(r, u, flip, colour, out, depth + 1);
                }
            }
        }
    }

    fn face(&self, id: u64, u: Unit, flip: bool) -> Option<Face> {
        let f = self.f;
        let part = |name| f.part(id, name);
        // 合写的面：边界在 FACE 里，曲面在 FACE_SURFACE 里。
        let (bounds, surface, same) = if let [e] = f.get(id) {
            (
                e.args.get(1)?,
                e.args.get(2).and_then(Val::id),
                e.args.get(3).is_none_or(Val::yes),
            )
        } else {
            let s = part("FACE_SURFACE")?;
            (
                part("FACE")?.first()?,
                s.first().and_then(Val::id),
                s.get(1).is_none_or(Val::yes),
            )
        };
        let mut loops = vec![];
        for b in bounds.list().iter().filter_map(Val::id) {
            let a = f.args(b);
            let l = a.get(1)?.id()?;
            if f.is(l, "VERTEX_LOOP") {
                continue;
            }
            let mut p = self.ring(l, u)?;
            if !a.get(2).is_none_or(Val::yes) {
                p.reverse();
            }
            if p.len() > 1 {
                loops.push(p);
            }
        }
        // 只有多边形、没写曲面的：就是平面。
        let (s, back) = match surface {
            Some(s) => self.surface(s, u, 0)?,
            None => (Surface::Plane(flat(loops.first()?)?), false),
        };
        let size = loops
            .iter()
            .flatten()
            .map(|p| dist(*p, loops[0][0]))
            .fold(0.0, f64::max);
        (size > 0.0 || loops.is_empty()).then(|| Face {
            surface: Arc::new(s),
            loops,
            flip: (!same != back) != flip,
        })
    }

    /// 一圈边界的点。
    fn ring(&self, id: u64, u: Unit) -> Option<Vec<P>> {
        let f = self.f;
        let list = f.args(id).get(1)?.list();
        let mut out: Vec<P> = vec![];
        if f.is(id, "POLY_LOOP") {
            for p in list {
                out.push(self.point(p.id()?)?);
            }
        } else {
            for e in list.iter().filter_map(Val::id) {
                let a = f.args(e);
                let mut p = self.edge(a.get(3)?.id()?, u)?;
                if !a.get(4)?.yes() {
                    p.reverse();
                }
                // 前一条的末尾就是这一条的开头。
                if !out.is_empty() {
                    p.remove(0);
                }
                out.append(&mut p);
            }
            if out.len() > 1 {
                out.pop();
            }
        }
        out.dedup();
        Some(out)
    }

    fn edge(&self, id: u64, u: Unit) -> Option<Vec<P>> {
        let f = self.f;
        let a = f.args(id);
        let vertex = |i: usize| self.point(f.args(a.get(i)?.id()?).get(1)?.id()?);
        let (s, e) = (vertex(1)?, vertex(2)?);
        let c = self.curve(a.get(3)?.id()?, u, 0)?;
        let tol = self.fine(&c, dist(s, e));
        Some(c.edge(
            s,
            e,
            a.get(4).is_none_or(Val::yes),
            tol,
            super::TURN,
            if self.dense.contains(&id) { 12 } else { 1 },
        ))
    }

    /// 边分得多细：照曲线自己的大小，两边的面用同一份折线，拼起来没有缝。
    fn fine(&self, c: &Curve, chord: f64) -> f64 {
        let size = match c {
            Curve::Round { a, b, .. } => a.max(*b),
            // 整条曲线可能比用到的那一段长得多。
            _ if chord > 0.0 => chord.max(c.size() * 0.1),
            _ => c.size(),
        };
        size.max(1e-9) * super::FINE
    }

    fn point(&self, id: u64) -> Option<P> {
        let l = self.f.part(id, "CARTESIAN_POINT")?.first()?.list();
        let at = |i: usize| l.get(i).and_then(Val::num);
        Some([at(0)?, at(1)?, at(2).unwrap_or(0.0)])
    }

    fn direction(&self, id: u64) -> Option<P> {
        let l = self.f.part(id, "DIRECTION")?.first()?.list();
        let at = |i: usize| l.get(i).and_then(Val::num);
        unit([at(0)?, at(1)?, at(2).unwrap_or(0.0)])
    }

    fn frame(&self, id: u64) -> Option<Frame> {
        let a = self.f.args(id);
        let dir = |i: usize| a.get(i).and_then(Val::id).and_then(|d| self.direction(d));
        let o = self.point(a.get(1)?.id()?)?;
        match self.f.name(id) {
            "AXIS2_PLACEMENT_3D" => Frame::new(o, dir(2).unwrap_or([0.0, 0.0, 1.0]), dir(3)),
            "AXIS1_PLACEMENT" => Frame::new(o, dir(2).unwrap_or([0.0, 0.0, 1.0]), None),
            "AXIS2_PLACEMENT_2D" => Frame::new(o, [0.0, 0.0, 1.0], dir(2)),
            _ => None,
        }
    }

    fn curve(&self, id: u64, u: Unit, depth: u32) -> Option<Curve> {
        if depth > 12 {
            return None;
        }
        let f = self.f;
        let a = f.args(id);
        let num = |i: usize| a.get(i).and_then(Val::num);
        let sub_curve = |i: usize| self.curve(a.get(i)?.id()?, u, depth + 1);
        Some(match f.name(id) {
            "LINE" => {
                let v = f.args(a.get(2)?.id()?);
                let d = self.direction(v.get(1)?.id()?)?;
                let k = v
                    .get(2)
                    .and_then(Val::num)
                    .filter(|k| *k > 0.0)
                    .unwrap_or(1.0);
                Curve::Line {
                    o: self.point(a.get(1)?.id()?)?,
                    d: d.map(|x| x * k),
                }
            }
            "CIRCLE" => Curve::Round {
                f: self.frame(a.get(1)?.id()?)?,
                a: num(2)?,
                b: num(2)?,
            },
            "ELLIPSE" => Curve::Round {
                f: self.frame(a.get(1)?.id()?)?,
                a: num(2)?,
                b: num(3)?,
            },
            "PARABOLA" => Curve::Parabola {
                f: self.frame(a.get(1)?.id()?)?,
                a: num(2)?,
            },
            "HYPERBOLA" => Curve::Hyperbola {
                f: self.frame(a.get(1)?.id()?)?,
                a: num(2)?,
                b: num(3)?,
            },
            "POLYLINE" => {
                let p = a
                    .get(1)?
                    .list()
                    .iter()
                    .map(|p| self.point(p.id()?))
                    .collect::<Option<Vec<_>>>()?;
                (p.len() > 1).then_some(Curve::Poly(p))?
            }
            "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" | "BOUNDED_SURFACE_CURVE" => {
                sub_curve(1)?
            }
            "TRIMMED_CURVE" => {
                let c = sub_curve(1)?;
                let turn = if matches!(c, Curve::Round { .. }) {
                    u.angle
                } else {
                    1.0
                };
                let end = |i: usize| -> Option<f64> {
                    let l = a.get(i)?.list();
                    l.iter()
                        .find_map(|v| {
                            if let Val::Typed(v) = v {
                                Some(v.first()?.num()? * turn)
                            } else {
                                None
                            }
                        })
                        .or_else(|| Some(c.find(self.point(l.iter().find_map(Val::id)?)?)))
                };
                let (mut s, mut e) = (end(2)?, end(3)?);
                let forward = a.get(4).is_none_or(Val::yes);
                if let Some(p) = c.period() {
                    if forward && e <= s {
                        e += p * ((s - e) / p + 1e-9).ceil().max(1.0);
                    } else if !forward && s <= e {
                        s += p * ((e - s) / p + 1e-9).ceil().max(1.0);
                    }
                }
                Curve::Chain(vec![(c, s, e)])
            }
            "COMPOSITE_CURVE"
            | "COMPOSITE_CURVE_ON_SURFACE"
            | "BOUNDARY_CURVE"
            | "OUTER_BOUNDARY_CURVE" => {
                let mut o = vec![];
                for s in a.get(1)?.list().iter().filter_map(Val::id) {
                    let s = f.args(s);
                    let c = self.curve(s.get(2)?.id()?, u, depth + 1)?;
                    let (x, y) = c.range()?;
                    o.push(if s.get(1).is_none_or(Val::yes) {
                        (c, x, y)
                    } else {
                        (c, y, x)
                    });
                }
                (!o.is_empty()).then_some(Curve::Chain(o))?
            }
            _ => self.spline(id)?,
        })
    }

    fn spline(&self, id: u64) -> Option<Curve> {
        let f = self.f;
        let (base, own) = [
            ("B_SPLINE_CURVE_WITH_KNOTS", 5),
            ("B_SPLINE_CURVE", 0),
            ("QUASI_UNIFORM_CURVE", 0),
            ("UNIFORM_CURVE", 0),
            ("BEZIER_CURVE", 0),
        ]
        .into_iter()
        .find_map(|(n, skip)| Some((f.part(id, n)?, (n, skip))))?;
        let base = if f.get(id).len() > 1 {
            f.part(id, "B_SPLINE_CURVE")?
        } else {
            base
        };
        let p = base.first()?.num()? as usize;
        let points = base
            .get(1)?
            .list()
            .iter()
            .map(|v| self.point(v.id()?))
            .collect::<Option<Vec<_>>>()?;
        let k = if own.0 == "B_SPLINE_CURVE_WITH_KNOTS" {
            let a = f.part(id, own.0)?;
            let a = if f.get(id).len() > 1 {
                a
            } else {
                a.get(own.1..)?
            };
            knots(a.first()?, a.get(1)?)?
        } else {
            spread(f, id, "CURVE", p, points.len())?
        };
        let w = f.part(id, "RATIONAL_B_SPLINE_CURVE").map(|a| {
            a.first()
                .into_iter()
                .flat_map(Val::list)
                .filter_map(Val::num)
                .collect::<Vec<_>>()
        });
        Some(Curve::Spline(Spline::new(p, k, &points, w.as_deref())?))
    }

    /// 曲面，和它的朝向是否与定义相反。
    fn surface(&self, id: u64, u: Unit, depth: u32) -> Option<(Surface, bool)> {
        if depth > 12 {
            return None;
        }
        let f = self.f;
        let a = f.args(id);
        let num = |i: usize| a.get(i).and_then(Val::num);
        let frame = || self.frame(a.get(1)?.id()?);
        let s = match f.name(id) {
            "PLANE" => Surface::Plane(frame()?),
            "CYLINDRICAL_SURFACE" => Surface::Cylinder(frame()?, num(2)?),
            "CONICAL_SURFACE" => Surface::Cone(frame()?, num(2)?, (num(3)? * u.angle).tan()),
            "SPHERICAL_SURFACE" => Surface::Sphere(frame()?, num(2)?),
            "TOROIDAL_SURFACE" | "DEGENERATE_TOROIDAL_SURFACE" => {
                Surface::Torus(frame()?, num(2)?, num(3)?)
            }
            "SURFACE_OF_LINEAR_EXTRUSION" => {
                let v = f.args(a.get(2)?.id()?);
                Surface::pull(
                    self.curve(a.get(1)?.id()?, u, depth)?,
                    self.direction(v.get(1)?.id()?)?,
                )?
            }
            "SURFACE_OF_REVOLUTION" => {
                let axis = self.frame(a.get(2)?.id()?)?;
                return Surface::spin(self.curve(a.get(1)?.id()?, u, depth)?, axis.o, axis.z);
            }
            "OFFSET_SURFACE" => {
                let (s, back) = self.surface(a.get(1)?.id()?, u, depth + 1)?;
                let d = num(2)?;
                return Some((
                    Surface::Offset(Box::new(s), if back { -d } else { d }),
                    back,
                ));
            }
            "RECTANGULAR_TRIMMED_SURFACE" | "CURVE_BOUNDED_SURFACE" | "ORIENTED_SURFACE" => {
                return self.surface(a.get(1)?.id()?, u, depth + 1);
            }
            _ => Surface::Sheet(self.sheet(id)?),
        };
        Some((s, false))
    }

    fn sheet(&self, id: u64) -> Option<Sheet> {
        let f = self.f;
        let many = f.get(id).len() > 1;
        let named = [
            "B_SPLINE_SURFACE_WITH_KNOTS",
            "B_SPLINE_SURFACE",
            "QUASI_UNIFORM_SURFACE",
            "UNIFORM_SURFACE",
            "BEZIER_SURFACE",
        ]
        .into_iter()
        .find(|n| f.is(id, n))?;
        let base = f.part(id, if many { "B_SPLINE_SURFACE" } else { named })?;
        let p = [base.first()?.num()? as usize, base.get(1)?.num()? as usize];
        let rows = base.get(2)?.list();
        let n = [rows.len(), rows.first()?.list().len()];
        let points = rows
            .iter()
            .flat_map(Val::list)
            .map(|v| self.point(v.id()?))
            .collect::<Option<Vec<_>>>()?;
        let k = if named == "B_SPLINE_SURFACE_WITH_KNOTS" {
            let a = f.part(id, named)?;
            let a = if many { a } else { a.get(7..)? };
            [knots(a.first()?, a.get(2)?)?, knots(a.get(1)?, a.get(3)?)?]
        } else {
            [
                spread(f, id, "SURFACE", p[0], n[0])?,
                spread(f, id, "SURFACE", p[1], n[1])?,
            ]
        };
        let w = f.part(id, "RATIONAL_B_SPLINE_SURFACE").map(|a| {
            a.first()
                .into_iter()
                .flat_map(Val::list)
                .flat_map(Val::list)
                .filter_map(Val::num)
                .collect::<Vec<_>>()
        });
        Sheet::new(p, k, n, &points, w.as_deref())
    }

    /// 不属于实体、单独裁出来的一块面。
    fn bounded(&self, id: u64, u: Unit) -> Option<Face> {
        let f = self.f;
        let a = f.args(id);
        let (s, flip) = self.surface(a.get(1)?.id()?, u, 0)?;
        let mut loops = vec![];
        if f.is(id, "RECTANGULAR_TRIMMED_SURFACE") {
            let turn = |i: usize| {
                if s.period(i)
                    .is_some_and(|p| (p - std::f64::consts::TAU).abs() < 1e-9)
                {
                    u.angle
                } else {
                    1.0
                }
            };
            let v = [2, 3, 4, 5].map(|i| a.get(i).and_then(Val::num));
            let (x, y, z, w) = (
                v[0]? * turn(0),
                v[1]? * turn(0),
                v[2]? * turn(1),
                v[3]? * turn(1),
            );
            let side = |a: [f64; 2], b: [f64; 2]| {
                (0..24)
                    .map(move |i| f64::from(i) / 24.0)
                    .map(move |k| [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k])
            };
            let path = side([x, z], [y, z])
                .chain(side([y, z], [y, w]))
                .chain(side([y, w], [x, w]))
                .chain(side([x, w], [x, z]));
            let mut p: Vec<P> = path.map(|t| s.at(t[0], t[1])).collect();
            p.dedup_by(|a, b| dist(*a, *b) < 1e-12);
            loops.push(p);
        } else {
            for b in a.get(2)?.list().iter().filter_map(Val::id) {
                let c = self.curve(b, u, 0)?;
                let (x, y) = c.range()?;
                let size = dist(c.at(x), c.at(f64::midpoint(x, y)));
                let mut p: Vec<P> = c
                    .walk(x, y, size * super::FINE, super::TURN)
                    .into_iter()
                    .map(|t| c.at(t))
                    .collect();
                p.pop();
                loops.push(p);
            }
        }
        Some(Face {
            surface: Arc::new(s),
            loops,
            flip,
        })
    }
}

fn dense(f: &File) -> HashSet<u64> {
    let mut o = HashSet::new();
    for (id, e) in f.all() {
        let [e] = e else { continue };
        if !matches!(e.name, "ADVANCED_FACE" | "FACE_SURFACE") {
            continue;
        }
        let Some(s) = e.args.get(2).and_then(Val::id) else {
            continue;
        };
        if matches!(
            f.name(s),
            "PLANE"
                | "CYLINDRICAL_SURFACE"
                | "CONICAL_SURFACE"
                | "SPHERICAL_SURFACE"
                | "TOROIDAL_SURFACE"
                | "SURFACE_OF_LINEAR_EXTRUSION"
        ) {
            continue;
        }
        for b in f
            .args(id)
            .get(1)
            .into_iter()
            .flat_map(Val::list)
            .filter_map(Val::id)
        {
            let Some(l) = f.args(b).get(1).and_then(Val::id) else {
                continue;
            };
            for u in f
                .args(l)
                .get(1)
                .into_iter()
                .flat_map(Val::list)
                .filter_map(Val::id)
            {
                o.extend(f.args(u).get(3).and_then(Val::id));
            }
        }
    }
    o
}

struct Tree {
    reps: HashMap<u64, Vec<u64>>,
    same: HashMap<u64, Vec<u64>>,
    kids: HashMap<u64, Vec<(u64, u64)>>,
    placed: HashMap<u64, u64>,
}

/// 多边形所在的平面。
fn flat(p: &[P]) -> Option<Frame> {
    let mut n = [0.0; 3];
    for i in 0..p.len() {
        let c = cross(sub(p[i], p[0]), sub(p[(i + 1) % p.len()], p[0]));
        n = [n[0] + c[0], n[1] + c[1], n[2] + c[2]];
    }
    Frame::new(p[0], n, Some(sub(p[1], p[0]))).filter(|f| len(f.z) > 0.0 && dot(f.z, n) > 0.0)
}

fn knots(count: &Val, at: &Val) -> Option<Vec<f64>> {
    let mut o = vec![];
    for (n, k) in count.list().iter().zip(at.list()) {
        let n = n.num()? as usize;
        if n > 1000 {
            return None;
        }
        o.extend(std::iter::repeat_n(k.num()?, n));
    }
    Some(o)
}

/// 没写节点的样条，按种类补上。
fn spread(f: &File, id: u64, what: &str, p: usize, n: usize) -> Option<Vec<f64>> {
    let is = |k: &str| f.is(id, &format!("{k}_{what}"));
    if n <= p {
        return None;
    }
    if is("UNIFORM") {
        return Some((0..=n + p).map(|i| i as f64 - p as f64).collect());
    }
    // 贝塞尔的每段各用 p 个点，中间的节点重 p 次；其余的两头重，中间均匀。
    let each = if is("BEZIER") { p } else { 1 };
    let mut o = vec![0.0; p + 1];
    let inner = (n - p - 1) / each;
    o.extend((1..=inner).flat_map(|i| std::iter::repeat_n(i as f64, each)));
    o.extend(vec![inner as f64 + 1.0; p + 1]);
    (o.len() == n + p + 1).then_some(o)
}

/// 已经分好的三角形（AP242）。
fn triangles(f: &File, a: &[Val], strips: bool) -> Option<Patch> {
    let numbers = |v: &Val| v.list().iter().filter_map(Val::num).collect::<Vec<_>>();
    let coords = f.args(a.iter().find_map(Val::id)?);
    let points: Vec<P> = coords
        .get(2)?
        .list()
        .iter()
        .map(|p| numbers(p).try_into().ok())
        .collect::<Option<_>>()?;
    let lists: Vec<&Val> = a.iter().filter(|v| matches!(v, Val::List(_))).collect();
    // 法线、点的编号、三角形（或者带子和扇子）依次排着。
    let tail = if strips { 2 } else { 1 };
    let (pick, shapes) = (
        lists.get(lists.len().checked_sub(tail + 1)?)?,
        &lists[lists.len() - tail..],
    );
    let pick = numbers(pick);
    let normals: Vec<Vec<f64>> = lists.first()?.list().iter().map(numbers).collect();
    let real = |i: f64| -> Option<u32> {
        let i = i as usize;
        let i = if pick.is_empty() {
            i
        } else {
            *pick.get(i.checked_sub(1)?)? as usize
        };
        (1..=points.len()).contains(&i).then(|| i as u32 - 1)
    };
    let mut tri: Vec<[f64; 3]> = vec![];
    for (n, s) in shapes.iter().enumerate() {
        for t in s.list().iter().map(numbers) {
            if !strips {
                tri.push(t.try_into().ok()?);
            } else if n == 0 {
                tri.extend(t.windows(3).enumerate().map(|(i, w)| {
                    if i % 2 == 0 {
                        [w[0], w[1], w[2]]
                    } else {
                        [w[1], w[0], w[2]]
                    }
                }));
            } else {
                tri.extend(t.windows(2).skip(1).map(|w| [t[0], w[0], w[1]]));
            }
        }
    }
    let mut p = Patch::default();
    for t in tri {
        let v = t.map(real);
        let [Some(a), Some(b), Some(c)] = v else {
            continue;
        };
        let q = [a, b, c].map(|i| points[i as usize]);
        let Some(face) = unit(cross(sub(q[1], q[0]), sub(q[2], q[0]))) else {
            continue;
        };
        let from = p.at.len() as u32;
        for (i, q) in q.into_iter().enumerate() {
            p.at.push(q);
            // 法线一个点一个时才对得上号，否则用三角形自己的。
            let own = (normals.len() == pick.len().max(1) && normals.len() > 1)
                .then(|| normals.get(t[i] as usize - 1))
                .flatten();
            p.normal.push(
                own.and_then(|n| <P>::try_from(n.clone()).ok())
                    .and_then(unit)
                    .unwrap_or(face),
            );
        }
        p.tri.push([from, from + 1, from + 2]);
    }
    (!p.tri.is_empty()).then_some(p)
}

/// 分好的折线（AP242）：点的坐标，再是一条条线经过哪几个点。
fn chains<'a>(
    f: &'a File,
    a: &'a [Val],
    ink: Option<Colour>,
) -> impl Iterator<Item = (Vec<P>, Option<Colour>)> + 'a {
    let coords = a.iter().find_map(Val::id).map(|id| f.args(id));
    let points = coords.and_then(|c| c.iter().find(|v| !v.list().is_empty()));
    let points: Vec<Option<P>> = (points.map(Val::list).unwrap_or_default().iter())
        .map(|p| {
            let own: Vec<f64> = p.list().iter().filter_map(Val::num).collect();
            own.try_into().ok()
        })
        .collect();
    let lines = a.iter().find(|v| !v.list().is_empty());
    let lines = lines.map(Val::list).unwrap_or_default().iter();
    lines.filter_map(move |l| {
        let own = l.list().iter().filter_map(Val::num);
        let own = own.filter_map(|i| *points.get((i as usize).checked_sub(1)?)?);
        let own: Vec<P> = own.collect();
        (own.len() > 1).then_some((own, ink))
    })
}

/// 标注的颜色：线的、面的、字的都算。
fn ink(f: &File, id: u64, depth: u32) -> Option<Colour> {
    if depth > 10 {
        return None;
    }
    for e in f.get(id) {
        if matches!(e.name, "COLOUR_RGB" | "DRAUGHTING_PRE_DEFINED_COLOUR") {
            return shade(f, id, 0);
        }
        // 最后一项是图形本身，样式都在列表里或者后面几项里。
        let top = depth == 0 && e.name.ends_with("OCCURRENCE");
        let mut refs = Vec::new();
        for a in &e.args {
            if !(top && a.id().is_some()) {
                a.each_ref(&mut |r| refs.push(r));
            }
        }
        if let Some(c) = refs.into_iter().find_map(|r| ink(f, r, depth + 1)) {
            return Some(c);
        }
    }
    None
}

/// 每个东西上的颜色。
fn colours(f: &File) -> HashMap<u64, Colour> {
    let mut o = HashMap::new();
    for (id, e) in f.all() {
        let Some(e) = e.iter().find(|e| e.name.ends_with("STYLED_ITEM")) else {
            continue;
        };
        let a = if f.get(id).len() == 1 {
            e.args.get(1..)
        } else {
            Some(&e.args[..])
        };
        let Some([styles, Val::Ref(item), ..]) = a else {
            continue;
        };
        let mut found = None;
        styles.each_ref(&mut |s| {
            if found.is_none() {
                found = shade(f, s, 0);
            }
        });
        if let Some(c) = found {
            // 后来专门改过的盖住原来的。
            if e.name == "STYLED_ITEM" {
                o.entry(*item).or_insert(c);
            } else {
                o.insert(*item, c);
            }
        }
    }
    o
}

/// 顺着样式往下找面的颜色；线的颜色不算。
fn shade(f: &File, id: u64, depth: u32) -> Option<Colour> {
    if depth > 12 {
        return None;
    }
    let mut clear = 0.0;
    for e in f.get(id) {
        match e.name {
            "COLOUR_RGB" => {
                let c: Vec<f32> = e
                    .args
                    .iter()
                    .filter_map(|v| v.num().map(|v| v as f32))
                    .collect();
                return Some([*c.first()?, *c.get(1)?, *c.get(2)?, 1.0]);
            }
            "DRAUGHTING_PRE_DEFINED_COLOUR" => {
                let Some(Val::Str(n)) = e.args.first() else {
                    return None;
                };
                let c = match *n {
                    b"red" => [1.0, 0.0, 0.0],
                    b"green" => [0.0, 1.0, 0.0],
                    b"blue" => [0.0, 0.0, 1.0],
                    b"yellow" => [1.0, 1.0, 0.0],
                    b"magenta" => [1.0, 0.0, 1.0],
                    b"cyan" => [0.0, 1.0, 1.0],
                    b"black" => [0.0, 0.0, 0.0],
                    b"white" => [1.0, 1.0, 1.0],
                    _ => return None,
                };
                return Some([c[0], c[1], c[2], 1.0]);
            }
            "CURVE_STYLE"
            | "POINT_STYLE"
            | "SURFACE_STYLE_BOUNDARY"
            | "SURFACE_STYLE_PARAMETER_LINE"
            | "TEXT_STYLE" => continue,
            _ => {}
        }
        let mut found = None;
        for a in &e.args {
            a.each_ref(&mut |r| {
                if f.is(r, "SURFACE_STYLE_TRANSPARENT") {
                    clear = f.args(r).first().and_then(Val::num).unwrap_or(0.0) as f32;
                } else if found.is_none() {
                    found = shade(f, r, depth + 1);
                }
            });
        }
        if let Some(c) = found {
            return Some([c[0], c[1], c[2], c[3] * (1.0 - clear.clamp(0.0, 0.95))]);
        }
    }
    None
}
