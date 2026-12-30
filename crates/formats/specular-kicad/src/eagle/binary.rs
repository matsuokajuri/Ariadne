//! Files of EAGLE 4 and 5: records of 24 bytes, a pool of the strings that are longer than
//! their field, then the design rules. [`to_xml`] writes them out as EAGLE 6 would, so that
//! one reader draws both.
//!
//! A record's first byte says what it is, the low byte next to it holds flags. Records nest:
//! those that hold others say how many follow, the nested ones included. Lengths are in
//! tenths of a micrometre, angles in 4096ths of a turn, references count from one.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::ops::Range;

use crate::Error;

const SIZE: usize = 24;

mod kind {
    pub const LAYER: u8 = 0x13;
    pub const SCHEMATIC: u8 = 0x14;
    pub const LIBRARY: u8 = 0x15;
    pub const DEVICES: u8 = 0x17;
    pub const SYMBOLS: u8 = 0x18;
    pub const PACKAGES: u8 = 0x19;
    pub const SHEET: u8 = 0x1a;
    pub const BOARD: u8 = 0x1b;
    pub const SIGNAL: u8 = 0x1c;
    pub const SYMBOL: u8 = 0x1d;
    pub const PACKAGE: u8 = 0x1e;
    pub const NET: u8 = 0x1f;
    pub const PATH: u8 = 0x20;
    pub const POLYGON: u8 = 0x21;
    pub const WIRE: u8 = 0x22;
    pub const ARC: u8 = 0x24;
    pub const CIRCLE: u8 = 0x25;
    pub const RECTANGLE: u8 = 0x26;
    pub const JUNCTION: u8 = 0x27;
    pub const HOLE: u8 = 0x28;
    pub const VIA: u8 = 0x29;
    pub const PAD: u8 = 0x2a;
    pub const SMD: u8 = 0x2b;
    pub const PIN: u8 = 0x2c;
    pub const GATE: u8 = 0x2d;
    pub const ELEMENT: u8 = 0x2e;
    /// Name and value of the element before it.
    pub const NAMED: u8 = 0x2f;
    pub const INSTANCE: u8 = 0x30;
    pub const TEXT: u8 = 0x31;
    /// The text of the record before it, when that has no room.
    pub const LONG_TEXT: u8 = 0x32;
    pub const LABEL: u8 = 0x33;
    pub const OWN_NAME: u8 = 0x34;
    pub const OWN_VALUE: u8 = 0x35;
    pub const VARIANT: u8 = 0x36;
    pub const DEVICE: u8 = 0x37;
    pub const PART: u8 = 0x38;
    pub const BUS: u8 = 0x3a;
    pub const CONNECTIONS: u8 = 0x3c;
    pub const OWN_PART: u8 = 0x3f;
    pub const OWN_GATE: u8 = 0x40;
    pub const ATTRIBUTE: u8 = 0x41;
    pub const ATTRIBUTE_VALUE: u8 = 0x42;
    pub const FRAME: u8 = 0x43;
    pub const CROSS_REFERENCE: u8 = 0x44;
}

type Record = [u8; SIZE];

fn short(r: &Record, i: usize) -> u16 {
    u16::from_le_bytes([r[i], r[i + 1]])
}

fn long(r: &Record, i: usize) -> i32 {
    i32::from_le_bytes([r[i], r[i + 1], r[i + 2], r[i + 3]])
}

fn count(r: &Record, i: usize) -> usize {
    long(r, i).max(0) as usize
}

/// Millimetres.
fn mm(v: impl Into<f64>) -> f64 {
    v.into() / 10_000.0
}

/// How many records under `r` belong to it.
fn held(r: &Record) -> usize {
    match r[0] {
        kind::SCHEMATIC => count(r, 4) + count(r, 8) + count(r, 12),
        kind::LIBRARY => count(r, 4) + count(r, 8) + count(r, 12),
        kind::DEVICES | kind::SYMBOLS | kind::PACKAGES => count(r, 4),
        kind::SHEET | kind::BOARD => {
            usize::from(short(r, 2)) + count(r, 12) + count(r, 16) + count(r, 20)
        }
        kind::DEVICE => usize::from(short(r, 2)) + usize::from(short(r, 4)),
        kind::SIGNAL
        | kind::SYMBOL
        | kind::PACKAGE
        | kind::NET
        | kind::PATH
        | kind::POLYGON
        | kind::ELEMENT
        | kind::INSTANCE
        | kind::VARIANT
        | kind::PART
        | kind::BUS => usize::from(short(r, 2)),
        _ => 0,
    }
}

