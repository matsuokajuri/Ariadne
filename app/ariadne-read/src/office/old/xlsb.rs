//! .xlsb：外壳和 .xlsx 一样是一包零件，只是工作簿、样式、格子这些零件用二进制记录（BIFF12）写成。
//!
//! 把二进制的零件换成同样意思的 XML 放回原处，其余的（图形、图表、主题、关系）本来就是 XML，不动。
//! 记录的含义是拿 Excel 存出来的 .xlsb 和 .xlsx 一条条对出来的。

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use super::tokens::{Age, Reader, Shelf, fault, rk};
use super::xls::{LINES, PATTERNS};
use super::{NS, codepage, f64_at, literal, u8_at, u16_at, u32_at, wide};
use crate::office::grid::letters;
use crate::office::xml::{Package, escape};

/// 一条记录：编号、内容。
type R<'a> = (u16, &'a [u8]);

/// 编号一两个字节，长度最多四个字节，每个字节七位。
fn records(d: &[u8]) -> impl Iterator<Item = R<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let mut id = u16::from(u8_at(d, at)?);
        at += 1;
        if id & 0x80 != 0 {
            id = id & 0x7F | u16::from(u8_at(d, at)? & 0x7F) << 7;
            at += 1;
        }
        let mut len = 0;
        for k in 0..4 {
            let b = u8_at(d, at)?;
            at += 1;
            len |= usize::from(b & 0x7F) << (7 * k);
            if b & 0x80 == 0 {
                break;
            }
        }
        let end = at.checked_add(len)?.min(d.len());
        let body = &d[at..end];
        at = end;
        Some((id, body))
    })
}

/// 从头往后读一条记录。
#[derive(Clone, Copy)]
pub(super) struct Cur<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Cur<'a> {
    pub(super) fn new(d: &'a [u8], at: usize) -> Self {
        Cur { d, at }
    }

    pub(super) fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.d.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(b)
    }

    pub(super) fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub(super) fn u16(&mut self) -> Option<u16> {
        self.take(2).and_then(|b| u16_at(b, 0))
    }

    pub(super) fn u32(&mut self) -> Option<u32> {
        self.take(4).and_then(|b| u32_at(b, 0))
    }

    pub(super) fn f64(&mut self) -> Option<f64> {
        self.take(8).and_then(|b| f64_at(b, 0))
    }

    /// 字数占四个字节的字符串；写着全 F 的是没有。
    pub(super) fn string(&mut self) -> Option<String> {
        self.maybe().map(Option::unwrap_or_default)
    }

    pub(super) fn maybe(&mut self) -> Option<Option<String>> {
        let n = self.u32()?;
        if n == u32::MAX {
            return Some(None);
        }
        let b = self.take((n as usize).checked_mul(2)?)?;
        Some(Some(wide(b)))
    }

    /// 四个数围成的一片：行、行、列、列。
    pub(super) fn rect(&mut self) -> Option<[u32; 4]> {
        Some([self.u32()?, self.u32()?, self.u32()?, self.u32()?])
    }

    pub(super) fn rects(&mut self) -> Option<Vec<[u32; 4]>> {
        let n = self.u32()?;
        (0..n.min(1 << 16)).map(|_| self.rect()).collect()
    }

    /// 一条公式：长度、记号、后面跟着的数据。
    pub(super) fn tokens(&mut self) -> Option<(&'a [u8], &'a [u8])> {
        let n = self.u32()? as usize;
        let f = self.take(n)?;
        let n = self.u32()? as usize;
        Some((f, self.take(n)?))
    }

    /// 扩展记录开头的公式：标记、两个长度，然后才是内容。
    pub(super) fn tokens14(&mut self) -> Option<(&'a [u8], &'a [u8])> {
        self.u32()?;
        let (n, m) = (self.u32()? as usize, self.u32()? as usize);
        Some((self.take(n)?, self.take(m)?))
    }
}

pub(super) fn area([r0, r1, c0, c1]: [u32; 4]) -> String {
    let one = |r: u32, c: u32| format!("{}{}", letters(c), u64::from(r) + 1);
    if r0 == r1 && c0 == c1 {
        one(r0, c0)
    } else {
        format!("{}:{}", one(r0, c0), one(r1, c1))
    }
}

fn areas(v: &[[u32; 4]]) -> String {
    let v: Vec<String> = v.iter().map(|a| area(*a)).collect();
    v.join(" ")
}

/// 颜色写成属性；自动的没有。
fn color(d: &[u8]) -> Option<String> {
    let tint = f64::from(u16_at(d, 2)? as i16) / 32767.0;
    let base = match u8_at(d, 0)? >> 1 {
        1 => format!("indexed=\"{}\"", d[1]),
        2 => {
            let c = d.get(4..8)?;
            format!("rgb=\"{:02X}{:02X}{:02X}{:02X}\"", c[3], c[0], c[1], c[2])
        }
        3 => format!("theme=\"{}\"", d[1]),
        _ => return None,
    };
    Some(if tint == 0.0 {
        base
    } else {
        format!("{base} tint=\"{tint}\"")
    })
}

fn colored(name: &str, d: &[u8]) -> String {
    color(d).map_or_else(String::new, |c| format!("<{name} {c}/>"))
}

fn flag(on: bool) -> u8 {
    u8::from(on)
}

// ---- 样式 ----

/// 字体的各条属性，文字里夹的字体也用它。
fn font(d: &[u8]) -> Option<String> {
    let s = |i: usize| u16_at(d, i);
    let mut out = String::new();
    let name = Cur::new(d, 21).string()?;
    let _ = write!(
        out,
        "<name val=\"{}\"/><sz val=\"{}\"/>",
        escape(&name),
        f64::from(s(0)?) / 20.0
    );
    if s(4)? >= 600 {
        out.push_str("<b/>");
    }
    if s(2)? & 2 != 0 {
        out.push_str("<i/>");
    }
    if s(2)? & 8 != 0 {
        out.push_str("<strike/>");
    }
    out.push_str(super::look::under(u8_at(d, 8)?));
    match s(6)? {
        1 => out.push_str("<vertAlign val=\"superscript\"/>"),
        2 => out.push_str("<vertAlign val=\"subscript\"/>"),
        _ => {}
    }
    out.push_str(&colored("color", d.get(12..20)?));
    Some(out)
}

