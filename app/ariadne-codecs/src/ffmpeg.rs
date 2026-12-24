//! 借 ffmpeg 拆包和解码。和 C 那边的往来都在这里，都经过 `ffmpeg.c` 里的几个函数。
//!
//! RealVideo、RealAudio 和 DNxHD 直接点名用它的解码器；别的编码由 [`crate::any`] 兜底时用。

use std::borrow::Cow;
use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char};
use std::marker::PhantomData;
use std::ptr::{NonNull, null};
use std::sync::Once;

use specular_decode::DecodeError;
use specular_hwdec::video::{Chroma, Signal, VideoFrame};
use specular_video::foreign::{Opened, Pictures, Sounds};
use specular_video::mp4::{AudioTrack, Codec, VideoTrack};

use crate::real::Header;

/// 一路流的参数，都是数；顺序和 `ffmpeg.c` 开头的 `N_…` 一致。
#[derive(Clone, Copy)]
#[repr(usize)]
#[allow(dead_code)]
pub enum N {
    Kind,
    Codec,
    Tag,
    Format,
    Profile,
    Level,
    Field,
    Width,
    Height,
    AspectNum,
    AspectDen,
    Range,
    Primaries,
    Transfer,
    Matrix,
    Chroma,
    Channels,
    Mask,
    Rate,
    Block,
    Bits,
    RawBits,
    Frame,
    Bitrate,
    BaseNum,
    BaseDen,
    FpsNum,
    FpsDen,
    Start,
    Length,
    Rotation,
    Known,
    Id,
    /// 每帧都能单独解。
    Intra,
    /// 解码器要攒几帧才能按显示次序给；拆包时已经知道次序的是 0。
    Delay,
}

const COUNT: usize = N::Delay as usize + 1;

/// 写在一包前面，说它是关键帧（和 `ffmpeg.c` 的 `MARK_KEY` 一样，后面是长度 0）。
pub const KEY: &[u8; 12] = b"\0ARIkey\xFF\0\0\0\0";

/// ffmpeg 说“不知道”的时间。
pub const NO_TIME: i64 = i64::MIN;

#[repr(C)]
#[derive(Default)]
struct Picture {
    width: i32,
    height: i32,
    depth: i32,
    across: i32,
    down: i32,
    rgb: i32,
    full: i32,
    primaries: i32,
    transfer: i32,
    matrix: i32,
}

#[repr(C)]
struct RawPacket {
    stream: i32,
    key: i32,
    size: i32,
    side: i32,
    pts: i64,
    dts: i64,
    length: i64,
    pos: i64,
    data: *const u8,
}

/// C 那边的 `Decoder`，只拿着指针。
#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

/// C 那边的 `Movie`，只拿着指针。
#[repr(C)]
struct RawMovie {
    _private: [u8; 0],
}

#[allow(unsafe_code)]
// SAFETY: 和 `ffmpeg.c` 里的定义一一对应；写明 `safe` 的只收数，随时能调用。
unsafe extern "C" {
    safe fn ariadne_ff_quiet();
    safe fn ariadne_ff_tagged(tag: u32) -> i32;
    fn ariadne_ff_open(
        name: *const c_char,
        n: *const i64,
        extra: *const u8,
        extra_len: i32,
        threads: i32,
    ) -> *mut Raw;
    fn ariadne_ff_close(d: *mut Raw);
    fn ariadne_ff_send(d: *mut Raw, data: *const u8, size: i32) -> i32;
    fn ariadne_ff_end(d: *mut Raw);
    fn ariadne_ff_receive(d: *mut Raw) -> i32;
    fn ariadne_ff_picture(d: *mut Raw, p: *mut Picture) -> i32;
    fn ariadne_ff_plane(
        d: *const Raw,
        n: i32,
        row: i32,
        rows: i32,
        out: *mut u8,
        size: usize,
    ) -> i32;
    fn ariadne_ff_channels(d: *const Raw) -> i32;
    fn ariadne_ff_rate(d: *const Raw) -> i32;
    fn ariadne_ff_heard(d: *const Raw, channels: *mut i32, rate: *mut i32, samples: *mut i32);
    fn ariadne_ff_sound(d: *const Raw, out: *mut f32, size: usize) -> i32;
    fn ariadne_ff_flush(d: *mut Raw);

    fn ariadne_ff_probe(
        data: *const u8,
        size: usize,
        url: *const c_char,
        name: *mut *const c_char,
    ) -> i32;
    fn ariadne_ff_movie(
        data: *const u8,
        size: usize,
        url: *const c_char,
        deep: i32,
    ) -> *mut RawMovie;
    fn ariadne_ff_movie_close(m: *mut RawMovie);
    fn ariadne_ff_streams(m: *const RawMovie) -> i32;
    fn ariadne_ff_whole(m: *const RawMovie, length: *mut i64, start: *mut i64) -> *const c_char;
    fn ariadne_ff_tag(
        m: *const RawMovie,
        k: i32,
        key: *mut *const c_char,
        value: *mut *const c_char,
    ) -> i32;
    fn ariadne_ff_stream(
        m: *const RawMovie,
        i: i32,
        n: *mut i64,
        extra: *mut *const u8,
        extra_len: *mut i32,
        name: *mut *const c_char,
        title: *mut *const c_char,
    ) -> i32;
    fn ariadne_ff_skip(m: *mut RawMovie, i: i32);
    fn ariadne_ff_next(m: *mut RawMovie, p: *mut RawPacket) -> i32;
    fn ariadne_ff_side(m: *const RawMovie, out: *mut u8);
}

