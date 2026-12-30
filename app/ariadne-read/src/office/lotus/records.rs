//! 1-2-3 第 1、2 版定下的写法，和照着它写的：Symphony、Quattro Pro 的 DOS 版和早期 Windows 版、
//! Microsoft Works。格子的记录都是同一套号码，格子的位置和样子各写各的。

use std::sync::Arc;

use specular_core::Source;

use super::super::grid::Value;
use super::super::old::{f64_at, i16_at, u8_at, u16_at, u32_at};
use super::super::records::Charset;
use super::tokens::{self, Grammar, Home};
use super::{Board, Line, Look, MOST_SHEETS, Read, Records, Side, chars_wide, code_of, phrase};
use super::{prefix, tail, words};

#[derive(Clone, Copy, PartialEq)]
enum Maker {
    /// 1-2-3 和 Symphony。
    Lotus,
    /// Works 的 DOS 版。
    WorksDos,
    Works,
    /// Quattro Pro 的 DOS 版：第 1 到 4 版写 `.wq1`，第 5 版写 `.wq2`。
    QuattroOne,
    QuattroTwo,
    QuattroWindows,
}

impl Maker {
    /// 格子的位置写成一个字节的列、一个字节的表、两个字节的行，后面两个字节是样子。
    fn new_place(self) -> bool {
        matches!(
            self,
            Maker::Works | Maker::QuattroTwo | Maker::QuattroWindows
        )
    }
}

#[derive(Clone, Default)]
struct Font {
    name: Arc<str>,
    /// 半点。
    size: u16,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

impl Font {
    fn on(&self, look: &mut Look) {
        look.font = Arc::clone(&self.name);
        look.size = self.size;
        look.bold = self.bold;
        look.italic = self.italic;
        look.underline = self.underline;
        look.strike = self.strike;
    }
}

/// Quattro Pro 的十六种颜色。
pub(super) const COLORS: [[u8; 3]; 16] = [
    [255, 255, 255],
    [192, 192, 192],
    [128, 128, 128],
    [0, 0, 0],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [0, 255, 255],
    [255, 0, 255],
    [255, 255, 0],
    [128, 0, 128],
    [0, 0, 128],
    [128, 128, 0],
    [0, 128, 0],
    [128, 0, 0],
    [0, 128, 128],
];

/// 两种颜色混在一起，`part` 是第一种占多少。
pub(super) fn mix(a: [u8; 3], b: [u8; 3], part: f64) -> [u8; 3] {
    let one = |i: usize| (f64::from(a[i]) * part + f64::from(b[i]) * (1.0 - part)).round() as u8;
    [one(0), one(1), one(2)]
}

/// Quattro Pro for Windows 的数字格式。
fn quattro_code(b: u8, own: &dyn Fn(u8) -> Option<String>) -> String {
    let (n, t) = (b & 0xF, tail(b & 0xF));
    match (b >> 4) & 7 {
        0 | 6 => special(n).to_owned(),
        1 => format!("0{t}"),
        2 => format!("0{t}E+00"),
        3 => format!("\"$\"#,##0{t}_);(\"$\"#,##0{t})"),
        4 => format!("0{t}%"),
        5 => format!("#,##0{t}_);(#,##0{t})"),
        _ => own(n).unwrap_or_default(),
    }
}

/// 不带小数位数的那些。
pub(super) fn special(n: u8) -> &'static str {
    match n {
        4 => ";;;",
        5 => "d-mmm-yy",
        6 => "d-mmm",
        7 => "mmm-yy",
        8 => "m/d/yy",
        9 => "m/d",
        10 => "h:mm:ss AM/PM",
        11 => "h:mm AM/PM",
        12 => "h:mm:ss",
        13 => "h:mm",
        14 => "yy",
        15 => "mmm",
        _ => "",
    }
}

