//! Scrivener 的写作工程：`.scrivx` 写着有哪些文稿、怎么排，正文在旁边 `Files` 文件夹里，
//! 一篇一个 RTF。照资料夹里的先后连成一本书；回收站里的不算。
//!
//! 只读工程自己文件夹里的文件：编号里出现别的写法的一律不认。

use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;

use ariadne_lang::{t, tf};
use roxmltree::{Document, Node};
use specular_core::Source;
use specular_decode::{Format, Result, Session};
use specular_epub::{Book, HtmlDoc, HtmlSection, Options};
use specular_textdoc::rtf;

use crate::office::xml::escape;

/// 一篇最大读这么多，一共最多这么多。
const ONE: u64 = 64 << 20;
const ALL: usize = 512 << 20;
/// 嵌套最多几层。
const DEEP: usize = 64;

struct Desk<'a> {
    own: &'a Path,
    doc: HtmlDoc,
    /// 一共读了多少。
    size: usize,
    /// 图片有几张、标题有几个：名字不能重复。
    pictures: usize,
    heads: usize,
    /// 读到了几篇，几篇的文件不在。
    found: usize,
    lost: usize,
    /// 网页、PDF、录音这些。
    others: usize,
    hidden: usize,
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let text = String::from_utf8_lossy(source.bytes());
    let xml = Document::parse(text.trim_start_matches('\u{feff}')).ok()?;
    let own = xml.root_element();
    if own.tag_name().name() != "ScrivenerProject" {
        return None;
    }
    let stem = source.path().file_stem();
    let mut desk = Desk {
        own: source.path(),
        doc: HtmlDoc {
            title: stem.map_or(String::new(), |s| s.to_string_lossy().into_owned()),
            css: format!("{}img{{max-width:100%}}.about{{color:#666}}", rtf::CSS),
            ..HtmlDoc::default()
        },
        size: 0,
        pictures: 0,
        heads: 0,
        found: 0,
        lost: 0,
        others: 0,
        hidden: 0,
    };
    for item in kid(own, "Binder")?.children() {
        desk.item(item, 0);
    }
    if desk.doc.sections.is_empty() {
        return Some(Err(crate::told(t!("工程不包含任何文稿"))));
    }
    let mut told = Vec::new();
    if desk.found == 0 && desk.lost > 0 {
        told.push(t!("缺少配套的数据文件").to_owned());
    } else if desk.lost > 0 {
        told.push(tf!("缺少 {n} 个引用文件", n = desk.lost));
    }
    if desk.hidden > 0 {
        told.push(tf!("{n} 张图片未显示", n = desk.hidden));
    }
    if desk.others > 0 {
        told.push(tf!("{n} 个附件仅显示名称", n = desk.others));
    }
    let book = Book::open_html(&desk.doc, &Options::default());
    let made = book
        .map_err(|_| crate::broken())
        .and_then(|b| crate::book::show(b, source, Format::Fb2));
    if let Ok(s) = &made {
        told.extend(crate::remarks::of(&**s));
        crate::remarks::put(source, told);
    }
    Some(made)
}

fn kid<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|k| k.tag_name().name() == name)
}

