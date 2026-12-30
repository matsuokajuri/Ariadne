//! Office 文档的零件：压缩包里的文件、它们之间的关系，和一棵好用的 XML 树。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::ops::Deref;
use std::rc::Rc;

/// 一个零件最大解压到多少，防着故意做坏的压缩包。
const MOST: u64 = 512 << 20;
/// 嵌套太深的不要，正常文档到不了。
const DEEPEST: usize = 220;

pub struct Package {
    zip: Option<RefCell<zip::ZipArchive<Cursor<Vec<u8>>>>>,
    /// 旧格式换过来的零件，直接放在内存里。
    parts: HashMap<String, Vec<u8>>,
    /// 小写的路径 → 压缩包里的真名。有些软件写出来的大小写对不上。
    names: HashMap<String, String>,
    /// 有，但是坏了、读不出来的零件。
    bad: RefCell<HashSet<String>>,
    /// 文件断在半路，后面的零件没了。
    torn: bool,
    /// 旧格式里没能换过来、要告诉用户的，和坏了、跳过去的有几处。
    pub lacks: Vec<String>,
    pub skipped: usize,
    /// 断在哪个零件里：这个零件只有前面一截。
    partial: Option<String>,
    /// “严格”格式：长度写成 `12pt`、`2cm`，百分数带 `%`，读的时候换成平常的单位。
    strict: Cell<bool>,
}

impl Package {
    /// 断在半路、后面没有目录的，也把前面还在的零件拿出来。
    pub fn open(bytes: Vec<u8>) -> Option<Package> {
        let (bytes, torn, partial) = match specular_archive::mend_zip(&bytes) {
            Some(m) => (m.bytes, true, m.partial),
            None => (bytes, false, None),
        };
        let zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
        let names = zip
            .file_names()
            .filter_map(|n| Some(n.ok()?.into_owned()))
            .map(|n| {
                (
                    n.replace('\\', "/").trim_start_matches('/').to_lowercase(),
                    n.clone(),
                )
            })
            .collect();
        Some(Package {
            zip: Some(RefCell::new(zip)),
            names,
            parts: HashMap::new(),
            bad: RefCell::default(),
            lacks: Vec::new(),
            skipped: 0,
            torn,
            partial,
            strict: Cell::new(false),
        })
    }

    pub fn made(parts: HashMap<String, Vec<u8>>) -> Package {
        let names = parts
            .keys()
            .map(|n| (n.to_lowercase(), n.clone()))
            .collect();
        Package {
            zip: None,
            names,
            parts,
            bad: RefCell::default(),
            lacks: Vec::new(),
            skipped: 0,
            torn: false,
            partial: None,
            strict: Cell::new(false),
        }
    }

    /// 压缩包里写着的名字，大小写照原样。
    pub fn real(&self, path: &str) -> Option<&str> {
        self.names.get(&path.to_lowercase()).map(String::as_str)
    }

    /// 坏了的零件，坏的地方以前还能读出来的一截。
    pub fn scraps(&self, path: &str) -> Option<String> {
        let name = self.names.get(&path.to_lowercase())?;
        let mut zip = self.zip.as_ref()?.borrow_mut();
        let mut v = Vec::new();
        // 出错以前读到的都在 `v` 里。
        let _ = zip.by_name(name).ok()?.take(MOST).read_to_end(&mut v);
        // 由要它的人说明，不再算一遍。
        self.bad.borrow_mut().remove(name);
        Some(String::from_utf8_lossy(&v).into_owned())
    }

    /// 有多少零件坏了、没读出来。
    pub fn damaged(&self) -> usize {
        self.bad.borrow().len() + self.skipped
    }

    /// 从 `old` 换过来的，坏了的也接着算。
    pub fn after(self, old: &Package) -> Package {
        self.bad.borrow_mut().extend(old.bad.borrow_mut().drain());
        self
    }

    /// 换掉（或者添上）一个零件。
    pub fn put(&mut self, path: &str, body: Vec<u8>) {
        let lower = path.to_lowercase();
        let name = self.names.entry(lower).or_insert_with(|| path.to_owned());
        self.parts.insert(name.clone(), body);
    }

