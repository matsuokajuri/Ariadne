//! Equations. OneNote keeps them as RichEdit does: text in which U+FDD0 opens an object (a
//! fraction, a root, …), U+FDEE parts its arguments and U+FDEF closes it; the data of the run
//! with the opening character says what it is. The kinds are those of `OBJECTTYPE` in the
//! Windows SDK's `tom.h`, the order of the arguments that of the same documentation.

use std::fmt::Write;

use crate::html::escape;

#[derive(Default, Debug)]
pub struct Thing {
    pub kind: u32,
    pub columns: u32,
    pub sign: Option<char>,
    pub close: Option<char>,
    pub separator: Option<char>,
}

#[derive(Debug)]
pub enum Token {
    Text(String),
    Open(Thing),
    Next,
    Close,
}

const DEEPEST: u32 = 24;

/// The equation as MathML; large when it stands alone in its paragraph.
pub fn mathml(tokens: &[Token], alone: bool) -> String {
    let mut reader = Reader { tokens, at: 0 };
    let mut out = String::from(if alone {
        "<math displaystyle=\"true\">"
    } else {
        "<math>"
    });
    while reader.at < tokens.len() {
        out.push_str(&reader.row(0));
        // Steps over a part or end that belongs to nothing.
        reader.at += 1;
    }
    out.push_str("</math>");
    out
}

struct Reader<'t> {
    tokens: &'t [Token],
    at: usize,
}

impl Reader<'_> {
    /// Everything up to the end of this argument.
    fn row(&mut self, depth: u32) -> String {
        let mut out = String::new();
        while let Some(t) = self.tokens.get(self.at) {
            match t {
                Token::Text(s) => atoms(&mut out, s),
                Token::Open(thing) if depth < DEEPEST => {
                    let mut args = Vec::new();
                    loop {
                        self.at += 1;
                        args.push(self.row(depth + 1));
                        if !matches!(self.tokens.get(self.at), Some(Token::Next)) {
                            break;
                        }
                    }
                    build(&mut out, thing, &args);
                }
                Token::Open(_) => {}
                Token::Next | Token::Close => break,
            }
            self.at += 1;
        }
        out
    }
}

/// Splits text into numbers, names and signs.
fn atoms(out: &mut String, s: &str) {
    #[derive(PartialEq, Clone, Copy)]
    enum Kind {
        Number,
        Word,
        Other,
        Single(&'static str),
    }
    let kind = |c: char| match c {
        '0'..='9' | '.' => Kind::Number,
        'A'..='Z' | 'a'..='z' => Kind::Word,
        // Letters made for equations are already slanted or bold.
        '\u{1D400}'..='\u{1D7FF}' | '\u{2100}'..='\u{214F}' => Kind::Single("mi"),
        c if c.is_whitespace() => Kind::Single(""),
        c if c.is_alphabetic() && u32::from(c) >= 0x2E80 => Kind::Other,
        c if c.is_alphabetic() => Kind::Single("mi"),
        _ => Kind::Single("mo"),
    };
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        let k = kind(c);
        let mut word = String::from(c);
        if !matches!(k, Kind::Single(_)) {
            while let Some(c) = chars.next_if(|c| kind(*c) == k) {
                word.push(c);
            }
        }
        let tag = match k {
            Kind::Number => "mn",
            Kind::Word => "mi",
            Kind::Other => "mtext",
            Kind::Single("") => {
                out.push_str("<mspace width=\".28em\"/>");
                continue;
            }
            Kind::Single(t) => t,
        };
        let how = match c {
            // A lone letter is slanted unless told not to be.
            _ if k == Kind::Word && word.len() == 1 => " mathvariant=\"normal\"",
            // Only the brackets of objects grow with what they enclose.
            '(' | ')' | '[' | ']' | '{' | '}' | '|' | '/' => " stretchy=\"false\"",
            _ => "",
        };
        let _ = write!(out, "<{tag}{how}>");
        escape(out, &word);
        let _ = write!(out, "</{tag}>");
    }
}

