//! QGIS 工程：`.qgs` 是 XML，`.qgz` 是把它压缩了。工程自己不带数据，只写着用哪几份文件、
//! 怎样上色；工程旁边的矢量数据读出来，照写明的颜色画。网上的和别的电脑上的不去取。

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};

use ariadne_lang::{t, tf};
use specular_core::Source;
use specular_decode::DecodeError;
use specular_gis::crs::{self, Crs};
use specular_gis::model::{Dataset, Feature, Layer, Value};
use specular_gis::style::FeatureStyle;

use super::{MOST, Read, between, moved, set_of, unread};
use crate::facts::{self, Facts};

type El<'a, 'i> = roxmltree::Node<'a, 'i>;

/// 一份数据文件最大多少。
const LARGE: u64 = 1 << 30;

fn kid<'a, 'i>(e: El<'a, 'i>, name: &str) -> Option<El<'a, 'i>> {
    e.children().find(|k| k.has_tag_name(name))
}

fn said<'a>(e: El<'a, '_>, name: &str) -> &'a str {
    let own = kid(e, name).and_then(|k| k.text());
    own.unwrap_or_default().trim()
}

/// 符号一层里的一样：新旧两种写法。
fn setting<'a>(e: El<'a, '_>, name: &str) -> Option<&'a str> {
    let own = e.descendants().find(|k| {
        k.has_tag_name("prop") && k.attribute("k") == Some(name)
            || k.has_tag_name("Option") && k.attribute("name") == Some(name)
    })?;
    own.attribute("v").or(own.attribute("value"))
}

fn colour(s: &str) -> Option<[u8; 4]> {
    let mut own = s.split(',').map(|v| v.trim().parse::<u8>().ok());
    let mut next = || own.next().flatten();
    Some([next()?, next()?, next()?, next().unwrap_or(255)])
}

/// 多宽，换成屏幕上的点。
fn wide(e: El<'_, '_>, name: &str) -> Option<f32> {
    let v: f32 = setting(e, name)?.parse().ok()?;
    let unit = setting(e, &format!("{name}_unit")).unwrap_or("MM");
    let k = match unit {
        "Pixel" => 1.0,
        "Point" => 96.0 / 72.0,
        "Inch" => 96.0,
        _ => 96.0 / 25.4,
    };
    Some((v * k).clamp(0.0, 50.0)).filter(|v| v.is_finite())
}

/// 一个符号由几层叠成：取说得出颜色的。
fn symbol(e: El<'_, '_>, seen: f64) -> FeatureStyle {
    let mut out = FeatureStyle::default();
    let alpha = e.attribute("alpha").and_then(|v| v.parse::<f64>().ok());
    let alpha = alpha.unwrap_or(1.0) * seen;
    let get = |l: El<'_, '_>, k: &str| {
        let mut c = colour(setting(l, k)?)?;
        c[3] = (f64::from(c[3]) * alpha).round() as u8;
        Some(c)
    };
    let on = |l: &El<'_, '_>| {
        l.has_tag_name("layer")
            && l.attribute("enabled") != Some("0")
            && l.attribute("locked") != Some("2")
    };
    for l in e.children().filter(on) {
        let class = l.attribute("class").unwrap_or_default();
        let none = |k: &str| setting(l, k) == Some("no");
        if class.contains("Fill") {
            let fill = if none("style") {
                Some([0; 4])
            } else {
                get(l, "color")
            };
            out.fill = fill.or(get(l, "color1")).or(out.fill);
            let edge = if none("outline_style") {
                Some([0; 4])
            } else {
                get(l, "outline_color")
            };
            out.stroke = edge.or(out.stroke);
            out.width_px = wide(l, "outline_width").or(out.width_px);
        } else if class.contains("Line") {
            // 只描边的面也这样写。
            if e.attribute("type") == Some("fill") && out.fill.is_none() {
                out.fill = Some([0; 4]);
            }
            // 上面的一层盖着下面更宽的一层：颜色取上面的，宽度取宽的。
            out.stroke = get(l, "line_color").or(get(l, "color")).or(out.stroke);
            let own = wide(l, "line_width").or(wide(l, "width"));
            out.width_px = own.into_iter().chain(out.width_px).reduce(f32::max);
        } else if class.contains("Marker") {
            out.marker = get(l, "color").or(out.marker);
            out.marker_px = wide(l, "size").map(|v| v / 2.0).or(out.marker_px);
        }
    }
    out
}

