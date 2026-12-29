//! 围棋的棋谱（SGF）：主线每五十手画一张，棋子上写着第几手；换了走法的地方另外画小图。

use std::collections::HashSet;
use std::fmt::Write;

use super::Play;
use crate::office::xml::escape;

/// 一个节点里的一项：名字和几个值。
type Prop = (String, Vec<String>);

#[derive(Default)]
struct Node {
    props: Vec<Prop>,
    /// 后面接着的；多于一个的是分支，头一个是主线。
    next: Vec<usize>,
}

impl Node {
    fn all(&self, key: &str) -> &[String] {
        let p = self.props.iter().find(|p| p.0 == key);
        p.map_or(&[], |p| p.1.as_slice())
    }

    fn one(&self, key: &str) -> Option<&str> {
        self.all(key).first().map(String::as_str)
    }
}

/// 一份里的几盘棋，每盘是一棵树，开头是哪个节点。
fn trees(text: &str) -> Option<(Vec<Node>, Vec<usize>)> {
    let b = text.as_bytes();
    let mut at = text.find('(')?;
    let mut all: Vec<Node> = Vec::new();
    let mut roots = Vec::new();
    let mut now: Option<usize> = None;
    let mut stack: Vec<Option<usize>> = Vec::new();
    while at < b.len() {
        match b[at] {
            b'(' => {
                stack.push(now);
                at += 1;
            }
            b')' => {
                now = stack.pop()?;
                at += 1;
            }
            b';' => {
                let n = all.len();
                if n > 2_000_000 {
                    return None;
                }
                all.push(Node::default());
                match now {
                    Some(p) => all[p].next.push(n),
                    None => roots.push(n),
                }
                now = Some(n);
                at += 1;
            }
            c if c.is_ascii_alphabetic() => {
                let end = b[at..].iter().position(|c| !c.is_ascii_alphabetic());
                let end = end.map_or(b.len(), |i| at + i);
                // 老写法里夹着的小写字母不算：`Black[…]` 就是 `B[…]`。
                let key: String = text[at..end]
                    .chars()
                    .filter(char::is_ascii_uppercase)
                    .collect();
                at = end;
                let mut values = Vec::new();
                loop {
                    while b.get(at).is_some_and(u8::is_ascii_whitespace) {
                        at += 1;
                    }
                    if b.get(at) != Some(&b'[') {
                        break;
                    }
                    at += 1;
                    let mut v = Vec::new();
                    while let Some(c) = b.get(at) {
                        match c {
                            b']' => break,
                            b'\\' => {
                                at += 1;
                                // 反斜杠后面的换行是为了折行写的。
                                match b.get(at) {
                                    Some(b'\r') if b.get(at + 1) == Some(&b'\n') => at += 1,
                                    Some(b'\n' | b'\r') => {}
                                    Some(c) => v.push(*c),
                                    None => {}
                                }
                            }
                            c => v.push(*c),
                        }
                        at += 1;
                    }
                    at += 1;
                    values.push(String::from_utf8_lossy(&v).into_owned());
                }
                if let Some(n) = now {
                    all[n].props.push((key, values));
                }
            }
            _ => at += 1,
        }
    }
    (!roots.is_empty()).then_some((all, roots))
}

/// 黑是 1，白是 2。
type Cell = u8;

#[derive(Clone)]
struct Board {
    wide: usize,
    tall: usize,
    at: Vec<Cell>,
    /// 五子棋不提子。
    takes: bool,
}

impl Board {
    fn near(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let (x, w, n) = (i % self.wide, self.wide, self.at.len());
        [
            (x > 0).then(|| i - 1),
            (x + 1 < w).then_some(i + 1),
            i.checked_sub(w),
            (i + w < n).then_some(i + w),
        ]
        .into_iter()
        .flatten()
    }

    /// 和 `i` 连着的一块没有气了，就提掉。
    fn dead(&mut self, i: usize) -> usize {
        let side = self.at[i];
        let mut seen = HashSet::from([i]);
        let mut todo = vec![i];
        while let Some(i) = todo.pop() {
            for n in self.near(i) {
                if self.at[n] == 0 {
                    return 0;
                }
                if self.at[n] == side && seen.insert(n) {
                    todo.push(n);
                }
            }
        }
        for i in &seen {
            self.at[*i] = 0;
        }
        seen.len()
    }

