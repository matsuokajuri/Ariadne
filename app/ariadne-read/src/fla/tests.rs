use super::*;
use crate::office::xml;

#[test]
fn numbers_and_edges() {
    let n = figure::number;
    assert_eq!(n("-12.5"), Some(-12.5));
    assert_eq!(n("#1.80"), Some(1.5));
    assert_eq!(n("#FFFFFE.80"), Some(-1.5));
    assert_eq!(n("#19F.2"), Some(415.125));
    assert_eq!(n("#FFFFFFFE.80"), Some(-1.5));
    assert_eq!(n("#"), None);
    use figure::Step::{Curve, Line, Move};
    assert_eq!(
        figure::steps("!0 0S2|200 0[#C8.80 100 200 200!200 200|0 -20"),
        [
            Move((0, 0)),
            Line((200, 0)),
            Curve((201, 100), (200, 200)),
            Line((0, -20)),
        ]
    );
    assert_eq!(figure::steps("!0 0|x"), [Move((0, 0))]);
}

#[test]
fn only_playing_is_understood() {
    let k = script::frame("// 停\nstop();", 0);
    assert_eq!((k.code, k.more), (vec![0x07], false));
    let k = script::frame("this.gotoAndPlay( 3 );\nvar a = 1; /* stop() */", 10);
    assert_eq!((k.code, k.more), (vec![0x81, 2, 0, 12, 0, 0x06], true));
    let k = script::frame("_root.car.gotoAndStop(\"起\")", 0);
    let mut want = vec![0x8B, 5, 0];
    want.extend(b"/car\0");
    want.extend([0x8C, 4, 0]);
    want.extend("起\0".bytes());
    want.push(0x07);
    want.extend([0x8B, 1, 0, 0]);
    assert_eq!((k.code, k.more), (want, false));
    let (acts, more) = script::button("on (release, press) {\n gotoAndPlay(2);\n}");
    assert_eq!(acts, [(0x0C, vec![0x81, 2, 0, 1, 0, 0x06])]);
    assert!(!more);
    assert!(script::button("on(release){getURL(\"http://x/\");}").1);
}

#[test]
fn easing_and_turning() {
    let e = tween::Ease::Plain(100.0);
    assert!((e.at(0.5) - 0.25).abs() < 1e-9);
    let e = tween::Ease::Custom(vec![(0.0, 0.0), (0.3, 0.3), (0.6, 0.6), (1.0, 1.0)]);
    assert!((e.at(0.4) - 0.4).abs() < 1e-3);
    let m = |t: f64, turns| {
        let a = [1.0, 0.0, 0.0, 1.0, 100.0, 0.0];
        let b = [0.0, 2.0, -2.0, 0.0, 200.0, 0.0];
        tween::between((a, (10.0, 0.0)), (b, (10.0, 0.0)), t, &[], turns, None)
    };
    let close = |a: swf::Matrix, b: swf::Matrix| {
        assert!(
            a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6),
            "{a:?} {b:?}"
        );
    };
    close(m(1.0, None), [0.0, 2.0, -2.0, 0.0, 200.0, 0.0]);
    let half = 1.5 * std::f64::consts::FRAC_1_SQRT_2;
    let c = swf::moved(m(0.5, None), (10.0, 0.0));
    assert!(
        (c.0 - 155.0).abs() < 1e-6 && (c.1 - 10.0).abs() < 1e-6,
        "{c:?}"
    );
    assert!((m(0.5, None)[0] - half).abs() < 1e-6);
    // 逆时针一圈再加上那四分之一：270 度减去两圈。
    let back = m(0.5, Some(-1));
    assert!(
        (back[0] + half).abs() < 1e-6 && (back[1] + half).abs() < 1e-6,
        "{back:?}"
    );
}

/// 一个 100×100 的方块。
fn square(color: &str, x: i32) -> String {
    let (a, b) = (x * 20, x * 20 + 2000);
    format!(
        r##"<DOMShape><fills><FillStyle index="1"><SolidColor color="{color}"/></FillStyle></fills>
        <strokes><StrokeStyle index="1"><SolidStroke scaleMode="normal" weight="2"><fill><SolidColor/></fill></SolidStroke></StrokeStyle></strokes>
        <edges><Edge fillStyle1="1" strokeStyle="1" edges="!{a} 0|{b} 0|{b} 2000|{a} 2000|{a} 0"/></edges></DOMShape>"##
    )
}

