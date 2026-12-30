//! 二进制写的 JSON：BSON（MongoDB 导出的 `.bson`）、CBOR、MessagePack。还原成 JSON 的写法，
//! 当文本看。JSON 里没有的几种（日期、编号、二进制数据）照 MongoDB 的办法写成 `{"$date": …}`。

use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::{Result, Session};

use crate::office::civil;

/// 写出来最多这么长。
const BIG: usize = 256 << 20;
const DEEPEST: usize = 200;
/// 二进制数据最多写出这么多字节。
const BYTES: usize = 256;

pub fn is(ext: &str) -> bool {
    matches!(ext, "bson" | "cbor" | "msgpack" | "messagepack")
}

/// `None`：不是这种文件。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let read = match &*crate::extension(source.path()) {
        "bson" => bson,
        "cbor" => cbor,
        _ => pack,
    };
    let (text, told) = list(b, read)?;
    let own = Source::from_vec(source.path().with_extension("json"), text.into_bytes());
    let own = Arc::new(own);
    crate::remarks::put(&own, told.into_iter().map(str::to_owned).collect());
    crate::as_text(&own)
}

/// 一份文件里可以接着放好几份：放成一个数组。
fn list(
    b: &[u8],
    read: fn(&mut Reader<'_>, &mut Out) -> Option<()>,
) -> Option<(String, Option<&'static str>)> {
    let mut r = Reader { b, at: 0 };
    let mut out = Out::default();
    read(&mut r, &mut out)?;
    let mut told = None;
    if r.at < b.len() {
        // 第一份后面还有，重新来过，都往里缩一层。
        out.text.clear();
        r.at = 0;
        out.deep = 1;
        out.text.push('[');
        let mut any = false;
        while r.at < b.len() {
            let len = out.text.len();
            if any {
                out.text.push(',');
            }
            out.line();
            if read(&mut r, &mut out).is_none() {
                out.text.truncate(len);
                told = Some(match out.full {
                    true => t!("文件内容过多，未全部列出"),
                    false => t!("文件不完整或已损坏"),
                });
                break;
            }
            any = true;
        }
        out.deep = 0;
        out.line();
        out.text.push(']');
    }
    out.text.push('\n');
    Some((out.text, told))
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    /// 低位在前。
    fn low<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    /// 高位在前的 `n` 个字节。
    fn high(&mut self, n: usize) -> Option<u64> {
        let own = self.take(n)?;
        Some(own.iter().fold(0, |v, b| v << 8 | u64::from(*b)))
    }

    /// 零结尾的字符串。
    fn word(&mut self) -> Option<String> {
        let n = memchr::memchr(0, self.b.get(self.at..)?)?;
        let own = self.take(n + 1)?;
        Some(String::from_utf8_lossy(&own[..n]).into_owned())
    }
}

/// 写出来的 JSON。
#[derive(Default)]
struct Out {
    text: String,
    deep: usize,
    full: bool,
}

impl Out {
    fn line(&mut self) {
        self.text.push('\n');
        self.text.extend(std::iter::repeat_n("  ", self.deep));
    }

    fn put(&mut self, s: &str) -> Option<()> {
        if self.text.len() + s.len() > BIG {
            self.full = true;
            return None;
        }
        self.text.push_str(s);
        Some(())
    }

    fn word(&mut self, s: &str) -> Option<()> {
        let s = serde_json::to_string(s).ok()?;
        self.put(&s)
    }

    fn real(&mut self, v: f64) -> Option<()> {
        match v.is_finite() {
            true => self.put(&format!("{v:?}")),
            false => self.word(&v.to_string()),
        }
    }

    /// `{"$kind": 值}`，值已经写成 JSON。
    fn own(&mut self, kind: &str, v: &str) -> Option<()> {
        self.put(&format!("{{\"${kind}\": {v}}}"))
    }

    fn bytes(&mut self, b: &[u8]) -> Option<()> {
        let hex: String = b.iter().take(BYTES).map(|b| format!("{b:02x}")).collect();
        let more = match b.len() > BYTES {
            true => format!("… ({})", crate::facts::bytes(b.len() as u64)),
            false => String::new(),
        };
        self.own("hex", &format!("\"{hex}{more}\""))
    }

    fn date(&mut self, ms: i64) -> Option<()> {
        self.own("date", &format!("\"{}\"", moment(ms)))
    }
}

/// 从 1970 年起多少毫秒，写成 `2026-12-30T08:00:00Z`。
fn moment(ms: i64) -> String {
    let (days, left) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    if days.unsigned_abs() > 100_000_000 {
        return ms.to_string();
    }
    let (y, m, d) = civil(days);
    let (s, ms) = (left / 1000, left % 1000);
    let part = if ms > 0 {
        format!(".{ms:03}")
    } else {
        String::new()
    };
    let (h, min, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}{part}Z")
}

/// 一层括号里的几项；`each` 写一项，写完了给 `Some(false)`。
fn group(
    out: &mut Out,
    marks: [char; 2],
    mut each: impl FnMut(&mut Out, usize) -> Option<bool>,
) -> Option<()> {
    if out.deep >= DEEPEST {
        return None;
    }
    out.text.push(marks[0]);
    out.deep += 1;
    let mut n = 0;
    loop {
        let len = out.text.len();
        if n > 0 {
            out.text.push(',');
        }
        out.line();
        if !each(out, n)? {
            out.text.truncate(len);
            break;
        }
        n += 1;
    }
    out.deep -= 1;
    if n > 0 {
        out.line();
    }
    out.put(&marks[1].to_string())
}

fn bson(r: &mut Reader<'_>, out: &mut Out) -> Option<()> {
    document(r, out, false)
}

fn document(r: &mut Reader<'_>, out: &mut Out, array: bool) -> Option<()> {
    let from = r.at;
    let len = usize::try_from(i32::from_le_bytes(r.low()?)).ok()?;
    let end = from.checked_add(len)?;
    // 最后一个字节总是零。
    if len < 5 || r.b.get(end - 1) != Some(&0) {
        return None;
    }
    let marks = if array { ['[', ']'] } else { ['{', '}'] };
    group(out, marks, |out, _| {
        let kind = r.byte()?;
        if kind == 0 {
            return (r.at == end).then_some(false);
        }
        let name = r.word()?;
        if !array {
            out.word(&name)?;
            out.put(": ")?;
        }
        element(r, out, kind)?;
        Some(true)
    })
}

fn element(r: &mut Reader<'_>, out: &mut Out, kind: u8) -> Option<()> {
    let text = |r: &mut Reader<'_>| {
        let n = usize::try_from(i32::from_le_bytes(r.low()?)).ok()?;
        let own = r.take(n)?;
        Some(String::from_utf8_lossy(own.strip_suffix(b"\0")?).into_owned())
    };
    let hex = |b: &[u8]| -> String { b.iter().map(|b| format!("{b:02x}")).collect() };
    match kind {
        0x01 => out.real(f64::from_le_bytes(r.low()?)),
        0x02 | 0x0E => out.word(&text(r)?),
        0x03 => document(r, out, false),
        0x04 => document(r, out, true),
        0x05 => {
            let n = usize::try_from(i32::from_le_bytes(r.low()?)).ok()?;
            let sort = r.byte()?;
            let b = r.take(n)?;
            match (sort, b.len()) {
                (3 | 4, 16) => {
                    let h = hex(b);
                    let all = [&h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]];
                    out.own("uuid", &format!("\"{}\"", all.join("-")))
                }
                _ => out.bytes(b),
            }
        }
        0x06 | 0x0A => out.put("null"),
        0x07 => {
            let id = hex(r.take(12)?);
            out.own("oid", &format!("\"{id}\""))
        }
        0x08 => out.put(if r.byte()? != 0 { "true" } else { "false" }),
        0x09 => out.date(i64::from_le_bytes(r.low()?)),
        0x0B => {
            let all = format!("/{}/{}", r.word()?, r.word()?);
            let all = serde_json::to_string(&all).ok()?;
            out.own("regex", &all)
        }
        0x0C => {
            let name = serde_json::to_string(&text(r)?).ok()?;
            let id = hex(r.take(12)?);
            out.put(&format!("{{\"$ref\": {name}, \"$id\": \"{id}\"}}"))
        }
        0x0D => {
            let own = serde_json::to_string(&text(r)?).ok()?;
            out.own("code", &own)
        }
        0x0F => {
            r.take(4)?;
            let own = serde_json::to_string(&text(r)?).ok()?;
            out.put(&format!("{{\"$code\": {own}, \"$scope\": "))?;
            document(r, out, false)?;
            out.put("}")
        }
        0x10 => out.put(&i32::from_le_bytes(r.low()?).to_string()),
        0x11 => {
            let v = u64::from_le_bytes(r.low()?);
            let at = moment((v >> 32) as i64 * 1000);
            out.put(&format!(
                "{{\"$timestamp\": \"{at}\", \"i\": {}}}",
                v as u32
            ))
        }
        0x12 => out.put(&i64::from_le_bytes(r.low()?).to_string()),
        0x13 => {
            let v = decimal(u128::from_le_bytes(r.low()?));
            out.own("numberDecimal", &format!("\"{v}\""))
        }
        0xFF => out.own("minKey", "1"),
        0x7F => out.own("maxKey", "1"),
        _ => None,
    }
}

