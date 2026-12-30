//! 表格：`tabular` 和它的各种变化。

use std::fmt::Write;

use super::expand::{brackets, must, skip, word};
use super::{Cursor, Latex, apart, row_end};

struct Cell {
    words: String,
    align: &'static str,
    wide: usize,
    tall: usize,
}

/// 各列怎么对齐：`{|l|c|p{3cm}|*{3}{r}}`。
fn columns(spec: &str, out: &mut Vec<char>, deep: usize) {
    let mut i = 0;
    while let Some(c) = spec[i..].chars().next() {
        i += c.len_utf8();
        let mut arg = || {
            let (a, n) = must(&spec[i..])?;
            i += n;
            Some(a)
        };
        match c {
            'l' | 'c' | 'r' => out.push(c),
            'L' | 'J' => out.push('l'),
            'C' => out.push('c'),
            'R' => out.push('r'),
            'X' | 'S' | 'N' | 'Y' => out.push(if matches!(c, 'S' | 'N') { 'r' } else { 'l' }),
            'p' | 'm' | 'b' | 'P' | 'M' | 'B' | 'D' => {
                arg();
                out.push(if c == 'M' || c == 'P' { 'c' } else { 'l' });
            }
            'w' | 'W' => {
                let own = arg().and_then(|a| a.chars().next()).unwrap_or('l');
                arg();
                out.push(own);
            }
            '@' | '!' | '>' | '<' => {
                arg();
            }
            '*' => {
                let n = arg()
                    .and_then(|n| n.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                let own = arg().unwrap_or("");
                for _ in 0..n.min(200) {
                    if deep < 4 && out.len() < 500 {
                        columns(own, out, deep + 1);
                    }
                }
            }
            '[' => {
                // 数字列的选项。
                let own = brackets(&spec[i - 1..]).map_or(1, |b| b.1);
                i += own - 1;
            }
            _ => {}
        }
    }
}

fn side(c: char) -> &'static str {
    match c {
        'c' => " align=\"center\"",
        'r' => " align=\"right\"",
        _ => "",
    }
}

/// 一行开头的横线、底色这些；还有没有粗线。
fn rules(s: &str) -> (&str, bool) {
    let mut s = s.trim_start();
    let mut ruled = false;
    while s.starts_with('\\') {
        let (name, n) = word(s);
        let args = match name {
            "hline" | "toprule" | "midrule" | "bottomrule" | "specialrule" | "Xhline"
            | "thickhline" | "hdashline" => {
                ruled = true;
                match name {
                    "specialrule" => 3,
                    "Xhline" => 1,
                    _ => 0,
                }
            }
            "cline" | "cmidrule" | "cdashline" | "rowcolor" | "noalign" => 1,
            "addlinespace" | "endhead" | "endfirsthead" | "endfoot" | "endlastfoot"
            | "centering" | "raggedright" | "raggedleft" | "small" | "footnotesize"
            | "scriptsize" | "pagebreak" | "nopagebreak" | "noindent" | "SetCell" => 0,
            _ => break,
        };
        let mut at = n;
        if let Some((_, n)) = brackets(s[at..].trim_start_matches(' ')) {
            at += n + s[at..].len() - s[at..].trim_start_matches(' ').len();
        }
        // `\cmidrule(lr){2-3}`。
        if s[at..].starts_with('(') {
            at += s[at..].find(')').map_or(0, |i| i + 1);
        }
        for _ in 0..args {
            at += must(&s[at..]).map_or(0, |a| a.1);
        }
        s = s[at..].trim_start();
    }
    (s, ruled)
}

