//! 剪辑工程：OpenTimelineIO、Final Cut Pro（FCPXML 和更早的 XML，Premiere Pro 也导出这种）、
//! EDL、Kdenlive、Shotcut、Pitivi、OpenShot、Camtasia、Movie Maker、Premiere Pro、After Effects 的工程，
//! 剪映和 CapCut 的草稿。
//!
//! 画成一条时间线：一条轨道一行，片段按时间摆开，写着名字、用素材的哪一段；后面一页是
//! 片段的清单。只看怎么剪的，不去找素材，也不播放。

mod after;
pub mod draw;
mod json;
mod lines;
mod mlt;
mod premiere;
mod xml;

use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::office::xml::parse;

/// 最多读几条时间线、每条最多几个片段。
const CUTS: usize = 200;
const CLIPS: usize = 50_000;

/// 一条时间线。
#[derive(Clone, Debug, Default, PartialEq)]
struct Cut {
    title: String,
    /// 每秒几帧。
    rate: Option<f64>,
    size: Option<(u32, u32)>,
    /// 时间码从几秒起。
    start: f64,
    /// 从上往下。
    tracks: Vec<Track>,
    /// 标记：在几秒、写的什么。
    marks: Vec<(f64, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Track {
    name: String,
    kind: Kind,
    clips: Vec<Clip>,
    off: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Kind {
    #[default]
    Video,
    Sound,
    Words,
}

/// 一个片段。时间都是秒，从时间线的开头算。
#[derive(Clone, Debug, PartialEq)]
struct Clip {
    name: String,
    at: f64,
    long: f64,
    /// 从素材的几秒处用起。
    from: Option<f64>,
    speed: f64,
    /// 素材在哪儿。
    media: String,
    what: What,
    off: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum What {
    #[default]
    Shot,
    /// 标题、字幕和生成的画面。
    Title,
    /// 里面是另一条时间线。
    Nested,
    Transition,
}

impl Default for Clip {
    fn default() -> Clip {
        Clip {
            name: String::new(),
            at: 0.0,
            long: 0.0,
            from: None,
            speed: 1.0,
            media: String::new(),
            what: What::Shot,
            off: false,
        }
    }
}

impl Cut {
    fn long(&self) -> f64 {
        let clips = self.tracks.iter().flat_map(|t| &t.clips);
        clips.map(|c| c.at + c.long).fold(0.0, f64::max)
    }

    fn count(&self) -> usize {
        self.tracks.iter().map(|t| t.clips.len()).sum()
    }

    /// 不合理的时间去掉；没有名字的轨道编上号。
    fn settle(&mut self) {
        let mut left = CLIPS;
        for t in &mut self.tracks {
            t.clips.retain(|c| {
                c.at.is_finite() && c.long.is_finite() && c.long > 0.0 && c.at.abs() < 1e7
            });
            t.clips.truncate(left);
            left -= t.clips.len();
        }
        // 开头以前的部分切掉。
        for c in self.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if c.at < 0.0 {
                c.long += c.at;
                c.from = c.from.map(|f| f - c.at * c.speed);
                c.at = 0.0;
            }
        }
        for t in &mut self.tracks {
            t.clips.retain(|c| c.long > 0.0);
        }
        self.tracks
            .retain(|t| !t.clips.is_empty() || !t.name.is_empty());
        self.marks
            .retain(|m| m.0.is_finite() && (0.0..1e7).contains(&m.0));
        let total = |k| self.tracks.iter().filter(|t| t.kind == k).count();
        let (videos, words) = (total(Kind::Video), total(Kind::Words));
        let (mut v, mut a, mut w) = (0, 0, 0);
        for t in &mut self.tracks {
            // 画面从下往上数，声音从上往下数。
            let name = match t.kind {
                Kind::Video => {
                    v += 1;
                    format!("V{}", videos + 1 - v)
                }
                Kind::Sound => {
                    a += 1;
                    format!("A{a}")
                }
                Kind::Words => {
                    w += 1;
                    format!("T{}", words + 1 - w)
                }
            };
            if t.name.trim().is_empty() {
                t.name = name;
            }
        }
    }
}

/// 路径或地址最后一段的名字。
fn file_name(path: &str) -> String {
    let last = path.trim_end_matches(['/', '\\']);
    let last = last.rsplit(['/', '\\']).next().unwrap_or_default();
    crate::office::link::percent(last)
}

/// 素材的地址，写成人看的路径。
fn place(url: &str) -> String {
    let Some(rest) = url.strip_prefix("file://") else {
        return url.to_owned();
    };
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let path = crate::office::link::percent(rest);
    let b = path.as_bytes();
    match b {
        [b'/', c, b':', ..] if c.is_ascii_alphabetic() => path[1..].replace('/', "\\"),
        _ => path,
    }
}

/// 不是文字的，和太大、不必先认编码的工程。
fn packed(name: &str, b: &[u8]) -> Option<(&'static str, Vec<Cut>)> {
    match name.rsplit('.').next().unwrap_or_default() {
        "prproj" => Some(("Premiere Pro", premiere::read(b)?)),
        "aep" | "aepx" => Some(("After Effects", after::read(b)?)),
        _ => None,
    }
}

/// 认得的工程：是什么、有哪几条时间线。
fn read(name: &str, text: &str) -> Option<(&'static str, Vec<Cut>)> {
    let ext = name.rsplit('.').next().unwrap_or_default();
    match ext {
        "osp" => Some(("OpenShot", json::openshot(text)?)),
        "tscproj" => Some(("Camtasia", json::camtasia(text)?)),
        "wlmp" => Some(("Windows Movie Maker", xml::maker(&parse(text)?)?)),
        "otio" => Some(("OpenTimelineIO", json::otio(text)?)),
        "json" => Some((t!("剪映草稿"), json::draft(text)?)),
        "edl" => Some(("EDL", lines::edl(text)?)),
        "mlt" | "kdenlive" => {
            let root = parse(text)?;
            Some((mlt::maker(&root), mlt::read(&root)?))
        }
        "xges" => Some(("Pitivi", xml::ges(&parse(text)?)?)),
        "fcpxml" => Some(("Final Cut Pro", xml::fcpx(&parse(text)?)?)),
        "xml" => Some(("Final Cut Pro XML", xml::fcp(&parse(text)?)?)),
        _ => None,
    }
}

fn name(source: &Source) -> String {
    let own = source.path().file_name().unwrap_or_default();
    own.to_string_lossy().to_lowercase()
}

/// 像不像：有几种用的扩展名，别的文件也在用。
pub fn like(source: &Source) -> bool {
    let name = name(source);
    let has = |w: &str| {
        let b = source.bytes();
        memchr::memmem::find(&b[..b.len().min(4096)], w.as_bytes()).is_some()
    };
    match name.rsplit('.').next().unwrap_or_default() {
        "otio" | "edl" | "mlt" | "kdenlive" | "xges" | "fcpxml" | "osp" | "wlmp" | "tscproj" => {
            true
        }
        "prproj" | "aep" | "aepx" => true,
        "json" => matches!(&*name, "draft_content.json" | "draft_info.json"),
        "xml" => has("<xmeml"),
        _ => false,
    }
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let name = name(source);
    let time = std::time::Instant::now();
    let (what, mut cuts) = match packed(&name, source.bytes()) {
        Some(p) => p,
        None => {
            let text = crate::plain::source_file(source, false).ok()?;
            read(&name, &text.head_text(usize::MAX))?
        }
    };
    cuts.truncate(CUTS);
    for c in &mut cuts {
        c.settle();
    }
    cuts.retain(|c| c.count() > 0);
    if cuts.is_empty() {
        return Some(Err(crate::told(t!("工程中没有片段"))));
    }
    facts(source, what, &cuts);
    Some(specular_decode::drawing_session(
        Arc::clone(source),
        draw::scene(what, &cuts),
        Format::Dwg,
        time.elapsed().as_secs_f64() * 1e3,
    ))
}

/// 信息面板里的几项，说的是第一条时间线。
fn facts(source: &Arc<Source>, what: &str, cuts: &[Cut]) {
    use crate::facts::{Facts, put, trim};
    let cut = &cuts[0];
    let mut rows = vec![(t!("类型").to_owned(), what.to_owned())];
    let mut add = |name: &str, v: String| rows.push((name.to_owned(), v));
    if cuts.len() > 1 {
        add(t!("时间线"), cuts.len().to_string());
    }
    add(t!("时长"), draw::clock(cut.long(), None));
    if let Some((w, h)) = cut.size {
        add(t!("分辨率"), format!("{w} × {h}"));
    }
    if let Some(r) = cut.rate {
        add(t!("帧率"), format!("{} fps", trim(r, 3)));
    }
    add(t!("轨道"), cut.tracks.len().to_string());
    add(t!("片段"), cut.count().to_string());
    let title = t!("剪辑工程").to_owned();
    put(source, Facts { title, rows });
}

#[cfg(test)]
mod tests;
