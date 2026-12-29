//! Windows 3.x 的 Write（`.wri`）和 Word for DOS（`.doc`）：两家用的是同一种存法。
//!
//! 文件按 128 字节分页：第一页是说明，往后是一整条文字，再往后是字的样子、段落的样子、
//! 节、字体表。样子那几页写着“到哪个字节为止用哪几个字节的属性”，属性后面没写的部分
//! 都是默认值。

use std::sync::Arc;

use specular_core::Source;

use super::{Book, Edge, Edges, Layout, Line, Look, Rgb, Runs, Sheet, Spot, Tab, field, run};
use crate::office::old::{escher, i16_at, u8_at, u16_at, u32_at};
use crate::office::records::coded::Charset;
use crate::office::xml::Package;

const PAGE: usize = 128;

pub fn sniff(b: &[u8]) -> bool {
    matches!(b, [0x31 | 0x32, 0xBE, 0, 0, 0, 0xAB, ..])
}

/// 一段字节用哪几个字节的属性。
#[derive(Clone, Copy)]
struct Span<'a> {
    from: usize,
    to: usize,
    look: &'a [u8],
}

struct File<'a> {
    b: &'a [u8],
    /// Word for DOS 写的；不是就是 Write。
    dos: bool,
    end: usize,
    chars: Vec<Span<'a>>,
    paras: Vec<Span<'a>>,
    fonts: Vec<String>,
    charset: Charset,
    /// 脚注：正文里的位置，和注文从哪儿到哪儿。
    notes: Vec<(usize, usize, usize)>,
}

/// 从第 `page` 页起，一页接一页的“到哪儿为止用什么样子”。
fn spans(b: &[u8], page: usize, end: usize) -> Vec<Span<'_>> {
    let mut out: Vec<Span<'_>> = Vec::new();
    let mut at = PAGE;
    for p in b.get(page * PAGE..).unwrap_or_default().chunks_exact(PAGE) {
        for i in 0..usize::from(p[PAGE - 1]).min(20) {
            let (Some(to), Some(look)) = (u32_at(p, 4 + i * 6), u16_at(p, 8 + i * 6)) else {
                return out;
            };
            let to = (to as usize).min(end);
            if to <= at {
                // 倒着写的，后面都不能信。
                return out;
            }
            let from = usize::from(look) + 4;
            let look = match p.get(from) {
                Some(&n) if from + 1 + usize::from(n) < PAGE => &p[from + 1..][..usize::from(n)],
                _ => &[],
            };
            out.push(Span { from: at, to, look });
            at = to;
            if at >= end {
                return out;
            }
        }
    }
    out
}

pub fn convert(source: &Arc<Source>) -> Option<Package> {
    let b = source.bytes();
    let n = |at: usize| u16_at(b, at).map(usize::from);
    let end = (u32_at(b, 14)? as usize).min(b.len());
    if end < PAGE {
        return None;
    }
    // Write 在这儿写着全文件有几页，Word for DOS 总是零。
    let dos = n(96)? == 0;
    let chars = spans(b, end.div_ceil(PAGE), end);
    let mut paras = spans(b, n(18)?, end);
    // 没有写样子的那一截，当普通段落。
    let last = paras.last().map_or(PAGE, |p| p.to);
    if last < end {
        paras.push(Span {
            from: last,
            to: end,
            look: &[],
        });
    }
    let raw = if dos { Vec::new() } else { fonts(b, n(28)?) };
    let page = if dos {
        match n(126)? {
            0 => 437,
            v => v as i32,
        }
    } else {
        raw.iter().map(|f| speaks(f)).find(|p| *p != 0).unwrap_or(0)
    };
    let sample: Vec<u8> = paras
        .iter()
        .filter(|p| !is_picture(p.look, dos))
        .flat_map(|p| b[p.from..p.to].iter().copied())
        .take(1 << 16)
        .collect();
    // 带附加符号的字母零零星星出现几个，是西欧文字；猜的话字太少，会猜错。
    let odd = sample.iter().filter(|c| **c > 0x7F).count();
    let page = if page == 0 && odd * 16 < sample.len() {
        1252
    } else {
        page
    };
    let charset = Charset::find(source, "", page, || sample);
    let mut file = File {
        b,
        dos,
        end,
        chars,
        paras,
        fonts: raw.iter().map(|f| charset.text(f)).collect(),
        charset,
        notes: Vec::new(),
    };
    if dos {
        file.notes = file.footnotes(n(20)?, n(22)?);
    }
    let mut book = Book {
        base: Look {
            size: 12.0,
            font: if dos { "Courier New" } else { "Arial" }.to_owned(),
            ..Look::default()
        },
        default_tab: 36.0,
        ..Book::default()
    };
    let body = file.body(&mut book);
    Some(book.finish(&body))
}

