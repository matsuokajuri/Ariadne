//! 地图上的名字：地点、道路和地块的名称，按当前的放大倍数挑放得下的写上去。

use std::sync::Arc;

use specular_decode::Session;
use specular_decode::geo::GeoRef;
use specular_drawpage::kurbo::{Affine, Join, Stroke};
use specular_drawpage::{Image, Op, Paint, RenderRequest, Rgba, render};
use specular_gis::model::{Geometry, Value};

use crate::page::{marks_to_ops, shifted};
use crate::typeset::{Look, setter};

/// 这些字段里存的是名字，排在前面的先用。
const FIELDS: &[&str] = &[
    "name:zh", "name_zh", "名称", "名字", "地名", "路名", "站名", "name", "title", "label",
    "name_1", "fname",
];
/// 一屏最多写这么多，再多就看不清地图了。
const MOST: usize = 400;
/// 字号，逻辑像素。
const SIZE: f64 = 12.0;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Class {
    Line,
    Area,
    Point,
}

struct Name {
    layer: usize,
    feature: usize,
    class: Class,
    /// 在存着的画面里占的范围。
    area: [f64; 4],
    text: String,
}

/// 一张地图上所有有名字的东西。
pub struct Names {
    geo: Arc<GeoRef>,
    list: Vec<Name>,
}

/// 一次要画的样子。
pub struct Scale<'a> {
    /// 存着的画面 → 这一块的像素。
    pub at: Affine,
    pub size: (u32, u32),
    /// 一个逻辑像素有几个物理像素。
    pub unit: f64,
    pub ink: Rgba,
    pub paper: Rgba,
    /// 图层是否显示。
    pub shown: &'a [bool],
}

impl Names {
    pub fn of(s: &dyn Session) -> Option<Names> {
        let geo = s.geo()?;
        let data = &geo.features.as_ref()?.dataset;
        let to_stored = geo.to_map.inverse()?;
        let mut list = Vec::new();
        for (li, l) in data.layers.iter().enumerate() {
            for (fi, f) in l.features.iter().enumerate() {
                let Some(text) = name_of(l, fi) else { continue };
                let Some(g) = &f.geometry else { continue };
                let Some(class) = class(g) else { continue };
                let mut area = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
                g.for_each_pt(&mut |p| {
                    let (x, y) = to_stored.apply(p[0], p[1]);
                    area = [
                        area[0].min(x),
                        area[1].min(y),
                        area[2].max(x),
                        area[3].max(y),
                    ];
                });
                if area.iter().all(|v| v.is_finite()) && area[0] <= area[2] {
                    list.push(Name {
                        layer: li,
                        feature: fi,
                        class,
                        area,
                        text,
                    });
                }
            }
        }
        // 地点最要紧，其次是大的地块和长的路。
        let big = |n: &Name| (n.area[2] - n.area[0]).hypot(n.area[3] - n.area[1]);
        list.sort_by(|a, b| {
            b.class
                .partial_cmp(&a.class)
                .unwrap()
                .then(big(b).total_cmp(&big(a)))
        });
        (!list.is_empty()).then_some(Names { geo, list })
    }

    /// 每个名字、在存着的画面里占哪儿、在哪个图层。
    pub fn all(&self) -> impl Iterator<Item = (&str, [f64; 4], usize)> {
        self.list.iter().map(|n| (&*n.text, n.area, n.layer))
    }

    /// 在画好的一块地图（不透明 RGBA）上写名字。
    pub fn write(&self, data: Vec<u8>, s: &Scale) -> Vec<u8> {
        let ops = self.place(s);
        let (w, h) = s.size;
        if ops.is_empty() {
            return data;
        }
        let Some(image) = Image::from_rgba(w, h, data.clone()) else {
            return data;
        };
        let mut page = specular_drawpage::Page::new("", (f64::from(w), f64::from(h)));
        page.ops.push(Op::Image {
            image: Arc::new(image),
            transform: Affine::IDENTITY,
            opacity: 1.0,
        });
        page.ops.extend(ops);
        let request = RenderRequest {
            scale_x: 1.0,
            scale_y: 1.0,
            x: 0,
            y: 0,
            width: w,
            height: h,
        };
        render(&page, request, &|| false).unwrap_or(data)
    }

