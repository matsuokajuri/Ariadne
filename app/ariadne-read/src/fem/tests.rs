use super::*;

/// 一个单位立方体的八个角，按 VTK 的先后。
const CUBE: [[f64; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 0.0, 1.0],
    [1.0, 1.0, 1.0],
    [0.0, 1.0, 1.0],
];

fn model(name: &str, bytes: impl Into<Vec<u8>>) -> Model {
    let source = Source::from_vec(name, bytes.into());
    let ext = name.rsplit('.').next().unwrap();
    read(&source, ext)
        .unwrap_or_else(|| panic!("{name}"))
        .unwrap_or_else(|| panic!("{name}"))
}

/// 画出来的有几个三角、四边、线、点。
fn count(m: &Model) -> [usize; 4] {
    let (b, _) = surface::written(m).unwrap();
    let at = memchr::memmem::find(&b, b"CELL_TYPES ").unwrap();
    let line = b[at..].iter().position(|c| *c == b'\n').unwrap() + at;
    let n: usize = std::str::from_utf8(&b[at + 11..line])
        .unwrap()
        .parse()
        .unwrap();
    let types = &b[line + 1..line + 1 + 4 * n];
    [5, 9, 3, 1].map(|k| {
        types
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|t| t[3] == k)
            .count()
    })
}

/// 八个角写成一行一个。
fn corners(line: impl Fn(usize, [f64; 3]) -> String) -> String {
    CUBE.iter()
        .enumerate()
        .map(|(i, p)| line(i + 1, *p) + "\n")
        .collect()
}

#[test]
fn gmsh() {
    let nodes = corners(|i, p| format!("{i} {} {} {}", p[0], p[1], p[2]));
    let old = format!(
        "$MeshFormat\n2.2 0 8\n$EndMeshFormat\n$PhysicalNames\n2\n3 1 \"body\"\n2 7 \"lid of it\"\n$EndPhysicalNames\n$Nodes\n8\n{nodes}$EndNodes\n$Elements\n2\n1 5 2 1 1 1 2 3 4 5 6 7 8\n2 3 2 7 6 5 6 7 8\n$EndElements\n$NodeData\n1\n\"stress\"\n1\n0.0\n3\n0\n1\n2\n1 5\n7 9\n$EndNodeData\n"
    );
    let m = model("a.msh", old.clone());
    assert_eq!(m.groups, ["body", "lid of it"]);
    // 六个面，盖子那个面换成了面单元；十二条边。
    assert_eq!(count(&m), [0, 6, 12, 0]);
    assert_eq!(m.field.as_ref().unwrap().name, "stress");
    let source = Arc::new(Source::from_vec("a.msh", old.into_bytes()));
    assert!(open(&source, "msh").unwrap().is_ok());
    let facts = surface::written(&m).unwrap().1;
    assert!(
        facts.rows.iter().any(|r| r.1 == "stress · 5.0000 – 9.0000"),
        "{facts:?}"
    );

    // 二进制的 2 版。
    let mut b = b"$MeshFormat\n2.2 1 8\n\x01\0\0\0\n$EndMeshFormat\n$Nodes\n8\n".to_vec();
    for (i, p) in CUBE.iter().enumerate() {
        b.extend((i as i32 + 1).to_le_bytes());
        p.iter().for_each(|v| b.extend(v.to_le_bytes()));
    }
    b.extend(b"\n$EndNodes\n$Elements\n2\n");
    for v in [4, 2, 2, 1, 3, 3, 1, 2, 3, 5, 2, 3, 3, 2, 3, 4, 5] {
        b.extend(i32::to_le_bytes(v));
    }
    b.extend(b"\n$EndElements\n");
    let m = model("b.msh", b);
    assert_eq!((count(&m), m.groups.len()), ([6, 0, 9, 0], 1));
    assert_eq!(m.groups[0], "V 3");

    // 4.1 版：组写在几何体里。
    let ids: String = (1..=8).map(|i| format!("{i}\n")).collect();
    let at = corners(|_, p| format!("{} {} {}", p[0], p[1], p[2]));
    let new = format!(
        "$MeshFormat\n4.1 0 8\n$EndMeshFormat\n$PhysicalNames\n1\n3 4 \"steel\"\n$EndPhysicalNames\n$Entities\n1 0 0 1\n1 0 0 0 0\n9 0 0 0 1 1 1 1 4 0\n$EndEntities\n$Nodes\n1 8 1 8\n3 9 0 8\n{ids}{at}$EndNodes\n$Elements\n1 1 1 1\n3 9 5 1\n1 1 2 3 4 5 6 7 8\n$EndElements\n"
    );
    let m = model("c.msh", new);
    assert_eq!(m.groups, ["steel"]);
    assert_eq!(count(&m), [0, 6, 12, 0]);
}

