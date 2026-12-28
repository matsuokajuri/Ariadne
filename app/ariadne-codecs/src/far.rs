//! 主程序这一侧：拆包和解码都交给单独的解码进程（[`crate::helper`]），这里只传话。
//!
//! RealVideo、RealAudio 和 DNxHD 直接点名用 ffmpeg 的解码器；别的编码由 [`crate::any`] 兜底时用。
//! 那边回来的话不能全信：大小、个数都核对过再用。

use std::borrow::Cow;

use specular_core::Source;
use specular_decode::DecodeError;
use specular_hwdec::video::VideoFrame;
use specular_video::foreign::{Opened, Pictures, Sounds};
use specular_video::mp4::{AudioTrack, Codec, VideoTrack};

use crate::ffmpeg::{self, N, Picture, Stream};
use crate::helper::{self, Line, Lost};
use crate::real::Header;
use crate::wire::{In, Op, Out};
use crate::works::Table;

/// 只看这么多就知道是什么文件（和 `ariadne_ff_probe` 里的一样）。
const HEAD: usize = 1 << 20;
/// 一个解码器最多连着停几次；再停就是放不了。
const STOPS: u32 = 4;
/// 好好地解了这么多包，前面停的几次就不算了。
const CALM: u32 = 250;

/// 那边停了怎么说；`ariadne_read::explain` 认得这几个字，会换成给用户看的话。
fn stopped(Lost(e): Lost) -> String {
    format!("the FFmpeg process failed: {e}")
}

/// 有几分像 ffmpeg 认识的文件（满分 100，只有扩展名对是 50）；`Err`：解码进程起不来，或者停了。
pub fn probe(data: &[u8], name: &str) -> Result<i32, String> {
    let ask = Out::ask(Op::Probe).text(name);
    let head = &data[..data.len().min(HEAD)];
    let said = Line::open()?.ask(&ask, &[head], None).map_err(stopped)?;
    let points = said.ok().and_then(|b| In(&b).num());
    Ok(points.and_then(|n| i32::try_from(n).ok()).unwrap_or(0))
}

/// 开头的一包：是哪一路、附加数据、内容。
pub type Head = (usize, Vec<u8>, Vec<u8>);

/// 一个在那边打开了的文件。
pub struct File {
    line: Line,
    pub streams: Vec<Stream>,
    /// 格式的名字；多长、从哪里开始，微秒。
    pub format: String,
    pub length: i64,
    pub start: i64,
    pub tags: Vec<(String, String)>,
    /// 各路自己的标签，名字前面是第几路：“1:language”。
    pub stream_tags: Vec<(String, String)>,
}

impl File {
    /// `deep`：先读一段、解几帧，补上文件头没写的参数。不认识的是 `Ok(None)`；`Err`：解码进程
    /// 起不来，或者停了。
    pub fn open(source: &Source, name: &str, deep: bool) -> Result<Option<File>, String> {
        let Ok(film) = helper::film(source) else {
            return Ok(None);
        };
        let mut line = Line::open()?;
        let ask = Out::ask(Op::Movie).text(name).num(deep.into());
        let said = line.ask(&ask, &[], Some(film)).map_err(stopped)?;
        Ok(said.ok().and_then(|b| File::opened(line, &b)))
    }

    fn opened(line: Line, b: &[u8]) -> Option<File> {
        let mut i = In(b);
        let (format, length, start) = (i.text()?, i.num()?, i.num()?);
        let tags = (0..i.size()?.min(1000)).map(|_| Some((i.text()?, i.text()?)));
        let tags = tags.collect::<Option<Vec<_>>>()?;
        let own = |t: &(String, String)| !t.0.starts_with(|c: char| c.is_ascii_digit());
        let (tags, stream_tags) = tags.into_iter().partition(own);
        let streams = (0..i.size()?).map_while(|_| Stream::unpack(i.bytes()?));
        Some(File {
            streams: streams.collect(),
            line,
            format,
            length,
            start,
            tags,
            stream_tags,
        })
    }

