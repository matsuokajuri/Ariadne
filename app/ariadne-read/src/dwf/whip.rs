//! WHIP!：DWF 里的二维图形流。一个个操作依次读下去，有三种写法：一个字节的、括号里写明名字的、
//! 花括号里写明长度的。二进制写法的坐标都是相对上一个点的。
//!
//! 只认得意思的操作，不认得的括号和花括号能跳过去；不认得的单字节操作没法知道多长，只好停下。

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use specular_drawpage::kurbo::{Arc as Bow, BezPath, Point, Rect, Shape, Vec2};

use super::squeeze;

/// 图形、一条线的点、套着的层数，最多多少。
const MOST: usize = 8_000_000;
const DEEPEST: usize = 32;
/// 解开压缩以后最多多大。
const LARGEST: usize = 1 << 30;

/// 为什么读不下去。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// 到了末尾，图形还没有写完。
    Cut,
    /// 遇到不认得的操作。
    Unknown,
    /// 压缩的部分要用一份约定好的词典才解得开。
    Dictionary,
    /// 内容加了密。
    Locked,
    /// 比 0.35 还早的试用版本，字体和文字是另一种写法。
    Early,
}

type Step<T = ()> = Result<T, Stop>;

/// 一条流里画的东西，坐标照流里写的。
#[derive(Default)]
pub struct Drawing {
    pub marks: Vec<Mark>,
    /// 图层的编号和名字，第一个是没有说明图层的。
    pub layers: Vec<(i64, String)>,
    pub plot: Option<Plot>,
    pub background: Option<[u8; 4]>,
    /// 画的是哪一块。
    pub view: Option<Rect>,
    pub links: Vec<(Rc<str>, Rect)>,
    /// 没显示出来的图片。
    pub pictures: usize,
    /// 太多了，后面的没有画。
    pub full: bool,
    /// 没读完的原因。
    pub stop: Option<Stop>,
}

/// 流里自己说的纸张。
#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    pub show: bool,
    pub turned: i64,
    pub inches: bool,
    pub size: (f64, f64),
    /// 三行三列，从图形到纸。
    pub to: [f64; 9],
}

pub struct Mark {
    /// 第几个图层。
    pub layer: usize,
    /// `None`：用的时候是什么颜色就是什么颜色，只在标记的定义里有。
    pub color: Option<[u8; 4]>,
    pub what: What,
}

pub enum What {
    Line {
        path: BezPath,
        /// 多粗；0 是最细的线。
        weight: f64,
        look: Rc<Look>,
    },
    Area {
        path: BezPath,
        even_odd: bool,
        hatch: Hatch,
        repeat: f64,
    },
    Text(Box<Words>),
    /// 图片，铺满一块。
    Picture(Arc<Bitmap>, Rect),
}

/// 线的样子。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// 一段段的长短，画的和空的轮流；空的是连续的线。
    pub dashes: Vec<f64>,
    /// 大于 0：一个循环有多长；0：由看的人定；小于 0：一个循环几个像素。
    pub scale: f64,
    pub cap: Cap,
    pub join: Join,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cap {
    #[default]
    Butt,
    Square,
    Round,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    Miter,
    Bevel,
    Round,
}

/// 填什么花样。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hatch {
    #[default]
    Solid,
    Half,
    Quarter,
    /// 一组或两组平行线，与水平方向的夹角。
    Lines(i32, Option<i32>),
}

/// 一行文字。
#[derive(Clone, Debug)]
pub struct Words {
    pub at: Point,
    pub text: String,
    pub font: Rc<Font>,
    /// 说明了占多大一块的：宽和高。
    pub bounds: Option<(f64, f64)>,
    /// 第几个字有上划线、下划线。
    pub over: Vec<usize>,
    pub under: Vec<usize>,
    /// 横的 0 左、1 中、2 右；竖的 0 最低处、1 基线、2 中间、3 大写字母顶、4 最高处。
    pub align: (u8, u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub name: String,
    /// Windows 的字符集编号。
    charset: u8,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub height: f64,
    /// 三个角度，单位是度。
    pub turned: f64,
    pub oblique: f64,
    pub width: f64,
    pub spacing: f64,
}

impl Default for Font {
    fn default() -> Font {
        Font {
            name: "Arial".into(),
            charset: 0,
            bold: false,
            italic: false,
            underline: false,
            height: 1000.0,
            turned: 0.0,
            oblique: 0.0,
            width: 1.0,
            spacing: 1.0,
        }
    }
}

/// 流里带着的图片。
pub enum Bitmap {
    /// 一个完整的图片文件。
    File(Vec<u8>),
    Rgba(u32, u32, Vec<u8>),
}

#[derive(Clone)]
struct State {
    color: [u8; 4],
    /// 标记的定义里自己换过颜色没有。
    own: bool,
    fill: bool,
    hidden: bool,
    weight: f64,
    layer: usize,
    look: Rc<Look>,
    hatch: Hatch,
    repeat: f64,
    font: Rc<Font>,
    symbol: i64,
    symbol_size: f64,
    align: (u8, u8),
    clip: Option<Rect>,
    url: Option<Rc<str>>,
}

/// 标记的定义：定义时的大小，画的东西。
type Symbol = Rc<(f64, Vec<Mark>)>;

struct Reader {
    b: Vec<u8>,
    i: usize,
    revision: u32,
    /// 上一个点。
    last: (i32, i32),
    now: State,
    map: Vec<[u8; 4]>,
    dashes: HashMap<i64, Vec<f64>>,
    symbols: HashMap<i64, Symbol>,
    numbers: HashMap<i64, usize>,
    depth: usize,
    /// 正在读标记的定义。
    defining: bool,
    out: Drawing,
}

/// 是不是 WHIP! 流，第几版；`(DWF V06…` 后面是压缩包的不算。
pub fn revision(b: &[u8]) -> Option<u32> {
    let h = b.get(..12)?;
    let named = [&b"(DWF V"[..], b"(W2D V"].iter().any(|n| h.starts_with(n));
    let digit = |i: usize| h[i].is_ascii_digit().then(|| u32::from(h[i] - b'0'));
    let ok = named && h[8] == b'.' && h[11] == b')';
    ok.then_some(())?;
    Some((digit(6)? * 10 + digit(7)?) * 100 + digit(9)? * 10 + digit(10)?)
}

/// 读一条流；`None`：不是。
pub fn read(b: &[u8]) -> Option<Drawing> {
    let revision = revision(b)?;
    let plain = State {
        color: [0, 0, 0, 255],
        own: false,
        fill: false,
        hidden: false,
        weight: 0.0,
        layer: 0,
        look: Rc::default(),
        hatch: Hatch::Solid,
        repeat: 0.0,
        font: Rc::default(),
        symbol: 0,
        symbol_size: 0.0,
        align: (0, 1),
        clip: None,
        url: None,
    };
    let mut r = Reader {
        b: b[12..].to_vec(),
        i: 0,
        revision,
        last: (0, 0),
        now: plain,
        map: usual_map(),
        dashes: HashMap::new(),
        symbols: HashMap::new(),
        numbers: HashMap::new(),
        depth: 0,
        defining: false,
        out: Drawing::default(),
    };
    r.out.layers.push((-1, String::new()));
    r.out.stop = r.run(false).err();
    Some(r.out)
}

/// 没有写颜色表时用的一份：和 AutoCAD 的颜色编号差不多，只是暗的几级亮一些。
fn usual_map() -> Vec<[u8; 4]> {
    const FIRST: [[u8; 3]; 10] = [
        [0, 0, 0],
        [255, 0, 0],
        [255, 255, 0],
        [0, 255, 0],
        [0, 255, 255],
        [0, 0, 255],
        [255, 0, 255],
        [0, 0, 0],
        [128, 128, 128],
        [220, 220, 220],
    ];
    const LEVELS: [u32; 5] = [255, 221, 184, 149, 114];
    const GREYS: [u8; 6] = [84, 118, 152, 186, 220, 255];
    let color = |i: u32| -> [u8; 3] {
        if i < 10 {
            return FIRST[i as usize];
        }
        if i > 249 {
            return [GREYS[i as usize - 250]; 3];
        }
        let i = i - 10;
        let v = LEVELS[(i % 10 / 2) as usize];
        let low = if i.is_multiple_of(2) { 0 } else { v / 2 };
        let turn = i / 10 * 15;
        let part = (v - low) * (turn % 60) / 60;
        let (up, down) = ((low + part) as u8, (v - part) as u8);
        let (v, low) = (v as u8, low as u8);
        match turn / 60 {
            0 => [v, up, low],
            1 => [down, v, low],
            2 => [low, v, up],
            3 => [low, down, v],
            4 => [up, low, v],
            _ => [v, low, down],
        }
    };
    (0..256)
        .map(|i| {
            let [r, g, b] = color(i);
            [r, g, b, 255]
        })
        .collect()
}

fn blank(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n')
}

fn degrees(v: f64) -> f64 {
    v * 360.0 / 65536.0
}

/// 括号里写的东西。
#[derive(Clone, Debug, PartialEq)]
enum Node {
    Word(String),
    List(Vec<Node>),
}

impl Node {
    /// 第一个词，小写。
    fn name(&self) -> String {
        match self {
            Node::Word(w) => w.to_lowercase(),
            Node::List(l) => l.first().map_or(String::new(), Node::name),
        }
    }

