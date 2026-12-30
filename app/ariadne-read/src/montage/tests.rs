use specular_decode::drawing::specular_vector::Shape;

use super::*;

fn clips(t: &Track) -> Vec<(&str, f64, f64)> {
    let round = |v: f64| (v * 1000.0).round() / 1000.0;
    (t.clips.iter())
        .map(|c| (c.name.as_str(), round(c.at), round(c.long)))
        .collect()
}

fn cut(name: &str, text: &str) -> Vec<Cut> {
    let mut all = read(name, text).unwrap().1;
    for c in &mut all {
        c.settle();
    }
    all
}

const OTIO: &str = r#"{"OTIO_SCHEMA":"Timeline.1","name":"片子","global_start_time":
{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":86400},"tracks":{"OTIO_SCHEMA":"Stack.1","children":[
{"OTIO_SCHEMA":"Track.1","kind":"Video","name":"底","children":[
 {"OTIO_SCHEMA":"Clip.2","name":"一","source_range":{"OTIO_SCHEMA":"TimeRange.1",
  "start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":48},
  "duration":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":96}},
  "effects":[{"OTIO_SCHEMA":"LinearTimeWarp.1","time_scalar":2.0}],
  "markers":[{"OTIO_SCHEMA":"Marker.2","name":"看这里","marked_range":{"OTIO_SCHEMA":"TimeRange.1",
   "start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":72},
   "duration":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":0}}}],
  "media_references":{"DEFAULT_MEDIA":{"OTIO_SCHEMA":"ExternalReference.1",
   "target_url":"file:///D:/%E7%89%87/a.mov"}},"active_media_reference_key":"DEFAULT_MEDIA"},
 {"OTIO_SCHEMA":"Transition.1","transition_type":"SMPTE_Dissolve",
  "in_offset":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":12},
  "out_offset":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":12}},
 {"OTIO_SCHEMA":"Gap.1","source_range":{"OTIO_SCHEMA":"TimeRange.1",
  "start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":0},
  "duration":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":24}}},
 {"OTIO_SCHEMA":"Stack.1","name":"套着的","children":[{"OTIO_SCHEMA":"Track.1","kind":"Video",
  "children":[{"OTIO_SCHEMA":"Clip.1","name":"里面","source_range":{"OTIO_SCHEMA":"TimeRange.1",
  "start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":0},
  "duration":{"OTIO_SCHEMA":"RationalTime.1","rate":24,"value":48}},"media_reference":null}]}]}]},
{"OTIO_SCHEMA":"Track.1","kind":"Video","children":[]},
{"OTIO_SCHEMA":"Track.1","kind":"Audio","children":[{"OTIO_SCHEMA":"Clip.1","name":"声",
 "source_range":null,"media_reference":{"OTIO_SCHEMA":"MissingReference.1","available_range":
 {"OTIO_SCHEMA":"TimeRange.1","start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":48000,"value":0},
 "duration":{"OTIO_SCHEMA":"RationalTime.1","rate":48000,"value":96000}}}}]}]}}"#;

#[test]
fn a_timeline_of_otio() {
    let all = cut("a.otio", OTIO);
    assert_eq!(all.len(), 2);
    let c = &all[0];
    assert_eq!(
        (c.title.as_str(), c.start, c.rate),
        ("片子", 3600.0, Some(24.0))
    );
    let names: Vec<_> = c.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["底", "A1"]);
    let base = &c.tracks[0];
    assert_eq!(
        clips(base),
        [
            ("一", 0.0, 4.0),
            ("SMPTE_Dissolve", 3.5, 1.0),
            ("套着的", 5.0, 2.0)
        ]
    );
    assert_eq!(base.clips[0].from, Some(2.0));
    assert_eq!(base.clips[0].speed, 2.0);
    assert_eq!(base.clips[0].media, "D:\\片\\a.mov");
    assert_eq!(base.clips[2].what, What::Nested);
    assert_eq!(c.marks, [(1.0, "看这里".to_owned())]);
    assert_eq!(clips(&c.tracks[1]), [("声", 0.0, 2.0)]);
    assert_eq!(all[1].title, "套着的");
    assert_eq!(clips(&all[1].tracks[0]), [("里面", 0.0, 2.0)]);
}

