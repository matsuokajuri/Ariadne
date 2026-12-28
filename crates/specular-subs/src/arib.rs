//! Japanese broadcast captions (ARIB STD-B24): in transport streams and Matroska's
//! `S_ARIBSUB`. Characters in cells at exact places, small readings (ruby) over them, colours
//! and boxes; characters the set lacks are sent as pictures (DRCS).
//!
//! What a statement puts on the screen stays until one clears it. [`script`] turns the
//! captions into an ASS script that sets every character in its cell; [`track`] gives the
//! words alone.
//!
//! Also read: the Latin variant of South America (ABNT NBR 15606-1), UTF-8 captions (the
//! Philippines), and the one-segment service for telephones. Not done: blinking, and the
//! geometric (drawn) data units.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{Body, Cue, Span, TextCue, Track};

/// How long the last caption stands when nothing clears it.
const LAST_HOLD_US: i64 = 10_000_000;
/// More characters than a screen can hold.
const MANY: usize = 4000;
/// The script's canvas.
const CANVAS: (f64, f64) = (960.0, 540.0);

/// Captions as an ASS script.
pub struct Script {
    pub header: String,
    /// Start, end and the event as a Matroska block carries it (`ReadOrder, Layer, Style…`).
    pub events: Vec<(i64, i64, String)>,
}

/// `private`: component tag, data component id (two bytes), and which of the languages (from
/// 0). `font`: a Japanese font whose characters fill their em square.
pub fn script<'a>(
    private: &[u8],
    packets: impl IntoIterator<Item = (i64, &'a [u8])>,
    font: &str,
) -> Script {
    let mut s = Script {
        header: format!(
            "[Script Info]\nScriptType: v4.00+\nPlayResX: {}\nPlayResY: {}\nWrapStyle: 2\n\
             ScaledBorderAndShadow: yes\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, \
             PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, \
             StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, \
             MarginL, MarginR, MarginV, Encoding\nStyle: Default,{font},36,&HFFFFFF,&HFFFFFF,\
             &H000000,&H000000,0,0,0,0,100,100,0,0,1,0,0,5,20,20,24,0\n\n[Events]\nFormat: Layer, \
             Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
            CANVAS.0, CANVAS.1
        ),
        events: Vec::new(),
    };
    for screen in decode(private, packets) {
        for (layer, text) in screen.drawn(font) {
            let n = s.events.len();
            s.events.push((
                screen.start_us,
                screen.end_us,
                format!("{n},{layer},Default,,0,0,0,,{text}"),
            ));
        }
    }
    s
}

/// The words of the captions.
pub fn track<'a>(private: &[u8], packets: impl IntoIterator<Item = (i64, &'a [u8])>) -> Track {
    let cues = decode(private, packets).into_iter().filter_map(|s| {
        let t = s.words();
        (!t.is_empty()).then_some(Cue {
            start_us: s.start_us,
            end_us: s.end_us,
            body: Body::Text(t),
        })
    });
    Track::new(cues.collect())
}

/// What stands on the screen from one change to the next.
struct Screen {
    start_us: i64,
    end_us: i64,
    cells: Vec<Cell>,
    /// Without places of its own (one-segment captions).
    loose: bool,
}

/// A character in its cell, both in the canvas's units.
#[derive(Clone)]
struct Cell {
    what: What,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// The character's own size.
    cw: f64,
    ch: f64,
    vertical: bool,
    /// A reading, set at half size.
    ruby: bool,
    look: Look,
}

#[derive(Clone)]
enum What {
    Text(String),
    /// A Latin character set half as wide.
    Narrow(char),
    Drawn(Arc<Picture>),
}

/// A character sent as a picture.
struct Picture {
    w: usize,
    h: usize,
    /// The highest level.
    top: u8,
    levels: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Look {
    /// Colours by their place in the table.
    fg: u8,
    bg: u8,
    edge: Option<u8>,
    underline: bool,
    /// Lines around the cell: below 1, right 2, above 4, left 8.
    lines: u8,
}

const PLAIN: Look = Look {
    fg: 7,
    bg: 8,
    edge: None,
    underline: false,
    lines: 0,
};

/// The default colour table: the eight full colours, clear, seven at two thirds, then the
/// other mixes of four levels; and all of that again half transparent.
fn colour(index: u8) -> [u8; 4] {
    let bits = |v: u8, on: u8| [v & 1, v >> 1 & 1, v >> 2 & 1].map(|b| b * on);
    let mixes = |n: u8| {
        let all = (0..64u8).map(|i| [i >> 4, i >> 2 & 3, i & 3]);
        let own = |c: &[u8; 3]| {
            !c.iter().all(|v| matches!(v, 0 | 3)) && !c.iter().all(|v| matches!(v, 0 | 2))
        };
        all.filter(own)
            .nth(usize::from(n))
            .unwrap_or_default()
            .map(|v| v * 85)
    };
    let ([r, g, b], a) = match index {
        0..=7 => (bits(index, 255), 255),
        8 => ([0; 3], 0),
        9..=15 => (bits(index - 8, 170), 255),
        16..=64 => (mixes(index - 16), 255),
        65..=72 => (bits(index - 65, 255), 128),
        73..=79 => (bits(index - 72, 170), 128),
        _ => (mixes((index - 80).min(48)), 128),
    };
    [r, g, b, a]
}

fn hex([r, g, b, _]: [u8; 4]) -> String {
    format!("&H{b:02X}{g:02X}{r:02X}&")
}

impl Screen {
    /// The script's events: layer and text.
    fn drawn(&self, font: &str) -> Vec<(u8, String)> {
        let mut out = Vec::new();
        if self.loose {
            let lines = self.words().lines.into_iter().map(|l| {
                let spans = l.into_iter().map(|s| {
                    format!(
                        r"{{\1c{}}}{}",
                        hex(s.colour.unwrap_or([255; 4])),
                        quoted(&s.text)
                    )
                });
                spans.collect::<String>()
            });
            let text = lines.collect::<Vec<_>>().join(r"\N");
            if !text.is_empty() {
                out.push((2, format!(r"{{\an2\fs42\bord2}}{text}")));
            }
            return out;
        }
        // The boxes of one colour in one drawing: no seams between them.
        let mut boxes: Vec<([u8; 4], Vec<[f64; 4]>)> = Vec::new();
        let mut add = |c: [u8; 4], r: [f64; 4]| {
            let i = boxes.iter().position(|b| b.0 == c).unwrap_or(boxes.len());
            if i == boxes.len() {
                boxes.push((c, Vec::new()));
            }
            match boxes[i].1.last_mut() {
                // Goes on to the right of the one before.
                Some(l) if (l[1], l[3]) == (r[1], r[3]) && (l[2] - r[0]).abs() < 0.01 => {
                    l[2] = r[2]
                }
                _ => boxes[i].1.push(r),
            }
        };
        for c in &self.cells {
            let bg = colour(c.look.bg);
            if bg[3] > 0 {
                add(bg, [c.x, c.y, c.x + c.w, c.y + c.h]);
            }
        }
        for c in self.cells.iter().filter(|c| c.look.lines != 0) {
            let ([x0, y0], [x1, y1]) = ([c.x, c.y], [c.x + c.w, c.y + c.h]);
            let sides = [
                [x0, y1 - 2.0, x1, y1],
                [x1 - 2.0, y0, x1, y1],
                [x0, y0, x1, y0 + 2.0],
                [x0, y0, x0 + 2.0, y1],
            ];
            for (i, s) in sides.into_iter().enumerate() {
                if c.look.lines >> i & 1 != 0 {
                    add(colour(c.look.fg), s);
                }
            }
        }
        for (i, (c, rects)) in boxes.iter().enumerate() {
            let path: String = rects.iter().map(|r| rect(*r, [0.0, 0.0])).collect();
            let alpha = 255 - c[3];
            let c = hex(*c);
            out.push((
                u8::from(i > 0),
                format!(r"{{\an7\pos(0,0)\1c{c}\1a&H{alpha:02X}&\p4}}{path}"),
            ));
        }
        out.extend(
            self.cells
                .iter()
                .flat_map(|c| c.glyphs(font))
                .map(|t| (2, t)),
        );
        out
    }