/// Where the strings of a record are, in the order the pool holds them.
fn fields(r: &Record) -> &'static [(usize, usize)] {
    match r[0] {
        kind::LAYER => &[(15, 9)],
        kind::SCHEMATIC => &[(19, 5)],
        kind::PACKAGES => &[(16, 8), (10, 6)],
        kind::LIBRARY
        | kind::DEVICES
        | kind::SYMBOLS
        | kind::SIGNAL
        | kind::SYMBOL
        | kind::NET
        | kind::GATE => &[(16, 8)],
        // Room for the longer names buses have, where others say how far they reach.
        kind::BUS if r[4] == 0x7f || r[4].is_ascii_graphic() => &[(4, 20)],
        kind::BUS => &[(16, 8)],
        kind::PACKAGE => &[(18, 6), (13, 5)],
        kind::PAD | kind::SMD => &[(19, 5)],
        kind::PIN => &[(14, 10)],
        kind::NAMED => &[(10, 14), (2, 8)],
        kind::PART => &[(16, 8), (11, 5)],
        kind::VARIANT => &[(19, 5), (6, 13)],
        kind::DEVICE => &[(18, 6), (13, 5), (8, 5)],
        kind::ATTRIBUTE_VALUE => &[(7, 17), (2, 5)],
        kind::LONG_TEXT => &[(2, 22)],
        kind::TEXT
        | kind::LABEL
        | kind::OWN_NAME
        | kind::OWN_VALUE
        | kind::OWN_PART
        | kind::OWN_GATE
        | kind::ATTRIBUTE
        | kind::CROSS_REFERENCE => &[(18, 6)],
        _ => &[],
    }
}

/// Version 5 writes UTF-8, the ones before what Windows spoke.
fn decode(b: &[u8]) -> String {
    match str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(b).0.into_owned(),
    }
}

/// `name="value"`, kept to what XML may hold.
fn attr(out: &mut String, name: &str, value: &str) {
    let _ = write!(out, " {name}=\"");
    escape(out, value);
    out.push('"');
}

fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push(' '),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
}

struct Lib {
    name: String,
    sets: Vec<usize>,
    symbols: Vec<usize>,
    packages: Vec<usize>,
    /// The names of the packages, each only once.
    named: Vec<String>,
}

struct File<'a> {
    records: &'a [Record],
    strings: Vec<[String; 3]>,
}

