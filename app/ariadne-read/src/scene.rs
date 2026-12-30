//! 字符画：BBS 时代用带颜色的 DOS 字符拼成的画（ANSI `.ans`，XBin `.xb`，Artworx `.adf`，
//! iCE Draw `.idf`，TundraDraw `.tnd`，PCBoard `.pcb`，不带文件头的 `.bin`）。
//!
//! 一格宽 8 高 16。方块、阴影、表格线按格子画，上下左右才接得起来；XBin 里带着字体的，
//! 照字体的点画。

use std::collections::HashMap;
use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::{CancelToken, Source};
use specular_decode::{Format, Result, Session};
use specular_drawpage::Image;
use specular_textdoc::Charset;

use crate::facts::{self, Facts};
use crate::page::{Mark, Pages, Sheet, picture, session, shifted};
use crate::typeset::{Line, Look, setter};

/// 一格在纸上多大。
const CELL: (f32, f32) = (6.0, 12.0);
/// 一页最多几行；画一般很长，不必要不分开。
const ROWS: usize = 400;
const MOST: usize = 100_000;
/// 一个字节多深：DOS 的 16 色，排成 ANSI 的次序（红在蓝前面）。
const INKS: [[u8; 3]; 16] = [
    [0, 0, 0],
    [170, 0, 0],
    [0, 170, 0],
    [170, 85, 0],
    [0, 0, 170],
    [170, 0, 170],
    [0, 170, 170],
    [170, 170, 170],
    [85, 85, 85],
    [255, 85, 85],
    [85, 255, 85],
    [255, 255, 85],
    [85, 85, 255],
    [255, 85, 255],
    [85, 255, 255],
    [255, 255, 255],
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    c: u8,
    fore: [u8; 3],
    back: [u8; 3],
}

const BLANK: Cell = Cell {
    c: b' ',
    fore: INKS[7],
    back: INKS[0],
};

#[derive(Default)]
struct Art {
    wide: usize,
    cells: Vec<Cell>,
    /// 自带的字体：一个字几行，每行一个字节。
    font: Option<(usize, Vec<u8>)>,
    title: String,
    author: String,
    group: String,
}

/// DOS 的颜色号换成 [`INKS`] 里的：红和蓝对调。
const SWAPPED: [usize; 16] = [0, 4, 2, 6, 1, 5, 3, 7, 8, 12, 10, 14, 9, 13, 11, 15];

pub fn is(b: &[u8], ext: &str) -> bool {
    if b.starts_with(b"XBIN\x1A") || b.starts_with(TUNDRA) {
        return true;
    }
    // 这几个扩展名别家也用，认得出里面写的才算。
    match ext {
        "ans" | "ice" | "cia" => !b.is_empty(),
        "adf" => b.first() == Some(&1) && b.len() > ADF && (b.len() - ADF).is_multiple_of(2),
        "idf" => b.starts_with(ICE) && b.len() > 12 + 4096 + 48,
        "bin" => sauce(b).is_some_and(|s| s.kind.0 == 5 && s.kind.1 > 0),
        "pcb" => {
            let head = &b[..b.len().min(4096)];
            let code = |at| {
                head.get(at + 2..at + 4)
                    .is_some_and(|c: &[u8]| hex(c).is_some())
            };
            memchr::memmem::find_iter(head, b"@X").any(code) && !head.contains(&0)
        }
        _ => false,
    }
}

pub fn open(source: &Arc<Source>, ext: &str) -> Result<Arc<dyn Session>> {
    let b = source.bytes();
    let art = if b.starts_with(b"XBIN\x1A") {
        xbin(b).ok_or_else(crate::broken)?
    } else if b.starts_with(TUNDRA) {
        tundra(b)
    } else {
        match ext {
            "adf" => artworx(b).ok_or_else(crate::broken)?,
            "idf" => ice_draw(b).ok_or_else(crate::broken)?,
            "bin" => plain(b).ok_or_else(crate::broken)?,
            "pcb" => pcboard(b),
            _ => ansi(b),
        }
    };
    if art.cells.is_empty() {
        return Err(crate::told(t!("文件不包含任何文本")));
    }
    let size = format!("{} × {}", art.wide, art.cells.len() / art.wide);
    let rows = [
        (t!("标题"), art.title.clone()),
        (t!("作者"), art.author.clone()),
        (t!("团体"), art.group.clone()),
        (t!("字符数"), size),
    ];
    let rows = rows.into_iter().filter(|r| !r.1.is_empty());
    let rows = rows.map(|(k, v)| (k.to_owned(), v)).collect();
    facts::put(
        source,
        Facts {
            title: t!("字符画").to_owned(),
            rows,
        },
    );
    session(Arc::new(art), Arc::clone(source), Format::Jcamp)
}

