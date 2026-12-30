//! 图形窗口：每个图层换成一张图表，线型、颜色、坐标轴的范围照文件里写的。

use std::fmt::Write;

use super::file::{Layer, Mark, Window, f64_at, i16_at, u16_at, until_zero};
use super::{DAY_ZERO, Maker, NS, Place, Sort, plain, title};
use crate::office::xml::escape;

/// 一磅多少 EMU。
const EMU: f64 = 12_700.0;

/// 固定的二十四种颜色。
const COLORS: [&str; 24] = [
    "000000", "FF0000", "00FF00", "0000FF", "00FFFF", "FF00FF", "FFFF00", "808000", "000080",
    "800080", "800000", "008000", "008080", "0000A0", "FF8000", "8000FF", "FF0080", "FFFFFF",
    "C0C0C0", "808080", "FFFF80", "80FFFF", "FF80FF", "404040",
];

/// 四个字节写的颜色。`turn`：组里的第几条，颜色一条条往下换。
fn color(b: &[u8], at: usize, turn: usize) -> Option<String> {
    let b = b.get(at..at + 4)?;
    let fixed = |i: usize| COLORS.get(i).map(|c| (*c).to_owned());
    match b[3] {
        1 => Some(format!("{:02X}{:02X}{:02X}", b[0], b[1], b[2])),
        0x20 => fixed((usize::from(b[1]) + turn) % COLORS.len()),
        _ => fixed(usize::from(b[0])),
    }
}

fn solid(c: &str) -> String {
    format!("<solidFill><srgbClr val=\"{c}\"/></solidFill>")
}

/// 五百分之一磅。
fn points(b: &[u8], at: usize) -> Option<f64> {
    u16_at(b, at).map(|v| f64::from(v) / 500.0)
}

#[derive(Clone, Copy, PartialEq)]
enum Plot {
    Line,
    Spots,
    Both,
    Column,
    Bar,
    Area,
    Pie,
    /// 前一条曲线的误差，横着的是 `true`。
    Error(bool),
}

/// 哪种图；几样堆起来的另外写明。
fn plot(head: &[u8]) -> Option<(Plot, bool)> {
    Some(match head.get(0x4C)? {
        200 => (Plot::Line, false),
        201 | 209 => (Plot::Spots, false),
        202 => (Plot::Both, false),
        203 => (Plot::Column, false),
        213 => (Plot::Column, true),
        215 => (Plot::Bar, false),
        216 => (Plot::Bar, true),
        204 => (Plot::Area, false),
        214 => (Plot::Area, true),
        225 => (Plot::Pie, false),
        231 => (Plot::Error(false), false),
        233 => (Plot::Error(true), false),
        _ => return None,
    })
}

/// 页面多大，一磅合文件里的几个单位。
struct Page {
    size: (f64, f64),
    unit: f64,
}

impl Page {
    fn new(head: &[u8]) -> Page {
        let get = |at| u16_at(head, at).map_or(0.0, f64::from);
        let (w, h) = (get(0x23), get(0x25));
        if w < 10.0 || h < 10.0 {
            return Page {
                size: (792.0, 612.0),
                unit: 1.0,
            };
        }
        // 没写分辨率的，当作十一英寸宽。
        let dots = match get(0x57) {
            d if head.len() > 0x5A && d >= 30.0 => d,
            _ => w / 11.0,
        };
        let unit = dots / 72.0;
        Page {
            size: (w / unit, h / unit),
            unit,
        }
    }

    /// 四个数写的范围：左、上、右、下。
    fn area(&self, b: &[u8], at: usize) -> Option<[f64; 4]> {
        let one = |i: usize| Some(f64::from(i16_at(b, at + i * 2)?) / self.unit);
        let (l, t, r, b) = (one(0)?, one(1)?, one(2)?, one(3)?);
        (r > l && b > t).then_some([l, t, r - l, b - t])
    }
}

