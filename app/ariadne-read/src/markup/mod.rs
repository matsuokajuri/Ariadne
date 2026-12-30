//! 写着记号的文字：reStructuredText、AsciiDoc、Org、Textile、MediaWiki、POD、手册页、LyX、LaTeX。
//!
//! 各自换成网页的写法，和 Markdown 走同一条路排版：图片读旁边的文件，代码着色，公式交给 Edge，
//! 网上的东西一概不取。认不得的写法照原文写出来，并且说有几处。

mod adoc;
pub(crate) mod latex;
mod lyx;
mod man;
mod org;
mod pod;
mod rst;
mod table;
mod textile;
mod wiki;

use std::path::Path;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::text_dec::{open_page, page_of};
use specular_decode::{Format, Result, Session};
use specular_textdoc::TextFile;
use specular_textdoc::markdown::{Formulas, Writer};
use specular_textdoc::tex::Tex;

use crate::{markdown, plain, remarks};

/// 引进来的文件最多多大、总共读几个。
const PIECE: u64 = 8 << 20;
const PIECES: usize = 200;
/// 一层套一层的，套得再深就不往下认了。
const DEEPEST: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Rst,
    Adoc,
    Org,
    Textile,
    Wiki,
    Pod,
    Man,
    Lyx,
    Latex,
}

impl Kind {
    pub fn of(ext: &str) -> Option<Kind> {
        Some(match ext {
            "rst" | "rest" => Kind::Rst,
            "adoc" | "asciidoc" | "adc" => Kind::Adoc,
            "org" => Kind::Org,
            "textile" => Kind::Textile,
            "wiki" | "mediawiki" => Kind::Wiki,
            "pod" => Kind::Pod,
            "lyx" => Kind::Lyx,
            "tex" | "ltx" | "latex" => Kind::Latex,
            "man" | "mdoc" | "roff" | "troff" | "nroff" => Kind::Man,
            // 手册的第几节：1、3p、3pm。
            _ if ext.len() <= 5
                && ext.starts_with(|c: char| ('1'..='9').contains(&c))
                && ext[1..].chars().all(|c| c.is_ascii_lowercase()) =>
            {
                Kind::Man
            }
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Rst => "reStructuredText",
            Kind::Adoc => "AsciiDoc",
            Kind::Org => "Org",
            Kind::Textile => "Textile",
            Kind::Wiki => "MediaWiki",
            Kind::Pod => "POD",
            Kind::Man => "man",
            Kind::Lyx => "LyX",
            Kind::Latex => "LaTeX",
        }
    }
}

/// 不是文字的返回 `None`。
pub fn open(source: &Arc<Source>, kind: Kind) -> Option<Result<Arc<dyn Session>>> {
    let file = plain::source_file(source, false).ok()?;
    if kind == Kind::Man && !man::is(&file.head_text(1 << 16)) {
        return None;
    }
    let text = file.head_text(usize::MAX);
    if kind == Kind::Latex && !latex::is(&text) {
        return None;
    }
    // 公式先当作排得了；没有 Edge 时再照原文写一遍。
    let made = page(source, kind, &text, Formulas::MathMl);
    let (page, told) = match made {
        Ok(m) => m,
        Err(e) => return Some(Err(e)),
    };
    let formulas = page.formulas;
    if let Some(s) = markdown::set(page, source, Format::Markdown) {
        return Some(Ok(add(source, s, told)));
    }
    let own = if formulas > 0 {
        self::page(source, kind, &text, Formulas::Source)
    } else {
        self::page(source, kind, &text, Formulas::MathMl)
    };
    let shown = own.and_then(|(page, _)| open_page(Arc::clone(source), file, &page, kind.name()));
    Some(shown.map(|s| add(source, s, told)))
}

fn add(source: &Arc<Source>, s: Arc<dyn Session>, told: Vec<String>) -> Arc<dyn Session> {
    let mut all = remarks::of(&*s);
    all.extend(told);
    remarks::put(source, all);
    s
}

type Made = (specular_decode::text_dec::Page, Vec<String>);

fn page(source: &Arc<Source>, kind: Kind, text: &str, how: Formulas) -> Result<Made> {
    let told = std::cell::Cell::new((0, 0, 0));
    let left = std::cell::Cell::new(PIECES);
    let near = |rel: &str| -> Option<String> {
        left.set(left.get().checked_sub(1)?);
        beside(source.path(), rel)
    };
    let there = |rel: &str| {
        !rel.contains([':', '\0'])
            && (source.path().parent()).is_some_and(|p| p.join(rel).is_file())
    };
    let page = page_of(source, &|load| {
        let mut tex = Tex::default();
        // 论文里的插图多半是 PDF、EPS：照屏幕上够清楚的大小画成图。
        let load = |rel: &str| drawn(source.path(), rel).or_else(|| load(rel));
        let mut desk = Desk {
            w: Writer::new(&load, how, &mut tex),
            near: &near,
            there: &there,
            raw: 0,
            lost: 0,
            odd: 0,
        };
        let body = body(kind, text, &mut desk);
        told.set((desk.raw, desk.lost, desk.odd));
        desk.w.rendered(&body)
    })?;
    let (raw, lost, odd) = told.get();
    let mut out = Vec::new();
    if raw > 0 {
        out.push(tf!("{n} 处内容使用了不支持的写法，按原文显示", n = raw));
    }
    if lost > 0 {
        out.push(tf!("{n} 个引入的文件未找到，内容未显示", n = lost));
    }
    if odd > 0 {
        out.push(tf!("{n} 种命令不受支持，仅显示其中的文字", n = odd));
    }
    Ok((page, out))
}

fn body(kind: Kind, text: &str, desk: &mut Desk) -> String {
    let text = text.trim_start_matches('\u{feff}');
    match kind {
        Kind::Rst => rst::write(text, desk),
        Kind::Adoc => adoc::write(text, desk),
        Kind::Org => org::write(text, desk),
        Kind::Textile => textile::write(text, desk),
        Kind::Wiki => wiki::write(text, desk),
        Kind::Pod => pod::write(text, desk),
        Kind::Man => man::write(text, desk),
        Kind::Lyx => lyx::write(text, desk),
        Kind::Latex => latex::write(text, desk),
    }
}

/// 文档旁边的一份文字；别的盘、别的电脑上的不读。
pub(crate) fn beside(own: &Path, rel: &str) -> Option<String> {
    if rel.is_empty() || rel.contains([':', '\0']) || rel.starts_with(['/', '\\']) {
        return None;
    }
    let path = own.parent().filter(|_| own.is_file())?.join(rel);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > PIECE {
        return None;
    }
    let b = std::fs::read(&path).ok()?;
    let file = TextFile::open(Arc::new(b), false, &|| false).ok()?;
    Some(file.head_text(usize::MAX))
}

/// 文档旁边的一幅 PDF、EPS、AI 的头一页，画成 PNG；别的格式返回 `None`。
fn drawn(own: &Path, rel: &str) -> Option<Vec<u8>> {
    let ext = crate::extension(Path::new(rel));
    if !matches!(&*ext, "pdf" | "eps" | "ps" | "epsi" | "ai") || rel.contains([':', '\0']) {
        return None;
    }
    let path = own.parent().filter(|_| own.is_file())?.join(rel);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 64 << 20 {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let p = crate::pixels::fitted(
        &path.file_name()?.to_string_lossy(),
        &bytes,
        (1400.0, 1000.0),
    )?;
    crate::office::draw::png(&p)
}

/// 写一份文档要用的。
struct Desk<'a> {
    w: Writer<'a>,
    near: &'a dyn Fn(&str) -> Option<String>,
    /// 旁边有没有这份文件。
    there: &'a dyn Fn(&str) -> bool,
    /// 照原文写出来的有几处。
    raw: usize,
    /// 引用的文件，几个没有找到。
    lost: usize,
    /// 认不得的命令有几种，只写出其中的字。
    odd: usize,
}

impl Desk<'_> {
    /// 认不得的，照原文写。
    fn as_is(&mut self, text: &str, out: &mut String) {
        self.raw += 1;
        self.w.code("", text.trim_end(), out);
    }

