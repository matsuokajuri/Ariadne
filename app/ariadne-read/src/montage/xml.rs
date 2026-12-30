//! Final Cut Pro 的两种 XML（FCPXML，和 7 以前、Premiere Pro 也会导出的 `xmeml`），
//! 还有 Pitivi 的工程。

use std::collections::{BTreeMap, HashMap};

use super::{CLIPS, CUTS, Clip, Cut, Kind, Track, What, file_name, place};
use crate::office::xml::{El, Node, number};

// ───────────── FCPXML ─────────────

/// `1001/30000s`、`5s`。
fn time(v: &str) -> Option<f64> {
    let v = v.trim().trim_end_matches('s');
    match v.split_once('/') {
        Some((a, b)) => Some(number(a)? / number(b).filter(|b| *b != 0.0)?),
        None => number(v),
    }
}

fn at(e: &Node, name: &str) -> Option<f64> {
    time(e.at(name)?)
}

struct Shelf<'a> {
    /// 素材、格式、效果、合成片段，按编号。
    held: HashMap<&'a str, &'a El>,
    count: usize,
}

/// 主线是零，上面的正、下面的负。
type Lanes = BTreeMap<i32, Vec<(Clip, bool)>>;

pub fn fcpx(root: &El) -> Option<Vec<Cut>> {
    if !root.is("fcpxml") {
        return None;
    }
    let mut shelf = Shelf {
        held: HashMap::new(),
        count: 0,
    };
    if let Some(r) = root.kid("resources") {
        for k in &r.kids {
            if let Some(id) = k.at("id") {
                shelf.held.insert(id, k);
            }
        }
    }
    let mut cuts = Vec::new();
    let mut projects = Vec::new();
    root.find_all("project", &mut projects);
    for p in projects.into_iter().take(CUTS) {
        if let Some(s) = p.kid("sequence") {
            cuts.push(shelf.sequence(s, p.at("name").unwrap_or_default()));
        }
    }
    // 合成片段里面的。
    for k in root.kid("resources").into_iter().flat_map(|r| &r.kids) {
        if let Some(s) = k.kid("sequence").filter(|_| cuts.len() < CUTS) {
            cuts.push(shelf.sequence(s, k.at("name").unwrap_or_default()));
        }
    }
    Some(cuts)
}