/// 一条曲线，和它要引用的数据。
struct Curve<'a> {
    head: &'a [u8],
    plot: Plot,
    stacked: bool,
    x: Option<&'a Place>,
    y: &'a Place,
    /// 第几条，颜色照这个换。
    turn: usize,
    errors: Vec<(bool, &'a Place)>,
}

/// 一根轴两头各有什么：刻度线和数字。
struct Side {
    line: bool,
    words: bool,
}

struct Axis {
    grid: bool,
    /// 下边或者左边，上边或者右边。
    near: Side,
    far: Side,
    size: f64,
}

impl Axis {
    fn new(all: &[&[u8]]) -> Axis {
        let on = |i: usize, usual: bool| {
            let b = all.get(i).and_then(|b| b.get(0x26));
            b.map_or(usual, |b| *b != 0)
        };
        let said = |i: usize, usual: bool| {
            let b = all.get(i).and_then(|b| b.get(0x26));
            b.map_or(usual, |b| b & 0x40 != 0)
        };
        let size = all.get(2).and_then(|b| u16_at(b, 0x15));
        Axis {
            grid: on(1, false),
            near: Side {
                line: on(3, true),
                words: said(2, true),
            },
            far: Side {
                line: on(5, false),
                words: said(4, false),
            },
            size: size.map_or(12.0, f64::from),
        }
    }

    fn turned(&self) -> bool {
        let shown = |s: &Side| s.line || s.words;
        !shown(&self.near) && shown(&self.far) || self.far.words && !self.near.words
    }

    fn gone(&self) -> bool {
        !(self.near.line || self.near.words || self.far.line || self.far.words)
    }
}

impl<'a> Maker<'a> {
    /// 一个图形窗口做成一张图表工作表。
    pub(super) fn graph(&mut self, w: &'a Window<'a>) {
        // 版面窗口只是把几张图拼在一起。
        if until_zero(w.head.get(0x45..).unwrap_or_default()).starts_with(b"LAYOUT") {
            self.lost.charts += 1;
            return;
        }
        let page = Page::new(w.head);
        let n = self.sheets.len() + 1;
        let part = format!("xl/drawings/drawing{n}.xml");
        let mut out = String::new();
        let mut held = 0;
        for l in &w.layers {
            let made = self.layer(l, &page);
            let Some(xml) = made else { continue };
            held += 1;
            self.charts += 1;
            let p = format!("xl/charts/chart{}.xml", self.charts);
            self.parts.put(&p, xml);
            let id = self.parts.link(&part, "chart", &p);
            anchored(
                &mut out,
                &page,
                &format!(
                    "<graphicFrame><graphic><graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><chart r:id=\"{id}\"/></graphicData></graphic></graphicFrame>"
                ),
            );
        }
        if held == 0 {
            self.lost.charts += 1;
            return;
        }
        let mut texts = String::new();
        for l in &w.layers {
            for m in &l.marks {
                self.text(l, m, &page, &mut texts);
            }
        }
        if !texts.is_empty() {
            let (w, h) = (page.size.0 * EMU, page.size.1 * EMU);
            let size = format!("cx=\"{w:.0}\" cy=\"{h:.0}\"");
            anchored(
                &mut out,
                &page,
                &format!(
                    "<grpSp><grpSpPr><xfrm><off x=\"0\" y=\"0\"/><ext {size}/><chOff x=\"0\" y=\"0\"/><chExt {size}/></xfrm></grpSpPr>{texts}</grpSp>"
                ),
            );
        }
        let name = self.say(w.name);
        let long = self.say(title(w));
        let name = match long.as_str() {
            "" => name,
            l if l == name => name,
            l => ariadne_lang::aside(&name, l),
        };
        let name = self.named(name);
        let path = format!("xl/chartsheets/sheet{n}.xml");
        self.parts.put(&part, format!("<wsDr {NS}>{out}</wsDr>"));
        let id = self.parts.link(&path, "drawing", &part);
        self.parts.put(
            &path,
            format!("<chartsheet {NS}><drawing r:id=\"{id}\"/></chartsheet>"),
        );
        let hidden = w.head.get(0x69).is_some_and(|b| b & 8 != 0);
        self.sheets.push((name, path, hidden));
    }