    pub fn has(&self, path: &str) -> bool {
        self.names.contains_key(&path.to_lowercase())
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.keys().map(String::as_str)
    }

    /// 压缩包里的真名，不算文件夹。
    pub fn files(&self) -> impl Iterator<Item = &str> {
        let all = self.names.values().map(String::as_str);
        all.filter(|n| !n.ends_with('/'))
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let name = self.names.get(&path.to_lowercase())?;
        if let Some(p) = self.parts.get(name) {
            return Some(p.clone());
        }
        let mut zip = self.zip.as_ref()?.borrow_mut();
        let mut read = || {
            let f = zip.by_name(name).ok()?;
            let mut v = Vec::with_capacity(f.size().min(16 << 20) as usize);
            f.take(MOST).read_to_end(&mut v).ok()?;
            Some(v)
        };
        let v = read();
        if v.is_none() {
            self.bad.borrow_mut().insert(name.clone());
        }
        v
    }

    pub fn text(&self, path: &str) -> Option<String> {
        let b = self.read(path)?;
        let (enc, bom) = encoding_rs::Encoding::for_bom(&b).unwrap_or((encoding_rs::UTF_8, 0));
        let text = enc.decode_without_bom_handling(&b[bom..]).0.into_owned();
        let cut = (self.partial.as_ref()).is_some_and(|p| p.eq_ignore_ascii_case(path));
        Some(match completed(&text).filter(|_| cut) {
            Some(whole) => whole,
            None => text,
        })
    }

    /// 文件断在半路，后面的零件没了。
    pub fn torn(&self) -> bool {
        self.torn
    }

    pub fn xml(&self, path: &str) -> Option<El> {
        let text = self.text(path)?;
        let e = parse(&text);
        // 压缩包没坏，里面写的东西坏了，也是少了一块。旧式图形的零件本来就常常不合规矩。
        let lower = path.to_lowercase();
        if e.is_none()
            && !text.trim().is_empty()
            && !lower.ends_with(".vml")
            && let Some(name) = self.names.get(&lower)
        {
            self.bad.borrow_mut().insert(name.clone());
        }
        e.map(|e| if self.strict.get() { plain(&e) } else { e })
    }

    /// 从现在起按“严格”格式来读。
    pub fn strict(&self) {
        self.strict.set(true);
    }

    /// 零件 `part` 引用了哪些别的零件。
    pub fn rels(&self, part: &str) -> Rels {
        let (dir, name) = part.rsplit_once('/').unwrap_or(("", part));
        let path = if dir.is_empty() {
            format!("_rels/{name}.rels")
        } else {
            format!("{dir}/_rels/{name}.rels")
        };
        let mut out = Rels::default();
        for r in self.xml(&path).iter().flat_map(|x| x.all("Relationship")) {
            let (Some(id), Some(target)) = (r.at("Id"), r.at("Target")) else {
                continue;
            };
            let kind = r
                .at("Type")
                .unwrap_or("")
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_owned();
            let external = r.at("TargetMode") == Some("External");
            let target = if external {
                target.to_owned()
            } else {
                join(dir, target)
            };
            out.0.insert(
                id.to_owned(),
                Rel {
                    kind,
                    target,
                    external,
                },
            );
        }
        out
    }
}

/// `dir` 里的相对路径 `to`。
fn join(dir: &str, to: &str) -> String {
    let mut parts: Vec<&str> = if to.starts_with('/') {
        Vec::new()
    } else {
        dir.split('/').collect()
    };
    for p in to.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.retain(|p| !p.is_empty());
    parts.join("/")
}

#[derive(Clone, Debug)]
pub struct Rel {
    pub kind: String,
    pub target: String,
    pub external: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Rels(HashMap<String, Rel>);

impl Rels {
    pub fn target(&self, id: &str) -> Option<&str> {
        self.0
            .get(id)
            .filter(|r| !r.external)
            .map(|r| r.target.as_str())
    }

