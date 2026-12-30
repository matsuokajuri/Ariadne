//! Audacity 的工程（`.aup3`，和 3.0 以前带数据文件夹的 `.aup`）：照时间线把各条轨道混在一起，
//! 当一段声音放，标签当作章节。
//!
//! 几个小时的录音不等混完再放：先占好位置，放到哪儿先混到哪儿。

use std::collections::HashMap;
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ariadne_lang::{t, tf};
use specular_core::Source;
use specular_core::fill::{self, Filling, Registered};
use specular_decode::{DecodeError, Result, Session};
use specular_sandbox::{Host, SqlLimits, SqlSource, SqlValue};

use self::mix::{Mixer, Shelf};
use self::project::{Block, Project};
use crate::facts::{self, Facts};
use crate::scratch::Scratch;

mod mix;
mod project;

/// 混出来这么大以内的，直接放在内存里。
const SMALL: u64 = 24 << 20;
/// 一次混多少个采样。
const RUN: usize = 1 << 16;
/// 再长就不像是真的了。
const LONGEST: f64 = 7.0 * 24.0 * 3600.0;

pub fn is(ext: &str) -> bool {
    matches!(ext, "aup3" | "aup")
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    Some(mixed(source)?.and_then(|made| crate::registry().open(made)))
}

/// 混好了的整首。
fn mixed(source: &Arc<Source>) -> Option<Result<Arc<Source>>> {
    if source.bytes().starts_with(b"SQLite format 3\0") {
        return Some(new(source));
    }
    let text = crate::mail::plain_text(source.bytes());
    let p = project::read(&text)?;
    Some(old(source, p))
}

/// 3.0 起：什么都在一个数据库里。
fn new(source: &Arc<Source>) -> Result<Arc<Source>> {
    let db = if specular_decode::geo::on_disk_path(source) {
        SqlSource::open(source.path())
    } else {
        SqlSource::from_bytes(source.bytes())
    };
    let wrong = crate::office::records::wrong;
    let db = db.map_err(|e| wrong(&e))?;
    let mut found = None;
    let mut last = None;
    // 从来没有保存过、程序又意外关闭的，内容在 `autosave` 里。
    for table in ["project", "autosave"] {
        let sql = format!("SELECT dict, doc FROM {table} LIMIT 1");
        match Host::global().sql_query(&db, &sql, &[], limits()) {
            Ok(rows) => {
                if let [SqlValue::Blob(dict), SqlValue::Blob(doc)] = &rows.values[..] {
                    found = project::text(dict, doc).and_then(|t| project::read(&t));
                    break;
                }
            }
            Err(e) => last = Some(wrong(&e)),
        }
    }
    let Some(p) = found else {
        return Err(last.unwrap_or_else(crate::broken));
    };
    play(source, p, Box::new(Rows(db)), 0)
}

fn limits() -> SqlLimits {
    SqlLimits {
        max_rows: 1,
        max_bytes: 512 << 20,
        max_value: 256 << 20,
        ..SqlLimits::default()
    }
}

/// 数据库里的录音。
struct Rows(SqlSource);

impl Shelf for Rows {
    fn get(&mut self, b: &Block) -> Option<Vec<f32>> {
        let Block::Row(id) = b else {
            return None;
        };
        let sql = "SELECT sampleformat, samples FROM sampleblocks WHERE blockid = ?1";
        let rows = Host::global().sql_query(&self.0, sql, &[SqlValue::Int(*id)], limits());
        let rows = rows.ok()?;
        let [SqlValue::Int(format), SqlValue::Blob(b)] = &rows.values[..] else {
            return None;
        };
        Some(match format {
            0x0002_0001 => short(b),
            // 24 位的在内存里占四个字节，照样存了下来。
            0x0004_0001 => (b.as_chunks::<4>().0.iter())
                .map(|c| i32::from_le_bytes(*c) as f32 / 8_388_608.0)
                .collect(),
            0x0004_000F => float(b),
            _ => return None,
        })
    }
}

fn short(b: &[u8]) -> Vec<f32> {
    let all = b.as_chunks::<2>().0.iter();
    all.map(|c| f32::from(i16::from_le_bytes(*c)) / 32768.0)
        .collect()
}

fn float(b: &[u8]) -> Vec<f32> {
    let all = b.as_chunks::<4>().0.iter();
    all.map(|c| f32::from_le_bytes(*c))
        .map(|v| if v.is_finite() { v } else { 0.0 })
        .collect()
}

