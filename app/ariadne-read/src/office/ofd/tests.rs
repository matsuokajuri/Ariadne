use std::io::{Cursor, Read, Write};

use specular_core::CancelToken;
use specular_decode::page_text::{LinkTarget, PageText};

use super::*;
use crate::pixels::{self, Rgba};

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(body).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const ROOT: &str = r#"<ofd:OFD xmlns:ofd="http://www.ofdspec.org/2016" Version="1.0" DocType="OFD"><ofd:DocBody>
<ofd:DocInfo><ofd:Title>一张发票</ofd:Title><ofd:Author>某人</ofd:Author><ofd:CreationDate>2023-04-05</ofd:CreationDate></ofd:DocInfo>
<ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot><ofd:Signatures>/Doc_0/Signs/Signatures.xml</ofd:Signatures></ofd:DocBody></ofd:OFD>"#;

const DOCUMENT: &str = r#"<ofd:Document xmlns:ofd="http://www.ofdspec.org/2016"><ofd:CommonData><ofd:MaxUnitID>99</ofd:MaxUnitID>
<ofd:PageArea><ofd:PhysicalBox>0 0 100 80</ofd:PhysicalBox></ofd:PageArea><ofd:PublicRes>PublicRes.xml</ofd:PublicRes>
<ofd:DocumentRes>DocumentRes.xml</ofd:DocumentRes><ofd:TemplatePage ID="50" BaseLoc="Tpls/Tpl_0/Content.xml"/></ofd:CommonData>
<ofd:Pages><ofd:Page ID="1" BaseLoc="Pages/Page_0/Content.xml"/><ofd:Page ID="2" BaseLoc="Pages/Page_1/Content.xml"/></ofd:Pages>
<ofd:Outlines><ofd:OutlineElem Title="第一章"><ofd:Actions><ofd:Action Event="CLICK"><ofd:Goto><ofd:Dest Type="XYZ" PageID="1" Left="0" Top="0"/></ofd:Goto></ofd:Action></ofd:Actions>
<ofd:OutlineElem Title="第一节"><ofd:Actions><ofd:Action Event="CLICK"><ofd:Goto><ofd:Dest Type="XYZ" PageID="2" Left="0" Top="20"/></ofd:Goto></ofd:Action></ofd:Actions></ofd:OutlineElem></ofd:OutlineElem></ofd:Outlines>
<ofd:Annotations>Annots/Annotations.xml</ofd:Annotations><ofd:Attachments>Attachs/Attachments.xml</ofd:Attachments></ofd:Document>"#;

const RES: &str = r##"<ofd:Res xmlns:ofd="http://www.ofdspec.org/2016" BaseLoc="Res"><ofd:ColorSpaces><ofd:ColorSpace ID="4" Type="CMYK"/>
<ofd:ColorSpace ID="5" Type="RGB"><ofd:Palette><ofd:CV>1 2 3</ofd:CV><ofd:CV>#ff #80 #0</ofd:CV></ofd:Palette></ofd:ColorSpace></ofd:ColorSpaces>
<ofd:DrawParams><ofd:DrawParam ID="6" LineWidth="2"><ofd:StrokeColor Value="0 0 255"/></ofd:DrawParam><ofd:DrawParam ID="7" Relative="6"><ofd:FillColor Value="0 255 0"/></ofd:DrawParam></ofd:DrawParams>
<ofd:Fonts><ofd:Font ID="8" FontName="宋体" FamilyName="宋体"/><ofd:Font ID="9" FontName="Own"><ofd:FontFile>own.ttf</ofd:FontFile></ofd:Font></ofd:Fonts>
<ofd:MultiMedias><ofd:MultiMedia ID="10" Type="Image" Format="PNG"><ofd:MediaFile>one.png</ofd:MediaFile></ofd:MultiMedia></ofd:MultiMedias>
<ofd:CompositeGraphicUnits><ofd:CompositeGraphicUnit ID="11" Width="10" Height="10"><ofd:Content>
<ofd:PathObject ID="60" Boundary="0 0 5 10" Fill="true" Stroke="false"><ofd:FillColor Value="255 0 255"/><ofd:AbbreviatedData>M 0 0 L 5 0 L 5 10 L 0 10 C</ofd:AbbreviatedData></ofd:PathObject></ofd:Content></ofd:CompositeGraphicUnit></ofd:CompositeGraphicUnits></ofd:Res>"##;

