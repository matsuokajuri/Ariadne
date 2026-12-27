//! HTML labels: the runs and paragraphs of the small HTML editors write.

use specular_drawpage::{HAlign, Paragraph, Rgba, Run};

use crate::{colour, entities};

/// How text looks at one point of a label.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Look {
    pub family: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub colour: Rgba,
    pub rise: f64,
}

impl Look {
    pub(crate) fn run(&self, text: &str) -> Run {
        let mut r = Run::new(text, self.family.clone(), self.size.clamp(1.0, 2000.0));
        r.bold = self.bold;
        r.italic = self.italic;
        r.underline = self.underline;
        r.strike = self.strike;
        r.color = self.colour;
        r.rise = self.rise;
        r
    }
}

/// Lines as tall as browsers make them: 1.2 em of the largest text in the line.
pub(crate) fn paragraph(runs: Vec<Run>, align: HAlign, size: f64) -> Paragraph {
    let most = runs.iter().map(|r| r.size).fold(0.0, f64::max);
    let most = if runs.is_empty() { size } else { most };
    let runs = if runs.is_empty() {
        vec![Run::new("", "Helvetica", size.max(1.0))]
    } else {
        runs
    };
    Paragraph {
        runs,
        align,
        line_height: Some(most * 1.2),
        ..Paragraph::default()
    }
}

/// An element being read.
struct Open {
    name: String,
    look: Look,
    align: HAlign,
}

struct Reader {
    out: Vec<Paragraph>,
    runs: Vec<Run>,
    look: Look,
    align: HAlign,
    open: Vec<Open>,
    /// Lists around: the next number, or `None` for bullets.
    lists: Vec<Option<u32>>,
    /// The mark of the item whose first line has not been written.
    mark: Option<String>,
    /// Inside `<style>`, `<script>` or `<title>`.
    mute: usize,
    /// White space is kept (`<pre>`).
    keep: usize,
}

impl Reader {
    fn end_line(&mut self, always: bool) {
        // Spaces at a line's end take no room.
        if self.keep == 0
            && let Some(r) = self.runs.last_mut()
        {
            r.text.truncate(r.text.trim_end_matches(' ').len());
        }
        self.runs.retain(|r| !r.text.is_empty());
        if self.runs.is_empty() && !always {
            return;
        }
        let runs = std::mem::take(&mut self.runs);
        let mut p = paragraph(runs, self.align, self.look.size);
        p.indent_left = 24.0 * self.lists.len() as f64;
        if let Some(m) = self.mark.take() {
            p.bullet = Some(m);
            p.indent_first = -14.0;
        }
        self.out.push(p);
    }

    fn text(&mut self, raw: &str) {
        if self.mute > 0 || raw.is_empty() {
            return;
        }
        let text = entities(raw);
        let mut kept = String::with_capacity(text.len());
        let blank = |s: &str| s.is_empty() || s.ends_with(' ');
        for c in text.chars() {
            if self.keep == 0 && matches!(c, ' ' | '\t' | '\r' | '\n') {
                let start = if kept.is_empty() {
                    self.runs.last().is_none_or(|r| blank(&r.text))
                } else {
                    blank(&kept)
                };
                if !start {
                    kept.push(' ');
                }
            } else if c == '\n' {
                self.push(&kept);
                kept.clear();
                self.end_line(true);
            } else {
                kept.push(c);
            }
        }
        self.push(&kept);
    }

    fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let r = self.look.run(text);
        match self.runs.last_mut() {
            Some(l)
                if Run {
                    text: String::new(),
                    ..l.clone()
                } == Run {
                    text: String::new(),
                    ..r.clone()
                } =>
            {
                l.text.push_str(text);
            }
            _ => self.runs.push(r),
        }
    }

    fn start(&mut self, name: &str, attrs: &[(String, String)]) {
        let get = |k: &str| attrs.iter().find(|a| a.0 == k).map(|a| a.1.as_str());
        if block(name) {
            self.end_line(false);
        }
        self.open.push(Open {
            name: name.to_owned(),
            look: self.look.clone(),
            align: self.align,
        });
        let base = self.look.size;
        match name {
            "b" | "strong" | "th" => self.look.bold = true,
            "i" | "em" | "cite" | "var" => self.look.italic = true,
            "u" | "ins" => self.look.underline = true,
            "s" | "strike" | "del" => self.look.strike = true,
            "sup" => {
                self.look.size = base * 0.83;
                self.look.rise += base * 0.35;
            }
            "sub" => {
                self.look.size = base * 0.83;
                self.look.rise -= base * 0.2;
            }
            "small" => self.look.size = base * 0.83,
            "big" => self.look.size = base * 1.2,
            "code" | "pre" | "tt" | "kbd" => {
                self.look.family = "Courier New".into();
                self.keep += usize::from(name == "pre");
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let k = [2.0, 1.5, 1.17, 1.0, 0.83, 0.67];
                self.look.size = base * k[usize::from(name.as_bytes()[1] - b'1')];
                self.look.bold = true;
            }
            "center" => self.align = HAlign::Centre,
            "ul" => self.lists.push(None),
            "ol" => self.lists.push(Some(
                get("start")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(1),
            )),
            "li" => {
                self.mark = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n = n.saturating_add(1);
                        format!("{}.", *n - 1)
                    }
                    _ => "\u{2022}".into(),
                });
            }
            "td" if !self.runs.is_empty() => self.text("&nbsp;&nbsp;"),
            "style" | "script" | "title" | "head" => self.mute += 1,
            "font" => {
                if let Some(c) = get("color").and_then(colour) {
                    self.look.colour = c;
                }
                if let Some(f) = get("face") {
                    self.look.family = first_family(f);
                }
                if let Some(n) = get("size").and_then(|s| s.trim().parse::<usize>().ok()) {
                    const PX: [f64; 7] = [10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0];
                    self.look.size = PX[n.clamp(1, 7) - 1];
                }
            }
            _ => {}
        }
        if let Some(a) = get("align") {
            self.align = side(a).unwrap_or(self.align);
        }
        if let Some(css) = get("style") {
            self.style(css, base);
        }
    }

    /// Inline CSS; `base` is the size around the element.
    fn style(&mut self, css: &str, base: f64) {
        for (k, v) in declarations(css) {
            let v = v.trim().trim_end_matches("!important").trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "color" => {
                    if let Some(c) = colour(v) {
                        self.look.colour = c;
                    }
                }
                "font-size" => {
                    if let Some(s) = size(v, base) {
                        self.look.size = s;
                    }
                }
                "font-family" => self.look.family = first_family(v),
                "font-weight" => {
                    self.look.bold = match v {
                        "bold" | "bolder" => true,
                        v => v.parse::<u32>().is_ok_and(|n| n >= 600),
                    };
                }
                "font-style" => self.look.italic = matches!(v, "italic" | "oblique"),
                "text-decoration" | "text-decoration-line" => {
                    self.look.underline |= v.contains("underline");
                    self.look.strike |= v.contains("line-through");
                }
                "text-align" => self.align = side(v).unwrap_or(self.align),
                "vertical-align" => match v {
                    "super" => self.look.rise += base * 0.35,
                    "sub" => self.look.rise -= base * 0.2,
                    _ => {}
                },
                "white-space" if v.starts_with("pre") => {}
                _ => {}
            }
        }
    }

    fn close(&mut self, name: &str) {
        // Ends the nearest element of this name, with everything left open in it.
        let Some(at) = self.open.iter().rposition(|o| o.name == name) else {
            return;
        };
        if self.open[at..].iter().any(|o| block(&o.name)) {
            self.end_line(false);
        }
        for o in self.open.drain(at..).rev().collect::<Vec<_>>() {
            match o.name.as_str() {
                "ul" | "ol" => {
                    self.lists.pop();
                }
                "li" => self.mark = None,
                "pre" => self.keep -= 1,
                "style" | "script" | "title" | "head" => self.mute -= 1,
                _ => {}
            }
            self.look = o.look;
            self.align = o.align;
        }
    }
}

