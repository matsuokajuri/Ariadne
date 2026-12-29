//! Guitar Pro 3 到 5 版：一个字节挨一个字节写下来的。

use super::super::score::{Bit, PLAIN, Score};
use super::super::turns::Bar;

/// 弦最多几根，轨道和小节最多多少。
const STRINGS: usize = 7;
const TRACKS: usize = 256;
const BARS: usize = 20_000;

struct In<'a> {
    b: &'a [u8],
    at: usize,
    /// 3、4、5；5.1 起写 6。
    v: u8,
}

struct Track {
    part: usize,
    strings: [i64; STRINGS],
    count: usize,
    capo: i64,
    drums: bool,
}

pub fn read(b: &[u8]) -> Option<Score> {
    let name = b.get(1..31)?;
    if !name.starts_with(b"FICHIER GUITAR PRO") {
        return None;
    }
    let n = name[..usize::from(b[0]).min(30)].trim_ascii_end();
    let v = match (n.get(n.len().checked_sub(4)?)?, n.last()?) {
        (b'3', _) => 3,
        (b'4', _) => 4,
        (b'5', b'0') if n.ends_with(b"5.00") => 5,
        (b'5', _) => 6,
        _ => return None,
    };
    let mut r = In { b, at: 31, v };
    let mut s = Score::default();
    // 后面坏了的，前面读到的照样能放。
    match r.song(&mut s) {
        Some(()) => Some(s),
        None => s.bits.iter().any(|b| !b.is_empty()).then_some(s),
    }
}

