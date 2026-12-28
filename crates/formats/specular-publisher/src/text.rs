//! Stories: the text of a publication, before it is set into frames.

use std::sync::Arc;

/// Pieces of text read at most.
pub(crate) const MAX_RUNS: usize = 300_000;

#[derive(Clone, Debug, Default)]
pub(crate) struct Story {
    pub paras: Vec<Para>,
    /// Widths and heights (points) of the frames it runs through, in order, where known.
    pub frames: Vec<(f64, f64)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Para {
    pub style: ParaStyle,
    pub runs: Vec<Run>,
    /// The table cell it belongs to.
    pub cell: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Run {
    pub text: String,
    pub style: CharStyle,
    /// Where a link leads.
    pub link: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CharStyle {
    pub font: String,
    /// Points.
    pub size: f64,
    /// As the drawing records write colours.
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
    /// Kind of line: 0 none, 1 single, 2 words only, 3 double and so on.
    pub underline: u8,
    pub outline: bool,
    pub shadow: bool,
    pub emboss: bool,
    pub engrave: bool,
    pub small_caps: bool,
    pub all_caps: bool,
    /// 1 above, 2 below the line.
    pub script: u8,
    /// Width of the letters and of the space each takes, in per cent.
    pub scale: f64,
    pub tracking: f64,
    /// Windows language number.
    pub lang: u16,
    /// Marks a character that stands for something else, such as the page number.
    pub special: u8,
}

impl Default for CharStyle {
    fn default() -> Self {
        Self {
            font: String::new(),
            size: 10.0,
            color: 0,
            bold: false,
            italic: false,
            underline: 0,
            outline: false,
            shadow: false,
            emboss: false,
            engrave: false,
            small_caps: false,
            all_caps: false,
            script: 0,
            scale: 100.0,
            tracking: 100.0,
            lang: 0,
            special: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Align {
    #[default]
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Spacing {
    Points(f64),
    /// Multiples of the height the font asks for.
    Lines(f64),
}

/// Lengths are in points.
#[derive(Clone, Debug, Default)]
pub(crate) struct ParaStyle {
    /// Which of the text styles of the file it follows.
    pub base: usize,
    pub align: Align,
    pub spacing: Option<Spacing>,
    pub before: f64,
    pub after: f64,
    pub first: f64,
    pub left: f64,
    pub right: f64,
    pub tabs: Vec<f64>,
    pub list: Option<List>,
    /// Lines and letters of a large initial.
    pub initial: (u32, u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct List {
    /// A list with this sign, or a numbered one.
    pub bullet: Option<char>,
    pub numbering: u8,
    pub around: u8,
    pub restart: Option<u32>,
}

impl List {
    /// The number as the list writes it.
    pub fn number(&self, n: u32) -> String {
        let s = match self.numbering {
            1 => roman(n),
            2 => roman(n).to_lowercase(),
            3 => letters(n),
            4 => letters(n).to_lowercase(),
            0x16 => format!("{n:02}"),
            _ => n.to_string(),
        };
        match self.around {
            0 => format!("{s})"),
            1 => format!("({s})"),
            4 => format!("{s}]"),
            5 => format!("{s}:"),
            6 => format!("[{s}]"),
            7 => format!("-{s}-"),
            8 => format!("{s}、"),
            _ => format!("{s}."),
        }
    }
}

fn roman(mut n: u32) -> String {
    const STEPS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if n > 4000 {
        return n.to_string();
    }
    let mut s = String::new();
    for (value, sign) in STEPS {
        while n >= value {
            s.push_str(sign);
            n -= value;
        }
    }
    s
}

fn letters(n: u32) -> String {
    if n == 0 || n > 1000 {
        return n.to_string();
    }
    let letter = char::from(b'A' + ((n - 1) % 26) as u8);
    String::from(letter).repeat((n as usize - 1) / 26 + 1)
}

/// Text for HTML and SVG, in elements and in attributes; without control characters.
pub(crate) fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_numbers() {
        let list = |numbering, around| List {
            numbering,
            around,
            ..List::default()
        };
        assert_eq!(list(0, 2).number(7), "7.");
        assert_eq!(list(1, 1).number(1994), "(MCMXCIV)");
        assert_eq!(list(4, 0).number(28), "bb)");
        assert_eq!(list(3, 6).number(0), "[0]");
    }
}