fn block(name: &str) -> bool {
    matches!(
        name,
        "div"
            | "p"
            | "li"
            | "ul"
            | "ol"
            | "table"
            | "tr"
            | "pre"
            | "blockquote"
            | "center"
            | "section"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    )
}

fn side(v: &str) -> Option<HAlign> {
    Some(match v.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => HAlign::Left,
        "center" | "middle" => HAlign::Centre,
        "right" | "end" => HAlign::Right,
        "justify" => HAlign::Justify,
        _ => return None,
    })
}

/// `"Courier New", monospace` → `Courier New`.
fn first_family(v: &str) -> String {
    let f = v.split(',').next().unwrap_or("");
    f.trim().trim_matches(['"', '\'']).to_owned()
}

/// A CSS font size in pixels.
fn size(v: &str, base: f64) -> Option<f64> {
    let v = v.trim();
    let n = v
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(v.len());
    let (num, unit) = v.split_at(n);
    let Ok(num) = num.parse::<f64>() else {
        return Some(match v {
            "xx-small" => 9.0,
            "x-small" => 10.0,
            "small" => 13.0,
            "medium" => 16.0,
            "large" => 18.0,
            "x-large" => 24.0,
            "xx-large" => 32.0,
            "smaller" => base / 1.2,
            "larger" => base * 1.2,
            _ => return None,
        });
    };
    let k = match unit.trim() {
        "px" | "" => 1.0,
        "pt" => 4.0 / 3.0,
        "em" | "rem" => base,
        "%" => base / 100.0,
        _ => return None,
    };
    Some(num * k).filter(|s| s.is_finite() && *s >= 0.0)
}

/// The declarations of an inline style; a `;` inside brackets or quotes does not end one.
fn declarations(css: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut depth = 0i32;
    let mut quote = None;
    for (i, c) in css.char_indices().chain([(css.len(), ';')]) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) if i < css.len() => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (_, ';') if depth <= 0 || i == css.len() => {
                if let Some(d) = css[from..i].split_once(':') {
                    out.push(d);
                }
                from = (i + 1).min(css.len());
                depth = 0;
            }
            _ => {}
        }
    }
    out
}

/// A tag's name and attributes, from what is between `<` and `>`.
fn tag(s: &str) -> (String, Vec<(String, String)>) {
    let s = s.trim_end_matches('/');
    let end = s.find(|c: char| c.is_whitespace()).unwrap_or(s.len());
    let name = s[..end].trim_matches('/').to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut rest = s[end..].trim_start();
    while !rest.is_empty() && attrs.len() < 64 {
        let stop = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let key = rest[..stop].to_ascii_lowercase();
        rest = rest[stop..].trim_start();
        let mut value = "";
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            match r.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let body = &r[1..];
                    let end = body.find(q).unwrap_or(body.len());
                    value = &body[..end];
                    rest = body.get(end + 1..).unwrap_or("");
                }
                _ => {
                    let end = r.find(char::is_whitespace).unwrap_or(r.len());
                    value = &r[..end];
                    rest = &r[end..];
                }
            }
            rest = rest.trim_start();
        } else if key.is_empty() {
            break;
        }
        attrs.push((key, entities(value)));
    }
    (name, attrs)
}

