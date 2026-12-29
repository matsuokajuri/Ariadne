//! Guitar Pro 的吉他谱：6 版以后是一份 XML（6 版装在自己的盒子里，7 版以后是压缩包），
//! 3 到 5 版见 [`old`]。

use std::collections::HashMap;

use super::score::{Bit, PLAIN, Score, loudness, syllable};
use super::turns::Bar;
use crate::office::old::xml_text;
use crate::office::xml::{El, Package, parse};

pub mod old;

pub fn read(b: &[u8]) -> Option<Score> {
    if b.starts_with(b"BCFZ") {
        return gpif(&xml_text(&boxed(&unpack(b)?)?));
    }
    if b.starts_with(b"BCFS") {
        return gpif(&xml_text(&boxed(&b[4..])?));
    }
    if b.starts_with(b"PK") {
        let p = Package::open(b.to_vec())?;
        return gpif(&xml_text(&p.read("Content/score.gpif")?));
    }
    old::read(b)
}

/// 一位一位读，每个字节从高位起。
struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn one(&mut self) -> Option<usize> {
        let c = self.b.get(self.at / 8)?;
        let v = c >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(usize::from(v))
    }

    fn number(&mut self, n: usize) -> Option<usize> {
        (0..n).try_fold(0, |v, _| Some(v << 1 | self.one()?))
    }

    /// 低位在前。
    fn turned(&mut self, n: usize) -> Option<usize> {
        (0..n).try_fold(0, |v, k| Some(v | self.one()? << k))
    }
}

/// `BCFZ`：解开之后以 `BCFS` 开头，去掉。
fn unpack(b: &[u8]) -> Option<Vec<u8>> {
    let long = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
    let long = long.min(256 << 20);
    let mut r = Bits { b: &b[8..], at: 0 };
    let mut out = Vec::with_capacity(long.min(b.len() * 8));
    while out.len() < long {
        let Some(flag) = r.one() else { break };
        if flag == 0 {
            let Some(n) = r.turned(2) else { break };
            for _ in 0..n {
                let Some(v) = r.number(8) else { break };
                out.push(v as u8);
            }
            continue;
        }
        let wide = r.number(4);
        let pair = wide.and_then(|w| Some((r.turned(w)?, r.turned(w)?)));
        let Some((back, n)) = pair else { break };
        let from = out.len().checked_sub(back)?;
        let to = from + n.min(back);
        out.extend_from_within(from..to);
    }
    out.starts_with(b"BCFS").then(|| out.split_off(4))
}

/// `BCFS`：4096 字节一块，找出名叫 `score.gpif` 的。
fn boxed(b: &[u8]) -> Option<Vec<u8>> {
    const BLOCK: usize = 0x1000;
    let int = |at: usize| {
        let v = b.get(at..at + 4)?;
        Some(u32::from_le_bytes(v.try_into().ok()?) as usize)
    };
    for at in (BLOCK..b.len()).step_by(BLOCK) {
        let name = b.get(at + 4..at + 4 + 127);
        if int(at) != Some(2) || !name.is_some_and(|n| n.starts_with(b"score.gpif\0")) {
            continue;
        }
        let long = int(at + 0x8C)?;
        let mut out = Vec::new();
        for k in 0..(BLOCK - 0x94) / 4 {
            let Some(n) = int(at + 0x94 + 4 * k).filter(|n| *n != 0) else {
                break;
            };
            let from = n.saturating_mul(BLOCK);
            let to = from.saturating_add(BLOCK).min(b.len());
            out.extend_from_slice(b.get(from..to).unwrap_or(&[]));
        }
        out.truncate(long);
        return Some(out);
    }
    None
}

struct Stave {
    part: usize,
    drums: bool,
    /// 每根弦空弹是哪个键，从最低的数起。
    strings: Vec<i64>,
    capo: i64,
    shift: i64,
    /// 打击乐的每一种奏法是哪个键。
    kit: Vec<i64>,
}

fn words(e: &El, name: &str) -> Option<String> {
    Some(e.kid(name)?.words().trim().to_owned())
}