    /// The words, line by line, without the readings.
    fn words(&self) -> TextCue {
        let mut lines: Vec<(f64, Vec<Span>)> = Vec::new();
        let mut last: Option<&Cell> = None;
        for c in self.cells.iter().filter(|c| !c.ruby) {
            let at = |c: &Cell| if c.vertical { -c.x } else { c.y + c.h };
            let line = at(c);
            let i = lines.iter().position(|l| (l.0 - line).abs() < 1.0);
            let i = i.unwrap_or_else(|| {
                lines.push((line, Vec::new()));
                lines.len() - 1
            });
            let spans = &mut lines[i].1;
            // Another speaker's words further along the line.
            if let Some(l) = last
                && (at(l) - line).abs() < 1.0
                && !c.vertical
                && c.x > l.x + l.w * 1.5
            {
                spans.push(Span::plain("\u{3000}"));
            }
            last = Some(c);
            let text = match &c.what {
                What::Text(t) => t.clone(),
                What::Narrow(c) => c.to_string(),
                What::Drawn(_) => "〓".into(),
            };
            let colour = Some(colour(c.look.fg)).filter(|c| *c != [255; 4]);
            match spans.last_mut() {
                Some(s) if s.colour == colour => s.text += &text,
                _ => spans.push(Span {
                    colour,
                    underline: c.look.underline,
                    ..Span::plain(text)
                }),
            }
        }
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        let blank = |l: &[Span]| l.iter().all(|s| s.text.trim().is_empty());
        lines.retain(|(_, l)| !blank(l));
        let low = lines.first().is_none_or(|l| l.0 > CANVAS.1 * 0.4);
        TextCue {
            lines: lines.into_iter().map(|(_, l)| l).collect(),
            align: if low { 2 } else { 8 },
            pos: None,
            margin_v: None,
            flow: Default::default(),
        }
    }
}

/// A rectangle as a drawing in eighths, measured from `at`.
fn rect([x0, y0, x1, y1]: [f64; 4], at: [f64; 2]) -> String {
    let n = |v: f64| (v * 8.0).round() as i64;
    let (x0, x1) = (n(x0 - at[0]), n(x1 - at[0]));
    let (y0, y1) = (n(y0 - at[1]), n(y1 - at[1]));
    format!("m {x0} {y0} l {x1} {y0} {x1} {y1} {x0} {y1} ")
}

/// Text that means nothing to a script.
fn quoted(s: &str) -> String {
    let c = |c| match c {
        '{' => '｛',
        '}' => '｝',
        '\\' => '＼',
        c => c,
    };
    s.chars().map(c).collect()
}

impl Cell {
    /// The character's events.
    fn glyphs(&self, font: &str) -> Vec<String> {
        let fg = colour(self.look.fg);
        let (cx, cy) = (self.x + self.w / 2.0, self.y + self.h / 2.0);
        let mut tags = format!(r"\1c{}", hex(fg));
        if fg[3] < 255 {
            tags += &format!(r"\1a&H{:02X}&", 255 - fg[3]);
        }
        // Without a box behind them the characters get an edge, or they drown in the picture.
        let edge = match self.look.edge {
            Some(e) => Some(colour(e)),
            None => (colour(self.look.bg)[3] == 0).then_some([0, 0, 0, 255]),
        };
        if let Some(e) = edge {
            let width = if self.ruby { 1.5 } else { 2.0 };
            tags += &format!(r"\bord{width}\3c{}", hex(e));
        }
        if self.look.underline {
            tags += r"\u1";
        }
        let (text, across) = match &self.what {
            What::Drawn(p) => return p.events(self, &tags),
            What::Text(t) if t.trim().is_empty() => return Vec::new(),
            What::Narrow(c) if c.is_whitespace() => return Vec::new(),
            What::Text(t) => (quoted(t), self.cw),
            What::Narrow(c) => (quoted(&c.to_string()), self.cw * 2.0),
        };
        // Set on its side, a character's height runs across the line.
        let (size, across) = if self.vertical {
            tags += &format!(r"\fn@{font}\frz-90");
            (self.cw, self.ch)
        } else {
            (self.ch, across)
        };
        tags += &format!(r"\fs{}", short(size));
        if (across - size).abs() > 0.01 {
            tags += &format!(r"\fscx{}", short(across / size * 100.0));
        }
        let at = (short(cx), short(cy));
        vec![format!(r"{{\pos({},{}){tags}}}{text}", at.0, at.1)]
    }
}

/// A number without needless zeros.
fn short(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl Picture {
    /// One drawing for each level: the lower ones let the picture through.
    fn events(&self, c: &Cell, tags: &str) -> Vec<String> {
        let (x, y) = (c.x + (c.w - c.cw) / 2.0, c.y + (c.h - c.ch) / 2.0);
        let (sx, sy) = (c.cw / self.w as f64, c.ch / self.h as f64);
        let path = |on: &dyn Fn(u8) -> bool| {
            let mut out = String::new();
            for (j, row) in self.levels.chunks_exact(self.w).enumerate() {
                let mut i = 0;
                while i < row.len() {
                    let n = row[i..].iter().take_while(|v| on(**v)).count();
                    if n > 0 {
                        let r = [i, j, i + n, j + 1].map(|v| v as f64);
                        out += &rect([r[0] * sx, r[1] * sy, r[2] * sx, r[3] * sy], [0.0, 0.0]);
                    }
                    i += n.max(1);
                }
            }
            out
        };
        let place = format!(r"\an7\pos({},{})", short(x), short(y));
        let mut out = Vec::new();
        // The edge goes around the whole shape, under it.
        if tags.contains(r"\bord") {
            let all = path(&|v| v > 0);
            if !all.is_empty() {
                out.push(format!(r"{{{place}{tags}\1a&HFF&\p4}}{all}"));
            }
        }
        for level in 1..=self.top {
            let p = path(&|v| v == level);
            if !p.is_empty() {
                let alpha = u32::from(colour(c.look.fg)[3]);
                let clear = 255 - u32::from(level) * alpha / u32::from(self.top);
                out.push(format!(r"{{{place}{tags}\bord0\1a&H{clear:02X}&\p4}}{p}"));
            }
        }
        out
    }
}

/// A set of characters that codes can stand for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Set {
    Kanji,
    /// JIS X 0213's two planes, sent as sets of their own.
    Plane1,
    Alnum,
    Hiragana,
    Katakana,
    /// The half-width forms of JIS X 0201.
    Half,
    Macro,
    /// Pictures sent along: 0 with two-byte codes, 1–15 with one.
    Sent(u8),
    /// South America: ISO 8859-15's upper half, and the signs.
    Latin,
    Signs,
    /// Mosaics and unknown sets: nothing to show, one or two bytes a character.
    Other(u8),
}

impl Set {
    fn bytes(self) -> usize {
        match self {
            Set::Kanji | Set::Plane1 | Set::Sent(0) => 2,
            Set::Other(n) => usize::from(n),
            _ => 1,
        }
    }

