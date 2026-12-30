//! The samples under `tests/data/draco` are shapes given by formulas, compressed by the
//! reference encoder at different levels (standard and valence-coded connectivity, seams,
//! holes, every prediction scheme it uses). What comes out is checked against the formulas.

use super::*;

const HOLES: &[u8] = include_bytes!("../tests/data/draco/holes_T0.drc");
const TORUS: &[u8] = include_bytes!("../tests/data/draco/mid_nT8.drc");
const TUBE: &[u8] = include_bytes!("../tests/data/draco/tube_T3.drc");
const CUBE: &[u8] = include_bytes!("../tests/data/draco/cube_7.drc");

fn open(b: &[u8]) -> Model {
    decode(b, &Limits::default()).unwrap()
}

fn of(m: &Model, kind: Kind) -> &Attribute {
    m.attributes.iter().find(|a| a.kind == kind).unwrap()
}

/// Every corner lies where the formula puts its texture coordinates, every triangle covers
/// half a cell of the `n` × `n` grid the shape was cut into, and none comes twice.
fn check(m: &Model, faces: usize, n: f32, shape: impl Fn(f32, f32) -> [f32; 3]) {
    assert_eq!(m.faces.len(), faces);
    let (pos, uv) = (of(m, Kind::Position), of(m, Kind::TexCoord));
    let mut seen = std::collections::HashSet::new();
    for f in &m.faces {
        let t = f.map(|p| [0, 1].map(|k| uv.values[p as usize * 2 + k]));
        for (p, t) in f.iter().zip(t) {
            let want = shape(t[0], t[1]);
            for (got, want) in pos.values[*p as usize * 3..].iter().zip(want) {
                assert!((got - want).abs() < 0.02, "{got} is not {want}");
            }
        }
        let area =
            (t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1]);
        assert!((area * n * n - 1.0).abs() < 0.2, "{area}");
        let mut key = t.map(|t| t.map(|c| (c * n).round() as i32));
        key.sort_unstable();
        assert!(seen.insert(key));
    }
}

const TURN: f32 = std::f32::consts::TAU;

#[test]
fn shapes_come_out_whole() {
    let wave = |u: f32, v: f32| [3.0 * u, 3.0 * v, 0.3 * (9.0 * u).sin() * (7.0 * v).cos()];
    check(&open(HOLES), 440, 16.0, wave);
    let tube = |u: f32, v: f32| [(TURN * u).cos(), (TURN * u).sin(), 2.0 * v];
    check(&open(TUBE), 200, 10.0, tube);
    let ring = |u: f32, v: f32| {
        let r = 1.0 + 0.4 * (TURN * v).cos();
        [
            r * (TURN * u).cos(),
            r * (TURN * u).sin(),
            0.4 * (TURN * v).sin(),
        ]
    };
    let m = open(TORUS);
    check(&m, 1190, 25.0, ring);
    let (n, uv) = (of(&m, Kind::Normal), of(&m, Kind::TexCoord));
    for (n, t) in n.values.chunks_exact(3).zip(uv.values.chunks_exact(2)) {
        let [u, v] = [TURN * t[0], TURN * t[1]];
        let want = [v.cos() * u.cos(), v.cos() * u.sin(), v.sin()];
        let along: f32 = (0..3).map(|k| n[k] * want[k]).sum();
        assert!(along > 0.95, "{along}");
    }
}

#[test]
fn a_cube_keeps_its_corners_and_sides() {
    let m = open(CUBE);
    let (p, n) = (of(&m, Kind::Position), of(&m, Kind::Normal));
    assert_eq!((m.faces.len(), m.points), (12, 24));
    for f in &m.faces {
        let at = |i: usize| -> [f32; 3] { [0, 1, 2].map(|k| p.values[f[i] as usize * 3 + k]) };
        let (a, b, c) = (at(0), at(1), at(2));
        assert!(a.iter().all(|c| c.abs() < 1e-3 || (c - 1.0).abs() < 1e-3));
        let own = crate::builder::cross(crate::builder::sub(b, a), crate::builder::sub(c, a));
        for &i in f {
            let n = &n.values[i as usize * 3..][..3];
            assert!(
                (0..3).all(|k| (n[k] - own[k]).abs() < 0.01),
                "{n:?} {own:?}"
            );
        }
    }
}

