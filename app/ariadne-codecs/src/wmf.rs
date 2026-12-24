//! 借 Windows 自带的解码器（Media Foundation）：WMV 7/8、微软 MPEG-4 v1–v3、各种 WMA。

#![allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "一次加锁、抄写、解锁拆成三块反而看不出是一回事"
)]

use std::ptr;
use std::sync::OnceLock;

use specular_decode::DecodeError;
use specular_hwdec::video::{Chroma, Signal, VideoFrame};
use specular_video::foreign::{Opened, Pictures, Sounds};
use specular_video::mp4::{AudioTrack, Codec, VideoTrack};
use windows::Win32::Media::Audio::WAVEFORMATEX;
use windows::Win32::Media::MediaFoundation::{
    CMpeg4DecMediaObject, CMpeg43DecMediaObject, CWMADecMediaObject, CWMSPDecMediaObject,
    CWMVDecMediaObject, IMFMediaType, IMFSample, IMFTransform, MF_E_NOTACCEPTING,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_ALL_SAMPLES_INDEPENDENT,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_CHANNEL_MASK, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_MT_USER_DATA, MF_VERSION,
    MFAudioFormat_Float, MFAudioFormat_PCM, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFInitMediaTypeFromWaveFormatEx, MFMediaType_Audio, MFMediaType_Video,
    MFSTARTUP_FULL, MFSampleExtension_CleanPoint, MFStartup, MFT_MESSAGE_COMMAND_DRAIN,
    MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
    MFVideoFormat_I420, MFVideoFormat_IYUV, MFVideoFormat_NV12, MFVideoFormat_YUY2,
    MFVideoFormat_YV12, MFVideoInterlace_Progressive,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage};
use windows::core::GUID;

type Result<T, E = String> = std::result::Result<T, E>;

fn text(e: windows::core::Error) -> String {
    let m = e.message();
    if m.is_empty() {
        format!("{:#010x}", e.code().0)
    } else {
        m
    }
}

/// 整个程序只启动一次，不关。
fn start() -> Result<()> {
    static DONE: OnceLock<Result<()>> = OnceLock::new();
    DONE.get_or_init(|| {
        // SAFETY: 没有指针参数。前一句让没有自己声明过的线程都能用这些对象，一直留着不收回。
        #[allow(unsafe_code)]
        unsafe {
            CoIncrementMTAUsage().map_err(text)?;
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(text)
        }
    })
    .clone()
}

/// 一个解码器。
struct Mft {
    t: IMFTransform,
    /// 输出要多大的缓冲；0 表示它自己准备。
    room: u32,
    fed: i64,
}

// SAFETY: 对象是在多线程套间里建的（见 `Mft::new`），这几个解码器都允许换线程调用；
// `&mut self` 保证同一时刻只有一个线程在用。
#[allow(unsafe_code)]
unsafe impl Send for Mft {}