fn fill(d: &[u8]) -> Option<String> {
    let kind = u32_at(d, 0)? as usize;
    if kind != 0x28 {
        return Some(format!(
            "<fill><patternFill patternType=\"{}\">{}{}</patternFill></fill>",
            PATTERNS.get(kind).copied().unwrap_or("solid"),
            colored("fgColor", d.get(4..12)?),
            colored("bgColor", d.get(12..20)?)
        ));
    }
    let mut c = Cur::new(d, 20);
    let kind = if c.u32()? == 1 { "path" } else { "linear" };
    let degree = c.f64()?;
    c.take(32)?;
    let mut out = format!("<fill><gradientFill type=\"{kind}\" degree=\"{degree}\">");
    for _ in 0..c.u32()?.min(256) {
        let color = colored("color", c.take(8)?);
        let _ = write!(out, "<stop position=\"{}\">{color}</stop>", c.f64()?);
    }
    out.push_str("</gradientFill></fill>");
    Some(out)
}

/// 一边的线：样子占头一个或头两个字节，颜色另给。
fn line(name: &str, style: u16, c: &[u8]) -> String {
    match LINES.get(usize::from(style)) {
        Some(s) if style > 0 => {
            format!("<{name} style=\"{s}\">{}</{name}>", colored("color", c))
        }
        _ => String::new(),
    }
}

fn border(d: &[u8]) -> Option<String> {
    let f = u8_at(d, 0)?;
    let mut out = format!(
        "<border diagonalDown=\"{}\" diagonalUp=\"{}\">",
        f & 1,
        f >> 1 & 1
    );
    for (i, name) in ["top", "bottom", "left", "right", "diagonal"]
        .into_iter()
        .enumerate()
    {
        let one = d.get(1 + i * 10..11 + i * 10)?;
        out.push_str(&line(name, one[0].into(), &one[2..]));
    }
    out.push_str("</border>");
    Some(out)
}

fn xf(d: &[u8]) -> Option<String> {
    let s = |i: usize| u16_at(d, i);
    let f = s(12)?;
    let across = [
        "general",
        "left",
        "center",
        "right",
        "fill",
        "justify",
        "centerContinuous",
        "distributed",
    ][usize::from(f & 7)];
    let down = ["top", "center", "bottom", "justify", "distributed"]
        .get(usize::from(f >> 3 & 7))
        .copied()
        .unwrap_or("bottom");
    Some(format!(
        "<xf numFmtId=\"{}\" fontId=\"{}\" fillId=\"{}\" borderId=\"{}\"><alignment horizontal=\"{across}\" vertical=\"{down}\" wrapText=\"{}\" shrinkToFit=\"{}\" textRotation=\"{}\" indent=\"{}\"/></xf>",
        s(2)?,
        s(4)?,
        s(6)?,
        s(8)?,
        f >> 6 & 1,
        f >> 8 & 1,
        u8_at(d, 10)?,
        u8_at(d, 11)?
    ))
}

fn number_format(id: u16, code: &str) -> String {
    format!(
        "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
        escape(code)
    )
}

/// 条件格式、表格样式带来的改动：一串“编号、长度、内容”。
pub(super) fn dxf(d: &[u8]) -> Option<String> {
    let mut c = Cur::new(d, 4);
    let (mut font, mut fill, mut border) = <(String, String, String)>::default();
    let mut number = u16::MAX;
    let mut form = None;
    let mut stops = String::new();
    let put = |s: &mut String, t: String| s.push_str(&t);
    let mut pattern: Option<&str> = None;
    for _ in 0..c.u16()? {
        let (kind, len) = (c.u16()?, usize::from(c.u16()?));
        let v = c.take(len.checked_sub(4)?)?;
        let on = |name: &str| format!("<{name} val=\"{}\"/>", flag(v.first() != Some(&0)));
        match kind {
            0 => pattern = PATTERNS.get(usize::from(u8_at(v, 0)?)).copied(),
            1 => put(&mut fill, colored("fgColor", v)),
            2 => put(&mut fill, colored("bgColor", v)),
            4 => {
                // 渐变的一档：序号、位置、颜色。
                if let (Some(at), Some(c)) = (f64_at(v, 2), v.get(10..18)) {
                    let c = colored("color", c);
                    let _ = write!(stops, "<stop position=\"{at}\">{c}</stop>");
                }
            }
            5 => put(&mut font, colored("color", v)),
            6..=9 | 11 | 12 if v.len() >= 10 => {
                let name = match kind {
                    6 => "top",
                    7 => "bottom",
                    8 => "left",
                    9 => "right",
                    11 => "vertical",
                    _ => "horizontal",
                };
                put(&mut border, line(name, u16_at(v, 8)?, v));
            }
            25 => put(
                &mut font,
                format!("<b val=\"{}\"/>", flag(u16_at(v, 0)? >= 600)),
            ),
            26 => put(
                &mut font,
                if u16_at(v, 0)? == 0 {
                    "<u val=\"none\"/>".into()
                } else {
                    super::look::under(u16_at(v, 0)? as u8).into()
                },
            ),
            28 => put(&mut font, on("i")),
            29 => put(&mut font, on("strike")),
            // 数字格式的写法和编号分成两项。
            38 => {
                let n = usize::from(u16_at(v, 0)?);
                form = Some(escape(&wide(v.get(2..2 + n * 2)?)));
            }
            41 => number = u16_at(v, 0)?,
            _ => {}
        }
    }
    let mut out = String::from("<dxf>");
    if !font.is_empty() {
        let _ = write!(out, "<font>{font}</font>");
    }
    if form.is_some() || number != u16::MAX {
        let form = form.map_or_else(String::new, |f| format!(" formatCode=\"{f}\""));
        let _ = write!(out, "<numFmt numFmtId=\"{number}\"{form}/>");
    }
    if !stops.is_empty() {
        let _ = write!(out, "<fill><gradientFill>{stops}</gradientFill></fill>");
    } else if !fill.is_empty() || pattern.is_some() {
        let kind = pattern.map_or_else(String::new, |p| format!(" patternType=\"{p}\""));
        let _ = write!(out, "<fill><patternFill{kind}>{fill}</patternFill></fill>");
    }
    if !border.is_empty() {
        let _ = write!(out, "<border>{border}</border>");
    }
    out.push_str("</dxf>");
    Some(out)
}

