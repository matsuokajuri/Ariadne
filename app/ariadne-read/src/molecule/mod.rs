//! 上游不认得的分子和晶体文件：CML、AutoDock 的 PDBQT、PQR、VASP 的 POSCAR、Gaussian 的输入、
//! SHELX 的 `.res`、`.ins`，和两种二进制的（[`dense`]）。
//!
//! 换成上游认得的写法（PDB、MOL、CIF、XYZ）再交给它。

mod dense;
mod parts;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::office::xml::{El, parse};

pub const TYPES: &str = " cml pdbqt pqr vasp poscar contcar gjf gjc com res ins bcif mmtf ";

pub fn is(ext: &str) -> bool {
    TYPES.split_whitespace().any(|t| t == ext)
}

/// VASP 的文件没有扩展名：`POSCAR`、`CONTCAR`、`POSCAR_relaxed`。
pub fn is_named(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    ["POSCAR", "CONTCAR"].iter().any(|n| name.starts_with(n))
}

/// `None`：只是扩展名一样，或者看不懂。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let text = match ext {
        "bcif" | "mmtf" => String::new(),
        _ => crate::mail::plain_text(source.bytes()),
    };
    let (made, format, to) = match ext {
        "bcif" => (dense::bcif(source.bytes())?, Format::Mmcif, "cif"),
        "mmtf" => (dense::mmtf(source.bytes())?, Format::Mmcif, "cif"),
        "cml" => (cml(&text)?, Format::Sdf, "sdf"),
        "pdbqt" => (pdbqt(&text), Format::Pdb, "pdb"),
        "pqr" => (pqr(&text)?, Format::Pdb, "pdb"),
        "gjf" | "gjc" | "com" => (gaussian(&text)?, Format::MolXyz, "xyz"),
        "res" | "ins" => (shelx(&text)?, Format::Cif, "cif"),
        _ => (vasp(&text)?, Format::Cif, "cif"),
    };
    let name = source.path().with_extension(to);
    let made = Arc::new(Source::from_vec(name, made.into_bytes()));
    Some(crate::registry().open_as(made, format))
}

fn num(s: &str) -> Option<f64> {
    // 后面括号里是误差：`1.234(5)`。
    let s = s.split('(').next()?;
    s.parse().ok().filter(|v: &f64| v.is_finite())
}

/// CIF 里带引号的字。
fn quoted(s: &str) -> String {
    let own: String = s
        .chars()
        .filter(|c| !c.is_control() && *c != '\'')
        .collect();
    format!("'{}'", own.trim())
}

/// 找到所有叫这个名字的。
fn every<'a>(e: &'a El, name: &str, out: &mut Vec<&'a El>, depth: usize) {
    for k in &e.kids {
        if k.is(name) {
            out.push(k);
        } else if depth < 40 {
            every(k, name, out, depth + 1);
        }
    }
}

