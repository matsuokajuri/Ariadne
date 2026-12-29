//! Mac 版的 WordPerfect 2–3.5。码的写法和 5 版相近，但数是高位在前，长度用带小数的磅；
//! 图片放在资源分支里。

use super::flow::{Column, EVEN, Flow, ODD, Slot, aligned, on};
use super::{be2, be4, fixed, sets, u1};
use crate::office::old::escher;
use crate::office::prose::{Spot, Tab};
use crate::office::xml::Package;

struct Mac<'a> {
    /// 资源分支里的图：编号和内容。
    pictures: Vec<(usize, &'a [u8])>,
}

pub fn read(b: &[u8], body: &[u8]) -> Package {
    let mac = Mac {
        pictures: pictures(b).unwrap_or_default(),
    };
    let mut flow = Flow::new();
    mac.body(&mut flow, body);
    flow.finish()
}

fn pictures(b: &[u8]) -> Option<Vec<(usize, &[u8])>> {
    if super::le4(b, 4) <= 16 {
        return None;
    }
    let (data, map) = (16 + be4(b, 16), 16 + be4(b, 20));
    let list = map + be2(b, map + 24);
    let mut out = Vec::new();
    for i in 0..=be2(b, list).min(1000) {
        let e = list + 2 + 8 * i;
        if b.get(e..e + 4)? != b"PICT" {
            continue;
        }
        for k in 0..=be2(b, e + 4).min(10_000) {
            let r = list + be2(b, e + 6) + 12 * k;
            let at = data + (be4(b, r + 4) & 0xFF_FFFF);
            if let Some(d) = b.get(at + 4..at + 4 + be4(b, at)) {
                out.push((be2(b, r), d));
            }
        }
    }
    Some(out)
}

/// 没写的长度是最小的负数。
fn length(d: &[u8], at: usize) -> Option<f64> {
    let v = be4(d, at);
    (v != 0x8000_0000).then(|| fixed(v))
}

