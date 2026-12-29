//! Quattro Pro 9 以后的 `.qpw`：表格在复合文档里的一条数据流中。
//!
//! 字和公式各列成一张大表，格子只写是第几条。一列一列地写，一样的、差得一样多的连着写成一段。

use std::sync::Arc;

use specular_core::Source;

use super::super::grid::{Area, Value};
use super::super::old::{f64_at, i16_at, u8_at, u16_at, u32_at};
use super::super::records::Charset;
use super::records::{COLORS, made, mix, short, special};
use super::tokens::{self, Home};
use super::{Board, Line, Look, MOST_SHEETS, Read, Records, Side, phrase, tail, words};

#[derive(Default)]
struct Font {
    name: Arc<str>,
    size: u16,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

struct Work<'a> {
    set: Charset,
    /// 第几版，和版本里的小号。
    version: u16,
    build: u16,
    faces: Vec<Arc<str>>,
    fonts: Vec<Font>,
    codes: Vec<(u16, String)>,
    looks: Vec<Look>,
    words: Vec<String>,
    formulas: Vec<&'a [u8]>,
    boards: Vec<Board>,
    sheet: usize,
    column: u32,
    /// 看不懂的一段后面还有格子，丢了。
    torn: bool,
}

/// 一段字，和它占几个字节：先写长度和一个记号，后面可能跟着哪几个字换了字体。
fn word(b: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let long = usize::from(u16_at(b, at)?);
    let flags = u8_at(b, at + 2)?;
    let text = b.get(at + 3..at + 3 + long)?;
    let mut end = at + 3 + long;
    if flags & 2 != 0 {
        end += usize::from(u16_at(b, end)?);
    }
    Some((text, end - at))
}

/// 数字格式：高位是种类，低位是几位小数，或者第几种日期。
fn code(v: u16, own: &[(u16, String)]) -> String {
    let t = tail((v & 0xF) as u8);
    let low = (v & 0x1F) as u8;
    // 负数：第二、四种加括号，第 4 位是写成红的。
    let sides = |head: &str, group: u16| {
        let plain = match group {
            1 | 2 => format!("{head}0{t}"),
            _ => format!("{head}#,##0{t}"),
        };
        let red = if v & 0x10 != 0 { "[Red]" } else { "" };
        match group {
            2 | 4 => format!("{plain}_);{red}({plain})"),
            _ if red.is_empty() => plain,
            _ => format!("{plain};{red}-{plain}"),
        }
    };
    match v >> 5 {
        0 => match low {
            8 => "dddd, d mmmm yyyy",
            9 => "m/d/yyyy",
            14 => "d-mmm-yyyy",
            15 => "mmm-yyyy",
            n => special(n),
        }
        .to_owned(),
        g @ 1..=4 => sides("", g),
        g @ 5..=8 => sides("\"$\"", g - 4),
        9 if v & 0x10 != 0 => format!("0{t}%"),
        9 => format!("0{t}E+00"),
        10 => "# ??/??".to_owned(),
        _ => (own
            .iter()
            .find(|c| u32::from(c.0) + 0x16 == u32::from(v >> 4)))
        .and_then(|c| made(&c.1))
        .unwrap_or_default(),
    }
}

impl<'a> Work<'a> {
    fn board(&mut self, n: usize) -> &mut Board {
        let n = n.min(MOST_SHEETS);
        if self.boards.len() <= n {
            self.boards.resize_with(n + 1, Board::default);
        }
        &mut self.boards[n]
    }

