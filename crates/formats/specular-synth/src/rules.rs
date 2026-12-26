//! What a SoundFont zone says of a note, and how the note's velocity and the channel's
//! controllers bend it: generators under modulators (SoundFont 2.04 §8.2 to §9.5).

use crate::Envelope;

/// How many generators there are.
pub const GENERATORS: usize = 61;

/// Generator numbers the player reads (SoundFont 2.04 §8.1.2).
pub(crate) mod g {
    pub const LFO_TO_PITCH: usize = 5;
    pub const VIB_TO_PITCH: usize = 6;
    pub const ENV_TO_PITCH: usize = 7;
    pub const FILTER_FC: usize = 8;
    pub const FILTER_Q: usize = 9;
    pub const LFO_TO_FC: usize = 10;
    pub const ENV_TO_FC: usize = 11;
    pub const LFO_TO_VOLUME: usize = 13;
    pub const CHORUS: usize = 15;
    pub const REVERB: usize = 16;
    pub const PAN: usize = 17;
    pub const LFO_DELAY: usize = 21;
    pub const LFO_FREQ: usize = 22;
    pub const VIB_DELAY: usize = 23;
    pub const VIB_FREQ: usize = 24;
    pub const DELAY_MOD: usize = 25;
    pub const ATTACK_MOD: usize = 26;
    pub const HOLD_MOD: usize = 27;
    pub const DECAY_MOD: usize = 28;
    pub const SUSTAIN_MOD: usize = 29;
    pub const RELEASE_MOD: usize = 30;
    pub const KEY_TO_HOLD_MOD: usize = 31;
    pub const KEY_TO_DECAY_MOD: usize = 32;
    pub const DELAY_VOL: usize = 33;
    pub const ATTACK_VOL: usize = 34;
    pub const HOLD_VOL: usize = 35;
    pub const DECAY_VOL: usize = 36;
    pub const SUSTAIN_VOL: usize = 37;
    pub const RELEASE_VOL: usize = 38;
    pub const KEY_TO_HOLD_VOL: usize = 39;
    pub const KEY_TO_DECAY_VOL: usize = 40;
    pub const ATTENUATION: usize = 48;
}

/// Seconds of a timecents value.
pub(crate) fn seconds(v: f32) -> f32 {
    if v <= -12000.0 {
        0.0
    } else {
        2f32.powf(v / 1200.0).min(100.0)
    }
}

/// Hertz of an absolute cents value.
pub(crate) fn hertz(cents: f32) -> f32 {
    8.176 * 2f32.powf(cents / 1200.0)
}

/// A source that moves a generator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modulator {
    /// What moves it, and along which curve (§8.2).
    pub source: u16,
    /// The generator it moves.
    pub dest: u16,
    pub amount: i16,
    /// A second source that scales the amount.
    pub by: u16,
    /// 2: the absolute value of the result.
    pub transform: u16,
}

impl Modulator {
    /// Whether both say the same of the same thing, the amount aside (§9.5.1).
    fn same(&self, o: &Modulator) -> bool {
        (self.source, self.dest, self.by, self.transform) == (o.source, o.dest, o.by, o.transform)
    }

    /// The first edition's velocity to filter cut-off. No sound chip or player follows it:
    /// banks carry it only to switch it off.
    fn ignored(&self) -> bool {
        (self.source, self.dest, self.by) == (0x0102, g::FILTER_FC as u16, 0x0D02)
    }
}

/// The modulators every zone starts with (§8.4), but pitch bend, which the player does.
fn defaults() -> Vec<Modulator> {
    let m = |source, dest: usize, amount| Modulator {
        source,
        dest: dest as u16,
        amount,
        by: 0,
        transform: 0,
    };
    vec![
        m(0x0502, g::ATTENUATION, 960),
        m(0x000D, g::VIB_TO_PITCH, 50),
        m(0x0081, g::VIB_TO_PITCH, 50),
        m(0x0587, g::ATTENUATION, 960),
        m(0x028A, g::PAN, 500),
        m(0x058B, g::ATTENUATION, 960),
        m(0x00DB, g::REVERB, 200),
        m(0x00DD, g::CHORUS, 200),
    ]
}

