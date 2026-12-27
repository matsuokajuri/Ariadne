//! Raw HTML in Markdown: which lines start an HTML block (CommonMark 4.6), one tag, comment
//! or declaration at a time (CommonMark 6.6), and what of a tag the page layout is given.
//!
//! Only markup that shows something is passed on; scripts, style sheets and event handlers
//! never are. Names HTML does not have (`Vec<String>`, `<your-name>`) are no tags here: a
//! browser would swallow them, a reader should see them.

use specular_epub::{html_escape as esc, unescape};

/// Elements passed on under their own name.
const SHOWN: &[&str] = &[
    "abbr",
    "acronym",
    "address",
    "article",
    "aside",
    "b",
    "bdi",
    "bdo",
    "big",
    "blockquote",
    "caption",
    "center",
    "cite",
    "code",
    "dd",
    "del",
    "details",
    "dfn",
    "dir",
    "div",
    "dl",
    "dt",
    "em",
    "fieldset",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "i",
    "ins",
    "kbd",
    "label",
    "legend",
    "li",
    "main",
    "mark",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "ruby",
    "s",
    "samp",
    "section",
    "small",
    "span",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "tt",
    "u",
    "ul",
    "var",
];

/// Elements whose tags show nothing themselves; what is inside them is shown.
const SILENT: &[&str] = &[
    "base", "body", "button", "col", "colgroup", "data", "datalist", "dialog", "form", "frame",
    "frameset", "head", "html", "link", "map", "area", "meta", "meter", "nobr", "noframes",
    "noscript", "optgroup", "option", "output", "param", "picture", "progress", "rb", "rtc",
    "search", "select", "slot", "source", "textarea", "track",
];

/// Elements left out with everything inside them.
const DROPPED: &[&str] = &["script", "style", "template", "title", "rp"];

/// Elements that play or load something else: their address is shown in their place.
const PLAYED: &[&str] = &["video", "audio", "iframe", "object", "embed", "canvas"];

/// Elements [`crate::markdown`] writes in its own way.
const SPECIAL: &[&str] = &[
    "a", "br", "hr", "img", "input", "q", "rt", "wbr", "svg", "math",
];

/// Elements that start an HTML block wherever they begin a line (CommonMark's sixth kind).
const BLOCK: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

/// Elements whose block runs to their end tag, blank lines and all.
const VERBATIM: &[&str] = &["pre", "script", "style", "textarea", "svg"];

/// How far the end of a comment is looked for: every `<!--` of a text without one is a
/// search to the end of it. (A comment that is a block of its own may be any length.)
const MAX_COMMENT: usize = 4 << 10;
/// Most attributes kept of a tag.
const MAX_ATTRS: usize = 64;

/// What the layout does with an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Shown,
    Silent,
    Dropped,
    Played,
    Special,
}

/// `None` for a name HTML does not have.
pub(crate) fn role(name: &str) -> Option<Role> {
    [
        (SHOWN, Role::Shown),
        (SILENT, Role::Silent),
        (DROPPED, Role::Dropped),
        (PLAYED, Role::Played),
        (SPECIAL, Role::Special),
    ]
    .iter()
    .find_map(|(names, r)| names.contains(&name).then_some(*r))
}

/// One piece of raw HTML.
#[derive(Debug, PartialEq)]
pub(crate) enum Raw {
    Open(Tag),
    Close(String),
    /// A comment, declaration or processing instruction.
    Nothing,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Tag {
    /// Lower-cased.
    pub name: String,
    /// Names lower-cased, values with their entities replaced.
    pub attrs: Vec<(String, String)>,
    pub empty: bool,
}

impl Tag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.trim())
    }

    /// The attributes the layout reads, as markup.
    pub fn kept(&self) -> String {
        let mut out = String::new();
        for (n, v) in &self.attrs {
            let v = match n.as_str() {
                "align" | "dir" | "lang" | "colspan" | "rowspan" | "start" | "value" | "border" => {
                    v.clone()
                }
                "width" | "height" if self.name == "img" => v.clone(),
                "style" => style(v),
                "color" if self.name == "font" => style(&format!("color:{v}")),
                _ => continue,
            };
            if !v.is_empty() {
                let n = if n == "color" { "style" } else { n };
                out.push_str(&format!(" {n}=\"{}\"", esc(&v)));
            }
        }
        out
    }
}

