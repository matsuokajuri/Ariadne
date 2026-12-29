//! 从单元取出外表面，写成 VTK；流体的 Fluent 网格本来就是一个个面。

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use super::{Cell, Field, Model, Shape, facts};
use crate::facts::Facts;

/// 单元的面不多于这些时，描出每条边。
const EDGED: usize = 120_000;
/// 边的颜色。
const EDGE: [u8; 4] = [38, 42, 50, 255];
/// 分组的颜色。
const SHADES: [[u8; 3]; 14] = [
    [120, 162, 204],
    [226, 160, 96],
    [128, 186, 130],
    [208, 120, 122],
    [160, 142, 200],
    [178, 150, 128],
    [218, 158, 200],
    [160, 164, 170],
    [200, 198, 112],
    [110, 190, 200],
    [90, 128, 176],
    [190, 120, 70],
    [88, 146, 96],
    [150, 90, 130],
];
/// 由低到高：matplotlib 的 viridis，九个点。
const RAMP: [[u8; 3]; 9] = [
    [68, 1, 84],
    [71, 44, 122],
    [59, 81, 139],
    [44, 113, 142],
    [33, 144, 141],
    [39, 173, 129],
    [92, 200, 99],
    [170, 220, 50],
    [253, 231, 37],
];

const TET: &[&[usize]] = &[&[0, 1, 3], &[1, 2, 3], &[2, 0, 3], &[0, 2, 1]];
const PYRAMID: &[&[usize]] = &[
    &[0, 3, 2, 1],
    &[0, 1, 4],
    &[1, 2, 4],
    &[2, 3, 4],
    &[3, 0, 4],
];
const WEDGE: &[&[usize]] = &[
    &[0, 1, 2],
    &[3, 5, 4],
    &[0, 3, 4, 1],
    &[1, 4, 5, 2],
    &[2, 5, 3, 0],
];
const HEX: &[&[usize]] = &[
    &[0, 4, 7, 3],
    &[1, 2, 6, 5],
    &[0, 1, 5, 4],
    &[3, 7, 6, 2],
    &[0, 3, 2, 1],
    &[4, 5, 6, 7],
];

/// 一个面：三个或四个角（三个时最后一个重复），属于哪一组。
struct Face {
    at: [u32; 4],
    group: u32,
}

impl Face {
    fn corners(&self) -> &[u32] {
        &self.at[..if self.at[2] == self.at[3] { 3 } else { 4 }]
    }
}

fn key(at: &[u32]) -> [u32; 4] {
    let mut k = [at[0], at[1], at[2], at[at.len() - 1]];
    k.sort_unstable();
    k
}

/// 退化的（几个角是同一个节点）去掉重复的角；不成面的没有。
fn face(all: &[u32], group: u32) -> Option<Face> {
    let mut own: Vec<u32> = Vec::with_capacity(4);
    for a in all {
        if !own.contains(a) {
            own.push(*a);
        }
    }
    (own.len() >= 3).then(|| Face {
        at: [own[0], own[1], own[2], own[own.len() - 1]],
        group,
    })
}

/// 外面看得见的面。
fn outside(cells: &[Cell]) -> Vec<Face> {
    let mut seen: HashMap<[u32; 4], (u32, Face)> = HashMap::new();
    let mut order = Vec::new();
    for c in cells.iter().filter(|c| c.shape.solid()) {
        let faces = match c.shape {
            Shape::Tet => TET,
            Shape::Pyramid => PYRAMID,
            Shape::Wedge => WEDGE,
            _ => HEX,
        };
        for f in faces {
            let mut at = [0; 4];
            f.iter().zip(&mut at).for_each(|(i, a)| *a = c.at[*i]);
            let Some(f) = face(&at[..f.len()], c.group) else {
                continue;
            };
            let k = key(f.corners());
            match seen.entry(k) {
                Entry::Occupied(mut e) => e.get_mut().0 += 1,
                Entry::Vacant(e) => {
                    e.insert((1, f));
                    order.push(k);
                }
            }
        }
    }
    let solid = !order.is_empty();
    let mut all: Vec<Face> = Vec::new();
    for c in cells
        .iter()
        .filter(|c| matches!(c.shape, Shape::Tri | Shape::Quad))
    {
        let Some(f) = face(&c.at[..c.shape.corners()], c.group) else {
            continue;
        };
        // 贴在实体表面上的面单元（边界条件的分组）代替那个面；夹在两块实体中间的看不见。
        if solid && let Some((n, _)) = seen.get(&key(f.corners())) {
            if *n > 1 {
                continue;
            }
            seen.remove(&key(f.corners()));
        }
        all.push(f);
    }
    all.extend(order.iter().filter_map(|k| match seen.remove(k) {
        Some((1, f)) => Some(f),
        _ => None,
    }));
    all
}

