//! 立体的图（`Graphics3DBox`）：照文件里存的视角画成一张图，带外框、坐标轴。

use std::fmt::Write as _;

use base64::Engine as _;

use super::boxes::{self, TEXT};
use super::expr::{Ex, option};
use super::pack;
use super::plot::{Color, Pen, color, directive, marks, options};
use crate::office::xml::escape;
use crate::pixels::Rgba;

/// 三角形最多这么多。
const MOST: usize = 4_000_000;

type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: V) -> V {
    let n = dot(a, a).sqrt();
    if n > 0.0 { a.map(|v| v / n) } else { a }
}

fn along(a: V, d: V, t: f64) -> V {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

fn triple(e: &Ex) -> Option<V> {
    match e {
        Ex::List(a) => match &a[..] {
            [x, y, z] => Some([x.num()?, y.num()?, z.num()?]),
            _ => None,
        },
        Ex::Call(n, a) if &**n == "NCache" => triple(a.get(1)?),
        _ => None,
    }
}

struct Tri {
    at: [V; 3],
    color: [Color; 3],
}

#[derive(Default)]
struct Scene {
    tris: Vec<Tri>,
    lines: Vec<(V, V, Color, f64)>,
    dots: Vec<(V, Color, f64)>,
    texts: Vec<(V, String, Color, f64)>,
    lost: usize,
}

#[derive(Clone, Copy, Default)]
struct Shared<'a> {
    points: Option<&'a [Ex]>,
    colors: Option<&'a [Ex]>,
}

/// 一个角：位置，和它在共用的点里是第几个。
fn corner(e: &Ex, shared: Shared) -> Option<(V, Option<usize>)> {
    match (e, shared.points) {
        (Ex::Int(i), Some(all)) => {
            let i = usize::try_from(i - 1).ok()?;
            Some((triple(all.get(i)?)?, Some(i)))
        }
        _ => Some((triple(e)?, None)),
    }
}

/// 一串点，或者几串。
fn runs(e: &Ex, shared: Shared) -> Vec<Vec<(V, Option<usize>)>> {
    let opened = pack::open(e);
    let e = opened.as_ref().unwrap_or(e);
    if e.is("NCache") {
        return e.args().get(1).map(|e| runs(e, shared)).unwrap_or_default();
    }
    let all = e.args();
    match all.first().map(|f| corner(f, shared).is_some()) {
        None => Vec::new(),
        Some(true) => vec![all.iter().filter_map(|p| corner(p, shared)).collect()],
        Some(false) => all.iter().flat_map(|a| runs(a, shared)).collect(),
    }
}

/// 一个颜色，或者三个数。
fn shade(e: &Ex) -> Option<Color> {
    color(e).or_else(|| triple(e).map(|v| Color(v, 1.0)))
}

