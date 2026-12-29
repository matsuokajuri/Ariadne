use super::*;
use crate::{Limits, Mesh, Up};

#[test]
fn two_voxels_share_a_face() {
    let mut d = b"VOX \x96\x00\x00\x00MAIN\x00\x00\x00\x00".to_vec();
    let mut kids = Vec::new();
    kids.extend_from_slice(b"SIZE");
    kids.extend_from_slice(&12i32.to_le_bytes());
    kids.extend_from_slice(&0i32.to_le_bytes());
    for v in [2i32, 1, 1] {
        kids.extend_from_slice(&v.to_le_bytes());
    }
    kids.extend_from_slice(b"XYZI");
    kids.extend_from_slice(&12i32.to_le_bytes());
    kids.extend_from_slice(&0i32.to_le_bytes());
    kids.extend_from_slice(&2i32.to_le_bytes());
    kids.extend_from_slice(&[0, 0, 0, 1, 1, 0, 0, 2]);
    d.extend_from_slice(&(kids.len() as i32).to_le_bytes());
    d.extend_from_slice(&kids);
    d[12..16].copy_from_slice(&0i32.to_le_bytes());
    d[16..20].copy_from_slice(&(kids.len() as i32).to_le_bytes());
    assert!(is_vox(&d));
    let m = read_vox(&d[..], &Limits::default()).unwrap();
    // Ten outer faces of two triangles.
    assert_eq!(m.indices.len() / 3, 20);
}

fn vox(parts: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut kids = Vec::new();
    for (id, b) in parts {
        kids.extend_from_slice(*id);
        kids.extend_from_slice(&(b.len() as i32).to_le_bytes());
        kids.extend_from_slice(&0i32.to_le_bytes());
        kids.extend_from_slice(b);
    }
    let mut d = b"VOX \x96\x00\x00\x00MAIN".to_vec();
    d.extend_from_slice(&0i32.to_le_bytes());
    d.extend_from_slice(&(kids.len() as i32).to_le_bytes());
    d.extend_from_slice(&kids);
    d
}

/// Numbers, and words with their length before them.
fn pack(parts: &[std::result::Result<i32, &str>]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in parts {
        match p {
            Ok(n) => out.extend_from_slice(&n.to_le_bytes()),
            Err(w) => {
                out.extend_from_slice(&(w.len() as i32).to_le_bytes());
                out.extend_from_slice(w.as_bytes());
            }
        }
    }
    out
}

/// One model used twice, the second time a quarter turn round, a third time hidden.
#[test]
fn a_scene_turns_and_repeats_its_models() {
    // Three long and one wide, the last of another colour.
    let voxels = vec![3, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 2, 0, 0, 2];
    let put = |node: i32, layer: i32, r: &str, t: &str, hide: bool| {
        let mut p = vec![Ok(node), Ok(i32::from(hide))];
        if hide {
            p.extend([Err("_hidden"), Err("1")]);
        }
        p.extend([Ok(20), Ok(-1), Ok(layer), Ok(1), Ok(2)]);
        p.extend([Err("_r"), Err(r), Err("_t"), Err(t)]);
        (b"nTRN", pack(&p))
    };
    let d = vox(&[
        (b"SIZE", pack(&[Ok(3), Ok(1), Ok(1)])),
        (b"XYZI", voxels),
        (
            b"nTRN",
            pack(&[Ok(0), Ok(0), Ok(1), Ok(-1), Ok(-1), Ok(1), Ok(0)]),
        ),
        (
            b"nGRP",
            pack(&[Ok(1), Ok(0), Ok(4), Ok(10), Ok(11), Ok(12), Ok(13)]),
        ),
        // As it is, then with x along y and y along -x.
        put(10, 0, "4", "0 0 0", false),
        put(11, 0, "17", "10 0 0", false),
        put(12, 0, "4", "50 0 0", true),
        put(13, 7, "4", "90 0 0", false),
        (b"nSHP", pack(&[Ok(20), Ok(0), Ok(1), Ok(0), Ok(0)])),
        (
            b"LAYR",
            pack(&[Ok(7), Ok(1), Err("_hidden"), Err("1"), Ok(-1)]),
        ),
        (
            b"MATL",
            pack(&[
                Ok(2),
                Ok(2),
                Err("_type"),
                Err("_glass"),
                Err("_trans"),
                Err("0.5"),
            ]),
        ),
    ]);
    let m = read_vox(&d, &Limits::default()).unwrap();
    assert!(
        m.notes.iter().any(|n| n == "2 hidden objects"),
        "{:?}",
        m.notes
    );
    let (low, high) = (m.bounds.min, m.bounds.max);
    assert_eq!([low[0], high[0]], [-1.0, 10.0]);
    // The turned one stands along y.
    assert_eq!([low[1], high[1]], [-1.0, 2.0]);
    // The last voxel is glass, so the face behind it shows.
    assert_eq!(m.materials.len(), 2);
    assert_eq!(m.indices.len() / 3, 2 * 2 * (10 + 5));
}

