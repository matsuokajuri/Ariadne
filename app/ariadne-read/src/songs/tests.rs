use specular_office::fixture::zip;

use super::*;

/// 打得开，而且写成 MIDI 之后是这些音：第几拍（千分之一）、几拍长、哪个键、唱的字。
fn sings(ext: &str, b: &[u8], notes: &[(i64, i64, i64, &str)]) -> Tune {
    let t = sung::read(b).or_else(|| ring::read(b)).expect(ext);
    let got: Vec<_> = t
        .voices
        .iter()
        .flat_map(|v| &v.1)
        .map(|n| {
            (
                (n.at * 1e3).round() as i64,
                (n.long * 1e3).round() as i64,
                n.key,
                &*n.word,
            )
        })
        .collect();
    assert_eq!(got, notes, "{ext}");
    for n in 0..b.len().min(3000) {
        let _ = sung::read(&b[..n]).or_else(|| ring::read(&b[..n]));
    }
    assert!(is(ext));
    let source = Arc::new(Source::from_vec(format!("a.{ext}"), b.to_vec()));
    specular_video::session::install();
    let s = open(&source).unwrap().unwrap();
    assert!(s.source().bytes().starts_with(b"MThd"));
    t
}

const TWO: [(i64, i64, i64, &str); 3] = [
    (0, 1000, 60, "ら"),
    (1000, 500, 62, "り"),
    (4000, 2000, 64, ""),
];

#[test]
fn vocaloid() {
    let old = r#"<?xml version="1.0"?><vsq3 xmlns="http://www.yamaha.co.jp/vocaloid/schema/vsq3/">
<masterTrack><resolution>480</resolution><preMeasure>1</preMeasure>
<timeSig><posMes>0</posMes><nume>3</nume><denomi>4</denomi></timeSig>
<tempo><posTick>0</posTick><bpm>9000</bpm></tempo></masterTrack>
<vsTrack><trackName><![CDATA[主唱]]></trackName><musicalPart><posTick>1440</posTick>
<note><posTick>480</posTick><durTick>240</durTick><noteNum>62</noteNum><velocity>70</velocity><lyric><![CDATA[り]]></lyric></note>
<note><posTick>0</posTick><durTick>480</durTick><noteNum>60</noteNum><velocity>64</velocity><lyric><![CDATA[ら]]></lyric></note>
<note><posTick>1920</posTick><durTick>960</durTick><noteNum>64</noteNum><velocity>64</velocity><lyric><![CDATA[-]]></lyric></note>
</musicalPart></vsTrack></vsq3>"#;
    let t = sings("vsqx", old.as_bytes(), &TWO);
    assert_eq!((t.pace, &*t.voices[0].0), (vec![(0.0, 90.0)], "主唱"));

    let new = r#"<vsq4><masterTrack><resolution>480</resolution><preMeasure>0</preMeasure><tempo><t>0</t><v>12000</v></tempo></masterTrack>
<vsTrack><name>x</name><vsPart><t>0</t>
<note><t>0</t><dur>480</dur><n>60</n><v>64</v><y>ら</y></note><note><t>480</t><dur>240</dur><n>62</n><v>64</v><y>り</y></note>
<note><t>1920</t><dur>960</dur><n>64</n><v>64</v><y>-</y></note></vsPart></vsTrack></vsq4>"#;
    sings("vsqx", new.as_bytes(), &TWO);

    let five = r#"{"masterTrack":{"tempo":{"global":{"isEnabled":false,"value":1},"events":[{"pos":0,"value":12000}]}},
"tracks":[{"name":"a","parts":[{"pos":0,"notes":[{"lyric":"ら","pos":0,"duration":480,"number":60,"velocity":64},
{"lyric":"り","pos":480,"duration":240,"number":62,"velocity":64}]},{"pos":1920,"notes":[{"lyric":"-","pos":0,"duration":960,"number":64,"velocity":64}]}]},
{"type":1,"name":"wav","parts":[]}]}"#;
    let b = zip(&[("Project/sequence.json", five.as_bytes())]);
    assert_eq!(sings("vpr", &b, &TWO).pace, [(0.0, 120.0)]);
}

