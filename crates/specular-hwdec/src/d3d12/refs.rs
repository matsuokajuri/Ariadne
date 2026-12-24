//! AV1 and VP9 on D3D12: codecs whose frames name their references among eight slots and are
//! output in decoding order. The headers are read by [`crate::av1`] and `specular_vp9::hw`;
//! this keeps the device's textures for the slots.
//!
//! Up to [`IN_FLIGHT`] pictures are on their way at once: while the GPU decodes one, the one
//! before it is read back. The decoder and the copy engine take turns (each waits for the
//! other's fence value), so a texture is never copied from while it is a reference.
//!
//! The size and format come from the stream itself (the AV1 sequence header, a VP9 keyframe),
//! so the decoder and its textures are made when those arrive. A stream the device can't take
//! (4:4:4, 12 bits, layers, references of a size that does not fit) is refused then, and
//! decodes in software.

use std::collections::VecDeque;
use std::time::Duration;

use specular_vp9::{ColorSpace, hw};
use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_FLAG_NONE, ID3D12Device};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_FORMAT_P010};
use windows::Win32::Media::MediaFoundation::{
    D3D12_VIDEO_DECODE_PROFILE_AV1_PROFILE0, D3D12_VIDEO_DECODE_PROFILE_VP9,
    D3D12_VIDEO_DECODE_PROFILE_VP9_10BIT_PROFILE2, ID3D12VideoDevice,
};
use windows::core::GUID;

use super::dxva::Blob;
use super::{
    Engine, Mode, Scratch, Textures, converting, copy_out, decode_frame, dxva_vpx, map_planes,
    open_adapter, probe_profile, texture_desc,
};
use crate::Error;
use crate::av1;
use crate::video::{Chroma, Signal, VideoCodec, VideoFrame};

/// The longest a single picture may take before the device is considered wedged.
const TIMEOUT: Duration = Duration::from_secs(2);
/// Pictures submitted and not read back yet, at most.
const IN_FLIGHT: usize = 3;
/// Reference slots of either codec.
const SLOTS: usize = 8;
/// Texture sizes are multiples of this (the largest superblock).
const ALIGN: u32 = 128;
/// The smallest width and height of pictures given to the device (NVIDIA's documented
/// minimum for both codecs; a smaller one may remove the device).
const MIN: u32 = 128;

enum Headers {
    Av1(Box<av1::Stream>, Option<Box<av1::Sequence>>),
    Vp9(Box<hw::Headers>),
}

/// How a picture is shown.
#[derive(Clone, Copy)]
struct Look {
    size: (u32, u32),
    signal: Signal,
    /// Without colour: the chroma planes say nothing.
    mono: bool,
}

/// The decoder and textures for one size and format.
struct Session {
    engine: Engine,
    mode: Mode,
    ten_bit: bool,
    /// The textures' size.
    size: (u32, u32),
    /// References, the picture being decoded and those being read back, each with the
    /// picture it holds.
    textures: Vec<(Textures, Option<Look>)>,
    /// One per picture in flight, with the fence value its last work ends with.
    scratches: Vec<(Scratch, u64)>,
    /// The texture of each reference slot.
    refs: [Option<u8>; SLOTS],
    /// Pictures submitted to be shown, in decoding order.
    pending: VecDeque<Pending>,
}

/// A picture on its way back.
struct Pending {
    tag: i64,
    texture: u8,
    scratch: usize,
    done: u64,
    look: Look,
}

pub struct D3dRefs {
    device: ID3D12Device,
    video: ID3D12VideoDevice,
    headers: Headers,
    session: Option<Session>,
    ready: VecDeque<(i64, VideoFrame)>,
    status: u32,
}

/// What a [`Session`] is made for.
struct Format {
    profile: GUID,
    size: (u32, u32),
    ten_bit: bool,
    /// The decoder adds film grain to the output, which the references must not have.
    grain: bool,
    name: &'static str,
}

/// One frame for the device.
struct Job<'a> {
    current: u8,
    reads: Vec<u8>,
    params: &'a mut dyn Blob,
    controls: &'a mut dyn Blob,
    bitstream: &'a [u8],
    /// The slots it fills.
    refresh: u8,
    look: Look,
    /// The tag it is shown with, if it is.
    show: Option<i64>,
}

fn no_session() -> Error {
    Error::Malformed("a picture before the first keyframe".into())
}

