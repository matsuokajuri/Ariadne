//! .xls 里的条件格式和表格样式。
//!
//! 老版本的条件只有“比大小”和“公式”两种，颜色只有 56 种。新版本存成 .xls 时，在后面另补了一份：
//! 准确的颜色、数据条、色阶、图标、前几名、高于平均，还有表格套的样式。有补的就用补的。

use std::collections::HashMap;
use std::fmt::Write as _;

use super::tokens::Reader;
use super::xls::{LINES, PATTERNS, full_color, gradient};
use super::xlsb::{Cur, STYLED, area, dxf, icon_set};
use super::{i16_at, u8_at, u16_at, u32_at};
use crate::office::xml::escape;

/// 一条规则。
struct Rule {
    /// 类型和跟着类型的属性。
    kind: String,
    order: u32,
    stop: bool,
    dxf: Option<String>,
    body: String,
}

/// 管着同一片格子的几条。
struct Group {
    id: u16,
    at: Vec<[u32; 4]>,
    rules: Vec<Rule>,
}

pub struct Rules<'g> {
    r: &'g Reader,
    groups: Vec<Group>,
    order: u32,
    /// 下一条新写法的规则归哪一片。
    next: Option<u16>,
}

fn rect(d: &[u8]) -> Option<[u32; 4]> {
    let n = |i: usize| Some(u32::from(u16_at(d, i)?));
    Some([n(0)?, n(2)?, n(4)?, n(6)?])
}

fn home(at: &[[u32; 4]]) -> (u32, u32) {
    (
        at.iter().map(|a| a[0]).min().unwrap_or(0),
        at.iter().map(|a| a[2]).min().unwrap_or(0),
    )
}

fn formula(t: &str) -> String {
    format!("<formula>{}</formula>", escape(t))
}

impl<'g> Rules<'g> {
    pub fn new(r: &'g Reader) -> Self {
        Self {
            r,
            groups: Vec::new(),
            order: 0,
            next: None,
        }
    }

    /// 看一条记录，不相干的不管。
    pub fn learn(&mut self, id: u16, d: &[u8]) {
        match id {
            0x1B0 => self.open(d),
            0x879 => self.open(d.get(12..).unwrap_or(&[])),
            0x1B1 => {
                self.order += 1;
                let order = self.order;
                if let Some(g) = self.groups.last_mut() {
                    // 看不懂的也占一个位置，后面补的按位置找。
                    let rule = old(self.r, d, home(&g.at), order).unwrap_or(Rule {
                        kind: String::new(),
                        order,
                        stop: false,
                        dxf: None,
                        body: String::new(),
                    });
                    g.rules.push(rule);
                }
            }
            0x87A => {
                let next = self.next.take();
                let g = match next {
                    Some(id) => self.groups.iter_mut().find(|g| g.id == id),
                    None => self.groups.last_mut(),
                };
                if let Some(g) = g
                    && let Some(rule) = new(self.r, d, home(&g.at))
                {
                    g.rules.push(rule);
                }
            }
            0x87B => {
                self.more(d);
            }
            _ => {}
        }
    }

    fn open(&mut self, d: &[u8]) {
        let list = d.get(14..).unwrap_or(&[]);
        self.groups.push(Group {
            id: u16_at(d, 2).unwrap_or(0) >> 1,
            at: list.chunks_exact(8).filter_map(rect).collect(),
            rules: Vec::new(),
        });
    }

    /// 给前面某一条补的：真正的类型、先后、颜色。
    fn more(&mut self, d: &[u8]) -> Option<()> {
        let mut c = Cur::new(d, 12);
        let (new, id) = (c.u32()? != 0, c.u16()?);
        if new {
            self.next = Some(id);
            return None;
        }
        let i = usize::from(c.u16()?);
        c.u8()?;
        let template = u16::from(c.u8()?);
        let (order, flags) = (c.u16()?, c.u8()?);
        let group = self.groups.iter_mut().find(|g| g.id == id)?;
        let rule = group.rules.get_mut(i)?;
        rule.order = order.into();
        rule.stop = flags & 2 != 0;
        if c.u8()? != 0 {
            rule.dxf = look_sized(&mut c)?;
        }
        let n = usize::from(c.u8()?);
        if let Some(kind) = special(template, c.take(n)?) {
            rule.kind = kind;
            rule.body.clear();
        }
        Some(())
    }

