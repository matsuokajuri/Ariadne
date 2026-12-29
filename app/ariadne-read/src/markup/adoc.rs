//! AsciiDoc。

use std::collections::HashMap;

use specular_textdoc::markdown::{TOC, anchor};

use super::table::commas;
use super::{DEEPEST, Desk, alert, blank, indent, item, lines, ordered, refs, tight, url_at};
use crate::office::xml::escape;

pub(super) fn write(text: &str, desk: &mut Desk) -> String {
    let mut a = Adoc {
        d: desk,
        names: usual(),
        notes: Vec::new(),
        named: HashMap::new(),
        titles: HashMap::new(),
        marks: String::new(),
        math: "asciimath".into(),
        deep: 0,
        cell: 0,
        toc: false,
    };
    let all = lines(text, 4);
    let mut l = Vec::with_capacity(all.len());
    a.ready(&refs(&all), 0, &mut l);
    a.gather(&l);
    let mut out = String::with_capacity(text.len() * 5 / 4);
    let l = refs(&l);
    let from = a.header(&l, &mut out);
    a.blocks(&l[from..], &mut out);
    a.footnotes(&mut out);
    out
}

/// 事先就有的几个名字。
fn usual() -> HashMap<String, String> {
    let own = [
        ("nbsp", "\u{a0}"),
        ("zwsp", "\u{200b}"),
        ("wj", "\u{2060}"),
        ("apos", "'"),
        ("quot", "\""),
        ("lsquo", "‘"),
        ("rsquo", "’"),
        ("ldquo", "\u{201c}"),
        ("rdquo", "\u{201d}"),
        ("deg", "°"),
        ("plus", "+"),
        ("brvbar", "¦"),
        ("vbar", "|"),
        ("amp", "&"),
        ("lt", "<"),
        ("gt", ">"),
        ("startsb", "["),
        ("endsb", "]"),
        ("caret", "^"),
        ("asterisk", "*"),
        ("tilde", "~"),
        ("backslash", "\\"),
        ("backtick", "`"),
        ("two-colons", "::"),
        ("two-semicolons", ";;"),
        ("cpp", "C++"),
        ("cxx", "C++"),
        ("pp", "++"),
        ("empty", ""),
        ("blank", ""),
        ("sp", " "),
        ("imagesdir", ""),
        ("source-language", ""),
    ];
    own.iter()
        .map(|(k, v)| ((*k).into(), (*v).into()))
        .collect()
}

struct Adoc<'d, 'a> {
    d: &'d mut Desk<'a>,
    /// `{名字}` 换成什么。
    names: HashMap<String, String>,
    notes: Vec<String>,
    named: HashMap<String, usize>,
    /// 记号后面跟着的标题。
    titles: HashMap<String, String>,
    marks: String,
    /// `stem` 平常是哪一种写法。
    math: String,
    deep: usize,
    /// 在几层表格里。
    cell: usize,
    toc: bool,
}

/// 一段前面写的方括号和题目。
#[derive(Default, Clone)]
struct Lead {
    /// 不带名字的几项。
    parts: Vec<String>,
    opts: HashMap<String, String>,
    /// `.名字` 和 `%名字`。
    roles: Vec<String>,
    flags: Vec<String>,
    title: String,
}

impl Lead {
    fn style(&self) -> &str {
        self.parts.first().map_or("", String::as_str)
    }

    fn opt(&self, name: &str) -> Option<&str> {
        self.opts.get(name).map(String::as_str)
    }

    fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
            || self
                .opt("options")
                .or(self.opt("opts"))
                .is_some_and(|o| o.split(',').any(|o| o.trim() == name))
    }
}

/// 方括号里的几项；引号里的逗号不算。
fn items(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quote = None;
    for c in s.chars() {
        let last = out.last_mut().expect("\u{81f3}\u{5c11}\u{4e00}\u{9879}");
        match quote {
            Some(q) if c == q => {
                quote = None;
                last.push(c);
            }
            None if (c == '"' || c == '\'') && (last.trim().is_empty() || last.ends_with('=')) => {
                quote = Some(c);
                last.push(c);
            }
            None if c == ',' => out.push(String::new()),
            _ => last.push(c),
        }
    }
    out.iter().map(|s| s.trim().to_owned()).collect()
}

fn unquoted(s: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|q| s.strip_prefix(*q)?.strip_suffix(*q))
        .unwrap_or(s)
}

/// 分隔一段的线：四个以上同样的标点。
fn fence(l: &str) -> Option<char> {
    let c = l.chars().next()?;
    let same = l.len() >= 4 && l.chars().all(|x| x == c);
    (same && "-=.*_+/".contains(c) || matches!(l, "--")).then_some(c)
}

/// 标题：第几级、写的什么。
fn heading(l: &str) -> Option<(usize, &str)> {
    let mark = l.chars().next().filter(|c| "=#".contains(*c))?;
    let text = l.trim_start_matches(mark);
    let level = l.len() - text.len();
    ((1..=6).contains(&level) && text.starts_with(' ')).then(|| (level, text.trim()))
}

/// 列表的记号：哪一种、第几层、内容从哪儿起。
fn bullet(l: &str) -> Option<(char, usize, &str)> {
    let l = l.trim_start();
    for mark in ['*', '-', '.', '•'] {
        let text = l.trim_start_matches(mark);
        let n = (l.len() - text.len()) / mark.len_utf8();
        if n > 0 && text.starts_with(' ') && (mark != '-' || n == 1) && n <= 6 {
            return Some((mark, n, text.trim_start()));
        }
    }
    let digits = l.trim_start_matches(|c: char| c.is_ascii_digit());
    if digits.len() < l.len()
        && let Some(text) = digits.strip_prefix(". ")
    {
        return Some(('1', 1, text.trim_start()));
    }
    let mut chars = l.chars();
    let c = chars.next().filter(char::is_ascii_alphabetic)?;
    let text = chars.as_str().strip_prefix(". ")?;
    let upper = c.is_ascii_uppercase();
    Some((if upper { 'A' } else { 'a' }, 1, text.trim_start()))
}

/// 代码旁边的号码的解释：`<1> …`。
fn callout(l: &str) -> Option<(&str, &str)> {
    let (n, text) = l.trim_start().strip_prefix('<')?.split_once('>')?;
    let fits = n == "." || !n.is_empty() && n.chars().all(|c| c.is_ascii_digit());
    (fits && text.starts_with(' ')).then(|| (n, text.trim()))
}

/// 说的是什么、后面的解释：`词:: 解释`。
fn term(l: &str) -> Option<(&str, &str, &str)> {
    if l.starts_with("//") {
        return None;
    }
    let l = l.trim_start();
    for mark in ["::::", ":::", "::", ";;"] {
        let mut from = 0;
        while let Some(i) = l[from..].find(mark).map(|i| from + i) {
            let after = &l[i + mark.len()..];
            let fits =
                i > 0 && !l[..i].ends_with(':') && (after.is_empty() || after.starts_with(' '));
            if fits {
                return Some((&l[..i], mark, after.trim()));
            }
            from = i + mark.len();
        }
    }
    None
}

/// `名字::目标[几项]`。
fn block_macro(l: &str) -> Option<(&str, &str, &str)> {
    let (name, rest) = l.split_once("::")?;
    let named = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if name.is_empty() || !name.chars().all(named) || rest.starts_with(' ') {
        return None;
    }
    let (to, inside) = rest.split_once('[')?;
    Some((name, to, inside.strip_suffix(']')?))
}

const NOTICES: [(&str, &str, &str); 5] = [
    ("NOTE", "note", "note-caption"),
    ("TIP", "tip", "tip-caption"),
    ("IMPORTANT", "important", "important-caption"),
    ("WARNING", "warning", "warning-caption"),
    ("CAUTION", "caution", "caution-caption"),
];