/// 文件末尾的说明（SAUCE）：标题、作者、团体、一行几个字、背景能不能用亮色。
struct Sauce {
    words: [String; 3],
    wide: usize,
    bright: bool,
    /// 哪一类、类里的哪一种。
    kind: (u8, u8),
}

fn sauce(b: &[u8]) -> Option<Sauce> {
    let s = b.last_chunk::<128>().filter(|s| s.starts_with(b"SAUCE"))?;
    let text = |from: usize, n: usize| {
        let own = Charset::Cp437.decode(&s[from..from + n]).into_owned();
        own.trim_matches(['\0', ' ']).to_owned()
    };
    Some(Sauce {
        words: [text(7, 35), text(42, 20), text(62, 20)],
        wide: usize::from(u16::from_le_bytes([s[96], s[97]])),
        bright: matches!(s[94], 1 | 5) && s[105] & 1 != 0,
        kind: (s[94], s[95]),
    })
}

fn exact(n: usize) -> [u8; 3] {
    match n {
        0..16 => INKS[n],
        16..232 => {
            let n = n - 16;
            [n / 36, n / 6 % 6, n % 6].map(|v| if v == 0 { 0 } else { (v * 40 + 55) as u8 })
        }
        _ => [(n.min(255) - 232) as u8 * 10 + 8; 3],
    }
}

/// 现在用什么笔写。
#[derive(Clone, Copy)]
struct Pen {
    fore: Tint,
    back: Tint,
    bold: bool,
    blink: bool,
    turned: bool,
}

/// 十六色之一，或者写明了的。
type Tint = std::result::Result<usize, [u8; 3]>;

const PLAIN: Pen = Pen {
    fore: Ok(7),
    back: Ok(0),
    bold: false,
    blink: false,
    turned: false,
};

impl Pen {
    fn set(&mut self, p: &[usize]) {
        let mut i = 0;
        while let Some(n) = p.get(i) {
            i += 1;
            match n {
                0 => *self = PLAIN,
                1 => self.bold = true,
                2 | 22 => self.bold = false,
                5 | 6 => self.blink = true,
                25 => self.blink = false,
                7 => self.turned = true,
                27 => self.turned = false,
                30..=37 => self.fore = Ok(n - 30),
                39 => self.fore = Ok(7),
                40..=47 => self.back = Ok(n - 40),
                49 => self.back = Ok(0),
                90..=97 => self.fore = Ok(n - 82),
                100..=107 => self.back = Ok(n - 92),
                38 | 48 => {
                    let own = match p.get(i..) {
                        Some([5, v, ..]) => {
                            i += 2;
                            Err(exact(*v))
                        }
                        Some([2, r, g, b, ..]) => {
                            i += 4;
                            Err([*r, *g, *b].map(|v| v.min(255) as u8))
                        }
                        _ => return,
                    };
                    match n {
                        38 => self.fore = own,
                        _ => self.back = own,
                    }
                }
                _ => {}
            }
        }
    }

    fn cell(&self, c: u8, bright: bool) -> Cell {
        let pick = |v: Tint, up: bool| match v {
            Ok(n) if up && n < 8 => INKS[n + 8],
            Ok(n) => INKS[n],
            Err(own) => own,
        };
        let (fore, back) = (
            pick(self.fore, self.bold),
            pick(self.back, self.blink && bright),
        );
        let (fore, back) = if self.turned {
            (back, fore)
        } else {
            (fore, back)
        };
        Cell { c, fore, back }
    }
}

