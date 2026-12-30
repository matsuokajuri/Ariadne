//! 歌声合成的工程（VOCALOID、UTAU、OpenUtau、Synthesizer V、CeVIO）、乐谱（MusicXML、ABC、
//! Guitar Pro、MuseScore）、音乐制作软件的工程和手机的铃声。
//!
//! 里面是一个个音和它唱的字，没有声音。换成一份 MIDI，之后和别的 MIDI 一样：钢琴卷帘、歌词、
//! 用现有的音色放出来。

use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};

mod abc;
mod desk;
mod muse;
mod ring;
mod score;
mod sung;
mod tab;
mod turns;

/// 一个音：从第几拍起、几拍长、哪个键、多响，还有唱的字。
#[derive(Clone, Debug, Default, PartialEq)]
struct Note {
    at: f64,
    long: f64,
    key: i64,
    loud: u8,
    word: String,
}

/// 一首歌。
#[derive(Debug, Default)]
struct Tune {
    /// 从第几拍起，一分钟几拍。
    pace: Vec<(f64, f64)>,
    voices: Vec<(String, Vec<Note>)>,
    /// 用哪种乐器放（通用 MIDI 的编号，从零数）。
    tone: u8,
    /// 每个声部各用什么乐器；`None` 是鼓。空着就都用 `tone`。
    tools: Vec<Option<u8>>,
    /// 一共几拍，写了的才有。
    long: f64,
    /// 是从乐谱来的。
    staff: bool,
    /// 没有放出来的。
    told: Vec<String>,
}

/// 一拍分成多少份。
const BEAT: f64 = 960.0;
const MOST: usize = 200_000;

/// 唱的用人声。
const SINGS: u8 = 53;

pub fn is(ext: &str) -> bool {
    matches!(
        ext,
        "vsqx"
            | "vsq"
            | "vpr"
            | "ust"
            | "ustx"
            | "svp"
            | "s5p"
            | "ccs"
            | "ccst"
            | "rtttl"
            | "rtx"
            | "imy"
            | "musicxml"
            | "mxl"
            | "abc"
            | "gp3"
            | "gp4"
            | "gp5"
            | "gpx"
            | "gp"
            | "gtp"
            | "mscz"
            | "mscx"
            | "als"
            | "rpp"
            | "flp"
            | "mmp"
            | "mmpz"
    )
}

/// `None`：不是这种文件。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let tune = read(source.bytes())?;
    let Some(midi) = tune.midi() else {
        // 空的乐谱、只有录音的工程：是文字的还能看源代码，别的只好说明原因。
        let head = &source.bytes()[..source.bytes().len().min(4096)];
        if !head.contains(&0) && !head.starts_with(b"PK") {
            let why = t!("文件中没有音符，当前显示文件源代码").to_owned();
            crate::remarks::put(source, vec![why]);
            return crate::as_text(source);
        }
        return Some(Err(crate::told(t!("文件中没有音符"))));
    };
    let midi = Arc::new(Source::from_vec(source.path(), midi));
    let mut told = tune.told;
    if tune.staff {
        told.push(t!("暂不支持显示谱面，以钢琴卷帘显示").to_owned());
    }
    crate::remarks::put(&midi, told);
    Some(crate::registry().open_as(midi, Format::Midi))
}

fn read(b: &[u8]) -> Option<Tune> {
    desk::read(b)
        .or_else(|| sung::read(b))
        .or_else(|| ring::read(b))
        .or_else(|| staff(b))
}

/// 乐谱：音和歌词都在，但是谱面还不会排。
fn staff(b: &[u8]) -> Option<Tune> {
    let scored = || {
        let own = tab::read(b).or_else(|| muse::read(b));
        Some(own.or_else(|| score::music_xml(b))?.play())
    };
    let mut tune = abc::read(b).or_else(scored)?;
    tune.staff = true;
    Some(tune)
}

/// `.xml` 里装着乐谱。
pub fn is_score(b: &[u8]) -> bool {
    score::is_music_xml(b)
}