fn numbers(s: &str) -> Vec<i64> {
    let all = s.split_whitespace();
    all.map(|n| n.parse().unwrap_or(-1)).collect()
}

fn property<'a>(e: &'a El, name: &str) -> Option<&'a El> {
    let list = e.kid("Properties")?;
    list.all("Property").find(|p| p.at("name") == Some(name))
}

/// 某一栏里，编号到内容。
fn table<'a>(x: &'a El, group: &str, one: &'a str) -> HashMap<&'a str, &'a El> {
    let all = x.kid(group);
    let all = all.iter().flat_map(|g| g.all(one));
    all.filter_map(|e| Some((e.at("id")?, e))).collect()
}

fn gpif(text: &str) -> Option<Score> {
    let x = parse(text)?;
    if !x.is("GPIF") {
        return None;
    }
    let mut s = Score::default();
    let staves = staves(&x, &mut s);
    let (bars, voices) = (table(&x, "Bars", "Bar"), table(&x, "Voices", "Voice"));
    let (beats, notes) = (table(&x, "Beats", "Beat"), table(&x, "Notes", "Note"));
    let rhythms = table(&x, "Rhythms", "Rhythm");
    for (i, m) in x
        .kid("MasterBars")?
        .all("MasterBar")
        .enumerate()
        .take(20_000)
    {
        s.reach(i);
        s.bars[i] = turn(m);
        let time = words(m, "Time").unwrap_or_default();
        let size = time.split_once('/').and_then(|(a, b)| {
            let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
            (b > 0.0).then_some(a * 4.0 / b)
        });
        s.sizes[i] = size.unwrap_or(4.0);
        let list = words(m, "Bars").unwrap_or_default();
        for (stave, id) in staves.iter().zip(list.split_whitespace()) {
            let Some(bar) = bars.get(id) else { continue };
            let list = words(bar, "Voices").unwrap_or_default();
            for v in list.split_whitespace().filter_map(|v| voices.get(v)) {
                let (mut at, mut small) = (0.0, Vec::new());
                let list = words(v, "Beats").unwrap_or_default();
                for b in list.split_whitespace().filter_map(|b| beats.get(b)) {
                    let r = b.kid("Rhythm").and_then(|r| rhythms.get(r.at("ref")?));
                    let long = r.map_or(1.0, |r| rhythm(r));
                    let mut chord = pick(b, stave, &notes, at, long);
                    if b.kid("GraceNotes").is_some() {
                        small.append(&mut chord);
                        continue;
                    }
                    s.ornaments(i, &mut small, at);
                    s.bits[i].append(&mut chord);
                    at += long;
                }
                s.ornaments(i, &mut small, at);
                s.sizes[i] = s.sizes[i].max(at.min(64.0));
            }
        }
    }
    let list = x.down("MasterTrack/Automations");
    for a in list.iter().flat_map(|l| l.all("Automation")) {
        if words(a, "Type").as_deref() != Some("Tempo") {
            continue;
        }
        let bar = words(a, "Bar").and_then(|b| b.parse::<usize>().ok());
        let place = words(a, "Position").and_then(|p| p.parse::<f64>().ok());
        let value = words(a, "Value").unwrap_or_default();
        let mut value = value.split_whitespace().map(|n| n.parse::<f64>().ok());
        let (Some(bar), Some(Some(speed))) = (bar, value.next()) else {
            continue;
        };
        let unit = match value.next().flatten().map(|u| u as i64) {
            Some(1) => 0.5,
            Some(3) => 1.5,
            Some(4) => 2.0,
            Some(5) => 3.0,
            _ => 1.0,
        };
        let size = s.sizes.get(bar).copied().unwrap_or(4.0);
        let at = place.unwrap_or(0.0).clamp(0.0, 1.0) * size;
        if speed > 0.0 {
            s.pace.push((bar, at, speed * unit));
        }
    }
    Some(s)
}

