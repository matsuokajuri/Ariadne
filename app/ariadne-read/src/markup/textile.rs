//! Textile。

use std::collections::HashMap;

use specular_textdoc::markdown::anchor;

use super::{DEEPEST, Desk, blank, lines, refs, url_at};
use crate::office::xml::escape;

pub(super) fn write(text: &str, desk: &mut Desk) -> String {
    let all = lines(text, 4);
    let mut t = Textile {
        d: desk,
        links: HashMap::new(),
        deep: 0,
    };
    let mut l = refs(&all);
    // `[名字]网址` 单独一行的，是给文中用的缩写。
    l.retain(|l| {
        let own = l.strip_prefix('[').and_then(|r| r.split_once(']'));
        let own = own.filter(|(n, u)| !n.is_empty() && url_at(u) == Some(u.len()));
        if let Some((name, url)) = own {
            t.links.insert(name.to_owned(), url.to_owned());
        }
        own.is_none()
    });
    let mut out = String::with_capacity(text.len() * 5 / 4);
    t.blocks(&l, &mut out);
    out
}

struct Textile<'d, 'a> {
    d: &'d mut Desk<'a>,
    links: HashMap<String, String>,
    deep: usize,
}

/// 记号后面写的样子：种类、颜色、怎么排、缩多少。
#[derive(Default, Clone, Debug, PartialEq)]
struct Look {
    style: String,
    id: String,
    across: usize,
    down: usize,
    head: bool,
}

/// 从 `s` 开头起的样子有多长；`cell` 是写在表格里的。
fn look(s: &str, cell: bool) -> (Look, usize) {
    let mut own = Look::default();
    let mut i = 0;
    let (mut left, mut right) = (0, 0);
    while let Some(c) = s[i..].chars().next() {
        let rest = &s[i + c.len_utf8()..];
        let digits = |r: &str| r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
        match c {
            '(' => {
                // 括号里是种类和记号；光是括号的是缩进。
                let named = rest.find(')').filter(|n| {
                    *n > 0
                        && rest[..*n]
                            .chars()
                            .all(|c| c.is_alphanumeric() || " #-_:".contains(c))
                });
                match named {
                    Some(n) => {
                        if let Some((_, id)) = rest[..n].split_once('#') {
                            id.clone_into(&mut own.id);
                        }
                        i += n + 2;
                        continue;
                    }
                    None => left += 1,
                }
            }
            ')' => right += 1,
            '{' => {
                let Some(n) = rest.find('}') else { break };
                own.style.push_str(rest[..n].trim_end_matches(';'));
                own.style.push(';');
                i += n + 2;
                continue;
            }
            '[' if !cell || rest.len() > 3 => {
                let Some(n) = rest.find(']').filter(|n| *n <= 8 && *n > 0) else {
                    break;
                };
                i += n + 2;
                continue;
            }
            '<' if rest.starts_with('>') => {
                own.style.push_str("text-align:justify;");
                i += 1;
            }
            '<' => own.style.push_str("text-align:left;"),
            '>' => own.style.push_str("text-align:right;"),
            '=' => own.style.push_str("text-align:center;"),
            '^' if cell => own.style.push_str("vertical-align:top;"),
            '~' if cell => own.style.push_str("vertical-align:bottom;"),
            '-' if cell => own.style.push_str("vertical-align:middle;"),
            '_' if cell => own.head = true,
            '\\' if cell && digits(rest) > 0 => {
                own.across = rest[..digits(rest)].parse().unwrap_or(1);
                i += digits(rest);
            }
            '/' if cell && digits(rest) > 0 => {
                own.down = rest[..digits(rest)].parse().unwrap_or(1);
                i += digits(rest);
            }
            _ => break,
        }
        i += c.len_utf8();
    }
    if left > 0 {
        own.style.push_str(&format!("padding-left:{left}em;"));
    }
    if right > 0 {
        own.style.push_str(&format!("padding-right:{right}em;"));
    }
    (own, i)
}

