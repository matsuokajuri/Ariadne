//! OpenOffice.org 1.x 和 StarOffice 6、7 的文件（sxw、sxc、sxi、sxd……）：OpenDocument 的前身。
//!
//! 大体一样，有些名字和层次后来改了。这里把零件改写成 OpenDocument 的写法，后面不用再分。

use std::fmt::Write;

use roxmltree::{Node, ParsingOptions};

use crate::office::xml::{Package, completed, escape};

const OURS: &str = "http://openoffice.org/2000/";

/// 是不是这一类：`mimetype` 在最前面。
pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"PK")
        && b[..b.len().min(400)]
            .windows(19)
            .any(|w| w == b"application/vnd.sun")
}

pub fn is_sheet(b: &[u8]) -> bool {
    sniff(b)
        && b[..b.len().min(400)]
            .windows(12)
            .any(|w| w == b"sun.xml.calc")
}

/// 把零件都改写过来。本来就是新写法的不动。
pub fn renew(pkg: &mut Package) {
    let list: Vec<String> = pkg
        .files()
        .filter(|n| {
            let last = n.rsplit('/').next().unwrap_or(n);
            matches!(last, "content.xml" | "styles.xml" | "settings.xml")
        })
        .map(str::to_owned)
        .collect();
    for name in list {
        let Some(text) = pkg.text(&name).or_else(|| pkg.scraps(&name)) else {
            continue;
        };
        if let Some(new) = rewrite(&text) {
            pkg.put(&name, new.into_bytes());
        }
    }
}

/// 名字空间现在用的前缀。
fn prefix(uri: &str) -> Option<&str> {
    Some(match uri.strip_prefix(OURS) {
        Some("drawing") => "draw",
        Some("datastyle") => "number",
        Some(own) => own,
        None => match uri {
            "http://www.w3.org/1999/XSL/Format" => "fo",
            "http://www.w3.org/2000/svg" => "svg",
            "http://www.w3.org/1999/xlink" => "xlink",
            "http://www.w3.org/1998/Math/MathML" => "math",
            "http://purl.org/dc/elements/1.1/" => "dc",
            _ => return None,
        },
    })
}

fn declared() -> String {
    let own = [
        ("office", "office"),
        ("style", "style"),
        ("text", "text"),
        ("table", "table"),
        ("draw", "drawing"),
        ("number", "datastyle"),
        ("presentation", "presentation"),
        ("chart", "chart"),
        ("dr3d", "dr3d"),
        ("form", "form"),
        ("script", "script"),
        ("config", "config"),
        ("meta", "meta"),
        ("fo", "xsl-fo-compatible"),
        ("svg", "svg-compatible"),
    ];
    let mut s = String::new();
    for (p, long) in own {
        let _ = write!(
            s,
            " xmlns:{p}=\"urn:oasis:names:tc:opendocument:xmlns:{long}:1.0\""
        );
    }
    s + " xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:math=\"http://www.w3.org/1998/Math/MathML\""
}

fn rewrite(text: &str) -> Option<String> {
    if !text.contains(OURS) {
        return None;
    }
    let how = || ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let mended;
    let doc = match roxmltree::Document::parse_with_options(text, how()) {
        Ok(d) => d,
        Err(_) => {
            // 断在半路的，把没关上的标签补上。
            mended = completed(text)?;
            roxmltree::Document::parse_with_options(&mended, how()).ok()?
        }
    };
    let root = doc.root_element();
    let mut w = Writer {
        out: String::with_capacity(text.len() * 5 / 4),
        class: at(root, "class").unwrap_or("text").to_owned(),
    };
    w.out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    w.element(root, 0);
    Some(w.out)
}

fn at<'a>(e: Node<'a, '_>, name: &str) -> Option<&'a str> {
    e.attributes().find(|a| a.name() == name).map(|a| a.value())
}

struct Writer {
    out: String,
    /// 文档是哪一类：text、spreadsheet、presentation、drawing、chart。
    class: String,
}

/// 以前框的位置、大小直接写在图片、文本框上，现在外面套一层框；这些是框里面那一层的。
fn inner(name: &str) -> bool {
    matches!(
        name,
        "href"
            | "type"
            | "show"
            | "actuate"
            | "filter-name"
            | "corner-radius"
            | "chain-next-name"
            | "min-height"
            | "min-width"
            | "class-id"
            | "code"
            | "object"
            | "archive"
            | "may-script"
            | "mime-type"
            | "frame-name"
            | "notify-on-update-of-ranges"
    )
}