    fn play(&mut self, i: usize, side: Cell) {
        self.at[i] = side;
        if !self.takes {
            return;
        }
        for n in self.near(i).collect::<Vec<_>>() {
            if self.at[n] == 3 - side {
                self.dead(n);
            }
        }
        self.dead(i);
    }

    /// `pd` 是哪个交叉点；空的和 `tt` 是停一手。
    fn point(&self, v: &str) -> Option<usize> {
        let mut c = v.bytes().map(|c| match c {
            b'a'..=b'z' => usize::from(c - b'a'),
            b'A'..=b'Z' => usize::from(c - b'A') + 26,
            _ => usize::MAX,
        });
        let (x, y) = (c.next()?, c.next()?);
        (x < self.wide && y < self.tall).then(|| y * self.wide + x)
    }

    /// 一个点，或者 `aa:cc` 这样一整块。
    fn points(&self, v: &str) -> Vec<usize> {
        let Some((a, b)) = v.split_once(':') else {
            return self.point(v).into_iter().collect();
        };
        let (Some(a), Some(b)) = (self.point(a), self.point(b)) else {
            return Vec::new();
        };
        let w = self.wide;
        let (x, y) = ((a % w).min(b % w), (a % w).max(b % w));
        (a.min(b) / w..=a.max(b) / w)
            .flat_map(|r| (x..=y).map(move |c| r * w + c))
            .collect()
    }

    /// 摆上去、拿掉的子。
    fn set(&mut self, n: &Node) -> bool {
        let mut any = false;
        for (key, side) in [("AB", 1), ("AW", 2), ("AE", 0)] {
            for v in n.all(key) {
                for i in self.points(v) {
                    self.at[i] = side;
                    any = true;
                }
            }
        }
        any
    }
}

/// 一张图：开始时的棋盘，这张图里走的几手，最后一手停着的记号。
struct Figure {
    base: Board,
    /// 位置、黑白、写在上面的数。
    moves: Vec<(usize, Cell, usize)>,
    /// 走在已经有子的地方的：第几手、同哪一手。
    over: Vec<String>,
    marks: Vec<(usize, char, String)>,
}

impl Figure {
    fn new(base: &Board) -> Self {
        Self {
            base: base.clone(),
            moves: Vec::new(),
            over: Vec::new(),
            marks: Vec::new(),
        }
    }

    fn add(&mut self, i: usize, side: Cell, n: usize) {
        let there = self.moves.iter().find(|m| m.0 == i);
        match there {
            Some(m) => self.over.push(format!("{n} = {}", m.2)),
            None if self.base.at[i] != 0 => {
                self.over
                    .push(format!("{n} \u{2192} {}", name(&self.base, i)));
            }
            None => self.moves.push((i, side, n)),
        }
    }

    fn marks(&mut self, n: &Node, board: &Board) {
        self.marks.clear();
        for (key, sign) in [
            ("TR", '\u{25B3}'),
            ("SQ", '\u{25A1}'),
            ("CR", '\u{25CB}'),
            ("MA", '\u{D7}'),
        ] {
            for i in n.all(key).iter().flat_map(|v| board.points(v)) {
                self.marks.push((i, sign, String::new()));
            }
        }
        for v in n.all("LB") {
            if let Some((p, t)) = v.split_once(':')
                && let Some(i) = board.point(p)
            {
                self.marks.push((i, 't', t.chars().take(3).collect()));
            }
        }
    }

    /// 只画有子的那一角；差不多占满的画整张。
    fn window(&self) -> (usize, usize, usize, usize) {
        let (w, h) = (self.base.wide, self.base.tall);
        let used = (self.base.at.iter().enumerate())
            .filter(|c| *c.1 != 0)
            .map(|c| c.0)
            .chain(self.moves.iter().map(|m| m.0))
            .chain(self.marks.iter().map(|m| m.0));
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for i in used {
            (x0, x1) = (x0.min(i % w), x1.max(i % w));
            (y0, y1) = (y0.min(i / w), y1.max(i / w));
        }
        let cut = |a: usize, b: usize, n: usize| {
            if a > b || n < 13 {
                return (0, n - 1);
            }
            let (a, b) = (a.saturating_sub(2), (b + 2).min(n - 1));
            // 靠边的留着边；两头都空得不多就不剪。
            let a = if a <= 3 { 0 } else { a };
            let b = if b + 4 >= n { n - 1 } else { b };
            if b - a + 5 >= n { (0, n - 1) } else { (a, b) }
        };
        let ((x0, x1), (y0, y1)) = (cut(x0, x1, w), cut(y0, y1, h));
        (x0, y0, x1, y1)
    }