#[test]
fn final_cut_storylines() {
    let text = r#"<?xml version="1.0"?><!DOCTYPE fcpxml><fcpxml version="1.10"><resources>
<format id="r1" frameDuration="1001/30000s" width="1920" height="1080"/>
<asset id="r2" name="A" hasVideo="1" hasAudio="1"><media-rep kind="original-media" src="file:///v/a.mov"/></asset>
<asset id="r3" name="M" hasAudio="1" src="file:///v/m.wav"/></resources>
<library><event><project name="成片"><sequence format="r1" tcStart="3600s"><spine>
<asset-clip ref="r2" name="A" offset="3600s" start="10s" duration="4s">
 <title lane="1" offset="11s" start="3600s" duration="2s" name="字"><text><text-style ref="x">你好</text-style></text></title>
 <asset-clip ref="r3" lane="-1" offset="10s" duration="6s" name="M"/>
 <spine lane="2" offset="12s"><asset-clip ref="r2" name="B" offset="0s" duration="1s"/><asset-clip ref="r2" name="C" duration="1s" enabled="0"/></spine>
 <marker start="12s" duration="1/30s" value="记"/></asset-clip>
<transition name="Cross Dissolve" offset="3603s" duration="2s"/>
<gap name="Gap" offset="3604s" duration="1s"/>
<audition><asset-clip ref="r2" name="D" offset="3605s" duration="3s"/></audition>
</spine></sequence></project></event></library></fcpxml>"#;
    let all = cut("a.fcpxml", text);
    let c = &all[0];
    assert_eq!((c.title.as_str(), c.size), ("成片", Some((1920, 1080))));
    assert!((c.rate.unwrap() - 29.97).abs() < 0.001);
    let names: Vec<_> = c.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["V2", "T1", "V1", "A1"]);
    // 主线从时间码的开头算起。
    assert_eq!(clips(&c.tracks[0]), [("B", 2.0, 1.0), ("C", 3.0, 1.0)]);
    assert!(c.tracks[0].clips[1].off);
    assert_eq!(clips(&c.tracks[1]), [("你好", 1.0, 2.0)]);
    let main = [
        ("A", 0.0, 4.0),
        ("Cross Dissolve", 3.0, 2.0),
        ("D", 5.0, 3.0),
    ];
    assert_eq!(clips(&c.tracks[2]), main);
    assert_eq!(clips(&c.tracks[3]), [("M", 0.0, 6.0)]);
    assert_eq!(c.tracks[3].clips[0].media, "/v/m.wav");
    assert_eq!(c.marks, [(2.0, "记".to_owned())]);
}

#[test]
fn the_older_final_cut() {
    let text = r#"<?xml version="1.0"?><!DOCTYPE xmeml><xmeml version="4"><sequence id="s">
<name>旧</name><rate><timebase>25</timebase><ntsc>FALSE</ntsc></rate><timecode><frame>0</frame></timecode>
<media><video><format><samplecharacteristics><width>1280</width><height>720</height></samplecharacteristics></format>
<track><clipitem id="1"><name>甲</name><start>0</start><end>-1</end><in>25</in><out>75</out>
<file id="f"><name>a.mov</name><pathurl>file://localhost/C%3a/a.mov</pathurl></file></clipitem>
<transitionitem><start>40</start><end>60</end><effect><name>Cross Dissolve</name></effect></transitionitem>
<clipitem id="2"><name>乙</name><start>-1</start><end>100</end><in>0</in><out>50</out><file id="f"/></clipitem></track>
<track><generatoritem><name>Text</name><start>0</start><end>25</end><in>0</in><out>25</out><effect><name>Text</name>
<parameter><parameterid>str</parameterid><value>题目</value></parameter></effect></generatoritem></track></video>
<audio><track><clipitem id="3"><name>甲</name><start>0</start><end>50</end><in>0</in><out>50</out><file id="f"/></clipitem></track></audio>
</media></sequence></xmeml>"#;
    let c = &cut("a.xml", text)[0];
    assert_eq!((c.title.as_str(), c.size), ("旧", Some((1280, 720))));
    assert_eq!(clips(&c.tracks[0]), [("题目", 0.0, 1.0)]);
    let main = [
        ("甲", 0.0, 2.0),
        ("Cross Dissolve", 1.6, 0.8),
        ("乙", 2.0, 2.0),
    ];
    assert_eq!(clips(&c.tracks[1]), main);
    assert_eq!(c.tracks[1].clips[2].media, "C:\\a.mov");
    assert_eq!(c.tracks[2].kind, Kind::Sound);
    // 网页和别的 XML 不归这里。
    let other = Source::from_vec("a.xml", b"<?xml version='1.0'?><svg/>".to_vec());
    assert!(!like(&other));
}

