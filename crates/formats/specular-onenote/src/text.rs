//! A paragraph: its text in runs, with links, equations and handwriting in the line.
//! [MS-ONE] 2.2.23; how links are hidden in the text and how equations are kept follows
//! onenote_parser 2.1.1 (MPL-2.0, <https://github.com/msiemens/onenote.rs>).

use std::fmt::Write;
use std::ops::Range;

use crate::bytes::{units, words};
use crate::html::{Pt, clip, escape, escaped, language, web};
use crate::ink::Bounds;
use crate::look::Look;
use crate::math::{Thing, Token, mathml};
use crate::names::prop;
use crate::page::{Flow, HALF_INCH, Room, Writer};
use crate::store::{Id, Props};

/// A link's address stands in the text itself: this character, `HYPERLINK "`, the address
/// and a closing quote, hidden by its style.
const LINK: u16 = 0xFDDF;

/// What the handwriting in a line can be besides ink.
const INK_SPACE: u32 = 0x0002_0026;
const INK_LINE_END: u32 = 0x0002_0027;

/// Bytes as Windows' Western code page has them.
fn ascii(b: &[u8]) -> Vec<u16> {
    const HIGH: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
        0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    b.iter()
        .map(|&b| match b {
            0x80..=0x9F => HIGH.get(usize::from(b) - 0x80).copied().unwrap_or(0xFFFD),
            _ => b.into(),
        })
        .collect()
}

/// The hidden addresses in `text`, with where they stand.
fn links(text: &[u16]) -> Vec<(Range<usize>, String)> {
    let word: Vec<u16> = "HYPERLINK \"".encode_utf16().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(i) = text
        .get(at..)
        .and_then(|t| t.iter().position(|&u| u == LINK))
    {
        let start = at + i;
        at = start + 1;
        let Some(rest) = text.get(at..).and_then(|t| t.strip_prefix(&word[..])) else {
            continue;
        };
        let Some(len) = rest.iter().position(|&u| u == u16::from(b'"')) else {
            // Then none of the following ends either.
            break;
        };
        let address = rest.get(..len).unwrap_or_default();
        at += word.len() + len + 1;
        found.push((start..at, String::from_utf16_lossy(address)));
    }
    found
}

/// Guesses how many lines the text will take.
struct Measure {
    width: f64,
    line: f64,
    lines: f64,
    widest: f64,
    tallest: f64,
}

impl Measure {
    fn wide(&mut self, w: f64) {
        self.line += w;
    }

    fn high(&mut self, h: f64) {
        self.tallest = self.tallest.max(h);
    }

    fn char(&mut self, c: char, look: &Look) {
        let size = look.size();
        let em = match c {
            '\t' => return self.wide(HALF_INCH),
            ' ' | 'i' | 'j' | 'l' | '.' | ',' | ';' | ':' | '\'' | '|' | 'I' => 0.27,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.85,
            'A'..='Z' => 0.6,
            c if u32::from(c) >= 0x1100 => 1.0,
            _ => 0.51,
        };
        self.wide(em * size * if look.bold { 1.05 } else { 1.0 });
        self.high(size * 1.22);
    }

    fn end_line(&mut self) {
        // Words don't fill lines to the end.
        self.lines += (self.line * 1.04 / self.width).ceil().max(1.0);
        self.widest = self.widest.max(self.line);
        self.line = 0.0;
    }
}

/// The paragraph being written.
struct Line<'o> {
    out: &'o mut String,
    block: Look,
    language: Option<&'static str>,
    measure: Measure,
    /// The end tag of the open link, and which link it is.
    link: Option<(&'static str, usize)>,
    zone: Vec<Token>,
    /// Whether the text ends with a line break, which needs something behind it to show.
    broken: bool,
}