/// The sequential coding, by hand: two triangles, positions as they are, colours in whole
/// numbers of one byte predicted from the ones before.
fn by_hand() -> Vec<u8> {
    let mut b = b"DRACO\x02\x02\x01\x00\x00\x00".to_vec();
    b.extend([2, 4, 1]); // faces, points, indices as they are
    b.extend([0, 1, 2, 0, 2, 3]);
    b.push(1); // one group of two attributes
    b.extend([2, 0, 9, 3, 0, 7, 2, 2, 3, 1, 4]); // positions (id 7), colours (id 4)
    b.extend([0, 1]); // as they are; whole numbers
    for v in [
        0.0f32, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 1.0, 0.0, 0.0, 1.0, 0.0,
    ] {
        b.extend(v.to_le_bytes());
    }
    // Prediction from the one before, wrapped; not coded, one byte each.
    b.extend([0, 1, 0, 1]);
    // 255 0 0, 255 0 0, 0 255 0, 0 0 255: differences, the lowest bit the sign. The
    // greatest and least value wrap round: -1 is 255.
    b.extend([1, 0, 0, 0, 0, 0, 2, 1, 0, 0, 2, 1]);
    b.extend(0i32.to_le_bytes());
    b.extend(255i32.to_le_bytes());
    b
}

#[test]
fn a_sequential_file() {
    let m = open(&by_hand());
    assert_eq!(m.faces, [[0, 1, 2], [0, 2, 3]]);
    let p = &m.attributes[0];
    assert_eq!(
        (p.id, p.kind, p.values[6..9].to_vec()),
        (7, Kind::Position, vec![2.0, 1.0, 0.0])
    );
    let c = &m.attributes[1];
    assert_eq!((c.id, c.kind, c.most), (4, Kind::Color, None));
    let rows: Vec<&[f32]> = c.values.chunks(3).collect();
    assert_eq!(
        rows,
        [
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0]
        ]
    );
}

/// The same as the versions before had it: sizes of a fixed length, and the file's versions 1
/// say what numbers stand for before the numbers.
#[test]
fn early_sequential_files() {
    let new = by_hand();
    let faces = |version: [u8; 2]| {
        let mut b = b"DRACO".to_vec();
        b.extend(version);
        b.extend([1, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0, 1]);
        b.extend(&new[14..20]);
        b
    };
    let mut middle = faces([2, 1]);
    middle.extend(&new[20..]);
    let (a, b) = (open(&new), open(&middle));
    assert_eq!(a.faces, b.faces);
    for (a, b) in a.attributes.iter().zip(&b.attributes) {
        assert_eq!((a.id, &a.values), (b.id, &b.values));
    }
    let mut old = faces([1, 2]);
    // One attribute, its number in two bytes: scaled, each from the one before.
    old.extend([1, 1, 0, 0, 0, 0, 9, 3, 0, 5, 0, 2, 0, 1]);
    for v in [1.0f32, 2.0, 3.0, 15.0] {
        old.extend(v.to_le_bytes());
    }
    old.extend([4, 0, 1]); // four bits; not coded, of one byte
    old.extend([0, 0, 0, 20, 0, 0, 0, 10, 0, 0, 0, 2]);
    old.extend(0i32.to_le_bytes());
    old.extend(10i32.to_le_bytes());
    let m = open(&old);
    let p = &m.attributes[0];
    let rows: Vec<&[f32]> = p.values.chunks(3).collect();
    assert_eq!(
        (p.id, rows[0], rows[1]),
        (5, &[1.0, 2.0, 3.0][..], &[11.0, 2.0, 3.0][..])
    );
    assert_eq!(
        (rows[2], rows[3]),
        (&[11.0, 7.0, 3.0][..], &[11.0, 7.0, 4.0][..])
    );
}

/// Two triangles put together by the edgebreaker, in the layout of version 1.1 and in that
/// of 2.1.
#[test]
fn early_edgebreaker_files() {
    let wide = |v: u32| v.to_le_bytes().to_vec();
    let slim = |v: u32| vec![v as u8];
    for (minor, major) in [(1u8, 1u8), (1, 2)] {
        let size: &dyn Fn(u32) -> Vec<u8> = if major == 1 { &wide } else { &slim };
        let mut b = b"DRACO".to_vec();
        b.extend([major, minor, 1, 1, 0, 0]);
        b.push(0); // as they are
        b.extend(size(0));
        b.extend([size(4), size(2)].concat());
        b.push(0); // no seams
        b.extend([size(2), size(0)].concat());
        // A triangle on its own, then one to its right: 111, then 101.
        let mut walk = 8u64.to_le_bytes()[..1].to_vec();
        walk[0] = 1;
        walk.extend([0; 7]);
        walk.push(0b101_111);
        // No triangle to start at.
        walk.extend(1u64.to_le_bytes());
        walk.push(0);
        b.extend(size(walk.len() as u32));
        b.extend(walk);
        b.extend(size(0)); // no splits
        if major == 1 {
            b.extend(size(0)); // no holes
        }
        b.extend([1, 0xFF, 0]); // one group, by vertex
        if major == 2 {
            b.push(0); // depth first
        }
        b.extend(size(1));
        b.extend([0, 9, 3, 0, 0]); // positions as they are
        if major == 1 {
            b.push(0);
        }
        b.push(0);
        for v in 0..12 {
            b.extend((v as f32).to_le_bytes());
        }
        let m = open(&b);
        assert_eq!((m.points, m.faces.len()), (4, 2));
        let shared = m.faces[1].iter().filter(|p| m.faces[0].contains(p));
        assert_eq!(shared.count(), 2);
        let mut p = m.attributes[0].values.clone();
        p.sort_by(f32::total_cmp);
        assert_eq!(p, (0..12).map(|v| v as f32).collect::<Vec<_>>());
        for n in 0..b.len() {
            assert!(decode(&b[..n], &Limits::default()).is_err());
        }
    }
}

