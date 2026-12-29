//! Outlook 信里的富文本：压缩过，里面常常裹着原来的网页，解出来就是它；
//! 真是富文本的，换成网页，只管字的样子和对齐。

use std::collections::HashMap;
use std::fmt::Write;

use super::words;
use crate::office::xml::escape;

/// 解开以后最多多大。
const MOST: usize = 256 << 20;
/// 词典里开头就有的话。
const START: &[u8] = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";

/// 解压（MS-OXRTFCP）。
pub fn unpack(b: &[u8]) -> Option<Vec<u8>> {
    let word = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let (size, magic) = (word(4)? as usize, word(8)?);
    let body = b.get(16..)?;
    if magic == 0x414C_454D {
        return Some(body[..size.min(body.len())].to_vec());
    }
    if magic != 0x7546_5A4C {
        return None;
    }
    let mut dict = [b' '; 4096];
    dict[..START.len()].copy_from_slice(START);
    let mut at = START.len();
    let mut out = Vec::with_capacity(size.min(1 << 24));
    let mut rest = body.iter().copied();
    'all: while let Some(flags) = rest.next() {
        for bit in 0..8 {
            if out.len() > MOST {
                return None;
            }
            if flags >> bit & 1 == 0 {
                let Some(c) = rest.next() else { break 'all };
                out.push(c);
                dict[at] = c;
                at = (at + 1) % 4096;
                continue;
            }
            let (Some(a), Some(b)) = (rest.next(), rest.next()) else {
                break 'all;
            };
            let v = usize::from(a) << 8 | usize::from(b);
            let from = v >> 4;
            if from == at {
                break 'all;
            }
            for i in 0..(v & 0xF) + 2 {
                let c = dict[(from + i) % 4096];
                out.push(c);
                dict[at] = c;
                at = (at + 1) % 4096;
            }
        }
    }
    Some(out)
}

/// 一个记号。
enum Token<'a> {
    Open,
    Close,
    /// 控制字，和后面的数。
    Word(&'a [u8], Option<i32>),
    /// `\'e4`
    Byte(u8),
    /// `\{` 这样一个符号的。
    Sign(u8),
    Text(&'a [u8]),
}

struct Tokens<'a>(&'a [u8]);

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        // 换行只是为了好看。
        while let [b'\r' | b'\n', rest @ ..] = self.0 {
            self.0 = rest;
        }
        let (&c, rest) = self.0.split_first()?;
        match c {
            b'{' | b'}' => {
                self.0 = rest;
                Some(if c == b'{' { Token::Open } else { Token::Close })
            }
            b'\\' => {
                let Some(&s) = rest.first() else {
                    self.0 = &[];
                    return None;
                };
                if s == b'\'' {
                    let hex = rest.get(1..3).and_then(|h| std::str::from_utf8(h).ok());
                    let v = hex.and_then(|h| u8::from_str_radix(h, 16).ok());
                    self.0 = rest.get(3..).unwrap_or(&[]);
                    return Some(Token::Byte(v.unwrap_or(b'?')));
                }
                if !s.is_ascii_alphabetic() {
                    self.0 = &rest[1..];
                    return Some(Token::Sign(s));
                }
                let n = rest
                    .iter()
                    .position(|c| !c.is_ascii_alphabetic())
                    .unwrap_or(rest.len());
                let (word, mut after) = rest.split_at(n);
                let digits = after
                    .iter()
                    .enumerate()
                    .position(|(i, c)| !(c.is_ascii_digit() || i == 0 && *c == b'-'))
                    .unwrap_or(after.len());
                let number = std::str::from_utf8(&after[..digits])
                    .ok()
                    .and_then(|d| d.parse().ok());
                if number.is_some() {
                    after = &after[digits..];
                }
                self.0 = after.strip_prefix(b" ").unwrap_or(after);
                Some(Token::Word(word, number))
            }
            _ => {
                let end = self
                    .0
                    .iter()
                    .position(|c| matches!(c, b'\\' | b'{' | b'}' | b'\r' | b'\n'));
                let (text, rest) = self.0.split_at(end.unwrap_or(self.0.len()));
                self.0 = rest;
                Some(Token::Text(text))
            }
        }
    }
}

/// 一组里的状态，出了这一组就恢复。
#[derive(Clone, Default)]
struct State {
    /// 不给人看的一组：字体表、图片……
    skip: bool,
    /// 裹着的网页标签里面。
    tag: bool,
    /// 只给认得富文本的软件看的。
    hidden: bool,
    font: i32,
    /// 一个 `\u` 后面跟着几个代替的字符。
    spare: usize,
    look: Look,
    /// 正在读字体表、颜色表。
    fonts: bool,
    colours: bool,
}

#[derive(Clone, Default, PartialEq)]
struct Look {
    bold: bool,
    italic: bool,
    under: bool,
    strike: bool,
    /// 半磅。
    size: i32,
    colour: i32,
    /// 0 平常，1 上标，-1 下标。
    raised: i8,
}

