//! 中国象棋的棋谱：象棋演播室的 `.xqf`、象棋桥的 `.cbr` 和 `.cbl`，还有中文、WXF、ICCS 三种写法的 `.pgn`。
//!
//! 着法一律换成“炮二平五”这样的写法，变化夹在括号里。

use std::fmt::Write;

use super::Play;
use crate::office::xml::escape;

const START: &str = "rnbakabnr/9/1c5c1/p1p1p1p1p/9/9/P1P1P1P1P/1C5C1/9/RNBAKABNR";
/// 隔这么多步画一张。
const APART: usize = 16;
/// 一盘最多认多少步，算上变化。
const MOST: usize = 200_000;
/// 括号套这么多层以后就不写了。
const DEEPEST: usize = 40;

/// 一格：行从上（黑方底线）往下，列从左（红方的左边）往右。
type Cell = usize;

/// 空的是 0，红的大写，黑的小写。
#[derive(Clone, Copy)]
pub struct Board([u8; 90]);

fn cell(x: usize, up: usize) -> Option<Cell> {
    (x < 9 && up < 10).then(|| (9 - up) * 9 + x)
}

impl Board {
    fn fen(text: &str) -> Option<(Board, bool)> {
        let mut words = text.split_whitespace();
        let mut at = [0; 90];
        let mut rows = 0;
        for (r, row) in words.next()?.split('/').enumerate() {
            let mut c = 0;
            for b in row.bytes() {
                match b {
                    b'1'..=b'9' => c += usize::from(b - b'0'),
                    _ => {
                        let up = match b.to_ascii_uppercase() {
                            b'H' => b'N',
                            b'E' => b'B',
                            u @ (b'K' | b'A' | b'B' | b'N' | b'R' | b'C' | b'P') => u,
                            _ => return None,
                        };
                        let own = if b.is_ascii_uppercase() {
                            up
                        } else {
                            up.to_ascii_lowercase()
                        };
                        if r > 9 || c > 8 {
                            return None;
                        }
                        at[r * 9 + c] = own;
                        c += 1;
                    }
                }
            }
            rows += 1;
        }
        (rows == 10).then(|| (Board(at), words.next() != Some("b")))
    }

    fn start() -> Board {
        Board::fen(START).map_or(Board([0; 90]), |b| b.0)
    }

    /// 照棋子的走法能不能走到；不管将军。
    fn reaches(&self, from: Cell, to: Cell) -> bool {
        let p = self.0[from];
        if p == 0 || from == to {
            return false;
        }
        let red = p.is_ascii_uppercase();
        let (r, c) = ((from / 9) as i32, (from % 9) as i32);
        let (tr, tc) = ((to / 9) as i32, (to % 9) as i32);
        let (dr, dc) = (tr - r, tc - c);
        let has = |r: i32, c: i32| self.0[(r * 9 + c) as usize] != 0;
        let home = |r: i32| if red { r >= 5 } else { r <= 4 };
        let palace = (3..=5).contains(&tc) && if red { tr >= 7 } else { tr <= 2 };
        let between = || {
            let far = dr.abs().max(dc.abs());
            (1..far)
                .filter(|i| has(r + dr.signum() * i, c + dc.signum() * i))
                .count()
        };
        let line = dr == 0 || dc == 0;
        match p.to_ascii_uppercase() {
            b'K' => palace && dr.abs() + dc.abs() == 1,
            b'A' => palace && dr.abs() == 1 && dc.abs() == 1,
            b'B' => dr.abs() == 2 && dc.abs() == 2 && home(tr) && !has(r + dr / 2, c + dc / 2),
            b'N' => match (dr.abs(), dc.abs()) {
                (2, 1) => !has(r + dr / 2, c),
                (1, 2) => !has(r, c + dc / 2),
                _ => false,
            },
            b'R' => line && between() == 0,
            b'C' => line && between() == usize::from(self.0[to] != 0),
            b'P' => {
                let on = if red { -1 } else { 1 };
                (dr == on && dc == 0) || (dr == 0 && dc.abs() == 1 && !home(r))
            }
            _ => false,
        }
    }

    /// 同一列上还有几个一样的，它排在第几个（从前往后）。
    fn rank(&self, at: Cell) -> (usize, usize) {
        let p = self.0[at];
        let mut all: Vec<Cell> = (0..10)
            .map(|r| r * 9 + at % 9)
            .filter(|i| self.0[*i] == p)
            .collect();
        if p.is_ascii_lowercase() {
            all.reverse();
        }
        let own = all.iter().position(|i| *i == at).unwrap_or(0);
        (own, all.len())
    }