impl Adoc<'_, '_> {
    /// 引进别的文件，去掉不成立的几段和写给自己看的话。
    fn ready(&mut self, l: &[&str], deep: usize, out: &mut Vec<String>) {
        // 正在哪种照原样的段落里；条件成不成立。
        let mut inside: Option<&str> = None;
        let mut on: Vec<bool> = Vec::new();
        for own in l.iter().copied() {
            let live = on.iter().all(|o| *o);
            match block_macro(own) {
                Some(("ifdef" | "ifndef", names, text)) => {
                    let any = names.contains(',');
                    let mut has = names.split([',', '+']).map(|n| self.names.contains_key(n));
                    let met = if any { has.any(|h| h) } else { has.all(|h| h) };
                    let met = met == own.starts_with("ifdef");
                    if text.is_empty() {
                        on.push(met);
                    } else if live && met {
                        out.push(text.to_owned());
                    }
                    continue;
                }
                Some(("ifeval", _, test)) => {
                    let test = self.filled(test);
                    on.push(holds(&test));
                    continue;
                }
                Some(("endif", ..)) => {
                    on.pop();
                    continue;
                }
                Some(("include", to, opts)) if live => {
                    let to = self.filled(to);
                    let piece = (deep < 8).then(|| self.d.piece(&to)).flatten();
                    match piece {
                        Some(text) => {
                            let all = lines(&chosen(&text, opts), 4);
                            let shift = opts.split("leveloffset=").nth(1);
                            let shift = shift.and_then(|s| {
                                let end = s.find([',', ' ']).unwrap_or(s.len());
                                unquoted(&s[..end]).trim_start_matches('+').parse().ok()
                            });
                            let from = out.len();
                            self.ready(&refs(&all), deep + 1, out);
                            if let Some(n @ 1..=5) = shift.filter(|_| inside.is_none()) {
                                let own = out[from..].iter_mut();
                                for l in own.filter(|l| heading(l).is_some()) {
                                    l.insert_str(0, &"=".repeat(n));
                                }
                            }
                        }
                        None => out.push(own.to_owned()),
                    }
                    continue;
                }
                _ => {}
            }
            if !live {
                continue;
            }
            if fence(own).is_some() || own.starts_with("```") {
                match inside {
                    Some(f) if f == own || f.starts_with("```") && own == "```" => inside = None,
                    Some(_) => {}
                    None => inside = Some(own).filter(|f| !matches!(*f, "--")),
                }
            }
            let kept = inside.is_some_and(|f| !f.starts_with(['=', '*', '_']));
            if !kept && let Some((k, v)) = entry(own) {
                self.entry(k, v);
            }
            if inside.is_some_and(|f| f.starts_with("//")) || own.starts_with("////") {
                continue;
            }
            if own.starts_with("//") && !own.starts_with("///") && !kept {
                continue;
            }
            // 前面加了反斜杠，不当真的。
            let bare = own.strip_prefix('\\').filter(|o| block_macro(o).is_some());
            out.push(bare.unwrap_or(own).to_owned());
        }
    }

    fn entry(&mut self, name: &str, value: &str) {
        if let Some(name) = name.strip_prefix('!').or(name.strip_suffix('!')) {
            self.names.remove(name);
            return;
        }
        let value = self.filled(value);
        match name {
            "stem" if !value.is_empty() => self.math.clone_from(&value),
            "toc" => self.toc = value != "macro",
            _ => {}
        }
        self.names.insert(name.to_lowercase(), value);
    }

    /// 哪个记号后面是哪个标题。
    fn gather(&mut self, l: &[String]) {
        let mut ids: Vec<String> = Vec::new();
        for l in l {
            let own = l.strip_prefix("[[").and_then(|r| r.strip_suffix("]]"));
            let own = own.or_else(|| l.strip_prefix("[#").and_then(|r| r.strip_suffix(']')));
            if let Some(id) = own {
                let id = id.split([',', '.', '%']).next().unwrap_or("");
                ids.push(id.to_owned());
            } else if let Some((_, text)) = heading(l) {
                for id in ids.drain(..) {
                    self.titles.insert(id, text.to_owned());
                }
                // 没有记号的，用标题做记号：`_标题的_词`。
                self.titles.insert(slug(text), text.to_owned());
            } else if let Some(t) = l.strip_prefix('.').filter(|t| !t.starts_with([' ', '.'])) {
                for id in &ids {
                    self.titles.insert(id.clone(), t.to_owned());
                }
            } else if !l.starts_with('[') && !blank(l) {
                ids.clear();
            }
        }
    }

    /// 最前面的题目、作者、版本。
    fn header(&mut self, l: &[&str], out: &mut String) -> usize {
        let mut i = 0;
        while l.get(i).is_some_and(|l| blank(l) || entry(l).is_some()) {
            i += 1;
        }
        let Some((1, title)) = l.get(i).and_then(|l| heading(l)) else {
            return i;
        };
        out.push_str("<h1>");
        self.text(title, out);
        out.push_str("</h1>\n");
        i += 1;
        let mut said = Vec::new();
        while let Some(own) = l.get(i).filter(|l| !blank(l)) {
            if entry(own).is_none() {
                said.push(own.trim());
            }
            i += 1;
        }
        let mut names = Vec::new();
        for (n, l) in said.iter().enumerate() {
            let own = if n == 0 {
                l.split(';').map(str::trim).collect::<Vec<_>>().join(" · ")
            } else {
                (*l).to_owned()
            };
            names.push(own.replace('_', " "));
        }
        for name in ["author", "revnumber", "revdate"] {
            let own = self.names.get(name).cloned();
            names.extend(own.filter(|_| said.is_empty()));
        }
        if !names.is_empty() {
            out.push_str("<p>");
            for (n, own) in names.iter().enumerate() {
                out.push_str(if n > 0 { "<br/>" } else { "" });
                self.text(own, out);
            }
            out.push_str("</p>\n");
        }
        if self.toc {
            out.push_str(TOC);
        }
        i
    }

    fn footnotes(&mut self, out: &mut String) {
        if self.notes.is_empty() {
            return;
        }
        out.push_str("<hr/>\n<div class=\"fn\"><ol>\n");
        for (n, note) in std::mem::take(&mut self.notes).iter().enumerate() {
            let mark = anchor(&format!("note-{}", n + 1));
            out.push_str(&format!("<li>{mark}{note}</li>\n"));
        }
        out.push_str("</ol></div>\n");
    }