    /// 写成 `<conditionalFormatting>`，用到的改动接在 `dxfs` 后面。
    pub fn finish(self, dxfs: &mut String, count: &mut u32) -> String {
        let mut out = String::new();
        for g in &self.groups {
            let at: Vec<String> = g.at.iter().map(|a| area(*a)).collect();
            let _ = write!(out, "<conditionalFormatting sqref=\"{}\">", at.join(" "));
            for r in g.rules.iter().filter(|r| !r.kind.is_empty()) {
                let _ = write!(
                    out,
                    "<cfRule type=\"{} priority=\"{}\" stopIfTrue=\"{}\"",
                    r.kind,
                    r.order,
                    u8::from(r.stop)
                );
                if let Some(dxf) = &r.dxf {
                    let _ = write!(out, " dxfId=\"{count}\"");
                    dxfs.push_str(dxf);
                    *count += 1;
                }
                let _ = write!(out, ">{}</cfRule>", r.body);
            }
            out.push_str("</conditionalFormatting>");
        }
        out
    }
}

/// 下划线的种类。
pub fn under(kind: u8) -> &'static str {
    match kind {
        0 => "",
        2 => "<u val=\"double\"/>",
        0x21 => "<u val=\"singleAccounting\"/>",
        0x22 => "<u val=\"doubleAccounting\"/>",
        _ => "<u/>",
    }
}

/// “比大小”和“公式”两种。
fn plain(kind: u8, op: u8) -> Option<String> {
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
    Some(if kind == 1 {
        let op = ops.get(usize::from(op).checked_sub(1)?)?;
        format!("cellIs\" operator=\"{op}\"")
    } else if kind == 2 {
        "expression\"".into()
    } else {
        // 别的软件写坏的，Excel 也不理会。
        return None;
    })
}

/// 老写法里只是一条很长的公式，其实有自己名字的那些。
fn special(template: u16, p: &[u8]) -> Option<String> {
    let average = |above: u8, equal: u8| {
        format!(
            "aboveAverage\" aboveAverage=\"{above}\" equalAverage=\"{equal}\" stdDev=\"{}\"",
            u16_at(p, 0).unwrap_or(0)
        )
    };
    Some(match template {
        5 => {
            let f = u8_at(p, 0)?;
            format!(
                "top10\" rank=\"{}\" bottom=\"{}\" percent=\"{}\"",
                u16_at(p, 1)?,
                u8::from(f & 1 == 0),
                f >> 1 & 1
            )
        }
        7 => "uniqueValues\"".into(),
        27 => "duplicateValues\"".into(),
        25 => average(1, 0),
        26 => average(0, 0),
        29 => average(1, 1),
        30 => average(0, 1),
        _ => return None,
    })
}

/// 老写法的一条。
fn old(r: &Reader, d: &[u8], home: (u32, u32), order: u32) -> Option<Rule> {
    let mut c = Cur::new(d, 0);
    let (kind, op) = (c.u8()?, c.u8()?);
    let (n1, n2) = (usize::from(c.u16()?), usize::from(c.u16()?));
    let (dxf, used) = look(d.get(6..)?, None)?;
    c.take(used)?;
    let mut body = formula(&r.formula(c.take(n1)?, &[], home)?);
    if n2 > 0
        && let Some(t) = r.formula(c.take(n2)?, &[], home)
    {
        body += &formula(&t);
    }
    Some(Rule {
        kind: plain(kind, op)?,
        order,
        // 老格式里前面的条件满足了，后面的就不看了。
        stop: true,
        dxf: Some(dxf),
        body,
    })
}

/// 带着长度的一处改动；长度是零的后面空两个字节。
fn look_sized(c: &mut Cur<'_>) -> Option<Option<String>> {
    let n = c.u32()? as usize;
    if n == 0 {
        c.u16()?;
        return Some(None);
    }
    Some(Some(look(c.take(n)?, Some(n))?.0))
}