impl Mac<'_> {
    fn body(&self, flow: &mut Flow, b: &[u8]) {
        let mut at = 0;
        while let Some(&c) = b.get(at) {
            at += match c {
                0x20..=0x7E => {
                    flow.letter(c.into());
                    1
                }
                0x80 => {
                    flow.end();
                    1
                }
                0x81 => {
                    flow.page_break();
                    1
                }
                0x82 => {
                    flow.tab("left", None);
                    1
                }
                0x83 => {
                    flow.back(None);
                    1
                }
                0x84 | 0x85 => {
                    flow.indent(None, c == 0x85);
                    1
                }
                0x96 => {
                    flow.letter('-');
                    1
                }
                0x97 => {
                    flow.letter('\u{AD}');
                    1
                }
                0xA0 => {
                    flow.letter('\u{A0}');
                    1
                }
                0xC0..=0xCF => {
                    const SIZES: [usize; 16] = [5, 8, 7, 4, 4, 7, 10, 7, 4, 5, 6, 6, 7, 9, 7, 4];
                    let size = SIZES[usize::from(c - 0xC0)];
                    match b.get(at..at + size) {
                        Some(g) if g[size - 1] == c => {
                            fixed_size(flow, g);
                            size
                        }
                        _ => 1,
                    }
                }
                0xD0..=0xEF => {
                    let n = be2(b, at + 2);
                    match b.get(at..at + n + 4) {
                        Some(g)
                            if n >= 4 && be2(g, n) == n && g[n + 2] == g[1] && g[n + 3] == c =>
                        {
                            self.group(flow, c, g[1], &g[4..n]);
                            n + 4
                        }
                        _ => 1,
                    }
                }
                _ => 1,
            };
        }
        flow.end_table();
    }

    fn group(&self, flow: &mut Flow, id: u8, sub: u8, d: &[u8]) {
        match (id, sub) {
            (0xD0, 1) => flow.margins(length(d, 8), length(d, 12)),
            (0xD0, 2) => flow.lines(fixed(be4(d, 4))),
            (0xD0, 4) => {
                let (list, relative) = tab_stops(d);
                flow.tab_stops(list, relative);
            }
            (0xD0, 5) => flow.page(|s| {
                for (side, at) in [(0, 8), (2, 12)] {
                    if let Some(v) = length(d, at) {
                        s.margins[side] = v;
                    }
                }
            }),
            (0xD0, 6) => flow.justify(aligned(u1(d, 1) as u8)),
            (0xD0, 7) => flow.suppress(be2(d, 2) as u8 & 0x3F),
            (0xD0, 0x0C) => flow.first(fixed(be4(d, 4))),
            (0xD1, 0) if !flow.mute => {
                let c = [6, 8, 10].map(|i| u1(d, i) as u8);
                flow.color = (c != [0; 3]).then_some(c);
            }
            (0xD1, 1) if !flow.mute => {
                let name: String = d
                    .get(13..13 + u1(d, 12))
                    .unwrap_or_default()
                    .iter()
                    .filter(|c| c.is_ascii_graphic() || **c == b' ')
                    .map(|c| char::from(*c))
                    .collect();
                if !name.is_empty() {
                    flow.font = name;
                }
            }
            (0xD1, 2) if !flow.mute && be2(d, 2) > 0 => flow.size = be2(d, 2) as f64,
            (0xD2, 1) => {
                let list = columns(d, flow.room());
                flow.columns(list);
            }
            (0xD5, 0..=3) => {
                let from = 16 + be2(d, 14);
                // 和别的版本相反：1 是双页。
                let n = u1(d, from);
                let mut bits = 0;
                if n & 1 != 0 {
                    bits |= EVEN;
                }
                if n & 2 != 0 {
                    bits |= ODD;
                }
                let which = usize::from(sub / 2);
                let mut body = String::new();
                if bits != 0
                    && let Some(b) = d.get(from + 7..)
                {
                    let part = flow.book.band(which);
                    let b = &b[..be2(d, from + 5).min(b.len())];
                    body = flow.sub(Some(&part), |f| self.body(f, b));
                }
                flow.band(which, usize::from(sub % 2), bits, body);
            }
            (0xD6, 0 | 1) => {
                let mut from = 27 + 4 * be2(d, 25);
                from += 2 + 6 * be2(d, from);
                let b = d.get(from..).unwrap_or_default();
                flow.note(sub == 1, |f| self.body(f, b));
            }
            (0xD8, 6) => flow.number("PAGE"),
            (0xD8, 7 | 8) if flow.in_note() => flow.mark(sub == 8),
            (0xDA, 0..=5) => self.frame(flow, d),
            (0xDC, 0 | 1) => flow.text(" "),
            (0xDC, 2 | 3 | 6 | 0x0A | 0x0B) => flow.end(),
            (0xDC, 5 | 7) => flow.page_break(),
            (0xDC, 8 | 9 | 0x14 | 0x15) => flow.column_break(),
            (0xDC, 0x0C | 0x0D) => flow.letter('-'),
            (0xDC, 0x0E | 0x0F) => flow.letter('\u{AD}'),
            (0xDC, 0x16) => flow.cell(&Slot::default()),
            (0xDC, 0x18 | 0x19 | 0x1C | 0x1D) => {
                flow.row(None, false);
                flow.cell(&Slot::default());
            }
            (0xDC, 0x1A | 0x1B) => flow.end_table(),
            (0xE2, 1) => {
                let place = u1(d, 74) as u8 & 7;
                let wide = |at: usize| fixed(be4(d, at));
                let n = u1(d, 98).min(32);
                let list: Vec<Column> = (0..n)
                    .map(|i| Column {
                        width: wide(101 + 10 * i),
                        align: 0,
                        on: 0,
                    })
                    .collect();
                flow.table(&list, place, wide(75), [wide(83), wide(91)]);
                // 第一格前面没有“格子开始”的码。
                flow.row(None, false);
                flow.cell(&Slot::default());
            }
            (0xE2, 2) => flow.reshape(|c| {
                c.cols = be2(d, 0) + 1;
                c.rows = be2(d, 2) + 1;
            }),
            (0xE2, 0x0B) => {
                let c = [0, 2, 4].map(|i| u1(d, i) as u8);
                flow.reshape(|s| s.back = (c != [255; 3]).then_some(c));
            }
            _ => {}
        }
    }

    fn frame(&self, flow: &mut Flow, d: &[u8]) {
        let wide = |at: usize| fixed(be4(d, at));
        let (y, x, w, h) = (wide(52), wide(56), wide(60), wide(64));
        let kind = u1(d, 48);
        let size = (w.clamp(4.0, 2000.0), h.clamp(4.0, 2000.0));
        // 钉在页面上、段落上、字上。
        let spot = (be2(d, 14) & 3 != 2).then_some(Spot {
            from: ["margin", "paragraph"],
            x,
            y,
            align: ["", ""],
            wrap: "square",
        });
        if matches!(kind, 1 | 3) {
            let id = be2(d, 50);
            match self.pictures.iter().find(|p| p.0 == id) {
                Some((_, p)) => flow.image(&escher::pict(p.to_vec()), size, spot),
                None => flow.book.parts.skipped += 1,
            }
            return;
        }
        let mut from = 75 + 8 * u1(d, 74);
        from += 2 + be2(d, from);
        let b = d.get(from + 2..).unwrap_or_default();
        let b = &b[..be2(d, from).min(b.len())];
        if b.is_empty() {
            flow.book.parts.skipped += 1;
        } else {
            flow.text_box(size, spot, None, |f| self.body(f, b));
        }
    }
}

