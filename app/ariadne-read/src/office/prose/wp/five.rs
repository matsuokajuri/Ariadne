//! WordPerfect 5.0、5.1、5.2。和 6 版差不多，字体表和图片放在文件前面的几个包里，
//! 页眉、注文就写在码的里面。数都是低位在前。

use std::collections::HashSet;

use super::flow::{Column, EVEN, Flow, ODD, Slot, aligned};
use super::{UNIT, font_name, le2, le4, sets, u1};
use crate::office::prose::{Spot, Tab};
use crate::office::xml::Package;
use crate::wpg;
use ariadne_lang::t;

struct Five<'a> {
    /// 每种字体的名字和大小。
    fonts: Vec<(String, f64)>,
    pictures: Vec<&'a [u8]>,
}

/// 文件前面的包：一块五项，块和块用指针连着。
fn packs(b: &[u8]) -> Vec<(usize, &[u8])> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut at = 16;
    while seen.insert(at) && (le2(b, at), le2(b, at + 2), le2(b, at + 4)) == (0xFFFB, 5, 50) {
        for i in 1..5 {
            let e = at + 10 * i;
            let (kind, size, from) = (le2(b, e), le4(b, e + 2), le4(b, e + 6));
            if kind != 0
                && kind != 0xFFFF
                && let Some(d) = b.get(from..from + size)
            {
                out.push((kind, d));
            }
        }
        at = match le4(b, at + 6) {
            0 => break,
            n => n,
        };
    }
    out
}

pub fn read(b: &[u8], body: &[u8]) -> Package {
    let packs = packs(b);
    let find = |k: usize| packs.iter().find(|p| p.0 == k).map(|p| p.1);
    // 5.1 版的字体表比 5.0 的多几项。
    let (list, size_at) = match find(0x0F) {
        Some(d) => (d, 47),
        None => (find(2).unwrap_or_default(), 22),
    };
    let names = find(7).unwrap_or_default();
    let fonts = list
        .chunks_exact(86)
        .map(|e| {
            let name = names.get(le2(e, 18)..).unwrap_or_default();
            let end = name.iter().position(|c| *c == 0).unwrap_or(0);
            let name: String = name[..end].iter().map(|c| char::from(*c)).collect();
            (font_name(&name), le2(e, size_at) as f64 / 50.0)
        })
        .collect();
    let mut pictures = Vec::new();
    if let Some(d) = find(8) {
        let n = le2(d, 0);
        let mut at = 2 + 4 * n;
        for i in 0..n {
            let size = le4(d, 2 + 4 * i);
            let Some(p) = d.get(at..at.saturating_add(size)) else {
                break;
            };
            pictures.push(p);
            at += size;
        }
    }
    let five = Five { fonts, pictures };
    let mut flow = Flow::new();
    five.font(&mut flow, 0);
    flow.book.base.font.clone_from(&flow.font);
    flow.book.base.size = flow.size;
    five.body(&mut flow, body);
    flow.finish()
}

