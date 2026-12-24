//! 老 Excel 图表的记录，换成新格式的图表零件。

use std::collections::BTreeMap;

use super::escher::{self, Host, Props, Shape};
use super::{NS, f64_at, hex, i16_at, u8_at, u16_at, u32_at};
use crate::office::xml::escape;

pub struct Font {
    pub name: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub color: Option<[u8; 3]>,
}

/// 要向工作簿要的东西。
pub trait Book {
    fn color(&self, i: u16) -> [u8; 3];
    fn font(&self, i: u16) -> Option<Font>;
    /// 字数占一个字节的字符串。
    fn string(&self, d: &[u8]) -> Option<String>;
    /// 字数占两个字节的。
    fn long_string(&self, d: &[u8]) -> Option<String>;
    fn format(&self, id: u16) -> Option<String>;
    /// 编译过的公式写回文字。
    fn formula(&self, d: &[u8]) -> Option<String>;
}

/// 记录按 BEGIN、END 套成的树。
#[derive(Default)]
struct Node<'a> {
    id: u16,
    d: &'a [u8],
    kids: Vec<Node<'a>>,
}

impl<'a> Node<'a> {
    fn kid(&self, id: u16) -> Option<&Node<'a>> {
        self.kids.iter().find(|k| k.id == id)
    }
    fn all(&self, id: u16) -> impl Iterator<Item = &Node<'a>> {
        self.kids.iter().filter(move |k| k.id == id)
    }
    fn u(&self, at: usize) -> u16 {
        u16_at(self.d, at).unwrap_or(0)
    }
    fn i(&self, at: usize) -> i16 {
        i16_at(self.d, at).unwrap_or(0)
    }
}

const SERIES: u16 = 0x1003;
const DATA_FORMAT: u16 = 0x1006;
const LINE_FORMAT: u16 = 0x1007;
const MARKER: u16 = 0x1009;
const AREA_FORMAT: u16 = 0x100A;
const SERIES_TEXT: u16 = 0x100D;
const CHART_FORMAT: u16 = 0x1014;
const LEGEND: u16 = 0x1015;
const TEXT: u16 = 0x1025;
const FRAME: u16 = 0x1032;
const AXIS_PARENT: u16 = 0x1041;
const LINK: u16 = 0x1051;

fn grow<'a>(it: &mut impl Iterator<Item = (u16, &'a [u8])>, deep: u32) -> Vec<Node<'a>> {
    let mut out: Vec<Node<'a>> = Vec::new();
    while let Some((id, d)) = it.next() {
        match id {
            0x1033 if deep < 40 => {
                let kids = grow(it, deep + 1);
                if let Some(l) = out.last_mut() {
                    l.kids = kids;
                }
            }
            0x1034 => break,
            _ => out.push(Node {
                id,
                d,
                kids: Vec::new(),
            }),
        }
    }
    out
}

#[derive(Clone, Debug)]
enum Cell {
    Number(f64),
    Text(String),
}

struct Paint<'b>(&'b dyn Book);
impl Host for Paint<'_> {
    fn color(&self, i: u32) -> [u8; 3] {
        self.0.color(i as u16)
    }
    fn picture(&mut self, _: u32) -> Option<String> {
        None
    }
    fn text(&mut self, _: &Shape<'_>) -> Option<String> {
        None
    }
}

/// 自动颜色：第 `i` 个系列的填充或线条。
fn auto(i: usize, line: bool, book: &dyn Book) -> [u8; 3] {
    let i = (i % 56) as u16;
    book.color(8 + (if line { 24 } else { 16 } + i) % 56)
}

fn solid(c: [u8; 3]) -> String {
    format!("<solidFill><srgbClr val=\"{}\"/></solidFill>", hex(c))
}

/// 线；`auto` 是自动时的颜色（没有就是不画）。
fn line(n: &Node<'_>, auto: Option<[u8; 3]>, book: &dyn Book) -> String {
    let Some(l) = n.kid(LINE_FORMAT) else {
        return auto
            .map(|c| format!("<ln w=\"9525\">{}</ln>", solid(c)))
            .unwrap_or_default();
    };
    edge(l, auto, book)
}

