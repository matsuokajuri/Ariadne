//! Style sheets: rules (nested ones, and those inside `@media`, `@supports` and `@layer`),
//! selectors, key frames.

use std::collections::HashMap;
use std::sync::Arc;

use crate::tree::Tree;

/// Blocks inside each other that are read.
const MAX_DEPTH: usize = 12;
/// A selector written out with those around it may get this long.
const MAX_SELECTOR: usize = 1 << 14;
/// Rules that are read.
const MAX_RULES: usize = 200_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Decl {
    /// Lower case, except for custom properties.
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Debug)]
pub struct Rule {
    pub selector: Complex,
    pub specificity: [u32; 3],
    /// Later layers win; rules in none have `u32::MAX`.
    pub layer: u32,
    pub decls: Arc<Vec<Decl>>,
}

/// One key frame: where it is (0 to 1), the declarations (`animation-timing-function` among
/// them).
pub type Stop = (f64, Vec<Decl>);

#[derive(Debug, Default)]
pub struct Sheet {
    pub rules: Vec<Rule>,
    pub frames: HashMap<String, Arc<Vec<Stop>>>,
    /// Values `@property` gives custom properties that nothing sets.
    pub initial: Vec<(String, String)>,
    layers: Vec<String>,
}

/// What `@media` asks about.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub width: f64,
    pub height: f64,
}

enum Item<'a> {
    Line(&'a str),
    /// What is before the braces, what is inside.
    Block(&'a str, &'a str),
}

