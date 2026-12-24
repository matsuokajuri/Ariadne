//! RealMedia：`.rm`、`.rmvb` 和老的 `.ra`。
//!
//! - 文件是一串块：`PROP`、`CONT`（标题、作者）、每路一个 `MDPR`、然后 `DATA` 里全是小包。
//!   小包没有目录可查，要从头数一遍。
//! - 一帧画面常常拆在好几个小包里，每片前面有自己的小头；解码器要的是“片数 + 每片的位置 + 数据”，
//!   读的时候现拼（[`Pieces`]）。
//! - 声音为了抗丢包，几十块打散了存；读的时候排回原来的顺序。
//! - Matroska 里的 RealAudio 是同一套打散法，由 [`complete`] 处理。

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use specular_video::foreign::{Gather, Gathered};
use specular_video::mp4::{
    AudioCodec, AudioTrack, Codec, Edit, Error, Layout, Movie, Result, Sample, SoundExtra,
    VideoTrack,
};

/// 声音的时间按微秒记：一个包里的几块要均分。
const FINE: u32 = 1_000_000;
/// 小包数量的上限，防着坏文件。
const MOST: usize = 20_000_000;

fn bad(s: &str) -> Error {
    Error::Malformed(s.into())
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// 视频解码器要的那一段设置：`VIDO` 头后面的（Matroska 里存的也是整个头）。
pub fn video_setup(config: &[u8]) -> &[u8] {
    config.get(26..).unwrap_or_default()
}

/// 老文件里的文字没说编码：先当 UTF-8，再当中文，都不像就是西文。
fn text(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or_default();
    let s = std::str::from_utf8(b).map(Cow::Borrowed).ok();
    let s =
        s.or_else(|| encoding_rs::GB18030.decode_without_bom_handling_and_without_replacement(b));
    let s = s.unwrap_or_else(|| encoding_rs::WINDOWS_1252.decode(b).0);
    s.trim().to_owned()
}

/// RealAudio 的头（`.ra\xFD`）：在 `MDPR` 里、在老的 `.ra` 开头、在 Matroska 的 CodecPrivate 里。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    pub code: [u8; 4],
    pub rate: u32,
    pub channels: u16,
    /// 解码器一次吃多少字节。
    pub block: usize,
    /// 解码器的设置在头里的哪一段。
    pub extra: Range<usize>,
    /// 打散的方法和它的三个数：几行、一行多长、一小块多长。
    shuffle: [u8; 4],
    rows: usize,
    row: usize,
    unit: usize,
    /// 文字从哪里开始（只有 `.ra` 文件用）。
    end: usize,
}

impl Header {
    pub fn read(b: &[u8]) -> Option<Header> {
        if !b.starts_with(b".ra\xFD") {
            return None;
        }
        let version = be16(b, 4)?;
        if version == 3 {
            return Some(Header {
                code: *b"lpcJ",
                rate: 8000,
                channels: 1,
                block: 20,
                shuffle: *b"Int0",
                end: 16,
                ..Header::default()
            });
        }
        let flavor = usize::from(be16(b, 22)?);
        let coded = be32(b, 24)? as usize;
        let (rows, row) = (usize::from(be16(b, 40)?), usize::from(be16(b, 42)?));
        let unit = usize::from(be16(b, 44)?);
        let five = version == 5;
        let at = if five { 54 } else { 48 };
        let mut h = Header {
            rate: be16(b, at)?.into(),
            channels: be16(b, at + 6)?,
            rows,
            row,
            unit,
            ..Header::default()
        };
        let mut at = at + 8;
        for tag in [&mut h.shuffle, &mut h.code] {
            let n = if five {
                4
            } else {
                at += 1;
                usize::from(*b.get(at - 1)?)
            };
            let s = b.get(at..at + n)?;
            let n4 = n.min(4);
            tag[..n4].copy_from_slice(&s[..n4]);
            at += n;
        }
        // 三个用处不明的字节，第 5 版四个。
        at += 3;
        h.end = at;
        at += usize::from(five);
        if let Some(n) = be32(b, at).map(|n| n as usize)
            && at + 4 + n <= b.len()
        {
            h.extra = at + 4..at + 4 + n;
        }
        h.block = match &h.code {
            b"cook" | b"atrc" => unit,
            b"sipr" => *[29, 19, 37, 20].get(flavor)?,
            b"28_8" => coded,
            b"lpcJ" => 20,
            _ => 0,
        };
        if &h.code == b"28_8" {
            h.unit = coded;
        }
        Some(h)
    }

    /// 打散的方法；没打散（或者数字对不上）是 `None`。
    fn shuffled(&self) -> Option<Shuffle> {
        let (rows, row, unit) = (self.rows, self.row, self.unit);
        let how = match &self.shuffle {
            b"Int4" if unit * rows == 2 * row => How::Int4,
            b"genr" if unit > 0 && row.is_multiple_of(unit) => How::Genr,
            b"sipr" => How::Sipr,
            _ => return None,
        };
        (rows > 0 && row > 0 && rows * row <= 1 << 24).then_some(Shuffle {
            how,
            rows,
            row,
            unit,
        })
    }

