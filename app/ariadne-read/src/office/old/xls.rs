//! Excel 97–2003（BIFF8，也认 5.0/95 的 BIFF5）换成新格式的零件。

use std::collections::HashMap;

use encoding_rs::Encoding;
use specular_decode::DecodeError;

use super::escher::{self, Blip, Host, Shape};
use super::{NS, Parts, codepage, f64_at, hex, i16_at, u8_at, u16_at, u32_at, wide};
use crate::office::grid::letters;
use crate::office::xml::{Package, escape};

/// 一条记录。
#[derive(Clone, Copy)]
struct R<'a> {
    id: u16,
    d: &'a [u8],
}

fn records(d: &[u8], mut at: usize) -> Vec<R<'_>> {
    let mut out = Vec::new();
    while let (Some(id), Some(len)) = (u16_at(d, at), u16_at(d, at + 2)) {
        let end = (at + 4 + usize::from(len)).min(d.len());
        out.push(R {
            id,
            d: &d[at + 4..end],
        });
        at = end;
    }
    out
}

const CONTINUE: u16 = 0x3C;
const BOF: u16 = 0x809;
const EOF: u16 = 0x0A;

/// 从第 `i` 条起，到这一段的结尾（中间套着的整段跳过去）。
fn section<'b, 'a>(all: &'b [R<'a>], i: usize) -> &'b [R<'a>] {
    let mut deep = 0;
    for (k, r) in all[i..].iter().enumerate() {
        match r.id {
            BOF => deep += 1,
            EOF => {
                deep -= 1;
                if deep <= 0 {
                    return &all[i..=i + k];
                }
            }
            _ => {}
        }
    }
    &all[i..]
}

/// 后面跟着的几段续接。
fn joined(all: &[R<'_>], i: usize) -> Vec<u8> {
    let mut v = all[i].d.to_vec();
    for r in all[i + 1..]
        .iter()
        .take_while(|r| r.id == CONTINUE || r.id == all[i].id)
    {
        v.extend_from_slice(r.d);
    }
    v
}

/// 一段可能有几种字体的文字：文字、从第几个字起用哪种字体。
#[derive(Clone, Default)]
struct Words {
    text: String,
    runs: Vec<(u16, u16)>,
}

/// 断开在几条记录里的字符串表。
struct Segments<'a> {
    list: Vec<&'a [u8]>,
    n: usize,
    at: usize,
}

impl Segments<'_> {
    fn byte(&mut self) -> Option<u8> {
        while self.at >= self.list.get(self.n)?.len() {
            self.n += 1;
            self.at = 0;
        }
        let b = self.list[self.n][self.at];
        self.at += 1;
        Some(b)
    }
    fn short(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }
    fn long(&mut self) -> Option<u32> {
        Some(u32::from(self.short()?) | u32::from(self.short()?) << 16)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        for _ in 0..n {
            self.byte()?;
        }
        Some(())
    }
    fn string(&mut self) -> Option<Words> {
        let count = self.short()?;
        let flags = self.byte()?;
        let runs = if flags & 8 != 0 { self.short()? } else { 0 };
        let more = if flags & 4 != 0 { self.long()? } else { 0 };
        let mut long = flags & 1 != 0;
        let mut v: Vec<u16> = Vec::with_capacity(count.into());
        while v.len() < usize::from(count) {
            // 断在字中间时，下一段开头重新说明每个字占几个字节。
            if self.at >= self.list.get(self.n)?.len() {
                self.n += 1;
                self.at = 0;
                long = self.byte()? & 1 != 0;
            }
            v.push(if long {
                self.short()?
            } else {
                self.byte()?.into()
            });
        }
        let runs = (0..runs)
            .map_while(|_| Some((self.short()?, self.short()?)))
            .collect();
        self.skip(more as usize)?;
        Some(Words {
            text: String::from_utf16_lossy(&v),
            runs,
        })
    }
}

/// 公式里引用别的表要查的：哪本工作簿（自己是 `true`）、从第几张到第几张。
type Extern = Vec<(bool, i16, i16)>;

struct Reader {
    new: bool,
    code: &'static Encoding,
    sheets: Vec<String>,
    names: Vec<String>,
    externs: Extern,
}

impl Reader {
    /// 字数在前面的字符串；`wide` 是字数占两个字节。返回文字和一共几个字节。
    fn string(&self, d: &[u8], two: bool) -> Option<(String, usize)> {
        let (n, mut at) = if two {
            (usize::from(u16_at(d, 0)?), 2)
        } else {
            (usize::from(u8_at(d, 0)?), 1)
        };
        if !self.new {
            let b = d.get(at..(at + n).min(d.len()))?;
            return Some((
                self.code.decode_without_bom_handling(b).0.into_owned(),
                at + n,
            ));
        }
        let flags = u8_at(d, at)?;
        at += 1;
        if flags & 8 != 0 {
            at += 2;
        }
        if flags & 4 != 0 {
            at += 4;
        }
        let (t, len) = self.chars(d.get(at..)?, n, flags);
        Some((t, at + len))
    }

    fn chars(&self, d: &[u8], n: usize, flags: u8) -> (String, usize) {
        if flags & 1 != 0 {
            let b = &d[..(n * 2).min(d.len())];
            (wide(b), n * 2)
        } else {
            (
                d[..n.min(d.len())].iter().map(|b| char::from(*b)).collect(),
                n,
            )
        }
    }

    // ---- 公式 ----

    fn reference(&self, i: u16) -> String {
        let quote = |a: &str| format!("'{}'", a.replace('\'', "''"));
        match self.externs.get(usize::from(i)) {
            Some((true, a, b)) if *a >= 0 => {
                let name = |i: i16| self.sheets.get(i as usize).cloned().unwrap_or_default();
                if a == b {
                    quote(&name(*a))
                } else {
                    quote(&format!("{}:{}", name(*a), name(*b)))
                }
            }
            _ => "#REF".into(),
        }
    }

    /// 把编译好的公式写回文字；`home` 是它所在的格子。
    fn formula(&self, d: &[u8], home: (u16, u16)) -> Option<String> {
        let mut st: Vec<String> = Vec::new();
        let mut at = 0;
        let cell = |r: u16, c: u16, near: bool| {
            let (rr, cr) = (c & 0x8000 != 0, c & 0x4000 != 0);
            let mut col = c & 0xFF;
            let mut row = r;
            if near {
                if rr {
                    row = row.wrapping_add(home.0);
                }
                if cr {
                    col = (col + home.1) & 0xFF;
                }
            }
            format!(
                "{}{}{}{}",
                if cr { "" } else { "$" },
                letters(col.into()),
                if rr { "" } else { "$" },
                u32::from(row) + 1
            )
        };
        // BIFF5 的行号里带着相对的标记，列只有一个字节。
        let place = |at: usize| -> Option<(u16, u16, usize)> {
            if self.new {
                Some((u16_at(d, at)?, u16_at(d, at + 2)?, 4))
            } else {
                let r = u16_at(d, at)?;
                Some((r & 0x3FFF, u16::from(u8_at(d, at + 2)?) | r & 0xC000, 3))
            }
        };
        let block = |at: usize| -> Option<([(u16, u16); 2], usize)> {
            if self.new {
                Some((
                    [
                        (u16_at(d, at)?, u16_at(d, at + 4)?),
                        (u16_at(d, at + 2)?, u16_at(d, at + 6)?),
                    ],
                    8,
                ))
            } else {
                let (a, b) = (u16_at(d, at)?, u16_at(d, at + 2)?);
                let (c, e) = (u16::from(u8_at(d, at + 4)?), u16::from(u8_at(d, at + 5)?));
                Some((
                    [(a & 0x3FFF, c | a & 0xC000), (b & 0x3FFF, e | b & 0xC000)],
                    6,
                ))
            }
        };
        let pair = |[a, b]: [(u16, u16); 2], near: bool| {
            format!("{}:{}", cell(a.0, a.1, near), cell(b.0, b.1, near))
        };
        while at < d.len() {
            let t = d[at];
            at += 1;
            let base = if t >= 0x20 { t & 0x1F | 0x20 } else { t };
            match base {
                0x03..=0x11 => {
                    let b = st.pop()?;
                    let a = st.pop()?;
                    let op = [
                        "+", "-", "*", "/", "^", "&", "<", "<=", "=", ">=", ">", "<>", " ", ",",
                        ":",
                    ][usize::from(base) - 3];
                    st.push(format!("{a}{op}{b}"));
                }
                0x12 | 0x13 => {
                    let a = st.pop()?;
                    st.push(format!("{}{a}", if base == 0x12 { "+" } else { "-" }));
                }
                0x14 => {
                    let a = st.pop()?;
                    st.push(format!("{a}%"));
                }
                0x15 => {
                    let a = st.pop()?;
                    st.push(format!("({a})"));
                }
                0x16 => st.push(String::new()),
                0x17 => {
                    let (s, n) = self.string(d.get(at..)?, false)?;
                    st.push(format!("\"{}\"", s.replace('"', "\"\"")));
                    at += n;
                }
                0x19 => {
                    let (g, w) = (u8_at(d, at)?, u16_at(d, at + 1)?);
                    at += 3;
                    if g & 4 != 0 {
                        at += (usize::from(w) + 1) * 2;
                    }
                    if g & 0x10 != 0 {
                        let a = st.pop()?;
                        st.push(format!("SUM({a})"));
                    }
                }
                0x1C => {
                    st.push(fault(u8_at(d, at)?).into());
                    at += 1;
                }
                0x1D => {
                    st.push(if u8_at(d, at)? != 0 { "TRUE" } else { "FALSE" }.into());
                    at += 1;
                }
                0x1E => {
                    st.push(u16_at(d, at)?.to_string());
                    at += 2;
                }
                0x1F => {
                    st.push(format!("{}", f64_at(d, at)?));
                    at += 8;
                }
                0x21 | 0x22 => {
                    let (n, id) = if base == 0x21 {
                        let id = u16_at(d, at)?;
                        at += 2;
                        (None, id)
                    } else {
                        let n = u8_at(d, at)? & 0x7F;
                        let id = u16_at(d, at + 1)? & 0x7FFF;
                        at += 3;
                        (Some(n), id)
                    };
                    let known = FUNCTIONS.iter().find(|f| f.0 == id);
                    let n = usize::from(match n {
                        Some(n) => n,
                        None => known?.2,
                    });
                    let mut args = st.split_off(st.len().checked_sub(n)?);
                    let name = match known {
                        Some(f) => f.1.to_owned(),
                        // 255 是外面加进来的函数，名字是第一个参数。
                        None if id == 255 && !args.is_empty() => args.remove(0),
                        None => return None,
                    };
                    st.push(format!("{name}({})", args.join(",")));
                }
                0x23 => {
                    st.push(
                        self.names
                            .get(usize::from(u16_at(d, at)?).checked_sub(1)?)?
                            .clone(),
                    );
                    at += if self.new { 4 } else { 14 };
                }
                0x24 | 0x2C => {
                    let (r, c, n) = place(at)?;
                    at += n;
                    st.push(cell(r, c, base == 0x2C));
                }
                0x25 | 0x2D => {
                    let (b, n) = block(at)?;
                    at += n;
                    st.push(pair(b, base == 0x2D));
                }
                0x26..=0x28 => at += 6,
                0x29 => at += 2,
                0x2A => {
                    at += if self.new { 4 } else { 3 };
                    st.push("#REF!".into());
                }
                0x2B => {
                    at += if self.new { 8 } else { 6 };
                    st.push("#REF!".into());
                }
                0x3A if self.new => {
                    let i = u16_at(d, at)?;
                    let (r, c, n) = place(at + 2)?;
                    at += 2 + n;
                    st.push(format!("{}!{}", self.reference(i), cell(r, c, false)));
                }
                0x3B if self.new => {
                    let i = u16_at(d, at)?;
                    let (b, n) = block(at + 2)?;
                    at += 2 + n;
                    st.push(format!("{}!{}", self.reference(i), pair(b, false)));
                }
                0x3C if self.new => {
                    at += 6;
                    st.push("#REF!".into());
                }
                0x3D if self.new => {
                    at += 10;
                    st.push("#REF!".into());
                }
                _ => return None,
            }
        }
        (st.len() == 1).then(|| st.pop()).flatten()
    }
}

