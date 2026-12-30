//! 图像上的一点实际在哪儿：天球坐标、经纬度、显微镜下的位置、地震剖面的测线和时间、流式细胞
//! 两个参数的值……；一个像素有多大，两点相距多远；还有画在图像上面的标注、坐标网格和衍射环。
//!
//! 坐标都是存着的像素，左上角是 (0, 0)，一个像素的正中在 0.5 处。

use ariadne_lang::{t, tf};
use specular_decode::Session;
use specular_decode::drawing::specular_vector::kurbo::Rect;
use specular_decode::drawing::specular_vector::{Chart, ChartAxis};
use specular_decode::science::annot::Shape;
use specular_decode::science::{ClassScheme, ScienceKind, ScienceSummary, wcs};

use crate::facts::trim;

/// 一次最多画这么多条线、这么多个点。
const LINES: usize = 4000;
const POINTS: usize = 200_000;

/// 一个像素多长。
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Metres(f64),
    /// 天上的角度，角秒。
    Arc(f64),
    Other(f64, String),
}

/// 长度单位合多少米；别的单位是 `None`。
fn metres(unit: &str) -> Option<f64> {
    Some(match unit.trim() {
        "km" => 1e3,
        "m" | "metre" | "meter" | "metres" | "meters" => 1.0,
        "cm" => 1e-2,
        "mm" => 1e-3,
        "µm" | "μm" | "um" | "micron" | "microns" => 1e-6,
        "nm" => 1e-9,
        "Å" | "A" | "Angstrom" | "angstrom" | "Ang" => 1e-10,
        "pm" => 1e-12,
        "fm" => 1e-15,
        _ => return None,
    })
}

/// 留 `n` 位有效数字。
fn rough(v: f64, n: i32) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".to_owned();
    }
    let size = v.abs().log10().floor() as i32;
    if !(-6..=9).contains(&size) {
        return ariadne_lang::decimal(format!("{v:.*e}", (n - 1).max(0) as usize));
    }
    trim(v, (n - 1 - size).clamp(0, 9) as usize).replace('-', "−")
}

/// 换成合适的单位写出来的长度。
pub fn length(m: f64) -> String {
    let own = [
        (1e3, "km"),
        (1.0, "m"),
        (1e-3, "mm"),
        (1e-6, "µm"),
        (1e-9, "nm"),
        (1e-12, "pm"),
    ];
    let a = m.abs();
    let (k, unit) = (own.into_iter())
        .find(|(k, _)| a >= k * 0.999_999)
        .unwrap_or((
            if a == 0.0 { 1.0 } else { 1e-12 },
            if a == 0.0 { "m" } else { "pm" },
        ));
    format!("{} {unit}", rough(m / k, 5))
}

fn angle(arcsec: f64) -> String {
    match arcsec {
        a if a < 60.0 => format!("{}″", rough(a, 4)),
        a if a < 3600.0 => format!("{}′", rough(a / 60.0, 4)),
        a => format!("{}°", rough(a / 3600.0, 4)),
    }
}

fn quantity(v: f64, unit: &str) -> String {
    match metres(unit) {
        Some(k) => length(v * k),
        None => format!("{} {}", rough(v, 6), unit.trim())
            .trim_end()
            .to_owned(),
    }
}

impl Step {
    /// `n` 个像素有多长。
    pub fn times(&self, n: f64) -> String {
        match self {
            Step::Metres(m) => length(m * n),
            Step::Arc(a) => angle(a * n),
            Step::Other(v, unit) => quantity(v * n, unit),
        }
    }

    /// 比例尺：不超过 `most` 个像素的整数长度，是几个像素、怎么写。
    pub fn bar(&self, most: f64) -> Option<(f64, String)> {
        const ARC: [f64; 27] = [
            0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 20.0,
            30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1200.0, 1800.0, 3600.0, 7200.0, 18000.0,
            36000.0,
        ];
        let (Step::Metres(one) | Step::Arc(one) | Step::Other(one, _)) = *self;
        let long = one * most;
        if !(long.is_finite() && long > 0.0) {
            return None;
        }
        let own = match self {
            Step::Arc(_) => ARC.into_iter().rfind(|a| *a <= long)?,
            _ => {
                let ten = 10f64.powf(long.log10().floor());
                let own = [5.0, 2.0, 1.0].map(|k| k * ten);
                own.into_iter().find(|v| *v <= long * (1.0 + 1e-9))?
            }
        };
        Some((own / one, self.times(own / one)))
    }
}

