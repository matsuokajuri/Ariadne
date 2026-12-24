//! 兜底：播放引擎读不了的容器和编码，交给 ffmpeg。
//!
//! 两种情况：
//!
//! - 容器认识、编码不认识（[`rescue`]）：引擎排好的样本表照用，只问 ffmpeg 这一路的参数。
//!   两边拆出来的头几包不一样时（比如它不知道这种编码怎么分块），才改用 ffmpeg 拆的。
//! - 容器也不认识（[`last`]）：整个文件拆一遍，记下每一包在哪里。
//!
//! 能在文件里找到原样的，样本表只记位置；拆包时改过的（拼起来的、加了头的）存一份副本。

use std::borrow::Cow;
use std::sync::{Arc, Mutex, PoisonError};

use specular_core::Source;
use specular_video::foreign::{Gather, Gathered, OWN, Opened, Trouble};
use specular_video::mp4::{
    AudioCodec, AudioTrack, Codec, Colour, Edit, Error, Layout, Movie, Result, Sample, SoundExtra,
    VideoTrack,
};

use crate::ffmpeg::{self, File, N, NO_TIME, Packet, Stream};

/// 位置的最高位：数据在自己存的副本里，不在文件里。
const KEPT: u64 = 1 << 63;
/// 副本最多存多少，防着一个文件吃光内存。
const MOST: usize = 1 << 30;
/// 样本数量的上限，防着坏文件。
const MANY: usize = 20_000_000;

/// 拆包时存下的副本。
struct Kept(Vec<u8>);

impl Gather for Kept {
    fn read<'a>(&self, data: &'a [u8], s: &Sample) -> Option<Cow<'a, [u8]>> {
        let at = usize::try_from(s.offset & !KEPT).ok()?;
        let r = at..at.checked_add(s.size as usize)?;
        if s.offset & KEPT == 0 {
            data.get(r).map(Cow::Borrowed)
        } else {
            self.0.get(r).map(|b| Cow::Owned(b.to_vec()))
        }
    }
}

/// 给关键帧前面加上记号，见 [`keyed`]。
struct Marked(Layout);

impl Gather for Marked {
    fn read<'a>(&self, data: &'a [u8], s: &Sample) -> Option<Cow<'a, [u8]>> {
        let b = self.0.read(data, s)?;
        Some(if s.sync {
            Cow::Owned([&ffmpeg::KEY[..], &b].concat())
        } else {
            b
        })
    }
}

/// 这些解码器要知道一包是不是关键帧：不是的就在前一帧上改。
fn keyed(name: &str, layout: Layout) -> Layout {
    let ask = ["agm", "flashsv2", "ilbm", "pdv", "png", "webp", "zerocodec"];
    if ask.contains(&name) {
        Layout::Foreign(Gathered(Arc::new(Marked(layout))))
    } else {
        layout
    }
}

struct Entry {
    offset: u64,
    size: u32,
    pts: i64,
    dts: i64,
    length: i64,
    key: bool,
}

/// 一路流的样本，还没换算时间。
#[derive(Default)]
struct Table {
    list: Vec<Entry>,
    kept: Vec<u8>,
    /// 上一包的末尾：裸流是一包挨一包的。
    end: usize,
    side: Vec<u8>,
}

impl Table {
    /// 记下一包；太多了返回假。
    fn add(&mut self, data: &[u8], p: &Packet) -> bool {
        let n = p.data.len();
        let same = |at: usize| data.get(at..at.saturating_add(n)) == Some(p.data);
        let found = if !p.side.is_empty() {
            None
        } else if same(self.end) {
            Some(self.end)
        } else {
            // 位置有时指着这一块的头，数据在后面一点。
            usize::try_from(p.pos)
                .ok()
                .and_then(|at| (at..at.saturating_add(65)).find(|&k| same(k)))
        };
        let (offset, size) = match found {
            Some(at) => {
                self.end = at + n;
                (at as u64, n)
            }
            None => {
                let at = self.kept.len() as u64 | KEPT;
                self.kept.extend_from_slice(&p.side);
                self.kept.extend_from_slice(p.data);
                (at, p.side.len() + n)
            }
        };
        if self.list.is_empty() {
            self.side.clone_from(&p.side);
        }
        self.list.push(Entry {
            offset,
            size: u32::try_from(size).unwrap_or(0),
            pts: p.pts,
            dts: p.dts,
            length: p.length,
            key: p.key,
        });
        self.kept.len() <= MOST && self.list.len() <= MANY
    }