fn fault(b: u8) -> &'static str {
    match b {
        0x00 => "#NULL!",
        0x07 => "#DIV/0!",
        0x0F => "#VALUE!",
        0x17 => "#REF!",
        0x1D => "#NAME?",
        0x24 => "#NUM!",
        _ => "#N/A",
    }
}

fn rk(v: u32) -> f64 {
    let n = if v & 2 != 0 {
        f64::from(v as i32 >> 2)
    } else {
        f64::from_bits(u64::from(v & 0xFFFF_FFFC) << 32)
    };
    if v & 1 != 0 { n / 100.0 } else { n }
}

struct Font {
    name: String,
    /// `<rPr>`、`<font>` 里的内容。
    xml: String,
    size: f64,
    bold: bool,
    italic: bool,
    color: u16,
}

/// 整本工作簿共用的。
struct Globals<'a> {
    r: Reader,
    fonts: Vec<Font>,
    palette: Vec<[u8; 3]>,
    blips: Vec<Option<Blip>>,
    all: &'a [R<'a>],
}

impl Globals<'_> {
    /// 字体编号跳过了 4。
    fn font(&self, i: u16) -> Option<&Font> {
        self.fonts.get(usize::from(if i > 4 { i - 1 } else { i }))
    }

    fn color(&self, i: u16) -> [u8; 3] {
        match i {
            0..=7 => {
                let v = crate::office::xlsx::PALETTE[usize::from(i)];
                [(v >> 16) as u8, (v >> 8) as u8, v as u8]
            }
            8..=63 => self
                .palette
                .get(usize::from(i) - 8)
                .copied()
                .unwrap_or([0; 3]),
            65 | 78 | 0x50 => [255; 3],
            _ => [0; 3],
        }
    }

    fn words(&self, w: &Words) -> String {
        let chars: Vec<u16> = w.text.encode_utf16().collect();
        if w.runs.is_empty() || chars.is_empty() {
            return format!("<t>{}</t>", escape(&w.text));
        }
        let mut out = String::new();
        let mut cut = |a: usize, b: usize, f: Option<u16>| {
            if b > a {
                let t = escape(&String::from_utf16_lossy(&chars[a..b.min(chars.len())]));
                let p = f
                    .and_then(|f| self.font(f))
                    .map(|f| format!("<rPr>{}</rPr>", f.xml.replace("<name ", "<rFont ")))
                    .unwrap_or_default();
                out.push_str(&format!("<r>{p}<t>{t}</t></r>"));
            }
        };
        let first = usize::from(w.runs[0].0).min(chars.len());
        cut(0, first, None);
        for (i, (at, f)) in w.runs.iter().enumerate() {
            let a = usize::from(*at).min(chars.len());
            let b = w
                .runs
                .get(i + 1)
                .map_or(chars.len(), |n| usize::from(n.0).min(chars.len()));
            cut(a, b, Some(*f));
        }
        out
    }
}

/// 扩展里写的颜色，比 56 色的准。
fn full_color(d: &[u8]) -> Option<String> {
    let tint = f64::from(i16_at(d, 2)?) / 32767.0;
    let tint = if tint == 0.0 {
        String::new()
    } else {
        format!(" tint=\"{tint:.5}\"")
    };
    let v = u32_at(d, 4)?;
    match u16_at(d, 0)? {
        1 => Some(format!("indexed=\"{v}\"{tint}")),
        2 => Some(format!(
            "rgb=\"FF{:02X}{:02X}{:02X}\"{tint}",
            v & 0xFF,
            v >> 8 & 0xFF,
            v >> 16 & 0xFF
        )),
        3 => Some(format!("theme=\"{v}\"{tint}")),
        _ => None,
    }
}

const LINES: [&str; 14] = [
    "none",
    "thin",
    "medium",
    "dashed",
    "dotted",
    "thick",
    "double",
    "hair",
    "mediumDashed",
    "dashDot",
    "mediumDashDot",
    "dashDotDot",
    "mediumDashDotDot",
    "slantDashDot",
];
const PATTERNS: [&str; 19] = [
    "none",
    "solid",
    "mediumGray",
    "darkGray",
    "lightGray",
    "darkHorizontal",
    "darkVertical",
    "darkDown",
    "darkUp",
    "darkGrid",
    "darkTrellis",
    "lightHorizontal",
    "lightVertical",
    "lightDown",
    "lightUp",
    "lightGrid",
    "lightTrellis",
    "gray125",
    "gray0625",
];