/// 自己定义的格式：开头的 `N` 是数、`T` 是日期，后面和 Excel 的写法差不多。
pub(super) fn made(text: &str) -> Option<String> {
    let mut c = text.chars();
    let kind = c.next()?.to_ascii_uppercase();
    let rest = c.as_str();
    if !matches!(kind, 'N' | 'T') || rest.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut i = rest.chars().peekable();
    while let Some(c) = i.next() {
        match c {
            // 引号里的字、反斜杠后的一个字原样写。
            '\'' | '"' => {
                out.push('"');
                out.extend(i.by_ref().take_while(|x| *x != c));
                out.push('"');
            }
            '\\' => {
                out.push('\\');
                out.extend(i.next());
            }
            '9' if kind == 'N' => out.push('#'),
            // 日期：几个字母表示写几位。
            'D' | 'd' | 'M' | 'm' | 'Y' | 'y' | 'H' | 'h' | 'S' | 's' if kind == 'T' => {
                out.push(c.to_ascii_lowercase());
            }
            // 分钟在这里写成 `Mo` 和 `Mi`。
            'O' | 'o' | 'I' | 'i' if kind == 'T' => {}
            c => out.push(c),
        }
    }
    Some(out)
}

/// Works 的日期、时间。
fn works_code(b: u8, digits: u8) -> String {
    let t = tail(digits);
    match b & 0xF {
        0 => format!("0{t}"),
        1 => format!("0{t}E+00"),
        2 => format!("\"$\"#,##0{t}_);(\"$\"#,##0{t})"),
        3 => format!("0{t}%"),
        4 => format!("#,##0{t}"),
        5 => match b >> 5 {
            1 => "\"TRUE\";\"TRUE\";\"FALSE\"",
            2 => "h:mm AM/PM",
            3 => "h:mm:ss AM/PM",
            4 => "h:mm",
            5 => "h:mm:ss",
            _ => "",
        }
        .to_owned(),
        6 => match b >> 5 {
            0 => "m/d/yyyy",
            1 => "d mmmm yyyy",
            2 => "m/yyyy",
            3 => "mmmm yyyy",
            4 => "m/d",
            5 => "d mmmm",
            7 => "mmmm",
            _ => "m/d/yy",
        }
        .to_owned(),
        12 => "# ?/?".to_owned(),
        13 => format!("\"$\"#,##0{t}_);[Red](\"$\"#,##0{t})"),
        _ => String::new(),
    }
}

/// 四个字节的数，和 Excel 的一样：末两位是记号，一位除以一百，一位是整数。
pub(super) fn short(v: u32) -> f64 {
    let n = if v & 2 != 0 {
        f64::from(v as i32 >> 2)
    } else {
        f64::from_bits(u64::from(v & !3) << 32)
    };
    if v & 1 != 0 { n / 100.0 } else { n }
}

struct Work {
    maker: Maker,
    set: Charset,
    /// 数字没写格式时用的。
    usual: u8,
    fonts: Vec<Font>,
    looks: Vec<Look>,
    /// 自己定义的数字格式。
    codes: Vec<(u16, String)>,
    boards: Vec<Board>,
    /// 正在读第几张。
    sheet: usize,
    /// 刚才那一格；公式的结果、样子写在后面。
    last: Option<(usize, u32, u32)>,
    pictures: usize,
    /// 有颜色没显示出来。
    faded: bool,
    /// 一张表最多几行，公式里差几行要按它绕回来。
    tall: u32,
    /// Works 的数据库：一行一条记录，字段的名字摆在最上面一行。
    base: bool,
}

/// 一格写在哪儿、什么样子，内容从第几个字节起。
struct Place {
    sheet: usize,
    at: (u32, u32),
    look: Look,
    from: usize,
}

impl Work {
    fn board(&mut self, n: usize) -> &mut Board {
        let n = n.min(MOST_SHEETS);
        if self.boards.len() <= n {
            self.boards.resize_with(n + 1, Board::default);
        }
        &mut self.boards[n]
    }

    fn place(&self, b: &[u8]) -> Option<Place> {
        if self.maker.new_place() {
            let (col, sheet, row) = (b.first()?, b.get(1)?, u16_at(b, 2)?);
            let id = usize::from(u16_at(b, 4)?);
            let look = match self.maker {
                // Works 从 0 数起，Quattro 从 1 数起、低三位另有用处。
                Maker::Works => self.looks.get(id),
                _ => (id >> 3).checked_sub(1).and_then(|i| self.looks.get(i)),
            };
            return Some(Place {
                sheet: usize::from(*sheet),
                at: (u32::from(row) + u32::from(self.base), u32::from(*col)),
                look: look.cloned().unwrap_or_default(),
                from: 6,
            });
        }
        let (code, col, row) = (*b.first()?, u16_at(b, 1)?, u16_at(b, 3)?);
        Some(Place {
            sheet: 0,
            at: (u32::from(row) + u32::from(self.base), u32::from(col & 0xFF)),
            look: Look {
                code: code_of(code, self.usual),
                ..Look::default()
            },
            from: 5,
        })
    }