impl Desk<'_> {
    /// 资料夹里的一样东西，连同它下面的。
    fn item(&mut self, n: Node<'_, '_>, depth: usize) {
        let kind = n.attribute("Type").unwrap_or_default();
        if n.tag_name().name() != "BinderItem" || kind == "TrashFolder" || depth > DEEP {
            return;
        }
        let title = kid(n, "Title")
            .and_then(|t| t.text())
            .unwrap_or_default()
            .trim();
        // 前两层各从新的一页起，再往下的接着排。
        if depth < 2 || self.doc.sections.is_empty() {
            self.doc.sections.push(HtmlSection::default());
        }
        let mut body = String::new();
        if !title.is_empty() {
            let id = format!("s{}", self.heads);
            self.heads += 1;
            let (h, level) = ((depth + 1).min(6), depth as u32);
            let _ = write!(body, "<h{h} id=\"{id}\">{}</h{h}>", escape(title));
            if let Some(s) = self.doc.sections.last_mut() {
                s.headings.push((title.to_owned(), id, level));
            }
        }
        let own = Own::of(n);
        let ext = kid(n, "MetaData").and_then(|m| kid(m, "FileExtension"));
        let ext = ext
            .and_then(|e| e.text())
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        // 纲要写在正文前面。
        if let Some(b) = own
            .as_ref()
            .and_then(|o| self.read(&o.path("synopsis", "txt")))
        {
            for l in String::from_utf8_lossy(&b)
                .lines()
                .filter(|l| !l.trim().is_empty())
            {
                let _ = write!(body, "<p class=\"about\"><i>{}</i></p>", escape(l.trim()));
            }
        }
        match kind {
            "Image" => {
                let shown = matches!(
                    &*ext,
                    "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg"
                );
                let read = own
                    .as_ref()
                    .and_then(|o| self.read(&o.path("content", &ext)));
                match read.filter(|_| shown) {
                    Some(b) => {
                        self.found += 1;
                        body += &self.picture(&ext, b);
                    }
                    None if shown => self.lost += 1,
                    None => self.hidden += 1,
                }
            }
            // 文件夹自己也可以有正文；没有的不算缺。
            "Text" | "Folder" | "DraftFolder" | "ResearchFolder" | "Root" | "" => {
                match own
                    .as_ref()
                    .and_then(|o| self.read(&o.path("content", "rtf")))
                {
                    Some(b) => {
                        self.found += 1;
                        body += &self.words(&b);
                    }
                    None if kind == "Text" => self.lost += 1,
                    None => {}
                }
            }
            _ => self.others += 1,
        }
        if let Some(s) = self.doc.sections.last_mut() {
            s.body += &body;
        }
        for k in kid(n, "Children").iter().flat_map(|c| c.children()) {
            self.item(k, depth + 1);
        }
    }

    fn read(&mut self, names: &[String; 2]) -> Option<Vec<u8>> {
        let folder = self.own.parent().filter(|_| self.own.is_file())?;
        for name in names.iter().filter(|n| !n.is_empty()) {
            let path = folder.join(name);
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() || meta.len() > ONE || self.size > ALL {
                continue;
            }
            let b = std::fs::read(&path).ok()?;
            self.size += b.len();
            return Some(b);
        }
        None
    }

    fn picture(&mut self, ext: &str, b: Vec<u8>) -> String {
        let name = format!("p{}.{ext}", self.pictures);
        self.pictures += 1;
        self.doc.pictures.push((name.clone(), b));
        format!("<p><img src=\"images/{name}\" alt=\"\"/></p>")
    }

    /// 一篇正文。
    fn words(&mut self, b: &[u8]) -> String {
        let r = rtf::to_xhtml(b);
        self.hidden += r.missing_pictures;
        let mut body = bare(&r.section.body);
        for (name, data) in r.pictures {
            let to = format!("p{}-{name}", self.pictures);
            self.pictures += 1;
            body = body.replace(&format!("\"images/{name}\""), &format!("\"images/{to}\""));
            self.doc.pictures.push((to, data));
        }
        body
    }
}

/// 去掉 Scrivener 写在正文里的样式记号：`<$Scr_Ps::0>`、`<!$Scr_Ps::0>`。
fn bare(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find("$Scr_") {
        let head = &rest[..at];
        let open = head.strip_suffix("&lt;").or(head.strip_suffix("&lt;!"));
        let end = rest[at..].find("&gt;").filter(|n| *n < 40);
        match (open, end) {
            (Some(head), Some(n)) => {
                out.push_str(head);
                rest = &rest[at + n + 4..];
            }
            _ => {
                out.push_str(&rest[..at + 5]);
                rest = &rest[at + 5..];
            }
        }
    }
    out + rest
}

