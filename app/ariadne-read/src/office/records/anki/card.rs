//! 照模板把一条笔记排成一张翻开的卡片。

use std::collections::HashMap;
use std::fmt::Write;

use specular_textdoc::tex::Tex;

use super::{Kind, Note};
use crate::office::link::percent;
use crate::office::records::access::untagged;
use crate::office::xml::escape;

/// 套着套着写的条件、填空，最多多深。
const DEEPEST: u32 = 24;

/// 一份网页里要用的图片，和没能照样显示的东西。
pub struct Desk<'a> {
    find: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    files: Vec<Vec<u8>>,
    /// 用过的图片是第几个。
    known: HashMap<String, usize>,
    tex: Tex,
    sounds: usize,
    unset: usize,
}

impl<'a> Desk<'a> {
    pub fn new(find: &'a dyn Fn(&str) -> Option<Vec<u8>>) -> Desk<'a> {
        Desk {
            find,
            files: Vec::new(),
            known: HashMap::new(),
            tex: Tex::default(),
            sounds: 0,
            unset: 0,
        }
    }

    /// 这一份网页的图片。
    pub fn take(&mut self) -> Vec<Vec<u8>> {
        self.known.clear();
        std::mem::take(&mut self.files)
    }

    pub fn told(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.sounds > 0 {
            out.push(tf!("{n} 段录音或录像仅显示名称", n = self.sounds));
        }
        if self.unset > 0 {
            out.push(tf!(
                "{n} 个公式包含不支持的命令，按原文显示",
                n = self.unset
            ));
        }
        out
    }

    fn load(&self, name: &str) -> Option<Vec<u8>> {
        let name = specular_epub::unescape(name);
        (self.find)(&name).or_else(|| (self.find)(&percent(&name)))
    }

    /// 图片在网页里的地址。
    fn picture(&mut self, name: &str) -> Option<String> {
        if let Some(i) = self.known.get(name) {
            return Some(format!("p{i}"));
        }
        let b = self.load(name)?;
        let i = self.files.len();
        self.files.push(b);
        self.known.insert(name.to_owned(), i);
        Some(format!("p{i}"))
    }

    /// 样式里用到的字体和图片写进样式里。
    pub fn style(&mut self, css: &str) -> String {
        use base64::Engine as _;
        let mut out = String::new();
        let mut rest = css;
        while let Some(i) = rest.find("url(") {
            let (before, after) = rest.split_at(i + 4);
            out.push_str(before);
            let end = after.find(')').unwrap_or(after.len());
            let name = after[..end].trim().trim_matches(['"', '\'']);
            match self.load(name) {
                Some(b) => {
                    let kind = crate::office::web_kind(&b).unwrap_or("application/octet-stream");
                    let data = base64::engine::general_purpose::STANDARD.encode(b);
                    let _ = write!(out, "data:{kind};base64,{data}");
                }
                None => out.push_str(&after[..end]),
            }
            rest = &after[end..];
        }
        out.push_str(rest);
        // 样式到此为止的记号写在样式里的，会把后面的都当成正文。
        out.replace("</", "<\\/")
    }

    /// 图片、录音、公式换成能看的。
    fn dress(&mut self, html: &str) -> String {
        let html = self.formulas(html);
        let mut out = String::with_capacity(html.len());
        let mut rest = &*html;
        while let Some(i) = rest.find(['<', '[']) {
            out.push_str(&rest[..i]);
            rest = &rest[i..];
            if let Some(r) = rest.strip_prefix("[sound:")
                && let Some(end) = r.find(']')
            {
                self.sounds += 1;
                let name = specular_epub::unescape(&r[..end]);
                let _ = write!(
                    out,
                    "<span class=\"ariadne-sound\">♪ {}</span>",
                    escape(&name)
                );
                rest = &r[end + 1..];
                continue;
            }
            let end = match rest.starts_with('<') {
                true => tag(rest),
                false => 1,
            };
            let own = &rest[..end];
            match own.get(..4).is_some_and(|t| t.eq_ignore_ascii_case("<img")) {
                true => out.push_str(&self.image(own)),
                false => out.push_str(own),
            }
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }

    fn image(&mut self, tag: &str) -> String {
        let low = tag.to_ascii_lowercase();
        let Some(i) = low.find("src=").filter(|i| {
            let before = tag[..*i].chars().next_back();
            before.is_some_and(|c| c.is_whitespace() || matches!(c, '"' | '\''))
        }) else {
            return tag.to_owned();
        };
        let value = &tag[i + 4..];
        let (name, long) = match value.chars().next() {
            Some(q @ ('"' | '\'')) => {
                let end = value[1..].find(q).unwrap_or(value.len() - 1);
                (&value[1..=end], (end + 2).min(value.len()))
            }
            _ => {
                let end = value.find(|c: char| c.is_whitespace() || c == '>');
                let end = end.unwrap_or(value.len());
                (&value[..end], end)
            }
        };
        if name.starts_with("data:") {
            return tag.to_owned();
        }
        match self.picture(name) {
            Some(new) => format!("{}\"{new}\"{}", &tag[..i + 4], &value[long..]),
            None => tag.to_owned(),
        }
    }

    fn formulas(&mut self, html: &str) -> String {
        const ALL: [(&str, &str, bool); 5] = [
            ("\\(", "\\)", false),
            ("\\[", "\\]", true),
            ("[$$]", "[/$$]", true),
            ("[$]", "[/$]", false),
            ("[latex]", "[/latex]", true),
        ];
        let mut out = String::new();
        let mut rest = html;
        loop {
            let near = ALL
                .iter()
                .filter_map(|k| rest.find(k.0).map(|i| (i, k)))
                .min_by_key(|(i, k)| (*i, usize::MAX - k.0.len()));
            let Some((i, (open, close, display))) = near else {
                break;
            };
            let inner = &rest[i + open.len()..];
            let Some(end) = inner.find(close) else {
                out.push_str(&rest[..i + open.len()]);
                rest = inner;
                continue;
            };
            out.push_str(&rest[..i]);
            let src = untagged(&inner[..end]).replace('\u{a0}', " ");
            let src = src.trim();
            // 写成整篇文章的，去掉外面的说明。
            let own = src.trim_start_matches('$').trim_end_matches('$');
            let own = own
                .strip_prefix("\\begin{displaymath}")
                .and_then(|s| s.strip_suffix("\\end{displaymath}"))
                .unwrap_or(own);
            match self.tex.convert(own, *display) {
                Some(m) => out.push_str(&m),
                None => {
                    self.unset += 1;
                    let _ = write!(out, "<code>{}</code>", escape(src));
                }
            }
            rest = &inner[end + close.len()..];
        }
        out.push_str(rest);
        out
    }
}

/// 从 `<` 到它的 `>`，引号里的 `>` 不算。
fn tag(s: &str) -> usize {
    let mut quote = None;
    for (i, b) in s.bytes().enumerate().skip(1) {
        match (quote, b) {
            (None, b'>') => return i + 1,
            (None, b'"' | b'\'') => quote = Some(b),
            (Some(q), b) if q == b => quote = None,
            _ => {}
        }
    }
    // 引号不成对的，照最近的 `>` 算；没有的就只是一个小于号。
    s.find('>').map_or(1, |i| i + 1)
}

/// 只要字。
pub fn plain(html: &str) -> String {
    let html = cloze(html, 0, &|_, inner, _| inner.to_owned());
    untagged(&html).trim().to_owned()
}

/// 有没有东西：图片也算。
fn some(html: &str) -> bool {
    !untagged(html).trim().is_empty() || html.contains("<img")
}

struct Fill<'a> {
    kind: &'a Kind,
    note: &'a Note,
    deck: &'a str,
    form: &'a str,
    /// 翻过来之后才有的正面。
    front: Option<&'a str>,
}

/// 一条笔记翻开后的样子。
pub fn set(kind: &Kind, note: &Note, deck: &str, desk: &mut Desk<'_>) -> String {
    let form = kind.forms.iter().find(|f| f.0 == note.form);
    // 填空的只有一种卡片，几个空各出一张。
    let form = form.or(kind.forms.first()).filter(|f| !f.2[0].is_empty());
    let made = form.map(|(_, name, [front, back])| {
        let mut f = Fill {
            kind,
            note,
            deck,
            form: name,
            front: None,
        };
        let one = f.fill(front, 0);
        f.front = Some(&one);
        let two = f.fill(back, 0);
        // 反面自己写了正面的（用记号，或者把正面的字段又写了一遍），只要反面。
        let whole = names(back).contains(&"FrontSide")
            || !two.is_empty() && names(front).iter().all(|n| names(back).contains(n));
        match whole {
            true => two,
            false => format!("{one}<hr>{two}"),
        }
    });
    if let Some(html) = made.filter(|h| some(&visible(h))) {
        return desk.dress(&html);
    }
    // 没有模板，或者内容全靠脚本写出来的：一个字段一行。
    let mut out = String::new();
    for (i, v) in note.fields.iter().enumerate().filter(|f| some(f.1)) {
        let name = kind.fields.get(i).map_or("", String::as_str);
        let v = cloze(v, 0, &shown);
        let _ = write!(
            out,
            "<div class=\"ariadne-field\"><b>{}</b>{v}</div>",
            escape(name)
        );
    }
    desk.dress(&out)
}

/// 去掉脚本和样式之后剩下的。
fn visible(html: &str) -> String {
    let mut out = html.to_owned();
    for name in ["script", "style"] {
        while let Some(i) = out.find(&format!("<{name}")) {
            let close = format!("</{name}>");
            let end = out[i..].find(&close).map(|n| i + n + close.len());
            out.replace_range(i..end.unwrap_or(out.len()), "");
        }
    }
    out
}

/// 模板里用到的字段。
fn names(form: &str) -> Vec<&str> {
    let inner = form.split("{{").skip(1).filter_map(|s| s.split_once("}}"));
    inner
        .map(|(s, _)| s.trim())
        .filter(|s| !s.starts_with(['#', '^', '/', '!']))
        .map(|s| s.rsplit(':').next().unwrap_or(s).trim())
        .collect()
}

impl Fill<'_> {
    fn field(&self, name: &str) -> Option<String> {
        if let Some(i) = self.kind.fields.iter().position(|f| f == name) {
            return Some(self.note.fields.get(i).cloned().unwrap_or_default());
        }
        let leaf = self.deck.rsplit("::").next().unwrap_or("");
        Some(match name {
            "FrontSide" => self.front?.to_owned(),
            "Tags" => escape(&self.note.tags),
            "Type" => escape(&self.kind.name),
            "Deck" => escape(self.deck),
            "Subdeck" => escape(leaf),
            "Card" => escape(self.form),
            "CardFlag" => String::new(),
            _ => return None,
        })
    }

