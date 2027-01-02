//! 歌词：歌旁边同名的歌词文件，或者存在歌里的。各种格式在这里变成同一个样子：一行行的字，
//! 和每个词从什么时候唱到什么时候。

mod lrc;
mod marked;
pub mod motion;
pub mod paint;
pub mod show;
mod split;
mod spring;
mod stage;
mod star;
#[cfg(test)]
mod tests;
mod timed;
mod ttml;
pub mod voice;

use std::ops::Range;
use std::path::Path;

use specular_subs::FileKind;
use specular_synth::sung::Verse;
use specular_video::lyrics::{MAX_BYTES, decode_text};
use specular_video::sound_tags::Tags;

use crate::text::{Tongue, readable};

/// 只写了每个词什么时候开始的，一个词最多算唱这么久：两个词之间可能停了很久。
const HOLD: f64 = 2.0;

/// 歌词文件的扩展名。几个都在时先看每个词都有时间的，再看每行有时间的；一样的用前面的。
const KINDS: &[&str] = &[
    "ttml", "qrc", "yrc", "krc", "lys", "lqe", "lrcx", "elrc", "spl", "lrc", "lyl", "ass", "ssa",
    "vtt", "srt", "dfxp", "sbv", "smi", "sami",
];

/// 一个词，或者一个字。
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub at: f64,
    pub end: f64,
    /// 是这一行的哪几个字节。
    pub range: Range<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub at: f64,
    /// 文件里没写的，是估计的。
    pub end: f64,
    pub text: String,
    /// 没有词的时间就是空的。
    pub words: Vec<Word>,
    /// 翻译，一种一行。
    pub more: String,
    /// 罗马字、拼音。
    pub sound: String,
    /// 哪几个字节上面注着什么音。
    pub ruby: Vec<(Range<usize>, String)>,
    /// 谁唱的，没写就是空的。
    pub singer: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub lines: Vec<Line>,
    /// 有时间，能跟着唱走。
    pub timed: bool,
}

/// 一段字，和它唱的时间。
#[derive(Clone, Debug, Default, PartialEq)]
struct Part {
    text: String,
    at: Option<f64>,
    end: Option<f64>,
    /// 上面注的音。
    over: Option<String>,
}

impl Part {
    fn plain(text: &str) -> Part {
        Part {
            text: text.to_owned(),
            ..Part::default()
        }
    }
}

/// 刚从文件里读出来的一行。
#[derive(Clone, Debug, Default, PartialEq)]
struct Draft {
    at: Option<f64>,
    end: Option<f64>,
    parts: Vec<Part>,
    more: Vec<String>,
    sound: String,
    singer: String,
}

impl Draft {
    fn start(&self) -> f64 {
        self.at.unwrap_or(0.0)
    }

    fn text(&self) -> String {
        let all: String = self.parts.iter().map(|p| p.text.as_str()).collect();
        all.trim().to_owned()
    }

    /// 整行往后挪 `by` 秒。
    fn shift(&mut self, by: f64) {
        let times = self.parts.iter_mut().flat_map(|p| [&mut p.at, &mut p.end]);
        for t in times.chain([&mut self.at, &mut self.end]) {
            *t = t.map(|t| (t + by).max(0.0));
        }
    }

    /// 接上和声：另外一个人同时唱的，写在这一行后面。
    fn back(&mut self, parts: Vec<Part>, end: Option<f64>) {
        if self.end.is_some() {
            let last = parts.iter().filter_map(|p| p.end).chain(end);
            self.end = last.chain(self.end).reduce(f64::max);
        }
        self.parts.push(Part::plain(" "));
        self.parts.extend(parts);
    }

    /// 整理成要显示的一行，连着的空白只留一个空格。`next`：下一行什么时候开始。
    fn done(self, next: Option<f64>) -> Option<Line> {
        let mut line = Line {
            at: self.start(),
            more: self.more.join("\n"),
            sound: self.sound,
            singer: self.singer,
            ..Line::default()
        };
        let mut words: Vec<(f64, Option<f64>, Range<usize>)> = Vec::new();
        let mut gap = false;
        for p in self.parts {
            let mut own: Option<Range<usize>> = None;
            for c in p.text.chars() {
                if c.is_whitespace() {
                    gap = true;
                    continue;
                }
                if gap && !line.text.is_empty() {
                    line.text.push(' ');
                }
                gap = false;
                let from = own.map_or(line.text.len(), |r| r.start);
                line.text.push(c);
                own = Some(from..line.text.len());
            }
            let Some(r) = own else { continue };
            if let Some(over) = p.over {
                line.ruby.push((r.clone(), over));
            }
            if let Some(at) = p.at {
                words.push((at, p.end, r));
            }
        }
        if line.text.is_empty() {
            return None;
        }
        // 没写唱到什么时候的，唱到下一个词。
        let mut long: Vec<f64> = Vec::new();
        for i in 0..words.len() {
            let (at, end, _) = words[i];
            let after = words.get(i + 1).map(|w| (w.0 - at).clamp(0.0, HOLD));
            let end = end.or(after.map(|l| at + l));
            long.extend(end.map(|e| e - at));
            words[i].1 = end;
        }
        if let Some(w) = words.last_mut().filter(|w| w.1.is_none()) {
            // 最后一个词常常拖得长一些。
            long.sort_by(f64::total_cmp);
            let usual = long.get(long.len() / 2).copied().unwrap_or(0.5);
            let guess = w.0 + (2.0 * usual).clamp(0.4, HOLD);
            let most = next.filter(|n| *n > w.0).unwrap_or(f64::INFINITY);
            w.1 = self.end.filter(|e| *e > w.0).or(Some(guess.min(most)));
        }
        let words = words.into_iter().map(|(at, end, range)| Word {
            at,
            end: end.unwrap_or(at).max(at),
            range,
        });
        line.words = split::split(&line.text, words.collect());
        let sung = line.words.iter().map(|w| w.end).reduce(f64::max);
        let given = self.end.filter(|e| *e > line.at);
        line.end = given.or(sung).unwrap_or_else(|| {
            let guess = line.at + long_of(&line.text);
            next.map_or(guess, |n| guess.min(n))
        });
        line.end = sung.map_or(line.end, |s| s.max(line.end));
        Some(line)
    }
}