    /// `{名字}` 换好。
    fn filled(&self, s: &str) -> String {
        if !s.contains('{') {
            return s.to_owned();
        }
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            out.push_str(&rest[..i]);
            let own = &rest[i + 1..];
            let end = own.find('}');
            let known = end.and_then(|e| self.names.get(&own[..e].to_lowercase()));
            match (known, end) {
                (Some(v), Some(e)) if !rest[..i].ends_with('\\') => {
                    out.push_str(v);
                    rest = &own[e + 1..];
                }
                _ => {
                    out.push('{');
                    rest = own;
                }
            }
        }
        out.push_str(rest);
        out
    }

    fn inner(&mut self, l: &[&str]) -> String {
        let mut out = String::new();
        self.blocks(l, &mut out);
        out
    }

    fn blocks(&mut self, l: &[&str], out: &mut String) {
        if self.deep > DEEPEST {
            return self.d.as_is(&l.join("\n"), out);
        }
        self.deep += 1;
        let mut i = 0;
        let mut lead = Lead::default();
        while i < l.len() {
            let own = l[i];
            if blank(own) || entry(own).is_some() {
                if let Some((k, v)) = entry(own) {
                    self.entry(k, v);
                }
                i += 1;
                continue;
            }
            if self.lead(own, &mut lead) {
                i += 1;
                continue;
            }
            let own = std::mem::take(&mut lead);
            i = self.block(l, i, &own, out).max(i + 1);
        }
        self.deep -= 1;
    }

    /// 写在一段前面的一行：记下来，等那一段来用。
    fn lead(&mut self, l: &str, lead: &mut Lead) -> bool {
        if let Some(id) = l.strip_prefix("[[").and_then(|l| l.strip_suffix("]]")) {
            let id = id.split(',').next().unwrap_or("");
            self.marks.push_str(&anchor(id));
            return true;
        }
        if let Some(t) = l.strip_prefix('.')
            && !t.is_empty()
            && !t.starts_with([' ', '.'])
        {
            t.clone_into(&mut lead.title);
            return true;
        }
        let Some(own) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) else {
            return false;
        };
        if own.contains("](") || own.contains("]: ") {
            return false;
        }
        let own = self.filled(own);
        for (n, part) in items(&own).into_iter().enumerate() {
            let pair = part.split_once('=').filter(|(k, _)| {
                !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });
            if let Some((k, v)) = pair {
                lead.opts.insert(k.to_owned(), unquoted(v).to_owned());
                continue;
            }
            let part = unquoted(&part);
            // 头一项里连着写：样式 #记号 .种类 %选项。
            let end = part
                .find(['#', '.', '%'])
                .filter(|_| n == 0 && !part.contains(' '));
            let end = end.unwrap_or(part.len());
            lead.parts.push(part[..end].to_owned());
            let mut rest = &part[end..];
            while let Some(kind) = rest.chars().next() {
                let to = rest[1..]
                    .find(['#', '.', '%'])
                    .map_or(rest.len(), |e| e + 1);
                let name = rest[1..to].to_owned();
                match kind {
                    '#' => self.marks.push_str(&anchor(&name)),
                    '.' => lead.roles.push(name),
                    _ => lead.flags.push(name),
                }
                rest = &rest[to..];
            }
        }
        true
    }

    /// 题目，写在一段的上面。
    fn title(&mut self, lead: &Lead, out: &mut String) {
        if !lead.title.is_empty() {
            out.push_str("<p>");
            out.push_str(&std::mem::take(&mut self.marks));
            out.push_str("<b>");
            self.text(&lead.title, out);
            out.push_str("</b></p>\n");
        }
    }

    fn para(&mut self, text: &str, out: &mut String) {
        out.push_str("<p>");
        out.push_str(&std::mem::take(&mut self.marks));
        self.text(text, out);
        out.push_str("</p>\n");
    }

    fn notice(&self, name: &str) -> Option<(&'static str, String)> {
        let own = NOTICES.iter().find(|n| n.0 == name)?;
        let usual = format!("{}{}", &name[..1], name[1..].to_lowercase());
        let shown = self.names.get(own.2).filter(|n| !n.is_empty());
        Some((own.1, shown.cloned().unwrap_or(usual)))
    }

    fn block(&mut self, l: &[&str], i: usize, lead: &Lead, out: &mut String) -> usize {
        let own = l[i];
        if let Some((level, text)) = heading(own) {
            let float = matches!(lead.style(), "discrete" | "float");
            let level = level.min(6);
            out.push_str(&if float {
                "<p><b>".into()
            } else {
                format!("<h{level}>")
            });
            out.push_str(&std::mem::take(&mut self.marks));
            out.push_str(&anchor(&slug(text)));
            self.text(text, out);
            out.push_str(&if float {
                "</b></p>\n".into()
            } else {
                format!("</h{level}>\n")
            });
            return i + 1;
        }
        if let Some(lang) = own.strip_prefix("```") {
            let end = (i + 1..l.len()).find(|&j| l[j].starts_with("```"));
            let end = end.unwrap_or(l.len());
            self.title(lead, out);
            self.code(lang.trim(), &l[i + 1..end], out);
            return end + 1;
        }
        if let Some(c) = fence(own) {
            let end = (i + 1..l.len()).find(|&j| l[j] == own).unwrap_or(l.len());
            self.fenced(c, &l[i + 1..end], lead, out);
            return end + 1;
        }
        if matches!(own, "|===" | ",===" | ":===" | "!===") {
            let end = (i + 1..l.len()).find(|&j| l[j] == own).unwrap_or(l.len());
            self.table(&own[..1], &l[i + 1..end], lead, out);
            return end + 1;
        }
        if matches!(own, "'''" | "***" | "---" | "* * *" | "- - -") {
            out.push_str("<hr/>\n");
            return i + 1;
        }
        if own == "<<<" {
            return i + 1;
        }
        if let Some((name, to, inside)) = block_macro(own)
            && self.big(name, to, inside, own, lead, out)
        {
            return i + 1;
        }
        // 每行都带竖线的，不画框也是表格。
        if callout(own).is_some() {
            out.push_str("<ol>");
            let mut i = i;
            while let Some((_, text)) = l.get(i).and_then(|l| callout(l)) {
                let n = l[i + 1..]
                    .iter()
                    .take_while(|l| !blank(l) && callout(l).is_none());
                let n = n.count();
                let all = std::iter::once(text).chain(l[i + 1..=i + n].iter().map(|l| l.trim()));
                out.push_str("<li>");
                self.text(&all.collect::<Vec<_>>().join("\n"), out);
                out.push_str("</li>\n");
                i += n + 1;
            }
            out.push_str("</ol>\n");
            return i;
        }
        if bullet(own).is_some() || term(own).is_some() {
            self.title(lead, out);
            return self.list(l, i, lead, &mut Vec::new(), out);
        }
        let n = (l[i..].iter())
            .take_while(|l| !blank(l) && !(l.starts_with("|===") || fence(l).is_some()))
            .count()
            .max(1);
        let own = &l[i..i + n];
        let text = own.join("\n");
        if indent(own[0]) > 0 && !matches!(lead.style(), "normal") {
            let least = own.iter().map(|l| indent(l)).min().unwrap_or(0);
            let own: Vec<&str> = own.iter().map(|l| &l[least..]).collect();
            self.title(lead, out);
            self.code("", &own, out);
            return i + n;
        }
        match lead.style() {
            "source" | "listing" | "literal" | "mermaid" | "plantuml" | "graphviz" | "ditaa"
            | "latexmath" | "asciimath" | "stem" | "pass" => {
                let c = match lead.style() {
                    "source" | "listing" => '-',
                    "latexmath" | "asciimath" | "stem" | "pass" => '+',
                    _ => '.',
                };
                self.fenced(c, own, lead, out);
                return i + n;
            }
            "quote" | "verse" => {
                self.fenced('_', own, lead, out);
                return i + n;
            }
            _ => {}
        }
        if let Some((style, name)) = self.notice(lead.style()) {
            let body = self.inner(own);
            alert(style, &escape(&name), &body, out);
            return i + n;
        }
        if let Some((mark, rest)) = text.split_once(": ")
            && let Some((style, name)) = self.notice(mark)
        {
            let mut body = String::new();
            self.para(rest.trim_start(), &mut body);
            alert(style, &escape(&name), &body, out);
            return i + n;
        }
        self.title(lead, out);
        if lead.flag("hardbreaks") {
            self.para(&text.replace('\n', " +\n"), out);
        } else {
            self.para(&text, out);
        }
        i + n
    }

    fn code(&mut self, lang: &str, l: &[&str], out: &mut String) {
        // 旁边的号码：`// <1>`。
        let mut shown = Vec::with_capacity(l.len());
        for l in l {
            let mut own = (*l).to_owned();
            while let Some(i) = own.rfind('<').filter(|_| own.ends_with('>')) {
                let n = &own[i + 1..own.len() - 1];
                let n = n.trim_start_matches("!--").trim_end_matches("--");
                let Ok(n) = n.trim().parse::<u32>() else {
                    break;
                };
                if !own[..i].ends_with(' ') && !own[..i].ends_with(')') || n > 20 || n == 0 {
                    break;
                }
                let head = own[..i].trim_end();
                let head = head.trim_end_matches(['/', '#', ';']).trim_end().len();
                let mark = char::from_u32('①' as u32 + n - 1).unwrap_or('•');
                own = format!("{}  {mark}", &own[..head]);
            }
            shown.push(own);
        }
        let lang = match lang {
            "" => self
                .names
                .get("source-language")
                .cloned()
                .unwrap_or_default(),
            l => l.to_owned(),
        };
        self.d.w.code(&lang, &shown.join("\n"), out);
    }

    /// 上下有线的一段。
    fn fenced(&mut self, c: char, l: &[&str], lead: &Lead, out: &mut String) {
        let style = lead.style();
        if matches!(c, '/') {
            return;
        }
        if style == "mermaid" {
            self.title(lead, out);
            return self.d.w.code("mermaid", &l.join("\n"), out);
        }
        if matches!(style, "stem" | "latexmath" | "asciimath") {
            self.title(lead, out);
            for one in l.join("\n").split("\n\n").filter(|p| !blank(p)) {
                self.stem(style, one.trim(), true, out);
            }
            return;
        }
        if matches!(c, '-' | '.') && l.first().is_none_or(|_| c != '-' || style != "normal") {
            // 两条短线的，里面可以是任何东西。
            let verbatim =
                !matches!(style, "" | "abstract" | "partintro" | "example") || lead.parts.len() > 1;
            let short = lead.flag("open");
            if !short {
                self.title(lead, out);
                let lang = match style {
                    "source" | "" | "listing" => lead.parts.get(1).map_or("", String::as_str),
                    _ if verbatim => style,
                    _ => "",
                };
                let lang = lead.opt("language").unwrap_or(lang).to_owned();
                if c == '.' && style != "source" {
                    return self.d.w.code("", &l.join("\n"), out);
                }
                return self.code(&lang, l, out);
            }
        }
        if let Some((style, name)) = self.notice(style) {
            let mut title = escape(&name);
            if !lead.title.is_empty() {
                title.push_str(": ");
                self.text(&lead.title, &mut title);
            }
            let body = self.inner(l);
            return alert(style, &title, &body, out);
        }
        match c {
            '+' => {
                self.d.w.html(&l.join("\n"), out);
                out.push('\n');
            }
            '_' => {
                self.title(lead, out);
                out.push_str("<blockquote>");
                if style == "verse" {
                    let text = l.join(" +\n");
                    self.para(&text, out);
                } else {
                    self.blocks(l, out);
                }
                let who: Vec<&str> = (lead.parts.iter().skip(1))
                    .map(|p| p.as_str())
                    .filter(|p| !p.is_empty())
                    .collect();
                if !who.is_empty() {
                    out.push_str("<p style=\"text-align:right\">— ");
                    self.text(&who.join(", "), out);
                    out.push_str("</p>\n");
                }
                out.push_str("</blockquote>\n");
            }
            '*' => {
                let mut title = String::new();
                self.text(&lead.title, &mut title);
                let body = self.inner(l);
                alert("note", &title, &body, out);
            }
            _ if lead.flag("collapsible") => {
                out.push_str("<details open=\"open\"><summary>");
                self.text(&lead.title, out);
                out.push_str("</summary>");
                self.blocks(l, out);
                out.push_str("</details>\n");
            }
            _ => {
                self.title(lead, out);
                out.push_str("<div style=\"margin-left:1em\">");
                self.blocks(l, out);
                out.push_str("</div>\n");
            }
        }
    }

    /// 占一整行的：图、目录、录像。
    fn big(
        &mut self,
        name: &str,
        to: &str,
        inside: &str,
        own: &str,
        lead: &Lead,
        out: &mut String,
    ) -> bool {
        match name {
            "image" => {
                out.push_str("<div style=\"text-align:center\"><p>");
                out.push_str(&std::mem::take(&mut self.marks));
                self.picture(to, inside, out);
                out.push_str("</p>\n");
                let title = items(inside)
                    .iter()
                    .find_map(|i| i.strip_prefix("title=").map(|t| unquoted(t).to_owned()));
                let title = title.unwrap_or_else(|| lead.title.clone());
                if !title.is_empty() {
                    out.push_str("<p><i>");
                    self.text(&title, out);
                    out.push_str("</i></p>\n");
                }
                out.push_str("</div>\n");
            }
            "toc" => out.push_str(TOC),
            "video" | "audio" => {
                let html = format!("<{name} src=\"{}\"></{name}>", escape(to));
                out.push_str("<p>");
                self.d.w.html(&html, out);
                out.push_str("</p>\n");
            }
            "include" => self.d.as_is(own, out),
            _ => return false,
        }
        true
    }

    fn picture(&mut self, to: &str, inside: &str, out: &mut String) {
        let to = self.filled(to);
        let dir = self.names.get("imagesdir").filter(|d| !d.is_empty());
        let near = !to.contains(':') && !to.starts_with('/');
        let src = match dir.filter(|_| near) {
            Some(d) => format!("{}/{to}", d.trim_end_matches('/')),
            None => to.clone(),
        };
        let all = items(inside);
        let named = |n: &str| {
            let own = all
                .iter()
                .find_map(|i| i.strip_prefix(n)?.strip_prefix('='));
            own.map(|v| unquoted(v).to_owned())
        };
        let nth = |n: usize| all.get(n).filter(|i| !i.contains('=')).cloned();
        let alt = nth(0).or_else(|| named("alt")).unwrap_or_default();
        let mut attrs = String::new();
        for (n, side) in ["width", "height"].into_iter().enumerate() {
            let own = nth(n + 1).or_else(|| named(side)).unwrap_or_default();
            if own.ends_with('%') {
                attrs.push_str(&format!(" style=\"{side}:{}\"", escape(&own)));
                break;
            }
            if let Ok(v) = own.trim_end_matches("px").parse::<f64>() {
                attrs.push_str(&format!(" {side}=\"{v}\""));
            }
        }
        let end = named("link").map(|u| self.d.w.link(&u, out));
        self.d.w.image(&src, unquoted(&alt), &attrs, out);
        out.push_str(end.unwrap_or(""));
    }

    /// 从 `i` 起的一个列表；`over` 是外面几层用的记号。
    fn list(
        &mut self,
        l: &[&str],
        mut i: usize,
        lead: &Lead,
        over: &mut Vec<(char, usize)>,
        out: &mut String,
    ) -> usize {
        let mark = |l: &str| -> Option<(char, usize)> {
            if let Some(b) = bullet(l) {
                return Some((b.0, b.1));
            }
            let t = term(l)?;
            Some((if t.1 == ";;" { ';' } else { ':' }, t.1.len()))
        };
        let Some(own) = mark(l[i]) else {
            return i + 1;
        };
        if over.len() > 12 {
            return i + 1;
        }
        let terms = matches!(own.0, ':' | ';');
        let start = lead.opt("start").and_then(|s| s.parse().ok()).unwrap_or(1);
        out.push_str(&match own.0 {
            ':' | ';' => "<dl>".to_owned(),
            '*' | '-' | '•' => "<ul>".to_owned(),
            '1' => {
                let first = l[i].trim_start().split('.').next();
                let first = first.and_then(|n| n.parse().ok()).unwrap_or(1);
                ordered('1', first)
            }
            '.' => {
                let kind = match lead.style() {
                    "loweralpha" => 'a',
                    "upperalpha" => 'A',
                    "lowerroman" => 'i',
                    "upperroman" => 'I',
                    _ => ['1', 'a', 'i', 'A', 'I', '1'][own.1.min(6) - 1],
                };
                ordered(kind, start)
            }
            k => ordered(k, start),
        });
        over.push(own);
        while i < l.len() {
            if blank(l[i]) {
                // 隔着空行，后面还是列表的，接着算。
                let next = (i..l.len()).find(|&j| !blank(l[j]));
                match next.filter(|&j| mark(l[j]).is_some() && !l[j].starts_with('[')) {
                    Some(j) => i = j,
                    None => break,
                }
            }
            if mark(l[i]) != Some(own) {
                break;
            }
            let first = if terms {
                let Some((word, _, rest)) = term(l[i]) else {
                    break;
                };
                out.push_str("<dt>");
                out.push_str(&std::mem::take(&mut self.marks));
                self.text(word, out);
                out.push_str("</dt>");
                // 几个词用同一条解释。
                let again = rest.is_empty() && l.get(i + 1).is_some_and(|l| mark(l) == Some(own));
                if again {
                    i += 1;
                    continue;
                }
                out.push_str("<dd>");
                rest
            } else {
                out.push_str("<li>");
                bullet(l[i]).map_or("", |b| b.2)
            };
            i += 1;
            let mut text = vec![first];
            if first.is_empty() {
                // 解释写在下面，中间可以空行。
                let next = (i..l.len()).find(|&j| !blank(l[j]));
                let fits =
                    |j: &usize| mark(l[*j]).is_none() && heading(l[*j]).is_none() && l[*j] != "+";
                if let Some(j) = next.filter(fits) {
                    i = j;
                }
            }
            while i < l.len()
                && !blank(l[i])
                && l[i] != "+"
                && mark(l[i]).is_none()
                && !(l[i].starts_with('[') && l[i].ends_with(']'))
                && fence(l[i]).is_none()
                && !l[i].starts_with("|===")
                && !l[i].starts_with("```")
            {
                text.push(l[i].trim());
                i += 1;
            }
            let mut body = String::new();
            let text = text.join("\n");
            let text = text.trim();
            let checks = [
                ("[ ] ", "☐ "),
                ("[x] ", "☑ "),
                ("[X] ", "☑ "),
                ("[*] ", "☑ "),
            ];
            let check = checks
                .iter()
                .find_map(|c| Some((text.strip_prefix(c.0)?, c.1)));
            let (text, sign) = check.unwrap_or((text, ""));
            if !text.is_empty() {
                body.push_str("<p>");
                body.push_str(sign);
                self.text(text, &mut body);
                body.push_str("</p>\n");
            }
            // 用加号接上来的几段，和更里面的列表。
            loop {
                let near = (i..l.len()).find(|&j| !blank(l[j]));
                let Some(j) = near else { break };
                if l[j] == "+" {
                    i = self.joined(l, j + 1, &mut body);
                    continue;
                }
                let bare = fence(l[j]).is_some() || l[j].starts_with("```");
                if j == i && bare && over.len() == 1 && !terms {
                    // 没有写加号，紧接着就是一段的，也算这一项的。
                    i = self.joined(l, j, &mut body);
                    continue;
                }
                match mark(l[j]) {
                    Some(m) if !over.contains(&m) => {
                        i = self.list(l, j, &Lead::default(), over, &mut body);
                    }
                    _ => break,
                }
            }
            item(&body, out);
            out.push_str(if terms { "</dd>\n" } else { "</li>\n" });
        }
        over.pop();
        out.push_str(match own.0 {
            ':' | ';' => "</dl>\n",
            '*' | '-' | '•' => "</ul>\n",
            _ => "</ol>\n",
        });
        i
    }

    /// 加号后面的一段。
    fn joined(&mut self, l: &[&str], mut i: usize, out: &mut String) -> usize {
        let mut lead = Lead::default();
        while i < l.len() && !blank(l[i]) && self.lead(l[i], &mut lead) {
            i += 1;
        }
        if i >= l.len() || blank(l[i]) {
            return i;
        }
        let plain = fence(l[i]).is_none() && !l[i].starts_with("|===") && !l[i].starts_with("```");
        if plain && bullet(l[i]).is_none() {
            // 到下一个加号或者下一项为止。
            let n = (l[i..].iter())
                .take_while(|l| !blank(l) && **l != "+" && bullet(l).is_none())
                .count();
            let own: Vec<&str> = l[i..i + n].to_vec();
            self.block(&own, 0, &lead, out);
            return i + n.max(1);
        }
        self.block(l, i, &lead, out).max(i + 1)
    }

    fn table(&mut self, by: &str, l: &[&str], lead: &Lead, out: &mut String) {
        self.cell += 1;
        let format = lead.opt("format").unwrap_or(match by {
            "," => "csv",
            ":" => "dsv",
            _ => "psv",
        });
        let specs = lead.opt("cols").map(columns).unwrap_or_default();
        let sep = lead.opt("separator").and_then(|s| s.chars().next());
        let sep = sep.unwrap_or(match format {
            "csv" => ',',
            "dsv" => ':',
            "tsv" => '\t',
            _ if by == "!" => '!',
            _ => '|',
        });
        let from = l.iter().take_while(|l| blank(l)).count();
        let l = &l[from..];
        // 头一行后面空着一行的，头一行是表头。
        let head = lead.flag("header")
            || lead.flag("noheader").eq(&false)
                && from == 0
                && l.len() > 1
                && blank(l[1])
                && !blank(l[0]);
        let mut rows: Vec<Vec<Slot>> = Vec::new();
        if format == "psv" {
            let slots = slots(l, sep);
            let mut wide = specs.len();
            if wide == 0 {
                // 没说几列的，看头一行写了几格。
                let line = slots.first().map_or(0, |s| s.line);
                let own = slots.iter().take_while(|s| s.line == line);
                wide = own.map(|s| s.across.max(1)).sum::<usize>().max(1);
            }
            // 上面占下来的格子。
            let mut hang = vec![0usize; wide];
            let mut row: Vec<Slot> = Vec::new();
            let mut at = 0;
            for mut s in slots {
                while at < wide && hang[at] > 0 {
                    hang[at] -= 1;
                    at += 1;
                }
                if at >= wide {
                    rows.push(std::mem::take(&mut row));
                    at = 0;
                    while at < wide && hang[at] > 0 {
                        hang[at] -= 1;
                        at += 1;
                    }
                }
                s.col = at;
                let across = s.across.clamp(1, wide.saturating_sub(at).max(1));
                s.across = across;
                for h in hang.iter_mut().skip(at).take(across) {
                    *h = s.down.max(1) - 1;
                }
                at += across;
                row.push(s);
            }
            if !row.is_empty() {
                rows.push(row);
            }
        } else {
            for r in commas(&l.join("\n"), sep, '"') {
                let slot = |(col, text): (usize, String)| Slot {
                    col,
                    text,
                    ..Slot::default()
                };
                rows.push(r.into_iter().enumerate().map(slot).collect());
            }
        }
        out.push_str("<table>");
        if !lead.title.is_empty() {
            out.push_str("<caption>");
            out.push_str(&std::mem::take(&mut self.marks));
            self.text(&lead.title, out);
            out.push_str("</caption>");
        }
        let foot = lead.flag("footer");
        let all = rows.len();
        for (n, row) in rows.into_iter().enumerate() {
            let top = head && n == 0;
            out.push_str(if top { "<thead><tr>" } else { "<tr>" });
            for s in row {
                let spec = specs.get(s.col).copied().unwrap_or_default();
                let kind = s.kind.or(spec.kind).unwrap_or('d');
                let strong = top || kind == 'h' || foot && n + 1 == all;
                let tag = if strong { "th" } else { "td" };
                out.push_str(&format!("<{tag}"));
                if s.across > 1 {
                    out.push_str(&format!(" colspan=\"{}\"", s.across));
                }
                if s.down > 1 {
                    out.push_str(&format!(" rowspan=\"{}\"", s.down));
                }
                match s.align.or(spec.align) {
                    Some('^') => out.push_str(" align=\"center\""),
                    Some('>') => out.push_str(" align=\"right\""),
                    _ => {}
                }
                out.push('>');
                let text = s.text.trim();
                match kind {
                    'a' => {
                        let all = lines(text, 4);
                        let mut own = Vec::new();
                        self.ready(&refs(&all), 7, &mut own);
                        let body = self.inner(&refs(&own));
                        out.push_str(tight(&body));
                    }
                    'l' => self.d.w.code("", text, out),
                    'm' => {
                        out.push_str("<code>");
                        self.text(text, out);
                        out.push_str("</code>");
                    }
                    _ => {
                        let parts: Vec<&str> = text.split("\n\n").filter(|p| !blank(p)).collect();
                        let marks = match kind {
                            's' => ("<b>", "</b>"),
                            'e' => ("<em>", "</em>"),
                            _ => ("", ""),
                        };
                        for p in &parts {
                            out.push_str(if parts.len() > 1 { "<p>" } else { "" });
                            out.push_str(marks.0);
                            self.text(p.trim(), out);
                            out.push_str(marks.1);
                            out.push_str(if parts.len() > 1 { "</p>" } else { "" });
                        }
                    }
                }
                out.push_str(&format!("</{tag}>"));
            }
            out.push_str(if top { "</tr></thead>\n" } else { "</tr>\n" });
        }
        out.push_str("</table>\n");
        self.cell -= 1;
    }

    fn stem(&mut self, style: &str, text: &str, display: bool, out: &mut String) {
        let style = if style == "stem" {
            self.math.as_str()
        } else {
            style
        };
        let bare = ["\\[", "\\(", "$$", "$"].iter().find_map(|m| {
            let end = match *m {
                "\\[" => "\\]",
                "\\(" => "\\)",
                m => m,
            };
            text.strip_prefix(m)?.strip_suffix(end)
        });
        let tex = style == "latexmath" || style == "tex" || bare.is_some();
        let text = bare.unwrap_or(text);
        if tex {
            self.d.w.formula(text.trim(), display, out);
        } else {
            self.d.w.formula(&asciimath(text), display, out);
        }
    }

    fn text(&mut self, s: &str, out: &mut String) {
        let own = self.filled(s);
        self.run(&own, out);
    }

    /// 文中的话；`{名字}` 已经换好。
    fn run(&mut self, s: &str, out: &mut String) {
        if self.deep > DEEPEST {
            out.push_str(&escape(s));
            return;
        }
        self.deep += 1;
        let mut prev: Option<char> = None;
        let mut i = 0;
        let mut from = 0;
        while i < s.len() {
            let rest = &s[i..];
            let Some(c) = rest.chars().next() else { break };
            // 行尾空一格写加号，换行。
            if c == ' ' && (rest == " +" || rest.starts_with(" +\n")) {
                out.push_str(&smart(&s[from..i]));
                out.push_str("<br/>");
                i += rest.len().min(3);
                from = i;
                prev = None;
                continue;
            }
            if c == '\\' {
                // 前面加了反斜杠的一处不当真。
                let mut own = String::new();
                let kept = self.markup(&rest[1..], prev, &mut own);
                if let Some(n) = kept {
                    out.push_str(&smart(&s[from..i]));
                    out.push_str(&escape(&rest[1..1 + n]));
                    i += 1 + n;
                    from = i;
                    prev = Some('x');
                    continue;
                }
            }
            let mut own = String::new();
            if let Some(n) = self.markup(rest, prev, &mut own) {
                out.push_str(&smart(&s[from..i]));
                out.push_str(&own);
                prev = rest[..n].chars().next_back();
                i += n;
                from = i;
                continue;
            }
            prev = Some(c);
            i += c.len_utf8();
        }
        out.push_str(&smart(&s[from..]));
        self.deep -= 1;
    }

    fn markup(&mut self, s: &str, prev: Option<char>, out: &mut String) -> Option<usize> {
        let c = s.chars().next()?;
        let free = prev.is_none_or(|p| !p.is_alphanumeric() && p != '_');
        match c {
            '+' => {
                for (m, raw) in [("+++", true), ("++", false), ("+", false)] {
                    let Some(rest) = s.strip_prefix(m) else {
                        continue;
                    };
                    let n = match m {
                        "+" => near(rest, "+").filter(|_| free)?,
                        _ => rest.find(m).filter(|n| *n > 0)?,
                    };
                    if raw {
                        self.d.w.html(&rest[..n], out);
                    } else {
                        out.push_str(&escape(&rest[..n]));
                    }
                    return Some(n + 2 * m.len());
                }
                None
            }
            '"' | '\'' if s[1..].starts_with('`') => {
                let rest = &s[2..];
                let end = format!("`{c}");
                let n = rest.find(&end)?;
                out.push(if c == '"' { '“' } else { '‘' });
                self.run(&rest[..n], out);
                out.push(if c == '"' { '”' } else { '’' });
                Some(n + 4)
            }
            '*' | '_' | '`' | '#' => self.styled(s, c, free, "", out),
            '^' | '~' => {
                let rest = &s[1..];
                let n = rest.find(c).filter(|n| *n > 0)?;
                if rest[..n].contains(char::is_whitespace) {
                    return None;
                }
                let tag = if c == '^' { "sup" } else { "sub" };
                out.push_str(&format!("<{tag}>"));
                self.run(&rest[..n], out);
                out.push_str(&format!("</{tag}>"));
                Some(n + 2)
            }
            '[' => {
                if let Some(rest) = s.strip_prefix("[[") {
                    let n = rest.find("]]")?;
                    let id = rest[..n].split(',').next().unwrap_or("");
                    let named = |c: char| c.is_alphanumeric() || "-_:.".contains(c);
                    if id.is_empty() || !id.chars().all(named) {
                        return None;
                    }
                    out.push_str(&anchor(id));
                    return Some(n + 4);
                }
                let n = s.find(']')?;
                let roles = &s[1..n];
                let mark = s[n + 1..].chars().next().filter(|c| "*_`#".contains(*c))?;
                let tag = if roles.contains("line-through") {
                    "s"
                } else if roles.contains("underline") {
                    "u"
                } else {
                    "span"
                };
                self.styled(&s[n + 1..], mark, true, tag, out)
                    .map(|m| n + 1 + m)
            }
            '<' if s.starts_with("<<") => {
                let n = s.find(">>")?;
                let own = &s[2..n];
                if own.is_empty() || own.contains('\n') && own.len() > 300 {
                    return None;
                }
                let (to, words) = own.split_once(',').unwrap_or((own, ""));
                self.leads(to.trim(), words.trim(), out);
                Some(n + 2)
            }
            '<' if url_at(&s[1..]).is_some() => {
                let n = s.find('>')?;
                self.d.link(&s[1..n], &escape(&s[1..n]), out);
                Some(n + 1)
            }
            '(' if s.starts_with("((") => {
                // 编索引用的：三层的看不见，两层的写出来。
                if s.starts_with("(((") {
                    return s.find(")))").map(|n| n + 3);
                }
                let n = s.find("))")?;
                self.run(&s[2..n], out);
                Some(n + 2)
            }
            _ if c.is_ascii_alphabetic() && free => self.named_macro(s, out),
            _ => None,
        }
    }

    /// `*粗*`、`**粗**` 这样成对的。
    fn styled(
        &mut self,
        s: &str,
        c: char,
        free: bool,
        plain: &str,
        out: &mut String,
    ) -> Option<usize> {
        let tag = match (c, plain) {
            ('*', _) => "b",
            ('_', _) => "em",
            ('`', _) => "code",
            (_, "") => "mark",
            (_, t) => t,
        };
        let twice = c.to_string().repeat(2);
        let (n, wide) = match s.strip_prefix(&twice) {
            Some(rest) => (rest.find(&twice).filter(|n| *n > 0)?, 2),
            None => (near(&s[1..], &twice[..1]).filter(|_| free)?, 1),
        };
        let own = &s[wide..wide + n];
        out.push_str(&format!("<{tag}>"));
        match own.strip_prefix('+').and_then(|o| o.strip_suffix('+')) {
            Some(raw) if c == '`' => out.push_str(&escape(raw)),
            _ => self.run(own, out),
        }
        out.push_str(&format!("</{tag}>"));
        Some(n + 2 * wide)
    }

    /// 去文中别处、别的文档。
    fn leads(&mut self, to: &str, words: &str, out: &mut String) {
        let (path, id) = match to.split_once('#') {
            Some((p, id)) => (p, id),
            None if to.contains('/') || to.ends_with(".adoc") => (to, ""),
            None => ("", to),
        };
        let mut shown = String::new();
        if words.is_empty() {
            let title = self.titles.get(id).filter(|_| path.is_empty()).cloned();
            let title = title.unwrap_or_else(|| if path.is_empty() { id } else { to }.to_owned());
            self.run(&title, &mut shown);
        } else {
            self.run(words, &mut shown);
        }
        let url = if path.is_empty() {
            format!("#{id}")
        } else if path.rsplit('/').next().is_some_and(|n| n.contains('.')) {
            path.to_owned()
        } else {
            format!("{path}.adoc")
        };
        self.d.link(&url, &shown, out);
    }

    /// `名字:目标[几项]`，还有直接写的网址。
    fn named_macro(&mut self, s: &str, out: &mut String) -> Option<usize> {
        if let Some(n) = url_at(s) {
            // 网址后面方括号里是说明。
            let open = s
                .find('[')
                .filter(|o| !s[..*o].contains(char::is_whitespace));
            if let Some(o) = open.filter(|o| *o <= n + 1 || s[n..*o].len() < 3) {
                let end = o + close(&s[o..])?;
                let words = s[o + 1..end].trim();
                let first = items(words).into_iter().next().unwrap_or_default();
                let words = if words.contains('=') {
                    unquoted(&first)
                } else {
                    words
                };
                let words = words.trim_end_matches('^');
                let url = &s[..o];
                let mut shown = String::new();
                if words.is_empty() {
                    shown = escape(url.trim_start_matches("mailto:"));
                } else {
                    self.run(words, &mut shown);
                }
                self.d.link(url, &shown, out);
                return Some(end + 1);
            }
            self.d.link(&s[..n], &escape(&s[..n]), out);
            return Some(n);
        }
        let colon = s.find(':')?;
        let name = &s[..colon];
        if name.len() > 16 || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let rest = &s[colon + 1..];
        let o = rest.find('[')?;
        let to = &rest[..o];
        if to.contains(char::is_whitespace) || to.starts_with(':') {
            return None;
        }
        let end = o + close(&rest[o..])?;
        let own = rest[o + 1..end].replace("\\]", "]");
        let used = colon + 1 + end + 1;
        match name {
            "image" => self.picture(to, &own, out),
            "icon" => out.push_str(&format!("[{}]", escape(to))),
            "link" | "xref" => {
                let words = own.trim_end_matches('^');
                let first = items(words).into_iter().next().unwrap_or_default();
                let words = if words.contains('=') {
                    unquoted(&first)
                } else {
                    words
                };
                if name == "xref" {
                    self.leads(to.trim_start_matches('#'), words, out);
                } else {
                    let mut shown = String::new();
                    self.run(if words.is_empty() { to } else { words }, &mut shown);
                    self.d.link(to, &shown, out);
                }
            }
            "footnote" | "footnoteref" => {
                let (id, text) = match name {
                    "footnoteref" => own.split_once(',').unwrap_or((&own, "")),
                    _ => (to, own.as_str()),
                };
                let known = self.named.get(id).copied().filter(|_| !id.is_empty());
                let n = known.unwrap_or_else(|| {
                    let mut note = String::new();
                    self.run(text, &mut note);
                    self.notes.push(note);
                    let n = self.notes.len();
                    if !id.is_empty() {
                        self.named.insert(id.to_owned(), n);
                    }
                    n
                });
                out.push_str("<sup class=\"fn\">");
                self.d.link(&format!("#note-{n}"), &n.to_string(), out);
                out.push_str("</sup>");
            }
            "kbd" => {
                for (n, k) in own.split(['+', ',']).enumerate() {
                    out.push_str(if n > 0 { "+" } else { "" });
                    out.push_str(&format!("<kbd>{}</kbd>", escape(k.trim())));
                }
            }
            "btn" => out.push_str(&format!("<b>[{}]</b>", escape(&own))),
            "menu" => {
                let own = own.replace('>', "›").replace("  ", " ");
                let gap = if own.is_empty() { "" } else { " › " };
                out.push_str(&format!("<b>{}{gap}{}</b>", escape(to), escape(&own)));
            }
            "stem" | "latexmath" | "asciimath" => self.stem(name, &own, false, out),
            "pass" => match to {
                "" => self.d.w.html(&own, out),
                "c" | "a" => out.push_str(&escape(&own)),
                _ => self.run(&own, out),
            },
            "anchor" => out.push_str(&anchor(to)),
            "indexterm" => {}
            "indexterm2" => self.run(&own, out),
            _ => return None,
        }
        Some(used)
    }
}

