//! 打出来的字：正文、标题、文本框和图形里的都一样。

use std::fmt::Write as _;

use super::parts::{Cut, frames};
use super::{Leaves, num, nums};
use crate::office::ofd::Font;

/// 一个字的样子。
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    size: f64,
    color: u32,
    bold: bool,
    italic: bool,
    under: bool,
    struck: bool,
    back: u32,
}

const PLAIN: Look = Look {
    size: 17.0,
    color: 0xFF26_2626,
    bold: false,
    italic: false,
    under: false,
    struck: false,
    back: 0,
};

/// 一段的样子。
#[derive(Clone, Debug, Default, PartialEq)]
struct Para {
    level: u32,
    align: u32,
    /// 行距：按百分之几（真），还是多加多少。
    space: Option<(bool, f64)>,
    /// 记号的种类、第几个、勾了没有。
    mark: (u32, u32, bool),
    before: f64,
    after: f64,
}

/// 夹在字里的对象占的那个字。
const THING: char = '\u{FFFC}';

#[derive(Debug, Default)]
pub struct Words {
    letters: Vec<char>,
    /// 每个字的样子，在 `looks` 里的位置。
    look: Vec<usize>,
    looks: Vec<Look>,
    paras: Vec<Para>,
    /// 左、上、右、下留的边。
    margin: [f64; 4],
    /// 靠上、居中、靠下。
    gravity: u8,
    /// 夹在字里的：在第几个字，种类和内容。
    pub things: Vec<(usize, u32, Vec<u8>)>,
}

impl Words {
    /// 一个对象里的字。
    pub fn of(object: &[u8]) -> Option<Words> {
        let all = frames(object);
        let shape = all.iter().find(|f| f.kind == 7)?;
        if !shape.has.has(0) {
            return None;
        }
        let mut c = shape.more.clone();
        let n = c.len()?;
        Words::read(c.take(n)?)
    }

    pub fn read(b: &[u8]) -> Option<Words> {
        let mut c = Cut::new(b);
        let n = c.len()?;
        let units = c.units(n)?;
        // 位置按 UTF-16 数，换成第几个字。
        let mut nth = Vec::with_capacity(units.len() + 1);
        let mut w = Words::default();
        for l in char::decode_utf16(units.iter().copied()) {
            let l = l.unwrap_or('\u{FFFD}');
            nth.extend(std::iter::repeat_n(w.letters.len(), l.len_utf16()));
            w.letters.push(l);
        }
        nth.resize(units.len(), w.letters.len());
        nth.push(w.letters.len());
        let place = |v: u32| nth[(v as usize).min(units.len())];

        let mut own = vec![PLAIN; w.letters.len()];
        for _ in 0..c.u32()? {
            let size = usize::from(c.u16()?);
            let mut r = Cut::new(c.take(size)?);
            let (kind, from, to) = (r.u32()?, place(r.u32()?), place(r.u32()?));
            r.u32()?;
            let Some(range) = own.get_mut(from..to.max(from)) else {
                continue;
            };
            let on = |r: &mut Cut<'_>| r.u16().is_some_and(|v| v != 0);
            let change: Box<dyn Fn(&mut Look)> = match kind {
                1 => {
                    let v = r.u32()?;
                    Box::new(move |l| l.color = v)
                }
                3 => {
                    let v = r.f32()?;
                    Box::new(move |l| l.size = v)
                }
                5 => {
                    let v = on(&mut r);
                    Box::new(move |l| l.bold = v)
                }
                6 => {
                    let v = on(&mut r);
                    Box::new(move |l| l.italic = v)
                }
                7 => {
                    let v = on(&mut r);
                    Box::new(move |l| l.under = v)
                }
                9 => Box::new(|l| (l.color, l.under) = (0xFF00_54FF, true)),
                17 => {
                    let v = r.u32()?;
                    Box::new(move |l| l.back = v)
                }
                20 => {
                    let v = on(&mut r);
                    Box::new(move |l| l.struck = v)
                }
                _ => continue,
            };
            range.iter_mut().for_each(change);
        }
        for l in own {
            let known = w.looks.iter().position(|k| *k == l);
            w.look.push(known.unwrap_or(w.looks.len()));
            if known.is_none() {
                w.looks.push(l);
            }
        }

        let count = w.letters.iter().filter(|l| **l == '\n').count() + 1;
        w.paras = vec![Para::default(); count];
        for _ in 0..c.u32()? {
            let size = usize::from(c.u16()?);
            let mut r = Cut::new(c.take(size)?);
            let (kind, from, to) = (r.u32()?, r.u32()? as usize, r.u32()? as usize);
            let to = to.min(count);
            for p in w.paras.get_mut(from..to.max(from)).into_iter().flatten() {
                let mut r = r.clone();
                match kind {
                    2 => p.level = r.u32()?.min(20),
                    3 => p.align = r.u32()?,
                    4 => p.space = Some((r.u32()? == 1, r.f32()?)),
                    5 => p.mark = (r.u32()?, r.u32()?, r.u32()? != 0),
                    8 => p.before = r.f32()?.clamp(0.0, 1e4),
                    9 => p.after = r.f32()?.clamp(0.0, 1e4),
                    _ => {}
                }
            }
        }
        // 后面的没有也不要紧。
        let _ = w.rest(&mut c, place);
        Some(w)
    }