pub(crate) fn project() -> Vec<u8> {
    let pcm: Vec<u8> = (0..44100u32)
        .flat_map(|i| (((f64::from(i) * 0.06).sin() * 9000.0) as i16).to_le_bytes())
        .collect();
    // 2×2 的图片：红、绿、半透明的蓝、空的。
    let px = [255, 0, 0, 255, 255, 0, 255, 0, 129, 128, 0, 0, 0, 0, 0, 0];
    let z = swf::packed(&px);
    let mut plate = vec![3, 5, 8, 0, 2, 0, 2, 0];
    plate.extend([0, 0, 0, 0, 40, 0, 0, 0, 0, 0, 0, 0, 40, 0, 0, 0, 1, 1]);
    plate.extend((z.len() as u16).to_le_bytes());
    plate.extend(&z);
    plate.extend([0, 0]);
    let doc = format!(
        r##"<DOMDocument xmlns="http://ns.adobe.com/xfl/2008/" width="400" height="300" frameRate="12" backgroundColor="#EEF2FF" xflVersion="2.0">
<media><DOMBitmapItem name="格子.png" bitmapDataHRef="M 1 1.dat" frameRight="40" frameBottom="40"/>
<DOMSoundItem name="声.wav" soundDataHRef="M 2 1.dat" format="44kHz 16bit Mono" sampleCount="44100"/></media>
<symbols><Include href="球.xml"/><Include href="滚动.xml"/><Include href="钮&amp;#042.xml"/></symbols>
<timelines><DOMTimeline name="场景 1"><layers>
<DOMLayer name="脚本"><frames><DOMFrame index="0" duration="11" keyMode="9728" soundName="声.wav" soundSync="stream"><elements/></DOMFrame>
<DOMFrame index="11" name="尾" labelType="name" keyMode="9728"><Actionscript><script><![CDATA[stop();
trace("到了");]]></script></Actionscript><elements/></DOMFrame></frames></DOMLayer>
<DOMLayer name="字"><frames><DOMFrame index="0" duration="12" keyMode="9728"><elements>
<DOMStaticText left="2" width="180" height="30"><matrix><Matrix tx="10" ty="250"/></matrix><textRuns><DOMTextRun><characters>球在滚 roll</characters><textAttrs><DOMTextAttrs face="Arial-BoldMT" size="20" fillColor="#0033CC"/></textAttrs></DOMTextRun></textRuns></DOMStaticText>
<DOMSymbolInstance libraryItemName="钮*" symbolType="button"><matrix><Matrix tx="330" ty="250"/></matrix><Actionscript><script>on (release) {{ gotoAndPlay(1); }}</script></Actionscript></DOMSymbolInstance>
</elements></DOMFrame></frames></DOMLayer>
<DOMLayer name="罩" layerType="mask"><frames><DOMFrame index="0" duration="12" keyMode="9728"><elements>
<DOMOvalObject x="20" y="20" objectWidth="80" objectHeight="80"><fill><SolidColor color="#000000"/></fill></DOMOvalObject>
<DOMRectangleObject x="120" y="20" objectWidth="80" objectHeight="80" topLeftRadius="10" topRightRadius="10" bottomLeftRadius="10" bottomRightRadius="10"><fill><SolidColor color="#000000"/></fill></DOMRectangleObject>
</elements></DOMFrame></frames></DOMLayer>
<DOMLayer name="被罩" parentLayerIndex="2"><frames><DOMFrame index="0" duration="12" keyMode="9728"><elements>
<DOMRectangleObject x="0" y="0" objectWidth="240" objectHeight="120"><fill><LinearGradient><matrix><Matrix a="0.15" tx="120" ty="60"/></matrix><GradientEntry color="#FF8800" ratio="0"/><GradientEntry color="#8800FF" ratio="1"/></LinearGradient></fill></DOMRectangleObject>
</elements></DOMFrame></frames></DOMLayer>
<DOMLayer name="线" layerType="guide"><frames><DOMFrame index="0" duration="12" keyMode="9728"><elements><DOMShape><strokes><StrokeStyle index="1"><SolidStroke><fill><SolidColor/></fill></SolidStroke></StrokeStyle></strokes><edges><Edge strokeStyle="1" edges="!1000 4000[4000 2000 7000 4000"/></edges></DOMShape></elements></DOMFrame></frames></DOMLayer>
<DOMLayer name="滚" parentLayerIndex="4"><frames><DOMFrame index="0" duration="11" tweenType="motion" motionTweenRotate="clockwise" motionTweenRotateTimes="1" keyMode="22017"><elements>
<DOMSymbolInstance libraryItemName="滚动" symbolType="graphic" loop="loop"><matrix><Matrix tx="50" ty="200"/></matrix></DOMSymbolInstance></elements></DOMFrame>
<DOMFrame index="11" keyMode="9728"><elements><DOMSymbolInstance libraryItemName="滚动" symbolType="graphic" firstFrame="11"><matrix><Matrix tx="350" ty="200"/></matrix><color><Color alphaMultiplier="0.5"/></color></DOMSymbolInstance></elements></DOMFrame></frames></DOMLayer>
<DOMLayer name="变"><frames><DOMFrame index="0" duration="11" tweenType="shape" keyMode="17922"><elements>{a}</elements></DOMFrame><DOMFrame index="11" keyMode="9728"><elements>{b}</elements></DOMFrame></frames></DOMLayer>
<DOMLayer name="图"><frames><DOMFrame index="0" duration="12" keyMode="9728"><elements><DOMBitmapInstance libraryItemName="格子.png"><matrix><Matrix a="10" d="10" tx="300" ty="100"/></matrix></DOMBitmapInstance></elements></DOMFrame></frames></DOMLayer>
</layers></DOMTimeline></timelines></DOMDocument>"##,
        a = square("#22AA66", 260),
        b = square("#AA2266", 200),
    );
    let symbol = |name: &str, kind: &str, layers: &str| {
        format!(
            r#"<DOMSymbolItem xmlns="http://ns.adobe.com/xfl/2008/" name="{name}" symbolType="{kind}"><timeline><DOMTimeline name="{name}"><layers>{layers}</layers></DOMTimeline></timeline></DOMSymbolItem>"#
        )
    };
    let ball = symbol(
        "球",
        "graphic",
        r##"<DOMLayer name="a"><frames><DOMFrame index="0" keyMode="9728"><elements><DOMOvalObject x="-20" y="-20" objectWidth="40" objectHeight="40"><fill><RadialGradient><matrix><Matrix a="0.0244" d="0.0244" tx="-6" ty="-6"/></matrix><GradientEntry color="#FFFFFF" ratio="0"/><GradientEntry color="#CC0000" ratio="1"/></RadialGradient></fill><stroke><DashedStroke weight="3" dash1="4" dash2="4"><fill><SolidColor color="#333333"/></fill></DashedStroke></stroke></DOMOvalObject></elements></DOMFrame></frames></DOMLayer>"##,
    );
    let roll = symbol(
        "滚动",
        "graphic",
        r#"<DOMLayer name="a"><frames><DOMFrame index="0" duration="12" keyMode="9728"><elements><DOMSymbolInstance libraryItemName="球" symbolType="graphic"/></elements></DOMFrame></frames></DOMLayer>"#,
    );
    let button = symbol(
        "钮*",
        "button",
        &format!(
            r#"<DOMLayer name="a"><frames><DOMFrame index="0" keyMode="9728"><elements>{}</elements></DOMFrame><DOMFrame index="1" duration="3" keyMode="9728"><elements>{}</elements></DOMFrame></frames></DOMLayer>"#,
            square("#999999", 0).replace("2000", "600"),
            square("#FFCC00", 0).replace("2000", "600"),
        ),
    );
    specular_office::fixture::zip(&[
        ("mimetype", b"application/vnd.adobe.xfl"),
        ("DOMDocument.xml", doc.as_bytes()),
        ("LIBRARY/球.xml", ball.as_bytes()),
        ("LIBRARY/滚动.xml", roll.as_bytes()),
        ("LIBRARY/钮&#042.xml", button.as_bytes()),
        ("bin/M 1 1.dat", &plate),
        ("bin/M 2 1.dat", &pcm),
    ])
}

