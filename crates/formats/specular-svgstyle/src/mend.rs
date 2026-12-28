//! A drawing that is not well-formed XML. What programs commonly get wrong and what can be
//! read all the same is set right: an `&` that starts nothing, a character XML does not
//! know by its name, a namespace nobody declared. Otherwise it is read as far as it goes,
//! as browsers do.

use roxmltree::{Document, ParsingOptions};

/// Names of characters HTML knows and XML does not.
const NAMED: [(&str, &str); 14] = [
    ("nbsp", "\u{a0}"),
    ("copy", "©"),
    ("reg", "®"),
    ("trade", "™"),
    ("deg", "°"),
    ("times", "×"),
    ("middot", "·"),
    ("bull", "•"),
    ("hellip", "…"),
    ("ndash", "–"),
    ("mdash", "—"),
    ("laquo", "«"),
    ("raquo", "»"),
    ("euro", "€"),
];

/// Namespaces by the prefixes everybody gives them.
const SPACES: [(&str, &str); 2] = [
    ("xlink", "http://www.w3.org/1999/xlink"),
    ("svg", "http://www.w3.org/2000/svg"),
];

/// A drawing set right.
pub struct Mended {
    pub text: String,
    /// The rest of the drawing could not be read.
    pub cut: bool,
}

/// `text` as XML that can be parsed; `None` when it is already, or when nothing of it is
/// left to draw.
pub fn mend(text: &str) -> Option<Mended> {
    fault(text)?;
    let mut text = named(text);
    let mut cut = false;
    // Every round leaves less of it to go wrong.
    for _ in 0..64 {
        let at = match fault(&text) {
            None => return drawn(&text).then_some(Mended { text, cut }),
            Some(Some(n)) => n,
            // Somewhere: at the end, most likely.
            Some(None) => text.len(),
        };
        if let Some(t) = declared(&text, at) {
            text = t;
            continue;
        }
        let shorter = closed(&text, at);
        if cut && shorter.len() >= text.len() {
            return None;
        }
        (text, cut) = (shorter, true);
    }
    None
}

/// Where the XML goes wrong, as a byte offset if it is known.
#[expect(
    clippy::option_option,
    reason = "no fault, a fault somewhere, a fault here"
)]
fn fault(text: &str) -> Option<Option<usize>> {
    let opt = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let e = Document::parse_with_options(text, opt).err()?;
    let p = e.pos();
    let (row, col) = (p.row.max(1) as usize, p.col.max(1) as usize);
    if (row, col) == (1, 1) {
        return Some(None);
    }
    let line: usize = text.split_inclusive('\n').take(row - 1).map(str::len).sum();
    let rest = &text[line.min(text.len())..];
    let chars: usize = rest.chars().take(col - 1).map(char::len_utf8).sum();
    Some(Some((line + chars).min(text.len())))
}

fn drawn(text: &str) -> bool {
    let opt = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, opt).is_ok_and(|d| {
        let root = d.root_element();
        root.tag_name().name() == "svg" && root.children().any(|c| c.is_element())
    })
}

/// Every `&` starts something XML knows.
fn named(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        // Script and style in CDATA say `&` for themselves.
        let open = rest[..i].rfind("<![CDATA[");
        if let Some(end) = open.and_then(|o| rest[o..].find("]]>").map(|e| o + e))
            && end > i
        {
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let name = rest.split_once(';').map_or("", |(n, _)| n);
        if let Some((_, c)) = NAMED.iter().find(|(n, _)| *n == name) {
            out.push_str(c);
            rest = &rest[name.len() + 1..];
        } else if is_reference(name) || text.contains(&format!("<!ENTITY {name} ")) {
            out.push('&');
        } else {
            out.push_str("&amp;");
        }
    }
    out + rest
}

/// Whether `&name;` is one XML knows.
fn is_reference(name: &str) -> bool {
    let number = |s: &str, radix| {
        !s.is_empty() && u32::from_str_radix(s, radix).is_ok_and(|n| char::from_u32(n).is_some())
    };
    match name.strip_prefix('#') {
        Some(n) => match n.strip_prefix('x') {
            Some(n) => number(n, 16),
            None => number(n, 10),
        },
        None => matches!(name, "amp" | "lt" | "gt" | "quot" | "apos"),
    }
}

/// With the namespace declared whose prefix stands at `at`.
fn declared(text: &str, at: usize) -> Option<String> {
    let start = text[..at].rfind(|c: char| c.is_whitespace() || c == '<' || c == '/');
    let word = &text[start.map_or(0, |i| i + 1)..];
    let (prefix, _) = word.split_once(':')?;
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    if prefix.is_empty() || prefix == "xmlns" || !prefix.chars().all(plain) {
        return None;
    }
    let mark = format!("xmlns:{prefix}=");
    let root = text.find("<svg").or_else(|| text.find(":svg"))? + 4;
    if text[..at].contains(&mark) || root > text.len() {
        return None;
    }
    let known = SPACES.iter().find(|(p, _)| *p == prefix);
    let uri = known.map_or_else(|| format!("urn:undeclared:{prefix}"), |(_, u)| (*u).into());
    Some(format!(
        "{} {mark}\"{uri}\"{}",
        &text[..root],
        &text[root..]
    ))
}

/// `text` up to `end`, without the tag that is there, and all that is open closed.
fn closed(text: &str, end: usize) -> String {
    let mut open: Vec<&str> = Vec::new();
    let mut good = 0;
    while let Some(i) = text[good..end.max(good)].find('<') {
        let at = good + i;
        let rest = &text[at..];
        let after = |mark: &str| rest.find(mark).map(|n| n + mark.len());
        let len = if rest.starts_with("<!--") {
            after("-->")
        } else if rest.starts_with("<![CDATA[") {
            after("]]>")
        } else if rest.starts_with("<?") {
            after("?>")
        } else if rest.starts_with("<!") {
            match (after(">"), rest.find('[')) {
                (Some(n), Some(b)) if b < n => after("]>"),
                (n, _) => n,
            }
        } else {
            tag(rest)
        };
        // One that starts before the fault and ends after it holds it.
        let Some(len) = len.filter(|n| at + n <= end || rest.starts_with("<!--")) else {
            return finish(&text[..at], &open);
        };
        let whole = &rest[..len];
        if let Some(name) = whole.strip_prefix("</") {
            if open.last() != Some(&name[..name.len() - 1].trim_end()) {
                return finish(&text[..at], &open);
            }
            open.pop();
            if open.is_empty() {
                return text[..at + len].to_owned();
            }
        } else if !whole.starts_with("<!") && !whole.starts_with("<?") && !whole.ends_with("/>") {
            let name = whole[1..].split(|c: char| c.is_whitespace() || c == '>');
            open.extend(name.take(1));
        }
        good = at + len;
    }
    let inside = open
        .last()
        .is_some_and(|n| matches!(*n, "text" | "tspan" | "textPath"));
    let last = if inside { end.max(good) } else { good };
    finish(&text[..last], &open)
}

/// The length of the tag at the start of `s`; a `>` in quotes does not end it.
fn tag(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, b) in s.bytes().enumerate().skip(1) {
        match (quote, b) {
            (None, b'>') => return Some(i + 1),
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'<') => return None,
            (Some(q), b) if q == b => quote = None,
            _ => {}
        }
    }
    None
}

fn finish(text: &str, open: &[&str]) -> String {
    let mut out = text.to_owned();
    for name in open.iter().rev() {
        out.push_str("</");
        out.push_str(name);
        out.push('>');
    }
    out
}