/// CML：只读第一个有原子的分子；写成 V3000 的 MOL。
fn cml(text: &str) -> Option<String> {
    let root = parse(&text[text.find('<')?..])?;
    let mut all = Vec::new();
    match root.is("molecule") {
        true => all.push(&root),
        false => every(&root, "molecule", &mut all, 0),
    }
    let (m, atoms) = all.iter().find_map(|m| {
        let mut atoms = Vec::new();
        every(m, "atom", &mut atoms, 0);
        (!atoms.is_empty()).then_some((*m, atoms))
    })?;
    let title = (m.at("title").map(str::to_owned))
        .or_else(|| m.kid("name").map(|n| n.text.clone()))
        .unwrap_or_default();
    let deep = atoms.iter().any(|a| a.at("x3").is_some());
    // 只写了分数坐标的：要晶胞才放得好。
    let cell = m.kid("crystal").and_then(cell_of);
    let mut own = Vec::new();
    let mut names = std::collections::HashMap::new();
    for (i, a) in atoms.iter().enumerate() {
        let get = |k: &str| a.at(k).and_then(num);
        let p = match (get("xFract"), &cell) {
            (Some(x), Some(c)) if !deep => c.put([x, get("yFract")?, get("zFract")?]),
            _ if deep => [get("x3")?, get("y3")?, get("z3")?],
            _ => [get("x2")?, get("y2")?, 0.0],
        };
        let what = a.at("elementType").unwrap_or("*");
        let charge = a.at("formalCharge").and_then(num).unwrap_or(0.0) as i32;
        own.push((what.to_owned(), p, charge));
        if let Some(id) = a.at("id") {
            names.insert(id, i + 1);
        }
    }
    let mut bonds = Vec::new();
    every(m, "bond", &mut bonds, 0);
    let mut joined: Vec<Bond> = Vec::new();
    for b in bonds {
        let mut ends = b.at("atomRefs2").unwrap_or("").split_whitespace();
        let (Some(a), Some(c)) = (ends.next(), ends.next()) else {
            continue;
        };
        let (Some(a), Some(c)) = (names.get(a), names.get(c)) else {
            continue;
        };
        let order = match b.at("order").unwrap_or("1") {
            "2" | "D" => 2,
            "3" | "T" => 3,
            "A" | "1.5" => 4,
            _ => 1,
        };
        joined.push((order, *a, *c));
    }
    Some(sdf(&title, &own, &joined))
}

/// 一根键：几价，连着哪两个原子（从一数起）。
type Bond = (u8, usize, usize);

/// 写成一份 MOL：每个原子是什么元素、在哪儿、带多少电荷。
fn sdf(title: &str, atoms: &[(String, [f64; 3], i32)], bonds: &[Bond]) -> String {
    let mut o = format!(
        "{}\n  \n\n  0  0  0     0  0            999 V3000\nM  V30 BEGIN CTAB\nM  V30 COUNTS {} {} 0 0 0\nM  V30 BEGIN ATOM\n",
        title.trim().replace(['\r', '\n'], " "),
        atoms.len(),
        bonds.len()
    );
    for (i, (what, [x, y, z], charge)) in atoms.iter().enumerate() {
        let _ = write!(o, "M  V30 {} {what} {x:.5} {y:.5} {z:.5} 0", i + 1);
        if *charge != 0 {
            let _ = write!(o, " CHG={charge}");
        }
        o.push('\n');
    }
    o.push_str("M  V30 END ATOM\n");
    if !bonds.is_empty() {
        o.push_str("M  V30 BEGIN BOND\n");
        for (i, (order, a, b)) in bonds.iter().enumerate() {
            let _ = writeln!(o, "M  V30 {} {order} {a} {b}", i + 1);
        }
        o.push_str("M  V30 END BOND\n");
    }
    o.push_str("M  V30 END CTAB\nM  END\n");
    o
}

/// 没有原子表的 `.cif`：单个配体，或者一段残基合成一个球的模型。
pub fn open_parts(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let has = |w: &str| memchr::memmem::find(b, w.as_bytes()).is_some();
    if has("_atom_site") {
        return None;
    }
    if has("_ihm_sphere_obj_site.") {
        let mesh = parts::coarse(&String::from_utf8_lossy(b))?;
        let source = Arc::clone(source);
        return Some(Ok(specular_decode::mesh_session(
            source,
            Format::Dae,
            mesh,
            None,
        )));
    }
    if !has("_chem_comp_atom.") {
        return None;
    }
    let made = parts::component(&String::from_utf8_lossy(b))?;
    let name = source.path().with_extension("sdf");
    let made = Arc::new(Source::from_vec(name, made.into_bytes()));
    Some(crate::registry().open_as(made, Format::Sdf))
}

/// 晶胞：三条边和三个角。
struct Lattice([f64; 6]);

fn cell_of(c: &El) -> Option<Lattice> {
    let mut v = [0.0; 6];
    let mut n = 0;
    for s in c.all("scalar") {
        let title = s.at("title").or(s.at("dictRef")).unwrap_or("");
        let name = title.rsplit(['_', ':']).next().unwrap_or("");
        let i = ["a", "b", "c", "alpha", "beta", "gamma"]
            .iter()
            .position(|k| *k == name)?;
        v[i] = num(s.text.trim())?;
        n += 1;
    }
    (n == 6).then_some(Lattice(v))
}