/// 换成网页；空的返回 `None`。
pub fn html(b: &[u8]) -> Option<String> {
    let head = &b[..b.len().min(4096)];
    let wrapped = memchr::memmem::find(head, b"\\fromhtml").is_some();
    let mut r = Reader {
        wrapped,
        out: String::new(),
        held: Vec::new(),
        page: 1252,
        pages: HashMap::new(),
        colours: Vec::new(),
        tint: [0; 3],
        shown: Look::default(),
        open: false,
        line: String::new(),
        align: "",
    };
    r.run(b);
    let text = r.out.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

struct Reader {
    wrapped: bool,
    out: String,
    /// 还没解码的字节：双字节的字分成两个 `\'`。
    held: Vec<u8>,
    page: u32,
    /// 每种字体用哪个代码页。
    pages: HashMap<i32, u32>,
    colours: Vec<[u8; 3]>,
    tint: [u8; 3],
    /// 正在用的样子，和是不是开着一个 `<span>`。
    shown: Look,
    open: bool,
    /// 这一段写了什么。
    line: String,
    align: &'static str,
}

impl Reader {
    fn flush(&mut self, s: &State) {
        if self.held.is_empty() {
            return;
        }
        let page = self.pages.get(&s.font).copied().unwrap_or(self.page);
        // 标签里面照整份文件的代码页。
        let page = if s.tag { self.page } else { page };
        let text = words::decode(&std::mem::take(&mut self.held), Some(&format!("cp{page}")));
        self.text(&text, s);
    }

    fn text(&mut self, t: &str, s: &State) {
        if self.wrapped {
            if s.tag || !s.hidden {
                self.out.push_str(t);
            }
            return;
        }
        if t.is_empty() {
            return;
        }
        if self.shown != s.look || !self.open {
            if self.open {
                self.line.push_str("</span>");
            }
            self.shown = s.look.clone();
            self.open = true;
            let l = &s.look;
            let mut css = String::new();
            let mut put = |on: bool, what: &str| {
                if on {
                    css.push_str(what);
                }
            };
            put(l.bold, "font-weight:bold;");
            put(l.italic, "font-style:italic;");
            put(
                l.under && l.strike,
                "text-decoration:underline line-through;",
            );
            put(l.under && !l.strike, "text-decoration:underline;");
            put(!l.under && l.strike, "text-decoration:line-through;");
            put(l.raised > 0, "vertical-align:super;font-size:smaller;");
            put(l.raised < 0, "vertical-align:sub;font-size:smaller;");
            if l.size > 0 && l.raised == 0 {
                let _ = write!(css, "font-size:{}pt;", f64::from(l.size) / 2.0);
            }
            if let Some([r, g, b]) = usize::try_from(l.colour)
                .ok()
                .and_then(|c| self.colours.get(c))
                && l.colour > 0
            {
                let _ = write!(css, "color:#{r:02x}{g:02x}{b:02x};");
            }
            let _ = write!(self.line, "<span style=\"{css}\">");
        }
        self.line.push_str(&escape(t));
    }

    fn end(&mut self) {
        if self.wrapped {
            self.out.push_str("\r\n");
            return;
        }
        if self.open {
            self.line.push_str("</span>");
            self.open = false;
        }
        let line = std::mem::take(&mut self.line);
        let line = if line.is_empty() { "<br>" } else { &line };
        let _ = write!(
            self.out,
            "<div style=\"white-space:pre-wrap;{}\">{line}</div>",
            self.align
        );
    }

    fn run(&mut self, b: &[u8]) {
        let mut s = State {
            spare: 1,
            ..State::default()
        };
        let mut stack: Vec<State> = Vec::new();
        // 刚开的一组：第一个控制字说它是什么；`star` 是“不认得就跳过”。
        let (mut fresh, mut star, mut drop) = (false, false, 0usize);
        for t in Tokens(b) {
            let first = std::mem::replace(&mut fresh, false);
            if !matches!(t, Token::Byte(_)) {
                self.flush(&s);
            }
            match t {
                Token::Open => {
                    stack.push(s.clone());
                    (fresh, star, drop) = (true, false, 0);
                }
                Token::Close => {
                    s = stack.pop().unwrap_or_default();
                    drop = 0;
                }
                Token::Sign(b'*') if first => (fresh, star) = (true, true),
                Token::Sign(c) if !s.skip => {
                    let c = match c {
                        b'~' => "\u{a0}",
                        b'_' => "\u{2011}",
                        b'{' => "{",
                        b'}' => "}",
                        b'\\' => "\\",
                        b'\n' | b'\r' => {
                            self.end();
                            ""
                        }
                        _ => "",
                    };
                    self.text(c, &s);
                }
                Token::Byte(c) if !s.skip => {
                    if drop > 0 {
                        drop -= 1;
                    } else {
                        self.held.push(c);
                    }
                }
                Token::Text(mut t) => {
                    let n = drop.min(t.len());
                    drop -= n;
                    t = &t[n..];
                    if s.colours && t.contains(&b';') {
                        self.colours.push(std::mem::take(&mut self.tint));
                    }
                    if !s.skip {
                        self.held.extend_from_slice(t);
                        self.flush(&s);
                    }
                }
                Token::Word(w, n) => {
                    if star && first && !matches!(w, b"htmltag") {
                        s.skip = true;
                    }
                    self.word(w, n, &mut s, &mut drop);
                }
                _ => {}
            }
        }
        self.flush(&s);
        if !self.wrapped && !self.line.is_empty() {
            self.end();
        }
    }

    fn word(&mut self, w: &[u8], n: Option<i32>, s: &mut State, drop: &mut usize) {
        let on = n != Some(0);
        match w {
            b"ansicpg" => self.page = n.unwrap_or(1252) as u32,
            b"fonttbl" => (s.skip, s.fonts) = (true, true),
            b"colortbl" => (s.skip, s.colours) = (true, true),
            b"stylesheet" | b"info" | b"pict" | b"object" | b"header" | b"footer" | b"footnote"
            | b"mhtmltag" | b"listtable" | b"generator" => s.skip = true,
            b"red" => self.tint[0] = n.unwrap_or(0) as u8,
            b"green" => self.tint[1] = n.unwrap_or(0) as u8,
            b"blue" => self.tint[2] = n.unwrap_or(0) as u8,
            b"f" => s.font = n.unwrap_or(0),
            b"fcharset" if s.fonts => {
                let page = match n.unwrap_or(0) {
                    0 => 1252,
                    128 => 932,
                    129 => 949,
                    134 => 936,
                    136 => 950,
                    161 => 1253,
                    162 => 1254,
                    163 => 1258,
                    177 => 1255,
                    178 => 1256,
                    186 => 1257,
                    204 => 1251,
                    222 => 874,
                    238 => 1250,
                    _ => return,
                };
                self.pages.insert(s.font, page);
            }
            _ if s.skip => {}
            b"htmltag" => (s.tag, s.hidden) = (true, false),
            b"htmlrtf" => s.hidden = on,
            b"uc" => s.spare = n.unwrap_or(1).clamp(0, 8) as usize,
            b"u" => {
                let c = n.unwrap_or(0) as u16;
                *drop = s.spare;
                // 两个半个的字凑成一个。
                if (0xDC00..0xE000).contains(&c) {
                    self.low(c, s);
                } else if (0xD800..0xDC00).contains(&c) {
                    self.tail(c, s);
                } else if let Some(c) = char::from_u32(u32::from(c)) {
                    self.text(c.encode_utf8(&mut [0; 4]), s);
                }
            }
            b"par" | b"line" => self.end(),
            b"tab" => self.text("\t", s),
            b"lquote" => self.text("‘", s),
            b"rquote" => self.text("’", s),
            b"ldblquote" => self.text("\u{201C}", s),
            b"rdblquote" => self.text("\u{201D}", s),
            b"bullet" => self.text("•", s),
            b"endash" => self.text("–", s),
            b"emdash" => self.text("—", s),
            b"b" => s.look.bold = on,
            b"i" => s.look.italic = on,
            b"ul" => s.look.under = on,
            b"ulnone" => s.look.under = false,
            b"strike" => s.look.strike = on,
            b"super" => s.look.raised = i8::from(on),
            b"sub" => s.look.raised = -i8::from(on),
            b"nosupersub" => s.look.raised = 0,
            b"fs" => s.look.size = n.unwrap_or(0).clamp(0, 400),
            b"cf" => s.look.colour = n.unwrap_or(0),
            b"plain" => s.look = Look::default(),
            b"pard" | b"ql" => self.align = "",
            b"qc" => self.align = "text-align:center",
            b"qr" => self.align = "text-align:right",
            b"qj" => self.align = "text-align:justify",
            _ => {}
        }
    }

    /// 前半个先写成私用区的一个字，等后半个来了换掉。
    fn tail(&mut self, high: u16, s: &State) {
        let c = char::from_u32(0xF_0000 + u32::from(high - 0xD800)).unwrap_or(' ');
        self.text(c.encode_utf8(&mut [0; 4]), s);
    }

    fn low(&mut self, low: u16, s: &State) {
        let line = if self.wrapped {
            &mut self.out
        } else {
            &mut self.line
        };
        let Some(high) = line.chars().next_back().map(u32::from) else {
            return;
        };
        if (0xF_0000..0xF_0400).contains(&high) {
            line.pop();
            let c = 0x1_0000 + ((high - 0xF_0000) << 10) + u32::from(low - 0xDC00);
            if let Some(c) = char::from_u32(c) {
                self.text(c.encode_utf8(&mut [0; 4]), s);
            }
        }
    }
}
