//! KiCad 5 and older schematics (`EESchema Schematic File`, `.sch`) and symbol libraries
//! (`EESchema-LIBRARY`, `.lib`), rewritten as the S-expressions KiCad 6 stores, so the reader
//! of those draws both.
//!
//! The old format is lines of fields: positions in mils (sheets y down, symbols y up), a
//! placement as a 2×2 matrix, and the symbols in the project's cache library beside the
//! schematic (`project-cache.lib`) instead of in it.

use std::collections::HashMap;
use std::fmt::Write as _;

/// The name asked of the resolver for the project's cache library: every other name it is
/// asked for is a file's.
pub const CACHE: &str = "*-cache.lib";

/// Most lines of one item (a sheet's pins, a symbol's fields) and most symbols of a library.
const MAX_SYMBOLS: usize = 200_000;

/// Millimetres of `v` mils.
fn mm(v: f64) -> f64 {
    let r = (v * 0.0254 * 1e6).round() / 1e6;
    if r == 0.0 { 0.0 } else { r }
}

/// The fields of a line: blank separated, or in double quotes (with `\"`).
pub(crate) fn fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        if c.is_whitespace() {
            continue;
        }
        let mut s = String::new();
        if c == '"' {
            while let Some(c) = it.next() {
                match c {
                    '"' => break,
                    '\\' => match it.next() {
                        Some('n') => s.push('\n'),
                        Some(e) => s.push(e),
                        None => {}
                    },
                    c => s.push(c),
                }
            }
        } else {
            s.push(c);
            while let Some(c) = it.next_if(|c| !c.is_whitespace()) {
                s.push(c);
            }
        }
        out.push(s);
    }
    out
}

