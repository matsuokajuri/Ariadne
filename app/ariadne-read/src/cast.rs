//! 终端录像：asciinema 的 `.cast`（三种写法）和 ttyrec。里面记着什么时候打印了什么，照着
//! 在一块看不见的屏幕上重打一遍，当成动画播放。只显示，不运行里面的任何命令。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use ariadne_lang::{t, tf};
use serde_json::Value;
use specular_core::{CancelToken, Orientation, Raster, Source};
use specular_decode::{
    Alpha, AnimationInfo, DecodeRequest, Format, Frame, Frames, ImageInfo, Rect as Region, Result,
    Session, VideoFacts,
};

use crate::facts::{self, Facts};
use crate::page::{Mark, Sheet, raster, shifted};
use crate::typeset::{Line, Look, is_east, setter};

/// 一格多大。
const CELL: (f32, f32) = (9.0, 18.0);
const EDGE: f32 = 9.0;
/// 挨得比这还近的合成一帧。
const SHORT: f64 = 1.0 / 30.0;
/// 最后一帧停多久。
const LAST: f64 = 2.0;
const WIDEST: usize = 500;
const HIGHEST: usize = 300;
const FRAMES: usize = 1_000_000;

type Ink = [u8; 3];

/// asciinema 平常的颜色：十六色，再加平常的字和底。
const INKS: [Ink; 18] = [
    [0, 0, 0],
    [221, 60, 105],
    [78, 191, 34],
    [221, 175, 60],
    [38, 176, 215],
    [185, 84, 225],
    [84, 225, 185],
    [217, 217, 217],
    [77, 77, 77],
    [221, 60, 105],
    [78, 191, 34],
    [221, 175, 60],
    [38, 176, 215],
    [185, 84, 225],
    [84, 225, 185],
    [255, 255, 255],
    [204, 204, 204],
    [18, 19, 20],
];

/// 一种颜色：表里的第几个，或者写明了的。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Color {
    Named(u8),
    Exact(Ink),
}

const FORE: Color = Color::Named(16);
const BACK: Color = Color::Named(17);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pen {
    fore: Color,
    back: Color,
    bold: bool,
    faint: bool,
    italic: bool,
    under: bool,
    turned: bool,
    hidden: bool,
    struck: bool,
}

const PLAIN: Pen = Pen {
    fore: FORE,
    back: BACK,
    bold: false,
    faint: false,
    italic: false,
    under: false,
    turned: false,
    hidden: false,
    struck: false,
};

/// `'\0'` 是宽的字占着的后半格。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    c: char,
    pen: Pen,
}

const BLANK: Cell = Cell { c: ' ', pen: PLAIN };

#[derive(Clone, Debug, PartialEq)]
enum What {
    Print(String),
    Size(usize, usize),
}

/// 一份录像。
struct Tape {
    size: (usize, usize),
    /// 最大的时候有多大：画面照它定，中途改大小的不会跳。
    most: (usize, usize),
    events: Vec<(f64, What)>,
    /// 每一帧放完哪些事、停多久。
    shots: Vec<(usize, Duration)>,
    inks: [Ink; 18],
    marks: usize,
}

// ───────────── 屏幕 ─────────────

#[derive(Clone)]
struct Screen {
    wide: usize,
    high: usize,
    cells: Vec<Cell>,
    /// 全屏的程序另用一块屏幕，退出时换回来。
    other: Option<(Vec<Cell>, (usize, usize))>,
    x: usize,
    y: usize,
    pen: Pen,
    saved: (usize, usize, Pen),
    /// 只有这几行跟着滚。
    region: (usize, usize),
    cursor: bool,
    wraps: bool,
    /// 用画线的字母表。
    lines: bool,
    /// 一段控制序列断在两次打印中间，留到下一次。
    left: String,
}

/// 画线的字母表：小写字母换成框线。
fn drawn(c: char) -> char {
    const LINES: &str = "◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·";
    match c {
        '`'..='~' => LINES.chars().nth(c as usize - '`' as usize).unwrap_or(c),
        _ => c,
    }
}

impl Screen {
    fn new((wide, high): (usize, usize)) -> Screen {
        Screen {
            wide,
            high,
            cells: vec![BLANK; wide * high],
            other: None,
            x: 0,
            y: 0,
            pen: PLAIN,
            saved: (0, 0, PLAIN),
            region: (0, high),
            cursor: true,
            wraps: true,
            lines: false,
            left: String::new(),
        }
    }

    fn blank(&self) -> Cell {
        Cell {
            c: ' ',
            pen: Pen {
                back: self.pen.back,
                ..PLAIN
            },
        }
    }

    fn resize(&mut self, wide: usize, high: usize) {
        let fit = |old: &[Cell], w: usize| {
            let mut out = vec![BLANK; wide * high];
            for (to, from) in out.chunks_mut(wide).zip(old.chunks(w)) {
                let n = wide.min(w);
                to[..n].copy_from_slice(&from[..n]);
            }
            out
        };
        self.cells = fit(&self.cells, self.wide);
        if let Some((cells, _)) = &mut self.other {
            *cells = fit(cells, self.wide);
        }
        (self.wide, self.high) = (wide, high);
        self.region = (0, high);
        self.x = self.x.min(wide - 1);
        self.y = self.y.min(high - 1);
    }

