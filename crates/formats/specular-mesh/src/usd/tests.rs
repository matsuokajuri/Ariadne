use std::collections::HashMap;

use crate::tests::MapResolver;
use crate::{ImageData, Limits, Mesh, MeshFormat, read};

fn stage() -> Mesh {
    let paint = "mdl 1.4;\nimport ::OmniPBR::*;\nexport material Paint(*) = OmniPBR(\n  \
        diffuse_color_constant: color(1.f, 1.f, 1.f));\nexport material Paint_Red(*)\n = \
        OmniPBR::OmniPBR(\n diffuse_color_constant: color(0.5f, 0.25f, 0.f),\n \
        diffuse_texture: texture_2d(),\n diffuse_tint: color(1.f, 0.5f, 1.f));\n";
    let files = [
        ("materials/Paint.mdl", paint.as_bytes().to_vec()),
        ("tiles/wall.1001.png", b"one".to_vec()),
        ("tiles/wall.1002.png", b"two".to_vec()),
        ("grid.png", b"grid".to_vec()),
    ];
    let files: HashMap<String, Vec<u8>> =
        files.into_iter().map(|(n, b)| (n.to_owned(), b)).collect();
    let bytes = include_bytes!("samples/looks.usda");
    read(
        MeshFormat::Usd,
        bytes,
        &MapResolver(files),
        &Limits::default(),
    )
    .unwrap()
}

/// The material of the triangles all of whose corners pass.
fn on(m: &Mesh, keep: impl Fn([f32; 3]) -> bool) -> &crate::Material {
    let found = m.parts.iter().find(|r| {
        let (first, n) = (r.first as usize * 3, r.count as usize * 3);
        m.indices[first..first + n]
            .chunks_exact(3)
            .any(|t| t.iter().all(|&i| keep(m.positions[i as usize])))
    });
    &m.materials[found.unwrap().material.expect("a material") as usize]
}

fn area(m: &Mesh, keep: impl Fn([f32; 3]) -> bool) -> f64 {
    let at = |i: u32| m.positions[i as usize];
    m.indices
        .chunks_exact(3)
        .map(|t| [at(t[0]), at(t[1]), at(t[2])])
        .filter(|t| t.iter().all(|p| keep(*p)))
        .map(|[a, b, c]| {
            let n = crate::builder::cross(crate::builder::sub(b, a), crate::builder::sub(c, a));
            f64::from(n.iter().map(|v| v * v).sum::<f32>()).sqrt() / 2.0
        })
        .sum()
}

#[test]
fn materials_of_all_kinds() {
    let m = stage();
    assert!(m.notes.is_empty(), "{:?}", m.notes);
    // The module's own numbers; and a class passes its faces and material on.
    assert_eq!(
        on(&m, |p| p[2] == 0.0 && p[0] < 2.0).base_color,
        [0.5, 0.125, 0.0, 1.0]
    );
    assert_eq!(area(&m, |p| p[2] == 1.0), 1.0);
    let picture = |k: usize| match &m.images[k] {
        ImageData::Bytes { bytes, .. } => bytes.clone(),
        ImageData::Missing { name, .. } => panic!("{name}"),
    };
    // One picture for each square of the coordinates, one see-through face.
    let left = on(&m, |p| p[2] == 2.0 && p[0] <= 1.0 && p[1] <= 1.0);
    assert_eq!(picture(left.texture.unwrap() as usize), b"one");
    let right = on(&m, |p| p[2] == 2.0 && p[0] >= 1.0 && p[1] <= 1.0);
    assert_eq!(picture(right.texture.unwrap() as usize), b"two");
    let pane = on(&m, |p| p[2] == 2.0 && p[1] >= 1.0);
    assert_eq!(pane.base_color, [0.1, 0.2, 0.3, 0.35]);
    // Coordinates of another name, scaled, turned and moved before v is turned over.
    let at = m
        .positions
        .iter()
        .position(|p| *p == [1.0, 1.0, 1.0])
        .unwrap();
    let t = m.uvs.as_ref().unwrap()[at];
    assert!(
        (t[0] + 2.5).abs() < 1e-6 && (t[1] + 1.0).abs() < 1e-6,
        "{t:?}"
    );
}

#[test]
fn patches_and_tetrahedra() {
    let m = stage();
    let quarter = area(&m, |p| (10.0..=12.0).contains(&p[0]));
    let right = std::f64::consts::PI * 5.0;
    assert!((quarter - right).abs() < right * 0.01, "{quarter}");
    assert_eq!(
        on(&m, |p| (10.0..=12.0).contains(&p[0])).base_color,
        [1.0, 0.0, 0.0, 1.0]
    );
    let holed = area(&m, |p| (20.0..=30.0).contains(&p[0]));
    assert!((holed - 64.0).abs() < 1e-3, "{holed}");
    // Two that share a side: six of eight triangles.
    let outside = m
        .indices
        .chunks_exact(3)
        .filter(|t| t.iter().all(|&i| m.positions[i as usize][0] >= 40.0));
    assert_eq!(outside.count(), 6);
}

