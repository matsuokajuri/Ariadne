//! 第 5 到 9 版：一条流里有好些部分，开头的目录写着每个部分叫什么、在哪儿。
//!
//! 文字是一整条 UTF-16，按“区”分成正文、脚注、页眉页脚、文本框和表格；样子写在 512 字节
//! 的页里；别的都用同一种“编号、类型、值”的写法。

use std::collections::HashMap;

use specular_cfb::Cfb;

use super::{Span, base, cover, emu, list, mixed, numeral, object, sized, sorted, word};
use crate::office::draw::web_kind;
use crate::office::old::{i32_at, u16_at, u32_at, wide};
use crate::office::prose::{
    Book, Cell, Edge, Edges, Layout, Line, Look, Rgb, Row, Runs, Sheet, Spot, Tab, field, run,
    table,
};
use crate::office::xml::Package;

/// 目录里的一条。
struct Entry<'a> {
    name: [u8; 4],
    id: usize,
    at: usize,
    data: &'a [u8],
}

fn entries(b: &[u8]) -> Vec<Entry<'_>> {
    let mut out = Vec::new();
    let mut table = 0x18;
    // 目录可以有好几张，一张指着下一张。
    while let Some(next) = u32_at(b, table + 4) {
        let mut at = table + 8;
        for _ in 0..word(b, table + 2).min(0x20) {
            let long = word(b, at);
            if long < 0x18 || at + long > b.len() {
                break;
            }
            let from = u32_at(b, at + 16).unwrap_or(0) as usize;
            let size = u32_at(b, at + 20).unwrap_or(0) as usize;
            if let Some(data) = from.checked_add(size).and_then(|to| b.get(from..to)) {
                let mut name = [0; 4];
                for (n, c) in name.iter_mut().zip(&b[at + 2..at + 6]) {
                    *n = if *c == b' ' { 0 } else { *c };
                }
                out.push(Entry {
                    name,
                    id: word(b, at + 6),
                    at: from,
                    data,
                });
            }
            at += long;
        }
        if next == u32::MAX || next as usize <= table || out.len() > 100_000 {
            break;
        }
        table = next as usize;
    }
    out
}

/// 一个“编号、类型、值”。
#[derive(Clone, Copy, Debug)]
struct Item<'a> {
    id: u8,
    kind: u8,
    value: u32,
    /// 类型是一整块的，里面的字节。
    inner: &'a [u8],
}

impl Item<'_> {
    fn on(&self) -> bool {
        // 0x02 是关，0x0A 是开。
        self.kind == 0x0A
    }

    fn signed(&self) -> i32 {
        if self.kind >> 4 == 1 && self.kind != 0x12 {
            i32::from(self.value as u16 as i16)
        } else {
            self.value as i32
        }
    }
}

/// 一块里的各项：开头两个字节不用，后面一项接一项。
fn items(b: &[u8]) -> Vec<Item<'_>> {
    let mut out = Vec::new();
    let mut at = 2;
    while let Some(w) = u16_at(b, at) {
        let [id, kind] = w.to_le_bytes();
        let mut item = Item {
            id,
            kind,
            value: 0,
            inner: &[],
        };
        let long = match kind >> 4 {
            0 => 2,
            1 => {
                let Some(v) = u16_at(b, at + 2) else { break };
                item.value = u32::from(if kind == 0x12 { v & 0xFF } else { v });
                4
            }
            2 => {
                let from = if kind == 0x2A { at + 6 } else { at + 2 };
                let Some(v) = u32_at(b, from) else { break };
                item.value = v;
                from + 4 - at
            }
            8 => {
                let long = word(b, at + 2);
                let Some(inner) = b.get(at + 4..at + 2 + long).filter(|_| long >= 2) else {
                    break;
                };
                item.inner = inner;
                2 + long
            }
            _ => break,
        };
        out.push(item);
        at += long;
    }
    out
}

fn get(all: &[Item<'_>], id: u8) -> Option<u32> {
    all.iter().find(|i| i.id == id).map(|i| i.value)
}

/// 一条条记录：前两个字节是连自己在内的长度。
fn records(b: &[u8], n: usize) -> Vec<Vec<Item<'_>>> {
    let mut out = Vec::new();
    let mut at = 0;
    for _ in 0..n {
        let long = word(b, at);
        let Some(own) = b.get(at + 2..at + long).filter(|_| long >= 2) else {
            break;
        };
        out.push(items(own));
        at += long;
    }
    out
}

/// “位置和记录”的表：几个位置，和记录从哪儿开始。
fn places(b: &[u8]) -> Option<(Vec<usize>, &[u8])> {
    let n = u32_at(b, 0)? as usize;
    let data = b.get(n.checked_mul(4)?.checked_add(16)?..)?;
    Some((list(b, 12, n + 1)?, data))
}

