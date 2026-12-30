use std::sync::Arc;

use specular_core::{Source, fill};

use super::mix::{Mixer, Shelf};
use super::project::{self, Block};
use super::{Folder, Shape, au, later, mixed};

/// 各块录音：第 `id` 块全是 `id / 10`。
struct Even;

impl Shelf for Even {
    fn get(&mut self, b: &Block) -> Option<Vec<f32>> {
        match b {
            Block::Row(id) => Some(vec![*id as f32 / 10.0; 100]),
            _ => None,
        }
    }
}

const XML: &str = r#"<?xml version="1.0"?><!DOCTYPE project PUBLIC "-//audacityproject-1.3.0//DTD//EN" "http://audacity.sourceforge.net/xml/audacityproject-1.3.0.dtd">
<project xmlns="http://audacity.sourceforge.net/xml/" version="1.3.0" audacityversion="3.7.1" rate="100">
<tags><tag name="TITLE" value="清晨"/><tag name="ARTIST" value=""/></tags>
<wavetrack name="人声" channel="0" linked="1" mute="0" solo="0" rate="100" gain="0.5" pan="0.5">
 <waveclip offset="1" trimLeft="0.5" trimRight="0.25" name="a">
  <sequence maxsamples="262144" sampleformat="131073" numsamples="300">
   <waveblock start="0" blockid="2"/><waveblock start="100" blockid="-100"/><waveblock start="200" blockid="4"/></sequence>
  <envelope numpoints="0"/>
  <waveclip offset="0.5"><sequence numsamples="100"><waveblock start="0" blockid="9"/></sequence></waveclip>
 </waveclip></wavetrack>
<wavetrack name="人声" channel="1" linked="0" mute="0" solo="0" rate="100" gain="0.5" pan="0.5">
 <waveclip offset="1"><sequence sampleformat="131073" numsamples="100"><waveblock start="0" blockid="6"/></sequence>
  <envelope numpoints="2"><controlpoint t="0" val="1"/><controlpoint t="1" val="0.01"/></envelope></waveclip></wavetrack>
<wavetrack name="静音" mute="1" rate="100" gain="1" pan="0"><waveclip offset="0"><sequence sampleformat="131073" numsamples="100"><waveblock start="0" blockid="9"/></sequence></waveclip></wavetrack>
<labeltrack name="标签" numlabels="2"><label t="2" t1="2.5" title="副歌"/><label t="0.5" t1="0.5" title="开头"/></labeltrack>
</project>"#;

#[test]
fn a_timeline_is_mixed() {
    let mut p = project::read(XML).unwrap();
    assert_eq!((p.rate, &*p.maker, p.plain), (100.0, "3.7.1", true));
    assert_eq!(p.tags, [("TITLE".to_owned(), "清晨".to_owned())]);
    assert_eq!(p.labels[0], (0.5, 0.5, "开头".to_owned()));
    assert_eq!(p.tracks.len(), 3);
    // 剪掉的一段（片段里的片段）不算。
    assert_eq!(p.tracks[0].clips.len(), 1);
    let mut m = Mixer::new(&mut p, Box::new(Even));
    assert_eq!(m.long(), 3.75);
    assert!(m.wide());
    let mut all = vec![[0.0; 2]; 375];
    m.mix(0, &mut all);
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
    // 往右偏一半：左边减半。
    near(all[149][0], 0.0);
    near(all[151][0], 0.2 * 0.25);
    near(all[250][0], 0.0);
    near(all[310][0], 0.4 * 0.25);
    near(all[374][0], 0.4 * 0.25);
    // 音量曲线照分贝走：一半的地方是十分之一。
    near(all[100][1], 0.6 * 0.5);
    near(all[150][1], 0.06 * 0.5);
    near(all[205][1], 0.0);
    // 从中间混起，结果一样。
    let mut part = vec![[0.0; 2]; 60];
    m.mix(120, &mut part);
    for (a, b) in part.iter().zip(&all[120..]) {
        near(a[0], b[0]);
        near(a[1], b[1]);
    }
}

/// 1000 赫兹采样的一段正弦，每秒 `HUM` 下。
struct Hum;

const HUM: f64 = 50.0;

