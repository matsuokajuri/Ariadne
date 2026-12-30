//! 苹果系统的属性列表（plist）：二进制的和 XML 的读成一样的东西。

use std::fmt::Write;

use base64::Engine;

use crate::office::xml::{El, escape, parse};

/// 套得再深就不往下读了。
const DEEPEST: usize = 100;
/// 最多读出几样东西；同一样东西可以被引用很多次，不设限会越读越多。
const MOST: usize = 2_000_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i128),
    Real(f64),
    /// 从 2001 年起的秒数；XML 里的照原文放在 `Text` 里。
    Date(f64),
    Data(Vec<u8>),
    Text(String),
    /// 存成归档的，用号码互相指。
    Uid(u64),
    List(Vec<Value>),
    Dict(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Dict(all) => all.iter().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn data(&self) -> Option<&[u8]> {
        match self {
            Value::Data(b) => Some(b),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Value] {
        match self {
            Value::List(all) => all,
            _ => &[],
        }
    }
}

pub fn is_binary(b: &[u8]) -> bool {
    b.starts_with(b"bplist0")
}

pub fn read(b: &[u8]) -> Option<Value> {
    if is_binary(b) {
        return Binary::new(b)?.value();
    }
    let (text, _, _) = encoding_rs::UTF_8.decode(b);
    let root = parse(&text)?;
    let own = if root.is("plist") {
        root.kids.first().cloned()?
    } else {
        root
    };
    written(&own, 0)
}

fn written(e: &El, deep: usize) -> Option<Value> {
    if deep > DEEPEST {
        return None;
    }
    Some(match &*e.name {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "integer" => Value::Int(e.text.trim().parse().ok()?),
        "real" => Value::Real(e.text.trim().parse().ok()?),
        "string" | "date" | "key" => Value::Text(e.text.clone()),
        "data" => {
            let own: Vec<u8> = e
                .text
                .bytes()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            Value::Data(base64::engine::general_purpose::STANDARD.decode(own).ok()?)
        }
        "array" => Value::List(e.kids.iter().filter_map(|k| written(k, deep + 1)).collect()),
        "dict" => {
            let mut all = Vec::new();
            for two in e.kids.chunks_exact(2) {
                if let Some(v) = written(&two[1], deep + 1) {
                    all.push((two[0].text.clone(), v));
                }
            }
            Value::Dict(all)
        }
        _ => return None,
    })
}

struct Binary<'a> {
    b: &'a [u8],
    /// 号码占几个字节。
    wide: usize,
    /// 每样东西从哪儿起。
    at: Vec<usize>,
    top: usize,
    left: usize,
    /// 还能抄出多少字节。
    bytes: usize,
}

// ───────────── 早先的写法 ─────────────

/// NeXT 时代的写法：`{ 名字 = 值; }`、`( 一, 二 )`、`<十六进制>`，别的都是文字。
pub fn old(text: &str) -> Option<Value> {
    let mut left = MOST * 20;
    let mut at = text.trim_start_matches('\u{feff}');
    old_value(&mut at, 0, &mut left)
}

fn old_gap(at: &mut &str) {
    loop {
        *at = at.trim_start();
        if let Some(r) = at.strip_prefix("//") {
            *at = r.split_once('\n').map_or("", |r| r.1);
        } else if let Some(r) = at.strip_prefix("/*") {
            *at = r.split_once("*/").map_or("", |r| r.1);
        } else {
            return;
        }
    }
}

