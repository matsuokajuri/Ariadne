//! 解码库不读的几种地图数据：WKT 和 WKB、ARC/INFO 的 E00、Cesium 的 CZML、QGIS 工程。
//! 读成同样的要素，用同一个地图页显示。

mod czml;
mod e00;
mod qgis;

use std::sync::Arc;

use ariadne_lang::{list, t, tf};
use specular_core::Source;
use specular_decode::{Format, Result, Session};
use specular_gis::crs::{self, Crs};
use specular_gis::gpkg::Wkb;
use specular_gis::model::{Dataset, Geometry, Layer, Pt};

/// 一个文件里最多几个要素。
const MOST: usize = 5_000_000;

/// 读出来的，和要告诉用户的话。
#[derive(Default)]
struct Read {
    set: Dataset,
    said: Vec<String>,
}

pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let t0 = std::time::Instant::now();
    let b = source.bytes();
    let text = || String::from_utf8_lossy(b);
    let read = match ext {
        "wkt" | "ewkt" => Read {
            set: wkt(&text(), stem(source))?,
            said: Vec::new(),
        },
        "wkb" | "ewkb" => match wkb(b, stem(source)) {
            Some(set) => Read {
                set,
                said: Vec::new(),
            },
            None => return Some(Err(crate::broken())),
        },
        "e00" => match e00::read(b, stem(source)) {
            Ok(e00::Cover::Map(own)) => *own,
            Ok(e00::Cover::Grid(own)) => {
                let own = Source::from_vec(source.path().with_extension("asc"), own.into_bytes());
                return Some(crate::registry().open(Arc::new(own)));
            }
            Err(e) => return Some(Err(e)),
        },
        "czml" => czml::read(&text(), stem(source))?,
        "qgs" | "qgz" => match qgis::read(source) {
            Ok(own) => own,
            Err(e) => return Some(Err(e)),
        },
        _ => return None,
    };
    if read.set.extent().is_none() {
        return Some(Err(match read.said.is_empty() {
            true => crate::told(t!("文件不包含可显示的图形")),
            false => crate::told(list(&read.said)),
        }));
    }
    crate::remarks::put(source, read.said);
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let s = specular_decode::map_drawing(Arc::clone(source), read.set, Format::GeoJson, ms);
    Some(s)
}

fn stem(source: &Source) -> String {
    let own = source.path().file_stem().unwrap_or_default();
    own.to_string_lossy().into_owned()
}

/// 把每一个点换一个位置；有一个换不了就整个不要。
fn moved(g: &Geometry, to: &dyn Fn(Pt) -> Option<Pt>) -> Option<Geometry> {
    let line = |l: &Vec<Pt>| l.iter().map(|p| to(*p)).collect::<Option<Vec<Pt>>>();
    let lines = |l: &Vec<Vec<Pt>>| l.iter().map(line).collect::<Option<Vec<_>>>();
    Some(match g {
        Geometry::Point(p) => Geometry::Point(to(*p)?),
        Geometry::MultiPoint(l) => Geometry::MultiPoint(line(l)?),
        Geometry::LineString(l) => Geometry::LineString(line(l)?),
        Geometry::MultiLineString(l) => Geometry::MultiLineString(lines(l)?),
        Geometry::Polygon(l) => Geometry::Polygon(lines(l)?),
        Geometry::MultiPolygon(l) => {
            Geometry::MultiPolygon(l.iter().map(lines).collect::<Option<_>>()?)
        }
        Geometry::Collection(l) => {
            Geometry::Collection(l.iter().map(|g| moved(g, to)).collect::<Option<_>>()?)
        }
    })
}

/// 从一个坐标系换到另一个，经过 WGS 84。
fn between(from: &Crs, to: &Crs, p: Pt) -> Option<Pt> {
    let (lon, lat) = from.to_wgs84(p[0], p[1])?;
    let (x, y) = to.from_wgs84(lon, lat)?;
    (x.is_finite() && y.is_finite()).then_some([x, y])
}