impl Line<'_> {
    fn close_link(&mut self) {
        if let Some((end, _)) = self.link.take() {
            self.out.push_str(end);
        }
    }

    fn open_link(&mut self, n: usize, address: &str) {
        if self.link.is_some_and(|(_, open)| open == n) {
            return;
        }
        self.close_link();
        let address = clip(address, 4000);
        let end = match web(address) {
            Some(a) => {
                let _ = write!(self.out, "<a href=\"{}\">", escaped(a));
                "</a>"
            }
            None => {
                let _ = write!(self.out, "<span title=\"{}\">", escaped(address));
                "</span>"
            }
        };
        self.link = Some((end, n));
    }

    fn text(&mut self, text: &str, look: &Look) {
        let css = look.run_css(&self.block);
        let language = look.language.filter(|l| Some(*l) != self.language);
        let span = !css.is_empty() || language.is_some();
        if span {
            self.out.push_str("<span");
            if let Some(l) = language {
                let _ = write!(self.out, " lang=\"{l}\"");
            }
            if !css.is_empty() {
                let _ = write!(self.out, " style=\"{css}\"");
            }
            self.out.push('>');
        }
        let (start, end) = match (look.superscript, look.subscript) {
            (true, _) => ("<sup>", "</sup>"),
            (_, true) => ("<sub>", "</sub>"),
            _ => ("", ""),
        };
        self.out.push_str(start);
        let mut lines = text.split(['\u{B}', '\n', '\r', '\u{2028}', '\u{2029}']);
        let first = lines.next().unwrap_or("");
        self.piece(first, look);
        for line in lines {
            self.out.push_str("<br>");
            self.measure.end_line();
            self.broken = true;
            self.piece(line, look);
        }
        self.out.push_str(end);
        if span {
            self.out.push_str("</span>");
        }
    }

    fn piece(&mut self, text: &str, look: &Look) {
        escape(self.out, text);
        for c in text.chars() {
            self.measure.char(c, look);
        }
        self.broken &= text.is_empty();
    }

    /// Writes the equation collected so far. `alone` when nothing else is in the paragraph.
    fn equation(&mut self, alone: bool) {
        if !self.zone.is_empty() {
            let zone = std::mem::take(&mut self.zone);
            self.out.push_str(&mathml(&zone, alone));
            self.broken = false;
        }
    }
}