    /// 字：前面有没有对齐的记号，是写到 0 为止还是先写长度，各家不一样。
    fn label(&self, b: &[u8], mark: bool) -> (Option<Side>, String) {
        let known = |c: u8| matches!(c, b'\'' | b'"' | b'^' | b'\\' | b'|');
        let (side, rest) = match b.split_first() {
            Some((&c, rest)) if mark && (known(c) || self.maker == Maker::QuattroWindows) => {
                (prefix(c), rest)
            }
            _ => (Some(Side::General), b),
        };
        let dos = matches!(self.maker, Maker::QuattroOne | Maker::QuattroTwo);
        let rest = match rest.split_first() {
            // 长度正好对得上，就是先写长度的。
            Some((&n, s)) if dos && usize::from(n) <= s.len() && s.len() <= usize::from(n) + 1 => {
                &s[..usize::from(n)]
            }
            _ => rest,
        };
        (
            side,
            self.set
                .text(rest)
                .replace("\r\n", "\n")
                .replace('\r', "\n"),
        )
    }

    fn cell(&mut self, kind: u16, b: &[u8]) -> Option<()> {
        let mut p = self.place(b)?;
        let body = b.get(p.from..)?;
        let value = match kind {
            0x0C => Value::Blank,
            0x0D => Value::Number(f64::from(i16_at(body, 0)?)),
            0x0E => Value::Number(f64_at(body, 0)?),
            0x0F => {
                let (side, text) = self.label(body, true);
                // 只给打印机看的，不显示。
                let side = side?;
                if p.look.across == Side::General {
                    p.look.across = side;
                }
                p.look.code.clear();
                phrase(&text)
            }
            0x545B => Value::Number(short(u32_at(body, 0)?)),
            _ => {
                let result = f64_at(body, 0)?;
                let home = Home {
                    sheet: p.sheet as u32,
                    row: p.at.0,
                    col: p.at.1,
                };
                let set = self.set;
                let words = move |b: &[u8]| set.text(b);
                let rest = body.get(8..)?;
                let text = match self.maker {
                    Maker::QuattroWindows | Maker::QuattroTwo => {
                        let long = usize::from(u16_at(rest, 2)?);
                        let all = rest.get(4..)?;
                        // 长度说的是记号有多长，引用在它后面。
                        (long <= all.len())
                            .then(|| tokens::listed(all, false, home, &words))
                            .flatten()
                    }
                    _ => {
                        let long = usize::from(u16_at(rest, 0)?);
                        (rest.get(2..(2 + long).min(rest.len())))
                            .and_then(|t| tokens::text(t, Grammar::One(self.tall), home, &words))
                    }
                };
                self.last = Some((p.sheet, p.at.0, p.at.1));
                self.board(p.sheet)
                    .formula(p.at, p.look, Some(result), text);
                return Some(());
            }
        };
        self.last = Some((p.sheet, p.at.0, p.at.1));
        self.board(p.sheet).put(p.at, p.look, value);
        Some(())
    }