#[test]
fn an_edit_list() {
    let text = "TITLE: 样片\r\nFCM: NON-DROP FRAME\r\n\r\n\
001  AX       V     C        00:00:01:00 00:00:03:00 01:00:00:00 01:00:02:00\r\n\
* FROM CLIP NAME: one.mov\r\n\
002  AX       V     C        00:00:03:00 00:00:03:00 01:00:02:00 01:00:02:00\r\n\
002  TAPE2    V     D    010 00:00:10:00 00:00:14:00 01:00:02:00 01:00:06:00\r\n\
* FROM CLIP NAME: one.mov\r\n* TO CLIP NAME: two.mov\r\n\
M2   TAPE2          050.0                00:00:10:00\r\n\
* LOC: 01:00:03:00 RED 好的\r\n\
003  AX       AA/V  C        00:00:00:00 00:00:01:00 01:00:06:00 01:00:07:00\r\n";
    let c = &cut("a.edl", text)[0];
    assert_eq!(
        (c.title.as_str(), c.start, c.rate),
        ("样片", 3600.0, Some(25.0))
    );
    let names: Vec<_> = c.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["V1", "A1", "A2"]);
    let main = [
        ("one.mov", 0.0, 2.0),
        ("two.mov", 2.0, 4.0),
        ("Dissolve", 2.0, 0.4),
        ("AX", 6.0, 1.0),
    ];
    assert_eq!(clips(&c.tracks[0]), main);
    assert_eq!(c.tracks[0].clips[1].speed, 2.0);
    assert_eq!(c.marks, [(3.0, "好的".to_owned())]);
    // 别的软件也用这个扩展名：照文字显示。
    assert!(read("a.edl", "10.0 20.0 0\n").is_none());
}

#[test]
fn projects_of_mlt() {
    let text = r#"<mlt producer="main_bin"><profile frame_rate_num="25" frame_rate_den="1" width="1920" height="1080"/>
<producer id="black_track"><property name="resource">black</property></producer>
<chain id="c1"><property name="resource">/v/a.mp4</property><property name="kdenlive:id">3</property></chain>
<producer id="b1"><property name="resource">/v/a.mp4</property><property name="kdenlive:id">3</property>
<property name="kdenlive:clipname">海边</property></producer>
<producer id="t1"><property name="mlt_service">kdenlivetitle</property><property name="kdenlive:clipname">片头</property></producer>
<playlist id="p0"><property name="kdenlive:audio_track">1</property><entry producer="c1" in="00:00:00.000" out="00:00:01.960"/></playlist>
<playlist id="p1"/>
<tractor id="t0"><property name="kdenlive:audio_track">1</property><track hide="video" producer="p0"/><track hide="video" producer="p1"/></tractor>
<playlist id="p2"><entry producer="t1" in="0" out="49"/><blank length="00:00:02.000"/><entry producer="c1" in="25" out="49"/></playlist>
<playlist id="p3"/>
<tractor id="t2"><property name="kdenlive:track_name">主</property><track hide="audio" producer="p2"/><track hide="audio" producer="p3"/></tractor>
<tractor id="seq"><property name="kdenlive:uuid">{1}</property><property name="kdenlive:clipname">序列 1</property>
<track producer="black_track"/><track producer="t0"/><track producer="t2"/></tractor>
<playlist id="main_bin"/><tractor id="last"><property name="kdenlive:projectTractor">1</property><track producer="seq"/></tractor></mlt>"#;
    let all = cut("a.kdenlive", text);
    assert_eq!(all.len(), 1);
    let c = &all[0];
    assert_eq!(c.title, "序列 1");
    let names: Vec<_> = c.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["主", "A1"]);
    assert_eq!(
        clips(&c.tracks[0]),
        [("片头", 0.0, 2.0), ("海边", 4.0, 1.0)]
    );
    assert_eq!(c.tracks[0].clips[1].from, Some(1.0));
    assert_eq!(clips(&c.tracks[1]), [("海边", 0.0, 2.0)]);
    assert_eq!(read("a.kdenlive", text).unwrap().0, "Kdenlive");
}