    /// 里面所有的数，逗号和空格都算隔开。
    fn numbers(&self, out: &mut Vec<f64>) {
        match self {
            Node::Word(w) => out.extend(w.split(',').filter_map(|n| n.trim().parse::<f64>().ok())),
            Node::List(l) => l.iter().for_each(|n| n.numbers(out)),
        }
    }
}

fn numbers(l: &[Node]) -> Vec<f64> {
    let mut out = Vec::new();
    l.iter().for_each(|n| n.numbers(&mut out));
    out.retain(|n| n.is_finite());
    out
}

fn words(l: &[Node]) -> impl Iterator<Item = &str> {
    l.iter().filter_map(|n| match n {
        Node::Word(w) => Some(w.as_str()),
        Node::List(_) => None,
    })
}

fn find<'a>(l: &'a [Node], name: &str) -> Option<&'a [Node]> {
    l.iter().find_map(|n| match n {
        Node::List(k) if n.name() == name => k.get(1..),
        _ => None,
    })
}

impl Reader {
    // --- 一个个数 ---

    fn take<const N: usize>(&mut self) -> Step<[u8; N]> {
        let v = self.b.get(self.i..self.i + N).ok_or(Stop::Cut)?;
        self.i += N;
        Ok(v.try_into().expect("N bytes"))
    }

