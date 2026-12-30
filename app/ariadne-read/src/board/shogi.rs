//! 将棋的棋谱：各种软件通用的 KIF（`.kif`、`.kifu`）、书报上那样写的 KI2 和对局网站用的 CSA。

use std::fmt::Write;

use super::Play;
use crate::office::xml::escape;

/// 棋子的种类，照 CSA 的写法；后一半是升了级的。
const KINDS: [&str; 14] = [
    "FU", "KY", "KE", "GI", "KI", "KA", "HI", "OU", "TO", "NY", "NK", "NG", "UM", "RY",
];
/// 棋盘上写的字。
const FACES: [char; 14] = [
    '\u{6B69}', '\u{9999}', '\u{6842}', '\u{9280}', '\u{91D1}', '\u{89D2}', '\u{98DB}', '\u{7389}',
    '\u{3068}', '\u{674F}', '\u{572D}', '\u{5168}', '\u{99AC}', '\u{9F8D}',
];
/// 着法里的写法：可以有两个字，升了级的几种另有叫法。
const NAMES: [(&str, usize); 20] = [
    ("\u{6210}\u{9999}", 9),
    ("\u{6210}\u{6842}", 10),
    ("\u{6210}\u{9280}", 11),
    ("\u{6B69}", 0),
    ("\u{9999}", 1),
    ("\u{6842}", 2),
    ("\u{9280}", 3),
    ("\u{91D1}", 4),
    ("\u{89D2}", 5),
    ("\u{98DB}", 6),
    ("\u{7389}", 7),
    ("\u{738B}", 7),
    ("\u{3068}", 8),
    ("\u{674F}", 9),
    ("\u{572D}", 10),
    ("\u{5168}", 11),
    ("\u{99AC}", 12),
    ("\u{9F8D}", 13),
    ("\u{7ADC}", 13),
    ("\u{4ECA}", 10),
];
const DIGITS: &str = "\u{4E00}\u{4E8C}\u{4E09}\u{56DB}\u{4E94}\u{516D}\u{4E03}\u{516B}\u{4E5D}";

/// 没升级时是哪一种。
fn plain(kind: usize) -> usize {
    match kind {
        8..=11 => kind - 8,
        12 => 5,
        13 => 6,
        k => k,
    }
}

fn raised(kind: usize) -> usize {
    match kind {
        0..=3 => kind + 8,
        5 => 12,
        6 => 13,
        k => k,
    }
}

/// 一格里的棋子：种类，是不是后手的。
type Man = Option<(usize, bool)>;

#[derive(Clone)]
struct Board {
    /// `[行][列]`，列从右边的 1 数起。
    at: [[Man; 9]; 9],
    hands: [[u8; 7]; 2],
}

impl Board {
    fn empty() -> Self {
        Self {
            at: [[None; 9]; 9],
            hands: [[0; 7]; 2],
        }
    }

    fn start() -> Self {
        let mut b = Self::empty();
        for (c, k) in [1, 2, 3, 4, 7, 4, 3, 2, 1].into_iter().enumerate() {
            b.at[0][c] = Some((k, true));
            b.at[8][c] = Some((k, false));
            b.at[2][c] = Some((0, true));
            b.at[6][c] = Some((0, false));
        }
        // 角在 2 二，飞车在 8 二；对面正好倒过来。
        b.at[1][1] = Some((5, true));
        b.at[1][7] = Some((6, true));
        b.at[7][7] = Some((5, false));
        b.at[7][1] = Some((6, false));
        b
    }

