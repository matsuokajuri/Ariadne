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
use specular_video::extras::TrackInfo;
use specular_video::foreign::{Gather, Gathered, OWN, Opened, Trouble};
use specular_video::mp4::{
    AudioCodec, AudioTrack, Codec, Colour, Edit, Error, Layout, Movie, Result, Sample, SoundExtra,
    VideoTrack,
};

use crate::far::{self, File};
use crate::ffmpeg::{self, N, NO_TIME, Stream};
use crate::works::{Entry, KEPT, Table};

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

fn layout(t: &mut Table) -> Layout {
    if t.kept.is_empty() {
        Layout::Contiguous
    } else {
        Layout::Foreign(Gathered(Arc::new(Kept(std::mem::take(&mut t.kept)))))
    }
}

/// 第一个有时间的，微秒。
fn first(t: &Table, c: &Clock) -> Option<i64> {
    let at = t.list.iter().take(64).filter_map(shown).min()?;
    Some(c.us(at))
}

fn shown(e: &Entry) -> Option<i64> {
    [e.pts, e.dts].into_iter().find(|t| *t != NO_TIME)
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
            let shown = shown(e).map_or(next, at);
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
    let mut settles = 0;
    let layout = layout(t);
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
                let late = far::late(&s, first.take(40));
                // 从中间的关键帧开始放：先是晚几帧，再是显示在关键帧前面、解不出来的几帧（一组最多 32 帧）。
                settles = late + 31;
                let step = c.step.saturating_mul(c.num);
                samples
                    .iter_mut()
                    .for_each(|x| x.cts -= step.saturating_mul(late as i64));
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
        settles,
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

/// 有的声音一包只有不到一毫秒，一首歌几十万包，一包一包送去解太慢：挨着的几包并成一个样本。
/// 返回每包多少字节；没有并是 0。
fn group(t: &mut Table, c: &Clock) -> i64 {
    /// 并到这么长，微秒。
    const LONG: i64 = 20_000;
    let Some((a, z)) = t.list.first().zip(t.list.last()) else {
        return 0;
    };
    let (size, length) = (a.size, a.length);
    let many = LONG / c.us(length).max(1);
    // 大小都一样才拆得回来；末尾的一包可以短。
    let even = t.list[..t.list.len() - 1].iter().all(|e| e.size == size);
    if many < 2 || length <= 0 || size == 0 || !even || z.size > size || !t.side.is_empty() {
        return 0;
    }
    let mut out: Vec<Entry> = Vec::new();
    for e in t.list.drain(..) {
        if let Some(o) = out.last_mut() {
            let after = |t: i64| match t {
                NO_TIME => Some(t),
                t => t.checked_add(o.length),
            };
            let on_time = (after(o.pts), after(o.dts)) == (Some(e.pts), Some(e.dts));
            let beside = o.offset.checked_add(o.size.into()) == Some(e.offset);
            let room = o.size.is_multiple_of(size) && o.length < length * many;
            if on_time && beside && room {
                o.size += e.size;
                o.length += e.length;
                continue;
            }
        }
        out.push(e);
    }
    t.list = out;
    size.into()
}

fn sound(s: &Stream, t: &mut Table, from: i64) -> AudioTrack {
    let c = Clock::new(s);
    let group = group(t, &c);
    let (samples, duration) = c.samples(&t.list, from);
    let mut s = s.clone();
    s.set(N::Group, group);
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
        layout: layout(t),
        extra: SoundExtra {
            head: s.pack(),
            ..SoundExtra::default()
        },
    }
}