/// 天球坐标除了平面以外的几根轴停在哪儿。
fn rest(c: &ScienceSummary, w: &wcs::Wcs, index: &[u32]) -> Vec<usize> {
    let mut all = vec![0; w.axes.len().saturating_sub(2)];
    for (a, i) in c.axes.iter().zip(index) {
        if let Some(k) = a.wcs_axis.and_then(|k| k.checked_sub(2))
            && let Some(own) = all.get_mut(k)
        {
            *own = *i as usize;
        }
    }
    all
}

fn sky(frame: &wcs::Frame, lng: f64, lat: f64) -> String {
    let lng = lng.rem_euclid(360.0);
    match frame {
        wcs::Frame::Equatorial { .. } => {
            let (ra, dec) = (wcs::hms(lng), wcs::dms(lat));
            tf!("赤经 {ra}  赤纬 {dec}", ra = ra, dec = dec)
        }
        _ => {
            let own = |v: f64| format!("{}°", ariadne_lang::decimal(format!("{v:.4}")));
            tf!("经度 {lon}  纬度 {lat}", lon = own(lng), lat = own(lat))
        }
    }
}

/// 这一点实际在哪儿；没写实际位置的返回 `None`。
pub fn place(s: &dyn Session, x: f64, y: f64) -> Option<String> {
    let now = crate::slices::now(s)?;
    let c = now.session.science()?;
    let mut parts = spot(c, &now.index, x, y);
    if let Some(o) = &c.orientations {
        let at = |v: f64, long: u32, n: usize| (v * n as f64 / f64::from(long.max(1))) as usize;
        if let Some((e, phase)) = o.at(at(x, c.width, o.width), at(y, c.height, o.height)) {
            parts.extend(phase.map(|p| p.name.clone()));
            if e.iter().all(|a| a.is_finite()) {
                let [a, b, d] = [e[0], e[1], e[2]].map(|a| trim(f64::from(a).to_degrees(), 1));
                parts.push(format!("φ1 {a}°  Φ {b}°  φ2 {d}°"));
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("    "))
}

fn spot(c: &ScienceSummary, index: &[u32], x: f64, y: f64) -> Vec<String> {
    if let Some(own) = &c.cytometry {
        let (a, b) = own.values_at(index, x, y);
        let one = |(name, v): (String, f64)| format!("{name} {}", rough(v, 4));
        return a.into_iter().chain(b).map(one).collect();
    }
    if let Some(own) = &c.mesh {
        let Some(h) = own.at(x, y, index) else {
            return Vec::new();
        };
        return vec![match own.facts().geographic {
            true => crate::lonlat((h.x, h.y)),
            false => format!("X {}  Y {}", rough(h.x, 8), rough(h.y, 8)),
        }];
    }
    if let Some(own) = &c.seismic {
        let p = own.at(index, x as u32, y as u32);
        let mut all = Vec::new();
        all.extend(p.inline.map(|n| tf!("主测线 {n}", n = n)));
        all.extend(p.crossline.map(|n| tf!("联络测线 {n}", n = n)));
        match p.trace {
            Some(n) => all.push(tf!("地震道 {n}", n = n)),
            None => all.push(t!("此处无数据").to_owned()),
        }
        all.extend(p.cdp.filter(|n| *n != 0).map(|n| format!("CDP {n}")));
        let unit = if own.depth { &*own.unit } else { "ms" };
        let v = format!("{} {unit}", rough(p.time, 7)).trim_end().to_owned();
        all.push(match own.depth {
            true => tf!("深度 {value}", value = v),
            false => tf!("时间 {value}", value = v),
        });
        return all;
    }
    if let Some(w) = &c.wcs
        && let Some(own) = &w.celestial
        && let Some((l, b)) = w.sky_at(x, y, &rest(c, w, index))
    {
        return vec![sky(&own.frame, l, b)];
    }
    if let Some(g) = &c.geo {
        let (mx, my) = g.map_at(x, y);
        let world = g.crs.as_ref().and_then(|c| c.to_wgs84(mx, my));
        return vec![match world {
            Some(p) => crate::lonlat(p),
            None => format!("X {}  Y {}", trim(mx, 3), trim(my, 3)),
        }];
    }
    if let Some(p) = c.lonlat.as_ref().and_then(|g| g.at(x, y)) {
        return vec![crate::lonlat(p)];
    }
    if let Some(p) = c.diffraction.as_ref().and_then(|g| g.at(x, y)) {
        return vec![format!(
            "2θ {}°  d {} Å  q {} Å⁻¹",
            rough(p.two_theta, 4),
            rough(p.d, 4),
            rough(p.q, 4)
        )];
    }
    if let Some(own) = &c.root {
        let bins = own.bins_at(x as u32, y as u32, index);
        if !own.points.is_empty() {
            let p = bins
                .first()
                .and_then(|b| own.points.get((*b as usize).checked_sub(1)?));
            let one = |p: &(f64, f64)| format!("x {}  y {}", rough(p.0, 6), rough(p.1, 6));
            return p.map(one).into_iter().collect();
        }
        let all = own.axes.iter().zip(&bins).zip(["x", "y", "z"]);
        let one = all.filter_map(|((a, b), name)| {
            let range = match a.label(*b) {
                Some(l) => l.to_owned(),
                None => {
                    let (low, high) = a.bin_range(*b)?;
                    format!("{} – {}", quantity(low, &a.unit), quantity(high, &a.unit))
                }
            };
            let title = a.title.trim();
            Some(format!(
                "{} {range}",
                if title.is_empty() { name } else { title }
            ))
        });
        return one.collect();
    }
    let Some(p) = &c.pixel else {
        return Vec::new();
    };
    let (x, y) = (p.x.at(x.floor()), p.y.at(y.floor()));
    vec![format!(
        "X {}  Y {}",
        quantity(x, &p.unit_x),
        quantity(y, &p.unit_y)
    )]
}

/// 横向一个像素多长；横竖不是同一种东西（一边波长一边时间）的返回 `None`。
pub fn step(s: &dyn Session) -> Option<Step> {
    let now = crate::slices::now(s)?;
    let c = now.session.science()?;
    let (x, y) = (f64::from(c.width) / 2.0, f64::from(c.height) / 2.0);
    if c.cytometry.is_some() || c.seismic.is_some() || c.root.is_some() || frame(s).is_some() {
        return None;
    }
    if let Some(w) = c.wcs.as_ref().filter(|w| w.celestial.is_some()) {
        let own = w.scale_at(x, y, &rest(c, w, &now.index));
        return own.or_else(|| w.arcsec_per_pixel()).map(Step::Arc);
    }
    if let Some(g) = &c.geo {
        return g.metres_per_pixel(x, y).map(Step::Metres);
    }
    let p = c.pixel.as_ref()?;
    let own = p.x.step.abs();
    if !(own.is_finite() && own > 0.0) {
        return None;
    }
    Some(match metres(&p.unit_x) {
        Some(k) => Step::Metres(own * k),
        None => Step::Other(own, p.unit_x.trim().to_owned()),
    })
}

/// 两点之间有多远；说不准的（两边单位不一样）分开说。
pub fn apart(s: &dyn Session, a: (f64, f64), b: (f64, f64)) -> Option<String> {
    let now = crate::slices::now(s)?;
    let c = now.session.science()?;
    if let Some(w) = &c.wcs
        && w.celestial.is_some()
    {
        let rest = rest(c, w, &now.index);
        let (p, q) = (w.sky_at(a.0, a.1, &rest)?, w.sky_at(b.0, b.1, &rest)?);
        let (la, lb) = (p.1.to_radians(), q.1.to_radians());
        let (dy, dx) = ((lb - la) / 2.0, (q.0 - p.0).to_radians() / 2.0);
        let h = dy.sin().powi(2) + la.cos() * lb.cos() * dx.sin().powi(2);
        let own = 2.0 * h.sqrt().clamp(0.0, 1.0).asin();
        return Some(angle(own.to_degrees() * 3600.0));
    }
    if let Some(g) = &c.geo {
        let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let m = g.metres_per_pixel(middle.0, middle.1)?;
        return Some(length(m * (a.0 - b.0).hypot(a.1 - b.1)));
    }
    let p = c.pixel.as_ref()?;
    let (dx, dy) = ((a.0 - b.0) * p.x.step, (a.1 - b.1) * p.y.step);
    match (metres(&p.unit_x), metres(&p.unit_y)) {
        (Some(k), Some(l)) => Some(length((dx * k).hypot(dy * l))),
        _ if p.unit_x.trim() == p.unit_y.trim() => Some(quantity(dx.hypot(dy), &p.unit_x)),
        _ => Some(format!(
            "ΔX {}  ΔY {}",
            quantity(dx.abs(), &p.unit_x),
            quantity(dy.abs(), &p.unit_y)
        )),
    }
}

/// 数值代表的类别（云检测、地物分类）。
pub(crate) fn class(scheme: ClassScheme, v: f32) -> Option<&'static str> {
    Some(match (scheme, scheme.class_of(v)?) {
        (ClassScheme::Sentinel2Scl, 0) => t!("无数据"),
        (ClassScheme::Sentinel2Scl, 1) => t!("饱和或缺陷像素"),
        (ClassScheme::Sentinel2Scl, 2) => t!("暗区"),
        (ClassScheme::Sentinel2Scl, 3) => t!("云影"),
        (ClassScheme::Sentinel2Scl, 4) => t!("植被"),
        (ClassScheme::Sentinel2Scl, 5) => t!("无植被"),
        (ClassScheme::Sentinel2Scl, 6) => t!("水体"),
        (ClassScheme::Sentinel2Scl, 7) => t!("未分类"),
        (ClassScheme::Sentinel2Scl, 8) => t!("云（中等概率）"),
        (ClassScheme::Sentinel2Scl, 9) => t!("云（高概率）"),
        (ClassScheme::Sentinel2Scl, 10) | (ClassScheme::Sentinel2L1cMask, 2) => t!("薄卷云"),
        (ClassScheme::Sentinel2Scl, _) | (ClassScheme::Sentinel2L1cMask, 3) => t!("雪或冰"),
        (ClassScheme::Sentinel2L1cMask, 0) => t!("晴空"),
        (ClassScheme::Sentinel2L1cMask, _) => t!("厚云"),
    })
}

/// 数据质量的各个标志位：`0, 3, 31`。
pub(crate) fn flags(v: f32) -> Option<String> {
    if !(v > 0.0 && v.fract() == 0.0 && v < 16_777_216.0) {
        return None;
    }
    let n = v as u32;
    let all: Vec<String> = (0..24)
        .filter(|b| n >> b & 1 == 1)
        .map(|b| b.to_string())
        .collect();
    Some(all.join(", "))
}

/// 整幅图像就是一张坐标图的：两根轴，和自带的刻度（在横轴、纵轴的几分之几处，怎么写）。
pub struct Frame {
    pub chart: Chart,
    pub ticks: Option<[Vec<(f64, String)>; 2]>,
}

/// 横竖各有含义的图像：流式细胞、地震剖面、直方图、光谱相机。
pub fn frame(s: &dyn Session) -> Option<Frame> {
    let now = crate::slices::now(s)?;
    let c = now.session.science()?;
    let axis = |title: &str, unit: &str, start: f64, end: f64| ChartAxis {
        title: title.to_owned(),
        unit: unit.trim().to_owned(),
        start,
        end,
        log: false,
    };
    let (w, h) = (f64::from(c.width), f64::from(c.height));
    let mut ticks = None;
    let (x, y) = if let Some(own) = &c.cytometry {
        let n = f64::from(own.bins).max(1.0);
        let name = |k: usize| own.axis(&now.index, k).and_then(|(p, _)| own.names.get(p));
        let mut all = [Vec::new(), Vec::new()];
        for ((x0, y0), (x1, _), label) in own.ticks(&now.index) {
            match x0 == x1 {
                true => all[0].push((f64::from(x0) / n, label)),
                false => all[1].push((1.0 - f64::from(y0) / n, label)),
            }
        }
        ticks = Some(all);
        let own = |k| name(k).map_or("", |s| s.as_str());
        (axis(own(0), "", 0.0, 1.0), axis(own(1), "", 0.0, 1.0))
    } else if let Some(own) = &c.seismic {
        let numbers = &own.crosslines;
        let across = match (numbers.first(), numbers.last()) {
            (Some(a), Some(b)) if a != b => {
                let half = f64::from(b - a) / (numbers.len() - 1) as f64 / 2.0;
                let (a, b) = (f64::from(*a) - half, f64::from(*b) + half);
                axis(t!("联络测线"), "", a, b)
            }
            _ => {
                let last = own.traces.last().map_or(w, |n| f64::from(*n) + 1.0);
                axis(t!("地震道"), "", 1.0, last.max(2.0))
            }
        };
        let (title, unit) = match own.depth {
            true => (t!("深度"), &*own.unit),
            false => (t!("时间"), "ms"),
        };
        (across, axis(title, unit, own.t0 + own.dt * h, own.t0))
    } else if let Some(own) = &c.root {
        let [x, y, ..] = &own.axes[..] else {
            return None;
        };
        if x.pixel_bins.is_empty() || y.pixel_bins.is_empty() || !own.points.is_empty() {
            return None;
        }
        (
            axis(&x.title, &x.unit, x.min, x.max),
            axis(&y.title, &y.unit, y.min, y.max),
        )
    } else {
        let p = c.pixel.as_ref()?;
        let alike = p.unit_x.trim() == p.unit_y.trim()
            || metres(&p.unit_x).is_some() && metres(&p.unit_y).is_some();
        if alike && c.kind != ScienceKind::Spectroscopy {
            return None;
        }
        let of = |l: &specular_decode::science::Linear, n: f64| (l.at(-0.5), l.at(n - 0.5));
        let ((x0, x1), (y0, y1)) = (of(&p.x, w), of(&p.y, h));
        (axis("", &p.unit_x, x0, x1), axis("", &p.unit_y, y1, y0))
    };
    let fine = |a: &ChartAxis| a.start.is_finite() && a.end.is_finite() && a.start != a.end;
    (fine(&x) && fine(&y)).then(|| Frame {
        chart: Chart {
            frame: Rect::new(0.0, 0.0, 1.0, 1.0),
            x,
            y,
            marks: Vec::new(),
            legend: Vec::new(),
        },
        ticks,
    })
}

/// 画在图像上面的几种东西。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// 切片的标注、晶胞里的原子。
    Marks,
    /// 天球坐标的经纬网。
    Grid,
    /// 衍射的分辨率环。
    Rings,
    /// 不规则网格的边。
    Mesh,
}