fn ansi(b: &[u8]) -> Art {
    let bright = sauce(b).is_some_and(|s| s.bright);
    let mut d = Desk::new(b);
    let wide = d.art.wide;
    let mut pen = PLAIN;
    let mut kept = (0, 0);
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        i += 1;
        match c {
            0x1A => break,
            b'\n' => d.at.1 += 1,
            b'\r' => d.at.0 = 0,
            0x1B if b.get(i) == Some(&b'[') => {
                let from = i + 1;
                let Some(n) = b[from..].iter().position(|c| (0x40..0x7F).contains(c)) else {
                    break;
                };
                i = from + n + 1;
                let own = b[from..from + n].split(|c| *c == b';');
                let own = own.map(|p| {
                    let v = std::str::from_utf8(p)
                        .ok()
                        .and_then(|p| p.parse::<usize>().ok());
                    v.map(|v| v.min(9999))
                });
                let p: Vec<Option<usize>> = own.collect();
                let get = |k: usize, usual: usize| p.get(k).copied().flatten().unwrap_or(usual);
                let (x, y) = &mut d.at;
                match b[from + n] {
                    b'm' => {
                        let all: Vec<usize> = p.iter().map(|v| v.unwrap_or(0)).collect();
                        pen.set(&all);
                    }
                    // PabloDraw 的真彩色。
                    b't' if p.len() == 4 => {
                        let own = [get(1, 0), get(2, 0), get(3, 0)].map(|v| v.min(255) as u8);
                        match get(0, 0) {
                            0 => pen.back = Err(own),
                            _ => pen.fore = Err(own),
                        }
                    }
                    b'A' => *y = y.saturating_sub(get(0, 1)),
                    b'B' => *y += get(0, 1),
                    b'C' => *x = (*x + get(0, 1)).min(wide - 1),
                    b'D' => *x = x.saturating_sub(get(0, 1)),
                    b'H' | b'f' => {
                        *y = get(0, 1).max(1) - 1;
                        *x = (get(1, 1).max(1) - 1).min(wide - 1);
                    }
                    b'J' if get(0, 0) == 2 => {
                        d.art.cells.clear();
                        (d.at, d.last) = ((0, 0), 0);
                    }
                    b's' => kept = d.at,
                    b'u' => d.at = kept,
                    _ => {}
                }
            }
            c => {
                if !d.put(pen.cell(c, bright)) {
                    break;
                }
            }
        }
    }
    d.done()
}

/// 六位一份的调色板。
fn inks(b: &[u8]) -> [[u8; 3]; 16] {
    let mut out = SWAPPED.map(|i| INKS[i]);
    for (to, c) in out.iter_mut().zip(b.as_chunks::<3>().0) {
        *to = c.map(|v| (u16::from(v.min(63)) * 255 / 63) as u8);
    }
    out
}

/// 一个字接一个字，满一行就到下一行；末尾的说明写着标题和作者。
fn laid(b: &[u8], wide: usize, inks: &[[u8; 3]; 16], all: &[[u8; 2]], bright: bool) -> Art {
    let mask = if bright { 15 } else { 7 };
    let one = |[c, a]: &[u8; 2]| Cell {
        c: *c,
        fore: inks[usize::from(a & 15)],
        back: inks[usize::from(a >> 4 & mask)],
    };
    let mut art = Art {
        wide,
        cells: all.iter().take(MOST * wide).map(one).collect(),
        ..Art::default()
    };
    art.cells
        .resize(art.cells.len().next_multiple_of(wide), BLANK);
    if let Some(s) = sauce(b) {
        [art.title, art.author, art.group] = s.words;
    }
    art
}

/// 去掉末尾的说明和它前面的附注。
fn bare(b: &[u8]) -> &[u8] {
    let Some(s) = b.last_chunk::<128>().filter(|s| s.starts_with(b"SAUCE")) else {
        return b;
    };
    let notes = match usize::from(s[104]) {
        0 => 0,
        n => n * 64 + 5,
    };
    let b = &b[..(b.len() - 128).saturating_sub(notes)];
    b.strip_suffix(b"\x1A").unwrap_or(b)
}

/// Artworx：版本、64 种颜色、字体，然后是一个个字。
const ADF: usize = 1 + 192 + 4096;

fn artworx(b: &[u8]) -> Option<Art> {
    let own = bare(b);
    let (head, rest) = own.split_at_checked(ADF)?;
    // 16 种颜色在 64 种里的位置，是显卡的规矩。
    let at = [0, 1, 2, 3, 4, 5, 20, 7, 56, 57, 58, 59, 60, 61, 62, 63];
    let used: Vec<u8> = at
        .iter()
        .flat_map(|i| head[1 + i * 3..][..3].to_vec())
        .collect();
    let mut art = laid(b, 80, &inks(&used), rest.as_chunks::<2>().0, true);
    art.font = Some((16, head[193..].to_vec()));
    Some(art)
}

const ICE: &[u8] = b"\x041.4";

/// iCE Draw：连着一样的合在一起写，末尾是字体和颜色。
fn ice_draw(b: &[u8]) -> Option<Art> {
    let own = bare(b);
    let (rest, tail) = own.split_at_checked(own.len().checked_sub(4096 + 48)?)?;
    let (left, right) = (rest.get(4..6)?, rest.get(8..10)?);
    let at = |b: &[u8]| usize::from(u16::from_le_bytes([b[0], b[1]]));
    let wide = (at(right) + 1)
        .checked_sub(at(left))
        .filter(|n| (1..=1000).contains(n))?;
    let mut all = Vec::new();
    let mut i = 12;
    while let Some(v) = rest.get(i..i + 2) {
        match v {
            [1, 0] => {
                let Some(run) = rest.get(i + 2..i + 6) else {
                    break;
                };
                all.extend(std::iter::repeat_n([run[2], run[3]], at(run)));
                i += 6;
            }
            _ => {
                all.push([v[0], v[1]]);
                i += 2;
            }
        }
        if all.len() > MOST * wide {
            break;
        }
    }
    let mut art = laid(b, wide, &inks(&tail[4096..]), &all, true);
    art.font = Some((16, tail[..4096].to_vec()));
    Some(art)
}

