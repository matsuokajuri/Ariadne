//! 表格和数据透视表的样式：Excel 自带的 144 种，和透视表每一格该套哪几个部位。
//!
//! 自带的样式文件里只写名字，长什么样要自己知道。`looks.txt` 是从 Excel 复制成自定义样式、
//! 存出来的定义压成的：每行是一类样式、从第几号到第几号，后面是各个部位。`x` 是这一号对应的主题色，
//! `w`、`k` 是背景色和文字色，数字是第几个强调色，再后面是深浅的百分比。

use std::collections::HashSet;
use std::ops::Range;

use super::grid::{Area, Dash, Diff, Edge, Fill};
use super::xlsx::Colors;
use super::xml::El;

/// 样式管着的部位，次序就是文件里的编号。
pub const PARTS: [&str; 28] = [
    "wholeTable",
    "headerRow",
    "totalRow",
    "firstColumn",
    "lastColumn",
    "firstRowStripe",
    "secondRowStripe",
    "firstColumnStripe",
    "secondColumnStripe",
    "firstHeaderCell",
    "lastHeaderCell",
    "firstTotalCell",
    "lastTotalCell",
    "firstSubtotalColumn",
    "secondSubtotalColumn",
    "thirdSubtotalColumn",
    "firstSubtotalRow",
    "secondSubtotalRow",
    "thirdSubtotalRow",
    "blankRow",
    "firstColumnSubheading",
    "secondColumnSubheading",
    "thirdColumnSubheading",
    "firstRowSubheading",
    "secondRowSubheading",
    "thirdRowSubheading",
    "pageFieldLabels",
    "pageFieldValues",
];
pub const WHOLE: usize = 0;
pub const HEAD: usize = 1;
pub const TOTAL: usize = 2;
pub const FIRST: usize = 3;
pub const LAST: usize = 4;
pub const ROWS: usize = 5;
pub const COLS: usize = 7;
pub const HEAD_CELLS: usize = 9;
pub const TOTAL_CELLS: usize = 11;
const SUB_COL: usize = 13;
const SUB_ROW: usize = 16;
const BLANK: usize = 19;
const HEAD_COL: usize = 20;
const HEAD_ROW: usize = 23;
const PAGE: usize = 26;

/// 一种样式各个部位的格式。
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub parts: [Diff; 28],
    /// 横条、竖条每条占几行几列，零就是一。
    pub size: [u32; 4],
}

/// 这一格套的部位，各带着自己管的范围。
pub type Worn = Vec<(usize, Area)>;

/// 格子自己的格式排第几，样式里的部位都在它下面。
pub const OWN: u8 = 100;

/// 几个部位都管着一格时谁压住谁：大的压住小的。
pub fn rank(part: usize, pivot: bool) -> u8 {
    const TABLE: [usize; 13] = [0, 7, 8, 5, 6, 4, 3, 2, 1, 9, 10, 11, 12];
    const PIVOT: [usize; 24] = [
        0, 7, 8, 5, 6, 3, 1, 9, 13, 14, 15, 19, 16, 17, 18, 20, 21, 22, 23, 24, 25, 4, 2, 26,
    ];
    let order: &[usize] = if pivot { &PIVOT } else { &TABLE };
    order.iter().position(|p| *p == part).unwrap_or(0) as u8 + 1
}