    /// 一步棋：谁、从哪一列、往哪个方向、几。
    fn step(&self, from: Cell, to: Cell) -> Option<Step> {
        let p = self.0[from];
        if p == 0 {
            return None;
        }
        let red = p.is_ascii_uppercase();
        let column = |i: Cell| if red { 9 - i % 9 } else { i % 9 + 1 };
        let (a, b) = (from / 9, to / 9);
        let way = match a.cmp(&b) {
            std::cmp::Ordering::Equal => '=',
            o => {
                if (o == std::cmp::Ordering::Greater) == red {
                    '+'
                } else {
                    '-'
                }
            }
        };
        let kind = p.to_ascii_uppercase();
        let far = if way == '=' || matches!(kind, b'N' | b'A' | b'B') {
            column(to)
        } else {
            a.abs_diff(b)
        };
        // 士和象在同一列上时，进退就分得清，不写前后。
        let (place, of) = if matches!(kind, b'A' | b'B' | b'K') {
            (0, 1)
        } else {
            self.rank(from)
        };
        // 兵在两列上都有重叠的。
        let twice = kind == b'P' && of > 1 && {
            (0..9).filter(|c| *c != from % 9).any(|c| {
                let same = (0..10).filter(|r| self.0[r * 9 + c] == p);
                same.count() > 1
            })
        };
        Some(Step {
            kind,
            red,
            column: column(from),
            place,
            of,
            twice,
            way,
            far,
        })
    }

    fn go(&mut self, from: Cell, to: Cell) {
        self.0[to] = self.0[from];
        self.0[from] = 0;
    }

    fn draw(&self, last: Option<(Cell, Cell)>) -> String {
        const S: usize = 30;
        let mut out = format!(
            "<svg class=\"board\" viewBox=\"-22 -26 {} {}\">\
             <rect x=\"-17\" y=\"-17\" width=\"{}\" height=\"{}\" fill=\"#f3dba7\"/>\
             <path stroke=\"#6b5133\" stroke-width=\".9\" fill=\"none\" d=\"",
            S * 8 + 44,
            S * 9 + 52,
            S * 8 + 34,
            S * 9 + 34
        );
        for r in 0..10 {
            let _ = write!(out, "M0 {}h{}", r * S, S * 8);
        }
        for c in 0..9 {
            if c == 0 || c == 8 {
                let _ = write!(out, "M{} 0v{}", c * S, S * 9);
            } else {
                let _ = write!(out, "M{0} 0v{1}M{0} {2}v{1}", c * S, S * 4, S * 5);
            }
        }
        for top in [0, 7 * S] {
            let _ = write!(
                out,
                "M{0} {top}l{1} {1}M{2} {top}l-{1} {1}",
                3 * S,
                2 * S,
                5 * S
            );
        }
        out.push_str("\"/>");
        // 楚河、汉界。
        for (x, t) in [(2, "\u{695A}\u{6CB3}"), (6, "\u{6C49}\u{754C}")] {
            let _ = write!(
                out,
                "<text class=\"river\" x=\"{}\" y=\"{}\">{t}</text>",
                x * S,
                S * 9 / 2 + 6
            );
        }
        for c in 0..9 {
            let _ = write!(
                out,
                "<text class=\"side\" x=\"{0}\" y=\"-19\">{1}</text>\
                 <text class=\"side\" x=\"{0}\" y=\"{2}\">{3}</text>",
                c * S,
                c + 1,
                S * 9 + 25,
                DIGITS[8 - c]
            );
        }
        for (i, p) in self.0.iter().enumerate().filter(|p| *p.1 != 0) {
            let (x, y) = (i % 9 * S, i / 9 * S);
            let red = p.is_ascii_uppercase();
            let ink = if red { "#b3261e" } else { "#222" };
            let new = last.is_some_and(|l| l.1 == i);
            let _ = write!(
                out,
                "<circle cx=\"{x}\" cy=\"{y}\" r=\"13\" fill=\"{}\" stroke=\"{ink}\" stroke-width=\"{}\"/>\
                 <text class=\"disc\" x=\"{x}\" y=\"{}\" fill=\"{ink}\">{}</text>",
                if new { "#ffd88a" } else { "#fdf3dc" },
                if new { 2 } else { 1 },
                y + 6,
                face(p.to_ascii_uppercase(), red)
            );
        }
        if let Some((from, _)) = last.filter(|l| self.0[l.0] == 0) {
            let _ = write!(
                out,
                "<circle cx=\"{}\" cy=\"{}\" r=\"4\" fill=\"#d9822b\"/>",
                from % 9 * S,
                from / 9 * S
            );
        }
        out.push_str("</svg>");
        out
    }
}

