//! 写成一个 XML 的 Word 文档：2003 版自己的写法（WordML），和新格式摊平的一份（Flat OPC）。
//!
//! 前者的元素和新格式大多同名，只是用连字符（`first-line`）、把图片、脚注、页眉直接写在用到的地方。

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write;

use base64::Engine;
use roxmltree::Node;

use super::super::xml::{Package, escape};
use super::{NS, Parts};

const WORD: &str = "http://schemas.microsoft.com/office/word/2003/wordml";
const HINT: &str = "http://schemas.microsoft.com/office/word/2003/auxHint";
const MARK: &str = "http://schemas.microsoft.com/aml/2001/core";
const PACK: &str = "http://schemas.microsoft.com/office/2006/xmlPackage";
const DOC: &str = "word/document.xml";

pub fn sniff(head: &str) -> bool {
    head.contains("wordDocument") && head.contains(WORD)
}

pub fn sniff_pack(head: &str) -> bool {
    head.contains(PACK)
}

fn tree(text: &str) -> Option<roxmltree::Document<'_>> {
    let o = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(text, o).ok()
}

fn bytes(n: &Node<'_, '_>) -> Option<Vec<u8>> {
    let t: String = n.text()?.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD.decode(t).ok()
}

/// 摊平的包：每个零件本来的内容原样写在里面。
pub fn unpack(text: &str) -> Option<Package> {
    let doc = tree(text)?;
    let mut parts = HashMap::new();
    for p in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name((PACK, "part")))
    {
        let Some(name) = p.attribute((PACK, "name")) else {
            continue;
        };
        let body = p.children().find_map(|b| match b.tag_name().name() {
            "xmlData" => {
                let e = b.children().find(Node::is_element)?;
                let own = &text[e.range()];
                // 声明在外面的前缀补进来，单独拿出来才读得懂。
                let cut = own.find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
                let tag = &own[..own.find('>')?];
                let mut more = String::new();
                for ns in e.namespaces() {
                    let key = match ns.name() {
                        Some("xml") => continue,
                        Some(n) => format!("xmlns:{n}="),
                        None => "xmlns=".to_owned(),
                    };
                    if !tag.contains(&key) {
                        let _ = write!(more, " {key}\"{}\"", escape(ns.uri()));
                    }
                }
                Some(format!("{}{more}{}", &own[..cut], &own[cut..]).into_bytes())
            }
            "binaryData" => bytes(&b),
            _ => None,
        });
        if let Some(b) = body {
            parts.insert(name.trim_start_matches('/').to_owned(), b);
        }
    }
    (!parts.is_empty()).then(|| Package::made(parts))
}

/// `first-line-chars` → `firstLineChars`。
fn camel(s: &str) -> Cow<'_, str> {
    if !s.contains('-') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut up = false;
    for c in s.chars() {
        if c == '-' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// 元素、属性的名字，除了连字符还有几个改了名。
fn renamed(n: &str) -> Cow<'_, str> {
    Cow::Borrowed(match n {
        "fareast" => "eastAsia",
        "listPr" => "numPr",
        "ilfo" => "numId",
        "vmerge" => "vMerge",
        "hmerge" => "hMerge",
        "textFlow" => "textDirection",
        "nfc" => "numFmt",
        n => return camel(n),
    })
}

/// 属性的值：表示种类的词也去掉连字符；名字、文字原样留着。
fn worth<'a>(tag: &str, name: &str, v: &'a str) -> Cow<'a, str> {
    let word = v
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && v.starts_with(|c: char| c.is_ascii_lowercase());
    let free = matches!(
        tag,
        "name"
            | "lvlText"
            | "basedOn"
            | "next"
            | "link"
            | "pStyle"
            | "rStyle"
            | "tblStyle"
            | "lang"
            | "font"
            | "altName"
            | "fldSimple"
            | "aliases"
            | "numStyleLink"
            | "styleLink"
    ) || (tag == "rFonts" && name != "hint");
    match (tag, v) {
        ("rFonts", "fareast") if name == "hint" => Cow::Borrowed("eastAsia"),
        ("nfc", _) => Cow::Borrowed(v.parse().map_or("decimal", super::doc::count_name)),
        ("tblLayout" | "suff" | "tblOverlap", _) => Cow::Owned(v.to_lowercase()),
        ("tab", "list") => Cow::Borrowed("num"),
        _ if word && !free => camel(v),
        _ => Cow::Borrowed(v),
    }
}