    fn look(&self, b: &[u8]) -> Option<Look> {
        let flags = u16_at(b, 4)?;
        let mut look = Look {
            code: code(u16_at(b, 2)?, &self.codes),
            across: match flags & 7 {
                1 | 7 => Side::Left,
                2 => Side::Center,
                3 => Side::Right,
                4 => Side::Justify,
                6 => Side::Span,
                _ => Side::General,
            },
            down: ((flags >> 4) & 3) as u8,
            wrap: flags & 0x400 != 0,
            turn: if flags & 0x80 != 0 { 90 } else { 0 },
            ..Look::default()
        };
        if let Some(f) = (usize::from(u16_at(b, 0)?).checked_sub(1)).and_then(|i| self.fonts.get(i))
        {
            look.font = Arc::clone(&f.name);
            look.size = f.size;
            look.bold = f.bold;
            look.italic = f.italic;
            look.underline = f.underline;
            look.strike = f.strike;
        }
        let color = |i: u8| COLORS.get(usize::from(i)).copied();
        // 白字要是没有底色就看不见，多半是没写颜色。
        look.ink = color(u16_at(b, 10)?.min(255) as u8).filter(|c| *c != [0; 3]);
        for (i, e) in look.edges.iter_mut().enumerate() {
            *e = match u8_at(b, 15 + i)? {
                0 => Line::None,
                2 => Line::Double,
                3 | 9..=12 => Line::Thick,
                4 | 5 => Line::Dotted,
                6..=8 => Line::Dashed,
                _ => Line::Thin,
            };
        }
        let (back, front) = (color(u8_at(b, 25)?), color(u8_at(b, 26)?));
        look.fill = match u8_at(b, 27)? {
            0 => None,
            1 => back,
            _ => front.zip(back).map(|(f, b)| mix(f, b, 0.3)),
        }
        .filter(|c| *c != [255; 3]);
        look.ink = look.ink.filter(|c| *c != [255; 3] || look.fill.is_some());
        Some(look)
    }

    /// 一个值，和它占几个字节。公式另外记着是第几条。
    fn value(&self, kind: u8, b: &[u8], at: usize) -> Option<(Value, usize, Option<u32>)> {
        let number = |v: f64, n: usize| Some((Value::Number(v), n, None));
        match kind {
            1 => Some((Value::Blank, 0, None)),
            2 => number(f64::from(u16_at(b, at)?), 2),
            3 => number(f64::from(i16_at(b, at)?), 2),
            4 => number(short(u32_at(b, at)?), 4),
            5 => number(f64_at(b, at)?, 8),
            7 => {
                let i = (u32_at(b, at)? as usize).checked_sub(1)?;
                let text = self.words.get(i).map_or("", String::as_str);
                Some((phrase(text), 4, None))
            }
            8 => {
                let n = u32_at(b, at + 10)?;
                Some((Value::Number(f64_at(b, at)?), 14, Some(n)))
            }
            _ => None,
        }
    }

    /// 一列里连着的一段格子。
    fn cells(&mut self, b: &[u8]) -> Option<()> {
        let mut row = u32_at(b, 0)?;
        let end = row.saturating_add(u32_at(b, 4)?);
        let mut at = 8;
        while row < end && at < b.len() {
            let kind = u8_at(b, at)?;
            at += 1;
            let mut look = Look::default();
            let styled = kind & 0x80 != 0;
            if styled {
                let id = usize::from(u16_at(b, at)?);
                at += 2;
                look = (id.checked_sub(1).and_then(|i| self.looks.get(i))).cloned()?;
            }
            let (n, series) = match kind & 0x60 {
                0 => (1, false),
                0x40 => (u32::from(u16_at(b, at)?), false),
                0x60 => (u32::from(u16_at(b, at)?), true),
                _ => return None,
            };
            if n != 1 || kind & 0x60 != 0 {
                at += 2;
            }
            let kind = kind & 0x1F;
            if series {
                // 第一个值，和每下一行多多少。
                let first = at;
                let long = self.value(kind, b, at)?.1;
                at += long;
                for i in 0..n {
                    let v = match kind {
                        2 => f64::from(u16_at(b, first)?) + f64::from(i) * step(b, at, 2)?,
                        3 => f64::from(i16_at(b, first)?) + f64::from(i) * step(b, at, 2)?,
                        7 => {
                            let k = i64::from(u32_at(b, first)?)
                                + i64::from(i) * step(b, at, 4)? as i64;
                            let text =
                                (usize::try_from(k - 1).ok()).and_then(|k| self.words.get(k));
                            let v = phrase(text.map_or("", String::as_str));
                            self.put(row + i, look.clone(), v, None);
                            continue;
                        }
                        4 => short(u32_at(b, first)?) + f64::from(i) * short(u32_at(b, at)?),
                        5 => f64_at(b, first)? + f64::from(i) * f64_at(b, at)?,
                        _ => break,
                    };
                    self.put(row + i, look.clone(), Value::Number(v), None);
                }
                at += if kind == 1 { 0 } else { long };
            } else if kind == 1 && !styled {
                // 空着、也没有样子的，跳过去。
            } else {
                for i in 0..n {
                    let (v, long, formula) = self.value(kind, b, at)?;
                    at += long;
                    self.put(row + i, look.clone(), v, formula);
                }
            }
            row = row.saturating_add(n);
        }
        Some(())
    }