/// `:名字: 值`。
fn entry(l: &str) -> Option<(&str, &str)> {
    let rest = l.strip_prefix(':')?;
    let (name, value) = rest.split_once(':')?;
    let fits = !name.is_empty()
        && (name.chars()).all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '!'))
        && (value.is_empty() || value.starts_with(' '));
    fits.then(|| (name, value.trim()))
}

/// `"甲" == "乙"` 成不成立。
fn holds(test: &str) -> bool {
    let ops = ["==", "!=", "<=", ">=", "<", ">"];
    let Some((op, a, b)) = ops.iter().find_map(|o| {
        let (a, b) = test.split_once(o)?;
        Some((*o, unquoted(a.trim()), unquoted(b.trim())))
    }) else {
        return false;
    };
    let order = match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(a), Ok(b)) => a.partial_cmp(&b),
        _ => Some(a.cmp(b)),
    };
    use std::cmp::Ordering::{Equal, Greater, Less};
    match op {
        "==" => order == Some(Equal),
        "!=" => order != Some(Equal),
        "<" => order == Some(Less),
        ">" => order == Some(Greater),
        "<=" => matches!(order, Some(Less | Equal)),
        _ => matches!(order, Some(Greater | Equal)),
    }
}

/// 引进来的只要几行，或者 `tag::名字[]` 之间的。
fn chosen(text: &str, opts: &str) -> String {
    let opts = items(opts);
    let own = |n: &str| {
        let own = opts
            .iter()
            .find_map(|o| o.strip_prefix(n)?.strip_prefix('='));
        own.map(|v| unquoted(v).to_owned())
    };
    let marked = |l: &&str| !(l.contains("tag::") || l.contains("end::")) || !l.contains("[]");
    if let Some(which) = own("lines") {
        let all: Vec<&str> = text.lines().collect();
        let mut out: Vec<&str> = Vec::new();
        for part in which.split([';', ',']) {
            let (a, b) = part.split_once("..").unwrap_or((part, part));
            let a = a.trim().parse::<usize>().unwrap_or(1).max(1);
            let b = b
                .trim()
                .parse::<usize>()
                .unwrap_or(all.len())
                .min(all.len());
            out.extend(all.get(a - 1..b.max(a - 1)).unwrap_or(&[]));
        }
        return out.join("\n");
    }
    if let Some(tags) = own("tag").or_else(|| own("tags")) {
        let tags: Vec<&str> = tags.split([';', ',']).map(str::trim).collect();
        let mut on = false;
        let mut out = Vec::new();
        for l in text.lines() {
            let is = |m: &str| tags.iter().any(|t| l.contains(&format!("{m}::{t}[]")));
            if is("tag") {
                on = true;
            } else if is("end") {
                on = false;
            } else if on && marked(&l) {
                out.push(l);
            }
        }
        return out.join("\n");
    }
    text.lines().filter(marked).collect::<Vec<_>>().join("\n")
}

