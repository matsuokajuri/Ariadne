//! TTML and its older name DFXP (`.ttml`, `.dfxp`, also `.xml`): XML whose `<p>` elements
//! are the cues, timed by `begin`, `end` or `dur` (clock times `01:02:03.5`, frames
//! `01:02:03:12`, or offsets `12.5s`, `300ms`, `90f`, `1000t`), relative to their parents'
//! `begin`. `<br/>` breaks lines; `<span>` and referenced `<style>`s give italic, bold,
//! underline, colour and size. A `region` places the cue; the usual one (centred, at the
//! bottom) leaves that to the player. Animation and the rest of the styling are left out
//! quietly: the words still show, plainly.
//!
//! Attributes are matched by their local names, so the 2006 DFXP namespaces read as well as
//! TTML 1 and 2 (IMSC, EBU-TT-D, SMPTE-TT).

use std::collections::HashMap;

use crate::{Body, Cue, Error, Result, Rgba, Span, TextCue, Track};

/// Deepest element nesting read (roxmltree recurses).
const MAX_DEPTH: usize = 256;
/// Most XML nodes read.
const MAX_NODES: u32 = 4_000_000;

/// Whether `text` reads as TTML: a `tt` root in the first few KiB.
pub fn sniff(text: &str) -> bool {
    let head = &text[..floor(text, 4096)];
    let head = head.trim_start_matches('\u{feff}');
    head.contains("<tt ")
        || head.contains("<tt>")
        || head.contains("<tt:tt")
        || head.contains("ns/ttml\"")
        || head.contains("ttaf1")
}

fn floor(s: &str, mut i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The deepest element nesting of `text`, roughly (a `>` inside an attribute may end a tag
/// early; the count only guards the parser's recursion).
fn depth(text: &str) -> usize {
    let b = text.as_bytes();
    let (mut d, mut max, mut i) = (0usize, 0usize, 0usize);
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let end = b[i..]
            .iter()
            .position(|&c| c == b'>')
            .map_or(b.len(), |p| i + p);
        match b.get(i + 1) {
            Some(b'/') => d = d.saturating_sub(1),
            Some(b'?' | b'!') => {}
            _ if b.get(end.wrapping_sub(1)) == Some(&b'/') => {}
            _ => {
                d += 1;
                max = max.max(d);
            }
        }
        i = end + 1;
    }
    max
}

/// Timing parameters of the document.
#[derive(Clone, Copy)]
struct Timing {
    frame_rate: f64,
    tick_rate: f64,
}

fn attr<'a>(n: roxmltree::Node<'a, '_>, local: &str) -> Option<&'a str> {
    n.attributes()
        .find(|a| a.name() == local)
        .map(|a| a.value())
}

/// A time expression in microseconds.
fn time(s: &str, t: Timing) -> Option<i64> {
    let s = s.trim();
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        let n = |p: &str| p.trim().parse::<f64>().ok().filter(|v| *v >= 0.0);
        let secs = match parts.as_slice() {
            [h, m, sec] => n(h)? * 3600.0 + n(m)? * 60.0 + n(sec)?,
            [h, m, sec, f] => {
                n(h)? * 3600.0 + n(m)? * 60.0 + n(sec)? + n(f)? / t.frame_rate.max(1.0)
            }
            _ => return None,
        };
        return Some((secs * 1e6).round() as i64);
    }
    let split = s.find(|c: char| c.is_ascii_alphabetic())?;
    let (num, metric) = s.split_at(split);
    let v: f64 = num.trim().parse().ok().filter(|v: &f64| *v >= 0.0)?;
    let secs = match metric {
        "h" => v * 3600.0,
        "m" => v * 60.0,
        "s" => v,
        "ms" => v / 1000.0,
        "f" => v / t.frame_rate.max(1.0),
        "t" => v / t.tick_rate.max(1.0),
        _ => return None,
    };
    Some((secs * 1e6).round() as i64)
}

#[derive(Clone, Copy, Default)]
struct Style {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    colour: Option<Rgba>,
    scale: Option<f32>,
}

/// How the document measures lengths.
#[derive(Clone, Copy)]
struct Measure {
    /// The root's size in pixels, when it gives one.
    root: Option<(f32, f32)>,
    /// Columns and rows of cells.
    cells: (f32, f32),
}

