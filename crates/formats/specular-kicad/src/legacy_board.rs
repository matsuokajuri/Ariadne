//! Boards of 2013 and older (`PCBNEW-BOARD`, `.brd`), rewritten as the S-expressions KiCad 4
//! stores, so the reader of those draws them too.
//!
//! The old format is lines of fields in sections (`$MODULE` … `$EndMODULE`): lengths in tenths
//! of mils, or in millimetres where the file says so; angles in tenths of degrees; copper
//! layers counted from the back (0) to the front (15).

use std::fmt::Write as _;

use crate::legacy::{fields, justify, num, quote};

type Lines<'a> = std::iter::Peekable<std::str::Lines<'a>>;

struct Out {
    text: String,
    /// Millimetres of a unit.
    unit: f64,
    copper: u32,
}

/// The names of the layers that are not copper, from 16 on.
const LAYERS: [&str; 13] = [
    "B.Adhes",
    "F.Adhes",
    "B.Paste",
    "F.Paste",
    "B.SilkS",
    "F.SilkS",
    "B.Mask",
    "F.Mask",
    "Dwgs.User",
    "Cmts.User",
    "Eco1.User",
    "Eco2.User",
    "Edge.Cuts",
];

/// A board as S-expressions.
pub fn board(text: &str) -> String {
    let mut o = Out {
        text: String::with_capacity(text.len()),
        unit: 0.00254,
        copper: 2,
    };
    o.text.push_str("(kicad_pcb (version 4)");
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if let Some(by) = line.strip_prefix("# Created by ") {
            put(&mut o.text, format_args!("(generator {})", quote(by)));
        }
        match line.split_whitespace().next().unwrap_or("") {
            "$GENERAL" => o.general(&mut lines),
            "$SHEETDESCR" => o.title(&mut lines),
            "$SETUP" => o.setup(&mut lines),
            "$EQUIPOT" => {
                for l in section(&mut lines) {
                    let f = fields(l);
                    if let [k, code, name, ..] = &f[..]
                        && k == "Na"
                    {
                        put(
                            &mut o.text,
                            format_args!("(net {} {})", whole(code), quote(name)),
                        );
                    }
                }
            }
            "$MODULE" => o.module(&mut lines),
            "$DRAWSEGMENT" => o.drawing(&section(&mut lines)),
            "$TEXTPCB" => o.note(&section(&mut lines)),
            "$MIREPCB" => o.target(&section(&mut lines)),
            "$COTATION" => o.dimension(&section(&mut lines)),
            // Zones of the first versions are filled with tracks.
            "$TRACK" | "$ZONE" => o.tracks(&section(&mut lines)),
            "$CZONE_OUTLINE" => o.zone(&mut lines),
            _ => {}
        }
    }
    o.text.push(')');
    o.text
}

/// Whether the file goes on to its end.
pub fn ends(tail: &str) -> bool {
    tail.contains("$EndBOARD")
}

/// The lines up to the section's end (`$End…`, `$end…`).
fn section<'a>(lines: &mut Lines<'a>) -> Vec<&'a str> {
    let mut out = Vec::new();
    while let Some(l) = lines.next_if(|l| !l.trim_start().starts_with('$')) {
        out.push(l.trim());
    }
    if lines.peek().is_some_and(|l| end(l)) {
        lines.next();
    }
    out
}

fn end(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with("$End") || l.starts_with("$end")
}

fn put(out: &mut String, what: std::fmt::Arguments<'_>) {
    let _ = out.write_fmt(what);
    out.push('\n');
}

fn whole(s: &str) -> i64 {
    s.parse().unwrap_or(0)
}

/// The number after `key` in the line that starts with it.
fn first<'a>(lines: &[&'a str], key: &str) -> Option<Vec<String>> {
    let line: &'a str = lines.iter().find(|l| {
        l.strip_prefix(key)
            .is_some_and(|r| r.starts_with(char::is_whitespace))
    })?;
    Some(fields(&line[key.len()..]))
}

impl Out {
    /// Field `i` as a length in millimetres.
    fn mm(&self, f: &[String], i: usize) -> f64 {
        let v = (num(f, i) * self.unit * 1e6).round() / 1e6;
        if v == 0.0 { 0.0 } else { v }
    }

    fn point(&self, name: &str, f: &[String], i: usize) -> String {
        format!("({name} {} {})", self.mm(f, i), self.mm(f, i + 1))
    }

    fn layer(&self, f: &[String], i: usize) -> String {
        self.layer_name(num(f, i) as u32)
    }