/// 十进制的 34 位浮点数。
fn decimal(v: u128) -> String {
    let sign = if v >> 127 != 0 { "-" } else { "" };
    let top = (v >> 122) as u32 & 31;
    match top {
        31 => return "NaN".into(),
        30 => return format!("{sign}Infinity"),
        _ => {}
    }
    // 系数的头两位都是一的写法，系数一定超出范围，规定当作零。
    let (power, digits) = match top >> 3 {
        3 => ((v >> 111) as i32 & 0x3FFF, 0),
        _ => ((v >> 113) as i32 & 0x3FFF, v & ((1 << 113) - 1)),
    };
    let digits = if digits >= 10u128.pow(34) { 0 } else { digits };
    let (power, all) = (power - 6176, digits.to_string());
    let point = all.len() as i32 + power;
    match power {
        0 => format!("{sign}{all}"),
        ..0 if point > 0 => {
            let (a, b) = all.split_at(point as usize);
            format!("{sign}{a}.{b}")
        }
        ..0 if point > -6 => format!("{sign}0.{}{all}", "0".repeat(-point as usize)),
        _ => format!("{sign}{all}E{power:+}"),
    }
}

/// 名字不是字符串的，照它自己的写法放进引号里。
fn key(out: &mut Out, read: impl FnOnce(&mut Out) -> Option<()>) -> Option<()> {
    let mut own = Out {
        deep: out.deep,
        ..Out::default()
    };
    read(&mut own)?;
    if own.text.starts_with('"') {
        out.put(&own.text)?;
    } else {
        out.word(&own.text)?;
    }
    out.put(": ")
}