/// Many faces become fewer rectangles that cover the same.
#[test]
fn neighbours_are_joined() {
    let looks = [Look::new([1, 2, 3]), Look::new([9, 9, 9])];
    let row = |plane, row, at: &[(u32, u16)]| -> Vec<Face> {
        let one = |(at, kind): &(u32, u16)| Face {
            plane,
            row,
            at: *at,
            long: 1,
            tall: 1,
            kind: *kind,
        };
        at.iter().map(one).collect()
    };
    let mut all = row(0, 0, &[(0, 1), (1, 1), (2, 2)]);
    all.extend(row(0, 1, &[(0, 1), (1, 1), (2, 2), (4, 1)]));
    all.extend(row(0, 3, &[(0, 1), (1, 1)]));
    all.extend(row(1, 4, &[(0, 1), (1, 1)]));
    let out = joined(all, &looks);
    let got: Vec<_> = (out.iter())
        .map(|f| (f.plane, f.row, f.at, f.long, f.tall))
        .collect();
    let want = [
        (0, 0, 0, 2, 2),
        (0, 0, 2, 1, 2),
        (0, 1, 4, 1, 1),
        (0, 3, 0, 2, 1),
        (1, 4, 0, 2, 1),
    ];
    assert_eq!(got, want);
}

/// Writes tags; `little` as the Bedrock edition does.
struct Out {
    b: Vec<u8>,
    little: bool,
}

impl Out {
    fn new(little: bool) -> Out {
        let mut o = Out {
            b: Vec::new(),
            little,
        };
        o.name(10, "");
        o
    }
    fn n(&mut self, v: i64, wide: usize) {
        let mut b = v.to_le_bytes()[..wide].to_vec();
        if !self.little {
            b.reverse();
        }
        self.b.extend(b);
    }
    fn text(&mut self, w: &str) {
        self.n(w.len() as i64, 2);
        self.b.extend_from_slice(w.as_bytes());
    }
    fn name(&mut self, kind: u8, w: &str) {
        self.b.push(kind);
        self.text(w);
    }
    fn short(&mut self, w: &str, v: i64) {
        self.name(2, w);
        self.n(v, 2);
    }
    fn int(&mut self, w: &str, v: i64) {
        self.name(3, w);
        self.n(v, 4);
    }
    fn word(&mut self, w: &str, v: &str) {
        self.name(8, w);
        self.text(v);
    }
    fn bytes(&mut self, w: &str, v: &[u8]) {
        self.name(7, w);
        self.n(v.len() as i64, 4);
        self.b.extend_from_slice(v);
    }
    fn list(&mut self, w: &str, kind: u8, n: usize) {
        self.name(9, w);
        self.b.push(kind);
        self.n(n as i64, 4);
    }
    fn ints(&mut self, w: &str, v: &[i64]) {
        self.list(w, 3, v.len());
        for v in v {
            self.n(*v, 4);
        }
    }
    fn end(&mut self) {
        self.b.push(0);
    }
}

