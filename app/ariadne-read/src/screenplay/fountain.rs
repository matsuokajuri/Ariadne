//! Fountain：写成纯文本的剧本，按空行、大写和几个记号分辨每一段是什么。
//! 照 <https://fountain.io/syntax> 的规矩。

use std::fmt::Write as _;

use super::{Kind, Para, Script};
use crate::office::xml::escape;

pub fn read(text: &str) -> Script {
    let text = without_boneyard(text.trim_start_matches('\u{feff}'));
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Script::default();
    let from = title(&lines, &mut out.cover);
    let lines = &lines[from..];
    let blank = |i: usize| lines.get(i).is_none_or(|l| l.trim().is_empty());
    let mut i = 0;
    while i < lines.len() {
        // 段首的空白：动作里照留，别的不算。
        let raw = lines[i].trim_end();
        let l = raw.trim_start();
        // 两个空格的一行，是对白里留的空行；在别处就是空行。
        if l.is_empty() {
            i += 1;
            continue;
        }
        let first = i == 0 || blank(i - 1);
        let mut put = |kind, words: &str| out.paras.push(Para::new(kind, inline(words)));
        if l.len() >= 3 && l.chars().all(|c| c == '=') {
            put(Kind::Break, "");
            i += 1;
            continue;
        }
        if let Some(rest) = l.strip_prefix('=') {
            put(Kind::Synopsis, rest.trim());
            i += 1;
            continue;
        }
        if l.starts_with('#') {
            let n = l.chars().take_while(|c| *c == '#').count();
            put(Kind::Section(n.min(5) as u8), l[n..].trim());
            i += 1;
            continue;
        }
        if l.starts_with("[[") {
            // 批注可以有好几行；中间空着的一行要有两个空格。
            let from = i;
            while !lines[i].contains("]]") && i + 1 < lines.len() && !lines[i + 1].is_empty() {
                i += 1;
            }
            let all = lines[from..=i].join("\n");
            i += 1;
            let whole = all.trim();
            match whole.strip_prefix("[[").and_then(|w| w.strip_suffix("]]")) {
                Some(own) if !own.contains("]]") => put(Kind::Note, own.trim()),
                _ => put(Kind::Action, whole),
            }
            continue;
        }
        if let Some(rest) = l.strip_prefix('~') {
            put(Kind::Lyrics, rest.trim());
            i += 1;
            continue;
        }
        if let Some(rest) = l.strip_prefix('>') {
            match rest.trim_end().strip_suffix('<') {
                Some(mid) => put(Kind::Centered, mid.trim()),
                None => put(Kind::Transition, rest.trim()),
            }
            i += 1;
            continue;
        }
        let forced = l.starts_with('.') && !l[1..].starts_with('.');
        if forced || first && blank(i + 1) && is_scene(l) {
            let words = if forced { &l[1..] } else { l };
            let (words, number) = numbered(words);
            out.paras.push(Para {
                number,
                ..Para::new(Kind::Scene, inline(words.trim()))
            });
            i += 1;
            continue;
        }
        if first && blank(i + 1) && is_upper(l) && l.ends_with("TO:") {
            put(Kind::Transition, l);
            i += 1;
            continue;
        }
        let forced = l.starts_with('@');
        if forced || first && !blank(i + 1) && is_character(l) {
            let name = l.trim_start_matches('@').trim_end();
            let (name, beside) = match name.strip_suffix('^') {
                Some(n) => (n.trim_end(), true),
                None => (name, false),
            };
            out.paras.push(Para {
                beside,
                ..Para::new(Kind::Character, inline(name))
            });
            i = said(lines, i + 1, &mut out.paras);
            continue;
        }
        // 动作：到空行为止，一行是一行。
        let from = i;
        while i < lines.len() && !lines[i].trim().is_empty() {
            i += 1;
            if lines.get(i).is_some_and(|l| begins(l.trim_start())) {
                break;
            }
        }
        let words: Vec<&str> = lines[from..i]
            .iter()
            .map(|l| l.trim_end().strip_prefix('!').unwrap_or(l.trim_end()))
            .collect();
        let words = words.join("\n").replace('\t', "    ");
        out.paras.push(Para::new(Kind::Action, inline(&words)));
    }
    out
}

/// 有记号的，不用等空行。
fn begins(l: &str) -> bool {
    l.starts_with(['>', '@', '~', '#']) || l.starts_with('.') && !l[1..].starts_with('.')
}

/// 人物下面的对白；返回接着从哪一行读。
fn said(lines: &[&str], from: usize, out: &mut Vec<Para>) -> usize {
    let mut i = from;
    let mut all: Vec<(Kind, String)> = Vec::new();
    // 只有两个空格的一行，是对白里留的空行。
    while i < lines.len() && (!lines[i].trim().is_empty() || lines[i].len() >= 2) {
        let l = lines[i].trim();
        i += 1;
        let kind = match l {
            _ if l.starts_with('(') && l.ends_with(')') => Kind::Aside,
            _ if l.starts_with('~') => Kind::Lyrics,
            _ => Kind::Dialogue,
        };
        let l = l.strip_prefix('~').unwrap_or(l).trim();
        match all.last_mut() {
            Some((k, words)) if *k == kind && kind == Kind::Dialogue => {
                words.push('\n');
                words.push_str(l);
            }
            _ => all.push((kind, l.to_owned())),
        }
    }
    out.extend(all.iter().map(|(k, w)| Para::new(*k, inline(w))));
    i
}

