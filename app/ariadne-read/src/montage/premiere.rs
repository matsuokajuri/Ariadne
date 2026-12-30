//! Premiere Pro 的工程：压缩过的 XML。东西都平铺在根下面，靠编号互相指。

use std::collections::HashMap;

use roxmltree::Node;

use super::{CLIPS, CUTS, Clip, Cut, Kind, Track, What, file_name};

/// 解开以后最多这么大。
const LARGE: usize = 1 << 30;
/// 一秒这么多格。
const TICKS: f64 = 254_016_000_000.0;

type El<'a, 'i> = Node<'a, 'i>;

struct Shelf<'a, 'i> {
    /// 按 `ObjectID`、按 `ObjectUID`。
    held: HashMap<&'a str, El<'a, 'i>>,
    known: HashMap<&'a str, El<'a, 'i>>,
}

fn kid<'a, 'i>(e: El<'a, 'i>, path: &str) -> Option<El<'a, 'i>> {
    path.split('/').try_fold(e, |e, name| {
        e.children()
            .find(|k| k.is_element() && k.tag_name().name() == name)
    })
}

fn said<'a>(e: El<'a, '_>, path: &str) -> &'a str {
    kid(e, path)
        .and_then(|k| k.text())
        .unwrap_or_default()
        .trim()
}

fn number(e: El<'_, '_>, path: &str) -> Option<f64> {
    said(e, path).parse().ok().filter(|v: &f64| v.is_finite())
}

fn ticks(e: El<'_, '_>, path: &str) -> Option<f64> {
    Some(number(e, path)? / TICKS)
}

impl<'a, 'i> Shelf<'a, 'i> {
    /// 它指的那一个。
    fn get(&self, e: El<'a, 'i>) -> Option<El<'a, 'i>> {
        match e.attribute("ObjectRef") {
            Some(id) => self.held.get(id).copied(),
            None => self.known.get(e.attribute("ObjectURef")?).copied(),
        }
    }

    fn follow(&self, e: El<'a, 'i>, path: &str) -> Option<El<'a, 'i>> {
        self.get(kid(e, path)?)
    }

    /// 一串里指的每一个，照写着的先后。
    fn each(&self, e: El<'a, 'i>, path: &str, one: &str) -> Vec<El<'a, 'i>> {
        let own = kid(e, path).into_iter().flat_map(|l| l.children());
        let mut own: Vec<_> = own.filter(|k| k.tag_name().name() == one).collect();
        // 写着第几个的按它排。
        own.sort_by_key(|k| k.attribute("Index").and_then(|v| v.parse::<u32>().ok()));
        own.into_iter().filter_map(|k| self.get(k)).collect()
    }

    fn sequence(&self, s: El<'a, 'i>) -> Cut {
        let mut out = Cut {
            title: said(s, "Name").to_owned(),
            ..Cut::default()
        };
        let size = |k: &str| {
            let name = format!("MZ.Sequence.PreviewFrameSize{k}");
            let own = kid(s, "Node/Properties")?;
            said(own, &name).parse::<u32>().ok().filter(|v| *v > 0)
        };
        out.size = size("Width").zip(size("Height"));
        let groups = kid(s, "TrackGroups").into_iter().flat_map(|g| g.children());
        let (mut above, mut below) = (Vec::new(), Vec::new());
        for g in groups.filter_map(|g| self.follow(g, "Second")) {
            let sound = match g.tag_name().name() {
                "VideoTrackGroup" => false,
                "AudioTrackGroup" => true,
                _ => continue,
            };
            let step = number(g, "TrackGroup/FrameRate").filter(|v| *v > 0.0);
            if !sound && let Some(step) = step {
                out.rate = Some(TICKS / step);
            }
            if !sound && out.size.is_none() {
                let edge = said(g, "FrameRect").split(',');
                let edge: Vec<i64> = edge.filter_map(|v| v.trim().parse().ok()).collect();
                if let [l, t, r, b] = edge[..]
                    && r > l
                    && b > t
                {
                    out.size = Some(((r - l) as u32, (b - t) as u32));
                }
            }
            for t in self.each(g, "TrackGroup/Tracks", "Track") {
                let own = self.track(t, if sound { Kind::Sound } else { Kind::Video });
                if sound {
                    below.push(own);
                } else {
                    above.push(own);
                }
            }
        }
        // 画面的第一条在最下面。
        above.reverse();
        above.append(&mut below);
        out.tracks = above;
        out.marks = self.marks(s);
        out
    }

    /// 时间线上的标记，内容是一段 JSON。
    fn marks(&self, s: El<'a, 'i>) -> Vec<(f64, String)> {
        let Some(list) = self.follow(s, "MarkerOwner/Markers") else {
            return Vec::new();
        };
        let all = kid(list, "Markers").into_iter().flat_map(|l| l.children());
        let all = all.filter_map(|m| {
            let own = self.follow(m, "Second")?;
            let text = own.descendants().find(|k| k.has_tag_name("DVAMarker"))?;
            let v: serde_json::Value = serde_json::from_str(text.text()?).ok()?;
            let v = &v["DVAMarker"];
            let at = &v["mStartTime"]["ticks"];
            let at = at.as_f64().or_else(|| at.as_str()?.parse().ok())?;
            let words = ["mName", "mComment"].map(|k| v[k].as_str().unwrap_or_default().trim());
            let words: Vec<&str> = words.into_iter().filter(|w| !w.is_empty()).collect();
            Some((at / TICKS, words.join(" ")))
        });
        all.take(10_000).collect()
    }

