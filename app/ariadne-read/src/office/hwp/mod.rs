//! 韩文办公软件 Hangul 的文档：二进制的 .hwp（5.0 起）和 XML 的 .hwpx。
//!
//! 两种读进同一个模型，再写成 Word 的零件，排版和别的文字文档共用一套。
//! 长度在模型里一律用磅。

mod eq;
mod five;
mod hwpx;
mod write;

use specular_decode::DecodeError;

use super::xml::Package;

pub use five::pictured;

type Rgb = [u8; 3];

/// 一条线：种类用 Word 的叫法，空的是没有。
#[derive(Clone, Debug, Default, PartialEq)]
struct Edge {
    kind: &'static str,
    width: f64,
    color: Rgb,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Paint {
    #[default]
    None,
    Solid(Rgb, f64),
    /// 底色、花纹的颜色、哪种花纹。
    Hatch(Option<Rgb>, Rgb, &'static str),
    Gradient {
        /// 1 线性，2 放射，3 圆锥，4 方形。
        kind: u8,
        angle: f64,
        center: (f64, f64),
        stops: Vec<(f64, Rgb)>,
        alpha: f64,
    },
    Picture {
        image: Image,
        /// 平铺、居中、撑满。
        way: Way,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Way {
    Tile,
    #[default]
    Fit,
    /// 按原大小放在哪一角：`tl`、`ctr` 这些。
    At(&'static str),
}

/// 一张图和对它的调整。
#[derive(Clone, Debug, Default, PartialEq)]
struct Image {
    bin: usize,
    light: f64,
    contrast: f64,
    /// 1 灰度，2 黑白。
    effect: u8,
    alpha: f64,
}

/// 边框和底：表格、单元格、段落、文字、页面都用它。
#[derive(Clone, Debug, Default)]
struct Frame {
    /// 左、右、上、下。
    edges: [Edge; 4],
    /// `/` 和 `\`。
    slash: bool,
    back: bool,
    slant: Edge,
    fill: Paint,
}

/// 文字的样子。前几项按文种分七份：韩文、西文、汉字、日文、别的、符号、自定义。
#[derive(Clone, Debug)]
struct CharLook {
    face: [usize; 7],
    /// 字宽、相对大小（1 是不变），字距、升降（占字号的几成）。
    ratio: [f64; 7],
    scale: [f64; 7],
    gap: [f64; 7],
    drop: [f64; 7],
    size: f64,
    bold: bool,
    italic: bool,
    /// 在上面还是下面、线型、颜色。
    under: Option<(bool, &'static str, Rgb)>,
    strike: Option<&'static str>,
    outline: bool,
    shadow: bool,
    emboss: bool,
    engrave: bool,
    /// 1 上标，-1 下标。
    raise: i8,
    /// 着重号，Word 的叫法。
    dot: &'static str,
    color: Rgb,
    shade: Option<Rgb>,
    frame: usize,
}

impl Default for CharLook {
    fn default() -> Self {
        CharLook {
            face: [0; 7],
            ratio: [1.0; 7],
            scale: [1.0; 7],
            gap: [0.0; 7],
            drop: [0.0; 7],
            size: 10.0,
            bold: false,
            italic: false,
            under: None,
            strike: None,
            outline: false,
            shadow: false,
            emboss: false,
            engrave: false,
            raise: 0,
            dot: "",
            color: [0; 3],
            shade: None,
            frame: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    /// 字号的几倍。
    Times(f64),
    Fixed(f64),
    /// 行和行之间空多少。
    Between(f64),
    AtLeast(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Listed {
    #[default]
    No,
    Outline(usize),
    Number(usize, usize),
    Bullet(usize, usize),
}

#[derive(Clone, Debug)]
struct ParaLook {
    align: &'static str,
    left: f64,
    right: f64,
    /// 负的是悬挂缩进。
    indent: f64,
    before: f64,
    after: f64,
    line: Line,
    tabs: usize,
    list: Listed,
    frame: usize,
    /// 边框离文字多远：左、右、上、下。
    pad: [f64; 4],
    keep_next: bool,
    keep_lines: bool,
    widow: bool,
    page_before: bool,
    /// 韩文和英文、数字之间自动留空。
    apart: bool,
    /// 韩文可以在字和字之间断行；不行的只在空格断。
    loose: bool,
}

impl Default for ParaLook {
    fn default() -> Self {
        ParaLook {
            align: "both",
            left: 0.0,
            right: 0.0,
            indent: 0.0,
            before: 0.0,
            after: 0.0,
            line: Line::Times(1.6),
            tabs: 0,
            list: Listed::No,
            frame: 0,
            pad: [0.0; 4],
            keep_next: false,
            keep_lines: false,
            widow: false,
            page_before: false,
            apart: false,
            loose: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Tabs {
    /// 在哪、哪种、前导符，都用 Word 的叫法。
    stops: Vec<(f64, &'static str, &'static str)>,
    /// 段落右端自动有一个。
    right: bool,
}

#[derive(Clone, Debug, Default)]
struct Level {
    format: &'static str,
    /// `^1` 是第一级的号，`^n` 是整条路径。
    text: String,
    start: u32,
    look: Option<usize>,
    /// 号和文字之间空多少：占字号的几成，或者几磅。
    gap: f64,
    fixed: bool,
}

#[derive(Clone, Debug, Default)]
struct Bullet {
    mark: String,
    image: Option<Image>,
    look: Option<usize>,
}

#[derive(Default)]
struct Bin {
    data: Vec<u8>,
    /// 在别的文件里的，写着路径。
    link: Option<String>,
}

#[derive(Default)]
struct Doc {
    /// 七种文字各自的字体表。
    faces: [Vec<String>; 7],
    frames: Vec<Frame>,
    chars: Vec<CharLook>,
    tabs: Vec<Tabs>,
    numbers: Vec<Vec<Level>>,
    bullets: Vec<Bullet>,
    paras: Vec<ParaLook>,
    bins: Vec<Bin>,
    sections: Vec<Vec<Para>>,
    /// 图表：Office 的图表零件。
    charts: Vec<Vec<u8>>,
    /// 第一页是几。
    start: u32,
    /// 改动的作者。
    authors: Vec<(String, String)>,
}

impl Doc {
    /// 编号从 1 起，0 是没有。
    fn frame(&self, id: usize) -> Option<&Frame> {
        self.frames.get(id.checked_sub(1)?)
    }
}

#[derive(Clone, Debug, Default)]
struct Para {
    look: usize,
    /// 1 分节，2 换一种分栏，4 分页，8 分栏。
    breaks: u8,
    bits: Vec<Bit>,
    /// 段落标记的样子。
    tail: usize,
    /// 原软件排出来有多高。
    tall: Option<f64>,
}

#[derive(Clone, Debug)]
struct Bit {
    look: usize,
    what: What,
    /// 荧光笔。
    mark: Option<Rgb>,
    /// 改动：是不是删掉的、哪个作者。
    change: Option<(bool, usize)>,
}

#[derive(Clone, Debug)]
enum What {
    Text(String),
    Tab,
    Break,
    Object(Box<Object>),
    Page(Box<Page>),
    Columns(Columns),
    /// 页眉（`false`）还是页脚，哪几页：0 都是，1 偶数，2 奇数。
    Head(bool, u8, u8, Vec<Para>),
    /// 是不是尾注。
    Note(bool, Vec<Para>),
    Count(Count),
    /// 页码从几重新数。
    Restart(u32),
    /// 这一页不显示的：1 页眉、2 页脚、4 底版、8 边框、16 底色、32 页码。
    Hide(u32),
    PageNumber(PageNumber),
    Mark(String),
    /// 域开始；有链接的写着去哪。
    Begin(Option<String>),
    End,
    Ruby(String, String),
    /// 几个字叠在一起，外面可以套一个圈。
    Ring(String, u8),
    Remark(Vec<Para>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Counted {
    #[default]
    Page,
    Pages,
    Foot,
    End,
    /// 图、表、公式：文件里存着是几号。
    Saved(u32),
}

#[derive(Clone, Debug, Default)]
struct Count {
    what: Counted,
    format: &'static str,
    /// 自己定的记号。
    own: Option<char>,
    before: String,
    after: String,
    raise: bool,
}

#[derive(Clone, Debug, Default)]
struct PageNumber {
    /// 1～3 上左中右，4～6 下左中右，7 上外 8 下外 9 上内 10 下内。
    at: u8,
    format: &'static str,
    side: String,
}

#[derive(Clone, Debug, Default)]
struct NoteLook {
    format: &'static str,
    before: String,
    after: String,
    start: u32,
    /// 0 接着数，1 每节重来，2 每页重来。
    restart: u8,
    /// 尾注放在每一节的后面。
    here: bool,
}

/// 一节的纸和规矩。
#[derive(Clone, Debug, Default)]
struct Page {
    width: f64,
    height: f64,
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    head: f64,
    foot: f64,
    gutter: f64,
    /// 首页不显示的，和 [`What::Hide`] 一样。
    hide: u32,
    outline: usize,
    tab: f64,
    /// 页码从几起，0 是接着上一节。
    start: u32,
    notes: [NoteLook; 2],
    /// 页面边框：哪几页（0 都是，1 偶数，2 奇数）、边框号、量到纸边还是正文、离多远。
    borders: Vec<(u8, usize, bool, [f64; 4])>,
    /// 底版：哪几页、内容。
    masters: Vec<(u8, Vec<Para>)>,
    /// 竖排。
    upright: bool,
    /// 行号：隔几行、离多远、从几起、什么时候重来。
    lines: Option<(u32, f64, u32, u8)>,
}

#[derive(Clone, Debug, Default)]
struct Columns {
    count: usize,
    gap: f64,
    /// 不一样宽的：每栏和后面空的，只是比例。
    each: Vec<(f64, f64)>,
    level: bool,
    line: Edge,
    rtl: bool,
}

/// 从哪儿量、怎么对齐、偏多少。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Spot {
    /// 0 纸，1 版心，2 栏，3 段落。
    from: u8,
    /// 0 头，1 中，2 尾，3 内，4 外。
    side: u8,
    off: f64,
}

#[derive(Clone, Debug, Default)]
struct Object {
    /// 当作一个字。
    inline: bool,
    x: Spot,
    y: Spot,
    w: f64,
    h: f64,
    z: i64,
    /// 外边距：左、右、上、下。
    gap: [f64; 4],
    /// 0 四周，1 上下，2 衬在下面，3 浮在上面。
    wrap: u8,
    /// 0 两边，1 左边，2 右边，3 宽的那边。
    flow: u8,
    /// 说明文字在哪边（0 左 1 右 2 上 3 下）、离多远、多宽、内容。
    caption: Option<(u8, f64, f64, Vec<Para>)>,
    said: String,
    what: Thing,
}

#[derive(Clone, Debug, Default)]
enum Thing {
    #[default]
    Nothing,
    Table(Table),
    Shape(Box<Shape>),
    Formula {
        script: String,
        size: f64,
        color: Rgb,
    },
    /// 图表零件的序号。
    Chart(usize),
}

#[derive(Clone, Debug, Default)]
struct Table {
    /// 0 不拆开，1 按行拆，2 行里也能拆。
    split: u8,
    header: bool,
    gap: f64,
    pad: [f64; 4],
    frame: usize,
    cells: Vec<Cell>,
    /// 一片格子共用的底：左、上、右、下、边框号。
    zones: Vec<[usize; 5]>,
}

#[derive(Clone, Debug, Default)]
struct Cell {
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
    w: f64,
    h: f64,
    pad: Option<[f64; 4]>,
    frame: usize,
    /// 0 上，1 中，2 下。
    vert: u8,
    turned: bool,
    head: bool,
    paras: Vec<Para>,
}

#[derive(Clone, Debug, Default)]
struct Shape {
    form: Form,
    /// 在组合里的位置；画出来的大小；画之前的大小（坐标按它写）。
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    raw: (f64, f64),
    turn: f64,
    flip: [bool; 2],
    line: Option<Pen>,
    fill: Paint,
    /// 颜色、偏多少。
    shadow: Option<(Rgb, f64, f64)>,
    text: Option<Words>,
}

#[derive(Clone, Debug, Default)]
struct Pen {
    edge: Edge,
    /// 两头：形状和大小（0～8）。
    ends: [(&'static str, u8); 2],
}

/// 图形里的字。
#[derive(Clone, Debug, Default)]
struct Words {
    paras: Vec<Para>,
    pad: [f64; 4],
    vert: u8,
    turned: bool,
}

#[derive(Clone, Debug, Default)]
enum Form {
    #[default]
    Nothing,
    /// 圆角占短边的一半的几成。
    Rect(f64),
    Ellipse,
    /// 一条线；`true` 是首尾连上、能填色的。
    Path(Vec<Step>, bool),
    /// 图，裁掉多少（左、上、右、下，占原图的几成）。
    Picture(Image, [f64; 4]),
    Group(Vec<Shape>),
    Art {
        text: String,
        font: String,
        bold: bool,
        italic: bool,
        warp: &'static str,
    },
    /// 显示不了的，说明是什么。
    Lost(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Move(f64, f64),
    Line(f64, f64),
    Curve([f64; 6]),
}

/// 经过这些点的平滑曲线；`curved` 说每一段是不是弯的。
fn smooth(points: &[(f64, f64)], curved: &[bool]) -> Vec<Step> {
    let Some(first) = points.first() else {
        return Vec::new();
    };
    let shut = points.len() > 2 && points.last() == Some(first);
    let n = points.len();
    let at = |i: isize| -> (f64, f64) {
        if shut {
            // 首尾是同一个点。
            points[i.rem_euclid(n as isize - 1) as usize]
        } else {
            points[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let mut out = vec![Step::Move(first.0, first.1)];
    for i in 1..n {
        let k = i as isize;
        let (a, b, c, d) = (at(k - 2), points[i - 1], points[i], at(k + 1));
        if !curved.get(i - 1).copied().unwrap_or(false) {
            out.push(Step::Line(c.0, c.1));
            continue;
        }
        out.push(Step::Curve([
            b.0 + (c.0 - a.0) / 6.0,
            b.1 + (c.1 - a.1) / 6.0,
            c.0 - (d.0 - b.0) / 6.0,
            c.1 - (d.1 - b.1) / 6.0,
            c.0,
            c.1,
        ]));
    }
    out
}

/// 椭圆上的一段：圆心、两条半径、从哪个角到哪个角（弧度，往下为正）。`kind` 0 弧，1 扇形，2 弓形。
fn arc(center: (f64, f64), radius: (f64, f64), from: f64, to: f64, kind: u8) -> Form {
    let at = |t: f64| (center.0 + radius.0 * t.cos(), center.1 + radius.1 * t.sin());
    let mut to = to;
    while to <= from {
        to += std::f64::consts::TAU;
    }
    let n = ((to - from) / std::f64::consts::FRAC_PI_2).ceil().max(1.0);
    let d = (to - from) / n;
    let k = 4.0 / 3.0 * (d / 4.0).tan();
    let start = at(from);
    let mut out = vec![Step::Move(start.0, start.1)];
    let mut t = from;
    for _ in 0..n as usize {
        let (a, b) = (at(t), at(t + d));
        out.push(Step::Curve([
            a.0 - k * radius.0 * t.sin(),
            a.1 + k * radius.1 * t.cos(),
            b.0 + k * radius.0 * (t + d).sin(),
            b.1 - k * radius.1 * (t + d).cos(),
            b.0,
            b.1,
        ]));
        t += d;
    }
    if kind == 1 {
        out.push(Step::Line(center.0, center.1));
    }
    Form::Path(out, kind != 0)
}

/// 编号的写法，按文件里的顺序；0x80 以后是记号。
fn counting(n: u32) -> &'static str {
    match n {
        1 => "decimalEnclosedCircle",
        2 => "upperRoman",
        3 => "lowerRoman",
        4 => "upperLetter",
        5 => "lowerLetter",
        6 => "circledUpper",
        7 => "circledLower",
        8 => "ganada",
        9 => "circledGanada",
        10 => "chosung",
        11 => "circledChosung",
        12 => "koreanDigital",
        13 => "chineseCounting",
        14 => "ideographEnclosedCircle",
        15 => "koreanStems",
        16 => "ideographTraditional",
        _ => "decimal",
    }
}

/// 线宽的十六档，毫米换成磅。
fn thick(n: u8) -> f64 {
    const MM: [f64; 16] = [
        0.1, 0.12, 0.15, 0.2, 0.25, 0.3, 0.4, 0.5, 0.6, 0.7, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0,
    ];
    MM[usize::from(n).min(15)] * 72.0 / 25.4
}

/// 线型，按文件里的顺序；0 是没有。
fn stroke(n: u32) -> &'static str {
    match n {
        0 => "",
        1 => "single",
        2 | 6 => "dashed",
        3 | 7 => "dotted",
        4 => "dotDash",
        5 => "dotDotDash",
        8 => "double",
        9 => "thinThickSmallGap",
        10 => "thickThinSmallGap",
        11 => "thinThickThinSmallGap",
        12 => "wave",
        13 => "doubleWave",
        _ => "single",
    }
}

pub fn sniff(b: &[u8]) -> bool {
    five::sniff(b) || hwpx::sniff(b) || is_old(b)
}

/// 1997 年和更早的版本存的，和后来的完全是两种格式。
fn is_old(b: &[u8]) -> bool {
    b.starts_with(b"HWP Document File V")
}

pub fn convert(b: &[u8]) -> Result<Package, DecodeError> {
    if is_old(b) {
        return Err(crate::told(t!(
            "此文档为 HWP 3.0 或更早版本的格式，不支持打开"
        )));
    }
    let doc = if hwpx::sniff(b) {
        hwpx::read(b)?
    } else {
        five::read(b)?
    };
    Ok(write::package(&doc))
}

/// 作者把文档存成了不许复制的“发布用文档”。
pub fn forbids_copying(b: &[u8]) -> bool {
    five::forbids_copying(b)
}

#[cfg(test)]
mod tests;