/// 标题没有写记号的，照它的字来做一个。
fn slug(text: &str) -> String {
    let mut out = String::from("_");
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
        } else if matches!(c, ' ' | '-' | '.') && !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_owned()
}

/// 成对的记号在哪儿收尾：里面两头不空，后面不跟着字。
fn near(s: &str, mark: &str) -> Option<usize> {
    if s.starts_with(char::is_whitespace) {
        return None;
    }
    let mut from = 1;
    while from < s.len() {
        from = s.ceil_char_boundary(from);
        let i = from + s[from..].find(mark)?;
        let before = s[..i].chars().next_back();
        let after = s[i + mark.len()..].chars().next();
        let word = |c: char| c.is_alphanumeric() || c == '_';
        if before.is_some_and(|c| !c.is_whitespace()) && !after.is_some_and(word) {
            return Some(i);
        }
        from = i + 1;
    }
    None
}

/// 和开头的 `[` 配对的 `]` 在哪儿。
fn close(s: &str) -> Option<usize> {
    let mut deep = 0;
    let mut last = ' ';
    for (i, c) in s.char_indices() {
        if last != '\\' {
            match c {
                '[' => deep += 1,
                ']' if deep == 1 => return Some(i),
                ']' => deep -= 1,
                _ => {}
            }
        }
        last = c;
    }
    None
}

