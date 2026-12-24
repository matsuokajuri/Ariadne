//! 叫作 .xls 的网页：很多系统这样导出报表，Excel 自己也能“另存为网页”。
//! 里面的表格换成“XML 电子表格 2003”的写法，再照那个读，列、合并、格式、冻结都在。

use std::collections::HashMap;
use std::fmt::Write;
use std::path::{Component, Path};

use super::super::csv::rough;
use super::super::grid::Face;
use super::super::xml::escape;

/// 一列最宽自动排到这么宽，再长就折行。单位是点。
const WIDEST: f64 = 320.0;

/// 按名字找引用的文件。
type Find<'a> = Box<dyn Fn(&str) -> Option<Vec<u8>> + 'a>;

/// 一个文件拆开的样子：网页本身，和它引用的别的文件。
pub struct Site<'a> {
    pub page: Vec<u8>,
    pub others: Find<'a>,
}

/// 网页自己写的编码。
fn named(b: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]).to_ascii_lowercase();
    let at = head.find("charset=")? + 8;
    let name: String = head[at..]
        .trim_start_matches(['"', '\''])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    encoding_rs::Encoding::for_label(name.as_bytes())
}

/// 变成文字；自己没写编码的，跟引用它的那一页一样。
fn text_of(b: &[u8], page: &[u8]) -> String {
    if let Some((e, n)) = encoding_rs::Encoding::for_bom(b) {
        return e.decode_without_bom_handling(&b[n..]).0.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_owned();
    }
    let own = named(b).or_else(|| named(page));
    if let Some(e) = own.filter(|e| *e != encoding_rs::UTF_8) {
        return e.decode_without_bom_handling(b).0.into_owned();
    }
    crate::plain::text_file(std::sync::Arc::new(b.to_vec()), false).map_or_else(
        |_| String::from_utf8_lossy(b).into_owned(),
        |f| f.head_text(usize::MAX),
    )
}

/// 打包成一个文件的网页（MHTML）：第一份是网页，其余按名字找。
fn unpack(b: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    fn split(b: &[u8]) -> Option<(String, &[u8])> {
        let (at, n) = (0..b.len()).find_map(|i| {
            [&b"\r\n\r\n"[..], b"\n\n"]
                .into_iter()
                .find(|s| b[i..].starts_with(s))
                .map(|s| (i, s.len()))
        })?;
        // 续行以空白开头。
        let head = String::from_utf8_lossy(&b[..at])
            .replace("\r\n", "\n")
            .replace("\n\t", " ")
            .replace("\n ", " ");
        Some((head, &b[at + n..]))
    }
    fn field<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim())
        })
    }
    let (head, body) = split(b.trim_ascii_start())?;
    let kind = field(&head, "content-type")?;
    let at = kind.to_ascii_lowercase().find("boundary=")? + 9;
    let edge = kind[at..].trim_start_matches('"');
    let edge = edge.split(['"', ';']).next()?.trim();
    let mark = format!("--{edge}");
    let mut out = Vec::new();
    let mut at = memfind(body, mark.as_bytes())?;
    loop {
        let from = at + mark.len();
        if body[from..].starts_with(b"--") {
            break;
        }
        let end = memfind(&body[from..], mark.as_bytes()).map_or(body.len(), |n| from + n);
        if let Some((head, data)) = split(body[from..end].trim_ascii_start()) {
            let how = field(&head, "content-transfer-encoding").unwrap_or("");
            let data = match how.to_ascii_lowercase().as_str() {
                "quoted-printable" => quoted(data),
                "base64" => {
                    use base64::Engine;
                    let clean: Vec<u8> = data
                        .iter()
                        .copied()
                        .filter(|c| !c.is_ascii_whitespace())
                        .collect();
                    base64::engine::general_purpose::STANDARD
                        .decode(clean)
                        .unwrap_or_default()
                }
                _ => data.to_vec(),
            };
            let name = field(&head, "content-location").unwrap_or("").to_owned();
            out.push((name, data));
        }
        if end == body.len() {
            break;
        }
        at = end;
    }
    (!out.is_empty()).then_some(out)
}

fn memfind(b: &[u8], what: &[u8]) -> Option<usize> {
    b.windows(what.len()).position(|w| w == what)
}

fn quoted(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            if b[i + 1..].starts_with(b"\r\n") {
                i += 3;
                continue;
            }
            if b[i + 1..].starts_with(b"\n") {
                i += 2;
                continue;
            }
            let two = b
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok());
            if let Some(v) = two.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// 打开一个网页，准备好找它引用的文件；`path` 是它在哪儿。
pub fn site<'a>(b: &[u8], path: &'a Path) -> Site<'a> {
    let head = &b[..b.len().min(2048)];
    let mime = String::from_utf8_lossy(head).to_ascii_lowercase();
    if mime.contains("mime-version:")
        && let Some(mut parts) = unpack(b)
    {
        let page = parts.remove(0).1;
        let others = move |name: &str| {
            // 有的写全路径，有的只写相对的：最后一段对上就是。
            let last = |s: &str| s.rsplit(['/', '\\']).next().map(str::to_ascii_lowercase);
            let want = last(name)?;
            let hit = parts
                .iter()
                .find(|(n, _)| last(n).as_ref() == Some(&want))?;
            Some(hit.1.clone())
        };
        return Site {
            page,
            others: Box::new(others),
        };
    }
    let others = move |name: &str| {
        let name = percent(name);
        let to = Path::new(&name);
        // 只看它旁边的，不许往外走。
        let near = to.components().all(|c| matches!(c, Component::Normal(_)));
        let file = near.then(|| path.parent().map(|d| d.join(to)))??;
        std::fs::read(file).ok()
    };
    Site {
        page: b.to_vec(),
        others: Box::new(others),
    }
}

fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let two = b.get(i + 1..i + 3).filter(|_| b[i] == b'%');
        let v = two
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(v.unwrap_or(b[i]));
        i += if v.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ------------------------------------------------------------------ 网页的语法

/// `&nbsp;`、`&#22909;` 换成字本身。
fn letters_of(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '#')
            .unwrap_or(rest.len());
        let name = &rest[..end];
        let number = name
            .strip_prefix('#')
            .and_then(|n| match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => n.parse().ok(),
            });
        let known = match number {
            Some(n) => char::from_u32(n).map(String::from),
            None => {
                let whole = format!("&{name};");
                Some(specular_epub::unescape(&whole)).filter(|c| *c != whole)
            }
        };
        match known {
            Some(k) => {
                out.push_str(&k);
                rest = &rest[end..];
                rest = rest.strip_prefix(';').unwrap_or(rest);
            }
            None => out.push('&'),
        }
    }
    out + rest
}

#[derive(Debug, Default)]
struct Tag {
    name: String,
    close: bool,
    attrs: Vec<(String, String)>,
}

impl Tag {
    fn at(&self, name: &str) -> Option<&str> {
        let a = self.attrs.iter().find(|(k, _)| k == name)?;
        Some(&a.1)
    }
}