/// 新写法的一条。
fn new(r: &Reader, d: &[u8], home: (u32, u32)) -> Option<Rule> {
    let mut c = Cur::new(d, 12);
    let (kind, op) = (c.u8()?, c.u8()?);
    let sizes = [usize::from(c.u16()?), usize::from(c.u16()?)];
    let dxf = look_sized(&mut c)?;
    let mut body = String::new();
    for n in sizes.into_iter().filter(|n| *n > 0) {
        if let Some(t) = r.formula(c.take(n)?, &[], home) {
            body += &formula(&t);
        }
    }
    let n = c.u16()?;
    c.take(n.into())?;
    let (flags, order, template) = (c.u8()?, c.u16()?, c.u16()?);
    let n = usize::from(c.u8()?);
    let params = c.take(n)?;
    let name = match (kind, special(template, params)) {
        (3, _) => {
            body = scale(r, &mut c, home)?;
            "colorScale\"".into()
        }
        (4, _) => {
            body = bar(r, &mut c, home)?;
            "dataBar\"".into()
        }
        (6, _) => {
            body = icons(r, &mut c, home)?;
            "iconSet\"".into()
        }
        (_, Some(name)) => {
            body.clear();
            name
        }
        _ => plain(kind, op)?,
    };
    Some(Rule {
        kind: name,
        order: order.into(),
        stop: flags & 2 != 0,
        dxf,
        body,
    })
}

/// 一档的界限。
fn bound(r: &Reader, c: &mut Cur<'_>, home: (u32, u32)) -> Option<String> {
    let (kind, n) = (c.u8()?, c.u16()?);
    let name = match kind {
        1 => "num",
        2 => "min",
        3 => "max",
        4 => "percent",
        5 => "percentile",
        7 => "formula",
        _ => return None,
    };
    let v = if n > 0 {
        r.formula(c.take(n.into())?, &[], home)?
    } else if matches!(kind, 2 | 3) {
        String::new()
    } else {
        c.f64()?.to_string()
    };
    Some(format!("<cfvo type=\"{name}\" val=\"{}\"", escape(&v)))
}

/// 十六个字节的颜色。
fn tone(c: &mut Cur<'_>) -> Option<String> {
    let (kind, v, tint) = (c.u32()?, c.take(4)?, c.f64()?);
    let tint = if tint == 0.0 {
        String::new()
    } else {
        format!(" tint=\"{tint}\"")
    };
    let n = u32_at(v, 0)?;
    Some(match kind {
        1 => format!("<color indexed=\"{n}\"{tint}/>"),
        2 => format!(
            "<color rgb=\"FF{:02X}{:02X}{:02X}\"{tint}/>",
            v[0], v[1], v[2]
        ),
        3 => format!("<color theme=\"{n}\"{tint}/>"),
        _ => String::from("<color auto=\"1\"/>"),
    })
}

fn scale(r: &Reader, c: &mut Cur<'_>, home: (u32, u32)) -> Option<String> {
    c.take(3)?;
    let (bounds, colors) = (c.u8()?, c.u8()?);
    c.u8()?;
    let mut out = String::from("<colorScale>");
    for _ in 0..bounds {
        out += &bound(r, c, home)?;
        out += "/>";
        c.f64()?;
    }
    for _ in 0..colors {
        c.f64()?;
        out += &tone(c)?;
    }
    Some(out + "</colorScale>")
}

fn bar(r: &Reader, c: &mut Cur<'_>, home: (u32, u32)) -> Option<String> {
    c.take(3)?;
    let (flags, least, most) = (c.u8()?, c.u8()?, c.u8()?);
    let color = tone(c)?;
    let (low, high) = (bound(r, c, home)?, bound(r, c, home)?);
    Some(format!(
        "<dataBar minLength=\"{least}\" maxLength=\"{most}\" showValue=\"{}\">{low}/>{high}/>{color}</dataBar>",
        u8::from(flags & 2 == 0)
    ))
}

fn icons(r: &Reader, c: &mut Cur<'_>, home: (u32, u32)) -> Option<String> {
    c.take(3)?;
    let (n, kind, flags) = (c.u8()?, c.u8()?, u16::from(c.u8()?));
    let mut out = icon_set(kind.into(), (flags & 1) << 1 | flags & 4);
    for _ in 0..n {
        out += &bound(r, c, home)?;
        let _ = write!(out, " gte=\"{}\"/>", c.u8()?);
        c.u32()?;
    }
    Some(out + "</iconSet>")
}

