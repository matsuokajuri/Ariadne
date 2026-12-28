//! The light markup of SubRip, Matroska text and WebVTT cue text: `<b>`, `<i>`, `<u>`,
//! `<s>`, `<font color=… size=…>`, WebVTT's `<c>`, `<v>`, `<lang>` (kept as plain text) and
//! `<ruby>` (the reading goes with the run before it), and the ASS override blocks some SubRip
//! files carry (`{\an8}`, `{\i1}`, `{\pos(…)}`). In WebVTT every tag is markup; elsewhere `<…>` that is no tag is what
//! somebody says (`<<红楼梦>>`, `1 < 2`) and stays.

use crate::{Rgba, Span, TextCue};

/// Style state while reading.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub colour: Option<Rgba>,
    pub outline: Option<Rgba>,
    pub scale: Option<f32>,
}

impl Style {
    pub(crate) fn span(&self, text: String) -> Span {
        Span {
            text,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            colour: self.colour,
            outline: self.outline,
            scale: self.scale.unwrap_or(1.0),
            strike: self.strike,
            over: None,
        }
    }
}

/// Builds lines of spans.
#[derive(Default)]
pub(crate) struct Lines {
    pub lines: Vec<Vec<Span>>,
    cur: String,
    style: Style,
    /// What follows starts a run of its own, even in the same style.
    apart: bool,
    /// Reading `<rt>`: what comes is no text of the line, but the reading of the last run.
    reading: bool,
    /// Inside `<rp>`: brackets for those who can't show a reading.
    muted: bool,
}

impl Lines {
    pub(crate) fn with_style(style: Style) -> Lines {
        Lines {
            lines: vec![Vec::new()],
            cur: String::new(),
            style,
            ..Lines::default()
        }
    }

    /// From here on a run of its own.
    fn apart(&mut self) {
        self.flush();
        self.apart = true;
    }

    /// Begins or ends the reading of the run before.
    fn read(&mut self, on: bool) {
        self.flush();
        self.reading = on;
        self.apart = true;
    }

    pub(crate) fn push_char(&mut self, c: char) {
        self.cur.push(c);
    }

    fn mute(&mut self, on: bool) {
        self.flush();
        self.muted = on;
    }

    fn flush(&mut self) {
        if self.muted {
            self.cur.clear();
        }
        if !self.cur.is_empty() {
            let t = std::mem::take(&mut self.cur);
            let span = self.style.span(t);
            if self.lines.is_empty() {
                self.lines.push(Vec::new());
            }
            let line = self.lines.last_mut().expect("a line");
            if self.reading {
                let read = span.text.trim();
                match line.last_mut().filter(|s| !s.text.trim().is_empty()) {
                    _ if read.is_empty() => {}
                    Some(last) => last.over.get_or_insert_default().push_str(read),
                    None => line.push(span),
                }
                return;
            }
            // Runs of the same style merge.
            if let Some(last) = line.last_mut()
                && !std::mem::take(&mut self.apart)
                && same_style(last, &span)
            {
                last.text.push_str(&span.text);
            } else {
                line.push(span);
            }
        }
    }

    pub(crate) fn style_mut(&mut self) -> &mut Style {
        self.flush();
        &mut self.style
    }

    pub(crate) fn style(&self) -> &Style {
        &self.style
    }

    pub(crate) fn newline(&mut self) {
        self.flush();
        self.lines.push(Vec::new());
    }

    pub(crate) fn finish(mut self) -> Vec<Vec<Span>> {
        self.flush();
        // Trailing and leading empty lines go; inner ones stay (a deliberate gap).
        while self.lines.last().is_some_and(|l| line_empty(l)) {
            self.lines.pop();
        }
        while self.lines.first().is_some_and(|l| line_empty(l)) {
            self.lines.remove(0);
        }
        self.lines
    }
}

fn same_style(a: &Span, b: &Span) -> bool {
    (a.bold, a.italic, a.underline, a.strike, a.colour, a.outline)
        == (b.bold, b.italic, b.underline, b.strike, b.colour, b.outline)
        && a.scale == b.scale
}