fn edge(l: &Node<'_>, auto: Option<[u8; 3]>, book: &dyn Book) -> String {
    let kind = l.u(4);
    if l.u(8) & 1 != 0 {
        return auto
            .map(|c| format!("<ln w=\"9525\">{}</ln>", solid(c)))
            .unwrap_or_default();
    }
    if kind == 5 {
        return "<ln><noFill/></ln>".into();
    }
    let w = match l.i(6) {
        -1 => 3175,
        0 => 9525,
        1 => 25400,
        _ => 38100,
    };
    let c = if l.d.len() >= 12 {
        book.color(l.u(10))
    } else {
        [l.d[0], l.d[1], l.d[2]]
    };
    let dash = match kind {
        1 => "<prstDash val=\"lgDash\"/>",
        2 => "<prstDash val=\"sysDot\"/>",
        3 => "<prstDash val=\"dashDot\"/>",
        4 => "<prstDash val=\"lgDashDotDot\"/>",
        _ => "",
    };
    format!("<ln w=\"{w}\">{}{dash}</ln>", solid(c))
}

fn area(n: &Node<'_>, auto: Option<[u8; 3]>, book: &dyn Book) -> String {
    // 渐变、图片填充另外写在一条画图的记录里。
    if let Some(g) = n.kid(0x1066) {
        let r = escher::records(g.d);
        if let Some(p) = r.iter().find(|r| r.kind == 0xF00B) {
            return escher::fill(&props(p), &mut Paint(book));
        }
    }
    let none = || "<noFill/>".to_owned();
    let Some(a) = n.kid(AREA_FORMAT) else {
        return auto.map_or_else(none, solid);
    };
    if a.u(10) & 1 != 0 {
        return auto.map_or_else(none, solid);
    }
    let (fore, back) = if a.d.len() >= 16 {
        (book.color(a.u(12)), book.color(a.u(14)))
    } else {
        ([a.d[0], a.d[1], a.d[2]], [255; 3])
    };
    match a.u(8) {
        0 => none(),
        1 => solid(fore),
        _ => {
            let m = |i: usize| (u16::from(fore[i]) / 2 + u16::from(back[i]) / 2) as u8;
            solid([m(0), m(1), m(2)])
        }
    }
}

fn props<'a>(r: &escher::Rec<'a>) -> Props<'a> {
    let mut p = Props::default();
    p.read(r);
    p
}

fn look(f: &Font, tag: &str) -> String {
    let n = escape(&f.name);
    format!(
        "<{tag} sz=\"{}\" b=\"{}\" i=\"{}\">{}<latin typeface=\"{n}\"/><ea typeface=\"{n}\"/></{tag}>",
        (f.size * 100.0) as i64,
        u8::from(f.bold),
        u8::from(f.italic),
        f.color.map(solid).unwrap_or_default()
    )
}

/// 用哪种字体，写成 `<txPr>`；`turn` 是转的度数。
fn type_of(n: &Node<'_>, base: Option<u16>, turn: Option<i32>, book: &dyn Book) -> String {
    let id = n.kid(0x1026).map(|f| f.u(0)).or(base);
    let Some(f) = id.and_then(|i| book.font(i)) else {
        return String::new();
    };
    let r = turn
        .map(|t| format!(" rot=\"{}\"", t * 60000))
        .unwrap_or_default();
    format!(
        "<txPr><bodyPr{r}/><p><pPr>{}</pPr></p></txPr>",
        look(&f, "defRPr")
    )
}

/// 老格式的角度：0–90 往上斜，91–180 往下斜，255 竖着排。
fn turned(t: u16) -> Option<i32> {
    match t {
        1..=90 => Some(-i32::from(t)),
        91..=180 => Some(i32::from(t) - 90),
        _ => None,
    }
}

