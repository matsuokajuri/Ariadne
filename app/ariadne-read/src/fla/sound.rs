//! 声音：库里存的是没有压缩的采样，或者原来的 MP3；跟着画面走的切成一帧一帧。

/// 一段声音。
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub mp3: bool,
    /// 0 到 3：5.5、11、22、44 kHz。
    pub rate: u8,
    pub wide: bool,
    pub stereo: bool,
    /// 每个声道有多少个采样。
    pub count: usize,
    pub data: Vec<u8>,
}

pub const HERTZ: [f64; 4] = [5512.5, 11025.0, 22050.0, 44100.0];

impl Sound {
    /// `format`：“44kHz 16bit Stereo”；`count`：写着的采样数，不一定对。
    pub fn new(format: &str, count: Option<usize>, data: Vec<u8>) -> Option<Sound> {
        let kilo: String = format.chars().take_while(char::is_ascii_digit).collect();
        let rate = match kilo.parse::<u32>().ok()? {
            0..=7 => 0,
            8..=16 => 1,
            17..=32 => 2,
            _ => 3,
        };
        let wide = !format.contains("8bit") && !format.contains("8 bit");
        let stereo = !format.contains("Mono");
        let step = (1 + usize::from(wide)) * (1 + usize::from(stereo));
        let whole = data.len() / step;
        let looks = data.starts_with(b"ID3")
            || matches!(data[..], [0xFF, b, ..] if b & 0xE0 == 0xE0 && b & 6 != 0);
        let mp3 = looks && count.is_none_or(|c| c.abs_diff(whole) > whole / 8);
        if data.len() < 4 {
            return None;
        }
        let data = if mp3 { stripped(data) } else { data };
        Some(Sound {
            mp3,
            rate,
            wide,
            stereo,
            count: if mp3 { count.unwrap_or(0) } else { whole },
            data,
        })
    }

    /// 原来的声音文件：WAV 或者 MP3。
    pub fn file(data: Vec<u8>) -> Option<Sound> {
        if data.starts_with(b"RIFF") {
            return wave(&data);
        }
        let data = stripped(data);
        let h = data.get(..4)?;
        if h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
            return None;
        }
        let base = match h[1] >> 3 & 3 {
            3 => 3,
            2 => 2,
            _ => 1,
        };
        Some(Sound {
            mp3: true,
            rate: base,
            wide: true,
            stereo: h[3] >> 6 != 3,
            count: 0,
            data,
        })
    }

    fn kind(&self) -> u8 {
        let code = if self.mp3 { 2 } else { 3 };
        code << 4 | self.rate << 2 | u8::from(self.wide) << 1 | u8::from(self.stereo)
    }

    /// DefineSound 的内容。
    pub fn define(&self, id: u16) -> Vec<u8> {
        let mut out = id.to_le_bytes().to_vec();
        out.push(self.kind());
        out.extend_from_slice(&(self.count.min(u32::MAX as usize) as u32).to_le_bytes());
        if self.mp3 {
            out.extend_from_slice(&[0, 0]);
        }
        out.extend_from_slice(&self.data);
        out
    }

    /// 第 `at` 个采样，左右声道。
    fn at(&self, at: usize) -> (i32, i32) {
        let step = 1 + usize::from(self.stereo);
        let one = |i: usize| {
            if self.wide {
                let b = self.data.get(i * 2..i * 2 + 2);
                b.map_or(0, |b| i32::from(i16::from_le_bytes([b[0], b[1]])))
            } else {
                self.data.get(i).map_or(0, |b| (i32::from(*b) - 128) << 8)
            }
        };
        let l = one(at * step);
        (l, if self.stereo { one(at * step + 1) } else { l })
    }
}

/// 去掉 MP3 前面的标签。
fn stripped(mut d: Vec<u8>) -> Vec<u8> {
    if d.starts_with(b"ID3") && d.len() > 10 {
        let n = (d[6..10].iter()).fold(0usize, |n, b| n << 7 | usize::from(b & 127)) + 10;
        d.drain(..n.min(d.len()));
    }
    let from = d
        .windows(2)
        .take(1 << 16)
        .position(|w| w[0] == 0xFF && w[1] & 0xE0 == 0xE0)
        .unwrap_or(0);
    d.drain(..from);
    d
}

fn wave(d: &[u8]) -> Option<Sound> {
    let (mut at, mut kind) = (12, None);
    loop {
        let head = d.get(at..at + 8)?;
        let n = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = &d[at + 8..d.len().min((at + 8).saturating_add(n))];
        match &head[..4] {
            b"fmt " if body.len() >= 16 => {
                let of = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
                let hertz = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                kind = Some((of(0), of(2), hertz, of(14)));
            }
            b"data" => {
                let (code, ways, hertz, bits) = kind?;
                if !matches!(code, 1 | 0xFFFE) || !matches!(ways, 1 | 2) || !matches!(bits, 8 | 16)
                {
                    return None;
                }
                let near = |a: &(usize, f64)| (a.1 - f64::from(hertz)).abs() as u64;
                let rate = HERTZ.iter().copied().enumerate().min_by_key(near)?.0;
                if (HERTZ[rate] - f64::from(hertz)).abs() > 300.0 {
                    return None;
                }
                let step = usize::from(ways) * usize::from(bits / 8);
                return Some(Sound {
                    mp3: false,
                    rate: rate as u8,
                    wide: bits == 16,
                    stereo: ways == 2,
                    count: body.len() / step,
                    data: body.to_vec(),
                });
            }
            _ => {}
        }
        at = (at + 8).checked_add(n)?.checked_add(n & 1)?;
    }
}