    /// 头几包。
    pub fn heads(&mut self, want: &[usize]) -> Option<Vec<Head>> {
        let ask = Out::ask(Op::Heads).sizes(want);
        let b = self.line.ask(&ask, &[], None).ok()?.ok()?;
        let mut i = In(&b);
        let mut at = 0;
        (0..i.size()?)
            .map(|_| {
                let (k, side, n) = (i.size()?, i.bytes()?.to_vec(), i.size()?);
                let data = self.line.body(at, n)?;
                at += n;
                Some((k, side, data))
            })
            .collect()
    }

    /// 把想要的几路从头到尾拆一遍；太大了是 `Ok(None)`，读到一半停了是 `Err`。
    pub fn read(&mut self, want: &[usize]) -> Result<Option<Vec<Table>>, String> {
        let ask = Out::ask(Op::Read).sizes(want);
        let said = self.line.ask(&ask, &[], None).map_err(stopped)?;
        Ok(said.ok().and_then(|b| self.tables(&b, want)))
    }

    fn tables(&self, b: &[u8], want: &[usize]) -> Option<Vec<Table>> {
        let mut i = In(b);
        let mut at = 0;
        let mut body = |at, n| self.line.body(at, n);
        want.iter()
            .map(|_| Table::receive(&mut i, &mut at, &mut body))
            .collect()
    }
}

/// 由解码器排次序时，送进去几包才出第一帧（往后就是送一包出一帧）。
pub fn late<'a>(s: &Stream, first: impl Iterator<Item = Cow<'a, [u8]>>) -> usize {
    let ask = Out::ask(Op::Late).bytes(&s.pack());
    let all = first.fold(Out::default(), |o, b| o.bytes(&b));
    let answer = || {
        let b = Line::open().ok()?.ask(&ask, &[&all.0], None).ok()?.ok()?;
        In(&b).size()
    };
    answer().unwrap_or(0).min(40)
}

/// 那边开着的一个解码器。它停了就照原样再开一个，只丢手上这一包。
struct Held {
    line: Line,
    /// 当初是怎么打开的。
    how: (Out, Vec<u8>),
    stops: u32,
    /// 上次停了以后，好好地解了几包。
    calm: u32,
}

impl Held {
    /// 打开，连同那边回的话。
    fn open(how: Out, data: Vec<u8>) -> Result<(Held, Vec<u8>), String> {
        let mut line = Line::open()?;
        let b = match line.ask(&how, &[&data], None) {
            Ok(r) => r?,
            Err(e) => return Err(stopped(e)),
        };
        let h = Held {
            line,
            how: (how, data),
            stops: 0,
            calm: 0,
        };
        Ok((h, b))
    }

    /// 说一句。`Ok(None)`：这一包把它弄停了，已经另开了一个。
    fn ask(&mut self, op: Op, data: &[&[u8]]) -> Result<Option<Vec<u8>>, String> {
        let r = self.line.ask(&Out::ask(op), data, None);
        match r {
            Ok(r) => {
                self.calm += 1;
                if self.calm > CALM {
                    self.stops = 0;
                }
                r.map(Some)
            }
            Err(Lost(e)) => {
                (self.stops, self.calm) = (self.stops + 1, 0);
                if self.stops > STOPS {
                    return Err(format!("the FFmpeg process keeps failing: {e}"));
                }
                let (how, data) = std::mem::take(&mut self.how);
                let (new, _) = Held::open(how, data)?;
                (self.line, self.how) = (new.line, new.how);
                Ok(None)
            }
        }
    }
}

/// 视频用哪个解码器。
fn picture_decoder(c: [u8; 4]) -> Option<&'static str> {
    Some(match &c {
        b"AVdn" | b"AVdh" => "dnxhd",
        b"RV10" | b"RV13" => "rv10",
        b"RV20" | b"RVTR" => "rv20",
        b"RV30" => "rv30",
        b"RV40" => "rv40",
        b"RV60" => "rv60",
        _ => return None,
    })
}

pub fn shows(c: [u8; 4]) -> bool {
    picture_decoder(c).is_some()
}

struct Video {
    held: Held,
    /// 文件说颜色用满整个范围（DNxHD 的流里自己不写）。
    full: bool,
    /// 几帧一起解的解码器，除了要画面的那一包还可以先送几包；已经送了、还没取的有几包。
    ahead: usize,
    started: usize,
}