fn title(t: &Node<'_>, base: Option<u16>, up: bool, book: &dyn Book) -> Option<String> {
    let s = t
        .kid(SERIES_TEXT)
        .and_then(|s| book.string(s.d.get(2..)?))
        .filter(|s| !s.trim().is_empty())?;
    let f = t
        .kid(0x1026)
        .map(|f| f.u(0))
        .or(base)
        .and_then(|i| book.font(i));
    let r = f.as_ref().map(|f| look(f, "rPr")).unwrap_or_default();
    // 坐标轴的标题没说怎么转的，竖着放。
    let turn = if t.d.len() >= 32 {
        turned(t.u(30))
    } else {
        None
    }
    .or(up.then_some(0));
    let b = turn
        .map(|t| format!(" rot=\"{}\"", t * 60000))
        .unwrap_or_default();
    let body: String = s
        .split(['\n', '\r'])
        .map(|l| format!("<p><pPr/><r>{r}<t>{}</t></r></p>", escape(l)))
        .collect();
    Some(format!(
        "<title><tx><rich><bodyPr{b}/>{body}</rich></tx><overlay val=\"0\"/></title>"
    ))
}

pub fn convert<'a>(records: impl Iterator<Item = (u16, &'a [u8])>, book: &dyn Book) -> String {
    let list = grow(&mut records.into_iter(), 0);
    // 缓存着的数据：1 数值，2 类别，3 气泡大小；系列、第几个点。
    let mut cache: BTreeMap<(u16, u16), BTreeMap<u16, Cell>> = BTreeMap::new();
    let mut which = 0;
    for n in &list {
        let c = match n.id {
            0x1065 => {
                which = n.u(0);
                continue;
            }
            0x203 => f64_at(n.d, 6).map(Cell::Number),
            0x27E => u32_at(n.d, 6).map(|_| Cell::Number(0.0)),
            0x204 => {
                n.d.get(6..)
                    .and_then(|d| book.long_string(d))
                    .map(Cell::Text)
            }
            _ => continue,
        };
        if let Some(c) = c {
            cache.entry((which, n.u(2))).or_default().insert(n.u(0), c);
        }
    }
    let empty = Node::default();
    let chart = list.iter().find(|n| n.id == 0x1002).unwrap_or(&empty);
    let base = chart
        .all(0x1024)
        .zip(chart.all(TEXT))
        .find(|(d, _)| d.u(0) == 2)
        .or_else(|| chart.all(0x1024).zip(chart.all(TEXT)).next());
    let base = base.and_then(|(_, t)| t.kid(0x1026)).map(|f| f.u(0));

    let series: Vec<&Node<'_>> = chart.all(SERIES).collect();
    let mut plot = String::new();
    let mut legend = String::new();
    let mut next_axis = 1;
    let mut axes = String::new();
    let mut frame = None;
    for parent in chart.all(AXIS_PARENT) {
        let groups: Vec<&Node<'_>> = parent.all(CHART_FORMAT).collect();
        if groups.is_empty() {
            continue;
        }
        frame = frame.or_else(|| parent.kid(0x1035).and(parent.kid(FRAME)));
        let ids = (next_axis, next_axis + 1);
        next_axis += 2;
        let mut round = false;
        let mut flat = false;
        let mut scatter = false;
        for g in &groups {
            let own: Vec<(usize, &Node<'_>)> = series
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    s.kid(0x1045).map_or(0, |c| c.u(0)) == g.u(18) && s.kid(0x104A).is_none()
                })
                .map(|(i, s)| (i, *s))
                .collect();
            if let Some(l) = g.kid(LEGEND) {
                let side = ["b", "tr", "t", "r", "l"]
                    .get(usize::from(u8_at(l.d, 16).unwrap_or(3)))
                    .unwrap_or(&"r");
                let f = l
                    .kid(TEXT)
                    .map(|t| type_of(t, base, None, book))
                    .unwrap_or_default();
                let b = l
                    .kid(FRAME)
                    .map(|f| {
                        format!(
                            "<spPr>{}{}</spPr>",
                            area(f, None, book),
                            line(f, None, book)
                        )
                    })
                    .unwrap_or_default();
                legend = format!(
                    "<legend><legendPos val=\"{side}\"/><overlay val=\"0\"/>{b}{f}</legend>"
                );
            }
            if own.is_empty() {
                continue;
            }
            let Some(kind) = g
                .kids
                .iter()
                .find(|k| matches!(k.id, 0x1017..=0x101B | 0x103E..=0x1040))
            else {
                continue;
            };
            let group_style = g.kid(DATA_FORMAT);
            let vary = g.u(16) & 1 != 0;
            let bits = kind.u(if kind.id == 0x1018 || kind.id == 0x101A {
                0
            } else {
                4
            });
            let pack = |stacked: bool, full: bool| {
                if full {
                    "percentStacked"
                } else if stacked {
                    "stacked"
                } else {
                    "standard"
                }
            };
            let mut shape = Drawn {
                line: false,
                scatter: false,
                bubble: false,
                pie: false,
                group: group_style,
                vary,
            };
            let (tag, head, tail) = match kind.id {
                0x1017 => {
                    flat |= bits & 1 != 0;
                    let p = pack(bits & 2 != 0, bits & 4 != 0);
                    let p = if p == "standard" { "clustered" } else { p };
                    (
                        "barChart",
                        format!(
                            "<barDir val=\"{}\"/><grouping val=\"{p}\"/>",
                            if bits & 1 != 0 { "bar" } else { "col" }
                        ),
                        format!(
                            "<gapWidth val=\"{}\"/><overlap val=\"{}\"/>",
                            kind.i(2),
                            -i32::from(kind.i(0))
                        ),
                    )
                }
                0x1018 => {
                    shape.line = true;
                    (
                        "lineChart",
                        format!("<grouping val=\"{}\"/>", pack(bits & 1 != 0, bits & 2 != 0)),
                        "<marker val=\"1\"/>".into(),
                    )
                }
                0x1019 => {
                    round = true;
                    shape.pie = true;
                    let hole = kind.u(2);
                    let turn = format!("<firstSliceAng val=\"{}\"/>", kind.u(0));
                    if hole > 0 {
                        (
                            "doughnutChart",
                            String::new(),
                            format!("{turn}<holeSize val=\"{hole}\"/>"),
                        )
                    } else {
                        ("pieChart", String::new(), turn)
                    }
                }
                0x101A => (
                    "areaChart",
                    format!("<grouping val=\"{}\"/>", pack(bits & 1 != 0, bits & 2 != 0)),
                    String::new(),
                ),
                0x101B => {
                    scatter = true;
                    shape.scatter = true;
                    shape.bubble = bits & 1 != 0;
                    if shape.bubble {
                        (
                            "bubbleChart",
                            String::new(),
                            format!("<bubbleScale val=\"{}\"/>", kind.u(0)),
                        )
                    } else {
                        shape.line = true;
                        (
                            "scatterChart",
                            "<scatterStyle val=\"lineMarker\"/>".into(),
                            String::new(),
                        )
                    }
                }
                0x103E => {
                    shape.line = true;
                    (
                        "radarChart",
                        "<radarStyle val=\"marker\"/>".into(),
                        String::new(),
                    )
                }
                0x1040 => (
                    "radarChart",
                    "<radarStyle val=\"filled\"/>".into(),
                    String::new(),
                ),
                _ => (
                    "areaChart",
                    "<grouping val=\"standard\"/>".into(),
                    String::new(),
                ),
            };
            plot.push_str(&format!(
                "<{tag}>{head}<varyColors val=\"{}\"/>",
                u8::from(vary)
            ));
            for (i, s) in own {
                plot.push_str(&one_series(i, s, &shape, &cache, book));
            }
            plot.push_str(tail.as_str());
            if !round {
                plot.push_str(&format!(
                    "<axId val=\"{}\"/><axId val=\"{}\"/>",
                    ids.0, ids.1
                ));
            }
            plot.push_str(&format!("</{tag}>"));
        }
        if !round {
            let names = |kind: u16| {
                parent
                    .all(TEXT)
                    .find(|t| t.kid(0x1027).is_some_and(|l| l.u(0) == kind))
            };
            let second = parent.u(0) == 1;
            for n in parent.all(0x101D) {
                let kind = n.u(0);
                if kind > 1 {
                    continue;
                }
                let t = names(if kind == 0 { 3 } else { 2 })
                    .and_then(|t| title(t, base, (kind == 1) != flat, book))
                    .unwrap_or_default();
                axes.push_str(&axis(
                    n,
                    kind == 1,
                    scatter,
                    flat,
                    second,
                    ids,
                    &t,
                    base,
                    book,
                ));
            }
        }
    }
    let head = chart
        .all(TEXT)
        .find(|t| t.kid(0x1027).is_some_and(|l| l.u(0) == 1))
        .and_then(|t| title(t, base, false, book));
    let head = head.unwrap_or_else(|| "<autoTitleDeleted val=\"1\"/>".into());
    let wall = frame
        .map(|f| {
            format!(
                "<spPr>{}{}</spPr>",
                area(f, None, book),
                line(f, None, book)
            )
        })
        .unwrap_or_default();
    // 整张图的底：自动的是白底黑框。
    let paper = chart.kid(FRAME).map_or_else(
        || "<spPr><noFill/><ln><noFill/></ln></spPr>".to_owned(),
        |f| {
            format!(
                "<spPr>{}{}</spPr>",
                area(f, Some([255; 3]), book),
                line(f, Some([0; 3]), book)
            )
        },
    );
    let gap = match chart.kid(0x1044).map_or(0, |p| p.u(2)) & 0xFF {
        1 => "zero",
        2 => "span",
        _ => "gap",
    };
    let words = base
        .and_then(|i| book.font(i))
        .map(|f| {
            format!(
                "<txPr><bodyPr/><p><pPr>{}</pPr></p></txPr>",
                look(&f, "defRPr")
            )
        })
        .unwrap_or_default();
    format!(
        "<chartSpace {NS}><chart>{head}<plotArea><layout/>{plot}{axes}{wall}</plotArea>{legend}<plotVisOnly val=\"1\"/><dispBlanksAs val=\"{gap}\"/></chart>{paper}{words}</chartSpace>"
    )
}