fn columns(d: &[u8], room: f64) -> Vec<(f64, f64)> {
    let mut at = 1;
    if u1(d, 0) != 0 {
        at += (2 * u1(d, 1)).max(1);
    }
    let n = u1(d, at + 1);
    if u1(d, at) == 0 || n < 2 {
        return Vec::new();
    }
    at += 2;
    (0..n)
        .map(|_| {
            let one = (be2(d, at) as f64 / 65536.0 * room, fixed(be4(d, at + 2)));
            at += 6;
            (one.0.max(2.0), one.1.max(0.0))
        })
        .collect()
}

fn tab_stops(d: &[u8]) -> (Vec<Tab>, bool) {
    // 前面可能还有一份旧的。
    let mut at = 0;
    while u1(d, at) != 0xFF {
        if at >= d.len() {
            return (Vec::new(), false);
        }
        at += 5;
    }
    let relative = u1(d, at + 1) & 1 != 0;
    at += 2;
    let mut list: Vec<Tab> = Vec::new();
    while at + 5 <= d.len() && u1(d, at) != 0xFF && list.len() < 200 {
        let (kind, v) = (u1(d, at), fixed(be4(d, at + 1)));
        at += 5;
        if kind & 0x80 != 0 {
            let n = usize::from((kind as u8).wrapping_neg());
            let Some(last) = list.last().cloned() else {
                continue;
            };
            for k in 1..=n {
                if list.len() < 200 {
                    list.push(Tab {
                        at: last.at + v * k as f64,
                        ..last.clone()
                    });
                }
            }
            continue;
        }
        list.push(Tab {
            at: v,
            kind: ["left", "center", "right", "decimal", "bar"]
                .get(kind & 15)
                .unwrap_or(&"left"),
            lead: match kind >> 4 & 7 {
                1 | 2 => "dot",
                3 => "hyphen",
                4 => "underscore",
                _ => "none",
            },
        });
    }
    (list, relative)
}

/// 长度固定的码。
fn fixed_size(flow: &mut Flow, g: &[u8]) {
    let place = |at: usize| Some(fixed(be4(g, at))).filter(|v| *v > 0.0 && *v < 5000.0);
    match g[0] {
        0xC0 => {
            let known = g[1] >= 0x20;
            let s = if known {
                Some(mac_letter(g[1]))
            } else {
                sets::letter(g[2], g[3], true)
            };
            flow.text(s.as_deref().unwrap_or("\u{FFFD}"));
        }
        0xC1 => match g[1] {
            1 if place(3).is_none() => flow.center(),
            1 => flow.tab("center", place(3)),
            2 => flow.flush(),
            3 => flow.back(place(3)),
            4 => flow.text(" "),
            5 => flow.tab("bar", place(3)),
            _ => flow.tab("left", place(3)),
        },
        0xC2 => flow.indent(place(2), g[1] == 1),
        0xC3 => {
            const BITS: [u32; 19] = [
                on::BOLD,
                on::ITALIC,
                on::UNDER,
                on::OUTLINE,
                on::SHADOW,
                0,
                0,
                0,
                on::REDLINE,
                on::STRIKE,
                on::SUB,
                on::SUPER,
                on::DOUBLE,
                1,
                2,
                4,
                8,
                16,
                on::SMALL,
            ];
            if let Some(b) = BITS.get(usize::from(g[1])) {
                flow.turn(*b, g[2] & 1 != 0);
            }
        }
        0xCD if g[1] == 0 => flow.mute = true,
        0xCD if g[1] == 1 => flow.mute = false,
        _ => {}
    }
}

fn mac_letter(c: u8) -> String {
    encoding_rs::MACINTOSH
        .decode_without_bom_handling(&[c])
        .0
        .into_owned()
}