    /// 从 `top` 行起到滚动的末行，往上挪 `n` 行；负的往下挪。
    fn roll(&mut self, top: usize, n: isize) {
        let (from, to) = (top * self.wide, self.region.1 * self.wide);
        if from >= to {
            return;
        }
        let blank = self.blank();
        let own = &mut self.cells[from..to];
        let k = n.unsigned_abs().saturating_mul(self.wide).min(own.len());
        if n > 0 {
            own.rotate_left(k);
            let at = own.len() - k;
            own[at..].fill(blank);
        } else {
            own.rotate_right(k);
            own[..k].fill(blank);
        }
    }

    fn down(&mut self) {
        if self.y + 1 == self.region.1 {
            self.roll(self.region.0, 1);
        } else {
            self.y = (self.y + 1).min(self.high - 1);
        }
    }

    fn put(&mut self, c: char) {
        let c = if self.lines { drawn(c) } else { c };
        let two = is_wide(c);
        // 组合用的符号没有自己的格子。
        if is_mark(c) {
            return;
        }
        let need = if two { 2 } else { 1 };
        if self.x + need > self.wide {
            if self.wraps {
                self.x = 0;
                self.down();
            } else {
                self.x = self.wide - need.min(self.wide);
            }
        }
        let at = self.y * self.wide + self.x;
        let pen = self.pen;
        self.cells[at] = Cell { c, pen };
        if two && self.x + 1 < self.wide {
            self.cells[at + 1] = Cell { c: '\0', pen };
        }
        self.x += need;
    }

    fn wipe(&mut self, from: usize, to: usize) {
        let blank = self.blank();
        let long = self.cells.len();
        self.cells[from.min(long)..to.min(long).max(from.min(long))].fill(blank);
    }

    fn print(&mut self, s: &str) {
        let own;
        let mut s = s;
        if !self.left.is_empty() {
            own = std::mem::take(&mut self.left) + s;
            s = &own;
        }
        let mut rest = s;
        while let Some(c) = rest.chars().next() {
            let after = &rest[c.len_utf8()..];
            if c == '\u{1b}' || c == '\u{9b}' || c == '\u{9d}' {
                match self.escape(c, after) {
                    Some(r) => rest = r,
                    None => {
                        // 太长的不会是断开的，扔掉。
                        if rest.len() < 1 << 16 {
                            self.left = rest.to_owned();
                        }
                        return;
                    }
                }
                continue;
            }
            rest = after;
            match c {
                '\n' | '\u{b}' | '\u{c}' => self.down(),
                '\r' => self.x = 0,
                '\u{8}' => self.x = self.x.min(self.wide).saturating_sub(1),
                '\t' => self.x = ((self.x / 8 + 1) * 8).min(self.wide - 1),
                '\u{e}' => self.lines = true,
                '\u{f}' => self.lines = false,
                c if c.is_control() => {}
                c => self.put(c),
            }
        }
    }

