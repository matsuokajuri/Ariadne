//! 终端里打印出来、又存成文件的文字：颜色和粗体照着显示，挪光标、改窗口标题之类的指令去掉。

use std::iter::Peekable;
use std::ops::Range;
use std::str::Chars;

use crate::page::Rgba;
use crate::typeset::{Look, is_east};

/// 指令说把光标挪出老远的，最多补这么多空格。
const FAR: usize = 400;

/// 一种颜色：十六色之一，或者写明了的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ink {
    Named(u8),
    Exact([u8; 3]),
}

/// 现在用什么笔写。没提到过的是 `None`，等于平常的样子。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pen {
    fore: Option<Option<Ink>>,
    back: Option<Option<Ink>>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    /// 前后颜色对调。
    turned: Option<bool>,
}

impl Pen {
    /// 平常的样子，每一样都说到了。
    const PLAIN: Pen = Pen {
        fore: Some(None),
        back: Some(None),
        bold: Some(false),
        italic: Some(false),
        underline: Some(false),
        strike: Some(false),
        turned: Some(false),
    };

    /// 先是这支，再改成 `next` 说的。
    pub fn then(self, next: Pen) -> Pen {
        Pen {
            fore: next.fore.or(self.fore),
            back: next.back.or(self.back),
            bold: next.bold.or(self.bold),
            italic: next.italic.or(self.italic),
            underline: next.underline.or(self.underline),
            strike: next.strike.or(self.strike),
            turned: next.turned.or(self.turned),
        }
    }

    pub fn is_plain(self) -> bool {
        Pen::PLAIN.then(self) == Pen::PLAIN
    }

    /// 换成页面上的样子。
    pub fn dress(self, base: &Look) -> Look {
        let on = |v: Option<bool>| v.unwrap_or(false);
        let (mut fore, mut back) = (self.fore.flatten(), self.back.flatten());
        let mut color = None;
        if on(self.turned) {
            color = Some(back.map_or([255; 4], |b| ink(b, false)));
            back = Some(fore.take().unwrap_or(Ink::Named(0)));
        }
        Look {
            color: color.unwrap_or_else(|| {
                fore.map_or(base.color, |f| match back {
                    Some(_) => ink(f, false),
                    None => ink(f, true),
                })
            }),
            back: back.map(|b| ink(b, false)),
            weight: if on(self.bold) { 700.0 } else { base.weight },
            italic: on(self.italic) || base.italic,
            underline: on(self.underline),
            strike: on(self.strike),
            ..base.clone()
        }
    }

    /// `ESC [ … m`。
    fn set(&mut self, how: &str) {
        // `38:2::1:2:3` 是一整条，`38;2;1;2;3` 拆成几条。
        let whole = how.split(';').map(|p| p.split(':').collect::<Vec<_>>());
        let mut it = whole.peekable();
        while let Some(p) = it.next() {
            let n = |s: &str| s.parse::<u16>().ok();
            let code = n(p[0]).unwrap_or(0);
            match code {
                0 => *self = Pen::PLAIN,
                1 => self.bold = Some(true),
                2 | 22 => self.bold = Some(false),
                3 => self.italic = Some(true),
                23 => self.italic = Some(false),
                4 => self.underline = Some(p.get(1) != Some(&"0")),
                21 => self.underline = Some(true),
                24 => self.underline = Some(false),
                7 => self.turned = Some(true),
                27 => self.turned = Some(false),
                9 => self.strike = Some(true),
                29 => self.strike = Some(false),
                30..=37 => self.fore = Some(Some(Ink::Named(code as u8 - 30))),
                90..=97 => self.fore = Some(Some(Ink::Named(code as u8 - 82))),
                39 => self.fore = Some(None),
                40..=47 => self.back = Some(Some(Ink::Named(code as u8 - 40))),
                100..=107 => self.back = Some(Some(Ink::Named(code as u8 - 92))),
                49 => self.back = Some(None),
                38 | 48 => {
                    let mut own: Vec<Option<u16>> = p[1..].iter().map(|s| n(s)).collect();
                    if own.is_empty() {
                        let kind = it.next().and_then(|p| n(p[0]));
                        own.push(kind);
                        let more = if kind == Some(2) { 3 } else { 1 };
                        own.extend(it.by_ref().take(more).map(|p| n(p[0])));
                    } else if own.len() > 4 {
                        // 三个颜色前面还可以有一格，说是哪一种色彩空间。
                        own.remove(1);
                    }
                    let byte = |i: usize| own.get(i).copied().flatten().unwrap_or(0).min(255) as u8;
                    let ink = match own.first() {
                        Some(Some(5)) => Some(indexed(byte(1))),
                        Some(Some(2)) => Some(Ink::Exact([byte(1), byte(2), byte(3)])),
                        _ => None,
                    };
                    let to = if code == 38 {
                        &mut self.fore
                    } else {
                        &mut self.back
                    };
                    if ink.is_some() {
                        *to = Some(ink);
                    }
                }
                _ => {}
            }
        }
    }
}