impl Five<'_> {
    fn font(&self, flow: &mut Flow, n: usize) {
        let Some((name, size)) = self.fonts.get(n) else {
            return;
        };
        if !name.is_empty() {
            flow.font.clone_from(name);
        }
        if *size > 1.0 {
            flow.size = *size;
        }
    }

    fn body(&self, flow: &mut Flow, b: &[u8]) {
        let mut at = 0;
        while let Some(&c) = b.get(at) {
            at += match c {
                // Ctrl+B 是页码。
                2 => {
                    flow.number("PAGE");
                    1
                }
                0x0A | 0x8C | 0x90 | 0x99 => {
                    flow.end();
                    1
                }
                0x0B | 0x0D | 0x93..=0x95 => {
                    flow.text(" ");
                    1
                }
                0x0C => {
                    flow.page_break();
                    1
                }
                0x20..=0x7E => {
                    flow.letter(c.into());
                    1
                }
                0xA0 => {
                    flow.letter('\u{A0}');
                    1
                }
                0xA9..=0xAB => {
                    flow.letter('-');
                    1
                }
                0xAC..=0xAE => {
                    flow.letter('\u{AD}');
                    1
                }
                0..=0xBF | 0xFF => 1,
                0xC0..=0xCF => {
                    const SIZES: [usize; 16] = [4, 9, 11, 3, 3, 5, 6, 7, 4, 5, 6, 6, 8, 10, 10, 12];
                    let size = SIZES[usize::from(c - 0xC0)];
                    match b.get(at..at + size) {
                        Some(g) if g[size - 1] == c => {
                            fixed_size(flow, g);
                            size
                        }
                        _ => 1,
                    }
                }
                0xD0..=0xFE => {
                    let n = le2(b, at + 2);
                    match b.get(at..at + n + 4) {
                        Some(g)
                            if n >= 4 && le2(g, n) == n && g[n + 2] == g[1] && g[n + 3] == c =>
                        {
                            self.group(flow, c, g[1], &g[4..n]);
                            n + 4
                        }
                        _ => 1,
                    }
                }
            };
        }
        flow.end_table();
    }

    fn group(&self, flow: &mut Flow, id: u8, sub: u8, d: &[u8]) {
        let wide = |at: usize| le2(d, at) as f64 * UNIT;
        match (id, sub) {
            (0xD0, 1) => flow.margins(Some(wide(4)), Some(wide(6))),
            (0xD0, 2) => flow.lines(u1(d, 3) as f64 + u1(d, 2) as f64 / 255.0),
            (0xD0, 4) => {
                let (list, relative) = tab_stops(d);
                flow.tab_stops(list, relative);
            }
            (0xD0, 5) => flow.page(|s| (s.margins[0], s.margins[2]) = (wide(4), wide(6))),
            (0xD0, 6) => flow.justify(aligned(u1(d, 1) as u8)),
            (0xD0, 7) => flow.suppress(u1(d, 1) as u8 & 0x3F),
            (0xD0, 8) if u1(d, 0) <= 8 && u1(d, 1) <= 8 => flow.number_at(u1(d, 1) as u8),
            (0xD0, 0x0B) => {
                let (h, w) = (wide(95), wide(97));
                if w > 36.0 && h > 36.0 {
                    let turn = u1(d, 189) == 1 && w < h;
                    flow.page(|s| (s.w, s.h) = if turn { (h, w) } else { (w, h) });
                }
            }
            (0xD1, 0) if !flow.mute => {
                let c = [3, 4, 5].map(|i| u1(d, i) as u8);
                flow.color = (c != [0; 3]).then_some(c);
            }
            (0xD1, 1) if !flow.mute => {
                self.font(flow, u1(d, 25));
                if d.len() >= 30 && le2(d, 28) > 0 {
                    flow.size = le2(d, 28) as f64 / 50.0;
                }
            }
            (0xD2, 0x0B) => define_table(flow, d),
            (0xD5, 0..=3) => {
                let bits = match u1(d, 7) & 7 {
                    0 => 0,
                    n if n & 1 != 0 => ODD | EVEN,
                    n => (n >> 1) as u8,
                };
                let which = usize::from(sub / 2);
                let mut body = String::new();
                if bits != 0
                    && let Some(b) = d.get(18..)
                {
                    let part = flow.book.band(which);
                    body = flow.sub(Some(&part), |f| self.body(f, b));
                }
                flow.band(which, usize::from(sub % 2), bits, body);
            }
            (0xD6, 0 | 1) => {
                let from = if sub == 0 { 15 + 2 * u1(d, 3) } else { 7 };
                let b = d.get(from..).unwrap_or_default();
                flow.note(sub == 1, |f| {
                    f.turn(super::flow::on::SUPER, true);
                    f.mark(sub == 1);
                    f.turn(super::flow::on::SUPER, false);
                    f.text(" ");
                    self.body(f, b);
                });
            }
            (0xD8, 0..=2) => flow
                .book
                .lack(t!("由 WordPerfect 自动生成的编号、日期等内容未显示")),
            (0xDA, 0..=4) => self.frame(flow, d),
            (0xDC, 0) => {
                let flags = u1(d, 0);
                flow.cell(&Slot {
                    cols: (u1(d, 2) & 0x7F).max(1),
                    bound: u1(d, 2) & 0x80 != 0,
                    rows: u1(d, 3).max(1),
                    stand: ((flags & 0x0C) >> 2) as u8,
                    on: (flags & 2 != 0).then_some(le2(d, 8) as u32),
                    align: (flags & 1 != 0).then_some(u1(d, 10) as u8 & 7),
                    ..Slot::default()
                });
            }
            (0xDC | 0xDD, 1) | (0xDD, 3) => flow.row(None, false),
            (0xDC | 0xDD, 2) => flow.end_table(),
            _ => {}
        }
    }

    /// 图框。
    fn frame(&self, flow: &mut Flow, d: &[u8]) {
        let wide = |at: usize| le2(d, at) as f64 * UNIT;
        let picture = (u1(d, 48) & 0x80 != 0)
            .then(|| self.pictures.get(le2(d, 109)))
            .flatten()
            .and_then(|p| wpg::embed(p));
        let Some((bytes, real)) = picture else {
            flow.book.lack(t!("图框中的文字、表格和公式未显示"));
            return;
        };
        let size = match (wide(4), wide(6)) {
            (w, h) if w > 2.0 && h > 2.0 => (w, h),
            (w, _) if w > 2.0 => (w, w * real.1 / real.0.max(1.0)),
            _ => real,
        };
        let spot = spot(
            flow,
            [u1(d, 2), u1(d, 3)],
            (wide(8), super::signed(le2(d, 10))),
            size.1,
        );
        flow.image(&bytes, size, spot);
    }
}