impl In<'_> {
    fn skip(&mut self, n: usize) -> Option<()> {
        self.at = self.at.checked_add(n).filter(|a| *a <= self.b.len())?;
        Some(())
    }

    fn byte(&mut self) -> Option<u8> {
        self.at += 1;
        self.b.get(self.at - 1).copied()
    }

    fn small(&mut self) -> Option<i64> {
        self.byte().map(|b| i64::from(b as i8))
    }

    fn short(&mut self) -> Option<i64> {
        let v = self.b.get(self.at..self.at + 2)?;
        self.at += 2;
        Some(i64::from(i16::from_le_bytes([v[0], v[1]])))
    }

    fn int(&mut self) -> Option<i64> {
        let v = self.b.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(i64::from(i32::from_le_bytes(v.try_into().ok()?)))
    }

    /// 占的地方是定死的一段字：前面一个字节写实际多长。
    fn fixed(&mut self, room: usize) -> Option<String> {
        let n = usize::from(self.byte()?).min(room);
        let v = self.b.get(self.at..self.at + n)?;
        let s = crate::mail::plain_text(v);
        self.skip(room)?;
        Some(s)
    }

    /// 前面写着连同长度那个字节一共多长。
    fn string(&mut self) -> Option<String> {
        let n = usize::try_from(self.int()?).ok()?;
        self.fixed(n.saturating_sub(1))
    }

    fn count(&mut self, most: usize) -> Option<usize> {
        usize::try_from(self.int()?).ok().filter(|n| *n <= most)
    }

    fn song(&mut self, s: &mut Score) -> Option<()> {
        for _ in 0..if self.v >= 5 { 9 } else { 8 } {
            self.string()?;
        }
        for _ in 0..self.count(10_000)? {
            self.string()?;
        }
        if self.v < 5 {
            self.byte()?;
        }
        // 歌词按小节写在一起，和音对不上，不用。
        if self.v >= 4 {
            self.int()?;
            for _ in 0..5 {
                self.int()?;
                let n = self.count(1 << 20)?;
                self.skip(n)?;
            }
        }
        if self.v >= 5 {
            if self.v > 5 {
                self.skip(4 + 4 + 11)?;
            }
            self.skip(7 * 4 + 2)?;
            for _ in 0..11 {
                self.string()?;
            }
        }
        let pace = self.int()?;
        if pace > 0 {
            s.pace.push((0, 0.0, pace as f64));
        }
        match self.v {
            3 => self.skip(4)?,
            4 => self.skip(5)?,
            5 => self.skip(1 + 4)?,
            _ => self.skip(1 + 1 + 4)?,
        }
        let mut tones = [0u8; 64];
        for t in &mut tones {
            *t = self.int()?.clamp(0, 127) as u8;
            self.skip(8)?;
        }
        let mut jumps = [-1; 19];
        if self.v >= 5 {
            for j in &mut jumps {
                *j = self.short()?;
            }
            self.int()?;
        }
        let (bars, count) = (self.count(BARS)?, self.count(TRACKS)?);
        self.headers(s, bars)?;
        for (k, at) in jumps.iter().enumerate() {
            let bar = usize::try_from(*at - 1).ok();
            let Some(b) = bar.and_then(|b| s.bars.get_mut(b)) else {
                continue;
            };
            match k {
                0 | 1 => b.coda = true,
                2 | 3 => b.segno = true,
                4 => b.fine = true,
                5..=8 => b.from_top = true,
                9..=16 => b.from_segno = true,
                _ => b.to_coda = true,
            }
        }
        let mut tracks = Vec::new();
        for n in 0..count {
            tracks.push(self.track(s, &tones, n)?);
        }
        if self.v >= 5 {
            self.skip(if self.v == 5 { 2 } else { 1 })?;
        }
        for bar in 0..bars {
            for t in &tracks {
                for _ in 0..if self.v >= 5 { 2 } else { 1 } {
                    let mut at = 0.0;
                    for _ in 0..self.count(10_000)? {
                        at += self.beat(s, t, bar, at)?;
                    }
                }
                if self.v >= 5 && self.at < self.b.len() {
                    self.byte()?;
                }
            }
        }
        Some(())
    }

    fn headers(&mut self, s: &mut Score, bars: usize) -> Option<()> {
        let (mut up, mut low) = (4i64, 4i64);
        // 这一段反复里已经用掉的“房子”。
        let mut used = 0u8;
        for i in 0..bars {
            if self.v >= 5 && i > 0 {
                self.byte()?;
            }
            let f = self.byte()?;
            if f & 1 != 0 {
                up = self.small()?.max(1);
            }
            if f & 2 != 0 {
                low = self.small()?.max(1);
            }
            let mut b = Bar {
                start: f & 4 != 0,
                ..Bar::default()
            };
            if b.start {
                used = 0;
            }
            if f & 8 != 0 {
                let n = self.small()?.clamp(0, 100) as usize;
                // 5 版写的是一共几遍，以前写的是再来几遍。
                b.times = if self.v >= 5 { n.max(1) } else { n + 1 };
            }
            let mut house = 0;
            if self.v < 5 && f & 0x10 != 0 {
                // 写的是到第几遍为止；前面用掉的不算。
                let n = self.byte()?.min(8);
                house = (0..n).fold(0u8, |m, k| m | 1 << k) & !used;
                used |= house;
            }
            if f & 0x20 != 0 {
                self.string()?;
                self.skip(4)?;
            }
            if f & 0x40 != 0 {
                self.skip(2)?;
            }
            if self.v >= 5 {
                if f & 0x10 != 0 {
                    house = self.byte()?;
                }
                if f & 3 != 0 {
                    self.skip(4)?;
                }
                if f & 0x10 == 0 {
                    self.byte()?;
                }
                self.byte()?;
            }
            b.endings = (0..8)
                .filter(|k| house >> k & 1 != 0)
                .map(|k| k + 1)
                .collect();
            s.reach(i);
            s.bars[i] = b;
            s.sizes[i] = up as f64 * 4.0 / low as f64;
        }
        Some(())
    }

    fn track(&mut self, s: &mut Score, tones: &[u8; 64], n: usize) -> Option<Track> {
        if self.v == 5 || self.v == 6 && n == 0 {
            self.byte()?;
        }
        let f = self.byte()?;
        let name = self.fixed(40)?;
        let count = self.int()?.clamp(0, STRINGS as i64) as usize;
        let mut strings = [0; STRINGS];
        for k in &mut strings {
            *k = self.int()?;
        }
        let port = self.int()?;
        let channel = self.int()?;
        self.skip(8)?;
        let capo = self.int()?;
        self.skip(4)?;
        match self.v {
            5 => self.skip(44)?,
            6 => {
                self.skip(49)?;
                self.string()?;
                self.string()?;
            }
            _ => {}
        }
        let drums = f & 1 != 0 || channel == 10;
        let tone = usize::try_from((port - 1) * 16 + channel - 1).ok();
        let tone = tone.and_then(|t| tones.get(t)).copied().unwrap_or(25);
        s.parts
            .push((name.trim().to_owned(), (!drums).then_some(tone)));
        Some(Track {
            part: s.parts.len() - 1,
            strings,
            count,
            capo,
            drums,
        })
    }

    /// 一拍，返回占多长。
    fn beat(&mut self, s: &mut Score, t: &Track, bar: usize, at: f64) -> Option<f64> {
        let f = self.byte()?;
        let state = if f & 0x40 != 0 { self.byte()? } else { 1 };
        let code = self.small()?.clamp(-2, 6) as i32;
        let mut long = 0.5f64.powi(code);
        if f & 1 != 0 {
            long *= 1.5;
        }
        if f & 0x20 != 0 {
            let n = self.int()?;
            let to = match n {
                3 => 2.0,
                5..=7 => 4.0,
                9..=13 => 8.0,
                _ => n.max(1) as f64,
            };
            long *= to / n.max(1) as f64;
        }
        if f & 2 != 0 {
            self.diagram()?;
        }
        if f & 4 != 0 {
            self.string()?;
        }
        if f & 8 != 0 {
            self.beat_effects()?;
        }
        if f & 0x10 != 0
            && let Some(p) = self.mix()?
        {
            s.pace.push((bar, at, p));
        }
        let which = self.byte()?;
        let mut small = Vec::new();
        for k in 0..STRINGS {
            if which & (0x40 >> k) != 0 {
                self.note(s, t, k, bar, at, long, &mut small)?;
            }
        }
        s.ornaments(bar, &mut small, at);
        if self.v >= 5 {
            let more = self.short()?;
            if more & 0x800 != 0 {
                self.byte()?;
            }
        }
        // 空着的不占时间。
        Some(if state == 0 { 0.0 } else { long })
    }

    fn diagram(&mut self) -> Option<()> {
        if self.byte()? == 0 {
            self.string()?;
            if self.int()? != 0 {
                self.skip(6 * 4)?;
            }
            return Some(());
        }
        self.skip(if self.v == 3 { 124 } else { 106 })
    }

    fn bend(&mut self) -> Option<()> {
        self.skip(5)?;
        let n = self.count(1000)?;
        self.skip(n * 9)
    }

    fn beat_effects(&mut self) -> Option<()> {
        let f = self.byte()?;
        let more = if self.v >= 4 { self.byte()? } else { 0 };
        if f & 0x20 != 0 {
            self.byte()?;
            if self.v == 3 {
                self.int()?;
            }
        }
        if more & 4 != 0 {
            self.bend()?;
        }
        if f & 0x40 != 0 {
            self.skip(2)?;
        }
        if more & 2 != 0 {
            self.byte()?;
        }
        Some(())
    }

    /// 中途换乐器、音量、速度；只留速度。
    fn mix(&mut self) -> Option<Option<f64>> {
        self.byte()?;
        if self.v >= 5 {
            self.skip(16)?;
        }
        let mut changed = 0;
        for _ in 0..6 {
            changed += usize::from(self.small()? >= 0);
        }
        if self.v >= 5 {
            self.string()?;
        }
        let pace = self.int()?;
        self.skip(changed)?;
        if pace >= 0 {
            self.skip(if self.v > 5 { 2 } else { 1 })?;
        }
        if self.v >= 4 {
            self.byte()?;
        }
        if self.v >= 5 {
            self.byte()?;
        }
        if self.v > 5 {
            self.string()?;
            self.string()?;
        }
        Some((pace > 0).then_some(pace as f64))
    }

    #[allow(clippy::too_many_arguments)]
    fn note(
        &mut self,
        s: &mut Score,
        t: &Track,
        k: usize,
        bar: usize,
        at: f64,
        long: f64,
        small: &mut Vec<Bit>,
    ) -> Option<()> {
        let f = self.byte()?;
        let kind = if f & 0x20 != 0 { self.byte()? } else { 1 };
        if self.v < 5 && f & 1 != 0 {
            self.skip(2)?;
        }
        let loud = match f & 0x10 != 0 {
            true => (self.small()? * 16 - 1).clamp(1, 127) as u8,
            false => PLAIN,
        };
        let fret = if f & 0x20 != 0 { self.small()? } else { 0 };
        if f & 0x80 != 0 {
            self.skip(2)?;
        }
        if self.v >= 5 {
            if f & 1 != 0 {
                self.skip(8)?;
            }
            self.byte()?;
        }
        let key = |fret: i64| match t.drums {
            true => fret,
            false => t.strings[k] + fret + t.capo,
        };
        let bit = |fret: i64| Bit {
            part: t.part,
            at,
            long,
            key: key(fret),
            loud,
            lane: k as i64,
            ..Bit::default()
        };
        let before = small.len();
        if f & 8 != 0
            && let Some(g) = self.note_effects()?
        {
            small.push(bit(g));
        }
        if k >= t.count {
            small.truncate(before);
            return Some(());
        }
        match kind {
            // 连音线：接着这根弦上的前一个，写的品位不可靠。
            2 => {
                let old = s.bits[..=bar].iter().rev().flatten();
                let last = |b: &&Bit| b.part == t.part && b.lane == k as i64;
                let old = old.filter(last).max_by(|a, b| a.at.total_cmp(&b.at));
                let key = old.map(|b| b.key);
                let mut b = bit(fret);
                b.key = key.unwrap_or(b.key);
                b.tied = true;
                s.bits[bar].push(b);
            }
            // 闷音：听得见一下，没有音高。
            3 => {
                let mut b = bit(fret.max(0));
                b.long = long.min(0.1);
                s.bits[bar].push(b);
            }
            0 => {}
            _ => s.bits[bar].push(bit(fret)),
        }
        Some(())
    }

    /// 返回装饰音的品位。
    fn note_effects(&mut self) -> Option<Option<i64>> {
        let f = self.byte()?;
        let more = if self.v >= 4 { self.byte()? } else { 0 };
        let mut grace = None;
        if f & 1 != 0 {
            self.bend()?;
        }
        if f & 0x10 != 0 {
            let fret = self.small()?;
            self.skip(3)?;
            let mut dead = fret < 0;
            if self.v >= 5 {
                dead |= self.byte()? & 1 != 0;
            }
            grace = (!dead).then_some(fret);
        }
        if more & 4 != 0 {
            self.byte()?;
        }
        if more & 8 != 0 {
            self.byte()?;
        }
        if more & 0x10 != 0 {
            let kind = self.byte()?;
            if self.v >= 5 {
                match kind {
                    2 => self.skip(3)?,
                    3 => self.skip(1)?,
                    _ => {}
                }
            }
        }
        if more & 0x20 != 0 {
            self.skip(2)?;
        }
        Some(grace)
    }
}
