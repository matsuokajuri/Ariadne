//! BT 种子：下载的是什么、有哪些文件、从哪儿找。只看，不下载。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use ariadne_lang::{grouped, t, tf};
use sha1::Digest as _;
use specular_core::Source;
use specular_decode::{Result, Session};

use crate::facts;
use crate::mail::view::{STYLE, apart, linked, row};
use crate::mail::{Page, print};
use crate::office::xml::escape;

/// 套得再深就不往下读了。
const DEEPEST: usize = 64;
/// 最多列出多少个文件、多少个网址。
const FILES: usize = 5000;
const SITES: usize = 200;

/// B 编码的一样东西。字典里的名字是字节，不一定是文字。
#[derive(Debug, PartialEq)]
enum Item<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<Item<'a>>),
    Dict(BTreeMap<&'a [u8], Item<'a>>),
}

impl<'a> Item<'a> {
    fn get(&self, name: &str) -> Option<&Item<'a>> {
        match self {
            Item::Dict(all) => all.get(name.as_bytes()),
            _ => None,
        }
    }

    fn int(&self) -> Option<i64> {
        match self {
            Item::Int(n) => Some(*n),
            _ => None,
        }
    }

    fn bytes(&self) -> Option<&'a [u8]> {
        match self {
            Item::Bytes(b) => Some(b),
            _ => None,
        }
    }

    fn list(&self) -> &[Item<'a>] {
        match self {
            Item::List(all) => all,
            _ => &[],
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    /// 最外面那本字典里 `info` 从哪儿到哪儿：散列算的是原样的字节。
    info: Option<(usize, usize)>,
}

impl<'a> Reader<'a> {
    fn upto(&mut self, end: u8) -> Option<&'a str> {
        let rest = self.b.get(self.at..)?;
        let n = rest.iter().take(24).position(|c| *c == end)?;
        self.at += n + 1;
        std::str::from_utf8(&rest[..n]).ok()
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n: usize = self.upto(b':')?.parse().ok()?;
        let b = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(b)
    }

    fn item(&mut self, deep: usize) -> Option<Item<'a>> {
        if deep > DEEPEST {
            return None;
        }
        match *self.b.get(self.at)? {
            b'i' => {
                self.at += 1;
                Some(Item::Int(self.upto(b'e')?.parse().ok()?))
            }
            b'l' => {
                self.at += 1;
                let mut all = Vec::new();
                while *self.b.get(self.at)? != b'e' {
                    all.push(self.item(deep + 1)?);
                }
                self.at += 1;
                Some(Item::List(all))
            }
            b'd' => {
                self.at += 1;
                let mut all = BTreeMap::new();
                while *self.b.get(self.at)? != b'e' {
                    let name = self.bytes()?;
                    let start = self.at;
                    let v = self.item(deep + 1)?;
                    if deep == 0 && name == b"info" {
                        self.info = Some((start, self.at));
                    }
                    all.insert(name, v);
                }
                self.at += 1;
                Some(Item::Dict(all))
            }
            _ => self.bytes().map(Item::Bytes),
        }
    }
}

struct Torrent<'a> {
    root: Item<'a>,
    info: &'a [u8],
}

fn read(b: &[u8]) -> Option<Torrent<'_>> {
    let mut r = Reader {
        b,
        at: 0,
        info: None,
    };
    let root = r.item(0)?;
    let (from, to) = r.info?;
    let info = root.get("info")?;
    info.get("name").or_else(|| info.get("file tree"))?;
    Some(Torrent {
        root,
        info: &b[from..to],
    })
}

