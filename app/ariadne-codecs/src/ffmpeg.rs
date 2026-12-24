//! 借 ffmpeg 解 RealVideo、RealAudio 和 DNxHD / DNxHR。
//!
//! 只编进了这几个解码器（`third_party/ffmpeg`），和 C 那边的往来都经过 `ffmpeg.c` 里的几个函数。

use std::ffi::{CStr, c_char};
use std::ptr::NonNull;
use std::sync::Once;

use specular_decode::DecodeError;
use specular_hwdec::video::{Chroma, Signal, VideoFrame};
use specular_video::foreign::{Opened, Pictures, Sounds};
use specular_video::mp4::{AudioTrack, Codec, VideoTrack};

use crate::real::Header;

#[repr(C)]
struct Setup {
    name: *const c_char,
    extra: *const u8,
    extra_len: i32,
    width: i32,
    height: i32,
    channels: i32,
    rate: i32,
    block: i32,
    bits: i32,
    threads: i32,
    tag: u32,
}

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

/// C 那边的 `Decoder`，只拿着指针。
#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

#[allow(unsafe_code)]
// SAFETY: 和 `ffmpeg.c` 里的定义一一对应；写明 `safe` 的没有参数，随时能调用。
unsafe extern "C" {
    safe fn ariadne_ff_quiet();
    fn ariadne_ff_open(s: *const Setup) -> *mut Raw;
    fn ariadne_ff_close(d: *mut Raw);
    fn ariadne_ff_send(d: *mut Raw, data: *const u8, size: i32) -> i32;
    fn ariadne_ff_receive(d: *mut Raw) -> i32;
    fn ariadne_ff_picture(d: *const Raw, p: *mut Picture) -> i32;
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
    fn ariadne_ff_samples(d: *const Raw) -> i32;
    fn ariadne_ff_sound(d: *const Raw, out: *mut f32, size: usize) -> i32;
    fn ariadne_ff_flush(d: *mut Raw);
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

/// 打开时要交代的，大半用不上，用不上的填 0。
#[derive(Default)]
struct Wants<'a> {
    extra: &'a [u8],
    width: u32,
    height: u32,
    channels: u16,
    rate: u32,
    block: usize,
}

fn int(n: impl TryInto<i32>) -> i32 {
    n.try_into().unwrap_or(i32::MAX)
}

impl Ff {
    fn open(name: &'static CStr, w: &Wants) -> Result<Ff, String> {
        static QUIET: Once = Once::new();
        QUIET.call_once(|| ariadne_ff_quiet());
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let s = Setup {
            name: name.as_ptr(),
            extra: w.extra.as_ptr(),
            extra_len: int(w.extra.len()),
            width: int(w.width),
            height: int(w.height),
            channels: int(w.channels.max(1)),
            rate: int(w.rate),
            block: int(w.block),
            bits: 16,
            threads: int(threads),
            tag: 0,
        };
        // SAFETY: `s` 和它指着的名字、附加数据在调用期间都在；C 那边只读，并且自己拷贝一份。
        #[allow(unsafe_code)]
        let d = unsafe { ariadne_ff_open(&raw const s) };
        NonNull::new(d).map(Ff).ok_or_else(|| {
            format!(
                "{} decoder: this stream's setup is damaged or unknown",
                name.to_string_lossy()
            )
        })
    }

    /// 送一包进去。空包在 ffmpeg 里是“到头了”的意思，不能送。
    fn send(&mut self, data: &[u8]) -> bool {
        let Ok(size) = i32::try_from(data.len()) else {
            return false;
        };
        // SAFETY: 指针和长度来自同一个切片；C 那边拷贝一份再用。
        #[allow(unsafe_code)]
        let r = unsafe { ariadne_ff_send(self.0.as_ptr(), data.as_ptr(), size) };
        size > 0 && r >= 0
    }

    fn receive(&mut self) -> bool {
        // SAFETY: 指针是活的。
        #[allow(unsafe_code)]
        let r = unsafe { ariadne_ff_receive(self.0.as_ptr()) };
        r != 0
    }

    fn flush(&mut self) {
        // SAFETY: 指针是活的。
        #[allow(unsafe_code)]
        unsafe {
            ariadne_ff_flush(self.0.as_ptr());
        }
    }

    /// 手上这帧画面。
    fn picture(&self, full: bool) -> Option<VideoFrame> {
        let mut p = Picture::default();
        // SAFETY: `p` 是这边的，C 那边只往里填。
        #[allow(unsafe_code)]
        let known = unsafe { ariadne_ff_picture(self.0.as_ptr(), &raw mut p) };
        let chroma = match (p.across, p.down) {
            (1, 1) => Chroma::Yuv420,
            (1, 0) => Chroma::Yuv422,
            (0, 0) => Chroma::Yuv444,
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

    /// 手上这帧声音接在 `out` 后面，返回每个声道几个采样。
    fn sound(&self, channels: u16, out: &mut Vec<f32>) -> Option<usize> {
        // SAFETY: 指针是活的，只读一个数。
        #[allow(unsafe_code)]
        let n = unsafe { ariadne_ff_samples(self.0.as_ptr()) };
        let n = usize::try_from(n).ok()?;
        if self.channels() != channels {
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

struct Video {
    dec: Ff,
    /// 文件说颜色用满整个范围（DNxHD 的流里自己不写）。
    full: bool,
}

pub fn pictures(t: &VideoTrack) -> Result<Box<dyn Pictures>, String> {
    let Some(Codec::Other(c)) = t.codec else {
        return Err("not one of these".into());
    };
    let name = picture_decoder(c).ok_or("not one of these")?;
    let extra = if name == c"dnxhd" {
        &[][..]
    } else {
        crate::real::video_setup(&t.config)
    };
    let dec = Ff::open(
        name,
        &Wants {
            extra,
            width: t.width,
            height: t.height,
            ..Wants::default()
        },
    )?;
    Ok(Box::new(Video {
        dec,
        full: t.colour.is_some_and(|c| c.full_range),
    }))
}

impl Pictures for Video {
    fn decode(&mut self, data: &[u8]) -> Result<Option<VideoFrame>, DecodeError> {
        if !self.dec.send(data) {
            specular_log::debug!(target: specular_log::DECODE, "video: damaged frame");
        }
        let mut got = None;
        while self.dec.receive() {
            got = self.dec.picture(self.full);
        }
        Ok(got)
    }

    fn reset(&mut self) {
        self.dec.flush();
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
    let dec = match Ff::open(
        name,
        &Wants {
            extra,
            channels: t.channels,
            rate: t.sample_rate,
            block,
            ..Wants::default()
        },
    ) {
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