/// 怎样上色。
enum Look {
    One(FeatureStyle),
    /// 看一列的值：写着哪个值用哪种。空着的是“其他”。
    Kinds(String, HashMap<String, Option<FeatureStyle>>),
    /// 看一列的数落在哪一段。
    Ranges(String, Vec<(f64, f64, Option<FeatureStyle>)>),
    None,
}

/// 列名外面套着引号的。
fn column(s: &str) -> String {
    let s = s.trim();
    let own = s.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
    own.unwrap_or(s).replace("\"\"", "\"")
}

fn look(map: El<'_, '_>) -> Look {
    let Some(r) = kid(map, "renderer-v2") else {
        return Look::None;
    };
    let seen = said(map, "layerOpacity").parse::<f64>().unwrap_or(1.0);
    let seen = seen.clamp(0.0, 1.0);
    let all: HashMap<&str, FeatureStyle> = kid(r, "symbols")
        .into_iter()
        .flat_map(|s| s.children())
        .filter_map(|s| Some((s.attribute("name")?, symbol(s, seen))))
        .collect();
    let find = |k: El<'_, '_>| {
        let shown = k.attribute("render") != Some("false");
        let own = k.attribute("symbol").and_then(|n| all.get(n).copied());
        own.filter(|_| shown)
    };
    let on = column(r.attribute("attr").unwrap_or_default());
    match r.attribute("type") {
        Some("singleSymbol") => all.get("0").map_or(Look::None, |s| Look::One(*s)),
        Some("categorizedSymbol") => {
            let list = kid(r, "categories").into_iter().flat_map(|c| c.children());
            let mut own = HashMap::new();
            for c in list.filter(|c| c.has_tag_name("category")) {
                own.insert(c.attribute("value").unwrap_or_default().to_owned(), find(c));
                // 几个值合成的一类。
                for v in c.children().filter(|v| v.has_tag_name("val")) {
                    own.insert(v.attribute("value").unwrap_or_default().to_owned(), find(c));
                }
            }
            Look::Kinds(on, own)
        }
        Some("graduatedSymbol") => {
            let list = kid(r, "ranges").into_iter().flat_map(|c| c.children());
            let own = list.filter_map(|c| {
                let n = |k: &str| c.attribute(k)?.parse::<f64>().ok();
                Some((n("lower")?, n("upper")?, find(c)))
            });
            Look::Ranges(on, own.collect())
        }
        _ => all.values().next().map_or(Look::None, |s| match all.len() {
            1 => Look::One(*s),
            _ => Look::None,
        }),
    }
}

impl Look {
    /// 这个要素的样子；不显示的给 `None`。
    fn of(&self, fields: &[String], f: &Feature) -> Option<FeatureStyle> {
        let value = |on: &str| {
            let i = fields.iter().position(|n| n == on)?;
            f.values.get(i)
        };
        match self {
            Look::One(s) => Some(*s),
            Look::Kinds(on, all) => {
                // 那一列找不到（写的是算式），照平常的颜色画。
                let Some(v) = value(on) else {
                    return Some(FeatureStyle::default());
                };
                let v = match v {
                    Value::Null => String::new(),
                    v => v.text(),
                };
                all.get(&v).or_else(|| all.get("")).copied().flatten()
            }
            Look::Ranges(on, all) => {
                let v = match value(on) {
                    Some(Value::Int(n)) => *n as f64,
                    Some(Value::Float(v)) => *v,
                    Some(v) => v.text().parse().ok()?,
                    None => return Some(FeatureStyle::default()),
                };
                all.iter().find(|r| v >= r.0 && v <= r.1)?.2
            }
            Look::None => Some(FeatureStyle::default()),
        }
    }
}