/// 每一行谱：弦怎样调、用什么乐器。
fn staves(x: &El, s: &mut Score) -> Vec<Stave> {
    let tracks = table(x, "Tracks", "Track");
    let order = x.down("MasterTrack/Tracks").map(|t| t.words());
    let order = order.unwrap_or_default();
    let mut out = Vec::new();
    for t in order.split_whitespace().filter_map(|t| tracks.get(t)) {
        let set = t.kid("InstrumentSet");
        let drums = set.and_then(|i| words(i, "Type")).as_deref() == Some("drumKit")
            || t.kid("GeneralMidi")
                .is_some_and(|g| g.at("table") == Some("Percussion"));
        let own = t.down("Sounds/Sound/MIDI").or_else(|| t.kid("GeneralMidi"));
        let tone = own.and_then(|m| words(m, "Program"));
        let tone = tone
            .and_then(|p| p.parse::<u8>().ok())
            .unwrap_or(25)
            .min(127);
        let mut kit = Vec::new();
        for a in set
            .and_then(|i| i.kid("Elements"))
            .iter()
            .flat_map(|e| e.all("Element"))
            .filter_map(|e| e.kid("Articulations"))
            .flat_map(|a| a.all("Articulation"))
        {
            let key = words(a, "OutputMidiNumber").and_then(|n| n.parse().ok());
            kit.push(key.unwrap_or(38));
        }
        let shift = t.kid("Transpose").map_or(0, |t| {
            let n = |k: &str| words(t, k).and_then(|v| v.parse::<i64>().ok());
            n("Chromatic").unwrap_or(0) + n("Octave").unwrap_or(0) * 12
        });
        let own: Vec<&El> = t
            .kid("Staves")
            .map(|l| l.all("Staff").collect())
            .unwrap_or_default();
        let grand = t
            .kid("Instrument")
            .and_then(|i| i.at("ref"))
            .is_some_and(|r| r.ends_with("-gs") || r.ends_with("GrandStaff"));
        let count = own.len().max(if grand { 2 } else { 1 });
        for n in 0..count {
            let look = |name: &str| {
                let mine = own.get(n).and_then(|e| property(e, name));
                mine.or_else(|| property(t, name))
            };
            let tuning = look("Tuning").and_then(|p| words(p, "Pitches"));
            let capo = look("CapoFret").and_then(|p| words(p, "Fret"));
            s.parts.push((
                words(t, "Name").unwrap_or_default(),
                (!drums).then_some(tone),
            ));
            out.push(Stave {
                part: s.parts.len() - 1,
                drums,
                strings: numbers(&tuning.unwrap_or_default()),
                capo: capo.and_then(|c| c.parse().ok()).unwrap_or(0),
                shift,
                kit: kit.clone(),
            });
        }
    }
    out
}

fn turn(m: &El) -> Bar {
    let mut b = Bar::default();
    if let Some(r) = m.kid("Repeat") {
        b.start = r.at("start") == Some("true");
        if r.at("end") == Some("true") {
            b.times = r.num("count").unwrap_or(2.0).clamp(1.0, 100.0) as usize;
        }
    }
    let houses = words(m, "AlternateEndings").unwrap_or_default();
    b.endings = houses
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect();
    for d in m.kid("Directions").iter().flat_map(|d| &d.kids) {
        let w = d.words();
        directions(&mut b, w.trim());
    }
    b
}

/// 跳转的名字。
fn directions(b: &mut Bar, name: &str) {
    match name {
        "Coda" | "DoubleCoda" => b.coda = true,
        "Segno" | "SegnoSegno" => b.segno = true,
        "Fine" => b.fine = true,
        "DaCoda" | "DaDoubleCoda" => b.to_coda = true,
        n if n.starts_with("DaCapo") => b.from_top = true,
        n if n.starts_with("DaSegno") => b.from_segno = true,
        _ => {}
    }
}

