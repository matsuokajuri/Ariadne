//! `.TS` 和 `.TE` 之间的表格。

use super::{Man, style};

/// 一格怎样排。
#[derive(Clone, Debug, PartialEq)]
struct Spec {
    /// l、r、c、n、a；s 并到左边，^ 并到上面，- 是一条线。
    kind: char,
    font: u8,
}

struct Cell {
    html: String,
    kind: char,
    across: usize,
    down: usize,
}

impl Man<'_, '_, '_> {
    pub(super) fn table(&mut self, lines: &[String]) {
        let mut l = lines.iter().map(String::as_str).peekable();
        let mut tab = '\t';
        // 头一行可以是整张表的选项，用分号收尾。
        if l.peek().is_some_and(|l| l.trim_end().ends_with(';')) {
            let own = l.next().unwrap_or("");
            if let Some((_, t)) = own.split_once("tab") {
                tab = t.trim_start().chars().nth(1).unwrap_or('\t');
            }
        }
        let mut format = formats(&mut l);
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        // 这一组格式用了几行。
        let mut used = 0;
        while let Some(line) = l.next() {
            if line.starts_with(".T&") {
                format = formats(&mut l);
                used = 0;
                continue;
            }
            // 别的命令不是数据；一整行的线不单占一行。
            if line.starts_with('.') && line.len() > 1 && !line.starts_with(".\\") {
                continue;
            }
            if matches!(line.trim(), "_" | "=") || line.trim().is_empty() {
                continue;
            }
            while format.get(used).is_some_and(|f| ruled(f)) && used + 1 < format.len() {
                used += 1;
            }
            let own = format.get(used.min(format.len().saturating_sub(1)));
            let own = own.cloned().unwrap_or_default();
            used += 1;
            let cells = self.cells(line, tab, &mut l);
            self.row(&own, cells, &mut rows);
        }
        let head = format_head(&rows);
        let mut out = String::from("<table>");
        for (i, row) in rows.iter().enumerate() {
            out.push_str("<tr>");
            let tag = if i < head { "th" } else { "td" };
            for c in row.iter().filter(|c| c.kind != '^') {
                let mut attrs = String::new();
                if c.across > 1 {
                    attrs.push_str(&format!(" colspan=\"{}\"", c.across));
                }
                if c.down > 1 {
                    attrs.push_str(&format!(" rowspan=\"{}\"", c.down));
                }
                match c.kind {
                    'r' | 'n' => attrs.push_str(" style=\"text-align:right\""),
                    'c' => attrs.push_str(" style=\"text-align:center\""),
                    _ => {}
                }
                out.push_str(&format!("<{tag}{attrs}>{}</{tag}>", c.html));
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</table>\n");
        if !rows.is_empty() {
            self.body().push_str(&out);
        }
    }

    /// 一行数据拆成格子；`T{` 到 `T}` 之间的几行是一格。
    fn cells<'l>(
        &mut self,
        line: &str,
        tab: char,
        more: &mut impl Iterator<Item = &'l str>,
    ) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = Vec::new();
        let mut line = line.to_owned();
        loop {
            let mut again = None;
            for part in line.split(tab) {
                if part.trim_end() != "T{" {
                    out.push(vec![part.to_owned()]);
                    continue;
                }
                let mut block = Vec::new();
                for l in more.by_ref() {
                    if let Some(rest) = l.strip_prefix("T}") {
                        again = rest.strip_prefix(tab).map(str::to_owned);
                        break;
                    }
                    block.push(l.to_owned());
                }
                block.push(String::new());
                out.push(block);
                break;
            }
            match again {
                Some(l) => line = l,
                None => return out,
            }
        }
    }

    fn row(&mut self, format: &[Spec], cells: Vec<Vec<String>>, rows: &mut Vec<Vec<Cell>>) {
        let mut row: Vec<Cell> = Vec::new();
        let mut cells = cells.into_iter();
        let mut col = 0;
        let mut at = 0;
        loop {
            let spec = format.get(at).cloned();
            at += 1;
            let kind = spec.as_ref().map_or('l', |s| s.kind);
            if kind == 's' {
                // 并到左边一格，不占数据。
                if let Some(last) = row.last_mut() {
                    last.across += 1;
                }
                // 有的还是给它留了一个空的。
                col += 1;
                continue;
            }
            let Some(own) = cells.next() else {
                if spec.is_none() {
                    break;
                }
                row.push(Cell {
                    html: String::new(),
                    kind,
                    across: 1,
                    down: 1,
                });
                col += 1;
                continue;
            };
            let up = kind == '^' || own.len() == 1 && own[0].trim() == "\\^";
            if up && above(rows, col) {
                row.push(Cell {
                    html: String::new(),
                    kind: '^',
                    across: 1,
                    down: 1,
                });
                col += 1;
                continue;
            }
            let rule = own.len() == 1 && matches!(own[0].trim(), "_" | "=" | "\\_");
            let html = if rule || kind == '-' {
                String::new()
            } else {
                let old = self.pen;
                self.pen.font = spec.as_ref().map_or(0, |s| s.font);
                let html = self.cell(own);
                self.pen = old;
                html
            };
            row.push(Cell {
                html,
                kind,
                across: 1,
                down: 1,
            });
            col += 1;
        }
        rows.push(row);
    }

    fn cell(&mut self, own: Vec<String>) -> String {
        let font = self.pen.font;
        if let [only] = own.as_slice() {
            let mut ink = Vec::new();
            let mut pen = super::Pen {
                font,
                last: font,
                ..super::Pen::default()
            };
            self.roff.ink(only.trim(), &mut pen, &mut ink);
            return self.html(&ink);
        }
        self.apart_from(own)
    }
}