const DIGITS: [&str; 9] = [
    "\u{4E00}", "\u{4E8C}", "\u{4E09}", "\u{56DB}", "\u{4E94}", "\u{516D}", "\u{4E03}", "\u{516B}",
    "\u{4E5D}",
];

fn face(kind: u8, red: bool) -> char {
    match (kind, red) {
        (b'K', true) => '\u{5E05}',
        (b'K', false) => '\u{5C06}',
        (b'A', true) => '\u{4ED5}',
        (b'A', false) => '\u{58EB}',
        (b'B', true) => '\u{76F8}',
        (b'B', false) => '\u{8C61}',
        (b'N', _) => '\u{9A6C}',
        (b'R', _) => '\u{8F66}',
        (b'C', _) => '\u{70AE}',
        (_, true) => '\u{5175}',
        (_, false) => '\u{5352}',
    }
}

struct Step {
    kind: u8,
    red: bool,
    column: usize,
    place: usize,
    of: usize,
    twice: bool,
    way: char,
    far: usize,
}

impl Step {
    fn digit(&self, n: usize) -> String {
        match DIGITS.get(n.wrapping_sub(1)) {
            Some(d) if self.red => (*d).to_owned(),
            _ => n.to_string(),
        }
    }

    /// 前、中、后；四五个兵的是前、二、三、四、后。
    fn order(&self) -> &'static str {
        match self.place {
            0 => "\u{524D}",
            p if p + 1 == self.of => "\u{540E}",
            1 if self.of == 3 => "\u{4E2D}",
            p => DIGITS[p.min(8)],
        }
    }

    fn text(&self) -> String {
        let face = face(self.kind, self.red);
        let way = match self.way {
            '+' => '\u{8FDB}',
            '-' => '\u{9000}',
            _ => '\u{5E73}',
        };
        let far = self.digit(self.far);
        if self.of > 1 {
            let column = if self.twice {
                self.digit(self.column)
            } else {
                String::new()
            };
            format!("{}{face}{column}{way}{far}", self.order())
        } else {
            format!("{face}{}{way}{far}", self.digit(self.column))
        }
    }

    /// 和写着的这一步是不是同一步；`w` 已经用 [`plain`] 统一过。
    fn is(&self, w: &[char]) -> bool {
        let kind = char::from(self.kind);
        let far = char::from_digit(self.far as u32, 10).unwrap_or('?');
        let column = char::from_digit(self.column as u32, 10).unwrap_or('?');
        let place = |c: char| match c {
            '<' => self.of > 1 && self.place == 0,
            '|' => self.of == 3 && self.place == 1,
            '>' => self.of > 1 && self.place + 1 == self.of,
            c => c.to_digit(10) == Some(self.place as u32 + 1),
        };
        match *w {
            // 炮二平五；同一列有两个的也有人不写前后。
            [k, c, y, n] if k == kind && c == column => y == self.way && n == far,
            [p, k, y, n] if k == kind => place(p) && y == self.way && n == far,
            [k, p, y, n] if k == kind && !p.is_ascii_digit() => {
                place(p) && y == self.way && n == far
            }
            [p, k, c, y, n] if k == kind => place(p) && c == column && y == self.way && n == far,
            _ => false,
        }
    }
}

/// 各种写法统一成 `C2=5`：前是 `<`，中是 `|`，后是 `>`。
fn plain(w: &str) -> Option<Vec<char>> {
    let mut all: Vec<char> = Vec::new();
    for c in w.chars() {
        all.push(match c {
            '\u{5E05}' | '\u{5E25}' | '\u{5C06}' | '\u{5C07}' => 'K',
            '\u{4ED5}' | '\u{58EB}' => 'A',
            '\u{76F8}' | '\u{8C61}' => 'B',
            '\u{9A6C}' | '\u{99AC}' | '\u{508C}' => 'N',
            '\u{8F66}' | '\u{8ECA}' | '\u{4FE5}' => 'R',
            '\u{70AE}' | '\u{7832}' | '\u{5305}' => 'C',
            '\u{5175}' | '\u{5352}' => 'P',
            '\u{8FDB}' | '\u{9032}' => '+',
            '\u{9000}' => '-',
            '\u{5E73}' => '=',
            '\u{524D}' => '<',
            '\u{4E2D}' => '|',
            '\u{540E}' | '\u{5F8C}' => '>',
            '\u{FF11}'..='\u{FF19}' => char::from_digit(c as u32 - 0xFF10, 10)?,
            '1'..='9' | '+' | '-' | '=' | '.' => c,
            'a'..='z' | 'A'..='Z' => match c.to_ascii_uppercase() {
                'H' => 'N',
                'E' => 'B',
                u @ ('K' | 'A' | 'B' | 'N' | 'R' | 'C' | 'P') => u,
                _ => return None,
            },
            _ => {
                let i = DIGITS.iter().position(|d| d.starts_with(c))?;
                char::from_digit(i as u32 + 1, 10)?
            }
        });
    }
    // WXF：方向在第三个，点是平；分前后的正负号在前两个里。
    let n = all.len();
    if n < 4 {
        return None;
    }
    if all[n - 2] == '.' {
        all[n - 2] = '=';
    }
    for c in &mut all[..n - 2] {
        *c = match *c {
            '+' => '<',
            '-' => '>',
            '.' | '=' => '|',
            c => c,
        };
    }
    Some(all)
}

