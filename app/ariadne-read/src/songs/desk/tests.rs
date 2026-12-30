use std::io::Write;

use super::*;

/// 每一条的音，写成 `起点+长短@键`。
fn plain(t: &Tune) -> Vec<(String, String)> {
    let own = t.voices.iter().map(|(name, notes)| {
        let all = notes
            .iter()
            .map(|n| format!("{}+{}@{}", n.at, n.long, n.key));
        (name.clone(), all.collect::<Vec<_>>().join(" "))
    });
    own.collect()
}

#[test]
fn loops_go_round() {
    let n = |at: f64| Note {
        at,
        long: 1.0,
        key: 60,
        loud: 9,
        word: String::new(),
    };
    let mut out = Vec::new();
    let clip = Clip {
        at: 10.0,
        long: 5.0,
        from: 1.0,
        round: Some((0.0, 2.0)),
    };
    lay(&[n(0.0), n(1.5)], &clip, &mut out);
    let at: Vec<_> = out.iter().map(|n| (n.at, n.long)).collect();
    assert_eq!(
        at,
        [
            (10.5, 0.5),
            (11.0, 1.0),
            (12.5, 0.5),
            (13.0, 1.0),
            (14.5, 0.5)
        ]
    );
}

#[test]
fn ableton_sets() {
    let clip = |start: f64, end: f64| {
        format!(
            r#"<MidiClip Id="0" Time="{start}"><CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
<Loop><LoopStart Value="0"/><LoopEnd Value="4"/><StartRelative Value="0"/><LoopOn Value="true"/></Loop>
<Disabled Value="false"/><Notes><KeyTracks><KeyTrack Id="0"><Notes>
<MidiNoteEvent Time="0" Duration="1" Velocity="100" IsEnabled="true"/>
<MidiNoteEvent Time="2" Duration="1" Velocity="100" IsEnabled="false"/></Notes>
<MidiKey Value="48"/></KeyTrack></KeyTracks></Notes></MidiClip>"#
        )
    };
    let set = |line: &str, slot: &str| {
        let text = format!(
            r#"<?xml version="1.0"?><Ableton MajorVersion="5"><LiveSet><Tracks><MidiTrack Id="1">
<Name><EffectiveName Value="Bass"/></Name><DeviceChain><Mixer><Speaker><Manual Value="true"/></Speaker></Mixer>
<MainSequencer><ClipSlotList>{slot}</ClipSlotList><ClipTimeable><ArrangerAutomation><Events>{line}</Events>
</ArrangerAutomation></ClipTimeable></MainSequencer></DeviceChain></MidiTrack>
<AudioTrack><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>AUDIO</Events></ArrangerAutomation>
</Sample></MainSequencer></DeviceChain></AudioTrack></Tracks>
<MasterTrack><DeviceChain><Mixer><Tempo><Manual Value="99.5"/><AutomationTarget Id="8"/></Tempo></Mixer></DeviceChain>
</MasterTrack></LiveSet></Ableton>"#
        );
        text.replace("AUDIO", if line.is_empty() { "" } else { "<AudioClip/>" })
    };
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(set(&clip(8.0, 14.0), "").as_bytes()).unwrap();
    let t = read(&z.finish().unwrap()).unwrap();
    assert_eq!(t.pace, [(0.0, 99.5)]);
    assert_eq!(plain(&t), [("Bass".into(), "8+1@48 12+1@48".into())]);
    assert_eq!((t.told.len(), t.tools[0]), (1, Some(38)));
    // 没有编排过的，场景一个接一个。
    let slot = format!(
        "<ClipSlot><ClipSlot><Value>{}</Value></ClipSlot></ClipSlot>",
        clip(0.0, 4.0)
    );
    let t = read(set("", &slot.repeat(2)).as_bytes()).unwrap();
    assert_eq!(plain(&t)[0].1, "0+1@48 4+1@48");
    assert!(t.midi().is_some());
}

#[test]
fn reaper_projects() {
    let text = r#"<REAPER_PROJECT 0.1 "6.0/x64" 1
  TEMPO 60 4 4
  <TEMPOENVEX
    PT 0 60 1
    PT 4 120 1
  >
  <TRACK {A}
    NAME "My \ Lead"
    MUTESOLO 0 0 0
    <ITEM
      POSITION 2
      LENGTH 4
      LOOP 1
      MUTE 0 0
      SOFFS 0
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 480 80 3c 00
        <X 240 0 0 X
          AAAA
        >
        em 0 90 40 60
        E 240 b0 7b 00
        E 2880 b0 7b 00
      >
      TAKE SEL
      SOFFS 0
      <SOURCE MIDI
        HASDATA 1 480 QN
        E 0 99 24 60
        E 480 99 24 00
        E 480 b9 7b 00
      >
    >
    <ITEM
      POSITION 0
      LENGTH 1
      <SOURCE WAVE
        FILE "a.wav"
      >
    >
  >
>
"#;
    let t = read(text.as_bytes()).unwrap();
    assert_eq!(t.pace, [(0.0, 60.0), (4.0, 120.0)]);
    // 从第二拍起，到第六秒（第八拍）为止，两拍一圈。
    assert_eq!(plain(&t)[0].1, "2+1@36 4+1@36 6+1@36");
    assert_eq!((plain(&t)[0].0.as_str(), t.tools[0]), ("My \\ Lead", None));
    assert_eq!(t.told.len(), 1);
    let t = read(text.replace("TAKE SEL", "TAKE").as_bytes()).unwrap();
    assert_eq!(plain(&t)[0].1, "2+0.5@60 6+0.5@60");
}

