//! 旧版 Celtx 的 `.celtx`：一个 ZIP，剧本是里面的网页，每段的类名说明是什么。

use super::{Kind, Para, Script};
use crate::mail::plain_text;
use crate::office::xml::{Package, escape};

pub fn read(pkg: &Package) -> Option<Script> {
    let mut names: Vec<&str> = pkg.files().filter(|n| n.ends_with(".html")).collect();
    // 一个项目里可以有几份，只有剧本的段落才认得；挑最长的一份。
    names.retain(|n| {
        n.rsplit('/')
            .next()
            .is_some_and(|n| n.starts_with("script"))
    });
    let all = names.iter().filter_map(|n| pkg.read(n));
    let html = plain_text(&all.max_by_key(Vec::len)?);
    let mut out = Script::default();
    let mut rest = &html[html.find("<body")?..];
    while let Some(at) = rest.find("<p") {
        rest = &rest[at + 2..];
        let Some((attrs, inner)) = rest.split_once('>') else {
            break;
        };
        if !attrs.is_empty() && !attrs.starts_with(char::is_whitespace) {
            continue;
        }
        let end = inner.find("</p>").unwrap_or(inner.len());
        let class = attrs
            .split_once("class=\"")
            .and_then(|(_, c)| c.split('"').next());
        let number = attrs
            .split_once("scenenumber=\"")
            .and_then(|(_, c)| c.split('"').next());
        out.paras.push(Para {
            number: number.unwrap_or_default().to_owned(),
            ..Para::new(Kind::named(class.unwrap_or("action")), words(&inner[..end]))
        });
        rest = &inner[end..];
    }
    Some(out)
}

/// 只留文字、换行和粗斜下划线。
fn words(html: &str) -> String {
    let mut o = String::new();
    let mut rest = html;
    let put = |t: &str, o: &mut String| {
        let line: Vec<&str> = t.split(['\n', '\r']).map(str::trim).collect();
        let kept = if t.contains('\n') {
            line.join(" ")
        } else {
            t.to_owned()
        };
        // 原来就是网页，转写过的字照旧。
        o.push_str(&kept.replace('<', "&lt;"));
    };
    while let Some(at) = rest.find('<') {
        put(&rest[..at], &mut o);
        let Some(end) = rest[at..].find('>') else {
            return o;
        };
        let tag = rest[at + 1..at + end].to_ascii_lowercase();
        let name = tag
            .trim_end_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("");
        match name {
            "br" => o.push('\n'),
            "b" | "i" | "u" | "em" | "strong" | "/b" | "/i" | "/u" | "/em" | "/strong" => {
                o.push_str(&format!("<{}>", escape(name)));
            }
            _ => {}
        }
        rest = &rest[at + end + 1..];
    }
    put(rest, &mut o);
    o.trim_end().to_owned()
}