/// 256 色里的一个：先是十六色，再是 6×6×6 的方块，最后是一列灰。
fn indexed(n: u8) -> Ink {
    match n {
        0..=15 => Ink::Named(n),
        16..=231 => {
            let n = n - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Ink::Exact([level(n / 36), level(n / 6 % 6), level(n % 6)])
        }
        _ => Ink::Exact([8 + (n - 232) * 10; 3]),
    }
}

/// `paper`：直接写在白纸上，太浅的要加深才看得见。
fn ink(i: Ink, paper: bool) -> Rgba {
    const NAMED: [[u8; 3]; 16] = [
        [0, 0, 0],
        [205, 49, 49],
        [16, 124, 16],
        [148, 120, 0],
        [4, 81, 165],
        [188, 5, 188],
        [5, 135, 170],
        [130, 130, 130],
        [95, 95, 95],
        [225, 50, 50],
        [15, 145, 15],
        [165, 135, 0],
        [30, 105, 205],
        [205, 30, 205],
        [10, 150, 185],
        [160, 160, 160],
    ];
    // 当底色用的白就是白。
    let c = match i {
        Ink::Named(7 | 15) if !paper => [235; 3],
        Ink::Named(n) => NAMED[usize::from(n & 15)],
        Ink::Exact(c) => c,
    };
    let light = f32::from(c[0]) * 0.299 + f32::from(c[1]) * 0.587 + f32::from(c[2]) * 0.114;
    let k = if paper && light > 160.0 {
        160.0 / light
    } else {
        1.0
    };
    let [r, g, b] = c.map(|v| (f32::from(v) * k) as u8);
    [r, g, b, 255]
}

/// 这一行里没有要另外处理的字。
pub fn is_simple(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// 读一行：去掉控制序列，展开制表符。行中间的回车、换页、行分隔符变成 `\n`，在那里另起一行。
/// 返回文字，和其中哪几段用什么笔写；`pen` 从上一行接着用，读完是这一行末尾的那支。
pub fn read(s: &str, tab: usize, pen: &mut Pen) -> (String, Vec<(Range<usize>, Pen)>) {
    let mut l = Lines {
        out: String::with_capacity(s.len() + 16),
        col: 0,
        tab: tab.max(1),
        runs: Vec::new(),
        struck: Vec::new(),
    };
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\t' => l.space(l.tab - l.col % l.tab, *pen),
            '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => l.end(),
            '\u{8}' => l.back(),
            '\u{1b}' => escape(&mut it, &mut l, pen),
            '\u{9b}' => command(&mut it, &mut l, pen),
            c if c.is_control() => {}
            c => l.put(c, *pen),
        }
    }
    l.done()
}

struct Lines {
    out: String,
    col: usize,
    tab: usize,
    /// 从哪里起换了笔。
    runs: Vec<(usize, Pen)>,
    /// 退格退掉的字，最近的在后面。
    struck: Vec<char>,
}

impl Lines {
    fn put(&mut self, c: char, pen: Pen) {
        let mut pen = pen;
        // 打字机的办法：同一个字打两遍是粗体，先打一条横线是下划线。
        match self.struck.pop() {
            Some(old) if old == c && c != ' ' => pen.bold = Some(true),
            Some('_') if c != ' ' => pen.underline = Some(true),
            _ => {}
        }
        if self.runs.last().is_none_or(|r| r.1 != pen) {
            self.runs.push((self.out.len(), pen));
        }
        self.out.push(c);
        self.col += if is_east(c) { 2 } else { 1 };
    }

    fn space(&mut self, n: usize, pen: Pen) {
        self.struck.clear();
        for _ in 0..n.min(FAR) {
            self.put(' ', pen);
        }
    }

