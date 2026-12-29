//! 第一版的 WPG：DOS 版 WordPerfect 5 用的。原点在左下角，单位是 1/1200 英寸。

use std::fmt::Write;

use super::{
    Art, Canvas, Pen, Point, Rgb, css, fits, i2, indexed, le2, n, palette, polyline, u1, varied,
};
use crate::pixels::Rgba;

/// 每种虚线：画多长、空多长，85 是十分之一英寸。
const DASHES: [&[f64]; 16] = [
    &[],
    &[],
    &[20.0, 5.0],
    &[4.0, 4.0],
    &[12.0, 5.0, 4.0, 5.0],
    &[12.0, 12.0],
    &[9.0, 4.0, 2.0, 4.0, 2.0, 4.0],
    &[7.0, 7.0],
    &[12.0, 4.0, 5.0, 4.0],
    &[22.0, 4.0],
    &[2.0, 2.0],
    &[2.0, 4.0],
    &[6.0, 6.0],
    &[13.0, 4.0, 5.0, 4.0],
    &[16.0, 4.0, 2.0, 4.0],
    &[13.0, 3.0, 3.0, 3.0],
];

/// 字的样子。
#[derive(Default)]
struct Face {
    size: f64,
    align: usize,
    stand: usize,
    color: Rgb,
    turn: f64,
}

pub fn read(b: &[u8]) -> Option<Art> {
    let mut at = 0;
    let mut art: Option<Canvas> = None;
    let mut pen = Pen::default();
    let mut face = Face::default();
    let mut colors = palette(&super::palette::ONE);
    while let Some(&kind) = b.get(at) {
        if kind == 0 {
            break;
        }
        let (size, used) = varied(b, at + 1);
        let from = at + 1 + used;
        let d = &b[from.min(b.len())..(from + size).min(b.len())];
        at = from + size;
        if kind == 0x0F {
            if art.is_some() {
                break;
            }
            art = Canvas::new(le2(d, 2) as f64, le2(d, 4) as f64);
            art.as_ref()?;
            continue;
        }
        let Some(c) = &mut art else { continue };
        let high = c.h;
        let point = |at: usize| -> Point { (i2(d, at), high - i2(d, at + 2)) };
        let points = |at: usize, count: usize| -> Vec<Point> {
            (0..count.min(d.len().saturating_sub(at) / 4))
                .map(|i| point(at + 4 * i))
                .collect()
        };
        let line = Canvas::style(&pen, true, false, false);
        let both = Canvas::style(&pen, true, true, false);
        match kind {
            1 => {
                let color = colors.get(u1(d, 1)).copied().unwrap_or_default();
                pen.fill = if d.first() == Some(&0) {
                    String::new()
                } else {
                    css(color)
                };
                // 2 以后是各种斜线、网点，用淡一些的颜色代替。
                pen.solid = if u1(d, 0) > 1 { 0.5 } else { 1.0 };
            }
            2 => {
                let style = u1(d, 0);
                pen.width = le2(d, 2) as f64;
                pen.line = (style != 0 && pen.width > 0.0)
                    .then(|| colors.get(u1(d, 1)).copied().unwrap_or_default());
                pen.dash = DASHES
                    .get(style)
                    .copied()
                    .unwrap_or_default()
                    .iter()
                    .map(|v| v * 120.0 / 85.0)
                    .collect();
            }
            5 => c.path(&polyline(&points(0, 2), false), &line),
            6 => c.path(&polyline(&points(2, le2(d, 0)), false), &line),
            7 => {
                let (x, y) = point(0);
                let (w, h) = (i2(d, 4), i2(d, 6));
                let list = [(x, y), (x + w, y), (x + w, y - h), (x, y - h)];
                c.path(&polyline(&list, true), &both);
            }
            8 => c.path(&polyline(&points(2, le2(d, 0)), true), &both),
            9 => ellipse(c, d, &line, &both),
            0x0B => match bitmap(d, 0, &colors) {
                Some((p, w, h)) => {
                    // 没说摆在哪儿的，从左上角起按自己的大小。
                    c.pixels(&p, [0.0, 0.0, w, h], "");
                }
                None => c.lost = true,
            },
            0x0C => {
                let bytes = d.get(6..6 + le2(d, 0)).unwrap_or_default();
                words(c, bytes, point(2), &face);
            }
            0x0D => {
                face = Face {
                    size: le2(d, 2) as f64,
                    align: u1(d, 17),
                    stand: u1(d, 18),
                    color: colors.get(u1(d, 19)).copied().unwrap_or_default(),
                    turn: (le2(d, 20) % 360) as f64,
                };
            }
            0x0E => {
                for i in 0..le2(d, 2).min(256) {
                    let e = 4 + 3 * i;
                    if let (Some(to), Some(v)) = (colors.get_mut(le2(d, 0) + i), d.get(e..e + 3)) {
                        to.copy_from_slice(v);
                    }
                }
            }
            0x10 => break,
            0x13 => {
                let list = points(6, le2(d, 4));
                let mut s = String::new();
                if let Some((x, y)) = list.first() {
                    let _ = write!(s, "M{} {}", n(*x), n(*y));
                }
                for k in list.get(1..).unwrap_or_default().chunks_exact(3) {
                    s.push('C');
                    for (x, y) in k {
                        let _ = write!(s, "{} {} ", n(*x), n(*y));
                    }
                }
                c.path(&s, &line);
            }
            0x14 => match bitmap(d, 10, &colors) {
                Some((p, ..)) => {
                    let ((x1, y1), (x2, y2)) = (point(2), point(6));
                    let (w, h) = ((x1 - x2).abs(), (y1 - y2).abs());
                    let (x, y) = (x1.min(x2), y1.min(y2));
                    let turn = i2(d, 0);
                    let more = if turn == 0.0 {
                        String::new()
                    } else {
                        format!(
                            " transform=\"rotate({} {} {})\"",
                            n(-turn),
                            n(x + w / 2.0),
                            n(y + h / 2.0)
                        )
                    };
                    c.pixels(&p, [x, y, w, h], &more);
                }
                None => c.lost = true,
            },
            0x11 | 0x18 | 0x1A | 0x1B => c.lost = true,
            _ => {}
        }
    }
    art?.finish()
}

