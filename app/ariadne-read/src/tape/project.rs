//! Audacity 工程里写着什么：轨道、片段、音量曲线、标签。新的（`.aup3`）存成二进制，
//! 先还原成同样的 XML。

use std::collections::HashMap;

use crate::office::xml::{El, escape, parse};

/// 一小块录音在哪儿。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Block {
    /// 这么多个采样都是零。
    Silent(u64),
    /// 数据库里的第几行。
    Row(i64),
    /// 数据文件夹里的文件，和有多少个采样。
    File(String, u64),
    /// 工程外面的声音文件。
    Away(u64),
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Clip {
    /// 第一个采样在第几秒，头尾各藏起来几秒。
    pub at: f64,
    pub trim: (f64, f64),
    /// 拉长到几倍，升高几音分。
    pub stretch: f64,
    pub cents: f64,
    pub len: u64,
    /// 从第几个采样起是哪一块。
    pub blocks: Vec<(u64, Block)>,
    /// 音量曲线：离片段开头几秒，放大到几倍。
    pub curve: Vec<(f64, f64)>,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Track {
    pub name: String,
    pub rate: f64,
    /// 左右各放大几倍。
    pub gain: [f64; 2],
    pub clips: Vec<Clip>,
    pub muted: bool,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Project {
    pub rate: f64,
    pub maker: String,
    pub folder: String,
    pub tracks: Vec<Track>,
    /// 从几秒到几秒、写着什么。
    pub labels: Vec<(f64, f64, String)>,
    pub tags: Vec<(String, String)>,
    pub effects: usize,
    /// 有随时间改变速度的轨道；有几条 MIDI 轨道。
    pub warped: bool,
    pub notes: usize,
    /// 每个采样都是 16 位整数。
    pub plain: bool,
}

/// 二进制的写法还原成 XML。`dict` 里是名字，`doc` 里是内容。
pub(super) fn text(dict: &[u8], doc: &[u8]) -> Option<String> {
    let mut r = Bytes(dict);
    let mut wide = 1;
    let mut names: HashMap<u16, String> = HashMap::new();
    let mut kept = Vec::new();
    let mut out = String::new();
    // 开始标记的右括号还没有写。
    let mut open = false;
    let mut second = false;
    loop {
        if r.0.is_empty() {
            if second {
                break;
            }
            second = true;
            r = Bytes(doc);
            continue;
        }
        let kind = r.byte()?;
        let mut attr = |r: &mut Bytes, read: &dyn Fn(&mut Bytes) -> Option<String>| {
            let name = names.get(&r.u16()?)?;
            let v = read(r)?;
            out.push_str(&format!(" {name}=\"{}\"", escape(&v)));
            Some(())
        };
        match kind {
            0 => wide = r.byte()?,
            1 => {
                let name = names.get(&r.u16()?)?;
                if open {
                    out.push('>');
                }
                out.push('<');
                out.push_str(name);
                open = true;
            }
            2 => {
                let name = names.get(&r.u16()?)?;
                if open {
                    out.push_str("/>");
                } else {
                    out.push_str(&format!("</{name}>"));
                }
                open = false;
            }
            3 => attr(&mut r, &|r| {
                let n = r.long()?;
                Some(letters(r.take(n)?, wide))
            })?,
            4 | 6 => attr(&mut r, &|r| {
                Some(i32::from_le_bytes(r.fixed()?).to_string())
            })?,
            5 => attr(&mut r, &|r| Some(r.byte()?.to_string()))?,
            7 => attr(&mut r, &|r| {
                Some(i64::from_le_bytes(r.fixed()?).to_string())
            })?,
            8 => attr(&mut r, &|r| {
                Some(u32::from_le_bytes(r.fixed()?).to_string())
            })?,
            9 => attr(&mut r, &|r| {
                let v = f32::from_le_bytes(r.fixed()?);
                r.take(4)?;
                Some(v.to_string())
            })?,
            10 => attr(&mut r, &|r| {
                let v = f64::from_le_bytes(r.fixed()?);
                r.take(4)?;
                Some(v.to_string())
            })?,
            11 | 12 => {
                let n = r.long()?;
                let b = r.take(n)?;
                if kind == 11 {
                    if open {
                        out.push('>');
                        open = false;
                    }
                    out.push_str(&escape(&letters(b, wide)));
                }
            }
            13 => kept.push(std::mem::take(&mut names)),
            14 => names = kept.pop()?,
            15 => {
                let id = r.u16()?;
                let n = usize::from(r.u16()?);
                let name = letters(r.take(n)?, wide);
                let fits = |c: char| c.is_alphanumeric() || "_:.-".contains(c);
                if name.is_empty() || !name.chars().all(fits) {
                    return None;
                }
                names.insert(id, name);
            }
            _ => return None,
        }
    }
    Some(out)
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.fixed()?))
    }

    fn long(&mut self) -> Option<usize> {
        usize::try_from(i32::from_le_bytes(self.fixed()?)).ok()
    }
}