/// 一次改写要攒的东西。
#[derive(Default)]
struct Maker {
    parts: Parts,
    /// 图片的名字（`wordml://…`）→ 存在哪。
    pictures: HashMap<String, String>,
    /// 正在写哪个零件，图片和链接的编号记在它名下。
    part: String,
    /// 脚注、尾注、批注。
    foot: [String; 3],
    count: [usize; 3],
    heads: usize,
}

const NOTES: [(&str, &str, &str); 3] = [
    ("footnote", "footnotes", "word/footnotes.xml"),
    ("endnote", "endnotes", "word/endnotes.xml"),
    ("comment", "comments", "word/comments.xml"),
];

impl Maker {
    fn all(&mut self, n: Node<'_, '_>, out: &mut String) {
        for k in n.children() {
            self.one(k, out);
        }
    }

    /// `n` 里面的内容写进另一个零件。
    fn aside(&mut self, n: Node<'_, '_>, part: &str) -> String {
        let old = std::mem::replace(&mut self.part, part.to_owned());
        let mut s = String::new();
        self.all(n, &mut s);
        self.part = old;
        s
    }

    fn note(&mut self, i: usize, n: Node<'_, '_>, look: &str) -> usize {
        let body = self.aside(n, NOTES[i].2);
        self.count[i] += 1;
        let id = self.count[i];
        let _ = write!(
            self.foot[i],
            "<{} id=\"{id}\"{look}>{body}</{}>",
            NOTES[i].0, NOTES[i].0
        );
        id
    }

    fn store(&mut self, n: Node<'_, '_>) {
        let Some(name) = n.attribute((WORD, "name")) else {
            return;
        };
        if self.pictures.contains_key(name) {
            return;
        }
        let Some(mut b) = bytes(&n) else { return };
        // 压缩过的 EMF、WMF（.emz、.wmz）先解开。
        if b.starts_with(&[0x1F, 0x8B]) {
            let mut plain = Vec::new();
            let from = flate2::read::GzDecoder::new(&b[..]);
            if std::io::Read::read_to_end(&mut std::io::Read::take(from, 1 << 28), &mut plain)
                .is_ok()
            {
                b = plain;
            }
        }
        let kind = name.rsplit('.').next().unwrap_or("png").to_lowercase();
        let kind = match kind.as_str() {
            "emz" => "emf",
            "wmz" => "wmf",
            k => k,
        };
        let path = format!("word/media/image{}.{kind}", self.pictures.len() + 1);
        self.parts.put(&path, b);
        self.pictures.insert(name.to_owned(), path);
    }