impl<'a> Writer<'_, 'a> {
    pub fn text(
        &mut self,
        out: &mut String,
        p: &Props<'a>,
        flow: &Flow,
        tags: &mut String,
    ) -> Room {
        let tint = self.tags(tags, p);
        let mut text: Vec<u16> = match p.bytes(prop::TEXT) {
            Some(b) => units(b).collect(),
            None => ascii(p.bytes(prop::TEXT_ASCII).unwrap_or(&[])),
        };
        while text.last() == Some(&0) {
            text.pop();
        }
        let mut ends: Vec<usize> = words(p.bytes(prop::RUN_ENDS).unwrap_or(&[]))
            .map(|e| e as usize)
            .collect();
        // Some versions start the text with a line break in a run of its own but leave that
        // out of the list of styles.
        if text.first() == Some(&0xB)
            && ends.first() == Some(&1)
            && p.objects(prop::RUN_STYLES).len() <= ends.len()
        {
            text.remove(0);
            ends.remove(0);
            for e in &mut ends {
                *e = e.saturating_sub(1);
            }
        }
        ends.push(text.len());

        let mut block = Look::default();
        if let Some(id) = p.object(prop::STYLE) {
            block.lay(&self.style(id));
        }
        block.tint(tint.0, tint.1);
        let language = p.word(prop::TEXT_LANGUAGE).and_then(language);
        let language = language.or(block.language);
        block.language = None;
        let space = |id| {
            let v = p.real(id).filter(|v| (0.0..100.0).contains(v));
            v.unwrap_or(0.0) * HALF_INCH
        };
        let (before, after) = (space(prop::SPACE_BEFORE), space(prop::SPACE_AFTER));
        let least = space(prop::LINE_SPACING);
        let tag = block.heading.map_or("p".into(), |h| format!("h{h}"));
        let _ = write!(out, "<{tag}");
        if let Some(l) = language {
            let _ = write!(out, " lang=\"{l}\"");
        }
        if let Some(rtl) = p.get(prop::TEXT_RTL).map(|_| p.flag(prop::TEXT_RTL))
            && rtl != flow.rtl
        {
            out.push_str(if rtl { " dir=\"rtl\"" } else { " dir=\"ltr\"" });
        }
        let mut css = block.block_css();
        match p.number(prop::ALIGNMENT) {
            Some(1) => css.push_str("text-align:center;"),
            Some(2) => css.push_str("text-align:right;"),
            _ => {}
        }
        for (side, v) in [("top", before), ("bottom", after)] {
            if v > 0.0 {
                let _ = write!(css, "padding-{side}:{};", Pt(v));
            }
        }
        if least > 0.0 {
            // Never so little that lines cover each other.
            let _ = write!(css, "line-height:max(1.22em,{});", Pt(least));
        }
        if !css.is_empty() {
            let _ = write!(out, " style=\"{css}\"");
        }
        out.push('>');

        let mut line = Line {
            out,
            measure: Measure {
                width: flow.width.max(1.0),
                line: 0.0,
                lines: 0.0,
                widest: 0.0,
                tallest: (block.size() * 1.22).max(least),
            },
            block,
            language,
            link: None,
            zone: Vec::new(),
            broken: true,
        };
        let empty = line.out.len();
        self.runs(&mut line, p, &text, &ends);
        let alone = line.out.len() == empty;
        line.equation(alone);
        line.close_link();
        if line.broken {
            line.out.push_str("<br>");
        }
        line.measure.end_line();
        let m = line.measure;
        let _ = write!(out, "</{tag}>");
        Room {
            w: m.widest.min(flow.width),
            h: m.lines * m.tallest + before + after,
        }
    }

    fn runs(&mut self, line: &mut Line, p: &Props<'a>, text: &[u16], ends: &[usize]) {
        let hidden = links(text);
        let mut marks = hidden.iter().enumerate().peekable();
        // The link the text is in, and the visible text of links without an address.
        let mut link: Option<(usize, &str)> = None;
        let styles = p.objects(prop::RUN_STYLES);
        let data = p.sets(prop::RUN_DATA);
        let mut objects = p.objects(prop::RUN_OBJECTS).iter();
        let mut from = 0;
        for (i, &end) in ends.iter().enumerate() {
            let end = end.min(text.len());
            if end <= from {
                continue;
            }
            if self.full(line.out) {
                return;
            }
            let mut look = line.block.clone();
            if let Some(Some(id)) = styles.get(i) {
                look.lay(&self.style(*id));
            }
            if !look.link {
                link = None;
            }
            if look.embedded {
                from = end;
                line.equation(false);
                line.close_link();
                let what = look.embedded_kind;
                self.handwriting(line, what, data.get(i), &mut objects);
                continue;
            }
            while from < end {
                let next = marks
                    .peek()
                    .map(|(n, (range, address))| (*n, range, address));
                let to = match next {
                    // Inside an address, or in front of one.
                    Some((n, range, address)) if range.start <= from => {
                        from = range.end.clamp(from, end);
                        if range.end <= end {
                            marks.next();
                            link = Some((n, address));
                        }
                        continue;
                    }
                    Some((_, range, _)) => range.start.min(end),
                    None => end,
                };
                let piece = text.get(from..to).unwrap_or_default();
                from = to;
                if look.hidden || piece.is_empty() {
                    continue;
                }
                if look.math {
                    line.close_link();
                    self.zone(line, piece, data.get(i), &look);
                    continue;
                }
                line.equation(false);
                let piece = String::from_utf16_lossy(piece);
                match link {
                    Some((n, address)) => line.open_link(n, address),
                    // An address that was typed links to itself.
                    None if look.link && web(&piece).is_some() => {
                        line.open_link(hidden.len() + i, &piece);
                    }
                    None => line.close_link(),
                }
                line.text(&piece, &look);
                if let Some(heard) = &mut self.heard {
                    heard.push_str(&piece.replace('\u{B}', " "));
                }
            }
        }
    }

    /// Takes a piece of an equation apart into text and the borders of its objects.
    fn zone(&mut self, line: &mut Line, piece: &[u16], data: Option<&Props>, look: &Look) {
        let sign = |id| {
            let c = data?.number(id)?;
            char::from_u32(u32::try_from(c).ok()?).filter(|c| *c != '\0')
        };
        let mut text = String::new();
        for c in char::decode_utf16(piece.iter().copied()) {
            let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
            let token = match c {
                '\u{FDD0}'..='\u{FDED}' => Token::Open(Thing {
                    kind: data.and_then(|d| d.word(prop::MATH_KIND)).unwrap_or(0),
                    columns: data.and_then(|d| d.word(prop::MATH_COLUMNS)).unwrap_or(1),
                    sign: sign(prop::MATH_CHAR),
                    close: sign(prop::MATH_CLOSE),
                    separator: sign(prop::MATH_SEPARATOR),
                }),
                '\u{FDEE}' => Token::Next,
                '\u{FDEF}' => Token::Close,
                c => {
                    text.push(c);
                    line.measure.char(c, look);
                    if let Some(heard) = &mut self.heard {
                        heard.push(c);
                    }
                    continue;
                }
            };
            if !text.is_empty() {
                line.zone.push(Token::Text(std::mem::take(&mut text)));
            }
            // Fractions and limits make the line higher.
            line.measure.high(look.size() * 3.0);
            line.zone.push(token);
        }
        if !text.is_empty() {
            line.zone.push(Token::Text(text));
        }
    }

    fn handwriting<'i>(
        &mut self,
        line: &mut Line,
        what: Option<u32>,
        data: Option<&Props<'a>>,
        objects: &mut (impl Iterator<Item = &'i Option<Id>> + Clone),
    ) {
        match what {
            Some(INK_SPACE | INK_LINE_END) => {
                // Some versions list an object for these that doesn't exist, others none.
                let next = objects.clone().next();
                if next.is_some_and(|id| id.is_none_or(|id| !self.space.objects.contains_key(&id)))
                {
                    objects.next();
                }
                if what == Some(INK_LINE_END) {
                    line.out.push_str("<br>");
                    line.measure.end_line();
                    line.broken = true;
                } else {
                    let w = data.and_then(|d| d.real(prop::INK_SPACE_WIDTH));
                    let w = w.unwrap_or(0.2).clamp(0.0, 100.0) * HALF_INCH;
                    let _ = write!(
                        line.out,
                        "<span style=\"display:inline-block;width:{}\"></span>",
                        Pt(w)
                    );
                    line.measure.wide(w);
                }
            }
            None => {
                let ink = objects.next().copied().flatten();
                match ink.and_then(|id| self.written(id, data)) {
                    Some((Bounds(l, t, r, b), svg)) => {
                        let _ = write!(line.out, "<span class=\"on-l\">{svg}</span>");
                        line.measure.wide(r - l);
                        line.measure.high(b - t);
                        line.broken = false;
                    }
                    None => self.damage(),
                }
            }
            Some(kind) => self.unknown(kind),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_found_in_the_text() {
        let text =
            "a\u{FDDF}HYPERLINK \"http://x\"link \u{FDDF}HYPERLINK \"y\"\u{FDDF}HYPERLINK \"z";
        let text: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(
            links(&text),
            [(1..22, "http://x".to_owned()), (27..41, "y".to_owned())]
        );
        assert_eq!(links(&[LINK; 5]), []);
    }

    #[test]
    fn western_bytes() {
        assert_eq!(
            String::from_utf16_lossy(&ascii(b"a\x93\xE4\x80")),
            "a\u{201C}ä€"
        );
    }
}
