use std::collections::HashMap;

use crate::fixtures;
use crate::*;

mod strokes;

/// Side files from memory.
pub(crate) struct MapResolver(pub HashMap<String, Vec<u8>>);

impl Resolver for MapResolver {
    fn read(&self, name: &str, max: usize) -> std::result::Result<Vec<u8>, String> {
        let rel = safe_relative(name).ok_or("unsafe")?;
        let key = rel.to_string_lossy().replace('\\', "/");
        match self.0.get(&key) {
            Some(b) if b.len() <= max => Ok(b.clone()),
            Some(_) => Err("too large".into()),
            None => Err("not found".into()),
        }
    }
}

fn map(files: &[(&str, Vec<u8>)]) -> MapResolver {
    MapResolver(
        files
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    )
}

fn read_ok(format: MeshFormat, bytes: &[u8], r: &dyn Resolver) -> Mesh {
    match read(format, bytes, r, &Limits::default()) {
        Ok(m) => m,
        Err(e) => panic!("{format:?}: {e}"),
    }
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|c| (a[c] - b[c]).abs() < 1e-4)
}

fn check_invariants(m: &Mesh) {
    let n = m.positions.len();
    assert_eq!(m.normals.len(), n);
    assert!(m.indices.len().is_multiple_of(3));
    assert!(m.indices.iter().all(|&i| (i as usize) < n));
    if let Some(c) = &m.colors {
        assert_eq!(c.len(), n);
    }
    if let Some(u) = &m.uvs {
        assert_eq!(u.len(), n);
    }
    for nm in &m.normals {
        let l = (nm[0] * nm[0] + nm[1] * nm[1] + nm[2] * nm[2]).sqrt();
        assert!((l - 1.0).abs() < 1e-3, "normal {nm:?}");
    }
    let total: u32 = m.parts.iter().map(|p| p.count).sum();
    assert_eq!(total as usize, m.triangle_count());
    let mut next = 0;
    for p in &m.parts {
        assert_eq!(p.first, next);
        next += p.count;
        if let Some(mi) = p.material {
            assert!((mi as usize) < m.materials.len());
        }
    }
    for mat in &m.materials {
        if let Some(t) = mat.texture {
            assert!((t as usize) < m.images.len());
        }
    }
}

#[test]
fn stl_binary_cube() {
    let m = read_ok(MeshFormat::Stl, &fixtures::stl_binary(2.0), &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 12);
    assert_eq!(m.vertex_count(), 8, "corners welded");
    assert!(close(m.bounds.min, [0.0; 3]) && close(m.bounds.max, [2.0; 3]));
    assert!(m.flat);
    assert_eq!(m.unit, Unit::Unknown);
    assert_eq!(m.up, Up::Z);
    assert_eq!(m.title.as_deref(), Some("cube model"));
}

#[test]
fn stl_ascii_cube() {
    let m = read_ok(MeshFormat::Stl, &fixtures::stl_ascii(), &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 12);
    assert_eq!(m.vertex_count(), 8);
    assert_eq!(m.title.as_deref(), Some("cube"));
    assert!(close(m.bounds.max, [1.0; 3]));
}

#[test]
fn stl_binary_starting_with_solid_is_binary() {
    let mut b = fixtures::stl_binary(1.0);
    b[..6].copy_from_slice(b"solid ");
    let m = read_ok(MeshFormat::Stl, &b, &NoResolver);
    assert_eq!(m.triangle_count(), 12);
}

/// Windows opens lists of certificates with the same extension.
#[test]
fn other_files_are_not_stl() {
    let b: Vec<u8> = (0..4000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let b = [&[0x30, 0x82, 0x0F, 0x9C, 6, 9][..], &b].concat();
    assert!(read(MeshFormat::Stl, &b, &NoResolver, &Limits::default()).is_err());
}

#[test]
fn stl_colours_viscam() {
    let mut b = fixtures::stl_binary(1.0);
    // Face 0: bit 15 set, pure red (VisCAM: red in bits 10..14).
    let at = 84 + 48;
    b[at..at + 2].copy_from_slice(&(0x8000u16 | (31 << 10)).to_le_bytes());
    let m = read_ok(MeshFormat::Stl, &b, &NoResolver);
    check_invariants(&m);
    let c = m.colors.as_ref().unwrap();
    assert_eq!(c[m.indices[0] as usize], [255, 0, 0, 255]);
    assert_eq!(c[m.indices[3] as usize], [255, 255, 255, 255]);
}

#[test]
fn stl_truncated_keeps_whole_triangles() {
    let b = fixtures::stl_binary(1.0);
    let m = read_ok(MeshFormat::Stl, &b[..84 + 50 * 5 + 20], &NoResolver);
    assert_eq!(m.triangle_count(), 5);
    assert!(m.notes.iter().any(|n| n.contains("cut short")));
}

#[test]
fn obj_with_mtl_and_texture() {
    let r = map(&[
        ("cube.mtl", fixtures::mtl()),
        ("tex.png", b"PNGDATA".to_vec()),
    ]);
    let m = read_ok(MeshFormat::Obj, &fixtures::obj(), &r);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 12);
    assert_eq!(m.materials.len(), 2);
    assert_eq!(m.materials[0].name, "red");
    assert!(close(
        [
            m.materials[0].base_color[0],
            m.materials[0].base_color[1],
            m.materials[0].base_color[2]
        ],
        [1.0, 0.0, 0.0]
    ));
    let t = m.materials[1].texture.expect("texture") as usize;
    assert_eq!(
        m.images[t],
        ImageData::Bytes {
            bytes: b"PNGDATA".to_vec(),
            mime: None
        }
    );
    assert!(m.uvs.is_some());
    assert_eq!(m.up, Up::Y);
    assert!(m.flat, "no normals and no smoothing groups");
    assert_eq!(m.parts.len(), 2);
    assert_eq!(m.parts[0].count, 4);
    assert_eq!(m.parts[1].count, 8);
    assert_eq!(m.title.as_deref(), Some("Cube"));
}

#[test]
fn obj_missing_side_files_are_noted() {
    let m = read_ok(MeshFormat::Obj, &fixtures::obj(), &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 12);
    assert!(m.notes.iter().any(|n| n.contains("cube.mtl")));
}

#[test]
fn obj_texture_outside_folder_is_refused() {
    let mtl = b"newmtl a\nmap_Kd ../../etc/passwd\nnewmtl b\nmap_Kd /etc/passwd\nnewmtl c\nmap_Kd http://example.com/x.png\n";
    let obj = b"mtllib m.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl a\nf 1 2 3\nusemtl b\nf 1 2 3\nusemtl c\nf 1 2 3\n";
    let r = map(&[("m.mtl", mtl.to_vec()), ("etc/passwd", b"x".to_vec())]);
    let m = read_ok(MeshFormat::Obj, obj, &r);
    check_invariants(&m);
    assert_eq!(m.images.len(), 3);
    assert!(
        m.images
            .iter()
            .all(|i| matches!(i, ImageData::Missing { .. }))
    );
}

#[test]
fn obj_normals_and_colours() {
    let obj = b"v 0 0 0 1 0 0\nv 1 0 0 0 1 0\nv 0 1 0 0 0 1\nvn 0 0 2\nf 1//1 2//1 3//1\n";
    let m = read_ok(MeshFormat::Obj, obj, &NoResolver);
    check_invariants(&m);
    assert!(m.file_normals);
    assert!(!m.flat);
    assert!(close(m.normals[0], [0.0, 0.0, 1.0]));
    assert_eq!(m.colors.as_ref().unwrap()[1], [0, 255, 0, 255]);
}

#[test]
fn obj_bad_indices_skip_faces() {
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nf 1 2 9\nf 0 1 2\nf -4 1 2\nf a b c\n";
    let m = read_ok(MeshFormat::Obj, obj, &NoResolver);
    assert_eq!(m.triangle_count(), 1);
    assert!(m.notes.iter().any(|n| n.contains("4 unreadable")));
}

