//! 城市模型（CityGML 和 CityJSON）：交给模型库读成一份网格，数一数里面有什么。

use std::sync::Arc;

use ariadne_lang::{Key, key, t, tf};
use specular_core::Source;
use specular_decode::specular_mesh::city::{City, is_gml, is_json, read};
use specular_decode::specular_mesh::{DirResolver, Error, Limits};
use specular_decode::{Format, Result, Session};

use crate::facts::Facts;

/// 对象的种类。
const KINDS: &[(&str, Key)] = &[
    ("Building", key!("建筑物")),
    ("Road", key!("道路")),
    ("TransportationComplex", key!("道路")),
    ("Track", key!("小路")),
    ("Railway", key!("铁路")),
    ("Square", key!("广场")),
    ("TransportSquare", key!("广场")),
    ("Bridge", key!("桥梁")),
    ("Tunnel", key!("隧道")),
    ("WaterBody", key!("水体")),
    ("PlantCover", key!("植被")),
    ("SolitaryVegetationObject", key!("树木")),
    ("LandUse", key!("土地利用")),
    ("ReliefFeature", key!("地形")),
    ("TINRelief", key!("地形")),
    ("CityFurniture", key!("城市设施")),
    ("GenericCityObject", key!("其他对象")),
    ("CityObjectGroup", key!("对象组")),
];

/// 不是城市模型的（别的 GML 和 JSON）返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if !is_gml(b) && !is_json(b) {
        return None;
    }
    let resolver = DirResolver::for_file(source.path());
    Some(match read(b, &resolver, &Limits::default()) {
        Ok(city) => Ok(shown(city, source)),
        Err(Error::Empty) => Err(crate::told(t!("城市模型不包含可显示的面"))),
        Err(e) => {
            specular_log::debug!(target: specular_log::DECODE, "city model not shown: {e}");
            Err(crate::broken())
        }
    })
}

fn shown(city: City, source: &Arc<Source>) -> Arc<dyn Session> {
    let mut rows = Vec::new();
    if let Some(s) = &city.system {
        rows.push((t!("坐标系").to_owned(), system(s)));
    }
    let levels: Vec<String> = (city.levels.iter())
        .map(|l| crate::facts::trim(f64::from(*l) / 10.0, 1))
        .collect();
    if !levels.is_empty() {
        rows.push((t!("细节层次").to_owned(), levels.join(" · ")));
    }
    let mut all: Vec<(&str, usize)> = Vec::new();
    for (name, n) in &city.objects {
        let known = KINDS.iter().find(|k| k.0 == name);
        let name = known.map_or(name.as_str(), |k| k.1.text());
        match all.iter_mut().find(|a| a.0 == name) {
            Some(a) => a.1 += n,
            None => all.push((name, *n)),
        }
    }
    all.sort_by_key(|a| std::cmp::Reverse(a.1));
    for (name, n) in all {
        rows.push((name.to_owned(), ariadne_lang::grouped(n as u64)));
    }
    crate::facts::put(
        source,
        Facts {
            title: t!("城市模型").to_owned(),
            rows,
        },
    );
    let mut told = Vec::new();
    if city.torn {
        told.push(t!("文件已损坏，仅显示可读取的部分").to_owned());
    }
    if city.bare > 0 {
        told.push(tf!("{n} 个对象没有可显示的表面", n = city.bare));
    }
    if city.outside > 0 {
        told.push(tf!("{n} 个对象链接到其他文件，未显示", n = city.outside));
    }
    if !told.is_empty() {
        crate::remarks::put(source, told);
    }
    specular_decode::mesh_session(Arc::clone(source), Format::Dae, city.mesh, None)
}

/// 有编号的只写编号。
fn system(s: &str) -> String {
    let code = s.rfind("EPSG").map(|i| &s[i + 4..]).and_then(|r| {
        let mut all = r.split(|c: char| !c.is_ascii_digit());
        all.rfind(|c| c.len() > 2)
    });
    match code {
        Some(c) => format!("EPSG:{c}"),
        None => s.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_city_and_what_is_in_it() {
        let d = r#"{"type":"CityJSON","version":"1.1","transform":{"scale":[1,1,1],
            "translate":[0,0,0]},"metadata":{"referenceSystem":
            "https://www.opengis.net/def/crs/EPSG/0/7415"},"CityObjects":{"a":{"type":"Building",
            "geometry":[{"type":"MultiSurface","lod":"1.2","boundaries":[[[0,1,2]]]}]},
            "b":{"type":"Road"},"c":{"type":"+Shed"}},"vertices":[[0,0,0],[9,0,0],[0,0,5]]}"#;
        let source = Arc::new(Source::from_vec("甲.city.json", d.as_bytes().to_vec()));
        let s = crate::open(source).unwrap();
        assert!(s.mesh().is_some());
        let all = crate::facts::facts(std::path::Path::new("甲.city.json"), &*s);
        let own = all.iter().find(|f| f.title == "城市模型").unwrap();
        let rows: Vec<String> = own.rows.iter().map(|(a, b)| format!("{a} {b}")).collect();
        for r in [
            "坐标系 EPSG:7415",
            "细节层次 1.2",
            "建筑物 1",
            "道路 1",
            "Shed 1",
        ] {
            assert!(rows.iter().any(|x| x == r), "{r} {rows:?}");
        }
        assert_eq!(crate::remarks::of(&*s), ["2 个对象没有可显示的表面"]);
        let other = Arc::new(Source::from_vec("乙.json", b"{\"a\":1}".to_vec()));
        assert!(open(&other).is_none());
    }
}
