//! Markdown to XHTML: the CommonMark blocks (ATX and setext headings, paragraphs, block
//! quotes, ordered and bullet lists, fenced and indented code, thematic breaks) and inlines
//! (emphasis, strong, code spans, links, images, autolinks, hard breaks, backslash escapes,
//! entities), with GitHub's tables, strikethrough, task lists, footnotes, alerts and
//! `:emoji:`, what other writers added to it (`==mark==`, `++inserted++`, `H~2~O`, `x^2^`,
//! `[TOC]`, definition lists, `[[links]]` to pages), and
//! formulas (`$…$`, `$$…$$`, `\(…\)`, `\[…\]`, ```` ```math ````; [`crate::tex`]).
//!
//! Links are shown, never followed: their text is underlined. Images load only from local
//! paths relative to the file, through the caller; anything on the network shows its
//! description instead. Raw HTML is laid out too, as far as it shows something ([`crate::html`]).

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, OnceLock};

use specular_epub::{HtmlSection, html_escape as esc, unescape};

pub use crate::html::base64;
use crate::html::{Raw, Role, Tag, Until, block_start, end_of, raw_at, role};
use crate::tex::Tex;

/// Pictures a document may load.
pub const MAX_PICTURES: usize = 256;

/// How formulas are written into the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Formulas {
    /// As they are in the file, for a layout that cannot set them.
    #[default]
    Source,
    MathMl,
}

/// The XHTML of a Markdown document.
#[derive(Clone, Debug, Default)]
pub struct Rendered {
    pub section: HtmlSection,
    /// (name under `images/`, bytes) of the pictures loaded.
    pub pictures: Vec<(String, Vec<u8>)>,
    /// The first heading, as a title.
    pub title: Option<String>,
    /// Pictures left out: on the network, missing or not a picture.
    pub missing_pictures: usize,
    /// Formulas, and those of them with something in it that is not known: shown as they
    /// are in the file.
    pub formulas: usize,
    pub unset_formulas: usize,
}

/// The style sheet for rendered Markdown.
pub const CSS: &str = "body{line-height:1.45}\n\
h1,h2{border-bottom:1px solid #ccc;padding-bottom:0.2em}\n\
pre{background:#f3f3f3;padding:0.5em;white-space:pre-wrap}\n\
code{background:#f3f3f3}\n\
blockquote{margin-left:1em;padding-left:0.8em;border-left:3px solid #ccc;color:#555}\n\
table{margin:0.8em 0;border-collapse:collapse}\n\
td,th{border:1px solid #bbb;padding:0.2em 0.5em}\n\
dt{margin-top:0.6em}\n\
p.toc{margin:0.15em 0}\n\
u.link{color:#1a5fb4}\n\
a.link{color:#1a5fb4;text-decoration:underline}\n\
summary{font-weight:600}\n\
.tex{display:block;margin:0.8em 0;text-align:center}\n\
sup.fn{font-size:75%;line-height:1}\n\
div.fn{font-size:90%}\n\
div.alert{margin:1em 0;padding:0.1em 0 0.1em 0.9em;border-left:4px solid #0969da}\n\
div.tip{border-left-color:#1a7f37}\n\
div.important{border-left-color:#8250df}\n\
div.warning{border-left-color:#bf8700}\n\
div.caution{border-left-color:#cf222e}\n\
p.alert{font-weight:600;color:#0969da}\n\
p.tip{color:#1a7f37}\n\
p.important{color:#8250df}\n\
p.warning{color:#9a6700}\n\
p.caution{color:#cf222e}\n\
p.missing,span.missing{color:#777;font-style:italic}\n";

/// Colours code: its XHTML, given the language a block of it names; `None` where that is not
/// known.
pub type Painter = fn(&str, &str) -> Option<String>;

static PAINTER: OnceLock<Painter> = OnceLock::new();

/// Sets the [`Painter`] of code; the first one stays.
pub fn use_painter(p: Painter) {
    let _ = PAINTER.set(p);
}

/// The XHTML of `code` in the language `lang`: coloured, where that can be done.
pub fn painted(lang: &str, code: &str) -> String {
    // `{.python}`, `js{1,3}`, `rust,ignore`, `py title=x`.
    let name = lang.trim_start_matches(['{', '.', ' ']);
    let name = name.split([' ', '{', '}', ',', ':']).next().unwrap_or("");
    let paint = PAINTER.get().filter(|_| !name.is_empty());
    paint
        .and_then(|p| p(name, code))
        .unwrap_or_else(|| esc(code))
}

/// The emoji of a name between colons.
fn emoji(name: &str) -> Option<&'static str> {
    static ALL: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        let lines = include_str!("emoji.txt").lines();
        lines
            .filter_map(|l| l.split_once(' '))
            .flat_map(|(e, names)| names.split(' ').map(move |n| (n, e)))
            .collect()
    });
    ALL.get(name).copied()
}

/// Loads a picture by the path the document gives (relative to it); `None` when it cannot.
pub type PictureLoader<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

struct Ctx<'a> {
    refs: HashMap<String, (String, Option<String>)>,
    load: PictureLoader<'a>,
    pictures: Vec<(String, Vec<u8>)>,
    by_src: HashMap<String, Option<String>>,
    missing: usize,
    /// Bytes still to be searched for end tags that are not there.
    budget: usize,
    notes: HashMap<String, Note<'a>>,
    /// The footnotes in the order they are first referred to.
    order: Vec<String>,
    how: Formulas,
    tex: &'a mut Tex,
    formulas: usize,
    unset: usize,
}

/// A footnote.
struct Note<'a> {
    lines: Vec<&'a str>,
    number: usize,
    calls: usize,
}

/// Whether there may be a formula in `text`. (Where there is none, how they are written
/// makes no difference.)
pub fn may_have_formulas(text: &str) -> bool {
    ["$", "\\(", "\\[", "```math", "~~~math", "<math"]
        .iter()
        .any(|m| text.contains(m))
}

/// Converts `text` to XHTML; `load` reads pictures by their (relative) paths.
pub fn to_xhtml(text: &str, load: PictureLoader) -> Rendered {
    let mut r = convert(text, load, Formulas::Source, &mut Tex::default());
    r.section.body = lead_home(&r.section.body, &r.section.headings);
    r
}

/// [`to_xhtml`] with the formulas written as `how` says; `tex` holds the macros they share.
/// [`lead_home`] is still to be called, once the document is whole.
pub fn convert(text: &str, load: PictureLoader, how: Formulas, tex: &mut Tex) -> Rendered {
    let lines: Vec<&str> = text
        .trim_start_matches('\u{feff}')
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut ctx = Ctx::new(load, how, tex);
    let (facts, used) = front_matter(&lines);
    let lines = collect_refs(&lines[used..], &mut ctx.refs, &mut ctx.notes);
    let mut body = String::with_capacity(text.len() * 5 / 4);
    body.push_str(&facts);
    blocks(&lines, &mut ctx, &mut body, 0);
    footnotes(&mut ctx, &mut body);
    ctx.rendered(&body, false)
}

/// [`convert`] for a piece of HTML.
pub fn convert_html(text: &str, load: PictureLoader, how: Formulas, tex: &mut Tex) -> Rendered {
    let mut ctx = Ctx::new(load, how, tex);
    let mut body = String::with_capacity(text.len());
    ctx.html(text, &mut body);
    ctx.rendered(&body, false)
}

/// Writes a document in another markup language: the caller makes the XHTML of its words,
/// and leaves here what takes more than that.
pub struct Writer<'a>(Ctx<'a>);

impl<'a> Writer<'a> {
    pub fn new(load: PictureLoader<'a>, how: Formulas, tex: &'a mut Tex) -> Writer<'a> {
        Writer(Ctx::new(load, how, tex))
    }

    /// The picture at `src`, or `alt` when it cannot be shown; `attrs` is markup.
    pub fn image(&mut self, src: &str, alt: &str, attrs: &str, out: &mut String) {
        self.0.image(src, alt, attrs, out);
    }

    /// A formula in TeX.
    pub fn formula(&mut self, tex: &str, display: bool, out: &mut String) {
        self.0.formula(tex, display, out);
    }

    /// HTML the document holds.
    pub fn html(&mut self, raw: &str, out: &mut String) {
        self.0.html(raw, out);
    }

    /// Code, in colours where its language is known.
    pub fn code(&self, lang: &str, code: &str, out: &mut String) {
        let shown = match lang {
            "mermaid" => esc(code),
            _ => painted(lang, code),
        };
        let class = match lang {
            "" => String::new(),
            _ => format!(" class=\"language-{}\"", esc(lang)),
        };
        out.push_str(&format!("<pre><code{class}>{shown}</code></pre>\n"));
    }

    /// Starts a link to `url`, or to the place `#name` marked by [`anchor`]; how it ends.
    pub fn link(&self, url: &str, out: &mut String) -> &'static str {
        open_link(url, out)
    }

    /// The document with the well-formed `body`: its headings listed, its links to its own
    /// places led there.
    pub fn rendered(self, body: &str) -> Rendered {
        let mut r = self.0.rendered(body, true);
        r.section.body = lead_home(&r.section.body, &r.section.headings);
        r
    }
}

/// Marks a place of the document that links lead to as `#name`.
pub fn anchor(name: &str) -> String {
    format!("<a id=\"u-{}\"></a>", esc(name))
}

/// What a site's generator reads at the start of a document (YAML between `---`, TOML
/// between `+++`), as a table of names and values; and how many lines that was.
fn front_matter(lines: &[&str]) -> (String, usize) {
    let none = (String::new(), 0);
    let mark = match lines.first().map(|l| l.trim_end()) {
        Some(m @ ("---" | "+++")) => m,
        _ => return none,
    };
    let ends = |l: &&str| l.trim_end() == mark || mark == "---" && l.trim_end() == "...";
    let Some(n) = lines[1..].iter().take(500).position(ends) else {
        return none;
    };
    let sep = if mark == "---" { ':' } else { '=' };
    // (name, value and the lines under it)
    let mut rows: Vec<(&str, Vec<&str>)> = Vec::new();
    for l in &lines[1..=n] {
        let name = (l.split_once(sep))
            .filter(|(k, _)| !k.is_empty() && !k.starts_with([' ', '\t', '-', '#', '[']))
            .filter(|(_, v)| sep == '=' || v.is_empty() || v.starts_with([' ', '\t']));
        match (name, rows.last_mut()) {
            (Some((k, v)), _) => rows.push((k.trim(), vec![v.trim()])),
            (None, _) if l.trim().is_empty() || l.starts_with('#') => {}
            (None, Some(row)) => row.1.push(l.trim()),
            // No such thing after all: a line, and text under it.
            (None, None) => return none,
        }
    }
    if rows.is_empty() {
        return none;
    }
    let mut out = String::from("<table class=\"front\">");
    for (k, v) in rows {
        let bare = |v: &&str| {
            let v = v.strip_prefix("- ").unwrap_or(v);
            let quoted = |q| v.strip_prefix(q).and_then(|v| v.strip_suffix(q));
            esc(quoted('"').or_else(|| quoted('\'')).unwrap_or(v))
        };
        let lines: Vec<String> = v.iter().filter(|v| !v.is_empty()).map(bare).collect();
        out.push_str(&format!(
            "<tr><td><b>{}</b></td><td>{}</td></tr>\n",
            esc(k),
            lines.join("<br/>")
        ));
    }
    out.push_str("</table>\n");
    (out, n + 2)
}

/// Writes the footnotes under a line; the ones nothing refers to come last.
fn footnotes(ctx: &mut Ctx, out: &mut String) {
    if ctx.notes.is_empty() {
        return;
    }
    let mut left: Vec<String> = Vec::new();
    let mut i = 0;
    out.push_str("<hr/>\n<div class=\"fn\"><ol>\n");
    loop {
        // A note may refer to more of them.
        if i == ctx.order.len() {
            if left.is_empty() {
                left = ctx
                    .notes
                    .iter()
                    .filter(|n| n.1.number == 0)
                    .map(|n| n.0.clone())
                    .collect();
                left.sort();
                left.reverse();
            }
            let Some(id) = left.pop() else { break };
            if ctx.notes.get(&id).is_some_and(|n| n.number == 0) {
                ctx.refer(&id);
            } else {
                continue;
            }
        }
        let id = ctx.order[i].clone();
        i += 1;
        let Some(note) = ctx.notes.get(&id) else {
            continue;
        };
        let (lines, n, called) = (note.lines.clone(), note.number, note.calls > 0);
        out.push_str(&format!("<li id=\"fn-{n}\">"));
        blocks(&lines, ctx, out, 1);
        if called {
            // On the last line of the note, if that is one of text.
            let back = format!(" <a class=\"link\" href=\"#fnref-{n}\">↩</a>");
            let at = out.strip_suffix("</p>\n").map_or(out.len(), str::len);
            out.insert_str(at, &back);
        }
        out.push_str("</li>\n");
    }
    out.push_str("</ol></div>\n");
}

