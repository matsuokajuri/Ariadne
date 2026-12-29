//! 图标库（.icl）和程序里的图标：资源表里一组组图标，每一组有几种大小。排成一张张的表。
//!
//! 只读资源表，不运行，也不看别的部分。

use std::fmt::Write;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::office::draw::picture_url;
use crate::office::xml::escape;
use crate::web;

const GROUP: u32 = 14;
const ICON: u32 = 3;
/// 一个文件最多列这么多组。
const MOST: usize = 2000;

const STYLE: &str = "@page{size:210mm 297mm;margin:12mm}body{margin:0;font:11px/1.35 'Segoe UI',sans-serif;\
color:#333}main{display:flex;flex-wrap:wrap}figure{box-sizing:border-box;width:31mm;height:36mm;margin:0;\
padding:2mm 1mm;text-align:center;break-inside:avoid;overflow:hidden}figure div{height:22mm;display:flex;\
align-items:center;justify-content:center}img{max-width:20mm;max-height:20mm}b{font-weight:600;display:block;\
overflow:hidden;text-overflow:ellipsis;white-space:nowrap}";

fn u2(b: &[u8], at: usize) -> Option<usize> {
    let v = b.get(at..at + 2)?;
    Some(usize::from(u16::from_le_bytes([v[0], v[1]])))
}

fn u4(b: &[u8], at: usize) -> Option<usize> {
    let v = b.get(at..at + 4)?;
    Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize)
}

/// 资源叫什么：编号或者名字。
#[derive(Clone, Debug, PartialEq)]
enum Name {
    Number(u32),
    Text(String),
}

/// 资源表里的一样：哪一类、叫什么、内容。
struct Item<'a> {
    kind: u32,
    name: Name,
    data: &'a [u8],
}

/// 一组图标：名字和里面每一种大小，都是单独能打开的 .ico。
struct Group {
    name: Name,
    sizes: Vec<(u32, u32, Vec<u8>)>,
}

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"MZ")
        && u4(b, 0x3C)
            .is_some_and(|at| matches!(b.get(at..at + 2), Some(b"PE" | b"NE")) && at < b.len())
}

/// Windows 95 以后的：资源在单独的一节里，三层目录：类、名字、语言。
fn portable(b: &[u8], pe: usize) -> Option<Vec<Item<'_>>> {
    let (count, size) = (u2(b, pe + 6)?, u2(b, pe + 20)?);
    let head = pe + 24;
    let table = match u2(b, head)? {
        0x10B => head + 96,
        0x20B => head + 112,
        _ => return None,
    };
    let root = u4(b, table + 16)?;
    let sections = head + size;
    let place = |v: usize| {
        (0..count).find_map(|i| {
            let s = sections + 40 * i;
            let (virt, from) = (u4(b, s + 12)?, u4(b, s + 20)?);
            let long = u4(b, s + 8)?.max(u4(b, s + 16)?);
            (virt..virt + long).contains(&v).then(|| v - virt + from)
        })
    };
    let base = place(root)?;
    let list = |at: usize| {
        let n = u2(b, at + 12).unwrap_or(0) + u2(b, at + 14).unwrap_or(0);
        (0..n).map_while(move |i| {
            let e = at + 16 + 8 * i;
            Some((u4(b, e)?, u4(b, e + 4)?))
        })
    };
    let name = |v: usize| {
        if v >> 31 == 0 {
            return Some(Name::Number(v as u32));
        }
        let at = base + (v & 0x7FFF_FFFF);
        let n = u2(b, at)?;
        let text = b.get(at + 2..at + 2 + 2 * n)?;
        let units: Vec<u16> = text
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        Some(Name::Text(String::from_utf16_lossy(&units)))
    };
    let mut out = Vec::new();
    for (kind, sub) in list(base) {
        if !matches!(kind as u32, GROUP | ICON) || sub >> 31 == 0 {
            continue;
        }
        for (own, sub) in list(base + (sub & 0x7FFF_FFFF)) {
            let Some(name) = name(own) else { continue };
            // 有几种语言的，取第一种。
            let leaf = if sub >> 31 == 1 {
                list(base + (sub & 0x7FFF_FFFF)).next().map(|l| l.1)
            } else {
                Some(sub)
            };
            let data = leaf.filter(|l| l >> 31 == 0).and_then(|l| {
                let from = place(u4(b, base + l)?)?;
                b.get(from..from.checked_add(u4(b, base + l + 4)?)?)
            });
            if let Some(data) = data {
                out.push(Item {
                    kind: kind as u32,
                    name,
                    data,
                });
            }
        }
    }
    Some(out)
}