/// 条件满足后改成什么样，和这一段的长度。`size` 是连后面准确的颜色一共多长，老记录里没有这部分。
fn look(d: &[u8], size: Option<usize>) -> Option<(String, usize)> {
    let flags = u32_at(d, 0)?;
    let mut at = 6;
    let mut number = String::new();
    if flags >> 25 & 1 != 0 {
        if u8_at(d, 4)? & 1 == 0 {
            number = format!("<numFmt numFmtId=\"{}\"/>", u8_at(d, at + 1)?);
            at += 2;
        } else {
            let mut c = Cur::new(d, at);
            let n = usize::from(c.u16()?);
            let (letters, wide) = (usize::from(c.u16()?), c.u8()? & 1 != 0);
            let b = c.take(letters << u8::from(wide))?;
            let code = if wide {
                super::wide(b)
            } else {
                b.iter().map(|b| char::from(*b)).collect()
            };
            number = format!(
                "<numFmt numFmtId=\"999\" formatCode=\"{}\"/>",
                escape(&code)
            );
            at += n;
        }
    }
    let mut font = None;
    let mut ink = None;
    if flags >> 26 & 1 != 0 {
        let f = d.get(at..at + 118)?;
        let mut out = String::new();
        let (style, weight, line, color) = (
            u32_at(f, 68)?,
            u16_at(f, 72)?,
            u8_at(f, 76)?,
            u32_at(f, 80)?,
        );
        let same = u32_at(f, 88)?;
        if same & 2 == 0 {
            let _ = write!(
                out,
                "<b val=\"{}\"/><i val=\"{}\"/>",
                u8::from(weight >= 600),
                style >> 1 & 1
            );
        }
        if same & 0x80 == 0 {
            let _ = write!(out, "<strike val=\"{}\"/>", style >> 7 & 1);
        }
        if u32_at(f, 96)? == 0 && line != 0 {
            out.push_str("<u/>");
        }
        ink = match color {
            0..64 => Some(format!("indexed=\"{color}\"")),
            0x7FFF => Some("auto=\"1\"".to_owned()),
            _ => None,
        };
        font = Some(out);
        at += 118;
    }
    if flags >> 27 & 1 != 0 {
        at += 8;
    }
    let mut sides = [const { None::<(usize, String)> }; 4];
    let edged = flags >> 28 & 1 != 0;
    if edged {
        let (a, b) = (u32_at(d, at)?, u32_at(d, at + 4)?);
        for (side, (bit, k, c)) in sides.iter_mut().zip([
            (10, a, a >> 16),
            (11, a >> 4, a >> 23),
            (12, a >> 8, b),
            (13, a >> 12, b >> 7),
        ]) {
            // 没有线也分两种：写明了没有，和没提。
            let unsaid = flags >> bit & 1 != 0;
            if k & 15 != 0 || !unsaid {
                *side = Some(((k & 15) as usize, format!("indexed=\"{}\"", c & 127)));
            }
        }
        at += 8;
    }
    let filled = flags >> 29 & 1 != 0;
    let (mut kind, mut front, mut back) = (None, None, None);
    let mut blend = None;
    if filled {
        let (p, c) = (u16_at(d, at)? >> 10, u16_at(d, at + 2)?);
        let has = |bit: u32| flags >> bit & 1 == 0;
        if has(16) && p > 1 {
            kind = PATTERNS.get(usize::from(p));
        }
        front = has(17).then(|| format!("indexed=\"{}\"", c & 127));
        back = has(18).then(|| format!("indexed=\"{}\"", c >> 7 & 127));
        at += 4;
    }
    if flags >> 30 & 1 != 0 {
        at += 2;
    }
    if let Some(size) = size {
        let mut c = Cur::new(d.get(..size)?, at + 6);
        for _ in 0..c.u16().unwrap_or(0) {
            let (Some(what), Some(n)) = (c.u16(), c.u16()) else {
                break;
            };
            let Some(v) = usize::from(n).checked_sub(4).and_then(|n| c.take(n)) else {
                break;
            };
            let color = full_color(v);
            let side = match what {
                4 => {
                    front = color;
                    continue;
                }
                5 => {
                    back = color;
                    continue;
                }
                6 => {
                    blend = gradient(v);
                    continue;
                }
                13 => {
                    ink = color;
                    continue;
                }
                9 => 0,
                10 => 1,
                7 => 2,
                8 => 3,
                _ => continue,
            };
            if let (Some(s), Some(c)) = (&mut sides[side], color) {
                s.1 = c;
            }
        }
        at = size;
    }
    let mut out = String::from("<dxf>");
    if font.is_some() || ink.is_some() {
        out += "<font>";
        out += &font.unwrap_or_default();
        if let Some(c) = ink {
            let _ = write!(out, "<color {c}/>");
        }
        out += "</font>";
    }
    out += &number;
    if let Some(g) = blend {
        let _ = write!(out, "<fill>{g}</fill>");
    } else if filled || front.is_some() || back.is_some() {
        let kind = kind.map_or_else(String::new, |k| format!(" patternType=\"{k}\""));
        let _ = write!(out, "<fill><patternFill{kind}>");
        for (name, c) in [("fgColor", front), ("bgColor", back)] {
            if let Some(c) = c {
                let _ = write!(out, "<{name} {c}/>");
            }
        }
        out += "</patternFill></fill>";
    }
    if edged {
        out += "<border>";
        for (name, side) in ["left", "right", "top", "bottom"].iter().zip(sides) {
            if let Some((k, c)) = side {
                let _ = write!(
                    out,
                    "<{name} style=\"{}\"><color {c}/></{name}>",
                    LINES.get(k)?
                );
            }
        }
        out += "</border>";
    }
    Some((out + "</dxf>", at))
}

