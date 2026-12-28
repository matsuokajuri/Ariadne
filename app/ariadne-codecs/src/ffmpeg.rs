//! 借 ffmpeg 拆包和解码。和 C 那边的往来都在这里，都经过 `ffmpeg.c` 里的几个函数。
//!
//! 这里的东西只在单独的解码进程里用（[`crate::works`] 照吩咐叫它们）；主程序那边是 [`crate::far`]。

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char};
use std::ptr::{NonNull, null};
use std::sync::Once;

use specular_hwdec::video::{Chroma, Signal, VideoFrame};

use crate::share::Shared;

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
    /// 声音的一个样本里有好几包，每包这么多字节（最后一包可以短）；0：一个样本就是一包。
    /// 这个数是 [`crate::any`] 定的，C 那边不看。
    Group,
}

const COUNT: usize = N::Group as usize + 1;

/// 写在一包前面，说它是关键帧（和 `ffmpeg.c` 的 `MARK_KEY` 一样，后面是长度 0）。
pub const KEY: &[u8; 12] = b"\0ARIkey\xFF\0\0\0\0";

/// ffmpeg 说“不知道”的时间。
pub const NO_TIME: i64 = i64::MIN;

/// 一帧画面的样子。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picture {
    width: i32,
    height: i32,
    depth: i32,
    /// 色度平面横竖各缩小多少（2 的几次方）。
    across: i32,
    down: i32,
    rgb: i32,
    full: i32,
    primaries: i32,
    transfer: i32,
    matrix: i32,
}

/// 一帧最多多大，防着坏文件。
const FRAME: usize = 2 << 30;

impl Picture {
    pub fn numbers(&self) -> [i32; 10] {
        [
            self.width,
            self.height,
            self.depth,
            self.across,
            self.down,
            self.rgb,
            self.full,
            self.primaries,
            self.transfer,
            self.matrix,
        ]
    }

    pub fn of(n: [i32; 10]) -> Picture {
        let [
            width,
            height,
            depth,
            across,
            down,
            rgb,
            full,
            primaries,
            transfer,
            matrix,
        ] = n;
        Picture {
            width,
            height,
            depth,
            across,
            down,
            rgb,
            full,
            primaries,
            transfer,
            matrix,
        }
    }

    fn chroma(&self) -> Option<Chroma> {
        Some(match (self.across, self.down) {
            (1, 1) => Chroma::Yuv420,
            (1, 0) => Chroma::Yuv422,
            (0, 0) => Chroma::Yuv444,
            (0, 1) => Chroma::Yuv440,
            (2, 0) => Chroma::Yuv411,
            _ => return None,
        })
    }

    /// 三个平面各自一行几个字节、有几行；这种样子给不了的是 `None`。
    pub fn planes(&self) -> Option<[(usize, usize); 3]> {
        self.chroma()?;
        let side = |v: i32| {
            usize::try_from(v)
                .ok()
                .filter(|v| (1..=1 << 17).contains(v))
        };
        let (w, h) = (side(self.width)?, side(self.height)?);
        let deep = match self.depth {
            8 => 1,
            9..=16 => 2,
            _ => return None,
        };
        let colour = (
            w.div_ceil(1 << self.across) * deep,
            h.div_ceil(1 << self.down),
        );
        let all = [(w * deep, h), colour, colour];
        (all.iter().map(|(w, h)| w * h).sum::<usize>() <= FRAME).then_some(all)
    }

    /// 配上三个平面，就是播放引擎要的一帧；`full`：文件说颜色用满整个范围。
    pub fn frame(&self, planes: [Vec<u8>; 3], full: bool) -> Option<VideoFrame> {
        // 2 是“没说”；0 是保留的，有的编码器没填就是 0。矩阵的 0 是 RGB，只有 4:4:4 才可能是。
        let said = |v: i32| u8::try_from(v).ok().filter(|v| *v != 2);
        let named = |v: i32| said(v).filter(|v| *v != 0);
        let whole = self.across == 0 && self.down == 0;
        Some(VideoFrame {
            width: u32::try_from(self.width).ok()?,
            height: u32::try_from(self.height).ok()?,
            bit_depth: u8::try_from(self.depth).ok()?,
            chroma: self.chroma()?,
            planes,
            signal: Some(Signal {
                full_range: full || self.full != 0 || self.rgb != 0,
                primaries: named(self.primaries),
                transfer: named(self.transfer),
                matrix: if self.rgb != 0 {
                    Some(0)
                } else {
                    said(self.matrix).filter(|v| *v != 0 || whole)
                },
            }),
        })
    }
}