    fn end(&mut self) {
        self.struck.clear();
        self.col = 0;
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn back(&mut self) {
        if self.out.ends_with('\n') {
            return;
        }
        let Some(c) = self.out.pop() else { return };
        self.col = self.col.saturating_sub(if is_east(c) { 2 } else { 1 });
        self.struck.push(c);
        while self.runs.last().is_some_and(|r| r.0 >= self.out.len()) {
            self.runs.pop();
        }
    }

    fn done(mut self) -> (String, Vec<(Range<usize>, Pen)>) {
        while self.out.ends_with('\n') {
            self.out.pop();
        }
        let ends = self.runs.iter().skip(1).map(|r| r.0);
        let ends: Vec<usize> = ends.chain([self.out.len()]).collect();
        let runs = self.runs.iter().zip(ends);
        let runs = runs
            .map(|((from, pen), to)| (*from..to.min(self.out.len()), *pen))
            .filter(|(r, pen)| !r.is_empty() && !pen.is_plain())
            .collect();
        (self.out, runs)
    }
}

/// `ESC` 后面的。
fn escape(it: &mut Peekable<Chars<'_>>, l: &mut Lines, pen: &mut Pen) {
    let Some(&c) = it.peek() else { return };
    match c {
        '[' => {
            it.next();
            command(it, l, pen);
        }
        // 窗口标题、超链接的地址、图片：一直到结束符为止都不是正文。
        ']' | 'P' | 'X' | '^' | '_' | 'k' => {
            it.next();
            let mut ahead = it.clone();
            while let Some(c) = ahead.next() {
                let done = matches!(c, '\u{7}' | '\u{9c}')
                    || c == '\u{1b}' && ahead.next_if_eq(&'\\').is_some();
                if done {
                    *it = ahead;
                    return;
                }
            }
        }
        // 换字符集这类，中间还有一个字。
        ' '..='/' => {
            while it.next_if(|c| matches!(c, ' '..='/')).is_some() {}
            it.next_if(|c| matches!(c, '0'..='~'));
        }
        '0'..='~' => {
            it.next();
        }
        _ => {}
    }
}

/// `ESC [` 后面的：一串数，再一个字母说做什么。
fn command(it: &mut Peekable<Chars<'_>>, l: &mut Lines, pen: &mut Pen) {
    let mut how = String::new();
    while let Some(c) = it.next_if(|c| matches!(c, ' '..='?')) {
        how.push(c);
    }
    let Some(what) = it.next_if(|c| matches!(c, '@'..='~')) else {
        return;
    };
    let n = || how.parse::<usize>().unwrap_or(1).max(1);
    match what {
        'm' => pen.set(&how),
        'C' | 'a' => l.space(n(), *pen),
        'G' | '`' if n() > l.col + 1 => l.space(n() - 1 - l.col, *pen),
        // 挪到别的行去写。
        'A' | 'B' | 'E' | 'F' | 'H' | 'f' | 'd' => l.end(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(s: &str) -> String {
        read(s, 4, &mut Pen::default()).0
    }

    #[test]
    fn commands_leave_nothing_behind() {
        assert_eq!(plain("a\tb\u{1b}[31mred\u{1b}[0m"), "a   bred");
        assert_eq!(plain("汉\tx"), "汉  x");
        assert_eq!(plain("\u{1b}]0;标题\u{7}正文"), "正文");
        assert_eq!(
            plain("\u{1b}]8;;http://a.b/\u{1b}\\链接\u{1b}]8;;\u{1b}\\。"),
            "链接。"
        );
        assert_eq!(plain("\u{1b}(B后面\u{1b}[2K\u{1b}=。"), "后面。");
        assert_eq!(plain("a\u{1b}[3Cb\u{9b}1mc"), "a   bc");
        // 没有结束的，后面的字不能一起吞掉。
        assert_eq!(plain("\u{1b}]0;x"), "0;x");
        assert_eq!(plain("a\u{1b}"), "a");
    }

    #[test]
    fn breaks_within_a_line() {
        assert_eq!(
            plain("\r进度 10%\r进度 50%\r\r进度 100%\r"),
            "进度 10%\n进度 50%\n进度 100%"
        );
        assert_eq!(
            plain("一\u{b}二\u{c}三\u{2028}四\u{85}五"),
            "一\n二\n三\n四\n五"
        );
        assert_eq!(plain("\u{c}"), "");
    }

    #[test]
    fn typewriter_bold_and_underline() {
        let (s, runs) = read("N\u{8}NA\u{8}A _\u{8}f", 4, &mut Pen::default());
        assert_eq!(s, "NA f");
        let how: Vec<_> = runs
            .iter()
            .map(|(r, p)| (r.clone(), p.bold, p.underline))
            .collect();
        assert_eq!(how, [(0..2, Some(true), None), (3..4, None, Some(true))]);
        assert_eq!(plain("|\u{8}/\u{8}-\u{8} done"), " done");
    }

    #[test]
    fn colours_go_on_until_changed() {
        let mut pen = Pen::default();
        let (_, a) = read("x\u{1b}[1;32my", 4, &mut pen);
        assert_eq!(a[0].0, 1..2);
        let (_, b) = read("z\u{1b}[mw", 4, &mut pen);
        assert_eq!((b.len(), b[0].0.clone(), b[0].1), (1, 0..1, a[0].1));
        assert!(pen.is_plain());
        let look = |s: &str| {
            let mut pen = Pen::default();
            pen.set(s);
            pen.dress(&Look::mono(9.0))
        };
        assert_eq!(look("38;5;208").color, look("38;2;255;135;0").color);
        assert_eq!(look("38:2::255:135:0").color, look("38;2;255;135;0").color);
        assert!(look("38;5;21;4").underline);
        // 白字写在白纸上要看得见，写在底色上就是白的。
        assert!(look("97").color[0] < 170);
        assert_eq!(look("97;41").color, [235, 235, 235, 255]);
        assert_eq!(look("7").back, Some([0, 0, 0, 255]));
        assert_eq!(look("7").color, [255; 4]);
    }

    /// 分开读和接着读，结果一样。
    #[test]
    fn pens_add_up() {
        let mut one = Pen::default();
        read("\u{1b}[1;31ma", 4, &mut one);
        let mut two = Pen::default();
        read("\u{1b}[39mb", 4, &mut two);
        let mut both = Pen::default();
        read("\u{1b}[1;31ma\u{1b}[39mb", 4, &mut both);
        assert_eq!(one.then(two), both);
    }
}