impl Lattice {
    /// 从分数坐标到埃：a 沿 x，b 在 xy 平面里。
    fn put(&self, f: [f64; 3]) -> [f64; 3] {
        let [a, b, c, al, be, ga] = self.0;
        let (ca, cb, cg) = (
            al.to_radians().cos(),
            be.to_radians().cos(),
            ga.to_radians().cos(),
        );
        let sg = ga.to_radians().sin().max(1e-6);
        let y = (ca - cb * cg) / sg;
        let z = (1.0 - cb * cb - y * y).max(0.0).sqrt();
        [
            a * f[0] + b * cg * f[1] + c * cb * f[2],
            b * sg * f[1] + c * y * f[2],
            c * z * f[2],
        ]
    }
}

/// AutoDock 的原子类型是哪种元素。
fn docked(kind: &str) -> &str {
    match kind {
        "A" | "G" | "GA" | "J" | "Q" => "C",
        "NA" | "NS" | "NX" => "N",
        "OA" | "OS" | "OX" | "W" => "O",
        "SA" => "S",
        "HD" | "HS" => "H",
        k => k,
    }
}

/// PDBQT 和 PDB 一样，只是最后几列写的是电荷和原子类型。
fn pdbqt(text: &str) -> String {
    let mut o = String::with_capacity(text.len());
    for l in text.lines() {
        if l.starts_with("ATOM") || l.starts_with("HETATM") {
            let kind = l
                .get(77..)
                .or_else(|| l.split_whitespace().next_back())
                .unwrap_or("")
                .trim();
            let what = docked(kind);
            let head: String = l.chars().take(66).collect();
            let _ = writeln!(o, "{head:<76}{what:>2}");
        } else if !["ROOT", "ENDROOT", "BRANCH", "ENDBRANCH", "TORSDOF"]
            .iter()
            .any(|w| l.starts_with(w))
        {
            o.push_str(l);
            o.push('\n');
        }
    }
    o
}

/// PQR：用空格分开的，链名可以不写；最后两个是电荷和半径。
fn pqr(text: &str) -> Option<String> {
    let mut o = String::new();
    let mut n = 0;
    for l in text.lines() {
        if !(l.starts_with("ATOM") || l.starts_with("HETATM")) {
            if [
                "TITLE", "MODEL", "ENDMDL", "TER", "HELIX", "SHEET", "CRYST1",
            ]
            .iter()
            .any(|w| l.starts_with(w))
            {
                let _ = writeln!(o, "{l}");
            }
            continue;
        }
        let w: Vec<&str> = l.split_whitespace().collect();
        // 记录、序号、原子、残基、[链]、残基号、x y z、电荷、半径。
        let (chain, seq, at) = match w.len() {
            10.. if num(w[5]).is_none() || w.len() >= 11 => (w[4], w[5], 6),
            10 => ("", w[4], 5),
            _ => return None,
        };
        let p = [num(w.get(at)?)?, num(w.get(at + 1)?)?, num(w.get(at + 2)?)?];
        let name = w[2];
        let shown = if name.len() < 4 {
            format!(" {name}")
        } else {
            name.to_owned()
        };
        let digits = seq.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        n += 1;
        let _ = writeln!(
            o,
            "{:<6}{:>5} {shown:<4.4} {:>3.3} {:1.1}{digits:>4.4}    {:>8.3}{:>8.3}{:>8.3}{:>6.2}{:>6.2}",
            w[0],
            n % 100_000,
            w[3],
            chain,
            p[0],
            p[1],
            p[2],
            1.0,
            0.0
        );
    }
    (n > 0).then_some(o)
}

