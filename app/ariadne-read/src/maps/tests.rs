use super::*;

fn asked(name: &str, b: &[u8]) -> Arc<dyn Session> {
    let source = Arc::new(Source::from_vec(name, b.to_vec()));
    crate::open(source).unwrap()
}

fn features(s: &Arc<dyn Session>) -> Arc<Dataset> {
    let geo = s.geo().unwrap();
    Arc::clone(&geo.features.as_ref().unwrap().dataset)
}

#[test]
fn text_of_shapes() {
    let text = "# 注\nSRID=4326;POINT (1 2)\nPOLYGON ((0 0, 4 0,\n 4 4, 0 0));LINESTRING EMPTY\nLINESTRING Z (0 0 1, 5 6 1)";
    let s = asked("a.wkt", text.as_bytes());
    let set = features(&s);
    let kinds: Vec<_> = (set.layers[0].features.iter())
        .map(|f| f.geometry.as_ref().unwrap().type_name())
        .collect();
    assert_eq!(kinds.len(), 4, "{kinds:?}");
    assert_eq!(set.crs.as_ref().unwrap().epsg, Some(4326));
    // 坐标系的定义照文字显示。
    let s = asked("a.wkt", b"GEOGCS[\"WGS 84\",DATUM[\"WGS_1984\"]]");
    assert!(s.geo().is_none());
    // 带坐标系编号的，写成十六进制。
    let mut b = vec![1u8];
    b.extend((2u32 | 0x2000_0000).to_le_bytes());
    b.extend(3857u32.to_le_bytes());
    b.extend(2u32.to_le_bytes());
    for v in [0.0f64, 0.0, 1000.0, 2000.0] {
        b.extend(v.to_le_bytes());
    }
    let hex: String = b.iter().map(|b| format!("{b:02X}")).collect();
    for own in [&b[..], hex.as_bytes()] {
        let set = features(&asked("a.wkb", own));
        assert_eq!(set.crs.as_ref().unwrap().epsg, Some(3857));
        assert_eq!(set.bounds(), Some([0.0, 0.0, 1000.0, 2000.0]));
    }
    let bad = Arc::new(Source::from_vec("a.wkb", b"\x01\x02".to_vec()));
    assert!(crate::open(bad).is_err());
}

/// 两个挨着的方块，第一个中间有个洞。
fn cover() -> String {
    let mut out = String::from("EXP  0 C:\\COVER.E00\r\nARC  2\r\n");
    let mut arc = |n: usize, line: &[[f64; 2]]| {
        out += &[n, n, 1, 1, 1, 2, line.len()]
            .map(|v| format!("{v:10}"))
            .concat();
        out += "\r\n";
        for two in line.chunks(2) {
            out += &two
                .iter()
                .flatten()
                .map(|v| format!("{v:14.7E}"))
                .collect::<String>();
            out += "\r\n";
        }
    };
    arc(1, &[[4.0, 0.0], [0.0, 0.0], [0.0, 4.0], [4.0, 4.0]]);
    arc(2, &[[4.0, 0.0], [4.0, 4.0]]);
    arc(3, &[[4.0, 0.0], [8.0, 0.0], [4.0, 4.0]]);
    arc(4, &[[1.0, 1.0], [2.0, 1.0], [2.0, 2.0], [1.0, 1.0]]);
    out += "        -1         0         0         0         0         0         0\r\n";
    out += "PAL  2\r\n";
    let mut area = |own: &[i64]| {
        out += &format!(
            "{:10}{:14.7E}{:14.7E}{:14.7E}{:14.7E}\r\n",
            own.len(),
            0.0,
            0.0,
            8.0,
            4.0
        );
        for two in own.chunks(2) {
            let own = two.iter().map(|a| format!("{a:10}{:10}{:10}", 1, 1));
            out += &own.collect::<String>();
            out += "\r\n";
        }
    };
    area(&[1, -3]);
    area(&[1, -2, 0, 4]);
    area(&[2, -3]);
    out += "        -1 0.0000000E+00 0.0000000E+00 0.0000000E+00 0.0000000E+00\r\n";
    out += "TOL  2\r\n         1         1 1.0000000E+00\r\n        -1         0 0.0000000E+00\r\n";
    out += "PRJ  2\r\nProjection    UTM\r\n~\r\nZone          50\r\n~\r\nDatum         WGS84\r\n~\r\nUnits         METERS\r\n~\r\nParameters\r\n~\r\nEOP\r\n";
    out += "IFO  2\r\n";
    out += &format!("{:32}XX{:4}{:4}{:4}{:10}\r\n", "COVER.PAT", 4, 4, 100, 3);
    let mut from = 1;
    for (i, (name, size, wide, kind)) in [
        ("AREA", 4, 12, 60),
        ("OLD", 4, 12, 60),
        ("COVER#", 4, 5, 50),
        ("NAME", 70, 70, 20),
        ("CODE", 4, 4, 30),
    ]
    .into_iter()
    .enumerate()
    {
        let turn = if name == "OLD" { -1 } else { i as i32 + 1 };
        out += &format!(
            "{name:16}{size:3}-1{from:4}4-1{wide:4}{:2}{kind:3}-1  -1  -1-1{:16}{turn:4}-\r\n",
            -1, ""
        );
        from += size;
    }
    for (area, name) in [(-24.0, ""), (15.5, "West"), (8.0, "East")] {
        let row = format!("{area:14.7E}{:11}{name:70}{:4}", 7, 42);
        for l in row.as_bytes().chunks(80) {
            out += std::str::from_utf8(l).unwrap().trim_end();
            out += "\r\n";
        }
    }
    out + "EOI\r\nEOS\r\n"
}

