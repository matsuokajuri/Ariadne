//! Windows 帮助（.hlp，WinHelp）：早年软件的说明书，3.0 到 4.0 编的都读。
//!
//! 换成一本电子书：有标题的主题各是一章，没有标题的（弹出的小注解）接在前一章后面。
//! 目录写在旁边的 `.cnt` 里，没有就用各主题的标题。

mod picture;
mod store;
mod topic;

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;

use ariadne_lang::tf;
use encoding_rs::Encoding;
use specular_core::Source;
use specular_decode::{Result, Session};
use specular_epub::{Builder, Toc};
use specular_textdoc::Charset;

use self::picture::Picture;
use self::store::{Store, hash, leaves, line, u16_at, u32_at};
use self::topic::{Column, Link, Look, Para, Part, Run, Side, Topic, Which};
use crate::office::draw::dingbats;
use crate::office::xml::escape;
use crate::{coding, remarks};

/// 一章里最多接这么多字，再接就太长了。
const CHAPTER: usize = 100_000;

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(&[0x3F, 0x5F, 3, 0]) && b.len() > 16
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let made = Desk::new(source).and_then(|d| d.bind(source.path()));
    let (book, mut told, set) = made.ok_or_else(crate::broken)?;
    let session = crate::book::made(book, source)?;
    told.extend(remarks::of(&*session));
    remarks::put(session.source(), told);
    coding::note(session.source(), source, set.name());
    Ok(session)
}

struct Font {
    name: String,
    /// 几点。
    size: f64,
    css: String,
    symbol: bool,
}

/// 哪个主题、它的第几条正文。
type Place = (usize, usize);

struct Desk<'a> {
    store: Store<'a>,
    title: Vec<u8>,
    /// 写明了的目录文件。
    list: Vec<u8>,
    /// 从哪个主题看起。
    first: u32,
    set: Charset,
    old: bool,
    fonts: Vec<Font>,
    /// 长度的一个单位是正文字号的多少。
    unit: f64,
    /// 正文是哪种字、多大（点）。
    usual: Option<usize>,
    base: f64,
    topics: Vec<Topic>,
    torn: bool,
    /// 名字算出来的数、程序用的编号，各指到哪儿。
    names: HashMap<u32, u32>,
    numbers: HashMap<u32, u32>,
    /// 相关主题的词。
    words: [HashMap<String, Vec<u32>>; 2],
}

