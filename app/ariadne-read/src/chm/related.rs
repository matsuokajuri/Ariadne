//! 帮助控件（HHCtrl）：页面里“相关项目”“示例”这样的按钮，和点了字替人去按的
//! 那些看不见的按钮。按下去弹出一张单子，列着带某个关键字的主题；单子记在
//! `$WWAssociativeLinks`（A 关键字）和 `$WWKeywordLinks`（K 关键字，也就是索引）里。
//! 印出来的页没有单子可弹：只有一个主题的，按钮就是去那里的链接；有几个的，
//! 名字都列在按钮后面。

use std::collections::HashMap;
use std::fmt::Write;

use encoding_rs::Encoding;
use specular_epub::{html_escape, unescape};

use super::{Chm, Shop, attribute, decode, fragment, long, name_of, resolve, tags};

/// 一个关键字最多列这么多主题。
const MOST: usize = 400;

/// 一个主题：标题、改过名字的地址。
#[derive(Clone, Debug, PartialEq)]
pub struct Topic {
    pub title: String,
    pub href: String,
}

/// 两张表，关键字都是小写。
#[derive(Default)]
pub struct Related {
    a: HashMap<String, Vec<Topic>>,
    k: HashMap<String, Vec<Topic>>,
}

impl Related {
    pub fn read(c: &Chm, usual: &'static Encoding, ids: &HashMap<&str, String>) -> Related {
        let topics = Topics {
            list: c.read("#topics").unwrap_or_default(),
            names: c.read("#strings").unwrap_or_default(),
            urls: c.read("#urltbl").unwrap_or_default(),
            text: c.read("#urlstr").unwrap_or_default(),
            usual,
            ids,
        };
        let table = |name: &str| {
            c.read(&format!("$ww{name}links/btree"))
                .map(|b| topics.table(b))
                .unwrap_or_default()
        };
        Related {
            a: table("associative"),
            k: table("keyword"),
        }
    }
}

/// 主题表：第几个主题叫什么、在哪一页。
struct Topics<'a> {
    list: &'a [u8],
    names: &'a [u8],
    urls: &'a [u8],
    text: &'a [u8],
    usual: &'static Encoding,
    ids: &'a HashMap<&'a str, String>,
}

/// 从 `at` 起到 0 为止的字。
fn until_zero(b: &[u8], at: u32) -> Option<&[u8]> {
    b.get(at as usize..)?.split(|c| *c == 0).next()
}

impl Topics<'_> {
    fn topic(&self, i: u32) -> Option<Topic> {
        let at = (i as usize).checked_mul(16)?;
        let title = long(self.list, at + 4)?;
        let url = long(self.list, at + 8)? as usize;
        let place = long(self.urls, url.checked_add(8)?)?;
        let link = until_zero(self.text, place.checked_add(8)?)?;
        let link = String::from_utf8_lossy(link);
        let id = self.ids.get(resolve("", &link)?.as_str())?;
        let name = until_zero(self.names, title).unwrap_or_default();
        let name = self.usual.decode_without_bom_handling(name).0;
        Some(Topic {
            title: name.trim().to_owned(),
            href: format!("{id}{}", fragment(&link)),
        })
    }

    /// 一张表：开头 0x4C 个字节以后是一块一块的，列着关键字的块前后连着。
    fn table(&self, b: &[u8]) -> HashMap<String, Vec<Topic>> {
        let mut out = HashMap::new();
        let short = |i: usize| {
            Some(usize::from(u16::from_le_bytes([
                *b.get(i)?,
                *b.get(i + 1)?,
            ])))
        };
        let (Some(0x293B), Some(size @ 64..)) = (short(0), short(4)) else {
            return out;
        };
        let mut block = 0;
        for _ in 0..b.len() / size + 1 {
            let at = 0x4C + block * size;
            let Some(b) = b.get(at..at + size) else {
                break;
            };
            let count = u16::from_le_bytes([b[2], b[3]]);
            let mut p = 12;
            for _ in 0..count {
                let Some((word, topics, end)) = self.entry(b, p) else {
                    break;
                };
                out.entry(word.to_lowercase())
                    .or_insert_with(Vec::new)
                    .extend(topics);
                p = end;
            }
            match long(b, 8) {
                Some(next) if next != u32::MAX => block = next as usize,
                _ => break,
            }
        }
        out
    }

    /// 一个关键字、它的主题、下一个从哪儿起。
    fn entry(&self, b: &[u8], at: usize) -> Option<(String, Vec<Topic>, usize)> {
        let word = |at: usize| {
            let mut w = Vec::new();
            for p in b.get(at..)?.chunks_exact(2) {
                match u16::from_le_bytes([p[0], p[1]]) {
                    0 => return Some((String::from_utf16_lossy(&w), at + w.len() * 2 + 2)),
                    c => w.push(c),
                }
            }
            None
        };
        let (name, mut p) = word(at)?;
        let see = b.get(p)? | b.get(p + 1)? != 0;
        let count = long(b, p + 12)? as usize;
        p += 16;
        let mut topics = Vec::new();
        if see {
            p = word(p)?.1;
        } else {
            let list = b.get(p..p.checked_add(count.checked_mul(4)?)?)?;
            for i in (0..list.len()).step_by(4).take(MOST) {
                topics.extend(self.topic(long(list, i)?));
            }
            p += list.len();
        }
        Some((name, topics, p + 8))
    }
}

