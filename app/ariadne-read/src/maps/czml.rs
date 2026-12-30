//! CZML：Cesium 用的 JSON，一串“包”，每包写一个对象在哪里、长什么样。会动的对象画出它走过
//! 的路线；高度和时间不用。

use ariadne_lang::{t, tf};
use serde_json::Value as Json;
use specular_gis::crs;
use specular_gis::model::{Geometry, Layer, Pt, Value};
use specular_gis::style::FeatureStyle;

use super::Read;

/// 地心坐标换成经纬度：WGS 84 的椭球。
fn on_earth(x: f64, y: f64, z: f64) -> Option<Pt> {
    const A: f64 = 6_378_137.0;
    const E2: f64 = 6.694_379_990_141_32e-3;
    let p = x.hypot(y);
    if p.hypot(z) < 1e3 {
        return None;
    }
    let mut lat = z.atan2(p * (1.0 - E2));
    for _ in 0..6 {
        let n = A / (1.0 - E2 * lat.sin().powi(2)).sqrt();
        lat = (z + E2 * n * lat.sin()).atan2(p);
    }
    Some([y.atan2(x).to_degrees(), lat.to_degrees()])
}

/// 一组位置。`single` 是一个对象在哪里：三个数是一处，更多的每处前面还有时间。
fn places(v: &Json, single: bool) -> Vec<Pt> {
    if let Some(all) = v.as_array() {
        // 分几段时间写的。
        return all.iter().flat_map(|v| places(v, single)).collect();
    }
    type Way = fn(f64, f64, f64) -> Option<Pt>;
    let ways: [(&str, Way); 3] = [
        ("cartographicDegrees", |x, y, _| Some([x, y])),
        ("cartographicRadians", |x, y, _| {
            Some([x.to_degrees(), y.to_degrees()])
        }),
        ("cartesian", on_earth),
    ];
    for (name, to) in ways {
        let Some(own) = v[name].as_array() else {
            continue;
        };
        let timed = single && own.len() > 3;
        let one = |p: &[Json]| {
            let at = usize::from(timed);
            let n = |i: usize| p.get(at + i)?.as_f64();
            to(n(0)?, n(1)?, n(2)?).filter(|p| p.iter().all(|v| v.is_finite()))
        };
        return own
            .chunks(if timed { 4 } else { 3 })
            .filter_map(one)
            .collect();
    }
    Vec::new()
}

fn colour(v: &Json) -> Option<[u8; 4]> {
    let v = v.as_array().and_then(|a| a.first()).unwrap_or(v);
    let (own, k) = match (v["rgba"].as_array(), v["rgbaf"].as_array()) {
        (Some(a), _) => (a, 1.0),
        (_, Some(a)) => (a, 255.0),
        _ => return None,
    };
    let n = |i: usize| Some((own.get(i)?.as_f64()? * k).clamp(0.0, 255.0).round() as u8);
    Some([n(0)?, n(1)?, n(2)?, n(3)?])
}

/// 线或者面用什么颜色。
fn paint(v: &Json) -> Option<[u8; 4]> {
    let m = &v["material"];
    let own = [
        "solidColor",
        "polylineOutline",
        "polylineGlow",
        "polylineArrow",
        "polylineDash",
    ];
    own.iter().find_map(|k| colour(&m[*k]["color"]))
}

