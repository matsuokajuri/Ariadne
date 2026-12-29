//! Gmsh 的 `.msh`：2 版和 4 版，文本和二进制。

use std::collections::HashMap;

use super::{Field, Model, Shape, real};

/// 一种单元：几维、几个节点。
fn kind(t: u64) -> Option<(u8, usize)> {
    Some(match t {
        1 => (1, 2),
        2 => (2, 3),
        3 => (2, 4),
        4 => (3, 4),
        5 => (3, 8),
        6 => (3, 6),
        7 => (3, 5),
        8 => (1, 3),
        9 => (2, 6),
        10 => (2, 9),
        11 => (3, 10),
        12 => (3, 27),
        13 => (3, 18),
        14 => (3, 14),
        15 => (0, 1),
        16 => (2, 8),
        17 => (3, 20),
        18 => (3, 15),
        19 => (3, 13),
        20 => (2, 9),
        21 => (2, 10),
        22 => (2, 12),
        23 => (2, 15),
        24 => (2, 15),
        25 => (2, 21),
        26 => (1, 4),
        27 => (1, 5),
        28 => (1, 6),
        29 => (3, 20),
        30 => (3, 35),
        31 => (3, 56),
        36 => (2, 16),
        37 => (2, 25),
        38 => (2, 36),
        92 => (3, 64),
        93 => (3, 125),
        _ => return None,
    })
}

/// 阶数高的，角上的节点写在最前面。
fn shape(t: u64) -> Option<Shape> {
    Some(match t {
        15 => Shape::Dot,
        1 | 8 | 26..=28 => Shape::Line,
        2 | 9 | 20..=25 => Shape::Tri,
        3 | 10 | 16 | 36..=38 => Shape::Quad,
        4 | 11 | 29..=31 => Shape::Tet,
        5 | 12 | 17 | 92 | 93 => Shape::Hex,
        6 | 13 | 18 => Shape::Wedge,
        7 | 14 | 19 => Shape::Pyramid,
        _ => return None,
    })
}

struct Cur<'a> {
    b: &'a [u8],
    at: usize,
    binary: bool,
    /// 数是高位在前的。
    big: bool,
    /// 4 版里 `size_t` 有几个字节。
    wide: usize,
}

impl<'a> Cur<'a> {
    fn line(&mut self) -> Option<&'a str> {
        let rest = self.b.get(self.at..).filter(|r| !r.is_empty())?;
        let n = memchr::memchr(b'\n', rest).unwrap_or(rest.len());
        self.at += (n + 1).min(rest.len());
        Some(std::str::from_utf8(&rest[..n]).unwrap_or("").trim())
    }

    fn word(&mut self) -> Option<&'a str> {
        let rest = self.b.get(self.at..)?;
        let from = rest.iter().position(|c| !c.is_ascii_whitespace())?;
        let n = rest[from..].iter().position(u8::is_ascii_whitespace);
        let n = n.unwrap_or(rest.len() - from);
        self.at += from + n;
        std::str::from_utf8(&rest[from..from + n]).ok()
    }

    fn raw<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut own: [u8; N] = self.b.get(self.at..self.at + N)?.try_into().ok()?;
        self.at += N;
        if self.big {
            own.reverse();
        }
        Some(own)
    }

    fn int(&mut self) -> Option<i64> {
        match self.binary {
            true => Some(i64::from(i32::from_le_bytes(self.raw()?))),
            false => self.word()?.parse().ok(),
        }
    }

    fn size(&mut self) -> Option<u64> {
        match (self.binary, self.wide) {
            (true, 4) => Some(u64::from(u32::from_le_bytes(self.raw()?))),
            (true, _) => Some(u64::from_le_bytes(self.raw()?)),
            _ => self.word()?.parse().ok(),
        }
    }

    fn double(&mut self) -> Option<f64> {
        match self.binary {
            true => Some(f64::from_le_bytes(self.raw()?)),
            false => real(self.word()?),
        }
    }

    fn point(&mut self) -> Option<[f64; 3]> {
        Some([self.double()?, self.double()?, self.double()?])
    }

    /// 一共 `n` 个，每个至少占一个字节：写得比文件还多的不对。
    fn fits(&self, n: u64) -> Option<u64> {
        (n <= (self.b.len() - self.at.min(self.b.len())) as u64).then_some(n)
    }
}

