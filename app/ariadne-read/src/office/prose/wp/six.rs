//! WordPerfect 6 以后的。文件前面是一张零件表（字体、图片、页眉和注文的内容），
//! 后面是正文；正文里的码用编号引用那些零件。数都是低位在前。

use std::collections::HashSet;

use super::flow::{Column, EVEN, Flow, ODD, Slot, aligned, on};
use super::{UNIT, fixed, font_name, le2, le4, mixed, sets, shaded, signed, u1};
use crate::office::prose::{Edge, Rgb, Spot, Tab};
use crate::office::xml::Package;
use crate::wpg;

struct Pack<'a> {
    flags: u8,
    kind: u8,
    data: &'a [u8],
}

struct Six<'a> {
    packs: Vec<Pack<'a>>,
    /// 正在读哪几个零件：自己套自己的不读。
    open: HashSet<usize>,
}

pub fn read(b: &[u8], body: &[u8]) -> Package {
    let at = le2(b, 14).max(16);
    let packs = (0..le2(b, at + 2).saturating_sub(1))
        .map(|i| {
            let e = at + 14 + i * 14;
            let (size, from) = (le4(b, e + 6), le4(b, e + 10));
            Pack {
                flags: u1(b, e) as u8,
                kind: u1(b, e + 1) as u8,
                data: b.get(from..from + size).unwrap_or_default(),
            }
        })
        .collect();
    let mut s = Six {
        packs,
        open: HashSet::new(),
    };
    let mut flow = Flow::new();
    if let Some(p) = s.packs.iter().find(|p| p.kind == 0x25) {
        let (font, size) = (le2(p.data, 2), le2(p.data, 4));
        s.font(&mut flow, font);
        if size > 0 {
            flow.size = size as f64 / 50.0;
        }
        flow.book.base.font.clone_from(&flow.font);
        flow.book.base.size = flow.size;
    }
    s.body(&mut flow, body);
    flow.finish()
}

/// 一个变长的码。
struct Group<'a> {
    id: u8,
    sub: u8,
    /// 引用的零件。
    refs: Vec<usize>,
    /// 全部内容，和其中一定会有的前一段。
    data: &'a [u8],
    core: &'a [u8],
    /// 作者关掉了这个码。
    off: bool,
}

/// 正文里开着的几样东西。
#[derive(Default)]
struct State {
    /// 里面的字不要：页码用域代替，注文的编号自己排。
    hush: bool,
    /// 正在定义的表格。
    columns: Vec<Column>,
    place: (u8, f64),
    pad: [f64; 2],
}