fn quiet() {
    static QUIET: Once = Once::new();
    QUIET.call_once(|| ariadne_ff_quiet());
}

fn int(n: impl TryInto<i32>) -> i32 {
    n.try_into().unwrap_or(i32::MAX)
}

/// C 那边给的一段文字，拷贝出来。
#[allow(unsafe_code)]
fn words(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: 都是 ffmpeg 里以 0 结尾的文字，调用时还在。
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// 一路流：参数、解码器的设置、第一包带的附加数据（调色板）、编码的名字。
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    n: [i64; COUNT],
    pub extra: Vec<u8>,
    pub side: Vec<u8>,
    /// 短的是 ffmpeg 里的名字，长的给人看。
    pub name: String,
    pub title: String,
}

impl Default for Stream {
    fn default() -> Stream {
        Stream {
            n: [0; COUNT],
            extra: Vec::new(),
            side: Vec::new(),
            name: String::new(),
            title: String::new(),
        }
    }
}

/// 存进播放引擎的“设置”里时，开头的记号。
const MAGIC: &[u8; 8] = b"ARIff\0\0\x01";

impl Stream {
    pub fn get(&self, k: N) -> i64 {
        self.n[k as usize]
    }

    pub fn set(&mut self, k: N, v: i64) {
        self.n[k as usize] = v;
    }

    pub fn pack(&self) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        self.n
            .iter()
            .for_each(|v| b.extend_from_slice(&v.to_le_bytes()));
        for part in [
            &self.extra[..],
            &self.side,
            self.name.as_bytes(),
            self.title.as_bytes(),
        ] {
            b.extend_from_slice(&int(part.len()).to_le_bytes());
            b.extend_from_slice(part);
        }
        b
    }

    pub fn unpack(b: &[u8]) -> Option<Stream> {
        let mut b = b.strip_prefix(MAGIC)?;
        let mut s = Stream::default();
        for v in &mut s.n {
            let (a, rest) = b.split_first_chunk()?;
            (*v, b) = (i64::from_le_bytes(*a), rest);
        }
        let mut part = || {
            let (a, rest) = b.split_first_chunk()?;
            let (p, rest) = rest.split_at_checked(u32::from_le_bytes(*a) as usize)?;
            b = rest;
            Some(p.to_vec())
        };
        (s.extra, s.side) = (part()?, part()?);
        s.name = String::from_utf8(part()?).ok()?;
        s.title = String::from_utf8(part()?).ok()?;
        Some(s)
    }
}

/// 一个打开了的文件。数据要比它活得长。
pub struct File<'a> {
    raw: NonNull<RawMovie>,
    _data: PhantomData<&'a [u8]>,
}

/// 拆出来的一包。
pub struct Packet<'f> {
    pub stream: usize,
    pub key: bool,
    pub pts: i64,
    pub dts: i64,
    pub length: i64,
    /// 在文件里大概的位置，不知道是负数。
    pub pos: i64,
    pub data: &'f [u8],
    pub side: Vec<u8>,
}

