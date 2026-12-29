//! reStructuredText，连同 Sphinx 加的那些。

use std::collections::{HashMap, HashSet, VecDeque};

use specular_textdoc::markdown::{TOC, anchor};

use super::table::{self, Grid};
use super::{
    DEEPEST, Desk, alert, blank, columns, flush, indent, item, lines, ordered, refs, roman, tight,
    under, url_at,
};
use crate::office::xml::escape;

pub(super) fn write(text: &str, desk: &mut Desk) -> String {
    let all = lines(text, 8);
    let all = refs(&all);
    let mut r = Rst {
        d: desk,
        styles: Vec::new(),
        places: HashMap::new(),
        titles: HashMap::new(),
        subs: HashMap::new(),
        nameless: VecDeque::new(),
        notes: HashMap::new(),
        unnamed: VecDeque::new(),
        signs: VecDeque::new(),
        lang: String::new(),
        role: String::new(),
        roles: HashMap::new(),
        marks: String::new(),
        deep: 0,
    };
    r.gather(&all);
    let mut out = String::with_capacity(text.len() * 5 / 4);
    r.blocks(&all, &mut out);
    out
}

/// 文中 `|名字|` 换成什么。
#[derive(Clone)]
struct Sub {
    kind: String,
    words: String,
    opts: Vec<(String, String)>,
}

struct Rst<'d, 'a> {
    d: &'d mut Desk<'a>,
    /// 标题上下的线是哪一种，按出现的先后算第几级。
    styles: Vec<(char, bool)>,
    /// 名字指着哪儿。
    places: HashMap<String, String>,
    /// 记号后面跟着的标题。
    titles: HashMap<String, String>,
    subs: HashMap<String, Sub>,
    /// 没有名字的网址，按先后用。
    nameless: VecDeque<String>,
    /// 脚注写成什么。
    notes: HashMap<String, String>,
    /// 自动编号、没有名字的脚注，文中按先后用；用记号的也是。
    unnamed: VecDeque<String>,
    signs: VecDeque<String>,
    /// 代码平常是什么语言。
    lang: String,
    /// 单个反引号平常是什么意思。
    role: String,
    roles: HashMap<String, String>,
    /// 还没写出去的记号。
    marks: String,
    deep: usize,
}

const SIGNS: [char; 10] = ['*', '†', '‡', '§', '¶', '#', '♠', '♥', '♦', '♣'];

/// 一整行都是同一个标点。
fn rule(l: &str) -> Option<char> {
    let c = l.chars().next().filter(char::is_ascii_punctuation)?;
    (l.len() > 1 && l.chars().all(|x| x == c)).then_some(c)
}

/// 名字不分大小写，空白都一样。
fn key(name: &str) -> String {
    let name = name.replace('\\', "").to_lowercase();
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 从 `i` 起是不是标题：写的什么、哪一种线、占几行。
fn title<'t>(l: &[&'t str], i: usize) -> Option<(&'t str, (char, bool), usize)> {
    let own = l[i];
    if let Some(c) = rule(own) {
        let (text, low) = (*l.get(i + 1)?, *l.get(i + 2)?);
        let fits = !blank(text) && rule(low) == Some(c) && low.len() == own.len();
        return fits.then(|| (text.trim(), (c, true), 3));
    }
    let low = *l.get(i + 1)?;
    let c = rule(low).filter(|_| indent(own) == 0 && !blank(own))?;
    let long = low.len() >= 4 || low.len() >= columns(own);
    (long && !own.starts_with(".. ")).then(|| (own.trim(), (c, false), 2))
}

/// `:名字: 内容`；后面直接跟着反引号的是文中的写法，不算。
fn field(l: &str) -> Option<(&str, &str)> {
    let rest = l.trim_start().strip_prefix(':')?;
    let mut from = 0;
    loop {
        let i = from + rest[from..].find(':')?;
        if i > 0 && !rest[..i].ends_with('\\') {
            let (name, after) = (&rest[..i], &rest[i + 1..]);
            let fine = after.is_empty() || after.starts_with(' ');
            return (fine && !name.starts_with(' ') && !name.contains('`'))
                .then(|| (name, after.trim()));
        }
        from = i + 1;
    }
}

/// 列表的记号：哪一种、第几、占几格。
fn bullet(l: &str) -> Option<(char, u32, usize)> {
    let mut chars = l.chars();
    let c = chars.next()?;
    let rest = chars.as_str();
    if "*+-•‣⁃".contains(c) && (rest.is_empty() || rest.starts_with(' ')) {
        let gap = if rest.is_empty() { 1 } else { indent(rest) };
        return Some(('-', 0, c.len_utf8() + gap));
    }
    let open = usize::from(l.starts_with('('));
    let own = &l[open..];
    let n = own.find(['.', ')'])?;
    let (mark, after) = (&own[..n], &own[n + 1..]);
    if open == 1 && own.as_bytes()[n] == b'.' || !(after.is_empty() || after.starts_with(' ')) {
        return None;
    }
    let (kind, at) = if mark == "#" {
        ('#', 1)
    } else if let Ok(v) = mark.parse::<u32>() {
        ('1', v)
    } else if mark.len() > 1 || matches!(mark, "i" | "I") {
        let upper = mark.starts_with(|c: char| c.is_ascii_uppercase());
        (if upper { 'I' } else { 'i' }, roman(mark)?)
    } else {
        let c = mark.chars().next().filter(char::is_ascii_alphabetic)?;
        let upper = c.is_ascii_uppercase();
        let at = c.to_ascii_lowercase() as u32 - 96;
        (if upper { 'A' } else { 'a' }, at)
    };
    let gap = if after.is_empty() { 1 } else { indent(after) };
    Some((kind, at, open + n + 1 + gap))
}

/// 命令行的一个选项：`-a, --all=X  说明`。
fn option(l: &str) -> Option<(&str, &str)> {
    let first = l.starts_with('-') || l.starts_with('/');
    let (own, told) = l.split_once("  ").unwrap_or((l, ""));
    let fits = first
        && own.split(", ").all(|o| {
            let name = o.trim_start_matches(['-', '/']);
            let dashes = o.len() - name.len();
            (1..=2).contains(&dashes)
                && name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '?')
                && name.split([' ', '=']).count() <= 2
        });
    fits.then(|| (own, told.trim()))
}

struct Direct<'t> {
    name: String,
    /// 名字后面的几行。
    lead: Vec<&'t str>,
    opts: Vec<(String, String)>,
    body: Vec<&'t str>,
}

impl Direct<'_> {
    fn arg(&self) -> String {
        self.lead.join(" ").trim().to_owned()
    }

    fn opt(&self, name: &str) -> Option<&str> {
        let own = self.opts.iter().find(|o| o.0 == name)?;
        Some(&own.1)
    }
}

