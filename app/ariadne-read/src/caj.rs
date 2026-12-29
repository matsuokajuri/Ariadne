//! 知网的 CAJ：里面是一份拆散了的 PDF，缺了目录、页树和对照表，把它们补上。
//!
//! 同一个扩展名还有几种完全不一样的（HN、C8、KDH、NH），是另外的图像格式，读不了，说明白。
//! 哪里放着什么，照 caj2pdf 弄清楚的来。

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;

use ariadne_lang::t;
use memchr::memmem;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

/// 目录从哪儿开始，一条多长。
const LIST: usize = 0x110;
const ENTRY: usize = 0x134;

/// 目录里的一条：名字、第几页（从 1 起）、第几级（从 1 起）。
pub type Heading = (String, usize, usize);

fn u4(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4)
        .map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize)
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let refuse = || Some(Err(crate::told(t!("暂不支持此种编码的 CAJ 文档"))));
    if b.starts_with(b"HN") || b.starts_with(b"\xC8") || b.starts_with(b"KDH") {
        return refuse();
    }
    let name = Path::new(source.path()).with_extension("pdf");
    let pdf = if b.starts_with(b"%PDF") {
        b.to_vec()
    } else if b.starts_with(b"CAJ\0") {
        match mend(b) {
            Some(p) => p,
            None => return Some(Err(crate::broken())),
        }
    } else {
        return b.starts_with(b"\0\0").then(refuse).flatten();
    };
    Some(crate::registry().open_as(Arc::new(Source::from_vec(name, pdf)), Format::Pdf))
}

fn headings(b: &[u8]) -> Vec<Heading> {
    let text = |d: &[u8]| {
        let d = d.split(|c| *c == 0).next().unwrap_or_default();
        encoding_rs::GB18030
            .decode_without_bom_handling(d)
            .0
            .trim()
            .to_owned()
    };
    (0..u4(b, LIST).min(10_000))
        .filter_map(|i| {
            let e = b.get(LIST + 4 + ENTRY * i..LIST + 4 + ENTRY * (i + 1))?;
            let title = text(&e[..256]);
            let page = text(&e[280..292]).parse().ok()?;
            (!title.is_empty()).then(|| (title, page, u4(e, 304).clamp(1, 20)))
        })
        .collect()
}

/// `N 0 obj` 从哪里开始：从 `obj` 往回找两个数。
fn number_before(b: &[u8], at: usize) -> Option<(usize, usize)> {
    let back = |mut i: usize, f: fn(&u8) -> bool| {
        while i > 0 && f(&b[i - 1]) {
            i -= 1;
        }
        i
    };
    let e = back(at, u8::is_ascii_whitespace);
    let s = back(e, u8::is_ascii_digit);
    let e2 = back(s, u8::is_ascii_whitespace);
    let s2 = back(e2, u8::is_ascii_digit);
    if s == e || s2 == e2 || e2 == s || e2 - s2 > 9 {
        return None;
    }
    let n = std::str::from_utf8(&b[s2..e2]).ok()?.parse().ok()?;
    Some((n, s2))
}

/// `key 12 0 R` 指着哪个。
fn pointed(d: &[u8], key: &[u8]) -> Option<usize> {
    let i = memmem::find(d, key)? + key.len();
    let rest = d[i..].trim_ascii_start();
    let n = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    let tail = rest[n..].trim_ascii_start();
    (n > 0 && tail.starts_with(b"0"))
        .then(|| std::str::from_utf8(&rest[..n]).ok()?.parse().ok())
        .flatten()
}

/// `key [1 0 R 2 0 R]` 里的一串。
fn array(d: &[u8], key: &[u8]) -> Vec<usize> {
    let Some(i) = memmem::find(d, key) else {
        return Vec::new();
    };
    let rest = &d[i + key.len()..];
    let end = rest.iter().position(|c| *c == b']').unwrap_or(rest.len());
    let words = rest[..end]
        .split(|c| !c.is_ascii_digit())
        .filter(|w| !w.is_empty());
    let all: Vec<usize> = words
        .filter_map(|w| std::str::from_utf8(w).ok()?.parse().ok())
        .collect();
    all.iter().copied().step_by(2).collect()
}

