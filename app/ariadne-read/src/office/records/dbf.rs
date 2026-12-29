//! DBF：dBase、FoxPro、Visual FoxPro 的表。每行一样长，要第几行就去第几行读。
//! 备注另放在同名的 `.fpt`、`.dbt` 里。

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::DecodeError;
use specular_textdoc::Charset;

use super::{Datum, Made, Records};
use crate::coding;

struct Field {
    kind: u8,
    at: usize,
    len: usize,
    decimals: u8,
}

/// 字是用什么编码写的。
#[derive(Clone, Copy)]
enum Page {
    Known(&'static encoding_rs::Encoding),
    /// DOS 时代的，交给系统换。
    System(u32),
}

/// 备注文件。
struct Memo {
    data: Vec<u8>,
    /// 一块多大。
    block: usize,
    fox: bool,
}

struct Dbf {
    source: Arc<Source>,
    heads: Vec<String>,
    fields: Vec<Field>,
    start: usize,
    wide: usize,
    /// 没删掉的行。
    live: Vec<u32>,
    page: Page,
    memo: Option<Memo>,
}

fn le16(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])))
}

fn le32(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// 同名的另一个文件，扩展名大小写都认。
fn beside(source: &Source, ext: &str) -> Option<PathBuf> {
    let p = source.path();
    [ext.to_owned(), ext.to_ascii_uppercase()]
        .into_iter()
        .map(|e| p.with_extension(e))
        .find(|p| p.is_file())
}

pub fn open(source: &Arc<Source>, name: String) -> Made {
    let bad = || DecodeError::Malformed("DBF header".into());
    let b = source.bytes();
    let (start, wide) = (le16(b, 8), le16(b, 10));
    if b.len() < 32 || start < 32 || wide == 0 {
        return Err(bad());
    }
    // dBase 7 的列名更长，说明也更长。
    let seven = b[0] & 7 == 4;
    let (mut at, step) = if seven { (68, 48) } else { (32, 32) };
    let (mut heads, mut fields, mut offset) = (Vec::new(), Vec::new(), 1);
    while at + step <= b.len().min(start) && b[at] != 0x0D {
        let d = &b[at..at + step];
        let (label, d) = if seven {
            d.split_at(32)
        } else {
            d.split_at(11)
        };
        let end = label.iter().position(|c| *c == 0).unwrap_or(label.len());
        let (kind, len, decimals) = if seven {
            (d[0], d[1], d[2])
        } else {
            (d[0], d[5], d[6])
        };
        // 很长的文字列，长度的高位写在小数位数里。
        let len = usize::from(len)
            + if kind == b'C' {
                usize::from(decimals) << 8
            } else {
                0
            };
        // 记着哪些列是空值的，不给人看。
        if kind != b'0' {
            heads.push(label[..end].to_vec());
            fields.push(Field {
                kind,
                at: offset,
                len,
                decimals,
            });
        }
        offset += len;
        at += step;
    }
    if fields.is_empty() || offset > wide {
        return Err(bad());
    }
    let count = le32(b, 4).min(b.len().saturating_sub(start) / wide);
    let live: Vec<u32> = (0..count)
        .filter(|i| b[start + i * wide] != b'*')
        .map(|i| i as u32)
        .collect();
    let gone = count - live.len();
    let page = match coding::picked(source) {
        Some(Charset::Legacy(e)) => Page::Known(e),
        Some(Charset::Utf8) => Page::Known(encoding_rs::UTF_8),
        _ => page(source, &fields, start, wide, count),
    };
    let charset = match page {
        Page::Known(e) => Charset::of(e).name(),
        Page::System(_) => "",
    };
    coding::note(source, source, charset);
    let memo = fields
        .iter()
        .any(|f| matches!(f.kind, b'M' | b'G' | b'B' | b'P' | b'W'))
        .then(|| memo(source))
        .flatten();
    let mut what = vec![super::extent("DBF", live.len(), fields.len())];
    if gone > 0 {
        what.push(tf!("另有 {n} 行已标为删除", n = gone));
    }
    let what = ariadne_lang::clauses(&what);
    let mut dbf = Dbf {
        source: Arc::clone(source),
        heads: Vec::new(),
        fields,
        start,
        wide,
        live,
        page,
        memo,
    };
    dbf.heads = heads.iter().map(|h| dbf.decode(h)).collect();
    Ok((
        what,
        vec![(name, Box::new(dbf) as Box<dyn Records>)],
        Vec::new(),
    ))
}

/// 编码：旁边的 `.cpg` 说了算，再看文件头，都没有就按内容猜。
fn page(source: &Arc<Source>, fields: &[Field], start: usize, wide: usize, count: usize) -> Page {
    let b = source.bytes();
    let cpg = beside(source, "cpg").and_then(|p| std::fs::read(p).ok());
    if let Some(e) = cpg.and_then(|c| {
        specular_gis::shp::encoding_from_cpg(&String::from_utf8_lossy(&c[..c.len().min(64)]))
    }) {
        return Page::Known(e);
    }
    let code = match b[29] {
        0x01 | 0x09 | 0x0B | 0x0D | 0x0F | 0x11 | 0x15 | 0x18 | 0x19 | 0x1B => 437,
        0x02 | 0x0A | 0x0E | 0x10 | 0x12 | 0x14 | 0x16 | 0x1A | 0x1D | 0x25 | 0x37 => 850,
        0x08 | 0x17 | 0x66 => 865,
        0x1C | 0x6C => 863,
        0x1F | 0x22 | 0x23 | 0x40 | 0x64 | 0x87 => 852,
        0x24 => 860,
        0x26 | 0x65 => 866,
        0x67 => 861,
        0x6A | 0x86 => 737,
        0x6B | 0x88 => 857,
        0x13 | 0x7B => 932,
        0x4D | 0x7A => 936,
        0x4E | 0x79 => 949,
        0x4F | 0x78 => 950,
        0x50 | 0x7C => 874,
        0x03 | 0x57 | 0x58 | 0x59 => 1252,
        0xC8 => 1250,
        0xC9 => 1251,
        0xCA => 1254,
        0xCB => 1253,
        0xCC => 1257,
        _ => 0,
    };
    // 很多中文的表头上写着西文，或者什么也没写：看看字像什么。
    if matches!(code, 0 | 437 | 850 | 1252) {
        let mut sample = Vec::new();
        for i in 0..count.min(4000) {
            let row = &b[start + i * wide..][..wide];
            for f in fields.iter().filter(|f| f.kind == b'C') {
                let t = row[f.at..f.at + f.len].trim_ascii_end();
                if !t.is_ascii() {
                    sample.extend_from_slice(t);
                    sample.push(b'\n');
                }
            }
            if sample.len() > 1 << 16 {
                break;
            }
        }
        if !sample.is_empty() && std::str::from_utf8(&sample).is_ok() {
            return Page::Known(encoding_rs::UTF_8);
        }
        if let Some(e) = guess(&sample)
            && (code == 0 || enough(&sample) && !e.name().starts_with("windows-"))
        {
            return Page::Known(e);
        }
    }
    match code {
        0 | 1252 => Page::Known(encoding_rs::WINDOWS_1252),
        n => Page::System(n),
    }
}

/// 文件头写明了编码的，要有足够多的字才不听它的。
pub(super) fn enough(sample: &[u8]) -> bool {
    sample.iter().filter(|b| !b.is_ascii()).count() >= 24
}

/// 看字像是哪种编码。
pub(in crate::office) fn guess(sample: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    if sample.is_empty() {
        return None;
    }
    let d = specular_textdoc::encoding::detect(sample, false, None)?;
    if crate::plain::chinese_first(d.charset, sample) {
        return Some(encoding_rs::GBK);
    }
    match d.charset {
        Charset::Legacy(e) => Some(e),
        _ => None,
    }
}

fn memo(source: &Source) -> Option<Memo> {
    let fpt = beside(source, "fpt");
    let fox = fpt.is_some();
    let data = std::fs::read(fpt.or_else(|| beside(source, "dbt"))?).ok()?;
    let block = if fox {
        usize::from(u16::from_be_bytes([*data.get(6)?, *data.get(7)?]))
    } else {
        // 第三版固定 512；第四版写在第 20 个字节。
        match le16(&data, 20) {
            0 => 512,
            n => n,
        }
    };
    Some(Memo {
        data,
        block: block.max(1),
        fox,
    })
}

impl Memo {
    /// 第 `n` 块起的一段备注；第二个是不是文字。
    fn get(&self, n: usize) -> Option<(&[u8], bool)> {
        let b = self.data.get(n.checked_mul(self.block)?..)?;
        if self.fox {
            let be = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
            let len = be(4)? as usize;
            return Some((b.get(8..8 + len)?, be(0)? == 1));
        }
        if b.starts_with(&[0xFF, 0xFF, 0x08, 0x00]) {
            let len = le32(b, 4).max(8);
            return Some((b.get(8..len)?, true));
        }
        let end = b.iter().position(|c| *c == 0x1A).unwrap_or(b.len());
        Some((&b[..end], true))
    }
}

#[allow(unsafe_code)]
pub(super) fn system(code: u32, b: &[u8]) -> Option<String> {
    use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
    let mut out = vec![0u16; b.len() + 1];
    // SAFETY: 两块内存的长度都由切片给出，系统不会写过界，也不留指针。
    let n =
        unsafe { MultiByteToWideChar(code, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut out)) };
    let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
    Some(String::from_utf16_lossy(&out[..n]))
}