    /// 一块解出来每个声道多少个采样（老的 `.ra` 没有时间，靠它算）。
    fn length(&self, head: &[u8]) -> Option<usize> {
        Some(match &self.code {
            b"lpcJ" | b"28_8" => 160,
            b"sipr" => match self.block {
                29 => 288,
                19 => 144,
                37 => 480,
                _ => 160,
            },
            b"atrc" => 1024,
            b"cook" => {
                let n = be16(head.get(self.extra.clone())?, 4)?;
                usize::from(n / self.channels.max(1))
            }
            _ => return None,
        })
    }

    /// 有的文件漏写了 AAC 的设置：按采样率和声道补一份最普通的。
    fn plain_aac(&self) -> Vec<u8> {
        const RATES: [u32; 12] = [
            96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
            8000,
        ];
        let k = RATES.iter().position(|r| *r <= self.rate).unwrap_or(11) as u16;
        let bits = 2 << 11 | k << 7 | (self.channels & 15) << 3;
        bits.to_be_bytes().to_vec()
    }

    fn codec(&self, head: &[u8]) -> AudioCodec {
        match &self.code {
            b"dnet" => AudioCodec::Ac3,
            // 第一个字节是种类，后面才是 AAC 自己的设置。
            b"raac" | b"racp" => {
                let e = head.get(self.extra.clone()).unwrap_or_default();
                let e = e.get(1..).unwrap_or_default().to_vec();
                AudioCodec::Aac(if e.len() < 2 { self.plain_aac() } else { e })
            }
            c => AudioCodec::Other(*c, 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Int4,
    Genr,
    Sipr,
}

/// 声音怎么打散的：`rows` 个小包、每个 `row` 字节凑成一大块。
#[derive(Clone, Copy, Debug)]
struct Shuffle {
    how: How,
    rows: usize,
    row: usize,
    unit: usize,
}

impl Shuffle {
    fn size(&self) -> usize {
        self.rows * self.row
    }

    /// 把第 `y` 行放回原处；短了的行后面留零。
    fn put(&self, y: usize, from: &[u8], to: &mut [u8]) {
        let (h, w, u) = (self.rows, self.row, self.unit);
        let mut copy = |src: usize, dst: usize, n: usize| {
            let n = n.min(from.len().saturating_sub(src));
            if let (Some(a), Some(b)) = (from.get(src..src + n), to.get_mut(dst..dst + n)) {
                b.copy_from_slice(a);
            }
        };
        match self.how {
            How::Int4 => (0..h / 2).for_each(|x| copy(x * u, x * 2 * w + y * u, u)),
            How::Genr => {
                let first = h.div_ceil(2) * (y & 1) + (y >> 1);
                (0..w / u).for_each(|x| copy(x * u, u * (h * x + first), u));
            }
            How::Sipr => copy(0, y * w, w),
        }
    }

    fn finish(&self, b: &mut [u8]) {
        if self.how == How::Sipr {
            unswap(b);
        }
    }
}

/// Sipro 还把一大块分成 96 份，其中 38 对互相调换了位置（以半个字节为单位）。
const SWAPS: [(u8, u8); 38] = [
    (0, 63),
    (1, 22),
    (2, 44),
    (3, 90),
    (5, 81),
    (7, 31),
    (8, 86),
    (9, 58),
    (10, 36),
    (12, 68),
    (13, 39),
    (14, 73),
    (15, 53),
    (16, 69),
    (17, 57),
    (19, 88),
    (20, 34),
    (21, 71),
    (24, 46),
    (25, 94),
    (26, 54),
    (28, 75),
    (29, 50),
    (32, 70),
    (33, 92),
    (35, 74),
    (38, 85),
    (40, 56),
    (42, 87),
    (43, 65),
    (45, 59),
    (48, 79),
    (49, 93),
    (51, 89),
    (55, 95),
    (61, 76),
    (67, 83),
    (77, 80),
];

fn unswap(b: &mut [u8]) {
    let n = b.len() * 2 / 96;
    let get = |b: &[u8], i: usize| (b[i / 2] >> (4 * (i & 1))) & 15;
    let set = |b: &mut [u8], i: usize, v: u8| {
        let s = 4 * (i & 1);
        b[i / 2] = (b[i / 2] & !(15 << s)) | (v << s);
    };
    for (x, y) in SWAPS {
        let (x, y) = (usize::from(x) * n, usize::from(y) * n);
        for k in 0..n {
            let (p, q) = (get(b, x + k), get(b, y + k));
            set(b, x + k, q);
            set(b, y + k, p);
        }
    }
}

/// 样本由哪几段拼成。
enum Join {
    /// 一帧画面的几片。
    Slices,
    /// 两个两个字节颠倒着存的（AC-3）。
    Swapped,
    Shuffled(Shuffle),
}

struct Pieces {
    join: Join,
    /// 每段在哪、多长，由 `inner` 去读（Matroska 的块可能还压缩过）。
    list: Vec<(u64, u32)>,
    inner: Layout,
    /// 每个样本第一段的位置（样本就记着它）和它在 `list` 里排第几，按位置排好。
    starts: Vec<(u64, u32)>,
}

impl Pieces {
    fn new(join: Join, inner: Layout) -> Pieces {
        Pieces {
            join,
            list: Vec::new(),
            inner,
            starts: Vec::new(),
        }
    }

    /// 加一个样本，返回它该记的位置。
    fn add(&mut self, pieces: impl IntoIterator<Item = (u64, u32)>) -> u64 {
        let at = self.list.len();
        self.list.extend(pieces);
        let key = self.list.get(at).map_or(0, |p| p.0);
        self.starts.push((key, at as u32));
        key
    }

    fn layout(self) -> Layout {
        Layout::Foreign(Gathered(Arc::new(self)))
    }

    fn of(&self, s: &Sample) -> Option<&[(u64, u32)]> {
        let k = self.starts.partition_point(|x| x.0 < s.offset);
        let (key, from) = *self.starts.get(k)?;
        let to = self
            .starts
            .get(k + 1)
            .map_or(self.list.len(), |x| x.1 as usize);
        (key == s.offset)
            .then(|| self.list.get(from as usize..to))
            .flatten()
    }
}

impl Gather for Pieces {
    fn read<'a>(&self, data: &'a [u8], s: &Sample) -> Option<Cow<'a, [u8]>> {
        let list = self.of(s)?;
        let piece = |p: &(u64, u32)| {
            let s = Sample {
                offset: p.0,
                size: p.1,
                dts: 0,
                cts: 0,
                duration: 0,
                sync: true,
            };
            self.inner.read(data, &s)
        };
        let mut out = Vec::with_capacity(s.size as usize);
        match &self.join {
            Join::Slices => {
                out.push(u8::try_from(list.len().checked_sub(1)?).ok()?);
                let mut at = 0u32;
                for p in list {
                    out.extend(1u32.to_le_bytes());
                    out.extend(at.to_le_bytes());
                    at += p.1;
                }
                for p in list {
                    out.extend_from_slice(&piece(p)?);
                }
            }
            Join::Swapped => {
                for p in list {
                    let b = piece(p)?;
                    out.extend(b.chunks_exact(2).flat_map(|c| [c[1], c[0]]));
                }
            }
            Join::Shuffled(h) => {
                out.resize(h.size(), 0);
                for (y, p) in list.iter().enumerate() {
                    if let Some(b) = piece(p) {
                        h.put(y, &b, &mut out);
                    }
                }
                h.finish(&mut out);
            }
        }
        Some(Cow::Owned(out))
    }
}

/// `DATA` 里的一个小包。
#[derive(Clone, Copy)]
struct Packet {
    at: u64,
    size: u32,
    /// 毫秒。
    time: u32,
    first: bool,
}

/// 一路声音或画面。
struct Stream<'a> {
    number: u16,
    /// 同一路的第几种码率。
    rate: u16,
    head: &'a [u8],
    packets: Vec<Packet>,
    bytes: u64,
}