    fn layout(&mut self) -> Layout {
        if self.kept.is_empty() {
            Layout::Contiguous
        } else {
            Layout::Foreign(Gathered(Arc::new(Kept(std::mem::take(&mut self.kept)))))
        }
    }

    /// 第一个有时间的，微秒。
    fn first(&self, c: &Clock) -> Option<i64> {
        let at = self.list.iter().take(64).filter_map(Entry::shown).min()?;
        Some(c.us(at))
    }
}

impl Entry {
    fn shown(&self) -> Option<i64> {
        [self.pts, self.dts].into_iter().find(|t| *t != NO_TIME)
    }
}

/// 一路流的时间单位：每秒 `scale` 格，流里的 1 是 `num` 格。
struct Clock {
    num: i64,
    scale: u32,
    /// 不写时间的，每个样本当作多长（流里的单位）。
    step: i64,
}

impl Clock {
    fn new(s: &Stream) -> Clock {
        let (num, den) = (s.get(N::BaseNum), s.get(N::BaseDen));
        let (num, scale) = match u32::try_from(den) {
            Ok(d) if d > 0 && num > 0 => (num, d),
            _ => (1, 1000),
        };
        let (f, d) = (s.get(N::FpsNum), s.get(N::FpsDen));
        let step = if f > 0 && d > 0 {
            i64::from(scale).saturating_mul(d) / num.saturating_mul(f).max(1)
        } else if s.get(N::Rate) > 0 && s.get(N::Frame) > 0 {
            i64::from(scale).saturating_mul(s.get(N::Frame))
                / num.saturating_mul(s.get(N::Rate)).max(1)
        } else {
            i64::from(scale) / 25 / num
        };
        Clock {
            num,
            scale,
            step: step.max(1),
        }
    }

    fn us(&self, t: i64) -> i64 {
        (i128::from(t) * i128::from(self.num) * 1_000_000 / i128::from(self.scale)) as i64
    }

    fn ticks(&self, us: i64) -> i64 {
        (i128::from(us) * i128::from(self.scale) / 1_000_000) as i64
    }

    /// 换成引擎的样本表，`from` 微秒是零点；连同总长。
    fn samples(&self, list: &[Entry], from: i64) -> (Vec<Sample>, u64) {
        let zero = self.ticks(from);
        let mut out: Vec<Sample> = Vec::with_capacity(list.len());
        let (mut next, mut last, mut end) = (0, 0u64, 0);
        for e in list {
            let at = |t: i64| t.saturating_mul(self.num).saturating_sub(zero);
            let shown = e.shown().map_or(next, at);
            let length = if e.length > 0 { e.length } else { self.step };
            let length = length.saturating_mul(self.num);
            next = shown.saturating_add(length);
            end = end.max(next);
            let dts = if e.dts == NO_TIME { shown } else { at(e.dts) };
            last = last.max(u64::try_from(dts).unwrap_or(0));
            out.push(Sample {
                offset: e.offset,
                size: e.size,
                dts: last,
                cts: shown,
                duration: u32::try_from(length).unwrap_or(u32::MAX),
                sync: e.key,
            });
        }
        (out, u64::try_from(end).unwrap_or(0))
    }
}

fn extension(source: &Source) -> String {
    let e = source.path().extension();
    format!("a.{}", e.map(|e| e.to_string_lossy()).unwrap_or_default())
}

fn is_picture(s: &Stream) -> bool {
    s.get(N::Kind) == 1
}

fn is_sound(s: &Stream) -> bool {
    s.get(N::Kind) == 2
}

fn known(s: &Stream) -> bool {
    s.get(N::Known) != 0
}