/// ICCS 的 `h2e2`、`H2-E2`：从哪儿到哪儿。
fn squares(w: &str) -> Option<(Cell, Cell)> {
    let b: Vec<u8> = w.bytes().filter(|b| *b != b'-').collect();
    let [a, b, c, d] = b[..] else { return None };
    let one = |x: u8, y: u8| {
        let x = x.to_ascii_lowercase();
        let inside = (b'a'..=b'i').contains(&x) && y.is_ascii_digit();
        inside.then(|| cell(usize::from(x - b'a'), usize::from(y - b'0')))?
    };
    Some((one(a, b)?, one(c, d)?))
}

/// 一步棋和它后面的几种走法，头一种是主线。
struct Node {
    /// 走完以后的样子。
    board: Board,
    /// 接下来该红方走。
    red: bool,
    last: Option<(Cell, Cell)>,
    name: String,
    note: String,
    kids: Vec<usize>,
}

/// 一盘：第一个节点是开局的样子。
struct Tree {
    nodes: Vec<Node>,
    bad: bool,
}

impl Tree {
    fn new(board: Board, red: bool) -> Tree {
        Tree {
            nodes: vec![Node {
                board,
                red,
                last: None,
                name: String::new(),
                note: String::new(),
                kids: Vec::new(),
            }],
            bad: false,
        }
    }

    fn put(&mut self, up: usize, from: Cell, to: Cell) -> usize {
        let old = &self.nodes[up];
        let mut board = old.board;
        let name = board.step(from, to).map(|s| s.text());
        let red = match board.0[from] {
            0 => old.red,
            p => p.is_ascii_uppercase(),
        };
        self.bad |= name.is_none();
        board.go(from, to);
        let square = |i: Cell| format!("{}{}", char::from(b'a' + (i % 9) as u8), 9 - i / 9);
        let name = name.unwrap_or_else(|| square(from) + &square(to));
        self.add(up, board, !red, Some((from, to)), name)
    }

    fn add(
        &mut self,
        up: usize,
        board: Board,
        red: bool,
        last: Option<(Cell, Cell)>,
        name: String,
    ) -> usize {
        let i = self.nodes.len();
        self.nodes.push(Node {
            board,
            red,
            last,
            name,
            note: String::new(),
            kids: Vec::new(),
        });
        self.nodes[up].kids.push(i);
        i
    }

    /// 照文字写的走一步。
    fn word(&mut self, up: usize, w: &str) -> usize {
        let old = &self.nodes[up];
        let (board, red) = (old.board, old.red);
        let own = |i: &Cell| board.0[*i] != 0 && board.0[*i].is_ascii_uppercase() == red;
        let found = squares(w).or_else(|| {
            let want = plain(w)?;
            (0..90).filter(own).find_map(|from| {
                let mut to = (0..90).filter(|to| !own(to) && board.reaches(from, *to));
                to.find(|to| board.step(from, *to).is_some_and(|s| s.is(&want)))
                    .map(|to| (from, to))
            })
        });
        match found {
            Some((from, to)) => self.put(up, from, to),
            None => {
                self.bad = true;
                self.add(up, board, !red, None, w.to_owned())
            }
        }
    }
}

struct Writer<'a> {
    tree: &'a Tree,
    out: String,
    open: bool,
    since: usize,
    left: usize,
    broken: bool,
}