fn system(e: Option<El<'_, '_>>) -> Option<Crs> {
    let e = kid(e?, "spatialrefsys")?;
    let code = said(e, "authid").strip_prefix("EPSG:")?.parse().ok();
    code.and_then(crs::from_epsg)
}

/// 一份数据在哪里、用里面的哪一层。别的电脑上的、网上的给 `None`。
fn place(own: &Path, from: &str) -> Option<(PathBuf, Option<String>)> {
    let mut parts = from.split('|');
    let path = parts.next()?.trim();
    if path.is_empty() || path.contains("://") || path.starts_with(['/', '\\']) {
        return None;
    }
    let layer = parts.find_map(|p| p.strip_prefix("layername=").map(str::to_owned));
    let path = own.parent()?.join(path);
    let near = path.components().all(|c| match c {
        Component::Prefix(p) => matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
        Component::Normal(n) => !crate::site::device(&n.to_string_lossy()),
        _ => true,
    });
    near.then_some((path, layer))
}

/// 从上到下的次序，和关着的那些。
fn order(root: El<'_, '_>) -> Vec<(String, bool)> {
    fn walk(e: El<'_, '_>, on: bool, out: &mut Vec<(String, bool)>) {
        for k in e.children().filter(El::is_element) {
            let own = on && k.attribute("checked") != Some("Qt::Unchecked");
            if k.has_tag_name("layer-tree-layer") {
                out.push((k.attribute("id").unwrap_or_default().to_owned(), own));
            } else if k.has_tag_name("layer-tree-group") {
                walk(k, own, out);
            }
        }
    }
    let mut out = Vec::new();
    if let Some(top) = kid(root, "layer-tree-group") {
        walk(top, true, &mut out);
    }
    out
}

/// 工程的文字。
fn text(source: &Source) -> Option<String> {
    let b = source.bytes();
    if !b.starts_with(b"PK") {
        return Some(String::from_utf8_lossy(b).into_owned());
    }
    let zip = crate::office::xml::Package::open(b.to_vec())?;
    let name = zip.files().find(|f| f.to_lowercase().ends_with(".qgs"))?;
    let name = name.to_owned();
    String::from_utf8(zip.read(&name)?).ok()
}

