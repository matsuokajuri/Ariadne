//! 笔刷。

use std::collections::HashMap;
use std::ops::Range;

use specular_drawpage::Image;
use specular_psd::{Value as Set, descriptor};

use super::{Own, SHARP, Take, Tile, named};
use crate::office::xml::Package;
use crate::pixels::{Rgba, shrink};
use crate::plist::{self, Value};

/// 一个笔尖在文件的哪里。
#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    size: [usize; 2],
    /// 每点两个字节，不是一个。
    deep: bool,
    packed: bool,
    at: Range<usize>,
}

/// 每边最多这么多点。
const MOST: usize = 1 << 15;

impl Tip {
    /// `left` 是文件剩下的部分，从笔尖的范围写起。
    fn read(b: &[u8], left: &[u8]) -> Option<Tip> {
        let mut t = Take(left);
        let [top, l, bottom, r] = [t.long()?, t.long()?, t.long()?, t.long()?];
        let side =
            |a: u32, b: u32| usize::try_from(b.cast_signed().checked_sub(a.cast_signed())?).ok();
        let size = [side(l, r)?, side(top, bottom)?];
        let depth = t.short()?;
        let packed = t.bytes(1)?[0] == 1;
        if size.iter().any(|s| *s == 0 || *s > MOST) || !matches!(depth, 8 | 16) {
            return None;
        }
        let from = b.len() - t.0.len();
        Some(Tip {
            size,
            deep: depth == 16,
            packed,
            at: from..b.len(),
        })
    }

    /// 每点有多浓。
    fn grey(&self, b: &[u8]) -> Option<Vec<u8>> {
        let [w, h] = self.size;
        let row = w * if self.deep { 2 } else { 1 };
        let b = b.get(self.at.clone())?;
        let mut all = Vec::new();
        if self.packed {
            let (counts, mut rest) = b.split_at_checked(h * 2)?;
            for n in counts.as_chunks::<2>().0 {
                let own;
                (own, rest) = rest.split_at_checked(usize::from(u16::from_be_bytes(*n)))?;
                let end = all.len() + row;
                unpack(own, end, &mut all);
                all.resize(end, 0);
            }
        } else {
            all.extend(b.get(..row * h)?);
        }
        if self.deep {
            all = all.as_chunks::<2>().0.iter().map(|c| c[0]).collect();
        }
        Some(all)
    }

    pub fn image(&self, b: &[u8]) -> Option<Image> {
        let [w, h] = self.size.map(|s| s as u32);
        let own = Rgba {
            w,
            h,
            data: self
                .grey(b)?
                .into_iter()
                .flat_map(|v| [20, 20, 22, v])
                .collect(),
        };
        let k = w.max(h).div_ceil(SHARP) as usize;
        let own = if k > 1 { shrink(&own, k) } else { own };
        Image::from_rgba(own.w, own.h, own.data)
    }
}

/// PackBits，写到 `end` 为止。
fn unpack(mut b: &[u8], end: usize, out: &mut Vec<u8>) {
    while let [n, rest @ ..] = b {
        if out.len() >= end {
            break;
        }
        let n = n.cast_signed();
        if n >= 0 {
            let n = (n as usize + 1).min(rest.len());
            out.extend(&rest[..n]);
            b = &rest[n..];
        } else if n > -128
            && let [v, rest @ ..] = rest
        {
            out.extend(std::iter::repeat_n(*v, 1 + usize::from(n.unsigned_abs())));
            b = rest;
        } else {
            b = rest;
        }
    }
    out.truncate(end);
}

pub fn is_adobe(b: &[u8]) -> bool {
    matches!(b, [0, 1 | 2, ..])
        || (matches!(b, [0, 6..=10, 0, 1 | 2, ..]) && b.get(4..8) == Some(b"8BIM"))
}

