//! HTML inside an SVG (`foreignObject`: Mermaid labels, D2 and Excalidraw text), which the
//! SVG renderer leaves out. Its text is rewritten as SVG `<text>` in the same box, keeping
//! the classes and the text styles, so the drawing's own stylesheet still colours it. The
//! rest of the HTML (borders, tables, pictures) is not drawn.

use std::fmt::Write;

use resvg::usvg::roxmltree::{Document, Node, ParsingOptions};

/// What was found in a drawing's `foreignObject` elements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// Elements whose text is shown.
    pub text: usize,
    /// Elements holding pictures or other things that are not shown.
    pub lost: usize,
}

/// Most characters rewritten for one element.
const MAX_TEXT: usize = 20_000;
/// Line spacing, in em.
const LINE: f64 = 1.5;
/// The font size assumed for breaking lines when no element says its own.
const FONT_SIZE: f64 = 16.0;

/// `xml` with the text of its HTML as SVG text; `None` when it has no HTML.
pub(crate) fn rewrite(xml: &str) -> Option<(String, Found)> {
    memchr::memmem::find(xml.as_bytes(), b"foreignObject")?;
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(xml, options).ok()?;
    let mut out = String::with_capacity(xml.len());
    let mut from = 0;
    let mut found = Found::default();
    for n in doc.descendants().filter(|n| is(n, "foreignObject")) {
        // A `switch` with something else to show instead: the renderer picks that.
        let choice = n.parent_element().filter(|p| is(p, "switch"));
        if choice.is_some_and(|p| p.children().any(|c| c.is_element() && c != n)) {
            continue;
        }
        let range = n.range();
        if range.start < from {
            continue; // Inside another one.
        }
        let made = text_of(&n, xml, &mut found);
        out.push_str(&xml[from..range.start]);
        out.push_str(&made);
        from = range.end;
    }
    if from == 0 {
        return None;
    }
    out.push_str(&xml[from..]);
    Some((out, found))
}

fn is(n: &Node<'_, '_>, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name
}

fn length(v: &str) -> Option<f64> {
    let v = v.trim();
    v.strip_suffix("px")
        .unwrap_or(v)
        .trim()
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// A property of an element's own `style`.
fn property<'a>(n: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    let all = n.attribute("style")?.split(';');
    all.filter_map(|d| d.split_once(':'))
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().trim_end_matches("!important").trim())
        .next_back()
}

/// The attributes of an HTML element that matter to its text, as SVG ones.
fn attributes(n: &Node<'_, '_>) -> String {
    const KEPT: [&str; 10] = [
        "color",
        "display",
        "font-family",
        "font-size",
        "font-style",
        "font-weight",
        "letter-spacing",
        "opacity",
        "text-decoration",
        "visibility",
    ];
    let mut style = String::new();
    match n.tag_name().name() {
        "b" | "strong" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            style.push_str("font-weight:bold;");
        }
        "i" | "em" | "cite" | "var" => style.push_str("font-style:italic;"),
        "u" | "ins" => style.push_str("text-decoration:underline;"),
        "s" | "del" | "strike" => style.push_str("text-decoration:line-through;"),
        "code" | "pre" | "kbd" | "samp" | "tt" => style.push_str("font-family:monospace;"),
        _ => {}
    }
    if let Some(c) = n.attribute("color") {
        let _ = write!(style, "color:{c};");
    }
    for name in KEPT {
        if let Some(v) = property(n, name)
            && (name != "display" || v == "none")
        {
            let _ = write!(style, "{name}:{v};");
        }
    }
    let mut out = String::new();
    for (name, value) in [
        ("id", n.attribute("id")),
        ("class", n.attribute("class")),
        ("style", Some(&*style).filter(|s| !s.is_empty())),
    ] {
        if let Some(v) = value {
            let _ = write!(out, " {name}=\"");
            escape(v, &mut out);
            out.push('"');
        }
    }
    out
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "blockquote"
            | "body"
            | "center"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "html"
            | "li"
            | "main"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "tr"
            | "ul"
    )
}

/// Text in one style: the tags around it, outermost first (indexes into `Lines::tags`).
struct Run {
    tags: Vec<usize>,
    text: String,
}

/// The element's text, line by line.
struct Lines {
    tags: Vec<String>,
    lines: Vec<Vec<Run>>,
    chars: usize,
    lost: bool,
}