fn styles(g: &Globals<'_>) -> String {
    let mut formats = String::new();
    let (mut fills, mut borders, mut xfs) = (String::new(), String::new(), String::new());
    let mut extra: HashMap<u16, HashMap<u16, String>> = HashMap::new();
    for r in g.all.iter().filter(|r| r.id == 0x087D) {
        let Some(n) = u16_at(r.d, 14) else { continue };
        let mut at = 20;
        for _ in 0..u16_at(r.d, 18).unwrap_or(0) {
            let (Some(kind), Some(len)) = (u16_at(r.d, at), u16_at(r.d, at + 2)) else {
                break;
            };
            if let Some(c) =
                r.d.get(at + 4..)
                    .filter(|_| matches!(kind, 4 | 5 | 7..=11 | 13))
                    .and_then(full_color)
            {
                extra.entry(n).or_default().insert(kind, c);
            }
            at += usize::from(len.max(4));
        }
    }
    // 字体颜色单独改过的，另起一种字体。
    let mut fonts: Vec<String> = g.fonts.iter().map(|f| f.xml.clone()).collect();
    let mut count = 0u16;
    for r in g.all {
        match r.id {
            0x041E | 0x001E if r.d.len() > 3 => {
                let id = u16_at(r.d, 0).unwrap_or(0);
                if let Some((t, _)) = g.r.string(&r.d[2..], g.r.new) {
                    formats.push_str(&format!(
                        "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                        escape(&t)
                    ));
                }
            }
            0x00E0 if r.d.len() >= 16 => {
                let d = r.d;
                let s = |i: usize| u32::from(u16_at(d, i).unwrap_or(0));
                let l = |i: usize| u32_at(d, i).unwrap_or(0);
                let own = extra.get(&count);
                let color = |kind: u16, i: u32| {
                    own.and_then(|e| e.get(&kind))
                        .cloned()
                        .unwrap_or_else(|| format!("indexed=\"{i}\""))
                };
                let align = s(6);
                // 左、右、上、下、斜线的样式和颜色；图案和两种颜色。
                let (sides, slant, pattern, fore, back, turn, indent, shrink);
                if g.r.new {
                    let (a, b, c) = (l(10), l(14), s(18));
                    sides = [
                        (a & 15, a >> 16 & 127, 9),
                        (a >> 4 & 15, a >> 23 & 127, 10),
                        (a >> 8 & 15, b & 127, 7),
                        (a >> 12 & 15, b >> 7 & 127, 8),
                    ];
                    slant = (a >> 30, b >> 21 & 15, b >> 14 & 127);
                    (pattern, fore, back) = (b >> 26, c & 127, c >> 7 & 127);
                    turn = align >> 8;
                    let m = u32::from(d[8]);
                    (indent, shrink) = (m & 15, m >> 4 & 1);
                } else {
                    let (a, b) = (l(8), l(12));
                    sides = [
                        (b >> 3 & 7, b >> 16 & 127, 9),
                        (b >> 6 & 7, b >> 23 & 127, 10),
                        (b & 7, b >> 9 & 127, 7),
                        (a >> 22 & 7, a >> 25 & 127, 8),
                    ];
                    slant = (0, 0, 0);
                    (pattern, fore, back) = (a >> 16 & 63, a & 127, a >> 7 & 127);
                    turn = [0, 255, 90, 180][(align >> 8 & 3) as usize];
                    (indent, shrink) = (0, 0);
                }
                let p = PATTERNS.get(pattern as usize).unwrap_or(&"none");
                fills.push_str(&format!(
                    "<fill><patternFill patternType=\"{p}\"><fgColor {}/><bgColor {}/></patternFill></fill>",
                    color(4, fore),
                    color(5, back)
                ));
                borders.push_str(&format!(
                    "<border diagonalDown=\"{}\" diagonalUp=\"{}\">",
                    slant.0 & 1,
                    slant.0 >> 1 & 1
                ));
                for (name, (kind, c, id)) in ["left", "right", "top", "bottom"].iter().zip(sides) {
                    borders.push_str(&format!(
                        "<{name} style=\"{}\"><color {}/></{name}>",
                        LINES.get(kind as usize).unwrap_or(&"thin"),
                        color(id, c)
                    ));
                }
                let k = LINES.get(slant.1 as usize).unwrap_or(&"none");
                borders.push_str(&format!(
                    "<diagonal style=\"{k}\"><color {}/></diagonal></border>",
                    color(11, slant.2)
                ));
                let f = u16_at(d, 0).unwrap_or(0);
                let mut font = usize::from(if f > 4 { f - 1 } else { f });
                if let (Some(c), Some(x)) = (own.and_then(|e| e.get(&13)), fonts.get(font)) {
                    let from = x.find("<color ").unwrap_or(x.len());
                    let to = x[from..].find("/>").map_or(from, |i| from + i + 2);
                    let x = format!("{}<color {c}/>{}", &x[..from], &x[to..]);
                    font = fonts.iter().position(|y| *y == x).unwrap_or_else(|| {
                        fonts.push(x);
                        fonts.len() - 1
                    });
                }
                let across = [
                    "general",
                    "left",
                    "center",
                    "right",
                    "fill",
                    "justify",
                    "centerContinuous",
                    "distributed",
                ][(align & 7) as usize];
                let down = [
                    "top",
                    "center",
                    "bottom",
                    "justify",
                    "distributed",
                    "bottom",
                    "bottom",
                    "bottom",
                ][(align >> 4 & 7) as usize];
                xfs.push_str(&format!(
                    "<xf numFmtId=\"{}\" fontId=\"{font}\" fillId=\"{count}\" borderId=\"{count}\"><alignment horizontal=\"{across}\" vertical=\"{down}\" wrapText=\"{}\" textRotation=\"{turn}\" indent=\"{indent}\" shrinkToFit=\"{shrink}\"/></xf>",
                    u16_at(d, 2).unwrap_or(0),
                    align >> 3 & 1
                ));
                count += 1;
            }
            _ => {}
        }
    }
    let fonts: String = fonts.iter().map(|f| format!("<font>{f}</font>")).collect();
    let colors: String = (0..64u16)
        .map(|i| format!("<rgbColor rgb=\"00{}\"/>", hex(g.color(i))))
        .collect();
    format!(
        "<styleSheet><numFmts>{formats}</numFmts><fonts>{fonts}</fonts><fills>{fills}</fills><borders>{borders}</borders><cellXfs>{xfs}</cellXfs>\
         <dxfs>DXFS</dxfs><colors><indexedColors>{colors}</indexedColors></colors></styleSheet>"
    )
}