/// 表格样式管着的几个部位。
pub(super) const STYLED: [&str; 28] = [
    "wholeTable",
    "headerRow",
    "totalRow",
    "firstColumn",
    "lastColumn",
    "firstRowStripe",
    "secondRowStripe",
    "firstColumnStripe",
    "secondColumnStripe",
    "firstHeaderCell",
    "lastHeaderCell",
    "firstTotalCell",
    "lastTotalCell",
    "firstSubtotalColumn",
    "secondSubtotalColumn",
    "thirdSubtotalColumn",
    "firstSubtotalRow",
    "secondSubtotalRow",
    "thirdSubtotalRow",
    "blankRow",
    "firstColumnSubheading",
    "secondColumnSubheading",
    "thirdColumnSubheading",
    "firstRowSubheading",
    "secondRowSubheading",
    "thirdRowSubheading",
    "pageFieldLabels",
    "pageFieldValues",
];

/// 样式表，和每种字体的写法（文字里夹的字体要用）。
fn styles(d: &[u8]) -> (String, Vec<String>) {
    let mut fonts = Vec::new();
    let (mut codes, mut fills, mut borders, mut xfs, mut dxfs, mut looks, mut palette) =
        <(String, String, String, String, String, String, String)>::default();
    let mut default = String::new();
    let mut cells = false;
    let mut colors = false;
    for (id, d) in records(d) {
        let whole = |s: Option<String>, empty: &str| s.unwrap_or_else(|| empty.to_owned());
        match id {
            44 => {
                let mut c = Cur::new(d, 0);
                if let (Some(id), Some(code)) = (c.u16(), c.string()) {
                    codes.push_str(&number_format(id, &code));
                }
            }
            43 => fonts.push(font(d).unwrap_or_default()),
            45 => fills.push_str(&whole(fill(d), "<fill/>")),
            46 => borders.push_str(&whole(border(d), "<border/>")),
            617 => cells = true,
            618 => cells = false,
            47 if cells => xfs.push_str(&whole(xf(d), "<xf/>")),
            507 => dxfs.push_str(&whole(dxf(d), "<dxf/>")),
            508 => {
                default = Cur::new(d, 4).string().unwrap_or_default();
            }
            510 => {
                let name = Cur::new(d, 6).string().unwrap_or_default();
                let _ = write!(looks, "<tableStyle name=\"{}\">", escape(&name));
            }
            511 => looks.push_str("</tableStyle>"),
            512 => {
                let kind = u32_at(d, 0).and_then(|i| STYLED.get(i as usize));
                if let (Some(kind), Some(size), Some(dxf)) = (kind, u32_at(d, 4), u32_at(d, 8)) {
                    let _ = write!(
                        looks,
                        "<tableStyleElement type=\"{kind}\" size=\"{size}\" dxfId=\"{dxf}\"/>"
                    );
                }
            }
            565 => colors = true,
            566 => colors = false,
            475 if colors && d.len() >= 3 => {
                let _ = write!(
                    palette,
                    "<rgbColor rgb=\"FF{:02X}{:02X}{:02X}\"/>",
                    d[0], d[1], d[2]
                );
            }
            _ => {}
        }
    }
    let default = if default.is_empty() {
        String::new()
    } else {
        format!(" defaultTableStyle=\"{}\"", escape(&default))
    };
    let listed: String = fonts.iter().map(|f| format!("<font>{f}</font>")).collect();
    (
        format!(
            "<styleSheet><numFmts>{codes}</numFmts><fonts>{listed}</fonts><fills>{fills}</fills><borders>{borders}</borders><cellXfs>{xfs}</cellXfs><dxfs>{dxfs}</dxfs><tableStyles{default}>{looks}</tableStyles><colors><indexedColors>{palette}</indexedColors></colors></styleSheet>"
        ),
        fonts,
    )
}

// ---- 文字 ----

/// 可能有几种字体的文字，写成 `<r>` 或者一整段 `<t>`。
fn rich(d: &[u8], fonts: &[String]) -> Option<String> {
    let mut c = Cur::new(d, 0);
    let flags = c.u8()?;
    let n = c.u32()? as usize;
    let units: Vec<u16> = c
        .take(n.checked_mul(2)?)?
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let part = |a: usize, b: usize| {
        let s = String::from_utf16_lossy(units.get(a..b).unwrap_or(&[]));
        format!("<t xml:space=\"preserve\">{}</t>", literal(&s))
    };
    if flags & 1 == 0 {
        return Some(part(0, n));
    }
    let mut runs: Vec<(usize, Option<&String>)> = vec![(0, None)];
    for _ in 0..c.u32()? {
        let (Some(at), Some(f)) = (c.u16(), c.u16()) else {
            break;
        };
        let at = usize::from(at).min(n);
        if runs.last().is_some_and(|r| r.0 >= at) {
            runs.pop();
        }
        runs.push((at, fonts.get(usize::from(f))));
    }
    let mut out = String::new();
    for (i, (at, font)) in runs.iter().enumerate() {
        let end = runs.get(i + 1).map_or(n, |r| r.0);
        if end <= *at {
            continue;
        }
        let look = font.map_or_else(String::new, |f| format!("<rPr>{f}</rPr>"));
        let _ = write!(out, "<r>{look}{}</r>", part(*at, end));
    }
    Some(out)
}

fn strings(d: &[u8], fonts: &[String]) -> String {
    let mut out = String::from("<sst>");
    for (_, d) in records(d).filter(|r| r.0 == 19) {
        let _ = write!(out, "<si>{}</si>", rich(d, fonts).unwrap_or_default());
    }
    out.push_str("</sst>");
    out
}

// ---- 一张表 ----

struct Sheet<'a> {
    r: &'a Reader,
    fonts: &'a [String],
    /// 几格共用的公式：第几组。
    groups: HashMap<(u32, u32), u32>,
}