pub fn pictures(t: &VideoTrack) -> Result<Box<dyn Pictures>, String> {
    let Some(Codec::Other(c)) = t.codec else {
        return Err("not one of these".into());
    };
    let full = t.colour.is_some_and(|c| c.full_range);
    let own = Stream::unpack(&t.config);
    let name = picture_decoder(c).filter(|_| own.is_none());
    let mut s = own.unwrap_or_default();
    if s.name.is_empty() {
        s.set(N::Width, t.width.into());
        s.set(N::Height, t.height.into());
        s.set(N::Tag, u32::from_le_bytes(c).into());
        s.set(N::Bits, 16);
        s.set(N::Format, -1);
        s.extra = match name {
            Some("dnxhd") => Vec::new(),
            Some(_) => crate::real::video_setup(&t.config).to_vec(),
            None => t.config.clone(),
        };
        if name.is_none() {
            let id = ffmpeg::tagged(c);
            if id == 0 {
                return Err("not one of these".into());
            }
            s.set(N::Codec, id.into());
        }
    }
    let how = Out::ask(Op::Pictures)
        .text(name.unwrap_or_default())
        .bytes(&s.pack());
    let (held, b) = Held::open(how, Vec::new())?;
    let ahead = In(&b).size().unwrap_or(0).min(16);
    Ok(Box::new(Video {
        held,
        full,
        ahead,
        started: 0,
    }))
}

impl Video {
    /// 那边说的一帧，连同三个平面。
    fn frame(&self, b: &[u8]) -> Option<VideoFrame> {
        let mut i = In(b);
        let mut n = [0; 10];
        for v in &mut n {
            *v = i32::try_from(i.num()?).ok()?;
        }
        let p = Picture::of(n);
        let mut at = 0;
        let mut one = |(row, rows): (usize, usize)| {
            let b = self.held.line.body(at, row * rows)?;
            at += b.len();
            Some(b)
        };
        let [y, u, v] = p.planes()?;
        p.frame([one(y)?, one(u)?, one(v)?], self.full)
    }
}

impl Pictures for Video {
    fn decode(&mut self, data: &[u8]) -> Result<Option<VideoFrame>, DecodeError> {
        let r = self.held.ask(Op::Picture, &[data]);
        let b = r.map_err(DecodeError::Unsupported)?;
        if b.is_none() {
            // 停了，另开了一个：先送过去的都没了。
            self.started = 0;
        }
        let p = b.and_then(|b| self.frame(&b));
        if p.is_none() {
            specular_log::debug!(target: specular_log::DECODE, "video: no picture from this packet");
        }
        Ok(p)
    }

    fn decode_with<'a>(
        &mut self,
        data: &[u8],
        next: &dyn Fn(usize) -> Option<Cow<'a, [u8]>>,
    ) -> Result<Option<VideoFrame>, DecodeError> {
        // 空的一包没有画面，也送不进去；前面的到这里都取完了。
        if self.ahead == 0 || data.is_empty() {
            return self.decode(data);
        }
        // 从手上这一包起，补到够数；手上这一包往往上次就送过了。
        while self.started <= self.ahead {
            let later = if self.started == 0 {
                Some(Cow::Borrowed(data))
            } else {
                next(self.started)
            };
            let Some(b) = later.filter(|b| !b.is_empty()) else {
                break;
            };
            let r = self.held.ask(Op::Ahead, &[&b]);
            if r.map_err(DecodeError::Unsupported)?.is_none() {
                // 停了，另开了一个：送过的都没了。
                self.started = 0;
                return Ok(None);
            }
            self.started += 1;
        }
        self.started -= 1;
        self.decode(&[])
    }

    fn reset(&mut self) {
        self.started = 0;
        let _ = self.held.ask(Op::Reset, &[]);
    }
}

