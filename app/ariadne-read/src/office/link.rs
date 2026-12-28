//! 超链接：排版时只记下指着哪（`data-h`）和谁是目标（`data-m`），排完再由 `page.js` 套上去，
//! 免得碰着换行和分页。
//!
//! 指着的地方是网址，或者 `#名字`（自己里面的一处）、`#标题|outline`、`+1`、`-1`、`first`、`last`
//! （幻灯片）。

use super::xml::{El, Rels, escape};
use crate::links;

/// 网页、邮件和别的文件；程序和宏看文档时不该点一下就运行。
pub fn web(to: &str) -> Option<String> {
    links::noted(to)
}

/// 书签的名字：不分大小写，空格换掉（几个名字之间用空格隔开）。
pub fn name(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
}

/// 自己里面的一处。
pub fn within(s: &str) -> Option<String> {
    let n = name(s.trim_start_matches('#'));
    (!n.is_empty()).then(|| format!("#{n}"))
}

/// 网址，或者 `#` 开头的一处。
pub fn any(to: &str) -> Option<String> {
    let to = to.trim();
    if to.starts_with('#') {
        within(to)
    } else {
        web(to)
    }
}

/// 开放文档的写法：自己里面的位置也按网址编了码。
pub fn odf(to: &str) -> Option<String> {
    match to.trim().strip_prefix('#') {
        Some(at) => within(&percent(at)),
        None => web(to),
    }
}

/// 开放文档的图形：点一下做什么。
pub fn action(e: &El) -> Option<String> {
    let l = e
        .kid("event-listeners")?
        .all("event-listener")
        .find(|l| l.at("event-name").is_none_or(|n| n.ends_with("click")))?;
    let to = match l.at("action")? {
        "next-page" => "+1",
        "previous-page" => "-1",
        "first-page" => "first",
        "last-page" => "last",
        "stop" => links::STOP,
        "show" => return odf(l.at("href")?),
        _ => return None,
    };
    Some(to.to_owned())
}

/// 还原 `%E4%BD%A0`；还原不成文字就照旧。
pub fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let code = s
            .get(i + 1..i + 3)
            .filter(|_| b[i] == b'%')
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// 写成属性，前面带空格。
pub fn attr(to: &str) -> String {
    format!(" data-h=\"{}\"", quote(to))
}

/// 目标们的名字写成属性。
pub fn marks(names: &[String]) -> String {
    if names.is_empty() {
        String::new()
    } else {
        format!(" data-m=\"{}\"", quote(&names.join(" ")))
    }
}

pub fn quote(s: &str) -> String {
    escape(s).replace('"', "&quot;")
}

/// 盖在图片、图形上的一整块。
pub fn cover(to: &str) -> String {
    format!("<span class=\"ov\"{}></span>", attr(to))
}

/// 已经写好的一串字，都指着 `to`。
pub fn tie(html: &str, to: &str) -> String {
    html.replace("<span class=\"t ", &format!("<span{} class=\"t ", attr(to)))
}

/// 域的代码指着哪：`HYPERLINK "网址" \l "书签"`，和点得了的 `REF`、`PAGEREF`。
pub fn field(code: &str) -> Option<String> {
    let mut words = split(code).into_iter();
    let kind = words.next()?.to_uppercase();
    let (mut to, mut at, mut jump) = (None, None, false);
    while let Some(w) = words.next() {
        match w.to_lowercase().as_str() {
            "\\l" => at = words.next(),
            "\\h" => jump = true,
            "\\o" | "\\t" | "\\f" | "\\*" | "\\#" | "\\d" => {
                words.next();
            }
            s if s.starts_with('\\') => {}
            _ => to = to.or(Some(w)),
        }
    }
    match kind.as_str() {
        "HYPERLINK" => join(to.as_deref().unwrap_or(""), at.as_deref()),
        "REF" | "PAGEREF" | "NOTEREF" if jump => within(&to?),
        _ => None,
    }
}

/// 网址加上里面的位置；没有网址的，就是自己里面的位置。
pub fn join(to: &str, at: Option<&str>) -> Option<String> {
    let at = at.map(str::trim).filter(|a| !a.is_empty());
    match (to.trim(), at) {
        ("", Some(a)) => within(a),
        (to, Some(a)) if !to.contains('#') => web(to).map(|w| format!("{w}#{a}")),
        (to, _) => any(to),
    }
}