pub fn read(b: &[u8]) -> Option<Model> {
    let mut c = Cur {
        b,
        at: 0,
        binary: false,
        big: false,
        wide: 8,
    };
    let mut m = Model {
        from: "Gmsh",
        ..Model::default()
    };
    let mut version = 2.2;
    let mut binary = false;
    // 实体组的名字；4 版里每个几何体属于哪一组。
    let mut names: HashMap<(i64, i64), String> = HashMap::new();
    let mut bodies: HashMap<(i64, i64), i64> = HashMap::new();
    while let Some(l) = c.line() {
        c.binary = false;
        match l {
            "$MeshFormat" => {
                let head: Vec<f64> = c.line()?.split_whitespace().filter_map(real).collect();
                version = *head.first()?;
                binary = head.get(1) == Some(&1.0);
                c.wide = if head.get(2) == Some(&4.0) { 4 } else { 8 };
                if binary {
                    c.binary = true;
                    c.big = c.int()? != 1;
                }
                if !(2.0..5.0).contains(&version) {
                    return None;
                }
            }
            "$PhysicalNames" => {
                let n: usize = c.line()?.parse().ok()?;
                for _ in 0..n {
                    let l = c.line()?;
                    let name = l.split('"').nth(1).unwrap_or("").to_owned();
                    let mut w = l.split_whitespace().map(str::parse::<i64>);
                    if let (Some(Ok(d)), Some(Ok(t))) = (w.next(), w.next()) {
                        names.insert((d, t), name);
                    }
                }
            }
            "$Entities" => {
                c.binary = binary;
                entities(&mut c, version, &mut bodies)?;
            }
            "$Nodes" => {
                c.binary = binary;
                nodes(&mut c, version, &mut m)?;
            }
            "$Elements" => {
                c.binary = binary;
                elements(&mut c, version, &mut m, &names, &bodies)?;
            }
            // 只显示第一份结果。
            "$NodeData" if m.field.is_none() => {
                c.binary = binary;
                m.field = data(&mut c, &m);
            }
            _ => {}
        }
    }
    Some(m)
}

fn entities(c: &mut Cur, version: f64, all: &mut HashMap<(i64, i64), i64>) -> Option<()> {
    let count = [c.size()?, c.size()?, c.size()?, c.size()?];
    for (dim, n) in count.into_iter().enumerate() {
        for _ in 0..c.fits(n)? {
            let tag = c.int()?;
            // 点只写一个位置，别的写两个角；4.0 版里点也写两个。
            let corners = if dim == 0 && version > 4.05 { 3 } else { 6 };
            for _ in 0..corners {
                c.double()?;
            }
            let own = c.size()?;
            for i in 0..c.fits(own)? {
                let p = c.int()?;
                if i == 0 {
                    all.insert((dim as i64, tag), p.abs());
                }
            }
            if dim > 0 {
                let edges = c.size()?;
                for _ in 0..c.fits(edges)? {
                    c.int()?;
                }
            }
        }
    }
    Some(())
}

fn nodes(c: &mut Cur, version: f64, m: &mut Model) -> Option<()> {
    if version < 4.0 {
        let n: u64 = match c.binary {
            true => c.line()?.parse().ok()?,
            false => c.size()?,
        };
        for _ in 0..c.fits(n)? {
            let id = c.int()? as u64;
            let at = c.point()?;
            m.node(id, at);
        }
        return Some(());
    }
    let old = version < 4.05;
    let blocks = c.size()?;
    for _ in 0..if old { 1 } else { 3 } {
        c.size()?;
    }
    for _ in 0..c.fits(blocks)? {
        let (dim, _tag, given) = (c.int()?, c.int()?, c.int()?);
        // 4.0 版先写几何体再写几维，不影响后面。
        let n = c.size()?;
        let n = c.fits(n)?;
        if old {
            for _ in 0..n {
                let id = c.int()? as u64;
                let at = c.point()?;
                m.node(id, at);
            }
            continue;
        }
        let ids: Vec<u64> = (0..n).map(|_| c.size()).collect::<Option<_>>()?;
        for id in ids {
            let at = c.point()?;
            m.node(id, at);
            for _ in 0..if given != 0 { dim } else { 0 } {
                c.double()?;
            }
        }
    }
    Some(())
}

