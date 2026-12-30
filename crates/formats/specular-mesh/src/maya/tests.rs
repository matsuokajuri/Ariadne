use super::*;
use crate::{Bounds, ImageData, NoResolver};

fn open(body: &str) -> Mesh {
    let text = format!(
        "//Maya ASCII 2023 scene\n//Name: a.ma\nrequires maya \"2023\";\n\
         currentUnit -l centimeter -a degree -t film;\n{body}\n// End of a.ma\n"
    );
    assert!(is_maya(text.as_bytes()));
    read(text.as_bytes(), &NoResolver, &Limits::default()).unwrap()
}

const CUBE: &str = r#"
	setAttr -k off ".v";
	setAttr ".uvst[0].uvsn" -type "string" "map1";
	setAttr -s 14 ".uvst[0].uvsp[0:13]" -type "float2" 0.375 0 0.625 0 0.375
		 0.25 0.625 0.25 0.375 0.5 0.625 0.5 0.375 0.75 0.625 0.75 0.375 1 0.625 1 0.875
		 0 0.875 0.25 0.125 0 0.125 0.25;
	setAttr ".cuvs" -type "string" "map1";
	setAttr -s 8 ".vt[0:7]"  -0.5 -0.5 0.5 0.5 -0.5 0.5 -0.5 0.5 0.5 0.5 0.5 0.5
		 -0.5 0.5 -0.5 0.5 0.5 -0.5 -0.5 -0.5 -0.5 0.5 -0.5 -0.5;
	setAttr -s 12 ".ed[0:11]"  0 1 0 2 3 0 4 5 0 6 7 0 0 2 0 1 3 0 2 4 0
		 3 5 0 4 6 0 5 7 0 6 0 0 7 1 0;
	setAttr -s 6 -ch 24 ".fc[0:5]" -type "polyFaces" 
		f 4 0 5 -2 -5
		mu 0 4 0 1 3 2
		f 4 1 7 -3 -7
		mu 0 4 2 3 5 4
		f 4 2 9 -4 -9
		mu 0 4 4 5 7 6
		f 4 3 11 -1 -11
		mu 0 4 6 7 9 8
		f 4 -12 -10 -8 -6
		mu 0 4 1 10 11 3
		f 4 10 4 6 8
		mu 0 4 12 0 2 13;
"#;

fn near(b: Bounds, min: [f32; 3], max: [f32; 3]) {
    let all = b.min.iter().zip(min).chain(b.max.iter().zip(max));
    assert!(
        all.clone().all(|(a, b)| (a - b).abs() < 1e-3),
        "{b:?} {min:?} {max:?}"
    );
}