/// 一段的开头：`h1(种类). 字`；两个点的，到下一个记号为止都算。
fn signed(l: &str) -> Option<(&str, Look, bool, &str)> {
    let n = l.find(|c: char| !c.is_ascii_alphanumeric())?;
    let name = &l[..n];
    let fits = matches!(name, "p" | "bq" | "bc" | "pre" | "notextile" | "table")
        || name.len() == 2 && name.starts_with('h') && ('1'..='6').contains(&name.chars().last()?)
        || name.starts_with("fn") && name.len() > 2 && name[2..].parse::<u32>().is_ok();
    if !fits {
        return None;
    }
    let (own, used) = look(&l[n..], false);
    let rest = l[n + used..].strip_prefix('.')?;
    let long = rest.starts_with('.');
    let rest = rest.trim_start_matches('.');
    // 引用的后面可以跟着出处。
    let rest = match rest.strip_prefix(':') {
        Some(r) => &r[r.find(' ')?..],
        None => rest,
    };
    let text = rest.strip_prefix(' ').or(rest.is_empty().then_some(""))?;
    Some((name, own, long, text))
}

/// 列表的记号有几个、最后一个是哪一种。
fn bullet(l: &str) -> Option<(&str, &str)> {
    let n = l.find(|c| !matches!(c, '*' | '#')).unwrap_or(l.len());
    let own = &l[..n];
    let (_, used) = look(&l[n..], false);
    let rest = &l[n + used..];
    // `#5 ` 从第几数起。
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
    let text = rest[digits..].strip_prefix(' ')?;
    (n > 0).then_some((own, text))
}

impl Textile<'_, '_> {
    fn blocks(&mut self, l: &[&str], out: &mut String) {
        let mut i = 0;
        // 两个点的那种，后面没有记号的几段都照它。
        let mut long: Option<(String, Look)> = None;
        while i < l.len() {
            if blank(l[i]) {
                i += 1;
                continue;
            }
            let html = l[i].starts_with('<') && !l[i].starts_with("<<");
            if html {
                // 直接写的网页，到空行为止；照原样的到收尾为止。
                let kept = ["<pre", "<notextile"]
                    .iter()
                    .find(|t| l[i].starts_with(**t));
                let end = match kept {
                    Some(t) => {
                        let close = format!("</{}", &t[1..]);
                        let end = (i..l.len()).find(|&j| l[j].contains(&close));
                        end.map_or(l.len(), |e| e + 1)
                    }
                    None => (i..l.len()).find(|&j| blank(l[j])).unwrap_or(l.len()),
                };
                let own = l[i..end].join("\n");
                let own = own.replace("<notextile>", "").replace("</notextile>", "");
                if kept.is_some() {
                    self.d.w.html(&own, out);
                } else {
                    self.text(&own, out);
                }
                out.push('\n');
                i = end;
                continue;
            }
            let end = (i..l.len()).find(|&j| blank(l[j])).unwrap_or(l.len());
            let sign = signed(l[i]);
            if let Some((name, own, more, first)) = sign {
                let mut text = vec![first];
                text.extend(&l[i + 1..end]);
                i = end;
                if more && matches!(name, "bc" | "pre" | "notextile") {
                    // 代码里的空行也算。
                    while i < l.len() && signed(l[i]).is_none() {
                        text.push(l[i]);
                        i += 1;
                    }
                }
                long = more.then(|| (name.to_owned(), own.clone()));
                self.block(name, &own, &text, out);
                continue;
            }
            if let Some((name, own)) = long.clone().filter(|b| b.0 == "bq" || b.0 == "p") {
                self.block(&name, &own, &l[i..end], out);
                i = end;
                continue;
            }
            if bullet(l[i]).is_some() {
                self.list(&l[i..end], out);
            } else if l[i].starts_with("- ") && l[i..end].iter().any(|l| l.contains(":=")) {
                self.terms(&l[i..end], out);
            } else if l[i].starts_with('|') || look(l[i], true).1 > 0 && l[i].contains(". |") {
                self.table(&l[i..end], &Look::default(), out);
            } else if l[i].starts_with(' ') {
                self.text(&l[i..end].join("\n"), out);
                out.push('\n');
            } else {
                self.block("p", &Look::default(), &l[i..end], out);
            }
            i = end;
        }
    }