/// `名字:: 内容`。
fn direct<'t>(rest: &'t str, under: &[&'t str]) -> Option<Direct<'t>> {
    let (name, arg) = rest.split_once("::")?;
    let named = |c: char| c.is_alphanumeric() || "-_+:.".contains(c);
    if name.is_empty() || !name.chars().all(named) || !(arg.is_empty() || arg.starts_with(' ')) {
        return None;
    }
    let mut d = Direct {
        name: name.to_lowercase(),
        lead: Vec::new(),
        opts: Vec::new(),
        body: Vec::new(),
    };
    if !blank(arg) {
        d.lead.push(arg.trim());
    }
    let mut i = 0;
    while i < under.len() && !blank(under[i]) && field(under[i]).is_none() {
        d.lead.push(under[i].trim());
        i += 1;
    }
    while i < under.len() && !blank(under[i]) {
        match field(under[i]) {
            Some((k, v)) if indent(under[i]) == 0 => d.opts.push((k.to_lowercase(), v.to_owned())),
            _ => match d.opts.last_mut() {
                Some(o) => o.1 = format!("{} {}", o.1, under[i].trim()).trim().to_owned(),
                None => break,
            },
        }
        i += 1;
    }
    d.body = flush(&under[i.min(under.len())..]);
    Some(d)
}

/// 命令下面缩进的几行，和后面从哪一行接着读。
fn below<'t>(l: &[&'t str], i: usize) -> (Vec<&'t str>, usize) {
    let (own, next) = under(l, i + 1, indent(l[i]) + 1);
    // 前面空了的行，要留着：分得开说明和正文。
    let least = own.iter().filter(|l| !blank(l)).map(|l| indent(l)).min();
    let least = least.unwrap_or(0);
    let own = own.iter().map(|l| l.get(least..).unwrap_or("")).collect();
    (own, next)
}

/// 提示框的名字和颜色；不是提示框的返回 `None`。
fn notice(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "note" => ("note", "Note"),
        "seealso" => ("note", "See also"),
        "todo" => ("note", "Todo"),
        "hint" => ("tip", "Hint"),
        "tip" => ("tip", "Tip"),
        "important" => ("important", "Important"),
        "attention" => ("warning", "Attention"),
        "warning" => ("warning", "Warning"),
        "caution" => ("caution", "Caution"),
        "danger" => ("caution", "Danger"),
        "error" => ("caution", "Error"),
        _ => return None,
    })
}

/// 说明程序里一样东西的：函数、类、选项……
const OBJECTS: &[&str] = &[
    "function",
    "method",
    "classmethod",
    "staticmethod",
    "class",
    "exception",
    "attribute",
    "property",
    "data",
    "module",
    "decorator",
    "option",
    "envvar",
    "describe",
    "object",
    "confval",
    "type",
    "struct",
    "union",
    "enum",
    "enum-class",
    "enumerator",
    "var",
    "member",
    "macro",
    "concept",
    "namespace",
    "program",
    "cmdoption",
    "directive",
    "role",
    "signal",
    "setting",
];

/// 说给排版程序听的，纸上看不到。
const SILENT: &[&str] = &[
    "class",
    "role",
    "meta",
    "sectnum",
    "section-numbering",
    "tabularcolumns",
    "index",
    "currentmodule",
    "py:currentmodule",
    "module",
    "py:module",
    "sectionauthor",
    "codeauthor",
    "target-notes",
    "header",
    "footer",
    "default-domain",
    "testsetup",
    "testcleanup",
    "footbibliography",
    "program",
];

/// 只是把里面的东西装在一起。
const PLAIN: &[&str] = &[
    "container",
    "compound",
    "only",
    "ifconfig",
    "tabs",
    "grid",
    "grid-item",
    "tab-set",
    "hlist",
    "centered",
    "compat",
    "cssclass",
    "rst-class",
];

impl Rst<'_, '_> {
    /// 先读一遍：名字、脚注、替换。
    fn gather(&mut self, l: &[&str]) {
        let mut i = 0;
        let mut free: Vec<(usize, bool)> = Vec::new();
        let mut used = HashSet::new();
        let mut nth = 0;
        let mut symbols = 0;
        let mut autos: Vec<Option<String>> = Vec::new();
        while i < l.len() {
            let own = l[i].trim_start();
            if let Some(url) = own.strip_prefix("__ ") {
                self.nameless.push_back(url.trim().to_owned());
            }
            let Some(rest) = own.strip_prefix(".. ") else {
                i += 1;
                continue;
            };
            let rest = rest.trim();
            let (more, _) = below(l, i);
            if let Some(rest) = rest.strip_prefix("_").filter(|r| !r.starts_with(' ')) {
                let (name, url) = place(rest);
                let more = more.iter().take_while(|l| !blank(l)).map(|l| l.trim());
                let url: String = std::iter::once(url).chain(more).collect();
                if name == "_" {
                    self.nameless.push_back(url);
                } else if url.is_empty() {
                    let own = key(&name);
                    self.places.insert(own.clone(), format!("#{own}"));
                    let next = (i + 1..l.len())
                        .find(|&j| !blank(l[j]) && !l[j].trim_start().starts_with(".. _"));
                    if let Some(t) = next.and_then(|j| title(l, j)) {
                        self.titles.insert(own, t.0.to_owned());
                    } else if let Some(t) = next.and_then(|j| captioned(l, j)) {
                        self.titles.insert(own, t);
                    }
                } else {
                    self.places.insert(key(&name), url);
                }
            } else if let Some((name, _)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
                match name {
                    "*" => {
                        let n = symbols / SIGNS.len() + 1;
                        let s = SIGNS[symbols % SIGNS.len()].to_string().repeat(n);
                        symbols += 1;
                        self.signs.push_back(s);
                    }
                    "#" => autos.push(None),
                    _ if name.starts_with('#') => autos.push(Some(name.to_lowercase())),
                    _ => {
                        if let Ok(n) = name.parse::<usize>() {
                            used.insert(n);
                        }
                        self.notes.insert(name.to_lowercase(), name.to_owned());
                    }
                }
            } else if let Some((name, rest)) =
                rest.strip_prefix('|').and_then(|r| r.split_once('|'))
            {
                let made = direct(rest.trim_start(), &more).map(|d| {
                    let mut words = d.arg();
                    if d.name == "replace" && !d.body.is_empty() {
                        words = format!("{words} {}", d.body.join(" "));
                    }
                    Sub {
                        kind: d.name,
                        words,
                        opts: d.opts,
                    }
                });
                if let Some(s) = made {
                    self.subs.insert(name.to_lowercase(), s);
                }
            } else if let Some(d) = direct(rest, &more).filter(|d| d.name == "role") {
                let arg = d.arg();
                let (name, base) = arg.split_once('(').unwrap_or((&arg, ""));
                let base = base.trim_end_matches(')').trim();
                self.roles.insert(name.trim().to_lowercase(), base.into());
            }
            i += 1;
        }
        for name in autos {
            loop {
                nth += 1;
                if !used.contains(&nth) {
                    break;
                }
            }
            free.push((nth, name.is_some()));
            match name {
                Some(name) => {
                    self.notes.insert(name, nth.to_string());
                }
                None => self.unnamed.push_back(nth.to_string()),
            }
        }
    }

    fn blocks(&mut self, l: &[&str], out: &mut String) {
        if self.deep > DEEPEST {
            return self.d.as_is(&l.join("\n"), out);
        }
        self.deep += 1;
        let mut i = 0;
        while i < l.len() {
            i = self.block(l, i, out);
        }
        self.deep -= 1;
        if self.deep == 0 {
            out.push_str(&std::mem::take(&mut self.marks));
        }
    }