/// 什么开头都没有，一行几个字写在末尾的说明里。
fn plain(b: &[u8]) -> Option<Art> {
    let s = sauce(b)?;
    let wide = usize::from(s.kind.1) * 2;
    let all = bare(b).as_chunks::<2>().0;
    (wide > 0).then(|| laid(b, wide, &inks(&[]), all, s.bright))
}

/// 光标走着写的几种共用的纸。
struct Desk {
    art: Art,
    at: (usize, usize),
    last: usize,
}

impl Desk {
    fn new(b: &[u8]) -> Desk {
        let own = sauce(b);
        let wide = own.as_ref().map_or(80, |s| s.wide);
        let wide = if (1..=1000).contains(&wide) { wide } else { 80 };
        let mut art = Art {
            wide,
            ..Art::default()
        };
        if let Some(s) = own {
            [art.title, art.author, art.group] = s.words;
        }
        Desk {
            art,
            at: (0, 0),
            last: 0,
        }
    }

    /// 写一个字，光标往后一格；写到太下面的是 `false`。
    fn put(&mut self, cell: Cell) -> bool {
        let (x, y) = self.at;
        let wide = self.art.wide;
        if y >= MOST {
            return false;
        }
        if self.art.cells.len() < (y + 1) * wide {
            self.art.cells.resize((y + 1) * wide, BLANK);
        }
        self.art.cells[y * wide + x] = cell;
        self.last = self.last.max(y + 1);
        self.at = if x + 1 < wide { (x + 1, y) } else { (0, y + 1) };
        true
    }

    fn done(mut self) -> Art {
        self.art.cells.truncate(self.last * self.art.wide);
        self.art
    }
}

const TUNDRA: &[u8] = b"\x18TUNDRA24";

/// TundraDraw：每个字可以写明 24 位的前景和背景。
fn tundra(b: &[u8]) -> Art {
    let own = bare(b);
    let mut d = Desk::new(b);
    let mut pen = Cell {
        fore: [170; 3],
        ..BLANK
    };
    let mut i = TUNDRA.len();
    while let Some(&c) = own.get(i) {
        i += 1;
        let word = |at: usize| own.get(at..at + 4).map(|v| [v[0], v[1], v[2], v[3]]);
        match c {
            1 => {
                let (Some(y), Some(x)) = (word(i), word(i + 4)) else {
                    break;
                };
                let x = u32::from_be_bytes(x) as usize;
                d.at = (x.min(d.art.wide - 1), u32::from_be_bytes(y) as usize);
                i += 8;
                continue;
            }
            2 | 4 | 6 => {
                let (Some(&own), Some([_, r, g, b])) = (own.get(i), word(i + 1)) else {
                    break;
                };
                i += 5;
                pen.c = own;
                match c {
                    4 => pen.back = [r, g, b],
                    _ => pen.fore = [r, g, b],
                }
                if c == 6 {
                    let Some([_, r, g, b]) = word(i) else { break };
                    pen.back = [r, g, b];
                    i += 4;
                }
            }
            c => pen.c = c,
        }
        if !d.put(pen) {
            break;
        }
    }
    d.done()
}

fn hex(b: &[u8]) -> Option<usize> {
    let s = std::str::from_utf8(b).ok()?;
    let whole = s.bytes().all(|c| c.is_ascii_hexdigit());
    usize::from_str_radix(s, 16).ok().filter(|_| whole)
}

/// PCBoard：文字里夹着 `@X` 加背景、前景各一位十六进制。
fn pcboard(b: &[u8]) -> Art {
    let own = bare(b);
    let mut d = Desk::new(b);
    let mut pen = BLANK;
    let mut i = 0;
    while let Some(&c) = own.get(i) {
        let rest = &own[i..];
        i += 1;
        if rest.starts_with(b"@X")
            && let Some(v) = rest.get(2..4).and_then(hex)
        {
            pen.fore = INKS[SWAPPED[v & 15]];
            pen.back = INKS[SWAPPED[v >> 4]];
            i += 3;
            continue;
        }
        if rest.starts_with(b"@CLS@") {
            i += 4;
            d.art.cells.clear();
            (d.at, d.last) = ((0, 0), 0);
            continue;
        }
        if let Some(to) = rest.strip_prefix(b"@POS:")
            && let Some(n) = to.iter().take(4).position(|c| *c == b'@')
            && let Some(x) = std::str::from_utf8(&to[..n])
                .ok()
                .and_then(|n| n.parse().ok())
        {
            let x: usize = x;
            d.at.0 = x.saturating_sub(1).min(d.art.wide - 1);
            i += 5 + n;
            continue;
        }
        match c {
            0x1A => break,
            b'\n' => d.at.1 += 1,
            b'\r' => d.at.0 = 0,
            _ => {
                pen.c = c;
                if !d.put(pen) {
                    break;
                }
            }
        }
    }
    d.done()
}