/// 只知道什么时候开始的一行，大约唱多久。照搬自 Lyriplume。
fn long_of(text: &str) -> f64 {
    let east = text
        .chars()
        .filter(|c| matches!(c, '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}'));
    let latin = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty());
    (1.4 + east.count() as f64 * 0.28 + latin.count() as f64 * 0.55).clamp(1.8, 8.0)
}

/// 认出是哪种格式，读成一行行。先看内容，看不出来才用扩展名 `ext`。
fn drafts(text: &str, ext: &str) -> Vec<Draft> {
    let head = text.trim_start_matches('\u{FEFF}').trim_start();
    let kind = FileKind::of(Path::new(&format!("x.{ext}")));
    if head.starts_with('<') {
        if let Some(inner) = marked::unwrap_qrc(head) {
            return drafts(&inner, "qrc");
        }
        if specular_subs::smi::sniff(head) {
            return timed::read(head, FileKind::Smi);
        }
        if head.contains("<tt") || head.contains(":tt") {
            return ttml::read(head, ariadne_lang::current().tag);
        }
    }
    let starts = |s: &str| {
        let own = head.get(..s.len());
        own.is_some_and(|h| h.eq_ignore_ascii_case(s))
    };
    if starts("[Script Info]") || matches!(kind, Some(FileKind::Ass | FileKind::Ssa)) {
        return timed::ass(head);
    }
    if starts("WEBVTT") {
        return match timed::is_worded(head) {
            true => timed::vtt(head),
            false => timed::read(head, FileKind::Vtt),
        };
    }
    if starts("[Lyricify Quick Export]") {
        return marked::bundle(head);
    }
    if star::sniff(head) {
        return star::read(head);
    }
    if let Some(kind) = marked::sniff(head) {
        return marked::read(head, kind);
    }
    if head.contains("-->") {
        return timed::read(head, FileKind::Srt);
    }
    if let Some(k @ (FileKind::Sub | FileKind::Smi)) = kind {
        return timed::read(head, k);
    }
    lrc::read(head)
}

/// 加了密的歌词：只有原来的软件才打得开。
pub fn is_sealed(file: &Path) -> bool {
    let ext = file.extension().and_then(|e| e.to_str());
    let small = || std::fs::metadata(file).is_ok_and(|m| m.len() <= MAX_BYTES as u64);
    ext.is_some_and(|e| {
        let e = e.to_ascii_lowercase();
        matches!(&*e, "krc" | "qrc")
            && small()
            && std::fs::read(file).is_ok_and(|b| ariadne_read::is_sealed_lyric(&e, &b))
    })
}

/// 是不是歌词文件；和视频一起拖进来时，其中几种是字幕。
pub fn is(file: &Path) -> bool {
    let ext = file.extension().and_then(|e| e.to_str());
    ext.is_some_and(|e| KINDS.iter().any(|k| k.eq_ignore_ascii_case(e)))
        || ext.is_some_and(|e| e.eq_ignore_ascii_case("txt")) && {
            // 卡拉OK游戏的歌词也叫 .txt。
            let small = std::fs::metadata(file).is_ok_and(|m| m.len() <= MAX_BYTES as u64);
            small && std::fs::read(file).is_ok_and(|b| star::sniff(&decode_text(&b)))
        }
}

impl Words {
    fn of_drafts(drafts: Vec<Draft>) -> Option<Words> {
        let timed = drafts.iter().any(|d| d.at.is_some());
        let mut drafts = drafts;
        if timed {
            drafts.retain(|d| d.at.is_some());
            drafts.sort_by(|a, b| a.start().total_cmp(&b.start()));
        }
        let starts: Vec<f64> = drafts.iter().map(Draft::start).collect();
        let all = drafts.into_iter().enumerate().filter_map(|(i, d)| {
            let at = starts[i];
            let next = starts[i..].iter().copied().find(|t| *t > at);
            d.done(next)
        });
        let lines: Vec<Line> = all.collect();
        (!lines.is_empty()).then_some(Words { lines, timed })
    }