    /// By the final byte of its designation.
    fn named(end: u8, sent: bool, two: bool) -> Set {
        match (sent, end) {
            (true, 0x40..=0x4F) => Set::Sent(end - 0x40),
            (true, 0x70) => Set::Macro,
            (false, 0x42) => Set::Kanji,
            (false, 0x39) => Set::Plane1,
            (false, 0x4A | 0x36) => Set::Alnum,
            (false, 0x30 | 0x37) => Set::Hiragana,
            (false, 0x31 | 0x38) => Set::Katakana,
            (false, 0x49) => Set::Half,
            (false, 0x4B) => Set::Latin,
            (false, 0x4C) => Set::Signs,
            _ => Set::Other(if two { 2 } else { 1 }),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Coding {
    /// Japan's eight-unit code, and the one-segment service's variant.
    Jis,
    Phone,
    Latin,
    Utf8,
}

struct Decoder {
    coding: Coding,
    /// Which language's statements to take, 1–8.
    language: u8,
    /// The size setting the management data gives (as SWF numbers them).
    format: u8,
    s: State,
    /// The default macros' replacements.
    macros: HashMap<u8, Vec<u8>>,
    sent: HashMap<(u8, u16), Arc<Picture>>,
    cells: Vec<Cell>,
    since_us: i64,
    /// Told to wait, and nothing came after it.
    waited: bool,
    done: Vec<Screen>,
}

/// What a statement sets, and "clear screen" sets back.
#[derive(Clone)]
struct State {
    g: [Set; 4],
    left: usize,
    right: usize,
    single: Option<usize>,
    plane: (f64, f64),
    vertical: bool,
    /// The area written to: left, top, width, height.
    area: [f64; 4],
    /// The characters' size and the gaps between them and between lines.
    size: (f64, f64),
    gaps: (f64, f64),
    /// The size's factors, along and across the line.
    scale: (f64, f64),
    /// How far along the line, and the line's far edge.
    pos: Option<(f64, f64)>,
    palette: u8,
    look: Look,
    repeat: usize,
}

impl State {
    fn new(coding: Coding, format: u8) -> State {
        let g = match coding {
            Coding::Phone => [Set::Sent(1), Set::Alnum, Set::Kanji, Set::Macro],
            Coding::Latin => [Set::Alnum, Set::Alnum, Set::Latin, Set::Signs],
            _ => [Set::Kanji, Set::Alnum, Set::Hiragana, Set::Macro],
        };
        let mut s = State {
            g,
            left: 0,
            right: 2,
            single: None,
            plane: CANVAS,
            vertical: false,
            area: [0.0; 4],
            size: (36.0, 36.0),
            gaps: (4.0, 24.0),
            scale: (1.0, 1.0),
            pos: None,
            palette: 0,
            look: PLAIN,
            repeat: 1,
        };
        s.format(format);
        if coding == Coding::Latin {
            s.gaps = (2.0, 16.0);
        }
        s
    }

    /// SWF: the plane written on, and the way of writing.
    fn format(&mut self, n: u8) {
        let (plane, vertical) = match n {
            5 | 6 => ((1920.0, 1080.0), n == 6),
            9 | 10 => ((720.0, 480.0), n == 10),
            _ => (CANVAS, n == 8),
        };
        (self.plane, self.vertical) = (plane, vertical);
        self.area = [0.0, 0.0, plane.0, plane.1];
        self.gaps = (
            if vertical { 12.0 } else { 4.0 },
            if plane.0 == 720.0 { 16.0 } else { 24.0 },
        );
        self.pos = None;
    }

    /// A cell's size, along and across the line.
    fn cell(&self) -> (f64, f64) {
        (
            (self.size.0 + self.gaps.0) * self.scale.0,
            (self.size.1 + self.gaps.1) * self.scale.1,
        )
    }

    /// The room for lines: along and across them.
    fn room(&self) -> (f64, f64) {
        let [_, _, w, h] = self.area;
        if self.vertical { (h, w) } else { (w, h) }
    }

    /// Where the next character goes; the last line until something else is said.
    fn here(&self) -> (f64, f64) {
        let across = self.cell().1.max(1.0);
        self.pos
            .unwrap_or((0.0, (self.room().1 / across).floor().max(1.0) * across))
    }

    /// Moves by cells and lines, turning at the area's edges.
    fn go(&mut self, cells: f64, lines: f64) {
        let ((along, across), room) = (self.cell(), self.room());
        let (mut a, mut l) = self.here();
        a += cells * along;
        l += lines * across;
        if a < -0.01 {
            a = ((room.0 / along.max(1.0)).floor() - 1.0).max(0.0) * along;
            l -= across;
        } else if cells > 0.0 && a >= room.0 - 0.01 {
            a = 0.0;
            l += across;
        }
        if l > room.1 + 0.01 {
            l = across;
        } else if l < across - 0.01 {
            l = (room.1 / across.max(1.0)).floor().max(1.0) * across;
        }
        self.pos = Some((a, l));
    }
}

fn decode<'a>(private: &[u8], packets: impl IntoIterator<Item = (i64, &'a [u8])>) -> Vec<Screen> {
    let phone = match *private {
        [_, hi, lo, ..] => u16::from_be_bytes([hi, lo]) == 0x0012,
        _ => false,
    };
    let coding = if phone { Coding::Phone } else { Coding::Jis };
    let mut d = Decoder {
        coding,
        language: private.get(3).map_or(1, |n| n.saturating_add(1)),
        format: 7,
        s: State::new(coding, 7),
        macros: HashMap::new(),
        sent: HashMap::new(),
        cells: Vec::new(),
        since_us: 0,
        waited: false,
        done: Vec::new(),
    };
    let mut last = 0;
    for (t, data) in packets {
        d.packet(data, t);
        last = last.max(t);
    }
    d.clear((last + LAST_HOLD_US).max(d.since_us + LAST_HOLD_US));
    d.done
}

impl Decoder {
    /// One PES packet's payload: a data group.
    fn packet(&mut self, data: &[u8], t: i64) -> Option<()> {
        let head = match data {
            // The data and private stream identifiers, the header's length.
            [0x80 | 0x81, _, n, ..] => 3 + usize::from(n & 0x0F),
            _ => 0,
        };
        let g = data.get(head..)?;
        let id = g.first()? >> 2 & 0x1F;
        let size = usize::from(u16::from_be_bytes([*g.get(3)?, *g.get(4)?]));
        let d = &g[5..(5 + size).min(g.len())];
        let timed = d.first()? >> 6;
        if id == 0 {
            // Management: the languages, and units (pictures of characters).
            let mut p = 1 + if timed == 2 { 5 } else { 0 };
            let n = *d.get(p)?;
            p += 1;
            for i in 0..n {
                let mode = d.get(p)? & 0x0F;
                p += if matches!(mode, 0x0C..=0x0E) { 2 } else { 1 };
                let l = d.get(p..p + 4)?;
                if i + 1 == self.language {
                    self.format = match l[3] >> 4 {
                        6 => 5,
                        7 => 6,
                        9 => 8,
                        10 => 9,
                        11 => 10,
                        _ => 7,
                    };
                    if self.coding != Coding::Phone {
                        self.coding = match l[..3].to_ascii_lowercase()[..] {
                            [b'p', b'o', b'r'] | [b's', b'p', b'a'] => Coding::Latin,
                            _ if l[3] >> 2 & 3 == 1 => Coding::Utf8,
                            _ => Coding::Jis,
                        };
                    }
                }
                p += 4;
            }
            self.units(d.get(p + 3..)?, t);
        } else if id == self.language {
            let p = 1 + if matches!(timed, 1 | 2) { 5 } else { 0 };
            // What the statement leaves standing goes on beside the new.
            self.cut(t);
            self.s = State::new(self.coding, self.format);
            self.units(d.get(p + 3..)?, t);
        }
        Some(())
    }

    fn units(&mut self, mut d: &[u8], t: i64) {
        while let &[0x1F, kind, a, b, c, ref rest @ ..] = d {
            let n = usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c);
            let body = &rest[..n.min(rest.len())];
            d = &rest[body.len()..];
            match kind {
                0x20 => {
                    let mut now = t;
                    self.text(body, &mut now, 0);
                    // A wait at the very end is how long the caption is to stand.
                    if std::mem::take(&mut self.waited) {
                        self.clear(now);
                    }
                }
                0x30 => _ = self.pictures(body, false),
                0x31 => _ = self.pictures(body, true),
                _ => {}
            }
        }
    }

    /// Characters sent as pictures.
    fn pictures(&mut self, d: &[u8], two: bool) -> Option<()> {
        let mut p = 1;
        for _ in 0..*d.first()? {
            let code = u16::from_be_bytes([*d.get(p)?, *d.get(p + 1)?]);
            let fonts = *d.get(p + 2)?;
            p += 3;
            for _ in 0..fonts {
                let mode = d.get(p)? & 0x0F;
                p += 1;
                if mode > 1 {
                    // Drawn by commands.
                    p += 4 + usize::from(u16::from_be_bytes([*d.get(p + 2)?, *d.get(p + 3)?]));
                    continue;
                }
                let top = d.get(p)?.saturating_add(1);
                let (w, h) = (usize::from(*d.get(p + 1)?), usize::from(*d.get(p + 2)?));
                p += 3;
                let bits = (8 - top.leading_zeros()) as usize;
                let body = d.get(p..p + (w * h * bits).div_ceil(8))?;
                p += body.len();
                if w == 0 || h == 0 {
                    continue;
                }
                let bit = |i: usize| body[i / 8] >> (7 - i % 8) & 1;
                let level = |i: usize| (0..bits).fold(0, |v, b| v << 1 | bit(i * bits + b));
                let picture = Picture {
                    w,
                    h,
                    top,
                    levels: (0..w * h).map(level).collect(),
                };
                let key = if two {
                    (0, code & 0x7F7F)
                } else {
                    ((code >> 8) as u8 & 0x0F, code & 0x7F)
                };
                self.sent.insert(key, Arc::new(picture));
            }
        }
        Some(())
    }