fn shade(group: u32) -> [u8; 4] {
    let [r, g, b] = SHADES[group as usize % SHADES.len()];
    [r, g, b, 255]
}

fn ramp(t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0) * (RAMP.len() - 1) as f32;
    let i = (t as usize).min(RAMP.len() - 2);
    let part = t - i as f32;
    let mix = |k: usize| {
        let (a, b) = (f32::from(RAMP[i][k]), f32::from(RAMP[i + 1][k]));
        (a + (b - a) * part).round() as u8
    };
    [mix(0), mix(1), mix(2), 255]
}

fn spread(f: &Field) -> Option<(f32, f32)> {
    let all = f.values.iter().filter(|v| v.is_finite());
    let (lo, hi) = all.fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
    (lo <= hi).then_some((lo, hi))
}

/// 要写的点、单元、颜色：每个点一种，或者每个单元一种。
#[derive(Default)]
struct Out {
    points: Vec<u8>,
    count: u32,
    cells: Vec<u8>,
    ints: usize,
    types: Vec<u8>,
    colours: Vec<u8>,
}

impl Out {
    fn point(&mut self, p: [f64; 3], off: [f64; 3]) -> u32 {
        for (v, o) in p.iter().zip(off) {
            self.points.extend(((v - o) as f32).to_be_bytes());
        }
        self.count += 1;
        self.count - 1
    }

    fn cell(&mut self, kind: u32, at: &[u32]) {
        self.cells.extend((at.len() as u32).to_be_bytes());
        at.iter().for_each(|a| self.cells.extend(a.to_be_bytes()));
        self.ints += at.len() + 1;
        self.types.extend(kind.to_be_bytes());
    }
}

