//! Compositions kept as finished frames: pictures of what changed since the one before, or
//! H.264 video whose opacity stands beside the colours.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use specular_drawpage::{Image, ImageDecoder};
use specular_h264::{Chroma, Decoder, Options, OutputOrder, split_annexb};

/// Largest frame, pixels.
const MOST: i64 = 1 << 26;
/// Decoded frames kept.
const KEPT: usize = 4;

/// A picture put into a frame.
pub(crate) struct Patch {
    pub x: i64,
    pub y: i64,
    pub data: Vec<u8>,
}

/// What changes with a frame; a key frame begins anew.
pub(crate) struct Shot {
    pub key: bool,
    pub patches: Vec<Patch>,
}

enum Data {
    Pictures(Vec<Shot>, ImageDecoder),
    Video {
        /// Where the opacity begins.
        beside: Option<(usize, usize)>,
        /// Parameter sets.
        sets: Vec<Vec<u8>>,
        /// Key frame, place in the film, data; in the order they are decoded.
        frames: Vec<(bool, u32, Vec<u8>)>,
    },
}

#[derive(Default)]
struct State {
    /// The next frame to decode.
    next: usize,
    canvas: Vec<u8>,
    decoder: Option<Decoder>,
    /// By place in the film.
    done: VecDeque<(u32, Arc<Image>)>,
}

pub(crate) struct Film {
    pub size: (usize, usize),
    rate: f64,
    /// Size and frame rate of the composition.
    shown: ((f64, f64), f64),
    data: Data,
    state: Mutex<State>,
}

impl std::fmt::Debug for Film {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Film({}x{})", self.size.0, self.size.1)
    }
}

impl Film {
    fn new(size: (i64, i64), rate: f64, data: Data) -> Option<Film> {
        let (w, h) = size;
        if w <= 0 || h <= 0 || w.checked_mul(h)? > MOST || rate <= 0.0 {
            return None;
        }
        Some(Film {
            size: (w as usize, h as usize),
            rate,
            shown: ((w as f64, h as f64), rate),
            data,
            state: Mutex::default(),
        })
    }

    pub fn pictures(
        size: (i64, i64),
        rate: f64,
        shots: Vec<Shot>,
        d: ImageDecoder,
    ) -> Option<Film> {
        (!shots.is_empty())
            .then(|| Film::new(size, rate, Data::Pictures(shots, d)))
            .flatten()
    }

    pub fn video(
        size: (i64, i64),
        rate: f64,
        beside: Option<(i64, i64)>,
        sets: Vec<Vec<u8>>,
        frames: Vec<(bool, u32, Vec<u8>)>,
    ) -> Option<Film> {
        if frames.is_empty() {
            return None;
        }
        let beside = match beside {
            Some((x, y)) => Some((usize::try_from(x).ok()?, usize::try_from(y).ok()?))
                .filter(|at| *at != (0, 0)),
            None => None,
        };
        Film::new(
            size,
            rate,
            Data::Video {
                beside,
                sets,
                frames,
            },
        )
    }

    /// Says how large and how fast the composition is.
    pub fn shown(&mut self, size: (f64, f64), rate: f64) {
        if size.0 > 0.0 && size.1 > 0.0 && rate > 0.0 {
            self.shown = (size, rate);
        }
    }

    /// How much larger than its frames the composition is.
    pub fn scale(&self) -> (f64, f64) {
        let (w, h) = self.shown.0;
        (w / self.size.0 as f64, h / self.size.1 as f64)
    }

    fn len(&self) -> usize {
        match &self.data {
            Data::Pictures(s, _) => s.len(),
            Data::Video { frames, .. } => frames.len(),
        }
    }

    /// The picture at frame `t` of the composition.
    pub fn at(&self, t: f64) -> Option<Arc<Image>> {
        let k = (t.round() * self.rate / self.shown.1).round();
        if k < 0.0 {
            return None;
        }
        let k = (k as usize).min(self.len() - 1);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = st.done.iter().find(|p| p.0 as usize == k) {
            return Some(p.1.clone());
        }
        match &self.data {
            Data::Pictures(shots, decode) => self.patched(&mut st, shots, decode, k)?,
            Data::Video {
                beside,
                sets,
                frames,
            } => self.decoded(&mut st, *beside, sets, frames, k)?,
        }
        st.done
            .iter()
            .find(|p| p.0 as usize == k)
            .or(st.done.back())
            .map(|p| p.1.clone())
    }

    fn keep(&self, st: &mut State, k: u32, px: Vec<u8>) -> Option<()> {
        let image = Image::from_rgba(self.size.0 as u32, self.size.1 as u32, px)?;
        st.done.push_back((k, Arc::new(image)));
        while st.done.len() > KEPT {
            st.done.pop_front();
        }
        Some(())
    }

