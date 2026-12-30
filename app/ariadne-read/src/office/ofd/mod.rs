//! OFD：国内的版式文档（GB/T 33190），电子发票、电子公文用它。
//!
//! 内容是压缩包里的一组 XML，单位是毫米，左上角是原点。每一页换成 PDF 的画法，再按 PDF 打开：
//! 查找、复制、目录、链接都有了。印章在签名文件里，只画它的样子，不验证签名。

mod draw;
mod font;
mod res;
mod seal;

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};
use specular_drawpage::kurbo::{Affine, Point, Rect};

use super::pdf::{Id, num, string};
use super::xml::{El, Package};
use crate::remarks;
use draw::{Canvas, Sink, area};
pub(super) use draw::{put_picture, put_pixels};
pub(super) use font::Font;
use res::{Res, find};

/// 一毫米有多少点。
const MM: f64 = 72.0 / 25.4;
/// 一份最多多少页、目录多少条。
const MOST_PAGES: usize = 100_000;
const MOST_ENTRIES: usize = 100_000;

/// 没画出来的有几处。
#[derive(Default)]
pub struct Missing {
    pub objects: u32,
    pub pictures: u32,
    pub fonts: u32,
    pub seals: u32,
    pub pages: u32,
}

/// `None`：不是 OFD。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    if !source.bytes().starts_with(b"PK") {
        return None;
    }
    let pkg = Package::open(source.bytes().to_vec())?;
    if !pkg.has("OFD.xml") {
        return None;
    }
    if pkg.has("Encryptions.xml") {
        return Some(Err(super::crypt::unknown()));
    }
    let Some((pdf, mut lacks)) = convert(&pkg) else {
        return Some(Err(super::broken()));
    };
    if pkg.torn() {
        lacks.insert(0, t!("文件不完整，末尾数据缺失").to_owned());
    }
    let name = source.path().with_extension("pdf");
    let pdf = Arc::new(Source::from_vec(name, pdf));
    remarks::put(&pdf, lacks);
    Some(crate::registry().open_as(pdf, Format::Pdf))
}

/// 一页：在哪个文件里、多大，写到 PDF 的几号。
struct Page {
    id: String,
    path: String,
    e: El,
    size: Rect,
    object: Id,
}

struct Doc {
    path: String,
    root: El,
    /// 模板：编号 → 文件、画在正文上面还是下面。
    templates: HashMap<String, (String, String)>,
    pages: Vec<Page>,
}

impl Doc {
    fn read(pkg: &Package, path: String, sink: &mut Sink) -> Option<Doc> {
        let root = pkg.xml(&path)?;
        let common = root.kid("CommonData");
        let usual = common.and_then(|c| c.kid("PageArea")).and_then(size);
        let mut templates = HashMap::new();
        for t in common.iter().flat_map(|c| c.all("TemplatePage")) {
            if let (Some(id), Some(at)) = (t.at("ID"), t.at("BaseLoc")) {
                let layer = t.at("ZOrder").unwrap_or("Background");
                templates.insert(id.to_owned(), (find(pkg, &path, at), layer.to_owned()));
            }
        }
        let mut pages = Vec::new();
        let list = root.kid("Pages");
        for p in list.iter().flat_map(|l| l.all("Page")).take(MOST_PAGES) {
            let at = find(pkg, &path, p.at("BaseLoc").unwrap_or(""));
            let e = pkg.xml(&at).unwrap_or_else(|| {
                sink.missing.pages += 1;
                El::default()
            });
            // 没写多大的，照模板，再照整份的。
            let own = e.kid("Area").and_then(size);
            let template = || {
                let t = e.kid("Template")?.at("TemplateID")?;
                size(pkg.xml(&templates.get(t)?.0)?.kid("Area")?)
            };
            let a4 = Rect::new(0.0, 0.0, 210.0, 297.0);
            pages.push(Page {
                id: p.at("ID").unwrap_or("").to_owned(),
                size: own.or_else(template).or(usual).unwrap_or(a4),
                path: at,
                e,
                object: sink.pdf.reserve(),
            });
        }
        Some(Doc {
            path,
            root,
            templates,
            pages,
        })
    }

    /// 去第几页，从上往下多少毫米。
    fn dest(&self, d: &El) -> Option<String> {
        let id = d.at("PageID")?;
        let p = self.pages.iter().find(|p| p.id == id)?;
        let to = place(p.size);
        let top = d.num("Top").unwrap_or(p.size.y0);
        let y = (to * Point::new(p.size.x0, top)).y;
        Some(format!("[{} 0 R/XYZ null {} null]", p.object, num(y)))
    }