/// 画面：引擎自己有的编码交还给它（能用显卡），别的留给 ffmpeg。
fn picture(s: &Stream, t: &mut Table, data: &[u8], from: i64) -> VideoTrack {
    let c = Clock::new(s);
    // 裸流不说哪些是关键帧，ffmpeg 就全都标上；不是每帧独立的编码，只有第一帧靠得住。
    if s.get(N::Intra) == 0 && t.list.iter().all(|e| e.key) {
        t.list.iter_mut().skip(1).for_each(|e| e.key = false);
    }
    let (mut samples, duration) = c.samples(&t.list, from);
    // 整个流没写时间、又有 B 帧：次序由解码器排，它晚几帧给，时间就提前几帧，末尾补几个空的（见 `Video::decode`）。
    let blind = s.get(N::Delay) > 0 && t.list.iter().all(|e| e.pts == NO_TIME);
    let layout = t.layout();
    let own = |k: N| u32::try_from(s.get(k)).unwrap_or(0);
    let (codec, config) = match s.name.as_str() {
        "h264" => (Codec::H264, s.extra.clone()),
        "hevc" => (Codec::Hevc, s.extra.clone()),
        "mpeg1video" => (Codec::Mpeg1, s.extra.clone()),
        "mpeg2video" => (Codec::Mpeg2, s.extra.clone()),
        "mpeg4" => (Codec::Mpeg4, s.extra.clone()),
        "vp8" => (Codec::Vp8, Vec::new()),
        "vp9" => (Codec::Vp9, Vec::new()),
        "av1" => (Codec::Av1, s.extra.clone()),
        "mjpeg" => (Codec::Mjpeg, Vec::new()),
        "dvvideo" => (Codec::Dv, Vec::new()),
        _ => {
            let mut s = s.clone();
            s.side = std::mem::take(&mut t.side);
            if blind {
                let first = samples.iter().map_while(|x| layout.read(data, x));
                let late = ffmpeg::late(&s, first.take(40)) as i64;
                let step = c.step.saturating_mul(c.num);
                samples
                    .iter_mut()
                    .for_each(|x| x.cts -= late.saturating_mul(step));
                for _ in 0..late {
                    let Some(&(mut x)) = samples.last() else {
                        break;
                    };
                    (x.size, x.sync) = (0, false);
                    x.cts += step;
                    x.dts += step.unsigned_abs();
                    samples.push(x);
                }
            } else {
                s.set(N::Delay, 0);
            }
            (Codec::Other(OWN), s.pack())
        }
    };
    let aspect = (own(N::AspectNum), own(N::AspectDen));
    let mut v = VideoTrack {
        codec: Some(codec),
        config,
        width: own(N::Width),
        height: own(N::Height),
        rotation: (s.get(N::Rotation).rem_euclid(360) / 90 * 90) as u16,
        timescale: c.scale,
        duration,
        sample_count: samples.len() as u32,
        samples,
        colour: colour(s),
        pixel_aspect: Some(aspect).filter(|(a, b)| *a > 0 && *b > 0 && a != b),
        layout: keyed(&s.name, layout),
        ..VideoTrack::default()
    };
    v.display = v.shown_size();
    v
}

fn colour(s: &Stream) -> Option<Colour> {
    let one = |k| u16::try_from(s.get(k)).unwrap_or(2);
    let c = Colour {
        primaries: one(N::Primaries),
        transfer: one(N::Transfer),
        matrix: one(N::Matrix),
        full_range: s.get(N::Range) == 2,
    };
    let said = c.primaries != 2 || c.transfer != 2 || c.full_range;
    said.then_some(c)
}

fn sound(s: &Stream, t: &mut Table, from: i64) -> AudioTrack {
    let c = Clock::new(s);
    let (samples, duration) = c.samples(&t.list, from);
    let mut s = s.clone();
    s.side = std::mem::take(&mut t.side);
    AudioTrack {
        codec: AudioCodec::Other(OWN, 0),
        channels: u16::try_from(s.get(N::Channels)).unwrap_or(0).max(1),
        // 有的要解出来才知道；这里不能是零，不然当作没有声音。
        sample_rate: u32::try_from(s.get(N::Rate)).unwrap_or(0).max(1),
        timescale: c.scale,
        duration,
        sample_count: samples.len() as u32,
        samples,
        edit: Edit::default(),
        layout: t.layout(),
        extra: SoundExtra {
            head: s.pack(),
            ..SoundExtra::default()
        },
    }
}