pub fn movie(data: &[u8], samples: bool) -> Option<Result<Movie>> {
    if data.starts_with(b".RMF") {
        Some(media(data, samples))
    } else if data.starts_with(b".ra\xFD") {
        Some(old_sound(data, samples))
    } else {
        None
    }
}

fn media(data: &[u8], samples: bool) -> Result<Movie> {
    let mut m = Movie {
        brand: *b".RMF",
        timescale: 1000,
        ..Movie::default()
    };
    let mut streams = Vec::new();
    let mut at = 0;
    let mut found = false;
    while let (Some(tag), Some(size)) = (data.get(at..at + 4), be32(data, at + 4)) {
        let body = at + 10;
        match tag {
            b"PROP" => {
                let d = be32(data, body + 20).unwrap_or(0);
                m.duration_us = (d > 0).then_some(u64::from(d) * 1000);
            }
            b"CONT" => m.tags = names(data.get(body..).unwrap_or_default(), true),
            b"MDPR" => stream(data.get(body..).unwrap_or_default(), &mut streams),
            b"DATA" => {
                let wide = be16(data, at + 8) == Some(2);
                packets(data, at + if wide { 30 } else { 18 }, &mut streams);
                found = true;
                break;
            }
            _ => {}
        }
        if size < 10 {
            break;
        }
        at += size as usize;
    }
    if !found {
        return Err(bad("RealMedia file cut off before its data"));
    }
    // 一路里有几种码率、或者有好几路时，用数据最多的那个。
    let most = |video: bool| {
        streams
            .iter()
            .filter(|s| is_video(s.head) == video && (video || is_sound(s.head)))
            .max_by_key(|s| s.bytes)
    };
    let (video, sound) = (most(true), most(false));
    let origin = [video, sound]
        .iter()
        .filter_map(|s| s.as_ref()?.packets.iter().map(|p| p.time).min())
        .min()
        .unwrap_or(0);
    m.video = video.map(|s| video_track(data, s, origin));
    m.audio = sound.and_then(|s| {
        let mut t = sound_track(data, s, origin)?;
        t.extra.tracks = streams
            .iter()
            .filter(|s| is_sound(s.head) && s.rate == 0)
            .count();
        Some(t)
    });
    m.has_audio = sound.is_some();
    if m.video.is_none() && m.audio.is_none() {
        return Err(Error::Unsupported("no video or sound this can read".into()));
    }
    let end = |d: u64, scale: u32| d * 1_000_000 / u64::from(scale.max(1));
    m.duration_us = m
        .duration_us
        .or_else(|| m.audio.as_ref().map(|t| end(t.duration, t.timescale)));
    if !samples {
        if let Some(v) = m.video.as_mut() {
            v.samples.clear();
        }
        if let Some(a) = m.audio.as_mut() {
            a.samples.clear();
        }
    }
    Ok(m)
}