/// Excel 自带的样式。
pub fn builtin(name: &str, colors: &Colors<'_>) -> Option<Look> {
    let (pivot, rest) = match name.strip_prefix("TableStyle") {
        Some(r) => ("Table", r),
        None => ("Pivot", name.strip_prefix("PivotStyle")?),
    };
    let at = rest.find(|c: char| c.is_ascii_digit())?;
    let n: usize = rest[at..].parse().ok()?;
    let line = include_str!("looks.txt").lines().find_map(|l| {
        let l = l.strip_prefix(pivot)?.strip_prefix(&rest[..at])?;
        let mut w = l.trim_start().splitn(3, ' ');
        let (a, b): (usize, usize) = (w.next()?.parse().ok()?, w.next()?.parse().ok()?);
        (a..=b).contains(&n).then(|| w.next()).flatten()
    })?;
    // 每七种一组：第一种用文字色，后面六种用六个强调色。
    let own = 3 + (n - 1) % 7;
    let color = |s: &str| {
        let (c, tint) = s.split_at(s.len().min(1));
        let c = match c {
            "w" => colors.theme(0),
            "k" => colors.theme(1),
            "x" => colors.theme(own),
            _ => colors.theme(3 + c.parse::<usize>().ok()?),
        };
        Some(c.tinted(tint.parse().unwrap_or(0.0) / 100.0).to_bytes())
    };
    let mut out = Look::default();
    for part in line.split(' ') {
        let (i, list) = part.split_once(':')?;
        let d = out.parts.get_mut(i.parse::<usize>().ok()?)?;
        for t in list.split(',').filter(|t| !t.is_empty()) {
            let (k, v) = t.split_at(1);
            let slot = match k {
                "B" => {
                    d.bold = Some(true);
                    continue;
                }
                "i" => {
                    d.color = color(v);
                    continue;
                }
                "f" => {
                    d.fill = color(v).map(Fill::Solid);
                    continue;
                }
                "l" => &mut d.edges[0],
                "t" => &mut d.edges[1],
                "r" => &mut d.edges[2],
                "b" => &mut d.edges[3],
                "h" => &mut d.inner[0],
                _ => &mut d.inner[1],
            };
            let (weight, v) = v.split_at(1);
            let edge = color(v).map(Edge::thin);
            *slot = match weight {
                "0" => Some(Edge::NONE),
                "2" => edge.map(|e| e.thick(1.5)),
                "3" => edge.map(|e| e.thick(2.25)),
                "=" => edge.map(|e| Edge {
                    dash: Dash::Double,
                    ..e.thick(2.25)
                }),
                _ => edge,
            };
        }
    }
    Some(out)
}

/// 透视表里的一行或一列是什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Data,
    Blank(u32),
    /// 第几级的小计。
    Sub(u32),
    Grand,
}

/// 某一级的行标题。
#[derive(Clone, Debug, Default)]
struct Heading {
    /// 写在第几列。
    col: u32,
    /// 独占一整行；不是就只占自己那一列，往下管到小计。
    wide: bool,
    runs: Vec<Range<u32>>,
}

/// 透视表的结构：哪几行是表头，哪几行是哪一级的标题和小计。
#[derive(Clone, Debug)]
pub struct Pivot {
    /// 表头占几行、行标签占几列。
    head: u32,
    label: u32,
    /// 列标题从第几行起。
    level: u32,
    levels: u32,
    row_heads: bool,
    col_heads: bool,
    row_bands: bool,
    col_bands: bool,
    last: bool,
    rows: Vec<Line>,
    cols: Vec<Line>,
    headings: Vec<Heading>,
    /// 前面有展开按钮的格子：第几行、第几列。
    tucked: HashSet<(u32, u32)>,
    /// 筛选字段：几行，几组。
    pages: (u32, u32),
}

/// 一条里从第几级起换了新的，换了几级，是什么。
fn item(e: &El) -> (u32, u32, Line) {
    let from = e.num("r").unwrap_or(0.0) as u32 + 1;
    let n = e.all("x").count() as u32;
    let line = match e.at("t") {
        None | Some("data") => Line::Data,
        Some("grand") => Line::Grand,
        Some("blank") => Line::Blank(from + n.max(1) - 1),
        Some(_) => Line::Sub(from + n.max(1) - 1),
    };
    (from, n, line)
}