fn set_of(format: &'static str, layers: Vec<Layer>, crs: Option<Crs>) -> Dataset {
    Dataset {
        format,
        layers,
        crs,
        ..Dataset::default()
    }
}

/// 开头写着的 `SRID=4326;`。
fn srid(s: &str) -> Option<u32> {
    let own = s.trim_start();
    let head = own.get(..5)?.eq_ignore_ascii_case("srid=");
    head.then(|| own[5..].split(';').next()?.trim().parse().ok())?
}

/// 一个文件里可以写几个图形，一个也可以分几行写：按括号分开。
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ';' | ',' | '"'));
        while rest.starts_with(['#', '-']) {
            rest = rest.split_once('\n').map_or("", |r| r.1).trim_start();
        }
        if rest.is_empty() {
            return None;
        }
        let (mut deep, mut end) = (0usize, rest.len());
        for (i, c) in rest.char_indices() {
            match c {
                '(' => deep += 1,
                ')' => {
                    deep = deep.saturating_sub(1);
                    if deep == 0 {
                        end = i + 1;
                        break;
                    }
                }
                '\n' if deep == 0 && rest[..i].trim_end().to_uppercase().ends_with("EMPTY") => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        let own = &rest[..end];
        rest = &rest[end..];
        Some(own)
    })
}

/// 坐标系的定义也叫 WKT，那种照文字显示。
fn wkt(text: &str, name: String) -> Option<Dataset> {
    let text = text.trim_start_matches('\u{feff}');
    let mut layer = Layer::new(name);
    let mut code = None;
    let mut bad = 0;
    for own in pieces(text) {
        code = code.or_else(|| srid(own));
        match specular_gis::wkt_geom::parse(own) {
            Ok(g) => layer.push(Some(layer.features.len().to_string()), Some(g), Vec::new()),
            Err(_) => bad += 1,
        }
        if layer.features.len() >= MOST || bad > 20 && layer.features.is_empty() {
            break;
        }
    }
    if layer.features.is_empty() {
        return None;
    }
    let mut out = set_of("WKT", vec![layer], code.and_then(crs::from_epsg));
    if bad > 0 {
        out.warn("some geometries are not shown");
    }
    Some(out)
}

fn wkb(b: &[u8], name: String) -> Option<Dataset> {
    // 数据库里导出来的常常写成十六进制的文字。
    let own;
    let b = if matches!(b, [b'0', b'0' | b'1', ..]) {
        let hex: Vec<u8> = b
            .iter()
            .filter(|c| !c.is_ascii_whitespace())
            .copied()
            .collect();
        let one = |c: u8| (c as char).to_digit(16).map(|v| v as u8);
        let pairs = hex.as_chunks::<2>().0.iter();
        own = pairs
            .map(|[a, b]| Some(one(*a)? << 4 | one(*b)?))
            .collect::<Option<Vec<u8>>>()?;
        &own[..]
    } else {
        b
    };
    let head: [u8; 9] = *b.first_chunk()?;
    let n = |i: usize| {
        let own = [head[i], head[i + 1], head[i + 2], head[i + 3]];
        match head[0] {
            0 => u32::from_be_bytes(own),
            _ => u32::from_le_bytes(own),
        }
    };
    let code = (n(1) & 0x2000_0000 != 0).then(|| n(5));
    let g = Wkb::new(b).geometry(0).ok()?;
    let mut layer = Layer::new(name);
    layer.push(Some("0".into()), Some(g), Vec::new());
    Some(set_of("WKB", vec![layer], code.and_then(crs::from_epsg)))
}

/// 几个名字，太多的只列前几个。
fn some(names: &[String]) -> String {
    ariadne_lang::some(names)
}

fn unread(n: usize, names: &[String]) -> String {
    tf!("{n} 个图层未显示：{names}", n, names = some(names))
}

#[cfg(test)]
mod tests;