/// 解出来的东西放哪儿：要多大给多大，给不了是 `None`。
pub trait Room {
    fn take(&mut self, n: usize) -> Option<&mut [u8]>;
}

impl Room for Vec<u8> {
    fn take(&mut self, n: usize) -> Option<&mut [u8]> {
        self.clear();
        self.try_reserve_exact(n).ok()?;
        self.resize(n, 0);
        Some(self)
    }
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
    safe fn ariadne_ff_moved() -> i64;
    fn ariadne_ff_open(
        name: *const c_char,
        n: *const i64,
        extra: *const u8,
        extra_len: i32,
        threads: i32,
    ) -> *mut Raw;
    fn ariadne_ff_close(d: *mut Raw);
    fn ariadne_ff_hold(d: *mut Raw, packets: i32) -> i32;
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

/// AVI 里的四个字母是哪种编码；0：没有这一种的解码器。只查表，不碰文件里的东西。
pub fn tagged(c: [u8; 4]) -> i32 {
    ariadne_ff_tagged(u32::from_le_bytes(c))
}

/// 拆包走了多远；变了就是还在往前走。
pub fn moved() -> i64 {
    ariadne_ff_moved()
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

/// 文件的内容。
pub enum Data {
    Kept(Vec<u8>),
    Shared(Shared),
}

impl Data {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Data::Kept(b) => b,
            Data::Shared(s) => s.bytes(),
        }
    }
}

/// 一个打开了的文件，连同它的内容；先关文件，再放内容。
pub struct File {
    raw: NonNull<RawMovie>,
    data: Data,
}

// SAFETY: 指针只归这一个 `File`，ffmpeg 的拆包器不挑线程，只要不同时用。
#[allow(unsafe_code)]
unsafe impl Send for File {}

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

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: 指针来自 `open`，只在这里关一次。
        #[allow(unsafe_code)]
        unsafe {
            ariadne_ff_movie_close(self.raw.as_ptr());
        }
    }
}

/// 有几分像认识的文件（满分 100，只有扩展名对是 50）。
pub fn probe(data: &[u8], name: &str) -> Option<i32> {
    quiet();
    let url = CString::new(name).ok()?;
    let mut found = null();
    // SAFETY: 数据和名字在调用期间都在；C 那边只读，`found` 指着 ffmpeg 自己的常量。
    #[allow(unsafe_code)]
    let score =
        unsafe { ariadne_ff_probe(data.as_ptr(), data.len(), url.as_ptr(), &raw mut found) };
    (score > 0).then_some(score)
}

impl File {
    /// `deep`：先读一段、解几帧，补上文件头没写的参数。
    pub fn open(data: Data, name: &str, deep: bool) -> Option<File> {
        quiet();
        let url = CString::new(name).ok()?;
        let b = data.bytes();
        // SAFETY: 内容和 `File` 放在一起，关了文件才放掉，`Data` 挪动时字节不动；C 那边只读。
        // 名字只在调用期间用。
        #[allow(unsafe_code)]
        let m = unsafe { ariadne_ff_movie(b.as_ptr(), b.len(), url.as_ptr(), deep.into()) };
        NonNull::new(m).map(|raw| File { raw, data })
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
            // `some` 是第几路加一；整个文件的是一以下。
            (some != 0).then(|| match some.checked_sub(2).filter(|i| *i >= 0) {
                Some(i) => (format!("{i}:{}", words(key)), words(value)),
                None => (words(key), words(value)),
            })
        };
        (0..400).map_while(one).collect()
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