    /// 去 `url` 的一段；`words` 是写好的。
    fn link(&self, url: &str, words: &str, out: &mut String) {
        let end = self.w.link(url, out);
        out.push_str(words);
        out.push_str(end);
    }

    /// 开一个记号；`attrs` 里不认识的、不安全的去掉，写得不成样子的全不要。
    fn open(&mut self, tag: &str, attrs: &str, out: &mut String) {
        let mut own = String::new();
        self.w.html(&format!("<{tag} {attrs}>"), &mut own);
        let fits = own.starts_with(&format!("<{tag}")) && own.matches('<').count() == 1;
        if fits {
            out.push_str(&own);
        } else {
            out.push_str(&format!("<{tag}>"));
        }
    }

    /// 引进来的一份文字。
    fn piece(&mut self, rel: &str) -> Option<String> {
        let text = (self.near)(rel);
        self.lost += usize::from(text.is_none());
        text
    }
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

fn blank(l: &str) -> bool {
    l.trim().is_empty()
}

/// 制表符换成空格，去掉行尾的空白。
fn lines(text: &str, tab: usize) -> Vec<String> {
    text.lines()
        .map(|l| {
            let l = l.trim_end();
            if !l.contains('\t') {
                return l.to_owned();
            }
            let mut out = String::with_capacity(l.len() + 16);
            let mut col = 0;
            for c in l.chars() {
                if c == '\t' {
                    let n = tab - col % tab;
                    out.extend(std::iter::repeat_n(' ', n));
                    col += n;
                } else {
                    out.push(c);
                    col += 1;
                }
            }
            out
        })
        .collect()
}

fn refs(all: &[String]) -> Vec<&str> {
    all.iter().map(String::as_str).collect()
}

/// 去掉这几行共有的缩进，和前后的空行。
fn flush<'t>(l: &[&'t str]) -> Vec<&'t str> {
    let least = l.iter().filter(|l| !blank(l)).map(|l| indent(l)).min();
    let least = least.unwrap_or(0);
    let mut out: Vec<&str> = l.iter().map(|l| l.get(least..).unwrap_or("")).collect();
    while out.last().is_some_and(|l| blank(l)) {
        out.pop();
    }
    let lead = out.iter().take_while(|l| blank(l)).count();
    out.drain(..lead);
    out
}