    fn layer(&mut self, l: &'a Layer<'a>, page: &Page) -> Option<String> {
        let mut curves: Vec<Curve<'_>> = Vec::new();
        let mut lost = 0;
        for (turn, (head, _)) in l.curves.iter().enumerate() {
            let at = |at| u16_at(head, at).and_then(|n| usize::from(n).checked_sub(1));
            let place = |at| self.places.get(&at?);
            let (Some((plot, stacked)), Some(y)) = (plot(head), place(at(4))) else {
                lost += 1;
                continue;
            };
            // 藏起来的曲线。
            if head.get(0x26) == Some(&33) {
                continue;
            }
            if let Plot::Error(across) = plot {
                match curves.last_mut() {
                    Some(c) => c.errors.push((across, y)),
                    None => lost += 1,
                }
                continue;
            }
            curves.push(Curve {
                head,
                plot,
                stacked,
                x: place(at(0x23)),
                y,
                turn,
                errors: Vec::new(),
            });
        }
        let made = (!curves.is_empty()).then(|| self.chart(l, page, &curves));
        let (made, odd) = made.unzip();
        self.lost.curves += lost;
        self.lost.scale |= odd.unwrap_or(false);
        made
    }

    /// 标题里的 `%(?X)` 换成数据的名字。
    fn titled(&self, l: &Layer<'_>, names: &[&[u8]], data: Option<&Place>) -> Option<String> {
        let m = l.marks.iter().find(|m| names.contains(&m.name))?;
        let text = self.say(until_zero(m.text));
        let own = |w: &str| {
            let Some(p) = data.filter(|_| w.starts_with('?') || w.starts_with('1')) else {
                return String::new();
            };
            match &*p.own.units {
                "" => p.own.said().to_owned(),
                u => ariadne_lang::aside(p.own.said(), u),
            }
        };
        let text = plain(&text, &own);
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let size = m.look.get(4).copied().filter(|s| *s > 0).unwrap_or(12);
        Some(format!(
            "<title><tx><rich><p><pPr><defRPr sz=\"{0}\" b=\"0\"/></pPr><r><rPr sz=\"{0}\" b=\"0\"/><t>{1}</t></r></p></rich></tx><overlay val=\"0\"/></title>",
            u32::from(size) * 100,
            escape(text)
        ))
    }