    fn layer_name(&self, n: u32) -> String {
        match n {
            0 => "B.Cu".into(),
            15 => "F.Cu".into(),
            1..=14 => format!("In{}.Cu", self.inner(n)),
            _ => LAYERS
                .get(n as usize - 16)
                .unwrap_or(&"Dwgs.User")
                .to_string(),
        }
    }

    /// The number, from the front, of copper layer `n` between the outer ones.
    fn inner(&self, n: u32) -> u32 {
        if n + 1 < self.copper {
            self.copper - 1 - n
        } else {
            15 - n
        }
    }

    fn general(&mut self, lines: &mut Lines<'_>) {
        for l in section(lines) {
            let f = fields(l);
            match f.first().map(String::as_str) {
                Some("Units") if f.get(1).is_some_and(|u| u == "mm") => self.unit = 1.0,
                Some("LayerCount") => self.copper = (num(&f, 1) as u32).clamp(1, 16),
                Some("BoardThickness") => {
                    let t = self.mm(&f, 1);
                    put(&mut self.text, format_args!("(general (thickness {t}))"));
                }
                _ => {}
            }
        }
    }

    fn title(&mut self, lines: &mut Lines<'_>) {
        self.text.push_str("(title_block");
        for l in section(lines) {
            let f = fields(l);
            let key = match f.first().map(String::as_str) {
                Some("Title") => "title",
                Some("Date") => "date",
                Some("Rev") => "rev",
                Some("Comp") => "company",
                _ => continue,
            };
            let value = quote(f.get(1).map_or("", String::as_str));
            put(&mut self.text, format_args!("({key} {value})"));
        }
        self.text.push(')');
    }

    fn setup(&mut self, lines: &mut Lines<'_>) {
        let mut names: Vec<(u32, String)> = Vec::new();
        for l in section(lines) {
            // Layer[15] Front signal
            if let Some((n, rest)) = l.strip_prefix("Layer[").and_then(|r| r.split_once(']')) {
                let name = fields(rest).into_iter().next().unwrap_or_default();
                if let Ok(n @ 0..=15) = n.parse() {
                    names.push((n, name));
                }
            } else if let Some(d) = first(&[l], "ViaDrill") {
                let d = self.mm(&d, 0);
                put(
                    &mut self.text,
                    format_args!("(net_class Default \"\" (via_drill {d}))"),
                );
            }
        }
        if names.is_empty() {
            return;
        }
        names.sort_by_key(|n| std::cmp::Reverse(n.0));
        self.text.push_str("(layers");
        for (n, name) in names {
            let number = match n {
                15 => 0,
                0 => 31,
                n => self.inner(n),
            };
            let own = self.layer_name(n);
            // The names all boards have.
            let user = match name.as_str() {
                "" | "Front" | "Back" | "Component" | "Copper" => String::new(),
                n => format!(" {}", quote(n)),
            };
            put(
                &mut self.text,
                format_args!("({number} {own} signal{user})"),
            );
        }
        self.text.push(')');
    }

    /// `(fp_line …)`, `(gr_line …)` and the others of a `prefix`: old shape numbers, from the
    /// field of the first point on.
    fn shape(&mut self, prefix: &str, shape: i64, f: &[String], angle: f64, tail: &str) {
        let (a, b) = (0, 2);
        let s = match shape {
            0 => format!(
                "line {} {}",
                self.point("start", f, a),
                self.point("end", f, b)
            ),
            1 => format!(
                "rect {} {}",
                self.point("start", f, a),
                self.point("end", f, b)
            ),
            2 => format!(
                "arc {} {} (angle {})",
                self.point("start", f, a),
                self.point("end", f, b),
                angle / 10.0
            ),
            3 => format!(
                "circle {} {}",
                self.point("center", f, a),
                self.point("end", f, b)
            ),
            _ => return,
        };
        put(&mut self.text, format_args!("({prefix}_{s} {tail})"));
    }