impl<'a> Six<'a> {
    fn pack(&self, id: usize) -> Option<&Pack<'a>> {
        self.packs.get(id.checked_sub(1)?)
    }

    fn font(&self, flow: &mut Flow, id: usize) {
        if let Some(p) = self.pack(id).filter(|p| p.kind == 0x55) {
            set_font(flow, p.data);
        }
    }

    fn body(&mut self, flow: &mut Flow, b: &'a [u8]) {
        let mut st = State::default();
        let mut at = 0;
        while let Some(&c) = b.get(at) {
            at += match c {
                0 | 0xFF => 1,
                0x01..=0x7F => {
                    if !st.hush {
                        flow.letter(if c <= 0x20 { sets::short(c) } else { c.into() });
                    }
                    1
                }
                0x80..=0xCF => {
                    if !st.hush {
                        single(flow, c);
                    }
                    1
                }
                0xD0..=0xEF => match group(&b[at..]) {
                    Some((g, size)) => {
                        self.group(flow, &mut st, &g);
                        size
                    }
                    None => 1,
                },
                _ => {
                    let size = SIZES[usize::from(c - 0xF0)];
                    match b.get(at..at + size) {
                        Some(g) if g[size - 1] == c => {
                            fixed_size(flow, &st, g);
                            size
                        }
                        _ => 1,
                    }
                }
            };
        }
        flow.end_table();
    }

    /// 零件里的一段正文：页眉、注文、文本框。
    fn part(&mut self, flow: &mut Flow, id: usize) {
        let Some(d) = self.pack(id).filter(|p| p.kind == 8).map(|p| p.data) else {
            return;
        };
        if !self.open.insert(id) {
            return;
        }
        let n = le2(d, 0);
        let size: usize = (0..n.min(d.len())).map(|i| le4(d, 6 + 4 * i)).sum();
        let from = 6 + 4 * n;
        if let Some(b) = d.get(from..d.len().min(from.saturating_add(size))) {
            self.body(flow, b);
        }
        self.open.remove(&id);
    }

    fn first(&self, g: &Group<'_>, kind: u8) -> Option<usize> {
        g.refs
            .iter()
            .copied()
            .find(|r| self.pack(*r).is_some_and(|p| p.kind == kind))
    }

    fn group(&mut self, flow: &mut Flow, st: &mut State, g: &Group<'a>) {
        let d = g.data;
        match (g.id, g.sub) {
            (0xD0, _) => self.line(flow, st, g),
            (0xD1, 0 | 1) => {
                let (i, v) = (usize::from(g.sub) * 2, le2(d, 0) as f64 * UNIT);
                flow.page(|s| s.margins[i] = v);
            }
            (0xD1, 2) => flow.suppress(u1(d, 0) as u8),
            (0xD1, 3) => flow.number_at(u1(d, 7) as u8),
            (0xD1, 0x11) => {
                let (h, w) = (le2(d, 3) as f64 * UNIT, le2(d, 5) as f64 * UNIT);
                if w > 36.0 && h > 36.0 {
                    // 宽和长写的是纸怎么放进去的，横放时有的已经换过了。
                    let turn = u1(d, 8) == 1 && w < h;
                    flow.page(|s| (s.w, s.h) = if turn { (h, w) } else { (w, h) });
                }
            }
            (0xD2, 0) => flow.margins(Some(le2(d, 0) as f64 * UNIT), None),
            (0xD2, 1) => flow.margins(None, Some(le2(d, 0) as f64 * UNIT)),
            (0xD2, 2) if !g.off => {
                let list = columns(d, flow.room());
                flow.columns(list);
            }
            (0xD3, 1) => flow.lines(fixed(le4(d, 0))),
            (0xD3, 4) => {
                let (list, relative) = tab_stops(d);
                flow.tab_stops(list, relative);
            }
            (0xD3, 5) => flow.justify(aligned(u1(d, 0) as u8)),
            (0xD3, 0x0A) => {
                let more = if g.core.len() == 6 {
                    le2(d, 4) as f64 * UNIT
                } else {
                    0.0
                };
                flow.gap(fixed(le4(d, 0)), more);
            }
            (0xD3, 0x0B) => flow.first(signed(le2(d, 0))),
            (0xD3, 0x0C) => flow.adjust(0, signed(le2(d, 0))),
            (0xD3, 0x0D) => flow.adjust(1, signed(le2(d, 0))),
            (0xD4, 0x18) if !flow.mute => {
                let c = [0, 1, 2].map(|i| u1(d, i) as u8);
                flow.color = (c != [0; 3]).then_some(c);
            }
            (0xD4, 0x1A) if !flow.mute => {
                match g.refs.first() {
                    Some(r) => self.font(flow, *r),
                    None if d.len() > 32 => set_font(flow, &d[8..]),
                    None => {}
                }
                points(flow, le2(d, 6));
            }
            (0xD4, 0x1B) if !flow.mute => {
                if let Some(r) = g.refs.first() {
                    self.font(flow, *r);
                }
                points(flow, le2(d, 0));
            }
            (0xD4, 0x1D) => {
                if let Some(r) = self.first(g, 0x1B)
                    && let Some(d) = self.pack(r).map(|p| p.data)
                    && le2(d, 0) == 1
                {
                    flow.remark(|f| self.part(f, le2(d, 2)));
                }
            }
            (0xD4, 0x2A) => {
                st.columns.clear();
                st.place = (u1(d, 1) as u8 & 7, le2(d, 2) as f64 * UNIT);
            }
            (0xD4, 0x2B) => flow.table(&st.columns, st.place.0, st.place.1, st.pad),
            (0xD4, 0x2C) if st.columns.len() < 256 => {
                st.pad = [le2(d, 3) as f64 * UNIT, le2(d, 5) as f64 * UNIT];
                st.columns.push(Column {
                    width: le2(d, 1) as f64 * UNIT,
                    on: le4(d, 7) as u32 & 0x3_FFFF,
                    align: u1(d, 11) as u8 & 7,
                });
            }
            (0xD6, 0..=3) => {
                let bits = u1(d, 0) as u8 & (ODD | EVEN);
                let (which, slot) = (usize::from(g.sub / 2), usize::from(g.sub % 2));
                let mut body = String::new();
                if bits != 0
                    && let Some(r) = g.refs.first()
                {
                    let part = flow.book.band(which);
                    body = flow.sub(Some(&part), |f| self.part(f, *r));
                }
                flow.band(which, slot, bits, body);
            }
            (0xD7, 0 | 2) => {
                if let Some(r) = g.refs.first() {
                    flow.note(g.sub == 2, |f| self.part(f, *r));
                }
                st.hush = true;
            }
            (0xD7, _) => st.hush = false,
            (0xD8, 2) => {
                let n = le2(d, 2);
                if n > 0 {
                    flow.start_at(n as u32);
                }
            }
            (0xD9, 2) => {
                const HOW: [&str; 5] = [
                    "decimal",
                    "lowerLetter",
                    "upperLetter",
                    "lowerRoman",
                    "upperRoman",
                ];
                if let Some(h) = HOW.get(u1(d, 1)) {
                    flow.page(|s| s.digits = h);
                }
            }
            (0xDA, n) => {
                if n % 2 == 1 {
                    st.hush = false;
                    return;
                }
                match n {
                    4 | 6 => flow.number("PAGE"),
                    0x14 => flow.number("NUMPAGES"),
                    0x0E | 0x10 if flow.in_note() => flow.mark(n == 0x10),
                    _ => return,
                }
                st.hush = true;
            }
            (0xDF, 0..=2) if !g.off => self.frame(flow, g),
            (0xE0, _) if !g.off => tab(flow, g),
            _ => {}
        }
    }

    /// 换行、换页和表格的格子都是这一组。
    fn line(&mut self, flow: &mut Flow, st: &State, g: &Group<'_>) {
        if st.hush {
            return;
        }
        match g.sub {
            1..=3 => flow.text(" "),
            4..=6 | 0x17..=0x19 | 0x1C => flow.end(),
            7 | 8 | 0x1A | 0x1B => flow.column_break(),
            9 => flow.page_break(),
            0x0A..=0x10 => {
                let (slot, tall, head) = self.cell(g);
                if g.sub != 0x0A {
                    flow.row(tall, head);
                }
                flow.cell(&slot);
            }
            0x11..=0x13 => flow.end_table(),
            _ => {}
        }
    }

    fn cell(&self, g: &Group<'_>) -> (Slot, Option<(f64, bool)>, bool) {
        let mut slot = Slot::default();
        let (mut tall, mut head) = (None, false);
        if let Some(p) = self.first(g, 0x43).and_then(|r| self.pack(r)) {
            let name = 8 + 2 * le2(p.data, 0);
            let from = name + 2 + le2(p.data, name) + 3;
            if from + 8 <= p.data.len() {
                slot.back = back(mixed(p.data, from));
            }
        }
        let mut d = g.core.get(2 + le2(g.core, 0)..).unwrap_or_default();
        while let Some(&k) = d.first() {
            match k {
                0x80 => {
                    let flags = u1(d, 1);
                    head = flags & 4 != 0;
                    if flags & 2 != 0 {
                        tall = Some((le2(d, 2) as f64 * UNIT, flags & 0x10 == 0));
                    }
                }
                0x84 => {
                    let flags = u1(d, 1);
                    slot.stand = u1(d, 3) as u8 & 3;
                    if flags & 1 != 0 {
                        slot.on = Some((le4(d, 4) & 0x3_FFFF) as u32);
                    }
                    if flags & 2 != 0 {
                        slot.align = Some(u1(d, 2) as u8 & 7);
                    }
                }
                0x85 => {
                    slot.bound = u1(d, 1) >= 0x80;
                    slot.cols = (u1(d, 1) & 0x7F).max(1);
                    slot.rows = u1(d, 2).max(1);
                }
                0x86 => slot.back = back(mixed(d, 1)),
                0x87 => slot.line = shaded(d, 1),
                0x8B => slot.open = u1(d, 1) as u8,
                _ => {}
            }
            let size = match k {
                0x80 => 5,
                0x81 | 0x8E | 0x8F => le2(d, 1),
                0x82 | 0x83 | 0x85 => 4,
                0x84 => 9,
                0x86 => 10,
                0x87 | 0x88 => 6,
                0x89 => 11,
                0x8B | 0x8C => 3,
                0x8D => 1,
                _ => break,
            };
            if size == 0 {
                break;
            }
            d = d.get(size..).unwrap_or_default();
        }
        (slot, tall, head)
    }

    /// 图框：里面是图片或者文字。
    fn frame(&mut self, flow: &mut Flow, g: &Group<'a>) {
        let d = g.data;
        let flags = le2(d, 18);
        let mut at = 20;
        let (mut place, mut content): (&[u8], &[u8]) = (&[], &[]);
        for bit in [0x8000, 0x4000, 0x2000] {
            if flags & bit != 0 {
                let n = le2(d, at);
                let v = d.get(at + 2..at + 2 + n).unwrap_or_default();
                match bit {
                    0x4000 => place = v,
                    0x2000 => content = v,
                    _ => {}
                }
                at += 2 + n;
            }
        }
        // 里面是什么，看引用了什么；写明的尺寸只在图片里有。
        let mut own = None;
        if le2(content, 0) != 0 {
            let f = le2(content, 0);
            let mut p = 2 + if f & 0x8000 != 0 { 2 } else { 0 };
            p += usize::from(f & 0x4000 != 0);
            if f & 0x2000 != 0 && le2(content, p + 2) & 0x4000 != 0 {
                let size = |i: usize| le2(content, p + 4 + i) as f64 * UNIT;
                own = Some((size(0), size(2)));
            }
        }
        let p = Place::read(place, g.sub);
        if let Some(r) = self.first(g, 0x40) {
            let Some(file) = self.picture(r) else {
                flow.book.parts.skipped += 1;
                return;
            };
            let Some((bytes, real)) = wpg::embed(file) else {
                flow.book.parts.skipped += 1;
                return;
            };
            let real = own.filter(|s| s.0 > 1.0 && s.1 > 1.0).unwrap_or(real);
            let size = p.size(real);
            let spot = p.spot(flow, size);
            flow.image(&bytes, size, spot);
        } else if let Some(r) = self.first(g, 8) {
            let size = p.size((180.0, 72.0));
            let spot = p.spot(flow, size);
            let edge = Edge {
                kind: "single",
                width: 0.5,
                color: [0; 3],
            };
            flow.text_box(size, spot, Some(&edge), |f| self.part(f, r));
        }
    }

    /// 图片零件底下还有一层，存着文件本身。
    fn picture(&self, id: usize) -> Option<&'a [u8]> {
        let p = self.pack(id)?;
        if p.flags & 1 == 0 {
            return None;
        }
        (0..le2(p.data, 0).min(64))
            .filter_map(|i| self.pack(le2(p.data, 2 + 2 * i)))
            .find(|c| c.kind == 0x6F)
            .map(|c| c.data)
    }
}