impl Over {
    pub fn name(self) -> &'static str {
        match self {
            Over::Marks => t!("标注"),
            Over::Grid => t!("坐标网格"),
            Over::Rings => t!("分辨率环"),
            Over::Mesh => t!("网格边线"),
        }
    }
}

/// 有哪几种可以画；第二个是打开时要不要就画上。
pub fn overs(s: &dyn Session) -> Vec<(Over, bool)> {
    if !crate::slices::marks(s, 1.0).is_empty() {
        return vec![(Over::Marks, true)];
    }
    let Some(now) = crate::slices::now(s) else {
        return Vec::new();
    };
    let Some(c) = now.session.science() else {
        return Vec::new();
    };
    let mut all = Vec::new();
    if c.annotations
        .as_ref()
        .is_some_and(|a| !a.set.items.is_empty())
    {
        all.push((Over::Marks, true));
    }
    if c.wcs.as_ref().is_some_and(|w| w.celestial.is_some()) {
        all.push((Over::Grid, false));
    }
    let rings = c.diffraction.as_ref().filter(|g| g.complete());
    if rings.is_some_and(|g| !g.rings(c.width, c.height).is_empty()) {
        all.push((Over::Rings, false));
    }
    if c.mesh.is_some() {
        all.push((Over::Mesh, false));
    }
    all
}