impl Writer<'_> {
    fn write(&mut self) -> &mut String {
        if !self.open {
            self.out.push_str("<p>");
            self.open = true;
        }
        &mut self.out
    }

    fn board(&mut self, i: usize, caption: &str) {
        if self.open {
            self.out.push_str("</p>");
            self.open = false;
        }
        let n = &self.tree.nodes[i];
        let _ = write!(
            self.out,
            "<figure>{}<figcaption>{}</figcaption></figure>",
            n.board.draw(n.last),
            escape(caption)
        );
        self.since = 0;
    }

    fn note(&mut self, i: usize) -> bool {
        let note = self.tree.nodes[i].note.trim();
        if note.is_empty() {
            return false;
        }
        let text = escape(note).replace("\r\n", "\n");
        let text = text.replace(['\r', '\n'], "<br>");
        let _ = write!(self.write(), "{text} ");
        true
    }

    /// 从 `up` 往下的一条线；`at` 是第几步，`skip` 是走它的第几种。
    fn line(&mut self, mut up: usize, mut at: usize, mut skip: usize, deep: usize) {
        let tree = self.tree;
        let mut number = true;
        while let Some(i) = tree.nodes[up].kids.get(skip).copied() {
            let n = &tree.nodes[i];
            let turn = match at % 2 {
                0 => format!("{}.", at / 2 + 1),
                _ if number => format!("{}\u{2026}", at / 2 + 1),
                _ => String::new(),
            };
            let (a, z) = if deep == 0 { ("<b>", "</b>") } else { ("", "") };
            let _ = write!(self.write(), "{a}{turn}{}{z} ", escape(&n.name));
            number = self.note(i);
            // 变化写在被它换掉的那一步后面。
            if skip == 0 {
                for other in 1..tree.nodes[up].kids.len() {
                    if deep >= DEEPEST {
                        self.left += 1;
                        continue;
                    }
                    self.write().push_str(if deep == 0 { "<i>(" } else { "(" });
                    self.line(up, at, other, deep + 1);
                    let out = self.write();
                    out.truncate(out.trim_end().len());
                    out.push_str(if deep == 0 { ")</i> " } else { ") " });
                    number = true;
                }
            }
            at += 1;
            if deep == 0 {
                self.since += 1;
                self.broken |= n.last.is_none();
                let last = n.kids.is_empty();
                if !self.broken && (self.since >= APART || last) {
                    self.board(i, &format!("{turn}{}", n.name));
                    number = true;
                }
            }
            (up, skip) = (i, 0);
        }
    }
}

/// 一盘棋的来历。
#[derive(Default)]
struct About {
    title: String,
    red: String,
    black: String,
    rows: Vec<(&'static str, String)>,
}

/// 一盘的样子。`empty`：没有着法的也算，只摆出开头的局面。
fn play(tree: &Tree, about: About, empty: bool) -> Option<Play> {
    let root = &tree.nodes[0];
    let mut w = Writer {
        tree,
        out: String::new(),
        open: false,
        since: 0,
        left: 0,
        broken: false,
    };
    let usual = root.board.0 == Board::start().0;
    if !usual {
        w.board(0, "");
    }
    w.note(0);
    // 红方先走的话，第一步是 0。
    w.line(0, usize::from(!root.red), 0, 0);
    if w.open {
        w.out.push_str("</p>");
    }
    if w.out.is_empty() {
        if !empty {
            return None;
        }
        w.board(0, "");
    }
    let or = |v: &str| if v.is_empty() { "?" } else { v }.to_owned();
    let pair = (!about.red.is_empty() || !about.black.is_empty())
        .then(|| format!("{} \u{2013} {}", or(&about.red), or(&about.black)));
    let mut rows = Vec::new();
    let title = if about.title.is_empty() {
        pair
    } else {
        rows.push((t!("红方"), about.red));
        rows.push((t!("黑方"), about.black));
        Some(about.title)
    };
    rows.extend(about.rows);
    rows.retain(|r| !r.1.is_empty());
    Some(Play {
        title,
        rows,
        body: w.out,
        unread: tree.bad,
        left: w.left,
    })
}

/// 1 红胜，2 黑胜，3 和。
fn result(n: u8) -> &'static str {
    match n {
        1 => t!("红方胜"),
        2 => t!("黑方胜"),
        3 => t!("和棋"),
        _ => "",
    }
}

// ———— 象棋演播室 ————

struct Keys {
    piece: u8,
    from: u8,
    to: u8,
    size: u32,
    stream: [u8; 32],
}

