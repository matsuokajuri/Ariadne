//! 画出来的表格。

use super::columns;

/// 一格：占几行、几列，里面的几行字。
#[derive(Debug, Default, PartialEq)]
pub(super) struct Cell {
    pub down: usize,
    pub across: usize,
    pub lines: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct Grid {
    pub rows: Vec<Vec<Cell>>,
    /// 前几行是表头。
    pub head: usize,
}

/// 一个字占几格，就排几个；多出来的写成 `\0`。
fn spread(l: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(l.len());
    for c in l.chars() {
        out.push(c);
        if columns(c.encode_utf8(&mut [0; 4])) == 2 {
            out.push('\0');
        }
    }
    out
}

fn words(l: &[char]) -> String {
    let s: String = l.iter().filter(|c| **c != '\0').collect();
    s.trim_end().to_owned()
}

/// 用 `+---+` 画的表格；画得不对的返回 `None`。
pub(super) fn boxed(lines: &[&str]) -> Option<Grid> {
    let mut g: Vec<Vec<char>> = lines.iter().map(|l| spread(l)).collect();
    let wide = g.iter().map(Vec::len).max()?;
    let mut head = None;
    for (i, row) in g.iter_mut().enumerate() {
        row.resize(wide, ' ');
        let border = row[0] == '+' && row.contains(&'=');
        if border && row.iter().all(|c| "+= ".contains(*c)) {
            if i > 0 && i + 1 < lines.len() {
                head = Some(i);
            }
            for c in row.iter_mut().filter(|c| **c == '=') {
                *c = '-';
            }
        }
    }
    let (bottom, right) = (g.len() - 1, wide - 1);
    let mut done = vec![0usize; wide];
    let mut corners = std::collections::BTreeSet::from([(0, 0)]);
    let mut found = Vec::new();
    while let Some((top, left)) = corners.pop_first() {
        if top == bottom || left >= right || top < done[left] {
            continue;
        }
        let Some((low, far)) = cell(&g, top, left) else {
            continue;
        };
        for d in &mut done[left..far] {
            *d = low;
        }
        corners.insert((top, far));
        corners.insert((low, left));
        found.push((top, left, low, far));
    }
    if found.is_empty() {
        return None;
    }
    let mut rows: Vec<usize> = found.iter().map(|c| c.0).collect();
    let mut cols: Vec<usize> = found.iter().map(|c| c.1).collect();
    rows.sort_unstable();
    rows.dedup();
    cols.sort_unstable();
    cols.dedup();
    let mut out = Grid {
        head: head.map_or(0, |h| rows.iter().take_while(|r| **r < h).count()),
        ..Grid::default()
    };
    out.rows.resize_with(rows.len(), Vec::new);
    for (top, left, low, far) in found {
        let r = rows.binary_search(&top).ok()?;
        let lines = (top + 1..low)
            .map(|y| words(&g[y][left + 1..far]))
            .collect();
        out.rows[r].push(Cell {
            down: rows.iter().filter(|y| (top..low).contains(*y)).count(),
            across: cols.iter().filter(|x| (left..far).contains(*x)).count(),
            lines,
        });
    }
    Some(out)
}

/// 左上角在这儿的一格，右下角在哪儿。
fn cell(g: &[Vec<char>], top: usize, left: usize) -> Option<(usize, usize)> {
    if g[top][left] != '+' {
        return None;
    }
    for right in left + 1..g[top].len() {
        match g[top][right] {
            '+' => {}
            '-' => continue,
            _ => return None,
        }
        for low in top + 1..g.len() {
            match g[low][right] {
                '+' => {}
                '|' => continue,
                _ => break,
            }
            let under =
                g[low][left] == '+' && g[low][left..right].iter().all(|c| "+-".contains(*c));
            if under && (top..low).all(|y| "+|".contains(g[y][left])) {
                return Some((low, right));
            }
        }
    }
    None
}

/// 只画横线的表格的一条线：每一列从哪儿到哪儿。
pub(super) fn ruled(l: &str, mark: char) -> Option<Vec<(usize, usize)>> {
    let l = l.trim_end();
    if !l.starts_with(mark) || l.chars().any(|c| c != mark && c != ' ') {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 0;
    for part in l.split(' ') {
        if !part.is_empty() {
            out.push((at, at + part.len()));
        }
        at += part.len() + 1;
    }
    Some(out)
}

/// 只画横线的表格：`lines` 从头一条线到最后一条线。
pub(super) fn open(lines: &[&str]) -> Option<Grid> {
    let cols = ruled(lines.first()?, '=')?;
    let mut out = Grid::default();
    for l in &lines[1..lines.len() - 1] {
        if ruled(l, '=').is_some() {
            if out.head == 0 {
                out.head = out.rows.len();
            }
            continue;
        }
        if let Some(runs) = ruled(l, '-').filter(|_| !out.rows.is_empty()) {
            join(out.rows.last_mut()?, &cols, &runs);
            continue;
        }
        let g = spread(l);
        let mut parts = Vec::new();
        for (i, (from, _)) in cols.iter().enumerate() {
            let to = cols.get(i + 1).map_or(g.len(), |c| c.0).min(g.len());
            parts.push(words(g.get(*from..to).unwrap_or(&[])));
        }
        let new = !parts[0].trim().is_empty() || out.rows.is_empty();
        if new {
            let empty = |_| Cell {
                down: 1,
                across: 1,
                lines: Vec::new(),
            };
            out.rows.push(cols.iter().map(empty).collect());
        }
        for (cell, part) in out.rows.last_mut()?.iter_mut().zip(parts) {
            cell.lines.push(part);
        }
    }
    Some(out)
}

/// 下面画着通线的几列并成一格。
fn join(row: &mut Vec<Cell>, cols: &[(usize, usize)], runs: &[(usize, usize)]) {
    if row.len() != cols.len() {
        return;
    }
    let old = std::mem::take(row);
    let mut last = usize::MAX;
    for (cell, col) in old.into_iter().zip(cols) {
        let run = runs.iter().position(|r| (r.0..r.1).contains(&col.0));
        let run = run.unwrap_or(usize::MAX);
        match row.last_mut().filter(|_| run == last && run != usize::MAX) {
            Some(prev) => {
                prev.across += 1;
                for (a, b) in prev.lines.iter_mut().zip(cell.lines) {
                    let gap = if a.is_empty() || b.is_empty() {
                        ""
                    } else {
                        " "
                    };
                    *a = format!("{a}{gap}{b}");
                }
            }
            None => row.push(cell),
        }
        last = run;
    }
}

/// 逗号分开的一张表；引号里可以有逗号和换行。
pub(super) fn commas(text: &str, by: char, quote: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let (mut inside, mut quoted) = (false, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if inside {
            if c == quote && chars.peek() == Some(&quote) {
                chars.next();
                cell.push(quote);
            } else if c == quote {
                inside = false;
            } else {
                cell.push(c);
            }
        } else if c == quote && cell.trim().is_empty() {
            cell.clear();
            (inside, quoted) = (true, true);
        } else if c == by {
            row.push(kept(&mut cell, &mut quoted));
        } else if c == '\n' {
            if !(row.is_empty() && cell.trim().is_empty()) {
                row.push(kept(&mut cell, &mut quoted));
                rows.push(std::mem::take(&mut row));
            }
        } else if !quoted {
            cell.push(c);
        }
    }
    if !(row.is_empty() && cell.trim().is_empty()) {
        row.push(kept(&mut cell, &mut quoted));
        rows.push(row);
    }
    rows
}

fn kept(cell: &mut String, quoted: &mut bool) -> String {
    let own = std::mem::take(cell);
    match std::mem::take(quoted) {
        true => own,
        false => own.trim().to_owned(),
    }
}