impl Sheet<'_> {
    fn text(&self, t: Option<(&[u8], &[u8])>, home: (u32, u32)) -> Option<String> {
        let (f, more) = t?;
        let text = self.r.formula(f, more, home)?;
        Some(escape(&text))
    }

    /// 格子的公式。几格共用的，公式写在下一条记录 `next` 里。
    fn written(&mut self, d: &[u8], at: usize, here: (u32, u32), next: Option<R<'_>>) -> String {
        let Some((f, more)) = Cur::new(d, at).tokens() else {
            return String::new();
        };
        if f.first() != Some(&1) {
            return self
                .text(Some((f, more)), (0, 0))
                .map_or_else(String::new, |t| format!("<f>{t}</f>"));
        }
        if let Some((id @ (426 | 427), d)) = next {
            let mut c = Cur::new(d, 0);
            let Some(rect) = c.rect() else {
                return String::new();
            };
            if id == 426 {
                c.u8();
                return self.text(c.tokens(), (0, 0)).map_or_else(String::new, |t| {
                    format!("<f t=\"array\" ref=\"{}\">{t}</f>", area(rect))
                });
            }
            let Some(t) = self.text(c.tokens(), here) else {
                return String::new();
            };
            let n = self.groups.len() as u32;
            self.groups.insert((rect[0], rect[2]), n);
            self.groups.insert(here, n);
            return format!("<f t=\"shared\" si=\"{n}\">{t}</f>");
        }
        let key = u32_at(f, 1).zip(u32_at(more, 0));
        match key.and_then(|k| self.groups.get(&k)) {
            Some(n) => format!("<f t=\"shared\" si=\"{n}\"/>"),
            None => String::new(),
        }
    }

    /// 一个格子。
    fn cell(&mut self, row: u32, id: u16, d: &[u8], next: Option<R<'_>>) -> Option<String> {
        let col = u32_at(d, 0)?;
        let style = u32_at(d, 4)? & 0xFF_FFFF;
        let v = |t: &str| format!("<v>{t}</v>");
        let mut f = String::new();
        let (kind, body) = match id {
            2 => ("", v(&rk(u32_at(d, 8)?).to_string())),
            3 | 11 => ("e", v(fault(u8_at(d, 8)?))),
            4 | 10 => ("b", v(if u8_at(d, 8)? != 0 { "1" } else { "0" })),
            5 | 9 => ("", v(&f64_at(d, 8)?.to_string())),
            6 | 8 => ("str", v(&literal(&Cur::new(d, 8).string()?))),
            7 => ("s", v(&u32_at(d, 8)?.to_string())),
            62 => (
                "inlineStr",
                format!("<is>{}</is>", rich(d.get(8..)?, self.fonts)?),
            ),
            _ => ("", String::new()),
        };
        // 公式跟在结果后面，隔着两个字节的标记。
        let after = match id {
            8 => Some(14 + 2 * u32_at(d, 8)? as usize),
            9 => Some(18),
            10 | 11 => Some(11),
            _ => None,
        };
        if let Some(at) = after {
            f = self.written(d, at, (row, col), next);
        }
        let kind = if kind.is_empty() {
            String::new()
        } else {
            format!(" t=\"{kind}\"")
        };
        Some(format!(
            "<c r=\"{}{}\" s=\"{style}\"{kind}>{f}{body}</c>",
            letters(col),
            u64::from(row) + 1
        ))
    }

    /// 界限：最小、最大、一个数、百分之几、公式。
    fn bound(&self, d: &[u8], home: (u32, u32), new: bool) -> Option<String> {
        let mut c = Cur::new(d, 0);
        let mut own = None;
        if new && c.u32()? & 4 != 0 {
            for _ in 0..c.u32()? {
                own = Some(c.tokens14()?);
            }
        }
        let kind = c.u32()?;
        let v = c.f64()?;
        c.u32()?;
        let gte = c.u32()?;
        let n = c.u32()? as usize;
        let own = own.or_else(|| (!new && n > 0).then(|| c.tokens()).flatten());
        let name = match kind {
            1 => "num",
            2 => "min",
            3 => "max",
            4 => "percent",
            5 => "percentile",
            7 => "formula",
            8 => "autoMin",
            9 => "autoMax",
            _ => return None,
        };
        let v = self.text(own, home).unwrap_or_else(|| v.to_string());
        Some(format!(
            "<cfvo type=\"{name}\" val=\"{v}\" gte=\"{}\"/>",
            // 只有图标分档才写这一项。
            flag(gte != 0)
        ))
    }

    /// 条件格式的一条：属性，和里面的公式。
    fn rule(&self, mut c: Cur<'_>, home: (u32, u32), new: bool) -> Option<String> {
        let mut formulas = String::new();
        if new && c.u32()? & 4 != 0 {
            for _ in 0..c.u32()? {
                if let Some(t) = self.text(Some(c.tokens14()?), home) {
                    let _ = write!(formulas, "<formula>{t}</formula>");
                }
            }
        }
        let (kind, template, dxf, order) = (c.u32()?, c.u32()?, c.u32()?, c.u32()?);
        let param = c.u32()?;
        c.take(8)?;
        let flags = c.u16()?;
        let mut text = None;
        if !new {
            let sizes = [c.u32()?, c.u32()?, c.u32()?];
            text = c.maybe()?;
            for _ in sizes.iter().filter(|n| **n > 0) {
                if let Some(t) = self.text(c.tokens(), home) {
                    let _ = write!(formulas, "<formula>{t}</formula>");
                }
            }
        }
        let average = |equal: bool| {
            format!(
                "aboveAverage\" aboveAverage=\"{}\" equalAverage=\"{}\" stdDev=\"{param}",
                flags >> 2 & 1,
                flag(equal)
            )
        };
        let kind = match (kind, template) {
            (1, _) => {
                let ops = [
                    "between",
                    "notBetween",
                    "equal",
                    "notEqual",
                    "greaterThan",
                    "lessThan",
                    "greaterThanOrEqual",
                    "lessThanOrEqual",
                ];
                let op = ops.get((param as usize).checked_sub(1)?)?;
                format!("cellIs\" operator=\"{op}")
            }
            (2, 8) => ["containsText", "notContainsText", "beginsWith", "endsWith"]
                .get(param as usize)
                .copied()
                .unwrap_or("expression")
                .into(),
            (2, 9) => "containsBlanks".into(),
            (2, 10) => "notContainsBlanks".into(),
            (2, 11) => "containsErrors".into(),
            (2, 12) => "notContainsErrors".into(),
            (2, 25 | 26) => average(false),
            (2, 29 | 30) => average(true),
            (2, 27) => "duplicateValues".into(),
            (2, 7) => "uniqueValues".into(),
            (2, _) => "expression".into(),
            (3, _) => "colorScale".into(),
            (4, _) => "dataBar".into(),
            (5, _) => format!(
                "top10\" rank=\"{param}\" bottom=\"{}\" percent=\"{}",
                flags >> 3 & 1,
                flags >> 4 & 1
            ),
            (6, _) => "iconSet".into(),
            _ => return None,
        };
        let mut out = format!("<cfRule type=\"{kind}\" stopIfTrue=\"{}\"", flags >> 1 & 1);
        if order != u32::MAX {
            let _ = write!(out, " priority=\"{order}\"");
        }
        if dxf != u32::MAX && !new {
            let _ = write!(out, " dxfId=\"{dxf}\"");
        }
        if let Some(t) = text {
            let _ = write!(out, " text=\"{}\"", escape(&t));
        }
        // 扩展里的规则末尾有编号，和老写法的那条对上。
        if let Some(g) =
            c.d.len()
                .checked_sub(20)
                .filter(|_| new)
                .and_then(|a| c.d.get(a..a + 16))
        {
            let _ = write!(out, " id=\"{}\"", guid(g));
        }
        let _ = write!(out, ">{formulas}");
        Some(out)
    }
}