    /// 一段控制序列；还没写完的返回 `None`。
    fn escape<'a>(&mut self, lead: char, s: &'a str) -> Option<&'a str> {
        let (kind, rest) = match lead {
            '\u{9b}' => ('[', s),
            '\u{9d}' => (']', s),
            _ => {
                let c = s.chars().next()?;
                (c, &s[c.len_utf8()..])
            }
        };
        match kind {
            '[' => {
                let end = rest.find(|c: char| ('\u{40}'..='\u{7e}').contains(&c))?;
                self.command(&rest[..end], rest.as_bytes()[end]);
                Some(&rest[end + 1..])
            }
            // 窗口标题、链接、图形之类，跳过。
            ']' | 'P' | '_' | '^' | 'X' => {
                let bell = rest.find('\u{7}').filter(|_| kind == ']');
                let end = rest.find("\u{1b}\\");
                match (bell, end) {
                    (Some(b), Some(e)) if b > e => Some(&rest[e + 2..]),
                    (Some(b), _) => Some(&rest[b + 1..]),
                    (None, Some(e)) => Some(&rest[e + 2..]),
                    _ => None,
                }
            }
            '(' | ')' | '*' | '+' | '#' | '%' => {
                let c = rest.chars().next()?;
                if kind == '(' {
                    self.lines = c == '0';
                }
                Some(&rest[c.len_utf8()..])
            }
            _ => {
                match kind {
                    '7' => self.saved = (self.x, self.y, self.pen),
                    '8' => self.back(),
                    'D' => self.down(),
                    'E' => {
                        self.x = 0;
                        self.down();
                    }
                    'M' if self.y == self.region.0 => self.roll(self.region.0, -1),
                    'M' => self.y = self.y.saturating_sub(1),
                    'c' => *self = Screen::new((self.wide, self.high)),
                    _ => {}
                }
                Some(rest)
            }
        }
    }

    fn back(&mut self) {
        let (x, y, pen) = self.saved;
        self.x = x.min(self.wide - 1);
        self.y = y.min(self.high - 1);
        self.pen = pen;
    }

    fn command(&mut self, args: &str, last: u8) {
        let own = args.trim_start_matches(['?', '>', '=', '<', '!']);
        let private = own.len() < args.len();
        let all: Vec<Option<usize>> = own
            .split([';', ':'])
            .map(|v| v.trim_end_matches([' ', '$', '"', '\'']).parse().ok())
            .collect();
        let get = |i: usize| all.get(i).copied().flatten();
        let n = get(0).filter(|n| *n > 0).unwrap_or(1).min(10_000);
        let (w, h) = (self.wide, self.high);
        self.x = self.x.min(if matches!(last, b'm' | b'h' | b'l') {
            w
        } else {
            w - 1
        });
        let at = self.y * w + self.x.min(w - 1);
        let line = self.y * w;
        match last {
            b'A' => self.y = self.y.saturating_sub(n),
            b'B' | b'e' => self.y = (self.y + n).min(h - 1),
            b'C' | b'a' => self.x = (self.x + n).min(w - 1),
            b'D' => self.x = self.x.saturating_sub(n),
            b'E' => (self.x, self.y) = (0, (self.y + n).min(h - 1)),
            b'F' => (self.x, self.y) = (0, self.y.saturating_sub(n)),
            b'G' | b'`' => self.x = (n - 1).min(w - 1),
            b'd' => self.y = (n - 1).min(h - 1),
            b'H' | b'f' => {
                self.y = (n - 1).min(h - 1);
                self.x = (get(1).unwrap_or(1).max(1) - 1).min(w - 1);
            }
            b'J' => match get(0).unwrap_or(0) {
                0 => self.wipe(at, w * h),
                1 => self.wipe(0, at + 1),
                _ => self.wipe(0, w * h),
            },
            b'K' => match get(0).unwrap_or(0) {
                0 => self.wipe(at, line + w),
                1 => self.wipe(line, at + 1),
                _ => self.wipe(line, line + w),
            },
            b'X' => self.wipe(at, (at + n).min(line + w)),
            b'P' | b'@' => {
                let blank = self.blank();
                let own = &mut self.cells[at..line + w];
                let k = n.min(own.len());
                if last == b'P' {
                    own.rotate_left(k);
                    let from = own.len() - k;
                    own[from..].fill(blank);
                } else {
                    own.rotate_right(k);
                    own[..k].fill(blank);
                }
            }
            b'L' => self.roll(self.y, -(n as isize)),
            b'M' => self.roll(self.y, n as isize),
            b'S' => self.roll(self.region.0, n as isize),
            b'T' => self.roll(self.region.0, -(n as isize)),
            b'r' if !private => {
                let to = get(1).filter(|v| *v > 0).unwrap_or(h).min(h);
                let from = (n - 1).min(h - 1);
                if from + 1 < to {
                    self.region = (from, to);
                    (self.x, self.y) = (0, 0);
                }
            }
            b's' if !private => self.saved = (self.x, self.y, self.pen),
            b'u' if !private => self.back(),
            b'h' | b'l' if private => {
                for v in all.iter().flatten() {
                    self.mode(*v, last == b'h');
                }
            }
            b'm' if !private => self.pen = paint(self.pen, own),
            _ => {}
        }
    }

    fn mode(&mut self, n: usize, on: bool) {
        match n {
            7 => self.wraps = on,
            25 => self.cursor = on,
            47 | 1047 | 1049 => {
                if on && self.other.is_none() {
                    let fresh = vec![BLANK; self.cells.len()];
                    let old = std::mem::replace(&mut self.cells, fresh);
                    self.other = Some((old, (self.x, self.y)));
                } else if !on && let Some((cells, at)) = self.other.take() {
                    self.cells = cells;
                    (self.x, self.y) = (at.0.min(self.wide - 1), at.1.min(self.high - 1));
                }
            }
            _ => {}
        }
    }

    fn act(&mut self, w: &What) {
        match w {
            What::Print(s) => self.print(s),
            What::Size(w, h) => self.resize(*w, *h),
        }
    }
}

fn indexed(n: u8) -> Color {
    match n {
        0..=15 => Color::Named(n),
        16..=231 => {
            let n = n - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color::Exact([level(n / 36), level(n / 6 % 6), level(n % 6)])
        }
        _ => Color::Exact([8 + (n - 232) * 10; 3]),
    }
}

/// 换笔：`args` 是 `m` 前面的那一串数。
fn paint(mut p: Pen, args: &str) -> Pen {
    let mut it = args.split(';').peekable();
    while let Some(a) = it.next() {
        let mut parts = a.split(':').map(|v| v.parse::<usize>().ok());
        let n = parts.next().flatten().unwrap_or(0);
        if matches!(n, 38 | 48) {
            let mut own: Vec<usize> = parts.flatten().collect();
            if own.is_empty() {
                let mut take = |k: usize| {
                    let more = it.by_ref().take(k).map(|v| v.parse().unwrap_or(0));
                    more.collect::<Vec<usize>>()
                };
                own = take(1);
                let more = match own.first() {
                    Some(5) => 1,
                    Some(2) => 3,
                    _ => 0,
                };
                own.extend(take(more));
            } else if own.first() == Some(&2) && own.len() > 4 {
                own.remove(1);
            }
            let byte = |i: usize| own.get(i).copied().unwrap_or(0).min(255) as u8;
            let c = match own.first() {
                Some(5) => indexed(byte(1)),
                Some(2) => Color::Exact([byte(1), byte(2), byte(3)]),
                _ => continue,
            };
            if n == 38 {
                p.fore = c;
            } else {
                p.back = c;
            }
            continue;
        }
        match n {
            0 => p = PLAIN,
            1 => p.bold = true,
            2 => p.faint = true,
            3 => p.italic = true,
            // `4:0` 是去掉下划线。
            4 => p.under = parts.next().flatten() != Some(0),
            7 => p.turned = true,
            8 => p.hidden = true,
            9 => p.struck = true,
            21 | 22 => (p.bold, p.faint) = (false, false),
            23 => p.italic = false,
            24 => p.under = false,
            27 => p.turned = false,
            28 => p.hidden = false,
            29 => p.struck = false,
            30..=37 => p.fore = Color::Named(n as u8 - 30),
            39 => p.fore = FORE,
            40..=47 => p.back = Color::Named(n as u8 - 40),
            49 => p.back = BACK,
            90..=97 => p.fore = Color::Named(n as u8 - 82),
            100..=107 => p.back = Color::Named(n as u8 - 92),
            _ => {}
        }
    }
    p
}