    /// 点了以后做什么：翻到哪儿，或者打开哪个网址。
    fn action(&self, a: &El) -> Option<String> {
        for a in a.all("Action") {
            for k in &a.kids {
                match &*k.name {
                    "Goto" => {
                        let d = k.kid("Dest").or_else(|| {
                            let name = k.kid("Bookmark")?.at("Name")?;
                            let all = self.root.kid("Bookmarks")?;
                            let own = |b: &&El| b.at("Name") == Some(name);
                            all.all("Bookmark").find(own)?.kid("Dest")
                        });
                        if let Some(d) = d.and_then(|d| self.dest(d)) {
                            return Some(format!("/Dest{d}"));
                        }
                    }
                    "URI" => {
                        let base = k.at("Base").unwrap_or("");
                        let to = format!("{base}{}", k.at("URI").unwrap_or(""));
                        // 网址只有普通的字符，别的要转成百分号写法。
                        let to: String = to.bytes().fold(String::new(), |mut o, b| {
                            match b {
                                0x21..=0x7E if !b"()\\<>".contains(&b) => o.push(char::from(b)),
                                _ => {
                                    let _ = write!(o, "%{b:02X}");
                                }
                            }
                            o
                        });
                        if !to.is_empty() {
                            return Some(format!("/A<</S/URI/URI({to})>>"));
                        }
                    }
                    _ => {}
                }
            }
        }
        None
    }
}

fn size(a: &El) -> Option<Rect> {
    let r = area(a.kid("PhysicalBox").map(|b| b.words()).as_deref())?;
    (r.width() > 0.0 && r.height() > 0.0).then_some(r)
}

/// 从页面的毫米到 PDF 的点。
fn place(size: Rect) -> Affine {
    Affine::new([MM, 0.0, 0.0, -MM, -size.x0 * MM, size.y1 * MM])
}

/// 换成 PDF，和没能显示的有哪些。
fn convert(pkg: &Package) -> Option<(Vec<u8>, Vec<String>)> {
    let root = pkg.xml("OFD.xml")?;
    let mut sink = Sink::default();
    let shared = sink.pdf.reserve();
    let tree = sink.pdf.reserve();
    let mut kids = Vec::new();
    let mut outline = Vec::new();
    let mut files = Vec::new();
    let bodies: Vec<&El> = root.all("DocBody").collect();
    for (n, body) in bodies.iter().enumerate() {
        let Some(at) = body.kid("DocRoot").map(|r| r.words()) else {
            continue;
        };
        let Some(doc) = Doc::read(pkg, find(pkg, "", &at), &mut sink) else {
            continue;
        };
        write_pages(pkg, &doc, body, (shared, tree), &mut sink);
        kids.extend(doc.pages.iter().map(|p| p.object));
        let own = entries(&doc);
        if bodies.len() > 1 {
            let title = body.down("DocInfo/Title").map(|t| t.words());
            let title = title.filter(|t| !t.trim().is_empty());
            let title = title.unwrap_or_else(|| (n + 1).to_string());
            let first = doc.pages.first().map_or(String::new(), |p| {
                format!("/Dest[{} 0 R/XYZ null null null]", p.object)
            });
            outline.push(Entry(title, first, own));
        } else {
            outline = own;
        }
        files.extend(attached(pkg, &doc));
    }
    if kids.is_empty() {
        return None;
    }
    let list: String = kids.iter().map(|k| format!("{k} 0 R ")).collect();
    let pdf = &mut sink.pdf;
    pdf.put(
        tree,
        format!("<</Type/Pages/Count {}/Kids[{list}]>>", kids.len()),
    );
    let mut more = String::new();
    if !outline.is_empty() {
        let top = pdf.reserve();
        let (first, last) = write_entries(pdf, top, &outline);
        pdf.put(
            top,
            format!("<</Type/Outlines/First {first} 0 R/Last {last} 0 R>>"),
        );
        let _ = write!(more, "/Outlines {top} 0 R");
    }
    if !files.is_empty() {
        files.sort();
        // 只要名字，用来告诉用户还有哪些没显示。
        let list: String = files
            .iter()
            .map(|f| format!("{0}<</Type/Filespec/F{0}/UF{0}>>", string(f)))
            .collect();
        let _ = write!(more, "/Names<</EmbeddedFiles<</Names[{list}]>>>>");
    }
    let info = info(bodies[0].kid("DocInfo"));
    let info = sink.pdf.add(info);
    let resources = sink.resources();
    sink.pdf.put(shared, resources);
    let root = (sink.pdf).add(format!("<</Type/Catalog/Pages {tree} 0 R{more}>>"));
    let m = &sink.missing;
    let mut lacks = Vec::new();
    let mut lack = |n: u32, what: String| lacks.extend((n > 0).then_some(what));
    lack(m.pages, tf!("{n} 页无法读取", n = m.pages));
    lack(m.pictures, tf!("{n} 张图片未显示", n = m.pictures));
    lack(m.objects, tf!("{n} 个图形未显示", n = m.objects));
    lack(m.seals, tf!("{n} 个印章未显示", n = m.seals));
    lack(
        m.fonts,
        tf!("{n} 种嵌入字体无法读取，已使用其他字体代替", n = m.fonts),
    );
    Some((sink.pdf.finish(root, info), lacks))
}