    fn place(&self, s: &Scale) -> Vec<Op> {
        let Some(to_stored) = self.geo.to_map.inverse() else {
            return Vec::new();
        };
        let Some(features) = &self.geo.features else {
            return Vec::new();
        };
        let layers = &features.dataset.layers;
        let win = [0.0, 0.0, f64::from(s.size.0), f64::from(s.size.1)];
        let on_screen = |x: f64, y: f64| {
            let p = s.at * specular_drawpage::kurbo::Point::new(x, y);
            (p.x, p.y)
        };
        let mut taken: Vec<([f64; 4], &str)> = Vec::new();
        let mut ops = Vec::new();
        let mut kit = setter();
        for n in &self.list {
            if taken.len() >= MOST {
                break;
            }
            if s.shown.get(n.layer) == Some(&false) {
                continue;
            }
            let (x0, y0) = on_screen(n.area[0], n.area[1]);
            let (x1, y1) = on_screen(n.area[2], n.area[3]);
            let seen = [
                x0.max(win[0]),
                y0.max(win[1]),
                x1.min(win[2]),
                y1.min(win[3]),
            ];
            if seen[0] > seen[2] || seen[1] > seen[3] {
                continue;
            }
            // 先粗略估计宽度，放不下的不用排字。
            let em = SIZE * s.unit;
            let rough: f64 = n
                .text
                .chars()
                .map(|c| if c.is_ascii() { 0.55 } else { 1.0 })
                .sum::<f64>()
                * em;
            let (bw, bh) = (x1 - x0, y1 - y0);
            let fits = match n.class {
                Class::Point => true,
                Class::Area => bw > rough * 1.1 && bh > em * 1.4,
                Class::Line => bw.hypot(bh) > rough * 1.5,
            };
            if !fits {
                continue;
            }
            let anchor = match n.class {
                Class::Line => {
                    let g = layers.get(n.layer).and_then(|l| l.features.get(n.feature));
                    let Some(g) = g.and_then(|f| f.geometry.as_ref()) else {
                        continue;
                    };
                    middle(g, win, |p| {
                        let (x, y) = to_stored.apply(p[0], p[1]);
                        on_screen(x, y)
                    })
                }
                _ => Some(((x0 + x1) / 2.0, (y0 + y1) / 2.0)),
            };
            let Some((x, y)) = anchor else { continue };
            // 点的名字写在右边，别盖住它。
            let off = 6.0 * s.unit;
            let left = match n.class {
                Class::Point if x + off + rough > win[2] => x - off - rough,
                Class::Point => x + off,
                _ => x - rough / 2.0,
            };
            let gap = 3.0 * s.unit;
            let mut spot = [
                left - gap,
                y - em * 0.7 - gap,
                left + rough + gap,
                y + em * 0.7 + gap,
            ];
            let same = 260.0 * s.unit;
            let blocked = |spot: &[f64; 4]| {
                taken.iter().any(|(r, t)| {
                    (r[0] < spot[2] && spot[0] < r[2] && r[1] < spot[3] && spot[1] < r[3])
                        || (*t == n.text && (r[0] - spot[0]).hypot(r[1] - spot[1]) < same)
                })
            };
            if blocked(&spot) {
                continue;
            }
            let line = kit.plain(&n.text, &Look::new(em as f32).color(s.ink));
            let left = if n.class == Class::Point {
                left
            } else {
                x - f64::from(line.width) / 2.0
            };
            spot[0] = left - gap;
            spot[2] = left + f64::from(line.width) + gap;
            if blocked(&spot) {
                continue;
            }
            let base = y + f64::from(line.ascent - line.descent) / 2.0;
            let glyphs = marks_to_ops(shifted(line.marks, left as f32, base as f32).collect());
            // 字的四周描一圈底色，压在线上也看得清。
            for op in &glyphs {
                if let Op::Fill { path, .. } = op {
                    let stroke = Stroke::new(3.0 * s.unit).with_join(Join::Round);
                    ops.push(Op::Stroke {
                        path: path.clone(),
                        stroke,
                        paint: Paint::Solid(s.paper),
                    });
                }
            }
            ops.extend(glyphs);
            taken.push((spot, &n.text));
        }
        ops
    }
}