/// 从 `<` 后面读一个标签，返回它和后面剩下的。
fn tag(s: &str) -> Option<(Tag, &str)> {
    let mut t = Tag::default();
    let mut s = s;
    if let Some(r) = s.strip_prefix('/') {
        t.close = true;
        s = r;
    }
    let end = s.find(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))?;
    t.name = s[..end].to_ascii_lowercase();
    s = &s[end..];
    loop {
        s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if let Some(r) = s.strip_prefix('>') {
            return Some((t, r));
        }
        let end = s.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>'))?;
        let name = s[..end].to_ascii_lowercase();
        s = s[end..].trim_start();
        let mut value = "";
        if let Some(r) = s.strip_prefix('=') {
            let r = r.trim_start();
            let quote = r.chars().next().filter(|c| matches!(c, '"' | '\''));
            if let Some(q) = quote {
                let end = r[1..].find(q)?;
                value = &r[1..=end];
                s = &r[end + 2..];
            } else {
                let end = r.find(|c: char| c.is_whitespace() || c == '>')?;
                value = &r[..end];
                s = &r[end..];
            }
        } else if end == 0 {
            // 孤零零的引号之类，跳过去。
            s = &s[s.chars().next()?.len_utf8()..];
            continue;
        }
        t.attrs.push((name, letters_of(value)));
    }
}

/// 网页一段一段给出来：标签，或者文字。注释、脚本不给。
fn walk<'a>(s: &'a str, mut f: impl FnMut(Result<Tag, &'a str>)) {
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        if i > 0 {
            f(Err(&rest[..i]));
        }
        let from = &rest[i..];
        rest = &from[1..];
        if let Some(r) = from.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        if from.starts_with("<!") || from.starts_with("<?") {
            rest = from.find('>').map_or("", |e| &from[e + 1..]);
            continue;
        }
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            f(Err("<"));
            continue;
        }
        let Some((t, after)) = tag(rest) else {
            break;
        };
        rest = after;
        let raw = !t.close && matches!(&*t.name, "script" | "style" | "title" | "xml" | "noscript");
        if raw {
            let end = format!("</{}", t.name);
            let at = find_in(rest, &end).unwrap_or(rest.len());
            rest = rest[at..].find('>').map_or("", |e| &rest[at + e + 1..]);
            continue;
        }
        f(Ok(t));
    }
    if !rest.is_empty() {
        f(Err(rest));
    }
}

/// 不分大小写地找。
fn find_in(s: &str, what: &str) -> Option<usize> {
    let (s, w) = (s.as_bytes(), what.as_bytes());
    s.windows(w.len()).position(|x| x.eq_ignore_ascii_case(w))
}

