use std::io::Write as _;

use specular_core::CancelToken;
use specular_decode::DecodeRequest;
use specular_decode::drawing::specular_vector::{Color, Shape, Sheet, VectorScene};

use super::*;
use crate::missing;

/// 写一条流用的。
struct Pen(Vec<u8>);

impl Pen {
    fn new(version: &str) -> Pen {
        Pen(format!("({version})").into_bytes())
    }

    fn say(mut self, s: &str) -> Pen {
        self.0.extend_from_slice(s.as_bytes());
        self
    }

    fn op(mut self, c: u8, wide: &[i32]) -> Pen {
        self.0.push(c);
        self.0.extend(wide.iter().flat_map(|v| v.to_le_bytes()));
        self
    }

    fn raw(mut self, b: &[u8]) -> Pen {
        self.0.extend_from_slice(b);
        self
    }

    /// 一个字节的个数，接着相对的点。
    fn many(mut self, c: u8, p: &[(i32, i32)]) -> Pen {
        self.0.push(c);
        self.0.push(p.len() as u8);
        for (x, y) in p {
            self.0.extend(x.to_le_bytes());
            self.0.extend(y.to_le_bytes());
        }
        self
    }

    fn block(mut self, code: u16, body: &[u8]) -> Pen {
        self.0.push(b'{');
        self.0.extend((body.len() as i32 + 3).to_le_bytes());
        self.0.extend(code.to_le_bytes());
        self.0.extend_from_slice(body);
        self.0.push(b'}');
        self
    }

