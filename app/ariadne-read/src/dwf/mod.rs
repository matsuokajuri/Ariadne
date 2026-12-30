//! DWF：Autodesk 的发布格式，把图纸“印”成一份谁都能看的文件。
//!
//! 6.0 起是压缩包，一节是一张图纸：说明里写着纸多大、图形放在哪儿，图形本身是一条条
//! WHIP! 流。更早的整个文件就是一条流。读出来的交给图纸查看器，图层照样能开关。
//! 三维的一节（W3D）是另一种格式，不读，只说明有几个没显示。

mod cut;
mod place;
mod squeeze;
mod whip;

use std::sync::Arc;

use specular_core::Source;
use specular_decode::{DecodeError, Format, Result, Session};
use specular_drawpage::kurbo::{Affine, Rect};

use crate::office::xml::{El, Package};
use crate::pixels;
use place::{Layered, Leaf, Paper, Scene};
use whip::Stop;

/// 一份最多多少张图纸。
const MOST: usize = 10_000;

/// `None`：不是 DWF。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let started = std::time::Instant::now();
    let b = source.bytes();
    whip::revision(b)?;
    let made = if b[12..].starts_with(b"PK") {
        package(source)
    } else {
        single(b)
    };
    Some(made.and_then(|scene| {
        specular_decode::drawing_session(
            Arc::clone(source),
            scene.finish(),
            Format::Dwg,
            started.elapsed().as_secs_f64() * 1e3,
        )
    }))
}

/// `.dwfx`：里面就是一份 XPS，三维的一节另外放着。
pub fn open_xps(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    if !source.bytes().starts_with(b"PK") {
        return open(source);
    }
    let pkg = Package::open(source.bytes().to_vec())?;
    let solid = pkg.files().filter(|n| n.to_lowercase().ends_with(".w3d"));
    let solid = solid.count();
    let flat = pkg.files().any(|n| n.to_lowercase().ends_with(".fpage"));
    if solid > 0 && !flat {
        return Some(Err(only_solid()));
    }
    if solid > 0 {
        crate::remarks::put(source, vec![tf!("{n} 个三维模型未显示", n = solid)]);
    }
    Some(crate::registry().open_as(Arc::clone(source), Format::Xps))
}

fn only_solid() -> DecodeError {
    crate::told(t!("文件仅包含三维模型（W3D），不支持显示"))
}

/// 读不了的原因；读了一半、前面的能看的不算。
fn refusal(stop: Option<Stop>) -> DecodeError {
    crate::told(match stop {
        Some(Stop::Dictionary) => {
            t!("图形使用需要 Autodesk 预置词典的压缩方式，无法解压")
        }
        Some(Stop::Locked) => t!("文件受密码保护"),
        Some(Stop::Early) => t!("不支持此版本的 DWF"),
        Some(Stop::Cut) => t!("文件不完整"),
        Some(Stop::Unknown) => t!("文件已损坏，或内容与扩展名不符"),
        None => t!("文件不包含可显示的内容"),
    })
}

/// 整个文件是一条流。
fn single(b: &[u8]) -> Result<Scene> {
    let d = whip::read(b).ok_or(DecodeError::UnsupportedFormat)?;
    if d.marks.is_empty() {
        return Err(refusal(d.stop));
    }
    let mut scene = Scene::default();
    let paper = Paper::told(&d);
    let leaf = Leaf {
        name: String::new(),
        parts: vec![Layered::Drawing(d, None)],
        paper,
    };
    scene.add(leaf);
    Ok(scene)
}

/// 清单里的一节。
struct Section {
    title: String,
    order: f64,
    page: Option<El>,
    /// 角色和在哪儿。
    files: Vec<(String, String)>,
}

/// 图形怎么放：变换、裁剪、上下次序。
struct Put {
    to: Option<Affine>,
    clip: Option<Rect>,
    extents: Option<Rect>,
    order: i64,
    negative: bool,
}