impl Drop for File<'_> {
    fn drop(&mut self) {
        // SAFETY: 指针来自 `open`，只在这里关一次。
        #[allow(unsafe_code)]
        unsafe {
            ariadne_ff_movie_close(self.raw.as_ptr());
        }
    }
}

/// 像哪种文件、有几分把握（满分 100，只有扩展名对是 50）。
pub fn probe(data: &[u8], name: &str) -> Option<(String, i32)> {
    quiet();
    let url = CString::new(name).ok()?;
    let mut found = null();
    // SAFETY: 数据和名字在调用期间都在；C 那边只读，`found` 指着 ffmpeg 自己的常量。
    #[allow(unsafe_code)]
    let score =
        unsafe { ariadne_ff_probe(data.as_ptr(), data.len(), url.as_ptr(), &raw mut found) };
    (score > 0).then(|| (words(found), score))
}

impl<'a> File<'a> {
    /// `deep`：先读一段、解几帧，补上文件头没写的参数。
    pub fn open(data: &'a [u8], name: &str, deep: bool) -> Option<File<'a>> {
        quiet();
        let url = CString::new(name).ok()?;
        // SAFETY: 数据活得比 `File` 长（`'a`），C 那边只读；名字只在调用期间用。
        #[allow(unsafe_code)]
        let m = unsafe { ariadne_ff_movie(data.as_ptr(), data.len(), url.as_ptr(), deep.into()) };
        NonNull::new(m).map(|raw| File {
            raw,
            _data: PhantomData,
        })
    }

    /// 格式的名字；多长、从哪里开始，微秒。
    pub fn whole(&self) -> (String, i64, i64) {
        let (mut length, mut start) = (0, 0);
        // SAFETY: 指针是活的，C 那边只往两个数里填。
        #[allow(unsafe_code)]
        let name = unsafe { ariadne_ff_whole(self.raw.as_ptr(), &raw mut length, &raw mut start) };
        (words(name), length, start)
    }

    pub fn tags(&self) -> Vec<(String, String)> {
        let one = |k| {
            let (mut key, mut value) = (null(), null());
            // SAFETY: 指针是活的，C 那边只往两个指针里填。
            #[allow(unsafe_code)]
            let some =
                unsafe { ariadne_ff_tag(self.raw.as_ptr(), k, &raw mut key, &raw mut value) };
            (some != 0).then(|| (words(key), words(value)))
        };
        (0..200).map_while(one).collect()
    }

    pub fn streams(&self) -> Vec<Stream> {
        // SAFETY: 指针是活的，只读一个数。
        #[allow(unsafe_code)]
        let n = unsafe { ariadne_ff_streams(self.raw.as_ptr()) };
        (0..n).filter_map(|i| self.stream(i)).collect()
    }

    fn stream(&self, i: i32) -> Option<Stream> {
        let mut s = Stream::default();
        let (mut extra, mut len) = (null(), 0);
        let (mut name, mut title) = (null(), null());
        // SAFETY: 指针是活的；`s.n` 正好是 C 那边要填的那么多个。
        #[allow(unsafe_code)]
        let some = unsafe {
            ariadne_ff_stream(
                self.raw.as_ptr(),
                i,
                s.n.as_mut_ptr(),
                &raw mut extra,
                &raw mut len,
                &raw mut name,
                &raw mut title,
            )
        };
        if some == 0 {
            return None;
        }
        (s.name, s.title) = (words(name), words(title));
        if let Some(len) = usize::try_from(len).ok().filter(|n| *n > 0)
            && !extra.is_null()
        {
            // SAFETY: 这一段归打开的文件，长度是一起给的；马上拷贝出来。
            #[allow(unsafe_code)]
            let b = unsafe { std::slice::from_raw_parts(extra, len) };
            s.extra = b.to_vec();
        }
        Some(s)
    }

    /// 只读这几路，别的跳过。
    pub fn only(&mut self, keep: &[usize]) {
        for i in (0..self.streams().len()).filter(|i| !keep.contains(i)) {
            // SAFETY: 指针是活的，编号 C 那边会核对。
            #[allow(unsafe_code)]
            unsafe {
                ariadne_ff_skip(self.raw.as_ptr(), int(i));
            }
        }
    }

    pub fn next(&mut self) -> Option<Packet<'_>> {
        let mut p = RawPacket {
            stream: 0,
            key: 0,
            size: 0,
            side: 0,
            pts: 0,
            dts: 0,
            length: 0,
            pos: 0,
            data: null(),
        };
        // SAFETY: 指针是活的，`p` 是这边的，C 那边只往里填。
        #[allow(unsafe_code)]
        let some = unsafe { ariadne_ff_next(self.raw.as_ptr(), &raw mut p) };
        if some == 0 {
            return None;
        }
        let mut side = vec![0; usize::try_from(p.side).unwrap_or(0)];
        if !side.is_empty() {
            // SAFETY: `p.side` 就是 C 那边要写的字节数。
            #[allow(unsafe_code)]
            unsafe {
                ariadne_ff_side(self.raw.as_ptr(), side.as_mut_ptr());
            }
        }
        let size = usize::try_from(p.size).unwrap_or(0);
        let data = if p.data.is_null() || size == 0 {
            &[][..]
        } else {
            // SAFETY: 数据留到下一次调用 `next`；返回值借着 `self`，那之前不能再调用。
            #[allow(unsafe_code)]
            unsafe {
                std::slice::from_raw_parts(p.data, size)
            }
        };
        Some(Packet {
            stream: usize::try_from(p.stream).ok()?,
            key: p.key != 0,
            pts: p.pts,
            dts: p.dts,
            length: p.length,
            pos: p.pos,
            data,
            side,
        })
    }
}