/// 封面：开头的 `名字: 值`，值可以缩进着写几行。返回正文从哪一行起。
fn title(lines: &[&str], cover: &mut String) -> usize {
    let mut all: Vec<(String, Vec<&str>)> = Vec::new();
    let mut i = 0;
    while i < lines.len() && !lines[i].trim().is_empty() {
        let l = lines[i];
        let inner = l.starts_with([' ', '\t']);
        match (l.split_once(':'), all.last_mut()) {
            (_, Some(last)) if inner => last.1.push(l.trim()),
            (Some((k, v)), _) if is_key(k) => {
                let v = Some(v.trim()).filter(|v| !v.is_empty());
                all.push((k.trim().to_lowercase(), v.into_iter().collect()));
            }
            _ => return 0,
        }
        i += 1;
    }
    let known = [
        "title",
        "credit",
        "author",
        "authors",
        "source",
        "draft date",
        "contact",
    ];
    if !all.iter().any(|(k, _)| known.contains(&k.as_str())) {
        return 0;
    }
    let mut top = String::new();
    let mut low = [String::new(), String::new()];
    for (k, v) in &all {
        let to = match k.as_str() {
            "title" | "credit" | "author" | "authors" | "source" => &mut top,
            "contact" | "copyright" | "notes" => &mut low[0],
            _ => &mut low[1],
        };
        let _ = write!(to, "<p>{}</p>", inline(&v.join("\n")));
    }
    let _ = write!(
        cover,
        "<div class=\"top\">{top}</div><div class=\"low\">{}</div><div class=\"low end\">{}</div>",
        low[0], low[1]
    );
    i
}

fn is_key(k: &str) -> bool {
    !k.is_empty() && k.len() < 40 && k.chars().all(|c| c.is_alphanumeric() || " -_".contains(c))
}

/// `/*` 到 `*/` 之间是作者不要的。
fn without_boneyard(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("/*") {
        let Some(end) = rest[at + 2..].find("*/") else {
            break;
        };
        out.push_str(&rest[..at]);
        rest = &rest[at + 2 + end + 2..];
    }
    out + rest
}

fn is_scene(l: &str) -> bool {
    let up = l.get(..8.min(l.len())).unwrap_or(l).to_uppercase();
    ["INT", "EXT", "EST", "I/E"].iter().any(|k| {
        let after = up.strip_prefix(k).and_then(|r| r.chars().next());
        after.is_some_and(|c| matches!(c, '.' | ' ' | '/'))
    })
}

/// 有大写字母，没有小写字母；没有大小写的文字不算。
fn is_upper(l: &str) -> bool {
    l.chars().any(char::is_uppercase) && !l.chars().any(char::is_lowercase)
}

/// 人物的名字：全是大写；后面括号里的 `(V.O.)`、`(cont'd)` 不管。
fn is_character(l: &str) -> bool {
    let name = l.split('(').next().unwrap_or(l);
    is_upper(name) && !l.ends_with(':') && !l.starts_with('!')
}

/// 场景标题后面的 `#场次#`。
fn numbered(l: &str) -> (&str, String) {
    let t = l.trim_end();
    t.strip_suffix('#')
        .and_then(|t| t.rsplit_once('#'))
        .filter(|(_, n)| !n.trim().is_empty())
        .map_or((l, String::new()), |(a, n)| (a, n.trim().to_owned()))
}

/// 一段里的写法：`*斜*`、`**粗**`、`_下划线_`、`[[批注]]`、`\` 后面的照写。
fn inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    // 开着的：几个星号还是下划线，开在哪里。
    let mut open: Vec<(&str, usize)> = Vec::new();
    let mut i = 0;
    while let Some(c) = s[i..].chars().next() {
        let rest = &s[i..];
        if c == '\\'
            && let Some(n) = rest[1..].chars().next()
        {
            out.push_str(&escape(n.encode_utf8(&mut [0; 4])));
            i += 1 + n.len_utf8();
            continue;
        }
        if let Some(own) = rest.strip_prefix("[[")
            && let Some((own, _)) = own.split_once("]]")
        {
            let _ = write!(out, "<span class=\"note\">{}</span>", escape(own));
            i += own.len() + 4;
            continue;
        }
        let mark = ["***", "**", "*", "_"]
            .into_iter()
            .find(|m| rest.starts_with(m));
        let Some(mark) = mark else {
            out.push_str(&escape(c.encode_utf8(&mut [0; 4])));
            i += c.len_utf8();
            continue;
        };
        i += mark.len();
        let before = s[..i - mark.len()].chars().next_back();
        let after = s[i..].chars().next();
        let near = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace());
        if near(before)
            && let Some(at) = open.iter().rposition(|o| o.0 == mark)
        {
            // 夹在中间没有收尾的，就是星号本身。
            let (_, from) = open[at];
            open.truncate(at);
            let (a, b) = match mark {
                "***" => ("<b><em>", "</em></b>"),
                "**" => ("<b>", "</b>"),
                "*" => ("<em>", "</em>"),
                _ => ("<u>", "</u>"),
            };
            out.replace_range(from..from + mark.len(), a);
            out.push_str(b);
            continue;
        }
        if near(after) {
            open.push((mark, out.len()));
        }
        out.push_str(mark);
    }
    out
}
