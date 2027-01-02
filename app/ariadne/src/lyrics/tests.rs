use std::time::{Duration, Instant};

use super::paint::Painter;
use super::show::{Busy, Show};
use super::voice::Skin;
use super::*;
use crate::faces::Faces;

fn read(text: &str) -> Words {
    Words::of_text(text, "").unwrap()
}

/// 每个词，和它的时间。
fn words(l: &Line) -> Vec<(&str, f64, f64)> {
    let round = |t: f64| (t * 1000.0).round() / 1000.0;
    l.words
        .iter()
        .map(|w| (&l.text[w.range.clone()], round(w.at), round(w.end)))
        .collect()
}

#[test]
fn follows_the_song() {
    let w = read("[ti:歌]\n[00:01.00]第一句\n[00:03.00]\n[00:05.00]第二句\n");
    assert_eq!(w.lines.len(), 2);
    let s = Show::new(&w, Faces::default(), 0.0, false);
    let at = [0.9, 1.0, 4.9, 60.0].map(|t| s.at(t));
    assert_eq!(at, [None, Some(0), Some(0), Some(1)]);
    assert_eq!(s.start(1), Some(5.0));
    // 空的一行说明上一句唱到那里。
    assert_eq!((w.lines[0].end, w.is_worded()), (3.0, false));
    // 没说的照字数估计。
    assert!((w.lines[1].end - 7.24).abs() < 1e-9, "{}", w.lines[1].end);
}

#[test]
fn a_translation_sits_under_its_line() {
    let w = read("[00:01.00]Hello\n[00:02.00]World\n[00:01.00]你好\n[00:02.00]世界\n");
    let two = |w: &Words| -> Vec<(String, String)> {
        let l = w.lines.iter();
        l.map(|l| (l.text.clone(), l.more.clone())).collect()
    };
    let want = [("Hello", "你好"), ("World", "世界")].map(|(a, b)| (a.into(), b.into()));
    assert_eq!(two(&w), want);
    // 翻译也可以紧跟在后面，不写时间。
    let w = read("作词：某\n[00:01.00]Hello\n你好\n[00:02.00]World\n世界\n");
    assert_eq!(two(&w), want);
    // 有词的时间的是原文，哪怕写在后面。
    let w = read("[00:01.00]你好\n[00:01.00]<00:01.00>Hel<00:01.40>lo<00:02.00>\n");
    assert_eq!((&*w.lines[0].text, &*w.lines[0].more), ("Hello", "你好"));
}

#[test]
fn offset_brings_the_lines_earlier() {
    let w = read("[offset:500]\n[00:10.00]歌词");
    assert_eq!(w.lines[0].at, 9.5);
    let w = read("[offset:-500]\n[00:10.00]<00:10.00>歌<00:11.00>词<00:12.00>");
    assert_eq!(words(&w.lines[0]), [("歌", 10.5, 11.5), ("词", 11.5, 12.5)]);
}

#[test]
fn words_in_lrc() {
    let want = [
        ("Row ", 1.0, 1.5),
        ("your ", 1.5, 2.25),
        ("boat", 2.25, 3.0),
    ];
    let want = want.map(|(w, a, b)| (w.trim(), a, b));
    for s in [
        "[00:01.00]<00:01.00>Row <00:01.50>your <00:02.25>boat<00:03.00>",
        "[00:01.00]Row [00:01.50]your [00:02.25]boat[00:03.00]",
        "[00:01.000]<00:01.000>Row<00:01.500> <00:01.500>your<00:02.250> <00:02.250>boat<00:03.000>",
    ] {
        let w = read(s);
        assert_eq!(w.lines[0].text, "Row your boat");
        assert_eq!(words(&w.lines[0]), want, "{s}");
        assert_eq!(w.lines[0].end, 3.0);
    }
    // 整行只在最后写了一个时间，是这一行的结尾。
    let w = read("[00:01.00]Row your boat[00:03.00]\n[00:09.00]Gently");
    assert!(w.lines[0].words.is_empty() && w.lines[0].end == 3.0);
    // 一个词停了很久才有下一个，不会一直慢慢填过去。
    let w = read("[00:01.00]<00:01.00>Row <00:09.00>boat");
    assert_eq!(words(&w.lines[0])[0], ("Row", 1.0, 3.0));
}