    /// 里面的一份，单独写好。
    fn inner(&mut self, l: &[&str]) -> String {
        let mut out = String::new();
        self.blocks(l, &mut out);
        out
    }

    fn para(&mut self, text: &str, out: &mut String) {
        if blank(text) {
            return;
        }
        out.push_str("<p>");
        out.push_str(&std::mem::take(&mut self.marks));
        self.text(text, out);
        out.push_str("</p>\n");
    }

    /// 从 `i` 起的一段；返回下一段从哪一行起。
    fn block(&mut self, l: &[&str], i: usize, out: &mut String) -> usize {
        let own = l[i];
        if blank(own) {
            return i + 1;
        }
        if indent(own) > 0 {
            let (inside, next) = under(l, i, 1);
            self.quote(&flush(&inside), out);
            return next;
        }
        if own == ".." || own.starts_with(".. ") {
            return self.explicit(l, i, out);
        }
        if own.starts_with("__ ") {
            return i + 1;
        }
        if let Some((text, style, n)) = title(l, i) {
            let known = self.styles.iter().position(|s| *s == style);
            let level = known.unwrap_or_else(|| {
                self.styles.push(style);
                self.styles.len() - 1
            });
            let level = (level + 1).min(6);
            out.push_str(&format!("<h{level}>"));
            out.push_str(&std::mem::take(&mut self.marks));
            self.text(text, out);
            out.push_str(&format!("</h{level}>\n"));
            return i + n;
        }
        if rule(own).is_some() && own.len() >= 4 && l.get(i + 1).is_none_or(|l| blank(l)) {
            out.push_str("<hr/>\n");
            return i + 1;
        }
        if own.starts_with("+-") || own.starts_with("+=") {
            let n = l[i..].iter().take_while(|l| l.starts_with(['+', '|']));
            let n = n.count();
            if let Some(g) = table::boxed(&l[i..i + n]) {
                self.table(&g, "", out);
                return i + n;
            }
        }
        if table::ruled(own, '=').is_some_and(|c| c.len() > 1) {
            let last = (i + 1..l.len()).find(|&j| {
                table::ruled(l[j], '=').is_some() && l.get(j + 1).is_none_or(|l| blank(l))
            });
            if let Some(j) = last
                && let Some(g) = table::open(&l[i..=j])
            {
                self.table(&g, "", out);
                return j + 1;
            }
        }
        if bullet(own).is_some_and(|b| fits(l, i, b)) {
            return self.list(l, i, out);
        }
        if field(own).is_some() {
            return self.fields(l, i, out);
        }
        if let Some((_, told)) = option(own)
            && (!told.is_empty() || l.get(i + 1).is_some_and(|l| indent(l) > 0))
        {
            return self.options(l, i, out);
        }
        if own == "|" || own.starts_with("| ") {
            return self.verse(l, i, out);
        }
        if own.starts_with(">>> ") {
            let n = l[i..].iter().take_while(|l| !blank(l)).count();
            self.d.w.code("pycon", &l[i..i + n].join("\n"), out);
            return i + n;
        }
        if l.get(i + 1).is_some_and(|l| !blank(l) && indent(l) > 0) {
            return self.terms(l, i, out);
        }
        let n = (l[i..].iter())
            .take_while(|l| !blank(l) && indent(l) == 0)
            .count();
        let text = l[i..i + n].join("\n");
        let i = i + n;
        let Some(before) = text.strip_suffix("::") else {
            self.para(&text, out);
            return i;
        };
        // 后面是一段照原样的。
        if before.ends_with([' ', '\n']) || before.is_empty() {
            self.para(before.trim_end(), out);
        } else {
            self.para(&format!("{before}:"), out);
        }
        self.literal(l, i, out)
    }

    /// 说明了照原样的一段：缩进的，或者每行都用同一个标点开头。
    fn literal(&mut self, l: &[&str], i: usize, out: &mut String) -> usize {
        let Some(from) = (i..l.len()).find(|&j| !blank(l[j])) else {
            return l.len();
        };
        let (code, next) = if indent(l[from]) > 0 {
            let (code, next) = under(l, from, 1);
            (flush(&code), next)
        } else {
            let mark = l[from].chars().next().filter(char::is_ascii_punctuation);
            let Some(mark) = mark else { return i };
            let n = l[from..].iter().take_while(|l| l.starts_with(mark));
            let n = n.count();
            (l[from..from + n].to_vec(), from + n)
        };
        let lang = self.lang.clone();
        self.d.w.code(&lang, &code.join("\n"), out);
        next
    }

    fn quote(&mut self, l: &[&str], out: &mut String) {
        // 最后一段以横线起头的，是谁说的。
        let from = (0..l.len())
            .rev()
            .find(|&i| i == 0 || blank(l[i - 1]))
            .unwrap_or(0);
        let who = (l.get(from).filter(|_| from > 0))
            .and_then(|t| {
                t.strip_prefix("--")
                    .or_else(|| t.strip_prefix('—'))
                    .filter(|t| !t.starts_with('-'))
            })
            .map(|t| {
                let rest = l[from + 1..].iter().map(|l| l.trim());
                std::iter::once(t.trim()).chain(rest).collect::<Vec<_>>()
            });
        out.push_str("<blockquote>");
        let own = if who.is_some() { &l[..from] } else { l };
        self.blocks(own, out);
        if let Some(who) = who {
            out.push_str("<p style=\"text-align:right\">— ");
            self.text(&who.join(" "), out);
            out.push_str("</p>\n");
        }
        out.push_str("</blockquote>\n");
    }

    fn list(&mut self, l: &[&str], mut i: usize, out: &mut String) -> usize {
        let (kind, start, _) = bullet(l[i]).unwrap_or(('-', 0, 2));
        out.push_str(&match kind {
            '-' => "<ul>".to_owned(),
            k => ordered(k, start),
        });
        while i < l.len() {
            if blank(l[i]) {
                i += 1;
                continue;
            }
            let Some((_, _, wide)) = bullet(l[i]).filter(|b| b.0 == kind || b.0 == '#') else {
                break;
            };
            let (more, next) = under(l, i + 1, wide.min(4));
            let mut own = vec![l[i].get(wide..).unwrap_or("")];
            let least = more.iter().filter(|l| !blank(l)).map(|l| indent(l)).min();
            let cut = least.unwrap_or(wide).min(wide);
            own.extend(more.iter().map(|l| l.get(cut..).unwrap_or("")));
            out.push_str("<li>");
            let body = self.inner(&own);
            item(&body, out);
            out.push_str("</li>\n");
            i = next.max(i + 1);
        }
        out.push_str(if kind == '-' { "</ul>\n" } else { "</ol>\n" });
        i
    }