/// 一个打开了的解码器。
struct Ff(NonNull<Raw>);

// SAFETY: ffmpeg 的解码器可以换线程用，只要不同时用；`&mut self` 保证了这一点。
#[allow(unsafe_code)]
unsafe impl Send for Ff {}

impl Drop for Ff {
    fn drop(&mut self) {
        // SAFETY: 指针来自 `open`，只在这里关一次。
        #[allow(unsafe_code)]
        unsafe {
            ariadne_ff_close(self.0.as_ptr());
        }
    }
}

impl Ff {
    /// 点名用哪个解码器；不点名就按参数里的编号找。
    fn open(name: Option<&'static CStr>, s: &Stream) -> Result<Ff, String> {
        quiet();
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        // SAFETY: 名字、参数和设置在调用期间都在；C 那边只读，并且自己拷贝一份。
        #[allow(unsafe_code)]
        let d = unsafe {
            ariadne_ff_open(
                name.map_or(null(), CStr::as_ptr),
                s.n.as_ptr(),
                s.extra.as_ptr(),
                int(s.extra.len()),
                int(threads),
            )
        };
        NonNull::new(d)
            .map(Ff)
            .ok_or_else(|| "this stream's setup is damaged or unknown".into())
    }

    /// 送一包进去。空包在 ffmpeg 里是“到头了”的意思，不能送。
    fn send(&mut self, data: &[u8]) -> bool {
        let Ok(size) = i32::try_from(data.len()) else {
            return false;
        };
        if size == 0 {
            return false;
        }
        // SAFETY: 指针和长度来自同一个切片；C 那边拷贝一份再用。
        #[allow(unsafe_code)]
        let r = unsafe { ariadne_ff_send(self.0.as_ptr(), data.as_ptr(), size) };
        r >= 0
    }

    fn receive(&mut self) -> bool {
        // SAFETY: 指针是活的。
        #[allow(unsafe_code)]
        let r = unsafe { ariadne_ff_receive(self.0.as_ptr()) };
        r != 0
    }

    /// 到头了；之后要 `flush` 才能接着送。
    fn end(&mut self) {
        // SAFETY: 指针是活的。
        #[allow(unsafe_code)]
        unsafe {
            ariadne_ff_end(self.0.as_ptr());
        }
    }

    fn flush(&mut self) {
        // SAFETY: 指针是活的。
        #[allow(unsafe_code)]
        unsafe {
            ariadne_ff_flush(self.0.as_ptr());
        }
    }

