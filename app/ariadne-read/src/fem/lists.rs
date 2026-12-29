//! 一段段列表写成的网格：I-deas 的 `.unv`，SU2 的 `.su2`，Medit 的 `.mesh`。

use std::collections::HashMap;

use super::{Model, Shape, real};

/// I-deas 的单元种类：形状，和角上的节点排在第几个；二次的单元角和边中点交替着写。
fn descriptor(id: u64) -> Option<(Shape, &'static [usize])> {
    Some(match id {
        11 | 21 | 22 | 23 | 121 | 122 | 136 | 141 => (Shape::Line, &[0, 1]),
        24 | 31 | 32 => (Shape::Line, &[0, 2]),
        41 | 51 | 61 | 71 | 74 | 81 | 91 => (Shape::Tri, &[0, 1, 2]),
        42 | 52 | 62 | 72 | 82 | 92 => (Shape::Tri, &[0, 2, 4]),
        44 | 54 | 64 | 84 | 94 => (Shape::Quad, &[0, 1, 2, 3]),
        45 | 55 | 65 | 75 | 85 | 95 => (Shape::Quad, &[0, 2, 4, 6]),
        111 => (Shape::Tet, &[0, 1, 2, 3]),
        118 => (Shape::Tet, &[0, 2, 4, 9]),
        112 => (Shape::Wedge, &[0, 1, 2, 3, 4, 5]),
        113 => (Shape::Wedge, &[0, 2, 4, 9, 11, 13]),
        115 => (Shape::Hex, &[0, 1, 2, 3, 4, 5, 6, 7]),
        116 => (Shape::Hex, &[0, 2, 4, 6, 12, 14, 16, 18]),
        _ => return None,
    })
}