#[test]
fn fluent() {
    // 一个四面体，三个面在一个区，一个面在另一个区；还有一个内部的面。
    let t = "(0 \"made (by) hand\")\n(2 3)\n(10 (0 1 5 0))\n(10 (1 1 5 1 3)(\n0 0 0\n1 0 0\n0 1 0\n0 0 1\n1 1 1\n))\n(13 (0 1 5 0))\n(13 (2 1 3 3 3)(\n1 2 3 1 0\n1 2 4 1 0\n1 3 4 1 0\n))\n(13 (a 4 4 3 0)(\n3 2 3 4 1 0\n))\n(13 (3 5 5 2 3)(\n2 3 5 1 2\n))\n(45 (2 wall wall-1)())\n(45 (10 velocity-inlet inlet)())\n";
    let m = model("f.msh", t);
    assert_eq!(count(&m), [4, 0, 6, 0]);
    assert_eq!(m.groups[0], "wall-1");
    assert!(m.groups.len() == 2 && m.points.len() == 5);
}

#[test]
fn abaqus() {
    let nodes = corners(|i, p| format!("{i}, {}, {}, {}", p[0], p[1], p[2]));
    let t = format!(
        "*Heading\nA block\n** note\n*Part, name=Block\n*Node\n{nodes}*Element, type=C3D8R, elset=E\n1, 1, 2, 3, 4, 5,\n 6, 7, 8\n*End Part\n*Assembly, name=A\n*Instance, name=left, part=Block\n*End Instance\n*Instance, name=right, part=BLOCK\n3., 0., 0.\n3., 0., 0., 3., 0., 1., 90.\n*End Instance\n*End Assembly\n*Element, type=XYZ\n1, 2\n"
    );
    let m = model("a.inp", t);
    assert_eq!((m.title.as_str(), m.points.len()), ("A block", 16));
    assert_eq!(m.groups, ["left", "right"]);
    assert_eq!(count(&m), [0, 12, 24, 0]);
    // 挪了 3，再绕过那里的竖线转 90 度：x 一格变成 y 一格。
    let p = m.points[9];
    assert!(
        (p[0] - 3.0).abs() < 1e-9 && (p[1] - 1.0).abs() < 1e-9,
        "{p:?}"
    );
    assert_eq!(m.unknown["XYZ"], 1);

    let flat = "*NODE\n1,0,0\n2,1,0\n3,1,1\n4,0,1\n5,2,0\n*ELEMENT,TYPE=CPS4,ELSET=skin\n1,1,2,3,4\n*ELEMENT,TYPE=CPE6M\n2,2,5,3,9,9,9\n*ELEMENT,TYPE=B31\n3,4,5\n*INCLUDE,INPUT=no.inp\n";
    let m = model("b.inp", flat);
    assert_eq!(count(&m), [1, 1, 7, 0]);
    assert_eq!(m.missing, ["no.inp"]);
    assert!(read(&Source::from_vec("c.inp", b"[TITLE]\n".to_vec()), "inp").is_none());
}

