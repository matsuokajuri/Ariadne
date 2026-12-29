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