    /// `id` 指着文件外面的东西：在哪儿。
    pub fn outside(&self, id: &str) -> Option<&str> {
        self.0
            .get(id)
            .filter(|r| r.external)
            .map(|r| r.target.as_str())
    }

    /// 链接指着哪：外面的地址，或者自己的一个零件（`#` 开头）。
    pub fn link(&self, id: &str) -> Option<String> {
        let r = self.0.get(id)?;
        Some(if r.external {
            r.target.clone()
        } else {
            format!("#{}", r.target)
        })
    }

    /// 所有的零件：路径和类型。
    pub fn list(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .values()
            .filter(|r| !r.external)
            .map(|r| (r.target.as_str(), r.kind.as_str()))
    }

    /// 引用到的外面的文件，只要文件名。
    pub fn file(&self) -> Option<String> {
        let r = self.0.values().find(|r| r.external)?;
        let name = r.target.rsplit(['/', '\\']).next()?;
        Some(super::link::percent(name))
    }

    /// 第一个这种类型的。
    pub fn of(&self, kind: &str) -> Option<&str> {
        let mut v: Vec<_> = self
            .0
            .values()
            .filter(|r| r.kind == kind && !r.external)
            .collect();
        v.sort_by(|a, b| a.target.cmp(&b.target));
        v.first().map(|r| r.target.as_str())
    }
}

/// 一个元素。名字不带前缀，只有会和别的重名的才带（`w14:`、`r:`）。
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: Box<str>,
    pub attrs: Vec<(Box<str>, Box<str>)>,
    pub kids: Vec<El>,
    /// 紧跟在开头的文字；混排文字在 `kids` 里是没有名字的元素。
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct El(Rc<Node>);

impl El {
    pub fn new(n: Node) -> El {
        El(Rc::new(n))
    }
}

impl From<Node> for El {
    fn from(n: Node) -> El {
        El::new(n)
    }
}

impl Deref for El {
    type Target = Node;
    fn deref(&self) -> &Node {
        &self.0
    }
}

impl Node {
    pub fn is(&self, name: &str) -> bool {
        &*self.name == name
    }

    pub fn at(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| &*a.0 == name).map(|a| &*a.1)
    }

    pub fn num(&self, name: &str) -> Option<f64> {
        number(self.at(name)?)
    }

    /// 开关属性。
    pub fn flag(&self, name: &str) -> Option<bool> {
        self.at(name).map(truth)
    }

    pub fn kid(&self, name: &str) -> Option<&El> {
        self.kids.iter().find(|k| k.is(name))
    }

    /// 一路往下找，`/` 分隔。
    pub fn down(&self, path: &str) -> Option<&El> {
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        let k = self.kid(first)?;
        if rest.is_empty() {
            Some(k)
        } else {
            k.down(rest)
        }
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl DoubleEndedIterator<Item = &'a El> + 'a {
        self.kids.iter().filter(move |k| k.is(name))
    }

    /// 子元素 `name` 的 `val`。
    pub fn val(&self, name: &str) -> Option<&str> {
        self.kid(name)?.at("val")
    }

    pub fn val_num(&self, name: &str) -> Option<f64> {
        number(self.val(name)?)
    }

    /// 开关元素：在就是开，除非写明了关。
    pub fn on(&self, name: &str) -> Option<bool> {
        self.kid(name).map(|k| k.at("val").is_none_or(truth))
    }

    /// 不管多深，第一个叫这个名字的。
    pub fn find(&self, name: &str) -> Option<&El> {
        self.kids
            .iter()
            .find_map(|k| if k.is(name) { Some(k) } else { k.find(name) })
    }

    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a El>) {
        for k in &self.kids {
            if k.is(name) {
                out.push(k);
            }
            k.find_all(name, out);
        }
    }

    /// 里面所有的文字。
    pub fn words(&self) -> String {
        let mut s = self.text.clone();
        for k in &self.kids {
            s.push_str(&k.words());
        }
        s
    }
}

