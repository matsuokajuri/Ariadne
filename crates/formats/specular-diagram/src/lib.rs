//! Diagrams drawn as vector pages (`specular-drawpage`), cleanly (no hand-drawn wobble):
//!
//! - draw.io / diagrams.net (`.drawio`, also `.dio`): an `mxfile` of diagrams (pages), each
//!   an mxGraph model, stored plain or compressed (base64 of raw DEFLATE of the URI-encoded
//!   XML). Vertices (the built-in shapes, flow chart stencils, tables, swimlanes, images),
//!   edges (straight, orthogonal, elbow, entity relation or curved, with their line ends) and
//!   labels (HTML with its fonts, colours and lists) are drawn; other stencils are drawn as
//!   their box and counted. Hidden layers and folded groups stay hidden.
//! - Excalidraw (`.excalidraw`): JSON elements: rectangles, ellipses, diamonds, lines,
//!   arrows, free drawing, text, images (from the file's own data URLs) and frames.
//! - BPMN and DMN (`.bpmn`, `.dmn`): the drawings kept beside the model, and a page for each
//!   decision table.
//! - Graphs whose nodes have places: GraphML of yEd, GML and GEXF.
//! - Dia (`.dia`): XML, often in gzip.
//! - tldraw (`.tldr`): JSON records.
//!
//! Nothing is fetched: pictures linked by URL are left out and counted.

mod bpmn;
mod dia;
mod drawio;
mod excalidraw;
mod graphs;
mod heads;
mod pen;
mod rich;
mod tldraw;

use specular_drawpage::{Affine, HAlign, Op, Page, Paint, Paragraph, Rgba, Run, TextBlock, VAlign};

pub use bpmn::{is_bpmn, open_bpmn};
pub use dia::{is_dia, open_dia};
pub use drawio::{is_drawio, open_drawio};
pub use excalidraw::{is_excalidraw, open_excalidraw};
pub use graphs::{is_graph, open_graph};
pub use tldraw::{is_tldraw, open_tldraw};

/// Why a diagram was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Malformed(String),
    Unsupported(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Malformed(s) => write!(f, "damaged diagram: {s}"),
            Error::Unsupported(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for Error {}

/// A read diagram: its pages and what was left out.
pub struct Diagram {
    pub pages: Vec<Page>,
    /// Shapes on all pages.
    pub shapes: usize,
    /// Connectors on all pages.
    pub connectors: usize,
    /// Pictures not shown (linked by URL, or not decodable).
    pub missing_pictures: usize,
    /// Shapes drawn as their box (stencils not known here).
    pub approximated: usize,
}

/// Most elements read from one diagram.
pub(crate) const MAX_ELEMENTS: usize = 200_000;
/// Margin around the drawing, points.
pub(crate) const MARGIN: f64 = 20.0;

/// CSS colours: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, names, and the light half
/// of `light-dark()`; `None` for none/transparent and what cannot be read.
pub(crate) fn colour(s: &str) -> Option<Rgba> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        let v = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n)?, 16).ok();
        return match h.len() {
            3 => Some([v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17, 255]),
            6 => Some([v(0, 2)?, v(2, 2)?, v(4, 2)?, 255]),
            8 => Some([v(0, 2)?, v(2, 2)?, v(4, 2)?, v(6, 2)?]),
            _ => None,
        };
    }
    let lower = s.to_ascii_lowercase();
    if let Some((name, rest)) = lower.split_once('(') {
        let args = rest.strip_suffix(')')?;
        if name == "light-dark" {
            // Up to the comma that is not inside brackets.
            let mut depth = 0i32;
            let end = args.char_indices().find(|(_, c)| {
                depth += i32::from(*c == '(') - i32::from(*c == ')');
                *c == ',' && depth == 0
            });
            return colour(&args[..end.map_or(args.len(), |e| e.0)]);
        }
        if name != "rgb" && name != "rgba" {
            return None;
        }
        let n: Vec<f64> = args
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .enumerate()
            .filter_map(|(i, p)| {
                let (v, full) = match p.strip_suffix('%') {
                    Some(v) => (v, 100.0),
                    None => (p, if i == 3 { 1.0 } else { 255.0 }),
                };
                Some((v.parse::<f64>().ok()? / full).clamp(0.0, 1.0))
            })
            .collect();
        let b = |i: usize| n.get(i).map(|v| (v * 255.0).round() as u8);
        return Some([b(0)?, b(1)?, b(2)?, b(3).unwrap_or(255)]);
    }
    let at = NAMES.split_ascii_whitespace().find_map(|n| {
        let (name, hex) = n.split_once(':')?;
        (name == lower).then_some(hex)
    })?;
    let v = u32::from_str_radix(at, 16).ok()?;
    let [_, r, g, b] = v.to_be_bytes();
    Some([r, g, b, 255])
}