    /// 图例里每条曲线叫什么。
    fn legend(&self, l: &Layer<'_>, curves: &[Curve<'_>]) -> (bool, Vec<String>) {
        let auto = |n: usize| -> String {
            let c = curves.iter().find(|c| c.turn == n);
            c.map_or(String::new(), |c| c.y.own.said().to_owned())
        };
        let mut names: Vec<String> = curves.iter().map(|c| auto(c.turn)).collect();
        let found = l
            .marks
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(b"legend"));
        let Some(m) = found else {
            return (false, names);
        };
        let text = self.say(until_zero(m.text));
        for part in text.split("\\l(").skip(1) {
            let Some((n, own)) = part.split_once(')') else {
                continue;
            };
            let n = n
                .split(',')
                .next()
                .and_then(|n| n.trim().parse::<usize>().ok());
            let Some(n) = n.and_then(|n| n.checked_sub(1)) else {
                continue;
            };
            let said = plain(own.trim(), &|w| {
                let w = w.split(',').next().unwrap_or_default().trim();
                w.parse::<usize>()
                    .map_or(String::new(), |k| auto(k.wrapping_sub(1)))
            });
            if let Some(i) = curves.iter().position(|c| c.turn == n)
                && !said.trim().is_empty()
            {
                names[i] = said.trim().to_owned();
            }
        }
        (true, names)
    }

    /// 一个图层的图表；后一项：有没有画不出的刻度。
    fn chart(&self, l: &Layer<'_>, page: &Page, curves: &[Curve<'_>]) -> (String, bool) {
        let round = curves.iter().any(|c| c.plot == Plot::Pie);
        let flat = curves.iter().any(|c| c.plot == Plot::Bar);
        // 柱形和面积排在一个个类别上，横坐标是字的也是。
        let sorted = curves.iter().any(|c| {
            matches!(c.plot, Plot::Column | Plot::Bar | Plot::Area) || c.x.is_some_and(|x| x.words)
        });
        let (legend, names) = self.legend(l, curves);
        let mut plots = String::new();
        let mut from = 0;
        while from < curves.len() {
            // 画法一样的放在一起。
            let family = |c: &Curve<'_>| {
                let line = matches!(c.plot, Plot::Line | Plot::Spots | Plot::Both);
                (if line { Plot::Line } else { c.plot }, c.stacked)
            };
            let kind = family(&curves[from]);
            let n = curves[from..]
                .iter()
                .take_while(|c| family(c) == kind)
                .count();
            let (tag, head) = match kind.0 {
                Plot::Column | Plot::Bar => {
                    let way = if kind.0 == Plot::Bar { "bar" } else { "col" };
                    let how = if kind.1 { "stacked" } else { "clustered" };
                    let head = format!("<barDir val=\"{way}\"/><grouping val=\"{how}\"/>");
                    ("barChart", head)
                }
                Plot::Area => {
                    let how = if kind.1 { "stacked" } else { "standard" };
                    ("areaChart", format!("<grouping val=\"{how}\"/>"))
                }
                Plot::Pie => ("pieChart", "<varyColors val=\"1\"/>".to_owned()),
                _ if sorted => ("lineChart", "<grouping val=\"standard\"/>".to_owned()),
                _ => (
                    "scatterChart",
                    "<scatterStyle val=\"lineMarker\"/>".to_owned(),
                ),
            };
            let _ = write!(plots, "<{tag}>{head}");
            for (c, name) in curves[from..].iter().zip(&names[from..]).take(n) {
                series(&mut plots, c, name, tag);
            }
            if tag == "barChart" {
                let lap = if kind.1 { 100 } else { 0 };
                let _ = write!(plots, "<gapWidth val=\"25\"/><overlap val=\"{lap}\"/>");
            }
            if tag != "pieChart" {
                plots.push_str("<axId val=\"1\"/><axId val=\"2\"/>");
            }
            let _ = write!(plots, "</{tag}>");
            from += n;
        }
        let mut odd = false;
        let mut frame = "";
        if !round {
            let (x, y) = (Axis::new(&l.axes[0]), Axis::new(&l.axes[1]));
            if x.near.line && x.far.line && y.near.line && y.far.line {
                frame = "<spPr><noFill/><ln w=\"9525\"><solidFill><srgbClr val=\"000000\"/></solidFill></ln></spPr>";
            }
            let first = curves.first();
            let across = first.and_then(|c| c.x);
            let mut axis = |a: &Axis, id: u8, at: usize, title: Option<String>, data| {
                let tag = if id == 1 && sorted { "catAx" } else { "valAx" };
                let side = match (id == 1) != flat {
                    true => ["b", "t"],
                    false => ["l", "r"],
                }[usize::from(a.turned())];
                let (text, bad) = scale(l.head, at, tag == "valAx", data);
                odd |= bad;
                let shown = if a.turned() { &a.far } else { &a.near };
                let (labels, tick) = match (shown.words, shown.line) {
                    (true, _) => ("nextTo", "out"),
                    (_, true) => ("none", "out"),
                    _ => ("none", "none"),
                };
                format!(
                    "<{tag}><axId val=\"{id}\"/>{}<delete val=\"{}\"/><axPos val=\"{side}\"/>{}{}{}<majorTickMark val=\"{tick}\"/><minorTickMark val=\"none\"/><tickLblPos val=\"{labels}\"/><spPr><ln w=\"9525\">{}</ln></spPr><txPr><bodyPr/><p><pPr><defRPr sz=\"{:.0}\"/></pPr></p></txPr><crossAx val=\"{}\"/><crosses val=\"{}\"/>{}</{tag}>",
                    text.0,
                    u8::from(a.gone()),
                    if a.grid { "<majorGridlines/>" } else { "" },
                    title.unwrap_or_default(),
                    text.1,
                    if shown.line {
                        solid("000000")
                    } else {
                        "<noFill/>".into()
                    },
                    a.size.clamp(4.0, 72.0) * 100.0,
                    3 - id,
                    if a.turned() { "max" } else { "min" },
                    text.2,
                )
            };
            let up = first.map(|c| c.y);
            let name = |names: [&[u8]; 2], far: bool, data| {
                let own = if far { [names[1], names[0]] } else { names };
                (own.iter()).find_map(|n| self.titled(l, &[*n], data))
            };
            plots.push_str(&axis(
                &x,
                1,
                0x0F,
                name([b"XB", b"XT"], x.turned(), across),
                across,
            ));
            plots.push_str(&axis(&y, 2, 0x3A, name([b"YL", b"YR"], y.turned(), up), up));
        }
        let place = page.area(l.head, 0x71).map_or(String::new(), |[x, y, w, h]| {
            let (all, tall) = page.size;
            format!(
                "<layout><manualLayout><layoutTarget val=\"inner\"/><xMode val=\"edge\"/><yMode val=\"edge\"/><x val=\"{:.5}\"/><y val=\"{:.5}\"/><w val=\"{:.5}\"/><h val=\"{:.5}\"/></manualLayout></layout>",
                x / all,
                y / tall,
                w / all,
                h / tall
            )
        });
        let legend = match legend || round {
            true => "<legend><legendPos val=\"r\"/><overlay val=\"1\"/></legend>",
            false => "",
        };
        let xml = format!(
            "<chartSpace {NS}><chart><autoTitleDeleted val=\"1\"/><plotArea>{place}{plots}{frame}</plotArea>{legend}<plotVisOnly val=\"0\"/><dispBlanksAs val=\"span\"/></chart><spPr><noFill/><ln><noFill/></ln></spPr></chartSpace>"
        );
        (xml, odd)
    }

    /// 图上自己加的字，按写明的位置放；线条和形状没有画。
    fn text(&mut self, l: &Layer<'_>, m: &Mark<'_>, page: &Page, out: &mut String) {
        const OWN: [&[u8]; 9] = [
            b"XB", b"XT", b"YL", b"YR", b"ZF", b"ZB", b"DelData", b"3D", b"&0",
        ];
        let known = OWN.contains(&m.name)
            || m.name.eq_ignore_ascii_case(b"legend")
            || m.name.starts_with(b"__")
            // 刻度数字的前后缀。
            || m.name.len() == 2 && matches!(m.name[0], b'P' | b'S' | b'O');
        if known || m.head.get(0x28) == Some(&0x32) {
            return;
        }
        let kind = m.head.get(2).copied().unwrap_or(0xFF);
        if matches!(kind, 0x21..=0x23) {
            self.lost.marks += 1;
            return;
        }
        let Some([x, y, w, h]) = page.area(m.head, 3).filter(|_| kind == 0) else {
            return;
        };
        let first = l.curves.first().and_then(|c| u16_at(c.0, 4));
        let data = first.and_then(|n| self.places.get(&usize::from(n).checked_sub(1)?));
        let text = plain(&self.say(until_zero(m.text)), &|_| {
            data.map_or(String::new(), |p| p.own.said().to_owned())
        });
        if text.trim().is_empty() {
            return;
        }
        let size = m.look.get(4).copied().filter(|s| *s > 0).unwrap_or(12);
        let turn = i16_at(m.look, 2).map_or(0.0, |v| f64::from(v) / 10.0);
        // 竖着写的：先横着放，再绕中心转过去。
        let (x, y, w, h) = match turn.rem_euclid(180.0) {
            45.0..=135.0 => (x + (w - h) / 2.0, y + (h - w) / 2.0, h, w),
            _ => (x, y, w, h),
        };
        let lines: String = text
            .lines()
            .map(|t| {
                format!(
                    "<p><r><rPr sz=\"{}\"/><t>{}</t></r></p>",
                    u32::from(size) * 100,
                    escape(t)
                )
            })
            .collect();
        let _ = write!(
            out,
            "<sp><spPr><xfrm rot=\"{:.0}\"><off x=\"{:.0}\" y=\"{:.0}\"/><ext cx=\"{:.0}\" cy=\"{:.0}\"/></xfrm><prstGeom prst=\"rect\"/><noFill/></spPr><txBody><bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"/>{lines}</txBody></sp>",
            (-turn).rem_euclid(360.0) * 60_000.0,
            x * EMU,
            y * EMU,
            w * EMU,
            h * EMU
        );
    }
}