/// 带单位的长度，换成点。
fn points(v: &str) -> Option<f64> {
    let at = v.len().checked_sub(2).filter(|i| v.is_char_boundary(*i))?;
    let (n, unit) = v.split_at(at);
    let k = match unit {
        "pt" => 1.0,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 7.2 / 2.54,
        "pc" | "pi" => 12.0,
        _ => return None,
    };
    Some(number(n)? * k)
}

/// “严格”格式里带单位的数，换成平常格式用的：字号是半点，图形是 EMU，别的是二十分之一点。
fn plain(e: &El) -> El {
    let k = match &*e.name {
        "sz" | "szCs" | "kern" | "position" => 2.0,
        "ext" | "off" | "chExt" | "chOff" | "extent" | "effectExtent" | "ln" | "bodyPr"
        | "anchor" | "inline" | "simplePos" => 12700.0,
        _ => 20.0,
    };
    let own = matches!(&*e.name, "tblW" | "tcW" | "tblInd" | "zoom");
    let attrs = e.attrs.iter().map(|(n, v)| {
        let v = match (points(v), v.strip_suffix('%').and_then(number)) {
            (Some(p), _) => (p * k).to_string().into(),
            (_, Some(p)) if e.is("w") => p.to_string().into(),
            (_, Some(p)) if !own => (p * 1000.0).to_string().into(),
            _ => v.clone(),
        };
        (n.clone(), v)
    });
    Node {
        name: e.name.clone(),
        attrs: attrs.collect(),
        kids: e.kids.iter().map(plain).collect(),
        text: e.text.clone(),
    }
    .into()
}

pub fn truth(v: &str) -> bool {
    // 规范只有小写的；别的软件写 `False` 的也有。
    let no = ["0", "false", "off", "none", "f", "no"];
    !no.iter().any(|n| n.eq_ignore_ascii_case(v))
}