impl Lines {
    fn text(&mut self, tags: &[usize], text: &str, kept: bool) {
        for (i, part) in text.split('\n').enumerate() {
            if kept && i > 0 {
                self.lines.push(Vec::new());
            }
            for c in part
                .chars()
                .chain((!kept).then_some('\n'))
                .filter(|c| *c != '\r')
            {
                self.push(tags, c, kept);
            }
        }
    }

    fn push(&mut self, tags: &[usize], c: char, kept: bool) {
        if self.chars >= MAX_TEXT {
            self.lost = true;
            return;
        }
        let Some(line) = self.lines.last_mut() else {
            return;
        };
        let space = matches!(c, ' ' | '\t' | '\n');
        // White space collapses, and none starts a line.
        if space && !kept && line.last().is_none_or(|r| r.text.ends_with(' ')) {
            return;
        }
        self.chars += 1;
        let c = if space { ' ' } else { c };
        match line.last_mut() {
            Some(r) if r.tags == tags => r.text.push(c),
            _ => line.push(Run {
                tags: tags.to_vec(),
                text: c.into(),
            }),
        }
    }

    fn line(&mut self) {
        if self.lines.last().is_some_and(|l| !l.is_empty()) {
            self.lines.push(Vec::new());
        }
    }

    fn walk(&mut self, n: &Node<'_, '_>, tags: &mut Vec<usize>, kept: bool) {
        for k in n.children() {
            if k.is_text() {
                self.text(tags, k.text().unwrap_or(""), kept);
                continue;
            }
            if !k.is_element() {
                continue;
            }
            let name = k.tag_name().name();
            match name {
                "style" | "script" | "head" | "title" | "template" => continue,
                "br" => {
                    self.lines.push(Vec::new());
                    continue;
                }
                "img" | "svg" | "canvas" | "video" | "audio" | "iframe" | "object" | "embed"
                | "math" | "input" | "select" | "textarea" => {
                    self.lost = true;
                    continue;
                }
                _ => {}
            }
            let block = is_block(name);
            if block {
                self.line();
            }
            let own = attributes(&k);
            let tagged = !own.is_empty();
            if tagged {
                tags.push(self.tags.len());
                self.tags.push(own);
            }
            if name == "li" {
                self.text(tags, "• ", false);
            }
            let space = property(&k, "white-space");
            let kept = match space {
                Some(v) => v.starts_with("pre") || v == "break-spaces",
                None => kept || name == "pre",
            };
            self.walk(&k, tags, kept && has_shape(&k));
            if matches!(name, "td" | "th") {
                self.text(tags, "  ", false);
            }
            if tagged {
                tags.pop();
            }
            if block {
                self.line();
            }
        }
    }
}

/// Whether line breaks in preserved white space are the author's, not the indentation of
/// markup: they are inside text, not only between tags.
fn has_shape(n: &Node<'_, '_>) -> bool {
    n.children()
        .filter(Node::is_text)
        .any(|t| t.text().is_some_and(|t| !t.trim().is_empty()))
        || n.children().any(|k| k.is_element() && has_shape(&k))
}

/// How wide a character is, in em, about.
fn advance(c: char) -> f64 {
    match c {
        ' ' | 'i' | 'j' | 'l' | 'I' | 't' | 'f' | 'r' | '.' | ',' | '\'' | '|' | '!' | ':'
        | ';' | '(' | ')' => 0.3,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.85,
        c if (c as u32) < 0x2E80 => {
            if c.is_uppercase() {
                0.65
            } else {
                0.52
            }
        }
        _ => 1.0,
    }
}

fn is_east(c: char) -> bool {
    c as u32 >= 0x2E80
}