/// 位置多半从整个文件的开头算起，把前面这行标记也算在内；也有不算的。
fn unpacked(b: &[u8]) -> Option<Package> {
    Package::open(b.to_vec()).or_else(|| Package::open(b[12..].to_vec()))
}

fn package(source: &Arc<Source>) -> Result<Scene> {
    let b = source.bytes();
    // 第一个文件的第一个记号：加了密。
    if b.get(18).is_some_and(|f| f & 1 != 0) {
        return Err(refusal(Some(Stop::Locked)));
    }
    let bad = || DecodeError::Malformed("DWF package".into());
    let pkg = unpacked(b).ok_or_else(bad)?;
    let mut sections = sections(&pkg);
    sections.sort_by(|a, b| a.order.total_cmp(&b.order));
    let mut scene = Scene::default();
    let (mut solid, mut stop) = (0, None);
    for s in sections.iter().take(MOST) {
        let is = |f: &(String, String), what: &str| f.0.contains(what);
        solid += s.files.iter().filter(|f| is(f, "3d streaming")).count();
        if s.page.is_none() && !s.files.iter().any(|f| is(f, "2d streaming")) {
            continue;
        }
        match leaf(&pkg, s, &mut scene) {
            Ok(leaf) if leaf.parts.is_empty() => {}
            Ok(leaf) => scene.add(leaf),
            Err(e) => stop = stop.or(Some(e)),
        }
    }
    if scene.is_empty() {
        return Err(if solid > 0 && stop.is_none() {
            only_solid()
        } else {
            refusal(stop)
        });
    }
    scene.lack(solid, |n| tf!("{n} 个三维模型未显示", n));
    scene.pages += usize::from(stop.is_some());
    if pkg.torn() {
        scene.notes.push(t!("文件不完整，末尾数据缺失").to_owned());
    }
    Ok(scene)
}

/// 清单里写着有哪几节、每节有哪些文件；没有清单的，一个文件夹算一节。
fn sections(pkg: &Package) -> Vec<Section> {
    let mut found = Vec::new();
    let manifest = pkg.xml("manifest.xml");
    if let Some(m) = &manifest {
        m.find_all("Section", &mut found);
    }
    let mut out = Vec::new();
    for (i, s) in found.iter().enumerate() {
        let mut all = Vec::new();
        s.find_all("Resource", &mut all);
        let files: Vec<_> = all
            .iter()
            .filter_map(|r| {
                let role = r.at("role").unwrap_or("").to_lowercase();
                Some((role, r.at("href")?.replace('\\', "/")))
            })
            .collect();
        let page = files
            .iter()
            .find(|f| f.0 == "descriptor")
            .and_then(|f| pkg.xml(&f.1))
            .filter(|e| e.is("Page"));
        let order = page.as_ref().and_then(|p| p.num("plotOrder"));
        let name = |e: &El| {
            let named = |n: &str| e.at(n).map(str::trim).filter(|v| !v.is_empty());
            named("title").or(named("name")).map(str::to_owned)
        };
        out.push(Section {
            title: name(s).or(page.as_ref().and_then(name)).unwrap_or_default(),
            order: order.unwrap_or(i as f64 + 1.0),
            page,
            files,
        });
    }
    if out.is_empty() {
        let mut names: Vec<&str> = pkg.files().filter(|n| n.ends_with(".w2d")).collect();
        names.sort_unstable();
        out.extend(names.into_iter().map(|n| Section {
            title: String::new(),
            order: 0.0,
            page: None,
            files: vec![("2d streaming graphics".into(), n.to_owned())],
        }));
    }
    out
}

fn rect(s: Option<&str>, k: f64) -> Option<Rect> {
    let n: Vec<f64> = s?
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect();
    let [x0, y0, x1, y1] = n[..] else {
        return None;
    };
    let r = Rect::new(x0 * k, y0 * k, x1 * k, y1 * k).abs();
    (r.is_finite() && r.area() > 0.0).then_some(r)
}