/// 把想要的几路从头到尾拆一遍；太大了返回 `None`。
fn read(f: &mut File, data: &[u8], want: &[usize]) -> Option<Vec<Table>> {
    f.only(want);
    let mut all: Vec<Table> = want.iter().map(|_| Table::default()).collect();
    while let Some(p) = f.next() {
        let Some(k) = want.iter().position(|w| *w == p.stream) else {
            continue;
        };
        if !all[k].add(data, &p) {
            return None;
        }
    }
    Some(all)
}

/// 播放引擎拆开了但放不了的：补上 ffmpeg 的参数，让它来解。
pub fn rescue(source: &Source, m: &mut Movie, what: Trouble) {
    let (data, name) = (source.bytes(), extension(source));
    // 文件头里往往就有全部参数；没有的（TS 这类）再先解几帧看看。
    for deep in [false, true] {
        let Some(mut f) = File::open(data, &name, deep) else {
            return;
        };
        let streams = f.streams();
        let find = |ask: bool, kind: fn(&Stream) -> bool, id: Option<u64>| {
            let fits = |s: &Stream| ask && kind(s) && known(s);
            let named = |s: &Stream| fits(s) && id.is_some_and(|id| s.get(N::Id) == id as i64);
            let first = || streams.iter().position(fits);
            streams.iter().position(named).or_else(first)
        };
        let v = find(what.picture, is_picture, None);
        let a = find(what.sound, is_sound, what.track);
        // 只看头时，宽高和声道可能还没有。
        let ready = |i: Option<usize>, k: N| i.is_none_or(|i| streams[i].get(k) > 0);
        let missing = (what.picture && v.is_none()) || (what.sound && a.is_none());
        if !deep && (missing || !ready(v, N::Width) || !ready(a, N::Channels)) {
            continue;
        }
        let want: Vec<usize> = v.into_iter().chain(a).collect();
        if want.is_empty() {
            return;
        }
        let first = heads(&mut f, &want);
        let same = |i: Option<usize>, layout: Option<&Layout>, samples: Option<&[Sample]>| {
            let (Some(i), Some(l), Some(s)) = (i, layout, samples) else {
                return false;
            };
            let mine: Vec<_> = first.iter().filter(|p| p.0 == i).collect();
            !mine.is_empty()
                && s.len() >= mine.len()
                && mine
                    .iter()
                    .zip(s)
                    .all(|(p, s)| l.read(data, s).is_some_and(|b| b[..] == p.2[..]))
        };
        let old = m.video.as_ref();
        let keep_v = same(v, old.map(|t| &t.layout), old.map(|t| &t.samples[..]));
        let old = m.audio.as_ref();
        let keep_a = same(a, old.map(|t| &t.layout), old.map(|t| &t.samples[..]));
        let with_side = |i: usize| {
            let mut s = streams[i].clone();
            if let Some(p) = first.iter().find(|p| p.0 == i) {
                s.side.clone_from(&p.1);
            }
            s
        };
        if let (Some(i), true, Some(t)) = (v, keep_v, m.video.as_mut()) {
            t.codec = Some(Codec::Other(OWN));
            let mut s = with_side(i);
            s.set(N::Delay, 0);
            t.config = s.pack();
            t.layout = keyed(&s.name, std::mem::take(&mut t.layout));
            if t.width == 0 || t.height == 0 {
                let own = |k| u32::try_from(streams[i].get(k)).unwrap_or(0);
                (t.width, t.height) = (own(N::Width), own(N::Height));
                t.display = t.shown_size();
            }
        }
        if let (Some(i), true, Some(t)) = (a, keep_a, m.audio.as_mut()) {
            t.codec = AudioCodec::Other(OWN, 0);
            t.extra.head = with_side(i).pack();
        }
        let redo: Vec<usize> = v
            .filter(|_| !keep_v)
            .into_iter()
            .chain(a.filter(|_| !keep_a))
            .collect();
        if !redo.is_empty() {
            again(data, &name, deep, &redo, m);
        }
        return;
    }
}

/// 头几包：是哪一路、附加数据、内容。
fn heads(f: &mut File, want: &[usize]) -> Vec<(usize, Vec<u8>, Vec<u8>)> {
    f.only(want);
    let mut out: Vec<(usize, Vec<u8>, Vec<u8>)> = Vec::new();
    for _ in 0..2000 {
        let Some(p) = f.next() else { break };
        if out.iter().filter(|o| o.0 == p.stream).count() < 3 {
            out.push((p.stream, p.side.clone(), p.data.to_vec()));
        }
        if want
            .iter()
            .all(|w| out.iter().filter(|o| o.0 == *w).count() == 3)
        {
            break;
        }
    }
    out
}

