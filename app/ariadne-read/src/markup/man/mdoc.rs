//! mdoc：BSD 的手册用的宏，写的是这个词是什么（选项、参数、函数），不是它什么样。

use super::{Ink, Kind, Man, Mark, SET, Wait, plain, roff, style};

#[derive(Default)]
pub(super) struct State {
    /// 手册讲的是哪个命令；第一个 `.Nm` 定的。
    name: String,
    section: String,
    /// 在哪一节：名字、用法，还是别的。
    part: Part,
    date: String,
    lists: Vec<List>,
    /// `.Bd` 开的几块，是不是照原样分行。
    shows: Vec<(bool, usize)>,
    /// `.Sm off`：词和词之间不空格。
    close: bool,
    /// 下一个词不空格。
    glue: bool,
    /// `.Rs` 里的一条参考文献。
    cited: Option<Vec<(char, String)>>,
    function: bool,
    listed: usize,
    /// `.UR` 开的链接，和从这一段的第几个字起。
    pub linked: Option<(u16, usize)>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Part {
    #[default]
    Other,
    Name,
    Use,
}

#[derive(Clone, Copy)]
struct List {
    mark: Mark,
    at: usize,
}

impl State {
    pub fn closed(&mut self) {
        self.lists.clear();
        self.shows.clear();
        self.cited = None;
        self.linked = None;
    }

    pub fn head(&mut self, text: &str) {
        self.part = match text {
            "NAME" => Part::Name,
            "SYNOPSIS" => Part::Use,
            _ => Part::Other,
        };
    }

    pub fn after_words(&mut self) {
        self.glue = false;
    }
}

struct Word {
    text: String,
    /// 当宏认的词。
    call: bool,
}

/// 可以写在一行中间的宏。
const CALLS: &str = " Ac Ad An Ao Ap Aq Ar Bc Bo Bq Brc Bro Brq Bsx Bx Cd Cm Dc Do Dq Dv Dx Ec Em En \
    Eo Er Es Ev Fa Fc Fl Fn Fo Ft Fx Ic In Lb Li Lk Ms Mt Nm No Ns Nx Oc Oo Op Ox Pa Pc Pf Po Pq \
    Qc Ql Qo Qq Sc So Sq St Sx Sy Ta Tn Ux Va Vt Xc Xo Xr At ";

/// 只在行首的宏。
const LINES: &str = " Dd Dt Os Sh Ss Pp Lp Bl It El Bd Ed D1 Dl Nd Bk Ek Rs Re Ex Rv Sm Bt Ud Fd \
    Tg Hf Db Fr Ot ";

fn ends(w: &str) -> bool {
    matches!(w, "." | "," | ":" | ";" | ")" | "]" | "?" | "!")
}

fn starts(w: &str) -> bool {
    matches!(w, "(" | "[")
}

fn words(rest: &str) -> Vec<Word> {
    // 引号里的不当宏认。
    let mut from = 0;
    roff::args(rest)
        .into_iter()
        .map(|text| {
            let lead = rest[from..].len() - rest[from..].trim_start().len();
            let own = rest[from + lead..].starts_with('"');
            let used = rest[from + lead..].find(text.as_str()).unwrap_or(0) + text.len();
            from = (from + lead + used + usize::from(own)).min(rest.len());
            while !rest.is_char_boundary(from) {
                from += 1;
            }
            Word {
                call: !own && CALLS.contains(&format!(" {text} ")),
                text,
            }
        })
        .collect()
}

/// 两头的记号。
fn pair(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "Op" | "Oo" | "Oc" | "Bq" | "Bo" | "Bc" => ("[", "]"),
        "Dq" | "Do" | "Dc" => ("\u{201c}", "\u{201d}"),
        "Sq" | "So" | "Sc" | "Ql" => ("\u{2018}", "\u{2019}"),
        "Qq" | "Qo" | "Qc" => ("\"", "\""),
        "Pq" | "Po" | "Pc" => ("(", ")"),
        "Brq" | "Bro" | "Brc" => ("{", "}"),
        "Aq" | "Ao" | "Ac" => ("<", ">"),
        _ => return None,
    })
}

/// 这个词用什么字体。
fn font(name: &str) -> Option<u8> {
    Some(match name {
        "Cm" | "Ic" | "Sy" | "Cd" | "Fl" | "Nm" | "Fd" | "Ms" => style::BOLD,
        "Ar" | "Em" | "Fa" | "Ft" | "Pa" | "Va" | "Vt" | "Ad" => style::LEAN,
        "Li" | "Dv" | "Er" | "Ev" => style::MONO,
        "No" | "An" | "Tn" => 0,
        _ => return None,
    })
}