/// The CSS colour names.
const NAMES: &str = "aliceblue:f0f8ff antiquewhite:faebd7 aqua:00ffff aquamarine:7fffd4 \
azure:f0ffff beige:f5f5dc bisque:ffe4c4 black:000000 blanchedalmond:ffebcd blue:0000ff \
blueviolet:8a2be2 brown:a52a2a burlywood:deb887 cadetblue:5f9ea0 chartreuse:7fff00 \
chocolate:d2691e coral:ff7f50 cornflowerblue:6495ed cornsilk:fff8dc crimson:dc143c \
cyan:00ffff darkblue:00008b darkcyan:008b8b darkgoldenrod:b8860b darkgray:a9a9a9 \
darkgreen:006400 darkgrey:a9a9a9 darkkhaki:bdb76b darkmagenta:8b008b darkolivegreen:556b2f \
darkorange:ff8c00 darkorchid:9932cc darkred:8b0000 darksalmon:e9967a darkseagreen:8fbc8f \
darkslateblue:483d8b darkslategray:2f4f4f darkslategrey:2f4f4f darkturquoise:00ced1 \
darkviolet:9400d3 deeppink:ff1493 deepskyblue:00bfff dimgray:696969 dimgrey:696969 \
dodgerblue:1e90ff firebrick:b22222 floralwhite:fffaf0 forestgreen:228b22 fuchsia:ff00ff \
gainsboro:dcdcdc ghostwhite:f8f8ff gold:ffd700 goldenrod:daa520 gray:808080 green:008000 \
greenyellow:adff2f grey:808080 honeydew:f0fff0 hotpink:ff69b4 indianred:cd5c5c indigo:4b0082 \
ivory:fffff0 khaki:f0e68c lavender:e6e6fa lavenderblush:fff0f5 lawngreen:7cfc00 \
lemonchiffon:fffacd lightblue:add8e6 lightcoral:f08080 lightcyan:e0ffff \
lightgoldenrodyellow:fafad2 lightgray:d3d3d3 lightgreen:90ee90 lightgrey:d3d3d3 \
lightpink:ffb6c1 lightsalmon:ffa07a lightseagreen:20b2aa lightskyblue:87cefa \
lightslategray:778899 lightslategrey:778899 lightsteelblue:b0c4de lightyellow:ffffe0 \
lime:00ff00 limegreen:32cd32 linen:faf0e6 magenta:ff00ff maroon:800000 \
mediumaquamarine:66cdaa mediumblue:0000cd mediumorchid:ba55d3 mediumpurple:9370db \
mediumseagreen:3cb371 mediumslateblue:7b68ee mediumspringgreen:00fa9a mediumturquoise:48d1cc \
mediumvioletred:c71585 midnightblue:191970 mintcream:f5fffa mistyrose:ffe4e1 moccasin:ffe4b5 \
navajowhite:ffdead navy:000080 oldlace:fdf5e6 olive:808000 olivedrab:6b8e23 orange:ffa500 \
orangered:ff4500 orchid:da70d6 palegoldenrod:eee8aa palegreen:98fb98 paleturquoise:afeeee \
palevioletred:db7093 papayawhip:ffefd5 peachpuff:ffdab9 peru:cd853f pink:ffc0cb plum:dda0dd \
powderblue:b0e0e6 purple:800080 rebeccapurple:663399 red:ff0000 rosybrown:bc8f8f \
royalblue:4169e1 saddlebrown:8b4513 salmon:fa8072 sandybrown:f4a460 seagreen:2e8b57 \
seashell:fff5ee sienna:a0522d silver:c0c0c0 skyblue:87ceeb slateblue:6a5acd slategray:708090 \
slategrey:708090 snow:fffafa springgreen:00ff7f steelblue:4682b4 tan:d2b48c teal:008080 \
thistle:d8bfd8 tomato:ff6347 turquoise:40e0d0 violet:ee82ee wheat:f5deb3 white:ffffff \
whitesmoke:f5f5f5 yellow:ffff00 yellowgreen:9acd32";

/// `c` at `opacity` (0–1).
pub(crate) fn faded(c: Rgba, opacity: f64) -> Rgba {
    [
        c[0],
        c[1],
        c[2],
        (f64::from(c[3]) * opacity.clamp(0.0, 1.0)).round() as u8,
    ]
}

/// Standard base64 (whitespace skipped).
pub(crate) fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The bytes of a `data:` URL (base64 or percent-encoded).
pub(crate) fn data_url(s: &str) -> Option<Vec<u8>> {
    let rest = s.strip_prefix("data:")?;
    let (head, data) = rest.split_once(',')?;
    if head.ends_with(";base64") || head.contains(";base64") {
        base64(data)
    } else {
        Some(percent_decode(data).into_bytes())
    }
}

