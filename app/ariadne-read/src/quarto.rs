//! R Markdown 和 Quarto：Markdown 里多了代码块的选项、`:::` 围起来的框、从别的文件引入的内容，
//! 还有 Pandoc 的几种写法。
//!
//! 换成普通的 Markdown，再照 Markdown 排。代码不运行；结果本来就不在文件里，说明一声。

use std::fmt::Write as _;

/// 引入的文件里还能再引入，最多这么多层。
const DEEPEST: usize = 8;

pub fn is(ext: &str) -> bool {
    matches!(ext, "rmd" | "rmarkdown" | "qmd" | "jmd")
}

#[derive(Default)]
pub struct Plain {
    pub text: String,
    /// 有几块代码本来要运行。
    pub chunks: usize,
    /// 引入的文件，几个没有找到。
    pub lost: usize,
    /// 写在正文里的脚注，放到最后。
    notes: Vec<String>,
}

/// `near` 读文档旁边的一份文字。
pub fn plain(text: &str, near: &dyn Fn(&str) -> Option<String>) -> Plain {
    let mut out = Plain::default();
    let text = text.trim_start_matches('\u{feff}');
    let mut rest = text;
    // 开头的那一段说明照抄：里面的写法不是正文的。
    if let Some(n) = front(text) {
        out.text.push_str(&text[..n]);
        rest = &text[n..];
    }
    write(rest, near, &mut out, 0);
    for (i, note) in std::mem::take(&mut out.notes).iter().enumerate() {
        let _ = write!(out.text, "\n[^within-{}]: {note}\n", i + 1);
    }
    out
}

/// 开头 `---` 之间的说明有多长。
fn front(text: &str) -> Option<usize> {
    let mut at = 0;
    for (i, l) in text.split_inclusive('\n').enumerate() {
        let bare = l.trim_end();
        at += l.len();
        match i {
            0 if bare != "---" => return None,
            0 => {}
            _ if bare == "---" || bare == "..." => return Some(at),
            500 => return None,
            _ => {}
        }
    }
    None
}

/// 围起来的框。
enum Frame {
    /// 提示框，里面的每一行前面加 `> `。
    Callout,
    Other,
}