impl Mft {
    fn new(clsid: GUID) -> Result<Mft> {
        start()?;
        // 建在专门的线程上：界面线程是单线程套间，在那里建的对象不能拿到别的线程用。
        let made = specular_thread::spawn("codec-open", move || {
            // SAFETY: 只有传值的参数；返回的指针由 `windows` 库管着。
            #[allow(unsafe_code)]
            let t = unsafe { CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER) };
            t.map(|t| Mft { t, room: 0, fed: 0 }).map_err(text)
        });
        made.join().map_err(|_| "decoder failed to open")?
    }

    /// 说明送进去的是什么。
    fn give(&mut self, input: &IMFMediaType) -> Result<()> {
        // SAFETY: `input` 是有效的类型对象，调用期间一直借着。
        #[allow(unsafe_code)]
        unsafe { self.t.SetInputType(0, input, 0) }.map_err(text)
    }

    /// 从它肯给的输出里挑一种；返回挑中的那种。
    fn choose(&mut self, rank: impl Fn(&IMFMediaType) -> Option<i64>) -> Result<IMFMediaType> {
        let mut best: Option<(i64, IMFMediaType)> = None;
        for i in 0.. {
            // SAFETY: 只有传值的参数。
            #[allow(unsafe_code)]
            let Ok(t) = (unsafe { self.t.GetOutputAvailableType(0, i) }) else {
                break;
            };
            if let Some(r) = rank(&t)
                && best.as_ref().is_none_or(|(b, _)| r > *b)
            {
                best = Some((r, t));
            }
        }
        let (_, t) = best.ok_or("no usable output format")?;
        self.want(&t)?;
        Ok(t)
    }

    /// 定下输出。
    fn want(&mut self, t: &IMFMediaType) -> Result<()> {
        // SAFETY: `t` 是有效的类型对象，调用期间一直借着。
        #[allow(unsafe_code)]
        let info = unsafe {
            self.t.SetOutputType(0, t, 0).map_err(text)?;
            self.t.GetOutputStreamInfo(0).map_err(text)?
        };
        let own = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
        self.room = if own { 0 } else { info.cbSize.max(1) };
        Ok(())
    }

    fn tell(&self, m: windows::Win32::Media::MediaFoundation::MFT_MESSAGE_TYPE) {
        // SAFETY: 这几种消息的参数都是 0，不带指针。
        #[allow(unsafe_code)]
        let _ = unsafe { self.t.ProcessMessage(m, 0) };
    }

    fn begin(&self) {
        self.tell(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING);
        self.tell(MFT_MESSAGE_NOTIFY_START_OF_STREAM);
    }

    /// 送一段进去；`false` 表示它要先把做好的交出来。
    fn feed(&mut self, data: &[u8], step: i64) -> Result<bool> {
        let s = sample(data.len() as u32)?;
        // SAFETY: 缓冲是刚按 `data.len()` 要来的，锁住期间写进去的不超过它的容量；
        // 解锁以后不再用那个指针。
        #[allow(unsafe_code)]
        unsafe {
            let b = s.GetBufferByIndex(0).map_err(text)?;
            let (mut p, mut cap) = (ptr::null_mut(), 0);
            b.Lock(&mut p, Some(&mut cap), None).map_err(text)?;
            let n = data.len().min(cap as usize);
            ptr::copy_nonoverlapping(data.as_ptr(), p, n);
            b.Unlock().map_err(text)?;
            b.SetCurrentLength(n as u32).map_err(text)?;
            s.SetSampleTime(self.fed * step).map_err(text)?;
            s.SetSampleDuration(step).map_err(text)?;
            let _ = s.SetUINT32(&MFSampleExtension_CleanPoint, u32::from(self.fed == 0));
            match self.t.ProcessInput(0, &s, 0) {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_NOTACCEPTING => return Ok(false),
                Err(e) => return Err(text(e)),
            }
        }
        self.fed += 1;
        Ok(true)
    }

    /// 取一段做好的，交给 `f`；`Ok(false)` 表示没有了。`again` 在输出格式变了的时候重新挑。
    fn take(
        &mut self,
        f: &mut dyn FnMut(&[u8]),
        again: &mut dyn FnMut(&mut Mft) -> Result<()>,
    ) -> Result<bool> {
        for _ in 0..4 {
            let into = if self.room > 0 {
                Some(sample(self.room)?)
            } else {
                None
            };
            let mut slot = [MFT_OUTPUT_DATA_BUFFER {
                pSample: std::mem::ManuallyDrop::new(into),
                ..Default::default()
            }];
            let mut status = 0;
            // SAFETY: `slot` 和 `status` 是本地变量，调用期间有效。
            #[allow(unsafe_code)]
            let r = unsafe { self.t.ProcessOutput(0, &mut slot, &mut status) };
            let [slot] = slot;
            let got = std::mem::ManuallyDrop::into_inner(slot.pSample);
            drop(std::mem::ManuallyDrop::into_inner(slot.pEvents));
            match r {
                Ok(()) => {
                    let Some(s) = got else { return Ok(false) };
                    // SAFETY: 锁住期间 `p` 指着 `n` 个已经写好的字节，用完才解锁。
                    #[allow(unsafe_code)]
                    unsafe {
                        let b = s.ConvertToContiguousBuffer().map_err(text)?;
                        let (mut p, mut n) = (ptr::null_mut(), 0);
                        b.Lock(&mut p, None, Some(&mut n)).map_err(text)?;
                        if !p.is_null() && n > 0 {
                            f(std::slice::from_raw_parts(p, n as usize));
                        }
                        b.Unlock().map_err(text)?;
                    }
                    return Ok(true);
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(false),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => again(self)?,
                Err(e) => return Err(text(e)),
            }
        }
        Err("the output format keeps changing".into())
    }

    fn flush(&mut self) {
        self.tell(MFT_MESSAGE_COMMAND_FLUSH);
        self.fed = 0;
    }
}