fn info(e: Option<&El>) -> String {
    let mut o = String::from("<<");
    let Some(e) = e else {
        return o + ">>";
    };
    let words = |name: &str| e.kid(name).map(|k| k.words().trim().to_owned());
    let mut put = |key: &str, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            let _ = write!(o, "/{key}{}", string(&v));
        }
    };
    put("Title", words("Title"));
    put("Author", words("Author"));
    put("Subject", words("Subject").or_else(|| words("Abstract")));
    let keys = e.kid("Keywords");
    let keys: Vec<String> = keys
        .iter()
        .flat_map(|k| k.all("Keyword"))
        .map(|k| k.words())
        .collect();
    put("Keywords", Some(keys.join(", ")));
    let made = [words("Creator"), words("CreatorVersion")];
    put(
        "Creator",
        Some(made.into_iter().flatten().collect::<Vec<_>>().join(" ")),
    );
    let mut date = |key: &str, name: &str| {
        let d: String = words(name).unwrap_or_default();
        let d: String = d.chars().filter(char::is_ascii_digit).take(14).collect();
        if d.len() == 8 || d.len() == 14 {
            let _ = write!(o, "/{key}(D:{d})");
        }
    };
    date("CreationDate", "CreationDate");
    date("ModDate", "ModDate");
    o + ">>"
}

/// 目录里的一条：标题、去哪儿、下面的。
struct Entry(String, String, Vec<Entry>);

fn entries(doc: &Doc) -> Vec<Entry> {
    fn grow(doc: &Doc, all: &El, left: &mut usize, depth: usize) -> Vec<Entry> {
        let mut out = Vec::new();
        for e in all.all("OutlineElem") {
            if *left == 0 || depth > 64 {
                break;
            }
            *left -= 1;
            let title = e.at("Title").unwrap_or("").to_owned();
            let to = e.kid("Actions").and_then(|a| doc.action(a));
            let more = grow(doc, e, left, depth + 1);
            out.push(Entry(title, to.unwrap_or_default(), more));
        }
        out
    }
    let list = doc.root.kid("Outlines");
    let own = list.map_or_else(Vec::new, |l| grow(doc, l, &mut MOST_ENTRIES.clone(), 0));
    if !own.is_empty() {
        return own;
    }
    // 没有目录，有书签的，拿书签当目录。
    let marks = doc.root.kid("Bookmarks");
    let marks = marks
        .iter()
        .flat_map(|m| m.all("Bookmark"))
        .take(MOST_ENTRIES);
    marks
        .filter_map(|b| {
            let to = doc.dest(b.kid("Dest")?)?;
            Some(Entry(
                b.at("Name")?.to_owned(),
                format!("/Dest{to}"),
                Vec::new(),
            ))
        })
        .collect()
}

fn write_entries(pdf: &mut super::pdf::Pdf, parent: Id, all: &[Entry]) -> (Id, Id) {
    let ids: Vec<Id> = all.iter().map(|_| pdf.reserve()).collect();
    for (i, Entry(title, to, kids)) in all.iter().enumerate() {
        let mut o = format!("<</Title{}/Parent {parent} 0 R{to}", string(title));
        if i > 0 {
            let _ = write!(o, "/Prev {} 0 R", ids[i - 1]);
        }
        if let Some(next) = ids.get(i + 1) {
            let _ = write!(o, "/Next {next} 0 R");
        }
        if !kids.is_empty() {
            let (first, last) = write_entries(pdf, ids[i], kids);
            let _ = write!(
                o,
                "/First {first} 0 R/Last {last} 0 R/Count -{}",
                kids.len()
            );
        }
        pdf.put(ids[i], o + ">>");
    }
    (ids[0], ids[ids.len() - 1])
}

/// 附件的名字。
fn attached(pkg: &Package, doc: &Doc) -> Vec<String> {
    let at = doc.root.kid("Attachments").map(|a| a.words());
    let Some(list) = at.and_then(|a| pkg.xml(&find(pkg, &doc.path, &a))) else {
        return Vec::new();
    };
    list.all("Attachment")
        .filter(|a| a.flag("Visible") != Some(false))
        .filter_map(|a| a.at("Name").map(str::to_owned))
        .collect()
}