/// 字体表：名字是原样的字节。
fn fonts(b: &[u8], page: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut page = page * PAGE;
    let mut at = page + 2;
    while let Some(n) = u16_at(b, at) {
        match n {
            0 => break,
            0xFFFF => {
                page += PAGE;
                at = page;
                if out.len() > 512 {
                    break;
                }
                // 新的一页要有东西，免得在写坏的文件里一直转。
                if matches!(u16_at(b, at), None | Some(0xFFFF)) {
                    break;
                }
                continue;
            }
            _ => {}
        }
        let Some(name) = b.get(at + 3..at + 2 + usize::from(n)) else {
            break;
        };
        let name = name.split(|c| *c == 0).next().unwrap_or_default();
        out.push(name.to_vec());
        at += 2 + usize::from(n);
        if at >= page + PAGE {
            break;
        }
    }
    out
}

/// 字体的名字说明了文字是哪个代码页的；看不出来是 0。
fn speaks(name: &[u8]) -> i32 {
    let s = String::from_utf8_lossy(name).to_ascii_uppercase();
    for (tail, page) in [
        (" CYR", 1251),
        (" CE", 1250),
        (" GREEK", 1253),
        (" TUR", 1254),
        (" BALTIC", 1257),
        (" HEBREW", 1255),
        (" ARABIC", 1256),
    ] {
        if s.ends_with(tail) {
            return page;
        }
    }
    // 全角的“ＭＳ”。
    if name.starts_with(&[0x82, 0x6C, 0x82, 0x72]) {
        return 932;
    }
    0
}

fn is_picture(look: &[u8], dos: bool) -> bool {
    !dos && u8_at(look, 16).is_some_and(|v| v & 0x10 != 0)
}

/// 页眉页脚的一段：0 是页眉、1 是页脚；奇数页、偶数页、首页各要不要。
struct Band<'a> {
    which: usize,
    odd: bool,
    even: bool,
    first: bool,
    para: Span<'a>,
}

fn band<'a>(p: Span<'a>, dos: bool) -> Option<Band<'a>> {
    let v = u8_at(p.look, 16)?;
    let far = v & if dos { 0x0E } else { 6 };
    (far != 0).then(|| Band {
        which: usize::from(v & 1),
        odd: !dos || v & 2 != 0,
        even: !dos || v & 4 != 0,
        first: v & 8 != 0,
        para: p,
    })
}

/// 从 `from` 起的一段到哪儿为止：回车换行，或者换页的地方。
fn stop(b: &[u8], from: usize, to: usize) -> usize {
    b[from..to]
        .iter()
        .position(|c| matches!(c, b'\n' | 0x0C))
        .map_or(to, |i| from + i + 1)
}