/// 对象说自己是哪一种：只看字典，不看后面的数据。
fn head(d: &[u8]) -> &[u8] {
    &d[..memmem::find(d, b"stream").unwrap_or(d.len())]
}

fn is(d: &[u8], kind: &[u8]) -> bool {
    let d = head(d);
    memmem::find_iter(d, b"/Type").any(|i| {
        let rest = d[i + 5..].trim_ascii_start();
        rest.starts_with(kind) && !rest.get(kind.len()).is_some_and(u8::is_ascii_alphanumeric)
    })
}

/// 拼成一份完整的 PDF。
fn mend(b: &[u8]) -> Option<Vec<u8>> {
    let from = u4(b, u4(b, 0x14));
    let body = b.get(from..).filter(|_| from > 0)?;
    // 一个个对象；重复的留头一个，次序照原来的。
    let mut objects: BTreeMap<usize, &[u8]> = BTreeMap::new();
    let mut order = Vec::new();
    let mut at = 0;
    for end in memmem::find_iter(body, b"endobj") {
        let Some(start) = memmem::find(&body[at..end], b"obj").map(|i| at + i) else {
            continue;
        };
        at = end + 6;
        let Some((n, s)) = number_before(body, start) else {
            continue;
        };
        objects.entry(n).or_insert_with(|| {
            order.push(n);
            &body[s..end + 6]
        });
    }
    if !objects.values().any(|d| is(d, b"/Page")) {
        return None;
    }
    let mut next = objects.keys().last()? + 1;
    let mut made: BTreeMap<usize, String> = BTreeMap::new();
    // 页的上级：有的在，有的丢了。丢了的照谁说它是上级来补。
    let mut kids: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut loose = Vec::new();
    for n in order.iter().copied() {
        let d = objects[&n];
        if !(is(d, b"/Page") || is(d, b"/Pages")) {
            continue;
        }
        match pointed(head(d), b"/Parent") {
            Some(p) => {
                if !objects.contains_key(&p) {
                    kids.entry(p).or_default().push(n);
                }
            }
            None => loose.push(n),
        }
    }
    let count = |n: usize| -> usize {
        let d = objects.get(&n).copied().unwrap_or_default();
        if !is(d, b"/Pages") {
            return 1;
        }
        memmem::find(head(d), b"/Count")
            .and_then(|i| {
                let rest = head(d)[i + 6..].trim_ascii_start();
                let n = rest.iter().take_while(|c| c.is_ascii_digit()).count();
                std::str::from_utf8(&rest[..n]).ok()?.parse().ok()
            })
            .unwrap_or(1)
    };
    let list = |v: &[usize]| {
        v.iter()
            .map(|n| format!("{n} 0 R"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let root = next;
    next += 1;
    // 最上面一层，照各自第一页在文件里的先后。
    let place = |n: &usize| order.iter().position(|o| o == n);
    let mut tops = loose;
    tops.extend(kids.keys());
    tops.sort_by_key(|n| {
        kids.get(n)
            .and_then(|k| k.first())
            .or(Some(n))
            .and_then(place)
    });
    let mut total = 0;
    for n in &tops {
        total += kids
            .get(n)
            .map_or_else(|| count(*n), |k| k.iter().map(|n| count(*n)).sum());
    }
    for (p, k) in &kids {
        let c: usize = k.iter().map(|n| count(*n)).sum();
        made.insert(
            *p,
            format!(
                "<</Type/Pages/Parent {root} 0 R/Kids[{}]/Count {c}>>",
                list(k)
            ),
        );
    }
    // 从上往下走一遍，得到真正的页序。
    let mut pages = Vec::new();
    let mut todo: Vec<(usize, usize)> = tops.iter().rev().map(|n| (*n, 0)).collect();
    while let Some((n, deep)) = todo.pop() {
        let below = match objects.get(&n) {
            Some(d) if is(d, b"/Pages") => array(head(d), b"/Kids"),
            Some(_) => {
                pages.push(n);
                continue;
            }
            None => kids.get(&n).cloned().unwrap_or_default(),
        };
        if deep < 50 && pages.len() < 1_000_000 {
            todo.extend(below.into_iter().rev().map(|n| (n, deep + 1)));
        }
    }
    made.insert(
        root,
        format!("<</Type/Pages/Kids[{}]/Count {total}>>", list(&tops)),
    );
    let outline = outlines(&headings(b), &pages, &mut next, &mut made);
    let catalog = next;
    let mut c = format!("<</Type/Catalog/Pages {root} 0 R");
    if let Some(o) = outline {
        let _ = write!(c, "/Outlines {o} 0 R");
    }
    made.insert(catalog, c + ">>");
    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut places: BTreeMap<usize, usize> = BTreeMap::new();
    for n in order {
        places.insert(n, out.len());
        out.extend_from_slice(objects[&n]);
        out.push(b'\n');
    }
    for (n, d) in &made {
        places.insert(*n, out.len());
        out.extend(format!("{n} 0 obj\n{d}\nendobj\n").bytes());
    }
    let start = out.len();
    let mut t = String::from("xref\n0 1\n0000000000 65535 f \n");
    for (n, at) in &places {
        let _ = write!(t, "{n} 1\n{at:010} 00000 n \n");
    }
    let _ = write!(
        t,
        "trailer\n<</Size {}/Root {catalog} 0 R>>\nstartxref\n{start}\n%%EOF\n",
        catalog + 1
    );
    out.extend(t.bytes());
    Some(out)
}

/// 目录写成 PDF 的书签，返回最上面那个对象的编号。
fn outlines(
    list: &[Heading],
    pages: &[usize],
    next: &mut usize,
    made: &mut BTreeMap<usize, String>,
) -> Option<usize> {
    if list.is_empty() {
        return None;
    }
    let root = *next;
    let ids: Vec<usize> = (0..list.len()).map(|i| root + 1 + i).collect();
    *next += 1 + list.len();
    // 每一条的上级：往前找头一个级别更高的。
    let ups: Vec<Option<usize>> = (0..list.len())
        .map(|i| (0..i).rev().find(|j| list[*j].2 < list[i].2))
        .collect();
    let kids =
        |up: Option<usize>| -> Vec<usize> { (0..list.len()).filter(|i| ups[*i] == up).collect() };
    let ends = |k: &[usize]| match (k.first(), k.last()) {
        (Some(a), Some(b)) => format!(
            "/First {} 0 R/Last {} 0 R/Count {}",
            ids[*a],
            ids[*b],
            k.len()
        ),
        _ => String::new(),
    };
    made.insert(root, format!("<</Type/Outlines{}>>", ends(&kids(None))));
    let mut by: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
    for (i, u) in ups.iter().enumerate() {
        by.entry(*u).or_default().push(i);
    }
    for same in by.values() {
        for (k, i) in same.iter().enumerate() {
            let (title, page, _) = &list[*i];
            let mut d = String::from("<</Title<FEFF");
            for u in title.encode_utf16() {
                let _ = write!(d, "{u:04X}");
            }
            let _ = write!(d, ">/Parent {} 0 R", ups[*i].map_or(root, |u| ids[u]));
            if let Some(p) = page.checked_sub(1).and_then(|p| pages.get(p)) {
                let _ = write!(d, "/Dest[{p} 0 R/Fit]");
            }
            if k > 0 {
                let _ = write!(d, "/Prev {} 0 R", ids[same[k - 1]]);
            }
            if let Some(n) = same.get(k + 1) {
                let _ = write!(d, "/Next {} 0 R", ids[*n]);
            }
            let below = by.get(&Some(*i)).map_or(&[][..], Vec::as_slice);
            d += &ends(below);
            made.insert(ids[*i], d + ">>");
        }
    }
    Some(root)
}

#[cfg(test)]
mod tests;
