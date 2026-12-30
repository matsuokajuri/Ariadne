//! ARC/INFO 的交换文件 E00：一节一节的定宽文字。弧段、多边形怎么由弧段围成、标注点、
//! 属性表和投影各占一节；多边形要自己把弧段接起来。

use std::collections::HashMap;

use ariadne_lang::t;
use specular_decode::DecodeError;
use specular_gis::crs::{self, Crs, CrsKind};
use specular_gis::model::{Geometry, Layer, Pt, Value};

use super::Read;

/// 认得的几节。
const PARTS: [&str; 16] = [
    "ARC", "CNT", "GRD", "LAB", "LOG", "PAL", "PRJ", "SIN", "SPF", "TOL", "TXT", "TX6", "TX7",
    "RXP", "RPL", "IFO",
];

/// 一行里属性最多排到这么宽，接着写下一行。
const WIDE: usize = 80;

pub enum Cover {
    Map(Box<Read>),
    /// 栅格的，换成 ASCII 栅格的写法。
    Grid(String),
}

struct Lines<'a>(&'a [u8]);

impl<'a> Lines<'a> {
    fn next(&mut self) -> Option<&'a [u8]> {
        if self.0.is_empty() {
            return None;
        }
        let end = memchr::memchr(b'\n', self.0).unwrap_or(self.0.len());
        let own = &self.0[..end];
        self.0 = self.0.get(end + 1..).unwrap_or_default();
        Some(own.strip_suffix(b"\r").unwrap_or(own))
    }
}

fn number(b: &[u8]) -> Option<f64> {
    std::str::from_utf8(b).ok()?.trim().parse().ok()
}

/// 每 `w` 格一个数。
fn columns(line: &[u8], w: usize) -> impl Iterator<Item = f64> {
    line.chunks(w).map_while(number)
}

fn ints(line: &[u8]) -> Vec<i64> {
    columns(line, 10).map(|v| v as i64).collect()
}

/// 这一行开始哪一节，数是单精度还是双精度。
fn part(line: &[u8]) -> Option<(&'static str, bool)> {
    let own = std::str::from_utf8(line).ok()?.trim_end();
    let (name, kind) = own.split_once("  ")?;
    let known = PARTS.iter().find(|p| **p == name)?;
    match kind {
        "2" => Some((known, false)),
        "3" => Some((known, true)),
        _ => None,
    }
}

#[derive(Default)]
struct Arc {
    id: i64,
    line: Vec<Pt>,
}

#[derive(Default)]
struct Table {
    name: String,
    fields: Vec<String>,
    rows: Vec<Vec<Value>>,
}

/// 一列：怎么写的、内部多少字节。
struct Column {
    kind: u32,
    size: usize,
}

impl Column {
    /// 写成文字占几格。
    fn wide(&self) -> usize {
        match (self.kind, self.size) {
            (40, 9..) | (60, 8) => 24,
            (40, _) | (60, _) => 14,
            (50, 4) => 11,
            (50, _) => 6,
            _ => self.size,
        }
    }

    fn value(&self, b: &[u8]) -> Value {
        let text = || match std::str::from_utf8(b) {
            Ok(s) => s.trim().to_owned(),
            Err(_) => encoding_rs::WINDOWS_1252.decode(b).0.trim().to_owned(),
        };
        match self.kind {
            30 | 50 => number(b).map_or(Value::Null, |v| Value::Int(v as i64)),
            40 | 60 => number(b).map_or(Value::Null, Value::Float),
            _ => match text() {
                s if s.is_empty() => Value::Null,
                s => Value::Text(s),
            },
        }
    }
}

fn table(head: &[u8], lines: &mut Lines<'_>) -> Option<Table> {
    let cut = |a: usize, b: usize| head.get(a..b.min(head.len())).and_then(number);
    let name = String::from_utf8_lossy(head.get(..32)?).trim().to_owned();
    let count = cut(34, 38)? as usize;
    let rows = cut(46, 56)? as usize;
    let mut out = Table {
        name,
        ..Table::default()
    };
    let mut columns = Vec::new();
    while columns.len() < count {
        let l = lines.next()?;
        let at = |a: usize, b: usize| l.get(a..b.min(l.len())).and_then(number);
        // 删掉的列还留着定义，序号是负的，数据里没有。
        if at(65, 69).is_some_and(|n| n <= 0.0) {
            continue;
        }
        let own = String::from_utf8_lossy(l.get(..16)?).trim().to_owned();
        out.fields.push(own);
        columns.push(Column {
            kind: at(34, 37)? as u32,
            size: at(16, 19)? as usize,
        });
    }
    let wide: usize = columns.iter().map(Column::wide).sum();
    let mut row = Vec::with_capacity(wide + WIDE);
    for _ in 0..rows.min(super::MOST) {
        row.clear();
        // 行尾的空格不写，补齐了再接下一行。
        while row.len() < wide {
            let own = lines.next()?;
            row.extend_from_slice(&own[..own.len().min(WIDE)]);
            row.resize(row.len().next_multiple_of(WIDE).max(WIDE), b' ');
        }
        let mut at = 0;
        let own = columns.iter().map(|c| {
            at += c.wide();
            c.value(&row[at - c.wide()..at])
        });
        out.rows.push(own.collect());
    }
    Some(out)
}