/// Bits as [`sorted`] reads them, and a tree written the way it is read.
#[derive(Default)]
struct Tree {
    numbers: Vec<bool>,
    rest: Vec<bool>,
    halves: Vec<bool>,
}

impl Tree {
    const BITS: u32 = 5;

    fn put(
        &mut self,
        mut p: Vec<[u32; 4]>,
        last: usize,
        levels: [u32; 4],
        out: &mut Vec<[u32; 4]>,
    ) {
        let axis = (last + 1) % 4;
        let more = Self::BITS - levels[axis];
        if more == 0 {
            out.extend(p);
            return;
        }
        if p.len() <= 2 {
            for p in p {
                for k in (axis..4).chain(0..axis) {
                    let n = Self::BITS - levels[k];
                    self.rest.extend((0..n).rev().map(|i| p[k] >> i & 1 == 1));
                }
                out.push(p);
            }
            return;
        }
        let upper: Vec<_> = p
            .extract_if(.., |p| p[axis] >> (more - 1) & 1 == 1)
            .collect();
        let n = p.len() + upper.len();
        let few = p.len().min(upper.len());
        let k = n / 2 - few;
        self.numbers
            .extend((0..n.ilog2()).rev().map(|i| k >> i & 1 == 1));
        if p.len() != upper.len() {
            self.halves.push(p.len() < upper.len());
        }
        let mut levels = levels;
        levels[axis] += 1;
        for part in [upper, p] {
            if !part.is_empty() {
                self.put(part, axis, levels, out);
            }
        }
    }

    fn words(b: &[bool]) -> Vec<u8> {
        let words = b.chunks(32).map(|c| {
            let bits = c.iter().enumerate();
            bits.fold(0u32, |v, (i, b)| v | u32::from(*b) << (31 - i))
        });
        let mut all: Vec<u32> = words.collect();
        if all.is_empty() {
            all.push(0);
        }
        let n = all.len() as u32 * 4;
        [n].iter()
            .chain(&all)
            .flat_map(|w| w.to_le_bytes())
            .collect()
    }
}

#[test]
fn sorted_points() {
    // Three numbers scaled to real ones and one with a sign.
    let all: Vec<[u32; 4]> = (0..60u32)
        .map(|i| [i * 7 % 32, i * i % 32, i / 2, i % 5])
        .collect();
    let (mut t, mut want) = (Tree::default(), Vec::new());
    t.put(all, 0, [0; 4], &mut want);
    let mut b = b"DRACO\x02\x03\x00\x01\x00\x00".to_vec();
    b.extend(60u32.to_le_bytes());
    b.extend([1, 2, 0, 9, 3, 0, 0, 4, 1, 1, 0, 1, 0]);
    b.extend(5u32.to_le_bytes());
    b.extend(60u32.to_le_bytes());
    for bits in [&t.numbers, &t.rest, &Vec::new(), &t.halves] {
        b.extend(Tree::words(bits));
    }
    for v in [10.0f32, 0.0, -1.0, 62.0] {
        b.extend(v.to_le_bytes());
    }
    b.push(5);
    b.push(3); // from -2 on
    let m = open(&b);
    assert_eq!((m.points, m.faces.len()), (60, 0));
    let p = &m.attributes[0].values;
    for (p, w) in p.chunks(3).zip(&want) {
        let w = [
            w[0] as f32 * 2.0 + 10.0,
            w[1] as f32 * 2.0,
            w[2] as f32 * 2.0 - 1.0,
        ];
        assert_eq!(p, w);
    }
    let last: Vec<f32> = want.iter().map(|w| w[3] as f32 - 2.0).collect();
    assert_eq!(m.attributes[1].values, last);
    let dots = read(&b, &Limits::default()).unwrap();
    assert_eq!(dots.thin.points, 60);
    for n in 0..b.len() {
        assert!(decode(&b[..n], &Limits::default()).is_err());
    }
    // The coding of the versions before is another one.
    b[6] = 2;
    let e = decode(&b, &Limits::default()).err().unwrap();
    assert!(matches!(e, Error::Unsupported(_)));
}