    /// 让子棋：上手少几个。
    fn less(&mut self, name: &str) {
        let all: &[(usize, usize)] = match name {
            "\u{9999}\u{843D}\u{3061}" => &[(0, 0)],
            "\u{53F3}\u{9999}\u{843D}\u{3061}" => &[(0, 8)],
            "\u{89D2}\u{843D}\u{3061}" => &[(1, 1)],
            "\u{98DB}\u{8ECA}\u{843D}\u{3061}" => &[(1, 7)],
            "\u{98DB}\u{9999}\u{843D}\u{3061}" => &[(1, 7), (0, 0)],
            "\u{4E8C}\u{679A}\u{843D}\u{3061}" => &[(1, 7), (1, 1)],
            "\u{56DB}\u{679A}\u{843D}\u{3061}" => &[(1, 7), (1, 1), (0, 0), (0, 8)],
            "\u{516D}\u{679A}\u{843D}\u{3061}" => &[(1, 7), (1, 1), (0, 0), (0, 8), (0, 1), (0, 7)],
            "\u{516B}\u{679A}\u{843D}\u{3061}" => &[
                (1, 7),
                (1, 1),
                (0, 0),
                (0, 8),
                (0, 1),
                (0, 7),
                (0, 2),
                (0, 6),
            ],
            "\u{5341}\u{679A}\u{843D}\u{3061}" => &[
                (1, 7),
                (1, 1),
                (0, 0),
                (0, 8),
                (0, 1),
                (0, 7),
                (0, 2),
                (0, 6),
                (0, 3),
                (0, 5),
            ],
            _ => &[],
        };
        for (r, c) in all {
            self.at[*r][*c] = None;
        }
    }

    /// 走一步；`from` 是 `None` 的是打入。`becomes` 是走完以后的种类。
    fn go(
        &mut self,
        from: Option<(usize, usize)>,
        to: (usize, usize),
        becomes: Option<usize>,
        late: bool,
    ) -> Option<()> {
        let kind = match from {
            Some((r, c)) => self.at[r][c].take()?.0,
            None => {
                let k = becomes?;
                let n = self.hands[usize::from(late)].get_mut(k)?;
                *n = n.checked_sub(1)?;
                k
            }
        };
        if let Some((taken, _)) = self.at[to.0][to.1] {
            let k = plain(taken);
            if k < 7 {
                self.hands[usize::from(late)][k] += 1;
            }
        }
        self.at[to.0][to.1] = Some((becomes.unwrap_or(kind), late));
        Some(())
    }

    /// `from` 上的棋子照走法能不能走到 `to`。
    fn reaches(&self, from: (usize, usize), to: (usize, usize)) -> bool {
        let Some((kind, late)) = self.at[from.0][from.1] else {
            return false;
        };
        let (r, c) = (from.0 as i32, from.1 as i32);
        // 往前是负的。
        let ahead = if late { -1 } else { 1 };
        let (dr, dc) = ((to.0 as i32 - r) * ahead, to.1 as i32 - c);
        let far = dr.abs().max(dc.abs());
        if far == 0 {
            return false;
        }
        let (sr, sc) = ((to.0 as i32 - r).signum(), dc.signum());
        let clear =
            || (1..far).all(|i| self.at[(r + sr * i) as usize][(c + sc * i) as usize].is_none());
        let line = dr == 0 || dc == 0;
        let slant = dr.abs() == dc.abs();
        match kind {
            0 => (dr, dc) == (-1, 0),
            1 => dc == 0 && dr < 0 && clear(),
            2 => dr == -2 && dc.abs() == 1,
            3 => far == 1 && (dr == -1 || slant),
            5 => slant && clear(),
            6 => line && clear(),
            7 => far == 1,
            12 => far == 1 || slant && clear(),
            13 => far == 1 || line && clear(),
            // 金，和当金用的。
            _ => far == 1 && !(dr == 1 && dc != 0),
        }
    }