/// 解开的标签：编号和内容。
fn tags(d: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 2 <= d.len() {
        let h = u16::from_le_bytes([d[at], d[at + 1]]);
        at += 2;
        let mut n = usize::from(h & 63);
        if n == 63 {
            n = u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]) as usize;
            at += 4;
        }
        out.push((h >> 6, d[at..at + n].to_vec()));
        at += n;
    }
    out
}

fn body(swf: &[u8]) -> Vec<(u16, Vec<u8>)> {
    use std::io::Read;
    let mut b = Vec::new();
    flate2::read::ZlibDecoder::new(&swf[8..])
        .read_to_end(&mut b)
        .unwrap();
    let head = (5 + usize::from(b[0] >> 3) * 4).div_ceil(8) + 4;
    tags(&b[head..])
}

#[test]
fn a_project_becomes_a_movie() {
    let home = Home::Zip(Box::new(Package::open(project()).unwrap()));
    let doc = home.xml("DOMDocument.xml").unwrap();
    let (swf, lost) = stage::build(&home, &doc);
    assert_eq!(
        lost,
        Lost {
            scripts: 1,
            ..Lost::default()
        }
    );
    let t = body(&swf);
    let count = |c: u16| t.iter().filter(|t| t.0 == c).count();
    assert_eq!((count(1), count(19), count(45)), (12, 12, 1), "帧和声音");
    assert_eq!(
        (count(84), count(34), count(36), count(12), count(43)),
        (1, 1, 1, 1, 1)
    );
    // 一帧十二分之一秒，44100 赫兹，两个声道，每个采样两个字节。
    assert_eq!(t.iter().find(|t| t.0 == 19).unwrap().1.len(), 3675 * 4);
    // 除了没进过的帧，别的都有画的东西；画面里认得出第一帧。
    let s = open(&Arc::new(Source::from_vec("甲.fla", project())))
        .unwrap()
        .unwrap();
    assert_eq!(s.info().format, Format::Swf);
    assert_eq!(s.info().width * 3, s.info().height * 4);
    let told = remarks::of(&*s);
    assert_eq!(told, ["1 段脚本未运行"]);
}

