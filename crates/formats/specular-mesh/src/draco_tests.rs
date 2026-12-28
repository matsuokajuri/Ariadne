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
