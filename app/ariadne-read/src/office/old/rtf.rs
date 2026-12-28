//! RTF 换成 Word 的零件，后面和 .docx 走同一套排版。
//!
//! RTF 是一串带花括号的控制字。段落、字的格式写在用到的地方，样式里有的也会重写一遍，
//! 所以样式表只取名字，编号只取写好的那份文字。

use std::collections::{BTreeSet, HashMap};

use encoding_rs::Encoding;
use specular_decode::DecodeError;

use super::doc::{anchored, frame_props};
use super::escher::{self, Host, Props, Shape};
use super::{NS, Parts, codepage, hex, moment};
use crate::office::xml::{Package, escape};

const DOC: &str = "word/document.xml";

pub fn sniff(b: &[u8]) -> bool {
    b.trim_ascii_start().starts_with(b"{\\rt")
}

/// 一条边框。
#[derive(Clone, Debug, Default, PartialEq)]
struct Border {
    kind: &'static str,
    width: i32,
    space: i32,
    color: i32,
}

/// 字的开关，按位放。
mod bit {
    pub const BOLD: u32 = 1;
    pub const ITALIC: u32 = 2;
    pub const STRIKE: u32 = 4;
    pub const DOUBLE_STRIKE: u32 = 8;
    pub const CAPS: u32 = 16;
    pub const SMALL_CAPS: u32 = 32;
    pub const HIDDEN: u32 = 64;
    pub const OUTLINE: u32 = 128;
    pub const SHADOW: u32 = 256;
    pub const EMBOSS: u32 = 512;
    pub const IMPRINT: u32 = 1024;
    pub const DELETED: u32 = 2048;
    pub const REVISED: u32 = 4096;
    /// 加的、删的其实是搬动。
    pub const MOVED: u32 = 8192;
}

const SWITCHES: [(u32, &str); 11] = [
    (bit::BOLD, "b"),
    (bit::ITALIC, "i"),
    (bit::STRIKE, "strike"),
    (bit::DOUBLE_STRIKE, "dstrike"),
    (bit::CAPS, "caps"),
    (bit::SMALL_CAPS, "smallCaps"),
    (bit::HIDDEN, "vanish"),
    (bit::OUTLINE, "outline"),
    (bit::SHADOW, "shadow"),
    (bit::EMBOSS, "emboss"),
    (bit::IMPRINT, "imprint"),
];

/// 接下来的字体控制字说的是哪种文字。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Class {
    Western,
    East,
    Other,
    /// 从右往左的文字，或者说它另一种方向时的样子。
    Turned,
}

/// `\\af`、`\\ab`、`\\ai`、`\\afs`：另一种方向的文字用什么字体、粗细、斜不斜、多大。
type Other = [Option<i32>; 4];

#[derive(Clone, Debug, PartialEq)]
struct Chr {
    font: i32,
    east: Option<i32>,
    class: Class,
    size: i32,
    on: u32,
    line: &'static str,
    line_color: i32,
    raise: i32,
    /// 1 上标，-1 下标。
    script: i8,
    color: i32,
    back: i32,
    shade: (i32, i32, i32),
    spread: i32,
    scale: i32,
    dot: &'static str,
    border: Option<Border>,
    turned: bool,
    other: Other,
    /// 调整到多宽、第几处；双行合一的括号；纵横混排压不压扁。
    fit: Option<(i32, i32)>,
    twin: i32,
    cross: Option<i32>,
    /// 谁、什么时候加的，删的，改的格式。
    by: [(i32, i32); 3],
}

#[derive(Clone, Debug, Default)]
struct Par {
    style: i32,
    attrs: HashMap<&'static str, i32>,
    align: &'static str,
    tabs: Vec<(i32, &'static str, &'static str)>,
    /// 上、左、下、右、段间。
    borders: [Option<Border>; 5],
    shade: (i32, i32, i32),
    frame: HashMap<u16, i32>,
    level: usize,
}

#[derive(Clone, Debug, Default)]
struct Cell {
    right: i32,
    /// 上、左、下、右、两条斜线。
    borders: [Option<Border>; 6],
    shade: (i32, i32, i32),
    pad: [Option<i32>; 4],
    align: &'static str,
    flow: &'static str,
    /// 横着并、竖着并：1 开头，2 接着。
    across: u8,
    down: u8,
}

#[derive(Clone, Debug, Default)]
struct Row {
    left: i32,
    gap: i32,
    height: i32,
    head: bool,
    whole: bool,
    turned: bool,
    align: &'static str,
    borders: [Option<Border>; 6],
    pad: [Option<i32>; 4],
    cells: Vec<Cell>,
    next: Cell,
    place: HashMap<&'static str, String>,
}

/// 一层表格：正在写的格子、这一行写完的格子、写完的行。
#[derive(Default)]
struct Level {
    out: String,
    cells: Vec<String>,
    rows: Vec<(Row, Vec<String>)>,
}

/// 一篇文字：正文、页眉、脚注、文本框各一篇。
struct Story {
    levels: Vec<Level>,
    runs: String,
    part: String,
    /// 这一段的编号写在文字里。
    listed: bool,
}

/// 花括号里的内容往哪去。
#[derive(Clone, Copy, Debug, PartialEq)]
enum To {
    Body,
    Skip,
    /// 同一段话的两种写法，要后面那种。
    Either,
    Fonts,
    Colors,
    Styles,
    Picture,
    Code,
    Name,
    Value,
    /// 嵌套表格的行设置。
    RowProps,
    Math,
    /// 改过文件的人。
    People,
    /// 老式的编号、绘图对象的设置。
    Pn,
    Old,
}