    fn fields(&mut self, l: &[&str], mut i: usize, out: &mut String) -> usize {
        out.push_str("<table class=\"front\">");
        while i < l.len() {
            if blank(l[i]) {
                i += 1;
                continue;
            }
            let Some((name, value)) = field(l[i]) else {
                break;
            };
            let (more, next) = below(l, i);
            let mut own = vec![value];
            own.extend(more);
            out.push_str("<tr><td><b>");
            self.text(name, out);
            out.push_str("</b></td><td>");
            if own.iter().filter(|l| !blank(l)).count() == 1 {
                // 只有一行的就是一句话：`A. Writer` 是名字，不是第一条。
                let one = own.iter().find(|l| !blank(l)).map_or("", |l| l.trim());
                self.text(one, out);
            } else {
                let body = self.inner(&own);
                out.push_str(tight(&body));
            }
            out.push_str("</td></tr>\n");
            i = next.max(i + 1);
        }
        out.push_str("</table>\n");
        i
    }

    fn options(&mut self, l: &[&str], mut i: usize, out: &mut String) -> usize {
        out.push_str("<dl>");
        while i < l.len() {
            if blank(l[i]) {
                i += 1;
                continue;
            }
            let Some((name, told)) = option(l[i]) else {
                break;
            };
            let (more, next) = below(l, i);
            let mut own = vec![told];
            own.extend(more);
            out.push_str(&format!("<dt><code>{}</code></dt><dd>", escape(name)));
            let body = self.inner(&own);
            out.push_str(tight(&body));
            out.push_str("</dd>\n");
            i = next.max(i + 1);
        }
        out.push_str("</dl>\n");
        i
    }

    /// 一行一行的，前面都有竖线。
    fn verse(&mut self, l: &[&str], mut i: usize, out: &mut String) -> usize {
        out.push_str("<p>");
        let mut first = true;
        while i < l.len() && (l[i] == "|" || l[i].starts_with("| ")) {
            let own = l[i][1..].strip_prefix(' ').unwrap_or("");
            let mut text = own.trim_start().to_owned();
            let gap = own.len() - text.len();
            i += 1;
            while i < l.len() && !blank(l[i]) && indent(l[i]) > 0 {
                text = format!("{text} {}", l[i].trim());
                i += 1;
            }
            if !std::mem::take(&mut first) {
                out.push_str("<br/>");
            }
            out.push_str(&"&#160;".repeat(gap));
            self.text(&text, out);
        }
        out.push_str("</p>\n");
        i
    }

    /// 一行说的是什么，下面缩进的是解释。
    fn terms(&mut self, l: &[&str], mut i: usize, out: &mut String) -> usize {
        out.push_str("<dl>");
        while i < l.len() {
            if blank(l[i]) {
                i += 1;
                continue;
            }
            let has = l.get(i + 1).is_some_and(|l| !blank(l) && indent(l) > 0);
            let other = l[i].starts_with(".. ") || bullet(l[i]).is_some_and(|b| fits(l, i, b));
            if !has || indent(l[i]) > 0 || other || field(l[i]).is_some() {
                break;
            }
            out.push_str("<dt>");
            out.push_str(&std::mem::take(&mut self.marks));
            // 冒号后面是哪一类。
            for (n, part) in l[i].split(" : ").enumerate() {
                if n > 0 {
                    out.push_str(" : <i>");
                }
                self.text(part.trim_end_matches("::"), out);
                if n > 0 {
                    out.push_str("</i>");
                }
            }
            out.push_str("</dt><dd>");
            let (own, next) = under(l, i + 1, 1);
            if l[i].ends_with("::") {
                let lang = self.lang.clone();
                self.d.w.code(&lang, &flush(&own).join("\n"), out);
            } else {
                let body = self.inner(&flush(&own));
                out.push_str(tight(&body));
            }
            out.push_str("</dd>\n");
            i = next;
        }
        out.push_str("</dl>\n");
        i
    }

    fn table(&mut self, g: &Grid, caption: &str, out: &mut String) {
        out.push_str("<table>");
        if !caption.is_empty() {
            out.push_str("<caption>");
            out.push_str(&std::mem::take(&mut self.marks));
            self.text(caption, out);
            out.push_str("</caption>");
        }
        for (i, row) in g.rows.iter().enumerate() {
            if i == 0 && g.head > 0 {
                out.push_str("<thead>");
            } else if i == g.head {
                out.push_str("<tbody>");
            }
            out.push_str("<tr>");
            let tag = if i < g.head { "th" } else { "td" };
            for c in row {
                out.push_str(&format!("<{tag}"));
                if c.across > 1 {
                    out.push_str(&format!(" colspan=\"{}\"", c.across));
                }
                if c.down > 1 {
                    out.push_str(&format!(" rowspan=\"{}\"", c.down));
                }
                out.push('>');
                let own = refs(&c.lines);
                let body = self.inner(&flush(&own));
                out.push_str(tight(&body));
                out.push_str(&format!("</{tag}>"));
            }
            out.push_str("</tr>\n");
            if i + 1 == g.head {
                out.push_str("</thead>");
            }
        }
        if g.rows.len() > g.head {
            out.push_str("</tbody>");
        }
        out.push_str("</table>\n");
    }

    /// 两个点起头的。
    fn explicit(&mut self, l: &[&str], i: usize, out: &mut String) -> usize {
        let rest = l[i][2..].trim();
        let (more, next) = below(l, i);
        // 记号、网址、替换，先前读过了。
        if let Some(rest) = rest.strip_prefix('_').filter(|r| !r.is_empty()) {
            let (name, url) = place(rest);
            if name != "_" && url.is_empty() && more.iter().all(|l| blank(l)) {
                self.marks.push_str(&anchor(&key(&name)));
            }
            return next;
        }
        if rest.starts_with('|') {
            return next;
        }
        if let Some((name, first)) = rest.strip_prefix('[').and_then(|r| r.split_once(']'))
            && !name.is_empty()
            && !name.contains(' ')
        {
            return self.note(l, i, name, first.trim(), out).unwrap_or(next);
        }
        // 别的都是写给自己看的。
        if let Some(d) = direct(rest, &more) {
            let from = l[i..next].join("\n");
            self.command(d, &more, &from, out);
        }
        next
    }

    /// 一条接一条的脚注，排在一起。
    fn note(
        &mut self,
        l: &[&str],
        i: usize,
        name: &str,
        first: &str,
        out: &mut String,
    ) -> Option<usize> {
        let (more, next) = below(l, i);
        let shown = match name {
            // 正文里先用、注释后写的，按写的先后。
            "#" | "*" => self.numbered(name == "*"),
            _ => self.notes.get(&name.to_lowercase()).cloned()?,
        };
        let mut own = vec![first];
        own.extend(more);
        let body = self.inner(&own);
        out.push_str(&format!(
            "<div class=\"fn\"><p>{}[{}] ",
            anchor(&format!("note-{shown}")),
            escape(&shown)
        ));
        match body.strip_prefix("<p>") {
            Some(rest) => out.push_str(rest),
            None => {
                out.push_str("</p>\n");
                out.push_str(&body);
            }
        }
        out.push_str("</div>\n");
        Some(next)
    }