    fn draw(&self, caption: &str, small: bool) -> String {
        const S: f64 = 20.0;
        let b = &self.base;
        let (x0, y0, x1, y1) = if small {
            self.window()
        } else {
            (0, 0, b.wide - 1, b.tall - 1)
        };
        let (cols, rows) = (x1 - x0 + 1, y1 - y0 + 1);
        let (w, h) = (cols as f64 * S, rows as f64 * S);
        // 小图上一格和大图一样大。
        let share = w / (b.wide as f64 * S) * 100.0;
        let mut out = format!(
            "<figure class=\"{}\" style=\"--share:{share:.1}%\">\
             <svg class=\"board\" viewBox=\"0 0 {w} {h}\">\
             <rect width=\"{w}\" height=\"{h}\" fill=\"#ecc98b\"/>\
             <path stroke=\"#4d3a20\" stroke-width=\".8\" d=\"",
            if small { "part" } else { "full" }
        );
        let end = |edge: bool, at: f64, out: f64| if edge { at } else { at + out };
        let (left, right) = (
            end(x0 == 0, S / 2.0, -S / 2.0),
            end(x1 + 1 == b.wide, w - S / 2.0, S / 2.0),
        );
        let (top, foot) = (
            end(y0 == 0, S / 2.0, -S / 2.0),
            end(y1 + 1 == b.tall, h - S / 2.0, S / 2.0),
        );
        for r in 0..rows {
            let y = r as f64 * S + S / 2.0;
            let _ = write!(out, "M{left} {y}H{right}");
        }
        for c in 0..cols {
            let x = c as f64 * S + S / 2.0;
            let _ = write!(out, "M{x} {top}V{foot}");
        }
        out.push_str("\"/>");
        let place = |i: usize| {
            let (x, y) = (i % b.wide, i / b.wide);
            let inside = (x0..=x1).contains(&x) && (y0..=y1).contains(&y);
            inside.then(|| ((x - x0) as f64 * S + S / 2.0, (y - y0) as f64 * S + S / 2.0))
        };
        for i in stars(b.wide, b.tall) {
            if let Some((x, y)) = place(i) {
                let _ = write!(
                    out,
                    "<circle cx=\"{x}\" cy=\"{y}\" r=\"2.2\" fill=\"#4d3a20\"/>"
                );
            }
        }
        let stone = |out: &mut String, i: usize, side: Cell| {
            if let Some((x, y)) = place(i) {
                let fill = if side == 1 { "#161616" } else { "#fff" };
                let _ = write!(
                    out,
                    "<circle cx=\"{x}\" cy=\"{y}\" r=\"9.4\" fill=\"{fill}\" stroke=\"#161616\" stroke-width=\".7\"/>"
                );
            }
        };
        let mut now = b.at.clone();
        for (i, side) in b.at.iter().enumerate().filter(|c| *c.1 != 0) {
            stone(&mut out, i, *side);
        }
        for (i, side, n) in &self.moves {
            stone(&mut out, *i, *side);
            now[*i] = *side;
            let Some((x, y)) = place(*i) else {
                continue;
            };
            let size = [11.0, 11.0, 10.5, 8.5, 6.8][n.to_string().len().min(4)];
            let ink = if *side == 1 { "#fff" } else { "#161616" };
            let _ = write!(
                out,
                "<text class=\"num\" x=\"{x}\" y=\"{:.1}\" font-size=\"{size}\" fill=\"{ink}\">{n}</text>",
                y + size * 0.36
            );
        }
        for (i, sign, words) in &self.marks {
            let Some((x, y)) = place(*i) else {
                continue;
            };
            let numbered = self.moves.iter().any(|m| m.0 == *i);
            let ink = match now[*i] {
                1 => "#fff",
                _ => "#b3261e",
            };
            if numbered && *sign != 't' {
                // 棋子上已经写着数，描一圈。
                let _ = write!(
                    out,
                    "<circle cx=\"{x}\" cy=\"{y}\" r=\"8.6\" fill=\"none\" stroke=\"#d33\" stroke-width=\"1.3\"/>"
                );
                continue;
            }
            if numbered {
                continue;
            }
            if *sign == 't' {
                if now[*i] == 0 {
                    let _ = write!(
                        out,
                        "<circle cx=\"{x}\" cy=\"{y}\" r=\"7.5\" fill=\"#ecc98b\"/>"
                    );
                }
                let ink = if now[*i] == 1 { "#fff" } else { "#161616" };
                let _ = write!(
                    out,
                    "<text class=\"num\" x=\"{x}\" y=\"{}\" font-size=\"11\" fill=\"{ink}\">{}</text>",
                    y + 4.0,
                    escape(words)
                );
                continue;
            }
            let d = match sign {
                '\u{25B3}' => format!("M{x} {}l5.2 9h-10.4z", y - 6.0),
                '\u{25A1}' => format!("M{} {}h8.4v8.4h-8.4z", x - 4.2, y - 4.2),
                '\u{D7}' => format!("M{0} {1}l8 8m0 -8l-8 8", x - 4.0, y - 4.0),
                _ => format!("M{} {y}a4.6 4.6 0 1 0 9.2 0a4.6 4.6 0 1 0 -9.2 0", x - 4.6),
            };
            let _ = write!(
                out,
                "<path d=\"{d}\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"1.3\"/>"
            );
        }
        out.push_str("</svg><figcaption>");
        out.push_str(caption);
        for o in &self.over {
            let _ = write!(out, " <span>{}</span>", escape(o));
        }
        out.push_str("</figcaption></figure>");
        out
    }
}