/// 播放引擎拆开了但放不了的：补上 ffmpeg 的参数，让它来解。
pub fn rescue(source: &Source, m: &mut Movie, what: Trouble) {
    let (data, name) = (source.bytes(), extension(source));
    // 文件头里往往就有全部参数；没有的（TS 这类）再先解几帧看看。
    for deep in [false, true] {
        let Ok(Some(mut f)) = File::open(source, &name, deep) else {
            return;
        };
        let streams = std::mem::take(&mut f.streams);
        let find = |ask: bool, kind: fn(&Stream) -> bool, id: Option<u64>| {
            let fits = |s: &Stream| ask && kind(s) && known(s);
            let named = |s: &Stream| fits(s) && id.is_some_and(|id| s.get(N::Id) == id as i64);
            let first = || streams.iter().position(fits);
            // 有的容器两边编号不一样，就按次序找。
            let nth = || {
                let mut all = (0..streams.len()).filter(|i| kind(&streams[*i]));
                let i = all.nth(id.and(Some(what.nth))?)?;
                fits(&streams[i]).then_some(i)
            };
            streams.iter().position(named).or_else(nth).or_else(first)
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
        let first = f.heads(&want).unwrap_or_default();
        drop(f);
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
            again(source, &name, deep, &redo, m);
        }
        return;
    }
}