#[test]
fn ply_all_encodings() {
    for f in ["ascii", "binary_little_endian", "binary_big_endian"] {
        let m = read_ok(MeshFormat::Ply, &fixtures::ply(f), &NoResolver);
        check_invariants(&m);
        assert_eq!(m.triangle_count(), 12, "{f}");
        assert_eq!(m.vertex_count(), 24, "{f}");
        assert!(close(m.bounds.max, [1.0; 3]), "{f}");
        assert_eq!(m.colors.as_ref().unwrap()[1], [30, 128, 225, 255], "{f}");
    }
}

#[test]
fn ply_with_carriage_returns_alone() {
    let mut b = b"ply\rformat binary_little_endian 1.0\relement vertex 3\rproperty float x\r\
                  property float y\rproperty float z\relement face 1\r\
                  property list uchar uchar vertex_indices\rend_header\r"
        .to_vec();
    // The first byte of the body looks like the other half of a line break.
    for v in [
        f32::from_bits(0x3F80_000A),
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ] {
        b.extend(v.to_le_bytes());
    }
    b.extend([3, 0, 1, 2]);
    let m = read_ok(MeshFormat::Ply, &b, &NoResolver);
    assert_eq!(m.triangle_count(), 1);
    assert!(close(m.bounds.max, [1.0; 3]));
}

/// Version 1: things under names, one stride for each accessor, several meshes in a node.
#[test]
fn gltf_of_the_first_version() {
    let json = r#"{"asset":{"version":"1.0"},
"accessors":{
 "p":{"bufferView":"v","byteOffset":0,"byteStride":12,"componentType":5126,"count":3,"type":"VEC3"},
 "i":{"bufferView":"v","byteOffset":36,"byteStride":0,"componentType":5123,"count":3,"type":"SCALAR"}},
"bufferViews":{"v":{"buffer":"BUFFER","byteOffset":0,"byteLength":42}},
"buffers":{"BUFFER":{"byteLength":42,"uri":"URI"}},
"materials":{"red":{"name":"Red","values":{"diffuse":[1,0,0,1]}}},
"meshes":{"a":{"primitives":[{"attributes":{"POSITION":"p"},"indices":"i","material":"red"}]},
          "b":{"primitives":[{"attributes":{"POSITION":"p"},"indices":"i","mode":4}]}},
"nodes":{"top":{"children":["low"],"translation":[0,0,2]},"low":{"meshes":["a","b"]}},
"scene":"s","scenes":{"s":{"nodes":["top"]}}}"#;
    let body = "AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIA";
    let uri = format!("data:application/octet-stream;base64,{body}");
    let text = json.replace("URI", &uri);
    let m = read_ok(MeshFormat::Gltf, text.as_bytes(), &NoResolver);
    assert_eq!(m.triangle_count(), 2);
    assert!(close(m.bounds.max, [1.0, 1.0, 2.0]) && close(m.bounds.min, [0.0, 0.0, 2.0]));
    let red = m.materials.iter().find(|m| m.name == "Red").unwrap();
    assert_eq!(red.base_color, [1.0, 0.0, 0.0, 1.0]);
    // The binary file: the text, then the body.
    let text = json
        .replace("BUFFER", "binary_glTF")
        .replace("URI", "data:,");
    let mut b = b"glTF".to_vec();
    for v in [1, (20 + text.len() + 42) as u32, text.len() as u32, 0] {
        b.extend(v.to_le_bytes());
    }
    b.extend(text.as_bytes());
    for v in [0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        b.extend(v.to_le_bytes());
    }
    b.extend([0, 0, 1, 0, 2, 0]);
    let m = read_ok(MeshFormat::Glb, &b, &NoResolver);
    assert_eq!(m.triangle_count(), 2);
    b.truncate(40);
    assert!(crate::read(MeshFormat::Glb, &b, &NoResolver, &Limits::default()).is_err());
}

/// A file without normals: a box keeps its edges, a gently bent sheet stays smooth, and a
/// colour goes along with the vertices made for each side.
#[test]
fn sharp_edges_without_normals() {
    let head = "ply\nformat ascii 1.0\nelement vertex 8\nproperty float x\nproperty float y\n\
                property float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\n\
                element face 6\nproperty list uchar int vertex_indices\nend_header\n";
    let mut text = head.to_owned();
    for i in 0..8 {
        text += &format!("{} {} {} {} 0 0\n", i & 1, i >> 1 & 1, i >> 2, i * 20);
    }
    text += "4 0 2 3 1\n4 4 5 7 6\n4 0 1 5 4\n4 2 6 7 3\n4 0 4 6 2\n4 1 3 7 5\n";
    let m = read_ok(MeshFormat::Ply, text.as_bytes(), &map(&[]));
    assert_eq!((m.positions.len(), m.triangle_count()), (24, 12));
    assert!(!m.file_normals && !m.flat);
    for n in &m.normals {
        assert!(n.iter().filter(|v| v.abs() > 0.999).count() == 1, "{n:?}");
    }
    let colors = m.colors.as_ref().unwrap();
    assert_eq!(colors.len(), 24);
    for (p, c) in m.positions.iter().zip(colors) {
        let own = p[0] + p[1] * 2.0 + p[2] * 4.0;
        assert_eq!(f32::from(c[0]), own * 20.0);
    }
    let bent = "OFF\n6 2 0\n0 0 0\n0 1 0\n1 0 0\n1 1 0\n2 0 0.5\n2 1 0.5\n4 0 2 3 1\n4 2 4 5 3\n";
    let m = read_ok(MeshFormat::Off, bent.as_bytes(), &map(&[]));
    assert_eq!(m.positions.len(), 6);
}

