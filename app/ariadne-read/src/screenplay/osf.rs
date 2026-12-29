//! Open Screenplay Format：Fade In 的 `.fadein` 是个 ZIP，里面的 `document.xml` 就是；
//! `.osf` 是单独的一份 XML。

use std::fmt::Write as _;

use super::{Kind, Para, Script};
use crate::office::xml::{El, escape, truth};

pub fn read(root: &El) -> Option<Script> {
    if !root.is("document") {
        return None;
    }
    let mut out = Script::default();
    let page = root.kid("settings").or_else(|| root.kid("Settings"));
    let side = |n: &str| page.and_then(|p| p.num(n));
    let sides = side("page_width").zip(side("page_height"));
    out.paper = sides.filter(|(w, h)| (3.0..30.0).contains(w) && (3.0..40.0).contains(h));
    let mut left = false;
    for p in root.find("paragraphs")?.all("para") {
        let style = p.kid("style");
        let name = style.and_then(|s| s.at("basestylename").or_else(|| s.at("basestyle")));
        let kind = Kind::named(name.unwrap_or("Action"));
        let words = runs(p);
        // 两个人同时说的，左边那个记着。
        let beside = kind == Kind::Character && std::mem::take(&mut left);
        left |= kind == Kind::Character && p.flag("dualdialogue") == Some(true) && !beside;
        let mut look = String::new();
        if let Some(a) = style.and_then(|s| s.at("align")) {
            let a = match a {
                "center" | "right" => a,
                _ => "left",
            };
            let _ = write!(look, "text-align:{a};");
        }
        if p.flag("pagebreakbefore") == Some(true) && !out.paras.is_empty() {
            out.paras.push(Para::new(Kind::Break, String::new()));
        }
        out.paras.push(Para {
            kind,
            words,
            number: p.at("number").unwrap_or_default().to_owned(),
            beside,
            style: look,
        });
    }
    if let Some(cover) = root.kid("titlepage") {
        for p in cover.all("para") {
            let _ = write!(out.cover, "<p style=\"text-align:center\">{}</p>", runs(p));
        }
        if cover.words().trim().is_empty() {
            out.cover.clear();
        }
    }
    Some(out)
}

fn runs(p: &El) -> String {
    let mut o = String::new();
    for t in p.all("text") {
        let mut words = escape(&t.words());
        let on = |n: &str| t.at(n).is_some_and(truth);
        for (name, tag) in [
            ("bold", "b"),
            ("italic", "em"),
            ("underline", "u"),
            ("strikethrough", "s"),
        ] {
            if on(name) {
                words = format!("<{tag}>{words}</{tag}>");
            }
        }
        o.push_str(&words);
    }
    o
}
