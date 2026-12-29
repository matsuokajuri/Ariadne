//! Final Draft 的 `.fdx`：每段写明了是什么；每种段落缩进多少、空几行也在文件里。

use std::collections::HashMap;
use std::fmt::Write as _;

use super::{Kind, Para, Script};
use crate::office::xml::{El, escape};

pub fn read(root: &El) -> Option<Script> {
    let content = root.kid("Content")?;
    let mut out = Script::default();
    let size = root.find("PageLayout").and_then(|p| p.kid("PageSize"));
    let sides = size.and_then(|s| Some((s.num("Width")?, s.num("Height")?)));
    out.paper = sides.filter(|(w, h)| (3.0..30.0).contains(w) && (3.0..40.0).contains(h));
    let set: HashMap<&str, &El> = root
        .all("ElementSettings")
        .filter_map(|e| Some((e.at("Type")?, e)))
        .collect();
    let mut book = Book {
        set,
        wide: out.paper.map_or(8.5, |p| p.0),
        out: Vec::new(),
    };
    for p in content.all("Paragraph") {
        book.paragraph(p, false);
    }
    out.paras = book.out;
    if let Some(cover) = root.down("TitlePage/Content") {
        let words = cover.words();
        if !words.trim().is_empty() {
            for p in cover.all("Paragraph") {
                let mut style = String::new();
                aligned(p, &mut style);
                let inner = runs(p);
                let inner = if inner.is_empty() { "<br>" } else { &inner };
                let _ = write!(out.cover, "<p style=\"{style}\">{inner}</p>");
            }
        }
    }
    Some(out)
}

struct Book<'a> {
    set: HashMap<&'a str, &'a El>,
    wide: f64,
    out: Vec<Para>,
}

impl Book<'_> {
    fn paragraph(&mut self, p: &El, beside: bool) {
        if let Some(both) = p.kid("DualDialogue") {
            let mut who = 0;
            for p in both.all("Paragraph") {
                who += usize::from(p.at("Type") == Some("Character"));
                self.paragraph(p, who > 1);
            }
            return;
        }
        let name = p.at("Type").unwrap_or("Action");
        let kind = Kind::named(name);
        let own = p.at("StartsNewPage") == Some("Yes");
        if own && !self.out.is_empty() {
            self.out.push(Para::new(Kind::Break, String::new()));
        }
        let mut style = String::new();
        if let Some(set) = self.set.get(name) {
            self.laid(set, kind, &mut style);
        }
        aligned(p, &mut style);
        self.out.push(Para {
            kind,
            words: runs(p),
            number: p.at("Number").unwrap_or_default().to_owned(),
            beside: beside && kind == Kind::Character,
            style,
        });
        // 贴在这一段上的批注。
        for n in p.all("ScriptNote").chain(
            p.kids
                .iter()
                .filter(|k| k.is("Text"))
                .flat_map(|t| t.all("ScriptNote")),
        ) {
            let words: Vec<String> = n.all("Paragraph").map(runs).collect();
            let words = words.join("\n");
            if !words.trim().is_empty() {
                self.out.push(Para::new(Kind::Note, words));
            }
        }
    }

    /// 这种段落在哪里、上面空多少、字是什么样子。
    fn laid(&self, set: &El, kind: Kind, o: &mut String) {
        if let Some(s) = set.kid("ParagraphSpec") {
            let left = s.num("LeftIndent").filter(|v| (0.0..self.wide).contains(v));
            let right = s.num("RightIndent").filter(|v| *v > left.unwrap_or(0.0));
            if let (Some(l), Some(r)) = (left, right) {
                let end = (self.wide - r).max(0.0);
                let _ = write!(o, "margin-left:{l}in;margin-right:{end:.3}in;");
            }
            if let Some(v) = s.num("SpaceBefore").filter(|v| (0.0..200.0).contains(v)) {
                let _ = write!(o, "margin-top:calc(var(--line) * {});", v / 12.0);
            }
            aligned(s, o);
        }
        let Some(f) = set.kid("FontSpec") else {
            return;
        };
        let style = f.at("Style").unwrap_or("");
        if !style.contains("Bold") && kind == Kind::Scene {
            o.push_str("font-weight:normal;");
        }
        o.push_str(&look(style));
    }
}

fn aligned(e: &El, o: &mut String) {
    let to = match e.at("Alignment") {
        Some("Center") => "center",
        Some("Right") => "right",
        Some("Full") => "justify",
        _ => return,
    };
    let _ = write!(o, "text-align:{to};");
}

/// `Bold+Italic+AllCaps` 换成网页的样式。
fn look(style: &str) -> String {
    let mut o = String::new();
    let mut lines = Vec::new();
    for w in style.split('+') {
        match w.trim() {
            "Bold" => o.push_str("font-weight:bold;"),
            "Italic" => o.push_str("font-style:italic;"),
            "Underline" => lines.push("underline"),
            "Strikeout" => lines.push("line-through"),
            "AllCaps" => o.push_str("text-transform:uppercase;"),
            _ => {}
        }
    }
    if !lines.is_empty() {
        let _ = write!(o, "text-decoration:{};", lines.join(" "));
    }
    o
}

/// 段里的文字，一截一截的样子不同。
fn runs(p: &El) -> String {
    let mut o = String::new();
    for t in p.all("Text") {
        let words = escape(&t.text);
        let words = t
            .kids
            .iter()
            .filter(|k| k.name.is_empty())
            .fold(words, |w, k| w + &escape(&k.text));
        let mut style = look(t.at("Style").unwrap_or(""));
        for (name, css) in [("Color", "color"), ("Background", "background")] {
            // 每种颜色 16 位，取高的 8 位；默认的黑字白底不用写。
            let c = t.at(name).and_then(|c| c.strip_prefix('#'));
            let Some(c) = c.filter(|c| c.len() == 12 && c.bytes().all(|b| b.is_ascii_hexdigit()))
            else {
                continue;
            };
            let short = [&c[0..2], &c[4..6], &c[8..10]].concat().to_uppercase();
            if !matches!(
                (name, short.as_str()),
                ("Color", "000000") | ("Background", "FFFFFF")
            ) {
                let _ = write!(style, "{css}:#{short};");
            }
        }
        match style.as_str() {
            "" => o.push_str(&words),
            s => {
                let _ = write!(o, "<span style=\"{s}\">{words}</span>");
            }
        }
    }
    o
}