/// 一页；`body` 是正文那一层里的东西。
fn page(more: &str, body: &str) -> String {
    format!(
        r#"<ofd:Page xmlns:ofd="http://www.ofdspec.org/2016">{more}<ofd:Content><ofd:Layer ID="70" Type="Body">{body}</ofd:Layer></ofd:Content></ofd:Page>"#
    )
}

/// 一块涂满的长方形。
fn block(at: &str, w: f64, h: f64, more: &str, fill: &str) -> String {
    format!(
        r#"<ofd:PathObject ID="71" Boundary="{at} {w} {h}" Stroke="false" Fill="true" {more}>{fill}<ofd:AbbreviatedData>M 0 0 L {w} 0 L {w} {h} L 0 {h} C</ofd:AbbreviatedData></ofd:PathObject>"#
    )
}

fn png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    let mut e = e.write_header().unwrap();
    e.write_image_data(&color.repeat((w * h) as usize)).unwrap();
    e.finish().unwrap();
    out
}

fn der(kind: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len() as u32;
    [&[kind, 0x84][..], &n.to_be_bytes(), body].concat()
}

/// 一枚章：外面套几层，里面是图片。
fn signed(kind: &str, picture: &[u8]) -> Vec<u8> {
    let small = |n: u8| der(2, &[n]);
    let own = [
        der(0x16, kind.as_bytes()),
        der(4, picture),
        small(20),
        small(20),
    ]
    .concat();
    let head = [der(0x16, b"ES"), small(1), der(0x16, b"Maker")].concat();
    let info = [der(0x30, &head), der(0x16, b"id"), der(0x30, &own)].concat();
    der(0x30, &[small(1), der(0x30, &der(0x30, &info))].concat())
}

fn open_all(files: &[(&str, &[u8])]) -> Arc<dyn Session> {
    let source = Arc::new(Source::from_vec("发票.ofd", zip(files)));
    crate::open(source).unwrap()
}

fn words(s: &dyn Session) -> Arc<PageText> {
    s.page_text(&CancelToken::new()).unwrap().unwrap()
}

fn text(s: &dyn Session) -> String {
    words(s).chars.iter().collect()
}

/// 整页画出来，按毫米取颜色；页面是 100×80。
struct Shot(Rgba);

impl Shot {
    fn of(s: &dyn Session) -> Shot {
        let r = s.decode(
            &specular_decode::DecodeRequest::full(1),
            &CancelToken::new(),
        );
        Shot(pixels::shown(s, r.unwrap()).unwrap())
    }

    fn at(&self, x: f64, y: f64) -> [u8; 3] {
        let px = (x / 100.0 * f64::from(self.0.w)) as u32;
        let py = (y / 80.0 * f64::from(self.0.h)) as u32;
        let i = (py * self.0.w + px) as usize * 4;
        [self.0.data[i], self.0.data[i + 1], self.0.data[i + 2]]
    }

    #[track_caller]
    fn is(&self, x: f64, y: f64, want: [u8; 3]) {
        let got = self.at(x, y);
        let far = got.iter().zip(want).any(|(a, b)| a.abs_diff(b) > 12);
        assert!(!far, "({x}, {y}): {got:?}，应为 {want:?}");
    }
}

