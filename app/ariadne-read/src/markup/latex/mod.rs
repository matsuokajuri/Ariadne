//! LaTeX：章节、列表、图表、公式、引用照意思排，不照原来的版式。
//!
//! 先在 [`expand`] 里把文档自己定义的命令展开，这里认的只是通用的那些。

mod algo;
pub(crate) mod bib;
mod commands;
mod expand;
mod grid;
mod signs;
mod units;

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use specular_textdoc::markdown::anchor;

use self::expand::{RAW, brackets, maybe, must, verb, word};
use super::lyx::Look;
use super::{DEEPEST, Desk, tight};
use crate::office::xml::escape;

/// 引用写成这两个字中间夹着一个名字，全文排完才知道是几号。
const OPEN: char = '\u{e002}';
const CLOSE: char = '\u{e003}';

/// 是一份文档，不是只有宏的文件。
pub(super) fn is(text: &str) -> bool {
    let marks = [
        "\\documentclass",
        "\\documentstyle",
        "\\begin{",
        "\\section",
        "\\chapter",
        "\\subsection",
    ];
    marks.iter().any(|m| text.contains(m))
}

/// 这里认得的环境，文档重新定义了也照原来的意思。
fn known_env(name: &str) -> bool {
    let bare = name.trim_end_matches('*');
    math(bare)
        || matches!(
            bare,
            "document"
                | "itemize"
                | "enumerate"
                | "description"
                | "figure"
                | "table"
                | "tabular"
                | "tabularx"
                | "longtable"
                | "center"
                | "quote"
                | "quotation"
                | "abstract"
                | "verbatim"
                | "lstlisting"
                | "minted"
                | "thebibliography"
                | "proof"
                | "frame"
        )
}

/// 自己占几行的公式。
fn math(bare: &str) -> bool {
    matches!(
        bare,
        "equation"
            | "align"
            | "gather"
            | "multline"
            | "eqnarray"
            | "flalign"
            | "alignat"
            | "displaymath"
            | "dmath"
    )
}

/// 文档是哪种文字的，几个栏目用什么名字。
#[derive(Clone, Copy, PartialEq)]
enum Tongue {
    English,
    Chinese,
    Japanese,
}

impl Tongue {
    fn name(self, which: &str) -> &'static str {
        use Tongue::{Chinese, English, Japanese};
        match (which, self) {
            ("figure", English) => "Figure",
            ("figure", Chinese) => "\u{56fe}",
            ("figure", Japanese) => "\u{56f3}",
            ("table", English) => "Table",
            ("table", _) => "\u{8868}",
            ("algorithm", English) => "Algorithm",
            ("algorithm", Chinese) => "\u{7b97}\u{6cd5}",
            ("algorithm", Japanese) => "\u{30a2}\u{30eb}\u{30b4}\u{30ea}\u{30ba}\u{30e0}",
            ("abstract", English) => "Abstract",
            ("abstract", Chinese) => "\u{6458}\u{8981}",
            ("abstract", Japanese) => "\u{6982}\u{8981}",
            ("references", English) => "References",
            ("references", _) => "\u{53c2}\u{8003}\u{6587}\u{732e}",
            ("proof", English) => "Proof",
            ("proof", Chinese) => "\u{8bc1}\u{660e}",
            ("proof", Japanese) => "\u{8a3c}\u{660e}",
            _ => "",
        }
    }
}

/// 一段接一段写着的东西。
#[derive(Default)]
struct Block {
    out: String,
    para: String,
    run: String,
    look: Look,
    /// 只有一段，写在标题、格子里的。
    inline: bool,
    align: &'static str,
}

impl Block {
    fn flush(&mut self) {
        if !self.run.is_empty() {
            let run = std::mem::take(&mut self.run);
            self.look.write(&run, &mut self.para);
        }
    }

    /// 段落里的一段网页。
    fn html(&mut self, h: &str) {
        self.flush();
        self.para.push_str(h);
    }

    fn par(&mut self) {
        self.flush();
        if self.inline {
            self.para.push(' ');
            return;
        }
        let p = std::mem::take(&mut self.para);
        let p = p.trim();
        if !p.is_empty() {
            let _ = writeln!(self.out, "<p{}>{p}</p>", self.align);
        }
    }

    /// 自己占一行的一块。
    fn block(&mut self, h: &str) {
        self.par();
        match self.inline {
            true => self.para.push_str(h),
            false => self.out.push_str(h),
        }
    }

    fn look(&mut self, set: impl FnOnce(&mut Look)) -> Look {
        self.flush();
        let old = self.look.clone();
        set(&mut self.look);
        old
    }

    fn done(mut self) -> String {
        self.par();
        self.out
    }
}

/// 一条文献。
#[derive(Default)]
struct Book {
    key: String,
    /// 作者和年份，照这两样引用的才有。
    by: Option<(String, String)>,
}

/// 一类定理：叫什么、和谁一起编号、归在哪一级下面。
#[derive(Clone)]
struct Claim {
    title: String,
    counter: Option<String>,
    within: bool,
}