/// 一条线；`label` 写在第一个点旁边。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stroke {
    pub points: Vec<(f64, f64)>,
    pub closed: bool,
    pub color: [u8; 3],
    pub label: String,
}

pub(crate) const INK: [u8; 3] = [255, 206, 64];

/// `area` 这一块（左、上、右、下）里要画的线；`fine` 是屏幕上一个点合几个像素，比它细的略去。
pub fn strokes(s: &dyn Session, what: Over, area: [f64; 4], fine: f64) -> Vec<Stroke> {
    if what == Over::Marks {
        let own = crate::slices::marks(s, fine);
        if !own.is_empty() {
            return own;
        }
    }
    let own = || {
        let now = crate::slices::now(s)?;
        let c = now.session.science()?;
        Some(match what {
            Over::Marks => marks(c, &now.index, area, fine),
            Over::Grid => grid(c, &now.index, area),
            Over::Rings => rings(c),
            Over::Mesh => {
                let all = c.mesh.as_ref()?.edges(area, 20_000)?;
                let one = |e: [f32; 4]| Stroke {
                    points: vec![
                        (f64::from(e[0]), f64::from(e[1])),
                        (f64::from(e[2]), f64::from(e[3])),
                    ],
                    color: INK,
                    ..Stroke::default()
                };
                all.into_iter().map(one).collect()
            }
        })
    };
    own().unwrap_or_default()
}