#[test]
fn vocaloid_in_a_midi_file() {
    let text = "[Common]\nName=Miku\n[Master]\nPreMeasure=1\n[EventList]\n0=ID#0000\n1920=ID#0001\n\
        2400=ID#0002\n3840=ID#0003,ID#0004\n[ID#0000]\nType=Singer\n\
        [ID#0001]\nType=Anote\nLength=480\nNote#=60\nDynamics=64\nLyricHandle=h#0001\n\
        [ID#0002]\nType=Anote\nLength=240\nNote#=62\nDynamics=64\nLyricHandle=h#0002\n\
        [ID#0003]\nType=Vibrato\n[ID#0004]\nType=Anote\nLength=960\nNote#=64\nLyricHandle=h#0003\n\
        [h#0001]\nL0=\"ら\",\"4 a\",0.0,64,0,0\n[h#0002]\nL0=\"り\",\"4' i\",0.0,64,0,0\n[h#0003]\nL0=\"-\",\"-\",0.0\n";
    let (text, _, _) = encoding_rs::SHIFT_JIS.encode(text);
    let mut t = vec![0, 0xFF, 3, 1, b'a', 0, 0xB0, 1, 2];
    // 一段一段地写，会从一个字中间断开。
    for (n, part) in text.chunks(33).enumerate() {
        let part = [format!("DM:{n:04}:").as_bytes(), part].concat();
        t.extend([0, 0xFF, 1, part.len() as u8]);
        t.extend(part);
    }
    t.extend([0, 0xFF, 0x2F, 0]);
    let mut b = b"MThd\0\0\0\x06\0\x01\0\x02\x01\xE0MTrk\0\0\0\x0B\0\xFF\x51\x03\x07\xA1\x20\0\xFF\x2F\0MTrk".to_vec();
    b.extend((t.len() as u32).to_be_bytes());
    b.extend(t);
    let t = sings("vsq", &b, &TWO);
    assert_eq!((t.pace, &*t.voices[0].0), (vec![(0.0, 120.0)], "Miku"));
}

#[test]
fn utau_and_the_like() {
    let ust = "[#VERSION]\r\nUST Version1.2\r\n[#SETTING]\r\nTempo=100.00\r\nProjectName=歌\r\n\
        [#0000]\r\nLength=480\r\nLyric=- ら\r\nNoteNum=60\r\n[#0001]\r\nLength=240\r\nLyric=a り\r\nNoteNum=62\r\nIntensity=100\r\n\
        [#0002]\r\nLength=1200\r\nLyric=R\r\nNoteNum=60\r\n[#0003]\r\nLength=960\r\nLyric=ー\r\nNoteNum=64\r\nTempo=150,5\r\n[#TRACKEND]\r\n";
    let (old, _, _) = encoding_rs::SHIFT_JIS.encode(ust);
    let t = sings("ust", &old, &TWO);
    assert_eq!(
        (t.pace, &*t.voices[0].0),
        (vec![(0.0, 100.0), (4.0, 150.5)], "歌")
    );

    let ustx = "name: x\nustx_version: \"0.6\"\nresolution: 480\nbpm: 90\ntempos:\n- position: 0\n  bpm: 110\n\
        tracks:\n- singer: a\n  track_name: 主唱\nvoice_parts:\n- duration: 1920\n  name: p\n  track_no: 0\n  position: 0\n  notes:\n\
        \x20 - position: 0\n    duration: 480\n    tone: 60\n    lyric: ら\n    pitch:\n      data:\n      - {x: -40, y: 0}\n    vibrato: {length: 0}\n\
        \x20 - position: 480\n    duration: 240\n    tone: 62\n    lyric: \"り\"\n\
        - duration: 960\n  track_no: 0\n  position: 1920\n  notes:\n  - position: 0\n    duration: 960\n    tone: 64\n    lyric: +\nwave_parts: []\n";
    let t = sings("ustx", ustx.as_bytes(), &TWO);
    assert_eq!((t.pace, &*t.voices[0].0), (vec![(0.0, 110.0)], "主唱"));

    let svp = r#"{"version":100,"time":{"tempo":[{"position":0,"bpm":120}]},
"library":[{"uuid":"g","notes":[{"onset":0,"duration":1411200000,"lyrics":"-","pitch":52}]}],
"tracks":[{"name":"a","mainGroup":{"notes":[{"onset":0,"duration":705600000,"lyrics":"ら","pitch":60},{"onset":705600000,"duration":352800000,"lyrics":"り","pitch":62}]},
"mainRef":{"blickOffset":0,"pitchOffset":0},"groups":[{"groupID":"g","blickOffset":2822400000,"pitchOffset":12}]}]}"#;
    let b = [svp.as_bytes(), b"\0"].concat();
    assert_eq!(sings("svp", &b, &TWO).pace, [(0.0, 120.0)]);

    let ccs = r#"<Scenario><Sequence><Scene><Units><Unit Category="SingerSong" Group="1"><Song><Tempo><Sound Clock="0" Tempo="80"/></Tempo>