/// 一样东西的文件叫什么：三版的编号是 UUID，一二版是数字。
enum Own<'a> {
    New(&'a str),
    Old(&'a str),
}

impl<'a> Own<'a> {
    fn of(n: Node<'a, '_>) -> Option<Own<'a>> {
        let fine =
            |s: &&str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
        let new = n.attribute("UUID").filter(fine).map(Own::New);
        new.or_else(|| n.attribute("ID").filter(fine).map(Own::Old))
    }

    fn path(&self, what: &str, ext: &str) -> [String; 2] {
        if ext.is_empty() || !ext.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return Default::default();
        }
        match self {
            Own::New(id) => [format!("Files/Data/{id}/{what}.{ext}"), String::new()],
            Own::Old(id) if what == "content" => [format!("Files/Docs/{id}.{ext}"), String::new()],
            Own::Old(id) => [
                format!("Files/Docs/{id}_{what}.{ext}"),
                format!("Files/Docs/{id}-{what}.{ext}"),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ScrivenerProject Template="No" Version="2.0"><Binder>
<BinderItem UUID="A-1" Type="DraftFolder"><Title>书稿</Title><Children>
<BinderItem UUID="A-2" Type="Folder"><Title>第一章</Title><Children>
<BinderItem UUID="A-3" Type="Text"><Title>雨天</Title></BinderItem>
<BinderItem UUID="A-4" Type="Text"><Title>不见的</Title></BinderItem>
<BinderItem UUID="../../x" Type="Text"><Title>外面的</Title></BinderItem>
</Children></BinderItem></Children></BinderItem>
<BinderItem UUID="B-1" Type="ResearchFolder"><Title>资料</Title><Children>
<BinderItem UUID="B-2" Type="Image"><Title>图</Title><MetaData><FileExtension>png</FileExtension></MetaData></BinderItem>
<BinderItem UUID="B-3" Type="WebArchive"><Title>网页</Title></BinderItem>
</Children></BinderItem>
<BinderItem UUID="C-1" Type="TrashFolder"><Title>回收站</Title></BinderItem>
</Binder></ScrivenerProject>"#;

    fn made() -> crate::scratch::Scratch {
        let at = crate::scratch::Scratch::new().unwrap();
        let put = |name: &str, b: &[u8]| {
            let p = at.dir.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        };
        put("雨季.scrivx", XML.as_bytes());
        put(
            "Files/Data/A-3/content.rtf",
            br"{\rtf1\ansi <$Scr_Ps::0>It rained.<!$Scr_Ps::0>\par a < $Scr_ b\par}",
        );
        put("Files/Data/A-3/synopsis.txt", "下雨的开头".as_bytes());
        let red = crate::pixels::Rgba {
            w: 1,
            h: 1,
            data: vec![255, 0, 0, 255],
        };
        put(
            "Files/Data/B-2/content.png",
            &crate::office::draw::png(&red).unwrap(),
        );
        at
    }

    #[test]
    fn a_project_reads_as_a_book() {
        let at = made();
        let source = Arc::new(Source::open(at.dir.join("雨季.scrivx")).unwrap());
        let s = open(&source).unwrap().unwrap();
        let told = crate::remarks::of(&*s);
        assert!(told.contains(&"缺少 2 个引用文件".to_owned()), "{told:?}");
        assert!(told.contains(&"1 个附件仅显示名称".to_owned()));
        let heads: Vec<(String, u32)> = s
            .contents()
            .unwrap()
            .iter()
            .map(|c| (c.title.to_string(), c.depth))
            .collect();
        let want = [
            ("书稿", 0),
            ("第一章", 1),
            ("雨天", 2),
            ("不见的", 2),
            ("外面的", 2),
        ];
        assert_eq!(heads[..5], want.map(|(t, d)| (t.to_owned(), d)));
        assert_eq!(heads.len(), 8);
        assert_eq!(
            bare("&lt;$Scr_Ps::0&gt;a&lt;!$Scr_Ps::0&gt;b $Scr_ c"),
            "ab $Scr_ c"
        );
    }

    #[test]
    fn without_its_folder_only_the_outline() {
        let source = Arc::new(Source::from_vec("只有大纲.scrivx", XML.as_bytes().to_vec()));
        let s = open(&source).unwrap().unwrap();
        assert!(crate::remarks::of(&*s).contains(&"缺少配套的数据文件".to_owned()));
        let other = Arc::new(Source::from_vec("a.scrivx", b"<x/>".to_vec()));
        assert!(open(&other).is_none());
    }
}