    fn one(&mut self, n: Node<'_, '_>, out: &mut String) {
        if n.is_text() {
            // 元素之间的空白不要。
            let t = n.text().unwrap_or("");
            let alone = !n
                .parent()
                .is_some_and(|p| p.children().any(|c| c.is_element()));
            if alone || !t.trim().is_empty() {
                out.push_str(&escape(t));
            }
            return;
        }
        if !n.is_element() {
            return;
        }
        let tag = n.tag_name().name();
        match n.tag_name().namespace() {
            Some(WORD) => {}
            Some(HINT) => {
                // 只是提示：有内容的几种包着正文。
                if n.children().any(|c| c.is_element()) {
                    self.all(n, out);
                }
                return;
            }
            Some(MARK) => return self.mark(n, out),
            // 图形照抄。
            Some(s) if s.starts_with("urn:schemas-microsoft-com:") => {
                return self.copy(n, tag, out);
            }
            // 智能标记、自己定义的 XML：里面还是正文。
            _ => return self.all(n, out),
        }
        match tag {
            "binData" => self.store(n),
            "ignoreSubtree" | "ignoreElements" | "proofErr" | "permStart" | "permEnd" => {}
            // 图片的数据可能写在用它的图形后面，先都收进来。
            "pict" => {
                for b in n.children().filter(|c| c.has_tag_name((WORD, "binData"))) {
                    self.store(b);
                }
                self.copy(n, tag, out);
            }
            "footnote" | "endnote" if n.parent().is_some_and(|p| p.has_tag_name((WORD, "r"))) => {
                let i = usize::from(tag == "endnote");
                let id = self.note(i, n, "");
                let _ = write!(out, "<{tag}Reference id=\"{id}\"/>");
            }
            "hlink" => {
                let to = n.attribute((WORD, "dest")).filter(|d| !d.is_empty());
                let mark = n
                    .attribute((WORD, "bookmark"))
                    .map(|b| format!(" anchor=\"{}\"", escape(b)))
                    .unwrap_or_default();
                let id = to
                    .map(|t| self.parts.external(&self.part, "hyperlink", t))
                    .map(|i| format!(" r:id=\"{i}\""))
                    .unwrap_or_default();
                let _ = write!(out, "<hyperlink{id}{mark}>");
                self.all(n, out);
                out.push_str("</hyperlink>");
            }
            "hdr" | "ftr" if n.parent().is_some_and(|p| p.has_tag_name((WORD, "sectPr"))) => {
                self.heads += 1;
                let (kind, root) = if tag == "hdr" {
                    ("header", "hdr")
                } else {
                    ("footer", "ftr")
                };
                let path = format!("word/{kind}{}.xml", self.heads);
                let body = self.aside(n, &path);
                self.parts
                    .put(&path, format!("<{root} {NS}>{body}</{root}>"));
                let id = self.parts.link(&self.part, kind, &path);
                let when = match n.attribute((WORD, "type")) {
                    Some("even") => "even",
                    Some("first") => "first",
                    _ => "default",
                };
                let _ = write!(out, "<{kind}Reference type=\"{when}\" r:id=\"{id}\"/>");
            }
            _ => self.copy(n, tag, out),
        }
    }

    /// 换了名字照抄，接着往里走。
    fn copy(&mut self, n: Node<'_, '_>, tag: &str, out: &mut String) {
        let own = n.tag_name().namespace() == Some(WORD);
        let name = if own {
            renamed(tag)
        } else {
            Cow::Borrowed(tag)
        };
        let _ = write!(out, "<{name}");
        let mut seen: Vec<Cow<'_, str>> = Vec::new();
        for a in n.attributes() {
            let space = a.namespace();
            // `v:ext` 是编辑器用的；`xml:space` 不用管，文字都原样留着。
            if space.is_some_and(|s| s != WORD && !s.starts_with("urn:schemas-microsoft-com:"))
                || a.name() == "gfxdata"
            {
                continue;
            }
            if tag == "imagedata" && a.name() == "src" {
                if let Some(p) = self.pictures.get(a.value()).cloned() {
                    let id = self.parts.link(&self.part, "image", &p);
                    let _ = write!(out, " r:id=\"{id}\"");
                }
                continue;
            }
            let key = if own {
                renamed(a.name())
            } else {
                Cow::Borrowed(a.name())
            };
            if seen.contains(&key) {
                continue;
            }
            let v = if own {
                worth(tag, a.name(), a.value())
            } else {
                Cow::Borrowed(a.value())
            };
            let _ = write!(out, " {key}=\"{}\"", escape(&v));
            seen.push(key);
        }
        out.push('>');
        self.all(n, out);
        let _ = write!(out, "</{name}>");
    }