fn line_empty(l: &[Span]) -> bool {
    l.iter().all(|s| s.text.trim().is_empty())
}

/// A colour name or `#rgb`/`#rrggbb`/`rrggbb` (SubRip's `<font color>`, WebVTT classes).
pub(crate) fn colour(s: &str) -> Option<Rgba> {
    let s = s.trim().trim_matches(['"', '\'']);
    let named = match s.to_ascii_lowercase().as_str() {
        "white" => Some([255, 255, 255, 255]),
        "black" => Some([0, 0, 0, 255]),
        "red" => Some([255, 0, 0, 255]),
        "lime" => Some([0, 255, 0, 255]),
        "green" => Some([0, 128, 0, 255]),
        "blue" => Some([0, 0, 255, 255]),
        "yellow" => Some([255, 255, 0, 255]),
        "cyan" | "aqua" => Some([0, 255, 255, 255]),
        "magenta" | "fuchsia" => Some([255, 0, 255, 255]),
        "silver" => Some([192, 192, 192, 255]),
        "gray" | "grey" => Some([128, 128, 128, 255]),
        "orange" => Some([255, 165, 0, 255]),
        "purple" => Some([128, 0, 128, 255]),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    let h = s.strip_prefix('#').unwrap_or(s);
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        3 => {
            let (r, g, b) = ((v >> 8) & 15, (v >> 4) & 15, v & 15);
            Some([(r * 17) as u8, (g * 17) as u8, (b * 17) as u8, 255])
        }
        6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]),
        _ => None,
    }
}

/// An HTML entity's character (`amp`, `lt`, `nbsp`, `lrm`, `#x5d0`, …).
pub(crate) fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "lrm" => '\u{200e}',
        "rlm" => '\u{200f}',
        _ => {
            let n = name.strip_prefix('#')?;
            let v = match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok()?,
                None => n.parse().ok()?,
            };
            char::from_u32(v)?
        }
    })
}

/// What the ASS override blocks of a SubRip or Matroska cue set for the whole cue.
#[derive(Default)]
pub(crate) struct Placement {
    pub align: Option<u8>,
    pub pos: Option<(f32, f32)>,
}

/// What reads the tags.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tags<'a> {
    /// The HTML ones people use in SubRip.
    Html,
    /// WebVTT's: anything in angle brackets; its style sheet.
    Vtt(&'a Sheet),
}

/// WebVTT's `::cue(…)` rules: a selector (`.class`, `b`, `` for all) and what it sets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sheet(pub Vec<(String, Look)>);

/// What a `::cue` rule sets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub colour: Option<Rgba>,
}

impl Sheet {
    /// Applies the rules for `selector`.
    pub(crate) fn apply(&self, selector: &str, s: &mut Style) {
        for (_, look) in self.0.iter().filter(|(n, _)| n == selector) {
            s.bold = look.bold.unwrap_or(s.bold);
            s.italic = look.italic.unwrap_or(s.italic);
            s.underline = look.underline.unwrap_or(s.underline);
            s.strike = look.strike.unwrap_or(s.strike);
            s.colour = look.colour.or(s.colour);
        }
    }
}

/// The height a SubRip's font sizes and positions are measured against (as players that turn
/// it into ASS do).
const SCREEN: (f32, f32) = (384.0, 288.0);
/// The size that is the usual one there.
const FONT: f32 = 16.0;

/// Whether what is between `<` and `>` is an HTML tag, or a time.
fn is_tag(inside: &str) -> bool {
    let s = inside.trim_start_matches('/');
    let end = s
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(s.len());
    let known = [
        "b", "i", "u", "s", "em", "strong", "strike", "del", "ins", "font", "br", "p", "span",
        "div", "center", "small", "big", "sub", "sup", "ruby", "rt", "rp", "rb", "c", "v", "lang",
        "html", "body",
    ];
    let name = s[..end].to_ascii_lowercase();
    let after = s[end..].chars().next();
    let ends = after.is_none_or(|c| c.is_whitespace() || matches!(c, '/' | '.' | '='));
    // Karaoke times have a fraction; `<12:30>` is something somebody says.
    let timed = s.contains(':') && s.contains(['.', ',']) && crate::srt::time(s).is_some();
    ends && known.contains(&name.as_str()) || timed
}