/// 花括号合上时要做的事。
enum End {
    Story(&'static str, &'static str),
    Note(&'static str, usize),
    Words,
    Picture,
    Code,
    Bookmark,
    Field,
    Prop,
    Shape,
    Row(Box<Row>),
    Math,
    Tag {
        name: String,
        from: usize,
    },
    Remark(Remark),
    Pn,
    PnText(bool),
    Old,
    OldWords,
    Background,
    /// 批注的一样东西：写它的人、编号、日期、回的是谁、管的字从哪到哪。
    About(&'static str),
}

#[derive(Clone)]
struct State {
    to: To,
    before: To,
    chr: Chr,
    par: Par,
    skip: usize,
}

#[derive(Clone, Debug, Default)]
struct Sect {
    nums: HashMap<&'static str, i32>,
    kind: &'static str,
    number: &'static str,
    align: &'static str,
    grid: &'static str,
    lines: &'static str,
    /// 脚注、尾注的编号。
    rules: [Rule; 2],
    columns: Vec<(i32, i32)>,
    column: usize,
    borders: [Option<Border>; 4],
    refs: String,
}

/// 注怎么编号：什么样的数、从几开始、什么时候重来。
#[derive(Clone, Copy, Debug, Default)]
struct Rule {
    kind: &'static str,
    start: Option<i32>,
    again: &'static str,
}

impl Rule {
    fn xml(self, tag: &str) -> String {
        let mut o = String::new();
        if !self.kind.is_empty() {
            o.push_str(&format!("<numFmt val=\"{}\"/>", self.kind));
        }
        if let Some(n) = self.start {
            o.push_str(&format!("<numStart val=\"{n}\"/>"));
        }
        if !self.again.is_empty() {
            o.push_str(&format!("<numRestart val=\"{}\"/>", self.again));
        }
        if o.is_empty() {
            return o;
        }
        format!("<{tag}>{o}</{tag}>")
    }
}

/// 老式的编号：`\\pn`。
#[derive(Clone, Default, PartialEq)]
struct Pn {
    kind: &'static str,
    start: i32,
    before: String,
    after: String,
}

/// 老式的绘图对象：`\\do`。
#[derive(Default)]
struct Old {
    kind: u16,
    flags: u32,
    nums: HashMap<String, i32>,
    points: Vec<[i32; 2]>,
    words: usize,
}

#[derive(Default)]
struct Picture {
    kind: &'static str,
    data: Vec<u8>,
    half: Option<u8>,
    nums: HashMap<&'static str, i32>,
}

/// 图形：属性按名字写成文字。
#[derive(Default)]
struct Raw {
    rect: [i32; 4],
    flags: u32,
    props: HashMap<u16, (u32, Vec<u8>)>,
    kind: u16,
    flip: u32,
    child: [i32; 4],
    frame: [i32; 4],
    group: bool,
    words: usize,
    kids: Vec<Raw>,
}

/// 接下来的边框设置说的是哪条边。
#[derive(Clone, Copy)]
enum Edge {
    None,
    Chr,
    Par(usize),
    Box,
    Row(usize),
    Cell(usize),
    Page(usize),
}

struct Rtf {
    parts: Parts,
    fonts: HashMap<i32, (String, i32)>,
    font: i32,
    colors: Vec<Option<[u8; 3]>>,
    red: [Option<u8>; 3],
    styles: HashMap<i32, (String, Option<i32>)>,
    /// 没说用什么字体、编码时的默认。
    default_font: i32,
    default_east: Option<i32>,
    ansi: u16,
    stack: Vec<(State, Vec<End>)>,
    stories: Vec<Story>,
    held: (Option<Chr>, String),
    raw: Vec<u8>,
    high: Option<u16>,
    /// `\u` 后面还有几个替代字符要跳过。
    drop: usize,
    star: bool,
    row: Row,
    edge: Edge,
    tab: (&'static str, &'static str),
    paper: HashMap<&'static str, i32>,
    sect: Sect,
    doc_flags: Vec<&'static str>,
    pictures: Vec<Picture>,
    code: String,
    name: String,
    value: String,
    shapes: Vec<Raw>,
    blips: Vec<(String, Vec<u8>)>,
    words: Vec<String>,
    notes: [String; 2],
    count: usize,
    math: String,
    math_words: Vec<String>,
    people: Vec<String>,
    person: String,
    remark: Remark,
    /// 写完的批注，按先后：编号和内容。
    remarks: Vec<(String, String)>,
    /// 调整宽度的字：多宽、第几处。
    fit: i32,
    fits: i32,
    rules: [Rule; 2],
    /// 编号写在文字里的列表；没写的用的定义。
    told: BTreeSet<i32>,
    lists: String,
    pn: Pn,
    pns: Vec<Pn>,
    old: Old,
    /// 正在读整个文件的底色；读到的颜色。
    backing: bool,
    paint: Option<[u8; 3]>,
}

pub fn convert(b: &[u8]) -> Result<Package, DecodeError> {
    if !sniff(b) {
        return Err(DecodeError::Malformed("not RTF".into()));
    }
    let chr = plain(0);
    let mut d = Rtf {
        parts: Parts::default(),
        fonts: HashMap::new(),
        font: 0,
        colors: Vec::new(),
        red: [None; 3],
        styles: HashMap::new(),
        default_font: 0,
        default_east: None,
        ansi: 1252,
        stack: vec![(
            State {
                to: To::Body,
                before: To::Body,
                chr,
                par: Par::default(),
                skip: 1,
            },
            Vec::new(),
        )],
        stories: vec![story(DOC)],
        held: (None, String::new()),
        raw: Vec::new(),
        high: None,
        drop: 0,
        star: false,
        row: Row::default(),
        edge: Edge::None,
        tab: ("left", ""),
        paper: HashMap::new(),
        sect: Sect::default(),
        doc_flags: Vec::new(),
        pictures: Vec::new(),
        code: String::new(),
        name: String::new(),
        value: String::new(),
        shapes: Vec::new(),
        blips: Vec::new(),
        words: vec![String::new()],
        notes: Default::default(),
        count: 0,
        math: String::new(),
        math_words: Vec::new(),
        people: Vec::new(),
        person: String::new(),
        remark: Remark::default(),
        remarks: Vec::new(),
        fit: 0,
        fits: 0,
        rules: Default::default(),
        told: BTreeSet::new(),
        lists: lists(b),
        pn: Pn::default(),
        pns: Vec::new(),
        old: Old::default(),
        backing: false,
        paint: None,
    };
    d.parts.link("", "officeDocument", DOC);
    d.read(b);
    Ok(d.finish())
}

fn story(part: &str) -> Story {
    Story {
        levels: vec![Level::default()],
        runs: String::new(),
        part: part.to_owned(),
        listed: false,
    }
}

fn plain(font: i32) -> Chr {
    Chr {
        font,
        east: None,
        class: Class::Western,
        size: 24,
        on: 0,
        line: "",
        line_color: 0,
        raise: 0,
        script: 0,
        color: 0,
        back: 0,
        shade: (0, 0, 0),
        spread: 0,
        scale: 100,
        dot: "",
        border: None,
        turned: false,
        other: [None; 4],
        fit: None,
        twin: -1,
        cross: None,
        by: [(0, 0); 3],
    }
}

/// 批注：写到一半的，和写完的。
#[derive(Default)]
struct Remark {
    id: String,
    who: String,
    when: i32,
    /// 回的是往前数第几条。
    back: i32,
}

/// 字体的字符集对应哪个代码页；2 是符号字体。
fn charset(n: i32) -> Option<u16> {
    Some(match n {
        77 => 10000,
        128 => 932,
        129 | 130 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178..=180 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        _ => return None,
    })
}

fn wide_page(n: u16) -> bool {
    matches!(n, 932 | 936 | 949 | 950)
}

fn number(s: &str) -> i64 {
    s.trim().parse().unwrap_or(0)
}

impl Rtf {
    fn top(&mut self) -> &mut State {
        let n = self.stack.len() - 1;
        &mut self.stack[n].0
    }
    fn state(&self) -> &State {
        &self.stack[self.stack.len() - 1].0
    }
    fn on_end(&mut self, e: End) {
        let n = self.stack.len() - 1;
        self.stack[n].1.push(e);
    }
    fn story(&mut self) -> &mut Story {
        let n = self.stories.len() - 1;
        &mut self.stories[n]
    }

    fn read(&mut self, b: &[u8]) {
        let mut at = 0;
        while let Some(&c) = b.get(at) {
            at += 1;
            match c {
                b'{' => {
                    self.settle();
                    self.drop = 0;
                    if self.stack.len() > 2000 {
                        return;
                    }
                    let s = self.state().clone();
                    self.stack.push((s, Vec::new()));
                }
                b'}' => {
                    self.settle();
                    self.drop = 0;
                    self.star = false;
                    if self.stack.len() <= 2 {
                        // 最外面的括号合上了，后面的不看。
                        return;
                    }
                    self.close();
                }
                b'\\' => at = self.control(b, at),
                b'\r' | b'\n' => {}
                _ if self.state().to == To::Picture => self.digit(c),
                _ => {
                    self.byte(c);
                    // 双字节编码的后一个字节可能正好是反斜杠或括号。
                    if c >= 0x81
                        && self.raw.len() % 2 == 1
                        && wide_page(self.page().unwrap_or(0))
                        && let Some(&n) = b.get(at).filter(|n| **n >= 0x40)
                    {
                        self.byte(n);
                        at += 1;
                    }
                }
            }
        }
    }

    fn control(&mut self, b: &[u8], mut at: usize) -> usize {
        let Some(&c) = b.get(at) else { return at };
        if !c.is_ascii_alphabetic() {
            at += 1;
            if c == b'\'' {
                let h = b
                    .get(at..at + 2)
                    .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
                if let Some(h) = h {
                    self.byte(h);
                    at += 2;
                }
                return at;
            }
            if self.drop > 0 && !matches!(c, b'*' | b'\r' | b'\n') {
                self.drop -= 1;
                return at;
            }
            match c {
                b'{' | b'}' | b'\\' => {
                    self.byte(c);
                    return at;
                }
                _ => {}
            }
            self.settle();
            match c {
                b'~' => self.write("\u{a0}"),
                b'_' => self.mark("<noBreakHyphen/>"),
                b'-' => self.mark("<softHyphen/>"),
                b'*' => self.star = true,
                b'\r' | b'\n' => self.word("par", None),
                _ => {}
            }
            return at;
        }
        let from = at;
        while b.get(at).is_some_and(u8::is_ascii_alphabetic) {
            at += 1;
        }
        let name = std::str::from_utf8(&b[from..at]).unwrap_or("");
        let start = at;
        if b.get(at) == Some(&b'-') && b.get(at + 1).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        while b.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        let n = std::str::from_utf8(&b[start..at])
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .map(|n| n.clamp(-2_147_483_647, 2_147_483_647) as i32);
        if b.get(at) == Some(&b' ') {
            at += 1;
        }
        if name == "bin" {
            let len = n.unwrap_or(0).max(0) as usize;
            let data = b.get(at..(at + len).min(b.len())).unwrap_or(&[]);
            if self.state().to == To::Picture
                && let Some(p) = self.pictures.last_mut()
            {
                p.data.extend_from_slice(data);
            }
            return at + len;
        }
        if name == "u" {
            if self.high.is_none() {
                self.settle();
            }
            self.unit(n.unwrap_or(0) as u16);
            self.drop = self.state().skip;
            return at;
        }
        self.settle();
        self.drop = 0;
        self.word(name, n);
        self.star = false;
        at
    }

    /// 图片的十六进制数据。
    fn digit(&mut self, c: u8) {
        let Some(v) = (c as char).to_digit(16) else {
            return;
        };
        let Some(p) = self.pictures.last_mut() else {
            return;
        };
        match p.half.take() {
            Some(h) => p.data.push(h << 4 | v as u8),
            None => p.half = Some(v as u8),
        }
    }

    // ---- 文字 ----

    fn byte(&mut self, c: u8) {
        if self.drop > 0 {
            self.drop -= 1;
            return;
        }
        self.raw.push(c);
    }

    /// `\u` 写的一个 UTF-16 单元。
    fn unit(&mut self, u: u16) {
        if (0xD800..0xDC00).contains(&u) {
            self.high = Some(u);
            return;
        }
        let pair: Vec<u16> = self.high.take().into_iter().chain([u]).collect();
        let s = String::from_utf16_lossy(&pair);
        self.write(&s);
    }

    /// 现在的字节按哪个代码页读；符号字体没有。
    fn page(&self) -> Option<u16> {
        let s = self.state();
        let font = match s.to {
            To::Fonts => self.font,
            _ if s.chr.class == Class::East => s.chr.east.unwrap_or(s.chr.font),
            _ => s.chr.font,
        };
        match self.fonts.get(&font).map_or(1, |f| f.1) {
            2 if s.to != To::Fonts => None,
            n => Some(charset(n).unwrap_or(if n == 0 && !wide_page(self.ansi) {
                1252
            } else {
                self.ansi
            })),
        }
    }

    /// 攒着的字节变成文字。
    fn settle(&mut self) {
        if self.raw.is_empty() {
            return;
        }
        let raw = std::mem::take(&mut self.raw);
        let Some(page) = self.page() else {
            if self.state().to == To::Body {
                let c = &self.state().chr;
                let font = self.name_of(if c.class == Class::East {
                    c.east.unwrap_or(c.font)
                } else {
                    c.font
                });
                for b in raw {
                    if b >= 32 {
                        self.mark(&format!(
                            "<sym font=\"{}\" char=\"{:04X}\"/>",
                            escape(&font),
                            0xF000 + u16::from(b)
                        ));
                    }
                }
            } else {
                self.write(&raw.iter().map(|b| char::from(*b)).collect::<String>());
            }
            return;
        };
        let (s, _, bad) = codepage(page).decode(&raw);
        // 西文字体里混着单字节的符号，按双字节读不通。
        let s = if bad && wide_page(page) {
            Encoding::decode(encoding_rs::WINDOWS_1252, &raw).0
        } else {
            s
        };
        self.write(&s);
    }

    fn write(&mut self, s: &str) {
        match self.state().to {
            // 符号字体的字，用 Unicode 写的时候放在私用区。
            To::Body if s.starts_with(|c| ('\u{f020}'..='\u{f0ff}').contains(&c)) => {
                let font = self.state().chr.font;
                let known = self.fonts.get(&font).is_some_and(|f| f.1 == 2);
                let name = escape(&self.name_of(font));
                for c in s.chars() {
                    // 有的软件给项目符号写字时漏了字体；常见的圆点是 Symbol 的，别的是 Wingdings 的。
                    let font = if known {
                        &*name
                    } else if c == '\u{f0b7}' {
                        "Symbol"
                    } else {
                        "Wingdings"
                    };
                    self.mark(&format!(
                        "<sym font=\"{font}\" char=\"{:04X}\"/>",
                        u32::from(c)
                    ));
                }
            }
            To::Body => {
                let c = self.state().chr.clone();
                if self.held.0.as_ref() != Some(&c) {
                    self.flush();
                    self.held.0 = Some(c);
                }
                self.held.1.push_str(s);
            }
            To::Fonts => {
                let f = self
                    .fonts
                    .entry(self.font)
                    .or_insert_with(|| (String::new(), 1));
                for c in s.chars() {
                    if c == ';' {
                        self.font = -1;
                        break;
                    }
                    f.0.push(c);
                }
            }
            To::Colors => {
                for _ in s.matches(';') {
                    let c = std::mem::take(&mut self.red);
                    self.colors.push(
                        c.iter()
                            .any(Option::is_some)
                            .then(|| c.map(|v| v.unwrap_or(0))),
                    );
                }
            }
            To::Styles => {
                let n = self.state().par.style;
                self.styles.entry(n).or_default().0.push_str(s);
            }
            To::Code => self.code.push_str(s),
            To::People => {
                for c in s.chars() {
                    if c == ';' {
                        self.people.push(std::mem::take(&mut self.person));
                    } else {
                        self.person.push(c);
                    }
                }
            }
            To::Name => self.name.push_str(s),
            To::Value => self.value.push_str(s),
            To::Math => {
                if let Some(w) = self.math_words.last_mut() {
                    w.push_str(s);
                }
            }
            To::Skip | To::Either | To::Picture | To::RowProps | To::Pn | To::Old => {}
        }
    }

    /// 攒着的一串同样格式的字写出去。
    fn flush(&mut self) {
        let (Some(c), text) = std::mem::take(&mut self.held) else {
            return;
        };
        if !text.is_empty() {
            let p = self.run_props(&c);
            let look = if c.by[2].1 != 0 {
                format!("<rPrChange{}/>", self.by(c.by[2]))
            } else {
                String::new()
            };
            let run = format!(
                "<r><rPr>{p}{look}</rPr><t xml:space=\"preserve\">{}</t></r>",
                escape(&text)
            );
            let run = self.changed(&c, run);
            self.story().runs.push_str(&run);
        }
    }

    fn by(&self, (who, when): (i32, i32)) -> String {
        let who = usize::try_from(who).ok().and_then(|i| self.people.get(i));
        // 头一个名字总是 Unknown。
        let who = who.filter(|w| *w != "Unknown").map_or("", |w| w.trim());
        format!(" author=\"{}\" date=\"{}\"", escape(who), moment(when))
    }

    /// 加的、删掉的字，套上是谁改的。
    fn changed(&self, c: &Chr, run: String) -> String {
        let moved = c.on & bit::MOVED != 0;
        let mut run = run;
        for (b, i, tag) in [
            (bit::REVISED, 0, if moved { "moveTo" } else { "ins" }),
            (bit::DELETED, 1, if moved { "moveFrom" } else { "del" }),
        ] {
            if c.on & b != 0 {
                run = format!("<{tag}{}>{run}</{tag}>", self.by(c.by[i]));
            }
        }
        run
    }

    /// 放一个不是文字的东西。
    fn mark(&mut self, xml: &str) {
        if self.state().to != To::Body {
            return;
        }
        self.flush();
        let c = self.state().chr.clone();
        let p = self.run_props(&c);
        let run = self.changed(&c, format!("<r><rPr>{p}</rPr>{xml}</r>"));
        self.story().runs.push_str(&run);
    }

    // ---- 控制字 ----

    /// 花括号里的第一个字说明内容去哪；是这种字的返回 `true`。
    fn destination(&mut self, w: &str) -> bool {
        let star = self.star;
        let mut end = None;
        let to = match w {
            "fonttbl" => To::Fonts,
            "colortbl" => To::Colors,
            "stylesheet" => To::Styles,
            "pict" => {
                self.pictures.push(Picture::default());
                end = Some(End::Picture);
                To::Picture
            }
            "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl" | "footerr"
            | "footerf" => {
                let tag = if w.starts_with('h') {
                    "header"
                } else {
                    "footer"
                };
                let kind = match w.as_bytes().get(6) {
                    Some(b'l') => "even",
                    Some(b'f') => "first",
                    _ => "default",
                };
                self.count += 1;
                self.begin(&format!("word/{tag}{}.xml", self.count));
                end = Some(End::Story(tag, kind));
                To::Body
            }
            "footnote" => {
                self.count += 1;
                let n = self.count;
                self.mark(&format!("<footnoteReference id=\"{n}\"/>"));
                self.begin("word/footnotes.xml");
                end = Some(End::Note("footnote", n));
                To::Body
            }
            "field" => {
                self.mark("<fldChar fldCharType=\"begin\"/>");
                end = Some(End::Field);
                self.state().to
            }
            "atnauthor" | "atnref" | "atndate" | "atnparent" | "atrfstart" | "atrfend"
                if matches!(self.state().to, To::Body | To::Code) =>
            {
                self.code.clear();
                end = Some(End::About(match w {
                    "atnauthor" => "who",
                    "atnref" => "id",
                    "atndate" => "when",
                    "atnparent" => "back",
                    "atrfstart" => "Start",
                    _ => "End",
                }));
                To::Code
            }
            "annotation" if self.state().to == To::Body => {
                let r = std::mem::take(&mut self.remark);
                self.begin("word/comments.xml");
                end = Some(End::Remark(r));
                To::Body
            }
            "revtbl" if self.state().to == To::Body => To::People,
            "bkmkstart" if self.state().to == To::Body => {
                self.code.clear();
                end = Some(End::Bookmark);
                To::Code
            }
            "fldinst" => {
                self.code.clear();
                end = Some(End::Code);
                To::Code
            }
            "shp" | "shpgrp" => {
                self.shapes.push(Raw {
                    group: w == "shpgrp",
                    flags: 2 << 1 | 2 << 3,
                    ..Raw::default()
                });
                end = Some(End::Shape);
                To::Skip
            }
            "sp" => {
                self.name.clear();
                self.value.clear();
                end = Some(End::Prop);
                To::Skip
            }
            "sn" => To::Name,
            "sv" => To::Value,
            "shptxt" => {
                self.begin(&self.stories[self.stories.len() - 1].part.clone());
                end = Some(End::Words);
                To::Body
            }
            "nesttableprops" => {
                end = Some(End::Row(Box::new(std::mem::take(&mut self.row))));
                To::RowProps
            }
            "upr" => {
                self.top().before = self.state().to;
                To::Either
            }
            "ud" => self.state().before,
            "moMath" | "moMathPara" if self.state().to != To::Skip => {
                self.math_words.push(String::new());
                if self.state().to == To::Math {
                    end = Some(End::Tag {
                        name: w[1..].to_owned(),
                        from: self.math.len(),
                    });
                } else {
                    self.math.clear();
                    end = Some(End::Math);
                }
                self.math.push_str(&format!("<{}>", &w[1..]));
                To::Math
            }
            "listtext" | "pntext" => {
                self.story().listed = true;
                self.state().to
            }
            "pn" if self.state().to == To::Body => {
                self.pn = Pn {
                    start: 1,
                    ..Pn::default()
                };
                end = Some(End::Pn);
                To::Pn
            }
            "pntxta" | "pntxtb" if self.state().to == To::Pn => {
                self.code.clear();
                end = Some(End::PnText(w == "pntxta"));
                To::Code
            }
            "do" if self.state().to == To::Body => {
                self.old = Old {
                    flags: 2 << 1 | 2 << 3 | 3 << 5,
                    ..Old::default()
                };
                end = Some(End::Old);
                To::Old
            }
            "dptxbxtext" if self.state().to == To::Old => {
                self.begin(&self.stories[self.stories.len() - 1].part.clone());
                end = Some(End::OldWords);
                To::Body
            }
            "background" => {
                self.backing = true;
                end = Some(End::Background);
                To::Skip
            }
            "shppict" | "shpinst" | "fldrslt" | "result" | "mmath" | "ftntext" => self.state().to,
            "nonshppict" | "shprslt" | "info" | "listtable" | "listoverridetable" | "revtbl"
            | "rsidtbl" | "nonesttables" | "do" | "pn" | "bkmkstart" | "bkmkend" | "comment"
            | "annotation" | "atnid" | "atnauthor" | "atndate" | "atnref" | "atnparent"
            | "atntime" | "atnicn" | "atrfstart" | "atrfend" | "themedata"
            | "colorschememapping" | "latentstyles" | "datastore" | "generator" | "filetbl"
            | "objdata" | "objclass" | "objname" | "picprop" | "ftnsep" | "ftnsepc" | "ftncn"
            | "aftnsep" | "aftnsepc" | "aftncn" | "xe" | "tc" | "mmathPict" | "panose" | "falt"
            | "blipuid" | "private" | "passwordhash" | "mctrlPr" => To::Skip,
            _ => {
                if star && !matches!(w, "cs" | "ds" | "ts") {
                    self.top().to = To::Skip;
                    return true;
                }
                return false;
            }
        };
        self.top().to = to;
        if let Some(e) = end {
            self.on_end(e);
        }
        true
    }

    /// 开始单独的一篇。
    fn begin(&mut self, part: &str) {
        self.flush();
        self.stories.push(story(part));
        let s = plain(self.default_font);
        let t = self.top();
        t.chr = s;
        t.par = Par::default();
    }

    /// 一篇写完，取出内容。
    fn done(&mut self) -> (String, String) {
        self.flush();
        let last = self.story();
        if !last.runs.is_empty()
            || last
                .levels
                .iter()
                .all(|l| l.out.is_empty() && l.rows.is_empty())
        {
            self.paragraph(None, None);
        }
        self.shut(0);
        self.stories
            .pop()
            .map(|s| {
                (
                    s.levels
                        .into_iter()
                        .next()
                        .map(|l| l.out)
                        .unwrap_or_default(),
                    s.part,
                )
            })
            .unwrap_or_default()
    }

    fn close(&mut self) {
        // 单独的一篇，最后一段的格式还在这层括号里，先收好再出去。
        let whole = |e: &End| {
            matches!(
                e,
                End::Story(..) | End::Note(..) | End::Words | End::OldWords | End::Remark(..)
            )
        };
        let story = if self.stack.last().is_some_and(|s| s.1.iter().any(whole)) {
            self.done()
        } else {
            Default::default()
        };
        let Some((state, ends)) = self.stack.pop() else {
            return;
        };
        for e in ends.into_iter().rev() {
            match e {
                End::Story(tag, kind) => {
                    let (body, path) = &story;
                    let root = if tag == "header" { "hdr" } else { "ftr" };
                    self.parts
                        .put(path, format!("<{root} {NS}>{body}</{root}>"));
                    let id = self.parts.link(DOC, tag, path);
                    self.sect
                        .refs
                        .push_str(&format!("<{tag}Reference type=\"{kind}\" r:id=\"{id}\"/>"));
                }
                End::Note(name, n) => {
                    let body = &story.0;
                    self.notes[usize::from(name == "endnote")]
                        .push_str(&format!("<{name} id=\"{n}\">{body}</{name}>"));
                }
                End::Words => {
                    let body = story.0.clone();
                    if let Some(s) = self.shapes.last_mut() {
                        s.words = self.words.len();
                        self.words.push(body);
                    }
                }
                End::OldWords => {
                    self.old.words = self.words.len();
                    self.words.push(story.0.clone());
                }
                End::PnText(after) => {
                    let t = std::mem::take(&mut self.code);
                    *(if after {
                        &mut self.pn.after
                    } else {
                        &mut self.pn.before
                    }) = t;
                }
                End::Pn => {
                    let pn = std::mem::take(&mut self.pn);
                    // 和前一段一样的接着数。
                    if self.pns.last() != Some(&pn) {
                        self.pns.push(pn);
                    }
                    let n = self.pns.len() as i32;
                    self.top().par.attrs.insert("pn", n);
                }
                End::Old => self.old_shape(),
                End::Background => self.backing = false,
                End::Picture => self.picture(),
                End::Code => {
                    let code = std::mem::take(&mut self.code);
                    self.mark(&format!(
                        "<instrText xml:space=\"preserve\">{}</instrText>",
                        escape(&code)
                    ));
                    self.mark("<fldChar fldCharType=\"separate\"/>");
                }
                End::Bookmark => {
                    let name = std::mem::take(&mut self.code);
                    self.mark(&format!("<bookmarkStart name=\"{}\"/>", escape(&name)));
                }
                End::Field => self.mark("<fldChar fldCharType=\"end\"/>"),
                End::About(what) => {
                    let v = std::mem::take(&mut self.code);
                    let v = v.trim();
                    let n = v.parse().unwrap_or(0);
                    match what {
                        "who" => v.clone_into(&mut self.remark.who),
                        "id" => v.clone_into(&mut self.remark.id),
                        "when" => self.remark.when = n,
                        "back" => self.remark.back = n,
                        _ => {
                            self.flush();
                            let id = escape(v);
                            self.story()
                                .runs
                                .push_str(&format!("<commentRange{what} id=\"{id}\"/>"));
                        }
                    }
                }
                // 人名写在前面，编号、日期写在里面。
                End::Remark(before) => {
                    let mut r = std::mem::take(&mut self.remark);
                    if r.who.is_empty() {
                        r.who = before.who;
                    }
                    let n = self.remarks.len();
                    if r.id.is_empty() {
                        r.id = format!("#{n}");
                    }
                    let up = usize::try_from(-i64::from(r.back)).unwrap_or(0);
                    let up = n.checked_sub(up).filter(|u| *u < n);
                    let up = up.map(|u| format!(" parent=\"{}\"", self.remarks[u].0));
                    let id = escape(&r.id);
                    let xml = format!(
                        "<comment id=\"{id}\" author=\"{}\" date=\"{}\"{}>{}</comment>",
                        escape(&r.who),
                        moment(r.when),
                        up.unwrap_or_default(),
                        story.0
                    );
                    self.mark(&format!("<commentReference id=\"{id}\"/>"));
                    self.remarks.push((id, xml));
                }
                End::Prop => {
                    let (n, v) = (
                        std::mem::take(&mut self.name),
                        std::mem::take(&mut self.value),
                    );
                    if let Some(s) = self.shapes.last_mut() {
                        s.set(n.trim(), &v);
                    }
                }
                End::Shape => self.shape(),
                End::Row(row) => self.row = *row,
                End::Math => {
                    self.math_words.clear();
                    let from = if self.math.starts_with("<oMathPara>") {
                        "</oMathPara>"
                    } else {
                        "</oMath>"
                    };
                    self.math.push_str(from);
                    let m = std::mem::take(&mut self.math);
                    self.flush();
                    self.story().runs.push_str(&m);
                }
                End::Tag { name, from } => {
                    let words = self.math_words.pop().unwrap_or_default();
                    match name.as_str() {
                        "r" => {
                            let kind = match state.par.attrs.get("msty") {
                                Some(0) => "<rPr><sty val=\"p\"/></rPr>",
                                Some(1) => "<rPr><sty val=\"b\"/></rPr>",
                                Some(3) => "<rPr><sty val=\"bi\"/></rPr>",
                                _ if state.par.attrs.contains_key("mnor") => "<rPr><nor/></rPr>",
                                _ => "",
                            };
                            self.math
                                .push_str(&format!("{kind}<t>{}</t></r>", escape(&words)));
                        }
                        // 有文字的是设置，文字就是它的值。
                        _ if !words.trim().is_empty()
                            || self.math.len() == from + name.len() + 2
                                && name.ends_with("Chr") =>
                        {
                            self.math.truncate(from);
                            self.math
                                .push_str(&format!("<{name} val=\"{}\"/>", escape(words.trim())));
                        }
                        _ => self.math.push_str(&format!("</{name}>")),
                    }
                }
            }
        }
    }

    fn word(&mut self, w: &str, n: Option<i32>) {
        if w == "uc" {
            self.top().skip = n.unwrap_or(1).max(0) as usize;
            return;
        }
        if self.destination(w) {
            return;
        }
        match self.state().to {
            To::Fonts => {
                match w {
                    "f" => {
                        self.font = n.unwrap_or(0);
                        self.fonts.insert(self.font, (String::new(), 1));
                    }
                    "fcharset" => {
                        if let Some(f) = self.fonts.get_mut(&self.font) {
                            f.1 = n.unwrap_or(1);
                        }
                    }
                    _ => {}
                }
                return;
            }
            To::Colors => {
                if let Some(i) = ["red", "green", "blue"].iter().position(|c| *c == w) {
                    self.red[i] = Some(n.unwrap_or(0) as u8);
                }
                return;
            }
            To::Picture => {
                self.picture_word(w, n.unwrap_or(0));
                return;
            }
            To::Math => {
                if let Some(name) = w
                    .strip_prefix('m')
                    .filter(|_| !matches!(w, "mscr" | "msty" | "mnor" | "mlit" | "maln"))
                {
                    let from = self.math.len();
                    self.math.push_str(&format!("<{name}>"));
                    self.math_words.push(String::new());
                    self.on_end(End::Tag {
                        name: name.to_owned(),
                        from,
                    });
                    return;
                }
                if let Some(k) = ["msty", "mnor"].into_iter().find(|k| *k == w) {
                    self.top().par.attrs.insert(k, n.unwrap_or(1));
                }
                return;
            }
            To::Pn => {
                self.pn_word(w, n);
                return;
            }
            To::Old => {
                self.old_word(w, n.unwrap_or(0));
                return;
            }
            // 图形的位置写在跳过的内容里。
            To::Skip | To::Either | To::Code | To::Name | To::Value => {
                self.shape_word(w, n.unwrap_or(0));
                return;
            }
            _ => {}
        }
        if self.state().to == To::Styles && w == "outlinelevel" {
            let style = self.state().par.style;
            self.styles.entry(style).or_default().1 = n;
        }
        if self.character(w, n)
            || self.par_word(w, n)
            || self.row_word(w, n)
            || self.section_word(w, n)
        {
            return;
        }
        self.special(w, n);
    }

    fn special(&mut self, w: &str, n: Option<i32>) {
        let text = match w {
            "emdash" => "—",
            "endash" => "–",
            "bullet" => "•",
            "lquote" => "‘",
            "rquote" => "’",
            "ldblquote" => "“",
            "rdblquote" => "”",
            "emspace" => "\u{2003}",
            "enspace" => "\u{2002}",
            "qmspace" => "\u{2005}",
            "zwj" => "\u{200d}",
            "zwnj" => "\u{200c}",
            "zwbo" => "\u{200b}",
            "zwnbo" => "\u{2060}",
            "ltrmark" => "\u{200e}",
            "rtlmark" => "\u{200f}",
            _ => "",
        };
        if !text.is_empty() {
            return self.write(text);
        }
        let field = |code: &str| {
            format!(
                "<fldChar fldCharType=\"begin\"/><instrText>{code}</instrText><fldChar fldCharType=\"separate\"/><t>1</t><fldChar fldCharType=\"end\"/>"
            )
        };
        match w {
            "par" => self.paragraph(None, None),
            "sect" => {
                let s = self.section();
                self.paragraph(Some(s), Some(0));
            }
            "cell" => self.cell(1),
            "nestcell" => self.cell(self.state().par.level.max(2)),
            "row" => self.end_row(1),
            "nestrow" => self.end_row(self.state().par.level.max(2)),
            "tab" => self.mark("<tab/>"),
            "line" => self.mark("<br/>"),
            "page" => self.mark("<br type=\"page\"/>"),
            "column" => self.mark("<br type=\"column\"/>"),
            "chpgn" => self.mark(&field("PAGE")),
            "sectnum" => self.mark(&field("SECTION")),
            // 打开文件这天的日期、时间。
            "chdate" | "chdpl" | "chdpa" | "chtime" => {
                let now = crate::office::local_now();
                let (y, m, d) = crate::office::format::civil(now.floor() as i64 - 25569);
                let minutes = (now.fract() * 1440.0) as i64;
                let t = if w == "chtime" {
                    format!("{}:{:02}", minutes / 60, minutes % 60)
                } else {
                    format!("{y}/{m}/{d}")
                };
                self.write(&t);
            }
            "chftn" => {
                // 正文里的由脚注自己来写。
                let part = &self.stories[self.stories.len() - 1].part;
                if part.contains("notes") {
                    let e = part.contains("endnotes");
                    self.mark(if e { "<endnoteRef/>" } else { "<footnoteRef/>" });
                }
            }
            "ftnalt" => {
                // 改成尾注。
                let k = self.stack.len() - 1;
                if let Some(End::Note(name, n)) = self.stack[k]
                    .1
                    .iter_mut()
                    .find(|e| matches!(e, End::Note(..)))
                {
                    *name = "endnote";
                    let (a, b) = (
                        format!("<footnoteReference id=\"{n}\"/>"),
                        format!("<endnoteReference id=\"{n}\"/>"),
                    );
                    self.story().part = "word/endnotes.xml".into();
                    if let Some(s) = self.stories.iter_mut().rev().nth(1)
                        && let Some(at) = s.runs.rfind(&a)
                    {
                        s.runs.replace_range(at..at + a.len(), &b);
                    }
                }
            }
            "ansicpg" => self.ansi = n.unwrap_or(1252) as u16,
            "mac" => self.ansi = 10000,
            "deff" => {
                self.default_font = n.unwrap_or(0);
                self.top().chr.font = n.unwrap_or(0);
            }
            "stshfdbch" => self.default_east = n,
            "viewbksp" if n == Some(0) => {}
            "htmautsp" | "facingp" | "margmirror" | "viewbksp" => {
                let k = ["htmautsp", "facingp", "margmirror", "viewbksp"]
                    .into_iter()
                    .find(|k| *k == w)
                    .unwrap_or("");
                self.doc_flags.push(k);
            }
            _ => {}
        }
    }

    fn name_of(&self, f: i32) -> String {
        self.fonts.get(&f).map_or(String::new(), |f| {
            f.0.trim().trim_start_matches('@').to_owned()
        })
    }

    fn ink(&self, n: i32) -> Option<[u8; 3]> {
        self.colors.get(usize::try_from(n).ok()?).copied().flatten()
    }

    /// 字的格式；认得的返回 `true`。
    fn character(&mut self, w: &str, n: Option<i32>) -> bool {
        let font = self.default_font;
        let v = n.unwrap_or(0);
        let on = n != Some(0);
        let edge = &mut self.edge;
        let k = self.stack.len() - 1;
        let c = &mut self.stack[k].0.chr;
        let mut set = |b: u32| if on { c.on |= b } else { c.on &= !b };
        match w {
            "b" => set(bit::BOLD),
            "i" => set(bit::ITALIC),
            "strike" => set(bit::STRIKE),
            "striked" => set(bit::DOUBLE_STRIKE),
            "caps" => set(bit::CAPS),
            "scaps" => set(bit::SMALL_CAPS),
            "v" | "webhidden" => set(bit::HIDDEN),
            "outl" => set(bit::OUTLINE),
            "shad" => set(bit::SHADOW),
            "embo" => set(bit::EMBOSS),
            "impr" => set(bit::IMPRINT),
            "deleted" => set(bit::DELETED),
            "revised" => set(bit::REVISED),
            "mvf" => set(bit::DELETED | bit::MOVED),
            "mvt" => set(bit::REVISED | bit::MOVED),
            "revauth" => c.by[0].0 = v,
            "revdttm" => c.by[0].1 = v,
            "revauthdel" => c.by[1].0 = v,
            "revdttmdel" => c.by[1].1 = v,
            "mvauth" => (c.by[0].0, c.by[1].0) = (v, v),
            "mvdate" => (c.by[0].1, c.by[1].1) = (v, v),
            "crauth" => c.by[2].0 = v,
            "crdate" => c.by[2].1 = v,
            "plain" => *c = plain(font),
            "f" => {
                if c.class == Class::East {
                    c.east = n;
                } else {
                    c.font = v;
                }
            }
            "af" => match c.class {
                Class::East => c.east = n,
                Class::Western => c.font = v,
                Class::Other => {}
                Class::Turned => c.other[0] = n,
            },
            "ab" => c.other[1] = Some(i32::from(on)),
            "ai" => c.other[2] = Some(i32::from(on)),
            "afs" => c.other[3] = n,
            "loch" => c.class = Class::Western,
            "ltrch" => (c.class, c.turned) = (Class::Western, false),
            "dbch" => c.class = Class::East,
            "hich" => c.class = Class::Other,
            "rtlch" => (c.class, c.turned) = (Class::Turned, true),
            // 一处分成几段写的，后面几段写 -1。
            "fittext" => {
                if v > 0 {
                    self.fits += 1;
                    self.fit = v;
                }
                c.fit = Some((self.fit, self.fits));
            }
            "twoinone" => c.twin = v,
            "horzvert" => c.cross = n.or(Some(0)),
            "fs" => c.size = n.unwrap_or(24),
            "cf" => c.color = v,
            "cb" | "highlight" | "chcbpat" => c.back = v,
            "chcfpat" => c.shade.0 = v,
            "chshdng" => c.shade.2 = v,
            "super" => c.script = i8::from(on),
            "sub" => c.script = -i8::from(on),
            "nosupersub" => c.script = 0,
            "up" => c.raise = n.unwrap_or(6),
            "dn" => c.raise = -n.unwrap_or(6),
            "expnd" => c.spread = v * 5,
            "expndtw" => c.spread = v,
            "charscalex" => c.scale = n.unwrap_or(100),
            "ulc" => c.line_color = v,
            "ulnone" => c.line = "",
            "accnone" => c.dot = "",
            "accdot" => c.dot = "dot",
            "acccomma" => c.dot = "comma",
            "acccircle" => c.dot = "circle",
            "accunderdot" => c.dot = "underDot",
            "chbrdr" => *edge = Edge::Chr,
            _ => {
                let lines = [
                    ("ul", "single"),
                    ("ulw", "words"),
                    ("uld", "dotted"),
                    ("uldb", "double"),
                    ("ulth", "thick"),
                    ("uldash", "dash"),
                    ("uldashd", "dotDash"),
                    ("uldashdd", "dotDotDash"),
                    ("ulldash", "dashLong"),
                    ("ulwave", "wave"),
                    ("ulhwave", "wavyHeavy"),
                    ("ululdbwave", "wavyDouble"),
                    ("ulthd", "dottedHeavy"),
                    ("ulthdash", "dashedHeavy"),
                    ("ulthdashd", "dashDotHeavy"),
                    ("ulthdashdd", "dashDotDotHeavy"),
                    ("ulthldash", "dashLongHeavy"),
                ];
                let Some((_, name)) = lines.iter().find(|l| l.0 == w) else {
                    return false;
                };
                c.line = if on { name } else { "" };
            }
        }
        true
    }

    fn run_props(&self, c: &Chr) -> String {
        let mut s = String::new();
        let ascii = self.name_of(c.font);
        let east = match c.east.or(self.default_east) {
            _ if self
                .fonts
                .get(&c.font)
                .and_then(|f| charset(f.1))
                .is_some_and(wide_page)
                && c.east.is_none() =>
            {
                ascii.clone()
            }
            Some(f) => self.name_of(f),
            None => ascii.clone(),
        };
        if !ascii.is_empty() || !east.is_empty() {
            let other = c.other[0]
                .map(|f| self.name_of(f))
                .filter(|f| !f.is_empty());
            let other = other.unwrap_or_else(|| ascii.clone());
            let (a, o) = if c.turned {
                (other, ascii)
            } else {
                (ascii, other)
            };
            let (a, e, o) = (escape(&a), escape(&east), escape(&o));
            s.push_str(&format!(
                "<rFonts ascii=\"{a}\" hAnsi=\"{a}\" eastAsia=\"{e}\" cs=\"{o}\"/>"
            ));
        }
        for (b, tag) in SWITCHES {
            if c.on & b != 0 && !matches!(tag, "b" | "i") {
                s.push_str(&format!("<{tag}/>"));
            }
        }
        // 主要的那一套，和另一种方向的那一套。
        for (k, main, tag, over) in [
            (1, i32::from(c.on & bit::BOLD != 0), "b", "bCs"),
            (2, i32::from(c.on & bit::ITALIC != 0), "i", "iCs"),
            (3, c.size, "sz", "szCs"),
        ] {
            let other = c.other[k].unwrap_or(main);
            let (a, o) = if c.turned {
                (other, main)
            } else {
                (main, other)
            };
            s.push_str(&format!("<{tag} val=\"{a}\"/><{over} val=\"{o}\"/>"));
        }
        if let Some((w, id)) = c.fit.filter(|f| f.0 > 0) {
            s.push_str(&format!("<fitText val=\"{w}\" id=\"{id}\"/>"));
        }
        if c.twin >= 0 {
            let kinds = ["none", "round", "square", "angle", "curly"];
            s.push_str(&format!(
                "<eastAsianLayout combine=\"1\" combineBrackets=\"{}\"/>",
                kinds.get(c.twin as usize).unwrap_or(&"none")
            ));
        } else if let Some(k) = c.cross {
            s.push_str(&format!(
                "<eastAsianLayout vert=\"1\" vertCompress=\"{k}\"/>"
            ));
        }
        if let Some(c) = self.ink(c.color) {
            s.push_str(&format!("<color val=\"{}\"/>", hex(c)));
        }
        if !c.line.is_empty() {
            let color = self
                .ink(c.line_color)
                .map(|c| format!(" color=\"{}\"", hex(c)))
                .unwrap_or_default();
            s.push_str(&format!("<u val=\"{}\"{color}/>", c.line));
        }
        s.push_str(&self.shade((c.shade.0, c.back, c.shade.2)));
        match c.script {
            1 => s.push_str("<vertAlign val=\"superscript\"/>"),
            -1 => s.push_str("<vertAlign val=\"subscript\"/>"),
            _ => {}
        }
        for (tag, v, none) in [
            ("position", c.raise, 0),
            ("spacing", c.spread, 0),
            ("w", c.scale, 100),
        ] {
            if v != none {
                s.push_str(&format!("<{tag} val=\"{v}\"/>"));
            }
        }
        if !c.dot.is_empty() {
            s.push_str(&format!("<em val=\"{}\"/>", c.dot));
        }
        if let Some(b) = &c.border {
            s.push_str(&self.border("bdr", b));
        }
        s
    }

    /// 底色：前景、背景的颜色编号和前景占万分之几。
    fn shade(&self, (fore, back, part): (i32, i32, i32)) -> String {
        let (f, b) = (self.ink(fore), self.ink(back));
        if b.is_none() && part <= 0 {
            return String::new();
        }
        let (f, b, k) = (
            f.unwrap_or([0; 3]),
            b.unwrap_or([255; 3]),
            f64::from(part.clamp(0, 10000)) / 10000.0,
        );
        let mix =
            [0, 1, 2].map(|i| (f64::from(f[i]) * k + f64::from(b[i]) * (1.0 - k)).round() as u8);
        format!("<shd val=\"clear\" color=\"auto\" fill=\"{}\"/>", hex(mix))
    }

    fn border(&self, name: &str, b: &Border) -> String {
        if b.kind.is_empty() || b.kind == "nil" {
            return format!("<{name} val=\"nil\"/>");
        }
        let color = self.ink(b.color).map_or("auto".into(), hex);
        let size = (f64::from(b.width.clamp(0, 255)) * 0.4).round().max(2.0);
        format!(
            "<{name} val=\"{}\" sz=\"{size}\" space=\"{}\" color=\"{color}\"/>",
            b.kind,
            b.space / 20
        )
    }

    /// 正在设置的那条边。
    fn edges(&mut self) -> Vec<&mut Option<Border>> {
        let k = self.stack.len() - 1;
        let s = &mut self.stack[k].0;
        match self.edge {
            Edge::None => Vec::new(),
            Edge::Chr => vec![&mut s.chr.border],
            Edge::Par(i) => vec![&mut s.par.borders[i]],
            Edge::Box => s.par.borders[..4].iter_mut().collect(),
            Edge::Row(i) => vec![&mut self.row.borders[i]],
            Edge::Cell(i) => vec![&mut self.row.next.borders[i]],
            Edge::Page(i) => vec![&mut self.sect.borders[i]],
        }
    }

    fn par_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let v = n.unwrap_or(0);
        if let Some(rest) = w.strip_prefix("brdr") {
            let side = match rest {
                "t" => Some(Edge::Par(0)),
                "l" => Some(Edge::Par(1)),
                "b" => Some(Edge::Par(2)),
                "r" => Some(Edge::Par(3)),
                "btw" => Some(Edge::Par(4)),
                _ => None,
            };
            if let Some(e) = side {
                self.edge = e;
                for b in self.edges() {
                    *b = Some(Border::default());
                }
                return true;
            }
            let kind = match rest {
                "s" | "hair" | "sh" | "frame" => "single",
                "th" => "thick",
                "db" => "double",
                "dot" => "dotted",
                "dash" => "dashed",
                "dashsm" => "dashSmallGap",
                "dashd" => "dotDash",
                "dashdd" => "dotDotDash",
                "dashdotstr" => "dashDotStroked",
                "triple" => "triple",
                "tnthsg" => "thinThickSmallGap",
                "thtnsg" => "thickThinSmallGap",
                "tnthtnsg" => "thinThickThinSmallGap",
                "tnthmg" => "thinThickMediumGap",
                "thtnmg" => "thickThinMediumGap",
                "tnthtnmg" => "thinThickThinMediumGap",
                "tnthlg" => "thinThickLargeGap",
                "thtnlg" => "thickThinLargeGap",
                "tnthtnlg" => "thinThickThinLargeGap",
                "wavy" => "wave",
                "wavydb" => "doubleWave",
                "emboss" => "threeDEmboss",
                "engrave" => "threeDEngrave",
                "outset" => "outset",
                "inset" => "inset",
                "none" | "nil" | "tbl" => "nil",
                _ => "",
            };
            for b in self.edges() {
                let b = b.get_or_insert_with(Border::default);
                match rest {
                    "w" => b.width = v,
                    "cf" => b.color = v,
                    _ if !kind.is_empty() => b.kind = kind,
                    _ => {}
                }
            }
            return true;
        }
        if w == "box" {
            self.edge = Edge::Box;
            return true;
        }
        if w == "brsp" {
            for b in self.edges() {
                b.get_or_insert_with(Border::default).space = v;
            }
            return true;
        }
        let k = self.stack.len() - 1;
        let tab = &mut self.tab;
        let p = &mut self.stack[k].0.par;
        const NUMS: [&str; 20] = [
            "ls",
            "ilvl",
            "noline",
            "li",
            "ri",
            "fi",
            "lin",
            "rin",
            "sa",
            "sb",
            "sl",
            "slmult",
            "saauto",
            "sbauto",
            "outlinelevel",
            "keep",
            "keepn",
            "pagebb",
            "contextualspace",
            "rtlpar",
        ];
        if let Some(k) = NUMS.iter().find(|k| **k == w) {
            p.attrs.insert(k, n.unwrap_or(1));
            return true;
        }
        let frame = &mut p.frame;
        let place = |f: &mut HashMap<u16, i32>, shift: u32, v: i32| {
            let old = f.get(&0x261B).copied().unwrap_or(0);
            f.insert(0x261B, old & !(3 << shift) | v << shift);
        };
        match w {
            "pard" => {
                *p = Par::default();
                *tab = ("left", "");
            }
            "s" => p.style = v,
            "ql" => p.align = "left",
            "qr" => p.align = "right",
            "qc" => p.align = "center",
            "qj" => p.align = "both",
            "qd" => p.align = "distribute",
            "ltrpar" => {
                p.attrs.remove("rtlpar");
            }
            "widctlpar" => {
                p.attrs.insert("widow", 1);
            }
            "nowidctlpar" => {
                p.attrs.insert("widow", 0);
            }
            "nosnaplinegrid" => {
                p.attrs.insert("free", 1);
            }
            "intbl" => p.level = p.level.max(1),
            "itap" => p.level = v.clamp(0, 30) as usize,
            "cbpat" => p.shade.1 = v,
            "cfpat" => p.shade.0 = v,
            "shading" => p.shade.2 = v,
            "tqc" => tab.0 = "center",
            "tqr" => tab.0 = "right",
            "tqdec" => tab.0 = "decimal",
            "tldot" => tab.1 = "dot",
            "tlmdot" => tab.1 = "middleDot",
            "tlhyph" => tab.1 = "hyphen",
            "tlul" | "tlth" | "tleq" => tab.1 = "underscore",
            "tx" => {
                p.tabs.push((v, tab.0, tab.1));
                *tab = ("left", "");
            }
            "tb" => *tab = ("left", ""),
            "absw" => drop(frame.insert(0x841A, v)),
            "absh" => drop(frame.insert(
                0x442B,
                if v >= 0 {
                    v & 0x7FFF | 0x8000
                } else {
                    -v & 0x7FFF
                },
            )),
            "phpg" => place(frame, 6, 2),
            "phmrg" => place(frame, 6, 1),
            "phcol" => place(frame, 6, 0),
            "pvpg" => place(frame, 4, 1),
            "pvmrg" => place(frame, 4, 0),
            "pvpara" => place(frame, 4, 2),
            "posx" | "posnegx" => drop(frame.insert(0x8418, v)),
            "posy" | "posnegy" => drop(frame.insert(0x8419, v)),
            "posxc" => drop(frame.insert(0x8418, -4)),
            "posxr" => drop(frame.insert(0x8418, -8)),
            "posxi" => drop(frame.insert(0x8418, -12)),
            "posxo" => drop(frame.insert(0x8418, -16)),
            "posyt" => drop(frame.insert(0x8419, -4)),
            "posyc" => drop(frame.insert(0x8419, -8)),
            "posyb" => drop(frame.insert(0x8419, -12)),
            "dxfrtext" | "dfrmtxtx" => drop(frame.insert(0x842F, v)),
            "dfrmtxty" => drop(frame.insert(0x842E, v)),
            "nowrap" => drop(frame.insert(0x2423, 1)),
            "dropcapli" => {
                let t = frame.get(&0x442C).copied().unwrap_or(1) & 7;
                frame.insert(0x442C, v << 3 | t);
            }
            "dropcapt" => {
                let l = frame.get(&0x442C).copied().unwrap_or(0) & !7;
                frame.insert(0x442C, l | v & 7);
            }
            _ => return false,
        }
        true
    }

    fn par_props(&self, p: &Par, sect: Option<&str>) -> String {
        let get = |k: &str| p.attrs.get(k).copied();
        let on = |k: &str| get(k).is_some_and(|v| v != 0);
        let mut s = format!("<pStyle val=\"s{}\"/>", p.style);
        for (k, tag) in [
            ("keep", "keepLines"),
            ("keepn", "keepNext"),
            ("pagebb", "pageBreakBefore"),
            ("contextualspace", "contextualSpacing"),
            ("rtlpar", "bidi"),
            ("noline", "suppressLineNumbers"),
        ] {
            if on(k) {
                s.push_str(&format!("<{tag}/>"));
            }
        }
        s.push_str(&format!(
            "<widowControl val=\"{}\"/>",
            get("widow").unwrap_or(0)
        ));
        if on("free") {
            s.push_str("<snapToGrid val=\"0\"/>");
        }
        let (left, right, first) = (
            get("lin").or(get("li")).unwrap_or(0),
            get("rin").or(get("ri")).unwrap_or(0),
            get("fi").unwrap_or(0),
        );
        let first = if first < 0 {
            format!("hanging=\"{}\"", -first)
        } else {
            format!("firstLine=\"{first}\"")
        };
        s.push_str(&format!("<ind left=\"{left}\" right=\"{right}\" {first}/>"));
        s.push_str(&format!(
            "<spacing before=\"{}\" after=\"{}\"",
            get("sb").unwrap_or(0),
            get("sa").unwrap_or(0)
        ));
        for (k, a) in [
            ("sbauto", "beforeAutospacing"),
            ("saauto", "afterAutospacing"),
        ] {
            if on(k) {
                s.push_str(&format!(" {a}=\"1\""));
            }
        }
        match get("sl").unwrap_or(0) {
            0 => {}
            l if on("slmult") => s.push_str(&format!(" line=\"{}\" lineRule=\"auto\"", l.abs())),
            l if l < 0 => s.push_str(&format!(" line=\"{}\" lineRule=\"exact\"", -l)),
            l => s.push_str(&format!(" line=\"{l}\" lineRule=\"atLeast\"")),
        }
        s.push_str("/>");
        if !p.align.is_empty() {
            s.push_str(&format!("<jc val=\"{}\"/>", p.align));
        }
        if !p.tabs.is_empty() {
            s.push_str("<tabs>");
            for (at, kind, lead) in &p.tabs {
                let lead = if lead.is_empty() {
                    String::new()
                } else {
                    format!(" leader=\"{lead}\"")
                };
                s.push_str(&format!("<tab val=\"{kind}\" pos=\"{at}\"{lead}/>"));
            }
            s.push_str("</tabs>");
        }
        if p.borders.iter().flatten().any(|b| !b.kind.is_empty()) {
            s.push_str("<pBdr>");
            for (b, name) in p
                .borders
                .iter()
                .zip(["top", "left", "bottom", "right", "between"])
            {
                s.push_str(&b.as_ref().map(|b| self.border(name, b)).unwrap_or_default());
            }
            s.push_str("</pBdr>");
        }
        s.push_str(&self.shade(p.shade));
        if let Some(l) = get("outlinelevel")
            .or_else(|| {
                self.styles
                    .get(&p.style)
                    .and_then(|(name, l)| l.or_else(|| heading(name)))
            })
            .filter(|l| (0..9).contains(l))
        {
            s.push_str(&format!("<outlineLvl val=\"{l}\"/>"));
        }
        // 文字里没有写出编号时才用得着，最后再看。
        let part = &self.stories[self.stories.len() - 1].part;
        let list = get("pn").map(|n| (PN + n, 0)).or_else(|| {
            let ls = get("ls").filter(|n| *n > 0)?;
            Some((ls, get("ilvl").unwrap_or(0)))
        });
        if let Some((id, level)) = list.filter(|_| part == DOC) {
            s.push_str(&format!(
                "{LIST}<ilvl val=\"{level}\"/><numId val=\"{id}\"/></numPr>"
            ));
        }
        if p.level == 0 {
            s.push_str(&frame_props(&p.frame).unwrap_or_default());
        }
        s.push_str(sect.unwrap_or(""));
        s
    }

    /// 一段结束。`level`：不管段落自己怎么说，放进第几层表格。
    fn paragraph(&mut self, sect: Option<String>, level: Option<usize>) {
        if !matches!(self.state().to, To::Body) {
            return;
        }
        self.flush();
        let p = self.state().par.clone();
        let level = level.unwrap_or(p.level);
        let mut props = self.par_props(&p, sect.as_deref());
        // Word 会把编号写在文字里；没写的才照列表的定义数。
        let ls = p.attrs.get("ls").copied().unwrap_or(0);
        if std::mem::take(&mut self.story().listed) {
            self.told.insert(ls);
            props = unlisted(&props);
        } else if ls > 0 && self.told.contains(&ls) {
            props = unlisted(&props);
        }
        let c = self.state().chr.clone();
        let mut mark = self.run_props(&c);
        if c.on & bit::DELETED != 0 {
            mark.push_str(&format!("<del{}/>", self.by(c.by[1])));
        }
        self.shut(level);
        let s = self.story();
        let runs = std::mem::take(&mut s.runs);
        if let Some(l) = s.levels.last_mut() {
            l.out
                .push_str(&format!("<p><pPr>{props}<rPr>{mark}</rPr></pPr>{runs}</p>"));
        }
    }

    // ---- 表格 ----

    /// 收起比 `n` 深的表格；不够深就补上。
    fn shut(&mut self, n: usize) {
        while self.story().levels.len() > n + 1 {
            let Some(l) = self.story().levels.pop() else {
                break;
            };
            let mut out = self.table(&l.rows);
            // 没有写完的行，内容留着。
            out.extend(l.cells);
            out.push_str(&l.out);
            if let Some(up) = self.story().levels.last_mut() {
                up.out.push_str(&out);
            }
        }
        while self.story().levels.len() < n + 1 {
            self.story().levels.push(Level::default());
        }
    }

    fn cell(&mut self, level: usize) {
        self.paragraph(None, Some(level));
        if let Some(l) = self.story().levels.last_mut() {
            let text = std::mem::take(&mut l.out);
            l.cells.push(text);
        }
    }

    fn end_row(&mut self, level: usize) {
        self.flush();
        self.shut(level);
        let row = self.row.clone();
        if let Some(l) = self.story().levels.last_mut() {
            let cells = std::mem::take(&mut l.cells);
            if !cells.is_empty() {
                l.rows.push((row, cells));
            }
        }
    }

    fn row_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let v = n.unwrap_or(0);
        let r = &mut self.row;
        match w {
            "trowd" => *r = Row::default(),
            "trleft" => r.left = v,
            "trgaph" => r.gap = v,
            "trrh" => r.height = v,
            "trhdr" => r.head = true,
            "trkeep" => r.whole = true,
            "rtlrow" | "taprtl" => r.turned = true,
            "trql" => r.align = "left",
            "trqc" => r.align = "center",
            "trqr" => r.align = "right",
            "trpaddt" => r.pad[0] = n,
            "trpaddl" => r.pad[1] = n,
            "trpaddb" => r.pad[2] = n,
            "trpaddr" => r.pad[3] = n,
            // Word 把上和左写反了，一直没改。
            "clpadl" => r.next.pad[0] = n,
            "clpadt" => r.next.pad[1] = n,
            "clpadb" => r.next.pad[2] = n,
            "clpadr" => r.next.pad[3] = n,
            "clvertalt" => r.next.align = "top",
            "clvertalc" => r.next.align = "center",
            "clvertalb" => r.next.align = "bottom",
            "cltxtbrl" | "cltxtbrlv" => r.next.flow = "tbRl",
            "cltxbtlr" => r.next.flow = "btLr",
            "clmgf" => r.next.across = 1,
            "clmrg" => r.next.across = 2,
            "clvmgf" => r.next.down = 1,
            "clvmrg" => r.next.down = 2,
            "clcbpat" => r.next.shade.1 = v,
            "clcfpat" => r.next.shade.0 = v,
            "clshdng" => r.next.shade.2 = v,
            "cellx" => {
                let mut c = std::mem::take(&mut r.next);
                c.right = v;
                r.cells.push(c);
            }
            "tphpg" => drop(r.place.insert("horzAnchor", "page".into())),
            "tphmrg" => drop(r.place.insert("horzAnchor", "margin".into())),
            "tphcol" => drop(r.place.insert("horzAnchor", "text".into())),
            "tpvpg" => drop(r.place.insert("vertAnchor", "page".into())),
            "tpvmrg" => drop(r.place.insert("vertAnchor", "margin".into())),
            "tpvpara" => drop(r.place.insert("vertAnchor", "text".into())),
            "tposx" | "tposnegx" => drop(r.place.insert("tblpX", v.to_string())),
            "tposy" | "tposnegy" => drop(r.place.insert("tblpY", v.to_string())),
            "tposxc" => drop(r.place.insert("tblpXSpec", "center".into())),
            "tposxr" => drop(r.place.insert("tblpXSpec", "right".into())),
            "tposyt" => drop(r.place.insert("tblpYSpec", "top".into())),
            "tposyc" => drop(r.place.insert("tblpYSpec", "center".into())),
            "tposyb" => drop(r.place.insert("tblpYSpec", "bottom".into())),
            "tdfrmtxtLeft" => drop(r.place.insert("leftFromText", v.to_string())),
            "tdfrmtxtRight" => drop(r.place.insert("rightFromText", v.to_string())),
            "tdfrmtxtTop" => drop(r.place.insert("topFromText", v.to_string())),
            "tdfrmtxtBottom" => drop(r.place.insert("bottomFromText", v.to_string())),
            _ => {
                let row = [
                    "trbrdrt", "trbrdrl", "trbrdrb", "trbrdrr", "trbrdrh", "trbrdrv",
                ]
                .iter()
                .position(|k| *k == w);
                let cell = [
                    "clbrdrt", "clbrdrl", "clbrdrb", "clbrdrr", "cldglu", "cldgll",
                ]
                .iter()
                .position(|k| *k == w);
                self.edge = match (row, cell) {
                    (Some(i), _) => Edge::Row(i),
                    (_, Some(i)) => Edge::Cell(i),
                    _ => return false,
                };
                for b in self.edges() {
                    *b = Some(Border::default());
                }
            }
        }
        true
    }