impl Tune {
    /// `None`：一个音也没有。
    fn midi(&self) -> Option<Vec<u8>> {
        let tools = self
            .tools
            .iter()
            .copied()
            .chain(std::iter::repeat(Some(self.tone)));
        let all: Vec<_> = self.voices.iter().zip(tools).collect();
        let voices = || all.iter().filter(|v| !v.0.1.is_empty());
        voices().next()?;
        let mut f = b"MThd\0\0\0\x06\0\x01".to_vec();
        f.extend((voices().count() as u16 + 1).to_be_bytes());
        f.extend((BEAT as u16).to_be_bytes());
        let mut first = Track::default();
        for &(at, pace) in &self.pace {
            let us = (6e7 / pace.clamp(4.0, 3000.0)) as u32;
            let [_, a, b, c] = us.to_be_bytes();
            first.push(at, 0, &[0xFF, 0x51, 3, a, b, c]);
        }
        first.end(&mut f);
        // 第十个通道是鼓，空出来。声部多到分不过来的，同一种乐器用一个。
        let channels: Vec<u8> = (0..16).filter(|c| *c != 9).collect();
        let many = voices().filter(|v| v.1.is_some()).count() > channels.len();
        let mut taken: Vec<u8> = Vec::new();
        for ((name, notes), tool) in voices() {
            let tone = tool.unwrap_or(0);
            let held = taken.iter().position(|t| *t == tone).filter(|_| many);
            let c = match (tool, held) {
                (None, _) => 9,
                (_, Some(n)) => channels[n % channels.len()],
                _ => {
                    taken.push(tone);
                    channels[(taken.len() - 1) % channels.len()]
                }
            };
            let mut t = Track::default();
            t.meta(0.0, 3, name);
            t.push(0.0, 0, &[0xC0 | c, tone]);
            // 歌词一句一行：停下来的地方，或者唱了很久。
            let (mut quiet, mut count) = (0.0, 0);
            for n in notes.iter().take(MOST) {
                let key = n.key.clamp(0, 127) as u8;
                if !n.word.is_empty() {
                    let rest = n.at - quiet;
                    let new = rest >= 0.9 || rest > 0.2 && count >= 8 || count >= 24;
                    let mark = if new && count > 0 { "/" } else { "" };
                    count = if new { 1 } else { count + 1 };
                    t.meta(n.at, 5, &format!("{mark}{}", n.word));
                }
                quiet = n.at + n.long;
                t.push(n.at, 2, &[0x90 | c, key, n.loud.clamp(1, 127)]);
                // （同一个键接着再唱，先松开。）
                t.push(quiet, 1, &[0x80 | c, key, 0]);
            }
            t.end(&mut f);
        }
        Some(f)
    }
}

/// 一条音轨的事件：几时、同时的里面谁先、内容。
#[derive(Default)]
struct Track(Vec<(u64, u8, Vec<u8>)>);

impl Track {
    fn push(&mut self, at: f64, order: u8, event: &[u8]) {
        let tick = (at.clamp(0.0, 1e6) * BEAT).round() as u64;
        self.0.push((tick, order, event.to_vec()));
    }

    fn meta(&mut self, at: f64, kind: u8, words: &str) {
        let mut end = words.len().min(120);
        while !words.is_char_boundary(end) {
            end -= 1;
        }
        let mut e = vec![0xFF, kind, end as u8];
        e.extend_from_slice(&words.as_bytes()[..end]);
        self.push(at, 1, &e);
    }

    fn end(mut self, f: &mut Vec<u8>) {
        self.0.sort_by_key(|e| (e.0, e.1));
        let mut t = Vec::new();
        let mut last = 0;
        for (at, _, event) in self.0 {
            let wait = at - last;
            last = at;
            for k in (1..4).rev() {
                if wait >> (7 * k) != 0 {
                    t.push(0x80 | (wait >> (7 * k)) as u8 & 0x7F);
                }
            }
            t.push(wait as u8 & 0x7F);
            t.extend(event);
        }
        t.extend([0, 0xFF, 0x2F, 0]);
        f.extend(b"MTrk");
        f.extend((t.len() as u32).to_be_bytes());
        f.extend(t);
    }
}

#[cfg(test)]
mod tests;