fn color(v: u32) -> Rgb {
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

/// 写着样子的一页。
fn page(b: &[u8], text: usize) -> Vec<Span<'_>> {
    let n = word(b, 0);
    let Some(at) = list(b, 4, n + 1).filter(|_| n <= 0x100) else {
        return Vec::new();
    };
    let place = |i: usize| if at[i] == 0 { text } else { at[i] };
    (0..n)
        .map(|i| {
            let from = word(b, 8 + 4 * n + 2 * i);
            let long = word(b, from);
            let look = if from == 0 || long < 2 {
                &[][..]
            } else {
                b.get(from + 2..from + long).unwrap_or_default()
            };
            Span {
                from: place(i),
                to: place(i + 1),
                look,
            }
        })
        .collect()
}

/// 文字的一个区。
#[derive(Clone, Copy)]
struct Zone {
    from: usize,
    to: usize,
    /// 1 正文，2 脚注，3 尾注，5 文本框和表格，6 页眉，7 页脚。
    kind: u32,
}

fn zones(text: &Entry<'_>, all: &[Entry<'_>]) -> Vec<Zone> {
    let whole = Zone {
        from: text.at,
        to: text.at + text.data.len(),
        kind: 1,
    };
    let Some((v, data)) = all
        .iter()
        .find(|e| &e.name == b"STRS")
        .and_then(|e| places(e.data))
    else {
        return vec![whole];
    };
    let many = v.len() - 1;
    let long = text.data.len() / 2;
    // 写的一般是每个区多长；要是从小到大正好数到头，那就是位置。
    let mut ends: Vec<usize> = v.clone();
    if !(v.is_sorted() && v[many] == long && v.iter().sum::<usize>() != long) {
        let mut at = 0;
        for e in &mut ends {
            at = (at + *e).min(long);
            *e = at;
        }
        if v[0] != 0 {
            ends.insert(0, 0);
        }
    }
    let records = records(data, many);
    let mut kind = 1;
    let out: Vec<Zone> = (0..many)
        .map(|i| {
            if let Some(k) = records.get(i).and_then(|r| get(r, 0)) {
                kind = k;
            }
            Zone {
                from: text.at + 2 * ends[i],
                to: text.at + 2 * ends[i + 1],
                kind,
            }
        })
        .collect();
    if out.iter().any(|z| z.kind == 1 && z.to > z.from) {
        out
    } else {
        vec![whole]
    }
}

/// 脚注和尾注：注文从哪儿到哪儿。
fn notes(all: &[Entry<'_>], name: &[u8; 4], zones: &[Zone]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for e in all.iter().filter(|e| &e.name == name) {
        let zone = u32_at(e.data, 0).and_then(|i| zones.get(i as usize));
        let n = u32_at(e.data, 4).unwrap_or(0) as usize;
        let Some(zone) = zone.filter(|_| n <= e.data.len() / 12) else {
            continue;
        };
        let at = list(e.data, 16, n + 1).unwrap_or_default();
        out.extend(at.windows(2).map(|w| {
            let place = |v: usize| (zone.from + 2 * v).min(zone.to);
            (place(w[0]), place(w[1]))
        }));
    }
    out
}

/// 文字里一个占位的字代表什么。
#[derive(Clone, Copy, Default)]
struct Thing {
    /// 2 图片，3 表格。
    kind: u32,
    size: (f64, f64),
    id: usize,
}

/// 摆在页面上的框。
#[derive(Default)]
struct Frame {
    page: usize,
    /// 8 对象，9 文本框，12 表格。
    kind: u32,
    spot: [f64; 2],
    size: (f64, f64),
    wrap: &'static str,
    zone: Option<usize>,
    object: Option<usize>,
    ole: Option<usize>,
    table: Option<usize>,
}

/// 表格的一格：上、左、下、右。
struct Square {
    at: [f64; 4],
    own: Cell,
}

struct File<'a> {
    b: &'a [u8],
    zones: Vec<Zone>,
    chars: Vec<Span<'a>>,
    paras: Vec<Span<'a>>,
    fonts: Vec<String>,
    /// 脚注、尾注。
    notes: [Vec<(usize, usize)>; 2],
    things: HashMap<usize, Thing>,
    pictures: HashMap<usize, &'a [u8]>,
    frames: Vec<Frame>,
    tables: HashMap<usize, Vec<Square>>,
    /// 每个区里各格到哪儿为止。
    cells: HashMap<usize, Vec<usize>>,
    /// 链接：从哪儿到哪儿、去哪儿。
    links: Vec<(usize, usize, String)>,
    sheet: Sheet,
    ole: &'a Cfb<'a>,
}

/// 写到哪儿了。
#[derive(Default)]
struct Pen {
    noted: [usize; 2],
    /// 上一个编号的写法和数到几。
    number: Option<(u32, u32)>,
    /// 估计排到第几页、多高：页面上的框要挂在那一页的段落上。
    page: usize,
    down: f64,
    hung: usize,
    depth: usize,
}