    fn table(&self, rows: &[(Row, Vec<String>)]) -> String {
        let Some((first, _)) = rows.first() else {
            return String::new();
        };
        let mut edges: Vec<i32> = rows
            .iter()
            .flat_map(|(r, _)| std::iter::once(r.left).chain(r.cells.iter().map(|c| c.right)))
            .collect();
        edges.sort_unstable();
        edges.dedup_by(|a, b| *a - *b < 12);
        let col = |x: i32| edges.partition_point(|e| *e <= x + 11).saturating_sub(1);
        let pads = |r: &Row| {
            [
                r.pad[0].unwrap_or(0),
                r.pad[1].unwrap_or(r.gap),
                r.pad[2].unwrap_or(0),
                r.pad[3].unwrap_or(r.gap),
            ]
        };
        let names = ["top", "left", "bottom", "right", "insideH", "insideV"];
        let pad = pads(first);
        let lead = edges.first().copied().unwrap_or(0);
        let mut out = format!(
            "<tbl><tblPr><tblW w=\"{}\" type=\"dxa\"/><tblLayout type=\"fixed\"/><tblLook val=\"0000\"/><tblInd w=\"{}\" type=\"dxa\"/>",
            edges.last().copied().unwrap_or(0) - lead,
            lead + pad[1]
        );
        if first.turned {
            out.push_str("<bidiVisual/>");
        }
        if !first.align.is_empty() {
            out.push_str(&format!("<jc val=\"{}\"/>", first.align));
        }
        out.push_str("<tblCellMar>");
        for (n, p) in names.iter().zip(pad) {
            out.push_str(&format!("<{n} w=\"{p}\" type=\"dxa\"/>"));
        }
        out.push_str("</tblCellMar>");
        if !first.place.is_empty() {
            out.push_str("<tblpPr");
            for (k, v) in &first.place {
                out.push_str(&format!(" {k}=\"{v}\""));
            }
            out.push_str("/>");
        }
        out.push_str("</tblPr><tblGrid>");
        for w in edges.windows(2) {
            out.push_str(&format!("<gridCol w=\"{}\"/>", w[1] - w[0]));
        }
        out.push_str("</tblGrid>");
        for (y, (r, texts)) in rows.iter().enumerate() {
            out.push_str("<tr><trPr>");
            if col(r.left) > 0 {
                out.push_str(&format!("<gridBefore val=\"{}\"/>", col(r.left)));
            }
            if r.height != 0 {
                out.push_str(&format!(
                    "<trHeight val=\"{}\" hRule=\"{}\"/>",
                    r.height.abs(),
                    if r.height < 0 { "exact" } else { "atLeast" }
                ));
            }
            if r.whole {
                out.push_str("<cantSplit/>");
            }
            if r.head {
                out.push_str("<tblHeader/>");
            }
            out.push_str("</trPr>");
            let own = pads(r);
            let mut left = r.left;
            let mut k = 0;
            while k < r.cells.len().max(texts.len()) {
                let mut c = r.cells.get(k).cloned().unwrap_or(Cell {
                    right: left + 1440,
                    ..Cell::default()
                });
                let from = k;
                k += 1;
                while c.across == 1 && r.cells.get(k).is_some_and(|n| n.across == 2) {
                    c.right = r.cells[k].right;
                    c.borders[3].clone_from(&r.cells[k].borders[3]);
                    k += 1;
                }
                let span = col(c.right).saturating_sub(col(left)).max(1);
                out.push_str(&format!(
                    "<tc><tcPr><tcW w=\"{}\" type=\"dxa\"/>",
                    c.right - left
                ));
                left = c.right;
                if span > 1 {
                    out.push_str(&format!("<gridSpan val=\"{span}\"/>"));
                }
                out.push_str(["", "<vMerge val=\"restart\"/>", "<vMerge/>"][usize::from(c.down)]);
                out.push_str("<tcBorders>");
                let inner = [y > 0, from > 0, y + 1 < rows.len(), k < r.cells.len()];
                for (i, name) in names[..4].iter().enumerate() {
                    let row = r.borders[if inner[i] { 4 + i % 2 } else { i }].as_ref();
                    if let Some(b) = c.borders[i].as_ref().filter(|b| !b.kind.is_empty()).or(row) {
                        out.push_str(&self.border(name, b));
                    }
                }
                for (b, name) in c.borders[4..].iter().zip(["tl2br", "tr2bl"]) {
                    if let Some(b) = b.as_ref().filter(|b| !b.kind.is_empty()) {
                        out.push_str(&self.border(name, b));
                    }
                }
                out.push_str("</tcBorders>");
                out.push_str(&self.shade(c.shade));
                if own != pad || c.pad.iter().any(Option::is_some) {
                    out.push_str("<tcMar>");
                    for ((n, p), d) in names.iter().zip(c.pad).zip(own) {
                        out.push_str(&format!("<{n} w=\"{}\" type=\"dxa\"/>", p.unwrap_or(d)));
                    }
                    out.push_str("</tcMar>");
                }
                if !c.flow.is_empty() {
                    out.push_str(&format!("<textDirection val=\"{}\"/>", c.flow));
                }
                if !c.align.is_empty() {
                    out.push_str(&format!("<vAlign val=\"{}\"/>", c.align));
                }
                let text = texts
                    .get(from)
                    .map(String::as_str)
                    .filter(|t| !t.is_empty() && c.down != 2)
                    .unwrap_or("<p/>");
                out.push_str(&format!("</tcPr>{text}</tc>"));
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbl>");
        out
    }

    // ---- 节 ----

    fn section_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let v = n.unwrap_or(0);
        const PAPER: [&str; 9] = [
            "paperw", "paperh", "margl", "margr", "margt", "margb", "gutter", "deftab", "pgnstart",
        ];
        if let Some(k) = PAPER.iter().find(|k| **k == w) {
            self.paper.insert(k, v);
            return true;
        }
        if self.note_word(w, n) {
            return true;
        }
        const NUMS: [&str; 22] = [
            "pgwsxn",
            "pghsxn",
            "marglsxn",
            "margrsxn",
            "margtsxn",
            "margbsxn",
            "guttersxn",
            "headery",
            "footery",
            "cols",
            "colsx",
            "linebetcol",
            "titlepg",
            "pgnrestart",
            "pgnstarts",
            "sectlinegrid",
            "linemod",
            "linex",
            "linestarts",
            "stextflow",
            "rtlsect",
            "pgbrdropt",
        ];
        let s = &mut self.sect;
        if let Some(k) = NUMS.iter().find(|k| **k == w) {
            s.nums.insert(k, n.unwrap_or(1));
            return true;
        }
        match w {
            "sectd" => {
                let refs = std::mem::take(&mut s.refs);
                *s = Sect {
                    refs,
                    ..Sect::default()
                };
            }
            "linerestart" => s.lines = "newSection",
            "lineppage" => s.lines = "newPage",
            "linecont" => s.lines = "continuous",
            "sbknone" => s.kind = "continuous",
            "sbkcol" => s.kind = "nextColumn",
            "sbkpage" => s.kind = "nextPage",
            "sbkeven" => s.kind = "evenPage",
            "sbkodd" => s.kind = "oddPage",
            "colno" => s.column = v.clamp(1, 60) as usize - 1,
            "colw" | "colsr" => {
                if s.columns.len() <= s.column {
                    s.columns.resize(s.column + 1, (0, 0));
                }
                let c = &mut s.columns[s.column];
                if w == "colw" { c.0 = v } else { c.1 = v }
            }
            "pgndec" => s.number = "decimal",
            "pgnucrm" => s.number = "upperRoman",
            "pgnlcrm" => s.number = "lowerRoman",
            "pgnucltr" => s.number = "upperLetter",
            "pgnlcltr" => s.number = "lowerLetter",
            "vertalt" => s.align = "top",
            "vertalc" => s.align = "center",
            "vertalb" => s.align = "bottom",
            "vertalj" => s.align = "both",
            "sectspecifyl" => s.grid = "lines",
            "sectspecifycl" => s.grid = "linesAndChars",
            "pgbrdrt" => self.edge = Edge::Page(0),
            "pgbrdrl" => self.edge = Edge::Page(1),
            "pgbrdrb" => self.edge = Edge::Page(2),
            "pgbrdrr" => self.edge = Edge::Page(3),
            _ => return false,
        }
        true
    }

    /// `\\ftnstart`、`\\saftnnrlc` 这些：`s` 是这一节的，`a` 是尾注的。
    fn note_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let own = w.strip_prefix('s').filter(|r| r.contains("ftn"));
        let rest = own.unwrap_or(w);
        let end = rest.strip_prefix('a').filter(|r| r.starts_with("ftn"));
        let Some(what) = end.unwrap_or(rest).strip_prefix("ftn") else {
            return false;
        };
        let rules = if own.is_some() {
            &mut self.sect.rules
        } else {
            &mut self.rules
        };
        let r = &mut rules[usize::from(end.is_some())];
        match what {
            "start" => r.start = n,
            "rstpg" => r.again = "eachPage",
            "restart" => r.again = "eachSect",
            "rstcont" => r.again = "continuous",
            _ => {
                let kinds = [
                    ("nar", "decimal"),
                    ("nalc", "lowerLetter"),
                    ("nauc", "upperLetter"),
                    ("nrlc", "lowerRoman"),
                    ("nruc", "upperRoman"),
                    ("nchi", "chicago"),
                    ("nchosung", "chosung"),
                    ("nganada", "ganada"),
                    ("ncnum", "decimalEnclosedCircle"),
                    ("ndbnum", "ideographDigital"),
                    ("ndbnumd", "koreanDigital"),
                    ("ndbnumt", "japaneseCounting"),
                    ("ndbnumk", "japaneseLegal"),
                    ("ndbar", "decimalFullWidth"),
                    ("ngbnum", "decimalEnclosedFullstop"),
                    ("ngbnumd", "decimalEnclosedParen"),
                    ("ngbnuml", "decimalEnclosedCircleChinese"),
                    ("ngbnumk", "ideographEnclosedCircle"),
                    ("nzodiac", "ideographTraditional"),
                    ("nzodiacd", "ideographZodiac"),
                    ("nzodiacl", "ideographZodiacTraditional"),
                ];
                let Some(k) = kinds.iter().find(|k| k.0 == what) else {
                    return false;
                };
                r.kind = k.1;
            }
        }
        true
    }

