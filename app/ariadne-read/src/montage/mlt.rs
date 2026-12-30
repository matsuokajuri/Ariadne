//! MLT 的工程：Kdenlive、Shotcut 和别的用 MLT 的剪辑软件。

use std::collections::HashMap;

use super::{CUTS, Clip, Cut, Kind, Track, What, file_name};
use crate::office::xml::{El, Node, number};

/// 元素里 `<property name="…">` 的字。
fn prop<'a>(e: &'a Node, name: &str) -> Option<&'a str> {
    let p = e.all("property").find(|p| p.at("name") == Some(name))?;
    Some(p.text.trim()).filter(|t| !t.is_empty())
}

pub fn maker(root: &El) -> &'static str {
    let mut all = Vec::new();
    root.find_all("property", &mut all);
    let has = |head: &str| {
        let mut names = all.iter().filter_map(|p| p.at("name"));
        names.any(|n| n.starts_with(head))
    };
    match () {
        () if has("kdenlive:") => "Kdenlive",
        () if has("shotcut") => "Shotcut",
        () => "MLT",
    }
}

struct Doc<'a> {
    rate: f64,
    held: HashMap<&'a str, &'a El>,
    /// 素材箱里起的名字，按 Kdenlive 的编号。
    names: HashMap<&'a str, &'a str>,
}

pub fn read(root: &El) -> Option<Vec<Cut>> {
    if !root.is("mlt") && !root.is("westley") {
        return None;
    }
    let profile = root.kid("profile");
    let of = |n: &str| profile.and_then(|p| p.num(n)).filter(|v| *v > 0.0);
    let mut doc = Doc {
        rate: of("frame_rate_num").unwrap_or(25.0) / of("frame_rate_den").unwrap_or(1.0),
        held: HashMap::new(),
        names: HashMap::new(),
    };
    doc.hold(root, 0);
    let size = of("width").zip(of("height"));
    let size = size.map(|(w, h)| (w as u32, h as u32));
    let mut lines: Vec<&El> = Vec::new();
    root.find_all("tractor", &mut lines);
    // Kdenlive 23.04 起每条序列一个，写着自己的编号；别的软件最后一个就是。
    let own = |t: &&El| {
        prop(t, "kdenlive:uuid").is_some() && prop(t, "kdenlive:projectTractor").is_none()
    };
    let marked: Vec<&El> = lines.iter().copied().filter(own).collect();
    let lines = match marked.is_empty() {
        false => marked,
        true => lines.last().copied().into_iter().collect(),
    };
    let mut cuts = Vec::new();
    for t in lines.into_iter().take(CUTS) {
        let title = [
            prop(t, "kdenlive:clipname"),
            t.at("title"),
            root.at("title"),
        ];
        cuts.push(Cut {
            title: title
                .into_iter()
                .flatten()
                .next()
                .unwrap_or_default()
                .into(),
            rate: Some(doc.rate),
            size,
            tracks: doc.tracks(t),
            ..Cut::default()
        });
    }
    // 只有一串片段、没有轨道的。
    if cuts.is_empty() {
        let list = root.kids.iter().rfind(|k| k.is("playlist"))?;
        cuts.push(Cut {
            rate: Some(doc.rate),
            size,
            tracks: vec![Track {
                clips: doc.list(list),
                ..Track::default()
            }],
            ..Cut::default()
        });
    }
    Some(cuts)
}

impl<'a> Doc<'a> {
    fn hold(&mut self, e: &'a El, deep: usize) {
        for k in &e.kids {
            if let Some(id) = k.at("id") {
                self.held.insert(id, k);
            }
            let named = prop(k, "kdenlive:id").zip(prop(k, "kdenlive:clipname"));
            if let Some((id, name)) = named {
                self.names.entry(id).or_insert(name);
            }
            if deep < 20 && !k.is("property") {
                self.hold(k, deep + 1);
            }
        }
    }

    /// 帧数，或者 `00:00:04.960`；早先的小数点写成逗号。
    fn time(&self, v: &str) -> Option<f64> {
        if !v.contains(':') {
            return Some(number(v)? / self.rate);
        }
        let v = v.replace(',', ".");
        let mut s = 0.0;
        for part in v.split(':') {
            s = s * 60.0 + number(part)?;
        }
        Some(s)
    }

    fn at(&self, e: &Node, name: &str) -> Option<f64> {
        self.time(e.at(name)?)
    }

