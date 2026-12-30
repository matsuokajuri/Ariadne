//! 两种存法都读成的同一份内容。长度的单位是点，样子都已经从样式一层层算好。

use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ink {
    pub rgb: [u8; 3],
    /// 多不透明，0 到 1。
    pub a: f64,
}

pub const BLACK: Ink = Ink {
    rgb: [0; 3],
    a: 1.0,
};

impl Ink {
    /// 各份都是 0 到 1。
    pub fn new(rgb: [f64; 3], a: f64) -> Ink {
        Ink {
            rgb: rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8),
            a: a.clamp(0.0, 1.0),
        }
    }

    pub fn cmyk([c, m, y, k]: [f64; 4], a: f64) -> Ink {
        Ink::new([c, m, y].map(|v| (1.0 - v) * (1.0 - k)), a)
    }

    pub fn hex(self) -> String {
        let [r, g, b] = self.rgb;
        format!("{r:02X}{g:02X}{b:02X}")
    }
}

/// `$b` 里写了的盖掉 `$a` 里的。
macro_rules! lay {
    ($a:expr, $b:expr; $($f:ident)*) => { $(
        if $b.$f.is_some() {
            $a.$f.clone_from(&$b.$f);
        }
    )* };
}

/// 字的样子；没写的看上一层。
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Look {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub size: Option<f64>,
    pub font: Option<String>,
    pub ink: Option<Ink>,
    pub back: Option<Option<Ink>>,
    /// 0 没有，1 单线，2 双线，3 波浪线。
    pub under: Option<u8>,
    pub strike: Option<u8>,
    /// 1 全大写，2 小型大写，3 首字母大写。
    pub caps: Option<u8>,
    /// 1 上标，2 下标。
    pub script: Option<u8>,
    /// 抬高多少点。
    pub raise: Option<f64>,
    /// 字距，字号的几分之几。
    pub track: Option<f64>,
}