fn cbor(r: &mut Reader<'_>, out: &mut Out) -> Option<()> {
    let head = r.byte()?;
    let (major, small) = (head >> 5, head & 31);
    let endless = small == 31;
    let n = match small {
        0..=23 => u64::from(small),
        24..=27 => r.high(1 << (small - 24))?,
        31 if matches!(major, 2..=5) => 0,
        _ => return None,
    };
    let count = || usize::try_from(n).ok();
    // 没写有几项的，读到停止记号为止。
    let done = |r: &mut Reader<'_>, i: usize| -> Option<bool> {
        if !endless {
            return Some(i as u64 >= n);
        }
        let end = *r.b.get(r.at)? == 0xFF;
        r.at += usize::from(end);
        Some(end)
    };
    match major {
        0 => out.put(&n.to_string()),
        1 => out.put(&(-1 - i128::from(n)).to_string()),
        2 | 3 => {
            let mut own = Vec::new();
            if endless {
                while *r.b.get(r.at)? != 0xFF {
                    let h = r.byte()?;
                    let n = match h & 31 {
                        s @ 0..=23 if h >> 5 == major => u64::from(s),
                        s @ 24..=27 if h >> 5 == major => r.high(1 << (s - 24))?,
                        _ => return None,
                    };
                    own.extend(r.take(usize::try_from(n).ok()?)?);
                }
                r.at += 1;
            } else {
                own.extend(r.take(count()?)?);
            }
            match major {
                2 => out.bytes(&own),
                _ => out.word(&String::from_utf8_lossy(&own)),
            }
        }
        4 => group(out, ['[', ']'], |out, i| {
            if done(r, i)? {
                return Some(false);
            }
            cbor(r, out)?;
            Some(true)
        }),
        5 => group(out, ['{', '}'], |out, i| {
            if done(r, i)? {
                return Some(false);
            }
            key(out, |own| cbor(r, own))?;
            cbor(r, out)?;
            Some(true)
        }),
        6 => tagged(r, out, n),
        _ => match small {
            20 => out.put("false"),
            21 => out.put("true"),
            22 => out.put("null"),
            23 => out.own("undefined", "true"),
            25 => out.real(half(n as u16)),
            26 => single(out, n as u32),
            27 => out.real(f64::from_bits(n)),
            _ => out.own("simple", &n.to_string()),
        },
    }
}

