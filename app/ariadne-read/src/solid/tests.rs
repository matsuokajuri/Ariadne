//! IFC 建筑模型里的精确曲面，从文件一直走到三角形。

use std::sync::Arc;

use specular_core::Source;

use super::{Model, Shape, acis, freecad, geom, occt};

/// 墙的外形是一块四分之一圆柱面：半径 1 米，高 1 米。`surface` 是编号 600 的曲面。
fn quarter(surface: &str) -> Vec<u8> {
    format!(
        "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('ViewDefinition [DesignTransferView]'),'2;1');
FILE_NAME('t.ifc','2024-05-01T10:00:00',('A'),('B'),'c','d','');
FILE_SCHEMA(('IFC4'));
ENDSEC;
DATA;
#1=IFCPROJECT('0YvctVUKr0kugbFTf53O9L',$,'Test',$,$,$,$,(#20),#10);
#10=IFCUNITASSIGNMENT((#11,#12));
#11=IFCSIUNIT(*,.LENGTHUNIT.,.MILLI.,.METRE.);
#12=IFCSIUNIT(*,.PLANEANGLEUNIT.,$,.RADIAN.);
#20=IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-05,#21,$);
#21=IFCAXIS2PLACEMENT3D(#22,$,$);
#22=IFCCARTESIANPOINT((0.,0.,0.));
#30=IFCSITE('1YvctVUKr0kugbFTf53O9L',$,'Site',$,$,#31,$,$,.ELEMENT.,$,$,$,$,$);
#31=IFCLOCALPLACEMENT($,#21);
#36=IFCRELAGGREGATES('4YvctVUKr0kugbFTf53O9L',$,$,$,#1,(#30));
#100=IFCWALL('7YvctVUKr0kugbFTf53O9L',$,'Wall 1',$,$,#31,#110,$,$);
#110=IFCPRODUCTDEFINITIONSHAPE($,$,(#111));
#111=IFCSHAPEREPRESENTATION(#20,'Body','AdvancedBrep',(#500));
#160=IFCRELCONTAINEDINSPATIALSTRUCTURE('AYvctVUKr0kugbFTf53O9L',$,$,$,(#100),#30);
#500=IFCADVANCEDBREP(#501);
#501=IFCCLOSEDSHELL((#502));
#502=IFCADVANCEDFACE((#503),#600,.T.);
#503=IFCFACEOUTERBOUND(#505,.T.);
#505=IFCEDGELOOP((#520,#521,#522,#523));
#510=IFCCARTESIANPOINT((1000.,0.,0.));
#511=IFCCARTESIANPOINT((0.,1000.,0.));
#512=IFCCARTESIANPOINT((0.,1000.,1000.));
#513=IFCCARTESIANPOINT((1000.,0.,1000.));
#514=IFCVERTEXPOINT(#510);
#515=IFCVERTEXPOINT(#511);
#516=IFCVERTEXPOINT(#512);
#517=IFCVERTEXPOINT(#513);
#520=IFCORIENTEDEDGE(*,*,#530,.T.);
#521=IFCORIENTEDEDGE(*,*,#531,.T.);
#522=IFCORIENTEDEDGE(*,*,#532,.F.);
#523=IFCORIENTEDEDGE(*,*,#533,.F.);
#530=IFCEDGECURVE(#514,#515,#540,.T.);
#531=IFCEDGECURVE(#515,#516,#541,.T.);
#532=IFCEDGECURVE(#517,#516,#542,.T.);
#533=IFCEDGECURVE(#514,#517,#543,.T.);
#540=IFCCIRCLE(#21,1000.);
#541=IFCPOLYLINE((#511,#512));
#542=IFCCIRCLE(#544,1000.);
#543=IFCPOLYLINE((#510,#513));
#544=IFCAXIS2PLACEMENT3D(#545,$,$);
#545=IFCCARTESIANPOINT((0.,0.,1000.));
{surface}
ENDSEC;
END-ISO-10303-21;
"
    )
    .into_bytes()
}