    fn section(&mut self) -> String {
        let refs = std::mem::take(&mut self.sect.refs);
        let s = &self.sect;
        let get = |own: &str, all: &str, d: i32| {
            s.nums
                .get(own)
                .or_else(|| self.paper.get(all))
                .copied()
                .unwrap_or(d)
        };
        let on = |k: &str| s.nums.get(k).is_some_and(|v| *v != 0);
        let mut o = format!(
            "<sectPr>{refs}<type val=\"{}\"/>",
            if s.kind.is_empty() {
                "nextPage"
            } else {
                s.kind
            }
        );
        o.push_str(&format!(
            "<pgSz w=\"{}\" h=\"{}\"/>",
            get("pgwsxn", "paperw", 12240),
            get("pghsxn", "paperh", 15840)
        ));
        o.push_str(&format!(
            "<pgMar top=\"{}\" right=\"{}\" bottom=\"{}\" left=\"{}\" header=\"{}\" footer=\"{}\" gutter=\"{}\"/>",
            get("margtsxn", "margt", 1440),
            get("margrsxn", "margr", 1800),
            get("margbsxn", "margb", 1440),
            get("marglsxn", "margl", 1800),
            get("headery", "", 720),
            get("footery", "", 720),
            get("guttersxn", "gutter", 0)
        ));
        if s.borders.iter().flatten().any(|b| !b.kind.is_empty()) {
            let how = get("pgbrdropt", "", 0);
            o.push_str(&format!(
                "<pgBorders offsetFrom=\"{}\" display=\"{}\">",
                // 没写的，Word 从纸边量起。
                if s.nums.contains_key("pgbrdropt") && how >> 5 & 7 != 1 {
                    "text"
                } else {
                    "page"
                },
                ["allPages", "firstPage", "notFirstPage"]
                    .get((how & 7) as usize)
                    .unwrap_or(&"allPages")
            ));
            for (b, name) in s.borders.iter().zip(["top", "left", "bottom", "right"]) {
                o.push_str(&b.as_ref().map(|b| self.border(name, b)).unwrap_or_default());
            }
            o.push_str("</pgBorders>");
        }
        let count = get("cols", "", 1).max(1);
        let equal = s.columns.iter().all(|c| c.0 == 0);
        o.push_str(&format!(
            "<cols num=\"{count}\" space=\"{}\" sep=\"{}\" equalWidth=\"{}\">",
            get("colsx", "", 720),
            u8::from(on("linebetcol")),
            u8::from(equal)
        ));
        for c in s
            .columns
            .iter()
            .take(if equal { 0 } else { count as usize })
        {
            o.push_str(&format!("<col w=\"{}\" space=\"{}\"/>", c.0, c.1));
        }
        o.push_str("</cols>");
        if on("titlepg") {
            o.push_str("<titlePg/>");
        }
        o.push_str(&format!(
            "<pgNumType fmt=\"{}\"",
            if s.number.is_empty() {
                "decimal"
            } else {
                s.number
            }
        ));
        if on("pgnrestart") {
            o.push_str(&format!(" start=\"{}\"", get("pgnstarts", "pgnstart", 1)));
        }
        o.push_str(&format!(
            "/><vAlign val=\"{}\"/>",
            if s.align.is_empty() { "top" } else { s.align }
        ));
        for (r, tag) in s.rules.iter().zip(["footnotePr", "endnotePr"]) {
            o.push_str(&r.xml(tag));
        }
        let by = get("linemod", "", 0);
        if by > 0 {
            o.push_str(&format!(
                "<lnNumType countBy=\"{by}\" start=\"{}\" restart=\"{}\"",
                get("linestarts", "", 1) - 1,
                if s.lines.is_empty() {
                    "newPage"
                } else {
                    s.lines
                }
            ));
            let gap = get("linex", "", 0);
            if gap > 0 {
                o.push_str(&format!(" distance=\"{gap}\""));
            }
            o.push_str("/>");
        }
        if on("rtlsect") {
            o.push_str("<bidi/>");
        }
        match get("stextflow", "", 0) {
            1 | 5 => o.push_str("<textDirection val=\"tbRl\"/>"),
            3 => o.push_str("<textDirection val=\"btLr\"/>"),
            _ => {}
        }
        if !s.grid.is_empty() {
            o.push_str(&format!(
                "<docGrid type=\"{}\" linePitch=\"{}\"/>",
                s.grid,
                get("sectlinegrid", "", 360)
            ));
        }
        o.push_str("</sectPr>");
        o
    }