/// Breaks a line where it gets wider than `most` em.
fn broken(line: Vec<Run>, most: f64) -> Vec<Vec<Run>> {
    let chars: Vec<char> = line.iter().flat_map(|r| r.text.chars()).collect();
    let mut cuts = Vec::new();
    let (mut start, mut last, mut wide) = (0, None, 0.0);
    for (i, &c) in chars.iter().enumerate() {
        if i > start && (chars[i - 1] == ' ' || is_east(chars[i - 1]) || is_east(c)) && c != ' ' {
            last = Some(i);
        }
        wide += advance(c);
        if wide > most
            && c != ' '
            && let Some(at) = last.filter(|at| *at > start)
        {
            cuts.push(at);
            start = at;
            last = None;
            wide = chars[at..=i].iter().map(|c| advance(*c)).sum();
        }
    }
    let mut out = vec![Vec::new()];
    let mut n = 0;
    let mut cuts = cuts.into_iter().peekable();
    for r in line {
        let mut own = Run {
            tags: r.tags.clone(),
            text: String::new(),
        };
        for c in r.text.chars() {
            if cuts.next_if_eq(&n).is_some() {
                let done = std::mem::replace(
                    &mut own,
                    Run {
                        tags: r.tags.clone(),
                        text: String::new(),
                    },
                );
                if let Some(l) = out.last_mut() {
                    l.push(done);
                }
                out.push(Vec::new());
            }
            own.text.push(c);
            n += 1;
        }
        if let Some(l) = out.last_mut() {
            l.push(own);
        }
    }
    out
}

