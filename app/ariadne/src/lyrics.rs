//! 歌词：歌旁边同名的 `.lrc`，或者存在歌里的。解析用后端的，这里认编码、整理成要显示的行。

use std::path::Path;

use specular_video::lyrics::{From, Lyrics, MAX_BYTES, decode_text, sidecar_path};
use specular_video::sound_tags::Tags;

use crate::text::{Tongue, readable};

/// 早一点亮起下一句，眼睛才跟得上。
const EARLY: f64 = 0.15;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    at: f64,
    pub text: String,
    /// 同一时间的第二行，多半是翻译。
    pub more: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub lines: Vec<Line>,
    /// 有时间，能跟着唱走。
    pub timed: bool,
}

impl Words {
    /// 歌旁边专门放的歌词文件。
    pub fn beside(song: &Path) -> Option<Words> {
        sidecar_path(song).and_then(|p| Words::read(&p))
    }

    /// 旁边的文件优先，那是专门放的。
    pub fn of(song: &Path, tags: &Tags) -> Option<Words> {
        if let Some(w) = Words::beside(song) {
            return Some(w);
        }
        let mut fixed = Tags::default();
        fixed.lyrics = tags.lyrics.as_deref().map(readable);
        fixed.synced_lyrics.clone_from(&tags.synced_lyrics);
        Words::tidy(fixed.lyrics()?)
    }

    pub fn read(file: &Path) -> Option<Words> {
        let small = std::fs::metadata(file).ok()?.len() <= MAX_BYTES as u64;
        let b = small.then(|| std::fs::read(file).ok()).flatten()?;
        // 不是 UTF-8 时，它把每个字节当成一个字符，正好交给 `readable` 重新认。
        Words::tidy(Lyrics::from_text(
            &readable(&decode_text(&b)),
            From::Sidecar,
        )?)
    }

    /// MIDI 曲子里存的歌词：每一句，和从第几微秒开始唱。
    pub fn sung(lines: &[(u64, String)]) -> Option<Words> {
        let tongue = Tongue::of(lines.iter().map(|l| l.1.as_str()));
        let lines = lines.iter().map(|(us, s)| Line {
            at: *us as f64 / 1e6,
            text: tongue.read(s),
            more: String::new(),
        });
        let lines: Vec<Line> = lines.collect();
        (!lines.is_empty()).then_some(Words { lines, timed: true })
    }

    /// 空行去掉；同一时间的两行合成一行。
    fn tidy(l: Lyrics) -> Option<Words> {
        let mut lines: Vec<Line> = Vec::new();
        for i in l.lines {
            let text = i.text.trim().to_owned();
            if text.is_empty() {
                continue;
            }
            let at = i.at.unwrap_or(0.0);
            match lines.last_mut() {
                Some(p) if l.synced && at - p.at < 0.01 => {
                    if p.more.is_empty() {
                        p.more = text;
                    } else {
                        p.more = format!("{}\n{text}", p.more);
                    }
                }
                _ => lines.push(Line {
                    at,
                    text,
                    more: String::new(),
                }),
            }
        }
        (!lines.is_empty()).then_some(Words {
            lines,
            timed: l.synced,
        })
    }

    /// `t` 秒时唱到第几行；还没开口是 `None`。
    pub fn at(&self, t: f64) -> Option<usize> {
        if !self.timed {
            return None;
        }
        self.lines
            .partition_point(|l| l.at <= t + EARLY)
            .checked_sub(1)
    }

    /// 第 `i` 行从第几秒开始。
    pub fn start(&self, i: usize) -> Option<f64> {
        self.lines.get(i).filter(|_| self.timed).map(|l| l.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tidy(s: &str) -> Words {
        Words::tidy(Lyrics::from_text(s, From::Tags).unwrap()).unwrap()
    }

    #[test]
    fn follows_the_song() {
        let w = tidy("[ti:歌]\n[00:01.00]第一句\n[00:03.00]\n[00:05.00]第二句\n");
        assert_eq!(w.lines.len(), 2);
        assert_eq!(w.at(0.5), None);
        assert_eq!(w.at(0.9), Some(0));
        assert_eq!(w.at(4.0), Some(0));
        assert_eq!(w.at(60.0), Some(1));
        assert_eq!(w.start(1), Some(5.0));
    }

    #[test]
    fn a_translation_sits_under_its_line() {
        let w = tidy("[00:01.00]Hello\n[00:02.00]World\n[00:01.00]你好\n[00:02.00]世界\n");
        let v: Vec<_> = w
            .lines
            .iter()
            .map(|l| (l.text.as_str(), l.more.as_str()))
            .collect();
        assert_eq!(v, [("Hello", "你好"), ("World", "世界")]);
    }

    #[test]
    fn midi_words_in_gbk() {
        let raw = |s: &str| -> String {
            let (b, ..) = encoding_rs::GB18030.encode(s);
            b.iter().map(|&b| char::from(b)).collect()
        };
        let lines = [(0, raw("第一句")), (1_500_000, raw("月亮代表我的心"))];
        let w = Words::sung(&lines).unwrap();
        assert_eq!(
            (w.lines[1].text.as_str(), w.start(1)),
            ("月亮代表我的心", Some(1.5))
        );
        assert_eq!(Words::sung(&[]), None);
    }

    #[test]
    fn plain_text_has_no_times() {
        let w = tidy("第一句\n\n第二句\n");
        assert!(!w.timed);
        assert_eq!((w.lines.len(), w.at(9.0), w.start(0)), (2, None, None));
    }

    #[test]
    fn old_files_are_in_gbk() {
        let dir = std::env::temp_dir().join(format!("ariadne-lyrics-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = "[00:01.00]素胚勾勒出青花笔锋浓转淡\n[00:05.00]瓶身描绘的牡丹一如你初妆\n";
        let (gbk, ..) = encoding_rs::GB18030.encode(text);
        std::fs::write(dir.join("歌.lrc"), &gbk).unwrap();
        let w = Words::of(&dir.join("歌.mp3"), &Tags::default()).unwrap();
        assert_eq!(w.lines[1].text, "瓶身描绘的牡丹一如你初妆");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