/// What a footnote's definition starts with: its name and the rest of the line.
fn note_start(l: &str) -> Option<(&str, &str)> {
    let rest = l
        .trim_start()
        .strip_prefix("[^")
        .filter(|_| indent(l) < 4)?;
    let (id, text) = rest.split_once("]:")?;
    let fine =
        !id.is_empty() && !id.contains(|c: char| c.is_whitespace() || matches!(c, '[' | ']'));
    fine.then_some((id, text))
}

/// Link reference definitions (`[id]: url "title"`) and footnotes (`[^id]: text`) taken
/// out of the lines.
fn collect_refs<'a>(
    lines: &[&'a str],
    refs: &mut HashMap<String, (String, Option<String>)>,
    notes: &mut HashMap<String, Note<'a>>,
) -> Vec<&'a str> {
    let mut out = Vec::with_capacity(lines.len());
    let mut fence: Option<(char, usize)> = None;
    let mut next = 0;
    let used_names = OnceCell::new();
    while let Some(&l) = lines.get(next) {
        next += 1;
        if let Some(f) = fence_open(l) {
            fence = match fence {
                Some((c, n)) if f.0 == c && f.1 >= n && f.2.trim().is_empty() => None,
                None => Some((f.0, f.1)),
                other => other,
            };
            out.push(l);
            continue;
        }
        if fence.is_none()
            && let Some((id, text)) = note_start(l)
        {
            let mut own = vec![text.trim_start()];
            // The rest of its paragraph, and what is indented under it.
            while let Some(&l) = lines.get(next) {
                if l.trim().is_empty() {
                    let blanks = lines[next..]
                        .iter()
                        .take_while(|l| l.trim().is_empty())
                        .count();
                    let after = lines.get(next + blanks);
                    if after.is_none_or(|l| indent(l) < 2) {
                        break;
                    }
                    own.push("");
                    next += blanks;
                    continue;
                }
                if indent(l) < 2
                    && (own.last().is_none_or(|l| l.trim().is_empty())
                        || starts_block(l)
                        || note_start(l).is_some())
                {
                    break;
                }
                own.push(dedent(l, 4));
                next += 1;
            }
            let note = Note {
                lines: own,
                number: 0,
                calls: 0,
            };
            notes.entry(id.to_lowercase()).or_insert(note);
            continue;
        }
        if fence.is_none()
            && let Some((id, url, used)) = definition(&lines[next - 1..])
        {
            // `[Note]: soon`: more likely words than a link nobody uses.
            let address = url.is_empty() || url.contains(['/', '.', '#', ':', '@', '?']);
            if address || used_names.get_or_init(|| names_used(lines)).contains(id) {
                refs.entry(id.to_lowercase())
                    .or_insert((url.to_owned(), None));
                next += used - 1;
                continue;
            }
        }
        out.push(l);
    }
    out
}

/// What stands in brackets anywhere, but where it is defined.
fn names_used<'a>(lines: &[&'a str]) -> HashSet<&'a str> {
    let mut out = HashSet::new();
    for l in lines {
        let mut last = 0;
        for (i, _) in l.match_indices(']') {
            if let Some(from) = l[last..i].rfind('[').map(|f| last + f)
                && !l[i + 1..].starts_with(':')
            {
                out.insert(&l[from + 1..i]);
            }
            last = i;
        }
    }
    out
}

/// A link reference definition at the start of `lines`: its name, the address and how many
/// lines it takes. Its title goes unused, but what is no title makes it a line of text:
/// `[Note]: please install Python first`.
fn definition<'a>(lines: &[&'a str]) -> Option<(&'a str, &'a str, usize)> {
    let l = lines.first().filter(|l| indent(l) < 4)?;
    let (id, def) = l.trim_start().strip_prefix('[')?.split_once("]:")?;
    if id.trim().is_empty() || id.contains('[') {
        return None;
    }
    let mut used = 1;
    let mut def = def.trim();
    let next = |n: usize| lines.get(n).map_or("", |l| l.trim());
    if def.is_empty() {
        // On a line of its own, if it is one.
        def = next(1);
        used = 2;
        if def.contains(char::is_whitespace) || !def.contains(['/', '.', '#']) {
            return None;
        }
    }
    let (url, rest) = match def.strip_prefix('<') {
        Some(d) => d.split_once('>')?,
        None => {
            let end = def.find(char::is_whitespace).unwrap_or(def.len());
            def.split_at(end)
        }
    };
    let title = |t: &str| {
        let ends = [('"', '"'), ('\'', '\''), ('(', ')')];
        t.len() > 1
            && ends
                .iter()
                .any(|(a, b)| t.starts_with(*a) && t.ends_with(*b))
    };
    let rest_is_title = title(rest.trim()) && rest.starts_with(char::is_whitespace);
    if !rest.trim().is_empty() && !rest_is_title {
        return None;
    }
    if rest.trim().is_empty() && title(next(used)) && indent(lines[used]) > 0 {
        used += 1;
    }
    Some((id, url, used))
}

fn indent(l: &str) -> usize {
    let mut n = 0;
    for c in l.chars() {
        match c {
            ' ' => n += 1,
            '\t' => n += 4 - n % 4,
            _ => break,
        }
    }
    n
}

/// `l` with up to `n` columns of indentation removed.
fn dedent(l: &str, n: usize) -> &str {
    let mut col = 0;
    for (i, c) in l.char_indices() {
        if col >= n {
            return &l[i..];
        }
        match c {
            ' ' => col += 1,
            '\t' => col += 4 - col % 4,
            _ => return &l[i..],
        }
    }
    ""
}

/// A code fence: its character, length and info string.
fn fence_open(l: &str) -> Option<(char, usize, &str)> {
    if indent(l) >= 4 {
        return None;
    }
    let t = l.trim_start();
    let c = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = t.chars().take_while(|&x| x == c).count();
    if n < 3 {
        return None;
    }
    let info = &t[n..];
    if c == '`' && info.contains('`') {
        return None;
    }
    Some((c, n, info.trim()))
}

/// What follows the three colons or more of a line that starts with them.
fn colons(l: &str) -> Option<&str> {
    let t = l.trim_start();
    (indent(l) < 4 && t.starts_with(":::")).then(|| t.trim_start_matches(':').trim())
}

fn atx(l: &str) -> Option<(u32, &str)> {
    if indent(l) >= 4 {
        return None;
    }
    let t = l.trim_start();
    let n = t.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&n) {
        return None;
    }
    let rest = &t[n..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut text = rest.trim();
    // Closing hashes.
    let stripped = text.trim_end_matches('#');
    if stripped.is_empty() || stripped.ends_with([' ', '\t']) {
        text = stripped.trim_end();
    }
    Some((n as u32, text))
}

fn thematic(l: &str) -> bool {
    if indent(l) >= 4 {
        return false;
    }
    let t: String = l.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3
        && (t.chars().all(|c| c == '-')
            || t.chars().all(|c| c == '*')
            || t.chars().all(|c| c == '_'))
}

/// A list item marker: (ordered start number, marker char, content column, rest).
fn list_marker(l: &str) -> Option<(Option<u64>, char, usize, &str)> {
    let ind = indent(l);
    if ind >= 4 {
        return None;
    }
    let t = l.trim_start();
    let lead = l.len() - t.len();
    let (num, mark, mlen) =
        if let Some(c) = t.chars().next().filter(|c| matches!(c, '-' | '*' | '+')) {
            (None, c, 1)
        } else {
            let digits = t.chars().take_while(char::is_ascii_digit).count();
            if digits == 0 || digits > 9 {
                return None;
            }
            let c = t[digits..]
                .chars()
                .next()
                .filter(|c| *c == '.' || *c == ')')?;
            (t[..digits].parse().ok(), c, digits + 1)
        };
    let after = &t[mlen..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let pad = indent(after).clamp(1, 4);
    let pad = if after.trim().is_empty() { 1 } else { pad };
    let _ = lead;
    Some((num, mark, ind + mlen + pad, dedent(after, pad)))
}

/// A table delimiter row: the alignment of each column.
fn table_delims(l: &str) -> Option<Vec<&'static str>> {
    let t = l.trim().trim_start_matches('|').trim_end_matches('|');
    if !t.contains('-') {
        return None;
    }
    let mut out = Vec::new();
    for cell in t.split('|') {
        let c = cell.trim();
        if c.is_empty() || !c.trim_matches(':').chars().all(|x| x == '-') || !c.contains('-') {
            return None;
        }
        out.push(match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) => "center",
            (false, true) => "right",
            _ => "left",
        });
    }
    Some(out)
}

/// The alignments of a table whose header row and delimiter row start `lines`.
fn table_start(lines: &[&str]) -> Option<Vec<&'static str>> {
    let l = lines.first().filter(|l| l.contains('|'))?;
    let aligns = table_delims(lines.get(1)?)?;
    (table_cells(l).len() == aligns.len()).then_some(aligns)
}

fn table_cells(l: &str) -> Vec<String> {
    let t = l.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t
        .strip_suffix('|')
        .filter(|s| !s.ends_with('\\'))
        .unwrap_or(t);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut code = false;
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '`' => {
                code = !code;
                cur.push(c);
            }
            '|' if !code => cells.push(std::mem::take(&mut cur).trim().to_owned()),
            _ => cur.push(c),
        }
    }
    cells.push(cur.trim().to_owned());
    cells
}

/// Whether a line opens a formula that has the lines to itself.
fn opens_formula(l: &str) -> bool {
    let t = l.trim();
    indent(l) < 4
        && t.strip_prefix("$$")
            .is_some_and(|r| !r.contains("$$") || r.len() > 2 && r.ends_with("$$"))
}

/// The formula that starts at the first of `lines`, and how many lines it takes.
fn formula_block(lines: &[&str]) -> Option<(String, usize)> {
    let first = lines.first().filter(|l| opens_formula(l))?;
    let first = first.trim().strip_prefix("$$")?;
    if let Some(all) = first.strip_suffix("$$") {
        return (!all.trim().is_empty()).then(|| (all.to_owned(), 1));
    }
    let mut out = first.to_owned();
    for (i, l) in lines.iter().enumerate().skip(1) {
        out.push('\n');
        if let Some((end, after)) = l.split_once("$$") {
            out.push_str(end);
            // Its number, or more words: not a block of its own.
            return after.trim().is_empty().then_some((out, i + 1));
        }
        out.push_str(l);
        if out.len() > 128 << 10 {
            break;
        }
    }
    None
}

/// A formula at the start of `s` (which follows `before`): what is in it, whether it goes
/// on a line of its own, and its length with the signs around it.
fn formula_at(s: &str, before: Option<char>) -> Option<(&str, bool, usize)> {
    // As far as the end is looked for.
    let near = |r: &'_ str, end: &str| {
        let mut to = r.len().min(16 << 10);
        while !r.is_char_boundary(to) {
            to -= 1;
        }
        r[..to].find(end)
    };
    if let Some(r) = s.strip_prefix("$$") {
        let e = near(r, "$$").filter(|&e| !r[..e].trim().is_empty())?;
        return Some((&r[..e], true, e + 4));
    }
    if let Some(r) = s.strip_prefix("$`") {
        let e = near(r, "`$").filter(|&e| e > 0)?;
        return Some((&r[..e], false, e + 4));
    }
    if let Some(r) = s.strip_prefix('$') {
        // Not a price or a variable: no space inside, no letter or digit outside.
        if before.is_some_and(|c| c.is_ascii_alphanumeric()) || r.starts_with(char::is_whitespace) {
            return None;
        }
        let mut from = 0;
        let e = loop {
            let e = from + near(&r[from..], "$")?;
            // `\$` is a sign in it.
            let slashes = r[..e].bytes().rev().take_while(|&b| b == b'\\').count();
            if slashes % 2 == 0 {
                break e;
            }
            from = e + 1;
        };
        let fine = !r[..e].ends_with(char::is_whitespace)
            && e > 0
            && !r[e + 1..].starts_with(|c: char| c.is_ascii_alphanumeric());
        return fine.then_some((&r[..e], false, e + 2));
    }
    // Brackets may also just be escaped: only with something of a formula inside.
    let (r, end, own_line) = match s.strip_prefix("\\[") {
        Some(r) => (r, "\\]", true),
        None => (s.strip_prefix("\\(")?, "\\)", false),
    };
    let e = near(r, end)?;
    is_tex(&r[..e]).then_some((&r[..e], own_line, e + 4))
}