#[test]
fn polygons_under_transforms_with_materials() {
    let m = open(&format!(
        r#"
createNode transform -s -n "persp";
	setAttr ".v" no;
createNode camera -s -n "perspShape" -p "persp";
createNode transform -n "group1"; // with "a; string"
	setAttr ".t" -type "double3" 10 0 0 ;
	setAttr ".r" -type "double3" 0 90 0 ;
createNode transform -n "pCube1" -p "group1";
	setAttr ".s" -type "double3" 2 1 1 ;
	setAttr ".tz" 3;
createNode mesh -n "pCubeShape1" -p "pCube1";
	setAttr -s 2 ".iog[0].og";
	setAttr ".iog[0].og[0].gcl" -type "componentList" 2 "f[0]" "f[2:3]";
	setAttr ".iog[0].og[1].gcl" -type "componentList" 1 "f[4]";
{CUBE}
createNode transform -n "pSphere1";
createNode mesh -n "pSphereShape1" -p "pSphere1";
	setAttr -k off ".v";
createNode polySphere -n "polySphere1";
	setAttr ".r" 0.25;
createNode transform -n "hid";
	setAttr ".v" no;
createNode mesh -n "hidShape" -p "hid";
{CUBE}
createNode mesh -n "lostShape" -p "pSphere1";
createNode polyBevel3 -n "polyBevel1";
createNode lambert -n "lambert2";
	setAttr ".c" -type "float3" 1 0 0 ;
	setAttr ".it" -type "float3" 0.5 0.5 0.5 ;
createNode shadingEngine -n "lambert2SG";
createNode blinn -n "blinn1";
createNode shadingEngine -n "blinn1SG";
createNode file -n "file1";
	setAttr ".ftn" -type "string" "C:/work//sourceimages/wood.png";
createNode gammaCorrect -n "gamma1";
select -ne :defaultColorMgtGlobals;
	setAttr ".cfe" yes;
connectAttr "polySphere1.out" "pSphereShape1.i";
connectAttr "polyBevel1.out" "lostShape.i";
connectAttr "lambert2.oc" "lambert2SG.ss";
connectAttr "file1.oc" "gamma1.v";
connectAttr "gamma1.o" "blinn1.c";
connectAttr "blinn1.oc" "blinn1SG.ss";
connectAttr "|group1|pCube1|pCubeShape1.iog.og[0]" "lambert2SG.dsm" -na;
connectAttr "pCubeShape1.iog.og[1]" "blinn1SG.dsm" -na;
connectAttr "pSphereShape1.iog" ":initialShadingGroup.dsm" -na;
"#
    ));
    // Turned by a quarter, moved by 3 along its own z: at x = 13.
    near(m.bounds, [-0.25, -0.5, -1.0], [13.5, 0.5, 1.0]);
    assert_eq!(m.triangle_count(), 12 + 20 * 2 + 20 * 18 * 2);
    assert_eq!(m.generator.as_deref(), Some("Maya 2023"));
    assert_eq!(m.unit, Unit::Centimetre);
    let red = m.materials.iter().find(|m| m.name == "lambert2").unwrap();
    assert_eq!(red.base_color, [1.0, 0.0, 0.0, 0.5]);
    let wood = m.materials.iter().find(|m| m.name == "blinn1").unwrap();
    let picture = &m.images[wood.texture.unwrap() as usize];
    assert!(matches!(picture, ImageData::Missing { name, .. } if name.ends_with("wood.png")));
    let notes = m.notes.join("\n");
    for w in ["1 objects kept only as", "1 hidden objects", "2 objects"] {
        assert!(notes.contains(w), "{w}: {notes}");
    }
    // The hard edges of a cube.
    let flat = |n: &[f32; 3]| n.iter().filter(|c| c.abs() > 0.99).count() == 1;
    assert!(m.normals[..24].iter().all(flat), "{:?}", &m.normals[..24]);
    // The first corner: v runs down here.
    assert_eq!(m.uvs.unwrap()[0], [0.375, 1.0]);
}

#[test]
fn soft_edges_and_surfaces() {
    // All edges soft: the corners lean.
    let soft = CUBE.replace(
        "0 1 0 2 3 0 4 5 0 6 7 0 0 2 0 1 3 0 2 4 0\n\t\t 3 5 0 4 6 0 5 7 0 6 0 0 7 1 0",
        "0 1 1 2 3 1 4 5 1 6 7 1 0 2 1 1 3 1 2 4 1 3 5 1 4 6 1 5 7 1 6 0 1 7 1 1",
    );
    let m = open(&format!(
        "createNode transform -n \"a\";\ncreateNode mesh -n \"aShape\" -p \"a\";{soft}"
    ));
    assert!(
        m.normals
            .iter()
            .all(|n| n.iter().all(|c| c.abs() > 0.3))
    );
    // A flat patch, u along x and v along -z.
    let m = open(
        r#"createNode transform -n "n";
createNode nurbsSurface -n "nShape" -p "n";
	setAttr ".cc" -type "nurbsSurface" 
		1 1 0 0 no 
		2 0 1
		2 0 1
		
		4
		-1 0 2
		-1 0 -2
		1 5 2
		1 5 -2
		
		;
createNode transform -n "n2";
parent -s -nc -r -add "|n|nShape" "n2";
"#,
    );
    near(m.bounds, [-1.0, 0.0, -2.0], [1.0, 5.0, 2.0]);
}