pub fn read(source: &std::sync::Arc<Source>) -> Result<Read, DecodeError> {
    let text = text(source).ok_or_else(crate::broken)?;
    let set = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: u32::MAX,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(&text, set).map_err(|_| crate::broken())?;
    let root = doc.root_element();
    if !root.has_tag_name("qgis") {
        return Err(crate::broken());
    }
    let list = kid(root, "projectlayers").into_iter();
    let maps: HashMap<&str, El<'_, '_>> = list
        .flat_map(|l| l.children())
        .filter(|l| l.has_tag_name("maplayer"))
        .map(|l| (said(l, "id"), l))
        .collect();
    let mut turn = order(root);
    if turn.is_empty() {
        let mut own: Vec<_> = maps.keys().map(|k| ((*k).to_owned(), true)).collect();
        own.sort();
        turn = own;
    }
    let mut target = system(kid(root, "projectCrs"));
    let mut out: Vec<Layer> = Vec::new();
    let mut styles: HashMap<String, FeatureStyle> = HashMap::new();
    // 没有画出来的：找不到、在网上或者数据库里、栅格。
    let (mut gone, mut away, mut grid) = (Vec::new(), Vec::new(), Vec::new());
    let (mut whole, mut stored) = (0usize, false);
    let mut held: HashMap<PathBuf, Option<Dataset>> = HashMap::new();
    let count = turn.len();
    // 排在上面的后画。
    for (id, on) in turn.into_iter().rev() {
        let Some(map) = maps.get(&*id) else { continue };
        let name = said(*map, "layername").to_owned();
        if matches!(
            map.attribute("type"),
            Some("raster" | "mesh" | "point-cloud" | "vector-tile")
        ) {
            grid.push(name);
            continue;
        }
        let from = said(*map, "datasource");
        let own = (said(*map, "provider") == "ogr").then(|| place(source.path(), from));
        let Some((path, part)) = own.flatten() else {
            away.push(name);
            continue;
        };
        let read = held.entry(path.clone()).or_insert_with(|| {
            let meta = std::fs::metadata(&path).ok()?;
            let fits = meta.is_file() && meta.len() < LARGE;
            let own = Source::open(&path).ok().filter(|_| fits)?;
            specular_decode::map_features(&own).ok()
        });
        let layer = read.as_ref().and_then(|set| {
            let mut all = set.layers.iter();
            let own = match &part {
                Some(p) => all.find(|l| l.name == *p),
                None => all.next(),
            };
            Some((own?, set.crs.clone()))
        });
        let Some((layer, own)) = layer else {
            gone.push(name);
            continue;
        };
        let own = system(kid(*map, "srs")).or(own);
        if target.is_none() {
            target = own.clone();
        }
        let same = match (&own, &target) {
            (Some(a), Some(b)) => a.epsg.is_some() && a.epsg == b.epsg,
            _ => true,
        };
        let look = look(*map);
        let mut made = Layer::new(name);
        made.hidden = !on;
        made.set_fields(layer.fields().to_vec());
        for (i, f) in layer.features.iter().enumerate() {
            whole += 1;
            if whole > MOST {
                break;
            }
            let Some(style) = look.of(layer.fields(), f) else {
                continue;
            };
            let mut f = f.clone();
            if !same && let (Some(from), Some(to), Some(g)) = (&own, &target, &f.geometry) {
                match moved(g, &|p| between(from, to, p)) {
                    Some(g) => f.geometry = Some(g),
                    None => stored = true,
                }
            }
            let key = format!("{}-{i}", out.len());
            if !style.is_empty() {
                styles.insert(key.clone(), style);
            }
            f.id = Some(key);
            made.features.push(f);
        }
        out.push(made);
    }
    let shown = out.len();
    let mut set = set_of("QGIS", out, target);
    set.styles = styles;
    if stored {
        set.warn("layers in another coordinate system are drawn as stored");
    }
    let mut said_all = Vec::new();
    if !gone.is_empty() {
        let names = ariadne_lang::some(&gone);
        said_all.push(tf!(
            "{n} 个图层的数据文件无法读取：{names}",
            n = gone.len(),
            names
        ));
    }
    if !away.is_empty() {
        let names = ariadne_lang::some(&away);
        said_all.push(tf!(
            "{n} 个图层的数据来自网络、数据库或其他来源，未加载：{names}",
            n = away.len(),
            names
        ));
    }
    if !grid.is_empty() {
        said_all.push(unread(grid.len(), &grid));
    }
    let title = said(root, "title");
    let title = match title.is_empty() {
        true => root.attribute("projectname").unwrap_or_default(),
        false => title,
    };
    let rows = [
        (t!("标题"), title.to_owned()),
        (
            t!("版本"),
            root.attribute("version").unwrap_or_default().to_owned(),
        ),
        (t!("图层"), format!("{shown} / {count}")),
    ];
    let rows = rows.into_iter().filter(|r| !r.1.is_empty());
    let rows = rows.map(|(k, v)| (k.to_owned(), v)).collect();
    let title = t!("QGIS 工程").to_owned();
    facts::put(source, Facts { title, rows });
    Ok(Read {
        set,
        said: said_all,
    })
}