/// Gaussian 的输入：`%` 和 `#` 的行、空行、标题、空行、电荷和多重度，然后是原子。
fn gaussian(text: &str) -> Option<String> {
    let first = text.lines().find(|l| !l.trim().is_empty())?;
    if !first.starts_with(['%', '#']) {
        return None;
    }
    let mut parts = text
        .split("\n#")
        .nth(1)
        .unwrap_or(text)
        .lines()
        .map(str::trim);
    parts.by_ref().find(|l| l.is_empty())?;
    let title = parts
        .by_ref()
        .take_while(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let charge = parts.next()?;
    if charge
        .split([' ', ',', '\t'])
        .filter(|w| !w.is_empty())
        .any(|w| w.parse::<i32>().is_err())
    {
        return None;
    }
    let mut n = 0;
    let mut o = String::new();
    for l in parts.take_while(|l| !l.is_empty()) {
        let w: Vec<&str> = l
            .split([' ', ',', '\t'])
            .filter(|w| !w.is_empty())
            .collect();
        // `C(Fragment=1)`、`C-CT-0.1`；坐标前面可以有一个冻结的记号。
        let what: String = w
            .first()?
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        let what = match what.as_bytes().first()?.is_ascii_digit() {
            true => what,
            false => what.chars().take_while(char::is_ascii_alphabetic).collect(),
        };
        let from = if matches!(w.get(1), Some(&("0" | "-1"))) && w.len() > 4 {
            2
        } else {
            1
        };
        // 内坐标（键长、键角）写的，没有坐标。
        let p = [
            num(w.get(from)?)?,
            num(w.get(from + 1)?)?,
            num(w.get(from + 2)?)?,
        ];
        n += 1;
        let _ = writeln!(o, "{what} {:.6} {:.6} {:.6}", p[0], p[1], p[2]);
    }
    (n > 0).then(|| format!("{n}\n{title}\n{o}"))
}

/// 晶胞的那几行。
fn cell_lines(o: &mut String, v: &[f64; 6]) {
    let names = [
        "length_a",
        "length_b",
        "length_c",
        "angle_alpha",
        "angle_beta",
        "angle_gamma",
    ];
    for (n, v) in names.iter().zip(v) {
        let _ = writeln!(o, "_cell_{n} {v:.6}");
    }
}

/// VASP 的 POSCAR：放大几倍、三条晶格矢量、元素和各有几个、分数坐标或直角坐标。
fn vasp(text: &str) -> Option<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.split(['!', '#']).next().unwrap_or("").trim())
        .collect();
    let words = |i: usize| -> Vec<&str> {
        lines
            .get(i)
            .map_or(Vec::new(), |l| l.split_whitespace().collect())
    };
    let three = |i: usize| -> Option<[f64; 3]> {
        let w = words(i);
        Some([num(w.first()?)?, num(w.get(1)?)?, num(w.get(2)?)?])
    };
    let scale: Vec<f64> = words(1).iter().map_while(|w| num(w)).collect();
    let mut axes = [three(2)?, three(3)?, three(4)?];
    let cross = |u: [f64; 3], v: [f64; 3]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let volume = dot(axes[0], cross(axes[1], axes[2])).abs();
    if volume < 1e-9 {
        return None;
    }
    // 负的是整个晶胞的体积；写三个的是每个方向各放大多少。
    let by = match scale[..] {
        [v] if v < 0.0 => [(-v / volume).cbrt(); 3],
        [v] if v > 0.0 => [v; 3],
        [a, b, c] => [a, b, c],
        _ => return None,
    };
    axes.iter_mut()
        .for_each(|a| (0..3).for_each(|k| a[k] *= by[k]));
    // 老的写法没有元素这一行，元素写在第一行的说明里。
    let mut i = 5;
    let named = words(i).first()?.parse::<usize>().is_err();
    let names: Vec<&str> = if named {
        i += 1;
        words(i - 1)
    } else {
        words(0)
    };
    let counts: Vec<usize> = words(i).iter().map_while(|w| w.parse().ok()).collect();
    i += 1;
    if lines.get(i)?.starts_with(['S', 's']) {
        i += 1;
    }
    let direct = !lines.get(i)?.starts_with(['C', 'c', 'K', 'k']);
    i += 1;
    let l = axes.map(|a| dot(a, a).sqrt());
    let angle = |u: usize, v: usize| {
        (dot(axes[u], axes[v]) / (l[u] * l[v]))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    };
    let mut o = format!("data_vasp\n_struct_title {}\n", quoted(lines.first()?));
    cell_lines(
        &mut o,
        &[l[0], l[1], l[2], angle(1, 2), angle(0, 2), angle(0, 1)],
    );
    o.push_str("_symmetry_space_group_name_H-M 'P 1'\nloop_\n_space_group_symop_operation_xyz\n'x, y, z'\nloop_\n_atom_site_label\n_atom_site_type_symbol\n_atom_site_fract_x\n_atom_site_fract_y\n_atom_site_fract_z\n");
    let whole = dot(axes[0], cross(axes[1], axes[2]));
    let mut any = false;
    for (kind, n) in counts.iter().enumerate() {
        // `Fe_pv`、`Fe/1a2b`：下划线、斜线后面是赝势。
        let what = names
            .get(kind)
            .map_or("", |n| n.split(['_', '/']).next().unwrap_or(""));
        let what: String = what
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .take(2)
            .collect();
        let what = if what.is_empty() { "X" } else { &what };
        for k in 0..*n {
            let mut p = three(i)?;
            i += 1;
            if !direct {
                let q = [p[0] * by[0], p[1] * by[1], p[2] * by[2]];
                p = [
                    dot(q, cross(axes[1], axes[2])) / whole,
                    dot(q, cross(axes[2], axes[0])) / whole,
                    dot(q, cross(axes[0], axes[1])) / whole,
                ];
            }
            any = true;
            let _ = writeln!(
                o,
                "{what}{} {what} {:.8} {:.8} {:.8}",
                k + 1,
                p[0],
                p[1],
                p[2]
            );
        }
    }
    any.then_some(o)
}