/// 带一个 `n` 字节缓冲的空样本。
fn sample(n: u32) -> Result<IMFSample> {
    // SAFETY: 只有传值的参数和有效的对象。
    #[allow(unsafe_code)]
    unsafe {
        let s = MFCreateSample().map_err(text)?;
        let b = MFCreateMemoryBuffer(n.max(1)).map_err(text)?;
        s.AddBuffer(&b).map_err(text)?;
        Ok(s)
    }
}

fn number(t: &IMFMediaType, key: &GUID) -> Option<u32> {
    // SAFETY: 两个参数都是有效的引用。
    #[allow(unsafe_code)]
    unsafe { t.GetUINT32(key) }.ok()
}

fn subtype(t: &IMFMediaType) -> Option<GUID> {
    // SAFETY: 参数是有效的引用。
    #[allow(unsafe_code)]
    unsafe { t.GetGUID(&MF_MT_SUBTYPE) }.ok()
}

fn fourcc(c: [u8; 4]) -> GUID {
    GUID::from_values(
        u32::from_le_bytes(c),
        0,
        0x10,
        [0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71],
    )
}

/// 解码器给的像素排法。
#[derive(Clone, Copy, PartialEq)]
enum Lay {
    /// 亮度后面依次是蓝、红。
    I420,
    /// 依次是红、蓝。
    Yv12,
    /// 蓝红交错。
    Nv12,
    /// 亮、蓝、亮、红，每行都有颜色。
    Yuy2,
}

fn lay(t: &IMFMediaType) -> Option<Lay> {
    let s = subtype(t)?;
    [
        (MFVideoFormat_I420, Lay::I420),
        (MFVideoFormat_IYUV, Lay::I420),
        (MFVideoFormat_YV12, Lay::Yv12),
        (MFVideoFormat_NV12, Lay::Nv12),
        (MFVideoFormat_YUY2, Lay::Yuy2),
    ]
    .into_iter()
    .find_map(|(g, l)| (g == s).then_some(l))
}

pub struct Video {
    m: Mft,
    width: usize,
    height: usize,
    how: How,
}

/// 一帧在缓冲里怎么放。
#[derive(Clone, Copy)]
struct How {
    lay: Lay,
    /// 一行亮度占几个字节。
    stride: usize,
    rows: usize,
}

impl Video {
    pub fn new(t: &VideoTrack) -> Result<Video> {
        let Some(Codec::Other(cc)) = t.codec else {
            return Err("unknown coding".into());
        };
        let clsid = match &cc {
            b"WMV1" | b"WMV2" => CWMVDecMediaObject,
            b"MP43" => CMpeg43DecMediaObject,
            _ => CMpeg4DecMediaObject,
        };
        let (width, height) = (t.width as usize, t.height as usize);
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(format!("{width}×{height}"));
        }
        let mut m = Mft::new(clsid)?;
        let pair = |a: u32, b: u32| u64::from(a) << 32 | u64::from(b);
        // SAFETY: 键和值都是有效的引用，`config` 调用期间一直在。
        #[allow(unsafe_code)]
        let input = unsafe {
            let i = MFCreateMediaType().map_err(text)?;
            i.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .and_then(|()| i.SetGUID(&MF_MT_SUBTYPE, &fourcc(cc)))
                .and_then(|()| i.SetUINT64(&MF_MT_FRAME_SIZE, pair(t.width, t.height)))
                .and_then(|()| i.SetUINT64(&MF_MT_FRAME_RATE, pair(25, 1)))
                .and_then(|()| i.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1)))
                .and_then(|()| {
                    i.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                })
                .map_err(text)?;
            if !t.config.is_empty() {
                i.SetBlob(&MF_MT_USER_DATA, &t.config).map_err(text)?;
            }
            i
        };
        m.give(&input)?;
        let out = m.choose(rank)?;
        let how = how(&out, width, height)?;
        m.begin();
        Ok(Video {
            m,
            width,
            height,
            how,
        })
    }
}