fn elements(
    c: &mut Cur,
    version: f64,
    m: &mut Model,
    names: &HashMap<(i64, i64), String>,
    bodies: &HashMap<(i64, i64), i64>,
) -> Option<()> {
    let named = |m: &mut Model, dim: u8, physical: i64, body: i64| {
        let own = names
            .get(&(i64::from(dim), physical))
            .filter(|n| !n.is_empty());
        let mark = ["P", "L", "S", "V"][dim as usize & 3];
        let name = match own {
            Some(n) => n.clone(),
            None if physical > 0 => format!("{mark} {physical}"),
            None => format!("{mark} ({body})"),
        };
        m.group(&name)
    };
    let one = |c: &mut Cur, m: &mut Model, t: u64, group: u32, old: bool| {
        let (_, n) = kind(t)?;
        let mut at = [0u64; 8];
        for i in 0..n {
            let v = if old { c.int()? as u64 } else { c.size()? };
            if let Some(slot) = at.get_mut(i) {
                *slot = v;
            }
        }
        m.cell(shape(t)?, group, &at);
        Some(())
    };
    if version < 4.0 {
        let n: u64 = match c.binary {
            true => c.line()?.parse().ok()?,
            false => c.size()?,
        };
        let mut left = c.fits(n)?;
        while left > 0 {
            // 二进制的一段段写，每段的种类一样；文本的每个单元自己写。
            let (t, count, tags) = match c.binary {
                true => (c.int()?, c.int()?, c.int()?),
                false => {
                    c.int()?;
                    (c.int()?, 1, c.int()?)
                }
            };
            for _ in 0..count.clamp(1, left as i64) {
                if c.binary {
                    c.int()?;
                }
                let mut own = [0; 2];
                for i in 0..tags {
                    let v = c.int()?;
                    if let Some(slot) = own.get_mut(i as usize) {
                        *slot = v;
                    }
                }
                let (dim, _) = kind(t as u64)?;
                let g = named(m, dim, own[0], own[1]);
                one(c, m, t as u64, g, true)?;
                left -= 1;
            }
        }
        return Some(());
    }
    let old = version < 4.05;
    let blocks = c.size()?;
    for _ in 0..if old { 1 } else { 3 } {
        c.size()?;
    }
    for _ in 0..c.fits(blocks)? {
        let (a, b, t) = (c.int()?, c.int()?, c.int()? as u64);
        // 4.0 版先写几何体再写几维。
        let (dim, tag) = if old { (b, a) } else { (a, b) };
        let n = c.size()?;
        let physical = bodies.get(&(dim, tag)).copied().unwrap_or(0);
        let g = named(m, dim.clamp(0, 3) as u8, physical, tag);
        for _ in 0..c.fits(n)? {
            if old {
                c.int()?;
            } else {
                c.size()?;
            }
            one(c, m, t, g, old)?;
        }
    }
    Some(())
}

/// 节点上的结果；向量取长度，张量取第一个数。
fn data(c: &mut Cur, m: &Model) -> Option<Field> {
    let count = |c: &mut Cur| c.line()?.parse::<usize>().ok().filter(|n| *n < 1000);
    let mut name = String::new();
    for i in 0..count(c)? {
        let l = c.line()?.trim_matches('"');
        if i == 0 {
            name = l.to_owned();
        }
    }
    for _ in 0..count(c)? {
        c.line()?;
    }
    let mut ints = Vec::new();
    for _ in 0..count(c)? {
        ints.push(c.line()?.parse::<i64>().ok()?);
    }
    let parts = (*ints.get(1)?).clamp(1, 9) as usize;
    let n = (*ints.get(2)?).max(0) as u64;
    let mut values = vec![f32::NAN; m.points.len()];
    for _ in 0..c.fits(n)? {
        let id = c.int()? as u64;
        let mut own = [0.0; 9];
        for v in own.iter_mut().take(parts) {
            *v = c.double()?;
        }
        let v = match parts {
            3 => own[..3].iter().map(|v| v * v).sum::<f64>().sqrt(),
            _ => own[0],
        };
        if let Some(i) = m.ids.get(&id) {
            values[*i as usize] = v as f32;
        }
    }
    Some(Field { name, values })
}