#[test]
fn a_cover_of_arcs() {
    let text = cover();
    let s = asked("COVER.E00", text.as_bytes());
    let set = features(&s);
    assert_eq!(set.layers.len(), 2);
    let l = &set.layers[0];
    assert_eq!(l.features.len(), 2);
    let Some(Geometry::Polygon(rings)) = &l.features[0].geometry else {
        panic!()
    };
    assert_eq!(rings.len(), 2);
    assert_eq!(rings[0].first(), rings[0].last());
    assert_eq!(rings[1][1], [2.0, 1.0]);
    let own = l.attributes(0);
    let own: Vec<_> = own.iter().map(|(k, v)| (&**k, v.text())).collect();
    assert_eq!(own[0].1, "15.5");
    assert_eq!(own[2], ("NAME", "West".to_owned()));
    assert_eq!((own[1].1.as_str(), own[3].1.as_str()), ("7", "42"));
    assert_eq!(set.layers[1].features.len(), 4);
    assert_eq!(set.crs.as_ref().unwrap().epsg, Some(32650));
    assert!(crate::missing(&*s, false).is_empty());
    // 断在半路的照样看得到前面的。
    let s = asked("COVER.E00", &text.as_bytes()[..text.len() / 2]);
    assert_eq!(crate::missing(&*s, false).len(), 1);
    let packed = Arc::new(Source::from_vec("a.e00", b"EXP  1 x\n".to_vec()));
    assert!(crate::open(packed).is_err());
}

#[test]
fn a_grid_of_cells() {
    let mut text = String::from("EXP  0 G.E00\nGRD  2\n");
    text += &format!("{:10}{:10} 2{:21.14E}\n", 7, 2, -9999.0);
    for two in [[10.0, 10.0], [100.0, 200.0], [170.0, 220.0]] {
        text += &two.map(|v| format!("{v:21.14E}")).concat();
        text += "\n";
    }
    for row in 0..2 {
        let own: Vec<String> = (0..7)
            .map(|i| format!("{:14.7E}", -f64::from(row * 7 + i)))
            .collect();
        for l in own.chunks(5) {
            text += &l.concat();
            text += "\n";
        }
    }
    text += "EOG\nEOS\n";
    let s = asked("g.e00", text.as_bytes());
    let info = s.info();
    assert_eq!((info.width, info.height), (7, 2));
}

#[test]
fn packets_of_cesium() {
    let text = r#"[{"id":"document","name":"航线","version":"1.0"},
{"id":"p","name":"站","description":"<b>第一</b> 站","position":{"cartographicDegrees":[116.0,40.0,0]},"point":{"color":{"rgba":[255,0,0,255]},"pixelSize":8}},
{"id":"l","polyline":{"positions":{"cartesian":[6378137.0,0,0,0,6378137.0,0]},"width":3,"material":{"solidColor":{"color":{"rgba":[0,255,0,128]}}}}},
{"id":"g","polygon":{"positions":{"cartographicDegrees":[0,0,0,10,0,0,10,10,0]},"holes":{"cartographicDegrees":[[2,1,0,4,1,0,4,2,0]]}}},
{"id":"m","position":{"epoch":"2020-01-01T00:00:00Z","cartographicDegrees":[0,1,1,0,60,2,2,0]},"path":{}},
{"id":"none","position":{"reference":"p#position"}}]"#;
    let s = asked("a.czml", text.as_bytes());
    let set = features(&s);
    let l = &set.layers[0];
    assert_eq!((&*l.name, l.features.len()), ("航线", 5));
    assert_eq!(l.attributes(0)[2].1.text(), "第一 站");
    let Some(Geometry::LineString(own)) = &l.features[1].geometry else {
        panic!()
    };
    assert!((own[1][0] - 90.0).abs() < 1e-9 && own[1][1].abs() < 1e-9);
    assert_eq!(set.styles["1"].stroke, Some([0, 255, 0, 128]));
    let Some(Geometry::Polygon(own)) = &l.features[2].geometry else {
        panic!()
    };
    assert_eq!(own.len(), 2);
    assert!(matches!(&l.features[3].geometry, Some(Geometry::LineString(l)) if l.len() == 2));
    let told = crate::missing(&*s, false);
    assert_eq!(told.len(), 1, "{told:?}");
}