impl<'a> Desk<'a> {
    fn new(source: &'a Source) -> Option<Desk<'a>> {
        let store = Store::open(source.bytes())?;
        let system = store.file("SYSTEM")?;
        if u16_at(system, 0)? != 0x036C {
            return None;
        }
        let (minor, flags) = (u16_at(system, 2)?, u16_at(system, 10)?);
        let old = minor <= 16;
        let (topics, torn) = topic::read(&store, minor, flags)?;
        let mut d = Desk {
            title: Vec::new(),
            list: Vec::new(),
            first: 0,
            set: Charset::Legacy(encoding_rs::WINDOWS_1252),
            old,
            fonts: Vec::new(),
            unit: 0.05,
            usual: None,
            base: 10.0,
            topics,
            torn,
            names: HashMap::new(),
            numbers: HashMap::new(),
            words: Default::default(),
            store,
        };
        let mut known = None;
        if old {
            d.title = line(system.get(12..)?).to_vec();
        } else {
            let mut own = &system[12..];
            while let (Some(kind), Some(n)) = (u16_at(own, 0), u16_at(own, 2)) {
                let end = own.len().min(4 + usize::from(n));
                let e = &own[4.min(end)..end];
                match kind {
                    1 => d.title = line(e).to_vec(),
                    3 => d.first = u32_at(e, 0).unwrap_or(0),
                    // 语言写在最后两个字节；写明的字符集更准。
                    9 if known.is_none() => {
                        let lang = u16_at(e, 8).filter(|l| *l != 0);
                        known = lang.map(|l| crate::chm::encoding_of(u32::from(l)));
                    }
                    10 => d.list = line(e).to_vec(),
                    11 => known = e.first().and_then(|c| of_windows(*c)).or(known),
                    _ => {}
                }
                own = &own[end..];
            }
        }
        d.set = coding::picked(source)
            .or(known.map(Charset::Legacy))
            .unwrap_or_else(|| d.guess());
        d.read_fonts();
        d.read_places();
        Some(d)
    }

    /// 没写明字符集的，看全部的字像哪一种。
    fn guess(&self) -> Charset {
        let mut all = Vec::new();
        for t in &self.topics {
            all.extend(&t.title);
            all.push(b'\n');
            for r in t
                .parts
                .iter()
                .flat_map(|p| &p.paras)
                .flat_map(|p| &p.1.runs)
            {
                if let Run::Text { text, .. } = r {
                    all.extend(text);
                    all.push(b'\n');
                }
            }
            if all.len() > 1 << 20 {
                break;
            }
        }
        let usual = Charset::Legacy(encoding_rs::WINDOWS_1252);
        // 英文、西欧文字里带音标的字母很少，少到这样就猜不准，也用不着猜。
        let high = all.iter().filter(|c| **c >= 0x80).count();
        if high * 30 < all.len() {
            return usual;
        }
        let sample = specular_textdoc::encoding::sample(&all);
        specular_textdoc::encoding::detect(&sample, false, None).map_or(usual, |d| d.charset)
    }

    fn text(&self, b: &[u8]) -> String {
        let t = self.set.decode(b);
        t.chars().filter(|c| !c.is_control()).collect()
    }

    fn read_fonts(&mut self) -> Option<()> {
        let b = self.store.file("FONT")?;
        let v = |i: usize| u16_at(b, i).map(usize::from);
        let (names, n, names_at, at) = (v(0)?, v(2)?, v(4)?, v(6)?);
        let each = at.checked_sub(names_at)? / names.max(1);
        // 后来的多几个表头，每种字的描述也长。
        let (size, new) = match names_at {
            16.. => (42, 2),
            12.. => (42, 1),
            _ => (11, 0),
        };
        if new == 0 {
            self.unit = 0.5;
        }
        for i in 0..n {
            let Some(d) = b.get(at + i * size..at + (i + 1) * size) else {
                break;
            };
            let (name, points, family, marks, ink) = if new == 0 {
                let ink = [d[5], d[6], d[7]];
                (3, f64::from(d[1]) / 2.0, d[2], d[0], ink)
            } else {
                // 两种新的差两个字节。
                let k = if new == 1 { 0 } else { 2 };
                let tall = f64::from(u32_at(d, 14 - k)? as i32).abs() / 20.0;
                let bold = u8::from(u16_at(d, 30 - k)? > 550);
                let on = |i: usize, bit: u8| u8::from(d[i - k] != 0) << bit;
                let marks = bold | on(34, 1) | on(35, 2) | on(36, 3) | on(37, 4) | on(38, 5);
                // 换成和老的一样的次序。
                let family = match d[41 - k] >> 4 {
                    3 => 1,
                    1 => 2,
                    v => v,
                };
                let ink = if new == 1 {
                    [d[3], d[4], d[5]]
                } else {
                    [d[6], d[7], d[8]]
                };
                (new % 2, tall, family, marks, ink)
            };
            let index = usize::from(u16_at(d, name)?);
            let own = b.get(names_at + index * each..).filter(|_| index < names);
            let name = self.text(line(own.map_or(&[][..], |o| &o[..each.min(o.len())])));
            let name = name.split(',').next().unwrap_or("").trim().to_owned();
            let symbol = ["Symbol", "Wingdings", "Webdings", "Marlett"]
                .iter()
                .any(|s| name.starts_with(s));
            let css = face(&name, family, marks, ink);
            self.fonts.push(Font {
                name,
                size: points,
                css,
                symbol,
            });
        }
        // 用得最多的就是正文的字体。
        let mut used: HashMap<usize, usize> = HashMap::new();
        for r in self.topics.iter().flat_map(|t| &t.parts) {
            for r in r.paras.iter().flat_map(|p| &p.1.runs) {
                if let Run::Text {
                    text,
                    font: Some(f),
                    ..
                } = r
                    && usize::from(*f) < self.fonts.len()
                {
                    *used.entry(usize::from(*f)).or_default() += text.len();
                }
            }
        }
        let most = used.into_iter().max_by_key(|u| (u.1, u.0));
        self.usual = most.map(|m| m.0);
        let size = self.usual.map(|f| self.fonts[f].size);
        self.base = size.filter(|s| *s >= 4.0).unwrap_or(10.0);
        self.unit /= self.base;
        Some(())
    }

    fn read_places(&mut self) {
        if self.old {
            // 3.0 的链接写的是主题的编号。
            let map = self.store.file("TOMAP").unwrap_or(&[]);
            let all = map.as_chunks::<4>().0.iter();
            let all = all.map(|c| u32::from_le_bytes(*c)).enumerate();
            self.names = all.map(|(i, at)| (i as u32, at)).collect();
        } else if let Some(tree) = self.store.file("CONTEXT") {
            leaves(tree, |e| {
                self.names.insert(u32_at(e, 0)?, u32_at(e, 4)?);
                Some(8)
            });
        }
        if let Some(b) = self.store.file("CTXOMAP") {
            for c in b.get(2..).unwrap_or(&[]).as_chunks::<8>().0 {
                if let (Some(n), Some(to)) = (u32_at(c, 0), u32_at(c, 4)) {
                    self.numbers.insert(n, to);
                }
            }
        }
        for (i, letter) in ["K", "A"].into_iter().enumerate() {
            let tree = self.store.file(&format!("{letter}WBTREE"));
            let data = self.store.file(&format!("{letter}WDATA"));
            let (Some(tree), Some(data)) = (tree, data) else {
                continue;
            };
            let mut all: HashMap<String, Vec<u32>> = HashMap::new();
            leaves(tree, |e| {
                let word = line(e);
                let n = usize::from(u16_at(e, word.len() + 1)?);
                let at = u32_at(e, word.len() + 3)? as usize;
                let to = (0..n).map_while(|k| u32_at(data, at + 4 * k)).collect();
                all.insert(self.text(word).to_lowercase(), to);
                Some(word.len() + 7)
            });
            self.words[i] = all;
        }
    }

    /// 一个位置落在哪个主题的哪一条里。
    fn locate(&self, to: u32) -> Option<Place> {
        if self.old {
            let i = self.topics.iter().position(|t| t.pos == to)?;
            return Some((i, 0));
        }
        let i = self.topics.partition_point(|t| t.offset <= to);
        let i = i.checked_sub(1)?;
        let part = self.topics[i].parts.partition_point(|p| p.offset <= to);
        Some((i, part.saturating_sub(1)))
    }

    /// 链接去哪儿；相关主题的可以有好几处。
    fn find(&self, link: &Link, here: &str) -> Vec<Place> {
        let one = |to: Option<u32>| to.and_then(|v| self.locate(v)).into_iter().collect();
        match link {
            Link::Away => Vec::new(),
            Link::Hash(h) => one(self.names.get(h).copied()),
            Link::Macro(m) => {
                let Some((name, args)) = call(&self.text(m)) else {
                    return Vec::new();
                };
                let own = |file: &str| {
                    let file = file.split('>').next().unwrap_or("").trim().to_lowercase();
                    file.is_empty() || file.strip_suffix(".hlp").unwrap_or(&file) == here
                };
                // 文件名可以不写。
                let (file, to) = match &args[..] {
                    [a, b, ..] => (a.as_str(), b.as_str()),
                    [a] => ("", a.as_str()),
                    [] => ("", ""),
                };
                let number = || {
                    let hex = to.strip_prefix("0x").map(|h| u32::from_str_radix(h, 16));
                    hex.unwrap_or_else(|| to.parse()).ok()
                };
                match name.as_str() {
                    _ if !own(file)
                        && !name.ends_with("link")
                        && !matches!(&*name, "al" | "kl") =>
                    {
                        Vec::new()
                    }
                    "ji" | "jumpid" | "pi" | "popupid" => {
                        let (enc, _, _) = match self.set {
                            Charset::Legacy(e) => e.encode(to),
                            _ => encoding_rs::WINDOWS_1252.encode(to),
                        };
                        one(self.names.get(&hash(&enc)).copied())
                    }
                    "jh" | "jumphash" | "ph" | "popuphash" => {
                        one(number().and_then(|n| self.names.get(&n).copied()))
                    }
                    "jc" | "jumpcontext" | "pc" | "popupcontext" => {
                        one(number().and_then(|n| self.numbers.get(&n).copied()))
                    }
                    "contents" | "jumpcontents" => one(Some(self.first)),
                    "al" | "alink" | "kl" | "klink" | "jk" | "jumpkeyword" => {
                        let keys = &self.words[usize::from(name.starts_with('a'))];
                        let key = if name.starts_with('j') {
                            to
                        } else {
                            args.first().map_or("", |a| a)
                        };
                        let found = key
                            .split(';')
                            .filter_map(|k| keys.get(&k.trim().to_lowercase()));
                        let all: BTreeSet<Place> =
                            found.flatten().filter_map(|v| self.locate(*v)).collect();
                        all.into_iter().collect()
                    }
                    _ => Vec::new(),
                }
            }
        }
    }

    fn name_of(&self, topic: usize) -> String {
        self.text(&self.topics[topic].title).trim().to_owned()
    }

    fn bind(self, path: &Path) -> Option<(Vec<u8>, Vec<String>, Charset)> {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let here = stem.to_lowercase();
        let list = self.contents(path, &here);

        // 哪几条正文有链接指过来。
        let mut marks: BTreeSet<Place> = BTreeSet::new();
        let mut pictures: HashMap<u16, Option<Picture>> = HashMap::new();
        let runs = self.topics.iter().flat_map(|t| &t.parts);
        for r in runs.flat_map(|p| &p.paras).flat_map(|p| &p.1.runs) {
            match r {
                Run::Text { link: Some(l), .. } => marks.extend(self.find(l, &here)),
                Run::Object(o, _) => marks.extend(self.find(&button(o).1, &here)),
                Run::Picture { which, link, .. } => {
                    marks.extend(link.iter().flat_map(|l| self.find(l, &here)));
                    if let Which::Number(n) = which {
                        let read = || picture::read(self.store.file(&format!("bm{n}"))?);
                        let p = pictures.entry(*n).or_insert_with(read);
                        let spots = p.iter().flat_map(|p| &p.spots);
                        marks.extend(spots.flat_map(|s| self.find(&s.link, &here)));
                    }
                }
                _ => {}
            }
        }

        // 目录里有的按目录的次序，其余的照文件里的。
        let mut order: Vec<usize> = Vec::new();
        let mut seen = vec![false; self.topics.len()];
        let mut chapters: Vec<Vec<usize>> = Vec::new();
        for (_, to, _) in &list {
            if let Some((t, _)) = to
                && !std::mem::replace(&mut seen[*t], true)
            {
                order.push(*t);
            }
        }
        order.extend((0..seen.len()).filter(|i| !seen[*i]));
        let mut long = 0;
        for (i, &t) in order.iter().enumerate() {
            let named = !self.topics[t].title.is_empty() || seen[t];
            // 小注解在文件里挨着用它的那个主题。
            let follows = i > 0 && !named && long < CHAPTER;
            if !follows {
                chapters.push(Vec::new());
                long = 0;
            }
            let parts = self.topics[t].parts.iter().flat_map(|p| &p.paras);
            long += parts.map(|p| p.1.runs.len() * 40).sum::<usize>();
            chapters.last_mut()?.push(t);
        }
        let mut home = vec![0; self.topics.len()];
        for (i, c) in chapters.iter().enumerate() {
            for t in c {
                home[*t] = i;
            }
        }

        let mut p = Press {
            d: &self,
            here: &here,
            home: &home,
            marks: &marks,
            pictures: &pictures,
            made: HashMap::new(),
            images: Vec::new(),
            lost: 0,
            objects: 0,
        };
        let title = Some(self.text(&self.title)).filter(|t| !t.trim().is_empty());
        let title = title.unwrap_or_else(|| stem.into_owned());
        let mut book = Builder::default();
        book.meta.title.clone_from(&title);
        let mut css = String::from(
            "body{white-space:pre-wrap}p{margin:0}td{vertical-align:top}table{border-collapse:collapse}\
             .t{display:inline-block;text-indent:0}.k{position:relative;display:inline-block;text-indent:0}\
             .k a{position:absolute}img{max-width:100%}",
        );
        if let Some(f) = self.usual {
            let name = self.fonts[f].css.split_inclusive(';').next().unwrap_or("");
            let _ = write!(css, "body{{{name}}}");
        }
        for (i, f) in self.fonts.iter().enumerate() {
            let _ = write!(css, ".f{i}{{{}", f.css);
            let k = f.size / self.base;
            if f.size > 0.0 && (k - 1.0).abs() > 0.02 {
                let _ = write!(css, "font-size:{k:.2}em;");
            }
            css.push('}');
        }
        for (i, chapter) in chapters.iter().enumerate() {
            let mut body = String::new();
            for (k, &t) in chapter.iter().enumerate() {
                if k > 0 {
                    body.push_str("<hr/>");
                }
                p.topic(t, &mut body);
            }
            let page = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\">\
                 <head><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>\
                 </head><body>{body}</body></html>",
                escape(&title)
            );
            let name = format!("s{i}.xhtml");
            book.add(&name, "application/xhtml+xml", page.into_bytes(), true)
                .ok()?;
        }
        book.toc = if list.iter().any(|l| l.1.is_some()) {
            // 只有标题的，指到它下面第一个有页的。
            let mut next = String::new();
            let all = list.into_iter().rev().filter_map(|(title, to, depth)| {
                if let Some(to) = to {
                    next = p.address(to);
                }
                let href = next.clone();
                (!href.is_empty()).then_some(Toc { title, href, depth })
            });
            let mut all: Vec<Toc> = all.collect();
            all.reverse();
            all
        } else {
            let named = order.iter().filter(|t| !self.topics[**t].title.is_empty());
            named
                .map(|t| Toc {
                    title: self.name_of(*t),
                    href: p.address((*t, 0)),
                    depth: 0,
                })
                .collect()
        };
        for (i, b) in std::mem::take(&mut p.images).into_iter().enumerate() {
            book.add(&format!("images/{i}.png"), "image/png", b, false)
                .ok()?;
        }
        book.add("style.css", "text/css", css.into_bytes(), false)
            .ok()?;
        let mut told = Vec::new();
        if self.torn {
            told.push(crate::ended().to_owned());
        }
        if p.lost > 0 {
            told.push(tf!("{n} 张图片未显示", n = p.lost));
        }
        if p.objects > 0 {
            told.push(tf!("{n} 个嵌入对象未显示", n = p.objects));
        }
        Some((book.finish(), told, self.set))
    }

