use std::collections::HashMap;

use crate::{Limits, Mesh, MeshFormat, NoResolver, Resolver, Result, read};

/// Side files by name.
#[derive(Default)]
struct Files(HashMap<String, Vec<u8>>);

impl Resolver for Files {
    fn read(&self, name: &str, _: usize) -> std::result::Result<Vec<u8>, String> {
        self.0.get(name).cloned().ok_or_else(|| "missing".into())
    }
}

fn open(f: MeshFormat, d: &[u8]) -> Result<Mesh> {
    read(f, d, &NoResolver, &Limits::default())
}

/// Where the vertices are a while after the start.
fn after(m: &Mesh, seconds: f32) -> Vec<[f32; 3]> {
    let motion = m.motion.as_ref().expect("it moves");
    let (mut at, mut normals) = (m.positions.clone(), m.normals.clone());
    motion.pose(Some(0), seconds, &mut at, &mut normals);
    at
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3)
}

fn holds(m: &Mesh, p: [f32; 3]) -> bool {
    m.positions.iter().any(|q| near(*q, p))
}

/// Whether every triangle faces the way of its normals.
fn faces_out(m: &Mesh) -> bool {
    m.indices.as_chunks::<3>().0.iter().all(|t| {
        let [a, b, c] = t.map(|i| m.positions[i as usize]);
        let n = crate::builder::cross(crate::builder::sub(b, a), crate::builder::sub(c, a));
        let to = m.normals[t[0] as usize];
        (0..3).map(|k| n[k] * to[k]).sum::<f32>() >= -1e-6
    })
}

const ASE: &str = r#"*3DSMAX_ASCIIEXPORT	200
*SCENE {
	*SCENE_FIRSTFRAME 0
	*SCENE_FRAMESPEED 30
	*SCENE_TICKSPERFRAME 160
}
*MATERIAL_LIST {
	*MATERIAL_COUNT 1
	*MATERIAL 0 {
		*MATERIAL_NAME "Two parts"
		*SUBMATERIAL 0 {
			*MATERIAL_NAME "red"
			*MATERIAL_DIFFUSE 1.0 0.0 0.0
			*MATERIAL_TRANSPARENCY 0.25
		}
		*SUBMATERIAL 1 {
			*MATERIAL_NAME "wood"
			*MATERIAL_DIFFUSE 0.5 0.5 0.5
			*MAP_DIFFUSE {
				*MAP_NAME "Map #1"
				*BITMAP "C:\maps\wood.png"
				*UVW_U_TILING 2.0
			}
		}
	}
}
*GEOMOBJECT {
	*NODE_NAME "Leaf"
	*NODE_PARENT "Trunk"
	*NODE_TM {
		*TM_ROW0 1.0 0.0 0.0
		*TM_ROW1 0.0 1.0 0.0
		*TM_ROW2 0.0 0.0 1.0
		*TM_ROW3 5.0 0.0 0.0
	}
	*MESH {
		*MESH_NUMVERTEX 4
		*MESH_VERTEX_LIST {
			*MESH_VERTEX 0 5.0 0.0 0.0
			*MESH_VERTEX 1 6.0 0.0 0.0
			*MESH_VERTEX 2 6.0 1.0 0.0
			*MESH_VERTEX 3 5.0 1.0 0.0
		}
		*MESH_FACE_LIST {
			*MESH_FACE 0: A: 0 B: 1 C: 2 AB: 1 BC: 1 CA: 0 *MESH_SMOOTHING 1,3 *MESH_MTLID 0
			*MESH_FACE 1: A:0 B:2 C:3 AB: 0 BC: 1 CA: 1 *MESH_SMOOTHING *MESH_MTLID 1
		}
		*MESH_TVERTLIST {
			*MESH_TVERT 0 0.0 0.0 0.0
			*MESH_TVERT 1 1.0 1.0 0.0
		}
		*MESH_TFACELIST {
			*MESH_TFACE 0 0 0 0
			*MESH_TFACE 1 0 1 0
		}
	}
	*MATERIAL_REF 0
}
*GEOMOBJECT {
	*NODE_NAME "Trunk"
	*NODE_TM {
		*TM_ROW0 1.0 0.0 0.0
		*TM_ROW1 0.0 1.0 0.0
		*TM_ROW2 0.0 0.0 1.0
		*TM_ROW3 0.0 0.0 0.0
	}
	*TM_ANIMATION {
		*NODE_NAME "Trunk"
		*CONTROL_POS_TRACK {
			*CONTROL_POS_SAMPLE 0 0.0 0.0 0.0
			*CONTROL_POS_SAMPLE 4640 0.0 0.0 1.0
			*CONTROL_POS_SAMPLE 4800 0.0 0.0 2.0
		}
		*CONTROL_ROT_TRACK {
			*CONTROL_ROT_SAMPLE 4640 0.0 0.0 -1.0 0.785398
			*CONTROL_ROT_SAMPLE 4800 0.0 0.0 -1.0 0.785398
		}
	}
}
*SHAPEOBJECT {
	*NODE_NAME "Line"
	*SHAPE_LINECOUNT 1
	*SHAPE_LINE 0 {
		*SHAPE_VERTEXCOUNT 2
		*SHAPE_VERTEX_KNOT 0 0.0 0.0 0.0
		*SHAPE_VERTEX_KNOT 1 0.0 0.0 3.0
	}
}
"#;