/// Parses SubRip-style cue text into a cue at the default bottom-centre place.
pub fn parse(text: &str) -> TextCue {
    let mut place = Placement::default();
    let lines = parse_into(text, Style::default(), &mut place, Tags::Html);
    TextCue {
        lines,
        align: place.align.unwrap_or(2),
        pos: place.pos,
        margin_v: None,
        flow: Default::default(),
    }
}

/// Parses into lines; `&amp;` and friends are decoded (WebVTT, and SubRip as players treat
/// it).
pub(crate) fn parse_into(
    text: &str,
    base: Style,
    place: &mut Placement,
    tags: Tags,
) -> Vec<Vec<Span>> {
    let mut out = Lines::with_style(base.clone());
    let mut stack: Vec<(String, Style)> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\r' => {}
            '\n' => out.newline(),
            '<' => {
                if let Some(end) = chars[i + 1..].iter().position(|&c| c == '>') {
                    let tag: String = chars[i + 1..i + 1 + end].iter().collect();
                    if tags != Tags::Html || is_tag(&tag) {
                        apply_tag(&tag, &mut out, &mut stack, tags);
                        i += end + 2;
                        continue;
                    }
                }
                out.push_char(c);
            }
            '{' if chars.get(i + 1) == Some(&'\\') => {
                if let Some(end) = chars[i + 1..].iter().position(|&c| c == '}') {
                    let block: String = chars[i + 1..i + 1 + end].iter().collect();
                    srt_override(&block, &mut out, place);
                    i += end + 2;
                    continue;
                }
                out.push_char(c);
            }
            '&' => {
                let rest: String = chars[i + 1..chars.len().min(i + 12)].iter().collect();
                if let Some(semi) = rest.find(';')
                    && let Some(ch) = entity(&rest[..semi])
                {
                    out.push_char(ch);
                    i += 1 + rest[..semi].chars().count() + 1;
                    continue;
                }
                out.push_char(c);
            }
            '\\' if matches!(chars.get(i + 1), Some('N') | Some('n')) => {
                // ASS-style line breaks in SubRip files.
                out.newline();
                i += 2;
                continue;
            }
            _ => out.push_char(c),
        }
        i += 1;
    }
    out.finish()
}