fn name_of(l: &specular_gis::model::Layer, i: usize) -> Option<String> {
    let all = l.attributes(i);
    let found = FIELDS.iter().find_map(|f| {
        all.iter()
            .find(|(k, v)| k.eq_ignore_ascii_case(f) && filled(v))
    })?;
    let text = found.1.text();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // 太长的多半是说明，不是名字。
    (!text.is_empty() && text.chars().count() <= 40).then_some(text)
}

fn filled(v: &Value) -> bool {
    matches!(v, Value::Text(t) if !t.trim().is_empty())
}

fn class(g: &Geometry) -> Option<Class> {
    Some(match g {
        Geometry::Point(_) | Geometry::MultiPoint(_) => Class::Point,
        Geometry::LineString(_) | Geometry::MultiLineString(_) => Class::Line,
        Geometry::Polygon(_) | Geometry::MultiPolygon(_) => Class::Area,
        Geometry::Collection(v) => {
            return v
                .iter()
                .filter_map(class)
                .max_by(|a, b| a.partial_cmp(b).unwrap());
        }
    })
}

/// 看得见的那一段路的中间。
fn middle(g: &Geometry, win: [f64; 4], at: impl Fn([f64; 2]) -> (f64, f64)) -> Option<(f64, f64)> {
    let mut seen = Vec::new();
    let mut last: Option<(f64, f64)> = None;
    g.for_each_pt(&mut |p| {
        let q = at([p[0], p[1]]);
        let inside =
            |q: (f64, f64)| q.0 >= win[0] && q.0 <= win[2] && q.1 >= win[1] && q.1 <= win[3];
        // 直路上点很少，两点之间也取几个。
        if let Some(l) = last {
            for k in 1..8 {
                let t = f64::from(k) / 8.0;
                let m = (l.0 + (q.0 - l.0) * t, l.1 + (q.1 - l.1) * t);
                if inside(m) {
                    seen.push(m);
                }
            }
        }
        if inside(q) {
            seen.push(q);
        }
        last = Some(q);
    });
    seen.get(seen.len() / 2).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_core::Source;

    const MAP: &str = r#"{"type":"FeatureCollection","features":[
      {"type":"Feature","properties":{"name":"人民广场"},"geometry":{"type":"Point","coordinates":[121.47,31.23]}},
      {"type":"Feature","properties":{"NAME":"南京路"},"geometry":{"type":"LineString","coordinates":[[121.40,31.20],[121.50,31.30]]}},
      {"type":"Feature","properties":{"kind":"tree"},"geometry":{"type":"Point","coordinates":[121.45,31.21]}}]}"#;

    #[test]
    fn writes_names_where_things_are() {
        let src = Arc::new(Source::from_vec("a.geojson", MAP.as_bytes().to_vec()));
        let s = crate::open(src).unwrap();
        let names = Names::of(&*s).expect("有名字");
        assert_eq!(names.list.len(), 2);
        assert_eq!(names.list[0].text, "人民广场");
        let (w, h) = (800, 800 * s.info().height / s.info().width);
        let k = f64::from(w) / f64::from(s.info().width);
        let scale = Scale {
            at: Affine::scale(k),
            size: (w, h),
            unit: 1.0,
            ink: [0, 0, 0, 255],
            paper: [255, 255, 255, 255],
            shown: &[],
        };
        let blank = vec![255u8; (w * h * 4) as usize];
        let out = names.write(blank.clone(), &scale);
        let dark = out.chunks_exact(4).filter(|p| p[0] < 100).count();
        assert!(dark > 200, "{dark}");
        // 图层关掉，名字也不写。
        let hidden = names.write(
            blank.clone(),
            &Scale {
                shown: &[false],
                ..scale
            },
        );
        assert_eq!(hidden, blank);
    }
}