/// 16 位的：老的图标库都是。
fn segmented(b: &[u8], ne: usize) -> Option<Vec<Item<'_>>> {
    let table = ne + u2(b, ne + 0x24)?;
    let shift = u2(b, table)? as u32;
    let name = |v: usize| {
        if v & 0x8000 != 0 {
            return Name::Number((v & 0x7FFF) as u32);
        }
        let n = b.get(table + v).map_or(0, |n| usize::from(*n));
        let text = b.get(table + v + 1..table + v + 1 + n).unwrap_or_default();
        Name::Text(specular_subs::charset::name(text))
    };
    let mut out = Vec::new();
    let mut at = table + 2;
    while let Some(kind) = u2(b, at).filter(|k| *k != 0) {
        let n = u2(b, at + 2)?;
        for i in 0..n {
            let e = at + 8 + 12 * i;
            let from = u2(b, e)? << shift.min(16);
            let long = u2(b, e + 2)? << shift.min(16);
            let data = b.get(from..(from + long).min(b.len())).unwrap_or_default();
            if kind & 0x8000 != 0 {
                out.push(Item {
                    kind: (kind & 0x7FFF) as u32,
                    name: name(u2(b, e + 6)?),
                    data,
                });
            }
        }
        at += 8 + 12 * n;
    }
    Some(out)
}

fn groups(b: &[u8]) -> Option<Vec<Group>> {
    let at = u4(b, 0x3C)?;
    let items = match b.get(at..at + 2)? {
        b"PE" => portable(b, at)?,
        _ => segmented(b, at)?,
    };
    let icon = |id: u32| {
        let own = |i: &&Item| i.kind == ICON && i.name == Name::Number(id);
        items.iter().find(own).map(|i| i.data)
    };
    let mut out = Vec::new();
    for g in items.iter().filter(|i| i.kind == GROUP).take(MOST) {
        let mut sizes = Vec::new();
        for i in 0..u2(g.data, 4).unwrap_or(0).min(64) {
            let Some(e) = g.data.get(6 + 14 * i..20 + 14 * i) else {
                break;
            };
            let Some(data) = icon(u32::from(u16::from_le_bytes([e[12], e[13]]))) else {
                continue;
            };
            // 每一种单独写成一个 .ico。
            let mut one = vec![0, 0, 1, 0, 1, 0];
            one.extend(&e[..8]);
            one.extend((data.len() as u32).to_le_bytes());
            one.extend(22u32.to_le_bytes());
            one.extend(data);
            let side = |v: u8| if v == 0 { 256 } else { u32::from(v) };
            let deep = u32::from(u16::from_le_bytes([e[6], e[7]]));
            sizes.push((side(e[0]), deep, one));
        }
        // 大的在前，同样大的颜色多的在前。
        sizes.sort_by_key(|s| std::cmp::Reverse((s.0, s.1)));
        if !sizes.is_empty() {
            out.push(Group {
                name: g.name.clone(),
                sizes,
            });
        }
    }
    Some(out)
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if !sniff(b) {
        return None;
    }
    Some(match groups(b) {
        Some(all) if !all.is_empty() => show(source, &all),
        _ => Err(crate::told(t!("文件不包含图标"))),
    })
}

fn sheet(all: &[Group]) -> (String, usize) {
    let mut o = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>{STYLE}</style>\
         <script>function lay(){{return {{}}}}</script></head><body><main>"
    );
    let mut lost = 0;
    for g in all {
        let picture = g.sizes.iter().find_map(|s| picture_url(&s.2));
        lost += usize::from(picture.is_none());
        let name = match &g.name {
            Name::Number(n) => n.to_string(),
            Name::Text(t) => t.clone(),
        };
        let mut sizes: Vec<u32> = g.sizes.iter().map(|s| s.0).collect();
        sizes.dedup();
        let sizes: Vec<String> = sizes.iter().map(u32::to_string).collect();
        let picture = picture.map_or_else(String::new, |p| {
            format!("<img src=\"{p}\" alt=\"{}\">", escape(&name))
        });
        let _ = write!(
            o,
            "<figure><div>{picture}</div><b>{}</b>{}</figure>",
            escape(&name),
            sizes.join(" ")
        );
    }
    o.push_str("</main></body></html>");
    (o, lost)
}