/// 白的就是没有底色。
fn back(c: Rgb) -> Option<Rgb> {
    (c != [255; 3]).then_some(c)
}

/// 图框摆在哪儿。
#[derive(Default)]
struct Place {
    general: usize,
    /// 水平、竖直方向的标志和距离。
    across: Option<(usize, f64)>,
    down: Option<(usize, f64)>,
    wide: Option<f64>,
    tall: Option<f64>,
}

impl Place {
    fn read(d: &[u8], sub: u8) -> Place {
        let flags = le2(d, 0);
        let mut at = 2 + if flags & 0x8000 != 0 { 2 } else { 0 };
        // 钉在字上、段落上、页面上，各是 2、1、0。
        let mut p = Place {
            general: 2 - usize::from(sub.min(2)),
            ..Place::default()
        };
        if flags & 0x4000 != 0 {
            let (mask, data) = (u1(d, at), u1(d, at + 1));
            p.general = (p.general & !mask) | (data & mask);
            at += 2;
        }
        if flags & 0x2000 != 0 {
            p.across = Some((u1(d, at), signed(le2(d, at + 1))));
            at += 5;
        }
        if flags & 0x1000 != 0 {
            p.down = Some((u1(d, at), signed(le2(d, at + 1))));
            at += 3;
        }
        for (bit, v) in [(0x0800, &mut p.wide), (0x0400, &mut p.tall)] {
            if flags & bit != 0 {
                if u1(d, at) & 1 == 0 {
                    *v = Some(le2(d, at + 1) as f64 * UNIT).filter(|v| *v > 1.0);
                }
                at += 3;
            }
        }
        p
    }

