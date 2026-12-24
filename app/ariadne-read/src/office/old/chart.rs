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
    /// 不管套了几层。
    fn find(&self, id: u16) -> Option<&Node<'a>> {
        self.kids
            .iter()
            .find_map(|k| if k.id == id { Some(k) } else { k.find(id) })
    }
    fn u(&self, at: usize) -> u16 {
        u16_at(self.d, at).unwrap_or(0)
    }
    fn i(&self, at: usize) -> i16 {
        i16_at(self.d, at).unwrap_or(0)
    }

    /// 2007 起另存的一整段外观，和新格式里写的一样：填充和线（`which` 是这个部位的第几样）、
    /// 文字。空的一段是说“自动”。
    fn modern(&self, id: u16, which: u16) -> Option<&'a str> {
        let at = if id == SHAPE { 20 } else { 16 };
        self.all(id)
            .find(|n| id != SHAPE || n.u(12) == which)?
            .said(at)
    }

    /// 记录里从 `at` 起存的一段 XML。
    fn said(&self, at: usize) -> Option<&'a str> {
        let len = u32_at(self.d, at)? as usize;
        let x = std::str::from_utf8(self.d.get(at + 4..)?.get(..len)?).ok()?;
        Some(match x.strip_prefix("<?") {
            Some(x) => x.split_once("?>")?.1.trim(),
            None => x.trim(),
        })
    }

    /// 填充和线，写成 `<spPr>`；没有新的写法就用老的。
    fn shape(&self, which: u16, old: impl FnOnce() -> String) -> String {
        self.modern(SHAPE, which)
            .map_or_else(|| format!("<spPr>{}</spPr>", old()), str::to_owned)
    }

    /// 文字的样子，写成 `<txPr>`。
    fn words(&self, old: impl FnOnce() -> String) -> String {
        self.modern(WORDS, 0).map_or_else(old, str::to_owned)
    }

    /// 整张图多大，单位磅。
    fn size(&self) -> (f64, f64) {
        let f = |at| u32_at(self.d, at).map_or(0.0, |v| f64::from(v) / 65536.0);
        (f(8).max(20.0), f(12).max(20.0))
    }

    /// 自己定的位置。2003 年以前的文件只有 POS 记录，按图的四千分之几记着，四边各让开 4 磅。
    fn spot(&self, what: Spot, chart: &Node<'_>) -> String {
        if self.kid(LAYOUT).is_some() || self.kid(WALL_LAYOUT).is_some() {
            return self.place();
        }
        let (w, h) = chart.size();
        let edge = |v: i32, len: f64| (f64::from(v) / 4000.0 * (len - 8.0) + 4.0) / len;
        let part = |v: i32, len: f64| f64::from(v) / 4000.0 * (len - 8.0) / len;
        let four = |n: &Node<'_>, from: usize| {
            let f = |i: usize| u32_at(n.d, from + i * 4).map_or(0, |v| v as i32);
            [f(0), f(1), f(2), f(3)]
        };
        // 绘图区里框的位置，记在坐标轴组自己身上。
        let parent = chart.kid(AXIS_PARENT);
        let wall = parent.map_or([0; 4], |p| four(p, 2));
        let full = |v: [i32; 4], more: &str| {
            format!(
                "<layout><manualLayout>{more}<xMode val=\"edge\"/><yMode val=\"edge\"/><x val=\"{}\"/><y val=\"{}\"/><w val=\"{}\"/><h val=\"{}\"/></manualLayout></layout>",
                edge(v[0], w),
                edge(v[1], h),
                part(v[2], w),
                part(v[3], h)
            )
        };
        let by = |x: f64, y: f64| {
            if x == 0.0 && y == 0.0 {
                return String::new();
            }
            format!(
                "<layout><manualLayout><x val=\"{x}\"/><y val=\"{y}\"/></manualLayout></layout>"
            )
        };
        match what {
            Spot::Wall => {
                let own = chart.kid(0x1044).is_some_and(|p| p.u(0) & 0x18 == 0x18);
                if own && wall[2] > 0 && wall[3] > 0 {
                    full(wall, "<layoutTarget val=\"inner\"/>")
                } else {
                    String::new()
                }
            }
            Spot::Legend => {
                let v = four(self, 0);
                if u8_at(self.d, 16) == Some(7) && v[2] > 0 && v[3] > 0 {
                    full(v, "")
                } else {
                    String::new()
                }
            }
            Spot::Title => self.kid(POS).map_or_else(String::new, |p| {
                let v = four(p, 4);
                by(part(v[0], w), part(v[1], h))
            }),
            // 饼图的标签记的是转了几度、往外多远，别的图是绘图区里框的千分之几。
            Spot::Label => self.kid(POS).map_or_else(String::new, |p| {
                let v = four(p, 4).map(f64::from);
                let round = parent.is_some_and(|p| p.all(CHART_FORMAT).any(|g| g.kid(0x1019).is_some()));
                if !round {
                    return by(
                        v[0] / 1000.0 * part(wall[2], w),
                        v[1] / 1000.0 * part(wall[3], h),
                    );
                }
                if v[0] == 0.0 && v[1] == 0.0 {
                    return String::new();
                }
                format!(
                    "<layout><manualLayout><turn val=\"{}\"/><out val=\"{}\"/></manualLayout></layout>",
                    v[0],
                    v[1] / 2000.0 * w.min(h)
                )
            }),
        }
    }

    /// 2007 年起的文件里写的位置。
    fn place(&self) -> String {
        // 绘图区的多记着老版本里的位置。
        let (l, at) = match (self.kid(LAYOUT), self.kid(WALL_LAYOUT)) {
            (Some(l), _) => (l, 18),
            (_, Some(l)) => (l, 26),
            _ => return String::new(),
        };
        let mut out = String::new();
        if at > 18 {
            out.push_str(if l.u(16) & 1 != 0 {
                "<layoutTarget val=\"inner\"/>"
            } else {
                "<layoutTarget val=\"outer\"/>"
            });
        }
        for (i, k) in ["x", "y", "w", "h"].into_iter().enumerate() {
            let mode = match l.u(at + i * 2) {
                1 => "factor",
                2 => "edge",
                _ if i == 0 => return String::new(),
                _ => continue,
            };
            let v = f64_at(l.d, at + 8 + i * 8).unwrap_or(0.0);
            out.push_str(&format!("<{k}Mode val=\"{mode}\"/><{k} val=\"{v}\"/>"));
        }
        format!("<layout><manualLayout>{out}</manualLayout></layout>")
    }
}