#[test]
fn ply_point_cloud_is_refused() {
    let b = b"ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nproperty float y\nproperty float z\nend_header\n0 0 0\n";
    assert!(matches!(
        read(MeshFormat::Ply, b, &NoResolver, &Limits::default()),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn ply_huge_count_is_refused_without_allocating() {
    let b = b"ply\nformat binary_little_endian 1.0\nelement vertex 4000000000\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n";
    assert!(read(MeshFormat::Ply, b, &NoResolver, &Limits::default()).is_err());
}

fn check_two_cubes(m: &Mesh) {
    check_invariants(m);
    assert_eq!(m.triangle_count(), 24);
    // Cube 1 at x 2..3; cube 2 scaled 2, turned 90° about z: x -2..0, y 0..2.
    assert!(close(m.bounds.min, [-2.0, 0.0, 0.0]), "{:?}", m.bounds);
    assert!(close(m.bounds.max, [3.0, 2.0, 2.0]), "{:?}", m.bounds);
    assert_eq!(m.unit, Unit::Metre);
    assert_eq!(m.up, Up::Y);
    assert!(m.flat, "no normals: flat");
    assert_eq!(m.materials.len(), 1);
    assert_eq!(m.materials[0].name, "Blue");
    assert!((m.materials[0].base_color[2] - 0.9).abs() < 1e-6);
    assert_eq!(m.title.as_deref(), Some("Cubes"));
    assert_eq!(m.generator.as_deref(), Some("specular tests"));
}

#[test]
fn gltf_embedded_buffer() {
    let m = read_ok(MeshFormat::Gltf, &fixtures::gltf_embedded(), &NoResolver);
    check_two_cubes(&m);
}

#[test]
fn gltf_side_buffer() {
    let (g, bin) = fixtures::gltf_side();
    let m = read_ok(MeshFormat::Gltf, &g, &map(&[("cube.bin", bin)]));
    check_two_cubes(&m);
    // Without the side file there is nothing to show.
    assert!(read(MeshFormat::Gltf, &g, &NoResolver, &Limits::default()).is_err());
}

#[test]
fn glb_container() {
    let b = fixtures::glb();
    assert_eq!(MeshFormat::sniff(&b), Some(MeshFormat::Glb));
    let m = read_ok(MeshFormat::Glb, &b, &NoResolver);
    check_two_cubes(&m);
}

/// A node that is not to be seen, and what hangs on it.
#[test]
fn gltf_hidden_nodes() {
    let bytes = [[0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let bytes: Vec<u8> = bytes
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let bytes: String = bytes.iter().map(|b| format!("%{b:02x}")).collect();
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"extensionsRequired":["KHR_node_visibility"],
        "buffers":[{{"byteLength":36,"uri":"data:application/octet-stream,{bytes}"}}],
        "bufferViews":[{{"buffer":0,"byteLength":36}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
        "nodes":[{{"mesh":0}},{{"mesh":0,"children":[2],
            "extensions":{{"KHR_node_visibility":{{"visible":false}}}}}},{{"mesh":0}}],
        "scenes":[{{"nodes":[0,1]}}]}}"#
    );
    let m = read_ok(MeshFormat::Gltf, doc.as_bytes(), &NoResolver);
    assert_eq!(m.triangle_count(), 1);
    assert_eq!(m.notes, ["1 hidden objects are not shown"]);
}

#[test]
fn glb_without_chunk_padding() {
    // The fixture with its JSON padding taken out and an odd length (as some writers do).
    let b = fixtures::glb();
    let jlen = u32::from_le_bytes([b[12], b[13], b[14], b[15]]) as usize;
    let mut json = b[20..20 + jlen].to_vec();
    while json.last() == Some(&b' ') {
        json.pop();
    }
    if json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let rest = &b[20 + jlen..];
    let total = 20 + json.len() + rest.len();
    let mut out = b[..8].to_vec();
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&b[16..20]);
    out.extend_from_slice(&json);
    out.extend_from_slice(rest);
    let m = read_ok(MeshFormat::Glb, &out, &NoResolver);
    check_two_cubes(&m);
}

#[test]
fn obj_missing_uv_and_normal_indices_drop_the_attribute() {
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\nf 1/1/5 3/3/5 2/2/5\n";
    let m = read_ok(MeshFormat::Obj, obj, &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 2);
    assert!(m.uvs.is_none());
}

fn area(m: &Mesh) -> f32 {
    let of = |t: &[u32; 3]| {
        let [a, b, c] = t.map(|i| m.positions[i as usize]);
        let (u, v) = (
            [0, 1, 2].map(|i| b[i] - a[i]),
            [0, 1, 2].map(|i| c[i] - a[i]),
        );
        let n =
            [0, 1, 2].map(|i| u[(i + 1) % 3] * v[(i + 2) % 3] - u[(i + 2) % 3] * v[(i + 1) % 3]);
        n.iter().map(|c| c * c).sum::<f32>().sqrt() / 2.0
    };
    m.indices.as_chunks::<3>().0.iter().map(of).sum()
}

#[test]
fn obj_free_form_surfaces() {
    let free = |text: &str| {
        let m = read_ok(MeshFormat::Obj, text.as_bytes(), &NoResolver);
        check_invariants(&m);
        assert!(m.notes.is_empty(), "{:?}", m.notes);
        m
    };
    let near = |got: f32, want: f32, by: f32| assert!((got - want).abs() < by, "{got} {want}");
    // A quarter of a cylinder: rational across, straight along; u goes round it.
    let w = std::f32::consts::FRAC_1_SQRT_2;
    let quarter = format!(
        "v 1 0 0\nv 1 1 0 {w}\nv 0 1 0\nv 1 0 2\nv 1 1 2 {w}\nv 0 1 2\n\
         cstype rat bezier\ndeg 2 1\nsurf 0 1 0 1 1 2 3 4 5 6\nparm u 0 1\nparm v 0 1\nend\n"
    );
    let m = free(&quarter);
    near(area(&m), std::f32::consts::PI, 0.01);
    for (p, n) in m.positions.iter().zip(&m.normals) {
        near(p[0].hypot(p[1]), 1.0, 1e-3);
        near(p[0] * n[0] + p[1] * n[1], 1.0, 1e-3);
    }
    // Half of it, asked for by its range.
    near(
        area(&free(&quarter.replace("surf 0 1 0 1", "surf 0 1 0 0.5"))),
        std::f32::consts::FRAC_PI_2,
        0.01,
    );
    // A flat B-spline of ten by ten with an outline and a hole, and a plain face besides.
    let trimmed = "v 0 0 0\nv 10 0 0\nv 0 10 0\nv 10 10 0\nf 1 2 4\n\
         vp 0.1 0.1\nvp 0.9 0.1\nvp 0.9 0.9\nvp 0.1 0.9\n\
         vp 0.4 0.4\nvp 0.4 0.6\nvp 0.6 0.6\nvp 0.6 0.4\n\
         cstype bspline\ndeg 1\n\
         curv2 1 2 3 4 1\nparm u 0 0 1 2 3 4 4\nend\n\
         curv2 5 6 7 8 5\nparm u 0 0 1 2 3 4 4\nend\n\
         deg 1 1\nsurf 0 1 0 1 1 2 3 4\nparm u 0 0 1 1\nparm v 0 0 1 1\n\
         trim 0 4 1\nhole 0 4 2\nend\n";
    near(area(&free(trimmed)), 50.0 + 64.0 - 4.0, 0.01);
    let only_hole = trimmed.replace("trim 0 4 1\n", "");
    near(area(&free(&only_hole)), 50.0 + 100.0 - 4.0, 0.01);
}

#[test]
fn obj_free_form_curves() {
    // A parabola, and a cardinal spline through the two middle ones of its points.
    let text = "v 0 0 0\nv 1 2 0\nv 2 0 0\nv 3 0 0\ncstype bezier\ndeg 2\n\
         curv 0 1 1 2 3\nparm u 0 1\nend\n\
         cstype cardinal\ndeg 3\ncurv 0 1 1 2 3 4\nparm u 0 1\nend\n";
    let m = read_ok(MeshFormat::Obj, text.as_bytes(), &NoResolver);
    assert!(m.thin.segments > 8, "{}", m.thin.segments);
    assert!((m.bounds.max[1] - 2.0).abs() < 0.1, "{:?}", m.bounds);
    assert!(m.bounds.max[0] < 2.1, "{:?}", m.bounds);
    // One given by a matrix of its own is counted.
    let other = format!("{text}cstype bmatrix\ndeg 1\ncurv 0 1 1 2\nparm u 0 1\nend\n");
    let m = read_ok(MeshFormat::Obj, other.as_bytes(), &NoResolver);
    assert_eq!(m.notes, ["1 free-form curves or surfaces are not shown"]);
}

#[test]
fn obj_line_continuation() {
    let obj = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\r\nf 1 2 \\\r\n3 \\\n4\nf 1 \\x 2 3\n";
    let m = read_ok(MeshFormat::Obj, obj, &NoResolver);
    check_invariants(&m);
    // The quad joined (2 triangles); the stray backslash mid-line spoils only its face.
    assert_eq!(m.triangle_count(), 2);
}

/// A glTF file of one Draco-compressed primitive (positions, normals and texture coordinates
/// of the reference encoder's torus) placed twice; `plain`: with an uncompressed triangle for
/// readers that do not know the extension.
fn gltf_draco(data: &[u8], plain: bool) -> Vec<u8> {
    let mut bin = data.to_vec();
    bin.resize(bin.len().next_multiple_of(4), 0);
    let at = bin.len();
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend(v.to_le_bytes());
    }
    let ids = crate::draco::decode(
        include_bytes!("../tests/data/draco/mid_nT8.drc"),
        &Limits::default(),
    )
    .unwrap();
    let id = |k| ids.attributes.iter().find(|a| a.kind == k).unwrap().id;
    let view = if plain { r#""bufferView":1,"# } else { "" };
    format!(
        r#"{{"asset":{{"version":"2.0"}},"extensionsUsed":["KHR_draco_mesh_compression"],
        "extensionsRequired":["KHR_draco_mesh_compression"],
        "scenes":[{{"nodes":[0,1]}}],"nodes":[{{"mesh":0}},{{"mesh":0,"translation":[5,0,0]}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},
        "extensions":{{"KHR_draco_mesh_compression":{{"bufferView":0,
        "attributes":{{"POSITION":{},"NORMAL":{},"TEXCOORD_0":{}}}}}}}}}]}}],
        "accessors":[{{{view}"componentType":5126,"count":3,"type":"VEC3"}},
        {{{view}"componentType":5126,"count":3,"type":"VEC3"}},
        {{{view}"componentType":5126,"count":3,"type":"VEC2"}}],
        "bufferViews":[{{"buffer":0,"byteLength":{}}},
        {{"buffer":0,"byteOffset":{at},"byteLength":36}}],
        "buffers":[{{"byteLength":{},"uri":"data:application/octet-stream;base64,{}"}}]}}"#,
        id(crate::draco::Kind::Position),
        id(crate::draco::Kind::Normal),
        id(crate::draco::Kind::TexCoord),
        data.len(),
        bin.len(),
        fixtures::base64(&bin),
    )
    .into_bytes()
}