/// 声音用哪个解码器，每次喂多少字节（0：整个样本一起），跳转后要先解几块才稳。
fn sound_decoder(c: [u8; 4], h: Option<&Header>) -> Option<(&'static str, usize, usize)> {
    let block = h.map_or(0, |h| h.block);
    Some(match &c {
        b"cook" => ("cook", block, 3),
        b"atrc" => ("atrac3", block, 2),
        // 下面三种语音编码靠前面的声音预测后面的。
        b"sipr" => ("sipr", block, 10),
        b"28_8" => ("real_288", block, 40),
        b"lpcJ" => ("real_144", 20, 10),
        b"LSD:" => ("ralf", 0, 2),
        _ => return None,
    })
}

struct Sound {
    held: Held,
    channels: u16,
    preroll: usize,
}

/// 打开那边的声音解码器。
fn voice(how: Out, data: Vec<u8>, preroll: usize) -> Result<Opened, String> {
    let (held, b) = Held::open(how, data)?;
    let mut i = In(&b);
    let mut heard = || {
        let channels = u16::try_from(i.num()?).ok()?;
        let rate = u32::try_from(i.num()?).ok()?;
        ((1..=64).contains(&channels) && rate > 0).then_some((channels, rate))
    };
    let (channels, rate) = heard().ok_or("no channels or rate")?;
    let s = Sound {
        held,
        channels,
        preroll,
    };
    Ok((Box::new(s), channels, rate))
}

pub fn sounds(c: [u8; 4], t: &AudioTrack) -> Option<Result<Opened, String>> {
    let h = Header::read(&t.extra.head);
    let (name, block, settle) = sound_decoder(c, h.as_ref())?;
    let whole = block == 0;
    if whole && &c != b"LSD:" {
        return Some(Err("RealAudio without its header".into()));
    }
    let extra = match &h {
        Some(h) => &t.extra.head[h.extra.clone()],
        // 无损的那种，整个头都归解码器。
        None if whole => &t.extra.head[..],
        None => &[],
    };
    let mut s = Stream::default();
    s.extra = extra.to_vec();
    s.set(N::Channels, t.channels.max(1).into());
    s.set(N::Rate, t.sample_rate.into());
    s.set(N::Block, i64::try_from(block).unwrap_or(0));
    s.set(N::Bits, 16);
    // 一个样本里有几块：交错存放的一次就是几十块。
    let each = t.samples.first().map_or(1, |s| s.size as usize) / block.max(1);
    let preroll = settle.div_ceil(if whole { 1 } else { each.max(1) });
    let how = Out::ask(Op::Sounds).text(name).bytes(&s.pack()).size(block);
    Some(voice(how, Vec::new(), preroll))
}

/// 兜底的声音。`each`：一包大概多长，秒；`first`：头几包。
pub fn any_sound(s: &Stream, each: f64, first: &[Vec<u8>]) -> Result<Opened, String> {
    let preroll = if s.name.starts_with("pcm_") {
        0
    } else if s.name.ends_with("_dpcm") || s.name == "dfpwm" {
        // 每个采样都是在前一个上加减，只能从头算起。
        usize::MAX
    } else {
        ((0.25 / each.max(1e-4)).ceil() as usize).clamp(1, 500)
    };
    let all = first.iter().fold(Out::default(), |o, b| o.bytes(b));
    voice(Out::ask(Op::AnySounds).bytes(&s.pack()), all.0, preroll)
}

impl Sound {
    fn hear(&mut self, op: Op, data: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        let Some(b) = self.held.ask(op, &[data])? else {
            return Ok(());
        };
        let mut i = In(&b);
        let n = i.size().unwrap_or(0);
        let long = n
            .checked_mul(4)
            .filter(|_| n.is_multiple_of(self.channels.into()));
        let b = long.and_then(|n| self.held.line.body(0, n));
        let b = b.ok_or("its answer makes no sense")?;
        out.extend(b.as_chunks().0.iter().map(|v| f32::from_le_bytes(*v)));
        match i.text() {
            Some(e) if !e.is_empty() => Err(e),
            _ => Ok(()),
        }
    }
}

impl Sounds for Sound {
    fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        self.hear(Op::Sound, data, out)
    }

    fn flush(&mut self, out: &mut Vec<f32>) {
        let _ = self.hear(Op::Flush, &[], out);
    }

    fn reset(&mut self) {
        let _ = self.held.ask(Op::Reset, &[]);
    }

    fn preroll(&self) -> usize {
        self.preroll
    }
}