/// 破折号、省略号、商标这些写成一个字；同时换成网页的写法。
fn smart(s: &str) -> String {
    let s = escape(s);
    if !s.contains(['(', '-', '.', '=', '\'']) {
        return s;
    }
    let pairs = [
        ("(C)", "©"),
        ("(R)", "®"),
        ("(TM)", "™"),
        (" -- ", "\u{2009}—\u{2009}"),
        ("...", "…"),
        ("-&gt;", "→"),
        ("=&gt;", "⇒"),
        ("&lt;-", "←"),
        ("&lt;=", "⇐"),
    ];
    let mut out = s;
    for (a, b) in pairs {
        if out.contains(a) {
            out = out.replace(a, b);
        }
    }
    out
}

/// 一列平常的样子。
#[derive(Clone, Copy, Default)]
struct Spec {
    align: Option<char>,
    kind: Option<char>,
}

/// `1,2a,^3e`、`3*`、`2*<.^1m`。
fn columns(s: &str) -> Vec<Spec> {
    let mut out = Vec::new();
    if let Ok(n) = s.trim().parse::<usize>() {
        // 只写一个数的，是有几列。
        return vec![Spec::default(); n.min(200)];
    }
    for part in s.split([',', ';']) {
        let part = part.trim();
        let (times, rest) = part.split_once('*').unwrap_or(("1", part));
        let times = times.trim().parse::<usize>().unwrap_or(1).min(200);
        let spec = Spec {
            align: rest.chars().next().filter(|c| "<^>".contains(*c)),
            kind: rest.chars().next_back().filter(|c| "adehlmsv".contains(*c)),
        };
        out.extend(std::iter::repeat_n(spec, times));
    }
    out
}