/// A zone's modulators: the instrument's take the place of the default ones, the preset's
/// add to them. `local` lists go over `global` ones.
pub(crate) fn modulators(
    instrument: [&[Modulator]; 2],
    preset: [&[Modulator]; 2],
) -> Vec<Modulator> {
    let over = |list: &mut Vec<Modulator>, new: &[Modulator]| {
        for n in new.iter().filter(|n| !n.ignored()) {
            match list.iter_mut().find(|o| o.same(n)) {
                Some(o) => o.amount = n.amount,
                None => list.push(*n),
            }
        }
    };
    let mut out = defaults();
    for l in instrument {
        over(&mut out, l);
    }
    let mut more = Vec::new();
    for l in preset {
        over(&mut more, l);
    }
    for n in more {
        match out.iter_mut().find(|o| o.same(&n)) {
            Some(o) => o.amount = o.amount.saturating_add(n.amount),
            None => out.push(n),
        }
    }
    out.retain(|m| m.amount != 0 && usize::from(m.dest) < GENERATORS);
    out
}

/// A channel's controllers as the modulators read them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Controls {
    pub cc: [u8; 128],
    pub pressure: u8,
    /// -1 to 1.
    pub bend: f32,
    /// Semitones.
    pub bend_range: f32,
}

impl Controls {
    pub fn new() -> Controls {
        let mut cc = [0; 128];
        cc[7] = 100;
        cc[8] = 64;
        cc[10] = 64;
        cc[11] = 127;
        cc[91] = 40;
        // Breath: a song that never sends it must not leave the breath voices silent.
        cc[2] = 127;
        Controls {
            cc,
            pressure: 0,
            bend: 0.0,
            bend_range: 2.0,
        }
    }

    /// A source's value along its curve.
    fn of(&self, source: u16, key: u8, vel: u8) -> f32 {
        let index = source & 0x7F;
        let bipolar = source & 0x200 != 0;
        // A volume of 127 is full; a pan of 64 is the middle, and 127 all the way over.
        let part = |x: u8| match (bipolar, f32::from(x)) {
            (false, x) => x / 127.0,
            (true, x) if x > 64.0 => 0.5 + (x - 64.0) / 126.0,
            (true, x) => x / 128.0,
        };
        let v = if source & 0x80 != 0 {
            part(self.cc[usize::from(index)])
        } else {
            match index {
                2 => part(vel),
                3 => part(key),
                13 => part(self.pressure),
                14 => (self.bend + 1.0) / 2.0,
                16 => self.bend_range / 127.0,
                _ => return 0.0,
            }
        };
        let v = if source & 0x100 != 0 { 1.0 - v } else { v };
        let curve = |x: f32| match source >> 10 {
            0 => x,
            1 => concave(x),
            2 => 1.0 - concave(1.0 - x),
            3 => f32::from(u8::from(x >= 0.5)),
            _ => 0.0,
        };
        if bipolar {
            let x = 2.0 * v - 1.0;
            match source >> 10 {
                3 => 2.0 * curve(v) - 1.0,
                _ => curve(x.abs()).copysign(x),
            }
        } else {
            curve(v)
        }
    }
}

/// 0 to 1, slow at first: what makes a controller's square law of an attenuation.
fn concave(x: f32) -> f32 {
    let left = 1.0 - x;
    if left <= 0.0 {
        return 1.0;
    }
    (-400.0 / 960.0 * left.log10()).clamp(0.0, 1.0)
}

/// A zone's generators, the instrument's and the preset's together, and their modulators.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub gens: [f32; GENERATORS],
    pub mods: Vec<Modulator>,
}

/// The generators of one note as they stand.
#[derive(Clone, Debug)]
pub(crate) struct Values([f32; GENERATORS]);