/// 儒略日换成年月日。
fn day(jd: i64) -> String {
    specular_gis::arrow::date_text(jd - 2_440_588)
}

impl Dbf {
    fn decode(&self, b: &[u8]) -> String {
        if b.is_ascii() {
            return String::from_utf8_lossy(b).into_owned();
        }
        match self.page {
            Page::Known(e) => e.decode_without_bom_handling(b).0.into_owned(),
            Page::System(n) => {
                system(n, b).unwrap_or_else(|| String::from_utf8_lossy(b).into_owned())
            }
        }
    }

    fn value(&self, f: &Field, b: &[u8]) -> Datum {
        let plain = || {
            String::from_utf8_lossy(b)
                .trim_matches(['\0', ' '])
                .to_owned()
        };
        let four = |at: usize| le32(b, at) as u32 as i32;
        match (f.kind, b.len()) {
            (b'N' | b'F', _) => {
                let s = plain();
                match s.parse::<f64>() {
                    Ok(v) => Datum {
                        text: s,
                        kind: super::Kind::Number(v),
                    },
                    // 写不下的数，dBase 自己也是填满星号。
                    Err(_) => Datum::text(s),
                }
            }
            (b'L', _) => match b.first() {
                Some(b'T' | b't' | b'Y' | b'y') => Datum::yes(true),
                Some(b'F' | b'f' | b'N' | b'n') => Datum::yes(false),
                _ => Datum::text(""),
            },
            (b'D', _) => {
                let s = plain();
                Datum::text(if s.len() == 8 && s.is_ascii() {
                    format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..])
                } else {
                    s
                })
            }
            (b'I', 4) => Datum::int(four(0)),
            // dBase 7 的整数、小数高位在前，符号位反着写。
            (b'+', 4) => Datum::int(i32::from_be_bytes([b[0], b[1], b[2], b[3]]) ^ i32::MIN),
            (b'O', 8) => {
                let v = u64::from_be_bytes(b.try_into().unwrap_or_default());
                let v = if v >> 63 == 1 { v ^ (1 << 63) } else { !v };
                Datum::real(f64::from_bits(v))
            }
            (b'B', 8) => {
                let v = f64::from_le_bytes(b.try_into().unwrap_or_default());
                Datum {
                    text: format!("{v:.*}", usize::from(f.decimals)),
                    kind: super::Kind::Number(v),
                }
            }
            (b'Y', 8) => {
                let v = i64::from_le_bytes(b.try_into().unwrap_or_default());
                Datum {
                    text: format!(
                        "{}{}.{:04}",
                        if v < 0 { "-" } else { "" },
                        v.unsigned_abs() / 10_000,
                        v.unsigned_abs() % 10_000
                    ),
                    kind: super::Kind::Number(v as f64 / 1e4),
                }
            }
            (b'T' | b'@', 8) => {
                let (d, ms) = (four(0), four(4));
                if d == 0 {
                    return Datum::text("");
                }
                // 毫秒有时差一点到整秒。
                let s = (i64::from(ms.max(0)) + 500) / 1000;
                Datum::text(format!(
                    "{} {:02}:{:02}:{:02}",
                    day(i64::from(d)),
                    s / 3600,
                    s / 60 % 60,
                    s % 60
                ))
            }
            (b'M' | b'G' | b'P' | b'B' | b'W', n) => {
                let at = if n == 4 {
                    le32(b, 0)
                } else {
                    plain().parse().unwrap_or(0)
                };
                if at == 0 {
                    return Datum::text("");
                }
                match self.memo.as_ref().map(|m| m.get(at)) {
                    None => Datum::faint(t!("[未找到备注文件]")),
                    Some(None) => Datum::faint(t!("[备注损坏]")),
                    Some(Some((t, true))) if f.kind == b'M' => {
                        let s = self.decode(t).replace("\u{8d}\n", "").replace("\r\n", "\n");
                        Datum::text(s.trim_end_matches(['\0', '\n', ' ']))
                    }
                    Some(Some((t, _))) => Datum::bytes(t, t.len() as u64),
                }
            }
            (b'Q', _) => Datum::bytes(b, b.len() as u64),
            _ => Datum::text(self.decode(b).trim_end_matches(['\0', ' '])),
        }
    }
}