impl Session {
    fn open(device: &ID3D12Device, video: &ID3D12VideoDevice, f: &Format) -> Result<Self, Error> {
        let refuse = |s: String| Err(Error::Unsupported(format!("{}: {s}", f.name)));
        let format = if f.ten_bit {
            DXGI_FORMAT_P010
        } else {
            DXGI_FORMAT_NV12
        };
        let (w, h) = f.size;
        let Some((mut mode, max_w, max_h)) = probe_profile(video, f.profile, format, f.ten_bit)
        else {
            return refuse("no decoder".into());
        };
        if w.min(h) < MIN || w > max_w || h > max_h {
            return refuse(format!("{w}×{h} pictures"));
        }
        if f.grain && !mode.ref_only {
            mode = match converting(video, f.profile, format, f.ten_bit) {
                Some(m) => m,
                None => return refuse("film grain".into()),
            };
        }
        let (tw, th) = (w.next_multiple_of(ALIGN), h.next_multiple_of(ALIGN));
        let n = SLOTS + 1 + IN_FLIGHT;
        let engine = Engine::new(device, video, f.profile, format, tw, th, n as u32)?;
        let textures = (0..n)
            .map(|_| Ok((Textures::new(device, tw, th, format, mode.ref_only)?, None)))
            .collect::<Result<Vec<_>, Error>>()?;
        let desc = texture_desc(tw, th, format, D3D12_RESOURCE_FLAG_NONE);
        let scratches = (0..IN_FLIGHT)
            .map(|_| Ok((Scratch::new(device, &desc)?, 0)))
            .collect::<Result<Vec<_>, Error>>()?;
        Ok(Session {
            engine,
            mode,
            ten_bit: f.ten_bit,
            size: (tw, th),
            textures,
            scratches,
            refs: [None; SLOTS],
            pending: VecDeque::new(),
        })
    }

    /// A texture no reference slot and no picture on its way back uses.
    fn free_texture(&self) -> Result<u8, Error> {
        (0..self.textures.len() as u8)
            .find(|&t| {
                !self.refs.contains(&Some(t)) && !self.pending.iter().any(|p| p.texture == t)
            })
            .ok_or_else(|| Error::Hardware("no free picture".into()))
    }

    /// A scratch the device is done with and nothing waits to be read from. The oldest
    /// picture on its way is read back into `ready` when all are taken.
    fn free_scratch(&mut self, ready: &mut VecDeque<(i64, VideoFrame)>) -> Result<usize, Error> {
        if self.pending.len() == self.scratches.len() {
            self.read_back(ready)?;
        }
        let i = (0..self.scratches.len())
            .filter(|&i| !self.pending.iter().any(|p| p.scratch == i))
            .min_by_key(|&i| self.scratches[i].1)
            .ok_or_else(|| Error::Hardware("no free buffer".into()))?;
        self.wait(self.scratches[i].1)?;
        Ok(i)
    }

    fn wait(&self, value: u64) -> Result<(), Error> {
        self.engine.wait(value, TIMEOUT).inspect_err(|e| {
            if e.to_string().contains("timed out") {
                crate::heic::mark_wedged();
            }
        })
    }

    /// Submits `job` through scratch `at`.
    fn submit(&mut self, device: &ID3D12Device, at: usize, job: Job) -> Result<(), Error> {
        let reads: Vec<usize> = {
            let mut r: Vec<usize> = job.reads.iter().map(|&t| usize::from(t)).collect();
            r.sort_unstable();
            r.dedup();
            r
        };
        let (scratch, done) = &mut self.scratches[at];
        self.engine.decode_after_last()?;
        let list: Vec<&Textures> = self.textures.iter().map(|t| &t.0).collect();
        *done = decode_frame(
            &mut self.engine,
            scratch,
            device,
            self.mode,
            &list,
            usize::from(job.current),
            &reads,
            job.params,
            None,
            job.bitstream,
            job.controls,
        )?;
        self.textures[usize::from(job.current)].1 = Some(job.look);
        for (i, r) in self.refs.iter_mut().enumerate() {
            if (job.refresh >> i) & 1 == 1 {
                *r = Some(job.current);
            }
        }
        if let Some(tag) = job.show {
            self.copy(at, job.current, tag)?;
        }
        Ok(())
    }

    /// Sends the picture of `texture` on its way back through scratch `at`.
    fn copy(&mut self, at: usize, texture: u8, tag: i64) -> Result<(), Error> {
        let (tex, look) = &self.textures[usize::from(texture)];
        let look = look.ok_or_else(no_session)?;
        let (scratch, done) = &mut self.scratches[at];
        let after = self.engine.last();
        *done = copy_out(&mut self.engine, scratch, &tex.texture, after)?;
        self.pending.push_back(Pending {
            tag,
            texture,
            scratch: at,
            done: *done,
            look,
        });
        Ok(())
    }