#[test]
fn keys_skins_and_shapes() {
    let body = format!(
        r#"
createNode transform -n "box";
createNode mesh -n "boxShape" -p "box";
{CUBE}
createNode animCurveTL -n "box_translateX";
	setAttr ".tan" 2;
	setAttr -s 2 ".ktv[0:1]"  24 1 48 5;
connectAttr "box_translateX.o" "box.tx";
createNode joint -n "root";
createNode joint -n "tip" -p "root";
	setAttr ".t" -type "double3" 0 10 0 ;
createNode animCurveTU -n "tip_scale";
	setAttr -s 2 ".ktv[0:1]"  24 1 48 3;
	setAttr -s 2 ".kot[0:1]"  5 5;
connectAttr "tip_scale.o" "tip.sx";
createNode transform -n "skin";
	setAttr ".t" -type "double3" 100 0 0 ;
createNode mesh -n "skinShape" -p "skin";
createNode mesh -n "skinShapeOrig" -p "skin";
	setAttr ".io" yes;
{CUBE}
createNode skinCluster -n "skinCluster1";
	setAttr -s 8 ".wl";
	setAttr ".wl[0:6].w"
		1 0 1
		1 0 1
		1 1 1
		1 1 1
		2 0 0.5 1 0.5
		1 0 1
		1 0 1;
	setAttr -s 2 ".wl[7].w[0:1]"  1 0;
	setAttr -s 2 ".pm";
	setAttr ".pm[0]" -type "matrix" 1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1;
	setAttr ".pm[1]" -type "matrix" 1 0 0 0 0 1 0 0 0 0 1 0 0 -8 0 1;
	setAttr ".gm" -type "matrix" 1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1;
connectAttr "root.wm" "skinCluster1.ma[0]";
connectAttr "tip.wm" "skinCluster1.ma[1]";
connectAttr "skinShapeOrig.w" "skinCluster1.ip[0].ig";
connectAttr "skinCluster1.og[0]" "skinShape.i";
createNode transform -n "face";
	setAttr ".t" -type "double3" 0 0 -50 ;
createNode mesh -n "faceShape" -p "face";
createNode mesh -n "faceShapeOrig" -p "face";
	setAttr ".io" yes;
{CUBE}
createNode blendShape -n "blendShape1";
	setAttr ".w[0]"  0;
	setAttr ".it[0].itg[0].iti[6000].ipt" -type "pointArray" 2 0 4 0 1 0 8 0 1 ;
	setAttr ".it[0].itg[0].iti[6000].ict" -type "componentList" 2 "vtx[2]" "vtx[4]";
createNode animCurveTU -n "smile";
	setAttr -s 2 ".ktv[0:1]"  24 0 48 1;
connectAttr "smile.o" "blendShape1.w[0]";
connectAttr "faceShapeOrig.w" "blendShape1.ip[0].ig";
connectAttr "blendShape1.og[0]" "faceShape.i";
"#
    );
    let mut m = open(&body);
    let part = |m: &Mesh, i: usize| {
        let mut b = Bounds::EMPTY;
        let n = m.positions.len() / 3;
        m.positions[i * n..(i + 1) * n]
            .iter()
            .for_each(|p| b.add(*p));
        b
    };
    let clip = &m.motion.as_ref().unwrap().clips[0];
    assert!((clip.length() - 1.0).abs() < 1e-3, "{clip:?}");
    m.move_to(Some(0), 0.0);
    near(part(&m, 0), [0.5, -0.5, -0.5], [1.5, 0.5, 0.5]);
    // Two of its points are pulled up by two.
    near(part(&m, 1), [-0.5, -0.5, -0.5], [0.5, 2.5, 0.5]);
    near(part(&m, 2), [-0.5, -0.5, -50.5], [0.5, 0.5, -49.5]);
    m.move_to(Some(0), 0.5);
    near(part(&m, 0), [2.5, -0.5, -0.5], [3.5, 0.5, 0.5]);
    // Not before the next key.
    near(part(&m, 1), [-0.5, -0.5, -0.5], [0.5, 2.5, 0.5]);
    near(part(&m, 2), [-0.5, -0.5, -50.5], [0.5, 4.5, -49.5]);
    m.move_to(Some(0), 1.0);
    near(part(&m, 1), [-1.5, -0.5, -0.5], [1.5, 2.5, 0.5]);
    near(part(&m, 2), [-0.5, -0.5, -50.5], [0.5, 8.5, -49.5]);
}

#[test]
fn damaged_files_are_harmless() {
    let whole = format!(
        "//Maya ASCII 2023 scene\ncreateNode transform -n \"a\";\ncreateNode mesh -n \"b\" -p \"a\";{CUBE}\
         connectAttr \"b.iog\" \":initialShadingGroup.dsm\";\nparent -add \"a\" \"a\";\n"
    );
    let read = |b: &[u8]| read(b, &NoResolver, &Limits::default());
    assert!(read(whole.as_bytes()).is_ok());
    for n in (0..whole.len()).step_by(7) {
        let _ = read(&whole.as_bytes()[..n]);
        let mut b = whole.clone().into_bytes();
        b[n] = b'9';
        let _ = read(&b);
    }
    // Groups inside themselves.
    let round = "//Maya ASCII\ncreateNode transform -n \"a\";\ncreateNode transform -n \"b\" -p \"a\";\n\
         parent -add \"a\" \"b\";\ncreateNode mesh -n \"c\" -p \"b\";\ncreateNode polyCube -n \"d\";\n\
         connectAttr \"d.out\" \"c.i\";";
    let _ = read(round.as_bytes());
}