impl File<'_> {
    fn body(&self, book: &mut Book) -> String {
        let sections = self.sections();
        let mut out = String::new();
        // 注文混在正文的后面，正文里不要。
        let aside = |p: &Span<'_>| self.notes.iter().any(|n| p.from >= n.1 && p.from < n.2);
        let mut from = PAGE;
        for (i, (to, sheet)) in sections.iter().enumerate() {
            let mine: Vec<Span<'_>> = self
                .paras
                .iter()
                .filter(|p| p.from < *to && p.to > from && !aside(p))
                .map(|p| Span {
                    from: p.from.max(from),
                    to: p.to.min(*to),
                    look: p.look,
                })
                .collect();
            from = *to;
            let mut sheet = sheet.clone();
            let bands: Vec<Band<'_>> = mine.iter().filter_map(|p| band(*p, self.dos)).collect();
            self.bands(book, &bands, &mut sheet);
            let mut plain: Vec<Span<'_>> = mine
                .into_iter()
                .filter(|p| band(*p, self.dos).is_none())
                .collect();
            // 节的最后一个字是分节的记号。
            if i + 1 < sections.len()
                && let Some(p) = plain.last_mut()
                && p.to > p.from
                && self.b.get(p.to - 1) == Some(&0x0C)
            {
                p.to -= 1;
            }
            let last = i + 1 == sections.len();
            let xml = self.paras(
                book,
                &plain,
                [0.0; 2],
                if last { None } else { Some(&sheet) },
            );
            out.push_str(&xml);
            if last {
                out.push_str(&sheet.xml());
            }
        }
        out
    }

    fn bands(&self, book: &mut Book, bands: &[Band<'_>], sheet: &mut Sheet) {
        // 页眉页脚的缩进从纸边量起，正文从版心量起。
        let shift = [sheet.margins[1], sheet.margins[3]];
        let write =
            |book: &mut Book, which: usize, kind: &str, pick: &dyn Fn(&Band<'_>) -> bool| {
                let mine: Vec<Span<'_>> = bands
                    .iter()
                    .filter(|b| b.which == which && pick(b))
                    .map(|b| b.para)
                    .collect();
                if mine.is_empty() {
                    return String::new();
                }
                let path = book.band(which);
                book.part.clone_from(&path);
                let xml = self.paras(book, &mine, shift, None);
                book.part.clear();
                book.hang(which, &path, kind, &xml)
            };
        let two = bands.iter().any(|b| b.odd != b.even);
        for which in 0..2 {
            sheet.refs += &write(book, which, "default", &|b| b.odd);
            if two {
                book.even = true;
            }
            if book.even {
                sheet.refs += &write(book, which, "even", &|b| b.even);
            }
        }
        if bands.iter().any(|b| !b.first) {
            sheet.title = true;
            for which in 0..2 {
                sheet.refs += &write(book, which, "first", &|b| b.first);
            }
        }
    }

    /// 每一节到哪儿为止、用什么纸。
    fn sections(&self) -> Vec<(usize, Sheet)> {
        let b = self.b;
        let usual = Sheet {
            margins: [72.0, 90.0, 72.0, 90.0],
            head: 54.0,
            foot: 54.0,
            ..Sheet::default()
        };
        let page = usize::from(u16_at(b, 24).unwrap_or(0)) * PAGE;
        let mut out = Vec::new();
        let next = usize::from(u16_at(b, 26).unwrap_or(0)) * PAGE;
        if page > 0 && page != next {
            let count = u16_at(b, page).unwrap_or(0);
            // Write 只有一节，表里另有一条收尾的。
            let count = if self.dos { count } else { count.min(1) };
            for i in 0..usize::from(count).min(10_000) {
                let at = page + 4 + i * 10;
                let (Some(to), Some(look)) = (u32_at(b, at), u32_at(b, at + 6)) else {
                    break;
                };
                let to = if self.dos {
                    (to as usize).saturating_add(PAGE).min(self.end)
                } else {
                    self.end
                };
                let sheet = self.sheet(look as usize, &usual);
                if out.last().is_none_or(|(last, _)| to > *last) {
                    out.push((to, sheet));
                }
            }
        }
        match out.last_mut() {
            Some(last) => last.0 = self.end,
            None => out.push((self.end, usual)),
        }
        out
    }

    fn sheet(&self, at: usize, usual: &Sheet) -> Sheet {
        let mut s = usual.clone();
        if at == 0xFFFF_FFFF {
            return s;
        }
        let Some(&n) = self.b.get(at) else { return s };
        let Some(d) = self.b.get(at..at + 1 + usize::from(n)) else {
            return s;
        };
        let get = |i: usize| u16_at(d, i).map(|v| f64::from(v) / 20.0);
        if let (Some(h), Some(w)) = (get(3), get(5))
            && (72.0..=3200.0).contains(&h)
            && (72.0..=3200.0).contains(&w)
        {
            (s.w, s.h) = (w, h);
        }
        if let Some(v) = u16_at(d, 7).filter(|v| *v != 0xFFFF) {
            s.start = Some(v.into());
        }
        if let (Some(top), Some(tall)) = (get(9), get(11))
            && tall > 18.0
            && top + tall <= s.h + 1.0
        {
            s.margins[0] = top;
            s.margins[2] = (s.h - top - tall).max(0.0);
        }
        if let (Some(left), Some(wide)) = (get(13), get(15))
            && wide > 18.0
            && left + wide <= s.w + 1.0
        {
            s.margins[1] = left;
            s.margins[3] = (s.w - left - wide).max(0.0);
        }
        if let Some(v) = get(19).filter(|v| *v < s.h) {
            s.head = v;
        }
        if let Some(v) = get(21).filter(|v| *v < s.h) {
            // 页脚的位置从纸的上边量。
            s.foot = if v > s.h / 2.0 { s.h - v } else { v };
        }
        if self.dos {
            s.kind = match u8_at(d, 2).map(|v| v & 7) {
                Some(0) => "continuous",
                Some(1) => "nextColumn",
                _ => "nextPage",
            };
            let many = u8_at(d, 18).unwrap_or(1);
            if (2..=20).contains(&many) {
                let gap = get(23).unwrap_or(36.0);
                let wide = (s.room() - gap * f64::from(many - 1)) / f64::from(many);
                if wide > 9.0 {
                    s.columns = vec![(wide, gap); many.into()];
                }
            }
        }
        s
    }

    /// 连着的几段；`last` 是写在最后一段里的分节。
    fn paras(
        &self,
        book: &mut Book,
        paras: &[Span<'_>],
        shift: [f64; 2],
        last: Option<&Sheet>,
    ) -> String {
        let mut out = Vec::new();
        // 换页的字单独记着，换成“下一段从新的一页开始”，免得多出一个空行。
        let mut fresh = false;
        for p in paras {
            if is_picture(p.look, self.dos) {
                out.push(self.picture(book, p, shift));
                continue;
            }
            // 一条里可能有好几段。
            let mut from = p.from;
            while from < p.to {
                let to = stop(self.b, from, p.to);
                let turn = self.b[to - 1] == 0x0C;
                let end = if turn { to - 1 } else { to };
                if end > from {
                    out.push(self.para(book, p.look, (from, end), shift, fresh));
                    fresh = false;
                } else if fresh {
                    out.push("<p><pPr><pageBreakBefore/></pPr></p>".to_owned());
                }
                fresh |= turn;
                from = to;
            }
        }
        if fresh {
            out.push("<p><pPr><pageBreakBefore/></pPr></p>".to_owned());
        }
        if let Some(s) = last {
            let sect = s.xml();
            match out.last_mut().and_then(|p| Some((p.find("</pPr>")?, p))) {
                Some((i, p)) => p.insert_str(i, &sect),
                None => out.push(format!("<p><pPr>{sect}</pPr></p>")),
            }
        }
        out.concat()
    }

    fn para(
        &self,
        book: &mut Book,
        look: &[u8],
        (from, to): (usize, usize),
        shift: [f64; 2],
        fresh: bool,
    ) -> String {
        let mut runs = Runs::default();
        let mut tall: f64 = 0.0;
        let mut last: &[u8] = &[];
        let at = self.chars.partition_point(|s| s.to <= from);
        let mut done = from;
        for s in &self.chars[at..] {
            if s.from >= to {
                break;
            }
            let (a, z) = (s.from.max(from), s.to.min(to));
            tall = tall.max(self.words(book, &mut runs, s.look, a, z));
            last = s.look;
            done = z;
        }
        if done < to {
            tall = tall.max(self.words(book, &mut runs, &[], done, to));
        }
        let mut layout = self.layout(look, shift, tall);
        layout.fresh = fresh;
        let mut inner = runs.take();
        if inner.is_empty() {
            // 空段落的高矮要看它的字多大。
            inner = run(&self.look(last), "");
        }
        format!("<p>{}{inner}</p>", layout.xml())
    }

    /// 一截样子相同的字；返回字有多大。
    fn words(&self, book: &mut Book, runs: &mut Runs, d: &[u8], from: usize, to: usize) -> f64 {
        let look = self.look(d);
        let special = u8_at(d, 3).is_some_and(|v| v & 0x40 != 0);
        let b = &self.b[from..to];
        if special {
            for (i, c) in b.iter().enumerate() {
                match (c, self.dos) {
                    (1, _) => runs.raw(&field(&look, "PAGE", "1")),
                    (2, true) => runs.raw(&field(&look, "DATE", "")),
                    (3, true) => runs.raw(&field(&look, "TIME", "")),
                    (4 | 5, true) => {
                        if let Some(n) = self.notes.iter().find(|n| n.0 == from + i) {
                            runs.raw(&self.note(book, &look, *n, None));
                        }
                    }
                    _ => {}
                }
            }
            return look.size;
        }
        // 自己写的脚注记号：样式说明了它是脚注。
        if self.dos
            && matches!(u8_at(d, 0).map(|v| v >> 1), Some(13 | 26))
            && let Some(n) = self.notes.iter().find(|n| n.0 >= from && n.0 < to)
        {
            let mark = self.plain(b);
            runs.raw(&self.note(book, &look, *n, Some(&mark)));
            return look.size;
        }
        runs.text(&look, &self.plain(b));
        look.size
    }

    /// 字节换成文字，控制字符换成 [`super::words`] 认得的。
    fn plain(&self, b: &[u8]) -> String {
        let mut out = String::new();
        for part in b.split_inclusive(|c| *c < 32) {
            let (text, code) = match part.split_last() {
                Some((c, rest)) if *c < 32 => (rest, *c),
                _ => (part, 0),
            };
            if !text.is_empty() {
                out += &self.charset.text(text);
            }
            match code {
                9 => out.push('\t'),
                11 => out.push('\n'),
                12 => out.push('\u{0C}'),
                14 if self.dos => out.push('\u{0E}'),
                15 if self.dos => out.push('\u{2014}'),
                30 => out.push(if self.dos { '\u{2011}' } else { ' ' }),
                31 => out.push('\u{AD}'),
                _ => {}
            }
        }
        out
    }

    fn look(&self, d: &[u8]) -> Look {
        let get = |i: usize| u8_at(d, i).unwrap_or(0);
        let mut l = Look {
            bold: get(1) & 1 != 0,
            italic: get(1) & 2 != 0,
            under: get(3) & 1,
            size: match u8_at(d, 2) {
                Some(v @ 2..) => f64::from(v) / 2.0,
                _ => 12.0,
            },
            rise: match get(5) {
                0 => 0,
                1..=127 => 1,
                _ => -1,
            },
            ..Look::default()
        };
        let mut font = usize::from(get(1) >> 2);
        if self.dos {
            l.strike = get(3) & 2 != 0;
            if get(3) & 4 != 0 {
                l.under = 2;
            }
            match get(3) & 0x30 {
                0x10 => l.caps = true,
                0x30 => l.small = true,
                _ => {}
            }
            l.hidden = get(3) & 0x80 != 0;
            l.color = ink(get(6) & 7);
            l.font = match font {
                7..=10 => "Arial",
                16..=47 => "Times New Roman",
                56.. => "Symbol",
                _ => "Courier New",
            }
            .to_owned();
        } else {
            font |= usize::from(get(4) & 7) << 6;
            l.font = match self.fonts.get(font).or(self.fonts.first()) {
                Some(f) => modern(f).to_owned(),
                None => "Arial".to_owned(),
            };
        }
        l
    }

    fn layout(&self, d: &[u8], shift: [f64; 2], size: f64) -> Layout {
        let get = |i: usize| f64::from(i16_at(d, i).unwrap_or(0)) / 20.0;
        let byte = |i: usize| u8_at(d, i).unwrap_or(0);
        // Word for DOS 有一位说“从版心量”。
        let shift = if self.dos && byte(1) & 0x20 != 0 {
            [0.0; 2]
        } else {
            shift
        };
        let mut l = Layout {
            align: ["left", "center", "right", "both"][usize::from(byte(1) & 3)],
            left: get(6) - shift[0],
            right: get(4) - shift[1],
            first: get(8),
            ..Layout::default()
        };
        let line = i16_at(d, 10).map_or(12.0, |v| f64::from(v) / 20.0);
        l.line = if self.dos {
            l.before = get(12);
            l.after = get(14);
            l.whole = byte(1) & 4 != 0;
            l.next = byte(1) & 8 != 0;
            (l.edges, l.back) = edges(byte(16), byte(17), byte(18), byte(19));
            // 写的是每行多高；字比它高的，让字撑开。
            match line {
                v if v <= 0.0 => Line::Plain,
                v if v >= size => Line::Exact(v),
                v => Line::Least(v),
            }
        } else {
            match line {
                v if v <= 0.0 || v == 12.0 => Line::Plain,
                v => Line::Times(v / 12.0),
            }
        };
        for t in d.get(22..).unwrap_or_default().chunks_exact(4).take(20) {
            let at = f64::from(u16::from_le_bytes([t[0], t[1]])) / 20.0;
            if at == 0.0 {
                break;
            }
            l.tabs.push(Tab {
                at: at - shift[0],
                kind: match (t[2] & 3, self.dos) {
                    (3, _) => "decimal",
                    (1, true) => "center",
                    (2, true) => "right",
                    _ => "left",
                },
                lead: match (t[2] >> 3 & 3, self.dos) {
                    (1, true) => "dot",
                    (2, true) => "hyphen",
                    (3, true) => "underscore",
                    _ => "none",
                },
            });
        }
        l
    }

    /// 脚注的表：每条是正文里的位置和注文的位置，最后一条只说明到哪儿为止。
    fn footnotes(&self, page: usize, next: usize) -> Vec<(usize, usize, usize)> {
        if page == 0 || page == next {
            return Vec::new();
        }
        let at = page * PAGE;
        let count = usize::from(u16_at(self.b, at).unwrap_or(0));
        let place = |i: usize| {
            let p = |k: usize| Some(u32_at(self.b, at + 4 + i * 8 + k)? as usize + PAGE);
            Some((p(0)?, p(4)?))
        };
        let list: Vec<(usize, usize)> = (0..count).map_while(place).collect();
        let mut out: Vec<(usize, usize, usize)> = list
            .windows(2)
            .map(|w| (w[0].0, w[0].1, w[1].1))
            .filter(|n| n.0 < self.end && n.1 < n.2 && n.2 <= self.end)
            .collect();
        // 没有收尾的那一条：最后一条的注文到文字结束为止。
        if let Some(&(r, f)) = list.last()
            && r < self.end
            && f < self.end
            && self.is_note(f)
        {
            out.push((r, f, self.end));
        }
        out
    }

    /// 注文的开头是不是脚注的记号。
    fn is_note(&self, at: usize) -> bool {
        self.b.get(at) == Some(&5)
    }

    fn note(
        &self,
        book: &mut Book,
        look: &Look,
        (_, from, to): (usize, usize, usize),
        mark: Option<&str>,
    ) -> String {
        let mut inner = String::new();
        let old = std::mem::replace(&mut book.part, Book::note_part(0).to_owned());
        for p in &self.paras {
            if p.from >= to || p.to <= from {
                continue;
            }
            let mut at = p.from.max(from);
            let end = p.to.min(to);
            while at < end {
                let next = stop(self.b, at, end);
                let one = self.para(book, p.look, (at, next), [0.0; 2], false);
                // 开头要补上编号：文件里那个记号字读的时候去掉了。
                let one = if inner.is_empty() && mark.is_none() {
                    let mut l = look.clone();
                    l.rise = 1;
                    one.replacen("</pPr>", &format!("</pPr>{}", run(&l, "<footnoteRef/>")), 1)
                } else {
                    one
                };
                inner += &one;
                at = next;
            }
        }
        book.part = old;
        book.note(0, &inner, look, mark)
    }

    /// Write 里的图：段落的字节就是图本身。
    fn picture(&self, book: &mut Book, p: &Span<'_>, shift: [f64; 2]) -> String {
        let mut layout = self.layout(p.look, shift, 12.0);
        layout.first = 0.0;
        layout.line = Line::Plain;
        let d = &self.b[p.from..p.to];
        let get = |i: usize| u16_at(d, i).map_or(0.0, f64::from);
        let mut size = (get(10) / 20.0, get(12) / 20.0);
        let (mx, my) = (get(36), get(38));
        let Some((image, own)) = shown(d) else {
            book.parts.skipped += 1;
            return format!("<p>{}</p>", layout.xml());
        };
        // 位图写的是原来的大小，要乘上缩放；图元文件和对象写的就是最后的大小。
        if (size.0 < 1.0 || size.1 < 1.0) && own.0 > 0.0 {
            size = own;
        }
        if mx > 10.0 && my > 10.0 && (mx, my) != (1000.0, 1000.0) {
            size = (size.0 * mx / 1000.0, size.1 * my / 1000.0);
        }
        let size = (size.0.clamp(1.0, 3000.0), size.1.clamp(1.0, 3000.0));
        if layout.align == "left" {
            layout.left += get(8) / 20.0;
        }
        let xml = book.image(&image, size, None::<Spot>, "");
        format!("<p>{}{xml}</p>", layout.xml())
    }
}

/// 图的内容，和它自己说的大小（磅，不知道就是 0）。
fn shown(d: &[u8]) -> Option<(Vec<u8>, (f64, f64))> {
    match u16_at(d, 0)? {
        0xE4 => object(d.get(40..)?),
        0xE3 => {
            let n = u32_at(d, 32)? as usize;
            let bits = d.get(40..)?;
            let bits = &bits[..bits.len().min(n.max(1))];
            let own = |i: usize| f64::from(u16_at(d, i).unwrap_or(0)) * 0.75;
            Some((escher::raster(d.get(16..30)?, bits)?, (own(18), own(20))))
        }
        // 其余的数是图元文件的几种坐标方式。
        _ => {
            let n = u32_at(d, 32)? as usize;
            let raw = d.get(40..)?;
            let raw = if n >= 18 && n <= raw.len() {
                &raw[..n]
            } else {
                raw
            };
            raw.starts_with(&[1, 0]).then(|| (raw.to_vec(), (0.0, 0.0)))
        }
    }
}

/// 早期的 OLE 对象：静态的图，或者带着一张图的嵌入内容。
fn object(d: &[u8]) -> Option<(Vec<u8>, (f64, f64))> {
    fn word<'a>(d: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
        let n = u32_at(d, *at)? as usize;
        let s = d.get(*at + 4..(*at + 4).checked_add(n)?)?;
        *at += 4 + n;
        Some(s.split(|c| *c == 0).next().unwrap_or_default())
    }
    let mut at = 0;
    // 外面一层是内容，后面可能还跟着一层“显示成什么样”。
    for _ in 0..3 {
        if u32_at(d, at)? != 0x501 {
            return None;
        }
        let kind = u32_at(d, at + 4)?;
        at += 8;
        let class = word(d, &mut at)?.to_vec();
        if kind == 1 || kind == 2 {
            word(d, &mut at)?;
            word(d, &mut at)?;
            if kind == 1 {
                // 链接：网络名、更新方式。
                word(d, &mut at)?;
                at += 8;
                continue;
            }
            let n = u32_at(d, at)? as usize;
            let own = d.get(at + 4..(at + 4).checked_add(n)?)?;
            if own.starts_with(b"BM") {
                return Some((own.to_vec(), (0.0, 0.0)));
            }
            at += 4 + n;
            continue;
        }
        // 百分之一毫米。
        let mm = |v: u32| f64::from((v as i32).unsigned_abs()) * 72.0 / 2540.0;
        let size = (mm(u32_at(d, at)?), mm(u32_at(d, at + 4)?));
        let n = u32_at(d, at + 8)? as usize;
        let body = d.get(at + 12..)?;
        let body = &body[..body.len().min(n)];
        let image = match &class[..] {
            b"METAFILEPICT" => body.get(8..)?.to_vec(),
            b"BITMAP" => escher::raster(body, body.get(10..)?)?,
            b"DIB" => escher::bitmap(body)?,
            _ => return None,
        };
        return Some((image, size));
    }
    None
}