/// A floor of two stones, a stair on one and glass on the other.
const HOUSE: [&str; 5] = [
    "minecraft:air",
    "minecraft:stone",
    "minecraft:oak_stairs[facing=east,half=bottom,shape=straight]",
    "minecraft:glass",
    "minecraft:something_new",
];

fn check(m: &Mesh, what: &str) {
    assert_eq!(
        [m.bounds.min, m.bounds.max],
        [[0.0; 3], [2.0, 2.0, 1.0]],
        "{what}"
    );
    assert!(
        m.notes.iter().any(|n| n == "4 blocks"),
        "{what}: {:?}",
        m.notes
    );
    // Two stones without the side between them and the stair's below it: 10 less one that
    // lies under nothing solid; the glass has all but the one on the stone.
    assert_eq!(m.materials.len(), 2, "{what}");
    assert_eq!(m.up, Up::Y);
}

#[test]
fn every_kind_of_building_is_the_same() {
    // Sponge, version 2.
    let mut o = Out::new(false);
    for (k, v) in [("Width", 2), ("Height", 2), ("Length", 1)] {
        o.short(k, v);
    }
    o.name(10, "Palette");
    for (i, k) in HOUSE.iter().enumerate() {
        o.int(k, i as i64);
    }
    o.end();
    o.bytes("BlockData", &[1, 1, 2, 3]);
    o.end();
    let a = read_blocks(&o.b, &Limits::default()).unwrap();
    check(&a, "schem");
    let faces = a.indices.len();

    // Litematica: a region that goes the other way, three bits for each.
    let kinds = |o: &mut Out| {
        for k in HOUSE {
            let (name, props) = k.split_once('[').unwrap_or((k, ""));
            o.word("Name", name);
            if !props.is_empty() {
                o.name(10, "Properties");
                for p in props.trim_end_matches(']').split(',') {
                    let (k, v) = p.split_once('=').unwrap();
                    o.word(k, v);
                }
                o.end();
            }
            o.end();
        }
    };
    let mut o = Out::new(false);
    o.name(10, "Regions");
    o.name(10, "One");
    for (k, v) in [("Position", [1, 0, 0]), ("Size", [-2, 2, 1])] {
        o.name(10, k);
        for (a, v) in ["x", "y", "z"].into_iter().zip(v) {
            o.int(a, v);
        }
        o.end();
    }
    o.list("BlockStatePalette", 10, HOUSE.len());
    kinds(&mut o);
    o.name(12, "BlockStates");
    o.n(1, 4);
    o.n(1 | 1 << 3 | 2 << 6 | 3 << 9, 8);
    o.end();
    o.end();
    o.end();
    let b = read_blocks(&o.b, &Limits::default()).unwrap();
    check(&b, "litematic");
    assert_eq!(b.indices.len(), faces);

    // The game's own.
    let mut o = Out::new(false);
    o.ints("size", &[2, 2, 1]);
    o.list("palette", 10, HOUSE.len());
    kinds(&mut o);
    o.list("blocks", 10, 4);
    for (p, k) in [
        ([0, 0, 0], 1),
        ([1, 0, 0], 1),
        ([0, 1, 0], 2),
        ([1, 1, 0], 3),
    ] {
        o.ints("pos", &p);
        o.int("state", k);
        o.end();
    }
    o.end();
    let c = read_blocks(&o.b, &Limits::default()).unwrap();
    check(&c, "nbt");
    assert_eq!(c.indices.len(), faces);

    // Bedrock: x is slowest.
    let mut o = Out::new(true);
    o.ints("size", &[2, 2, 1]);
    o.name(10, "structure");
    o.list("block_indices", 9, 2);
    for v in [[1, 2, 1, 3], [-1, -1, -1, -1]] {
        o.b.push(3);
        o.n(4, 4);
        for v in v {
            o.n(v, 4);
        }
    }
    o.name(10, "palette");
    o.name(10, "default");
    o.list("block_palette", 10, 4);
    for k in ["air", "stone", "oak_stairs", "glass"] {
        o.word("name", &format!("minecraft:{k}"));
        o.name(10, "states");
        if k == "oak_stairs" {
            o.int("weirdo_direction", 0);
            o.name(1, "upside_down_bit");
            o.n(0, 1);
        }
        o.end();
        o.end();
    }
    for _ in 0..4 {
        o.end();
    }
    let d = read_blocks(&o.b, &Limits::default()).unwrap();
    check(&d, "mcstructure");
    assert_eq!(d.indices.len(), faces);

    // Numbers for blocks.
    let mut o = Out::new(false);
    for (k, v) in [("Width", 2), ("Height", 2), ("Length", 1)] {
        o.short(k, v);
    }
    o.bytes("Blocks", &[1, 1, 53, 20]);
    o.bytes("Data", &[0, 0, 0, 0]);
    o.end();
    let e = read_blocks(&o.b, &Limits::default()).unwrap();
    check(&e, "schematic");
    assert_eq!(e.indices.len(), faces);
    for n in 0..o.b.len() {
        let _ = read_blocks(&o.b[..n], &Limits::default());
    }
}