#[test]
fn lmms_projects() {
    let text = r#"<?xml version="1.0"?><!DOCTYPE lmms-project><lmms-project version="1.0" type="song">
<head bpm="100"/><song><trackcontainer type="song">
<track type="0" name="Pad" muted="0"><instrumenttrack><instrument name="tripleoscillator"/></instrumenttrack>
<pattern pos="192" len="192" type="1" muted="0"><note pos="48" key="57" len="96" vol="100"/></pattern></track>
<track type="1" name="Beat"><bbtrack><trackcontainer type="bbtrackcontainer">
<track type="0" name="kick01"><instrumenttrack><instrument name="audiofileprocessor"/></instrumenttrack>
<pattern pos="0" len="192" type="0" steps="16"><note pos="0" key="57" len="-192" vol="100"/></pattern></track>
</trackcontainer></bbtrack><bbtco pos="0" len="384"/></track>
<track type="2"><sampletrack/><sampletco pos="0"/></track></trackcontainer></song></lmms-project>"#;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(text.as_bytes()).unwrap();
    let b = [
        (text.len() as u32).to_be_bytes().to_vec(),
        z.finish().unwrap(),
    ]
    .concat();
    let t = read(&b).unwrap();
    let want = [("Pad", "5+2@69"), ("kick01", "0+0.25@36 4+0.25@36")];
    assert_eq!(plain(&t), want.map(|w| (w.0.to_owned(), w.1.to_owned())));
    assert_eq!((t.tools, t.told.len()), (vec![Some(89), None], 1));
    // 后来的版本，键的编号和 MIDI 一样。
    let t = read(
        text.replace("version=\"1.0\" type", "version=\"32\" type")
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(plain(&t)[0].1, "5+2@57");
}

fn fruity(list: bool) -> Vec<u8> {
    let mut e = Vec::new();
    let mut data = |id: u8, own: &[u8]| {
        e.push(id);
        if id >= 192 {
            if own.len() >= 128 {
                e.push(own.len() as u8 & 0x7F | 0x80);
                e.push((own.len() >> 7) as u8);
            } else {
                e.push(own.len() as u8);
            }
        }
        e.extend(own);
    };
    let wide = |s: &str| -> Vec<u8> {
        s.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    };
    data(199, b"20.8.4.2576\0");
    data(156, &128_500u32.to_le_bytes());
    for (n, name, kind) in [(0u16, "Kick", 0u8), (1, "\u{4E3B}\u{97F3}", 2)] {
        data(64, &n.to_le_bytes());
        data(21, &[kind]);
        data(203, &wide(name));
    }
    let note = |at: u32, long: u32, channel: u16, key: u16| {
        let mut n = Vec::new();
        n.extend(at.to_le_bytes());
        n.extend([0, 0x40]);
        n.extend(channel.to_le_bytes());
        n.extend(long.to_le_bytes());
        n.extend(key.to_le_bytes());
        n.extend([0, 0, 120, 0, 64, 0, 64, 100, 128, 128]);
        n
    };
    data(65, &1u16.to_le_bytes());
    data(224, &[note(0, 0, 0, 60), note(96, 48, 1, 72)].concat());
    if list {
        let item = |at: u32, index: u16, long: u32, from: u32| {
            let mut n = Vec::new();
            n.extend(at.to_le_bytes());
            n.extend(20480u16.to_le_bytes());
            n.extend(index.to_le_bytes());
            n.extend(long.to_le_bytes());
            n.extend(499u16.to_le_bytes());
            n.extend([0, 0, 120, 0, 64, 0, 64, 100, 128, 128]);
            n.extend(from.to_le_bytes());
            n.extend([0xFF; 4]);
            n
        };
        data(99, &0u16.to_le_bytes());
        let all = [
            item(384, 20481, 384, u32::MAX),
            item(768, 20481, 96, 96),
            item(0, 1, 9, 0),
        ];
        data(233, &all.concat());
    }
    let mut b = b"FLhd\x06\0\0\0\0\0\x02\0\x60\0FLdt".to_vec();
    b.extend((e.len() as u32).to_le_bytes());
    b.extend(e);
    b
}

#[test]
fn fl_studio_projects() {
    let t = read(&fruity(true)).unwrap();
    assert_eq!(t.pace, [(0.0, 128.5)]);
    let want = [("Kick", "4+0.25@36"), ("主音", "5+0.5@72 8+0.5@72")];
    assert_eq!(plain(&t), want.map(|w| (w.0.to_owned(), w.1.to_owned())));
    assert_eq!((t.tools, t.told.len()), (vec![None, Some(0)], 1));
    let b = fruity(false);
    assert_eq!(plain(&read(&b).unwrap())[1].1, "1+0.5@72");
    for i in 0..b.len() {
        let mut b = b.clone();
        b[i] ^= 0xFF;
        if let Some(t) = read(&b) {
            t.midi();
        }
        read(&b[..i]);
    }
}