#[test]
fn nastran() {
    let short = corners(|i, p| format!("GRID    {i:<8}        {:<8}{:<8}{:<8}", p[0], p[1], p[2]));
    let t = format!(
        "SOL 101\nTITLE = Box\nCEND\nBEGIN BULK\n$HMNAME PROP                   7\"steel\" 4\n{short}CHEXA   1       7       1       2       3       4       5       6       +\n+       7       8\nENDDATA\nCROD,9,9,1,2\n"
    );
    let m = model("a.bdf", t);
    assert_eq!(
        (m.title.as_str(), &m.groups[0]),
        ("Box", &"steel".to_owned())
    );
    assert_eq!(count(&m), [0, 6, 12, 0]);
    // 逗号写的、每格 16 个字的、`1.0+1` 这样的数、圆柱坐标系里的点。
    let t = "BEGIN BULK\nCORD2C,5,0,10.,0.,0.,10.,0.,1.,\n,11.,0.,0.\nGRID,1,5,1.0+1,90.,0.\nGRID*                  2               0             1.5            2.50\n*                    3.0\nGRID,3,,0.,0.,0.\nCTRIA3,1,4,1,2,3\nPSHELL,4,1,0.1\n,1,2\nCBAR,2,8,1,3,0.,0.,1.\n";
    let m = model("b.nas", t);
    let p = m.points[0];
    assert!(
        (p[0] - 10.0).abs() < 1e-9 && (p[1] - 10.0).abs() < 1e-9,
        "{p:?}"
    );
    assert_eq!(m.points[1], [1.5, 2.5, 3.0]);
    assert_eq!(count(&m), [1, 0, 4, 0]);
    assert_eq!(m.groups, ["PID 4", "PID 8"]);
    assert!(
        read(
            &Source::from_vec("c.bdf", b"STARTFONT 2.1\n".to_vec()),
            "bdf"
        )
        .is_none()
    );
}

#[test]
fn dyna_and_ansys() {
    let nodes = corners(|i, p| format!("{i:8}{:16}{:16}{:16}", p[0], p[1], p[2]));
    let t = format!(
        "$ note\n*KEYWORD\n*TITLE\nDrop\n*PART\nplate\n         3         1\n*NODE\n{nodes}*ELEMENT_SOLID\n       1       3\n       1       2       3       4       5       6       7       8\n*ELEMENT_SHELL_THICKNESS\n       2       4       1       2       3       3\n             1.0             1.0\n*INCLUDE\nno.k\n*END\n"
    );
    let m = model("a.k", t);
    assert_eq!(m.groups, ["plate", "PART 4"]);
    assert_eq!(count(&m), [1, 6, 13, 0]);
    assert_eq!((m.title.as_str(), m.missing.len()), ("Drop", 1));

    let nodes = corners(|i, p| {
        format!(
            "{i:9}{:9}{:9}{:21.13E}{:21.13E}{:21.13E}",
            0, 0, p[0], p[1], p[2]
        )
    });
    let row = |v: &[i64]| v.iter().map(|v| format!("{v:9}")).collect::<String>();
    let one = row(&[2, 1, 1, 1, 0, 0, 0, 0, 8, 0, 1, 1, 2, 3, 4, 5, 6, 7, 8]);
    // 楔形：第三、四个角一样，第七、八个角一样。
    let two = row(&[3, 1, 1, 1, 0, 0, 0, 0, 8, 0, 2, 1, 2, 3, 3, 5, 6, 7, 7]);
    let t = format!(
        "/PREP7\n/TITLE,Bracket\nET,1,185\nNBLOCK,6,SOLID,8,8\n(3i9,6e21.13e3)\n{nodes}N,R5.3,LOC,       -1,\nEBLOCK,19,SOLID,2,2\n(19i9)\n{one}\n{two}\n       -1\n"
    );
    let m = model("a.cdb", t);
    assert_eq!((m.title.as_str(), m.cells.len()), ("Bracket", 2));
    assert_eq!(
        (m.cells[0].shape, m.cells[1].shape),
        (Shape::Hex, Shape::Wedge)
    );
    assert_eq!(m.groups, ["MAT 2", "MAT 3"]);
}