fn guid(b: &[u8]) -> String {
    b.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 图标的种类。
fn icons(i: u32) -> &'static str {
    [
        "3Arrows",
        "3ArrowsGray",
        "3Flags",
        "3TrafficLights1",
        "3TrafficLights2",
        "3Signs",
        "3Symbols",
        "3Symbols2",
        "4Arrows",
        "4ArrowsGray",
        "4RedToBlack",
        "4Rating",
        "4TrafficLights",
        "5Arrows",
        "5ArrowsGray",
        "5Rating",
        "5Quarters",
        "3Stars",
        "3Triangles",
        "5Boxes",
    ]
    .get(i as usize)
    .copied()
    .unwrap_or("NoIcons")
}

pub(super) fn icon_set(kind: u32, flags: u16) -> String {
    format!(
        "<iconSet iconSet=\"{}\" showValue=\"{}\" reverse=\"{}\">",
        icons(kind),
        flag(flags & 2 == 0),
        flags >> 2 & 1
    )
}

/// 迷你图的一组。
fn sparkline_group(d: &[u8]) -> Option<String> {
    let mut c = Cur::new(d, 4);
    let flags = c.u16()?;
    let mut inner = String::new();
    for name in [
        "colorSeries",
        "colorNegative",
        "colorAxis",
        "colorMarkers",
        "colorFirst",
        "colorLast",
        "colorHigh",
        "colorLow",
    ] {
        inner.push_str(&colored(name, c.take(8)?));
    }
    let (high, low) = (c.f64()?, c.f64()?);
    let weight = c.f64()?;
    let kind = match c.u32()? {
        1 => "column",
        2 => "stacked",
        _ => "line",
    };
    let mut out = format!(
        "<sparklineGroup type=\"{kind}\" lineWeight=\"{weight}\" displayEmptyCellsAs=\"{}\"",
        ["gap", "zero", "span", "gap"][usize::from(flags >> 1 & 3)]
    );
    for (i, name) in [
        (3, "markers"),
        (4, "high"),
        (5, "low"),
        (6, "first"),
        (7, "last"),
        (8, "negative"),
        (9, "displayXAxis"),
        (15, "rightToLeft"),
    ] {
        if flags >> i & 1 != 0 {
            let _ = write!(out, " {name}=\"1\"");
        }
    }
    // 上下限自己定的才写。
    if flags >> 11 & 15 == 0 && high > low {
        let _ = write!(out, " manualMax=\"{high}\" manualMin=\"{low}\"");
    }
    let _ = write!(out, ">{inner}<sparklines>");
    Some(out)
}