struct Latex<'a, 'd> {
    desk: &'a mut Desk<'d>,
    deep: usize,
    /// 正在读开头的设置，不写出来，认不得的也不算。
    quiet: bool,
    odd: HashSet<String>,
    tongue: Tongue,
    titles: HashMap<String, String>,
    /// 有没有章这一级。
    chapters: bool,
    beamer: bool,
    /// 部、章、节……各到几号。
    counts: [u32; 7],
    numbered: i32,
    back: bool,
    /// 图、表、算法、公式。
    figures: HashMap<String, u32>,
    per_section: bool,
    claims: HashMap<String, Claim>,
    /// 现在做记号，记的是什么号。
    mark: String,
    labels: HashMap<String, String>,
    books: Vec<Book>,
    asked: Vec<String>,
    notes: Vec<Option<String>>,
    front: Vec<(&'static str, String)>,
    pictures: Vec<String>,
    colors: HashMap<String, [u8; 3]>,
    short: HashMap<String, (String, String)>,
    files: Vec<String>,
    lists: usize,
}

pub(super) fn write(text: &str, desk: &mut Desk) -> String {
    let text = text.replace("\r\n", "\n");
    let flat = expand::flat(&text, desk.near, desk.there);
    desk.lost += flat.lost;
    let all = flat.text;
    let class = all
        .split_once("\\documentclass")
        .and_then(|(_, r)| must(&r[maybe(r).map_or(0, |o| o.1)..]))
        .map_or("", |c| c.0)
        .trim()
        .to_owned();
    // 一次可以装好几个包：`\usepackage[…]{ctex,amsmath}`。
    let packs = all.split("\\usepackage").skip(1).filter_map(|r| {
        let r = &r[maybe(r).map_or(0, |o| o.1)..];
        Some(must(r)?.0)
    });
    let mut packs = packs.flat_map(|p| p.split(','));
    let east = class.starts_with("ctex")
        || all.contains("{CJK")
        || packs.any(|p| matches!(p.trim(), "ctex" | "ctexcap" | "xeCJK" | "luatexja"));
    let japan = matches!(
        &*class,
        "jsarticle" | "jsbook" | "jarticle" | "jbook" | "jreport" | "bxjsarticle" | "ltjsarticle"
    );
    let tongue = match () {
        () if japan || all.contains("luatexja") => Tongue::Japanese,
        () if east => Tongue::Chinese,
        () => Tongue::English,
    };
    let mut l = Latex {
        desk,
        deep: 0,
        quiet: true,
        odd: HashSet::new(),
        tongue,
        titles: flat.titles,
        chapters: ["book", "report", "rep", "memoir", "thesis"]
            .iter()
            .any(|c| class.contains(c))
            || all.contains("\\chapter{"),
        beamer: class == "beamer",
        counts: [0; 7],
        numbered: 3,
        back: false,
        figures: HashMap::new(),
        per_section: false,
        claims: HashMap::new(),
        mark: String::new(),
        labels: HashMap::new(),
        books: Vec::new(),
        asked: Vec::new(),
        notes: Vec::new(),
        front: Vec::new(),
        pictures: Vec::new(),
        colors: HashMap::new(),
        short: HashMap::new(),
        files: Vec::new(),
        lists: 0,
    };
    // 有章的编到小节为止。
    if l.chapters {
        l.numbered = 2;
    }
    let (head, body) = match all.split_once("\\begin{document}") {
        Some((h, b)) => (h, b.split_once("\\end{document}").map_or(b, |b| b.0)),
        None => ("", &*all),
    };
    l.run(head, &mut Block::default());
    l.quiet = false;
    let mut b = Block::default();
    l.run(body, &mut b);
    b.par();
    let mut out = b.out;
    l.footnotes(&mut out);
    let out = l.settled(&out);
    let odd = l.odd.len();
    desk.odd += odd;
    out
}

struct Cursor<'t> {
    s: &'t str,
    at: usize,
}

impl<'t> Cursor<'t> {
    fn rest(&self) -> &'t str {
        &self.s[self.at..]
    }

    /// 一个必需的参数；没有的当作空的。
    fn arg(&mut self) -> &'t str {
        match must(self.rest()) {
            Some((a, n)) => {
                self.at += n;
                a
            }
            None => "",
        }
    }

    fn opt(&mut self) -> Option<&'t str> {
        let (a, n) = maybe(self.rest())?;
        self.at += n;
        Some(a)
    }

    fn star(&mut self) -> bool {
        let star = self.rest().starts_with('*');
        self.at += usize::from(star);
        star
    }

    /// 幻灯片里写在第几步出现的 `<2->`。
    fn step(&mut self) {
        let r = self.rest();
        if let Some(end) = r.strip_prefix('<').and_then(|t| t.find('>'))
            && r[1..=end]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-,+@.:|* ()=".contains(c))
        {
            self.at += end + 2;
        }
    }

    /// 到 `\end{名字}` 为止，走过去。
    fn env(&mut self, name: &str) -> &'t str {
        let r = self.rest();
        let (open, close) = (format!("\\begin{{{name}}}"), format!("\\end{{{name}}}"));
        let b = r.as_bytes();
        let (mut deep, mut from) = (0usize, 0);
        while let Some(i) = memchr::memmem::find(&b[from..], close.as_bytes()) {
            let end = from + i;
            if !RAW.contains(&name) {
                deep += memchr::memmem::find_iter(&b[from..end], open.as_bytes()).count();
            }
            from = end + close.len();
            if deep == 0 {
                self.at += from;
                return &r[..end];
            }
            deep -= 1;
        }
        self.at = self.s.len();
        r
    }
}

/// 照 `sep` 切开：在括号和别的环境里面的不算。`sep` 收到剩下的字，返回分隔的记号有多长。
fn apart(s: &str, sep: impl Fn(&str) -> Option<usize>) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut deep, mut from, mut i) = (0i32, 0, 0);
    let b = s.as_bytes();
    while i < b.len() {
        if deep <= 0
            && let Some(n) = sep(&s[i..])
        {
            out.push(&s[from..i]);
            i += n;
            from = i;
            continue;
        }
        match b[i] {
            b'{' => deep += 1,
            b'}' => deep -= 1,
            b'\\' => {
                let (name, n) = word(&s[i..]);
                i += n;
                match name {
                    "begin" => deep += 1,
                    "end" => deep -= 1,
                    "verb" | "lstinline" => i += verb(&s[i..]).map_or(0, |v| v.1),
                    _ => {}
                }
                continue;
            }
            _ => {}
        }
        i += 1;
        while !s.is_char_boundary(i) {
            i += 1;
        }
    }
    out.push(&s[from..]);
    out
}