    /// 手上这帧画面。
    fn picture(&mut self, full: bool) -> Option<VideoFrame> {
        let mut p = Picture::default();
        // SAFETY: `p` 是这边的，C 那边只往里填。
        #[allow(unsafe_code)]
        let known = unsafe { ariadne_ff_picture(self.0.as_ptr(), &raw mut p) };
        let chroma = match (p.across, p.down) {
            (1, 1) => Chroma::Yuv420,
            (1, 0) => Chroma::Yuv422,
            (0, 0) => Chroma::Yuv444,
            (0, 1) => Chroma::Yuv440,
            (2, 0) => Chroma::Yuv411,
            _ => return None,
        };
        let (width, height) = (u32::try_from(p.width).ok()?, u32::try_from(p.height).ok()?);
        if known == 0 || width == 0 || height == 0 {
            return None;
        }
        let deep = if p.depth > 8 { 2 } else { 1 };
        let mut planes: [Vec<u8>; 3] = Default::default();
        for (n, plane) in planes.iter_mut().enumerate() {
            let (w, h) = if n == 0 {
                (width, height)
            } else {
                (width.div_ceil(1 << p.across), height.div_ceil(1 << p.down))
            };
            let row = w * deep;
            *plane = vec![0; row as usize * h as usize];
            // SAFETY: C 那边写之前先比过 `row * h` 不超过给的长度。
            #[allow(unsafe_code)]
            let done = unsafe {
                ariadne_ff_plane(
                    self.0.as_ptr(),
                    int(n),
                    int(row),
                    int(h),
                    plane.as_mut_ptr(),
                    plane.len(),
                )
            };
            if done == 0 {
                return None;
            }
        }
        // 2 是“没说”。
        let said = |v: i32| u8::try_from(v).ok().filter(|v| *v != 2);
        Some(VideoFrame {
            width,
            height,
            bit_depth: u8::try_from(p.depth).ok()?,
            chroma,
            planes,
            signal: Some(Signal {
                full_range: full || p.full != 0 || p.rgb != 0,
                primaries: said(p.primaries),
                transfer: said(p.transfer),
                matrix: if p.rgb != 0 { Some(0) } else { said(p.matrix) },
            }),
        })
    }

    /// 手上这帧声音的声道数、采样率、每个声道几个采样。
    fn heard(&self) -> (u16, u32, usize) {
        let (mut channels, mut rate, mut n) = (0, 0, 0);
        // SAFETY: 指针是活的，C 那边只往三个数里填。
        #[allow(unsafe_code)]
        unsafe {
            ariadne_ff_heard(
                self.0.as_ptr(),
                &raw mut channels,
                &raw mut rate,
                &raw mut n,
            );
        }
        (
            u16::try_from(channels).unwrap_or(0),
            u32::try_from(rate).unwrap_or(0),
            usize::try_from(n).unwrap_or(0),
        )
    }

    /// 手上这帧声音接在 `out` 后面，返回每个声道几个采样。
    fn sound(&self, channels: u16, out: &mut Vec<f32>) -> Option<usize> {
        let (ch, _, n) = self.heard();
        if ch != channels {
            return None;
        }
        let at = out.len();
        out.resize(at + n * usize::from(channels), 0.0);
        let new = &mut out[at..];
        // SAFETY: C 那边写之前先比过需要的个数不超过给的长度。
        #[allow(unsafe_code)]
        let done = unsafe { ariadne_ff_sound(self.0.as_ptr(), new.as_mut_ptr(), new.len()) };
        if done == 0 {
            out.truncate(at);
            return None;
        }
        Some(n)
    }

    fn channels(&self) -> u16 {
        // SAFETY: 指针是活的，只读一个数。
        #[allow(unsafe_code)]
        let n = unsafe { ariadne_ff_channels(self.0.as_ptr()) };
        u16::try_from(n).unwrap_or(0)
    }

    fn rate(&self) -> u32 {
        // SAFETY: 指针是活的，只读一个数。
        #[allow(unsafe_code)]
        let n = unsafe { ariadne_ff_rate(self.0.as_ptr()) };
        u32::try_from(n).unwrap_or(0)
    }
}

/// 视频用哪个解码器。
fn picture_decoder(c: [u8; 4]) -> Option<&'static CStr> {
    Some(match &c {
        b"AVdn" | b"AVdh" => c"dnxhd",
        b"RV10" | b"RV13" => c"rv10",
        b"RV20" | b"RVTR" => c"rv20",
        b"RV30" => c"rv30",
        b"RV40" => c"rv40",
        b"RV60" => c"rv60",
        _ => return None,
    })
}

