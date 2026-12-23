//! 片子里的几条声音（原声、配音、解说）：列出来，选一条；放不了的换别的。

use specular_video::extras::{TrackInfo, iso639_2};

use crate::subs::language_name;

/// 一条可选的声音。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    id: u64,
    pub label: String,
    /// 编码和声道：“AAC  立体声”。
    pub note: String,
    default: bool,
}

/// 一部片子的几条声音。
#[derive(Default)]
pub struct Voices {
    pub list: Vec<Voice>,
    /// `None` 是文件自己的默认。
    chosen: Option<u64>,
    by_hand: bool,
    /// 放不了的。
    broken: Vec<u64>,
    /// 还没列出来时默认的那条就放不了。
    owed: bool,
}

impl Voices {
    pub fn new(remembered: Option<u64>) -> Voices {
        Voices {
            chosen: remembered,
            by_hand: remembered.is_some(),
            ..Voices::default()
        }
    }

    /// 片子里有哪些声音读出来了。默认的那条已经知道放不了时，给出该换哪条。
    pub fn found(&mut self, tracks: &[TrackInfo]) -> Option<u64> {
        self.list = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| Voice {
                id: t.id,
                label: label(t, i),
                note: note(t),
                default: t.default,
            })
            .collect();
        std::mem::take(&mut self.owed)
            .then(|| self.failed())
            .flatten()
    }

    /// 正在听的是第几条。
    pub fn at(&self) -> Option<usize> {
        self.chosen
            .and_then(|id| self.list.iter().position(|v| v.id == id))
            .or_else(|| self.list.iter().position(|v| v.default))
            .or((!self.list.is_empty()).then_some(0))
    }

    pub fn current(&self) -> Option<&Voice> {
        self.list.get(self.at()?)
    }

    /// 选第 `row` 条；已经在听就是 `None`，不用换。
    pub fn choose(&mut self, row: usize) -> Option<u64> {
        let id = self.list.get(row)?.id;
        if self.at() == Some(row) {
            return None;
        }
        self.by_hand = true;
        self.chosen = Some(id);
        self.chosen
    }

    /// 下一条，到底了回到第一条；跳过放不了的。
    pub fn next(&self) -> Option<usize> {
        let (at, n) = (self.at()?, self.list.len());
        (1..n)
            .map(|k| (at + k) % n)
            .find(|&i| !self.broken.contains(&self.list[i].id))
    }

    /// 正在听的这条放不了，给出该换哪条；都不行就是 `None`。
    pub fn failed(&mut self) -> Option<u64> {
        let Some(at) = self.at() else {
            self.owed = true;
            return None;
        };
        self.broken.push(self.list[at].id);
        self.by_hand = false;
        // 先看默认的那条，再按顺序。
        let good = |v: &&Voice| !self.broken.contains(&v.id);
        let next = self
            .list
            .iter()
            .filter(good)
            .find(|v| v.default)
            .or_else(|| self.list.iter().find(good))?
            .id;
        self.chosen = Some(next);
        self.chosen
    }

    /// 用户亲自选过的才值得记住。
    pub fn remembered(&self) -> Option<u64> {
        self.chosen.filter(|_| self.by_hand)
    }
}

fn label(t: &TrackInfo, i: usize) -> String {
    let lang = t.lang.as_deref().filter(|c| *c != "und").map(language);
    let name = t.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
    let mut l = match (lang, name) {
        (Some(l), Some(n)) if n.contains(&l) => n.to_owned(),
        (Some(l), Some(n)) => format!("{l}（{n}）"),
        (Some(l), None) => l,
        (None, Some(n)) => n.to_owned(),
        (None, None) => format!("音轨 {}", i + 1),
    };
    if t.visual_impaired {
        l += "，口述影像";
    }
    l
}

