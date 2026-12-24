//! 立体的图表：柱、线、面积、饼、曲面。
//!
//! 先把数据摆在一个盒子里（宽、高、深），再按文件里写的角度投到纸上。
//! 透视和直角两种看法、深度和间距的算法都是照 Excel 量出来的。

use super::super::draw::{Color, Fill, Line};
use super::super::format;
use super::super::xml::El;
use super::{
    Area, Canvas, Kind, Labels, Plot, Room, Scale, Slots, Type, display_unit, scale, solid, span,
    sums, width,
};

type Point = [f64; 3];

/// 从哪里看盒子。
#[derive(Clone, Copy, Debug)]
enum Sight {
    /// 直角坐标轴：正面不变形，深度往斜上方错开。
    Slant(f64, f64),
    /// 真的转过去看：左右转、上下仰（正弦、余弦），眼睛离多远（盒子大小的几倍）。
    Turned {
        turn: (f64, f64),
        tilt: (f64, f64),
        far: f64,
    },
}

#[derive(Clone, Copy, Debug)]
struct View {
    size: Point,
    sight: Sight,
    scale: f64,
    x: f64,
    y: f64,
}

impl View {
    fn eye_distance(&self) -> f64 {
        let Sight::Turned { far, .. } = self.sight else {
            return 1e9;
        };
        self.size.iter().copied().fold(0.0, f64::max) * far
    }

    fn raw(&self, p: Point) -> (f64, f64) {
        match self.sight {
            Sight::Slant(kx, ky) => (p[0] + p[2] * kx, p[1] + p[2] * ky),
            Sight::Turned { turn, tilt, .. } => {
                let [x, y, z] = [0, 1, 2].map(|i| p[i] - self.size[i] / 2.0);
                let (x, z) = (x * turn.1 + z * turn.0, z * turn.1 - x * turn.0);
                let (y, z) = (y * tilt.1 + z * tilt.0, z * tilt.1 - y * tilt.0);
                let f = self.eye_distance();
                let k = f / (f + z).max(f * 0.05);
                (x * k, y * k)
            }
        }
    }

    fn at(&self, p: Point) -> (f64, f64) {
        let (x, y) = self.raw(p);
        (self.x + x * self.scale, self.y - y * self.scale)
    }

    /// 眼睛在盒子坐标里的位置。
    fn eye(&self) -> Point {
        match self.sight {
            Sight::Slant(kx, ky) => [kx * 1e9, ky * 1e9, -1e9],
            Sight::Turned { turn, tilt, .. } => {
                let f = self.eye_distance();
                let (y, z) = (f * tilt.0, -f * tilt.1);
                let (x, z) = (-z * turn.0, z * turn.1);
                [
                    x + self.size[0] / 2.0,
                    y + self.size[1] / 2.0,
                    z + self.size[2] / 2.0,
                ]
            }
        }
    }

    fn corners(&self) -> [Point; 8] {
        let [w, h, d] = self.size;
        std::array::from_fn(|i| {
            let pick = |on: usize, v: f64| if on > 0 { v } else { 0.0 };
            [pick(i & 1, w), pick(i & 2, h), pick(i & 4, d)]
        })
    }

    /// 投影以后占多大：左、下、右、上。
    fn bounds(&self) -> [f64; 4] {
        self.corners()
            .iter()
            .map(|p| self.raw(*p))
            .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
                [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]
            })
    }

    /// 把盒子放进 `a`，尽量大，摆在正中。
    fn fit(sight: Sight, a: Area, size: Point) -> View {
        let mut v = View {
            size,
            sight,
            scale: 1.0,
            x: 0.0,
            y: 0.0,
        };
        let b = v.bounds();
        v.scale = (a.w / (b[2] - b[0]).max(1e-9)).min(a.h / (b[3] - b[1]).max(1e-9));
        v.x = a.x + a.w / 2.0 - (b[0] + b[2]) / 2.0 * v.scale;
        v.y = a.y + a.h / 2.0 + (b[1] + b[3]) / 2.0 * v.scale;
        v
    }

    /// 哪一头离眼睛近：每个方向上是不是大的那头。
    fn near(&self) -> [bool; 3] {
        let e = self.eye();
        // 正上方往下看时，两边一样近，字放右边。
        std::array::from_fn(|i| e[i] > self.size[i] / 2.0 - if i == 0 { 1e-6 } else { 0.0 })
    }
}

/// 文件里写的角度。
fn sight(chart: &El, slanted: bool) -> Sight {
    let v = chart.kid("view3D");
    let get = |n: &str, d: f64| v.and_then(|v| v.val_num(n)).unwrap_or(d);
    let (x, y) = (get("rotX", 15.0), get("rotY", 20.0));
    let right = v.and_then(|v| v.on("rAngAx")).unwrap_or(v.is_none());
    if right && slanted {
        let y = if y > 180.0 { y - 360.0 } else { y }.clamp(-45.0, 45.0);
        return Sight::Slant(y.to_radians().sin(), x.to_radians().sin());
    }
    // 视角 0 就是没有透视。
    let wide = get("perspective", 30.0).clamp(0.0, 120.0);
    let far = if wide < 0.5 {
        1e6
    } else {
        0.5 / (wide / 2.0).to_radians().tan()
    };
    Sight::Turned {
        turn: y.to_radians().sin_cos(),
        tilt: x.to_radians().sin_cos(),
        far,
    }
}

fn dim(c: Color, k: f64) -> Color {
    Color {
        rgb: c.rgb.map(|v| (v * k).clamp(0.0, 1.0)),
        a: c.a,
    }
}

/// 朝着 `n` 的面有多亮：正面最亮，顶上暗一点，侧面最暗。
fn light(n: Point) -> f64 {
    let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
    let [x, y, z] = n.map(|v| v / long);
    let side = if x > 0.0 { 0.64 } else { 0.8 };
    let top = if y > 0.0 { 0.78 } else { 0.5 };
    x * x * side + y * y * top + z * z
}