#[test]
fn several_singers_in_lrc() {
    let w = read(
        "[00:01.00]v1: <00:01.00>Row <00:02.00>on<00:03.00>\n\
         [bg:<00:02.00>(row <00:02.50>on)<00:03.50>]\n\
         [00:04.00]v2: <00:04.00>Down<00:05.00>\n",
    );
    assert_eq!(w.lines[0].text, "Row on (row on)");
    assert_eq!((&*w.lines[0].singer, &*w.lines[1].singer), ("v1", "v2"));
    assert_eq!(w.lines[0].end, 3.5);
    assert_eq!(words(&w.lines[0])[2], ("(row", 2.0, 2.5));
}

#[test]
fn lyricsx_attachments() {
    let w = read(
        "[00:10.000]月光下\n[00:10.000][tt]<0,0><500,1><900,2><1500>\n\
         [00:10.000][tr:en]Under the moon\n[00:12.000]湖边\n",
    );
    assert_eq!(w.lines.len(), 2);
    assert_eq!(
        words(&w.lines[0]),
        [("月", 10.0, 10.5), ("光", 10.5, 10.9), ("下", 10.9, 11.5)]
    );
    assert_eq!(w.lines[0].more, "Under the moon");
}

#[test]
fn credits_from_netease() {
    let w = read(
        "{\"t\":0,\"c\":[{\"tx\":\"作词: \"},{\"tx\":\"某人\"}]}\n\
         [1000,2000](1000,500,0)湖(1500,500,0)面(2000,1000,0)上\n",
    );
    assert_eq!(w.lines[0].text, "作词: 某人");
    assert_eq!(
        words(&w.lines[1]),
        [("湖", 1.0, 1.5), ("面", 1.5, 2.0), ("上", 2.0, 3.0)]
    );
    assert_eq!(w.lines[1].end, 3.0);
}

#[test]
fn qrc_and_its_wrapping() {
    let body = "[ti:湖]\n[offset:0]\n[1000,2000]Row (1000,500)(a)(1500,500) boat(2000,1000)\n\
                [4000,1000]湖(4000,500)面(4500,500)\n";
    let want = [("Row", 1.0, 1.5), ("(a)", 1.5, 2.0), ("boat", 2.0, 3.0)];
    let w = read(body);
    assert_eq!(w.lines[0].text, "Row (a) boat");
    assert_eq!(words(&w.lines[0]), want);
    let wrapped = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<QrcInfos><LyricInfo LyricCount=\"1\">\n\
         <Lyric_1 LyricType=\"1\" LyricContent=\"{}\"/>\n</LyricInfo></QrcInfos>",
        body.replace("boat", "b&amp;t&#39;s")
    );
    let w = read(&wrapped);
    assert_eq!(w.lines.len(), 2);
    assert_eq!(words(&w.lines[0])[2], ("b&t's", 2.0, 3.0));
}

#[test]
fn krc_counts_from_the_line() {
    let json = r#"{"content":[{"language":0,"type":1,"lyricContent":[["On the lake"]]},
        {"language":0,"type":0,"lyricContent":[["hú ","shàng"]]}],"version":1}"#;
    let b64 = base64::Engine::encode(&base64::prelude::BASE64_STANDARD, json);
    let w = read(&format!(
        "[id:$00000000]\n[language:{b64}]\n[5000,1500]<0,600,0>湖<600,900,0>上\n"
    ));
    assert_eq!(words(&w.lines[0]), [("湖", 5.0, 5.6), ("上", 5.6, 6.5)]);
    assert_eq!(w.lines[0].more, "On the lake");
    assert_eq!(w.lines[0].sound, "hú shàng");
}