/// 种子里的字用什么编码：老的写在 `encoding` 里，多半是 GBK 或 Shift_JIS。
struct Words(&'static encoding_rs::Encoding);

impl Words {
    fn find(t: &Torrent) -> Words {
        let named = t.root.get("encoding").and_then(Item::bytes);
        let named = named.and_then(encoding_rs::Encoding::for_label);
        let mut sample = Vec::new();
        let info = t.root.get("info");
        let name = info.and_then(|i| i.get("name")).and_then(Item::bytes);
        sample.extend_from_slice(name.unwrap_or_default());
        for f in info
            .and_then(|i| i.get("files"))
            .map_or(&[][..], Item::list)
        {
            for p in f.get("path").map_or(&[][..], Item::list) {
                sample.push(b'\n');
                sample.extend_from_slice(p.bytes().unwrap_or_default());
            }
            if sample.len() > 20_000 {
                break;
            }
        }
        if std::str::from_utf8(&sample).is_ok() {
            return Words(encoding_rs::UTF_8);
        }
        let own = named.filter(|e| *e != encoding_rs::UTF_8);
        let own = own.or_else(|| {
            let found = specular_textdoc::encoding::detect(&sample, false, None)?;
            match found.charset {
                specular_textdoc::encoding::Charset::Legacy(e) => Some(e),
                _ => None,
            }
        });
        Words(own.unwrap_or(encoding_rs::UTF_8))
    }

    /// `at` 里叫 `name` 的字；有 `name.utf-8` 的用那一份。
    fn of(&self, at: &Item, name: &str) -> Option<String> {
        if let Some(b) = at.get(&format!("{name}.utf-8")).and_then(Item::bytes)
            && let Ok(t) = std::str::from_utf8(b)
        {
            return Some(t.to_owned());
        }
        at.get(name).and_then(Item::bytes).map(|b| self.text(b))
    }

    fn text(&self, b: &[u8]) -> String {
        std::str::from_utf8(b).map_or_else(|_| self.0.decode(b).0.into_owned(), str::to_owned)
    }
}

/// 一个文件：在哪儿、多大。
type File = (String, u64);

/// 第二版的文件是一棵树，名字是空的那一项是文件本身。
fn tree(at: &Item, path: &str, deep: usize, words: &Words, out: &mut Vec<File>) {
    let Item::Dict(all) = at else { return };
    if deep > DEEPEST {
        return;
    }
    for (name, v) in all {
        if name.is_empty() {
            let size = v.get("length").and_then(Item::int).unwrap_or(0);
            out.push((path.to_owned(), size.max(0).cast_unsigned()));
            continue;
        }
        let name = words.text(name);
        let path = if path.is_empty() {
            name
        } else {
            format!("{path}/{name}")
        };
        tree(v, &path, deep + 1, words, out);
    }
}

fn files(info: &Item, words: &Words) -> Vec<File> {
    let mut out = Vec::new();
    let size = |f: &Item| {
        f.get("length")
            .and_then(Item::int)
            .unwrap_or(0)
            .max(0)
            .cast_unsigned()
    };
    let list = info.get("files").map_or(&[][..], Item::list);
    for f in list {
        // 用来对齐的填充，不是真的文件。
        let filler = f
            .get("attr")
            .and_then(Item::bytes)
            .is_some_and(|a| a.contains(&b'p'));
        let path = f.get("path.utf-8").or_else(|| f.get("path"));
        let path: Vec<String> = path
            .map_or(&[][..], Item::list)
            .iter()
            .filter_map(Item::bytes)
            .map(|b| words.text(b))
            .collect();
        let path = path.join("/");
        if !filler && !path.contains("_____padding_file_") {
            out.push((path, size(f)));
        }
    }
    if out.is_empty()
        && let Some(t) = info.get("file tree")
    {
        tree(t, "", 0, words, &mut out);
    }
    if out.is_empty() {
        let name = words.of(info, "name").unwrap_or_default();
        out.push((name, size(info)));
    }
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().fold(String::new(), |mut o, b| {
        let _ = write!(o, "{b:02x}");
        o
    })
}

/// 先后不变，重复的只要一次。
fn sites(all: impl Iterator<Item = String>) -> String {
    let mut seen: Vec<String> = Vec::new();
    for s in all {
        if !s.is_empty() && !seen.contains(&s) && seen.len() < SITES {
            seen.push(s);
        }
    }
    let all: Vec<String> = seen.iter().map(|s| linked(s)).collect();
    all.join("<br>")
}

fn page(t: &Torrent, told: &mut Vec<String>) -> Option<Page> {
    let words = Words::find(t);
    let info = t.root.get("info")?;
    let list = files(info, &words);
    let title = words.of(info, "name").filter(|t| !t.is_empty());
    let title = title.unwrap_or_else(|| t!("（无标题）").to_owned());
    let total: u64 = list.iter().fold(0, |n, f| n.saturating_add(f.1));

    let mut head = format!("<header><h1 dir=\"auto\">{}</h1>", escape(&title));
    row(&mut head, t!("总大小"), &escape(&facts::bytes(total)));
    row(&mut head, t!("文件数量"), &grouped(list.len() as u64));
    let when = t.root.get("creation date").and_then(Item::int);
    let when = when.filter(|s| *s > 0).map(crate::mail::utc);
    let when = when.map(|s| crate::mail::view::date(&s));
    row(
        &mut head,
        t!("创建时间"),
        &escape(&when.unwrap_or_default()),
    );
    let text = |name: &str| words.of(&t.root, name).unwrap_or_default();
    row(&mut head, t!("创建工具"), &escape(&text("created by")));
    row(&mut head, t!("备注"), &linked(&text("comment")));
    let publisher = words.of(info, "publisher").unwrap_or_default();
    row(&mut head, t!("发布者"), &linked(&publisher));

    let first = t.root.get("announce").and_then(Item::bytes);
    let more = t.root.get("announce-list").map_or(&[][..], Item::list);
    let more = more
        .iter()
        .flat_map(|tier| tier.list())
        .filter_map(Item::bytes);
    let all = first.into_iter().chain(more).map(|b| words.text(b));
    row(&mut head, t!("Tracker 服务器"), &sites(all));
    let seeds = t.root.get("url-list");
    let one = seeds.and_then(Item::bytes);
    let many = seeds.map_or(&[][..], Item::list);
    let many = many.iter().filter_map(Item::bytes);
    let all = one.into_iter().chain(many).map(|b| words.text(b));
    row(&mut head, t!("网页下载源"), &sites(all));
    let piece = info.get("piece length").and_then(Item::int);
    let piece = piece.and_then(|n| u64::try_from(n).ok());
    let piece = piece.map(facts::bytes).unwrap_or_default();
    row(&mut head, t!("分块大小"), &escape(&piece));
    if info.get("private").and_then(Item::int) == Some(1) {
        row(&mut head, t!("私有种子"), t!("是"));
    }
    let v2 = info.get("meta version").and_then(Item::int) == Some(2);
    if info.get("pieces").is_some() || !v2 {
        let hash = hex(&sha1::Sha1::digest(t.info));
        row(&mut head, t!("特征码（v1）"), &hash);
    }
    if v2 {
        let hash = hex(&sha2::Sha256::digest(t.info));
        row(&mut head, t!("特征码（v2）"), &hash);
    }
    head.push_str("</header>");

    if list.len() > 1 {
        let _ = write!(
            head,
            "<table class=\"files\"><tr><th>{}</th><th>{}</th></tr>",
            escape(t!("文件")),
            escape(t!("大小"))
        );
        for (path, size) in list.iter().take(FILES) {
            let _ = write!(
                head,
                "<tr><td dir=\"auto\">{}</td><td>{}</td></tr>",
                escape(path),
                escape(&facts::bytes(*size))
            );
        }
        head.push_str("</table>");
        if list.len() > FILES {
            told.push(tf!(
                "仅列出前 {n} 个文件，共 {all} 个",
                n = FILES,
                all = list.len()
            ));
        }
    }
    let style = format!(
        "{STYLE}.files th:first-child{{width:auto}}\
         .files th:last-child,.files td:last-child{{width:110px;text-align:end;padding-right:0}}\
         .row>b{{min-width:112px}}.row>span{{white-space:normal}}"
    );
    Some(Page {
        html: format!(
            "<!DOCTYPE html><html><body>{}</body></html>",
            apart(&head, &style)
        ),
        titles: vec![(title, 0)],
        files: Vec::new(),
    })
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let t = read(source.bytes())?;
    let mut told = Vec::new();
    let page = page(&t, &mut told)?;
    Some(print(source, &[page], told))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_names() {
        let t = |b: &'static [u8]| {
            Reader {
                b,
                at: 0,
                info: None,
            }
            .item(0)
        };
        assert_eq!(t(b"i-42e"), Some(Item::Int(-42)));
        assert_eq!(t(b"4:spam"), Some(Item::Bytes(b"spam")));
        assert_eq!(t(b"9:spam"), None);
        assert_eq!(t(b"99999999999999999999:x"), None);
        assert_eq!(t(&[b'l'; 5000]), None);
        assert_eq!(
            t(b"d3:cow3:mooe").unwrap().get("cow"),
            Some(&Item::Bytes(b"moo"))
        );
        assert!(read(b"d3:cow3:mooe").is_none());
    }

    fn html(b: &[u8]) -> String {
        assert!(read(b).is_some());
        page(&read(b).unwrap(), &mut Vec::new()).unwrap().html
    }

    #[test]
    fn many_files() {
        let mut b = b"d8:announce20:http://tracker.test/13:announce-listll20:http://tracker.test/\
            el16:udp://other.testee7:comment4:Hi &13:creation datei1699956800e\
            4:infod5:filesld6:lengthi1500e4:pathl3:sub5:a.txteed4:attr1:p6:lengthi9e4:pathl3:pad4:\
            1234eed6:lengthi2e4:pathl4:b<>ceee4:name3:All12:piece lengthi16384e6:pieces0:7:privatei1eee"
            .to_vec();
        // 上面的长度是照着写的，写错了就读不出来。
        let s = html(&b);
        assert!(s.contains("sub/a.txt") && s.contains("b&lt;&gt;c"), "{s}");
        assert!(!s.contains("1234") && s.contains("Hi &amp;"), "{s}");
        assert_eq!(s.matches("tracker.test/").count(), 2, "{s}");
        assert!(s.contains("udp://other.test") && s.contains("2023-11-14"));
        // 散列只算 info 那一段。
        let from = b.windows(6).position(|w| w == b"4:info").unwrap() + 6;
        let want = hex(&sha1::Sha1::digest(&b[from..b.len() - 1]));
        assert!(s.contains(&want), "{s}");
        b.truncate(b.len() - 3);
        assert!(read(&b).is_none());
    }

    #[test]
    fn a_tree_of_files() {
        let b = b"d4:infod9:file treed3:dird5:x.bind0:d6:lengthi7eeee1:yd0:d6:lengthi3eeee\
            12:meta versioni2e4:name2:v212:piece lengthi16384eee";
        let s = html(b);
        assert!(s.contains("dir/x.bin") && s.contains(">y<"), "{s}");
        assert!(s.contains(&hex(&sha2::Sha256::digest(&b[7..b.len() - 1]))));
    }

    #[test]
    fn names_in_gbk() {
        let mut b = b"d8:encoding3:GBK4:infod6:lengthi1e4:name8:".to_vec();
        b.extend(
            encoding_rs::GBK
                .encode("\u{6d4b}\u{8bd5}\u{6587}\u{4ef6}")
                .0
                .iter(),
        );
        b.extend(b"6:pieces0:ee");
        assert!(html(&b).contains("\u{6d4b}\u{8bd5}\u{6587}\u{4ef6}"));
    }
}