/// 交叉点的叫法：`Q16`，没有 I。
fn name(b: &Board, i: usize) -> String {
    let x = (i % b.wide) as u8;
    let c = b'A' + x + u8::from(x >= 8);
    format!("{}{}", char::from(c), b.tall - i / b.wide)
}

fn stars(w: usize, h: usize) -> Vec<usize> {
    if w != h || w < 7 {
        return Vec::new();
    }
    let edge = if w >= 13 { 3 } else { 2 };
    let mut all = vec![edge, w - 1 - edge];
    if w % 2 == 1 && w >= 9 {
        all.push(w / 2);
    }
    let mid = w / 2;
    (all.iter())
        .flat_map(|y| all.iter().map(move |x| (*x, *y)))
        .filter(|(x, y)| w >= 19 || (*x == mid) == (*y == mid))
        .map(|(x, y)| y * w + x)
        .collect()
}

/// 主线一张图里多少手；最多画多少张。
const EACH: usize = 50;
const MOST: usize = 300;

struct Walk<'a> {
    all: &'a [Node],
    out: String,
    figures: usize,
    left: usize,
    /// 换了走法的小图编到几。
    parts: usize,
}

impl Walk<'_> {
    /// 从 `at` 起沿主线走，`ply` 是前面走了几手；小图从 1 重新数。
    fn line(&mut self, at: usize, mut board: Board, mut ply: usize, small: bool) {
        let mut figure = Figure::new(&board);
        let mut words = String::new();
        let mut later: Vec<(usize, Board, usize)> = Vec::new();
        let mut from = ply + 1;
        let mut at = Some(at);
        let mut begun = false;
        while let Some(i) = at {
            let n = &self.all[i];
            if n.all("AB").len() + n.all("AW").len() + n.all("AE").len() > 0 {
                // 走着走着重新摆过的，前面的先画完。
                if !figure.moves.is_empty() {
                    self.put(&figure, from, ply, small, &mut words);
                    from = ply + 1;
                }
                board.set(n);
                figure = Figure::new(&board);
            }
            let mut said = String::new();
            for (key, side) in [("B", 1), ("W", 2)] {
                let Some(v) = n.one(key) else {
                    continue;
                };
                ply += 1;
                if let Some(p) = board.point(v) {
                    figure.add(p, side, ply);
                    board.play(p, side);
                } else {
                    let _ = write!(said, "{} ", escape(t!("停一手")));
                }
            }
            figure.marks(n, &board);
            if let Some(c) = n.one("C").map(str::trim).filter(|c| !c.is_empty()) {
                let c = escape(c).replace('\n', "<br>");
                said.push_str(&c);
            }
            if !said.is_empty() {
                if ply > 0 && ply >= from {
                    let _ = write!(words, "<p><b>{ply}</b> {said}</p>");
                } else {
                    let _ = write!(words, "<p>{said}</p>");
                }
            }
            for v in n.next.iter().skip(1) {
                later.push((*v, board.clone(), ply));
            }
            at = n.next.first().copied();
            let full = ply + 1 - from >= if small { 200 } else { EACH };
            // 先摆好的样子有话说的，单独给一张；一开始是空棋盘就不用。
            let setup = !begun && ply < from && !words.is_empty() && !n.next.is_empty();
            begun = true;
            let setup = setup && board.at.iter().any(|c| *c != 0) && !small;
            if at.is_none() || full || setup {
                self.put(&figure, from, ply, small, &mut words);
                figure = Figure::new(&board);
                from = ply + 1;
                for (v, b, p) in later.drain(..) {
                    self.branch(v, b, p, small);
                }
            }
        }
    }

    /// 换了走法的：从分开的地方起，数从 1 开始。
    fn branch(&mut self, at: usize, board: Board, ply: usize, small: bool) {
        if self.figures >= MOST {
            self.left += 1;
            return;
        }
        self.parts += 1;
        let title = if ply == 0 || small {
            tf!("变化 {n}", n = self.parts)
        } else {
            tf!("变化 {n}（第 {move} 手）", n = self.parts, move = ply + 1)
        };
        let _ = write!(self.out, "<h3>{}</h3>", escape(&title));
        self.line(at, board, 0, true);
    }

    fn put(&mut self, f: &Figure, from: usize, to: usize, small: bool, words: &mut String) {
        self.figures += 1;
        let caption = match to + 1 - from.min(to + 1) {
            0 => String::new(),
            1 => to.to_string(),
            _ => format!("{from}\u{2013}{to}"),
        };
        let picture = f.draw(&caption, small);
        let _ = write!(self.out, "<section>{picture}{words}</section>");
        words.clear();
    }
}

