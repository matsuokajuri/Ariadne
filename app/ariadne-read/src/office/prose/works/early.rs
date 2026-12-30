//! 第 1 到 4 版：开头 256 个字节说明各部分在哪儿，接着是一整条文字（页眉、页脚、正文），
//! 再往后每 128 个字节一页，写着“到哪个字节为止用什么样子”。

use std::collections::HashMap;
use std::sync::Arc;

use specular_cfb::Cfb;
use specular_core::Source;

use super::{Span, base, cover, list, object, sized, sorted, word};
use crate::office::old::{i16_at, u8_at, u16_at, u32_at};
use crate::office::prose::{Book, Edge, Layout, Line, Look, Rgb, Runs, Sheet, Tab, field, run};
use crate::office::records::coded::Charset;
use crate::office::xml::Package;

const PAGE: usize = 128;
/// 文字从这儿开始。
const TEXT: usize = 256;

/// 页眉、页脚、正文：四个分界的地方。
fn limits(b: &[u8]) -> Option<[usize; 4]> {
    let t: [usize; 4] = list(b, 0x1A, 4)?.try_into().ok()?;
    // 没有页眉、页脚的，前两个写着 -1。
    let t = t.map(|v| {
        if v == u32::MAX as usize {
            TEXT
        } else {
            v.max(TEXT)
        }
    });
    (t.is_sorted() && t[3] > TEXT && t[3] <= b.len()).then_some(t)
}

pub fn sniff(b: &[u8]) -> bool {
    matches!(b, [1..=7, 0xFE, ..]) && limits(b).is_some()
}

struct File<'a> {
    b: &'a [u8],
    /// DOS 上的版本。
    dos: bool,
    chars: Vec<Span<'a>>,
    paras: Vec<Span<'a>>,
    fonts: HashMap<u8, String>,
    charset: Charset,
    /// 脚注：记号在哪儿，注文从哪儿到哪儿，自己写的记号有几个字。
    notes: Vec<(usize, usize, usize)>,
    /// 图片和对象：占位的字在哪儿，说明在哪儿。
    objects: Vec<(usize, usize)>,
    ole: Option<&'a Cfb<'a>>,
}

/// 头里写的一个部分：从哪儿起，多长。
fn zone(b: &[u8], at: usize) -> Option<(usize, usize)> {
    let (from, long) = (u32_at(b, at)? as usize, word(b, at + 4));
    (from > 0 && long > 0 && from + long <= b.len()).then_some((from, long))
}

/// 一页里的几段；写得不对的是 `None`。
fn page(b: &[u8], at: usize) -> Option<Vec<Span<'_>>> {
    let p = b.get(at..at + PAGE)?;
    let n = usize::from(p[PAGE - 1]);
    if n == 0 || 5 * n + 4 > PAGE {
        return None;
    }
    let to = list(p, 0, n + 1)?;
    if !to.is_sorted() || to[n] > b.len() {
        return None;
    }
    let one = |i: usize| {
        let look = match usize::from(p[4 * (n + 1) + i]) {
            0 => &[][..],
            at => {
                let long = p.get(at).map_or(0, |n| usize::from(*n));
                p.get(at + 1..(at + 1 + long).min(PAGE - 1))
                    .unwrap_or_default()
            }
        };
        Span {
            from: to[i],
            to: to[i + 1],
            look,
        }
    };
    Some((0..n).map(one).collect())
}