    fn of_text(text: &str, ext: &str) -> Option<Words> {
        Words::of_drafts(drafts(text, ext))
    }

    /// 每个词都有时间。
    pub fn is_worded(&self) -> bool {
        self.lines.iter().any(|l| !l.words.is_empty())
    }

    fn rank(&self) -> u8 {
        u8::from(self.timed) + u8::from(self.is_worded())
    }

    /// 歌旁边专门放的歌词文件。
    pub fn beside(song: &Path) -> Option<Words> {
        let named = |ext: &str| song.with_extension(ext);
        let mut best: Option<Words> = None;
        for ext in KINDS {
            let rank = best.as_ref().map_or(0, Words::rank);
            let found = (named(ext) != song)
                .then(|| Words::read(&named(ext)))
                .flatten();
            if let Some(w) = found.filter(|w| best.is_none() || w.rank() > rank) {
                best = Some(w);
            }
        }
        // 普通的 .txt 可能是别的说明，只认卡拉OK游戏的。
        best.or_else(|| {
            Some(named("txt"))
                .filter(|t| is(t))
                .and_then(|t| Words::read(&t))
        })
    }

    /// 旁边的文件优先，那是专门放的；只有它没有时间、存在歌里的有，才用歌里的。
    pub fn of(song: &Path, tags: &Tags) -> Option<Words> {
        let beside = Words::beside(song);
        if beside.as_ref().is_some_and(|w| w.timed) {
            return beside;
        }
        let text = tags.lyrics.as_deref().map(readable);
        let text = text.and_then(|t| Words::of_text(&t, ""));
        let inside = text.filter(|w| w.timed).or_else(|| {
            let mut only = Tags::default();
            only.synced_lyrics.clone_from(&tags.synced_lyrics);
            Words::of_drafts(only.lyrics()?.lines.into_iter().map(Draft::from).collect())
        });
        inside
            .filter(|w| w.timed || beside.is_none())
            .or(beside)
            .or_else(|| Words::of_text(&readable(tags.lyrics.as_deref()?), ""))
    }

    pub fn read(file: &Path) -> Option<Words> {
        let small = std::fs::metadata(file).ok()?.len() <= MAX_BYTES as u64;
        let b = small.then(|| std::fs::read(file).ok()).flatten()?;
        let ext = file.extension()?.to_str()?.to_ascii_lowercase();
        if ariadne_read::is_sealed_lyric(&ext, &b) {
            return None;
        }
        // 不是 UTF-8 时，它把每个字节当成一个字符，正好交给 `readable` 重新认。
        Words::of_text(&readable(&decode_text(&b)), &ext)
    }

    /// MIDI 曲子里存的歌词。
    pub fn sung(lines: &[Verse]) -> Option<Words> {
        let tongue = Tongue::of(lines.iter().map(|l| l.text.as_str()));
        let drafts = lines.iter().map(|l| {
            let text = tongue.read(&l.text);
            // 音节从第几个字节开始；别的编码要先换成认出来的字再数。
            let place = |n: usize| {
                let same = text == l.text && l.text.is_char_boundary(n);
                let before = || l.text.chars().take(n).collect::<String>();
                let i = if same {
                    n
                } else {
                    tongue.read(&before()).len()
                };
                let i = i.min(text.len());
                (i..=text.len())
                    .find(|i| text.is_char_boundary(*i))
                    .unwrap_or(i)
            };
            let starts: Vec<(u64, usize)> = l.marks.iter().map(|m| (m.0, place(m.1))).collect();
            let ends = starts.iter().skip(1).map(|m| m.1).chain([text.len()]);
            let parts = starts.iter().zip(ends).filter(|(m, end)| m.1 < *end);
            Draft {
                at: Some(l.at as f64 / 1e6),
                parts: parts
                    .map(|(m, end)| Part {
                        text: text[m.1..end].to_owned(),
                        at: Some(m.0 as f64 / 1e6),
                        ..Part::default()
                    })
                    .collect(),
                ..Draft::default()
            }
        });
        Words::of_drafts(drafts.collect())
    }
}

/// ID3 里带时间的歌词，后端已经分好了行和词。
impl From<specular_video::lyrics::Line> for Draft {
    fn from(l: specular_video::lyrics::Line) -> Draft {
        let parts = match l.words.is_empty() {
            true => vec![Part::plain(&l.text)],
            false => l
                .words
                .into_iter()
                .map(|w| Part {
                    text: w.text,
                    at: Some(w.at),
                    ..Part::default()
                })
                .collect(),
        };
        Draft {
            at: l.at,
            parts,
            ..Draft::default()
        }
    }
}