/// 分成三块的最省事。
fn rank(t: &IMFMediaType) -> Option<i64> {
    Some(match lay(t)? {
        Lay::I420 => 3,
        Lay::Yv12 => 2,
        Lay::Nv12 => 1,
        Lay::Yuy2 => 0,
    })
}

fn how(t: &IMFMediaType, width: usize, height: usize) -> Result<How> {
    // SAFETY: 参数是有效的引用。
    #[allow(unsafe_code)]
    let size = unsafe { t.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or(0);
    let (w, h) = ((size >> 32) as usize, (size & 0xFFFF_FFFF) as usize);
    let stride = number(t, &MF_MT_DEFAULT_STRIDE).map_or(0, |s| (s as i32).unsigned_abs() as usize);
    Ok(How {
        lay: lay(t).ok_or("unknown pixel format")?,
        stride: stride.max(w.max(width) * if lay(t) == Some(Lay::Yuy2) { 2 } else { 1 }),
        rows: h.max(height),
    })
}

impl How {
    /// 把缓冲里的一帧拆成三块平面。
    fn split(self, b: &[u8], width: usize, height: usize) -> Option<[Vec<u8>; 3]> {
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        let crows = self.rows.div_ceil(2);
        let rows = |b: &[u8], stride: usize, w: usize, h: usize| -> Option<Vec<u8>> {
            let mut v = Vec::with_capacity(w * h);
            for y in 0..h {
                v.extend_from_slice(b.get(y * stride..y * stride + w)?);
            }
            Some(v)
        };
        if self.lay == Lay::Yuy2 {
            let mut p = [
                Vec::with_capacity(width * height),
                Vec::with_capacity(cw * height),
                Vec::with_capacity(cw * height),
            ];
            for y in 0..height {
                let row = b.get(y * self.stride..y * self.stride + cw * 4)?;
                for q in row.chunks_exact(4) {
                    p[0].extend_from_slice(&[q[0], q[2]]);
                    p[1].push(q[1]);
                    p[2].push(q[3]);
                }
                p[0].truncate((y + 1) * width);
            }
            return Some(p);
        }
        let y = rows(b, self.stride, width, height)?;
        let c = b.get(self.stride * self.rows..)?;
        if self.lay == Lay::Nv12 {
            let uv = rows(c, self.stride, cw * 2, ch)?;
            let (u, v) = uv.chunks_exact(2).map(|p| (p[0], p[1])).unzip();
            return Some([y, u, v]);
        }
        let cs = self.stride.div_ceil(2);
        let first = rows(c, cs, cw, ch)?;
        let second = rows(c.get(cs * crows..)?, cs, cw, ch)?;
        Some(match self.lay {
            Lay::Yv12 => [y, second, first],
            _ => [y, first, second],
        })
    }
}

impl Pictures for Video {
    fn decode(&mut self, data: &[u8]) -> Result<Option<VideoFrame>, DecodeError> {
        let (w, h) = (self.width, self.height);
        let mut planes = None;
        // 空的包表示这一帧和上一帧一样。
        if data.is_empty() {
            return Ok(None);
        }
        for _ in 0..2 {
            let fed = match self.m.feed(data, 400_000) {
                Ok(f) => f,
                Err(e) => {
                    specular_log::debug!(target: specular_log::DECODE, "video: damaged frame: {e}");
                    return Ok(None);
                }
            };
            loop {
                let how = &mut self.how;
                let now = *how;
                let r = self.m.take(
                    &mut |b| planes = now.split(b, w, h).or(planes.take()),
                    &mut |m| {
                        *how = self::how(&m.choose(rank)?, w, h)?;
                        Ok(())
                    },
                );
                match r {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(e) => {
                        specular_log::debug!(target: specular_log::DECODE, "video: frame lost: {e}");
                        break;
                    }
                }
            }
            if fed {
                break;
            }
        }
        Ok(planes.map(|planes| VideoFrame {
            width: w as u32,
            height: h as u32,
            bit_depth: 8,
            chroma: if self.how.lay == Lay::Yuy2 {
                Chroma::Yuv422
            } else {
                Chroma::Yuv420
            },
            planes,
            signal: Some(Signal {
                full_range: false,
                primaries: None,
                transfer: None,
                matrix: Some(6),
            }),
        }))
    }

    fn reset(&mut self) {
        self.m.flush();
    }
}

/// 解出来的声音是什么样的数字。
#[derive(Clone, Copy, PartialEq)]
enum Pcm {
    Float,
    Int(u32),
}

struct Wma {
    m: Mft,
    pcm: Pcm,
    channels: u32,
    /// 一包的长度，送进去的必须是它的整数倍。
    block: usize,
    /// 它压着最后一帧不放，声音总是晚这么多。
    lag: u64,
}

fn pcm(t: &IMFMediaType) -> Option<Pcm> {
    let s = subtype(t)?;
    let bits = number(t, &MF_MT_AUDIO_BITS_PER_SAMPLE)?;
    if s == MFAudioFormat_Float && bits == 32 {
        Some(Pcm::Float)
    } else if s == MFAudioFormat_PCM && matches!(bits, 16 | 24 | 32) {
        Some(Pcm::Int(bits))
    } else {
        None
    }
}

/// 优先要文件原来的声道数，再要精度高的。
fn heard(t: &IMFMediaType, channels: u32) -> Option<i64> {
    let depth = match pcm(t)? {
        Pcm::Float => 40,
        Pcm::Int(b) => i64::from(b),
    };
    let ch = number(t, &MF_MT_AUDIO_NUM_CHANNELS)?;
    Some(if ch == channels { 1000 } else { 0 } + depth)
}

/// 声道的位置：WMA Pro 和无损写在附加数据里，没写就按常见的排法。
fn mask(f: &[u8], channels: u32) -> u32 {
    f.get(20..24)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .filter(|m| m.count_ones() == channels)
        .unwrap_or(match channels {
            3 => 0x7,
            4 => 0x33,
            5 => 0x37,
            6 => 0x3F,
            7 => 0x13F,
            _ => 0x63F,
        })
}

/// 浮点采样的格式，写全。
fn floats(channels: u32, rate: u32, mask: u32) -> Result<IMFMediaType> {
    // SAFETY: 键和值都是有效的引用。
    #[allow(unsafe_code)]
    unsafe {
        let o = MFCreateMediaType().map_err(text)?;
        o.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .and_then(|()| o.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float))
            .map_err(text)?;
        for (k, v) in [
            (MF_MT_AUDIO_NUM_CHANNELS, channels),
            (MF_MT_AUDIO_SAMPLES_PER_SECOND, rate),
            (MF_MT_AUDIO_BITS_PER_SAMPLE, 32),
            (MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 4),
            (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, channels * 4 * rate),
            (MF_MT_AUDIO_CHANNEL_MASK, mask),
            (MF_MT_ALL_SAMPLES_INDEPENDENT, 1),
        ] {
            o.SetUINT32(&k, v).map_err(text)?;
        }
        Ok(o)
    }
}