impl Pivot {
    pub fn new(x: &El) -> Option<Pivot> {
        let at = x.kid("location")?;
        let n = |k: &str| at.num(k).unwrap_or(0.0) as u32;
        let info = x.kid("pivotTableStyleInfo");
        let on = |k: &str| info.and_then(|i| i.flag(k)).unwrap_or(false);
        let fields: Vec<&El> = x
            .kid("pivotFields")
            .map_or_else(Vec::new, |f| f.all("pivotField").collect());
        let used = |k: &str| {
            let list = x.kid(k).map_or_else(Vec::new, |f| f.all("field").collect());
            list.into_iter()
                .map(|f: &El| f.num("x").unwrap_or(-2.0) as i32)
                .collect::<Vec<_>>()
        };
        let row_fields = used("rowFields");
        let (head, label, level) = (n("firstDataRow"), n("firstDataCol"), n("firstHeaderRow"));
        let drill = x.flag("showDrill").unwrap_or(true);
        // 后面还有别的字段的才能展开；“数值”那一项不算字段。
        let opens = |list: &[i32], i: usize| drill && list[i + 1..].iter().any(|f| *f >= 0);
        let mut tucked = HashSet::new();
        // 行标签每一级写在第几列，前面有没有按钮。
        let mut labels: Vec<(u32, bool)> = Vec::new();
        let mut headings = Vec::new();
        let mut col = 0;
        for (i, f) in row_fields.iter().enumerate() {
            let f = usize::try_from(*f).ok().and_then(|i| fields.get(i));
            let flag = |own: &str, all: &str| match f {
                Some(f) => f.flag(own).unwrap_or(true),
                None => x.flag(all).unwrap_or(all == "compactData"),
            };
            let wide = flag("outline", "outlineData");
            let compact = wide && flag("compact", "compactData");
            // 挤在一列里的，前面的有按钮，后面的也跟着让开。
            let beside = labels.last().is_some_and(|l| l.0 == col && l.1);
            labels.push((col, opens(&row_fields, i) || beside));
            // 最里面一级不是标题。
            if i + 1 < row_fields.len() {
                headings.push(Heading {
                    col,
                    wide,
                    runs: Vec::new(),
                });
            }
            col += u32::from(!compact);
        }
        let mut rows = Vec::new();
        let mut open: Vec<Option<u32>> = vec![None; headings.len()];
        let items = |k: &str| x.kid(k).map_or_else(Vec::new, |f| f.all("i").collect());
        let end = |open: &mut Vec<Option<u32>>, headings: &mut Vec<Heading>, from: u32, i: u32| {
            for (o, h) in open.iter_mut().zip(headings).skip(from as usize - 1) {
                if let Some(a) = o.take() {
                    h.runs.push(a..i);
                }
            }
        };
        for e in items("rowItems") {
            let i = rows.len() as u32;
            let (from, n, line) = item(e);
            rows.push(line);
            let from = match line {
                Line::Data => from,
                Line::Sub(k) | Line::Blank(k) => k,
                Line::Grand => 1,
            };
            end(&mut open, &mut headings, from.max(1), i);
            if line == Line::Data {
                let own = labels.iter().skip(from as usize - 1).take(n as usize);
                tucked.extend(own.filter(|l| l.1).map(|l| (head + i, l.0)));
                for k in from..from + n {
                    let Some(h) = headings.get_mut(k as usize - 1) else {
                        break;
                    };
                    if h.wide {
                        h.runs.push(i..i + 1);
                    } else {
                        open[k as usize - 1] = Some(i);
                    }
                }
            }
        }
        end(&mut open, &mut headings, 1, rows.len() as u32);
        let col_fields = used("colFields");
        let mut cols = Vec::new();
        for e in items("colItems") {
            let (from, n, line) = item(e);
            if line == Line::Data {
                let own = (from..from + n).filter(|k| {
                    let k = *k as usize - 1;
                    k < col_fields.len() && opens(&col_fields, k)
                });
                tucked.extend(own.map(|k| (level + k - 1, label + cols.len() as u32)));
            }
            cols.push(line);
        }
        Some(Pivot {
            head,
            label,
            level,
            levels: col_fields.len() as u32,
            row_heads: on("showRowHeaders"),
            col_heads: on("showColHeaders"),
            row_bands: on("showRowStripes"),
            col_bands: on("showColStripes"),
            last: on("showLastColumn"),
            rows,
            cols,
            headings,
            tucked,
            pages: (n("rowPageCount"), n("colPageCount")),
        })
    }