impl Scene {
    fn draw(&mut self, e: &Ex, pen: &mut Pen, shared: Shared, deep: usize) {
        if deep > 200 {
            return;
        }
        if let Ex::List(all) = e {
            let mut own = pen.clone();
            for k in all {
                self.draw(k, &mut own, shared, deep + 1);
            }
            return;
        }
        if directive(e, pen, 360.0) {
            return;
        }
        let Ex::Call(name, a) = e else { return };
        let Some(first) = a.first() else { return };
        let number = |i: usize, or: f64| a.get(i).and_then(Ex::num).unwrap_or(or);
        match &**name {
            "StyleBox" => {
                let mut own = pen.clone();
                for d in &a[1..] {
                    directive(d, &mut own, 360.0);
                }
                self.draw(first, &mut own, shared, deep + 1);
            }
            "GraphicsComplex3DBox" => {
                let points = pack::open(first);
                let colors = option(a, "VertexColors");
                let opened = colors.and_then(pack::open);
                let own = Shared {
                    points: Some(points.as_ref().unwrap_or(first).args()),
                    colors: opened.as_ref().or(colors).map(Ex::args),
                };
                if let Some(inner) = a.get(1) {
                    self.draw(inner, &mut pen.clone(), own, deep + 1);
                }
            }
            "Polygon3DBox" => {
                let colors = option(a, "VertexColors").map(Ex::args);
                for run in runs(first, shared) {
                    let face = pen.face.unwrap_or(pen.color);
                    let paint = |i: usize| match (colors, run[i].1, shared.colors) {
                        (Some(c), _, _) => c.get(i).and_then(shade).unwrap_or(face),
                        (_, Some(n), Some(c)) => c.get(n).and_then(shade).unwrap_or(face),
                        _ => face,
                    };
                    let points: Vec<V> = run.iter().map(|p| p.0).collect();
                    let paints: Vec<Color> = (0..run.len()).map(paint).collect();
                    self.face(&points, &paints, pen);
                }
            }
            "PolyhedronBox" => {
                let own = Shared {
                    points: Some(first.args()),
                    ..shared
                };
                let faces = a.get(1).map(|f| runs(f, own)).unwrap_or_default();
                for run in faces {
                    let points: Vec<V> = run.iter().map(|p| p.0).collect();
                    self.solid(&points, pen);
                }
            }
            "Line3DBox" => {
                for run in runs(first, shared) {
                    for w in run.windows(2) {
                        self.lines.push((w[0].0, w[1].0, pen.color, pen.width));
                    }
                }
            }
            "Arrow3DBox" => {
                let inner = match first {
                    Ex::Call(_, a) => a.first().unwrap_or(first),
                    e => e,
                };
                for run in runs(inner, shared) {
                    for w in run.windows(2) {
                        self.lines
                            .push((w[0].0, w[1].0, pen.color, pen.width.max(1.5)));
                    }
                    if let [.., (a, _), (b, _)] = run[..] {
                        let back = sub(a, b);
                        let len = dot(back, back).sqrt();
                        let from = along(b, back, (0.12 * len).min(len) / len.max(1e-9));
                        self.cone(from, b, len * 0.04, 0.0, pen);
                    }
                }
            }
            "TubeBox" => {
                let r = number(1, 0.02);
                let inner = match first {
                    Ex::Call(_, a) => a.first().unwrap_or(first),
                    e => e,
                };
                for run in runs(inner, shared) {
                    for w in run.windows(2) {
                        self.cone(w[0].0, w[1].0, r, r, pen);
                    }
                }
            }
            "Point3DBox" => {
                let all = match corner(first, shared) {
                    Some(p) => vec![p],
                    None => runs(first, shared).concat(),
                };
                let color = pen.face.unwrap_or(pen.color);
                self.dots.extend(all.iter().map(|p| (p.0, color, pen.dot)));
            }
            "SphereBox" | "BallBox" => {
                let all = match corner(first, shared) {
                    Some(p) => vec![p],
                    None => runs(first, shared).concat(),
                };
                for (i, p) in all.iter().enumerate() {
                    let r = match a.get(1) {
                        Some(Ex::List(l)) => l.get(i).and_then(Ex::num).unwrap_or(1.0),
                        _ => number(1, 1.0),
                    };
                    // 球多的时候画得粗一些。
                    self.ball(p.0, r, if all.len() > 200 { 8 } else { 24 }, pen);
                }
            }
            "CuboidBox" => {
                let from = corner(first, shared).map_or([0.0; 3], |p| p.0);
                let to = a.get(1).and_then(|p| corner(p, shared));
                let to = to.map_or(from.map(|v| v + 1.0), |p| p.0);
                for face in CUBE_FACES {
                    let points = face.map(|c| cube_corner(from, to, c));
                    self.solid(&points, pen);
                }
            }
            "CylinderBox" | "ConeBox" => {
                let r = number(1, 1.0);
                for run in runs(first, shared) {
                    for w in run.chunks(2) {
                        if let [a, b] = w {
                            let top = if &**name == "ConeBox" { 0.0 } else { r };
                            self.cone(a.0, b.0, r, top, pen);
                        }
                    }
                }
            }
            "Inset3DBox" | "Text3DBox" => {
                let at = a.get(1).and_then(|p| corner(p, shared));
                let words = boxes::linear(first, &TEXT);
                match at {
                    Some(at) if !words.trim().is_empty() => {
                        self.texts.push((at.0, words, pen.color, pen.size));
                    }
                    _ => {}
                }
            }
            "PaneSelectorBox" => {
                let picked = boxes::shown(e).into_owned();
                if &picked != e {
                    self.draw(&picked, pen, shared, deep + 1);
                }
            }
            "Raster3DBox" | "BSplineSurface3DBox" | "FilledCurve3DBox" => self.lost += 1,
            n if n.ends_with("Box") => match first {
                Ex::Call(..) => self.draw(first, pen, shared, deep + 1),
                Ex::List(l) if !l.first().is_some_and(|f| f.num().is_some()) => {
                    self.draw(first, pen, shared, deep + 1);
                }
                _ => self.lost += 1,
            },
            _ => {}
        }
    }