#[test]
fn ase() {
    let f = MeshFormat::sniff(ASE.as_bytes());
    assert_eq!(f, Some(MeshFormat::Ase));
    let wide: Vec<u8> = (ASE.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let wide = [&b"\xff\xfe"[..], &wide].concat();
    assert_eq!(MeshFormat::sniff(&wide), f);
    assert_eq!(MeshFormat::sniff(b"ASEF\0\x01\0\0"), None);
    for d in [ASE.as_bytes(), &wide] {
        let m = open(MeshFormat::Ase, d).unwrap();
        assert_eq!(m.triangle_count() - m.thin.triangles, 2);
        assert_eq!(m.thin.segments, 1);
        let names: Vec<&str> = m.materials.iter().map(|m| &*m.name).take(2).collect();
        assert_eq!(names, ["red", "wood"]);
        assert!((m.materials[0].base_color[3] - 0.75).abs() < 1e-6);
        assert!(m.materials[1].texture.is_some(), "named without its folder");
        // Tiled twice about the middle: a corner at 1, 1 goes to 1.5, 0.
        let uv = m.uvs.as_ref().unwrap();
        assert!(
            uv.iter()
                .any(|t| (t[0] - 1.5).abs() < 1e-6 && t[1].abs() < 1e-6)
        );
        // It hangs on what is turned by a right angle and lifted in the last frames.
        let at = after(&m, 0.5);
        assert!(near(at[1], [6.0, 0.0, 0.0]), "nothing yet: {:?}", at[1]);
        let at = after(&m, 1.0);
        assert!(near(at[1], [0.0, 6.0, 2.0]), "{:?}", at[1]);
    }
    let cut = ASE.split("*MESH_TVERTLIST").next().unwrap();
    let m = open(MeshFormat::Ase, cut.as_bytes()).unwrap();
    assert!(m.notes.iter().any(|n| n.contains("cut short")));
}

const OGEX: &str = r#"
Metric (key = "distance") {float {1}}
Metric (key = "angle") {float {0.01745329}}	// degrees
Metric (key = "up") {string {"y"}}
/* a tree */
Node $top
{
	Rotation %turn (kind = "z") {float {90}}
	Animation
	{
		Track (target = %turn)
		{
			Time {Key {float {0, 1, 2}}}
			Value {Key {float {90, 180, 180}}}
		}
	}
	GeometryNode $node
	{
		Name {string {"Q" "uad"}}
		ObjectRef {ref {$shape}}
		MaterialRef (index = 1) {ref {$paint}}
		Transform
		{
			float[16]
			{
				{0x3F800000, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 2, 0, 0, 1}
			}
		}
	}
}
GeometryObject $shape
{
	Mesh (primitive = "quads")
	{
		VertexArray (attrib = "position")
		{
			float[3] {{0, 0, 0}, {1, 0, 0}, {1, 1, 0}, {0, 1, 0}}
		}
		VertexArray (attrib = "texcoord[0]") {float[2] {{0, 0}, {1, 0}, {1, 1}, {0, 1}}}
		IndexArray (material = 1) {unsigned_int32[4] {{0, 1, 2, 3}}}
	}
}
Material $paint
{
	Name {string {"paint"}}
	Color (attrib = "diffuse") {float[3] {{1.0, 0.0, 0.0}}}
	Param (attrib = "opacity") {float {0.5}}
}
"#;

#[test]
fn opengex() {
    let f = MeshFormat::sniff(OGEX.trim_start().as_bytes());
    assert_eq!(f, Some(MeshFormat::OpenGex));
    let m = open(MeshFormat::OpenGex, OGEX.as_bytes()).unwrap();
    assert_eq!(m.up, crate::Up::Y);
    assert_eq!(m.triangle_count(), 2);
    assert_eq!(m.materials[0].name, "paint");
    assert_eq!(m.materials[0].base_color, [1.0, 0.0, 0.0, 0.5]);
    // Two along x, then turned by a right angle.
    assert!(near(m.positions[1], [0.0, 3.0, 0.0]), "{:?}", m.positions);
    assert_eq!(m.uvs.as_ref().unwrap()[2], [1.0, 0.0]);
    assert!(near(after(&m, 0.0)[1], [0.0, 3.0, 0.0]));
    assert!(near(after(&m, 1.0)[1], [-3.0, 0.0, 0.0]));
    assert!(open(MeshFormat::OpenGex, b"Metric (key = ").is_err());
}

#[test]
fn opengex_skins() {
    let own = r#"
Metric (key = "up") {string {"z"}}
GeometryNode $n {ObjectRef {ref {$g}}}
BoneNode $a {
	Transform %t {float[16] {{1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1}}}
	Animation {Track (target = %t) {
		Time {Key {float {0, 1}}}
		Value {Key {float[16] {{1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1}, {1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,4,1}}}}
	}}
}
BoneNode $b {}
GeometryObject $g {Mesh (primitive = "triangles") {
	VertexArray (attrib = "position") {float[3] {{0, 0, 0}, {1, 0, 0}, {0, 1, 0}}}
	IndexArray {unsigned_int16[3] {{0, 1, 2}}}
	Skin {
		Transform {float[16] {{1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1}}}
		Skeleton {
			BoneRefArray {ref {$a, $b}}
			Transform {float[16] {{1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1}, {1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1}}}
		}
		BoneCountArray {unsigned_int16 {1, 2, 1}}
		BoneIndexArray {unsigned_int16 {0, 0, 1, 1}}
		BoneWeightArray {float {1, 0.5, 0.5, 1}}
	}
}}
"#;
    let m = open(MeshFormat::OpenGex, own.as_bytes()).unwrap();
    let at = after(&m, 1.0);
    let up: Vec<f32> = at.iter().map(|p| p[2]).collect();
    assert_eq!(up, [4.0, 2.0, 0.0]);
}

#[test]
fn neutral_files() {
    let d =
        b"# a scene\nv\nfrom 0 3 10\nat 0 0 0\nup 0 1 0\nangle 60\nhither 0\nresolution 640 480\n\
f 1 0 0 0.8 .8 20 0.5 1\ns -2 1 0 2\nf 0 1 0 0.8 .8 20 0 1\nc\n0 0 0 1\n0 5 0 0\n\
p 4\n-7 -1 -7\n-7 -1 7\n7 -1 7\n7 -1 -7\npp 3\n0 9 0 0 0 1\n1 9 0 0 0 1\n0 9 1 0 0 1\n";
    let m = open(MeshFormat::Nff, d).unwrap();
    assert_eq!(m.up, crate::Up::Y);
    assert_eq!(m.materials.len(), 2);
    assert!((m.materials[0].base_color[3] - 0.5).abs() < 1e-6);
    assert!(holds(&m, [-2.0, 3.0, 0.0]) && holds(&m, [-2.0, -1.0, 0.0]));
    assert!(holds(&m, [0.0, 5.0, 0.0]) && holds(&m, [7.0, -1.0, 7.0]));
    let round = 48 * 24 * 2 - 2 * 48;
    let round = (m.triangle_count(), round);
    assert!(round.0 >= round.1, "{round:?}");
    let ball = open(MeshFormat::Nff, b"s 0 0 0 1\nc\n1 2 3 1\n4 5 7 2\n").unwrap();
    assert!(faces_out(&ball));
    assert!(open(MeshFormat::Nff, b"nff\nversion 2.0\n").is_err());
}

#[test]
fn irrlicht() {
    let d = br#"<?xml version="1.0"?>
<mesh xmlns="http://irrlicht.sourceforge.net/IRRMESH_09_2007" version="1.0">
	<buffer>
		<material>
			<enum name="Type" value="solid" />
			<color name="Diffuse" value="ff00ff00" />
			<texture name="Texture1" value="" />
		</material>
		<vertices type="2tcoords" vertexCount="3">
			0 0 2 0 0 -1 ffffffff 0 0 0 0
			0 1 2 0 0 -1 ff0000ff 0 1 0 0
			1 0 2 0 0 -1 ffffffff 1 0 0 0
		</vertices>
		<indices indexCount="3">0 1 2</indices>
	</buffer>
</mesh>"#;
    let m = open(MeshFormat::Irr, d).unwrap();
    assert_eq!(m.triangle_count(), 1);
    assert_eq!(m.materials[0].base_color, [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(m.colors.as_ref().unwrap()[1], [0, 0, 255, 255]);
    assert!(holds(&m, [1.0, 0.0, -2.0]));
    assert!(faces_out(&m), "the clock runs the other way in its space");
}

/// A file from its parts.
fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn wholes(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn quick3d() {
    let d = joined(&[
        b"quick3Do31",
        &wholes(&[1, 1, 1]),
        b"m",
        &wholes(&[4]),
        &floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0]),
        &wholes(&[1]),
        &4u16.to_le_bytes(),
        &wholes(&[0, 1, 2, 3]),
        &wholes(&[0]),
        &wholes(&[2]),
        &floats(&[0.0, 0.0, 1.0, 1.0]),
        &wholes(&[0, 0, 1, 1]),
        &[0; 36],
        &[0],
        b"cskin\0",
        &floats(&[0.1; 3]),
        &floats(&[1.0, 0.0, 0.0]),
        &floats(&[0.1; 3]),
        &floats(&[0.5]),
        &wholes(&[0]),
        b"tface\0",
        &wholes(&[2, 1]),
        &[255, 0, 0, 0, 255, 0],
        b"s",
    ]);
    assert_eq!(MeshFormat::sniff(&d), Some(MeshFormat::Quick3d));
    let m = open(MeshFormat::Quick3d, &d).unwrap();
    assert_eq!(m.triangle_count(), 2);
    assert_eq!(m.images.len(), 1);
    assert_eq!(
        (m.materials[0].texture, &*m.materials[0].name),
        (Some(0), "skin")
    );
    assert_eq!(m.uvs.as_ref().unwrap()[2], [1.0, 0.0]);
    assert!(open(MeshFormat::Quick3d, &d[..60]).is_err());
    // All corners in one place: not a model that shows nothing.
    let d = joined(&[
        b"quick3Do30",
        &wholes(&[1, 0, 0]),
        b"m",
        &wholes(&[1]),
        &[0; 12],
        &wholes(&[1]),
        &4u16.to_le_bytes(),
        &[0; 16 + 4 + 4 + 36],
    ]);
    assert!(matches!(
        open(MeshFormat::Quick3d, &d),
        Err(crate::Error::Empty)
    ));
}

fn chunk(kind: &[u8; 4], version: i16, id: i32, of: i32, body: &[u8]) -> Vec<u8> {
    let mut d = kind.to_vec();
    d.extend(0i16.to_le_bytes());
    d.extend(version.to_le_bytes());
    d.extend([id, of, body.len() as i32].map(i32::to_le_bytes).concat());
    d.extend(body);
    d
}

#[test]
fn truespace() {
    // A square with a square hole in it, moved by ten.
    let places = [0.0f32, 4.0, 1.0, 3.0];
    let [a, b, c, e] = places;
    let own = [
        [a, a, 0.0],
        [b, a, 0.0],
        [b, b, 0.0],
        [a, b, 0.0],
        [c, c, 0.0],
        [e, c, 0.0],
        [e, e, 0.0],
        [c, e, 0.0],
    ];
    let corners = |from: u32| (from..from + 4).flat_map(|i| [i, 0]).collect::<Vec<_>>();
    let body = joined(&[
        &0i16.to_le_bytes(),
        &3i16.to_le_bytes(),
        b"Top",
        &[0; 48],
        &floats(&[1.0, 0.0, 0.0, 10.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
        &wholes(&[8]),
        &floats(own.as_flattened()),
        &wholes(&[0, 2]),
        &[0, 4, 0, 1, 0],
        &wholes(&corners(0)),
        &[8, 4, 0],
        &wholes(&corners(4)),
        &wholes(&[0]),
    ]);
    let look = joined(&[
        &1i16.to_le_bytes(),
        b"ps",
        &[0],
        &floats(&[1.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 1.0]),
        b"t:\0",
        &5i16.to_le_bytes(),
        b"a.png",
    ]);
    let d = joined(&[
        b"Caligari V00.01BLH             \n",
        &chunk(b"PolH", 8, 7, 0, &body),
        &chunk(b"Mat1", 8, 9, 7, &look),
        &chunk(b"END ", 1, 0, 0, b""),
    ]);
    assert_eq!(MeshFormat::sniff(&d), Some(MeshFormat::Cob));
    let m = open(MeshFormat::Cob, &d).unwrap();
    assert!(holds(&m, [14.0, 4.0, 0.0]));
    let area: f32 = (m.indices.as_chunks::<3>().0.iter())
        .map(|t| {
            let [a, b, c] = t.map(|i| m.positions[i as usize]);
            crate::builder::cross(crate::builder::sub(b, a), crate::builder::sub(c, a))[2] / 2.0
        })
        .sum();
    assert!((area - 12.0).abs() < 1e-4, "without the hole: {area}");
    assert_eq!(m.materials[0].base_color[3], 0.5);
    assert!(matches!(&m.images[0], crate::ImageData::Missing { name, .. } if name == "a.png"));

    let text = "Caligari V00.01ALH             \nPolH V0.06 Id 7 Parent 0 Size 00000100\nName A,1\n\
center 0 0 0\nx axis 1 0 0\ny axis 0 1 0\nz axis 0 0 1\nTransform\n1 0 0 0\n0 1 0 0\n0 0 1 5\n0 0 0 1\n\
World Vertices 4\n0 0 0\n1 0 0\n1 1 0\n0 1 0\nTexture Vertices 1\n0 0\nFaces 1\n\
Face verts 4 flags 0 mat 2\n<0,0> <1,0> \n<2,0> <3,0> \nDrawFlags 0\n\
Mat1 V0.06 Id 8 Parent 7 Size 00000094\nmat# 2\nshader: phong  facet: auto40\nrgb 0,1,0\n\
alpha 0.5  ka 0.25  ks 0.4  exp 0.1  ior 1\nEND V1.00 Id 0 Parent 0 Size        0\n";
    let m = open(MeshFormat::Cob, text.as_bytes()).unwrap();
    assert_eq!(m.triangle_count(), 2);
    assert!(holds(&m, [1.0, 1.0, 5.0]));
    assert_eq!(m.materials[0].base_color, [0.0, 1.0, 0.0, 0.5]);
}

#[test]
fn terragen() {
    let mut d = b"TERRAGENTERRAIN SIZE".to_vec();
    d.extend([2, 0, 0, 0]);
    d.extend(b"XPTS\x03\0\0\0YPTS\x03\0\0\0SCAL");
    d.extend(floats(&[10.0, 10.0, 10.0]));
    d.extend(b"CRAD");
    d.extend(floats(&[6370.0]));
    d.extend(b"CRVM\0\0\0\0ALTW");
    for v in [16384i16, 100, 0, 0, 0, 0, 4, 0, 0, 0, -4] {
        d.extend(v.to_le_bytes());
    }
    assert_eq!(MeshFormat::sniff(&d), Some(MeshFormat::Terragen));
    let m = open(MeshFormat::Terragen, &d).unwrap();
    assert_eq!(m.triangle_count(), 8);
    assert!(holds(&m, [10.0, 10.0, 1010.0]));
    assert!(holds(&m, [20.0, 20.0, 990.0]));
    assert!(faces_out(&m));
    let m = open(MeshFormat::Terragen, &d[..d.len() - 6]).unwrap();
    assert_eq!(m.triangle_count(), 4);
    assert!(m.notes.iter().any(|n| n.contains("cut short")));
}

#[test]
fn motion_capture_points() {
    let d = "$Filename a.csm\n$Actor Some_One\n$FirstFrame 1\n$LastFrame 3\n$Rate 2.0\n\n$Order\nHEAD\nFOOT HAND\n\n\
$Points\n1 0 0 1800 0 0 0 DROPOUT DROPOUT DROPOUT\n2 10 0 1800 0 0 0 500 0 900\n3 20 0 1800 0 0 0 500 0 900\n";
    assert_eq!(MeshFormat::sniff(d.as_bytes()), Some(MeshFormat::Csm));
    let m = open(MeshFormat::Csm, d.as_bytes()).unwrap();
    assert_eq!(
        (m.triangle_count(), m.title.as_deref()),
        (24, Some("Some One"))
    );
    assert!(faces_out(&m));
    let at = after(&m, 0.5);
    assert!((at[0][0] - m.positions[0][0] - 10.0).abs() < 1e-3);
    // One that is not seen yet is all in one place.
    let at = after(&m, 0.0);
    assert!(at[12..18].iter().all(|p| *p == at[12]));
    assert!(open(MeshFormat::Csm, b"$Order\n$Points\n").is_err());
}

/// A LightWave object of one triangle.
fn triangle() -> Vec<u8> {
    let mut points = Vec::new();
    for v in [0.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0] {
        points.extend(v.to_be_bytes());
    }
    let mut body = b"LWO2".to_vec();
    let mut add = |id: &[u8], d: &[u8]| {
        body.extend(id);
        body.extend((d.len() as u32).to_be_bytes());
        body.extend(d);
        if d.len() % 2 == 1 {
            body.push(0);
        }
    };
    add(b"TAGS", b"Default\0");
    let mut layer = vec![0; 4];
    layer.extend([1.0f32, 0.0, 0.0].map(f32::to_be_bytes).concat());
    layer.extend([0, 0]);
    add(b"LAYR", &layer);
    add(b"PNTS", &points);
    add(b"POLS", b"FACE\0\x03\0\0\0\x01\0\x02");
    let mut d = b"FORM".to_vec();
    d.extend((body.len() as u32).to_be_bytes());
    d.extend(body);
    d
}

#[test]
fn lightwave_scenes() {
    let channel = |n: u32, keys: &str| {
        let count = keys.lines().count();
        format!("Channel {n}\n{{ Envelope\n  {count}\n{keys}\n  Behaviors 1 1\n}}\n")
    };
    let still = |n: u32, v: f32| channel(n, &format!("  Key {v} 0 0 0 0 0 0 0 0"));
    let motion = |own: [String; 9]| format!("ObjectMotion\nNumChannels 9\n{}", own.concat());
    let half = std::f64::consts::FRAC_PI_2;
    let turned = [
        still(0, 0.0),
        channel(1, "  Key 0 0 0 0 0 0 0 0 0\n  Key 2 1 3 0 0 0 0 0 0"),
        still(2, 0.0),
        channel(3, &format!("  Key {half} 0 0 0 0 0 0 0 0")),
        still(4, 0.0),
        still(5, 0.0),
        still(6, 1.0),
        still(7, 1.0),
        still(8, 1.0),
    ];
    let moved = [3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let moved = std::array::from_fn(|i| still(i as u32, moved[i]));
    let d = format!(
        "LWSC\n5\n\nFirstFrame 0\nLastFrame 30\nFramesPerSecond 30\n\nAddNullObject 10000000 Null\n{}\n\
LoadObjectLayer 1 10000001 C:Objects/one.lwo\n{}ParentItem 10000000\n",
        motion(turned),
        motion(moved)
    );
    assert_eq!(MeshFormat::sniff(d.as_bytes()), Some(MeshFormat::LwScene));
    let files = Files([("one.lwo".to_owned(), triangle())].into());
    let m = read(
        MeshFormat::LwScene,
        d.as_bytes(),
        &files,
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(m.triangle_count(), 1);
    // The third point is at 1, 0, 0, where its pivot is. Its place is 3 along x, and heading
    // turns that to -z in the file's space, which is z in this.
    assert!(holds(&m, [0.0, 0.0, 3.0]), "{:?}", m.positions);
    let at = after(&m, 0.5);
    assert!(at.iter().any(|p| near(*p, [0.0, 1.0, 3.0])), "{at:?}");
    let e = read(
        MeshFormat::LwScene,
        d.as_bytes(),
        &NoResolver,
        &Limits::default(),
    );
    assert!(e.unwrap_err().to_string().contains("one.lwo"));
}

#[test]
fn smoothing_groups() {
    // Three triangles at a point: the first and the last have no group in common but both
    // have one with the second.
    let list = [0, 1, 2, 0, 2, 3, 0, 3, 4, 0, 4, 5, 0, 5, 1];
    let groups = [1, 3, 2, 4, 0];
    let k = crate::poly::keys_by_group(&list, |f| groups[f]);
    assert_eq!((k[0], k[3], k[6]), (0, 0, 0));
    assert!(k[9] != k[0] && k[12] != k[9] && k[12] != k[0]);
    let k = crate::poly::keys_by_group(&list, |f| [1, 2, 3, 0, 0][f]);
    assert_eq!((k[0], k[3], k[6]), (0, 0, 0), "joined by the last");
}

/// Files that end anywhere are refused or read as far as they go.
#[test]
fn cut_files() {
    let all: [(MeshFormat, Vec<u8>); 4] = [
        (MeshFormat::Ase, ASE.into()),
        (MeshFormat::OpenGex, OGEX.into()),
        (
            MeshFormat::Nff,
            b"f 1 0 0 1 1 1 0 1\np 3\n0 0 0\n1 0 0\n0 1 0\n".to_vec(),
        ),
        (
            MeshFormat::Terragen,
            b"TERRAGENTERRAIN SIZE\x02\0\0\0SCAL".to_vec(),
        ),
    ];
    for (f, d) in all {
        for n in (0..d.len()).step_by(7) {
            let _ = open(f, &d[..n]);
        }
    }
}