impl File<'_> {
    /// The records in `range` that no other of them holds.
    fn top(&self, range: Range<usize>) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i = range.start;
        while i < range.end {
            out.push(i);
            i = i.saturating_add(1 + held(&self.records[i]));
        }
        out
    }

    /// `len` records from `*at` on, past which `*at` is moved.
    fn next(&self, at: &mut usize, len: usize) -> Range<usize> {
        let end = at.saturating_add(len).min(self.records.len());
        let from = (*at).min(end);
        *at = end;
        from..end
    }

    fn under(&self, i: usize) -> Vec<usize> {
        let mut at = i + 1;
        let own = self.next(&mut at, held(&self.records[i]));
        self.top(own)
    }

    fn name(&self, i: usize) -> &str {
        &self.strings[i][0]
    }

    /// What a text says.
    fn text(&self, i: usize) -> &str {
        let more = self.records.get(i + 1);
        match more.is_some_and(|r| r[0] == kind::LONG_TEXT) {
            true => &self.strings[i + 1][0],
            false => &self.strings[i][0],
        }
    }

    /// The libraries among `all`: whole ones, or on boards their packages alone.
    fn libraries(&self, all: Range<usize>) -> Vec<Lib> {
        let mut known = HashSet::new();
        let mut libs = Vec::new();
        for i in self.top(all) {
            let parts = match self.records[i][0] {
                kind::LIBRARY => self.under(i),
                kind::DEVICES | kind::SYMBOLS | kind::PACKAGES => vec![i],
                _ => continue,
            };
            let mut lib = Lib {
                name: single(&mut known, self.name(i), "library"),
                sets: Vec::new(),
                symbols: Vec::new(),
                packages: Vec::new(),
                named: Vec::new(),
            };
            for p in parts {
                let list = match self.records[p][0] {
                    kind::DEVICES => &mut lib.sets,
                    kind::SYMBOLS => &mut lib.symbols,
                    kind::PACKAGES => &mut lib.packages,
                    _ => continue,
                };
                list.extend(self.under(p));
            }
            let mut known = HashSet::new();
            lib.named = lib
                .packages
                .iter()
                .map(|p| single(&mut known, self.name(*p), "package"))
                .collect();
            libs.push(lib);
        }
        libs
    }

    // ---- Shapes ----

    fn place(&self, out: &mut String, r: &Record) {
        let (x, y) = (mm(long(r, 4)), mm(long(r, 8)));
        let _ = write!(out, " x=\"{x}\" y=\"{y}\"");
    }

    /// The turn at byte 16: mirrored, readable upside down, degrees.
    fn turn(&self, out: &mut String, r: &Record) {
        let v = short(r, 16);
        let deg = f64::from(v & 0x0fff) * 360.0 / 4096.0;
        let spin = if v & 0x4000 != 0 { "S" } else { "" };
        let mirror = if v & 0x1000 != 0 { "M" } else { "" };
        if v & 0x5fff != 0 {
            let _ = write!(out, " rot=\"{spin}{mirror}R{deg}\"");
        }
    }

    /// Where and how large a text is.
    fn lettering(&self, out: &mut String, r: &Record) {
        self.place(out, r);
        let _ = write!(
            out,
            " layer=\"{}\" size=\"{}\" ratio=\"{}\"",
            r[3],
            mm(short(r, 12)) * 2.0,
            r[14] >> 2 & 0x1f
        );
        match r[2] & 3 {
            0 => attr(out, "font", "vector"),
            2 => attr(out, "font", "fixed"),
            _ => {}
        }
        self.turn(out, r);
    }

    /// The ends of a wire, and how far it bends between them in degrees.
    fn ends(&self, r: &Record) -> ([f64; 4], f64) {
        let plain = [4, 8, 12, 16].map(|i| mm(long(r, i)));
        // A quarter or a half of a circle has a kind of its own; the rest say where their
        // middle is, in the bytes the coordinates can spare.
        let form = match (r[0], r[23]) {
            (kind::ARC, 0) => 0x81,
            (kind::ARC, k @ 1..=8) => 0x77 + k,
            (_, k) => k,
        };
        let [x1, y1, x2, y2] = plain;
        let (ends, c) = match form {
            0x78 => (plain, (x1.min(x2), y1.min(y2))),
            0x79 => (plain, (x1.max(x2), y1.min(y2))),
            0x7a => (plain, (x1.max(x2), y1.max(y2))),
            0x7b => (plain, (x1.min(x2), y1.max(y2))),
            0x7c..=0x7f => (plain, (f64::midpoint(x1, x2), f64::midpoint(y1, y2))),
            0x81 => {
                let signed = |b: [u8; 3], bit: u8| {
                    let high = if r[19] & bit != 0 { 0xff } else { 0 };
                    mm(i32::from_le_bytes([b[0], b[1], b[2], high]))
                };
                let at = |i: usize, bit| signed([r[i], r[i + 1], r[i + 2]], bit);
                let own = [at(4, 2), at(8, 4), at(12, 8), at(16, 16)];
                let c = signed([r[7], r[11], r[15]], 1);
                let [x1, y1, x2, y2] = own;
                let (mx, my) = (f64::midpoint(x1, x2), f64::midpoint(y1, y2));
                let (dx, dy) = (x2 - x1, y2 - y1);
                // Only the coordinate that says more is written: the middle lies on the
                // line halfway between the ends.
                let c = if dx.abs() < dy.abs() {
                    (c, (mx - c) * dx / dy + my)
                } else if dx != 0.0 {
                    ((my - c) * dy / dx + mx, c)
                } else {
                    return (own, 0.0);
                };
                (own, c)
            }
            _ => return (plain, 0.0),
        };
        let from = (ends[1] - c.1).atan2(ends[0] - c.0);
        let to = (ends[3] - c.1).atan2(ends[2] - c.0);
        let turn = (to - from).to_degrees().rem_euclid(360.0);
        let against = r[22] & 0x20 != 0;
        (ends, if against { turn } else { turn - 360.0 })
    }

    fn wire(&self, out: &mut String, r: &Record) {
        let ([x1, y1, x2, y2], curve) = self.ends(r);
        let _ = write!(
            out,
            "<wire x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" width=\"{}\" layer=\"{}\"",
            mm(short(r, 20)) * 2.0,
            r[3]
        );
        if curve != 0.0 && curve.abs() < 360.0 {
            let _ = write!(out, " curve=\"{curve}\"");
        }
        if r[22] & 0x10 != 0 {
            attr(out, "cap", "flat");
        }
        match r[22] & 3 {
            1 => attr(out, "style", "longdash"),
            2 => attr(out, "style", "shortdash"),
            3 => attr(out, "style", "dashdot"),
            _ => {}
        }
        out.push_str("/>");
    }

    fn polygon(&self, out: &mut String, i: usize) {
        let r = &self.records[i];
        let _ = write!(
            out,
            "<polygon width=\"{}\" layer=\"{}\"",
            mm(short(r, 12)) * 2.0,
            r[18]
        );
        if r[19] & 1 != 0 {
            attr(out, "pour", "hatch");
        }
        out.push('>');
        // Its sides are wires, each from one corner to the next.
        for w in self.under(i) {
            let w = &self.records[w];
            if !matches!(w[0], kind::WIRE | kind::ARC) {
                continue;
            }
            let ([x, y, ..], curve) = self.ends(w);
            let _ = write!(out, "<vertex x=\"{x}\" y=\"{y}\"");
            if curve != 0.0 && curve.abs() < 360.0 {
                let _ = write!(out, " curve=\"{curve}\"");
            }
            out.push_str("/>");
        }
        out.push_str("</polygon>");
    }

    /// One thing of a drawing. What only links parts to nets is not drawn.
    fn shape(&self, out: &mut String, i: usize) {
        const SHAPES: [&str; 5] = ["square", "round", "octagon", "long", "offset"];
        let r = &self.records[i];
        match r[0] {
            kind::WIRE | kind::ARC => self.wire(out, r),
            kind::POLYGON => self.polygon(out, i),
            kind::CIRCLE => {
                out.push_str("<circle");
                self.place(out, r);
                let _ = write!(
                    out,
                    " radius=\"{}\" width=\"{}\" layer=\"{}\"/>",
                    mm(long(r, 12)),
                    mm(short(r, 20)) * 2.0,
                    r[3]
                );
            }
            kind::RECTANGLE => {
                let [x1, y1, x2, y2] = [4, 8, 12, 16].map(|i| mm(long(r, i)));
                let _ = write!(
                    out,
                    "<rectangle x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" layer=\"{}\"",
                    r[3]
                );
                let turn = short(r, 20) & 0x0fff;
                if turn != 0 {
                    let _ = write!(out, " rot=\"R{}\"", f64::from(turn) * 360.0 / 4096.0);
                }
                out.push_str("/>");
            }
            kind::JUNCTION => {
                out.push_str("<junction");
                self.place(out, r);
                out.push_str("/>");
            }
            kind::HOLE => {
                out.push_str("<hole");
                self.place(out, r);
                let _ = write!(out, " drill=\"{}\"/>", mm(short(r, 12)) * 2.0);
            }
            kind::VIA | kind::PAD => {
                let via = r[0] == kind::VIA;
                out.push_str(if via { "<via" } else { "<pad" });
                self.place(out, r);
                let _ = write!(out, " drill=\"{}\"", mm(short(r, 12)) * 2.0);
                // None given: as wide as the design rules say.
                if short(r, 14) != 0 {
                    let _ = write!(out, " diameter=\"{}\"", mm(short(r, 14)) * 2.0);
                }
                attr(out, "shape", SHAPES[usize::from(r[2]).min(4)]);
                if via {
                    let _ = write!(out, " extent=\"{}-{}\"", (r[16] & 15) + 1, (r[16] >> 4) + 1);
                } else {
                    self.turn(out, r);
                    attr(out, "name", self.name(i));
                }
                out.push_str("/>");
            }
            kind::SMD => {
                out.push_str("<smd");
                self.place(out, r);
                let _ = write!(
                    out,
                    " dx=\"{}\" dy=\"{}\" layer=\"{}\" roundness=\"{}\"",
                    mm(short(r, 12)) * 2.0,
                    mm(short(r, 14)) * 2.0,
                    r[3],
                    r[2]
                );
                self.turn(out, r);
                attr(out, "name", self.name(i));
                out.push_str("/>");
            }
            kind::PIN => {
                out.push_str("<pin");
                self.place(out, r);
                attr(out, "name", self.name(i));
                let of = |all: [&'static str; 4], v: u8| all[usize::from(v & 3)];
                attr(out, "function", of(["none", "dot", "clk", "dotclk"], r[2]));
                attr(out, "visible", of(["off", "pad", "pin", "both"], r[2] >> 6));
                attr(
                    out,
                    "length",
                    of(["point", "short", "middle", "long"], r[12] >> 4),
                );
                let _ = write!(out, " rot=\"R{}\"/>", u32::from(r[12] >> 6) * 90);
            }
            kind::TEXT => {
                out.push_str("<text");
                self.lettering(out, r);
                out.push('>');
                escape(out, self.text(i));
                out.push_str("</text>");
            }
            kind::LABEL => {
                out.push_str("<label");
                self.lettering(out, r);
                out.push_str("/>");
            }
            kind::FRAME if r[20] > 0 && r[21] > 0 => {
                let [x1, y1, x2, y2] = [4, 8, 12, 16].map(|i| mm(long(r, i)));
                let _ = write!(
                    out,
                    "<frame x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" columns=\"{}\" rows=\"{}\" layer=\"{}\"",
                    r[20], r[21], r[3]
                );
                for (bit, side) in [(1, "bottom"), (2, "right"), (4, "top"), (8, "left")] {
                    if r[22] & bit == 0 {
                        attr(out, &format!("border-{side}"), "no");
                    }
                }
                out.push_str("/>");
            }
            _ => {}
        }
    }

    fn shapes(&self, out: &mut String, all: Range<usize>) {
        for i in self.top(all) {
            self.shape(out, i);
        }
    }

    // ---- Lists ----

    fn layers(&self, out: &mut String, all: Range<usize>) {
        out.push_str("<layers>");
        for i in all {
            let r = &self.records[i];
            if r[0] != kind::LAYER {
                continue;
            }
            let yes = |v: bool| if v { "yes" } else { "no" };
            let _ = write!(
                out,
                "<layer number=\"{}\" color=\"{}\" fill=\"{}\" visible=\"{}\" active=\"{}\"",
                r[3],
                r[6] & 63,
                r[5] & 15,
                yes(r[2] & 0x0c == 0x0c),
                yes(r[2] & 2 != 0)
            );
            attr(out, "name", self.name(i));
            out.push_str("/>");
        }
        out.push_str("</layers>");
    }

    fn drawn(&self, out: &mut String, tag: &str, name: &str, i: usize) {
        let _ = write!(out, "<{tag}");
        attr(out, "name", name);
        out.push('>');
        for k in self.under(i) {
            self.shape(out, k);
        }
        let _ = write!(out, "</{tag}>");
    }

    fn library(&self, out: &mut String, lib: &Lib) {
        out.push_str("<library");
        attr(out, "name", &lib.name);
        out.push_str("><packages>");
        for (p, name) in lib.packages.iter().zip(&lib.named) {
            self.drawn(out, "package", name, *p);
        }
        out.push_str("</packages><symbols>");
        for s in &lib.symbols {
            self.drawn(out, "symbol", self.name(*s), *s);
        }
        out.push_str("</symbols><devicesets>");
        for s in &lib.sets {
            self.device(out, lib, *s);
        }
        out.push_str("</devicesets></library>");
    }

    /// A device: its gates, and for each package which pin goes to which pad.
    fn device(&self, out: &mut String, lib: &Lib, i: usize) {
        let under = self.under(i);
        let gates: Vec<usize> = under
            .iter()
            .copied()
            .filter(|k| self.records[*k][0] == kind::GATE)
            .collect();
        let symbol = |g: usize| {
            let n = usize::from(short(&self.records[g], 14));
            lib.symbols.get(n.checked_sub(1)?).copied()
        };
        out.push_str("<deviceset");
        attr(out, "name", self.name(i));
        out.push_str("><gates>");
        for g in &gates {
            out.push_str("<gate");
            attr(out, "name", self.name(*g));
            attr(out, "symbol", symbol(*g).map_or("", |s| self.name(s)));
            self.place(out, &self.records[*g]);
            out.push_str("/>");
        }
        out.push_str("</gates><devices>");
        for v in under {
            let r = &self.records[v];
            if r[0] != kind::VARIANT {
                continue;
            }
            out.push_str("<device");
            attr(out, "name", variant(self.name(v)));
            out.push_str("><connects>");
            let package = usize::from(short(r, 4))
                .checked_sub(1)
                .and_then(|n| lib.packages.get(n).copied());
            let pins: Vec<Vec<usize>> = gates
                .iter()
                .map(|g| {
                    let mut own = symbol(*g).map(|s| self.under(s)).unwrap_or_default();
                    own.retain(|k| self.records[*k][0] == kind::PIN);
                    own
                })
                .collect();
            let mut pads = package.map(|p| self.under(p)).unwrap_or_default();
            pads.retain(|k| matches!(self.records[*k][0], kind::PAD | kind::SMD));
            for (pad, (gate, pin)) in pads.iter().zip(self.connections(v, &pins)) {
                let (Some(g), Some(pin)) = (gates.get(gate), pin) else {
                    continue;
                };
                out.push_str("<connect");
                attr(out, "gate", self.name(*g));
                attr(out, "pin", self.name(pin));
                attr(out, "pad", self.name(*pad));
                out.push_str("/>");
            }
            out.push_str("</connects></device>");
        }
        out.push_str("</devices></deviceset>");
    }

    /// What is on each pad of the package, in their order: a gate and a pin of it. Both are
    /// in one number, the pin in as many bits as the gate with the most pins needs, at least
    /// four. `pins` are those of every gate.
    fn connections(&self, variant: usize, pins: &[Vec<usize>]) -> Vec<(usize, Option<usize>)> {
        let most = pins.iter().map(Vec::len).max().unwrap_or(0);
        let bits = (usize::BITS - most.leading_zeros()).max(4);
        let own = self.under(variant);
        let bytes = || {
            let all = own.iter().map(|k| &self.records[*k]);
            all.filter(|r| r[0] == kind::CONNECTIONS)
                .flat_map(|r| &r[2..])
        };
        let one: Vec<usize> = bytes().map(|v| usize::from(*v)).collect();
        let two: Vec<usize> = {
            let all: Vec<u8> = bytes().copied().collect();
            let (all, _) = all.as_chunks::<2>();
            all.iter().map(|v| u16::from_le_bytes(*v).into()).collect()
        };
        let read = |all: &[usize], bits: u32| {
            let mut known = HashSet::new();
            all.iter()
                .map(|v| {
                    if *v == 0 {
                        return Some((0, None));
                    }
                    let (gate, pin) = ((v >> bits).checked_sub(1)?, v & ((1 << bits) - 1));
                    let own = pins.get(gate)?.get(pin.checked_sub(1)?)?;
                    known.insert(*own).then_some((gate, Some(*own)))
                })
                .collect::<Option<Vec<_>>>()
        };
        // Neither fits: better no numbers than wrong ones.
        read(&one, bits)
            .or_else(|| read(&two, 8))
            .unwrap_or_default()
    }

    /// The texts a part has of its own instead of those its symbol or package places.
    fn apart(&self, out: &mut String, all: &[usize]) {
        for i in all {
            let r = &self.records[*i];
            let name = match r[0] {
                kind::OWN_NAME => "NAME",
                kind::OWN_VALUE => "VALUE",
                kind::OWN_PART => "PART",
                kind::OWN_GATE => "GATE",
                kind::ATTRIBUTE => {
                    // Whether these are shown is not known; most are not.
                    if let Some((name, value)) = self.text(*i).split_once('!') {
                        out.push_str("<attribute");
                        attr(out, "name", name);
                        attr(out, "value", value);
                        out.push_str("/>");
                    }
                    continue;
                }
                _ => continue,
            };
            out.push_str("<attribute");
            attr(out, "name", name);
            self.lettering(out, r);
            out.push_str("/>");
        }
    }

    fn board(&self, out: &mut String, i: usize) {
        let r = &self.records[i];
        let mut at = i + 1;
        let libraries = self.next(&mut at, count(r, 12));
        let plain = self.next(&mut at, short(r, 2).into());
        let elements = self.next(&mut at, count(r, 16));
        let signals = self.next(&mut at, count(r, 20));
        out.push_str("<board><plain>");
        self.shapes(out, plain);
        out.push_str("</plain><libraries>");
        let libs = self.libraries(libraries);
        for l in &libs {
            self.library(out, l);
        }
        out.push_str("</libraries><elements>");
        for e in self.top(elements) {
            let r = &self.records[e];
            if r[0] != kind::ELEMENT {
                continue;
            }
            let under = self.under(e);
            out.push_str("<element");
            let named = under.iter().find(|k| self.records[**k][0] == kind::NAMED);
            if let Some(n) = named {
                attr(out, "name", &self.strings[*n][1]);
                attr(out, "value", &self.strings[*n][0]);
            }
            let nth = |i: usize| usize::from(short(r, i)).checked_sub(1);
            if let Some(l) = nth(12).and_then(|n| libs.get(n)) {
                attr(out, "library", &l.name);
                let own = nth(14).and_then(|n| l.named.get(n));
                attr(out, "package", own.map_or("", |p| p));
            }
            self.place(out, r);
            self.turn(out, r);
            if r[18] & 1 != 0 {
                attr(out, "smashed", "yes");
            }
            out.push('>');
            self.apart(out, &under);
            out.push_str("</element>");
        }
        out.push_str("</elements><signals>");
        for s in self.top(signals) {
            if self.records[s][0] == kind::SIGNAL {
                self.drawn(out, "signal", self.name(s), s);
            }
        }
        out.push_str("</signals></board>");
    }

    fn schematic(&self, out: &mut String, i: usize) {
        let r = &self.records[i];
        let mut at = i + 1;
        let libraries = self.next(&mut at, count(r, 4));
        let sheets = self.next(&mut at, count(r, 8));
        let libs = self.libraries(libraries);
        out.push_str("<schematic><libraries>");
        for l in &libs {
            self.library(out, l);
        }
        out.push_str("</libraries>");
        let (mut parts, mut drawn) = (String::new(), String::new());
        let mut known = HashSet::new();
        for s in self.top(sheets) {
            if self.records[s][0] == kind::SHEET {
                self.sheet(s, &libs, &mut known, &mut parts, &mut drawn);
            }
        }
        let _ = write!(
            out,
            "<parts>{parts}</parts><sheets>{drawn}</sheets></schematic>"
        );
    }

    fn sheet(
        &self,
        i: usize,
        libs: &[Lib],
        known: &mut HashSet<String>,
        parts: &mut String,
        out: &mut String,
    ) {
        let r = &self.records[i];
        let mut at = i + 1;
        let plain = self.next(&mut at, short(r, 2).into());
        let own = self.next(&mut at, count(r, 12));
        let busses = self.next(&mut at, count(r, 16));
        let nets = self.next(&mut at, count(r, 20));
        out.push_str("<sheet><plain>");
        self.shapes(out, plain);
        out.push_str("</plain><instances>");
        for p in self.top(own) {
            let r = &self.records[p];
            if r[0] != kind::PART {
                continue;
            }
            let nth = |n: u16| usize::from(n).checked_sub(1);
            let lib = nth(short(r, 4)).and_then(|n| libs.get(n));
            let set = lib.and_then(|l| l.sets.get(nth(short(r, 6))?).copied());
            let set_under = set.map(|s| self.under(s)).unwrap_or_default();
            let of = |kind: u8, n: Option<usize>| {
                let mut all = set_under
                    .iter()
                    .copied()
                    .filter(|k| self.records[*k][0] == kind);
                all.nth(n?)
            };
            let name = &self.strings[p][1];
            let under = self.under(p);
            // A part whose gates are on several sheets is said on each of them.
            if known.insert(name.clone()) {
                parts.push_str("<part");
                attr(parts, "name", name);
                attr(parts, "library", lib.map_or("", |l| &l.name));
                attr(parts, "deviceset", set.map_or("", |s| self.name(s)));
                let own = of(kind::VARIANT, nth(r[8].into()));
                attr(parts, "device", own.map_or("", |v| variant(self.name(v))));
                if !self.name(p).is_empty() {
                    attr(parts, "value", self.name(p));
                }
                parts.push('>');
                self.apart(parts, &under);
                parts.push_str("</part>");
            }
            for g in under {
                let r = &self.records[g];
                if r[0] != kind::INSTANCE {
                    continue;
                }
                out.push_str("<instance");
                attr(out, "part", name);
                let gate = of(kind::GATE, nth(short(r, 14)));
                attr(out, "gate", gate.map_or("", |k| self.name(k)));
                self.place(out, r);
                self.turn(out, r);
                if r[18] & 1 != 0 {
                    attr(out, "smashed", "yes");
                }
                out.push('>');
                self.apart(out, &self.under(g));
                out.push_str("</instance>");
            }
        }
        out.push_str("</instances>");
        for (list, tag, all) in [("busses", "bus", busses), ("nets", "net", nets)] {
            let _ = write!(out, "<{list}>");
            for n in self.top(all) {
                let _ = write!(out, "<{tag}");
                attr(out, "name", self.name(n));
                out.push('>');
                for s in self.under(n) {
                    if self.records[s][0] == kind::PATH {
                        out.push_str("<segment>");
                        for k in self.under(s) {
                            self.shape(out, k);
                        }
                        out.push_str("</segment>");
                    }
                }
                let _ = write!(out, "</{tag}>");
            }
            let _ = write!(out, "</{list}>");
        }
        out.push_str("</sheet>");
    }
}

