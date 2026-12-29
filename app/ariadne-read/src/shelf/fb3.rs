//! FB3：俄国的 FictionBook 第三版，照 Office 那样打包，正文是 XML。

use std::fmt::Write;

use specular_epub::{HtmlDoc, HtmlSection};

use super::umd::picture;
use crate::office::xml::{El, Package, Rels, escape};

const BODY: &str = "fb3/body.xml";

pub fn sniff(b: &[u8]) -> bool {
    // 文件目录在末尾。
    let tail = &b[b.len().saturating_sub(1 << 20)..];
    b.starts_with(b"PK") && memchr::memmem::find(tail, BODY.as_bytes()).is_some()
}

struct Fb3 {
    pkg: Package,
    rels: Rels,
    doc: HtmlDoc,
    /// 脚注的编号，集中放在最后。
    notes: usize,
}

pub fn read(b: &[u8]) -> Option<HtmlDoc> {
    let pkg = Package::open(b.to_vec())?;
    let body = pkg.xml(BODY)?;
    let rels = pkg.rels(BODY);
    let mut doc = HtmlDoc {
        css: "p{margin:0;text-indent:1.5em}h1,h2,h3,h4{text-align:center}h1 p,h2 p,h3 p,h4 p,\
              .sub p{text-indent:0}.sub{font-weight:bold;text-align:center;margin:1em 0}\
              blockquote{margin:1em 2em}.epi{margin:1em 0 1em 40%;font-style:italic}\
              .sign{text-align:right;font-style:italic}.verse{margin:1em 2em}\
              .verse p{text-indent:0}.pic{text-align:center}img{max-width:100%}\
              .u{text-decoration:underline}.sp{letter-spacing:.2em}"
            .to_owned(),
        ..HtmlDoc::default()
    };
    if let Some(d) = pkg.xml("fb3/description.xml") {
        let name = |e: &El| Some(e.down("title/main")?.words().trim().to_owned());
        doc.title = name(&d).unwrap_or_default();
        doc.language = d.kid("lang").map(|l| l.words());
        let who = d.kid("fb3-relations").or_else(|| d.kid("relations"));
        doc.authors = who
            .iter()
            .flat_map(|r| r.all("subject"))
            .filter(|s| s.at("link") == Some("author"))
            .filter_map(name)
            .collect();
    }
    let mut f = Fb3 {
        pkg,
        rels,
        doc,
        notes: 0,
    };
    let top = f.pkg.rels("");
    let cover = top.of("thumbnail").map(str::to_owned);
    if let Some(name) = cover.and_then(|c| f.picture(&c)) {
        f.doc.sections.push(picture(&name));
    }
    for k in &body.kids {
        match &*k.name {
            "section" => f.section(k, 0),
            "title" | "epigraph" | "p" => {
                let mut s = HtmlSection::default();
                f.block(k, 1, &mut s.body);
                f.doc.sections.push(s);
            }
            "notes" => {
                let mut s = HtmlSection::default();
                for n in &k.kids {
                    let id = n.at("id").unwrap_or("");
                    let _ = write!(s.body, "<div id=\"{}\">", escape(id));
                    for k in &n.kids {
                        f.block(k, 4, &mut s.body);
                    }
                    s.body.push_str("</div>");
                }
                f.doc.sections.push(s);
            }
            _ => {}
        }
    }
    Some(f.doc)
}

impl Fb3 {
    /// 顶上两层各起一页，再下面的接着排。
    fn section(&mut self, e: &El, depth: u32) {
        let mut s = HtmlSection::default();
        self.inside(e, depth, &mut s);
        if !s.body.is_empty() {
            self.doc.sections.push(s);
        }
    }

    fn inside(&mut self, e: &El, depth: u32, s: &mut HtmlSection) {
        self.notes += 1;
        let id = format!("s{}", self.notes);
        let own = e.at("id").unwrap_or("");
        let _ = write!(
            s.body,
            "<div id=\"{}\"><span id=\"{id}\"></span>",
            escape(own)
        );
        for k in &e.kids {
            match &*k.name {
                "title" => {
                    let words = k.words();
                    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !words.is_empty() {
                        s.headings.push((words, id.clone(), depth));
                    }
                    self.block(k, depth + 1, &mut s.body);
                }
                "section" if depth == 0 => {
                    s.body.push_str("</div>");
                    let whole = std::mem::take(s);
                    if !whole.body.is_empty() {
                        self.doc.sections.push(whole);
                    }
                    self.section(k, depth + 1);
                    s.body.push_str("<div>");
                }
                "section" => self.inside(k, depth + 1, s),
                _ => self.block(k, depth + 1, &mut s.body),
            }
        }
        s.body.push_str("</div>");
    }

