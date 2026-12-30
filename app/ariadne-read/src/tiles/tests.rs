use super::*;

/// 一张 4×2 的图：左边一块红、右边一块绿，绿的左上角是透明的。
fn atlas() -> Vec<u8> {
    let (r, g, n) = ([200, 0, 0, 255], [0, 200, 0, 255], [0, 0, 0, 0]);
    let data = [r, r, n, g, r, r, g, g].concat();
    crate::office::draw::png(&Rgba { w: 4, h: 2, data }).unwrap()
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ariadne-tiles-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("art")).unwrap();
    std::fs::write(dir.join("art/a.png"), atlas()).unwrap();
    dir
}

/// 画出来的一页，每一格（两个像素）中间是什么颜色。
fn seen(s: &Arc<dyn Session>, page: u32) -> (u32, u32, Vec<[u8; 3]>) {
    let s = s.open_page(page).unwrap();
    let own = s.decode(
        &specular_decode::DecodeRequest::full(1),
        &CancelToken::new(),
    );
    let own = crate::pixels::shown(&*s, own.unwrap()).unwrap();
    let data = own.data.as_chunks::<4>().0;
    (
        own.w,
        own.h,
        data.iter().map(|c| [c[0], c[1], c[2]]).collect(),
    )
}

const RED: [u8; 3] = [200, 0, 0];
const GREEN: [u8; 3] = [0, 200, 0];

fn at(all: &(u32, u32, Vec<[u8; 3]>), x: f64, y: f64) -> [u8; 3] {
    let (w, h) = (f64::from(all.0), f64::from(all.1));
    all.2[(y * h) as usize * all.0 as usize + (x * w) as usize]
}