/// 名叫 `name` 的标签里面的原文，一个接一个；前缀要写全。
fn inside<'a>(s: &'a str, name: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{name}"), format!("</{name}"));
    let (mut out, mut rest) = (Vec::new(), s);
    while let Some(i) = find_in(rest, &open) {
        rest = &rest[i + open.len()..];
        if !rest.starts_with(|c: char| c == '>' || c.is_whitespace()) {
            continue;
        }
        let Some(from) = rest.find('>') else { break };
        rest = &rest[from + 1..];
        let end = find_in(rest, &close).unwrap_or(rest.len());
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

// -------------------------------------------------------------------- 样式

/// 选择器里的一段：`td.xl65`。
#[derive(Clone, Debug, Default, PartialEq)]
struct Part {
    tag: String,
    classes: Vec<String>,
    id: String,
}

impl Part {
    fn parse(s: &str) -> Option<Part> {
        let mut p = Part::default();
        let mut rest = s;
        let mut kind = ' ';
        loop {
            let end = rest.find(['.', '#', ':', '[']).unwrap_or(rest.len());
            let word = &rest[..end];
            match kind {
                '.' => p.classes.push(word.to_owned()),
                '#' => word.clone_into(&mut p.id),
                // 链接的几种状态，没点过的那种就是平时的样子。
                ':' if word == "link" => {}
                ':' | '[' => return None,
                _ => p.tag = word.trim_start_matches('*').to_ascii_lowercase(),
            }
            let Some(k) = rest[end..].chars().next() else {
                return Some(p);
            };
            kind = k;
            rest = &rest[end + 1..];
        }
    }

    fn fits(&self, own: &Part) -> bool {
        (self.tag.is_empty() || self.tag == own.tag)
            && (self.id.is_empty() || self.id == own.id)
            && self.classes.iter().all(|c| own.classes.contains(c))
    }
}

struct Rule {
    path: Vec<Part>,
    weight: (usize, usize, usize),
    set: Vec<(String, String)>,
}

/// 按 `;` 分成一条条，引号里的、反斜杠后面的不算。
fn declarations(s: &str) -> Vec<(String, String)> {
    let (mut out, mut from) = (Vec::new(), 0);
    let (mut quote, mut skip) = (None, false);
    let mut push = |s: &str| {
        if let Some((k, v)) = s.split_once(':') {
            let v = v.trim();
            let v = v.strip_suffix("!important").unwrap_or(v).trim();
            let v = v.split_whitespace().collect::<Vec<_>>().join(" ");
            out.push((k.trim().to_ascii_lowercase(), v));
        }
    };
    for (i, c) in s.char_indices() {
        if skip {
            skip = false;
            continue;
        }
        match c {
            '\\' => skip = true,
            '"' | '\'' if quote.is_none() => quote = Some(c),
            c if quote == Some(c) => quote = None,
            ';' if quote.is_none() => {
                push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    push(&s[from..]);
    out
}

fn rules(css: &str, out: &mut Vec<Rule>) {
    let mut clean = String::new();
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        clean.push_str(&rest[..i]);
        rest = rest[i..].find("*/").map_or("", |e| &rest[i + e + 2..]);
    }
    clean.push_str(rest);
    let clean = clean.replace("<!--", " ").replace("-->", " ");
    let mut rest = clean.as_str();
    while let Some(open) = rest.find('{') {
        let head = rest[..open].trim();
        rest = &rest[open + 1..];
        if head.starts_with("@media") {
            continue;
        }
        let end = rest.find('}').unwrap_or(rest.len());
        let set = declarations(&rest[..end]);
        rest = rest.get(end + 1..).unwrap_or("");
        let head = head.trim_start_matches(|c: char| c == '}' || c.is_whitespace());
        if head.starts_with('@') {
            continue;
        }
        for one in head.split(',') {
            let path: Option<Vec<Part>> = one
                .replace('>', " ")
                .split_whitespace()
                .map(Part::parse)
                .collect();
            let Some(path) = path.filter(|p| !p.is_empty()) else {
                continue;
            };
            let weight = path.iter().fold((0, 0, 0), |w, p| {
                (
                    w.0 + usize::from(!p.id.is_empty()),
                    w.1 + p.classes.len(),
                    w.2 + usize::from(!p.tag.is_empty()),
                )
            });
            out.push(Rule {
                path,
                weight,
                set: set.clone(),
            });
        }
    }
}

/// 长度，换成点。
fn length(v: &str) -> Option<f64> {
    let v = v.trim().to_ascii_lowercase();
    let end = v
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(v.len());
    let n: f64 = v[..end].parse().ok()?;
    Some(match v[end..].trim() {
        "pt" => n,
        "" | "px" => n * 0.75,
        "in" => n * 72.0,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "em" | "rem" => n * 12.0,
        _ => return None,
    })
}

fn color(v: &str) -> Option<String> {
    let v = v.trim().to_ascii_lowercase();
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    let bare = v.strip_prefix('#').unwrap_or(&v);
    if bare.len() == 6 && hex(bare) {
        return Some(bare.to_uppercase());
    }
    if v.starts_with('#') && bare.len() == 3 && hex(bare) {
        return Some(
            bare.chars()
                .flat_map(|c| [c, c])
                .collect::<String>()
                .to_uppercase(),
        );
    }
    if let Some(r) = v.strip_prefix("rgb") {
        let n: Vec<u8> = r
            .trim_start_matches(['a', '(', ' '])
            .split([',', ' ', ')', '/'])
            .filter_map(|p| p.trim().parse::<f64>().ok())
            .map(|n| n.clamp(0.0, 255.0) as u8)
            .collect();
        return (n.len() >= 3).then(|| super::hex([n[0], n[1], n[2]]));
    }
    match &*v {
        "windowtext" => Some("000000".into()),
        "window" => Some("FFFFFF".into()),
        "transparent" | "none" | "auto" | "inherit" | "initial" => None,
        _ => {
            let [r, g, b, _] = super::super::draw::named(&v)?.to_bytes();
            Some(super::hex([r, g, b]))
        }
    }
}

/// `mso-number-format` 的值：去掉引号和反斜杠。
fn number_format(v: &str) -> String {
    let v = v.trim().trim_matches(['"', '\'']);
    let mut out = String::new();
    let mut rest = v;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let code = rest
            .get(..4)
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            // `\0000` 是占位的零，不是字的编号。
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .filter(|n| *n >= 0x20)
            .and_then(char::from_u32);
        if let Some(c) = code {
            out.push(c);
            rest = &rest[4..];
        } else if let Some(c) = rest.chars().next() {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out + rest
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Edge {
    weight: Option<f64>,
    line: String,
    color: Option<String>,
}

const SIDES: [&str; 4] = ["Left", "Top", "Right", "Bottom"];

/// 一个元素最后是什么样子。
#[derive(Clone, Debug)]
struct Look {
    font: String,
    size: f64,
    bold: bool,
    italic: bool,
    under: bool,
    strike: bool,
    shift: i8,
    color: Option<String>,
    fill: Option<String>,
    across: &'static str,
    down: &'static str,
    nowrap: bool,
    format: Option<String>,
    turn: f64,
    indent: f64,
    /// 表格写了 `border=1`：每格都有细线，什么颜色。
    grid: Option<String>,
    // 下面几样不往里传。
    edges: [Edge; 4],
    width: Option<f64>,
    height: Option<f64>,
    hidden: bool,
    filler: bool,
}

impl Default for Look {
    fn default() -> Look {
        let face = Face::default();
        Look {
            font: face.name.to_string(),
            size: f64::from(face.size),
            bold: false,
            italic: false,
            under: false,
            strike: false,
            shift: 0,
            color: None,
            fill: None,
            across: "",
            down: "Center",
            nowrap: false,
            format: None,
            turn: 0.0,
            indent: 0.0,
            grid: None,
            edges: Default::default(),
            width: None,
            height: None,
            hidden: false,
            filler: false,
        }
    }
}

fn across(v: &str) -> &'static str {
    match v.to_ascii_lowercase().as_str() {
        "left" | "start" => "Left",
        "center" | "middle" | "-webkit-center" => "Center",
        "right" | "end" => "Right",
        "justify" => "Justify",
        "center-across" => "CenterAcrossSelection",
        _ => "",
    }
}

fn down(v: &str) -> &'static str {
    match v.to_ascii_lowercase().as_str() {
        "top" => "Top",
        "bottom" | "baseline" => "Bottom",
        _ => "Center",
    }
}

fn family(v: &str) -> Option<String> {
    let first = v.split(',').next()?.trim().trim_matches(['"', '\'']);
    let generic = matches!(first, "" | "inherit" | "serif" | "sans-serif" | "monospace");
    (!generic).then(|| first.to_owned())
}

impl Look {
    fn inherit(&self) -> Look {
        Look {
            edges: Default::default(),
            width: None,
            height: None,
            hidden: false,
            filler: false,
            ..self.clone()
        }
    }

    fn font_size(&mut self, v: &str) {
        let named = match v {
            "xx-small" | "1" => 7.5,
            "x-small" | "2" => 10.0,
            "small" => 10.0,
            "medium" | "3" => 12.0,
            "large" | "4" => 13.5,
            "x-large" | "5" => 18.0,
            "xx-large" | "6" => 24.0,
            "7" => 36.0,
            _ => 0.0,
        };
        if named > 0.0 {
            self.size = named;
        } else if let Some(p) = v.strip_suffix('%').and_then(|p| p.parse::<f64>().ok()) {
            self.size *= p / 100.0;
        } else if let Some(p) = v.strip_suffix("em").and_then(|p| p.parse::<f64>().ok()) {
            self.size *= p;
        } else if let Some(p) = length(v).filter(|p| *p > 0.0) {
            self.size = p;
        }
    }

    fn set(&mut self, k: &str, v: &str) {
        match k {
            "font-family" => {
                if let Some(f) = family(v) {
                    self.font = f;
                }
            }
            "font-size" => self.font_size(&v.to_ascii_lowercase()),
            "font-weight" => {
                self.bold =
                    matches!(v, "bold" | "bolder") || v.parse::<f64>().is_ok_and(|n| n >= 600.0);
            }
            "font-style" => self.italic = matches!(v, "italic" | "oblique"),
            "font" => {
                // 简写：字号后面是字体。
                let mut words = v.split(' ');
                for w in words.by_ref() {
                    match w {
                        "bold" => self.bold = true,
                        "italic" => self.italic = true,
                        w if w.starts_with(|c: char| c.is_ascii_digit()) => {
                            if w.parse::<f64>().is_ok_and(|n| n >= 100.0) {
                                self.bold = w >= "600";
                                continue;
                            }
                            self.font_size(w.split('/').next().unwrap_or(w));
                            break;
                        }
                        _ => {}
                    }
                }
                if let Some(f) = family(&words.collect::<Vec<_>>().join(" ")) {
                    self.font = f;
                }
            }
            "text-decoration" | "text-decoration-line" => {
                self.under = v.contains("underline");
                self.strike = v.contains("line-through");
            }
            "color" => {
                if let Some(c) = color(v) {
                    self.color = Some(c);
                }
            }
            "background" | "background-color" => {
                // 简写里还有图片、位置，找出是颜色的那个。
                let whole = color(v);
                let hit = whole.or_else(|| v.split(' ').find_map(color));
                if hit.is_some() || matches!(v, "transparent" | "none" | "white") {
                    self.fill = hit;
                }
            }
            "text-align" => self.across = across(v),
            "vertical-align" => match v {
                "super" => self.shift = 1,
                "sub" => self.shift = -1,
                v => self.down = down(v),
            },
            "white-space" => self.nowrap = matches!(v, "nowrap" | "pre"),
            "mso-number-format" => self.format = Some(number_format(v)),
            "mso-rotate" => self.turn = v.parse().unwrap_or(0.0),
            "mso-char-indent-count" => self.indent = v.parse().unwrap_or(0.0),
            "display" => self.hidden = v == "none",
            "mso-ignore" => self.filler = v.contains("colspan"),
            "width" => self.width = length(v).or(self.width),
            "height" => self.height = length(v).or(self.height),
            _ if k.starts_with("border") => self.border(&k[6..], v),
            _ => {}
        }
    }

    fn border(&mut self, k: &str, v: &str) {
        let (side, what) = match k.strip_prefix('-').unwrap_or("") {
            "" => (None, ""),
            k => {
                let (a, b) = k.split_once('-').unwrap_or((k, ""));
                match SIDES.iter().position(|s| s.eq_ignore_ascii_case(a)) {
                    Some(i) => (Some(i), b),
                    None => (None, a),
                }
            }
        };
        let weight = |w: &str| match w {
            "thin" => Some(0.75),
            "medium" => Some(1.0),
            "thick" => Some(1.5),
            w => length(w),
        };
        let style = |w: &str| {
            matches!(
                w,
                "none"
                    | "hidden"
                    | "solid"
                    | "dashed"
                    | "dotted"
                    | "double"
                    | "hairline"
                    | "groove"
                    | "ridge"
                    | "inset"
                    | "outset"
                    | "dot-dash"
                    | "dot-dot-dash"
                    | "dot-dash-slanted"
            )
        };
        // 四个方向各写一个的：上、右、下、左。
        let words: Vec<&str> = v.split(' ').collect();
        let each = |i: usize| -> &str {
            let order = [3, 0, 1, 2][i];
            let at = match words.len() {
                1 => 0,
                2 => order % 2,
                3 => [0, 1, 2, 1][order],
                _ => order,
            };
            words.get(at).copied().unwrap_or("")
        };
        for (i, e) in self.edges.iter_mut().enumerate() {
            if side.is_some_and(|s| s != i) {
                continue;
            }
            match what {
                "" => {
                    *e = Edge::default();
                    for w in &words {
                        if style(w) {
                            (*w).clone_into(&mut e.line);
                        } else if let Some(n) = weight(w) {
                            e.weight = Some(n);
                        } else if let Some(c) = color(w) {
                            e.color = Some(c);
                        }
                    }
                    if e.line.is_empty() {
                        e.line = "none".into();
                    }
                }
                "width" => e.weight = weight(each(i)),
                "style" => each(i).clone_into(&mut e.line),
                "color" => e.color = color(each(i)),
                _ => {}
            }
        }
    }

    /// 标签自己带的样子，和写在属性里的老写法。
    fn natural(&mut self, t: &Tag) {
        match &*t.name {
            "th" => {
                self.bold = true;
                self.across = "Center";
            }
            "b" | "strong" => self.bold = true,
            "i" | "em" | "cite" => self.italic = true,
            "u" | "ins" => self.under = true,
            "s" | "strike" | "del" => self.strike = true,
            "sup" => self.shift = 1,
            "sub" => self.shift = -1,
            "center" => self.across = "Center",
            "a" if t.at("href").is_some() => {
                self.under = true;
                self.color = Some("0563C1".into());
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.bold = true;
                self.size =
                    [24.0, 18.0, 14.0, 12.0, 10.0, 8.0][usize::from(t.name.as_bytes()[1] - b'1')];
            }
            "table" => {
                let on = t.at("border").is_some_and(|b| b != "0");
                let ink = || t.at("bordercolor").and_then(color);
                self.grid = on.then(|| ink().unwrap_or_else(|| "000000".into()));
                self.across = "";
            }
            _ => {}
        }
        for (k, v) in &t.attrs {
            match k.as_str() {
                "bgcolor" => self.fill = color(v),
                // 整张表靠哪边，不是格子里的字靠哪边。
                "align" if t.name != "table" => self.across = across(v),
                "valign" => self.down = down(v),
                "nowrap" => self.nowrap = true,
                "width" => self.width = length(v),
                "height" => self.height = length(v),
                "face" if t.name == "font" => self.set("font-family", v),
                "size" if t.name == "font" => self.font_size(v),
                "color" if t.name == "font" => self.set("color", v),
                _ => {}
            }
        }
    }

    /// 写成一种样式。
    fn xml(&self, wrap: bool, format: Option<&str>) -> String {
        let mut o = String::from("<Alignment");
        if !self.across.is_empty() {
            let _ = write!(o, " ss:Horizontal=\"{}\"", self.across);
        }
        let _ = write!(o, " ss:Vertical=\"{}\"", self.down);
        if wrap {
            o.push_str(" ss:WrapText=\"1\"");
        }
        if self.turn != 0.0 {
            let _ = write!(o, " ss:Rotate=\"{}\"", self.turn);
        }
        if self.indent > 0.0 {
            let _ = write!(o, " ss:Indent=\"{}\"", self.indent);
        }
        o.push_str("/><Borders>");
        for (e, side) in self.edges.iter().zip(SIDES) {
            let w = e.weight.unwrap_or(1.0);
            let (line, w) = match &*e.line {
                "" if self.grid.is_some() => ("Continuous", 0.5),
                "" | "none" | "hidden" => continue,
                "hairline" => ("Continuous", 0.0),
                "dashed" => ("Dash", w),
                "dotted" => ("Dot", w),
                "double" => ("Double", 2.0),
                "dot-dash" => ("DashDot", w),
                "dot-dot-dash" => ("DashDotDot", w),
                "dot-dash-slanted" => ("SlantDashDot", w),
                _ => ("Continuous", w),
            };
            if w == 0.0 && line != "Continuous" {
                continue;
            }
            let heavy = match w {
                w if w <= 0.0 => 0,
                w if w < 1.0 => 1,
                w if w < 1.5 => 2,
                _ => 3,
            };
            let ink = e.color.as_ref().or(self.grid.as_ref());
            let _ = write!(
                o,
                "<Border ss:Position=\"{side}\" ss:LineStyle=\"{line}\" ss:Weight=\"{heavy}\" ss:Color=\"#{}\"/>",
                ink.map_or("000000", String::as_str)
            );
        }
        let _ = write!(o, "</Borders>{}", self.font_xml("ss"));
        if let Some(c) = &self.fill {
            let _ = write!(o, "<Interior ss:Color=\"#{c}\" ss:Pattern=\"Solid\"/>");
        }
        if let Some(f) = format {
            let _ = write!(o, "<NumberFormat ss:Format=\"{}\"/>", escape(f));
        }
        o
    }

    fn font_xml(&self, ns: &str) -> String {
        let mut o = format!(
            "<Font {ns}:FontName=\"{}\" {ns}:Size=\"{}\"",
            escape(&self.font),
            (self.size * 100.0).round() / 100.0
        );
        if let Some(c) = &self.color {
            let _ = write!(o, " {ns}:Color=\"#{c}\"");
        }
        for (on, k) in [
            (self.bold, "Bold"),
            (self.italic, "Italic"),
            (self.strike, "StrikeThrough"),
        ] {
            if on {
                let _ = write!(o, " {ns}:{k}=\"1\"");
            }
        }
        if self.under {
            let _ = write!(o, " {ns}:Underline=\"Single\"");
        }
        match self.shift {
            1 => o.push_str(" ss:VerticalAlign=\"Superscript\""),
            -1 => o.push_str(" ss:VerticalAlign=\"Subscript\""),
            _ => {}
        }
        o + "/>"
    }

    /// 字的样子一不一样。
    fn same_face(&self, o: &Look) -> bool {
        self.font == o.font
            && self.size == o.size
            && (self.bold, self.italic, self.under, self.strike, self.shift)
                == (o.bold, o.italic, o.under, o.strike, o.shift)
            && self.color == o.color
    }

    fn wide(&self, s: &str) -> f64 {
        let k = if self.bold { 1.07 } else { 1.0 };
        s.lines()
            .map(|l| l.chars().map(rough).sum::<f64>() * self.size * k)
            .fold(0.0, f64::max)
    }
}

// -------------------------------------------------------------------- 表格

/// 正打开着的一个元素；同样的写法只算一次样子。
struct Node {
    parent: usize,
    own: Part,
    look: Look,
}

#[derive(Default)]
struct Cell {
    col: usize,
    span: (usize, usize),
    node: usize,
    runs: Vec<(usize, String)>,
    link: Option<String>,
    number: Option<String>,
    formula: Option<String>,
    text: bool,
    /// 表格外面的一段字。
    free: bool,
}

#[derive(Default)]
struct Row {
    height: Option<f64>,
    hidden: bool,
    cells: Vec<Cell>,
}

#[derive(Default, Clone, Copy)]
struct Column {
    given: Option<f64>,
    auto: f64,
    hidden: bool,
}

struct Maker {
    rules: Vec<Rule>,
    nodes: Vec<Node>,
    known: HashMap<(usize, String), usize>,
    /// 用到的样式，在整本里的编号。
    styles: Vec<String>,
    ids: HashMap<String, usize>,
}

struct Sheet {
    stack: Vec<(String, usize)>,
    rows: Vec<Row>,
    /// 现在这张表从第几行起。
    first: usize,
    columns: Vec<Column>,
    /// 每列被上面的格子占到第几行。
    busy: Vec<usize>,
    /// 表里写的 `<col>` 数到第几列。
    col: usize,
    in_cell: bool,
    tables: usize,
    loose: Vec<(usize, String)>,
}

impl Maker {
    fn node(&mut self, parent: usize, t: &Tag) -> usize {
        let mut key = t.name.clone();
        for (k, v) in &t.attrs {
            // 每格都不一样、又跟样子没关系的不算。
            if !(k.starts_with("x:") || k == "href" || k == "title" || k.ends_with("span")) {
                let _ = write!(key, "\u{1}{k}={v}");
            }
        }
        if let Some(i) = self.known.get(&(parent, key.clone())) {
            return *i;
        }
        let own = Part {
            tag: t.name.clone(),
            classes: t
                .at("class")
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            id: t.at("id").unwrap_or("").to_owned(),
        };
        let mut look = self.nodes[parent].look.inherit();
        look.natural(t);
        let mut hits: Vec<&Rule> = self
            .rules
            .iter()
            .filter(|r| {
                let Some((last, before)) = r.path.split_last() else {
                    return false;
                };
                if !last.fits(&own) {
                    return false;
                }
                // 前面几段往外一层层找。
                let mut at = parent;
                before.iter().rev().all(|p| {
                    loop {
                        if at == 0 {
                            return false;
                        }
                        let n = &self.nodes[at];
                        at = n.parent;
                        if p.fits(&n.own) {
                            return true;
                        }
                    }
                })
            })
            .collect();
        hits.sort_by_key(|r| r.weight);
        for (k, v) in hits.iter().flat_map(|r| &r.set) {
            look.set(k, v);
        }
        if let Some(s) = t.at("style") {
            for (k, v) in declarations(s) {
                look.set(&k, &v);
            }
        }
        self.nodes.push(Node { parent, own, look });
        let i = self.nodes.len() - 1;
        self.known.insert((parent, key), i);
        i
    }

    fn style(&mut self, xml: String) -> usize {
        if let Some(i) = self.ids.get(&xml) {
            return *i;
        }
        self.styles.push(xml.clone());
        self.ids.insert(xml, self.styles.len());
        self.styles.len()
    }
}

/// 写在网页上的数：值，和照原样写出来要用的格式。
fn numeric(s: &str) -> Option<(f64, String)> {
    let s = s.trim_matches(|c: char| c.is_whitespace());
    let (s, minus) = match s.strip_prefix(['-', '−']) {
        Some(r) => (r, true),
        None => (s, false),
    };
    let coin = s.chars().next().filter(|c| "$¥€£￥₩".contains(*c));
    let s = coin.map_or(s, |c| &s[c.len_utf8()..]);
    let (s, cent) = match s.strip_suffix('%') {
        Some(r) => (r, true),
        None => (s, false),
    };
    let (whole, dot) = match s.split_once('.') {
        Some((a, b)) if !b.is_empty() => (a, Some(b)),
        Some(_) => return None,
        None => (s, None),
    };
    let digits: String = whole.split(',').collect();
    let grouped = whole.contains(',');
    let fine = !digits.is_empty()
        && digits.bytes().chain(dot.unwrap_or("").bytes()).all(|b| b.is_ascii_digit())
        // 编号、卡号、电话：当成数会丢掉前面的零和后面的几位。
        && (digits.len() == 1 || !digits.starts_with('0'))
        && digits.len() + dot.map_or(0, str::len) <= 15
        && (!grouped
            || whole.split(',').skip(1).all(|p| p.len() == 3)
                && (1..=3).contains(&whole.find(',').unwrap_or(0)));
    if !fine {
        return None;
    }
    let mut v: f64 = format!("{digits}.{}", dot.unwrap_or("0")).parse().ok()?;
    if minus {
        v = -v;
    }
    if cent {
        v /= 100.0;
    }
    let mut f = coin.map_or_else(String::new, |c| format!("\"{c}\""));
    f.push_str(if grouped { "#,##0" } else { "0" });
    if let Some(d) = dot {
        f.push('.');
        f.extend(std::iter::repeat_n('0', d.len()));
    }
    if cent {
        f.push('%');
    }
    Some((v, f))
}

/// 折叠空白，接在后面。
fn append(runs: &mut Vec<(usize, String)>, node: usize, s: &str) {
    let mut text = String::new();
    let mut gap = runs.last().is_none_or(|(_, t)| t.ends_with([' ', '\n']));
    for c in letters_of(s).chars() {
        if matches!(c, ' ' | '\t' | '\r' | '\n') {
            if !gap {
                text.push(' ');
            }
            gap = true;
        } else {
            text.push(c);
            gap = false;
        }
    }
    if text.is_empty() {
        return;
    }
    match runs.last_mut().filter(|(n, _)| *n == node) {
        Some((_, t)) => t.push_str(&text),
        None => runs.push((node, text)),
    }
}

fn new_line(runs: &mut [(usize, String)], force: bool) {
    if let Some((_, t)) = runs.last_mut() {
        if t.ends_with(' ') {
            t.pop();
        }
        if force || !t.ends_with('\n') {
            t.push('\n');
        }
    }
}

/// 去掉首尾的空白；全是空白的就没有内容。
fn tidy(runs: &mut Vec<(usize, String)>) {
    let blank = |c: char| c.is_whitespace() || c == '\u{a0}';
    while let Some((_, t)) = runs.last_mut() {
        t.truncate(t.trim_end_matches(blank).len());
        if !t.is_empty() {
            break;
        }
        runs.pop();
    }
    if let Some((_, t)) = runs.first_mut() {
        let n = t.len() - t.trim_start_matches([' ', '\n']).len();
        t.drain(..n);
    }
}

impl Sheet {
    fn top(&self) -> usize {
        self.stack.last().map_or(0, |s| s.1)
    }

    /// 收掉里面没收尾的，直到 `stop` 说的那个为止。
    fn close(&mut self, m: &Maker, stop: &[&str]) {
        while let Some((name, _)) = self.stack.last() {
            if stop.contains(&name.as_str()) {
                break;
            }
            let (name, _) = self.stack.pop().unwrap_or_default();
            self.end(m, &name);
        }
    }

    fn end(&mut self, m: &Maker, name: &str) {
        match name {
            "td" | "th" => {
                self.in_cell = false;
                if let Some(c) = self.rows.last_mut().and_then(|r| r.cells.last_mut()) {
                    tidy(&mut c.runs);
                    let look = &m.nodes[c.node].look;
                    let wide = c.runs.iter().map(|(n, t)| m.nodes[*n].look.wide(t));
                    let need = if c.runs.iter().any(|(_, t)| t.contains('\n')) {
                        let all: String = c.runs.iter().map(|(_, t)| t.as_str()).collect();
                        look.wide(&all)
                    } else {
                        wide.sum()
                    };
                    if c.span.0 == 1 {
                        if self.columns.len() <= c.col {
                            self.columns.resize(c.col + 1, Column::default());
                        }
                        let col = &mut self.columns[c.col];
                        col.auto = col.auto.max(need);
                        col.given = col.given.or(look.width.filter(|w| *w > 0.0));
                    }
                }
            }
            "table" => {
                self.busy.clear();
                self.first = self.rows.len();
            }
            _ => {}
        }
    }

    /// 表格外面的字：一段一行。
    fn loose(&mut self) {
        let mut runs = std::mem::take(&mut self.loose);
        tidy(&mut runs);
        if let Some((node, _)) = runs.first() {
            self.rows.push(Row {
                cells: vec![Cell {
                    span: (1, 1),
                    node: *node,
                    free: true,
                    runs,
                    ..Cell::default()
                }],
                ..Row::default()
            });
            self.first = self.rows.len();
        }
    }

    fn open(&mut self, m: &mut Maker, t: &Tag) {
        const ROWS: [&str; 4] = ["table", "tbody", "thead", "tfoot"];
        let count = |k: &str, most: usize| {
            let n = t.at(k).and_then(|v| v.trim().parse::<usize>().ok());
            n.unwrap_or(1).clamp(1, most)
        };
        match &*t.name {
            "br" => {
                let runs = match self.in_cell {
                    true => self.rows.last_mut().and_then(|r| r.cells.last_mut()),
                    false => None,
                };
                match runs {
                    Some(c) => new_line(&mut c.runs, true),
                    None => self.loose(),
                }
                return;
            }
            "col" => {
                let n = m.node(self.top(), t);
                let l = &m.nodes[n].look;
                for _ in 0..count("span", 1000) {
                    if self.columns.len() <= self.col {
                        self.columns.resize(self.col + 1, Column::default());
                    }
                    let c = &mut self.columns[self.col];
                    c.given = c.given.or(l.width.filter(|w| *w > 0.0));
                    c.hidden |= l.hidden;
                    self.col += 1;
                }
                return;
            }
            "input" | "hr" | "meta" | "link" | "base" | "wbr" | "img" => return,
            "table" => {
                self.loose();
                self.tables += 1;
                self.col = 0;
                self.busy.clear();
                self.first = self.rows.len();
            }
            "thead" | "tbody" | "tfoot" => self.close(m, &["table"]),
            "tr" => {
                self.close(m, &ROWS);
                let n = m.node(self.top(), t);
                let l = &m.nodes[n].look;
                self.rows.push(Row {
                    height: l.height,
                    hidden: l.hidden,
                    cells: Vec::new(),
                });
            }
            "td" | "th" => {
                self.close(m, &["tr", "table", "tbody", "thead", "tfoot"]);
                if self.stack.last().is_none_or(|s| s.0 != "tr") {
                    let row = Tag {
                        name: "tr".into(),
                        ..Tag::default()
                    };
                    self.open(m, &row);
                }
                let node = m.node(self.top(), t);
                let l = &m.nodes[node].look;
                let at = self.rows.len() - 1;
                let mut col = self.rows[at]
                    .cells
                    .last()
                    .map_or(0, |c: &Cell| c.col + c.span.0);
                while self.busy.get(col).is_some_and(|to| *to > at) {
                    col += 1;
                }
                let span = (count("colspan", 16384), count("rowspan", 65536));
                if self.busy.len() < col + span.0 {
                    self.busy.resize(col + span.0, 0);
                }
                self.busy[col..col + span.0].fill(at + span.1);
                if span.1 == 1 && self.rows[at].height.is_none() {
                    self.rows[at].height = l.height;
                }
                self.rows[at].cells.push(Cell {
                    col,
                    span,
                    node,
                    number: t.at("x:num").map(str::to_owned),
                    formula: t.at("x:fmla").map(str::to_owned),
                    text: t.at("x:str").is_some(),
                    ..Cell::default()
                });
                self.in_cell = true;
            }
            "p" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "center" | "ul"
            | "ol" => self.block(),
            _ => {}
        }
        if t.name == "a"
            && let Some(to) = t.at("href").filter(|h| !h.starts_with("javascript:"))
            && self.in_cell
            && let Some(c) = self.rows.last_mut().and_then(|r| r.cells.last_mut())
        {
            c.link = Some(to.to_owned());
        }
        let node = m.node(self.top(), t);
        self.stack.push((t.name.clone(), node));
    }

    /// 自成一段的：另起一行。
    fn block(&mut self) {
        if self.in_cell {
            if let Some(c) = self.rows.last_mut().and_then(|r| r.cells.last_mut()) {
                new_line(&mut c.runs, false);
            }
        } else {
            self.loose();
        }
    }

    fn write(mut self, m: &mut Maker, out: &mut String) {
        out.push_str("<Table>");
        let widths: Vec<f64> = self
            .columns
            .iter()
            .map(|c| c.given.unwrap_or((c.auto + 8.0).clamp(40.0, WIDEST)))
            .collect();
        for (w, c) in widths.iter().zip(&self.columns) {
            let hide = if c.hidden { " ss:Hidden=\"1\"" } else { "" };
            let _ = write!(out, "<Column ss:Width=\"{w}\"{hide}/>");
        }
        let across = self.columns.len();
        for (r, row) in std::mem::take(&mut self.rows).into_iter().enumerate() {
            let _ = write!(out, "<Row ss:Index=\"{}\"", r + 1);
            if let Some(h) = row.height {
                let _ = write!(out, " ss:Height=\"{h}\"");
            }
            if row.hidden {
                out.push_str(" ss:Hidden=\"1\"");
            }
            out.push('>');
            for mut c in row.cells {
                // 标题居中的，居在整张表的中间。
                if c.free && m.nodes[c.node].look.across == "Center" {
                    c.span.0 = across.max(1);
                }
                cell(&c, &widths, m, out);
            }
            out.push_str("</Row>");
        }
        out.push_str("</Table>");
    }
}

fn cell(c: &Cell, widths: &[f64], m: &mut Maker, out: &mut String) {
    let mut look = m.nodes[c.node].look.clone();
    if look.filler && c.runs.is_empty() {
        return;
    }
    let text: String = c.runs.iter().map(|(_, t)| t.as_str()).collect();
    let plain = text.replace('\u{a0}', " ");
    // 整格的字都一样的，写在格子的样式里。
    let one = c.runs.first().is_some_and(|(n, _)| {
        let a = &m.nodes[*n].look;
        c.runs.iter().all(|(n, _)| m.nodes[*n].look.same_face(a))
    });
    if one {
        let a = m.nodes[c.runs[0].0].look.clone();
        look = Look {
            font: a.font,
            size: a.size,
            bold: a.bold,
            italic: a.italic,
            under: a.under,
            strike: a.strike,
            shift: a.shift,
            color: a.color,
            ..look
        };
        // 居中写在里面的 `<div>`、`<p>`、`<center>` 上的。
        if look.across.is_empty() {
            look.across = a.across;
        }
    }
    let as_text = c.text || look.format.as_deref() == Some("@");
    // 写明了精确的值的，用它自己的格式；没有的照网页上写的样子来。
    let exact = c.number.as_deref().filter(|n| !n.is_empty());
    let (value, format) = if let Some(n) = exact.filter(|n| n.trim().parse::<f64>().is_ok()) {
        (Some(n.trim().to_owned()), look.format.clone())
    } else if as_text {
        (None, Some("@".to_owned()))
    } else {
        match numeric(&plain) {
            Some((v, f)) => (Some(format!("{v}")), Some(f)),
            None => (None, None),
        }
    };
    let width: f64 = (c.col..c.col + c.span.0)
        .map(|i| widths.get(i).copied().unwrap_or(54.0))
        .sum();
    let long = look.wide(&plain) + 4.0 > width;
    let wrap = plain.contains('\n') || value.is_none() && long && !look.nowrap && !c.free;
    let id = m.style(look.xml(wrap, format.as_deref()));
    let _ = write!(out, "<Cell ss:Index=\"{}\" ss:StyleID=\"s{id}\"", c.col + 1);
    for (n, k) in [(c.span.0, "Across"), (c.span.1, "Down")] {
        if n > 1 {
            let _ = write!(out, " ss:Merge{k}=\"{}\"", n - 1);
        }
    }
    if let Some(l) = &c.link {
        let _ = write!(out, " ss:HRef=\"{}\"", escape(l));
    }
    if let Some(f) = c.formula.as_deref().and_then(|f| f.strip_prefix('=')) {
        let _ = write!(out, " ss:Plain=\"{}\"", escape(f));
    }
    out.push('>');
    match value {
        Some(v) => {
            let _ = write!(out, "<Data ss:Type=\"Number\">{v}</Data>");
        }
        None if c.runs.is_empty() => {}
        None if one => {
            let _ = write!(out, "<Data ss:Type=\"String\">{}</Data>", escape(&plain));
        }
        None => {
            out.push_str("<ss:Data ss:Type=\"String\">");
            for (n, t) in &c.runs {
                let l = &m.nodes[*n].look;
                let t = escape(&t.replace('\u{a0}', " "));
                let font = l.font_xml("html").replace("html:FontName", "html:Face");
                let (mut a, mut b) = (String::new(), String::new());
                for (on, k) in [
                    (l.bold, "B"),
                    (l.italic, "I"),
                    (l.under, "U"),
                    (l.strike, "S"),
                    (l.shift > 0, "Sup"),
                    (l.shift < 0, "Sub"),
                ] {
                    if on {
                        let _ = write!(a, "<{k}>");
                        b.insert_str(0, &format!("</{k}>"));
                    }
                }
                let font = font.trim_end_matches("/>");
                let _ = write!(out, "{a}{font}>{t}</Font>{b}");
            }
            out.push_str("</ss:Data>");
        }
    }
    out.push_str("</Cell>");
}

/// 一张网页变成一张工作表；里面有表格装不下的东西时返回 `None`。
fn sheet(page: &str, m: &mut Maker, out: &mut String) -> Option<usize> {
    let mut s = Sheet {
        stack: Vec::new(),
        rows: Vec::new(),
        first: 0,
        columns: Vec::new(),
        busy: Vec::new(),
        col: 0,
        in_cell: false,
        tables: 0,
        loose: Vec::new(),
    };
    let mut fits = true;
    walk(page, |t| match t {
        Ok(t) if !fits || t.name.contains(':') => {}
        Ok(t) if !t.close => {
            // 图、表中表、控件：排成网页更像样。
            let inner = t.name == "table" && s.stack.iter().any(|(n, _)| n == "table");
            let odd = matches!(
                &*t.name,
                "img" | "svg" | "canvas" | "iframe" | "object" | "embed"
            );
            if inner || odd {
                fits = false;
                return;
            }
            s.open(m, &t);
        }
        Ok(t) => {
            if matches!(
                &*t.name,
                "p" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            ) {
                s.block();
            }
            if let Some(i) = s.stack.iter().rposition(|(n, _)| *n == t.name) {
                while s.stack.len() > i {
                    let (name, _) = s.stack.pop().unwrap_or_default();
                    s.end(m, &name);
                }
            }
        }
        Err(text) => {
            let node = s.top();
            if s.in_cell {
                if let Some(c) = s.rows.last_mut().and_then(|r| r.cells.last_mut()) {
                    append(&mut c.runs, node, text);
                }
            } else if s
                .stack
                .last()
                .is_none_or(|(n, _)| !matches!(&**n, "table" | "tbody" | "thead" | "tfoot" | "tr"))
            {
                append(&mut s.loose, node, text);
            }
        }
    });
    if !fits {
        return None;
    }
    s.close(m, &[]);
    s.loose();
    let tables = s.tables;
    s.write(m, out);
    Some(tables)
}

/// 什么样的网页当表格看。
#[derive(Debug)]
pub enum Answer {
    /// 换好了的“XML 电子表格 2003”。
    Book(String),
    /// 不合适，当网页排。
    Page,
    /// 只是个壳，表格在别的文件里，没找到：叫什么。
    Hollow(String),
}

pub fn convert(site: &Site<'_>) -> Answer {
    let page = &text_of(&site.page, &[]);
    // 每张表叫什么、在哪个文件里、有什么设置。
    let list = inside(page, "x:ExcelWorksheet");
    let one = |s: &str, name: &str| {
        let v = letters_of(inside(s, name).first()?.trim());
        (!v.is_empty()).then_some(v)
    };
    let mut m = Maker {
        rules: Vec::new(),
        nodes: vec![Node {
            parent: 0,
            own: Part::default(),
            look: Look::default(),
        }],
        known: HashMap::new(),
        styles: Vec::new(),
        ids: HashMap::new(),
    };
    let mut body = String::new();
    let mut tables = 0;
    let mut add =
        |raw: &[u8], page: &str, name: Option<String>, options: &str, near: &str| -> bool {
            m.rules.clear();
            m.known.clear();
            // 样式先后都要：引用的在前，自己写的在后。
            let mut links = Vec::new();
            walk(page, |t| {
                if let Ok(t) = t
                    && t.name == "link"
                    && t.at("rel")
                        .is_some_and(|r| r.eq_ignore_ascii_case("stylesheet"))
                    && let Some(h) = t.at("href")
                {
                    links.push(h.to_owned());
                }
            });
            for l in links {
                let at = near
                    .rsplit_once('/')
                    .map_or(l.clone(), |(d, _)| format!("{d}/{l}"));
                if let Some(css) = (site.others)(&at) {
                    rules(&text_of(&css, raw), &mut m.rules);
                }
            }
            for css in inside(page, "style") {
                rules(css, &mut m.rules);
            }
            let n = tables + 1;
            let name = name.unwrap_or_else(|| format!("Sheet{n}"));
            let _ = write!(body, "<Worksheet ss:Name=\"{}\">", escape(&name));
            let Some(count) = sheet(page, &mut m, &mut body) else {
                return false;
            };
            let _ = write!(
                body,
                "<WorksheetOptions>{options}</WorksheetOptions></Worksheet>"
            );
            tables += count;
            true
        };
    let sources: Vec<_> = list
        .iter()
        .filter_map(|s| {
            let i = find_in(s, "<x:WorksheetSource")?;
            let (t, _) = tag(&s[i + 1..])?;
            Some((one(s, "x:Name"), t.at("href")?.to_owned()))
        })
        .collect();
    if sources.is_empty() {
        let first = list.first().copied().unwrap_or("");
        let options = inside(first, "x:WorksheetOptions");
        let options = options.first().copied().unwrap_or("");
        if !add(&site.page, page, one(first, "x:Name"), options, "") {
            return Answer::Page;
        }
    } else {
        for (name, href) in sources {
            // 每张表的设置写在它自己的文件里。
            let Some(raw) = (site.others)(&href) else {
                return Answer::Hollow(percent(&href));
            };
            let text = text_of(&raw, &site.page);
            let options = inside(&text, "x:WorksheetOptions");
            let options = options.first().copied().unwrap_or("").to_owned();
            if !add(&raw, &text, name, &options, &href) {
                return Answer::Page;
            }
        }
        tables = tables.max(1);
    }
    if tables == 0 {
        return Answer::Page;
    }
    let mut out = String::from(
        "<Workbook xmlns=\"urn:schemas-microsoft-com:office:spreadsheet\" \
         xmlns:ss=\"urn:schemas-microsoft-com:office:spreadsheet\" \
         xmlns:x=\"urn:schemas-microsoft-com:office:excel\" \
         xmlns:html=\"http://www.w3.org/TR/REC-html40\"><Styles>",
    );
    for (i, s) in m.styles.iter().enumerate() {
        let _ = write!(out, "<Style ss:ID=\"s{}\">{s}</Style>", i + 1);
    }
    let _ = write!(out, "</Styles>{body}</Workbook>");
    Answer::Book(out)
}

#[cfg(test)]
mod tests {
    use super::super::super::{
        grid::{Book, Value},
        xlsx,
    };
    use super::*;

    fn book(page: &str) -> (String, Book) {
        let site = site(page.as_bytes(), Path::new("a.xls"));
        let Answer::Book(x) = convert(&site) else {
            panic!("不当表格看");
        };
        let b = super::super::bookxml::convert(&x).and_then(xlsx::read);
        (x, b.expect("读不出来"))
    }

    #[test]
    fn numbers_keep_their_look() {
        let n = numeric;
        assert_eq!(n("1,234.50"), Some((1234.5, "#,##0.00".into())));
        assert_eq!(n("-35"), Some((-35.0, "0".into())));
        assert_eq!(n("12.5%"), Some((0.125, "0.0%".into())));
        assert_eq!(n("¥1,000"), Some((1000.0, "\"¥\"#,##0".into())));
        // 编号、身份证、日期都不是数。
        for s in [
            "007",
            "440300000000000001",
            "2025-01-02",
            "1,23",
            "1.",
            "",
            "-",
        ] {
            assert_eq!(n(s), None, "{s}");
        }
        assert_eq!(number_format("\"\\#\\,\\#\\#0\\.00\""), "#,##0.00");
        assert_eq!(number_format("\\@"), "@");
        assert_eq!(number_format("\"\\0022¥\\0022\\#\""), "\"¥\"#");
    }

    #[test]
    fn styles_by_weight() {
        let mut v = Vec::new();
        rules(
            "<!-- td {color:red; mso-number-format:\"a\\;b;c\"} .t td, #x{color:blue} a:hover{} -->",
            &mut v,
        );
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].set[1].1, "\"a\\;b;c\"");
        assert_eq!((v[1].path.len(), v[1].weight), (2, (0, 1, 1)));
        assert_eq!(color("rgb(1, 2,3)").as_deref(), Some("010203"));
        assert_eq!(color("#abc").as_deref(), Some("AABBCC"));
        assert_eq!(length("1in"), Some(72.0));
    }

    #[test]
    fn a_report_becomes_a_sheet() {
        // 不收尾的标签、跨行跨列、表格外面的标题都要对。
        let (x, b) = book(
            "<style>.t{mso-number-format:\\@}</style><h3>标题</h3>\
             <table border=1><tr><td rowspan=2>甲<td colspan=2>乙\
             <tr><td class=t>007<td>1,234.50<br>元\
             <tr><td>&nbsp;<td>8<td>A<b>B</b></table>",
        );
        let words = |r: u32, c: u16| -> String {
            let t = &b.tabs[0];
            let row = t.rows.iter().find(|x| x.n == r);
            row.and_then(|x| x.cells.iter().find(|x| x.col == c))
                .map(|c| match &c.value {
                    Value::Text(p) => p.text.to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => String::new(),
                })
                .unwrap_or_default()
        };
        assert_eq!(words(0, 0), "标题");
        assert_eq!((words(1, 0), words(1, 1)), ("甲".into(), "乙".into()));
        assert_eq!(
            (words(2, 1), words(2, 2)),
            ("007".into(), "1,234.50\n元".into())
        );
        assert_eq!((words(3, 0), words(3, 2)), (String::new(), "AB".into()));
        assert!(x.contains("<Data ss:Type=\"Number\">8</Data>"));
        assert_eq!(b.tabs[0].merges.len(), 2);
    }

    #[test]
    fn mail_like_pages_have_parts() {
        let page = "MIME-Version: 1.0\r\nContent-Type: multipart/related;\r\n\tboundary=\"XX\"\r\n\r\n\
            --XX\r\nContent-Location: file:///C:/a.htm\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n\
            <x:ExcelWorksheet><x:Name>=E4=B8=80</x:Name><x:WorksheetSource HRef=3D\"a.files/s1.htm\"/></x:Excel=\r\nWorksheet>\r\n\
            --XX\r\nContent-Location: file:///C:/a.files/s1.htm\r\nContent-Transfer-Encoding: base64\r\n\r\n\
            PHRhYmxlPjx0cj48dGQ+NDI8L3RhYmxlPg==\r\n--XX--";
        let (x, b) = book(page);
        assert_eq!(b.tabs[0].name, "一");
        assert!(x.contains(">42</Data>"));
        // 引用的文件不在，要说出来。
        let alone = site(
            b"<x:ExcelWorksheet><x:WorksheetSource HRef=\"b%20c/s.htm\"/>",
            Path::new("a.xls"),
        );
        assert!(matches!(convert(&alone), Answer::Hollow(n) if n == "b c/s.htm"));
        // 里面有图的，照网页排。
        let logo = site(
            b"<table><tr><td><img src=a.png></table>",
            Path::new("a.xls"),
        );
        assert!(matches!(convert(&logo), Answer::Page));
    }
}