    fn solid(&mut self, points: &[V], pen: &Pen) {
        let face = pen.face.unwrap_or(pen.color);
        self.face(points, &vec![face; points.len()], pen);
    }

    /// 一个面，连同它的边。
    fn face(&mut self, p: &[V], c: &[Color], pen: &Pen) {
        for i in 1..p.len().saturating_sub(1) {
            if self.tris.len() < MOST {
                self.tris.push(Tri {
                    at: [p[0], p[i], p[i + 1]],
                    color: [c[0], c[i], c[i + 1]],
                });
            }
        }
        if let Some((edge, width)) = pen.edge {
            for i in 0..p.len() {
                self.lines.push((p[i], p[(i + 1) % p.len()], edge, width));
            }
        }
    }

    fn ball(&mut self, at: V, r: f64, n: usize, pen: &Pen) {
        let bare = Pen {
            edge: None,
            ..pen.clone()
        };
        let on = |i: usize, j: usize| {
            let (a, b) = (
                std::f64::consts::TAU * i as f64 / n as f64,
                std::f64::consts::PI * j as f64 / (n / 2) as f64,
            );
            along(at, [b.sin() * a.cos(), b.sin() * a.sin(), b.cos()], r)
        };
        for j in 0..n / 2 {
            for i in 0..n {
                self.solid(
                    &[on(i, j), on(i, j + 1), on(i + 1, j + 1), on(i + 1, j)],
                    &bare,
                );
            }
        }
    }

    /// 从 `a` 到 `b` 的圆台，两头的半径各写各的。
    fn cone(&mut self, a: V, b: V, ra: f64, rb: f64, pen: &Pen) {
        const N: usize = 24;
        let bare = Pen {
            edge: None,
            ..pen.clone()
        };
        let axis = unit(sub(b, a));
        let side = if axis[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let u = unit(cross(axis, side));
        let v = cross(axis, u);
        let on = |c: V, r: f64, i: usize| {
            let t = std::f64::consts::TAU * i as f64 / N as f64;
            along(along(c, u, r * t.cos()), v, r * t.sin())
        };
        for i in 0..N {
            self.solid(
                &[
                    on(a, ra, i),
                    on(a, ra, i + 1),
                    on(b, rb, i + 1),
                    on(b, rb, i),
                ],
                &bare,
            );
            self.solid(&[a, on(a, ra, i), on(a, ra, i + 1)], &bare);
            self.solid(&[b, on(b, rb, i), on(b, rb, i + 1)], &bare);
        }
    }

    fn bounds(&self) -> [(f64, f64); 3] {
        let mut r = [(f64::INFINITY, f64::NEG_INFINITY); 3];
        let mut add = |p: &V| {
            for i in 0..3 {
                if p[i].is_finite() {
                    r[i] = (r[i].0.min(p[i]), r[i].1.max(p[i]));
                }
            }
        };
        self.tris.iter().flat_map(|t| &t.at).for_each(&mut add);
        self.lines.iter().for_each(|l| {
            add(&l.0);
            add(&l.1);
        });
        self.dots.iter().for_each(|d| add(&d.0));
        self.texts.iter().for_each(|t| add(&t.0));
        r
    }
}

/// 方块的角：第几位是 1，那个方向就在大的一头。
fn cube_corner(a: V, b: V, c: usize) -> V {
    [0, 1, 2].map(|i| if c >> i & 1 == 1 { b[i] } else { a[i] })
}

const CUBE_FACES: [[usize; 4]; 6] = [
    [0, 1, 3, 2],
    [4, 5, 7, 6],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 2, 6, 4],
    [1, 3, 7, 5],
];

const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// 从哪里看。
struct Camera {
    eye: V,
    right: V,
    up: V,
    ahead: V,
    /// 画面上每单位几个像素，中心在哪里。
    by: f64,
    centre: (f64, f64),
}

impl Camera {
    fn to(&self, p: V) -> [f64; 3] {
        let d = sub(p, self.eye);
        let z = dot(d, self.ahead).max(1e-6);
        [
            self.centre.0 + dot(d, self.right) / z * self.by,
            self.centre.1 - dot(d, self.up) / z * self.by,
            z,
        ]
    }
}

/// 画布：颜色和远近。
struct Canvas {
    w: usize,
    h: usize,
    paint: Vec<[f32; 4]>,
    far: Vec<f32>,
}