    /// 不写从哪儿来的，照走法找：能走到的有好几个时，看后面写的左右和进退。
    /// 里面是 `None` 的是打入；外面是 `None` 的分不清。
    fn whence(
        &self,
        kind: usize,
        to: (usize, usize),
        late: bool,
        how: &str,
    ) -> Option<Option<(usize, usize)>> {
        if how.contains('\u{6253}') {
            return Some(None);
        }
        let ahead = if late { -1 } else { 1 };
        let mut all: Vec<(usize, usize)> = (0..81)
            .map(|i| (i / 9, i % 9))
            .filter(|p| self.at[p.0][p.1] == Some((kind, late)) && self.reaches(*p, to))
            .collect();
        if all.is_empty() {
            return Some(None);
        }
        // 这一步往前走了几行；从走的人那边看，来的地方在右边几列。
        let up = |p: &(usize, usize)| (p.0 as i32 - to.0 as i32) * ahead;
        let right = |p: &(usize, usize)| (to.1 as i32 - p.1 as i32) * ahead;
        for c in how.chars() {
            match c {
                // 上、行、入；寄；引；直。
                '\u{4E0A}' | '\u{884C}' | '\u{5165}' => all.retain(|p| up(p) > 0),
                '\u{5BC4}' => all.retain(|p| up(p) == 0),
                '\u{5F15}' => all.retain(|p| up(p) < 0),
                '\u{76F4}' => all.retain(|p| up(p) > 0 && right(p) == 0),
                _ => {}
            }
        }
        for (c, side) in [('\u{53F3}', 1), ('\u{5DE6}', -1)] {
            if how.contains(c) {
                let most = all.iter().map(|p| right(p) * side).max()?;
                all.retain(|p| right(p) * side == most);
            }
        }
        match all[..] {
            [one] => Some(Some(one)),
            _ => None,
        }
    }

    fn draw(&self, last: Option<(usize, usize)>) -> String {
        const S: usize = 27;
        let mut out = format!(
            "<svg class=\"board\" viewBox=\"-26 -12 {} {}\">\
             <rect width=\"{2}\" height=\"{2}\" fill=\"#f6e3b4\"/>",
            S * 9 + 66,
            S * 9 + 14,
            S * 9
        );
        if let Some((r, c)) = last {
            let _ = write!(
                out,
                "<rect x=\"{}\" y=\"{}\" width=\"{S}\" height=\"{S}\" fill=\"#efb56a\"/>",
                (8 - c) * S,
                r * S
            );
        }
        out.push_str("<path stroke=\"#5d4630\" stroke-width=\".8\" fill=\"none\" d=\"");
        for i in 0..=9 {
            let _ = write!(out, "M0 {0}h{1}M{0} 0v{1}", i * S, S * 9);
        }
        out.push_str("\"/>");
        for (i, d) in DIGITS.chars().enumerate() {
            let mid = i * S + S / 2;
            let _ = write!(
                out,
                "<text class=\"side\" x=\"{}\" y=\"-3\">{}</text>\
                 <text class=\"side\" x=\"{}\" y=\"{}\">{d}</text>",
                (8 - i) * S + S / 2,
                i + 1,
                S * 9 + 7,
                mid + 3
            );
        }
        for (r, row) in self.at.iter().enumerate() {
            for (c, man) in row.iter().enumerate() {
                let Some((kind, late)) = man else {
                    continue;
                };
                let (x, y) = ((8 - c) * S + S / 2, r * S + S / 2);
                let turn = if *late { " rotate(180)" } else { "" };
                let red = if *kind > 7 { " fill=\"#b3261e\"" } else { "" };
                let _ = write!(
                    out,
                    "<text class=\"tile\"{red} y=\"7\" transform=\"translate({x} {y}){turn}\">{}</text>",
                    FACES[*kind]
                );
            }
        }
        // 手里的棋子竖着写在两边：先手的在右下，后手的在左上，倒过来。
        for (side, hand) in self.hands.iter().enumerate() {
            let mut n = 0;
            let place = if side == 1 {
                "translate(-14 0) rotate(180)".to_owned()
            } else {
                format!("translate({} {})", S * 9 + 26, S * 9)
            };
            let all: usize = hand
                .iter()
                .map(|k| usize::from(*k > 0) + usize::from(*k > 1))
                .sum();
            let _ = write!(out, "<g transform=\"{place}\">");
            for (k, many) in hand.iter().enumerate().rev().filter(|h| *h.1 > 0) {
                let mut put = |t: String| {
                    let y = n * 17 - all as i32 * 17 + 13;
                    let _ = write!(out, "<text class=\"hand\" y=\"{y}\">{t}</text>");
                    n += 1;
                };
                put(FACES[k].to_string());
                if *many > 1 {
                    put(many.to_string());
                }
            }
            out.push_str("</g>");
        }
        out.push_str("</svg>");
        out
    }
}