    fn u8(&mut self) -> Step<u8> {
        Ok(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Step<u16> {
        Ok(u16::from_le_bytes(self.take()?))
    }

    fn i32(&mut self) -> Step<i32> {
        Ok(i32::from_le_bytes(self.take()?))
    }

    /// 一个字节的个数；是 0 的，后面两个字节再加 256。
    fn count(&mut self) -> Step<usize> {
        Ok(match self.u8()? {
            0 => usize::from(self.u16()?) + 256,
            n => usize::from(n),
        })
    }

    /// 从上一个点走多远。
    fn step(&mut self, wide: bool) -> Step<(i32, i32)> {
        if wide {
            return Ok((self.i32()?, self.i32()?));
        }
        let mut half = || Ok(i32::from(i16::from_le_bytes(self.take()?)));
        Ok((half()?, half()?))
    }

    fn walk(&mut self, by: (i32, i32)) -> Point {
        self.last = (
            self.last.0.wrapping_add(by.0),
            self.last.1.wrapping_add(by.1),
        );
        Point::new(f64::from(self.last.0), f64::from(self.last.1))
    }

    fn point(&mut self, wide: bool) -> Step<Point> {
        let by = self.step(wide)?;
        Ok(self.walk(by))
    }

    fn points(&mut self, n: usize, wide: bool) -> Step<Vec<Point>> {
        self.room(n, if wide { 8 } else { 4 })?;
        (0..n).map(|_| self.point(wide)).collect()
    }

    /// 剩下的够不够 `n` 个、每个至少 `each` 个字节。
    fn room(&self, n: usize, each: usize) -> Step {
        let left = self.b.len() - self.i.min(self.b.len());
        (n.saturating_mul(each) <= left)
            .then_some(())
            .ok_or(Stop::Cut)
    }

    fn rgba(&mut self) -> Step<[u8; 4]> {
        let [a, b, c, d] = self.take()?;
        // 0.33 以前红和蓝是反的。
        Ok(if self.revision < 33 {
            [c, b, a, d]
        } else {
            [a, b, c, d]
        })
    }

    fn skip_blank(&mut self) {
        while self.b.get(self.i).is_some_and(|c| blank(*c)) {
            self.i += 1;
        }
    }

    /// 用文字写的一个数，逗号也算隔开。
    fn number(&mut self) -> Step<f64> {
        while (self.b.get(self.i)).is_some_and(|c| blank(*c) || *c == b',') {
            self.i += 1;
        }
        let from = self.i;
        let part = |c: &u8| matches!(c, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E');
        while self.b.get(self.i).is_some_and(part) {
            self.i += 1;
        }
        let word = std::str::from_utf8(&self.b[from..self.i]).unwrap_or("");
        let short = if self.i >= self.b.len() {
            Stop::Cut
        } else {
            Stop::Unknown
        };
        word.parse().map_err(|_| short)
    }

    /// 用文字写的点，不是相对的。
    fn plain_point(&mut self) -> Step<Point> {
        Ok(Point::new(self.number()?, self.number()?))
    }

    fn plain_points(&mut self) -> Step<Vec<Point>> {
        let n = self.number()?.max(0.0) as usize;
        self.room(n, 4)?;
        (0..n).map(|_| self.plain_point()).collect()
    }

    /// 二进制的位置上的一段文字。
    fn string(&mut self) -> Step<String> {
        self.skip_blank();
        if self.b.get(self.i) != Some(&b'{') {
            return self.word().map(|w| w.0);
        }
        self.i += 1;
        let n = usize::try_from(self.i32()?).map_err(|_| Stop::Unknown)?;
        self.room(n, 2)?;
        let units: Vec<u16> = self.b[self.i..self.i + n * 2]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        self.i += n * 2;
        if self.u8()? != b'}' {
            return Err(Stop::Unknown);
        }
        Ok(String::from_utf16_lossy(&units))
    }

    /// 一个词，或者引号里的一段；后面一项是有没有引号。
    fn word(&mut self) -> Step<(String, bool)> {
        let quote = *self.b.get(self.i).ok_or(Stop::Cut)?;
        let mut out = Vec::new();
        if quote != b'\'' && quote != b'"' {
            while let Some(c) = self.b.get(self.i) {
                if blank(*c) || matches!(c, b'(' | b')') {
                    break;
                }
                out.push(*c);
                self.i += 1;
            }
            return Ok((self.text(&out), false));
        }
        self.i += 1;
        loop {
            let c = self.u8()?;
            match c {
                b'\\' if quote == b'\'' => out.push(self.u8()?),
                c if c == quote => break,
                c => out.push(c),
            }
        }
        // 双引号里是十六进制的 UTF-16。
        let hex = quote == b'"' && out.len() % 4 == 0;
        if hex && out.iter().all(u8::is_ascii_hexdigit) {
            let unit = |c: &[u8]| {
                let s = std::str::from_utf8(c).unwrap_or("");
                u16::from_str_radix(s, 16).unwrap_or(0xFFFD)
            };
            let units: Vec<u16> = out.chunks_exact(4).map(unit).collect();
            return Ok((String::from_utf16_lossy(&units), true));
        }
        Ok((self.text(&out), true))
    }

    fn text(&self, b: &[u8]) -> String {
        match std::str::from_utf8(b) {
            Ok(s) => s.to_owned(),
            Err(_) => self
                .now
                .font
                .coding()
                .decode_without_bom_handling(b)
                .0
                .into_owned(),
        }
    }

    /// 括号里余下的，一直到配对的右括号。
    fn nodes(&mut self, depth: usize) -> Step<Vec<Node>> {
        if depth > DEEPEST {
            return Err(Stop::Unknown);
        }
        let mut out = Vec::new();
        loop {
            self.skip_blank();
            match self.b.get(self.i).ok_or(Stop::Cut)? {
                b')' => {
                    self.i += 1;
                    return Ok(out);
                }
                b'(' => {
                    self.i += 1;
                    out.push(Node::List(self.nodes(depth + 1)?));
                }
                _ => out.push(Node::Word(self.word()?.0)),
            }
        }
    }

    // --- 一个个操作 ---

    /// 读到末尾；`inside`：读到配对的右括号。
    fn run(&mut self, inside: bool) -> Step {
        loop {
            if self.out.marks.len() > MOST {
                self.out.full = true;
                return Ok(());
            }
            let Some(&c) = self.b.get(self.i) else {
                // 早先的写法末尾一定有记号。
                let short = inside || self.revision < 600;
                return if short { Err(Stop::Cut) } else { Ok(()) };
            };
            self.i += 1;
            match c {
                b')' if inside => return Ok(()),
                b'(' => {
                    if self.named()? {
                        return Ok(());
                    }
                }
                b'{' => self.block()?,
                c if blank(c) => {}
                c => self.single(c)?,
            }
        }
    }

    fn single(&mut self, c: u8) -> Step {
        match c {
            // 状态。
            0x03 => {
                let c = self.rgba()?;
                self.color(c);
            }
            b'c' => {
                let n = self.u8()?;
                self.color(self.map.get(usize::from(n)).copied().unwrap_or_default());
            }
            b'C' => {
                let n = self.number()? as usize;
                self.color(self.map.get(n).copied().unwrap_or([0, 0, 0, 255]));
            }
            0x06 => self.font()?,
            0x0E => {}
            b'N' => drop(self.i32()?),
            b'n' => drop(self.u16()?),
            0x17 => self.now.weight = f64::from(self.i32()?).max(0.0),
            0xAC => {
                let n = self.count()?;
                self.layer(n as i64, None);
            }
            0xCC => {
                let n = self.count()?;
                self.pattern(n as i64);
            }
            b'F' => self.now.fill = true,
            b'f' => self.now.fill = false,
            b'V' => self.now.hidden = false,
            b'v' => self.now.hidden = true,
            b'G' => self.now.symbol = self.number()? as i64,
            b's' => self.now.symbol_size = f64::from(self.i32()?),
            b'S' => self.now.symbol_size = self.number()?,
            b'O' => self.last = (self.i32()?, self.i32()?),
            // 图形。
            0x0C | b'l' => {
                let p = self.points(2, c == b'l')?;
                self.line(&p);
            }
            b'L' => {
                let p = [self.plain_point()?, self.plain_point()?];
                self.line(&p);
            }
            0x10 | b'p' => {
                let n = self.count()?;
                let p = self.points(n, c == b'p')?;
                self.polygon(&p);
            }
            b'P' => {
                let p = self.plain_points()?;
                self.polygon(&p);
            }
            0x14 | b't' => {
                let n = self.count()?;
                let p = self.points(n, c == b't')?;
                self.strip(&p);
            }
            b'T' => {
                let p = self.plain_points()?;
                self.strip(&p);
            }
            0x0B | b'k' => {
                let all = self.contours(c == b'k')?;
                self.area(rings(&all), true);
            }
            0x07 | b'g' | 0x11 | b'q' => {
                let (wide, n) = (c == b'g' || c == b'q', self.count()?);
                self.room(n, if wide { 12 } else { 8 })?;
                let one = |r: &mut Reader| Ok((r.point(wide)?, r.rgba()?));
                let all: Vec<_> = (0..n).map(|_| one(self)).collect::<Step<_>>()?;
                if c == 0x07 || c == b'g' {
                    for t in all.windows(3) {
                        self.shaded([t[0], t[1], t[2]], 0);
                    }
                } else {
                    all.windows(2).for_each(|w| self.fading(w[0], w[1]));
                }
            }
            0x02 | b'b' => {
                let n = self.count()?;
                let p = self.points(n * 3 + 1, c == b'b')?;
                self.curve(&p);
            }
            b'B' => {
                let n = self.number()?.max(0.0) as usize;
                self.room(n, 12)?;
                let p: Vec<Point> = (0..n * 3 + 1)
                    .map(|_| self.plain_point())
                    .collect::<Step<_>>()?;
                self.curve(&p);
            }
            0x12 => {
                let at = self.point(false)?;
                let r = f64::from(self.u16()?);
                self.ellipse(at, (r, r), (0.0, 65536.0), 0.0);
            }
            b'r' => {
                let at = self.point(true)?;
                let r = f64::from(self.i32()?);
                self.ellipse(at, (r, r), (0.0, 65536.0), 0.0);
            }
            b'R' => {
                let (at, r) = (self.plain_point()?, self.number()?);
                self.ellipse(at, (r, r), (0.0, 65536.0), 0.0);
            }
            0x92 => {
                let at = self.point(true)?;
                let r = f64::from(self.i32()?);
                let turn = (f64::from(self.u16()?), f64::from(self.u16()?));
                self.ellipse(at, (r, r), turn, 0.0);
            }
            b'e' => {
                let at = self.point(true)?;
                let r = (f64::from(self.i32()?), f64::from(self.i32()?));
                let turn = (f64::from(self.u16()?), f64::from(self.u16()?));
                let tilt = f64::from(self.u16()?);
                self.ellipse(at, r, turn, tilt);
            }
            b'E' => {
                let at = self.plain_point()?;
                let r = (self.number()?, self.number()?);
                self.ellipse(at, r, (0.0, 65536.0), 0.0);
            }
            0x8D | b'm' => {
                let n = self.count()?;
                let p = self.points(n, c == b'm')?;
                self.symbols(&p);
            }
            b'M' => {
                let p = self.plain_points()?;
                self.symbols(&p);
            }
            b'x' | 0x18 => self.words(c == 0x18)?,
            _ => return Err(Stop::Unknown),
        }
        Ok(())
    }

    /// 括号里写明名字的；到了末尾的记号返回 `true`。
    fn named(&mut self) -> Step<bool> {
        self.skip_blank();
        let name = self.word()?.0.to_lowercase();
        match name.as_str() {
            "endofdwf" => return Ok(true),
            "macro" => {
                let (n, size) = (self.number()? as i64, self.number()?);
                self.symbol(n, size)?;
                return Ok(false);
            }
            "viewport" => {
                self.window()?;
                return Ok(false);
            }
            _ => {}
        }
        let l = self.nodes(0)?;
        let n = numbers(&l);
        let first = n.first().copied();
        match name.as_str() {
            "encryption" => {
                if words(&l).any(|w| !w.eq_ignore_ascii_case("none")) {
                    return Err(Stop::Locked);
                }
            }
            "color" => {
                if let Some(c) = mix(&n) {
                    self.color(c);
                }
            }
            "colormap" => {
                let all = n.get(1..).unwrap_or_default().chunks_exact(4);
                self.palette(all.filter_map(mix).collect());
            }
            "background" => {
                let one = first.filter(|_| n.len() == 1);
                let c = one.and_then(|i| self.map.get(i as usize).copied());
                self.out.background = c.or_else(|| mix(&n)).or(self.out.background);
            }
            "lineweight" => self.now.weight = first.unwrap_or(0.0).max(0.0),
            "linepattern" => match first {
                Some(n) => self.pattern(n as i64),
                None => self.pattern(l.first().map_or(1, |w| pattern_named(&w.name()))),
            },
            "dashpattern" => {
                if let Some((id, v)) = n.split_first() {
                    if v.len() > 1 {
                        self.dashes.insert(*id as i64, v.to_vec());
                    }
                    let v = self.dashes.get(&(*id as i64)).cloned().unwrap_or_default();
                    self.look(|k| k.dashes = v);
                }
            }
            "linestyle" => self.line_style(&l),
            "fillpattern" => {
                self.now.hatch = l.first().map_or(Hatch::Solid, |w| hatch(&w.name()));
                self.now.repeat = first.unwrap_or(0.0);
            }
            "layer" => {
                let name = words(&l).nth(1).map(str::to_owned);
                self.layer(first.unwrap_or(0.0) as i64, name);
            }
            "font" => self.font_named(&l),
            "text" => self.text_named(&l),
            "halign" => {
                let all = ["left", "center", "right"];
                self.now.align.0 = order(&l, &all).unwrap_or(0);
            }
            "valign" => {
                let all = [
                    "descentline",
                    "baseline",
                    "halfline",
                    "capline",
                    "ascentline",
                ];
                self.now.align.1 = order(&l, &all).unwrap_or(1);
            }
            "circle" => {
                if let [x, y, r, turn @ ..] = &n[..] {
                    let turn = <[f64; 2]>::try_from(turn).unwrap_or([0.0, 65536.0]);
                    self.ellipse(Point::new(*x, *y), (*r, *r), turn.into(), 0.0);
                }
            }
            "ellipse" => {
                if let [x, y, a, b, turn @ ..] = &n[..] {
                    let whole = [0.0, 65536.0];
                    let part = turn.get(..2).and_then(|t| t.try_into().ok());
                    let tilt = turn.get(2).copied().unwrap_or(0.0);
                    let turn: [f64; 2] = part.unwrap_or(whole);
                    self.ellipse(Point::new(*x, *y), (*a, *b), turn.into(), tilt);
                }
            }
            "contour" => {
                if let Some(all) = plain_contours(&n) {
                    self.area(rings(&all), true);
                }
            }
            "macroindex" => self.now.symbol = first.unwrap_or(0.0) as i64,
            "macroscale" => self.now.symbol_size = first.unwrap_or(0.0),
            "view" => {
                if let [x, y, a, b] = n[..] {
                    self.out.view = Some(Rect::new(x, y, a, b).abs());
                }
            }
            "plotinfo" => self.out.plot = plot(&l, &n),
            "url" => {
                let link = |w: &str| {
                    // 问号开头的指向同一份里的另一张。
                    w.starts_with('?') || w.contains(['.', ':'])
                };
                let mut all = Vec::new();
                gather(&l, &mut all);
                self.now.url = all.into_iter().find(|w| link(w)).map(Rc::from);
            }
            _ => {}
        }
        Ok(false)
    }

    /// 花括号里写明长度的。
    fn block(&mut self) -> Step {
        let length = self.i32()?;
        let from = self.i;
        let code = self.u16()?;
        if matches!(code, 0x0010 | 0x0011 | 0x0123) {
            let packed = &self.b[self.i..];
            let open = if code == 0x0011 {
                squeeze::zlib(packed, LARGEST)
            } else {
                squeeze::runs(packed, LARGEST)
            };
            let (mut out, used) = open?;
            let rest = self.b.get(self.i + used..).unwrap_or_default();
            // 压缩的一截后面是右花括号，再后面接着读。
            let rest = rest.strip_prefix(b"}").unwrap_or(rest);
            self.depth += 1;
            if self.depth > DEEPEST || out.len() + rest.len() > LARGEST {
                return Err(Stop::Unknown);
            }
            out.extend_from_slice(rest);
            (self.b, self.i) = (out, 0);
            return Ok(());
        }
        let end = usize::try_from(length).ok().and_then(|n| n.checked_sub(1));
        let end = from + end.ok_or(Stop::Unknown)?;
        match self.b.get(end) {
            Some(b'}') if end >= self.i => {}
            Some(_) => return Err(Stop::Unknown),
            None => return Err(Stop::Cut),
        }
        // 里面读坏了的，只影响这一个。
        let kept = self.last;
        if self.inside(code, end).is_err() {
            self.last = kept;
            self.out.pictures += usize::from((2..=13).contains(&code));
        }
        self.i = end + 1;
        Ok(())
    }

    fn inside(&mut self, code: u16, end: usize) -> Step {
        match code {
            0x0001 => {
                let n = match self.u8()? {
                    0 => 256,
                    n => usize::from(n),
                };
                self.room(n, 4)?;
                let all = (0..n).map(|_| self.rgba()).collect::<Step<_>>()?;
                self.palette(all);
            }
            0x0002..=0x0009 | 0x000C | 0x000D => self.picture(code, end)?,
            371 => self.now.align.0 = self.u8()?.min(2),
            373 => self.now.align.1 = Some(self.u8()?).filter(|v| *v < 5).unwrap_or(1),
            _ => {}
        }
        Ok(())
    }

    // --- 状态 ---

    fn color(&mut self, c: [u8; 4]) {
        (self.now.color, self.now.own) = (c, true);
    }

    fn palette(&mut self, mut all: Vec<[u8; 4]>) {
        // 有的程序不写透明度，全是 0。
        if all.iter().all(|c| c[3] == 0) {
            all.iter_mut().for_each(|c| c[3] = 255);
        }
        if !all.is_empty() {
            self.map = all;
        }
    }

    fn look(&mut self, change: impl FnOnce(&mut Look)) {
        change(Rc::make_mut(&mut self.now.look));
    }

    fn pattern(&mut self, id: i64) {
        let own = self.dashes.get(&id).cloned();
        self.look(|l| l.dashes = own.unwrap_or_else(|| pattern(id)));
    }

    fn line_style(&mut self, l: &[Node]) {
        let one = |name: &str| find(l, name);
        let name = |name: &str| one(name).and_then(|v| v.first()).map(Node::name);
        let scale = one("linepatternscale").map(numbers);
        let cap = ["linestartcap", "lineendcap", "dashstartcap", "dashendcap"];
        let cap = cap.iter().find_map(|n| name(n)).map(|n| match n.as_str() {
            "square" => Cap::Square,
            "round" | "diamond" => Cap::Round,
            _ => Cap::Butt,
        });
        let join = name("linejoin").map(|n| match n.as_str() {
            "bevel" => Join::Bevel,
            "round" | "diamond" => Join::Round,
            _ => Join::Miter,
        });
        self.look(|l| {
            l.scale = scale.and_then(|n| n.first().copied()).unwrap_or(l.scale);
            l.cap = cap.unwrap_or(l.cap);
            l.join = join.unwrap_or(l.join);
        });
    }

    fn layer(&mut self, n: i64, name: Option<String>) {
        let i = *self.numbers.entry(n).or_insert_with(|| {
            self.out.layers.push((n, String::new()));
            self.out.layers.len() - 1
        });
        if let Some(name) = name {
            self.out.layers[i].1 = name;
        }
        self.now.layer = i;
    }

    fn font(&mut self) -> Step {
        if self.revision < 35 {
            return Err(Stop::Early);
        }
        let has = self.u16()?;
        let has = |bit: u16| has & bit != 0;
        let mut f = (*self.now.font).clone();
        if has(1) {
            f.name = self.string()?;
        }
        if has(2) {
            f.charset = self.u8()?;
        }
        for _ in [4, 8].into_iter().filter(|b| has(*b)) {
            self.u8()?;
        }
        if has(0x10) {
            let s = self.u8()?;
            (f.bold, f.italic, f.underline) = (s & 1 != 0, s & 2 != 0, s & 4 != 0);
        }
        if has(0x20) {
            f.height = f64::from(self.i32()?).abs();
        }
        if has(0x40) {
            f.turned = degrees(self.u16()?.into());
        }
        if has(0x80) {
            f.width = f64::from(self.u16()?) / 1024.0;
        }
        if has(0x100) {
            f.spacing = f64::from(self.u16()?) / 1024.0;
        }
        if has(0x200) {
            f.oblique = degrees(self.u16()?.into());
        }
        if has(0x400) {
            self.i32()?;
        }
        self.now.font = Rc::new(f);
        Ok(())
    }

    fn font_named(&mut self, l: &[Node]) {
        let mut f = (*self.now.font).clone();
        let n = |name: &str| find(l, name).and_then(|v| numbers(v).first().copied());
        if let Some(name) = find(l, "name").and_then(|v| words(v).next()) {
            f.name = name.to_owned();
        }
        if let Some(s) = find(l, "style") {
            let on = |name: &str| words(s).any(|w| w.eq_ignore_ascii_case(name));
            (f.bold, f.italic, f.underline) = (on("bold"), on("italic"), on("underlined"));
        }
        f.charset = n("charset").map_or(f.charset, |v| v as u8);
        f.height = n("height").map_or(f.height, f64::abs);
        f.turned = n("rotation").map_or(f.turned, degrees);
        f.width = n("widthscale").map_or(f.width, |v| v / 1024.0);
        f.spacing = n("spacing").map_or(f.spacing, |v| v / 1024.0);
        f.oblique = n("oblique").map_or(f.oblique, degrees);
        self.now.font = Rc::new(f);
    }

    /// 视口：以后画的只露出这一块。
    fn window(&mut self) -> Step {
        self.now.clip = None;
        self.skip_blank();
        if matches!(self.b.get(self.i), Some(b'\'' | b'"')) {
            self.word()?;
        }
        loop {
            self.skip_blank();
            let c = self.u8()?;
            let all = match c {
                b')' => return Ok(()),
                0x0B | b'k' => Some(self.contours(c == b'k')?),
                b'(' => {
                    let l = self.nodes(1)?;
                    let named = l.first().is_some_and(|n| n.name() == "contour");
                    named.then(|| plain_contours(&numbers(&l))).flatten()
                }
                _ => return Err(Stop::Unknown),
            };
            if let Some(all) = all {
                self.now.clip = Some(rings(&all).bounding_box()).filter(|r| r.area() > 0.0);
            }
        }
    }

    // --- 图形 ---

    fn mark(&mut self, what: What, bounds: Rect) {
        if self.now.hidden {
            return;
        }
        let color = (!self.defining || self.now.own).then_some(self.now.color);
        if let Some(to) = self.now.url.clone().filter(|_| !self.defining) {
            match self.out.links.last_mut() {
                Some((l, r)) if Rc::ptr_eq(l, &to) => *r = r.union(bounds),
                _ => self.out.links.push((to, bounds)),
            }
        }
        self.out.marks.push(Mark {
            layer: self.now.layer,
            color,
            what,
        });
    }

    fn stroke(&mut self, path: BezPath) {
        let half = self.now.weight / 2.0;
        let bounds = path.bounding_box().inflate(half, half);
        let Some(path) = self.cut(path, bounds, false) else {
            return;
        };
        let what = What::Line {
            path,
            weight: self.now.weight,
            look: Rc::clone(&self.now.look),
        };
        self.mark(what, bounds);
    }

    fn area(&mut self, path: BezPath, even_odd: bool) {
        let bounds = path.bounding_box();
        let Some(path) = self.cut(path, bounds, true) else {
            return;
        };
        let what = What::Area {
            path,
            even_odd,
            hatch: self.now.hatch,
            repeat: self.now.repeat,
        };
        self.mark(what, bounds);
    }

    /// 露在视口外面的去掉；一点不露的返回 `None`。
    fn cut(&self, path: BezPath, bounds: Rect, closed: bool) -> Option<BezPath> {
        let Some(clip) = self.now.clip else {
            return Some(path);
        };
        if clip.contains_rect(bounds) {
            return Some(path);
        }
        let path = super::cut::path(&path, clip, closed);
        (!path.is_empty()).then_some(path)
    }

    fn line(&mut self, p: &[Point]) {
        // 起点和终点在一处的，是一个点。
        if p.iter().all(|q| *q == p[0]) {
            let half = self.now.weight.max(1.0) / 2.0;
            let dot = Rect::from_center_size(p[0], (half * 2.0, half * 2.0));
            return self.area(dot.to_path(0.1), false);
        }
        self.stroke(join(p, false));
    }

    fn polygon(&mut self, p: &[Point]) {
        if p.is_empty() {
            return;
        }
        if self.now.fill {
            self.area(join(p, true), true);
        } else {
            self.line(p);
        }
    }

    /// 一条三角形的带子：合成一块，中间不露缝。
    fn strip(&mut self, p: &[Point]) {
        let mut path = BezPath::new();
        for t in p.windows(3) {
            triangle(&mut path, [t[0], t[1], t[2]]);
        }
        if !path.is_empty() {
            self.area(path, false);
        }
    }

    fn curve(&mut self, p: &[Point]) {
        let mut path = BezPath::new();
        path.move_to(p[0]);
        for c in p[1..].chunks_exact(3) {
            path.curve_to(c[0], c[1], c[2]);
        }
        if self.now.fill {
            path.close_path();
            self.area(path, true);
        } else {
            self.stroke(path);
        }
    }

    fn ellipse(&mut self, at: Point, r: (f64, f64), turn: (f64, f64), tilt: f64) {
        let sweep = if turn.1 <= turn.0 {
            turn.1 + 65536.0 - turn.0
        } else {
            turn.1 - turn.0
        };
        // 老版本把一整圈写成差一点到头。
        let whole = sweep >= 65535.0;
        let sweep = if whole { 65536.0 } else { sweep };
        let radians = |v: f64| degrees(v).to_radians();
        let r = Vec2::new(r.0.abs(), r.1.abs());
        let bow = Bow::new(at, r, radians(turn.0), radians(sweep), radians(tilt));
        let mut path = bow.to_path(r.hypot() * 1e-4);
        if self.now.fill && !whole {
            path.line_to(at);
        }
        if whole || self.now.fill {
            path.close_path();
        }
        if self.now.fill {
            self.area(path, false);
        } else {
            self.stroke(path);
        }
    }

    fn contours(&mut self, wide: bool) -> Step<Vec<Vec<Point>>> {
        let n = self.count()?;
        let counts: Vec<usize> = (0..n).map(|_| self.count()).collect::<Step<_>>()?;
        counts.into_iter().map(|n| self.points(n, wide)).collect()
    }

    /// 三个角颜色不同的三角形：分成小块，每块一种颜色。
    fn shaded(&mut self, t: [(Point, [u8; 4]); 3], depth: u32) {
        let far = |a: [u8; 4], b: [u8; 4]| (0..4).any(|i| a[i].abs_diff(b[i]) > 10);
        let [a, b, c] = t;
        if depth < 5 && (far(a.1, b.1) || far(b.1, c.1) || far(a.1, c.1)) {
            let mid = |a: (Point, [u8; 4]), b: (Point, [u8; 4])| {
                let c = std::array::from_fn(|i| a.1[i].midpoint(b.1[i]));
                (a.0.midpoint(b.0), c)
            };
            let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
            for t in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
                self.shaded(t, depth + 1);
            }
            return;
        }
        let even =
            |i: usize| ((u32::from(a.1[i]) + u32::from(b.1[i]) + u32::from(c.1[i])) / 3) as u8;
        let mut path = BezPath::new();
        triangle(&mut path, [a.0, b.0, c.0]);
        self.colored(std::array::from_fn(even), |r| r.area(path, false));
    }

    fn fading(&mut self, a: (Point, [u8; 4]), b: (Point, [u8; 4])) {
        let far = (0..4).map(|i| a.1[i].abs_diff(b.1[i])).max().unwrap_or(0);
        let n = u32::from(far / 10).max(1);
        for i in 0..n {
            let at = |k: u32| f64::from(k) / f64::from(n);
            let t = (at(i) + at(i + 1)) / 2.0;
            let c = |k: usize| f64::from(a.1[k]) * (1.0 - t) + f64::from(b.1[k]) * t;
            let ends = [a.0.lerp(b.0, at(i)), a.0.lerp(b.0, at(i + 1))];
            self.colored(std::array::from_fn(|k| c(k) as u8), |r| r.line(&ends));
        }
    }

    fn colored(&mut self, c: [u8; 4], draw: impl FnOnce(&mut Reader)) {
        let kept = (self.now.color, self.now.own);
        self.color(c);
        draw(self);
        (self.now.color, self.now.own) = kept;
    }

    // --- 文字 ---

    fn words(&mut self, more: bool) -> Step {
        if self.revision < 35 {
            return Err(Stop::Early);
        }
        let at = self.point(true)?;
        let text = self.string()?;
        let (mut lines, mut bounds) = (<[Vec<usize>; 2]>::default(), None);
        if more {
            for l in &mut lines {
                *l = self.places()?;
            }
            let mut s = [(0, 0); 4];
            for s in &mut s {
                *s = self.step(true)?;
            }
            bounds = self.bounds(s);
            // 6.0 起四个角后面还有一份，眼下都是空的。
            if self.revision >= 600 {
                self.places()?;
            }
        }
        self.write(at, text, bounds, lines);
        Ok(())
    }

    /// 第几个字到第几个字有线：个数和位置都多写了一。
    fn places(&mut self) -> Step<Vec<usize>> {
        let n = self.count()? - 1;
        (0..n).map(|_| Ok(self.count()? - 1)).collect()
    }

    /// 四个角：有的一个接一个地走，有的都从插入点算起；看哪一种围得成平行四边形。
    fn bounds(&mut self, s: [(i32, i32); 4]) -> Option<(f64, f64)> {
        let v = s.map(|s| Vec2::new(f64::from(s.0), f64::from(s.1)));
        let near = |a: Vec2, b: Vec2| (a - b).hypot() <= 2.0 + a.hypot() * 0.01;
        let size = |w: Vec2, h: Vec2| (w.hypot(), h.hypot());
        let found = if near(v[3], -v[1]) {
            for s in s {
                self.walk(s);
            }
            size(v[1], v[2])
        } else if near(v[3] - v[0], v[2] - v[1]) {
            size(v[1] - v[0], v[3] - v[0])
        } else {
            return None;
        };
        (found.0 > 0.0 && found.1 > 0.0).then_some(found)
    }

    fn text_named(&mut self, l: &[Node]) {
        // 位置可能写成一个词，也可能是两个。
        let mut at = Vec::new();
        let mut rest = l.iter();
        while at.len() < 2 {
            match rest.next() {
                Some(n) => n.numbers(&mut at),
                None => return,
            }
        }
        let Some(Node::Word(text)) = rest.next() else {
            return;
        };
        // 先写有几个，再写是哪几个。
        let drawn = |name: &str| -> Vec<usize> {
            let all = find(l, name).map(numbers).unwrap_or_default();
            all.iter().skip(1).map(|n| *n as usize).collect()
        };
        let b = find(l, "bounds").map(numbers).unwrap_or_default();
        let bounds = (b.len() == 8).then(|| {
            let p = |i: usize| Point::new(b[i * 2], b[i * 2 + 1]);
            (p(0).distance(p(1)), p(0).distance(p(3)))
        });
        let bounds = bounds.filter(|b| b.0 > 0.0 && b.1 > 0.0);
        let lines = [drawn("overscore"), drawn("underscore")];
        self.write(Point::new(at[0], at[1]), text.clone(), bounds, lines);
    }

    fn write(
        &mut self,
        at: Point,
        text: String,
        bounds: Option<(f64, f64)>,
        lines: [Vec<usize>; 2],
    ) {
        let font = Rc::clone(&self.now.font);
        if text.trim().is_empty() {
            return;
        }
        let long = font.height * text.chars().count() as f64;
        let size = bounds.unwrap_or((long * 0.6, font.height));
        let turn = specular_drawpage::kurbo::Affine::rotate_about(font.turned.to_radians(), at);
        let block = Rect::from_origin_size(at, size);
        let block = turn.transform_rect_bbox(block);
        if self
            .now
            .clip
            .is_some_and(|c| c.intersect(block).area() <= 0.0)
        {
            return;
        }
        let [over, under] = lines;
        let what = What::Text(Box::new(Words {
            at,
            text,
            bounds,
            over,
            under,
            align: self.now.align,
            font,
        }));
        self.mark(what, block);
    }

    // --- 标记 ---

    fn symbol(&mut self, id: i64, size: f64) -> Step {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err(Stop::Unknown);
        }
        let marks = std::mem::take(&mut self.out.marks);
        let (now, last, defining) = (self.now.clone(), self.last, self.defining);
        (self.now.own, self.now.fill, self.now.clip) = (false, false, None);
        (self.last, self.defining) = ((0, 0), true);
        let read = self.run(true);
        let own = std::mem::replace(&mut self.out.marks, marks);
        (self.now, self.last, self.defining) = (now, last, defining);
        self.depth -= 1;
        read?;
        self.symbols.insert(id, Rc::new((size, own)));
        Ok(())
    }

    fn symbols(&mut self, at: &[Point]) {
        let size = self.now.symbol_size;
        let own = self.symbols.get(&self.now.symbol).cloned();
        for p in at {
            let Some(own) = &own else {
                self.usual_symbol(*p, size.max(1.0) / 2.0);
                continue;
            };
            if self.out.marks.len() + own.1.len() > MOST {
                self.out.full = true;
                return;
            }
            let k = if own.0 > 0.0 { size / own.0 } else { 1.0 };
            for m in &own.1 {
                let what = m.what.moved(*p, k);
                let bounds = Rect::from_center_size(*p, (size, size));
                let (layer, now) = (self.now.layer, self.now.color);
                self.colored(m.color.unwrap_or(now), |r| r.mark(what, bounds));
                if let Some(m) = self.out.marks.last_mut() {
                    m.layer = layer;
                }
            }
        }
    }

    /// 没有定义的几种。
    fn usual_symbol(&mut self, at: Point, r: f64) {
        let corner = |x: f64, y: f64| at + Vec2::new(x * r, y * r);
        let plus = [[(-1.0, 0.0), (1.0, 0.0)], [(0.0, -1.0), (0.0, 1.0)]];
        let cross = [[(-0.7, -0.7), (0.7, 0.7)], [(-0.7, 0.7), (0.7, -0.7)]];
        let lines: Vec<_> = match self.now.symbol {
            1 => plus.to_vec(),
            2 => cross.to_vec(),
            3 => [plus, cross].concat(),
            4 => return self.stroke(circle(at, r)),
            5 => return self.area(circle(at, r), false),
            _ => return self.line(&[at, at]),
        };
        for l in lines {
            self.stroke(join(&l.map(|p| corner(p.0, p.1)), false));
        }
    }

    // --- 图片 ---

    fn picture(&mut self, code: u16, end: usize) -> Step {
        let (w, h) = (u32::from(self.u16()?), u32::from(self.u16()?));
        let (a, b) = (self.point(true)?, self.point(true)?);
        self.i32()?;
        let mapped = matches!(code, 0x0002 | 0x0003 | 0x0005 | 0x0009 | 0x000D);
        let map = if mapped {
            let n = match self.u8()? {
                0 => 256,
                n => usize::from(n),
            };
            self.room(n, 4)?;
            (0..n).map(|_| self.rgba()).collect::<Step<Vec<_>>>()?
        } else {
            self.map.clone()
        };
        let n = usize::try_from(self.i32()?).map_err(|_| Stop::Unknown)?;
        let data = self.b.get(self.i..(self.i + n).min(end));
        let data = data.ok_or(Stop::Cut)?;
        let made = bitmap(code, (w, h), &map, data).ok_or(Stop::Unknown)?;
        let at = Rect::from_points(a, b);
        if self.now.clip.is_none_or(|c| c.intersect(at).area() > 0.0) {
            self.mark(What::Picture(Arc::new(made), at), at);
        }
        Ok(())
    }
}

impl What {
    /// 标记里的一样东西，放到一处。
    fn moved(&self, at: Point, k: f64) -> What {
        use specular_drawpage::kurbo::Affine;
        let to = Affine::translate(at.to_vec2()) * Affine::scale(k);
        match self {
            What::Line { path, weight, look } => What::Line {
                path: to * path.clone(),
                weight: weight * k,
                look: Rc::clone(look),
            },
            What::Area {
                path,
                even_odd,
                hatch,
                repeat,
            } => What::Area {
                path: to * path.clone(),
                even_odd: *even_odd,
                hatch: *hatch,
                repeat: *repeat,
            },
            What::Text(w) => {
                let font = Font {
                    height: w.font.height * k,
                    ..(*w.font).clone()
                };
                What::Text(Box::new(Words {
                    at: to * w.at,
                    font: Rc::new(font),
                    bounds: w.bounds.map(|b| (b.0 * k, b.1 * k)),
                    ..(**w).clone()
                }))
            }
            What::Picture(b, r) => What::Picture(Arc::clone(b), to.transform_rect_bbox(*r)),
        }
    }
}

// --- 小工具 ---

fn mix(n: impl AsRef<[f64]>) -> Option<[u8; 4]> {
    let c = |v: f64| v.clamp(0.0, 255.0) as u8;
    match *n.as_ref() {
        [r, g, b] => Some([c(r), c(g), c(b), 255]),
        [r, g, b, a, ..] => Some([c(r), c(g), c(b), c(a)]),
        _ => None,
    }
}

/// 第一个词排在第几。
fn order(l: &[Node], all: &[&str]) -> Option<u8> {
    let w = l.first()?.name();
    all.iter().position(|n| *n == w).map(|i| i as u8)
}

fn gather<'a>(l: &'a [Node], out: &mut Vec<&'a str>) {
    for n in l {
        match n {
            Node::Word(w) => out.push(w),
            Node::List(l) => gather(l, out),
        }
    }
}