#[test]
fn layers_of_pitivi_and_drafts() {
    let text = r#"<ges version='0.7'><project metadatas='metadatas, name=(string)"My\ film";'><timeline>
<layer priority='1'><clip id='1' asset-id='file:///v/b%20c.mp4' type-name='GESUriClip' track-types='6' start='1000000000' duration='2000000000' inpoint='500000000'/></layer>
<layer priority='0'><clip id='0' asset-id='file:///v/m.ogg' type-name='GESUriClip' track-types='2' start='0' duration='1000000000'/></layer>
</timeline></project></ges>"#;
    let c = &cut("a.xges", text)[0];
    assert_eq!(c.title, "My film");
    assert_eq!(clips(&c.tracks[0]), [("b c.mp4", 1.0, 2.0)]);
    assert_eq!(c.tracks[0].clips[0].from, Some(0.5));
    assert_eq!(c.tracks[1].kind, Kind::Sound);
    let text = r#"{"fps":30.0,"canvas_config":{"width":1080,"height":1920},"tracks":[
{"type":"video","segments":[{"material_id":"v","speed":2.0,"target_timerange":{"start":0,"duration":3000000},
"source_timerange":{"start":1000000,"duration":6000000},"extra_material_refs":["tr"]}]},
{"type":"text","segments":[{"material_id":"t","target_timerange":{"start":500000,"duration":1000000}}]}],
"materials":{"videos":[{"id":"v","path":"D:/a/b.mp4","material_name":"b.mp4"}],
"texts":[{"id":"t","content":"{\"text\":\"字幕一\"}"}],"transitions":[{"id":"tr","name":"叠化","duration":400000}]}}"#;
    let c = &cut("draft_content.json", text)[0];
    assert_eq!(c.size, Some((1080, 1920)));
    assert_eq!(clips(&c.tracks[0]), [("字幕一", 0.5, 1.0)]);
    assert_eq!(
        clips(&c.tracks[1]),
        [("b.mp4", 0.0, 3.0), ("叠化", 2.8, 0.4)]
    );
}

#[test]
fn drawn_as_two_pages() {
    let source = Arc::new(Source::from_vec("a.otio", OTIO.into()));
    let s = open(&source).unwrap().unwrap();
    // 每条时间线一页图、一页清单。
    assert_eq!(s.page_count(), 4);
    let scene = &s.drawing().unwrap().prepared.scene;
    let words = |n: usize| {
        let mut all = Vec::new();
        for i in &scene.sheets[n].items {
            if let Shape::Text(t) = &i.shape {
                all.push(t.plain());
            }
        }
        all.join("|")
    };
    let first = words(0);
    for w in ["01:00:00:00", "底", "一 × 2", "套着的", "看这里"] {
        assert!(first.contains(w), "{w}: {first}");
    }
    assert!(words(1).contains("D:\\片\\a.mov"));
    let own = Source::from_vec("list.json", b"{\"tracks\":[]}".to_vec());
    assert!(!like(&own));
    assert_eq!(draw::clock(3661.5, None), "01:01:01.500");
    assert_eq!(draw::clock(61.04, Some(25.0)), "00:01:01:01");
}