    /// 自动编号的下一条脚注。
    fn numbered(&mut self, sign: bool) -> String {
        let which = if sign { "*notes" } else { "#notes" };
        let n = (self.notes.get(which)).map_or(0, |n| n.parse::<usize>().unwrap_or(0));
        self.notes.insert(which.into(), (n + 1).to_string());
        let all = if sign { &self.signs } else { &self.unnamed };
        all.get(n).cloned().unwrap_or_else(|| "?".into())
    }

    fn command(&mut self, d: Direct, more: &[&str], from: &str, out: &mut String) {
        let bare = d.name.rsplit(':').next().unwrap_or("");
        let arg = d.arg();
        // 名字后面的话也是正文的。
        let whole = || {
            let mut all = d.lead.clone();
            all.push("");
            all.extend(d.body.iter().copied());
            all
        };
        if let Some((style, name)) = notice(&d.name) {
            // 接在名字后面的那一行，和下面的一样算正文。
            let next = more.iter().take_while(|l| !blank(l) && field(l).is_none());
            let first = d.lead.len().saturating_sub(next.count());
            let mut own: Vec<&str> = d.lead[..first.min(1)].to_vec();
            own.extend(more.iter().skip_while(|l| field(l).is_some()));
            let body = self.inner(&own);
            return alert(style, name, &body, out);
        }
        match d.name.as_str() {
            "admonition" | "topic" | "sidebar" => {
                let mut title = String::new();
                self.text(&arg, &mut title);
                let body = self.inner(&d.body);
                alert("note", &title, &body, out);
            }
            "versionadded" | "versionchanged" | "deprecated" | "versionremoved" => {
                let (version, rest) = arg.split_once(' ').unwrap_or((&arg, ""));
                let what = match d.name.as_str() {
                    "versionadded" => "New in version",
                    "versionchanged" => "Changed in version",
                    "deprecated" => "Deprecated since version",
                    _ => "Removed in version",
                };
                out.push_str(&format!("<p><i>{what} {}:</i> ", escape(version)));
                self.text(rest, out);
                out.push_str("</p>\n");
                self.blocks(&d.body, out);
            }
            "image" => {
                out.push_str("<p>");
                out.push_str(&std::mem::take(&mut self.marks));
                self.picture(&arg, &d.opts, out);
                out.push_str("</p>\n");
            }
            "figure" => {
                out.push_str("<div style=\"text-align:center\"><p>");
                out.push_str(&std::mem::take(&mut self.marks));
                self.picture(&arg, &d.opts, out);
                out.push_str("</p>\n");
                self.blocks(&d.body, out);
                out.push_str("</div>\n");
            }
            "code" | "code-block" | "sourcecode" | "code-cell" | "prompt" | "ipython" => {
                self.caption(d.opt("caption"), out);
                let lang = if arg.is_empty() {
                    self.lang.clone()
                } else {
                    arg
                };
                self.d.w.code(&lang, &d.body.join("\n"), out);
            }
            "doctest" | "testcode" => self.d.w.code("pycon", &d.body.join("\n"), out),
            "testoutput" | "productionlist" => {
                let mut own = d.lead.clone();
                own.extend(d.body.iter().copied());
                self.d.w.code("", &own.join("\n"), out);
            }
            "highlight" => self.lang = if arg == "none" { String::new() } else { arg },
            "default-role" => self.role = arg,
            "literalinclude" => {
                self.caption(d.opt("caption"), out);
                match self.d.piece(&arg) {
                    Some(text) => {
                        let text = chosen(&text, &d);
                        let ext = arg.rsplit('.').next().unwrap_or("").to_owned();
                        let lang = d.opt("language").map_or(ext, str::to_owned);
                        self.d.w.code(&lang, &text, out);
                    }
                    None => self.d.as_is(from, out),
                }
            }
            "include" => match self.d.piece(&arg) {
                Some(text) => {
                    let text = chosen(&text, &d);
                    if d.opt("literal").is_some() || d.opt("code").is_some() {
                        let lang = d.opt("code").unwrap_or("").to_owned();
                        return self.d.w.code(&lang, &text, out);
                    }
                    let all = lines(&text, 8);
                    let all = refs(&all);
                    self.gather(&all);
                    self.blocks(&all, out);
                }
                None => self.d.as_is(from, out),
            },
            "math" => {
                let mut own = d.lead.clone();
                own.push("");
                own.extend(d.body.iter().copied());
                let whole = own.join("\n");
                for one in whole.split("\n\n").filter(|p| !blank(p)) {
                    let one = one.trim();
                    let split = one.contains("\\\\") || one.contains('&');
                    let one = if split && !one.contains("\\begin") {
                        format!("\\begin{{aligned}}{one}\\end{{aligned}}")
                    } else {
                        one.to_owned()
                    };
                    self.d.w.formula(&one, true, out);
                }
            }
            "contents" => out.push_str(TOC),
            "toctree" => {
                self.caption(d.opt("caption"), out);
                out.push_str("<ul>");
                for l in d.body.iter().filter(|l| !blank(l)) {
                    out.push_str("<li>");
                    self.doc(l.trim(), out);
                    out.push_str("</li>\n");
                }
                out.push_str("</ul>\n");
            }
            "table" => {
                let mut own = String::new();
                self.blocks(&d.body, &mut own);
                match own.strip_prefix("<table>").filter(|_| !arg.is_empty()) {
                    Some(rest) => {
                        out.push_str("<table><caption>");
                        self.text(&arg, out);
                        out.push_str("</caption>");
                        out.push_str(rest);
                    }
                    None => out.push_str(&own),
                }
            }
            "csv-table" => {
                let text = match d.opt("file") {
                    Some(f) => match self.d.piece(f) {
                        Some(t) => t,
                        None => return self.d.as_is(from, out),
                    },
                    None => d.body.join("\n"),
                };
                let by = match d.opt("delim") {
                    Some("tab") => '\t',
                    Some("space") => ' ',
                    Some(s) => s.chars().next().unwrap_or(','),
                    None => ',',
                };
                let quote = d.opt("quote").and_then(|q| q.chars().next());
                let quote = quote.unwrap_or('"');
                let mut rows = Vec::new();
                let mut head = number(d.opt("header-rows"));
                if let Some(h) = d.opt("header") {
                    rows.extend(table::commas(h, by, quote));
                    head += 1;
                }
                rows.extend(table::commas(&text, by, quote));
                let row = |r: Vec<String>| {
                    r.into_iter()
                        .map(|c| table::Cell {
                            down: 1,
                            across: 1,
                            lines: lines(&c, 8),
                        })
                        .collect()
                };
                let rows = rows.into_iter().map(row).collect();
                self.table(&Grid { rows, head }, &arg, out);
            }
            "list-table" => {
                let head = number(d.opt("header-rows"));
                let rows = parts(&d.body)
                    .iter()
                    .map(|r| {
                        parts(r)
                            .into_iter()
                            .map(|c| table::Cell {
                                down: 1,
                                across: 1,
                                lines: c.into_iter().map(str::to_owned).collect(),
                            })
                            .collect()
                    })
                    .collect();
                self.table(&Grid { rows, head }, &arg, out);
            }
            "raw" => {
                if arg.to_lowercase().split_whitespace().any(|f| f == "html") {
                    let raw = match d.opt("file") {
                        Some(f) => self.d.piece(f).unwrap_or_default(),
                        None => d.body.join("\n"),
                    };
                    self.d.w.html(&raw, out);
                    out.push('\n');
                }
            }
            "rubric" => {
                out.push_str("<p><b>");
                self.text(&arg, out);
                out.push_str("</b></p>\n");
            }
            "parsed-literal" => {
                let mut own = d.lead.clone();
                own.extend(d.body.iter().copied());
                out.push_str("<pre>");
                self.text(&own.join("\n"), out);
                out.push_str("</pre>\n");
            }
            "epigraph" | "highlights" | "pull-quote" => self.quote(&flush(&whole()), out),
            "mermaid" => {
                let text = match self.near(&arg) {
                    Some(t) => t,
                    None => d.body.join("\n"),
                };
                self.d.w.code("mermaid", &text, out);
            }
            "glossary" => self.blocks(&d.body, out),
            "date" | "unicode" | "replace" => {}
            _ if PLAIN.contains(&d.name.as_str()) || d.name.starts_with("tab") => {
                if !arg.is_empty() && !matches!(bare, "container" | "only" | "ifconfig") {
                    self.para(&format!("**{arg}**"), out);
                }
                self.blocks(&d.body, out);
            }
            _ if SILENT.contains(&d.name.as_str())
                && (d.body.is_empty() || !matches!(bare, "class" | "header" | "footer")) => {}
            _ if OBJECTS.contains(&bare) => {
                out.push_str("<dl>");
                for l in &d.lead {
                    let word = matches!(bare, "class" | "exception" | "enum" | "struct");
                    let word = if word {
                        format!("{bare} ")
                    } else {
                        String::new()
                    };
                    out.push_str(&format!("<dt><i>{word}</i><code>{}</code></dt>", escape(l)));
                }
                out.push_str("<dd>");
                self.blocks(&d.body, out);
                out.push_str("</dd></dl>\n");
            }
            _ => self.d.as_is(from, out),
        }
    }