/// The declarations of a `style` attribute that are safe to follow. Backgrounds are not
/// drawn, so a colour chosen to stand out from one (or too light for the paper) is not
/// used either: the words would be there but not to be seen.
fn style(css: &str) -> String {
    let low = css.to_ascii_lowercase();
    let on_background = low.contains("background");
    let mut out = String::new();
    for d in low.split(';') {
        let Some((name, value)) = d.split_once(':') else {
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        let keep = match name {
            "color" => !on_background && !pale(value),
            "text-align" | "font-weight" | "font-style" | "font-size" | "text-decoration"
            | "text-transform" | "vertical-align" | "white-space" | "width" | "height"
            | "display" | "list-style" | "list-style-type" | "text-indent" | "direction" => true,
            n => n.starts_with("margin") || n.starts_with("padding"),
        };
        if keep {
            out.push_str(&format!("{name}:{value};"));
        }
    }
    out
}

/// Whether a colour is too light to read on white paper.
pub(crate) fn pale(c: &str) -> bool {
    let rgb: Vec<f32> = if let Some(h) = c.strip_prefix('#').filter(|h| h.is_ascii()) {
        let n = if h.len() < 6 { 1 } else { 2 };
        (0..3)
            .filter_map(|i| u8::from_str_radix(h.get(i * n..(i + 1) * n)?, 16).ok())
            .map(|v| f32::from(v) * if n == 1 { 17.0 } else { 1.0 })
            .collect()
    } else if let Some(v) = c.strip_prefix("rgb") {
        v.trim_start_matches('a')
            .trim_start_matches('(')
            .split([',', ' ', '/', ')'])
            .filter_map(|v| v.trim().parse().ok())
            .take(3)
            .collect()
    } else {
        return c.contains("white")
            || c == "transparent"
            || matches!(
                c,
                "snow" | "ivory" | "azure" | "beige" | "linen" | "seashell" | "honeydew"
            )
            || (c.starts_with("light") && c.contains("yellow"));
    };
    matches!(rgb[..], [r, g, b] if 0.3 * r + 0.59 * g + 0.11 * b > 215.0)
}

/// The raw HTML at the start of `s` (at its `<`) and its length. Tags are read a little more
/// freely than CommonMark asks: a quoted value may touch the next attribute.
pub(crate) fn raw_at(s: &str) -> Option<(Raw, usize)> {
    let rest = s.strip_prefix('<')?;
    let past = |end: &str, from: usize| {
        let e = s[from..s.floor_char_boundary(from + MAX_COMMENT)].find(end)?;
        Some((Raw::Nothing, from + e + end.len()))
    };
    if let Some(r) = rest.strip_prefix("!--") {
        // `<!-->` and `<!--->` are whole comments.
        return match r {
            r if r.starts_with('>') => Some((Raw::Nothing, 5)),
            r if r.starts_with("->") => Some((Raw::Nothing, 6)),
            _ => past("-->", 4),
        };
    }
    if rest.starts_with("![CDATA[") {
        return past("]]>", 9);
    }
    if rest.starts_with('?') {
        return past("?>", 2);
    }
    if let Some(r) = rest.strip_prefix('!') {
        return r
            .starts_with(|c: char| c.is_ascii_alphabetic())
            .then(|| past(">", 2))?;
    }
    if let Some(r) = rest.strip_prefix('/') {
        let n = name_len(r)?;
        let tail = r[n..].trim_start();
        tail.strip_prefix('>')?;
        return Some((
            Raw::Close(r[..n].to_ascii_lowercase()),
            s.len() - tail.len() + 1,
        ));
    }
    let n = name_len(rest)?;
    let mut tag = Tag {
        name: rest[..n].to_ascii_lowercase(),
        attrs: Vec::new(),
        empty: false,
    };
    let mut r = &rest[n..];
    // White space has to come before an attribute, except after a quoted value.
    let mut quoted = false;
    loop {
        let t = r.trim_start();
        if let Some(t) = t.strip_prefix("/>") {
            tag.empty = true;
            return Some((Raw::Open(tag), s.len() - t.len()));
        }
        if let Some(t) = t.strip_prefix('>') {
            return Some((Raw::Open(tag), s.len() - t.len()));
        }
        if t.len() == r.len() && !quoted {
            return None;
        }
        let end = t
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '-')))
            .unwrap_or(t.len());
        if end == 0 || t.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-') {
            return None;
        }
        let name = t[..end].to_ascii_lowercase();
        r = &t[end..];
        quoted = false;
        let mut value = "";
        if let Some(v) = r.trim_start().strip_prefix('=') {
            let v = v.trim_start();
            let q = v.chars().next().filter(|c| matches!(c, '"' | '\''));
            if let Some(q) = q {
                let e = v[1..].find(q)?;
                value = &v[1..=e];
                r = &v[e + 2..];
                quoted = true;
            } else {
                let e = v.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'));
                let e = e.filter(|&e| e > 0)?;
                value = &v[..e];
                r = &v[e..];
            }
        }
        if tag.attrs.len() < MAX_ATTRS && !tag.attrs.iter().any(|(n, _)| *n == name) {
            tag.attrs.push((name, unescape(value)));
        }
    }
}