    /// Quattro Pro for Windows 的一种样子。
    fn quattro_look(&self, b: &[u8]) -> Look {
        let get = |i: usize| b.get(i).copied().unwrap_or(0);
        let wide = b.len() >= 12;
        let mut look = Look::default();
        if get(0) != 0xFF {
            look.code = quattro_code(get(0), &|n| {
                let found = self.codes.iter().find(|c| c.0 == u16::from(n))?;
                made(&found.1)
            });
        }
        look.across = match get(1) & 7 {
            1 => Side::Left,
            2 => Side::Center,
            3 => Side::Right,
            4 => Side::Justify,
            6 => Side::Span,
            _ => Side::General,
        };
        if wide {
            look.down = (get(1) >> 3) & 3;
            look.wrap = get(1) & 0x80 != 0;
            look.turn = if get(1) & 0x20 != 0 { 90 } else { 0 };
        }
        let color = |i: u8| COLORS[usize::from(i & 0xF)];
        let (back, front) = (color(get(2) >> 4), color(get(2)));
        let part = [0.0, 6.0, 3.0, 1.0, 2.0, 5.0, 4.0]
            .get(usize::from(get(3) & 7))
            .copied()
            .unwrap_or(0.0);
        let fill = mix(front, back, part / 6.0);
        look.fill = (fill != [255, 255, 255]).then_some(fill);
        let ink = color(get(3) >> 4);
        look.ink = (ink != [0, 0, 0]).then_some(ink);
        if let Some(f) = (usize::from(get(4)).checked_sub(1)).and_then(|i| self.fonts.get(i)) {
            f.on(&mut look);
        }
        for (i, e) in look.edges.iter_mut().enumerate() {
            *e = match (get(5) >> (2 * i)) & 3 {
                1 => Line::Thin,
                2 => Line::Double,
                3 => Line::Thick,
                _ => Line::None,
            };
        }
        look
    }

    /// Works 的一种样子。
    fn works_look(&mut self, b: &[u8]) -> Option<Look> {
        let (a, c) = (*b.first()?, *b.get(1)?);
        let lines = u16_at(b, 2)?;
        let mut look = Look {
            code: works_code(a, (a >> 5) + if c & 1 != 0 { 8 } else { 0 }),
            across: match (c >> 2) & 7 {
                1 | 4 => Side::Left,
                2 | 5 => Side::Center,
                3 => Side::Right,
                _ => Side::General,
            },
            wrap: c & 0x20 != 0,
            ..Look::default()
        };
        if let Some(f) = self.fonts.get(usize::from(u16_at(b, 4)?)) {
            f.on(&mut look);
        }
        for (i, e) in look.edges.iter_mut().enumerate() {
            *e = match (lines >> (4 * i)) & 0xF {
                0 => Line::None,
                1 => Line::Thin,
                2 | 7 => Line::Thick,
                3 | 6 => Line::Dotted,
                4 => Line::Dashed,
                5 => Line::Double,
                _ => Line::Thin,
            };
        }
        self.faded |= u16_at(b, 6).is_some_and(|v| v & 0xF != 0);
        Some(look)
    }

    /// Works 的 DOS 版：样子跟在格子后面。
    fn after(&mut self, b: &[u8]) -> Option<()> {
        let (a, c) = (*b.first()?, *b.get(1)?);
        let (sheet, row, col) = self.last?;
        let (look, _) = self.board(sheet).cells.get_mut(&(row, col))?;
        look.bold = c & 0x20 != 0;
        look.underline = c & 0x40 != 0;
        look.italic = a & 0x10 != 0;
        match c & 3 {
            1 => look.across = Side::Left,
            2 => look.across = Side::Center,
            3 => look.across = Side::Right,
            _ => {}
        }
        let which = (c >> 2) & 7;
        let code = match a >> 5 {
            5 => match which {
                2 => "h:mm AM/PM",
                3 => "h:mm:ss AM/PM",
                4 => "h:mm",
                5 => "h:mm:ss",
                _ => return Some(()),
            },
            6 => match which {
                0 => "m/d/yy",
                1 => "mmmm d, yyyy",
                2 => "m/yy",
                3 => "mmmm yyyy",
                4 => "m/d",
                5 => "mmmm d",
                6 => "m",
                _ => "mmmm",
            },
            _ => return Some(()),
        };
        look.code = code.to_owned();
        Some(())
    }

