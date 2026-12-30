//! OpenTimelineIO 的时间线，剪映和 CapCut 的草稿：都是 JSON。

use std::collections::HashMap;

use ariadne_lang::t;
use serde_json::Value;

use super::{CUTS, Clip, Cut, Kind, Track, What, file_name, place};

fn word(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().trim().to_owned()
}

fn kind(v: &Value) -> &str {
    let whole = v["OTIO_SCHEMA"].as_str().unwrap_or_default();
    whole.split('.').next().unwrap_or_default()
}

/// 几秒：帧数和每秒几帧。
fn seconds(v: &Value) -> Option<f64> {
    let rate = v["rate"].as_f64().filter(|r| *r > 0.0)?;
    Some(v["value"].as_f64()? / rate)
}

fn kids(v: &Value) -> &[Value] {
    v["children"].as_array().map_or(&[], Vec::as_slice)
}

/// 用的素材：写着用哪一份的听它的。
fn media(v: &Value) -> &Value {
    let many = &v["media_references"];
    let key = v["active_media_reference_key"].as_str();
    let key = key.unwrap_or("DEFAULT_MEDIA");
    match many.get(key) {
        Some(m) => m,
        None => &v["media_reference"],
    }
}

/// 一项从素材的哪儿用起、有多长。
fn span(v: &Value, deep: usize) -> (Option<f64>, f64) {
    let whole = |r: &Value| Some((seconds(&r["start_time"])?, seconds(&r["duration"])?));
    if let Some((from, long)) = whole(&v["source_range"]) {
        return (Some(from), long);
    }
    if let Some((from, long)) = whole(&media(v)["available_range"]) {
        return (Some(from), long);
    }
    let inner = kids(v).iter().filter(|_| deep < 20);
    let longs = inner.map(|k| {
        if kind(k) == "Transition" {
            0.0
        } else {
            span(k, deep + 1).1
        }
    });
    let long = match kind(v) {
        "Stack" => longs.fold(0.0, f64::max),
        _ => longs.sum(),
    };
    (None, long)
}

pub fn otio(text: &str) -> Option<Vec<Cut>> {
    let root: Value = serde_json::from_str(text).ok()?;
    if kind(&root).is_empty() {
        return None;
    }
    let mut cuts = Vec::new();
    // 套在里面的时间线排在后面。
    let mut wait: Vec<(String, &Value)> = vec![(String::new(), &root)];
    let mut at = 0;
    while at < wait.len() && cuts.len() < CUTS {
        let (name, v) = wait[at].clone();
        at += 1;
        match kind(v) {
            "SerializableCollection" => {
                wait.extend(kids(v).iter().take(CUTS).map(|k| (String::new(), k)));
            }
            "Timeline" => {
                let mut c = cut(&v["tracks"], &mut wait);
                c.title = word(v, "name");
                c.start = seconds(&v["global_start_time"]).unwrap_or(0.0);
                cuts.push(c);
            }
            "Stack" | "Track" | "Clip" => {
                let mut c = cut(v, &mut wait);
                c.title = if name.is_empty() {
                    word(v, "name")
                } else {
                    name
                };
                cuts.push(c);
            }
            _ => {}
        }
    }
    Some(cuts)
}

/// 一叠轨道：先写的在下面。
fn cut<'a>(v: &'a Value, wait: &mut Vec<(String, &'a Value)>) -> Cut {
    let mut c = Cut::default();
    let own = std::slice::from_ref(v);
    let list = if kind(v) == "Stack" { kids(v) } else { own };
    let (mut above, mut below) = (Vec::new(), Vec::new());
    for t in list {
        let one = track(t, &mut c, wait);
        if one.kind == Kind::Sound {
            below.push(one);
        } else {
            above.push(one);
        }
    }
    above.reverse();
    c.tracks = above;
    c.tracks.append(&mut below);
    c
}