    /// 上面的筛选字段各占哪几格。一组两列，组和组之间、和下面的表之间都空一格。
    pub fn pages(&self, a: Area, count: u32, across: bool) -> Vec<Area> {
        let (rows, cols) = self.pages;
        let Some(top) = a.r0.checked_sub(rows + 1).filter(|_| rows > 0) else {
            return Vec::new();
        };
        (0..cols.max(1).min(count))
            .map(|i| {
                let n = if across {
                    (count - i).div_ceil(cols.max(1))
                } else {
                    (count - (i * rows).min(count)).min(rows)
                };
                let c0 = a.c0 + i * 3;
                Area {
                    r0: top,
                    r1: top + n.max(1) - 1,
                    c0,
                    c1: c0 + 1,
                }
            })
            .collect()
    }

    /// 这一格前面有没有展开按钮。
    pub fn tucked(&self, down: u32, right: u32) -> bool {
        self.tucked.contains(&(down, right))
    }

    /// 这一格套哪几个部位。`a` 是整个透视表。
    pub fn wear(&self, look: &Look, a: Area, r: u32, c: u32, out: &mut Worn) {
        let (down, right) = (r - a.r0, c - a.c0);
        let row = down.checked_sub(self.head);
        let col = right.checked_sub(self.label);
        let row_kind = row.and_then(|i| self.rows.get(i as usize)).copied();
        let col_kind = col.and_then(|i| self.cols.get(i as usize)).copied();
        let third = |k: u32| (k.max(1) as usize - 1) % 3;
        let whole_row = Area { r0: r, r1: r, ..a };
        if row_kind == Some(Line::Grand) {
            out.push((TOTAL, whole_row));
        }
        if self.last && col_kind == Some(Line::Grand) {
            out.push((LAST, Area { c0: c, c1: c, ..a }));
        }
        if let (Some(i), true) = (row, self.row_heads) {
            for (k, h) in self.headings.iter().enumerate().rev() {
                let at = a.c0 + h.col;
                if c < at || (!h.wide && c > at) {
                    continue;
                }
                let n = h.runs.partition_point(|x| x.end <= i);
                if let Some(x) = h.runs.get(n).filter(|x| x.contains(&i)) {
                    let top = a.r0 + self.head;
                    let area = Area {
                        r0: top + x.start,
                        r1: top + x.end - 1,
                        c0: at,
                        c1: if h.wide { a.c1 } else { at },
                    };
                    out.push((HEAD_ROW + k % 3, area));
                }
            }
        }
        // 列标题：这一列在哪几级的底下。
        if let (Some(i), None, true) = (col, row, self.col_heads)
            && let Some(k) = (down + 1).checked_sub(self.level).filter(|k| *k > 0)
            && k <= self.levels
        {
            let inside = |l: &Line| match l {
                Line::Data => true,
                Line::Sub(n) | Line::Blank(n) => *n > k,
                Line::Grand => false,
            };
            let i = i as usize;
            if self.cols.get(i).is_some_and(inside) {
                let before = self.cols[..i]
                    .iter()
                    .rev()
                    .take_while(|l| inside(l))
                    .count();
                let after = self.cols[i..].iter().take_while(|l| inside(l)).count();
                let area = Area {
                    c0: c - before as u32,
                    c1: c + after as u32 - 1,
                    ..whole_row
                };
                out.push((HEAD_COL + third(k), area));
            }
        }
        match row_kind {
            Some(Line::Sub(k)) => {
                let h = self.headings.get(k as usize - 1);
                let at = a.c0 + h.map_or(0, |h| h.col);
                if c >= at {
                    out.push((
                        SUB_ROW + third(k),
                        Area {
                            c0: at,
                            ..whole_row
                        },
                    ));
                }
            }
            Some(Line::Blank(_)) => out.push((BLANK, whole_row)),
            _ => {}
        }
        if let Some(Line::Sub(k)) = col_kind {
            let top = a.r0 + (self.level + k).saturating_sub(1);
            if r >= top {
                let area = Area {
                    r0: top,
                    c0: c,
                    c1: c,
                    ..a
                };
                out.push((SUB_COL + third(k), area));
            }
        }
        if row.is_none() && self.col_heads {
            if down == 0 && right == 0 && self.row_heads {
                out.push((HEAD_CELLS, Area { c1: c, ..whole_row }));
            }
            let head = Area {
                r1: a.r0 + self.head - 1,
                ..a
            };
            out.push((HEAD, head));
        }
        if col.is_none() && self.row_heads {
            let first = Area {
                c1: a.c0 + self.label - 1,
                ..a
            };
            out.push((FIRST, first));
        }
        if let (Some(i), true) = (row, self.row_bands) {
            let (k, x) = look.band(ROWS, i, a.r1 - a.r0 - self.head);
            let top = a.r0 + self.head;
            let area = Area {
                r0: top + x.start,
                r1: top + x.end,
                ..a
            };
            out.push((k, area));
        }
        if let (Some(_), Some(i), true) = (row, col, self.col_bands) {
            let (k, x) = look.band(COLS, i, a.c1 - a.c0 - self.label);
            let left = a.c0 + self.label;
            let area = Area {
                r0: a.r0 + self.head,
                c0: left + x.start,
                c1: left + x.end,
                ..a
            };
            out.push((k, area));
        }
        out.push((WHOLE, a));
    }
}