    // ---- 老式的编号和绘图对象 ----

    fn pn_word(&mut self, w: &str, n: Option<i32>) {
        let p = &mut self.pn;
        match w {
            "pnlvlblt" => p.kind = "bullet",
            "pnstart" => p.start = n.unwrap_or(1),
            _ => {
                let kinds = [
                    ("pndec", "decimal"),
                    ("pncard", "cardinalText"),
                    ("pnucltr", "upperLetter"),
                    ("pnucrm", "upperRoman"),
                    ("pnlcltr", "lowerLetter"),
                    ("pnlcrm", "lowerRoman"),
                    ("pnord", "ordinal"),
                    ("pnordt", "ordinalText"),
                    ("pncnum", "decimalEnclosedCircle"),
                    ("pndbnum", "ideographDigital"),
                    ("pnaiu", "aiueo"),
                    ("pnaiud", "aiueoFullWidth"),
                    ("pniroha", "iroha"),
                    ("pnzodiac", "ideographTraditional"),
                    ("pnganada", "ganada"),
                    ("pnchosung", "chosung"),
                    ("pndecd", "decimalFullWidth"),
                    ("pngbnum", "decimalEnclosedFullstop"),
                ];
                if let Some(k) = kinds.iter().find(|k| k.0 == w) {
                    p.kind = k.1;
                }
            }
        }
    }