/// Every number of the oldest editions has a name whose colour is known.
#[test]
fn old_numbers_are_known() {
    for id in 0..=255u16 {
        for data in 0..16 {
            let (name, _) = blocks::numbered(id, data);
            assert!(!name.contains(['*', '%', '#', '@', '&']), "{id}: {name}");
            let nothing = [
                "air",
                "moving_piston",
                "end_gateway",
                "structure_void",
                "barrier",
            ];
            assert!(
                nothing.contains(&name.as_str()) || tints::look(&name).1,
                "{id}:{data} {name}"
            );
        }
    }
    let (n, _) = blocks::numbered(255, 0);
    assert_eq!(n, "structure_block");
    assert_eq!(blocks::numbered(251, 14).0, "red_concrete");
    assert_eq!(blocks::numbered(234, 0).0, "black_shulker_box");
    assert_eq!(blocks::numbered(162, 1).0, "dark_oak_log");
}

/// Two boxes, one packed the way Qubicle packs: the depth of a left-handed file runs the
/// other way.
#[test]
fn qubicle() {
    let head = |packed: u32, right: u32, n: u32| {
        let mut d = vec![1, 1, 0, 0];
        for v in [0, right, packed, 0, n] {
            d.extend(u32::to_le_bytes(v));
        }
        d
    };
    let matrix = |size: [u32; 3], at: [i32; 3]| {
        let mut d = b"\x04body".to_vec();
        size.iter().for_each(|v| d.extend(v.to_le_bytes()));
        at.iter().for_each(|v| d.extend(v.to_le_bytes()));
        d
    };
    let (red, no) = ([200u8, 10, 20, 255], [0u8; 4]);
    let mut d = head(0, 1, 1);
    d.extend(matrix([2, 1, 2], [5, 0, 0]));
    for c in [red, no, no, no] {
        d.extend(c);
    }
    let m = read_vox(&d, &Limits::default()).unwrap();
    assert_eq!((m.indices.len() / 3, m.up), (12, Up::Y));
    assert_eq!(
        (m.bounds.min, m.bounds.max),
        ([5.0, 0.0, 0.0], [6.0, 1.0, 1.0])
    );
    assert_eq!(m.colors.as_ref().unwrap()[0], [200, 10, 20, 255]);

    let mut d = head(1, 0, 1);
    d.extend(matrix([3, 1, 2], [0, 0, 1]));
    // The first layer: three of one colour at once; the second: one, then its end.
    for w in [2u32.to_le_bytes(), 3u32.to_le_bytes(), red] {
        d.extend(w);
    }
    d.extend(6u32.to_le_bytes());
    d.extend(red);
    d.extend(6u32.to_le_bytes());
    let m = read_vox(&d, &Limits::default()).unwrap();
    assert_eq!((m.bounds.min[2], m.bounds.max[2]), (-3.0, -1.0));
    // Four cubes, three pairs of them touching.
    assert_eq!(m.indices.len() / 3, 36);
    for n in 0..d.len() {
        assert!(read_vox(&d[..n], &Limits::default()).is_err());
    }
}

