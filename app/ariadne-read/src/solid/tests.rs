//! IFC 建筑模型里的精确曲面，从文件一直走到三角形。

use std::sync::Arc;

use specular_core::Source;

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