/// 写成 VTK，和文件的说明；没有东西可画的没有。
pub fn written(m: &Model) -> Option<(Vec<u8>, Facts)> {
    let faces = outside(&m.cells);
    let lines: Vec<&Cell> = (m.cells.iter())
        .filter(|c| c.shape == Shape::Line)
        .collect();
    let bare = faces.is_empty() && lines.is_empty();
    let dots: Vec<u32> = match bare {
        // 只有节点的：把点画出来。
        true => (0..m.points.len() as u32).collect(),
        false => Vec::new(),
    };
    if bare && dots.len() < 2 {
        return None;
    }
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    let used = (faces.iter().flat_map(|f| f.corners()))
        .chain(lines.iter().flat_map(|c| &c.at[..2]))
        .chain(&dots);
    for i in used {
        for (k, v) in m.points[*i as usize].iter().enumerate() {
            lo[k] = lo[k].min(*v);
            hi[k] = hi[k].max(*v);
        }
    }
    let size = [0, 1, 2].map(|k| hi[k] - lo[k]);
    // 离原点太远的挪回来，不然单精度的坐标会抖。
    let far = (0..3).any(|k| lo[k].abs().max(hi[k].abs()) > 1000.0 * size[k].max(1.0));
    let off = if far {
        [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0)
    } else {
        [0.0; 3]
    };
    let range = m.field.as_ref().and_then(spread);
    // 有结果的按结果上色，每个点一种颜色；不然按分组，每个面一种。
    let field = m.field.as_ref().zip(range).filter(|(_, r)| r.0 < r.1);
    let groups = {
        let mut all: Vec<u32> = faces.iter().map(|f| f.group).collect();
        all.extend(lines.iter().map(|c| c.group));
        all.sort_unstable();
        all.dedup();
        all.len()
    };
    let tint = |g: u32| {
        if groups > 1 {
            shade(g)
        } else {
            [186, 198, 212, 255]
        }
    };
    let mut o = Out::default();
    let mut place = vec![u32::MAX; m.points.len()];
    let mut colour_at = |o: &mut Out, i: u32| {
        let i = i as usize;
        if place[i] == u32::MAX {
            place[i] = o.point(m.points[i], off);
            if let Some((f, (lo, hi))) = field {
                let v = f.values.get(i).copied().unwrap_or(f32::NAN);
                let c = if v.is_finite() {
                    ramp((v - lo) / (hi - lo))
                } else {
                    [150, 150, 150, 255]
                };
                o.colours.extend(c);
            }
        }
        place[i]
    };
    for f in &faces {
        let at: Vec<u32> = f.corners().iter().map(|i| colour_at(&mut o, *i)).collect();
        o.cell(if at.len() == 3 { 5 } else { 9 }, &at);
        if field.is_none() {
            o.colours.extend(tint(f.group));
        }
    }
    for l in &lines {
        let at = [colour_at(&mut o, l.at[0]), colour_at(&mut o, l.at[1])];
        o.cell(3, &at);
        if field.is_none() {
            o.colours.extend(tint(l.group));
        }
    }
    for d in &dots {
        let at = colour_at(&mut o, *d);
        o.cell(1, &[at]);
        if field.is_none() {
            o.colours.extend(tint(0));
        }
    }
    if faces.len() <= EDGED {
        edges(m, &faces, off, field.is_some(), &mut o);
    }
    let title: String = m
        .title
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    let mut b = format!(
        "# vtk DataFile Version 3.0\n{title}\nBINARY\nDATASET UNSTRUCTURED_GRID\nPOINTS {} float\n",
        o.count
    )
    .into_bytes();
    b.append(&mut o.points);
    let n = o.types.len() / 4;
    b.extend(format!("\nCELLS {n} {}\n", n + o.ints - n).bytes());
    b.append(&mut o.cells);
    b.extend(format!("\nCELL_TYPES {n}\n").bytes());
    b.append(&mut o.types);
    match field {
        Some(_) => b.extend(format!("\nPOINT_DATA {}\n", o.count).bytes()),
        None => b.extend(format!("\nCELL_DATA {n}\n").bytes()),
    }
    b.extend(b"COLOR_SCALARS colour 4\n");
    b.append(&mut o.colours);
    b.push(b'\n');
    Some((b, facts(m, size, range)))
}

/// 每条边一段线，连得上的连成一条。
fn edges(m: &Model, faces: &[Face], off: [f64; 3], each: bool, o: &mut Out) {
    let mut all: Vec<[u32; 2]> = Vec::with_capacity(faces.len() * 2);
    for f in faces {
        let c = f.corners();
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            all.push([a.min(b), a.max(b)]);
        }
    }
    all.sort_unstable();
    all.dedup();
    // 按结果上色时颜色跟着点走，边要用自己的点。
    let mut own: HashMap<u32, u32> = HashMap::new();
    for e in all {
        let at = e.map(|i| {
            *own.entry(i).or_insert_with(|| {
                if each {
                    o.colours.extend(EDGE);
                }
                o.point(m.points[i as usize], off)
            })
        });
        o.cell(3, &at);
        if !each {
            o.colours.extend(EDGE);
        }
    }
}