pub fn games(text: &str) -> Option<Vec<Play>> {
    let (all, roots) = trees(text)?;
    let mut out = Vec::new();
    for root in roots {
        let n = &all[root];
        // 1 是围棋，4 是五子棋；别的棋走法不一样。
        let kind = n.one("GM").map_or("1", str::trim);
        if kind != "1" && kind != "4" {
            continue;
        }
        let size = n.one("SZ").unwrap_or("19");
        let (w, h) = size.split_once(':').unwrap_or((size, size));
        let side = |v: &str| v.trim().parse().unwrap_or(19).clamp(2, 52);
        let (wide, tall) = (side(w), side(h));
        let board = Board {
            wide,
            tall,
            at: vec![0; wide * tall],
            takes: kind == "1",
        };
        let mut walk = Walk {
            all: &all,
            out: String::new(),
            figures: 0,
            left: 0,
            parts: 0,
        };
        walk.line(root, board, 0, false);
        let tag = |k: &str| {
            let v = n.one(k)?.trim();
            (!v.is_empty()).then(|| v.to_owned())
        };
        let player = |name: &str, rank: &str| {
            let v = tag(name)?;
            Some(match tag(rank) {
                Some(r) => format!("{v} ({r})"),
                None => v,
            })
        };
        let (black, white) = (player("PB", "BR"), player("PW", "WR"));
        let title = match (&black, &white) {
            (None, None) => tag("GN").or(tag("EV")),
            (b, w) => {
                let one = |v: &Option<String>| v.clone().unwrap_or_else(|| "?".to_owned());
                Some(format!("\u{25CF} {} \u{2013} \u{25CB} {}", one(b), one(w)))
            }
        };
        let rows = [
            (t!("比赛"), tag("EV").or(tag("GN"))),
            (t!("地点"), tag("PC")),
            (t!("日期"), tag("DT")),
            (t!("轮次"), tag("RO")),
            (t!("结果"), tag("RE")),
            (t!("贴目"), tag("KM")),
            (t!("让子"), tag("HA").filter(|h| h != "0")),
            (t!("时限"), tag("TM")),
            (t!("评注者"), tag("AN")),
        ];
        out.push(Play {
            title,
            rows: rows
                .into_iter()
                .filter_map(|(k, v)| Some((k, v?)))
                .collect(),
            body: walk.out,
            unread: false,
            left: walk.left,
        });
    }
    (!out.is_empty()).then_some(out)
}