/// 从 `from` 起缩进不少于 `least` 的几行（夹着的空行也算），和后面从哪一行接着读。
fn under<'t>(l: &[&'t str], from: usize, least: usize) -> (Vec<&'t str>, usize) {
    let mut end = from;
    let mut last = from;
    while end < l.len() {
        if !blank(l[end]) {
            if indent(l[end]) < least {
                break;
            }
            last = end + 1;
        }
        end += 1;
    }
    (l[from..last].to_vec(), last)
}

/// 只有一段的，用不着段落的上下空。
fn tight(body: &str) -> &str {
    let one = body
        .strip_prefix("<p>")
        .and_then(|b| b.split_once("</p>\n"));
    match one {
        Some((first, "")) => first,
        _ => body,
    }
}

/// 列表里的一项：头一段不空行，后面的照旧。
fn item(body: &str, out: &mut String) {
    let one = body
        .strip_prefix("<p>")
        .and_then(|b| b.split_once("</p>\n"));
    match one {
        Some((first, rest)) if !rest.contains("<p>") => {
            out.push_str(first);
            out.push('\n');
            out.push_str(rest);
        }
        _ => out.push_str(body),
    }
}

/// 提示框：`style` 是 note、tip、important、warning、caution 里的一种。
fn alert(style: &str, title: &str, body: &str, out: &mut String) {
    out.push_str(&format!(
        "<div class=\"alert {style}\"><p class=\"alert {style}\">{title}</p>\n{body}</div>\n"
    ));
}

/// 从开头起的一个网址有多长；后面跟着的标点不算。
fn url_at(s: &str) -> Option<usize> {
    let known = ["https://", "http://", "ftp://", "mailto:"];
    let head = known
        .iter()
        .find(|k| s.get(..k.len()).is_some_and(|h| h.eq_ignore_ascii_case(k)))?;
    let stop = |c: char| c.is_whitespace() || "<>\"`{}|\\^".contains(c) || c > '\u{2fff}';
    let mut end = s.find(stop).unwrap_or(s.len());
    loop {
        let url = &s[..end];
        let Some(last) = url.chars().next_back() else {
            break;
        };
        let open = |a: char, b: char| url.matches(a).count() < url.matches(b).count();
        let loose = match last {
            ')' => open('(', ')'),
            ']' => open('[', ']'),
            c => ".,;:!?'*_".contains(c),
        };
        if !loose {
            break;
        }
        end -= last.len_utf8();
    }
    (end > head.len()).then_some(end)
}

/// 等宽字体里占几格。
fn columns(s: &str) -> usize {
    s.chars().map(|c| if c >= '\u{1100}' { 2 } else { 1 }).sum()
}

/// 列表用什么数。
fn ordered(kind: char, start: u32) -> String {
    let style = match kind {
        'a' => " style=\"list-style-type:lower-alpha\"",
        'A' => " style=\"list-style-type:upper-alpha\"",
        'i' => " style=\"list-style-type:lower-roman\"",
        'I' => " style=\"list-style-type:upper-roman\"",
        _ => "",
    };
    let start = match start {
        1 => String::new(),
        n => format!(" start=\"{n}\""),
    };
    format!("<ol{start}{style}>")
}

/// 罗马数字是几。
fn roman(s: &str) -> Option<u32> {
    let one = |c: char| {
        Some(match c.to_ascii_lowercase() {
            'i' => 1,
            'v' => 5,
            'x' => 10,
            'l' => 50,
            'c' => 100,
            'd' => 500,
            'm' => 1000,
            _ => return None,
        })
    };
    let all: Vec<u32> = s.chars().map(one).collect::<Option<_>>()?;
    let mut sum = 0i64;
    for (i, v) in all.iter().enumerate() {
        let less = all.get(i + 1).is_some_and(|n| n > v);
        sum += if less { -i64::from(*v) } else { i64::from(*v) };
    }
    u32::try_from(sum).ok().filter(|n| (1..5000).contains(n))
}

#[cfg(test)]
mod tests;