fn track<'a>(v: &'a Value, c: &mut Cut, wait: &mut Vec<(String, &'a Value)>) -> Track {
    let mut t = Track {
        name: word(v, "name"),
        off: v["enabled"] == Value::Bool(false),
        ..Track::default()
    };
    let own = std::slice::from_ref(v);
    let list = match kind(v) {
        "Track" => kids(v),
        _ => own,
    };
    t.kind = match v["kind"].as_str() {
        Some("Audio") => Kind::Sound,
        Some("Subtitle" | "Caption") => Kind::Words,
        _ => Kind::Video,
    };
    // 只用整条轨道里的一段。
    let cut_off = match kind(v) {
        "Track" => seconds(&v["source_range"]["start_time"]).unwrap_or(0.0),
        _ => 0.0,
    };
    let mut at = -cut_off;
    marks(v, at, 0.0, c);
    for k in list {
        let rate = k["source_range"]["duration"]["rate"].as_f64();
        c.rate = c.rate.or(rate.filter(|r| *r > 1.0));
        if kind(k) == "Transition" {
            let of = |key: &str| seconds(&k[key]).unwrap_or(0.0);
            let (before, after) = (of("in_offset"), of("out_offset"));
            t.clips.push(Clip {
                name: match word(k, "name") {
                    n if n.is_empty() => word(k, "transition_type"),
                    n => n,
                },
                at: at - before,
                long: before + after,
                what: What::Transition,
                ..Clip::default()
            });
            continue;
        }
        let (from, long) = span(k, 0);
        if kind(k) != "Gap" {
            let one = clip(k, from, wait);
            marks(k, at, from.unwrap_or(0.0), c);
            t.clips.push(Clip { at, long, ..one });
        }
        at += long;
    }
    t
}

fn clip<'a>(k: &'a Value, from: Option<f64>, wait: &mut Vec<(String, &'a Value)>) -> Clip {
    let mut one = Clip {
        name: word(k, "name"),
        from,
        off: k["enabled"] == Value::Bool(false),
        ..Clip::default()
    };
    if matches!(kind(k), "Stack" | "Track") {
        one.what = What::Nested;
        if wait.len() < CUTS {
            wait.push((one.name.clone(), k));
        }
        return one;
    }
    let m = media(k);
    match kind(m) {
        "ExternalReference" => one.media = place(&word(m, "target_url")),
        "ImageSequenceReference" => {
            let name = [word(m, "name_prefix"), "*".into(), word(m, "name_suffix")].concat();
            let base = place(&word(m, "target_url_base"));
            one.media = format!("{}/{name}", base.trim_end_matches(['/', '\\']));
        }
        "GeneratorReference" => {
            one.what = What::Title;
            one.media = word(m, "generator_kind");
        }
        _ => {}
    }
    if one.name.is_empty() {
        one.name = file_name(&one.media);
    }
    for e in k["effects"].as_array().into_iter().flatten() {
        if let Some(s) = e["time_scalar"].as_f64().filter(|s| s.is_finite()) {
            one.speed *= s;
        }
    }
    one
}

/// 片段和轨道上的标记，时间从素材的开头算。
fn marks(v: &Value, at: f64, from: f64, c: &mut Cut) {
    for m in v["markers"].as_array().into_iter().flatten().take(1000) {
        let Some(s) = seconds(&m["marked_range"]["start_time"]) else {
            continue;
        };
        let said = match word(m, "name") {
            n if n.is_empty() => word(m, "comment"),
            n => n,
        };
        c.marks.push((at + s - from, said));
    }
}

// ───────────── 剪映和 CapCut ─────────────