impl Shelf<'_> {
    fn sequence(&mut self, s: &El, title: &str) -> Cut {
        let mut c = Cut {
            title: title.to_owned(),
            start: at(s, "tcStart").unwrap_or(0.0),
            ..Cut::default()
        };
        if let Some(f) = s.at("format").and_then(|f| self.held.get(f)) {
            let long = at(f, "frameDuration").filter(|d| *d > 0.0);
            c.rate = long.map(|d| 1.0 / d);
            let side = |n: &str| {
                f.num(n)
                    .filter(|v| (1.0..1e6).contains(v))
                    .map(|v| v as u32)
            };
            c.size = side("width").zip(side("height"));
        }
        let mut lanes = Lanes::new();
        if let Some(spine) = s.kid("spine") {
            // 主线上写的是时间码，从头一帧的算起。
            self.row(spine, (-c.start, 0), &mut lanes, &mut c.marks, 0);
        }
        // 上面的先画；声音单独放到下面。
        let mut below = Vec::new();
        for (_, list) in lanes.into_iter().rev() {
            let (heard, seen): (Vec<_>, Vec<_>) = list.into_iter().partition(|c| c.1);
            for (list, kind) in [(seen, Kind::Video), (heard, Kind::Sound)] {
                if list.is_empty() {
                    continue;
                }
                let words = list.iter().all(|c| c.0.what == What::Title);
                let t = Track {
                    kind: if words { Kind::Words } else { kind },
                    clips: list.into_iter().map(|c| c.0).collect(),
                    ..Track::default()
                };
                match kind {
                    Kind::Sound => below.push(t),
                    _ => c.tracks.push(t),
                }
            }
        }
        c.tracks.append(&mut below);
        c
    }

    /// 一条故事线：一个接一个，写了从哪儿起的照写的。
    fn row(
        &mut self,
        spine: &El,
        (base, lane): (f64, i32),
        lanes: &mut Lanes,
        marks: &mut Vec<(f64, String)>,
        deep: usize,
    ) {
        // 没有写从哪儿起的，接着上一个。
        let mut next = if deep == 0 { -base } else { 0.0 };
        for k in &spine.kids {
            let from = at(k, "offset").unwrap_or(next);
            let long = at(k, "duration").unwrap_or(0.0);
            self.one(k, (base + from, lane), lanes, marks, deep);
            if !k.is("transition") {
                next = from + long;
            }
        }
    }

    fn one(
        &mut self,
        k: &El,
        (from, lane): (f64, i32),
        lanes: &mut Lanes,
        marks: &mut Vec<(f64, String)>,
        deep: usize,
    ) {
        if deep > 30 || self.count > CLIPS {
            return;
        }
        // 几个备选里头一个是选中的。
        if k.is("audition") {
            if let Some(f) = k.kids.iter().find(|k| k.at("duration").is_some()) {
                self.one(f, (from, lane), lanes, marks, deep + 1);
            }
            return;
        }
        let what = match &*k.name {
            "asset-clip" | "clip" | "video" | "audio" => What::Shot,
            "title" => What::Title,
            "ref-clip" | "sync-clip" | "mc-clip" => What::Nested,
            "transition" => What::Transition,
            "gap" => What::Shot,
            _ => return,
        };
        let start = at(k, "start");
        if !k.is("gap") {
            let one = self.clip(k, from, start, what);
            lanes.entry(lane).or_default().push(one);
            self.count += 1;
        }
        // 连在上面的：从自己的时间换算过来。
        let base = from - start.unwrap_or(0.0);
        for c in &k.kids {
            let own = c.at("lane").and_then(|l| l.trim().parse::<i32>().ok());
            let off = at(c, "offset").unwrap_or(0.0);
            match (own, &*c.name) {
                (Some(l), "spine") => self.row(c, (base + off, lane + l), lanes, marks, deep + 1),
                (Some(l), _) => self.one(c, (base + off, lane + l), lanes, marks, deep + 1),
                (None, "marker" | "chapter-marker") => {
                    let said = c.at("value").unwrap_or_default().to_owned();
                    marks.push((base + at(c, "start").unwrap_or(0.0), said));
                }
                _ => {}
            }
        }
    }

    fn clip(&self, k: &El, from: f64, start: Option<f64>, what: What) -> (Clip, bool) {
        let mut c = Clip {
            name: k.at("name").unwrap_or_default().trim().to_owned(),
            at: from,
            long: at(k, "duration").unwrap_or(0.0),
            from: start.filter(|_| what != What::Transition),
            what,
            off: k.flag("enabled") == Some(false),
            ..Clip::default()
        };
        let mut heard = k.is("audio");
        match what {
            What::Title => {
                // 标题里真正写的字。
                let said: Vec<String> = k.all("text").map(|t| t.words()).collect();
                let said = said.join(" ").trim().to_owned();
                if !said.is_empty() {
                    c.name = said;
                }
                c.from = None;
            }
            What::Transition => {}
            _ => {
                let inner = || k.find("video").or_else(|| k.find("audio"));
                let id = k.at("ref").or_else(|| inner()?.at("ref"));
                let asset = id.and_then(|id| self.held.get(id));
                if let Some(a) = asset.filter(|a| a.is("asset")) {
                    let src = a.at("src").or_else(|| a.kid("media-rep")?.at("src"));
                    c.media = src.map(place).unwrap_or_default();
                    heard |= a.at("hasVideo").is_none() && a.flag("hasAudio") == Some(true);
                }
                heard |= k.is("clip") && k.find("video").is_none() && k.find("audio").is_some();
                if c.name.is_empty() {
                    c.name = file_name(&c.media);
                }
            }
        }
        // 变速：时间对照表头尾的两点。
        if let Some(m) = k.kid("timeMap") {
            let dots: Vec<(f64, f64)> = (m.all("timept"))
                .filter_map(|p| Some((at(p, "time")?, at(p, "value")?)))
                .collect();
            if let [a, .., b] = dots[..]
                && b.0 > a.0
            {
                c.speed = (b.1 - a.1) / (b.0 - a.0);
            }
        }
        (c, heard)
    }
}