#[test]
fn gltf_draco_primitives() {
    let data = include_bytes!("../tests/data/draco/mid_nT8.drc");
    let m = read_ok(MeshFormat::Gltf, &gltf_draco(data, false), &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 2 * 1190);
    assert!(m.notes.is_empty(), "{:?}", m.notes);
    assert!(m.file_normals && m.uvs.is_some());
    assert!((m.bounds.min[0] + 1.4).abs() < 0.02 && (m.bounds.max[0] - 6.4).abs() < 0.02);
    // Damaged: the plain copy where there is one, else what is wrong is said.
    let cut = &data[..data.len() / 2];
    let m = read_ok(MeshFormat::Gltf, &gltf_draco(cut, true), &NoResolver);
    assert_eq!(m.triangle_count(), 2);
    let e = read(
        MeshFormat::Gltf,
        &gltf_draco(cut, false),
        &NoResolver,
        &Limits::default(),
    );
    assert!(e.unwrap_err().to_string().contains("Draco"));
}

#[test]
fn gltf_network_uri_never_fetched() {
    let j = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"https://example.com/a.bin","byteLength":4}]}"#;
    struct Panics;
    impl Resolver for Panics {
        fn read(&self, name: &str, _: usize) -> std::result::Result<Vec<u8>, String> {
            assert!(safe_relative(name).is_none(), "{name}");
            Err("refused".into())
        }
    }
    assert!(read(MeshFormat::Gltf, j, &Panics, &Limits::default()).is_err());
}

#[test]
fn gltf_meshopt_fallback_buffer_is_neither_read_nor_noted() {
    // The embedded fixture plus a fallback buffer that no view uses (as gltfpack writes it).
    let mut doc: serde_json::Value = serde_json::from_slice(&fixtures::gltf_embedded()).unwrap();
    doc["buffers"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "uri": "fallback.bin", "byteLength": 4096,
            "extensions": {"EXT_meshopt_compression": {"fallback": true}}
        }));
    struct Panics;
    impl Resolver for Panics {
        fn read(&self, name: &str, _: usize) -> std::result::Result<Vec<u8>, String> {
            panic!("{name} read");
        }
    }
    let m = read_ok(
        MeshFormat::Gltf,
        &serde_json::to_vec(&doc).unwrap(),
        &Panics,
    );
    check_two_cubes(&m);
    assert!(m.notes.is_empty(), "{:?}", m.notes);
}

#[test]
fn threemf_package() {
    let b = fixtures::threemf();
    let m = read_ok(MeshFormat::ThreeMf, &b, &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 24);
    assert_eq!(m.unit, Unit::Centimetre);
    assert_eq!(m.up, Up::Z);
    assert!(close(m.bounds.min, [0.0; 3]));
    assert!(close(m.bounds.max, [4.0, 1.0, 1.0]));
    assert_eq!(m.title.as_deref(), Some("Cube & Co"));
    assert_eq!(m.materials.len(), 1);
    assert_eq!(m.materials[0].name, "Red");
    let colors = m
        .colors
        .as_ref()
        .expect("colour group gives vertex colours");
    assert!(colors.contains(&[0, 255, 0, 255]));
    assert!(colors.contains(&[0, 0, 255, 255]));
}

#[test]
fn safe_relative_paths() {
    for bad in [
        "",
        "/etc/passwd",
        "\\\\server\\share\\x.png",
        "C:\\x.png",
        "c:/x.png",
        "http://example.com/x.png",
        "file:///etc/passwd",
        "data:image/png;base64,AAAA",
        "../x.png",
        "a/../../x.png",
        "..",
        ".",
    ] {
        assert!(safe_relative(bad).is_none(), "{bad:?}");
    }
    for (ok, want) in [
        ("x.png", "x.png"),
        ("tex/x.png", "tex/x.png"),
        ("tex\\x.png", "tex/x.png"),
        ("./a/../x.png", "x.png"),
        ("my file.png", "my file.png"),
    ] {
        // Compared as paths: joined with the platform's separator.
        assert_eq!(
            safe_relative(ok),
            Some(std::path::PathBuf::from(want)),
            "{ok:?}"
        );
    }
}

#[test]
fn caps_are_enforced() {
    let limits = Limits {
        max_triangles: 5,
        ..Limits::default()
    };
    for (f, b) in [
        (MeshFormat::Stl, fixtures::stl_binary(1.0)),
        (MeshFormat::Stl, fixtures::stl_ascii()),
        (MeshFormat::Ply, fixtures::ply("ascii")),
        (MeshFormat::Glb, fixtures::glb()),
        (MeshFormat::ThreeMf, fixtures::threemf()),
    ] {
        assert!(
            matches!(read(f, &b, &NoResolver, &limits), Err(Error::TooLarge(_))),
            "{f:?}"
        );
    }
}

#[test]
fn torus_knot_and_preview() {
    let m = fixtures::torus_knot(64, 12);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 64 * 12 * 2);
    let img = preview::render(&m, &[], 64, 48);
    assert_eq!(img.len(), 64 * 48 * 4);
    let opaque = img.chunks_exact(4).filter(|p| p[3] == 255).count();
    assert!(opaque > 64 * 48 / 6, "{opaque}");
    // Corners are background.
    assert_eq!(img[3], 0);
}

#[test]
fn preview_of_every_fixture() {
    let r = map(&[("cube.mtl", fixtures::mtl())]);
    for (f, b) in all_fixtures() {
        let m = read_ok(f, &b, &r);
        let img = preview::render(&m, &[], 32, 32);
        assert!(img.chunks_exact(4).any(|p| p[3] == 255), "{f:?}");
    }
}

fn all_fixtures() -> Vec<(MeshFormat, Vec<u8>)> {
    vec![
        (MeshFormat::Stl, fixtures::stl_binary(1.0)),
        (MeshFormat::Stl, fixtures::stl_ascii()),
        (MeshFormat::Obj, fixtures::obj()),
        (MeshFormat::Ply, fixtures::ply("ascii")),
        (MeshFormat::Ply, fixtures::ply("binary_little_endian")),
        (MeshFormat::Ply, fixtures::ply("binary_big_endian")),
        (MeshFormat::Gltf, fixtures::gltf_embedded()),
        (MeshFormat::Glb, fixtures::glb()),
        (MeshFormat::ThreeMf, fixtures::threemf()),
        (MeshFormat::Usd, fixtures::usda()),
        (MeshFormat::Usdz, fixtures::usdz()),
        (MeshFormat::Dae, fixtures::dae()),
        (MeshFormat::ThreeDs, fixtures::three_ds()),
        (MeshFormat::Lwo, fixtures::lwo()),
        (MeshFormat::Fbx, fixtures::fbx()),
        (MeshFormat::Fbx, fixtures::fbx_ascii()),
    ]
}

/// Outward faces: every triangle's normal points away from its cube's centre.
fn outward(m: &Mesh, centre_of: impl Fn([f32; 3]) -> [f32; 3]) -> bool {
    m.indices.chunks_exact(3).all(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.positions[i as usize]);
        let n = crate::builder::cross(crate::builder::sub(b, a), crate::builder::sub(c, a));
        let mid = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0);
        let o = centre_of(mid);
        let d = [0, 1, 2].map(|k| mid[k] - o[k]);
        n[0] * d[0] + n[1] * d[1] + n[2] * d[2] > 0.0
    })
}