<Score><Note Clock="0" PitchStep="0" PitchOctave="4" Duration="960" Lyric="ら"/><Note Clock="960" PitchStep="2" PitchOctave="4" Duration="480" Lyric="り"/>
<Note Clock="3840" PitchStep="4" PitchOctave="4" Duration="1920" Lyric="ー"/></Score></Song></Unit></Units>
<Groups><Group Id="1" Name="女声"/></Groups></Scene></Sequence></Scenario>"#;
    let t = sings("ccs", ccs.as_bytes(), &TWO);
    assert_eq!((t.pace, &*t.voices[0].0), (vec![(0.0, 80.0)], "女声"));
}

#[test]
fn ringtones() {
    let t = sings(
        "rtttl",
        b"Fifth:d=8,o=5,b=108:g,g, g ,2d#.,4p,16c6",
        &[
            (0, 475, 79, ""),
            (500, 475, 79, ""),
            (1000, 475, 79, ""),
            (1500, 2850, 75, ""),
            (5500, 238, 84, ""),
        ],
    );
    assert_eq!((t.pace, &*t.voices[0].0), (vec![(0.0, 108.0)], "Fifth"));
    let imy = "BEGIN:IMELODY\r\nVERSION:1.2\r\nNAME:Do\r\nBEAT:150\r\nSTYLE:S0\r\n\
        MELODY:*3c2ledonvibeonr3(#d3&e3@2)*4\r\n a1.vibeoff\r\nEND:IMELODY\r\n";
    let t = sings(
        "imy",
        imy.as_bytes(),
        &[
            (0, 950, 60, ""),
            (1500, 475, 63, ""),
            (2000, 475, 63, ""),
            (2500, 475, 63, ""),
            (3000, 475, 63, ""),
            (3500, 2850, 81, ""),
        ],
    );
    assert_eq!(t.pace, [(0.0, 150.0)]);
}

#[test]
fn other_text_is_no_song() {
    for b in [
        &b"a:b:c"[..],
        b"Name: x\nDate: 10:20:30, more, words",
        b"{\"a\":1}",
        b"<a/>",
        b"[#x",
        b"",
    ] {
        assert!(
            sung::read(b)
                .or_else(|| ring::read(b))
                .and_then(|t| t.midi())
                .is_none()
        );
    }
}

/// 每个声部展开之后的音：第几拍、几拍长、哪个键、唱的字。
fn played(b: &[u8]) -> Vec<Vec<(f64, f64, i64, String)>> {
    let t = read(b).unwrap();
    for n in (0..b.len()).step_by(7) {
        let _ = read(&b[..n]);
    }
    let round = |v: f64| (v * 1e3).round() / 1e3;
    let notes = t.voices.iter().map(|v| {
        let one = |n: &Note| (round(n.at), round(n.long), n.key, n.word.clone());
        v.1.iter().map(one).collect()
    });
    let made = notes.collect();
    assert!(t.midi().unwrap().starts_with(b"MThd"));
    made
}

fn plain(notes: &[(f64, f64, i64, String)]) -> Vec<(f64, f64, i64)> {
    notes.iter().map(|n| (n.0, n.1, n.2)).collect()
}

