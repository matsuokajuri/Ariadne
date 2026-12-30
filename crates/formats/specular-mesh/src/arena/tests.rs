//! Every sample is the same box, 20 × 10 × 30, with a letter on each side.

use std::path::Path;

use super::*;
use crate::builder::{cross, sub};
use crate::{Error, MeshFormat, NoResolver, Unit, read};

const PMX: &[u8] = include_bytes!("samples/box.pmx");
const PMD: &[u8] = include_bytes!("samples/box.pmd");
const MD2: &[u8] = include_bytes!("samples/box.md2");
const MD3: &[u8] = include_bytes!("samples/box.md3");
const QUAKE: &[u8] = include_bytes!("samples/quake.mdl");
const HALF: &[u8] = include_bytes!("samples/half.mdl");
const SMD: &[u8] = include_bytes!("samples/box.smd");
const MD5: &[u8] = include_bytes!("samples/box.md5mesh");
const IQM: &[u8] = include_bytes!("samples/box.iqm");
const PSK: &[u8] = include_bytes!("samples/box.psk");
const B3D: &[u8] = include_bytes!("samples/box.b3d");
const MDX: &[u8] = include_bytes!("samples/box.mdx");
const MS3D: &[u8] = include_bytes!("samples/box.ms3d");
const CRATE: &[u8] = include_bytes!("samples/crate.mdl");

const ALL: [(&[u8], MeshFormat); 14] = [
    (PMX, MeshFormat::Mmd),
    (PMD, MeshFormat::Mmd),
    (MD2, MeshFormat::Md2),
    (MD3, MeshFormat::Md3),
    (QUAKE, MeshFormat::Mdl),
    (HALF, MeshFormat::Valve),
    (SMD, MeshFormat::Smd),
    (MD5, MeshFormat::Md5),
    (IQM, MeshFormat::Iqm),
    (PSK, MeshFormat::Psk),
    (B3D, MeshFormat::B3d),
    (MDX, MeshFormat::Mdx),
    (MS3D, MeshFormat::Ms3d),
    (CRATE, MeshFormat::Valve),
];