impl Records for Dbf {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.live.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let b = self.source.bytes();
        let from = (from as usize).min(self.live.len());
        self.live[from..]
            .iter()
            .take(n)
            .map(|i| {
                let at = self.start + *i as usize * self.wide;
                let row = &b[at..at + self.wide];
                self.fields[cols.clone()]
                    .iter()
                    .map(|f| self.value(f, &row[f.at..f.at + f.len]))
                    .collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 两列：名字、数目；第二行已删掉。
    fn sample(language: u8) -> Vec<u8> {
        let mut b = vec![0u8; 32];
        b[0] = 3;
        b[4] = 3;
        b[8] = 97;
        b[10] = 15;
        b[29] = language;
        for (name, kind, len, dot) in [("NAME", b'C', 8, 0), ("N", b'N', 6, 2)] {
            let mut d = [0u8; 32];
            d[..name.len()].copy_from_slice(name.as_bytes());
            (d[11], d[16], d[17]) = (kind, len, dot);
            b.extend(d);
        }
        b.push(0x0D);
        b.extend(b" M\x81ller    1.50");
        b.extend(b"*gone      9.99");
        b.extend(b" abc     -12.25");
        b.push(0x1A);
        b
    }

    #[test]
    fn skips_what_was_deleted() {
        let source = Arc::new(Source::from_vec("a.dbf", sample(2)));
        let (what, tables, _) = open(&source, "a".into()).unwrap();
        assert!(
            what.contains("2 行 × 2 列") && what.contains("1 行已标为删除"),
            "{what}"
        );
        let t = &tables[0].1;
        assert_eq!(t.heads(), ["NAME", "N"]);
        let rows = t.read(0, 10, 0..2, false);
        assert_eq!(rows[0][0].text, "Müller");
        assert_eq!(rows[1][1].kind, super::super::Kind::Number(-12.25));
        assert_eq!(t.read(1, 10, 0..1, false).len(), 1);
    }
}