fn rhythm(r: &El) -> f64 {
    let base = match words(r, "NoteValue").as_deref() {
        Some("Long") => 16.0,
        Some("DoubleWhole") => 8.0,
        Some("Whole") => 4.0,
        Some("Half") => 2.0,
        Some("Eighth") => 0.5,
        Some("16th") => 0.25,
        Some("32nd") => 0.125,
        Some("64th") => 1.0 / 16.0,
        Some("128th") => 1.0 / 32.0,
        Some("256th") => 1.0 / 64.0,
        _ => 1.0,
    };
    let dots = r.kid("AugmentationDot").and_then(|d| d.num("count"));
    let dots = dots.unwrap_or(0.0).clamp(0.0, 4.0) as i32;
    let mut long = base * (2.0 - 0.5f64.powi(dots));
    for t in ["PrimaryTuplet", "SecondaryTuplet"] {
        let t = r.kid(t);
        let pair = t.and_then(|t| Some((t.num("num")?, t.num("den")?)));
        if let Some((n, d)) = pair.filter(|p| p.0 > 0.0 && p.1 > 0.0) {
            long *= d / n;
        }
    }
    long
}

/// 6 版的鼓：哪一件、怎样敲。
const DRUMS: [[i64; 3]; 17] = [
    [35, 35, 35],
    [38, 38, 37],
    [56, 56, 56],
    [56, 56, 56],
    [56, 56, 56],
    [43, 43, 43],
    [45, 45, 45],
    [47, 47, 47],
    [48, 48, 48],
    [50, 50, 50],
    [42, 46, 46],
    [44, 44, 44],
    [57, 57, 57],
    [49, 49, 49],
    [55, 55, 55],
    [51, 51, 53],
    [52, 52, 52],
];

/// 一拍上的几个音。
fn pick(b: &El, stave: &Stave, notes: &HashMap<&str, &El>, at: f64, long: f64) -> Vec<Bit> {
    let mark = words(b, "Dynamic").and_then(|d| loudness(&d));
    let list = words(b, "Notes").unwrap_or_default();
    let mut lyrics = Vec::new();
    for (n, l) in b
        .kid("Lyrics")
        .iter()
        .flat_map(|l| l.all("Line"))
        .enumerate()
    {
        let text = l.words();
        // 词没完的，后面带一短横。
        let more = text.trim_end().ends_with('-');
        let text = text.trim_end().trim_end_matches('-');
        if !text.trim().is_empty() {
            lyrics.push((n + 1, syllable(text, !more)));
        }
    }
    let mut out = Vec::new();
    for n in list.split_whitespace().filter_map(|n| notes.get(n)) {
        let get = |name: &str, kid: &str| {
            let v = words(property(n, name)?, kid)?;
            v.parse::<i64>().ok()
        };
        let string = get("String", "String");
        let key = if stave.drums {
            let old = get("Element", "Element").zip(get("Variation", "Variation"));
            let old = old.map(|(e, v)| {
                let row = usize::try_from(e).ok().and_then(|e| DRUMS.get(e));
                row.map_or(38, |r| r[usize::try_from(v).unwrap_or(0).min(2)])
            });
            let new = words(n, "InstrumentArticulation").and_then(|i| i.parse::<usize>().ok());
            let own = || stave.kit.get(new?).copied();
            // 没有自己那一套的，字面就是键号。
            old.or_else(own)
                .or_else(|| get("Midi", "Number"))
                .unwrap_or(38)
        } else {
            let fretted = || {
                let s = usize::try_from(string?).ok()?;
                Some(stave.strings.get(s)? + get("Fret", "Fret")? + stave.capo)
            };
            let toned = || Some(get("Octave", "Number")? * 12 + get("Tone", "Step")? + stave.shift);
            let Some(k) = fretted().or_else(toned).or_else(|| get("Midi", "Number")) else {
                continue;
            };
            k
        };
        out.push(Bit {
            part: stave.part,
            at,
            long,
            key,
            loud: mark.unwrap_or(PLAIN),
            tied: n
                .kid("Tie")
                .is_some_and(|t| t.at("destination") == Some("true")),
            lane: string.unwrap_or(key),
            words: std::mem::take(&mut lyrics),
        });
    }
    out
}