fn xbin(b: &[u8]) -> Option<Art> {
    let head = b.get(5..11)?;
    let wide = usize::from(u16::from_le_bytes([head[0], head[1]]));
    let high = usize::from(u16::from_le_bytes([head[2], head[3]]));
    let (tall, flags) = (usize::from(head[4]), head[5]);
    if wide == 0 || high == 0 || tall == 0 || tall > 32 {
        return None;
    }
    let mut rest = &b[11..];
    let mut inks = inks(&[]);
    if flags & 1 != 0 {
        let own;
        (own, rest) = rest.split_at_checked(48)?;
        inks = self::inks(own);
    }
    let mut font = None;
    if flags & 2 != 0 {
        let many = if flags & 16 != 0 { 512 } else { 256 };
        let own;
        (own, rest) = rest.split_at_checked(many * tall)?;
        font = Some((tall, own.to_vec()));
    }
    let bright = flags & 8 != 0;
    let many = wide * high;
    let mut art = Art {
        wide,
        font,
        ..Art::default()
    };
    if let Some(s) = sauce(b) {
        [art.title, art.author, art.group] = s.words;
    }
    let mut put = |c: u8, a: u8| {
        let mask = if bright { 15 } else { 7 };
        art.cells.push(Cell {
            c,
            fore: inks[usize::from(a & 15)],
            back: inks[usize::from(a >> 4 & mask)],
        });
    };
    let mut left = many;
    if flags & 4 == 0 {
        for [c, a] in rest.as_chunks::<2>().0.iter().take(many) {
            put(*c, *a);
        }
    } else {
        let mut all = rest.iter().copied();
        let mut go = || -> Option<()> {
            while left > 0 {
                let n = all.next()?;
                let (same, count) = (n >> 6, usize::from(n & 63) + 1);
                let count = count.min(left);
                left -= count;
                match same {
                    0 => {
                        for _ in 0..count {
                            put(all.next()?, all.next()?);
                        }
                    }
                    1 => {
                        let c = all.next()?;
                        for _ in 0..count {
                            put(c, all.next()?);
                        }
                    }
                    2 => {
                        let a = all.next()?;
                        for _ in 0..count {
                            put(all.next()?, a);
                        }
                    }
                    _ => {
                        let (c, a) = (all.next()?, all.next()?);
                        for _ in 0..count {
                            put(c, a);
                        }
                    }
                }
            }
            Some(())
        };
        go();
    }
    if art.cells.is_empty() {
        return None;
    }
    art.cells.resize(many, BLANK);
    Some(art)
}

/// 表格线每一边几条：上、右、下、左；从 0xB3 数起。
const LINES: [[u8; 4]; 40] = [
    [1, 0, 1, 0],
    [1, 0, 1, 1],
    [1, 0, 1, 2],
    [2, 0, 2, 1],
    [0, 0, 2, 1],
    [0, 0, 1, 2],
    [2, 0, 2, 2],
    [2, 0, 2, 0],
    [0, 0, 2, 2],
    [2, 0, 0, 2],
    [2, 0, 0, 1],
    [1, 0, 0, 2],
    [0, 0, 1, 1],
    [1, 1, 0, 0],
    [1, 1, 0, 1],
    [0, 1, 1, 1],
    [1, 1, 1, 0],
    [0, 1, 0, 1],
    [1, 1, 1, 1],
    [1, 2, 1, 0],
    [2, 1, 2, 0],
    [2, 2, 0, 0],
    [0, 2, 2, 0],
    [2, 2, 0, 2],
    [0, 2, 2, 2],
    [2, 2, 2, 0],
    [0, 2, 0, 2],
    [2, 2, 2, 2],
    [1, 2, 0, 2],
    [2, 1, 0, 1],
    [0, 2, 1, 2],
    [0, 1, 2, 1],
    [2, 1, 0, 0],
    [1, 2, 0, 0],
    [0, 2, 1, 0],
    [0, 1, 2, 0],
    [2, 1, 2, 1],
    [1, 2, 1, 2],
    [1, 0, 0, 1],
    [0, 1, 1, 0],
];