fn write_pages(pkg: &Package, doc: &Doc, body: &El, (shared, tree): (Id, Id), sink: &mut Sink) {
    let mut res = Res::new(sink.file());
    let common = doc.root.kid("CommonData");
    if let Some(c) = common {
        res.load_all(pkg, &doc.path, c);
        res.usual = c.kid("DefaultCS").map(|d| d.words().trim().to_owned());
    }
    // 模板几乎每页都用，不要一遍遍地读。
    let mut templates: HashMap<&str, Option<El>> = HashMap::new();
    let mut loaded = HashSet::new();
    let notes = annotations(pkg, doc);
    let mut stamps = seal::read(pkg, doc, body, sink);
    for p in &doc.pages {
        let mut used = Vec::new();
        for t in p.e.all("Template") {
            let Some((id, (at, layer))) =
                (t.at("TemplateID")).and_then(|id| doc.templates.get_key_value(id))
            else {
                continue;
            };
            let e = templates.entry(id).or_insert_with(|| pkg.xml(at));
            if e.is_none() {
                sink.missing.objects += 1;
            }
            let layer = t.at("ZOrder").unwrap_or(layer).to_owned();
            used.extend(e.clone().map(|e| (layer, at.clone(), e)));
        }
        let pages = used.iter().map(|u| (&u.1, &u.2)).chain([(&p.path, &p.e)]);
        for (at, e) in pages {
            for r in e.all("PageRes") {
                let r = find(pkg, at, &r.words());
                if loaded.insert(r.clone()) {
                    res.load(pkg, &r);
                }
            }
        }
        let to = place(p.size);
        let mut c = Canvas::new(sink, pkg, &res, shared, to);
        let _ = write!(c.out, "q {} cm ", super::pdf::matrix(to));
        // 从下到上：背景的模板、这一页自己的几层、别的模板、批注。
        let under = |l: &str| l == "Background";
        for (_, _, t) in used.iter().filter(|u| under(&u.0)) {
            layers(&mut c, t);
        }
        layers(&mut c, &p.e);
        for (_, _, t) in used.iter().filter(|u| !under(&u.0)) {
            layers(&mut c, t);
        }
        for a in notes.get(&p.id).into_iter().flat_map(|l| l.all("Annot")) {
            if a.flag("Visible") == Some(false) {
                continue;
            }
            for look in a.all("Appearance") {
                c.held(look);
            }
        }
        let (mut out, links) = (std::mem::take(&mut c.out), std::mem::take(&mut c.links));
        for s in stamps.remove(&p.id).unwrap_or_default() {
            out.push_str(&s.draw(pkg, &res, shared, to, sink));
        }
        out.push('Q');
        sink.written += out.len();
        let content = sink.pdf.stream("", out.as_bytes());
        let mut notes = String::new();
        for (r, a) in links {
            if let Some(a) = doc.action(&a) {
                let r = draw::bounds(r);
                let _ = write!(
                    notes,
                    "<</Type/Annot/Subtype/Link/Border[0 0 0]/Rect[{r}]{a}>>"
                );
            }
        }
        let size = draw::bounds(Rect::new(
            0.0,
            0.0,
            p.size.width() * MM,
            p.size.height() * MM,
        ));
        sink.pdf.put(
            p.object,
            format!(
                "<</Type/Page/Parent {tree} 0 R/MediaBox[{size}]/Resources {shared} 0 R\
                 /Contents {content} 0 R/Annots[{notes}]>>"
            ),
        );
    }
}

/// 一页里的几层，背景先画，前景后画。
fn layers(c: &mut Canvas<'_>, page: &El) {
    let Some(content) = page.kid("Content") else {
        return;
    };
    let order = |l: &&El| match l.at("Type") {
        Some("Background") => 0,
        Some("Foreground") => 2,
        _ => 1,
    };
    let mut all: Vec<&El> = content.all("Layer").collect();
    all.sort_by_key(order);
    for l in all {
        c.group(l, &[], 1.0);
    }
}

/// 每一页的批注，按页的编号。
fn annotations(pkg: &Package, doc: &Doc) -> HashMap<String, El> {
    let mut out = HashMap::new();
    for a in doc.root.all("Annotations") {
        let at = find(pkg, &doc.path, &a.words());
        let Some(list) = pkg.xml(&at) else { continue };
        for p in list.all("Page") {
            let file = p.kid("FileLoc").map(|f| find(pkg, &at, &f.words()));
            if let (Some(id), Some(e)) = (p.at("PageID"), file.and_then(|f| pkg.xml(&f))) {
                out.insert(id.to_owned(), e);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