    fn module(&mut self, lines: &mut Lines<'_>) {
        self.text.push_str("(module \"\"");
        while let Some(line) = lines.next() {
            let line = line.trim();
            let f = fields(line);
            let key = f.first().map_or("", String::as_str);
            match key {
                "$PAD" => {
                    let pad = section(lines);
                    self.pad(&pad);
                }
                "$SHAPE3D" => drop(section(lines)),
                k if end(k) => break,
                // Cut off: another begins.
                "$MODULE" => {
                    self.text.push_str(")(module \"\"");
                }
                "Po" => {
                    let layer = self.layer(&f, 4);
                    let at = self.at(&f, 1, 3);
                    put(&mut self.text, format_args!("(layer {layer}){at}"));
                }
                "T0" | "T1" | "T2" => self.label(key, line),
                "DS" | "DC" => {
                    let w = self.mm(&f, 5);
                    let tail = format!("(layer {}) (width {w})", self.layer(&f, 6));
                    let shape = if key == "DS" { 0 } else { 3 };
                    self.shape("fp", shape, &f[1.min(f.len())..], 0.0, &tail);
                }
                "DA" => {
                    let w = self.mm(&f, 6);
                    let tail = format!("(layer {}) (width {w})", self.layer(&f, 7));
                    self.shape("fp", 2, &f[1.min(f.len())..], num(&f, 5), &tail);
                }
                "DP" => {
                    self.text.push_str("(fp_poly (pts");
                    while let Some(l) = lines.next_if(|l| l.trim_start().starts_with("Dl")) {
                        let p = self.point("xy", &fields(l), 1);
                        self.text.push_str(&p);
                    }
                    let (layer, w) = (self.layer(&f, 7), self.mm(&f, 6));
                    put(
                        &mut self.text,
                        format_args!(") (layer {layer}) (width {w}))"),
                    );
                }
                _ => {}
            }
        }
        self.text.push(')');
    }

    fn at(&self, f: &[String], i: usize, angle: usize) -> String {
        format!(
            "(at {} {} {})",
            self.mm(f, i),
            self.mm(f, i + 1),
            num(f, angle) / 10.0
        )
    }

    /// `T0 x y height width angle thickness mirror visible layer italic "text" hjust vjust`.
    fn label(&mut self, key: &str, line: &str) {
        // The text may follow the field before it without a blank.
        let (head, rest) = line.split_at(line.find('"').unwrap_or(line.len()));
        let f = fields(head);
        let text = fields(rest);
        let flag = |i: usize, c: &str| f.get(i).is_some_and(|v| v == c);
        let kind = match key {
            "T0" => "reference",
            "T1" => "value",
            _ => "user",
        };
        let layer = f.get(9).map_or("F.SilkS".into(), |_| self.layer(&f, 9));
        let effects = Effects {
            size: [self.mm(&f, 3), self.mm(&f, 4)],
            thickness: self.mm(&f, 6),
            italic: flag(10, "I"),
            mirror: flag(7, "M"),
            sides: [text.get(1), text.get(2)],
        };
        let hide = if flag(8, "I") { " hide" } else { "" };
        let at = self.at(&f, 1, 5);
        let value = quote(text.first().map_or("", String::as_str));
        put(
            &mut self.text,
            format_args!("(fp_text {kind} {value} {at} (layer {layer}){hide} {effects})"),
        );
    }

    fn pad(&mut self, lines: &[&str]) {
        let get = |k| first(lines, k).unwrap_or_default();
        // Sh "name" shape width height dx dy angle
        let sh = get("Sh");
        let shape = match sh.get(1).map(String::as_str) {
            Some("C") => "circle",
            Some("O") => "oval",
            Some("T") => "trapezoid",
            _ => "rect",
        };
        let at = get("At");
        let kind = match at.first().map(String::as_str) {
            Some("SMD") => "smd",
            Some("CONN") => "connect",
            Some("HOLE") => "np_thru_hole",
            _ => "thru_hole",
        };
        let mask = at.get(2).and_then(|m| u32::from_str_radix(m, 16).ok());
        let copper = 0xFFFFu32;
        let mut layers = String::new();
        for n in 0..29 {
            let mask = mask.unwrap_or(copper);
            // All the copper there is, whatever the board has.
            if n < 16 && mask & copper == copper {
                if n == 0 {
                    layers.push_str(" *.Cu");
                }
            } else if mask & 1 << n != 0 && (n == 0 || n >= 15 || n + 1 < self.copper) {
                let _ = write!(layers, " {}", self.layer_name(n));
            }
        }
        // Dr width dx dy [O width height]
        let dr = get("Dr");
        let mut drill = String::new();
        if num(&dr, 0) > 0.0 {
            drill = match dr.get(3).map(String::as_str) {
                Some("O") => format!("(drill oval {} {}", self.mm(&dr, 4), self.mm(&dr, 5)),
                _ => format!("(drill {}", self.mm(&dr, 0)),
            };
        } else if num(&dr, 1) != 0.0 || num(&dr, 2) != 0.0 {
            drill.push_str("(drill");
        }
        if !drill.is_empty() {
            drill += &format!(" {})", self.point("offset", &dr, 1));
        }
        let place = get("Po");
        let name = quote(sh.first().map_or("", String::as_str));
        let (x, y, turn) = (self.mm(&place, 0), self.mm(&place, 1), num(&sh, 6) / 10.0);
        let size = self.point("size", &sh, 2);
        let delta = match shape {
            // Written the other way round.
            "trapezoid" => format!("(rect_delta {} {})", self.mm(&sh, 5), self.mm(&sh, 4)),
            _ => String::new(),
        };
        put(
            &mut self.text,
            format_args!(
                "(pad {name} {kind} {shape} (at {x} {y} {turn}) {size} {delta} {drill} \
                 (layers{layers}))"
            ),
        );
    }