/// 3.0 以前：录音切成小块，放在旁边的 `…_data` 文件夹里。
fn old(source: &Arc<Source>, p: Project) -> Result<Arc<Source>> {
    let blocks = || {
        let clips = p.tracks.iter().flat_map(|t| &t.clips);
        clips.flat_map(|c| &c.blocks).map(|b| &b.1)
    };
    let wanted = blocks().filter(|b| matches!(b, Block::File(..))).count();
    let mut files = HashMap::new();
    let folder = Path::new(&p.folder);
    // 只认工程旁边的文件夹，不照里面写的路径去别处找。
    if let (Some(name), Some(home)) = (folder.file_name(), source.path().parent()) {
        walk(&home.join(name), 0, &mut files);
    }
    let there = |b: &&Block| match b {
        Block::File(n, _) => files.contains_key(&n.to_lowercase()),
        _ => false,
    };
    let have = blocks().filter(there).count();
    if wanted > 0 && have == 0 {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        return Err(crate::told(tf!(
            "缺少音频数据文件夹“{name}”，无法播放",
            name
        )));
    }
    play(source, p, Box::new(Folder(files)), wanted - have)
}

/// 数据文件夹里的声音文件，按名字找（不分大小写）。
struct Folder(HashMap<String, PathBuf>);

fn walk(dir: &Path, deep: usize, out: &mut HashMap<String, PathBuf>) {
    let Ok(list) = std::fs::read_dir(dir) else {
        return;
    };
    for e in list.flatten() {
        let Ok(kind) = e.file_type() else {
            continue;
        };
        if kind.is_dir() && deep < 3 {
            walk(&e.path(), deep + 1, out);
        } else if kind.is_file() && out.len() < 2_000_000 {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.ends_with(".au") {
                out.insert(name, e.path());
            }
        }
    }
}

impl Shelf for Folder {
    fn get(&mut self, b: &Block) -> Option<Vec<f32>> {
        let Block::File(name, len) = b else {
            return None;
        };
        let b = std::fs::read(self.0.get(&name.to_lowercase())?).ok()?;
        au(&b, usize::try_from(*len).ok()?)
    }
}

/// Audacity 自己写的 `.au`：高低位照写它的电脑，和标准说的不一样。
fn au(b: &[u8], len: usize) -> Option<Vec<f32>> {
    let big = b.starts_with(b".snd");
    if !big && !b.starts_with(b"dns.") {
        return None;
    }
    let word = |i: usize| -> Option<usize> {
        let c = b.get(i..i + 4)?.try_into().ok()?;
        let v = if big {
            u32::from_be_bytes(c)
        } else {
            u32::from_le_bytes(c)
        };
        usize::try_from(v).ok()
    };
    let (from, kind) = (word(4)?, word(12)?);
    let data = b.get(from..)?;
    let wide = match kind {
        3 => 2,
        4 => 3,
        _ => 4,
    };
    let data = &data[..data.len().min(len.checked_mul(wide)?)];
    let mut own = data.to_vec();
    if big {
        own.chunks_exact_mut(wide).for_each(<[u8]>::reverse);
    }
    Some(match wide {
        2 => short(&own),
        3 => (own.as_chunks::<3>().0.iter())
            .map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0)
            .collect(),
        _ => float(&own),
    })
}

fn play(
    source: &Arc<Source>,
    mut p: Project,
    shelf: Box<dyn Shelf>,
    gone: usize,
) -> Result<Arc<Source>> {
    let (told, rows) = (missing(&p, gone), about(&p));
    let mut mixer = Mixer::new(&mut p, shelf);
    let long = mixer.long();
    if long <= 0.0 {
        return Err(crate::told(t!("工程中没有音频")));
    }
    if long > LONGEST {
        return Err(crate::broken());
    }
    let shape = Shape {
        rate: p.rate.round() as u32,
        wide: mixer.wide(),
        deep: !p.plain,
        frames: (long * p.rate).ceil() as u64,
    };
    let head = shape.head(&p);
    let whole = head.len() as u64 + shape.frames * shape.each();
    let made = if whole <= SMALL {
        let mut all = head;
        for from in (0..shape.frames).step_by(RUN) {
            all.extend(shape.part(&mut mixer, from, RUN));
        }
        Source::from_vec(source.path(), all)
    } else {
        later(source.path(), mixer, shape, &head, whole).map_err(DecodeError::Io)?
    };
    let made = Arc::new(made);
    crate::remarks::put(&made, told);
    facts::put(&made, rows);
    Ok(made)
}