    fn old_word(&mut self, w: &str, v: i32) {
        let o = &mut self.old;
        let mut set = |shift: u32, v: u32| o.flags = o.flags & !(3 << shift) | v << shift;
        match w {
            "dobxmargin" => set(1, 0),
            "dobxpage" => set(1, 1),
            "dobxcolumn" => set(1, 2),
            "dobymargin" => set(3, 0),
            "dobypage" => set(3, 1),
            "dobypara" => set(3, 2),
            "dprect" => o.kind = 1,
            "dproundr" => o.kind = 2,
            "dpellipse" => o.kind = 3,
            "dpline" => o.kind = 20,
            "dparc" => o.kind = 19,
            "dptxbx" | "dpcallout" => o.kind = 202,
            "dppolyline" | "dppolygon" => o.kind = 100,
            "dpptx" => o.points.push([v, 0]),
            "dppty" => {
                if let Some(p) = o.points.last_mut() {
                    p[1] = v;
                }
            }
            _ => drop(o.nums.insert(w.to_owned(), v)),
        }
    }

    fn old_shape(&mut self) {
        let o = std::mem::take(&mut self.old);
        if o.kind == 0 {
            return;
        }
        let n = |k: &str| o.nums.get(k).copied();
        let rgb = |k: &str| {
            // 填充写作 `dpfillfgcr`，线条写作 `dplinecor`。
            let co = if k == "dpline" { "co" } else { "c" };
            let c = |s: &str| n(&format!("{k}{co}{s}")).map(|v| v.clamp(0, 255));
            // 灰度的只有一个数。
            let gray = n(&format!("{k}gray"));
            match (c("r"), c("g"), c("b"), gray) {
                (Some(r), Some(g), Some(b), _) => Some(r | g << 8 | b << 16),
                (.., Some(g)) => Some(g.clamp(0, 255) * 0x01_01_01),
                _ => None,
            }
        };
        let (x, y) = (n("dpx").unwrap_or(0), n("dpy").unwrap_or(0));
        let (w, h) = (n("dpxsize").unwrap_or(0), n("dpysize").unwrap_or(0));
        let mut raw = Raw {
            kind: o.kind,
            flags: o.flags,
            rect: [x, y, x + w, y + h],
            words: o.words,
            ..Raw::default()
        };
        if o.kind == 20 && o.points.len() > 1 {
            let (a, b) = (o.points[0], o.points[1]);
            let (l, t) = (a[0].min(b[0]), a[1].min(b[1]));
            raw.rect = [x + l, y + t, x + a[0].max(b[0]), y + a[1].max(b[1])];
            raw.flip = if a[0] > b[0] { 0x40 } else { 0 } | if a[1] > b[1] { 0x80 } else { 0 };
        } else if o.kind == 100 {
            let all: String = o
                .points
                .iter()
                .map(|p| format!(";({},{})", p[0], p[1]))
                .collect();
            raw.set("geoRight", &w.max(1).to_string());
            raw.set("geoBottom", &h.max(1).to_string());
            raw.set("pVertices", &format!("8;{}{all}", o.points.len()));
            raw.kind = 0;
        }
        let pattern = n("dpfillpat").unwrap_or(0);
        let fill = match pattern {
            0 => None,
            // 实心的用前景色，别的花纹当作两种颜色掺在一起的底色。
            1 => rgb("dpfillfg"),
            _ => rgb("dpfillbg"),
        };
        raw.set("fFilled", if fill.is_some() { "1" } else { "0" });
        raw.set("fillColor", &fill.unwrap_or(0xFF_FF_FF).to_string());
        let line = n("dplinehollow").is_none();
        raw.set("fLine", if line { "1" } else { "0" });
        raw.set("lineColor", &rgb("dpline").unwrap_or(0).to_string());
        raw.set(
            "lineWidth",
            &(n("dplinew").unwrap_or(15).max(1) * 635).to_string(),
        );
        let dash = [
            ("dplinedash", "1"),
            ("dplinedot", "2"),
            ("dplinedado", "3"),
            ("dplinedadodo", "4"),
        ];
        if let Some(d) = dash.iter().find(|d| n(d.0).is_some()) {
            raw.set("lineDashing", d.1);
        }
        if let Some(m) = n("dptxbxmar") {
            for k in ["dxTextLeft", "dyTextTop", "dxTextRight", "dyTextBottom"] {
                raw.set(k, &(m * 635).to_string());
            }
        }
        self.place(&raw);
    }