fn join(p: &[Point], close: bool) -> BezPath {
    let mut path = BezPath::new();
    for (i, p) in p.iter().enumerate() {
        if i == 0 {
            path.move_to(*p);
        } else {
            path.line_to(*p);
        }
    }
    if close {
        path.close_path();
    }
    path
}

fn rings(all: &[Vec<Point>]) -> BezPath {
    let mut path = BezPath::new();
    for r in all.iter().filter(|r| r.len() > 2) {
        path.extend(join(r, true));
    }
    path
}

fn circle(at: Point, r: f64) -> BezPath {
    specular_drawpage::kurbo::Circle::new(at, r).to_path(r * 1e-3)
}

/// 三角形都朝一个方向绕，叠在一起也不会抵消。
fn triangle(path: &mut BezPath, [a, b, c]: [Point; 3]) {
    let turn = (b - a).cross(c - a);
    if turn != 0.0 {
        let (b, c) = if turn > 0.0 { (b, c) } else { (c, b) };
        path.extend(join(&[a, b, c], true));
    }
}

/// `(Contour 圈数 每圈几个点 … 各个点)`。
fn plain_contours(n: &[f64]) -> Option<Vec<Vec<Point>>> {
    let (&count, rest) = n.split_first()?;
    let counts = rest.get(..count as usize)?;
    let mut points = rest[count as usize..]
        .chunks_exact(2)
        .map(|p| Point::new(p[0], p[1]));
    let one = |n: &f64| points.by_ref().take(*n as usize).collect();
    Some(counts.iter().map(one).collect())
}