    fn track(&self, t: El<'a, 'i>, kind: Kind) -> Track {
        let mut out = Track {
            name: String::new(),
            kind,
            clips: Vec::new(),
            off: said(t, "ClipTrack/Track/IsMuted") == "true",
        };
        let items = self.each(t, "ClipTrack/ClipItems/TrackItems", "TrackItem");
        for i in items.into_iter().take(CLIPS) {
            let Some((at, end)) = span(i, "ClipTrackItem/TrackItem") else {
                continue;
            };
            let mut c = self.clip(i);
            (c.at, c.long) = (at, end - at);
            out.clips.push(c);
        }
        let turns = self.each(t, "ClipTrack/TransitionItems/TrackItems", "TrackItem");
        for i in turns.into_iter().take(CLIPS) {
            // 转场的时间包在哪一层里，各版本不一样。
            let own = i.descendants().find(|k| k.has_tag_name("TrackItem"));
            let Some((at, end)) = own.and_then(|i| span(i, "")) else {
                continue;
            };
            out.clips.push(Clip {
                at,
                long: end - at,
                what: What::Transition,
                ..Clip::default()
            });
        }
        out
    }

    fn clip(&self, i: El<'a, 'i>) -> Clip {
        let mut out = Clip {
            off: said(i, "ClipTrackItem/IsMuted") == "true",
            ..Clip::default()
        };
        let Some(sub) = self.follow(i, "ClipTrackItem/SubClip") else {
            return out;
        };
        let master = self.follow(sub, "MasterClip");
        let mut name = said(sub, "Name").to_owned();
        if name.is_empty() {
            name = master.map_or("", |m| said(m, "Name")).to_owned();
        }
        if let Some(own) = self.follow(sub, "Clip") {
            out.from = ticks(own, "Clip/InPoint");
            let speed = number(own, "Clip/PlaybackSpeed").filter(|v| *v > 0.0);
            out.speed = speed.unwrap_or(1.0);
            if said(own, "Clip/PlayBackwards") == "true" {
                out.speed = -out.speed;
            }
            let from = self.follow(own, "Clip/Source");
            let media = from.and_then(|f| self.follow(f, "MediaSource/Media"));
            let inner = from.and_then(|f| self.follow(f, "SequenceSource/Sequence"));
            if let Some(s) = inner {
                out.what = What::Nested;
                if name.is_empty() {
                    name = said(s, "Name").to_owned();
                }
            } else if let Some(m) = media {
                let path = ["ActualMediaFilePath", "FilePath", "RelativePath"];
                let mut path = path.into_iter().map(|k| said(m, k));
                let path = path.find(|p| !p.is_empty()).unwrap_or_default();
                // 标题、颜色和别的生成的画面没有文件，这里写的是一串号码。
                let real = !path.bytes().all(|b| b.is_ascii_digit());
                if real {
                    out.media = path.to_owned();
                } else {
                    out.what = What::Title;
                }
                if name.is_empty() {
                    name = said(m, "Title").to_owned();
                }
                if name.is_empty() && real {
                    name = file_name(path);
                }
            }
        }
        out.name = name;
        out
    }
}

/// 从几秒到几秒。
fn span(e: El<'_, '_>, path: &str) -> Option<(f64, f64)> {
    let own = if path.is_empty() { e } else { kid(e, path)? };
    // 从头开始的，有的版本不写。
    let from = ticks(own, "Start").unwrap_or(0.0);
    Some((from, ticks(own, "End")?))
}

pub fn read(b: &[u8]) -> Option<Vec<Cut>> {
    let text = match b.starts_with(&[0x1F, 0x8B]) {
        true => specular_gis::codec::inflate(b, LARGE).ok()?,
        false => b.to_vec(),
    };
    let text = String::from_utf8(text).ok()?;
    let set = roxmltree::ParsingOptions {
        nodes_limit: u32::MAX,
        ..Default::default()
    };
    let own = roxmltree::Document::parse_with_options(&text, set).ok()?;
    let root = own.root_element();
    if !root.has_tag_name("PremiereData") {
        return None;
    }
    let mut shelf = Shelf {
        held: HashMap::new(),
        known: HashMap::new(),
    };
    for k in root.children().filter(Node::is_element) {
        if let Some(id) = k.attribute("ObjectID") {
            shelf.held.insert(id, k);
        }
        if let Some(id) = k.attribute("ObjectUID") {
            shelf.known.insert(id, k);
        }
    }
    let all = root.children().filter(|k| k.has_tag_name("Sequence"));
    // 最早的几版用的是 `ObjectID`。
    let all = all.filter(|s| s.has_attribute("ObjectUID") || s.has_attribute("ObjectID"));
    Some(all.take(CUTS).map(|s| shelf.sequence(s)).collect())
}