fn is_wide(c: char) -> bool {
    is_east(c) && !('\u{1160}'..='\u{11ff}').contains(&c)
        || matches!(u32::from(c), 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F900..=0x1FAFF)
}

fn is_mark(c: char) -> bool {
    matches!(u32::from(c),
        0x300..=0x36F | 0x200B..=0x200F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF)
}

// ───────────── 读文件 ─────────────

fn sides(w: u64, h: u64) -> (usize, usize) {
    let fit = |v: u64, or: usize, most: usize| match v {
        0 => or,
        v => (v as usize).min(most),
    };
    (fit(w, 80, WIDEST), fit(h, 24, HIGHEST))
}

fn hex(s: &str) -> Option<Ink> {
    let s = s.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(s, 16).ok().filter(|_| s.len() == 6)?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn inks(theme: &Value) -> [Ink; 18] {
    let mut out = INKS;
    let get = |k: &str| theme[k].as_str();
    if let Some(all) = get("palette") {
        for (to, c) in out.iter_mut().zip(all.split(':')).take(16) {
            *to = hex(c).unwrap_or(*to);
        }
        // 只写了八种的，亮的和它们一样。
        if all.split(':').count() == 8 {
            out.copy_within(..8, 8);
        }
    }
    for (i, k) in [(16, "fg"), (17, "bg")] {
        out[i] = get(k).and_then(hex).unwrap_or(out[i]);
    }
    out
}

/// 说明里的几项，和录像本身。
type Read = (Tape, Vec<(&'static str, String)>);

fn cast(text: &str) -> Option<Read> {
    let text = text.trim_start_matches('\u{feff}');
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    // 最早的一种，整个是一份 JSON。
    let head: Value = match serde_json::from_str::<Value>(first) {
        Ok(v) if v.is_object() => v,
        _ => serde_json::from_str(text).ok()?,
    };
    let version = head["version"].as_u64()?;
    let get = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0);
    let term = if version == 3 { &head["term"] } else { &head };
    let (w, h) = if version == 3 {
        ("cols", "rows")
    } else {
        ("width", "height")
    };
    let size = sides(get(term, w), get(term, h));
    let mut events = Vec::new();
    let (mut now, mut marks) = (0.0f64, 0);
    if version == 1 {
        for e in head["stdout"].as_array()? {
            now += e[0].as_f64().unwrap_or(0.0).max(0.0);
            events.push((now, What::Print(e[1].as_str()?.to_owned())));
        }
    } else if version <= 3 {
        for l in rest.lines().filter(|l| l.starts_with('[')) {
            // 录到一半断掉的，最后一行不完整。
            let Ok(e) = serde_json::from_str::<Value>(l) else {
                continue;
            };
            let at = e[0].as_f64().unwrap_or(0.0).max(0.0);
            now = if version == 3 { now + at } else { at.max(now) };
            let what = e[2].as_str().unwrap_or_default();
            match e[1].as_str() {
                Some("o") => events.push((now, What::Print(what.to_owned()))),
                Some("r") => {
                    if let Some((w, h)) = what.split_once('x') {
                        let own = sides(w.parse().unwrap_or(0), h.parse().unwrap_or(0));
                        events.push((now, What::Size(own.0, own.1)));
                    }
                }
                Some("m") => marks += 1,
                _ => {}
            }
        }
    } else {
        return None;
    }
    // 停着不动的时间最长算多久，录像里自己写着。
    if let Some(most) = head["idle_time_limit"].as_f64().filter(|v| *v > 0.0) {
        let (mut last, mut cut) = (0.0, 0.0);
        for e in &mut events {
            let gap = e.0 - last;
            last = e.0;
            cut += (gap - most).max(0.0);
            e.0 -= cut;
        }
    }
    let theme = if version == 3 {
        &term["theme"]
    } else {
        &head["theme"]
    };
    let word = |k: &str| head[k].as_str().unwrap_or_default().to_owned();
    let when = head["timestamp"].as_i64().map(moment).unwrap_or_default();
    let about = vec![
        (t!("标题"), word("title")),
        (t!("命令"), word("command")),
        (t!("录制时间"), when),
        (t!("文件版本"), version.to_string()),
    ];
    Some((tape(size, events, inks(theme), marks), about))
}

fn moment(s: i64) -> String {
    let (y, m, d) = crate::office::civil(s.div_euclid(86_400));
    let s = s.rem_euclid(86_400);
    let (h, min) = (s / 3600, s / 60 % 60);
    format!("{y}-{m:02}-{d:02} {h:02}:{min:02} UTC")
}

/// ttyrec：每段前面写着几秒、几微秒、多长。
fn ttyrec(b: &[u8]) -> Option<Read> {
    let mut rest = b;
    let mut events = Vec::new();
    let mut first = None;
    let mut bytes = Vec::new();
    while let Some((head, more)) = rest.split_first_chunk::<12>() {
        let n = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        let (s, us, long) = (n(0), n(4), n(8) as usize);
        let own = more.get(..long)?;
        if us >= 1_000_000 || long > 1 << 24 {
            return None;
        }
        rest = &more[long..];
        let at = f64::from(s) + f64::from(us) / 1e6;
        let at = at - *first.get_or_insert(at);
        // 一个字可能断在两段中间。
        bytes.extend_from_slice(own);
        let good = match std::str::from_utf8(&bytes) {
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            _ => bytes.len(),
        };
        let text = String::from_utf8_lossy(&bytes[..good]).into_owned();
        bytes.drain(..good);
        events.push((at.max(0.0), What::Print(text)));
    }
    if events.is_empty() {
        return None;
    }
    // 屏幕多大没有写，看光标到过哪里。
    let mut size = (80, 24);
    for (_, e) in &events {
        let What::Print(s) = e else { continue };
        for p in s.split("\u{1b}[").skip(1) {
            let Some(end) = p.find(|c: char| !c.is_ascii_digit() && c != ';') else {
                continue;
            };
            let mut n = p[..end].split(';').map(|v| v.parse::<usize>().unwrap_or(1));
            if p[end..].starts_with(['H', 'f', 'r']) {
                let (a, b) = (n.next().unwrap_or(1), n.next().unwrap_or(1));
                let turned = p[end..].starts_with('r');
                let (row, col) = if turned { (b, 1) } else { (a, b) };
                // 问屏幕多大的程序会把光标挪到 999。
                if row < 200 && col < 400 {
                    size = (size.0.max(col), size.1.max(row));
                }
            }
        }
    }
    Some((tape(size, events, INKS, 0), Vec::new()))
}

fn tape(size: (usize, usize), events: Vec<(f64, What)>, inks: [Ink; 18], marks: usize) -> Tape {
    let mut shots: Vec<(usize, Duration)> = Vec::new();
    let mut most = size;
    let mut start = 0.0;
    for (i, (at, what)) in events.iter().enumerate() {
        if let What::Size(w, h) = what {
            most = (most.0.max(*w), most.1.max(*h));
        }
        let next = events.get(i + 1).map(|e| e.0);
        let gap = next.map_or(LAST, |n| n - start);
        // 开头空着的那一段也要停。
        if i == 0 && *at > SHORT {
            shots.push((0, Duration::from_secs_f64(at.min(1e6))));
            start = *at;
        }
        let gap = if i == 0 {
            next.map_or(LAST, |n| n - start)
        } else {
            gap
        };
        if (gap >= SHORT || next.is_none()) && shots.len() < FRAMES {
            let long = if next.is_none() { gap.max(LAST) } else { gap };
            shots.push((i + 1, Duration::from_secs_f64(long.clamp(0.0, 1e6))));
            start = next.unwrap_or(start);
        }
    }
    Tape {
        size,
        most,
        events,
        shots,
        inks,
        marks,
    }
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let (tape, about) = match b.first() {
        Some(b'{' | 0xEF) => cast(&String::from_utf8_lossy(b))?,
        _ => ttyrec(b)?,
    };
    if tape.shots.is_empty() {
        return Some(Err(crate::told(t!("录像中没有内容"))));
    }
    let mut rows: Vec<(String, String)> = about
        .into_iter()
        .filter(|r| !r.1.is_empty())
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    let (w, h) = tape.size;
    rows.push((t!("终端尺寸").to_owned(), format!("{w} × {h}")));
    if tape.marks > 0 {
        rows.push((t!("标记").to_owned(), tape.marks.to_string()));
    }
    let title = t!("终端录像").to_owned();
    facts::put(source, Facts { title, rows });
    let size = (
        tape.most.0 as f32 * CELL.0 + EDGE * 2.0,
        tape.most.1 as f32 * CELL.1 + EDGE * 2.0,
    );
    let info = ImageInfo {
        format: Format::Jcamp,
        width: size.0.ceil() as u32,
        height: size.1.ceil() as u32,
        orientation: Orientation::NORMAL,
        icc_profile: None,
        has_alpha: false,
        bit_depth: 8,
        progressive: false,
        coding: tf!("终端录像，{wide} 列 {high} 行", wide = w, high = h),
        embedded_preview: None,
        fast_regions: false,
        scales: &[1, 2, 4, 8],
    };
    let motion = AnimationInfo {
        frame_count: Some(tape.shots.len() as u32),
        loop_count: 1,
    };
    let long: Duration = tape.shots.iter().map(|s| s.1).sum();
    let film = VideoFacts {
        duration_us: Some(long.as_micros() as u64),
        frames: tape.shots.len() as u32,
        ..VideoFacts::default()
    };
    Some(Ok(Arc::new(Cast {
        tape: Arc::new(tape),
        source: Arc::clone(source),
        info,
        motion,
        film,
    })))
}

// ───────────── 画出来 ─────────────

struct Cast {
    tape: Arc<Tape>,
    source: Arc<Source>,
    info: ImageInfo,
    motion: AnimationInfo,
    /// 有长短的录像照影片的样子放：能拖着看。
    film: VideoFacts,
}

/// 排好的字：什么字、粗不粗、斜不斜。
type Known = HashMap<(char, bool, bool), Line>;

struct Player {
    tape: Arc<Tape>,
    screen: Screen,
    /// 下一帧是第几帧，已经放完几件事。
    next: usize,
    done: usize,
    known: Known,
    scale: u32,
    size: (u32, u32),
}

fn draw(s: &Screen, tape: &Tape, known: &mut Known) -> Sheet {
    let size = (
        tape.most.0 as f32 * CELL.0 + EDGE * 2.0,
        tape.most.1 as f32 * CELL.1 + EDGE * 2.0,
    );
    let mut out = Sheet::new(size);
    let look = |c: Color, bold: bool| match c {
        // 粗体的前八种颜色用亮的。
        Color::Named(n @ 0..=7) if bold => tape.inks[usize::from(n) + 8],
        Color::Named(n) => tape.inks[usize::from(n)],
        Color::Exact(c) => c,
    };
    let whole = tape.inks[17];
    out.back = [whole[0], whole[1], whole[2], 255];
    let cursor = s.cursor.then(|| s.y * s.wide + s.x.min(s.wide - 1));
    let pens: Vec<(Ink, Ink)> = (s.cells.iter().enumerate())
        .map(|(i, c)| {
            let (mut a, mut b) = (look(c.pen.fore, c.pen.bold), look(c.pen.back, false));
            if c.pen.faint {
                a = std::array::from_fn(|k| {
                    ((u16::from(a[k]) * 3 + u16::from(b[k]) * 2) / 5) as u8
                });
            }
            if c.pen.turned != (cursor == Some(i)) {
                std::mem::swap(&mut a, &mut b);
            }
            (a, b)
        })
        .collect();
    let mut rect = |x: f32, y: f32, w: f32, h: f32, c: Ink| {
        let color = [c[0], c[1], c[2], 255];
        let (x, y) = (x + EDGE, y + EDGE);
        out.marks.push(Mark::Rect { x, y, w, h, color });
    };
    for (y, row) in pens.chunks(s.wide).enumerate() {
        let mut x = 0;
        for run in row.chunk_by(|a, b| a.1 == b.1) {
            if run[0].1 != whole {
                let wide = run.len() as f32 * CELL.0;
                rect(x as f32 * CELL.0, y as f32 * CELL.1, wide, CELL.1, run[0].1);
            }
            x += run.len();
        }
    }
    for (i, (cell, pen)) in s.cells.iter().zip(&pens).enumerate() {
        let (x, y) = ((i % s.wide) as f32 * CELL.0, (i / s.wide) as f32 * CELL.1);
        if cell.pen.under {
            rect(x, y + CELL.1 - 2.5, CELL.0, 1.0, pen.0);
        }
        if cell.pen.struck {
            rect(x, y + CELL.1 * 0.55, CELL.0, 1.0, pen.0);
        }
        if let Some(all) = block(cell.c) {
            for [bx, by, bw, bh] in all {
                let (w, h) = (bw * CELL.0, bh * CELL.1);
                rect(x + bx * CELL.0, y + by * CELL.1, w, h, pen.0);
            }
        }
    }
    for (i, (cell, pen)) in s.cells.iter().zip(&pens).enumerate() {
        if matches!(cell.c, ' ' | '\0' | '\u{a0}') || cell.pen.hidden || block(cell.c).is_some() {
            continue;
        }
        let (bold, italic) = (cell.pen.bold, cell.pen.italic);
        let l = known.entry((cell.c, bold, italic)).or_insert_with(|| {
            let mut look = Look::mono(15.0).color([255; 4]);
            look.weight = if bold { 700.0 } else { 400.0 };
            look.italic = italic;
            setter().plain(cell.c.encode_utf8(&mut [0; 4]), &look)
        });
        let room = if is_wide(cell.c) { 2.0 } else { 1.0 } * CELL.0;
        let left = EDGE + (i % s.wide) as f32 * CELL.0 + (room - l.width) / 2.0;
        let base = EDGE + (i / s.wide) as f32 * CELL.1 + 13.5;
        for mut m in shifted(l.marks.clone(), left, base) {
            if let Mark::Glyphs(g) = &mut m {
                g.color = [pen.0[0], pen.0[1], pen.0[2], 255];
                out.marks.push(m);
            }
        }
    }
    out
}

/// 方块：左、上、宽、高，都是一格的几分之几。用字体画会露出缝。
fn block(c: char) -> Option<Vec<[f32; 4]>> {
    let n = u32::from(c);
    Some(match n {
        0x2580 => vec![[0.0, 0.0, 1.0, 0.5]],
        // 下面八分之几。
        0x2581..=0x2588 => {
            let h = (n - 0x2580) as f32 / 8.0;
            vec![[0.0, 1.0 - h, 1.0, h]]
        }
        0x2589..=0x258F => vec![[0.0, 0.0, (0x2590 - n) as f32 / 8.0, 1.0]],
        0x2590 => vec![[0.5, 0.0, 0.5, 1.0]],
        0x2596..=0x259F => {
            // 左上、右上、左下、右下。
            let on = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][n as usize - 0x2596];
            let part = |k: u32| [(k % 2) as f32 / 2.0, (k / 2) as f32 / 2.0, 0.5, 0.5];
            (0..4).filter(|k| on >> k & 1 == 1).map(part).collect()
        }
        _ => return None,
    })
}

fn render(sheet: Sheet, size: (u32, u32), at: Region, cancel: &CancelToken) -> Result<Vec<u8>> {
    let k = f64::from(size.0) / f64::from(sheet.size.0);
    let request = specular_drawpage::RenderRequest {
        scale_x: k,
        scale_y: k,
        x: at.x,
        y: at.y,
        width: at.w,
        height: at.h,
    };
    specular_drawpage::render(&sheet.finish(), request, &|| cancel.is_cancelled())
        .map_err(|_| specular_decode::DecodeError::Cancelled)
}

impl Cast {
    fn player(&self, scale: u32) -> Player {
        let scale = scale.clamp(1, 8);
        Player {
            screen: Screen::new(self.tape.size),
            tape: Arc::clone(&self.tape),
            next: 0,
            done: 0,
            known: Known::new(),
            scale,
            size: (
                self.info.width.div_ceil(scale),
                self.info.height.div_ceil(scale),
            ),
        }
    }
}

impl Session for Cast {
    fn info(&self) -> &ImageInfo {
        &self.info
    }

    fn alpha(&self) -> Option<Alpha> {
        None
    }

    fn source(&self) -> &Arc<Source> {
        &self.source
    }

    fn decode_preview(&self) -> Option<Result<Raster>> {
        None
    }

    /// 停着的时候和缩略图：一段录像里字最多的样子。
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        let mut p = self.player(req.scale);
        let shots = self.tape.shots.len();
        let mut best = (0, p.screen.clone());
        let step = shots.div_ceil(24).max(1);
        for (i, shot) in self.tape.shots.iter().enumerate() {
            for e in &self.tape.events[p.done..shot.0] {
                p.screen.act(&e.1);
            }
            p.done = shot.0;
            if i % step == 0 || i + 1 == shots {
                let n = p.screen.cells.iter().filter(|c| c.c != ' ').count();
                if n > best.0 {
                    best = (n, p.screen.clone());
                }
            }
        }
        let (w, h) = p.size;
        let whole = Region { x: 0, y: 0, w, h };
        let r = req.region.map_or(whole, |r| {
            let (x, y) = (r.x.min(w), r.y.min(h));
            let (w, h) = (r.w.min(w - x), r.h.min(h - y));
            Region { x, y, w, h }
        });
        let data = render(draw(&best.1, &self.tape, &mut p.known), p.size, r, cancel)?;
        Ok(raster(data, (r.x, r.y), (r.w, r.h), p.scale))
    }

    fn animation(&self) -> Option<&AnimationInfo> {
        Some(&self.motion)
    }

    fn video(&self) -> Option<&VideoFacts> {
        Some(&self.film)
    }

    fn frames(&self, scale: u32) -> Result<Box<dyn Frames>> {
        Ok(Box::new(self.player(scale)))
    }
}