#[test]
fn an_invoice_reads_like_a_pdf() {
    let fill = |v: &str| format!(r#"<ofd:FillColor Value="{v}"/>"#);
    let shade = r#"<ofd:FillColor><ofd:AxialShd StartPoint="0 0" EndPoint="10 0"><ofd:Segment Position="0"><ofd:Color Value="255 0 0"/></ofd:Segment><ofd:Segment Position="1"><ofd:Color Value="0 0 255"/></ofd:Segment></ofd:AxialShd></ofd:FillColor>"#;
    let round = r#"<ofd:FillColor><ofd:RadialShd StartPoint="5 5" EndPoint="5 5" StartRadius="0" EndRadius="5" Extend="3"><ofd:Segment><ofd:Color Value="255 255 0"/></ofd:Segment><ofd:Segment><ofd:Color Value="0 128 0"/></ofd:Segment></ofd:RadialShd></ofd:FillColor>"#;
    let tile = format!(
        r#"<ofd:FillColor><ofd:Pattern Width="2" Height="2" XStep="4" YStep="4"><ofd:CellContent>{}</ofd:CellContent></ofd:Pattern></ofd:FillColor>"#,
        block("0 0", 2.0, 2.0, "", &fill("255 0 0"))
    );
    let clip = r#"<ofd:Clips><ofd:Clip><ofd:Area><ofd:Path Boundary="0 0 5 10"><ofd:AbbreviatedData>M 0 0 L 5 0 L 5 10 L 0 10 C</ofd:AbbreviatedData></ofd:Path></ofd:Area></ofd:Clip></ofd:Clips>"#;
    let first = [
        r#"<ofd:TextObject ID="20" Boundary="5 5 60 6" Font="8" Size="5"><ofd:TextCode X="0" Y="4.5" DeltaX="g 3 6 5">电子发票</ofd:TextCode></ofd:TextObject>"#.to_owned(),
        r#"<ofd:TextObject ID="21" Boundary="5 65 90 6" Font="8" Size="4"><ofd:Actions><ofd:Action Event="CLICK"><ofd:URI URI="https://example.com/a b"/></ofd:Action></ofd:Actions><ofd:TextCode X="0" Y="4">Amount 12.50</ofd:TextCode></ofd:TextObject>"#.to_owned(),
        block("5 15", 10.0, 10.0, "", &fill("255 0 0")),
        block("20 15", 10.0, 10.0, r#"Alpha="128""#, &fill("0 0 0")),
        block("35 15", 10.0, 10.0, "", shade),
        block("50 15", 10.0, 10.0, "", round),
        block("65 15", 12.0, 12.0, "", &tile),
        block("80 15", 10.0, 10.0, "", &format!("{}{clip}", fill("0 0 255"))),
        // 引用的画法，和它又引用的。
        r#"<ofd:PathObject ID="22" Boundary="5 30 10 10" DrawParam="7" Fill="true"><ofd:AbbreviatedData>M 1 1 L 9 1 L 9 9 L 1 9 C</ofd:AbbreviatedData></ofd:PathObject>"#.to_owned(),
        block("20 30", 10.0, 10.0, "", r#"<ofd:FillColor ColorSpace="5" Index="1"/>"#),
        block("35 30", 10.0, 10.0, "", r#"<ofd:FillColor ColorSpace="4" Value="0 0 0 255"/>"#),
        r#"<ofd:ImageObject ID="23" Boundary="50 30 10 10" CTM="10 0 0 10 0 0" ResourceID="10"/>"#.to_owned(),
        r#"<ofd:CompositeObject ID="24" Boundary="65 30 20 10" CTM="2 0 0 1 0 0" ResourceID="11"/>"#.to_owned(),
        // 半圆：弧线画到右边，再合上。
        r#"<ofd:PathObject ID="25" Boundary="5 45 10 10" Fill="true" Stroke="false"><ofd:FillColor Value="0 0 0"/><ofd:AbbreviatedData>M 0 5 A 5 5 0 0 1 10 5 C</ofd:AbbreviatedData></ofd:PathObject>"#.to_owned(),
    ]
    .concat();
    let first = page(r#"<ofd:Template TemplateID="50"/>"#, &first);
    let second = page(
        "<ofd:Area><ofd:PhysicalBox>0 0 200 80</ofd:PhysicalBox></ofd:Area>",
        r#"<ofd:TextObject ID="30" Boundary="5 5 90 6" Font="9" Size="5"><ofd:CGTransform CodePosition="0" CodeCount="2" GlyphCount="1"><ofd:Glyphs>3</ofd:Glyphs></ofd:CGTransform><ofd:TextCode X="0" Y="5">fine</ofd:TextCode></ofd:TextObject>"#,
    );
    let template = page("", &block("90 70", 10.0, 10.0, "", &fill("200 200 200")));
    let note = format!(
        r#"<ofd:PageAnnot xmlns:ofd="http://www.ofdspec.org/2016"><ofd:Annot ID="40" Type="Highlight"><ofd:Appearance Boundary="20 45 10 10">{}</ofd:Appearance></ofd:Annot></ofd:PageAnnot>"#,
        block("0 0", 10.0, 10.0, "", &fill("255 255 0"))
    );
    let seal = |at: &str, more: &str| {
        format!(
            r#"<ofd:Signature xmlns:ofd="http://www.ofdspec.org/2016"><ofd:SignedInfo><ofd:StampAnnot ID="1" PageRef="1" Boundary="{at}" {more}/></ofd:SignedInfo><ofd:SignedValue>SignedValue.dat</ofd:SignedValue></ofd:Signature>"#
        )
    };
    let nested = zip(&[
        ("OFD.xml", br#"<OFD><DocBody><DocRoot>Doc_0/Document.xml</DocRoot></DocBody></OFD>"#),
        ("Doc_0/Document.xml", br#"<Document><CommonData><PageArea><PhysicalBox>0 0 20 20</PhysicalBox></PageArea></CommonData><Pages><Page ID="1" BaseLoc="Content.xml"/></Pages></Document>"#),
        ("Doc_0/Content.xml", page("", &block("0 0", 20.0, 10.0, "", &fill("0 200 200"))).as_bytes()),
    ]);
    let mut own = Vec::new();
    let packed = include_bytes!("../../../components/LiberationSans-Regular.ttf.gz");
    flate2::read::GzDecoder::new(&packed[..])
        .read_to_end(&mut own)
        .unwrap();
    let s = open_all(&[
        ("OFD.xml", ROOT.as_bytes()),
        ("Doc_0/Document.xml", DOCUMENT.as_bytes()),
        ("Doc_0/PublicRes.xml", RES.as_bytes()),
        ("Doc_0/DocumentRes.xml", b"<Res/>"),
        ("Doc_0/Res/one.png", &png(4, 4, [0, 128, 255, 255])),
        ("Doc_0/Res/own.ttf", &own),
        ("Doc_0/Tpls/Tpl_0/Content.xml", template.as_bytes()),
        ("Doc_0/Pages/Page_0/Content.xml", first.as_bytes()),
        ("Doc_0/Pages/Page_1/Content.xml", second.as_bytes()),
        ("Doc_0/Annots/Annotations.xml", br#"<Annotations><Page PageID="1"><FileLoc>Page_0/Annotation.xml</FileLoc></Page></Annotations>"#),
        ("Doc_0/Annots/Page_0/Annotation.xml", note.as_bytes()),
        ("Doc_0/Attachs/Attachments.xml", br#"<Attachments><Attachment ID="1" Name="original_invoice.xml"><FileLoc>a.xml</FileLoc></Attachment></Attachments>"#),
        ("Doc_0/Signs/Signatures.xml", br#"<Signatures><Signature ID="1" BaseLoc="/Doc_0/Signs/Sign_0/Signature.xml"/><Signature ID="2" BaseLoc="Sign_1/Signature.xml"/><Signature ID="3" BaseLoc="Sign_2/Signature.xml"/></Signatures>"#),
        ("Doc_0/Signs/Sign_0/Signature.xml", seal("35 45 10 10", r#"Clip="0 0 5 10""#).as_bytes()),
        ("Doc_0/Signs/Sign_0/SignedValue.dat", &signed("PNG", &png(8, 8, [255, 0, 0, 255]))),
        ("Doc_0/Signs/Sign_1/Signature.xml", seal("50 45 10 10", "").as_bytes()),
        ("Doc_0/Signs/Sign_1/SignedValue.dat", &signed("ofd", &nested)),
        ("Doc_0/Signs/Sign_2/Signature.xml", seal("65 45 10 10", "").as_bytes()),
        ("Doc_0/Signs/Sign_2/SignedValue.dat", b"not a seal"),
    ]);
    assert_eq!(s.page_count(), 2);
    let t = words(&*s);
    let all: String = t.chars.iter().collect();
    assert!(
        all.contains("电子发票") && all.contains("Amount 12.50"),
        "{all}"
    );
    assert!(
        matches!(&t.links[..], [l] if matches!(&l.to, LinkTarget::Web(u) if &**u == "https://example.com/a%20b")),
        "{:?}",
        t.links
    );
    // 每个字隔 6 毫米。
    let i = t.chars.iter().position(|c| *c == '电').unwrap();
    let step = f64::from(t.areas[i + 1][0] - t.areas[i][0]) * 100.0;
    assert!((step - 6.0).abs() < 0.2, "{step}");

    let p = Shot::of(&*s);
    p.is(10.0, 20.0, [255, 0, 0]);
    p.is(25.0, 20.0, [127, 127, 127]);
    p.is(40.0, 20.0, [127, 0, 127]);
    p.is(55.0, 20.0, [255, 255, 0]);
    p.is(50.6, 15.6, [0, 128, 0]);
    p.is(66.0, 16.0, [255, 0, 0]);
    p.is(68.0, 18.0, [255, 255, 255]);
    p.is(70.0, 20.0, [255, 0, 0]);
    p.is(82.0, 20.0, [0, 0, 255]);
    p.is(88.0, 20.0, [255, 255, 255]);
    p.is(10.0, 35.0, [0, 255, 0]);
    p.is(6.0, 35.0, [0, 0, 255]);
    p.is(25.0, 35.0, [255, 128, 0]);
    assert!(
        p.at(40.0, 35.0).iter().all(|v| *v < 60),
        "{:?}",
        p.at(40.0, 35.0)
    );
    p.is(55.0, 35.0, [0, 128, 255]);
    p.is(70.0, 35.0, [255, 0, 255]);
    p.is(80.0, 35.0, [255, 255, 255]);
    p.is(10.0, 47.0, [0, 0, 0]);
    p.is(10.0, 53.0, [255, 255, 255]);
    p.is(25.0, 50.0, [255, 255, 0]);
    p.is(37.0, 50.0, [255, 0, 0]);
    p.is(43.0, 50.0, [255, 255, 255]);
    p.is(55.0, 47.0, [0, 200, 200]);
    p.is(55.0, 53.0, [255, 255, 255]);
    p.is(95.0, 75.0, [200, 200, 200]);

    let c = s.contents().unwrap();
    let list: Vec<_> = c.iter().map(|e| (&*e.title, e.depth, e.page)).collect();
    assert_eq!(list, [("第一章", 0, Some(0)), ("第一节", 1, Some(1))]);
    let lacks = crate::missing(&*s, false);
    assert!(lacks.iter().any(|l| l.contains("1 个印章")), "{lacks:?}");
    assert!(
        lacks.iter().any(|l| l.contains("original_invoice.xml")),
        "{lacks:?}"
    );

    let s = s.open_page(1).unwrap();
    let (w, h) = (s.info().width, s.info().height);
    assert!((f64::from(w) / f64::from(h) - 2.5).abs() < 0.02, "{w}×{h}");
    // 合成一个字形的两个字，复制出来还是两个。
    assert!(text(&*s).contains("fine"), "{}", text(&*s));
}

#[test]
fn what_is_not_an_ofd_or_is_locked_says_so() {
    let source = |files: &[(&str, &[u8])]| Arc::new(Source::from_vec("a.ofd", zip(files)));
    assert!(open(&source(&[("a.txt", b"a")])).is_none());
    assert!(open(&Arc::new(Source::from_vec("a.ofd", b"PK nothing".to_vec()))).is_none());
    let locked = source(&[("OFD.xml", ROOT.as_bytes()), ("Encryptions.xml", b"<a/>")]);
    assert!(open(&locked).unwrap().is_err());
    // 一页也没有的。
    assert!(
        open(&source(&[("OFD.xml", ROOT.as_bytes())]))
            .unwrap()
            .is_err()
    );
}

#[test]
fn paths_and_offsets() {
    let p = draw::path("S 1 1 M 0 0 Q 1 1 2 0 B 0 0 1 1 3 3 L 4 x C");
    assert_eq!(p.elements().len(), 5);
    assert!(draw::path("A 1").elements().is_empty());
    assert_eq!(draw::numbers("1 a 2,3"), [1.0, 2.0, 3.0]);
}