/// Whether `s` has something that only a formula would.
fn is_tex(s: &str) -> bool {
    s.contains(['^', '_', '=', '{'])
        || s.split('\\')
            .skip(1)
            .any(|c| c.starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// The kind of an alert (GitHub's `[!NOTE]`, and Obsidian's with a title of its own) from
/// the first line of a block quote: the style it gets and its title.
fn alert(l: &str) -> Option<(&'static str, String)> {
    let (kind, rest) = l.trim().strip_prefix("[!")?.split_once(']')?;
    if kind.is_empty() || !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let kind = kind.to_ascii_lowercase();
    let style = match kind.as_str() {
        "tip" | "hint" | "success" | "check" | "done" => "tip",
        "important" | "example" => "important",
        "warning" | "attention" | "question" | "help" | "faq" => "warning",
        "caution" | "danger" | "error" | "bug" | "failure" | "fail" | "missing" => "caution",
        _ => "note",
    };
    let own = rest.trim_start_matches(['+', '-']).trim();
    let title = if own.is_empty() {
        kind[..1].to_ascii_uppercase() + &kind[1..]
    } else {
        own.to_owned()
    };
    Some((style, title))
}

fn starts_block(l: &str) -> bool {
    atx(l).is_some()
        || opens_formula(l)
        || thematic(l)
        || fence_open(l).is_some()
        || colons(l) == Some("mermaid")
        || (indent(l) < 4 && (l.trim_start().starts_with('>') || block_start(l, false).is_some()))
        || list_marker(l)
            .is_some_and(|(n, _, _, rest)| !rest.trim().is_empty() && n.is_none_or(|n| n == 1))
}

/// Writes the blocks of `lines` to `out`.
fn blocks(lines: &[&str], ctx: &mut Ctx, out: &mut String, depth: usize) {
    if depth > 32 {
        // Nested past reason: the rest as text.
        out.push_str("<pre>");
        out.push_str(&esc(&lines.join("\n")));
        out.push_str("</pre>");
        return;
    }
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if l.trim().is_empty() {
            i += 1;
            continue;
        }
        // Fenced code.
        if let Some((c, n, info)) = fence_open(l) {
            let ind = indent(l);
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() {
                if let Some((c2, n2, rest)) = fence_open(lines[i])
                    && c2 == c
                    && n2 >= n
                    && rest.is_empty()
                {
                    i += 1;
                    break;
                }
                code.push(dedent(lines[i], ind));
                i += 1;
            }
            let lang = info.split_whitespace().next().unwrap_or("");
            if lang == "math" {
                ctx.formula(&code.join("\n"), true, out);
                continue;
            }
            out.push_str("<pre>");
            if !lang.is_empty() {
                out.push_str(&format!("<code class=\"language-{}\">", esc(lang)));
            } else {
                out.push_str("<code>");
            }
            out.push_str(&painted(info, &code.join("\n")));
            out.push_str("</code></pre>\n");
            continue;
        }
        // A chart between colons, as the wikis of Azure DevOps have it.
        if colons(l) == Some("mermaid") {
            let inside = &lines[i + 1..];
            let n = inside.iter().position(|l| colons(l) == Some(""));
            let n = n.unwrap_or(inside.len());
            out.push_str("<pre><code class=\"language-mermaid\">");
            out.push_str(&esc(&inside[..n].join("\n")));
            out.push_str("</code></pre>\n");
            i += n + 2;
            continue;
        }
        // Indented code.
        if indent(l) >= 4 {
            let mut code = Vec::new();
            while i < lines.len() && (indent(lines[i]) >= 4 || lines[i].trim().is_empty()) {
                code.push(dedent(lines[i], 4));
                i += 1;
            }
            while code.last().is_some_and(|l| l.trim().is_empty()) {
                code.pop();
            }
            out.push_str("<pre><code>");
            out.push_str(&esc(&code.join("\n")));
            out.push_str("</code></pre>\n");
            continue;
        }
        if let Some((tex, n)) = formula_block(&lines[i..]) {
            ctx.formula(&tex, true, out);
            i += n;
            continue;
        }
        if let Some((level, text)) = atx(l) {
            heading(level, text, ctx, out);
            i += 1;
            continue;
        }
        // Raw HTML, up to its end tag or a blank line.
        if let Some(until) = block_start(l, true) {
            let start = i;
            while i < lines.len() {
                let last = until.met(lines[i]);
                i += usize::from(!last || until != Until::Blank);
                if last {
                    break;
                }
            }
            ctx.html(&lines[start..i].join("\n"), out);
            out.push('\n');
            continue;
        }
        if thematic(l) {
            out.push_str("<hr/>\n");
            i += 1;
            continue;
        }
        // Block quote: its lines without the markers (lazy continuation lines included).
        if l.trim_start().starts_with('>') {
            let mut inner = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim_start();
                if let Some(r) = t.strip_prefix('>') {
                    inner.push(r.strip_prefix(' ').unwrap_or(r));
                } else if !t.is_empty()
                    && !inner.last().is_none_or(|l: &&str| l.trim().is_empty())
                    && !starts_block(lines[i])
                {
                    inner.push(lines[i]);
                } else {
                    break;
                }
                i += 1;
            }
            if let Some((style, title)) = inner.first().and_then(|l| alert(l)) {
                out.push_str(&format!(
                    "<div class=\"alert {style}\"><p class=\"alert {style}\">"
                ));
                inline(&title, ctx, out);
                out.push_str("</p>\n");
                blocks(&inner[1..], ctx, out, depth + 1);
                out.push_str("</div>\n");
                continue;
            }
            out.push_str("<blockquote>");
            blocks(&inner, ctx, out, depth + 1);
            out.push_str("</blockquote>\n");
            continue;
        }
        // Lists.
        if let Some((num, mark, _, _)) = list_marker(l) {
            i = list(lines, i, num, mark, ctx, out, depth);
            continue;
        }
        // A table: a header row and a delimiter row.
        if let Some(aligns) = table_start(&lines[i..]) {
            out.push_str("<table><tr>");
            for (c, a) in table_cells(l).iter().zip(&aligns) {
                out.push_str(&format!("<th style=\"text-align:{a}\">"));
                inline(c, ctx, out);
                out.push_str("</th>");
            }
            out.push_str("</tr>\n");
            i += 2;
            while i < lines.len() && !lines[i].trim().is_empty() && !starts_block(lines[i]) {
                let cells = table_cells(lines[i]);
                out.push_str("<tr>");
                for (k, a) in aligns.iter().enumerate() {
                    out.push_str(&format!("<td style=\"text-align:{a}\">"));
                    if let Some(c) = cells.get(k) {
                        inline(c, ctx, out);
                    }
                    out.push_str("</td>");
                }
                out.push_str("</tr>\n");
                i += 1;
            }
            out.push_str("</table>\n");
            continue;
        }
        if is_toc(l) && lines.get(i + 1).is_none_or(|l| l.trim().is_empty()) {
            out.push_str(TOC);
            i += 1;
            continue;
        }
        if let Some(end) = definitions(lines, i, ctx, out, depth) {
            i = end;
            continue;
        }
        // A paragraph, or a setext heading.
        let mut para = vec![l.trim_start()];
        i += 1;
        let mut setext = None;
        while i < lines.len() {
            let n = lines[i];
            if n.trim().is_empty() {
                break;
            }
            let t = n.trim();
            if indent(n) < 4
                && !t.is_empty()
                && (t.chars().all(|c| c == '=') || (t.chars().all(|c| c == '-')))
            {
                setext = Some(if t.starts_with('=') { 1 } else { 2 });
                i += 1;
                break;
            }
            if starts_block(n) || table_start(&lines[i..]).is_some() {
                break;
            }
            para.push(n.trim_start());
            i += 1;
        }
        let text = para.join("\n");
        match setext {
            Some(level) => heading(level, text.trim(), ctx, out),
            None => {
                out.push_str("<p>");
                inline(text.trim_end(), ctx, out);
                out.push_str("</p>\n");
            }
        }
    }
}

/// Where the list of the headings goes; no document writes this itself.
pub const TOC: &str = "<div class=\"toc\"></div>\n";

fn is_toc(l: &str) -> bool {
    let l = l.trim();
    ["[toc]", "[[toc]]", "[[_toc_]]"]
        .iter()
        .any(|t| l.eq_ignore_ascii_case(t))
}

/// The list of the headings, each a link to its own.
fn contents(headings: &[(String, String, u32)]) -> String {
    let least = headings.iter().map(|h| h.2).min().unwrap_or(0);
    let mut out = String::new();
    for (text, id, depth) in headings {
        out.push_str(&format!(
            "<p class=\"toc\" style=\"margin-left:{}em\"><a class=\"link\" href=\"#{id}\">{}</a></p>\n",
            (depth - least) * 2,
            esc(text)
        ));
    }
    out
}

/// What a line that says what the one before it means begins with (`: `), taken off, and how
/// far in its text begins.
fn defines(l: &str) -> Option<(&str, usize)> {
    let rest = l.trim_start().strip_prefix(':').filter(|_| indent(l) < 4)?;
    let gap = indent(rest);
    (gap > 0 && !rest.trim().is_empty()).then(|| (rest.trim_start(), indent(l) + 1 + gap.min(4)))
}

/// Terms with what they mean, from line `i` on; the line after them.
fn definitions(
    lines: &[&str],
    mut i: usize,
    ctx: &mut Ctx,
    out: &mut String,
    depth: usize,
) -> Option<usize> {
    // The line of the first meaning, right after the term or with a blank one between.
    let after = |i: usize| {
        let term = lines.get(i)?;
        if term.trim().is_empty() || starts_block(term) || defines(term).is_some() {
            return None;
        }
        let at = i + 1 + usize::from(lines.get(i + 1)?.trim().is_empty());
        defines(lines.get(at)?).map(|_| at)
    };
    let mut at = after(i)?;
    out.push_str("<dl>");
    loop {
        out.push_str("<dt>");
        inline(lines[i].trim(), ctx, out);
        out.push_str("</dt>\n");
        i = at;
        while let Some((first, col)) = lines.get(i).and_then(|l| defines(l)) {
            let mut own = vec![first];
            i += 1;
            while let Some(l) = lines.get(i) {
                let blank = l.trim().is_empty();
                let goes_on = if blank {
                    lines
                        .get(i + 1)
                        .is_some_and(|l| indent(l) >= 2 && !l.trim().is_empty())
                } else {
                    indent(l) >= 2
                        || !own.last().is_none_or(|l| l.trim().is_empty())
                            && defines(l).is_none()
                            && !starts_block(l)
                };
                if !goes_on {
                    break;
                }
                own.push(if blank { "" } else { dedent(l, col) });
                i += 1;
            }
            let mut body = String::new();
            blocks(&own, ctx, &mut body, depth + 1);
            out.push_str("<dd>");
            out.push_str(&tight(&body));
            out.push_str("</dd>\n");
            // Another meaning may stand apart.
            if lines.get(i).is_some_and(|l| l.trim().is_empty())
                && lines.get(i + 1).is_some_and(|l| defines(l).is_some())
            {
                i += 1;
            }
        }
        let mut next = i;
        while lines.get(next).is_some_and(|l| l.trim().is_empty()) {
            next += 1;
        }
        let Some(first) = after(next) else { break };
        (i, at) = (next, first);
    }
    out.push_str("</dl>\n");
    Some(i)
}

/// `body` with what its first paragraph says standing by itself, as in a list whose items
/// have no blank lines between them.
fn tight(body: &str) -> String {
    let parts = body
        .strip_prefix("<p>")
        .and_then(|b| b.split_once("</p>\n"));
    match parts {
        Some((first, rest)) => format!("{first}{rest}"),
        None => body.to_owned(),
    }
}

fn heading(level: u32, text: &str, ctx: &mut Ctx, out: &mut String) {
    out.push_str(&format!("<h{level}>"));
    inline(text, ctx, out);
    out.push_str(&format!("</h{level}>\n"));
}

/// The headings of `body`, however they were written, given `id`s and listed for the
/// contents: (text, `id`, depth).
fn number_headings(body: &str) -> (String, Vec<(String, String, u32)>) {
    let mut out = String::with_capacity(body.len() + 64);
    let mut list: Vec<(String, String, u32)> = Vec::new();
    // The heading being read: its number, level and where its text starts.
    let mut open: Option<(usize, u32, usize)> = None;
    let mut done = |open: &mut Option<(usize, u32, usize)>, end: usize| {
        if let Some((n, level, start)) = open.take() {
            let text = heading_text(&body[start..end]);
            if !text.is_empty() {
                list.push((text, format!("h{n}"), level - 1));
            }
        }
    };
    let (mut count, mut from, mut at) = (0, 0, 0);
    while let Some(p) = body[at..].find('<').map(|p| at + p) {
        at = p + 1;
        let tag = &body.as_bytes()[at..];
        match *tag {
            [b'h', l @ b'1'..=b'6', b' ' | b'>' | b'/', ..] => {
                done(&mut open, p);
                let after = at + 2;
                let start = body[after..]
                    .find('>')
                    .map_or(body.len(), |e| after + e + 1);
                out.push_str(&body[from..after]);
                out.push_str(&format!(" id=\"h{count}\""));
                (from, at) = (after, start);
                open = Some((count, u32::from(l - b'0'), start));
                count += 1;
            }
            [b'/', b'h', b'1'..=b'6', ..] => done(&mut open, p),
            _ => {}
        }
    }
    done(&mut open, body.len());
    out.push_str(&body[from..]);
    (out, list)
}