fn old_value(at: &mut &str, deep: usize, left: &mut usize) -> Option<Value> {
    old_gap(at);
    if deep > DEEPEST || *left == 0 {
        return None;
    }
    *left -= 1;
    let next = |at: &mut &str, c: char| {
        old_gap(at);
        let rest = at.strip_prefix(c);
        *at = rest.unwrap_or(at);
        rest.is_some()
    };
    match at.chars().next()? {
        '{' => {
            *at = &at[1..];
            let mut all = Vec::new();
            while !next(at, '}') {
                let Value::Text(k) = old_value(at, deep + 1, left)? else {
                    return None;
                };
                if !next(at, '=') {
                    return None;
                }
                all.push((k, old_value(at, deep + 1, left)?));
                next(at, ';');
            }
            Some(Value::Dict(all))
        }
        '(' => {
            *at = &at[1..];
            let mut all = Vec::new();
            while !next(at, ')') {
                all.push(old_value(at, deep + 1, left)?);
                next(at, ',');
            }
            Some(Value::List(all))
        }
        '<' => {
            let (own, rest) = at[1..].split_once('>')?;
            *at = rest;
            let own: Vec<u8> = own.bytes().filter(u8::is_ascii_hexdigit).collect();
            let pair = |p: &[u8; 2]| {
                let one = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
                one(p[0]) << 4 | one(p[1])
            };
            Some(Value::Data(
                own.as_chunks::<2>().0.iter().map(pair).collect(),
            ))
        }
        q @ ('"' | '\'') => {
            let mut out = String::new();
            let mut all = at.char_indices().skip(1);
            while let Some((i, c)) = all.next() {
                if c == q {
                    *at = &at[i + 1..];
                    return Some(Value::Text(out));
                }
                if c != '\\' {
                    out.push(c);
                    continue;
                }
                match all.next()?.1 {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'U' => {
                        let hex: String = all.by_ref().take(4).map(|c| c.1).collect();
                        let own = u32::from_str_radix(&hex, 16).ok();
                        out.push(own.and_then(char::from_u32).unwrap_or('\u{fffd}'));
                    }
                    c @ '0'..='7' => {
                        let more = all.by_ref().take(2).filter_map(|c| c.1.to_digit(8));
                        let own = more.fold(c.to_digit(8)?, |a, d| a * 8 + d);
                        out.push(char::from_u32(own).unwrap_or('\u{fffd}'));
                    }
                    c => out.push(c),
                }
            }
            None
        }
        _ => {
            let end = at.find(|c: char| {
                c.is_whitespace() || matches!(c, ';' | ',' | '=' | ')' | '}' | '(' | '{' | '"')
            });
            let (own, rest) = at.split_at(end.unwrap_or(at.len()));
            *at = rest;
            (!own.is_empty()).then(|| Value::Text(own.to_owned()))
        }
    }
}

fn number(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, c| n << 8 | u64::from(*c))
}

impl<'a> Binary<'a> {
    fn new(b: &'a [u8]) -> Option<Binary<'a>> {
        // 最后三十二个字节说明其余的在哪儿。
        let end = b.len().checked_sub(32)?;
        let own = &b[end..];
        let (step, wide) = (usize::from(own[6]), usize::from(own[7]));
        let long = |at: usize| usize::try_from(number(&own[at..at + 8])).ok();
        let (count, top, table) = (long(8)?, long(16)?, long(24)?);
        if !(1..=8).contains(&step) || !(1..=8).contains(&wide) || top >= count {
            return None;
        }
        let table = b.get(table..table.checked_add(count.checked_mul(step)?)?)?;
        let at = table.chunks_exact(step).map(|n| number(n) as usize);
        Some(Binary {
            b,
            wide,
            at: at.collect(),
            top,
            left: MOST,
            bytes: b.len().saturating_mul(4),
        })
    }

    fn value(mut self) -> Option<Value> {
        self.one(self.top, 0)
    }

    fn take(&mut self, at: usize, n: usize) -> Option<&'a [u8]> {
        self.bytes = self.bytes.checked_sub(n)?;
        self.b.get(at..at.checked_add(n)?)
    }