/// 拉伸面和旋转面的曲线画在曲面自己的坐标系里，位置要一起算进去。
#[test]
fn swept_faces_of_buildings() {
    let turned = "\
#600=IFCSURFACEOFREVOLUTION(#601,#610,#612);
#601=IFCARBITRARYOPENPROFILEDEF(.CURVE.,$,#602);
#602=IFCLINE(#603,#604);
#603=IFCCARTESIANPOINT((1000.,0.,-500.));
#604=IFCVECTOR(#605,1.);
#605=IFCDIRECTION((0.,0.,1.));
#610=IFCAXIS2PLACEMENT3D(#611,$,$);
#611=IFCCARTESIANPOINT((0.,0.,500.));
#612=IFCAXIS1PLACEMENT(#22,$);";
    let drawn = "\
#600=IFCSURFACEOFLINEAREXTRUSION(#601,#610,#605,1000.);
#601=IFCARBITRARYOPENPROFILEDEF(.CURVE.,$,#602);
#602=IFCCIRCLE(#603,1000.);
#603=IFCAXIS2PLACEMENT2D(#604,$);
#604=IFCCARTESIANPOINT((-300.,0.));
#605=IFCDIRECTION((0.,0.,1.));
#610=IFCAXIS2PLACEMENT3D(#611,$,$);
#611=IFCCARTESIANPOINT((300.,0.,0.));";
    for surface in [turned, drawn] {
        let source = Source::from_vec("a.ifc", quarter(surface));
        let session = crate::registry().open(Arc::new(source)).unwrap();
        let mesh = &session.mesh().unwrap().mesh;
        assert!(mesh.notes.is_empty(), "{:?}", mesh.notes);
        let at = |i: u32| mesh.positions[i as usize].map(f64::from);
        let mut area = 0.0;
        for t in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [at(t[0]), at(t[1]), at(t[2])];
            let r = a[0].hypot(a[1]);
            assert!((r / 1000.0 - 1.0).abs() < 1e-3, "{a:?}");
            let (u, v) = (
                [0, 1, 2].map(|k| b[k] - a[k]),
                [0, 1, 2].map(|k| c[k] - a[k]),
            );
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            area += n.iter().map(|k| k * k).sum::<f64>().sqrt() / 2.0;
        }
        let want = std::f64::consts::FRAC_PI_2 * 1e6;
        assert!((area / want - 1.0).abs() < 0.01, "{area} {want}");
    }
}

/// 每个零件的体积；面的朝向或者边界错了，数就对不上。
fn volumes(m: &Model) -> Vec<f64> {
    let one = |s: &Shape| -> f64 {
        let faces: Vec<_> = s.faces.iter().map(|f| f.0.clone()).collect();
        let size =
            specular_mesh::curved::extent(faces.iter().flat_map(|f| f.loops.iter().flatten()));
        let all = faces
            .iter()
            .filter_map(|f| specular_mesh::curved::patch(f, size));
        all.map(|p| {
            let one = |t: &[u32; 3]| {
                let [a, b, c] = t.map(|i| p.at[i as usize]);
                geom::dot(a, geom::cross(b, c)) / 6.0
            };
            p.tri.iter().map(one).sum::<f64>()
        })
        .sum()
    };
    m.shapes.iter().map(one).collect()
}

#[test]
fn shapes_of_opencascade() {
    // 同样的内容，文字的和二进制的。
    for b in [
        &include_bytes!("samples/parts.brep")[..],
        include_bytes!("samples/parts.bin"),
    ] {
        same_parts(&occt::read(b).unwrap());
    }
}

fn same_parts(m: &Model) {
    assert_eq!((m.uses.len(), m.shapes.len(), m.missed), (8, 7, 0));
    let v = volumes(m);
    let pi = std::f64::consts::PI;
    let right = [
        30.0 * 20.0 * 12.0 - pi * 25.0 * 12.0,
        pi * 64.0 * 15.0,
        pi * 81.0 * 16.0 / 3.0,
        4.0 / 3.0 * pi * 729.0,
        2.0 * pi * pi * 9.0 * 9.0,
    ];
    for (i, (a, b)) in v.iter().zip(right).enumerate() {
        assert!((a - b).abs() < b * 0.01, "{i}: {a} {b}");
    }
    // 花瓣的截面：周期样条的面积在内外两圈之间。
    assert!(
        v[5] > pi * 81.0 * 8.0 && v[5] < pi * 169.0 * 8.0,
        "{}",
        v[5]
    );
    // 最后一个先转 45°，再挪开。
    let p = m.uses[7].place;
    let at = p.at([30.0, 0.0, 0.0]);
    assert!((at[0] - 130.0 - 21.2132).abs() < 1e-3 && (at[1] + 45.0 - 21.2132).abs() < 1e-3);
}

