//! LS-DYNA 的 `.k`，ANSYS 的 `.cdb`。

use std::collections::HashMap;

use super::{DEEPEST, Model, Shape, Side, real};

/// 一行按每格几个字切开；写了逗号的按逗号。
fn cut<'a>(l: &'a str, widths: &[usize]) -> Vec<&'a str> {
    if l.contains(',') {
        return l.split(',').map(str::trim).collect();
    }
    let mut out = Vec::new();
    let mut at = 0;
    for w in widths {
        if at >= l.len() {
            break;
        }
        out.push(l.get(at..(at + w).min(l.len())).unwrap_or("").trim());
        at += w;
    }
    out
}

/// 六面体里重复的角说明它其实是别的形状。
fn solid(at: &[u64]) -> (Shape, Vec<u64>) {
    let a = |i: usize| at.get(i).copied().unwrap_or(0);
    let same = |i: usize, j: usize| a(i) == a(j) || a(j) == 0;
    if at.len() <= 4 || same(3, 4) && same(3, 5) && same(3, 6) && same(3, 7) {
        return (Shape::Tet, at[..at.len().min(4)].to_vec());
    }
    // ANSYS 的四面体：第三、四个角一样，上面四个一样。
    if same(2, 3) && same(4, 5) && same(4, 6) && same(4, 7) {
        return (Shape::Tet, vec![a(0), a(1), a(2), a(4)]);
    }
    if same(4, 5) && same(4, 6) && same(4, 7) {
        return (Shape::Pyramid, at[..5].to_vec());
    }
    if at.len() == 6 {
        return (Shape::Wedge, at.to_vec());
    }
    // ANSYS 的楔形。
    if same(2, 3) && same(6, 7) {
        return (Shape::Wedge, vec![a(0), a(1), a(2), a(4), a(5), a(6)]);
    }
    // LS-DYNA 的：n5 = n6、n7 = n8，三角形在两头。
    if same(4, 5) && same(6, 7) {
        return (Shape::Wedge, vec![a(0), a(1), a(4), a(3), a(2), a(6)]);
    }
    (Shape::Hex, at.to_vec())
}

fn plate(at: &[u64]) -> (Shape, Vec<u64>) {
    let four = at.len() >= 4 && at[3] != 0 && at[3] != at[2];
    match four {
        true => (Shape::Quad, at[..4].to_vec()),
        false => (Shape::Tri, at[..at.len().min(3)].to_vec()),
    }
}

#[derive(Default)]
struct Deck {
    cells: Vec<(Shape, u64, Vec<u64>)>,
    names: HashMap<u64, String>,
}

pub fn dyna(text: &str, side: &mut Side) -> Option<Model> {
    let mut m = Model {
        from: "LS-DYNA",
        ..Model::default()
    };
    let mut d = Deck::default();
    d.lines(text, side, &mut m, 0);
    for (shape, part, at) in &d.cells {
        let name = d
            .names
            .get(part)
            .cloned()
            .unwrap_or_else(|| format!("PART {part}"));
        let g = m.group(&name);
        m.cell(*shape, g, at);
    }
    Some(m)
}