/// 一格里的一块：左、上、宽、高，都是占一格的几分之几。
type Block = [f32; 4];

/// 方块和表格线拆成几块；`None` 是普通的字。
fn blocks(c: u8) -> Option<Vec<Block>> {
    Some(match c {
        0 | 0x20 | 0xFF => Vec::new(),
        0xDB => vec![[0.0, 0.0, 1.0, 1.0]],
        0xDC => vec![[0.0, 0.5, 1.0, 0.5]],
        0xDD => vec![[0.0, 0.0, 0.5, 1.0]],
        0xDE => vec![[0.5, 0.0, 0.5, 1.0]],
        0xDF => vec![[0.0, 0.0, 1.0, 0.5]],
        0xFE => vec![[0.25, 0.3125, 0.5, 0.375]],
        0xB3..=0xDA => {
            let [up, right, down, left] = LINES[usize::from(c - 0xB3)];
            // 线宽一点，两条线隔一点。
            let (thin, low) = (1.0 / 8.0, 1.0 / 16.0);
            let (x, y) = (0.5 - thin / 2.0, 0.5 - low / 2.0);
            let mut out = Vec::new();
            for (n, a, b) in [(up, 0.0, 0.5 + low * 1.5), (down, 0.5 - low * 1.5, 1.0)] {
                let at: &[f32] = match n {
                    0 => &[],
                    1 => &[0.0],
                    _ => &[-thin, thin],
                };
                out.extend(at.iter().map(|d| [x + d, a, thin, b - a]));
            }
            for (n, a, b) in [
                (left, 0.0, 0.5 + thin * 1.5),
                (right, 0.5 - thin * 1.5, 1.0),
            ] {
                let at: &[f32] = match n {
                    0 => &[],
                    1 => &[0.0],
                    _ => &[-low, low],
                };
                out.extend(at.iter().map(|d| [a, y + d, b - a, low]));
            }
            out
        }
        _ => return None,
    })
}

impl Art {
    fn high(&self) -> usize {
        self.cells.len() / self.wide
    }