    /// 旁边的目录文件：每行一个层次、一个标题、去哪儿。
    fn contents(&self, path: &Path, here: &str) -> Vec<(String, Option<Place>, u32)> {
        let read = |name: String| {
            let plain = !name.is_empty() && !name.contains(['/', '\\', ':', '\0']);
            let own = path
                .parent()
                .filter(|_| plain && path.is_file())?
                .join(name);
            let long = std::fs::metadata(&own).ok()?.len();
            std::fs::read(own).ok().filter(|_| long < 4 << 20)
        };
        let named = read(self.text(&self.list));
        let Some(b) = named.or_else(|| read(format!("{here}.cnt"))) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for l in self.set.decode(&b).lines() {
            let l = l.trim();
            let digits = l.len() - l.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let Ok(depth) = l[..digits].parse::<u32>() else {
                continue;
            };
            let own = l[digits..].trim().replace("\\=", "\u{1}");
            let (title, to) = own
                .split_once('=')
                .map_or((&*own, None), |(a, b)| (a, Some(b)));
            let to = to.and_then(|to| {
                if let Some(m) = to.strip_prefix('!') {
                    let link = Link::Macro(m.as_bytes().to_vec());
                    return self.find(&link, here).first().copied();
                }
                let to = to.split('>').next().unwrap_or("");
                let (name, file) = to.split_once('@').unwrap_or((to, ""));
                let file = file.trim().to_lowercase();
                let same = file.is_empty() || file.trim_end_matches(".hlp") == here;
                let to = self.names.get(&hash(name.trim().as_bytes()));
                to.filter(|_| same).and_then(|v| self.locate(*v))
            });
            let title = title.trim().replace('\u{1}', "=");
            out.push((title, to, depth.saturating_sub(1).min(8)));
        }
        out
    }
}