fn write(text: &str, near: &dyn Fn(&str) -> Option<String>, out: &mut Plain, deep: usize) {
    let lines: Vec<&str> = text.lines().collect();
    let mut boxes: Vec<Frame> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let quote = boxes.iter().filter(|b| matches!(b, Frame::Callout)).count();
        let mut put = |s: &str| {
            for _ in 0..quote {
                out.text.push_str("> ");
            }
            out.text.push_str(s);
            out.text.push('\n');
        };
        i += 1;
        if let Some((mark, n, info)) = fence(l) {
            let from = i;
            while i < lines.len() && !closes(lines[i], mark, n) {
                i += 1;
            }
            let body = &lines[from..i];
            i += 1;
            chunk(
                &l[..l.len() - l.trim_start().len()],
                info,
                body,
                near,
                out,
                quote,
                deep,
            );
            continue;
        }
        if let Some(attrs) = l.trim_start().strip_prefix(":::") {
            let attrs = attrs
                .trim_start_matches(':')
                .trim()
                .trim_end_matches(':')
                .trim();
            if attrs.is_empty() {
                if let Some(Frame::Callout) = boxes.pop() {
                    out.text.push('\n');
                }
                continue;
            }
            let Some(style) = callout(attrs) else {
                boxes.push(Frame::Other);
                put("");
                continue;
            };
            put("");
            put(&format!("> [!{style}]"));
            boxes.push(Frame::Callout);
            if let Some(title) = value(attrs, "title") {
                put(&format!("> **{title}**"));
                put(">");
            }
            continue;
        }
        if let Some(what) = shortcode(l.trim()) {
            match what.split_once(char::is_whitespace) {
                Some(("include", file)) => {
                    let file = file.trim().trim_matches(['"', '\'']);
                    match near(file).filter(|_| deep < DEEPEST) {
                        Some(t) if quote == 0 => write(&t, near, out, deep + 1),
                        Some(t) => t.lines().for_each(&mut put),
                        None => {
                            out.lost += 1;
                        }
                    }
                    continue;
                }
                Some(("video", url)) => {
                    let url = url.trim().trim_matches(['"', '\'', '<', '>']);
                    let url = url.split_whitespace().next().unwrap_or("");
                    put(&format!("[{url}](<{url}>)"));
                    continue;
                }
                _ if what == "pagebreak" => {
                    put("");
                    continue;
                }
                _ => {}
            }
        }
        let bare = l.trim();
        if matches!(bare, "\\newpage" | "\\pagebreak" | "\\clearpage") {
            put("");
            continue;
        }
        // LaTeX 的公式环境可以直接写在正文里。
        if let Some(name) = environment(bare) {
            let end = format!("\\end{{{name}}}");
            let from = i - 1;
            while !lines[i - 1].contains(&end) && i < lines.len() {
                i += 1;
            }
            put("$$");
            lines[from..i].iter().for_each(|l| put(l));
            put("$$");
            continue;
        }
        if bare == "$$" || bare.starts_with("$$") && !bare[2..].contains("$$") {
            put(l);
            while i < lines.len() {
                let l = lines[i];
                i += 1;
                if let Some(at) = l.find("$$") {
                    put(&l[..at + 2]);
                    break;
                }
                put(l);
            }
            continue;
        }
        // 用线画的表：对齐全靠等宽。
        let ruled = |l: &str| l.starts_with("+-") || l.starts_with("+=");
        let next = lines.get(i).copied().unwrap_or("");
        if ruled(bare) || !bare.is_empty() && columns(next) || columns(l) && !next.trim().is_empty()
        {
            let from = i - 1;
            // 头尾都有线的，中间的空行也是表里的。
            let whole = columns(l) || !ruled(bare) && dashes(l);
            while i < lines.len() && (whole || !lines[i].trim().is_empty()) {
                i += 1;
                if whole && dashes(lines[i - 1]) && lines.get(i).is_none_or(|l| l.trim().is_empty())
                {
                    break;
                }
            }
            put("```text");
            lines[from..i].iter().for_each(|l| put(l));
            put("```");
            continue;
        }
        let mut notes = std::mem::take(&mut out.notes);
        let words = heading(l);
        // 空一行后面的 `: 说明` 是表的说明。
        let alone = i < 2 || lines[i - 2].trim().is_empty();
        let words = words.strip_prefix(": ").filter(|_| alone).unwrap_or(&words);
        let words = inline(words, &mut notes);
        out.notes = notes;
        for _ in 0..quote {
            out.text.push_str("> ");
        }
        out.text.push_str(&words);
        out.text.push('\n');
    }
}

/// 一块代码：该照代码写的、直接是网页的、要从别处读的。
fn chunk(
    indent: &str,
    info: &str,
    body: &[&str],
    near: &dyn Fn(&str) -> Option<String>,
    out: &mut Plain,
    quote: usize,
    deep: usize,
) {
    let q = "> ".repeat(quote);
    let braced = info.strip_prefix('{').and_then(|i| i.strip_suffix('}'));
    let mut lang = info.split([' ', '{']).next().unwrap_or("").to_owned();
    if let Some(inner) = braced {
        let inner = inner.trim();
        if let Some(raw) = inner.strip_prefix('=') {
            if raw == "html" {
                for l in body {
                    let _ = writeln!(out.text, "{q}{l}");
                }
                return;
            }
            lang = raw.to_owned();
        } else if let Some(class) = inner.split_whitespace().find_map(|w| w.strip_prefix('.')) {
            lang = class.to_owned();
        } else {
            let engine = inner.split([' ', ',', ';']).next().unwrap_or("");
            if let Some(file) = value(inner, "child") {
                match near(&file).filter(|_| deep < DEEPEST) {
                    Some(t) => write(&t, near, out, deep + 1),
                    None => out.lost += 1,
                }
                return;
            }
            // Mermaid 画得出来，别的不运行就没有结果。
            out.chunks += usize::from(!matches!(engine, "mermaid" | "css"));
            lang = match engine {
                "ojs" | "d3" | "js" => "javascript".into(),
                "Rcpp" | "cpp11" => "cpp".into(),
                "R" => "r".into(),
                e => e.to_ascii_lowercase(),
            };
        }
    }
    // 里面有多长的一串反引号，外面就得更长。
    let run = |l: &&str| l.trim_start().chars().take_while(|c| *c == '`').count();
    let ticks = "`".repeat(body.iter().map(run).max().unwrap_or(0).max(2) + 1);
    let _ = writeln!(out.text, "{q}{indent}{ticks}{lang}");
    for l in body {
        let _ = writeln!(out.text, "{q}{l}");
    }
    let _ = writeln!(out.text, "{q}{indent}{ticks}");
}