    fn tracks(&self, t: &'a El) -> Vec<Track> {
        let list = t.kid("multitrack").unwrap_or(t);
        let (mut seen, mut heard) = (Vec::new(), Vec::new());
        let mut kdenlive = false;
        for k in list.all("track") {
            let id = k.at("producer").unwrap_or_default();
            let Some(e) = self.held.get(id) else { continue };
            // 垫在最下面的黑底不算。
            if id == "background" || id.contains("black") || !(e.is("playlist") || e.is("tractor"))
            {
                continue;
            }
            let hide = k.at("hide").unwrap_or_default();
            let mut one = Track {
                off: hide == "both",
                ..Track::default()
            };
            let name = ["kdenlive:track_name", "shotcut:name"];
            one.name = (name.iter().find_map(|n| prop(e, n))).map_or_else(String::new, Into::into);
            let mut sound = hide == "video" && prop(e, "shotcut:video").is_none();
            sound |= prop(e, "kdenlive:audio_track").is_some_and(|v| v != "0");
            sound |= prop(e, "shotcut:audio").is_some_and(|v| v != "0");
            if e.is("tractor") {
                // Kdenlive 一条轨道存成两串，接头的地方重叠。
                kdenlive = true;
                let inner = e.kid("multitrack").unwrap_or(e);
                let both: Vec<&El> = inner.all("track").collect();
                let quiet = |k: &&El| k.at("hide") == Some("video");
                sound |= !both.is_empty() && both.iter().all(quiet);
                for k in both {
                    let list = k.at("producer").and_then(|p| self.held.get(p));
                    let list = list.filter(|p| p.is("playlist"));
                    one.clips
                        .extend(list.into_iter().flat_map(|p| self.list(p)));
                }
                one.clips.sort_by(|a, b| a.at.total_cmp(&b.at));
            } else {
                one.clips = self.list(e);
            }
            if sound {
                one.kind = Kind::Sound;
                heard.push(one);
            } else {
                seen.push(one);
            }
        }
        // 先写的在下面；Kdenlive 的声音也是。
        seen.reverse();
        if kdenlive {
            heard.reverse();
        }
        seen.append(&mut heard);
        seen
    }

    fn list(&self, p: &'a El) -> Vec<Clip> {
        let mut out = Vec::new();
        let mut at = 0.0;
        for k in &p.kids {
            if k.is("blank") {
                at += self.at(k, "length").unwrap_or(0.0);
                continue;
            }
            if !k.is("entry") {
                continue;
            }
            let own = k.at("producer").and_then(|p| self.held.get(p)).copied();
            let own = own.or_else(|| k.kids.iter().find(|k| !k.is("property") && !k.is("filter")));
            let bound = |n: &str| {
                self.at(k, n)
                    .or_else(|| self.at(own?, n))
                    .or_else(|| self.time(prop(own?, if n == "out" { "length" } else { n })?))
            };
            let from = bound("in").unwrap_or(0.0);
            // 写的是最后一帧，不是它后面。
            let to = bound("out").unwrap_or(from) + 1.0 / self.rate;
            let mut c = own.map(|o| self.clip(o)).unwrap_or_default();
            c.at = at;
            c.long = to - from;
            c.from = (c.what == What::Shot).then_some(from);
            at += c.long;
            out.push(c);
        }
        out
    }

    fn clip(&self, o: &El) -> Clip {
        let service = prop(o, "mlt_service").unwrap_or_default();
        let resource = prop(o, "resource").unwrap_or_default();
        let bin = prop(o, "kdenlive:id").and_then(|id| self.names.get(id));
        let mut c = Clip::default();
        if o.is("tractor") {
            c.what = match prop(o, "shotcut:transition") {
                Some(_) => What::Transition,
                None => What::Nested,
            };
        } else if matches!(
            service,
            "kdenlivetitle" | "qtext" | "pango" | "color" | "colour" | "noise" | "count"
        ) {
            c.what = What::Title;
        } else {
            // 变速的写成 `2:文件`。
            let warp = prop(o, "warp_speed").and_then(number);
            let file = match (service, resource.split_once(':')) {
                ("timewarp" | "framebuffer", Some((_, f))) if warp.is_some() => f,
                _ => resource,
            };
            c.speed = warp.unwrap_or(1.0);
            let file = prop(o, "kdenlive:originalurl").unwrap_or(file);
            c.media = file.to_owned();
        }
        let name = [
            prop(o, "kdenlive:clipname"),
            bin.copied(),
            prop(o, "shotcut:caption"),
            o.at("title"),
        ];
        let name = name.into_iter().flatten().next().map(str::to_owned);
        c.name = name.unwrap_or_else(|| match c.what {
            What::Shot => file_name(&c.media),
            What::Transition => String::new(),
            _ => resource.to_owned(),
        });
        c
    }
}
