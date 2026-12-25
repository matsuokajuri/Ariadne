//! 97–2003 的 .xls、.doc、.ppt：把二进制记录翻译成新格式的零件，后面的排版和画图共用一套。

pub mod bookxml;
mod chart;
pub mod doc;
mod docxml;
pub mod escher;
mod look;
mod pivot;
mod ppt;
pub mod rtf;
pub mod tokens;
pub mod webbook;
pub mod xls;
pub mod xlsb;

use std::collections::HashMap;

use encoding_rs::Encoding;
use specular_decode::DecodeError;

use super::crypt::Streams;
use super::xml::{Package, escape};

pub fn u8_at(d: &[u8], at: usize) -> Option<u8> {
    d.get(at).copied()
}
pub fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
pub fn i16_at(d: &[u8], at: usize) -> Option<i16> {
    u16_at(d, at).map(|v| v as i16)
}
pub fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}
pub fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    u32_at(d, at).map(|v| v as i32)
}
pub fn f64_at(d: &[u8], at: usize) -> Option<f64> {
    Some(f64::from_le_bytes(d.get(at..at + 8)?.try_into().ok()?))
}

pub fn wide(b: &[u8]) -> String {
    let v: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&v)
}

/// 看里面有哪一种文档的数据。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Word,
    Excel,
    Slides,
}

pub fn kind(file: &specular_cfb::Cfb<'_>) -> Option<Kind> {
    [
        ("WordDocument", Kind::Word),
        ("Workbook", Kind::Excel),
        ("Book", Kind::Excel),
        ("PowerPoint Document", Kind::Slides),
    ]
    .into_iter()
    .find(|k| file.exists(k.0))
    .map(|k| k.1)
}

pub fn convert(bytes: &[u8]) -> Result<Package, DecodeError> {
    if rtf::sniff(bytes) {
        return rtf::convert(bytes);
    }
    let broken = || DecodeError::Malformed("not an Office document".into());
    let file = specular_cfb::Cfb::open(bytes).map_err(|_| broken())?;
    if file.exists("PP40") && !file.exists(&format!("{}PowerPoint Document", ppt::DUAL)) {
        return Err(DecodeError::Unsupported(
            "暂不支持 PowerPoint 95 及更早版本的格式".into(),
        ));
    }
    match kind(&file).ok_or_else(broken)? {
        Kind::Word => doc::convert(&Streams::new(&file)?),
        Kind::Excel => xls::convert(&Streams::new(&file)?),
        Kind::Slides => ppt::convert(&file),
    }
}

/// Windows 代码页的编号。
pub fn codepage(n: u16) -> &'static Encoding {
    match n {
        874 => encoding_rs::WINDOWS_874,
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        1200 => encoding_rs::UTF_16LE,
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        1253 => encoding_rs::WINDOWS_1253,
        1254 => encoding_rs::WINDOWS_1254,
        1255 => encoding_rs::WINDOWS_1255,
        1256 => encoding_rs::WINDOWS_1256,
        1257 => encoding_rs::WINDOWS_1257,
        1258 => encoding_rs::WINDOWS_1258,
        10000 | 32768 => encoding_rs::MACINTOSH,
        65001 => encoding_rs::UTF_8,
        _ => encoding_rs::WINDOWS_1252,
    }
}

/// 格子里的文字写进 XML。新格式把控制字符写成 `_x000D_`，文字里本来就有这种写法的要多包一层。
pub fn literal(s: &str) -> String {
    let s = escape(&s.replace('\r', ""));
    if !s.contains("_x") {
        return s;
    }
    let mut out = String::with_capacity(s.len() + 8);
    let mut rest = s.as_str();
    while let Some(i) = rest.find("_x") {
        let code = rest.as_bytes().get(i + 2..i + 7);
        let real = code.is_some_and(|c| c[4] == b'_' && c[..4].iter().all(u8::is_ascii_hexdigit));
        out.push_str(&rest[..i]);
        out.push_str(if real { "_x005F_x" } else { "_x" });
        rest = &rest[i + 2..];
    }
    out + rest
}