    /// 自带字体的：一点一点画成图。
    fn dots(&self, rows: &[Cell], tall: usize, font: &[u8]) -> Option<Image> {
        let (w, h) = (self.wide * 8, rows.len() / self.wide * tall);
        let mut out = vec![0u8; w * h * 4];
        for (i, cell) in rows.iter().enumerate() {
            let (x, y) = (i % self.wide * 8, i / self.wide * tall);
            let own = font.get(usize::from(cell.c) * tall..)?;
            for (r, bits) in own.iter().take(tall).enumerate() {
                for k in 0..8 {
                    let c = if bits & (0x80 >> k) != 0 {
                        cell.fore
                    } else {
                        cell.back
                    };
                    let at = ((y + r) * w + x + k) * 4;
                    out[at..at + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        }
        Image::from_rgba(w as u32, h as u32, out)
    }
}

impl Pages for Art {
    fn count(&self) -> u32 {
        self.high().div_ceil(ROWS) as u32
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let rows = (self.high() - n as usize * ROWS).min(ROWS);
        let tall = self
            .font
            .as_ref()
            .map_or(CELL.1, |f| f.0 as f32 * CELL.0 / 8.0);
        (self.wide as f32 * CELL.0, rows as f32 * tall)
    }

    fn has_text(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        let (wide, high) = (self.wide, self.high());
        tf!("字符画，{wide} 列 {high} 行", wide, high)
    }

    fn raw(&self, n: u32) -> Option<String> {
        let rows = self.cells.chunks(self.wide).skip(n as usize * ROWS);
        let own = rows.take(ROWS).map(|r| {
            let b: Vec<u8> = r.iter().map(|c| c.c).collect();
            Charset::Cp437.decode(&b).trim_end().to_owned()
        });
        Some(own.collect::<Vec<_>>().join("\n"))
    }

    fn draw(&self, n: u32, _: &CancelToken) -> Result<Sheet> {
        let size = self.size(n);
        let mut s = Sheet::new(size);
        s.back = [0, 0, 0, 255];
        let from = n as usize * ROWS * self.wide;
        let to = (from + ROWS * self.wide).min(self.cells.len());
        let rows = &self.cells[from..to];
        if let Some((tall, font)) = &self.font {
            let own = self.dots(rows, *tall, font);
            let own = own.map(|p| picture(&Arc::new(p), 0.0, 0.0, size.0, size.1));
            s.marks.extend(own);
            return Ok(s);
        }
        let mut rect = |x: f32, y: f32, w: f32, h: f32, c: [u8; 3]| {
            let color = [c[0], c[1], c[2], 255];
            s.marks.push(Mark::Rect { x, y, w, h, color });
        };
        // 先铺底色：一行里连着的同一种颜色画成一块。
        for (y, row) in rows.chunks(self.wide).enumerate() {
            let mut x = 0;
            for run in row.chunk_by(|a, b| a.back == b.back) {
                if run[0].back != [0; 3] {
                    let (at, wide) = (x as f32 * CELL.0, run.len() as f32 * CELL.0);
                    rect(at, y as f32 * CELL.1, wide, CELL.1, run[0].back);
                }
                x += run.len();
            }
            let mut x = 0;
            for run in row.chunk_by(|a, b| a == b) {
                let (at, top) = (x as f32 * CELL.0, y as f32 * CELL.1);
                x += run.len();
                let c = run[0];
                // 阴影：前景和底色掺着。
                if let 0xB0..=0xB2 = c.c {
                    let k = u16::from(c.c - 0xAF);
                    let mix = |i: usize| {
                        ((u16::from(c.fore[i]) * k + u16::from(c.back[i]) * (4 - k)) / 4) as u8
                    };
                    let own = [mix(0), mix(1), mix(2)];
                    rect(at, top, run.len() as f32 * CELL.0, CELL.1, own);
                    continue;
                }
                for [bx, by, bw, bh] in blocks(c.c).into_iter().flatten() {
                    // 横着铺满的连成一条，缩放时不会露出缝。
                    let whole = bw >= 1.0;
                    let times = if whole { 1 } else { run.len() };
                    let w = if whole { run.len() as f32 } else { bw } * CELL.0;
                    for k in 0..times {
                        let left = at + (k as f32 + bx) * CELL.0;
                        rect(left, top + by * CELL.1, w, bh * CELL.1, c.fore);
                    }
                }
            }
        }
        // 再写字。同一个字只排一次。
        let look = Look::mono(10.4).color([255, 255, 255, 255]);
        let mut known: HashMap<u8, Line> = HashMap::new();
        for (i, cell) in rows.iter().enumerate() {
            if matches!(cell.c, 0xB0..=0xB2) || blocks(cell.c).is_some() {
                continue;
            }
            let l = known.entry(cell.c).or_insert_with(|| {
                let own = Charset::Cp437.decode(&[cell.c]).into_owned();
                setter().plain(&own, &look)
            });
            let (x, y) = (i % self.wide, i / self.wide);
            let left = x as f32 * CELL.0 + (CELL.0 - l.width) / 2.0;
            let base = y as f32 * CELL.1 + 9.4;
            for mut m in shifted(l.marks.clone(), left, base) {
                if let Mark::Glyphs(g) = &mut m {
                    g.color = [cell.fore[0], cell.fore[1], cell.fore[2], 255];
                    s.marks.push(m);
                }
            }
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pens_and_moves() {
        let mut b =
            b"\x1b[1;31mA\x1b[0;44m\xDB\x1b[5CB\r\n\x1b[2;3H\x1b[38;5;196mC\x1b[1;1;2;3tD\x1a"
                .to_vec();
        let art = ansi(&b);
        assert_eq!((art.wide, art.high()), (80, 2));
        assert_eq!((art.cells[0].c, art.cells[0].fore), (b'A', INKS[9]));
        assert_eq!((art.cells[1].back, art.cells[7].c), (INKS[4], b'B'));
        assert_eq!(art.cells[82].fore, [255, 0, 0]);
        assert_eq!((art.cells[83].c, art.cells[83].fore), (b'D', [1, 2, 3]));
        // 说明里写着四十列、背景可以用亮色。
        let mut s = b"SAUCE00".to_vec();
        s.extend(format!("{:35}{:20}{:20}20200101", "Title", "Me", "Us").as_bytes());
        s.extend([0, 0, 0, 0, 1, 1, 40, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        s.resize(128, 0);
        b.splice(0..0, *b"\x1b[5;41mZ\x1b[0m");
        b.extend(s);
        let art = ansi(&b);
        assert_eq!((art.wide, &*art.title, &*art.author), (40, "Title", "Me"));
        assert_eq!(art.cells[0].back, INKS[9]);
        let source = Arc::new(Source::from_vec("a.ans", b));
        assert_eq!(open(&source, "ans").unwrap().page_count(), 1);
        let s = art.draw(0, &CancelToken::default()).unwrap();
        assert!(s.marks.len() > 5 && art.raw(0).unwrap().starts_with("ZA█"));
    }

    #[test]
    fn xbin_runs() {
        let mut b = b"XBIN\x1A\x04\0\x02\0\x10\x0C".to_vec();
        b.extend([
            0xC2, b'x', 0x1F, 0x00, b'y', 0xF0, 0x41, b'a', 1, 2, 0x81, 3, b'b', b'c',
        ]);
        let art = xbin(&b).unwrap();
        let text: Vec<u8> = art.cells.iter().map(|c| c.c).collect();
        assert_eq!(text, b"xxxyaabc");
        assert_eq!((art.cells[0].fore, art.cells[0].back), (INKS[15], INKS[4]));
        assert_eq!(art.cells[3].back, INKS[15]);
        let mut own = b"XBIN\x1A\x01\0\x01\0\x02\x02".to_vec();
        own.extend([0x80; 512]);
        own.extend([5, 7]);
        let art = xbin(&own).unwrap();
        let s = art.draw(0, &CancelToken::default()).unwrap();
        assert!(matches!(&s.marks[..], [Mark::Op(_)]));
        for n in 0..b.len() {
            xbin(&b[..n]);
        }
    }

    #[test]
    fn other_painters() {
        let text = |a: &Art| -> Vec<u8> { a.cells.iter().map(|c| c.c).collect() };
        // 蓝底白字：DOS 的 1 号是蓝。
        let mut b = vec![1; 1 + 192];
        for (i, v) in b[1..].iter_mut().enumerate() {
            *v = if i / 3 == 1 { 21 } else { 0 };
        }
        b.extend([0x80; 4096]);
        b.extend([b'a', 0x1F, b'b', 0x1F]);
        assert!(is(&b, "adf") && !is(b"DOS\0", "adf"));
        let art = artworx(&b).unwrap();
        assert_eq!(
            (art.wide, art.cells.len(), art.cells[1].back),
            (80, 80, [85; 3])
        );
        assert!(art.font.is_some());

        let mut b = b"\x041.4\0\0\0\0\x02\0\0\0".to_vec();
        b.extend([1, 0, 4, 0, b'x', 7, b'y', 0x70]);
        b.extend([0; 4096]);
        b.extend([63; 48]);
        assert!(is(&b, "idf") && !is(b"BOARD_FILE 3.0", "idf"));
        let art = ice_draw(&b).unwrap();
        assert_eq!((art.wide, &*text(&art)), (3, &b"xxxxy "[..]));
        assert_eq!(art.cells[0].fore, [255; 3]);

        let mut b = TUNDRA.to_vec();
        b.extend([1, 0, 0, 0, 1, 0, 0, 0, 2]);
        b.extend([6, b'q', 0, 1, 2, 3, 0, 4, 5, 6, b'r', 2, b's', 0, 9, 9, 9]);
        let art = tundra(&b);
        assert_eq!(art.cells.len(), 160);
        assert_eq!(
            (art.cells[82].fore, art.cells[83].back),
            ([1, 2, 3], [4, 5, 6])
        );
        assert_eq!((art.cells[84].c, art.cells[84].fore), (b's', [9; 3]));

        let b = b"@CLS@@X1Fab@POS:5@c\r\n@X07d@home\x1Azz";
        assert!(is(b, "pcb") && !is(b"PCB[\"\" 1 2]", "pcb"));
        let art = pcboard(b);
        assert_eq!(&text(&art)[..5], b"ab  c");
        assert_eq!((art.cells[0].fore, art.cells[0].back), (INKS[15], INKS[4]));
        assert_eq!(&text(&art)[80..86], b"d@home");

        // 一行几个字写在末尾：类里的号乘二。
        let mut b = vec![b'k', 7, b'l', 7, b'm', 7, b'n', 7, 0x1A];
        assert!(!is(&b, "bin"));
        let mut s = b"SAUCE00".to_vec();
        s.resize(128, 0);
        s[94..96].copy_from_slice(&[5, 1]);
        b.extend(s);
        assert!(is(&b, "bin"));
        let art = plain(&b).unwrap();
        assert_eq!((art.wide, &*text(&art)), (2, &b"klmn"[..]));
    }

    #[test]
    fn lines_meet() {
        // ┼ 四边都到头，╗ 只到左边和下面。
        let ends = |c: u8| {
            let all = blocks(c).unwrap();
            let any = |f: &dyn Fn(&Block) -> bool| all.iter().any(f);
            [
                any(&|b| b[1] == 0.0),
                any(&|b| b[0] + b[2] == 1.0),
                any(&|b| b[1] + b[3] == 1.0),
                any(&|b| b[0] == 0.0),
            ]
        };
        assert_eq!(ends(0xC5), [true; 4]);
        assert_eq!(ends(0xBB), [false, false, true, true]);
        assert_eq!(ends(0xDA), [false, true, true, false]);
    }
}