fn cross(a: Point, b: Point, c: Point) -> Point {
    let (u, v): (Point, Point) = (
        std::array::from_fn(|i| b[i] - a[i]),
        std::array::from_fn(|i| c[i] - a[i]),
    );
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

/// 投影后转的方向：正的是从正面看。
fn facing(p: &[(f64, f64)]) -> f64 {
    p.iter()
        .zip(p.iter().cycle().skip(1))
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum()
}

fn outline(p: &[(f64, f64)]) -> String {
    super::path(p, false) + "Z"
}

/// 一块平面；面与面之间不留缝。
fn sheet(c: &mut Canvas<'_, '_>, p: &[(f64, f64)], color: Color, line: Option<&Line>) {
    let seam = Line {
        join: "round",
        ..Line::plain(color, 0.4)
    };
    let line = line.or((color.a > 0.99).then_some(&seam));
    let whole = Area {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };
    c.shape(&outline(p), &Fill::Solid(color), line, whole);
}

/// 从大到小排：离眼睛远的先画。
fn far_first(v: &mut [usize], center: impl Fn(usize) -> f64, eye: f64) {
    v.sort_by(|a, b| {
        (center(*b) - eye)
            .abs()
            .total_cmp(&(center(*a) - eye).abs())
    });
}

/// 曲面图的色带。
pub struct Bands {
    pub scale: Scale,
    pub list: Vec<Band>,
}

pub struct Band {
    pub name: String,
    pub fill: Option<Color>,
    pub line: Option<Line>,
    lo: f64,
    hi: f64,
    color: Color,
}

/// 曲面图按刻度分层，一层一个颜色。
pub fn bands(c: &mut Canvas<'_, '_>, plots: &[Plot], area: &El, tall: f64) -> Bands {
    let p = &plots[0];
    let axis = area.kid("valAx");
    let mut all = p.series.iter().flat_map(|s| s.values.iter().flatten());
    let first = all.next().copied().unwrap_or(0.0);
    let (lo, hi) = all.fold((first, first), |(l, h), v| (l.min(*v), h.max(*v)));
    let ty = c.font(axis.and_then(|x| x.kid("txPr")), 10.0, false);
    let s = scale(axis, lo, hi, Room::Turned(tall, ty.size), true);
    let wire = p.e.on("wireframe") == Some(true);
    let code = axis
        .and_then(|x| x.kid("numFmt"))
        .and_then(|f| f.at("formatCode"))
        .unwrap_or("")
        .to_owned();
    let t = s.ticks();
    let n = t.len().saturating_sub(1);
    c.total = (n, n);
    let show = |v: f64| format::show(v, &code, false).text;
    let list = (0..n)
        .map(|i| {
            let own =
                p.e.kid("bandFmts")
                    .and_then(|b| {
                        b.all("bandFmt")
                            .find(|b| b.val_num("idx") == Some(i as f64))
                    })
                    .and_then(|b| b.kid("spPr"));
            let color = own
                .and_then(|e| c.look.fill(e, c.kit))
                .map_or_else(|| c.accent(i), |f| solid(&f));
            Band {
                name: format!("{}-{}", show(t[i]), show(t[i + 1])),
                fill: (!wire).then_some(color),
                line: wire.then(|| Line::plain(color, 0.75)),
                lo: t[i],
                hi: t[i + 1],
                color,
            }
        })
        .collect();
    Bands { scale: s, list }
}

/// 摆数据的盒子。
struct Stage<'a> {
    v: View,
    s: &'a Scale,
    flat: bool,
    slots: Slots,
    /// 一格多宽，一排多深（和盒子同一个单位）。
    slot: f64,
    row: f64,
    rows: usize,
}

impl Stage<'_> {
    /// 类别方向走多远、值在 0..1 的哪里、多深。
    fn spot(&self, along: f64, k: f64, deep: f64) -> Point {
        let [w, h, _] = self.v.size;
        if self.flat {
            [k * w, along, deep]
        } else {
            [along, k * h, deep]
        }
    }

    fn long(&self) -> f64 {
        self.v.size[usize::from(self.flat)]
    }
}

pub fn draw(
    c: &mut Canvas<'_, '_>,
    plots: &[Plot],
    chart: &El,
    area: &El,
    room: Area,
    bands: Option<&Bands>,
) {
    let p = &plots[0];
    let flat = p.kind == Kind::Bar { flat: true };
    let count = p
        .series
        .iter()
        .map(|s| s.values.len().max(s.cats.len()))
        .max()
        .unwrap_or(0)
        .max(1);
    let axis = |names: &[&str]| {
        area.kids
            .iter()
            .find(|k| {
                names.iter().any(|n| k.is(n)) && p.axes.iter().any(|a| k.val("axId") == Some(a))
            })
            .or_else(|| area.kids.iter().find(|k| names.iter().any(|n| k.is(n))))
    };
    let (cat, val, ser) = (
        axis(&["catAx", "dateAx"]),
        axis(&["valAx"]),
        axis(&["serAx"]),
    );
    let shown = |e: Option<&El>| {
        e.is_some_and(|e| e.on("delete") != Some(true) && e.val("tickLblPos") != Some("none"))
    };
    let fonts = [cat, val, ser].map(|e| c.font(e.and_then(|e| e.kid("txPr")), 10.0, false));
    // 每个系列一排，还是都在一排里。
    let standard = match p.kind {
        Kind::Bar { .. } => p.e.val("grouping") == Some("standard"),
        Kind::Surface => true,
        _ => p.stack == 0,
    };
    let rows = if standard { p.series.len().max(1) } else { 1 };
    let between = matches!(p.kind, Kind::Bar { .. })
        || (p.kind != Kind::Surface && val.and_then(|v| v.val("crossBetween")) != Some("midCat"));
    let slots = Slots {
        n: count,
        at: Vec::new(),
        between,
        backwards: cat
            .and_then(|e| e.down("scaling/orientation"))
            .and_then(|o| o.at("val"))
            == Some("maxMin"),
    };
    let steps = if between { count } else { count - 1 }.max(1) as f64;
    // 一排有多深，用格子作单位。
    let get = |n: &str, d: f64| p.e.val_num(n).unwrap_or(d) / 100.0;
    let deep = chart
        .kid("view3D")
        .and_then(|v| v.val_num("depthPercent"))
        .unwrap_or(100.0)
        / 100.0;
    let (gap, back) = (get("gapWidth", 150.0), get("gapDepth", 150.0));
    let side = match p.kind {
        Kind::Bar { .. } if !standard && p.stack == 0 => p.series.len().max(1) as f64,
        _ => 1.0,
    };
    let row = match p.kind {
        Kind::Bar { .. } => (1.0 + back) / (side + gap),
        _ => 1.0,
    } * deep;
    let cats: Vec<String> = p
        .series
        .iter()
        .map(|s| &s.cats)
        .find(|c| c.iter().any(|x| !x.is_empty()))
        .cloned()
        .unwrap_or_else(|| (1..=count).map(|i| i.to_string()).collect());
    let (div, unit) = val.map_or((1.0, String::new()), display_unit);
    c.unit = div;
    let (lo, hi, bars, percent) = span(&[p], false, count, room);
    let code = val
        .and_then(|v| v.kid("numFmt"))
        .filter(|f| f.flag("sourceLinked") != Some(true))
        .and_then(|f| f.at("formatCode"))
        .map(str::to_owned)
        .or_else(|| percent.then(|| "0%".to_owned()))
        .or_else(|| {
            let mut all = p.series.iter().map(|s| s.code.clone());
            all.find(|c| !c.is_empty() && c != "General")
        })
        .unwrap_or_default();
    let show = |v: f64| format::show(v / div, &code, false).text;
    let widest = |v: &mut dyn Iterator<Item = String>, t: &Type| {
        v.map(|s| width(&s, t.size)).fold(0.0, f64::max)
    };
    let names = widest(&mut p.series.iter().map(|s| s.name.clone()), &fonts[2]);
    let cat_wide = widest(&mut cats.iter().cloned(), &fonts[0]);
    let sight = sight(chart, matches!(p.kind, Kind::Bar { .. }));
    let guess = |len: f64| {
        let fit = if flat {
            Room::Along(room.w * 0.8, fonts[1].size)
        } else {
            match sight {
                Sight::Slant(..) => Room::Solid(len, fonts[1].size),
                Sight::Turned { .. } => Room::Turned(len, fonts[1].size),
            }
        };
        let mut s = scale(val, lo, hi, fit, bars || !matches!(p.kind, Kind::Line));
        if percent && val.and_then(|v| v.down("scaling/max")).is_none() {
            (s.lo, s.hi) = (s.lo.max(-1.0), s.hi.min(1.0));
        }
        s
    };
    // 曲面的一排是一条线，八条线之间是七格。
    let across = match p.kind {
        Kind::Surface => (rows - 1).max(1),
        _ => rows,
    };
    let make = |h: f64| {
        let slot = if flat { h } else { 1.0 } / steps;
        [1.0, h, row * across as f64 * slot]
    };
    // 盒子的高是宽的几分之几：文件里没写时，Excel 看放图的地方多扁、有几排。
    let fixed = chart
        .kid("view3D")
        .and_then(|v| v.val_num("hPercent"))
        .map(|h| (h / 100.0).max(0.01));
    let share = if standard {
        let less = usize::from(matches!(p.kind, Kind::Area | Kind::Surface));
        ((count + rows - less) / 2).max(1) as f64 / count as f64
    } else {
        1.0
    };
    let mut s = bands.map_or_else(|| guess(room.h * 0.7), |b| b.scale.clone());
    let mut v = None;
    // 刻度的字占的地方要先知道刻度，刻度又要看轴有多长：算两遍。
    for _ in 0..2 {
        let val_wide = widest(&mut s.ticks().iter().map(|t| show(*t)), &fonts[1]);
        let low = |on: bool, t: &Type| if on { t.size * 1.9 } else { 3.0 };
        let (l, b) = if flat {
            (
                if shown(cat) {
                    cat_wide.min(room.w * 0.3) + 7.0
                } else {
                    3.0
                },
                low(shown(val), &fonts[1]),
            )
        } else {
            (
                if shown(val) { val_wide + 7.0 } else { 3.0 },
                low(shown(cat), &fonts[0]),
            )
        };
        let l = l + if unit.is_empty() {
            0.0
        } else {
            fonts[1].size * 1.5
        };
        let r = if standard && shown(ser) {
            names.min(room.w * 0.25) + 8.0
        } else {
            3.0
        };
        let a = Area {
            x: room.x + l,
            y: room.y + 3.0,
            w: (room.w - l - r).max(10.0),
            h: (room.h - b - 3.0).max(10.0),
        };
        let h = match (fixed, flat) {
            (Some(h), true) => 1.0 / h,
            (Some(h), false) => h,
            _ => a.h / a.w * share,
        };
        let now = View::fit(sight, a, make(h));
        if bands.is_none() {
            s = guess(now.size[1] * now.scale);
        }
        v = Some(now);
    }
    let Some(v) = v else { return };
    let stage = Stage {
        slot: v.size[usize::from(flat)] / steps,
        row: v.size[2] / rows as f64,
        v,
        s: &s,
        flat,
        slots,
        rows,
    };
    walls(c, &stage, chart, val, cat, ser);
    let mut labels = Vec::new();
    match (p.kind, bands) {
        (Kind::Surface, Some(b)) => surface(c, p, &stage, b),
        (Kind::Bar { .. }, _) => blocks(c, p, &stage, side, gap, back, standard, &mut labels),
        (Kind::Area, _) => slabs(c, p, &stage, back, &mut labels),
        _ => ribbons(c, p, &stage, back, &mut labels),
    }
    for (x, y, anchor, ty, t) in labels {
        c.lines(x, y, anchor, &ty, &t);
    }
    edges(
        c,
        &stage,
        &fonts,
        [cat, val, ser],
        &cats,
        &show,
        p,
        standard,
    );
    if !unit.is_empty() && !flat {
        let q = stage.v.at([0.0, stage.v.size[1], 0.0]);
        c.text(room.x + 2.0, q.1 - 2.0, "start", &fonts[1], &unit);
    }
    c.unit = 1.0;
}