impl Deck {
    fn lines(&mut self, text: &str, side: &mut Side, m: &mut Model, depth: usize) {
        let mut all = text.lines().filter(|l| !l.starts_with('$')).peekable();
        while let Some(l) = all.next() {
            let Some(word) = l.strip_prefix('*') else {
                continue;
            };
            let word = word.trim().to_ascii_uppercase();
            // 关键字后面带加号的，每格 20 个字。
            let long = word.ends_with('+');
            let word = word.trim_end_matches(['+', '-', ' ', '%']).to_owned();
            let mut own = Vec::new();
            while let Some(l) = all.next_if(|l| !l.starts_with('*')) {
                own.push(l);
            }
            let ints = if long { [20; 10] } else { [8; 10] };
            let whole = |l: &str| -> Vec<u64> {
                let own = cut(l, &ints);
                own.iter().map(|v| v.parse().unwrap_or(0)).collect()
            };
            match word.as_str() {
                "TITLE" => m.title = own.first().copied().unwrap_or("").trim().to_owned(),
                "NODE" => {
                    let w = if long {
                        [20, 20, 20, 20]
                    } else {
                        [8, 16, 16, 16]
                    };
                    for l in own {
                        let f = cut(l, &w);
                        let Some(Ok(id)) = f.first().map(|v| v.parse()) else {
                            continue;
                        };
                        let at = |i: usize| f.get(i).and_then(|v| real(v)).unwrap_or(0.0);
                        m.node(id, [at(1), at(2), at(3)]);
                    }
                }
                "PART" => {
                    // 名字一行，数据一行。
                    let own: Vec<&str> = own
                        .iter()
                        .copied()
                        .filter(|l| !l.trim().is_empty())
                        .collect();
                    for p in own.chunks(2) {
                        let Some(id) = p.get(1).and_then(|l| {
                            cut(l, &[if long { 20 } else { 10 }])
                                .first()
                                .copied()?
                                .parse()
                                .ok()
                        }) else {
                            continue;
                        };
                        self.names.insert(id, p[0].trim().to_owned());
                    }
                }
                w if w.starts_with("ELEMENT_SHELL") => {
                    // 带厚度、偏移的，每个单元后面多一两行小数。
                    let extra = usize::from(
                        w.contains("THICKNESS") || w.contains("BETA") || w.contains("MCID"),
                    ) + usize::from(w.contains("OFFSET"));
                    for l in own.iter().step_by(1 + extra) {
                        let v = whole(l);
                        if let Some(at) = v.get(2..).filter(|a| a.len() >= 3) {
                            let (s, at) = plate(at);
                            self.cells.push((s, v[1], at));
                        }
                    }
                }
                w if w.starts_with("ELEMENT_SOLID") => self.solids(&own, &whole),
                w if w.starts_with("ELEMENT_TSHELL") => {
                    for v in own.iter().map(|l| whole(l)) {
                        if let Some(at) = v.get(2..10) {
                            let (s, at) = solid(at);
                            self.cells.push((s, v[1], at));
                        }
                    }
                }
                w if w == "ELEMENT_BEAM" || w == "ELEMENT_DISCRETE" => {
                    for v in own.iter().map(|l| whole(l)) {
                        if let Some(at) = v.get(2..4) {
                            self.cells.push((Shape::Line, v[1], at.to_vec()));
                        }
                    }
                }
                w if w.starts_with("INCLUDE") => {
                    if w != "INCLUDE" {
                        m.strange("*INCLUDE_TRANSFORM");
                        continue;
                    }
                    for name in own.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
                        match side.read(name).filter(|_| depth < DEEPEST) {
                            Some(text) => self.lines(&text, side, m, depth + 1),
                            None => m.missing.push(name.to_owned()),
                        }
                    }
                }
                "END" => return,
                _ => {}
            }
        }
    }

    /// 新的写法两行：编号一行，节点一行；旧的写在一行里。
    fn solids(&mut self, own: &[&str], whole: &dyn Fn(&str) -> Vec<u64>) {
        let mut i = 0;
        while i < own.len() {
            let v = whole(own[i]);
            let filled = v.iter().filter(|n| **n != 0).count();
            let (part, at) = if filled <= 2 {
                i += 1;
                let at = own.get(i).map(|l| whole(l)).unwrap_or_default();
                (v.get(1).copied().unwrap_or(0), at)
            } else {
                (v[1], v.get(2..).unwrap_or(&[]).to_vec())
            };
            i += 1;
            if at.len() >= 4 {
                let (s, at) = solid(&at[..at.len().min(8)]);
                self.cells.push((s, part, at));
            }
        }
    }
}

/// `(3i9,6e21.13e3)`：几个整数每个多宽，几个小数每个多宽。
fn widths(l: &str) -> Option<(usize, usize, usize)> {
    let l = l.trim().trim_matches(['(', ')']).to_ascii_lowercase();
    let mut ints = (0, 0);
    let mut reals = 0;
    for part in l.split(',') {
        if let Some((n, w)) = part.split_once('i') {
            ints = (n.trim().parse().unwrap_or(1), w.trim().parse().ok()?);
        } else if let Some((_, w)) = part.split_once(['e', 'g', 'f']) {
            reals = w.split('.').next()?.trim().parse().ok()?;
        }
    }
    (ints.1 > 0 && ints.0 < 100 && ints.1 < 100).then_some((ints.0, ints.1, reals))
}