pub fn shows(c: [u8; 4]) -> bool {
    picture_decoder(c).is_some()
}

/// 由解码器排次序时，送进去几包才出第一帧（往后就是送一包出一帧）。
pub fn late<'a>(s: &Stream, first: impl Iterator<Item = Cow<'a, [u8]>>) -> usize {
    let Ok(mut d) = Ff::open(None, s) else {
        return 0;
    };
    let mut n = 0;
    for b in first {
        d.send(&b);
        if d.receive() {
            break;
        }
        n += 1;
    }
    n
}

struct Video {
    dec: Ff,
    /// 文件说颜色用满整个范围（DNxHD 的流里自己不写）。
    full: bool,
    /// 调色板之类跟着第一包走的；从中间开始放时补给解码器。
    side: Vec<u8>,
    fresh: bool,
    /// 由解码器排次序时，攒着还没给出去的；空的一包是“到头了，把剩下的交出来”。
    queue: Option<VecDeque<VideoFrame>>,
    ended: bool,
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
            Some(n) if n == c"dnxhd" => Vec::new(),
            Some(_) => crate::real::video_setup(&t.config).to_vec(),
            None => t.config.clone(),
        };
        if name.is_none() {
            let id = ariadne_ff_tagged(u32::from_le_bytes(c));
            if id == 0 {
                return Err("not one of these".into());
            }
            s.set(N::Codec, id.into());
        }
    }
    Ok(Box::new(Video {
        dec: Ff::open(name, &s)?,
        full,
        queue: (s.get(N::Delay) > 0).then(VecDeque::new),
        side: s.side,
        fresh: true,
        ended: false,
    }))
}

impl Pictures for Video {
    fn decode(&mut self, data: &[u8]) -> Result<Option<VideoFrame>, DecodeError> {
        let last = data.is_empty() && self.queue.is_some();
        if last && !self.ended {
            self.dec.end();
            self.ended = true;
        }
        let sent = if last {
            true
        } else if self.fresh && !self.side.is_empty() && !data.starts_with(&self.side[..8]) {
            self.dec.send(&[&self.side[..], data].concat())
        } else {
            self.dec.send(data)
        };
        self.fresh = false;
        if !sent {
            specular_log::debug!(target: specular_log::DECODE, "video: damaged frame");
        }
        let mut got = None;
        while self.dec.receive() {
            let p = self.dec.picture(self.full);
            match &mut self.queue {
                Some(q) => q.extend(p),
                None => got = p.or(got),
            }
        }
        if let Some(q) = &mut self.queue {
            got = q.pop_front();
        }
        Ok(got)
    }

    fn reset(&mut self) {
        self.dec.flush();
        self.fresh = true;
        self.ended = false;
        if let Some(q) = &mut self.queue {
            q.clear();
        }
    }
}

/// 声音用哪个解码器，每次喂多少字节（0：整个样本一起），跳转后要先解几块才稳。
fn sound_decoder(c: [u8; 4], h: Option<&Header>) -> Option<(&'static CStr, usize, usize)> {
    let block = h.map_or(0, |h| h.block);
    Some(match &c {
        b"cook" => (c"cook", block, 3),
        b"atrc" => (c"atrac3", block, 2),
        // 下面三种语音编码靠前面的声音预测后面的。
        b"sipr" => (c"sipr", block, 10),
        b"28_8" => (c"real_288", block, 40),
        b"lpcJ" => (c"real_144", 20, 10),
        b"LSD:" => (c"ralf", 0, 2),
        _ => return None,
    })
}

struct Sound {
    dec: Ff,
    channels: u16,
    block: usize,
    preroll: usize,
    /// 上一块有多长；出不来声音的块按它补静音，后面的才不会提前。
    length: usize,
    owed: usize,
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
    let mut s = Stream {
        extra: extra.to_vec(),
        ..Stream::default()
    };
    s.set(N::Channels, t.channels.max(1).into());
    s.set(N::Rate, t.sample_rate.into());
    s.set(N::Block, int(block).into());
    s.set(N::Bits, 16);
    let dec = match Ff::open(Some(name), &s) {
        Ok(d) => d,
        Err(e) => return Some(Err(e)),
    };
    let (channels, rate) = (dec.channels(), dec.rate());
    if channels == 0 || rate == 0 {
        return Some(Err("RealAudio without channels or a rate".into()));
    }
    // 一个样本里有几块：交错存放的一次就是几十块。
    let each = t.samples.first().map_or(1, |s| s.size as usize) / block.max(1);
    let preroll = settle.div_ceil(if whole { 1 } else { each.max(1) });
    let s = Sound {
        dec,
        channels,
        block,
        preroll,
        length: 0,
        owed: 0,
    };
    Some(Ok((Box::new(s), channels, rate)))
}