fn is_video(head: &[u8]) -> bool {
    head.get(4..8) == Some(b"VIDO")
}

fn is_sound(head: &[u8]) -> bool {
    head.starts_with(b".ra\xFD") || head.starts_with(b"LSD:")
}

/// 标题、作者、版权、说明，长度是两个字节或者一个字节。
fn names(b: &[u8], wide: bool) -> Vec<(String, String)> {
    let mut at = 0;
    let mut out = Vec::new();
    for name in ["TITLE", "ARTIST", "COPYRIGHT", "COMMENT"] {
        let n = if wide {
            be16(b, at).map(usize::from)
        } else {
            b.get(at).map(|n| usize::from(*n))
        };
        let Some(n) = n else { break };
        at += if wide { 2 } else { 1 };
        let Some(s) = b.get(at..at + n) else { break };
        at += n;
        let s = text(s);
        if !s.is_empty() {
            out.push((name.to_owned(), s));
        }
    }
    out
}

/// 一个 `MDPR`：里面可能有同一路的几种码率。
fn stream<'a>(b: &'a [u8], out: &mut Vec<Stream<'a>>) {
    let read = || {
        let number = be16(b, 0)?;
        let mut at = 30;
        for _ in 0..2 {
            at += 1 + usize::from(*b.get(at)?);
        }
        let n = be32(b, at)? as usize;
        Some((number, b.get(at + 4..at + 4 + n)?))
    };
    let Some((number, head)) = read() else { return };
    let mut add = |rate: u16, head: &'a [u8]| {
        out.push(Stream {
            number,
            rate,
            head,
            packets: Vec::new(),
            bytes: 0,
        });
    };
    if !head.starts_with(b"MLTI") {
        return add(0, head);
    }
    let mut at = 6 + 2 * be16(head, 4).map_or(0, usize::from);
    let count = be16(head, at).unwrap_or(0);
    at += 2;
    for k in 0..count {
        let Some(n) = be32(head, at) else { break };
        let Some(h) = head.get(at + 4..at + 4 + n as usize) else {
            break;
        };
        add(k, h);
        at += 4 + n as usize;
    }
}

/// 一个小包的头：数据从哪开始、到哪结束、哪一路、第几种码率、时间、是不是开头。
fn packet(data: &[u8], at: usize) -> Option<(Range<usize>, u16, u16, u32, bool)> {
    let version = be16(data, at)?;
    let size = usize::from(be16(data, at + 2)?);
    let number = be16(data, at + 4)?;
    let time = be32(data, at + 6)?;
    let (rule, flags, head) = match version {
        0 => {
            let g = *data.get(at + 10)?;
            (u16::from(g >> 1), *data.get(at + 11)?, 12)
        }
        1 => (be16(data, at + 10)? >> 1, *data.get(at + 12)?, 13),
        _ => return None,
    };
    (size >= head).then(|| {
        (
            at + head..(at + size).min(data.len()),
            number,
            rule.saturating_sub(u16::from(version == 0)),
            time,
            flags & 2 != 0,
        )
    })
}

fn packets(data: &[u8], mut at: usize, streams: &mut [Stream]) {
    let mut count = 0;
    while at + 12 <= data.len() && count < MOST {
        let tag = &data[at..at + 4];
        if tag == b"DATA" {
            at += if be16(data, at + 8) == Some(2) {
                30
            } else {
                18
            };
            continue;
        }
        if tag == b"INDX" {
            // 有的文件把表的长度漏算了，按条数算。
            let n = be32(data, at + 10).unwrap_or(0) as usize;
            let wide = be16(data, at + 8) == Some(2);
            let size = if wide { 24 + n * 18 } else { 20 + n * 14 };
            at += size.max(be32(data, at + 4).unwrap_or(0) as usize);
            continue;
        }
        let ok = packet(data, at).filter(|p| streams.iter().any(|s| s.number == p.1));
        let Some((body, number, rate, time, first)) = ok else {
            let Some(next) = resume(data, at + 1, streams) else {
                break;
            };
            at = next;
            continue;
        };
        at = body.end;
        count += 1;
        // 没见过的码率编号按第一种算。
        let same = |s: &Stream, r: u16| s.number == number && s.rate == r;
        let k = streams
            .iter()
            .position(|s| same(s, rate))
            .or_else(|| streams.iter().position(|s| same(s, 0)));
        if let Some(s) = k.and_then(|k| streams.get_mut(k)) {
            s.bytes += body.len() as u64;
            s.packets.push(Packet {
                at: body.start as u64,
                size: body.len() as u32,
                time,
                first,
            });
        }
    }
}