pub fn ansys(text: &str) -> Option<Model> {
    let mut m = Model {
        from: "ANSYS",
        ..Model::default()
    };
    // 第几种单元是几号：181 是壳，185 是实体。
    let mut kinds: HashMap<u64, u64> = HashMap::new();
    let mut names: HashMap<u64, String> = HashMap::new();
    let mut cells: Vec<(u64, u64, Vec<u64>)> = Vec::new();
    let mut all = text.lines();
    while let Some(l) = all.next() {
        let word = l
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let f: Vec<&str> = l.split(',').map(str::trim).collect();
        match word.as_str() {
            "/TITLE" => m.title = f.get(1..).unwrap_or(&[]).join(","),
            "ET" => {
                let own = f
                    .get(2)
                    .map_or("", |v| v.trim_start_matches(|c: char| !c.is_ascii_digit()));
                if let (Some(Ok(i)), Ok(k)) = (f.get(1).map(|v| v.parse()), own.parse()) {
                    kinds.insert(i, k);
                }
            }
            "NBLOCK" => {
                let (n, w, r) = widths(all.next()?)?;
                for l in all.by_ref() {
                    let id = l
                        .get(..w)
                        .map(str::trim)
                        .and_then(|v| v.parse::<i64>().ok());
                    let Some(id) = id.filter(|i| *i > 0) else {
                        break;
                    };
                    let at = |i: usize| {
                        let from = n * w + i * r;
                        let own = l.get(from..(from + r).min(l.len()));
                        own.and_then(real).unwrap_or(0.0)
                    };
                    m.node(id as u64, [at(0), at(1), at(2)]);
                }
            }
            "EBLOCK" => {
                let whole = f.get(2).is_some_and(|s| s.eq_ignore_ascii_case("solid"));
                let (n, w, _) = widths(all.next()?)?;
                block(&mut all, whole, (n, w), &mut cells);
            }
            // `CMBLOCK` 之类的组不用；材料的名字没有写。
            "SECBLOCK" | "CMBLOCK" => {}
            "SECTYPE" => {
                if let (Some(Ok(i)), Some(name)) = (f.get(1).map(|v| v.parse()), f.get(4))
                    && !name.is_empty()
                {
                    names.insert(i, (*name).to_owned());
                }
            }
            _ => {}
        }
    }
    for (kind, part, at) in &cells {
        let number = kinds.get(kind).copied().unwrap_or(0);
        let n = at.len();
        let (shape, at) = match number {
            // 没有形状的：质量、接触面、表面效应。
            21 | 169 | 170 | 171..=178 | 151..=156 => continue,
            // 平面和壳。
            28 | 41 | 42 | 43 | 63 | 77 | 55 | 82 | 93 | 181 | 182 | 183 | 223 | 281 => {
                plate(&at[..n.min(4)])
            }
            // 杆、梁、管子、弹簧。
            1 | 3 | 4 | 8 | 10 | 11 | 14 | 16 | 33 | 44 | 180 | 184 | 188 | 189 | 288 | 289
            | 290 => (Shape::Line, at[..n.min(2)].to_vec()),
            // 四面体单独写的。
            72 | 87 | 92 | 187 | 285 | 291 => (Shape::Tet, at[..n.min(4)].to_vec()),
            _ if n <= 2 => (Shape::Line, at.clone()),
            _ if n == 3 => (Shape::Tri, at.clone()),
            _ if n == 4 => plate(at),
            _ => solid(&at[..n.min(8)]),
        };
        let name = names
            .get(part)
            .cloned()
            .unwrap_or_else(|| format!("MAT {part}"));
        let g = m.group(&name);
        m.cell(shape, g, &at);
    }
    Some(m)
}

/// `EBLOCK` 的数据：到 `-1` 为止。
fn block(
    all: &mut std::str::Lines,
    whole: bool,
    (n, w): (usize, usize),
    cells: &mut Vec<(u64, u64, Vec<u64>)>,
) {
    let read = |l: &str| -> Vec<i64> {
        (0..n)
            .map_while(|i| l.get(i * w..((i + 1) * w).min(l.len())))
            .filter_map(|v| v.trim().parse().ok())
            .collect()
    };
    while let Some(l) = all.next() {
        let v = read(l);
        if v.first().is_none_or(|v| *v < 0) {
            break;
        }
        let u = |i: usize| v.get(i).copied().unwrap_or(0).max(0) as u64;
        // 材料、种类、…、节点数、空的、单元号、节点；多出来的写到下一行。
        let (kind, part, mut at) = if whole {
            let count = u(8) as usize;
            let mut at: Vec<u64> = (11..v.len()).map(u).collect();
            while at.len() < count.min(40)
                && let Some(l) = all.next()
            {
                let more = read(l);
                if more.is_empty() {
                    break;
                }
                at.extend(more.iter().map(|v| (*v).max(0) as u64));
            }
            (u(1), u(0), at)
        } else {
            (u(1), u(3), (5..v.len()).map(u).collect())
        };
        if whole {
            at.truncate(u(8) as usize);
        }
        cells.push((kind, part, at));
    }
}