/// 页面里的一个控件。
pub struct Button {
    /// 整个控件到哪儿为止。
    pub end: usize,
    /// `<a href="JavaScript:名字.Click()">` 用的名字，小写。
    pub id: String,
    text: String,
    topics: Vec<Topic>,
}

/// `tag` 是 `<object …>`、从 `from` 开始；不是帮助控件就返回 `None`。
pub fn button(html: &str, from: usize, tag: &str, page: &str, s: &Shop) -> Option<Button> {
    let (r, ids) = (&s.related, &s.ids);
    let says = |name: &str| attribute(tag, name).map_or("", |a| a.1);
    let class = says("classid").to_ascii_lowercase();
    let ours = class.contains("adb880a6-d8ff-11cf-9377-00aa003b7a11")
        || class.contains("52a2aaae-085d-4187-97ea-8c30db990436")
        || class.contains("41b23c28-488e-4e5c-ace2-bb0bbabe99e8")
        // 索引用的记号：只是记给生成索引的程序看的。
        || class.contains("1e2a7bd0-dab9-11d0-b93a-00c04fc99f9e");
    if !ours {
        return None;
    }
    let inside = from + tag.len();
    let mut end = html.len();
    let mut said: Vec<(String, String)> = Vec::new();
    for (at, t) in tags(&html[inside..]) {
        let (name, i) = name_of(t);
        match name.as_str() {
            "param" => {
                let get = |k: &str| attribute(&t[i..], k).map_or("", |a| a.1);
                said.push((get("name").to_ascii_lowercase(), unescape(get("value"))));
            }
            "/object" => {
                end = inside + at + t.len() + 1;
                break;
            }
            // 忘了写结尾：只当这一个标签。
            "object" | "/body" | "/html" => {
                end = inside + at - 1;
                break;
            }
            _ => {}
        }
    }
    let get = |k: &str| said.iter().find(|s| s.0 == k).map_or("", |s| s.1.as_str());
    let items = said
        .iter()
        .filter(|s| s.0.starts_with("item"))
        .map(|s| (s.0[4..].parse().unwrap_or(0u32), s.1.as_str()));
    let command = get("command").to_ascii_lowercase();
    let mut topics: Vec<Topic> = Vec::new();
    let mut put = |t: Topic| {
        if topics.len() < MOST && !topics.iter().any(|o| o.href == t.href) {
            topics.push(t);
        }
    };
    match command.split(',').next().unwrap_or_default().trim() {
        way @ ("alink" | "klink") => {
            let table = if way == "alink" { &r.a } else { &r.k };
            // 第一项是找不到时去的文件，关键字从第二项起，一项里可以有几个。
            for word in items.filter(|i| i.0 > 1).flat_map(|i| i.1.split(';')) {
                let word = word.trim().to_lowercase();
                table
                    .get(&word)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .for_each(&mut put);
            }
        }
        // 每一项是“标题;地址”。
        "related topics" | "relatedtopics" => {
            for (_, item) in items {
                let (title, link) = item.split_once(';').unwrap_or(("", item));
                let link = link.split(';').next().unwrap_or_default();
                if let Some(id) = resolve(page, link).and_then(|to| ids.get(to.as_str())) {
                    put(Topic {
                        title: title.trim().to_owned(),
                        href: format!("{id}{}", fragment(link)),
                    });
                }
            }
        }
        _ => {}
    }
    let label = get("text").trim();
    let label = match label.split_at_checked(5) {
        Some((k, rest)) if k.eq_ignore_ascii_case("text:") => rest.trim(),
        _ => label,
    };
    // 画在按钮上的图放在别的文件里，只有名字：有主题才写。
    let button = get("button");
    let picture = [label, button]
        .iter()
        .any(|l| l.len() > 7 && l.is_char_boundary(7) && l[..7].eq_ignore_ascii_case("bitmap:"));
    let text = match (label, button.split_once(':')) {
        _ if picture => "\u{2192}",
        ("", Some((k, b))) if k.eq_ignore_ascii_case("text") => b.trim(),
        (l, _) => l,
    };
    Some(Button {
        end,
        id: says("id").to_ascii_lowercase(),
        text: text.to_owned(),
        topics,
    })
}