/// The box around what stands between two values of y.
fn between(m: &Mesh, y: std::ops::Range<f32>) -> crate::Bounds {
    let mut b = crate::Bounds::EMPTY;
    for t in m.indices.chunks_exact(3) {
        let p = [t[0], t[1], t[2]].map(|i| m.positions[i as usize]);
        // Only triangles that are there.
        if p.iter().all(|p| y.contains(&p[1])) && p[0] != p[1] {
            p.iter().for_each(|p| b.add(*p));
        }
    }
    b
}

#[test]
fn everything_that_moves() {
    let bytes = include_bytes!("samples/moves.usda");
    let none = MapResolver(HashMap::new());
    let mut m = read(MeshFormat::Usd, bytes, &none, &Limits::default()).unwrap();
    assert_eq!(m.notes, Vec::<String>::new());
    let mesh_at_rest = m.clone();
    let clips = &m.motion.as_ref().unwrap().clips;
    assert_eq!(clips.len(), 1);
    assert!((clips[0].length() - 0.2).abs() < 1e-6);
    let near = |b: crate::Bounds, min: [f32; 3], max: [f32; 3]| {
        let both = b.min.iter().zip(&min).chain(b.max.iter().zip(&max));
        let off = both.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 0.02, "{b:?}, not {min:?} {max:?}");
    };
    let man = |m: &Mesh, right: bool| {
        let mut b = crate::Bounds::EMPTY;
        for p in m
            .positions
            .iter()
            .filter(|p| p[1] < 100.0 && (p[0] > 50.0) == right)
        {
            b.add(*p);
        }
        b
    };
    // The skeleton says where the box is, not the node it is in.
    near(man(&m, false), [-10.0, -5.0, 0.0], [10.0, 5.0, 30.0]);
    near(man(&m, true), [100.0, 0.0, 0.0], [110.0, 10.0, 10.0]);
    // Without a size at first.
    assert_eq!(between(&m, 150.0..250.0), crate::Bounds::EMPTY);
    let soft = between(&m, 290.0..310.0);
    near(
        between(&m, 390.0..410.0),
        [0.0, 400.0, 0.0],
        [1.0, 401.0, 0.0],
    );
    near(
        between(&m, 490.0..510.0),
        [-0.5, 499.5, 9.5],
        [5.5, 500.5, 10.5],
    );

    m.move_to(Some(0), 0.1);
    near(man(&m, false), [-10.0, -5.0, 0.0], [15.0, 5.0, 25.0]);
    near(man(&m, true), [100.0, 0.0, 0.0], [110.0, 10.0, 30.0]);
    // Half round, the long way.
    near(
        between(&m, 150.0..250.0),
        [-6.0, 199.0, -1.0],
        [-4.0, 201.0, 1.0],
    );
    near(
        between(&m, 390.0..410.0),
        [0.0, 400.0, 0.0],
        [4.0, 404.0, 0.0],
    );
    near(
        between(&m, 490.0..510.0),
        [-0.5, 499.5, 4.5],
        [5.5, 500.5, 8.0],
    );

    m.move_to(Some(0), 0.2);
    assert_eq!(between(&m, 150.0..250.0), crate::Bounds::EMPTY);
    // The smooth surface has moved as its control mesh has.
    let wide = between(&m, 290.0..310.0);
    assert!(
        (wide.max[0] - 3.0 * soft.max[0]).abs() < 1e-3,
        "{wide:?} {soft:?}"
    );
    assert!((wide.max[1] - soft.max[1]).abs() < 1e-4);
    assert!(soft.size()[0] < 1.9 && soft.size()[0] > 1.0, "{soft:?}");

    // Lines go with what they are in and with their own points; sparks come and go.
    let r = 0.5 * between(&mesh_at_rest, 690.0..720.0).size()[0];
    let ends = |b: crate::Bounds| [b.min[0], b.max[0], b.max[1], b.max[2]].map(f32::round);
    let dots = |m: &Mesh| {
        let mut b = between(m, 690.0..720.0);
        (b.min, b.max) = (b.min.map(|v| v + r), b.max.map(|v| v - r));
        ends(b)
    };
    assert_eq!(ends(between(&m, 595.0..650.0)), [10.0, 15.0, 610.0, 20.0]);
    assert_eq!(dots(&m), [18.0, 18.0, 700.0, 5.0]);
    m.move_to(Some(0), 0.1);
    assert_eq!(ends(between(&m, 595.0..650.0)), [5.0, 10.0, 605.0, 15.0]);
    assert_eq!(dots(&m), [5.0, 13.0, 700.0, 5.0]);
    m.move_to(None, 0.0);
    assert_eq!(ends(between(&m, 595.0..650.0)), [0.0, 5.0, 600.0, 10.0]);
    assert_eq!(dots(&m), [0.0, 0.0, 700.0, 0.0]);
}