/// 一段代码的开头：用什么围的、围了几个、后面写的。
fn fence(l: &str) -> Option<(char, usize, &str)> {
    let t = l.trim_start();
    let mark = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|c| *c == mark).count();
    let info = t[n..].trim();
    (n >= 3 && !(mark == '`' && info.contains('`'))).then_some((mark, n, info))
}

fn closes(l: &str, mark: char, n: usize) -> bool {
    let t = l.trim();
    t.len() >= n && t.chars().all(|c| c == mark)
}

/// 几组减号，中间隔着空格：简单的表在表头下面这样画。
fn columns(l: &str) -> bool {
    dashes(l) && l.split_whitespace().count() > 1 && !l.trim_start().starts_with("- ")
}

fn dashes(l: &str) -> bool {
    let t = l.trim();
    t.len() >= 3 && t.contains("--") && t.chars().all(|c| matches!(c, '-' | ' '))
}

/// `\begin{align}` 之类。
fn environment(l: &str) -> Option<&str> {
    let name = l.strip_prefix("\\begin{")?.split_once('}')?.0;
    let known = [
        "equation", "align", "gather", "multline", "eqnarray", "alignat",
    ];
    known.contains(&name.trim_end_matches('*')).then_some(name)
}

fn callout(attrs: &str) -> Option<&'static str> {
    let at = attrs.find("callout-")?;
    let name = &attrs[at + 8..];
    let end = name.find(|c: char| !c.is_ascii_alphabetic());
    Some(match &name[..end.unwrap_or(name.len())] {
        "tip" => "TIP",
        "warning" => "WARNING",
        "caution" => "CAUTION",
        "important" => "IMPORTANT",
        _ => "NOTE",
    })
}

/// `name="…"`、`name=…` 里的值。
fn value(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    loop {
        let at = rest.find(name)?;
        let alone = !rest[..at].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '-' | '.'));
        rest = &rest[at + name.len()..];
        let Some(v) = rest.trim_start().strip_prefix('=').filter(|_| alone) else {
            continue;
        };
        let v = v.trim_start();
        let quote = v.chars().next().filter(|c| matches!(c, '"' | '\''));
        return Some(match quote {
            Some(q) => v[1..].split(q).next()?.to_owned(),
            None => v.split([' ', ',', '}']).next()?.to_owned(),
        });
    }
}

/// `{{< 名字 参数 >}}`。
fn shortcode(l: &str) -> Option<&str> {
    Some(l.strip_prefix("{{<")?.strip_suffix(">}}")?.trim())
}

/// 标题、表的说明、公式后面的 `{#名字 .类}` 不是正文。
fn heading(l: &str) -> String {
    let t = l.trim_end();
    let marked = t.starts_with('#') || t.starts_with(": ") || t.starts_with("Table:");
    if marked
        && t.ends_with('}')
        && let Some(at) = t.rfind('{')
        && is_attributes(&t[at + 1..t.len() - 1])
    {
        return t[..at].trim_end().to_owned();
    }
    l.to_owned()
}