#[test]
fn repeats_play_in_order() {
    use turns::{Bar, order};
    let bar = Bar::default;
    let list = |bars: &[Bar]| order(bars).iter().map(|b| b.0).collect::<Vec<_>>();
    // |: 0 |1 1 :|2 2 | 3 |: 4 :|
    let bars = [
        Bar {
            start: true,
            ..bar()
        },
        Bar {
            endings: vec![1],
            times: 2,
            ..bar()
        },
        Bar {
            endings: vec![2],
            ..bar()
        },
        bar(),
        Bar {
            start: true,
            times: 3,
            ..bar()
        },
    ];
    assert_eq!(list(&bars), [0, 1, 0, 2, 3, 4, 4, 4]);
    // 从记号再来，到“到尾声”跳到尾声。
    let bars = [
        bar(),
        Bar {
            segno: true,
            start: true,
            times: 2,
            ..bar()
        },
        Bar {
            to_coda: true,
            ..bar()
        },
        Bar {
            from_segno: true,
            ..bar()
        },
        Bar {
            coda: true,
            ..bar()
        },
    ];
    assert_eq!(list(&bars), [0, 1, 1, 2, 3, 1, 2, 4]);
    // 从头再来，到 Fine 为止。
    let bars = [
        Bar {
            endings: vec![1],
            times: 2,
            ..bar()
        },
        Bar {
            endings: vec![2],
            fine: true,
            ..bar()
        },
        Bar {
            from_top: true,
            ..bar()
        },
    ];
    assert_eq!(list(&bars), [0, 1, 2, 1]);
    // 没有第二遍的“房子”，一直退回自己的反复：不会没完没了。
    let bars = [Bar {
        start: true,
        times: 100,
        from_top: true,
        ..bar()
    }];
    assert!(list(&bars).len() < 300);
}

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
<score-partwise version="4.0"><part-list>
<score-part id="P1"><part-name>Voice</part-name><score-instrument id="P1-I1"><instrument-name>Voice</instrument-name></score-instrument><midi-instrument id="P1-I1"><midi-channel>1</midi-channel><midi-program>54</midi-program></midi-instrument></score-part>
<score-part id="P2"><part-name>Drums</part-name><midi-instrument id="P2-I36"><midi-channel>10</midi-channel><midi-unpitched>37</midi-unpitched></midi-instrument></score-part></part-list>
<part id="P1"><measure number="1"><attributes><divisions>2</divisions><key><fifths>1</fifths></key><time><beats>2</beats><beat-type>4</beat-type></time><transpose><chromatic>-2</chromatic></transpose></attributes>
<direction><direction-type><metronome><beat-unit>quarter</beat-unit><beat-unit-dot/><per-minute>60</per-minute></metronome></direction-type></direction>
<barline location="left"><repeat direction="forward"/></barline>
<note><pitch><step>D</step><octave>4</octave></pitch><duration>2</duration><lyric number="1"><syllabic>begin</syllabic><text>Hel</text></lyric><lyric number="2"><syllabic>single</syllabic><text>Good</text></lyric></note>
<note><grace/><pitch><step>E</step><octave>4</octave></pitch></note>
<note><pitch><step>F</step><alter>1</alter><octave>4</octave></pitch><duration>2</duration><tie type="start"/><lyric number="1"><syllabic>end</syllabic><text>lo</text></lyric></note>
<note><chord/><pitch><step>A</step><octave>4</octave></pitch><duration>2</duration></note></measure>
<measure number="2"><note><pitch><step>F</step><alter>1</alter><octave>4</octave></pitch><duration>4</duration><tie type="stop"/></note>
<barline location="right"><repeat direction="backward"/></barline></measure></part>
<part id="P2"><measure number="1"><attributes><divisions>1</divisions></attributes><note><unpitched><display-step>F</display-step><display-octave>4</display-octave></unpitched><duration>1</duration><instrument id="P2-I36"/></note><backup><duration>1</duration></backup><forward><duration>1</duration></forward><note><rest/><duration>1</duration></note></measure><measure number="2"/></part></score-partwise>"#;

#[test]
fn music_xml() {
    let all = played(XML.as_bytes());
    let sung: Vec<_> = all[0].iter().map(|n| (n.0, n.2, &*n.3)).collect();
    let want = [
        (0.0, 60, "Hel"),
        (0.88, 62, ""),
        (1.0, 64, "lo "),
        (1.0, 67, ""),
        (4.0, 60, "Good "),
        (4.88, 62, ""),
        (5.0, 64, "lo "),
        (5.0, 67, ""),
    ];
    assert_eq!(sung, want);
    assert_eq!(all[0][2].1, 3.0, "连音线连过小节");
    assert_eq!(plain(&all[1]), [(0.0, 1.0, 36), (4.0, 1.0, 36)]);
    let t = read(XML.as_bytes()).unwrap();
    assert_eq!((t.pace, t.tools), (vec![(0.0, 90.0)], vec![Some(53), None]));
    assert!(is_score(XML.as_bytes()) && !is_score(b"<vsq4/>"));
    let box_ = r#"<container><rootfiles><rootfile full-path="a/s.xml"/></rootfiles></container>"#;
    let packed = zip(&[
        ("META-INF/container.xml", box_.as_bytes()),
        ("a/s.xml", XML.as_bytes()),
    ]);
    assert_eq!(read(&packed).unwrap().voices.len(), 2);
}

/// 写错了的数：不合理的大，也照样读得完。
#[test]
fn music_xml_with_absurd_numbers() {
    for (from, to) in [
        ("<octave>4", "<octave>99999999999999999999"),
        ("<octave>4", "<octave>-1e30"),
        ("<alter>1", "<alter>-1e30"),
        ("<chromatic>-2", "<chromatic>1e308"),
        ("<midi-unpitched>37", "<midi-unpitched>-1e30"),
        ("<duration>2", "<duration>1e308"),
        ("<divisions>2", "<divisions>0.0000001"),
        ("<per-minute>60", "<per-minute>1e308"),
    ] {
        assert!(XML.contains(from), "{from}");
        let _ = read(XML.replace(from, to).as_bytes());
    }
}