/// 系统的名字；后面可以跟版本。
fn system(name: &str) -> Option<&'static str> {
    Some(match name {
        "Bx" => "BSD",
        "Bsx" => "BSD/OS",
        "Dx" => "DragonFly",
        "Fx" => "FreeBSD",
        "Nx" => "NetBSD",
        "Ox" => "OpenBSD",
        "Ux" => "UNIX",
        "At" => "AT&T UNIX",
        _ => return None,
    })
}

impl Man<'_, '_, '_> {
    /// mdoc 的宏；不是的返回 `false`。
    pub(super) fn mdoc(&mut self, name: &str, rest: &str) -> bool {
        if let Some(key) = name.strip_prefix('%').and_then(|n| n.chars().next()) {
            let own = rest.trim().to_owned();
            if let Some(all) = &mut self.docs.cited {
                all.push((key, own));
            }
            return true;
        }
        let call = CALLS.contains(&format!(" {name} "));
        if !call && !LINES.contains(&format!(" {name} ")) {
            return false;
        }
        let all = words(rest);
        if call {
            self.settle();
            self.docs.glue |= self.joined;
            let mut line = vec![Word {
                text: name.to_owned(),
                call: true,
            }];
            line.extend(all);
            self.run(&line);
            self.landed();
            return true;
        }
        let first = || all.first().map_or("", |w| w.text.as_str());
        match name {
            "Dd" => {
                let date = rest.trim();
                // `$Mdocdate: June 7 2024 $`。
                let date = date.trim_start_matches("$Mdocdate").trim_start_matches(':');
                self.docs.date = date.trim_matches(['$', ' ']).to_owned();
            }
            "Dt" => {
                let title = first().to_owned();
                let section = all.get(1).map_or("", |w| w.text.as_str()).to_owned();
                let date = self.docs.date.clone();
                self.title(&title, &section, book(&section), [&date, ""]);
                self.docs.section = section;
            }
            "Os" => {
                let own = self.bare(rest);
                self.foot.push(own);
            }
            "Sh" | "Ss" => {
                self.all_closed();
                self.raw = 0;
                self.wait = vec![Wait::Head(if name == "Sh" { 2 } else { 3 })];
                self.run(&all);
                self.landed();
            }
            "Pp" | "Lp" => {
                if self.raw > 0 {
                    self.words("");
                } else {
                    self.finish();
                }
            }
            "Nd" => {
                self.settle();
                self.said("\u{2013} ", 0);
                self.docs.glue = true;
                self.run(&all);
                self.landed();
            }
            "D1" | "Dl" => {
                self.finish();
                self.open(Kind::Set, SET, "</div>\n");
                let old = self.pen;
                if name == "Dl" {
                    self.pen.font = style::MONO;
                }
                self.run(&all);
                self.landed();
                self.pen = old;
                self.close();
            }
            "Bl" => self.begin(&all),
            "It" => self.entry(rest, &all),
            "El" => {
                self.finish();
                self.wait.clear();
                if let Some(l) = self.docs.lists.pop() {
                    self.close_to(l.at);
                    self.margins.pop();
                }
            }
            "Bd" => {
                let raw = matches!(first(), "-literal" | "-unfilled");
                let deep = all.iter().any(|w| w.text == "-offset");
                self.finish();
                self.docs.shows.push((raw, self.stack.len()));
                if deep {
                    self.open(Kind::Set, SET, "</div>\n");
                } else {
                    self.open(Kind::Plain, "", "");
                }
                self.raw += usize::from(raw);
            }
            "Ed" => {
                self.finish();
                if let Some((raw, at)) = self.docs.shows.pop() {
                    self.close_to(at);
                    self.raw = self.raw.saturating_sub(usize::from(raw));
                }
            }
            "Rs" => self.docs.cited = Some(Vec::new()),
            "Re" => {
                if let Some(all) = self.docs.cited.take() {
                    self.settle();
                    self.cite(&all);
                    self.settle();
                }
            }
            "Ex" | "Rv" if first() == "-std" => {
                let mut names: Vec<String> = all[1..].iter().map(|w| w.text.clone()).collect();
                if names.is_empty() {
                    names.push(self.docs.name.clone());
                }
                self.settle();
                self.said("The ", 0);
                for (i, n) in names.iter().enumerate() {
                    if i > 0 {
                        self.said(if i + 1 < names.len() { ", " } else { " and " }, 0);
                    }
                    self.said(n, style::BOLD);
                    if name == "Rv" {
                        self.said("()", 0);
                    }
                }
                let many = names.len() > 1;
                let what = match (name, many) {
                    ("Ex", false) => " utility exits 0 on success, and >0 if an error occurs.",
                    ("Ex", true) => " utilities exit 0 on success, and >0 if an error occurs.",
                    (_, false) => {
                        " function returns the value 0 if successful; otherwise the value"
                    }
                    _ => " functions return the value 0 if successful; otherwise the value",
                };
                self.said(what, 0);
                if name == "Rv" {
                    self.said(
                        " \\-1 is returned and the global variable \\fIerrno\\fP is set to indicate \
                         the error.",
                        0,
                    );
                }
                self.settle();
            }
            "Sm" => {
                self.docs.close = match first() {
                    "off" => true,
                    "on" => false,
                    _ => !self.docs.close,
                };
                self.docs.glue = self.docs.close && self.docs.glue;
            }
            "Bt" => self.words("is currently in beta test."),
            "Ud" => self.words("currently under development."),
            "Fd" => {
                self.cut();
                self.said(rest, style::BOLD);
                self.settle();
                self.cut();
            }
            "Hf" => {
                let own = self.bare(rest);
                match self.roff.file(&own) {
                    Some(t) => {
                        self.finish();
                        let mut out = String::new();
                        self.d.w.code("c", &t, &mut out);
                        self.body().push_str(&out);
                    }
                    None => self.words(rest),
                }
            }
            _ => {}
        }
        true
    }

    /// 一行写完：放进这一段，后面照常空格。
    fn landed(&mut self) {
        let glue = self.docs.glue || self.docs.close;
        self.settle();
        self.joined = glue && !self.text.is_empty();
        self.docs.glue = false;
    }

    /// 放一个词：标点不空格，括号后面不空格。
    fn word(&mut self, s: &str, font: u8) {
        let mark = ends(s) || starts(s) || s == "|";
        let blank = self.line.is_empty() || self.docs.glue || self.docs.close || ends(s);
        if self.line.is_empty() && ends(s) {
            self.joined = true;
        } else if self.line.is_empty() && self.docs.glue {
            self.joined = !self.text.is_empty();
        }
        if !blank {
            self.said(" ", 0);
        }
        self.docs.glue = starts(s);
        let old = self.pen.font;
        self.said(s, if mark { 0 } else { font | old });
    }

    fn run(&mut self, all: &[Word]) {
        let mut i = 0;
        while i < all.len() {
            let w = &all[i];
            i += 1;
            if w.call {
                i = self.one(&w.text, all, i);
            } else {
                self.word(&w.text, 0);
            }
        }
    }

    /// 从 `i` 起，到下一个宏之前的词。
    fn until_call(all: &[Word], i: usize) -> usize {
        all[i..]
            .iter()
            .position(|w| w.call)
            .map_or(all.len(), |n| i + n)
    }

    /// 一个宏和它的词；返回后面从哪个词接着写。
    fn one(&mut self, name: &str, all: &[Word], i: usize) -> usize {
        let end = Self::until_call(all, i);
        let own = &all[i..end];
        // 开头不是标点的几个词，后面的标点另算。
        let real = own.iter().take_while(|w| !ends(&w.text)).count();
        if let Some((a, b)) = pair(name) {
            let whole = matches!(
                name,
                "Op" | "Bq" | "Dq" | "Sq" | "Ql" | "Qq" | "Pq" | "Brq" | "Aq"
            );
            if whole {
                let mut stop = all.len();
                while stop > i && ends(&all[stop - 1].text) && !all[stop - 1].call {
                    stop -= 1;
                }
                self.word(a, 0);
                self.docs.glue = true;
                if name == "Ql" {
                    let old = std::mem::replace(&mut self.pen.font, style::MONO);
                    self.run(&all[i..stop]);
                    self.pen.font = old;
                } else {
                    self.run(&all[i..stop]);
                }
                self.docs.glue = true;
                self.word(b, 0);
                self.docs.glue = false;
                return stop;
            }
            if name.ends_with('o') {
                self.word(a, 0);
                self.docs.glue = true;
            } else {
                self.docs.glue = true;
                self.word(b, 0);
                self.docs.glue = false;
            }
            return i;
        }
        if let Some(s) = system(name) {
            let version = own[..real].iter().map(|w| w.text.as_str()).next();
            let shown = match (name, version) {
                (_, None) => s.to_owned(),
                ("Bx", Some(v)) => format!("{v}{s}"),
                ("At", Some(v)) => match v.strip_prefix('v') {
                    Some(n) => format!("Version {n} {s}"),
                    None => format!("AT&T System {v} UNIX").replace("V.", "V Release "),
                },
                (_, Some(v)) => format!("{s} {v}"),
            };
            self.word(&shown, 0);
            return i + usize::from(version.is_some());
        }
        let lone = own.is_empty() || real == 0;
        match name {
            "Nm" => {
                let own = own[..real].first().map(|w| w.text.clone());
                let shown = match own {
                    Some(n) => {
                        if self.docs.name.is_empty() {
                            self.docs.name.clone_from(&n);
                        }
                        n
                    }
                    None => self.docs.name.clone(),
                };
                if self.docs.part == Part::Use && self.line.is_empty() && self.docs.lists.is_empty()
                {
                    self.cut();
                }
                if !shown.is_empty() {
                    self.word(&shown, style::BOLD);
                }
                i + usize::from(real > 0)
            }
            "Fl" => {
                if lone {
                    self.word("\\-", style::BOLD);
                    self.docs.glue = end < all.len();
                    return i;
                }
                for w in &own[..real] {
                    if starts(&w.text) || w.text == "|" {
                        self.word(&w.text, 0);
                    } else {
                        self.word(&format!("\\-{}", w.text), style::BOLD);
                    }
                }
                i + real
            }
            "Ar" if lone => {
                self.word("file", style::LEAN);
                self.word("...", 0);
                i
            }
            "Pa" if lone => {
                self.word("\\(ti", style::LEAN);
                i
            }
            "An" if own.first().is_some_and(|w| w.text.starts_with('-')) => end,
            "Ns" => {
                self.docs.glue = true;
                i
            }
            "Ap" => {
                self.docs.glue = true;
                self.word("\\(aq", 0);
                self.docs.glue = true;
                i
            }
            "Pf" => {
                let Some(w) = all.get(i) else { return i };
                self.word(&w.text, 0);
                self.docs.glue = true;
                i + 1
            }
            "Xr" => {
                let mut c = own[..real].iter();
                let (Some(n), s) = (c.next(), c.next()) else {
                    return i;
                };
                let s = s.map_or(String::new(), |s| format!("({})", s.text));
                self.word(&format!("{}{s}", n.text), 0);
                i + real.min(2)
            }
            "Sx" => {
                let text: Vec<&str> = own[..real].iter().map(|w| w.text.as_str()).collect();
                let text = text.join(" ");
                let to = self.bare(&text);
                let link = self.led(&format!("#{}", to.replace(' ', "-")));
                self.linked_word(&text, link);
                i + real
            }
            "Lk" => {
                let Some(url) = own.first() else { return i };
                let link = self.led(&url.text);
                let words: Vec<&str> = own[1..real.max(1)]
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect();
                if words.is_empty() {
                    self.linked_word(&url.text, link);
                } else {
                    self.linked_word(&words.join(" "), link);
                }
                i + real.max(1)
            }
            "Mt" => {
                for w in &own[..real] {
                    let link = self.led(&format!("mailto:{}", w.text));
                    self.linked_word(&w.text, link);
                }
                i + real
            }
            "Fn" => {
                let Some(n) = own.first() else { return i };
                self.declared();
                // `int foo` 这样把类型写在一起的。
                match n.text.rsplit_once(' ') {
                    Some((kind, n)) => {
                        self.word(kind, style::LEAN);
                        self.word(n, style::BOLD);
                    }
                    None => self.word(&n.text, style::BOLD),
                }
                self.said("(", 0);
                for (k, w) in own[1..real.max(1)].iter().enumerate() {
                    self.said(if k > 0 { ", " } else { "" }, 0);
                    self.said(&w.text, style::LEAN);
                }
                self.said(
                    if self.docs.part == Part::Use {
                        ");"
                    } else {
                        ")"
                    },
                    0,
                );
                i + real.max(1)
            }
            "Fo" => {
                self.declared();
                if let Some(n) = own.first() {
                    self.word(&n.text, style::BOLD);
                }
                self.said("(", 0);
                self.docs.glue = true;
                self.docs.function = true;
                self.docs.listed = 0;
                end
            }
            "Fc" => {
                self.docs.function = false;
                self.docs.glue = true;
                self.word(
                    if self.docs.part == Part::Use {
                        ");"
                    } else {
                        ")"
                    },
                    0,
                );
                i
            }
            "Fa" if self.docs.function => {
                for w in &own[..real] {
                    if self.docs.listed > 0 {
                        self.docs.glue = true;
                        self.word(",", 0);
                    }
                    self.word(&w.text, style::LEAN);
                    self.docs.listed += 1;
                }
                i + real
            }
            "In" => {
                let file = own.first().map_or("", |w| w.text.as_str());
                let made = if self.docs.part == Part::Use && self.line.is_empty() {
                    self.cut();
                    format!("#include <{file}>")
                } else {
                    format!("<{file}>")
                };
                self.word(&made, style::BOLD);
                i + usize::from(!own.is_empty())
            }
            "Lb" => {
                let lib = own.first().map_or("", |w| w.text.as_str());
                let short = lib.strip_prefix("lib").unwrap_or(lib);
                let what = match lib {
                    "libc" => "Standard C Library ",
                    "libm" => "Math Library ",
                    "libpthread" => "POSIX Threads Library ",
                    _ => "library ",
                };
                self.word(&format!("{what}({lib}, \\-l{short})"), 0);
                i + usize::from(!own.is_empty())
            }
            "St" => {
                let s = own.first().map_or("", |w| w.text.as_str());
                self.word(&standard(s), 0);
                i + usize::from(!own.is_empty())
            }
            "Ta" => {
                self.said("\\t", 0);
                self.docs.glue = true;
                i
            }
            "Ft" | "Vt" | "Cd" if self.docs.part == Part::Use && self.line.is_empty() => {
                if !self.docs.function {
                    self.cut();
                }
                self.styled(own, font(name).unwrap_or(0));
                end
            }
            _ => match font(name) {
                Some(f) => {
                    self.styled(own, f);
                    end
                }
                None => i,
            },
        }
    }

    fn styled(&mut self, own: &[Word], font: u8) {
        for w in own {
            self.word(&w.text, font);
        }
    }

    /// 用法里的函数各占一行。
    fn declared(&mut self) {
        if self.docs.part == Part::Use && self.line.is_empty() {
            self.cut();
        }
    }

    fn linked_word(&mut self, s: &str, link: u16) {
        self.word(s, 0);
        let mut ink: Vec<Ink> = Vec::new();
        self.roff.ink(s, &mut roff::Pen::default(), &mut ink);
        let from = self.line.len().saturating_sub(ink.len());
        for i in &mut self.line[from..] {
            i.link = link;
        }
    }

    fn begin(&mut self, all: &[Word]) {
        let has = |k: &str| all.iter().any(|w| w.text == k);
        self.finish();
        let base = self.base();
        // 上一层列表的一项里面，或者一段后面。
        let at = self.stack.len().max(base);
        let (mark, open, close) = if has("-bullet") || has("-dash") || has("-hyphen") {
            (Mark::Dot, "<ul>", "</ul>\n")
        } else if has("-enum") {
            (Mark::Number, "<ol>", "</ol>\n")
        } else if has("-column") {
            (Mark::Table, "<table>", "</table>\n")
        } else if has("-item") {
            (Mark::None, "", "")
        } else {
            (Mark::Word, "<dl>", "</dl>\n")
        };
        self.docs.lists.push(List { mark, at });
        if mark == Mark::Word {
            // 开头由第一项写。
            self.margins.push(super::Margin {
                base: at,
                moved: false,
            });
        } else {
            self.open(Kind::List(mark), open, close);
            self.margins.push(super::Margin {
                base: at,
                moved: false,
            });
        }
    }

    fn entry(&mut self, rest: &str, all: &[Word]) {
        let Some(l) = self.docs.lists.last().copied() else {
            self.finish();
            self.run(all);
            self.landed();
            return;
        };
        self.finish();
        self.wait.clear();
        // 里面忘了关的，一并关上。
        self.docs.shows.retain(|s| s.1 <= l.at);
        match l.mark {
            Mark::Word => {
                self.wait = vec![Wait::Tag];
                self.run(all);
                // `.Xo` 接到后面几行，到 `.Xc` 为止。
                if all.iter().any(|w| w.call && w.text == "Xo") {
                    self.longer();
                }
                if self.line.is_empty() {
                    self.wait.clear();
                    self.tag(&[]);
                }
                self.landed();
            }
            Mark::Table => {
                self.close_to(l.at + 1);
                self.open(Kind::Row, "<tr>", "</tr>\n");
                // 有的用制表符隔开。
                for (i, cell) in rest.split('\t').enumerate() {
                    if i > 0 {
                        self.said("\\t", 0);
                        self.docs.glue = true;
                    }
                    self.run(&words(cell));
                }
                self.landed();
            }
            Mark::None => {
                self.close_to(l.at + 1);
                self.open(Kind::Plain, "", "");
                self.run(all);
                self.landed();
            }
            _ => {
                self.close_to(l.at + 1);
                self.open(Kind::Item, "<li>", "</li>\n");
                self.run(all);
                self.landed();
            }
        }
    }

    /// 一项的名字写了几行。
    fn longer(&mut self) {
        let deep = self.roff.deep();
        for _ in 0..40 {
            let Some(l) = self.roff.next(deep - 1) else {
                return;
            };
            match l {
                roff::Line::Text(s) => {
                    for w in s.split_whitespace() {
                        self.word(w, 0);
                    }
                }
                roff::Line::Call(name, _) if name == "Xc" => return,
                roff::Line::Call(name, rest) => {
                    let mut all = words(&rest);
                    let call = CALLS.contains(&format!(" {name} "));
                    let text = name;
                    all.insert(0, Word { text, call });
                    let last = all.iter().any(|w| w.call && w.text == "Xc");
                    self.run(&all);
                    if last {
                        return;
                    }
                }
            }
        }
    }

    /// 一条参考文献：作者、题目、出处，各隔一个逗号。
    fn cite(&mut self, all: &[(char, String)]) {
        let of = |k: char| all.iter().filter(move |a| a.0 == k).map(|a| a.1.clone());
        let mut first = true;
        for k in "ATBIJRNVUPQCDO".chars() {
            for (i, s) in of(k).enumerate() {
                if !first {
                    let and = k == 'A' && i > 0 && i + 1 == of(k).count();
                    self.said(if and { " and " } else { ", " }, 0);
                }
                first = false;
                match k {
                    'T' => self.said(&format!("\u{201c}{s}\u{201d}"), 0),
                    'B' | 'J' | 'I' => self.said(&s, style::LEAN),
                    _ => self.said(&s, 0),
                }
            }
        }
        if !first && !plain(&self.line).ends_with('.') {
            self.said(".", 0);
        }
    }
}