fn plot(l: &[Node], n: &[f64]) -> Option<Plot> {
    // 方向可以不写。
    let (turned, n) = match n.len() {
        15 => (0.0, n),
        16.. => (n[0], &n[1..]),
        _ => return None,
    };
    let has = |name: &str| words(l).any(|w| w.eq_ignore_ascii_case(name));
    let ok = n[0] > 0.0 && n[1] > 0.0;
    ok.then_some(Plot {
        show: has("show"),
        turned: turned as i64,
        inches: has("in"),
        size: (n[0], n[1]),
        to: n[6..15].try_into().ok()?,
    })
}

fn hatch(name: &str) -> Hatch {
    match name {
        "checkerboard" => Hatch::Half,
        "square_dots" => Hatch::Quarter,
        "crosshatch" => Hatch::Lines(0, Some(90)),
        "diamonds" => Hatch::Lines(45, Some(135)),
        "horizontal_bars" => Hatch::Lines(0, None),
        "vertical_bars" => Hatch::Lines(90, None),
        "slant_left" => Hatch::Lines(135, None),
        "slant_right" => Hatch::Lines(45, None),
        _ => Hatch::Solid,
    }
}

const PATTERNS: [&str; 35] = [
    "solid",
    "dashed",
    "dotted",
    "dash_dot",
    "short_dash",
    "medium_dash",
    "long_dash",
    "short_dash_x2",
    "medium_dash_x2",
    "long_dash_x2",
    "medium_long_dash",
    "medium_dash_short_dash_short_dash",
    "long_dash_short_dash",
    "long_dash_dot_dot",
    "long_dash_dot",
    "medium_dash_dot_short_dash_dot",
    "sparse_dot",
    "iso_dash",
    "iso_dash_space",
    "iso_long_dash_dot",
    "iso_long_dash_double_dot",
    "iso_long_dash_triple_dot",
    "iso_dot",
    "iso_long_dash_short_dash",
    "iso_long_dash_double_short_dash",
    "iso_dash_dot",
    "iso_double_dash_dot",
    "iso_dash_double_dot",
    "iso_double_dash_double_dot",
    "iso_dash_triple_dot",
    "iso_double_dash_triple_dot",
    "decorated_tracks",
    "decorated_wide_tracks",
    "decorated_circle_fence",
    "decorated_square_fence",
];