fn show(source: &Arc<Source>, all: &[Group]) -> Result<Arc<dyn Session>> {
    let setter = web::typesetter()
        .ok_or_else(|| crate::told(t!("排版需要 Microsoft Edge，但未在此计算机上找到")))?;
    let (html, lost) = sheet(all);
    let (pdf, _) = setter.typeset(&html, web::tagged())?;
    let name = source.path().with_extension("pdf");
    let pdf = Arc::new(Source::from_vec(name, pdf));
    web::printed(source, web::tagged());
    let inner = crate::registry().open_as(pdf, Format::Pdf)?;
    let mut told = Vec::new();
    if lost > 0 {
        told.push(tf!("{n} 张图片未显示", n = lost));
    }
    Ok(crate::office::covered(source, inner, Vec::new(), told))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 两组图标的 16 位图标库：一组有名字、两种大小，一组只有编号。
    fn library() -> Vec<u8> {
        let icon = |side: u32, c: [u8; 4]| {
            let mut b = Vec::new();
            for v in [40, side, side * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
                b.extend(v.to_le_bytes());
            }
            b.extend(c.repeat((side * side) as usize));
            b.extend(vec![0; (side.div_ceil(32) * 4 * side) as usize]);
            b
        };
        let group = |all: &[(u8, u16)]| {
            let mut b = vec![0, 0, 1, 0, all.len() as u8, 0];
            for (side, id) in all {
                b.extend([*side, *side, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0]);
                b.extend(id.to_le_bytes());
            }
            b
        };
        let data = [
            icon(16, [0, 0, 255, 255]),
            icon(48, [0, 0, 255, 255]),
            icon(32, [255, 0, 0, 255]),
            group(&[(16, 1), (48, 2)]),
            group(&[(32, 3)]),
        ];
        let mut b = vec![0; 0x40];
        b[..2].copy_from_slice(b"MZ");
        b[0x3C] = 0x40;
        b.extend(b"NE");
        b.resize(0x80, 0);
        b[0x40 + 0x24] = 0x40;
        // 资源表：每样东西从 16 的倍数开始。
        let mut table = 4u16.to_le_bytes().to_vec();
        let mut from = 0x200;
        let mut body = Vec::new();
        let mut put = |table: &mut Vec<u8>, d: &[u8], id: u16| {
            for v in [from >> 4, d.len().div_ceil(16), 0] {
                table.extend((v as u16).to_le_bytes());
            }
            table.extend(id.to_le_bytes());
            table.extend([0; 4]);
            body.extend(d);
            body.resize(body.len().next_multiple_of(16), 0);
            from = 0x200 + body.len();
        };
        table.extend([0x03, 0x80, 3, 0, 0, 0, 0, 0]);
        for (i, d) in data[..3].iter().enumerate() {
            put(&mut table, d, 0x8001 + i as u16);
        }
        table.extend([0x0E, 0x80, 2, 0, 0, 0, 0, 0]);
        // 名字放在表的后面。
        let name = 2 + 8 + 36 + 8 + 24 + 2;
        put(&mut table, &data[3], name);
        put(&mut table, &data[4], 0x8007);
        table.extend([0, 0]);
        table.extend(b"\x06FOLDER\0");
        b.extend(table);
        b.resize(0x200, 0);
        b.extend(body);
        b
    }

    #[test]
    fn icons_of_an_old_library() {
        let b = library();
        let all = groups(&b).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, Name::Text("FOLDER".into()));
        let sizes: Vec<u32> = all[0].sizes.iter().map(|s| s.0).collect();
        assert_eq!((sizes, &all[1].name), (vec![48, 16], &Name::Number(7)));
        let p = crate::pixels::decode_rgba("a.ico", &all[0].sizes[0].2).unwrap();
        assert_eq!((p.w, &p.data[..4]), (48, &[255, 0, 0, 255][..]));
        assert_eq!(sheet(&all).1, 0);
    }

    /// Windows 自己的程序，资源表是新的写法。
    #[test]
    #[cfg(windows)]
    fn icons_of_a_program() {
        let root = std::env::var("SystemRoot").unwrap();
        let b = std::fs::read(format!("{root}\\regedit.exe")).unwrap();
        let all = groups(&b).unwrap();
        assert!(all.iter().any(|g| g.sizes[0].0 == 256));
        if web::typesetter().is_none() {
            return;
        }
        let s = Arc::new(Source::from_vec("a.exe", b));
        let s = crate::open(s).unwrap();
        let seen = s.page_text(&specular_core::CancelToken::new());
        let seen: String = seen.unwrap().unwrap().chars.iter().collect();
        assert!(seen.contains("256"), "{seen}");
    }
}
