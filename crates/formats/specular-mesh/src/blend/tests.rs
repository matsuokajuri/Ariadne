//! Files made here: a table of names from a short description, and blocks filled by name.

use std::collections::HashMap;

use super::read;
use crate::{ImageData, Limits, Mesh, NoResolver};

/// `name: type field, type field; …`
struct Maker {
    names: Vec<String>,
    types: Vec<(String, usize)>,
    structs: Vec<(usize, Vec<(usize, usize)>)>,
    out: Vec<u8>,
    new: bool,
    next: u64,
}

enum V<'a> {
    I(i64),
    F(&'a [f32]),
    P(u64),
    S(&'a str),
    /// Values of the only element of a list, or the first and last of several.
    L(u64, u64),
}

use V::{F, I, L, P, S};

const BARE: [(&str, usize); 8] = [
    ("char", 1),
    ("uchar", 1),
    ("short", 2),
    ("ushort", 2),
    ("int", 4),
    ("uint", 4),
    ("float", 4),
    ("void", 0),
];

impl Maker {
    fn new(version: &str, schema: &str) -> Maker {
        let new = version.len() == 4;
        let head = match new {
            true => format!("BLENDER17-01v{version}"),
            false => format!("BLENDER-v{version}"),
        };
        let mut m = Maker {
            names: Vec::new(),
            types: BARE.map(|(n, s)| (n.to_owned(), s)).to_vec(),
            structs: Vec::new(),
            out: head.into_bytes(),
            new,
            next: 0x1000,
        };
        let common = "Link: Link *next, Link *prev; LinkData: LinkData *next, void *data; \
                      ListBase: void *first, void *last; ID: void *next, char name[66], char pad[6];";
        for s in common.split(';').chain(schema.split(';')) {
            let Some((name, fields)) = s.trim().split_once(':') else {
                continue;
            };
            let mut own = Vec::new();
            let mut size = 0;
            for f in fields.split(',') {
                let (kind, name) = f.trim().rsplit_once(' ').unwrap();
                let kind = m.kind(kind.trim());
                let count: usize = name
                    .split('[')
                    .skip(1)
                    .map(|n| n.trim_end_matches(']').parse::<usize>().unwrap())
                    .product();
                let each = if name.starts_with('*') {
                    8
                } else {
                    m.types[kind].1
                };
                size += each * count;
                own.push((kind, m.name(name)));
            }
            let kind = m.kind(name.trim());
            m.types[kind].1 = size;
            m.structs.push((kind, own));
        }
        m
    }

    fn kind(&mut self, n: &str) -> usize {
        let at = self.types.iter().position(|t| t.0 == n);
        at.unwrap_or_else(|| {
            self.types.push((n.to_owned(), 0));
            self.types.len() - 1
        })
    }

    fn name(&mut self, n: &str) -> usize {
        let at = self.names.iter().position(|t| t == n);
        at.unwrap_or_else(|| {
            self.names.push(n.to_owned());
            self.names.len() - 1
        })
    }

    fn address(&mut self) -> u64 {
        self.next += 0x10;
        self.next
    }

    fn block(&mut self, code: &[u8; 4], old: u64, kind: usize, count: usize, body: &[u8]) {
        self.out.extend(code);
        let (len, kind, count) = (body.len() as u64, kind as u32, count as u64);
        if self.new {
            self.out.extend(kind.to_le_bytes());
            self.out.extend(old.to_le_bytes());
            self.out.extend(len.to_le_bytes());
            self.out.extend(count.to_le_bytes());
        } else {
            self.out.extend((len as u32).to_le_bytes());
            self.out.extend(old.to_le_bytes());
            self.out.extend(kind.to_le_bytes());
            self.out.extend((count as u32).to_le_bytes());
        }
        self.out.extend(body);
    }

    fn field(&self, name: &str, path: &str) -> (usize, usize, bool) {
        let kind = self.types.iter().position(|t| t.0 == name).unwrap();
        let own = self.structs.iter().find(|s| s.0 == kind).unwrap();
        let (first, rest) = path.split_once('.').unwrap_or((path, ""));
        let mut at = 0;
        for (kind, n) in &own.1 {
            let full = &self.names[*n];
            let bare = full.trim_start_matches('*').split('[').next().unwrap();
            let pointer = full.starts_with('*');
            let size = if pointer { 8 } else { self.types[*kind].1 };
            if bare == first {
                if rest.is_empty() {
                    return (at, *kind, pointer);
                }
                let (more, kind, pointer) = self.field(&self.types[*kind].0, rest);
                return (at + more, kind, pointer);
            }
            let count = full.split('[').skip(1);
            let count = count.map(|n| n.trim_end_matches(']').parse::<usize>().unwrap());
            at += size * count.product::<usize>();
        }
        panic!("{name}.{path}");
    }

    /// The bytes of a structure.
    fn body(&self, name: &str, values: &[(&str, V<'_>)]) -> Vec<u8> {
        let kind = self.types.iter().find(|t| t.0 == name).unwrap();
        let mut b = vec![0; kind.1];
        for (path, v) in values {
            let (at, kind, _) = self.field(name, path);
            let own = match v {
                I(v) => v.to_le_bytes()[..self.types[kind].1].to_vec(),
                F(v) => v.iter().flat_map(|v| v.to_le_bytes()).collect(),
                P(v) => v.to_le_bytes().to_vec(),
                S(v) => v.as_bytes().to_vec(),
                L(a, b) => [a.to_le_bytes(), b.to_le_bytes()].concat(),
            };
            b[at..at + own.len()].copy_from_slice(&own);
        }
        b
    }

    fn put(&mut self, code: &[u8; 4], old: u64, name: &str, values: &[(&str, V<'_>)]) {
        let body = self.body(name, values);
        self.many(code, old, name, &[body]);
    }

    fn many(&mut self, code: &[u8; 4], old: u64, name: &str, all: &[Vec<u8>]) {
        let kind = self.types.iter().position(|t| t.0 == name).unwrap();
        let at = self.structs.iter().position(|s| s.0 == kind).unwrap();
        self.block(code, old, at, all.len(), &all.concat());
    }

    /// A structure among the memory of the last datablock.
    fn data(&mut self, name: &str, values: &[(&str, V<'_>)]) -> u64 {
        let old = self.address();
        self.put(b"DATA", old, name, values);
        old
    }

    fn finish(mut self) -> Vec<u8> {
        let mut d = b"SDNANAME".to_vec();
        let words = |d: &mut Vec<u8>, all: Vec<&str>| {
            d.extend((all.len() as u32).to_le_bytes());
            for w in all {
                d.extend(w.as_bytes());
                d.push(0);
            }
            d.resize(d.len().next_multiple_of(4), 0);
        };
        words(&mut d, self.names.iter().map(String::as_str).collect());
        d.extend(b"TYPE");
        words(&mut d, self.types.iter().map(|t| t.0.as_str()).collect());
        d.extend(b"TLEN");
        for t in &self.types {
            d.extend((t.1 as u16).to_le_bytes());
        }
        d.resize(d.len().next_multiple_of(4), 0);
        d.extend(b"STRC");
        d.extend((self.structs.len() as u32).to_le_bytes());
        for (kind, fields) in &self.structs {
            d.extend((*kind as u16).to_le_bytes());
            d.extend((fields.len() as u16).to_le_bytes());
            for (k, n) in fields {
                d.extend((*k as u16).to_le_bytes());
                d.extend((*n as u16).to_le_bytes());
            }
        }
        self.block(b"DNA1", 1, 0, 1, &d);
        self.block(b"ENDB", 0, 0, 0, &[]);
        self.out
    }
}

const OBJECT: &str = "Object: ID id, short type, short partype, short rotmode, short transflag, \
    int totcol, void *data, Object *parent, Material **mat, char *matbits, float loc[3], \
    float size[3], float rot[3], float quat[4], float parentinv[4][4], float obmat[4][4], \
    short restrictflag, char dt, char pad, int lay, ListBase modifiers, ListBase constraints, \
    ListBase defbase, bPose *pose, Collection *dup_group, char parsubstr[64]; \
    ModifierData: ModifierData *next, ModifierData *prev, int type, int mode, char name[64]; \
    MirrorModifierData: ModifierData modifier, short axis, short flag, float tolerance, \
    Object *mirror_ob; \
    ArrayModifierData: ModifierData modifier, float offset[3], float scale[3], int fit_type, \
    int offset_type, int count, int pad; \
    SolidifyModifierData: ModifierData modifier, float offset, float offset_fac, int flag, \
    short mat_ofs, short mat_ofs_rim; \
    SubsurfModifierData: ModifierData modifier, short subdivType, short levels, \
    short renderLevels, short flags; \
    BevelModifierData: ModifierData modifier, float value, int pad; \
    ArmatureModifierData: ModifierData modifier, Object *object;";

const EYE: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn show(d: &[u8]) -> Mesh {
    read(d, &NoResolver, &Limits::default()).unwrap()
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4)
}

/// A square of side 1 at the origin, as files had it from 2.63 to 3.4.
const LEGACY: &str = "MVert: float co[3], short no[3], char flag, char bweight; \
    MEdge: uint v1, uint v2, uchar crease, uchar bweight, short flag; \
    MPoly: int loopstart, int totloop, short mat_nr, char flag, char pad; \
    MLoop: uint v, uint e; MLoopUV: float uv[2], int flag; \
    CustomDataLayer: int type, int offset, int flag, int active, int active_rnd, int uid, \
    char name[64], void *data; \
    CustomData: CustomDataLayer *layers, int totlayer, int pad; \
    Mesh: ID id, Material **mat, Key *key, MVert *mvert, MEdge *medge, MPoly *mpoly, \
    MLoop *mloop, MDeformVert *dvert, CustomData vdata, CustomData edata, CustomData pdata, \
    CustomData ldata, int totvert, int totedge, int totpoly, int totloop, short flag, \
    short totcol, float smoothresh; \
    MDeformWeight: uint def_nr, float weight; MDeformVert: MDeformWeight *dw, int totweight, \
    int flag; bDeformGroup: void *next, void *prev, char name[64]; \
    Key: ID id, ListBase block, char type, char pad[7]; \
    KeyBlock: KeyBlock *next, KeyBlock *prev, float curval, short relative, short flag, \
    int totelem, int pad, void *data;";

const SCENE: &str = "FileGlobal: Scene *curscene; Base: Base *next, Base *prev, Object *object, \
    int lay, int flag; Scene: ID id, ListBase base, int lay, int pad;";

struct Square {
    at: u64,
    key: u64,
    weights: Vec<(u32, f32)>,
}

fn square(m: &mut Maker, s: &Square) {
    // The blocks of a mesh follow it; their addresses are known before.
    let [verts, edges, polys, loops, layers, uvs, dvert, dw] =
        std::array::from_fn(|i| s.at + 1 + i as u64);
    let weighted = !s.weights.is_empty();
    m.put(
        b"ME\0\0",
        s.at,
        "Mesh",
        &[
            ("id.name", S("MESquare")),
            ("mvert", P(verts)),
            ("medge", P(edges)),
            ("mpoly", P(polys)),
            ("mloop", P(loops)),
            ("dvert", P(if weighted { dvert } else { 0 })),
            ("ldata.layers", P(layers)),
            ("ldata.totlayer", I(1)),
            ("key", P(s.key)),
            ("totvert", I(4)),
            ("totedge", I(4)),
            ("totpoly", I(1)),
            ("totloop", I(4)),
        ],
    );
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let own = corners.map(|[x, y]| m.body("MVert", &[("co", F(&[x, y, 0.0]))]));
    m.many(b"DATA", verts, "MVert", &own);
    let own = [0, 1, 2, 3].map(|i| {
        m.body(
            "MEdge",
            &[("v1", I(i)), ("v2", I((i + 1) % 4)), ("crease", I(255))],
        )
    });
    m.many(b"DATA", edges, "MEdge", &own);
    let own = m.body("MPoly", &[("totloop", I(4)), ("flag", I(1))]);
    m.many(b"DATA", polys, "MPoly", &[own]);
    let own = [0, 1, 2, 3].map(|i| m.body("MLoop", &[("v", I(i))]));
    m.many(b"DATA", loops, "MLoop", &own);
    let own = m.body("CustomDataLayer", &[("type", I(16)), ("data", P(uvs))]);
    m.many(b"DATA", layers, "CustomDataLayer", &[own]);
    let own = corners.map(|c| m.body("MLoopUV", &[("uv", F(&c))]));
    m.many(b"DATA", uvs, "MLoopUV", &own);
    if weighted {
        let own: Vec<Vec<u8>> = (0..4u64)
            .map(|i| m.body("MDeformVert", &[("dw", P(dw + i)), ("totweight", I(1))]))
            .collect();
        m.many(b"DATA", dvert, "MDeformVert", &own);
        for (i, (g, w)) in s.weights.iter().enumerate() {
            let own = [("def_nr", I(i64::from(*g))), ("weight", F(&[*w]))];
            m.put(b"DATA", dw + i as u64, "MDeformWeight", &own);
        }
    }
}

/// Everything in the only scene, all on the first layer.
fn scene(m: &mut Maker, objects: &[u64]) {
    let bases: Vec<u64> = objects.iter().map(|_| m.address()).collect();
    let (first, last) = (bases[0], bases[bases.len() - 1]);
    let own = [
        ("id.name", S("SCScene")),
        ("base", L(first, last)),
        ("lay", I(1)),
    ];
    m.put(b"SC\0\0", 0x20, "Scene", &own);
    for (i, o) in objects.iter().enumerate() {
        let next = bases.get(i + 1).copied().unwrap_or(0);
        m.put(
            b"DATA",
            bases[i],
            "Base",
            &[("next", P(next)), ("object", P(*o)), ("lay", I(1))],
        );
    }
    m.put(b"GLOB", 0x30, "FileGlobal", &[("curscene", P(0x20))]);
}

const PLAIN: Square = Square {
    at: 0x100,
    key: 0,
    weights: Vec::new(),
};

#[test]
fn structures_of_old_and_their_places() {
    let mut m = Maker::new("279", &[OBJECT, LEGACY, SCENE].join(";"));
    square(&mut m, &PLAIN);
    // The parent: turned a quarter about z, twice as large, up by one.
    let parent: [(&str, V<'_>); 7] = [
        ("id.name", S("OBParent")),
        ("rotmode", I(1)),
        ("loc", F(&[0.0, 0.0, 1.0])),
        ("rot", F(&[0.0, 0.0, std::f32::consts::FRAC_PI_2])),
        ("size", F(&[2.0, 2.0, 2.0])),
        ("parentinv", F(&EYE)),
        ("dt", I(5)),
    ];
    m.put(b"OB\0\0", 0x200, "Object", &parent);
    let child = |hidden: i64, name: &'static str| -> [(&str, V<'_>); 9] {
        [
            ("id.name", S(name)),
            ("type", I(1)),
            ("data", P(0x100)),
            ("parent", P(0x200)),
            ("rotmode", I(1)),
            ("size", F(&[1.0, 1.0, 1.0])),
            ("parentinv", F(&EYE)),
            ("dt", I(5)),
            ("restrictflag", I(hidden)),
        ]
    };
    m.put(b"OB\0\0", 0x210, "Object", &child(0, "OBSquare"));
    m.put(b"OB\0\0", 0x220, "Object", &child(1, "OBHidden"));
    scene(&mut m, &[0x200, 0x210, 0x220]);
    let d = m.finish();
    let s = show(&d);
    assert_eq!(s.indices.len(), 6);
    assert!(near(s.bounds.min, [-2.0, 0.0, 1.0]), "{:?}", s.bounds);
    assert!(near(s.bounds.max, [0.0, 2.0, 1.0]));
    // The corner that was at (1, 0) with its texture coordinates, v down.
    let i = s.positions.iter().position(|p| near(*p, [0.0, 2.0, 1.0]));
    assert_eq!(s.uvs.as_ref().unwrap()[i.unwrap()], [1.0, 1.0]);
    assert!(s.notes.iter().any(|n| n == "1 objects"), "{:?}", s.notes);
    assert_eq!(s.generator.as_deref(), Some("Blender 2.79"));
    // Whatever is cut off or wrong does no harm.
    for n in (0..d.len()).step_by(61) {
        drop(read(&d[..n], &NoResolver, &Limits::default()));
        let mut d = d.clone();
        d[n] ^= 0xA5;
        drop(read(&d, &NoResolver, &Limits::default()));
    }
}

/// One object with modifiers, made by `more` after the object.
fn changed(more: impl Fn(&mut Maker, u64) -> (u64, u64)) -> Mesh {
    let mut m = Maker::new("300", &[OBJECT, LEGACY, SCENE].join(";"));
    square(&mut m, &PLAIN);
    let place = m.next + 0x1000;
    let own = |ends: (u64, u64)| -> [(&str, V<'_>); 7] {
        [
            ("id.name", S("OBSquare")),
            ("type", I(1)),
            ("data", P(0x100)),
            ("size", F(&[1.0, 1.0, 1.0])),
            ("rotmode", I(1)),
            ("dt", I(5)),
            ("modifiers", L(ends.0, ends.1)),
        ]
    };
    // Written twice: once to learn the addresses.
    let (out, next) = (m.out.clone(), m.next);
    m.next = place;
    let ends = more(&mut m, 0x200);
    (m.out, m.next) = (out, next);
    m.put(b"OB\0\0", 0x200, "Object", &own(ends));
    m.next = place;
    more(&mut m, 0x200);
    scene(&mut m, &[0x200]);
    show(&m.finish())
}

#[test]
fn modifiers_shape_the_mesh() {
    let s = changed(|m, _| {
        let own = [
            ("modifier.type", I(5)),
            ("modifier.mode", I(3)),
            ("flag", I(8 | 2)),
        ];
        let own: Vec<(&str, V<'_>)> = own.into_iter().chain([("tolerance", F(&[0.01]))]).collect();
        let a = m.data("MirrorModifierData", &own);
        (a, a)
    });
    // Six points: two are on the mirror. Both faces look up.
    assert_eq!(s.indices.len(), 12);
    assert!(near(s.bounds.min, [-1.0, 0.0, 0.0]) && near(s.bounds.max, [1.0, 1.0, 0.0]));
    assert!(s.normals.iter().all(|n| near(*n, [0.0, 0.0, 1.0])));
    let i = s.positions.iter().position(|p| near(*p, [-1.0, 0.0, 0.0]));
    assert_eq!(s.uvs.as_ref().unwrap()[i.unwrap()], [0.0, 1.0]);

    let s = changed(|m, _| {
        let own = [
            ("modifier.type", I(12)),
            ("modifier.mode", I(1)),
            ("offset_type", I(2)),
            ("scale", F(&[1.5, 0.0, 0.0])),
            ("count", I(3)),
        ];
        let a = m.data("ArrayModifierData", &own);
        (a, a)
    });
    assert_eq!(s.indices.len(), 18);
    assert!(near(s.bounds.max, [4.0, 1.0, 0.0]));

    // A wall half as thick below, with its rim; and one that is not known.
    let s = changed(|m, _| {
        let second = m.next + 0x20;
        let own = [
            ("modifier.type", I(33)),
            ("modifier.mode", I(3)),
            ("modifier.next", P(second)),
            ("offset", F(&[0.5])),
            ("offset_fac", F(&[-1.0])),
            ("flag", I(1)),
        ];
        let a = m.data("SolidifyModifierData", &own);
        let own = [("modifier.type", I(24)), ("modifier.mode", I(3))];
        let b = m.data("BevelModifierData", &own);
        assert_eq!(b, second);
        (a, b)
    });
    assert_eq!(s.indices.len(), 6 * 6);
    assert!(near(s.bounds.min, [0.0, 0.0, -0.5]) && near(s.bounds.max, [1.0, 1.0, 0.0]));
    // Closed, all sides out: the volume is positive and right.
    let volume: f32 = s
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| s.positions[i as usize]);
            let n = crate::builder::cross(b, c);
            (0..3).map(|k| a[k] * n[k]).sum::<f32>() / 6.0
        })
        .sum();
    assert!((volume - 0.5).abs() < 1e-4, "{volume}");
    assert!(s.notes.iter().any(|n| n == "1 modifiers not applied"));

    // Smooth, its border held by the creases.
    let s = changed(|m, _| {
        let own = [
            ("modifier.type", I(1)),
            ("modifier.mode", I(3)),
            ("levels", I(2)),
        ];
        let a = m.data("SubsurfModifierData", &own);
        (a, a)
    });
    assert!(s.indices.len() > 100);
    assert!(near(s.bounds.min, [0.0; 3]) || s.bounds.min[0] > 0.0);
}

#[test]
fn bones_and_shapes_move_points() {
    let bones = "bArmature: ID id, ListBase bonebase, int flag, int pad; \
        Bone: Bone *next, Bone *prev, char name[64], float arm_mat[4][4], ListBase childbase; \
        bPose: ListBase chanbase; bPoseChannel: void *next, void *prev, char name[64], \
        float pose_mat[4][4]";
    let mut m = Maker::new("293", &[OBJECT, LEGACY, SCENE, bones].join(";"));
    square(
        &mut m,
        &Square {
            at: 0x100,
            key: 0x180,
            weights: vec![(0, 1.0), (0, 1.0), (1, 1.0), (1, 0.5)],
        },
    );
    // A shape turned up halfway: all points up by one where it is whole.
    m.put(
        b"KE\0\0",
        0x180,
        "Key",
        &[("block", L(0x181, 0x182)), ("type", I(1))],
    );
    let base = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0];
    let up = std::array::from_fn::<f32, 12, _>(|i| base[i] + if i % 3 == 2 { 1.0 } else { 0.0 });
    m.put(
        b"DATA",
        0x181,
        "KeyBlock",
        &[("next", P(0x182)), ("data", P(0x183)), ("totelem", I(4))],
    );
    let own = [("data", P(0x184)), ("curval", F(&[0.5])), ("totelem", I(4))];
    m.put(b"DATA", 0x182, "KeyBlock", &own);
    let bytes = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|v| v.to_le_bytes()).collect() };
    m.block(b"DATA", 0x183, 0, 1, &bytes(&base));
    m.block(b"DATA", 0x184, 0, 1, &bytes(&up));
    // Two bones: the second is raised by two.
    let own = [("id.name", S("ARBones")), ("bonebase", L(0x301, 0x301))];
    m.put(b"AR\0\0", 0x300, "bArmature", &own);
    let own = [
        ("name", S("root")),
        ("arm_mat", F(&EYE)),
        ("childbase", L(0x302, 0x302)),
    ];
    m.put(b"DATA", 0x301, "Bone", &own);
    let own = [("name", S("tip")), ("arm_mat", F(&EYE))];
    m.put(b"DATA", 0x302, "Bone", &own);
    let own = [
        ("id.name", S("OBBones")),
        ("type", I(25)),
        ("data", P(0x300)),
        ("size", F(&[1.0; 3])),
        ("pose", P(0x401)),
    ];
    m.put(b"OB\0\0", 0x400, "Object", &own);
    m.put(b"DATA", 0x401, "bPose", &[("chanbase", L(0x402, 0x403))]);
    let own = [
        ("next", P(0x403)),
        ("name", S("root")),
        ("pose_mat", F(&EYE)),
    ];
    m.put(b"DATA", 0x402, "bPoseChannel", &own);
    let mut raised = EYE;
    raised[14] = 2.0;
    let own = [("name", S("tip")), ("pose_mat", F(&raised))];
    m.put(b"DATA", 0x403, "bPoseChannel", &own);
    let own = [
        ("id.name", S("OBSkin")),
        ("type", I(1)),
        ("data", P(0x100)),
        ("size", F(&[1.0; 3])),
        ("defbase", L(0x501, 0x502)),
        ("modifiers", L(0x503, 0x503)),
    ];
    m.put(b"OB\0\0", 0x500, "Object", &own);
    let own = [("next", P(0x502)), ("name", S("root"))];
    m.put(b"DATA", 0x501, "bDeformGroup", &own);
    m.put(b"DATA", 0x502, "bDeformGroup", &[("name", S("tip"))]);
    let own = [
        ("modifier.type", I(8)),
        ("modifier.mode", I(3)),
        ("object", P(0x400)),
    ];
    m.put(b"DATA", 0x503, "ArmatureModifierData", &own);
    scene(&mut m, &[0x400, 0x500]);
    let s = show(&m.finish());
    let mut z: Vec<f32> = s.positions.iter().map(|p| p[2]).collect();
    z.sort_by(f32::total_cmp);
    z.dedup();
    assert_eq!(z, [0.5, 2.5]);
}

const NODES: &str = "Material: ID id, float r, float g, float b, float a, char use_nodes, \
    char blend_method, short pad, float alpha_threshold, bNodeTree *nodetree; \
    bNodeTree: ID id, ListBase nodes, ListBase links; \
    bNode: bNode *next, bNode *prev, ListBase inputs, ListBase outputs, char idname[64], \
    int flag, short custom1, short pad, void *id, void *storage; \
    bNodeSocket: bNodeSocket *next, bNodeSocket *prev, char identifier[64], char name[64], \
    void *default_value; bNodeSocketValueRGBA: float value[4]; \
    bNodeSocketValueVector: int subtype, float value[3]; \
    bNodeLink: void *next, void *prev, void *fromnode, void *tonode, void *fromsock, \
    void *tosock; \
    Image: ID id, char name[1024], PackedFile *packedfile; \
    PackedFile: int size, int seek, void *data";

/// A node and its sockets: inputs with values, outputs.
fn node(m: &mut Maker, at: u64, next: u64, kind: &str, id: u64, ins: &[(&str, &[f32])], out: &str) {
    let socket = |i: usize| at + 1 + i as u64;
    let n = ins.len();
    let own = [
        ("next", P(next)),
        ("idname", S(kind)),
        ("id", P(id)),
        ("flag", I(64)),
        ("inputs", L(if n > 0 { socket(0) } else { 0 }, 0)),
        ("outputs", L(socket(n), socket(n))),
    ];
    m.put(b"DATA", at, "bNode", &own);
    for (i, (name, v)) in ins.iter().enumerate() {
        let next = if i + 1 < n { socket(i + 1) } else { 0 };
        let value = at + 0x20 + i as u64;
        let own = [
            ("next", P(next)),
            ("identifier", S(name)),
            ("name", S(name)),
            ("default_value", P(value)),
        ];
        m.put(b"DATA", socket(i), "bNodeSocket", &own);
        let kind = match v.len() {
            3 => "bNodeSocketValueVector",
            _ => "bNodeSocketValueRGBA",
        };
        m.put(b"DATA", value, kind, &[("value", F(v))]);
    }
    let own = [("identifier", S(out)), ("name", S(out))];
    m.put(b"DATA", socket(n), "bNodeSocket", &own);
}

/// The newest way: named columns of numbers, collections, nodes.
#[test]
fn columns_collections_and_nodes() {
    let mesh = "Attribute: void *name, short data_type, char domain, char storage_type, \
        char pad[4], void *data; AttributeArray: void *data, void *sharing_info, int size[2]; \
        AttributeSingle: void *data, void *sharing_info; \
        AttributeStorage: Attribute *dna_attributes, int dna_attributes_num, int pad; \
        Mesh: ID id, Material **mat, void *key, int totvert, int totedge, int totpoly, \
        int totloop, short totcol, short flag, int pad, int *poly_offset_indices, \
        AttributeStorage attribute_storage; \
        FileGlobal: void *curscene, void *cur_view_layer; \
        Scene: ID id, ListBase view_layers; \
        ViewLayer: void *next, void *prev, char name[64], ListBase object_bases, \
        ListBase layer_collections; \
        LayerCollection: void *next, void *prev, void *collection, short flag, short pad[3], \
        ListBase layer_collections; \
        Collection: ID id, ListBase gobject, ListBase children, float dupli_ofs[3], int flag; \
        CollectionObject: void *next, void *prev, void *ob; \
        CollectionChild: void *next, void *prev, void *collection; \
        Base: void *next, void *prev, void *object, short flag, short pad[3]";
    let mut m = Maker::new("0500", &[OBJECT, mesh, NODES].join(";"));
    let own = [
        ("id.name", S("METwo")),
        ("mat", P(0x101)),
        ("totcol", I(1)),
        ("totvert", I(5)),
        ("totpoly", I(2)),
        ("totloop", I(7)),
        ("poly_offset_indices", P(0x102)),
        ("attribute_storage.dna_attributes", P(0x103)),
        ("attribute_storage.dna_attributes_num", I(4)),
    ];
    m.put(b"ME\0\0", 0x100, "Mesh", &own);
    // Each datablock's memory in its own order: the pointers are known by now.
    let ints = |v: &[i32]| -> Vec<u8> { v.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let reals = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|v| v.to_le_bytes()).collect() };
    m.block(b"DATA", 0x101, 0, 1, &0x600u64.to_le_bytes());
    m.block(b"DATA", 0x102, 0, 1, &ints(&[0, 4, 7]));
    let points = [
        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 2.0, 0.5, 1.0,
    ];
    let uvs = [
        0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0,
    ];
    // Name, kind, part, bytes; the last is one value for all.
    let all: [(&str, i64, i64, Vec<u8>); 4] = [
        ("position", 7, 0, reals(&points)),
        (".corner_vert", 3, 3, ints(&[0, 1, 2, 3, 1, 4, 2])),
        ("UVMap", 6, 3, reals(&uvs)),
        ("sharp_face", 0, 2, vec![1]),
    ];
    let own: Vec<Vec<u8>> = (0..4u64)
        .map(|i| {
            let (_, kind, part, _) = &all[i as usize];
            m.body(
                "Attribute",
                &[
                    ("name", P(0x110 + i)),
                    ("data_type", I(*kind)),
                    ("domain", I(*part)),
                    ("storage_type", I(i64::from(i == 3))),
                    ("data", P(0x120 + i)),
                ],
            )
        })
        .collect();
    m.many(b"DATA", 0x103, "Attribute", &own);
    for (i, (name, _, _, data)) in all.iter().enumerate() {
        let i = i as u64;
        m.block(b"DATA", 0x110 + i, 0, 1, &[name.as_bytes(), b"\0"].concat());
        let kind = if i == 3 {
            "AttributeSingle"
        } else {
            "AttributeArray"
        };
        m.put(b"DATA", 0x120 + i, kind, &[("data", P(0x130 + i))]);
        m.block(b"DATA", 0x130 + i, 0, 1, data);
    }
    // A material: a picture, put twice across.
    let own = [
        ("id.name", S("MAPicture")),
        ("nodetree", P(0x601)),
        ("a", F(&[1.0])),
    ];
    m.put(b"MA\0\0", 0x600, "Material", &own);
    let own = [("nodes", L(0x610, 0x700)), ("links", L(0x602, 0x605))];
    m.put(b"DATA", 0x601, "bNodeTree", &own);
    let links = [
        // Surface; base colour; vector; the mapping's own vector.
        (0x640, 0x640 + 3, 0x610, 0x611),
        (0x680, 0x682, 0x640, 0x641),
        (0x6C0, 0x6C5, 0x680, 0x681),
        (0x700, 0x701, 0x6C0, 0x6C1),
    ];
    for (i, (from, out, to, into)) in links.into_iter().enumerate() {
        let next = if i < 3 { 0x603 + i as u64 } else { 0 };
        let own = [
            ("next", P(next)),
            ("fromnode", P(from)),
            ("fromsock", P(out)),
            ("tonode", P(to)),
            ("tosock", P(into)),
        ];
        m.put(b"DATA", 0x602 + i as u64, "bNodeLink", &own);
    }
    let nothing: &[f32] = &[0.0; 4];
    let end = "ShaderNodeOutputMaterial";
    node(&mut m, 0x610, 0x640, end, 0, &[("Surface", nothing)], "");
    let own: [(&str, &[f32]); 2] = [("Base Color", nothing), ("Alpha", &[0.5])];
    node(
        &mut m,
        0x640,
        0x680,
        "ShaderNodeBsdfPrincipled",
        0,
        &own,
        "BSDF",
    );
    let own = [("Vector", nothing)];
    node(
        &mut m,
        0x680,
        0x6C0,
        "ShaderNodeTexImage",
        0x800,
        &own,
        "Color",
    );
    let own: [(&str, &[f32]); 4] = [
        ("Vector", &[0.0; 3]),
        ("Location", &[0.0, 0.25, 0.0]),
        ("Rotation", &[0.0; 3]),
        ("Scale", &[2.0, 1.0, 1.0]),
    ];
    node(&mut m, 0x6C0, 0x700, "ShaderNodeMapping", 0, &own, "Vector");
    node(&mut m, 0x700, 0, "ShaderNodeTexCoord", 0, &[], "UV");
    let own = [("id.name", S("IMPicture")), ("packedfile", P(0x801))];
    m.put(b"IM\0\0", 0x800, "Image", &own);
    let own = [("size", I(3)), ("data", P(0x802))];
    m.put(b"DATA", 0x801, "PackedFile", &own);
    m.block(b"DATA", 0x802, 0, 1, b"PNG.");
    // The mesh in a collection that is only shown as a copy.
    let own = [
        ("id.name", S("OBTwo")),
        ("type", I(1)),
        ("data", P(0x100)),
        ("size", F(&[1.0; 3])),
    ];
    m.put(b"OB\0\0", 0x200, "Object", &own);
    let own = [
        ("id.name", S("OBCopy")),
        ("size", F(&[1.0; 3])),
        ("loc", F(&[10.0, 0.0, 0.0])),
        ("transflag", I(1 << 8)),
        ("dup_group", P(0x900)),
    ];
    m.put(b"OB\0\0", 0x210, "Object", &own);
    let own = [
        ("id.name", S("GRThings")),
        ("gobject", L(0x901, 0x901)),
        ("dupli_ofs", F(&[1.0, 0.0, 0.0])),
    ];
    m.put(b"GR\0\0", 0x900, "Collection", &own);
    m.put(b"DATA", 0x901, "CollectionObject", &[("ob", P(0x200))]);
    let own = [("id.name", S("SCScene")), ("view_layers", L(0xA01, 0xA01))];
    m.put(b"SC\0\0", 0xA00, "Scene", &own);
    m.put(
        b"DATA",
        0xA01,
        "ViewLayer",
        &[("layer_collections", L(0xA02, 0xA02))],
    );
    let own = [
        ("collection", P(0xA04)),
        ("layer_collections", L(0xA03, 0xA03)),
    ];
    m.put(b"DATA", 0xA02, "LayerCollection", &own);
    // Left out of this layer.
    let own = [("collection", P(0x900)), ("flag", I(1 << 4))];
    m.put(b"DATA", 0xA03, "LayerCollection", &own);
    m.put(
        b"DATA",
        0xA04,
        "Collection",
        &[("gobject", L(0xA05, 0xA05))],
    );
    m.put(b"DATA", 0xA05, "CollectionObject", &[("ob", P(0x210))]);
    m.put(b"GLOB", 0xB00, "FileGlobal", &[("curscene", P(0xA00))]);
    let s = show(&m.finish());
    assert_eq!(s.indices.len(), 9);
    assert!(near(s.bounds.min, [9.0, 0.0, 0.0]) && near(s.bounds.max, [11.0, 1.0, 1.0]));
    // Flat faces: the shared corner has two normals.
    let at = |p: [f32; 3]| -> Vec<[f32; 3]> {
        let all = s.positions.iter().zip(&s.normals);
        all.filter(|(q, _)| near(**q, p)).map(|(_, n)| *n).collect()
    };
    let shared = at([10.0, 0.0, 0.0]);
    assert!(
        shared.len() == 2 && !near(shared[0], shared[1]),
        "{shared:?}"
    );
    let look = &s.materials[0];
    assert_eq!((look.name.as_str(), look.base_color[3]), ("Picture", 0.5));
    let picture = &s.images[look.texture.unwrap() as usize];
    assert!(matches!(picture, ImageData::Bytes { bytes, .. } if bytes == b"PNG"));
    // u twice as far; v, from below, a quarter higher.
    let i = s.positions.iter().position(|p| near(*p, [10.0, 1.0, 0.0]));
    assert_eq!(s.uvs.as_ref().unwrap()[i.unwrap()], [2.0, -0.25]);
    assert_eq!(s.generator.as_deref(), Some("Blender 5.0"));
}