impl Canvas {
    fn put(&mut self, x: usize, y: usize, z: f64, c: [f32; 3], a: f32, keep: bool) {
        let i = y * self.w + x;
        if z as f32 > self.far[i] {
            return;
        }
        let p = &mut self.paint[i];
        for (p, c) in p.iter_mut().zip(c) {
            *p = *p * (1.0 - a) + c * a;
        }
        p[3] += a * (1.0 - p[3]);
        if keep {
            self.far[i] = z as f32;
        }
    }

    fn triangle(&mut self, p: [[f64; 3]; 3], c: [[f32; 3]; 3], a: f32) {
        let area =
            (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
        if area.abs() < 1e-9 || !area.is_finite() {
            return;
        }
        let span = |i: usize, most: usize| {
            let low = p.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min);
            let high = p.iter().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max);
            (
                low.floor().max(0.0) as usize,
                (high.ceil().max(0.0) as usize).min(most),
            )
        };
        let (x0, x1) = span(0, self.w);
        let (y0, y1) = span(1, self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
                let edge = |a: [f64; 3], b: [f64; 3]| {
                    ((b[0] - a[0]) * (fy - a[1]) - (b[1] - a[1]) * (fx - a[0])) / area
                };
                let w = [edge(p[1], p[2]), edge(p[2], p[0]), edge(p[0], p[1])];
                if w.iter().any(|w| *w < 0.0) {
                    continue;
                }
                let z = 1.0 / (w[0] / p[0][2] + w[1] / p[1][2] + w[2] / p[2][2]);
                let mix = |i: usize| (0..3).map(|k| c[k][i] * w[k] as f32).sum::<f32>();
                self.put(x, y, z, [mix(0), mix(1), mix(2)], a, a > 0.99);
            }
        }
    }

    fn disc(&mut self, p: [f64; 3], r: f64, c: Color) {
        let (x0, x1) = (
            (p[0] - r).max(0.0) as usize,
            (p[0] + r).ceil().max(0.0) as usize,
        );
        let (y0, y1) = (
            (p[1] - r).max(0.0) as usize,
            (p[1] + r).ceil().max(0.0) as usize,
        );
        for y in y0..y1.min(self.h) {
            for x in x0..x1.min(self.w) {
                let (dx, dy) = (x as f64 + 0.5 - p[0], y as f64 + 0.5 - p[1]);
                if dx * dx + dy * dy <= r * r {
                    self.put(x, y, p[2], c.0.map(|v| v as f32), c.1 as f32, true);
                }
            }
        }
    }

    fn line(&mut self, a: [f64; 3], b: [f64; 3], width: f64, c: Color) {
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = (long * 1.5).ceil().clamp(1.0, 20_000.0) as usize;
        for i in 0..=n {
            let t = i as f64 / n as f64;
            // 贴在面上的线要露出来，往前挪一点。
            let p = [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t);
            self.disc(
                [p[0], p[1], p[2] * 0.996],
                width / 2.0,
                Color(c.0, c.1.min(1.0)),
            );
        }
    }
}