/// Answers to the names of the pictures and of the parts of the Source model.
struct Beside(&'static str);

impl Resolver for Beside {
    fn read(&self, name: &str, _: usize) -> std::result::Result<Vec<u8>, String> {
        let file = Path::new(name).file_name().and_then(|n| n.to_str());
        match file.unwrap_or(name) {
            "crate.vvd" => Ok(include_bytes!("samples/crate.vvd").to_vec()),
            "crate.dx90.vtx" => Ok(include_bytes!("samples/crate.dx90.vtx").to_vec()),
            n if n == self.0 => Ok(b"a picture".to_vec()),
            _ => Err("not found".into()),
        }
    }
}

/// The corner of the picture at each corner of the front, seen from the front: top left, top
/// right, bottom left, and whether its triangles face us.
fn front(m: &Mesh) {
    // To x right, y up, z towards us.
    let turn = |p: [f32; 3]| match m.up {
        Up::Y => p,
        Up::Z => [p[0], p[2], -p[1]],
    };
    let mut seen = 0;
    for t in m.indices.as_chunks::<3>().0 {
        let p = t.map(|i| turn(m.positions[i as usize]));
        if p.iter().any(|p| (p[2] - 5.0).abs() > 0.1) {
            continue;
        }
        let (a, b) = (sub(p[1], p[0]), sub(p[2], p[0]));
        assert!(cross(a, b)[2] > 0.0, "clockwise");
        for (i, p) in t.iter().zip(p) {
            let uv = m.uvs.as_ref().unwrap()[*i as usize];
            assert!((uv[0] - (p[0] + 10.0) / 20.0).abs() < 0.07, "{uv:?} {p:?}");
            assert!((uv[1] - (30.0 - p[1]) / 30.0).abs() < 0.07, "{uv:?} {p:?}");
            seen += 1;
        }
    }
    assert_eq!(seen, 6);
}

#[test]
fn every_box_is_the_same() {
    for (d, format) in ALL {
        let name = format.name();
        assert_eq!(MeshFormat::sniff(d), Some(format), "{name}");
        let m = read(format, d, &Beside(""), &Limits::default());
        let m = m.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(m.triangle_count(), 12, "{name}");
        assert_eq!(m.unit, Unit::Unknown);
        let mut size = m.bounds.size().map(|v| v.round());
        if m.up == Up::Y {
            size.swap(1, 2);
        }
        assert_eq!(size, [20.0, 10.0, 30.0], "{name}");
        // Quake's skin is twice as wide, its left half for the front.
        let mut m = m;
        if format == MeshFormat::Mdl {
            for uv in m.uvs.as_mut().unwrap() {
                uv[0] *= 2.0;
            }
        }
        front(&m);
    }
}

#[test]
fn pictures_beside_the_model() {
    let worn = |d: &[u8], f, file| {
        let m = read(f, d, &Beside(file), &Limits::default()).unwrap();
        let look = &m.materials[m.parts[0].material.unwrap() as usize];
        match &m.images[look.texture.unwrap() as usize] {
            ImageData::Bytes { .. } => String::new(),
            ImageData::Missing { name, .. } => name.clone(),
        }
    };
    for (d, f, file) in [
        (PMX, MeshFormat::Mmd, "hole.png"),
        (PMD, MeshFormat::Mmd, "face.bmp"),
        (MD2, MeshFormat::Md2, "box.pcx"),
        (MD3, MeshFormat::Md3, "skin.tga"),
        // Kept another way than the model says.
        (MD3, MeshFormat::Md3, "skin.jpg"),
        (SMD, MeshFormat::Smd, "face.bmp"),
        (MD5, MeshFormat::Md5, "face_d.tga"),
        (IQM, MeshFormat::Iqm, "face.bmp"),
        (PSK, MeshFormat::Psk, "face.png"),
        (B3D, MeshFormat::B3d, "face.bmp"),
        (MDX, MeshFormat::Mdx, "face.blp"),
        (MS3D, MeshFormat::Ms3d, "face.bmp"),
        (CRATE, MeshFormat::Valve, "face.vtf"),
    ] {
        assert_eq!(worn(d, f, file), "", "{}", f.name());
        assert_ne!(worn(d, f, "nothing"), "", "{}", f.name());
    }
    for (d, f) in [(QUAKE, MeshFormat::Mdl), (HALF, MeshFormat::Valve)] {
        assert_eq!(worn(d, f, ""), "", "{}", f.name());
    }
}

#[test]
fn what_the_file_says() {
    let m = read(MeshFormat::Mmd, PMX, &NoResolver, &Limits::default()).unwrap();
    assert_eq!(m.title.as_deref(), Some("\u{7bb1}\u{5b50}"));
    assert_eq!(m.materials.len(), 2);
    assert!((m.materials[1].base_color[3] - 0.4).abs() < 1e-6);
    let m = read(MeshFormat::Mmd, PMD, &NoResolver, &Limits::default()).unwrap();
    assert!(m.title.is_some());
    let m = read(MeshFormat::Mdx, MDX, &NoResolver, &Limits::default()).unwrap();
    assert_eq!(m.title.as_deref(), Some("Footman"));
    let m = read(MeshFormat::Iqm, IQM, &NoResolver, &Limits::default()).unwrap();
    assert_eq!(m.colors.unwrap()[0], [255, 200, 200, 255]);
    let m = read(MeshFormat::Valve, HALF, &NoResolver, &Limits::default()).unwrap();
    assert_eq!(m.materials[0].alpha, Alpha::Mask(0.5));
    // Without the files beside it there is nothing to show.
    let e = read(MeshFormat::Valve, CRATE, &NoResolver, &Limits::default());
    assert!(matches!(e, Err(Error::Unsupported(w)) if w.contains("\"crate.vvd\"")));
    // One bone alone shows nothing.
    let e = b"version 1\nnodes\n0 \"a\" -1\nend\nskeleton\ntime 0\n0 0 0 0 0 0 0\nend\n";
    let e = read(MeshFormat::Smd, e, &NoResolver, &Limits::default());
    assert!(matches!(e, Err(Error::Unsupported(_))));
}

#[test]
fn damaged_files_do_no_harm() {
    let small = Limits {
        max_triangles: 100_000,
        max_vertices: 100_000,
        ..Limits::default()
    };
    for (d, f) in ALL {
        let step = (d.len() / 400).max(1);
        for n in (0..d.len()).step_by(step) {
            let _ = read(f, &d[..n], &Beside(""), &small);
            let mut v = d.to_vec();
            for change in [0xFF, 0x80, 0x01] {
                v[n] = d[n] ^ change;
                let _ = read(f, &v, &Beside(""), &small);
            }
        }
    }
}

/// One triangle in two frames as 3D GameStudio writes them.
fn studio(version: u8, kind: u32, picture: &[u8], fine: bool) -> Vec<u8> {
    let mut d = vec![b'M', b'D', b'L', version];
    let long = |v: &[u32], d: &mut Vec<u8>| v.iter().for_each(|v| d.extend(v.to_le_bytes()));
    long(&[0], &mut d);
    for v in [2.0f32, 1.0, 1.0, -1.0, 0.0, 0.0, 9.0, 0.0, 0.0, 0.0] {
        d.extend(v.to_le_bytes());
    }
    // One picture of two by one, three vertices, a triangle, two frames, three places.
    long(&[1, 2, 1, 3, 1, 2, 3, 0, 0, kind], &mut d);
    if version == b'5' {
        long(&[2, 1], &mut d);
    }
    d.extend(picture);
    for v in [0u16, 0, 1, 0, 0, 1, 0, 1, 2, 0, 1, 2] {
        d.extend(v.to_le_bytes());
    }
    for (name, high) in [("run1", 0u8), ("run2", 10)] {
        long(&[if fine { 2 } else { 0 }], &mut d);
        d.extend([0; 16].iter().take(if fine { 16 } else { 8 }));
        let mut own = name.as_bytes().to_vec();
        own.resize(16, 0);
        d.extend(own);
        for v in [[0, 0, high], [0, 4, high], [4, 0, high]] {
            if fine {
                v.iter().for_each(|v| d.extend(u16::from(*v).to_le_bytes()));
                d.extend([0, 0]);
            } else {
                d.extend(v);
                d.push(0);
            }
        }
    }
    d
}

#[test]
fn game_studio() {
    let red = [0x00, 0xF8, 0xE0, 0x07];
    for d in [
        studio(b'3', 2, &red, false),
        studio(b'4', 3, &[0x00, 0xFF, 0xF0, 0xF0], true),
        studio(b'5', 5, &[0, 0, 255, 255, 0, 255, 0, 255], true),
    ] {
        assert!(crate::quake::is_mdl(&d));
        let m = read(MeshFormat::Mdl, &d, &NoResolver, &Limits::default()).unwrap();
        assert_eq!(m.indices.len(), 3);
        assert!(m.positions.contains(&[7.0, 0.0, 0.0]), "{:?}", m.positions);
        let uvs = m.uvs.as_ref().unwrap();
        assert!(uvs.contains(&[0.75, 0.5]), "{uvs:?}");
        let motion = m.motion.as_ref().unwrap();
        assert_eq!(motion.clips[0].name, "run");
        let crate::ImageData::Bytes { bytes: own, .. } = &m.images[0] else {
            panic!("no picture");
        };
        // Red, and green beside it.
        assert_eq!(own[own.len() - 8..], [0, 0, 255, 255, 0, 255, 0, 255]);
        for n in 0..d.len() {
            let _ = read(MeshFormat::Mdl, &d[..n], &NoResolver, &Limits::default());
        }
    }
}
