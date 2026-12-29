//! 有限元和流体计算的网格：Gmsh、Abaqus、Nastran、ANSYS、LS-DYNA、Fluent、I-deas、SU2、Medit。
//!
//! 每一家写法不同，都读成同一种 [`Model`]；这里取出外表面，按分组上色，描出单元的边，写成一份
//! VTK，交给上游的三维查看器。

mod cards;
mod dyna;
mod gmsh;
mod lists;
mod surface;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::facts::{Facts, trim};

pub const TYPES: &str = " msh inp nas bdf fem unv su2 mesh cdb k key ";
/// 引入的文件里再引入，最多几层；一共最多几个。
const DEEPEST: usize = 8;
const MOST: usize = 500;

/// 单元的形状：只记角上的节点，弯边的画成直的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Dot,
    Line,
    Tri,
    Quad,
    Tet,
    Pyramid,
    Wedge,
    Hex,
}

impl Shape {
    fn corners(self) -> usize {
        match self {
            Shape::Dot => 1,
            Shape::Line => 2,
            Shape::Tri => 3,
            Shape::Quad | Shape::Tet => 4,
            Shape::Pyramid => 5,
            Shape::Wedge => 6,
            Shape::Hex => 8,
        }
    }

    /// 几维、几个节点的是什么。
    fn of(dim: u8, nodes: usize) -> Option<Shape> {
        Some(match (dim, nodes) {
            (0, 1) => Shape::Dot,
            (1, 2..=4) => Shape::Line,
            (2, 3 | 6 | 7) => Shape::Tri,
            (2, 4 | 8 | 9) => Shape::Quad,
            (3, 4 | 10 | 11) => Shape::Tet,
            (3, 5 | 13 | 14) => Shape::Pyramid,
            (3, 6 | 15 | 18) => Shape::Wedge,
            (3, 8 | 20 | 21 | 27) => Shape::Hex,
            _ => return None,
        })
    }

    fn solid(self) -> bool {
        self.corners() > 4 || self == Shape::Tet
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    shape: Shape,
    group: u32,
    /// 第几个节点；用不到的是 0。
    at: [u32; 8],
}

/// 计算结果：每个节点一个值；没有写的是 NaN。
#[derive(Debug, Default)]
struct Field {
    name: String,
    values: Vec<f32>,
}

#[derive(Debug, Default)]
struct Model {
    /// 哪个软件的。
    from: &'static str,
    title: String,
    points: Vec<[f64; 3]>,
    /// 节点的编号在第几个。
    ids: HashMap<u64, u32>,
    cells: Vec<Cell>,
    /// 单元的分组，按遇到的先后。
    groups: Vec<String>,
    named: HashMap<String, u32>,
    field: Option<Field>,
    /// 引入的文件没找到。
    missing: Vec<String>,
    /// 不认得的单元、不会算的关键字，各有多少。
    unknown: BTreeMap<String, usize>,
    /// 单元指向没有的节点。
    loose: usize,
}

impl Model {
    fn node(&mut self, id: u64, at: [f64; 3]) {
        let n = self.points.len() as u32;
        match *self.ids.entry(id).or_insert(n) {
            old if old == n => self.points.push(at),
            old => self.points[old as usize] = at,
        }
    }

    fn group(&mut self, name: &str) -> u32 {
        if let Some(g) = self.named.get(name) {
            return *g;
        }
        let g = self.groups.len() as u32;
        self.groups.push(name.to_owned());
        self.named.insert(name.to_owned(), g);
        g
    }

    /// `corners` 是角上节点的编号，按 VTK 的先后。
    fn cell(&mut self, shape: Shape, group: u32, corners: &[u64]) {
        let mut at = [0; 8];
        for (slot, id) in at
            .iter_mut()
            .zip(&corners[..shape.corners().min(corners.len())])
        {
            let Some(n) = self.ids.get(id) else {
                self.loose += 1;
                return;
            };
            *slot = *n;
        }
        if corners.len() < shape.corners() {
            self.loose += 1;
            return;
        }
        self.cells.push(Cell { shape, group, at });
    }