    fn rest(&mut self, c: &mut Cut<'_>, place: impl Fn(u32) -> usize) -> Option<()> {
        for v in &mut self.margin {
            *v = c.f32()?.clamp(0.0, 1e4);
        }
        self.gravity = c.u8()?;
        for _ in 0..c.u16()? {
            c.take(8)?;
        }
        let flags = c.u32()?;
        c.u32()?;
        if flags & 1 == 1 {
            for _ in 0..c.u32()? {
                let size = c.len()?;
                let mut one = Cut::new(c.take(size)?);
                let n = one.len()?;
                let kind = one.u32()?;
                let body = one.take(n)?.to_vec();
                self.things.push((place(one.u32()?), kind, body));
            }
        }
        Some(())
    }

    pub fn is_empty(&self) -> bool {
        self.things.is_empty() && self.letters.iter().all(|l| l.is_whitespace())
    }

    /// 最大的字号。
    pub fn largest(&self) -> f64 {
        self.looks.iter().map(|l| l.size).fold(0.0, f64::max)
    }

    pub fn text(&self) -> String {
        self.letters.iter().filter(|l| **l != THING).collect()
    }
}

/// 排好的一行。
#[derive(Debug, Default)]
pub struct Line {
    /// 每个字从哪起，哪个字，什么样子。
    letters: Vec<(f64, char, usize)>,
    /// 段前的记号。
    mark: Option<(f64, String, bool, usize)>,
    /// 这一行只有一个对象。
    pub thing: Option<usize>,
    pub before: f64,
    pub tall: f64,
    /// 字的基线在一行里多低。
    base: f64,
    end: f64,
}

/// 可以在它前后换行的字。
fn free(c: char) -> bool {
    c >= '\u{2E80}' && !('\u{AC00}'..='\u{D7A3}').contains(&c)
}

/// 不能放在一行开头的。
const TAIL: &str = "\u{3001}\u{3002}\u{ff0c}\u{ff0e}\u{ff1a}\u{ff1b}\u{ff01}\u{ff1f}\u{ff09}\u{ff3d}\u{ff5d}\u{300d}\u{300f}\u{3011}\u{3009}\u{300b}\u{201d}\u{2019}\u{2026}\u{30fc}\u{3005},.:;!?)]}%";

fn font(leaves: &mut Leaves, l: &Look) -> usize {
    let name = format!("{}{}", u8::from(l.bold), u8::from(l.italic));
    let (bold, italic) = (l.bold, l.italic);
    leaves.font(&name, || {
        Font::new(None, "Segoe UI", "Microsoft YaHei", bold, italic)
    })
}