/// SHELX 的指令；不在这里面的四个字母以内的行就是原子。
const ORDERS: &str = " TITL CELL ZERR LATT SYMM SFAC DISP UNIT LAUE REM MORE TIME END HKLF OMIT SHEL BASF \
TWIN EXTI SWAT HOPE MERG SPEC RESI MOVE ANIS AFIX HFIX FRAG FEND EXYZ EADP EQIV OCCU PART BIND FREE \
CONN BUMP SAME SADI SAME SIMU DELU ISOR DFIX DANG FLAT CHIV NCSY SUMP L.S. CGLS BLOC DAMP STIR WGHT \
FVAR BOND CONF MPLA RTAB HTAB LIST ACTA SIZE TEMP WPDB PLAN MOLE FMAP GRID DEFS ABIN ANSR ANSC \
NEUT PRIG RIGU TWST XNPD STOP BEDE LONE CIF ";

fn shelx(text: &str) -> Option<String> {
    // 行末是 `=` 的，接着下一行。
    let mut lines: Vec<String> = Vec::new();
    let mut joined = false;
    for l in text.lines() {
        let l = l.split('!').next().unwrap_or("").trim_end();
        let (own, more) = match l.strip_suffix('=') {
            Some(own) => (own, true),
            None => (l, false),
        };
        match (joined, lines.last_mut()) {
            (true, Some(last)) => {
                last.push(' ');
                last.push_str(own);
            }
            _ => lines.push(own.to_owned()),
        }
        joined = more;
    }
    let mut title = String::new();
    let mut cell = None;
    let mut kinds: Vec<String> = Vec::new();
    let mut latt = 1i32;
    let mut turns = vec!["x,y,z".to_owned()];
    let mut free: Vec<f64> = Vec::new();
    let mut atoms = String::new();
    let mut n = 0;
    // 自由变量：10 加上一个数是定住的，20 几是第二个变量的几倍。
    let value = |v: f64, free: &[f64]| {
        let m = (v / 10.0).round().clamp(-1e6, 1e6) as i32;
        let p = v - 10.0 * f64::from(m);
        let var = |i: i32| free.get(i as usize - 1).copied().unwrap_or(1.0);
        match m {
            0 | 1 => p,
            2.. => p * var(m),
            -1 => p,
            _ => p * (var(-m) - 1.0),
        }
    };
    for l in &lines {
        // 四个空格开头的是说明。
        if l.starts_with("    ") || l.trim().is_empty() {
            continue;
        }
        let w: Vec<&str> = l.split_whitespace().collect();
        let word = w[0].split('_').next().unwrap_or("").to_ascii_uppercase();
        match word.as_str() {
            "TITL" => title = w[1..].join(" "),
            "CELL" => {
                let v: Vec<f64> = w[1..].iter().filter_map(|v| num(v)).collect();
                cell = v.get(1..7).and_then(|v| <[f64; 6]>::try_from(v).ok());
            }
            "LATT" => latt = w.get(1)?.parse().ok()?,
            "SYMM" => turns.push(w[1..].concat().to_lowercase()),
            // 后面跟着散射因子的，只有第一个是元素。
            "SFAC" => {
                let own = w[1..].iter().take_while(|v| num(v).is_none());
                kinds.extend(own.map(|v| v.trim_start_matches('$').to_owned()));
            }
            "FVAR" => free.extend(w[1..].iter().filter_map(|v| num(v))),
            // 后面的是傅里叶图里的峰。
            "HKLF" | "END" => break,
            _ if ORDERS.split_whitespace().any(|o| o == word) || word.starts_with('+') => {}
            _ => {
                let (Some(Ok(kind)), Some(p)) = (w.get(1).map(|v| v.parse::<usize>()), w.get(2..5))
                else {
                    continue;
                };
                let p: Vec<f64> = p
                    .iter()
                    .filter_map(|v| num(v))
                    .map(|v| value(v, &free))
                    .collect();
                let (Some(what), [x, y, z]) = (kinds.get(kind.wrapping_sub(1)), &p[..]) else {
                    continue;
                };
                // Q 开头的是没有认领的峰。
                if word.starts_with('Q') && word[1..].chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                n += 1;
                let _ = writeln!(atoms, "{} {what} {x:.6} {y:.6} {z:.6}", w[0]);
            }
        }
    }
    let cell = cell?;
    if n == 0 {
        return None;
    }
    // 格子的种类：负的没有对称中心。
    if latt > 0 {
        let back: Vec<String> = turns.iter().map(|t| turned(t)).collect();
        turns.extend(back);
    }
    let shifts: &[&str] = match latt.abs() {
        2 => &["1/2,1/2,1/2"],
        3 => &["2/3,1/3,1/3", "1/3,2/3,2/3"],
        4 => &["0,1/2,1/2", "1/2,0,1/2", "1/2,1/2,0"],
        5 => &["0,1/2,1/2"],
        6 => &["1/2,0,1/2"],
        7 => &["1/2,1/2,0"],
        _ => &[],
    };
    let mut all = turns.clone();
    for s in shifts {
        for t in &turns {
            let own = t
                .split(',')
                .zip(s.split(','))
                .map(|(t, s)| format!("{t}+{s}"));
            all.push(own.collect::<Vec<_>>().join(","));
        }
    }
    let mut o = format!("data_shelx\n_struct_title {}\n", quoted(&title));
    cell_lines(&mut o, &cell);
    o.push_str("loop_\n_space_group_symop_operation_xyz\n");
    all.iter().for_each(|t| {
        let _ = writeln!(o, "{}", quoted(t));
    });
    o.push_str("loop_\n_atom_site_label\n_atom_site_type_symbol\n_atom_site_fract_x\n_atom_site_fract_y\n_atom_site_fract_z\n");
    o.push_str(&atoms);
    Some(o)
}

/// 过对称中心翻过去：每一项都变号。
fn turned(t: &str) -> String {
    let one = |p: &str| {
        let mut o = String::new();
        let p = p.strip_prefix('+').unwrap_or(p);
        if !p.starts_with('-') {
            o.push('-');
        }
        for (i, c) in p.chars().enumerate() {
            match c {
                '-' if i == 0 => {}
                '-' => o.push('+'),
                '+' => o.push('-'),
                c => o.push(c),
            }
        }
        o
    };
    t.split(',').map(one).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests;