const CURVES: &str = "Curve: ID id, Material **mat, ListBase nurb, float ext1, float ext2, \
    float bevfac1, float bevfac2, short bevresol, short resolu, int flag, Object *bevobj, \
    Object *taperobj, short totcol, short pad[3]; \
    Nurb: Nurb *next, Nurb *prev, short type, short mat_nr, short flag, short pad, int pntsu, \
    int pntsv, short resolu, short resolv, short orderu, short orderv, short flagu, short flagv, \
    int pad2, BPoint *bp, BezTriple *bezt; \
    BezTriple: float vec[3][3], float alfa, float radius; \
    BPoint: float vec[4], float alfa, float radius";

fn curve(own: &[(&str, V<'_>)], nurb: &[(&str, V<'_>)], kind: &str, points: &[Vec<f32>]) -> Mesh {
    let which = own.iter().any(|v| v.0 == "surface");
    let mut m = Maker::new("283", &[OBJECT, CURVES, SCENE].join(";"));
    let object = [
        ("id.name", S("OBCurve")),
        ("type", I(if which { 3 } else { 2 })),
        ("data", P(0x100)),
        ("size", F(&[1.0; 3])),
    ];
    m.put(b"OB\0\0", 0x200, "Object", &object);
    let mut body = m.body(
        "Curve",
        &[("id.name", S("CUCurve")), ("nurb", L(0x101, 0x101))],
    );
    for v in own.iter().filter(|v| v.0 != "surface") {
        let more = m.body("Curve", std::slice::from_ref(v));
        body.iter_mut().zip(more).for_each(|(a, b)| *a |= b);
    }
    m.many(b"CU\0\0", 0x100, "Curve", &[body]);
    let field = if kind == "BPoint" { "bp" } else { "bezt" };
    let mut body = m.body("Nurb", &[(field, P(0x102)), ("flag", I(1))]);
    for v in nurb {
        let more = m.body("Nurb", std::slice::from_ref(v));
        body.iter_mut().zip(more).for_each(|(a, b)| *a |= b);
    }
    m.many(b"DATA", 0x101, "Nurb", &[body]);
    let all: Vec<Vec<u8>> = points
        .iter()
        .map(|p| m.body(kind, &[("vec", F(p)), ("radius", F(&[1.0]))]))
        .collect();
    m.many(b"DATA", 0x102, kind, &all);
    scene(&mut m, &[0x200]);
    show(&m.finish())
}