impl Shelf for Hum {
    fn get(&mut self, _: &Block) -> Option<Vec<f32>> {
        let wave = |i: u32| (f64::from(i) * HUM / 1000.0 * std::f64::consts::TAU).sin() as f32;
        Some((0..4000).map(wave).collect())
    }
}

/// 从下往上过零几次。
fn turns(all: &[[f32; 2]]) -> usize {
    let ups = all.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0);
    ups.count()
}

#[test]
fn other_rates_speeds_and_pitches() {
    for (more, long, hum) in [
        ("", 4.0, 50.0),
        (r#"clipStretchRatio="1.5""#, 6.0, 50.0),
        (r#"clipStretchRatio="0.5""#, 2.0, 50.0),
        (r#"centShift="1200""#, 4.0, 100.0),
    ] {
        for rate in [1000.0, 1600.0, 400.0] {
            let xml = format!(
                r#"<project rate="{rate}"><wavetrack rate="1000"><waveclip offset="0" {more}><sequence numsamples="4000"><waveblock start="0" blockid="1"/></sequence></waveclip></wavetrack></project>"#
            );
            let mut p = project::read(&xml).unwrap();
            let mut m = Mixer::new(&mut p, Box::new(Hum));
            assert_eq!(m.long(), long, "{more}");
            let mut all = vec![[0.0; 2]; (long * rate) as usize];
            m.mix(0, &mut all);
            let own = turns(&all) as f64 / long;
            assert!((own - hum).abs() < hum * 0.03, "{more} {rate}: {own}");
            let top = all.iter().fold(0.0f32, |a, v| a.max(v[0]));
            assert!((0.9..1.15).contains(&top), "{more} {rate}: {top}");
        }
    }
}

#[test]
fn the_binary_form() {
    for wide in [1u8, 2, 4] {
        let word = |s: &str| -> Vec<u8> {
            match wide {
                2 => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
                4 => s.chars().flat_map(|c| (c as u32).to_le_bytes()).collect(),
                _ => s.as_bytes().to_vec(),
            }
        };
        let mut dict = vec![0, wide];
        for (i, n) in ["project", "rate", "xmlns:a", "tag", "ok"]
            .iter()
            .enumerate()
        {
            let w = word(n);
            dict.push(15);
            dict.extend((i as u16).to_le_bytes());
            dict.extend((w.len() as u16).to_le_bytes());
            dict.extend(w);
        }
        let long = |w: &[u8]| [&(w.len() as i32).to_le_bytes()[..], w].concat();
        let mut doc = vec![12];
        doc.extend(long(&word("<?xml version=\"1.0\"?>")));
        doc.extend([1, 0, 0, 10, 1, 0]);
        doc.extend(44_100f64.to_le_bytes());
        doc.extend(8i32.to_le_bytes());
        doc.extend([1, 3, 0, 5, 4, 0, 1, 3, 2, 0]);
        doc.extend(long(&word("歌 & \"词\"\u{1}")));
        doc.extend([11]);
        doc.extend(long(&word("a<b")));
        doc.extend([2, 3, 0, 1, 3, 0, 7, 4, 0]);
        doc.extend((-5i64).to_le_bytes());
        doc.extend([2, 3, 0, 2, 0, 0]);
        let xml = project::text(&dict, &doc).unwrap();
        let root = crate::office::xml::parse(&xml).unwrap();
        assert_eq!(root.at("rate"), Some("44100"));
        assert_eq!(root.kids[0].at("xmlns:a").or(root.kids[0].at("a")), None);
        assert!(xml.contains("歌 &amp; &quot;词&quot;\""), "{xml}");
        assert!(
            xml.contains(">a&lt;b</tag><tag ok=\"-5\"/></project>"),
            "{xml}"
        );
        for n in 0..doc.len() {
            let _ = project::text(&dict, &doc[..n]);
        }
    }
}

/// 一个 Audacity 的 `.au`。
fn block(kind: u32, data: &[u8]) -> Vec<u8> {
    let head = [0x2e73_6e64u32, 28, u32::MAX, kind, 44_100, 1, 0];
    let mut out: Vec<u8> = head.iter().flat_map(|v| v.to_le_bytes()).collect();
    out.extend(data);
    out
}

#[test]
fn blocks_of_the_old_form() {
    let b = block(3, &[0, 0x40, 0, 0xC0, 1, 2]);
    assert_eq!(au(&b, 2).unwrap(), [0.5, -0.5]);
    let b = block(4, &[0, 0, 0x40, 0, 0, 0xC0]);
    assert_eq!(au(&b, 9).unwrap(), [0.5, -0.5]);
    let b = block(6, &0.25f32.to_le_bytes());
    assert_eq!(au(&b, 1).unwrap(), [0.25]);
    assert!(au(b"RIFF", 1).is_none());

    let dir = crate::scratch::Scratch::new().unwrap();
    let xml = r#"<?xml version="1.0"?><project projname="C:\别处\歌_data" rate="8000"><wavetrack rate="8000" gain="1.0" pan="0.0"><waveclip offset="0.0"><sequence sampleformat="131073" numsamples="6"><waveblock start="0"><simpleblockfile filename="e0000Abc.au" len="2"/></waveblock><waveblock start="2"><silentblockfile len="2"/></waveblock><waveblock start="4"><simpleblockfile filename="e0000abd.au" len="2"/></waveblock></sequence></waveclip></wavetrack></project>"#;
    let path = dir.dir.join("歌.aup");
    std::fs::write(&path, xml).unwrap();
    let source = Arc::new(Source::open(&path).unwrap());
    let Some(Err(e)) = mixed(&source) else {
        panic!("没有数据文件夹");
    };
    assert!(e.to_string().contains("歌_data"), "{e}");
    let home = dir.dir.join("歌_data/e00/d00");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("e0000abc.au"), block(3, &[0, 0x40, 0, 0xC0])).unwrap();
    let made = mixed(&source).unwrap().unwrap();
    let want = [0, 0x40, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0, 0];
    assert!(made.bytes().ends_with(&want));
}

#[test]
fn a_long_one_is_mixed_while_it_plays() {
    let shape = Shape {
        rate: 100,
        wide: true,
        deep: true,
        frames: 200_000,
    };
    let mut p = project::read(XML).unwrap();
    let mixer = Mixer::new(&mut p, Box::new(Even));
    let head = shape.head(&p);
    let whole = head.len() as u64 + shape.frames * shape.each();
    let s = later("x/清晨.aup3".as_ref(), mixer, shape, &head, whole).unwrap();
    assert_eq!(s.path(), std::path::Path::new("x/清晨.aup3"));
    let b = s.bytes();
    assert_eq!(b.len() as u64, whole);
    // 等到最后一个采样也有了。
    assert!(fill::wait(b, b.len() - 6..b.len()));
    let at = head.len() + 151 * 6;
    assert!(fill::wait(b, at..at + 6));
    let left = i32::from_le_bytes([0, b[at], b[at + 1], b[at + 2]]) >> 8;
    assert!((left as f32 / 8_388_608.0 - 0.05).abs() < 1e-4);
    let x = specular_video::extras::read_source(&s);
    let names: Vec<_> = x
        .chapters
        .iter()
        .map(|c| (c.start_us, c.name("")))
        .collect();
    assert_eq!(names, [(500_000, Some("开头")), (2_000_000, Some("副歌"))]);
    assert_eq!(x.chapters[1].end_us, Some(2_500_000));
    let tags = specular_video::sound_tags::read(b);
    assert_eq!(tags.get("title"), Some("清晨"));
}

#[test]
fn nothing_to_hear() {
    let text = |s: &str| Arc::new(Source::from_vec("a.aup", s.as_bytes().to_vec()));
    assert!(mixed(&text("<html/>")).is_none());
    assert!(mixed(&text(r#"<project rate="8000"/>"#)).unwrap().is_err());
    // 说有四十亿个采样，其实只有一百个。
    let own = r#"<project rate="8000"><wavetrack><waveclip><sequence numsamples="4294967295"><waveblock start="0"><silentblockfile len="100"/></waveblock></sequence></waveclip></wavetrack></project>"#;
    assert_eq!(project::read(own).unwrap().tracks[0].clips[0].len, 100);
    assert!(Folder(Default::default()).get(&Block::Row(1)).is_none());
}