/// 隔这么多步画一张。
const APART: usize = 20;
/// 先手和后手的记号：三角形、五边形，双号的是后手。
const SIDES: [char; 6] = [
    '\u{25B2}', '\u{25B3}', '\u{2617}', '\u{2616}', '\u{25BC}', '\u{25BD}',
];

struct Book {
    now: Board,
    out: String,
    open: bool,
    since: usize,
    ply: usize,
    /// 后手先走（让子的棋）。
    flip: bool,
    last: Option<(usize, usize)>,
    bad: bool,
    left: usize,
    rows: Vec<(&'static str, String)>,
    names: [Option<String>; 2],
}

impl Book {
    fn new() -> Self {
        Self {
            now: Board::start(),
            out: String::new(),
            open: false,
            since: 0,
            ply: 0,
            flip: false,
            last: None,
            bad: false,
            left: 0,
            rows: Vec::new(),
            names: [None, None],
        }
    }

    fn row(&mut self, key: &str, value: &str) {
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        let label = match key {
            "\u{5148}\u{624B}" | "\u{4E0B}\u{624B}" => {
                self.names[0] = Some(value.to_owned());
                return;
            }
            "\u{5F8C}\u{624B}" | "\u{4E0A}\u{624B}" => {
                self.names[1] = Some(value.to_owned());
                return;
            }
            "\u{958B}\u{59CB}\u{65E5}\u{6642}" => t!("日期"),
            "\u{68CB}\u{6226}" => t!("比赛"),
            "\u{5834}\u{6240}" => t!("地点"),
            "\u{6301}\u{3061}\u{6642}\u{9593}" => t!("时限"),
            "\u{6226}\u{578B}" => t!("开局"),
            _ => return,
        };
        self.rows.push((label, value.to_owned()));
    }

    fn write(&mut self) -> &mut String {
        if !self.open {
            self.out.push_str("<p>");
            self.open = true;
        }
        &mut self.out
    }

    fn board(&mut self, caption: &str) {
        if self.open {
            self.out.push_str("</p>");
            self.open = false;
        }
        let _ = write!(
            self.out,
            "<figure>{}<figcaption>{}</figcaption></figure>",
            self.now.draw(self.last),
            escape(caption)
        );
        self.since = 0;
    }

    fn comment(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            let _ = write!(self.write(), "{} ", escape(text));
        }
    }

    /// 该后手走了。
    fn late(&self) -> bool {
        self.ply.is_multiple_of(2) == self.flip
    }

    /// 记下一步；`ok` 是棋盘上走没走通。
    fn step(&mut self, name: &str, to: (usize, usize), ok: Option<()>) {
        let side = if self.late() { '\u{25B3}' } else { '\u{25B2}' };
        self.ply += 1;
        let n = self.ply;
        let _ = write!(self.write(), "<b><s>{n}</s>{side}{}</b> ", escape(name));
        self.last = Some(to);
        self.since += 1;
        self.bad |= ok.is_none();
        if self.since >= APART && !self.bad {
            self.board(&n.to_string());
        }
    }

    fn done(mut self) -> Option<Play> {
        if self.ply == 0 && self.out.is_empty() {
            return None;
        }
        if self.since > 0 && !self.bad {
            self.board(&self.ply.to_string());
        } else if self.open {
            self.out.push_str("</p>");
        }
        let title = match &self.names {
            [None, None] => None,
            [a, b] => {
                let one = |v: &Option<String>| v.clone().unwrap_or_else(|| "?".to_owned());
                Some(format!("{} \u{2013} {}", one(a), one(b)))
            }
        };
        Some(Play {
            title,
            rows: self.rows,
            body: self.out,
            unread: self.bad,
            left: self.left,
        })
    }
}