    fn near(&mut self, name: &str) -> Option<String> {
        (!name.is_empty()).then(|| self.d.piece(name)).flatten()
    }

    fn caption(&mut self, text: Option<&str>, out: &mut String) {
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            self.para(&format!("**{t}**"), out);
        }
    }

    fn picture(&mut self, src: &str, opts: &[(String, String)], out: &mut String) {
        let opt = |n: &str| opts.iter().find(|o| o.0 == n).map(|o| o.1.as_str());
        let mut attrs = String::new();
        for side in ["width", "height"] {
            if let Some(v) = opt(side) {
                let v = v.replace(' ', "");
                let pixels = v.trim_end_matches("px").parse::<f64>().is_ok();
                let unit = v.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
                if pixels {
                    attrs.push_str(&format!(" {side}=\"{}\"", v.trim_end_matches("px")));
                } else if matches!(unit, "%" | "em" | "ex" | "cm" | "mm" | "in" | "pt" | "pc") {
                    attrs.push_str(&format!(" style=\"{side}:{v}\""));
                    break;
                }
            }
        }
        let target = opt("target").map(str::to_owned);
        let end = target.map(|t| {
            let t = match t.strip_suffix('_') {
                Some(name) => self.to(name.trim_matches('`')),
                None => t,
            };
            self.d.w.link(&t, out)
        });
        let src = src.replace(' ', "");
        self.d.w.image(&src, opt("alt").unwrap_or(""), &attrs, out);
        out.push_str(end.unwrap_or(""));
    }

    /// 另一份文档：`名字 <路径>` 或者只有路径。
    fn doc(&mut self, text: &str, out: &mut String) {
        let (words, path) = named(text).unwrap_or((text, text));
        let url = if path.contains("://") || path.rsplit('/').next().is_some_and(has_ext) {
            path.to_owned()
        } else {
            format!("{}.rst", path.trim_start_matches('/'))
        };
        let mut w = String::new();
        self.text(words, &mut w);
        self.d.link(&url, &w, out);
    }

    /// 名字指着的网址，或者文中的一处。
    fn to(&self, name: &str) -> String {
        let mut name = key(name);
        for _ in 0..5 {
            match self.places.get(&name) {
                // 指着另一个名字的。
                Some(u) if u.ends_with('_') && !u.contains("://") => {
                    name = key(u.trim_end_matches('_').trim_matches('`'));
                }
                Some(u) => return u.clone(),
                None => break,
            }
        }
        format!("#{name}")
    }

    /// 文中的话。
    fn text(&mut self, s: &str, out: &mut String) {
        self.deep += 1;
        self.run(s, out);
        self.deep -= 1;
    }

    fn run(&mut self, s: &str, out: &mut String) {
        if self.deep > DEEPEST {
            out.push_str(&escape(s));
            return;
        }
        let mut prev: Option<char> = None;
        let mut i = 0;
        // 还没写出去的，从哪儿起。
        let mut from = 0;
        while i < s.len() {
            let rest = &s[i..];
            let Some(c) = rest.chars().next() else { break };
            if c == '\\' {
                out.push_str(&escape(&s[from..i]));
                let next = rest[1..].chars().next();
                i += 1 + next.map_or(0, char::len_utf8);
                from = i;
                if let Some(n) = next.filter(|n| !n.is_whitespace()) {
                    out.push_str(&escape(n.encode_utf8(&mut [0; 4])));
                    prev = Some(n);
                } else {
                    prev = None;
                }
                continue;
            }
            let starts = prev.is_none_or(|p| !p.is_alphanumeric());
            let mut own = String::new();
            let used = if starts {
                self.markup(rest, prev, &mut own)
            } else {
                None
            };
            if let Some(n) = used {
                out.push_str(&escape(&s[from..i]));
                out.push_str(&own);
                i += n;
                from = i;
                prev = Some(' ');
                continue;
            }
            prev = Some(c);
            i += c.len_utf8();
        }
        out.push_str(&escape(&s[from..]));
    }

    /// 从开头起的一处记号写成什么，占多长。
    fn markup(&mut self, s: &str, prev: Option<char>, out: &mut String) -> Option<usize> {
        let quoted = |after: usize| {
            let next = s[after..].chars().next();
            let pair = match prev {
                Some('"') => Some('"'),
                Some('\'') => Some('\''),
                Some('(') => Some(')'),
                Some('[') => Some(']'),
                Some('<') => Some('>'),
                _ => None,
            };
            pair.is_some() && next == pair
        };
        if let Some(rest) = s.strip_prefix("``") {
            let n = end(rest, "``", false)?;
            out.push_str(&format!("<code>{}</code>", escape(&rest[..n])));
            return Some(n + 4);
        }
        if let Some(rest) = s.strip_prefix("**") {
            let n = end(rest, "**", true).filter(|_| !quoted(2))?;
            out.push_str("<b>");
            self.text(&rest[..n], out);
            out.push_str("</b>");
            return Some(n + 4);
        }
        if let Some(rest) = s.strip_prefix('*') {
            let n = end(rest, "*", true).filter(|_| !quoted(1))?;
            out.push_str("<em>");
            self.text(&rest[..n], out);
            out.push_str("</em>");
            return Some(n + 2);
        }
        if let Some(rest) = s.strip_prefix("_`") {
            let n = end(rest, "`", true)?;
            out.push_str(&anchor(&key(&rest[..n])));
            out.push_str(&escape(&rest[..n]));
            return Some(n + 3);
        }
        if let Some(rest) = s.strip_prefix('`') {
            let n = close(rest)?;
            return Some(1 + self.quoted(&rest[..n], &rest[n + 1..], out) + n + 1);
        }
        if let Some(rest) = s.strip_prefix(':') {
            let n = rest.find(":`")?;
            let named = |c: char| c.is_alphanumeric() || "-_+:.".contains(c);
            if n == 0 || !rest[..n].chars().all(named) {
                return None;
            }
            let own = &rest[n + 2..];
            let m = close(own)?;
            self.role(&rest[..n], &own[..m], out);
            return Some(1 + n + 2 + m + 1);
        }
        if let Some(rest) = s.strip_prefix('|') {
            let n = end(rest, "|", true)?;
            let sub = self.subs.get(&rest[..n].to_lowercase()).cloned()?;
            let mut used = n + 2;
            let linked = s[used..].starts_with('_');
            let mut own = String::new();
            self.replaced(&sub, &mut own);
            if linked {
                used += 1;
                let url = self.to(&rest[..n]);
                self.d.link(&url, &own, out);
            } else {
                out.push_str(&own);
            }
            return Some(used);
        }
        if let Some(rest) = s.strip_prefix('[') {
            let n = rest.find("]_")?;
            let name = &rest[..n];
            if name.is_empty() || name.contains(char::is_whitespace) {
                return None;
            }
            let shown = match name {
                "#" | "*" => {
                    let which = if name == "*" { "*refs" } else { "#refs" };
                    let n = self.notes.get(which).and_then(|n| n.parse().ok());
                    let n: usize = n.unwrap_or(0);
                    self.notes.insert(which.into(), (n + 1).to_string());
                    let all = if name == "*" {
                        &self.signs
                    } else {
                        &self.unnamed
                    };
                    all.get(n).cloned()?
                }
                _ => self.notes.get(&name.to_lowercase()).cloned()?,
            };
            let words = format!("[{}]", escape(&shown));
            let raised = shown.parse::<u32>().is_ok() || name == "*";
            out.push_str(if raised { "<sup class=\"fn\">" } else { "" });
            self.d.link(&format!("#note-{shown}"), &words, out);
            out.push_str(if raised { "</sup>" } else { "" });
            return Some(n + 3);
        }
        if let Some(n) = url_at(s) {
            self.d.link(&s[..n], &escape(&s[..n]), out);
            return Some(n);
        }
        // 名字后面跟着一条下划线。
        let word = |c: char| c.is_alphanumeric() || "-_.:+".contains(c);
        let long = s.find(|c| !word(c)).unwrap_or(s.len());
        let own = s[..long].trim_end_matches(['.', ':', '-', '+']);
        let name = own.trim_end_matches('_');
        let marks = own.len() - name.len();
        if !(1..=2).contains(&marks) || !name.ends_with(char::is_alphanumeric) {
            return None;
        }
        let url = if marks == 2 {
            self.nameless.pop_front()?
        } else {
            let known = self.places.contains_key(&key(name));
            // 别处的一个标题也能当名字用；单个的词多半只是碰巧。
            known.then(|| self.to(name))?
        };
        self.d.link(&url, &escape(name), out);
        Some(own.len())
    }

    /// 反引号里的一段，后面跟着的决定它是什么；返回后面用掉几个字节。
    fn quoted(&mut self, own: &str, after: &str, out: &mut String) -> usize {
        let marks = after.len() - after.trim_start_matches('_').len();
        if marks > 0 {
            let mut words = String::new();
            let url = match named(own) {
                Some((text, url)) => {
                    let url = match url.strip_suffix('_') {
                        Some(name) if !url.contains("://") => self.to(name.trim_matches('`')),
                        _ => url.replace(['\n', ' '], ""),
                    };
                    let text = if text.is_empty() { &url } else { text };
                    self.places.insert(key(text), url.clone());
                    self.text(&plain(text), &mut words);
                    url
                }
                None => {
                    words = escape(&plain(own));
                    if marks > 1 {
                        self.nameless.pop_front().unwrap_or_default()
                    } else {
                        self.to(own)
                    }
                }
            };
            self.d.link(&url, &words, out);
            return marks.min(2);
        }
        // `文字`:作用: 这样反过来写的。
        if let Some((name, _)) = after.strip_prefix(':').and_then(|a| a.split_once(':'))
            && !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || "-_".contains(c))
        {
            self.role(name, own, out);
            return name.len() + 2;
        }
        let role = self.role.clone();
        self.role(&role, own, out);
        0
    }

    fn role(&mut self, name: &str, text: &str, out: &mut String) {
        let name = name.to_lowercase();
        let bare = name.rsplit(':').next().unwrap_or("");
        let own = plain(text);
        let mut tag = |t: &str| out.push_str(&format!("<{t}>{}</{t}>", escape(&own)));
        match bare {
            "emphasis" | "dfn" | "title-reference" | "title" | "t" | "" | "program" | "term"
            | "abbr" | "abbreviation" | "newsgroup" | "mailheader" | "manpage" => tag("em"),
            "strong" | "guilabel" | "command" => tag("b"),
            "sub" | "subscript" => tag("sub"),
            "sup" | "superscript" => tag("sup"),
            "kbd" => tag("kbd"),
            "literal" | "code" | "file" | "samp" | "envvar" | "option" | "makevar" | "regexp"
            | "mimetype" | "token" | "confval" => {
                let own = match bare {
                    "literal" | "code" => text.to_owned(),
                    _ => own.replace(['{', '}'], ""),
                };
                out.push_str(&format!("<code>{}</code>", escape(&own)));
            }
            "menuselection" => {
                let own = own.replace("-->", " ‣ ").replace("  ", " ");
                out.push_str(&format!("<b>{}</b>", escape(&own)));
            }
            "strike" | "del" => tag("s"),
            "math" => self.d.w.formula(text, false, out),
            "raw-html" => self.d.w.html(text, out),
            "pep" | "rfc" => {
                let (words, n) = named(&own).unwrap_or(("", &own));
                let n = n.split('#').next().unwrap_or(n).trim();
                let (shown, url) = if bare == "pep" {
                    let url = format!("https://peps.python.org/pep-{n:0>4}/");
                    (format!("PEP {n}"), url)
                } else {
                    let url = format!("https://datatracker.ietf.org/doc/html/rfc{n}");
                    (format!("RFC {n}"), url)
                };
                let shown = if words.is_empty() { &shown } else { words };
                self.d.link(&url, &escape(shown), out);
            }
            "doc" | "download" => self.doc(&own, out),
            "ref" | "numref" | "any" | "eq" => {
                let (words, to) = match named(&own) {
                    Some((w, to)) => (w.to_owned(), to.to_owned()),
                    None => {
                        let title = self.titles.get(&key(&own));
                        (title.unwrap_or(&own).clone(), own.clone())
                    }
                };
                let mut w = String::new();
                self.text(&words, &mut w);
                let url = self.to(&to);
                self.d.link(&url, &w, out);
            }
            "footcite" | "cite" => out.push_str(&format!("[{}]", escape(&own))),
            _ => {
                if let Some(base) = self.roles.get(&name).cloned() {
                    if base.starts_with("raw") {
                        return self.d.w.html(text, out);
                    }
                    let known = !self.roles.contains_key(&base);
                    if known && !base.is_empty() {
                        return self.role(&base, text, out);
                    }
                    out.push_str(&escape(&own));
                    return;
                }
                // 指着程序里的一样东西：`~a.b` 只写 `b`。
                let shown = named(&own).map_or(own.as_str(), |n| n.0);
                let shown = match shown.strip_prefix('~') {
                    Some(s) => s.rsplit('.').next().unwrap_or(s),
                    None => shown.trim_start_matches('!'),
                };
                out.push_str(&format!("<code>{}</code>", escape(shown)));
            }
        }
    }

    fn replaced(&mut self, sub: &Sub, out: &mut String) {
        match sub.kind.as_str() {
            "replace" => self.text(&sub.words, out),
            "image" => self.picture(&sub.words, &sub.opts, out),
            "unicode" => {
                for w in sub.words.split_whitespace().take_while(|w| *w != "..") {
                    let hex = ["0x", "U+", "u+", "\\u", "\\x", "&#x"];
                    let hex = hex.iter().find_map(|h| w.strip_prefix(h));
                    let hex = hex.map(|h| h.trim_end_matches(';'));
                    match hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
                        Some(c) => out.extend(char::from_u32(c).map(|c| escape(&c.to_string()))),
                        None => out.push_str(&escape(w)),
                    }
                }
            }
            _ => out.push_str(&escape(&sub.words)),
        }
    }
}