#[test]
fn documents_of_freecad() {
    let m = freecad::read(include_bytes!("samples/model.FCStd"));
    let m = m.unwrap().unwrap();
    assert_eq!(m.title.as_deref(), Some("零件样品"));
    assert_eq!(m.system.as_deref(), Some("FreeCAD 0.21"));
    let names: Vec<_> = m.uses.iter().filter_map(|u| u.name.as_deref()).collect();
    // 藏起来的和做法里的一步不画；链接的照原样再画一份。
    assert_eq!(names, ["主体", "底座", "柱子", "再放一份", "圆锥", "网格"]);
    let at = |i: usize| m.uses[i].place.at([0.0; 3]);
    assert_eq!((at(0), at(3)), ([70.0, 10.0, 0.0], [100.0, 10.0, 0.0]));
    // 圆锥在装配里：先挪 12，再转 45°，再挪 40。
    let c = at(4);
    assert!((c[0] - 8.4853).abs() < 1e-3 && (c[1] - 48.4853).abs() < 1e-3);
    assert_eq!(m.uses[2].colour.map(|c| c[3]), Some(0.5));
    assert_eq!(m.uses[0].colour, m.uses[3].colour);
    assert!(m.uses[0].colour.is_some());
    // 底座每个面有自己的颜色：上面白，孔里黑。
    let faces = &m.shapes[m.uses[1].shape].faces;
    let red = |i: usize| (faces[i].1.unwrap()[0] * 255.0).round();
    assert_eq!(
        (faces.len(), red(0), red(1), red(6)),
        (7, 250.0, 200.0, 30.0)
    );
    assert_eq!(m.notes.len(), 1);
}

/// 体积看得出缺面、翻面。
#[test]
fn solids_of_acis() {
    use acadrust::entities::acis::{SabWriter, primitives as made};
    let pi = std::f64::consts::PI;
    let all = [
        (
            made::build_box([1.0, 2.0, 3.0], 10.0, 20.0, 30.0),
            6000.0,
            6,
        ),
        (
            made::build_cylinder([5.0, 0.0, 0.0], 4.0, 10.0),
            pi * 160.0,
            3,
        ),
        (made::build_cone([0.0; 3], 6.0, 9.0), pi * 108.0, 2),
        (
            made::build_sphere([0.0, 9.0, 0.0], 5.0),
            pi * 500.0 / 3.0,
            1,
        ),
        (made::build_torus([0.0; 3], 10.0, 3.0), pi * pi * 180.0, 1),
        (made::build_pyramid([0.0; 3], 6.0, 9.0), 108.0, 5),
    ];
    for (i, (d, right, faces)) in all.into_iter().enumerate() {
        // 写成文字和二进制的都一样。
        for b in [d.to_sat_string().into_bytes(), SabWriter::write(&d)] {
            assert!(acis::sniff(&b), "{i}");
            let m = acis::read(&b).unwrap();
            assert_eq!((m.uses.len(), m.missed), (1, 0), "{i}");
            assert_eq!(m.shapes[0].faces.len(), faces, "{i}");
            let v = volumes(&m)[0];
            assert!((v - right).abs() < right * 0.01, "{i}: {v} {right}");
        }
    }
    assert!(!acis::sniff(b"100 200 300\nabc body"));
}

#[test]
fn a_whole_file_of_acis() {
    let m = acis::read(include_bytes!("samples/parts.sat")).unwrap();
    assert_eq!((m.uses.len(), m.missed), (5, 0));
    let v = volumes(&m);
    let pi = std::f64::consts::PI;
    let right = [
        30.0 * 20.0 * 12.0 - pi * 25.0 * 12.0,
        pi * 18.0 * 8.0,
        pi * 160.0,
        // 椭圆的锥台：长半轴从 6 缩到 4。
        pi * 0.5 * (216.0 - 64.0) / 0.75,
    ];
    for (i, (a, b)) in v.iter().zip(right).enumerate() {
        assert!((a - b).abs() < b * 0.01, "{i}: {a} {b}");
    }
    // 名字、整个的颜色、一个面自己的颜色。
    assert_eq!(m.uses[0].name.as_deref(), Some("Block"));
    assert_eq!(m.uses[0].colour, Some([0.2, 0.4, 0.6, 1.0]));
    let own: Vec<bool> = m.shapes[0].faces.iter().map(|f| f.1.is_some()).collect();
    assert_eq!(own, [false, true, false, false, false, false, false]);
    // 单位是英寸；转 45°、放大两倍、再挪开。
    let at = m.uses[1].place.at([1.0, 0.0, 0.0]).map(|v| v / 25.4);
    let s = 2.0_f64.sqrt();
    assert!((at[0] - 50.0 - s).abs() < 1e-9 && (at[1] - s).abs() < 1e-9);
    assert_eq!(m.shapes[4].lines.len(), 1);
}