/// 字符串照写它的电脑上一个字符几个字节存着。
fn letters(b: &[u8], wide: u8) -> String {
    let all: String = match wide {
        2 => {
            let own = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
            char::decode_utf16(own)
                .map(|c| c.unwrap_or('\u{fffd}'))
                .collect()
        }
        4 => (b.as_chunks::<4>().0.iter())
            .map(|c| char::from_u32(u32::from_le_bytes(*c)).unwrap_or('\u{fffd}'))
            .collect(),
        _ => String::from_utf8_lossy(b).into_owned(),
    };
    // XML 里不能有的控制字符。
    all.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t' | '\r'))
        .collect()
}

/// `None`：不是 Audacity 的工程。
pub(super) fn read(xml: &str) -> Option<Project> {
    let root = parse(xml)?;
    if !matches!(&*root.name, "project" | "audacityproject") {
        return None;
    }
    let num = |e: &El, k: &str| e.at(k).and_then(|v| v.trim().parse::<f64>().ok());
    let mut p = Project {
        rate: num(&root, "rate")
            .filter(|r| (100.0..=1e6).contains(r))
            .unwrap_or(44_100.0),
        maker: root.at("audacityversion").unwrap_or_default().to_owned(),
        folder: root.at("projname").unwrap_or_default().to_owned(),
        plain: true,
        ..Project::default()
    };
    let tempo = num(&root, "time_signature_tempo").filter(|t| *t > 0.0);
    let mut pair = None;
    // 只听哪几条。
    let mut alone = Vec::new();
    for e in &root.kids {
        match &*e.name {
            "tags" => {
                for t in e.all("tag") {
                    if let (Some(k), Some(v)) = (t.at("name"), t.at("value"))
                        && !v.trim().is_empty()
                    {
                        p.tags.push((k.to_owned(), v.trim().to_owned()));
                    }
                }
            }
            "labeltrack" => {
                for l in e.all("label") {
                    let Some(from) = num(l, "t").filter(|t| t.is_finite()) else {
                        continue;
                    };
                    let to = num(l, "t1").unwrap_or(from).max(from);
                    let title = l.at("title").unwrap_or_default().trim().to_owned();
                    p.labels.push((from, to, title));
                }
            }
            "timetrack" => {
                let mut points = Vec::new();
                e.find_all("controlpoint", &mut points);
                p.warped |= points
                    .iter()
                    .any(|c| num(c, "val").is_some_and(|v| v != 1.0));
            }
            "notetrack" => p.notes += 1,
            "effects" => p.effects += running(e),
            "wavetrack" => {
                p.effects += e.all("effects").map(running).sum::<usize>();
                let on = |k: &str| num(e, k).is_some_and(|v| v != 0.0);
                let gain = num(e, "gain").filter(|g| g.is_finite()).unwrap_or(1.0);
                let pan = num(e, "pan").unwrap_or(0.0).clamp(-1.0, 1.0);
                let mut gain = [gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0)];
                // 立体声存成挨着的两条，前一条写着和后一条连着。
                match pair.take() {
                    Some(()) => gain[0] = 0.0,
                    None if on("linked") => {
                        gain[1] = 0.0;
                        pair = Some(());
                    }
                    None => {}
                }
                let mut t = Track {
                    name: e.at("name").unwrap_or_default().to_owned(),
                    rate: num(e, "rate")
                        .filter(|r| (1.0..=1e6).contains(r))
                        .unwrap_or(p.rate),
                    gain,
                    muted: on("mute"),
                    clips: Vec::new(),
                };
                // 最早的版本没有片段，录音直接写在轨道里。
                let own: Vec<&El> = match e.kid("sequence") {
                    Some(_) => vec![e],
                    None => e.all("waveclip").collect(),
                };
                for c in own {
                    let raw = num(c, "rawAudioTempo").filter(|t| *t > 0.0);
                    let ratio = num(c, "clipStretchRatio")
                        .filter(|r| *r > 0.0)
                        .unwrap_or(1.0);
                    let ratio = ratio * raw.zip(tempo).map_or(1.0, |(a, b)| a / b);
                    let seconds = |k| num(c, k).filter(|v| v.is_finite());
                    let mut clip = Clip {
                        at: seconds("offset").unwrap_or(0.0),
                        trim: (
                            seconds("trimLeft").unwrap_or(0.0).max(0.0),
                            seconds("trimRight").unwrap_or(0.0).max(0.0),
                        ),
                        stretch: ratio.clamp(0.01, 100.0),
                        cents: seconds("centShift").unwrap_or(0.0).clamp(-2400.0, 2400.0),
                        ..Clip::default()
                    };
                    if let Some(s) = c.kid("sequence") {
                        p.plain &= num(s, "sampleformat") == Some(131_073.0);
                        sequence(s, &mut clip);
                    }
                    for k in c.kid("envelope").iter().flat_map(|e| e.all("controlpoint")) {
                        if let (Some(t), Some(v)) = (num(k, "t"), num(k, "val")) {
                            clip.curve.push((t, v.clamp(1e-7, 100.0)));
                        }
                    }
                    clip.curve.sort_by(|a, b| a.0.total_cmp(&b.0));
                    if clip.len > 0 {
                        t.clips.push(clip);
                    }
                }
                p.plain &= t.rate == p.rate;
                alone.push(on("solo"));
                p.tracks.push(t);
            }
            _ => {}
        }
    }
    if alone.contains(&true) {
        for (t, alone) in p.tracks.iter_mut().zip(alone) {
            t.muted = !alone;
        }
    }
    p.labels.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(p)
}