impl Latex<'_, '_> {
    pub(super) fn table(&mut self, name: &str, star: bool, own: &mut Cursor) -> String {
        own.opt();
        if star || matches!(name, "tabularx" | "tabulary" | "xltabular") {
            own.arg();
            own.opt();
        }
        if matches!(name, "tabu" | "longtabu") {
            // `tabu to 10cm {…}`。
            own.at += own.rest().find('{').unwrap_or(0);
        }
        let mut cols = Vec::new();
        columns(own.arg(), &mut cols, 0);
        let mut body = own.rest();
        // 跨页的表格：续页的表头、表尾不再写一遍。
        let mut first = "";
        if let Some((a, b)) = body.split_once("\\endfirsthead") {
            (first, body) = (a, b);
            body = body.split_once("\\endhead").map_or(body, |b| b.1);
        }
        let mut foot = "";
        if let Some((a, b)) = body.split_once("\\endfoot") {
            // 没有另写头一页的，表头在 `\endhead` 前面。
            if first.is_empty()
                && let Some((h, _)) = a.split_once("\\endhead")
            {
                first = h;
            }
            body = b;
        }
        if let Some((a, b)) = body.split_once("\\endlastfoot") {
            (foot, body) = (a, b);
        }
        let mut before = String::new();
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        // 头一道中间的横线在第几行后面；前面的是表头。
        let mut head = None;
        for part in [first, body, foot] {
            for row in apart(part, row_end) {
                let (text, ruled) = rules(row);
                if ruled && head.is_none() && !rows.is_empty() {
                    head = Some(rows.len());
                }
                if text.trim().is_empty() {
                    continue;
                }
                if text.trim_start().starts_with("\\caption") {
                    before.push_str(&self.over(text));
                    continue;
                }
                let row = self.row(text, &cols);
                rows.push(row);
            }
        }
        // 跨了几行的格子，下面空着的那几格不要。
        let mut taken: Vec<(usize, usize, usize)> = Vec::new();
        for (r, row) in rows.iter_mut().enumerate() {
            let mut at = 0;
            row.retain(|c| {
                let own = at;
                at += c.wide;
                let under = taken
                    .iter()
                    .any(|(col, from, to)| *col == own && (*from..*to).contains(&r));
                !(under && c.words.is_empty())
            });
            let mut at = 0;
            for c in row.iter() {
                // 前面让出来的几格也占着位置。
                while taken
                    .iter()
                    .any(|(col, from, to)| *col == at && (*from..*to).contains(&r))
                {
                    at += 1;
                }
                if c.tall > 1 {
                    taken.push((at, r + 1, r + c.tall));
                }
                at += c.wide;
            }
        }
        let head = head.filter(|h| *h < rows.len() && *h <= 4).unwrap_or(0);
        let mut out = before;
        out.push_str("<table>\n");
        for (i, row) in rows.iter().enumerate() {
            let tag = if i < head { "th" } else { "td" };
            out.push_str("<tr>");
            for c in row {
                let _ = write!(out, "<{tag}{}", c.align);
                if c.wide > 1 {
                    let _ = write!(out, " colspan=\"{}\"", c.wide);
                }
                if c.tall > 1 {
                    let _ = write!(out, " rowspan=\"{}\"", c.tall);
                }
                let _ = write!(out, ">{}</{tag}>", c.words);
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</table>\n");
        out
    }

    /// 写在跨页表格里面的说明文字。
    fn over(&mut self, text: &str) -> String {
        let old = self.titles.insert("float".into(), "table".into());
        let made = self.blocks(text);
        match old {
            Some(o) => self.titles.insert("float".into(), o),
            None => self.titles.remove("float"),
        };
        made
    }

    fn row(&mut self, text: &str, cols: &[char]) -> Vec<Cell> {
        let mut out: Vec<Cell> = Vec::new();
        let mut at = 0;
        for one in apart(text, |r| r.starts_with('&').then_some(1)) {
            let mut own = one.trim();
            let mut cell = Cell {
                words: String::new(),
                align: side(cols.get(at).copied().unwrap_or('l')),
                wide: 1,
                tall: 1,
            };
            for _ in 0..3 {
                if let Some(r) = own.strip_prefix("\\multicolumn") {
                    let mut c = Cursor { s: r, at: 0 };
                    cell.wide = c.arg().trim().parse::<usize>().unwrap_or(1).clamp(1, 200);
                    let mut spec = Vec::new();
                    columns(c.arg(), &mut spec, 0);
                    cell.align = side(spec.first().copied().unwrap_or('l'));
                    own = c.arg().trim();
                } else if let Some(r) = own.strip_prefix("\\multirow") {
                    let mut c = Cursor { s: r, at: 0 };
                    c.star();
                    c.opt();
                    let n = c.arg().trim().parse::<i32>().unwrap_or(1);
                    c.opt();
                    c.arg();
                    c.opt();
                    cell.tall = n.clamp(1, 500) as usize;
                    own = c.arg().trim();
                } else {
                    let r = own.strip_prefix("\\cellcolor");
                    let Some(r) = r else { break };
                    let mut c = Cursor { s: r, at: 0 };
                    c.opt();
                    c.arg();
                    own = c.rest()[skip(c.rest()).min(c.rest().len())..].trim();
                }
            }
            let made = self.blocks(own);
            super::tight(&made).trim().clone_into(&mut cell.words);
            at += cell.wide;
            out.push(cell);
        }
        out
    }
}