impl Frames for Player {
    fn next_frame(&mut self, cancel: &CancelToken) -> Option<Result<Frame>> {
        let (to, delay) = *self.tape.shots.get(self.next)?;
        for e in &self.tape.events[self.done..to] {
            self.screen.act(&e.1);
        }
        self.done = to;
        let sheet = draw(&self.screen, &self.tape, &mut self.known);
        let (w, h) = self.size;
        let data = render(sheet, self.size, Region { x: 0, y: 0, w, h }, cancel);
        let index = self.next as u32;
        Some(data.map(|data| {
            self.next += 1;
            Frame {
                index,
                raster: raster(data, (0, 0), self.size, self.scale),
                delay,
            }
        }))
    }

    fn rewind(&mut self) -> Result<()> {
        self.screen = Screen::new(self.tape.size);
        (self.next, self.done) = (0, 0);
        Ok(())
    }

    /// 从头重打一遍只要一眨眼，去哪一帧都行。
    fn seek(&mut self, index: u32) -> Result<bool> {
        let n = (index as usize).min(self.tape.shots.len());
        if n < self.next {
            self.rewind()?;
        }
        let to = n.checked_sub(1).map_or(0, |i| self.tape.shots[i].0);
        for e in &self.tape.events[self.done.min(to)..to] {
            self.screen.act(&e.1);
        }
        (self.next, self.done) = (n, to.max(self.done.min(to)));
        Ok(true)
    }

