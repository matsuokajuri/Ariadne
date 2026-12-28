//! What text looks like: the style of a paragraph with the differences of a run laid over it.
//! [MS-ONE] 2.2.43 and 2.2.44.

use std::fmt::Write;
use std::rc::Rc;

use crate::html::{Pt, clip, colour, known, language};
use crate::names::prop;
use crate::store::{Props, Value};

/// The style properties of one style object: no more than there are kinds of them.
pub type Style<'a> = Rc<[(u32, Value<'a>)]>;

const STYLE_PROPS: [u32; 17] = [
    prop::BOLD,
    prop::ITALIC,
    prop::UNDERLINE,
    prop::STRIKE,
    prop::SUPERSCRIPT,
    prop::SUBSCRIPT,
    prop::FONT,
    prop::FONT_SIZE,
    prop::COLOUR,
    prop::HIGHLIGHT,
    prop::LANGUAGE,
    prop::STYLE_NAME,
    prop::LINK,
    prop::HIDDEN,
    prop::MATH,
    prop::EMBEDDED,
    prop::EMBEDDED_KIND,
];

pub fn style<'a>(props: &Props<'a>) -> Style<'a> {
    STYLE_PROPS
        .iter()
        .filter_map(|&id| Some((id, props.get(id)?.clone())))
        .collect()
}

#[derive(Clone, PartialEq, Default)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub superscript: bool,
    pub subscript: bool,
    font: Option<Rc<str>>,
    /// In points.
    size: Option<f64>,
    /// "Automatic" is black.
    colour: u32,
    highlight: Option<u32>,
    pub language: Option<&'static str>,
    /// 1 to 6 for headings.
    pub heading: Option<u8>,
    pub link: bool,
    pub hidden: bool,
    pub math: bool,
    /// The run stands for something else than text.
    pub embedded: bool,
    pub embedded_kind: Option<u32>,
}

/// The name as it can stand between quotes in CSS and in an attribute.
fn font(name: &str) -> Option<Rc<str>> {
    let name: String = clip(name.trim(), 64)
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '@'))
        .collect();
    (!name.is_empty()).then(|| name.into())
}

impl Look {
    pub fn lay(&mut self, style: &[(u32, Value)]) {
        for (id, value) in style {
            match (*id, value) {
                (prop::BOLD, Value::Bool(b)) => self.bold = *b,
                (prop::ITALIC, Value::Bool(b)) => self.italic = *b,
                (prop::UNDERLINE, Value::Bool(b)) => self.underline = *b,
                (prop::STRIKE, Value::Bool(b)) => self.strike = *b,
                (prop::SUPERSCRIPT, Value::Bool(b)) => self.superscript = *b,
                (prop::SUBSCRIPT, Value::Bool(b)) => self.subscript = *b,
                (prop::LINK, Value::Bool(b)) => self.link = *b,
                (prop::HIDDEN, Value::Bool(b)) => self.hidden = *b,
                (prop::MATH, Value::Bool(b)) => self.math = *b,
                (prop::EMBEDDED, Value::Bool(b)) => self.embedded = *b,
                (prop::EMBEDDED_KIND, Value::Number(n)) => {
                    self.embedded_kind = u32::try_from(*n).ok();
                }
                (prop::FONT | prop::NUMBER_FONT, Value::Bytes(b)) => {
                    // Two bytes a character, and no more of them than `font` looks at.
                    let name = crate::bytes::utf16(b.get(..256).unwrap_or(b));
                    self.font = font(&name).or(self.font.take());
                }
                // Half points.
                (prop::FONT_SIZE, Value::Number(n @ 2..=2000)) => {
                    self.size = Some(*n as f64 / 2.0);
                }
                (prop::COLOUR, Value::Number(n)) => {
                    self.colour = known(*n as u32).unwrap_or(0);
                }
                (prop::HIGHLIGHT, Value::Number(n)) => self.highlight = known(*n as u32),
                (prop::LANGUAGE, Value::Number(n)) => {
                    self.language = language(*n as u32).or(self.language);
                }
                (prop::STYLE_NAME, Value::Bytes([b'h', 0, n @ b'1'..=b'6', 0, rest @ ..]))
                    if rest.iter().all(|&b| b == 0) =>
                {
                    self.heading = Some(n - b'0');
                }
                _ => {}
            }
        }
    }

    /// Takes over the colours a tag gives its paragraph.
    pub fn tint(&mut self, colour: Option<u32>, highlight: Option<u32>) {
        self.colour = colour.unwrap_or(self.colour);
        self.highlight = highlight.or(self.highlight);
    }

    pub fn size(&self) -> f64 {
        self.size.unwrap_or(11.0)
    }

    /// What a paragraph sets for all of it.
    pub fn block_css(&self) -> String {
        self.inherited(&Look::default())
    }

    /// What a run sets in a paragraph with the style `block`.
    pub fn run_css(&self, block: &Look) -> String {
        let mut css = self.inherited(block);
        match (self.underline, self.strike) {
            (true, true) => css.push_str("text-decoration:underline line-through;"),
            (true, false) => css.push_str("text-decoration:underline;"),
            (false, true) => css.push_str("text-decoration:line-through;"),
            (false, false) => {}
        }
        if let Some(c) = self.highlight {
            let _ = write!(css, "background:{};", colour(c));
        }
        css
    }

    fn inherited(&self, base: &Look) -> String {
        let mut css = String::new();
        if let Some(f) = self.font.as_ref().filter(|f| base.font.as_ref() != Some(f)) {
            let _ = write!(css, "font-family:'{f}',sans-serif;");
        }
        if self.size != base.size {
            let _ = write!(css, "font-size:{};", Pt(self.size()));
        }
        if self.bold != base.bold {
            css.push_str(if self.bold {
                "font-weight:bold;"
            } else {
                "font-weight:normal;"
            });
        }
        if self.italic != base.italic {
            css.push_str(if self.italic {
                "font-style:italic;"
            } else {
                "font-style:normal;"
            });
        }
        if self.colour != base.colour {
            let _ = write!(css, "color:{};", colour(self.colour));
        }
        css
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_only_says_what_differs() {
        let mut block = Look::default();
        let calibri: Vec<u8> = "Calibri"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        block.lay(&[
            (prop::FONT, Value::Bytes(&calibri)),
            (prop::FONT_SIZE, Value::Number(22)),
            (prop::COLOUR, Value::Number(0xFF00_0000)),
        ]);
        assert_eq!(
            block.block_css(),
            "font-family:'Calibri',sans-serif;font-size:11pt;"
        );
        let mut run = block.clone();
        run.lay(&[
            (prop::BOLD, Value::Bool(true)),
            (prop::STRIKE, Value::Bool(true)),
            (prop::COLOUR, Value::Number(0xFF)),
            (prop::HIGHLIGHT, Value::Number(0xFFFF)),
        ]);
        assert_eq!(
            run.run_css(&block),
            "font-weight:bold;color:#ff0000;text-decoration:line-through;background:#ffff00;"
        );
        assert_eq!(block.run_css(&block), "");
    }

    #[test]
    fn font_names_cannot_break_out() {
        assert_eq!(font("a';}<\"b").as_deref(), Some("ab"));
        assert_eq!(font("ＭＳ 明朝").as_deref(), Some("ＭＳ 明朝"));
        assert_eq!(font("\0"), None);
    }
}