impl Measure {
    /// A length as a fraction of the picture's width or height.
    fn of(&self, s: &str, tall: bool) -> Option<f32> {
        let end = s.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
        let (n, unit) = s.split_at(end);
        let n: f32 = n.trim().parse().ok()?;
        let side = |(w, h): (f32, f32)| if tall { h } else { w };
        match unit {
            "%" => Some(n / 100.0),
            "c" => Some(n / side(self.cells).max(1.0)),
            "px" => Some(n / side(self.root?).max(1.0)),
            "rw" | "vw" if !tall => Some(n / 100.0),
            "rh" | "vh" if tall => Some(n / 100.0),
            _ => None,
        }
    }

    /// Two lengths: across, then down.
    fn pair(&self, s: &str) -> Option<(f32, f32)> {
        let mut v = s.split_whitespace();
        Some((self.of(v.next()?, false)?, self.of(v.next()?, true)?))
    }

    /// `fontSize` against the usual size, which is a cell of 15 rows.
    fn font(&self, s: &str, base: f32) -> Option<f32> {
        // Given twice, the second is the height.
        let s = s.split_whitespace().next_back()?;
        let k = match s.strip_suffix('%') {
            Some(n) => base * n.trim().parse::<f32>().ok()? / 100.0,
            None => self.of(s, true)? * 15.0,
        };
        (k.is_finite() && k > 0.0).then_some(k.clamp(0.3, 5.0))
    }
}

/// Where a region puts its text.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    align: u8,
    pos: Option<(f32, f32)>,
}

/// The usual place: centred at the bottom.
const USUAL: Place = Place {
    align: 2,
    pos: None,
};

/// A TTML colour: `#rrggbb`, `#rrggbbaa`, `rgb(…)`, `rgba(…)` or a few names.
pub(crate) fn colour(s: &str) -> Option<Rgba> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        return match h.len() {
            6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]),
            8 => Some([(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8]),
            _ => None,
        };
    }
    if let Some(inner) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let v: Vec<u8> = inner
            .split(',')
            .filter_map(|p| p.trim().parse::<u8>().ok())
            .collect();
        return match v.as_slice() {
            [r, g, b] => Some([*r, *g, *b, 255]),
            [r, g, b, a] => Some([*r, *g, *b, *a]),
            _ => None,
        };
    }
    Some(match s.to_ascii_lowercase().as_str() {
        "white" => [255, 255, 255, 255],
        "black" => [0, 0, 0, 255],
        "red" => [255, 0, 0, 255],
        "lime" => [0, 255, 0, 255],
        "green" => [0, 128, 0, 255],
        "blue" => [0, 0, 255, 255],
        "yellow" => [255, 255, 0, 255],
        "cyan" | "aqua" => [0, 255, 255, 255],
        "magenta" | "fuchsia" => [255, 0, 255, 255],
        _ => return None,
    })
}

/// The style attributes on `n` over `base`.
fn own_style(n: roxmltree::Node, base: Style, measure: Measure) -> Style {
    let mut s = base;
    for a in n.attributes() {
        match a.name() {
            "fontStyle" => s.italic = a.value().contains("italic") || a.value() == "oblique",
            "fontWeight" => s.bold = a.value() == "bold",
            "textDecoration" => {
                s.underline = a.value().contains("underline");
                s.strike = a.value().contains("lineThrough");
            }
            "color" => {
                if let Some(c) = colour(a.value()) {
                    s.colour = Some(c);
                }
            }
            "fontSize" => {
                s.scale = measure
                    .font(a.value(), base.scale.unwrap_or(1.0))
                    .or(s.scale)
            }
            _ => {}
        }
    }
    s
}

struct Reader<'s> {
    timing: Timing,
    measure: Measure,
    styles: HashMap<&'s str, roxmltree::Node<'s, 's>>,
    regions: HashMap<&'s str, roxmltree::Node<'s, 's>>,
    cues: Vec<Cue>,
}

impl<'s> Reader<'s> {
    /// `n`'s style: its referenced styles, then its own attributes.
    fn style_of(&self, n: roxmltree::Node, base: Style, depth: usize) -> Style {
        let mut s = base;
        if let Some(refs) = attr(n, "style") {
            for r in refs.split_whitespace() {
                if let Some(st) = self.styles.get(r)
                    && depth < 8
                {
                    s = self.style_of(*st, s, depth + 1);
                }
            }
        }
        own_style(n, s, self.measure)
    }