#[test]
fn abc_tunes() {
    let one = "%abc-2.1\nX:1\nT:Test\nM:3/4\nL:1/8\nQ:1/4=90\nK:G\n\
|: \"G\"G2 F>A (3Bcd |1 =f4 z2 :|2 [Gd]4- [Gd]2 |]\nw: one two- three * a b | la\n\nX:2\nM:C\nL:1/4\nK:C\nC, c' ^c c\n";
    let all = played(one.as_bytes());
    assert_eq!(all.len(), 1);
    let first: Vec<_> = all[0].iter().take(8).cloned().collect();
    assert_eq!(
        plain(&first),
        [
            (0.0, 1.0, 67),
            (1.0, 0.75, 66),
            (1.75, 0.25, 69),
            (2.0, 0.333, 71),
            (2.333, 0.333, 72),
            (2.667, 0.333, 74),
            (3.0, 2.0, 77),
            (6.0, 1.0, 67),
        ]
    );
    let words: Vec<_> = first.iter().map(|n| &*n.3).collect();
    assert_eq!(
        words,
        ["one ", "two", "three ", "", "a ", "b ", "la ", "one "]
    );
    // 第二遍走二号房子，连着的和弦是一个长音；第二首隔两拍，升号管到小节末。
    let rest: Vec<_> = all[0].iter().skip(13).cloned().collect();
    assert_eq!(
        plain(&rest),
        [
            (9.0, 3.0, 67),
            (9.0, 3.0, 74),
            (14.0, 1.0, 48),
            (15.0, 1.0, 84),
            (16.0, 1.0, 73),
            (17.0, 1.0, 73),
        ]
    );
    assert_eq!(read(one.as_bytes()).unwrap().pace[0], (0.0, 90.0));
    let two = "X:1\nM:4/4\nL:1/4\nK:Dmix\nV:1 name=\"Flute\"\nV:2 octave=-1\nV:1\nFCGA|{B}c4|\nV:2\nD4|Z|\n";
    let all = played(two.as_bytes());
    assert_eq!(
        plain(&all[0])[..4],
        [
            (0.0, 1.0, 66),
            (1.0, 1.0, 60),
            (2.0, 1.0, 67),
            (3.0, 1.0, 69)
        ]
    );
    assert_eq!(plain(&all[0])[4..], [(3.88, 0.12, 71), (4.0, 4.0, 72)]);
    assert_eq!(plain(&all[1]), [(0.0, 4.0, 50)]);
    assert_eq!(read(two.as_bytes()).unwrap().voices[0].0, "Flute");
    assert!(!abc::is_abc(b"X: note\nhello") && !abc::is_abc(b"Ogawa\x01"));
}

const GPIF: &str = r#"<?xml version="1.0"?><GPIF><MasterTrack><Tracks>0 1</Tracks><Automations><Automation><Type>Tempo</Type><Bar>0</Bar><Position>0</Position><Value>60 3</Value></Automation></Automations></MasterTrack>
<Tracks><Track id="0"><Name><![CDATA[Guitar]]></Name><Sounds><Sound><MIDI><Program>27</Program></MIDI></Sound></Sounds><Staves><Staff><Properties><Property name="Tuning"><Pitches>40 45 50 55 59 64</Pitches></Property><Property name="CapoFret"><Fret>2</Fret></Property></Properties></Staff></Staves></Track>
<Track id="1"><Name>Kit</Name><InstrumentSet><Type>drumKit</Type><Elements><Element><Articulations><Articulation><OutputMidiNumber>38</OutputMidiNumber></Articulation><Articulation><OutputMidiNumber>42</OutputMidiNumber></Articulation></Articulations></Element></Elements></InstrumentSet></Track></Tracks>
<MasterBars><MasterBar><Time>4/4</Time><Bars>0 1</Bars><Repeat start="true" end="true" count="2"/></MasterBar><MasterBar><Time>2/4</Time><Bars>2 -1</Bars></MasterBar></MasterBars>
<Bars><Bar id="0"><Voices>0 -1 -1 -1</Voices></Bar><Bar id="1"><Voices>1 -1 -1 -1</Voices></Bar><Bar id="2"><Voices>2 -1 -1 -1</Voices></Bar></Bars>
<Voices><Voice id="0"><Beats>0 1</Beats></Voice><Voice id="1"><Beats>2</Beats></Voice><Voice id="2"><Beats>3</Beats></Voice></Voices>
<Beats><Beat id="0"><Rhythm ref="0"/><Dynamic>FF</Dynamic><Notes>0 1</Notes><Lyrics><Line>la-</Line></Lyrics></Beat><Beat id="1"><Rhythm ref="1"/></Beat><Beat id="2"><Rhythm ref="0"/><Notes>2</Notes></Beat><Beat id="3"><Rhythm ref="0"/><Notes>3</Notes></Beat></Beats>
<Notes><Note id="0"><Properties><Property name="String"><String>5</String></Property><Property name="Fret"><Fret>3</Fret></Property></Properties></Note><Note id="1"><Properties><Property name="String"><String>0</String></Property><Property name="Fret"><Fret>0</Fret></Property></Properties></Note><Note id="2"><InstrumentArticulation>1</InstrumentArticulation></Note><Note id="3"><Properties><Property name="Octave"><Number>5</Number></Property><Property name="Tone"><Step>4</Step></Property></Properties></Note></Notes>
<Rhythms><Rhythm id="0"><NoteValue>Half</NoteValue><AugmentationDot count="1"/></Rhythm><Rhythm id="1"><NoteValue>Quarter</NoteValue></Rhythm></Rhythms></GPIF>"#;

