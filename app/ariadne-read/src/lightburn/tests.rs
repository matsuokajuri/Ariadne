use super::*;

const PROJECT: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.7.00" FormatVersion="1" MaterialHeight="0" MirrorX="False" MirrorY="False">
<CutSetting type="Cut"><index Value="0"/><name Value="外框"/><maxPower Value="20.5"/><speed Value="10"/><numPasses Value="2"/></CutSetting>
<CutSetting type="Scan"><index Value="1"/><name Value=""/><speed Value="200"/></CutSetting>
<Shape Type="Rect" CutIndex="0" W="100" H="50" Cr="0"><XForm>1 0 0 1 50 25</XForm></Shape>
<Shape Type="Group"><XForm>1 0 0 1 10 0</XForm><Children>
<Shape Type="Ellipse" CutIndex="1" Rx="5" Ry="5"><XForm>1 0 0 1 10 40</XForm></Shape>
<Shape Type="Path" CutIndex="1" VertID="7" PrimID="7"><XForm>1 0 0 1 0 0</XForm></Shape></Children></Shape>
<Shape Type="Path" CutIndex="0" VertID="7" PrimID="7"><XForm>2 0 0 2 0 0</XForm><VertList>V0 0c0x1c1x1V4 0c0x4c0y2c1x1V4e0 4c0x1c1x5c1y3</VertList><PrimList>L0 1B1 2L2 0</PrimList></Shape>
<Shape Type="Path" CutIndex="0"><XForm>1 0 0 1 0 0</XForm><V vx="1" vy="1"/><V vx="2" vy="1"/><P T="L" p0="0" p1="1"/></Shape>
<Shape Type="Text" CutIndex="0" Str="A &lt;b" Font="Arial,-1,100,5,50,0,0,0,0,0" H="7"><XForm>1 0 0 1 60 10</XForm></Shape>
<Shape Type="QrCode" CutIndex="0"/>
</LightBurnProject>"##;

#[test]
fn drawn() {
    let (svg, facts, told) = draw(&parse(PROJECT).unwrap());
    // 100 × 50，外面留 2%；y 翻过来了。
    assert!(
        svg.contains("viewBox=\"-2.000 -52.000 104.000 54.000\""),
        "{svg}"
    );
    // 圆和三角合成一条，按奇偶填。
    assert_eq!(svg.matches("fill-rule=\"evenodd\"").count(), 1);
    assert!(svg.contains("M10.0000 0.0000L14.0000 0.0000C14.0000 -2.0000 15.0000 -3.0000 14.0000 -4.0000L10.0000 0.0000Z"), "{svg}");
    assert!(
        svg.contains("M0.0000 0.0000L8.0000 0.0000C8.0000 -4.0000 10.0000 -6.0000 8.0000 -8.0000")
    );
    assert!(svg.contains("M1.0000 -1.0000L2.0000 -1.0000\""));
    assert!(
        svg.contains("matrix(1 0 0 1 60 -10)") && svg.contains(">A &lt;b</text>"),
        "{svg}"
    );
    assert_eq!(told.len(), 1);
    assert_eq!(
        facts.rows[1].1,
        "外框 · 10 mm/s · 20.5% · × 2\nC01 · 200 mm/s"
    );
    let turned = PROJECT.replace("MirrorY=\"False\"", "MirrorY=\"True\"");
    assert!(
        draw(&parse(&turned).unwrap())
            .0
            .contains("viewBox=\"-2.000 -2.000")
    );
}

#[test]
fn shorthand() {
    let v = path::verts("V1 2V-3 4.5e0V6 7");
    assert_eq!(v.len(), 3);
    assert_eq!(path::prims("LineClosed", 3).len(), 3);
    assert_eq!(path::prims("LineOpen", 3).len(), 2);
    assert_eq!(path::prims("L0 1B1", 3).len(), 1);
    let file = |s: &str| Arc::new(Source::from_vec("a.lbrn2", s.as_bytes().to_vec()));
    assert!(open(&file(PROJECT)).unwrap().is_ok());
    assert!(open(&file(&PROJECT[..900])).unwrap().is_err());
    assert!(open(&file("<LightBurnProject/>")).unwrap().is_err());
    assert!(open(&file("text")).is_none());
}
