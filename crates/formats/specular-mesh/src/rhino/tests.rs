//! Rhino reader tests: archives written here (version 5+ layout), and the corpus compared
//! with rhino3dm's facts (tools/corpus/fetch-models-extra.sh, gen/rhino_oracle.py).

use super::archive::*;
use super::objects::{INSTANCE_REF, MESH};
use super::*;

fn le32(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

/// A long chunk (8-byte length), with a CRC slot when the type asks for one.
fn chunk(t: u32, body: &[u8]) -> Vec<u8> {
    let mut b = body.to_vec();
    if t & 0x8000 != 0 {
        b.extend_from_slice(&[0; 4]);
    }
    let mut out = le32(t).to_vec();
    out.extend_from_slice(&(b.len() as u64).to_le_bytes());
    out.extend(b);
    out
}

fn short(t: u32, v: i64) -> Vec<u8> {
    let mut out = le32(t).to_vec();
    out.extend_from_slice(&v.to_le_bytes());
    out
}

fn object(class: Uuid, data: &[u8]) -> Vec<u8> {
    let mut body = chunk(TCODE_OPENNURBS_CLASS_UUID, &class.0);
    body.extend(chunk(TCODE_OPENNURBS_CLASS_DATA, data));
    body.extend(short(0x8002_7FFF, 0));
    chunk(TCODE_OPENNURBS_CLASS, &body)
}

/// A zlib stream of stored blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut blocks = data.chunks(65_535).peekable();
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(b) = blocks.next() {
        out.push(u8::from(blocks.peek().is_none()));
        out.extend_from_slice(&(b.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        out.extend_from_slice(b);
    }
    let (mut a, mut s) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65_521;
        s = (s + a) % 65_521;
    }
    out.extend_from_slice(&((s << 16) | a).to_be_bytes());
    out
}

fn buffer(raw: &[u8], deflate: bool) -> Vec<u8> {
    let mut out = le32(raw.len() as u32).to_vec();
    if raw.is_empty() {
        return out;
    }
    out.extend_from_slice(&[0; 4]);
    if deflate {
        out.push(1);
        out.extend(chunk(TCODE_ANONYMOUS_CHUNK, &zlib_stored(raw)));
    } else {
        out.push(0);
        out.extend_from_slice(raw);
    }
    out
}

fn mesh_data(
    v: &[[f32; 3]],
    f: &[[u32; 4]],
    colours: Option<&[[u8; 4]]>,
    deflate: bool,
) -> Vec<u8> {
    let mut d = vec![0x30];
    d.extend(le32(v.len() as u32));
    d.extend(le32(f.len() as u32));
    d.extend([0u8; 148]);
    d.extend([0u8; 5]);
    d.extend(le32(4));
    for q in f {
        for &i in q {
            d.extend(le32(i));
        }
    }
    let vraw: Vec<u8> = v.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
    d.extend(buffer(&vraw, deflate));
    d.extend(buffer(&[], false));
    d.extend(buffer(&[], false));
    d.extend(buffer(&[], false));
    let craw: Vec<u8> = colours
        .map(|c| c.iter().flatten().copied().collect())
        .unwrap_or_default();
    d.extend(buffer(&craw, false));
    d
}

/// Version-5 attributes: id, layer, then items (colour by object when `colour` is set).
fn attributes(id: u8, layer: i32, colour: Option<[u8; 4]>, mode: u8) -> Vec<u8> {
    let mut d = vec![0x20];
    d.extend([id; 16]);
    d.extend(layer.to_le_bytes());
    if let Some(c) = colour {
        d.push(6);
        d.extend(c);
    }
    if mode != 0 {
        d.push(12);
        d.push(mode);
    }
    if colour.is_some() {
        d.push(13);
        d.push(1);
    }
    d.push(0);
    d
}

fn record(kind: u32, class: Uuid, data: &[u8], attrs: &[u8]) -> Vec<u8> {
    let mut body = short(TCODE_OBJECT_RECORD_TYPE, i64::from(kind));
    body.extend(object(class, data));
    body.extend(chunk(TCODE_OBJECT_RECORD_ATTRIBUTES, attrs));
    body.extend(short(0x8200_007F, 0));
    chunk(TCODE_OBJECT_RECORD, &body)
}

fn utf16(s: &str) -> Vec<u8> {
    let u: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let mut out = le32(u.len() as u32).to_vec();
    out.extend(u.iter().flat_map(|x| x.to_le_bytes()));
    out
}

fn layer(name: &str, colour: [u8; 4], visible: bool) -> Vec<u8> {
    let mut d = vec![0x11];
    d.extend(0i32.to_le_bytes());
    d.extend(0i32.to_le_bytes());
    d.extend(0i32.to_le_bytes());
    d.extend((-1i32).to_le_bytes());
    d.extend(0i32.to_le_bytes());
    d.extend(colour);
    d.extend([0u8; 20]);
    d.extend(utf16(name));
    d.push(u8::from(visible));
    chunk(
        TCODE_LAYER_RECORD,
        &object(Uuid::parse("95809813-E985-11d3-BFE5-0010830122F0"), &d),
    )
}

fn table(t: u32, records: &[Vec<u8>]) -> Vec<u8> {
    let mut body: Vec<u8> = records.concat();
    body.extend(short(TCODE_ENDOFTABLE, 0));
    chunk(t, &body)
}

fn archive(tables: &[Vec<u8>]) -> Vec<u8> {
    let mut d = b"3D Geometry File Format       50".to_vec();
    d.extend(chunk(1, b"written by the specular tests"));
    let mut props = short(TCODE_PROPERTIES_OPENNURBS_VERSION, 201_001_015);
    let mut app = vec![0x10];
    app.extend(utf16("Specular tests"));
    app.extend(utf16(""));
    app.extend(utf16(""));
    props.extend(chunk(TCODE_PROPERTIES_APPLICATION, &app));
    d.extend(table(TCODE_PROPERTIES_TABLE, &[props]));
    let mut units = 100i32.to_le_bytes().to_vec();
    units.extend(2u32.to_le_bytes());
    units.extend([0u8; 24]);
    d.extend(table(
        TCODE_SETTINGS_TABLE,
        &[chunk(TCODE_SETTINGS_UNITSANDTOLS, &units)],
    ));
    for t in tables {
        d.extend_from_slice(t);
    }
    let size = d.len() as u64 + 16;
    d.extend(chunk(TCODE_ENDOFFILE, &size.to_le_bytes()));
    d
}

const SQUARE: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
];