/// 说明里的 HTML 去掉标签。
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                out.push(' ');
            }
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn read(text: &str, name: String) -> Option<Read> {
    let all: Json = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let all = all.as_array()?;
    if !all
        .iter()
        .any(|p| p["id"] == "document" || !p["position"].is_null())
    {
        return None;
    }
    let mut layer = Layer::new(name);
    let mut set = super::set_of("CZML", Vec::new(), crs::from_epsg(4326));
    let mut lost = 0;
    for p in all {
        if p["id"] == "document" {
            if let Some(n) = p["name"].as_str().filter(|n| !n.trim().is_empty()) {
                layer.name = n.trim().to_owned();
            }
            continue;
        }
        let mut about = Vec::new();
        let mut say = |k: &str, v: &str| {
            if !v.is_empty() {
                about.push((k.to_owned(), Value::Text(v.to_owned())));
            }
        };
        say("id", p["id"].as_str().unwrap_or_default());
        say("name", p["name"].as_str().unwrap_or_default());
        let words = &p["description"];
        let words = words["string"].as_str().or(words.as_str());
        say("description", &plain(words.unwrap_or_default()));
        say(
            "availability",
            p["availability"].as_str().unwrap_or_default(),
        );
        let label = &p["label"]["text"];
        say(
            "label",
            label["string"]
                .as_str()
                .or(label.as_str())
                .unwrap_or_default(),
        );
        let mut add = |g: Geometry, look: FeatureStyle| {
            let id = layer.features.len().to_string();
            if !look.is_empty() {
                set.styles.insert(id.clone(), look);
            }
            layer.push(Some(id), Some(g), about.clone());
        };
        let mut drawn = false;
        let line = &p["polyline"];
        let own = places(&line["positions"], false);
        if own.len() > 1 {
            let look = FeatureStyle {
                stroke: paint(line),
                width_px: line["width"].as_f64().map(|w| w.clamp(0.0, 50.0) as f32),
                ..FeatureStyle::default()
            };
            add(Geometry::LineString(own), look);
            drawn = true;
        }
        for kind in ["wall", "corridor"] {
            let own = places(&p[kind]["positions"], false);
            if own.len() > 1 {
                let look = FeatureStyle {
                    stroke: paint(&p[kind]),
                    ..FeatureStyle::default()
                };
                add(Geometry::LineString(own), look);
                drawn = true;
            }
        }
        let area = &p["polygon"];
        let own = places(&area["positions"], false);
        if own.len() > 2 {
            let mut rings = vec![own];
            for (name, _) in [("cartographicDegrees", 0), ("cartesian", 0)] {
                for hole in area["holes"][name].as_array().into_iter().flatten() {
                    let hole = serde_json::json!({ name: hole });
                    rings.push(places(&hole, false));
                }
            }
            let look = FeatureStyle {
                fill: match area["fill"].as_bool() {
                    Some(false) => Some([0; 4]),
                    _ => paint(area),
                },
                stroke: colour(&area["outlineColor"]).filter(|_| area["outline"] == true),
                ..FeatureStyle::default()
            };
            add(Geometry::Polygon(rings), look);
            drawn = true;
        }
        let field = &p["rectangle"];
        let edge = [("wsenDegrees", 1.0), ("wsen", 180.0 / std::f64::consts::PI)];
        for (name, k) in edge {
            let own = field["coordinates"][name].as_array();
            let own: Vec<f64> = own.into_iter().flatten().filter_map(Json::as_f64).collect();
            if let [w, s, e, n] = own[..] {
                let [w, s, e, n] = [w, s, e, n].map(|v| v * k);
                let look = FeatureStyle {
                    fill: paint(field),
                    ..FeatureStyle::default()
                };
                add(
                    Geometry::Polygon(vec![vec![[w, s], [e, s], [e, n], [w, n]]]),
                    look,
                );
                drawn = true;
            }
        }
        let way = places(&p["position"], true);
        if way.len() > 1 {
            let look = FeatureStyle {
                stroke: paint(&p["path"]),
                ..FeatureStyle::default()
            };
            add(Geometry::LineString(way.clone()), look);
        }
        if let Some(at) = way.first() {
            // 一个圆：照地面上的半径画。
            let round = &p["ellipse"];
            let half = |k: &str| {
                let v = &round[k];
                v["number"].as_f64().or(v.as_f64()).filter(|v| *v > 0.0)
            };
            if let (Some(a), Some(b)) = (half("semiMajorAxis"), half("semiMinorAxis")) {
                let turn = round["rotation"]["number"].as_f64();
                let turn = turn.or(round["rotation"].as_f64()).unwrap_or(0.0);
                let (k, flat) = (111_320.0, at[1].to_radians().cos().max(1e-6));
                let ring = (0..=72).map(|i| {
                    let (s, c) = (f64::from(i) * 5f64.to_radians()).sin_cos();
                    // 长轴朝北，逆时针转。
                    let (e, n) = (-(a * c) * turn.sin() + b * s * turn.cos(), {
                        a * c * turn.cos() + b * s * turn.sin()
                    });
                    [at[0] + e / k / flat, at[1] + n / k]
                });
                let look = FeatureStyle {
                    fill: paint(round),
                    ..FeatureStyle::default()
                };
                add(Geometry::Polygon(vec![ring.collect()]), look);
            }
            let dot = &p["point"];
            let look = FeatureStyle {
                marker: colour(&dot["color"]).or(colour(&p["billboard"]["color"])),
                marker_px: dot["pixelSize"].as_f64().map(|v| (v / 2.0) as f32),
                ..FeatureStyle::default()
            };
            add(Geometry::Point(*at), look);
            drawn = true;
        }
        lost += usize::from(!drawn);
        if layer.features.len() >= super::MOST {
            break;
        }
    }
    set.layers.push(layer);
    let mut said = Vec::new();
    if lost > 0 {
        // 位置要另外算出来的（引用别的对象、参考系不是地面的）。
        said.push(tf!("{n} 个对象没有地面位置，未显示", n = lost));
    }
    if set.extent().is_none() && said.is_empty() {
        said.push(t!("文件不包含可显示的图形").to_owned());
    }
    Some(Read { set, said })
}