#[allow(clippy::too_many_lines, reason = "一种记录一段，拆开反而难对照")]
fn sheet(d: &[u8], r: &Reader, fonts: &[String]) -> String {
    let mut s = Sheet {
        r,
        fonts,
        groups: HashMap::new(),
    };
    let mut cells = String::with_capacity(d.len() * 2);
    let (mut view, mut pane, mut format) = <(String, String, String)>::default();
    let (mut cols, mut merges, mut rules) = <(String, String, String)>::default();
    let (mut links, mut parts, mut drawing) = <(String, String, String)>::default();
    let (mut newer, mut sparks) = <(String, String)>::default();
    let mut row = None;
    let mut usual = 0;
    let mut home = (0, 0);
    let mut spot = String::new();
    let mut looked = false;
    let mut tint = String::new();
    // 正写着的那条规则：开头已经写了，里面的还没收尾。
    let mut open = false;
    // 数据条的开头，和跟在后面的颜色。
    let mut bar: Option<(&[u8], Vec<String>)> = None;
    let mut all = records(d).peekable();
    while let Some((id, d)) = all.next() {
        let mut c = Cur::new(d, 0);
        match id {
            0 => {
                if row.is_some() {
                    cells.push_str("</row>");
                }
                let (Some(n), Some(style)) = (c.u32(), c.u32()) else {
                    continue;
                };
                row = Some(n);
                let (height, f) = (u16_at(d, 8).unwrap_or(0), u8_at(d, 11).unwrap_or(0));
                let _ = write!(cells, "<row r=\"{}\"", u64::from(n) + 1);
                if f & 0x20 != 0 || height != usual {
                    let _ = write!(cells, " ht=\"{}\"", f64::from(height) / 20.0);
                }
                if f & 0x10 != 0 {
                    cells.push_str(" hidden=\"1\"");
                }
                if f & 0x40 != 0 {
                    let _ = write!(cells, " s=\"{style}\" customFormat=\"1\"");
                }
                cells.push('>');
            }
            1..=11 | 62 => {
                if let Some(n) = row
                    && let Some(t) = s.cell(n, id, d, all.peek().copied())
                {
                    cells.push_str(&t);
                }
            }
            147 => {
                let c = d
                    .get(3..11)
                    .map_or_else(String::new, |c| colored("tabColor", c));
                if !c.is_empty() {
                    tint = format!("<sheetPr>{c}</sheetPr>");
                }
            }
            137 if !looked => {
                looked = true;
                let f = c.u16().unwrap_or(0);
                c.u32();
                view = format!(
                    " showFormulas=\"{}\" showGridLines=\"{}\" showZeros=\"{}\" rightToLeft=\"{}\" topLeftCell=\"{}\"",
                    f >> 1 & 1,
                    f >> 2 & 1,
                    f >> 4 & 1,
                    f >> 5 & 1,
                    c.u32()
                        .zip(c.u32())
                        .map_or_else(|| "A1".into(), |(r, c)| area([r, r, c, c]))
                );
            }
            151 if pane.is_empty() => {
                if let (Some(x), Some(y)) = (c.f64(), c.f64())
                    && u8_at(d, 28).unwrap_or(0) & 1 != 0
                {
                    pane = format!("<pane state=\"frozen\" xSplit=\"{x}\" ySplit=\"{y}\"/>");
                }
            }
            485 => {
                let width = c.u32().unwrap_or(u32::MAX);
                let (base, height) = (c.u16().unwrap_or(8), c.u16().unwrap_or(300));
                usual = height;
                if width != u32::MAX {
                    let _ = write!(format, " defaultColWidth=\"{}\"", f64::from(width) / 256.0);
                }
                let _ = write!(
                    format,
                    " baseColWidth=\"{base}\" defaultRowHeight=\"{}\" zeroHeight=\"{}\"",
                    f64::from(height) / 20.0,
                    c.u16().unwrap_or(0) >> 1 & 1
                );
            }
            60 => {
                if let (Some(a), Some(b), Some(w), Some(s), Some(f)) =
                    (c.u32(), c.u32(), c.u32(), c.u32(), c.u16())
                {
                    let _ = write!(
                        cols,
                        "<col min=\"{}\" max=\"{}\" width=\"{}\" style=\"{s}\" hidden=\"{}\"/>",
                        a.saturating_add(1),
                        b.saturating_add(1),
                        f64::from(w) / 256.0,
                        f & 1
                    );
                }
            }
            176 => {
                if let Some(a) = c.rect() {
                    let _ = write!(merges, "<mergeCell ref=\"{}\"/>", area(a));
                }
            }
            494 => {
                if let (Some(a), Some(id), Some(place)) = (c.rect(), c.string(), c.string()) {
                    let _ = write!(links, "<hyperlink ref=\"{}\"", area(a));
                    if !id.is_empty() {
                        let _ = write!(links, " r:id=\"{}\"", escape(&id));
                    }
                    let _ = write!(links, " location=\"{}\"/>", escape(&place));
                }
            }
            550 => {
                let id = c.string().unwrap_or_default();
                drawing = format!("<drawing r:id=\"{}\"/>", escape(&id));
            }
            661 => {
                let id = c.string().unwrap_or_default();
                let _ = write!(parts, "<tablePart r:id=\"{}\"/>", escape(&id));
            }
            // ---- 条件格式 ----
            461 => {
                c.take(8);
                let at = c.rects().unwrap_or_default();
                home = corner(&at);
                let _ = write!(rules, "<conditionalFormatting sqref=\"{}\">", areas(&at));
            }
            462 => rules.push_str("</conditionalFormatting>"),
            1046 => {
                // 开头是标记、几组范围、每组的标记和范围。
                c.take(12);
                let at = c.rects().unwrap_or_default();
                home = corner(&at);
                spot = areas(&at);
                newer.push_str("<conditionalFormatting>");
            }
            1047 => {
                let _ = write!(newer, "<sqref>{spot}</sqref></conditionalFormatting>");
            }
            463 | 1048 => {
                let new = id == 1048;
                if let Some(t) = s.rule(c, home, new) {
                    if new { &mut newer } else { &mut rules }.push_str(&t);
                    open = true;
                }
            }
            464 | 1049 if open => {
                if id == 1049 { &mut newer } else { &mut rules }.push_str("</cfRule>");
                open = false;
            }
            507 if open => {
                let own = d.get(4..).and_then(dxf);
                newer.push_str(&own.unwrap_or_default());
            }
            465 if open => {
                if let (Some(kind), Some(f)) = (c.u32(), c.u16()) {
                    rules.push_str(&icon_set(kind, f));
                }
            }
            466 if open => rules.push_str("</iconSet>"),
            1052 if open => {
                c.u32();
                if let (Some(kind), Some(f)) = (c.u32(), c.u16()) {
                    newer.push_str(&icon_set(kind, f));
                }
            }
            1155 if open => newer.push_str("</iconSet>"),
            1112 if open => {
                c.u32();
                if let (Some(kind), Some(i)) = (c.u32(), c.u32()) {
                    let _ = write!(
                        newer,
                        "<cfIcon iconSet=\"{}\" iconId=\"{i}\"/>",
                        icons(kind)
                    );
                }
            }
            467 if open && d.len() >= 3 => {
                // 10 和 90 是没改过的，有新写法时以新写法为准。
                let _ = write!(rules, "<dataBar showValue=\"{}\"", d[2]);
                if d[..2] != [10, 90] {
                    let _ = write!(rules, " minLength=\"{}\" maxLength=\"{}\"", d[0], d[1]);
                }
                rules.push('>');
            }
            468 if open => rules.push_str("</dataBar>"),
            1051 if open && d.len() >= 11 => {
                let f = d[9];
                let _ = write!(
                    newer,
                    "<dataBar minLength=\"{}\" maxLength=\"{}\" showValue=\"{}\" axisPosition=\"{}\" border=\"{}\" gradient=\"{}\" negativeBarColorSameAsPositive=\"{}\">",
                    d[4],
                    d[5],
                    d[6],
                    ["automatic", "middle", "none"]
                        .get(usize::from(d[8]))
                        .unwrap_or(&"automatic"),
                    f & 1,
                    f >> 1 & 1,
                    flag(f & 4 == 0)
                );
                bar = Some((d, Vec::new()));
            }
            1055 if open => {
                if let Some(b) = &mut bar {
                    b.1.push(d.get(4..).and_then(color).unwrap_or_default());
                }
            }
            1156 if open => {
                if let Some((d, found)) = bar.take() {
                    newer.push_str(&bar_colors(d, &found));
                }
                newer.push_str("</dataBar>");
            }
            469 if open => rules.push_str("<colorScale>"),
            470 if open => rules.push_str("</colorScale>"),
            564 if open => rules.push_str(&colored("color", d)),
            471 | 1050 if open => {
                let new = id == 1050;
                let t = s.bound(d, home, new).unwrap_or_default();
                if new { &mut newer } else { &mut rules }.push_str(&t);
            }
            1146 if open && d.len() >= 20 => {
                let _ = write!(rules, "<id>{}</id>", guid(&d[4..20]));
            }
            // ---- 迷你图 ----
            1041 => {
                open = false;
                if let Some(t) = sparkline_group(d) {
                    sparks.push_str(&t);
                    open = true;
                }
            }
            1042 if open => {
                sparks.push_str("</sparklines></sparklineGroup>");
                open = false;
            }
            1043 if open => {
                c.take(12);
                let at = c.rects().unwrap_or_default();
                let f = c.u32().and_then(|_| c.tokens14());
                if let Some(f) = s.text(f, (0, 0)) {
                    let _ = write!(
                        sparks,
                        "<sparkline><f>{f}</f><sqref>{}</sqref></sparkline>",
                        areas(&at)
                    );
                }
            }
            _ => {}
        }
    }
    if row.is_some() {
        cells.push_str("</row>");
    }
    format!(
        "<worksheet {NS}>{tint}<sheetViews><sheetView{view}>{pane}</sheetView></sheetViews><sheetFormatPr{format}/><cols>{cols}</cols><sheetData>{cells}</sheetData><mergeCells>{merges}</mergeCells>{rules}<hyperlinks>{links}</hyperlinks>{drawing}<tableParts>{parts}</tableParts><extLst><ext><conditionalFormattings>{newer}</conditionalFormattings><sparklineGroups>{sparks}</sparklineGroups></ext></extLst></worksheet>"
    )
}