pub fn convert(file: &specular_cfb::Cfb<'_>) -> Result<Package, DecodeError> {
    let broken = || DecodeError::Malformed("not an Excel workbook".into());
    let stream = ["Workbook", "Book"]
        .iter()
        .find_map(|n| file.read(n).ok())
        .ok_or_else(broken)?;
    let all = records(&stream, 0);
    if all.first().is_none_or(|r| r.id != BOF) {
        return Err(broken());
    }
    // 每条记录从哪个字节起，找工作表用。
    let mut starts = HashMap::new();
    let mut at = 0;
    for (i, r) in all.iter().enumerate() {
        starts.insert(at, i);
        at += 4 + r.d.len();
    }
    let new = u16_at(all[0].d, 0) == Some(0x600);
    let globals = section(&all, 0);
    if globals.iter().any(|r| r.id == 0x2F) {
        return Err(DecodeError::Unsupported("加了密码的文档".into()));
    }
    let code = globals
        .iter()
        .find(|r| r.id == 0x42)
        .and_then(|r| u16_at(r.d, 0))
        .unwrap_or(1252);
    let mut r = Reader {
        new,
        code: codepage(code),
        sheets: Vec::new(),
        names: Vec::new(),
        externs: Vec::new(),
    };
    let mut tabs: Vec<(u32, u8, u8)> = Vec::new();
    let mut own = Vec::new();
    for x in globals {
        match x.id {
            0x85 if x.d.len() > 6 => {
                tabs.push((u32_at(x.d, 0).unwrap_or(0), x.d[4] & 3, x.d[5]));
                r.sheets
                    .push(r.string(&x.d[6..], false).map(|s| s.0).unwrap_or_default());
            }
            // 写着 0x0401 的是这本工作簿自己。
            0x1AE => own.push(u16_at(x.d, 2) == Some(0x0401)),
            0x17 if new => {
                for i in 0..usize::from(u16_at(x.d, 0).unwrap_or(0)) {
                    let at = 2 + i * 6;
                    let (Some(b), Some(f), Some(l)) =
                        (u16_at(x.d, at), i16_at(x.d, at + 2), i16_at(x.d, at + 4))
                    else {
                        break;
                    };
                    r.externs
                        .push((own.get(usize::from(b)).copied().unwrap_or(true), f, l));
                }
            }
            _ => {}
        }
    }
    let mut named = Vec::new();
    for x in globals.iter().filter(|x| x.id == 0x18) {
        let (flags, n, len) = (
            u16_at(x.d, 0).unwrap_or(0),
            usize::from(u8_at(x.d, 3).unwrap_or(0)),
            usize::from(u16_at(x.d, 4).unwrap_or(0)),
        );
        let from = if new { 15 } else { 14 };
        let (name, used) =
            x.d.get(from..)
                .map(|d| r.chars(d, n, if new { x.d[14] } else { 0 }))
                .unwrap_or_default();
        r.names.push(name);
        named.push((
            flags & 0x20 != 0,
            x.d.get(from + used..(from + used + len).min(x.d.len()))
                .unwrap_or(&[])
                .to_vec(),
        ));
    }

    let mut palette: Vec<[u8; 3]> = crate::office::xlsx::PALETTE
        .iter()
        .map(|v| [(v >> 16) as u8, (v >> 8) as u8, *v as u8])
        .collect();
    if let Some(p) = globals.iter().find(|x| x.id == 0x92) {
        for (slot, c) in palette
            .iter_mut()
            .zip(p.d.get(2..).unwrap_or(&[]).chunks_exact(4))
        {
            *slot = [c[0], c[1], c[2]];
        }
    }
    let fonts = globals
        .iter()
        .filter(|x| matches!(x.id, 0x31 | 0x231) && x.d.len() > 14)
        .map(|x| {
            let s = |i: usize| u16_at(x.d, i).unwrap_or(0);
            let name = r.string(&x.d[14..], false).map(|s| s.0).unwrap_or_default();
            let (size, bold, italic) = (f64::from(s(0)) / 20.0, s(6) >= 600, s(2) & 2 != 0);
            let mut xml = format!("<name val=\"{}\"/><sz val=\"{size}\"/>", escape(&name));
            if bold {
                xml.push_str("<b/>");
            }
            if italic {
                xml.push_str("<i/>");
            }
            if s(2) & 8 != 0 {
                xml.push_str("<strike/>");
            }
            if x.d[10] != 0 {
                xml.push_str("<u/>");
            }
            match s(8) {
                1 => xml.push_str("<vertAlign val=\"superscript\"/>"),
                2 => xml.push_str("<vertAlign val=\"subscript\"/>"),
                _ => {}
            }
            if s(4) < 64 {
                xml.push_str(&format!("<color indexed=\"{}\"/>", s(4)));
            }
            Font {
                name,
                xml,
                size,
                bold,
                italic,
                color: s(4),
            }
        })
        .collect();
    let art = globals
        .iter()
        .position(|x| x.id == 0xEB)
        .map(|i| joined(globals, i))
        .unwrap_or_default();
    let store = escher::records(&art);
    let blips = store
        .iter()
        .find_map(|r| r.kid(0xF001))
        .map(|s| escher::blips(s, &[]))
        .unwrap_or_default();
    let g = Globals {
        r,
        fonts,
        palette,
        blips,
        all: globals,
    };

    let mut parts = Parts::default();
    let wb = "xl/workbook.xml";
    parts.link("", "officeDocument", wb);
    // 字符串表。
    let mut strings = String::from("<sst>");
    if let Some(i) = globals.iter().position(|x| x.id == 0xFC) {
        let list: Vec<&[u8]> = std::iter::once(globals[i].d)
            .chain(
                globals[i + 1..]
                    .iter()
                    .take_while(|x| x.id == CONTINUE)
                    .map(|x| x.d),
            )
            .collect();
        let mut s = Segments { list, n: 0, at: 4 };
        let n = s.long().unwrap_or(0);
        for _ in 0..n {
            let Some(w) = s.string() else { break };
            strings.push_str("<si>");
            strings.push_str(&g.words(&w));
            strings.push_str("</si>");
        }
    }
    strings.push_str("</sst>");
    parts.put("xl/sharedStrings.xml", strings);
    parts.link(wb, "sharedStrings", "xl/sharedStrings.xml");
    if let Some(i) = globals.iter().position(|x| x.id == 0x896) {
        let d = joined(globals, i);
        // 自己改过主题的，里面是一个小压缩包。
        let t = d
            .get(16..)
            .and_then(|z| Package::open(z.to_vec()))
            .and_then(|p| p.text("theme/theme/theme1.xml"));
        if let Some(t) = t {
            parts.put("xl/theme/theme1.xml", t);
            parts.link(wb, "theme", "xl/theme/theme1.xml");
        }
    }
    let mut art = Drawings {
        parts,
        g: &g,
        blips: HashMap::new(),
        charts: 0,
    };
    let mut dxfs = String::new();
    let mut dxf_count = 0;
    let mut sheets = String::new();
    for (i, (from, state, kind)) in tabs.iter().enumerate() {
        let Some(at) = starts.get(&(*from as usize)).copied() else {
            continue;
        };
        let own = section(&all, at);
        let path = match kind {
            0 => format!("xl/worksheets/sheet{i}.xml"),
            2 => format!("xl/chartsheets/sheet{i}.xml"),
            // 宏表和模块没有可看的。
            _ => continue,
        };
        let body = if *kind == 2 {
            let mut out = String::new();
            art.chart(
                own,
                "<absoluteAnchor><pos x=\"0\" y=\"0\"/><ext cx=\"9144000\" cy=\"5969000\"/>",
                &path,
                i,
                &mut out,
            );
            format!("<chartsheet {NS}>{out}</chartsheet>")
        } else {
            sheet(&g, own, &path, i, &mut art, &mut dxfs, &mut dxf_count)
        };
        art.parts.put(&path, body);
        let id = art.parts.link(wb, "worksheet", &path);
        let state = if *state == 0 { "visible" } else { "hidden" };
        sheets.push_str(&format!(
            "<sheet name=\"{}\" state=\"{state}\" r:id=\"{id}\"/>",
            escape(&g.r.sheets[i])
        ));
    }
    let mut parts = art.parts;
    parts.put("xl/styles.xml", styles(&g).replace("DXFS", &dxfs));
    parts.link(wb, "styles", "xl/styles.xml");
    let names: String = named
        .iter()
        .zip(&g.r.names)
        .filter(|(n, _)| !n.0 && !n.1.is_empty())
        .filter_map(|((_, f), name)| {
            Some(format!(
                "<definedName name=\"{}\">{}</definedName>",
                escape(name),
                escape(&g.r.formula(f, (0, 0))?)
            ))
        })
        .collect();
    let old = globals
        .iter()
        .any(|x| x.id == 0x22 && u16_at(x.d, 0) == Some(1));
    parts.put(
        wb,
        format!("<workbook {NS}><workbookPr date1904=\"{}\"/><sheets>{sheets}</sheets><definedNames>{names}</definedNames></workbook>", u8::from(old)),
    );
    Ok(parts.finish())
}

#[derive(Default)]
struct RowOut {
    attrs: String,
    cells: Vec<(u16, String)>,
}

