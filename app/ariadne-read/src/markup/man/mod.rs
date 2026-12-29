//! Unix 的手册页：man 和 mdoc 两套宏。

mod mdoc;
mod roff;
mod tbl;

use std::rc::Rc;

use roff::{Line, Pen, Roff};

use super::{DEEPEST, Desk, item, tight, url_at};
use crate::office::xml::escape;

mod style {
    pub const BOLD: u8 = 1;
    pub const LEAN: u8 = 2;
    pub const MONO: u8 = 4;
    pub const UP: u8 = 8;
    pub const DOWN: u8 = 16;
}

/// 一个字，和它的样子；`link` 是第几个链接，0 是没有。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ink {
    c: char,
    style: u8,
    link: u16,
}

/// 是不是手册页：开头不远处有这两套宏的标题。
pub(super) fn is(text: &str) -> bool {
    let known = [
        "TH", "Dd", "Dt", "SH", "Sh", "so", "de", "de1", "if", "ie", "ds", "nr", "nh", "ad", "TS",
        "EQ", "PP", "ig", "mso", "do", "tr", "hw", "als", "pc", "ta", "ft", "ll", "hy", "rm", "rn",
        "eo", "ec", "lf", "nf", "HEAD", "Os", "UC", "AT", "LO", "am", "it", "ss", "cs",
    ];
    let mut lines = text.lines().map(str::trim_end).filter(|l| !l.is_empty());
    let first = lines.find(|l| {
        let own = l.trim_start_matches(['.', '\'']).trim_start();
        !(own.starts_with("\\\"") || own.is_empty())
    });
    first
        .and_then(|l| l.strip_prefix(['.', '\'']))
        .and_then(|l| l.split_whitespace().next())
        .is_some_and(|w| known.contains(&w))
}

pub(super) fn write(text: &str, desk: &mut Desk) -> String {
    let near = desk.near;
    let mut lost = 0;
    let mut file = |name: &str| {
        // `.so man3/x.3` 是从放手册的那个文件夹算起的。
        let last = name.rsplit('/').next().unwrap_or(name);
        let found = near(name)
            .or_else(|| near(&format!("../{name}")))
            .or_else(|| near(last));
        lost += usize::from(found.is_none());
        found
    };
    let mut m = Man {
        roff: Roff::new(text, &mut file),
        d: desk,
        stack: vec![Level::default()],
        margins: vec![Margin::default()],
        text: Vec::new(),
        line: Vec::new(),
        links: vec![String::new()],
        pen: Pen::default(),
        wait: Vec::new(),
        raw: 0,
        apart: 0,
        joined: false,
        name: String::new(),
        foot: Vec::new(),
        docs: mdoc::State::default(),
    };
    m.go(0);
    m.all_closed();
    let foot = std::mem::take(&mut m.foot);
    let mut out = m.stack.swap_remove(0).body;
    let foot: Vec<String> = foot
        .iter()
        .filter(|f| !f.is_empty())
        .map(|f| escape(f))
        .collect();
    if !foot.is_empty() {
        out.push_str(&format!("<hr/>\n<p>{}</p>\n", foot.join(" · ")));
    }
    drop(m);
    desk.lost += lost;
    if out.is_empty() && lost > 0 {
        // 只写着去看另一份的。
        desk.as_is(text, &mut out);
        desk.raw -= 1;
    }
    out
}

/// 正在写的一层：里面写好的，和它自己的记号。
#[derive(Default)]
struct Level {
    kind: Kind,
    open: String,
    close: &'static str,
    body: String,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    #[default]
    Plain,
    /// 一个列表，按什么记号；和里面的一项。
    List(Mark),
    Item,
    Row,
    /// 缩进了的一段。
    Set,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mark {
    Word,
    Dot,
    Number,
    None,
    Table,
}

/// 一次缩进：从哪一层开始。
#[derive(Default, Clone, Copy)]
struct Margin {
    base: usize,
    /// `.in` 挪的，不是 `.RS`。
    moved: bool,
}

/// 下一行字用来做什么。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    Tag,
    More,
    Head(u8),
    Font(u8),
}