#[test]
fn objects_of_premiere() {
    let text = r#"<?xml version="1.0" encoding="UTF-8" ?><PremiereData Version="3">
<Project ObjectID="1"/>
<Sequence ObjectUID="s1" ClassID="c" Version="11"><TrackGroups Version="1">
 <TrackGroup Version="1" Index="0"><First>a</First><Second ObjectRef="10"/></TrackGroup>
 <TrackGroup Version="1" Index="1"><First>b</First><Second ObjectRef="11"/></TrackGroup></TrackGroups>
 <MarkerOwner Version="1"><Markers ObjectRef="50"/></MarkerOwner><Name>成片</Name></Sequence>
<Sequence ObjectUID="s2"><Name>片中片</Name></Sequence>
<VideoTrackGroup ObjectID="10"><TrackGroup><Tracks><Track Index="1" ObjectURef="v2"/><Track Index="0" ObjectURef="v1"/></Tracks>
 <FrameRate>10160640000</FrameRate></TrackGroup><FrameRect>0,0,1920,1080</FrameRect></VideoTrackGroup>
<AudioTrackGroup ObjectID="11"><TrackGroup><Tracks><Track Index="0" ObjectURef="a1"/></Tracks><FrameRate>5292000</FrameRate></TrackGroup></AudioTrackGroup>
<VideoClipTrack ObjectUID="v1"><ClipTrack><Track><ID>1</ID></Track><ClipItems><TrackItems><TrackItem Index="0" ObjectRef="20"/><TrackItem Index="1" ObjectRef="21"/></TrackItems></ClipItems>
 <TransitionItems><TrackItems><TrackItem Index="0" ObjectRef="60"/></TrackItems></TransitionItems></ClipTrack></VideoClipTrack>
<VideoClipTrack ObjectUID="v2"><ClipTrack><Track><IsMuted>true</IsMuted></Track><ClipItems><TrackItems><TrackItem Index="0" ObjectRef="22"/></TrackItems></ClipItems></ClipTrack></VideoClipTrack>
<AudioClipTrack ObjectUID="a1"><ClipTrack><ClipItems/></ClipTrack></AudioClipTrack>
<VideoClipTrackItem ObjectID="20"><ClipTrackItem><TrackItem><End>508032000000</End></TrackItem><SubClip ObjectRef="30"/></ClipTrackItem></VideoClipTrackItem>
<VideoClipTrackItem ObjectID="21"><ClipTrackItem><TrackItem><Start>508032000000</Start><End>762048000000</End></TrackItem><SubClip ObjectRef="31"/><IsMuted>true</IsMuted></ClipTrackItem></VideoClipTrackItem>
<VideoClipTrackItem ObjectID="22"><ClipTrackItem><TrackItem><Start>254016000000</Start><End>508032000000</End></TrackItem><SubClip ObjectRef="32"/></ClipTrackItem></VideoClipTrackItem>
<SubClip ObjectID="30"><Clip ObjectRef="40"/><Name>海边.mov</Name></SubClip>
<SubClip ObjectID="31"><Clip ObjectRef="41"/></SubClip><SubClip ObjectID="32"><Clip ObjectRef="42"/><Name>片名</Name></SubClip>
<VideoClip ObjectID="40"><Clip><Source ObjectRef="45"/><InPoint>127008000000</InPoint><OutPoint>1143072000000</OutPoint><PlaybackSpeed>2</PlaybackSpeed></Clip></VideoClip>
<VideoClip ObjectID="41"><Clip><Source ObjectRef="46"/></Clip></VideoClip>
<VideoClip ObjectID="42"><Clip><Source ObjectRef="47"/></Clip></VideoClip>
<VideoMediaSource ObjectID="45"><MediaSource><Media ObjectURef="m1"/></MediaSource></VideoMediaSource>
<VideoSequenceSource ObjectID="46"><SequenceSource><Sequence ObjectURef="s2"/></SequenceSource></VideoSequenceSource>
<VideoMediaSource ObjectID="47"><MediaSource><Media ObjectURef="m2"/></MediaSource></VideoMediaSource>
<Media ObjectUID="m1"><Title>海边.mov</Title><FilePath>D:\素材\海边.mov</FilePath></Media>
<Media ObjectUID="m2"><Title>x</Title><FilePath>1869835361</FilePath></Media>
<Markers ObjectID="50"><Markers><Marker Index="0"><First>k</First><Second ObjectRef="51"/></Marker></Markers></Markers>
<Marker ObjectID="51"><DVAMarker>{"DVAMarker":{"mName":"看","mComment":"这里","mStartTime":{"ticks":"254016000000"}}}</DVAMarker></Marker>
<VideoTransitionTrackItem ObjectID="60"><TransitionTrackItem><TrackItem><Start>381024000000</Start><End>635040000000</End></TrackItem></TransitionTrackItem></VideoTransitionTrackItem>
</PremiereData>"#;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut z, text.as_bytes()).unwrap();
    let mut all = packed("a.prproj", &z.finish().unwrap()).unwrap().1;
    assert_eq!(all.len(), 2);
    let c = &mut all[0];
    c.settle();
    assert_eq!(
        (&*c.title, c.rate, c.size),
        ("成片", Some(25.0), Some((1920, 1080)))
    );
    assert_eq!(c.marks, [(1.0, "看 这里".to_owned())]);
    let names: Vec<_> = c.tracks.iter().map(|t| (&*t.name, t.off)).collect();
    // 空着的轨道不列。
    assert_eq!(names, [("V2", true), ("V1", false)]);
    assert_eq!(clips(&c.tracks[0]), [("片名", 1.0, 1.0)]);
    assert_eq!(c.tracks[0].clips[0].what, What::Title);
    let v = &c.tracks[1];
    assert_eq!(
        clips(v),
        [("海边.mov", 0.0, 2.0), ("片中片", 2.0, 1.0), ("", 1.5, 1.0)]
    );
    assert_eq!((v.clips[0].from, v.clips[0].speed), (Some(0.5), 2.0));
    assert_eq!(v.clips[0].media, "D:\\素材\\海边.mov");
    assert_eq!((v.clips[1].what, v.clips[1].off), (What::Nested, true));
    assert!(packed("a.prproj", b"<other/>").is_none());
}