    /// 只写了一边的，另一边按原来的比例。
    fn size(&self, (w, h): (f64, f64)) -> (f64, f64) {
        match (self.wide, self.tall) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, h * a / w.max(1.0)),
            (None, Some(b)) => (w * b / h.max(1.0), b),
            _ => (w, h),
        }
    }

    fn spot(&self, flow: &Flow, (w, h): (f64, f64)) -> Option<Spot> {
        if self.general & 3 == 2 {
            return None;
        }
        let (pw, ph, m) = flow.paper();
        let page = self.general & 3 == 0;
        let mut s = Spot {
            from: ["margin", if page { "margin" } else { "paragraph" }],
            x: 0.0,
            y: 0.0,
            align: ["", ""],
            wrap: "square",
        };
        match self.across {
            // 没说的靠右，这是图框原来的摆法。
            None => s.align[0] = "right",
            Some((f, x)) => match (f & 3, (f >> 2) & 7) {
                (0, _) => (s.from[0], s.x) = ("page", x),
                (_, 1) => (s.from[0], s.x) = ("page", pw - m[3] - w + x),
                (_, 2) => s.align[0] = "center",
                (_, 3) => s.align[0] = "center",
                _ => s.x = x,
            },
        }
        if let Some((f, y)) = self.down {
            match (f & 3, (f >> 2) & 7) {
                (0, _) => (s.from[1], s.y) = ("page", y),
                (_, 1) if page => (s.from[1], s.y) = ("page", ph - m[2] - h + y),
                (_, 2) if page => s.align[1] = "center",
                _ => s.y = y,
            }
        }
        Some(s)
    }
}