    fn patched(
        &self,
        st: &mut State,
        shots: &[Shot],
        decode: &ImageDecoder,
        k: usize,
    ) -> Option<()> {
        let (w, h) = self.size;
        let key = shots[..=k].iter().rposition(|s| s.key).unwrap_or(0);
        if st.canvas.is_empty() || st.next > k || st.next < key {
            st.canvas = vec![0; w * h * 4];
            st.next = key;
        }
        for shot in &shots[st.next..=k] {
            let mut first = true;
            for p in &shot.patches {
                let Some((pw, ph, px)) = decode(&p.data) else {
                    continue;
                };
                let (pw, ph) = (pw as usize, ph as usize);
                if std::mem::take(&mut first) && shot.key && (pw, ph) != (w, h) {
                    st.canvas.fill(0);
                }
                let (Ok(x), Ok(y)) = (usize::try_from(p.x), usize::try_from(p.y)) else {
                    continue;
                };
                let wide = pw.min(w.saturating_sub(x));
                for (row, line) in px
                    .chunks_exact(pw * 4)
                    .take(h.saturating_sub(y))
                    .enumerate()
                    .take(ph)
                {
                    let at = ((y + row) * w + x) * 4;
                    st.canvas[at..at + wide * 4].copy_from_slice(&line[..wide * 4]);
                }
            }
        }
        st.next = k + 1;
        let px = st.canvas.clone();
        self.keep(st, k as u32, px)
    }

    fn decoded(
        &self,
        st: &mut State,
        beside: Option<(usize, usize)>,
        sets: &[Vec<u8>],
        frames: &[(bool, u32, Vec<u8>)],
        k: usize,
    ) -> Option<()> {
        // Its place in the order of decoding, and the last key frame before it.
        let at = frames
            .iter()
            .position(|f| f.1 as usize == k)
            .unwrap_or(k.min(frames.len() - 1));
        let key = frames[..=at].iter().rposition(|f| f.0).unwrap_or(0);
        if st.decoder.is_none() || st.next > at || st.next < key {
            let mut d = Decoder::new(Options {
                threads: 2,
                output: OutputOrder::Decode,
            });
            for s in sets {
                for n in split_annexb(&framed(s)) {
                    d.decode_nal(n, 0).ok()?;
                }
            }
            st.decoder = Some(d);
            st.next = key;
        }
        let mut d = st.decoder.take()?;
        let size = d.length_size();
        while st.next <= at {
            let (_, place, data) = &frames[st.next];
            let mut sample = Vec::with_capacity(data.len() + 8);
            for n in split_annexb(&framed(data)) {
                sample.extend(&(n.len() as u32).to_be_bytes()[4 - size.min(4)..]);
                sample.extend(n);
            }
            // A damaged frame leaves the one before in its place.
            let _ = d.decode_sample(&sample, i64::from(*place));
            st.next += 1;
            while let Some(p) = d.next_picture(true) {
                if let Some(px) = self.colours(&p, beside) {
                    self.keep(st, p.tag as u32, px)?;
                }
            }
        }
        st.decoder = Some(d);
        Some(())
    }

    /// A decoded picture as RGBA, its opacity from beside the colours.
    fn colours(
        &self,
        p: &specular_h264::Picture,
        beside: Option<(usize, usize)>,
    ) -> Option<Vec<u8>> {
        let (w, h) = self.size;
        let (pw, ph) = (p.width as usize, p.height as usize);
        let wide = p.bit_depth > 8;
        let (sx, sy) = match p.chroma {
            Chroma::Yuv420 => (1, 1),
            Chroma::Yuv422 => (1, 0),
            Chroma::Yuv444 => (0, 0),
        };
        let cw = pw.div_ceil(1 << sx);
        let get = |plane: &[u8], i: usize| {
            if wide {
                let v = u16::from_le_bytes([
                    plane.get(2 * i).copied().unwrap_or(0),
                    plane.get(2 * i + 1).copied().unwrap_or(0),
                ]);
                f32::from(v >> (p.bit_depth - 8))
            } else {
                f32::from(plane.get(i).copied().unwrap_or(0))
            }
        };
        let full = p.signal.is_some_and(|s| s.full_range);
        // BT.601 if the stream does not say.
        let (kr, kb) = match p.signal.and_then(|s| s.colour).map(|c| c.2) {
            Some(1) => (0.2126, 0.0722),
            Some(9 | 10) => (0.2627, 0.0593),
            _ => (0.299, 0.114),
        };
        let kg = 1.0 - kr - kb;
        let (low, luma, chroma) = if full {
            (0.0, 1.0, 1.0)
        } else {
            (16.0, 255.0 / 219.0, 255.0 / 224.0)
        };
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h.min(ph) {
            for x in 0..w.min(pw) {
                let c = (y >> sy) * cw + (x >> sx);
                let l = (get(&p.planes[0], y * pw + x) - low) * luma;
                let u = (get(&p.planes[1], c) - 128.0) * chroma;
                let v = (get(&p.planes[2], c) - 128.0) * chroma;
                let r = l + 2.0 * (1.0 - kr) * v;
                let b = l + 2.0 * (1.0 - kb) * u;
                let g = (l - kr * r - kb * b) / kg;
                let a = match beside {
                    Some((ax, ay)) if x + ax < pw && y + ay < ph => {
                        (get(&p.planes[0], (y + ay) * pw + x + ax) - 16.0) * 255.0 / 218.0
                    }
                    _ => 255.0,
                };
                let to = &mut out[(y * w + x) * 4..][..4];
                for (to, v) in to.iter_mut().zip([r, g, b, a]) {
                    *to = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Some(out)
    }
}

/// With the start code that files leave out.
fn framed(d: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(d.len() + 4);
    if !d.starts_with(&[0, 0, 1]) && !d.starts_with(&[0, 0, 0, 1]) {
        v.extend([0, 0, 0, 1]);
    }
    v.extend(d);
    v
}