#[test]
fn scene_formats_read_their_fixtures() {
    // USD: two referenced cubes (the second moved by the selected variant), the invisible
    // mesh left out, the class not drawn; z up, millimetres; the material's colour.
    for (f, b) in [
        (MeshFormat::Usd, fixtures::usda()),
        (MeshFormat::Usdz, fixtures::usdz()),
    ] {
        let m = read_ok(f, &b, &NoResolver);
        check_invariants(&m);
        assert_eq!(m.triangle_count(), 24, "{f:?}");
        assert_eq!(m.bounds.min, [0.0; 3]);
        assert_eq!(m.bounds.max, [4.0, 1.0, 1.0]);
        assert_eq!((m.up, m.unit), (Up::Z, Unit::Millimetre));
        assert_eq!(m.generator.as_deref(), Some("fixture writer"));
        assert_eq!(m.title.as_deref(), Some("World"));
        assert_eq!(m.materials.len(), 1);
        assert_eq!(m.materials[0].name, "Red");
        assert_eq!(m.materials[0].base_color, [1.0, 0.0, 0.0, 1.0]);
        assert!(outward(&m, |p| [
            if p[0] > 2.0 { 3.5 } else { 0.5 },
            0.5,
            0.5
        ]));
    }
    // COLLADA: the cube twice (the second translated and doubled), its normals, a material.
    let m = read_ok(MeshFormat::Dae, &fixtures::dae(), &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 24);
    assert_eq!(m.bounds.max, [5.0, 2.0, 2.0]);
    assert_eq!((m.up, m.unit), (Up::Z, Unit::Centimetre));
    assert_eq!(m.title.as_deref(), Some("Cubes"));
    assert_eq!(m.generator.as_deref(), Some("fixture writer"));
    assert!(m.file_normals);
    assert_eq!(m.materials[0].name, "Blue");
    assert_eq!(m.materials[0].base_color, [0.0, 0.5, 1.0, 1.0]);
    assert!(outward(&m, |p| if p[0] > 2.0 {
        [4.0, 1.0, 1.0]
    } else {
        [0.5; 3]
    }));
    // 3DS: moved up by its keyframer node, its material.
    let m = read_ok(MeshFormat::ThreeDs, &fixtures::three_ds(), &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 12);
    assert_eq!(m.bounds.min, [0.0, 0.0, 2.0]);
    assert_eq!(m.materials[0].name, "Green");
    assert!(outward(&m, |_| [0.5, 0.5, 2.5]));
    // LightWave: mirrored in z, the clockwise faces still outward.
    let m = read_ok(MeshFormat::Lwo, &fixtures::lwo(), &NoResolver);
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 12);
    assert_eq!(m.bounds.min, [0.0, 0.0, -1.0]);
    assert_eq!(m.materials[0].name, "Orange");
    assert!(outward(&m, |_| [0.5, 0.5, -0.5]));
    // FBX, binary and ASCII: rotated 90° about z and moved by 5 in x; metres.
    for b in [fixtures::fbx(), fixtures::fbx_ascii()] {
        let m = read_ok(MeshFormat::Fbx, &b, &NoResolver);
        check_invariants(&m);
        assert_eq!(m.triangle_count(), 12);
        for k in 0..3 {
            let want_min = [4.0, 0.0, 0.0][k];
            let want_max = [5.0, 1.0, 1.0][k];
            assert!((m.bounds.min[k] - want_min).abs() < 1e-5, "{:?}", m.bounds);
            assert!((m.bounds.max[k] - want_max).abs() < 1e-5, "{:?}", m.bounds);
        }
        assert_eq!((m.up, m.unit), (Up::Y, Unit::Metre));
        assert_eq!(m.generator.as_deref(), Some("fixture writer"));
        assert_eq!(m.materials[0].name, "Steel");
        assert!(outward(&m, |_| [4.5, 0.5, 0.5]));
    }
}

#[test]
fn ply_faces_with_colours_and_pictures_of_their_own() {
    let text = b"ply
format ascii 1.0
comment TextureFile a.png
comment TextureFile b.png
element vertex 5
property float x
property float y
property float z
element face 2
property list uchar int vertex_indices
property list uchar float texcoord
property int texnumber
property uchar red
property uchar green
property uchar blue
element edge 2
property int vertex1
property int vertex2
property uchar red
property uchar green
property uchar blue
end_header
0 0 0
1 0 0
1 1 0
0 1 0
3 3 0
4 0 1 2 3 8 0 0 1 0 1 1 0 1 0 255 0 0
3 0 1 2 6 0 0 0.5 0 1 1 1 0 0 255
2 4 0 255 0
9 4 0 255 0
";
    let files = map(&[("a.png", b"P".to_vec()), ("b.png", b"Q".to_vec())]);
    let m = read_ok(MeshFormat::Ply, text, &files);
    assert_eq!(m.triangle_count() - m.thin.triangles, 3);
    assert_eq!((m.thin.segments, m.materials.len()), (1, 3));
    let c = m.colors.as_ref().unwrap();
    for own in [[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]] {
        assert!(c.contains(&own));
    }
    assert!(m.uvs.as_ref().unwrap().contains(&[0.5, 1.0]));
    assert_eq!(m.parts[1].material, Some(1));
    // Lines alone.
    let text = b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y
property float z\nelement edge 2\nproperty int vertex1\nproperty int vertex2\nend_header
0 0 0\n1 0 0\n1 1 0\n0 1\n1 2\n";
    let m = read_ok(MeshFormat::Ply, text, &NoResolver);
    assert_eq!(m.thin.segments, 2);
}

/// Version 6 names its objects, keeps the geometry in the model and puts pictures on it.
#[test]
fn fbx_6() {
    let text = r#"; FBX 6.1.0 project file
FBXHeaderExtension:  { FBXHeaderVersion: 1003  FBXVersion: 6100  Creator: "old writer" }
Objects:  {
 Model: "Model::Quad", "Mesh" {
  Version: 232
  Properties60:  {
   Property: "Lcl Translation", "Lcl Translation", "A+",5.0,0.0,0.0
   Property: "Lcl Scaling", "Lcl Scaling", "A+",-2.0,1.0,1.0
  }
  Vertices: 0,0,0,1,0,0,1,1,0,0,1,0,
            2,0,0
  PolygonVertexIndex: 0,1,2,-4,1,4,-3
  LayerElementNormal: 0 {
   MappingInformationType: "ByPolygon"
   ReferenceInformationType: "Direct"
   Normals: 0,0,1,0,0,1
  }
  LayerElementUV: 0 {
   MappingInformationType: "ByPolygonVertex"
   ReferenceInformationType: "IndexToDirect"
   UV: 0,0,1,1
   UVIndex: 0,1,0,1,0,1,0
  }
  LayerElementTexture: 0 {
   MappingInformationType: "ByPolygon"
   ReferenceInformationType: "IndexToDirect"
   TextureId: 0,-1
  }
  LayerElementMaterial: 0 {
   MappingInformationType: "AllSame"
   ReferenceInformationType: "IndexToDirect"
   Materials: 0
  }
 }
 Material: "Material::Red", "" {
  Properties60:  { Property: "DiffuseColor", "ColorRGB", "",1.0,0.0,0.0 }
 }
 Texture: "Texture::Bark", "TextureVideoClip" { FileName: "C:\old\bark.png" RelativeFilename: "bark.png" }
 GlobalSettings:  {
  Version: 1000
  Properties60:  { Property: "UpAxis", "int", "",2  Property: "UnitScaleFactor", "double", "",100 }
 }
}
Connections:  {
 Connect: "OO", "Model::Quad", "Model::Scene"
 Connect: "OO", "Material::Red", "Model::Quad"
 Connect: "OO", "Texture::Bark", "Model::Quad"
}
"#;
    let m = read_ok(
        MeshFormat::Fbx,
        text.as_bytes(),
        &map(&[("bark.png", b"P".to_vec())]),
    );
    check_invariants(&m);
    assert_eq!(m.triangle_count(), 3);
    assert_eq!((m.up, m.unit), (Up::Z, Unit::Metre));
    assert_eq!(m.generator.as_deref(), Some("old writer"));
    assert_eq!(
        (m.bounds.min, m.bounds.max),
        ([1.0, 0.0, 0.0], [5.0, 1.0, 0.0])
    );
    // In the mirror it still faces where its normals say.
    assert!(m.normals.iter().all(|n| n[2] == 1.0), "{:?}", m.normals);
    let of = |p: &Part| m.materials[p.material.unwrap() as usize].texture.is_some();
    let seen: Vec<(u32, bool)> = m.parts.iter().map(|p| (p.count, of(p))).collect();
    assert_eq!(seen, [(2, true), (1, false)]);
}