fn digit(c: char) -> Option<usize> {
    let n = match c {
        '1'..='9' => c as usize - '0' as usize,
        '\u{FF11}'..='\u{FF19}' => c as usize - 0xFF10,
        _ => DIGITS.chars().position(|d| d == c)? + 1,
    };
    Some(n - 1)
}

/// 一行 `7 ７六歩(77)   ( 0:16/00:00:16)`：第几步，写的是什么。
fn numbered(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_start();
    let end = line.find(|c: char| !c.is_ascii_digit())?;
    let n = line[..end].parse().ok()?;
    let rest = line[end..].strip_prefix(char::is_whitespace)?.trim_start();
    // 着法后面空几格是用时。
    Some((n, rest))
}

pub fn kif(text: &str) -> Option<Play> {
    let mut b = Book::new();
    let mut to = (0, 0);
    let mut begun = false;
    let mut drawn: Vec<&str> = Vec::new();
    let mut hands: [Option<&str>; 2] = [None, None];
    let mut late_first = false;
    let mut aside = false;
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(c) = line.strip_prefix('*') {
            if !aside {
                b.comment(c);
            }
            continue;
        }
        // 主线后面写的是别的走法。
        if line.starts_with("\u{5909}\u{5316}\u{FF1A}") {
            aside = true;
            b.left += 1;
        }
        if aside {
            continue;
        }
        if line.starts_with('|') {
            drawn.push(line);
            continue;
        }
        // KI2：一行好几步，前面有先后手的记号，不写第几步，也不写从哪儿来。
        if line.trim_start().starts_with(SIDES) {
            if !begun {
                begun = true;
                if let Some(own) = diagram(&drawn, hands) {
                    b.now = own;
                    b.board("");
                }
                // 先走的是后手。
                let who = line.trim_start().chars().next();
                b.flip = SIDES
                    .iter()
                    .position(|c| Some(*c) == who)
                    .is_some_and(|i| i % 2 == 1);
            }
            for word in line.split(SIDES).map(str::trim).filter(|w| !w.is_empty()) {
                if step(&mut b, word, &mut to).is_none() {
                    b.comment(word);
                }
            }
            continue;
        }
        if line.starts_with("\u{5F8C}\u{624B}\u{756A}") {
            late_first = true;
            continue;
        }
        if let Some((_, rest)) = numbered(line) {
            if !begun {
                begun = true;
                if let Some(own) = diagram(&drawn, hands) {
                    b.now = own;
                    b.board("");
                }
                b.flip = late_first;
            }
            let word = rest.split("  ").next().unwrap_or(rest);
            let word = match word.rfind("( ") {
                Some(i) if i > 0 => &word[..i],
                _ => word,
            };
            let word = word.trim();
            match step(&mut b, word, &mut to) {
                Some(()) => {}
                // 投了、中断……：一局完了。
                None => {
                    let _ = write!(b.write(), "<b>{}</b>", escape(word));
                }
            }
            continue;
        }
        let Some((k, v)) = line.split_once('\u{FF1A}') else {
            continue;
        };
        match k {
            "\u{624B}\u{5408}\u{5272}" => {
                b.now.less(v.trim());
                late_first |= !v.contains('\u{5E73}') && v.contains('\u{843D}');
            }
            "\u{5148}\u{624B}\u{306E}\u{6301}\u{99D2}"
            | "\u{4E0B}\u{624B}\u{306E}\u{6301}\u{99D2}" => hands[0] = Some(v),
            "\u{5F8C}\u{624B}\u{306E}\u{6301}\u{99D2}"
            | "\u{4E0A}\u{624B}\u{306E}\u{6301}\u{99D2}" => hands[1] = Some(v),
            _ => b.row(k, v),
        }
    }
    if !begun && let Some(own) = diagram(&drawn, hands) {
        b.now = own;
        b.board("");
    }
    b.done()
}