    /// Po shape x0 y0 x1 y1 width / De layer type angle time status [curve's controls].
    fn drawing(&mut self, lines: &[&str]) {
        let (Some(po), Some(de)) = (first(lines, "Po"), first(lines, "De")) else {
            return;
        };
        let tail = format!("(layer {}) (width {})", self.layer(&de, 0), self.mm(&po, 5));
        let shape = num(&po, 0) as i64;
        if shape == 5 && de.len() >= 9 {
            let pts = [(&po, 1), (&de, 5), (&de, 7), (&po, 3)].map(|(f, i)| self.point("xy", f, i));
            let pts = pts.concat();
            put(
                &mut self.text,
                format_args!("(gr_curve (pts {pts}) {tail})"),
            );
        } else {
            self.shape("gr", shape, &po[1..], num(&de, 2), &tail);
        }
    }

    /// Te "text" / nl "another line" / Po x y width height thickness angle /
    /// De layer readable time style hjust vjust.
    fn note(&mut self, lines: &[&str]) {
        let (Some(po), Some(de)) = (first(lines, "Po"), first(lines, "De")) else {
            return;
        };
        let parts: Vec<String> = lines
            .iter()
            .filter(|l| l.starts_with("Te ") || l.starts_with("nl "))
            .filter_map(|l| fields(&l[2..]).into_iter().next())
            .collect();
        let effects = Effects {
            size: [self.mm(&po, 3), self.mm(&po, 2)],
            thickness: self.mm(&po, 4),
            italic: de.get(3).is_some_and(|s| s == "Italic"),
            mirror: num(&de, 1) == 0.0,
            sides: [de.get(4), de.get(5)],
        };
        let (at, layer) = (self.at(&po, 0, 5), self.layer(&de, 0));
        let text = quote(&parts.join("\n"));
        put(
            &mut self.text,
            format_args!("(gr_text {text} {at} (layer {layer}) {effects})"),
        );
    }

    /// Po shape layer x y size width time.
    fn target(&mut self, lines: &[&str]) {
        let Some(po) = first(lines, "Po") else { return };
        let shape = if num(&po, 0) == 1.0 { "x" } else { "plus" };
        let layer = self.layer(&po, 1);
        let at = self.point("at", &po, 2);
        let (size, width) = (self.mm(&po, 4), self.mm(&po, 5));
        put(
            &mut self.text,
            format_args!("(target {shape} {at} (size {size}) (width {width}) (layer {layer}))"),
        );
    }

    /// Ge shape layer time / Va value / Te "text" / Po x y width height thickness angle
    /// readable / the lines `Sb`, `Sd`, `Sg` and the arrows' `S1` to `S4`: unused x0 y0 x1 y1
    /// width.
    fn dimension(&mut self, lines: &[&str]) {
        let Some(ge) = first(lines, "Ge") else { return };
        let layer = self.layer(&ge, 1);
        let mut parts = String::new();
        let mut width = 0.0;
        for (key, name) in [
            ("Sb", "crossbar"),
            ("Sd", "feature1"),
            ("Sg", "feature2"),
            ("S1", "arrow1a"),
            ("S2", "arrow1b"),
            ("S3", "arrow2a"),
            ("S4", "arrow2b"),
        ] {
            let Some(f) = first(lines, key) else { continue };
            width = self.mm(&f, 5);
            let (a, b) = (self.point("xy", &f, 1), self.point("xy", &f, 3));
            put(&mut parts, format_args!("({name} (pts {a}{b}))"));
        }
        let mut text = String::new();
        if let (Some(te), Some(po)) = (first(lines, "Te"), first(lines, "Po")) {
            let effects = Effects {
                size: [self.mm(&po, 3), self.mm(&po, 2)],
                thickness: self.mm(&po, 4),
                italic: false,
                mirror: po.get(6).is_some_and(|m| m == "0"),
                sides: [None, None],
            };
            let value = quote(te.first().map_or("", String::as_str));
            let at = self.at(&po, 0, 5);
            text = format!("(gr_text {value} {at} (layer {layer}) {effects})");
        }
        put(
            &mut self.text,
            format_args!("(dimension 0 (width {width}) (layer {layer}) {text}{parts})"),
        );
    }