#[test]
fn fbx_curves_and_surfaces() {
    let text = r#"; FBX 7.4.0 project file
FBXHeaderExtension:  { FBXVersion: 7400 }
Objects:  {
 Geometry: 1, "Geometry::", "Line" {
  Points: *9 { a: 0,0,0,1,0,0,1,1,0 }
  PointsIndex: *3 { a: 0,1,-3 }
 }
 Geometry: 2, "Geometry::", "NurbsSurface" {
  NurbsSurfaceOrder: 2,2
  Dimensions: 2,2
  Points: *16 { a: 0,0,5,1,3,0,5,1,0,2,5,1,3,2,5,1 }
  KnotVectorU: *4 { a: 0,0,1,1 }
  KnotVectorV: *4 { a: 0,0,1,1 }
 }
 Geometry: 3, "Geometry::", "NurbsCurve" {
  Order: 3
  Points: *12 { a: 0,0,0,1,1,2,0,1,2,0,0,1 }
  KnotVector: *6 { a: 0,0,0,1,1,1 }
 }
}
"#;
    let m = read_ok(MeshFormat::Fbx, text.as_bytes(), &NoResolver);
    assert!(m.notes.is_empty(), "{:?}", m.notes);
    assert!(m.thin.segments > 6, "{}", m.thin.segments);
    let own = m.triangle_count() - m.thin.triangles;
    let at = |i: &u32| m.positions[*i as usize];
    assert!(m.indices[..own * 3].iter().all(|i| at(i)[2] == 5.0));
    assert!(m.normals[m.indices[0] as usize][2] > 0.99);
}

#[test]
fn scene_refusals_are_plain() {
    let e = read(
        MeshFormat::Lwo,
        b"FORM\0\0\0\x04LXOB",
        &NoResolver,
        &Limits::default(),
    );
    assert!(matches!(e, Err(Error::Unsupported(m)) if m.contains("Modo")));
    let old = b"; FBX 5.0.0 project file\nFBXHeaderExtension:  {\n FBXVersion: 5000\n}\n";
    let e = read(MeshFormat::Fbx, old, &NoResolver, &Limits::default());
    assert!(matches!(e, Err(Error::Unsupported(m)) if m.contains("5.0")));
    let mut b = fixtures::fbx();
    b[23..27].copy_from_slice(&5000u32.to_le_bytes());
    let e = read(MeshFormat::Fbx, &b, &NoResolver, &Limits::default());
    assert!(matches!(e, Err(Error::Unsupported(_))));
    // A USD stage of tetrahedra only.
    let tets = b"#usda 1.0\ndef Volume \"C\" { }\n";
    let e = read(MeshFormat::Usd, tets, &NoResolver, &Limits::default());
    assert!(matches!(e, Err(Error::Unsupported(m)) if m.contains("Volume")));
}

/// Every truncation and many byte flips of every fixture: errors are fine, panics are not.
#[test]
fn robust_to_truncation_and_corruption() {
    let r = map(&[("cube.mtl", fixtures::mtl()), ("tex.png", vec![1, 2, 3])]);
    let limits = Limits {
        max_triangles: 100_000,
        max_vertices: 100_000,
        max_unpacked: 1 << 24,
        ..Limits::default()
    };
    for (f, b) in all_fixtures() {
        for n in 0..b.len() {
            let _ = read(f, &b[..n], &r, &limits);
        }
        let mut seed = 0x1234_5678_9abc_def0u64 ^ b.len() as u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..1500 {
            let mut c = b.clone();
            for _ in 0..1 + rnd() % 4 {
                let i = (rnd() % c.len() as u64) as usize;
                c[i] = match rnd() % 4 {
                    0 => c[i] ^ (1 << (rnd() % 8)),
                    1 => 0xFF,
                    2 => 0,
                    _ => b"0123456789-.e /\n"[(rnd() % 16) as usize],
                };
            }
            if let Ok(m) = read(f, &c, &r, &limits) {
                check_invariants(&m);
                let _ = preview::render(&m, &[], 8, 8);
            }
        }
    }
}

#[test]
fn weld_merges_exact_positions_only() {
    let corners = vec![
        [0.0, 0.0, 0.0],
        [-0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1e-7],
        [1.0, 0.0, 0.0],
    ];
    let (u, r) = crate::builder::weld(&corners);
    assert_eq!(u.len(), 3);
    assert_eq!(r, vec![0, 0, 1, 2, 1]);
}

#[test]
fn base64_round_trip() {
    let data: Vec<u8> = (0..=255).collect();
    let j = fixtures::gltf_embedded();
    assert!(!j.is_empty());
    for n in [0, 1, 2, 3, 4, 5, 255] {
        let s = {
            const A: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut s = String::new();
            for c in data[..n].chunks(3) {
                let v = (u32::from(c[0]) << 16)
                    | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
                    | u32::from(*c.get(2).unwrap_or(&0));
                for k in 0..=c.len() {
                    s.push(A[(v >> (18 - 6 * k) & 63) as usize] as char);
                }
            }
            s
        };
        assert_eq!(crate::gltf::base64(&s).unwrap(), &data[..n]);
    }
}

// ------------------------------------------------------------------- hostile references

/// Reads `bytes` as `format` on a small stack; must finish quickly (before the caps, these
/// files looped, took exponential time or allocated gigabytes).
fn read_hostile(format: MeshFormat, bytes: &[u8]) -> Result<Mesh> {
    let t = std::time::Instant::now();
    let r = specular_thread::on_stack(256 * 1024, || {
        read(format, bytes, &NoResolver, &Limits::default())
    });
    assert!(t.elapsed().as_secs() < 60, "took {:?}", t.elapsed());
    r
}

#[test]
fn collada_transforms_splines_and_convex_meshes() {
    let dae = |geometry: &str, node: &str| {
        let text = format!(
            r##"<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
<asset><up_axis>Z_UP</up_axis></asset>
<library_geometries><geometry id="g">{geometry}</geometry></library_geometries>
<library_visual_scenes><visual_scene id="s"><node>{node}<instance_geometry url="#g"/></node>
</visual_scene></library_visual_scenes>
<scene><instance_visual_scene url="#s"/></scene></COLLADA>"##
        );
        let m = read_ok(MeshFormat::Dae, text.as_bytes(), &NoResolver);
        assert!(m.notes.is_empty(), "{:?}", m.notes);
        m
    };
    let source = |id: &str, n: &str| {
        format!(
            r##"<source id="{id}"><float_array id="{id}a" count="9">{n}</float_array>
<technique_common><accessor source="#{id}a" stride="3"/></technique_common></source>"##
        )
    };
    let triangle = format!(
        r##"<mesh>{}<vertices id="v"><input semantic="POSITION" source="#p"/></vertices>
<triangles count="1"><input semantic="VERTEX" source="#v" offset="0"/><p>0 1 2</p></triangles></mesh>"##,
        source("p", "0 0 0 1 0 0 0 0 1")
    );
    // Leaning along x with height, by 45 degrees.
    let m = dae(&triangle, "<skew>45 0 0 1 1 0 0</skew>");
    assert!(close(m.bounds.max, [1.0, 0.0, 1.0]), "{:?}", m.bounds);
    assert!(
        m.positions.iter().any(|p| close(*p, [1.0, 0.0, 1.0])),
        "{:?}",
        m.positions
    );
    // At (5, 0, 0), looking back at the origin: its z is x.
    let m = dae(&triangle, "<lookat>5 0 0 0 0 0 0 0 1</lookat>");
    assert!(close(m.bounds.max, [6.0, 1.0, 0.0]), "{:?}", m.bounds);
    // The hull of a cube's corners.
    let cube = "0 0 0 1 0 0 0 1 0 1 1 0 0 0 1 1 0 1 0 1 1 1 1 1";
    let hull = format!(
        r##"<convex_mesh>{}<vertices id="v"><input semantic="POSITION" source="#p"/></vertices></convex_mesh>"##,
        source("p", cube)
    );
    let m = dae(&hull, "");
    assert_eq!(m.triangle_count(), 12);
    assert!((area(&m) - 6.0).abs() < 1e-5);
    // Half a circle about, then straight on.
    let spline = format!(
        r##"<spline>{}{}{}<source id="k"><Name_array id="ka" count="3">BEZIER LINEAR LINEAR</Name_array></source>
<control_vertices><input semantic="POSITION" source="#p"/><input semantic="IN_TANGENT" source="#i"/>
<input semantic="OUT_TANGENT" source="#o"/><input semantic="INTERPOLATION" source="#k"/></control_vertices></spline>"##,
        source("p", "0 0 0 2 0 0 5 0 0"),
        source("i", "0 0 0 2 1.33333 0 5 0 0"),
        source("o", "0 1.33333 0 2 0 0 5 0 0")
    );
    let m = dae(&spline, "");
    assert_eq!(m.thin.segments, 13);
    assert!((m.bounds.max[1] - 1.0).abs() < 0.05, "{:?}", m.bounds);
    assert!((m.bounds.max[0] - 5.0).abs() < 0.05, "{:?}", m.bounds);
}