#[test]
fn a_map_of_tiled() {
    let dir = folder("tmx");
    let set = r#"<tileset name="a" tilewidth="2" tileheight="2" columns="2"><image source="art/a.png" width="4" height="2"/></tileset>"#;
    std::fs::write(dir.join("a.tsx"), set).unwrap();
    // 第二格沿对角线翻、第三格左右翻。
    let flipped = (2u32 | 1 << 31).to_string();
    let map = format!(
        r##"<?xml version="1.0"?><map orientation="orthogonal" width="3" height="2" tilewidth="2" tileheight="2" backgroundcolor="#0000ff" tiledversion="1.10">
<tileset firstgid="1" source="a.tsx"/><tileset firstgid="9" source="gone.tsx"/>
<layer name="l" width="3" height="2"><data encoding="csv">1,2,{flipped},
0,0,1</data></layer><layer visible="0" width="3" height="2"><data encoding="csv">1,1,1,1,1,1</data></layer>
<objectgroup color="#ffff00"><object id="1" x="0" y="3.5" width="0.5" height="0.5"/></objectgroup></map>"##
    );
    std::fs::write(dir.join("m.tmx"), &map).unwrap();
    let open = |name: &str| {
        let source = Arc::new(Source::open(dir.join(name)).unwrap());
        crate::open(source).unwrap()
    };
    let s = open("m.tmx");
    let all = seen(&s, 0);
    let cell = |x: f64, y: f64| at(&all, x / 6.0, y / 4.0);
    assert_eq!((cell(0.5, 0.5), cell(1.5, 1.5)), (RED, RED));
    assert_eq!((cell(2.5, 0.5), cell(3.5, 0.5)), ([0, 0, 255], GREEN));
    assert_eq!((cell(4.5, 0.5), cell(5.5, 0.5)), (GREEN, [0, 0, 255]));
    assert_eq!((cell(3.5, 3.0), cell(5.0, 3.0)), ([0, 0, 255], RED));
    let told = crate::missing(&*s, false);
    assert!(told.len() == 1 && told[0].contains("gone.tsx"), "{told:?}");
    // 压缩过的 JSON，没有边的。
    let chunk = |v: [u32; 4]| {
        use base64::Engine as _;
        use std::io::Write as _;
        let b = v.map(u32::to_le_bytes);
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(b.as_flattened()).unwrap();
        base64::engine::general_purpose::STANDARD.encode(z.finish().unwrap())
    };
    let json = serde_json::json!({"type": "map", "orientation": "orthogonal", "infinite": true,
        "width": 1, "height": 1, "tilewidth": 2, "tileheight": 2, "tiledversion": "1.10",
        "tilesets": [{"firstgid": 1, "tilewidth": 2, "tileheight": 2, "columns": 2,
            "image": "art/a.png", "imagewidth": 4, "imageheight": 2}],
        "layers": [{"type": "group", "layers": [{"type": "tilelayer", "encoding": "base64",
            "compression": "zlib", "chunks": [
                {"x": -2, "y": 0, "width": 2, "height": 2, "data": chunk([1, 0, 0, 1])},
                {"x": 0, "y": 0, "width": 2, "height": 2, "data": chunk([2, 1, 0, 0])}]}]}]});
    std::fs::write(dir.join("m.tmj"), json.to_string()).unwrap();
    let s = open("m.tmj");
    let all = seen(&s, 0);
    let cell = |x: f64, y: f64| at(&all, x / 8.0, y / 4.0);
    assert_eq!((cell(1.0, 1.0), cell(3.0, 1.0)), (RED, [255; 3]));
    assert_eq!((cell(3.0, 3.0), cell(5.5, 1.5)), (RED, GREEN));
    assert_eq!((cell(7.0, 1.0), cell(7.0, 3.0)), (RED, [255; 3]));
    drop(s);
    // 翻译软件的 `.tmx` 不是地图。
    assert!(!is_tiled(
        b"<?xml version=\"1.0\"?><tmx version=\"1.4\"><body/></tmx>"
    ));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn slanted_and_shifted_cells() {
    let dir = folder("iso");
    let map = |kind: &str| {
        format!(
            r#"<map {kind} width="2" height="2" tilewidth="4" tileheight="2"><tileset firstgid="1" tilewidth="2" tileheight="2"><image source="art/a.png" width="4" height="2"/></tileset><layer width="2" height="2"><data><tile gid="1"/><tile gid="0"/><tile gid="1"/><tile/></data></layer></map>"#
        )
    };
    let open = |kind: &str| {
        let source = Arc::new(Source::from_vec(dir.join("m.tmx"), map(kind).into()));
        let own = tiled::read(&source).unwrap();
        let tiles = own.levels[0].things.iter().map(|t| match t {
            Thing::Tile(t) => (t.to[0], t.to[1]),
            Thing::Mark(_) => panic!("only tiles"),
        });
        (own.levels[0].size, tiles.collect::<Vec<_>>())
    };
    let (size, all) = open(r#"orientation="isometric""#);
    assert_eq!((size, all), ((8.0, 4.0), vec![(2.0, 0.0), (0.0, 1.0)]));
    let (size, all) = open(r#"orientation="staggered" staggeraxis="y" staggerindex="odd""#);
    assert_eq!((size, all), ((10.0, 3.0), vec![(0.0, 0.0), (2.0, 1.0)]));
    let (size, all) = open(r#"orientation="hexagonal" hexsidelength="1" staggerindex="even""#);
    assert_eq!((size, all), ((10.0, 3.5), vec![(2.0, 0.0), (0.0, 1.5)]));
    // 大小写坏了的无限地图。
    let own = r#"<map infinite="1" tilewidth="2" tileheight="2"><layer><data><chunk x="9" y="-9" width="1e308" height="-1e308"/></data></layer></map>"#;
    let source = Arc::new(Source::from_vec(dir.join("m.tmx"), own.into()));
    assert!(tiled::read(&source).is_none_or(|m| m.levels.is_empty()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn levels_of_ldtk() {
    let dir = folder("ldtk");
    let level = |name: &str, x: i32, tiles: serde_json::Value| {
        serde_json::json!({"identifier": name, "worldX": x, "worldY": 0, "worldDepth": 0,
        "pxWid": 4, "pxHei": 2, "__bgColor": "#0000FF", "layerInstances": [
            {"__type": "Entities", "__gridSize": 2, "__cWid": 2, "__cHei": 1, "__opacity": 1,
                "visible": true, "entityInstances": [], "gridTiles": [], "autoLayerTiles": []},
            {"__type": "Tiles", "__gridSize": 2, "__cWid": 2, "__cHei": 1, "__opacity": 1,
                "__pxTotalOffsetX": 0, "__pxTotalOffsetY": 0, "visible": true, "__tilesetDefUid": 7,
                "__tilesetRelPath": "art/a.png", "gridTiles": tiles, "autoLayerTiles": []},
            {"__type": "IntGrid", "__gridSize": 2, "__cWid": 2, "__cHei": 1, "__opacity": 1,
                "visible": true, "layerDefUid": 3, "intGridCsv": [0, 1], "gridTiles": [],
                "autoLayerTiles": []}]})
    };
    let v = serde_json::json!({"__header__": {"app": "LDtk"}, "jsonVersion": "1.5.3",
        "worldLayout": "Free", "defs": {
            "layers": [{"uid": 3, "intGridValues": [{"value": 1, "color": "#808080"}]}],
            "tilesets": [{"uid": 7, "tileGridSize": 2, "relPath": "art/a.png"}]},
        "levels": [
            level("One", 0, serde_json::json!([{"px": [0, 0], "src": [2, 0], "f": 1}])),
            level("Two", 4, serde_json::json!([{"px": [2, 0], "src": [0, 0], "f": 0}]))]});
    std::fs::write(dir.join("w.ldtk"), v.to_string()).unwrap();
    let s = crate::open(Arc::new(Source::open(dir.join("w.ldtk")).unwrap())).unwrap();
    assert_eq!(s.page_count(), 3);
    let titles: Vec<_> = s
        .contents()
        .unwrap()
        .iter()
        .map(|c| c.title.to_string())
        .collect();
    assert_eq!(titles[1..], ["One", "Two"]);
    let one = seen(&s, 1);
    assert_eq!(
        (at(&one, 0.1, 0.2), at(&one, 0.4, 0.2)),
        (GREEN, [0, 0, 255])
    );
    assert_eq!(at(&one, 0.8, 0.5), [128; 3]);
    let whole = seen(&s, 0);
    assert_eq!((at(&whole, 0.05, 0.2), at(&whole, 0.9, 0.5)), (GREEN, RED));
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
    let other = Arc::new(Source::from_vec("a.ldtk", b"{}".to_vec()));
    assert!(open(&other).is_err());
}