pub fn adobe(b: &[u8]) -> Option<Vec<Tile>> {
    let mut t = Take(b);
    let version = t.short()?;
    if version < 6 {
        return old(b, version);
    }
    let long = t.short()? == 2;
    // 一节一节：笔尖、花纹、设置。
    let mut tips = Vec::new();
    let mut set = None;
    while t.bytes(4)? == b"8BIM" {
        let kind = t.bytes(4)?;
        let size = t.size()?;
        let from = b.len() - t.0.len();
        let Some(own) = t.bytes(size) else { break };
        match kind {
            b"samp" => tips = samples(b, from..from + size, long),
            b"desc" => set = own.get(4..).and_then(descriptor),
            _ => {}
        }
        let odd = (4 - size % 4) % 4;
        if !t.0.starts_with(b"8BIM") && t.0.get(odd..odd + 4) == Some(b"8BIM") {
            t.bytes(odd);
        }
        if t.0.len() < 12 {
            break;
        }
    }
    let mut out = Vec::new();
    let mut known: HashMap<&str, &Tip> = tips.iter().map(|(k, t)| (&**k, t)).collect();
    let set = set.map(|s| s.0).unwrap_or_default();
    for one in set.list(b"Brsh") {
        let Set::Obj(one) = one else { continue };
        let name = named(one.text(b"Nm  ").unwrap_or_default());
        let Some(own) = one.obj(b"Brsh") else {
            continue;
        };
        let wide = own.num(b"Dmtr").unwrap_or(0.0);
        let tip = own.text(b"sampledData").and_then(|k| known.get(k));
        let own = match tip {
            Some(t) => Own::Tip((*t).clone()),
            None => Own::Round([
                own.num(b"Hrdn").unwrap_or(100.0) / 100.0,
                own.num(b"Rndn").unwrap_or(100.0) / 100.0,
                own.num(b"Angl").unwrap_or(0.0),
            ]),
        };
        out.push(Tile {
            name,
            note: format!("{} px", wide.round()),
            own,
        });
    }
    // 设置里没有提到的笔尖，也摆出来。
    for own in set.list(b"Brsh") {
        if let Set::Obj(o) = own
            && let Some(k) = o.obj(b"Brsh").and_then(|o| o.text(b"sampledData"))
        {
            known.remove(k);
        }
    }
    for (key, t) in &tips {
        if known.contains_key(&**key) {
            out.push(plain(out.len(), t.clone()));
        }
    }
    Some(out)
}

/// 没有名字的，按次序编号。
fn plain(n: usize, t: Tip) -> Tile {
    Tile {
        name: (n + 1).to_string(),
        note: format!("{} × {} px", t.size[0], t.size[1]),
        own: Own::Tip(t),
    }
}

/// 笔尖，和它们的编号。
fn samples(b: &[u8], r: Range<usize>, long: bool) -> Vec<(String, Tip)> {
    let mut out = Vec::new();
    let mut at = r.start;
    let mut one = |at: &mut usize| {
        let size = Take(b.get(*at..r.end)?).size()?;
        let from = *at + 4;
        *at = from + size.next_multiple_of(4);
        let own = b.get(from..(from + size).min(r.end))?;
        // 前面是编号，后面有一截用处不明的。
        let n = usize::from(*own.first()?);
        let key = String::from_utf8_lossy(own.get(1..=n)?).into_owned();
        let left = own.get(n + 1 + if long { 264 } else { 10 }..)?;
        let t = Tip::read(&b[..from + own.len()], left)?;
        out.push((key.trim_matches('\0').to_owned(), t));
        Some(())
    };
    while at + 4 < r.end {
        let before = at;
        one(&mut at);
        if at <= before {
            break;
        }
    }
    out
}

/// 第一、二版：一个接一个。
fn old(b: &[u8], version: u16) -> Option<Vec<Tile>> {
    let mut t = Take(b.get(2..)?);
    let count = t.short()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let Some(kind) = t.short() else { break };
        let Some(size) = t.size() else { break };
        let from = b.len() - t.0.len();
        let Some(own) = t.bytes(size) else { break };
        let mut o = Take(own);
        let mut one = || -> Option<Tile> {
            o.bytes(4)?;
            if kind == 1 {
                let _gap = o.short()?;
                let [wide, flat, angle, hard] = [o.short()?, o.short()?, o.short()?, o.short()?];
                let own = [
                    f64::from(hard) / 100.0,
                    f64::from(flat) / 100.0,
                    f64::from(angle.cast_signed()),
                ];
                return Some(Tile {
                    name: (out.len() + 1).to_string(),
                    note: format!("{wide} px"),
                    own: Own::Round(own),
                });
            }
            o.bytes(2)?;
            let name = if version == 2 {
                o.text()?
            } else {
                String::new()
            };
            // 抹平锯齿的开关、旧写法的范围。
            o.bytes(9)?;
            let mut own = plain(out.len(), Tip::read(&b[..from + size], o.0)?);
            if !name.is_empty() {
                own.name = named(&name);
            }
            Some(own)
        };
        out.extend(one());
    }
    Some(out)
}