    fn put(&mut self, row: u32, mut look: Look, value: Value, formula: Option<u32>) {
        let (sheet, at) = (self.sheet, (row, self.column));
        let Some(n) = formula else {
            if matches!(value, Value::Text(_)) {
                look.code.clear();
            }
            return self.board(sheet).put(at, look, value);
        };
        let home = Home {
            sheet: sheet as u32,
            row,
            col: self.column,
        };
        let set = self.set;
        let text = (n as usize)
            .checked_sub(1)
            .and_then(|i| self.formulas.get(i))
            .and_then(|b| tokens::listed(b, true, home, &move |b| set.text(b)));
        let result = match value {
            Value::Number(v) => Some(v),
            _ => None,
        };
        self.board(sheet).formula(at, look, result, text);
    }

    fn one(&mut self, kind: u16, b: &'a [u8]) -> Option<()> {
        let sheet = self.sheet;
        let size = |v: u16| f64::from(v & 0x7FFF) / 20.0;
        match kind {
            0x0601 => {
                self.sheet = usize::from(u16_at(b, 0)?).min(MOST_SHEETS);
                let name = word(b, 18).map(|w| self.set.text(w.0)).unwrap_or_default();
                let n = self.sheet;
                self.board(n).name = name;
            }
            0x0A01 => self.column = u32::from(u16_at(b, 0)?),
            0x0C01 => {
                if self.cells(b).is_none() {
                    self.torn = true;
                }
            }
            0x0C02 => {
                let at = (u32_at(b, 2)?, u32::from(u16_at(b, 0)?));
                let text = self.set.text(word(b, 6)?.0).replace('\r', "\n");
                self.board(sheet).answer(at, &text);
            }
            0x0631 | 0x0632 => {
                let v = size(u16_at(b, 0)?);
                let board = self.board(sheet);
                match kind {
                    0x0631 => board.height = Some(v),
                    _ => board.width = Some(v),
                }
            }
            0x0633..=0x0636 => {
                let (from, to, v) = match kind {
                    0x0633 | 0x0634 => (u32_at(b, 0)?, u32_at(b, 0)?, u16_at(b, 4)?),
                    _ => (u32_at(b, 0)?, u32_at(b, 4)?, u16_at(b, 8)?),
                };
                let board = self.board(sheet);
                let sizes = match kind {
                    0x0633 | 0x0635 => &mut board.heights,
                    _ => &mut board.widths,
                };
                for n in from..=to.min(from.saturating_add(20_000)) {
                    sizes.insert(n, size(v));
                }
            }
            0x061D => {
                let v = [u32_at(b, 0)?, u32_at(b, 4)?, u32_at(b, 8)?, u32_at(b, 12)?];
                if v[0] <= v[1] && v[2] <= v[3] {
                    self.board(sheet).merges.push(Area {
                        c0: v[0],
                        c1: v[1],
                        r0: v[2],
                        r1: v[3],
                    });
                }
            }
            _ => {}
        }
        Some(())
    }