#[test]
fn a_project_with_its_data() {
    let dir = std::env::temp_dir().join(format!("ariadne-qgis-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("数据")).unwrap();
    let json = |crs: &str, body: &str| {
        format!(r#"{{"type":"FeatureCollection",{crs}"features":[{body}]}}"#)
    };
    let spot = |x: f64, y: f64, kind: &str| {
        format!(
            r#"{{"type":"Feature","properties":{{"类":"{kind}"}},"geometry":{{"type":"Point","coordinates":[{x},{y}]}}}}"#
        )
    };
    let body = [
        spot(1.0, 1.0, "甲"),
        spot(2.0, 2.0, "乙"),
        spot(3.0, 3.0, "丙"),
    ]
    .join(",");
    std::fs::write(dir.join("数据/点.geojson"), json("", &body)).unwrap();
    let web = r#""crs":{"type":"name","properties":{"name":"EPSG:3857"}},"#;
    std::fs::write(
        dir.join("web.geojson"),
        json(web, &spot(111_319.490_793, 0.0, "甲")),
    )
    .unwrap();
    let mark = |n: usize, c: &str| {
        format!(
            r#"<symbol name="{n}" type="marker" alpha="0.5"><layer class="SimpleMarker" enabled="1"><Option type="Map"><Option name="color" value="{c}"/><Option name="size" value="2"/><Option name="size_unit" value="Pixel"/></Option></layer></symbol>"#
        )
    };
    let map = |id: &str, from: &str, kind: &str, by: &str, look: &str| {
        format!(
            r#"<maplayer type="{kind}"><id>{id}</id><datasource>{from}</datasource><layername>{id}层</layername><provider>{by}</provider>{look}</maplayer>"#
        )
    };
    let kinds = format!(
        r#"<renderer-v2 type="categorizedSymbol" attr="类"><categories><category value="甲" symbol="0"/><category value="乙" symbol="1" render="false"/><category value="" symbol="1"/></categories><symbols>{}{}</symbols></renderer-v2>"#,
        mark(0, "255,0,0,255"),
        mark(1, "0,0,255,255,rgb:0,0,1,1")
    );
    let text = format!(
        r#"<!DOCTYPE qgis PUBLIC 'http://mrcc.com/qgis.dtd' 'SYSTEM'>
<qgis version="3.34.1-Prizren" projectname=""><title>城市</title>
<projectCrs><spatialrefsys><authid>EPSG:4326</authid></spatialrefsys></projectCrs>
<layer-tree-group><layer-tree-layer id="a" checked="Qt::Checked"/><layer-tree-group checked="Qt::Unchecked"><layer-tree-layer id="b" checked="Qt::Checked"/></layer-tree-group>
<layer-tree-layer id="c"/><layer-tree-layer id="d"/><layer-tree-layer id="e"/><layer-tree-layer id="f"/></layer-tree-group>
<projectlayers>{}{}{}{}{}{}</projectlayers></qgis>"#,
        map("a", "./数据/点.geojson|layerid=0", "vector", "ogr", &kinds),
        map("b", "./web.geojson", "vector", "ogr", ""),
        map("c", "./没有.shp", "vector", "ogr", ""),
        map("d", "url=https://x/wfs", "vector", "WFS", ""),
        map("e", "type=xyz", "raster", "wms", ""),
        map("f", "\\\\server\\share\\a.shp", "vector", "ogr", ""),
    );
    let zip = specular_office::fixture::zip(&[("城市.qgs", text.as_bytes())]);
    std::fs::write(dir.join("城市.qgs"), &text).unwrap();
    std::fs::write(dir.join("城市.qgz"), zip).unwrap();
    for name in ["城市.qgs", "城市.qgz"] {
        let source = Arc::new(Source::open(dir.join(name)).unwrap());
        let s = crate::open(source).unwrap();
        let set = features(&s);
        // 下面的先画；关着的组里的也关着。
        let names: Vec<_> = set.layers.iter().map(|l| (&*l.name, l.hidden)).collect();
        assert_eq!(names, [("b层", true), ("a层", false)]);
        let Some(Geometry::Point(p)) = set.layers[0].features[0].geometry else {
            panic!()
        };
        assert!((p[0] - 1.0).abs() < 1e-6 && p[1].abs() < 1e-6);
        // 乙不显示，丙是“其他”。
        let own: Vec<_> = (set.layers[1].features.iter())
            .map(|f| set.styles[f.id.as_ref().unwrap()].marker.unwrap())
            .collect();
        assert_eq!(own, [[255, 0, 0, 128], [0, 0, 255, 128]]);
        let told = crate::missing(&*s, false);
        assert_eq!(told.len(), 3, "{told:?}");
        assert!(told[0].contains("c层") && told[1].contains("f层") && told[2].contains("e层"));
    }
    let _ = std::fs::remove_dir_all(dir);
}