    // ---- 图片和图形 ----

    fn picture_word(&mut self, w: &str, n: i32) {
        let Some(p) = self.pictures.last_mut() else {
            return;
        };
        match w {
            "pngblip" => p.kind = "png",
            "jpegblip" => p.kind = "jpeg",
            "emfblip" => p.kind = "emf",
            "wmetafile" => p.kind = "wmf",
            "dibitmap" => p.kind = "bmp",
            "macpict" => p.kind = "pict",
            _ => {
                const NUMS: [&str; 10] = [
                    "picw",
                    "pich",
                    "picwgoal",
                    "pichgoal",
                    "picscalex",
                    "picscaley",
                    "piccropl",
                    "piccropr",
                    "piccropt",
                    "piccropb",
                ];
                if let Some(k) = NUMS.iter().find(|k| **k == w) {
                    p.nums.insert(k, n);
                }
            }
        }
    }

    fn picture(&mut self) {
        let Some(p) = self.pictures.pop() else { return };
        let get = |k: &str| f64::from(p.nums.get(k).copied().unwrap_or(0));
        // 图元文件的原始大小按百分之一毫米，位图按像素。
        let unit = if matches!(p.kind, "wmf" | "emf") {
            1440.0 / 2540.0
        } else {
            15.0
        };
        let side = |goal: &str, raw: &str| {
            if get(goal) > 0.0 {
                get(goal)
            } else {
                get(raw) * unit
            }
        };
        let (w, h) = (side("picwgoal", "picw"), side("pichgoal", "pich"));
        if p.data.is_empty() {
            return;
        }
        let data = match p.kind {
            "wmf" => escher::with_size(w, h, &p.data),
            // 读不懂的也留着，画的时候会说明。
            "bmp" => escher::bitmap(&p.data).unwrap_or(p.data),
            "pict" => escher::pict(p.data),
            _ => p.data,
        };
        let ext = if p.kind.is_empty() { "png" } else { p.kind };
        if self.state().to == To::Value {
            // 图形的填充或内容。
            self.blips.push((ext.to_owned(), data));
            self.value = self.blips.len().to_string();
            return;
        }
        let part = self.stories[self.stories.len() - 1].part.clone();
        let id = self.store(&part, ext, data);
        let cut = |k: &str, of: f64| (get(k) / of.max(1.0)).clamp(-3.0, 0.98);
        let (l, r, t, b) = (
            cut("piccropl", w),
            cut("piccropr", w),
            cut("piccropt", h),
            cut("piccropb", h),
        );
        let scale = |k: &str| if get(k) > 0.0 { get(k) / 100.0 } else { 1.0 };
        let cx = w * (1.0 - l - r).max(0.01) * scale("picscalex") * 635.0;
        let cy = h * (1.0 - t - b).max(0.01) * scale("picscaley") * 635.0;
        if cx < 1.0 || cy < 1.0 {
            return;
        }
        let pct = |v: f64| (v * 1e5).round();
        self.mark(&format!(
            "<drawing><inline><extent cx=\"{cx:.0}\" cy=\"{cy:.0}\"/><docPr id=\"1\" name=\"\"/><graphic><graphicData><pic><blipFill><blip r:embed=\"{id}\"/><srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/><stretch><fillRect/></stretch></blipFill><spPr><xfrm><off x=\"0\" y=\"0\"/><ext cx=\"{cx:.0}\" cy=\"{cy:.0}\"/></xfrm><prstGeom prst=\"rect\"><avLst/></prstGeom></spPr></pic></graphicData></graphic></inline></drawing>",
            pct(l), pct(t), pct(r), pct(b)
        ));
    }

    fn store(&mut self, part: &str, ext: &str, data: Vec<u8>) -> String {
        self.count += 1;
        let path = format!("word/media/image{}.{ext}", self.count);
        self.parts.put(&path, data);
        self.parts.link(part, "image", &path)
    }

    fn shape_word(&mut self, w: &str, v: i32) {
        let Some(s) = self.shapes.last_mut() else {
            return;
        };
        let mut set = |shift: u32, mask: u32, v: u32| {
            s.flags = s.flags & !(mask << shift) | (v & mask) << shift
        };
        match w {
            "shpleft" => s.rect[0] = v,
            "shptop" => s.rect[1] = v,
            "shpright" => s.rect[2] = v,
            "shpbottom" => s.rect[3] = v,
            "shpbxmargin" => set(1, 3, 0),
            "shpbxpage" => set(1, 3, 1),
            "shpbxcolumn" => set(1, 3, 2),
            "shpbymargin" => set(3, 3, 0),
            "shpbypage" => set(3, 3, 1),
            "shpbypara" => set(3, 3, 2),
            "shpwr" => set(5, 15, v as u32),
            "shpwrk" => set(9, 3, v as u32),
            "shpfblwtxt" => set(14, 1, v as u32),
            _ => {}
        }
    }

    fn shape(&mut self) {
        let Some(mut raw) = self.shapes.pop() else {
            return;
        };
        if let Some(up) = self.shapes.last_mut().filter(|u| u.group) {
            if raw.child == [0; 4] {
                raw.child = raw.rect;
            }
            up.kids.push(raw);
            return;
        }
        // 整个文件的底色。
        if self.backing {
            let color = raw.props.get(&385).map_or(0xFF_FF_FF, |v| v.0);
            let [r, g, b, _] = color.to_le_bytes();
            self.paint = Some([r, g, b]);
            return;
        }
        self.place(&raw);
    }

    fn place(&mut self, raw: &Raw) {
        let s = raw.build();
        let [l, t, r, b] = raw.rect.map(|v| f64::from(v) * 635.0);
        let (w, h) = ((r - l).abs(), (b - t).abs());
        let mut out = String::new();
        escher::draw(&s, [0.0, 0.0, w, h], self, &mut out);
        if !out.is_empty() {
            let x = anchored(&s, [l, t, r, b], raw.flags, &out);
            self.mark(&x);
        }
    }

    fn finish(mut self) -> Package {
        let last = self.section();
        let (body, _) = {
            while self.stories.len() > 1 {
                self.stories.pop();
            }
            self.stack.truncate(1);
            self.stack[0].0.to = To::Body;
            self.done()
        };
        let lists = format!("{}{}", self.lists, self.old_lists());
        self.parts.put(
            "word/numbering.xml",
            format!("<numbering {NS}>{lists}</numbering>"),
        );
        self.parts.link(DOC, "numbering", "word/numbering.xml");
        let paint = self
            .paint
            .map(hex)
            .filter(|_| self.doc_flags.contains(&"viewbksp"));
        let paint = paint.map_or_else(String::new, |c| format!("<background color=\"{c}\"/>"));
        self.parts.put(
            DOC,
            format!("<document {NS}>{paint}<body>{body}{last}</body></document>"),
        );
        for (name, text) in ["footnote", "endnote"]
            .into_iter()
            .zip(std::mem::take(&mut self.notes))
        {
            if !text.is_empty() {
                let path = format!("word/{name}s.xml");
                self.parts
                    .put(&path, format!("<{name}s {NS}>{text}</{name}s>"));
                self.parts.link(DOC, &format!("{name}s"), &path);
            }
        }
        if !self.remarks.is_empty() {
            let all: String = self.remarks.iter().map(|r| &*r.1).collect();
            let path = "word/comments.xml";
            self.parts
                .put(path, format!("<comments {NS}>{all}</comments>"));
            self.parts.link(DOC, "comments", path);
        }
        let mut styles = String::new();
        for (n, (name, _)) in &self.styles {
            let name = escape(name.trim().trim_end_matches(';'));
            let base = if *n == 0 { " default=\"1\"" } else { "" };
            styles.push_str(&format!(
                "<style type=\"paragraph\" styleId=\"s{n}\"{base}><name val=\"{name}\"/></style>"
            ));
        }
        self.parts
            .put("word/styles.xml", format!("<styles {NS}>{styles}</styles>"));
        self.parts.link(DOC, "styles", "word/styles.xml");
        let has = |k: &str| self.doc_flags.contains(&k);
        let mut set = format!(
            "<defaultTabStop val=\"{}\"/>",
            self.paper
                .get("deftab")
                .copied()
                .filter(|v| *v > 0)
                .unwrap_or(720)
        );
        if has("facingp") {
            set.push_str("<evenAndOddHeaders/>");
        }
        if has("margmirror") {
            set.push_str("<mirrorMargins/>");
        }
        if has("viewbksp") {
            set.push_str("<displayBackgroundShape/>");
        }
        for (r, tag) in self.rules.iter().zip(["footnotePr", "endnotePr"]) {
            set.push_str(&r.xml(tag));
        }
        if !has("htmautsp") {
            set.push_str("<compat><doNotUseHTMLParagraphAutoSpacing/></compat>");
        }
        self.parts.put(
            "word/settings.xml",
            format!("<settings {NS}>{set}</settings>"),
        );
        self.parts.link(DOC, "settings", "word/settings.xml");
        self.parts.finish()
    }
}

/// 老式编号的列表，排在普通的后面。
const PN: i32 = 100_000;
const LIST: &str = "<numPr>";

fn unlisted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find(LIST) {
        out.push_str(&rest[..at]);
        rest = rest[at..]
            .find("</numPr>")
            .map_or("", |z| &rest[at + z + 8..]);
    }
    out.push_str(rest);
    out
}

impl Rtf {
    fn old_lists(&self) -> String {
        let one = |(i, p): (usize, &Pn)| {
            let id = PN + i as i32 + 1;
            let kind = if p.kind.is_empty() { "decimal" } else { p.kind };
            let (a, z) = (escape(&p.before), escape(&p.after));
            let text = match kind {
                "bullet" if a.is_empty() && z.is_empty() => "•".to_owned(),
                "bullet" => format!("{a}{z}"),
                _ => format!("{a}%1{z}"),
            };
            format!(
                "<abstractNum abstractNumId=\"{id}\"><lvl ilvl=\"0\"><start val=\"{}\"/><numFmt val=\"{kind}\"/><lvlText val=\"{text}\"/></lvl></abstractNum><num numId=\"{id}\"><abstractNumId val=\"{id}\"/></num>",
                p.start
            )
        };
        self.pns.iter().enumerate().map(one).collect()
    }
}

/// 列表的定义：`\\listtable` 和 `\\listoverridetable`，换成 Word 新格式的写法。
fn lists(b: &[u8]) -> String {
    let find = |what: &[u8]| b.windows(what.len()).position(|w| w == what);
    let mut out = String::new();
    let Some(from) = find(b"\\listtable") else {
        return out;
    };
    let mut p = Tokens { b, at: from + 10 };
    let mut deep = 0;
    // 现在这个列表：编号、级别的内容。
    let (mut id, mut levels, mut level) = (0, String::new(), 0);
    let mut l = Lvl::default();
    let mut text: Option<i32> = None;
    while let Some(t) = p.next() {
        match t {
            Token::Open => deep += 1,
            Token::Close => {
                deep -= 1;
                if deep < 0 {
                    break;
                }
                if text == Some(deep + 1) {
                    text = None;
                } else if deep == 1 && l.open {
                    levels.push_str(&std::mem::take(&mut l).xml(level));
                    level += 1;
                } else if deep == 0 {
                    out.push_str(&format!(
                        "<abstractNum abstractNumId=\"{id}\">{levels}</abstractNum>"
                    ));
                    levels.clear();
                    level = 0;
                }
            }
            Token::Word(w, n) => match w {
                "listid" => id = n,
                "listlevel" => {
                    l = Lvl {
                        open: true,
                        start: 1,
                        ..Lvl::default()
                    }
                }
                "leveltext" => text = Some(deep),
                "levelnfc" | "levelnfcn" => l.kind = n,
                "leveljc" | "leveljcn" => l.align = n,
                "levelfollow" => l.after = n,
                "levelstartat" => l.start = n,
                "fi" => l.first = n,
                "li" | "lin" => l.left = n,
                "u" if text.is_some() => {
                    l.text.extend(char::from_u32(n as u32 & 0xFFFF));
                    // 后面跟着一个替代的字。
                    p.skip();
                }
                _ => {}
            },
            Token::Byte(c) if text.is_some() => l.byte(c),
            Token::Byte(_) => {}
        }
    }
    let Some(from) = find(b"\\listoverridetable") else {
        return out;
    };
    let mut p = Tokens { b, at: from + 18 };
    let (mut deep, mut id) = (0, 0);
    while let Some(t) = p.next() {
        match t {
            Token::Open => deep += 1,
            Token::Close => {
                deep -= 1;
                if deep < 0 {
                    break;
                }
            }
            Token::Word("listid", n) => id = n,
            Token::Word("ls", n) => out.push_str(&format!(
                "<num numId=\"{n}\"><abstractNumId val=\"{id}\"/></num>"
            )),
            _ => {}
        }
    }
    out
}