    fn one(&mut self, kind: u16, b: &[u8]) -> Option<()> {
        let quattro = self.maker == Maker::QuattroWindows;
        let sheet = self.sheet;
        match kind {
            0x0C..=0x10 | 0x545B => self.cell(kind, b)?,
            // 公式算出来是一段字。
            0x33 => {
                let p = self.place(b)?;
                let (_, text) = self.label(b.get(p.from..)?, quattro);
                self.board(p.sheet).answer(p.at, &text);
            }
            // 一个窗口里的默认格式、默认列宽；第二个窗口只是同一张表换个地方看。
            0x07 if !quattro && self.usual == 0xFF => {
                self.usual = *b.get(4)?;
                let wide = u16_at(b, 6)?;
                if (1..=240).contains(&wide) {
                    self.board(sheet).width = Some(chars_wide(f64::from(wide)));
                }
            }
            0x08 if !quattro => {
                let (col, wide) = (u16_at(b, 0)?, *b.get(2)?);
                let points = chars_wide(f64::from(wide));
                self.board(sheet).widths.insert(u32::from(col), points);
            }
            0x64 if !quattro => {
                for (i, x) in b.iter().take(32).enumerate() {
                    for bit in (0..8).filter(|k| x >> k & 1 != 0) {
                        self.board(sheet).widths.insert(i as u32 * 8 + bit, 0.0);
                    }
                }
            }
            0x546B | 0x5465 => {
                let (n, size) = (u16_at(b, 0)?, u16_at(b, 2)? & 0x7FFF);
                // 二十分之一点；和 0x08 里的字数对得上。
                let size = f64::from(size) / 20.0;
                let head = u32::from(self.base);
                let (n, b) = (u32::from(n), self.board(sheet));
                if kind == 0x546B {
                    b.widths.insert(n, size);
                } else {
                    b.heights.insert(n + head, size);
                }
            }
            0x5402 => self.after(b)?,
            // 字段的名字。
            0x0B if self.base => {
                let name = b.get(..16)?.split(|c| *c == 0).next()?;
                let look = Look {
                    bold: true,
                    ..Look::default()
                };
                let (col, name) = (u32::from(u16_at(b, 16)?), phrase(&self.set.text(name)));
                let b = self.board(sheet);
                b.head = true;
                b.put((0, col), look, name);
            }
            0x5456 => {
                let flags = *b.first()?;
                let end = b.len().checked_sub(4)?;
                self.fonts.push(Font {
                    name: self.set.text(b.get(2..end)?).trim().into(),
                    size: u16_at(b, b.len() - 2)?.clamp(2, 200),
                    bold: flags & 1 != 0,
                    italic: flags & 2 != 0,
                    underline: flags & 4 != 0,
                    strike: flags & 8 != 0,
                });
                self.faded |= flags >> 4 > 1;
            }
            0x545A => {
                let look = self.works_look(b).unwrap_or_default();
                self.looks.push(look);
            }
            _ if quattro => self.windows(kind, b)?,
            _ => {}
        }
        Some(())
    }

    /// 只有 Quattro Pro for Windows 才有的。
    fn windows(&mut self, kind: u16, b: &[u8]) -> Option<()> {
        let sheet = self.sheet;
        let size = |v: u16| f64::from(v & 0x7FFF) / 20.0;
        match kind {
            0xCA => {
                self.sheet = usize::from(u8_at(b, 0)?);
                self.board(usize::from(b[0]));
            }
            0xCC => {
                let name = self.set.text(b);
                self.board(sheet).name = name;
            }
            0xCE => {
                let look = self.quattro_look(b);
                self.looks.push(look);
            }
            0xCF => {
                let flags = u16_at(b, 2)?;
                self.fonts.push(Font {
                    name: self.set.text(b.get(4..)?).trim().into(),
                    size: u16_at(b, 0)?.clamp(1, 200) * 2,
                    bold: flags & 1 != 0,
                    italic: flags & 2 != 0,
                    underline: flags & 4 != 0,
                    strike: flags & 0x20 != 0,
                });
            }
            0xE6 => self.codes.push((u16_at(b, 0)?, self.set.text(b.get(2..)?))),
            0xD8 => {
                let (n, w) = (u32::from(u16_at(b, 0)?), size(u16_at(b, 2)?));
                self.board(sheet).widths.insert(n, w);
            }
            0xD6 => {
                let (n, h) = (u32::from(u16_at(b, 0)?), size(u16_at(b, 2)?));
                self.board(sheet).heights.insert(n, h);
            }
            0x105 => {
                let (a, z, h) = (u16_at(b, 0)?, u16_at(b, 2)?, size(u16_at(b, 4)?));
                for n in a..=z.min(a.saturating_add(8192)) {
                    self.board(sheet).heights.insert(u32::from(n), h);
                }
            }
            0xD4 => self.board(sheet).width = Some(size(u16_at(b, 0)?)),
            0xD2 => self.board(sheet).height = Some(size(u16_at(b, 0)?)),
            0x321 => self.pictures += 1,
            _ => {}
        }
        Some(())
    }
}