    fn holds(&self, name: &str) -> bool {
        // 几号空有没有：全都给看，所以都算有。
        let number = name
            .strip_prefix('c')
            .is_some_and(|n| n.parse::<u32>().is_ok());
        match self.field(name) {
            Some(v) => some(&v),
            None => number && self.kind.cloze,
        }
    }

    fn fill(&self, form: &str, deep: u32) -> String {
        let mut out = String::new();
        let mut rest = form;
        while let Some(i) = rest.find("{{") {
            out.push_str(&rest[..i]);
            let Some(end) = rest[i..].find("}}") else {
                rest = &rest[i..];
                break;
            };
            let what = rest[i + 2..i + end].trim();
            rest = &rest[i + end + 2..];
            let head = what.chars().next().unwrap_or(' ');
            if matches!(head, '#' | '^') {
                let name = what[1..].trim();
                let (inner, after) = within(rest, name);
                rest = after;
                if deep < DEEPEST && self.holds(name) == (head == '#') {
                    out.push_str(&self.fill(inner, deep + 1));
                }
                continue;
            }
            if matches!(head, '/' | '!' | '=') {
                continue;
            }
            let mut parts = what.rsplit(':');
            let name = parts.next().unwrap_or("").trim();
            let Some(mut v) = self.field(name) else {
                // 软件自己也会说没有这个字段。
                if !name.is_empty() {
                    let _ = write!(out, "{{{{{}}}}}", escape(what));
                }
                continue;
            };
            for filter in parts {
                v = match filter.trim() {
                    "cloze" | "cloze-only" => cloze(&v, 0, &shown),
                    // 要人写的答案，只在反面有。
                    "type" if self.front.is_none() => String::new(),
                    "type" => cloze(&v, 0, &shown),
                    "text" => escape(&untagged(&v)),
                    "furigana" => ruby(&v, &|base, top| {
                        format!("<ruby>{base}<rt>{top}</rt></ruby>")
                    }),
                    "kanji" => ruby(&v, &|base, _| base.to_owned()),
                    "kana" => ruby(&v, &|_, top| top.to_owned()),
                    f if f.starts_with("tts ") => String::new(),
                    _ => v,
                };
            }
            out.push_str(&v);
        }
        out.push_str(rest);
        out
    }
}