fn group(b: &[u8]) -> Option<(Group<'_>, usize)> {
    let size = le2(b, 2);
    if size < 10 || size > b.len() || le2(b, size - 3) != size || b[size - 1] != b[0] {
        return None;
    }
    let flags = b[4];
    let mut at = 5;
    let mut refs = Vec::new();
    if flags & 0x80 != 0 {
        let n = u1(b, 5);
        refs = (0..n).map(|i| le2(b, 6 + 2 * i)).collect();
        at = 6 + 2 * n;
    }
    let n = le2(b, at);
    let data = b.get(at + 2..size - 3).unwrap_or_default();
    Some((
        Group {
            id: b[0],
            sub: b[1],
            refs,
            data,
            core: &data[..n.min(data.len())],
            off: flags & 0x40 != 0,
        },
        size,
    ))
}

/// 0xF0–0xFE 的码连头带尾有多长。
const SIZES: [usize; 15] = [4, 5, 3, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 8, 8];

/// 一个字节的码。
fn single(flow: &mut Flow, c: u8) {
    match c {
        0x80 | 0xCD..=0xCF => flow.text(" "),
        0x81 => flow.letter('\u{A0}'),
        0x82 | 0x83 => flow.letter('\u{AD}'),
        0x84 => flow.letter('-'),
        0x87 | 0xB7..=0xB9 | 0xCA..=0xCC => flow.end(),
        0xB4 | 0xC7 => flow.page_break(),
        0xB5 | 0xB6 | 0xC8 | 0xC9 => flow.column_break(),
        0xBD..=0xBF => flow.end_table(),
        0xC0..=0xC5 => {
            flow.row(None, false);
            flow.cell(&Slot::default());
        }
        0xC6 => flow.cell(&Slot::default()),
        _ => {}
    }
}