/// 坏了一段：往后找，要连着三个包都像样才算接上。
fn resume(data: &[u8], from: usize, streams: &[Stream]) -> Option<usize> {
    let good = |at: usize| {
        packet(data, at)
            .filter(|p| streams.iter().any(|s| s.number == p.1))
            .map(|p| p.0.end)
    };
    let end = data.len().min(from + (1 << 24));
    (from..end).find(|&at| {
        let next = good(at).and_then(|n| good(n).or(Some(n).filter(|n| *n >= data.len())));
        next.is_some_and(|n| n >= data.len() || good(n).is_some())
    })
}

/// 一帧画面的种类和它自己记的时间（毫秒，只有低几位）。
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Key,
    Forward,
    Between,
}

fn kind(code: [u8; 4], b: &[u8]) -> (Kind, Option<(u32, u32)>) {
    let h = be32(b, 0).unwrap_or(0);
    let of = |n: u32| match n {
        0 | 1 => Kind::Key,
        2 => Kind::Forward,
        _ => Kind::Between,
    };
    match &code {
        b"RV20" | b"RVTR" => (of(h >> 30), None),
        b"RV30" => (of((h >> 27) & 3), Some(((h >> 7) & 0x1FFF, 0x1FFF))),
        b"RV40" => (of((h >> 29) & 3), Some(((h >> 6) & 0x1FFF, 0x1FFF))),
        b"RV60" => {
            let k = match (h >> 22) & 3 {
                0 => Kind::Key,
                1 => Kind::Forward,
                _ => Kind::Between,
            };
            let t = be32(b, 2).unwrap_or(0) & 0xFF_FFFF;
            (k, Some((t, 0xFF_FFFF)))
        }
        // RV10：第二位是 0 就是完整的一帧。
        _ if h & 1 << 30 == 0 => (Kind::Key, None),
        _ => (Kind::Forward, None),
    }
}

/// 小包里的帧头用的变长数字。
fn number(b: &[u8], at: &mut usize) -> Option<u32> {
    let n = u32::from(be16(b, *at)? & 0x7FFF);
    *at += 2;
    if n >= 0x4000 {
        return Some(n - 0x4000);
    }
    let low = be16(b, *at)?;
    *at += 2;
    Some((n << 16) | u32::from(low))
}

/// 拼到一半的一帧。
struct Partial {
    picture: u8,
    time: u32,
    total: u32,
    have: u32,
    /// 最多几片：帧头里说的。
    most: usize,
    pieces: Vec<(u64, u32)>,
}

/// 从小包里理出一帧一帧：每帧的时间和它的几片在哪。
fn frames(data: &[u8], s: &Stream, mut done: impl FnMut(u32, &[(u64, u32)])) {
    let mut half: Option<Partial> = None;
    for p in &s.packets {
        let start = p.at as usize;
        let Some(b) = data.get(start..start + p.size as usize) else {
            break;
        };
        let mut at = 0;
        // 一个包里可以有好几帧，也可以前半是上一帧的尾巴、后半是新的一帧。
        while let Some(&h) = b.get(at) {
            let mut read = || {
                let form = h >> 6;
                at += 1;
                let mut sequence = 0;
                if form != 3 {
                    sequence = *b.get(at)? & 0x7F;
                    at += 1;
                }
                let (mut total, mut pos, mut picture) = (0, 0, 0);
                if form != 1 {
                    total = number(b, &mut at)?;
                    pos = number(b, &mut at)?;
                    picture = *b.get(at)?;
                    at += 1;
                }
                let left = u32::try_from(b.len().checked_sub(at)?).ok()?;
                let here = p.at + at as u64;
                let n = match form {
                    1 => left,
                    3 if total <= left => total,
                    3 => return None,
                    2 => left.min(pos),
                    _ => left,
                };
                at += n as usize;
                Some((form, sequence, total, pos, picture, here, n))
            };
            let Some((form, sequence, total, pos, picture, here, n)) = read() else {
                break;
            };
            if form & 1 != 0 {
                done(if form == 3 { pos } else { p.time }, &[(here, n)]);
                continue;
            }
            if sequence == 1 || half.as_ref().is_none_or(|f| f.picture != picture) {
                half = Some(Partial {
                    picture,
                    time: p.time,
                    total,
                    have: 0,
                    most: (usize::from(h & 0x3F) << 1) + 1,
                    pieces: Vec::new(),
                });
            }
            let Some(f) = half.as_mut() else { continue };
            if f.pieces.len() >= f.most.min(255) || f.have + n > f.total {
                half = None;
                continue;
            }
            f.pieces.push((here, n));
            f.have += n;
            if form == 2 || f.have == f.total {
                done(f.time, &f.pieces);
                half = None;
            }
        }
    }
}