pub fn svg(e: &Ex, lost: &mut usize) -> Option<String> {
    let opts = options(e);
    let get = |name: &str| option(&opts, name);
    let mut scene = Scene::default();
    let mut pen = Pen {
        color: Color([0.0; 3], 1.0),
        // 没写颜色的面是浅灰的，带细边。
        face: Some(Color([0.86, 0.87, 0.9], 1.0)),
        edge: Some((Color([0.25; 3], 1.0), 0.6)),
        ..Pen::default()
    };
    scene.draw(e.args().first()?, &mut pen, Shared::default(), 0);
    *lost += scene.lost;
    let mut range = scene.bounds();
    if !range.iter().all(|r| r.0 <= r.1) {
        return None;
    }
    let span = |e: &Ex| super::plot::pair(e).filter(|(a, b)| b > a);
    match get("PlotRange") {
        Some(Ex::List(l)) if l.len() == 3 => {
            for (r, own) in l.iter().zip(&mut range) {
                *own = span(r).unwrap_or(*own);
            }
        }
        Some(e) => range[2] = span(e).unwrap_or(range[2]),
        None => {}
    }
    for r in &mut range {
        if r.1 - r.0 < 1e-12 {
            *r = (r.0 - 0.5, r.1 + 0.5);
        }
    }
    // 外框的比例，最长的一边是 1。
    let size = range.map(|r| r.1 - r.0);
    let ratio = get("BoxRatios").and_then(triple).unwrap_or(size);
    let most = ratio.iter().copied().fold(0.0, f64::max).max(1e-12);
    let ratio = ratio.map(|v| (v / most).max(1e-3));
    let place = |p: V| [0, 1, 2].map(|i| ((p[i] - range[i].0) / size[i] - 0.5) * ratio[i]);
    let view = get("ViewPoint")
        .and_then(triple)
        .filter(|v| dot(*v, *v) > 0.0);
    let eye = view.unwrap_or([1.3, -2.4, 2.0]);
    let eye = match dot(eye, eye).sqrt() {
        // 贴得太近的往后退；无穷远的拉回来。
        n if n < 1.0 => eye.map(|v| v / n * 1.5),
        n if n > 50.0 => eye.map(|v| v / n * 50.0),
        _ => eye,
    };
    let ahead = unit(eye.map(|v| -v));
    let vertical = get("ViewVertical")
        .and_then(triple)
        .unwrap_or([0.0, 0.0, 1.0]);
    let mut right = unit(cross(ahead, vertical));
    if dot(right, right) < 0.5 {
        right = [1.0, 0.0, 0.0];
    }
    let up = cross(right, ahead);
    let mut camera = Camera {
        eye,
        right,
        up,
        ahead,
        by: 1.0,
        centre: (0.0, 0.0),
    };

    let wide = match get("ImageSize") {
        Some(Ex::List(l)) => l.first().and_then(Ex::num),
        Some(v) => v.num(),
        None => None,
    };
    let full = wide.unwrap_or(360.0).clamp(80.0, 900.0);
    let corners: Vec<V> = (0..8)
        .map(|c| cube_corner(ratio.map(|v| -v / 2.0), ratio.map(|v| v / 2.0), c))
        .collect();
    let seen: Vec<[f64; 3]> = corners.iter().map(|c| camera.to(*c)).collect();
    let extent = |i: usize| {
        let v = seen.iter().map(|p| p[i]);
        (
            v.clone().fold(f64::INFINITY, f64::min),
            v.fold(f64::NEG_INFINITY, f64::max),
        )
    };
    let (ex, ey) = (extent(0), extent(1));
    let axes = match get("Axes") {
        Some(Ex::List(l)) => l.iter().any(|v| v.name() == "True"),
        Some(e) => matches!(e.name(), "True" | "Automatic"),
        None => false,
    };
    let edge = if axes { 34.0 } else { 6.0 };
    let title = match get("PlotLabel") {
        Some(Ex::Sym(_)) | None => String::new(),
        Some(e) => boxes::linear(e, &TEXT),
    };
    let head = if title.is_empty() { 0.0 } else { 18.0 };
    let by = (full - 2.0 * edge) / (ex.1 - ex.0).max(1e-9);
    let high = (ey.1 - ey.0) * by + 2.0 * edge;
    // 画两倍大再缩一半，边上不起毛刺；在屏幕上看着也清楚。
    const FINE: f64 = 3.0;
    camera.by = by * FINE;
    camera.centre = ((edge - ex.0 * by) * FINE, (edge - ey.0 * by) * FINE);
    let (w, h) = ((full * FINE) as usize, (high * FINE).min(4000.0) as usize);
    let mut canvas = Canvas {
        w,
        h,
        paint: vec![[1.0, 1.0, 1.0, 0.0]; w * h],
        far: vec![f32::INFINITY; w * h],
    };
    // 光从看的人的右上方来。
    let light = unit([0, 1, 2].map(|i| -ahead[i] + 0.35 * right[i] + 0.6 * up[i]));
    let lit = |t: &Tri| {
        let p = t.at.map(place);
        let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let by = (0.42 + 0.62 * dot(n, light).abs()).min(1.06);
        let c = t.color.map(|c| c.0.map(|v| (v * by).min(1.0) as f32));
        (p.map(|p| camera.to(p)), c)
    };
    let solid = |t: &&Tri| t.color[0].1 > 0.99;
    for t in scene.tris.iter().filter(solid) {
        let (p, c) = lit(t);
        canvas.triangle(p, c, 1.0);
    }
    if !matches!(get("Boxed"), Some(Ex::Sym(s)) if &**s == "False") {
        let gray = Color([0.55; 3], 1.0);
        for (a, b) in EDGES {
            canvas.line(
                camera.to(corners[a]),
                camera.to(corners[b]),
                0.8 * FINE,
                gray,
            );
        }
    }
    for (a, b, c, width) in &scene.lines {
        canvas.line(camera.to(place(*a)), camera.to(place(*b)), width * FINE, *c);
    }
    for (p, c, size) in &scene.dots {
        canvas.disc(camera.to(place(*p)), size / 2.0 * FINE, *c);
    }
    // 透明的从远到近叠上去。
    let mut clear: Vec<_> = scene
        .tris
        .iter()
        .filter(|t| !solid(t))
        .map(|t| (lit(t), t.color[0].1))
        .collect();
    let depth = |p: &[[f64; 3]; 3]| p.iter().map(|p| p[2]).sum::<f64>();
    clear.sort_by(|a, b| depth(&b.0.0).total_cmp(&depth(&a.0.0)));
    for ((p, c), a) in clear {
        canvas.triangle(p, c, a as f32);
    }
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let data = canvas.paint.iter().flat_map(|p| p.map(byte)).collect();
    let png = crate::office::draw::png(&Rgba {
        w: w as u32,
        h: h as u32,
        data,
    })?;
    let png = base64::engine::general_purpose::STANDARD.encode(png);

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         width=\"{full:.0}\" height=\"{0:.0}\" viewBox=\"0 0 {full:.2} {0:.2}\" \
         font-family=\"Arial, sans-serif\"><image y=\"{head}\" width=\"{full:.2}\" height=\"{high:.2}\" \
         preserveAspectRatio=\"none\" xlink:href=\"data:image/png;base64,{png}\"/>",
        high + head
    );
    let mut say = |p: (f64, f64), size: f64, color: &str, s: &str| {
        let _ = write!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{size}\" fill=\"{color}\" \
             text-anchor=\"middle\">{}</text>",
            p.0,
            p.1 + size * 0.35 + head,
            escape(s)
        );
    };
    let flat = |p: V| {
        let p = camera.to(p);
        (p[0] / FINE, p[1] / FINE)
    };
    if !title.is_empty() {
        say((full / 2.0, 9.0 - head), 12.0, "#333", &title);
    }
    for (p, words, c, size) in &scene.texts {
        say(flat(place(*p)), *size, &c.hex(), words);
    }
    if axes {
        let middle = flat([0.0; 3]);
        for i in 0..3 {
            // 离中心最远、又靠下（竖的靠左）的那条棱上写刻度。
            let own = EDGES.iter().filter(|(a, b)| a ^ b == 1 << i);
            let score = |(a, b): &(usize, usize)| {
                let (a, b) = (flat(corners[*a]), flat(corners[*b]));
                let m = ((a.0 + b.0) / 2.0 - middle.0, (a.1 + b.1) / 2.0 - middle.1);
                if i == 2 { -m.0 } else { m.1 }
            };
            let Some(&(a, b)) = own.max_by(|x, y| score(x).total_cmp(&score(y))) else {
                continue;
            };
            let (pa, pb) = (flat(corners[a]), flat(corners[b]));
            let (dx, dy) = (pb.0 - pa.0, pb.1 - pa.1);
            let len = dx.hypot(dy).max(1e-6);
            let mut n = (-dy / len, dx / len);
            let mid = ((pa.0 + pb.0) / 2.0, (pa.1 + pb.1) / 2.0);
            if n.0 * (mid.0 - middle.0) + n.1 * (mid.1 - middle.1) < 0.0 {
                n = (-n.0, -n.1);
            }
            let given = get("Ticks").and_then(|t| match t {
                Ex::List(l) => l.get(i),
                e => Some(e),
            });
            for t in marks(given, range[i])
                .iter()
                .filter(|t| t.long && len > 30.0)
            {
                let mut p = corners[a];
                p[i] = ((t.at - range[i].0) / size[i] - 0.5) * ratio[i];
                let p = flat(p);
                say((p.0 + n.0 * 12.0, p.1 + n.1 * 10.0), 9.0, "#555", &t.words);
            }
            let label = match get("AxesLabel") {
                Some(Ex::List(l)) => l.get(i),
                _ => None,
            };
            if let Some(l) = label.filter(|l| !matches!(l, Ex::Sym(_))) {
                let s = boxes::linear(l, &TEXT);
                say((mid.0 + n.0 * 27.0, mid.1 + n.1 * 25.0), 10.0, "#333", &s);
            }
        }
    }
    out.push_str("</svg>");
    Some(out)
}