/// 文字的内容：新的又是一份 JSON，早先的夹着样式的记号。
fn said(content: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(content)
        && let Some(t) = v["text"].as_str()
    {
        return t.to_owned();
    }
    let mut out = String::new();
    let mut inside = false;
    for c in content.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            '[' | ']' => {}
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

pub fn draft(text: &str) -> Option<Vec<Cut>> {
    let root: Value = serde_json::from_str(text).ok()?;
    let tracks = root["tracks"].as_array()?;
    let stuff = root["materials"].as_object()?;
    // 每样素材：是哪一类、叫什么、在哪儿。
    let mut held: HashMap<&str, (&str, String, String)> = HashMap::new();
    for (group, list) in stuff {
        for m in list.as_array().into_iter().flatten() {
            let Some(id) = m["id"].as_str() else { continue };
            let path = word(m, "path");
            let mut name = match m["content"].as_str() {
                Some(c) if group == "texts" => said(c),
                _ => [word(m, "material_name"), word(m, "name")]
                    .into_iter()
                    .find(|n| !n.is_empty())
                    .unwrap_or_default(),
            };
            if name.is_empty() {
                name = file_name(&path);
            }
            held.insert(id, (group, name, path));
        }
    }
    let us = |v: &Value| v.as_f64().map(|v| v / 1e6);
    let mut c = Cut {
        title: word(&root, "name"),
        rate: root["fps"].as_f64().filter(|r| *r > 1.0),
        ..Cut::default()
    };
    let size = &root["canvas_config"];
    let side = |k: &str| size[k].as_u64().and_then(|v| u32::try_from(v).ok());
    c.size = side("width").zip(side("height")).filter(|s| s.0 > 0);
    let (mut above, mut below) = (Vec::new(), Vec::new());
    for t in tracks {
        let mut one = Track {
            name: word(t, "name"),
            ..Track::default()
        };
        one.kind = match t["type"].as_str() {
            Some("audio") => Kind::Sound,
            Some("text") => Kind::Words,
            _ => Kind::Video,
        };
        for s in t["segments"].as_array().into_iter().flatten() {
            let to = &s["target_timerange"];
            let (Some(at), Some(long)) = (us(&to["start"]), us(&to["duration"])) else {
                continue;
            };
            let stuff = s["material_id"].as_str().and_then(|id| held.get(id));
            let (group, name, media) = stuff.cloned().unwrap_or_default();
            one.clips.push(Clip {
                name,
                at,
                long,
                from: us(&s["source_timerange"]["start"]),
                speed: s["speed"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0),
                media,
                what: match group {
                    "videos" | "audios" => What::Shot,
                    "drafts" => What::Nested,
                    _ => What::Title,
                },
                off: s["visible"] == Value::Bool(false),
            });
            let end = at + long;
            let more = s["extra_material_refs"].as_array();
            for id in more.into_iter().flatten().filter_map(Value::as_str) {
                let own = stuff_of(&root, id);
                let Some(blend) = own.and_then(|m| us(&m["duration"])) else {
                    continue;
                };
                let name = own.map(|m| word(m, "name")).unwrap_or_default();
                one.clips.push(Clip {
                    name,
                    at: end - blend / 2.0,
                    long: blend,
                    what: What::Transition,
                    ..Clip::default()
                });
            }
        }
        match one.kind {
            Kind::Sound => below.push(one),
            _ => above.push(one),
        }
    }
    // 后写的盖在上面。
    above.reverse();
    c.tracks = above;
    c.tracks.append(&mut below);
    if c.title.is_empty() {
        c.title = t!("剪映草稿").to_owned();
    }
    Some(vec![c])
}

/// 片段后面接的转场。
fn stuff_of<'a>(root: &'a Value, id: &str) -> Option<&'a Value> {
    let all = root["materials"]["transitions"].as_array()?;
    all.iter().find(|m| m["id"].as_str() == Some(id))
}

// ───────────── OpenShot ─────────────

pub fn openshot(text: &str) -> Option<Vec<Cut>> {
    let root: Value = serde_json::from_str(text).ok()?;
    let clips = root["clips"].as_array()?;
    let num = |v: &Value, k: &str| v[k].as_f64();
    let side = |k: &str| root[k].as_u64().and_then(|v| u32::try_from(v).ok());
    let fps = &root["fps"];
    let fps = num(fps, "num").zip(num(fps, "den").filter(|d| *d > 0.0));
    let mut c = Cut {
        rate: fps.map(|(a, b)| a / b).filter(|r| *r > 0.0),
        size: side("width").zip(side("height")).filter(|s| s.0 > 0),
        ..Cut::default()
    };
    let files = root["files"].as_array().into_iter().flatten();
    let files: HashMap<&str, String> = files
        .filter_map(|f| Some((f["id"].as_str()?, word(f, "path"))))
        .collect();
    let mut tracks: Vec<(i64, Track)> = Vec::new();
    for l in root["layers"].as_array().into_iter().flatten() {
        let name = word(l, "label");
        let own = Track {
            name,
            ..Track::default()
        };
        tracks.push((l["number"].as_i64().unwrap_or(0), own));
    }
    let shots = clips.iter().map(|v| (v, What::Shot));
    let turns = root["effects"].as_array().into_iter().flatten();
    for (v, what) in shots.chain(turns.map(|v| (v, What::Transition))) {
        let (Some(at), Some(end)) = (num(v, "position"), num(v, "end")) else {
            continue;
        };
        let from = num(v, "start").unwrap_or(0.0);
        let shot = what == What::Shot;
        let mut media = word(&v["reader"], "path");
        if media.is_empty() {
            let own = v["file_id"].as_str().and_then(|id| files.get(id));
            media = own.cloned().unwrap_or_default();
        }
        // 标题是一张画好的图，图放在工程自己的文件夹里。
        let title = shot && media.to_lowercase().ends_with(".svg");
        let mut name = word(v, "title");
        if name.is_empty() && shot {
            name = file_name(&media);
        }
        let n = v["layer"].as_i64().unwrap_or(0);
        let i = tracks.iter().position(|t| t.0 == n).unwrap_or_else(|| {
            tracks.push((n, Track::default()));
            tracks.len() - 1
        });
        tracks[i].1.clips.push(Clip {
            name,
            at,
            long: end - from,
            from: (shot && !title).then_some(from),
            media: if shot { media } else { String::new() },
            what: if title { What::Title } else { what },
            ..Clip::default()
        });
    }
    // 编号大的在上面。
    tracks.sort_by_key(|t| std::cmp::Reverse(t.0));
    c.tracks = tracks.into_iter().map(|t| t.1).collect();
    let marks = root["markers"].as_array().into_iter().flatten();
    let marks = marks.filter_map(|m| Some((num(m, "position")?, word(m, "name"))));
    c.marks = marks.collect();
    Some(vec![c])
}