impl Keys {
    fn new(b: &[u8]) -> Keys {
        if b[2] <= 10 {
            return Keys {
                piece: 0,
                from: 0,
                to: 0,
                size: 0,
                stream: [0; 32],
            };
        }
        let mix =
            |a: u8, by: u8| (54 * u32::from(a) * u32::from(a) + 221) as u8 as u32 * u32::from(by);
        let piece = mix(b[13], b[13]) as u8;
        let from = mix(b[14], piece) as u8;
        let to = mix(b[15], from) as u8;
        let mask = b[3];
        let mut stream = *b"[(C) Copyright Mr. Dong Shiwei.]";
        for (i, s) in stream.iter_mut().enumerate() {
            *s &= (b[12 + i % 4] & mask) | b[8 + i % 4];
        }
        Keys {
            piece,
            from,
            to,
            size: (u32::from(b[12]) * 256 + u32::from(b[13])) % 32000 + 767,
            stream,
        }
    }
}

const XQF_HEAD: usize = 1024;

pub fn xqf(b: &[u8]) -> Option<Vec<Play>> {
    if !b.starts_with(b"XQ") || b.len() < XQF_HEAD {
        return None;
    }
    let version = b[2];
    let keys = Keys::new(b);
    let mut board = Board([0; 90]);
    for i in 0..32 {
        // 新的把次序也转过几位。
        let slot = if version >= 12 {
            (usize::from(keys.piece) + i + 1) % 32
        } else {
            i
        };
        let v = usize::from(b[16 + i].wrapping_sub(keys.piece));
        let kind = b"RNBAKABNRCCPPPPP"[slot % 16];
        if let Some(at) = cell(v / 10, v % 10).filter(|_| v < 90) {
            board.0[at] = if slot < 16 {
                kind
            } else {
                kind.to_ascii_lowercase()
            };
        }
    }
    let text = |at: usize, most: usize| {
        let n = usize::from(b[at]).min(most);
        let own = &b[at + 1..at + 1 + n];
        let own = own.split(|c| *c == 0).next().unwrap_or_default();
        encoding_rs::GB18030.decode(own).0.trim().to_owned()
    };
    let body: Vec<u8> = b[XQF_HEAD..]
        .iter()
        .enumerate()
        .map(|(i, c)| c.wrapping_sub(keys.stream[i % 32]))
        .collect();
    let mut tree = Tree::new(board, true);
    let mut at = 0;
    let mut begun = false;
    let mut up = 0;
    let mut later = Vec::new();
    // 第一个记录不是着法，只带着开头的说明。
    while let Some(r) = body.get(at..at + 4) {
        if tree.nodes.len() > MOST {
            break;
        }
        at += 4;
        let (next, other, noted) = if version <= 10 {
            (r[2] & 0xF0 != 0, r[2] & 0x0F != 0, true)
        } else {
            (r[2] & 0x80 != 0, r[2] & 0x40 != 0, r[2] & 0x20 != 0)
        };
        let mut note = String::new();
        if noted {
            let Some(n) = body.get(at..at + 4) else { break };
            let n = u32::from_le_bytes([n[0], n[1], n[2], n[3]]).wrapping_sub(keys.size);
            at += 4;
            let end = at.saturating_add(n as usize);
            let Some(own) = body.get(at..end) else {
                tree.bad = true;
                break;
            };
            note = encoding_rs::GB18030.decode(own).0.into_owned();
            at = end;
        }
        let here = if begun {
            let place = |v: u8, less: u8| {
                let v = usize::from(v.wrapping_sub(less));
                cell(v / 10, v % 10)
            };
            let from = place(r[0], keys.from.wrapping_add(24));
            let to = place(r[1], keys.to.wrapping_add(32));
            let (Some(from), Some(to)) = (from, to) else {
                tree.bad = true;
                break;
            };
            // 残局里可能是黑方先走。
            if up == 0 && tree.nodes.len() == 1 && tree.nodes[0].board.0[from] != 0 {
                tree.nodes[0].red = tree.nodes[0].board.0[from].is_ascii_uppercase();
            }
            tree.put(up, from, to)
        } else {
            0
        };
        tree.nodes[here].note = note;
        if begun && other {
            later.push(up);
        }
        begun = true;
        if next {
            up = here;
        } else if let Some(p) = later.pop() {
            up = p;
        } else {
            break;
        }
    }
    let rows = vec![
        (t!("比赛"), text(0xD0, 63)),
        (t!("地点"), text(0x120, 15)),
        (t!("日期"), text(0x110, 15)),
        (t!("时限"), text(0x150, 63)),
        (t!("结果"), result(b[0x33]).to_owned()),
        (t!("评注者"), text(0x1D0, 15)),
        (t!("作者"), text(0x1E0, 15)),
    ];
    let about = About {
        title: text(0x50, 63),
        red: text(0x130, 15),
        black: text(0x140, 15),
        rows,
    };
    Some(play(&tree, about, true).into_iter().collect())
}