/// `{{#名字}}` 到和它一对的 `{{/名字}}` 之间，和后面剩下的。
fn within<'a>(s: &'a str, name: &str) -> (&'a str, &'a str) {
    let (mut open, mut at) = (1, 0);
    while let Some(i) = s[at..].find("{{") {
        let from = at + i;
        let Some(end) = s[from..].find("}}") else {
            break;
        };
        let what = s[from + 2..from + end].trim();
        at = from + end + 2;
        if what.get(1..).is_some_and(|n| n.trim() == name) {
            open += match what.as_bytes()[0] {
                b'#' | b'^' => 1,
                b'/' => -1,
                _ => 0,
            };
        }
        if open == 0 {
            return (&s[..from], &s[at..]);
        }
    }
    (s, "")
}

fn shown(_: u32, inner: &str, _: &str) -> String {
    // 盖住图片一部分的填空：里面写的是位置，图片本来就整张给看。
    match inner.starts_with("image-occlusion:") {
        true => String::new(),
        false => format!("<span class=\"cloze\">{inner}</span>"),
    }
}

/// `{{c1::答案::提示}}`，可以套着写。`with` 拿到几号、答案、提示。
fn cloze(s: &str, deep: u32, with: &dyn Fn(u32, &str, &str) -> String) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("{{c") {
        let digits = rest[i + 3..].bytes().take_while(u8::is_ascii_digit).count();
        let number = rest[i + 3..i + 3 + digits].parse::<u32>().ok();
        let after = &rest[i + 3 + digits..];
        let (Some(n), Some(inner), true) = (number, after.strip_prefix("::"), deep < DEEPEST)
        else {
            out.push_str(&rest[..i + 3]);
            rest = &rest[i + 3..];
            continue;
        };
        // 找和它一对的收尾。
        let (mut open, mut at) = (1, 0);
        let end = loop {
            let next = ["{{c", "}}"].map(|k| inner[at..].find(k));
            match next {
                [Some(a), Some(b)] if a < b => (open, at) = (open + 1, at + a + 3),
                [_, Some(b)] => {
                    open -= 1;
                    if open == 0 {
                        break Some(at + b);
                    }
                    at += b + 2;
                }
                _ => break None,
            }
        };
        let Some(end) = end else {
            out.push_str(&rest[..i + 3]);
            rest = &rest[i + 3..];
            continue;
        };
        out.push_str(&rest[..i]);
        let own = cloze(&inner[..end], deep + 1, with);
        let (answer, hint) = own.rsplit_once("::").unwrap_or((&own, ""));
        out.push_str(&with(n, answer, hint));
        rest = &inner[end + 2..];
    }
    out.push_str(rest);
    out
}