struct Drawn<'n, 'a> {
    line: bool,
    scatter: bool,
    bubble: bool,
    pie: bool,
    group: Option<&'n Node<'a>>,
    vary: bool,
}

fn values(
    tag: &str,
    v: Option<&BTreeMap<u16, Cell>>,
    count: u16,
    code: &str,
    from: Option<String>,
) -> String {
    let from = from
        .map(|f| format!("<f>{}</f>", escape(&f)))
        .unwrap_or_default();
    // 没存数据，只写了引用哪些格子。
    let Some(v) = v else {
        return if from.is_empty() {
            String::new()
        } else {
            format!("<{tag}><numRef>{from}</numRef></{tag}>")
        };
    };
    let words = v.values().any(|c| matches!(c, Cell::Text(_)));
    let n = count.max(v.keys().next_back().map_or(0, |k| k + 1));
    let mut pts = String::new();
    for (i, c) in v {
        let t = match c {
            Cell::Number(n) if words => crate::office::format::show(*n, code, false).text,
            Cell::Number(n) => n.to_string(),
            Cell::Text(t) => t.clone(),
        };
        pts.push_str(&format!("<pt idx=\"{i}\"><v>{}</v></pt>", escape(&t)));
    }
    if words {
        format!(
            "<{tag}><strRef>{from}<strCache><ptCount val=\"{n}\"/>{pts}</strCache></strRef></{tag}>"
        )
    } else {
        format!(
            "<{tag}><numRef>{from}<numCache><formatCode>{}</formatCode><ptCount val=\"{n}\"/>{pts}</numCache></numRef></{tag}>",
            escape(code)
        )
    }
}