#[test]
fn lyricify_files() {
    let w = read(
        "[4]Row (1000,500)on(1500,500)\n[6](row )(1600,300)(on)(1900,300)\n[5]Down(3000,1000)\n",
    );
    assert_eq!(w.lines.len(), 2);
    assert_eq!(w.lines[0].text, "Row on (row )(on)");
    assert_eq!((&*w.lines[0].singer, &*w.lines[1].singer), ("v1", "v2"));
    assert_eq!(w.lines[0].at, 1.0);
    let w = read("[type:LyricifyLines]\n[1000,2500]Row on\n[3000,4000]Down\n");
    assert_eq!((w.lines[0].end, w.lines[1].end), (2.5, 4.0));
    let w = read(
        "[Lyricify Quick Export]\n[version:1.0]\n\n[lyrics: format@Lyricify Syllable, language@en]\n\
         [4]Row (1000,500)on(1500,500)\n[4]Down(3000,1000)\n\n\
         [translation: format@LRC]\n[00:01.000]划吧\n[00:03.000]向下\n\n\
         [pronunciation: format@LRC, language@romaji]\n[00:03.000]daun\n",
    );
    let l = &w.lines;
    assert_eq!(
        (&*l[0].more, &*l[1].more, &*l[1].sound),
        ("划吧", "向下", "daun")
    );
}

const APPLE: &str = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal"
  xmlns:ttm="http://www.w3.org/ns/ttml#metadata" itunes:timing="Word" xml:lang="ja">
 <head><metadata>
  <ttm:agent type="person" xml:id="v1"/><ttm:agent type="person" xml:id="v2"/>
  <iTunesMetadata xmlns="http://music.apple.com/lyric-ttml-internal">
   <translations>
    <translation type="subtitle" xml:lang="en-US"><text for="L1">The moon on the lake</text></translation>
    <translation type="subtitle" xml:lang="zh-Hans-CN"><text for="L1">湖上的月亮</text></translation>
   </translations>
   <transliterations><transliteration xml:lang="ja-Latn">
    <text for="L1"><span begin="9.5" end="10">mizuumi</span> <span begin="10" end="10.5">no</span> <span begin="10.5" end="11.5">tsuki</span></text>
   </transliteration></transliterations>
  </iTunesMetadata></metadata></head>
 <body dur="1:20.000"><div begin="9.500" end="1:12.000">
  <p begin="9.500" end="12.000" itunes:key="L1" ttm:agent="v1"><span begin="9.500" end="10.000">湖</span><span begin="10.000" end="10.500">の</span><span begin="10.500" end="11.500">月</span><span ttm:role="x-bg"> <span begin="11.000" end="12.000">(ああ)</span></span></p>
  <p begin="1:08.049" end="1:12.000" itunes:key="L2" ttm:agent="v2"><span begin="1:08.049" end="1:09.000">Row</span> <span begin="1:09.000" end="1:10.5">your</span></p>
 </div></body></tt>"#;

#[test]
fn apple_ttml() {
    let w = read(APPLE);
    let l = &w.lines;
    assert_eq!(l[0].text, "湖の月 (ああ)");
    assert_eq!(
        words(&l[0])[..3],
        [("湖", 9.5, 10.0), ("の", 10.0, 10.5), ("月", 10.5, 11.5)]
    );
    // 一个词里的几个字平分时间，括号跟着旁边的字。
    assert_eq!(
        words(&l[0])[3..],
        [("(あ", 11.0, 11.5), ("あ)", 11.5, 12.0)]
    );
    assert_eq!((l[0].end, &*l[0].singer, &*l[1].singer), (12.0, "v1", "v2"));
    assert_eq!(l[0].sound, "mizuumi no tsuki");
    assert_eq!(l[0].more, "湖上的月亮");
    assert_eq!(l[1].text, "Row your");
    assert_eq!(words(&l[1]), [("Row", 68.049, 69.0), ("your", 69.0, 70.5)]);
}