/// Windows 3.x 自带的几种点阵字体，换成现在有的。
fn modern(f: &str) -> &str {
    match f.to_ascii_lowercase().as_str() {
        "helv" | "helvetica" => "Arial",
        "tms rmn" | "times" => "Times New Roman",
        "courier" => "Courier New",
        "system" | "ms sans serif" => "Microsoft Sans Serif",
        "terminal" | "fixedsys" => "Consolas",
        _ => f,
    }
}

/// Word for DOS 的八种颜色；黑的不用说。
fn ink(n: u8) -> Option<Rgb> {
    Some(match n {
        1 => [0xC0, 0, 0],
        2 => [0, 0x80, 0],
        3 => [0, 0, 0xC0],
        4 => [0x80, 0, 0x80],
        5 => [0xC0, 0, 0xC0],
        6 => [0x80, 0x80, 0],
        7 => [0xFF; 3],
        _ => return None,
    })
}

/// 段落的边框和底色。
fn edges(rhc: u8, border: u8, shade: u8, pos: u8) -> (Edges, Option<Rgb>) {
    let mut out = Edges::default();
    let sides = match rhc >> 4 & 3 {
        0 => 0,
        // 整个框起来。
        1 => 15,
        _ => border & 15,
    };
    let (kind, width) = match rhc >> 6 {
        0 => ("single", 0.75),
        1 => ("single", 1.5),
        2 => ("double", 0.75),
        _ => ("single", 6.0),
    };
    let color = ink(border >> 4 & 7).unwrap_or_default();
    // 从低到高：左、右、上、下。
    for (bit, side) in [(1, 1), (2, 3), (4, 0), (8, 2)] {
        if sides & bit != 0 {
            out[side] = Some(Edge { kind, width, color });
        }
    }
    let dark = f64::from((shade & 0x7F).min(100)) / 100.0;
    let back = (dark > 0.0).then(|| {
        let c = ink(pos >> 4 & 7).unwrap_or_default();
        c.map(|v| (f64::from(v) * dark + 255.0 * (1.0 - dark)).round() as u8)
    });
    (out, back)
}

#[cfg(test)]
mod tests;