/// 用字拼的一张棋盘：`|v香 ・ …|一`。
fn diagram(lines: &[&str], hands: [Option<&str>; 2]) -> Option<Board> {
    if lines.len() != 9 {
        return None;
    }
    let mut b = Board::empty();
    for (r, line) in lines.iter().enumerate() {
        let own = line.trim_start_matches('|').split('|').next()?;
        let mut all = own.chars();
        for c in (0..9).rev() {
            let late = matches!(all.next()?, 'v' | 'V' | '\u{FF56}');
            let face = all.next()?;
            let kind = match face {
                '\u{738B}' => Some(7),
                '\u{7ADC}' => Some(13),
                f => FACES.iter().position(|k| *k == f),
            };
            b.at[r][c] = kind.map(|k| (k, late));
        }
    }
    for (side, hand) in hands.into_iter().enumerate() {
        for w in hand.unwrap_or_default().split_whitespace() {
            let mut it = w.chars();
            let Some(k) = it
                .next()
                .and_then(|c| FACES[..7].iter().position(|f| *f == c))
            else {
                continue;
            };
            // 十八：前面的十加后面的个位。
            let n = it.fold(0, |n, c| match c {
                '\u{5341}' => n + 10,
                c => n + digit(c).map_or(0, |d| d as u8 + 1),
            });
            b.hands[side][k] = n.max(1);
        }
    }
    Some(b)
}

fn step(b: &mut Book, word: &str, to: &mut (usize, usize)) -> Option<()> {
    let mut rest = word;
    let first = rest.chars().next()?;
    // 同：吃在对方刚走到的地方。
    if first == '\u{540C}' {
        rest = rest[first.len_utf8()..].trim_start_matches([' ', '\u{3000}']);
    } else {
        let c = digit(first)?;
        let second = rest[first.len_utf8()..].chars().next()?;
        let r = digit(second)?;
        *to = (r, c);
        rest = &rest[first.len_utf8() + second.len_utf8()..];
    }
    let (name, kind) = NAMES.iter().find(|n| rest.starts_with(n.0))?;
    let rest = &rest[name.len()..];
    let shown = word.split('(').next().unwrap_or(word);
    let late = b.late();
    let from = rest.find('(').and_then(|i| {
        let mut n = rest[i + 1..]
            .bytes()
            .map(|c| usize::from(c.wrapping_sub(b'1')));
        let (c, r) = (n.next()?, n.next()?);
        (c < 9 && r < 9).then_some((r, c))
    });
    // 成、不成：可能写在右、上这些后面。
    let up = rest.contains('\u{6210}') && !rest.contains("\u{4E0D}\u{6210}");
    let from = match from {
        Some(p) => Some(Some(p)),
        None if b.bad => None,
        None => b.now.whence(*kind, *to, late, rest),
    };
    let ok = from.and_then(|from| {
        let kind = if up { raised(*kind) } else { *kind };
        b.now.go(from, *to, Some(kind), late)
    });
    b.step(shown, *to, ok);
    Some(())
}

/// CSA：`+7776FU`，加号是先手。一份里可以有好几局，用一行 `/` 隔开。
pub fn csa(text: &str) -> Vec<Play> {
    let games = text.split("\n/\n").filter_map(csa_one);
    games.collect()
}