/// 长度固定的码。
fn fixed_size(flow: &mut Flow, st: &State, g: &[u8]) {
    match g[0] {
        0xF0 if !st.hush => {
            if let Some(s) = sets::letter(g[2], g[1], false) {
                flow.text(&s);
            } else {
                flow.letter('\u{FFFD}');
            }
        }
        // 撤销掉的内容还留在文件里。
        0xF1 if g[1] == 0 => flow.mute = true,
        0xF1 if g[1] == 1 => flow.mute = false,
        0xF2 if g[1] < 16 => flow.turn(1 << g[1], true),
        0xF3 if g[1] < 16 => flow.turn(1 << g[1], false),
        0xFB => flow.high(Some(shaded(g, 1))),
        0xFC => flow.high(None),
        _ => {}
    }
}

fn points(flow: &mut Flow, v: usize) {
    if v > 0 {
        flow.size = v as f64 / 50.0;
    }
}

/// 字体的名字：每个字两个字节，是字符集里的编号。
fn set_font(flow: &mut Flow, d: &[u8]) {
    let mut s = String::new();
    for i in 0..le2(d, 22) / 2 {
        let (c, set) = (u1(d, 24 + 2 * i) as u8, u1(d, 25 + 2 * i) as u8);
        if (c, set) == (0, 0) {
            break;
        }
        s += &sets::letter(set, c, false).unwrap_or_default();
    }
    let s = font_name(&s);
    if !s.is_empty() {
        flow.font = s;
    }
}

/// 分栏：每栏的宽和后面的空当。
fn columns(d: &[u8], room: f64) -> Vec<(f64, f64)> {
    let n = u1(d, 5);
    if n < 2 {
        return Vec::new();
    }
    let all: Vec<(bool, f64)> = (0..2 * n - 1)
        .map(|i| {
            let v = le2(d, 7 + 3 * i) as f64;
            if u1(d, 6 + 3 * i) & 1 != 0 {
                (true, v * UNIT)
            } else {
                (false, v / 65536.0)
            }
        })
        .collect();
    let left = (room - all.iter().filter(|v| v.0).map(|v| v.1).sum::<f64>()).max(1.0);
    let real = |i: usize| {
        all.get(i)
            .map_or(0.0, |v| if v.0 { v.1 } else { v.1 * left })
    };
    (0..n)
        .map(|i| (real(2 * i).max(2.0), real(2 * i + 1)))
        .collect()
}

fn tab_stops(d: &[u8]) -> (Vec<Tab>, bool) {
    let relative = u1(d, 0) != 0;
    let shift = if relative {
        le2(d, 1) as f64 * UNIT
    } else {
        0.0
    };
    let mut list: Vec<Tab> = Vec::new();
    for i in 0..u1(d, 3) {
        let (kind, at) = (u1(d, 4 + 3 * i), le2(d, 5 + 3 * i));
        if at == 0xFFFF {
            continue;
        }
        let at = at as f64 * UNIT;
        if kind & 0x80 != 0 {
            // 前一个之后，每隔这么远重复几次。
            let Some(last) = list.last().cloned() else {
                continue;
            };
            for k in 1..=kind & 0x7F {
                if list.len() < 200 {
                    list.push(Tab {
                        at: last.at + at * k as f64,
                        ..last.clone()
                    });
                }
            }
            continue;
        }
        if list.len() < 200 {
            list.push(Tab {
                at: at - shift,
                kind: ["left", "center", "right", "decimal", "bar"]
                    .get(kind & 15)
                    .unwrap_or(&"left"),
                lead: if kind & 0x10 == 0 {
                    "none"
                } else {
                    ["dot", "dot", "hyphen", "underscore"][(kind >> 5) & 3]
                },
            });
        }
    }
    (list, relative)
}