#[test]
fn curves_become_surfaces() {
    // A straight tube of radius 0.25 with closed ends.
    let line = [vec![0.0, 0.0, 0.0, 1.0], vec![0.0, 2.0, 0.0, 1.0]];
    let own = [
        ("ext2", F(&[0.25])),
        ("bevfac2", F(&[1.0])),
        ("bevresol", I(4)),
        ("flag", I(1 | 1 << 14)),
    ];
    let s = curve(&own, &[("pntsu", I(2))], "BPoint", &line);
    assert!(near(s.bounds.min, [-0.25, 0.0, -0.25]), "{:?}", s.bounds);
    assert!(near(s.bounds.max, [0.25, 2.0, 0.25]));
    // A filled square with a thickness, of vector handles.
    let corner = |x: f32, y: f32| vec![x, y, 0.0, x, y, 0.0, x, y, 0.0];
    let square = [
        corner(0.0, 0.0),
        corner(1.0, 0.0),
        corner(1.0, 1.0),
        corner(0.0, 1.0),
    ];
    let own = [("ext1", F(&[0.1])), ("flag", I(2 | 4)), ("resolu", I(4))];
    let s = curve(
        &own,
        &[("type", I(1)), ("flagu", I(1))],
        "BezTriple",
        &square,
    );
    assert!(near(s.bounds.min, [0.0, 0.0, -0.1]) && near(s.bounds.max, [1.0, 1.0, 0.1]));
    let volume: f32 = s
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| s.positions[i as usize]);
            let n = crate::builder::cross(b, c);
            (0..3).map(|k| a[k] * n[k]).sum::<f32>() / 6.0
        })
        .sum();
    assert!((volume - 0.2).abs() < 1e-3, "{volume}");
    // A flat NURBS sheet through its corners.
    let grid: Vec<Vec<f32>> = (0..16)
        .map(|i| vec![(i % 4) as f32, (i / 4) as f32, 0.0, 1.0])
        .collect();
    let nurb = [
        ("type", I(4)),
        ("pntsu", I(4)),
        ("pntsv", I(4)),
        ("orderu", I(4)),
        ("orderv", I(4)),
        ("resolu", I(3)),
        ("resolv", I(3)),
        ("flagu", I(2)),
        ("flagv", I(2)),
    ];
    let s = curve(&[("surface", I(0))], &nurb, "BPoint", &grid);
    assert!(near(s.bounds.min, [0.0; 3]) && near(s.bounds.max, [3.0, 3.0, 0.0]));
}

#[test]
fn nothing_in_it() {
    let none = HashMap::from([("no table", b"BLENDER-v279".to_vec())]);
    for (what, d) in none {
        assert!(read(&d, &NoResolver, &Limits::default()).is_err(), "{what}");
    }
    let m = Maker::new("279", &[OBJECT, LEGACY, SCENE].join(";"));
    assert!(read(&m.finish(), &NoResolver, &Limits::default()).is_err());
}