/// 说文字的属性；剩下的是段落、格子、页面的。
fn of_text(name: &str) -> bool {
    name.starts_with("font-")
        || matches!(
            name,
            "color"
                | "use-window-font-color"
                | "language"
                | "language-asian"
                | "language-complex"
                | "country"
                | "country-asian"
                | "country-complex"
                | "letter-spacing"
                | "letter-kerning"
                | "text-underline"
                | "text-underline-color"
                | "text-crossing-out"
                | "text-position"
                | "text-shadow"
                | "text-outline"
                | "text-emphasize"
                | "text-scale"
                | "text-combine"
                | "text-combine-start-char"
                | "text-combine-end-char"
                | "text-rotation-angle"
                | "text-rotation-scale"
                | "text-blinking"
                | "text-transform"
                | "text-background-color"
                | "display"
                | "hyphenate"
        )
}

impl Writer {
    fn open(&mut self, name: &str) {
        self.out.push('<');
        self.out.push_str(name);
    }

    fn put(&mut self, name: &str, value: &str) {
        let _ = write!(self.out, " {name}=\"{}\"", escape(value));
    }

    /// 一个属性，改成现在的名字和值。
    fn attribute(&mut self, e: Node<'_, '_>, a: &roxmltree::Attribute<'_, '_>) {
        let (name, v) = (a.name(), a.value());
        let Some(p) = a.namespace().and_then(prefix) else {
            // `xml:space` 之类的。
            if a.namespace()
                .is_some_and(|n| n.ends_with("/XML/1998/namespace"))
            {
                self.put(&format!("xml:{name}"), v);
            } else if a.namespace().is_none() {
                self.put(name, v);
            }
            return;
        };
        let owner = e.tag_name().name();
        match (p, name) {
            ("style", "page-master-name") => self.put("style:page-layout-name", v),
            ("style", "family") if v == "graphics" => self.put("style:family", "graphic"),
            ("text", "level") if owner == "h" => self.put("text:outline-level", v),
            ("fo", "keep-with-next") if v == "true" => self.put("fo:keep-with-next", "always"),
            ("style", "break-inside") => {
                self.put(
                    "fo:keep-together",
                    if v == "avoid" { "always" } else { "auto" },
                );
            }
            ("draw", "transparency") => {
                let k = v.trim_end_matches('%').parse::<f64>().unwrap_or(0.0);
                self.put("draw:opacity", &format!("{}%", 100.0 - k));
            }
            ("style", "text-background-color") => self.put("fo:background-color", v),
            ("style", "text-underline") => {
                let (kind, bold) = match v.strip_prefix("bold") {
                    Some("") => ("solid", true),
                    Some(k) => (k.trim_start_matches('-'), true),
                    None => (v, false),
                };
                let kind = match kind {
                    "single" => "solid",
                    "double" => {
                        self.put("style:text-underline-type", "double");
                        "solid"
                    }
                    "double-wave" | "small-wave" => "wave",
                    k => k,
                };
                self.put("style:text-underline-style", kind);
                if bold {
                    self.put("style:text-underline-width", "bold");
                }
            }
            ("style", "text-crossing-out") => {
                let on = v != "none";
                self.put(
                    "style:text-line-through-style",
                    if on { "solid" } else { "none" },
                );
                if v == "double-line" {
                    self.put("style:text-line-through-type", "double");
                }
            }
            ("chart", "class") if owner == "axis" => {
                let d = match v {
                    "value" => "y",
                    "series" => "z",
                    _ => "x",
                };
                self.put("chart:dimension", d);
            }
            // 包里的文件以前写成 `#Pictures/…`、`#./Object 1`。
            ("xlink", "href") if v.starts_with('#') && owner != "a" => {
                self.put("xlink:href", v[1..].trim_start_matches("./"));
            }
            _ => self.put(&format!("{p}:{name}"), v),
        }
    }

    fn attributes(&mut self, e: Node<'_, '_>, wanted: impl Fn(&str) -> bool) {
        for a in e.attributes().filter(|a| wanted(a.name())) {
            self.attribute(e, &a);
        }
    }

    fn inside(&mut self, e: Node<'_, '_>, deep: usize) {
        for k in e.children() {
            if k.is_element() {
                self.element(k, deep + 1);
            } else if k.is_text() {
                self.out.push_str(&escape(k.text().unwrap_or_default()));
            }
        }
    }

    /// 关上开始的标签，写里面的，再关上。
    fn rest(&mut self, name: &str, e: Node<'_, '_>, deep: usize) {
        if e.has_children() {
            self.out.push('>');
            self.inside(e, deep);
            let _ = write!(self.out, "</{name}>");
        } else {
            self.out.push_str("/>");
        }
    }