/// 列表的一项后面，接着的要么缩进了，要么是下一项、空行。
fn fits(l: &[&str], i: usize, own: (char, u32, usize)) -> bool {
    own.0 == '-'
        || l.get(i + 1).is_none_or(|n| {
            blank(n) || indent(n) > 0 || bullet(n).is_some_and(|b| b.0 == own.0 || b.0 == '#')
        })
}

/// `名字: 网址`；名字里有冒号的，用反引号括着或者前面有反斜杠。
fn place(s: &str) -> (String, &str) {
    if let Some(rest) = s.strip_prefix('`')
        && let Some((name, url)) = rest.split_once("`:")
    {
        return (name.to_owned(), url.trim());
    }
    if let Some(url) = s.strip_prefix("_:") {
        return ("_".to_owned(), url.trim());
    }
    let mut from = 0;
    while let Some(i) = s[from..].find(':').map(|i| from + i) {
        let after = &s[i + 1..];
        if !s[..i].ends_with('\\') && (after.is_empty() || after.starts_with(' ')) {
            return (s[..i].to_owned(), after.trim());
        }
        from = i + 1;
    }
    (s.to_owned(), "")
}

/// 图、表的题目。
fn captioned(l: &[&str], i: usize) -> Option<String> {
    let (more, _) = below(l, i);
    let d = direct(l[i].trim_start().strip_prefix(".. ")?, &more)?;
    match d.name.as_str() {
        "figure" => d.body.first().map(|l| (*l).to_owned()),
        "table" | "csv-table" | "list-table" => Some(d.arg()).filter(|a| !a.is_empty()),
        _ => d.opt("caption").map(str::to_owned),
    }
}