pub fn convert(b: &[u8], ole: &Cfb<'_>) -> Option<Package> {
    let all = entries(b);
    let text = all.iter().find(|e| &e.name == b"TEXT")?;
    let zones = zones(text, &all);
    let looks = |name: &[u8; 4]| {
        let pages = all.iter().filter(|e| &e.name == name);
        sorted(pages.flat_map(|e| page(e.data, text.at)).collect())
    };
    let one = |name: &[u8; 4]| all.iter().find(|e| &e.name == name).map(|e| e.data);
    let mut lacks: Vec<&str> = Vec::new();
    let dop = one(b"DOP\0").and_then(|d| d.get(2..)).unwrap_or_default();
    let (sheet, plain) = sheet(&items(dop));
    if !plain {
        lacks.push(t!("页面的背景和图案边框未显示"));
    }
    let mut file = File {
        b,
        chars: looks(b"FDPC"),
        paras: looks(b"FDPP"),
        fonts: one(b"FONT").map(fonts).unwrap_or_default(),
        notes: [b"FTN\0", b"EDN\0"].map(|n| notes(&all, n, &zones)),
        things: things(&all, &zones),
        pictures: all
            .iter()
            .filter(|e| &e.name == b"PICT")
            .filter_map(|e| Some((e.id, picture(e.data)?)))
            .collect(),
        frames: Vec::new(),
        tables: one(b"MCLD").map(tables).unwrap_or_default(),
        cells: all
            .iter()
            .filter(|e| &e.name == b"TCD\0")
            .filter_map(|e| {
                let zone = zones.get(e.id)?;
                let (at, _) = places(e.data)?;
                Some((e.id, at.iter().map(|v| zone.from + 2 * v).collect()))
            })
            .collect(),
        links: links(&all, &zones),
        zones,
        sheet,
        ole,
    };
    let (frames, plain) = one(b"FRAM").map_or((Vec::new(), true), frames);
    if !plain {
        lacks.push(t!("图案边框未显示"));
    }
    file.frames = frames;
    let mut book = Book {
        base: base("Times New Roman", 10.0),
        default_tab: 36.0,
        ..Book::default()
    };
    for l in lacks {
        book.lack(l);
    }
    let mut sheet = file.sheet.clone();
    let mut pen = Pen::default();
    for which in 0..2 {
        let Some(zone) = file.zones.iter().find(|z| {
            z.kind == 6 + which as u32
                && !b[z.from..z.to]
                    .chunks_exact(2)
                    .all(|c| matches!(c, [13 | 10 | 0, 0]))
        }) else {
            continue;
        };
        let path = book.band(which);
        book.part.clone_from(&path);
        let xml = file.body(&mut book, &mut pen, zone.from, zone.to);
        book.part.clear();
        sheet.refs += &book.hang(which, &path, "default", &xml);
    }
    pen = Pen::default();
    let mut body = String::new();
    for z in file.zones.iter().filter(|z| z.kind == 1) {
        body += &file.body(&mut book, &mut pen, z.from, z.to);
    }
    // 没有挂上的框，放在最后。
    pen.page = usize::MAX;
    let rest = file.hang(&mut book, &mut pen);
    if !rest.is_empty() {
        body += &format!("<p>{rest}</p>");
    }
    body += &sheet.xml();
    Some(book.finish(&body))
}