/// 给每个对象定多高（`tall`），再把字排成 `wide` 宽的行。一个单位的字有 `dense` 高。
pub fn lines(
    w: &Words,
    leaves: &mut Leaves,
    wide: f64,
    dense: f64,
    tall: impl Fn(usize) -> f64,
) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut at = 0;
    for (n, p) in w.paras.iter().enumerate() {
        let len = w.letters[at..].iter().position(|l| *l == '\n');
        let end = len.map_or(w.letters.len(), |n| at + n);
        let first = out.len();
        let look = |i: usize| w.look.get(i).or(w.look.last()).copied();
        let head = look(at);
        let height = |l: usize| {
            let size = w.looks.get(l).map_or(PLAIN.size, |l| l.size) * dense;
            match p.space {
                Some((true, k)) if k > 0.0 => size * if k > 10.0 { k / 100.0 } else { k },
                Some((false, more)) if more > 0.0 => size + more * dense,
                _ => size * 1.35,
            }
        };
        let size = |l: usize| w.looks.get(l).map_or(PLAIN.size, |l| l.size) * dense;
        let step = f64::from(p.level) * 16.0 * dense;
        let marked = p.mark.0 != 0;
        let left = step + if marked { 26.0 * dense } else { 0.0 };
        let room = (wide - left).max(dense * 10.0);
        let new = || Line {
            tall: head.map_or(PLAIN.size * dense * 1.35, height),
            base: head.map_or(PLAIN.size * dense, size),
            ..Line::default()
        };
        let mut line = new();
        let mut x = 0.0;
        // 能换行的地方：在这一行的第几个字，那时多宽。
        let mut cut: Option<usize> = None;
        for i in at..end {
            let c = w.letters[i];
            if let Some(k) = w.things.iter().position(|t| t.0 == i && c == THING) {
                if !line.letters.is_empty() {
                    line.end = x;
                    out.push(std::mem::replace(&mut line, new()));
                }
                let tall = tall(k);
                out.push(Line {
                    thing: Some(k),
                    tall,
                    ..Line::default()
                });
                (x, cut) = (0.0, None);
                continue;
            }
            let l = w.look[i];
            let f = font(leaves, &w.looks[l]);
            let step = match c {
                '\t' => size(l) * 2.0,
                _ if c.is_control() => 0.0,
                _ => leaves.wide(f, c) * size(l),
            };
            let last = line.letters.last().map(|l| l.1);
            let open = last.is_some_and(|b| b == ' ' || b == '-' || free(b) || free(c));
            if open && !TAIL.contains(c) && c != ' ' {
                cut = Some(line.letters.len());
            }
            if x + step > room && c != ' ' && !line.letters.is_empty() {
                let k = cut.take().unwrap_or(line.letters.len());
                let next = line.letters.split_off(k);
                line.end = line.letters.last().map_or(0.0, |_| {
                    let solid = line.letters.iter().rposition(|l| l.1 != ' ');
                    let after = solid.map_or(0, |i| i + 1);
                    let after = line.letters.get(after).or(next.first());
                    after.map_or(x, |l| l.0)
                });
                let shift = next.first().map_or(x, |l| l.0);
                out.push(std::mem::replace(&mut line, new()));
                line.letters = next;
                line.letters.iter_mut().for_each(|l| l.0 -= shift);
                x -= shift;
            }
            line.tall = line.tall.max(height(l));
            line.base = line.base.max(size(l));
            if c == '\t' || !c.is_control() {
                line.letters.push((x, c, l));
            }
            x += step;
        }
        line.end = x;
        if !line.letters.is_empty() || out.len() == first {
            out.push(line);
        }
        for l in &mut out[first..] {
            // 一行比字高出来的，多半留在下面。
            l.base += (l.tall - l.base * 1.35).max(0.0) / 2.0 + l.base * 0.08;
            let spare = (room - l.end).max(0.0);
            let shift = match p.align {
                1 => spare,
                2 => spare / 2.0,
                _ => 0.0,
            };
            l.letters.iter_mut().for_each(|g| g.0 += left + shift);
        }
        out[first].before += p.before * dense;
        if marked {
            let (text, ticked) = mark(p.mark, &w.paras[..n], p.level);
            out[first].mark = Some((step, text, ticked, head.unwrap_or(0)));
        }
        if let Some(l) = out.last_mut() {
            l.tall += p.after * dense;
        }
        at = (end + 1).min(w.letters.len());
    }
    out
}

/// 段前写什么，要不要打勾。
fn mark((kind, number, checked): (u32, u32, bool), before: &[Para], level: u32) -> (String, bool) {
    // 没有写第几个的，数前面连着的有几个。
    let run = before
        .iter()
        .rev()
        .take_while(|p| p.mark.0 == kind || p.level > level);
    let run = run.filter(|p| p.level == level).count() as u32 + 1;
    let n = if number > 0 { number } else { run };
    let letter = |a: u8| {
        let mut n = n;
        let mut s = String::new();
        while n > 0 {
            s.insert(0, char::from(a + ((n - 1) % 26) as u8));
            n = (n - 1) / 26;
        }
        s + "."
    };
    let text = match kind {
        1 => "➢".to_owned(),
        2 => "☐".to_owned(),
        3 => "◆".to_owned(),
        4 => format!("{n}."),
        5 => match char::from_u32(0x245F + n).filter(|_| (1..=20).contains(&n)) {
            Some(c) => c.to_string(),
            None => format!("({n})"),
        },
        6 => letter(b'a'),
        7 => crate::office::numbers::roman(n) + ".",
        9 => "○".to_owned(),
        10 => letter(b'A'),
        11 => "■".to_owned(),
        12 => "□".to_owned(),
        _ => "●".to_owned(),
    };
    (text, kind == 2 && checked)
}