/// `文字 <地方>`。
fn named(s: &str) -> Option<(&str, &str)> {
    let (text, to) = s.strip_suffix('>')?.rsplit_once('<')?;
    (text.is_empty() || text.ends_with([' ', '\n'])).then(|| (text.trim(), to.trim()))
}

fn has_ext(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|n| n.1);
    ext.is_some_and(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// 反斜杠去掉。
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
        } else if let Some(n) = chars.next().filter(|n| !n.is_whitespace()) {
            out.push(n);
        }
    }
    out
}

/// 单个反引号到哪儿为止。
fn close(s: &str) -> Option<usize> {
    let mut from = 0;
    loop {
        let i = from + s[from..].find('`')?;
        if i > 0 && !s[..i].ends_with('\\') {
            return Some(i);
        }
        from = i + 1;
    }
}

/// 记号到哪儿为止：前面不能是空白，后面不能紧跟着字。
fn end(s: &str, mark: &str, escapes: bool) -> Option<usize> {
    if s.starts_with(char::is_whitespace) || s.is_empty() {
        return None;
    }
    let mut from = 1;
    while from <= s.len() {
        from = s.ceil_char_boundary(from);
        let i = from + s[from..].find(mark)?;
        let before = s[..i].chars().next_back();
        let after = s[i + mark.len()..].chars().next();
        let fine = before.is_some_and(|c| !c.is_whitespace() && !(escapes && c == '\\'))
            && after.is_none_or(|c| !c.is_alphanumeric());
        if fine {
            return Some(i);
        }
        from = i + 1;
    }
    None
}

fn number(s: Option<&str>) -> usize {
    s.and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// 列表的每一项里的几行。
fn parts<'t>(l: &[&'t str]) -> Vec<Vec<&'t str>> {
    let mut out: Vec<Vec<&str>> = Vec::new();
    for line in l {
        match bullet(line).filter(|b| b.0 == '-') {
            Some((_, _, wide)) => out.push(vec![line.get(wide..).unwrap_or("")]),
            None => {
                if let Some(o) = out.last_mut() {
                    o.push(line.get(indent(line).min(2)..).unwrap_or(""));
                }
            }
        }
    }
    out
}

/// 引进来的文件只要其中一段。
fn chosen(text: &str, d: &Direct) -> String {
    let all: Vec<&str> = text.lines().collect();
    let find = |name: &str, from: usize| {
        let mark = d.opt(name)?;
        (from..all.len()).find(|&i| all[i].contains(mark))
    };
    let at = |name: &str| d.opt(name).and_then(|v| v.parse::<i64>().ok());
    let line = |n: i64| match n {
        n if n < 0 => all.len().saturating_sub(n.unsigned_abs() as usize),
        n => (n as usize).min(all.len()),
    };
    let mut from = at("start-line").map_or(0, line);
    let mut to = at("end-line").map_or(all.len(), line);
    if let Some(i) = find("start-after", from) {
        from = i + 1;
    } else if let Some(i) = find("start-at", from) {
        from = i;
    }
    if let Some(i) = find("end-before", from) {
        to = to.min(i);
    } else if let Some(i) = find("end-at", from) {
        to = to.min(i + 1);
    }
    let own = all.get(from..to.max(from)).unwrap_or(&[]);
    let Some(which) = d.opt("lines") else {
        return own.join("\n");
    };
    // `1,3-5,10-`
    let mut out: Vec<&str> = Vec::new();
    for part in which.split(',') {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let a = a.trim().parse::<usize>().unwrap_or(1).max(1);
        let b = b
            .trim()
            .parse::<usize>()
            .unwrap_or(own.len())
            .min(own.len());
        out.extend(own.get(a - 1..b.max(a - 1)).unwrap_or(&[]));
    }
    out.join("\n")
}