fn sheet(
    g: &Globals<'_>,
    all: &[R<'_>],
    path: &str,
    index: usize,
    art: &mut Drawings<'_, '_>,
    dxfs: &mut String,
    dxf_count: &mut u32,
) -> String {
    let mut rows: std::collections::BTreeMap<u16, RowOut> = std::collections::BTreeMap::new();
    let mut cell = |r: u16, c: u16, xf: u16, kind: &str, value: &str| {
        let t = if kind.is_empty() {
            String::new()
        } else {
            format!(" t=\"{kind}\"")
        };
        let v = if value.is_empty() {
            String::new()
        } else {
            format!("<v>{value}</v>")
        };
        rows.entry(r).or_default().cells.push((
            c,
            format!(
                "<c r=\"{}{}\" s=\"{xf}\"{t}>{v}</c>",
                letters(c.into()),
                u32::from(r) + 1
            ),
        ));
    };
    let mut heads: Vec<(u16, String)> = Vec::new();
    let (mut cols, mut merges, mut view, mut pane, mut format) = (
        String::new(),
        String::new(),
        String::new(),
        None,
        String::new(),
    );
    let mut frozen = false;
    let mut rules = String::new();
    // 批注的字写在它的文字框里，先收齐；批注自己排在最后。
    let mut said: HashMap<u16, String> = HashMap::new();
    let mut object = 0;
    let mut notes: Vec<(u16, u16, String)> = Vec::new();
    let mut links = String::new();
    let mut deep = 0;
    let mut order = 0;
    let mut i = 0;
    while i < all.len() {
        let R { id, d } = all[i];
        i += 1;
        match id {
            BOF => deep += 1,
            EOF => deep -= 1,
            // 套在里面的图表另外读。
            _ if deep > 1 => {}
            0x208 if d.len() >= 16 => {
                let s = |i: usize| u16_at(d, i).unwrap_or(0);
                let mut a = String::new();
                if s(6) & 0x8000 == 0 {
                    a.push_str(&format!(" ht=\"{}\"", f64::from(s(6)) / 20.0));
                }
                if s(12) & 0x20 != 0 {
                    a.push_str(" hidden=\"1\"");
                }
                if s(12) & 0x80 != 0 {
                    a.push_str(&format!(" s=\"{}\" customFormat=\"1\"", s(14) & 0xFFF));
                }
                heads.push((s(0), a));
            }
            0x55 => format.push_str(&format!(" baseColWidth=\"{}\"", u16_at(d, 0).unwrap_or(8))),
            0x99 => format.push_str(&format!(
                " defaultColWidth=\"{}\"",
                f64::from(u16_at(d, 0).unwrap_or(2304)) / 256.0
            )),
            0x225 => {
                let (f, h) = (u16_at(d, 0).unwrap_or(0), u16_at(d, 2).unwrap_or(255));
                format.push_str(&format!(
                    " defaultRowHeight=\"{}\" zeroHeight=\"{}\"",
                    f64::from(h) / 20.0,
                    f >> 1 & 1
                ));
            }
            0x7D if d.len() >= 10 => {
                let s = |i: usize| u16_at(d, i).unwrap_or(0);
                cols.push_str(&format!(
                    "<col min=\"{}\" max=\"{}\" width=\"{}\" style=\"{}\" hidden=\"{}\"/>",
                    s(0) + 1,
                    s(2).min(255) + 1,
                    f64::from(s(4)) / 256.0,
                    s(6),
                    s(8) & 1
                ));
            }
            0x201 | 0x203 | 0x27E | 0xFD | 0x204 | 0xD6 | 0x205 if d.len() >= 6 => {
                let (r, c, xf) = (
                    u16_at(d, 0).unwrap_or(0),
                    u16_at(d, 2).unwrap_or(0),
                    u16_at(d, 4).unwrap_or(0),
                );
                match id {
                    0x203 => cell(r, c, xf, "", &f64_at(d, 6).unwrap_or(0.0).to_string()),
                    0x27E => cell(r, c, xf, "", &rk(u32_at(d, 6).unwrap_or(0)).to_string()),
                    0xFD => cell(r, c, xf, "s", &u32_at(d, 6).unwrap_or(0).to_string()),
                    0x204 | 0xD6 => cell(
                        r,
                        c,
                        xf,
                        "str",
                        &g.r.string(&d[6..], true)
                            .map(|s| escape(&s.0))
                            .unwrap_or_default(),
                    ),
                    0x205 if d.get(7) == Some(&0) => {
                        cell(r, c, xf, "b", if d[6] != 0 { "1" } else { "0" })
                    }
                    0x205 => cell(r, c, xf, "e", fault(d.get(6).copied().unwrap_or(0x2A))),
                    _ => cell(r, c, xf, "", ""),
                }
            }
            0xBE => {
                let (r, c) = (u16_at(d, 0).unwrap_or(0), u16_at(d, 2).unwrap_or(0));
                for (k, x) in d
                    .get(4..d.len().saturating_sub(2))
                    .unwrap_or(&[])
                    .chunks_exact(2)
                    .enumerate()
                {
                    cell(r, c + k as u16, u16::from_le_bytes([x[0], x[1]]), "", "");
                }
            }
            0xBD => {
                let (r, c) = (u16_at(d, 0).unwrap_or(0), u16_at(d, 2).unwrap_or(0));
                for (k, x) in d
                    .get(4..d.len().saturating_sub(2))
                    .unwrap_or(&[])
                    .chunks_exact(6)
                    .enumerate()
                {
                    cell(
                        r,
                        c + k as u16,
                        u16::from_le_bytes([x[0], x[1]]),
                        "",
                        &rk(u32_at(x, 2).unwrap_or(0)).to_string(),
                    );
                }
            }
            0x06 | 0x206 | 0x406 if d.len() >= 16 => {
                let (r, c, xf) = (
                    u16_at(d, 0).unwrap_or(0),
                    u16_at(d, 2).unwrap_or(0),
                    u16_at(d, 4).unwrap_or(0),
                );
                if d[12] == 0xFF && d[13] == 0xFF {
                    match d[6] {
                        0 => {
                            // 结果是文字的，写在后面一条里；中间可能隔着共用的公式。
                            let next = all[i..].iter().take(4).position(|x| x.id == 0x207);
                            let t = next
                                .and_then(|k| g.r.string(&joined(all, i + k), true))
                                .map(|s| escape(&s.0));
                            cell(r, c, xf, "str", &t.unwrap_or_default());
                        }
                        1 => cell(r, c, xf, "b", if d[8] != 0 { "1" } else { "0" }),
                        2 => cell(r, c, xf, "e", fault(d[8])),
                        _ => cell(r, c, xf, "str", ""),
                    }
                } else {
                    cell(r, c, xf, "", &f64_at(d, 6).unwrap_or(0.0).to_string());
                }
            }
            0xE5 => {
                for x in d.get(2..).unwrap_or(&[]).chunks_exact(8) {
                    let s = |i: usize| u16_at(x, i).unwrap_or(0);
                    merges.push_str(&format!(
                        "<mergeCell ref=\"{}\"/>",
                        area(s(0), s(2), s(4), s(6))
                    ));
                }
            }
            0x23E => {
                let f = u16_at(d, 0).unwrap_or(0);
                frozen = f & 8 != 0;
                view = format!(
                    " showGridLines=\"{}\" showZeros=\"{}\" topLeftCell=\"{}{}\"",
                    f >> 1 & 1,
                    f >> 4 & 1,
                    letters(u16_at(d, 4).unwrap_or(0).into()),
                    u32::from(u16_at(d, 2).unwrap_or(0)) + 1
                );
            }
            0x41 => pane = Some((u16_at(d, 0).unwrap_or(0), u16_at(d, 2).unwrap_or(0))),
            0x1B0 if g.r.new => {
                let n = usize::from(u16_at(d, 0).unwrap_or(0));
                let list: Vec<[u16; 4]> = d
                    .get(14..)
                    .unwrap_or(&[])
                    .chunks_exact(8)
                    .map(|x| [0, 2, 4, 6].map(|i| u16_at(x, i).unwrap_or(0)))
                    .collect();
                let home = (
                    list.iter().map(|a| a[0]).min().unwrap_or(0),
                    list.iter().map(|a| a[2]).min().unwrap_or(0),
                );
                let at: Vec<String> = list.iter().map(|a| area(a[0], a[1], a[2], a[3])).collect();
                rules.push_str(&format!(
                    "<conditionalFormatting sqref=\"{}\">",
                    at.join(" ")
                ));
                for x in all[i..].iter().take(n).take_while(|x| x.id == 0x1B1) {
                    order += 1;
                    if let Some((rule, dxf)) = condition(g, x.d, home, order, *dxf_count) {
                        rules.push_str(&rule);
                        dxfs.push_str(&dxf);
                        *dxf_count += 1;
                    }
                }
                rules.push_str("</conditionalFormatting>");
            }
            0x5D if g.r.new => object = u16_at(d, 6).unwrap_or(0),
            0x1B6 if g.r.new => {
                said.insert(object, said_by(g, all, i - 1).text);
            }
            0x1C => {
                let s = |i: usize| u16_at(d, i).unwrap_or(0);
                if g.r.new {
                    let text = said.get(&s(6)).cloned().unwrap_or_default();
                    notes.push((s(0), s(2), text));
                } else {
                    let text =
                        g.r.code
                            .decode_without_bom_handling(d.get(6..).unwrap_or(&[]));
                    match notes.last_mut() {
                        // 太长的接着写在下一条里。
                        Some(n) if s(0) == 0xFFFF => n.2.push_str(&text.0),
                        _ => notes.push((s(0), s(2), text.0.into_owned())),
                    }
                }
            }
            0x1B8 => {
                let s = |i: usize| u16_at(d, i).unwrap_or(0);
                if let Some(to) = d.get(24..).and_then(address) {
                    links.push_str(&format!(
                        "<hyperlink ref=\"{}\" {to}/>",
                        area(s(0), s(2), s(4), s(6))
                    ));
                }
            }
            _ => {}
        }
    }
    for (r, a) in heads {
        rows.entry(r).or_default().attrs = a;
    }
    let mut data = String::new();
    for (r, mut row) in rows {
        row.cells.sort_by_key(|c| c.0);
        data.push_str(&format!("<row r=\"{}\"{}>", u32::from(r) + 1, row.attrs));
        for c in &row.cells {
            data.push_str(&c.1);
        }
        data.push_str("</row>");
    }
    let pane = match pane.filter(|_| frozen) {
        Some((x, y)) => format!("<pane xSplit=\"{x}\" ySplit=\"{y}\" state=\"frozen\"/>"),
        None => String::new(),
    };
    let drawing = art.sheet(all, path, index);
    if !notes.is_empty() {
        let p = format!("xl/comments{index}.xml");
        let list: String = notes
            .iter()
            .map(|(r, c, text)| {
                format!(
                    "<comment ref=\"{}{}\"><text><t>{}</t></text></comment>",
                    letters((*c).into()),
                    u32::from(*r) + 1,
                    escape(text)
                )
            })
            .collect();
        art.parts.put(
            &p,
            format!("<comments><commentList>{list}</commentList></comments>"),
        );
        art.parts.link(path, "comments", &p);
    }
    format!(
        "<worksheet {NS}><sheetViews><sheetView{view}>{pane}</sheetView></sheetViews><sheetFormatPr{format}/><cols>{cols}</cols>\
         <sheetData>{data}</sheetData><mergeCells>{merges}</mergeCells>{rules}<hyperlinks>{links}</hyperlinks>{drawing}</worksheet>"
    )
}

/// 超链接指着哪，写成属性。`d` 是标识后面的部分。
fn address(d: &[u8]) -> Option<String> {
    const URL: [u8; 16] = [
        0xE0, 0xC9, 0xEA, 0x79, 0xF9, 0xBA, 0xCE, 0x11, 0x8C, 0x82, 0x00, 0xAA, 0x00, 0x4B, 0xA9,
        0x0B,
    ];
    let clean = |b: &[u8]| wide(b).split('\0').next().unwrap_or("").to_owned();
    let flags = u32_at(d, 4)?;
    let mut at = 8;
    let text = |at: &mut usize| {
        let n = u32_at(d, *at)? as usize;
        let b = d.get(*at + 4..(*at + 4).checked_add(n.checked_mul(2)?)?)?;
        *at += 4 + n * 2;
        Some(clean(b))
    };
    // 显示的字、目标框架。
    for bit in [0x10, 0x80] {
        if flags & bit != 0 {
            text(&mut at)?;
        }
    }
    let mut out = None;
    if flags & 1 != 0 {
        if flags & 0x100 != 0 {
            out = text(&mut at);
        } else if d.get(at..at + 16)? == URL {
            let n = u32_at(d, at + 16)? as usize;
            out = Some(clean(d.get(at + 20..(at + 20).checked_add(n)?)?));
            at += 20 + n;
        } else {
            // 本机的文件，不点开。
            return None;
        }
    }
    let place = if flags & 8 != 0 { text(&mut at) } else { None };
    let place = place.map(|p| format!("location=\"{}\"", super::super::link::quote(&p)));
    match out {
        Some(o) => Some(format!(
            "web=\"{}\" {}",
            super::super::link::quote(&o),
            place.unwrap_or_default()
        )),
        None => place,
    }
}

/// 第 `i` 条是文字框里的字，连同后面的续接。
fn said_by(g: &Globals<'_>, all: &[R<'_>], i: usize) -> Words {
    let n = usize::from(u16_at(all[i].d, 10).unwrap_or(0));
    let mut w = Words::default();
    let mut next = all[i + 1..].iter().take_while(|x| x.id == CONTINUE);
    let mut left = n;
    while left > 0 {
        let Some(x) = next.next() else { break };
        let flags = u8_at(x.d, 0).unwrap_or(0);
        let have = x.d.len().saturating_sub(1) / if flags & 1 != 0 { 2 } else { 1 };
        let take = have.min(left);
        if take == 0 {
            break;
        }
        w.text.push_str(&g.r.chars(&x.d[1..], take, flags).0);
        left -= take;
    }
    if let Some(x) = next.next().filter(|_| n > 0) {
        w.runs =
            x.d.chunks_exact(8)
                .filter_map(|c| Some((u16_at(c, 0)?, u16_at(c, 2)?)))
                .filter(|c| usize::from(c.0) < n)
                .collect();
    }
    w
}