/// 换行的 `\\`，连同后面的 `*` 和 `[2pt]`。
fn row_end(s: &str) -> Option<usize> {
    if let Some(r) = s.strip_prefix("\\\\") {
        let star = usize::from(r.starts_with('*'));
        let gap = brackets(r[star..].trim_start_matches(' ')).filter(|g| {
            g.0.trim_start_matches(['-', '.', ' '])
                .starts_with(|c: char| c.is_ascii_digit() || c == '\\')
        });
        let spaces = r[star..].len() - r[star..].trim_start_matches(' ').len();
        return Some(2 + star + gap.map_or(0, |g| g.1 + spaces));
    }
    let r = s.strip_prefix("\\tabularnewline")?;
    (!r.starts_with(|c: char| c.is_ascii_alphabetic())).then_some(15)
}

/// `\item` 切开的一项项；头一项前面的不要。
fn items(s: &str) -> Vec<&str> {
    let mut all = apart(s, |r| {
        let r = r.strip_prefix("\\item")?;
        (!r.starts_with(|c: char| c.is_ascii_alphabetic())).then_some(5)
    });
    all.remove(0);
    all
}

/// 宽是版心的几成。
fn share(width: &str) -> Option<f64> {
    let w = width.trim();
    let i = w.find('\\')?;
    let full = [
        "\\textwidth",
        "\\linewidth",
        "\\columnwidth",
        "\\hsize",
        "\\paperwidth",
    ];
    if !full.iter().any(|f| w[i..].starts_with(f)) {
        return None;
    }
    let k = match w[..i].trim() {
        "" => 1.0,
        n => n.parse::<f64>().ok()?,
    };
    (k > 0.0).then(|| (k * 100.0).clamp(1.0, 100.0))
}

/// `键=值, 键={值}`。
fn keys(s: &str) -> Vec<(&str, &str)> {
    apart(s, |r| r.starts_with(',').then_some(1))
        .into_iter()
        .filter_map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let v = v.trim();
            let v = v
                .strip_prefix('{')
                .and_then(|v| v.strip_suffix('}'))
                .unwrap_or(v);
            (!k.trim().is_empty()).then(|| (k.trim(), v))
        })
        .collect()
}

fn key<'t>(all: &[(&'t str, &'t str)], name: &str) -> Option<&'t str> {
    all.iter().find(|k| k.0 == name).map(|k| k.1)
}

impl Latex<'_, '_> {
    /// 写成一段，没有段落的记号。
    fn inline(&mut self, s: &str) -> String {
        let mut b = Block {
            inline: true,
            ..Block::default()
        };
        self.run(s, &mut b);
        b.flush();
        b.para.trim().to_owned()
    }

    /// 写成一段段的。
    fn blocks(&mut self, s: &str) -> String {
        let mut b = Block::default();
        self.run(s, &mut b);
        b.done()
    }

    fn run(&mut self, s: &str, b: &mut Block) {
        if self.deep > DEEPEST {
            b.run.push_str(&escape(s));
            return;
        }
        self.deep += 1;
        let mut c = Cursor { s, at: 0 };
        while let Some(ch) = c.rest().chars().next() {
            let r = c.rest();
            match ch {
                '\\' => {
                    let (name, n) = word(r);
                    c.at += n;
                    self.command(name, &mut c, b);
                }
                '{' => match expand::braces(r) {
                    Some((inner, n)) => {
                        c.at += n;
                        let old = b.look(|_| ());
                        let align = b.align;
                        self.run(inner, b);
                        b.flush();
                        b.look = old;
                        if b.align != align {
                            b.par();
                            b.align = align;
                        }
                    }
                    None => c.at += 1,
                },
                '}' => c.at += 1,
                '$' => self.dollar(&mut c, b),
                '\n' => {
                    let gap = r.len() - r.trim_start().len();
                    let blank = r[..gap].matches('\n').count() > 1;
                    c.at += gap;
                    match blank {
                        true => b.par(),
                        false => b.run.push(' '),
                    }
                }
                '~' => {
                    b.run.push('\u{a0}');
                    c.at += 1;
                }
                '-' => {
                    let n = r.bytes().take(3).take_while(|c| *c == b'-').count();
                    b.run.push_str(["-", "–", "—"][n - 1]);
                    c.at += n;
                }
                '`' | '\'' => {
                    let twice = r[1..].starts_with(ch);
                    b.run.push(match (ch, twice) {
                        ('`', true) => '“',
                        ('`', false) => '‘',
                        (_, true) => '”',
                        _ => '’',
                    });
                    c.at += 1 + usize::from(twice);
                }
                '?' | '!' if r[1..].starts_with('`') => {
                    b.run.push(if ch == '?' { '¿' } else { '¡' });
                    c.at += 2;
                }
                _ => {
                    let end = r
                        .find(['\\', '{', '}', '$', '\n', '~', '-', '`', '\'', '?', '!'])
                        .filter(|e| *e > 0)
                        .unwrap_or(if "?!".contains(ch) { 1 } else { r.len() });
                    b.run.push_str(&escape(&r[..end]));
                    c.at += end;
                }
            }
        }
        self.deep -= 1;
    }

    fn dollar(&mut self, c: &mut Cursor, b: &mut Block) {
        let r = c.rest();
        let two = r.starts_with("$$");
        let from = 1 + usize::from(two);
        // 收尾不能在 `\text{…}` 的括号里面，也不能隔着空行。
        let (mut deep, mut i, s) = (0i32, from, r.as_bytes());
        let end = loop {
            match s.get(i) {
                None => break None,
                Some(b'\\') => i += 1,
                Some(b'{') => deep += 1,
                Some(b'}') => deep -= 1,
                Some(b'$') if deep <= 0 => break Some(i),
                Some(b'\n')
                    if !two && r[i + 1..].trim_start_matches([' ', '\t']).starts_with('\n') =>
                {
                    break None;
                }
                _ => {}
            }
            i += 1;
        };
        let Some(end) = end else {
            b.run.push('$');
            c.at += 1;
            return;
        };
        let tex = &r[from..end];
        c.at += end + from.min(r.len() - end);
        match two {
            true => self.display("displaymath", tex, b),
            false => self.formula(tex, b),
        }
    }