/// 这几路的样本表用 ffmpeg 重新拆。
fn again(data: &[u8], name: &str, deep: bool, want: &[usize], m: &mut Movie) {
    let Some(mut f) = File::open(data, name, deep) else {
        return;
    };
    let streams = f.streams();
    let (.., start) = f.whole();
    let from = if start == NO_TIME { 0 } else { start };
    let Some(all) = read(&mut f, data, want) else {
        return;
    };
    for (i, mut t) in want.iter().zip(all).filter(|(_, t)| !t.list.is_empty()) {
        let s = &streams[*i];
        if is_picture(s) {
            m.video = Some(picture(s, &mut t, data, from));
        } else {
            let extra = m.audio.take().map(|a| a.extra).unwrap_or_default();
            let mut a = sound(s, &mut t, from);
            a.extra = SoundExtra {
                head: a.extra.head,
                ..extra
            };
            m.audio = Some(a);
            m.has_audio = true;
        }
    }
}

/// 上一个兜底打开的文件：放一首歌要问好几次，不用每次从头拆。
static RECENT: Mutex<Option<(std::path::PathBuf, usize, bool, Movie)>> = Mutex::new(None);

/// 谁都不认识的容器。
pub fn last(source: &Source, samples: bool) -> Option<Result<Movie>> {
    let data = source.bytes();
    let key = (source.path().to_owned(), data.len(), samples);
    let mut recent = RECENT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((p, n, s, m)) = recent.as_ref()
        && (p, n, s) == (&key.0, &key.1, &key.2)
    {
        return Some(Ok(m.clone()));
    }
    let r = whole(source, samples)?;
    if let Ok(m) = &r {
        *recent = Some((key.0, key.1, key.2, m.clone()));
    }
    Some(r)
}

/// 像不像 ffmpeg 认识的文件；`sure`：内容就像，不只是扩展名对。
pub fn recognises(source: &Source, sure: bool) -> bool {
    ffmpeg::probe(source.bytes(), &extension(source))
        .is_some_and(|(_, score)| if sure { score > 50 } else { score > 25 })
}

/// 里面有没有放得了的画面。
pub fn has_picture(source: &Source) -> bool {
    File::open(source.bytes(), &extension(source), true)
        .is_some_and(|f| f.streams().iter().any(|s| is_picture(s) && known(s)))
}

/// 当影片或者歌曲打开；打不开是 `None`。
pub fn open(source: &Arc<Source>) -> Option<Arc<dyn specular_decode::Session>> {
    let format = specular_decode::Format::VideoStream;
    specular_video::session::open_any(Arc::clone(source), format).ok()
}

fn whole(source: &Source, samples: bool) -> Option<Result<Movie>> {
    let (data, name) = (source.bytes(), extension(source));
    if !recognises(source, false) {
        return None;
    }
    let mut f = File::open(data, &name, true)?;
    let streams = f.streams();
    let find = |kind: fn(&Stream) -> bool| {
        let fits = |s: &&Stream| kind(s);
        let good = streams.iter().position(|s| kind(s) && known(s));
        good.or_else(|| streams.iter().position(|s| fits(&s)))
    };
    let (v, a) = (find(is_picture), find(is_sound));
    let (format, length, start) = f.whole();
    if v.is_none() && a.is_none() {
        return None;
    }
    let mut m = Movie {
        brand: *b"any ",
        timescale: 1_000_000,
        duration_us: u64::try_from(length).ok().filter(|d| *d > 0),
        tags: f.tags(),
        ..Movie::default()
    };
    specular_log::debug!(target: specular_log::DECODE, "video: read as {format}");
    let want: Vec<usize> = v.into_iter().chain(a).collect();
    let all = if samples {
        match read(&mut f, data, &want) {
            Some(all) => all,
            None => {
                return Some(Err(Error::Unsupported(format!(
                    "too large a {format} file"
                ))));
            }
        }
    } else {
        want.iter().map(|_| Table::default()).collect()
    };
    let from = want
        .iter()
        .zip(&all)
        .filter_map(|(i, t)| t.first(&Clock::new(&streams[*i])))
        .min()
        .unwrap_or(if start == NO_TIME { 0 } else { start });
    for (i, mut t) in want.into_iter().zip(all) {
        if samples && t.list.is_empty() {
            continue;
        }
        let s = &streams[i];
        if is_picture(s) {
            m.video = Some(picture(s, &mut t, data, from));
        } else {
            m.audio = Some(sound(s, &mut t, from));
            m.has_audio = true;
        }
    }
    if m.video.is_none() && m.audio.is_none() {
        return None;
    }
    // 只写了一半的、随便猜的总长不可信，按样本算。
    if samples {
        let end = |d: u64, s: u32| d as u128 * 1_000_000 / u128::from(s.max(1));
        let v = m.video.as_ref().map_or(0, |v| end(v.duration, v.timescale));
        let a = m.audio.as_ref().map_or(0, |a| end(a.duration, a.timescale));
        m.duration_us = u64::try_from(v.max(a)).ok().filter(|d| *d > 0);
    }
    Some(Ok(m))
}