/// 文件里的字拿一些出来，好猜编码。
fn sample(b: &[u8], maker: Maker) -> Vec<u8> {
    let mut out = Vec::new();
    let from = if maker.new_place() { 6 } else { 5 };
    for (kind, body) in Records::new(b, false) {
        if let (0x0F | 0x33, Some(s)) = (kind, body.get(from..)) {
            if !s.is_ascii() {
                out.extend(s.iter().filter(|c| **c >= b' '));
                out.push(b'\n');
            }
            if out.len() > 1 << 16 {
                break;
            }
        }
    }
    out
}

pub(super) fn read(source: &Arc<Source>, b: &[u8]) -> Result<Read, &'static str> {
    let version = u16_at(b, 4).unwrap_or(0);
    let base = b[1] == 0x54;
    let works = || Records::new(b, false).any(|r| r.0 >> 8 == 0x54);
    let maker = match version {
        0x5120 => Maker::QuattroOne,
        0x5121 => Maker::QuattroTwo,
        0x1000.. => Maker::QuattroWindows,
        _ if b[0] == 0xFF => Maker::Works,
        _ if base => Maker::WorksDos,
        0x0404 if works() => Maker::WorksDos,
        _ => Maker::Lotus,
    };
    let dos = !matches!(maker, Maker::Works | Maker::QuattroWindows);
    let mut w = Work {
        maker,
        set: words::find(source, &sample(b, maker), dos),
        usual: 0xFF,
        fonts: Vec::new(),
        looks: Vec::new(),
        codes: Vec::new(),
        boards: Vec::new(),
        sheet: 0,
        last: None,
        pictures: 0,
        faded: false,
        tall: match (maker, version) {
            (Maker::Works, _) => 16_384,
            (Maker::WorksDos, _) => 4096,
            (_, 0x0404) => 2048,
            _ => 8192,
        },
        base,
    };
    // 样子写在格子后面的也有，先把样子都读了。
    if maker.new_place() {
        for (kind, body) in Records::new(b, false) {
            if matches!(kind & 0x7FFF, 0xCE | 0xCF | 0xE6 | 0x5456 | 0x545A) {
                w.one(kind & 0x7FFF, body);
            }
        }
    }
    let mut all = Records::new(b, false);
    let mut ended = false;
    let mut locked = false;
    // 数据库里的报表和筛选条件也写成一格格的，不是数据。
    let mut aside = 0u32;
    for (kind, body) in all.by_ref() {
        match kind & 0x7FFF {
            0x5410 | 0x5417 if base => aside += 1,
            0x5411 | 0x5418 if base => aside = aside.saturating_sub(1),
            k if aside > 0 && k != 1 => {}
            0x01 => {
                ended = true;
                break;
            }
            // 设了密码：后面的内容都加密了。
            0x4B if body.iter().any(|x| *x != 0) => locked = true,
            0xCE | 0xCF | 0xE6 | 0x5456 | 0x545A => {}
            k => {
                w.one(k, body);
            }
        }
    }
    let cut = !ended && (all.cut || all.at < b.len());
    if locked && w.boards.iter().all(|b| b.cells.is_empty()) {
        return Err(t!("文件受密码保护"));
    }
    let names: Vec<String> = (w.boards.iter().enumerate())
        .map(|(i, b)| match b.name.as_str() {
            "" => super::super::grid::letters(i as u32),
            n => n.to_owned(),
        })
        .collect();
    let name = |n: u32| names.get(n as usize).cloned().unwrap_or_default();
    for b in &mut w.boards {
        for f in b.formulas.values_mut() {
            *f = tokens::named(f, name);
        }
    }
    let mut lacks = Vec::new();
    if w.pictures > 0 {
        lacks.push(tf!("{n} 个图形未显示", n = w.pictures));
    }
    if w.faded {
        lacks.push(t!("单元格的文字颜色和底纹未显示").into());
    }
    Ok(Read {
        kind: match maker {
            Maker::Lotus => "Lotus 1-2-3",
            Maker::Works | Maker::WorksDos => "Microsoft Works",
            _ => "Quattro Pro",
        },
        boards: w.boards,
        lacks,
        cut,
    })
}