/// 问的是哪一样东西的位置。
#[derive(Clone, Copy)]
enum Spot {
    Wall,
    Legend,
    Title,
    Label,
}

const POS: u16 = 0x104F;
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
const SHAPE: u16 = 0x8A4;
const WORDS: u16 = 0x8A5;
const LAYOUT: u16 = 0x89D;
const WALL_LAYOUT: u16 = 0x8A7;

/// 立体的怎么看。
fn view(n: &Node<'_>) -> String {
    let bits = n.u(12);
    // 饼没有高宽比，写的是厚薄。
    format!(
        "<view3D><rotX val=\"{}\"/><rotY val=\"{}\"/><hPercent val=\"{}\"/><depthPercent val=\"{}\"/><rAngAx val=\"{}\"/><perspective val=\"{}\"/></view3D>",
        n.i(2),
        n.i(0),
        n.u(6),
        n.u(8),
        u8::from(bits & 1 == 0 && bits & 0x10 != 0),
        n.u(4)
    )
}

/// 立体的柱是什么形状：方的还是圆的，往上缩不缩。
fn form(n: Option<&Node<'_>>) -> Option<&'static str> {
    let d = n?.kid(0x105F)?.d;
    Some(match (u8_at(d, 0)?, u8_at(d, 1)?) {
        (0, 1) => "pyramid",
        (0, 2) => "pyramidToMax",
        (1, 0) => "cylinder",
        (1, 1) => "cone",
        (1, 2) => "coneToMax",
        _ => "box",
    })
}

/// 图上另外的线：垂线、高低线、系列线，和涨跌柱；另给出数据标签的引线。
fn threads(g: &Node<'_>, book: &dyn Book) -> (String, String) {
    let mut lead = String::new();
    let mut out = String::new();
    let mut bars = Vec::new();
    for (i, k) in g.kids.iter().enumerate() {
        if k.id == 0x103D {
            bars.push((
                k.i(0),
                k.shape(0, || {
                    format!("{}{}", area(k, None, book), line(k, Some([0; 3]), book))
                }),
            ));
            continue;
        }
        if k.id != 0x101C {
            continue;
        }
        let tags = ["dropLines", "hiLowLines", "serLines", "leaderLines"];
        let Some(tag) = tags.get(usize::from(k.u(0))) else {
            continue;
        };
        // 样子写在紧跟着的记录里，新的写法压过老的。
        let mut look = String::new();
        for n in &g.kids[i + 1..] {
            match n.id {
                LINE_FORMAT => look = format!("<spPr>{}</spPr>", edge(n, Some([0; 3]), book)),
                SHAPE => {
                    if let Some(x) = n.said(20) {
                        look = x.to_owned();
                    }
                    break;
                }
                _ => break,
            }
        }
        let to = if k.u(0) == 3 { &mut lead } else { &mut out };
        to.push_str(&format!("<{tag}>{look}</{tag}>"));
    }
    if let Some((gap, _)) = bars.first() {
        out.push_str(&format!("<upDownBars><gapWidth val=\"{gap}\"/>"));
        for ((_, look), tag) in bars.iter().zip(["upBars", "downBars"]) {
            out.push_str(&format!("<{tag}>{look}</{tag}>"));
        }
        out.push_str("</upDownBars>");
    }
    (out, lead)
}

/// 复合饼图：怎么分、旁边那个多大、隔多远。
fn split(k: &Node<'_>, g: &Node<'_>) -> String {
    let mut out = format!(
        "<ofPieType val=\"{}\"/><gapWidth val=\"{}\"/><secondPieSize val=\"{}\"/>",
        if u8_at(k.d, 0) == Some(2) {
            "bar"
        } else {
            "pie"
        },
        k.i(10),
        k.i(8)
    );
    if u8_at(k.d, 1) == Some(1) {
        return out;
    }
    let (kind, at) = match k.u(2) {
        0 => ("pos", f64::from(k.i(4))),
        1 => ("val", f64_at(k.d, 12).unwrap_or(0.0)),
        2 => ("percent", f64::from(k.i(6))),
        _ => ("cust", 0.0),
    };
    out.push_str(&format!(
        "<splitType val=\"{kind}\"/><splitPos val=\"{at}\"/>"
    ));
    if let Some(c) = g.kid(0x1067).filter(|_| kind == "cust") {
        out.push_str("<custSplit>");
        for i in 0..usize::from(c.u(0)) {
            if u8_at(c.d, 2 + i / 8).unwrap_or(0) >> (i % 8) & 1 != 0 {
                out.push_str(&format!("<secondPiePt val=\"{i}\"/>"));
            }
        }
        out.push_str("</custSplit>");
    }
    out
}

/// 数值轴用“万”“百万”作单位。
fn units(n: &Node<'_>) -> String {
    let Some(m) = n.kid(0x857) else {
        return String::new();
    };
    let names = [
        "hundreds",
        "thousands",
        "tenThousands",
        "hundredThousands",
        "millions",
        "tenMillions",
        "hundredMillions",
        "billions",
        "trillions",
    ];
    let unit = match usize::from(m.u(4)) {
        0 => return String::new(),
        i @ 1..=9 => format!("<builtInUnit val=\"{}\"/>", names[i - 1]),
        _ => format!("<custUnit val=\"{}\"/>", f64_at(m.d, 6).unwrap_or(1.0)),
    };
    let label = if m.u(14) & 2 != 0 {
        let words = n.kid(0x854).map(|b| b.words(String::new));
        format!("<dispUnitsLbl>{}</dispUnitsLbl>", words.unwrap_or_default())
    } else {
        String::new()
    };
    format!("<dispUnits>{unit}{label}</dispUnits>")
}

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
            // 单位的标签单独包着，不然会和轴自己的字混在一起。
            0x854 if deep < 40 && u16_at(d, 4) == Some(0x10) => out.push(Node {
                id,
                d,
                kids: grow(it, deep + 1),
            }),
            0x855 if u16_at(d, 4) == Some(0x10) => break,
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

/// 文字后面的底色和边框；没说的就是没有。
fn backing(t: &Node<'_>, book: &dyn Book) -> String {
    t.kid(FRAME)
        .map(|f| {
            f.shape(0, || {
                format!("{}{}", area(f, None, book), line(f, None, book))
            })
        })
        .unwrap_or_default()
}

fn title(
    t: &Node<'_>,
    base: Option<u16>,
    up: bool,
    chart: &Node<'_>,
    book: &dyn Book,
) -> Option<String> {
    let back = backing(t, book);
    let place = t.spot(Spot::Title, chart);
    let s = t
        .kid(SERIES_TEXT)
        .and_then(|s| book.string(s.d.get(2..)?))
        .filter(|s| !s.trim().is_empty());
    let Some(s) = s else {
        // 没写字的是自动的标题：一个系列就写它的名字。
        let words = match t.modern(WORDS, 0) {
            Some(w) => w.to_owned(),
            None if t.u(24) & 0x40 == 0 => type_of(t, base, None, book),
            None => return None,
        };
        return Some(format!(
            "<title>{place}<overlay val=\"0\"/>{back}{words}</title><autoTitleDeleted val=\"0\"/>"
        ));
    };
    // 一段段字体不一样的，按开头那段。
    let mut f = t
        .kid(0x1050)
        .filter(|r| r.u(0) > 0)
        .map(|r| r.u(4))
        .or_else(|| t.kid(0x1026).map(|f| f.u(0)))
        .or(base)
        .and_then(|i| book.font(i));
    // 颜色不是自动的，以这里写的为准。
    if let (Some(f), 0) = (&mut f, t.u(24) & 1) {
        let c = t.d.get(4..7).map(|c| [c[0], c[1], c[2]]);
        f.color = c.or(f.color);
    }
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
        "<title><tx><rich><bodyPr{b}/>{body}</rich></tx>{place}<overlay val=\"0\"/>{back}</title>"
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
    let mut stand = String::new();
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
                // 不靠边的，靠哪边另外写着。
                let side = match (u8_at(l.d, 16).unwrap_or(3), l.kid(LAYOUT)) {
                    (7, Some(n)) => (n.u(16) >> 1 & 15) as u8,
                    (s, _) => s,
                };
                let side = ["b", "tr", "t", "r", "l"]
                    .get(usize::from(side))
                    .unwrap_or(&"r");
                let f = l.words(|| {
                    l.kid(TEXT)
                        .map(|t| type_of(t, base, None, book))
                        .unwrap_or_default()
                });
                let old = |f: &Node<'_>| format!("{}{}", area(f, None, book), line(f, None, book));
                let b = l
                    .kid(FRAME)
                    .map(|f| f.shape(0, || old(f)))
                    .unwrap_or_default();
                legend = format!(
                    "<legend><legendPos val=\"{side}\"/>{}<overlay val=\"0\"/>{b}{f}</legend>",
                    l.spot(Spot::Legend, chart)
                );
            }
            if own.is_empty() {
                continue;
            }
            let Some(kind) = g
                .kids
                .iter()
                .find(|k| matches!(k.id, 0x1017..=0x101B | 0x103E..=0x1040 | 0x1061))
            else {
                continue;
            };
            let group_style = g.kid(DATA_FORMAT);
            let deep = g.kid(0x103A);
            if let Some(d) = deep {
                stand = view(d);
            }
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
                deep: false,
                group: group_style,
                vary,
            };
            let (tag, head, tail) = match kind.id {
                0x1017 => {
                    flat |= bits & 1 != 0;
                    let p = pack(bits & 2 != 0, bits & 4 != 0);
                    // 立体的可以一个系列一排。
                    let rows = deep.is_some_and(|d| d.u(12) & 2 == 0);
                    let p = if p == "standard" && !rows {
                        "clustered"
                    } else {
                        p
                    };
                    (
                        "barChart",
                        format!(
                            "<barDir val=\"{}\"/><grouping val=\"{p}\"/>{}",
                            if bits & 1 != 0 { "bar" } else { "col" },
                            form(group_style)
                                .filter(|_| deep.is_some())
                                .map(|f| format!("<shape val=\"{f}\"/>"))
                                .unwrap_or_default()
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
                0x1061 => {
                    round = true;
                    shape.pie = true;
                    ("ofPieChart", split(kind, g), String::new())
                }
                0x103F => (
                    "surfaceChart",
                    format!("<wireframe val=\"{}\"/>", u8::from(kind.u(0) & 1 == 0)),
                    String::new(),
                ),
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
            let tag = match (tag, deep) {
                (_, None) => tag,
                ("barChart", _) => "bar3DChart",
                ("lineChart", _) => "line3DChart",
                ("areaChart", _) => "area3DChart",
                ("pieChart", _) => "pie3DChart",
                ("surfaceChart", _) => "surface3DChart",
                _ => tag,
            };
            shape.deep = deep.is_some();
            plot.push_str(&format!(
                "<{tag}>{head}<varyColors val=\"{}\"/>",
                u8::from(vary)
            ));
            let (threads, lead) = threads(g, book);
            let lead = if kind.id == 0x1019 && kind.u(4) & 2 != 0 {
                format!("<showLeaderLines val=\"1\"/>{lead}")
            } else {
                String::new()
            };
            for (i, s) in own {
                let mut labels = labels(chart, i, book);
                if !labels.is_empty() {
                    labels.push_str(&lead);
                }
                let more = Extra {
                    labels,
                    lines: helpers(chart, &series, i, book),
                };
                plot.push_str(&one_series(i, s, &shape, more, &cache, book));
            }
            plot.push_str(tail.as_str());
            plot.push_str(&threads);
            if let Some(d) = deep {
                plot.push_str(&format!("<gapDepth val=\"{}\"/>", d.u(10)));
            }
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
            let of = |kind: u16| parent.all(0x101D).find(move |n| n.u(0) == kind);
            let cats = of(0).and_then(|n| n.kid(0x1020));
            // 每根轴从另一根的哪儿穿过，记在另一根上。
            let across = if scatter {
                [cross(of(1)), cross(of(0))]
            } else {
                let at = cats.map_or(1, |c| c.u(0));
                let max = cats.is_some_and(|c| c.u(6) & 2 != 0);
                [
                    cross(of(1)),
                    match (max, at) {
                        (true, _) => "<crosses val=\"max\"/>".into(),
                        (_, 0 | 1) => "<crosses val=\"autoZero\"/>".into(),
                        _ => format!("<crossesAt val=\"{at}\"/>"),
                    },
                ]
            };
            let middle = cats.is_some_and(|c| c.u(6) & 1 == 0);
            if let Some(t) = parent.kid(0x1063).or_else(|| chart.kid(0x1063)) {
                let look = t
                    .find(FRAME)
                    .map(|f| f.shape(0, || line(f, Some([0; 3]), book)))
                    .unwrap_or_default();
                let on = |i: u16| t.u(0) >> i & 1;
                axes.push_str(&format!(
                    "<dTable>{look}<showHorzBorder val=\"{}\"/><showVertBorder val=\"{}\"/><showOutline val=\"{}\"/><showKeys val=\"{}\"/>{}</dTable>",
                    on(0),
                    on(1),
                    on(2),
                    on(3),
                    t.words(|| {
                        t.find(TEXT)
                            .map(|t| type_of(t, base, None, book))
                            .unwrap_or_default()
                    })
                ));
            }
            for n in parent.all(0x101D) {
                let kind = n.u(0);
                if kind > 1 {
                    // 立体图往里走的那根轴，写着每个系列的名字。
                    let e = axis(
                        n,
                        false,
                        false,
                        false,
                        false,
                        (900, 901),
                        "",
                        "",
                        base,
                        book,
                    );
                    axes.push_str(&e.replace("catAx>", "serAx>"));
                    continue;
                }
                let t = names(if kind == 0 { 3 } else { 2 })
                    .and_then(|t| title(t, base, (kind == 1) != flat, chart, book))
                    .unwrap_or_default();
                axes.push_str(&axis(
                    n,
                    kind == 1,
                    scatter,
                    flat,
                    second,
                    ids,
                    &t,
                    &format!(
                        "{}{}",
                        across[usize::from(kind == 1)],
                        if kind == 1 && middle {
                            "<crossBetween val=\"midCat\"/>"
                        } else {
                            ""
                        }
                    ),
                    base,
                    book,
                ));
            }
        }
    }
    let head = chart
        .all(TEXT)
        .find(|t| t.kid(0x1027).is_some_and(|l| l.u(0) == 1))
        .and_then(|t| title(t, base, false, chart, book));
    let head = head.unwrap_or_else(|| "<autoTitleDeleted val=\"1\"/>".into());
    let wall = frame
        .map(|f| {
            f.shape(0, || {
                format!("{}{}", area(f, None, book), line(f, None, book))
            })
        })
        .unwrap_or_default();
    // 整张图的底：自动的是白底黑框。
    let paper = chart.kid(FRAME).map_or_else(
        || "<spPr><noFill/><ln><noFill/></ln></spPr>".to_owned(),
        |f| {
            f.shape(0, || {
                format!(
                    "{}{}",
                    area(f, Some([255; 3]), book),
                    line(f, Some([0; 3]), book)
                )
            })
        },
    );
    let gap = match chart.kid(0x1044).map_or(0, |p| p.u(2)) & 0xFF {
        1 => "zero",
        2 => "span",
        _ => "gap",
    };
    let words = chart.words(|| {
        base.and_then(|i| book.font(i))
            .map(|f| {
                format!(
                    "<txPr><bodyPr/><p><pPr>{}</pPr></p></txPr>",
                    look(&f, "defRPr")
                )
            })
            .unwrap_or_default()
    });
    let lang = words
        .split_once("lang=\"")
        .and_then(|(_, l)| l.split_once('"'))
        .map(|(l, _)| format!("<lang val=\"{l}\"/>"))
        .unwrap_or_default();
    format!(
        "<chartSpace {NS}>{lang}<chart>{head}{stand}<plotArea>{}{plot}{axes}{wall}</plotArea>{legend}<plotVisOnly val=\"1\"/><dispBlanksAs val=\"{gap}\"/></chart>{paper}{words}</chartSpace>",
        chart.spot(Spot::Wall, chart)
    )
}

/// 系列上另外挂着的：数据标签，趋势线和误差线。
struct Extra {
    labels: String,
    lines: String,
}

/// 单独说过样子的数据标签。
fn labels(chart: &Node<'_>, series: usize, book: &dyn Book) -> String {
    let (mut own, mut whole) = (String::new(), String::new());
    for t in chart.all(TEXT) {
        let Some(l) = t
            .kid(0x1027)
            .filter(|l| l.u(0) == 4 && usize::from(l.u(2)) == series)
        else {
            continue;
        };
        let bits = t.u(24);
        let on = |b: bool| u8::from(b);
        let mut out = String::new();
        if bits & 0x40 != 0 {
            out.push_str("<delete val=\"1\"/>");
        }
        let said = t
            .kid(SERIES_TEXT)
            .filter(|_| bits & 0x10 == 0)
            .and_then(|s| book.string(s.d.get(2..)?));
        if let Some(s) = said.filter(|s| !s.is_empty()) {
            out.push_str(&format!(
                "<tx><rich><p><r><t>{}</t></r></p></rich></tx>",
                escape(&s)
            ));
        }
        if let Some(c) = t.kid(0x104E).and_then(|f| book.format(f.u(0))) {
            out.push_str(&format!(
                "<numFmt formatCode=\"{}\" sourceLinked=\"0\"/>",
                escape(&c)
            ));
        }
        out.push_str(&backing(t, book));
        out.push_str(&t.spot(Spot::Label, chart));
        out.push_str(&t.words(|| type_of(t, None, None, book)));
        let side = match t.u(28) & 15 {
            1 => "outEnd",
            2 => "inEnd",
            3 => "ctr",
            4 => "inBase",
            5 => "t",
            6 => "b",
            7 => "l",
            8 => "r",
            9 => "bestFit",
            _ => "",
        };
        if !side.is_empty() {
            out.push_str(&format!("<dLblPos val=\"{side}\"/>"));
        }
        if let Some(m) = t.kid(0x86B)
            && let Some(s) = u16_at(m.d, 14).filter(|n| *n > 0).and_then(|n| {
                let (n, wide) = (usize::from(n), u8_at(m.d, 16)? & 1 != 0);
                let d = m.d.get(17..17 + if wide { n * 2 } else { n })?;
                Some(if wide {
                    let u: Vec<u16> = d
                        .chunks(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&u)
                } else {
                    d.iter().map(|c| char::from(*c)).collect()
                })
            })
        {
            out.push_str(&format!("<separator>{}</separator>", escape(&s)));
        }
        // 2007 起显示哪几样写在补充的记录里。
        let shown = match t.kid(0x86B) {
            Some(m) => {
                let f = m.u(12);
                [f & 4 != 0, f & 2 != 0, f & 1 != 0, f & 8 != 0, f & 16 != 0]
            }
            None => [
                bits & 4 != 0,
                bits & 0x4800 != 0,
                false,
                bits & 0x1800 != 0,
                bits & 0x2000 != 0,
            ],
        };
        out.push_str(&format!(
            "<showLegendKey val=\"{}\"/><showVal val=\"{}\"/><showCatName val=\"{}\"/><showSerName val=\"{}\"/><showPercent val=\"{}\"/><showBubbleSize val=\"{}\"/>",
            bits >> 1 & 1,
            on(shown[0]),
            on(shown[1]),
            on(shown[2]),
            on(shown[3]),
            on(shown[4])
        ));
        if l.u(4) == 0xFFFF {
            whole = out;
        } else {
            own.push_str(&format!("<dLbl><idx val=\"{}\"/>{out}</dLbl>", l.u(4)));
        }
    }
    own + &whole
}

/// 趋势线、误差线在老格式里也算一个系列，指着它跟的那个。
fn helpers(chart: &Node<'_>, series: &[&Node<'_>], i: usize, book: &dyn Book) -> String {
    let mine: Vec<(usize, &Node<'_>)> = series
        .iter()
        .enumerate()
        .filter(|(_, x)| x.kid(0x104A).is_some_and(|p| usize::from(p.u(0)) == i + 1))
        .map(|(n, x)| (n, *x))
        .collect();
    let side = |x: &Node<'_>| x.kid(0x105B).and_then(|e| u8_at(e.d, 0));
    let mut out = String::new();
    for (n, x) in &mine {
        // 往两头的误差线分成两个系列存，样子以往下的那个为准。
        let twin = side(x)
            .filter(|k| k % 2 == 1)
            .and_then(|k| mine.iter().find(|(_, y)| side(y) == Some(k + 1)));
        out.push_str(&helper(x, twin.map_or(*x, |t| t.1), chart, *n, book));
    }
    out
}

fn helper(s: &Node<'_>, like: &Node<'_>, chart: &Node<'_>, n: usize, book: &dyn Book) -> String {
    let shape = like
        .all(DATA_FORMAT)
        .find(|f| f.u(0) == 0xFFFF)
        .map(|f| f.shape(0, || line(f, Some([0; 3]), book)))
        .unwrap_or_default();
    let num = |n: &Node<'_>, at: usize| f64_at(n.d, at).filter(|v| v.is_finite());
    let mut out = String::new();
    if let Some(t) = s.kid(0x104B) {
        let (kind, order) = (u8_at(t.d, 0).unwrap_or(0), u8_at(t.d, 1).unwrap_or(1));
        let name = s.kid(SERIES_TEXT).and_then(|t| book.string(t.d.get(2..)?));
        out.push_str("<trendline>");
        if let Some(n) = name {
            out.push_str(&format!("<name>{}</name>", escape(&n)));
        }
        out.push_str(&shape);
        let kind = match kind {
            0 if order <= 1 => "linear",
            0 => "poly",
            1 => "exp",
            2 => "log",
            3 => "power",
            _ => "movingAvg",
        };
        out.push_str(&format!(
            "<trendlineType val=\"{kind}\"/><order val=\"{order}\"/><period val=\"{order}\"/>"
        ));
        for (k, at) in [("forward", 12), ("backward", 20), ("intercept", 2)] {
            if let Some(v) = num(t, at).filter(|v| k == "intercept" || *v != 0.0) {
                out.push_str(&format!("<{k} val=\"{v}\"/>"));
            }
        }
        out.push_str(&format!(
            "<dispRSqr val=\"{}\"/><dispEq val=\"{}\"/>",
            u8_at(t.d, 11).unwrap_or(0) & 1,
            u8_at(t.d, 10).unwrap_or(0) & 1
        ));
        let own = labels(chart, n, book);
        if !own.is_empty() {
            out.push_str(&format!("<trendlineLbl>{own}</trendlineLbl>"));
        }
        out.push_str("</trendline>");
    }
    if let Some(e) = s.kid(0x105B) {
        let k = u8_at(e.d, 0).unwrap_or(3);
        let kind = ["cust", "percentage", "fixedVal", "stdDev", "cust", "stdErr"]
            .get(usize::from(u8_at(e.d, 1).unwrap_or(2)))
            .unwrap_or(&"fixedVal");
        out.push_str(&format!(
            "<errBars><errDir val=\"{}\"/><errBarType val=\"{}\"/><errValType val=\"{kind}\"/><noEndCap val=\"{}\"/><val val=\"{}\"/>{shape}</errBars>",
            if k <= 2 { "x" } else { "y" },
            if k % 2 == 1 { "plus" } else { "minus" },
            u8::from(u8_at(e.d, 2) == Some(0)),
            num(e, 4).unwrap_or(0.0)
        ));
    }
    out
}

/// 数字格式。图表里存的 `m/d/yyyy` 是说“系统的短日期”。
fn coded(id: u16, book: &dyn Book) -> String {
    use crate::office::format::builtin;
    match book.format(id) {
        Some(c) if c == "m/d/yyyy" => builtin(14),
        Some(c) => c,
        None => builtin(id.into()),
    }
}

/// 另一根轴从这根数值轴的哪儿穿过。
fn cross(n: Option<&Node<'_>>) -> String {
    let Some(v) = n.and_then(|n| n.kid(0x101F)) else {
        return "<crosses val=\"autoZero\"/>".into();
    };
    let g = v.u(40);
    if g & 0x80 != 0 {
        return "<crosses val=\"max\"/>".into();
    }
    if g & 0x10 != 0 {
        return "<crosses val=\"autoZero\"/>".into();
    }
    let at = f64_at(v.d, 32).unwrap_or(0.0);
    let at = if g & 0x20 != 0 { 10f64.powf(at) } else { at };
    format!("<crossesAt val=\"{at}\"/>")
}

struct Drawn<'n, 'a> {
    line: bool,
    scatter: bool,
    bubble: bool,
    pie: bool,
    deep: bool,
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
    more: Extra,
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
    // 用第几种颜色，另外写着。
    let tint = s
        .all(DATA_FORMAT)
        .find(|f| f.u(0) == 0xFFFF && f.d.len() >= 6)
        .map_or(i, |f| usize::from(f.u(4)));
    let mut out = format!("<ser><idx val=\"{tint}\"/><order val=\"{i}\"/>");
    if let Some(t) = s.kid(SERIES_TEXT).and_then(|t| book.string(t.d.get(2..)?)) {
        out.push_str(&format!("<tx><strRef><strCache><ptCount val=\"1\"/><pt idx=\"0\"><v>{}</v></pt></strCache></strRef></tx>", escape(&t)));
    } else if let Some(f) = link(0) {
        out.push_str(&format!("<tx><strRef><f>{}</f></strRef></tx>", escape(&f)));
    }
    let looks: Vec<&Node<'_>> = s.all(DATA_FORMAT).collect();
    let whole = looks.iter().find(|f| f.u(0) == 0xFFFF).copied();
    let paint = |f: &Node<'_>, n: usize| {
        // 立体的折线是一条带子，颜色是填充的。
        if how.line && !how.deep {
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
    let style = whole.filter(|w| w.kid(SHAPE).is_some()).or(style);
    let look = style.unwrap_or(&blank);
    out.push_str(&look.shape(0, || paint(look, tint)));
    let modern = look.kid(SHAPE).is_some();
    if let Some(f) = form(whole).filter(|_| how.deep) {
        out.push_str(&format!("<shape val=\"{f}\"/>"));
    }
    if how.line {
        let m = whole
            .and_then(|w| w.kid(MARKER))
            .or_else(|| how.group.and_then(|g| g.kid(MARKER)));
        let spot = |old: String| look.modern(SHAPE, 1).map_or(old, str::to_owned);
        out.push_str(&match m {
            Some(m) if m.u(10) & 1 == 0 => {
                let kinds = ["none", "square", "diamond", "triangle", "x", "star", "dash", "dash", "circle", "plus"];
                let k = kinds.get(usize::from(m.u(8))).unwrap_or(&"circle");
                let size = u32_at(m.d, 16).unwrap_or(100) / 20;
                let (fore, back) = (book.color(m.u(12)), book.color(m.u(14)));
                let inside = if m.u(10) & 0x10 != 0 { "<noFill/>".into() } else { solid(back) };
                let edge = if m.u(10) & 0x20 != 0 { "<ln><noFill/></ln>".into() } else { format!("<ln w=\"9525\">{}</ln>", solid(fore)) };
                let s = spot(format!("<spPr>{inside}{edge}</spPr>"));
                format!("<marker><symbol val=\"{k}\"/><size val=\"{size}\"/>{s}</marker>")
            }
            // 新版本里“自动”的标记，什么都不写。
            _ if modern => String::new(),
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
            "<dPt><idx val=\"{n}\"/>{burst}{}</dPt>",
            f.shape(0, || paint(f, if how.vary || how.pie { n } else { i }))
        ));
    }
    if (how.pie || how.vary) && !how.line && !modern {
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
    if !more.labels.is_empty() {
        out.push_str(&format!("<dLbls>{}</dLbls>", more.labels));
    } else if label != 0 {
        let on = |b: bool| u8::from(b);
        out.push_str(&format!(
            "<dLbls><showLegendKey val=\"0\"/><showVal val=\"{}\"/><showCatName val=\"{}\"/><showSerName val=\"0\"/><showPercent val=\"{}\"/><showBubbleSize val=\"0\"/></dLbls>",
            on(label & 1 != 0),
            on(label & 0x14 != 0),
            on(label & 6 != 0)
        ));
    }
    out.push_str(&more.lines);
    let code = |id: u8| {
        let f = s
            .all(LINK)
            .find(|l| u8_at(l.d, 0) == Some(id))
            .map_or(0, |l| l.u(4));
        coded(f, book)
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
    crosses: &str,
    base: Option<u16>,
    book: &dyn Book,
) -> String {
    // 日期轴：另有一条记录写着按日、按月还是按年。
    let dates = n
        .kid(0x1062)
        .filter(|d| !value && !scatter && d.u(16) & 0x10 != 0);
    let tag = match (value || scatter, dates) {
        (true, _) => "valAx",
        (_, Some(_)) => "dateAx",
        _ => "catAx",
    };
    let (own, cross) = if value { (ids.1, ids.0) } else { ids };
    let mut out = format!("<{tag}><axId val=\"{own}\"/><scaling>");
    let mut unit = String::new();
    let mut back = false;
    let mut skip = String::new();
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
    if let Some(d) = dates {
        let name = |v: u16| ["days", "months", "years"][usize::from(v.min(2))];
        if d.u(16) & 0x20 == 0 {
            unit = format!("<baseTimeUnit val=\"{}\"/>", name(d.u(12)));
        }
        if d.u(16) & 4 == 0 {
            unit.push_str(&format!(
                "<majorUnit val=\"{}\"/><majorTimeUnit val=\"{}\"/>",
                d.u(4),
                name(d.u(6))
            ));
        }
        for (k, bit, at) in [("min", 1, 0), ("max", 2, 2)] {
            if d.u(16) & bit == 0 {
                out.push_str(&format!("<{k} val=\"{}\"/>", d.u(at)));
            }
        }
    }
    if let Some(c) = n.kid(0x1020) {
        let g = c.u(6);
        back = g & 4 != 0;
        if n.kid(SHAPE).is_none() || c.u(2) > 1 {
            skip = format!("<tickLblSkip val=\"{}\"/>", c.u(2).max(1));
        }
        skip.push_str(&format!("<tickMarkSkip val=\"{}\"/>", c.u(4).max(1)));
    }
    out.push_str(&format!(
        "<orientation val=\"{}\"/></scaling>",
        if back { "maxMin" } else { "minMax" }
    ));
    let tick = n.kid(0x101E);
    let place = tick.and_then(|t| u8_at(t.d, 2)).unwrap_or(3);
    // 坐标轴的线、网格线跟在各自的编号后面。
    let mut now = 9;
    let mut own_line = n.shape(0, String::new);
    let (mut major, mut minor) = (None, None);
    let mut gone = false;
    for k in &n.kids {
        match k.id {
            0x1021 => {
                now = k.u(0);
                match now {
                    1 => major = Some(n.shape(1, String::new)),
                    2 => minor = Some(n.shape(2, String::new)),
                    _ => {}
                }
            }
            LINE_FORMAT => {
                // 轴线上写着整根轴显不显示。
                gone |= now == 0 && k.u(8) & 4 == 0 && n.kid(0x852).is_some();
                let l = n.shape(now, || edge(k, Some([0; 3]), book));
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
        "<delete val=\"{}\"/><axPos val=\"{}\"/>",
        u8::from(gone),
        match (value != flat, second) {
            (true, false) => "l",
            (true, true) => "r",
            (false, false) => "b",
            (false, true) => "t",
        }
    ));
    if let Some(l) = major {
        out.push_str(&format!("<majorGridlines>{l}</majorGridlines>"));
    }
    if let Some(l) = minor {
        out.push_str(&format!("<minorGridlines>{l}</minorGridlines>"));
    }
    out.push_str(title);
    if value {
        out.push_str(&units(n));
    }
    if let Some(f) = n.kid(0x104E) {
        let id = f.u(0);
        let c = coded(id, book);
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
    out.push_str(&own_line);
    let turn = tick
        .filter(|t| t.d.len() >= 30 && t.u(24) & 0x20 == 0)
        .and_then(|t| turned(t.u(28)));
    out.push_str(&n.words(|| type_of(n, base, turn, book)));
    out.push_str(&format!(
        "<crossAx val=\"{cross}\"/>{crosses}{skip}{unit}</{tag}>"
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

    /// 2007 起存的外观照用，标题没写字就是自动的。
    #[test]
    fn modern_looks() {
        let text = |id: u16, which: u16, x: &str| {
            let mut d = vec![0u8; if id == SHAPE { 20 } else { 16 }];
            d[12..14].copy_from_slice(&which.to_le_bytes());
            d.extend((x.len() as u32).to_le_bytes());
            d.extend(x.as_bytes());
            d
        };
        let fill = text(
            SHAPE,
            0,
            "<?xml version=\"1.0\"?>\r\n<a:spPr xmlns:a=\"u\"><a:noFill/></a:spPr>",
        );
        let words = text(
            WORDS,
            0,
            "<a:txPr xmlns:a=\"u\"><a:p><a:endParaRPr lang=\"ja-JP\"/></a:p></a:txPr>",
        );
        let mut place = vec![0u8; 60];
        place[16] = 2 << 1;
        let mut legend = vec![0u8; 20];
        legend[16] = 7;
        let r: Vec<(u16, &[u8])> = vec![
            (0x1002, &[0; 16]),
            (0x1033, &[]),
            (AXIS_PARENT, &[0; 18]),
            (0x1033, &[]),
            (CHART_FORMAT, &[0; 20]),
            (0x1033, &[]),
            (0x1017, &[0, 0, 150, 0, 0, 0]),
            (0x1015, &legend),
            (0x1033, &[]),
            (LAYOUT, &place),
            (0x1034, &[]),
            (0x1034, &[]),
            (0x1034, &[]),
            (FRAME, &[0; 4]),
            (0x1033, &[]),
            (SHAPE, &fill),
            (0x1034, &[]),
            (TEXT, &[0; 32]),
            (0x1033, &[]),
            (0x1027, &[1, 0, 0, 0, 0, 0]),
            (WORDS, &words),
            (0x1034, &[]),
            (WORDS, &words),
            (0x1034, &[]),
        ];
        let x = convert(r.into_iter(), &Plain);
        let e = crate::office::xml::parse(&x).expect(&x);
        assert!(e.down("spPr/noFill").is_some(), "{x}");
        assert_eq!(e.val("lang"), Some("ja-JP"));
        let t = e.down("chart/title").expect(&x);
        assert!(t.kid("tx").is_none() && t.kid("txPr").is_some(), "{x}");
        assert_eq!(
            e.down("chart/legend").and_then(|l| l.val("legendPos")),
            Some("t")
        );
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