fn rings(c: &ScienceSummary) -> Vec<Stroke> {
    let all = c.diffraction.as_ref().map(|g| g.rings(c.width, c.height));
    let mut out = Vec::new();
    for r in all.unwrap_or_default() {
        for (k, points) in r.segments.into_iter().enumerate() {
            out.push(Stroke {
                points,
                color: INK,
                label: if k == 0 {
                    format!("{} Å", rough(r.d, 3))
                } else {
                    String::new()
                },
                closed: false,
            });
        }
    }
    out
}

fn marks(c: &ScienceSummary, index: &[u32], area: [f64; 4], fine: f64) -> Vec<Stroke> {
    let Some(own) = &c.annotations else {
        return Vec::new();
    };
    let mut out: Vec<Stroke> = Vec::new();
    let mut points = 0;
    for (k, a) in own.set.items.iter().enumerate() {
        let (x0, y0, x1, y1) = a.bounds();
        let seen = x1 >= area[0] && x0 <= area[2] && y1 >= area[1] && y0 <= area[3];
        if !seen || own.opacity(k, index).is_none_or(|o| o < 0.5) {
            continue;
        }
        let color = a.colour.unwrap_or(INK);
        let label = if a.name.is_empty() {
            a.group.clone()
        } else {
            a.name.clone()
        };
        let mut add = |points: Vec<(f64, f64)>, closed, label: String| {
            out.push(Stroke {
                points,
                closed,
                color,
                label,
            });
        };
        let r = 5.0 * fine;
        match a.shape {
            Shape::Point | Shape::Points => {
                for (n, (x, y)) in a.points.iter().take(LINES).enumerate() {
                    let own = [(-r, 0.0), (0.0, -r), (r, 0.0), (0.0, r)];
                    let own = own.map(|(dx, dy)| (x + dx, y + dy));
                    add(
                        own.to_vec(),
                        true,
                        if n == 0 { label.clone() } else { String::new() },
                    );
                }
            }
            Shape::Arrow | Shape::Ruler => {
                let mut own = a.points.clone();
                if let (Shape::Arrow, [from, to, ..]) = (a.shape, &a.points[..]) {
                    let turn = (from.1 - to.1).atan2(from.0 - to.0);
                    let tip = |by: f64| {
                        let (s, c) = (turn + by).sin_cos();
                        (to.0 + 2.0 * r * c, to.1 + 2.0 * r * s)
                    };
                    own = vec![*from, *to, tip(0.4), *to, tip(-0.4)];
                }
                let label = match (a.shape, &c.pixel) {
                    (Shape::Ruler, Some(p)) => match (metres(&p.unit_x), metres(&p.unit_y)) {
                        (Some(k), Some(l)) => length(a.length(p.x.step * k, p.y.step * l)),
                        _ => label,
                    },
                    _ => label,
                };
                add(own, false, label);
            }
            shape => {
                let own = a.outline(64);
                // 太小的只是一个点。
                let mut kept: Vec<(f64, f64)> = Vec::new();
                for p in own {
                    let near = kept.last().is_some_and(|q| {
                        (p.0 - q.0).abs() < fine * 0.7 && (p.1 - q.1).abs() < fine * 0.7
                    });
                    if !near {
                        kept.push(p);
                    }
                }
                add(kept, shape.closed(), label);
            }
        }
        points += out.last().map_or(0, |s| s.points.len());
        if out.len() >= LINES || points >= POINTS {
            break;
        }
    }
    out
}