impl Rules {
    pub(crate) fn at(&self, key: u8, vel: u8, c: &Controls) -> Values {
        let mut v = self.gens;
        // The sound chips the banks were made for took four tenths of this one.
        v[g::ATTENUATION] *= 0.4;
        for m in &self.mods {
            let by = if m.by == 0 { 1.0 } else { c.of(m.by, key, vel) };
            let x = f32::from(m.amount) * c.of(m.source, key, vel) * by;
            v[usize::from(m.dest)] += if m.transform == 2 { x.abs() } else { x };
        }
        Values(v)
    }
}

impl Values {
    pub fn get(&self, g: usize) -> f32 {
        self.0[g]
    }

    /// The linear gain; nothing at all when the volume is down.
    pub fn gain(&self) -> f32 {
        let cb = self.get(g::ATTENUATION).max(0.0);
        if cb >= 960.0 {
            0.0
        } else {
            10f32.powf(-cb / 200.0)
        }
    }

    pub fn pan(&self) -> f32 {
        (self.get(g::PAN) / 500.0).clamp(-1.0, 1.0)
    }

    /// The volume envelope, its hold and decay shorter up the keyboard.
    pub fn volume(&self, key: u8) -> Envelope {
        let up = 60.0 - f32::from(key);
        Envelope {
            delay: seconds(self.get(g::DELAY_VOL)),
            attack: seconds(self.get(g::ATTACK_VOL)),
            hold: seconds(self.get(g::HOLD_VOL) + up * self.get(g::KEY_TO_HOLD_VOL)),
            decay: seconds(self.get(g::DECAY_VOL) + up * self.get(g::KEY_TO_DECAY_VOL)),
            sustain_db: (self.get(g::SUSTAIN_VOL) / 10.0).clamp(0.0, 144.0),
            release: seconds(self.get(g::RELEASE_VOL)).max(0.01),
        }
    }

    /// The modulation envelope.
    pub fn modulation(&self, key: u8) -> Ramp {
        let up = 60.0 - f32::from(key);
        Ramp {
            delay: seconds(self.get(g::DELAY_MOD)),
            attack: seconds(self.get(g::ATTACK_MOD)),
            hold: seconds(self.get(g::HOLD_MOD) + up * self.get(g::KEY_TO_HOLD_MOD)),
            decay: seconds(self.get(g::DECAY_MOD) + up * self.get(g::KEY_TO_DECAY_MOD)),
            sustain: 1.0 - (self.get(g::SUSTAIN_MOD) / 1000.0).clamp(0.0, 1.0),
            release: seconds(self.get(g::RELEASE_MOD)),
            level: 0.0,
            t: 0.0,
            released: false,
        }
    }
}

/// The modulation envelope of a note: 0 to 1, all its parts straight but the attack.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ramp {
    delay: f32,
    attack: f32,
    hold: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    level: f32,
    t: f32,
    released: bool,
}