/// 纸张；第二个值是“没有不会画的东西”。
fn sheet(d: &[Item<'_>]) -> (Sheet, bool) {
    let mut s = Sheet {
        margins: [72.0, 90.0, 72.0, 90.0],
        ..Sheet::default()
    };
    let long = |id| get(d, id).map(emu);
    if let (Some(w), Some(h)) = (long(0), long(1))
        && (36.0..=2880.0).contains(&w)
        && (36.0..=2880.0).contains(&h)
    {
        (s.w, s.h) = (w, h);
    }
    let m = [2, 3, 4, 5].map(long);
    let side = |i: usize| m[i].unwrap_or(s.margins[i]).max(0.0);
    let m = [side(0), side(1), side(2), side(3)];
    if m[0] + m[2] < s.h - 36.0 && m[1] + m[3] < s.w - 36.0 {
        s.margins = m;
    }
    let many = get(d, 8).map_or(1, |v| v as usize + 1);
    if (2..=14).contains(&many) {
        let gap = long(0x1C)
            .filter(|v| (0.0..200.0).contains(v))
            .unwrap_or(36.0);
        let wide = (s.room() - gap * (many - 1) as f64) / many as f64;
        if wide > 9.0 {
            s.columns = vec![(wide, gap); many];
            s.rule = d.iter().any(|i| i.id == 0x0A && i.on());
        }
    }
    (s, !d.iter().any(|i| matches!(i.id, 0x13 | 0x15)))
}

fn fonts(b: &[u8]) -> Vec<String> {
    let n = u32_at(b, 4).unwrap_or(0) as usize;
    let mut out = Vec::new();
    let mut at = 20 + 4 * n.min(b.len());
    while out.len() < n
        && let Some(long) = u16_at(b, at)
        && let Some(name) = b.get(at + 2..at + 2 + 2 * usize::from(long))
    {
        let name = wide(name);
        out.push(name.trim_end_matches('\0').to_owned());
        at += 6 + 2 * usize::from(long);
    }
    out
}

/// 图片前面有它自己的开头，跳到认得的地方。
fn picture(b: &[u8]) -> Option<&[u8]> {
    (0..b.len().min(64)).map(|i| &b[i..]).find(|b| {
        b.starts_with(&[1, 0, 9, 0, 0, 3])
            || b.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
            || (b.starts_with(&[1, 0, 0, 0]) && b.get(40..44) == Some(b" EMF"))
            || web_kind(b).is_some_and(|k| k != "image/svg+xml")
    })
}

fn things(all: &[Entry<'_>], zones: &[Zone]) -> HashMap<usize, Thing> {
    let mut out = HashMap::new();
    for e in all.iter().filter(|e| &e.name == b"EOBJ") {
        let (Some(zone), Some((at, data))) = (zones.get(e.id), places(e.data)) else {
            continue;
        };
        for (at, d) in at.iter().zip(records(data, at.len() - 1)) {
            let long = |id| get(&d, id).map_or(0.0, emu);
            let thing = Thing {
                kind: get(&d, 0).unwrap_or(0),
                size: (long(1), long(2)),
                id: get(&d, 3).unwrap_or(0) as usize,
            };
            out.insert(zone.from + 2 * at, thing);
        }
    }
    out
}

fn frames(b: &[u8]) -> (Vec<Frame>, bool) {
    let mut plain = true;
    let all = records(b.get(2..).unwrap_or_default(), word(b, 0))
        .iter()
        .map(|d| {
            let long = |id| get(d, id).map_or(0.0, emu);
            let id = |id| get(d, id).map(|v| v as usize);
            let mut f = Frame {
                page: get(d, 0).map_or(0, |v| usize::from(v as u16)).min(100_000),
                kind: get(d, 1).unwrap_or(0),
                spot: [long(4), long(5)],
                size: (long(6), long(7)),
                wrap: match get(d, 2).unwrap_or(0) & 3 {
                    0 => "square",
                    1 => "left",
                    2 => "right",
                    _ => "topAndBottom",
                },
                zone: id(0x18),
                table: id(0x2A).filter(|v| *v < 0x8000),
                ..Frame::default()
            };
            plain &= !d.iter().any(|i| i.id == 0x10);
            if let Some(i) = d.iter().find(|i| i.id == 0x11) {
                // 三个一组：编号、零、说的是哪一种。
                let v: Vec<i32> = i
                    .inner
                    .chunks_exact(4)
                    .filter_map(|c| i32_at(c, 0))
                    .collect();
                for t in v.chunks_exact(3) {
                    let id = usize::try_from(t[0]).ok();
                    match t[2] {
                        0 => f.object = id,
                        1 => f.ole = id,
                        _ => {}
                    }
                }
            }
            f
        })
        .collect();
    (all, plain)
}

fn edge(d: &[Item<'_>], style: u8, tint: u8, width: f64) -> Option<Edge> {
    let kind = match get(d, style)? {
        0 => return None,
        2..=4 => "double",
        5 | 8 | 9 => "dashed",
        6 | 7 => "dotted",
        10 => "triple",
        _ => "single",
    };
    Some(Edge {
        kind,
        width,
        color: get(d, tint).map_or([0; 3], color),
    })
}

/// 底纹：两种颜色按几成混起来。
fn shade(d: &[Item<'_>], [one, two, pattern]: [u8; 3]) -> Option<Rgb> {
    let share = match get(d, pattern)? {
        0 => return None,
        1 => 1.0,
        v @ 2..=9 => f64::from(v) / 10.0,
        _ => 0.5,
    };
    let ink = |id, usual| get(d, id).map_or(usual, color);
    Some(mixed(ink(one, [0; 3]), ink(two, [255; 3]), share))
}

/// 每张表有哪些格。
fn tables(b: &[u8]) -> HashMap<usize, Vec<Square>> {
    let mut out = HashMap::new();
    let n = u32_at(b, 4).unwrap_or(0) as usize;
    let Some(ids) = list(b, 8, n.min(b.len())) else {
        return out;
    };
    let mut at = 8 + 4 * n;
    for id in ids {
        // 表自己的说明没有用得上的。
        at += word(b, at).max(2);
        let Some(many) = u32_at(b, at) else { break };
        at += 4;
        let mut all = Vec::new();
        for _ in 0..many.min(10_000) {
            let long = word(b, at);
            let Some(own) = b.get(at + 2..at + long).filter(|_| long >= 2) else {
                return out;
            };
            at += long;
            let d = items(own);
            let place = |id| {
                let v = d.iter().find(|i| i.id == id).map_or(0, Item::signed);
                f64::from(v) * 0.75
            };
            let line = |tint: u8| edge(&d, tint + 1, tint, 0.75);
            let edges: Edges = [line(0x20), line(0x23), line(0x29), line(0x26)];
            all.push(Square {
                at: [place(0), place(1), place(2), place(3)],
                own: Cell {
                    edges,
                    back: shade(&d, [0x1D, 0x1E, 0x1F]),
                    stand: match get(&d, 0x18) {
                        Some(1) => "center",
                        Some(2) => "bottom",
                        _ => "top",
                    },
                    upright: d.iter().any(|i| i.id == 0x2C && i.on()),
                    ..Cell::default()
                },
            });
        }
        out.insert(id, all);
    }
    out
}

/// 网页链接：文字里的一段，地址在后面的字符串表里。
fn links(all: &[Entry<'_>], zones: &[Zone]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    for e in all.iter().filter(|e| &e.name == b"TOKN") {
        let (Some(zone), Some((at, data))) = (zones.get(e.id), places(e.data)) else {
            continue;
        };
        let n = at.len() - 1;
        // 先是每一段是什么，再是每一段用第几个字符串，最后是字符串。
        let skip = |from: usize| {
            (0..n).try_fold(from, |at, _| {
                let long = word(data, at);
                (long >= 2 && at + long <= data.len()).then_some(at + long)
            })
        };
        let Some((second, third)) = skip(0).and_then(|s| Some((s, skip(s)?))) else {
            continue;
        };
        let what = records(data, n);
        let which = records(&data[second..], n);
        let names = strings(&data[third..]);
        for ((at, what), which) in at.iter().zip(what).zip(which) {
            let kind = what.iter().find(|i| i.id == 2).map(Item::signed);
            let long = get(&what, 1).unwrap_or(0) as usize;
            let name = get(&which, 0).and_then(|i| names.get(i as usize));
            if kind == Some(-2)
                && let Some(name) = name
                && long > 0
            {
                let from = zone.from + 2 * at;
                out.push((from, (from + 2 * long).min(zone.to), name.clone()));
            }
        }
    }
    out.sort_by_key(|l| l.0);
    out
}

fn strings(b: &[u8]) -> Vec<String> {
    let n = u32_at(b, 4).unwrap_or(0) as usize;
    let mut at = 20usize.saturating_add(n.saturating_mul(4));
    let mut out = Vec::new();
    while out.len() < n
        && let Some(long) = u16_at(b, at)
        && let Some(own) = b.get(at + 2..at + 2 + 2 * usize::from(long))
    {
        out.push(wide(own).trim_end_matches('\0').to_owned());
        at += 2 + 2 * usize::from(long);
    }
    out
}

/// 编号：0 没有；低一半是写法，高一半是后面跟什么。
fn counted(v: u32) -> Option<(u16, &'static str)> {
    let (after, style) = ((v >> 16) as u16, v as u16);
    (after < 5 && (2..=6).contains(&style)).then_some((
        style,
        match after {
            0 => ")",
            3 => "-",
            _ => ".",
        },
    ))
}

impl File<'_> {
    fn unit(&self, at: usize) -> u16 {
        u16_at(self.b, at).unwrap_or(0)
    }

    /// `from..to` 的几段。
    fn body(&self, book: &mut Book, pen: &mut Pen, from: usize, to: usize) -> String {
        if pen.depth > 4 {
            return String::new();
        }
        let mut out = String::new();
        let mut fresh = false;
        for p in cover(&self.paras, from, to) {
            let mut at = p.from;
            while at + 1 < p.to {
                let mut end = at;
                while end + 1 < p.to && !matches!(self.unit(end), 0x0C | 0x0D) {
                    end += 2;
                }
                let stop = if end + 1 < p.to { self.unit(end) } else { 0 };
                let turn = stop == 0x0C && book.part.is_empty() && pen.depth == 0;
                // 单独一个换页的字不算一段。
                if end > at || !turn {
                    out += &self.para(book, pen, p.look, (at, end), fresh);
                    fresh = false;
                }
                if turn {
                    fresh = true;
                    pen.page += 1;
                    pen.down = 0.0;
                }
                at = end + 2;
            }
        }
        out
    }

    /// 该挂在这一页的框。
    fn hang(&self, book: &mut Book, pen: &mut Pen) -> String {
        let mut out = String::new();
        if !book.part.is_empty() || pen.depth > 0 {
            return out;
        }
        // 文字里已经有位置的对象和表格，不再摆一次。
        let placed = |kind: u32, id: Option<usize>| {
            id.is_some_and(|id| {
                self.things
                    .values()
                    .any(|t| t.id == id && (t.kind == 3) == (kind == 12))
            })
        };
        while let Some(f) = self.frames.get(pen.hung) {
            if f.page > pen.page {
                break;
            }
            pen.hung += 1;
            let spot = Spot {
                from: ["page", "page"],
                x: f.spot[0],
                y: f.spot[1],
                align: ["", ""],
                wrap: f.wrap,
            };
            let zone = f.zone.and_then(|i| self.zones.get(i));
            match f.kind {
                8 if !placed(8, f.object) => {
                    let found = f
                        .object
                        .and_then(|id| self.pictures.get(&id).map(|p| p.to_vec()))
                        .or_else(|| object(self.ole, f.ole.or(f.object)?));
                    match found {
                        Some(p) => {
                            out += &book.image(&p, sized(f.size.0, f.size.1), Some(spot), "")
                        }
                        None => book.lack(t!("部分嵌入对象未显示")),
                    }
                }
                9 | 12 if f.kind == 9 || !placed(12, f.table) => {
                    pen.depth += 1;
                    let own = match (f.table, zone) {
                        (Some(id), _) if f.kind == 12 && self.tables.contains_key(&id) => {
                            self.grid(book, pen, id, f.size)
                        }
                        (_, Some(z)) if z.kind == 5 => self.body(book, pen, z.from, z.to),
                        _ => String::new(),
                    };
                    pen.depth -= 1;
                    if !own.is_empty() {
                        let size = sized(f.size.0, f.size.1);
                        out += &book.frame(&own, size, Some(spot), None, None, 0.0);
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn para(
        &self,
        book: &mut Book,
        pen: &mut Pen,
        d: &[u8],
        (from, to): (usize, usize),
        fresh: bool,
    ) -> String {
        let mut runs = Runs::default();
        runs.raw(&self.hang(book, pen));
        let d = items(d);
        let mut layout = self.layout(&d);
        layout.fresh = fresh;
        let all = cover(&self.chars, from, to.max(from + 1));
        let first = all
            .first()
            .map_or_else(Look::default, |s| self.look(&items(s.look)));
        self.label(&mut runs, pen, &d, &first, &mut layout);
        let mut out = String::new();
        let mut tall = 0.0;
        for s in all {
            let own = items(s.look);
            let look = self.look(&own);
            let mut text = String::new();
            let mut link = None;
            for at in (s.from..s.to.min(to)).step_by(2) {
                let mine = self.links.iter().position(|l| l.0 <= at && at < l.1);
                if mine != link {
                    self.put(book, &mut runs, &look, &mut text, link);
                    link = mine;
                }
                let c = self.unit(at);
                let shown = match c {
                    9 => '\t',
                    0x0A | 0x0B => '\n',
                    0x0E => '\u{0E}',
                    0x1E => '\u{2011}',
                    0x1F => '\u{A0}',
                    0xD800..=0xDFFF => {
                        let two = [c, self.unit(at + 2)];
                        match char::decode_utf16(two).next() {
                            Some(Ok(c)) => c,
                            _ => continue,
                        }
                    }
                    0x23 if matches!(get(&own, 0), Some(3..=5)) => {
                        self.put(book, &mut runs, &look, &mut text, link);
                        let part = self.special(book, pen, &own, &look);
                        runs.raw(&part);
                        continue;
                    }
                    0xFFFC => {
                        self.put(book, &mut runs, &look, &mut text, link);
                        let Some(t) = self.things.get(&at) else {
                            continue;
                        };
                        tall += t.size.1.clamp(0.0, 2000.0);
                        if t.kind == 3 && self.tables.contains_key(&t.id) {
                            // 表格不能在段落里，前后各断开。
                            if !runs.is_empty() {
                                out += &format!("<p>{}{}</p>", layout.xml(), runs.take());
                            }
                            pen.depth += 1;
                            out += &self.grid(book, pen, t.id, t.size);
                            pen.depth -= 1;
                            continue;
                        }
                        let found = match self.pictures.get(&t.id) {
                            Some(p) if t.kind == 2 => Some(p.to_vec()),
                            _ => object(self.ole, t.id),
                        };
                        match found {
                            Some(p) => {
                                let size = sized(t.size.0, t.size.1);
                                runs.raw(&book.image(&p, size, None, ""));
                            }
                            None => book.lack(t!("部分嵌入对象未显示")),
                        }
                        continue;
                    }
                    0..32 => continue,
                    c => char::from_u32(c.into()).unwrap_or(' '),
                };
                text.push(shown);
            }
            self.put(book, &mut runs, &look, &mut text, link);
        }
        self.walk(pen, &layout, (from, to), first.size, tall);
        let inner = runs.take();
        if inner.is_empty() && !out.is_empty() {
            return out;
        }
        let inner = if inner.is_empty() {
            run(&first, "")
        } else {
            inner
        };
        out + &format!("<p>{}{inner}</p>", layout.xml())
    }

    /// 估计这一段排完在第几页。
    fn walk(&self, pen: &mut Pen, l: &Layout, (from, to): (usize, usize), size: f64, tall: f64) {
        if pen.depth > 0 {
            return;
        }
        let size = if size > 0.0 { size } else { 10.0 };
        let wide: f64 = (from..to)
            .step_by(2)
            .map(|at| {
                if self.unit(at) >= 0x2E80 {
                    size
                } else {
                    size * 0.48
                }
            })
            .sum();
        let room = (self.sheet.room() / self.sheet.columns.len().max(1) as f64 - l.left - l.right)
            .max(size);
        let times = if let Line::Times(k) = l.line { k } else { 1.0 };
        pen.down += (wide / room).ceil().max(1.0) * size * 1.2 * times + l.before + l.after + tall;
        let page = (self.sheet.h - self.sheet.margins[0] - self.sheet.margins[2]).max(36.0)
            * self.sheet.columns.len().max(1) as f64;
        while pen.down > page {
            pen.down -= page;
            pen.page += 1;
        }
    }

    fn put(
        &self,
        book: &mut Book,
        runs: &mut Runs,
        look: &Look,
        text: &mut String,
        link: Option<usize>,
    ) {
        if text.is_empty() {
            return;
        }
        match link {
            Some(i) => {
                let mut own = Runs::default();
                own.text(look, text);
                runs.raw(&book.link(&self.links[i].2, &own.take()));
            }
            None => runs.text(look, text),
        }
        text.clear();
    }

    /// 脚注、尾注、页码、日期和时间。
    fn special(&self, book: &mut Book, pen: &mut Pen, d: &[Item<'_>], look: &Look) -> String {
        match get(d, 0) {
            Some(v @ (3 | 4)) => {
                let which = v as usize - 3;
                let i = pen.noted[which];
                pen.noted[which] += 1;
                let Some(&(from, to)) = self.notes[which].get(i) else {
                    return String::new();
                };
                let part = std::mem::replace(&mut book.part, Book::note_part(which).to_owned());
                pen.depth += 1;
                let body = self.body(book, pen, from, to);
                pen.depth -= 1;
                book.part = part;
                book.note(which, &body, look, None)
            }
            _ => match get(d, 0x22).unwrap_or(0) as i32 {
                -1 => field(look, "PAGE", "1"),
                -4 => field(look, "DATE", ""),
                -5 => field(look, "TIME", ""),
                _ => String::new(),
            },
        }
    }

    /// 编号或者项目符号，写在悬挂出来的地方。
    fn label(
        &self,
        runs: &mut Runs,
        pen: &mut Pen,
        d: &[Item<'_>],
        look: &Look,
        layout: &mut Layout,
    ) {
        let v = get(d, 0x14).unwrap_or(0);
        let mut look = Look {
            under: 0,
            ..look.clone()
        };
        let bullet = matches!(get(d, 3), Some(1 | 2));
        let shown = if let Some((style, after)) = counted(v) {
            let n = match pen.number {
                Some((same, n)) if same == v => n + 1,
                _ => get(d, 0x15).filter(|n| *n <= 1_000_000).unwrap_or(1),
            };
            pen.number = Some((v, n));
            numeral(style, n) + after
        } else {
            pen.number = None;
            if !bullet {
                return;
            }
            // 低字节是 Wingdings 里的哪个字；符号字体的字排在 U+F000 以后。
            if v & 0xFF > 0x20 {
                look.font = "Wingdings".to_owned();
                look.bold = false;
                look.italic = false;
                char::from_u32(0xF000 | v & 0xFF)
                    .unwrap_or_default()
                    .to_string()
            } else {
                "\u{2022}".to_owned()
            }
        };
        if layout.first >= 0.0 {
            layout.left += 18.0 + layout.first;
            layout.first = -18.0;
        }
        runs.text(&look, &shown);
        runs.text(&look, "\t");
    }

    fn look(&self, d: &[Item<'_>]) -> Look {
        let mut l = Look::default();
        for i in d {
            match i.id {
                2 => l.bold = i.on(),
                3 => l.italic = i.on(),
                4 => l.outline = i.on(),
                5 => l.shadow = i.on(),
                0x10 => l.strike = i.on(),
                0x13 => l.small = i.on(),
                0x14 => l.caps = i.on(),
                0x0C => l.size = emu(i.value).clamp(1.0, 1000.0),
                0x0F => l.rise = [0, 1, -1][(i.value as usize).min(2)],
                0x1E => {
                    l.under = match i.value {
                        0 => 0,
                        3 | 23 => 2,
                        _ => 1,
                    }
                }
                0x24 => {
                    if let Some(first) = items(i.inner).first()
                        && let Some(f) = self.fonts.get(first.value as usize & 0xFF)
                    {
                        l.font.clone_from(f);
                    }
                }
                0x2E => l.color = Some(color(i.value)).filter(|c| *c != [0; 3]),
                _ => {}
            }
        }
        l
    }

    fn layout(&self, d: &[Item<'_>]) -> Layout {
        let long = |id| get(d, id).map_or(0.0, emu);
        let mut l = Layout {
            align: match get(d, 4) {
                Some(1) => "right",
                Some(2) => "center",
                Some(3) => "both",
                _ => "left",
            },
            first: long(0x0C),
            left: long(0x0D),
            right: long(0x0E),
            before: long(0x12),
            after: long(0x13),
            back: shade(d, [0x23, 0x24, 0x25]),
            ..Layout::default()
        };
        if let Some(v) = get(d, 0x34) {
            let k = f64::from(v) / 1_219_200.0;
            if (0.5..=10.0).contains(&k) && (k - 1.0).abs() > 0.01 {
                l.line = Line::Times(k);
            }
        }
        let sides = get(d, 0x1E).unwrap_or(0);
        for (e, bit) in l.edges.iter_mut().zip([1, 4, 2, 8]) {
            if sides & bit != 0 {
                *e = edge(d, 0x20, 0x1F, long(0x21).clamp(0.25, 12.0));
            }
        }
        if let Some(t) = d.iter().find(|i| i.id == 0x32) {
            l.tabs = tabs(&items(t.inner));
        }
        l
    }

    /// 一张表：格子只写着自己的四边，行和列要从四边看出来。
    fn grid(&self, book: &mut Book, pen: &mut Pen, id: usize, size: (f64, f64)) -> String {
        let all = &self.tables[&id];
        let lines = |a: usize, b: usize| {
            let mut v: Vec<f64> = all.iter().flat_map(|s| [s.at[a], s.at[b]]).collect();
            v.sort_by(f64::total_cmp);
            v.dedup_by(|a, b| *a - *b < 1.5);
            v
        };
        let (xs, ys) = (lines(1, 3), lines(0, 2));
        if xs.len() < 2 || ys.len() < 2 || xs.len() * ys.len() > 200_000 {
            return String::new();
        }
        // 靠得最近的那条线。
        let near = |v: &[f64], x: f64| v.partition_point(|l| *l < x - 1.5).min(v.len() - 1);
        let scale = |v: &[f64], whole: f64| {
            let own = v[v.len() - 1] - v[0];
            if whole > 9.0 && own > 0.0 {
                whole / own
            } else {
                1.0
            }
        };
        let (kx, ky) = (scale(&xs, size.0), scale(&ys, size.1));
        let widths: Vec<f64> = xs.windows(2).map(|w| (w[1] - w[0]) * kx).collect();
        let (cols, many) = (xs.len() - 1, ys.len() - 1);
        let mut owner = vec![usize::MAX; cols * many];
        let boxes: Vec<[usize; 4]> = all
            .iter()
            .map(|s| {
                let [t, l, b, r] = s.at;
                let (l, t) = (near(&xs, l), near(&ys, t));
                [t, l, near(&ys, b).max(t + 1), near(&xs, r).max(l + 1)]
            })
            .collect();
        for (i, [t, l, b, r]) in boxes.iter().enumerate() {
            for y in *t..(*b).min(many) {
                for x in *l..(*r).min(cols) {
                    if owner[y * cols + x] == usize::MAX {
                        owner[y * cols + x] = i;
                    }
                }
            }
        }
        let zone = self
            .frames
            .iter()
            .find(|f| f.kind == 12 && f.table == Some(id))
            .and_then(|f| f.zone);
        let bodies = self.texts(book, pen, zone, all.len());
        let mut rows = Vec::new();
        for y in 0..many {
            let mut cells = Vec::new();
            let mut x = 0;
            while x < cols {
                let i = owner[y * cols + x];
                let span = owner[y * cols + x..(y + 1) * cols]
                    .iter()
                    .take_while(|o| **o == i)
                    .count();
                let mut cell = all.get(i).map(|s| s.own.clone()).unwrap_or_default();
                cell.cols = if i == usize::MAX { 1 } else { span };
                if let Some([t, _, b, _]) = boxes.get(i)
                    && b - t > 1
                {
                    cell.merge = if y == *t { 1 } else { 2 };
                }
                if cell.merge < 2 {
                    cell.body = bodies.get(i).cloned().unwrap_or_default();
                }
                x += cell.cols;
                cells.push(cell);
            }
            rows.push(Row {
                cells,
                tall: Some(((ys[y + 1] - ys[y]) * ky, false)),
                head: false,
            });
        }
        table(&widths, &rows, "", 0.0, [0.0; 2])
    }

    /// 各格里的文字。
    fn texts(&self, book: &mut Book, pen: &mut Pen, zone: Option<usize>, n: usize) -> Vec<String> {
        let Some((i, z)) = zone.and_then(|i| Some((i, self.zones.get(i)?))) else {
            return Vec::new();
        };
        let mut ends = self.cells.get(&i).cloned().unwrap_or_default();
        if ends.len() > n && ends[0] == z.from {
            ends.remove(0);
        }
        if ends.is_empty() {
            ends.push(z.to);
        }
        let mut from = z.from;
        ends.iter()
            .take(n)
            .map(|to| {
                let to = (*to).clamp(from, z.to);
                let own = self.body(book, pen, from, to);
                // 每一格后面有一个分隔的字。
                from = (to + 2).min(z.to);
                own
            })
            .collect()
    }
}

/// 制表位：编号除以 8 是第几个，余数是位置、种类还是前导符。
fn tabs(d: &[Item<'_>]) -> Vec<Tab> {
    let mut out: Vec<Tab> = Vec::new();
    let Some(all) = d.iter().find(|i| i.id == 0x28) else {
        return out;
    };
    for i in items(all.inner) {
        let n = usize::from(i.id >> 3);
        while out.len() <= n {
            out.push(Tab {
                at: 0.0,
                kind: "left",
                lead: "none",
            });
        }
        match i.id & 7 {
            0 => out[n].at = emu(i.value),
            1 => out[n].kind = ["left", "right", "center", "decimal"][i.value as usize & 3],
            2 => {
                out[n].lead = match char::from_u32(i.value & 0xFFFF) {
                    Some('.' | '\u{B7}') => "dot",
                    Some('-') => "hyphen",
                    Some('_' | '=') => "underscore",
                    _ => "none",
                };
            }
            _ => {}
        }
    }
    out.retain(|t| t.at > 0.0);
    out
}