    fn strange(&mut self, what: &str) {
        *self.unknown.entry(what.to_owned()).or_default() += 1;
    }
}

/// 引入的文件：只找旁边的，记下打开过几个。
struct Side {
    own: PathBuf,
    left: usize,
}

impl Side {
    fn read(&mut self, name: &str) -> Option<String> {
        self.left = self.left.checked_sub(1)?;
        let name = name.trim().trim_matches(['"', '\'']).replace('\\', "/");
        let path = crate::markup::beside(&self.own, &name)?;
        let source = Source::open(Path::new(&path)).ok()?;
        Some(String::from_utf8_lossy(source.bytes()).into_owned())
    }
}

/// 数字：`1.5D-3`、`1.0+3`、`.5` 都认。
fn real(text: &str) -> Option<f64> {
    let t = text.trim();
    if let Ok(v) = t.parse::<f64>() {
        return v.is_finite().then_some(v);
    }
    let mut out = String::with_capacity(t.len() + 1);
    for (i, c) in t.char_indices() {
        let before = t[..i].chars().next_back();
        match c {
            'd' | 'D' => out.push('e'),
            '+' | '-' if before.is_some_and(|b| b.is_ascii_digit() || b == '.') => {
                out.push('e');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.parse().ok().filter(|v: &f64| v.is_finite())
}

/// 前面一小段里有没有这些字。
fn starts(b: &[u8], words: &[&[u8]]) -> bool {
    let head = &b[..b.len().min(64 << 10)];
    words
        .iter()
        .any(|w| memchr::memmem::find(head, w).is_some())
}

/// 行首写着 `*NODE` 这样的关键字。
fn keyword(b: &[u8], word: &str) -> bool {
    let head = String::from_utf8_lossy(&b[..b.len().min(256 << 10)]);
    head.lines().any(|l| {
        let l = l.as_bytes();
        l.len() >= word.len() && l[..word.len()].eq_ignore_ascii_case(word.as_bytes())
    })
}

/// `None`：只是扩展名一样。
fn read(source: &Source, ext: &str) -> Option<Option<Model>> {
    let b = source.bytes();
    let text = || String::from_utf8_lossy(b);
    let mut side = Side {
        own: source.path().to_owned(),
        left: MOST,
    };
    Some(match ext {
        "msh" if b.starts_with(b"$MeshFormat") || starts(b, &[b"$MeshFormat"]) => gmsh::read(b),
        "msh" if b.trim_ascii_start().starts_with(b"(") => surface::fluent(b),
        "inp" if keyword(b, "*node") || keyword(b, "*part") || keyword(b, "*heading") => {
            cards::abaqus(&text(), &mut side)
        }
        "nas" | "bdf" | "fem"
            if !b.starts_with(b"STARTFONT")
                && ["GRID", "BEGIN", "CEND", "INCLUDE"]
                    .iter()
                    .any(|w| keyword(b, w)) =>
        {
            cards::nastran(&text(), &mut side)
        }
        "k" | "key" if keyword(b, "*keyword") || keyword(b, "*node") => {
            dyna::dyna(&text(), &mut side)
        }
        "cdb" if starts(b, &[b"NBLOCK", b"nblock"]) => dyna::ansys(&text()),
        "unv" if text().lines().find(|l| !l.trim().is_empty())?.trim() == "-1" => {
            lists::unv(&text())
        }
        "su2" if starts(b, &[b"NDIME"]) => lists::su2(&text()),
        "mesh" if starts(b, &[b"MeshVersionFormatted"]) => lists::medit(&text()),
        _ => return None,
    })
}

pub fn is(ext: &str) -> bool {
    TYPES.split_whitespace().any(|t| t == ext)
}

/// `None`：只是扩展名一样。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let Some(model) = read(source, ext)? else {
        return Some(Err(crate::broken()));
    };
    let Some((vtk, facts)) = surface::written(&model) else {
        return Some(Err(crate::told(match model.missing.first() {
            Some(f) => tf!("未找到引入的文件 {name}", name = f),
            None => t!("文件不包含可显示的面，仅有线、点或说明文字").to_owned(),
        })));
    };
    let made = Arc::new(Source::from_vec(source.path().with_extension("vtk"), vtk));
    crate::facts::put(&made, facts);
    let mut told = Vec::new();
    if !model.missing.is_empty() {
        let n = model.missing.len();
        told.push(tf!("{n} 个引入的文件未找到，内容未显示", n = n));
    }
    let lost: usize = model.unknown.values().sum();
    if lost > 0 {
        let names: Vec<&str> = model.unknown.keys().map(String::as_str).collect();
        let names = ariadne_lang::some(&names);
        told.push(tf!(
            "{n} 个单元或关键字不受支持，未显示：{names}",
            n = lost,
            names = names
        ));
    }
    if model.loose > 0 {
        told.push(tf!("{n} 个单元引用了不存在的节点，未显示", n = model.loose));
    }
    if !told.is_empty() {
        crate::remarks::put(&made, told);
    }
    Some(crate::registry().open_as(made, Format::Vtk))
}

fn facts(m: &Model, size: [f64; 3], range: Option<(f32, f32)>) -> Facts {
    let mut rows: Vec<(String, String)> = vec![
        (t!("软件").into(), m.from.into()),
        (t!("名称").into(), m.title.trim().to_owned()),
        (
            t!("节点数").into(),
            ariadne_lang::grouped(m.points.len() as u64),
        ),
        (
            t!("单元数").into(),
            ariadne_lang::grouped(m.cells.len() as u64),
        ),
        (t!("尺寸").into(), size.map(|v| trim(v, 3)).join(" × ")),
    ];
    if let (Some(f), Some((lo, hi))) = (&m.field, range) {
        let row = format!("{} · {lo:.4} – {hi:.4}", f.name);
        rows.push((
            t!("计算结果").into(),
            row.trim_start_matches(" · ").to_owned(),
        ));
    }
    let mut count = vec![0u64; m.groups.len()];
    for c in &m.cells {
        if let Some(n) = count.get_mut(c.group as usize) {
            *n += 1;
        }
    }
    let used = m.groups.iter().zip(&count).filter(|g| *g.1 > 0);
    let list: Vec<String> = used
        .map(|(g, n)| format!("{g} · {}", ariadne_lang::grouped(*n)))
        .collect();
    if list.len() > 1 {
        rows.push((t!("分组").into(), list.join("\n")));
    }
    rows.retain(|r| !r.1.is_empty());
    Facts {
        title: t!("有限元网格").into(),
        rows,
    }
}

#[cfg(test)]
mod tests;