/// ` 漢字[かんじ]` 这样注在后面的读音。
fn ruby(s: &str, with: &dyn Fn(&str, &str) -> String) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        let end = rest[i..].find(']').map(|n| i + n);
        let (Some(end), false) = (end, rest[i..].starts_with("[sound:")) else {
            let next = end.map_or(rest.len(), |e| e + 1);
            out.push_str(&rest[..next]);
            rest = &rest[next..];
            continue;
        };
        let from = rest[..i].rfind([' ', '>', '\u{a0}']);
        let from = from.map_or(0, |f| {
            f + rest[f..].chars().next().map_or(1, char::len_utf8)
        });
        // 隔开用的空格不要。
        out.push_str(rest[..from].strip_suffix(' ').unwrap_or(&rest[..from]));
        out.push_str(&with(&rest[from..i], &rest[i + 1..end]));
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
pub fn parts() -> [String; 4] {
    let top = |b: &str, t: &str| format!("({b}|{t})");
    [
        ruby(
            " \u{65e5}\u{672c}\u{8a9e}[\u{306b}\u{307b}\u{3093}\u{3054}]\u{3092} <b>\u{8a71}[\u{306f}\u{306a}]\u{3059}",
            &top,
        ),
        ruby("[sound:a.mp3] \u{72ac}[\u{3044}\u{306c}]", &top),
        cloze("a {{c1::b {{c2::c::h}}}} {{c3:x}} {{c4::", 0, &|n, a, h| {
            format!("<{n}:{a}:{h}>")
        }),
        plain("x<br>{{c1::y::z}} &amp;"),
    ]
}