/// `%XX` sequences decoded (as UTF-8).
pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The common HTML entities and numeric references.
pub(crate) fn entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail[..tail.len().min(12)].find(';') else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let name = &tail[1..end];
        // The names editors write besides the five of XML.
        const MORE: &str = "copy© reg® trade™ hellip… mdash— ndash– lsquo‘ rsquo’ ldquo“ rdquo” \
                            bull• middot· times× divide÷ plusmn± deg° microµ para¶ sect§ \
                            laquo« raquo» larr← uarr↑ rarr→ darr↓ harr↔ rArr⇒ hArr⇔ infin∞ ne≠ \
                            le≤ ge≥ asymp≈ sum∑ prod∏ radic√ int∫ part∂ Delta∆ alphaα \
                            betaβ gammaγ deltaδ lambdaλ muμ piπ sigmaσ omegaω OmegaΩ euro€ \
                            pound£ yen¥ cent¢ frac12½ frac14¼ frac34¾ sup2² sup3³ check✓ cross✗";
        let more = || {
            MORE.split_ascii_whitespace().find_map(|m| {
                let c = m.chars().last()?;
                (m.strip_suffix(c) == Some(name)).then_some(c)
            })
        };
        let c = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16)
                .ok()
                .and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            "ensp" => Some('\u{2002}'),
            "emsp" => Some('\u{2003}'),
            "zwnj" => Some('\u{200c}'),
            _ => more(),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text in a box: one paragraph a line, in one style.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_block(
    text: &str,
    rect: (f64, f64, f64, f64),
    family: &str,
    size: f64,
    colour: Rgba,
    bold: bool,
    italic: bool,
    align: HAlign,
    valign: VAlign,
    rotation: f64,
) -> Option<Op> {
    if text.trim().is_empty() {
        return None;
    }
    let (x, y, w, h) = rect;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let t = Affine::translate((cx, cy))
        * Affine::rotate(rotation.to_radians())
        * Affine::translate((-w / 2.0, -h / 2.0));
    let mut b = TextBlock::new(t, w.max(1.0), h.max(1.0));
    b.valign = valign;
    for line in text.split('\n') {
        let mut r = Run::new(line, family, size.max(1.0));
        r.color = colour;
        r.bold = bold;
        r.italic = italic;
        b.paragraphs.push(Paragraph {
            runs: vec![r],
            align,
            ..Paragraph::default()
        });
    }
    Some(Op::Text(Box::new(b)))
}

/// A page sized to `bounds` (x0, y0, x1, y1) plus the margin, its ops moved to fit.
pub(crate) fn page(
    name: String,
    bounds: (f64, f64, f64, f64),
    ops: Vec<Op>,
    background: Rgba,
) -> Page {
    let (x0, y0, x1, y1) = if bounds.0.is_finite() && bounds.2 > bounds.0 {
        bounds
    } else {
        (0.0, 0.0, 100.0, 100.0)
    };
    let shift = Affine::translate((MARGIN - x0, MARGIN - y0));
    let mut p = Page::new(name, (x1 - x0 + 2.0 * MARGIN, y1 - y0 + 2.0 * MARGIN));
    p.background = background;
    p.ops = ops.into_iter().map(|o| moved(o, shift)).collect();
    p
}

fn moved(o: Op, a: Affine) -> Op {
    match o {
        Op::Fill {
            path,
            even_odd,
            paint,
        } => Op::Fill {
            path: a * path,
            even_odd,
            paint: moved_paint(paint, a),
        },
        Op::Stroke {
            path,
            stroke,
            paint,
        } => Op::Stroke {
            path: a * path,
            stroke,
            paint: moved_paint(paint, a),
        },
        Op::Image {
            image,
            transform,
            opacity,
        } => Op::Image {
            image,
            transform: a * transform,
            opacity,
        },
        Op::Text(mut t) => {
            t.transform = a * t.transform;
            Op::Text(t)
        }
        Op::PushClip { path, even_odd } => Op::PushClip {
            path: a * path,
            even_odd,
        },
        o => o,
    }
}

fn moved_paint(p: Paint, a: Affine) -> Paint {
    match p {
        Paint::Linear { start, end, stops } => Paint::Linear {
            start: a * start,
            end: a * end,
            stops,
        },
        p => p,
    }
}

/// Grows `b` to take in the point.
pub(crate) fn grow(b: &mut (f64, f64, f64, f64), x: f64, y: f64) {
    if x.is_finite() && y.is_finite() {
        b.0 = b.0.min(x);
        b.1 = b.1.min(y);
        b.2 = b.2.max(x);
        b.3 = b.3.max(y);
    }
}

pub(crate) const EMPTY_BOUNDS: (f64, f64, f64, f64) = (
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(colour("#fff"), Some([255, 255, 255, 255]));
        assert_eq!(colour("#1e1e1e"), Some([30, 30, 30, 255]));
        assert_eq!(colour("none"), None);
        assert_eq!(colour("Teal"), Some([0, 128, 128, 255]));
        assert_eq!(colour("rgba(255, 0, 10, 0.5)"), Some([255, 0, 10, 128]));
        assert_eq!(
            colour("light-dark(rgb(1, 2, 3), #ffffff)"),
            Some([1, 2, 3, 255])
        );
        assert_eq!(entities("a&rarr;b&nbsp;&#x41;&bogus;"), "a→b\u{a0}A&bogus;");
        assert_eq!(base64("aGk=").unwrap(), b"hi");
        assert_eq!(percent_decode("a%20b%C3%A9"), "a bé");
    }
}