/// 这几路的样本表用 ffmpeg 重新拆。
fn again(source: &Source, name: &str, deep: bool, want: &[usize], m: &mut Movie) {
    let data = source.bytes();
    let Ok(Some(mut f)) = File::open(source, name, deep) else {
        return;
    };
    let Ok(Some(all)) = f.read(want) else {
        return;
    };
    let (streams, start) = (&f.streams, f.start);
    let from = if start == NO_TIME { 0 } else { start };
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
static RECENT: Mutex<Option<(Asked, Movie)>> = Mutex::new(None);

/// 哪个文件（路径、大小），要不要样本表，听第几路。
type Asked = (std::path::PathBuf, usize, bool, Option<u64>);

/// 谁都不认识的容器。
pub fn last(source: &Source, samples: bool, track: Option<u64>) -> Option<Result<Movie>> {
    let data = source.bytes();
    let key = (source.path().to_owned(), data.len(), samples, track);
    let mut recent = RECENT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((k, m)) = recent.as_ref()
        && *k == key
    {
        return Some(Ok(m.clone()));
    }
    let r = whole(source, samples, track)?;
    if let Ok(m) = &r {
        *recent = Some((key, m.clone()));
    }
    Some(r)
}

/// 这种容器里的几条声音；编号是第几路。
pub fn tracks(source: &Source) -> Vec<TrackInfo> {
    if !recognises(source, false) {
        return Vec::new();
    }
    let Ok(Some(f)) = File::open(source, &extension(source), true) else {
        return Vec::new();
    };
    let sounds = f.streams.iter().enumerate().filter(|(_, s)| is_sound(s));
    let first = sounds.clone().find(|(_, s)| known(s)).map(|(i, _)| i);
    sounds
        .map(|(i, s)| {
            let said = |k: &str| {
                let key = format!("{i}:{k}");
                let mut all = f.stream_tags.iter();
                let (_, v) = all.find(|t| t.0.eq_ignore_ascii_case(&key))?;
                Some(v.trim().to_owned()).filter(|v| !v.is_empty())
            };
            TrackInfo {
                id: i as u64,
                codec: s.title.clone(),
                lang: said("language").filter(|l| l != "und"),
                name: said("title"),
                default: first == Some(i),
                channels: u16::try_from(s.get(N::Channels)).unwrap_or(0),
                ..TrackInfo::default()
            }
        })
        .collect()
}

/// 像不像 ffmpeg 认识的文件；`sure`：内容就像，不只是扩展名对。解码进程起不来的时候说不准，
/// 算有点像：接着打开它，才说得出是怎么回事。
pub fn recognises(source: &Source, sure: bool) -> bool {
    match far::probe(source.bytes(), &extension(source)) {
        Ok(points) => points > if sure { 50 } else { 25 },
        Err(_) => !sure,
    }
}

/// 里面有没有放得了的画面。
pub fn has_picture(source: &Source) -> bool {
    File::open(source, &extension(source), true)
        .is_ok_and(|f| f.is_some_and(|f| f.streams.iter().any(|s| is_picture(s) && known(s))))
}

/// 当影片或者歌曲打开；打不开是 `None`，解码进程出了毛病的说出来。
pub fn open(
    source: &Arc<Source>,
) -> Option<specular_decode::Result<Arc<dyn specular_decode::Session>>> {
    use specular_decode::DecodeError::Unsupported;
    let format = specular_decode::Format::VideoStream;
    match specular_video::session::open_any(Arc::clone(source), format) {
        Err(Unsupported(why)) if why.contains("FFmpeg process") => Some(Err(Unsupported(why))),
        r => r.ok().map(Ok),
    }
}

fn whole(source: &Source, samples: bool, track: Option<u64>) -> Option<Result<Movie>> {
    let (data, name) = (source.bytes(), extension(source));
    if !recognises(source, false) {
        return None;
    }
    let mut f = match File::open(source, &name, true) {
        Ok(f) => f?,
        Err(why) => return Some(Err(Error::Unsupported(why))),
    };
    let mut streams = std::mem::take(&mut f.streams);
    // 这几种裸流的先后次序只有解码器知道；ffmpeg 拆包时写的时间是按只晚一帧猜的。
    let guessed = matches!(&*f.format, "avs2" | "avs3" | "evc");
    if guessed {
        streams.iter_mut().for_each(|s| s.set(N::Delay, 1));
    }
    let find = |kind: fn(&Stream) -> bool| {
        let fits = |s: &&Stream| kind(s);
        let good = streams.iter().position(|s| kind(s) && known(s));
        good.or_else(|| streams.iter().position(|s| fits(&s)))
    };
    let asked = track
        .and_then(|t| usize::try_from(t).ok())
        .filter(|i| streams.get(*i).is_some_and(is_sound));
    let (v, a) = (find(is_picture), asked.or_else(|| find(is_sound)));
    let (format, length, start) = (std::mem::take(&mut f.format), f.length, f.start);
    if v.is_none() && a.is_none() {
        return None;
    }
    let mut m = Movie {
        brand: *b"any ",
        timescale: 1_000_000,
        duration_us: u64::try_from(length).ok().filter(|d| *d > 0),
        tags: std::mem::take(&mut f.tags),
        ..Movie::default()
    };
    specular_log::debug!(target: specular_log::DECODE, "video: read as {format}");
    let want: Vec<usize> = v.into_iter().chain(a).collect();
    let mut all = if samples {
        match f.read(&want) {
            Ok(Some(all)) => all,
            Err(why) => return Some(Err(Error::Unsupported(why))),
            // 太大了。
            Ok(None) => return None,
        }
    } else {
        want.iter().map(|_| Table::default()).collect()
    };
    if guessed {
        let all = all.iter_mut().flat_map(|t| &mut t.list);
        all.for_each(|e| (e.pts, e.dts) = (NO_TIME, NO_TIME));
    }
    let from = want
        .iter()
        .zip(&all)
        .filter_map(|(i, t)| first(t, &Clock::new(&streams[*i])))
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
    Some(far::any_sound(&s, each, &first))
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
            let mut d = far::pictures(&t).unwrap();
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

    /// 一包不到一毫秒的声音并起来送；并不并，解出来都一样。
    #[test]
    fn tiny_packets_travel_together() {
        let (s, m) = read("a.adx", file("a.adx")).unwrap();
        let t = m.audio.unwrap();
        let how = Stream::unpack(&t.extra.head).unwrap();
        assert_eq!(how.get(N::Group), 36);
        // 19200 个采样，一包 32 个，30 包并成一个。
        assert_eq!((t.samples.len(), t.samples[0].size), (20, 1080));
        assert_eq!(t.samples[1].dts * 48_000 / u64::from(t.timescale), 960);
        let all = |t: &AudioTrack| {
            let (mut d, ..) = sounds(t, s.bytes()).unwrap().unwrap();
            let mut out = Vec::new();
            for x in &t.samples {
                d.decode(&t.sample_data(s.bytes(), x).unwrap(), &mut out)
                    .unwrap();
            }
            out
        };
        let mut one = t.clone();
        let mut how = how;
        how.set(N::Group, 0);
        one.extra.head = how.pack();
        one.samples = t
            .samples
            .iter()
            .flat_map(|x| (0..x.size / 36).map(move |k| (x, k)))
            .map(|(x, k)| Sample {
                offset: x.offset + u64::from(k) * 36,
                size: 36,
                ..*x
            })
            .collect();
        assert_eq!(one.samples.len(), 600);
        assert!(all(&t) == all(&one));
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
                    && let Ok(mut d) = far::pictures(t)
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