/// 盒子的底和两面墙，还有墙上的格线。
fn walls(
    c: &mut Canvas<'_, '_>,
    st: &Stage<'_>,
    chart: &El,
    val: Option<&El>,
    cat: Option<&El>,
    ser: Option<&El>,
) {
    let v = &st.v;
    let [w, h, d] = v.size;
    let near = v.near();
    // 离眼睛远的那面墙。
    let (sx, bz) = (if near[0] { 0.0 } else { w }, if near[2] { 0.0 } else { d });
    let far_y = if near[1] { 0.0 } else { h };
    let faces = [
        (
            "floor",
            [
                [0.0, far_y, 0.0],
                [w, far_y, 0.0],
                [w, far_y, d],
                [0.0, far_y, d],
            ],
        ),
        (
            "sideWall",
            [[sx, 0.0, 0.0], [sx, h, 0.0], [sx, h, d], [sx, 0.0, d]],
        ),
        (
            "backWall",
            [[0.0, 0.0, bz], [w, 0.0, bz], [w, h, bz], [0.0, h, bz]],
        ),
    ];
    for (name, pts) in faces {
        let props = chart.kid(name).and_then(|e| e.kid("spPr")).cloned();
        let fill = props.as_ref().and_then(|p| c.look.fill(p, c.kit));
        let line = c.stroke(props.as_ref(), None);
        let pts: Vec<_> = pts.iter().map(|p| v.at(*p)).collect();
        let whole = Area {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        let fill = match fill {
            Some(Fill::None) | None => Fill::None,
            Some(f) => Fill::Solid(solid(&f)),
        };
        c.shape(&outline(&pts), &fill, line.as_ref(), whole);
    }
    let gray = Line::plain(Color::hex("868686").unwrap_or(Color::BLACK), 0.75);
    let fold = |c: &mut Canvas<'_, '_>, e: Option<&El>, list: &[[Point; 3]]| {
        let Some(g) = e.and_then(|e| e.kid("majorGridlines")) else {
            return;
        };
        if let Some(l) = c.stroke(g.kid("spPr"), Some(gray.clone())) {
            for p in list {
                let q = p.map(|p| v.at(p));
                c.line(q[0], q[1], &l);
                c.line(q[1], q[2], &l);
            }
        }
    };
    let fz = d - bz;
    // 正上方往下看（等高线图）时，值的格线都压在一起，不画。
    let flat_view = matches!(v.sight, Sight::Turned { tilt, .. } if tilt.1.abs() < 0.02);
    if !flat_view {
        let ticks: Vec<[Point; 3]> =
            st.s.ticks()
                .iter()
                .map(|t| {
                    let k = st.s.at(*t);
                    if st.flat {
                        [
                            [k * w, far_y, fz],
                            [k * w, far_y, bz],
                            [k * w, h - far_y, bz],
                        ]
                    } else {
                        [[sx, k * h, fz], [sx, k * h, bz], [w - sx, k * h, bz]]
                    }
                })
                .collect();
        fold(c, val, &ticks);
    }
    let steps = (st.long() / st.slot).round() as usize;
    let lines: Vec<[Point; 3]> = (0..=steps)
        .map(|i| {
            let k = i as f64 * st.slot;
            if st.flat {
                [[sx, k, fz], [sx, k, bz], [w - sx, k, bz]]
            } else {
                [[k, far_y, fz], [k, far_y, bz], [k, h - far_y, bz]]
            }
        })
        .collect();
    fold(c, cat, &lines);
    let lines: Vec<[Point; 3]> = (0..=st.rows)
        .map(|i| {
            let z = i as f64 * st.row;
            [[w - sx, far_y, z], [sx, far_y, z], [sx, h - far_y, z]]
        })
        .collect();
    fold(c, ser, &lines);
}

/// 轴线、刻度和字。
#[allow(clippy::too_many_arguments)]
fn edges(
    c: &mut Canvas<'_, '_>,
    st: &Stage<'_>,
    fonts: &[Type; 3],
    [cat, val, ser]: [Option<&El>; 3],
    cats: &[String],
    show: &dyn Fn(f64) -> String,
    p: &Plot,
    standard: bool,
) {
    let v = &st.v;
    let [w, h, d] = v.size;
    let near = v.near();
    let (sx, fz) = (if near[0] { 0.0 } else { w }, if near[2] { d } else { 0.0 });
    let base = if near[1] { 0.0 } else { h };
    let top_view = matches!(v.sight, Sight::Turned { tilt, .. } if tilt.1.abs() < 0.02);
    let gray = Line::plain(Color::hex("868686").unwrap_or(Color::BLACK), 0.75);
    // 盒子中心在哪边，字就往另一边让。
    let center = v.at([w / 2.0, h / 2.0, d / 2.0]);
    let axis = |c: &mut Canvas<'_, '_>,
                e: Option<&El>,
                ty: &Type,
                ends: [Point; 2],
                marks: &[Point],
                names: &[(Point, String)],
                upright: bool| {
        let Some(e) = e.filter(|e| e.on("delete") != Some(true)) else {
            return;
        };
        let (a, b) = (v.at(ends[0]), v.at(ends[1]));
        let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let left = mid.0 < center.0;
        let line = c.stroke(e.kid("spPr"), Some(gray.clone()));
        if let Some(l) = &line {
            c.line(a, b, l);
            if e.val("majorTickMark").unwrap_or("cross") != "none" && marks.len() <= 80 {
                for m in marks {
                    let q = v.at(*m);
                    let to = if upright {
                        (q.0 + if left { -3.0 } else { 3.0 }, q.1)
                    } else {
                        (q.0, q.1 + 3.0)
                    };
                    c.line(q, to, l);
                }
            }
        }
        if e.val("tickLblPos") == Some("none") || names.is_empty() {
            return;
        }
        let steep = (b.1 - a.1).abs() > (b.0 - a.0).abs();
        if steep || upright {
            // 上下挨得太近就隔几个写一个。
            let per = (b.1 - a.1).abs() / names.len() as f64;
            let every = (ty.size * 1.05 / per.max(0.1)).ceil().max(1.0) as usize;
            for (q, s) in names.iter().step_by(every) {
                let q = v.at(*q);
                let x = q.0 + if left { -5.0 } else { 5.0 };
                let anchor = if left { "end" } else { "start" };
                let down = if upright { 0.35 } else { 0.8 };
                c.text(x, q.1 + ty.size * down, anchor, ty, s);
            }
            return;
        }
        let per = (b.0 - a.0).abs() / names.len() as f64;
        let widest = names
            .iter()
            .map(|n| width(&n.1, ty.size))
            .fold(0.0, f64::max);
        let every = e
            .val_num("tickLblSkip")
            .unwrap_or(((widest + 3.0) / per.max(0.1)).ceil())
            .max(1.0) as usize;
        for (q, s) in names.iter().step_by(every) {
            let q = v.at(*q);
            c.text(q.0, q.1 + ty.size + 4.0, "middle", ty, s);
        }
    };
    let ticks = st.s.ticks();
    let steps = (st.long() / st.slot).round() as usize;
    let along = |i: usize| st.slots.point(i) * st.long();
    if st.flat {
        let at = |t: f64| [st.s.at(t) * w, base, fz];
        let marks: Vec<Point> = ticks.iter().map(|t| at(*t)).collect();
        let names: Vec<_> = ticks.iter().map(|t| (at(*t), show(*t))).collect();
        axis(
            c,
            val,
            &fonts[1],
            [[0.0, base, fz], [w, base, fz]],
            &marks,
            &names,
            false,
        );
        let k = st.s.at(0f64.clamp(st.s.lo, st.s.hi)) * w;
        let k = if (sx - k).abs() < 1e-9 { sx } else { k };
        let marks: Vec<Point> = (0..=steps).map(|i| [k, i as f64 * st.slot, fz]).collect();
        let names: Vec<_> = cats
            .iter()
            .enumerate()
            .map(|(i, s)| ([k, along(i), fz], s.clone()))
            .collect();
        axis(
            c,
            cat,
            &fonts[0],
            [[k, 0.0, fz], [k, h, fz]],
            &marks,
            &names,
            true,
        );
    } else {
        if !top_view {
            let at = |t: f64| [sx, st.s.at(t) * h, fz];
            let marks: Vec<Point> = ticks.iter().map(|t| at(*t)).collect();
            let names: Vec<_> = ticks.iter().map(|t| (at(*t), show(*t))).collect();
            axis(
                c,
                val,
                &fonts[1],
                [[sx, 0.0, fz], [sx, h, fz]],
                &marks,
                &names,
                true,
            );
        }
        let marks: Vec<Point> = (0..=steps)
            .map(|i| [i as f64 * st.slot, base, fz])
            .collect();
        let names: Vec<_> = cats
            .iter()
            .enumerate()
            .map(|(i, s)| ([along(i), base, fz], s.clone()))
            .collect();
        axis(
            c,
            cat,
            &fonts[0],
            [[0.0, base, fz], [w, base, fz]],
            &marks,
            &names,
            false,
        );
    }
    if standard && !st.flat {
        let x = w - sx;
        let marks: Vec<Point> = (0..=st.rows)
            .map(|i| [x, base, i as f64 * st.row])
            .collect();
        // 曲面的一排就是一条线，字对着线；别的对着一排的中间。
        let surface = p.kind == Kind::Surface;
        let z = |i: usize| {
            if surface {
                i as f64 / (st.rows - 1).max(1) as f64 * d
            } else {
                (i as f64 + 0.5) * st.row
            }
        };
        let names: Vec<_> = p
            .series
            .iter()
            .enumerate()
            .map(|(i, s)| ([x, base, z(i)], s.name.clone()))
            .collect();
        axis(
            c,
            ser,
            &fonts[2],
            [[x, base, 0.0], [x, base, d]],
            &marks,
            &names,
            true,
        );
    }
}

/// 立体的一根：从 `y0` 到 `y1`，两头各缩到多小。
struct Bar {
    x: (f64, f64),
    y: (f64, f64),
    z: (f64, f64),
    tip: (f64, f64),
    round: bool,
}

fn block(c: &mut Canvas<'_, '_>, st: &Stage<'_>, b: &Bar, color: Color, line: Option<&Line>) {
    let n = if b.round { 28 } else { 4 };
    let (cx, cz) = ((b.x.0 + b.x.1) / 2.0, (b.z.0 + b.z.1) / 2.0);
    let (rx, rz) = ((b.x.1 - b.x.0) / 2.0, (b.z.1 - b.z.0) / 2.0);
    let around: Vec<(f64, f64)> = if b.round {
        (0..n)
            .map(|i| (f64::from(i) / f64::from(n) * std::f64::consts::TAU).sin_cos())
            .map(|(s, c)| (s, -c))
            .collect()
    } else {
        vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
    };
    let ring = |y: f64, k: f64| -> Vec<Point> {
        around
            .iter()
            .map(|(x, z)| st.spot(cx + x * rx * k, y, cz + z * rz * k))
            .collect()
    };
    let (low, high) = (ring(b.y.0, b.tip.0), ring(b.y.1, b.tip.1));
    let project = |p: &[Point]| p.iter().map(|p| st.v.at(*p)).collect::<Vec<_>>();
    // 类别方向横着放时，面的朝向整个翻过来了。
    let turn = if st.flat { -1.0 } else { 1.0 };
    let body = |i: usize| {
        let j = (i + 1) % around.len();
        [low[i], low[j], high[j], high[i]]
    };
    for i in 0..around.len() {
        let q = body(i);
        let flat = project(&q);
        if facing(&flat) * turn >= 0.0 {
            continue;
        }
        let k = if b.round {
            // 圆柱从左到右一条渐变，亮处偏右。
            let (x, z) = (
                around[i].0 + around[(i + 1) % around.len()].0,
                around[i].1 + around[(i + 1) % around.len()].1,
            );
            let long = x.hypot(z).max(1e-9);
            0.75 + 0.3 * (x / long * 0.34 - z / long * 0.94)
        } else {
            let n = cross(q[0], q[1], if b.tip.1 > 0.0 { q[2] } else { q[3] });
            light(n.map(|v| v * turn))
        };
        sheet(c, &flat, dim(color, k), line);
    }
    for (pts, up) in [(&high, 1.0), (&low, -1.0)] {
        let flat = project(pts);
        let size = facing(&flat);
        if size * turn * up < -1e-6 {
            let n = if st.flat {
                [up, 0.0, 0.0]
            } else {
                [0.0, up, 0.0]
            };
            sheet(c, &flat, dim(color, light(n)), line);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blocks(
    c: &mut Canvas<'_, '_>,
    p: &Plot,
    st: &Stage<'_>,
    side: f64,
    gap: f64,
    back: f64,
    standard: bool,
    labels: &mut Labels,
) {
    let eye = st.v.eye();
    let thick = st.slot / (side + gap);
    let deep = st.row / (1.0 + back);
    let count = p.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let m = p.series.len();
    let base = st.s.at(0f64.clamp(st.s.lo, st.s.hi));
    let x0 = |i: usize, k: usize| {
        let n = st.slots.n as f64;
        let off = gap * thick / 2.0 + if side > 1.0 { k as f64 * thick } else { 0.0 };
        if st.slots.backwards {
            (n - i as f64) * st.slot - off - thick
        } else {
            i as f64 * st.slot + off
        }
    };
    let z0 = |k: usize| {
        let r = if standard { k as f64 } else { 0.0 };
        (r + 0.5) * st.row - deep / 2.0
    };
    // 远的排先画；一排里远的格子先画；堆着的从远的一头画起。
    let mut order: Vec<usize> = (0..count * m).collect();
    let along = eye[usize::from(st.flat)];
    far_first(&mut order, |j| x0(j / m, j % m) + thick / 2.0, along);
    if standard {
        order.sort_by(|a, b| {
            (z0(b % m) - eye[2])
                .abs()
                .total_cmp(&(z0(a % m) - eye[2]).abs())
        });
    }
    let mut tops: Vec<(f64, f64)> = vec![(0.0, 0.0); count];
    let mut spans = vec![(0.0, 0.0); count * m];
    let whole: Vec<(f64, f64)> = (0..count).map(|i| sums(p, i)).collect();
    for i in 0..count {
        for (k, s) in p.series.iter().enumerate() {
            let v = s.values.get(i).copied().flatten().unwrap_or(0.0);
            spans[i * m + k] = if p.stack > 0 {
                let t = if p.stack == 2 {
                    whole[i].0 - whole[i].1
                } else {
                    1.0
                };
                let v = v / t.max(1e-300);
                let b = if v >= 0.0 {
                    &mut tops[i].0
                } else {
                    &mut tops[i].1
                };
                let from = *b;
                *b += v;
                (from, *b)
            } else {
                (0.0, v)
            };
        }
    }
    if p.stack > 0 {
        // 同一格里从远到近：眼睛在上（右）面时从下往上。
        let up = eye[usize::from(!st.flat)] > 0.0;
        order.sort_by(|a, b| {
            let same = (x0(a / m, 0) - x0(b / m, 0)).abs() < 1e-9;
            if !same {
                return (x0(b / m, 0) - along)
                    .abs()
                    .total_cmp(&(x0(a / m, 0) - along).abs());
            }
            let (a, b) = (spans[*a].1, spans[*b].1);
            if up { a.total_cmp(&b) } else { b.total_cmp(&a) }
        });
    }
    for j in order {
        let (i, k) = (j / m, j % m);
        let ser = &p.series[k];
        let Some(v) = ser.values.get(i).copied().flatten() else {
            continue;
        };
        let (from, to) = spans[j];
        let (a, b) = (if from == 0.0 { base } else { st.s.at(from) }, st.s.at(to));
        if (a - b).abs() < 1e-9 && p.stack > 0 {
            continue;
        }
        let shape = ser
            .e
            .val("shape")
            .or_else(|| p.e.val("shape"))
            .unwrap_or("box")
            .to_owned();
        // 锥形往上缩：缩到自己（或整堆）的顶，或者缩到轴的顶。
        let peak = match shape.as_str() {
            s if s.ends_with("ToMax") => st.s.at(if v < 0.0 { st.s.lo } else { st.s.hi }),
            _ if p.stack > 0 => {
                let t = if p.stack == 2 {
                    whole[i].0 - whole[i].1
                } else {
                    1.0
                };
                st.s.at(if v < 0.0 { whole[i].1 } else { whole[i].0 } / t.max(1e-300))
            }
            _ => b,
        };
        let shrink = |y: f64| {
            if shape.starts_with("cone") || shape.starts_with("pyramid") {
                (1.0 - (y - base) / (peak - base).abs().max(1e-12) * (peak - base).signum())
                    .clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        let (z, x) = (z0(k), x0(i, k));
        let (lo, hi) = (a.min(b), a.max(b));
        let bar = Bar {
            x: (x, x + thick),
            y: (lo, hi),
            z: (z, z + deep),
            tip: (shrink(lo), shrink(hi)),
            round: shape.starts_with('c'),
        };
        let mut color = solid(&c.fill(ser, Some(i), c.vary));
        if v < 0.0 && ser.e.on("invertIfNegative") == Some(true) {
            color = Color::WHITE;
        }
        let line = c.stroke(ser.e.kid("spPr").cloned().as_ref(), None);
        block(c, st, &bar, color, line.as_ref());
        if let Some((t, ty, at)) = c.point_label(&p.e, ser, i, None) {
            let mid = p.stack > 0 || at == "ctr";
            let q = st.v.at(st.spot(
                x + thick / 2.0,
                if mid { (lo + hi) / 2.0 } else { b },
                z + if mid { 0.0 } else { deep / 2.0 },
            ));
            if st.flat && !mid {
                labels.push((q.0 + 4.0, q.1, "start", ty, t));
            } else {
                let up = if mid { 0.0 } else { ty.size * 0.8 };
                labels.push((q.0, q.1 - up, "middle", ty, t));
            }
        }
    }
}

/// 堆起来的高度：每个系列每个点的底和顶。
fn layers(p: &Plot, s: &Scale) -> Vec<Vec<(f64, f64)>> {
    let n = p.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let floor = 0f64.clamp(s.lo, s.hi);
    let mut base = vec![0.0; n];
    p.series
        .iter()
        .map(|ser| {
            (0..n)
                .map(|i| {
                    let v = ser.values.get(i).copied().flatten().unwrap_or(0.0);
                    if p.stack == 0 {
                        return (floor, v);
                    }
                    let (u, d) = sums(p, i);
                    let from = base[i];
                    base[i] += if p.stack == 2 {
                        v / (u - d).max(1e-300)
                    } else {
                        v
                    };
                    (from, base[i])
                })
                .collect()
        })
        .collect()
}

fn slabs(c: &mut Canvas<'_, '_>, p: &Plot, st: &Stage<'_>, back: f64, labels: &mut Labels) {
    let eye = st.v.eye();
    let deep = st.row / (1.0 + back);
    let levels = layers(p, st.s);
    let z = |k: usize| {
        let r = if p.stack == 0 { k as f64 } else { 0.0 };
        (r + 0.5) * st.row - deep / 2.0
    };
    let mut order: Vec<usize> = (0..p.series.len()).collect();
    if p.stack == 0 {
        far_first(&mut order, z, eye[2]);
    }
    for k in order {
        let (ser, l) = (&p.series[k], &levels[k]);
        let color = solid(&c.fill(ser, None, false));
        let line = c.stroke(ser.e.kid("spPr").cloned().as_ref(), None);
        let (z0, z1) = (z(k), z(k) + deep);
        let x = |i: usize| st.slots.point(i) * st.long();
        let at = |i: usize, v: f64, z: f64| st.v.at(st.spot(x(i), st.s.at(v), z));
        let n = l.len();
        if n < 2 {
            continue;
        }
        let mut tops: Vec<usize> = (0..n - 1).collect();
        far_first(&mut tops, |i| (x(i) + x(i + 1)) / 2.0, eye[0]);
        for i in tops {
            let (a, b) = (l[i].1, l[i + 1].1);
            let q = [
                at(i, a, z0),
                at(i + 1, b, z0),
                at(i + 1, b, z1),
                at(i, a, z1),
            ];
            sheet(c, &q, dim(color, 0.74), line.as_ref());
        }
        // 露出来的那一头，和离眼睛近的那一面。
        let end = if (eye[0] > st.v.size[0] / 2.0) == !st.slots.backwards {
            n - 1
        } else {
            0
        };
        let (a, b) = l[end];
        let q = [
            at(end, a, z0),
            at(end, b, z0),
            at(end, b, z1),
            at(end, a, z1),
        ];
        sheet(c, &q, dim(color, 0.6), line.as_ref());
        let front = if eye[2] > st.v.size[2] / 2.0 { z1 } else { z0 };
        let mut q: Vec<_> = (0..n).map(|i| at(i, l[i].1, front)).collect();
        q.extend((0..n).rev().map(|i| at(i, l[i].0, front)));
        sheet(c, &q, color, line.as_ref());
        for (i, v) in l.iter().enumerate() {
            if let Some((t, ty, _)) = c.point_label(&p.e, ser, i, None) {
                let q = at(i, (v.0 + v.1) / 2.0, front);
                labels.push((q.0, q.1, "middle", ty, t));
            }
        }
    }
}

fn ribbons(c: &mut Canvas<'_, '_>, p: &Plot, st: &Stage<'_>, back: f64, labels: &mut Labels) {
    let eye = st.v.eye();
    let deep = st.row / (1.0 + back);
    let levels = layers(p, st.s);
    let z = |k: usize| {
        let r = if p.stack == 0 { k as f64 } else { 0.0 };
        (r + 0.5) * st.row - deep / 2.0
    };
    let mut order: Vec<usize> = (0..p.series.len()).collect();
    if p.stack == 0 {
        far_first(&mut order, z, eye[2]);
    }
    for k in order {
        let (ser, l) = (&p.series[k], &levels[k]);
        let props = ser.e.kid("spPr").cloned();
        // 带子的颜色写在填充里，老一点的写在线里。
        let color = match c.fill(ser, None, false) {
            Fill::None => c
                .stroke(props.as_ref(), None)
                .map_or_else(|| c.accent(ser.index), |l| l.color),
            f => solid(&f),
        };
        let (z0, z1) = (z(k), z(k) + deep);
        let x = |i: usize| st.slots.point(i) * st.long();
        let spot = |i: usize, v: f64, z: f64| st.spot(x(i), st.s.at(v), z);
        let mut parts: Vec<usize> = (0..l.len().saturating_sub(1)).collect();
        far_first(&mut parts, |i| (x(i) + x(i + 1)) / 2.0, eye[0]);
        for i in parts {
            let known = |i: usize| ser.values.get(i).copied().flatten().is_some();
            if !known(i) || !known(i + 1) {
                continue;
            }
            let (a, b) = (l[i].1, l[i + 1].1);
            let q = [
                spot(i, a, z0),
                spot(i + 1, b, z0),
                spot(i + 1, b, z1),
                spot(i, a, z1),
            ];
            let n = cross(q[0], q[1], q[2]);
            let n = if n[1] < 0.0 { n.map(|v| -v) } else { n };
            let slope = n[0] / n[1].hypot(n[0]).max(1e-12);
            let q = q.map(|p| st.v.at(p));
            sheet(c, &q, dim(color, 0.8 - 0.25 * slope), None);
        }
        for (i, v) in l.iter().enumerate() {
            if let Some((t, ty, _)) = c.point_label(&p.e, ser, i, None) {
                let q = st.v.at(spot(i, v.1, (z0 + z1) / 2.0));
                labels.push((q.0, q.1 - ty.size, "middle", ty, t));
            }
        }
    }
}

/// 多边形在 `lo..hi` 这一层里的部分；第二个分量是值。
fn slice(p: &[(Point, f64)], lo: f64, hi: f64) -> Vec<(Point, f64)> {
    let cut = |p: Vec<(Point, f64)>, keep: &dyn Fn(f64) -> bool, at: f64| {
        let mut out = Vec::new();
        for (a, b) in p.iter().zip(p.iter().cycle().skip(1)) {
            if keep(a.1) {
                out.push(*a);
            }
            if keep(a.1) != keep(b.1) {
                let k = (at - a.1) / (b.1 - a.1);
                out.push((std::array::from_fn(|i| a.0[i] + (b.0[i] - a.0[i]) * k), at));
            }
        }
        out
    };
    let p = cut(p.to_vec(), &|v| v >= lo, lo);
    cut(p, &|v| v <= hi, hi)
}

fn surface(c: &mut Canvas<'_, '_>, p: &Plot, st: &Stage<'_>, bands: &Bands) {
    let (cols, rows) = (st.slots.n, st.rows);
    if cols < 2 || rows < 2 {
        return;
    }
    let eye = st.v.eye();
    let d = st.v.size[2];
    let z = |k: usize| k as f64 / (rows - 1) as f64 * d;
    let x = |i: usize| st.slots.point(i) * st.long();
    let node = |i: usize, k: usize| {
        let v = p.series[k].values.get(i).copied().flatten().unwrap_or(0.0);
        ([x(i), st.s.at(v) * st.v.size[1], z(k)], v)
    };
    let wire = p.e.on("wireframe") == Some(true);
    let mut deep: Vec<usize> = (0..rows - 1).collect();
    far_first(&mut deep, |k| (z(k) + z(k + 1)) / 2.0, eye[2]);
    let mut wide: Vec<usize> = (0..cols - 1).collect();
    far_first(&mut wide, |i| (x(i) + x(i + 1)) / 2.0, eye[0]);
    let above = matches!(st.v.sight, Sight::Turned { tilt, .. } if tilt.1.abs() < 0.02);
    for &k in &deep {
        for &i in &wide {
            let q = [
                node(i, k),
                node(i + 1, k),
                node(i + 1, k + 1),
                node(i, k + 1),
            ];
            if wire {
                grid(c, st, &q, bands, i + 2 == cols, k + 2 == rows);
                continue;
            }
            let mut halves = [[q[0], q[1], q[2]], [q[0], q[2], q[3]]];
            let mid = |h: &[(Point, f64); 3]| {
                let m: Point = std::array::from_fn(|i| h.iter().map(|p| p.0[i]).sum::<f64>() / 3.0);
                (0..3).map(|i| (m[i] - eye[i]).powi(2)).sum::<f64>()
            };
            if mid(&halves[0]) < mid(&halves[1]) {
                halves.swap(0, 1);
            }
            for h in halves {
                let n = cross(h[0].0, h[1].0, h[2].0);
                let n = if n[1] < 0.0 { n.map(|v| -v) } else { n };
                let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
                // 光从左前上方来，右边和后边的坡暗。
                let k = (n[1] * 0.55 - n[0] * 0.35 - n[2] * 0.75) / long;
                let k = if above {
                    0.95 - n[2] / long * 0.35
                } else {
                    0.72 + 0.35 * k
                };
                for b in &bands.list {
                    let part = slice(&h, b.lo, b.hi);
                    if part.len() >= 3 {
                        let pts: Vec<_> = part.iter().map(|p| st.v.at(p.0)).collect();
                        sheet(c, &pts, dim(b.color, k.clamp(0.4, 1.1)), None);
                    }
                }
            }
        }
    }
}

/// 曲面图的线框：格子的边和每层的交界。
fn grid(
    c: &mut Canvas<'_, '_>,
    st: &Stage<'_>,
    q: &[(Point, f64); 4],
    bands: &Bands,
    last_col: bool,
    last_row: bool,
) {
    let mut sides = vec![(q[0], q[1]), (q[0], q[3])];
    if last_col {
        sides.push((q[1], q[2]));
    }
    if last_row {
        sides.push((q[3], q[2]));
    }
    for (a, b) in sides {
        for band in &bands.list {
            let (lo, hi) = (a.1.min(b.1), a.1.max(b.1));
            if hi < band.lo || lo > band.hi || (lo == hi && lo == band.hi) {
                continue;
            }
            let at = |v: f64| {
                let k = if hi - lo < 1e-12 {
                    0.0
                } else {
                    (v - a.1) / (b.1 - a.1)
                };
                st.v.at(std::array::from_fn(|i| a.0[i] + (b.0[i] - a.0[i]) * k))
            };
            let (from, to) = if hi - lo < 1e-12 {
                (st.v.at(a.0), st.v.at(b.0))
            } else {
                (at(lo.max(band.lo)), at(hi.min(band.hi)))
            };
            c.line(from, to, &Line::plain(band.color, 0.75));
        }
    }
    for h in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
        for band in bands.list.iter().skip(1) {
            let mut cuts = Vec::new();
            for (a, b) in [(h[0], h[1]), (h[1], h[2]), (h[2], h[0])] {
                if (a.1 < band.lo) != (b.1 < band.lo) {
                    let k = (band.lo - a.1) / (b.1 - a.1);
                    let m: Point = std::array::from_fn(|i| a.0[i] + (b.0[i] - a.0[i]) * k);
                    cuts.push(st.v.at(m));
                }
            }
            if let [a, b] = cuts[..] {
                c.line(a, b, &Line::plain(band.color, 0.75));
            }
        }
    }
}

/// 立体饼：一块圆饼斜着看。
pub fn pie(c: &mut Canvas<'_, '_>, p: &Plot, chart: &El, room: Area) {
    let Some(s) = p.series.first() else { return };
    let v = chart.kid("view3D");
    let get = |n: &str, d: f64| v.and_then(|v| v.val_num(n)).unwrap_or(d);
    let first = get("rotY", 0.0) + p.e.val_num("firstSliceAng").unwrap_or(0.0);
    let Sight::Turned { tilt, far, .. } = sight(
        &El::new(super::super::xml::Node {
            kids: v.cloned().into_iter().collect(),
            ..Default::default()
        }),
        false,
    ) else {
        return;
    };
    let total: f64 = s.values.iter().flatten().map(|v| v.abs()).sum();
    if total <= 0.0 {
        return;
    }
    let own = |i: usize| s.e.all("dPt").find(|d| d.val_num("idx") == Some(i as f64));
    let burst = |i: usize| {
        own(i)
            .and_then(|d| d.val_num("explosion"))
            .or_else(|| s.e.val_num("explosion"))
            .unwrap_or(0.0)
            / 100.0
    };
    let most = (0..s.values.len()).map(burst).fold(0.0, f64::max).min(1.0);
    let r = 1.0 / (1.0 + most);
    let thick = 0.38 * r * (get("hPercent", 100.0) / 100.0).clamp(0.05, 5.0) * 0.5;
    let any = p.e.kid("dLbls").is_some() || s.e.kid("dLbls").is_some();
    let named = |d: &El| {
        ["showVal", "showPercent", "showCatName", "showSerName"]
            .iter()
            .any(|n| d.on(n) == Some(true))
    };
    let any = any
        && s.e
            .kid("dLbls")
            .or_else(|| p.e.kid("dLbls"))
            .is_some_and(named);
    let k = if any { 0.84 } else { 0.97 };
    let a = Area {
        x: room.x + room.w * (1.0 - k) / 2.0,
        y: room.y + room.h * (1.0 - k) / 2.0,
        w: room.w * k,
        h: room.h * k,
    };
    let view = View::fit(
        Sight::Turned {
            turn: (0.0, 1.0),
            tilt,
            far,
        },
        a,
        [2.0, thick, 2.0],
    );
    // 盒子的角比圆大，放大到圆刚好碰边。
    let rim = |deg: f64, y: f64| {
        let t = deg.to_radians();
        view.raw([1.0 + t.sin(), y, 1.0 + t.cos()])
    };
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for i in 0..120 {
        for y in [0.0, thick] {
            let q = rim(f64::from(i) * 3.0, y);
            b = [b[0].min(q.0), b[1].min(q.1), b[2].max(q.0), b[3].max(q.1)];
        }
    }
    let scale = (a.w / (b[2] - b[0])).min(a.h / (b[3] - b[1]));
    let view = View {
        scale,
        x: a.x + a.w / 2.0 - (b[0] + b[2]) / 2.0 * scale,
        y: a.y + a.h / 2.0 + (b[1] + b[3]) / 2.0 * scale,
        ..view
    };
    // 每块从几度到几度。
    let mut at = first;
    let mut parts = Vec::new();
    for (i, v) in s.values.iter().enumerate() {
        let sweep = v.unwrap_or(0.0).abs() / total * 360.0;
        if sweep > 0.0 {
            parts.push((i, at, sweep));
        }
        at += sweep;
    }
    // 后面的先画，前面的盖住它。
    let mut order: Vec<usize> = (0..parts.len()).collect();
    let deep = |j: usize| {
        let (_, at, sweep) = parts[j];
        // 一块里最靠前的地方。
        let mut low = f64::MAX;
        for k in 0..=8 {
            low = low.min((at + sweep * f64::from(k) / 8.0).to_radians().cos());
        }
        (at + sweep / 2.0).to_radians().cos() + low * 0.01
    };
    order.sort_by(|a, b| deep(*b).total_cmp(&deep(*a)));
    let mut labels: Labels = Vec::new();
    let mut lids = Vec::new();
    for j in order {
        let (i, at, sweep) = parts[j];
        let mid = (at + sweep / 2.0).to_radians();
        let out = burst(i).min(1.0) * r;
        let (ox, oz) = (1.0 + out * mid.sin(), 1.0 + out * mid.cos());
        let spot = |deg: f64, k: f64, y: f64| {
            let t = deg.to_radians();
            view.at([ox + r * k * t.sin(), y, oz + r * k * t.cos()])
        };
        let color = solid(&c.fill(s, Some(i), p.e.on("varyColors").unwrap_or(true)));
        let props = own(i)
            .and_then(|d| d.kid("spPr"))
            .or_else(|| s.e.kid("spPr"))
            .cloned();
        let line = c.stroke(props.as_ref(), None).map(|l| Line {
            width: l.width.min(0.75),
            ..l
        });
        // 切开的两面。
        if out > 0.0 || sweep < 359.9 && burst_near(&parts, j, &burst) {
            for (deg, turn) in [(at, 1.0), (at + sweep, -1.0)] {
                let q = [
                    spot(deg, 0.0, 0.0),
                    spot(deg, 1.0, 0.0),
                    spot(deg, 1.0, thick),
                    spot(deg, 0.0, thick),
                ];
                if facing(&q) * turn > 0.0 {
                    sheet(c, &q, dim(color, 0.42), None);
                }
            }
        }
        // 外面一圈，左边亮右边暗。
        let n = (sweep / 4.0).ceil().max(1.0) as usize;
        let step = sweep / n as f64;
        for k in 0..n {
            let (d0, d1) = (at + step * k as f64, at + step * (k + 1) as f64);
            let q = [
                spot(d0, 1.0, 0.0),
                spot(d1, 1.0, 0.0),
                spot(d1, 1.0, thick),
                spot(d0, 1.0, thick),
            ];
            if facing(&q) > 0.0 {
                let x = f64::midpoint(d0, d1).to_radians().sin();
                sheet(c, &q, dim(color, 0.6 - 0.21 * x), None);
            }
        }
        let mut lid = Vec::new();
        if sweep < 359.9 {
            lid.push(spot(at, 0.0, thick));
        }
        lid.extend((0..=n).map(|k| spot(at + step * k as f64, 1.0, thick)));
        let lid = (lid, color, line);
        if most > 0.0 {
            sheet(c, &lid.0, lid.1, lid.2.as_ref());
        } else {
            lids.push(lid);
        }
        let share = sweep / 360.0;
        if let Some((t, mut ty, pos)) = c.point_label(&p.e, s, i, Some(share)) {
            if let Some(g) = &mut ty.tag {
                g.root = Some(spot(at + sweep / 2.0, 1.0, thick));
            }
            let inside =
                matches!(pos.as_str(), "ctr" | "inEnd") || (pos != "outEnd" && share > 0.08);
            let k = match pos.as_str() {
                "ctr" => 0.6,
                "inEnd" => 0.8,
                _ if inside => 0.7,
                _ => 1.04,
            };
            // 靠近眼睛的一边，字放在侧面的下面，不盖住侧面。
            let front = !inside && mid.cos() < 0.0;
            let mut q = spot(at + sweep / 2.0, k, if front { 0.0 } else { thick });
            if !inside {
                q = super::beyond(q, (mid.sin(), -mid.cos()), &t, ty.size);
            }
            if let Some(g) = &mut ty.tag {
                g.swing(spot(at, 0.0, thick), q);
            }
            labels.push((q.0, q.1, "middle", ty, t));
        }
    }
    for (p, color, line) in lids {
        sheet(c, &p, color, line.as_ref());
    }
    for (x, y, anchor, ty, t) in labels {
        c.lines(x, y, anchor, &ty, &t);
    }
}

/// 旁边的块挪开了，自己的切面就露出来了。
fn burst_near(parts: &[(usize, f64, f64)], j: usize, burst: &dyn Fn(usize) -> f64) -> bool {
    let n = parts.len();
    [(j + 1) % n, (j + n - 1) % n]
        .iter()
        .any(|k| burst(parts[*k].0) > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(sight: Sight) -> View {
        let a = Area {
            x: 10.0,
            y: 20.0,
            w: 300.0,
            h: 120.0,
        };
        View::fit(sight, a, [1.0, 0.3, 0.4])
    }

    /// 投出来不出界，有一个方向正好占满。
    #[test]
    fn boxes_fill_the_room() {
        for s in [
            Sight::Slant(0.342, 0.259),
            Sight::Turned {
                turn: 20f64.to_radians().sin_cos(),
                tilt: 15f64.to_radians().sin_cos(),
                far: 1.87,
            },
        ] {
            let v = view(s);
            let p: Vec<_> = v.corners().iter().map(|p| v.at(*p)).collect();
            let (x, y): (Vec<f64>, Vec<f64>) = p.into_iter().unzip();
            let ends = |v: &[f64]| {
                let f = |g: fn(f64, f64) -> f64| v.iter().copied().reduce(g).unwrap();
                (f(f64::min), f(f64::max))
            };
            let (x, y) = (ends(&x), ends(&y));
            assert!(x.0 > 9.9 && x.1 < 310.1 && y.0 > 19.9 && y.1 < 140.1);
            assert!((x.1 - x.0 - 300.0).abs() < 0.1 || (y.1 - y.0 - 120.0).abs() < 0.1);
            // 向右转 20 度：右前角离眼睛最近，左墙和后墙看得见。
            assert_eq!(v.near(), [true, true, false]);
        }
    }

    #[test]
    fn slices_by_level() {
        let p = [
            ([0.0, 0.0, 0.0], 0.0),
            ([1.0, 0.0, 0.0], 10.0),
            ([0.0, 0.0, 1.0], 10.0),
        ];
        assert_eq!(slice(&p, 0.0, 5.0).len(), 3);
        assert_eq!(slice(&p, 5.0, 10.0).len(), 4);
        assert!(slice(&p, 20.0, 30.0).len() < 3);
    }
}