/// Camtasia 的数：整数，或者写成分数的 `"51/101"`。
fn ratio(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    let s = v.as_str()?;
    match s.split_once('/') {
        Some((a, b)) => {
            let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
            (b != 0.0).then_some(a / b)
        }
        None => s.trim().parse().ok(),
    }
}

/// Camtasia 的工程（2018 起的 `.tscproj`）。
pub fn camtasia(text: &str) -> Option<Vec<Cut>> {
    let root: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let scenes = root["timeline"]["sceneTrack"]["scenes"].as_array()?;
    let beat = root["editRate"]
        .as_f64()
        .filter(|r| *r > 0.0)
        .unwrap_or(30.0);
    let side = |k: &str| root[k].as_f64().filter(|v| *v > 0.0).map(|v| v as u32);
    let mut c = Cut {
        title: word(&root, "title"),
        rate: root["videoFormatFrameRate"].as_f64().filter(|r| *r > 0.0),
        size: side("width").zip(side("height")),
        ..Cut::default()
    };
    let bin = root["sourceBin"].as_array().into_iter().flatten();
    let files: HashMap<i64, (String, bool)> = bin
        .filter_map(|f| {
            // 只有声音的素材，每条轨道都是 2。
            let mut tracks = f["sourceTracks"]
                .as_array()
                .into_iter()
                .flatten()
                .peekable();
            let sound = tracks.peek().is_some() && tracks.all(|t| t["type"].as_i64() == Some(2));
            Some((f["id"].as_i64()?, (word(f, "src"), sound)))
        })
        .collect();
    let named = root["timeline"]["trackAttributes"].as_array();
    let tracks = scenes
        .iter()
        .filter_map(|s| s["csml"]["tracks"].as_array())
        .flatten();
    for (i, t) in tracks.enumerate() {
        let own = named.and_then(|n| n.get(i)).unwrap_or(&Value::Null);
        let mut track = Track {
            name: word(own, "ident"),
            off: own["videoHidden"].as_bool() == Some(true)
                && own["audioMuted"].as_bool() != Some(false),
            ..Track::default()
        };
        let mut sounds = 0;
        for m in t["medias"].as_array().into_iter().flatten() {
            let (Some(at), Some(long)) = (ratio(&m["start"]), ratio(&m["duration"])) else {
                continue;
            };
            // 录屏连同声音、几段接起来的：素材写在里面。
            let mut inner = m;
            for k in ["video", "audio"] {
                if inner["src"].is_null() && inner[k].is_object() {
                    inner = &inner[k];
                }
            }
            if inner["src"].is_null()
                && m["_type"] == "StitchedMedia"
                && let Some(first) = m["medias"].get(0)
            {
                inner = first;
            }
            let (media, sound) = inner["src"]
                .as_i64()
                .and_then(|id| files.get(&id))
                .cloned()
                .unwrap_or_default();
            let kind = m["_type"].as_str().unwrap_or("");
            let what = match kind {
                "Callout" => What::Title,
                "Group" => What::Nested,
                _ => What::Shot,
            };
            let mut name = word(&m["attributes"], "ident");
            if name.is_empty() {
                name = match what {
                    What::Title => word(&m["def"], "text"),
                    _ => file_name(&media),
                };
            }
            sounds += usize::from(sound || kind == "AMFile");
            // 素材用了多少比时间线上长，就是加了速。
            let speed = ratio(&m["scalar"])
                .filter(|s| *s > 0.0)
                .map_or(1.0, |s| 1.0 / s);
            track.clips.push(Clip {
                name,
                at: at / beat,
                long: long / beat,
                from: ratio(&m["mediaStart"])
                    .filter(|_| what == What::Shot && kind != "IMFile")
                    .map(|v| v / beat),
                speed,
                media,
                what,
                ..Clip::default()
            });
        }
        if sounds > 0 && sounds == track.clips.len() {
            track.kind = Kind::Sound;
        }
        c.tracks.push(track);
    }
    // 编号大的在上面。
    c.tracks.reverse();
    let toc = root["timeline"]["parameters"]["toc"]["keyframes"].as_array();
    c.marks = (toc.into_iter().flatten())
        .filter_map(|k| Some((ratio(&k["time"])? / beat, word(k, "value"))))
        .collect();
    Some(vec![c])
}