// ───────────── Final Cut Pro 7 的 XML ─────────────

fn said<'a>(e: &'a Node, path: &str) -> &'a str {
    e.down(path).map_or("", |k| k.text.trim())
}

fn rate(e: &Node) -> Option<f64> {
    let r = e.kid("rate")?;
    let base = number(said(r, "timebase")).filter(|b| (1.0..1000.0).contains(b))?;
    let slow = said(r, "ntsc").eq_ignore_ascii_case("true");
    Some(if slow { base * 1000.0 / 1001.0 } else { base })
}

pub fn fcp(root: &El) -> Option<Vec<Cut>> {
    if !root.is("xmeml") {
        return None;
    }
    let mut files = Vec::new();
    root.find_all("file", &mut files);
    // 头一次出现时写全，后面只写编号。
    let mut held: HashMap<&str, &El> = HashMap::new();
    for f in files.into_iter().filter(|f| !f.kids.is_empty()) {
        held.entry(f.at("id").unwrap_or_default()).or_insert(f);
    }
    let mut all = Vec::new();
    root.find_all("sequence", &mut all);
    let all = all.into_iter().filter(|s| s.kid("media").is_some());
    Some(all.take(CUTS).map(|s| sequence(s, &held)).collect())
}

fn sequence(s: &El, held: &HashMap<&str, &El>) -> Cut {
    let own = rate(s).unwrap_or(25.0);
    let mut c = Cut {
        title: said(s, "name").to_owned(),
        rate: Some(own),
        start: number(said(s, "timecode/frame")).unwrap_or(0.0) / own,
        ..Cut::default()
    };
    let size = s.down("media/video/format/samplecharacteristics");
    let side = |n: &str| size.and_then(|e| number(said(e, n))).map(|v| v as u32);
    c.size = side("width").zip(side("height"));
    for m in s.all("marker") {
        let at = number(said(m, "in")).unwrap_or(0.0) / own;
        c.marks.push((at, said(m, "name").to_owned()));
    }
    let tracks = |kind| {
        let e = s.down(kind).into_iter();
        e.flat_map(|e| e.kids.iter().filter(|k| k.is("track")))
    };
    for t in tracks("media/video") {
        c.tracks.push(track(t, own, Kind::Video, held));
    }
    c.tracks.reverse();
    for t in tracks("media/audio") {
        c.tracks.push(track(t, own, Kind::Sound, held));
    }
    c
}