    fn delays(&self) -> Option<Vec<Duration>> {
        Some(self.tape.shots.iter().map(|s| s.1).collect())
    }

    fn sync_frames(&self) -> Option<Vec<u32>> {
        Some((0..self.tape.shots.len() as u32).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(s: &Screen) -> Vec<String> {
        let row = |r: &[Cell]| {
            let own = r.iter().filter(|c| c.c != '\0').map(|c| c.c);
            own.collect::<String>().trim_end().to_owned()
        };
        s.cells.chunks(s.wide).map(row).collect()
    }

    fn typed(size: (usize, usize), text: &str) -> Screen {
        let mut s = Screen::new(size);
        s.print(text);
        s
    }

    #[test]
    fn a_small_terminal() {
        let s = typed((5, 3), "abcdefg\r\nx\r\ny\r\nz");
        assert_eq!(rows(&s), ["x", "y", "z"]);
        let s = typed(
            (6, 3),
            "ab中文\r\n\x1b[1;3Hq\x1b[K\x1b[3;1Hend\x1b[1D\x1b[1P",
        );
        assert_eq!(rows(&s), ["abq", "", "en"]);
        // 序列断在两次打印中间。
        let mut s = typed((8, 2), "\x1b[3");
        s.print("1mred\x1b]0;title\x07!");
        assert_eq!(rows(&s)[0], "red!");
        assert_eq!(s.cells[0].pen.fore, Color::Named(1));
        // 全屏的程序退出以后，原来的字还在。
        let s = typed((8, 2), "old\x1b[?1049h\x1b[Hnew\x1b[?1049l+");
        assert_eq!(rows(&s)[0], "old+");
        // 只滚中间几行；画线的字母。
        let s = typed((4, 4), "1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[3;1H\n\x1b(0q\x1b(Bq");
        assert_eq!(rows(&s), ["1", "3", "─q", "4"]);
        let s = typed(
            (4, 3),
            "1\r\n2\r\n3\x1b[1;1H\x1b[L\x1b[38;5;196;48;2;1;2;3mc",
        );
        assert_eq!(rows(&s), ["c", "1", "2"]);
        let own = s.cells[0].pen;
        assert_eq!(own.fore, Color::Exact([255, 0, 0]));
        assert_eq!(own.back, Color::Exact([1, 2, 3]));
        // 乱写的不会出错。
        typed(
            (3, 2),
            "\x1b[999;999H\x1b[99999@\x1b[5;2r\x1b[0;0H\x1bM\x1b[9L中中中\x1b[1;1;1;1m\x1b[38m",
        );
    }

    const TWO: &str = "{\"version\":2,\"width\":20,\"height\":4,\"timestamp\":1700000000,\"title\":\"演示\",\"idle_time_limit\":2,\"theme\":{\"fg\":\"#ffffff\",\"bg\":\"#102030\",\"palette\":\"#000000:#ff0000:#00ff00:#ffff00:#0000ff:#ff00ff:#00ffff:#ffffff\"}}\n[0.5,\"o\",\"$ \"]\n[0.505,\"o\",\"\\u001b[41mls\\u001b[0m\"]\n[0.6,\"i\",\"x\"]\n[1.0,\"o\",\"\\r\\nfile\"]\n[9.0,\"m\",\"a\"]\n[9.0,\"r\",\"30x5\"]\n[9.0,\"o\",\"!\"]\n[9.5,";

    #[test]
    fn recordings() {
        let (tape, about) = cast(TWO).unwrap();
        assert_eq!((tape.size, tape.most, tape.marks), ((20, 4), (30, 5), 1));
        assert_eq!(about[2].1, "2023-11-14 22:13 UTC");
        let times: Vec<_> = tape.shots.iter().map(|s| (s.0, s.1.as_millis())).collect();
        // 空着的半秒；两次挨得很近的合在一起；停了八秒的只算两秒。
        assert_eq!(times, [(0, 500), (2, 500), (3, 2000), (5, 2000)]);
        let three = "{\"version\":3,\"term\":{\"cols\":10,\"rows\":2}}\n# note\n[0.2,\"o\",\"a\"]\n[0.3,\"o\",\"b\"]\n[1.0,\"x\",\"0\"]\n";
        let (tape, _) = cast(three).unwrap();
        assert_eq!(tape.events[1].0, 0.5);
        let one =
            r#"{"version":1,"width":10,"height":2,"duration":1.5,"stdout":[[0.5,"a"],[1.0,"b"]]}"#;
        assert_eq!(cast(one).unwrap().0.events[1].0, 1.5);
        let mut b = Vec::new();
        for (s, us, text) in [
            (100u32, 0u32, &b"\x1b[30;90Hhi\xe4\xb8"[..]),
            (101, 500_000, b"\xad!"),
        ] {
            for v in [s, us, text.len() as u32] {
                b.extend(v.to_le_bytes());
            }
            b.extend(text);
        }
        let (tape, _) = ttyrec(&b).unwrap();
        assert_eq!((tape.size, tape.events[1].0), ((90, 30), 1.5));
        assert_eq!(tape.events[1].1, What::Print("中!".into()));
        assert!(ttyrec(b"plain text, nothing recorded").is_none());
    }

    #[test]
    fn plays_and_seeks() {
        let source = Arc::new(Source::from_vec("a.cast", TWO.into()));
        let s = crate::open(source).unwrap();
        assert_eq!(s.animation().unwrap().frame_count, Some(4));
        let mut f = s.frames(1).unwrap();
        let cancel = CancelToken::new();
        let all: Vec<Frame> = std::iter::from_fn(|| f.next_frame(&cancel))
            .map(Result::unwrap)
            .collect();
        assert_eq!(all.len(), 4);
        assert!(f.seek(1).unwrap());
        let again = f.next_frame(&cancel).unwrap().unwrap();
        assert_eq!(again.index, 1);
        assert_eq!(again.raster.planes[0].data, all[1].raster.planes[0].data);
        assert_ne!(all[0].raster.planes[0].data, all[1].raster.planes[0].data);
        // 第三个字的底色是红的，四周是写明的底色。
        let dot = |x: f32, y: f32| {
            let p = &all[1].raster.planes[0];
            let at = y as usize * p.stride + x as usize * 4;
            [p.data[at], p.data[at + 1], p.data[at + 2]]
        };
        assert_eq!(dot(EDGE + CELL.0 * 2.0 + 1.0, EDGE + 1.0), [255, 0, 0]);
        assert_eq!(dot(2.0, 2.0), [16, 32, 48]);
        let still = s.decode(&DecodeRequest::full(2), &cancel).unwrap();
        assert_eq!(still.width, s.info().width.div_ceil(2));
    }
}