    /// The styling attribute `name` of `n`: its own, a `<style>`'s inside it (regions), or a
    /// referenced one's.
    fn styled(&self, n: roxmltree::Node<'s, 's>, name: &str, depth: usize) -> Option<&'s str> {
        if let Some(v) = attr(n, name) {
            return Some(v);
        }
        let inside = n
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "style");
        let refs = attr(n, "style").unwrap_or("").split_whitespace();
        inside
            .chain(refs.filter_map(|r| self.styles.get(r).copied()))
            .filter(|_| depth < 8)
            .find_map(|s| self.styled(s, name, depth + 1))
    }

    /// Where the paragraph `p` goes: in its region, or its parents'.
    fn place(&self, p: roxmltree::Node<'s, 's>) -> Place {
        let mut chain = p.ancestors().filter(|n| n.is_element());
        let region = chain.find_map(|n| self.regions.get(attr(n, "region")?).copied());
        let own = |name| {
            let mut chain = p.ancestors().filter(|n| n.is_element());
            chain.find_map(|n| self.styled(n, name, 0))
        };
        // An origin and extent on the paragraph itself make a region of it.
        let from = |name| {
            region
                .and_then(|r| self.styled(r, name, 0))
                .or_else(|| self.styled(p, name, 0))
        };
        let origin = from("origin").and_then(|v| self.measure.pair(v));
        let extent = from("extent").and_then(|v| self.measure.pair(v));
        let col = match own("textAlign")
            .or_else(|| region.and_then(|r| self.styled(r, "textAlign", 0)))
        {
            Some("left" | "start") => 0u8,
            Some("right" | "end") => 2,
            _ => 1,
        };
        if region.is_none() && origin.is_none() {
            return Place {
                align: 1 + col,
                pos: None,
            };
        }
        let row = match from("displayAlign") {
            Some("center") => 1u8,
            Some("after") => 0,
            _ => 2,
        };
        let (x, y) = origin.unwrap_or((0.0, 0.0));
        let (w, h) = extent.unwrap_or((1.0 - x, 1.0 - y));
        let at = (
            (x + w * f32::from(col) / 2.0).clamp(0.0, 1.0),
            (y + h * f32::from(2 - row) / 2.0).clamp(0.0, 1.0),
        );
        // Near the middle of the bottom or the top: where the player puts them anyway.
        let centred = col == 1 && (at.0 - 0.5).abs() < 0.06;
        if centred && at.1 > 0.72 {
            return USUAL;
        }
        let align = 1 + col + 3 * row;
        let pos = (!(centred && row == 2 && at.1 < 0.12)).then_some(at);
        Place { align, pos }
    }

    /// The (begin, end) of `n` from its attributes, given its parent's interval.
    fn interval(&self, n: roxmltree::Node, parent: (i64, Option<i64>)) -> (i64, Option<i64>) {
        let begin = attr(n, "begin")
            .and_then(|v| time(v, self.timing))
            .map_or(parent.0, |b| parent.0 + b);
        let end = attr(n, "end")
            .and_then(|v| time(v, self.timing))
            .map(|e| parent.0 + e)
            .or_else(|| {
                attr(n, "dur")
                    .and_then(|v| time(v, self.timing))
                    .map(|d| begin + d)
            })
            .or(parent.1);
        let end = match (end, parent.1) {
            (Some(e), Some(p)) => Some(e.min(p)),
            (e, _) => e,
        };
        (begin, end)
    }

    fn walk(&mut self, n: roxmltree::Node<'s, 's>, span: (i64, Option<i64>), style: Style) {
        for c in n.children().filter(|c| c.is_element()) {
            let name = c.tag_name().name();
            if matches!(name, "head" | "metadata" | "styling" | "layout") {
                continue;
            }
            let iv = self.interval(c, span);
            let st = self.style_of(c, style, 0);
            if name == "p" {
                self.paragraph(c, iv, st);
            } else {
                self.walk(c, iv, st);
            }
        }
    }

    /// A `<p>`: its spans and breaks as one cue (spans timed apart are left in it).
    fn paragraph(
        &mut self,
        p: roxmltree::Node<'s, 's>,
        (begin, end): (i64, Option<i64>),
        style: Style,
    ) {
        let Some(end) = end else { return };
        let mut lines: Vec<Vec<Span>> = vec![Vec::new()];
        self.inline(p, style, &mut lines, 0);
        // Whitespace between elements is layout, not text: trim each line.
        for l in &mut lines {
            if let Some(f) = l.first_mut() {
                f.text = f.text.trim_start().to_owned();
            }
            if let Some(f) = l.last_mut() {
                f.text = f.text.trim_end().to_owned();
            }
            l.retain(|s| !s.text.is_empty());
        }
        let place = self.place(p);
        let cue = TextCue {
            lines,
            align: place.align,
            pos: place.pos,
            margin_v: None,
            flow: Default::default(),
        };
        if !cue.is_empty() {
            self.cues.push(Cue {
                start_us: begin,
                end_us: end,
                body: Body::Text(cue),
            });
        }
    }

    fn inline(&self, n: roxmltree::Node, style: Style, lines: &mut Vec<Vec<Span>>, depth: usize) {
        for c in n.children() {
            if let Some(t) = c.text().filter(|_| c.is_text()) {
                // Runs of whitespace (newlines in the source) are one space.
                let mut s = String::with_capacity(t.len());
                let mut space = false;
                for ch in t.chars() {
                    if ch.is_whitespace() {
                        if !space {
                            s.push(' ');
                        }
                        space = true;
                    } else {
                        s.push(ch);
                        space = false;
                    }
                }
                let span = Span {
                    text: s,
                    bold: style.bold,
                    italic: style.italic,
                    underline: style.underline,
                    colour: style.colour,
                    outline: None,
                    scale: style.scale.unwrap_or(1.0),
                    strike: style.strike,
                    over: None,
                };
                if let Some(l) = lines.last_mut() {
                    l.push(span);
                }
            } else if c.is_element() {
                match c.tag_name().name() {
                    "br" => lines.push(Vec::new()),
                    "metadata" => {}
                    _ if depth < 32 => {
                        let st = self.style_of(c, style, 0);
                        self.inline(c, st, lines, depth + 1);
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Whether `text` nests its elements deeper than is safe to parse.
pub fn is_too_deep(text: &str) -> bool {
    depth(text) > MAX_DEPTH
}

/// Parses a TTML or DFXP document.
pub fn parse(text: &str) -> Result<Track> {
    let text = text.trim_start_matches('\u{feff}');
    if is_too_deep(text) {
        return Err(Error::Malformed("TTML nested too deeply".into()));
    }
    let opts = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, opts)
        .map_err(|e| Error::Malformed(format!("TTML: {e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "tt" {
        return Err(Error::Malformed("not a TTML document".into()));
    }
    let num = |k: &str| attr(root, k).and_then(|v| v.trim().parse::<f64>().ok());
    let mut frame_rate = num("frameRate").filter(|r| *r > 0.0).unwrap_or(30.0);
    if let Some(m) = attr(root, "frameRateMultiplier") {
        let v: Vec<f64> = m
            .split_whitespace()
            .filter_map(|p| p.parse().ok())
            .collect();
        if let [a, b] = v.as_slice()
            && *a > 0.0
            && *b > 0.0
        {
            frame_rate *= a / b;
        }
    }
    let sub = num("subFrameRate").filter(|r| *r > 0.0).unwrap_or(1.0);
    let tick_rate =
        num("tickRate")
            .filter(|r| *r > 0.0)
            .unwrap_or(if attr(root, "frameRate").is_some() {
                frame_rate * sub
            } else {
                1.0
            });
    let (mut styles, mut regions) = (HashMap::new(), HashMap::new());
    for n in doc.descendants().filter(|n| n.is_element()) {
        let into = match n.tag_name().name() {
            "style" => &mut styles,
            "region" => &mut regions,
            _ => continue,
        };
        if let Some(id) = attr(n, "id") {
            into.insert(id, n);
        }
    }
    let two = |s: &str, unit: &str| {
        let mut v = s
            .split_whitespace()
            .map(|p| p.trim_end_matches(unit).parse::<f32>().ok());
        Some((v.next()??, v.next()??))
    };
    let measure = Measure {
        root: attr(root, "extent").and_then(|v| two(v, "px")),
        cells: attr(root, "cellResolution")
            .and_then(|v| two(v, "c"))
            .unwrap_or((32.0, 15.0)),
    };
    let mut r = Reader {
        timing: Timing {
            frame_rate,
            tick_rate,
        },
        measure,
        styles,
        regions,
        cues: Vec::new(),
    };
    r.walk(root, (0, None), Style::default());
    Ok(Track::new(r.cues))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:tts="http://www.w3.org/ns/ttml#styling"
    xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:frameRate="25" ttp:tickRate="10000000">
  <head>
    <styling><style xml:id="it" tts:fontStyle="italic"/><style xml:id="y" tts:color="#ffff00"/></styling>
  </head>
  <body>
    <div begin="10s">
      <p begin="00:00:01.000" end="00:00:02.500">Hello<br/>
        <span style="it">there</span></p>
      <p begin="00:00:03:05" dur="25f" style="y">Frames</p>
      <p begin="40000000t" end="50000000t"><span tts:fontWeight="bold">Ticks</span> too</p>
    </div>
  </body>
</tt>"##;

    #[test]
    fn cues_times_and_styles() {
        let t = parse(DOC).unwrap();
        assert_eq!(t.cues.len(), 3);
        assert_eq!(t.cues[0].start_us, 11_000_000);
        assert_eq!(t.cues[0].end_us, 12_500_000);
        let c = t.cues[0].text().unwrap();
        assert_eq!(c.plain_text(), "Hello\nthere");
        assert!(c.lines[1][0].italic && !c.lines[0][0].italic);
        // 3 s and 5 frames at 25 fps, for 25 frames.
        assert_eq!(t.cues[1].start_us, 13_200_000);
        assert_eq!(t.cues[1].end_us, 14_200_000);
        assert_eq!(
            t.cues[1].text().unwrap().lines[0][0].colour,
            Some([255, 255, 0, 255])
        );
        assert_eq!(t.cues[2].start_us, 14_000_000);
        let c = t.cues[2].text().unwrap();
        assert_eq!(c.plain_text(), "Ticks too");
        assert!(c.lines[0][0].bold && !c.lines[0][1].bold);
    }

    #[test]
    fn regions_place_the_cues() {
        let d = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:tts="http://www.w3.org/ns/ttml#styling"
            tts:extent="1280px 720px"><head><styling><style xml:id="big" tts:fontSize="150%"/></styling>
            <layout>
            <region xml:id="tl" tts:origin="10% 5%" tts:extent="80% 20%" tts:textAlign="left"/>
            <region xml:id="top"><style tts:origin="128px 36px"/><style tts:extent="1024px 144px"/>
              <style tts:displayAlign="before"/></region>
            <region xml:id="low" tts:origin="10% 75%" tts:extent="80% 20%" tts:displayAlign="after"/>
            <region xml:id="mid" tts:origin="50% 40%" tts:extent="50% 20%" tts:displayAlign="center"/>
            </layout></head><body><div>
            <p begin="0s" end="1s" region="tl" style="big">a</p>
            <p begin="1s" end="2s" region="top">b</p>
            <p begin="2s" end="3s" region="low">c</p>
            <p begin="3s" end="4s" region="mid" tts:textAlign="end">d</p>
            <p begin="4s" end="5s">e</p></div></body></tt>"#;
        let t = parse(d).unwrap();
        let at = |i: usize| {
            let c = t.cues[i].text().unwrap();
            (
                c.align,
                c.pos
                    .map(|(x, y)| ((x * 100.0).round(), (y * 100.0).round())),
            )
        };
        assert_eq!(at(0), (7, Some((10.0, 5.0))));
        assert_eq!(at(1), (8, None));
        assert_eq!(at(2), (2, None));
        assert_eq!(at(3), (6, Some((100.0, 50.0))));
        assert_eq!(at(4), (2, None));
        assert_eq!(t.cues[0].text().unwrap().lines[0][0].scale, 1.5);
        assert_eq!(t.cues[1].text().unwrap().lines[0][0].scale, 1.0);
    }

    #[test]
    fn dfxp_namespace_and_offsets() {
        let d = r#"<tt xmlns="http://www.w3.org/2006/10/ttaf1"><body><div>
            <p begin="1.5s" end="2500ms">Old</p><p begin="0.05m" dur="1s">Minutes</p></div></body></tt>"#;
        assert!(sniff(d));
        let t = parse(d).unwrap();
        assert_eq!(t.cues[0].start_us, 1_500_000);
        assert_eq!(t.cues[0].end_us, 2_500_000);
        assert_eq!(t.cues[1].start_us, 3_000_000);
        assert!(parse("<html/>").is_err());
        assert!(parse(&"<a>".repeat(400)).is_err());
        assert!(!sniff("<html><body/></html>"));
    }
}