impl Look {
    pub fn over(&mut self, top: &Look) {
        lay!(self, top; bold italic size font ink back under strike caps script raise track);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    Times(f64),
    AtLeast(f64),
    Exact(f64),
    /// 行与行之间空多少。
    Between(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Center,
    Justify,
    /// 按文字的方向。
    Natural,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub at: f64,
    /// 0 左，1 中，2 右，3 小数点。
    pub kind: u8,
    pub lead: String,
}

/// 段落的样子。
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Form {
    pub way: Option<Way>,
    pub left: Option<f64>,
    pub right: Option<f64>,
    /// 首行从哪里开始，从正文的边算起，不是从左缩进算起。
    pub first: Option<f64>,
    pub before: Option<f64>,
    pub after: Option<f64>,
    pub lead: Option<Lead>,
    pub back: Option<Option<Ink>>,
    /// 段落的边线和画在哪几边：上 1、下 2、左 4、右 8。
    pub rule: Option<Option<Edge>>,
    pub sides: Option<u8>,
    pub stops: Option<Vec<Stop>>,
    pub turn: Option<bool>,
    pub keep: Option<bool>,
    pub next: Option<bool>,
    pub rtl: Option<bool>,
}

impl Form {
    pub fn over(&mut self, top: &Form) {
        lay!(self, top; way left right first before after lead back rule sides stops turn keep next rtl);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dash {
    Solid,
    Dots,
    Dashes,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub wide: f64,
    pub ink: Ink,
    pub dash: Dash,
}

/// 图片的数据，多处共用一份。
pub type Bytes = Arc<Vec<u8>>;

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Plain(Ink),
    Ramp {
        round: bool,
        /// 往哪边变：0 往右，顺时针的度数。
        angle: f64,
        stops: Vec<(f64, Ink)>,
    },
    Picture {
        data: Bytes,
        spread: Spread,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    Natural,
    Stretch,
    Tile,
}

/// 行首的记号。
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub look: Look,
    /// 记号、文字各从哪里开始。
    pub at: f64,
    pub words: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Para {
    pub form: Form,
    pub look: Look,
    pub label: Option<Label>,
    /// 几级标题，1 起。
    pub level: Option<u8>,
    /// 从这一段起换成第几节的版面。
    pub section: Option<usize>,
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug)]
pub enum Run {
    Text {
        text: String,
        look: Look,
        link: Option<String>,
    },
    Line,
    Page,
    Column,
    /// 页码、总页数。
    Number(Look),
    Count(Look),
    Note {
        end: bool,
        story: Story,
    },
    Remark {
        who: String,
        when: String,
        text: String,
    },
    Thing(Box<Frame>),
    Table(Box<Grid>),
}

pub type Story = Vec<Para>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 摆着的一样东西。
#[derive(Clone, Debug)]
pub struct Frame {
    /// 没转以前的框。
    pub spot: Spot,
    /// 绕中心顺时针转了几度。
    pub turn: f64,
    pub flip: (bool, bool),
    pub clear: f64,
    pub link: Option<String>,
    pub shade: Option<Shade>,
    pub thing: Thing,
}

impl Frame {
    pub fn new(spot: Spot, thing: Thing) -> Frame {
        Frame {
            spot,
            turn: 0.0,
            flip: (false, false),
            clear: 1.0,
            link: None,
            shade: None,
            thing,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub ink: Ink,
    pub x: f64,
    pub y: f64,
    pub blur: f64,
}

#[derive(Clone, Debug)]
pub enum Thing {
    Shape(Box<Figure>),
    Image {
        data: Bytes,
        /// 左、上、右、下各裁掉几分之几。
        crop: Option<[f64; 4]>,
        edge: Option<Edge>,
    },
    Table(Box<Grid>),
    Group(Vec<Frame>),
    Chart(Box<Chart>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(f64, f64),
    Line(f64, f64),
    Quad([f64; 4]),
    Curve([f64; 6]),
    Close,
}

#[derive(Clone, Debug, Default)]
pub struct Path {
    /// 坐标按多大的框写的。
    pub size: (f64, f64),
    pub segs: Vec<Seg>,
}

impl Path {
    pub fn closed(&self) -> bool {
        self.segs.contains(&Seg::Close)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Up {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// 图形和里面的字。
#[derive(Clone, Debug, Default)]
pub struct Figure {
    /// 没有的是方框。
    pub path: Option<Path>,
    pub fill: Option<Fill>,
    pub edge: Option<Edge>,
    /// 起点、终点的箭头。
    pub ends: [Option<&'static str>; 2],
    pub text: Story,
    pub up: Up,
    /// 左、上、右、下。
    pub pad: [f64; 4],
    pub columns: Option<(u32, f64)>,
    pub shrink: bool,
    pub upright: bool,
}

/// 图表：一行一个系列。
#[derive(Clone, Debug, Default)]
pub struct Chart {
    pub kind: Kind,
    pub stacked: bool,
    pub title: Option<String>,
    pub legend: bool,
    pub groups: Vec<String>,
    pub series: Vec<(String, Vec<Option<f64>>, Option<Ink>)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Ring,
    Radar,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    None,
    Text(String),
    Number(f64),
    /// Excel 数的第几天。
    Date(f64),
    Bool(bool),
    /// 时长，天。
    Span(f64),
    Error,
}

#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub value: Value,
    /// 有格式的文字。
    pub story: Option<Story>,
    /// Excel 的数字格式。
    pub code: Option<String>,
    pub style: Arc<CellStyle>,
    pub remark: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellStyle {
    pub look: Look,
    pub form: Form,
    pub fill: Option<Fill>,
    pub up: Up,
    pub pad: Option<[f64; 4]>,
    pub wrap: bool,
    /// 左、上、右、下。
    pub edges: [Option<Edge>; 4],
}

/// 一张表。
#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub name: String,
    /// 表的名字显示在上面。
    pub titled: bool,
    pub columns: Vec<f64>,
    pub rows: Vec<Tall>,
    /// 标题行、标题列。
    pub heads: (usize, usize),
    pub cells: BTreeMap<(u32, u32), Cell>,
    /// 行、列、跨几行、跨几列。
    pub spans: Vec<(u32, u32, u32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tall {
    pub high: f64,
    pub hidden: bool,
}

impl Grid {
    pub fn wide(&self) -> f64 {
        self.columns.iter().sum()
    }
}

/// 一张幻灯片，或者版面型 Pages 文稿的一页。
#[derive(Clone, Debug, Default)]
pub struct Slide {
    pub name: String,
    pub hidden: bool,
    pub back: Option<Fill>,
    pub things: Vec<Frame>,
    pub notes: Story,
}

/// 文字文稿的一节。
#[derive(Clone, Debug, Default)]
pub struct Section {
    /// 首页、左页、右页的页眉和页脚；没写的和右页一样。
    pub heads: [Option<Story>; 3],
    pub feet: [Option<Story>; 3],
    pub start: Option<u32>,
    pub columns: Option<(u32, f64)>,
}

/// 文字文稿的纸。
#[derive(Clone, Copy, Debug, Default)]
pub struct Paper {
    pub size: (f64, f64),
    /// 左、上、右、下。
    pub margin: [f64; 4],
    /// 页眉、页脚离纸边多远。
    pub bands: (f64, f64),
}

#[derive(Debug)]
pub enum Body {
    Text {
        paper: Paper,
        sections: Vec<Section>,
        story: Story,
        /// 摆在第几页上的（从 0 数）。
        floats: Vec<(usize, Frame)>,
    },
    Show {
        size: (f64, f64),
        slides: Vec<Slide>,
        /// 不是拿来放映的。
        drawing: bool,
    },
    Sheets(Vec<(String, Grid)>),
}

#[derive(Debug)]
pub struct Doc {
    pub body: Body,
    pub lacks: Vec<String>,
}

/// 字体文件里的名字换成字体的名字：`HelveticaNeue-BoldItalic` → `Helvetica Neue`，粗体、斜体。
pub fn face(name: &str) -> (String, Option<bool>, Option<bool>) {
    let (family, style) = match name.split_once('-') {
        Some((f, s)) if !f.contains(' ') && !s.contains(' ') => (f, s),
        _ => (name, ""),
    };
    let low = style.to_lowercase();
    let bold = ["bold", "black", "heavy", "semibold", "demi"]
        .iter()
        .any(|k| low.contains(k));
    let slant = low.contains("italic") || low.contains("oblique") || low == "it";
    let mut own = family;
    if !own.contains(' ') {
        for end in ["PSMT", "MT", "PS"] {
            if let Some(f) = own.strip_suffix(end).filter(|f| f.len() > 2) {
                own = f;
                break;
            }
        }
    }
    let own = match own {
        "TimesNewRoman" => "Times New Roman".to_owned(),
        "CourierNew" => "Courier New".to_owned(),
        "TrebuchetMS" | "Trebuchet" => "Trebuchet MS".to_owned(),
        "ComicSansMS" => "Comic Sans MS".to_owned(),
        "STHeitiSC" | "STHeitiTC" | "STHeiti" => "STHeiti".to_owned(),
        o if o.contains(' ') || !o.is_ascii() => o.to_owned(),
        o => apart(o),
    };
    let flag = |v: bool| v.then_some(true);
    (own, flag(bold), flag(slant))
}

/// 连着写的几个词分开：`GillSans` → `Gill Sans`，`PingFangSC` → `PingFang SC`。
fn apart(s: &str) -> String {
    if let Some(rest) = s.strip_prefix("PingFang") {
        return format!("PingFang {rest}").trim_end().to_owned();
    }
    let c: Vec<char> = s.chars().collect();
    let mut o = String::new();
    for (i, k) in c.iter().enumerate() {
        let new = i > 0
            && k.is_ascii_uppercase()
            && (c[i - 1].is_ascii_lowercase()
                || c.get(i + 1).is_some_and(char::is_ascii_lowercase)
                    && c[i - 1].is_ascii_uppercase());
        if new {
            o.push(' ');
        }
        o.push(*k);
    }
    o
}