/// The paragraphs of an HTML label.
pub(crate) fn html(s: &str, look: &Look, align: HAlign) -> Vec<Paragraph> {
    let mut r = Reader {
        out: Vec::new(),
        runs: Vec::new(),
        look: look.clone(),
        align,
        open: Vec::new(),
        lists: Vec::new(),
        mark: None,
        mute: 0,
        keep: 0,
    };
    let mut rest = s;
    while !rest.is_empty() && r.out.len() < 100_000 {
        let Some(i) = rest.find('<') else {
            r.text(rest);
            break;
        };
        // A `<` that opens nothing is a character.
        let real = rest[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || "/!".contains(c));
        if !real {
            r.text(&rest[..=i]);
            rest = &rest[i + 1..];
            continue;
        }
        r.text(&rest[..i]);
        let body = &rest[i + 1..];
        if let Some(c) = body.strip_prefix("!--") {
            rest = c.find("-->").map_or("", |e| &c[e + 3..]);
            continue;
        }
        let mut quote = None;
        let end = body.char_indices().find(|(_, c)| {
            match quote {
                Some(q) if *c == q => quote = None,
                Some(_) => {}
                None if matches!(c, '"' | '\'') => quote = Some(*c),
                None => return *c == '>',
            }
            false
        });
        let Some((end, _)) = end else { break };
        let (name, attrs) = tag(&body[..end]);
        rest = &body[end + 1..];
        if body.starts_with('/') {
            r.close(&name);
        } else if name == "br" {
            r.end_line(true);
        } else if name == "hr" {
            r.end_line(false);
            r.push(&"\u{2500}".repeat(10));
            r.end_line(false);
        } else if r.open.len() < 256 && !matches!(name.as_str(), "img" | "input" | "meta" | "link")
        {
            r.start(&name, &attrs);
        }
    }
    r.end_line(false);
    // A line break at the very end makes no line of its own.
    r.out
}

/// The paragraphs of a plain label: one a line.
pub(crate) fn plain(s: &str, look: &Look, align: HAlign) -> Vec<Paragraph> {
    s.split('\n')
        .map(|l| {
            let l = l.trim_end_matches('\r');
            let runs = if l.is_empty() {
                Vec::new()
            } else {
                vec![look.run(l)]
            };
            paragraph(runs, align, look.size)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        Look {
            family: "Helvetica".into(),
            size: 12.0,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            colour: [0, 0, 0, 255],
            rise: 0.0,
        }
    }

    fn text(p: &[Paragraph]) -> Vec<String> {
        p.iter()
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn runs_keep_their_looks() {
        let p = html(
            "<b>粗</b><br><font color=\"#FF0000\" style=\"font-size: 18px;\">红</font><i>斜</i>&nbsp;x&lt;y<sup>2</sup>",
            &look(),
            HAlign::Centre,
        );
        assert_eq!(text(&p), ["粗", "红斜\u{a0}x<y2"]);
        assert!(p[0].runs[0].bold && p[0].align == HAlign::Centre);
        let r = &p[1].runs;
        assert_eq!((r[0].color, r[0].size), ([255, 0, 0, 255], 18.0));
        assert!(r[1].italic && !r[2].italic && r[3].rise > 0.0);
        assert_eq!(p[1].line_height, Some(18.0 * 1.2));
    }

    #[test]
    fn blocks_and_breaks() {
        let t = |s: &str| text(&html(s, &look(), HAlign::Left));
        assert_eq!(t("<div>a</div><div><br></div><div>b</div>"), ["a", "", "b"]);
        assert_eq!(t("a<div>b<br></div>c"), ["a", "b", "c"]);
        assert_eq!(t("a \n b   c "), ["a b c"]);
        assert_eq!(t("x < 3 <style>p{}</style>y"), ["x < 3 y"]);
        let p = html(
            "<ol><li>一</li><li>二</li></ol><ul><li>三</li></ul>",
            &look(),
            HAlign::Left,
        );
        let marks: Vec<_> = p.iter().map(|p| p.bullet.clone().unwrap()).collect();
        assert_eq!(marks, ["1.", "2.", "\u{2022}"]);
    }

    #[test]
    fn inline_css() {
        let p = html(
            "<span style=\"color: light-dark(rgb(1, 2, 3), #fff); font-weight:700;font-family:&quot;Courier New&quot;, monospace\">a</span>",
            &look(),
            HAlign::Left,
        );
        let r = &p[0].runs[0];
        assert_eq!(r.color, [1, 2, 3, 255]);
        assert!(r.bold && r.family == "Courier New");
        // Broken markup still shows its text.
        assert_eq!(text(&html("</b>a<b>b", &look(), HAlign::Left)), ["ab"]);
        assert_eq!(text(&html("a<b", &look(), HAlign::Left)), ["a"]);
    }
}
