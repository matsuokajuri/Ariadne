//! 只写着单个配体（化学成分字典）和粗粒化模型的 mmCIF：里面没有一般结构的那张原子表。

use specular_decode::specular_mol::CHAIN_PALETTE;
use specular_mesh::{Bounds, Material, Mesh, Part, Up};

use super::{Bond, num, sdf};

/// 一张表：每列的名字（不带前面的类别），一行一行的值。
struct Sheet<'a> {
    heads: Vec<&'a str>,
    rows: Vec<Vec<&'a str>>,
}

impl<'a> Sheet<'a> {
    fn at(&self, name: &str) -> Option<usize> {
        self.heads.iter().position(|h| h.eq_ignore_ascii_case(name))
    }

    fn each(&self, name: &str) -> impl Iterator<Item = &'a str> {
        let at = self.at(name);
        let get = move |r: &Vec<&'a str>| at.and_then(|i| r.get(i).copied()).unwrap_or("?");
        self.rows.iter().map(get)
    }
}

/// 一个个词；`true`：是值，不是名字和关键字。
fn words(text: &str) -> impl Iterator<Item = (&str, bool)> {
    let mut rest = text;
    let mut fresh = true;
    std::iter::from_fn(move || {
        loop {
            let cut = rest.trim_start();
            fresh |= rest[..rest.len() - cut.len()].contains('\n');
            rest = cut;
            let first = rest.chars().next()?;
            if first == '#' {
                rest = rest.find('\n').map_or("", |n| &rest[n..]);
                continue;
            }
            // 分号打头的一行，直到下一个分号打头的一行。
            if first == ';' && fresh {
                let end = rest[1..].find("\n;").map(|n| n + 1);
                let own = &rest[1..end.unwrap_or(rest.len())];
                rest = end.map_or("", |n| &rest[n + 2..]);
                fresh = false;
                return Some((own, true));
            }
            fresh = false;
            if matches!(first, '\'' | '"') {
                let ends = |i: &usize| {
                    let next = rest[i + 1..].chars().next();
                    next.is_none_or(char::is_whitespace)
                };
                let end = rest.match_indices(first).map(|m| m.0).skip(1).find(ends);
                let own = &rest[1..end.unwrap_or(rest.len())];
                rest = end.map_or("", |n| &rest[n + 1..]);
                return Some((own, true));
            }
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let (own, more) = rest.split_at(end);
            rest = more;
            let low = own.get(..5).unwrap_or(own).to_ascii_lowercase();
            let named = own.starts_with('_') || matches!(&*low, "data_" | "loop_" | "save_");
            return Some((own, !named));
        }
    })
}

/// 某一类的表；只有一行的，不用 `loop_` 也行。
fn sheet<'a>(text: &'a str, kind: &str) -> Option<Sheet<'a>> {
    // 表多半在后面，前面那些不用一个词一个词地看。
    let first = text.find(kind)?;
    let from = text[..first].rfind("loop_").unwrap_or(first);
    let between = text[from..first].trim_start_matches("loop_");
    let from = if between.trim().is_empty() {
        from
    } else {
        first
    };
    let mut out = Sheet {
        heads: Vec::new(),
        rows: Vec::new(),
    };
    let mut row = Vec::new();
    let mut many = false;
    for (w, value) in words(&text[from..]) {
        if value && many {
            row.push(w);
            if row.len() == out.heads.len().max(1) {
                out.rows.push(std::mem::take(&mut row));
            }
        } else if value {
            row.push(w);
        } else if let Some(name) = w.strip_prefix(kind) {
            if many && !out.rows.is_empty() {
                break;
            }
            out.heads.push(name);
        } else if w == "loop_" && out.heads.is_empty() {
            many = true;
        } else {
            break;
        }
    }
    if !many && row.len() == out.heads.len() {
        out.rows.push(row);
    }
    (!out.rows.is_empty()).then_some(out)
}