    fn block(&mut self, name: &str, own: &Look, l: &[&str], out: &mut String) {
        let mut attrs = String::new();
        if !own.style.is_empty() {
            attrs = format!(" style=\"{}\"", escape(&own.style));
        }
        let mark = match own.id.as_str() {
            "" => String::new(),
            id => anchor(id),
        };
        let text = l.join("\n");
        match name {
            "bc" | "pre" => self.d.w.code("", text.trim_end(), out),
            "notextile" => {
                self.d.w.html(&text, out);
                out.push('\n');
            }
            "table" => {
                let own = Look::default();
                self.table(l.get(1..).unwrap_or(&[]), &own, out);
            }
            "bq" => {
                out.push_str("<blockquote>");
                out.push_str(&self.open("p", own));
                out.push_str(&mark);
                self.text(&text, out);
                out.push_str("</p></blockquote>\n");
            }
            _ if name.starts_with("fn") => {
                let n = &name[2..];
                let to = anchor(&format!("note-{n}"));
                out.push_str(&format!("<div class=\"fn\"><p>{to}[{n}] "));
                self.text(&text, out);
                out.push_str("</p></div>\n");
            }
            _ => {
                out.push_str(&format!("<{name}{attrs}>{mark}"));
                self.text(&text, out);
                out.push_str(&format!("</{name}>\n"));
            }
        }
    }

    /// 样子里的写法要先过一遍：不认识的、不安全的去掉。
    fn open(&mut self, tag: &str, own: &Look) -> String {
        let mut attrs = String::new();
        if !own.style.is_empty() {
            attrs.push_str(&format!(" style=\"{}\"", escape(&own.style)));
        }
        if own.across > 1 {
            attrs.push_str(&format!(" colspan=\"{}\"", own.across));
        }
        if own.down > 1 {
            attrs.push_str(&format!(" rowspan=\"{}\"", own.down));
        }
        let mut out = String::new();
        self.d.open(tag, &attrs, &mut out);
        out
    }

    fn list(&mut self, l: &[&str], out: &mut String) {
        // 每开一层记下是哪一种。
        let mut open: Vec<char> = Vec::new();
        let mut i = 0;
        while i < l.len() {
            let Some((marks, first)) = bullet(l[i]) else {
                i += 1;
                continue;
            };
            let mut text = vec![first];
            i += 1;
            while i < l.len() && bullet(l[i]).is_none() {
                text.push(l[i].trim());
                i += 1;
            }
            let kinds: Vec<char> = marks.chars().take(12).collect();
            while open.len() > kinds.len()
                || !open.is_empty() && open.len() == kinds.len() && open.last() != kinds.last()
            {
                out.push_str(if open.pop() == Some('#') {
                    "</li></ol>"
                } else {
                    "</li></ul>"
                });
            }
            if open.len() == kinds.len() {
                out.push_str("</li>\n");
            }
            while open.len() < kinds.len() {
                let k = kinds[open.len()];
                out.push_str(if k == '#' { "<ol>" } else { "<ul>" });
                open.push(k);
                if open.len() < kinds.len() {
                    out.push_str("<li>");
                }
            }
            out.push_str("<li>");
            self.text(&text.join("\n"), out);
        }
        while let Some(k) = open.pop() {
            out.push_str(if k == '#' {
                "</li></ol>\n"
            } else {
                "</li></ul>\n"
            });
        }
    }

    /// `- 词 := 解释`。
    fn terms(&mut self, l: &[&str], out: &mut String) {
        out.push_str("<dl>");
        let all = l.join("\n");
        for part in format!("\n{all}").split("\n- ").filter(|p| !blank(p)) {
            let (word, told) = part.split_once(":=").unwrap_or((part, ""));
            out.push_str("<dt>");
            self.text(word.trim(), out);
            out.push_str("</dt>");
            if !blank(told) {
                out.push_str("<dd>");
                self.text(told.trim().trim_end_matches("=:").trim(), out);
                out.push_str("</dd>\n");
            }
        }
        out.push_str("</dl>\n");
    }