/// 一边排一边记的。
struct Press<'d, 'a> {
    d: &'d Desk<'a>,
    here: &'d str,
    home: &'d [usize],
    marks: &'d BTreeSet<Place>,
    pictures: &'d HashMap<u16, Option<Picture>>,
    /// 用过的图片：第几张。
    made: HashMap<u16, usize>,
    images: Vec<Vec<u8>>,
    lost: usize,
    objects: usize,
}

impl Press<'_, '_> {
    fn address(&self, (t, part): Place) -> String {
        let page = self.home[t];
        if part == 0 {
            format!("s{page}.xhtml#t{t}")
        } else {
            format!("s{page}.xhtml#p{t}-{part}")
        }
    }

    fn topic(&mut self, t: usize, out: &mut String) {
        let topic = &self.d.topics[t];
        let _ = write!(out, "<div id=\"t{t}\">");
        let name = self.d.name_of(t);
        // 标题多半在正文开头又写了一遍。
        let squeeze = |s: &str| s.split_whitespace().collect::<String>();
        let runs = topic.parts.iter().flat_map(|p| &p.paras).take(4);
        let head: String = runs
            .flat_map(|p| &p.1.runs)
            .map(|r| match r {
                Run::Text { text, .. } => self.d.text(text),
                _ => String::new(),
            })
            .collect();
        if !name.is_empty() && !squeeze(&head).contains(&squeeze(&name)) {
            let _ = write!(out, "<h2>{}</h2>", escape(&name));
        }
        let mut open: Option<&[Column]> = None;
        for (i, p) in topic.parts.iter().enumerate() {
            let columns = (!p.columns.is_empty()).then_some(&p.columns[..]);
            if open.is_some() && open != columns {
                out.push_str("</table>");
                open = None;
            }
            let id = if i > 0 && self.marks.contains(&(t, i)) {
                format!(" id=\"p{t}-{i}\"")
            } else {
                String::new()
            };
            if let Some(c) = columns {
                if open.is_none() {
                    out.push_str(if p.loose {
                        "<table style=\"width:100%\">"
                    } else {
                        "<table>"
                    });
                    open = columns;
                }
                self.row(p, c, &id, out);
                continue;
            }
            if !id.is_empty() {
                let _ = write!(out, "<div{id}>");
            }
            for (_, para) in &p.paras {
                self.para(para, out);
            }
            if !id.is_empty() {
                out.push_str("</div>");
            }
        }
        if open.is_some() {
            out.push_str("</table>");
        }
        out.push_str("</div>");
    }