fn one_series(
    i: usize,
    s: &Node<'_>,
    how: &Drawn<'_, '_>,
    cache: &BTreeMap<(u16, u16), BTreeMap<u16, Cell>>,
    book: &dyn Book,
) -> String {
    let col = i as u16;
    let link = |id: u8| {
        let l = s.all(LINK).find(|l| u8_at(l.d, 0) == Some(id))?;
        let n = usize::from(l.u(6));
        l.d.get(8..8 + n)
            .filter(|f| !f.is_empty())
            .and_then(|f| book.formula(f))
    };
    let mut out = format!("<ser><idx val=\"{i}\"/><order val=\"{i}\"/>");
    if let Some(t) = s.kid(SERIES_TEXT).and_then(|t| book.string(t.d.get(2..)?)) {
        out.push_str(&format!("<tx><strRef><strCache><ptCount val=\"1\"/><pt idx=\"0\"><v>{}</v></pt></strCache></strRef></tx>", escape(&t)));
    } else if let Some(f) = link(0) {
        out.push_str(&format!("<tx><strRef><f>{}</f></strRef></tx>", escape(&f)));
    }
    let looks: Vec<&Node<'_>> = s.all(DATA_FORMAT).collect();
    let whole = looks.iter().find(|f| f.u(0) == 0xFFFF).copied();
    let paint = |f: &Node<'_>, n: usize| {
        if how.line {
            line(f, Some(auto(n, true, book)), book)
        } else {
            format!(
                "{}{}",
                area(f, Some(auto(n, false, book)), book),
                line(f, Some([0; 3]), book)
            )
        }
    };
    let blank = Node::default();
    let style = whole
        .filter(|w| {
            w.kid(LINE_FORMAT).is_some() || w.kid(AREA_FORMAT).is_some() || w.kid(0x1066).is_some()
        })
        .or(how.group);
    out.push_str(&format!(
        "<spPr>{}</spPr>",
        paint(style.unwrap_or(&blank), i)
    ));
    if how.line {
        let m = whole
            .and_then(|w| w.kid(MARKER))
            .or_else(|| how.group.and_then(|g| g.kid(MARKER)));
        out.push_str(&match m {
            Some(m) if m.u(10) & 1 == 0 => {
                let kinds = ["none", "square", "diamond", "triangle", "x", "star", "dash", "dash", "circle", "plus"];
                let k = kinds.get(usize::from(m.u(8))).unwrap_or(&"circle");
                let size = u32_at(m.d, 16).unwrap_or(100) / 20;
                let (fore, back) = (book.color(m.u(12)), book.color(m.u(14)));
                let inside = if m.u(10) & 0x10 != 0 { "<noFill/>".into() } else { solid(back) };
                let edge = if m.u(10) & 0x20 != 0 { "<ln><noFill/></ln>".into() } else { format!("<ln w=\"9525\">{}</ln>", solid(fore)) };
                format!("<marker><symbol val=\"{k}\"/><size val=\"{size}\"/><spPr>{inside}{edge}</spPr></marker>")
            }
            _ => {
                let k = ["diamond", "square", "triangle", "x", "star", "circle", "plus", "dash"][i % 8];
                let c = solid(auto(i, true, book));
                format!("<marker><symbol val=\"{k}\"/><size val=\"5\"/><spPr>{c}<ln w=\"9525\">{c}</ln></spPr></marker>")
            }
        });
    }
    // 单独改过样子的点。
    for f in looks.iter().filter(|f| f.u(0) != 0xFFFF) {
        let n = usize::from(f.u(0));
        let burst = f
            .kid(0x100B)
            .map(|p| format!("<explosion val=\"{}\"/>", p.u(0)))
            .unwrap_or_default();
        out.push_str(&format!(
            "<dPt><idx val=\"{n}\"/>{burst}<spPr>{}</spPr></dPt>",
            paint(f, if how.vary || how.pie { n } else { i })
        ));
    }
    if (how.pie || how.vary) && !how.line {
        // 每个点一种颜色的，用老的配色。
        let done: Vec<u16> = looks.iter().map(|f| f.u(0)).collect();
        for n in
            (0..cache.get(&(1, col)).map_or(0, BTreeMap::len) as u16).filter(|n| !done.contains(n))
        {
            let f = style.unwrap_or(&blank);
            out.push_str(&format!(
                "<dPt><idx val=\"{n}\"/><spPr>{}</spPr></dPt>",
                paint(f, n.into())
            ));
        }
    }
    let label = whole
        .and_then(|w| w.kid(0x100C))
        .or_else(|| how.group.and_then(|g| g.kid(0x100C)))
        .map_or(0, |l| l.u(0));
    if label != 0 {
        let on = |b: bool| u8::from(b);
        out.push_str(&format!(
            "<dLbls><showLegendKey val=\"0\"/><showVal val=\"{}\"/><showCatName val=\"{}\"/><showSerName val=\"0\"/><showPercent val=\"{}\"/><showBubbleSize val=\"0\"/></dLbls>",
            on(label & 1 != 0),
            on(label & 0x14 != 0),
            on(label & 6 != 0)
        ));
    }
    let code = |id: u8| {
        let f = s
            .all(LINK)
            .find(|l| u8_at(l.d, 0) == Some(id))
            .map_or(0, |l| l.u(4));
        book.format(f)
            .unwrap_or_else(|| crate::office::format::builtin(f.into()).to_owned())
    };
    let cats = cache.get(&(2, col)).or_else(|| cache.get(&(2, 0)));
    let (x, y) = if how.scatter {
        ("xVal", "yVal")
    } else {
        ("cat", "val")
    };
    out.push_str(&values(x, cats, s.u(4), &code(2), link(2)));
    out.push_str(&values(y, cache.get(&(1, col)), s.u(6), &code(1), link(1)));
    if how.bubble {
        out.push_str(&values(
            "bubbleSize",
            cache.get(&(3, col)),
            0,
            "General",
            link(3),
        ));
    }
    if how.line {
        let smooth = whole
            .and_then(|w| w.kid(0x105D))
            .or_else(|| how.group.and_then(|g| g.kid(0x105D)))
            .is_some_and(|f| f.u(0) & 1 != 0);
        out.push_str(&format!("<smooth val=\"{}\"/>", u8::from(smooth)));
    }
    out.push_str("</ser>");
    out
}