    fn element(&mut self, e: Node<'_, '_>, deep: usize) {
        if deep > 400 {
            return;
        }
        let name = e.tag_name().name();
        let Some(p) = e.tag_name().namespace().and_then(prefix) else {
            return;
        };
        let kind = if name.starts_with("endnote") {
            "endnote"
        } else {
            "footnote"
        };
        let new = match (p, name) {
            ("office", "body") => {
                let class = self.class.clone();
                let _ = write!(self.out, "<office:body><office:{class}>");
                self.inside(e, deep);
                let _ = write!(self.out, "</office:{class}></office:body>");
                return;
            }
            ("style", "properties") => return self.properties(e, deep),
            (
                "draw",
                "text-box" | "image" | "object" | "object-ole" | "applet" | "plugin"
                | "floating-frame",
            ) => return self.frame(e, name, deep),
            ("office", "font-decls") => "office:font-face-decls".to_owned(),
            ("style", "font-decl") => "style:font-face".to_owned(),
            ("style", "page-master") => "style:page-layout".to_owned(),
            ("text", "ordered-list" | "unordered-list") => "text:list".to_owned(),
            ("text", "tab-stop") => "text:tab".to_owned(),
            ("text", "footnote" | "endnote") => "text:note".to_owned(),
            ("text", "footnote-citation" | "endnote-citation") => "text:note-citation".to_owned(),
            ("text", "footnote-body" | "endnote-body") => "text:note-body".to_owned(),
            ("text", "footnote-ref" | "endnote-ref") => "text:note-ref".to_owned(),
            ("text", "footnotes-configuration" | "endnotes-configuration") => {
                "text:notes-configuration".to_owned()
            }
            ("table", "sub-table") => "table:table".to_owned(),
            _ => format!("{p}:{name}"),
        };
        self.open(&new);
        if deep == 0 {
            self.out.push_str(&declared());
        }
        match &*new {
            "text:note" | "text:note-ref" | "text:notes-configuration" => {
                self.put("text:note-class", kind);
            }
            "table:table" if name == "sub-table" => self.put("table:is-sub-table", "true"),
            _ => {}
        }
        self.attributes(e, |_| true);
        self.rest(&new, e, deep);
    }

    fn frame(&mut self, e: Node<'_, '_>, name: &str, deep: usize) {
        self.out.push_str("<draw:frame");
        self.attributes(e, |n| !inner(n));
        let _ = write!(self.out, "><draw:{name}");
        self.attributes(e, inner);
        self.out.push('>');
        let outer = |k: &Node<'_, '_>| {
            matches!(
                k.tag_name().name(),
                "desc" | "contour-polygon" | "contour-path" | "events"
            )
        };
        let kids = || e.children().filter(Node::is_element);
        for k in kids().filter(|k| !outer(k)) {
            self.element(k, deep + 1);
        }
        let _ = write!(self.out, "</draw:{name}>");
        for k in kids().filter(outer) {
            self.element(k, deep + 1);
        }
        self.out.push_str("</draw:frame>");
    }

    /// 以前所有属性写在一处，现在按管什么的分成几份。
    fn properties(&mut self, e: Node<'_, '_>, deep: usize) {
        let owner = e.parent_element();
        let kind = owner.map_or("", |o| o.tag_name().name());
        let family = owner.and_then(|o| at(o, "family")).unwrap_or("");
        let parts: &[&str] = match (kind, family) {
            ("page-master", _) => &["page-layout"],
            ("header-style" | "footer-style", _) => &["header-footer"],
            ("style" | "default-style", f) => match f {
                "paragraph" => &["paragraph", "text"],
                "text" => &["text"],
                "section" => &["section"],
                "table" => &["table"],
                "table-column" => &["table-column"],
                "table-row" => &["table-row"],
                "table-cell" => &["table-cell", "paragraph", "text"],
                "drawing-page" => &["drawing-page"],
                "ruby" => &["ruby"],
                "chart" => &["chart", "graphic", "paragraph", "text"],
                _ if self.class == "text" => &["graphic", "text"],
                _ => &["graphic", "paragraph", "text"],
            },
            (k, _) if k.starts_with("list-level-style") => &["list-level", "text"],
            // 数字的格式。
            _ => &["text"],
        };
        let shape = parts[0] == "graphic" && parts.len() == 3;
        for part in parts {
            let _ = write!(self.out, "<style:{part}-properties");
            let text = *part == "text";
            self.attributes(e, |n| {
                // 画图里，边距说的是段落。
                of_text(n) == text
                    && !(shape
                        && *part == "graphic"
                        && (n.starts_with("margin") || n == "text-indent"))
            });
            if text {
                self.out.push_str("/>");
            } else {
                self.rest(&format!("style:{part}-properties"), e, deep);
            }
        }
    }
}

#[cfg(test)]
mod tests;