#[test]
fn collada_instancing_its_own_node_twice_is_bounded() {
    // Node k instances node k+1 twice, 40 levels: 2^40 visits before.
    let mut nodes = String::new();
    for k in 0..40 {
        let n = k + 1;
        nodes += &format!(
            "<node id=\"n{k}\"><instance_node url=\"#n{n}\"/><instance_node url=\"#n{n}\"/></node>"
        );
    }
    nodes += "<node id=\"n40\"/>";
    let dae = String::from_utf8(fixtures::dae()).unwrap().replace(
        "<library_visual_scenes>",
        &format!("<library_nodes>{nodes}</library_nodes><library_visual_scenes>"),
    );
    let dae = dae.replace(
        "<node id=\"b\">",
        "<node id=\"c\"><instance_node url=\"#n0\"/></node><node id=\"b\">",
    );
    let m = read_hostile(MeshFormat::Dae, dae.as_bytes()).unwrap();
    assert!(
        m.notes
            .iter()
            .any(|n| n.contains("instanced too many times")),
        "{:?}",
        m.notes
    );
}

#[test]
fn x3d_use_twice_per_level_is_bounded() {
    // Group k uses group k+1 twice, 40 levels: 2^40 visits before.
    let mut groups = String::from("<Group DEF=\"g40\"/>");
    for k in (0..40).rev() {
        let n = k + 1;
        groups +=
            &format!("<Group DEF=\"g{k}\"><Group USE=\"g{n}\"/><Group USE=\"g{n}\"/></Group>");
    }
    let x3d = String::from_utf8(fixtures::x3d())
        .unwrap()
        .replace("</Scene>", &format!("{groups}</Scene>"));
    let m = read_hostile(MeshFormat::X3d, x3d.as_bytes()).unwrap();
    assert!(
        m.notes.iter().any(|n| n.contains("used too many times")),
        "{:?}",
        m.notes
    );
}

#[test]
fn amf_constellations_of_empties_are_bounded() {
    // Constellation k places k+1 four times, 16 levels, the last empty: 4^16 visits before
    // (no output, so the old output cap never fired).
    let mut c = String::from("<constellation id=\"c16\"></constellation>");
    for k in 0..16 {
        let n = k + 1;
        c += &format!("<constellation id=\"c{k}\">");
        for _ in 0..4 {
            c += &format!("<instance objectid=\"c{n}\"><deltax>0</deltax></instance>");
        }
        c += "</constellation>";
    }
    let amf = String::from_utf8(fixtures::amf())
        .unwrap()
        .replace("</amf>", &format!("{c}</amf>"));
    let e = read_hostile(MeshFormat::Amf, amf.as_bytes()).unwrap_err();
    assert!(e.to_string().contains("too many AMF instances"), "{e}");
}

#[test]
fn gltf_node_listing_itself_is_bounded() {
    // Node 0 lists itself 600 000 times: each visit pushed them all again (gigabytes of
    // stack entries) before.
    let kids = vec!["0"; 600_000].join(",");
    let json = String::from_utf8(fixtures::gltf_embedded())
        .unwrap()
        .replace(
            "{\"children\": [2], ",
            &format!("{{\"children\": [2,{kids}], "),
        );
    let json = json.replace("\"nodes\": [0, 1]", "\"nodes\": [1]");
    let json = json.replace(
        "{\"mesh\": 0, \"translation\": [2, 0, 0]}",
        &format!("{{\"children\": [{kids}]}}"),
    );
    let m = read_hostile(MeshFormat::Gltf, json.as_bytes()).unwrap();
    assert!(
        m.notes.iter().any(|n| n.contains("too deep or cyclic")),
        "{:?}",
        m.notes
    );
}

#[test]
fn gltf_accessor_without_data_is_refused() {
    // 100 million positions with no buffer view: 1.2 GB of zeros before.
    let json = String::from_utf8(fixtures::gltf_embedded())
        .unwrap()
        .replace(
            "{\"bufferView\": 0, \"componentType\": 5126, \"count\": 8,",
            "{\"componentType\": 5126, \"count\": 100000000,",
        );
    let e = read_hostile(MeshFormat::Gltf, json.as_bytes()).unwrap_err();
    assert!(e.to_string().contains("without data"), "{e}");
}

#[test]
fn lwo_many_uv_map_names_are_bounded() {
    // 200 000 points and 4000 one-entry UV maps of distinct names: each map was as long
    // as the points (2.4 MB each, 9.6 GB in all) before.
    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }
    let lwo = fixtures::lwo();
    // The fixture's PNTS (8 points) grows to 200 000; its FORM size is fixed up below.
    let at = lwo.windows(4).position(|w| w == b"PNTS").unwrap();
    let n = u32::from_be_bytes(lwo[at + 4..at + 8].try_into().unwrap()) as usize;
    let mut body = lwo[12..at].to_vec();
    let mut pnts = lwo[at + 8..at + 8 + n].to_vec();
    pnts.resize(200_000 * 12, 0);
    body.extend(chunk(b"PNTS", &pnts));
    body.extend_from_slice(&lwo[at + 8 + n..]);
    for k in 0..4000 {
        let mut v = b"TXUV".to_vec();
        v.extend_from_slice(&2u16.to_be_bytes());
        let mut name = format!("m{k}").into_bytes();
        name.push(0);
        if name.len() % 2 == 1 {
            name.push(0);
        }
        v.extend(name);
        v.extend_from_slice(&0u16.to_be_bytes());
        v.extend_from_slice(&0.5f32.to_be_bytes());
        v.extend_from_slice(&0.5f32.to_be_bytes());
        body.extend(chunk(b"VMAP", &v));
    }
    let mut file = b"FORM".to_vec();
    file.extend_from_slice(&(body.len() as u32 + 4).to_be_bytes());
    file.extend_from_slice(b"LWO2");
    file.extend(body);
    read_hostile(MeshFormat::Lwo, &file).unwrap();
}

#[test]
fn usd_layer_listing_itself_is_bounded() {
    // A sublayer listing itself eight times: 8^16 stack walks before.
    let a = format!(
        "#usda 1.0\n(\n    subLayers = [{}]\n)\n",
        ["@a.usda@"; 8].join(", ")
    );
    let root = String::from_utf8(fixtures::usda()).unwrap().replace(
        "defaultPrim = \"World\"",
        "subLayers = [@a.usda@]\n    defaultPrim = \"World\"",
    );
    let files = MapResolver(HashMap::from([("a.usda".to_owned(), a.into_bytes())]));
    let t = std::time::Instant::now();
    let m = specular_thread::on_stack(256 * 1024, || {
        read(MeshFormat::Usd, root.as_bytes(), &files, &Limits::default())
    })
    .unwrap();
    assert!(t.elapsed().as_secs() < 60);
    assert!(m.triangle_count() > 0);
}

#[test]
fn ply_vertices_reserve_from_the_budget() {
    // 1 Mi vertices in 6 MiB of text: the builder's arrays need about 40 MiB.
    let n = 1usize << 20;
    let mut b = format!(
        "ply\nformat ascii 1.0\nelement vertex {n}\nproperty float x\nproperty float y\nproperty float z\nelement face 0\nproperty list uchar int vertex_indices\nend_header\n"
    )
    .into_bytes();
    for _ in 0..n {
        b.extend_from_slice(b"0 0 0\n");
    }
    let r = specular_core::budget::with_limit(16 << 20, || {
        read(MeshFormat::Ply, &b, &NoResolver, &Limits::default())
    });
    assert!(
        matches!(&r, Err(Error::TooLarge(m)) if m.contains("free RAM")),
        "{:?}",
        r.err()
    );
}