/// The device that comes in one package only is written as two quotes.
fn variant(name: &str) -> &str {
    if name == "''" { "" } else { name }
}

/// `name`, told from the ones before it.
fn single(known: &mut HashSet<String>, name: &str, usual: &str) -> String {
    let name = if name.is_empty() { usual } else { name };
    let mut own = name.to_owned();
    let mut n = 1;
    while !known.insert(own.clone()) {
        n += 1;
        own = format!("{name} ({n})");
    }
    own
}

/// The file as XML, and whether all of it was there.
pub fn to_xml(b: &[u8]) -> Result<(String, bool), Error> {
    if !super::is_binary(b) {
        return Err(Error::NotThisFormat);
    }
    let (all, _) = b.as_chunks::<SIZE>();
    let first = all.first().ok_or(Error::NotThisFormat)?;
    let (major, minor) = (first[8], first[9]);
    if major < 4 {
        return Err(Error::Unsupported(
            "EAGLE 3 and earlier, a version that is not read".into(),
        ));
    }
    let told = count(first, 4);
    let records = &all[..told.min(all.len())];
    // The pool: `13 12`, a check, its length, then the strings, each ended by a zero.
    let rest = b.get(records.len() * SIZE..).unwrap_or_default();
    let pool = match rest {
        [0x13, 0x12, _, _, a, b, c, d, rest @ ..] => {
            let len = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
            &rest[..len.min(rest.len())]
        }
        _ => &[],
    };
    let mut pool = pool.split(|c| *c == 0);
    let strings = records
        .iter()
        .map(|r| {
            let mut own = <[String; 3]>::default();
            for ((at, len), s) in fields(r).iter().zip(&mut own) {
                let own = &r[*at..at + len];
                let end = own.iter().position(|c| *c == 0).unwrap_or(*len);
                *s = match own[0] {
                    0x7f => decode(pool.next().unwrap_or_default()),
                    _ => decode(&own[..end]),
                };
            }
            own
        })
        .collect();
    let file = File { records, strings };
    let top = file.top(1..records.len());
    let mut out = format!("<?xml version=\"1.0\"?><eagle version=\"{major}.{minor:02}\"><drawing>");
    file.layers(&mut out, 1..records.len());
    let find = |k: u8| top.iter().copied().find(|i| records[*i][0] == k);
    if let Some(i) = find(kind::BOARD) {
        file.board(&mut out, i);
    } else if let Some(i) = find(kind::SCHEMATIC) {
        file.schematic(&mut out, i);
    } else {
        // A library: its parts stand alone, or in one record.
        let mut libs = file.libraries(1..records.len()).into_iter();
        let mut one = libs.next().ok_or(Error::NotThisFormat)?;
        for l in libs {
            one.sets.extend(l.sets);
            one.symbols.extend(l.symbols);
            one.packages.extend(l.packages);
            one.named.extend(l.named);
        }
        file.library(&mut out, &one);
    }
    out.push_str("</drawing></eagle>");
    Ok((out, told <= all.len()))
}

/// Whether the file is a board, not a schematic or a library.
pub fn is_board(b: &[u8]) -> bool {
    let (all, _) = b.as_chunks::<SIZE>();
    let told = all.first().map_or(0, |r| count(r, 4));
    all.iter().take(told).any(|r| r[0] == kind::BOARD)
}