/// 兜底的声音。`data` 是空的时候只问放不放得了。
pub fn sounds(t: &AudioTrack, data: &[u8]) -> Option<std::result::Result<Opened, String>> {
    let s = Stream::unpack(&t.extra.head)?;
    if !known(&s) {
        return Some(Err("no decoder for it".into()));
    }
    let scale = f64::from(t.timescale.max(1));
    let each = t.duration as f64 / scale / t.samples.len().max(1) as f64;
    let first: Vec<Vec<u8>> = t
        .samples
        .iter()
        .take(if data.is_empty() { 0 } else { 12 })
        .filter_map(|x| t.sample_data(data, x).map(Cow::into_owned))
        .collect();
    Some(ffmpeg::any_sound(&s, each, &first))
}

/// 编码的名字，给人看的。
pub fn name(config: &[u8]) -> Option<String> {
    let s = Stream::unpack(config)?;
    let long = s.title.split([',', '(']).next().unwrap_or_default().trim();
    let short = if long.is_empty() { &s.name } else { long };
    Some(short.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/tests/data/any-{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    fn read(name: &str, b: Vec<u8>) -> Option<(Arc<Source>, Movie)> {
        crate::install();
        let s = Arc::new(Source::from_vec(name, b));
        let m = specular_video::parse_source(&s, true, None).ok()?;
        Some((s, m))
    }

    fn sum<'a>(b: impl Iterator<Item = &'a u8>) -> u64 {
        b.fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
        })
    }

    /// 容器或编码播放引擎不认识的：每一帧、每个时间都和 ffmpeg 解出来的一样（校验值是它的输出算的）。
    #[test]
    fn pictures_match_ffmpeg() {
        for (name, codec, count, want) in [
            ("huff.avi", "HuffYUV", 5, 0x35be_7c5e_e22e_6b66_u64),
            (
                "zmbv.avi",
                "Zip Motion Blocks Video",
                10,
                0xf520_c5e7_1ac7_2f4f,
            ),
            ("vvc.mkv", "H.266 / VVC", 10, 0xf533_e379_c5dc_1a9d),
            // 裸流，没有时间：次序由解码器排。
            ("raw.vvc", "H.266 / VVC", 10, 0xf533_e379_c5dc_1a9d),
            ("snow.nut", "Snow", 10, 0xf2c1_30a5_4d47_aef2),
            // 解码器要知道是不是关键帧，不然会把前一帧加进来。
            ("png.mov", "PNG", 10, 0xf520_c5e7_1ac7_2f4f),
            (
                "flash.swf",
                "FLV / Sorenson Spark / Sorenson H.263",
                10,
                0x703b_99bd_62ec_3f4e,
            ),
            // 播放引擎认识 H.263，但不会这种扩展的写法。
            ("plus.avi", "H.263 / H.263-1996", 10, 0x4c3c_e424_8391_fb9f),
        ] {
            let (s, m) = read(name, file(name)).expect(name);
            let t = m.video.expect(name);
            assert_eq!(super::name(&t.config).as_deref(), Some(codec), "{name}");
            let mut d = ffmpeg::pictures(&t).unwrap();
            let mut all: Vec<_> = t
                .samples
                .iter()
                .filter_map(|x| {
                    let p = d.decode(&t.sample_data(s.bytes(), x).unwrap()).unwrap()?;
                    Some((t.us(x.cts) / 1000, p.planes))
                })
                .collect();
            all.sort_by_key(|p| p.0);
            let times: Vec<i64> = all.iter().map(|p| p.0).collect();
            let even: Vec<i64> = (0..count).map(|k| k * 40).collect();
            assert_eq!(times, even, "{name}");
            assert_eq!(sum(all.iter().flat_map(|p| &p.1).flatten()), want, "{name}");
        }
    }

    #[test]
    fn sounds_match_ffmpeg() {
        for (name, codec, want) in [
            ("a.adx", "SEGA CRI ADX ADPCM", 0x6f96_c857_92e8_e731_u64),
            ("a.aptx", "aptX", 0xaf97_3d68_31e6_2bd7),
            ("snow.nut", "FLAC", 0x9838_123f_3bb7_ea25),
        ] {
            let (s, m) = read(name, file(name)).expect(name);
            let t = m.audio.expect(name);
            assert_eq!(super::name(&t.extra.head).as_deref(), Some(codec), "{name}");
            let (mut d, channels, rate) = sounds(&t, s.bytes()).unwrap().unwrap();
            assert_eq!((channels, rate), (2, 48_000), "{name}");
            let mut out = Vec::new();
            for x in &t.samples {
                let b = t.sample_data(s.bytes(), x).expect(name);
                d.decode(&b, &mut out).expect(name);
            }
            d.flush(&mut out);
            assert_eq!(out.len(), 38_400, "{name}");
            let b: Vec<u8> = out.iter().flat_map(|v| v.to_le_bytes()).collect();
            assert_eq!(sum(b.iter()), want, "{name}");
        }
    }

    /// 播放引擎自己会的编码交还给它，能用显卡。
    #[test]
    fn known_codecs_go_back() {
        let (_, m) = read("b.m4v", file("b.m4v")).unwrap();
        let t = m.video.unwrap();
        assert_eq!((t.codec, t.samples.len()), (Some(Codec::Mpeg4), 10));
        assert!(t.samples.iter().any(|s| s.cts != s.dts as i64));
    }

    #[test]
    fn other_files_are_not_taken() {
        crate::install();
        let guess = |n: &str, b: &[u8]| {
            let s = Source::from_vec(n, b.to_vec());
            (recognises(&s, true), recognises(&s, false))
        };
        assert_eq!(
            guess("a.txt", "一段文字，不是影片。\n".repeat(50).as_bytes()),
            (false, false)
        );
        assert_eq!(guess("a.bin", &[0; 5000]), (false, false));
        assert!(guess("a.nut", &file("snow.nut")).0);
    }

    /// 坏文件、半截文件都不能让程序崩掉。
    #[test]
    fn broken_files_do_not_panic() {
        for name in [
            "huff.avi",
            "zmbv.avi",
            "vvc.mkv",
            "raw.vvc",
            "snow.nut",
            "png.mov",
            "flash.swf",
            "plus.avi",
            "a.adx",
            "a.aptx",
            "b.m4v",
        ] {
            let whole = file(name);
            for k in 1..40_u32 {
                let mut b = whole.clone();
                if k % 4 == 0 {
                    b.truncate(whole.len() * k as usize / 40);
                } else {
                    let mut x = k * 7919;
                    for _ in 0..30 {
                        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        let most = if k % 2 == 0 { 600 } else { 1 << 30 };
                        let at = (x >> 8) as usize % b.len().min(most);
                        b[at] = x as u8;
                    }
                }
                let Some((s, m)) = read(name, b) else {
                    continue;
                };
                if let Some(t) = &m.video
                    && let Ok(mut d) = ffmpeg::pictures(t)
                {
                    for x in t.samples.iter().take(40) {
                        if let Some(b) = t.sample_data(s.bytes(), x) {
                            let _ = d.decode(&b);
                        }
                    }
                }
                if let Some(t) = &m.audio
                    && let Some(Ok((mut d, ..))) = sounds(t, s.bytes())
                {
                    let mut out = Vec::new();
                    for x in t.samples.iter().take(200) {
                        if let Some(b) = t.sample_data(s.bytes(), x) {
                            let _ = d.decode(&b, &mut out);
                        }
                    }
                }
            }
        }
    }
}