    /// 下一包，和文件的全部内容。
    pub fn next(&mut self) -> Option<(Packet<'_>, &[u8])> {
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
        let p = Packet {
            stream: usize::try_from(p.stream).ok()?,
            key: p.key != 0,
            pts: p.pts,
            dts: p.dts,
            length: p.length,
            pos: p.pos,
            data,
            side,
        };
        Some((p, self.data.bytes()))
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
    fn open(name: Option<&CStr>, s: &Stream) -> Result<Ff, String> {
        quiet();
        let threads = threads();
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

    /// 几帧一起解的解码器：送进去以后先不要画面的包数。`false`：这个解码器送一包就有一帧。
    fn hold(&mut self, packets: usize) -> bool {
        // SAFETY: 指针是活的，只改解码器自己的一个选项。
        #[allow(unsafe_code)]
        let r = unsafe { ariadne_ff_hold(self.0.as_ptr(), int(packets)) };
        r != 0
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

    /// 手上这帧画面的样子；放不了的是 `None`。
    fn look(&mut self) -> Option<Picture> {
        let mut p = Picture::default();
        // SAFETY: `p` 是这边的，C 那边只往里填。
        #[allow(unsafe_code)]
        let known = unsafe { ariadne_ff_picture(self.0.as_ptr(), &raw mut p) };
        (known != 0 && p.planes().is_some()).then_some(p)
    }

    /// 手上这帧的三个平面一个挨一个拷进 `room`。
    fn copy(&self, p: &Picture, room: &mut dyn Room) -> Option<()> {
        let planes = p.planes()?;
        let mut out = room.take(planes.iter().map(|(w, h)| w * h).sum())?;
        for (n, (row, rows)) in planes.into_iter().enumerate() {
            let (plane, rest) = out.split_at_mut_checked(row * rows)?;
            out = rest;
            // SAFETY: C 那边写之前先比过 `row * rows` 不超过给的长度。
            #[allow(unsafe_code)]
            let done = unsafe {
                ariadne_ff_plane(
                    self.0.as_ptr(),
                    int(n),
                    int(row),
                    int(rows),
                    plane.as_mut_ptr(),
                    plane.len(),
                )
            };
            if done == 0 {
                return None;
            }
        }
        Some(())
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

/// 解一路画面用几个线程。
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
}

/// 由解码器排次序时，送进去几包才出第一帧（往后就是送一包出一帧）。
pub fn late<'a>(s: &Stream, first: impl Iterator<Item = &'a [u8]>) -> usize {
    let Ok(mut d) = Ff::open(None, s) else {
        return 0;
    };
    d.hold(threads());
    let mut n = 0;
    for b in first {
        d.send(b);
        if d.receive() {
            break;
        }
        n += 1;
    }
    n
}

/// 画面的解码器。
pub struct Video {
    dec: Ff,
    /// 调色板之类跟着第一包走的；从中间开始放时补给解码器。
    side: Vec<u8>,
    fresh: bool,
    /// 由解码器排次序时，攒着还没给出去的；空的一包是“到头了，把剩下的交出来”。
    queue: Option<VecDeque<(Picture, Vec<u8>)>>,
    ended: bool,
    /// 几帧一起解的解码器，除了手上这一包还可以先送几包；已经送了、还没取的，和解码器收没收下。
    ahead: usize,
    started: VecDeque<bool>,
}

impl Video {
    pub fn open(name: Option<&CStr>, s: Stream) -> Result<Video, String> {
        let mut dec = Ff::open(name, &s)?;
        let queue = (s.get(N::Delay) > 0).then(VecDeque::new);
        let many = if dec.hold(threads()) { threads() } else { 0 };
        Ok(Video {
            dec,
            // 由解码器排次序的，本来就晚几帧才给，不用另外先送。
            ahead: if queue.is_some() { 0 } else { many },
            started: VecDeque::new(),
            queue,
            side: s.side,
            fresh: true,
            ended: false,
        })
    }

    /// 除了要画面的那一包，后面的可以先送几包（[`Video::start`]）；0：不用先送。
    pub fn ahead(&self) -> usize {
        self.ahead
    }

    /// 先送一包，画面以后再取。
    pub fn start(&mut self, data: &[u8]) {
        if self.started.len() <= self.ahead {
            self.started.push_back(self.dec.send(data));
        }
    }

    /// 取最早送的那一包的画面，等它解完。
    fn take(&mut self, room: &mut dyn Room) -> Option<Picture> {
        if !self.started.pop_front()? {
            return None;
        }
        self.dec
            .hold(self.started.iter().filter(|sent| **sent).count());
        let p = self.dec.receive().then(|| self.dec.look()).flatten();
        self.dec.hold(self.ahead);
        self.dec.copy(&p?, room)?;
        p
    }

    /// 送一包进去；出来一帧的话，平面写进 `room`。先送后取的（[`Video::ahead`] 不是 0），
    /// 空的一包是取最早送的那一包的画面。
    pub fn decode(&mut self, data: &[u8], room: &mut dyn Room) -> Option<Picture> {
        if self.ahead > 0 {
            if !data.is_empty() {
                self.start(data);
            }
            return self.take(room);
        }
        let last = data.is_empty() && self.queue.is_some();
        if last && !self.ended {
            self.dec.end();
            self.ended = true;
        }
        if last {
        } else if self.fresh && !self.side.is_empty() && !data.starts_with(&self.side[..8]) {
            self.dec.send(&[&self.side[..], data].concat());
        } else {
            self.dec.send(data);
        }
        self.fresh = false;
        let mut got = None;
        while self.dec.receive() {
            let Some(p) = self.dec.look() else { continue };
            match &mut self.queue {
                Some(q) => {
                    let mut b = Vec::new();
                    if self.dec.copy(&p, &mut b).is_some() {
                        q.push_back((p, b));
                    }
                }
                None => got = self.dec.copy(&p, room).map(|()| p),
            }
        }
        if let Some(q) = &mut self.queue
            && let Some((p, b)) = q.pop_front()
        {
            room.take(b.len())?.copy_from_slice(&b);
            got = Some(p);
        }
        got
    }

    pub fn reset(&mut self) {
        self.dec.flush();
        self.fresh = true;
        self.ended = false;
        self.started.clear();
        if let Some(q) = &mut self.queue {
            q.clear();
        }
    }
}

/// 声音的解码器。
pub enum Voice {
    /// 点名用的（RealAudio 那几种）。
    Named(Sound),
    /// 照拆包时记下的参数打开的。
    Any(Box<Any>),
}

impl Voice {
    pub fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        match self {
            Voice::Named(s) => {
                s.decode(data, out);
                Ok(())
            }
            Voice::Any(a) => {
                for b in each(&a.how, data) {
                    a.dec.send(b);
                    a.take(out)?;
                }
                Ok(())
            }
        }
    }

    pub fn flush(&mut self, out: &mut Vec<f32>) {
        if let Voice::Any(a) = self {
            a.dec.end();
            let _ = a.take(out);
        }
    }

    pub fn reset(&mut self) {
        match self {
            Voice::Named(s) => {
                s.dec.flush();
                s.owed = 0;
            }
            Voice::Any(a) => match Ff::open(None, &a.how) {
                Ok(d) => a.dec = d,
                Err(_) => a.dec.flush(),
            },
        }
    }
}

pub struct Sound {
    dec: Ff,
    channels: u16,
    /// 每次喂多少字节；0：整个样本一起。
    block: usize,
    /// 上一块有多长；出不来声音的块按它补静音，后面的才不会提前。
    length: usize,
    owed: usize,
}

/// 打开点名的声音解码器；连同声道数和采样率。
pub fn named_sound(name: &CStr, s: &Stream, block: usize) -> Result<(Voice, u16, u32), String> {
    let dec = Ff::open(Some(name), s)?;
    let (channels, rate) = (dec.channels(), dec.rate());
    if channels == 0 || rate == 0 {
        return Err("RealAudio without channels or a rate".into());
    }
    let s = Sound {
        dec,
        channels,
        block,
        length: 0,
        owed: 0,
    };
    Ok((Voice::Named(s), channels, rate))
}

impl Sound {
    fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) {
        if data.is_empty() {
        } else if self.block == 0 {
            self.give(data, out);
        } else {
            for b in data.chunks_exact(self.block) {
                self.give(b, out);
            }
        }
    }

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

/// 兜底的那些声音：一包一包解，参数都是拆包时记下的。
pub struct Any {
    dec: Ff,
    /// 重开解码器用：很多声音解码器的状态清不掉，跳转后只能换个新的。
    how: Stream,
    channels: u16,
    rate: u32,
}

/// 一个样本里的一包一包。
fn each<'a>(s: &Stream, data: &'a [u8]) -> impl Iterator<Item = &'a [u8]> + use<'a> {
    let n = usize::try_from(s.get(N::Group)).unwrap_or(0);
    data.chunks(if n > 0 { n } else { data.len().max(1) })
}

/// `first`：头几个样本，有的编码要解出来才知道几个声道、每秒多少。
pub fn any_sound<'a>(
    s: &Stream,
    first: impl Iterator<Item = &'a [u8]>,
) -> Result<(Voice, u16, u32), String> {
    let mut dec = Ff::open(None, s)?;
    let (mut channels, mut rate) = (dec.channels(), dec.rate());
    let (mut heard, mut used) = (false, false);
    for b in first.flat_map(|b| each(s, b)) {
        used = true;
        dec.send(b);
        while !heard && dec.receive() {
            let (c, r, _) = dec.heard();
            (channels, rate, heard) = (c, if r > 0 { r } else { rate }, c > 0);
        }
        if heard {
            break;
        }
    }
    if used {
        dec = Ff::open(None, s)?;
    }
    if channels == 0 || rate == 0 {
        return Err("no channels or rate".into());
    }
    let a = Any {
        dec,
        how: s.clone(),
        channels,
        rate,
    };
    Ok((Voice::Any(Box::new(a)), channels, rate))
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