impl Sound {
    fn give(&mut self, data: &[u8], out: &mut Vec<f32>) {
        self.dec.send(data);
        let mut silent = true;
        while self.dec.receive() {
            let at = out.len();
            let Some(n) = self.dec.sound(self.channels, out) else {
                continue;
            };
            silent = false;
            self.length = n;
            if self.owed > 0 {
                let gap = self.owed * n * usize::from(self.channels);
                out.splice(at..at, std::iter::repeat_n(0.0, gap));
                self.owed = 0;
            }
        }
        if silent && self.block > 0 {
            if self.length > 0 {
                out.resize(out.len() + self.length * usize::from(self.channels), 0.0);
            } else {
                self.owed += 1;
            }
        }
    }
}

impl Sounds for Sound {
    fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        if data.is_empty() {
            return Ok(());
        }
        if self.block == 0 {
            self.give(data, out);
        } else {
            for b in data.chunks_exact(self.block) {
                self.give(b, out);
            }
        }
        Ok(())
    }

    fn flush(&mut self, _out: &mut Vec<f32>) {}

    fn reset(&mut self) {
        self.dec.flush();
        self.owed = 0;
    }

    fn preroll(&self) -> usize {
        self.preroll
    }
}

/// 兜底的那些声音：一包一包解，参数都是拆包时记下的。
struct Any {
    dec: Ff,
    /// 重开解码器用：很多声音解码器的状态清不掉，跳转后只能换个新的。
    how: Stream,
    channels: u16,
    rate: u32,
    preroll: usize,
}

/// `each`：一包大概多长，秒。
pub fn any_sound(s: &Stream, each: f64, first: &[Vec<u8>]) -> Result<Opened, String> {
    let mut dec = Ff::open(None, s)?;
    let (mut channels, mut rate) = (dec.channels(), dec.rate());
    // 有的编码要解出来才知道几个声道、每秒多少。
    let mut heard = false;
    for b in first {
        dec.send(b);
        while !heard && dec.receive() {
            let (c, r, _) = dec.heard();
            (channels, rate, heard) = (c, if r > 0 { r } else { rate }, c > 0);
        }
        if heard {
            break;
        }
    }
    if !first.is_empty() {
        dec = Ff::open(None, s)?;
    }
    if channels == 0 || rate == 0 {
        return Err("no channels or rate".into());
    }
    let preroll = if s.name.starts_with("pcm_") {
        0
    } else if s.name.ends_with("_dpcm") || s.name == "dfpwm" {
        // 每个采样都是在前一个上加减，只能从头算起。
        usize::MAX
    } else {
        ((0.25 / each.max(1e-4)).ceil() as usize).clamp(1, 500)
    };
    Ok((
        Box::new(Any {
            dec,
            how: s.clone(),
            channels,
            rate,
            preroll,
        }),
        channels,
        rate,
    ))
}

impl Any {
    fn take(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        while self.dec.receive() {
            let (ch, rate, _) = self.dec.heard();
            if ch != self.channels || (rate > 0 && rate != self.rate) {
                return Err("the channels or the rate change on the way".into());
            }
            self.dec.sound(self.channels, out);
        }
        Ok(())
    }
}

impl Sounds for Any {
    fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        if !data.is_empty() && !self.dec.send(data) {
            specular_log::debug!(target: specular_log::DECODE, "sound: damaged block");
        }
        self.take(out)
    }

    fn flush(&mut self, out: &mut Vec<f32>) {
        self.dec.end();
        let _ = self.take(out);
    }

    fn reset(&mut self) {
        match Ff::open(None, &self.how) {
            Ok(d) => self.dec = d,
            Err(_) => self.dec.flush(),
        }
    }

    fn preroll(&self) -> usize {
        self.preroll
    }
}