#[test]
fn the_first_frame_is_drawn() {
    let s = open(&Arc::new(Source::from_vec("甲.fla", project())))
        .unwrap()
        .unwrap();
    let img = s
        .decode(
            &specular_decode::DecodeRequest::full(1),
            &specular_core::CancelToken::new(),
        )
        .unwrap();
    let img = crate::pixels::to_rgba(img, specular_core::Orientation::NORMAL).unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * img.w / 400 * img.w + x * img.w / 400) * 4) as usize;
        [img.data[i], img.data[i + 1], img.data[i + 2]]
    };
    assert_eq!(at(280, 280), [0xEE, 0xF2, 0xFF], "底色");
    assert_eq!(at(310, 50), [0x22, 0xAA, 0x66], "方块");
    assert_eq!(at(110, 60), [0xEE, 0xF2, 0xFF], "遮住的地方");
    let c = at(60, 60);
    assert!(c[0] > 0xC0 && c[2] < 0x60, "渐变 {c:?}");
}

#[test]
fn broken_ones() {
    let whole = project();
    for n in (0..whole.len()).step_by(whole.len() / 40) {
        let _ = open(&Arc::new(Source::from_vec("甲.fla", whole[..n].to_vec())));
    }
    let old = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    let e = open(&Arc::new(Source::from_vec("甲.fla", old.to_vec())));
    assert!(e.unwrap().is_err());
    // 自己套着自己的元件。
    let doc = r#"<DOMDocument width="10" height="10"><symbols><Include href="a.xml"/></symbols><timelines><DOMTimeline name="s"><layers><DOMLayer name="l"><frames><DOMFrame index="0"><elements><DOMSymbolInstance libraryItemName="a"/><DOMSymbolInstance libraryItemName="a" symbolType="graphic"/></elements></DOMFrame></frames></DOMLayer></layers></DOMTimeline></timelines></DOMDocument>"#;
    let a = r#"<DOMSymbolItem name="a"><timeline><DOMTimeline name="a"><layers><DOMLayer name="l"><frames><DOMFrame index="0"><elements><DOMSymbolInstance libraryItemName="a"/><DOMSymbolInstance libraryItemName="a" symbolType="graphic"/></elements></DOMFrame></frames></DOMLayer></layers></DOMTimeline></timeline></DOMSymbolItem>"#;
    let z = specular_office::fixture::zip(&[
        ("DOMDocument.xml", doc.as_bytes()),
        ("LIBRARY/a.xml", a.as_bytes()),
    ]);
    let _ = open(&Arc::new(Source::from_vec("甲.fla", z)));
    assert!(xml::parse(doc).is_some());
}