/// Krita 的资源包：每个预设是一张带设置的 PNG。
pub fn krita(b: &[u8]) -> Option<Vec<Tile>> {
    let pack = Package::open(b.to_vec())?;
    if pack.read("mimetype")? != b"application/x-krita-resourcebundle" {
        return None;
    }
    let mut names: Vec<&str> = pack.names().collect();
    names.sort_unstable_by_key(|n| (!n.starts_with("paintoppresets"), *n));
    let own = names.iter().filter_map(|n| {
        let (_, ext) = n.rsplit_once('.')?;
        let folder = n.split('/').next()?;
        let fits = matches!(folder, "paintoppresets" | "brushes" | "patterns");
        if !fits || !matches!(ext, "kpp" | "png" | "jpg" | "gbr" | "pat" | "svg") {
            return None;
        }
        let (stem, _) = pack.real(n)?.rsplit('/').next()?.rsplit_once('.')?;
        Some(Tile {
            name: stem.replace('_', " "),
            note: String::new(),
            own: Own::Picture(pack.read(n)?, None),
        })
    });
    Some(own.collect())
}

/// Procreate：每支笔一个文件夹，里面有一张示意图和归档成属性表的设置。
pub fn procreate(b: &[u8]) -> Option<Vec<Tile>> {
    let pack = Package::open(b.to_vec())?;
    // 名字都换成了小写。
    const PICTURE: &str = "quicklook/thumbnail.png";
    let mut own: Vec<String> = pack
        .names()
        .filter_map(|n| n.strip_suffix(PICTURE))
        .map(str::to_owned)
        .collect();
    // 一组笔的次序写在外面。
    let order = pack.read("brushset.plist").and_then(|b| plist::read(&b));
    let order: Vec<&str> = order
        .as_ref()
        .and_then(|o| o.get("brushes"))
        .map(|o| o.list().iter().filter_map(Value::text).collect())
        .unwrap_or_default();
    own.sort_by_key(|n| {
        let at = {
            let own = n.trim_end_matches('/');
            order.iter().position(|o| o.to_lowercase() == own)
        };
        (at.unwrap_or(usize::MAX), n.clone())
    });
    let own = own.iter().filter_map(|n| {
        let picture = pack.read(&format!("{n}{PICTURE}"))?;
        let set = pack.read(&format!("{n}Brush.archive"));
        let name = set.and_then(|b| title(&plist::read(&b)?));
        Some(Tile {
            name: name.unwrap_or_default(),
            note: String::new(),
            // 示意图是白的，衬在黑底上才看得见。
            own: Own::Picture(picture, Some([32, 33, 37, 255])),
        })
    });
    Some(own.collect())
}

/// 归档里最外面那一样东西的名字。
fn title(v: &Value) -> Option<String> {
    let all = v.get("$objects")?.list();
    let at = |v: &Value| match v {
        Value::Uid(n) => all.get(usize::try_from(*n).ok()?),
        _ => None,
    };
    let root = v.get("$top").and_then(|t| at(t.get("root")?));
    let name = root.or(all.get(1))?.get("name")?;
    Some(at(name).unwrap_or(name).text()?.to_owned())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn runs_unpack() {
        let mut out = Vec::new();
        unpack(&[2, 1, 2, 3, 0xFE, 9, 0x80, 0, 7], 7, &mut out);
        assert_eq!(out, [1, 2, 3, 9, 9, 9, 7]);
        unpack(&[0x81, 5], 10, &mut out);
        assert_eq!(out.len(), 10);
    }
}