    fn one(&mut self, n: usize, deep: usize) -> Option<Value> {
        self.left = self.left.checked_sub(1)?;
        if deep > DEEPEST {
            return None;
        }
        let at = *self.at.get(n)?;
        let mark = *self.b.get(at)?;
        let (kind, low) = (mark >> 4, usize::from(mark & 15));
        let at = at + 1;
        // 数目写不下的，后面跟着一个整数。
        let (n, from) = if low == 15 && matches!(kind, 4..=6 | 10..=13) {
            let size = 1usize << (self.b.get(at)? & 15).min(4);
            let n = number(self.b.get(at + 1..at + 1 + size)?);
            (usize::try_from(n).ok()?, at + 1 + size)
        } else {
            (low, at)
        };
        Some(match kind {
            0 => match low {
                8 => Value::Bool(false),
                9 => Value::Bool(true),
                _ => Value::Null,
            },
            1 => {
                let own = self.take(at, 1 << low.min(4))?;
                let wide = own.iter().fold(0u128, |n, c| n << 8 | u128::from(*c));
                // 八个字节的有正负，更短的没有。
                Value::Int(match own.len() {
                    8 => i128::from(wide as u64 as i64),
                    _ => wide as i128,
                })
            }
            2 | 3 => {
                let own = self.take(at, 1 << low.min(4))?;
                let v = match own.len() {
                    4 => f64::from(f32::from_bits(number(own) as u32)),
                    8 => f64::from_bits(number(own)),
                    _ => return None,
                };
                if kind == 3 {
                    Value::Date(v)
                } else {
                    Value::Real(v)
                }
            }
            4 => Value::Data(self.take(from, n)?.to_vec()),
            5 | 7 => Value::Text(String::from_utf8_lossy(self.take(from, n)?).into_owned()),
            6 => {
                let own = self.take(from, n.checked_mul(2)?)?;
                let all: Vec<u16> = own
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                Value::Text(String::from_utf16_lossy(&all))
            }
            8 => Value::Uid(number(self.take(at, low.min(7) + 1)?)),
            10..=12 => {
                let ids = self.ids(from, n)?;
                let all = ids.into_iter().map(|i| self.one(i, deep + 1));
                Value::List(all.collect::<Option<_>>()?)
            }
            13 => {
                let keys = self.ids(from, n)?;
                let values = self.ids(from + n * self.wide, n)?;
                let mut all = Vec::with_capacity(n);
                for (k, v) in keys.into_iter().zip(values) {
                    let k = match self.one(k, deep + 1)? {
                        Value::Text(t) => t,
                        Value::Int(n) => n.to_string(),
                        _ => return None,
                    };
                    all.push((k, self.one(v, deep + 1)?));
                }
                Value::Dict(all)
            }
            _ => return None,
        })
    }

    fn ids(&mut self, at: usize, n: usize) -> Option<Vec<usize>> {
        let wide = self.wide;
        let own = self.b.get(at..at.checked_add(n.checked_mul(wide)?)?)?;
        Some(own.chunks_exact(wide).map(|c| number(c) as usize).collect())
    }
}

/// 写成 XML 的样子，给人看。
pub fn to_xml(v: &Value) -> String {
    let mut out =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n");
    put(v, 0, &mut out);
    out.push_str("</plist>\n");
    out
}

fn put(v: &Value, deep: usize, out: &mut String) {
    let gap = "\t".repeat(deep);
    let _ = match v {
        Value::Null => writeln!(out, "{gap}<null/>"),
        Value::Bool(b) => writeln!(out, "{gap}<{b}/>"),
        Value::Int(n) => writeln!(out, "{gap}<integer>{n}</integer>"),
        Value::Real(n) => writeln!(out, "{gap}<real>{n}</real>"),
        Value::Date(s) => writeln!(out, "{gap}<date>{}</date>", moment(*s)),
        Value::Text(t) => writeln!(out, "{gap}<string>{}</string>", escape(t)),
        Value::Uid(n) => writeln!(
            out,
            "{gap}<dict>\n{gap}\t<key>CF$UID</key>\n{gap}\t<integer>{n}</integer>\n{gap}</dict>"
        ),
        Value::Data(b) => {
            let own = base64::engine::general_purpose::STANDARD.encode(b);
            let _ = writeln!(out, "{gap}<data>");
            for l in own.as_bytes().chunks(76) {
                let _ = writeln!(out, "{gap}{}", String::from_utf8_lossy(l));
            }
            writeln!(out, "{gap}</data>")
        }
        Value::List(all) if all.is_empty() => writeln!(out, "{gap}<array/>"),
        Value::Dict(all) if all.is_empty() => writeln!(out, "{gap}<dict/>"),
        Value::List(all) => {
            let _ = writeln!(out, "{gap}<array>");
            for v in all {
                put(v, deep + 1, out);
            }
            writeln!(out, "{gap}</array>")
        }
        Value::Dict(all) => {
            let _ = writeln!(out, "{gap}<dict>");
            for (k, v) in all {
                let _ = writeln!(out, "{gap}\t<key>{}</key>", escape(k));
                put(v, deep + 1, out);
            }
            writeln!(out, "{gap}</dict>")
        }
    };
}