    /// The screen changes at `t`: what stood until then is one picture.
    fn cut(&mut self, t: i64) {
        if !self.cells.is_empty() && t > self.since_us {
            self.done.push(Screen {
                start_us: self.since_us,
                end_us: t,
                cells: self.cells.clone(),
                loose: self.coding == Coding::Phone,
            });
        }
        self.since_us = t;
    }

    fn clear(&mut self, t: i64) {
        self.cut(t);
        self.waited = false;
        self.cells.clear();
        self.s = State::new(self.coding, self.format);
    }

    /// A statement's body, or a macro's.
    fn text(&mut self, d: &[u8], now: &mut i64, depth: u8) -> Option<()> {
        let mut p = 0;
        while let Some(&c) = d.get(p) {
            p += 1;
            let s = &mut self.s;
            match c {
                0x08 => s.go(-1.0, 0.0),
                0x09 => s.go(1.0, 0.0),
                0x0A => s.go(0.0, 1.0),
                0x0B => s.go(0.0, -1.0),
                0x0C => self.clear(*now),
                0x0D => {
                    s.go(0.0, 1.0);
                    let line = s.here().1;
                    s.pos = Some((0.0, line));
                }
                0x0E => s.left = 1,
                0x0F => s.left = 0,
                0x16 => {
                    let n = d.get(p)? & 0x3F;
                    p += 1;
                    (0..n).for_each(|_| s.go(1.0, 0.0));
                }
                0x19 => s.single = Some(2),
                0x1D => s.single = Some(3),
                0x1C => {
                    let (line, along) = (d.get(p)? & 0x3F, d.get(p + 1)? & 0x3F);
                    p += 2;
                    let c = s.cell();
                    s.pos = Some((f64::from(along) * c.0, f64::from(line + 1) * c.1));
                }
                0x1B => p += self.escape(d.get(p..)?)?,
                0x00..=0x1F | 0x7F | 0xA0 | 0xFF if self.coding != Coding::Utf8 => {}
                0x00..=0x1F | 0x7F => {}
                0x20 => {
                    let (what, narrow) = match self.coding {
                        Coding::Latin | Coding::Utf8 => (" ", true),
                        _ => ("\u{3000}", false),
                    };
                    self.put(if narrow {
                        What::Narrow(' ')
                    } else {
                        What::Text(what.into())
                    });
                }
                _ if self.coding == Coding::Utf8 && c < 0x80 => {
                    self.put(What::Narrow(char::from(c)));
                }
                // UTF-8 sends the upper control codes as the characters they are.
                0xC2 if self.coding == Coding::Utf8 && matches!(d.get(p), Some(0x80..=0x9F)) => {
                    let code = d[p];
                    p += 1;
                    p += self.control(code, d.get(p..)?, now)?;
                }
                _ if self.coding == Coding::Utf8 => {
                    let n = match c {
                        0xC0..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        0xF0..=0xF7 => 4,
                        _ => continue,
                    };
                    let bytes = d.get(p - 1..p - 1 + n)?;
                    p += n - 1;
                    if let Some(c) = std::str::from_utf8(bytes)
                        .ok()
                        .and_then(|s| s.chars().next())
                    {
                        self.put(if wide(c) {
                            What::Text(c.into())
                        } else {
                            What::Narrow(c)
                        });
                    }
                }
                0x80..=0x9F => p += self.control(c, d.get(p..)?, now)?,
                _ => {
                    let set = match (s.single.take(), c < 0x80) {
                        (Some(g), _) => s.g[g],
                        (None, true) => s.g[s.left],
                        (None, false) => s.g[s.right],
                    };
                    let first = c & 0x7F;
                    let code = if set.bytes() == 2 {
                        let second = d.get(p)? & 0x7F;
                        p += 1;
                        u16::from_be_bytes([first, second])
                    } else {
                        u16::from(first)
                    };
                    if set == Set::Macro {
                        // A macro may not call others without end.
                        if depth < 4 {
                            let body = match self.macros.get(&first) {
                                Some(m) => m.clone(),
                                None => default_macro(first),
                            };
                            self.text(&body, now, depth + 1);
                        }
                    } else if let Some(w) = self.what(set, code) {
                        self.put(w);
                    }
                }
            }
        }
        Some(())
    }

    /// After ESC: which set is where. Gives the length read.
    fn escape(&mut self, d: &[u8]) -> Option<usize> {
        let s = &mut self.s;
        let c = *d.first()?;
        match c {
            0x6E => s.left = 2,
            0x6F => s.left = 3,
            0x7E => s.right = 1,
            0x7D => s.right = 2,
            0x7C => s.right = 3,
            0x28..=0x2B => {
                let sent = *d.get(1)? == 0x20;
                let end = *d.get(1 + usize::from(sent))?;
                s.g[usize::from(c - 0x28)] = Set::named(end, sent, false);
                return Some(2 + usize::from(sent));
            }
            0x24 => {
                let mut n = 1;
                let mut to = 0;
                if let g @ 0x28..=0x2B = *d.get(n)? {
                    to = usize::from(g - 0x28);
                    n += 1;
                }
                let sent = *d.get(n)? == 0x20;
                n += usize::from(sent);
                s.g[to] = Set::named(*d.get(n)?, sent, true);
                return Some(n + 1);
            }
            _ => {}
        }
        Some(1)
    }

    /// The upper control codes. Gives the length of what follows the code.
    fn control(&mut self, c: u8, d: &[u8], now: &mut i64) -> Option<usize> {
        let s = &mut self.s;
        let one = || d.first().copied();
        Some(match c {
            0x80..=0x87 => {
                s.look.fg = s.palette << 4 | c & 7;
                0
            }
            0x88..=0x8A => {
                s.scale = [(0.5, 0.5), (0.5, 1.0), (1.0, 1.0)][usize::from(c - 0x88)];
                0
            }
            0x8B => {
                s.scale = match one()? {
                    0x41 => (1.0, 2.0),
                    0x44 => (2.0, 1.0),
                    0x45 => (2.0, 2.0),
                    0x60 => (0.25, 0.25),
                    _ => s.scale,
                };
                1
            }
            0x90 => match one()? {
                0x20 => {
                    s.palette = d.get(1)? & 7;
                    2
                }
                v => {
                    match v >> 4 {
                        4 => s.look.fg = s.palette << 4 | v & 15,
                        5 => s.look.bg = s.palette << 4 | v & 15,
                        _ => {}
                    }
                    1
                }
            },
            0x91 | 0x93 | 0x94 => 1,
            0x92 => 1 + usize::from(one()? == 0x20),
            0x95 => {
                // Defines macros: up to MACRO 04/15.
                let end = d.windows(2).position(|w| w == [0x95, 0x4F])?;
                if one()? == 0x40 && end > 2 {
                    self.macros.insert(d[1] & 0x7F, d[2..end].to_vec());
                }
                end + 2
            }
            0x97 => {
                s.look.lines = one()? & 15;
                1
            }
            0x98 => {
                s.repeat = match one()? & 0x3F {
                    // To the end of the line.
                    0 => {
                        let along = s.cell().0.max(1.0);
                        ((s.room().0 - s.here().0) / along).floor().max(1.0) as usize
                    }
                    n => usize::from(n),
                };
                1
            }
            0x99 | 0x9A => {
                s.look.underline = c == 0x9A;
                0
            }
            0x9B => {
                let n = d.iter().position(|b| (0x40..0x80).contains(b))?;
                self.sequence(&d[..n], d[n]);
                n + 1
            }
            0x9D => {
                let (kind, v) = (one()?, d.get(1)?);
                if kind == 0x20 {
                    let later = *now + i64::from(v & 0x3F) * 100_000;
                    // Characters so far show from the old time on, later ones from the new.
                    self.cut(later);
                    self.waited = true;
                    *now = later;
                }
                2
            }
            _ => 0,
        })
    }