    fn row(&mut self, p: &Part, columns: &[Column], id: &str, out: &mut String) {
        let _ = write!(out, "<tr{id}>");
        let whole: f64 = columns
            .iter()
            .map(|c| f64::from(c.gap) + f64::from(c.width))
            .sum();
        for (i, c) in columns.iter().enumerate() {
            let (gap, width) = (f64::from(c.gap), f64::from(c.width));
            if p.loose {
                let k = 100.0 / whole.max(1.0);
                let _ = write!(out, "<td style=\"width:{:.1}%", (gap + width) * k);
            } else {
                let _ = write!(out, "<td style=\"width:{:.2}em", width * self.d.unit);
            }
            let gap = if p.loose { 0.5 } else { gap * self.d.unit };
            let _ = write!(
                out,
                ";padding-left:{:.2}em\">",
                if i == 0 && p.loose { 0.0 } else { gap }
            );
            for (_, para) in p.paras.iter().filter(|x| x.0 == i) {
                self.para(para, out);
            }
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }

    fn para(&mut self, p: &Para, out: &mut String) {
        let em = |v: i32| f64::from(v) * self.d.unit;
        let l = &p.look;
        let _ = write!(out, "<p style=\"{}\">", style(l, self.d.unit));
        let mut stops = l.tabs.clone();
        // 悬挂缩进的那一格本身也停。
        if l.first < 0 {
            stops.push((l.left, Side::Left));
        }
        stops.sort_by_key(|s| s.0);
        let step = 36.0 / self.d.base;
        let mut at = em(l.left + l.first);
        let mut own = String::new();
        let mut wide = 0.0;
        for r in &p.runs {
            match r {
                Run::Tab => {
                    // 前面的字占到下一个停靠的位置；字有多宽只能估计。
                    let end = at + wide;
                    let next = stops.iter().map(|s| em(s.0)).find(|s| *s > end + 0.1);
                    let next = next.unwrap_or(((end + 0.1) / step).ceil() * step);
                    let _ = write!(
                        out,
                        "<span class=\"t\" style=\"min-width:{:.2}em\">{own}\u{2002}</span>",
                        next - at
                    );
                    at = next;
                    wide = 0.0;
                    own.clear();
                }
                Run::Break => {
                    out.push_str(&own);
                    out.push_str("<br/>");
                    own.clear();
                    at = em(l.left);
                    wide = 0.0;
                }
                Run::Space => {
                    own.push('\u{A0}');
                    wide += 0.3;
                }
                Run::Text { text, font, link } => {
                    wide += self.words(text, *font, link.as_ref(), &mut own);
                }
                Run::Object(o, font) => {
                    let (label, link) = button(o);
                    if label.is_empty() {
                        self.objects += 1;
                    } else {
                        wide += self.words(label, *font, Some(&link), &mut own);
                    }
                }
                Run::Picture { which, side, link } => {
                    self.picture(which, *side, link.as_ref(), &mut own);
                }
            }
        }
        out.push_str(&own);
        // 空的一段也占一行。
        if p.runs.is_empty() {
            out.push_str("<br/>");
        }
        out.push_str("</p>");
    }

    /// 一串字；返回大约多宽。
    fn words(&self, b: &[u8], font: Option<u16>, link: Option<&Link>, out: &mut String) -> f64 {
        let font = font.map(usize::from).filter(|f| *f < self.d.fonts.len());
        let f = font.map(|f| &self.d.fonts[f]);
        let text = match f {
            Some(f) if f.symbol => b.iter().map(|c| symbol(&f.name, *c)).collect(),
            Some(f) => dingbats(&f.name, &self.d.text(b)),
            None => self.d.text(b),
        };
        let to = link.map_or_else(Vec::new, |l| self.d.find(l, self.here));
        if let [one] = to[..] {
            let _ = write!(out, "<a href=\"{}\">", self.address(one));
        }
        match font {
            Some(f) => {
                let _ = write!(out, "<span class=\"f{f}\">{}</span>", escape(&text));
            }
            None => out.push_str(&escape(&text)),
        }
        match to.len() {
            0 => {}
            1 => out.push_str("</a>"),
            // 相关主题有好几个：都列出来。
            _ => {
                let named = to.iter().map(|p| (self.d.name_of(p.0), p));
                for (i, (name, p)) in named.filter(|n| !n.0.is_empty()).enumerate() {
                    out.push_str(if i == 0 { ": " } else { " · " });
                    let _ = write!(
                        out,
                        "<a href=\"{}\">{}</a>",
                        self.address(*p),
                        escape(&name)
                    );
                }
            }
        }
        let k = f.map_or(1.0, |f| f.size / self.d.base);
        let each = |c: char| if c < '\u{2E80}' { 0.5 } else { 1.0 };
        text.chars().map(each).sum::<f64>() * k
    }

    fn picture(
        &mut self,
        which: &Which,
        side: Option<Side>,
        link: Option<&Link>,
        out: &mut String,
    ) {
        let own;
        let (p, number) = match which {
            Which::Number(n) => (self.pictures.get(n).and_then(Option::as_ref), Some(*n)),
            Which::Own(b) => {
                own = picture::read(b);
                (own.as_ref(), None)
            }
        };
        let Some(p) = p else {
            self.lost += 1;
            return;
        };
        let at = match number.and_then(|n| self.made.get(&n)) {
            Some(i) => *i,
            None => {
                self.images.push(p.png.clone());
                let i = self.images.len() - 1;
                if let Some(n) = number {
                    self.made.insert(n, i);
                }
                i
            }
        };
        let float = match side {
            Some(Side::Right) => "float:right;margin-left:.5em;",
            Some(_) => "float:left;margin-right:.5em;",
            None => "",
        };
        let wide = p.size.0 * 0.75 / self.d.base;
        let to = link.and_then(|l| self.d.find(l, self.here).first().copied());
        if let Some(to) = to {
            let _ = write!(out, "<a href=\"{}\">", self.address(to));
        }
        let spots: Vec<(&[f64; 4], Place)> = p
            .spots
            .iter()
            .filter_map(|s| Some((&s.at, *self.d.find(&s.link, self.here).first()?)))
            .collect();
        if spots.is_empty() {
            let _ = write!(
                out,
                "<img src=\"images/{at}.png\" alt=\"\" style=\"{float}width:{wide:.2}em\"/>"
            );
        } else {
            let _ = write!(
                out,
                "<span class=\"k\" style=\"{float}width:{wide:.2}em\">\
                 <img src=\"images/{at}.png\" alt=\"\" style=\"width:{wide:.2}em\"/>"
            );
            for ([x, y, w, h], to) in spots {
                let _ = write!(
                    out,
                    "<a href=\"{}\" style=\"left:{:.2}%;top:{:.2}%;width:{:.2}%;height:{:.2}%\"></a>",
                    self.address(to),
                    x * 100.0,
                    y * 100.0,
                    w * 100.0,
                    h * 100.0
                );
            }
            out.push_str("</span>");
        }
        if to.is_some() {
            out.push_str("</a>");
        }
    }
}

fn style(l: &Look, unit: f64) -> String {
    let em = |v: i32| f64::from(v) * unit;
    let mut s = String::new();
    let mut put = |name: &str, v: f64| {
        if v.abs() > 0.01 {
            let _ = write!(s, "{name}:{v:.2}em;");
        }
    };
    put("margin-top", em(l.above));
    put("margin-bottom", em(l.below));
    put("margin-left", em(l.left));
    put("margin-right", em(l.right));
    put("text-indent", em(l.first));
    // 负的是正好这么高，正的是至少这么高。
    let line = em(l.line);
    if line < 0.0 || line > 1.3 {
        put("line-height", line.abs());
    }
    match l.side {
        Side::Left => {}
        Side::Center => s.push_str("text-align:center;"),
        Side::Right => s.push_str("text-align:right;"),
    }
    if l.whole {
        s.push_str("white-space:pre;");
    }
    let kind = if l.frame & 0x40 != 0 {
        "3px double"
    } else {
        "1px solid"
    };
    let kind = if l.frame & 0x20 != 0 {
        "2px solid"
    } else {
        kind
    };
    for (bit, side) in [(2, "top"), (4, "left"), (8, "bottom"), (16, "right")] {
        if l.frame & (1 | bit) != 0 {
            let _ = write!(s, "border-{side}:{kind};");
        }
    }
    s
}

/// 按钮：标签和按下去做什么；别的对象没有标签。
fn button(b: &[u8]) -> (&[u8], Link) {
    let own = b.strip_prefix(b"!").and_then(|b| {
        let i = memchr::memchr(b',', b)?;
        Some((b[..i].trim_ascii(), Link::Macro(b[i + 1..].to_vec())))
    });
    own.unwrap_or((&[], Link::Away))
}

/// 宏：名字（小写）和参数，只看第一个。引号有两种：`"…"` 和 `` `…' ``。
fn call(text: &str) -> Option<(String, Vec<String>)> {
    let (name, rest) = text.split_once('(')?;
    let mut args = vec![String::new()];
    let (mut quote, mut deep) = (None, 0);
    for c in rest.chars() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => args.last_mut()?.push(c),
            (None, '"') => quote = Some('"'),
            (None, '`') => quote = Some('\''),
            (None, ',') if deep == 0 => args.push(String::new()),
            (None, ')') if deep == 0 => break,
            (None, _) => {
                deep += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                args.last_mut()?.push(c);
            }
        }
    }
    let args = args.into_iter().map(|a| a.trim().to_owned()).collect();
    Some((name.trim().to_lowercase(), args))
}