fn corner(at: &[[u32; 4]]) -> (u32, u32) {
    (
        at.iter().map(|a| a[0]).min().unwrap_or(0),
        at.iter().map(|a| a[2]).min().unwrap_or(0),
    )
}

/// 数据条的几种颜色按次序排着，有哪几种看标记。
fn bar_colors(d: &[u8], found: &[String]) -> String {
    let f = d[9];
    let mut names = Vec::new();
    for (on, name) in [
        (f & 1 != 0, "borderColor"),
        (f & 4 != 0, "negativeFillColor"),
        (f & 8 != 0, "negativeBorderColor"),
        (d[8] != 2, "axisColor"),
    ] {
        if on {
            names.push(name);
        }
    }
    if found.len() > names.len() {
        names.insert(0, "fillColor");
    }
    let each = names.iter().zip(found).filter(|c| !c.1.is_empty());
    each.map(|(n, c)| format!("<{n} {c}/>")).collect()
}

// ---- 别的零件 ----

/// 套了表格的区域：编号、名字、各列，和写成的 XML。
fn table(d: &[u8]) -> Option<(u32, String, Vec<String>, String)> {
    let mut out = String::new();
    let (mut key, mut title, mut columns) = (0, String::new(), Vec::new());
    for (id, d) in records(d) {
        let mut c = Cur::new(d, 0);
        match id {
            343 => {
                let at = c.rect()?;
                c.u32()?;
                key = c.u32()?;
                let (head, foot) = (c.u32()?, c.u32()?);
                let mut c = Cur::new(d, 64);
                let name = c.maybe()?;
                title = c.maybe()?.or(name)?;
                let _ = write!(
                    out,
                    "<table ref=\"{}\" headerRowCount=\"{head}\" totalsRowCount=\"{foot}\" displayName=\"{}\"><tableColumns>",
                    area(at),
                    escape(&title)
                );
            }
            347 => {
                c.take(24)?;
                let name = c.maybe()?;
                let name = c.maybe()?.or(name).unwrap_or_default();
                let _ = write!(out, "<tableColumn name=\"{}\"/>", literal(&name));
                columns.push(name);
            }
            513 => {
                let f = c.u16()?;
                let _ = write!(
                    out,
                    "</tableColumns><tableStyleInfo showFirstColumn=\"{}\" showLastColumn=\"{}\" showRowStripes=\"{}\" showColumnStripes=\"{}\"",
                    f & 1,
                    f >> 1 & 1,
                    f >> 2 & 1,
                    f >> 3 & 1
                );
                if let Some(n) = c.maybe()?.filter(|n| !n.is_empty()) {
                    let _ = write!(out, " name=\"{}\"", escape(&n));
                }
                out.push_str("/></table>");
            }
            _ => {}
        }
    }
    if !out.ends_with("</table>") {
        out.push_str("</tableColumns></table>");
    }
    Some((key, title, columns, out))
}