/// 前面加了说明的一项。
fn tagged(r: &mut Reader<'_>, out: &mut Out, tag: u64) -> Option<()> {
    let from = r.at;
    match (tag, r.b.get(from)?) {
        // 自己说自己是 CBOR 的记号。
        (55_799, _) => return cbor(r, out),
        (1, h) if h >> 5 < 2 || matches!(h, 0xF9..=0xFB) => {
            let mut own = Out::default();
            cbor(r, &mut own)?;
            let s: f64 = own.text.parse().ok()?;
            return out.date((s * 1000.0).round() as i64);
        }
        (2 | 3, h) if h >> 5 == 2 && h & 31 < 25 => {
            let n = match r.byte()? & 31 {
                24 => usize::from(r.byte()?),
                n => usize::from(n),
            };
            let b = r.take(n)?;
            if n <= 15 {
                let v = b.iter().fold(0i128, |v, b| v << 8 | i128::from(*b));
                return out.put(&(if tag == 3 { -1 - v } else { v }).to_string());
            }
            let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
            let sign = if tag == 3 { "-1-" } else { "" };
            return out.word(&format!("{sign}0x{hex}"));
        }
        _ => {}
    }
    if out.deep >= DEEPEST {
        return None;
    }
    out.put(&format!("{{\"$tag\": {tag}, \"value\": "))?;
    out.deep += 1;
    cbor(r, out)?;
    out.deep -= 1;
    out.put("}")
}

fn half(v: u16) -> f64 {
    let sign = if v & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (e, m) = (i32::from(v >> 10 & 31), f64::from(v & 1023));
    sign * match e {
        0 => m * 2f64.powi(-24),
        31 if m == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + m / 1024.0) * 2f64.powi(e - 15),
    }
}

/// 单精度的照单精度的位数写。
fn single(out: &mut Out, bits: u32) -> Option<()> {
    let v = f32::from_bits(bits);
    match v.is_finite() {
        true => out.put(&format!("{v:?}")),
        false => out.real(f64::from(v)),
    }
}

fn pack(r: &mut Reader<'_>, out: &mut Out) -> Option<()> {
    let head = r.byte()?;
    let size = |r: &mut Reader<'_>, n: usize| usize::try_from(r.high(n)?).ok();
    match head {
        0..=0x7F => out.put(&head.to_string()),
        0xE0..=0xFF => out.put(&(head as i8).to_string()),
        0x80..=0x8F => table(r, out, usize::from(head & 15)),
        0x90..=0x9F => row(r, out, usize::from(head & 15)),
        0xA0..=0xBF => string(r, out, usize::from(head & 31)),
        0xC0 => out.put("null"),
        0xC2 => out.put("false"),
        0xC3 => out.put("true"),
        0xC4..=0xC6 => {
            let n = size(r, 1 << (head - 0xC4))?;
            out.bytes(r.take(n)?)
        }
        0xC7..=0xC9 => {
            let n = size(r, 1 << (head - 0xC7))?;
            extra(r, out, n)
        }
        0xCA => single(out, r.high(4)? as u32),
        0xCB => out.real(f64::from_bits(r.high(8)?)),
        0xCC..=0xCF => out.put(&r.high(1 << (head - 0xCC))?.to_string()),
        0xD0..=0xD3 => {
            let n = 1 << (head - 0xD0);
            let shift = 64 - 8 * n as u32;
            out.put(&((r.high(n)? << shift) as i64 >> shift).to_string())
        }
        0xD4..=0xD8 => extra(r, out, 1 << (head - 0xD4)),
        0xD9..=0xDB => {
            let n = size(r, 1 << (head - 0xD9))?;
            string(r, out, n)
        }
        0xDC | 0xDD => {
            let n = size(r, 2 << (head - 0xDC))?;
            row(r, out, n)
        }
        0xDE | 0xDF => {
            let n = size(r, 2 << (head - 0xDE))?;
            table(r, out, n)
        }
        0xC1 => None,
    }
}