struct Man<'d, 'a, 'n> {
    d: &'d mut Desk<'a>,
    roff: Roff<'n>,
    stack: Vec<Level>,
    margins: Vec<Margin>,
    /// 这一段的字；和这一行还没有放进去的。
    text: Vec<Ink>,
    line: Vec<Ink>,
    links: Vec<String>,
    pen: Pen,
    wait: Vec<Wait>,
    /// 照原样分行的有几层。
    raw: usize,
    /// 接下来几行各占一行。
    apart: usize,
    /// 前后两行连在一起，中间没有空格。
    joined: bool,
    name: String,
    foot: Vec<String>,
    docs: mdoc::State,
}

/// 不影响内容的命令：断字、对齐、分页、换行距、纸有多大。
const IDLE: &str = " ad na hy nh ne ll pl ps vs fam lg ss cs ec eo cc c2 uf cu mk rt ns rs wh ch \
    dt it itc em ev ex nx rd di da box boxa bp pn po lt tl pc pm tm tm1 tmc ab fp fl nm nn mc lc tc \
    af hc hw hla hpf hcode lf aln cflags char fchar defcolor device gcolor fcolor fzoom kern \
    linetabs msoft mso nroff troff open output psbb pso rchar schar special spacewidth sty \
    substring tkf trf trin unformat vpt warn warnscale writec color composite chop ta \
    PD DT AT UC PU LO IX BB EB HEAD hys hym psfig length blm lsm ";

