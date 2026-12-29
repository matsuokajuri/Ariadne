//! Perl 的说明书 POD。

use super::{DEEPEST, Desk, blank, flush, item, lines, refs, tight, url_at};
use crate::office::xml::escape;

pub(super) fn write(text: &str, desk: &mut Desk) -> String {
    let all = lines(text, 8);
    let all = refs(&all);
    let mut p = Pod { d: desk, deep: 0 };
    let mut out = String::with_capacity(text.len() * 5 / 4);
    // 分成一段一段：空行隔开，等号起头的单独算。
    let mut parts: Vec<String> = Vec::new();
    let mut own: Vec<&str> = Vec::new();
    for l in all.iter().copied().chain([""]) {
        if blank(l) {
            if !own.is_empty() {
                parts.push(own.join("\n"));
                own.clear();
            }
        } else {
            own.push(l);
        }
    }
    // `=cut` 后面是程序，不是说明书。
    let mut on = true;
    parts.retain(|p| {
        let cut = p.starts_with("=cut");
        let sign = p.starts_with('=');
        on = !cut && (on || sign);
        on
    });
    p.blocks(&parts, 0, &mut out);
    out
}

struct Pod<'d, 'a> {
    d: &'d mut Desk<'a>,
    deep: usize,
}

/// `=名字 其余`。
fn command(p: &str) -> Option<(&str, &str)> {
    let rest = p.strip_prefix('=')?;
    if !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let n = rest.find(char::is_whitespace).unwrap_or(rest.len());
    Some((&rest[..n], rest[n..].trim()))
}