/// 6 版的盒子：第一块空着，第二块是目录，后面是内容。
fn boxed(b: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF; 0x1000];
    let mut entry = vec![0; 0x1000];
    entry[0] = 2;
    entry[4..14].copy_from_slice(b"score.gpif");
    entry[0x8C..0x90].copy_from_slice(&(b.len() as u32).to_le_bytes());
    let blocks = b.len().div_ceil(0x1000);
    for k in 0..blocks {
        entry[0x94 + 4 * k] = 2 + k as u8;
    }
    out.extend(entry);
    out.extend(b);
    out.resize((2 + blocks) * 0x1000, 0);
    out
}

/// 只用“照抄”和一种往回抄来压。
fn squeezed(b: &[u8]) -> Vec<u8> {
    let mut bits: Vec<u8> = Vec::new();
    let all = [b"BCFS", b].concat();
    let mut i = 0;
    while i < all.len() {
        let same = |n: usize| i >= n && all.len() - i >= n && all[i - n..i] == all[i..i + n];
        if same(8) {
            bits.extend([1, 0, 1, 0, 0]);
            bits.extend([0, 0, 0, 1, 0, 0, 0, 1]);
            i += 8;
            continue;
        }
        let n = (all.len() - i).min(3);
        bits.extend([0, (n & 1) as u8, (n >> 1) as u8]);
        for c in &all[i..i + n] {
            bits.extend((0..8).rev().map(|k| c >> k & 1));
        }
        i += n;
    }
    let mut out = b"BCFZ".to_vec();
    out.extend((all.len() as u32).to_le_bytes());
    out.extend(bits.chunks(8).map(|c| {
        let bit = |(k, b): (usize, &u8)| b << (7 - k);
        c.iter().enumerate().map(bit).sum::<u8>()
    }));
    out
}

#[test]
fn guitar_pro_since_six() {
    let want = [
        (0.0, 3.0, 69),
        (0.0, 3.0, 42),
        (4.0, 3.0, 69),
        (4.0, 3.0, 42),
        (8.0, 3.0, 64),
    ];
    let boxes = boxed(GPIF.as_bytes());
    let raw = [b"BCFS", boxes.as_slice()].concat();
    let new = zip(&[("Content/score.gpif", GPIF.as_bytes())]);
    for b in [squeezed(&boxes), raw, new] {
        let t = read(&b).unwrap();
        let notes = |n: usize| {
            let list = t.voices[n].1.iter().map(|n| (n.at, n.long, n.key));
            list.collect::<Vec<_>>()
        };
        assert_eq!(notes(0), want);
        assert_eq!(notes(1), [(0.0, 3.0, 42), (4.0, 3.0, 42)]);
        assert_eq!(
            (&t.pace, &t.tools),
            (&vec![(0.0, 90.0)], &vec![Some(27), None])
        );
        assert_eq!(
            (&*t.voices[0].1[0].word, t.voices[0].1[0].loud),
            ("la", 112)
        );
    }
}