#[test]
fn other_ttml() {
    // 翻译和读音写在行里；注音写在容器里，时间在假名上。
    let w = read(
        r##"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:tts="http://www.w3.org/ns/ttml#styling">
<body><div><p begin="00:01.000" end="00:03.000"><span tts:ruby="container"><span tts:ruby="base">湖</span><span tts:ruby="textContainer"><span tts:ruby="text" begin="1.0" end="1.4">みず</span><span tts:ruby="text" begin="1.4" end="2.0">うみ</span></span></span><span begin="2.0" end="2.5">へ</span><span ttm:role="x-translation" xml:lang="zh-CN">到湖边去</span><span ttm:role="x-roman">mizuumi e</span></p></div></body></tt>"##,
    );
    let l = &w.lines[0];
    assert_eq!(
        (&*l.text, &*l.more, &*l.sound),
        ("湖へ", "到湖边去", "mizuumi e")
    );
    assert_eq!(l.ruby, [(0.."湖".len(), "みずうみ".to_owned())]);
    assert_eq!(words(l), [("湖", 1.0, 2.0), ("へ", 2.0, 2.5)]);
    // 每行的时间，不带单位的秒。
    let w =
        read(r#"<tt><body><p begin="22.914">a</p><p begin="1:08.049" dur="2s">b</p></body></tt>"#);
    assert!(w.timed && !w.is_worded());
    assert_eq!(
        (w.lines[0].at, w.lines[1].at, w.lines[1].end),
        (22.914, 68.049, 70.049)
    );
    // 名字空间漏了声明。
    let w = read(
        r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="00:00:01.000" end="00:00:03.000" foo:bar="x">Row your boat</p></div></body></tt>"#,
    );
    assert_eq!((&*w.lines[0].text, w.lines[0].at), ("Row your boat", 1.0));
}

#[test]
fn karaoke_in_subtitles() {
    let w = read(
        "[Script Info]\nScriptType: v4.00+\n\n[Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
         Comment: 0,0:00:09.00,0:00:10.00,D,,0,0,0,,说明\n\
         Dialogue: 0,0:00:01.00,0:00:03.00,D,,0,0,0,,{\\k50}Row {\\kf25\\k25}your {\\b1\\K100}boat\n\
         Dialogue: 0,0:00:01.00,0:00:03.00,CN,,0,0,0,,划着船\n\
         Dialogue: 0,0:00:01.00,0:00:03.00,D,,0,0,0,fx,{\\p1}m 0 0 l 1 1\n",
    );
    assert_eq!(w.lines.len(), 1);
    assert_eq!(
        words(&w.lines[0]),
        [("Row", 1.0, 1.5), ("your", 1.75, 2.0), ("boat", 2.0, 3.0)]
    );
    assert_eq!(w.lines[0].more, "划着船");
    let w = read(
        "WEBVTT\n\n1\n00:01.000 --> 00:03.000 align:start\n<v Ann>Row <00:00:01.500><c>your</c> <00:00:02.000><c>boat</c>\n\n\
         00:04.000 --> 00:05.000\nDown &amp; on\n",
    );
    assert_eq!(
        words(&w.lines[0]),
        [("Row", 1.0, 1.5), ("your", 1.5, 2.0), ("boat", 2.0, 3.0)]
    );
    assert_eq!(
        (&*w.lines[0].singer, &*w.lines[1].text),
        ("Ann", "Down & on")
    );
}

#[test]
fn lines_in_subtitles() {
    let w = read(
        "1\n00:00:01,000 --> 00:00:03,000\nRow your boat\n划着你的船\n\n\
         2\n00:00:04,000 --> 00:00:05,500\nGently down\nthe stream\n",
    );
    assert_eq!(
        (&*w.lines[0].text, &*w.lines[0].more),
        ("Row your boat", "划着你的船")
    );
    assert_eq!(
        (&*w.lines[1].text, w.lines[1].end),
        ("Gently down the stream", 5.5)
    );
}

#[test]
fn ultrastar_notes() {
    let w = read(
        "#TITLE:Lake\n#ARTIST:Nobody\n#BPM:300\n#GAP:1000\n\
         : 0 10 5 Row\n: 10 10 7  your\n* 20 20 7  boat\n: 40 10 7 ~\n- 60\n\
         : 80 20 3 Down\nE\n",
    );
    assert_eq!(w.lines[0].text, "Row your boat");
    // 一拍 15 ÷ 300 秒。
    assert_eq!(
        words(&w.lines[0]),
        [("Row", 1.0, 1.5), ("your", 1.5, 2.0), ("boat", 2.0, 3.5)]
    );
    assert_eq!((w.lines[1].at, w.lines[1].end), (5.0, 6.0));
}

#[test]
fn midi_words_in_gbk() {
    let raw = |s: &str| -> String {
        let (b, ..) = encoding_rs::GB18030.encode(s);
        b.iter().map(|&b| char::from(b)).collect()
    };
    let verse = |at, s: &str, marks: &[(u64, usize)]| Verse {
        at,
        text: raw(s),
        marks: marks.to_vec(),
    };
    let lines = [
        verse(0, "第一句", &[(0, 0), (400_000, 2), (800_000, 4)]),
        // 有的文件把一个字的两个字节拆在两个音节里。
        verse(
            1_500_000,
            "月亮照着我的船",
            &[(1_500_000, 0), (2_000_000, 3)],
        ),
    ];
    let w = Words::sung(&lines).unwrap();
    assert_eq!((&*w.lines[1].text, w.lines[1].at), ("月亮照着我的船", 1.5));
    assert_eq!(
        words(&w.lines[0]),
        [("第", 0.0, 0.4), ("一", 0.4, 0.8), ("句", 0.8, 1.5)]
    );
    assert_eq!(w.lines[1].words[0].range, 0..3);
    assert_eq!(Words::sung(&[]), None);
}

#[test]
fn plain_text_has_no_times() {
    let w = read("第一句\n\n第二句\n");
    assert!(!w.timed);
    let s = Show::new(&w, Faces::default(), 0.0, false);
    assert_eq!((w.lines.len(), s.at(9.0), s.start(0)), (2, None, None));
}

#[test]
fn files_beside_the_song() {
    let dir = std::env::temp_dir().join(format!("ariadne-lyrics-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let song = dir.join("歌.mp3");
    let of = || Words::of(&song, &Tags::default());
    let text = "[00:01.00]湖面上的月亮慢慢升起来了\n[00:05.00]远处的山影落在水的中央\n";
    let (gbk, ..) = encoding_rs::GB18030.encode(text);
    std::fs::write(dir.join("歌.lrc"), &gbk).unwrap();
    assert_eq!(of().unwrap().lines[1].text, "远处的山影落在水的中央");
    // 每个词都有时间的优先；加密的当作没有。
    std::fs::write(dir.join("歌.krc"), b"krc1\x18\x12\x40").unwrap();
    assert!(!of().unwrap().is_worded());
    assert!(is_sealed(&dir.join("歌.krc")) && !is_sealed(&dir.join("歌.lrc")));
    std::fs::write(dir.join("歌.yrc"), "[1000,900](1000,900,0)湖\n").unwrap();
    assert!(of().unwrap().is_worded());
    // 普通的说明不是歌词。
    let other = dir.join("曲.mp3");
    std::fs::write(dir.join("曲.txt"), "这是一段说明\n").unwrap();
    assert_eq!(Words::beside(&other), None);
    std::fs::write(dir.join("曲.txt"), "#TITLE:a\n#BPM:300\n: 0 4 1 la\nE\n").unwrap();
    assert!(Words::beside(&other).is_some_and(|w| w.is_worded()));
    assert!(is(&dir.join("曲.txt")) && is(Path::new("a.YRC")) && !is(Path::new("a.txt")));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 写坏了的文件不会让程序出错。
#[test]
fn broken_files_do_no_harm() {
    let all = [
        APPLE,
        "[00:01.00]<00:01.00>湖<00:02.00>",
        "[1000,2000]湖(1000,500)面(1500,500)",
        "[1000,2000](1000,500,0)湖(1500,500,0)面",
        "[1000,2000]<0,500,0>湖<500,500,0>面",
        "#TITLE:a\n#BPM:300\n: 0 4 1 湖\n- 5 9\n: 6 1 1 ~\nE\n",
        "[Script Info]\n[Events]\nFormat: Start, End, Text\nDialogue: 0:00:01.00,0:00:02.00,{\\k10}湖{\\kt5}面",
        "WEBVTT\n\n00:01.000 --> 00:02.000\n湖<00:01.500>面",
        "[00:10.000]月光\n[00:10.000][tt]<0,0><500,1><1500>",
    ];
    for s in all {
        for n in 0..s.len() {
            if let (Some(a), Some(b)) = (s.get(..n), s.get(n..)) {
                let _ = Words::of_text(a, "");
                let _ = Words::of_text(b, "");
                let _ = Words::of_text(&format!("{a}9{b}"), "");
            }
        }
    }
}

/// 一首自己写的歌：每个词都有时间，中间停了十秒，后面两个人一起唱。
const SONG: &str = "[00:01.00]<00:01.00>湖<00:01.50>边 <00:02.00>wind<00:03.00>
[00:04.00]<00:04.00>小<00:04.50>船<00:05.00>
[00:15.00]第三句没有词的时间
[00:19.00]<00:19.00>lantern <00:20.00>light<00:21.00>
";

fn skin() -> Skin {
    Skin {
        size: 18.0,
        weight: 600.0,
        sung: [1.0; 4],
        unsung: [1.0, 1.0, 1.0, 0.42],
        other: 0.96,
        faint: 0.3,
        blur: 1.0,
        edge: None,
        shadow: None,
        rise: 18.0 * motion::RISE,
        note: 14.0,
        notes: [[1.0; 4]; 2],
        more: true,
        sound: false,
        worded: true,
        moves: true,
    }
}

#[test]
fn long_breaks_get_their_own_row() {
    let w = read(SONG);
    let texts = |pair| {
        let s = Show::new(&w, Faces::default(), 40.0, pair);
        s.spots().map(|s| s.line.text.clone()).collect::<Vec<_>>()
    };
    let rows = [
        "湖边 wind",
        "小船",
        "",
        "第三句没有词的时间",
        "lantern light",
        "",
    ];
    assert_eq!(texts(false), rows);
    assert_eq!(texts(true)[0], "♪");
    assert_eq!(texts(true)[1..], rows);
}

/// 从 `from` 秒起，一秒画一百次，直到 `to`；返回最后一次忙不忙。
fn play(s: &mut Show, p: &mut Painter, clock: &mut Instant, from: f64, to: f64) -> Busy {
    let mut busy = Busy::Still;
    for i in 0..=((to - from) * 100.0) as u32 {
        *clock += Duration::from_millis(10);
        busy = s
            .frame(p, *clock, (from + f64::from(i) / 100.0, 1.0), false)
            .1;
    }
    busy
}

#[test]
fn the_sung_line_moves_to_its_place_and_then_rests() {
    let Some((device, queue)) = crate::gpu::soft() else {
        return;
    };
    let mut p = Painter::new(&device, &queue);
    let w = read(SONG);
    let mut s = Show::new(&w, Faces::default(), 40.0, false);
    s.measure(&skin());
    assert!(s.fit(1.5, (400.0, 300.0)));
    // 样子、大小都没变就不重排。
    s.measure(&skin());
    assert!(!s.fit(1.5, (400.0, 300.0)));
    let mut clock = Instant::now();
    let middle = |s: &Show, i: usize| {
        let spot = s.spots().nth(i).unwrap();
        s.shift() + spot.top + spot.high / 2.0
    };
    // 第一次就在该在的地方，不滚。
    play(&mut s, &mut p, &mut clock, 0.0, 0.0);
    assert!((s.shift() - 126.0).abs() < 0.5);
    assert_eq!(play(&mut s, &mut p, &mut clock, 1.0, 2.9), Busy::Sings);
    assert!((middle(&s, 0) - 126.0).abs() < 0.5);
    // 词都落定了就停下，等下一句。
    assert_eq!(play(&mut s, &mut p, &mut clock, 2.9, 3.95), Busy::Still);
    assert_eq!(s.next(3.95), Some(4.0));
    assert!(s.is_idle(clock, 3.97) && !s.is_idle(clock, 4.0));
    assert_eq!(play(&mut s, &mut p, &mut clock, 4.0, 4.1), Busy::Moves);
    assert!(middle(&s, 1) > 127.0);
    play(&mut s, &mut p, &mut clock, 4.1, 6.5);
    // 间奏也占一句，点一直在亮。
    assert_eq!(s.at(7.0), Some(2));
    assert_eq!(play(&mut s, &mut p, &mut clock, 6.5, 14.0), Busy::Sings);
    assert!((middle(&s, 2) - 126.0).abs() < 0.5);
    // 翻看别处，三秒以后回来。
    let was = s.shift();
    s.roll(clock, -40.0);
    play(&mut s, &mut p, &mut clock, 14.0, 14.5);
    assert!((was - s.shift() - 60.0).abs() < 0.5, "{}", was - s.shift());
    play(&mut s, &mut p, &mut clock, 16.0, 20.5);
    assert!((middle(&s, 4) - 126.0).abs() < 0.5);
}

#[test]
fn words_light_up_one_after_another() {
    let Some((device, queue)) = crate::gpu::soft() else {
        return;
    };
    let mut p = Painter::new(&device, &queue);
    let w = read("[00:00.00]<00:00.00>mmmm <00:02.00>mmmm<00:04.00>\n");
    for pair in [false, true] {
        let mut s = Show::new(&w, Faces::default(), 4.0, pair);
        let skin = Skin {
            moves: false,
            ..skin()
        };
        s.measure(&skin);
        s.fit(2.0, (300.0, 200.0));
        let mut clock = Instant::now();
        play(&mut s, &mut p, &mut clock, 0.0, 2.0);
        let (t, _) = s.frame(&mut p, clock, (2.0, 1.0), false);
        let t = t.unwrap();
        let Some(data) = crate::gpu::read_back(&device, &queue, &t) else {
            return;
        };
        // 唱完了第一个词：左边的全亮，右边的还是暗的，颜色都没有乘过透明度。
        let wide = t.width() as usize;
        let solid: Vec<(usize, &[u8])> = data
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, c)| c[3] > 100)
            .map(|(i, c)| (i % wide, c))
            .collect();
        let (from, to) = (
            solid.iter().map(|s| s.0).min().unwrap(),
            solid.iter().map(|s| s.0).max().unwrap(),
        );
        let part = |a: f64, b: f64| {
            let at = |k: f64| from as f64 + (to - from) as f64 * k;
            let own = solid
                .iter()
                .filter(|s| (at(a)..at(b)).contains(&(s.0 as f64)));
            own.map(|s| s.1[3]).max().unwrap()
        };
        assert_eq!(part(0.0, 0.3), 255);
        assert!((100..125).contains(&part(0.65, 1.0)), "{}", part(0.65, 1.0));
        assert!(solid.iter().all(|s| s.1[..3].iter().all(|c| *c >= 253)));
    }
}

/// 整句滚到位停下的那一刻，正亮着的词不能闪一下。
#[test]
fn the_light_does_not_flicker_when_the_line_settles() {
    let Some((device, queue)) = crate::gpu::soft() else {
        return;
    };
    let mut p = Painter::new(&device, &queue);
    let w = read("[00:00.00]<00:00.00>mm<00:00.50>\n[00:01.00]<00:01.00>mmmm<00:05.00>\n");
    for pair in [false, true] {
        let mut s = Show::new(&w, Faces::default(), 5.0, pair);
        s.measure(&skin());
        s.fit(1.0, (160.0, 120.0));
        let mut clock = Instant::now();
        play(&mut s, &mut p, &mut clock, 0.0, 1.8);
        let mut ink = |i: u32| {
            clock += Duration::from_millis(10);
            let t = 1.81 + f64::from(i) / 100.0;
            let t = s.frame(&mut p, clock, (t, 1.0), false).0.unwrap();
            let data = crate::gpu::read_back(&device, &queue, &t)?;
            Some(data.chunks_exact(4).map(|c| f64::from(c[3])).sum::<f64>())
        };
        let Some(all) = (0..180).map(&mut ink).collect::<Option<Vec<f64>>>() else {
            return;
        };
        for (i, w) in all.windows(3).enumerate() {
            let want = (w[0] + w[2]) / 2.0;
            assert!((w[1] - want).abs() < want * 0.01, "{pair} {i} {w:?}");
        }
    }
}

/// 每一行像素里最浓的有多浓。
fn rows(data: &[u8], wide: usize) -> Vec<u8> {
    let rows = data.chunks_exact(wide * 4);
    rows.map(|r| r.chunks_exact(4).map(|c| c[3]).max().unwrap_or(0))
        .collect()
}

#[test]
fn only_the_sung_line_is_sharp() {
    let Some((device, queue)) = crate::gpu::soft() else {
        return;
    };
    let mut p = Painter::new(&device, &queue);
    let w = read(
        "[00:00.00]<00:00.00>mm<00:02.00>\n[00:02.00]<00:02.00>mm<00:04.00>\n[00:04.00]<00:04.00>mm<00:09.00>\n",
    );
    let mut s = Show::new(&w, Faces::default(), 9.0, false);
    s.measure(&skin());
    s.fit(2.0, (200.0, 300.0));
    let mut clock = Instant::now();
    play(&mut s, &mut p, &mut clock, 0.0, 3.9);
    let places: Vec<(f64, f64)> = s.spots().map(|s| (s.top, s.high)).collect();
    // 每一句里，最浓的有多浓，相邻两行像素最多差多少。
    let mut look = |s: &mut Show, clock: Instant, t: f64| {
        let (texture, _) = s.frame(&mut p, clock, (t, 1.0), false);
        let texture = texture.unwrap();
        let data = crate::gpu::read_back(&device, &queue, &texture)?;
        let all = rows(&data, texture.width() as usize);
        let own = places.iter().map(|(top, high)| {
            let from = ((top + s.shift()) * 2.0) as usize;
            let own = &all[from..from + (high * 2.0) as usize];
            let jump = own.windows(2).map(|w| w[0].abs_diff(w[1])).max();
            (own.iter().copied().max().unwrap(), jump.unwrap())
        });
        Some(own.collect::<Vec<_>>())
    };
    let Some(all) = look(&mut s, clock, 3.9) else {
        return;
    };
    assert_eq!(all[1].0, 255);
    // 没唱到的是 0.42，再淡到三成是 32，模糊以后更淡。
    for i in [0, 2] {
        assert!((12..32).contains(&all[i].0) && all[i].1 < 12, "{all:?}");
    }
    // 换句的时候，正在淡出的那句和它的光不把上下两句也照清楚。
    for i in 0..30 {
        clock += Duration::from_millis(13);
        let t = 4.0 + f64::from(i) * 0.013;
        let all = look(&mut s, clock, t).unwrap();
        assert!(all[0].0 < 60 && all[0].1 < 20, "{i} {all:?}");
    }
    // 翻看的时候每句都清楚。
    s.roll(clock, 1.0);
    let mut all = Vec::new();
    for i in 0..60 {
        clock += Duration::from_millis(13);
        all = look(&mut s, clock, 4.4 + f64::from(i) * 0.013).unwrap();
    }
    assert!(all[0].1 > 50, "{all:?}");
    assert!((105..110).contains(&all[1].0) && all[1].1 > 50, "{all:?}");
}