/// 开着的实时效果有几个。
fn running(e: &El) -> usize {
    if e.at("active") == Some("0") {
        return 0;
    }
    let all = e.all("effect");
    all.filter(|f| f.at("active") != Some("0")).count()
}

fn sequence(s: &El, clip: &mut Clip) {
    let int = |e: &El, k: &str| e.at(k).and_then(|v| v.trim().parse::<i64>().ok());
    clip.len = int(s, "numsamples")
        .and_then(|n| u64::try_from(n).ok())
        .unwrap_or(0);
    let mut end = 0;
    for b in s.all("waveblock") {
        let at = int(b, "start")
            .and_then(|n| u64::try_from(n).ok())
            .unwrap_or(0);
        let long = |e: &El, k: &str| int(e, k).and_then(|n| u64::try_from(n).ok()).unwrap_or(0);
        let own = if let Some(id) = int(b, "blockid") {
            match id {
                ..=0 => Block::Silent(id.unsigned_abs()),
                id => Block::Row(id),
            }
        } else if let Some(f) = b.kids.iter().find(|k| k.name.ends_with("blockfile")) {
            match (&*f.name, f.at("filename")) {
                ("silentblockfile", _) => Block::Silent(long(f, "len")),
                ("simpleblockfile", Some(n)) => Block::File(n.to_owned(), long(f, "len")),
                ("pcmaliasblockfile" | "oddecodeblockfile", _) => {
                    Block::Away(long(f, "aliaslen").max(long(f, "len")))
                }
                _ => Block::Away(long(f, "len")),
            }
        } else {
            continue;
        };
        if let Block::Silent(n) | Block::File(_, n) | Block::Away(n) = &own {
            end = end.max(at.saturating_add(*n));
        }
        clip.blocks.push((at, own));
    }
    clip.blocks.sort_by_key(|b| b.0);
    // 写着的长度比里面的声音还长：文件坏了，后面全是空的。
    let known = !clip.blocks.iter().any(|b| matches!(b.1, Block::Row(_)));
    if clip.len == 0 || (known && end > 0 && clip.len > end) {
        clip.len = end;
    }
}