    /// 整个文件共用的：字体、样子、字、公式，要先读。
    fn shared(&mut self, kind: u16, b: &'a [u8]) -> Option<()> {
        match kind {
            0x0006 => {
                let mut at = 2;
                for _ in 0..u16_at(b, 0)? {
                    let (w, long) = word(b, at)?;
                    self.faces.push(self.set.text(w).trim().into());
                    at += long;
                }
            }
            0x0007 => {
                for f in b.get(2..)?.chunks_exact(16) {
                    let (lines, more) = (u16_at(f, 10)?, u16_at(f, 12)?);
                    self.fonts.push(Font {
                        name: (self.faces.get(usize::from(u16_at(f, 0)?)))
                            .cloned()
                            .unwrap_or_default(),
                        size: u16_at(f, 6)?.clamp(1, 200) * 2,
                        bold: u16_at(f, 14)? >= 600,
                        italic: more & 1 != 0,
                        underline: lines & 0x31 != 0,
                        strike: more & 0x10 != 0,
                    });
                }
            }
            0x0008 => self.codes.push((u16_at(b, 0)?, self.set.text(b.get(4..)?))),
            0x000A => {
                // 一种样子占几个字节，各版本不一样；和总长对不上的，听总长的。
                let n = u32_at(b, 0)? as usize;
                let all = b.get(4..)?;
                let one = match all.len().checked_div(n) {
                    Some(k) if k >= 30 && k * n == all.len() => k,
                    _ if self.version >= 11 => 36,
                    _ if self.build <= 517 => 31,
                    _ => 30,
                };
                for s in all.chunks_exact(one) {
                    let look = self.look(s).unwrap_or_default();
                    self.looks.push(look);
                }
            }
            0x0407 => {
                let mut at = 12;
                for _ in 0..u32_at(b, 0)? {
                    let Some((w, long)) = word(b, at) else {
                        self.torn = true;
                        break;
                    };
                    let text = self.set.text(w).replace('\r', "\n");
                    self.words.push(text);
                    at += long;
                }
            }
            0x0408 => {
                let mut at = 12;
                for _ in 0..u16_at(b, 0)? {
                    let long = usize::from(u16_at(b, at)?);
                    // 长度后面先是引用从哪儿起，再是记号；长度不算这四个字节。
                    let Some(f) = b.get(at + 2..at + 4 + long) else {
                        break;
                    };
                    self.formulas.push(f);
                    at += 4 + long;
                }
            }
            _ => {}
        }
        Some(())
    }
}

/// 每下一行多多少，可以是负的。
fn step(b: &[u8], at: usize, long: usize) -> Option<f64> {
    match long {
        2 => i16_at(b, at).map(f64::from),
        _ => u32_at(b, at).map(|v| f64::from(v as i32)),
    }
}

/// 文件里的字拿一些出来，好猜编码。
fn sample(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (kind, body) in Records::new(b, true) {
        if kind != 0x0407 {
            continue;
        }
        let mut at = 12;
        while let Some((w, long)) = word(body, at) {
            if !w.is_ascii() {
                out.extend(w);
                out.push(b'\n');
            }
            at += long;
            if out.len() > 1 << 16 {
                break;
            }
        }
    }
    out
}

pub(super) fn read(source: &Arc<Source>, b: &[u8]) -> Result<Read, &'static str> {
    // 写着加密的钥匙：后面的都加密了。
    let locked = |r: (u16, &[u8])| r.0 == 0x0004 && r.1.iter().any(|x| *x != 0);
    if Records::new(b, true).take(8).any(locked) {
        return Err(t!("文件受密码保护"));
    }
    let mut w = Work {
        set: words::find(source, &sample(b), false),
        version: u16_at(b, 4 + 4).unwrap_or(0),
        build: u16_at(b, 4 + 6).unwrap_or(0),
        faces: Vec::new(),
        fonts: Vec::new(),
        codes: Vec::new(),
        looks: Vec::new(),
        words: Vec::new(),
        formulas: Vec::new(),
        boards: Vec::new(),
        sheet: 0,
        column: 0,
        torn: false,
    };
    // 样子用到字体和数字格式，按这个次序来。
    let steps: [&[u16]; 4] = [&[0x0006], &[0x0007, 0x0008], &[0x000A], &[0x0407, 0x0408]];
    for step in steps {
        for (kind, body) in Records::new(b, true).filter(|r| step.contains(&r.0)) {
            w.shared(kind, body);
        }
    }
    let mut all = Records::new(b, true);
    let mut ended = false;
    for (kind, body) in all.by_ref() {
        if kind == 0x0002 {
            ended = true;
        }
        w.one(kind, body);
    }
    let names: Vec<String> = w.boards.iter().map(|b| b.name.clone()).collect();
    let name = |n: u32| match names.get(n as usize) {
        Some(n) if !n.is_empty() => n.clone(),
        _ => super::super::grid::letters(n),
    };
    for f in w.boards.iter_mut().flat_map(|b| b.formulas.values_mut()) {
        *f = tokens::named(f, name);
    }
    let mut lacks = Vec::new();
    if w.torn {
        lacks.push(t!("部分单元格无法读取，未显示").into());
    }
    Ok(Read {
        kind: "Quattro Pro",
        boards: w.boards,
        lacks,
        cut: !ended && all.cut,
    })
}