pub fn unv(text: &str) -> Option<Model> {
    let mut m = Model {
        from: "I-deas",
        ..Model::default()
    };
    let mut cells: Vec<(u64, Shape, u64, Vec<u64>)> = Vec::new();
    // 单元在哪一组；一个单元在几组里的，算后面的。
    let mut sets: HashMap<u64, String> = HashMap::new();
    let ints =
        |l: &str| -> Vec<u64> { l.split_whitespace().map_while(|v| v.parse().ok()).collect() };
    let mut all = text.lines();
    while let Some(l) = all.next() {
        if l.trim() != "-1" {
            continue;
        }
        let Some(id) = all.next() else { break };
        let own: Vec<&str> = all.by_ref().take_while(|l| l.trim() != "-1").collect();
        let mut own = own.into_iter();
        match id.split_whitespace().next().unwrap_or("") {
            "2411" | "781" => {
                while let (Some(head), Some(at)) = (own.next(), own.next()) {
                    let p: Vec<f64> = at.split_whitespace().map_while(real).collect();
                    let (Some(id), [x, y, z, ..]) = (ints(head).first().copied(), &p[..]) else {
                        return None;
                    };
                    m.node(id, [*x, *y, *z]);
                }
            }
            "15" => {
                for l in own {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    let (Some(Ok(id)), Some(p)) = (f.first().map(|v| v.parse()), f.get(4..7))
                    else {
                        return None;
                    };
                    let p = p.iter().map(|v| real(v).unwrap_or(0.0));
                    let p: Vec<f64> = p.collect();
                    m.node(id, [p[0], p[1], p[2]]);
                }
            }
            kind @ ("2412" | "780") => {
                while let Some(head) = own.next() {
                    let h = ints(head);
                    let (id, what, count) = match (kind, &h[..]) {
                        ("2412", [id, what, _, _, _, count, ..]) => (*id, *what, *count),
                        ("780", [id, what, _, _, _, _, _, count, ..]) => (*id, *what, *count),
                        _ => return None,
                    };
                    let Some((shape, corners)) = descriptor(what) else {
                        m.strange(&format!("FE {what}"));
                        for _ in 0..count.div_ceil(8) {
                            own.next();
                        }
                        continue;
                    };
                    // 梁多一行方向。
                    if (21..=24).contains(&what) || matches!(what, 11 if count > 2) {
                        own.next();
                    }
                    let mut at = Vec::new();
                    while (at.len() as u64) < count {
                        let more = own.next().map(ints).unwrap_or_default();
                        if more.is_empty() {
                            break;
                        }
                        at.extend(more);
                    }
                    let at: Vec<u64> = corners.iter().filter_map(|i| at.get(*i).copied()).collect();
                    let part = if kind == "2412" { h[2] } else { h[3] };
                    cells.push((id, shape, part, at));
                }
            }
            // 各个版本的组：头一行末尾是有几个，然后是名字，再每行写两个。
            "2429" | "2430" | "2432" | "2435" | "2452" | "2467" | "2477" => {
                while let (Some(head), Some(name)) = (own.next(), own.next()) {
                    let count = ints(head).last().copied().unwrap_or(0);
                    for _ in 0..count.div_ceil(2) {
                        let v = own.next().map(ints).unwrap_or_default();
                        for e in v.chunks(4).filter(|e| e.len() > 1 && e[0] == 8) {
                            sets.insert(e[1], name.trim().to_owned());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for (id, shape, part, at) in cells {
        let name = sets.get(&id).cloned().unwrap_or_else(|| part.to_string());
        let g = m.group(&name);
        m.cell(shape, g, &at);
    }
    Some(m)
}

/// VTK 的编号。
fn vtk(id: u64) -> Option<Shape> {
    Some(match id {
        3 => Shape::Line,
        5 => Shape::Tri,
        9 => Shape::Quad,
        10 => Shape::Tet,
        12 => Shape::Hex,
        13 => Shape::Wedge,
        14 => Shape::Pyramid,
        _ => return None,
    })
}

pub fn su2(text: &str) -> Option<Model> {
    let mut m = Model {
        from: "SU2",
        ..Model::default()
    };
    let mut dim = 3;
    let mut cells: Vec<(Shape, String, Vec<u64>)> = Vec::new();
    let mut mark = String::new();
    let mut all = text
        .lines()
        .map(|l| l.split('%').next().unwrap_or("").trim());
    let mut zone = 0;
    while let Some(l) = all.next() {
        let Some((key, value)) = l.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let count = || {
            value
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<usize>().ok())
        };
        match key.trim() {
            "NDIME" => dim = count()?,
            // 几块分别编号的网格：只认第一块，编号会撞上。
            "IZONE" => {
                zone += 1;
                if zone > 1 {
                    m.strange("IZONE");
                    break;
                }
            }
            "MARKER_TAG" => value.clone_into(&mut mark),
            "NPOIN" => {
                for i in 0..count()? {
                    let v: Vec<f64> = all.next()?.split_whitespace().map_while(real).collect();
                    let id = v.get(dim).map_or(i as u64, |v| *v as u64);
                    let at = |k: usize| {
                        if k < dim {
                            v.get(k).copied().unwrap_or(0.0)
                        } else {
                            0.0
                        }
                    };
                    m.node(id, [at(0), at(1), at(2)]);
                }
            }
            k @ ("NELEM" | "MARKER_ELEMS") => {
                let group = if k == "NELEM" { "" } else { mark.as_str() };
                for _ in 0..count()? {
                    let l = all.next()?;
                    let v: Vec<u64> = l.split_whitespace().map_while(|v| v.parse().ok()).collect();
                    let Some(shape) = v.first().and_then(|k| vtk(*k)) else {
                        m.strange(l.split_whitespace().next().unwrap_or(""));
                        continue;
                    };
                    let at = v.get(1..=shape.corners())?.to_vec();
                    cells.push((shape, group.to_owned(), at));
                }
            }
            _ => {}
        }
    }
    for (shape, name, at) in cells {
        let g = m.group(&name);
        m.cell(shape, g, &at);
    }
    Some(m)
}

pub fn medit(text: &str) -> Option<Model> {
    let mut m = Model {
        from: "Medit",
        ..Model::default()
    };
    let mut dim = 3;
    let lines = text.lines().map(|l| l.split('#').next().unwrap_or(""));
    let mut all = lines.flat_map(str::split_whitespace);
    while let Some(w) = all.next() {
        let shape = match w {
            "Dimension" => {
                dim = all.next()?.parse().ok().filter(|d| (2..=3).contains(d))?;
                continue;
            }
            "Vertices" => {
                let n: u64 = all.next()?.parse().ok()?;
                for id in 1..=n {
                    let mut p = [0.0; 3];
                    for v in p.iter_mut().take(dim) {
                        *v = real(all.next()?)?;
                    }
                    all.next()?;
                    m.node(id, p);
                }
                continue;
            }
            "End" => break,
            "Edges" => Shape::Line,
            "Triangles" => Shape::Tri,
            "Quadrilaterals" => Shape::Quad,
            "Tetrahedra" => Shape::Tet,
            "Pyramids" => Shape::Pyramid,
            "Prisms" => Shape::Wedge,
            "Hexahedra" => Shape::Hex,
            _ => continue,
        };
        let n: u64 = all.next()?.parse().ok()?;
        for _ in 0..n {
            let mut at = Vec::with_capacity(8);
            for _ in 0..shape.corners() {
                at.push(all.next()?.parse().ok()?);
            }
            let g = m.group(all.next()?);
            m.cell(shape, g, &at);
        }
    }
    Some(m)
}