#[test]
fn threemf_parts_reserve_their_unpacked_size() {
    // A model part of 64 MiB of spaces that deflates to almost nothing.
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("3D/3dmodel.model", opts).unwrap();
    let spaces = vec![b' '; 1 << 20];
    for _ in 0..64 {
        std::io::Write::write_all(&mut zip, &spaces).unwrap();
    }
    let b = zip.finish().unwrap().into_inner();
    assert!(b.len() < 1 << 20);
    let r = specular_core::budget::with_limit(16 << 20, || {
        read(MeshFormat::ThreeMf, &b, &NoResolver, &Limits::default())
    });
    assert!(
        matches!(&r, Err(Error::TooLarge(m)) if m.contains("free RAM")),
        "{:?}",
        r.err()
    );
}

/// A triangle with this material, and texture coordinates.
fn gltf_painted(material: &str, more: &str) -> Vec<u8> {
    let mut bin = Vec::new();
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend(v.to_le_bytes());
    }
    for v in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
        bin.extend(v.to_le_bytes());
    }
    let uri = fixtures::base64(&bin);
    format!(
        r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"material":0}}]}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
        {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}}],
        "bufferViews":[{{"buffer":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":24}}],
        "buffers":[{{"byteLength":60,"uri":"data:application/octet-stream;base64,{uri}"}}],
        "materials":[{material}]{more}}}"#
    )
    .into_bytes()
}

#[test]
fn gltf_alpha_modes() {
    let of = |m: &str| {
        let m = read_ok(MeshFormat::Gltf, &gltf_painted(m, ""), &NoResolver);
        m.materials[0].cover(None)
    };
    let color = r#""pbrMetallicRoughness":{"baseColorFactor":[1,0,0,0.4]}"#;
    assert_eq!(
        of(&format!("{{{color}}}")),
        Cover::Opaque,
        "alpha is to be ignored"
    );
    assert_eq!(
        of(&format!(
            r#"{{{color},"alphaMode":"MASK","alphaCutoff":0.25}}"#
        )),
        Cover::Mask(0.25)
    );
    let blend = |front| Cover::Blend {
        texture: true,
        front,
    };
    assert_eq!(
        of(&format!(r#"{{{color},"alphaMode":"BLEND"}}"#)),
        blend(true)
    );
    let both = format!(r#"{{{color},"alphaMode":"BLEND","doubleSided":true}}"#);
    assert_eq!(of(&both), blend(false));
}

#[test]
fn gltf_surfaces_that_are_only_light() {
    let of = |m: &str| {
        let m = read_ok(MeshFormat::Gltf, &gltf_painted(m, ""), &NoResolver);
        (m.materials[0].base_color, m.materials[0].unlit)
    };
    let black = r#""pbrMetallicRoughness":{"baseColorFactor":[0,0,0,1]}"#;
    let (c, unlit) = of(&format!(r#"{{{black},"emissiveFactor":[0,0.5,1]}}"#));
    assert!(unlit && c == [0.0, 0.5, 1.0, 1.0], "{c:?}");
    let (c, unlit) = of(&format!("{{{black}}}"));
    assert!(!unlit && c == [0.0, 0.0, 0.0, 1.0]);
    let old = r#"{"extensions":{"KHR_materials_pbrSpecularGlossiness":{"diffuseFactor":[0.2,0.4,0.6,1]}}}"#;
    assert_eq!(of(old).0, [0.2, 0.4, 0.6, 1.0]);
    assert!(of(r#"{"extensions":{"KHR_materials_unlit":{}}}"#).1);
}

#[test]
fn gltf_texture_transform_moves_the_coordinates() {
    let more = r#","textures":[{"source":0}],"images":[{"uri":"a.png"}]"#;
    let of = |ext: &str| {
        let m = format!(r#"{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0{ext}}}}}}}"#);
        let r = map(&[("a.png", b"\x89PNG\r\n\x1a\n".to_vec())]);
        let m = read_ok(MeshFormat::Gltf, &gltf_painted(&m, more), &r);
        m.uvs.expect("coordinates")
    };
    let plain = of("");
    let moved =
        of(r#","extensions":{"KHR_texture_transform":{"offset":[0.5,0.25],"scale":[2,4]}}"#);
    for (a, b) in plain.iter().zip(&moved) {
        assert!((a[0] * 2.0 + 0.5 - b[0]).abs() < 1e-5, "{a:?} {b:?}");
        assert!((a[1] * 4.0 + 0.25 - b[1]).abs() < 1e-5, "{a:?} {b:?}");
    }
}

/// Without a mode of its own, a surface is as see-through as its colour says; a texture's
/// alpha counts for nothing, and a number that would hide everything is a mistake.
#[test]
fn alpha_without_a_mode() {
    let of = |a: f32| Material {
        base_color: [1.0, 1.0, 1.0, a],
        ..Material::default()
    };
    let glass = Cover::Blend {
        texture: false,
        front: false,
    };
    assert_eq!(of(0.5).cover(None), glass);
    assert_eq!(of(1.0).cover(None), Cover::Opaque);
    assert_eq!(of(0.0).cover(None), Cover::Opaque);
    assert_eq!(of(1.0).cover(Some((100, 255))), glass);
    assert_eq!(of(1.0).cover(Some((0, 0))), Cover::Opaque);
}

/// Metres in the millions, as a survey writes them: nothing of the shape is lost, and the
/// model lies near zero.
#[test]
fn models_far_from_zero_keep_their_detail() {
    let at = |x: f64, y: f64| format!("{:.3} {:.3} 12.5", 512_345.0 + x, 4_678_901.0 + y);
    let corners = [at(0.0, 0.0), at(0.125, 0.0), at(0.0, 0.375)];
    let obj = format!(
        "v {}\nv {}\nv {}\nf 1 2 3\n",
        corners[0], corners[1], corners[2]
    );
    let stl = format!(
        "solid a\nfacet normal 0 0 1\nouter loop\nvertex {}\nvertex {}\nvertex {}\nendloop\nendfacet\nendsolid\n",
        corners[0], corners[1], corners[2]
    );
    let ply = format!(
        "ply\nformat ascii 1.0\nelement vertex 3\nproperty double x\nproperty double y\nproperty double z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n{}\n{}\n{}\n3 0 1 2\n",
        corners[0], corners[1], corners[2]
    );
    let all = [
        (MeshFormat::Obj, obj),
        (MeshFormat::Stl, stl),
        (MeshFormat::Ply, ply),
    ];
    for (f, text) in all {
        let m = read_ok(f, text.as_bytes(), &NoResolver);
        let size = m.bounds.size();
        assert!((size[0] - 0.125).abs() < 1e-6, "{f:?} {size:?}");
        assert!((size[1] - 0.375).abs() < 1e-6, "{f:?} {size:?}");
        assert!(m.bounds.max.iter().all(|c| c.abs() < 1000.0), "{f:?}");
    }
    // Moved there by the scene, or stored that far away.
    let far = gltf_painted("{}", "");
    let far = String::from_utf8(far).unwrap();
    let far = far.replace(
        r#"{"mesh":0}"#,
        r#"{"mesh":0,"translation":[512345,4678901,0]}"#,
    );
    let m = read_ok(MeshFormat::Gltf, far.as_bytes(), &NoResolver);
    assert_eq!(m.bounds.size(), [1.0, 1.0, 0.0]);
    assert!(m.bounds.max[1].abs() < 1000.0);
}

#[test]
fn a_model_that_moves_says_so() {
    let still = |more: &str| {
        let m = read_ok(MeshFormat::Gltf, &gltf_painted("{}", more), &NoResolver);
        m.notes.iter().any(|n| n == STILL)
    };
    assert!(!still(""));
    assert!(!still(r#","animations":[{"channels":[],"samplers":[]}]"#));
    assert!(still(
        r#","animations":[{"channels":[{"sampler":0,"target":{"node":0,"path":"rotation"}}],"samplers":[{}]}]"#
    ));
}