fn video_track(data: &[u8], s: &Stream, origin: u32) -> VideoTrack {
    let h = s.head;
    let code: [u8; 4] = h
        .get(8..12)
        .and_then(|c| c.try_into().ok())
        .unwrap_or(*b"????");
    let (width, height) = (
        be16(h, 12).unwrap_or(0).into(),
        be16(h, 14).unwrap_or(0).into(),
    );
    let mut pieces = Pieces::new(Join::Slices, Layout::Contiguous);
    let mut list: Vec<Sample> = Vec::new();
    // 上一个不是 B 帧的：小包上的时间、帧里自己记的时间、两种时间的比例。
    let mut anchor: Option<(i64, u32, i64)> = None;
    let mut used = HashSet::new();
    frames(data, s, |time, p| {
        let first = data.get(p[0].0 as usize..).unwrap_or_default();
        let (kind, own) = kind(code, first);
        let mut time = i64::from(time) - i64::from(origin);
        // 小包上写的是发送的时间，B 帧要按帧里自己记的往回推。
        match (kind, own, anchor) {
            (Kind::Between, Some((t, mask)), Some((at, was, scale))) => {
                time = at - i64::from(was.wrapping_sub(t) & mask) * scale;
            }
            (Kind::Between, ..) => {}
            (_, Some((t, mask)), before) => {
                let scale = before.map_or(1, |(at, was, scale)| {
                    let own = i64::from(t.wrapping_sub(was) & mask);
                    if mask > 0x1FFF && own > 0 && time > at {
                        ((time - at) / own).max(1)
                    } else {
                        scale
                    }
                });
                anchor = Some((time, t, scale));
            }
            _ => {}
        }
        // 播放时靠时间认帧，不能有两帧一样。
        while !used.insert(time) {
            time += 1;
        }
        let size: u32 = p.iter().map(|x| x.1).sum();
        list.push(Sample {
            offset: pieces.add(p.iter().copied()),
            size: size + 1 + 8 * p.len() as u32,
            dts: 0,
            cts: time,
            duration: 0,
            sync: kind == Kind::Key,
        });
    });
    let duration = slots(&mut list, be32(h, 22).filter(|f| *f > 0));
    VideoTrack {
        codec: Some(Codec::Other(code)),
        config: h.to_vec(),
        width,
        height,
        display: (width, height),
        timescale: 1000,
        duration,
        sample_count: list.len() as u32,
        samples: list,
        layout: pieces.layout(),
        ..VideoTrack::default()
    }
}

/// 按显示顺序补上每帧的解码时间和长度，返回总长。`rate` 是头里写的帧率（16.16）。
fn slots(list: &mut [Sample], rate: Option<u32>) -> u64 {
    let mut order: Vec<(i64, usize)> = list.iter().enumerate().map(|(i, s)| (s.cts, i)).collect();
    order.sort_unstable();
    let usual = rate.map_or(40, |r| (1000 * 65536 / u64::from(r)).clamp(1, 1000)) as u32;
    let late = order
        .iter()
        .zip(list.iter())
        .map(|(o, s)| o.0 - s.cts)
        .max()
        .unwrap_or(0);
    for (k, o) in order.iter().enumerate() {
        list[k].dts = (o.0 - late).max(0) as u64;
        let next = order.get(k + 1).map(|n| (n.0 - o.0) as u32);
        list[o.1].duration = next.unwrap_or(usual);
    }
    order.last().map_or(0, |o| o.0.max(0) as u64) + u64::from(usual)
}

/// 每个样本的长度就是到下一个的距离；最后一个和前一个一样长。返回总长。
fn lengths(list: &mut [Sample]) -> u64 {
    // 时间只能往前走，播放时按它二分查找。
    let mut now = 0;
    for s in list.iter_mut() {
        now = s.dts.max(now);
        s.dts = now;
        s.cts = now as i64;
    }
    let mut last = 0;
    for k in 0..list.len() {
        if let Some(n) = list.get(k + 1) {
            last = n.dts.saturating_sub(list[k].dts) as u32;
        }
        list[k].duration = last;
    }
    list.last().map_or(0, |s| s.dts + u64::from(s.duration))
}

fn sample(offset: u64, size: usize, time: u64) -> Sample {
    Sample {
        offset,
        size: size as u32,
        dts: time,
        cts: time as i64,
        duration: 0,
        sync: true,
    }
}

fn track(codec: AudioCodec, h: Option<&Header>, head: &[u8]) -> AudioTrack {
    // 无损的那种没有 `.ra` 头，声道和采样率在自己的头里。
    let (channels, rate) = h.map_or_else(
        || (be16(head, 8).unwrap_or(2), be32(head, 12).unwrap_or(44_100)),
        |h| (h.channels, h.rate),
    );
    AudioTrack {
        codec,
        channels,
        sample_rate: rate,
        timescale: FINE,
        duration: 0,
        sample_count: 0,
        samples: Vec::new(),
        edit: Edit::default(),
        layout: Layout::Contiguous,
        extra: SoundExtra {
            head: head.to_vec(),
            ..SoundExtra::default()
        },
    }
}

