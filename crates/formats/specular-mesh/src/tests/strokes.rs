//! Lines and points of every format that has them.

use super::*;

/// Lines and points alone: counted, coloured without shading, and the box is that of the
/// points themselves, not of what they are drawn as.
fn check(m: &Mesh, segments: usize, points: usize, min: [f32; 3], max: [f32; 3]) {
    check_invariants(m);
    assert_eq!((m.thin.segments, m.thin.points), (segments, points));
    assert!(m.thin.triangles > 0 && m.thin.triangles <= m.triangle_count());
    assert!(m.thin.vertices > 0 && m.thin.vertices <= m.vertex_count());
    let b = m.bounds;
    assert!(close(b.min, min) && close(b.max, max), "{b:?}");
    let far = b.radius() * 0.03;
    for p in &m.positions {
        for c in 0..3 {
            assert!(p[c] > b.min[c] - far && p[c] < b.max[c] + far, "{p:?}");
        }
    }
    assert!(
        !m.notes.iter().any(|n| n.contains("not shown")),
        "{:?}",
        m.notes
    );
}

/// The colours of the vertices of the strokes, as shown: once each.
fn shades(m: &Mesh) -> Vec<[u8; 3]> {
    let mut out = Vec::new();
    for p in &m.parts {
        let base = p
            .material
            .map_or([1.0; 4], |i| m.materials[i as usize].base_color);
        for t in p.first * 3..(p.first + p.count) * 3 {
            let i = m.indices[t as usize] as usize;
            let own = m.colors.as_ref().map_or([255; 4], |c| c[i]);
            let c = [0, 1, 2].map(|k| {
                let own = crate::builder::srgb_to_linear(f32::from(own[k]) / 255.0);
                crate::builder::linear_to_srgb8(own * base[k])
            });
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out.sort_unstable();
    out
}

/// Four points at the corners of a square, drawn by `prims`.
fn gltf(prims: &str) -> Vec<u8> {
    let mut bin = Vec::new();
    for v in [
        0.0f32, 0.0, 0.0, 4.0, 0.0, 0.0, 4.0, 3.0, 0.0, 0.0, 3.0, 0.0,
    ] {
        bin.extend(v.to_le_bytes());
    }
    for c in [
        [255u8, 0, 0, 255],
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
    ] {
        bin.extend(c);
    }
    bin.extend([3u8, 1, 9, 0]);
    format!(
        r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
        "meshes":[{{"primitives":[{prims}]}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
        {{"bufferView":1,"componentType":5121,"normalized":true,"count":4,"type":"VEC4"}},
        {{"bufferView":2,"componentType":5121,"count":3,"type":"SCALAR"}}],
        "bufferViews":[{{"buffer":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":16}},
        {{"buffer":0,"byteOffset":64,"byteLength":4}}],
        "materials":[{{"pbrMetallicRoughness":{{"baseColorFactor":[0,1,0,1]}}}}],
        "buffers":[{{"byteLength":68,"uri":"data:application/octet-stream;base64,{}"}}]}}"#,
        fixtures::base64(&bin)
    )
    .into_bytes()
}

#[test]
fn gltf_modes() {
    let read = |p: &str| read_ok(MeshFormat::Gltf, &gltf(p), &NoResolver);
    let (min, max) = ([0.0; 3], [4.0, 3.0, 0.0]);
    let m = read(r#"{"attributes":{"POSITION":0},"mode":0,"material":0}"#);
    check(&m, 0, 4, min, max);
    assert_eq!(shades(&m), [[0, 255, 0]]);
    assert!(m.materials.iter().any(|m| m.unlit));
    let m = read(r#"{"attributes":{"POSITION":0},"mode":1}"#);
    check(&m, 2, 0, min, max);
    let m = read(r#"{"attributes":{"POSITION":0},"mode":2}"#);
    check(&m, 4, 0, min, max);
    let m = read(r#"{"attributes":{"POSITION":0,"COLOR_0":1},"mode":3}"#);
    check(&m, 3, 0, min, max);
    // Colours at the corners, taken as linear like every glTF colour.
    assert_eq!(shades(&m), [[0, 0, 255], [0, 255, 0], [255, 0, 0]]);
    // Numbers: 3, 1 and one that is not there.
    let m = read(r#"{"attributes":{"POSITION":0},"mode":0,"indices":2}"#);
    check(&m, 0, 2, min, max);
    // Beside a surface: its triangles come first and count apart.
    let m = read(
        r#"{"attributes":{"POSITION":0},"mode":6,"material":0},{"attributes":{"POSITION":0},"mode":2}"#,
    );
    check(&m, 4, 0, min, max);
    assert_eq!(m.triangle_count() - m.thin.triangles, 2);
    assert_eq!(m.vertex_count() - m.thin.vertices, 4);
    assert_eq!(m.parts[0].count, 2);
}

#[test]
fn a_tube_follows_its_line() {
    let at = vec![
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 0.0, 0.0], // the same again
        [10.0, 10.0, 0.0],
        [10.0, 0.5, 0.0], // straight back
        [f32::NAN, 0.0, 0.0],
        [0.0, 0.5, 5.0],
    ];
    let strand = Strand {
        joined: true,
        radii: vec![0.5; at.len()],
        at,
        base: [1.0; 4],
        ..Strand::default()
    };
    let l = Limits::default();
    let m = from_triangles_and_strands(Vec::new(), Vec::new(), None, vec![strand], &l).unwrap();
    check_invariants(&m);
    assert!(!m.materials[0].unlit, "a body has light and shade");
    // The middle of each piece is 0.5 thick all round.
    let lines = [
        ([0.0f32, 0.0, 0.0], [10.0f32, 0.0, 0.0]),
        ([10.0, 0.0, 0.0], [10.0, 10.0, 0.0]),
        ([10.0, 0.5, 0.0], [0.0, 0.5, 5.0]),
    ];
    for p in &m.positions {
        let near = lines.iter().map(|(a, b)| {
            let (d, e) = (crate::builder::sub(*b, *a), crate::builder::sub(*p, *a));
            let n = crate::builder::cross(d, e);
            let len = |v: [f32; 3]| v.iter().map(|c| c * c).sum::<f32>().sqrt();
            (len(n) / len(d) - 0.5).abs()
        });
        assert!(near.fold(f32::MAX, f32::min) < 1e-3, "{p:?}");
    }
    // Outsides out: closed, and the volume is about that of the rods.
    let volume: f32 = m
        .indices
        .chunks_exact(3)
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.positions[i as usize]);
            let n = crate::builder::cross(b, c);
            (a[0] * n[0] + a[1] * n[1] + a[2] * n[2]) / 6.0
        })
        .sum();
    let long = 10.0 + 10.0 + 9.5 + 125.0f32.sqrt();
    let six = 3.0 * 3.0f32.sqrt() / 2.0 * 0.25;
    assert!((volume / (long * six) - 1.0).abs() < 0.02, "{volume}");
}

#[test]
fn a_single_point_has_a_size() {
    let m = read_ok(MeshFormat::Obj, b"v 5 5 5\np 1\n", &NoResolver);
    check_invariants(&m);
    assert_eq!(m.thin.points, 1);
    assert!(m.bounds.radius() > 0.0);
}

#[test]
fn caps_hold_for_strokes() {
    let l = Limits {
        max_triangles: 100,
        ..Limits::default()
    };
    let mut o = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nl".to_vec();
    for i in 0..40 {
        o.extend(format!(" {}", i % 3 + 1).bytes());
    }
    let r = read(MeshFormat::Obj, &o, &NoResolver, &l);
    assert!(matches!(r, Err(Error::TooLarge(_))));
    assert!(read(MeshFormat::Obj, &o, &NoResolver, &Limits::default()).is_ok());
}

#[test]
fn obj_lines_and_points() {
    let o = b"mtllib cube.mtl\nv 0 0 0\nv 1 0 0\nv 1 2 0\nv 0 2 3\nl 1 2 3/1 -1\np 1 2\np 9\n";
    let r = map(&[("cube.mtl", fixtures::mtl())]);
    check(
        &read_ok(MeshFormat::Obj, o, &r),
        3,
        2,
        [0.0; 3],
        [1.0, 2.0, 3.0],
    );
    // Vertex colours count for them too.
    let o = b"v 0 0 0 1 0 0\nv 1 0 0 0 0 1\nl 1 2\n";
    let m = read_ok(MeshFormat::Obj, o, &NoResolver);
    assert_eq!(shades(&m), [[0, 0, 255], [255, 0, 0]]);
}

#[test]
fn collada_lines() {
    let d = br##"<COLLADA version="1.4.1"><library_effects><effect id="e"><profile_COMMON>
        <technique sid="t"><lambert><diffuse><color>0 0 1 1</color></diffuse></lambert></technique>
        </profile_COMMON></effect></library_effects><library_materials><material id="m">
        <instance_effect url="#e"/></material></library_materials><library_geometries>
        <geometry id="g"><mesh><source id="p"><float_array id="a" count="12">
        0 0 0 2 0 0 2 2 0 0 2 1</float_array><technique_common>
        <accessor source="#a" count="4" stride="3"/></technique_common></source>
        <vertices id="v"><input semantic="POSITION" source="#p"/></vertices>
        <lines count="2" material="s"><input semantic="VERTEX" source="#v" offset="0"/>
        <p>0 1 2 3</p></lines>
        <linestrips count="1" material="s"><input semantic="VERTEX" source="#v" offset="0"/>
        <p>0 1 2 3 0</p></linestrips></mesh></geometry></library_geometries>
        <library_visual_scenes><visual_scene id="s"><node><translate>1 0 0</translate>
        <instance_geometry url="#g"><bind_material><technique_common>
        <instance_material symbol="s" target="#m"/></technique_common></bind_material>
        </instance_geometry></node></visual_scene></library_visual_scenes>
        <scene><instance_visual_scene url="#s"/></scene></COLLADA>"##;
    let m = read_ok(MeshFormat::Dae, d, &NoResolver);
    check(&m, 6, 0, [1.0, 0.0, 0.0], [3.0, 2.0, 1.0]);
    assert_eq!(shades(&m), [[0, 0, 255]]);
}

#[test]
fn vrml_lines_and_points() {
    let v = b"#VRML V2.0 utf8
        Shape { appearance Appearance { material Material { emissiveColor 1 0 0 } }
          geometry IndexedLineSet { coord Coordinate { point [0 0 0, 1 0 0, 1 1 0, 0 1 2] }
            coordIndex [0 1 2 -1 3 0 -1] } }
        Shape { geometry PointSet { coord Coordinate { point [0 0 0, 1 1 1] }
            color Color { color [0 0 1, 0 1 0] } } }";
    let m = read_ok(MeshFormat::Vrml, v, &NoResolver);
    check(&m, 3, 2, [0.0; 3], [1.0, 1.0, 2.0]);
    assert_eq!(shades(&m), [[0, 0, 255], [0, 255, 0], [255, 0, 0]]);
    // One colour for each line, by number.
    let v = b"#VRML V2.0 utf8
        Shape { geometry IndexedLineSet { coord Coordinate { point [0 0 0, 1 0 0, 1 1 0] }
          coordIndex [0 1 -1 1 2 -1] color Color { color [1 0 0, 0 1 0, 0 0 1] }
          colorIndex [2 0] colorPerVertex FALSE } }";
    let m = read_ok(MeshFormat::Vrml, v, &NoResolver);
    assert_eq!(shades(&m), [[0, 0, 255], [255, 0, 0]]);
    let x = br#"<X3D><Scene><Shape><LineSet vertexCount="2 3"><Coordinate
        point="0 0 0 1 0 0 2 0 0 2 1 0 2 1 4"/></LineSet></Shape>
        <Shape><Circle2D radius="3"/></Shape></Scene></X3D>"#;
    let m = read_ok(MeshFormat::X3d, x, &NoResolver);
    check(&m, 3 + 64, 0, [-3.0, -3.0, 0.0], [3.0, 3.0, 4.0]);
}

#[test]
fn usd_curves_and_points() {
    let u = br#"#usda 1.0
def Xform "w" {
    double3 xformOp:translate = (10, 0, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    def BasisCurves "line" {
        uniform token type = "linear"
        int[] curveVertexCounts = [2, 3]
        point3f[] points = [(0,0,0), (1,0,0), (0,1,0), (1,1,0), (1,1,1)]
        color3f[] primvars:displayColor = [(1,0,0), (0,0,1)] (interpolation = "uniform")
    }
    def BasisCurves "hair" {
        uniform token type = "cubic"
        uniform token basis = "bezier"
        int[] curveVertexCounts = [4]
        point3f[] points = [(0,0,0), (0,1,0), (1,1,0), (1,0,0)]
        float[] widths = [0.1] (interpolation = "constant")
    }
    def Points "dots" {
        point3f[] points = [(0,0,0), (1,1,1)]
        float[] widths = [0.02, 0.2]
    }
}
"#;
    let m = read_ok(MeshFormat::Usd, u, &NoResolver);
    check_invariants(&m);
    assert_eq!((m.thin.segments, m.thin.points), (1 + 2 + 12, 2));
    assert!(close(m.bounds.min, [10.0, 0.0, 0.0]) && close(m.bounds.max, [11.0, 1.0, 1.0]));
    assert!(m.notes.is_empty(), "{:?}", m.notes);
    let colours = shades(&m);
    assert!(colours.contains(&[255, 0, 0]) && colours.contains(&[0, 0, 255]));
    // The big point reaches 0.1 past its place.
    let top = m.positions.iter().map(|p| p[2]).fold(0.0, f32::max);
    assert!((1.05..1.11).contains(&top), "{top}");
}

#[test]
fn alembic_curves_and_points() {
    let m = read_ok(
        MeshFormat::Alembic,
        &crate::alembic::fixture::strand_archive(),
        &NoResolver,
    );
    check(&m, 2 + 1, 2, [0.0; 3], [2.0, 1.0, 5.0]);
}

#[test]
fn ac3d_and_lightwave_lines() {
    let a = b"AC3Db
MATERIAL \"r\" rgb 1 0 0  amb 0 0 0  emis 0 0 0  spec 0 0 0  shi 0  trans 0
OBJECT world
kids 1
OBJECT poly
numvert 3
0 0 0
1 0 0
1 1 0
numsurf 2
SURF 0x1
mat 0
refs 3
0 0 0
1 0 0
2 0 0
SURF 0x2
mat 0
refs 2
0 0 0
1 0 0
kids 0
";
    let m = read_ok(MeshFormat::Ac3d, a, &NoResolver);
    check(&m, 3 + 1, 0, [0.0; 3], [1.0, 1.0, 0.0]);
    assert_eq!(shades(&m), [[255, 0, 0]]);
    // More promised than there is: what is there is shown, at once.
    let a = String::from_utf8_lossy(a).replace("numsurf 2", "numsurf 99999999999");
    let m = read_ok(MeshFormat::Ac3d, a.as_bytes(), &NoResolver);
    check(&m, 3 + 1, 0, [0.0; 3], [1.0, 1.0, 0.0]);
    let chunk = |id: &[u8], body: &[u8]| {
        let mut c = id.to_vec();
        c.extend((body.len() as u32).to_be_bytes());
        c.extend(body);
        c
    };
    let floats = |v: &[f32]| v.iter().flat_map(|f| f.to_be_bytes()).collect::<Vec<u8>>();
    let mut body = b"LWO2".to_vec();
    body.extend(chunk(b"TAGS", b"a\0"));
    body.extend(chunk(b"LAYR", &[0; 18]));
    body.extend(chunk(
        b"PNTS",
        &floats(&[0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 3.0, 2.0, 1.0]),
    ));
    let words = |v: &[u16]| v.iter().flat_map(|f| f.to_be_bytes()).collect::<Vec<u8>>();
    let mut p = b"FACE".to_vec();
    p.extend(words(&[2, 0, 1, 2, 1, 2, 1, 0]));
    body.extend(chunk(b"POLS", &p));
    let m = read_ok(MeshFormat::Lwo, &chunk(b"FORM", &body), &NoResolver);
    check(&m, 2, 1, [0.0, 0.0, -1.0], [3.0, 2.0, 0.0]);
}