    /// 修订、书签、批注都写成“标注”。
    fn mark(&mut self, n: Node<'_, '_>, out: &mut String) {
        if n.tag_name().name() != "annotation" {
            return self.all(n, out);
        }
        let id = n.attribute((MARK, "id")).unwrap_or("0");
        let who = n.attribute((MARK, "author")).unwrap_or("");
        let when = n.attribute((MARK, "createdate")).unwrap_or("");
        let by = format!(" author=\"{}\" date=\"{}\"", escape(who), escape(when));
        let kind = n.attribute((WORD, "type")).unwrap_or("");
        let content = n
            .children()
            .find(|c| c.has_tag_name((MARK, "content")))
            .unwrap_or(n);
        let looks = n
            .parent()
            .is_some_and(|p| p.has_tag_name((WORD, "rPr")) || p.has_tag_name((WORD, "trPr")));
        match kind {
            "Word.Insertion" | "Word.Deletion" => {
                let tag = if kind == "Word.Insertion" {
                    "ins"
                } else {
                    "del"
                };
                let _ = write!(out, "<{tag} id=\"{}\"{by}>", escape(id));
                if !looks {
                    self.all(content, out);
                }
                let _ = write!(out, "</{tag}>");
            }
            "Word.Bookmark.Start" => {
                let name = n.attribute((WORD, "name")).unwrap_or("");
                let _ = write!(
                    out,
                    "<bookmarkStart id=\"{}\" name=\"{}\"/>",
                    escape(id),
                    escape(name)
                );
            }
            "Word.Bookmark.End" => {
                let _ = write!(out, "<bookmarkEnd id=\"{}\"/>", escape(id));
            }
            "Word.Comment" => {
                let id = escape(id);
                let body = self.aside(content, NOTES[2].2);
                let _ = write!(self.foot[2], "<comment id=\"{id}\"{by}>{body}</comment>");
                let _ = write!(out, "<commentReference id=\"{id}\"/>");
            }
            "Word.Comment.Start" | "Word.Comment.End" => {
                let end = if kind.ends_with("End") {
                    "End"
                } else {
                    "Start"
                };
                let _ = write!(out, "<commentRange{end} id=\"{}\"/>", escape(id));
            }
            // 里面是改格式之前的样子。
            "Word.Formatting" => {
                let tag = match n.parent().map(|p| p.tag_name().name()) {
                    Some("rPr") => "rPrChange",
                    Some("pPr") => "pPrChange",
                    _ => return,
                };
                let _ = write!(out, "<{tag}{by}>");
                self.all(content, out);
                let _ = write!(out, "</{tag}>");
            }
            "Word.Numbering" => {}
            _ => self.all(content, out),
        }
    }

    /// 编号：`listDef` 是样子，`list` 是用它的一串。
    fn lists(&mut self, n: Node<'_, '_>) -> String {
        let part = "word/numbering.xml";
        let old = std::mem::replace(&mut self.part, part.to_owned());
        let id = |k: Node<'_, '_>, name: &str| k.attribute((WORD, name)).unwrap_or("0").to_owned();
        let mut out = String::new();
        for k in n.children().filter(Node::is_element) {
            match k.tag_name().name() {
                "listPicBullet" => {
                    let _ = write!(
                        out,
                        "<numPicBullet numPicBulletId=\"{}\">",
                        escape(&id(k, "listPicBulletId"))
                    );
                    self.all(k, &mut out);
                    out.push_str("</numPicBullet>");
                }
                "listDef" => {
                    let _ = write!(
                        out,
                        "<abstractNum abstractNumId=\"{}\">",
                        escape(&id(k, "listDefId"))
                    );
                    self.all(k, &mut out);
                    out.push_str("</abstractNum>");
                }
                "list" => {
                    let def = k
                        .children()
                        .find(|c| c.has_tag_name((WORD, "ilst")))
                        .map(|c| id(c, "val"))
                        .unwrap_or_default();
                    let _ = write!(
                        out,
                        "<num numId=\"{}\"><abstractNumId val=\"{}\"/>",
                        escape(&id(k, "ilfo")),
                        escape(&def)
                    );
                    self.all(k, &mut out);
                    out.push_str("</num>");
                }
                _ => {}
            }
        }
        self.part = old;
        out
    }
}