/// 一块板，旁边画着、也用文字写着尺寸和公差。
const TOLD: &str = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_NAME('plate','',(''),(''),'','','');
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));
ENDSEC;
DATA;
#2=TRIANGULATED_FACE('',#3,4,((0.,0.,1.)),$,(),((1,2,3),(1,3,4)));
#3=COORDINATES_LIST('',4,((0.,0.,0.),(100.,0.,0.),(100.,50.,0.),(0.,50.,0.)));
#10=TESSELLATED_SHAPE_REPRESENTATION('',(#2),#90);
#20=DRAUGHTING_MODEL('',(#21),#90);
#21=DRAUGHTING_CALLOUT('Dimension.1',(#22,#23));
#22=ANNOTATION_CURVE_OCCURRENCE('',(#30),#24);
#23=TESSELLATED_ANNOTATION_OCCURRENCE('',(#30),#40);
#24=GEOMETRIC_CURVE_SET('',(#25));
#25=POLYLINE('',(#26,#27));
#26=CARTESIAN_POINT('',(0.,0.,10.));
#27=CARTESIAN_POINT('',(100.,0.,10.));
#28=CARTESIAN_POINT('',(0.,0.,30.));
#30=PRESENTATION_STYLE_ASSIGNMENT((#31));
#31=CURVE_STYLE('',#32,POSITIVE_LENGTH_MEASURE(0.1),#33);
#32=DRAUGHTING_PRE_DEFINED_CURVE_FONT('continuous');
#33=COLOUR_RGB('',1.,0.,0.);
#40=(GEOMETRIC_REPRESENTATION_ITEM()REPOSITIONED_TESSELLATED_ITEM(#41)REPRESENTATION_ITEM('')TESSELLATED_GEOMETRIC_SET((#42))TESSELLATED_ITEM());
#41=AXIS2_PLACEMENT_3D('',#28,$,$);
#42=TESSELLATED_CURVE_SET('',#43,((1,2,3)));
#43=COORDINATES_LIST('',3,((0.,0.,0.),(5.,0.,0.),(5.,5.,0.)));
#60=DIMENSIONAL_SIZE(#61,'diameter');
#61=SHAPE_ASPECT('','',#80,.T.);
#62=SHAPE_DIMENSION_REPRESENTATION('',(#63),#90);
#63=(LENGTH_MEASURE_WITH_UNIT()MEASURE_REPRESENTATION_ITEM()MEASURE_WITH_UNIT(POSITIVE_LENGTH_MEASURE(10.),#91)REPRESENTATION_ITEM('nominal value'));
#64=DIMENSIONAL_CHARACTERISTIC_REPRESENTATION(#60,#62);
#65=PLUS_MINUS_TOLERANCE(#66,#60);
#66=TOLERANCE_VALUE(#67,#68);
#67=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(-0.05),#91);
#68=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.1),#91);
#70=(GEOMETRIC_TOLERANCE('','',#71,#61)GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE((#72))GEOMETRIC_TOLERANCE_WITH_MODIFIERS((.MAXIMUM_MATERIAL_REQUIREMENT.))POSITION_TOLERANCE());
#71=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.2),#91);
#72=DATUM_SYSTEM('',$,#80,.F.,(#73,#74));
#73=DATUM_REFERENCE_COMPARTMENT('',$,#80,.F.,#75,$);
#74=DATUM_REFERENCE_COMPARTMENT('',$,#80,.F.,#76,(.MAXIMUM_MATERIAL_REQUIREMENT.));
#75=DATUM('',$,#80,.F.,'A');
#76=DATUM('',$,#80,.F.,'B');
#77=TOLERANCE_ZONE('',$,#80,.F.,(#70),#78);
#78=TOLERANCE_ZONE_FORM('cylindrical or circular');
#79=FLATNESS_TOLERANCE('','',#71,#61);
#80=PRODUCT_DEFINITION_SHAPE('','',$);
#90=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#91))REPRESENTATION_CONTEXT('',''));
#91=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
ENDSEC;
END-ISO-10303-21;
";

#[test]
fn dimensions_beside_the_part() {
    let m = super::step::read(TOLD.as_bytes()).unwrap();
    let lines: Vec<_> = m.remarks.iter().flat_map(|(s, _)| &s.lines).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].0, [[0.0, 0.0, 10.0], [100.0, 0.0, 10.0]]);
    assert_eq!(lines[1].0[2], [5.0, 5.0, 30.0]);
    assert!(lines.iter().all(|l| l.1 == Some([1.0, 0.0, 0.0, 1.0])));
    let told: Vec<&str> = m.told.iter().map(|t| &*t.1).collect();
    assert_eq!(told, ["⌀10 +0.1/−0.05 mm", "⌀0.2 mm Ⓜ  A B Ⓜ", "0.2 mm"]);
    let mesh = super::build(m).unwrap();
    assert_eq!(mesh.materials.iter().filter(|m| m.aside).count(), 1);
    assert_eq!(mesh.indices.len() / 3, 2 + 3 * 6);
    assert!((mesh.bounds.max[2] - 30.0).abs() < 0.2);
}