fn track(t: &El, rate: f64, kind: Kind, held: &HashMap<&str, &El>) -> Track {
    let no = |e: &El| said(e, "enabled").eq_ignore_ascii_case("false");
    let mut out = Track {
        kind,
        off: no(t),
        ..Track::default()
    };
    for k in &t.kids {
        let what = match &*k.name {
            "clipitem" if k.kid("sequence").is_some() => What::Nested,
            "clipitem" => What::Shot,
            "generatoritem" => What::Title,
            "transitionitem" => What::Transition,
            _ => continue,
        };
        let num = |n: &str| number(said(k, n));
        let (from, to) = (num("in").unwrap_or(0.0), num("out").unwrap_or(0.0));
        let (start, end) = (num("start").unwrap_or(-1.0), num("end").unwrap_or(-1.0));
        // 挨着转场的一头写 -1：按用了素材的多长推出来。
        let (start, end) = match (start < 0.0, end < 0.0) {
            (true, true) => continue,
            (true, false) => (end - (to - from), end),
            (false, true) => (start, start + to - from),
            _ => (start, end),
        };
        let mut c = Clip {
            name: said(k, "name").to_owned(),
            at: start / rate,
            long: (end - start) / rate,
            from: (what != What::Transition).then_some(from / rate),
            what,
            off: no(k),
            ..Clip::default()
        };
        if let Some(f) = k.kid("file") {
            let f = f.at("id").and_then(|id| held.get(id)).copied().unwrap_or(f);
            c.media = place(said(f, "pathurl"));
            if c.name.is_empty() {
                c.name = said(f, "name").to_owned();
            }
        }
        if let Some(n) = k.kid("sequence").filter(|_| c.name.is_empty()) {
            c.name = said(n, "name").to_owned();
        }
        if matches!(what, What::Transition | What::Title) {
            let mut text = Vec::new();
            k.find_all("parameter", &mut text);
            let str = text.iter().find(|p| said(p, "parameterid") == "str");
            let own = str.map(|p| said(p, "value")).filter(|t| !t.is_empty());
            let name = own.or(Some(said(k, "effect/name")).filter(|t| !t.is_empty()));
            c.name = name.map_or(c.name, str::to_owned);
        }
        // 变速写成百分数。
        let mut turned = Vec::new();
        k.find_all("effect", &mut turned);
        for e in turned.iter().filter(|e| said(e, "effectid") == "timeremap") {
            let p = e
                .all("parameter")
                .find(|p| said(p, "parameterid") == "speed");
            if let Some(v) = p.and_then(|p| number(said(p, "value"))) {
                c.speed = v / 100.0;
            }
        }
        out.clips.push(c);
    }
    out
}

// ───────────── Pitivi ─────────────

/// GStreamer 的写法里某一项的字：`metadatas, name=(string)"a\ b";`。
fn field(s: &str, name: &str) -> Option<String> {
    let from = s.find(&format!("{name}=(string)"))?;
    let rest = &s[from + name.len() + 9..];
    let mut out = String::new();
    let (mut quoted, mut turned) = (false, false);
    for c in rest.chars() {
        match c {
            _ if turned => {
                out.push(c);
                turned = false;
            }
            '\\' => turned = true,
            '"' if quoted => break,
            '"' => quoted = true,
            ',' | ';' if !quoted => break,
            c => out.push(c),
        }
    }
    Some(out).filter(|s| !s.trim().is_empty())
}

pub fn ges(root: &El) -> Option<Vec<Cut>> {
    if !root.is("ges") {
        return None;
    }
    let p = root.kid("project")?;
    let line = p.kid("timeline")?;
    let ns = |e: &Node, n: &str| e.num(n).map(|v| v / 1e9);
    let mut c = Cut {
        title: (p.at("metadatas"))
            .and_then(|m| field(m, "name"))
            .unwrap_or_default(),
        ..Cut::default()
    };
    let mut layers: Vec<&El> = line.all("layer").collect();
    layers.sort_by_key(|l| l.num("priority").unwrap_or(0.0) as i64);
    let mut below = Vec::new();
    for l in layers {
        let mut seen = Track::default();
        let mut heard = Track {
            kind: Kind::Sound,
            ..Track::default()
        };
        for k in l.all("clip") {
            let what = match k.at("type-name").unwrap_or_default() {
                "GESTransitionClip" | "GESBaseTransitionClip" => What::Transition,
                "GESTitleClip" | "GESTestClip" => What::Title,
                _ => What::Shot,
            };
            let own = k.at("asset-id").unwrap_or_default();
            let mut name = k.at("metadatas").and_then(|m| field(m, "name"));
            if what == What::Title && name.is_none() {
                let text = k.at("children-properties").or(k.at("properties"));
                name = text.and_then(|t| field(t, "text"));
            }
            let clip = Clip {
                name: name.unwrap_or_else(|| match what {
                    What::Shot => file_name(own),
                    _ => own.to_owned(),
                }),
                at: ns(k, "start").unwrap_or(0.0),
                long: ns(k, "duration").unwrap_or(0.0),
                from: ns(k, "inpoint").filter(|_| what == What::Shot),
                media: if what == What::Shot {
                    place(own)
                } else {
                    String::new()
                },
                what,
                ..Clip::default()
            };
            // 二是声音，四是画面。
            match k.num("track-types").map(|v| v as u32) {
                Some(2) => heard.clips.push(clip),
                _ => seen.clips.push(clip),
            }
        }
        c.tracks.extend((!seen.clips.is_empty()).then_some(seen));
        below.extend((!heard.clips.is_empty()).then_some(heard));
    }
    c.tracks.append(&mut below);
    Some(vec![c])
}