fn sound_track(data: &[u8], s: &Stream, origin: u32) -> Option<AudioTrack> {
    let h = Header::read(s.head);
    let codec = h
        .as_ref()
        .map_or(AudioCodec::Other(*b"LSD:", 0), |h| h.codec(s.head));
    let mut t = track(codec, h.as_ref(), s.head);
    let time = |p: &Packet| u64::from(p.time.saturating_sub(origin)) * 1000;
    let mut list = Vec::new();
    if let Some(sh) = h.as_ref().and_then(Header::shuffled) {
        let mut pieces = Pieces::new(Join::Shuffled(sh), Layout::Contiguous);
        let mut block: Vec<Packet> = Vec::new();
        for p in &s.packets {
            // 丢了几个包的半块接不起来，从下一块重新开始。
            if p.first {
                block.clear();
            }
            block.push(*p);
            if block.len() == sh.rows {
                let at = pieces.add(block.iter().map(|p| (p.at, p.size)));
                list.push(sample(at, sh.size(), time(&block[0])));
                block.clear();
            }
        }
        t.layout = pieces.layout();
    } else if h.as_ref().is_some_and(|h| h.shuffle.starts_with(b"vbr")) {
        for (k, p) in s.packets.iter().enumerate() {
            let from = time(p);
            let next = s.packets.get(k + 1).map_or(from, time);
            aac_units(data, p, |i, n, at, size| {
                let t = from + next.saturating_sub(from) * i / n;
                list.push(sample(at, size, t));
            });
        }
    } else if t.codec == AudioCodec::Ac3 {
        let parts: Vec<_> = s.packets.iter().map(|p| (p.at, p.size, time(p))).collect();
        t.layout = ac3(data, &parts, &mut list);
    } else {
        list.extend(
            s.packets
                .iter()
                .map(|p| sample(p.at, p.size as usize, time(p))),
        );
    }
    t.duration = lengths(&mut list);
    // 有的程序写出来每一包都是零秒：按每块有多少采样重新算。
    if t.duration == 0
        && let Some((block, n)) = h
            .as_ref()
            .and_then(|h| Some((h.block, h.length(s.head)? as u64)))
            .filter(|(block, _)| *block > 0)
    {
        let mut blocks = 0;
        for x in &mut list {
            x.dts = blocks * n * u64::from(FINE) / u64::from(t.sample_rate.max(1));
            blocks += u64::from(x.size) / block as u64;
        }
        t.duration = lengths(&mut list);
    }
    t.sample_count = list.len() as u32;
    t.samples = list;
    Some(t)
}

/// 一个包里的几段 AAC：第几段、共几段、在哪、多长。
fn aac_units(data: &[u8], p: &Packet, mut each: impl FnMut(u64, u64, u64, usize)) {
    let start = p.at as usize;
    let end = start + p.size as usize;
    let Some(n) = be16(data, start).map(|n| usize::from(n >> 4 & 15)) else {
        return;
    };
    let mut at = start + 2 + 2 * n;
    for i in 0..n {
        let size = be16(data, start + 2 + 2 * i).map_or(0, usize::from);
        if at + size > end {
            break;
        }
        if size > 0 {
            each(i as u64, n as u64, at as u64, size);
        }
        at += size;
    }
}

/// 把两个字节一颠倒的 AC-3 按帧切开，帧可以跨包。
fn ac3(data: &[u8], parts: &[(u64, u32, u64)], list: &mut Vec<Sample>) -> Layout {
    let mut pieces = Pieces::new(Join::Swapped, Layout::Contiguous);
    // 每一段在整条流里从哪开始；奇数长的最后一个字节用不上。
    let mut starts = Vec::with_capacity(parts.len());
    let mut total = 0u64;
    for p in parts {
        starts.push(total);
        total += u64::from(p.1 & !1);
    }
    let find = |at: u64| starts.partition_point(|s| *s <= at).saturating_sub(1);
    let byte = |at: u64| {
        let k = find(at);
        let p = parts.get(k)?;
        data.get((p.0 + ((at - starts[k]) ^ 1)) as usize).copied()
    };
    let mut at = 0;
    let mut clock: Option<u64> = None;
    while at + 6 <= total {
        let b = [0, 1, 4, 5].map(|i| byte(at + i).unwrap_or(0));
        let size = (b[..2] == [0x0B, 0x77])
            .then(|| ac3_size(b[2], b[3]))
            .flatten();
        let Some((size, rate)) = size else {
            at += 2;
            continue;
        };
        if at + size > total {
            break;
        }
        let k = find(at);
        let mut said = parts[k].2;
        // 包上的时间只到毫秒，差得不多就按帧长往下数。
        if let Some(c) = clock
            && (starts[k] != at || c.abs_diff(said) < 100_000)
        {
            said = c;
        }
        clock = Some(said + 1536 * 1_000_000 / rate);
        let mut from = at;
        let mut span = Vec::new();
        for (p, s) in parts.iter().zip(&starts).skip(k) {
            let n = (s + u64::from(p.1 & !1)).min(at + size) - from;
            span.push((p.0 + (from - s), n as u32));
            from += n;
            if from >= at + size {
                break;
            }
        }
        list.push(sample(pieces.add(span), size as usize, said));
        at += size;
    }
    pieces.layout()
}

