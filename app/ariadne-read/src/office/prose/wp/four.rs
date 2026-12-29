//! WordPerfect 4.2。没有文件头，一上来就是正文；左右边距、制表位都按每英寸十个字的格子数。

use super::flow::{EVEN, Flow, ODD, on};
use super::u1;
use crate::office::prose::Tab;
use crate::office::xml::Package;

/// 一格多宽（磅）。
const COLUMN: f64 = 7.2;

/// 各个码连头带尾有多长；0 是不定长的，到下一个同样的字节为止。
const SIZES: [usize; 63] = [
    6, 4, 3, 5, 5, 6, 4, 6, 8, 42, 3, 6, 4, 3, 4, 3, //
    6, 0, 0, 4, 4, 4, 6, 0, 4, 4, 4, 4, 0, 24, 4, 0, //
    4, 3, 0, 150, 6, 23, 11, 3, 3, 0, 0, 0, 4, 0, 44, 18, //
    6, 106, 0, 100, 4, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// `b[at]` 起的一个码有多长；头尾对不上的返回 `None`。
fn size(b: &[u8], at: usize) -> Option<usize> {
    let c = b[at];
    match SIZES.get(usize::from(c.checked_sub(0xC0)?))? {
        0 => {
            let n = b[at + 1..].iter().position(|x| *x == c)?;
            Some(n + 2)
        }
        n => (b.get(at + n - 1) == Some(&c)).then_some(*n),
    }
}

/// 里面的码每一个都对得上，而且至少有一个。
pub fn sniff(b: &[u8]) -> bool {
    if b.len() < 8 || std::str::from_utf8(&b[..b.len().min(4096)]).is_ok() {
        return false;
    }
    let (mut at, mut seen) = (0, 0);
    while let Some(&c) = b.get(at) {
        at += match c {
            0 | 0xFF => return false,
            0xC0.. => {
                let Some(n) = size(b, at) else { return false };
                seen += 1;
                n
            }
            _ => 1,
        };
    }
    seen > 0
}

pub fn read(b: &[u8]) -> Package {
    let mut flow = Flow::new();
    flow.font = "Courier New".to_owned();
    flow.book.base.font.clone_from(&flow.font);
    flow.margins(Some(10.0 * COLUMN), Some(612.0 - 75.0 * COLUMN));
    body(&mut flow, b);
    flow.finish()
}

fn body(flow: &mut Flow, b: &[u8]) {
    let mut at = 0;
    // 只管后面一个字的上标、下标。
    let mut once = 0;
    while let Some(&c) = b.get(at) {
        let bit = |c: u8| match c {
            0x90 | 0x91 => on::REDLINE,
            0x92 | 0x93 => on::STRIKE,
            0x94 | 0x95 => on::UNDER,
            0xB2 | 0xB3 => on::ITALIC,
            _ => on::SHADOW,
        };
        let mut n = 1;
        match c {
            2 => flow.number("PAGE"),
            9 => flow.tab("left", None),
            0x0A | 0x8C | 0x99 => flow.end(),
            0x0B | 0x0D => flow.text(" "),
            0x0C => flow.page_break(),
            0x20..=0x7E => {
                flow.letter(c.into());
                if once != 0 {
                    flow.turn(std::mem::take(&mut once), false);
                }
            }
            0x90 | 0x92 | 0x94 | 0xB2 | 0xB4 => flow.turn(bit(c), true),
            0x91 | 0x93 | 0x95 | 0xB3 | 0xB5 => flow.turn(bit(c), false),
            0x9C => flow.turn(on::BOLD, false),
            0x9D => flow.turn(on::BOLD, true),
            0xA0 => flow.letter('\u{A0}'),
            0xA9..=0xAB => flow.letter('-'),
            0xAC..=0xAE => flow.letter('\u{AD}'),
            0xBC | 0xBD => {
                once = if c == 0xBC { on::SUPER } else { on::SUB };
                flow.turn(once, true);
            }
            0xC0..=0xFE => {
                if let Some(k) = size(b, at) {
                    group(flow, c, &b[at + 1..at + k - 1]);
                    n = k;
                }
            }
            _ => {}
        }
        at += n;
    }
}

fn group(flow: &mut Flow, c: u8, d: &[u8]) {
    let cells = |at: usize| u1(d, at) as f64;
    match c {
        0xC0 => {
            let (l, r) = (cells(2), cells(3));
            if l < r {
                let wide = flow.paper().0;
                flow.margins(Some(l * COLUMN), Some((wide - (r + 1.0) * COLUMN).max(0.0)));
            }
        }
        // 行距按半行算。
        0xC1 => flow.lines(cells(1) / 2.0),
        0xC3 => flow.center(),
        0xC4 if u1(d, 0) == 0x0A || u1(d, 0) == 0x0C => flow.flush(),
        0xC4 => flow.tab("decimal", None),
        0xC9 => {
            // 后一半是新的制表位，一列一个比特。
            let new = d.get(20..40).unwrap_or_default();
            let list = (0..new.len() * 8)
                .filter(|i| new[i / 8] & (0x80 >> (i % 8)) != 0)
                .map(|i| Tab {
                    at: i as f64 * COLUMN,
                    kind: "left",
                    lead: "none",
                })
                .collect();
            flow.tab_stops(list, false);
        }
        0xCC => flow.indent(Some(cells(1) * COLUMN), false),
        0xD1 => band(flow, d),
        0xE1 => {
            let s = letter(u1(d, 0) as u8);
            flow.text(&s);
        }
        0xE2 => note(flow, d),
        _ => {}
    }
}

/// 扩充的字，和 DOS 的字符是一样的，连控制字符的位置上也有图形。
fn letter(c: u8) -> String {
    const LOW: &str = " \u{263A}\u{263B}\u{2665}\u{2666}\u{2663}\u{2660}\u{2022}\u{25D8}\u{25CB}\u{25D9}\u{2642}\u{2640}\u{266A}\u{266C}\u{263C}\u{25B8}\u{25C2}\u{2195}\u{203C}\u{B6}\u{A7}\u{25AC}\u{21A8}\u{2191}\u{2193}\u{2192}\u{2190}\u{2319}\u{2194}\u{25B4}\u{25BE}";
    match LOW.chars().nth(c.into()) {
        Some(c) => c.to_string(),
        None => specular_textdoc::Charset::Cp437.decode(&[c]).into_owned(),
    }
}

/// 页眉、页脚：开头是哪一条、在哪些页上，后面两个 0xFF，再后面是写的时候的左右边距。
fn band(flow: &mut Flow, d: &[u8]) {
    let def = u1(d, 0);
    let bits = match (def >> 2) & 7 {
        0 => 0,
        1 => ODD | EVEN,
        2 => ODD,
        _ => EVEN,
    };
    let which = (def & 2) >> 1;
    let mut b = d.get(1..).unwrap_or_default();
    while let Some(at) = b.iter().take(4).position(|c| *c == 0xFF) {
        b = &b[at + 1..];
    }
    // 末尾是占几行和开头的重复。
    if let Some(at) = b.iter().rposition(|c| *c == 0xFF) {
        b = &b[..at];
    }
    if u1(b, 0) < 0x20 && u1(b, 1) > u1(b, 0) {
        b = &b[2..];
    }
    let mut text = String::new();
    if bits != 0 && !b.is_empty() {
        let part = flow.book.band(which);
        text = flow.sub(Some(&part), |f| body(f, b));
    }
    flow.band(which, def & 1, bits, text);
}

/// 脚注、尾注：前面是排到第几行之类的，到 0xFF 为止；后面两个是边距。
fn note(flow: &mut Flow, d: &[u8]) {
    let end = u1(d, 0) & 2 != 0;
    let Some(at) = d.iter().position(|c| *c == 0xFF) else {
        flow.book.parts.skipped += 1;
        return;
    };
    let b = d.get(at + 3..).unwrap_or_default();
    flow.note(end, |f| {
        f.turn(on::SUPER, true);
        f.mark(end);
        f.turn(on::SUPER, false);
        body(f, b);
    });
}