/// 表格里的一格。
#[derive(Clone, Debug, Default)]
struct Slot {
    col: usize,
    /// 写在哪一行。
    line: usize,
    across: usize,
    down: usize,
    align: Option<char>,
    kind: Option<char>,
    text: String,
}

/// 用竖线分开的格子；竖线前面可以写占几格、怎么排。
fn slots(l: &[&str], sep: char) -> Vec<Slot> {
    let mut out: Vec<Slot> = Vec::new();
    let mut times = Vec::new();
    for (line, l) in l.iter().enumerate() {
        let mut rest = *l;
        let mut first = true;
        loop {
            let mut at = None;
            let mut from = 0;
            while let Some(i) = rest[from..].find(sep).map(|i| from + i) {
                if !rest[..i].ends_with('\\') {
                    at = Some(i);
                    break;
                }
                from = i + sep.len_utf8();
            }
            let Some(i) = at else {
                if let Some(last) = out.last_mut() {
                    last.text
                        .push_str(&rest.replace(&format!("\\{sep}"), &sep.to_string()));
                }
                break;
            };
            let before = &rest[..i];
            // 紧挨着竖线的是写给这一格的。
            let from = before.rfind(' ').map_or(0, |s| s + 1);
            let spec = shape(&before[from..]).filter(|_| first || from > 0 || before.is_empty());
            let (own, (slot, n)) = match spec {
                Some(s) => (&before[..from], s),
                None => (before, (Slot::default(), 1)),
            };
            if let Some(last) = out.last_mut() {
                last.text
                    .push_str(&own.replace(&format!("\\{sep}"), &sep.to_string()));
            }
            out.push(Slot { line, ..slot });
            times.push(n);
            rest = &rest[i + sep.len_utf8()..];
            first = false;
        }
        if let Some(last) = out.last_mut() {
            last.text.push('\n');
        }
    }
    if times.iter().all(|n| *n == 1) {
        return out;
    }
    (out.into_iter().zip(times))
        .flat_map(|(s, n)| std::iter::repeat_n(s, n))
        .collect()
}