// ———— 象棋桥 ————

const RECORD: &[u8] = b"CCBridge Record\0";
const LIBRARY: &[u8] = b"CCBridgeLibrary\0";
const BRIDGE_HEAD: usize = 2214;

pub fn is_bridge(b: &[u8]) -> bool {
    b.starts_with(RECORD) || b.starts_with(LIBRARY)
}

/// 一局，或者一整库。
pub fn bridge(b: &[u8]) -> Option<Vec<Play>> {
    if !is_bridge(b) {
        return None;
    }
    let starts: Vec<usize> = memchr::memmem::find_iter(b, RECORD).collect();
    let ends = starts.iter().skip(1).copied().chain([b.len()]);
    let all = starts.iter().zip(ends);
    Some(all.filter_map(|(a, z)| bridged(&b[*a..z])).collect())
}

fn wide(b: &[u8]) -> String {
    let all: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|c| *c != 0)
        .collect();
    String::from_utf16_lossy(&all).trim().to_owned()
}

fn bridged(b: &[u8]) -> Option<Play> {
    let head = b.get(..BRIDGE_HEAD)?;
    let mut board = Board([0; 90]);
    for (to, code) in board.0.iter_mut().zip(&head[2120..2210]) {
        let kind = match code & 0x0F {
            n @ 1..=7 => b"RNBAKCP"[usize::from(n) - 1],
            _ => continue,
        };
        *to = match code >> 4 {
            1 => kind,
            2 => kind.to_ascii_lowercase(),
            _ => 0,
        };
    }
    let mut tree = Tree::new(board, head[2116] != 2);
    let int = |at: usize| {
        let n = b.get(at..at + 4)?;
        Some(u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize)
    };
    let mut at = BRIDGE_HEAD + 4;
    let note = |at: &mut usize| {
        let n = int(*at)?;
        let own = b.get(*at + 4..(*at + 4).checked_add(n)?)?;
        *at += 4 + n;
        Some(wide(own))
    };
    if int(BRIDGE_HEAD)? != 0 {
        tree.nodes[0].note = note(&mut at)?;
    }
    let mut up = 0;
    let mut later = Vec::new();
    while let Some(r) = b.get(at..at + 4) {
        if r == [0; 4] || tree.nodes.len() > MOST {
            break;
        }
        at += 4;
        let (from, to) = (usize::from(r[2]), usize::from(r[3]));
        if from > 89 || to > 89 {
            tree.bad = true;
            break;
        }
        let here = tree.put(up, from, to);
        if r[0] & 4 != 0 {
            let Some(own) = note(&mut at) else {
                tree.bad = true;
                break;
            };
            tree.nodes[here].note = own;
        }
        if r[0] & 2 != 0 {
            later.push(up);
        }
        if r[0] & 1 == 0 {
            up = here;
        } else if let Some(p) = later.pop() {
            up = p;
        } else {
            break;
        }
    }
    let about = About {
        title: wide(&head[180..308]),
        red: wide(&head[1076..1140]),
        black: wide(&head[1300..1364]),
        rows: vec![
            (t!("比赛"), wide(&head[692..756])),
            (t!("结果"), result(head[2076]).to_owned()),
        ],
    };
    play(&tree, about, true)
}

// ———— PGN ————

/// 国际象棋也用 PGN：看写没写明，或者第一局是不是用中文记的。
pub fn is_pgn(text: &str) -> bool {
    let head: String = text.chars().take(4000).collect();
    let lower = head.to_ascii_lowercase();
    lower.contains("[game \"chinese chess\"]")
        || lower.contains("[variant \"xiangqi\"]")
        || lower.contains("rnbakabnr/9/")
        || ['\u{8FDB}', '\u{9032}', '\u{5E73}', '\u{9000}']
            .iter()
            .filter(|c| head.contains(**c))
            .count()
            > 1
            && head.contains('[')
}