fn face(name: &str, family: u8, marks: u8, [r, g, b]: [u8; 3]) -> String {
    // 早年的点阵字体，浏览器不认。
    let now = match name {
        "MS Sans Serif" | "Helv" => "Microsoft Sans Serif",
        "MS Serif" | "Tms Rmn" => "Times New Roman",
        "Courier" => "Courier New",
        "System" => "Arial",
        n => n,
    };
    let kind = match family {
        1 => "monospace",
        2 => "serif",
        4 => "cursive",
        _ => "sans-serif",
    };
    let mut s = String::from("font-family:");
    if !now.is_empty() {
        let _ = write!(
            s,
            "'{}',",
            now.replace(['\'', '\\', '<', '&', '}', ';'], "")
        );
    }
    let _ = write!(s, "{kind};");
    if marks & 1 != 0 || name == "System" {
        s.push_str("font-weight:bold;");
    }
    if marks & 2 != 0 {
        s.push_str("font-style:italic;");
    }
    match (marks & 0x14 != 0, marks & 8 != 0) {
        (true, true) => s.push_str("text-decoration:underline line-through;"),
        (true, false) => s.push_str("text-decoration:underline;"),
        (false, true) => s.push_str("text-decoration:line-through;"),
        _ => {}
    }
    if marks & 0x20 != 0 {
        s.push_str("font-variant:small-caps;");
    }
    // (1, 1, 0) 是“没有指定颜色”。
    if u32::from(r) + u32::from(g) + u32::from(b) > 3 {
        let _ = write!(s, "color:#{r:02x}{g:02x}{b:02x};");
    }
    s
}