fn csa_one(text: &str) -> Option<Play> {
    let mut b = Book::new();
    let mut placed = false;
    for line in text.lines().flat_map(|l| {
        // 注释里的逗号不隔开。
        if l.starts_with('\'') {
            vec![l]
        } else {
            l.split(',').collect()
        }
    }) {
        let line = line.trim_end();
        let Some(head) = line.chars().next() else {
            continue;
        };
        let rest = &line[head.len_utf8()..];
        match head {
            '\'' => {
                if let Some(c) = rest.strip_prefix('*') {
                    b.comment(c);
                }
            }
            'N' if rest.starts_with('+') => b.names[0] = Some(rest[1..].to_owned()),
            'N' if rest.starts_with('-') => b.names[1] = Some(rest[1..].to_owned()),
            '$' => {
                if let Some((k, v)) = rest.split_once(':') {
                    let k = match k {
                        "EVENT" => "\u{68CB}\u{6226}",
                        "SITE" => "\u{5834}\u{6240}",
                        "START_TIME" => "\u{958B}\u{59CB}\u{65E5}\u{6642}",
                        "TIME_LIMIT" => "\u{6301}\u{3061}\u{6642}\u{9593}",
                        "OPENING" => "\u{6226}\u{578B}",
                        _ => continue,
                    };
                    b.row(k, v);
                }
            }
            'P' if rest.starts_with('I') => {
                for p in rest.as_bytes()[1..].chunks_exact(4) {
                    if let Some((r, c)) = cell(&p[..2]) {
                        b.now.at[r][c] = None;
                    }
                }
            }
            'P' if rest.starts_with(|c: char| ('1'..='9').contains(&c)) => {
                let r = usize::from(rest.as_bytes()[0] - b'1');
                placed = true;
                for (i, p) in rest.as_bytes()[1..].chunks(3).take(9).enumerate() {
                    let kind = p.get(1..3).and_then(kind);
                    b.now.at[r][8 - i] = kind.map(|k| (k, p[0] == b'-'));
                }
            }
            'P' if rest.starts_with(['+', '-']) => {
                if !placed {
                    b.now = Board::empty();
                    placed = true;
                }
                let late = rest.starts_with('-');
                for p in rest.as_bytes()[1..].chunks_exact(4) {
                    let Some(k) = kind(&p[2..]) else {
                        continue;
                    };
                    match cell(&p[..2]) {
                        Some((r, c)) => b.now.at[r][c] = Some((k, late)),
                        None if k < 7 => b.now.hands[usize::from(late)][k] += 1,
                        None => {}
                    }
                }
            }
            '+' | '-' if rest.len() >= 6 && rest.is_ascii() => {
                let late = head == '-';
                let own = rest.as_bytes();
                let (from, to) = (cell(&own[..2]), cell(&own[2..4])?);
                let k = kind(&own[4..6])?;
                if placed && b.ply == 0 && b.out.is_empty() {
                    b.board("");
                }
                if b.ply == 0 {
                    b.flip = late;
                }
                let was = from.and_then(|(r, c)| b.now.at[r][c]).map(|m| m.0);
                let ok = b.now.go(from, to, Some(k), late);
                let row = DIGITS.chars().nth(to.0).unwrap_or(' ');
                let up = was.is_some_and(|w| w != k);
                let name = format!(
                    "{}{row}{}{}",
                    char::from_u32(0xFF11 + to.1 as u32).unwrap_or(' '),
                    FACES[if up { plain(k) } else { k }],
                    if up {
                        "\u{6210}"
                    } else if from.is_none() {
                        "\u{6253}"
                    } else {
                        ""
                    }
                );
                b.step(&name, to, ok);
            }
            '%' => {
                let end = match rest {
                    "TORYO" => "\u{6295}\u{4E86}",
                    "CHUDAN" => "\u{4E2D}\u{65AD}",
                    "SENNICHITE" => "\u{5343}\u{65E5}\u{624B}",
                    "TIME_UP" => "\u{5207}\u{308C}\u{8CA0}\u{3051}",
                    "JISHOGI" => "\u{6301}\u{5C06}\u{68CB}",
                    "TSUMI" => "\u{8A70}\u{307F}",
                    "KACHI" => "\u{5165}\u{7389}\u{52DD}\u{3061}",
                    r => r,
                };
                let _ = write!(b.write(), "<b>{}</b>", escape(end));
            }
            _ => {}
        }
    }
    b.done()
}

fn cell(b: &[u8]) -> Option<(usize, usize)> {
    match b {
        [c @ b'1'..=b'9', r @ b'1'..=b'9'] => Some((usize::from(r - b'1'), usize::from(c - b'1'))),
        _ => None,
    }
}

fn kind(b: &[u8]) -> Option<usize> {
    KINDS.iter().position(|k| k.as_bytes() == b)
}