    fn formula(&mut self, tex: &str, b: &mut Block) {
        if tex.trim().is_empty() {
            return;
        }
        let mut made = String::new();
        let tex = self.plain_refs(tex);
        self.desk.w.formula(&tex, false, &mut made);
        b.html(&made);
    }

    /// 公式里引用的地方写成记号的名字：排公式的不认引用。
    fn plain_refs(&mut self, tex: &str) -> String {
        let mut out = String::with_capacity(tex.len());
        let mut rest = tex;
        while let Some(i) = rest.find("ref{") {
            let at = rest[..i].rfind('\\').filter(|j| rest[j + 1..i].len() < 8);
            let Some(j) = at else {
                out.push_str(&rest[..i + 4]);
                rest = &rest[i + 4..];
                continue;
            };
            out.push_str(&rest[..j]);
            let (name, n) = must(&rest[i + 3..]).unwrap_or(("", 1));
            let shown = self.labels.get(name).map_or(name, |l| l);
            let _ = write!(out, "\\text{{{}}}", shown.replace('_', "\\_"));
            rest = &rest[i + 3 + n..];
        }
        out.push_str(rest);
        out
    }

    /// 占几行的公式：编号、做记号。
    fn display(&mut self, env: &str, tex: &str, b: &mut Block) {
        let bare = env.trim_end_matches('*');
        let counted = !env.ends_with('*') && bare != "displaymath";
        let mut marks = String::new();
        let rows: Vec<&str> = match bare {
            "align" | "gather" | "eqnarray" | "flalign" | "alignat" => apart(tex, row_end),
            _ => vec![tex],
        };
        let mut head = "";
        let last = rows.len() - 1;
        let mut out = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let mut row = *row;
            if i == 0 && bare == "alignat" {
                let n = must(row).map_or(0, |a| a.1);
                (head, row) = row.split_at(n);
            }
            let mut own = String::new();
            let mut names = Vec::new();
            let mut rest = row;
            while let Some(j) = rest.find("\\label") {
                own.push_str(&rest[..j]);
                let (name, n) = must(&rest[j + 6..]).unwrap_or(("", 0));
                names.push(name.to_owned());
                rest = &rest[j + 6 + n..];
            }
            own.push_str(rest);
            let own = own
                .replace("\\intertext", "\\text")
                .replace("\\shortintertext", "\\text");
            if i == last && i > 0 && own.trim().is_empty() {
                continue;
            }
            let mut own = self.plain_refs(own.trim());
            let tag = own.find("\\tag").and_then(|t| {
                let r = &own[t + 4..];
                must(r.strip_prefix('*').unwrap_or(r)).map(|t| t.0.to_owned())
            });
            let mark = match tag {
                Some(t) => t,
                None if !counted || own.contains("\\nonumber") || own.contains("\\notag") => {
                    String::new()
                }
                None => {
                    let n = self.number("equation");
                    let _ = write!(own, " \\tag{{{n}}}");
                    n
                }
            };
            if !mark.is_empty() {
                self.mark = mark;
            }
            for name in names {
                marks.push_str(&anchor(&name));
                self.labels.insert(name, self.mark.clone());
            }
            out.push(own);
        }
        let tex = match bare {
            "equation" | "displaymath" | "dmath" => out.join(" "),
            _ => format!(
                "\\begin{{{bare}}}{head}{}\\end{{{bare}}}",
                out.join(" \\\\ ")
            ),
        };
        let mut made = String::new();
        self.desk.w.formula(tex.trim(), true, &mut made);
        b.block(&format!("<div>{marks}{made}</div>\n"));
    }

    /// 一类东西的下一个号，有章的写成 `2.3`。
    fn number(&mut self, what: &str) -> String {
        let n = self.figures.entry(what.to_owned()).or_default();
        *n += 1;
        let n = *n;
        let top = if self.chapters {
            self.counts[2]
        } else {
            self.counts[3]
        };
        match top > 0 && (self.chapters || self.per_section) {
            true => format!("{}.{n}", self.top(top)),
            false => n.to_string(),
        }
    }

    fn top(&self, n: u32) -> String {
        match self.back {
            true => char::from(b'A' + (n.clamp(1, 26) - 1) as u8).to_string(),
            false => n.to_string(),
        }
    }

    /// 标题：`level` 是部 1、章 2、节 3……
    fn heading(&mut self, level: usize, star: bool, title: &str, b: &mut Block) {
        let title = self.inline(title);
        let first = if self.chapters { 2 } else { 3 };
        let counted = !star && level as i32 - 3 < self.numbered && !self.beamer;
        let mut lead = String::new();
        if counted {
            self.counts[level] += 1;
            self.counts[level + 1..].fill(0);
            if level <= first && level > 1 {
                // 图表公式跟着章重新编。
                for (k, n) in &mut self.figures {
                    let own = self
                        .claims
                        .values()
                        .any(|c| c.within && c.counter.as_ref() == Some(k));
                    if self.chapters || self.per_section || own {
                        *n = 0;
                    }
                }
            }
            lead = match level {
                1 => self.counts[1].to_string(),
                _ => {
                    let mut all = Vec::new();
                    for (i, n) in self.counts[first.min(level)..=level].iter().enumerate() {
                        all.push(if i == 0 { self.top(*n) } else { n.to_string() });
                    }
                    all.join(".")
                }
            };
            self.mark.clone_from(&lead);
            if level == 2 && self.tongue != Tongue::English && !self.back {
                lead = format!("\u{7b2c} {lead} \u{7ae0}");
            }
            lead.push('\u{2002}');
        }
        if level > 5 {
            b.par();
            b.html(&format!("<strong>{title}</strong>\u{2002}"));
            return;
        }
        let h = (level + 1 - first.min(level)).clamp(1, 5) + usize::from(level > 1);
        let h = h.min(6);
        b.block(&format!("<h{h}>{lead}{title}</h{h}>\n"));
    }

    fn footnotes(&mut self, out: &mut String) {
        if self.notes.is_empty() {
            return;
        }
        out.push_str("<hr/>\n<div class=\"fn\"><ol>\n");
        for (i, n) in std::mem::take(&mut self.notes).iter().enumerate() {
            let mark = anchor(&format!("note-{}", i + 1));
            let words = n.as_deref().unwrap_or("");
            let _ = writeln!(out, "<li>{mark}{}</li>", tight(words));
        }
        out.push_str("</ol></div>\n");
    }

    /// 脚注的号，写在正文里。
    fn note(&mut self, words: Option<&str>, b: &mut Block) {
        self.notes.push(None);
        let n = self.notes.len();
        if let Some(w) = words {
            let made = self.blocks(w);
            self.notes[n - 1] = Some(made);
        }
        b.flush();
        self.desk.link(
            &format!("#note-{n}"),
            &format!("<sup>{n}</sup>"),
            &mut b.para,
        );
    }

    fn aligned(&mut self, align: &'static str, s: &str, b: &mut Block) {
        b.par();
        let old = std::mem::replace(&mut b.align, align);
        self.run(s, b);
        b.par();
        b.align = old;
    }

    /// 从 `\begin{…}` 后面起的一个环境。
    fn environment(&mut self, c: &mut Cursor, b: &mut Block) {
        let name = c.arg();
        let body = c.env(name);
        if self.quiet {
            return;
        }
        let bare = name.trim_end_matches('*');
        if math(bare) {
            self.display(name, body, b);
            return;
        }
        let mut own = Cursor { s: body, at: 0 };
        match bare {
            "math" => self.formula(body, b),
            "itemize" | "enumerate" | "description" | "compactitem" | "compactenum"
            | "compactdesc" | "inparaenum" | "tasks" | "inparaitem" => {
                own.step();
                let opt = own.opt().unwrap_or("");
                self.list(bare, opt, own.rest(), b);
            }
            "center" => self.aligned(" align=\"center\"", body, b),
            "flushright" => self.aligned(" align=\"right\"", body, b),
            "flushleft" => self.aligned("", body, b),
            "quote" | "quotation" | "displayquote" | "verse" | "framed" | "shaded" | "mdframed"
            | "tcolorbox" | "boxed" | "leftbar" => {
                let title = own.opt().unwrap_or("");
                let title = key(&keys(title), "title").unwrap_or("").to_owned();
                let mut lead = String::new();
                if !title.is_empty() {
                    let t = self.inline(&title);
                    let _ = writeln!(lead, "<p><strong>{t}</strong></p>");
                }
                let inner = self.blocks(own.rest());
                b.block(&format!("<blockquote>{lead}{inner}</blockquote>\n"));
            }
            "abstract" => self.summary(body, b),
            "keywords" | "IEEEkeywords" => {
                let k = self.inline(body);
                b.block(&format!("<p><strong>Keywords</strong>\u{2002}{k}</p>\n"));
            }
            "figure" | "wrapfigure" | "SCfigure" | "sidewaysfigure" | "marginfigure" => {
                if bare == "wrapfigure" {
                    own.opt();
                    own.arg();
                    own.opt();
                    own.arg();
                }
                self.float("figure", &mut own, b);
            }
            "table" | "wraptable" | "sidewaystable" => {
                if bare == "wraptable" {
                    own.opt();
                    own.arg();
                    own.opt();
                    own.arg();
                }
                self.float("table", &mut own, b);
            }
            "algorithm" | "algorithm2e" => self.float("algorithm", &mut own, b),
            "algorithmic" | "algorithmicx" => {
                own.opt();
                let made = self.steps(own.rest());
                b.block(&made);
            }
            "subfigure" | "subtable" => {
                own.opt();
                own.opt();
                own.opt();
                own.arg();
                let made = self.captioned("sub", own.rest());
                b.block(&made);
            }
            "minipage" => {
                own.opt();
                own.opt();
                own.opt();
                own.arg();
                b.par();
                self.run(own.rest(), b);
                b.par();
            }
            "tabular" | "tabularx" | "tabulary" | "longtable" | "supertabular" | "tabu"
            | "longtabu" | "xltabular" | "tblr" | "longtblr" => {
                let made = self.table(bare, name.ends_with('*'), &mut own);
                b.block(&made);
            }
            "array" => self.formula(&format!("\\begin{{array}}{body}\\end{{array}}"), b),
            "verbatim" | "Verbatim" | "BVerbatim" | "LVerbatim" | "alltt" => {
                own.opt();
                self.code("", own.rest(), b);
            }
            "lstlisting" => {
                let opt = own.opt().unwrap_or("");
                let all = keys(opt);
                if let Some(t) = key(&all, "caption").or(key(&all, "title")) {
                    let t = self.inline(t);
                    b.block(&format!("<p align=\"center\">{t}</p>\n"));
                }
                if let Some(l) = key(&all, "label") {
                    b.html(&anchor(l));
                }
                let lang = key(&all, "language").unwrap_or("");
                let lang = lang.rsplit(']').next().unwrap_or(lang).to_lowercase();
                self.code(&lang, own.rest(), b);
            }
            "minted" => {
                own.opt();
                let lang = own.arg();
                self.code(lang, own.rest(), b);
            }
            "comment" | "filecontents" | "CCSXML" | "acronym" => {}
            "thebibliography" => {
                own.arg();
                self.bibitems(own.rest(), b);
            }
            "proof" => {
                let title = own.opt().map(|t| self.inline(t));
                let title = title.unwrap_or_else(|| self.title("proof"));
                b.par();
                b.html(&format!("<em>{title}.</em> "));
                self.run(own.rest(), b);
                b.html(" \u{220e}");
                b.par();
            }
            "frame" => self.frame(&mut own, b),
            "block" | "alertblock" | "exampleblock" => {
                own.step();
                let title = own.arg();
                let title = self.inline(title);
                let inner = self.blocks(own.rest());
                b.block(&format!(
                    "<blockquote><p><strong>{title}</strong></p>\n{inner}</blockquote>\n"
                ));
            }
            "tikzpicture" | "pgfpicture" | "circuitikz" | "picture" | "pspicture" | "axis"
            | "tikzcd" | "forest" | "asy" | "feynman" | "feynmandiagram" | "chemfig"
            | "dot2tex" => {
                // 用命令画的图不能照着画，写出原文。
                b.par();
                let mut code = String::new();
                self.desk.as_is(
                    &format!("\\begin{{{name}}}{body}\\end{{{name}}}"),
                    &mut code,
                );
                b.block(&code);
            }
            "multicols" | "spacing" | "column" | "otherlanguage" | "letter" | "adjustbox"
            | "varwidth" | "scope" | "turn" | "rotate" | "FlushLeft" | "minipagectx" => {
                own.step();
                own.opt();
                own.arg();
                b.par();
                self.run(own.rest(), b);
                b.par();
            }
            "adjustwidth" | "CJK" | "textblock" => {
                own.arg();
                own.arg();
                if bare == "textblock" && own.rest().starts_with('(') {
                    own.at += own.rest().find(')').map_or(0, |i| i + 1);
                }
                self.run(own.rest(), b);
            }
            "appendices" | "appendix" | "subappendices" => {
                self.appendix();
                self.run(body, b);
            }
            _ => {
                if let Some(claim) = self.claims.get(name).cloned() {
                    self.claim(&claim, &mut own, b);
                    return;
                }
                own.step();
                own.opt();
                b.par();
                let old = b.look(|_| ());
                let align = b.align;
                self.run(own.rest(), b);
                b.par();
                b.look = old;
                b.align = align;
            }
        }
    }

    fn appendix(&mut self) {
        self.back = true;
        self.counts = [0; 7];
    }

    /// 栏目的名字，文档改过的用它改的。
    fn title(&mut self, which: &str) -> String {
        let own = match which {
            "references" => ["refname", "bibname"]
                .iter()
                .find_map(|n| self.titles.get(*n)),
            "algorithm" => self.titles.get("algorithmcfname"),
            w => self.titles.get(&format!("{w}name")),
        };
        match own.cloned() {
            Some(t) => self.inline(&t),
            None => self.tongue.name(which).to_owned(),
        }
    }

    fn summary(&mut self, body: &str, b: &mut Block) {
        let title = self.title("abstract");
        let inner = self.blocks(body);
        b.block(&format!(
            "<blockquote><p align=\"center\"><strong>{title}</strong></p>\n{inner}</blockquote>\n"
        ));
    }

    fn code(&mut self, lang: &str, text: &str, b: &mut Block) {
        let text = text.strip_prefix('\n').unwrap_or(text);
        let mut out = String::new();
        self.desk.w.code(lang, text.trim_end(), &mut out);
        b.block(&out);
    }

    fn list(&mut self, kind: &str, opt: &str, body: &str, b: &mut Block) {
        self.lists += 1;
        let named = matches!(kind, "description" | "compactdesc");
        let ordered = matches!(kind, "enumerate" | "compactenum" | "inparaenum");
        // `label=(\alph*)` 和老的 `(a)`。
        let all = keys(opt);
        let label = key(&all, "label").unwrap_or(opt);
        let style = match label {
            l if l.contains("\\alph") => 'a',
            l if l.contains("\\Alph") => 'A',
            l if l.contains("\\roman") => 'i',
            l if l.contains("\\Roman") => 'I',
            l if l.contains("\\arabic") || l.contains('=') || l.is_empty() => {
                [' ', 'a', 'i', 'A'][(self.lists - 1).min(3)]
            }
            l => (l.chars())
                .find(|c| matches!(c, 'a' | 'A' | 'i' | 'I' | '1'))
                .unwrap_or('1'),
        };
        let start = key(&all, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
        let mut out = match (named, ordered) {
            (true, _) => "<dl>".to_owned(),
            (_, true) => super::ordered(style, start),
            _ => "<ul>".to_owned(),
        };
        out.push('\n');
        let mut n = start;
        for i in items(body) {
            let mut c = Cursor { s: i, at: 0 };
            c.step();
            let label = c.opt().map(str::to_owned);
            c.step();
            if ordered && label.is_none() {
                self.mark = match style {
                    'a' | 'A' => {
                        let base = if style == 'a' { b'a' } else { b'A' };
                        char::from(base + ((n.clamp(1, 26) - 1) as u8)).to_string()
                    }
                    _ => n.to_string(),
                };
                n += 1;
            }
            let inner = self.blocks(c.rest());
            let label = label.map(|l| self.inline(&l));
            match (named, label) {
                (true, l) => {
                    let l = l.unwrap_or_default();
                    let _ = write!(out, "<dt><strong>{l}</strong></dt><dd>");
                    super::item(&inner, &mut out);
                    out.push_str("</dd>\n");
                }
                (_, Some(l)) => {
                    out.push_str("<li style=\"list-style-type:none\">");
                    super::item(&with_lead(&format!("{l} "), &inner), &mut out);
                    out.push_str("</li>\n");
                }
                _ => {
                    out.push_str("<li>");
                    super::item(&inner, &mut out);
                    out.push_str("</li>\n");
                }
            }
        }
        out.push_str(match (named, ordered) {
            (true, _) => "</dl>\n",
            (_, true) => "</ol>\n",
            _ => "</ul>\n",
        });
        b.block(&out);
        self.lists -= 1;
    }

    fn float(&mut self, kind: &str, own: &mut Cursor, b: &mut Block) {
        own.opt();
        let made = self.captioned(kind, own.rest());
        b.block(&made);
    }

    /// 图、表：说明文字前面写上是第几幅。
    fn captioned(&mut self, kind: &str, body: &str) -> String {
        let mut b = Block {
            align: " align=\"center\"",
            ..Block::default()
        };
        self.titles.insert("float".into(), kind.to_owned());
        let old = self.figures.remove("sub");
        // algorithm2e 把步骤直接写在里面。
        let steps = kind == "algorithm"
            && !body.contains("{algorithmic}")
            && (body.contains("\\;") || body.contains("\\KwIn") || body.contains("\\KwData"));
        match steps {
            true => self.plain_steps(body, &mut b),
            false => self.run(body, &mut b),
        }
        if let Some(o) = old {
            self.figures.insert("sub".into(), o);
        }
        self.titles.remove("float");
        format!("<figure>{}</figure>\n", b.done())
    }

    fn caption(&mut self, kind: Option<&str>, star: bool, words: &str, b: &mut Block) {
        let own = self.titles.get("float").cloned();
        let kind = kind.map(str::to_owned).or(own).unwrap_or_default();
        let lead = match (&*kind, star) {
            (_, true) | ("", _) => String::new(),
            ("sub", _) => {
                let n = self.figures.entry("sub".into()).or_default();
                *n += 1;
                let c = char::from(b'a' + ((*n).clamp(1, 26) - 1) as u8);
                self.mark = format!("{c}");
                format!("({c}) ")
            }
            (k, _) => {
                let n = self.number(k);
                let title = self.title(k);
                self.mark.clone_from(&n);
                format!("<strong>{title}\u{a0}{n}</strong>\u{2002}")
            }
        };
        let words = self.inline(words);
        b.block(&format!("<p align=\"center\">{lead}{words}</p>\n"));
    }

    fn claim(&mut self, claim: &Claim, own: &mut Cursor, b: &mut Block) {
        let title = self.inline(&claim.title);
        let mut lead = format!("<strong>{title}");
        if let Some(counter) = &claim.counter {
            let n = self.figures.entry(counter.clone()).or_default();
            *n += 1;
            let n = *n;
            let top = if self.chapters {
                self.counts[2]
            } else {
                self.counts[3]
            };
            self.mark = match claim.within && top > 0 {
                true => format!("{}.{n}", self.top(top)),
                false => n.to_string(),
            };
            let _ = write!(lead, "\u{a0}{}", self.mark);
        }
        lead.push_str("</strong>");
        if let Some(who) = own.opt() {
            let who = self.inline(who);
            let _ = write!(lead, " ({who})");
        }
        b.par();
        b.html(&format!("{lead}\u{2002}"));
        self.run(own.rest(), b);
        b.par();
    }

    /// 一张幻灯片。
    fn frame(&mut self, own: &mut Cursor, b: &mut Block) {
        own.step();
        own.opt();
        own.opt();
        let mut title = String::new();
        if own.rest().starts_with('{') {
            title = self.inline(own.arg());
            if own.rest().starts_with('{') {
                let under = self.inline(own.arg());
                if !under.is_empty() {
                    let _ = write!(title, "<br/><small>{under}</small>");
                }
            }
        }
        b.block("<hr/>\n");
        if !title.is_empty() {
            b.block(&format!("<h3>{title}</h3>\n"));
        }
        self.run(own.rest(), b);
        b.par();
    }

    /// 标题、作者这些，写在 `\maketitle` 的地方。
    fn cover(&mut self, b: &mut Block) {
        for (kind, words) in std::mem::take(&mut self.front) {
            if kind == "title" {
                let t = self.inline(&words);
                b.block(&format!("<h1 align=\"center\">{t}</h1>\n"));
                continue;
            }
            let mut all = Vec::new();
            for one in apart(&words, |r| r.starts_with("\\and").then_some(4)) {
                let t = self.inline(one);
                if !t.trim().is_empty() {
                    all.push(t);
                }
            }
            let joined = all.join("\u{2003}");
            if joined.trim().is_empty() {
                continue;
            }
            match kind {
                "subtitle" => b.block(&format!(
                    "<p align=\"center\"><strong>{joined}</strong></p>\n"
                )),
                _ => b.block(&format!("<p align=\"center\">{joined}</p>\n")),
            }
        }
    }

    /// 图片：几个目录、几种扩展名里找。
    fn picture(&mut self, opt: &str, name: &str, b: &mut Block) {
        let name = name.trim().trim_matches('"').replace('\\', "/");
        let mut homes = vec![String::new()];
        homes.extend(self.pictures.iter().cloned());
        let kinds = [
            "", ".pdf", ".png", ".jpg", ".jpeg", ".eps", ".svg", ".PNG", ".JPG",
        ];
        let found = homes
            .iter()
            .flat_map(|h| kinds.iter().map(move |k| (h, k)))
            .map(|(h, k)| format!("{h}{name}{k}"))
            .find(|p| (self.desk.there)(p));
        let mut attrs = String::new();
        let all = keys(opt);
        let wide = key(&all, "width").and_then(share);
        let scale = key(&all, "scale").and_then(|s| s.parse::<f64>().ok());
        if let Some(w) = wide {
            attrs = format!(" width=\"{w:.0}%\"");
        } else if let Some(k) = scale.filter(|k| *k < 1.0) {
            attrs = format!(" style=\"max-width:{:.0}%\"", (k * 100.0).max(5.0));
        }
        let leaf = name.rsplit('/').next().unwrap_or(&name).to_owned();
        let mut out = String::new();
        self.desk
            .w
            .image(found.as_deref().unwrap_or(&name), &leaf, &attrs, &mut out);
        b.html(&out);
    }

    /// `\color` 的颜色。
    fn color(&self, model: Option<&str>, spec: &str) -> Option<[u8; 3]> {
        let nums = |s: &str| -> Option<Vec<f64>> {
            s.split(',').map(|n| n.trim().parse::<f64>().ok()).collect()
        };
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        match model.map(str::trim) {
            Some("rgb") => {
                let n = nums(spec)?;
                Some([byte(*n.first()?), byte(*n.get(1)?), byte(*n.get(2)?)])
            }
            Some("RGB") => {
                let n = nums(spec)?;
                let v = |i: usize| n.get(i).map(|v| v.clamp(0.0, 255.0) as u8);
                Some([v(0)?, v(1)?, v(2)?])
            }
            Some("HTML") => {
                let n = u32::from_str_radix(spec.trim(), 16).ok()?;
                Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
            }
            Some("gray") => Some([byte(spec.trim().parse().ok()?); 3]),
            Some("cmyk") => {
                let n = nums(spec)?;
                let k = 1.0 - n.get(3)?;
                let v = |i: usize| n.get(i).map(|v| byte((1.0 - v) * k));
                Some([v(0)?, v(1)?, v(2)?])
            }
            _ => {
                // `blue!50!black`：前面的占几成，其余是后面的，没有写的是白。
                let mut parts = spec.trim().split('!');
                let mut own = self.named(parts.next()?.trim())?;
                while let Some(k) = parts.next() {
                    let k = k.trim().parse::<f64>().ok()?.clamp(0.0, 100.0) / 100.0;
                    let other = match parts.next() {
                        Some(n) => self.named(n.trim())?,
                        None => [255; 3],
                    };
                    for (a, o) in own.iter_mut().zip(other) {
                        *a = (f64::from(*a) * k + f64::from(o) * (1.0 - k)).round() as u8;
                    }
                }
                Some(own)
            }
        }
    }

    fn named(&self, name: &str) -> Option<[u8; 3]> {
        if let Some(c) = self.colors.get(name) {
            return Some(*c);
        }
        signs::color(name)
    }

    fn tint(&self, model: Option<&str>, spec: &str) -> String {
        match self.color(model, spec) {
            // 黑的不写：深色的页面上要能看见。
            Some([0, 0, 0]) | None => String::new(),
            Some([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    }

    /// 引用的记号：`kind` 说怎么写，全文排完换成号。
    fn later(&mut self, kind: char, name: &str, b: &mut Block) {
        let name = name.trim();
        let to = match kind {
            'r' | 'e' => format!("#{name}"),
            _ => format!("#cite-{name}"),
        };
        b.flush();
        let words = format!("{OPEN}{kind}{}{CLOSE}", escape(name));
        self.desk.link(&to, &words, &mut b.para);
    }

    fn cite(&mut self, how: &str, c: &mut Cursor, b: &mut Block) {
        c.star();
        let first = c.opt();
        let second = c.opt();
        let (before, after) = match (first, second) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => ("", a),
            _ => ("", ""),
        };
        let names = c.arg();
        let own: Vec<&str> = names
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .collect();
        for n in &own {
            if !self.asked.iter().any(|a| a == n) {
                self.asked.push((*n).to_owned());
            }
        }
        if how == "nocite" {
            return;
        }
        let kind = match &*how.to_ascii_lowercase() {
            h if h.contains("author") => 'a',
            h if h.contains("year") => 'y',
            "citet" | "textcite" | "citealt" | "citeal" | "newcite" => 't',
            _ => 'c',
        };
        let boxed = kind == 'c' && how != "citealp" && how != "citenum";
        let up = matches!(how, "supercite" | "upcite" | "textsuperscriptcite");
        if up {
            b.html("<sup>");
        }
        if boxed {
            b.run.push('[');
        }
        if !before.is_empty() {
            self.run(before, b);
            b.run.push(' ');
        }
        for (i, n) in own.iter().enumerate() {
            if i > 0 {
                b.run.push_str(", ");
            }
            self.later(kind, n, b);
        }
        if !after.is_empty() {
            b.run.push_str(", ");
            self.run(after, b);
        }
        if boxed {
            b.run.push(']');
        }
        if up {
            b.html("</sup>");
        }
    }

    /// 全文排完了，把引用的记号换成号。
    fn settled(&self, out: &str) -> String {
        let mut done = String::with_capacity(out.len());
        let mut rest = out;
        while let Some((before, after)) = rest.split_once(OPEN) {
            done.push_str(before);
            let (own, after) = after.split_once(CLOSE).unwrap_or((after, ""));
            let kind = own.chars().next().unwrap_or('r');
            let name = &own[own.char_indices().nth(1).map_or(own.len(), |c| c.0)..];
            let raw = |n: &str| escape(n) == name;
            match kind {
                'r' | 'e' => {
                    let found = self.labels.iter().find(|l| raw(l.0)).map(|l| &**l.1);
                    match (found.filter(|f| !f.is_empty()), kind) {
                        (Some(n), 'e') => {
                            let _ = write!(done, "({})", escape(n));
                        }
                        (Some(n), _) => done.push_str(&escape(n)),
                        _ => done.push_str(name),
                    }
                }
                _ => {
                    let at = self.books.iter().position(|b| raw(&b.key));
                    let by = at.and_then(|i| self.books[i].by.as_ref());
                    let n = at.map(|i| (i + 1).to_string());
                    let n = n.as_deref().unwrap_or(name);
                    match (kind, by) {
                        ('a', Some((who, _))) => done.push_str(who),
                        ('y', Some((_, year))) => done.push_str(year),
                        ('t', Some((who, _))) => {
                            let _ = write!(done, "{who} [{n}]");
                        }
                        ('t', None) => {
                            let _ = write!(done, "[{n}]");
                        }
                        _ => done.push_str(n),
                    }
                }
            }
            rest = after;
        }
        done.push_str(rest);
        done
    }
}

/// 写在头一段的最前面。
fn with_lead(lead: &str, body: &str) -> String {
    match body.strip_prefix("<p>") {
        Some(rest) => format!("<p>{lead}{rest}"),
        None => format!("<p>{lead}</p>\n{body}"),
    }
}

#[cfg(test)]
mod tests;