// ───────────── Windows Movie Maker ─────────────

/// `.wlmp`：片段都放在一起，每条轨道另有一张先后的单子，一段接着一段。
pub fn maker(root: &El) -> Option<Vec<Cut>> {
    if !root.is("Project") {
        return None;
    }
    let held = root.kid("Extents")?;
    let media = root.kid("MediaItems").into_iter();
    let media: HashMap<&str, &El> = media
        .flat_map(|m| m.all("MediaItem"))
        .filter_map(|m| Some((m.at("id")?, m)))
        .collect();
    let all = held.kids.iter();
    let all: HashMap<&str, &El> = all.filter_map(|k| Some((k.at("extentID")?, k))).collect();
    let mut c = Cut {
        title: root.at("name").unwrap_or_default().to_owned(),
        ..Cut::default()
    };
    let list = root.kid("BoundPlaceholders").into_iter();
    let list = list.flat_map(|l| l.all("BoundPlaceholder"));
    let list: HashMap<&str, &str> = list
        .filter_map(|p| Some((p.at("placeholderID")?, p.at("extentID")?)))
        .collect();
    for (name, kind) in [
        ("Text", Kind::Words),
        ("Main", Kind::Video),
        ("Narration", Kind::Sound),
        ("SoundTrack", Kind::Sound),
    ] {
        let own = list.get(name).and_then(|id| all.get(id));
        let Some(refs) = own.and_then(|s| s.kid("ExtentRefs")) else {
            continue;
        };
        let mut t = Track {
            kind,
            ..Track::default()
        };
        let mut now = 0.0;
        for e in refs.all("ExtentRef") {
            let Some(e) = e.at("id").and_then(|id| all.get(id)) else {
                continue;
            };
            let num = |k: &str| e.num(k).unwrap_or(0.0);
            let from = e.at("mediaItemID").and_then(|id| media.get(id));
            let speed = e.num("speed").filter(|s| *s > 0.0).unwrap_or(1.0);
            let cut = matches!(&*e.name, "VideoClip" | "AudioClip");
            let long = if cut {
                // 写成零的，用到素材的末尾。
                let end = match num("outTime") {
                    0.0 => from.and_then(|m| m.num("duration")).unwrap_or(0.0),
                    v => v,
                };
                (end - num("inTime")) / speed
            } else {
                num("duration")
            };
            let at = now + num("gapBefore").max(0.0);
            let path = from.and_then(|m| m.at("filePath")).unwrap_or_default();
            let mut words = Vec::new();
            let mut sets = Vec::new();
            e.find_all("BoundPropertyStringSet", &mut sets);
            for s in sets.into_iter().filter(|s| s.at("Name") == Some("string")) {
                let own = s.all("BoundPropertyStringElement");
                words.extend(own.filter_map(|w| w.at("Value")));
            }
            t.clips.push(Clip {
                name: match &*e.name {
                    "TitleClip" => words.join(" "),
                    _ => file_name(path),
                },
                at,
                long,
                from: cut.then(|| num("inTime")),
                speed,
                media: path.to_owned(),
                what: match &*e.name {
                    "TitleClip" => What::Title,
                    _ => What::Shot,
                },
                off: false,
            });
            // 接在上一段后面的过渡，两段叠在一起。
            let turn = e.kid("Transitions").and_then(|t| t.kids.first());
            if let Some(turn) = turn.and_then(|t| t.num("duration")).filter(|v| *v > 0.0) {
                t.clips.push(Clip {
                    at,
                    long: turn,
                    what: What::Transition,
                    ..Clip::default()
                });
            }
            now = at + long.max(0.0);
        }
        c.tracks.push(t);
    }
    Some(vec![c])
}