pub fn rgb(c: u32) -> String {
    let part = |shift: u32| f64::from(c >> shift & 255) / 255.0;
    nums(&[part(16), part(8), part(0)])
}

/// 写一行，左上角在 `[x, y]`。
pub fn write(
    w: &Words,
    l: &Line,
    leaves: &mut Leaves,
    [x, y]: [f64; 2],
    dense: f64,
    o: &mut String,
) {
    let base = y + l.base;
    let size = |k: usize| w.looks[k].size * dense;
    // 每个字到下一个字为止；最后一个到这一行的末尾。
    let mut spans: Vec<(f64, f64, usize)> = Vec::new();
    for (i, g) in l.letters.iter().enumerate() {
        let f = font(leaves, &w.looks[g.2]);
        let end = match l.letters.get(i + 1) {
            Some(n) => n.0,
            None => g.0 + leaves.wide(f, g.1) * size(g.2),
        };
        match spans.last_mut() {
            Some(s) if s.2 == g.2 => s.1 = end,
            _ => spans.push((g.0, end, g.2)),
        }
    }
    let bar = |o: &mut String, color: u32, [a, b]: [f64; 2], top: f64, tall: f64| {
        let at = nums(&[x + a, top, b - a, tall]);
        let _ = write!(o, "q {} rg {at} re f Q ", rgb(color));
    };
    for &(a, b, k) in &spans {
        if w.looks[k].back >> 24 != 0 {
            let top = base - size(k);
            bar(o, w.looks[k].back, [a, b], top, size(k) * 1.25);
        }
    }
    if l.letters.is_empty() && l.mark.is_none() {
        return;
    }
    let plain = leaves.state(255, false);
    let _ = write!(o, "q /G{plain} gs BT ");
    if let Some((at, text, _, k)) = &l.mark {
        let look = w.looks.get(*k).unwrap_or(&PLAIN);
        let f = font(
            leaves,
            &Look {
                bold: false,
                italic: false,
                ..look.clone()
            },
        );
        let _ = write!(o, "{0} rg {0} RG ", rgb(look.color));
        let mut at = x + at;
        for c in text.chars() {
            at += leaves.letter(f, c, look.size * dense, [at, base], o);
        }
    }
    let mut now = None;
    for &(at, c, k) in &l.letters {
        let look = &w.looks[k];
        if now != Some(k) {
            let _ = write!(o, "{0} rg {0} RG ", rgb(look.color));
            now = Some(k);
        }
        if c != '\t' {
            let f = font(leaves, look);
            leaves.letter(f, c, look.size * dense, [x + at, base], o);
        }
    }
    o.push_str("ET Q ");
    if let Some((at, _, true, k)) = &l.mark {
        let s = w.looks.get(*k).unwrap_or(&PLAIN).size * dense;
        let at = [
            x + at + s * 0.2,
            base - s * 0.35,
            x + at + s * 0.42,
            base - s * 0.1,
        ];
        let _ = write!(
            o,
            "q 0.1 0.45 0.9 RG {} w {} m ",
            num(s * 0.12),
            nums(&at[..2])
        );
        let _ = write!(o, "{} l ", nums(&at[2..]));
        let _ = write!(o, "{} l S Q ", nums(&[at[2] + s * 0.4, base - s * 0.75]));
    }
    for &(a, b, k) in &spans {
        let look = &w.looks[k];
        let thick = size(k) * 0.06;
        if look.under {
            bar(o, look.color, [a, b], base + size(k) * 0.12, thick);
        }
        if look.struck {
            bar(o, look.color, [a, b], base - size(k) * 0.3, thick);
        }
    }
    o.push('\n');
}

/// 文本框和图形里的字，排在 `[左、上、右、下]` 里。
pub fn boxed(w: &Words, leaves: &mut Leaves, r: [f64; 4], dense: f64, o: &mut String) {
    let m = w.margin.map(|v| v * dense);
    let wide = r[2] - r[0] - m[0] - m[2];
    let all = lines(w, leaves, wide, dense, |_| 0.0);
    let tall: f64 = all.iter().map(|l| l.before + l.tall).sum();
    let spare = (r[3] - r[1] - m[1] - m[3] - tall).max(0.0);
    let mut y = r[1]
        + m[1]
        + match w.gravity {
            1 => spare / 2.0,
            2 => spare,
            _ => 0.0,
        };
    for l in &all {
        y += l.before;
        write(w, l, leaves, [r[0] + m[0], y], dense, o);
        y += l.tall;
    }
}