/// 照着版本写一份只有一条轨道的旧谱。
fn old_tab(v: u8) -> Vec<u8> {
    let mut o = Vec::new();
    let int = |o: &mut Vec<u8>, n: i32| o.extend(n.to_le_bytes());
    let word = |o: &mut Vec<u8>, s: &str| {
        o.extend((s.len() as i32 + 1).to_le_bytes());
        o.push(s.len() as u8);
        o.extend(s.as_bytes());
    };
    let name = ["v3.00", "v4.06", "v5.00", "v5.10"][usize::from(v) - 3];
    let name = format!("FICHIER GUITAR PRO {name}");
    o.push(name.len() as u8);
    o.extend(name.as_bytes());
    o.resize(31, 0);
    for _ in 0..if v >= 5 { 9 } else { 8 } {
        word(&mut o, "x");
    }
    int(&mut o, 1);
    word(&mut o, "note");
    if v < 5 {
        o.push(0);
    }
    if v >= 4 {
        int(&mut o, 1);
        for _ in 0..5 {
            int(&mut o, 1);
            int(&mut o, 2);
            o.extend(b"la");
        }
    }
    if v >= 5 {
        o.resize(o.len() + if v > 5 { 19 } else { 0 } + 30, 0);
        for _ in 0..11 {
            word(&mut o, "");
        }
    }
    int(&mut o, 100);
    o.resize(o.len() + [4, 5, 5, 6][usize::from(v) - 3], 0);
    for _ in 0..64 {
        int(&mut o, 30);
        o.resize(o.len() + 8, 0);
    }
    if v >= 5 {
        o.extend([0xFF; 38]);
        int(&mut o, 0);
    }
    int(&mut o, 2);
    int(&mut o, 1);
    // 第一小节：三拍、反复开始和结束。
    o.extend([0x0F, 3, 4, if v >= 5 { 2 } else { 1 }]);
    if v >= 5 {
        o.extend([2, 2, 2, 2, 0, 0, 0]);
    }
    o.push(0);
    if v >= 5 {
        o.extend([0, 0]);
    }
    if v >= 5 {
        o.push(0);
    }
    o.push(0);
    o.push(4);
    o.extend(b"Lead");
    o.resize(o.len() + 36, 0);
    int(&mut o, 6);
    for t in [64, 59, 55, 50, 45, 40, 0] {
        int(&mut o, t);
    }
    for n in [1, 1, 2, 24, 1] {
        int(&mut o, n);
    }
    o.extend([255, 0, 0, 0]);
    match v {
        5 => o.resize(o.len() + 44 + 2, 0),
        6 => {
            o.resize(o.len() + 49, 0);
            word(&mut o, "");
            word(&mut o, "");
            o.push(0);
        }
        _ => {}
    }
    let more = |o: &mut Vec<u8>| {
        if v >= 5 {
            o.extend([0, 0]);
        }
    };
    // 附点四分：第一弦三品，带前倚音；第六弦空弦。
    int(&mut o, 2);
    o.extend([1, 0, 0x42]);
    o.extend([0x38, 1, 6, 3]);
    if v >= 5 {
        o.push(0);
    }
    o.push(0x10);
    if v >= 4 {
        o.push(0);
    }
    o.extend([2, 6, 0, 1]);
    if v >= 5 {
        o.push(0);
    }
    o.extend([0x20, 1, 0]);
    if v >= 5 {
        o.push(0);
    }
    more(&mut o);
    // 三连音的八分，中途改成一百二，第一弦接着响。
    o.extend([0x30, 1]);
    int(&mut o, 3);
    o.push(0xFF);
    if v >= 5 {
        o.resize(o.len() + 16, 0);
    }
    o.extend([0xFF; 6]);
    if v >= 5 {
        word(&mut o, "");
    }
    int(&mut o, 120);
    o.push(0);
    if v > 5 {
        o.push(0);
    }
    if v >= 4 {
        o.push(0);
    }
    if v >= 5 {
        o.push(0xFF);
    }
    if v > 5 {
        word(&mut o, "");
        word(&mut o, "");
    }
    o.extend([0x40, 0x20, 2, 0]);
    if v >= 5 {
        o.push(0);
    }
    more(&mut o);
    if v >= 5 {
        int(&mut o, 0);
        o.push(0);
    }
    // 第二小节：一个全休止。
    int(&mut o, 1);
    o.extend([0x40, 2, 0xFE, 0]);
    more(&mut o);
    if v >= 5 {
        int(&mut o, 0);
        o.push(0);
    }
    o
}

#[test]
fn guitar_pro_before_six() {
    for v in 3..=6 {
        let b = old_tab(v);
        let mut all = plain(&played(&b)[0]);
        all.sort_by_key(|n| ((n.0 * 1e3) as i64, n.2));
        let want = [
            (0.0, 1.5, 41),
            (0.0, 0.12, 67),
            (0.0, 1.833, 68),
            (2.88, 0.12, 67),
            (3.0, 1.5, 41),
            (3.0, 1.833, 68),
        ];
        assert_eq!(all, want, "{v}");
        let t = read(&b).unwrap();
        assert_eq!(
            t.pace,
            [(0.0, 100.0), (1.5, 120.0), (3.0, 100.0), (4.5, 120.0)],
            "{v}"
        );
        assert_eq!((&*t.voices[0].0, &t.tools), ("Lead", &vec![Some(30)]));
        assert_eq!(t.voices[0].1[0].loud, 95);
    }
}