    /// Pairs of lines: Po shape x0 y0 x1 y1 width [drill] / De layer type net time status.
    fn tracks(&mut self, lines: &[&str]) {
        for pair in lines.windows(2) {
            let [po, de] = pair else { continue };
            let (Some(po), Some(de)) = (first(&[po], "Po"), first(&[de], "De")) else {
                continue;
            };
            let w = self.mm(&po, 5);
            if num(&de, 1) == 1.0 {
                // Its two outer layers in a byte.
                let pair = num(&de, 0) as u32;
                let drill = if num(&po, 6) > 0.0 {
                    format!("(drill {})", self.mm(&po, 6))
                } else {
                    String::new()
                };
                let at = self.point("at", &po, 1);
                let (a, b) = (self.layer_name(pair & 15), self.layer_name(pair >> 4 & 15));
                put(
                    &mut self.text,
                    format_args!("(via {at} (size {w}) {drill} (layers {a} {b}))"),
                );
            } else {
                let (a, b) = (self.point("start", &po, 1), self.point("end", &po, 3));
                let layer = self.layer(&de, 0);
                put(
                    &mut self.text,
                    format_args!("(segment {a} {b} (width {w}) (layer {layer}))"),
                );
            }
        }
    }

    fn zone(&mut self, lines: &mut Lines<'_>) {
        let own = {
            let mut own = Vec::new();
            while let Some(l) = lines.next_if(|l| !l.trim_start().starts_with('$')) {
                own.push(l.trim());
            }
            own
        };
        let layer = first(&own, "ZLayer").map_or("F.Cu".into(), |f| self.layer(&f, 0));
        let width = first(&own, "ZMinThickness").map_or(0.0, |f| self.mm(&f, 0));
        put(
            &mut self.text,
            format_args!("(zone (layer {layer}) (min_thickness {width})"),
        );
        // ZCorner x y last
        let corners = own.iter().filter_map(|l| first(&[l], "ZCorner"));
        self.outlines("polygon", corners);
        while let Some(l) = lines.next_if(|l| l.trim_start().starts_with('$')) {
            match l.trim() {
                "$POLYSCORNERS" => {
                    let part = section(lines);
                    self.outlines("filled_polygon", part.iter().map(|l| fields(l)));
                }
                "$FILLSEGMENTS" => {
                    self.text.push_str("(fill_segments");
                    for l in section(lines) {
                        let f = fields(l);
                        let (a, b) = (self.point("xy", &f, 0), self.point("xy", &f, 2));
                        put(&mut self.text, format_args!("(pts {a}{b})"));
                    }
                    self.text.push(')');
                }
                _ => break,
            }
        }
        self.text.push(')');
    }

    /// Corners as `x y last`, those of one outline after another.
    fn outlines(&mut self, name: &str, corners: impl Iterator<Item = Vec<String>>) {
        let mut open = false;
        for f in corners {
            if !open {
                let _ = write!(self.text, "({name} (pts");
                open = true;
            }
            let p = self.point("xy", &f, 0);
            self.text.push_str(&p);
            if num(&f, 2) != 0.0 {
                self.text.push_str("))\n");
                open = false;
            }
        }
        if open {
            self.text.push_str("))\n");
        }
    }
}

struct Effects<'a> {
    /// Height, width.
    size: [f64; 2],
    thickness: f64,
    italic: bool,
    mirror: bool,
    /// `L`, `C`, `R` and `T`, `C`, `B`.
    sides: [Option<&'a String>; 2],
}

impl std::fmt::Display for Effects<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [h, w] = self.size;
        let [across, down] = self.sides.map(|s| s.and_then(|s| s.chars().next()));
        let sides = justify(across, down);
        let mirror = if self.mirror { "mirror" } else { "" };
        let italic = if self.italic { " italic" } else { "" };
        write!(
            f,
            "(effects (font (size {h} {w}) (thickness {}){italic})",
            self.thickness
        )?;
        if !(sides.is_empty() && mirror.is_empty()) {
            write!(f, " (justify {sides} {mirror})")?;
        }
        f.write_str(")")
    }
}