/// Starts a link to `url`; how it ends.
fn open_link(url: &str, out: &mut String) -> &'static str {
    match followed(url) {
        Some(to) => {
            out.push_str(&format!("<a class=\"link\" href=\"{to}\">"));
            "</a>"
        }
        None => {
            out.push_str("<u class=\"link\">");
            "</u>"
        }
    }
}

/// What the address of a file next to the document starts with in the `href` of a link to it.
pub const BESIDE: &str = "beside:";

/// The `href` a link gets: a web or mail address, a place in this document, or a file on this
/// computer. Scripts and other schemes get none.
fn followed(url: &str) -> Option<String> {
    let url: String = url.chars().filter(|c| !c.is_control()).collect();
    let url = url.trim();
    if let Some(to) = url.strip_prefix('#') {
        return (!to.is_empty()).then(|| format!("#u-{}", esc(&unquoted(to))));
    }
    let lower = url.to_ascii_lowercase();
    let web = ["http://", "https://", "mailto:"];
    let to = esc(&url.replace(' ', "%20"));
    if web.iter().any(|s| lower.starts_with(s)) || lower.starts_with("file:") {
        return Some(to);
    }
    // One letter before the colon is a drive.
    if lower.as_bytes().get(1) == Some(&b':') && lower.starts_with(|c: char| c.is_ascii_lowercase())
    {
        return Some(format!("file:///{}", to.replace('\\', "/")));
    }
    let before = url.split(['/', '\\', '#', '?']).next().unwrap_or("");
    (!url.is_empty() && !before.contains(':')).then(|| format!("{BESIDE}{to}"))
}