/// 名字换成编号；最早的写法直接画出样子来。
fn pattern_named(name: &str) -> i64 {
    let id = PATTERNS.iter().position(|p| *p == name);
    id.map_or_else(
        || match name {
            "- -" | "--" | "dash" => 2,
            "...." | "dot" => 3,
            "-.-." | "-.-" => 4,
            "center" => 15,
            "phantom" => 14,
            _ => 1,
        },
        |i| i as i64 + 1,
    )
}

/// 约定好的几种线型：画多长、空多长，像素。没有规定数值，照名字的意思取。
fn pattern(id: i64) -> Vec<f64> {
    let v: &[f64] = match id {
        2 => &[18.0, 6.0],
        3 => &[3.0, 3.0],
        4 => &[9.0, 6.0, 3.0, 6.0],
        5 => &[6.0, 6.0],
        6 => &[12.0, 6.0],
        7 => &[24.0, 8.0],
        8 => &[12.0, 12.0],
        9 => &[24.0, 12.0],
        10 => &[48.0, 16.0],
        11 => &[12.0, 6.0, 24.0, 6.0],
        12 => &[12.0, 6.0, 6.0, 6.0, 6.0, 6.0],
        13 => &[24.0, 6.0, 6.0, 6.0],
        14 => &[24.0, 6.0, 2.0, 6.0, 2.0, 6.0],
        15 => &[24.0, 6.0, 2.0, 6.0],
        16 => &[12.0, 6.0, 2.0, 6.0, 6.0, 6.0, 2.0, 6.0],
        17 => &[2.0, 10.0],
        18 => &[24.0, 6.0],
        19 => &[24.0, 36.0],
        20 => &[48.0, 6.0, 1.0, 6.0],
        21 => &[48.0, 6.0, 1.0, 6.0, 1.0, 6.0],
        22 => &[48.0, 6.0, 1.0, 6.0, 1.0, 6.0, 1.0, 6.0],
        23 => &[1.0, 6.0],
        24 => &[48.0, 6.0, 12.0, 6.0],
        25 => &[48.0, 6.0, 12.0, 6.0, 12.0, 6.0],
        26 => &[24.0, 6.0, 1.0, 6.0],
        27 => &[24.0, 6.0, 24.0, 6.0, 1.0, 6.0],
        28 => &[24.0, 6.0, 1.0, 6.0, 1.0, 6.0],
        29 => &[24.0, 6.0, 24.0, 6.0, 1.0, 6.0, 1.0, 6.0],
        30 => &[24.0, 6.0, 1.0, 6.0, 1.0, 6.0, 1.0, 6.0],
        31 => &[24.0, 6.0, 24.0, 6.0, 1.0, 6.0, 1.0, 6.0, 1.0, 6.0],
        _ => &[],
    };
    v.to_vec()
}