fn anchored(out: &mut String, page: &Page, body: &str) {
    let _ = write!(
        out,
        "<absoluteAnchor><pos x=\"0\" y=\"0\"/><ext cx=\"{:.0}\" cy=\"{:.0}\"/>{body}</absoluteAnchor>",
        page.size.0 * EMU,
        page.size.1 * EMU
    );
}

/// 轴的范围、数字的写法和间隔；最后一项：刻度画不出来。
fn scale(
    head: &[u8],
    at: usize,
    number: bool,
    data: Option<&Place>,
) -> ((String, String, String), bool) {
    if !number {
        let usual = "<scaling><orientation val=\"minMax\"/></scaling>";
        return ((usual.into(), String::new(), String::new()), false);
    }
    let get = |i: usize| f64_at(head, at + i * 8);
    // 横轴的种类在 0x38，竖轴的在 0x63。
    let kind = head.get(if at == 0x0F { 0x38 } else { 0x63 });
    let (log, odd) = match kind {
        Some(1) => ("<logBase val=\"10\"/>", false),
        Some(7) => ("<logBase val=\"2.718281828\"/>", false),
        Some(8) => ("<logBase val=\"2\"/>", false),
        Some(0) | None => ("", false),
        Some(_) => ("", true),
    };
    let sort = data.map_or(Sort::Number, |d| d.own.sort);
    let by = if sort == Sort::Date { DAY_ZERO } else { 0.0 };
    let (mut range, mut step, mut turned) = (String::new(), String::new(), false);
    if let (Some(a), Some(b)) = (get(0), get(1))
        && a != b
        && (log.is_empty() || a.min(b) > 0.0)
    {
        turned = a > b;
        let _ = write!(
            range,
            "<max val=\"{}\"/><min val=\"{}\"/>",
            a.max(b) - by,
            a.min(b) - by
        );
        let gap = get(2).map(f64::abs).filter(|s| {
            let n = (b - a).abs() / s;
            log.is_empty() && (0.5..60.0).contains(&n)
        });
        if let Some(s) = gap {
            let _ = write!(step, "<majorUnit val=\"{s}\"/>");
        }
    }
    let code = match sort {
        Sort::Number => String::new(),
        _ => data.map_or(String::new(), |d| {
            format!(
                "<numFmt formatCode=\"{}\" sourceLinked=\"0\"/>",
                escape(&d.own.code)
            )
        }),
    };
    let way = if turned { "maxMin" } else { "minMax" };
    let scaling = format!("<scaling>{log}<orientation val=\"{way}\"/>{range}</scaling>");
    ((scaling, code, step), odd)
}

