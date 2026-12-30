//! 国际象棋的棋谱（PGN）：照记的着法把棋子一步步走过去，每隔一段画一张棋盘。

use std::fmt::Write;

use super::Play;
use crate::office::xml::escape;

/// 棋盘上的 64 格，从 a8 开始一排排往下；空的是 0，白的大写，黑的小写。
#[derive(Clone)]
pub struct Position {
    at: [u8; 64],
    white: bool,
    /// 吃过路兵的格子。
    passing: Option<usize>,
}

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

impl Position {
    fn fen(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let mut at = [0; 64];
        let mut n = 0usize;
        for c in words.next()?.bytes() {
            match c {
                b'/' => n = n.next_multiple_of(8),
                b'1'..=b'8' => n += usize::from(c - b'0'),
                b'P' | b'N' | b'B' | b'R' | b'Q' | b'K' | b'p' | b'n' | b'b' | b'r' | b'q'
                | b'k' => {
                    *at.get_mut(n)? = c;
                    n += 1;
                }
                _ => return None,
            }
        }
        let white = words.next() != Some("b");
        Some(Self {
            at,
            white,
            passing: words.nth(1).and_then(|w| square(w.as_bytes())),
        })
    }

    /// 从 `from` 照棋子的走法能不能走到 `to`；不管走了以后自己的王危不危险。
    fn reaches(&self, from: usize, to: usize) -> bool {
        let piece = self.at[from];
        let (r, c) = ((from / 8) as i32, (from % 8) as i32);
        let (dr, dc) = ((to / 8) as i32 - r, (to % 8) as i32 - c);
        let clear = || {
            let far = dr.abs().max(dc.abs());
            (1..far).all(|i| {
                let (r, c) = (r + dr.signum() * i, c + dc.signum() * i);
                self.at[(r * 8 + c) as usize] == 0
            })
        };
        let line = dr == 0 || dc == 0;
        let slant = dr.abs() == dc.abs();
        match piece.to_ascii_uppercase() {
            _ if from == to => false,
            b'N' => dr.abs() * dc.abs() == 2,
            b'K' => dr.abs().max(dc.abs()) == 1,
            b'B' => slant && clear(),
            b'R' => line && clear(),
            b'Q' => (line || slant) && clear(),
            b'P' => {
                let up = if piece == b'P' { -1 } else { 1 };
                let home = if piece == b'P' { 6 } else { 1 };
                let taken = self.at[to] != 0 || self.passing == Some(to);
                match (dc, dr * up) {
                    (0, 1) => self.at[to] == 0,
                    (0, 2) => r == home && self.at[to] == 0 && clear(),
                    (-1 | 1, 1) => taken,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn own(&self, i: usize) -> bool {
        self.at[i] != 0 && self.at[i].is_ascii_uppercase() == self.white
    }

    fn go(&mut self, from: usize, to: usize, becomes: Option<u8>) {
        let piece = self.at[from];
        let pawn = piece.eq_ignore_ascii_case(&b'P');
        if pawn && self.passing == Some(to) && self.at[to] == 0 && from % 8 != to % 8 {
            self.at[from / 8 * 8 + to % 8] = 0;
        }
        self.at[from] = 0;
        self.at[to] = match becomes {
            Some(b) if piece.is_ascii_uppercase() => b.to_ascii_uppercase(),
            Some(b) => b.to_ascii_lowercase(),
            None => piece,
        };
        self.passing = (pawn && from.abs_diff(to) == 16).then_some(usize::midpoint(from, to));
        self.white = !self.white;
    }

    /// 走完以后，刚走的那一方的王有没有露在外面。
    fn hanging(&self) -> bool {
        let king = if self.white { b'k' } else { b'K' };
        let Some(k) = self.at.iter().position(|p| *p == king) else {
            return false;
        };
        (0..64).any(|i| self.own(i) && self.reaches(i, k))
    }

    /// 王车易位。
    fn castle(&mut self, long: bool) -> Option<()> {
        let (king, rook) = if self.white {
            (b'K', b'R')
        } else {
            (b'k', b'r')
        };
        let k = self.at.iter().position(|p| *p == king)?;
        let row = k / 8 * 8;
        let side = if long { row..k } else { k + 1..row + 8 };
        let mut rooks = side.filter(|i| self.at[*i] == rook);
        let r = if long {
            rooks.next()?
        } else {
            rooks.next_back()?
        };
        self.at[k] = 0;
        self.at[r] = 0;
        self.at[row + if long { 2 } else { 6 }] = king;
        self.at[row + if long { 3 } else { 5 }] = rook;
        self.passing = None;
        self.white = !self.white;
        Some(())
    }

    /// 照记的一步走；走不通的返回 `None`。
    pub fn play(&mut self, san: &str) -> Option<()> {
        let s = san.trim_end_matches(['+', '#', '!', '?']);
        if matches!(s, "O-O" | "0-0") {
            return self.castle(false);
        }
        if matches!(s, "O-O-O" | "0-0-0") {
            return self.castle(true);
        }
        if matches!(s, "--" | "Z0" | "@@@@") {
            self.white = !self.white;
            self.passing = None;
            return Some(());
        }
        let mut b: Vec<u8> = s.bytes().filter(|c| !b"x:-=()".contains(c)).collect();
        let kind = match b.first()? {
            c @ (b'N' | b'B' | b'R' | b'Q' | b'K') => {
                let c = *c;
                b.remove(0);
                c
            }
            b'P' => {
                b.remove(0);
                b'P'
            }
            _ => b'P',
        };
        let becomes = b
            .last()
            .filter(|c| kind == b'P' && b"QRBNqrbn".contains(c))
            .copied();
        if becomes.is_some() && b.len() > 2 {
            b.pop();
        }
        let to = square(b.get(b.len().checked_sub(2)?..)?)?;
        b.truncate(b.len() - 2);
        let mut found = None;
        for from in (0..64).filter(|i| self.own(*i)) {
            let same = b.iter().all(|c| match c {
                b'a'..=b'h' => from % 8 == usize::from(c - b'a'),
                b'1'..=b'8' => from / 8 == usize::from(b'8' - c),
                _ => false,
            });
            let fits = self.at[from].eq_ignore_ascii_case(&kind)
                && same
                && !self.own(to)
                && self.reaches(from, to);
            if !fits {
                continue;
            }
            let mut next = self.clone();
            next.go(from, to, becomes);
            if !next.hanging() {
                found = Some(next);
                break;
            }
        }
        *self = found?;
        Some(())
    }

    /// 画出来，白方在下。
    pub fn draw(&self) -> String {
        const SIDE: usize = 30;
        let mut out = format!(
            "<svg class=\"board\" viewBox=\"-14 -1 {} {}\">",
            SIDE * 8 + 15,
            SIDE * 8 + 16
        );
        let _ = write!(
            out,
            "<rect width=\"{0}\" height=\"{0}\" fill=\"#f3e4c8\"/><path fill=\"#b98d62\" d=\"",
            SIDE * 8
        );
        for i in (0..64).filter(|i| (i / 8 + i % 8) % 2 == 1) {
            let _ = write!(
                out,
                "M{} {}h{SIDE}v{SIDE}h-{SIDE}z",
                i % 8 * SIDE,
                i / 8 * SIDE
            );
        }
        let _ = write!(
            out,
            "\"/><path d=\"M0 0h{0}v{0}H0z\" fill=\"none\" stroke=\"#5d4630\"/>",
            SIDE * 8
        );
        for i in 0..8u8 {
            let mid = usize::from(i) * SIDE + SIDE / 2;
            let _ = write!(
                out,
                "<text class=\"side\" x=\"-7\" y=\"{}\">{}</text>\
                 <text class=\"side\" x=\"{mid}\" y=\"{}\">{}</text>",
                mid + 3,
                8 - i,
                SIDE * 8 + 11,
                char::from(b'a' + i)
            );
        }
        for (i, p) in self.at.iter().enumerate().filter(|p| *p.1 != 0) {
            let n = b"KQRBNP"
                .iter()
                .position(|k| p.eq_ignore_ascii_case(k))
                .unwrap_or(5) as u32;
            let glyph = |from: u32| char::from_u32(from + n).unwrap_or(' ');
            let (x, y) = (i % 8 * SIDE + SIDE / 2, i / 8 * SIDE + SIDE - 5);
            // 白子：实心的字涂成白的，上面再描一遍空心的。
            if p.is_ascii_uppercase() {
                let _ = write!(
                    out,
                    "<text class=\"man\" x=\"{x}\" y=\"{y}\" fill=\"#fff\">{}\u{FE0E}</text>\
                     <text class=\"man\" x=\"{x}\" y=\"{y}\">{}\u{FE0E}</text>",
                    glyph(0x265A),
                    glyph(0x2654)
                );
            } else {
                let _ = write!(
                    out,
                    "<text class=\"man\" x=\"{x}\" y=\"{y}\">{}\u{FE0E}</text>",
                    glyph(0x265A)
                );
            }
        }
        out.push_str("</svg>");
        out
    }
}

fn square(w: &[u8]) -> Option<usize> {
    match w {
        [c @ b'a'..=b'h', r @ b'1'..=b'8'] => {
            Some(usize::from(b'8' - r) * 8 + usize::from(c - b'a'))
        }
        _ => None,
    }
}

/// 着法后面 `$1` 这样的评价。
fn mark(n: u32) -> &'static str {
    match n {
        1 => "!",
        2 => "?",
        3 => "\u{203C}",
        4 => "\u{2047}",
        5 => "\u{2049}",
        6 => "\u{2048}",
        10 => "=",
        13 => "\u{221E}",
        14 => "\u{2A72}",
        15 => "\u{2A71}",
        16 => "\u{B1}",
        17 => "\u{2213}",
        18 => "+\u{2212}",
        19 => "\u{2212}+",
        _ => "",
    }
}

/// 评注里给软件看的 `[%clk 0:03:00]` 不算。
fn remark(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("[%") {
        out.push_str(&rest[..i]);
        rest = rest[i..].find(']').map_or("", |e| &rest[i + e + 1..]);
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 一行一个局面（FEN、EPD），排在一起；`None`：有一行不是。
pub fn positions(text: &str) -> Option<Vec<Play>> {
    let mut body = String::new();
    let lines = text.lines().map(str::trim);
    for line in lines.filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let own = Position::fen(line).filter(|_| line.matches('/').count() >= 7)?;
        let _ = write!(
            body,
            "<figure>{}<figcaption>{}</figcaption></figure>",
            own.draw(),
            escape(line)
        );
    }
    let all = Play {
        title: Some("FEN".to_owned()),
        rows: Vec::new(),
        body,
        unread: false,
        left: 0,
    };
    (!all.body.is_empty()).then(|| vec![all])
}

/// 把一份棋谱拆成一盘盘；`None`：不是国际象棋的棋谱。
pub fn games(text: &str) -> Option<Vec<Play>> {
    let mut all = Vec::new();
    let b = text.as_bytes();
    let mut at = 0;
    let mut game: Option<Reader> = None;
    while at < b.len() {
        let line = b[..at].last().is_none_or(|c| *c == b'\n');
        match b[at] {
            b'[' if game.as_ref().is_none_or(|g| g.deep == 0) => {
                // 着法后面又是一个标签：下一盘。
                if game.as_ref().is_some_and(|g| g.begun) {
                    all.extend(game.take().map(Reader::done));
                }
                let end = memchr::memchr(b'\n', &b[at..]).map_or(b.len(), |i| at + i);
                let tag = text[at + 1..end].trim_end();
                at = end;
                let Some((name, value)) = tag.split_once(char::is_whitespace) else {
                    continue;
                };
                let value = value.trim().trim_end_matches(']').trim_end();
                let value = value.strip_prefix('"').unwrap_or(value);
                let value = value.strip_suffix('"').unwrap_or(value);
                let value = value.replace("\\\"", "\"").replace("\\\\", "\\");
                game.get_or_insert_with(Reader::new).tag(name, value);
            }
            b'%' if line => at = memchr::memchr(b'\n', &b[at..]).map_or(b.len(), |i| at + i),
            b'{' => {
                let end = memchr::memchr(b'}', &b[at..]).map_or(b.len(), |i| at + i);
                game.get_or_insert_with(Reader::new)
                    .comment(&text[at + 1..end]);
                at = end + 1;
            }
            b';' => {
                let end = memchr::memchr(b'\n', &b[at..]).map_or(b.len(), |i| at + i);
                game.get_or_insert_with(Reader::new)
                    .comment(&text[at + 1..end]);
                at = end;
            }
            c @ (b'(' | b')') => {
                let g = game.get_or_insert_with(Reader::new);
                g.branch(c == b'(');
                at += 1;
            }
            c if c.is_ascii_whitespace() || c == b'}' || c == b']' => at += 1,
            _ => {
                let end = b[at..]
                    .iter()
                    .position(|c| c.is_ascii_whitespace() || b"{}();[]".contains(c));
                let end = end.map_or(b.len(), |i| at + i.max(1));
                // 不把一个字从中间切开。
                let end = (end..=b.len()).find(|i| text.is_char_boundary(*i))?;
                let g = game.get_or_insert_with(Reader::new);
                if g.word(&text[at..end]) {
                    all.extend(game.take().map(Reader::done));
                }
                at = end;
            }
        }
        // 走不通的比走得通的多：不是棋谱。
        if all.is_empty() && game.as_ref().is_some_and(|g| g.bad > 20 && g.bad > g.plies) {
            return None;
        }
    }
    all.extend(game.map(Reader::done));
    let real = all.iter().any(|g| !g.body.is_empty() || g.title.is_some());
    real.then_some(all)
}

struct Reader {
    tags: Vec<(String, String)>,
    now: Position,
    /// 第几步；一方走一次算一步。
    ply: usize,
    out: String,
    /// 主线正在写的一段还没收尾。
    open: bool,
    /// 在第几层变化里，每一层走到第几步。
    deep: usize,
    plys: Vec<usize>,
    /// 下一着前面要写回合数。
    number: bool,
    begun: bool,
    plies: usize,
    bad: usize,
    /// 离上一张棋盘走了几步。
    since: usize,
    last: String,
}

/// 隔这么多步画一张。
const APART: usize = 16;

impl Reader {
    fn new() -> Self {
        Self {
            tags: Vec::new(),
            now: Position::fen(START).unwrap_or(Position {
                at: [0; 64],
                white: true,
                passing: None,
            }),
            ply: 0,
            out: String::new(),
            open: false,
            deep: 0,
            plys: Vec::new(),
            number: true,
            begun: false,
            plies: 0,
            bad: 0,
            since: 0,
            last: String::new(),
        }
    }

    fn tag(&mut self, name: &str, value: String) {
        if name.eq_ignore_ascii_case("FEN")
            && let Some(p) = Position::fen(&value)
        {
            let full = value.split_whitespace().nth(5);
            let full: usize = full.and_then(|w| w.parse().ok()).unwrap_or(1);
            self.ply = full.clamp(1, 9999) * 2 - if p.white { 2 } else { 1 };
            self.now = p;
            // 残局：先看开始时的样子。
            self.board();
        }
        self.tags.push((name.to_owned(), value));
    }

    fn board(&mut self) {
        self.shut();
        let _ = write!(
            self.out,
            "<figure>{}<figcaption>{}</figcaption></figure>",
            self.now.draw(),
            escape(&self.last)
        );
        self.since = 0;
        self.number = true;
    }

    fn shut(&mut self) {
        if self.open {
            self.out.push_str("</p>");
            self.open = false;
        }
    }

    fn write(&mut self) -> &mut String {
        if !self.open {
            self.out.push_str("<p>");
            self.open = true;
        }
        &mut self.out
    }

    fn comment(&mut self, text: &str) {
        let text = remark(text);
        if text.is_empty() {
            return;
        }
        self.begun = true;
        self.number = true;
        let _ = write!(self.write(), "{} ", escape(&text));
        if self.deep == 0 && self.since >= APART / 2 && text.chars().count() > 60 {
            self.board();
        }
    }

    fn branch(&mut self, into: bool) {
        self.begun = true;
        self.number = true;
        if into {
            // 变化是换掉上一步的。
            let ply = self.plys.last().copied().unwrap_or(self.ply);
            self.plys.push(ply.saturating_sub(1));
            self.deep += 1;
            let tag = if self.deep == 1 { "<i>(" } else { "(" };
            self.write().push_str(tag);
        } else if self.deep > 0 {
            self.plys.pop();
            self.deep -= 1;
            let tag = if self.deep == 0 { ")</i> " } else { ") " };
            let out = self.write();
            out.truncate(out.trim_end().len());
            out.push_str(tag);
        }
    }

    /// 一个词：回合数、着法、评价或者结果；一盘完了返回真。
    fn word(&mut self, w: &str) -> bool {
        self.begun = true;
        if matches!(w, "1-0" | "0-1" | "1/2-1/2" | "*") {
            if self.deep > 0 {
                return false;
            }
            if w != "*" {
                let w = w.replace("1/2", "\u{BD}");
                let _ = write!(self.write(), "<b>{w}</b>");
            }
            return true;
        }
        if let Some(n) = w.strip_prefix('$') {
            let m = mark(n.parse().unwrap_or(0));
            if !m.is_empty() {
                let out = self.write();
                out.truncate(out.trim_end().len());
                let _ = write!(out, "{m} ");
            }
            return false;
        }
        // `12.Nf3`、`12...`。
        let w = match w.find(|c: char| !c.is_ascii_digit()) {
            None => return false,
            Some(0) => w,
            Some(i) if w[i..].starts_with('.') => &w[i..],
            Some(_) => w,
        };
        let w = w.trim_start_matches(['.', '\u{2026}']);
        if w.is_empty() || w == "e.p." || w == "ep" {
            return false;
        }
        if matches!(w, "!" | "?" | "!!" | "??" | "!?" | "?!" | "+" | "#") {
            let out = self.write();
            out.truncate(out.trim_end().len());
            let _ = write!(out, "{w} ");
            return false;
        }
        let ply = self.plys.last().copied().unwrap_or(self.ply);
        let turn = match ply % 2 {
            0 => format!("{}.", ply / 2 + 1),
            _ if self.number => format!("{}\u{2026}", ply / 2 + 1),
            _ => String::new(),
        };
        self.number = false;
        let main = self.deep == 0;
        let (a, z) = if main { ("<b>", "</b>") } else { ("", "") };
        let _ = write!(self.write(), "{a}{turn}{}{z} ", escape(w));
        if let Some(p) = self.plys.last_mut() {
            *p += 1;
            return false;
        }
        self.ply += 1;
        self.last = if ply.is_multiple_of(2) {
            format!("{}.{w}", ply / 2 + 1)
        } else {
            format!("{}\u{2026}{w}", ply / 2 + 1)
        };
        // 有一步没读懂，后面的棋盘就都不对了。
        if self.bad == 0 && self.now.play(w).is_some() {
            self.plies += 1;
            self.since += 1;
            if self.since >= APART {
                self.board();
            }
        } else {
            self.bad += 1;
        }
        false
    }

    fn done(mut self) -> Play {
        while self.deep > 0 {
            self.branch(false);
        }
        self.shut();
        if self.since > 0 && self.bad == 0 {
            self.board();
        }
        let tag = |k: &str| {
            let v = self.tags.iter().find(|t| t.0.eq_ignore_ascii_case(k))?;
            let v = v.1.trim();
            (!v.is_empty() && !v.trim_matches(['?', '.']).is_empty()).then(|| v.to_owned())
        };
        let player = |side: &str| {
            let name = tag(side)?;
            Some(match tag(&format!("{side}Elo")) {
                Some(e) if e != "0" => format!("{name} ({e})"),
                _ => name,
            })
        };
        let (white, black) = (player("White"), player("Black"));
        let title = match (&white, &black) {
            (None, None) => tag("Event"),
            (w, b) => {
                let one = |v: &Option<String>| v.clone().unwrap_or_else(|| "?".to_owned());
                Some(format!("{} \u{2013} {}", one(w), one(b)))
            }
        };
        let opening = [tag("ECO"), tag("Opening"), tag("Variation")];
        let opening: Vec<String> = opening.into_iter().flatten().collect();
        Play {
            title,
            rows: [
                (t!("比赛"), tag("Event")),
                (t!("地点"), tag("Site")),
                (t!("日期"), tag("Date").or(tag("UTCDate"))),
                (t!("轮次"), tag("Round")),
                (
                    t!("结果"),
                    tag("Result")
                        .filter(|r| r != "*")
                        .map(|r| r.replace("1/2", "\u{BD}")),
                ),
                (t!("开局"), Some(opening.join(" "))),
                (t!("时限"), tag("TimeControl").filter(|t| t != "-")),
                (t!("评注者"), tag("Annotator")),
            ]
            .into_iter()
            .filter_map(|(k, v)| Some((k, v.filter(|v| !v.is_empty())?)))
            .collect(),
            body: self.out,
            unread: self.bad > 0,
            left: 0,
        }
    }
}