    fn end(self) -> Vec<u8> {
        self.say("(EndOfDWF)").0
    }
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    // 位置从整个文件的开头算起，Autodesk 的程序就是这么写的。
    let mut all = std::io::Cursor::new(b"(DWF V06.00)".to_vec());
    all.set_position(12);
    let mut z = zip::ZipWriter::new(all);
    for (n, b) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn places_counted_from_either_start() {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file("a.xml", zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(b"<a/>").unwrap();
    let after = [&b"(DWF V06.00)"[..], &z.finish().unwrap().into_inner()].concat();
    for b in [after, zip(&[("a.xml", b"<a/>")])] {
        assert_eq!(unpacked(&b).unwrap().read("a.xml").unwrap(), b"<a/>");
    }
}

fn session(name: &str, b: Vec<u8>) -> Arc<dyn Session> {
    crate::open(Arc::new(Source::from_vec(name, b))).unwrap()
}

fn scene(s: &dyn Session) -> &VectorScene {
    &s.drawing().unwrap().prepared.scene
}

fn sheet(s: &dyn Session, n: usize) -> &Sheet {
    &scene(s).sheets[n]
}

/// 纸上（毫米，左下角起）的一点是什么颜色。
fn ink(s: &dyn Session, x: f64, y: f64) -> [u8; 3] {
    let page = s.drawing().unwrap();
    let r = s
        .decode(&DecodeRequest::full(1), &CancelToken::new())
        .unwrap();
    let p = page.to_stored * Point::new(x, y);
    let at = (p.y as usize * r.width as usize + p.x as usize) * 4;
    r.planes[0].data[at..at + 3].try_into().unwrap()
}

use specular_drawpage::kurbo::Point;

const MANIFEST: &str = r#"<?xml version="1.0"?>
<dwf:Manifest xmlns:dwf="DWF-Manifest:6.0" version="1.0" objectId="A">
<dwf:Sections>
<dwf:Section type="com.autodesk.dwf.ePlotGlobal" name="global"/>
<dwf:Section type="com.autodesk.dwf.ePlot" name="p2" title="二层平面">
<dwf:Toc><dwf:Resource role="descriptor" mime="text/xml" href="p2\descriptor.xml"/>
<dwf:Resource role="2d streaming graphics" mime="application/x-w2d" href="p2\a.w2d"/></dwf:Toc>
</dwf:Section>
<dwf:Section type="com.autodesk.dwf.ePlot" name="p1" title="一层平面">
<dwf:Toc><dwf:Resource role="descriptor" mime="text/xml" href="p1\descriptor.xml"/>
<dwf:Resource role="2d streaming graphics" mime="application/x-w2d" href="p1\a.w2d"/>
<dwf:Resource role="raster overlay" mime="image/png" href="p1\logo.png"/>
<dwf:Resource role="thumbnail" mime="image/png" href="p1\small.png"/></dwf:Toc>
</dwf:Section>
<dwf:Section type="com.autodesk.dwf.eModel" name="m">
<dwf:Toc><dwf:Resource role="3d streaming graphics" mime="application/x-w3d" href="m\a.w3d"/></dwf:Toc>
</dwf:Section>
</dwf:Sections></dwf:Manifest>"#;

fn page(order: f64, more: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<ePlot:Page xmlns:ePlot="DWF-ePlot:6.0" plotOrder="{order}" name="x" version="1.2">
<ePlot:Paper show="true" units="mm" width="297" height="210" color="255 255 255"/>
<ePlot:Resources>{more}</ePlot:Resources></ePlot:Page>"#
    )
}

/// 一厘米一百个单位，左下角在纸的 (10, 10)。
const PUT: &str = "0.1 0 0 0 0 0.1 0 0 0 0 1 0 10 10 0 1";

fn graphics(dir: &str) -> String {
    format!(
        r#"<ePlot:GraphicResource role="2d streaming graphics" mime="application/x-w2d" href="{dir}\a.w2d" transform="{PUT}"/>"#
    )
}

fn png(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    let data: Vec<u8> = c.repeat((w * h) as usize);
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.write_header().unwrap().write_image_data(&data).unwrap();
    out
}

fn advanced(x: i32, y: i32, text: &str, size: (i32, i32)) -> Vec<u8> {
    let mut b = vec![0x18];
    b.extend(x.to_le_bytes());
    b.extend(y.to_le_bytes());
    b.push(b'{');
    let units: Vec<u16> = text.encode_utf16().collect();
    b.extend((units.len() as i32).to_le_bytes());
    b.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    b.push(b'}');
    // 没有上划线，第一个字有下划线。
    b.extend([1, 2, 1]);
    let corners = [(0, 0), (size.0, 0), (0, size.1), (-size.0, 0)];
    b.extend(
        corners
            .iter()
            .flat_map(|c| [c.0, c.1])
            .flat_map(i32::to_le_bytes),
    );
    // 保留的一项写在四个角后面，是空的。
    b.push(1);
    b
}

fn drawing() -> Vec<u8> {
    let font = {
        // 名字、样式、高度。
        let mut b = vec![0x06];
        b.extend(0x31u16.to_le_bytes());
        b.extend(b"'Arial'");
        b.push(1);
        b.extend(100i32.to_le_bytes());
        b
    };
    Pen::new("W2D V06.00")
        .say("(Layer 7 'Walls')")
        .raw(&[0x03, 200, 0, 0, 255])
        .op(0x17, &[20])
        // 一条横线，右边接着一条竖线：相对的坐标。
        .many(b'p', &[(0, 0), (1000, 0), (0, 1000)])
        .raw(&[0xAC, 9])
        .raw(b"F")
        .raw(&[0x03, 0, 0, 200, 255])
        // 从 (1000, 1000) 走到 (1500, 200)：填满的方块。
        .many(b'p', &[(500, -800), (400, 0), (0, 400), (-400, 0)])
        .raw(b"f(Layer 7)")
        .raw(&[0x03, 0, 0, 0, 255])
        .raw(&font)
        .raw(&advanced(-1500, 900, "平面图 A", (400, 100)))
        .end()
}

fn sample() -> Vec<u8> {
    let logo = r#"<ePlot:ImageResource role="raster overlay" mime="image/png" href="p1\logo.png" extents="250 10 290 50" transform="1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1"/>"#;
    let one = page(1.0, &format!("{}{logo}", graphics("p1")));
    let two = page(2.0, &graphics("p2"));
    let plain = Pen::new("W2D V06.00").say("L 0,0 100,100 ").end();
    let green = png(4, 4, [0, 160, 0, 255]);
    zip(&[
        ("manifest.xml", MANIFEST.as_bytes()),
        ("p1/descriptor.xml", one.as_bytes()),
        ("p1/a.w2d", &drawing()),
        ("p1/logo.png", &green),
        ("p1/small.png", &green),
        ("p2/descriptor.xml", two.as_bytes()),
        ("p2/a.w2d", &plain),
        ("m/a.w3d", b"; HSF V15.00"),
    ])
}

#[test]
fn a_set_of_sheets() {
    let s = session("a.dwf", sample());
    let all: Vec<&str> = scene(&*s).sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(all, ["一层平面", "二层平面"]);
    assert_eq!(s.page_count(), 2);
    let paper = sheet(&*s, 0).paper.unwrap();
    assert_eq!((paper.width(), paper.height()), (297.0, 210.0));
    assert_eq!(missing(&*s, false), ["1 个三维模型未显示"]);
    // 图层照名字合在一起，没有名字的有编号。
    let layers: Vec<&str> = scene(&*s).layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(layers, ["0", "Walls", "Layer 9"]);
    // 线从 (10, 10) 横着画到 (110, 10)，再竖着上去，2 毫米粗。
    assert_eq!(ink(&*s, 60.0, 10.5), [200, 0, 0]);
    assert_eq!(ink(&*s, 110.0, 60.0), [200, 0, 0]);
    assert_eq!(ink(&*s, 60.0, 60.0), [255, 255, 255]);
    // 方块的左下角在 (160, 30)。
    assert_eq!(ink(&*s, 180.0, 50.0), [0, 0, 200]);
    assert_eq!(ink(&*s, 270.0, 30.0), [0, 160, 0]);
    if let Some(at) = std::env::var_os("ARIADNE_DWF_OUT") {
        std::fs::write(at, sample()).unwrap();
    }
}

#[test]
fn text_keeps_its_place_and_width() {
    let s = session("a.dwf", sample());
    let t = sheet(&*s, 0).items.iter().find_map(|i| match &i.shape {
        Shape::Text(t) => Some(t),
        _ => None,
    });
    let t = t.unwrap();
    assert_eq!(t.plain(), "平面图 A");
    // 上一个点是 (1500, 600)：文字在 (0, 1500)。
    let at = t.transform * specular_decode::drawing::specular_vector::kurbo::Point::ZERO;
    assert!(
        (at.x - 10.0).abs() < 1e-6 && (at.y - 160.0).abs() < 1e-6,
        "{at:?}"
    );
    assert_eq!(t.fit, Some((400.0, false)));
    let p = &t.paragraphs[0].spans;
    assert_eq!(
        (p.len(), p[0].text.as_str(), p[0].underline),
        (2, "平", true)
    );
    assert!(p[0].height > 60.0 && scene(&*s).fonts[0].bold);
}

#[test]
fn single_streams_and_their_paper() {
    let b = Pen::new("DWF V00.55")
        .say("(PlotInfo show 0 in 11 8.5 0.25 0.25 10.75 8.25 0.01 0 0 0 0.01 0 1 1 1)")
        .say("(Color 255,0,0,255)(LineWeight 10)L 0,0 500,0 ")
        .say("(Text 0,100 'It\\'s (fine)' (Bounds 0,100 200,100 200,150 0,150))")
        .say("(Unknown 1 (2 'x)') 3)")
        .say("R 200,300 50 ")
        .end();
    let s = session("a.dwf", b);
    let paper = sheet(&*s, 0).paper.unwrap();
    assert!((paper.width() - 279.4).abs() < 1e-9);
    assert_eq!(sheet(&*s, 0).items.len(), 3);
    assert_eq!(ink(&*s, 25.4 * 3.0, 25.4), [255, 0, 0]);
    assert!(missing(&*s, false).is_empty(), "{:?}", missing(&*s, false));
    // 没有写完的，前面的照样看，说明缺了后面的。
    let mut cut = Pen::new("DWF V00.55").say("L 0,0 500,100 ").0;
    cut.push(b'l');
    let s = session("a.dwf", cut);
    assert_eq!(sheet(&*s, 0).items.len(), 1);
    assert_eq!(missing(&*s, false), ["文件不完整，末尾数据缺失"]);
}

#[test]
fn a_dark_ground_is_painted() {
    let b = Pen::new("DWF V00.42")
        .say("(Background 0,0,0,255)(Color 255,255,255,255)")
        .say("P 2 0,0 100,100 F P 4 10,10 40,10 40,40 10,40 ")
        .end();
    let s = session("a.dwf", b);
    let paper = sheet(&*s, 0).paper.unwrap();
    assert_eq!(
        ink(&*s, paper.width() * 0.25, paper.height() * 0.25),
        [255; 3]
    );
    assert_eq!(ink(&*s, paper.width() * 0.9, paper.height() * 0.1), [0; 3]);
}

#[test]
fn packed_parts() {
    let plain = b"L 0,0 100,0 L 0,0 100,100 L 0,0 0,100 ";
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(plain).unwrap();
    let z = z.finish().unwrap();
    let head = |code: u16| [&[b'{', 0, 0, 0, 0][..], &code.to_le_bytes()].concat();
    let b = Pen::new("DWF V00.55")
        .raw(&[head(0x11), z, b"}".to_vec()].concat())
        .say("L 5,5 6,6 ")
        .end();
    assert_eq!(sheet(&*session("a.dwf", b), 0).items.len(), 4);
    // 自己的压缩：14 个字原样，再从前面抄。
    let lz = [&[0xEE][..], b"L 0,0 100,0 L ", &[11, 0], b"\0"].concat();
    let (out, used) = squeeze::runs(&lz, 1000).unwrap();
    assert_eq!(out, b"L 0,0 100,0 L 0,0 100,0 L 0,0 10"[..31].to_vec());
    assert_eq!(used, lz.len());
    // 要用词典的说得清楚。
    let b = Pen::new("DWF V00.55")
        .raw(&[&head(0x10)[..], &[0x11, b'L', 200, 0, 0, b'}']].concat())
        .end();
    let e = crate::open(Arc::new(Source::from_vec("a.dwf", b)));
    let e = crate::explain(&e.err().unwrap());
    assert!(e.contains("词典"), "{e}");
}

#[test]
fn shapes_and_states() {
    let mut image = Vec::new();
    image.extend([2u16, 2].iter().flat_map(|v| v.to_le_bytes()));
    image.extend(
        [500i32, 500, 200, 200, 1, 12]
            .iter()
            .flat_map(|v| v.to_le_bytes()),
    );
    image.extend([255, 0, 0, 0, 255, 0, 0, 0, 255, 9, 9, 9]);
    let b = Pen::new("DWF V00.55")
        .raw(&[b'O', 0, 0, 0, 0, 0, 0, 0, 0])
        // 圆弧、椭圆、贝塞尔、带孔的面、三角形带。
        .op(0x92, &[100, 100, 50])
        .raw(&[0, 0, 0, 64])
        .op(b'e', &[100, 0, 50, 20])
        .raw(&[0, 0, 0, 0, 0, 32])
        .raw(&[b'b', 1])
        .op(b' ', &[])
        .end();
    // 贝塞尔的点不能隔着空格写：这一条是坏的，前面的还在。
    let s = session("a.dwf", b);
    assert_eq!(sheet(&*s, 0).items.len(), 2);

    let contour = {
        let mut b = vec![b'k', 2, 4, 4];
        let p = [
            (0, 0),
            (400, 0),
            (0, 400),
            (-400, 0),
            (100, -300),
            (200, 0),
            (0, 200),
            (-200, 0),
        ];
        b.extend(p.iter().flat_map(|p| [p.0, p.1]).flat_map(i32::to_le_bytes));
        b
    };
    let b = Pen::new("DWF V00.55")
        .raw(&contour)
        .raw(b"v")
        .say("L 0,0 9000,9000 ")
        .raw(b"V")
        .many(b't', &[(400, -100), (100, 0), (-100, 100), (100, 0)])
        .raw(&[b'O', 0, 0, 0, 0, 0, 0, 0, 0])
        .block(6, &image)
        .say("(Macro 9 100 (Color 0,0,255,255) L -50,0 50,0 F P 3 0,0 10,0 0,10 )")
        .say("G 9 S 200 M 2 800,100 800,300 ")
        .end();
    let s = session("a.dwf", b);
    let items = &sheet(&*s, 0).items;
    let count = |f: fn(&Shape) -> bool| items.iter().filter(|i| f(&i.shape)).count();
    // 看不见的线没有算进去；两处标记各一条线、一块面。
    assert_eq!(count(|s| matches!(s, Shape::Picture { .. })), 1);
    assert_eq!(count(|s| matches!(s, Shape::Stroke { .. })), 2);
    assert_eq!(count(|s| matches!(s, Shape::Fill { .. })), 4);
    assert!(items.iter().any(|i| i.color == Color::Rgb(0, 0, 255)));
}

#[test]
fn views_through_a_window_are_cut() {
    let mut b = Pen::new("W2D V06.00").say("(Viewport 'a' ").0;
    b.extend([b'k', 1, 4]);
    let p = [(100, 100), (100, 0), (0, 100), (-100, 0)];
    b.extend(p.iter().flat_map(|p| [p.0, p.1]).flat_map(i32::to_le_bytes));
    b.extend(b") L 0,150 1000,150 L 0,0 50,50 (Viewport) L 0,0 1000,0 (EndOfDWF)");
    let d = whip::read(&b).unwrap();
    assert_eq!(d.stop, None);
    let boxes: Vec<_> = (d.marks.iter())
        .map(|m| match &m.what {
            whip::What::Line { path, .. } => specular_drawpage::kurbo::Shape::bounding_box(path),
            _ => Rect::ZERO,
        })
        .collect();
    assert_eq!(boxes[0], Rect::new(100.0, 150.0, 200.0, 150.0));
    assert_eq!(boxes.len(), 2);
}

#[test]
fn refusals() {
    let why = |name: &str, b: Vec<u8>| {
        let e = crate::open(Arc::new(Source::from_vec(name, b)));
        crate::explain(&e.err().unwrap())
    };
    let only = MANIFEST
        .replace("2d streaming graphics", "none")
        .replace("role=\"descriptor\"", "role=\"none\"")
        .replace("raster overlay", "none");
    let b = zip(&[("manifest.xml", only.as_bytes()), ("m/a.w3d", b"x")]);
    assert!(why("a.dwf", b).contains("W3D"));
    let mut locked = sample();
    locked[18] |= 1;
    assert!(why("a.dwf", locked).contains("密码"));
    let b = Pen::new("DWF V00.55").say("(Encryption type)").end();
    assert!(why("a.dwf", b).contains("密码"));
}