/// The length of the tag name `s` starts with.
fn name_len(s: &str) -> Option<usize> {
    s.starts_with(|c: char| c.is_ascii_alphabetic()).then(|| {
        s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(s.len())
    })
}

/// Where the end tag of `name` is in `s`, and where what follows it starts.
pub(crate) fn end_of(s: &str, name: &str) -> Option<(usize, usize)> {
    let mut at = 0;
    loop {
        let p = at + s[at..].find("</")?;
        if let Some((Raw::Close(n), used)) = raw_at(&s[p..])
            && n == name
        {
            return Some((p, p + used));
        }
        at = p + 2;
    }
}

/// What ends an HTML block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Until {
    /// A line with this text in it.
    Text(&'static str),
    /// A line with the end tag of this element.
    End(&'static str),
    Blank,
}

impl Until {
    /// Whether `line` is the block's last.
    pub fn met(self, line: &str) -> bool {
        match self {
            Until::Text(t) => line.contains(t),
            Until::End(name) => end_of(line, name).is_some(),
            Until::Blank => line.trim().is_empty(),
        }
    }
}

/// Whether an HTML block starts with `line` (indented less than a code block), and what ends
/// it. `alone`: also a line that is one whole tag, which does not break into a paragraph.
pub(crate) fn block_start(line: &str, alone: bool) -> Option<Until> {
    let t = line.trim_start();
    let rest = t.strip_prefix('<')?;
    for (start, end) in [("!--", "-->"), ("?", "?>"), ("![CDATA[", "]]>")] {
        if rest.starts_with(start) {
            return Some(Until::Text(end));
        }
    }
    if let Some(r) = rest.strip_prefix('!') {
        return r
            .starts_with(|c: char| c.is_ascii_alphabetic())
            .then_some(Until::Text(">"));
    }
    let (r, end_tag) = match rest.strip_prefix('/') {
        Some(r) => (r, true),
        None => (rest, false),
    };
    let n = name_len(r)?;
    let name = r[..n].to_ascii_lowercase();
    let bounded = r[n..].is_empty()
        || r[n..].starts_with(|c: char| c.is_whitespace() || c == '>')
        || r[n..].starts_with("/>");
    if bounded
        && !end_tag
        && let Some(v) = VERBATIM.iter().find(|v| **v == name)
    {
        return Some(Until::End(v));
    }
    if bounded && BLOCK.contains(&name.as_str()) {
        return Some(Until::Blank);
    }
    if !alone || role(&name).is_none() {
        return None;
    }
    raw_at(t)
        .filter(|(_, used)| t[*used..].trim().is_empty())
        .map(|_| Until::Blank)
}

/// Standard base64, white space skipped; `None` on a bad character.
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(s: &str) -> (Tag, usize) {
        match raw_at(s) {
            Some((Raw::Open(t), n)) => (t, n),
            other => panic!("{s}: {other:?}"),
        }
    }

    #[test]
    fn tags_are_read() {
        let s = "<IMG src='a b.png'width=\"120\" height=40 alt=\"x &amp; >\"/> after";
        let (t, n) = open(s);
        assert_eq!(&s[n..], " after");
        assert!(t.empty);
        assert_eq!((t.name.as_str(), t.attr("src")), ("img", Some("a b.png")));
        assert_eq!(t.attr("alt"), Some("x & >"));
        assert_eq!(t.kept(), " width=\"120\" height=\"40\"");
        // Over several lines, and a value with `=` in it.
        let (t, _) = open("<a\n  href=https://e.org/?a=b\n  target=_blank>");
        assert_eq!(t.attr("href"), Some("https://e.org/?a=b"));
        assert_eq!(
            raw_at("</Div >x"),
            Some((Raw::Close("div".to_owned()), "</Div >".len()))
        );
        for (s, n) in [("<!-- a\nb -->x", 12), ("<!-->x", 5), ("<?php ?>", 8)] {
            assert_eq!(raw_at(s), Some((Raw::Nothing, n)), "{s}");
        }
        for s in [
            "<",
            "< b>",
            "<1>",
            "<b",
            "<a href=\"x>",
            "<!-- x",
            "<a b=>",
            "</b x>",
            "<x@y>",
        ] {
            assert_eq!(raw_at(s), None, "{s}");
        }
    }

    #[test]
    fn styles_stay_readable() {
        let of = |s: &str| style(s);
        assert_eq!(
            of("color: #C00; position:fixed; Text-Align:center"),
            "color:#c00;text-align:center;"
        );
        // White on a background that is not drawn.
        assert_eq!(of("background:#d00;color:white;font-weight:700"), {
            "font-weight:700;"
        });
        for c in ["#fff", "#FFFFFF", "white", "rgb(250, 250, 250)"] {
            assert_eq!(of(&format!("color:{c}")), "", "{c}");
        }
        assert_eq!(of("color:rgb(0,90,0)"), "color:rgb(0,90,0);");
    }

    #[test]
    fn blocks_start_and_end() {
        assert_eq!(block_start("<div align=x>", false), Some(Until::Blank));
        assert_eq!(block_start("  </details>", false), Some(Until::Blank));
        assert_eq!(block_start("<!-- a", false), Some(Until::Text("-->")));
        assert_eq!(block_start("<pre>", false), Some(Until::End("pre")));
        assert!(Until::End("pre").met("x</PRE> y"));
        assert_eq!(block_start("<img src=x>", false), None);
        assert_eq!(block_start("<img src=x>", true), Some(Until::Blank));
        for s in [
            "<img src=x> words",
            "<String>",
            "<b",
            "<https://e.org>",
            "a",
        ] {
            assert_eq!(block_start(s, true), None, "{s}");
        }
    }

    #[test]
    fn base64_reads() {
        assert_eq!(base64("aGVs\nbG8=").as_deref(), Some(&b"hello"[..]));
        assert_eq!(base64("a*"), None);
    }
}