/// 说的是哪种话。字幕分简繁，声音分普通话和粤语。
fn language(code: &str) -> String {
    let c = code.to_ascii_lowercase();
    let mut parts = c.split(['-', '_']);
    let base = parts.next().unwrap_or_default();
    let cantonese = parts.any(|p| matches!(p, "hk" | "mo" | "yue"));
    match base {
        "yue" => "粤语".into(),
        "cmn" => "普通话".into(),
        b if b == "zh" || iso639_2(b) == Some("zh") => {
            if cantonese { "粤语" } else { "中文" }.into()
        }
        _ => language_name(code),
    }
}

fn note(t: &TrackInfo) -> String {
    let c = t.codec.trim_start_matches("A_").to_ascii_lowercase();
    let known = [
        ("aac", "AAC"),
        ("mp4a", "AAC"),
        ("eac3", "E-AC-3"),
        ("e-ac-3", "E-AC-3"),
        ("ec-3", "E-AC-3"),
        ("ac3", "AC-3"),
        ("ac-3", "AC-3"),
        ("ac-4", "AC-4"),
        ("truehd", "TrueHD"),
        ("mlp", "MLP"),
        ("dts", "DTS"),
        ("flac", "FLAC"),
        ("alac", "ALAC"),
        ("opus", "Opus"),
        ("vorbis", "Vorbis"),
        ("mpeg/l3", "MP3"),
        ("mpeg/l2", "MP2"),
        (".mp3", "MP3"),
        ("mp3", "MP3"),
        ("mp2", "MP2"),
        ("pcm", "PCM"),
        ("lpcm", "PCM"),
        ("sowt", "PCM"),
        ("twos", "PCM"),
    ];
    let codec = known
        .iter()
        .find(|(k, _)| c.starts_with(k))
        .map_or_else(|| c.to_uppercase(), |(_, n)| (*n).to_owned());
    let channels = match t.channels {
        0 => String::new(),
        1 => "单声道".into(),
        2 => "立体声".into(),
        6 => "5.1".into(),
        7 => "6.1".into(),
        8 => "7.1".into(),
        n => format!("{n} 声道"),
    };
    [codec, channels]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64, lang: &str, name: &str, default: bool) -> TrackInfo {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        TrackInfo {
            id,
            codec: "A_AAC".into(),
            lang: some(lang),
            name: some(name),
            default,
            channels: 2,
            ..TrackInfo::default()
        }
    }

    #[test]
    fn names_people_read() {
        let l = |lang, name| label(&track(1, lang, name, false), 2);
        assert_eq!(l("jpn", ""), "日语");
        assert_eq!(l("chi", "国语配音"), "中文（国语配音）");
        assert_eq!(l("yue", ""), "粤语");
        assert_eq!(l("zh-HK", ""), "粤语");
        assert_eq!(l("eng", "英语解说"), "英语解说");
        assert_eq!(l("und", ""), "音轨 3");
        assert_eq!(note(&track(1, "", "", false)), "AAC  立体声");
        let mut t = track(1, "", "", false);
        (t.codec, t.channels) = ("ec-3".into(), 6);
        assert_eq!(note(&t), "E-AC-3  5.1");
    }

    #[test]
    fn choosing_and_going_round() {
        let mut v = Voices::new(None);
        assert_eq!(
            v.found(&[track(3, "", "", false), track(7, "", "", true)]),
            None
        );
        assert_eq!(v.at(), Some(1));
        assert_eq!(v.remembered(), None);
        assert_eq!(v.choose(1), None);
        assert_eq!(v.next(), Some(0));
        assert_eq!(v.choose(0), Some(3));
        assert_eq!(v.remembered(), Some(3));
    }

    #[test]
    fn a_dead_one_gives_way() {
        // 声音比清单先有结果：等清单到了再换。
        let mut v = Voices::new(None);
        assert_eq!(v.failed(), None);
        let list = [
            track(1, "", "", true),
            track(2, "", "", false),
            track(3, "", "", false),
        ];
        assert_eq!(v.found(&list), Some(2));
        // 自己选的放不了：回到还能放的，不记住。
        assert_eq!(v.choose(2), Some(3));
        assert_eq!(v.failed(), Some(2));
        assert_eq!(v.remembered(), None);
        assert_eq!(v.next(), None);
        assert_eq!(v.failed(), None);
    }
}