#[test]
fn listed() {
    let nodes = corners(|i, p| {
        format!(
            "{i:10}{:10}{:10}{:10}\n  {}D+00  {}D+00  {}D+00",
            1, 1, 11, p[0], p[1], p[2]
        )
    });
    let t = format!(
        "    -1\n  2411\n{nodes}    -1\n    -1\n  2412\n         1       115         1         1         7         8\n 1 2 3 4 5 6 7 8\n         2        11         2         1         7         2\n 0 0 0\n 1 2\n    -1\n"
    );
    // 两个节点的杆没有多一行的，有的软件照写：先看没有的。
    let t = t.replace(" 0 0 0\n", "");
    let m = model("a.unv", t);
    assert_eq!(count(&m), [0, 6, 13, 0]);

    let t = "NDIME= 2\nNELEM= 1\n9 0 1 2 3 0\nNPOIN= 4\n0 0 0\n1 0 1\n1 1 2\n0 1 3\nNMARK= 1\nMARKER_TAG= wall\nMARKER_ELEMS= 2\n3 0 1\n3 1 2\n";
    let m = model("a.su2", t);
    assert_eq!(count(&m), [0, 1, 6, 0]);
    assert_eq!(m.groups, ["", "wall"]);

    let t = "MeshVersionFormatted 2\nDimension 3 # three\nVertices\n4\n0 0 0 1\n1 0 0 1\n0 1 0 1\n0 0 1 1\nTetrahedra 1\n1 2 3 4 9\nEnd\n";
    let m = model("a.mesh", t);
    assert_eq!(count(&m), [4, 0, 6, 0]);
}

/// 不管写坏成什么样，都不能崩。
#[test]
fn cut_short() {
    let tet = "$MeshFormat\n2.2 0 8\n$EndMeshFormat\n$Nodes\n2\n1 0 0 0\n2 1 0 0\n$EndNodes\n$Elements\n2\n1 1 2 0 1 1 2\n2 1 2 0 1 1 3\n$EndElements\n";
    for n in 0..tet.len() {
        let _ = read(
            &Source::from_vec("a.msh", tet.as_bytes()[..n].to_vec()),
            "msh",
        );
    }
    let m = model("a.msh", tet);
    assert_eq!((m.loose, count(&m)), (1, [0, 0, 1, 0]));
    for (name, t) in [
        ("a.msh", "(10 (1 1 5"),
        ("a.msh", "(13 (2 1 3 3 3)(\nzz\n))"),
        (
            "a.inp",
            "*NODE\n*ELEMENT\n1\n*INSTANCE\n1,1,1\n1,1,1,1,1,1,1\n",
        ),
        ("a.nas", "GRID\nCHEXA\n+\n*\nCORD2R,1,1\nGRID,1,1\n"),
        (
            "a.k",
            "*KEYWORD\n*ELEMENT_SOLID\n1\n*PART\n\n\n*ELEMENT_SHELL\n1\n",
        ),
        ("a.cdb", "NBLOCK,\n(3i9,6e21.13e3)\n"),
        ("a.cdb", "EBLOCK,NBLOCK\n(0i0)\n1\n"),
        ("a.unv", "    -1\n  2412\n 1 115 1 1 1 99999999999\n 1\n"),
        ("a.su2", "NDIME= 9\nNPOIN= 1\n0\n"),
        (
            "a.mesh",
            "MeshVersionFormatted 1\nVertices 99999999999999\n0",
        ),
    ] {
        let source = Arc::new(Source::from_vec(name, t.as_bytes().to_vec()));
        if let Some(Ok(_)) = open(&source, name.rsplit('.').next().unwrap()) {
            panic!("{name}: {t}");
        }
    }
}