/// 什么时候响、响哪一段。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cue {
    pub name: String,
    pub sync: Sync,
    /// 从声音的哪里到哪里：按每秒 44100 个数的位置。
    pub from: Option<u32>,
    pub to: Option<u32>,
    pub times: u16,
    /// 位置、左右声道的音量（0–32768）。
    pub loud: Vec<(u32, u16, u16)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sync {
    #[default]
    Event,
    Start,
    Stop,
    Stream,
}

impl Cue {
    /// StartSound 的内容。
    pub fn start(&self, id: u16) -> Vec<u8> {
        let mut out = id.to_le_bytes().to_vec();
        // 最多 255 个折点；只有一个、又是最响的，不用写。
        let loud = &self.loud[..self.loud.len().min(255)];
        let plain = loud.iter().all(|l| (l.1, l.2) == (32768, 32768));
        let flags = match self.sync {
            Sync::Stop => 0x20,
            Sync::Start => 0x10,
            _ => 0,
        } | u8::from(!plain) << 3
            | u8::from(self.times > 1) << 2
            | u8::from(self.to.is_some()) << 1
            | u8::from(self.from.is_some());
        out.push(flags);
        for v in [self.from, self.to].into_iter().flatten() {
            out.extend_from_slice(&v.to_le_bytes());
        }
        if self.times > 1 {
            out.extend_from_slice(&self.times.to_le_bytes());
        }
        if !plain {
            out.push(loud.len() as u8);
            for (at, l, r) in loud {
                out.extend_from_slice(&at.to_le_bytes());
                out.extend_from_slice(&l.to_le_bytes());
                out.extend_from_slice(&r.to_le_bytes());
            }
        }
        out
    }

    fn volume(&self, at: f64) -> (f64, f64) {
        let of = |l: &(u32, u16, u16)| (f64::from(l.1) / 32768.0, f64::from(l.2) / 32768.0);
        let next = self.loud.iter().position(|l| f64::from(l.0) > at);
        match next {
            None => self.loud.last().map_or((1.0, 1.0), of),
            Some(0) => of(&self.loud[0]),
            Some(i) => {
                let (a, b) = (&self.loud[i - 1], &self.loud[i]);
                let t = (at - f64::from(a.0)) / f64::from(b.0 - a.0).max(1.0);
                let (x, y) = (of(a), of(b));
                (x.0 + (y.0 - x.0) * t, x.1 + (y.1 - x.1) * t)
            }
        }
    }
}

/// 跟着画面走的声音混在一起，一帧一块。`parts`：从第几帧到第几帧、响的是什么。
pub fn stream(
    parts: &[(std::ops::Range<usize>, &Cue, &Sound)],
    rate: f64,
    frames: usize,
) -> (Vec<u8>, Vec<Vec<u8>>) {
    let top = parts.iter().map(|p| p.2.rate).max().unwrap_or(3);
    let hertz = HERTZ[usize::from(top)];
    let edge = |f: usize| (f as f64 * hertz / rate).round() as usize;
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let span = edge(f)..edge(f + 1);
        let mut mix = vec![(0i32, 0i32); span.len()];
        for (r, cue, s) in parts.iter().filter(|p| p.0.contains(&f)) {
            let k = HERTZ[usize::from(s.rate)] / hertz;
            let own = |v: u32| (f64::from(v) * HERTZ[usize::from(s.rate)] / 44100.0) as usize;
            let from = cue.from.map_or(0, own).min(s.count);
            let to = cue.to.map_or(s.count, own).clamp(from, s.count);
            let long = to - from;
            if long == 0 {
                continue;
            }
            for (i, m) in mix.iter_mut().enumerate() {
                let gone = (span.start + i).saturating_sub(edge(r.start));
                let at = (gone as f64 * k) as usize;
                if at / long >= usize::from(cue.times.max(1)) {
                    break;
                }
                let (l, r) = s.at(from + at % long);
                let v = cue.volume(gone as f64 * 44100.0 / hertz);
                m.0 += (f64::from(l) * v.0) as i32;
                m.1 += (f64::from(r) * v.1) as i32;
            }
        }
        let cut = |v: i32| v.clamp(-32768, 32767) as i16;
        out.push(
            mix.iter()
                .flat_map(|m| [cut(m.0), cut(m.1)])
                .flat_map(i16::to_le_bytes)
                .collect(),
        );
    }
    // 放的和存的是同一种：没压缩、16 位、立体声。
    let kind = top << 2 | 3;
    let mut head = vec![kind, 3 << 4 | kind];
    head.extend_from_slice(&((hertz / rate).round().min(65535.0) as u16).to_le_bytes());
    (head, out)
}