pub fn number(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

/// 我们看得懂的扩展；`AlternateContent` 要的都在里面才用它的首选内容。
/// `cx…` 是新种类的图表；`cx4` 是地图，画不出来，用它存着的那张图。
const KNOWN: [&str; 24] = [
    "wps", "wpg", "wpc", "wp14", "w14", "w15", "w16se", "a14", "p14", "p15", "c14", "x14", "x14ac",
    "xr", "v", "wne", "cx", "cx1", "cx2", "cx3", "cx5", "cx6", "cx7", "cx8",
];

/// 首选的内容我们画不出来，后备的那份倒是一张画好的图（嵌入的对象、墨迹）或者一句说明
/// （切片器）：用后备的。
fn better(choice: &roxmltree::Node<'_, '_>, spare: Option<&roxmltree::Node<'_, '_>>) -> bool {
    let Some(spare) = spare else { return false };
    let has = |n: &roxmltree::Node<'_, '_>, names: &[&str]| {
        n.descendants()
            .any(|d| d.is_element() && names.contains(&d.tag_name().name()))
    };
    has(choice, &["oleObj", "control", "contentPart"])
        && !has(choice, &["pic"])
        && has(spare, &["pic"])
        || has(choice, &["slicer"])
}

/// 断在半路的 XML：最后半个标签不要，没关的标签都关上。
pub fn completed(text: &str) -> Option<String> {
    let mut open: Vec<&str> = Vec::new();
    let mut at = 0;
    let mut end = 0;
    while let Some(lt) = memchr::memchr(b'<', &text.as_bytes()[at..]).map(|i| at + i) {
        let rest = &text[lt..];
        // 说明、原样的字里也有尖括号。
        let close = match rest {
            r if r.starts_with("<!--") => "-->",
            r if r.starts_with("<![CDATA[") => "]]>",
            r if r.starts_with("<?") => "?>",
            _ => ">",
        };
        end = lt;
        // 属性的值里可以有 `>`。
        let mut quote = None;
        let ends = |c: char| {
            match quote {
                Some(q) if c == q => quote = None,
                None if matches!(c, '"' | '\'') => quote = Some(c),
                None => return c == '>',
                _ => {}
            }
            false
        };
        let n = match close {
            ">" => rest.find(ends),
            c => rest.find(c),
        };
        let Some(n) = n else { break };
        let tag = &rest[1..n];
        if close == ">" && !tag.starts_with('!') {
            if tag.starts_with('/') {
                open.pop();
            } else if !tag.ends_with('/') {
                open.push(tag.split(|c: char| c.is_whitespace()).next()?);
            }
        }
        at = lt + n + close.len();
        end = text.len();
    }
    // 最后一个字也可能只有一半。
    let mut out = text[..end].trim_end_matches('\u{FFFD}').to_owned();
    // 字也可能断在 `&amp;` 中间。
    if let Some(i) = out.rfind('&')
        && !out[i..].contains([';', '>'])
    {
        out.truncate(i);
    }
    for name in open.iter().rev() {
        out.push_str("</");
        out.push_str(name);
        out.push('>');
    }
    (!open.is_empty()).then_some(out)
}

pub fn parse(text: &str) -> Option<El> {
    // 老格式开头写着是哪种文档（`<!DOCTYPE …>`），要认；自己定义的“实体”没有哪种文档用，
    // 却能让几百字节展开成几个 GB，不认。
    let options = roxmltree::ParsingOptions {
        allow_dtd: memchr::memmem::find(text.as_bytes(), b"<!ENTITY").is_none(),
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, options).ok()?;
    let mut v = Vec::new();
    grow(doc.root_element(), &mut v, 0);
    v.pop()
}

fn local(ns: Option<&str>, name: &str) -> Box<str> {
    match ns {
        Some(n) if n.ends_with("/relationships") => format!("r:{name}").into(),
        Some(n) if n.contains("/word/201") && n.ends_with("wordml") => format!("w14:{name}").into(),
        Some("http://openoffice.org/2010/draw") => format!("ooo:{name}").into(),
        _ => name.into(),
    }
}

fn grow(n: roxmltree::Node<'_, '_>, out: &mut Vec<El>, depth: usize) {
    if n.is_text() {
        out.push(El(Rc::new(Node {
            text: n.text().unwrap_or("").to_owned(),
            ..Node::default()
        })));
        return;
    }
    if !n.is_element() || depth > DEEPEST {
        return;
    }
    let tag = n.tag_name();
    if tag.name() == "AlternateContent" {
        let able = |c: &roxmltree::Node<'_, '_>| {
            c.tag_name().name() == "Choice"
                && c.attribute("Requires")
                    .is_some_and(|r| r.split_whitespace().all(|p| KNOWN.contains(&p)))
        };
        let spare = n.children().find(|c| c.tag_name().name() == "Fallback");
        let pick = n
            .children()
            .find(|c| able(c) && !better(c, spare.as_ref()))
            .or(spare);
        for k in pick
            .iter()
            .flat_map(|p| p.children())
            .filter(roxmltree::Node::is_element)
        {
            grow(k, out, depth + 1);
        }
        return;
    }
    let mut kids = Vec::new();
    let mut text = String::new();
    // 元素之间的空白不要，`<t> </t>` 这样只有空白的要。
    let mixed = n.children().any(|c| c.is_element());
    // 开放文档的段落里，两截字中间的空格是真的空格。
    let prose = tag
        .namespace()
        .is_some_and(|x| x.ends_with(":xmlns:text:1.0"))
        && matches!(tag.name(), "p" | "h" | "span" | "a")
        // Hangul 的一截字里夹着制表符、换行。
        || tag.name() == "t"
            && tag.namespace().is_some_and(|x| {
                x.ends_with("/paragraph") && (x.contains("hwpml") || x.contains("owpml"))
            })
        || tag.namespace() == Some("http://www.w3.org/TR/REC-html40")
        // 苹果 2009 版的段落。
        || tag.namespace() == Some("http://developer.apple.com/namespaces/sf")
            && matches!(tag.name(), "p" | "span" | "link");
    for k in n.children() {
        if k.is_text() {
            let t = k.text().unwrap_or("");
            if !mixed {
                text.push_str(t);
            } else if prose || !t.trim().is_empty() {
                grow(k, &mut kids, depth + 1);
            }
        } else {
            grow(k, &mut kids, depth + 1);
        }
    }
    out.push(El(Rc::new(Node {
        name: if tag
            .namespace()
            .is_some_and(|x| x.ends_with("/relationships"))
        {
            tag.name().into()
        } else {
            local(tag.namespace(), tag.name())
        },
        attrs: n
            .attributes()
            .map(|a| (local(a.namespace(), a.name()), a.value().into()))
            .collect(),
        kids,
        text,
    })));
}

/// 网页里的文字。
pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\0'..='\x08' | '\x0B' | '\x0C' | '\x0E'..='\x1F' => {}
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 从哪儿断开都读得出来，读到的是原来的前一截。
    #[test]
    fn a_part_cut_anywhere_is_read_as_far_as_it_goes() {
        let x = "<?xml version=\"1.0\"?><!-- <a> --><w:d xmlns:w=\"u\"><w:p a=\"1 > 2/\"><w:t>one &amp; two</w:t></w:p><w:br/><w:p><w:t><![CDATA[x<y]]>三</w:t></w:p></w:d>";
        let root = x.find("<w:p ").unwrap();
        let whole = parse(x).unwrap().words();
        let mut last = 0;
        for n in (root..x.len()).filter(|n| x.is_char_boundary(*n)) {
            let c = completed(&x[..n]).unwrap();
            let e = parse(&c).unwrap_or_else(|| panic!("{c}"));
            let words = e.words();
            assert!(whole.starts_with(words.trim_end()), "{words:?}");
            assert!(words.len() + 4 >= last, "{words:?}");
            last = words.len();
        }
        assert!(last > 10);
        assert_eq!(completed("没有标签"), None);
    }

    /// 没下载完的文档：后面的零件没了，正在写的那个只有一截。
    #[test]
    fn a_document_cut_short_keeps_its_beginning() {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let how = zip::write::SimpleFileOptions::default();
        let body: String = (0..5000)
            .map(|i| format!("<p>第 {i} 段，{}</p>", i * i))
            .collect();
        for (name, text) in [
            ("_rels/.rels", "<r/>".to_owned()),
            ("word/document.xml", format!("<d>{body}</d>")),
            ("word/styles.xml", "<s/>".to_owned()),
        ] {
            z.start_file(name, how).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        let whole = z.finish().unwrap().into_inner();
        let pkg = Package::open(whole[..whole.len() / 2].to_vec()).unwrap();
        let d = pkg.xml("word/document.xml").unwrap();
        let n = d.kids.len();
        assert!((1000..5000).contains(&n), "{n}");
        assert_eq!(d.kids[999].words(), "第 999 段，998001");
        assert!(!pkg.has("word/styles.xml"));
        assert_eq!(pkg.damaged(), 0);
    }

    #[test]
    fn picks_what_it_understands() {
        let x = r#"<r xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
            <mc:AlternateContent><mc:Choice Requires="wps"><a r:id="1" id="2"/></mc:Choice><mc:Fallback><b/></mc:Fallback></mc:AlternateContent>
            <mc:AlternateContent><mc:Choice Requires="cx9"><c/></mc:Choice><mc:Fallback><d><e val="0"/></d></mc:Fallback></mc:AlternateContent>
            <t> </t></r>"#;
        let e = parse(x).unwrap();
        assert_eq!(
            e.kids.iter().map(|k| &*k.name).collect::<Vec<_>>(),
            ["a", "d", "t"]
        );
        assert_eq!(
            (e.kids[0].at("r:id"), e.kids[0].at("id")),
            (Some("1"), Some("2"))
        );
        assert_eq!(e.kids[1].on("e"), Some(false));
        assert_eq!(e.words(), " ");
    }

    #[test]
    fn paths_between_parts() {
        assert_eq!(join("ppt/slides", "../media/a.png"), "ppt/media/a.png");
        assert_eq!(join("word", "/customXml/item1.xml"), "customXml/item1.xml");
    }
}