/// 投影一节里的几样：名字对着写的什么。
fn system(own: &HashMap<String, String>) -> (Option<Crs>, Option<String>) {
    let get = |k: &str| own.get(k).map_or("", String::as_str);
    let kind = get("PROJECTION");
    let zone: u32 = get("ZONE").parse().unwrap_or(0);
    let old = get("DATUM").contains("27");
    let new = get("DATUM").contains("83");
    let south = get("YSHIFT").parse::<f64>().is_ok_and(|v| v > 0.0);
    let code = match kind {
        "" => return (None, None),
        "GEOGRAPHIC" if old => Some(4267),
        "GEOGRAPHIC" if new => Some(4269),
        "GEOGRAPHIC" => Some(4326),
        "UTM" if !(1..=60).contains(&zone) => None,
        "UTM" if old => Some(26700 + zone),
        "UTM" if new => Some(26900 + zone),
        "UTM" if south => Some(32700 + zone),
        "UTM" => Some(32600 + zone),
        _ => None,
    };
    let found = code.and_then(crs::from_epsg);
    let name = (found.is_none()).then(|| match zone {
        0 => kind.to_owned(),
        n => format!("{kind} {n}"),
    });
    let named = name.clone().map(|n| Crs::named(n, CrsKind::Projected));
    (found.or(named), name)
}

/// 照顺序接上围成多边形的弧段：负的倒过来走，零隔开外圈和里面的洞。
fn rings(own: &[i64], arcs: &HashMap<i64, usize>, all: &[Arc]) -> Vec<Vec<Pt>> {
    let mut out: Vec<Vec<Pt>> = vec![Vec::new()];
    for &n in own {
        if n == 0 {
            out.push(Vec::new());
            continue;
        }
        let Some(a) = arcs.get(&n.abs()).map(|i| &all[*i]) else {
            continue;
        };
        let Some(to) = out.last_mut() else {
            continue;
        };
        let skip = usize::from(!to.is_empty());
        if n > 0 {
            to.extend(a.line.iter().skip(skip));
        } else {
            to.extend(a.line.iter().rev().skip(skip));
        }
    }
    out.retain(|r| r.len() > 2);
    out
}

fn grid(lines: &mut Lines<'_>) -> Option<String> {
    let head = lines.next()?;
    let (w, h) = (number(head.get(..10)?)?, number(head.get(10..20)?)?);
    let none = head.get(22..).and_then(number);
    let mut two = || -> Option<(f64, f64)> {
        let l = lines.next()?;
        Some((number(l.get(..21)?)?, number(l.get(21..)?)?))
    };
    let (cell, low) = (two()?, two()?);
    two()?;
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || w.checked_mul(h)? > 1 << 30 {
        return None;
    }
    let mut out = format!(
        "ncols {w}\nnrows {h}\nxllcorner {}\nyllcorner {}\n",
        low.0, low.1
    );
    if (cell.0 - cell.1).abs() > cell.0.abs() * 1e-9 {
        out += &format!("dx {}\ndy {}\n", cell.0, cell.1);
    } else {
        out += &format!("cellsize {}\n", cell.0);
    }
    if let Some(n) = none {
        out += &format!("NODATA_value {n}\n");
    }
    // 一行画面写成几行字，每行五个数。
    for _ in 0..h {
        let mut n = 0;
        while n < w {
            let l = lines.next()?;
            for v in l.chunks(14).take(w - n) {
                out.push_str(std::str::from_utf8(v).ok()?.trim());
                out.push(' ');
                n += 1;
            }
            if l.is_empty() {
                return None;
            }
        }
        out.push('\n');
    }
    Some(out)
}