/// AC-3 一帧多少字节、采样率多少（A/52 表 5.18）。
fn ac3_size(b4: u8, b5: u8) -> Option<(u64, u64)> {
    const KBPS: [u64; 19] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
    ];
    let code = b4 & 0x3F;
    let k = *KBPS.get(usize::from(code >> 1))?;
    let half = u32::from((b5 >> 3).saturating_sub(8));
    if b5 >> 3 > 10 {
        return None;
    }
    let (words, rate) = match b4 >> 6 {
        0 => (k * 2, 48_000),
        1 => (k * 320 / 147 + u64::from(code & 1), 44_100),
        2 => (k * 3, 32_000),
        _ => return None,
    };
    Some((words * 2, rate >> half))
}

/// 老的 `.ra`：一个头，后面全是声音，没有时间。
fn old_sound(data: &[u8], samples: bool) -> Result<Movie> {
    let short = || bad("RealAudio header cut off");
    let h = Header::read(data).ok_or_else(short)?;
    let three = be16(data, 4) == Some(3);
    // 头有多长写在头里；第 4、5 版从第 16 个字节算起。
    let start = if three {
        8 + usize::from(be16(data, 6).ok_or_else(short)?)
    } else {
        16 + be32(data, 18).ok_or_else(short)? as usize
    };
    if start >= data.len() {
        return Err(bad("RealAudio file without sound"));
    }
    let head = &data[..start];
    let tags = names(head.get(h.end..).unwrap_or_default(), false);
    let mut t = track(h.codec(head), Some(&h), head);
    let left = data.len() - start;
    let mut list = Vec::new();
    // 按采样率算出一段多长。
    let time = |blocks: usize| {
        let n = h.length(head).unwrap_or(0) as u64;
        blocks as u64 * n * u64::from(FINE) / u64::from(h.rate.max(1))
    };
    if t.codec == AudioCodec::Ac3 {
        let whole = (start as u64, left.min(u32::MAX as usize) as u32, 0);
        t.layout = ac3(data, &[whole], &mut list);
    } else if h.block == 0 {
        return Err(Error::Unsupported(format!("{} sound", t.codec.name())));
    } else if let Some(sh) = h.shuffled() {
        let mut pieces = Pieces::new(Join::Shuffled(sh), Layout::Contiguous);
        // 最后剩的半块缺的部分当没有声音。
        for k in 0..left.div_ceil(sh.size()) {
            let at = start + k * sh.size();
            let rows = (0..sh.rows).map(|y| at + y * sh.row).map(|at| {
                let n = data.len().saturating_sub(at).min(sh.row);
                (at as u64, n as u32)
            });
            let key = pieces.add(rows);
            list.push(sample(key, sh.size(), time(k * sh.size() / h.block)));
        }
        t.layout = pieces.layout();
    } else {
        let each = (1000 / h.block).max(1);
        for k in 0..(left / h.block).div_ceil(each) {
            let at = start + k * each * h.block;
            let n = (data.len() - at).min(each * h.block);
            list.push(sample(at as u64, n, time(k * each)));
        }
    }
    let end = lengths(&mut list);
    // 最后一段可能短一些。
    t.duration = match list.last() {
        Some(s) if h.block > 0 && t.codec != AudioCodec::Ac3 && h.shuffled().is_none() => {
            s.dts + time(s.size as usize / h.block)
        }
        _ => end,
    };
    t.sample_count = list.len() as u32;
    let duration = t.duration;
    if samples {
        t.samples = list;
    }
    Ok(Movie {
        brand: *b".ra ",
        timescale: FINE,
        duration_us: Some(duration),
        has_audio: true,
        audio: Some(t),
        tags,
        ..Movie::default()
    })
}

/// Matroska 里的 RealAudio：把打散的块按大块重新分成样本。
pub fn complete(_: &[u8], m: &mut Movie) {
    let Some(t) = m.audio.as_mut() else { return };
    if matches!(t.layout, Layout::Foreign(_)) || t.samples.is_empty() {
        return;
    }
    let AudioCodec::Other(..) = t.codec else {
        return;
    };
    let Some(sh) = Header::read(&t.extra.head).and_then(|h| h.shuffled()) else {
        return;
    };
    let mut pieces = Pieces::new(Join::Shuffled(sh), t.layout.clone());
    let mut list = Vec::new();
    for c in t.samples.chunks_exact(sh.rows) {
        let at = pieces.add(c.iter().map(|s| (s.offset, s.size)));
        list.push(sample(at, sh.size(), c[0].dts));
    }
    lengths(&mut list);
    t.sample_count = list.len() as u32;
    t.samples = list;
    t.layout = pieces.layout();
}