fn tab(flow: &mut Flow, g: &Group<'_>) {
    let at = if g.sub & 0xC0 == 0 || g.data.len() < 2 {
        le2(g.data, 0)
    } else {
        // 位置写在最后，前面有多少说不准。
        le2(g.data, (g.data.len() - 2).min(6))
    };
    let at = (at != 0 && at < 0xFFFE).then_some(at as f64 * UNIT);
    match g.sub >> 3 {
        0 => flow.back(at),
        4 => flow.tab("bar", at),
        6 => flow.indent(at, false),
        7 => flow.indent(at, true),
        8 => flow.center(),
        9 | 0x0A => match at {
            Some(_) => flow.tab("center", at),
            None => flow.center(),
        },
        0x10 | 0x11 => flow.flush(),
        0x12 | 0x13 => flow.tab("right", at),
        0x1A | 0x1B => flow.tab("decimal", at),
        _ => flow.tab("left", at),
    }
}

/// 图形里的一小段字。
pub struct Span {
    pub text: String,
    pub font: String,
    /// 磅。
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub color: Option<Rgb>,
}

/// 只要字和样子：图形（WPG）里的文字也是这样写的，但没有零件表。
pub fn plain(b: &[u8]) -> Vec<Vec<Span>> {
    let mut six = Six {
        packs: Vec::new(),
        open: HashSet::new(),
    };
    // 样子借用排版的那一套，字另外收着。
    let mut flow = Flow::new();
    flow.font = String::new();
    let mut lines: Vec<Vec<Span>> = vec![Vec::new()];
    let mut put = |flow: &Flow, s: &str, end: bool| {
        if end {
            lines.push(Vec::new());
            return;
        }
        let bold = flow.on & on::BOLD != 0;
        let italic = flow.on & on::ITALIC != 0;
        let under = flow.on & (on::UNDER | on::DOUBLE) != 0;
        let Some(line) = lines.last_mut() else { return };
        if let Some(l) = line.last_mut()
            && (l.bold, l.italic, l.under, l.color) == (bold, italic, under, flow.color)
            && l.size == flow.size
            && l.font == flow.font
        {
            l.text.push_str(s);
            return;
        }
        line.push(Span {
            text: s.to_owned(),
            font: flow.font.clone(),
            size: flow.size,
            bold,
            italic,
            under,
            color: flow.color,
        });
    };
    let mut at = 0;
    while let Some(&c) = b.get(at) {
        at += match c {
            0x01..=0x7F => {
                let c = if c <= 0x20 { sets::short(c) } else { c.into() };
                put(&flow, c.encode_utf8(&mut [0; 4]), false);
                1
            }
            0x80 | 0x81 => {
                put(&flow, " ", false);
                1
            }
            0x84 => {
                put(&flow, "-", false);
                1
            }
            0x87 | 0xB7..=0xB9 | 0xCA..=0xCF => {
                put(&flow, "", true);
                1
            }
            0xD0..=0xEF => match group(&b[at..]) {
                Some((g, size)) => {
                    match (g.id, g.sub) {
                        (0xD0, 1..=6 | 0x14 | 0x17..=0x19) => put(&flow, "", true),
                        (0xD4, 0x18 | 0x1A | 0x1B) => {
                            six.group(&mut flow, &mut State::default(), &g);
                        }
                        (0xE0, _) => put(&flow, " ", false),
                        _ => {}
                    }
                    size
                }
                None => 1,
            },
            0xF0..=0xFE => {
                let size = SIZES[usize::from(c - 0xF0)];
                match b.get(at..at + size) {
                    Some(g) if g[size - 1] == c => {
                        if c == 0xF0 {
                            put(
                                &flow,
                                &sets::letter(g[2], g[1], false).unwrap_or_default(),
                                false,
                            );
                        } else {
                            fixed_size(&mut flow, &State::default(), g);
                        }
                        size
                    }
                    _ => 1,
                }
            }
            _ => 1,
        };
    }
    while lines.last().is_some_and(Vec::is_empty) {
        lines.pop();
    }
    lines
}