fn bitmap(code: u16, (w, h): (u32, u32), map: &[[u8; 4]], data: &[u8]) -> Option<Bitmap> {
    let px = w as usize * h as usize;
    if px == 0 || data.is_empty() {
        return None;
    }
    let pick = |i: usize| map.get(i).copied().unwrap_or([0, 0, 0, 255]);
    let bits = match code {
        0x0002 => 1,
        0x0004 | 0x0005 => 8,
        0x0006 => 24,
        0x0007 => 32,
        0x0008 | 0x000C => return Some(Bitmap::File(data.to_vec())),
        // 传真的编码：包成 TIFF 再解。
        0x0009 | 0x000D => {
            let two = [pick(0), pick(1)];
            let p = crate::pixels::decode_rgba("fax.tif", &fax(w, h, data))?;
            let ink = |p: &[u8]| two[usize::from(p[0] < 128)];
            let data = p.data.chunks_exact(4).flat_map(ink).collect();
            return Some(Bitmap::Rgba(p.w, p.h, data));
        }
        _ => return None,
    };
    let tight = (w as usize * bits).div_ceil(8);
    // 每行凑没凑满四个字节，从总长看得出来。
    let row = (data.len() / h as usize).max(tight);
    let mut out = Vec::with_capacity(px * 4);
    for y in 0..h as usize {
        let line = data.get(y * row..y * row + tight)?;
        for x in 0..w as usize {
            out.extend(match bits {
                1 => pick(usize::from(line[x / 8] >> (7 - x % 8) & 1)),
                8 => pick(usize::from(line[x])),
                24 => [line[x * 3], line[x * 3 + 1], line[x * 3 + 2], 255],
                _ => [
                    line[x * 4],
                    line[x * 4 + 1],
                    line[x * 4 + 2],
                    line[x * 4 + 3],
                ],
            });
        }
    }
    Some(Bitmap::Rgba(w, h, out))
}