/// The text without comments and the `<!--` `-->` around old sheets.
pub fn bare(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let b = text.as_bytes();
    let (mut i, mut from) = (0, 0);
    while i < b.len() {
        match b[i] {
            q @ (b'"' | b'\'') => i = string_end(b, i, q),
            b'/' if b.get(i + 1) == Some(&b'*') => {
                out.push_str(&text[from..i]);
                out.push(' ');
                i = text[i + 2..].find("*/").map_or(b.len(), |n| i + n + 4);
                from = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[from.min(text.len())..]);
    if out.contains("<!--") || out.contains("-->") {
        out = out.replace("<!--", " ").replace("-->", " ");
    }
    out
}

/// Just after the string that starts at `i` with the quote `q`.
fn string_end(b: &[u8], i: usize, q: u8) -> usize {
    let mut k = i + 1;
    while k < b.len() {
        match b[k] {
            b'\\' => k += 2,
            c if c == q => return k + 1,
            // An unclosed string ends with its line.
            b'\n' => return k,
            _ => k += 1,
        }
    }
    b.len()
}

/// The lines and blocks of a sheet or of the inside of a block.
fn items(text: &str) -> Vec<Item<'_>> {
    let b = text.as_bytes();
    let (mut out, mut from, mut i, mut round) = (Vec::new(), 0, 0, 0usize);
    while i < b.len() {
        match b[i] {
            q @ (b'"' | b'\'') => {
                i = string_end(b, i, q);
                continue;
            }
            b'\\' => i += 1,
            b'(' | b'[' => round += 1,
            b')' | b']' => round = round.saturating_sub(1),
            b';' if round == 0 => {
                out.push(Item::Line(&text[from..i]));
                from = i + 1;
            }
            b'{' => {
                let end = block_end(b, i);
                let inside = text.get(i + 1..end).unwrap_or_default();
                out.push(Item::Block(text[from..i].trim(), inside));
                i = end + 1;
                (from, round) = (i, 0);
                continue;
            }
            b'}' => from = i + 1,
            _ => {}
        }
        i += 1;
    }
    if let Some(rest) = text.get(from..).filter(|r| !r.trim().is_empty()) {
        out.push(Item::Line(rest));
    }
    out
}

/// The `}` that closes the `{` at `i`, or the end.
fn block_end(b: &[u8], i: usize) -> usize {
    let (mut k, mut depth) = (i, 0usize);
    while k < b.len() {
        match b[k] {
            q @ (b'"' | b'\'') => {
                k = string_end(b, k, q);
                continue;
            }
            b'\\' => k += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
        k += 1;
    }
    b.len()
}

/// `text` cut at each `by` outside of brackets and strings.
pub fn split(text: &str, by: u8) -> Vec<&str> {
    let b = text.as_bytes();
    let (mut out, mut from, mut i, mut round) = (Vec::new(), 0, 0, 0usize);
    while i < b.len() {
        match b[i] {
            q @ (b'"' | b'\'') => {
                i = string_end(b, i, q);
                continue;
            }
            b'\\' => i += 1,
            b'(' | b'[' => round += 1,
            b')' | b']' => round = round.saturating_sub(1),
            c if round == 0 && c == by => {
                out.push(&text[from..i]);
                from = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(text.get(from..).unwrap_or_default());
    out
}

/// The words of a value; a function with its arguments is one.
pub fn words(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let (mut out, mut from, mut i, mut round) = (Vec::new(), None, 0, 0usize);
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() && round == 0 {
            if let Some(f) = from.take() {
                out.push(&text[f..i]);
            }
            i += 1;
            continue;
        }
        from.get_or_insert(i);
        match c {
            b'"' | b'\'' => {
                i = string_end(b, i, c);
                continue;
            }
            b'(' => round += 1,
            b')' => round = round.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    if let Some(f) = from {
        out.push(&text[f..]);
    }
    out
}

fn decl(line: &str) -> Option<Decl> {
    let (name, value) = line.split_once(':')?;
    let name = name.trim();
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii();
    if name.is_empty() || !name.chars().all(fits) {
        return None;
    }
    let mut value = value.trim();
    let mut important = false;
    if let Some((v, last)) = value.rsplit_once('!')
        && last.trim().eq_ignore_ascii_case("important")
    {
        (value, important) = (v.trim(), true);
    }
    let custom = name.starts_with("--");
    if value.is_empty() && !custom {
        return None;
    }
    Some(Decl {
        name: match custom {
            true => name.to_owned(),
            false => name.to_ascii_lowercase(),
        },
        value: value.to_owned(),
        important,
    })
}

/// The declarations of a `style` attribute.
pub fn declarations(text: &str) -> Vec<Decl> {
    let clean;
    let text = match text.contains("/*") {
        true => {
            clean = bare(text);
            &clean
        }
        false => text,
    };
    split(text, b';').into_iter().filter_map(decl).collect()
}

/// `@name rest`.
fn at_rule(prelude: &str) -> Option<(String, &str)> {
    let p = prelude.strip_prefix('@')?;
    let n = p
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(p.len());
    let name = p[..n].to_ascii_lowercase();
    let name = name.strip_prefix("-webkit-").unwrap_or(&name).to_owned();
    Some((name, p[n..].trim()))
}

impl Sheet {
    /// Adds the rules of `text` (without comments, see [`bare`]).
    pub fn add(&mut self, text: &str, screen: Screen) {
        self.block(text, None, u32::MAX, screen, 0);
    }

    fn layer(&mut self, name: &str) -> u32 {
        let known = self
            .layers
            .iter()
            .position(|l| l == name && !name.is_empty());
        known.unwrap_or_else(|| {
            self.layers.push(name.to_owned());
            self.layers.len() - 1
        }) as u32
    }

    /// `around`: the selector of the rule this is inside of.
    fn block(
        &mut self,
        text: &str,
        around: Option<&str>,
        layer: u32,
        screen: Screen,
        depth: usize,
    ) {
        if depth > MAX_DEPTH || self.rules.len() > MAX_RULES {
            return;
        }
        let mut own = Vec::new();
        for item in items(text) {
            match item {
                Item::Line(l) => match (at_rule(l.trim()), around) {
                    (Some((n, names)), _) if n == "layer" => {
                        for n in names.split(',') {
                            self.layer(n.trim());
                        }
                    }
                    (Some(_), _) | (None, None) => {}
                    (None, Some(_)) => own.extend(decl(l)),
                },
                Item::Block(p, inside) => {
                    // Declarations before a nested rule come before it.
                    if let Some(a) = around {
                        self.rule(a, std::mem::take(&mut own), layer);
                    }
                    self.nested(p, inside, around, layer, screen, depth);
                }
            }
        }
        if let Some(a) = around {
            self.rule(a, own, layer);
        }
    }

    fn nested(
        &mut self,
        prelude: &str,
        inside: &str,
        around: Option<&str>,
        layer: u32,
        screen: Screen,
        depth: usize,
    ) {
        let Some((name, rest)) = at_rule(prelude) else {
            // Statements like `@import` without a semicolon end up here; so be it.
            let own = match around {
                Some(a) => within(a, prelude),
                None => prelude.to_owned(),
            };
            if own.len() <= MAX_SELECTOR {
                self.block(inside, Some(&own), layer, screen, depth + 1);
            }
            return;
        };
        match name.as_str() {
            "media" if applies(rest, screen) => {
                self.block(inside, around, layer, screen, depth + 1);
            }
            "supports" if !rest.to_ascii_lowercase().starts_with("not") => {
                self.block(inside, around, layer, screen, depth + 1);
            }
            "layer" => {
                let n = self.layer(rest);
                self.block(inside, around, n, screen, depth + 1);
            }
            "starting-style" => {}
            "keyframes" => {
                let mut stops: Vec<Stop> = Vec::new();
                for item in items(inside) {
                    let Item::Block(at, body) = item else {
                        continue;
                    };
                    let mut decls = declarations(body);
                    // `!important` has no place here: such a declaration is left out.
                    decls.retain(|d| !d.important);
                    for at in at.split(',') {
                        if let Some(at) = position(at.trim()) {
                            stops.push((at, decls.clone()));
                        }
                    }
                }
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                let name = rest.trim_matches(['"', '\'']).to_owned();
                self.frames.insert(name, Arc::new(stops));
            }
            "property" => {
                let all = declarations(inside);
                let v = all.into_iter().find(|d| d.name == "initial-value");
                if let Some(v) = v {
                    self.initial.push((rest.to_owned(), v.value));
                }
            }
            _ => {}
        }
    }

    fn rule(&mut self, selectors: &str, decls: Vec<Decl>, layer: u32) {
        if decls.is_empty() {
            return;
        }
        let Some(all) = selector_list(selectors, 0) else {
            return;
        };
        let decls = Arc::new(decls);
        for selector in all {
            self.rules.push(Rule {
                specificity: selector.specificity(),
                selector,
                layer,
                decls: Arc::clone(&decls),
            });
        }
    }
}

/// `from`, `to` or a percentage.
fn position(s: &str) -> Option<f64> {
    match s.to_ascii_lowercase().as_str() {
        "from" => Some(0.0),
        "to" => Some(1.0),
        s => {
            let n: f64 = s.strip_suffix('%')?.trim().parse().ok()?;
            (0.0..=100.0).contains(&n).then_some(n / 100.0)
        }
    }
}

/// The selectors `own` written inside a rule for `around`.
fn within(around: &str, own: &str) -> String {
    let parent = format!(":is({around})");
    let each = split(own, b',').into_iter().map(|s| {
        let s = s.trim();
        match s.contains('&') {
            true => s.replace('&', &parent),
            false => format!("{parent} {s}"),
        }
    });
    each.collect::<Vec<_>>().join(",")
}

/// Whether a media query (a list of them) holds on a screen of this size, in light colours.
pub fn applies(query: &str, screen: Screen) -> bool {
    let q = query.trim().to_ascii_lowercase();
    q.is_empty() || split(&q, b',').into_iter().any(|q| holds(q, screen))
}

fn holds(query: &str, screen: Screen) -> bool {
    let all: Vec<&str> = words(query);
    let (not, all) = match all.first() {
        Some(&"not") => (true, &all[1..]),
        Some(&"only") => (false, &all[1..]),
        _ => (false, &all[..]),
    };
    let mut ok = true;
    let mut either = false;
    for (i, w) in all.iter().enumerate() {
        let yes = match *w {
            "and" => continue,
            "or" => {
                either = true;
                continue;
            }
            "screen" | "all" => true,
            w => w
                .strip_prefix('(')
                .and_then(|w| w.strip_suffix(')'))
                .is_some_and(|f| feature(f.trim(), screen)),
        };
        let yes = match i > 0 && all[i - 1] == "not" {
            true => !yes,
            false => yes,
        };
        ok = if either { ok || yes } else { ok && yes };
    }
    ok != not
}

fn feature(f: &str, screen: Screen) -> bool {
    if f.starts_with('(') || f.starts_with("not ") {
        return holds(f, screen);
    }
    let px = |v: &str| crate::value::px(v.trim(), screen);
    if let Some((name, v)) = f.split_once(':') {
        let v = v.trim();
        return match name.trim() {
            "min-width" => px(v).is_some_and(|v| screen.width >= v),
            "max-width" => px(v).is_some_and(|v| screen.width <= v),
            "min-height" => px(v).is_some_and(|v| screen.height >= v),
            "max-height" => px(v).is_some_and(|v| screen.height <= v),
            "orientation" => (v == "portrait") == (screen.height >= screen.width),
            "prefers-color-scheme" => v == "light",
            "hover" | "any-hover" => v == "hover",
            "pointer" | "any-pointer" => v == "fine",
            "scripting" => v == "none",
            n => n.starts_with("prefers-") && v == "no-preference",
        };
    }
    // `width >= 600px`, `400px <= width <= 700px`.
    let mut parts = Vec::new();
    let mut rest = f;
    while let Some(i) = rest.find(['<', '>', '=']) {
        let n = 1 + usize::from(rest[i + 1..].starts_with('='));
        parts.push((rest[..i].trim(), &rest[i..i + n]));
        rest = &rest[i + n..];
    }
    if parts.is_empty() {
        return matches!(f, "width" | "height" | "color" | "hover" | "pointer");
    }
    let size = |s: &str| match s {
        "width" => Some(screen.width),
        "height" => Some(screen.height),
        s => px(s),
    };
    let ends = parts.iter().skip(1).map(|p| p.0).chain([rest.trim()]);
    parts.iter().zip(ends).all(|((a, op), b)| {
        size(a).zip(size(b)).is_some_and(|(a, b)| match *op {
            "<" => a < b,
            "<=" => a <= b,
            ">" => a > b,
            ">=" => a >= b,
            _ => a == b,
        })
    })
}

// --- Selectors ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Link {
    Inside,
    Child,
    Next,
    Later,
}

/// Compounds from right to left, each with how the one before it (on its left) is linked.
#[derive(Clone, Debug, PartialEq)]
pub struct Complex {
    last: Vec<Test>,
    before: Vec<(Link, Vec<Test>)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Test {
    Type(String),
    Id(String),
    Class(String),
    Attr(String, Option<(u8, String, bool)>),
    /// `an+b`, from the end, among those of its type.
    Nth(i64, i64, bool, bool),
    Empty,
    Root,
    Is(Vec<Complex>),
    /// `:where()`: like `:is()` without weight.
    Where(Vec<Complex>),
    Not(Vec<Complex>),
    Has(Vec<(Link, Complex)>),
    /// Nothing is hovered, clicked or typed in, and nothing comes before an element.
    Never,
}

/// What the rightmost compound asks for, to look rules up by.
pub enum Key<'a> {
    Id(&'a str),
    Class(&'a str),
    Type(&'a str),
    Any,
}

impl Complex {
    pub fn key(&self) -> Key<'_> {
        let mut key = Key::Any;
        for t in &self.last {
            match t {
                Test::Id(s) => return Key::Id(s),
                Test::Class(s) => key = Key::Class(s),
                Test::Type(s) if matches!(key, Key::Any) => key = Key::Type(s),
                _ => {}
            }
        }
        key
    }

    fn specificity(&self) -> [u32; 3] {
        let mut s = [0; 3];
        let tests = self.before.iter().flat_map(|b| &b.1).chain(&self.last);
        for t in tests {
            let add = match t {
                Test::Id(_) => [1, 0, 0],
                Test::Type(_) => [0, 0, 1],
                Test::Is(v) | Test::Not(v) => heaviest(v.iter()),
                Test::Has(v) => heaviest(v.iter().map(|h| &h.1)),
                Test::Where(_) => [0; 3],
                _ => [0, 1, 0],
            };
            for (a, b) in s.iter_mut().zip(add) {
                *a += b;
            }
        }
        s
    }

    pub fn matches(&self, tree: &Tree, i: usize) -> bool {
        all(&self.last, tree, i) && self.left(tree, i, 0)
    }

    fn left(&self, tree: &Tree, i: usize, n: usize) -> bool {
        let Some((link, tests)) = self.before.get(n) else {
            return true;
        };
        let ok = |k: usize| all(tests, tree, k) && self.left(tree, k, n + 1);
        let el = &tree.els[i];
        match link {
            Link::Child => el.parent.is_some_and(ok),
            Link::Inside => {
                let up = |k: &usize| tree.els[*k].parent;
                std::iter::successors(el.parent, up).any(ok)
            }
            Link::Next => tree.siblings(i).0.last().copied().is_some_and(ok),
            Link::Later => tree.siblings(i).0.iter().rev().copied().any(ok),
        }
    }
}

fn heaviest<'a>(v: impl Iterator<Item = &'a Complex>) -> [u32; 3] {
    v.map(Complex::specificity).max().unwrap_or_default()
}

fn all(tests: &[Test], tree: &Tree, i: usize) -> bool {
    tree.looks.go_on() && tests.iter().all(|t| t.holds(tree, i))
}

impl Test {
    fn holds(&self, tree: &Tree, i: usize) -> bool {
        let el = &tree.els[i];
        let any = |v: &[Complex]| v.iter().any(|c| c.matches(tree, i));
        match self {
            Test::Type(s) => el.tag == *s,
            Test::Id(s) => el.attr("id") == Some(s),
            Test::Class(s) => {
                let c = el.attr("class");
                c.is_some_and(|c| c.split_ascii_whitespace().any(|c| c == s))
            }
            Test::Attr(name, how) => el.attr(name).is_some_and(|v| match how {
                None => true,
                Some((op, want, false)) => compare(*op, v, want),
                Some((op, want, true)) => {
                    compare(*op, &v.to_ascii_lowercase(), &want.to_ascii_lowercase())
                }
            }),
            Test::Nth(a, b, end, typed) => {
                let n = tree.beside(i, *end, *typed) as i64 + 1 - b;
                match a {
                    0 => n == 0,
                    a => n % a == 0 && n / a >= 0,
                }
            }
            Test::Empty => el.kids.is_empty() && !el.has_text,
            Test::Root => el.parent.is_none(),
            Test::Is(v) | Test::Where(v) => any(v),
            Test::Not(v) => !any(v),
            Test::Has(v) => v.iter().any(|(link, c)| tree.near(i, *link as u8, c)),
            Test::Never => false,
        }
    }
}

fn compare(op: u8, v: &str, want: &str) -> bool {
    match op {
        b'~' => v.split_ascii_whitespace().any(|v| v == want),
        b'|' => v
            .strip_prefix(want)
            .is_some_and(|r| r.is_empty() || r.starts_with('-')),
        b'^' => !want.is_empty() && v.starts_with(want),
        b'$' => !want.is_empty() && v.ends_with(want),
        b'*' => !want.is_empty() && v.contains(want),
        _ => v == want,
    }
}

impl Tree {
    /// `:has()`: an element linked that way to `i` that `c` matches.
    fn near(&self, i: usize, link: u8, c: &Complex) -> bool {
        const CHILD: u8 = Link::Child as u8;
        const NEXT: u8 = Link::Next as u8;
        const LATER: u8 = Link::Later as u8;
        let fits = |k: &usize| c.matches(self, *k);
        match link {
            CHILD => self.els[i].kids.iter().any(fits),
            NEXT => self.siblings(i).1.first().is_some_and(fits),
            LATER => self.siblings(i).1.iter().any(fits),
            _ => {
                let mut open = self.els[i].kids.clone();
                while let Some(k) = open.pop() {
                    if fits(&k) {
                        return true;
                    }
                    open.extend(&self.els[k].kids);
                }
                false
            }
        }
    }
}

/// `None` when one of them can't be read: the whole rule is left out then.
fn selector_list(text: &str, depth: usize) -> Option<Vec<Complex>> {
    split(text, b',')
        .into_iter()
        .map(|s| complex(s, depth))
        .collect()
}

/// Those of a list that can be read.
fn lenient(text: &str, depth: usize) -> Vec<Complex> {
    let all = split(text, b',').into_iter();
    all.filter_map(|s| complex(s, depth)).collect()
}

fn complex(text: &str, depth: usize) -> Option<Complex> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut r = Reader {
        s: text.trim(),
        depth,
    };
    let mut done: Vec<(Link, Vec<Test>)> = Vec::new();
    let mut last = r.compound()?;
    loop {
        let spaced = r.s.starts_with(|c: char| c.is_ascii_whitespace());
        r.s = r.s.trim_start();
        let Some(c) = r.s.chars().next() else { break };
        let link = match c {
            '>' => Link::Child,
            '+' => Link::Next,
            '~' => Link::Later,
            _ if spaced => Link::Inside,
            _ => return None,
        };
        if link != Link::Inside {
            r.s = r.s[1..].trim_start();
        }
        done.push((link, last));
        last = r.compound()?;
    }
    // Read from the left; the links are kept from the right.
    done.reverse();
    Some(Complex { last, before: done })
}

struct Reader<'a> {
    s: &'a str,
    depth: usize,
}

impl<'a> Reader<'a> {
    fn compound(&mut self) -> Option<Vec<Test>> {
        let mut out = Vec::new();
        let mut any = false;
        while let Some(c) = self.s.chars().next() {
            let test = match c {
                '*' => {
                    self.s = &self.s[1..];
                    any = true;
                    // A namespace: `svg|rect`, `*|rect`.
                    if let Some(r) = self.s.strip_prefix('|') {
                        self.s = r;
                    }
                    continue;
                }
                '#' => {
                    self.s = &self.s[1..];
                    Test::Id(self.name()?)
                }
                '.' => {
                    self.s = &self.s[1..];
                    Test::Class(self.name()?)
                }
                '[' => self.attribute()?,
                ':' => self.pseudo()?,
                c if name_char(c) || c == '\\' => {
                    if any || !out.is_empty() {
                        // `*|rect` came through above.
                        if !out.is_empty() {
                            return None;
                        }
                    }
                    let n = self.name()?;
                    if let Some(r) = self.s.strip_prefix('|') {
                        self.s = r;
                        any = true;
                        continue;
                    }
                    Test::Type(n)
                }
                _ => break,
            };
            any = true;
            out.push(test);
        }
        any.then_some(out)
    }

    fn name(&mut self) -> Option<String> {
        let mut out = String::new();
        let mut it = self.s.char_indices();
        let mut end = self.s.len();
        while let Some((i, c)) = it.next() {
            if name_char(c) {
                out.push(c);
            } else if c == '\\' {
                // Up to six hexadecimal digits and a space, or a character as it is.
                let rest = &self.s[i + 1..];
                let n = rest
                    .bytes()
                    .take(6)
                    .take_while(u8::is_ascii_hexdigit)
                    .count();
                if n == 0 {
                    out.push(it.next()?.1);
                    continue;
                }
                let code = u32::from_str_radix(&rest[..n], 16).ok()?;
                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                for _ in 0..n {
                    it.next();
                }
                if rest[n..].starts_with(' ') {
                    it.next();
                }
            } else {
                end = i;
                break;
            }
        }
        self.s = &self.s[end..];
        (!out.is_empty()).then_some(out)
    }

    /// What is between the brackets the text starts with.
    fn inside(&mut self, close: u8) -> Option<&'a str> {
        let b = self.s.as_bytes();
        let open = b[0];
        let (mut i, mut depth) = (0, 0);
        while i < b.len() {
            match b[i] {
                q @ (b'"' | b'\'') => {
                    i = string_end(b, i, q);
                    continue;
                }
                b'\\' => i += 1,
                c if c == open => depth += 1,
                c if c == close => {
                    depth -= 1;
                    if depth == 0 {
                        let s = self.s;
                        self.s = &s[i + 1..];
                        return Some(&s[1..i]);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    fn attribute(&mut self) -> Option<Test> {
        let s = self.inside(b']')?.trim();
        let Some(eq) = s.find('=') else {
            return Some(Test::Attr(local(s), None));
        };
        let (name, value) = (&s[..eq], s[eq + 1..].trim());
        let (name, op) = match name.as_bytes().last()? {
            c @ (b'~' | b'|' | b'^' | b'$' | b'*') => (&name[..eq - 1], *c),
            _ => (name, b'='),
        };
        let q = value.chars().next()?;
        let (value, rest) = match q {
            '"' | '\'' => value[1..].split_once(q)?,
            _ => value.split_once(' ').unwrap_or((value, "")),
        };
        let loose = rest.trim().eq_ignore_ascii_case("i");
        let how = (op, value.to_owned(), loose);
        Some(Test::Attr(local(name.trim()), Some(how)))
    }

    fn pseudo(&mut self) -> Option<Test> {
        self.s = &self.s[1..];
        if let Some(r) = self.s.strip_prefix(':') {
            self.s = r;
            self.name()?;
            if self.s.starts_with('(') {
                self.inside(b')')?;
            }
            return Some(Test::Never);
        }
        let name = self.name()?.to_ascii_lowercase();
        let args = match self.s.starts_with('(') {
            true => Some(self.inside(b')')?.trim()),
            false => None,
        };
        let d = self.depth + 1;
        Some(match (name.as_str(), args) {
            ("first-child", _) => Test::Nth(0, 1, false, false),
            ("last-child", _) => Test::Nth(0, 1, true, false),
            ("first-of-type", _) => Test::Nth(0, 1, false, true),
            ("last-of-type", _) => Test::Nth(0, 1, true, true),
            ("only-child", _) => Test::Is(vec![both(false)]),
            ("only-of-type", _) => Test::Is(vec![both(true)]),
            ("nth-child", Some(a)) => nth(a, false, false)?,
            ("nth-last-child", Some(a)) => nth(a, true, false)?,
            ("nth-of-type", Some(a)) => nth(a, false, true)?,
            ("nth-last-of-type", Some(a)) => nth(a, true, true)?,
            ("empty", _) => Test::Empty,
            ("root" | "scope", _) => Test::Root,
            ("is" | "matches" | "-webkit-any", Some(a)) => Test::Is(lenient(a, d)),
            ("where", Some(a)) => Test::Where(lenient(a, d)),
            ("not", Some(a)) => Test::Not(selector_list(a, d)?),
            ("has", Some(a)) => {
                let one = |s: &str| {
                    let s = s.trim();
                    let (link, s) = match s.chars().next()? {
                        '>' => (Link::Child, &s[1..]),
                        '+' => (Link::Next, &s[1..]),
                        '~' => (Link::Later, &s[1..]),
                        _ => (Link::Inside, s),
                    };
                    Some((link, complex(s, d)?))
                };
                Test::Has(split(a, b',').into_iter().filter_map(one).collect())
            }
            ("before" | "after" | "first-line" | "first-letter", _) => Test::Never,
            (
                "hover" | "active" | "focus" | "focus-within" | "focus-visible" | "visited"
                | "target" | "checked" | "disabled" | "enabled" | "link" | "any-link" | "lang"
                | "dir" | "host" | "fullscreen" | "defined" | "target-within",
                _,
            ) => Test::Never,
            _ => return None,
        })
    }
}

/// The first and the last at once.
fn both(typed: bool) -> Complex {
    Complex {
        last: vec![Test::Nth(0, 1, false, typed), Test::Nth(0, 1, true, typed)],
        before: Vec::new(),
    }
}

/// `xlink:href` and `*|href` are kept as `href`.
fn local(name: &str) -> String {
    let n = name.rsplit([':', '|']).next().unwrap_or(name);
    n.replace('\\', "").trim().to_owned()
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii()
}

fn nth(s: &str, end: bool, typed: bool) -> Option<Test> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let s = s.to_ascii_lowercase();
    let (a, b) = match s.as_str() {
        "odd" => (2, 1),
        "even" => (2, 0),
        s => match s.split_once('n') {
            None => (0, s.parse().ok()?),
            Some((a, b)) => {
                let a = match a {
                    "" | "+" => 1,
                    "-" => -1,
                    a => a.parse().ok()?,
                };
                (a, if b.is_empty() { 0 } else { b.parse().ok()? })
            }
        },
    };
    Some(Test::Nth(a, b, end, typed))
}