/// 大端的一块。
fn chunk(id: &str, data: &[u8]) -> Vec<u8> {
    let mut out = id.as_bytes().to_vec();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn list(id: &str, kids: &[Vec<u8>]) -> Vec<u8> {
    chunk("LIST", &[id.as_bytes(), &kids.concat()].concat())
}

#[test]
fn layers_of_after_effects() {
    let put = |b: &mut [u8], at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    let head = |kind: u16, id: u32| {
        let mut b = vec![0; 84];
        put(&mut b, 0, &kind.to_be_bytes());
        put(&mut b, 16, &id.to_be_bytes());
        chunk("idta", &b)
    };
    let text = |s: &str| chunk("Utf8", s.as_bytes());
    let layer = |name: &str, from: u32, times: [i32; 3], kind: u8, shown: u8| {
        let mut b = vec![0; 160];
        for (i, t) in times.into_iter().enumerate() {
            put(&mut b, 12 + i * 8, &t.to_be_bytes());
            put(&mut b, 16 + i * 8, &100u32.to_be_bytes());
        }
        put(&mut b, 40, &from.to_be_bytes());
        (b[39], b[131]) = (shown, kind);
        list("Layr", &[chunk("ldta", &b), text(name)])
    };
    let mut comp = vec![0; 204];
    put(&mut comp, 44, &1000u32.to_be_bytes());
    put(&mut comp, 48, &100u32.to_be_bytes());
    put(&mut comp, 140, &1280u16.to_be_bytes());
    put(&mut comp, 142, &720u16.to_be_bytes());
    put(&mut comp, 156, &25u16.to_be_bytes());
    let mut solid = b"Soli\0\x09".to_vec();
    solid.resize(26, 0);
    solid.extend("红色纯色".as_bytes());
    solid.resize(282, 0);
    let file = r#"{"fullpath":"D:\\素材\\海.mov","platform":"Win"}"#;
    let file = list("Als2", &[chunk("alas", file.as_bytes())]);
    let folder = list(
        "Item",
        &[
            head(1, 9),
            text("文件夹"),
            list(
                "Sfdr",
                &[
                    list("Item", &[head(7, 2), text(""), list("Pin ", &[file])]),
                    list(
                        "Item",
                        &[head(7, 3), list("Pin ", &[chunk("opti", &solid)])],
                    ),
                ],
            ),
        ],
    );
    let own = list(
        "Item",
        &[
            head(4, 5),
            text("合成 1"),
            chunk("cdta", &comp),
            layer("标题", 0, [0, 100, 300], 3, 7),
            layer("-_0_/-", 2, [200, -100, 2000], 0, 7),
            layer("", 3, [0, 0, 1000], 0, 0),
        ],
    );
    let all = [b"Egg!".to_vec(), list("Fold", &[folder, own])].concat();
    let mut c = after::read(&chunk("RIFX", &all)).unwrap().remove(0);
    c.settle();
    assert_eq!(
        (&*c.title, c.rate, c.size),
        ("合成 1", Some(25.0), Some((1280, 720)))
    );
    assert_eq!(clips(&c.tracks[0]), [("标题", 1.0, 2.0)]);
    // 超出合成的部分切掉；没有起名的用素材的名字。
    assert_eq!(clips(&c.tracks[1]), [("海.mov", 1.0, 9.0)]);
    assert_eq!(c.tracks[1].clips[0].from, Some(-1.0));
    assert_eq!(c.tracks[1].clips[0].media, "D:\\素材\\海.mov");
    assert_eq!(clips(&c.tracks[2]), [("红色纯色", 0.0, 10.0)]);
    assert_eq!(
        (c.tracks[2].off, c.tracks[2].clips[0].what),
        (true, What::Title)
    );
    // 写成 XML 的那一种。
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut id = vec![0; 20];
    put(&mut id, 0, &[0, 4]);
    let xml = format!(
        "<AfterEffectsProject xmlns=\"http://www.adobe.com/products/aftereffects\"><Fold><Item><idta bdata=\"{}\"/><string>甲</string><cdta bdata=\"{}\"/><Layr><ldta bdata=\"{}\"/><string>乙</string></Layr></Item></Fold></AfterEffectsProject>",
        hex(&id),
        hex(&comp),
        hex(&layer("乙", 0, [0, 0, 100], 4, 7)[20..180]),
    );
    let c = after::read(xml.as_bytes()).unwrap().remove(0);
    assert_eq!(
        (&*c.title, clips(&c.tracks[0])),
        ("甲", vec![("乙", 0.0, 1.0)])
    );
}

#[test]
fn simple_editors() {
    let text = r#"<Project name="旅行" version="65540"><MediaItems>
<MediaItem id="1" filePath="C:\v\a.mp4" duration="20" mediaItemType="1"/><MediaItem id="3" filePath="C:\v\s.mp3" duration="30" mediaItemType="3"/></MediaItems>
<Extents><TitleClip extentID="10" gapBefore="0" duration="2"><Effects><TextEffect><BoundProperties><BoundPropertyStringSet Name="string"><BoundPropertyStringElement Value="你好"/><BoundPropertyStringElement Value="世界"/></BoundPropertyStringSet></BoundProperties></TextEffect></Effects></TitleClip>
<VideoClip extentID="11" gapBefore="0" mediaItemID="1" inTime="5" outTime="15" speed="2"><Transitions><ShapeEffect duration="1"/></Transitions></VideoClip>
<VideoClip extentID="13" gapBefore="1" mediaItemID="1" inTime="18" outTime="0" speed="1"/>
<AudioClip extentID="14" gapBefore="1" mediaItemID="3" inTime="0" outTime="0" speed="1"/>
<ExtentSelector extentID="1"><ExtentRefs><ExtentRef id="10"/><ExtentRef id="11"/><ExtentRef id="13"/><ExtentRef id="99"/></ExtentRefs></ExtentSelector>
<ExtentSelector extentID="2"><ExtentRefs><ExtentRef id="14"/></ExtentRefs></ExtentSelector></Extents>
<BoundPlaceholders><BoundPlaceholder placeholderID="Main" extentID="1"/><BoundPlaceholder placeholderID="SoundTrack" extentID="2"/></BoundPlaceholders></Project>"#;
    let c = &cut("a.wlmp", text)[0];
    assert_eq!(c.title, "旅行");
    assert_eq!(
        clips(&c.tracks[0]),
        [
            ("你好 世界", 0.0, 2.0),
            ("a.mp4", 2.0, 5.0),
            ("", 2.0, 1.0),
            ("a.mp4", 8.0, 2.0)
        ]
    );
    assert_eq!(clips(&c.tracks[1]), [("s.mp3", 1.0, 30.0)]);
    let text = r#"{"fps":{"num":30,"den":1},"width":1280,"height":720,
"files":[{"id":"F1","path":"/v/a.mp4"}],"layers":[{"number":1000000,"label":"底"},{"number":2000000,"label":""}],
"clips":[{"position":1.5,"start":2,"end":5,"layer":1000000,"title":"a.mp4","file_id":"F1"},
{"position":0,"start":0,"end":3,"layer":2000000,"title":"片头","reader":{"path":"/p/t.svg"}}],
"effects":[{"position":1.5,"start":0,"end":1,"layer":1000000,"title":"Fade"}],
"markers":[{"position":2,"name":"x"}]}"#;
    let c = &cut("a.osp", text)[0];
    assert_eq!((c.rate, c.size), (Some(30.0), Some((1280, 720))));
    assert_eq!(clips(&c.tracks[0]), [("片头", 0.0, 3.0)]);
    assert_eq!(c.tracks[0].clips[0].what, What::Title);
    assert_eq!(c.tracks[1].name, "底");
    assert_eq!(
        clips(&c.tracks[1]),
        [("a.mp4", 1.5, 3.0), ("Fade", 1.5, 1.0)]
    );
    assert_eq!(c.tracks[1].clips[0].media, "/v/a.mp4");
    assert_eq!(c.marks, [(2.0, "x".to_owned())]);
    let text = r#"{"title":"教程","width":1920,"height":1080,"videoFormatFrameRate":30,"editRate":705600000,
"sourceBin":[{"id":1,"src":"./media/rec.trec","sourceTracks":[{"type":0},{"type":2}]},{"id":2,"src":"C:/m/曲.m4a","sourceTracks":[{"type":2}]}],
"timeline":{"sceneTrack":{"scenes":[{"csml":{"tracks":[
{"trackIndex":0,"medias":[{"_type":"UnifiedMedia","start":0,"duration":2822400000,"mediaStart":705600000,"mediaDuration":2822400000,"scalar":1,"video":{"_type":"ScreenVMFile","src":1},"audio":{"_type":"AMFile","src":1}},
{"_type":"Callout","def":{"text":"看这里"},"start":2822400000,"duration":705600000,"mediaStart":0,"scalar":1}]},
{"trackIndex":1,"medias":[{"_type":"AMFile","src":2,"start":"705600000/2","duration":1411200000,"mediaStart":0,"scalar":"1/2"}]}]}}]},
"trackAttributes":[{"ident":"画面"},{"ident":""}],
"parameters":{"toc":{"type":"string","keyframes":[{"time":1411200000,"value":"第二节"}]}}}}"#;
    let c = &cut("a.tscproj", text)[0];
    assert_eq!((&*c.title, c.size), ("教程", Some((1920, 1080))));
    assert_eq!(clips(&c.tracks[0]), [("曲.m4a", 0.5, 2.0)]);
    assert_eq!(c.tracks[0].clips[0].speed, 2.0);
    assert_eq!(
        clips(&c.tracks[1]),
        [("rec.trec", 0.0, 4.0), ("看这里", 4.0, 1.0)]
    );
    assert_eq!(c.tracks[1].name, "画面");
    assert_eq!(c.marks, [(2.0, "第二节".to_owned())]);
}