/// 攒零件和它们的关系。
#[derive(Default)]
pub struct Parts {
    files: HashMap<String, Vec<u8>>,
    links: HashMap<String, String>,
    counts: HashMap<String, u32>,
}

impl Parts {
    pub fn put(&mut self, path: &str, body: impl Into<Vec<u8>>) {
        self.files.insert(path.to_owned(), body.into());
    }

    fn relate(&mut self, part: &str, kind: &str, target: &str, extra: &str) -> String {
        let n = self.counts.entry(part.to_owned()).or_default();
        *n += 1;
        let id = format!("rId{n}");
        self.links.entry(part.to_owned()).or_default().push_str(&format!(
            "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{}\"{extra}/>",
            escape(target)
        ));
        id
    }

    /// `part` 引用 `to`，返回编号。
    pub fn link(&mut self, part: &str, kind: &str, to: &str) -> String {
        self.relate(part, kind, &format!("/{to}"), "")
    }

    pub fn external(&mut self, part: &str, kind: &str, to: &str) -> String {
        self.relate(part, kind, to, " TargetMode=\"External\"")
    }

    pub fn finish(mut self) -> Package {
        for (part, links) in self.links {
            let (dir, name) = part.rsplit_once('/').unwrap_or(("", &part));
            let path = if dir.is_empty() {
                format!("_rels/{name}.rels")
            } else {
                format!("{dir}/_rels/{name}.rels")
            };
            let ns = "http://schemas.openxmlformats.org/package/2006/relationships";
            self.files.insert(
                path,
                format!("<Relationships xmlns=\"{ns}\">{links}</Relationships>").into_bytes(),
            );
        }
        Package::made(self.files)
    }
}

/// XML 里的文字：按开头的标记或者第一行写明的编码。
pub fn xml_text(b: &[u8]) -> String {
    if let Some((e, n)) = Encoding::for_bom(b) {
        return e.decode_without_bom_handling(&b[n..]).0.into_owned();
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(200)]);
    let named = head
        .split_once("encoding=")
        .and_then(|(_, r)| r.get(1..)?.split(['"', '\'']).next())
        .and_then(|n| Encoding::for_label(n.as_bytes()));
    let e = named.unwrap_or(encoding_rs::UTF_8);
    e.decode_without_bom_handling(b).0.into_owned()
}

/// 整份写在一个 XML 里的：2003 版的两种写法，和把新格式的零件摊平的。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flat {
    Book,
    Doc,
    Pack,
}

pub fn flat(b: &[u8]) -> Option<Flat> {
    if !b.iter().take(64).any(|c| *c == b'<') {
        return None;
    }
    let head = xml_text(&b[..b.len().min(8192)]);
    if bookxml::sniff(&head) {
        Some(Flat::Book)
    } else if docxml::sniff(&head) {
        Some(Flat::Doc)
    } else {
        docxml::sniff_pack(&head).then_some(Flat::Pack)
    }
}

pub fn unfold(b: &[u8]) -> Result<Package, DecodeError> {
    let text = xml_text(b);
    match flat(b) {
        Some(Flat::Book) => bookxml::convert(&text),
        Some(Flat::Doc) => docxml::convert(&text),
        Some(Flat::Pack) => docxml::unpack(&text),
        None => None,
    }
    .ok_or_else(|| DecodeError::Malformed("not an Office document".into()))
}

/// 根元素要声明的命名空间：我们自己的解析不看前缀，只有 `r:` 要认。
pub const NS: &str =
    "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";

pub fn hex(c: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// 日期压在四个字节里：分、时、日、月、年各占几位。
pub fn moment(n: i32) -> String {
    let n = n as u32;
    let bits = |from: u32, len: u32| n >> from & ((1 << len) - 1);
    if n == 0 {
        return String::new();
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}",
        1900 + bits(20, 9),
        bits(16, 4),
        bits(11, 5),
        bits(6, 5),
        bits(0, 6)
    )
}