/// 上面一行同一列的那一格多占一行。
fn above(rows: &mut [Vec<Cell>], col: usize) -> bool {
    for row in rows.iter_mut().rev() {
        let mut at = 0;
        let own = row.iter_mut().find(|c| {
            let here = (at..at + c.across).contains(&col);
            at += c.across;
            here
        });
        match own {
            Some(c) if c.kind == '^' => {}
            Some(c) => {
                c.down += 1;
                return true;
            }
            None => return false,
        }
    }
    false
}

/// 全是粗体的头几行当表头。
fn format_head(rows: &[Vec<Cell>]) -> usize {
    let bold =
        |c: &Cell| c.html.is_empty() || c.html.starts_with("<b>") && c.html.ends_with("</b>");
    let full = |r: &&Vec<Cell>| r.iter().all(bold) && r.iter().any(|c| !c.html.is_empty());
    let n = rows.iter().take_while(full).count();
    if n < rows.len() { n } else { 0 }
}

fn ruled(f: &[Spec]) -> bool {
    !f.is_empty() && f.iter().all(|s| s.kind == '-')
}

/// 每一行的格式，到句号为止。
fn formats<'l>(l: &mut impl Iterator<Item = &'l str>) -> Vec<Vec<Spec>> {
    let mut out = Vec::new();
    for line in l.by_ref() {
        let line = line.trim_end();
        let (line, last) = match line.strip_suffix('.') {
            Some(l) => (l, true),
            None => (line, false),
        };
        for part in line.split(',') {
            let row = specs(part);
            if !row.is_empty() {
                out.push(row);
            }
        }
        if last {
            break;
        }
    }
    out
}

fn specs(s: &str) -> Vec<Spec> {
    let mut out: Vec<Spec> = Vec::new();
    let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        let low = x.to_ascii_lowercase();
        match low {
            'l' | 'r' | 'c' | 'n' | 'a' | 's' | '^' => out.push(Spec { kind: low, font: 0 }),
            '_' | '=' | '-' => out.push(Spec { kind: '-', font: 0 }),
            'b' | 'i' => {
                let own = if low == 'b' { style::BOLD } else { style::LEAN };
                if let Some(l) = out.last_mut() {
                    l.font |= own;
                }
            }
            'f' => {
                let mut name = String::new();
                match c.next() {
                    Some('(') => name.extend(c.by_ref().take_while(|c| *c != ')')),
                    Some(a) => {
                        name.push(a);
                        name.extend(c.next_if(|c| c.is_ascii_uppercase()));
                    }
                    None => {}
                }
                if let Some(l) = out.last_mut() {
                    let mut pen = super::Pen::default();
                    pen.pick(&name);
                    l.font = pen.font;
                }
            }
            'w' | 'p' | 'v' | 'm' => {
                if c.next_if_eq(&'(').is_some() {
                    while c.next().is_some_and(|c| c != ')') {}
                } else {
                    while c
                        .next_if(|c| c.is_ascii_digit() || "+-".contains(*c))
                        .is_some()
                    {}
                }
            }
            _ => {}
        }
    }
    out
}