/// 每一条的音，写成 `起点+长短@键`。
fn told(t: &Tune) -> Vec<String> {
    let own = t.voices.iter().map(|(_, notes)| {
        let all = notes
            .iter()
            .map(|n| format!("{}+{}@{}{}", n.at, n.long, n.key, n.word));
        all.collect::<Vec<_>>().join(" ")
    });
    own.collect()
}

#[test]
fn musescore_scores() {
    let note = |k: u8, more: &str| {
        format!(
            "<Chord><durationType>quarter</durationType>{more}<Note><pitch>{k}</pitch></Note></Chord>"
        )
    };
    // 第三、四版：一小节两拍，反复，两个房子，三连音，装饰音，连音线。
    let word = "<Lyrics><syllabic>begin</syllabic><text>la</text></Lyrics>";
    let volta = |n: u8| {
        format!(
            "<Spanner type=\"Volta\"><Volta><endings>{n}</endings></Volta><next><location><measures>1</measures></location></next></Spanner>"
        )
    };
    let text = format!(
        r#"<museScore version="4.20"><Score><Division>480</Division>
<Part><Staff id="1"/><Staff id="2"><linkedTo>1</linkedTo></Staff><trackName>Voice</trackName>
<Instrument><Channel><program value="52"/></Channel></Instrument></Part>
<Part><Staff id="3"/><trackName>Drums</trackName><Instrument><useDrumset>1</useDrumset></Instrument></Part>
<Staff id="1"><VBox/><Measure><voice><TimeSig><sigN>2</sigN><sigD>4</sigD></TimeSig>
<Tempo><tempo>1.5</tempo></Tempo><Dynamic><subtype>f</subtype></Dynamic>{a}{b}</voice></Measure>
<Measure><endRepeat>2</endRepeat><voice>{one}{c}<location><fractions>1/4</fractions></location></voice></Measure>
<Measure><voice>{two}<Chord><acciaccatura/><durationType>eighth</durationType><Note><pitch>70</pitch></Note></Chord>
<Chord><dots>1</dots><durationType>quarter</durationType><Note><pitch>71</pitch></Note></Chord>
<Tuplet><normalNotes>2</normalNotes><actualNotes>3</actualNotes></Tuplet>
<Chord><durationType>eighth</durationType><Note><Spanner type="Tie"><prev/></Spanner><pitch>71</pitch></Note></Chord><endTuplet/>
</voice></Measure></Staff>
<Staff id="2"><Measure><voice>{a}</voice></Measure></Staff>
<Staff id="3"><Measure><voice><Rest><durationType>measure</durationType><duration>2/4</duration></Rest></voice>
<voice>{d}</voice></Measure></Staff></Score></museScore>"#,
        a = note(60, word),
        b = note(62, ""),
        c = note(64, ""),
        d = note(36, ""),
        one = volta(1),
        two = volta(2),
    );
    let t = read(text.as_bytes()).unwrap();
    assert!(t.staff);
    assert_eq!(t.pace, [(0.0, 90.0)]);
    assert_eq!(t.tools, [Some(52), None]);
    let own = told(&t);
    assert!(
        own[0].starts_with("0+1@60la 1+1@62 2+1@64 4+1@60la 5+1@62 5.88+0.12@70 6+1.8"),
        "{own:?}"
    );
    assert_eq!(own[1], "0+1@36 4+1@36");
    let zipped = zip(&[
        ("META-INF/container.xml", b"<a/>"),
        ("x.mscx", text.as_bytes()),
    ]);
    assert_eq!(told(&read(&zipped).unwrap()), own);

    // 第二版：没有 `voice`，用 `tick` 换位置，连音线和连音用编号。
    let text = r#"<museScore version="2.06"><Score><Division>480</Division><Part><Staff id="1"/></Part>
<Staff id="1"><Measure number="1"><Chord><durationType>half</durationType><Note><Tie id="4"/><pitch>60</pitch></Note></Chord>
<Tuplet id="1"><normalNotes>2</normalNotes><actualNotes>3</actualNotes></Tuplet>
<Chord><Tuplet>1</Tuplet><durationType>quarter</durationType><Note><endSpanner id="4"/><pitch>60</pitch></Note></Chord>
<tick>0</tick><Chord><track>1</track><durationType>whole</durationType><Note><pitch>48</pitch></Note></Chord></Measure>
<Measure><tick>1920</tick><RepeatMeasure><durationType>measure</durationType></RepeatMeasure></Measure></Staff></Score></museScore>"#;
    let own = told(&read(text.as_bytes()).unwrap());
    assert!(
        own[0].contains("0+4@48") && own[0].contains("4+4@48"),
        "{own:?}"
    );
    assert!(own[0].starts_with("0+2.666"), "{own:?}");
}