impl Man<'_, '_, '_> {
    fn go(&mut self, least: usize) {
        while let Some(l) = self.roff.next(least) {
            match l {
                Line::Text(s) => self.words(&s),
                Line::Call(name, rest) => self.call(&name, &rest),
            }
        }
    }

    fn body(&mut self) -> &mut String {
        let last = self.stack.len() - 1;
        &mut self.stack[last].body
    }

    fn open(&mut self, kind: Kind, open: &str, close: &'static str) {
        self.finish();
        self.stack.push(Level {
            kind,
            open: open.to_owned(),
            close,
            body: String::new(),
        });
    }

    fn close(&mut self) {
        self.finish();
        if self.stack.len() < 2 {
            return;
        }
        let Some(l) = self.stack.pop() else { return };
        let body = if l.kind == Kind::Item && l.close == "</li>\n" {
            let mut own = String::new();
            item(&l.body, &mut own);
            own
        } else if l.kind == Kind::Item {
            tight(&l.body).to_owned()
        } else {
            l.body
        };
        let out = self.body();
        out.push_str(&l.open);
        out.push_str(&body);
        out.push_str(l.close);
    }

    /// 关到只剩 `n` 层。
    fn close_to(&mut self, n: usize) {
        self.finish();
        while self.stack.len() > n.max(1) {
            self.close();
        }
    }

    fn all_closed(&mut self) {
        self.wait.clear();
        self.close_to(1);
        self.margins.truncate(1);
        self.docs.closed();
    }

    fn base(&self) -> usize {
        self.margins.last().map_or(0, |m| m.base).max(1)
    }

    /// 写完这一段。
    fn finish(&mut self) {
        self.settle();
        let ink = std::mem::take(&mut self.text);
        self.joined = false;
        if self.stack.last().is_some_and(|l| l.kind == Kind::Row) && !ink.is_empty() {
            let mut row = String::new();
            for cell in ink.split(|i| i.c == '\t') {
                row.push_str(&format!("<td>{}</td>", self.html(cell)));
            }
            self.body().push_str(&row);
            return;
        }
        if ink.iter().all(|i| i.c.is_whitespace()) {
            return;
        }
        if self.raw > 0 {
            let ink = spread(&ink);
            let wide = ink
                .split(|i| i.c == '\n')
                .map(<[Ink]>::len)
                .max()
                .unwrap_or(0);
            // 按八十个字一行写的，缩小了放得下就不折行。
            let sets = self
                .stack
                .iter()
                .filter(|l| matches!(l.kind, Kind::Set | Kind::Item))
                .count();
            let room = 58_usize.saturating_sub(sets * 4).max(20);
            let size = room as f64 / wide.max(1) as f64;
            let size = match size {
                1.0.. => String::new(),
                _ => format!(" style=\"font-size:{:.0}%\"", size.max(0.62) * 90.0),
            };
            let own = self.html(&ink);
            self.body().push_str(&format!("<pre{size}>{own}</pre>\n"));
        } else {
            let own = self.html(&ink);
            self.body().push_str(&format!("<p>{own}</p>\n"));
        }
    }

    /// 这一行写完了，放进这一段或者它等着的地方。
    fn settle(&mut self) {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            return;
        }
        match self.wait.last().copied() {
            Some(Wait::Tag | Wait::More) => {
                self.wait.pop();
                self.tag(&line);
                return;
            }
            Some(Wait::Head(n)) => {
                self.wait.pop();
                self.head(n, &line);
                return;
            }
            _ => {}
        }
        let glue = std::mem::take(&mut self.joined);
        if let Some(last) = self.text.last()
            && !glue
            && last.c != '\n'
        {
            let c = if self.raw > 0 { '\n' } else { ' ' };
            let style = last.style & line[0].style;
            self.text.push(Ink { c, style, link: 0 });
        }
        self.text.extend(line);
        if self.apart > 0 {
            self.apart -= 1;
            self.cut();
        }
    }

    /// 从这里另起一行，还在这一段里。
    fn cut(&mut self) {
        self.settle();
        if self.text.last().is_some_and(|l| l.c != '\n') {
            self.text.push(Ink {
                c: '\n',
                style: 0,
                link: 0,
            });
        }
        self.joined = false;
    }

    /// 一行字。
    fn words(&mut self, s: &str) {
        if s.trim().is_empty() {
            if self.raw > 0 {
                self.settle();
                let n = usize::from(self.text.last().is_some_and(|l| l.c != '\n')) + 1;
                let blank = Ink {
                    c: '\n',
                    style: 0,
                    link: 0,
                };
                if !self.text.is_empty() {
                    self.text.extend(std::iter::repeat_n(blank, n));
                }
            } else if self.wait.is_empty() {
                self.finish();
            }
            return;
        }
        // 有的转换工具用挪来挪去的办法排列表的记号。
        if let Some(mark) = s
            .strip_prefix("\\h'-")
            .and_then(|r| r.split_once('\''))
            .and_then(|(_, r)| r.split_once("\\h'+"))
            .filter(|(m, r)| m.len() < 20 && r.ends_with("\\c"))
        {
            let mark = mark.0.trim().to_owned();
            self.point(&mark);
            return;
        }
        let font = match self.wait.last() {
            Some(Wait::Font(f)) => {
                let f = *f;
                self.wait.pop();
                Some(f)
            }
            _ => None,
        };
        let mut line = Vec::new();
        let old = self.pen;
        if let Some(f) = font {
            self.pen.font = f;
        }
        self.roff.ink(s, &mut self.pen, &mut line);
        if font.is_some() {
            self.pen = old;
        }
        let lead = line.iter().take_while(|i| i.c == ' ').count();
        if lead > 0 && self.raw == 0 {
            // 空格起头的，另起一行，缩进照旧。
            self.cut();
            for i in &mut line[..lead] {
                i.c = '\u{a0}';
            }
        }
        self.settle();
        self.line = line;
        self.settle();
        self.joined = s.ends_with("\\c");
        self.docs.after_words();
    }

    /// 一个宏的参数里的字，用 `font` 写。
    fn said(&mut self, s: &str, font: u8) {
        let mut pen = Pen {
            font,
            last: font,
            ..Pen::default()
        };
        self.roff.ink(s, &mut pen, &mut self.line);
    }

    fn call(&mut self, name: &str, rest: &str) {
        if self.plain(name, rest) || self.mdoc(name, rest) {
            return;
        }
        let small = name.len() <= 2 && name.chars().all(|c| c.is_ascii_lowercase());
        if small || IDLE.contains(&format!(" {name} ")) {
            return;
        }
        self.finish();
        let mut out = String::new();
        self.d.as_is(&format!(".{name} {rest}"), &mut out);
        self.body().push_str(&out);
    }

    /// man 的宏，和排版语言自己的命令；不是的返回 `false`。
    fn plain(&mut self, name: &str, rest: &str) -> bool {
        const FONTS: [(&str, u8); 6] = [
            ("B", style::BOLD),
            ("I", style::LEAN),
            ("R", 0),
            ("SM", 0),
            ("SB", style::BOLD),
            ("CW", style::MONO),
        ];
        if let Some((_, f)) = FONTS.iter().find(|f| f.0 == name) {
            let all = roff::args(rest);
            if all.is_empty() {
                self.wait.push(Wait::Font(*f));
            } else {
                self.settle();
                self.said(&all.join(" "), *f);
                self.settle();
                self.joined = rest.ends_with("\\c");
            }
            return true;
        }
        let one = |c: char| match c {
            'B' => Some(style::BOLD),
            'I' => Some(style::LEAN),
            'R' => Some(0),
            _ => None,
        };
        let mut pair = name.chars().map(one);
        if name.len() == 2
            && let (Some(Some(a)), Some(Some(b))) = (pair.next(), pair.next())
        {
            self.settle();
            for (i, s) in roff::args(rest).iter().enumerate() {
                self.said(s, if i % 2 == 0 { a } else { b });
            }
            self.settle();
            self.joined = rest.ends_with("\\c");
            return true;
        }
        let first = || roff::args(rest).into_iter().next().unwrap_or_default();
        match name {
            "TH" => {
                let mut a = roff::args(rest).into_iter();
                let mut next = || a.next().unwrap_or_default();
                let (title, section, date, from, book) = (next(), next(), next(), next(), next());
                self.title(&title, &section, &book, [&from, &date]);
            }
            "SH" | "SS" => {
                self.all_closed();
                self.raw = 0;
                self.pen = Pen::default();
                self.wait = vec![Wait::Head(if name == "SH" { 2 } else { 3 })];
                let all = roff::args(rest);
                if !all.is_empty() {
                    self.said(&all.join(" "), 0);
                    self.settle();
                }
            }
            "PP" | "P" | "LP" | "HP" => {
                self.pen = Pen::default();
                self.close_to(self.base());
                if self.raw > 0 && name == "PP" {
                    self.finish();
                }
            }
            "TP" | "TQ" => {
                self.pen = Pen::default();
                self.settle();
                self.wait = vec![if name == "TP" { Wait::Tag } else { Wait::More }];
            }
            "IP" => {
                self.pen = Pen::default();
                let tag = first();
                if tag.is_empty() {
                    self.finish();
                    let base = self.base();
                    if self.stack.len() == base {
                        self.open(Kind::Set, SET, "</div>\n");
                    }
                } else {
                    self.point(&tag);
                }
            }
            "RS" | "INDENT" => self.shift(&first(), false),
            "RE" | "UNINDENT" => self.back(false),
            "in" if self.roff.deep() == 1 => {
                let n = rest.trim();
                self.finish();
                if n.starts_with('+') || n.starts_with(|c: char| c.is_ascii_digit() && c != '0') {
                    self.shift(n.trim_start_matches('+'), true);
                } else if self.margins.last().is_some_and(|m| m.moved) {
                    self.back(true);
                }
            }
            "nf" | "EX" if self.raw == 0 => {
                self.finish();
                self.raw = 1;
            }
            "fi" | "EE" => {
                self.finish();
                self.raw = 0;
            }
            "br" | "ti" => self.cut(),
            "sp" => {
                if self.raw > 0 {
                    self.words("");
                } else if self.wait.is_empty() && !rest.trim_start().starts_with('-') {
                    self.finish();
                }
            }
            "ce" | "rj" => {
                self.cut();
                self.apart = self.roff.sum(rest).clamp(1.0, 1e4) as usize;
            }
            "ul" => self.wait.push(Wait::Font(style::LEAN)),
            "ft" => self.pen.pick(rest.trim()),
            "UR" | "MT" => {
                self.settle();
                let to = first();
                let to = if name == "MT" {
                    format!("mailto:{to}")
                } else {
                    to
                };
                let link = self.led(&to);
                self.docs.linked = Some((link, self.text.len()));
            }
            "UE" | "ME" => {
                self.settle();
                if let Some((link, from)) = self.docs.linked.take() {
                    let from = from.min(self.text.len());
                    if self.text[from..].iter().all(|i| i.c == ' ') {
                        let url = self.links[usize::from(link)].clone();
                        let url = url.trim_start_matches("mailto:").to_owned();
                        self.said(&url.replace('\\', "\\e"), 0);
                        self.settle();
                    }
                    let blank = self.text[from..].iter().take_while(|i| i.c == ' ').count();
                    for i in &mut self.text[from + blank..] {
                        i.link = link;
                    }
                }
                let after = first();
                if !after.is_empty() {
                    self.joined = true;
                    self.said(&after, 0);
                    self.settle();
                }
            }
            "MR" => {
                self.settle();
                for (i, s) in roff::args(rest).iter().enumerate() {
                    match i {
                        0 => self.said(s, style::BOLD),
                        1 => self.said(&format!("({s})"), 0),
                        _ => self.said(s, 0),
                    }
                }
                self.settle();
            }
            "SY" => {
                self.cut();
                self.said(rest, style::BOLD);
                self.settle();
            }
            "YS" => self.finish(),
            "OP" => {
                self.settle();
                self.said("[", 0);
                for (i, s) in roff::args(rest).iter().enumerate() {
                    if i > 0 {
                        self.said(" ", 0);
                    }
                    self.said(s, if i == 0 { style::BOLD } else { style::LEAN });
                }
                self.said("]", 0);
                self.settle();
            }
            "so" => {
                if let Some(t) = self
                    .roff
                    .file(rest.trim())
                    .filter(|_| self.roff.deep() < 20)
                {
                    self.roff.push(roff::sheet(&t));
                }
            }
            "TS" => {
                self.finish();
                let lines = self.roff.until("TE");
                self.table(&lines);
            }
            "EQ" | "PS" | "GS" => {
                self.finish();
                let end = match name {
                    "EQ" => "EN",
                    "PS" => "PE",
                    _ => "GE",
                };
                let lines = self.roff.until(end);
                if lines
                    .iter()
                    .any(|l| !l.trim().is_empty() && !l.starts_with("delim"))
                {
                    let mut out = String::new();
                    self.d.as_is(&lines.join("\n"), &mut out);
                    self.body().push_str(&out);
                }
            }
            _ => return false,
        }
        true
    }

    /// `名字(节)`，和书名；`foot` 写在最后。
    fn title(&mut self, title: &str, section: &str, book: &str, foot: [&str; 2]) {
        self.all_closed();
        let name = self.bare(title);
        let section = self.bare(section);
        let whole = match section.is_empty() {
            true => name.clone(),
            false => format!("{name}({section})"),
        };
        if whole.is_empty() {
            return;
        }
        let book = self.bare(book);
        self.foot = foot.iter().map(|f| self.bare(f)).collect();
        let out = self.body();
        out.push_str(&format!("<h1>{}</h1>\n", escape(&whole)));
        if !book.is_empty() {
            out.push_str(&format!("<p>{}</p>\n", escape(&book)));
        }
        self.name = whole;
    }

    /// 只要字，不要样子。
    fn bare(&self, s: &str) -> String {
        let mut ink = Vec::new();
        self.roff.ink(s, &mut Pen::default(), &mut ink);
        plain(&ink)
    }

    fn head(&mut self, level: u8, line: &[Ink]) {
        let own = self.html(line);
        self.docs.head(&plain(line));
        self.body()
            .push_str(&format!("<h{level}>{own}</h{level}>\n"));
    }

    /// 往里缩一层；跟在列表的一项后面的，已经缩进去了。
    fn shift(&mut self, by: &str, moved: bool) {
        self.finish();
        self.wait.clear();
        if self.margins.len() > DEEPEST {
            self.margins.push(Margin {
                base: self.stack.len(),
                moved,
            });
            return;
        }
        let flat = !by.is_empty() && self.roff.sum(by) <= 0.0;
        let inside = self.stack.len() > self.base();
        if flat || inside {
            self.open(Kind::Plain, "", "");
        } else {
            self.open(Kind::Set, SET, "</div>\n");
        }
        self.margins.push(Margin {
            base: self.stack.len(),
            moved,
        });
    }

    fn back(&mut self, moved: bool) {
        self.finish();
        self.wait.clear();
        while self.margins.len() > 1 {
            let Some(m) = self.margins.pop() else { break };
            self.close_to(m.base.saturating_sub(1));
            if m.moved == moved {
                break;
            }
        }
    }

    /// `.IP 记号`：点和数字当列表的记号，别的写在上面。
    fn point(&mut self, mark: &str) {
        let shown = self.bare(mark);
        let own = shown.trim();
        let digits = own.trim_matches(['(', ')', '.', '[', ']']);
        let number = (own.len() > digits.len())
            .then(|| digits.parse::<u32>().ok())
            .flatten();
        if let Some(n) = number {
            self.list(Mark::Number, &super::ordered('1', n), "</ol>\n");
            self.open(Kind::Item, &format!("<li value=\"{n}\">"), "</li>\n");
        } else {
            self.wait = vec![Wait::Tag];
            self.said(mark, 0);
            self.settle();
        }
    }

    /// 现在在这种列表里，前一项已经关上；没有就开一个。
    fn list(&mut self, mark: Mark, open: &str, close: &'static str) {
        self.finish();
        let base = self.base();
        let same = self
            .stack
            .get(base)
            .is_some_and(|l| l.kind == Kind::List(mark));
        self.close_to(if same { base + 1 } else { base });
        if !same {
            self.open(Kind::List(mark), open, close);
        }
    }

    /// 列表里一项的名字写好了。
    fn tag(&mut self, line: &[Ink]) {
        if matches!(
            plain(line).as_str(),
            "\u{2022}" | "*" | "-" | "+" | "o" | "\u{b7}" | "\u{2013}"
        ) {
            self.list(Mark::Dot, "<ul>", "</ul>\n");
            self.open(Kind::Item, "<li>", "</li>\n");
            return;
        }
        let own = self.html(line);
        let base = self.base();
        // 紧跟着前一个名字的，共用一段说明。
        let bare = self.text.is_empty()
            && self.stack.len() == base + 2
            && self.stack[base].kind == Kind::List(Mark::Word)
            && self.stack[base + 1].body.is_empty();
        if bare {
            self.stack.pop();
        } else {
            self.list(Mark::Word, "<dl>", "</dl>\n");
        }
        self.body().push_str(&format!("<dt>{own}</dt>"));
        self.open(Kind::Item, "<dd>", "</dd>\n");
    }

    /// 第几个链接。
    fn led(&mut self, to: &str) -> u16 {
        let to = match to.strip_prefix('#') {
            Some(_) => to.to_owned(),
            None => self.bare(to),
        };
        match u16::try_from(self.links.len()) {
            Ok(n) if !to.is_empty() => {
                self.links.push(to);
                n
            }
            _ => 0,
        }
    }

    /// 几行单独的文字写成什么样，不影响外面。
    fn apart_from(&mut self, lines: Vec<String>) -> String {
        let deep = self.roff.deep();
        if deep > DEEPEST {
            return String::new();
        }
        self.finish();
        let margins = std::mem::take(&mut self.margins);
        let (raw, pen) = (std::mem::take(&mut self.raw), self.pen);
        self.pen = Pen::default();
        self.stack.push(Level::default());
        let at = self.stack.len();
        self.margins = vec![Margin {
            base: at,
            moved: false,
        }];
        self.roff.push(Rc::new(lines));
        self.go(deep);
        self.close_to(at);
        self.wait.clear();
        let own = self.stack.pop().map(|l| l.body).unwrap_or_default();
        (self.margins, self.raw, self.pen) = (margins, raw, pen);
        tight(&own).to_owned()
    }

    /// 写成网页；网址和别的手册的名字能点。
    fn html(&mut self, ink: &[Ink]) -> String {
        let from = ink
            .iter()
            .take_while(|i| i.c.is_whitespace() && i.c != '\u{a0}')
            .count();
        let from = if self.raw > 0 { 0 } else { from };
        let mut ink = ink[from..].to_vec();
        while ink.last().is_some_and(|i| i.c.is_whitespace()) {
            ink.pop();
        }
        self.point_out(&mut ink);
        let mut out = String::with_capacity(ink.len() * 5 / 4);
        for part in ink.chunk_by(|a, b| a.link == b.link) {
            let end = match self.links.get(usize::from(part[0].link)) {
                Some(l) if part[0].link > 0 => self.d.w.link(l, &mut out),
                _ => "",
            };
            for run in part.chunk_by(|a, b| a.style == b.style) {
                const TAGS: [(u8, &str); 5] = [
                    (style::BOLD, "b"),
                    (style::LEAN, "em"),
                    (style::MONO, "code"),
                    (style::UP, "sup"),
                    (style::DOWN, "sub"),
                ];
                let on = TAGS.iter().filter(|t| run[0].style & t.0 != 0);
                // 整段都是等宽的，不再单写。
                let on: Vec<&str> = on
                    .map(|t| t.1)
                    .filter(|t| self.raw == 0 || *t != "code")
                    .collect();
                on.iter().for_each(|t| out.push_str(&format!("<{t}>")));
                let words: String = run.iter().map(|i| i.c).collect();
                let words = escape(&words);
                if self.raw > 0 {
                    out.push_str(&words);
                } else {
                    let words = words.replace('\t', "\u{a0}\u{a0}\u{a0} ");
                    out.push_str(&words.replace('\n', "<br/>"));
                }
                on.iter()
                    .rev()
                    .for_each(|t| out.push_str(&format!("</{t}>")));
            }
            out.push_str(end);
        }
        out
    }

    /// 找出网址，和旁边就有的别的手册：`名字(节)`。
    fn point_out(&mut self, ink: &mut [Ink]) {
        let text: String = ink.iter().map(|i| i.c).collect();
        let hints = text.contains("://") || text.contains('(') || text.contains("mailto:");
        if !hints || ink.iter().all(|i| i.link > 0) {
            return;
        }
        let at: Vec<usize> = text.char_indices().map(|c| c.0).collect();
        let mut i = 0;
        let mut word = false;
        while i < ink.len() {
            let c = ink[i].c;
            let rest = &text[at[i]..];
            let found = if ink[i].link == 0 && !word && c.is_ascii_lowercase() {
                url_at(rest).map(|n| (i, i + rest[..n].chars().count(), rest[..n].to_owned()))
            } else if c == '(' {
                self.other(&text[..at[i]], rest)
                    .map(|(name, n, to)| (i - name, i + n, to))
            } else {
                None
            };
            word = c.is_alphanumeric();
            let Some((a, b, to)) = found else {
                i += 1;
                continue;
            };
            let link = self.led(&to.replace('\\', "\\e"));
            for x in &mut ink[a..b.min(text.chars().count())] {
                if x.link == 0 {
                    x.link = link;
                }
            }
            i = b;
        }
    }

    /// `before` 的末尾是一份手册的名字，`rest` 起头是它在哪一节，而且旁边就有：
    /// 名字几个字，节几个字，和它在哪里。
    fn other(&self, before: &str, rest: &str) -> Option<(usize, usize, String)> {
        let end = rest.find(')')?;
        let section = &rest[1..end];
        let first = section.chars().next()?;
        let fits = section.len() <= 5
            && (first.is_ascii_digit() || matches!(section, "n" | "l"))
            && section.chars().all(|c| c.is_ascii_alphanumeric());
        let own = |c: char| c.is_ascii_alphanumeric() || "_.+-@[".contains(c);
        let start = before.rfind(|c| !own(c)).map_or(0, |n| {
            n + before[n..].chars().next().map_or(1, char::len_utf8)
        });
        let name = &before[start..];
        if !fits || name.is_empty() || name.starts_with(['.', '-']) {
            return None;
        }
        if self
            .name
            .eq_ignore_ascii_case(&format!("{name}({section})"))
        {
            return None;
        }
        let near = format!("{name}.{section}");
        let far = format!("../man{first}/{near}");
        let to = [near, far].into_iter().find(|p| (self.d.there)(p))?;
        Some((name.len(), end + 1, to))
    }
}

const SET: &str = "<div style=\"margin-left:2em\">";

fn plain(ink: &[Ink]) -> String {
    let all: String = ink.iter().map(|i| i.c).collect();
    all.trim().to_owned()
}

/// 照原样写的几行，制表符换成空格。
fn spread(ink: &[Ink]) -> Vec<Ink> {
    let mut out = Vec::with_capacity(ink.len());
    let mut col = 0;
    for i in ink {
        match i.c {
            '\t' => {
                let n = 8 - col % 8;
                out.extend(std::iter::repeat_n(Ink { c: ' ', ..*i }, n));
                col += n;
            }
            '\n' => {
                out.push(*i);
                col = 0;
            }
            _ => {
                out.push(*i);
                col += 1;
            }
        }
    }
    out
}