pub fn read(b: &[u8], name: String) -> Result<Cover, DecodeError> {
    let mut lines = Lines(b);
    let head = lines.next().unwrap_or_default();
    let head = String::from_utf8_lossy(head).into_owned();
    let mut words = head.split_whitespace();
    if words.next() != Some("EXP") {
        return Err(crate::broken());
    }
    if words.next() != Some("0") {
        return Err(crate::told(t!("暂不支持压缩的 E00 文件")));
    }
    let mut arcs: Vec<Arc> = Vec::new();
    let mut shapes: Vec<Vec<i64>> = Vec::new();
    let mut spots: Vec<(i64, Pt)> = Vec::new();
    let mut tables: Vec<Table> = Vec::new();
    let mut about: HashMap<String, String> = HashMap::new();
    let mut whole = false;
    let mut left_out = false;
    while let Some(l) = lines.next() {
        if l.starts_with(b"EOS") {
            whole = true;
            break;
        }
        let Some((what, double)) = part(l) else {
            continue;
        };
        let w = if double { 21 } else { 14 };
        match what {
            "ARC" => {
                while let Some(h) = lines
                    .next()
                    .map(ints)
                    .filter(|h| h[..].first() != Some(&-1))
                {
                    let (Some(&seq), Some(&n)) = (h.first(), h.get(6)) else {
                        break;
                    };
                    let n = n.clamp(0, 1 << 26) as usize * 2;
                    let mut all = Vec::with_capacity(n.min(1 << 16));
                    while all.len() < n {
                        let Some(l) = lines.next() else { break };
                        let had = all.len();
                        all.extend(columns(l, w));
                        if all.len() == had {
                            break;
                        }
                    }
                    let line = all.as_chunks::<2>().0.to_vec();
                    // 弧段按序号找，没有写序号的就是第几条。
                    let seq = if seq > 0 { seq } else { arcs.len() as i64 + 1 };
                    arcs.push(Arc { id: seq, line });
                }
            }
            "PAL" => {
                while let Some(l) = lines.next() {
                    let n = l.get(..10).and_then(number).unwrap_or(-1.0);
                    if n < 0.0 {
                        break;
                    }
                    if double {
                        lines.next();
                    }
                    let n = (n as usize).min(1 << 26);
                    let mut own = Vec::with_capacity(n.min(1 << 16));
                    let mut first = true;
                    while own.len() < n || first {
                        first = false;
                        let Some(l) = lines.next() else { break };
                        let three = ints(l);
                        let had = own.len();
                        own.extend(three.chunks(3).map(|t| t[0]));
                        if own.len() == had {
                            break;
                        }
                    }
                    own.truncate(n);
                    shapes.push(own);
                }
            }
            "LAB" => {
                while let Some(l) = lines.next() {
                    let id = l.get(..10).and_then(number).unwrap_or(-1.0);
                    let mut own = l.get(20..).into_iter().flat_map(|l| columns(l, w));
                    let (Some(x), Some(y)) = (own.next(), own.next()) else {
                        break;
                    };
                    if id < 0.0 {
                        break;
                    }
                    spots.push((id as i64, [x, y]));
                    // 接着是标注的框，用不上。
                    lines.next();
                    if double {
                        lines.next();
                    }
                }
            }
            "PRJ" => {
                while let Some(l) = lines.next().filter(|l| !l.starts_with(b"EOP")) {
                    let own = String::from_utf8_lossy(l).to_uppercase();
                    if let Some((k, v)) = own.trim().split_once(char::is_whitespace) {
                        about.entry(k.to_owned()).or_insert(v.trim().to_owned());
                    }
                }
            }
            "IFO" => {
                while let Some(l) = lines.next().filter(|l| !l.starts_with(b"EOI")) {
                    if let Some(own) = table(l, &mut lines) {
                        tables.push(own);
                    }
                }
            }
            "GRD" => return grid(&mut lines).map(Cover::Grid).ok_or_else(crate::broken),
            "TXT" | "TX6" | "TX7" => left_out = true,
            _ => {}
        }
    }
    let find = |ext: &str| {
        let own = tables.iter().find(|t| t.name.ends_with(ext));
        own.filter(|t| !t.fields.is_empty())
    };
    let mut layers = Vec::new();
    let known: HashMap<i64, usize> = arcs.iter().enumerate().map(|(i, a)| (a.id, i)).collect();
    let mut add = |name: String, what: Vec<Option<Geometry>>, from: Option<&Table>| {
        let mut layer = Layer::new(name);
        layer.set_fields(from.map_or_else(Vec::new, |t| t.fields.clone()));
        for (i, g) in what.into_iter().enumerate() {
            if g.is_none() {
                continue;
            }
            let values = from.and_then(|t| t.rows.get(i)).cloned();
            layer.features.push(specular_gis::model::Feature {
                id: Some(format!("{}-{i}", layers.len())),
                geometry: g,
                values: values.unwrap_or_default(),
            });
        }
        if !layer.features.is_empty() {
            layers.push(layer);
        }
    };
    // 第一个多边形是外面的整个世界。
    let areas: Vec<Option<Geometry>> = (shapes.iter().enumerate())
        .map(|(i, own)| {
            let own = rings(own, &known, &arcs);
            (i > 0 && !own.is_empty()).then_some(Geometry::Polygon(own))
        })
        .collect();
    let filled = areas.iter().any(Option::is_some);
    let table = find(".PAT");
    if filled {
        add(t!("多边形").to_owned(), areas, table);
    }
    let lines_of = arcs.into_iter().map(|a| {
        let own = a.line;
        (own.len() > 1).then_some(Geometry::LineString(own))
    });
    add(t!("线").to_owned(), lines_of.collect(), find(".AAT"));
    if !filled {
        let own = spots.iter().map(|s| Some(Geometry::Point(s.1)));
        add(t!("点").to_owned(), own.collect(), table);
    }
    let (crs, note) = system(&about);
    let mut set = super::set_of("E00", layers, crs);
    set.crs_note = note;
    if set.layers.len() == 1 {
        set.layers[0].name = name;
    }
    let mut said = Vec::new();
    if !whole {
        said.push(t!("文件不完整，末尾数据缺失").to_owned());
    }
    if left_out {
        said.push(t!("文字注记未显示").to_owned());
    }
    Ok(Cover::Map(Box::new(Read { set, said })))
}
