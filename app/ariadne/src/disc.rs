//! 影碟：DVD、蓝光、VCD，文件夹和光盘映像都行。一张盘当一个文件打开，里面的每部影片是一个
//! “标题”，先放最长的那部，别的列在侧栏的目录里。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use ariadne_lang::{t, tf};
use specular_core::Source;
use specular_video::disc::{Disc, Kind, Refusal, Title};

use crate::{cue, files};

/// 挑了哪部影片；没挑过的放最长的。
static PICKED: LazyLock<Mutex<HashMap<PathBuf, usize>>> = LazyLock::new(Mutex::default);

/// 一张盘里有哪些影片，正放着哪一部。
#[derive(Clone, Debug, PartialEq)]
pub struct Titles {
    pub kind: &'static str,
    pub names: Vec<(String, Duration)>,
    pub at: usize,
    /// 放完接着放的，剧集才有。
    pub next: Option<usize>,
}

/// 不看里面、只看名字，可能是影碟的：文件夹，和这几种文件。
pub fn maybe(p: &Path) -> bool {
    let known = |e: &str| matches!(e, "iso" | "udf" | "ifo" | "bup" | "mpls" | "bdmv" | "cue");
    let other = |e: &str| matches!(e, "img" | "bin" | "mdf" | "mpl" | "bdm");
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
    ext.is_some_and(|e| known(&e) || other(&e)) || p.is_dir()
}

/// 文件夹是一张影碟。
pub fn is_folder(p: &Path) -> bool {
    p.is_dir() && specular_video::disc::is_disc(p)
}

/// 影碟自己的目录文件：指着整张盘，不和旁边的片段文件一起换着看。
pub fn is_index(p: &Path) -> bool {
    let index = |e: &str| {
        ["ifo", "bup", "mpls", "mpl", "bdmv", "bdm"]
            .iter()
            .any(|i| e.eq_ignore_ascii_case(i))
    };
    p.extension().is_some_and(|e| index(&e.to_string_lossy())) && specular_video::disc::is_disc(p)
}

/// 打开的是影碟里面的目录文件或者文件夹：旁边的都是同一张盘的。
pub fn is_inside(p: &Path) -> bool {
    is_index(p) || name(p).is_some() && is_folder(p)
}

/// 光盘映像里有影片。要读文件，不要在界面的线程上问。
pub fn is_film(p: &Path) -> bool {
    Disc::open(p).is_ok()
}

/// .cue 指着的映像，里面有影片的才算。
pub fn of_cue(p: &Path) -> Option<PathBuf> {
    if !cue::is(p) {
        return None;
    }
    cue::image(p).filter(|i| is_film(i))
}

/// 影碟的名字：指着里面的文件夹、目录文件时，说外面那个文件夹的。
pub fn name(p: &Path) -> Option<String> {
    let n = files::name(p).to_uppercase();
    let inner = [
        "VIDEO_TS",
        "VIDEO_TS.IFO",
        "BDMV",
        "INDEX.BDMV",
        "MOVIEOBJECT.BDMV",
        "MPEGAV",
        "MPEG2",
    ];
    if n.is_empty() {
        // 光驱本身，`D:\`。
        return Some(p.display().to_string());
    }
    if !inner.contains(&&*n) {
        return None;
    }
    let mut up = p.ancestors().skip(1).map(files::name);
    up.find(|n| !n.is_empty() && !inner.contains(&&*n.to_uppercase()))
}

pub fn pick(p: &Path, n: usize) {
    if let Ok(mut all) = PICKED.lock() {
        all.insert(p.to_owned(), n);
    }
}

pub fn picked(p: &Path) -> Option<usize> {
    PICKED.lock().ok()?.get(p).copied()
}