#[test]
fn meshes_with_colours_layers_and_units() {
    let quad = mesh_data(&SQUARE, &[[0, 1, 2, 3]], None, false);
    let tri = mesh_data(&SQUARE, &[[0, 1, 2, 2]], None, true);
    let bytes = archive(&[
        table(
            TCODE_LAYER_TABLE,
            &[
                layer("Red", [255, 0, 0, 0], true),
                layer("Off", [0, 0, 255, 0], false),
            ],
        ),
        table(
            TCODE_OBJECT_TABLE,
            &[
                // By layer (red), by object (green), and one on a hidden layer.
                record(0x20, MESH, &quad, &attributes(1, 0, None, 0)),
                record(0x20, MESH, &tri, &attributes(2, 0, Some([0, 255, 0, 0]), 0)),
                record(0x20, MESH, &tri, &attributes(3, 1, None, 0)),
            ],
        ),
    ]);
    let m = read(&bytes, &Limits::default()).unwrap();
    assert_eq!(m.triangle_count(), 3);
    assert_eq!(m.unit, Unit::Millimetre);
    assert_eq!(m.up, Up::Z);
    assert_eq!(m.materials.len(), 2);
    assert_eq!(m.materials[0].name, "Red");
    assert_eq!(m.materials[0].base_color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(m.materials[1].base_color, [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(m.generator.as_deref(), Some("Specular tests"));
    assert!(
        m.notes.iter().any(|n| n.contains("1 hidden")),
        "{:?}",
        m.notes
    );
    let f = facts(&bytes);
    let get = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("Rhino version"), Some("5"));
    assert_eq!(get("Units"), Some("millimetres"));
    assert_eq!(get("Meshes"), Some("3"));
    assert_eq!(get("Layers"), Some("2"));
    assert_eq!(get("Saved by"), Some("Specular tests"));
}

#[test]
fn block_instances_place_their_definition() {
    let tri = mesh_data(&SQUARE, &[[0, 1, 2, 2]], Some(&[[9, 9, 9, 255]; 4]), false);
    let def_id = Uuid([7; 16]);
    let mut idef = vec![0x10];
    idef.extend(def_id.0);
    idef.extend(1i32.to_le_bytes());
    idef.extend([5u8; 16]);
    idef.extend(utf16("Block"));
    let mut iref = vec![0x10];
    iref.extend(def_id.0);
    let x: [f64; 16] = [
        1.0, 0.0, 0.0, 10.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    for v in x {
        iref.extend(v.to_le_bytes());
    }
    iref.extend([0u8; 48]);
    let bytes = archive(&[
        table(
            TCODE_INSTANCE_DEFINITION_TABLE,
            &[chunk(
                TCODE_INSTANCE_DEFINITION_RECORD,
                &object(Uuid::parse("26F8BFF6-2618-417f-A158-153D64A94989"), &idef),
            )],
        ),
        table(
            TCODE_OBJECT_TABLE,
            &[
                record(0x20, MESH, &tri, &attributes(5, 0, None, 3)),
                record(0x1000, INSTANCE_REF, &iref, &attributes(6, 0, None, 0)),
                record(0x1000, INSTANCE_REF, &iref, &attributes(8, 0, None, 0)),
            ],
        ),
    ]);
    let m = read(&bytes, &Limits::default()).unwrap();
    // The definition's triangle twice, moved by 10 in x; not drawn where it is defined.
    assert_eq!(m.triangle_count(), 2);
    assert_eq!(m.bounds.min, [10.0, 0.0, 0.0]);
    assert_eq!(m.bounds.max, [11.0, 1.0, 0.0]);
    assert_eq!(m.colors.as_ref().unwrap()[0], [9, 9, 9, 255]);
}

/// A definition that places itself ten times is cut where it repeats, not followed
/// 10^16 times.
#[test]
fn self_placing_blocks_end() {
    let tri = mesh_data(&SQUARE, &[[0, 1, 2, 2]], None, false);
    let def_id = Uuid([7; 16]);
    let mut idef = vec![0x10];
    idef.extend(def_id.0);
    idef.extend(11i32.to_le_bytes());
    idef.extend([5u8; 16]);
    for k in 0..10u8 {
        idef.extend([20 + k; 16]);
    }
    idef.extend(utf16("Loop"));
    let mut iref = vec![0x10];
    iref.extend(def_id.0);
    for v in [
        1.0f64, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ] {
        iref.extend(v.to_le_bytes());
    }
    iref.extend([0u8; 48]);
    let mut records = vec![record(0x20, MESH, &tri, &attributes(5, 0, None, 3))];
    for k in 0..10u8 {
        records.push(record(
            0x1000,
            INSTANCE_REF,
            &iref,
            &attributes(20 + k, 0, None, 3),
        ));
    }
    records.push(record(
        0x1000,
        INSTANCE_REF,
        &iref,
        &attributes(99, 0, None, 0),
    ));
    let bytes = archive(&[
        table(
            TCODE_INSTANCE_DEFINITION_TABLE,
            &[chunk(
                TCODE_INSTANCE_DEFINITION_RECORD,
                &object(Uuid::parse("26F8BFF6-2618-417f-A158-153D64A94989"), &idef),
            )],
        ),
        table(TCODE_OBJECT_TABLE, &records),
    ]);
    let m = read(&bytes, &Limits::default()).unwrap();
    assert_eq!(m.triangle_count(), 1);
    assert!(
        m.notes.iter().any(|n| n.contains("inside themselves")),
        "{:?}",
        m.notes
    );
}

// ------------------------------------------------------------------------- exact shapes

fn f64s(v: &[f64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn i32s(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn numbers(v: &[f64]) -> Vec<u8> {
    [i32s(&[v.len() as i32]), f64s(v)].concat()
}

fn indices(v: &[i32]) -> Vec<u8> {
    [i32s(&[v.len() as i32]), i32s(v)].concat()
}

const LINE_CURVE: Uuid = Uuid::parse("4ED7D4DB-E947-11d3-BFE5-0010830122F0");
const ARC_CURVE: Uuid = Uuid::parse("CF33BE2A-09B4-11d4-BFFB-0010830122F0");
const POLYLINE_CURVE: Uuid = Uuid::parse("4ED7D4E6-E947-11d3-BFE5-0010830122F0");
const POLY_CURVE: Uuid = Uuid::parse("4ED7D4E0-E947-11d3-BFE5-0010830122F0");
const NURBS_CURVE: Uuid = Uuid::parse("4ED7D4DD-E947-11d3-BFE5-0010830122F0");
const NURBS_SURFACE: Uuid = Uuid::parse("4ED7D4DE-E947-11d3-BFE5-0010830122F0");
const PLANE_SURFACE: Uuid = Uuid::parse("4ED7D4DF-E947-11d3-BFE5-0010830122F0");
const REV_SURFACE: Uuid = Uuid::parse("A16220D3-163B-11d4-8000-0010830122F0");
const SUM_SURFACE: Uuid = Uuid::parse("C4CD5359-446D-4690-9FF5-29059732472B");
const POINT: Uuid = Uuid::parse("C3101A1D-F157-11d3-BFE7-0010830122F0");
const POINT_CLOUD: Uuid = Uuid::parse("2488F347-F8FA-11d3-BFEC-0010830122F0");

fn line(a: [f64; 3], b: [f64; 3]) -> Vec<u8> {
    let d = [
        vec![0x10],
        f64s(&a),
        f64s(&b),
        f64s(&[0.0, 1.0]),
        i32s(&[3]),
    ];
    object(LINE_CURVE, &d.concat())
}

/// The plane through `o` with these axes, and its equation.
fn plane(o: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Vec<u8> {
    let z = crate::curved::geom::cross(x, y);
    let d = -crate::curved::geom::dot(z, o);
    [&o[..], &x, &y, &z, &z, &[d]]
        .iter()
        .flat_map(|v| f64s(v))
        .collect()
}

/// A circle about z, by its angles.
fn arc(centre: [f64; 3], r: f64, angles: [f64; 2]) -> Vec<u8> {
    let d = [
        vec![0x10],
        plane(centre, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        f64s(&[r]),
        f64s(&[0.0; 9]),
        f64s(&angles),
        f64s(&angles),
        i32s(&[3]),
    ];
    object(ARC_CURVE, &d.concat())
}

/// Objects some of which may be missing, as an array of curves or surfaces.
fn array(list: &[Option<Vec<u8>>]) -> Vec<u8> {
    let mut d = vec![0x10];
    d.extend(i32s(&[list.len() as i32]));
    for o in list {
        d.extend(i32s(&[i32::from(o.is_some())]));
        d.extend(o.iter().flatten());
    }
    chunk(TCODE_ANONYMOUS_CHUNK, &d)
}

fn entries(list: &[Vec<u8>]) -> Vec<u8> {
    let d = [vec![0x10], i32s(&[list.len() as i32]), list.concat()];
    chunk(TCODE_ANONYMOUS_CHUNK, &d.concat())
}

/// A chunk of its own with a version in two numbers.
fn versioned(minor: i32, body: &[u8]) -> Vec<u8> {
    chunk(TCODE_ANONYMOUS_CHUNK, &[&i32s(&[1, minor]), body].concat())
}

/// A curve, the points it joins, and where its parameter ends.
type Edge = (Vec<u8>, [i32; 2], f64);

/// A B-rep of one face on `surface`: its loops, each of closed runs of edges along `edges`
/// (which join `points`).
fn brep(
    surface: Vec<u8>,
    points: &[[f64; 3]],
    edges: &[Edge],
    loops: &[&[i32]],
    reversed: bool,
) -> Vec<u8> {
    let of = |i: usize| -> Vec<i32> {
        let mut at = 0;
        for l in &loops[..i] {
            at += l.len() as i32;
        }
        (at..at + loops[i].len() as i32).collect()
    };
    let vertices: Vec<Vec<u8>> = (points.iter().enumerate())
        .map(|(i, p)| [i32s(&[i as i32]), f64s(p), indices(&[]), f64s(&[0.0])].concat())
        .collect();
    let edge = |(i, (_, ends, to)): (usize, &Edge)| {
        let part = f64s(&[0.0, *to]);
        let head = i32s(&[i as i32, i as i32, 0]);
        [
            head,
            part.clone(),
            i32s(ends),
            indices(&[]),
            f64s(&[0.0]),
            part,
        ]
        .concat()
    };
    let trims: Vec<Vec<u8>> = (loops.iter().flat_map(|l| l.iter()).enumerate())
        .map(|(i, e)| {
            [
                i32s(&[i as i32, -1]),
                f64s(&[0.0, 1.0]),
                i32s(&[*e, 0, 0, 0, 1, 0, 0]),
                f64s(&[0.0; 2 + 2 + 1 + 3 + 2]),
            ]
            .concat()
        })
        .collect();
    let rings: Vec<Vec<u8>> = (0..loops.len())
        .map(|i| {
            let kind = if i == 0 { 1 } else { 2 };
            [i32s(&[i as i32]), indices(&of(i)), i32s(&[kind, 0])].concat()
        })
        .collect();
    let all: Vec<i32> = (0..loops.len() as i32).collect();
    let face = [
        i32s(&[0]),
        indices(&all),
        i32s(&[0, i32::from(reversed), 0]),
    ]
    .concat();
    let curves: Vec<Option<Vec<u8>>> = edges.iter().map(|e| Some(e.0.clone())).collect();
    [
        vec![0x31],
        array(&[]),
        array(&curves),
        array(&[Some(surface)]),
        entries(&vertices),
        entries(&edges.iter().enumerate().map(edge).collect::<Vec<_>>()),
        entries(&trims),
        entries(&rings),
        entries(&[face]),
        vec![0; 48],
        chunk(TCODE_ANONYMOUS_CHUNK, &[0]),
        chunk(TCODE_ANONYMOUS_CHUNK, &[0]),
    ]
    .concat()
}

fn one(kind: u32, class: Uuid, data: &[u8]) -> Vec<u8> {
    let r = record(kind, class, data, &attributes(1, 0, None, 0));
    archive(&[table(TCODE_OBJECT_TABLE, &[r])])
}

fn shown(kind: u32, class: Uuid, data: &[u8]) -> Mesh {
    read(&one(kind, class, data), &Limits::default()).unwrap()
}

/// The area of the triangles, and the volume they enclose (positive when they face out).
fn measure(m: &Mesh) -> (f64, f64) {
    use crate::curved::geom::{cross, dot, sub};
    let at = |i: u32| m.positions[i as usize].map(f64::from);
    let mut sum = (0.0, 0.0);
    for t in m.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(at);
        let n = cross(sub(b, a), sub(c, a));
        sum.0 += dot(n, n).sqrt() / 2.0;
        sum.1 += dot(a, n) / 6.0;
    }
    sum
}

fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} is not near {b}");
}

const CORNERS: [[f64; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [10.0, 0.0, 0.0],
    [10.0, 10.0, 0.0],
    [0.0, 10.0, 0.0],
];

fn sides(p: [[f64; 3]; 4], first: i32) -> Vec<Edge> {
    (0..4)
        .map(|i| {
            let ends = [first + i, first + (i + 1) % 4];
            (line(p[i as usize], p[(i as usize + 1) % 4]), ends, 1.0)
        })
        .collect()
}

fn flat() -> Vec<u8> {
    let d = [
        vec![0x11],
        plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        f64s(&[0.0, 1.0, 0.0, 1.0]),
        f64s(&[-5.0, 20.0, -5.0, 20.0]),
    ];
    object(PLANE_SURFACE, &d.concat())
}

#[test]
fn breps_without_meshes_are_divided() {
    // A square with a square hole.
    let hole = [
        [2.0, 2.0, 0.0],
        [2.0, 5.0, 0.0],
        [5.0, 5.0, 0.0],
        [5.0, 2.0, 0.0],
    ];
    let points = [CORNERS, hole].concat();
    let edges = [sides(CORNERS, 0), sides(hole, 4)].concat();
    for reversed in [false, true] {
        let b = brep(
            flat(),
            &points,
            &edges,
            &[&[0, 1, 2, 3], &[4, 5, 6, 7]],
            reversed,
        );
        let m = shown(0x10, super::objects::BREPS[0], &b);
        near(measure(&m).0, 91.0, 1e-3);
        let up = if reversed { -1.0 } else { 1.0 };
        assert!(
            m.normals.iter().all(|n| (n[2] - up).abs() < 1e-6),
            "{:?}",
            m.normals
        );
        assert!(m.notes.is_empty(), "{:?}", m.notes);
    }
    // Its edge round: a disc.
    let turn = std::f64::consts::TAU;
    let round = [(arc([0.0; 3], 2.0, [0.0, turn]), [0, 0], turn)];
    let b = brep(flat(), &[[2.0, 0.0, 0.0]], &round, &[&[0]], false);
    let m = shown(0x10, super::objects::BREPS[0], &b);
    near(measure(&m).0, 4.0 * std::f64::consts::PI, 0.1);
}

/// The square of [`breps_without_meshes_are_divided`] as Rhino 2 and 1 wrote it.
#[test]
fn breps_of_old_versions() {
    let hole = [
        [2.0, 2.0, 0.0],
        [2.0, 5.0, 0.0],
        [5.0, 5.0, 0.0],
        [5.0, 2.0, 0.0],
    ];
    let edges = [sides(CORNERS, 0), sides(hole, 4)].concat();
    let chain = |own: &[u8]| {
        let head = [i32s(&[1, 0, 0]), f64s(&[0.0; 6]), numbers(&[0.0, 1.0])].concat();
        [vec![0x10], head, own.to_vec()].concat()
    };
    let sheet = {
        let mut d = vec![0x10];
        d.extend(i32s(&[3, 0, 2, 2, 2, 2, 0, 0]));
        d.extend([0; 48]);
        d.extend(numbers(&[0.0, 1.0]));
        d.extend(numbers(&[0.0, 1.0]));
        d.extend(i32s(&[4]));
        for (x, y) in [(-5.0, -5.0), (-5.0, 20.0), (20.0, -5.0), (20.0, 20.0)] {
            d.extend(f64s(&[x, y, 0.0]));
        }
        d
    };
    let mut old = vec![0x20];
    old.extend(i32s(&[1, 8, 2, 8, 0]));
    old.extend([0; 48]);
    for e in edges.iter().chain(&edges) {
        old.extend(chain(&e.0));
    }
    old.extend(&sheet);
    old.extend(i32s(&[0, 0, 0, 0]));
    old.extend([0; 48]);
    old.extend(i32s(&[2]));
    for l in 0..2 {
        old.extend(i32s(&[l, l]));
        old.extend([0; 32]);
        old.extend(i32s(&[4]));
        for k in 0..4 {
            old.extend(i32s(&[4 * l + k, -1]));
            old.push(0);
            old.extend(i32s(&[4 * l + k, 0, 0, 0]));
            old.extend([0; 16]);
        }
    }
    let m = shown(0x10, super::objects::BREPS[0], &old);
    near(measure(&m).0, 91.0, 1e-3);
    assert!(m.notes.is_empty(), "{:?}", m.notes);
    for n in 0..old.len() {
        let _ = read(
            &one(0x10, super::objects::BREPS[0], &old[..n]),
            &Limits::default(),
        );
    }
}

#[test]
fn surfaces_are_divided() {
    // A quarter of a cylinder of radius 1 and height 2, exact as a rational surface.
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let mut d = vec![0x10];
    d.extend(i32s(&[3, 1, 3, 2, 3, 2, 0, 0]));
    d.extend([0; 48]);
    d.extend(numbers(&[0.0, 0.0, 1.0, 1.0]));
    d.extend(numbers(&[0.0, 2.0]));
    d.extend(i32s(&[6]));
    for (x, y, w) in [(1.0, 0.0, 1.0), (1.0, 1.0, w), (0.0, 1.0, 1.0)] {
        for z in [0.0, 2.0] {
            d.extend(f64s(&[x * w, y * w, z * w, w]));
        }
    }
    let m = shown(8, NURBS_SURFACE, &d);
    near(measure(&m).0, std::f64::consts::PI, 0.01);
    for (p, n) in m.positions.iter().zip(&m.normals) {
        near(f64::from(p[0].hypot(p[1])), 1.0, 1e-3);
        near(f64::from(p[0] * n[0] + p[1] * n[1]), 1.0, 1e-3);
    }
    // A plane by its extents.
    let m = shown(
        8,
        PLANE_SURFACE,
        &[
            vec![0x11],
            plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            f64s(&[0.0, 1.0, 0.0, 1.0]),
            f64s(&[0.0, 4.0, 0.0, 3.0]),
        ]
        .concat(),
    );
    near(measure(&m).0, 12.0, 1e-4);
    // A line turned about the z axis: a tube, or half of one.
    for (turn, whole) in [(1.0, 4.0), (0.5, 2.0)] {
        let angles = f64s(&[0.0, turn * std::f64::consts::TAU]);
        let d = [
            vec![0x20],
            f64s(&[0.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
            angles.clone(),
            angles,
            vec![0; 48],
            i32s(&[0]),
            vec![1],
            line([2.0, 0.0, 0.0], [2.0, 0.0, 1.0]),
        ];
        let m = shown(8, REV_SURFACE, &d.concat());
        near(measure(&m).0, whole * std::f64::consts::PI, 0.05);
        for (p, n) in m.positions.iter().zip(&m.normals) {
            near(f64::from(p[0] * n[0] + p[1] * n[1]), 2.0, 0.01);
        }
    }
    // One line drawn along another.
    let d = [
        vec![0x10],
        f64s(&[1.0, 1.0, 1.0]),
        vec![0; 48],
        line([0.0; 3], [3.0, 0.0, 0.0]),
        line([0.0; 3], [0.0, 2.0, 0.0]),
    ];
    let m = shown(8, SUM_SURFACE, &d.concat());
    near(measure(&m).0, 6.0, 1e-4);
    assert_eq!((m.bounds.min, m.bounds.max), ([1.0; 3], [4.0, 3.0, 1.0]));
}

#[test]
fn extrusions_without_meshes_are_divided() {
    let extruded = |profile: Vec<u8>, profiles: i32| {
        let d = [
            profile,
            f64s(&[0.0, 0.0, 0.0, 0.0, 0.0, 10.0]),
            f64s(&[0.0, 0.5]),
            f64s(&[0.0, 1.0, 0.0]),
            vec![0, 0],
            f64s(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]),
            f64s(&[0.0, 1.0]),
            vec![0],
            i32s(&[profiles]),
            vec![1, 1],
        ];
        shown(
            0x4000_0000,
            super::objects::EXTRUSION,
            &versioned(2, &d.concat()),
        )
    };
    let ring = |p: &[[f64; 3]]| {
        let closed: Vec<f64> = p.iter().chain(p.first()).flatten().copied().collect();
        let t: Vec<f64> = (0..=p.len()).map(|i| i as f64).collect();
        let n = i32s(&[p.len() as i32 + 1]);
        let d = [vec![0x10], n, f64s(&closed), numbers(&t), i32s(&[2])];
        object(POLYLINE_CURVE, &d.concat())
    };
    // Half of the path: five high.
    let m = extruded(ring(&CORNERS), 1);
    let (area, volume) = measure(&m);
    near(area, 400.0, 1e-2);
    near(volume, 500.0, 1e-2);
    // With a hole through it, given as a curve of its own.
    let hole = [
        [2.0, 2.0, 0.0],
        [2.0, 5.0, 0.0],
        [5.0, 5.0, 0.0],
        [5.0, 2.0, 0.0],
    ];
    let both = [
        vec![0x10],
        i32s(&[2, 0, 0]),
        vec![0; 48],
        numbers(&[0.0, 1.0, 2.0]),
        ring(&CORNERS),
        ring(&hole),
    ];
    let m = extruded(object(POLY_CURVE, &both.concat()), 2);
    near(measure(&m).1, 91.0 * 5.0, 1e-2);
    // A round one.
    let m = extruded(arc([0.0; 3], 1.0, [0.0, std::f64::consts::TAU]), 1);
    near(measure(&m).1, 5.0 * std::f64::consts::PI, 0.1);
}

#[test]
fn curves_and_points_are_lines_and_dots() {
    // A curve of two pieces: a parabola, and a line on from it.
    let bent = [
        vec![0x11],
        i32s(&[3, 0, 3, 3, 0, 0]),
        vec![0; 48],
        numbers(&[0.0, 0.0, 1.0, 1.0]),
        i32s(&[3]),
        f64s(&[0.0, 0.0, 0.0, 1.0, 2.0, 0.0, 2.0, 0.0, 0.0]),
    ];
    let both = [
        vec![0x10],
        i32s(&[2, 0, 0]),
        vec![0; 48],
        numbers(&[0.0, 1.0, 2.0]),
        object(NURBS_CURVE, &bent.concat()),
        line([2.0, 0.0, 0.0], [5.0, 0.0, 0.0]),
    ];
    let m = shown(4, POLY_CURVE, &both.concat());
    assert_eq!(m.triangle_count(), m.thin.triangles);
    assert!(m.thin.segments > 8, "{}", m.thin.segments);
    near(f64::from(m.bounds.max[0]), 5.0, 0.1);
    near(f64::from(m.bounds.max[1]), 1.0, 0.1);
    // A point, and a cloud with colours.
    let m = shown(1, POINT, &[vec![0x10], f64s(&[1.0, 2.0, 3.0])].concat());
    assert_eq!(m.thin.points, 1);
    let cloud = [
        vec![0x11],
        i32s(&[2]),
        f64s(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
        plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        vec![0; 48],
        i32s(&[0, 0, 2]),
        vec![255, 0, 0, 0, 0, 255, 0, 0],
    ];
    let m = shown(2, POINT_CLOUD, &cloud.concat());
    assert_eq!(m.thin.points, 2);
    let colours = m.colors.unwrap();
    assert!(colours.contains(&[255, 0, 0, 255]) && colours.contains(&[0, 255, 0, 255]));
}

/// Rhino 2 and 3 had classes of their own for the same curves and surfaces.
#[test]
fn classes_of_old_versions() {
    const OLD_POLY: Uuid = Uuid::parse("EF638317-154B-11d4-8000-0010830122F0");
    const OLD_NURBS: Uuid = Uuid::parse("5EAF1119-0B51-11d4-BFFE-0010830122F0");
    let straight = [
        vec![0x11],
        i32s(&[3, 0, 2, 2, 0, 0]),
        vec![0; 48],
        numbers(&[0.0, 1.0]),
        i32s(&[2]),
        f64s(&[0.0, 0.0, 0.0, 7.0, 0.0, 0.0]),
    ];
    let one = [
        vec![0x10],
        i32s(&[1, 0, 0]),
        vec![0; 48],
        numbers(&[0.0, 1.0]),
        object(OLD_NURBS, &straight.concat()),
    ];
    let m = shown(4, OLD_POLY, &one.concat());
    assert!(m.thin.segments > 0);
    near(f64::from(m.bounds.max[0]), 7.0, 0.1);
}

#[test]
fn arrows_and_words() {
    use super::shapes::{ARROW, TEXT_DOT, words};
    let arrow = [vec![0x10], f64s(&[0.0, 0.0, 0.0, 0.0, 0.0, 6.0])];
    let m = shown(0x200, ARROW, &arrow.concat());
    assert_eq!(m.thin.segments, 3);
    let dot = [
        vec![0x10],
        f64s(&[1.0, 2.0, 3.0]),
        i32s(&[14]),
        utf16("two\nlines"),
        utf16("SANS"),
        i32s(&[0]),
    ];
    let dot = dot.concat();
    let got = words(&mut Cur::new(&dot, 0, false)).unwrap();
    assert_eq!(got, ([1.0, 2.0, 3.0], "two\nlines".into(), "SANS".into()));
    for n in 0..dot.len() {
        let _ = read(&one(0x2000, TEXT_DOT, &dot[..n]), &Limits::default());
    }
}

/// Damage anywhere in a shape ends in an error or in less being shown.
#[test]
fn damaged_shapes_do_not_panic() {
    let good = brep(
        flat(),
        &CORNERS,
        &sides(CORNERS, 0),
        &[&[0, 1, 2, 3]],
        false,
    );
    let bytes = one(0x10, super::objects::BREPS[0], &good);
    for i in (300..bytes.len()).step_by(3) {
        for v in [0, 0x7f, 0xff] {
            let mut b = bytes.clone();
            b[i] = v;
            let _ = read(&b, &Limits::default());
        }
    }
}

#[test]
fn models_with_nothing_to_draw_are_refused_with_the_reason() {
    // A B-rep whose lists are empty though a face is counted, and no render meshes.
    let mut brep = vec![0x31];
    for _ in 0..7 {
        brep.extend(chunk(TCODE_ANONYMOUS_CHUNK, &[0x10, 0, 0, 0, 0]));
    }
    brep.extend(chunk(TCODE_ANONYMOUS_CHUNK, &[0x10, 1, 0, 0, 0]));
    brep.extend([0u8; 48]);
    brep.extend(chunk(TCODE_ANONYMOUS_CHUNK, &[0]));
    brep.extend(chunk(TCODE_ANONYMOUS_CHUNK, &[0]));
    let bytes = archive(&[table(
        TCODE_OBJECT_TABLE,
        &[record(
            0x10,
            super::objects::BREPS[0],
            &brep,
            &attributes(1, 0, None, 0),
        )],
    )]);
    match read(&bytes, &Limits::default()) {
        Err(Error::Unsupported(m)) => assert_eq!(m, NO_RENDER_MESHES),
        other => panic!("{:?}", other.map(|m| m.triangle_count())),
    }
    let f = facts(&bytes);
    assert!(
        f.contains(&("Render meshes".into(), "not saved".into())),
        "{f:?}"
    );
    // Rhino 1 archives say so.
    match read(b"3D Geometry File Format        1", &Limits::default()) {
        Err(Error::Unsupported(m)) => assert_eq!(m, RHINO1),
        other => panic!("{:?}", other.map(|m| m.triangle_count())),
    }
}

#[test]
fn preview_becomes_a_bmp() {
    let mut img = Vec::new();
    for v in [40i32, 2, 2] {
        img.extend(v.to_le_bytes());
    }
    img.extend(1i16.to_le_bytes());
    img.extend(24i16.to_le_bytes());
    img.extend(0i32.to_le_bytes());
    img.extend(16i32.to_le_bytes());
    img.extend([0u8; 16]);
    let pixels = [10u8; 16];
    img.extend(buffer(&pixels, true));
    let mut d = b"3D Geometry File Format       60".to_vec();
    d.extend(chunk(1, b""));
    d.extend(table(
        TCODE_PROPERTIES_TABLE,
        &[chunk(TCODE_PROPERTIES_COMPRESSED_PREVIEWIMAGE, &img)],
    ));
    let bmp = preview_bmp(&d).expect("a preview");
    assert!(bmp.starts_with(b"BM"));
    assert_eq!(bmp.len(), 14 + 40 + 16);
    assert_eq!(&bmp[54..], &pixels);
    assert!(facts(&d).contains(&("Preview image".into(), "2 × 2".into())));
}

#[test]
fn junk_is_an_error_not_a_panic() {
    let good = archive(&[table(
        TCODE_OBJECT_TABLE,
        &[record(
            0x20,
            MESH,
            &mesh_data(&SQUARE, &[[0, 1, 2, 3]], None, true),
            &attributes(1, 0, None, 0),
        )],
    )]);
    assert!(read(&good, &Limits::default()).is_ok());
    for cut in (0..good.len()).step_by(7) {
        let _ = read(&good[..cut], &Limits::default());
        let _ = facts(&good[..cut]);
        let _ = preview_bmp(&good[..cut]);
    }
    let mut flipped = good.clone();
    for i in (32..flipped.len()).step_by(13) {
        flipped[i] ^= 0xa5;
        let _ = read(&flipped, &Limits::default());
        let _ = facts(&flipped);
    }
    // Counts over the caps are refused before allocating.
    let tight = Limits {
        max_vertices: 3,
        ..Limits::default()
    };
    assert!(read(&good, &tight).is_err());
}

// ------------------------------------------------------------------------------- corpus

fn corpus() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("SPECULAR_MODELS_EXTRA_CORPUS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../tools/corpus/models-extra"
            ))
        })
        .join("rhino");
    if dir.join("oracle.tsv").is_file() {
        Some(dir)
    } else {
        eprintln!("skipped: no Rhino corpus at {}", dir.display());
        None
    }
}

/// Every corpus file against rhino3dm: triangles (faces, quads split), vertices and bounds
/// of what is drawn, within 1e-4 of the model's size.
#[test]
fn corpus_matches_rhino3dm() {
    let Some(dir) = corpus() else { return };
    let tsv = std::fs::read_to_string(dir.join("oracle.tsv")).unwrap();
    let mut rows: std::collections::BTreeMap<String, HashMap<String, String>> = Default::default();
    for l in tsv.lines().skip(1) {
        let c: Vec<&str> = l.split('\t').collect();
        if c.len() == 3 {
            rows.entry(c[0].to_owned())
                .or_default()
                .insert(c[1].to_owned(), c[2].to_owned());
        }
    }
    let (mut files, mut mismatches) = (0, Vec::new());
    let mut slowest: Option<(String, f64)> = None;
    let t0 = std::time::Instant::now();
    for (rel, facts_) in &rows {
        let bytes = std::fs::read(dir.join(rel)).unwrap();
        files += 1;
        let tris: usize = facts_.get("tris").and_then(|v| v.parse().ok()).unwrap_or(0);
        let t = std::time::Instant::now();
        let got = read(&bytes, &Limits::default());
        let ms = t.elapsed().as_secs_f64() * 1e3;
        if slowest.as_ref().is_none_or(|(_, s)| ms > *s) {
            slowest = Some((rel.clone(), ms));
        }
        // The reasons given for some refusals.
        let expect = match rel.as_str() {
            "rhino3dm/subd.3dm" | "opennurbs/v7_rhino_logo_subd.3dm" => Some(SUBD_ONLY),
            _ => None,
        };
        if let Some(want) = expect
            && !matches!(&got, Err(Error::Unsupported(m)) if m == want)
        {
            mismatches.push(format!("{rel}: not refused with “{want}”"));
        }
        if super::archive::header(&bytes).is_some_and(|h| h.raw == 1) {
            // Rhino 1 archives: refused (rhino3dm reads their legacy records).
            if !matches!(&got, Err(Error::Unsupported(m)) if m == RHINO1) {
                mismatches.push(format!("{rel}: a Rhino 1 file not refused"));
            }
            continue;
        }
        // rhino3dm draws saved meshes only: where it has none, or curves are drawn too, there
        // is nothing to compare with.
        if tris == 0 {
            continue;
        }
        let m = match got {
            Ok(m) => m,
            Err(e) => {
                mismatches.push(format!("{rel}: {e}"));
                continue;
            }
        };
        if m.thin.triangles > 0 || m.triangle_count() > tris {
            continue;
        }
        if m.triangle_count() != tris {
            mismatches.push(format!(
                "{rel}: {} triangles, rhino3dm {tris}",
                m.triangle_count()
            ));
        }
        let parse = |k: &str| -> Option<[f32; 3]> {
            let v: Vec<f32> = facts_
                .get(k)?
                .split(',')
                .filter_map(|x| x.parse().ok())
                .collect();
            (v.len() == 3).then(|| [v[0], v[1], v[2]])
        };
        if let (Some(lo), Some(hi)) = (parse("min"), parse("max")) {
            let size = (0..3).map(|c| hi[c] - lo[c]).fold(0f32, f32::max).max(1e-6);
            let tol = size * 1e-4;
            let off = (0..3)
                .map(|c| {
                    (m.bounds.min[c] - lo[c])
                        .abs()
                        .max((m.bounds.max[c] - hi[c]).abs())
                })
                .fold(0f32, f32::max);
            if off > tol {
                mismatches.push(format!(
                    "{rel}: bounds {:?}–{:?}, rhino3dm {lo:?}–{hi:?}",
                    m.bounds.min, m.bounds.max
                ));
            }
        }
    }
    eprintln!(
        "rhino corpus: {files} files, {} mismatches, {:.0} ms (slowest {slowest:?})",
        mismatches.len(),
        t0.elapsed().as_secs_f64() * 1e3
    );
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

/// Facts and previews of real files: every file whose properties carry a preview gives a
/// well-formed BMP; facts name the version, the application and the counts.
#[test]
fn corpus_facts_and_previews() {
    let Some(dir) = corpus() else { return };
    let (mut previews, mut files) = (0, 0);
    let mut paths = Vec::new();
    for sub in ["opennurbs", "rhino3dm", "gen"] {
        if let Ok(rd) = std::fs::read_dir(dir.join(sub)) {
            paths.extend(rd.flatten().map(|e| e.path()));
        }
    }
    paths.sort();
    for p in paths {
        let bytes = std::fs::read(&p).unwrap();
        files += 1;
        let f = facts(&bytes);
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        assert!(f.iter().any(|(k, _)| k == "Rhino version"), "{name}");
        if std::env::var_os("SPECULAR_RHINO_FACTS").is_some() {
            eprintln!("{name}: {f:?}");
            if let Ok(m) = read(&bytes, &Limits::default()) {
                let mats: Vec<_> = m
                    .materials
                    .iter()
                    .map(|x| (&x.name, x.base_color))
                    .collect();
                eprintln!("  materials {mats:?}\n  notes {:?}", m.notes);
            }
        }
        if let Some(bmp) = preview_bmp(&bytes) {
            previews += 1;
            let u32_at = |o: usize| u32::from_le_bytes(bmp[o..o + 4].try_into().unwrap());
            assert_eq!(u32_at(2) as usize, bmp.len(), "{name}");
            let (w, h) = (u32_at(18) as i32, u32_at(22) as i32);
            assert!(w > 0 && h != 0, "{name}");
            assert!(f.iter().any(|(k, _)| k == "Preview image"), "{name}");
        }
    }
    eprintln!("rhino corpus: {files} files, {previews} previews");
    assert!(previews > 10, "{previews}");
    let get = |file: &str, key: &str| {
        let f = facts(&std::fs::read(dir.join(file)).unwrap());
        f.into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
    };
    let ex = "opennurbs/v4_example_file.3dm";
    assert_eq!(get(ex, "Block instances").as_deref(), Some("3"));
    assert_eq!(get(ex, "Block definitions").as_deref(), Some("2"));
    let logo = "opennurbs/v7_rhino_logo_nurbs.3dm";
    assert_eq!(get(logo, "Render meshes").as_deref(), Some("saved"));
    let teapot = "opennurbs/v5_teapot.3dm";
    assert_eq!(get(teapot, "Render meshes").as_deref(), Some("not saved"));
    let mesh = "opennurbs/v6_my_mesh.3dm";
    assert_eq!(get(mesh, "Units").as_deref(), Some("millimetres"));
}