    /// Reads the oldest picture on its way back into `ready`.
    fn read_back(&mut self, ready: &mut VecDeque<(i64, VideoFrame)>) -> Result<(), Error> {
        let Some(p) = self.pending.pop_front() else {
            return Ok(());
        };
        self.wait(p.done)?;
        let (w, h) = p.look.size;
        let mut f = map_planes(
            &self.engine,
            &self.scratches[p.scratch].0,
            p.done,
            TIMEOUT,
            self.ten_bit,
            (0, 0, w, h),
        )?;
        if p.look.mono {
            for c in &mut f.planes[1..] {
                if self.ten_bit {
                    c.as_chunks_mut::<2>().0.fill(512u16.to_le_bytes());
                } else {
                    c.fill(128);
                }
            }
        }
        ready.push_back((
            p.tag,
            VideoFrame {
                width: f.width,
                height: f.height,
                bit_depth: f.bit_depth,
                chroma: Chroma::Yuv420,
                planes: f.planes,
                signal: Some(p.look.signal),
            },
        ));
        Ok(())
    }
}

impl D3dRefs {
    pub fn open(codec: VideoCodec) -> Result<D3dRefs, Error> {
        let headers = match codec {
            VideoCodec::Av1 => Headers::Av1(Box::default(), None),
            _ => Headers::Vp9(Box::default()),
        };
        let (device, video, _) = open_adapter().map_err(Error::Hardware)?;
        Ok(D3dRefs {
            device,
            video,
            headers,
            session: None,
            ready: VecDeque::new(),
            status: 1,
        })
    }

    /// Forgets the reference pictures and the pictures not handed out yet: the next sample
    /// must be a sync sample.
    pub fn reset(&mut self) {
        match &mut self.headers {
            Headers::Av1(stream, _) => stream.reset(),
            Headers::Vp9(h) => h.reset(),
        }
        self.ready.clear();
        if let Some(s) = &mut self.session {
            s.pending.clear();
            s.refs = [None; SLOTS];
        }
    }

    /// The end of the stream: every picture on its way is read back.
    pub fn flush(&mut self) {
        if let Some(s) = &mut self.session {
            while !s.pending.is_empty() {
                if s.read_back(&mut self.ready).is_err() {
                    s.pending.clear();
                }
            }
        }
    }

    /// The next picture to show, with its sample's tag (decoding order).
    pub fn next_output(&mut self) -> Option<(i64, VideoFrame)> {
        self.ready.pop_front()
    }

    /// Decodes one sample (in decode order); its picture, if `show`, comes out of
    /// [`Self::next_output`] tagged with `tag`, at the latest after [`IN_FLIGHT`] more.
    pub fn decode(&mut self, sample: &[u8], tag: i64, show: bool) -> Result<(), Error> {
        let tag = show.then_some(tag);
        if matches!(self.headers, Headers::Av1(..)) {
            self.decode_av1(sample, tag)?;
        } else {
            self.decode_vp9(sample, tag)?;
        }
        // What is done already need not wait for the next sample.
        if let Some(s) = &mut self.session {
            while s.pending.front().is_some_and(|p| s.engine.reached(p.done)) {
                s.read_back(&mut self.ready)?;
            }
        }
        Ok(())
    }

    /// A decoder for `f`, once the pictures of the one before are read back.
    fn start(&mut self, f: &Format) -> Result<(), Error> {
        self.flush();
        self.session = None;
        self.session = Some(Session::open(&self.device, &self.video, f)?);
        Ok(())
    }

    fn decode_av1(&mut self, sample: &[u8], tag: Option<i64>) -> Result<(), Error> {
        let Headers::Av1(stream, _) = &mut self.headers else {
            return Ok(());
        };
        for step in stream.read(sample)? {
            if let av1::Step::Sequence(s) = step {
                if s.layered() || s.profile != 0 || s.bit_depth > 10 {
                    return Err(Error::Unsupported(format!(
                        "AV1 profile {}, {} bits{}",
                        s.profile,
                        s.bit_depth,
                        if s.layered() { ", layers" } else { "" }
                    )));
                }
                self.start(&Format {
                    profile: D3D12_VIDEO_DECODE_PROFILE_AV1_PROFILE0,
                    size: (s.max_width, s.max_height),
                    ten_bit: s.bit_depth > 8,
                    grain: s.film_grain,
                    name: "AV1",
                })?;
                if let Headers::Av1(_, seq) = &mut self.headers {
                    *seq = Some(s);
                }
                continue;
            }
            let Headers::Av1(_, Some(seq)) = &self.headers else {
                return Err(no_session());
            };
            let s = self.session.as_mut().ok_or_else(no_session)?;
            match step {
                av1::Step::Show { slot, refresh } => {
                    let t = s.refs[slot].ok_or_else(no_session)?;
                    if refresh {
                        s.refs = [Some(t); SLOTS];
                    }
                    if let Some(tag) = tag {
                        let at = s.free_scratch(&mut self.ready)?;
                        s.copy(at, t, tag)?;
                    }
                }
                av1::Step::Frame(f) => {
                    let h = &f.header;
                    let at = s.free_scratch(&mut self.ready)?;
                    let current = s.free_texture()?;
                    let (buf, mut tiles) = dxva_vpx::bitstream_av1(sample, &f);
                    let job = Job {
                        current,
                        reads: if h.intra() {
                            Vec::new()
                        } else {
                            slots(&s.refs, h.ref_idx.map(usize::from))?
                        },
                        params: &mut dxva_vpx::pic_params_av1(seq, &f, current, &s.refs),
                        controls: &mut tiles,
                        bitstream: &buf,
                        refresh: h.refresh,
                        look: Look {
                            size: (h.width, h.height),
                            signal: Signal {
                                full_range: seq.full_range,
                                primaries: Some(seq.primaries),
                                transfer: Some(seq.transfer),
                                matrix: Some(seq.matrix),
                            },
                            mono: seq.mono,
                        },
                        show: tag.filter(|_| h.show_frame),
                    };
                    s.submit(&self.device, at, job)?;
                }
                av1::Step::Sequence(_) => {}
            }
        }
        Ok(())
    }