fn build(out: &mut String, t: &Thing, args: &[String]) {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    let row = |i: usize| format!("<mrow>{}</mrow>", arg(i));
    let sign = |c: Option<char>, usual: char| {
        let mut s = String::from("<mo>");
        escape(&mut s, c.unwrap_or(usual).encode_utf8(&mut [0; 4]));
        s + "</mo>"
    };
    let _ = match t.kind {
        10 => write!(
            out,
            "<mover accent=\"true\">{}{}</mover>",
            row(0),
            sign(t.sign, '\u{302}')
        ),
        12 => write!(
            out,
            "<mrow style=\"border:.75pt solid;padding:2pt\">{}</mrow>",
            arg(0)
        ),
        13 | 14 => {
            let between = sign(t.separator, '|');
            let inside: Vec<String> = (0..args.len()).map(row).collect();
            write!(
                out,
                "<mrow>{}{}{}</mrow>",
                sign(t.sign, '('),
                inside.join(&between),
                sign(t.close, ')')
            )
        }
        15 | 20 => {
            let columns = if t.kind == 20 { t.columns.max(1) } else { 1 };
            out.push_str(if t.kind == 15 {
                "<mtable displaystyle=\"true\" style=\"text-align:left\">"
            } else {
                "<mtable>"
            });
            for cells in args.chunks(columns as usize) {
                out.push_str("<mtr>");
                for c in cells {
                    let _ = write!(out, "<mtd>{c}</mtd>");
                }
                out.push_str("</mtr>");
            }
            write!(out, "</mtable>")
        }
        16 => write!(out, "<mfrac>{}{}</mfrac>", row(0), row(1)),
        17 => write!(out, "{}<mo>\u{2061}</mo>{}", row(0), row(1)),
        18 => write!(
            out,
            "<mmultiscripts>{}<mprescripts/>{}{}</mmultiscripts>",
            row(2),
            row(0),
            row(1)
        ),
        19 => write!(out, "<munder>{}{}</munder>", row(0), row(1)),
        21 => {
            let op = sign(t.sign, '\u{222B}');
            // Limits stand beside integrals and above and below other signs.
            let beside = matches!(t.sign.unwrap_or('\u{222B}'), '\u{222B}'..='\u{2233}');
            let (both, low, high) = if beside {
                ("msubsup", "msub", "msup")
            } else {
                ("munderover", "munder", "mover")
            };
            let _ = match (arg(0).is_empty(), arg(1).is_empty()) {
                (true, true) => write!(out, "{op}"),
                (false, true) => write!(out, "<{low}>{op}{}</{low}>", row(0)),
                (true, false) => write!(out, "<{high}>{op}{}</{high}>", row(1)),
                (false, false) => write!(out, "<{both}>{op}{}{}</{both}>", row(0), row(1)),
            };
            write!(out, "{}", row(2))
        }
        23 => write!(
            out,
            "<mrow style=\"border-top:.6pt solid\">{}</mrow>",
            arg(0)
        ),
        24 => write!(out, "<mphantom>{}</mphantom>", arg(0)),
        25 if arg(0).is_empty() => write!(out, "<msqrt>{}</msqrt>", arg(1)),
        25 if args.len() == 1 => write!(out, "<msqrt>{}</msqrt>", arg(0)),
        25 => write!(out, "<mroot>{}{}</mroot>", row(1), row(0)),
        26 => write!(out, "<mrow>{}<mo>/</mo>{}</mrow>", row(0), row(1)),
        27 => write!(
            out,
            "<mfrac linethickness=\"0\">{}{}</mfrac>",
            row(0),
            row(1)
        ),
        28 => write!(
            out,
            "<mover>{}{}</mover>",
            sign(t.sign, '\u{2192}').replacen("<mo>", "<mo stretchy=\"true\">", 1),
            row(0)
        ),
        29 => write!(out, "<msub>{}{}</msub>", row(0), row(1)),
        30 => write!(out, "<msubsup>{}{}{}</msubsup>", row(0), row(1), row(2)),
        31 => write!(out, "<msup>{}{}</msup>", row(0), row(1)),
        32 => write!(
            out,
            "<mrow style=\"border-bottom:.6pt solid\">{}</mrow>",
            arg(0)
        ),
        33 => write!(out, "<mover>{}{}</mover>", row(0), row(1)),
        // Plain boxes, and what isn't known: the arguments one after another.
        _ => write!(out, "<mrow>{}</mrow>", args.concat()),
    };
    // Arguments a layout has no place for are still text.
    let used = match t.kind {
        10 | 12 | 23 | 24 | 28 | 32 => 1,
        16 | 17 | 19 | 25..=27 | 29 | 31 | 33 => 2,
        18 | 21 | 30 => 3,
        _ => args.len(),
    };
    for extra in args.iter().skip(used) {
        out.push_str(extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(kind: u32) -> Token {
        Token::Open(Thing {
            kind,
            ..Thing::default()
        })
    }

    fn text(s: &str) -> Token {
        Token::Text(s.into())
    }

    #[test]
    fn a_fraction_with_a_root() {
        let t = [
            text("x="),
            open(16),
            text("1"),
            Token::Next,
            open(25),
            Token::Next,
            text("20"),
            Token::Close,
            Token::Close,
        ];
        assert_eq!(
            mathml(&t, false),
            "<math><mi mathvariant=\"normal\">x</mi><mo>=</mo>\
             <mfrac><mrow><mn>1</mn></mrow><mrow><msqrt><mn>20</mn></msqrt></mrow></mfrac></math>"
        );
    }

    #[test]
    fn a_sum_with_limits() {
        let t = [
            Token::Open(Thing {
                kind: 21,
                sign: Some('∑'),
                ..Thing::default()
            }),
            text("i"),
            Token::Next,
            text("n"),
            Token::Next,
            text("<"),
            Token::Close,
        ];
        let m = mathml(&t, true);
        assert!(m.starts_with("<math displaystyle=\"true\"><munderover><mo>∑</mo><mrow>"));
        assert!(m.ends_with("</munderover><mrow><mo>&lt;</mo></mrow></math>"));
    }

    #[test]
    fn no_text_is_lost_when_the_structure_is_broken() {
        // Ends without a start, starts without an end, too many arguments, too deep.
        let mut t = vec![Token::Close, text("a"), Token::Next, text("b"), open(29)];
        t.extend([text("c"), Token::Next, text("d"), Token::Next, text("e")]);
        t.push(Token::Close);
        t.extend((0..200).map(|_| open(31)));
        t.push(text("f"));
        t.extend((0..300).map(|_| Token::Close));
        t.push(text("g"));
        let m = mathml(&t, false);
        for c in 'a'..='g' {
            assert!(m.contains(&format!(">{c}<")), "{c} in {m}");
        }
        for tag in ["mrow", "msup", "msub", "math"] {
            let count = |s: String| m.matches(&s).count();
            assert_eq!(
                count(format!("<{tag}>")),
                count(format!("</{tag}>")),
                "{tag}"
            );
        }
    }
}