    /// `level` 是标题的级别。
    fn block(&mut self, e: &El, level: u32, out: &mut String) {
        let level = level.clamp(1, 4);
        let (open, close) = match &*e.name {
            "title" => (format!("<h{level}>"), format!("</h{level}>")),
            "subtitle" => ("<div class=\"sub\"><p>".into(), "</p></div>".into()),
            "p" | "li" | "pre" | "ul" | "ol" | "table" | "tr" | "td" | "th" | "blockquote" => {
                let mut tag = format!("<{}", e.name);
                for a in ["colspan", "rowspan", "align", "valign"] {
                    if let Some(v) = e.at(a) {
                        let _ = write!(tag, " {a}=\"{}\"", escape(v));
                    }
                }
                (tag + ">", format!("</{}>", e.name))
            }
            "epigraph" => ("<div class=\"epi\">".into(), "</div>".into()),
            "subscription" => ("<div class=\"sign\">".into(), "</div>".into()),
            "poem" | "stanza" => ("<div class=\"verse\">".into(), "</div>".into()),
            "br" => ("<p>\u{a0}</p>".into(), String::new()),
            "div" | "annotation" => ("<div>".into(), "</div>".into()),
            "img" => {
                let Some(name) = e.at("src").and_then(|id| {
                    let to = self.rels.target(id)?.to_owned();
                    self.picture(&to)
                }) else {
                    return;
                };
                out.push_str(&picture(&name).body);
                return;
            }
            _ => return self.words(e, out),
        };
        out.push_str(&open);
        if matches!(&*e.name, "p" | "li" | "pre" | "td" | "th" | "subtitle") {
            self.words(e, out);
        } else {
            for k in &e.kids {
                self.block(k, level, out);
            }
        }
        out.push_str(&close);
    }

    /// 行里的字。
    fn words(&mut self, e: &El, out: &mut String) {
        out.push_str(&escape(&e.text));
        for k in &e.kids {
            if k.name.is_empty() {
                out.push_str(&escape(&k.text));
                continue;
            }
            let (open, close) = match &*k.name {
                "strong" => ("<b>".to_owned(), "</b>"),
                "em" => ("<i>".to_owned(), "</i>"),
                "strikethrough" => ("<s>".to_owned(), "</s>"),
                "sub" => ("<sub>".to_owned(), "</sub>"),
                "sup" => ("<sup>".to_owned(), "</sup>"),
                "code" => ("<code>".to_owned(), "</code>"),
                "underline" => ("<span class=\"u\">".to_owned(), "</span>"),
                "spacing" => ("<span class=\"sp\">".to_owned(), "</span>"),
                "note" | "a" => {
                    let to = k.at("href").unwrap_or("");
                    let to = if k.is("note") && !to.starts_with('#') {
                        format!("#{to}")
                    } else {
                        to.to_owned()
                    };
                    let up = if k.is("note") { "<sup>" } else { "" };
                    let _ = write!(out, "<a href=\"{}\">{up}", escape(&to));
                    (
                        "".to_owned(),
                        if k.is("note") { "</sup></a>" } else { "</a>" },
                    )
                }
                "img" => {
                    let name = k.at("src").and_then(|id| {
                        let to = self.rels.target(id)?.to_owned();
                        self.picture(&to)
                    });
                    if let Some(n) = name {
                        let _ = write!(out, "<img src=\"images/{n}\" alt=\"\"/>");
                    }
                    continue;
                }
                "br" => {
                    out.push_str("<br/>");
                    continue;
                }
                // 里面又套着段落的。
                "p" | "ul" | "ol" | "table" | "blockquote" | "div" => {
                    self.block(k, 4, out);
                    continue;
                }
                _ => (String::new(), ""),
            };
            out.push_str(&open);
            self.words(k, out);
            out.push_str(close);
        }
    }

    /// 图片放进书里，返回新名字。
    fn picture(&mut self, path: &str) -> Option<String> {
        let path = path.trim_start_matches('/');
        let name: String = path
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if !self.doc.pictures.iter().any(|p| p.0 == name) {
            let d = self.pkg.read(path)?;
            self.doc.pictures.push((name.clone(), d));
        }
        Some(name)
    }
}