fn apply_tag(tag: &str, out: &mut Lines, stack: &mut Vec<(String, Style)>, tags: Tags) {
    let tag = tag.trim();
    if let Some(close) = tag.strip_prefix('/') {
        let name = close
            .trim()
            .split(['.', ' '])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        // `</rt>` may be left out before `</ruby>`.
        if let Some(at) = stack.iter().rposition(|(n, _)| *n == name) {
            if stack[at..].iter().any(|(n, _)| n == "rt") {
                out.read(false);
            } else if name == "ruby" {
                out.apart();
            }
            if stack[at..].iter().any(|(n, _)| n == "rp") {
                out.mute(false);
            }
            let (_, saved) = stack[at].clone();
            stack.truncate(at);
            *out.style_mut() = saved;
        }
        return;
    }
    // WebVTT timestamps inside a cue (`<00:00:01.500>`) and anything unnamed.
    let name_end = tag
        .find(|c: char| matches!(c, '.' | '/') || c.is_whitespace())
        .unwrap_or(tag.len());
    let name = tag[..name_end].to_ascii_lowercase();
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        return;
    }
    if name == "br" {
        out.newline();
        return;
    }
    let before = out.style().clone();
    let mut s = before.clone();
    match name.as_str() {
        "b" | "strong" => s.bold = true,
        "i" | "em" => s.italic = true,
        "u" | "ins" => s.underline = true,
        "s" | "strike" | "del" => s.strike = true,
        "ruby" => out.apart(),
        "rt" => out.read(true),
        "rp" => out.mute(true),
        "font" => {
            let lower = tag.to_ascii_lowercase();
            if let Some(at) = lower.find("color") {
                let v = tag[at + 5..]
                    .trim_start()
                    .trim_start_matches('=')
                    .trim_start();
                let v: String = v
                    .chars()
                    .take_while(|c| !c.is_whitespace() || *c == '"')
                    .collect();
                let v = v.trim_matches(['"', '\'']);
                let v = v.split(['"', '\'']).next().unwrap_or(v);
                if let Some(c) = colour(v) {
                    s.colour = Some(c);
                }
            }
            if let Some(at) = lower.find("size") {
                let v = tag[at + 4..].trim_start_matches(|c: char| {
                    c == '=' || c == '"' || c == '\'' || c.is_whitespace()
                });
                let v: String = v.chars().take_while(char::is_ascii_digit).collect();
                // Up to 7 it is one of HTML's steps, 3 the usual one.
                let scale = match v.parse::<f32>() {
                    Ok(n) if n >= 8.0 => Some(n / FONT),
                    Ok(n) if n >= 1.0 => Some(1.0 + (n - 3.0) * 0.2),
                    _ => None,
                };
                s.scale = scale.map(|k| k.clamp(0.5, 4.0)).or(s.scale);
            }
        }
        "c" => {
            // WebVTT classes: the default colour classes.
            for class in tag[name_end..].split('.').skip(1) {
                if let Some(c) = colour(class.split_whitespace().next().unwrap_or("")) {
                    s.colour = Some(c);
                }
            }
        }
        // Voice, language, ruby: text kept as is.
        _ => {}
    }
    if let Tags::Vtt(sheet) = tags {
        sheet.apply(&name, &mut s);
        let classes = tag[name_end..].split(char::is_whitespace).next();
        for class in classes.unwrap_or("").split('.').skip(1) {
            sheet.apply(&format!(".{class}"), &mut s);
        }
    }
    stack.push((name, before));
    if s != *out.style() {
        *out.style_mut() = s;
    }
}