/// 域的代码拆成一个个词；引号里的算一个，`\\` 是一个反斜杠。
fn split(code: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut it = code.chars().peekable();
    while let Some(c) = it.next() {
        if c.is_whitespace() {
            continue;
        }
        let mut s = String::new();
        if matches!(c, '"' | '“' | '”') {
            while let Some(c) = it.next().filter(|c| !matches!(c, '"' | '“' | '”')) {
                match c {
                    '\\' => s.push(it.next().unwrap_or('\\')),
                    c => s.push(c),
                }
            }
        } else {
            s.push(c);
            while let Some(c) = it.next_if(|c| !c.is_whitespace() && *c != '"') {
                s.push(c);
            }
        }
        out.push(s);
    }
    out
}

/// `hlinkClick`：图形、幻灯片里的字指着哪。
pub fn click(h: &El, rels: &Rels) -> Option<String> {
    if let Some(to) = h.at("href") {
        return match to {
            "+1" | "-1" | "first" | "last" => Some(to.to_owned()),
            _ => any(to),
        };
    }
    let jump = "ppaction://hlinkshowjump?jump=";
    if let Some(j) = h.at("action").and_then(|a| a.strip_prefix(jump)) {
        let to = match j {
            "nextslide" => "+1",
            "previousslide" => "-1",
            "firstslide" => "first",
            "lastslide" => "last",
            "lastslideviewed" => links::LAST_SEEN,
            "endshow" => links::STOP,
            _ => return None,
        };
        return Some(to.to_owned());
    }
    any(&rels.link(h.at("r:id")?)?)
}

/// 形状、图片自己的（`nvSpPr` 之类里面写的）。
pub fn shape(e: &El, rels: &Rels) -> Option<String> {
    let own = |n: &El| n.kid("hlinkClick").and_then(|h| click(h, rels));
    e.kids
        .iter()
        .filter(|k| k.name.starts_with("nv") || k.is("cNvPr"))
        .find_map(|n| own(n).or_else(|| n.kids.iter().find_map(&own)))
}

/// 段落里的书签，连同 `held`（写在段落前面的）。
pub fn bookmarks(p: &El, held: &mut Vec<String>) -> Vec<String> {
    fn walk(e: &El, out: &mut Vec<String>) {
        for k in &e.kids {
            match &*k.name {
                "bookmarkStart" => out.extend(k.at("name").map(name)),
                "r" | "hyperlink" | "ins" | "moveTo" | "smartTag" | "sdt" | "sdtContent"
                | "fldSimple" | "customXml" => walk(k, out),
                _ => {}
            }
        }
    }
    let mut out = std::mem::take(held);
    walk(p, &mut out);
    out.retain(|n| !n.is_empty() && n != "_goback");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_codes_point_somewhere() {
        let f = |s: &str| field(s);
        assert_eq!(
            f(r#" HYPERLINK "http://a.b/c d" \o "提示" "#).as_deref(),
            Some("http://a.b/c d")
        );
        assert_eq!(
            f(r#"HYPERLINK "https://a.b" \l "part""#).as_deref(),
            Some("https://a.b#part")
        );
        assert_eq!(f(r#"hyperlink \l "_Toc 12""#).as_deref(), Some("#_toc_12"));
        assert_eq!(f(r"PAGEREF _Toc12 \h").as_deref(), Some("#_toc12"));
        assert_eq!(f("PAGEREF _Toc12"), None);
        assert_eq!(f("HYPERLINK www.a.b").as_deref(), Some("http://www.a.b"));
        // 别的文件自己打开，程序不运行。
        assert_eq!(
            f(r#"HYPERLINK "C:\\甲\\乙.docx" \l "x""#).as_deref(),
            Some("file:///C:/甲/乙.docx#x")
        );
        assert_eq!(
            f(r#"HYPERLINK "../乙.pdf""#).as_deref(),
            Some("beside:../乙.pdf")
        );
        assert_eq!(f(r#"HYPERLINK "C:\\Windows\\notepad.exe""#), None);
        assert_eq!(f(r#"HYPERLINK "file:///c:/a.exe""#), None);
        assert_eq!(f("PAGE"), None);
        assert_eq!(
            odf("#%E4%BD%A0%20a|outline").as_deref(),
            Some("#你_a|outline")
        );
        assert_eq!(odf("#100%").as_deref(), Some("#100%"));
    }
}