#[allow(clippy::too_many_arguments, reason = "只在一处用")]
fn axis(
    n: &Node<'_>,
    value: bool,
    scatter: bool,
    flat: bool,
    second: bool,
    ids: (u32, u32),
    title: &str,
    base: Option<u16>,
    book: &dyn Book,
) -> String {
    let tag = if value || scatter { "valAx" } else { "catAx" };
    let (own, cross) = if value { (ids.1, ids.0) } else { ids };
    let mut out = format!("<{tag}><axId val=\"{own}\"/><scaling>");
    let mut unit = String::new();
    let mut back = false;
    let mut crosses = String::new();
    if let Some(v) = n.kid(0x101F) {
        let g = v.u(40);
        let f = |i: usize| f64_at(v.d, i * 8).unwrap_or(0.0);
        let log = g & 0x20 != 0;
        let k = |v: f64| if log { 10f64.powf(v) } else { v };
        if log {
            out.push_str("<logBase val=\"10\"/>");
        }
        back = g & 0x40 != 0;
        if g & 2 == 0 {
            out.push_str(&format!("<max val=\"{}\"/>", k(f(1))));
        }
        if g & 1 == 0 {
            out.push_str(&format!("<min val=\"{}\"/>", k(f(0))));
        }
        if g & 4 == 0 && !log {
            unit = format!("<majorUnit val=\"{}\"/>", f(2));
        }
    }
    if let Some(c) = n.kid(0x1020) {
        let g = c.u(6);
        back = g & 4 != 0;
        if g & 1 == 0 {
            crosses.push_str("<crossBetween val=\"midCat\"/>");
        }
    }
    out.push_str(&format!(
        "<orientation val=\"{}\"/></scaling>",
        if back { "maxMin" } else { "minMax" }
    ));
    let tick = n.kid(0x101E);
    let place = tick.and_then(|t| u8_at(t.d, 2)).unwrap_or(3);
    // 坐标轴的线、网格线跟在各自的编号后面。
    let mut now = 9;
    let (mut own_line, mut major, mut minor) = (String::new(), None, None);
    for k in &n.kids {
        match k.id {
            0x1021 => {
                now = k.u(0);
                match now {
                    1 => major = Some(String::new()),
                    2 => minor = Some(String::new()),
                    _ => {}
                }
            }
            LINE_FORMAT => {
                let l = edge(k, Some([0; 3]), book);
                match now {
                    0 => own_line = l,
                    1 => major = Some(l),
                    2 => minor = Some(l),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out.push_str(&format!(
        "<delete val=\"0\"/><axPos val=\"{}\"/>",
        match (value != flat, second) {
            (true, false) => "l",
            (true, true) => "r",
            (false, false) => "b",
            (false, true) => "t",
        }
    ));
    if let Some(l) = major {
        out.push_str(&format!(
            "<majorGridlines><spPr>{l}</spPr></majorGridlines>"
        ));
    }
    if let Some(l) = minor {
        out.push_str(&format!(
            "<minorGridlines><spPr>{l}</spPr></minorGridlines>"
        ));
    }
    out.push_str(title);
    if let Some(f) = n.kid(0x104E) {
        let id = f.u(0);
        let c = book
            .format(id)
            .unwrap_or_else(|| crate::office::format::builtin(id.into()).to_owned());
        out.push_str(&format!(
            "<numFmt formatCode=\"{}\" sourceLinked=\"0\"/>",
            escape(&c)
        ));
    }
    let mark = tick.and_then(|t| u8_at(t.d, 0)).unwrap_or(2);
    out.push_str(&format!(
        "<majorTickMark val=\"{}\"/>",
        ["none", "in", "out", "cross"][usize::from(mark & 3)]
    ));
    let small = tick.and_then(|t| u8_at(t.d, 1)).unwrap_or(0);
    out.push_str(&format!(
        "<minorTickMark val=\"{}\"/>",
        ["none", "in", "out", "cross"][usize::from(small & 3)]
    ));
    out.push_str(&format!(
        "<tickLblPos val=\"{}\"/>",
        ["none", "low", "high", "nextTo"][usize::from(place & 3)]
    ));
    out.push_str(&format!("<spPr>{own_line}</spPr>"));
    let turn = tick
        .filter(|t| t.d.len() >= 30 && t.u(24) & 0x20 == 0)
        .and_then(|t| turned(t.u(28)));
    out.push_str(&type_of(n, base, turn, book));
    out.push_str(&format!(
        "<crossAx val=\"{cross}\"/><crosses val=\"{}\"/>{crosses}{unit}</{tag}>",
        if second { "max" } else { "autoZero" }
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;
    impl Book for Plain {
        fn color(&self, i: u16) -> [u8; 3] {
            [i as u8, 0, 0]
        }
        fn font(&self, _: u16) -> Option<Font> {
            None
        }
        fn string(&self, _: &[u8]) -> Option<String> {
            Some("甲".into())
        }
        fn long_string(&self, _: &[u8]) -> Option<String> {
            Some("类".into())
        }
        fn format(&self, _: u16) -> Option<String> {
            None
        }
        fn formula(&self, _: &[u8]) -> Option<String> {
            None
        }
    }

    #[test]
    fn a_bar_chart() {
        let bar = [0u8, 0, 150, 0, 0, 0];
        let group = [0u8; 20];
        let mut number = vec![1u8, 0, 0, 0, 0, 0];
        number.extend(2.5f64.to_le_bytes());
        let r: Vec<(u16, &[u8])> = vec![
            (0x1002, &[0; 16]),
            (0x1033, &[]),
            (SERIES, &[0; 12]),
            (0x1033, &[]),
            (SERIES_TEXT, &[0; 4]),
            (0x1034, &[]),
            (AXIS_PARENT, &[0; 18]),
            (0x1033, &[]),
            (CHART_FORMAT, &group),
            (0x1033, &[]),
            (0x1017, &bar),
            (0x1034, &[]),
            (0x1034, &[]),
            (0x1034, &[]),
            (0x1065, &[1, 0]),
            (0x203, &number),
        ];
        let x = convert(r.into_iter(), &Plain);
        let e = crate::office::xml::parse(&x).expect(&x);
        let s = e.down("chart/plotArea/barChart/ser").expect(&x);
        assert_eq!(
            s.down("val/numRef/numCache/pt/v")
                .map(|v| v.words())
                .as_deref(),
            Some("2.5")
        );
        assert_eq!(
            s.down("spPr/solidFill/srgbClr").and_then(|c| c.at("val")),
            Some("180000")
        );
        assert_eq!(
            e.down("chart/plotArea/barChart/gapWidth")
                .and_then(|c| c.at("val")),
            Some("150")
        );
    }
}