fn string(r: &mut Reader<'_>, out: &mut Out, n: usize) -> Option<()> {
    let own = r.take(n)?;
    match std::str::from_utf8(own) {
        Ok(s) => out.word(s),
        // 早先的写法不分字符串和二进制数据。
        Err(_) => out.bytes(own),
    }
}

fn row(r: &mut Reader<'_>, out: &mut Out, n: usize) -> Option<()> {
    group(out, ['[', ']'], |out, i| {
        if i >= n {
            return Some(false);
        }
        pack(r, out)?;
        Some(true)
    })
}

fn table(r: &mut Reader<'_>, out: &mut Out, n: usize) -> Option<()> {
    group(out, ['{', '}'], |out, i| {
        if i >= n {
            return Some(false);
        }
        key(out, |own| pack(r, own))?;
        pack(r, out)?;
        Some(true)
    })
}

/// 各家自己定的类型；-1 是时间。
fn extra(r: &mut Reader<'_>, out: &mut Out, n: usize) -> Option<()> {
    let kind = r.byte()? as i8;
    if kind == -1 && matches!(n, 4 | 8 | 12) {
        let (s, ns) = match n {
            4 => (r.high(4)? as i64, 0),
            8 => {
                let v = r.high(8)?;
                ((v & 0x3_FFFF_FFFF) as i64, v >> 34)
            }
            _ => {
                let ns = r.high(4)?;
                (r.high(8)? as i64, ns)
            }
        };
        return out.date(
            s.saturating_mul(1000)
                .saturating_add((ns / 1_000_000) as i64),
        );
    }
    let b = r.take(n)?;
    out.put(&format!("{{\"$ext\": {kind}, \"value\": "))?;
    out.bytes(b)?;
    out.put("}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(b: &[u8], read: fn(&mut Reader<'_>, &mut Out) -> Option<()>) -> String {
        let (text, told) = list(b, read).unwrap();
        assert_eq!(told, None);
        serde_json::from_str::<serde_json::Value>(&text).unwrap();
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        lines.join(" ")
    }

    fn hex(s: &str) -> Vec<u8> {
        let s: Vec<u8> = s.bytes().filter(u8::is_ascii_hexdigit).collect();
        let two = |c: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap();
        s.as_chunks::<2>().0.iter().map(two).collect()
    }

    /// RFC 8949 附录 A 里的例子。
    #[test]
    fn examples_of_cbor() {
        for (b, text) in [
            ("1903e8", "1000"),
            ("3bffffffffffffffff", "-18446744073709551616"),
            ("c249010000000000000000", "18446744073709551616"),
            ("c349010000000000000000", "-18446744073709551617"),
            ("f93e00", "1.5"),
            ("f90001", "5.960464477539063e-8"),
            ("fa47c35000", "100000.0"),
            ("fbc010666666666666", "-4.1"),
            ("f97e00", "\"NaN\""),
            ("f4", "false"),
            ("f818", "{\"$simple\": 24}"),
            ("c11a514b67b0", "{\"$date\": \"2013-03-21T20:04:00Z\"}"),
            (
                "c1fb41d452d9ec200000",
                "{\"$date\": \"2013-03-21T20:04:00.500Z\"}",
            ),
            (
                "d818456449455446",
                "{\"$tag\": 24, \"value\": {\"$hex\": \"6449455446\"}}",
            ),
            ("62c3bc", "\"ü\""),
            ("80", "[]"),
            ("a201020304", "{ \"1\": 2, \"3\": 4 }"),
            ("a26161016162820203", "{ \"a\": 1, \"b\": [ 2, 3 ] }"),
            ("5f42010243030405ff", "{\"$hex\": \"0102030405\"}"),
            ("7f657374726561646d696e67ff", "\"streaming\""),
            ("9f018202039f0405ffff", "[ 1, [ 2, 3 ], [ 4, 5 ] ]"),
            ("bf61610161629f0203ffff", "{ \"a\": 1, \"b\": [ 2, 3 ] }"),
            ("0102", "[ 1, 2 ]"),
        ] {
            assert_eq!(flat(&hex(b), cbor), text, "{b}");
        }
        assert!(list(&hex("8301"), cbor).is_none());
    }

    #[test]
    fn message_pack() {
        for (b, text) in [
            (
                "82a7636f6d70616374c3a6736368656d6100",
                "{ \"compact\": true, \"schema\": 0 }",
            ),
            ("93ffd1ff00cdffff", "[ -1, -256, 65535 ]"),
            ("ca3dcccccd", "0.1"),
            ("cb3ff199999999999a", "1.1"),
            ("d6ff5a497a00", "{\"$date\": \"2018-01-01T00:00:00Z\"}"),
            (
                "c70305010203",
                "{\"$ext\": 5, \"value\": {\"$hex\": \"010203\"}}",
            ),
            ("c403616263", "{\"$hex\": \"616263\"}"),
            ("d904e698a5c2", "{\"$hex\": \"e698a5c2\"}"),
            ("dc0002c0c2", "[ null, false ]"),
        ] {
            assert_eq!(flat(&hex(b), pack), text, "{b}");
        }
        assert!(list(&hex("c1"), pack).is_none());
    }

    /// bsonspec.org 的两个例子，和接在一起的几份。
    #[test]
    fn documents_of_mongo() {
        let hello = b"\x16\0\0\0\x02hello\0\x06\0\0\0world\0\0";
        assert_eq!(flat(hello, bson), "{ \"hello\": \"world\" }");
        let more = b"1\0\0\0\x04BSON\0&\0\0\0\x020\0\x08\0\0\0awesome\0\x011\x00333333\x14@\x102\0\xc2\x07\0\0\0\0";
        assert_eq!(
            flat(more, bson),
            "{ \"BSON\": [ \"awesome\", 5.05, 1986 ] }"
        );
        let two = [&hello[..], more].concat();
        assert!(flat(&two, bson).starts_with("[ { \"hello\": \"world\" }, { \"BSON\""));
        // 断在半路的，前面几份照给。
        let (text, told) = list(&[&hello[..], hello, &more[..20]].concat(), bson).unwrap();
        assert_eq!(text.matches("world").count(), 2);
        assert!(told.is_some());
        let mut all = vec![0u8; 4];
        let mut add = |kind: u8, name: &str, b: &[u8]| {
            all.push(kind);
            all.extend(name.bytes());
            all.push(0);
            all.extend(b);
        };
        add(7, "_id", &[0xAB; 12]);
        add(9, "at", &1_000i64.to_le_bytes());
        add(0x13, "d", &((6176u128 - 2) << 113 | 1995).to_le_bytes());
        add(0x0B, "r", b"^a\"\0i\0");
        add(5, "u", &[&[16, 0, 0, 0, 4][..], &[0x11; 16]].concat());
        add(0x11, "t", &(60u64 << 32 | 7).to_le_bytes());
        add(0xFF, "m", &[]);
        all.push(0);
        let n = all.len() as i32;
        all[..4].copy_from_slice(&n.to_le_bytes());
        assert_eq!(
            flat(&all, bson),
            "{ \"_id\": {\"$oid\": \"abababababababababababab\"}, \
             \"at\": {\"$date\": \"1970-01-01T00:00:01Z\"}, \
             \"d\": {\"$numberDecimal\": \"19.95\"}, \
             \"r\": {\"$regex\": \"/^a\\\"/i\"}, \
             \"u\": {\"$uuid\": \"11111111-1111-1111-1111-111111111111\"}, \
             \"t\": {\"$timestamp\": \"1970-01-01T00:01:00Z\", \"i\": 7}, \
             \"m\": {\"$minKey\": 1} }"
        );
    }
}