/// 经纬网：一屏大约五条，都在整数上。
fn grid(c: &ScienceSummary, index: &[u32], area: [f64; 4]) -> Vec<Stroke> {
    let Some((w, own)) = c
        .wcs
        .as_ref()
        .and_then(|w| Some((w, w.celestial.as_ref()?)))
    else {
        return Vec::new();
    };
    let rest = rest(c, w, index);
    let (x0, y0) = (area[0].max(0.0), area[1].max(0.0));
    let (x1, y1) = (
        area[2].min(f64::from(c.width)),
        area[3].min(f64::from(c.height)),
    );
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }
    let at = |i: usize, j: usize| {
        let (u, v) = (i as f64 / 16.0, j as f64 / 16.0);
        w.sky_at(x0 + (x1 - x0) * u, y0 + (y1 - y0) * v, &rest)
    };
    let all: Vec<(f64, f64)> = (0..=16)
        .flat_map(|i| (0..=16).filter_map(move |j| at(i, j)))
        .collect();
    let Some(first) = all.first() else {
        return Vec::new();
    };
    // 经度可能跨过零度：都折到第一个点附近。
    let near = |l: f64| first.0 + (l - first.0 + 180.0).rem_euclid(360.0) - 180.0;
    let bounds = |v: &mut dyn Iterator<Item = f64>| {
        v.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)))
    };
    let (mut l0, mut l1) = bounds(&mut all.iter().map(|p| near(p.0)));
    let (mut b0, mut b1) = bounds(&mut all.iter().map(|p| p.1));
    // 天极在画面里：所有的经度都有。
    let pole = [90.0, -90.0].into_iter().find(|b| {
        let p = w.display_of(0.0, *b, &rest);
        p.is_some_and(|(x, y)| (x0..=x1).contains(&x) && (y0..=y1).contains(&y))
    });
    if let Some(p) = pole {
        (l0, l1) = (0.0, 360.0);
        (b0, b1) = (b0.min(p), b1.max(p));
    }
    let hours = matches!(own.frame, wcs::Frame::Equatorial { .. });
    let (sl, sb) = (round_step(l1 - l0, hours), round_step(b1 - b0, false));
    let lines = |a: f64, b: f64, step: f64| {
        let (from, to) = ((a / step).ceil() as i64, (b / step + 1e-9).floor() as i64);
        (from..=to).take(40).map(move |k| k as f64 * step)
    };
    let mut out = Vec::new();
    let mut trace = |of: &dyn Fn(f64) -> (f64, f64), label: String| {
        let mut run: Vec<(f64, f64)> = Vec::new();
        let mut label = Some(label);
        for k in 0..=96 {
            let (l, b) = of(f64::from(k) / 96.0);
            let p = w.display_of(l, b, &rest).filter(|p| {
                p.0 >= x0 - 1.0 && p.0 <= x1 + 1.0 && p.1 >= y0 - 1.0 && p.1 <= y1 + 1.0
            });
            // 投影会断开的地方（全天图的边）别连过去。
            let far = |p: &(f64, f64)| {
                run.last()
                    .is_some_and(|q| (p.0 - q.0).hypot(p.1 - q.1) > (x1 - x0).max(y1 - y0) / 3.0)
            };
            let cut = p.as_ref().is_none_or(far);
            if (cut || k == 96) && run.len() + usize::from(!cut) > 1 {
                run.extend(p.filter(|_| !cut));
                out.push(Stroke {
                    points: std::mem::take(&mut run),
                    color: INK,
                    label: label.take().unwrap_or_default(),
                    closed: false,
                });
            }
            if cut {
                run.clear();
            }
            run.extend(p);
        }
    };
    for l in lines(l0, l1, sl) {
        if pole.is_some() && l >= 360.0 {
            continue;
        }
        trace(&|t| (l, b0 + (b1 - b0) * t), mark(&own.frame, l, sl, false));
    }
    for b in lines(b0, b1, sb).filter(|b| b.abs() < 90.0) {
        trace(&|t| (l0 + (l1 - l0) * t, b), mark(&own.frame, b, sb, true));
    }
    out
}