/// 没有照原样放出来的。
fn missing(p: &Project, gone: usize) -> Vec<String> {
    let clips = || p.tracks.iter().filter(|t| !t.muted).flat_map(|t| &t.clips);
    let away = clips().flat_map(|c| &c.blocks);
    let away = away.filter(|b| matches!(b.1, Block::Away(_))).count();
    let mut told = Vec::new();
    if gone > 0 {
        told.push(tf!("缺失的音频数据文件：{n}", n = gone));
    }
    if away > 0 {
        told.push(tf!("引用外部文件、未播放的音频数据：{n}", n = away));
    }
    if p.effects > 0 {
        told.push(tf!("未应用的实时效果：{n}", n = p.effects));
    }
    if p.warped {
        told.push(t!("未应用时间轨道的变速").to_owned());
    }
    if p.notes > 0 {
        told.push(tf!("未播放的 MIDI 轨道：{n}", n = p.notes));
    }
    told
}

fn about(p: &Project) -> Facts {
    let mut rows = Vec::new();
    if !p.maker.is_empty() {
        rows.push((t!("制作软件").to_owned(), format!("Audacity {}", p.maker)));
    }
    let names: Vec<&str> = p.tracks.iter().map(|t| &*t.name).collect();
    rows.push((t!("轨道数").to_owned(), names.len().to_string()));
    let muted = p.tracks.iter().filter(|t| t.muted).count();
    if muted > 0 {
        rows.push((t!("静音的轨道").to_owned(), muted.to_string()));
    }
    let clips: usize = p.tracks.iter().map(|t| t.clips.len()).sum();
    rows.push((t!("片段数").to_owned(), clips.to_string()));
    if !p.labels.is_empty() {
        rows.push((t!("标签数").to_owned(), p.labels.len().to_string()));
    }
    Facts {
        title: t!("Audacity 工程").to_owned(),
        rows,
    }
}

/// 混出来是什么样的声音。
#[derive(Clone, Copy)]
struct Shape {
    rate: u32,
    wide: bool,
    /// 24 位；录音全是 16 位的，混出来也写成 16 位。
    deep: bool,
    frames: u64,
}

impl Shape {
    fn each(self) -> u64 {
        (1 + u64::from(self.wide)) * (2 + u64::from(self.deep))
    }

    /// WAV 的开头，一直到第一个采样；标签写成标记点。
    fn head(self, p: &Project) -> Vec<u8> {
        let chunk = |id: &[u8], body: &[u8]| {
            let mut out = id.to_vec();
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
            out.resize(out.len() + (body.len() & 1), 0);
            out
        };
        let each = self.each() as u32;
        let mut form = vec![1, 0, 1 + u8::from(self.wide), 0];
        form.extend(self.rate.to_le_bytes());
        form.extend((self.rate * each).to_le_bytes());
        form.extend((each as u16).to_le_bytes());
        form.extend([if self.deep { 24 } else { 16 }, 0]);
        let mut info = b"INFO".to_vec();
        for (k, v) in &p.tags {
            let key = match &*k.to_ascii_uppercase() {
                "TITLE" => b"INAM",
                "ARTIST" => b"IART",
                "ALBUM" => b"IPRD",
                "YEAR" => b"ICRD",
                "GENRE" => b"IGNR",
                "COMMENTS" => b"ICMT",
                "COPYRIGHT" => b"ICOP",
                "TRACKNUMBER" => b"ITRK",
                _ => continue,
            };
            info.extend(chunk(key, &[v.as_bytes(), b"\0"].concat()));
        }
        let mut points = (p.labels.len() as u32).to_le_bytes().to_vec();
        let mut names = b"adtl".to_vec();
        for (id, (from, to, title)) in (1u32..).zip(&p.labels) {
            let place = |s: f64| (s.max(0.0) * f64::from(self.rate)).round() as u32;
            let at = place(*from);
            points.extend([id, at].map(u32::to_le_bytes).concat());
            points.extend(b"data");
            points.extend([0, 0, at].map(u32::to_le_bytes).concat());
            let own = [&id.to_le_bytes()[..], title.as_bytes(), b"\0"].concat();
            names.extend(chunk(b"labl", &own));
            if to > from {
                let own = [id, place(*to) - at, 0, 0, 0]
                    .map(u32::to_le_bytes)
                    .concat();
                names.extend(chunk(b"ltxt", &own));
            }
        }
        let mut body = chunk(b"fmt ", &form);
        if info.len() > 4 {
            body.extend(chunk(b"LIST", &info));
        }
        if !p.labels.is_empty() {
            body.extend(chunk(b"cue ", &points));
            body.extend(chunk(b"LIST", &names));
        }
        let data = self.frames * self.each();
        let whole = 4 + 36 + body.len() as u64 + 8 + data;
        let long = u32::try_from(whole).is_err();
        let mut out = if long { b"RF64" } else { b"RIFF" }.to_vec();
        let small = |n: u64| if long { u32::MAX } else { n as u32 };
        out.extend(small(whole).to_le_bytes());
        out.extend(b"WAVE");
        // 大小四个字节写不下的，写在这里；写得下的留着空。
        let mut sizes = [whole, data, self.frames].map(u64::to_le_bytes).concat();
        sizes.extend([0; 4]);
        out.extend(chunk(if long { b"ds64" } else { b"JUNK" }, &sizes));
        out.extend(body);
        out.extend(b"data");
        out.extend(small(data).to_le_bytes());
        out
    }