pub fn convert(text: &str) -> Option<Package> {
    let doc = tree(text)?;
    let root = doc.root_element();
    let part = |name: &str| root.children().find(|n| n.has_tag_name((WORD, name)));
    let mut m = Maker {
        part: DOC.to_owned(),
        ..Maker::default()
    };
    m.parts.link("", "officeDocument", DOC);

    // 图片的数据可能写在别的图形里（同一张图用两次只存一份），先全找出来。
    for b in doc
        .descendants()
        .filter(|n| n.has_tag_name((WORD, "binData")))
    {
        m.store(b);
    }

    if let Some(l) = part("lists") {
        let x = m.lists(l);
        m.parts.put(
            "word/numbering.xml",
            format!("<numbering {NS}>{x}</numbering>"),
        );
        m.parts.link(DOC, "numbering", "word/numbering.xml");
    }

    let mut fonts = String::new();
    let usual = part("fonts").and_then(|f| {
        f.children()
            .find(|c| c.has_tag_name((WORD, "defaultFonts")))
    });
    if let Some(d) = usual {
        for a in d.attributes().filter(|a| a.namespace() == Some(WORD)) {
            let _ = write!(fonts, " {}=\"{}\"", renamed(a.name()), escape(a.value()));
        }
    }
    let mut styles =
        format!("<docDefaults><rPrDefault><rPr><rFonts{fonts}/></rPr></rPrDefault></docDefaults>");
    if let Some(s) = part("styles") {
        for k in s.children().filter(|k| k.has_tag_name((WORD, "style"))) {
            m.one(k, &mut styles);
        }
    }
    m.parts
        .put("word/styles.xml", format!("<styles {NS}>{styles}</styles>"));
    m.parts.link(DOC, "styles", "word/styles.xml");

    let mut settings = String::new();
    if let Some(d) = part("docPr") {
        // 脚注的分隔线我们自己画，里面的内容不用。
        for k in d.children().filter(Node::is_element) {
            match k.tag_name().name() {
                "footnotePr" | "endnotePr" => {
                    let tag = k.tag_name().name();
                    let _ = write!(settings, "<{tag}>");
                    for c in k.children().filter(|c| {
                        !c.has_tag_name((WORD, "footnote")) && !c.has_tag_name((WORD, "endnote"))
                    }) {
                        m.one(c, &mut settings);
                    }
                    let _ = write!(settings, "</{tag}>");
                }
                _ => m.one(k, &mut settings),
            }
        }
    }
    let mut back = String::new();
    if let Some(b) = part("bgPict") {
        // 整页的底色。
        let c = b
            .descendants()
            .find(|n| n.has_tag_name((WORD, "background")))
            .and_then(|n| {
                n.attribute((WORD, "bgcolor"))
                    .or(n.attribute((WORD, "color")))
            });
        if let Some(c) = c {
            back = format!(
                "<background color=\"{}\"/>",
                escape(c.trim_start_matches('#'))
            );
        }
    }

    let mut body = String::new();
    m.all(part("body")?, &mut body);
    m.parts.put(
        DOC,
        format!("<document {NS}>{back}<body>{body}</body></document>"),
    );
    m.parts.put(
        "word/settings.xml",
        format!("<settings {NS}>{settings}</settings>"),
    );
    m.parts.link(DOC, "settings", "word/settings.xml");
    for (i, (_, kind, path)) in NOTES.iter().enumerate() {
        if m.count[i] > 0 {
            let x = std::mem::take(&mut m.foot[i]);
            m.parts.put(path, format!("<{kind} {NS}>{x}</{kind}>"));
            m.parts.link(DOC, kind, path);
        }
    }
    Some(m.parts.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"<?xml version="1.0"?><?mso-application progid="Word.Document"?>
<w:wordDocument xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml" xmlns:wx="http://schemas.microsoft.com/office/word/2003/auxHint" xmlns:aml="http://schemas.microsoft.com/aml/2001/core" xmlns:v="urn:schemas-microsoft-com:vml">
<w:fonts><w:defaultFonts w:ascii="Arial" w:h-ansi="Arial" w:fareast="ms-song"/></w:fonts>
<w:lists><w:listDef w:listDefId="0"><w:lvl w:ilvl="0"><w:nfc w:val="4"/><w:lvlText w:val="%1-a"/></w:lvl></w:listDef><w:list w:ilfo="3"><w:ilst w:val="0"/></w:list></w:lists>
<w:body><wx:sect><w:p><w:pPr><w:listPr><w:ilvl w:val="0"/><w:ilfo w:val="3"/><wx:t wx:val="a"/></w:listPr><w:ind w:first-line="420"/><w:spacing w:line-rule="at-least"/></w:pPr>
<w:r><w:rPr><w:b w:val="off"/><wx:font wx:val="x"/></w:rPr><w:t> 甲 </w:t></w:r><w:r><w:footnote><w:p><w:r><w:t>注</w:t></w:r></w:p></w:footnote></w:r>
<aml:annotation aml:id="1" w:type="Word.Deletion" aml:author="乙"><aml:content><w:r><w:delText>删</w:delText></w:r></aml:content></aml:annotation>
<w:hlink w:dest="http://a.example/?b=1&amp;c"><w:r><w:pict><w:binData w:name="wordml://1.png">aGk=</w:binData><v:shape style="width:10pt"><v:imagedata src="wordml://1.png"/></v:shape></w:pict></w:r></w:hlink></w:p>
<w:sectPr><w:hdr w:type="odd"><w:p/></w:hdr><w:pgSz w:w="100" w:h="200"/><w:docGrid w:type="lines-and-chars" w:line-pitch="312"/></w:sectPr></wx:sect></w:body></w:wordDocument>"#;

    #[test]
    fn word_2003() {
        assert!(sniff(SMALL));
        let p = convert(SMALL).unwrap();
        let d = p.text(DOC).unwrap();
        for w in [
            r#"<numPr><ilvl val="0"></ilvl><numId val="3"></numId></numPr><ind firstLine="420"></ind><spacing lineRule="atLeast"></spacing>"#,
            r#"<b val="off"></b></rPr><t> 甲 </t>"#,
            r#"<footnoteReference id="1"/>"#,
            r#"<delText>删</delText>"#,
            r#"<headerReference type="default" r:id="#,
            r#"<docGrid type="linesAndChars" linePitch="312">"#,
        ] {
            assert!(d.contains(w), "{w}\n{d}");
        }
        assert_eq!(p.read("word/media/image1.png").unwrap(), b"hi");
        let n = p.text("word/numbering.xml").unwrap();
        assert!(
            n.contains(r#"<numFmt val="lowerLetter"></numFmt><lvlText val="%1-a">"#),
            "{n}"
        );
        assert!(
            p.text("word/styles.xml")
                .unwrap()
                .contains(r#"eastAsia="ms-song""#)
        );
        assert!(p.text("word/footnotes.xml").unwrap().contains("注"));
        let links = p.rels(DOC);
        assert!(links.of("image").is_some() && links.of("footnotes").is_some());
    }

    #[test]
    fn flat_package() {
        let x = r#"<pkg:package xmlns:pkg="http://schemas.microsoft.com/office/2006/xmlPackage" xmlns:q="urn:q">
<pkg:part pkg:name="/word/document.xml"><pkg:xmlData><q:document q:a="1"><q:body>甲</q:body></q:document></pkg:xmlData></pkg:part>
<pkg:part pkg:name="/word/media/image1.png"><pkg:binaryData>aG
k=</pkg:binaryData></pkg:part></pkg:package>"#;
        assert!(sniff_pack(x));
        let p = unpack(x).unwrap();
        assert_eq!(p.read("word/media/image1.png").unwrap(), b"hi");
        assert_eq!(p.xml(DOC).unwrap().words(), "甲");
    }
}
