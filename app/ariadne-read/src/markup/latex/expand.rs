//! 先把文档自己定义的命令全部展开，把引进来的文件接上，去掉注释，后面只剩通用的命令要认。

use std::collections::HashMap;

use super::units;

/// 展开以后最多多长；命令套命令能越滚越大。
const MOST: usize = 8 << 20;
const DEEPEST: usize = 60;

/// 里面的字照原样，不展开、不去注释。
pub(super) const RAW: &[&str] = &[
    "verbatim",
    "verbatim*",
    "Verbatim",
    "Verbatim*",
    "BVerbatim",
    "LVerbatim",
    "lstlisting",
    "minted",
    "comment",
    "filecontents",
    "filecontents*",
];

/// 文档里起了别的名字的几个栏目。
const TITLES: &[&str] = &[
    "abstractname",
    "figurename",
    "tablename",
    "refname",
    "bibname",
    "proofname",
    "algorithmcfname",
];

/// 排版自己要认的，文档重新定义了也照原来的意思。
const OURS: &str = " maketitle section subsection subsubsection chapter part paragraph item caption \
    label ref eqref cite footnote includegraphics input include title author date today emph textbf \
    textit texttt underline url href centering par thesection thesubsection thefigure thetable \
    theequation thechapter figure table labelitemi labelenumi arraystretch baselinestretch \
    and thanks bibliography tableofcontents appendix hline multicolumn sectionmark chaptermark ";

#[derive(Clone)]
enum Arg {
    Must,
    Star,
    /// 省略时的写法；没有给的是空的。
    Maybe(String),
}

#[derive(Clone)]
enum Macro {
    Text {
        args: Vec<Arg>,
        body: String,
    },
    /// `\let` 记下的原来那个命令，不再展开。
    Same(String),
}

struct Env {
    args: Vec<Arg>,
    open: String,
    close: String,
}

pub(super) struct Flat {
    pub text: String,
    pub titles: HashMap<String, String>,
    /// 引进来的文件，几个没有找到。
    pub lost: usize,
}

/// `near` 读旁边的一份文字，`there` 是有没有这份文件。
pub(super) fn flat(
    text: &str,
    near: &dyn Fn(&str) -> Option<String>,
    there: &dyn Fn(&str) -> bool,
) -> Flat {
    let mut e = Expand {
        near,
        there,
        macros: HashMap::new(),
        envs: HashMap::new(),
        flags: HashMap::new(),
        out: String::with_capacity(text.len()),
        lost: 0,
        read: Vec::new(),
    };
    e.walk(text, 0);
    let mut titles = HashMap::new();
    for t in TITLES {
        if let Some(Macro::Text { args, body }) = e.macros.get(*t)
            && args.is_empty()
        {
            titles.insert((*t).to_owned(), body.clone());
        }
    }
    Flat {
        text: e.out,
        titles,
        lost: e.lost,
    }
}

struct Expand<'a> {
    near: &'a dyn Fn(&str) -> Option<String>,
    there: &'a dyn Fn(&str) -> bool,
    macros: HashMap<String, Macro>,
    envs: HashMap<String, Env>,
    flags: HashMap<String, bool>,
    out: String,
    lost: usize,
    /// 正在读的文件，自己引自己的不再读。
    read: Vec<String>,
}

/// 从 `s` 的开头起，跳过空白和至多一个换行。
pub(super) fn skip(s: &str) -> usize {
    let mut lines = 0;
    for (i, c) in s.char_indices() {
        match c {
            '\n' if lines == 1 => return i,
            '\n' => lines += 1,
            c if c.is_whitespace() => {}
            _ => return i,
        }
    }
    s.len()
}