/// The SVG text that stands for the `foreignObject` `n`.
fn text_of(n: &Node<'_, '_>, xml: &str, found: &mut Found) -> String {
    let mut all = Lines {
        tags: Vec::new(),
        lines: vec![Vec::new()],
        chars: 0,
        lost: false,
    };
    all.walk(n, &mut Vec::new(), false);
    for l in &mut all.lines {
        while let Some(r) = l.last_mut() {
            r.text.truncate(r.text.trim_end().len());
            if !r.text.is_empty() {
                break;
            }
            l.pop();
        }
    }
    let first = all.lines.iter().position(|l| !l.is_empty());
    let last = all.lines.iter().rposition(|l| !l.is_empty());
    found.lost += usize::from(all.lost);
    let (Some(first), Some(last)) = (first, last) else {
        return String::new();
    };
    found.text += 1;

    let get = |k: &str| n.attribute(k).and_then(length).unwrap_or(0.0);
    let (x, y, w, h) = (get("x"), get("y"), get("width"), get("height"));
    // Said by the element nearest the text.
    let inner: Vec<Node<'_, '_>> = n
        .descendants()
        .filter(|k| k.is_element())
        .take_while(|k| k.id() == n.id() || k.descendants().any(|t| t.is_text()))
        .collect();
    let said = |name: &str| inner.iter().rev().find_map(|k| property(k, name));
    let above = |name: &str| said(name).or_else(|| n.ancestors().find_map(|k| property(&k, name)));
    let size = above("font-size")
        .and_then(length)
        .filter(|s| *s > 0.0)
        .unwrap_or(FONT_SIZE);
    let one_line = said("white-space").is_some_and(|v| v.contains("nowrap"));
    let mut lines: Vec<Vec<Run>> = Vec::new();
    for l in all.lines.drain(first..=last) {
        if one_line || w <= 0.0 {
            lines.push(l);
        } else {
            // The widths are guesses: lines a little too long stay whole.
            lines.extend(broken(l, w * 1.12 / size));
        }
    }

    let widest = lines
        .iter()
        .map(|l| {
            let c = l.iter().flat_map(|r| r.text.chars());
            c.map(advance).sum::<f64>() * size
        })
        .fold(0.0, f64::max);
    let align = said("text-align")
        .or_else(|| said("justify-content"))
        .or_else(|| {
            let center = |k: &Node<'_, '_>| {
                is(k, "center") || k.attribute("align").is_some_and(|a| a == "center")
            };
            inner.iter().any(center).then_some("center")
        });
    let (anchor, at) = match align {
        Some("center") => ("middle", x + w / 2.0),
        Some("right" | "end" | "flex-end") => ("end", x + w),
        // A box made to fit its text: centred, whatever the font turns out to be.
        None if widest > w * 0.7 => ("middle", x + w / 2.0),
        _ => ("start", x),
    };
    let tall = lines.len() as f64 * LINE * size;
    let middle = said("align-items").is_some_and(|v| v == "center")
        || said("vertical-align").is_some_and(|v| v == "middle")
        || tall > h * 0.7;

    // The element's own prefix (`svg:`), if it has one.
    let tag = &xml[n.range().start + 1..];
    let prefix = tag
        .find("foreignObject")
        .map_or("", |i| &tag[..i])
        .trim_start();
    let mut out = format!("<{prefix}g");
    for a in n.attributes() {
        let name = a.name();
        if a.namespace().is_none()
            && !matches!(name, "x" | "y" | "width" | "height" | "overflow")
            && !name.contains(':')
        {
            let _ = write!(out, " {name}=\"");
            escape(a.value(), &mut out);
            out.push('"');
        }
    }
    // Spaced for the size the HTML gives its text; the drawing's own size otherwise.
    let own = said("font-size").and_then(length).filter(|s| *s > 0.0);
    let own = own.map_or_else(String::new, |s| format!(" font-size=\"{s}\""));
    let base = if middle { y + h / 2.0 } else { y };
    let _ = write!(
        out,
        "><{prefix}text x=\"{at}\" y=\"{base}\" text-anchor=\"{anchor}\" fill=\"currentColor\" stroke=\"none\"{own} xml:space=\"preserve\">"
    );
    let shift = if middle {
        0.35 - (lines.len() as f64 - 1.0) / 2.0 * LINE
    } else {
        1.1
    };
    for (i, l) in lines.iter().enumerate() {
        if l.is_empty() {
            continue;
        }
        let dy = shift + i as f64 * LINE;
        // `em` of the text element: every line is placed from the first one.
        let _ = write!(
            out,
            "<{prefix}tspan x=\"{at}\" y=\"{base}\" dy=\"{dy:.3}em\">"
        );
        for r in l {
            for t in &r.tags {
                let _ = write!(out, "<{prefix}tspan{} fill=\"currentColor\">", all.tags[*t]);
            }
            escape(&r.text, &mut out);
            for _ in &r.tags {
                let _ = write!(out, "</{prefix}tspan>");
            }
        }
        let _ = write!(out, "</{prefix}tspan>");
    }
    let _ = write!(out, "</{prefix}text></{prefix}g>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(body: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">{body}</svg>"#)
    }

    fn words(svg: &str) -> Vec<String> {
        let doc = Document::parse(svg).unwrap();
        let lines = doc
            .descendants()
            .filter(|n| is(n, "tspan") && n.attribute("dy").is_some());
        lines
            .map(|n| {
                let t = n.descendants().filter(Node::is_text);
                t.filter_map(|t| t.text()).collect()
            })
            .collect()
    }

    #[test]
    fn html_becomes_lines_of_text() {
        let (out, found) = rewrite(&svg(
            r#"<foreignObject x="10" y="20" width="100" height="50" transform="scale(2)"><div xmlns="http://www.w3.org/1999/xhtml" class="nodeLabel" style="color:red;display:flex">
              <p>a &lt; <b>b</b></p>
              <p>two<br/>three</p></div></foreignObject><rect/>"#,
        ))
        .unwrap();
        assert_eq!(found, Found { text: 1, lost: 0 });
        assert_eq!(words(&out), ["a < b", "two", "three"]);
        assert!(out.contains(r#"transform="scale(2)""#) && out.ends_with("<rect/></svg>"));
        assert!(
            out.contains(r#"class="nodeLabel" style="color:red;""#),
            "{out}"
        );
        assert!(out.contains("font-weight:bold;"));
    }

    #[test]
    fn long_text_breaks_at_the_box() {
        let (out, _) = rewrite(&svg(
            r#"<foreignObject width="80" height="90"><p style="font-size:10px">one two three four five six seven</p></foreignObject>"#,
        ))
        .unwrap();
        let lines = words(&out);
        assert!((2..=3).contains(&lines.len()), "{lines:?}");
        assert_eq!(lines.concat(), "one two three four five six seven");
        let (out, _) = rewrite(&svg(
            r#"<foreignObject width="8" height="9"><p style="white-space:nowrap">one two three</p></foreignObject>"#,
        ))
        .unwrap();
        assert_eq!(words(&out), ["one two three"]);
    }

    #[test]
    fn a_drawing_with_its_own_replacement_is_left_alone() {
        let own = svg(
            r#"<switch><foreignObject width="8" height="9"><p>x</p></foreignObject><text>x</text></switch>"#,
        );
        assert_eq!(rewrite(&own), None);
        assert_eq!(rewrite(&svg("<text>x</text>")), None);
    }

    #[test]
    fn pictures_are_reported() {
        let (out, found) = rewrite(&svg(
            r#"<foreignObject width="8" height="9"><img src="a.png"/></foreignObject>"#,
        ))
        .unwrap();
        assert_eq!(found, Found { text: 0, lost: 1 });
        assert!(!out.contains("img"));
    }
}