    /// A control sequence: numbers, then what they mean.
    fn sequence(&mut self, d: &[u8], end: u8) {
        let text: String = d.iter().map(|&b| char::from(b)).collect();
        let n: Vec<f64> = text
            .trim_end()
            .split(';')
            .map(|v| v.trim().parse::<u16>().map_or(0.0, f64::from))
            .collect();
        let a = n.first().copied().unwrap_or(0.0);
        let b = n.get(1).copied();
        let s = &mut self.s;
        match (end, b) {
            (0x53, _) => s.format(a as u8),
            (0x56, Some(b)) => (s.area[2], s.area[3]) = (a, b),
            (0x57, Some(b)) => s.size = (a, b),
            (0x58, _) => s.gaps.0 = a,
            (0x59, _) => s.gaps.1 = a,
            (0x5F, Some(b)) => (s.area[0], s.area[1]) = (a, b),
            (0x61, Some(b)) => {
                let [x, y, w, _] = s.area;
                s.pos = Some(if s.vertical {
                    (b - y, x + w - a)
                } else {
                    (a - x, b - y)
                });
            }
            // The edge: hemming in a colour, "palette and number" in four digits.
            (0x63, b) => {
                let c = b.unwrap_or(0.0) as u16;
                s.look.edge = (a == 1.0).then_some((((c / 100 % 8) << 4) | (c % 100 % 16)) as u8);
            }
            _ => {}
        }
    }

    fn what(&self, set: Set, code: u16) -> Option<What> {
        let nth = |s: &str| s.chars().nth(usize::from(code).checked_sub(0x21)?);
        let c = match set {
            Set::Kanji | Set::Plane1 => {
                return Some(What::Text(kanji((code >> 8) as u8, code as u8)));
            }
            Set::Alnum => {
                let c = char::from(code as u8);
                if matches!(self.coding, Coding::Latin) || self.s.scale.0 < self.s.scale.1 {
                    return Some(What::Narrow(match c {
                        '\\' if self.coding != Coding::Latin => '¥',
                        c => c,
                    }));
                }
                match c {
                    '\\' => '￥',
                    '~' => '￣',
                    c => char::from_u32(u32::from(c) + 0xFEE0)?,
                }
            }
            Set::Hiragana => nth(HIRAGANA)?,
            Set::Katakana => nth(KATAKANA)?,
            Set::Half => char::from_u32(u32::from(code) - 0x21 + 0xFF61).filter(|_| code < 0x60)?,
            Set::Latin => {
                let b = [code as u8 | 0x80];
                let (s, _) = encoding_rs::ISO_8859_15.decode_without_bom_handling(&b);
                return s.chars().next().map(What::Narrow);
            }
            Set::Signs => {
                return LATIN_SIGNS
                    .iter()
                    .find(|(c, _)| u16::from(*c) == code)
                    .map(|(_, s)| What::Narrow(*s));
            }
            Set::Sent(n) => {
                return Some(match self.sent.get(&(n, code)) {
                    Some(p) => What::Drawn(Arc::clone(p)),
                    None => What::Text("〓".into()),
                });
            }
            Set::Macro | Set::Other(_) => return None,
        };
        Some(What::Text(c.into()))
    }

    /// Sets a character in the next cell.
    fn put(&mut self, what: What) {
        for _ in 0..std::mem::replace(&mut self.s.repeat, 1) {
            let s = &self.s;
            let (along, across) = s.cell();
            if along <= 0.0 || across <= 0.0 || self.cells.len() >= MANY {
                return;
            }
            // No room left on the line for a whole cell.
            if s.here().0 + along > s.room().0 + 0.01 && s.here().0 > 0.0 {
                let line = s.here().1;
                self.s.pos = Some((0.0, line));
                self.s.go(0.0, 1.0);
            }
            let s = &self.s;
            let (a, l) = s.here();
            let [x, y, w, _] = s.area;
            let size = (s.size.0 * s.scale.0, s.size.1 * s.scale.1);
            let ([x, y, w, h], (cw, ch)) = if s.vertical {
                ([x + w - l, y + a, across, along], (size.1, size.0))
            } else {
                ([x + a, y + l - across, along, across], size)
            };
            // Onto the canvas.
            let (kx, ky) = (CANVAS.0 / s.plane.0, CANVAS.1 / s.plane.1);
            let (x, y) = (x * kx, y * ky);
            // Written over what was there.
            self.cells.retain(|c| (c.x, c.y) != (x, y));
            self.waited = false;
            self.cells.push(Cell {
                what: what.clone(),
                x,
                y,
                w: w * kx,
                h: h * ky,
                cw: cw * kx,
                ch: ch * ky,
                vertical: s.vertical,
                ruby: s.scale.0 < 1.0 && s.scale.1 < 1.0,
                look: s.look,
            });
            self.s.pos = Some((a + along, l));
        }
    }
}

/// Fills a square of its own (Japanese, Chinese and Korean writing).
fn wide(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F000..=0x3FFFF)
}