/// 打开影碟里挑好的那部影片。不是影碟就是 `None`。
pub fn open(p: &Path) -> Option<Result<(Source, Titles), String>> {
    if !maybe(p) {
        return None;
    }
    let image = match p.extension() {
        Some(e) if e.eq_ignore_ascii_case("cue") => Some(of_cue(p)?),
        _ => None,
    };
    let at = image.as_deref().unwrap_or(p);
    if !specular_video::disc::is_disc(at) {
        return None;
    }
    let disc = match Disc::open(at) {
        Ok(d) => d,
        // 这几种扩展名别的文件也用。
        Err(Refusal::NoFilm) if !at.is_dir() && !says_disc(at) => return None,
        Err(e) => return Some(Err(why(e))),
    };
    let n = picked(p).unwrap_or(disc.main).min(disc.titles.len() - 1);
    let titles = Titles {
        kind: match disc.kind {
            Kind::Dvd => "DVD",
            Kind::BluRay => "Blu-ray",
            Kind::Vcd => "VCD",
        },
        names: disc.titles.iter().map(|t| (called(t), length(t))).collect(),
        at: n,
        next: next(&disc.titles, n),
    };
    Some(disc.source(n, p).map(|s| (s, titles)).map_err(why))
}

fn says_disc(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
    ext.is_some_and(|e| matches!(&*e, "iso" | "udf" | "ifo" | "mpls" | "bdmv"))
}

fn why(e: Refusal) -> String {
    match e {
        Refusal::NoFilm => t!("此光盘或光盘映像中没有可播放的视频").into(),
        Refusal::Protected => t!("此光盘带有防拷贝保护，无法播放").into(),
        Refusal::Damaged => t!("光盘的目录数据不完整或已损坏，无法播放").into(),
        Refusal::Io(e) => ariadne_read::explain(&e.into()),
    }
}

fn length(t: &Title) -> Duration {
    Duration::from_micros(t.length_us.max(0) as u64)
}

fn called(t: &Title) -> String {
    match t.angles {
        0 | 1 => tf!("标题 {n}", n = t.number),
        _ => tf!("标题 {n}，视角 {angle}", n = t.number, angle = t.angle),
    }
}

/// 差不多长的几部是剧集，一集接一集；正片放完不接着放花絮。
fn next(all: &[Title], at: usize) -> Option<usize> {
    let own = &all[at];
    let i = (at + 1..all.len()).find(|&i| {
        let t = &all[i];
        t.number > own.number && (t.angles < 2 || t.angle == own.angle.min(t.angles))
    })?;
    let (a, b) = (own.length_us, all[i].length_us);
    (a.min(b) * 3 > a.max(b) * 2).then_some(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(number: u32, minutes: i64) -> Title {
        let mut t = Title::default();
        t.number = number;
        t.length_us = minutes * 60_000_000;
        t
    }

    #[test]
    fn episodes_go_on() {
        let series = [title(1, 24), title(2, 23), title(3, 25), title(4, 2)];
        assert_eq!(next(&series, 0), Some(1));
        assert_eq!(next(&series, 1), Some(2));
        assert_eq!(next(&series, 2), None);
        assert_eq!(next(&series, 3), None);
        // 正片后面的花絮不接着放。
        assert_eq!(next(&[title(1, 110), title(2, 20)], 0), None);
    }

    #[test]
    fn names_people_know() {
        let n = |p: &str| name(Path::new(p));
        assert_eq!(n("films/Totoro/VIDEO_TS"), Some("Totoro".into()));
        assert_eq!(
            n("films/Totoro/VIDEO_TS/VIDEO_TS.IFO"),
            Some("Totoro".into())
        );
        assert_eq!(n("films/Totoro/bdmv/index.bdmv"), Some("Totoro".into()));
        assert_eq!(n("films/Totoro"), None);
        assert_eq!(n("films/Totoro.iso"), None);
    }

    #[test]
    fn what_may_be_a_disc() {
        for (p, yes) in [("a.iso", true), ("a.IFO", true), ("a.mp4", false)] {
            assert_eq!(maybe(Path::new(p)), yes, "{p}");
        }
        assert!(is_index(Path::new("x/VIDEO_TS/VTS_01_0.IFO")));
        assert!(!is_index(Path::new("x/a.iso")));
        assert!(!is_index(Path::new("x/VIDEO_TS/VTS_01_1.VOB")));
    }
}