pub fn pgn(text: &str) -> Vec<Play> {
    let mut all = Vec::new();
    let mut tags: Vec<(String, String)> = Vec::new();
    let mut moves = String::new();
    // 注释里的方括号不是标签。
    let mut inside = false;
    for line in text.lines().chain(["["]) {
        let tag = line.trim_start_matches('\u{FEFF}').trim();
        if !inside && tag.starts_with('[') {
            if !moves.trim().is_empty() || tag == "[" {
                all.extend(one(&tags, &moves));
                tags.clear();
                moves.clear();
            }
            let own = tag.trim_start_matches('[').trim_end_matches(']');
            if let Some((k, v)) = own.split_once(char::is_whitespace) {
                let v = v.trim().trim_matches('"').replace("\\\"", "\"");
                tags.push((k.to_ascii_lowercase(), v));
            }
            continue;
        }
        for c in line.chars() {
            match c {
                '{' => inside = true,
                '}' => inside = false,
                _ => {}
            }
        }
        moves.push_str(line);
        moves.push('\n');
    }
    all
}

fn one(tags: &[(String, String)], moves: &str) -> Option<Play> {
    let tag = |k: &str| {
        let v = tags.iter().find(|t| t.0 == k).map_or("", |t| t.1.trim());
        if v.trim_matches(['?', '.']).is_empty() {
            String::new()
        } else {
            v.to_owned()
        }
    };
    let (board, red) = Board::fen(&tag("fen")).unwrap_or((Board::start(), true));
    let mut tree = Tree::new(board, red);
    let mut up = 0;
    // 上一步是从哪儿走的：变化从那儿另走。
    let mut before = 0;
    let mut later: Vec<(usize, usize)> = Vec::new();
    let mut rest = moves;
    let mut end = String::new();
    while let Some(c) = rest.chars().next() {
        if tree.nodes.len() > MOST {
            break;
        }
        let after = &rest[c.len_utf8()..];
        match c {
            '{' => {
                let n = after.find('}').unwrap_or(after.len());
                let note = &mut tree.nodes[up].note;
                if !note.is_empty() {
                    note.push(' ');
                }
                note.push_str(after[..n].trim());
                rest = after.get(n + 1..).unwrap_or_default();
            }
            '(' | '\u{FF08}' => {
                later.push((up, before));
                up = before;
                rest = after;
            }
            ')' | '\u{FF09}' => {
                (up, before) = later.pop().unwrap_or((up, before));
                rest = after;
            }
            c if c.is_whitespace() => rest = after,
            _ => {
                let stop = |c: char| {
                    c.is_whitespace() || matches!(c, '{' | '(' | ')' | '\u{FF08}' | '\u{FF09}')
                };
                let n = rest.find(stop).unwrap_or(rest.len());
                let w = &rest[..n];
                rest = &rest[n..];
                if matches!(w, "1-0" | "0-1" | "1/2-1/2" | "*") {
                    w.clone_into(&mut end);
                    // 结果后面是网站自己加的话。
                    if later.is_empty() {
                        break;
                    }
                    continue;
                }
                // `12.炮二平五`、`12...`、`$3`、感叹号。
                let w = match w.find(|c: char| !c.is_ascii_digit()) {
                    None => continue,
                    Some(i) if i > 0 && w[i..].starts_with(['.', '\u{3001}']) => &w[i..],
                    _ => w,
                };
                let w = w.trim_start_matches(['.', '\u{2026}', '\u{3001}']);
                let w = w.trim_end_matches(['!', '?', '#', '\u{FF01}', '\u{FF1F}']);
                if w.starts_with('$') || !w.contains(char::is_alphanumeric) {
                    continue;
                }
                before = up;
                up = tree.word(up, w);
            }
        }
    }
    let won = match if end.is_empty() || end == "*" {
        tag("result")
    } else {
        end
    }
    .as_str()
    {
        "1-0" => result(1),
        "0-1" => result(2),
        "1/2-1/2" => result(3),
        _ => "",
    };
    let side = |name: &str, team: &str| {
        let (n, t) = (tag(name), tag(team));
        match (n.is_empty(), t.is_empty()) {
            (_, true) => n,
            (true, false) => t,
            _ => format!("{n} ({t})"),
        }
    };
    let opening = [tag("ecco"), tag("opening"), tag("variation")];
    let opening: Vec<String> = opening.into_iter().filter(|v| !v.is_empty()).collect();
    let about = About {
        title: tag("title"),
        red: side("red", "redteam"),
        black: side("black", "blackteam"),
        rows: vec![
            (t!("比赛"), tag("event")),
            (t!("地点"), tag("site")),
            (t!("日期"), tag("date")),
            (t!("开局"), opening.join(" ")),
            (t!("结果"), won.to_owned()),
            (t!("评注者"), tag("annotator")),
        ],
    };
    if tree.nodes.len() == 1 && about.red.is_empty() && tag("fen").is_empty() {
        return None;
    }
    play(&tree, about, false)
}