/// `%E6%B9%96` as written.
fn unquoted(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let two = s.get(i + 1..i + 3).filter(|_| b[i] == b'%');
        match two.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(c) => {
                out.push(c);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// The name the usual sites give a heading.
fn slug(heading: &str) -> String {
    let kept = |c: &char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    let s = heading.trim().chars().filter(kept);
    let s = s.map(|c| if c == ' ' { '-' } else { c });
    s.flat_map(char::to_lowercase).collect()
}

/// Points the links to places of this document at their headings; those that lead nowhere are
/// links no more.
pub fn lead_home(body: &str, headings: &[(String, String, u32)]) -> String {
    const TO: &str = " href=\"#u-";
    if !body.contains(TO) {
        return body.to_owned();
    }
    let mut ids: HashMap<String, &str> = HashMap::new();
    let mut times: HashMap<String, usize> = HashMap::new();
    for (text, id, _) in headings {
        let s = slug(&unescape(text));
        let n = times.entry(s.clone()).or_default();
        let own = if *n > 0 { format!("{s}-{n}") } else { s };
        *n += 1;
        ids.entry(own).or_insert(id);
    }
    let own: HashSet<&str> = (body.split(" id=\"u-").skip(1))
        .filter_map(|s| s.split('"').next())
        .collect();
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some((before, after)) = rest.split_once(TO) {
        out.push_str(before);
        let (to, after) = after.split_once('"').unwrap_or((after, ""));
        if own.contains(to) {
            out.push_str(&format!("{TO}{to}\""));
        } else if let Some(id) = ids.get(&slug(&unescape(to))) {
            out.push_str(&format!(" href=\"#{id}\""));
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// What a heading says; one made of pictures goes by their descriptions.
fn heading_text(h: &str) -> String {
    // Formulas by what was written, notes not at all.
    let mut plain = String::new();
    let mut rest = h;
    while let Some(i) = rest
        .find("<span data-tex=\"")
        .or_else(|| rest.find("<sup class=\"fn\""))
    {
        let (tag, after) = rest[i..].split_at(5);
        plain.push_str(&rest[..i]);
        let (own, end) = if tag == "<span" {
            (after.split('"').nth(1).unwrap_or(""), "</span>")
        } else {
            ("", "</sup>")
        };
        plain.push_str(own);
        rest = after.split_once(end).map_or("", |a| a.1);
    }
    plain.push_str(rest);
    let h = plain.as_str();
    let plain = strip_tags(&h.replace("<br/>", " "));
    let text = if plain.is_empty() {
        let alts = h
            .split(" alt=\"")
            .skip(1)
            .filter_map(|a| a.split('"').next());
        strip_tags(&alts.collect::<Vec<_>>().join(" "))
    } else {
        plain
    };
    text.chars().take(300).collect()
}

/// A list starting at line `i`: its items, each parsed as blocks. Returns the line after it.
fn list(
    lines: &[&str],
    mut i: usize,
    num: Option<u64>,
    mark: char,
    ctx: &mut Ctx,
    out: &mut String,
    depth: usize,
) -> usize {
    let ordered = num.is_some();
    match num {
        Some(1) | None => out.push_str(if ordered { "<ol>" } else { "<ul>" }),
        Some(n) => out.push_str(&format!("<ol start=\"{n}\">")),
    }
    let mut loose = false;
    let mut items: Vec<Vec<&str>> = Vec::new();
    while i < lines.len() {
        let Some((n2, m2, col, first)) = list_marker(lines[i]) else {
            break;
        };
        if n2.is_some() != ordered || m2 != mark {
            break;
        }
        let mut item = vec![first];
        i += 1;
        let mut blank = false;
        while i < lines.len() {
            let l = lines[i];
            if l.trim().is_empty() {
                blank = true;
                item.push("");
                i += 1;
                continue;
            }
            if indent(l) >= col {
                if blank {
                    loose = true;
                }
                item.push(dedent(l, col));
                blank = false;
                i += 1;
                continue;
            }
            // A lazy continuation of the item's paragraph.
            if !blank && !starts_block(l) && list_marker(l).is_none() {
                item.push(l.trim_start());
                i += 1;
                continue;
            }
            break;
        }
        while item.last().is_some_and(|l| l.trim().is_empty()) {
            item.pop();
        }
        items.push(item);
        // A blank line, then another item: the list is loose.
        if blank
            && list_marker(lines.get(i).copied().unwrap_or(""))
                .is_some_and(|(n, m, _, _)| n.is_some() == ordered && m == mark)
        {
            loose = true;
        }
    }
    for item in items {
        out.push_str("<li>");
        let (check, item) = task(item);
        let mark = check.map_or("", |done| if done { "☑ " } else { "☐ " });
        let simple = !loose
            && item
                .iter()
                .all(|l| !l.trim().is_empty() && !starts_block(l) && indent(l) < 4)
            && (0..item.len()).all(|i| table_start(&item[i..]).is_none());
        if simple {
            out.push_str(mark);
            inline(item.join("\n").trim(), ctx, out);
        } else {
            let mut body = String::new();
            blocks(&item, ctx, &mut body, depth + 1);
            if !loose {
                body = tight(&body);
            }
            // The box stands in the line of the words.
            let words = body.strip_prefix("<p>").filter(|_| !mark.is_empty());
            match words {
                Some(rest) => out.push_str(&format!("<p>{mark}{rest}")),
                None => out.push_str(&format!("{mark}{body}")),
            }
        }
        out.push_str("</li>\n");
    }
    out.push_str(if ordered { "</ol>\n" } else { "</ul>\n" });
    i
}

/// A task list item's box (`[ ]`, `[x]`) taken off its first line.
fn task(mut item: Vec<&str>) -> (Option<bool>, Vec<&str>) {
    let Some(first) = item.first().copied() else {
        return (None, item);
    };
    for (pat, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
        if let Some(rest) = first.strip_prefix(pat) {
            item[0] = rest;
            return (Some(done), item);
        }
    }
    (None, item)
}

/// The text of rendered inline markup (headings for the contents).
fn strip_tags(h: &str) -> String {
    let mut out = String::with_capacity(h.len());
    let mut tag = false;
    for c in h.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    unescape(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// An entity at the start of `s` (after `&`): its text and length.
fn entity(s: &str) -> Option<(String, usize)> {
    let end = s.find(';').filter(|&e| e > 0 && e <= 32)?;
    let whole = format!("&{}", &s[..=end]);
    Some((unescape(&whole), end + 1)).filter(|(t, _)| *t != whole)
}

fn is_remote(src: &str) -> bool {
    let lower = src.to_ascii_lowercase();
    lower.starts_with("//")
        || lower.split_once(':').is_some_and(|(scheme, _)| {
            scheme.len() > 1
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
        })
}

impl<'a> Ctx<'a> {
    fn new(load: PictureLoader<'a>, how: Formulas, tex: &'a mut Tex) -> Ctx<'a> {
        Ctx {
            refs: HashMap::new(),
            load,
            pictures: Vec::new(),
            by_src: HashMap::new(),
            missing: 0,
            budget: 64 << 20,
            notes: HashMap::new(),
            order: Vec::new(),
            how,
            tex,
            formulas: 0,
            unset: 0,
        }
    }

    /// The document whose body was written. With `below`, a list of contents leaves out the
    /// headings before it: the document's own title.
    fn rendered(self, body: &str, below: bool) -> Rendered {
        let (mut body, headings) = number_headings(body);
        while let Some(at) = body.find(TOC) {
            let shown = |h: &(String, String, u32)| {
                let its = format!(" id=\"{}\"", h.1);
                !below || !body[..at].contains(&its)
            };
            let from = headings.iter().take_while(|h| !shown(h)).count();
            let list = contents(&headings[from..]);
            body.replace_range(at..at + TOC.len(), &list);
        }
        Rendered {
            title: headings.first().map(|h| h.0.clone()),
            section: HtmlSection { body, headings },
            pictures: self.pictures,
            missing_pictures: self.missing,
            formulas: self.formulas,
            unset_formulas: self.unset,
        }
    }

    /// Counts a reference to footnote `id`: its number, and how many there were before.
    fn refer(&mut self, id: &str) -> Option<(usize, usize)> {
        let note = self.notes.get_mut(id)?;
        if note.number == 0 {
            self.order.push(id.to_owned());
            note.number = self.order.len();
        }
        Some((note.number, note.calls))
    }

    /// Writes a formula; one that cannot be set as it is in the file.
    fn formula(&mut self, tex: &str, display: bool, out: &mut String) {
        let made = self.tex.convert(tex, display);
        if made.as_deref() == Some("") {
            return;
        }
        self.formulas += 1;
        self.unset += usize::from(made.is_none());
        match made.filter(|_| self.how == Formulas::MathMl) {
            Some(m) => {
                let source = esc(&tex.split_whitespace().collect::<Vec<_>>().join(" "));
                let class = if display { " class=\"tex\"" } else { "" };
                out.push_str(&format!("<span data-tex=\"{source}\"{class}>{m}</span>"));
            }
            None if display => {
                out.push_str(&format!("<pre><code>{}</code></pre>\n", esc(tex.trim())));
            }
            None => out.push_str(&format!("<code>${}$</code>", esc(tex))),
        }
    }

    /// Writes the formula at the start of `s`, if there is one; returns its length.
    fn formula_in(&mut self, s: &str, before: Option<char>, out: &mut String) -> Option<usize> {
        let (tex, display, used) = formula_at(s, before)?;
        // Words between two signs that are no formula after all.
        if (s.starts_with('\\') || !is_tex(tex)) && self.tex.convert(tex, display).is_none() {
            return None;
        }
        // A paragraph goes on after one on a line of its own.
        self.formula(tex, display, out);
        Some(used)
    }

    /// The `images/` name of the picture at `src`, loading it once.
    fn picture(&mut self, src: &str) -> Option<String> {
        if let Some(n) = self.by_src.get(src) {
            return n.clone();
        }
        let name = (self.pictures.len() < MAX_PICTURES)
            .then(|| self.read(src))
            .flatten()
            .map(|bytes| {
                let name = format!("p{}", self.pictures.len());
                self.pictures.push((name.clone(), bytes));
                name
            });
        if name.is_none() {
            self.missing += 1;
        }
        self.by_src.insert(src.to_owned(), name.clone());
        name
    }

    /// The bytes of the picture at `src`: written there, attached to a notebook's cell, or
    /// a file next to the document. Never one on another computer, however it is spelled.
    fn read(&self, src: &str) -> Option<Vec<u8>> {
        if let Some(data) = src.strip_prefix("data:") {
            let (kind, data) = data.split_once(',')?;
            let data = percent_bytes(data);
            return if kind.trim_end().to_ascii_lowercase().ends_with(";base64") {
                base64(&String::from_utf8_lossy(&data))
            } else {
                Some(data)
            };
        }
        let path = String::from_utf8_lossy(&percent_bytes(src)).into_owned();
        let elsewhere = |p: &str| is_remote(p) && !p.starts_with("attachment:");
        if elsewhere(src) || elsewhere(&path) || path.starts_with(['/', '\\']) {
            return None;
        }
        (self.load)(&path).or_else(|| {
            // `logo.png?raw=true`, `logo.png#gh-light-mode-only`.
            let bare = path.split(['?', '#']).next().filter(|b| *b != path)?;
            (self.load)(bare)
        })
    }

    /// Writes the picture at `src`, or its description when it cannot be shown.
    fn image(&mut self, src: &str, alt: &str, attrs: &str, out: &mut String) {
        // The same picture for dark pages; the paper is white.
        if src.ends_with("#gh-dark-mode-only") || (src.is_empty() && alt.is_empty()) {
            return;
        }
        match self.picture(src) {
            Some(name) => out.push_str(&format!(
                "<img src=\"images/{name}\" alt=\"{}\"{attrs}/>",
                esc(alt)
            )),
            None if alt.is_empty() => absent(file_name(src), out),
            None => absent(alt, out),
        }
    }

    /// Writes raw HTML.
    fn html(&mut self, s: &str, out: &mut String) {
        let mut i = 0;
        while i < s.len() {
            let next = s[i..].find('<').map_or(s.len(), |e| i + e);
            out.push_str(&esc(&unescape(&s[i..next])));
            i = next;
            match self.tag(&s[i..], out) {
                Some(used) => i += used,
                // A long comment, or one that is never closed: all of the rest.
                None if s[i..].starts_with("<!--") => match s[i..].find("-->") {
                    Some(e) => i += e + 3,
                    None => return,
                },
                None if i < s.len() => {
                    out.push_str("&lt;");
                    i += 1;
                }
                None => {}
            }
        }
    }

    /// Writes what the tag, comment or element at the start of `s` shows. How much of `s`
    /// that was; `None` when it is not HTML.
    fn tag(&mut self, s: &str, out: &mut String) -> Option<usize> {
        let (raw, used) = raw_at(s)?;
        let tag = match raw {
            Raw::Nothing => return Some(used),
            Raw::Close(name) => {
                match (role(&name)?, name.as_str()) {
                    (Role::Shown, _) | (_, "a") => out.push_str(&format!("</{name}>")),
                    (_, "q") => out.push('”'),
                    (_, "rt") => out.push_str(")</small>"),
                    (_, "br") => out.push_str("<br/>"),
                    _ => {}
                }
                return Some(used);
            }
            // An empty element of a tool's own (`<csr-id-6be1599d/>`): a mark for that tool.
            Raw::Open(tag) if tag.empty && tag.name.contains('-') => return Some(used),
            Raw::Open(tag) => tag,
        };
        let name = tag.name.as_str();
        // Up to the start and the end of the end tag.
        let budget = &mut self.budget;
        let mut whole = || {
            let end = (*budget > 0).then(|| end_of(&s[used..], name)).flatten();
            if end.is_none() {
                *budget = budget.saturating_sub(s.len());
            }
            end.map(|(a, b)| (used + a, used + b))
        };
        match role(name)? {
            Role::Silent => {}
            Role::Shown => {
                let end = if tag.empty { "/" } else { "" };
                out.push_str(&format!("<{name}{}{end}>", tag.kept()));
                // The line break after `<pre>` is not part of it.
                if name == "pre" && s[used..].starts_with('\n') {
                    return Some(used + 1);
                }
            }
            Role::Dropped if tag.empty => {}
            Role::Dropped => {
                return Some(match whole() {
                    Some((_, end)) => end,
                    None if matches!(name, "script" | "style") => s.len(),
                    None => used,
                });
            }
            Role::Played => {
                let inside = whole().filter(|_| !tag.empty && name != "embed");
                self.played(&tag, inside.map_or("", |(end, _)| &s[used..end]), out);
                return Some(inside.map_or(used, |(_, end)| end));
            }
            Role::Special => match name {
                "a" if tag.empty => {}
                "a" => {
                    out.push_str("<a");
                    if let Some(id) = tag.attr("id").or_else(|| tag.attr("name")) {
                        out.push_str(&format!(" id=\"u-{}\"", esc(id)));
                    }
                    if let Some(to) = tag.attr("href") {
                        out.push_str(" class=\"link\"");
                        if let Some(to) = followed(to) {
                            out.push_str(&format!(" href=\"{to}\""));
                        }
                    }
                    out.push('>');
                }
                "br" | "hr" => out.push_str(&format!("<{name}/>")),
                "wbr" => out.push('\u{200b}'),
                "q" => out.push('“'),
                "rt" => out.push_str("<small>("),
                "img" => {
                    let first = |set: &str| set.split_whitespace().next().map(str::to_owned);
                    let src = tag
                        .attr("src")
                        .map(str::to_owned)
                        .or_else(|| tag.attr("srcset").and_then(first));
                    let alt = tag.attr("alt").or(tag.attr("title")).unwrap_or("");
                    self.image(&src.unwrap_or_default(), alt, &tag.kept(), out);
                }
                "input" => {
                    let on = tag.attr("checked").is_some();
                    out.push_str(match tag.attr("type") {
                        Some("checkbox") => ["☐ ", "☑ "][usize::from(on)],
                        Some("radio") => ["○ ", "◉ "][usize::from(on)],
                        _ => "",
                    });
                }
                // Drawings and formulas: the layout reads them itself.
                _ => {
                    if let Some((_, end)) = whole() {
                        self.formulas += usize::from(name == "math");
                        out.push_str(&s[..end]);
                        return Some(end);
                    }
                }
            },
        }
        Some(used)
    }

    /// Writes what stands for something that would play or load: its poster and its name.
    fn played(&mut self, tag: &Tag, inside: &str, out: &mut String) {
        if let Some(poster) = tag.attr("poster")
            && let Some(name) = self.picture(poster)
        {
            out.push_str(&format!(
                "<img src=\"images/{name}\" alt=\"\"{}/> ",
                tag.kept()
            ));
        }
        let source = || {
            inside
                .match_indices('<')
                .find_map(|(i, _)| match raw_at(&inside[i..]) {
                    Some((Raw::Open(t), _)) if t.name == "source" => {
                        t.attr("src").map(str::to_owned)
                    }
                    _ => None,
                })
        };
        let src = tag.attr("src").or(tag.attr("data")).map(str::to_owned);
        match src.or_else(source) {
            Some(src) if matches!(tag.name.as_str(), "video" | "audio") => {
                absent(file_name(&src), out);
            }
            Some(src) => absent(&src, out),
            None => {}
        }
    }
}

/// Writes the name of something that is not shown.
fn absent(name: &str, out: &mut String) {
    out.push_str(&format!("<span class=\"missing\">[{}]</span>", esc(name)));
}

/// The last part of an address, without its query.
fn file_name(src: &str) -> &str {
    if src.starts_with("data:") {
        return "data:";
    }
    src.split(['?', '#'])
        .next()
        .and_then(|s| s.trim_end_matches('/').rsplit('/').next())
        .filter(|s| !s.is_empty())
        .unwrap_or(src)
}

fn percent_bytes(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// `[text](dest "title")` or `[text][ref]` after the `[` at `s[0]`: (text, destination,
/// bytes used).
fn link_at(s: &str, ctx: &Ctx) -> Option<(String, String, usize)> {
    // The matching `]`, brackets nested, code spans and escapes skipped.
    let b = s.as_bytes();
    let mut depth = 0;
    let mut i = 0;
    let close = loop {
        if i >= b.len() {
            return None;
        }
        match b[i] {
            b'\\' => i += 1,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break i;
                }
            }
            _ => {}
        }
        i += 1;
    };
    let text = s[1..close].to_owned();
    let rest = &s[close + 1..];
    if let Some(r) = rest.strip_prefix('(') {
        let end = {
            let mut d = 1;
            let mut k = None;
            for (j, c) in r.char_indices() {
                match c {
                    '(' => d += 1,
                    ')' => {
                        d -= 1;
                        if d == 0 {
                            k = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            k?
        };
        let inner = r[..end].trim();
        let dest = if let Some(x) = inner.strip_prefix('<') {
            x.split('>').next().unwrap_or("")
        } else {
            inner.split_whitespace().next().unwrap_or("")
        };
        return Some((text, dest.to_owned(), close + 2 + end + 1));
    }
    let (key, used) = if let Some(r) = rest.strip_prefix('[') {
        let e = r.find(']')?;
        let k = if e == 0 {
            text.clone()
        } else {
            r[..e].to_owned()
        };
        (k, close + 1 + e + 2)
    } else {
        (text.clone(), close + 1)
    };
    let (dest, _) = ctx.refs.get(&key.to_lowercase())?;
    Some((text, dest.clone(), used))
}

/// Writes inline markup for `s`.
fn inline(s: &str, ctx: &mut Ctx, out: &mut String) {
    inline_depth(s, ctx, out, 0);
}

/// A page of the same folder named between double brackets at the start of `s`
/// (`[[Page#Heading|its name here]]`): where that is, what to show for it, and the length.
fn wiki_at(s: &str) -> Option<(&str, &str, usize)> {
    let rest = s.strip_prefix("[[")?;
    let end = rest.find("]]")?;
    let own = &rest[..end];
    let spaced = own.starts_with(char::is_whitespace) || own.ends_with(char::is_whitespace);
    if spaced || own.contains(['[', ']', '\n']) || !own.contains(char::is_alphabetic) {
        return None;
    }
    let (to, shown) = own.split_once('|').unwrap_or((own, own));
    Some((to.trim(), shown.trim(), end + 4))
}

/// The address of the page `to`: names without an extension are those of notes.
fn wiki_page(to: &str) -> String {
    let (page, place) = to.split_once('#').map_or((to, None), |(p, h)| (p, Some(h)));
    let last = page.rsplit(['/', '\\']).next().unwrap_or(page);
    let ext = last.rsplit_once('.').map_or("", |e| e.1);
    let named = page.is_empty()
        || (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric());
    let place = place.map_or_else(String::new, |h| format!("#{h}"));
    format!("{page}{}{place}", if named { "" } else { ".md" })
}

/// Letters between two single marks `c` at the start of `s`, few and without a space: how
/// `x^2^` and `H~2~O` are written.
fn raised(s: &str, before: Option<char>, c: char) -> Option<&str> {
    before.filter(|b| b.is_alphanumeric() || matches!(b, ')' | '\'' | '′'))?;
    let rest = s.strip_prefix(c)?;
    let end = rest.find(c)?;
    let own = &rest[..end];
    let fine = |c: char| c.is_alphanumeric() || "+-−,.()*/=".contains(c);
    (!own.is_empty()
        && own.chars().count() <= 20
        && own.chars().all(fine)
        && !rest[end + 1..].starts_with(c))
    .then_some(own)
}

/// A run of `*`, `_`, `~`, `=` or `+` that may start or end emphasis.
struct Run {
    /// Where it is in the markup written.
    at: usize,
    c: u8,
    /// How many there were, and how many are left.
    len: usize,
    left: usize,
    opens: bool,
    closes: bool,
    /// Nothing that ends later may start here.
    dead: bool,
    /// The tags its characters became: those that end something, those that start something.
    ended: String,
    started: String,
}

/// Whether a run between two characters may start emphasis, and may end it (CommonMark 6.2).
/// Where words are not set apart by spaces, a mark next to one of their characters does as
/// next to a space: `**注意：**请先保存`.
fn flanks(c: u8, before: Option<char>, after: Option<char>) -> (bool, bool) {
    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let mark = |c: Option<char>| c.is_some_and(|c| !c.is_alphanumeric() && !c.is_whitespace());
    let apart = |c| space(c) || mark(c) || c.is_some_and(unspaced);
    let left = !space(after) && (!mark(after) || apart(before));
    let right = !space(before) && (!mark(before) || apart(after));
    if c == b'_' {
        (
            left && (!right || mark(before)),
            right && (!left || mark(after)),
        )
    } else {
        (left, right)
    }
}

/// A character of a script written without spaces between words.
fn unspaced(c: char) -> bool {
    matches!(u32::from(c), 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Finds which runs start and end emphasis (CommonMark's "process emphasis").
fn emphasize(runs: &mut [Run]) {
    // Below these, nothing was found for such an end before.
    let mut bottom: HashMap<(u8, bool, usize), usize> = HashMap::new();
    let mut i = 0;
    while i < runs.len() {
        let end = &runs[i];
        if !end.closes || end.left == 0 {
            i += 1;
            continue;
        }
        let key = (end.c, end.opens, end.len % 3);
        let from = bottom.get(&key).copied().unwrap_or(0);
        let fits = |r: &Run| {
            let thirds = (r.closes || end.opens)
                && (r.len + end.len).is_multiple_of(3)
                && !(r.len.is_multiple_of(3) && end.len.is_multiple_of(3));
            let same = r.c != b'~' || r.left == end.left;
            r.c == end.c && r.opens && !r.dead && r.left > 0 && !thirds && same
        };
        let Some(o) = (from..i).rev().find(|&o| fits(&runs[o])) else {
            bottom.insert(key, i);
            i += 1;
            continue;
        };
        let n = runs[o].left.min(runs[i].left).min(2);
        let tag = match (runs[i].c, n) {
            (b'~', _) => "del",
            (b'=', _) => "mark",
            (b'+', _) => "ins",
            (_, 1) => "em",
            _ => "strong",
        };
        runs[o].started.insert_str(0, &format!("<{tag}>"));
        runs[o].left -= n;
        runs[i].ended.push_str(&format!("</{tag}>"));
        runs[i].left -= n;
        for r in &mut runs[o + 1..i] {
            r.dead = true;
        }
    }
}

/// An address written without marks at the start of `s` (`https://…`, `www.…`): its length.
/// `before` is the character before it.
fn bare_link(s: &str, before: Option<char>) -> Option<usize> {
    if before.is_some_and(|c| c.is_alphanumeric() && !unspaced(c) || c == '/') {
        return None;
    }
    let host = ["https://", "http://", "www."]
        .iter()
        .find_map(|p| s.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(p)))?
        .len();
    let start = if s[..host].ends_with('/') { host } else { 0 };
    let mut path = false;
    let end = s[start..].find(|c: char| {
        path |= c == '/';
        // Full-width marks end the sentence, not the address.
        let word = c.is_alphanumeric() && (path || !unspaced(c));
        !word && !c.is_ascii_graphic() || matches!(c, '<' | '`' | '"')
    });
    let mut url = &s[..end.map_or(s.len(), |e| start + e)];
    // Marks at the end belong to the sentence, too.
    loop {
        let shorter =
            url.trim_end_matches(['?', '!', '.', ',', ':', ';', '*', '_', '~', '\'', '|']);
        let open = shorter.matches('(').count() < shorter.matches(')').count();
        let shorter = shorter
            .strip_suffix(')')
            .filter(|_| open)
            .unwrap_or(shorter);
        let square = shorter.matches('[').count() < shorter.matches(']').count();
        let shorter = shorter
            .strip_suffix(']')
            .filter(|_| square)
            .unwrap_or(shorter);
        if shorter.len() == url.len() {
            break;
        }
        url = shorter;
    }
    let name = url.get(start..)?.split(['/', '?', '#', ':']).next()?;
    let fine =
        name.contains('.') && !name.starts_with('.') && !name.ends_with('.') || name == "localhost";
    fine.then_some(url.len())
}

/// A mail address around the `@` at the start of `s`, after `text`: the lengths of its parts.
fn bare_mail(text: &str, s: &str) -> Option<(usize, usize)> {
    let part = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+');
    let name = text.chars().rev().take_while(part).count();
    let host = s[1..]
        .chars()
        .take_while(|c| part(c) && !matches!(c, '_' | '+'));
    let host: String = host.collect();
    let host = host.trim_end_matches(['.', '-']);
    let last = host.rsplit_once('.')?.1;
    let fine = name > 0 && last.len() > 1 && last.chars().all(|c| c.is_ascii_alphabetic());
    fine.then_some((name, 1 + host.len()))
}

/// Writes inline markup; from the second `depth` on, that of a link's text.
fn inline_depth(s: &str, ctx: &mut Ctx, end: &mut String, depth: usize) {
    if depth > 16 {
        end.push_str(&esc(s));
        return;
    }
    let mut made = String::with_capacity(s.len() + 16);
    let out = &mut made;
    let mut runs: Vec<Run> = Vec::new();
    let mut i = 0;
    let b = s.as_bytes();
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut String| {
        out.push_str(&esc(text));
        text.clear();
    };
    while i < b.len() {
        let c = b[i];
        if c == b'$' || c == b'\\' {
            let mut made = String::new();
            if let Some(used) = ctx.formula_in(&s[i..], s[..i].chars().next_back(), &mut made) {
                flush(&mut text, out);
                out.push_str(&made);
                i += used;
                continue;
            }
            if s[i..].starts_with("$$") {
                text.push_str("$$");
                i += 2;
                continue;
            }
        }
        match c {
            b'\\' if i + 1 < b.len() => {
                let n = b[i + 1];
                if n == b'\n' {
                    flush(&mut text, out);
                    out.push_str("<br/>");
                    i += 2;
                    continue;
                }
                if n.is_ascii_punctuation() {
                    text.push(n as char);
                    i += 2;
                    continue;
                }
                text.push('\\');
                i += 1;
            }
            b'\n' => {
                // Two trailing spaces: a hard break.
                if text.ends_with("  ") {
                    let t = text.trim_end_matches(' ').len();
                    text.truncate(t);
                    flush(&mut text, out);
                    out.push_str("<br/>");
                } else {
                    let t = text.trim_end_matches(' ').len();
                    text.truncate(t);
                    text.push(' ');
                }
                i += 1;
            }
            b'`' => {
                let n = s[i..].bytes().take_while(|&x| x == b'`').count();
                let fence = &s[i..i + n];
                match s[i + n..]
                    .find(fence)
                    .filter(|&e| s.as_bytes()[i + n + e + n..].first() != Some(&b'`'))
                {
                    Some(e) => {
                        flush(&mut text, out);
                        let code = s[i + n..i + n + e].replace('\n', " ");
                        let code =
                            if code.starts_with(' ') && code.ends_with(' ') && code.trim() != "" {
                                code[1..code.len() - 1].to_owned()
                            } else {
                                code
                            };
                        out.push_str("<code>");
                        out.push_str(&esc(&code));
                        out.push_str("</code>");
                        i += n + e + n;
                    }
                    None => {
                        text.push_str(fence);
                        i += n;
                    }
                }
            }
            b'!' if b.get(i + 1) == Some(&b'[') => {
                match (link_at(&s[i + 1..], ctx), wiki_at(&s[i + 1..])) {
                    (Some((alt, dest, used)), _) => {
                        flush(&mut text, out);
                        let alt_plain = alt.replace(['*', '_', '`'], "");
                        ctx.image(&dest, &alt_plain, "", out);
                        i += 1 + used;
                    }
                    (None, Some((to, shown, used))) => {
                        flush(&mut text, out);
                        let page = wiki_page(to);
                        let kind = page.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                        if PICTURES.contains(&kind.as_str()) {
                            // `![[a.png|300]]` is how wide it is.
                            let wide = shown.split('x').next().and_then(|w| w.parse::<u32>().ok());
                            let wide = wide.filter(|_| shown != to);
                            let wide = wide.map_or_else(String::new, |w| format!(" width=\"{w}\""));
                            let alt = if wide.is_empty() { shown } else { to };
                            ctx.image(&page, alt, &wide, out);
                        } else {
                            let end = open_link(&page, out);
                            out.push_str(&esc(shown));
                            out.push_str(end);
                        }
                        i += 1 + used;
                    }
                    (None, None) => {
                        text.push('!');
                        i += 1;
                    }
                }
            }
            b'[' if let Some((n, before, used)) = note_at(&s[i..], ctx) => {
                flush(&mut text, out);
                let again = if before > 0 {
                    format!("-{}", before + 1)
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "<sup class=\"fn\"><a class=\"link\" id=\"fnref-{n}{again}\" href=\"#fn-{n}\">{n}</a></sup>"
                ));
                i += used;
            }
            b'[' => match link_at(&s[i..], ctx) {
                Some((label, dest, used)) => {
                    flush(&mut text, out);
                    let end = open_link(&dest, out);
                    inline_depth(&label, ctx, out, depth + 1);
                    out.push_str(end);
                    i += used;
                }
                None => match wiki_at(&s[i..]) {
                    Some((to, shown, used)) => {
                        flush(&mut text, out);
                        let end = open_link(&wiki_page(to), out);
                        out.push_str(&esc(shown));
                        out.push_str(end);
                        i += used;
                    }
                    None => {
                        text.push('[');
                        i += 1;
                    }
                },
            },
            b':' if let Some((e, used)) = emoji_at(&s[i..], s[..i].chars().next_back()) => {
                text.push_str(e);
                i += used;
            }
            b'<' => {
                // An autolink `<https://…>` or `<a@b.c>`.
                let rest = &s[i + 1..];
                match rest.find(['>', ' ', '<', '\n']) {
                    Some(e)
                        if rest[e..].starts_with('>')
                            && (is_remote(&rest[..e]) || rest[..e].contains('@')) =>
                    {
                        flush(&mut text, out);
                        let mail = !is_remote(&rest[..e]);
                        let to = format!("{}{}", if mail { "mailto:" } else { "" }, &rest[..e]);
                        let end = open_link(&to, out);
                        out.push_str(&esc(&rest[..e]));
                        out.push_str(end);
                        i += e + 2;
                    }
                    _ => {
                        let mut html = String::new();
                        match ctx.tag(&s[i..], &mut html) {
                            Some(used) => {
                                flush(&mut text, out);
                                out.push_str(&html);
                                i += used;
                            }
                            None => {
                                text.push('<');
                                i += 1;
                            }
                        }
                    }
                }
            }
            b'&' => match entity(&s[i + 1..]) {
                Some((t, used)) => {
                    text.push_str(&t);
                    i += 1 + used;
                }
                None => {
                    text.push('&');
                    i += 1;
                }
            },
            b'^' if let Some(own) = raised(&s[i..], s[..i].chars().next_back(), '^') => {
                flush(&mut text, out);
                out.push_str(&format!("<sup>{}</sup>", esc(own)));
                i += own.len() + 2;
            }
            b'~' if let Some((tag, own)) = single(&s[i..], s[..i].chars().next_back()) => {
                flush(&mut text, out);
                out.push_str(&format!("<{tag}>"));
                inline_depth(own, ctx, out, depth + 1);
                out.push_str(&format!("</{tag}>"));
                i += own.len() + 2;
            }
            b'*' | b'_' | b'~' | b'=' | b'+' => {
                let n = s[i..].bytes().take_while(|&x| x == c).count();
                let (before, after) = (s[..i].chars().next_back(), s[i + n..].chars().next());
                let (mut opens, mut closes) = flanks(c, before, after);
                if matches!(c, b'=' | b'+') {
                    // `a==b`, `i++`.
                    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
                    opens &= !word(before);
                    closes &= !word(after);
                }
                if (opens || closes) && (matches!(c, b'*' | b'_') || n == 2) {
                    flush(&mut text, out);
                    runs.push(Run {
                        at: out.len(),
                        c,
                        len: n,
                        left: n,
                        opens,
                        closes,
                        dead: false,
                        ended: String::new(),
                        started: String::new(),
                    });
                } else {
                    text.push_str(&s[i..i + n]);
                }
                i += n;
            }
            b'h' | b'H' | b'w' | b'W'
                if depth == 0
                    && let Some(n) = bare_link(&s[i..], s[..i].chars().next_back()) =>
            {
                flush(&mut text, out);
                let to = &s[i..i + n];
                let whole = format!("{}{to}", if to.contains("://") { "" } else { "http://" });
                let end = open_link(&whole, out);
                out.push_str(&esc(to));
                out.push_str(end);
                i += n;
            }
            b'@' if depth == 0
                && let Some((name, host)) = bare_mail(&text, &s[i..]) =>
            {
                let name = text.split_off(text.len() - name);
                flush(&mut text, out);
                let to = format!("{name}{}", &s[i..i + host]);
                let end = open_link(&format!("mailto:{to}"), out);
                out.push_str(&esc(&to));
                out.push_str(end);
                i += host;
            }
            _ => {
                // Whole characters.
                let ch = s[i..].chars().next().unwrap_or('\u{fffd}');
                text.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    flush(&mut text, out);
    emphasize(&mut runs);
    let mut from = 0;
    for r in runs {
        end.push_str(&made[from..r.at]);
        end.push_str(&r.ended);
        end.extend(std::iter::repeat_n(char::from(r.c), r.left));
        end.push_str(&r.started);
        from = r.at;
    }
    end.push_str(&made[from..]);
}

/// The extensions of pictures.
const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "avif", "jfif", "tif", "tiff", "ico",
];

/// An emoji by its name (`:smile:`) at the start of `s`, and the length of that.
fn emoji_at(s: &str, before: Option<char>) -> Option<(&'static str, usize)> {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let rest = s.strip_prefix(':').filter(|_| !word(before))?;
    let inside = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "_+-".contains(c);
    let end = rest.find(|c| !inside(c)).filter(|e| (1..=40).contains(e))?;
    let after = rest[end..].strip_prefix(':')?;
    let found = emoji(&rest[..end]).filter(|_| !word(after.chars().next()))?;
    Some((found, end + 2))
}

/// What stands between two single `~` at the start of `s`, and which element that is: a few
/// letters right after another are written low (`H~2~O`), words by themselves struck out.
fn single(s: &str, before: Option<char>) -> Option<(&'static str, &str)> {
    let rest = s.strip_prefix('~').filter(|r| !r.starts_with('~'))?;
    if before.is_some_and(|c| c.is_ascii_alphabetic() || c == ')') {
        return Some(("sub", raised(s, before, '~')?));
    }
    let apart = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '~');
    let end = rest.find('~')?;
    let own = &rest[..end];
    let fine = apart(before)
        && apart(rest[end + 1..].chars().next())
        && !own.starts_with(char::is_whitespace)
        && !own.ends_with(char::is_whitespace)
        && !own.contains('\n');
    (fine && !own.is_empty()).then_some(("del", own))
}

/// A reference to a footnote (`[^id]`) at the start of `s`: its number, how many there were
/// before it, and its length.
fn note_at(s: &str, ctx: &mut Ctx) -> Option<(usize, usize, usize)> {
    let rest = s.strip_prefix("[^")?;
    let end = rest.find([']', '[', '\n', ' '])?;
    if !rest[end..].starts_with(']') {
        return None;
    }
    let id = rest[..end].to_lowercase();
    let (n, before) = ctx.refer(&id)?;
    if let Some(note) = ctx.notes.get_mut(&id) {
        note.calls += 1;
    }
    Some((n, before, end + 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(md: &str) -> String {
        to_xhtml(md, &|_| None).section.body
    }

    #[test]
    fn what_other_writers_added() {
        let one = |md: &str| {
            let h = html(md);
            let h = h.strip_prefix("<p>").unwrap_or(&h);
            h.strip_suffix("</p>\n").unwrap_or(h).to_owned()
        };
        for (md, want) in [
            (
                "==高亮== H~2~O x^2^",
                "<mark>高亮</mark> H<sub>2</sub>O x<sup>2</sup>",
            ),
            ("~单波浪~，++下划++", "<del>单波浪</del>，<ins>下划</ins>"),
            (":smile: :+1: :tada:", "😄 👍 🎉"),
            // What only looks like them.
            ("约 10~20，30~40；~5 到 ~6", "约 10~20，30~40；~5 到 ~6"),
            (
                "a==b || c==d, i++, C++ 和 C++",
                "a==b || c==d, i++, C++ 和 C++",
            ),
            ("a^b, ^_^ 10:100:5 :nothing:", "a^b, ^_^ 10:100:5 :nothing:"),
            (
                "[[ -f x ]] [[1]] [[1,2],[3,4]]",
                "[[ -f x ]] [[1]] [[1,2],[3,4]]",
            ),
        ] {
            assert_eq!(one(md), want);
        }
        assert_eq!(
            one("[[笔记]] [[a/b.txt|文件]] [[笔记#第二节]]"),
            "<a class=\"link\" href=\"beside:笔记.md\">笔记</a> \
             <a class=\"link\" href=\"beside:a/b.txt\">文件</a> \
             <a class=\"link\" href=\"beside:笔记.md#第二节\">笔记#第二节</a>"
        );
        let r = to_xhtml("![[图.png|40]] ![[无.png]]", &|p| {
            (p == "图.png").then(|| vec![1])
        });
        assert!(
            r.section
                .body
                .contains("<img src=\"images/p0\" alt=\"图.png\" width=\"40\"/>"),
            "{}",
            r.section.body
        );
        assert_eq!((r.pictures.len(), r.missing_pictures), (1, 1));
    }

    #[test]
    fn terms_and_contents() {
        let h = html("甲\n: 一\n: 二\n  接着\n\n乙\n\n: 三\n\n    又\n\n正文：\n下一行\n");
        assert_eq!(
            h,
            "<dl><dt>甲</dt>\n<dd>一</dd>\n<dd>二 接着</dd>\n<dt>乙</dt>\n<dd>三<p>又</p>\n</dd>\n</dl>\n\
             <p>正文： 下一行</p>\n"
        );
        let h = html("[TOC]\n\n## 一\n\n### 二 & 三\n");
        assert!(
            h.starts_with(
                "<p class=\"toc\" style=\"margin-left:0em\"><a class=\"link\" href=\"#h0\">一</a></p>\n\
                 <p class=\"toc\" style=\"margin-left:2em\"><a class=\"link\" href=\"#h1\">二 &amp; 三</a></p>\n"
            ),
            "{h}"
        );
    }

    #[test]
    fn boxes_stand_in_the_line_of_their_words() {
        assert_eq!(
            html("- [x] 完成\n  - 嵌套\n- [ ] 未完成\n"),
            "<ul><li>☑ 完成<ul><li>嵌套</li>\n</ul>\n</li>\n<li>☐ 未完成</li>\n</ul>\n"
        );
        let h = html("- [x] 甲\n\n  乙\n");
        assert_eq!(h, "<ul><li><p>☑ 甲</p>\n<p>乙</p>\n</li>\n</ul>\n");
    }

    #[test]
    fn blocks_render() {
        let h = html(
            "# Title\n\nSome *em* and **strong** and `co*de*`.\n\nSetext\n---\n\n> quoted\n> more\n\n\
             - one\n- two\n  - nested\n\n1. first\n2. second\n\n```rust\nfn x() {}\n```\n\n    indented\n\n***\n",
        );
        assert!(h.contains("<h1 id=\"h0\">Title</h1>"), "{h}");
        assert!(
            h.contains("<em>em</em>") && h.contains("<strong>strong</strong>"),
            "{h}"
        );
        assert!(h.contains("<code>co*de*</code>"), "{h}");
        assert!(h.contains("<h2 id=\"h1\">Setext</h2>"), "{h}");
        assert!(h.contains("<blockquote><p>quoted more</p>"), "{h}");
        assert!(h.contains("<ul><li>one</li>"), "{h}");
        assert!(
            h.contains("<li>two<ul><li>nested</li>") || h.contains("<li><p>two</p>"),
            "{h}"
        );
        assert!(h.contains("<ol><li>first</li>"), "{h}");
        assert!(
            h.contains("<code class=\"language-rust\">fn x() {}</code>"),
            "{h}"
        );
        assert!(h.contains("<pre><code>indented</code></pre>"), "{h}");
        assert!(h.contains("<hr/>"), "{h}");
    }

    #[test]
    fn charts_between_colons() {
        let chart = "<pre><code class=\"language-mermaid\">a --&gt; b\n\nc</code></pre>";
        let out = html("text\n::: mermaid\na --> b\n\nc\n:::\nafter");
        assert!(out.contains(chart), "{out}");
        assert!(
            out.contains("<p>text</p>") && out.contains("<p>after</p>"),
            "{out}"
        );
        assert!(html(":::mermaid\nx").contains("language-mermaid"));
        assert!(html("::: note\nx\n:::").contains("::: note"));
    }

    #[test]
    fn inlines_and_safety() {
        let h = html(
            "a [link](http://x.org \"t\") and <https://y.org> & <b>raw</b> 5 * 3 x_y_z\\*\nline  \nbreak ~~gone~~ &copy;",
        );
        assert!(
            h.contains("<a class=\"link\" href=\"http://x.org\">link</a>"),
            "{h}"
        );
        assert!(
            h.contains("<a class=\"link\" href=\"https://y.org\">https://y.org</a>"),
            "{h}"
        );
        assert!(h.contains("&amp; <b>raw</b>"), "{h}");
        assert!(h.contains("5 * 3 x_y_z*"), "{h}");
        assert!(h.contains("line<br/>break"), "{h}");
        assert!(h.contains("<del>gone</del> ©"), "{h}");
        let h = html(
            "[a](javascript:x) [b](data:text/html,x) <a href='vbscript:x'>e</a> [c](docs/a.md#b) [d](file:///c:/x) [e](c:\\x)",
        );
        assert_eq!(h.matches("class=\"link\"").count(), 6, "{h}");
        let to: Vec<_> = h.split("href=\"").skip(1).collect();
        let to: Vec<_> = to.iter().map(|s| s.split('"').next().unwrap()).collect();
        assert_eq!(to, ["beside:docs/a.md#b", "file:///c:/x", "file:///c:/x"]);
    }

    #[test]
    fn links_find_their_headings() {
        let h = html(
            "[甲](#第一章-起点) [乙](#%E7%AC%AC%E4%BA%8C%E7%AB%A0) [丙](#a-b-1) [丁](#nowhere) [戊](#Top)\n\n\
             <a name=\"Top\"></a>\n\n# 第一章 起点\n\n## 第二章\n\n## A, *b*!\n\n## A b\n",
        );
        for to in ["h0", "h1", "h3", "u-Top"] {
            assert!(
                h.contains(&format!("class=\"link\" href=\"#{to}\"")),
                "{to}: {h}"
            );
        }
        assert!(h.contains("<a class=\"link\">丁</a>"), "{h}");
        assert!(h.contains("<a id=\"u-Top\">"), "{h}");
    }

    #[test]
    fn tables_tasks_refs() {
        let h = html(
            "| a | b |\n|:--|--:|\n| 1 | `x|y` |\n| 2 |\n\n- [ ] todo\n- [x] done\n\n[ref link][r]\n\n[r]: https://e.org\n",
        );
        assert!(
            h.contains("<th style=\"text-align:left\">a</th><th style=\"text-align:right\">b</th>"),
            "{h}"
        );
        assert!(h.contains("<code>x|y</code>"), "{h}");
        assert!(
            h.contains("<td style=\"text-align:left\">2</td><td style=\"text-align:right\"></td>"),
            "{h}"
        );
        assert!(h.contains("☐ todo") && h.contains("☑ done"), "{h}");
        assert!(
            h.contains("<a class=\"link\" href=\"https://e.org\">ref link</a>"),
            "{h}"
        );
        assert!(!h.contains("[r]:"), "{h}");
    }

    #[test]
    fn emphasis_nests() {
        for (md, want) in [
            ("***both***", "<em><strong>both</strong></em>"),
            ("___both___", "<em><strong>both</strong></em>"),
            ("***a** b*", "<em><strong>a</strong> b</em>"),
            ("***a* b**", "<strong><em>a</em> b</strong>"),
            ("*a**b**c*", "<em>a<strong>b</strong>c</em>"),
            ("**a*b*c**", "<strong>a<em>b</em>c</strong>"),
            ("**注意：**后面", "<strong>注意：</strong>后面"),
            ("前面**（括号）**后面", "前面<strong>（括号）</strong>后面"),
            (
                "**a** ~~**b**~~",
                "<strong>a</strong> <del><strong>b</strong></del>",
            ),
            ("10~20，30~40", "10~20，30~40"),
            (
                "2 * 3 * 4 snake_case_name __init__",
                "2 * 3 * 4 snake_case_name <strong>init</strong>",
            ),
            ("**never closed", "**never closed"),
            ("*a `*` b*", "<em>a <code>*</code> b</em>"),
            ("** a **", "** a **"),
        ] {
            assert_eq!(html(md), format!("<p>{want}</p>\n"), "{md}");
        }
    }

    #[test]
    fn addresses_are_links() {
        let a = |to: &str, text: &str| format!("<a class=\"link\" href=\"{to}\">{text}</a>");
        for (md, want) in [
            (
                "见https://a.com/x_y_z。",
                format!("见{}。", a("https://a.com/x_y_z", "https://a.com/x_y_z")),
            ),
            (
                "(http://a.com/b(c))",
                format!("({})", a("http://a.com/b(c)", "http://a.com/b(c)")),
            ),
            (
                "www.a.com, b",
                format!("{}, b", a("http://www.a.com", "www.a.com")),
            ),
            (
                "**https://a.com**",
                format!("<strong>{}</strong>", a("https://a.com", "https://a.com")),
            ),
            (
                "写信到a.b@c.com。",
                format!("写信到{}。", a("mailto:a.b@c.com", "a.b@c.com")),
            ),
            (
                "[http://x.com](http://y.com)",
                a("http://y.com", "http://x.com"),
            ),
            (
                "xhttp://a @b http:// www. a@b",
                "xhttp://a @b http:// www. a@b".into(),
            ),
        ] {
            assert_eq!(html(md), format!("<p>{want}</p>\n"), "{md}");
        }
    }

    #[test]
    fn words_are_no_definitions() {
        let h = html(
            "[注意]: 请先安装 Python\n\n[2024-01-01 10:00]: 开始部署\n\n[日期]: 今天\n\n[空]:\n\n后面",
        );
        for w in [
            "[注意]: 请先安装 Python",
            "[2024-01-01 10:00]: 开始部署",
            "[日期]: 今天",
            "[空]:",
        ] {
            assert!(h.contains(w), "{h}");
        }
        let h = html(
            "[a] [b] [c] [d]\n\n[a]: x.md\n[b]: <http://b.com> 'B'\n[c]:\n  http://c.com\n  \"C\"\n[d]: there",
        );
        assert_eq!(h.matches("class=\"link\"").count(), 4, "{h}");
        assert!(
            !h.contains("]:") && !h.contains("\"C\"") && !h.contains(">there"),
            "{h}"
        );
    }

    #[test]
    fn front_matter_is_a_table() {
        let h = html("---\ntitle: \"甲: 乙\"\ntags:\n  - a\n  - b\n---\n\n# 正文\n");
        assert!(h.contains("<b>title</b></td><td>甲: 乙</td>"), "{h}");
        assert!(
            h.contains("<td>a<br/>b</td>") && h.contains("正文</h1>"),
            "{h}"
        );
        assert!(!h.contains("<hr/>"), "{h}");
        let h = html("---\n\nwords\n\n---\n");
        assert_eq!(h, "<hr/>\n<p>words</p>\n<hr/>\n");
    }

    #[test]
    fn a_table_ends_a_paragraph() {
        let h = html("看下表\n| A | B |\n|---|---|\n| 1 | 2 |\n");
        assert!(h.starts_with("<p>看下表</p>\n<table>"), "{h}");
        let h = html("- 看下表\n  | A |\n  |---|\n  | 1 |\n");
        assert!(h.contains("<table>"), "{h}");
    }

    fn set(md: &str) -> Rendered {
        convert(md, &|_| None, Formulas::MathMl, &mut Tex::default())
    }

    #[test]
    fn formulas_are_set_or_shown_as_written() {
        let r =
            set("质能方程 $E=mc^2$，见\n\n$$\na\n=\nb\n$$\n\n```math\nx_1\n```\n以及 \\(y^2\\)");
        let b = &r.section.body;
        assert_eq!((r.formulas, r.unset_formulas), (4, 0), "{b}");
        assert_eq!(b.matches("display=\"block\"").count(), 2, "{b}");
        assert!(b.contains("<msup><mi>c</mi><mn>2</mn></msup>"), "{b}");
        assert!(!b.contains('$') && !b.contains("<h1"), "{b}");
        // Left as they are where the layout cannot set them, and if they cannot be read.
        let h = html("$a_1*b*c_2$ 和 *x $a*b$ y*");
        assert!(h.contains("<code>$a_1*b*c_2$</code>"), "{h}");
        assert!(h.contains("<em>x <code>$a*b$</code> y</em>"), "{h}");
        let r = set("$\\foo{x}$ 和 $x$");
        assert_eq!((r.formulas, r.unset_formulas), (2, 1));
        assert!(r.section.body.contains("<code>$\\foo{x}$</code>"));
        // Definitions show nothing, and hold from there on.
        let r = set("$$\\newcommand{\\R}{\\mathbb{R}}$$\n\n# 在 $\\R^n$ 里");
        assert_eq!(r.formulas, 1);
        assert_eq!(r.section.headings[0].0, "在 \\R^n 里");
    }

    #[test]
    fn prices_and_brackets_are_no_formulas() {
        for s in [
            "It costs $5 and $6.",
            "From $10-$20",
            "`$x$` and $HOME/$USER",
            "a $ b $ c",
            "\\$x\\$",
            "US$5, HK$6",
            "$",
            "$$",
            "$$$$",
            "\\[not a link\\]",
            "\\(see below\\)",
        ] {
            let r = set(s);
            assert_eq!(r.formulas, 0, "{s}: {}", r.section.body);
        }
        assert!(html("\\[x\\](y)").contains("[x](y)"));
        assert!(html("$$").contains("<p>$$</p>"));
        // Many signs without an end take no longer.
        set(&"$` ".repeat(30_000));
        set(&"\\(".repeat(30_000));
    }

    #[test]
    fn footnotes_are_numbered_and_come_last() {
        let h = html(
            "Text[^b] and[^a] again[^b], [^none].\n\n[^a]: First\n    more\n\n    second\n[^b]: See [^c].\n[^c]: Third\n\nEnd\n\n[^d]: Alone",
        );
        assert!(
            h.contains("id=\"fnref-1\" href=\"#fn-1\">1</a></sup> and<sup"),
            "{h}"
        );
        assert!(h.contains("id=\"fnref-1-2\" href=\"#fn-1\""), "{h}");
        assert!(h.contains("[^none]"), "{h}");
        let notes = h.split("<hr/>").nth(1).unwrap();
        assert!(notes.contains("<li id=\"fn-1\"><p>See <sup"), "{h}");
        assert!(
            notes.contains("<p>second <a class=\"link\" href=\"#fnref-2\">↩</a></p>"),
            "{h}"
        );
        let at = |s: &str| h.find(s).unwrap();
        assert!(at("End") < at("First") && at("First") < at("Third") && at("Third") < at("Alone"));
        assert!(!html("no notes").contains("<hr/>"));
        let r = to_xhtml("# T[^1]\n\n[^1]: n", &|_| None);
        assert_eq!(r.section.headings[0].0, "T");
        // Notes that refer to themselves end.
        assert!(html("a[^1]\n\n[^1]: b[^1]").contains("fnref-1-2"));
    }

    #[test]
    fn alerts_have_titles() {
        let h =
            html("> [!WARNING]\n> Mind *this*\n\n> [!info]- My title\n> text\n\n> [![b](c)](d)\n");
        assert!(
            h.contains("<div class=\"alert warning\"><p class=\"alert warning\">Warning</p>\n<p>Mind <em>this</em></p>"),
            "{h}"
        );
        assert!(h.contains("<p class=\"alert note\">My title</p>"), "{h}");
        assert_eq!(h.matches("<blockquote>").count(), 1);
    }

    #[test]
    fn pictures_load_locally_only() {
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let asked = std::cell::RefCell::new(Vec::new());
        let r = to_xhtml(
            "![logo](img/logo%20a.png) ![remote](https://e.org/x.png) ![abs](/etc/x.png) ![logo again](img/logo%20a.png)",
            &|p| {
                asked.borrow_mut().push(p.to_owned());
                Some(png.clone())
            },
        );
        assert_eq!(*asked.borrow(), ["img/logo a.png"]);
        assert_eq!(r.pictures.len(), 1);
        assert_eq!(r.missing_pictures, 2);
        assert!(
            r.section
                .body
                .contains("<img src=\"images/p0\" alt=\"logo\"/>")
        );
        assert!(r.section.body.contains("[remote]"));
    }

    #[test]
    fn headings_feed_the_contents() {
        let r = to_xhtml("Intro\n\n## A *b*\n### [C](x)\n", &|_| None);
        assert_eq!(
            r.section.headings[0],
            ("A b".to_owned(), "h0".to_owned(), 1)
        );
        assert_eq!(r.section.headings[1].0, "C");
        assert_eq!(r.title.as_deref(), Some("A b"));
        // Deep nesting does not recurse without end.
        let deep = ">".repeat(200) + " x";
        assert!(html(&deep).contains("x"));
    }

    #[test]
    fn a_project_page_is_laid_out() {
        let r = to_xhtml(
            r#"<div align="center">

<img src="icon/a.svg" width="120" alt="">

# Ariadne

**One** window<br>
<sub>Windows 11 · <a href="https://e.org">site</a></sub>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="dark.png">
  <img src="light.png" alt="The window">
</picture>

</div>

<!-- a note

  over a blank line -->
Press <kbd>Ctrl</kbd>+<kbd>O</kbd> H<sub>2</sub>O.

<details>
<summary>More</summary>

- `a <b>` here

</details>
"#,
            &|p| Some(p.as_bytes().to_vec()),
        );
        let h = &r.section.body;
        assert!(h.starts_with("<div align=\"center\">\n"), "{h}");
        assert!(
            h.contains("<img src=\"images/p0\" alt=\"\" width=\"120\"/>"),
            "{h}"
        );
        assert!(h.contains("<h1 id=\"h0\">Ariadne</h1>"), "{h}");
        assert!(
            h.contains("window<br/> <sub>Windows 11 · <a class=\"link\" href=\"https://e.org\">site</a></sub>"),
            "{h}"
        );
        // One picture of the two, the one for a light page.
        assert!(
            h.contains("<img src=\"images/p1\" alt=\"The window\"/>"),
            "{h}"
        );
        assert_eq!(r.pictures.len(), 2);
        assert_eq!(r.pictures[1].1, b"light.png");
        assert_eq!(r.missing_pictures, 0);
        assert!(!h.contains("note") && !h.contains("over a blank"), "{h}");
        assert!(
            h.contains("Press <kbd>Ctrl</kbd>+<kbd>O</kbd> H<sub>2</sub>O."),
            "{h}"
        );
        assert!(
            h.contains("<details>\n<summary>More</summary>\n") && h.contains("</details>"),
            "{h}"
        );
        assert!(h.contains("<code>a &lt;b&gt;</code>"), "{h}");
        assert_eq!(r.title.as_deref(), Some("Ariadne"));
    }

    #[test]
    fn html_tables_and_headings() {
        let r = to_xhtml(
            "<table>\n<tr><th colspan=2 onclick=\"x()\">A &amp; B</th></tr>\n<tr><td>1</td>\n\n\
             <td>\n\n**two**\n\n</td></tr>\n</table>\n\n<h2 align=\"center\"><img src=\"x.png\" alt=\"Logo\"></h2>\n\n\
             Text\n<p>para</p>\n\nText <h3>Third</h3>\n",
            &|_| None,
        );
        let h = &r.section.body;
        assert!(
            h.contains("<tr><th colspan=\"2\">A &amp; B</th></tr>"),
            "{h}"
        );
        assert!(h.contains("<strong>two</strong>"), "{h}");
        let titles: Vec<_> = r
            .section
            .headings
            .iter()
            .map(|(t, id, d)| (t.as_str(), id.as_str(), *d))
            .collect();
        assert_eq!(titles, [("[Logo]", "h0", 1), ("Third", "h1", 2)]);
        assert!(h.contains("<h2 id=\"h0\" align=\"center\">"), "{h}");
        // HTML ends the paragraph before it.
        assert!(h.contains("<p>Text</p>\n<p>para</p>"), "{h}");
    }

    #[test]
    fn nothing_runs_and_nothing_is_swallowed() {
        let h = html(
            "a <script>alert('x < y')</script>b <style>p{}</style>c <span onclick=\"f()\" style=\"color:red;position:fixed\">d</span>\n\n\
             <script>\n\nlet s = 1;\n\n</script>\n\n<iframe src=\"https://e.org/v\"></iframe>\n\n\
             <video src=\"clips/a.mp4\" controls>no video</video>\n\n\
             A Vec<String> and a <your-name>, 1 < 2 > 0, `<b>` \\<i>.\n\n```html\n<div>\n```\n",
        );
        for gone in [
            "script", "alert", "let s", "p{}", "onclick", "fixed", "no video",
        ] {
            assert!(!h.contains(gone), "{gone}: {h}");
        }
        assert!(
            h.contains("a b c <span style=\"color:red;\">d</span>"),
            "{h}"
        );
        assert!(
            h.contains("[https://e.org/v]") && h.contains("[a.mp4]"),
            "{h}"
        );
        assert!(
            h.contains("Vec&lt;String&gt; and a &lt;your-name&gt;, 1 &lt; 2 &gt; 0"),
            "{h}"
        );
        assert!(h.contains("<code>&lt;b&gt;</code> &lt;i&gt;"), "{h}");
        assert!(h.contains("&lt;div&gt;</code></pre>"), "{h}");
        assert!(!html("- <csr-id-6be1599d/> change").contains("csr"));
        // Emphasis does not end inside a tag.
        assert!(
            html("*a <span lang=\"*b*\">c</span>*")
                .contains("<em>a <span lang=\"*b*\">c</span></em>")
        );
        // Text without an end tag or an end is still there.
        assert!(html("<div>kept\n\nand <b>this").contains("this"));
        assert!(html("x <!-- y").contains("&lt;!-- y"));
        assert!(html("<!-- open\n\n# Gone").trim().is_empty());
    }

    #[test]
    fn html_pictures_stay_local() {
        let asked = std::cell::RefCell::new(Vec::new());
        let r = to_xhtml(
            "[<img src=\"https://e.org/b.svg\" alt=\"build\">](x) <img src='//e.org/c.png'>\n\n\
             <img src=\"a.png?raw=true\"> <img src=\"https&#58;//e.org/d.png\"> <img src=\"%5C%5Chost%5Cs%5Ce.png\">\n\n\
             ![](a.png#gh-dark-mode-only)<img src=\"data:image/png;base64,aGVsbG8=\"><img src=\"attachment:f.png\">",
            &|p| {
                asked.borrow_mut().push(p.to_owned());
                (p == "a.png" || p == "attachment:f.png").then(|| p.as_bytes().to_vec())
            },
        );
        assert_eq!(
            *asked.borrow(),
            ["a.png?raw=true", "a.png", "attachment:f.png"]
        );
        let kept: Vec<&[u8]> = r.pictures.iter().map(|p| &p.1[..]).collect();
        assert_eq!(kept, [&b"a.png"[..], b"hello", b"attachment:f.png"]);
        assert_eq!(r.missing_pictures, 4);
        let h = &r.section.body;
        assert!(
            h.contains(
                "<a class=\"link\" href=\"beside:x\"><span class=\"missing\">[build]</span></a>"
            ),
            "{h}"
        );
        assert!(h.contains("[c.png]") && !h.contains("src=\"http"), "{h}");
    }

    #[test]
    fn hostile_html_takes_no_longer() {
        for unit in [
            "<!--", "<?", "<!a", "<a b='", "<a ", "<video>", "<svg>", "</", "<rp>", "*<!--", "<b>",
        ] {
            for before in ["", "x "] {
                let md = before.to_owned() + &unit.repeat((256 << 10) / unit.len());
                let t = std::time::Instant::now();
                html(&md);
                let took = t.elapsed();
                assert!(took.as_secs() < 20, "{before}{unit}: {took:?}");
            }
        }
    }
}