fn area(r0: u16, r1: u16, c0: u16, c1: u16) -> String {
    format!(
        "{}{}:{}{}",
        letters(c0.into()),
        u32::from(r0) + 1,
        letters(c1.into()),
        u32::from(r1) + 1
    )
}

/// 条件格式的一条：规则和它带来的改动。
fn condition(
    g: &Globals<'_>,
    d: &[u8],
    home: (u16, u16),
    order: u32,
    dxf: u32,
) -> Option<(String, String)> {
    let (kind, op) = (*d.first()?, *d.get(1)?);
    let (n1, n2) = (usize::from(u16_at(d, 2)?), usize::from(u16_at(d, 4)?));
    let flags = u32_at(d, 6)?;
    let mut at = 12;
    let mut out = String::from("<dxf>");
    if flags >> 25 & 1 != 0 {
        at += 2;
    }
    if flags >> 26 & 1 != 0 {
        let f = d.get(at..at + 118)?;
        out.push_str("<font>");
        let (style, weight, line, color) = (
            u32_at(f, 68)?,
            u16_at(f, 72)?,
            u8_at(f, 76)?,
            u32_at(f, 80)?,
        );
        let same = u32_at(f, 88)?;
        if same & 2 == 0 {
            out.push_str(&format!(
                "<b val=\"{}\"/><i val=\"{}\"/>",
                u8::from(weight >= 600),
                style >> 1 & 1
            ));
        }
        if same & 0x80 == 0 {
            out.push_str(&format!("<strike val=\"{}\"/>", style >> 7 & 1));
        }
        if u32_at(f, 96)? == 0 && line != 0 {
            out.push_str("<u/>");
        }
        if color < 64 {
            out.push_str(&format!("<color indexed=\"{color}\"/>"));
        }
        out.push_str("</font>");
        at += 118;
    }
    if flags >> 27 & 1 != 0 {
        at += 8;
    }
    if flags >> 28 & 1 != 0 {
        let (a, b) = (u32_at(d, at)?, u32_at(d, at + 4)?);
        out.push_str("<border>");
        for (name, k, c) in [
            ("left", a & 15, a >> 16),
            ("right", a >> 4 & 15, a >> 23),
            ("top", a >> 8 & 15, b),
            ("bottom", a >> 12 & 15, b >> 7),
        ] {
            if k > 0 {
                out.push_str(&format!(
                    "<{name} style=\"{}\"><color indexed=\"{}\"/></{name}>",
                    LINES.get(k as usize)?,
                    c & 127
                ));
            }
        }
        out.push_str("</border>");
        at += 8;
    }
    if flags >> 29 & 1 != 0 {
        let (p, c) = (u16_at(d, at)? >> 10, u16_at(d, at + 2)?);
        let has = |bit: u32| flags >> bit & 1 == 0;
        out.push_str(&format!(
            "<fill><patternFill{}>",
            if has(16) && p > 1 {
                format!(" patternType=\"{}\"", PATTERNS.get(usize::from(p))?)
            } else {
                String::new()
            }
        ));
        if has(17) {
            out.push_str(&format!("<fgColor indexed=\"{}\"/>", c & 127));
        }
        if has(18) {
            out.push_str(&format!("<bgColor indexed=\"{}\"/>", c >> 7 & 127));
        }
        out.push_str("</patternFill></fill>");
        at += 4;
    }
    if flags >> 30 & 1 != 0 {
        at += 2;
    }
    out.push_str("</dxf>");
    let f1 = g.r.formula(d.get(at..at + n1)?, home)?;
    let f2 = d
        .get(at + n1..at + n1 + n2)
        .filter(|f| !f.is_empty())
        .and_then(|f| g.r.formula(f, home));
    let f2 = f2
        .map(|f| format!("<formula>{}</formula>", escape(&f)))
        .unwrap_or_default();
    let f1 = format!("<formula>{}</formula>", escape(&f1));
    let ops = [
        "",
        "between",
        "notBetween",
        "equal",
        "notEqual",
        "greaterThan",
        "lessThan",
        "greaterThanOrEqual",
        "lessThanOrEqual",
    ];
    let head = if kind == 1 {
        format!("type=\"cellIs\" operator=\"{}\"", ops.get(usize::from(op))?)
    } else {
        "type=\"expression\"".into()
    };
    // 老格式里前面的条件满足了，后面的就不看了。
    Some((
        format!(
            "<cfRule {head} dxfId=\"{dxf}\" priority=\"{order}\" stopIfTrue=\"1\">{f1}{f2}</cfRule>"
        ),
        out,
    ))
}

// ---- 图形和图表 ----

struct Drawings<'g, 'a> {
    parts: Parts,
    g: &'g Globals<'a>,
    /// 第几张图片存成了什么零件。
    blips: HashMap<u32, Option<String>>,
    charts: u32,
}

/// 一个对象：类型，和跟在后面的图表、文字。
struct Object<'b, 'a> {
    kind: u16,
    chart: Option<&'b [R<'a>]>,
}

struct Drawer<'x, 'g, 'a, 'b, 'c> {
    art: &'x mut Drawings<'g, 'a>,
    part: String,
    objects: Vec<Object<'b, 'c>>,
    texts: Vec<(u16, Words)>,
}