/// `s` 从 `{` 起：里面的字，和整个有多长。
pub(super) fn braces(s: &str) -> Option<(&str, usize)> {
    if !s.starts_with('{') {
        return None;
    }
    let b = s.as_bytes();
    let (mut deep, mut i) = (0usize, 0);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'{' => deep += 1,
            b'}' => {
                deep -= 1;
                if deep == 0 {
                    return Some((&s[1..i], i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// `s` 从 `[` 起，同上；里面的 `{}` 成对，`[]` 也可以套着。
pub(super) fn brackets(s: &str) -> Option<(&str, usize)> {
    if !s.starts_with('[') {
        return None;
    }
    let b = s.as_bytes();
    let (mut deep, mut square, mut i) = (0i32, 0i32, 0);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'{' => deep += 1,
            b'}' if deep == 0 => return None,
            b'}' => deep -= 1,
            b'[' if deep == 0 => square += 1,
            b']' if deep == 0 => {
                square -= 1;
                if square == 0 {
                    return Some((&s[1..i], i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// `s` 从 `\` 起的命令：名字（一串字母，或者一个别的字符），和连 `\` 有多长。
pub(super) fn word(s: &str) -> (&str, usize) {
    let rest = &s[1..];
    let n = rest
        .bytes()
        .take_while(|c| c.is_ascii_alphabetic() || *c == b'@')
        .count();
    let n = match n {
        0 => rest.chars().next().map_or(0, char::len_utf8),
        n => n,
    };
    (&rest[..n], n + 1)
}

/// 一个必需的参数：`{…}`、一个命令或者一个字。
pub(super) fn must(s: &str) -> Option<(&str, usize)> {
    let at = skip(s);
    let rest = &s[at..];
    let (inner, n) = match rest.chars().next()? {
        '{' => braces(rest)?,
        '}' => return None,
        '\\' => {
            let (_, n) = word(rest);
            (&rest[..n], n)
        }
        c => (&rest[..c.len_utf8()], c.len_utf8()),
    };
    Some((inner, at + n))
}

pub(super) fn maybe(s: &str) -> Option<(&str, usize)> {
    let at = skip(s);
    let (inner, n) = brackets(&s[at..])?;
    Some((inner, at + n))
}

/// 结尾是不是一个命令的名字：后面直接跟字母会连成另一个命令。
fn ends_in_word(s: &str) -> bool {
    let bare = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let n = bare.len() - bare.trim_end_matches('\\').len();
    bare.len() < s.len() && n % 2 == 1
}

/// `\verb|…|` 这一类从名字后面起有多长。
pub(super) fn verb(s: &str) -> Option<(&str, usize)> {
    let star = usize::from(s.starts_with('*'));
    let rest = &s[star..];
    if let Some((inner, n)) = braces(rest) {
        return Some((inner, star + n));
    }
    let q = rest.chars().next().filter(|c| !c.is_whitespace())?;
    let from = q.len_utf8();
    let end = rest[from..].find([q, '\n'])?;
    rest[from + end..]
        .starts_with(q)
        .then(|| (&rest[from..from + end], star + from + end + q.len_utf8()))
}

/// TeX 自己的判断。
fn decides(name: &str) -> bool {
    matches!(
        name,
        "iftrue"
            | "iffalse"
            | "ifx"
            | "ifnum"
            | "ifdim"
            | "ifcase"
            | "ifodd"
            | "ifmmode"
            | "ifpdf"
            | "ifPDFTeX"
            | "ifXeTeX"
            | "ifLuaTeX"
            | "ifxetex"
            | "ifluatex"
            | "ifdefined"
            | "ifcsname"
            | "if"
            | "ifcat"
            | "ifvoid"
            | "ifhmode"
            | "ifvmode"
            | "ifinner"
            | "ifeof"
    )
}

impl Expand<'_> {
    fn push(&mut self, s: &str) {
        if s.starts_with(|c: char| c.is_ascii_alphabetic()) && ends_in_word(&self.out) {
            self.out.push(' ');
        }
        self.out.push_str(s);
    }

    fn walk(&mut self, s: &str, deep: usize) {
        let mut i = 0;
        while let Some(j) = memchr::memchr2(b'\\', b'%', &s.as_bytes()[i..]) {
            self.push(&s[i..i + j]);
            i += j;
            if s[i..].starts_with('%') {
                i = self.comment(s, i);
                continue;
            }
            let (name, n) = word(&s[i..]);
            if self.out.len() > MOST {
                return;
            }
            if name == "endinput" && deep > 0 {
                return;
            }
            let after = i + n;
            i = match self.command(name, &s[after..], deep) {
                Some(used) => after + used,
                None => {
                    self.push(&s[i..after]);
                    after
                }
            };
        }
        self.push(&s[i..]);
    }

    /// 注释到行尾，连同下一行开头的空白。
    fn comment(&mut self, s: &str, i: usize) -> usize {
        let Some(end) = memchr::memchr(b'\n', &s.as_bytes()[i..]) else {
            return s.len();
        };
        let mut i = i + end + 1;
        i += s[i..].len() - s[i..].trim_start_matches([' ', '\t']).len();
        if s[i..].starts_with(['\n', '\r']) {
            self.out.push('\n');
        }
        i
    }

    /// 名字后面用掉了几个字；不归这里管的返回 `None`。
    fn command(&mut self, name: &str, s: &str, deep: usize) -> Option<usize> {
        match name {
            "begin" => {
                let (env, n) = must(s)?;
                if RAW.contains(&env) {
                    let close = format!("\\end{{{env}}}");
                    let end = memchr::memmem::find(&s.as_bytes()[n..], close.as_bytes())?;
                    let to = n + end + close.len();
                    self.push("\\begin");
                    self.out.push_str(&s[..to]);
                    return Some(to);
                }
                let (args, open) = {
                    let e = self.envs.get(env)?;
                    (e.args.clone(), e.open.clone())
                };
                if deep >= DEEPEST {
                    return None;
                }
                let (body, used) = fill(&args, &open, &s[n..])?;
                self.walk(&body, deep + 1);
                Some(n + used)
            }
            "end" => {
                let (env, n) = must(s)?;
                let close = self.envs.get(env)?.close.clone();
                if deep >= DEEPEST {
                    return None;
                }
                self.walk(&close, deep + 1);
                Some(n)
            }
            "verb" | "lstinline" | "mintinline" | "url" | "path" | "nolinkurl" | "href" => {
                let mut at = 0;
                if name == "lstinline" {
                    at = brackets(s).map_or(0, |b| b.1);
                }
                if name == "mintinline" {
                    at += brackets(s).map_or(0, |b| b.1);
                    at += must(&s[at..])?.1;
                }
                if matches!(name, "url" | "nolinkurl" | "path" | "href") {
                    at = skip(s);
                }
                let (_, n) = verb(&s[at..])?;
                self.push("\\");
                self.out.push_str(name);
                self.out.push_str(&s[..at + n]);
                Some(at + n)
            }
            "newcommand"
            | "renewcommand"
            | "providecommand"
            | "DeclareRobustCommand"
            | "newcommandx"
            | "newrobustcmd" => self.newcommand(name, s),
            "def" | "gdef" | "edef" | "xdef" => self.def(s),
            "long" | "global" | "makeatletter" | "makeatother" | "protected" => Some(0),
            "let" => {
                let at = skip(s);
                let rest = s[at..].strip_prefix('\\').map(|_| &s[at..])?;
                let (new, n) = word(rest);
                let mut to = at + n;
                to += skip(&s[to..]);
                if s[to..].starts_with('=') {
                    to += 1;
                    to += skip(&s[to..]);
                }
                if s[to..].starts_with('\\') {
                    let (old, n) = word(&s[to..]);
                    let own = self.macros.get(old).cloned();
                    let same = own.unwrap_or_else(|| Macro::Same(old.to_owned()));
                    self.put(new, same);
                    return Some(to + n);
                }
                let c = s[to..].chars().next()?;
                self.put(
                    new,
                    Macro::Text {
                        args: Vec::new(),
                        body: c.to_string(),
                    },
                );
                Some(to + c.len_utf8())
            }
            "newenvironment" | "renewenvironment" => {
                let mut at = usize::from(s.starts_with('*'));
                let (env, n) = must(&s[at..])?;
                at += n;
                let (args, n) = counted(&s[at..]);
                at += n;
                let (open, n) = must(&s[at..])?;
                at += n;
                let (close, n) = must(&s[at..])?;
                if !super::known_env(env) {
                    let e = Env {
                        args,
                        open: open.to_owned(),
                        close: close.to_owned(),
                    };
                    self.envs.insert(env.to_owned(), e);
                }
                Some(at + n)
            }
            "NewDocumentCommand"
            | "RenewDocumentCommand"
            | "ProvideDocumentCommand"
            | "DeclareDocumentCommand" => {
                let (own, a) = must(s)?;
                let (spec, b) = must(&s[a..])?;
                let (body, c) = must(&s[a + b..])?;
                if let Some(args) = spelled(spec) {
                    self.define(own, args, body);
                }
                Some(a + b + c)
            }
            "DeclareMathOperator" => {
                let star = s.starts_with('*');
                let mut at = usize::from(star);
                let (own, n) = must(&s[at..])?;
                at += n;
                let (body, n) = must(&s[at..])?;
                let star = if star { "*" } else { "" };
                let body = format!("\\operatorname{star}{{{body}}}");
                self.define(own, Vec::new(), &body);
                Some(at + n)
            }
            "DeclarePairedDelimiter" => {
                let (own, a) = must(s)?;
                let (l, b) = must(&s[a..])?;
                let (r, c) = must(&s[a + b..])?;
                let body = format!("\\left{l} #3\\right{r}");
                let args = vec![Arg::Star, Arg::Maybe(String::new()), Arg::Must];
                self.define(own, args, &body);
                Some(a + b + c)
            }
            "newif" => {
                let at = skip(s);
                let (own, n) = s[at..].starts_with('\\').then(|| word(&s[at..]))?;
                let own = own.strip_prefix("if")?;
                self.flags.insert(own.to_owned(), false);
                Some(at + n)
            }
            "ifthenelse" => {
                let (_, a) = must(s)?;
                let (_, b) = must(&s[a..])?;
                let (other, c) = must(&s[a + b..])?;
                self.walk(other, deep + 1);
                Some(a + b + c)
            }
            _ if decides(name) || self.flag(name).is_some() => {
                let yes = match name {
                    "iftrue" => true,
                    _ => self.flag(name).unwrap_or(false),
                };
                let (a, b, n) = self.branches(s)?;
                let own = if yes { a } else { b };
                if deep < DEEPEST {
                    self.walk(own, deep + 1);
                }
                Some(n)
            }
            "fi" | "else" => Some(0),
            "input" | "include" | "subfile" | "subfileinclude" => {
                let (file, n) =
                    must(s)
                        .filter(|_| s[skip(s)..].starts_with('{'))
                        .or_else(|| {
                            let at = skip(s);
                            let end = s[at..]
                                .find(|c: char| c.is_whitespace() || "\\{}%".contains(c))
                                .unwrap_or(s.len() - at);
                            (end > 0).then(|| (&s[at..at + end], at + end))
                        })?;
                self.piece(file, name != "input", deep);
                Some(n)
            }
            "import" | "subimport" => {
                let mut at = usize::from(s.starts_with('*'));
                let (dir, n) = must(&s[at..])?;
                at += n;
                let (file, n) = must(&s[at..])?;
                self.piece(
                    &format!("{}/{file}", dir.trim_end_matches('/')),
                    false,
                    deep,
                );
                Some(at + n)
            }
            "usepackage" | "RequirePackage" | "documentclass" | "LoadClass" => {
                let mut at = maybe(s).map_or(0, |o| o.1);
                let (names, n) = must(&s[at..])?;
                at += n;
                let ext = if name.contains("ackage") {
                    "sty"
                } else {
                    "cls"
                };
                self.push("\\");
                self.out.push_str(name);
                self.out.push_str(&s[..at]);
                // 文档旁边自己写的宏包：只取里面的定义。
                for own in names.split(',') {
                    let file = format!("{}.{ext}", own.trim());
                    if deep < 8 && (self.there)(&file) && !self.read.contains(&file) {
                        self.read.push(file.clone());
                        if let Some(text) = (self.near)(&file) {
                            let kept = std::mem::take(&mut self.out);
                            self.walk(&text, deep + 1);
                            self.out = kept;
                        }
                    }
                }
                Some(at)
            }
            "SI" | "si" | "qty" | "unit" | "num" | "ang" | "SIrange" | "qtyrange" | "numrange"
            | "numlist" | "SIlist"
                if !self.macros.contains_key(name) =>
            {
                let mut at = maybe(s).map_or(0, |o| o.1);
                let n = match name {
                    "SI" | "qty" | "numrange" | "SIlist" => 2,
                    "SIrange" | "qtyrange" => 3,
                    _ => 1,
                };
                let mut all = Vec::new();
                for _ in 0..n {
                    let (a, used) = must(&s[at..])?;
                    all.push(a);
                    at += used;
                }
                let made = units::written(name, &all)?;
                self.push(&format!("\\mbox{{{made}}}"));
                Some(at)
            }
            _ => {
                for (end, on) in [("true", true), ("false", false)] {
                    if let Some(f) = name.strip_suffix(end)
                        && let Some(v) = self.flags.get_mut(f)
                    {
                        *v = on;
                        return Some(skip(s));
                    }
                }
                self.expand(name, s, deep)
            }
        }
    }

    fn expand(&mut self, name: &str, s: &str, deep: usize) -> Option<usize> {
        let (args, body) = match self.macros.get(name)? {
            Macro::Text { args, body } => (args.clone(), body.clone()),
            Macro::Same(old) => {
                let old = old.clone();
                self.push(&format!("\\{old}"));
                return Some(0);
            }
        };
        if deep >= DEEPEST {
            return None;
        }
        // 名字后面的空白不算；`\xspace` 又补上。
        let gap = match name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            true => skip(s),
            false => 0,
        };
        let spaced = gap > 0 && body.contains("\\xspace");
        let (made, used) = fill(&args, &body, s)?;
        self.walk(&made.replace("\\xspace", ""), deep + 1);
        if args.is_empty() {
            if spaced {
                self.out.push(' ');
            }
            // 空一行是分段，不能吃掉。
            return Some(gap);
        }
        Some(used)
    }

    fn flag(&self, name: &str) -> Option<bool> {
        self.flags.get(name.strip_prefix("if")?).copied()
    }

    /// 判断的两支，和到 `\fi` 为止有多长。
    fn branches<'t>(&self, s: &'t str) -> Option<(&'t str, &'t str, usize)> {
        let (mut deep, mut i, mut other) = (0, 0, None);
        while let Some(j) = memchr::memchr2(b'\\', b'%', &s.as_bytes()[i..]) {
            i += j;
            if s[i..].starts_with('%') {
                i += memchr::memchr(b'\n', &s.as_bytes()[i..])?;
                continue;
            }
            let (name, n) = word(&s[i..]);
            match name {
                "fi" if deep == 0 => {
                    let (a, b) = match other {
                        Some((a, b)) => (&s[..a], &s[b..i]),
                        None => (&s[..i], ""),
                    };
                    return Some((a, b, i + n));
                }
                "fi" => deep -= 1,
                "else" if deep == 0 && other.is_none() => other = Some((i, i + n)),
                _ if decides(name) || self.flag(name).is_some() => deep += 1,
                _ => {}
            }
            i += n;
        }
        None
    }

    fn put(&mut self, name: &str, m: Macro) {
        if !OURS.contains(&format!(" {name} ")) {
            self.macros.insert(name.to_owned(), m);
        }
    }

    fn define(&mut self, name: &str, args: Vec<Arg>, body: &str) {
        if let Some(name) = name.trim().strip_prefix('\\') {
            let body = body.to_owned();
            self.put(name, Macro::Text { args, body });
        }
    }

    fn newcommand(&mut self, how: &str, s: &str) -> Option<usize> {
        let mut at = usize::from(s.starts_with('*'));
        let (name, n) = must(&s[at..])?;
        at += n;
        let (args, n) = counted(&s[at..]);
        at += n;
        let (body, n) = must(&s[at..])?;
        let bare = name.trim().trim_start_matches('\\');
        if how != "providecommand" || !self.macros.contains_key(bare) {
            self.define(name, args, body);
        }
        Some(at + n)
    }

    fn def(&mut self, s: &str) -> Option<usize> {
        let at = skip(s);
        let (name, n) = s[at..].starts_with('\\').then(|| word(&s[at..]))?;
        let from = at + n;
        let open = from + s[from..].find('{')?;
        let (body, n) = braces(&s[open..])?;
        let params: String = s[from..open].split_whitespace().collect();
        let count = params.matches('#').count();
        let plain: String = (1..=count).map(|k| format!("#{k}")).collect();
        // 参数中间夹着别的记号的，照不出来。
        if params == plain && count < 10 {
            self.define(&format!("\\{name}"), vec![Arg::Must; count], body);
        }
        Some(open + n)
    }

    /// 接上一份引进来的文件。
    fn piece(&mut self, file: &str, apart: bool, deep: usize) {
        let file = file.trim().trim_matches('"').replace('\\', "/");
        let file = file.trim_start_matches("./").to_owned();
        if file.is_empty() || deep >= 12 || self.read.contains(&file) {
            return;
        }
        let named = file.rsplit('/').next().is_some_and(|l| l.contains('.'));
        let full = format!("{file}.tex");
        let names = match named {
            true => [&file, &full],
            false => [&full, &file],
        };
        // 宏包自带的文件不在文档旁边，不算缺。
        let found = names.into_iter().find(|n| (self.there)(n));
        let Some(text) = found.and_then(|n| (self.near)(n)) else {
            self.lost += 1;
            return;
        };
        let text = text.trim_start_matches('\u{feff}');
        // 单独也能排的一份：只要正文。
        let own = match text.split_once("\\begin{document}") {
            Some((_, b)) => b.split_once("\\end{document}").map_or(b, |b| b.0),
            None => text,
        };
        self.read.push(file);
        if apart {
            self.out.push_str("\n\n");
        }
        self.walk(own, deep + 1);
        if apart {
            self.out.push_str("\n\n");
        }
        self.read.pop();
    }
}

/// `[2][省略时]`。
fn counted(s: &str) -> (Vec<Arg>, usize) {
    let Some((n, mut at)) = maybe(s) else {
        return (Vec::new(), 0);
    };
    let mut args = vec![Arg::Must; n.trim().parse::<usize>().unwrap_or(0).min(9)];
    if let Some((usual, n)) = maybe(&s[at..]) {
        at += n;
        if let Some(first) = args.first_mut() {
            *first = Arg::Maybe(usual.to_owned());
        }
    }
    (args, at)
}

/// `m O{..} s` 这样写的参数；别的写法不认。
fn spelled(spec: &str) -> Option<Vec<Arg>> {
    let mut out = Vec::new();
    let mut s = spec.trim_start();
    while let Some(c) = s.chars().next() {
        s = &s[c.len_utf8()..];
        match c {
            'm' => out.push(Arg::Must),
            'o' => out.push(Arg::Maybe(String::new())),
            's' => out.push(Arg::Star),
            'O' => {
                let (usual, n) = must(s)?;
                out.push(Arg::Maybe(usual.to_owned()));
                s = &s[n..];
            }
            '+' => {}
            c if c.is_whitespace() => {}
            _ => return None,
        }
    }
    (out.len() < 10).then_some(out)
}

/// 用后面跟着的参数填好一个定义，和用掉了几个字。
fn fill(args: &[Arg], body: &str, s: &str) -> Option<(String, usize)> {
    let mut at = 0;
    let mut given = Vec::with_capacity(args.len());
    for a in args {
        given.push(match a {
            Arg::Must => {
                let (v, n) = must(&s[at..])?;
                at += n;
                v.to_owned()
            }
            Arg::Star => {
                let star = s[at..].starts_with('*');
                at += usize::from(star);
                String::new()
            }
            Arg::Maybe(usual) => match maybe(&s[at..]) {
                Some((v, n)) => {
                    at += n;
                    v.to_owned()
                }
                None => usual.clone(),
            },
        });
    }
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(i) = rest.find('#') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        match rest.bytes().next() {
            Some(d @ b'1'..=b'9') => {
                let v = given.get(usize::from(d - b'1')).map_or("", |v| v);
                if v.starts_with(|c: char| c.is_ascii_alphabetic()) && ends_in_word(&out) {
                    out.push(' ');
                }
                out.push_str(v);
                rest = &rest[1..];
            }
            Some(b'#') => {
                out.push('#');
                rest = &rest[1..];
            }
            _ => out.push('#'),
        }
    }
    out.push_str(rest);
    Some((out, at))
}