/// 数据透视表只要知道在哪、什么样式、有没有总计。
fn pivot(d: &[u8]) -> Option<String> {
    let (mut head, mut body) = (String::new(), String::new());
    for (id, d) in records(d) {
        let mut c = Cur::new(d, 0);
        match id {
            280 => {
                let f = u8_at(d, 5)?;
                head = format!(
                    " rowGrandTotals=\"{}\" colGrandTotals=\"{}\"",
                    f >> 5 & 1,
                    f >> 6 & 1
                );
            }
            314 => {
                let at = c.rect()?;
                let (first, data, side) = (c.u32()?, c.u32()?, c.u32()?);
                let _ = write!(
                    body,
                    "<location ref=\"{}\" firstHeaderRow=\"{}\" firstDataRow=\"{}\" firstDataCol=\"{side}\"/>",
                    area(at),
                    first.saturating_sub(at[0]),
                    data.saturating_sub(at[0])
                );
            }
            513 => {
                let f = c.u16()?;
                let _ = write!(
                    body,
                    "<pivotTableStyleInfo name=\"{}\" showLastColumn=\"{}\" showRowStripes=\"{}\" showColStripes=\"{}\" showRowHeaders=\"{}\" showColHeaders=\"{}\"/>",
                    escape(&c.string()?),
                    f >> 1 & 1,
                    f >> 2 & 1,
                    f >> 3 & 1,
                    f >> 4 & 1,
                    f >> 5 & 1
                );
            }
            _ => {}
        }
    }
    Some(format!(
        "<pivotTableDefinition{head}>{body}</pivotTableDefinition>"
    ))
}

fn comments(d: &[u8], fonts: &[String]) -> String {
    let mut out = String::from("<comments><commentList>");
    let mut at = String::new();
    for (id, d) in records(d) {
        match id {
            635 => {
                at = Cur::new(d, 4).rect().map(area).unwrap_or_default();
            }
            637 => {
                let _ = write!(
                    out,
                    "<comment ref=\"{at}\"><text>{}</text></comment>",
                    rich(d, fonts).unwrap_or_default()
                );
            }
            _ => {}
        }
    }
    out.push_str("</commentList></comments>");
    out
}

/// 引用到的别的工作簿：有哪些表、取了哪些名字。
fn outside(pkg: &Package, path: &str) -> Shelf {
    let file = pkg.rels(path).file();
    let mut out = Shelf {
        title: file.map_or_else(String::new, |f| format!("[{f}]")),
        ..Shelf::default()
    };
    for (id, d) in records(&pkg.read(path).unwrap_or_default()) {
        let mut c = Cur::new(d, 0);
        match id {
            359 => {
                let n = c.u32().unwrap_or(0);
                out.sheets
                    .extend((0..n.min(1 << 16)).map_while(|_| c.string()));
            }
            577 => out.names.push(c.string().unwrap_or_default()),
            _ => {}
        }
    }
    out
}

/// 把二进制的零件都换成 XML；`main` 是工作簿那一份。
pub fn convert(pkg: &mut Package, main: &str) -> Option<()> {
    let rels = pkg.rels(main);
    let book = pkg.read(main)?;
    let mut r = Reader::new(Age::Twelve, codepage(1200));
    let mut sheets = String::new();
    let mut named = Vec::new();
    let mut paths = Vec::new();
    let mut old = false;
    for (id, d) in records(&book) {
        let mut c = Cur::new(d, 0);
        match id {
            153 => old = c.u32().unwrap_or(0) & 1 != 0,
            156 => {
                let state = c.u32()?;
                c.u32()?;
                let (Some(link), Some(name)) = (c.string(), c.string()) else {
                    continue;
                };
                let _ = write!(
                    sheets,
                    "<sheet name=\"{}\" state=\"{}\" r:id=\"{}\"/>",
                    escape(&name),
                    ["visible", "hidden", "veryHidden"][state.min(2) as usize],
                    escape(&link)
                );
                paths.extend(rels.target(&link).map(str::to_owned));
                r.sheets.push(name);
            }
            355 => {
                let link = c.string().unwrap_or_default();
                let shelf = rels.target(&link).map(|p| outside(pkg, p));
                r.shelves.push(shelf.unwrap_or_default());
            }
            357 | 358 => r.shelves.push(Shelf {
                own: true,
                ..Shelf::default()
            }),
            // 外加的函数那一套。
            667 => r.shelves.push(Shelf::default()),
            362 => r.learn(d),
            39 => {
                let mut c = Cur::new(d, 5);
                let (scope, name) = (c.u32()?, c.string()?);
                r.scopes.push(usize::try_from(scope as i32).ok());
                r.names.push(name);
                named.push(c.tokens());
            }
            _ => {}
        }
    }

    // 公式会按编号引用套了表格的区域，先都认识一遍。
    let mut made: BTreeMap<String, String> = BTreeMap::new();
    for path in &paths {
        for (path, kind) in pkg.rels(path).list() {
            if kind == "table"
                && let Some(t) = pkg.read(path).and_then(|d| table(&d))
            {
                r.tables.insert(t.0, (t.1, t.2));
                made.insert(path.to_owned(), t.3);
            }
        }
    }

    let mut fonts = Vec::new();
    if let Some(p) = rels.of("styles") {
        let (x, f) = styles(&pkg.read(p)?);
        made.insert(p.to_owned(), x);
        fonts = f;
    }
    if let Some(p) = rels.of("sharedStrings") {
        made.insert(p.to_owned(), strings(&pkg.read(p)?, &fonts));
    }
    let names: String = r
        .names
        .iter()
        .zip(&named)
        .filter_map(|(name, f)| {
            let (f, more) = (*f)?;
            let f = r.formula(f, more, (0, 0))?;
            Some(format!(
                "<definedName name=\"{}\">{}</definedName>",
                escape(name),
                escape(&f)
            ))
        })
        .collect();
    made.insert(
        main.to_owned(),
        format!(
            "<workbook {NS}><workbookPr date1904=\"{}\"/><sheets>{sheets}</sheets><definedNames>{names}</definedNames></workbook>",
            flag(old)
        ),
    );
    for path in &paths {
        for (part, kind) in pkg.rels(path).list() {
            let Some(d) = pkg.read(part).filter(|_| part.ends_with(".bin")) else {
                continue;
            };
            let x = match kind {
                "comments" => comments(&d, &fonts),
                "pivotTable" => pivot(&d).unwrap_or_default(),
                _ => continue,
            };
            made.insert(part.to_owned(), x);
        }
        if let Some(d) = pkg.read(path) {
            made.insert(path.clone(), sheet(&d, &r, &fonts));
        }
    }
    for (path, x) in made {
        pkg.put(&path, x.into_bytes());
    }
    Some(())
}