pub fn sound(t: &AudioTrack) -> Result<Opened> {
    let f = &t.extra.head;
    let tag = f
        .get(..2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or("no format header")?;
    let extra = f
        .get(16..18)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let size = size_of::<WAVEFORMATEX>() + usize::from(extra);
    if f.len() < size {
        return Err("format header cut short".into());
    }
    let clsid = if tag == 0x0A {
        CWMSPDecMediaObject
    } else {
        CWMADecMediaObject
    };
    let mut m = Mft::new(clsid)?;
    // SAFETY: `f` 至少有 `size` 个字节：一个不要求对齐的 WAVEFORMATEX 和它说的附加数据。
    #[allow(unsafe_code)]
    let input = unsafe {
        let i = MFCreateMediaType().map_err(text)?;
        MFInitMediaTypeFromWaveFormatEx(&i, f.as_ptr().cast::<WAVEFORMATEX>(), size as u32)
            .map_err(text)?;
        i
    };
    m.give(&input)?;
    let want = u32::from(t.channels);
    let out = match m.choose(|t| heard(t, want)) {
        // 环绕声它不列出来，要连声道的位置一起说清楚才给。
        Err(_) if want > 2 => {
            let o = floats(want, t.sample_rate, mask(f, want))?;
            m.want(&o)?;
            o
        }
        r => r?,
    };
    let pcm = pcm(&out).ok_or("unknown sample format")?;
    let channels = number(&out, &MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2).max(1);
    let rate = number(&out, &MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(t.sample_rate);
    let block = f
        .get(12..14)
        .map_or(1, |b| u16::from_le_bytes([b[0], b[1]]));
    m.begin();
    let w = Wma {
        m,
        pcm,
        channels,
        block: usize::from(block).max(1),
        lag: lag(tag, rate, f.get(18..).unwrap_or_default()),
    };
    Ok((Box::new(w), channels as u16, rate))
}

/// 解码器压着最后一帧不放，包上标的时间没算这个，就要补上一帧的长度。
/// v1、v2 用了比特池的（微软自己的编码器），标的时间已经算进去了。
fn lag(tag: u16, rate: u32, extra: &[u8]) -> u64 {
    let word = |at: usize| {
        extra
            .get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let frame = match rate {
        0..=16_000 => 512,
        16_001..=22_050 => 1024,
        22_051..=32_000 if tag == 0x160 => 1024,
        22_051..=48_000 => 2048,
        48_001..=96_000 => 4096,
        _ => 8192,
    };
    match tag {
        // 语音编码三小帧一组。
        0x0A => 480,
        0x160 if word(2).is_some_and(|f| f & 2 == 0) => frame,
        0x161 if word(4).is_some_and(|f| f & 2 == 0) => frame,
        // Pro 和无损的帧长还能再调。
        0x162 | 0x163 => match word(14).unwrap_or(0) >> 1 & 3 {
            0 => frame,
            1 => frame * 2,
            2 => frame / 2,
            _ => frame / 4,
        },
        _ => 0,
    }
}

impl Wma {
    fn drain(&mut self, out: &mut Vec<f32>) -> Result<()> {
        let pcm = self.pcm;
        let want = self.channels;
        while self.m.take(
            &mut |b| match pcm {
                Pcm::Float => out.extend(
                    b.chunks_exact(4)
                        .map(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]])),
                ),
                Pcm::Int(16) => out.extend(
                    b.chunks_exact(2)
                        .map(|s| f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0),
                ),
                Pcm::Int(24) => out.extend(b.chunks_exact(3).map(|s| {
                    (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0
                })),
                Pcm::Int(_) => out.extend(b.chunks_exact(4).map(|s| {
                    i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0
                })),
            },
            &mut |m| m.choose(|t| heard(t, want)).map(drop),
        )? {}
        Ok(())
    }
}

impl Sounds for Wma {
    fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) -> Result<()> {
        let whole = data.len() - data.len() % self.block;
        if whole == 0 {
            return Ok(());
        }
        if !self.m.feed(&data[..whole], 1_000_000)? {
            self.drain(out)?;
            self.m.feed(&data[..whole], 1_000_000)?;
        }
        self.drain(out)
    }

    fn flush(&mut self, out: &mut Vec<f32>) {
        self.m.tell(MFT_MESSAGE_COMMAND_DRAIN);
        let _ = self.drain(out);
    }

    fn reset(&mut self) {
        self.m.flush();
    }

    /// 一包的开头可能是上一包最后一帧剩下的，相邻两帧还要叠在一起。
    fn preroll(&self) -> usize {
        2
    }

    fn lag(&self) -> u64 {
        self.lag
    }
}