/// 化学成分字典里的一项：原子和键都写着。
pub fn component(text: &str) -> Option<String> {
    let t = sheet(text, "_chem_comp_atom.")?;
    // 先用理想的坐标，缺了的才用从晶体里来的；两种不混在一起。
    let place = |names: [&str; 3]| -> Option<Vec<[f64; 3]>> {
        let [x, y, z] = names.map(|n| t.each(n).map(num).collect::<Option<Vec<f64>>>());
        let (x, y, z) = (x?, y?, z?);
        let all = x.into_iter().zip(y).zip(z);
        Some(all.map(|((x, y), z)| [x, y, z]).collect())
    };
    let ideal = place([
        "pdbx_model_Cartn_x_ideal",
        "pdbx_model_Cartn_y_ideal",
        "pdbx_model_Cartn_z_ideal",
    ]);
    let at = ideal.or_else(|| place(["model_Cartn_x", "model_Cartn_y", "model_Cartn_z"]))?;
    // 一份字典里有很多项的，只看第一项。
    let first = t.each("comp_id").next()?;
    let count = t.each("comp_id").take_while(|c| *c == first).count();
    let mut names = std::collections::HashMap::new();
    let mut atoms = Vec::new();
    let own = t.each("type_symbol").zip(t.each("charge"));
    for (((what, charge), name), at) in own.zip(t.each("atom_id")).zip(at).take(count) {
        names.insert(name, atoms.len() + 1);
        // 元素全写成大写的。
        let (a, b) = what.split_at_checked(1).unwrap_or((what, ""));
        let what = format!("{a}{}", b.to_ascii_lowercase());
        atoms.push((what, at, num(charge).unwrap_or(0.0) as i32));
    }
    let mut bonds: Vec<Bond> = Vec::new();
    if let Some(t) = sheet(text, "_chem_comp_bond.") {
        let own = t.each("atom_id_1").zip(t.each("atom_id_2"));
        let own = own.zip(t.each("value_order")).zip(t.each("comp_id"));
        for (((a, b), order), of) in own {
            let (Some(a), Some(b)) = (names.get(a), names.get(b)) else {
                continue;
            };
            let order = match &*order.to_ascii_uppercase() {
                "DOUB" => 2,
                "TRIP" => 3,
                "AROM" | "DELO" => 4,
                _ => 1,
            };
            if of == first {
                bonds.push((order, *a, *b));
            }
        }
    }
    let title = sheet(text, "_chem_comp.").and_then(|t| t.each("name").next());
    let title = title.filter(|t| !matches!(*t, "?" | ".")).unwrap_or(first);
    (count > 0).then(|| sdf(title, &atoms, &bonds))
}

/// 粗粒化的模型：一段残基合成一个球。一条链一种颜色。
pub fn coarse(text: &str) -> Option<Mesh> {
    const MOST: usize = 200_000;
    let t = sheet(text, "_ihm_sphere_obj_site.")?;
    let first = t.each("model_id").next()?;
    let axis = |n: &str| t.each(n).map(num).collect::<Vec<Option<f64>>>();
    let [x, y, z, r] = ["Cartn_x", "Cartn_y", "Cartn_z", "object_radius"].map(axis);
    type Ball = ([f32; 3], f32);
    let mut chains: Vec<(&str, Vec<Ball>)> = Vec::new();
    let mut count = 0;
    for (i, (model, chain)) in t.each("model_id").zip(t.each("asym_id")).enumerate() {
        let (Some(x), Some(y), Some(z), Some(r)) = (x[i], y[i], z[i], r[i]) else {
            continue;
        };
        if model != first || r <= 0.0 || count == MOST {
            continue;
        }
        count += 1;
        let ball = ([x, y, z].map(|v| v as f32), r as f32);
        match chains.iter_mut().find(|c| c.0 == chain) {
            Some(c) => c.1.push(ball),
            None => chains.push((chain, vec![ball])),
        }
    }
    let rings: usize = match count {
        0 => return None,
        1..=500 => 16,
        501..=5000 => 10,
        5001..=50_000 => 6,
        _ => 4,
    };
    let (unit, faces) = ball(rings);
    let mut m = Mesh {
        up: Up::Y,
        bounds: Bounds::EMPTY,
        file_normals: true,
        ..Mesh::default()
    };
    for (i, (name, balls)) in chains.iter().enumerate() {
        let from = m.indices.len() / 3;
        for (at, r) in balls {
            let base = m.positions.len() as u32;
            for n in &unit {
                let p = [0, 1, 2].map(|k| at[k] + n[k] * r);
                m.bounds.add(p);
                m.positions.push(p);
                m.normals.push(*n);
            }
            m.indices.extend(faces.iter().map(|f| base + f));
        }
        let [r, g, b, _] = CHAIN_PALETTE[i % CHAIN_PALETTE.len()];
        let linear = |v: u8| (f32::from(v) / 255.0).powf(2.2);
        m.materials.push(Material {
            name: (*name).to_owned(),
            base_color: [linear(r), linear(g), linear(b), 1.0],
            ..Material::default()
        });
        m.parts.push(Part {
            first: from as u32,
            count: (m.indices.len() / 3 - from) as u32,
            material: Some(i as u32),
        });
    }
    Some(m)
}

