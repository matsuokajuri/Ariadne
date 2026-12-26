//! The room around the notes: a reverberation (Jezar's public-domain Freeverb: eight combs
//! and four all-passes a side) and a chorus, each fed with what the notes send it.

/// Comb and all-pass lengths at 44.1 kHz; the right side's are `SPREAD` longer.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const PASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;
/// How much of itself a comb keeps each time round, and how much of the highs it loses.
const KEEP: f32 = 0.84;
const DAMP: f32 = 0.2;

#[derive(Clone)]
struct Line {
    buf: Vec<f32>,
    at: usize,
    last: f32,
}

impl Line {
    fn new(n: usize) -> Line {
        Line {
            buf: vec![0.0; n.max(1)],
            at: 0,
            last: 0.0,
        }
    }

    fn push(&mut self, x: f32) {
        // Tiny values take the processor's slow path.
        self.buf[self.at] = if x.abs() < 1e-15 { 0.0 } else { x };
        self.at += 1;
        if self.at == self.buf.len() {
            self.at = 0;
        }
    }

    fn comb(&mut self, x: f32) -> f32 {
        let y = self.buf[self.at];
        self.last = y * (1.0 - DAMP) + self.last * DAMP;
        self.push(x + self.last * KEEP);
        y
    }

    fn pass(&mut self, x: f32) -> f32 {
        let y = self.buf[self.at];
        self.push(x + y * 0.5);
        y - x
    }

    /// The value `back` frames ago, between two frames.
    fn tap(&self, back: f32) -> f32 {
        let n = self.buf.len();
        let whole = back as usize;
        let part = back - whole as f32;
        let get = |k: usize| self.buf[(self.at + 2 * n - 1 - k.min(n - 1)) % n];
        get(whole) * (1.0 - part) + get(whole + 1) * part
    }
}

#[derive(Clone)]
pub(crate) struct Room {
    combs: [Vec<Line>; 2],
    passes: [Vec<Line>; 2],
    chorus: Line,
    phase: f32,
    rate: f32,
}

impl Room {
    pub fn new(rate: u32) -> Room {
        let long = |n: usize| (n as u64 * u64::from(rate) / 44_100) as usize;
        let lines =
            |of: &[usize], more: usize| of.iter().map(|&n| Line::new(long(n + more))).collect();
        Room {
            combs: [lines(&COMBS, 0), lines(&COMBS, SPREAD)],
            passes: [lines(&PASSES, 0), lines(&PASSES, SPREAD)],
            chorus: Line::new(long(2048)),
            phase: 0.0,
            rate: rate as f32,
        }
    }

    /// Adds the room's sound to `out` (stereo, interleaved) for what was sent to it.
    pub fn mix(&mut self, reverb: &[f32], chorus: &[f32], out: &mut [f32]) {
        // How far back the chorus' four taps are, 8 to 16 ms, a quarter turn apart: at the
        // start, and what a frame adds.
        let back = |phase: f32| {
            [0.0, 0.25, 0.5, 0.75].map(|q| {
                let turn = (std::f32::consts::TAU * (phase + q)).sin();
                (0.012 + 0.004 * turn) * self.rate
            })
        };
        let n = reverb.len().max(1) as f32;
        let next = (self.phase + n * 0.35 / self.rate).fract();
        let (mut taps, end) = (back(self.phase), back(next));
        let by: [f32; 4] = std::array::from_fn(|k| (end[k] - taps[k]) / n);
        self.phase = next;
        for ((o, &r), &c) in out.chunks_exact_mut(2).zip(reverb).zip(chorus) {
            self.chorus.push(c);
            taps.iter_mut().zip(&by).for_each(|(t, b)| *t += b);
            for (side, o) in o.iter_mut().enumerate() {
                let x = r * 0.03;
                let mut y: f32 = self.combs[side].iter_mut().map(|l| l.comb(x)).sum();
                for p in &mut self.passes[side] {
                    y = p.pass(y);
                }
                let wide = self.chorus.tap(taps[side]) + self.chorus.tap(taps[side + 2]);
                *o += y * 2.0 + 0.6 * wide;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_rings_and_dies() {
        let mut r = Room::new(44_100);
        let mut send = vec![0.0; 4 * 44_100];
        send[0] = 1.0;
        let still = vec![0.0; send.len()];
        let mut out = vec![0.0; 2 * send.len()];
        r.mix(&send, &still, &mut out);
        let level = |s: std::ops::Range<usize>| {
            let x = &out[2 * s.start..2 * s.end];
            (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
        };
        assert!(level(2000..6000) > 1e-4);
        assert!(level(100_000..110_000) < level(2000..6000) / 100.0);
        assert!(level(170_000..176_000) < 1e-6);
    }

    #[test]
    fn the_chorus_is_the_note_a_little_later() {
        let mut r = Room::new(44_100);
        let mut send = vec![0.0; 4410];
        send[0] = 1.0;
        let still = vec![0.0; send.len()];
        let mut out = vec![0.0; 2 * send.len()];
        r.mix(&still, &send, &mut out);
        let first = out.iter().position(|v| v.abs() > 1e-3).unwrap() / 2;
        assert!((330..710).contains(&first), "{first}");
        assert!(out.iter().all(|v| v.abs() <= 1.0));
    }
}