impl Button {
    /// 换成的网页；看不见的按钮什么也没有。
    pub fn html(&self) -> String {
        let text = html_escape(&self.text);
        let link = |t: &Topic, name: &str| format!("<a href=\"{}\">{name}</a>", t.href);
        let title = |t: &Topic| match t.title.as_str() {
            "" => text.to_string(),
            n => html_escape(n).to_string(),
        };
        match self.topics.as_slice() {
            _ if self.text.is_empty() => String::new(),
            // 说的主题在别的文件里。
            [] => format!("<span>{text}</span>"),
            [t] => link(t, &text),
            all => {
                let mut s = format!("<span>{text}: ");
                for (i, t) in all.iter().enumerate() {
                    let _ = write!(
                        s,
                        "{}{}",
                        if i > 0 { " | " } else { "" },
                        link(t, &title(t))
                    );
                }
                s + "</span>"
            }
        }
    }

    /// 点了字替人按它时去哪儿。
    pub fn to(&self) -> Option<&str> {
        self.topics.first().map(|t| t.href.as_str())
    }
}

/// `JavaScript:名字.Click()` 按的是哪个按钮（小写）。
pub fn clicked(link: &str) -> Option<String> {
    let link = unescape(link.trim()).to_ascii_lowercase();
    let what = link.strip_prefix("javascript:")?.trim();
    let name = what.split_once(".click(")?.0.trim();
    let own = name.rsplit('.').next().unwrap_or(name);
    (!own.is_empty()).then(|| own.to_owned())
}

/// Office 2000 到 2003 的编程帮助自己做的单子：页面顶上几个空着的字，装好以后由脚本
/// 从旁边分框里的那一页取来名字和主题。`frame` 是分框里的那一页，叫 `name`。
pub fn popups(frame: &str, name: &str, s: &Shop) -> HashMap<String, Button> {
    let mut out: HashMap<String, Button> = HashMap::new();
    let mut open: Option<String> = None;
    let mut labels = String::new();
    for (from, t) in tags(frame) {
        let (tag, i) = name_of(t);
        let get = |k: &str| attribute(&t[i..], k).map_or("", |a| a.1);
        match tag.as_str() {
            "div" => open = Some(get("id").to_ascii_lowercase()).filter(|i| !i.is_empty()),
            "/div" => open = None,
            "a" => {
                let link = get("href");
                let (Some(id), Some(to)) = (&open, resolve(name, link)) else {
                    continue;
                };
                let Some(to) = s.ids.get(to.as_str()) else {
                    continue;
                };
                let rest = &frame[from + t.len() + 1..];
                let title = &rest[..rest.find("</").unwrap_or(rest.len())];
                let b = out.entry(id.clone()).or_insert_with(|| Button {
                    end: 0,
                    id: id.clone(),
                    text: String::new(),
                    topics: Vec::new(),
                });
                if b.topics.len() < MOST {
                    b.topics.push(Topic {
                        title: unescape(title).trim().to_owned(),
                        href: format!("{to}{}", fragment(link)),
                    });
                }
            }
            "param" if get("name").eq_ignore_ascii_case("dataurl") => {
                let file = resolve(name, get("value")).and_then(|n| s.c.read(&n));
                labels = file.map_or_else(String::new, |b| decode(b, s.usual));
            }
            _ => {}
        }
    }
    // 名字记成 `seealso~"相关项目"`，一行一个。
    for line in labels.lines() {
        if let Some((id, text)) = line.split_once('~')
            && let Some(b) = out.get_mut(id.trim())
        {
            b.text = text.trim().trim_matches('"').to_owned();
        }
    }
    out
}