/// Fluent 的 `.msh`：`(号 (十六进制的头) (数据))` 一节接一节。`None`：看不懂，或者是二进制的。
pub fn fluent(b: &[u8]) -> Option<Model> {
    let mut m = Model {
        from: "Fluent",
        ..Model::default()
    };
    let mut dim = 3;
    let mut zones: HashMap<u64, String> = HashMap::new();
    let mut faces: Vec<(u64, Shape, [u64; 4])> = Vec::new();
    let mut at = 0;
    while let Some(n) = b[at..].iter().position(|c| *c == b'(') {
        at += n + 1;
        let end = close(b, at)?;
        let own = &b[at..end];
        at = end + 1;
        let digits = own.iter().take_while(|c| c.is_ascii_digit()).count();
        let id: u32 = std::str::from_utf8(&own[..digits])
            .ok()?
            .parse()
            .unwrap_or(0);
        let rest = own[digits..].trim_ascii();
        match id {
            2 => dim = if rest.starts_with(b"2") { 2 } else { 3 },
            // 二进制的点和面。
            2010 | 3010 | 2013 | 3013 => return None,
            10 => {
                let (head, data) = two(rest)?;
                let Some(data) = data.filter(|_| head.first() != Some(&0)) else {
                    continue;
                };
                let words = std::str::from_utf8(data).ok()?.split_ascii_whitespace();
                let all: Vec<f64> = words.map(super::real).collect::<Option<_>>()?;
                let (chunk, first) = (if head.get(4) == Some(&2) { 2 } else { dim }, *head.get(1)?);
                for (i, p) in all.chunks_exact(chunk).enumerate() {
                    m.node(
                        first + i as u64,
                        [p[0], p[1], p.get(2).copied().unwrap_or(0.0)],
                    );
                }
            }
            13 => {
                let (head, data) = two(rest)?;
                let Some(data) = data.filter(|_| head.first() != Some(&0)) else {
                    continue;
                };
                let kind = head.get(4).copied().unwrap_or(0);
                for l in std::str::from_utf8(data).ok()?.lines() {
                    let hex = |w: &str| u64::from_str_radix(w, 16).ok();
                    let v: Vec<u64> = l.split_ascii_whitespace().map(hex).collect::<Option<_>>()?;
                    // 混在一起的，每行先写有几个点；末尾两个是两边的单元。
                    let v = if matches!(kind, 0 | 5) {
                        v.get(1..).unwrap_or(&[])
                    } else {
                        &v[..]
                    };
                    let Some((points, sides)) = v.split_last_chunk::<2>() else {
                        continue;
                    };
                    // 三维里两边都有单元的在内部，看不见。
                    if points.len() > 2 && !sides.contains(&0) {
                        continue;
                    }
                    let mut p = [0; 4];
                    p.iter_mut().zip(points).for_each(|(a, b)| *a = *b);
                    let shape = match points.len() {
                        2 => Shape::Line,
                        3 => Shape::Tri,
                        4 => Shape::Quad,
                        _ => {
                            // 多边形的面拆成三角。
                            for i in 1..points.len().saturating_sub(1) {
                                let t = [points[0], points[i], points[i + 1], 0];
                                faces.push((head[0], Shape::Tri, t));
                            }
                            continue;
                        }
                    };
                    faces.push((head[0], shape, p));
                }
            }
            39 | 45 => {
                let inner = rest.strip_prefix(b"(")?;
                let inner = String::from_utf8_lossy(&inner[..close(inner, 0)?]).into_owned();
                let mut w = inner.split_whitespace();
                if let (Some(id), Some(kind)) = (w.next().and_then(|i| i.parse().ok()), w.next()) {
                    zones.insert(id, w.next().unwrap_or(kind).to_owned());
                }
            }
            _ => {}
        }
    }
    for (zone, shape, p) in faces {
        let name = zones
            .get(&zone)
            .cloned()
            .unwrap_or_else(|| format!("#{zone}"));
        let g = m.group(&name);
        m.cell(shape, g, &p);
    }
    Some(m)
}

/// 从 `at` 起，配对的右括号在哪里；引号里的不算。
fn close(b: &[u8], at: usize) -> Option<usize> {
    let mut depth = 0;
    let mut quoted = false;
    for (i, c) in b.iter().enumerate().skip(at) {
        match c {
            b'"' => quoted = !quoted,
            b'(' if !quoted => depth += 1,
            b')' if !quoted && depth == 0 => return Some(i),
            b')' if !quoted => depth -= 1,
            _ => {}
        }
    }
    None
}

/// `(头)(数据)`：头里是十六进制的数；数据可以没有。
fn two(b: &[u8]) -> Option<(Vec<u64>, Option<&[u8]>)> {
    let inner = b.strip_prefix(b"(")?;
    let end = close(inner, 0)?;
    let head = std::str::from_utf8(&inner[..end]).ok()?;
    let head = head
        .split_ascii_whitespace()
        .map(|w| u64::from_str_radix(w, 16).ok());
    let head: Vec<u64> = head.collect::<Option<_>>()?;
    let data = inner[end + 1..].trim_ascii_start().strip_prefix(b"(");
    Some((head, data.and_then(|d| Some(&d[..close(d, 0)?]))))
}