fn book(section: &str) -> &'static str {
    match section.chars().next() {
        Some('1') => "General Commands Manual",
        Some('2') => "System Calls Manual",
        Some('3') => "Library Functions Manual",
        Some('4') => "Device Drivers Manual",
        Some('5') => "File Formats Manual",
        Some('6') => "Games Manual",
        Some('7') => "Miscellaneous Information Manual",
        Some('8') => "System Manager's Manual",
        Some('9') => "Kernel Developer's Manual",
        _ => "",
    }
}

/// `.St -p1003.1-2008`。
fn standard(s: &str) -> String {
    let own = s.trim_start_matches('-');
    let posix = |n: &str| format!("IEEE Std {n} (\u{201c}POSIX.1\u{201d})");
    match own {
        "ansiC" | "ansiC-89" => "ANSI X3.159-1989 (\u{201c}ANSI C89\u{201d})".to_owned(),
        "isoC" | "isoC-90" => "ISO/IEC 9899:1990 (\u{201c}ISO C90\u{201d})".to_owned(),
        "isoC-99" => "ISO/IEC 9899:1999 (\u{201c}ISO C99\u{201d})".to_owned(),
        "isoC-2011" => "ISO/IEC 9899:2011 (\u{201c}ISO C11\u{201d})".to_owned(),
        "susv2" => "Version 2 of the Single UNIX Specification (\u{201c}SUSv2\u{201d})".to_owned(),
        "susv3" => "Version 3 of the Single UNIX Specification (\u{201c}SUSv3\u{201d})".to_owned(),
        "susv4" => "Version 4 of the Single UNIX Specification (\u{201c}SUSv4\u{201d})".to_owned(),
        _ => match own.strip_prefix('p').filter(|n| n.starts_with("1003")) {
            Some(n) if n.starts_with("1003.2") => {
                format!("IEEE Std {n} (\u{201c}POSIX.2\u{201d})")
            }
            Some(n) => posix(n),
            None => own.to_owned(),
        },
    }
}