#[test]
fn files_of_their_own() {
    let m = read(&by_hand(), &Limits::default()).unwrap();
    assert_eq!(m.triangle_count(), 2);
    let c = m.colors.as_ref().unwrap();
    assert_eq!((c[0], c[3]), ([255, 0, 0, 255], [0, 0, 255, 255]));
    let m = read(TORUS, &Limits::default()).unwrap();
    assert!(m.uvs.is_some() && m.triangle_count() == open(TORUS).faces.len());
    // The same points without the faces.
    let mut cloud = b"DRACO\x02\x03\x00\x00\x00\x00\x04\x00\x00\x00".to_vec();
    cloud.extend(&by_hand()[20..]);
    let m = read(&cloud, &Limits::default()).unwrap();
    assert_eq!((m.thin.points, m.thin.segments), (4, 0));
}

#[test]
fn damaged_files_are_errors_not_panics() {
    let hand = by_hand();
    let limits = Limits {
        max_triangles: 100_000,
        max_vertices: 100_000,
        ..Limits::default()
    };
    for b in [HOLES, TORUS, TUBE, CUBE, &hand] {
        for n in 0..b.len() {
            assert!(decode(&b[..n], &limits).is_err() || n + 8 > b.len());
        }
        let mut seed = 0x9E37_79B9u64 ^ b.len() as u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..3000 {
            let mut c = b.to_vec();
            for _ in 0..1 + rnd() % 3 {
                let i = (rnd() % c.len() as u64) as usize;
                c[i] = rnd() as u8;
            }
            if let Ok(m) = decode(&c, &limits) {
                assert!(m.faces.iter().flatten().all(|&i| (i as usize) < m.points));
                for a in &m.attributes {
                    assert_eq!(a.values.len(), m.points * a.comps);
                }
            }
        }
    }
}

/// Files the reference encoder wrote, against what the reference decoder made of them.
/// Run by hand with `DRACO_SAMPLES` naming a folder of `x.drc` + `x.ref.json`.
#[test]
fn agrees_with_the_reference() {
    let Ok(dir) = std::env::var("DRACO_SAMPLES") else {
        return;
    };
    let mut wrong = Vec::new();
    for f in std::fs::read_dir(dir).unwrap() {
        let f = f.unwrap().path();
        if f.extension().is_none_or(|e| e != "drc") {
            continue;
        }
        let name = f.file_stem().unwrap().to_string_lossy().into_owned();
        let Ok(text) = std::fs::read(f.with_extension("ref.json")) else {
            println!("{name}: no reference");
            continue;
        };
        let want: serde_json::Value = serde_json::from_slice(&text).unwrap();
        let m = match decode(&std::fs::read(&f).unwrap(), &Limits::default()) {
            Ok(m) => m,
            Err(e) => {
                wrong.push(format!("{name}: {e}"));
                continue;
            }
        };
        let pos = m
            .attributes
            .iter()
            .find(|a| a.kind == Kind::Position)
            .unwrap();
        let idx = want["idx"].as_array().unwrap();
        if idx.len() != m.faces.len() * 3 {
            wrong.push(format!(
                "{name}: {} faces, not {}",
                m.faces.len(),
                idx.len() / 3
            ));
            continue;
        }
        let num = |v: &serde_json::Value| v.as_f64().unwrap() as f32;
        let check = |wrong: &mut Vec<String>,
                     what: &str,
                     a: &Attribute,
                     get: &dyn Fn(usize) -> serde_json::Value| {
            let (mut far, mut n) = (0f32, 0);
            for (c, &p) in m.faces.iter().flatten().enumerate() {
                let w = get(c);
                for (k, w) in w.as_array().unwrap().iter().enumerate() {
                    let d = (a.values[p as usize * a.comps + k] - num(w)).abs();
                    far = far.max(d);
                    n += usize::from(d > 1e-4);
                }
            }
            if n > 0 {
                wrong.push(format!(
                    "{name}: {what} {n} of {} off by {far}",
                    m.faces.len() * 3
                ));
            }
        };
        check(&mut wrong, "points", pos, &|c| {
            want["points"][idx[c].as_u64().unwrap() as usize].clone()
        });
        for (key, kind, comps) in [
            ("normals", Kind::Normal, 3),
            ("st", Kind::Generic, 2),
            ("Texture_uv", Kind::TexCoord, 2),
            ("displayColor", Kind::Generic, 3),
        ] {
            if let Some(w) = want.get(key) {
                let found = |a: &&Attribute| a.kind == kind && a.comps == comps;
                let Some(a) = m.attributes.iter().find(found) else {
                    let kinds: Vec<_> = m.attributes.iter().map(|a| (a.kind, a.comps)).collect();
                    wrong.push(format!("{name}: no {key} in {kinds:?}"));
                    continue;
                };
                check(&mut wrong, key, a, &|c| w[1][c].clone());
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