fn ellipse(c: &mut Canvas, d: &[u8], line: &str, both: &str) {
    let (x, y) = (i2(d, 0), c.h - i2(d, 2));
    let (rx, ry) = (i2(d, 4).abs(), i2(d, 6).abs());
    let turn = i2(d, 8);
    let (from, to) = (i2(d, 10), i2(d, 12));
    let more = if turn == 0.0 {
        String::new()
    } else {
        format!(" transform=\"rotate({} {} {})\"", n(-turn), n(x), n(y))
    };
    if d.len() < 16 || (to - from).rem_euclid(360.0) == 0.0 {
        let _ = write!(
            c.out,
            "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"{both}{more}/>",
            n(x),
            n(y),
            n(rx),
            n(ry)
        );
        c.marks += 1;
        return;
    }
    let on = |a: f64| {
        let a = a.to_radians();
        format!("{} {}", n(x + rx * a.cos()), n(y - ry * a.sin()))
    };
    let large = u8::from((to - from).rem_euclid(360.0) > 180.0);
    let mut p = format!("M{}A{} {} 0 {large} 0 {}", on(from), n(rx), n(ry), on(to));
    // 两头连起来，或者连到圆心。
    let flags = le2(d, 14);
    if flags & 2 != 0 {
        let _ = write!(p, "L{} {}Z", n(x), n(y));
    } else if flags & 1 != 0 {
        p.push('Z');
    }
    c.path(
        &p,
        &format!("{}{more}", if flags & 3 != 0 { both } else { line }),
    );
}

fn words(c: &mut Canvas, b: &[u8], (x, y): Point, face: &Face) {
    let s: String = b
        .iter()
        .filter(|c| **c >= 0x20 && **c != 0x7F)
        .map(|c| specular_textdoc::Charset::Cp437.decode(&[*c]).into_owned())
        .collect();
    let mut more = format!(" fill=\"{}\"", css(face.color));
    match face.align {
        1 => more.push_str(" text-anchor=\"middle\""),
        2 => more.push_str(" text-anchor=\"end\""),
        _ => {}
    }
    if face.turn != 0.0 {
        let _ = write!(
            more,
            " transform=\"rotate({} {} {})\"",
            n(-face.turn),
            n(x),
            n(y)
        );
    }
    let size = if face.size > 0.0 { face.size } else { 200.0 };
    // 在竖直方向上靠哪儿：底、中、顶。
    let down = match face.stand {
        1 => size * 0.35,
        2 => size * 0.75,
        _ => 0.0,
    };
    c.words(&s, (x, y + down), size, &more);
}

/// 位图：点和本来的大小。
fn bitmap(d: &[u8], at: usize, colors: &[Rgb]) -> Option<(Rgba, f64, f64)> {
    let (w, h, depth) = (le2(d, at), le2(d, at + 2), le2(d, at + 4));
    if !fits(w, h) || !matches!(depth, 1 | 2 | 4 | 8) {
        return None;
    }
    let step = (w * depth).div_ceil(8);
    let bits = unpack(d.get(at + 10..)?, step, step * h);
    let two = [[0; 3], [0xFF; 3]];
    let p = indexed(&bits, w, h, depth, if depth == 1 { &two } else { colors })?;
    let per = |at: usize| match i2(d, at) {
        v if v > 0.0 => v,
        _ => 72.0,
    };
    Some((
        p,
        w as f64 * 1200.0 / per(at + 6),
        h as f64 * 1200.0 / per(at + 8),
    ))
}

/// 一行 `step` 个字节，一共 `most` 个。
pub fn unpack(b: &[u8], step: usize, most: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut it = b.iter().copied();
    while out.len() < most {
        let Some(c) = it.next() else { break };
        let k = usize::from(c & 0x7F);
        match (c & 0x80 != 0, k) {
            (true, 0) => {
                let k = it.next().unwrap_or(0);
                out.extend(std::iter::repeat_n(0xFF, k.into()));
            }
            (true, k) => {
                let v = it.next().unwrap_or(0);
                out.extend(std::iter::repeat_n(v, k));
            }
            (false, 0) => {
                let k = it.next().unwrap_or(0);
                if out.len() < step {
                    break;
                }
                for _ in 0..k {
                    out.extend_from_within(out.len() - step..);
                }
            }
            (false, k) => out.extend(it.by_ref().take(k)),
        }
    }
    out.resize(most, 0);
    out
}