enum Token<'a> {
    Open,
    Close,
    Word(&'a str, i32),
    Byte(u8),
}

struct Tokens<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Tokens<'a> {
    fn skip(&mut self) {
        let from = self.at;
        if !matches!(self.next(), Some(Token::Byte(_))) {
            self.at = from;
        }
    }

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let c = *self.b.get(self.at)?;
            self.at += 1;
            return Some(match c {
                b'{' => Token::Open,
                b'}' => Token::Close,
                b'\r' | b'\n' => continue,
                b'\\' => {
                    let rest = &self.b[self.at..];
                    let n = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
                    if n == 0 {
                        self.at += 1;
                        if rest.first() == Some(&b'\'') {
                            let h = std::str::from_utf8(rest.get(1..3)?).ok();
                            self.at += 2;
                            Token::Byte(h.and_then(|h| u8::from_str_radix(h, 16).ok())?)
                        } else if rest.first() == Some(&b'*') {
                            continue;
                        } else {
                            Token::Byte(*rest.first()?)
                        }
                    } else {
                        let digits = &rest[n..];
                        let d = digits
                            .iter()
                            .enumerate()
                            .take_while(|(i, c)| c.is_ascii_digit() || *i == 0 && **c == b'-')
                            .count();
                        self.at += n + d + usize::from(digits.get(d) == Some(&b' '));
                        let v = std::str::from_utf8(&digits[..d]).ok()?;
                        Token::Word(
                            std::str::from_utf8(&rest[..n]).ok()?,
                            v.parse().unwrap_or(0),
                        )
                    }
                }
                c => Token::Byte(c),
            });
        }
    }
}

/// 列表的一级。
#[derive(Default)]
struct Lvl {
    open: bool,
    kind: i32,
    align: i32,
    after: i32,
    start: i32,
    first: i32,
    left: i32,
    /// 头一个是长度；0 到 8 是第几级的数。
    text: String,
}

impl Lvl {
    fn byte(&mut self, c: u8) {
        self.text.push(char::from(c));
    }

    fn xml(&self, n: i32) -> String {
        let mut words = String::new();
        let len = self.text.chars().next().map_or(0, |c| c as usize);
        for c in self.text.chars().skip(1).take(len) {
            match c {
                '\0'..='\u{8}' => words.push_str(&format!("%{}", c as u32 + 1)),
                // Symbol 字体的圆点。
                '\u{f0b7}' | '\u{b7}' if self.kind == 23 => words.push('•'),
                c => words.push(c),
            }
        }
        let (tag, first) = if self.first < 0 {
            ("hanging", -self.first)
        } else {
            ("firstLine", self.first)
        };
        format!(
            "<lvl ilvl=\"{n}\"><start val=\"{}\"/><numFmt val=\"{}\"/><lvlText val=\"{}\"/><lvlJc val=\"{}\"/><suff val=\"{}\"/><pPr><ind left=\"{}\" {tag}=\"{first}\"/></pPr></lvl>",
            self.start,
            super::doc::count_name(self.kind.clamp(0, 255) as u8),
            escape(&words),
            ["left", "center", "right"][self.align.clamp(0, 2) as usize],
            ["tab", "space", "nothing"][self.after.clamp(0, 2) as usize],
            self.left
        )
    }
}

/// 图形属性的名字和编号；后一列是开关在那组里的第几位。
const PROPS: [(&str, u16, Option<u32>); 92] = [
    ("rotation", 4, None),
    ("dxTextLeft", 129, None),
    ("dyTextTop", 130, None),
    ("dxTextRight", 131, None),
    ("dyTextBottom", 132, None),
    ("WrapText", 133, None),
    ("anchorText", 135, None),
    ("txflTextFlow", 136, None),
    ("fFitShapeToText", 191, Some(1)),
    ("gtextUNICODE", 192, None),
    ("gtextSize", 195, None),
    ("gtextFont", 197, None),
    ("gtextFItalic", 255, Some(4)),
    ("gtextFBold", 255, Some(5)),
    ("cropFromTop", 256, None),
    ("cropFromBottom", 257, None),
    ("cropFromLeft", 258, None),
    ("cropFromRight", 259, None),
    ("pib", 260, None),
    ("pictureTransparent", 263, None),
    ("pictureContrast", 264, None),
    ("pictureBrightness", 265, None),
    ("pictureGray", 319, Some(2)),
    ("geoLeft", 320, None),
    ("geoTop", 321, None),
    ("geoRight", 322, None),
    ("geoBottom", 323, None),
    ("shapePath", 324, None),
    ("pVertices", 325, None),
    ("pSegmentInfo", 326, None),
    ("adjustValue", 327, None),
    ("adjust2Value", 328, None),
    ("adjust3Value", 329, None),
    ("adjust4Value", 330, None),
    ("adjust5Value", 331, None),
    ("adjust6Value", 332, None),
    ("adjust7Value", 333, None),
    ("adjust8Value", 334, None),
    ("fillType", 384, None),
    ("fillColor", 385, None),
    ("fillOpacity", 386, None),
    ("fillBackColor", 387, None),
    ("fillBackOpacity", 388, None),
    ("fillBlip", 390, None),
    ("fillAngle", 395, None),
    ("fillFocus", 396, None),
    ("fillToLeft", 397, None),
    ("fillToTop", 398, None),
    ("fillToRight", 399, None),
    ("fillToBottom", 400, None),
    ("fillShadeColors", 407, None),
    ("fFilled", 447, Some(4)),
    ("lineColor", 448, None),
    ("lineOpacity", 449, None),
    ("lineWidth", 459, None),
    ("lineStyle", 461, None),
    ("lineDashing", 462, None),
    ("lineStartArrowhead", 464, None),
    ("lineEndArrowhead", 465, None),
    ("lineStartArrowWidth", 466, None),
    ("lineStartArrowLength", 467, None),
    ("lineEndArrowWidth", 468, None),
    ("lineEndArrowLength", 469, None),
    ("lineJoinStyle", 470, None),
    ("fLine", 511, Some(3)),
    ("shadowType", 512, None),
    ("shadowColor", 513, None),
    ("shadowOpacity", 516, None),
    ("shadowOffsetX", 517, None),
    ("shadowOffsetY", 518, None),
    ("fShadow", 575, Some(1)),
    ("c3DExtrudeForward", 644, None),
    ("c3DExtrudeBackward", 645, None),
    ("c3DExtrusionColor", 647, None),
    ("fc3DUseExtrusionColor", 703, Some(1)),
    ("f3D", 703, Some(3)),
    ("c3DYRotationAngle", 704, None),
    ("c3DXRotationAngle", 705, None),
    ("c3DXViewpoint", 715, None),
    ("c3DYViewpoint", 716, None),
    ("c3DZViewpoint", 717, None),
    ("c3DOriginX", 718, None),
    ("c3DOriginY", 719, None),
    ("c3DSkewAngle", 720, None),
    ("c3DSkewAmount", 721, None),
    ("fc3DParallel", 767, Some(2)),
    ("posh", 911, None),
    ("posrelh", 912, None),
    ("posv", 913, None),
    ("posrelv", 914, None),
    ("fHidden", 959, Some(1)),
    ("fBehindDocument", 959, Some(5)),
];

impl Raw {
    fn set(&mut self, name: &str, v: &str) {
        let n = number(v);
        let side = |s: &str| {
            ["Left", "Top", "Right", "Bottom"]
                .iter()
                .position(|k| s.strip_suffix(k).is_some())
        };
        match name {
            "shapeType" => self.kind = n as u16,
            "fFlipH" => self.flip |= u32::from(n != 0) * 0x40,
            "fFlipV" => self.flip |= u32::from(n != 0) * 0x80,
            "groupLeft" | "groupTop" | "groupRight" | "groupBottom" => {
                self.frame[side(name).unwrap_or(0)] = n as i32
            }
            "relLeft" | "relTop" | "relRight" | "relBottom" => {
                self.child[side(name).unwrap_or(0)] = n as i32
            }
            // 组里的转角和单独的写法不一样。
            "relRotation" => drop(self.props.insert(4, (n as u32, Vec::new()))),
            _ => {
                let Some((_, id, bit)) = PROPS.iter().find(|p| p.0 == name) else {
                    return;
                };
                if let Some(b) = bit {
                    let e = self.props.entry(*id).or_default();
                    e.0 = e.0 & !(1 << b) | 1 << (b + 16) | u32::from(n != 0) << b;
                    return;
                }
                let data = match name {
                    "gtextUNICODE" | "gtextFont" => v
                        .encode_utf16()
                        .chain([0])
                        .flat_map(u16::to_le_bytes)
                        .collect(),
                    "pVertices" | "pSegmentInfo" | "fillShadeColors" => array(v),
                    _ => Vec::new(),
                };
                self.props.insert(
                    *id,
                    (
                        if data.is_empty() {
                            n as u32
                        } else {
                            data.len() as u32
                        },
                        data,
                    ),
                );
            }
        }
    }

    fn build(&self) -> Shape<'_> {
        let mut props = Props::default();
        for (id, (v, d)) in &self.props {
            props.put(*id, *v, d);
        }
        Shape {
            kind: self.kind,
            flags: self.flip,
            props,
            child: Some(self.child),
            nth: (0, self.words),
            group: self
                .group
                .then(|| Box::new((self.frame, self.kids.iter().map(Raw::build).collect()))),
            ..Shape::default()
        }
    }
}

/// `8;3;(0,0);(10,20);…`：每个多大、几个、内容，换成二进制的写法。
fn array(v: &str) -> Vec<u8> {
    let nums: Vec<i64> = v
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter(|s| !s.is_empty())
        .map(number)
        .collect();
    let [size, count, rest @ ..] = nums.as_slice() else {
        return Vec::new();
    };
    let (count, short) = ((*count).clamp(0, 65535) as u16, *size == 2);
    let mut out = Vec::new();
    for h in [count, count, if short { 2 } else { 8 }] {
        out.extend(h.to_le_bytes());
    }
    for n in rest {
        if short {
            out.extend((*n as u16).to_le_bytes());
        } else {
            out.extend((*n as i32).to_le_bytes());
        }
    }
    out
}

impl Host for Rtf {
    fn color(&self, _: u32) -> [u8; 3] {
        [0; 3]
    }
    fn picture(&mut self, index: u32) -> Option<String> {
        let (ext, data) = self.blips.get(index.checked_sub(1)? as usize)?.clone();
        let part = self.stories[self.stories.len() - 1].part.clone();
        Some(self.store(&part, &ext, data))
    }
    fn text(&mut self, s: &Shape<'_>) -> Option<String> {
        self.words.get(s.nth.1).filter(|t| !t.is_empty()).cloned()
    }
    fn word(&self) -> bool {
        true
    }
}

/// 样式没写大纲级别时，从名字认：`heading 1`、`标题 1`、`見出し 1`。
fn heading(name: &str) -> Option<i32> {
    let name = name.trim_end_matches(';').trim().to_lowercase();
    let n = ["heading", "标题", "標題", "見出し"]
        .iter()
        .find_map(|h| name.strip_prefix(h))?;
    n.trim()
        .parse::<i32>()
        .ok()
        .filter(|n| (1..=9).contains(n))
        .map(|n| n - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(s: &str) -> String {
        let p = convert(s.as_bytes()).unwrap();
        String::from_utf8(p.read(DOC).unwrap()).unwrap()
    }

    #[test]
    fn chinese_text_both_ways() {
        let b = body(
            r"{\rtf1\ansi\ansicpg936\deff0{\fonttbl{\f0\fnil\fcharset134 \'cb\'ce\'cc\'e5;}}\pard\f0\fs21\'c4\'e3\u22909?!{\uc2\u21834\'b0\'a1}\par}",
        );
        assert!(b.contains(">你好!啊</t>"), "{b}");
        assert!(b.contains("eastAsia=\"宋体\""), "{b}");
    }

    #[test]
    fn rows_and_nested_rows() {
        let b = body(
            r"{\rtf1\trowd\cellx1000\cellx2000\pard\intbl a\cell\pard\intbl\itap2 x\nestcell{\*\nesttableprops\trowd\cellx500\nestrow}\pard\intbl b\cell\row\pard after\par}",
        );
        assert_eq!(b.matches("<tbl>").count(), 2);
        assert_eq!(b.matches("<tr>").count(), 2);
        assert!(b.find(">after<").unwrap() > b.rfind("</tbl>").unwrap());
    }

    #[test]
    fn fields_and_skipped_groups() {
        let b = body(
            r#"{\rtf1{\*\unknown gone}{\field{\*\fldinst{HYPERLINK "http://a.b"}}{\fldrslt{link}}}\par}"#,
        );
        assert!(!b.contains("gone"));
        assert!(b.contains("HYPERLINK") && b.contains(">link</t>"));
    }

    #[test]
    fn unreadable_pictures_keep_their_place() {
        let b = body(r"{\rtf1{\pict\dibitmap0\picw10\pich10\picwgoal900\pichgoal900 0102}\par}");
        assert!(b.contains("<blip r:embed="), "{b}");
        let b = body(r"{\rtf1{\pict\macpict\picw10\pich10\picwgoal900\pichgoal900 0102}\par}");
        assert!(b.contains("<blip r:embed="), "{b}");
        let b = body(r"{\rtf1{\pict\pngblip\picw10\pich10}\par}");
        assert!(!b.contains("<blip"), "{b}");
    }

    #[test]
    fn arrays() {
        assert_eq!(
            array("8;1;(3,-1)"),
            [1, 0, 1, 0, 8, 0, 3, 0, 0, 0, 255, 255, 255, 255]
        );
        assert_eq!(array("2;2;16384;1")[4..], [2, 0, 0, 0x40, 1, 0]);
    }
}