/// 符号字体的一个字：常见的项目符号换成通用的，别的放在私用区，由字体来画。
fn symbol(font: &str, c: u8) -> char {
    match (font.starts_with("Symbol"), font.starts_with("Wingdings"), c) {
        (_, _, 0..=0x20) => ' ',
        (true, _, 0xB7) => '•',
        (_, true, b'l') => '●',
        (_, true, b'n') => '■',
        (_, true, 0xA7) => '▪',
        (_, true, 0xD8) => '➢',
        (_, true, 0xE0) => '→',
        (_, true, 0xFC) => '✓',
        _ => char::from_u32(0xF000 + u32::from(c)).unwrap_or(' '),
    }
}

/// Windows 的字符集编号；没有说明的返回 `None`。
fn of_windows(c: u8) -> Option<&'static Encoding> {
    use encoding_rs::*;
    Some(match c {
        128 => SHIFT_JIS,
        129 => EUC_KR,
        134 => GBK,
        136 => BIG5,
        161 => WINDOWS_1253,
        162 => WINDOWS_1254,
        163 => WINDOWS_1258,
        177 => WINDOWS_1255,
        178 => WINDOWS_1256,
        186 => WINDOWS_1257,
        204 => WINDOWS_1251,
        222 => WINDOWS_874,
        238 => WINDOWS_1250,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