    /// 从第 `from` 个采样起的一段，照 WAV 的写法。
    fn part(self, mixer: &mut Mixer, from: u64, n: usize) -> Vec<u8> {
        let n = n.min((self.frames - from) as usize);
        let mut own = vec![[0.0; 2]; n];
        mixer.mix(from, &mut own);
        let mut out = Vec::with_capacity(n * self.each() as usize);
        for [l, r] in own {
            for v in [l, r].into_iter().take(1 + usize::from(self.wide)) {
                if self.deep {
                    let v = (v * 8_388_608.0).clamp(-8_388_608.0, 8_388_607.0) as i32;
                    out.extend(&v.to_le_bytes()[..3]);
                } else {
                    let v = (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                    out.extend(v.to_le_bytes());
                }
            }
        }
        out
    }
}

/// 混到一半的临时文件，和它的资料夹。放开声音时停下来，再把资料夹删掉。
struct Making {
    filling: Arc<Filling>,
    stop: Arc<AtomicBool>,
    _known: Registered,
    _dir: Scratch,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.filling.close();
    }
}

/// 长的混到临时文件里：先混好开头，别的在后台混，听的人跳到哪儿先混哪儿。
fn later(
    path: &Path,
    mut mixer: Mixer,
    shape: Shape,
    head: &[u8],
    whole: u64,
) -> std::io::Result<Source> {
    let dir = Scratch::new()?;
    let own = dir.dir.join("mix.wav");
    let file = File::create_new(&own)?;
    file.set_len(whole)?;
    let filling = Filling::new(whole, Duration::from_secs(30));
    let known = fill::register(&own, &filling);
    let (start, each) = (head.len() as u64, shape.each());
    let put = move |mixer: &mut Mixer, file: &File, f: &Filling, from: u64| {
        let b = shape.part(mixer, from, RUN);
        let at = start + from * each;
        write(file, &b, at)?;
        f.add(at, at + b.len() as u64);
        std::io::Result::Ok(())
    };
    write(&file, head, 0)?;
    filling.add(0, start);
    put(&mut mixer, &file, &filling, 0)?;
    let stop = Arc::new(AtomicBool::new(false));
    let made = Making {
        filling: Arc::clone(&filling),
        stop: Arc::clone(&stop),
        _known: known,
        _dir: dir,
    };
    specular_thread::spawn("ariadne-tape", move || {
        while !stop.load(Ordering::Relaxed) && !crate::scratch::closing() {
            let Some((at, _)) = filling.next_fetch(1) else {
                break;
            };
            // 从整段的开头混起，免得同一段混两遍。
            let from = at.saturating_sub(start) / each;
            if put(&mut mixer, &file, &filling, from).is_err() {
                filling.close();
                break;
            }
        }
    });
    Ok(Source::open(&own)?.named(path).keeping(made))
}

fn write(file: &File, mut b: &[u8], mut at: u64) -> std::io::Result<()> {
    while !b.is_empty() {
        let n = file.seek_write(b, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        b = &b[n..];
        at += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