impl Pod<'_, '_> {
    /// 从第 `i` 段写起，到 `=back` 为止；返回后面从哪一段接着写。
    fn blocks(&mut self, p: &[String], mut i: usize, out: &mut String) -> usize {
        self.deep += 1;
        while i < p.len() {
            let own = p[i].as_str();
            let Some((name, rest)) = command(own) else {
                if own.starts_with(' ') {
                    // 照原样的几段连着写。
                    let mut code = vec![own];
                    while p.get(i + 1).is_some_and(|p| p.starts_with(' ')) {
                        i += 1;
                        code.push(&p[i]);
                    }
                    let code = code.join("\n\n");
                    let code: Vec<&str> = code.lines().collect();
                    self.d.w.code("perl", &flush(&code).join("\n"), out);
                } else {
                    out.push_str("<p>");
                    self.text(own, out);
                    out.push_str("</p>\n");
                }
                i += 1;
                continue;
            };
            i += 1;
            match name {
                "head1" | "head2" | "head3" | "head4" | "head5" | "head6" => {
                    let level = &name[4..];
                    out.push_str(&format!("<h{level}>"));
                    self.text(rest, out);
                    out.push_str(&format!("</h{level}>\n"));
                }
                "over" if self.deep < DEEPEST => i = self.list(p, i, out),
                "back" if self.deep > 1 => break,
                "item" if self.deep > 1 => {
                    i -= 1;
                    break;
                }
                "begin" => {
                    let format = rest.split_whitespace().next().unwrap_or("").to_owned();
                    let end = (i..p.len()).find(|&j| {
                        command(&p[j]).is_some_and(|c| c.0 == "end" && c.1.starts_with(&format))
                    });
                    let end = end.unwrap_or(p.len());
                    self.other(&format, &p[i..end].join("\n\n"), out);
                    i = end + 1;
                }
                "for" => {
                    let (format, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                    self.other(format, text, out);
                }
                "pod" | "cut" | "encoding" | "end" | "back" => {
                    // 有的把正文直接写在下一行。
                }
                _ => self.d.as_is(own, out),
            }
        }
        self.deep -= 1;
        i
    }

    /// 写给别的格式的一段：网页的用，带冒号的当说明书读，别的不管。
    fn other(&mut self, format: &str, text: &str, out: &mut String) {
        match format.trim_start_matches(':') {
            "html" | "HTML" => {
                self.d.w.html(text, out);
                out.push('\n');
            }
            _ if format.starts_with(':') => {
                out.push_str("<p>");
                self.text(text, out);
                out.push_str("</p>\n");
            }
            _ => {}
        }
    }

    fn list(&mut self, p: &[String], mut i: usize, out: &mut String) -> usize {
        // 看头一项用的什么记号。
        let first = p.get(i).and_then(|p| command(p)).filter(|c| c.0 == "item");
        let Some((_, mark)) = first else {
            out.push_str("<blockquote>");
            let i = self.blocks(p, i, out);
            out.push_str("</blockquote>\n");
            return i;
        };
        let digits = |s: &str| {
            let n = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
            let rest = s[n..].strip_prefix(['.', ')']).unwrap_or(&s[n..]);
            (n > 0 && (rest.is_empty() || rest.starts_with(char::is_whitespace)))
                .then(|| rest.trim().to_owned())
        };
        let bullet = |s: &str| {
            let rest = s.strip_prefix(['*', '-', '•', 'o'])?;
            (rest.is_empty() || rest.starts_with(char::is_whitespace))
                .then(|| rest.trim().to_owned())
        };
        let kind = if bullet(mark).is_some() || mark.is_empty() {
            '*'
        } else if digits(mark).is_some() {
            '1'
        } else {
            ':'
        };
        let (a, b) = match kind {
            '*' => ("<ul>", "</ul>\n"),
            '1' => ("<ol>", "</ol>\n"),
            _ => ("<dl>", "</dl>\n"),
        };
        out.push_str(a);
        while let Some(("item", rest)) = p.get(i).and_then(|p| command(p)) {
            i += 1;
            let text = match kind {
                '*' => bullet(rest).unwrap_or_else(|| rest.to_owned()),
                '1' => digits(rest).unwrap_or_else(|| rest.to_owned()),
                _ => rest.to_owned(),
            };
            let mut body = String::new();
            if kind == ':' {
                out.push_str("<dt>");
                self.text(&text, out);
                out.push_str("</dt>");
                i = self.blocks(p, i, &mut body);
                out.push_str(&format!("<dd>{}</dd>\n", tight(&body)));
            } else {
                if !text.is_empty() {
                    body.push_str("<p>");
                    self.text(&text, &mut body);
                    body.push_str("</p>\n");
                }
                i = self.blocks(p, i, &mut body);
                out.push_str("<li>");
                item(&body, out);
                out.push_str("</li>\n");
            }
            // 收尾的 `=back` 刚读过。
            if i > 0 && command(&p[i - 1]).is_some_and(|c| c.0 == "back") {
                break;
            }
        }
        out.push_str(b);
        i
    }

    fn text(&mut self, s: &str, out: &mut String) {
        if self.deep > DEEPEST {
            out.push_str(&escape(s));
            return;
        }
        self.deep += 1;
        let (mut i, mut from) = (0, 0);
        let mut word = false;
        while i < s.len() {
            let rest = &s[i..];
            let Some(c) = rest.chars().next() else { break };
            let mut own = String::new();
            let used = if c.is_ascii_uppercase() && rest[1..].starts_with('<') {
                self.code(rest, c, &mut own)
            } else if !word && c.is_ascii_lowercase() {
                url_at(rest).inspect(|n| self.d.link(&rest[..*n], &escape(&rest[..*n]), &mut own))
            } else {
                None
            };
            if let Some(n) = used {
                out.push_str(&escape(&s[from..i]));
                out.push_str(&own);
                i += n;
                from = i;
                word = false;
                continue;
            }
            word = c.is_alphanumeric();
            i += c.len_utf8();
        }
        out.push_str(&escape(&s[from..]));
        self.deep -= 1;
    }

    /// `C<…>`、`C<< … >>`。
    fn code(&mut self, s: &str, c: char, out: &mut String) -> Option<usize> {
        let open = s[1..].len() - s[1..].trim_start_matches('<').len();
        let from = 1 + open;
        let (own, used) = if open > 1 {
            let end = format!(" {}", ">".repeat(open));
            let n = s[from..].find(&end)?;
            (s[from..from + n].trim(), from + n + end.len())
        } else {
            let mut deep = 0;
            let mut last = ' ';
            let n = s[1..].char_indices().find_map(|(i, c)| {
                match c {
                    '<' if last.is_ascii_uppercase() || deep == 0 => deep += 1,
                    '>' if deep == 1 => return Some(i),
                    '>' => deep -= 1,
                    _ => {}
                }
                last = c;
                None
            })?;
            (&s[2..1 + n], n + 2)
        };
        let tag = match c {
            'B' => "b",
            'I' => "em",
            'C' => "code",
            'F' => "em",
            'S' => {
                let mut inside = String::new();
                self.text(own, &mut inside);
                out.push_str(&inside);
                return Some(used);
            }
            'X' | 'Z' => return Some(used),
            'E' => {
                let named = match own {
                    "lt" => "<",
                    "gt" => ">",
                    "sol" => "/",
                    "verbar" => "|",
                    _ => "",
                };
                if !named.is_empty() {
                    out.push_str(&escape(named));
                    return Some(used);
                }
                let code = own
                    .strip_prefix("0x")
                    .map(|h| u32::from_str_radix(h, 16).ok())
                    .unwrap_or_else(|| own.parse().ok());
                match code.and_then(char::from_u32) {
                    Some(c) => out.push_str(&escape(&c.to_string())),
                    None => {
                        let own = specular_epub::unescape(&format!("&{own};"));
                        out.push_str(&escape(&own));
                    }
                }
                return Some(used);
            }
            'L' => {
                let (words, to) = own.split_once('|').unwrap_or(("", own));
                let mut shown = String::new();
                let web = url_at(to) == Some(to.len());
                let (page, place) = match to.split_once('/') {
                    Some((p, s)) if !web => (p, s.trim_matches('"')),
                    _ => (to, ""),
                };
                if !words.is_empty() {
                    self.text(words, &mut shown);
                } else if page.is_empty() || place.is_empty() {
                    shown = escape(if place.is_empty() { page } else { place });
                } else {
                    shown = format!("{} § {}", escape(page), escape(place));
                }
                if web {
                    self.d.link(to, &shown, out);
                } else if page.is_empty() {
                    self.d.link(&format!("#{place}"), &shown, out);
                } else {
                    let url = format!("https://metacpan.org/pod/{page}");
                    self.d.link(&url, &shown, out);
                }
                return Some(used);
            }
            _ => return None,
        };
        out.push_str(&format!("<{tag}>"));
        self.text(own, out);
        out.push_str(&format!("</{tag}>"));
        Some(used)
    }
}