fn series(out: &mut String, c: &Curve<'_>, name: &str, tag: &str) {
    let n = c.turn;
    let _ = write!(
        out,
        "<ser><idx val=\"{n}\"/><order val=\"{n}\"/><tx><v>{}</v></tx>",
        escape(name)
    );
    let b = c.head;
    let or = || COLORS[n % COLORS.len()].to_owned();
    // 线和填充的颜色，很早的版本不写。
    let long = b.len() > 0x16D;
    let ink = long
        .then(|| color(b, 0x16A, n))
        .flatten()
        .unwrap_or_else(or);
    if matches!(tag, "lineChart" | "scatterChart") {
        let drawn = c.plot != Plot::Spots && b.get(0x11) != Some(&0);
        let line = match drawn {
            true => {
                let wide = points(b, 0x15).filter(|w| *w > 0.0).unwrap_or(1.0);
                let dash = match b.get(0x12) {
                    Some(1) => "dash",
                    Some(2) => "sysDot",
                    Some(3) => "dashDot",
                    Some(4) => "lgDashDotDot",
                    Some(5) => "sysDash",
                    Some(6) => "sysDot",
                    Some(7) => "sysDashDot",
                    _ => "solid",
                };
                format!(
                    "<ln w=\"{:.0}\">{}<prstDash val=\"{dash}\"/></ln>",
                    wide.clamp(0.25, 30.0) * EMU,
                    solid(&ink)
                )
            }
            false => "<ln><noFill/></ln>".to_owned(),
        };
        let _ = write!(out, "<spPr>{line}</spPr>");
        if c.plot == Plot::Line {
            out.push_str("<marker><symbol val=\"none\"/></marker>");
        } else {
            let shape = match b.get(0x17) {
                Some(2) => "circle",
                Some(3 | 4) => "triangle",
                Some(5) => "diamond",
                Some(6) => "plus",
                Some(7) => "x",
                Some(8) => "star",
                Some(9 | 10) => "dash",
                _ => "square",
            };
            let own = |at| (b.len() > 0x143).then(|| color(b, at, n)).flatten();
            let edge = own(0x132).unwrap_or_else(|| ink.clone());
            // 1 是空心的。
            let fill = match b.get(0x18) {
                Some(1) => "<noFill/>".to_owned(),
                _ => solid(&own(0x12E).unwrap_or_else(|| edge.clone())),
            };
            let size = points(b, 0x19).filter(|s| *s > 0.0).unwrap_or(6.0);
            let _ = write!(
                out,
                "<marker><symbol val=\"{shape}\"/><size val=\"{:.0}\"/><spPr>{fill}<ln w=\"9525\">{}</ln></spPr></marker>",
                size.clamp(2.0, 72.0),
                solid(&edge)
            );
        }
    } else if tag != "pieChart" {
        let fill = (b.len() > 0x143).then(|| color(b, 0xC2, n)).flatten();
        let _ = write!(
            out,
            "<spPr>{}<ln w=\"6350\">{}</ln></spPr>",
            solid(&fill.unwrap_or_else(|| ink.clone())),
            solid("000000")
        );
    }
    for (across, e) in &c.errors {
        let list = e.range();
        let _ = write!(
            out,
            "<errBars><errDir val=\"{}\"/><errBarType val=\"both\"/><errValType val=\"cust\"/><plus><numRef><f>{list}</f></numRef></plus><minus><numRef><f>{list}</f></numRef></minus><spPr><ln w=\"9525\">{}</ln></spPr></errBars>",
            if *across { "x" } else { "y" },
            solid(&ink)
        );
    }
    let (across, up) = match tag {
        "scatterChart" => ("xVal", "yVal"),
        _ => ("cat", "val"),
    };
    if let Some(x) = c.x {
        let kind = if x.words { "strRef" } else { "numRef" };
        let _ = write!(
            out,
            "<{across}><{kind}><f>{}</f></{kind}></{across}>",
            x.range()
        );
    }
    let _ = write!(out, "<{up}><numRef><f>{}</f></numRef></{up}>", c.y.range());
    if matches!(tag, "lineChart" | "scatterChart") {
        let bent = matches!(b.get(0x11), Some(8 | 9 | 15));
        let _ = write!(out, "<smooth val=\"{}\"/>", u8::from(bent));
    }
    out.push_str("</ser>");
}