/// An ASS override block in a SubRip cue: alignment, bold, italic, underline, colour.
fn srt_override(block: &str, out: &mut Lines, place: &mut Placement) {
    for t in block.split('\\').filter(|t| !t.is_empty()) {
        if let Some(v) = t.strip_prefix("an") {
            if let Ok(a) = v.trim().parse::<u8>()
                && (1..=9).contains(&a)
            {
                place.align = Some(a);
            }
        } else if let Some(v) = t.strip_prefix('b') {
            if let Ok(n) = v.trim().parse::<u32>() {
                out.style_mut().bold = n != 0;
            }
        } else if let Some(v) = t.strip_prefix('i') {
            if let Ok(n) = v.trim().parse::<u32>() {
                out.style_mut().italic = n != 0;
            }
        } else if let Some(v) = t.strip_prefix('u') {
            if let Ok(n) = v.trim().parse::<u32>() {
                out.style_mut().underline = n != 0;
            }
        } else if let Some(v) = t.strip_prefix('s').filter(|v| v.parse::<u32>().is_ok()) {
            out.style_mut().strike = v != "0";
        } else if let Some(v) = t.strip_prefix("1c").or_else(|| t.strip_prefix('c'))
            && let Some(c) = crate::ass::colour(v)
        {
            out.style_mut().colour = Some(c);
        } else if let Some(v) = t.strip_prefix("fs") {
            if let Ok(n) = v.trim().parse::<f32>()
                && n > 0.0
            {
                out.style_mut().scale = Some((n / FONT).clamp(0.5, 4.0));
            }
        } else if let Some(v) = t.strip_prefix("pos(") {
            let mut v = v.trim_end_matches(')').split(',').map(|n| n.trim().parse());
            if let (Some(Ok::<f32, _>(x)), Some(Ok::<f32, _>(y))) = (v.next(), v.next()) {
                let at = |v: f32, of: f32| (v / of).clamp(0.0, 1.0);
                place.pos = Some((at(x, SCREEN.0), at(y, SCREEN.1)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_lines() {
        let c = parse("<i>Hello</i> <b>world</b>\n<font color=\"#ff0000\">red</font> &amp; done");
        assert_eq!(c.lines.len(), 2);
        assert_eq!(c.lines[0][0].text, "Hello");
        assert!(c.lines[0][0].italic);
        assert_eq!(c.lines[0][1].text, " ");
        assert!(c.lines[0][2].bold);
        assert_eq!(c.lines[1][0].colour, Some([255, 0, 0, 255]));
        assert_eq!(c.lines[1][1].text, " & done");
        assert_eq!(c.align, 2);
    }

    #[test]
    fn readings_go_with_their_words() {
        let c = parse(
            "<ruby>漢字<rp>（</rp><rt>かんじ</rt><rp>）</rp></ruby>を<ruby>読<rt>よ</ruby>む",
        );
        let runs: Vec<_> = c.lines[0]
            .iter()
            .map(|s| (s.text.as_str(), s.over.as_deref()))
            .collect();
        assert_eq!(
            runs,
            [
                ("漢字", Some("かんじ")),
                ("を", None),
                ("読", Some("よ")),
                ("む", None)
            ]
        );
        assert_eq!(c.plain_text(), "漢字(かんじ)を読(よ)む");
        let c = parse("a <s>b</s> {\\s1}c{\\s0}d");
        let struck: Vec<_> = c.lines[0]
            .iter()
            .map(|s| (s.text.as_str(), s.strike))
            .collect();
        assert_eq!(
            struck,
            [
                ("a ", false),
                ("b", true),
                (" ", false),
                ("c", true),
                ("d", false)
            ]
        );
    }

    #[test]
    fn override_blocks_in_subrip() {
        let c = parse("{\\an8}{\\i1}Top{\\i0} line");
        assert_eq!(c.align, 8);
        assert!(c.lines[0][0].italic);
        assert!(!c.lines[0][1].italic);
        assert_eq!(c.plain_text(), "Top line");
    }

    #[test]
    fn what_is_no_tag_stays() {
        for s in [
            "<<红楼梦>>第一回",
            "1 < 2 而 3 > 2",
            "<注：旁白>他走了",
            "<12:30>",
            "<bang> <3",
        ] {
            assert_eq!(parse(s).plain_text(), s);
        }
        assert_eq!(parse("<B>a</B><br/>b<BR>c").plain_text(), "a\nb\nc");
        assert_eq!(parse("<00:00:01.500>x</c>").plain_text(), "x");
    }

    #[test]
    fn sizes_and_places() {
        let c = parse("{\\pos(192,72)}<font size=\"32\" color=red>Big</font>{\\fs8}small");
        assert_eq!(c.pos, Some((0.5, 0.25)));
        assert_eq!((c.lines[0][0].scale, c.lines[0][1].scale), (2.0, 0.5));
        assert_eq!(c.lines[0][0].colour, Some([255, 0, 0, 255]));
        assert_eq!(parse("<font size=3>x</font>").lines[0][0].scale, 1.0);
    }

    #[test]
    fn unknown_tags_keep_text() {
        let c = parse("<v Bob>Hi <lang he>שלום</lang></v>");
        assert_eq!(c.plain_text(), "Hi שלום");
        let c = parse("a < b");
        assert_eq!(c.plain_text(), "a < b");
    }

    #[test]
    fn colours() {
        assert_eq!(colour("#0f0"), Some([0, 255, 0, 255]));
        assert_eq!(colour("FFFF00"), Some([255, 255, 0, 255]));
        assert_eq!(colour("yellow"), Some([255, 255, 0, 255]));
        assert_eq!(colour("nope"), None);
    }
}