/// 图框摆在哪儿：`how` 是钉在哪儿、竖直和水平怎么放。
fn spot(flow: &Flow, how: [usize; 2], (x, y): (f64, f64), h: f64) -> Option<Spot> {
    let kind = how[0] & 3;
    if kind == 2 {
        return None;
    }
    let (_, ph, m) = flow.paper();
    let mut s = Spot {
        from: ["margin", if kind == 1 { "margin" } else { "paragraph" }],
        x,
        y,
        align: ["", ""],
        wrap: "square",
    };
    match how[1] & 3 {
        1 => s.align[0] = "right",
        2 => s.align[0] = "center",
        3 => s.align[0] = "center",
        _ => {}
    }
    if kind == 1 {
        match (how[0] >> 2) & 7 {
            0 | 2 if y == 0.0 => s.align[1] = "center",
            3 => (s.from[1], s.y) = ("page", ph - m[2] - h + y),
            4 => s.from[1] = "page",
            _ => {}
        }
        if (how[0] >> 2) & 7 == 0 {
            s.wrap = "topAndBottom";
        }
    }
    Some(s)
}

fn define_table(flow: &mut Flow, d: &[u8]) {
    let skip = 5 * le2(d, 2);
    let at = |v: usize| v + skip;
    let n = le2(d, at(26));
    if n == 0 || n > 32 {
        return;
    }
    let wide = |v: usize| le2(d, v) as f64 * UNIT;
    let list: Vec<Column> = (0..n)
        .map(|i| Column {
            width: wide(at(48) + 2 * i),
            on: le2(d, at(48) + 2 * n + 2 * i) as u32,
            align: u1(d, at(48) + 4 * n + i) as u8 & 7,
        })
        .collect();
    flow.table(
        &list,
        u1(d, at(24)) as u8 & 7,
        wide(at(46)),
        [wide(at(32)), wide(at(34))],
    );
}

/// 5.x 版的码里写着旧的和新的两份制表位，新的在后面。
fn tab_stops(d: &[u8]) -> (Vec<Tab>, bool) {
    let shift = if d.len() >= 204 { le2(d, 202) } else { 0xFFFF };
    let relative = shift != 0xFFFF;
    let shift = if relative { shift as f64 * UNIT } else { 0.0 };
    let list = (0..40)
        .map_while(|i| match le2(d, 100 + 2 * i) {
            0xFFFF => None,
            at => {
                let kind = u1(d, 180 + i / 2) >> if i % 2 == 0 { 4 } else { 0 };
                Some(Tab {
                    at: at as f64 * UNIT - shift,
                    kind: ["left", "center", "right", "decimal"][kind & 3],
                    lead: if kind & 4 != 0 { "dot" } else { "none" },
                })
            }
        })
        .collect();
    (list, relative)
}

/// 长度固定的码。
fn fixed_size(flow: &mut Flow, g: &[u8]) {
    let place = |at: usize| {
        let v = le2(g, at);
        (v != 0 && v < 0xFFFE).then_some(v as f64 * UNIT)
    };
    match g[0] {
        0xC0 => {
            if let Some(s) = sets::letter(g[2], g[1], true) {
                flow.text(&s);
            } else {
                flow.letter('\u{FFFD}');
            }
        }
        0xC1 => {
            let at = place(4);
            match (g[1] & 0xE8) >> 3 {
                8 => flow.tab("decimal", at),
                9 => flow.tab("right", at),
                0x0C => flow.flush(),
                0x10 => flow.back(at),
                0x18 | 0x19 if at.is_some() => flow.tab("center", at),
                0x18 | 0x19 | 0x1C => flow.center(),
                _ => flow.tab("left", at),
            }
        }
        0xC2 => flow.indent(place(6), g[1] & 1 != 0),
        0xC3 if g[1] < 16 => flow.turn(1 << g[1], true),
        0xC4 if g[1] < 16 => flow.turn(1 << g[1], false),
        _ => {}
    }
}
