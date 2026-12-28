//! Text nodes: lines of letters by their FontStyle.

use super::geom::Look;
use super::scene::Scene;
use crate::Result;
use crate::builder::{Affine, Builder};
use crate::letters::{self, Font, Line};
use crate::strokes::PLAIN;

/// The most letters of one text.
const LONG: usize = 20_000;

/// Adds a Text; `false` when there are no letters to be had.
pub(super) fn text(sc: &Scene, b: &mut Builder, g: u32, xf: &Affine, look: &Look) -> Result<bool> {
    let style = sc.node(g, "fontStyle").unwrap_or(u32::MAX);
    let words = |name: &str| sc.strings(style, name);
    let size = sc.num(style, "size", 1.0);
    let gap = size * sc.num(style, "spacing", 1.0);
    let families = words("family");
    let kind = words("style").concat();
    let font = Font {
        family: families.first().map_or("", String::as_str),
        bold: kind.contains("BOLD"),
        italic: kind.contains("ITALIC"),
    };
    let level = sc.boolean(style, "horizontal", true);
    let rightward = sc.boolean(style, "leftToRight", true);
    let downward = sc.boolean(style, "topToBottom", true);
    let justify = words("justify");
    let major = justify.first().map_or("BEGIN", String::as_str);
    let minor = justify.get(1).map_or("FIRST", String::as_str);
    let mut left = LONG;
    let mut lines: Vec<Line> = Vec::new();
    for s in sc.strings(g, "string") {
        let s: String = s.chars().take(left).collect();
        left -= s.chars().count();
        let line = if level {
            letters::line(&s, &font)
        } else {
            // One under the other, each in the middle of the column.
            s.chars()
                .enumerate()
                .map(|(i, c)| {
                    let mut one = letters::line(c.encode_utf8(&mut [0; 4]), &font)?;
                    for p in one.glyphs.iter_mut().flatten().flatten() {
                        p[0] -= one.width / 2.0;
                        p[1] -= i as f64 + 0.8;
                    }
                    Some(one)
                })
                .collect::<Option<Vec<Line>>>()
                .map(|all| Line {
                    width: all.len() as f64,
                    glyphs: all.into_iter().flat_map(|l| l.glyphs).collect(),
                })
        };
        let Some(line) = line else {
            return Ok(false);
        };
        lines.push(line);
    }
    let long = sc.nums(g, "length");
    let widest = lines.iter().map(|l| l.width * size).fold(0.0, f64::max);
    let most = sc.num(g, "maxExtent", 0.0);
    let all = if most > 0.0 && widest > most {
        most / widest
    } else {
        1.0
    };
    let after = (lines.len().max(1) - 1) as f64 * gap;
    // How much of the lines is before the start of the first.
    let shift = match (minor, level) {
        ("BEGIN", true) => 0.8 * size,
        ("BEGIN", false) => 0.5 * size,
        ("MIDDLE", true) => 0.3 * size - after / 2.0,
        ("MIDDLE", false) => -after / 2.0,
        ("END", true) => -after - 0.2 * size,
        ("END", false) => -after - 0.5 * size,
        _ => 0.0,
    };
    b.material(look.material);
    let ink = look.line.unwrap_or(PLAIN);
    for (i, l) in lines.iter().enumerate() {
        let own = match long.get(i) {
            Some(w) if *w > 0.0 && l.width > 0.0 => w / (l.width * size),
            _ => 1.0,
        };
        let (k, width) = (size * own * all, l.width * size * own * all);
        let forward = if level { rightward } else { downward };
        let start = match (major, forward) {
            ("MIDDLE", _) => -width / 2.0,
            ("END", true) | ("BEGIN" | "FIRST", false) => -width,
            _ => 0.0,
        };
        let line = shift + i as f64 * gap;
        let place = |p: [f64; 2]| match level {
            true => {
                let y = if downward { -line } else { line };
                [start + p[0] * k, y + p[1] * size]
            }
            false => {
                let x = if rightward { line } else { -line };
                [x + p[0] * size, p[1] * k - start]
            }
        };
        letters::add(b, l, place, xf, ink)?;
    }
    Ok(true)
}