/// 只有一条的 TIFF，里面是四类传真编码。
fn fax(w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    const TAGS: usize = 8;
    let at = (8 + 2 + TAGS * 12 + 4) as u32;
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend((TAGS as u16).to_le_bytes());
    let tags: [(u16, u32); TAGS] = [
        (256, w),
        (257, h),
        (258, 1),
        (259, 4),
        (262, 0),
        (273, at),
        (278, h),
        (279, data.len() as u32),
    ];
    for (tag, v) in tags {
        b.extend(tag.to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    b.extend([0; 4]);
    b.extend_from_slice(data);
    b
}

impl Font {
    /// 老的写法里，文字按这种字体的字符集编码。
    fn coding(&self) -> &'static encoding_rs::Encoding {
        match self.charset {
            0x80 => encoding_rs::SHIFT_JIS,
            0x81 | 0x82 => encoding_rs::EUC_KR,
            0x86 => encoding_rs::GBK,
            0x88 => encoding_rs::BIG5,
            0xA1 => encoding_rs::WINDOWS_1253,
            0xA2 => encoding_rs::WINDOWS_1254,
            0xA3 => encoding_rs::WINDOWS_1258,
            0xB1 => encoding_rs::WINDOWS_1255,
            0xB2 => encoding_rs::WINDOWS_1256,
            0xBA => encoding_rs::WINDOWS_1257,
            0xCC => encoding_rs::WINDOWS_1251,
            0xDE => encoding_rs::WINDOWS_874,
            0xEE => encoding_rs::WINDOWS_1250,
            _ => encoding_rs::WINDOWS_1252,
        }
    }
}