impl Ramp {
    pub fn release(&mut self) {
        self.released = true;
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    /// The level now, then `dt` seconds on.
    pub fn step(&mut self, dt: f32) -> f32 {
        let now = self.level;
        if self.released {
            self.level = (now - dt / self.release.max(0.001)).max(0.0);
            return now;
        }
        self.t += dt;
        let up = self.t - self.delay;
        self.level = if up <= 0.0 {
            0.0
        } else if up < self.attack {
            // Quick at first.
            1.0 - concave(1.0 - up / self.attack)
        } else {
            let down = up - self.attack - self.hold;
            (1.0 - down.max(0.0) / self.decay.max(0.001)).max(self.sustain)
        };
        now
    }
}

/// A triangle from 0 up, `t` seconds after the key.
pub(crate) fn triangle(t: f32, delay: f32, hz: f32) -> f32 {
    if t <= delay {
        return 0.0;
    }
    let p = ((t - delay) * hz + 0.25).fract();
    1.0 - 4.0 * (p - 0.5).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(mods: Vec<Modulator>) -> Rules {
        Rules {
            gens: [0.0; GENERATORS],
            mods,
        }
    }

    #[test]
    fn velocity_volume_and_pan_follow_their_curves() {
        let r = rules(modulators([&[], &[]], [&[], &[]]));
        let mut c = Controls::new();
        c.cc[7] = 127;
        let gain = |vel, c: &Controls| r.at(60, vel, c).gain();
        assert!((gain(127, &c) - 1.0).abs() < 1e-3);
        // Half the velocity, a quarter of the level.
        assert!((gain(64, &c) - 0.254).abs() < 2e-3);
        c.cc[7] = 64;
        assert!((gain(127, &c) - 0.254).abs() < 2e-3);
        c.cc[7] = 0;
        assert_eq!(gain(127, &c), 0.0);
        assert_eq!(r.at(60, 100, &c).pan(), 0.0);
        c.cc[10] = 0;
        assert_eq!(r.at(60, 100, &c).pan(), -1.0);
        c.cc[10] = 127;
        assert!(r.at(60, 100, &c).pan() > 0.98);
    }

    #[test]
    fn a_zone_overrides_and_a_preset_adds() {
        let m = |source, dest, amount| Modulator {
            source,
            dest,
            amount,
            by: 0,
            transform: 0,
        };
        // The instrument halves the velocity's say; the preset takes some more off.
        let all = modulators(
            [&[m(0x0502, 48, 300)], &[m(0x0502, 48, 480)]],
            [&[], &[m(0x0502, 48, -80)]],
        );
        let vel: Vec<_> = all.iter().filter(|m| m.source == 0x0502).collect();
        assert_eq!(vel.len(), 1);
        assert_eq!(vel[0].amount, 400);
        // The switched-off default leaves nothing behind.
        let off = Modulator {
            by: 0x0D02,
            ..m(0x0102, 8, -2400)
        };
        let n = modulators([&[], &[]], [&[], &[]]).len();
        assert_eq!(modulators([&[off], &[]], [&[], &[]]).len(), n);
    }

    #[test]
    fn curves_reach_both_ends() {
        let c = Controls::new();
        for kind in 0..4u16 {
            for flags in [0x000, 0x100, 0x200, 0x300] {
                let s = kind << 10 | flags | 2;
                let (a, b) = (c.of(s, 0, 0), c.of(s, 0, 127));
                let low = if flags & 0x200 != 0 { -1.0 } else { 0.0 };
                let (a, b) = if flags & 0x100 != 0 { (b, a) } else { (a, b) };
                assert!((a - low).abs() < 0.03, "{s:#x}: {a}");
                assert!((b - 1.0).abs() < 0.03, "{s:#x}: {b}");
            }
        }
    }

    #[test]
    fn ramp_and_triangle() {
        let mut r = Ramp {
            delay: 0.1,
            attack: 0.1,
            hold: 0.1,
            decay: 1.0,
            sustain: 0.5,
            release: 0.2,
            level: 0.0,
            t: 0.0,
            released: false,
        };
        let mut at = |s: f32| {
            let mut v = 0.0;
            for _ in 0..(s * 1000.0) as usize {
                v = r.step(0.001);
            }
            v
        };
        assert_eq!(at(0.09), 0.0);
        assert!((at(0.15) - 1.0).abs() < 1e-3);
        assert!((at(0.3) - 0.76).abs() < 0.02);
        assert!((at(2.0) - 0.5).abs() < 1e-3);
        r.release();
        for _ in 0..101 {
            r.step(0.001);
        }
        assert!(r.step(0.001) < 0.01);
        assert_eq!(triangle(1.0, 1.0, 5.0), 0.0);
        assert!((triangle(1.05, 1.0, 5.0) - 1.0).abs() < 1e-3);
        assert!((triangle(1.15, 1.0, 5.0) + 1.0).abs() < 1e-3);
    }
}