    fn table(&mut self, l: &[&str], own: &Look, out: &mut String) {
        out.push_str(&self.open("table", own));
        let all = l.join("\n");
        let mut rest = all.as_str();
        while !blank(rest) {
            // 一行可以占好几行字，到竖线收尾为止。
            let mut end = 0;
            loop {
                let line = rest[end..].find('\n').map_or(rest.len(), |n| end + n);
                end = line;
                if rest[..line].trim_end().ends_with('|') || line == rest.len() {
                    break;
                }
                end += 1;
            }
            let row = rest[..end].trim();
            rest = rest[end..].trim_start_matches('\n');
            if let Some(name) = row.strip_prefix("|=.").or(row.strip_prefix("|=")) {
                out.push_str("<caption>");
                self.text(name.trim().trim_end_matches('|'), out);
                out.push_str("</caption>");
                continue;
            }
            let from = row.find('|').unwrap_or(0);
            let (rows, _) = look(&row[..from], true);
            // 只说这几列、这几行怎么排的，不显示。
            if row.starts_with("|^.") || row.starts_with("|-.") || row.starts_with("|~.") {
                continue;
            }
            out.push_str(&self.open("tr", &rows));
            let inside = row[from..].trim_start_matches('|');
            let lead = row[from..].len() - inside.len();
            let inside = if lead > 1 { &row[from + 1..] } else { inside };
            let inside = inside.strip_suffix('|').unwrap_or(inside);
            for c in inside.split('|') {
                let (own, used) = look(c, true);
                let (own, text) = match c[used..].strip_prefix('.') {
                    Some(t) if used > 0 && (t.is_empty() || t.starts_with(' ')) => (own, t),
                    _ => (Look::default(), c),
                };
                let tag = if own.head { "th" } else { "td" };
                out.push_str(&self.open(tag, &own));
                self.text(text.trim(), out);
                out.push_str(&format!("</{tag}>"));
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</table>\n");
    }

    fn text(&mut self, s: &str, out: &mut String) {
        if self.deep > DEEPEST {
            out.push_str(&escape(s));
            return;
        }
        self.deep += 1;
        let mut prev: Option<char> = None;
        let (mut i, mut from) = (0, 0);
        while i < s.len() {
            let rest = &s[i..];
            let Some(c) = rest.chars().next() else { break };
            if c == '\n' {
                self.plain(&s[from..i], out);
                out.push_str("<br/>");
                i += 1;
                from = i;
                prev = None;
                continue;
            }
            let mut own = String::new();
            if let Some(n) = self.markup(rest, c, prev, &mut own) {
                self.plain(&s[from..i], out);
                out.push_str(&own);
                prev = rest[..n].chars().next_back();
                i += n;
                from = i;
                continue;
            }
            prev = Some(c);
            i += c.len_utf8();
        }
        self.plain(&s[from..], out);
        self.deep -= 1;
    }

    /// 平常的字：引号、破折号、商标写成一个字。
    fn plain(&mut self, s: &str, out: &mut String) {
        let mut own = String::with_capacity(s.len());
        let mut prev = ' ';
        for c in s.chars() {
            let opens = prev.is_whitespace() || "([{-—".contains(prev);
            own.push(match c {
                '"' if opens => '“',
                '"' => '”',
                '\'' if opens => '‘',
                '\'' => '’',
                c => c,
            });
            prev = c;
        }
        for (a, b) in [
            ("(c)", "©"),
            ("(C)", "©"),
            ("(r)", "®"),
            ("(R)", "®"),
            ("(tm)", "™"),
            ("(TM)", "™"),
            ("...", "…"),
            (" -- ", " — "),
            ("--", "—"),
            (" - ", " – "),
            (" x ", " × "),
        ] {
            if own.contains(a) {
                own = own.replace(a, b);
            }
        }
        out.push_str(&escape(&own));
    }

    fn markup(&mut self, s: &str, c: char, prev: Option<char>, out: &mut String) -> Option<usize> {
        let free = prev.is_none_or(|p| !p.is_alphanumeric());
        match c {
            '<' => {
                // 直接写在文中的网页记号。
                let n = s.find('>')?;
                let own = &s[1..n];
                let named = own.trim_start_matches('/').chars().next();
                if !named.is_some_and(|c| c.is_ascii_alphabetic()) || own.contains('\n') {
                    return None;
                }
                for tag in ["pre", "code", "notextile"] {
                    if own == tag || own.starts_with(&format!("{tag} ")) {
                        let end = format!("</{tag}>");
                        let m = s.find(&end)? + end.len();
                        let own = &s[..m];
                        if tag == "notextile" {
                            self.d.w.html(&s[n + 1..m - end.len()], out);
                        } else {
                            let tail = m - end.len();
                            out.push_str(&format!("<{tag}>{}</{tag}>", escape(&own[n + 1..tail])));
                        }
                        return Some(m);
                    }
                }
                self.d.w.html(&s[..=n], out);
                Some(n + 1)
            }
            '=' => {
                let rest = s.strip_prefix("==")?;
                let n = rest.find("==").filter(|n| *n > 0)?;
                self.d.w.html(&rest[..n], out);
                Some(n + 4)
            }
            '@' if free => {
                let n = s[1..].find('@').filter(|n| *n > 0)?;
                let own = &s[1..=n];
                if own.contains('\n') {
                    return None;
                }
                out.push_str(&format!("<code>{}</code>", escape(own)));
                Some(n + 2)
            }
            '!' => {
                let rest = &s[1..];
                let (own, used) = look(rest, false);
                let rest = &rest[used..];
                let n = rest.find('!').filter(|n| *n > 3)?;
                let src = &rest[..n];
                if src.contains(char::is_whitespace) && !src.contains('(') || src.contains('\n') {
                    return None;
                }
                let (src, alt) = src.split_once('(').unwrap_or((src, ""));
                let (src, size) = src.split_once(' ').unwrap_or((src, ""));
                if !src.contains(['.', '/']) {
                    return None;
                }
                let mut attrs = String::new();
                if let Some((w, h)) = size.split_once('x')
                    && let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>())
                {
                    attrs = format!(" width=\"{w}\" height=\"{h}\"");
                }
                let mut total = 1 + used + n + 1;
                let url = s[total..].strip_prefix(':').and_then(url_long);
                let end = url.map(|u| {
                    let to = self.to(&s[total + 1..total + 1 + u]);
                    total += 1 + u;
                    self.d.w.link(&to, out)
                });
                let _ = own;
                self.d.w.image(src, alt.trim_end_matches(')'), &attrs, out);
                out.push_str(end.unwrap_or(""));
                Some(total)
            }
            '"' if free => {
                let n =
                    (1..s.len()).find(|&n| s.is_char_boundary(n) && s[n..].starts_with("\":"))?;
                let own = &s[1..n];
                if own.is_empty() || own.contains('"') || own.matches('\n').count() > 1 {
                    return None;
                }
                let long = url_long(&s[n + 2..])?;
                let to = self.to(&s[n + 2..n + 2 + long]);
                // 说明写在末尾的括号里。
                let (_, lead) = look(own, false);
                let own = own[lead..].trim_start();
                let words = match own.rfind(" (").or(own.rfind('(')) {
                    Some(i) if own.ends_with(')') && i > 0 => &own[..i],
                    _ => own,
                };
                let mut shown = String::new();
                if words == "$" {
                    shown = escape(&to);
                } else {
                    self.text(words, &mut shown);
                }
                self.d.link(&to, &shown, out);
                // 整个括在方括号里的，去掉方括号。
                Some(n + 2 + long)
            }
            '[' => {
                if let Some(n) = s[1..].find(']')
                    && n > 0
                {
                    let own = s[1..=n].trim_end_matches('!');
                    if own.chars().all(|c| c.is_ascii_digit()) && !free {
                        out.push_str("<sup class=\"fn\">");
                        self.d.link(&format!("#note-{own}"), own, out);
                        out.push_str("</sup>");
                        return Some(n + 2);
                    }
                }
                let next = s[1..].chars().next().filter(|c| *c != '[')?;
                let mut own = String::new();
                let n = self.markup(&s[1..], next, None, &mut own)?;
                if !s[1 + n..].starts_with(']') {
                    return None;
                }
                out.push_str(&own);
                Some(n + 2)
            }
            '*' | '_' | '-' | '+' | '^' | '~' | '%' | '?' => {
                // 上标下标常常紧跟着字：`x^2^`。
                let raised = matches!(c, '^' | '~') && !s[1..].starts_with(c);
                if !free && !raised {
                    return None;
                }
                let twice = c.to_string().repeat(2);
                let (mark, tag) = match c {
                    '*' if s.starts_with(&twice) => (&twice[..], "b"),
                    '_' if s.starts_with(&twice) => (&twice[..], "i"),
                    '?' => (&twice[..], "cite"),
                    '*' => ("*", "strong"),
                    '_' => ("_", "em"),
                    '-' => ("-", "del"),
                    '+' => ("+", "ins"),
                    '^' => ("^", "sup"),
                    '~' => ("~", "sub"),
                    _ => ("%", "span"),
                };
                let rest = s.strip_prefix(mark)?;
                let (own, used) = look(rest, false);
                let rest = &rest[used..];
                if rest.starts_with(char::is_whitespace) || rest.starts_with(c) {
                    return None;
                }
                let mut from = 0;
                let n = loop {
                    let n = from + rest[from..].find(mark)?;
                    let before = rest[..n].chars().next_back();
                    let after = rest[n + mark.len()..].chars().next();
                    if before.is_some_and(|c| !c.is_whitespace())
                        && after.is_none_or(|a| raised || !a.is_alphanumeric() && a != c)
                    {
                        break n;
                    }
                    from = n + mark.len();
                };
                if rest[..n].matches('\n').count() > 3
                    || !free && rest[..n].contains(char::is_whitespace)
                {
                    return None;
                }
                out.push_str(&self.open(tag, &own));
                self.text(&rest[..n], out);
                out.push_str(&format!("</{tag}>"));
                Some(2 * mark.len() + used + n)
            }
            _ if c.is_ascii_alphabetic() && free => {
                if let Some(n) = url_at(s) {
                    self.d.link(&s[..n], &escape(&s[..n]), out);
                    return Some(n);
                }
                // `缩写(全称)`。
                let n = s.find(|c: char| !c.is_ascii_uppercase() && !c.is_ascii_digit())?;
                let told = s[n..].strip_prefix('(').filter(|_| n >= 3)?;
                let end = told.find(')')?;
                out.push_str(&format!("{} ({})", &s[..n], escape(&told[..end])));
                Some(n + 1 + end + 1)
            }
            _ => None,
        }
    }

    fn to(&self, url: &str) -> String {
        let known = self.links.get(url).cloned();
        known.unwrap_or_else(|| url.to_owned())
    }
}

/// 冒号后面的网址到哪儿为止。
fn url_long(s: &str) -> Option<usize> {
    let end = s
        .find(|c: char| c.is_whitespace() || "<>\"|".contains(c))
        .unwrap_or(s.len());
    let mut own = &s[..end];
    while let Some(c) = own.chars().next_back() {
        let open = |a: char, b: char| own.matches(a).count() < own.matches(b).count();
        let loose = match c {
            ')' => open('(', ')'),
            ']' => open('[', ']'),
            c => ".,;:!?'*_".contains(c),
        };
        if !loose {
            break;
        }
        own = &own[..own.len() - c.len_utf8()];
    }
    (!own.is_empty()).then_some(own.len())
}