/// 从头里的表找到一页页；没有表的，挨着往后找。
fn spans(b: &[u8], at: usize, after: usize, end: usize) -> (Vec<Span<'_>>, usize) {
    if let Some((from, long)) = zone(b, at) {
        for size in [2, 4] {
            if long < 8 || (long - 4) % (4 + size) != 0 {
                continue;
            }
            let n = (long - 4) / (4 + size);
            let all: Option<Vec<_>> = (0..n)
                .map(|i| {
                    let at = from + 4 * (n + 1) + i * size;
                    let v = if size == 2 {
                        word(b, at)
                    } else {
                        u32_at(b, at)? as usize
                    };
                    let own = page(b, v.checked_mul(PAGE)?)?;
                    // 表里也写着每一页从哪儿起。
                    let same = u32_at(b, from + 4 * i)? as usize == own[0].from;
                    (i == 0 || same).then_some(own)
                })
                .collect();
            if let Some(all) = all {
                return (sorted(all.concat()), after);
            }
        }
    }
    let mut all = Vec::new();
    let mut at = after;
    while let Some(p) = page(b, at) {
        let begins = all.last().map_or(TEXT, |s: &Span<'_>| s.to);
        if !all.is_empty() && p[0].from != begins {
            break;
        }
        all.extend(p);
        at += PAGE;
        if all.last().is_some_and(|s| s.to >= end) {
            break;
        }
    }
    (sorted(all), at)
}

/// 一张“位置、说明”的表：位置有的从文件头数起，有的从文字开头数起，看占位的字对不对得上。
fn marks(b: &[u8], at: usize, size: usize, sign: Option<u8>) -> Option<(Vec<usize>, usize, usize)> {
    let (from, long) = zone(b, at)?;
    if long < 8 || (long - 4) % (4 + size) != 0 {
        return None;
    }
    let n = (long - 4) / (4 + size);
    let all = list(b, from, n + 1)?;
    let data = from + 4 * (n + 1);
    let Some(sign) = sign else {
        return Some((all, data, 0));
    };
    let base = [0, TEXT, word(b, 0x22) | word(b, 0x24) << 16]
        .into_iter()
        .find(|base| all[..n].iter().all(|p| b.get(p + base) == Some(&sign)))?;
    let all = all.into_iter().map(|p| p + base).collect();
    Some((all, data, base))
}

pub fn convert(source: &Arc<Source>, b: &[u8], ole: Option<&Cfb<'_>>) -> Option<Package> {
    let t = limits(b)?;
    let dos = b[0] < 4;
    let after = t[3].div_ceil(PAGE) * PAGE;
    let (chars, next) = spans(b, 0x2E, after, t[3]);
    let (paras, _) = spans(b, 0x34, next, t[3]);
    let raw = fonts(b);
    let page = match (word(b, 0x10) >> 4) & 0x7FF {
        p @ (437 | 737 | 775 | 850..=869 | 874 | 932 | 936 | 949 | 950 | 1250..=1258) => p,
        _ if dos => 850,
        _ => 1252,
    };
    // Windows 上写的是当时 DOS 用的代码页，文字却是 Windows 的。
    let page = match page {
        p if dos || p > 870 => p,
        852 => 1250,
        855 | 866 => 1251,
        737 | 869 => 1253,
        857 => 1254,
        862 => 1255,
        864 => 1256,
        775 => 1257,
        _ => 1252,
    };
    let charset = Charset::find(source, "", page as i32, || b[TEXT..t[3]].to_vec());
    let mut file = File {
        b,
        dos,
        chars,
        paras,
        fonts: raw
            .into_iter()
            .map(|(id, f)| (id, charset.text(f)))
            .collect(),
        charset,
        notes: Vec::new(),
        objects: Vec::new(),
        ole,
    };
    if let Some((at, _, base)) = marks(b, 0x4C, 12, Some(6))
        && let Some((from, long)) = zone(b, 0x52)
        && long / 4 >= at.len()
        && let Some(to) = list(b, from, at.len())
    {
        let end = |p: usize| (p + base).min(t[3]);
        file.notes = (0..at.len() - 1)
            .map(|i| (at[i], end(to[i]), end(to[i + 1])))
            .filter(|n| n.2 >= n.1)
            .collect();
    }
    if b[0] > 1
        && let Some((at, data, _)) = marks(b, 0x80, 36, Some(7))
    {
        let n = at.len() - 1;
        file.objects = (0..n).map(|i| (at[i], data + i * 36)).collect();
    }
    let mut book = Book {
        base: base(
            if dos {
                "Courier New"
            } else {
                "Times New Roman"
            },
            12.0,
        ),
        default_tab: 36.0,
        ..Book::default()
    };
    let mut sheet = file.sheet();
    for (which, (from, to)) in [(t[0], t[1]), (t[1], t[2])].into_iter().enumerate() {
        if b[from..to].iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let path = book.band(which);
        book.part.clone_from(&path);
        let xml = file.body(&mut book, from, to, true);
        book.part.clear();
        sheet.refs += &book.hang(which, &path, "default", &xml);
    }
    // “首页不要页眉页脚”。
    if word(b, 0x72) == 1 || word(b, 0x74) == 1 {
        sheet.title = !sheet.refs.is_empty();
    }
    let mut body = String::new();
    let mut at = t[2];
    // 注文夹在正文里，正文里不要。
    let mut aside: Vec<_> = file.notes.iter().map(|n| (n.1, n.2)).collect();
    aside.sort_unstable();
    aside.push((t[3], t[3]));
    for (from, to) in aside {
        if from > at {
            body += &file.body(&mut book, at, from, false);
        }
        at = at.max(to);
    }
    if file.chars.is_empty() && file.paras.is_empty() {
        book.lack(t!("无法读取文字格式，仅显示文字"));
    }
    body += &sheet.xml();
    Some(book.finish(&body))
}

fn fonts(b: &[u8]) -> Vec<(u8, &[u8])> {
    let mut out = Vec::new();
    let Some((mut at, long)) = zone(b, 0x5E) else {
        return out;
    };
    let end = at + long;
    while at + 3 <= end {
        let n = usize::from(b[at + 2]);
        let Some(name) = b.get(at + 3..at + 3 + n).filter(|_| at + 3 + n <= end) else {
            break;
        };
        out.push((b[at], name));
        at += 3 + n;
    }
    out
}

fn ink(n: u8, dos: bool) -> Option<Rgb> {
    let v: u32 = if dos {
        *[
            0, 0xFF0000, 0x00FF00, 0x0000FF, 0x00FFFF, 0xFF00FF, 0xFFFF00,
        ]
        .get(usize::from(n))?
    } else {
        *[
            0, 0, 0x0000FF, 0x00FFFF, 0x00FF00, 0xFF00FF, 0xFF0000, 0xFFFF00, 0x808080, 0xFFFFFF,
            0x000080, 0x008080, 0x008000, 0x800080, 0x800000, 0xC0C0C0,
        ]
        .get(usize::from(n))?
    };
    (n > 0).then_some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// 项目符号的编号。
fn bullet(n: u8) -> &'static str {
    match n {
        2 => ">",
        3 => "\u{25C6}",
        4 => "\u{21D2}",
        5 => "\u{25C7}",
        6 => "\u{2605}",
        18 => "\u{2750}",
        19 => "\u{2713}",
        20 => "\u{261E}",
        21 => "\u{2704}",
        22 => "\u{2611}",
        23 => "\u{2612}",
        24 => "\u{270E}",
        _ => "\u{2022}",
    }
}

impl File<'_> {
    fn sheet(&self) -> Sheet {
        let get = |at: usize| word(self.b, at) as f64 / 20.0;
        let mut s = Sheet {
            margins: [72.0, 90.0, 72.0, 90.0],
            ..Sheet::default()
        };
        let (h, w) = (get(0x6C), get(0x6E));
        if (72.0..=3200.0).contains(&h) && (72.0..=3200.0).contains(&w) {
            (s.h, s.w) = (h, w);
        }
        let m = [get(0x64), get(0x68), get(0x66), get(0x6A)];
        if m[0] + m[2] < s.h - 36.0 && m[1] + m[3] < s.w - 36.0 {
            s.margins = m;
        }
        for (v, at) in [(&mut s.head, 0x76), (&mut s.foot, 0x78)] {
            let own = get(at);
            if own > 0.0 && own < s.h / 3.0 {
                *v = own;
            }
        }
        let start = word(self.b, 0x70);
        if (2..10_000).contains(&start) {
            s.start = Some(start as u32);
        }
        if !self.dos {
            let many = (word(self.b, 0x8E) & 0xFF) / 2;
            let gap = get(0x90).clamp(0.0, 200.0);
            let wide = (s.room() - gap * many.saturating_sub(1) as f64) / many.max(1) as f64;
            if (2..=13).contains(&many) && wide > 9.0 {
                s.columns = vec![(wide, gap); many];
                s.rule = word(self.b, 0x8E) & 1 != 0;
            }
        }
        s
    }

    /// `from..to` 的几段；`band` 是页眉页脚，里面的 `&p` 是页码。
    fn body(&self, book: &mut Book, from: usize, to: usize, band: bool) -> String {
        let mut out = String::new();
        let mut fresh = false;
        for p in cover(&self.paras, from, to) {
            let mut at = p.from;
            while at < p.to {
                let b = &self.b[at..p.to];
                let n = b.iter().position(|c| matches!(c, b'\n' | 0x0C));
                let end = n.map_or(p.to, |n| at + n);
                let turn = n.is_some_and(|n| b[n] == 0x0C) && !band;
                // 换页的字后面跟着的回车换行不算一段。
                let next = n.map_or(p.to, |n| at + n + 1);
                let only = self.b[at..end].iter().all(|c| matches!(c, b'\r' | 0));
                if !(only && (turn || fresh && n.is_none())) {
                    let mut layout = self.layout(p.look);
                    layout.fresh |= fresh;
                    fresh = false;
                    out += &self.para(book, p.look, layout, (at, end), band);
                }
                fresh |= turn;
                at = next;
            }
        }
        out
    }

    fn para(
        &self,
        book: &mut Book,
        d: &[u8],
        mut layout: Layout,
        (from, to): (usize, usize),
        band: bool,
    ) -> String {
        let mut runs = Runs::default();
        let all = cover(&self.chars, from, to);
        let first = all
            .first()
            .map_or_else(Look::default, |s| self.look(s.look));
        if let Some(n) = self.sign(d) {
            // 符号写在悬挂出来的地方。
            let look = Look {
                font: "Segoe UI Symbol".to_owned(),
                bold: false,
                italic: false,
                under: 0,
                ..first.clone()
            };
            runs.text(&look, bullet(n));
            runs.text(&first, "\t");
        }
        for s in all {
            let look = self.look(s.look);
            if band {
                self.codes(&mut runs, &look, s, &mut layout);
            } else {
                self.words(book, &mut runs, &look, s);
            }
        }
        let mut inner = runs.take();
        if inner.is_empty() {
            inner = run(&first, "");
        }
        format!("<p>{}{inner}</p>", layout.xml())
    }

    /// 有没有项目符号。
    fn sign(&self, d: &[u8]) -> Option<u8> {
        let mut found = None;
        self.props(d, |op, arg| {
            if op == 0x0E {
                found = arg.first().copied().filter(|n| *n != 0);
            }
        });
        found
    }

    fn words(&self, book: &mut Book, runs: &mut Runs, look: &Look, s: Span<'_>) {
        let b = &self.b[s.from..s.to];
        let special = u8_at(s.look, 1).is_some_and(|v| v & 2 != 0);
        let mut plain = Vec::new();
        for (i, c) in b.iter().enumerate() {
            let shown = match c {
                1 | 8 | 0x0E if special => {
                    book.lack(t!("Works 图表和表格的链接未显示"));
                    ""
                }
                2 | 3 | 4 | 5 | 6 | 7 | 0x0F => "",
                9 => "\t",
                0x0B => "\n",
                0x11 => "\u{2011}",
                0x12 => "\u{A0}",
                0x1F => "\u{AD}",
                0xCA if self.dos => "\u{A0}",
                0..32 => continue,
                _ => {
                    plain.push(*c);
                    continue;
                }
            };
            self.put(runs, look, &mut plain);
            runs.text(look, shown);
            match c {
                2 => runs.raw(&field(look, "PAGE", "1")),
                3 | 0x0F => runs.raw(&field(look, "DATE", "")),
                4 => runs.raw(&field(look, "TIME", "")),
                5 => runs.raw(&field(look, "FILENAME", "")),
                6 => {
                    if let Some(n) = self.notes.iter().find(|n| n.0 == s.from + i) {
                        book.part = Book::note_part(0).to_owned();
                        let body = self.body(book, n.1, n.2, false);
                        book.part.clear();
                        runs.raw(&book.note(0, &body, look, None));
                    }
                }
                7 => {
                    if let Some(o) = self.objects.iter().find(|o| o.0 == s.from + i) {
                        match self.picture(o.1) {
                            Some((p, size)) => runs.raw(&book.image(&p, size, None, "")),
                            None => book.lack(t!("部分嵌入对象未显示")),
                        }
                    }
                }
                _ => {}
            }
        }
        self.put(runs, look, &mut plain);
    }

    fn put(&self, runs: &mut Runs, look: &Look, plain: &mut Vec<u8>) {
        if !plain.is_empty() {
            runs.text(look, &self.charset.text(plain));
            plain.clear();
        }
    }

    /// 页眉页脚的一截：`&p` 页码、`&d` 日期、`&t` 时间、`&f` 文件名、`&l`、`&c`、`&r` 靠哪边。
    fn codes(&self, runs: &mut Runs, look: &Look, s: Span<'_>, layout: &mut Layout) {
        let mut plain = Vec::new();
        let mut it = self.b[s.from..s.to].iter().copied();
        while let Some(c) = it.next() {
            let code = match c {
                b'&' => match it.next() {
                    Some(c) => c.to_ascii_lowercase(),
                    None => break,
                },
                2 => b'p',
                3 | 0x0F => b'd',
                4 => b't',
                5 => b'f',
                9 => {
                    plain.push(c);
                    self.put(runs, look, &mut plain);
                    continue;
                }
                0..32 => continue,
                _ => {
                    plain.push(c);
                    continue;
                }
            };
            let side = match code {
                b'l' => "left",
                b'c' => "center",
                b'r' => "right",
                b'&' => {
                    plain.push(b'&');
                    continue;
                }
                _ => "",
            };
            if !side.is_empty() {
                if plain.is_empty() && runs.is_empty() {
                    layout.align = side;
                } else {
                    self.put(runs, look, &mut plain);
                    runs.text(look, "\t");
                }
                continue;
            }
            self.put(runs, look, &mut plain);
            match code {
                b'p' => runs.raw(&field(look, "PAGE", "1")),
                b'd' => runs.raw(&field(look, "DATE", "")),
                b't' => runs.raw(&field(look, "TIME", "")),
                b'f' => runs.raw(&field(look, "FILENAME", "")),
                _ => {}
            }
        }
        self.put(runs, look, &mut plain);
    }

    fn picture(&self, at: usize) -> Option<(Vec<u8>, (f64, f64))> {
        let get = |i: usize| word(self.b, at + i) as f64 / 20.0;
        let size = sized(get(10), get(12));
        let (long, from) = (
            u32_at(self.b, at + 14)? as usize,
            u32_at(self.b, at + 18)? as usize,
        );
        let own = self.b.get(from..from.checked_add(long)?)?;
        // OM：在同一个复合文件里的对象。
        if word(self.b, at) == 0x4F4D {
            return Some((object(self.ole?, word(own, 2))?, size));
        }
        let found = memchr::memmem::find(&own[..own.len().min(64)], &[1, 0, 9, 0])?;
        Some((own[found..].to_vec(), size))
    }

    fn look(&self, d: &[u8]) -> Look {
        let get = |i: usize| u8_at(d, i).unwrap_or(0);
        let flags = get(0);
        let font = u8_at(d, 2).unwrap_or(0);
        let font = match self.fonts.get(&font) {
            Some(f) if !f.is_empty() => f.clone(),
            _ if !self.dos => String::new(),
            _ => match font {
                3 | 4 => "Arial",
                16 | 24 => "Times New Roman",
                _ => "Courier New",
            }
            .to_owned(),
        };
        Look {
            bold: flags & 1 != 0,
            italic: flags & 2 != 0,
            strike: flags & 4 != 0,
            under: u8::from(get(3) != 0),
            size: match u8_at(d, 4) {
                Some(v @ 4..) => f64::from(v) / 2.0,
                _ => 12.0,
            },
            rise: match get(5) {
                0 => 0,
                1..=127 => 1,
                _ => -1,
            },
            color: ink(get(7), self.dos),
            back: ink(get(6), self.dos),
            font,
            ..Look::default()
        }
    }

    /// 段落的属性：一个编号带着它的值，值有多长看编号。
    fn props(&self, d: &[u8], mut each: impl FnMut(u8, &[u8])) {
        let mut at = 3;
        while let Some(&op) = d.get(at) {
            let long = match op {
                0x0F => usize::from(u8_at(d, at + 1).unwrap_or(0)) + 1,
                0x02 | 0x05 | 0x07..=0x0E | 0x10 | 0x18 | 0x1A | 0x1B => 1,
                0x11..=0x17 => 2,
                _ => return,
            };
            let Some(arg) = d.get(at + 1..at + 1 + long) else {
                return;
            };
            each(op, arg);
            at += 1 + long;
        }
    }

    fn layout(&self, d: &[u8]) -> Layout {
        let mut l = Layout::default();
        let (mut kind, mut sides, mut whole) = (0, [false; 4], false);
        let (mut color, mut fill, mut inks) = (0, 0, None);
        let mut old = 0;
        self.props(d, |op, arg| {
            let n = arg[0];
            let v = f64::from(i16_at(arg, 0).unwrap_or(0));
            match op {
                0x05 => l.align = ["left", "center", "right", "both"][usize::from(n & 3)],
                0x07 => l.whole = n == 1,
                0x08 => l.next = n == 1,
                0x09 => {
                    kind = n & 15;
                    whole = !self.dos && n >> 4 & 0x0C != 0;
                    old = n >> 4;
                }
                0x0A => sides[0] = n == 1,
                0x0B => sides[2] = n == 1,
                0x0C => sides[1] = n == 1,
                0x0D => sides[3] = n == 1,
                0x0F => l.tabs = tabs(arg),
                0x11 => l.right = v / 20.0,
                0x12 => l.left = v / 20.0,
                0x14 => l.first = v / 20.0,
                0x15 if v > 240.0 => l.line = Line::Times((v / 240.0).min(3.0)),
                0x16 => l.before = v / 20.0,
                0x17 => l.after = v / 20.0,
                0x18 => color = n,
                0x1A => fill = n,
                0x1B => inks = Some((n & 15, n >> 4)),
                _ => {}
            }
        });
        if self.dos {
            color = old;
        }
        for (e, on) in l.edges.iter_mut().zip(sides) {
            if on || whole {
                let (name, width) = match kind {
                    1 => ("single", 1.5),
                    2 | 9 | 10 => ("double", 0.75),
                    3 => ("dotted", 1.0),
                    4 => ("dotted", 2.0),
                    5 => ("dashed", 1.0),
                    6..=8 => ("single", f64::from(kind) - 3.0),
                    _ => ("single", 0.75),
                };
                *e = Some(Edge {
                    kind: name,
                    width,
                    color: ink(color, self.dos).unwrap_or_default(),
                });
            }
        }
        if fill > 0 {
            let (fore, back) = inks.unwrap_or((1, 9));
            let fore = ink(fore, false).unwrap_or_default();
            let back = ink(back, false).unwrap_or([255; 3]);
            // 第几号花纹是多深，没有说明；1 是全满，往后越来越浅。
            let share = if fill == 1 { 1.0 } else { 0.35 };
            l.back = Some(super::mixed(fore, back, share));
        }
        l
    }
}

fn tabs(arg: &[u8]) -> Vec<Tab> {
    let n = usize::from(u8_at(arg, 2).unwrap_or(0));
    if arg.len() != 3 + 3 * n {
        return Vec::new();
    }
    (0..n)
        .map(|i| {
            let how = arg[3 + 2 * n + i];
            Tab {
                at: f64::from(u16_at(arg, 3 + 2 * i).unwrap_or(0)) / 20.0,
                kind: ["left", "center", "right", "decimal"][usize::from(how & 3)],
                lead: match how >> 3 {
                    1 => "dot",
                    2 => "hyphen",
                    3 | 4 => "underscore",
                    _ => "none",
                },
            }
        })
        .collect()
}