impl Look {
    /// 第 `i` 行（列）在哪一条上：是第几个部位，这一条从哪到哪（两头都算）。
    pub fn band(&self, part: usize, i: u32, last: u32) -> (usize, Range<u32>) {
        let size = |k: usize| self.size[part - ROWS + k].max(1);
        let (a, b) = (size(0), size(1));
        let start = i - i % (a + b);
        if i - start < a {
            (part, start..(start + a - 1).min(last))
        } else {
            (part + 1, start + a..(start + a + b - 1).min(last))
        }
    }

    /// 筛选字段那几格：名字和值两列，借表格的第一列和最后一列来套。
    pub fn page(&self) -> Look {
        let mut out = Look::default();
        out.parts[WHOLE] = self.parts[WHOLE].clone();
        out.parts[FIRST] = self.parts[PAGE].clone();
        out.parts[LAST] = self.parts[PAGE + 1].clone();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::draw::Theme;
    use super::*;

    #[test]
    fn every_builtin_style_reads() {
        let theme = Theme::new(None);
        let colors = Colors {
            theme: &theme,
            palette: Vec::new(),
        };
        for (kind, n) in [
            ("TableStyleLight", 21),
            ("TableStyleMedium", 28),
            ("TableStyleDark", 11),
            ("PivotStyleLight", 28),
            ("PivotStyleMedium", 28),
            ("PivotStyleDark", 28),
        ] {
            for i in 1..=n {
                let l = builtin(&format!("{kind}{i}"), &colors);
                let l = l.unwrap_or_else(|| panic!("{kind}{i}"));
                let head = &l.parts[HEAD];
                assert!(
                    head.fill.is_some() || head.bold.is_some() || head.color.is_some(),
                    "{kind}{i}"
                );
            }
            assert!(builtin(&format!("{kind}{}", n + 1), &colors).is_none());
        }
        let l = builtin("TableStyleMedium2", &colors).unwrap();
        assert_eq!(
            l.parts[HEAD].fill,
            Some(Fill::Solid(colors.theme(4).to_bytes()))
        );
        // 总计行上面是双线。
        assert_eq!(l.parts[TOTAL].edges[1].unwrap().dash, Dash::Double);
        // 写明没有的边框也要留着，它挡住下面整张表的线。
        let l = builtin("PivotStyleMedium15", &colors).unwrap();
        assert_eq!(l.parts[HEAD].inner[1], Some(Edge::NONE));
    }

    #[test]
    fn bands_by_size() {
        let mut l = Look::default();
        l.size[0] = 2;
        assert_eq!(l.band(ROWS, 1, 9), (ROWS, 0..1));
        assert_eq!(l.band(ROWS, 2, 9), (ROWS + 1, 2..2));
        assert_eq!(l.band(ROWS, 3, 3), (ROWS, 3..3));
    }
}