/// 四行四列；平移写在最后一行，也有写在最后一列的。`k`：纸的单位合多少毫米。
fn matrix(s: Option<&str>, k: f64) -> Option<Affine> {
    let m: Vec<f64> = s?
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect();
    if m.len() != 16 || m.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let column = m[12] == 0.0 && m[13] == 0.0 && (m[3] != 0.0 || m[7] != 0.0);
    let own = if column {
        [m[0], m[4], m[1], m[5], m[3], m[7]]
    } else {
        [m[0], m[1], m[4], m[5], m[12], m[13]]
    };
    let to = Affine::scale(k) * Affine::new(own);
    (to.determinant() != 0.0).then_some(to)
}

fn leaf(pkg: &Package, s: &Section, scene: &mut Scene) -> std::result::Result<Leaf, Stop> {
    let paper = s.page.as_ref().and_then(|p| p.kid("Paper"));
    let k = paper.map_or(1.0, |p| match p.at("units").unwrap_or("in").as_bytes() {
        [b'm' | b'M', ..] => 1.0,
        _ => 25.4,
    });
    let paper = paper.and_then(|p| {
        let (w, h) = (p.num("width")? * k, p.num("height")? * k);
        let color = p.at("color").and_then(|c| {
            let c: Vec<u8> = c
                .split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect();
            <[u8; 3]>::try_from(c).ok()
        });
        (w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()).then(|| Paper {
            size: (w, h),
            clip: rect(p.at("clip"), k),
            color: color.unwrap_or([255; 3]),
            exact: true,
        })
    });
    let told = s.page.as_ref().and_then(|p| p.kid("Resources"));
    let mut parts = Vec::new();
    let mut stop = None;
    for (role, href) in &s.files {
        let e = told.and_then(|r| {
            let same = |e: &&El| {
                let own = e.at("href").map(|h| h.replace('\\', "/"));
                own.is_some_and(|h| h.eq_ignore_ascii_case(href))
            };
            r.kids.iter().find(same)
        });
        if e.is_some_and(|e| e.flag("show") == Some(false)) {
            continue;
        }
        let at = |n: &str| e.and_then(|e| e.at(n));
        let order = at("zOrder").or(at("zorder")).and_then(|v| v.parse().ok());
        let mut put = Put {
            to: matrix(at("transform"), k),
            clip: rect(at("clip"), k),
            extents: rect(at("extents"), k),
            order: order.unwrap_or(0),
            negative: e.is_some_and(|e| e.flag("invertColors") == Some(true)),
        };
        let role = role.as_str();
        if role.starts_with("2d ") {
            // 批注可以画到能打印的地方以外。
            let above = role != "2d streaming graphics";
            put.order += i64::from(above);
            let d = pkg.read(href).and_then(|b| whip::read(&b));
            match d {
                Some(d) if d.marks.is_empty() && d.stop.is_some() => stop = stop.or(d.stop),
                Some(d) => parts.push((put.order, Layered::Drawing(d, Some(put)))),
                None => stop = stop.or(Some(Stop::Unknown)),
            }
        } else if role.starts_with("raster ") {
            put.order += i64::from(role == "raster markup");
            let p = pkg.read(href).and_then(|b| pixels::decode_rgba(href, &b));
            match p {
                Some(p) => parts.push((put.order, Layered::Picture(p, put))),
                None => scene.pictures += 1,
            }
        }
    }
    if let Some(stop) = stop.filter(|_| parts.is_empty()) {
        return Err(stop);
    }
    scene.objects += usize::from(stop.is_some());
    parts.sort_by_key(|p| p.0);
    Ok(Leaf {
        name: s.title.clone(),
        parts: parts.into_iter().map(|p| p.1).collect(),
        paper,
    })
}

#[cfg(test)]
mod tests;