/// `2.3+^.>s`、`3*`：占几列几行、怎么排、是哪一种，和重复几次。
fn shape(s: &str) -> Option<(Slot, usize)> {
    let mut slot = Slot::default();
    let mut times = 1;
    let mut rest = s;
    if let Some(i) = rest.find(['+', '*']) {
        let own = &rest[..i];
        let (a, b) = own.split_once('.').unwrap_or((own, ""));
        let n = |s: &str| match s {
            "" => Some(1),
            s => s.parse::<usize>().ok().filter(|n| (1..=200).contains(n)),
        };
        let (a, b) = (n(a)?, n(b)?);
        if rest.as_bytes()[i] == b'*' {
            times = a;
        } else {
            (slot.across, slot.down) = (a, b);
        }
        rest = &rest[i + 1..];
    }
    if let Some(c) = rest.chars().next().filter(|c| "<^>".contains(*c)) {
        slot.align = Some(c);
        rest = &rest[1..];
    }
    if let Some(r) = rest.strip_prefix('.') {
        rest = r.strip_prefix(['<', '^', '>'])?;
    }
    if let Some(c) = rest.chars().next().filter(|c| "adehlmsv".contains(*c)) {
        slot.kind = Some(c);
        rest = &rest[1..];
    }
    rest.is_empty().then_some((slot, times))
}

/// AsciiMath 换成 TeX；常用的那些写法。
fn asciimath(s: &str) -> String {
    const WORDS: &[(&str, &str)] = &[
        ("sqrt", "\\sqrt"),
        ("sum", "\\sum"),
        ("prod", "\\prod"),
        ("int", "\\int"),
        ("oint", "\\oint"),
        ("oo", "\\infty"),
        ("alpha", "\\alpha"),
        ("beta", "\\beta"),
        ("gamma", "\\gamma"),
        ("delta", "\\delta"),
        ("epsilon", "\\epsilon"),
        ("theta", "\\theta"),
        ("lambda", "\\lambda"),
        ("mu", "\\mu"),
        ("nu", "\\nu"),
        ("pi", "\\pi"),
        ("rho", "\\rho"),
        ("sigma", "\\sigma"),
        ("tau", "\\tau"),
        ("phi", "\\phi"),
        ("chi", "\\chi"),
        ("psi", "\\psi"),
        ("omega", "\\omega"),
        ("eta", "\\eta"),
        ("zeta", "\\zeta"),
        ("xi", "\\xi"),
        ("kappa", "\\kappa"),
        ("Gamma", "\\Gamma"),
        ("Delta", "\\Delta"),
        ("Theta", "\\Theta"),
        ("Lambda", "\\Lambda"),
        ("Pi", "\\Pi"),
        ("Sigma", "\\Sigma"),
        ("Phi", "\\Phi"),
        ("Psi", "\\Psi"),
        ("Omega", "\\Omega"),
        ("del", "\\partial"),
        ("grad", "\\nabla"),
        ("xx", "\\times"),
        ("times", "\\times"),
        ("cdot", "\\cdot"),
        ("in", "\\in"),
        ("notin", "\\notin"),
        ("sub", "\\subset"),
        ("sube", "\\subseteq"),
        ("uu", "\\cup"),
        ("nn", "\\cap"),
        ("AA", "\\forall"),
        ("EE", "\\exists"),
        ("RR", "\\mathbb{R}"),
        ("NN", "\\mathbb{N}"),
        ("ZZ", "\\mathbb{Z}"),
        ("QQ", "\\mathbb{Q}"),
        ("CC", "\\mathbb{C}"),
        ("sin", "\\sin"),
        ("cos", "\\cos"),
        ("tan", "\\tan"),
        ("log", "\\log"),
        ("ln", "\\ln"),
        ("exp", "\\exp"),
        ("lim", "\\lim"),
        ("min", "\\min"),
        ("max", "\\max"),
        ("det", "\\det"),
        ("vec", "\\vec"),
        ("hat", "\\hat"),
        ("bar", "\\bar"),
        ("dot", "\\dot"),
        ("ne", "\\neq"),
        ("le", "\\le"),
        ("ge", "\\ge"),
        ("and", "\\wedge"),
        ("or", "\\vee"),
        ("implies", "\\Rightarrow"),
        ("approx", "\\approx"),
        ("prop", "\\propto"),
        ("quad", "\\quad"),
    ];
    const SIGNS: &[(&str, &str)] = &[
        ("<=>", "\\Leftrightarrow "),
        ("|->", "\\mapsto "),
        ("->", "\\to "),
        ("<-", "\\leftarrow "),
        ("=>", "\\Rightarrow "),
        ("<=", "\\le "),
        (">=", "\\ge "),
        ("!=", "\\neq "),
        ("+-", "\\pm "),
        ("-+", "\\mp "),
        ("**", "\\ast "),
        ("~~", "\\approx "),
        ("~=", "\\cong "),
        ("-=", "\\equiv "),
        ("...", "\\ldots "),
        ("*", "\\cdot "),
    ];
    /// 从开头起的一个整体，去掉外面的括号；用掉多少。
    fn one(s: &str, deep: usize) -> (String, usize) {
        let lead = s.len() - s.trim_start().len();
        let s = &s[lead..];
        let Some(c) = s.chars().next() else {
            return (String::new(), lead);
        };
        if "([{".contains(c)
            && let Some(n) = pair(s)
        {
            let own = all(&s[1..n], deep + 1);
            return (own, lead + n + 1);
        }
        let long = if c.is_ascii_digit() {
            s.find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(s.len())
        } else if c.is_ascii_alphabetic() {
            let end = s
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(s.len());
            let known = (1..=end)
                .rev()
                .find(|&n| WORDS.iter().any(|w| w.0 == &s[..n]));
            let n = known.unwrap_or(1);
            if let Some((_, tex)) = WORDS.iter().find(|w| w.0 == &s[..n]) {
                let takes = matches!(*tex, "\\sqrt" | "\\vec" | "\\hat" | "\\bar" | "\\dot");
                if takes && deep < 20 {
                    let (own, used) = one(&s[n..], deep + 1);
                    return (format!("{tex}{{{own}}}"), lead + n + used);
                }
                return (format!("{tex} "), lead + n);
            }
            n
        } else {
            c.len_utf8()
        };
        (s[..long].to_owned(), lead + long)
    }
    fn pair(s: &str) -> Option<usize> {
        let mut deep = 0;
        for (i, c) in s.char_indices() {
            match c {
                '(' | '[' | '{' => deep += 1,
                ')' | ']' | '}' => {
                    deep -= 1;
                    if deep == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }
    fn all(s: &str, deep: usize) -> String {
        if deep > 20 {
            return s.to_owned();
        }
        let mut out = String::new();
        // 前一个整体从哪儿起；括号里外都留着，除号来了再去。
        let mut last: Option<(usize, String)> = None;
        let mut i = 0;
        while i < s.len() {
            let rest = &s[i..];
            let c = rest.chars().next().unwrap_or(' ');
            if c.is_whitespace() {
                i += c.len_utf8();
                continue;
            }
            if let Some(own) = rest.strip_prefix('"')
                && let Some(n) = own.find('"')
            {
                out.push_str(&format!("\\text{{{}}}", &own[..n]));
                i += n + 2;
                continue;
            }
            if c == '^' || c == '_' {
                let (own, used) = one(&rest[1..], deep + 1);
                out.push_str(&format!("{c}{{{own}}}"));
                i += 1 + used;
                continue;
            }
            if c == '/' && !rest.starts_with("//") {
                let (own, used) = one(&rest[1..], deep + 1);
                if let Some((at, top)) = last.take() {
                    out.truncate(at);
                    out.push_str(&format!("\\frac{{{top}}}{{{own}}}"));
                } else {
                    out.push('/');
                    out.push_str(&own);
                }
                i += 1 + used;
                continue;
            }
            if let Some((a, tex)) = SIGNS.iter().find(|p| rest.starts_with(p.0)) {
                out.push_str(tex);
                last = None;
                i += a.len();
                continue;
            }
            let at = out.len();
            let bracket = "([{".contains(c).then(|| pair(rest)).flatten();
            if let Some(n) = bracket {
                let own = all(&rest[1..n], deep + 1);
                let end = rest[n..].chars().next().unwrap_or(')');
                let (a, b) = if c == '{' { ("\\{", "\\}") } else { ("", "") };
                let a = if a.is_empty() {
                    c.to_string()
                } else {
                    a.to_owned()
                };
                let b = if b.is_empty() {
                    end.to_string()
                } else {
                    b.to_owned()
                };
                out.push_str(&format!("{a}{own}{b}"));
                last = Some((at, own));
                i += n + 1;
                continue;
            }
            let (own, used) = one(rest, deep + 1);
            out.push_str(&own);
            last = Some((at, own));
            i += used.max(1);
        }
        out
    }
    all(s, 0)
}