#[test]
fn binvox() {
    let mut d = b"#binvox 1\ndim 2 2 2\ntranslate 1 0 0\nscale 4\ndata\n".to_vec();
    // x 0: y 0 and 1 of z 0; nothing else.
    d.extend([1, 2, 0, 6]);
    assert!(is_vox(&d));
    let m = read_vox(&d, &Limits::default()).unwrap();
    assert_eq!(m.indices.len() / 3, 20);
    assert_eq!(
        (m.bounds.min, m.bounds.max),
        ([1.0, 0.0, 0.0], [3.0, 4.0, 2.0])
    );
    assert!(
        read_vox(
            b"#binvox 1\ndim 99999 99999 99999\ndata\n",
            &Limits::default()
        )
        .is_err()
    );
}

#[test]
fn goxel() {
    let png = |f: &dyn Fn(usize) -> [u8; 4]| {
        let all: Vec<u8> = (0..4096).flat_map(f).collect();
        specular_png::encode(64, 64, specular_png::ColorType::Rgba, &all).unwrap()
    };
    let chunk = |kind: &[u8; 4], d: &[u8]| {
        let long = (d.len() as u32).to_le_bytes();
        [kind, long.as_slice(), d, &[0; 4]].concat()
    };
    let layer = |blocks: &[[i32; 4]], shown: u8| {
        let mut d = (blocks.len() as u32).to_le_bytes().to_vec();
        for b in blocks {
            d.extend(b.iter().flat_map(|v| v.to_le_bytes()));
            d.extend([0; 4]);
        }
        d.extend([4, 0, 0, 0]);
        d.extend(b"name");
        d.extend([1, 0, 0, 0, b'a']);
        d.extend([7, 0, 0, 0]);
        d.extend(b"visible");
        d.extend([1, 0, 0, 0, shown]);
        d.extend([0; 4]);
        chunk(b"LAYR", &d)
    };
    // One red cube at (1, 2, 3); a whole green block; one blue cube at the same place.
    let one = 1 + 2 * 16 + 3 * 256;
    let red = png(&|i| if i == one { [255, 0, 0, 255] } else { [0; 4] });
    let green = png(&|_| [0, 255, 0, 255]);
    let blue = png(&|i| if i == one { [0, 0, 255, 255] } else { [0; 4] });
    let file = |layers: &[Vec<u8>]| {
        let mut d = b"GOX \x02\0\0\0".to_vec();
        for p in [&red, &green, &blue] {
            d.extend(chunk(b"BL16", p));
        }
        d.extend(layers.concat());
        d
    };
    let d = file(&[
        layer(&[[0, 0, 0, 0], [0, 32, 0, 0]], 1),
        layer(&[[1, 0, 0, 0]], 0),
        layer(&[[2, 0, 0, 0]], 1),
    ]);
    assert!(is_vox(&d));
    let m = read_vox(&d, &Limits::default()).unwrap();
    assert_eq!(m.indices.len() / 3, 24);
    assert_eq!(
        (m.bounds.min, m.bounds.max),
        ([1.0, 2.0, 3.0], [34.0, 3.0, 4.0])
    );
    let colors = m.colors.as_ref().unwrap();
    assert!(colors.iter().any(|c| c[..3] == [0, 0, 255]));
    assert!(colors.iter().any(|c| c[..3] == [255, 0, 0]));
    // Far apart: the blocks stay on their own.
    let far = file(&[layer(&[[1, 0, 0, 0], [1, 1 << 20, 1 << 20, 1 << 20]], 1)]);
    let m = read_vox(&far, &Limits::default()).unwrap();
    assert!(m.indices.len() / 3 > 12);
    assert!(read_vox(b"GOX \x02\0\0\0", &Limits::default()).is_err());
    for n in (0..d.len()).step_by(37) {
        drop(read_vox(&d[..n], &Limits::default()));
    }
}