/// 半径是一的球：从上到下 `rings` 圈。
fn ball(rings: usize) -> (Vec<[f32; 3]>, Vec<u32>) {
    let round = rings * 2;
    let mut at = vec![[0.0, 1.0, 0.0]];
    for i in 1..rings {
        let (s, c) = (std::f32::consts::PI * i as f32 / rings as f32).sin_cos();
        for j in 0..round {
            let (x, z) = (std::f32::consts::TAU * j as f32 / round as f32).sin_cos();
            at.push([s * x, c, s * z]);
        }
    }
    at.push([0.0, -1.0, 0.0]);
    let last = at.len() as u32 - 1;
    let spot = |i: usize, j: usize| (1 + (i - 1) * round + j % round) as u32;
    let mut faces = Vec::new();
    for j in 0..round {
        faces.extend([0, spot(1, j), spot(1, j + 1)]);
        for i in 1..rings - 1 {
            let [a, b] = [spot(i, j), spot(i, j + 1)];
            let [c, d] = [spot(i + 1, j), spot(i + 1, j + 1)];
            faces.extend([a, c, d, a, d, b]);
        }
        faces.extend([last, spot(rings - 1, j + 1), spot(rings - 1, j)]);
    }
    (at, faces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_ligand() {
        let text = "data_X\n# note\n_chem_comp.id X\n_chem_comp.name\n;it's\n;\nloop_\n_chem_comp_atom.comp_id\n_chem_comp_atom.atom_id\n_chem_comp_atom.type_symbol\n_chem_comp_atom.charge\n_chem_comp_atom.model_Cartn_x\n_chem_comp_atom.model_Cartn_y\n_chem_comp_atom.model_Cartn_z\n_chem_comp_atom.pdbx_model_Cartn_x_ideal\n_chem_comp_atom.pdbx_model_Cartn_y_ideal\n_chem_comp_atom.pdbx_model_Cartn_z_ideal\nX \"C1'\" C 0 1 2 3 4 5 6\nX CL1 CL -1 1 2 3 4 5.5 6\nY C1 C 0 1 2 3 4 5 6\n#\nloop_\n_chem_comp_bond.comp_id\n_chem_comp_bond.atom_id_1\n_chem_comp_bond.atom_id_2\n_chem_comp_bond.value_order\nX CL1 \"C1'\" DOUB\n";
        let own = component(text).unwrap();
        assert!(own.starts_with("it's\n"), "{own}");
        assert!(own.contains("COUNTS 2 1 0") && own.contains("M  V30 1 2 2 1\n"));
        assert!(own.contains("2 Cl 4.00000 5.50000 6.00000 0 CHG=-1\n"));
        // 理想的坐标缺了的，用另一组。
        let own = component(&text.replace("4 5 6\nX", "? ? ?\nX")).unwrap();
        assert!(own.contains("1 C 1.00000 2.00000 3.00000 0\n"));
        for n in 0..text.len() {
            component(&text[..n]);
        }
    }

    #[test]
    fn balls_of_a_coarse_model() {
        let head: String = [
            "asym_id",
            "Cartn_x",
            "Cartn_y",
            "Cartn_z",
            "object_radius",
            "model_id",
        ]
        .iter()
        .map(|n| format!("_ihm_sphere_obj_site.{n}\n"))
        .collect();
        let text =
            format!("data_a\nloop_\n{head}A 0 0 0 2 1\nB 10 0 0 3 1\nA 0 5 0 1 1\nA 0 99 0 1 2\n");
        let m = coarse(&text).unwrap();
        assert_eq!((m.parts.len(), m.materials.len()), (2, 2));
        assert_eq!(m.parts[0].count, 2 * m.parts[1].count);
        assert!((m.bounds.max[0] - 13.0).abs() < 1e-4 && m.bounds.max[1] < 7.0);
        // 面都朝外。
        for t in m.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| m.positions[i as usize]);
            let n = m.normals[t[0] as usize];
            let sub = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|k| a[k] - b[k]);
            let (u, v) = (sub(b, a), sub(c, a));
            let up = [0, 1, 2].map(|k: usize| {
                let (i, j) = ((k + 1) % 3, (k + 2) % 3);
                u[i] * v[j] - u[j] * v[i]
            });
            assert!((0..3).map(|k| up[k] * n[k]).sum::<f32>() > 0.0);
        }
    }
}