/// The macros that need no definition: they only say which sets are where.
fn default_macro(n: u8) -> Vec<u8> {
    let sets: [&[u8]; 4] = match n {
        0x60 => [b"\x24\x42", b"\x29\x4A", b"\x2A\x30", b"\x2B\x20\x70"],
        0x61 => [b"\x24\x42", b"\x29\x31", b"\x2A\x30", b"\x2B\x20\x70"],
        0x62 => [b"\x24\x42", b"\x29\x20\x41", b"\x2A\x30", b"\x2B\x20\x70"],
        0x63 => [b"\x28\x32", b"\x29\x34", b"\x2A\x35", b"\x2B\x20\x70"],
        0x64 => [b"\x28\x32", b"\x29\x33", b"\x2A\x35", b"\x2B\x20\x70"],
        0x65 => [b"\x28\x32", b"\x29\x20\x41", b"\x2A\x35", b"\x2B\x20\x70"],
        0x66 => [
            b"\x28\x20\x41",
            b"\x29\x20\x42",
            b"\x2A\x20\x43",
            b"\x2B\x20\x70",
        ],
        0x67 => [
            b"\x28\x20\x44",
            b"\x29\x20\x45",
            b"\x2A\x20\x46",
            b"\x2B\x20\x70",
        ],
        0x68 => [
            b"\x28\x20\x47",
            b"\x29\x20\x48",
            b"\x2A\x20\x49",
            b"\x2B\x20\x70",
        ],
        0x69 => [
            b"\x28\x20\x4A",
            b"\x29\x20\x4B",
            b"\x2A\x20\x4C",
            b"\x2B\x20\x70",
        ],
        0x6A => [
            b"\x28\x20\x4D",
            b"\x29\x20\x4E",
            b"\x2A\x20\x4F",
            b"\x2B\x20\x70",
        ],
        0x6B => [b"\x24\x42", b"\x29\x20\x42", b"\x2A\x30", b"\x2B\x20\x70"],
        0x6C => [b"\x24\x42", b"\x29\x20\x43", b"\x2A\x30", b"\x2B\x20\x70"],
        0x6D => [b"\x24\x42", b"\x29\x20\x44", b"\x2A\x30", b"\x2B\x20\x70"],
        0x6E => [b"\x28\x31", b"\x29\x30", b"\x2A\x4A", b"\x2B\x20\x70"],
        0x6F => [b"\x28\x4A", b"\x29\x32", b"\x2A\x20\x41", b"\x2B\x20\x70"],
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for s in sets {
        out.push(0x1B);
        out.extend(s);
    }
    // G0 on the left, G2 on the right.
    out.extend(b"\x0F\x1B\x7D");
    out
}

/// A character of the kanji set, by its two seven-bit codes.
fn kanji(a: u8, b: u8) -> String {
    let (row, cell) = (a.wrapping_sub(0x20), b.wrapping_sub(0x20));
    if let Some((_, s)) = ROWS.iter().find(|(r, _)| *r == row) {
        return match s.chars().nth(usize::from(cell).wrapping_sub(1)) {
            // Signs without a code of their own.
            Some(c @ '\u{E2A5}'..='\u{E2C2}') => WORDS[(u32::from(c) - 0xE2A5) as usize].into(),
            Some('\u{FFFD}') | None => "〓".into(),
            Some(c) => c.into(),
        };
    }
    let code = [a | 0x80, b | 0x80];
    let (s, bad) = encoding_rs::EUC_JP.decode_without_bom_handling(&code);
    if bad { "〓".into() } else { s.into_owned() }
}

/// Instruments, 92–56 to 92–85; the last five take two cells each.
const WORDS: [&str; 30] = [
    "(vn)", "(ob)", "(cb)", "(ce)", "(mb)", "(hp)", "(br)", "(p)", "(s)", "(ms)", "(t)", "(bs)",
    "(b)", "(tb)", "(tp)", "(ds)", "(ag)", "(eg)", "(vo)", "(fl)", "(ke", "y)", "(sa", "x)", "(sy",
    "n)", "(or", "g)", "(pe", "r)",
];

/// South America's signs.
const LATIN_SIGNS: [(u8, char); 21] = [
    (0x21, '♪'),
    (0x30, '¤'),
    (0x31, '¦'),
    (0x32, '¨'),
    (0x33, '´'),
    (0x34, '¸'),
    (0x35, '¼'),
    (0x36, '½'),
    (0x37, '¾'),
    (0x40, '…'),
    (0x41, '█'),
    (0x42, '‘'),
    (0x43, '’'),
    (0x44, '“'),
    (0x45, '”'),
    (0x46, '•'),
    (0x47, '™'),
    (0x48, '⅛'),
    (0x49, '⅜'),
    (0x4A, '⅝'),
    (0x4B, '⅞'),
];

const HIRAGANA: &str = "ぁあぃいぅうぇえぉおかがきぎくぐけげこごさざしじすずせぜそぞただちぢっつづてでとどなにぬねのはばぱひびぴふぶぷへべぺほぼぽまみむめもゃやゅゆょよらりるれろゎわゐゑをん\u{3000}\u{3000}\u{3000}ゝゞー。「」、・";
const KATAKANA: &str = "ァアィイゥウェエォオカガキギクグケゲコゴサザシジスズセゼソゾタダチヂッツヅテデトドナニヌネノハバパヒビピフブプヘベペホボポマミムメモャヤュユョヨラリルレロヮワヰヱヲンヴヵヶヽヾー。「」、・";

/// The rows of the kanji set that differ from JIS X 0208: JIS X 0213's additions, and the
/// broadcasters' own signs in 90–94 (STD-B24 table 7-19, with the Unicode it gives).
const ROWS: &[(u8, &str)] = &[
    (
        1,
        "\u{3000}、。，．・：；？！\u{309b}\u{309c}\u{b4}\u{ff40}\u{a8}\u{ff3e}\u{ffe3}＿\u{30fd}\u{30fe}\u{309d}\u{309e}〃仝\u{3005}〆〇\u{30fc}―‐／＼〜‖｜…‥‘’“”（）〔〕［］｛｝〈〉《》「」『』【】＋−±×÷＝≠＜＞≦≧∞∴♂♀°′″℃￥＄￠￡％＃＆＊＠§☆★○●◎◇",
    ),
    (
        2,
        "◆□■△▲▽▼※〒→←↑↓〓＇＂－～\u{3033}\u{3034}\u{3035}\u{303b}〼ヿゟ∈∋⊆⊇⊂⊃∪∩⊄⊅⊊⊋∉∅⌅⌆∧∨￢⇒⇔∀∃⊕⊖⊗∥∦⦅⦆〘〙〖〗∠⊥⌒∂∇≡≒≪≫√∽∝∵∫∬≢≃≅≈≶≷↔Å‰♯♭♪†‡¶♮♫♬♩◯",
    ),
    (
        3,
        "▷▶◁◀↗↘↖↙⇄⇨⇦⇧⇩⤴⤵０１２３４５６７８９⦿◉〽﹆﹅◦•ＡＢＣＤＥＦＧＨＩＪＫＬＭＮＯＰＱＲＳＴＵＶＷＸＹＺ∓ℵℏ㏋ℓ℧ａｂｃｄｅｆｇｈｉｊｋｌｍｎｏｐｑｒｓｔｕｖｗｘｙｚ゠–⧺⧻",
    ),
    (
        4,
        "ぁあぃいぅうぇえぉおかがきぎくぐけげこごさざしじすずせぜそぞただちぢっつづてでとどなにぬねのはばぱひびぴふぶぷへべぺほぼぽまみむめもゃやゅゆょよらりるれろゎわゐゑをんゔゕゖ",
    ),
    (
        5,
        "ァアィイゥウェエォオカガキギクグケゲコゴサザシジスズセゼソゾタダチヂッツヅテデトドナニヌネノハバパヒビピフブプヘベペホボポマミムメモャヤュユョヨラリルレロヮワヰヱヲンヴヵヶ",
    ),
    (
        6,
        "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ♤♠♢♦♡♥♧♣αβγδεζηθικλμνξοπρστυφχψως⓵⓶⓷⓸⓹⓺⓻⓼⓽⓾☖☗〠☎☀☁☂☃♨▱ㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹ\u{fffd}ㇺㇻㇼㇽㇾㇿ",
    ),
    (
        7,
        "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ⎾⎿⏀⏁⏂⏃⏄⏅⏆⏇⏈⏉⏊⏋⏌абвгдеёжзийклмнопрстуфхцчшщъыьэюяヷヸヹヺ⋚⋛⅓⅔⅕✓⌘␣⏎",
    ),
    (
        8,
        "─│┌┐┘└├┬┤┴┼━┃┏┓┛┗┣┳┫┻╋┠┯┨┷┿┝┰┥┸╂㉑㉒㉓㉔㉕㉖㉗㉘㉙㉚㉛㉜㉝㉞㉟㊱㊲㊳㊴㊵㊶㊷㊸㊹㊺㊻㊼㊽㊾㊿\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}◐◑◒◓‼⁇⁈⁉ǍǎǐḾḿǸǹǑǒǔǖǘǚǜ",
    ),
    (
        9,
        "€\u{a0}¡¤¦©ª«\u{ad}®\u{af}²³·\u{b8}¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõöøùúûüýþÿĀĪŪĒŌāīūēō",
    ),
    (
        10,
        "Ą\u{2d8}ŁĽŚŠŞŤŹŽŻą\u{2db}łľś\u{2c7}šşťź\u{2dd}žżŔĂĹĆČĘĚĎŃŇŐŘŮŰŢŕăĺćčęěďđńňőřůűţ\u{2d9}ĈĜĤĴŜŬĉĝĥĵŝŭɱʋɾʃʒɬɮɹʈɖɳɽʂʐɻɭɟɲʝʎɡŋɰʁħʕ",
    ),
    (
        11,
        "ʔɦʘǂɓɗʄɠƓœŒɨʉɘɵəɜɞɐɯʊɤʌɔɑɒʍɥʢʡɕʑɺɧɚ\u{fffd}ǽὰά\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}ὲέ\u{361}\u{2c8}\u{2cc}\u{2d0}\u{2d1}\u{306}‿\u{30b}\u{301}\u{304}\u{300}\u{30f}\u{30c}\u{302}\u{2e5}\u{2e6}\u{2e7}\u{2e8}\u{2e9}\u{fffd}\u{fffd}\u{325}\u{32c}\u{339}\u{31c}\u{31f}\u{320}\u{308}\u{33d}\u{329}\u{32f}\u{2de}\u{324}\u{330}\u{33c}\u{334}\u{31d}\u{31e}\u{318}\u{319}\u{32a}\u{33a}\u{33b}\u{303}\u{31a}",
    ),
    (
        12,
        "❶❷❸❹❺❻❼❽❾❿⓫⓬⓭⓮⓯⓰⓱⓲⓳⓴ⅰⅱⅲⅳⅴⅵⅶⅷⅸⅹⅺⅻⓐⓑⓒⓓⓔⓕⓖⓗⓘⓙⓚⓛⓜⓝⓞⓟⓠⓡⓢⓣⓤⓥⓦⓧⓨⓩ㋐㋑㋒㋓㋔㋕㋖㋗㋘㋙㋚㋛㋜㋝㋞㋟㋠㋡㋢㋣㋺㋩㋥㋭㋬\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}⁑⁂",
    ),
    (
        13,
        "①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯⑰⑱⑲⑳ⅠⅡⅢⅣⅤⅥⅦⅧⅨⅩⅪ㍉㌔㌢㍍㌘㌧㌃㌶㍑㍗㌍㌦㌣㌫㍊㌻㎜㎝㎞㎎㎏㏄㎡Ⅻ\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}㍻〝〟№㏍℡㊤㊥㊦㊧㊨㈱㈲㈹㍾㍽㍼\u{fffd}\u{fffd}\u{fffd}∮\u{fffd}\u{fffd}\u{fffd}\u{fffd}∟⊿\u{fffd}\u{fffd}\u{fffd}❖☞",
    ),
    (
        14,
        "俱𠀋㐂丨丯丰亍仡份仿伃伋你佈佉佖佟佪佬佾侊侔侗侮俉俠倁倂倎倘倧倮偀倻偁傔僌僲僐僦僧儆儃儋儞儵兊免兕兗㒵冝凃凊凞凢凮刁㓛刓刕剉剗剡劓勈勉勌勐勖勛勤勰勻匀匇匜卑卡卣卽厓厝厲吒吧呍咜呫呴呿咈咖咡",
    ),
    (
        15,
        "咩哆哿唎唫唵啐啞喁喆喎喝喭嗎嘆嘈嘎嘻噉噶噦器噯噱噲嚙嚞嚩嚬嚳囉囊圊𡈽圡圯圳圴坰坷坼垜﨏𡌛垸埇埈埏埤埭埵埶埿堉塚塡塤塀塼墉增墨墩𡑮壒壎壔壚壠壩夌虁奝奭妋妒妤姃姒姝娓娣婧婭婷婾媄媞媧嫄𡢽嬙嬥剝",
    ),
    (
        47,
        "蓮連錬呂魯櫓炉賂路露労婁廊弄朗楼榔浪漏牢狼篭老聾蝋郎六麓禄肋録論倭和話歪賄脇惑枠鷲亙亘鰐詫藁蕨椀湾碗腕𠮟孁孖孽宓寘寬尒尞尣尫㞍屢層屮𡚴屺岏岟岣岪岺峋峐峒峴𡸴㟢崍崧﨑嵆嵇嵓嵊嵭嶁嶠嶤嶧嶸巋吞",
    ),
    (
        84,
        "堯槇遙瑤凜熙噓巢帔帘幘幞庾廊廋廹开异弇弝弣弴弶弽彀彅彔彘彤彧彽徉徜徧徯徵德忉忞忡忩怍怔怘怳怵恇悔悝悞惋惔惕惝惸愜愫愰愷慨憍憎憼憹懲戢戾扃扖扚扯抅拄拖拼挊挘挹捃捥捼揥揭揵搐搔搢摹摑摠摭擎撾撿",
    ),
    (
        85,
        "㐂𠅘份仿侚俉傜儞冼㔟匇卡卬詹𠮷呍咖咜咩唎啊噲囤圳圴塚墀姤娣婕寬﨑㟢庬弴彅德怗恵愰昤曈曙曺曻桒鿄椑椻橅檑櫛𣏌𣏾𣗄毱泠洮海涿淊淸渚潞濹灤𤋮𤋮煇燁爀玟玨珉珖琛琡琢琦琪琬琹瑋㻚畵疁睲䂓磈磠祇禮鿆䄃",
    ),
    (
        86,
        "鿅秚稞筿簱䉤綋羡脘脺舘芮葛蓜蓬蕙藎蝕蟬蠋裵角諶跎辻迶郝鄧鄭醲鈳銈錡鍈閒雞餃饀髙鯖鷗麴麵",
    ),
    (
        90,
        "⛌⛍❗⛏⛐⛑\u{fffd}⛒⛕⛓⛔\u{fffd}\u{fffd}\u{fffd}\u{fffd}🅿🆊\u{fffd}\u{fffd}⛖⛗⛘⛙⛚⛛⛜⛝⛞⛟⛠⛡⭕㉈㉉㉊㉋㉌㉍㉎㉏\u{fffd}\u{fffd}\u{fffd}\u{fffd}⒑⒒⒓🅊🅌🄿🅆🅋🈐🈑🈒🈓🅂🈔🈕🈖🅍🄱🄽⬛⬤🈗🈘🈙🈚🈛⚿🈜🈝🈞🈟🈠🈡🈢🈣🈤🈥🅎㊙🈀",
    ),
    (
        91,
        "⛣⭖⭗⭘⭙☓㊋〒⛨㉆㉅⛩࿖⛪⛫⛬♨⛭⛮⛯⚓✈⛰⛱⛲⛳⛴⛵🅗ⒹⓈ⛶🅟🆋🆍🆌🅹⛷⛸⛹⛺🅻☎⛻⛼⛽⛾🅼⛿",
    ),
    (
        92,
        "➡⬅⬆⬇⬯⬮年月日円㎡㎥㎝㎠㎤🄀⒈⒉⒊⒋⒌⒍⒎⒏⒐氏副元故前新🄁🄂🄃🄄🄅🄆🄇🄈🄉🄊㈳㈶㈲㈱㈹㉄▶◀〖〗⟐²³🄭\u{e2a5}\u{e2a6}\u{e2a7}\u{e2a8}\u{e2a9}\u{e2aa}\u{e2ab}\u{e2ac}\u{e2ad}\u{e2ae}\u{e2af}\u{e2b0}\u{e2b1}\u{e2b2}\u{e2b3}\u{e2b4}\u{e2b5}\u{e2b6}\u{e2b7}\u{e2b8}\u{e2b9}\u{e2ba}\u{e2bb}\u{e2bc}\u{e2bd}\u{e2be}\u{e2bf}\u{e2c0}\u{e2c1}\u{e2c2}🄬🄫㉇🆐🈦℻",
    ),
    (
        93,
        "㈪㈫㈬㈭㈮㈯㈰㈷㍾㍽㍼㍻№℡〶⚾🉀🉁🉂🉃🉄🉅🉆🉇🉈🄪🈧🈨🈩🈔🈪🈫🈬🈭🈮🈯🈰🈱ℓ㎏㎐㏊㎞㎢㍱\u{fffd}\u{fffd}½↉⅓⅔¼¾⅕⅖⅗⅘⅙⅚⅐⅛⅑⅒☀☁☂⛄☖☗⛉⛊♦♥♣♠⛋⨀‼⁉⛅☔⛆☃⛇⚡⛈\u{fffd}⚞⚟♬☎",
    ),
    (
        94,
        "ⅠⅡⅢⅣⅤⅥⅦⅧⅨⅩⅪⅫ⑰⑱⑲⑳⑴⑵⑶⑷⑸⑹⑺⑻⑼⑽⑾⑿㉑㉒㉓㉔🄐🄑🄒🄓🄔🄕🄖🄗🄘🄙🄚🄛🄜🄝🄞🄟🄠🄡🄢🄣🄤🄥🄦🄧🄨🄩㉕㉖㉗㉘㉙㉚①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯❶❷❸❹❺❻❼❽❾❿⓫⓬㉛",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: u8, body: &[u8]) -> Vec<u8> {
        let mut g = vec![0x80, 0xFF, 0xF0, id << 2, 0, 0];
        g.extend((body.len() as u16).to_be_bytes());
        g.extend(body);
        g.extend([0, 0]);
        g
    }

    /// Management data: one language, and how it is written.
    fn manage(lang: &[u8; 3], form: u8) -> Vec<u8> {
        group(0, &[&[0x3F, 1, 0x1A][..], lang, &[form, 0, 0, 0]].concat())
    }

    fn unit(kind: u8, d: &[u8]) -> Vec<u8> {
        let n = d.len() as u32;
        [&[0x1F, kind][..], &n.to_be_bytes()[1..], d].concat()
    }

    fn statement(units: &[Vec<u8>]) -> Vec<u8> {
        let u = units.concat();
        let n = u.len() as u32;
        group(1, &[&[0x3F][..], &n.to_be_bytes()[1..], &u].concat())
    }

    fn say(d: &[u8]) -> Vec<u8> {
        statement(&[unit(0x20, d)])
    }

    /// The two-byte codes of Japanese text.
    fn jis(s: &str) -> Vec<u8> {
        let (b, _, _) = encoding_rs::EUC_JP.encode(s);
        b.iter().map(|b| b & 0x7F).collect()
    }

    fn read(private: &[u8], packets: &[(i64, Vec<u8>)]) -> Vec<(i64, i64, String)> {
        let packets = packets.iter().map(|(t, d)| (*t, &d[..]));
        let t = track(private, packets);
        let c = t.cues.iter();
        c.map(|c| (c.start_us, c.end_us, c.text().unwrap().plain_text()))
            .collect()
    }

    const TV: [u8; 4] = [0x30, 0, 8, 0];

    #[test]
    fn statements_stand_until_cleared() {
        let a = [b"\x0C".to_vec(), jis("漢字"), b"\xCE\xC6\xB9\xC8".to_vec()].concat();
        // Hiragana on the right side, then katakana called there, a gaiji and Latin letters.
        let b = [
            &b"\x0C\x1B\x2A\x31\xC6\xB9\xC8"[..],
            &[0x7A, 0x50, 0x0E],
            b"Ab\x89Cd",
        ]
        .concat();
        let got = read(
            &TV,
            &[
                (0, manage(b"jpn", 0x80)),
                (1_000_000, say(&a)),
                (2_000_000, say(&b)),
                (3_000_000, say(b"\x0C")),
            ],
        );
        let want = [
            (1_000_000, 2_000_000, "漢字のてすと"),
            (2_000_000, 3_000_000, "テスト🅊ＡｂCd"),
        ];
        assert_eq!(got, want.map(|(a, b, s)| (a, b, s.to_owned())));
    }

    #[test]
    fn cells_places_and_readings() {
        // Line 6 from column 4 of an area at 170, 30; a reading at half size over it.
        let mut d = b"\x0C\x9B7 S\x9B170;30 _\x9B620;480 V\x90\x20\x44\x90\x51".to_vec();
        d.extend(b"\x88\x1C\x4B\x48");
        d.extend(jis("か"));
        d.extend(b"\x8A\x1C\x46\x44\x83");
        d.extend(jis("字"));
        let screens = decode(&TV, [(0, &say(&d)[..])]);
        let c = &screens[0].cells;
        assert_eq!((c[0].x, c[0].y, c[0].w, c[0].h), (330.0, 360.0, 20.0, 30.0));
        assert_eq!((c[1].x, c[1].y, c[1].w, c[1].h), (330.0, 390.0, 40.0, 60.0));
        assert!(c[0].ruby && !c[1].ruby);
        // White was set before the palette changed.
        assert_eq!(colour(c[0].look.fg), [255; 4]);
        assert_eq!(colour(c[1].look.fg), [0, 255, 0, 128]);
        assert_eq!(colour(c[1].look.bg), [0, 0, 0, 128]);
        assert_eq!(screens[0].words().plain_text(), "字");
        let events = script(&TV, [(0, &say(&d)[..])], "Font").events;
        // One drawing for the boxes, one event a character.
        assert_eq!(events.len(), 3);
        let first = "0,0,Default,,0,0,0,,{\\an7\\pos(0,0)\\1c&H000000&\\1a&H7F&\\p4}";
        assert!(events[0].2.starts_with(first), "{}", events[0].2);
        let last = "{\\pos(350,420)\\1c&H00FF00&\\1a&H7F&\\fs36}字";
        assert!(events[2].2.ends_with(last), "{}", events[2].2);
    }

    #[test]
    fn upright_lines() {
        let d = [&b"\x0C\x9B8 S\x1C\x41\x42"[..], &jis("縦")].concat();
        let s = decode(&TV, [(0, &say(&d)[..])]);
        let c = &s[0].cells[0];
        // The second line from the right, the third place down.
        assert_eq!((c.x, c.y, c.w, c.h), (840.0, 96.0, 60.0, 48.0));
        assert!(c.glyphs("Font")[0].contains("\\fn@Font\\frz-90"));
    }

    #[test]
    fn characters_sent_as_pictures() {
        // Two by two dots of four levels: 0 1 / 2 3.
        let picture = unit(0x30, &[1, 0x41, 0x21, 1, 0, 2, 2, 2, 0b0001_1011]);
        let d = statement(&[picture, unit(0x20, b"\x0C\x90\x51\x1B\x28\x20\x41\x21\x22")]);
        let s = decode(&TV, [(0, &d[..])]);
        assert_eq!(s[0].words().plain_text(), "〓〓");
        let g = s[0].cells[0].glyphs("Font");
        assert_eq!(g.len(), 3);
        assert!(
            g[2].ends_with("m 144 144 l 288 144 288 288 144 288 "),
            "{}",
            g[2]
        );
        assert!(g[0].contains("\\1a&HAA&") && g[2].contains("\\1a&H00&"));
    }

    #[test]
    fn waits_and_macros() {
        // One, then half a second later another beside it; gone a second after that.
        let d = [
            &b"\x0C"[..],
            &jis("甲"),
            b"\x9D\x20\x45",
            &jis("乙"),
            b"\x9D\x20\x4A",
        ]
        .concat();
        let got = read(&TV, &[(0, say(&d))]);
        let want = [(0, 500_000, "甲"), (500_000, 1_500_000, "甲乙")];
        assert_eq!(got, want.map(|(a, b, s)| (a, b, s.to_owned())));
        // A macro of its own that calls one of the built-in ones.
        let d = b"\x0C\x95\x40\x21\x1D\x6E\x22\x95\x4F\x1D\x21";
        assert_eq!(read(&TV, &[(0, say(d))])[0].2, "ア");
    }

    #[test]
    fn other_countries_and_telephones() {
        let latin = [
            (0, manage(b"por", 0x80)),
            (0, say(b"\x0COl\xE1, a\xE7\xE3o \x1D\x21")),
        ];
        assert_eq!(read(&TV, &latin)[0].2, "Olá, ação ♪");
        let utf8 = [
            (0, manage(b"eng", 0x84)),
            (0, say("\x0CKumustá ₱5".as_bytes())),
        ];
        assert_eq!(read(&TV, &utf8)[0].2, "Kumustá ₱5");
        // One segment: kanji on the right side, no places.
        let phone = [0x87, 0, 0x12, 0];
        let d = say(b"\x0C\xB4\xC1\xBB\xFA\x0E12");
        assert_eq!(read(&phone, &[(0, d.clone())])[0].2, "漢字１２");
        let s = script(&phone, [(0, &d[..])], "Font");
        assert!(s.events[0].2.contains("\\an2"), "{}", s.events[0].2);
    }

    #[test]
    fn colours_of_the_default_table() {
        // As receivers have them (checked against libaribcaption).
        for (i, c) in [
            (3, [255, 255, 0, 255]),
            (8, [0; 4]),
            (9, [170, 0, 0, 255]),
            (25, [85, 0, 0, 255]),
            (28, [85, 0, 255, 255]),
            (62, [255, 170, 255, 255]),
            (63, [255, 255, 85, 255]),
            (65, [0, 0, 0, 128]),
            (72, [255, 255, 255, 128]),
            (79, [170, 170, 170, 128]),
            (127, [255, 255, 85, 128]),
        ] {
            assert_eq!(colour(i), c, "{i}");
        }
    }

    #[test]
    fn broken_data_is_harmless() {
        let mut d = b"\x0C\x9B7 S\x9B0;0 W\x9B65535;65535 V\x98\x40\x90\x20\x47".to_vec();
        d.extend(jis("壊"));
        d.extend(b"\x9B1;1065 c\x95\x40\x21\x1D\x21\x95\x4F\x1D\x21\x8B\x45\x98\x7F");
        d.extend(jis("れ"));
        let whole = statement(&[
            unit(0x31, &[1, 0x21, 0x21, 1, 1, 0, 9, 1, 0xFF, 0x80]),
            unit(0x20, &d),
        ]);
        for i in 0..whole.len() {
            decode(&TV, [(0, &whole[..i])]);
            for v in [0, 0x1B, 0x40, 0x7F, 0x9B, 0xFF] {
                let mut w = whole.clone();
                w[i] = v;
                script(&TV, [(0, &w[..]), (1000, &whole[..])], "Font");
            }
        }
    }
}