/// 大括号里的是不是属性：`#名字`、`.类`、`名=值`、`-`。
fn is_attributes(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty()
        && (s == "-" || s.starts_with(['#', '.']) || {
            let name = s.split_once('=').map_or("", |(k, _)| k);
            !name.is_empty()
                && (name.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        })
}

/// 一行里的写法；行内的代码和公式照抄。
fn inline(l: &str, notes: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(l.len() + 8);
    let mut i = 0;
    while let Some(c) = l[i..].chars().next() {
        let rest = &l[i..];
        let n = match c {
            '\\' => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
            '`' => span(rest, '`'),
            '$' => span(rest, '$'),
            '!' | '[' => {
                if let Some((n, made)) = picture_or_span(rest, notes) {
                    // 单独成段的图片，说明要写在下面。
                    let alone = c == '!' && out.trim().is_empty() && l[i + n..].trim().is_empty();
                    out.push_str(&made.0);
                    if alone && !made.1.is_empty() {
                        let _ = write!(out, "<br/>\n*{}*", inline(&made.1, notes));
                    }
                    i += n;
                    continue;
                }
                c.len_utf8()
            }
            '^' if rest.starts_with("^[") => match bracket(&rest[1..]) {
                Some(n) => {
                    let own = inline(&rest[2..=n], notes);
                    notes.push(own);
                    let _ = write!(out, "[^within-{}]", notes.len());
                    i += n + 2;
                    continue;
                }
                None => 1,
            },
            // 成双的是删除线，照 Markdown 的。
            '^' | '~' if !rest[1..].starts_with(c) => match raised(rest, c) {
                Some(w) => {
                    let tag = if c == '^' { "sup" } else { "sub" };
                    let _ = write!(out, "<{tag}>{w}</{tag}>");
                    i += w.len() + 2;
                    continue;
                }
                None => 1,
            },
            '~' => span(rest, '~'),
            _ => c.len_utf8(),
        };
        out.push_str(&rest[..n]);
        i += n;
    }
    out
}

/// 从一串 `mark` 起，到同样长的一串为止；没有就只是这一串。
fn span(s: &str, mark: char) -> usize {
    let n = s.len() - s.trim_start_matches(mark).len();
    let mut at = n;
    while let Some(k) = s[at..].find(mark) {
        at += k;
        let run = s[at..].len() - s[at..].trim_start_matches(mark).len();
        at += run;
        if run == n {
            return at;
        }
    }
    n
}

/// `^上标^`、`~下标~`：中间没有空白。
fn raised(s: &str, mark: char) -> Option<&str> {
    let (w, _) = s[1..].split_once(mark)?;
    let fits = !w.is_empty() && !w.contains(|c: char| c.is_whitespace() || "[]<>*`".contains(c));
    fits.then_some(w)
}

/// `[` 到配对的 `]` 在哪。
fn bracket(s: &str) -> Option<usize> {
    let mut deep = 0;
    let mut skip = false;
    for (i, c) in s.char_indices() {
        match c {
            _ if skip => skip = false,
            '\\' => skip = true,
            '[' => deep += 1,
            ']' => {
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

/// `![说明](图片){属性}` 和 `[文字]{.类}`：有多长，换成什么，图片的说明是什么。
fn picture_or_span(s: &str, notes: &mut Vec<String>) -> Option<(usize, (String, String))> {
    let picture = s.starts_with('!');
    let from = usize::from(picture);
    if !s[from..].starts_with('[') {
        return None;
    }
    let end = from + bracket(&s[from..])?;
    let words = &s[from + 1..end];
    let mut at = end + 1;
    let attributes = |at: usize| -> Option<(usize, &str)> {
        let inner = s[at..].strip_prefix('{')?.split_once('}')?.0;
        is_attributes(inner).then_some((at + inner.len() + 2, inner))
    };
    if s[at..].starts_with('(') {
        let close = s[at..].find(')')?;
        let target = &s[at + 1..at + close];
        at += close + 1;
        let attrs = attributes(at);
        if !picture {
            // 链接的属性去掉，别的照旧。
            let (n, _) = attrs?;
            return Some((
                n,
                (
                    format!("[{}]({target})", inline(words, notes)),
                    String::new(),
                ),
            ));
        }
        let (n, attrs) = attrs.unwrap_or((at, ""));
        let made = match value(attrs, "width") {
            Some(w) if !target.contains(['"', ' ']) => {
                let alt = words
                    .replace('&', "&amp;")
                    .replace('"', "&quot;")
                    .replace('<', "&lt;");
                format!("<img src=\"{target}\" alt=\"{alt}\" width=\"{w}\"/>")
            }
            _ => format!("![{words}]({target})"),
        };
        return Some((n, (made, words.to_owned())));
    }
    if picture {
        return None;
    }
    let (n, attrs) = attributes(at)?;
    let own = inline(words, notes);
    let tag = ["underline", "ul", "mark", "smallcaps"].iter().find(|c| {
        attrs
            .split_whitespace()
            .any(|a| a.strip_prefix('.') == Some(c))
    });
    let made = match tag {
        Some(&"underline" | &"ul") => format!("<u>{own}</u>"),
        Some(&"mark") => format!("<mark>{own}</mark>"),
        _ => own,
    };
    Some((n, (made, String::new())))
}

#[cfg(test)]
mod tests;