impl Drawings<'_, '_> {
    fn sheet(&mut self, all: &[R<'_>], path: &str, index: usize) -> String {
        let mut art: Vec<u8> = Vec::new();
        let mut objects = Vec::new();
        let mut texts = Vec::new();
        let mut deep = 0;
        for (i, r) in all.iter().enumerate() {
            match r.id {
                BOF => deep += 1,
                EOF => deep -= 1,
                _ if deep > 1 => {}
                0xEC => art.extend_from_slice(r.d),
                // 太长的画会断开，接在文字或对象后面的续接是它的。
                CONTINUE if i > 1 && continues_art(all, i) => art.extend_from_slice(r.d),
                0x5D if self.g.r.new => {
                    let chart = all
                        .get(i + 1)
                        .filter(|n| n.id == BOF)
                        .map(|_| section(all, i + 1));
                    objects.push(Object {
                        kind: u16_at(r.d, 4).unwrap_or(0),
                        chart,
                    });
                }
                0x1B6 => {
                    texts.push((u16_at(r.d, 0).unwrap_or(0), said_by(self.g, all, i)));
                }
                _ => {}
            }
        }
        if art.is_empty() {
            return String::new();
        }
        let part = format!("xl/drawings/drawing{index}.xml");
        let tree = escher::records(&art);
        let Some(dg) = tree.iter().find(|r| r.kind == 0xF002) else {
            return String::new();
        };
        let (list, _) = escher::shapes(dg);
        let mut d = Drawer {
            art: self,
            part: part.clone(),
            objects,
            texts,
        };
        let mut out = String::new();
        for s in &list {
            let Some(a) = s.anchor.and_then(anchor) else {
                continue;
            };
            let mut one = String::new();
            escher::draw(s, [0.0, 0.0, 1.0, 1.0], &mut d, &mut one);
            if !one.is_empty() {
                out.push_str(&format!("<twoCellAnchor>{a}{one}</twoCellAnchor>"));
            }
        }
        if out.is_empty() {
            return String::new();
        }
        self.parts.put(&part, format!("<wsDr {NS}>{out}</wsDr>"));
        format!(
            "<drawing r:id=\"{}\"/>",
            self.parts.link(path, "drawing", &part)
        )
    }

    /// 图表单独占一张表。
    fn chart(&mut self, all: &[R<'_>], anchor: &str, path: &str, index: usize, out: &mut String) {
        let part = format!("xl/drawings/drawing{index}.xml");
        let frame = self.frame(all, &part);
        self.parts.put(
            &part,
            format!("<wsDr {NS}>{anchor}{frame}</absoluteAnchor></wsDr>"),
        );
        out.push_str(&format!(
            "<drawing r:id=\"{}\"/>",
            self.parts.link(path, "drawing", &part)
        ));
    }

    fn frame(&mut self, all: &[R<'_>], part: &str) -> String {
        self.charts += 1;
        let p = format!("xl/charts/chart{}.xml", self.charts);
        let body = super::chart::convert(all.iter().map(|r| (r.id, r.d)), &Palette(self.g));
        self.parts.put(&p, body);
        let id = self.parts.link(part, "chart", &p);
        format!(
            "<graphicFrame><graphic><graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><chart r:id=\"{id}\"/></graphicData></graphic></graphicFrame>"
        )
    }
}

/// 图表要向工作簿要的：颜色和字体。
struct Palette<'g, 'a>(&'g Globals<'a>);

impl super::chart::Book for Palette<'_, '_> {
    fn color(&self, i: u16) -> [u8; 3] {
        self.0.color(i)
    }
    fn font(&self, i: u16) -> Option<super::chart::Font> {
        let f = self.0.font(i)?;
        let color = (f.color < 64).then(|| self.0.color(f.color));
        Some(super::chart::Font {
            name: f.name.clone(),
            size: f.size,
            bold: f.bold,
            italic: f.italic,
            color,
        })
    }
    fn string(&self, d: &[u8]) -> Option<String> {
        self.0.r.string(d, false).map(|s| s.0)
    }
    fn long_string(&self, d: &[u8]) -> Option<String> {
        self.0.r.string(d, true).map(|s| s.0)
    }
    fn formula(&self, d: &[u8]) -> Option<String> {
        self.0.r.formula(d, (0, 0))
    }
    fn format(&self, id: u16) -> Option<String> {
        self.0
            .all
            .iter()
            .filter(|r| r.id == 0x41E && u16_at(r.d, 0) == Some(id))
            .find_map(|r| self.0.r.string(&r.d[2..], self.0.r.new))
            .map(|s| s.0)
    }
}

/// 这条续接是画的，不是文字的。
fn continues_art(all: &[R<'_>], i: usize) -> bool {
    let before = all[..i].iter().rposition(|r| r.id != CONTINUE);
    match before.map(|b| (all[b].id, all[b].d, i - b)) {
        Some((0xEC, ..)) => true,
        // 文字后面先是字、再是字体，再往后的才是画。
        Some((0x1B6, d, n)) => {
            n > if u16_at(d, 10).unwrap_or(0) > 0 { 2 } else { 0 }
                && all[i].d.len() > 8
                && u16_at(all[i].d, 2).is_some_and(|k| k >= 0xF000)
        }
        _ => false,
    }
}

fn anchor(d: &[u8]) -> Option<String> {
    let s = |i: usize| u16_at(d, i);
    let corner = |name: &str, c: u16, x: u16, r: u16, y: u16| {
        format!(
            "<{name}><col>{c}</col><colPart>{}</colPart><row>{r}</row><rowPart>{}</rowPart></{name}>",
            (f64::from(x) / 1024.0).min(1.0),
            (f64::from(y) / 256.0).min(1.0)
        )
    };
    Some(format!(
        "{}{}",
        corner("from", s(2)?, s(4)?, s(6)?, s(8)?),
        corner("to", s(10)?, s(12)?, s(14)?, s(16)?)
    ))
}

impl Host for Drawer<'_, '_, '_, '_, '_> {
    fn color(&self, index: u32) -> [u8; 3] {
        self.art.g.color(index as u16)
    }

    fn picture(&mut self, index: u32) -> Option<String> {
        let g = self.art.g;
        let path = match self.art.blips.get(&index) {
            Some(p) => p.clone(),
            None => {
                let b = g
                    .blips
                    .get(index.checked_sub(1)? as usize)
                    .cloned()
                    .flatten();
                let p = b.map(|b| {
                    let p = format!("xl/media/image{index}.{}", b.ext);
                    self.art.parts.put(&p, b.bytes);
                    p
                });
                self.art.blips.insert(index, p.clone());
                p
            }
        }?;
        Some(self.art.parts.link(&self.part, "image", &path))
    }

    fn text(&mut self, s: &Shape<'_>) -> Option<String> {
        s.words?;
        let (flags, w) = self.texts.get(s.nth.1)?;
        let align = ["l", "l", "ctr", "r", "just", "l", "l", "dist"][usize::from(flags >> 1 & 7)];
        let chars: Vec<u16> = w.text.encode_utf16().collect();
        let g = self.art.g;
        let mut out = format!("<p><pPr algn=\"{align}\"/>");
        let runs = if w.runs.is_empty() {
            vec![(0, 0)]
        } else {
            w.runs.clone()
        };
        for (i, (at, font)) in runs.iter().enumerate() {
            let from = if i == 0 {
                0
            } else {
                usize::from(*at).min(chars.len())
            };
            let to = runs
                .get(i + 1)
                .map_or(chars.len(), |n| usize::from(n.0).clamp(from, chars.len()));
            let f = g.font(*font);
            let look = f.map(|f| {
                let n = escape(&f.name);
                let c = hex(if f.color < 64 { g.color(f.color) } else { [0; 3] });
                format!(
                    "<rPr sz=\"{}\" b=\"{}\" i=\"{}\"><solidFill><srgbClr val=\"{c}\"/></solidFill><latin typeface=\"{n}\"/><ea typeface=\"{n}\"/></rPr>",
                    (f.size * 100.0) as i64,
                    u8::from(f.bold),
                    u8::from(f.italic)
                )
            });
            let t = String::from_utf16_lossy(&chars[from..to]);
            for (k, l) in t.split('\n').enumerate() {
                if k > 0 {
                    out.push_str(&format!("</p><p><pPr algn=\"{align}\"/>"));
                }
                out.push_str(&format!(
                    "<r>{}<t>{}</t></r>",
                    look.as_deref().unwrap_or(""),
                    escape(l)
                ));
            }
        }
        out.push_str("</p>");
        Some(out)
    }

    fn object(&mut self, s: &Shape<'_>, _: [f64; 4], out: &mut String) -> bool {
        if s.data.is_none() {
            return false;
        }
        let (kind, chart) = match self.objects.get(s.nth.0) {
            Some(o) => (o.kind, o.chart),
            None => return false,
        };
        match kind {
            5 => {
                if let Some(c) = chart {
                    let part = self.part.clone();
                    out.push_str(&self.art.frame(c, &part));
                }
                true
            }
            // 批注的框、筛选的小箭头，平时看不见。
            0x14 | 0x19 => true,
            _ => false,
        }
    }

    fn base<'a>(&self, s: &Shape<'a>) -> escher::Props<'a> {
        s.props.clone()
    }
}

#[rustfmt::skip]
/// 内置函数：编号、名字、固定几个参数（不定的写 0）。
const FUNCTIONS: &[(u16, &str, u8)] = &[
    (0, "COUNT", 0), (1, "IF", 0), (2, "ISNA", 1), (3, "ISERROR", 1), (4, "SUM", 0), (5, "AVERAGE", 0), (6, "MIN", 0), (7, "MAX", 0),
    (8, "ROW", 0), (9, "COLUMN", 0), (10, "NA", 0), (11, "NPV", 0), (12, "STDEV", 0), (13, "DOLLAR", 0), (14, "FIXED", 0), (15, "SIN", 1),
    (16, "COS", 1), (17, "TAN", 1), (18, "ATAN", 1), (19, "PI", 0), (20, "SQRT", 1), (21, "EXP", 1), (22, "LN", 1), (23, "LOG10", 1),
    (24, "ABS", 1), (25, "INT", 1), (26, "SIGN", 1), (27, "ROUND", 2), (28, "LOOKUP", 0), (29, "INDEX", 0), (30, "REPT", 2), (31, "MID", 3),
    (32, "LEN", 1), (33, "VALUE", 1), (34, "TRUE", 0), (35, "FALSE", 0), (36, "AND", 0), (37, "OR", 0), (38, "NOT", 1), (39, "MOD", 2),
    (40, "DCOUNT", 3), (41, "DSUM", 3), (42, "DAVERAGE", 3), (43, "DMIN", 3), (44, "DMAX", 3), (45, "DSTDEV", 3), (46, "VAR", 0),
    (47, "DVAR", 3), (48, "TEXT", 2), (49, "LINEST", 0), (50, "TREND", 0), (51, "LOGEST", 0), (52, "GROWTH", 0), (56, "PV", 0), (57, "FV", 0),
    (58, "NPER", 0), (59, "PMT", 0), (60, "RATE", 0), (61, "MIRR", 3), (62, "IRR", 0), (63, "RAND", 0), (64, "MATCH", 0), (65, "DATE", 3),
    (66, "TIME", 3), (67, "DAY", 1), (68, "MONTH", 1), (69, "YEAR", 1), (70, "WEEKDAY", 0), (71, "HOUR", 1), (72, "MINUTE", 1),
    (73, "SECOND", 1), (74, "NOW", 0), (75, "AREAS", 1), (76, "ROWS", 1), (77, "COLUMNS", 1), (78, "OFFSET", 0), (82, "SEARCH", 0),
    (83, "TRANSPOSE", 1), (86, "TYPE", 1), (97, "ATAN2", 2), (98, "ASIN", 1), (99, "ACOS", 1), (100, "CHOOSE", 0), (101, "HLOOKUP", 0),
    (102, "VLOOKUP", 0), (105, "ISREF", 1), (109, "LOG", 0), (111, "CHAR", 1), (112, "LOWER", 1), (113, "UPPER", 1), (114, "PROPER", 1),
    (115, "LEFT", 0), (116, "RIGHT", 0), (117, "EXACT", 2), (118, "TRIM", 1), (119, "REPLACE", 4), (120, "SUBSTITUTE", 0), (121, "CODE", 1),
    (124, "FIND", 0), (125, "CELL", 0), (126, "ISERR", 1), (127, "ISTEXT", 1), (128, "ISNUMBER", 1), (129, "ISBLANK", 1), (130, "T", 1),
    (131, "N", 1), (140, "DATEVALUE", 1), (141, "TIMEVALUE", 1), (142, "SLN", 3), (143, "SYD", 4), (144, "DDB", 0), (148, "INDIRECT", 0),
    (162, "CLEAN", 1), (163, "MDETERM", 1), (164, "MINVERSE", 1), (165, "MMULT", 2), (167, "IPMT", 0), (168, "PPMT", 0), (169, "COUNTA", 0),
    (183, "PRODUCT", 0), (184, "FACT", 1), (189, "DPRODUCT", 3), (190, "ISNONTEXT", 1), (193, "STDEVP", 0), (194, "VARP", 0),
    (195, "DSTDEVP", 3), (196, "DVARP", 3), (197, "TRUNC", 0), (198, "ISLOGICAL", 1), (199, "DCOUNTA", 3), (204, "USDOLLAR", 0),
    (205, "FINDB", 0), (206, "SEARCHB", 0), (207, "REPLACEB", 4), (208, "LEFTB", 0), (209, "RIGHTB", 0), (210, "MIDB", 3), (211, "LENB", 1),
    (212, "ROUNDUP", 2), (213, "ROUNDDOWN", 2), (214, "ASC", 1), (215, "DBCS", 1), (216, "RANK", 0), (219, "ADDRESS", 0), (220, "DAYS360", 0),
    (221, "TODAY", 0), (222, "VDB", 0), (227, "MEDIAN", 0), (228, "SUMPRODUCT", 0), (229, "SINH", 1), (230, "COSH", 1), (231, "TANH", 1),
    (232, "ASINH", 1), (233, "ACOSH", 1), (234, "ATANH", 1), (235, "DGET", 3), (244, "INFO", 1), (247, "DB", 0), (252, "FREQUENCY", 2),
    (261, "ERROR.TYPE", 1), (269, "AVEDEV", 0), (270, "BETADIST", 0), (271, "GAMMALN", 1), (272, "BETAINV", 0), (273, "BINOMDIST", 4),
    (274, "CHIDIST", 2), (275, "CHIINV", 2), (276, "COMBIN", 2), (277, "CONFIDENCE", 3), (278, "CRITBINOM", 3), (279, "EVEN", 1),
    (280, "EXPONDIST", 3), (281, "FDIST", 3), (282, "FINV", 3), (283, "FISHER", 1), (284, "FISHERINV", 1), (285, "FLOOR", 2),
    (286, "GAMMADIST", 4), (287, "GAMMAINV", 3), (288, "CEILING", 2), (289, "HYPGEOMDIST", 4), (290, "LOGNORMDIST", 3), (291, "LOGINV", 3),
    (292, "NEGBINOMDIST", 3), (293, "NORMDIST", 4), (294, "NORMSDIST", 1), (295, "NORMINV", 3), (296, "NORMSINV", 1), (297, "STANDARDIZE", 3),
    (298, "ODD", 1), (299, "PERMUT", 2), (300, "POISSON", 3), (301, "TDIST", 3), (302, "WEIBULL", 4), (303, "SUMXMY2", 2), (304, "SUMX2MY2", 2),
    (305, "SUMX2PY2", 2), (306, "CHITEST", 2), (307, "CORREL", 2), (308, "COVAR", 2), (309, "FORECAST", 3), (310, "FTEST", 2),
    (311, "INTERCEPT", 2), (312, "PEARSON", 2), (313, "RSQ", 2), (314, "STEYX", 2), (315, "SLOPE", 2), (316, "TTEST", 4), (317, "PROB", 0),
    (318, "DEVSQ", 0), (319, "GEOMEAN", 0), (320, "HARMEAN", 0), (321, "SUMSQ", 0), (322, "KURT", 0), (323, "SKEW", 0), (324, "ZTEST", 0),
    (325, "LARGE", 2), (326, "SMALL", 2), (327, "QUARTILE", 2), (328, "PERCENTILE", 2), (329, "PERCENTRANK", 0), (330, "MODE", 0),
    (331, "TRIMMEAN", 2), (332, "TINV", 2), (336, "CONCATENATE", 0), (337, "POWER", 2), (342, "RADIANS", 1), (343, "DEGREES", 1),
    (344, "SUBTOTAL", 0), (345, "SUMIF", 0), (346, "COUNTIF", 2), (347, "COUNTBLANK", 1), (350, "ISPMT", 4), (351, "DATEDIF", 3),
    (352, "DATESTRING", 1), (353, "NUMBERSTRING", 2), (354, "ROMAN", 0), (358, "GETPIVOTDATA", 0), (359, "HYPERLINK", 0), (360, "PHONETIC", 1),
    (361, "AVERAGEA", 0), (362, "MAXA", 0), (363, "MINA", 0), (364, "STDEVPA", 0), (365, "VARPA", 0), (366, "STDEVA", 0), (367, "VARA", 0),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn reader() -> Reader {
        Reader {
            new: true,
            code: codepage(936),
            sheets: vec!["表 1".into()],
            names: vec!["税率".into()],
            externs: vec![(true, 0, 0)],
        }
    }

    #[test]
    fn formulas_back_to_text() {
        let r = reader();
        // A1（相对）+ 5
        assert_eq!(
            r.formula(&[0x44, 0, 0, 0, 0xC0, 0x1E, 5, 0, 0x03], (0, 0))
                .as_deref(),
            Some("A1+5")
        );
        // SUM('表 1'!$B$2:$C$3)*税率
        let f = [
            0x3B, 0, 0, 1, 0, 2, 0, 1, 0, 2, 0, 0x19, 0x10, 0, 0, 0x43, 1, 0, 0, 0, 0x05,
        ];
        assert_eq!(
            r.formula(&f, (0, 0)).as_deref(),
            Some("SUM('表 1'!$B$2:$C$3)*税率")
        );
        // 相对的写法：往上一行。
        assert_eq!(
            r.formula(&[0x4C, 0xFF, 0xFF, 0, 0xC0], (4, 1)).as_deref(),
            Some("B4")
        );
        assert_eq!(
            r.formula(&[0x17, 2, 1, 0x2D, 0x4E, 0x87, 0x65], (0, 0))
                .as_deref(),
            Some("\"中文\"")
        );
        assert_eq!(
            r.formula(&[0x1E, 1, 0, 0x1E, 2, 0, 0x41, 27, 0], (0, 0))
                .as_deref(),
            Some("ROUND(1,2)")
        );
    }

    #[test]
    fn links_point_to_the_web_or_a_place() {
        let wide = |s: &str| -> Vec<u8> {
            let s = format!("{s}\0");
            s.encode_utf16().flat_map(u16::to_le_bytes).collect()
        };
        let text = |s: &str| {
            let b = wide(s);
            [((b.len() / 2) as u32).to_le_bytes().to_vec(), b].concat()
        };
        let head = |flags: u32| [2u32.to_le_bytes(), flags.to_le_bytes()].concat();
        let url = [
            0xE0, 0xC9, 0xEA, 0x79, 0xF9, 0xBA, 0xCE, 0x11, 0x8C, 0x82, 0, 0xAA, 0, 0x4B, 0xA9,
            0x0B,
        ];
        let to = wide("https://a.b/?x=1&y=2");
        let d = [
            head(0x1F),
            text("显示的字"),
            url.to_vec(),
            (to.len() as u32).to_le_bytes().to_vec(),
            to,
            text("节"),
        ]
        .concat();
        assert_eq!(
            address(&d).as_deref(),
            Some("web=\"https://a.b/?x=1&amp;y=2\" location=\"节\"")
        );
        let d = [head(8), text("'表 1'!A1")].concat();
        assert_eq!(address(&d).as_deref(), Some("location=\"'表 1'!A1\""));
        // 本机文件；写了一半的。
        let d = [head(1), vec![3; 16], vec![0; 30]].concat();
        assert_eq!(address(&d), None);
        assert_eq!(address(&head(8)), None);
    }

    #[test]
    fn small_numbers() {
        assert_eq!(rk(0x3FF0_0000), 1.0);
        assert_eq!(rk((123 << 2) | 3), 1.23);
        assert_eq!(rk(((-5i32) << 2) as u32 | 2), -5.0);
    }

    #[test]
    fn strings_across_records() {
        // 前两个字在第一段，后一个字在第二段，第二段改成单字节。
        let a = [3u8, 0, 1, 0x2D, 0x4E, 0x87, 0x65];
        let b = [0u8, b'!'];
        let mut s = Segments {
            list: vec![&a, &b],
            n: 0,
            at: 0,
        };
        assert_eq!(s.string().map(|w| w.text).as_deref(), Some("中文!"));
    }
}