    fn decode_vp9(&mut self, sample: &[u8], tag: Option<i64>) -> Result<(), Error> {
        let frames = hw::split(sample);
        // A superframe shows one picture, its last.
        let count = frames.len();
        for (i, data) in frames.into_iter().enumerate() {
            let Headers::Vp9(headers) = &mut self.headers else {
                return Ok(());
            };
            let f = headers.read(data).map_err(|e| match e {
                specular_vp9::Error::Unsupported(m) => Error::Unsupported(m),
                specular_vp9::Error::Malformed(m) => Error::Malformed(m),
            })?;
            let h = &f.header;
            let tag = tag.filter(|_| i + 1 == count);
            if let Some(slot) = h.show_existing {
                let s = self.session.as_mut().ok_or_else(no_session)?;
                let t = s.refs[slot].ok_or_else(no_session)?;
                if let Some(tag) = tag {
                    let at = s.free_scratch(&mut self.ready)?;
                    s.copy(at, t, tag)?;
                }
                continue;
            }
            let c = &h.color;
            let ten_bit = c.bit_depth > 8;
            if c.bit_depth > 10 || !(c.ss_x && c.ss_y) {
                return Err(Error::Unsupported(format!(
                    "VP9 profile {}, {} bits",
                    h.profile, c.bit_depth
                )));
            }
            let fits = self.session.as_ref().is_some_and(|s| {
                s.ten_bit == ten_bit && h.width <= s.size.0 && h.height <= s.size.1
            });
            if !fits {
                if !h.key {
                    return Err(Error::Unsupported("VP9 frames that grow".into()));
                }
                self.start(&Format {
                    profile: if ten_bit {
                        D3D12_VIDEO_DECODE_PROFILE_VP9_10BIT_PROFILE2
                    } else {
                        D3D12_VIDEO_DECODE_PROFILE_VP9
                    },
                    size: (h.width, h.height),
                    ten_bit,
                    grain: false,
                    name: "VP9",
                })?;
            }
            if h.width.min(h.height) < MIN {
                return Err(Error::Unsupported("small VP9 frames".into()));
            }
            let status = self.status;
            self.status = self.status.wrapping_add(1).max(1);
            let s = self.session.as_mut().ok_or_else(no_session)?;
            let at = s.free_scratch(&mut self.ready)?;
            let current = s.free_texture()?;
            let (buf, mut control) = dxva_vpx::bitstream_vp9(data);
            let job = Job {
                current,
                reads: if h.intra {
                    Vec::new()
                } else {
                    slots(&s.refs, h.ref_idx)?
                },
                params: &mut dxva_vpx::pic_params_vp9(&f, current, &s.refs, status),
                controls: &mut control,
                bitstream: &buf,
                refresh: h.refresh_flags,
                look: Look {
                    size: (h.width, h.height),
                    signal: Signal {
                        full_range: c.full_range,
                        primaries: None,
                        transfer: None,
                        matrix: match c.color_space {
                            ColorSpace::Bt601 | ColorSpace::Smpte170 => Some(6),
                            ColorSpace::Bt709 => Some(1),
                            ColorSpace::Smpte240 => Some(7),
                            ColorSpace::Bt2020 => Some(9),
                            _ => None,
                        },
                    },
                    mono: false,
                },
                show: tag.filter(|_| h.show_frame),
            };
            s.submit(&self.device, at, job)?;
        }
        Ok(())
    }
}

/// The textures of the reference slots `idx`.
fn slots<const N: usize>(refs: &[Option<u8>; SLOTS], idx: [usize; N]) -> Result<Vec<u8>, Error> {
    idx.iter()
        .map(|&i| refs[i].ok_or_else(no_session))
        .collect()
}