/// 角度跨度 `span` 上取多大的一格：最多五格；赤经按时、分、秒取整。
fn round_step(span: f64, hours: bool) -> f64 {
    const STEPS: [f64; 21] = [
        1.0, 2.0, 5.0, 10.0, 15.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1200.0, 1800.0,
        3600.0, 7200.0, 10800.0, 18000.0, 36000.0, 54000.0, 108_000.0,
    ];
    let unit = if hours { 15.0 / 3600.0 } else { 1.0 / 3600.0 };
    let own = STEPS
        .into_iter()
        .map(|s| s * unit)
        .find(|s| span / s <= 5.0);
    own.unwrap_or(if hours { 60.0 } else { 45.0 })
}

/// 网格线旁边的字：格子多大就写到哪一位。
fn mark(frame: &wcs::Frame, v: f64, step: f64, lat: bool) -> String {
    let equatorial = matches!(frame, wcs::Frame::Equatorial { .. });
    let cut = |s: String, n: usize| s.chars().take(n).collect::<String>();
    match (equatorial, lat) {
        (true, false) => {
            let h = wcs::hms(v.rem_euclid(360.0) + 1e-9);
            match step {
                s if s >= 15.0 => format!("{}h", cut(h, 2)),
                s if s >= 0.25 => cut(h, 5),
                _ => cut(h, 8),
            }
        }
        (true, true) => {
            let d = wcs::dms(v + 1e-9 * v.signum());
            match step {
                s if s >= 1.0 => format!("{}°", cut(d, 3)),
                s if s >= 1.0 / 60.0 => cut(d, 6),
                _ => cut(d, 9),
            }
        }
        (_, true) => format!("{}°", trim(v, 4)),
        _ => format!("{}°", trim(v.rem_euclid(360.0), 4)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_have_round_lengths() {
        let (n, text) = Step::Metres(2.5e-10).bar(140.0).unwrap();
        assert_eq!((n.round(), &*text), (80.0, "20 nm"));
        let (n, text) = Step::Arc(0.4).bar(140.0).unwrap();
        assert_eq!((n.round(), &*text), (75.0, "30″"));
        let (_, text) = Step::Arc(30.0).bar(140.0).unwrap();
        assert_eq!(text, "1°");
        assert_eq!(
            Step::Other(0.01, "1/nm".into()).bar(120.0).unwrap().1,
            "1 1/nm"
        );
        assert!(Step::Metres(0.0).bar(100.0).is_none());
        assert_eq!(length(-1.5e-6), "−1.5 µm");
        assert_eq!(length(0.0), "0 m");
        assert_eq!(length(12_500.0), "12.5 km");
    }

    #[test]
    fn steps_and_marks_of_the_sky() {
        assert_eq!(round_step(10.0, false), 2.0);
        assert!((round_step(1.0, true) - 0.25).abs() < 1e-12);
        let eq = wcs::Frame::Equatorial {
            system: "ICRS".into(),
            equinox: None,
        };
        assert_eq!(mark(&eq, 30.0, 15.0, false), "02h");
        assert_eq!(mark(&eq, 30.0, 0.25, false), "02:00");
        assert_eq!(mark(&eq, -5.0, 1.0, true), "-05°");
        assert_eq!(mark(&wcs::Frame::Galactic, -10.0, 5.0, false), "350°");
    }

    #[test]
    fn flags_of_quality() {
        assert_eq!(flags(9.0).as_deref(), Some("0, 3"));
        assert!(flags(0.0).is_none() && flags(1.5).is_none());
    }
}