// ---- 表格样式 ----

/// 自己定的表格样式：用到的改动、有几处、`<tableStyles>` 整段。
pub fn table_styles<'a>(all: impl Iterator<Item = (u16, &'a [u8])>) -> (String, u32, String) {
    let (mut dxfs, mut count) = (String::new(), 0);
    let mut out = String::new();
    let mut open = false;
    let mut start = String::from("<tableStyles>");
    for (id, d) in all {
        let mut c = Cur::new(d, 12);
        let mut take = || match id {
            0x88D => {
                dxfs += &dxf(d.get(12..)?).unwrap_or_else(|| "<dxf/>".into());
                count += 1;
                Some(())
            }
            0x88E => {
                c.u32()?;
                let (a, b) = (usize::from(c.u16()?), usize::from(c.u16()?));
                let (a, b) = (super::wide(c.take(a * 2)?), super::wide(c.take(b * 2)?));
                start = format!(
                    "<tableStyles defaultTableStyle=\"{}\" defaultPivotStyle=\"{}\">",
                    escape(&a),
                    escape(&b)
                );
                Some(())
            }
            0x88F => {
                c.take(6)?;
                let n = usize::from(c.u16()?);
                let name = super::wide(c.take(n * 2)?);
                if std::mem::replace(&mut open, true) {
                    out += "</tableStyle>";
                }
                let _ = write!(out, "<tableStyle name=\"{}\">", escape(&name));
                Some(())
            }
            0x890 if open => {
                let (kind, size, dxf) = (c.u32()?, c.u32()?, c.u32()?);
                let kind = STYLED.get(kind as usize)?;
                let _ = write!(
                    out,
                    "<tableStyleElement type=\"{kind}\" size=\"{size}\" dxfId=\"{dxf}\"/>"
                );
                Some(())
            }
            _ => None,
        };
        take();
    }
    if open {
        out += "</tableStyle>";
    }
    (dxfs, count, format!("{start}{out}</tableStyles>"))
}

/// 套了表格样式的区域，每片写成一个 `<table>`。
#[derive(Default)]
pub struct Tables {
    at: HashMap<u32, String>,
    pub found: Vec<String>,
}

impl Tables {
    pub fn learn(&mut self, r: &Reader, id: u16, d: &[u8]) -> Option<()> {
        match id {
            0x872 | 0x878 if u16_at(d, 12)? == 5 => {
                let n = usize::from(u16_at(d, 19)?);
                let at = rect(d.get(27..)?)?;
                let mut c = Cur::new(d, 27 + n * 8 + 4);
                let (key, head, foot) = (c.u32()?, c.u32()?, c.u32()?);
                let t = format!(
                    "<table ref=\"{}\" headerRowCount=\"{head}\" totalsRowCount=\"{foot}\">",
                    area(at)
                );
                self.at.insert(key, t);
            }
            0x877 if u16_at(d, 12)? == 1 => {
                let t = self.at.get(&u32_at(d, 14)?)?;
                let f = i16_at(d, 18)?;
                let (name, _) = r.string(d.get(20..)?, true)?;
                self.found.push(format!(
                    "{t}<tableStyleInfo showFirstColumn=\"{}\" showLastColumn=\"{}\" showRowStripes=\"{}\" showColumnStripes=\"{}\" name=\"{}\"/></table>",
                    f & 1,
                    f >> 1 & 1,
                    f >> 2 & 1,
                    f >> 3 & 1,
                    escape(&name)
                ));
            }
            _ => {}
        }
        Some(())
    }
}