pub(crate) fn num(f: &[String], i: usize) -> f64 {
    f.get(i)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// The numbers a line holds, or none when one of the first `n` is missing.
fn numbers(line: &str, n: usize) -> Option<Vec<f64>> {
    let v: Vec<f64> = line
        .split_whitespace()
        .map_while(|s| s.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect();
    (v.len() >= n).then_some(v)
}

/// `s` as a quoted string of an S-expression.
pub(crate) fn quote(s: &str) -> String {
    let mut q = String::with_capacity(s.len() + 2);
    q.push('"');
    for c in s.chars() {
        match c {
            '"' => q.push_str("\\\""),
            '\\' => q.push_str("\\\\"),
            '\n' => q.push_str("\\n"),
            '\r' => {}
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

/// Overbars as KiCad 6 marks them (`~{RESET}`), from the tildes that start and end them in
/// older files (`~RESET~`; a space or a closing bracket ends one too, and two tildes are one).
pub fn markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut over = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '~' if it.peek() == Some(&'~') => {
                it.next();
                out.push('~');
            }
            // Marked the new way already.
            '~' if it.peek() == Some(&'{') => return s.to_owned(),
            '~' => {
                out.push_str(if over { "}" } else { "~{" });
                over = !over;
            }
            ' ' | '}' | ')' if over => {
                over = false;
                out.push('}');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    if over {
        out.push('}');
    }
    // An overbar over nothing (a pin named "~").
    out.replace("~{}", "")
}

fn effects(size: f64, bold: bool, italic: bool, justify: &str, hide: bool) -> String {
    let s = mm(if size > 0.0 { size } else { 50.0 });
    format!(
        "(effects (font (size {s} {s}){}{}){}{})",
        if bold { " bold" } else { "" },
        if italic { " italic" } else { "" },
        if justify.is_empty() {
            String::new()
        } else {
            format!(" (justify {justify})")
        },
        if hide { " hide" } else { "" },
    )
}

/// `L`/`R` and `T`/`B` as a justification.
pub(crate) fn justify(h: Option<char>, v: Option<char>) -> String {
    let h = match h {
        Some('L') => "left",
        Some('R') => "right",
        _ => "",
    };
    let v = match v {
        Some('T') => "top",
        Some('B') => "bottom",
        _ => "",
    };
    [h, v]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The symbols of `EESchema-LIBRARY` files, by name (aliases too), each as the S-expression
/// of a KiCad 6 library symbol without its opening `(symbol "name"`.
#[derive(Default)]
pub struct Library {
    symbols: HashMap<String, std::rc::Rc<str>>,
    /// The files read already.
    read: Vec<String>,
    /// No cache library was found.
    no_cache: bool,
}

impl Library {
    /// Adds the symbols of the library `text`; ones already there stay.
    pub fn add(&mut self, text: &str) {
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if !line.starts_with("DEF ") {
                continue;
            }
            if self.symbols.len() >= MAX_SYMBOLS {
                return;
            }
            let def = fields(line);
            let mut names = vec![def.get(1).cloned().unwrap_or_default()];
            let mut body = String::new();
            for line in lines.by_ref() {
                if line.starts_with("ENDDEF") {
                    break;
                }
                if let Some(a) = line.strip_prefix("ALIAS ") {
                    names.extend(a.split_whitespace().map(str::to_owned));
                }
                draw(line, &mut body);
            }
            let flag = |i: usize, c: &str| def.get(i).is_some_and(|s| s.starts_with(c));
            let text = format!(
                "{} (pin_names (offset {}){}){} (symbol \"s_{}_0\"){body})",
                if flag(9, "P") { " (power)" } else { "" },
                mm(num(&def, 4)),
                if flag(6, "N") { " hide" } else { "" },
                if flag(5, "N") {
                    " (pin_numbers hide)"
                } else {
                    ""
                },
                num(&def, 7).clamp(1.0, 1e6) as u32,
            );
            let text: std::rc::Rc<str> = text.into();
            for n in names {
                // A leading tilde: the value is not shown.
                let n = n.trim_start_matches('~').to_owned();
                self.symbols.entry(n).or_insert_with(|| text.clone());
            }
        }
    }

    /// Reads what `text` (a schematic) needs through `resolve`: the project's cache first,
    /// then, for symbols it lacks, the libraries the project keeps beside it.
    pub fn fill(&mut self, text: &str, resolve: &dyn Fn(&str) -> Option<Vec<u8>>) {
        let take = |lib: &mut Library, name: &str| {
            if lib.read.iter().any(|r| r == name) {
                return None;
            }
            lib.read.push(name.to_owned());
            resolve(name)
        };
        let first = self.read.is_empty();
        match take(self, CACHE) {
            Some(b) => self.add(&crate::text_of(&b)),
            None if first => self.no_cache = true,
            None => {}
        }
        let lacks = |lib: &Library| {
            text.lines().any(|l| {
                l.strip_prefix("L ")
                    .and_then(|l| l.split_whitespace().next())
                    .is_some_and(|id| lib.find(&id.replace('~', " ")).is_none())
            })
        };
        if !lacks(self) {
            return;
        }
        let named = take(self, "sym-lib-table")
            .map(|b| table(&crate::text_of(&b)))
            .unwrap_or_default();
        for nick in nicknames(text) {
            let file = named
                .iter()
                .find(|(n, _)| *n == nick)
                .map_or_else(|| format!("{nick}.lib"), |(_, f)| f.clone());
            if let Some(b) = take(self, &file) {
                self.add(&crate::text_of(&b));
            }
        }
    }

    /// Whether the project's own library was found (always so for KiCad 6, which has it in the
    /// schematic).
    pub fn has_cache(&self) -> bool {
        !self.no_cache
    }

    /// The name here of the symbol a schematic calls `id` (`Device:R`): the cache joins the
    /// library's name with an underscore, KiCad 4 has the symbol's alone.
    fn find(&self, id: &str) -> Option<&str> {
        let own = id.rsplit(':').next().unwrap_or(id);
        [
            id.replace([':', '/'], "_"),
            id.replace(':', "_"),
            own.replace('/', "_"),
            own.to_owned(),
        ]
        .iter()
        .find_map(|k| self.symbols.get_key_value(k.as_str()))
        .or_else(|| {
            let own = own.to_lowercase();
            self.symbols.iter().find(|(k, _)| k.to_lowercase() == own)
        })
        .map(|(k, _)| k.as_str())
    }
}

/// A whole library `text` as KiCad 6 writes it, its symbols by name.
pub fn library(text: &str) -> String {
    let mut all = Library::default();
    all.add(text);
    let places = places(text);
    let mut names: Vec<&String> = all.symbols.keys().collect();
    names.sort_unstable();
    let mut out = String::from("(kicad_symbol_lib (version 0)");
    for n in names {
        out += &format!("\n(symbol {}", quote(n));
        if let Some((letter, own)) = places.get(n.as_str()) {
            let shown = [("Reference", letter), ("Value", n)];
            for ((name, s), at) in shown.into_iter().zip(own) {
                out += &format!(" (property \"{name}\" {} {at})", quote(s));
            }
        }
        out += &all.symbols[n];
    }
    out + ")"
}

/// By a symbol's name (aliases too): the letter of its reference, and where its reference and
/// its value are and how they look.
fn places(text: &str) -> HashMap<String, (String, Vec<String>)> {
    let mut out = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut own = (String::new(), Vec::new());
    for line in text.lines() {
        let f = fields(line);
        match f.first().map(String::as_str) {
            Some("DEF") => {
                names = f.get(1).cloned().into_iter().collect();
                own = (f.get(2).cloned().unwrap_or_default(), Vec::new());
            }
            Some("ALIAS") => names.extend(f.iter().skip(1).cloned()),
            Some("F0" | "F1") => {
                let is = |i: usize, s: &str| f.get(i).is_some_and(|f| f == s);
                let first = |i: usize| f.get(i).and_then(|s| s.chars().next());
                own.1.push(format!(
                    "(at {} {} {}) {}",
                    mm(num(&f, 2)),
                    mm(num(&f, 3)),
                    if is(5, "V") { 90 } else { 0 },
                    effects(
                        num(&f, 4),
                        false,
                        false,
                        &justify(first(7), first(8)),
                        is(6, "I")
                    ),
                ));
            }
            Some("ENDDEF") => {
                for n in names.drain(..) {
                    let n = n.trim_start_matches('~').to_owned();
                    out.entry(n).or_insert_with(|| own.clone());
                }
            }
            _ => {}
        }
    }
    out
}

/// One line of a symbol's drawing, as a sub-symbol of its unit and body style.
fn draw(line: &str, out: &mut String) {
    let f = fields(line);
    let Some(kind) = f.first() else { return };
    let n = |i| num(&f, i);
    let stroke = |w: f64| format!("(stroke (width {}))", mm(w));
    let fill = |s: Option<&String>| match s.map(String::as_str) {
        Some("F") => " (fill (type outline))",
        Some("f") => " (fill (type background))",
        _ => "",
    };
    let xy = |x: f64, y: f64| format!("{} {}", mm(x), mm(y));
    let (unit, style, item) = match kind.as_str() {
        "A" if f.len() >= 9 => {
            let (cx, cy, r) = (n(1), n(2), n(3));
            // Tenths of a degree. The arc is the shorter way round, half a circle clockwise.
            let (a, b) = (n(4).rem_euclid(3600.0), n(5).rem_euclid(3600.0));
            let mut sweep = (b - a).rem_euclid(3600.0);
            if sweep >= 1800.0 {
                sweep -= 3600.0;
            }
            if sweep == 0.0 || r <= 0.0 {
                return;
            }
            let at = |t: f64| {
                let t = (t / 10.0).to_radians();
                xy(cx + r * t.cos(), cy + r * t.sin())
            };
            (
                n(6),
                n(7),
                format!(
                    "(arc (start {}) (mid {}) (end {}) {}{})",
                    at(a),
                    at(a + sweep / 2.0),
                    at(a + sweep),
                    stroke(n(8)),
                    fill(f.get(9))
                ),
            )
        }
        "C" if f.len() >= 7 => (
            n(4),
            n(5),
            format!(
                "(circle (center {}) (radius {}) {}{})",
                xy(n(1), n(2)),
                mm(n(3)),
                stroke(n(6)),
                fill(f.get(7))
            ),
        ),
        "S" if f.len() >= 8 => (
            n(5),
            n(6),
            format!(
                "(rectangle (start {}) (end {}) {}{})",
                xy(n(1), n(2)),
                xy(n(3), n(4)),
                stroke(n(7)),
                fill(f.get(8))
            ),
        ),
        "P" | "B" if f.len() >= 5 => {
            let count = (n(1).max(0.0) as usize).min((f.len() - 5) / 2);
            let mut pts = String::new();
            for i in 0..count {
                let _ = write!(pts, " (xy {})", xy(n(5 + 2 * i), n(6 + 2 * i)));
            }
            let name = if kind == "B" { "bezier" } else { "polyline" };
            (
                n(2),
                n(3),
                format!(
                    "({name} (pts{pts}) {}{})",
                    stroke(n(4)),
                    fill(f.get(5 + 2 * count))
                ),
            )
        }
        "T" if f.len() >= 9 => {
            // Blanks are tildes, unless the text is in quotes.
            let text = if line.contains('"') {
                markup(&f[8])
            } else {
                f[8].replace('~', " ")
            };
            let c = |i: usize| f.get(i).and_then(|s| s.chars().next());
            (
                n(6),
                n(7),
                format!(
                    "(text {} (at {} {}) {})",
                    quote(&text),
                    xy(n(2), n(3)),
                    if (n(1) / 900.0).round().rem_euclid(2.0) == 1.0 {
                        90
                    } else {
                        0
                    },
                    effects(
                        n(4),
                        f.get(10).is_some_and(|b| b == "1"),
                        f.get(9).is_some_and(|i| i == "Italic"),
                        &justify(c(11), c(12)),
                        n(5) != 0.0,
                    )
                ),
            )
        }
        "X" if f.len() >= 12 => {
            let angle = match f[6].as_str() {
                "L" => 180,
                "U" => 90,
                "D" => 270,
                _ => 0,
            };
            let shape = f.get(12).map_or("", String::as_str);
            let (hidden, shape) = match shape.strip_prefix('N') {
                Some(s) => (true, s),
                None => (false, shape),
            };
            let shape = match shape {
                "I" => "inverted",
                "C" => "clock",
                "CI" | "IC" => "inverted_clock",
                "L" => "input_low",
                "CL" => "clock_low",
                "V" => "output_low",
                "F" => "edge_clock_high",
                "X" => "non_logic",
                _ => "line",
            };
            (
                n(9),
                n(10),
                format!(
                    "(pin passive {shape} (at {} {angle}) (length {}){} (name {} {}) (number {} {}))",
                    xy(n(3), n(4)),
                    mm(n(5)),
                    if hidden { " hide" } else { "" },
                    quote(&markup(&f[1])),
                    effects(n(8), false, false, "", false),
                    quote(f[2].trim_matches('~')),
                    effects(n(7), false, false, "", false),
                ),
            )
        }
        _ => return,
    };
    let _ = write!(
        out,
        " (symbol \"s_{}_{}\" {item})",
        unit.max(0.0) as u32,
        style.max(0.0) as u32
    );
}

/// Whether a schematic's last lines hold its end mark (spelt this way by KiCad).
pub fn ends(tail: &str) -> bool {
    tail.lines().any(|l| l.starts_with("$EndSCHEMAT"))
}

/// The library files a project names beside it: `sym-lib-table`'s own ones, by nickname.
pub fn table(text: &str) -> Vec<(String, String)> {
    let Ok(root) = crate::sexpr::parse(text) else {
        return Vec::new();
    };
    root.children("lib")
        .filter_map(|l| {
            let uri = l.value("uri")?;
            let file = ["${KIPRJMOD}/", "$(KIPRJMOD)/"]
                .iter()
                .find_map(|p| uri.strip_prefix(p))?;
            Some((l.value("name")?.to_owned(), file.to_owned()))
        })
        .collect()
}

/// The library nicknames the schematic `text` takes its symbols from.
pub fn nicknames(text: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in text.lines() {
        let name = if let Some(id) = l.strip_prefix("L ") {
            id.split_once(':').map(|(n, _)| n)
        } else {
            l.strip_prefix("LIBS:").map(str::trim)
        };
        if let Some(n) = name.filter(|n| !n.is_empty())
            && v.len() < 256
            && !v.iter().any(|x| x == n)
        {
            v.push(n.to_owned());
        }
    }
    v
}

/// A placement's matrix as KiCad 6's turn and mirror.
fn turn(m: [f64; 4]) -> (u32, &'static str) {
    // From the library (y up) to the sheet as shown (y up).
    let want = [m[0], m[1], -m[2], -m[3]];
    for (deg, c, s) in [
        (0, 1.0, 0.0),
        (90, 0.0, 1.0),
        (180, -1.0, 0.0),
        (270, 0.0, -1.0),
    ] {
        for (mirror, sx, sy) in [("", 1.0, 1.0), ("x", 1.0, -1.0), ("y", -1.0, 1.0)] {
            if want == [sx * c, -sx * s, sy * s, sy * c] {
                return (deg, mirror);
            }
        }
    }
    (0, "")
}

/// The schematic `text` (one sheet) as KiCad 6 stores it, with the symbols it uses from `lib`.
pub fn schematic(text: &str, lib: &Library) -> String {
    let mut out = String::new();
    let mut used: Vec<String> = Vec::new();
    let mut lines = text.lines();
    let version = lines
        .by_ref()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| l.trim_end().rsplit(' ').next())
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    while let Some(line) = lines.next() {
        let f = fields(line);
        let Some(first) = f.first().map(String::as_str) else {
            continue;
        };
        match first {
            "$Descr" => descr(&f, &mut lines, &mut out),
            "$Comp" => component(&mut lines, lib, &mut used, &mut out),
            "$Sheet" => sheet(&mut lines, &mut out),
            "$Bitmap" => {
                picture(&mut lines, &mut out);
            }
            "Wire" | "Entry" => {
                let Some(v) = lines.next().and_then(|l| numbers(l, 4)) else {
                    continue;
                };
                wire(first, &f, &v, &mut out);
            }
            "Connection" | "NoConn" => {
                let kind = if first == "NoConn" {
                    "no_connect"
                } else {
                    "junction"
                };
                let _ = write!(out, " ({kind} (at {} {}))", mm(num(&f, 2)), mm(num(&f, 3)));
            }
            "Text" => {
                let Some(s) = lines.next() else { break };
                note(&f, s, &mut out);
            }
            _ => {}
        }
    }
    let mut libs = String::new();
    for name in &used {
        if let Some(body) = lib.symbols.get(name) {
            let _ = write!(libs, " (symbol {}{body}", quote(name));
        }
    }
    format!("(kicad_sch (version {version}) (uuid root) (lib_symbols{libs}){out})")
}

/// The lines of a `$Bitmap`: where it is, its scale and its bytes in hexadecimal.
fn picture(lines: &mut std::str::Lines<'_>, out: &mut String) {
    let (mut at, mut scale, mut data, mut inside) = ((0.0, 0.0), 1.0, Vec::new(), false);
    for l in lines {
        let f = fields(l);
        match f.first().map_or("", String::as_str) {
            "$EndBitmap" => break,
            "Pos" => at = (mm(num(&f, 1)), mm(num(&f, 2))),
            "Scale" => scale = num(&f, 1),
            "Data" => inside = true,
            "EndData" => inside = false,
            _ if inside => {
                data.extend(f.iter().filter_map(|h| u8::from_str_radix(h, 16).ok()));
            }
            _ => {}
        }
    }
    let _ = write!(
        out,
        " (image (at {} {}) (scale {scale}) (data {}))",
        at.0,
        at.1,
        crate::geom::to_base64(&data)
    );
}

/// `$Descr A4 11693 8268 [portrait]` and the title block's lines.
fn descr<'a>(f: &[String], lines: &mut impl Iterator<Item = &'a str>, out: &mut String) {
    let name = f.get(1).map_or("A4", String::as_str);
    let portrait = f.iter().skip(4).any(|s| s == "portrait");
    if name == "User" {
        let _ = write!(out, " (paper \"User\" {} {})", mm(num(f, 2)), mm(num(f, 3)));
    } else {
        let flag = if portrait { " portrait" } else { "" };
        let _ = write!(out, " (paper {}{flag})", quote(name));
    }
    let mut block = String::new();
    for l in lines {
        let f = fields(l);
        let Some(k) = f.first() else { continue };
        if k == "$EndDescr" {
            break;
        }
        let v = f.get(1).map_or("", String::as_str);
        let key = match k.as_str() {
            "Title" => "title",
            "Date" => "date",
            "Rev" => "rev",
            "Comp" => "company",
            c => {
                if let Some(n) = c.strip_prefix("Comment").and_then(|n| n.parse::<u8>().ok())
                    && !v.is_empty()
                {
                    let _ = write!(block, " (comment {n} {})", quote(v));
                }
                continue;
            }
        };
        if !v.is_empty() {
            let _ = write!(block, " ({key} {})", quote(v));
        }
    }
    let _ = write!(out, " (title_block{block})");
}

fn wire(first: &str, f: &[String], v: &[f64], out: &mut String) {
    let (x1, y1, x2, y2) = (mm(v[0]), mm(v[1]), mm(v[2]), mm(v[3]));
    let layer = f.get(1).map_or("Wire", String::as_str);
    if first == "Entry" {
        let _ = write!(
            out,
            " (bus_entry (at {x1} {y1}) (size {} {}))",
            mm(v[2] - v[0]),
            mm(v[3] - v[1])
        );
        return;
    }
    // `style dashed`, `width 20`, `rgb(0, 0, 0)` after the kind.
    let after = |k: &str| f.iter().position(|s| s == k).and_then(|i| f.get(i + 1));
    let mut stroke = String::new();
    if let Some(w) = after("width").and_then(|w| w.parse::<f64>().ok()) {
        let _ = write!(stroke, " (width {})", mm(w));
    }
    let kind = match after("style").map(String::as_str) {
        Some("solid") => "solid",
        Some("dotted") => "dot",
        Some("dash_dot" | "dashdot") => "dash_dot",
        Some("dashed") => "dash",
        // Graphic lines were dashed when nothing else was said.
        _ if layer == "Notes" => "dash",
        _ => "solid",
    };
    let _ = write!(stroke, " (type {kind})");
    let line = f.join(" ");
    if let Some((_, rest)) = line.split_once("rgb") {
        let c: Vec<u8> = rest
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|s| s.parse().ok())
            .collect();
        if let [r, g, b, ..] = c[..] {
            let _ = write!(stroke, " (color {r} {g} {b} 1)");
        }
    }
    let name = match layer {
        "Bus" => "bus",
        "Notes" => "polyline",
        _ => "wire",
    };
    let _ = write!(
        out,
        " ({name} (pts (xy {x1} {y1}) (xy {x2} {y2})) (stroke{stroke}))"
    );
}

/// `Text Notes|Label|GLabel|HLabel x y orientation size [shape] italic bold`, then the text.
fn note(f: &[String], s: &str, out: &mut String) {
    let kind = f.get(1).map_or("", String::as_str);
    let flags = matches!(kind, "GLabel" | "HLabel");
    let mut o = num(f, 4).max(0.0) as u32 % 4;
    if flags && o.is_multiple_of(2) {
        // These count the way the label points, the others the way the text runs.
        o = 2 - o;
    }
    let i = if flags { 7 } else { 6 };
    let italic = f.get(i).is_some_and(|s| s == "Italic");
    let bold = num(f, i + 1) > 0.0;
    let text = quote(&markup(&s.replace("\\n", "\n")));
    let (x, y) = (mm(num(f, 2)), mm(num(f, 3)));
    if kind == "Notes" {
        let just = if o < 2 { "left bottom" } else { "right bottom" };
        let _ = write!(
            out,
            " (text {text} (at {x} {y} {}) {})",
            if o % 2 == 1 { 90 } else { 0 },
            effects(num(f, 5), bold, italic, just, false)
        );
        return;
    }
    let (name, shape) = match kind {
        "GLabel" => ("global_label", f.get(6)),
        "HLabel" => ("hierarchical_label", f.get(6)),
        "Label" => ("label", None),
        _ => return,
    };
    let shape = match shape.map(String::as_str) {
        Some("Input") => " (shape input)",
        Some("Output") => " (shape output)",
        Some("BiDi") => " (shape bidirectional)",
        Some("3State") => " (shape tri_state)",
        _ => "",
    };
    let _ = write!(
        out,
        " ({name} {text}{shape} (at {x} {y} {}) {})",
        o * 90,
        effects(num(f, 5), bold, italic, "", false)
    );
}

fn component<'a>(
    lines: &mut impl Iterator<Item = &'a str>,
    lib: &Library,
    used: &mut Vec<String>,
    out: &mut String,
) {
    struct Field {
        name: String,
        text: String,
        vertical: bool,
        x: f64,
        y: f64,
        effects: String,
    }
    let mut id = String::new();
    let mut stamp = String::new();
    let (mut unit, mut style) = (1.0, 1.0);
    let (mut x, mut y) = (0.0, 0.0);
    let mut m = [1.0, 0.0, 0.0, -1.0];
    let mut texts: Vec<Field> = Vec::new();
    let mut paths = String::new();
    for l in lines {
        let f = fields(l);
        let Some(k) = f.first().map(String::as_str) else {
            continue;
        };
        match k {
            "$EndComp" => break,
            // Blanks in names are tildes.
            "L" => id = f.get(1).map_or(String::new(), |s| s.replace('~', " ")),
            "U" => {
                (unit, style) = (num(&f, 1).max(1.0), num(&f, 2).max(1.0));
                stamp = f.get(3).cloned().unwrap_or_default();
            }
            "P" => (x, y) = (num(&f, 1), num(&f, 2)),
            "AR" => {
                let get = |k: &str| {
                    let (_, rest) = l.split_once(k)?;
                    rest.split_once('"').map(|(v, _)| v)
                };
                if let (Some(path), Some(r)) = (get("Path=\""), get("Ref=\"")) {
                    // The sheet's path; the last step is the symbol itself.
                    let sheet = path.rsplit_once('/').map_or("", |p| p.0);
                    let part = get("Part=\"").and_then(|p| p.parse::<u32>().ok());
                    let _ = write!(
                        paths,
                        " (path {} (reference {}) (unit {}))",
                        quote(&format!("/root{sheet}")),
                        quote(r),
                        part.unwrap_or(1)
                    );
                }
            }
            "F" if f.len() >= 9 => {
                let i = num(&f, 1) as usize;
                let name = match i {
                    0 => "Reference".to_owned(),
                    1 => "Value".into(),
                    2 => "Footprint".into(),
                    3 => "Datasheet".into(),
                    _ => f.get(10).cloned().unwrap_or_else(|| format!("Field{i}")),
                };
                let ends: Vec<char> = f.get(9).map_or("", String::as_str).chars().collect();
                let text = f[2].trim_matches(' ');
                texts.push(Field {
                    name,
                    text: if text == "~" {
                        String::new()
                    } else {
                        markup(text)
                    },
                    vertical: f[3] == "V",
                    x: num(&f, 4),
                    y: num(&f, 5),
                    effects: effects(
                        num(&f, 6),
                        ends.get(2) == Some(&'B'),
                        ends.get(1) == Some(&'I'),
                        &justify(f[8].chars().next(), ends.first().copied()),
                        !f[7].ends_with('0'),
                    ),
                });
            }
            // The position once more, then the matrix.
            _ => {
                if let Some(v) = numbers(l, 4) {
                    m = [v[0], v[1], v[2], v[3]];
                }
            }
        }
    }
    let name = lib.find(&id).map(str::to_owned);
    if let Some(n) = &name
        && !used.contains(n)
    {
        used.push(n.clone());
    }
    let (deg, mirror) = turn(m);
    let mirror = if mirror.is_empty() {
        String::new()
    } else {
        format!(" (mirror {mirror})")
    };
    let _ = write!(
        out,
        " (symbol (lib_id {}) (at {} {} {deg}){mirror} (unit {}) (convert {}) (uuid {})",
        quote(name.as_deref().unwrap_or(&id)),
        mm(x),
        mm(y),
        unit as u32,
        style as u32,
        quote(&stamp),
    );
    for t in texts.iter().filter(|t| !t.text.is_empty()) {
        // Fields are placed on the symbol before it is turned.
        let (dx, dy) = (t.x - x, t.y - y);
        let _ = write!(
            out,
            " (property {} {} (at {} {} {}) {})",
            quote(&t.name),
            quote(&t.text),
            mm(x + m[0] * dx + m[1] * dy),
            mm(y + m[2] * dx + m[3] * dy),
            if t.vertical { 90 } else { 0 },
            t.effects
        );
    }
    if !paths.is_empty() {
        let _ = write!(out, " (instances (project \"\"{paths}))");
    }
    out.push(')');
}

fn sheet<'a>(lines: &mut impl Iterator<Item = &'a str>, out: &mut String) {
    let (mut x, mut y, mut w, mut h) = (0.0, 0.0, 0.0, 0.0);
    let mut stamp = String::new();
    let mut body = String::new();
    for l in lines {
        let f = fields(l);
        let Some(k) = f.first().map(String::as_str) else {
            continue;
        };
        match k {
            "$EndSheet" => break,
            "S" => (x, y, w, h) = (num(&f, 1), num(&f, 2), num(&f, 3), num(&f, 4)),
            "U" => stamp = f.get(1).cloned().unwrap_or_default(),
            "F0" => {
                let _ = write!(
                    body,
                    " (property \"Sheet name\" {} (at {} {} 0) {})",
                    quote(f.get(1).map_or("", String::as_str)),
                    mm(x),
                    mm(y - 20.0),
                    effects(num(&f, 2), false, false, "left bottom", false)
                );
            }
            "F1" => {
                let _ = write!(
                    body,
                    " (property \"Sheet file\" {} (at {} {} 0) {})",
                    quote(f.get(1).map_or("", String::as_str)),
                    mm(x),
                    mm(y + h + 20.0),
                    effects(num(&f, 2), false, false, "left top", false)
                );
            }
            _ if k.starts_with('F') && f.len() >= 7 => {
                let shape = match f[2].as_str() {
                    "I" => "input",
                    "O" => "output",
                    "B" => "bidirectional",
                    "T" => "tri_state",
                    _ => "passive",
                };
                let side = match f[3].as_str() {
                    "L" => 180,
                    "T" => 90,
                    "B" => 270,
                    _ => 0,
                };
                let _ = write!(
                    body,
                    " (pin {} {shape} (at {} {} {side}) {})",
                    quote(&markup(&f[1])),
                    mm(num(&f, 4)),
                    mm(num(&f, 5)),
                    effects(num(&f, 6), false, false, "", false)
                );
            }
            _ => {}
        }
    }
    let _ = write!(
        out,
        " (sheet (at {} {}) (size {} {}) (uuid {}){body})",
        mm(x),
        mm(y),
        mm(w),
        mm(h),
        quote(&stamp)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overbars_are_marked_the_new_way() {
        assert_eq!(markup("~RESET~"), "~{RESET}");
        assert_eq!(markup("~RD~/~WR"), "~{RD}/~{WR}");
        assert_eq!(markup("~CS 1"), "~{CS} 1");
        assert_eq!(markup("a~~b"), "a~b");
        assert_eq!(markup("~{CS}"), "~{CS}");
        assert_eq!(markup("~"), "");
    }

    #[test]
    fn placements_keep_their_turn_and_mirror() {
        // As KiCad 5 writes them: as drawn, turned three ways, and mirrored.
        assert_eq!(turn([1.0, 0.0, 0.0, -1.0]), (0, ""));
        assert_eq!(turn([-1.0, 0.0, 0.0, 1.0]), (180, ""));
        assert_eq!(turn([0.0, -1.0, -1.0, 0.0]), (90, ""));
        assert_eq!(turn([0.0, 1.0, 1.0, 0.0]), (270, ""));
        assert_eq!(turn([1.0, 0.0, 0.0, 1.0]), (0, "x"));
        assert_eq!(turn([-1.0, 0.0, 0.0, -1.0]), (0, "y"));
    }

    #[test]
    fn lines_have_quoted_fields() {
        assert_eq!(fields("F 0 \"a \\\"b\\\"\" H"), ["F", "0", "a \"b\"", "H"]);
        assert_eq!(
            nicknames("LIBS:power\nL Device:R R1\nL Device:C C1\nL GND #PWR1"),
            ["power", "Device"]
        );
        assert_eq!(
            table(
                "(sym_lib_table (lib (name a)(type Legacy)(uri ${KIPRJMOD}/lib/a.lib)) (lib (name b)(uri /x/b.lib)))"
            ),
            [("a".to_owned(), "lib/a.lib".to_owned())]
        );
    }
}