/// 从 2001 年起的秒数，写成年月日时分秒。
fn moment(s: f64) -> String {
    let all = s.floor().clamp(-6.3e10, 2.5e11) as i64 + 978_307_200;
    let (days, rest) = (all.div_euclid(86_400), all.rem_euclid(86_400));
    // 从三月算起，闰日排在一年的最后。
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 3 } else { mp - 9 },
    );
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (h, m, s) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z")
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 写成二进制的样子。
    pub fn binary(v: &Value) -> Vec<u8> {
        fn add(v: &Value, all: &mut Vec<Vec<u8>>) -> u16 {
            let n = all.len();
            all.push(Vec::new());
            let head = |kind: u8, n: usize| match n {
                0..15 => vec![kind << 4 | n as u8],
                _ => [&[kind << 4 | 15, 0x12][..], &(n as u32).to_be_bytes()].concat(),
            };
            let own = match v {
                Value::Null => vec![0],
                Value::Bool(b) => vec![8 + u8::from(*b)],
                Value::Int(n) => [&[0x13][..], &(*n as i64).to_be_bytes()].concat(),
                Value::Real(n) => [&[0x23][..], &n.to_be_bytes()].concat(),
                Value::Date(n) => [&[0x33][..], &n.to_be_bytes()].concat(),
                Value::Data(b) => [head(4, b.len()), b.clone()].concat(),
                Value::Text(t) if t.is_ascii() => [head(5, t.len()), t.clone().into()].concat(),
                Value::Text(t) => {
                    let own: Vec<u16> = t.encode_utf16().collect();
                    let mut out = head(6, own.len());
                    out.extend(own.iter().flat_map(|c| c.to_be_bytes()));
                    out
                }
                Value::Uid(n) => vec![0x80, *n as u8],
                Value::List(l) => {
                    let ids: Vec<u16> = l.iter().map(|v| add(v, all)).collect();
                    let mut out = head(10, l.len());
                    out.extend(ids.iter().flat_map(|c| c.to_be_bytes()));
                    out
                }
                Value::Dict(d) => {
                    let keys = d.iter().map(|(k, _)| add(&Value::Text(k.clone()), all));
                    let mut ids: Vec<u16> = keys.collect();
                    ids.extend(d.iter().map(|(_, v)| add(v, all)).collect::<Vec<_>>());
                    let mut out = head(13, d.len());
                    out.extend(ids.iter().flat_map(|c| c.to_be_bytes()));
                    out
                }
            };
            all[n] = own;
            n as u16
        }
        let mut all = Vec::new();
        add(v, &mut all);
        let mut out = b"bplist00".to_vec();
        let mut table = Vec::new();
        for o in &all {
            table.extend((out.len() as u32).to_be_bytes());
            out.extend(o);
        }
        let at = out.len() as u64;
        out.extend(table);
        out.extend([0, 0, 0, 0, 0, 0, 4, 2]);
        for n in [all.len() as u64, 0, at] {
            out.extend(n.to_be_bytes());
        }
        out
    }

    fn sample() -> Value {
        let text = |t: &str| Value::Text(t.into());
        Value::Dict(vec![
            ("name".into(), text("字 & more")),
            ("count".into(), Value::Int(-7)),
            ("ratio".into(), Value::Real(0.5)),
            ("on".into(), Value::Bool(true)),
            ("raw".into(), Value::Data((0..100).collect())),
            (
                "all".into(),
                Value::List(vec![text("a"), Value::Dict(vec![])]),
            ),
        ])
    }

    #[test]
    fn both_ways_of_writing_read_the_same() {
        let v = sample();
        let b = binary(&v);
        assert_eq!(read(&b), Some(v.clone()));
        assert_eq!(read(to_xml(&v).as_bytes()), Some(v.clone()));
        for n in 0..b.len() {
            let _ = read(&b[..n]);
            let mut own = b.clone();
            own[n] ^= 0x5F;
            let _ = read(&own);
        }
        // 自己装着自己的，读到头就停。
        let mut own = b"bplist00\xa2\x00\x00".to_vec();
        own.push(8);
        own.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        for n in [1u64, 0, 11] {
            own.extend(n.to_be_bytes());
        }
        assert_eq!(read(&own), None);
    }

    #[test]
    fn dates_count_from_2001() {
        assert_eq!(moment(0.0), "2001-01-01T00:00:00Z");
        assert_eq!(moment(728_438_400.0 + 3661.0), "2024-02-01T01:01:01Z");
        assert_eq!(moment(-86_400.0), "2000-12-31T00:00:00Z");
    }
}
