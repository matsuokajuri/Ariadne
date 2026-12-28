//! The synthesiser: a song's events played through a [`Bank`] (sampled voices with the
//! zones' envelopes, filters, loops and pans; a SoundFont's with its modulators, both
//! envelopes, both LFOs, reverberation and chorus), or through a built-in General MIDI
//! approximation when there is no bank: oscillators by instrument family, plucked strings
//! (Karplus–Strong) and noise-and-sweep drums. Stereo out at any rate.
//!
//! Channel controls followed: program and bank select, volume (7), pan (10), expression
//! (11), sustain pedal (64), all sound / notes off, reset all controllers, pitch bend with
//! its range (RPN 0), and GM / GS / XG resets; a SoundFont's modulators also hear the
//! modulation wheel (1), the sends (91, 93), channel pressure and whatever else they name.
//! Channel 10 plays drums (bank 128), as do the banks General MIDI 2 and XG keep for them,
//! and the parts a GS or XG message says so of ([`Parts`]).

use std::sync::Arc;

use crate::room::Room;
use crate::rules::{Controls, Ramp, Rules, Values, g, hertz, seconds, triangle};
use crate::smf::{Event, Kind, Parts, Song};
use crate::{Bank, LoopMode, Sample, Zone};

/// Voices sounding at once (the quietest released one is stolen beyond).
const POLYPHONY: usize = 160;
/// Frames mixed at a time: envelopes and filters of a SoundFont's voices move in these steps.
const BLOCK: usize = 64;
/// Overall gain, leaving headroom for chords.
const MASTER: f32 = 0.35;
/// Seconds of sound after the last event (releases ring out).
pub const TAIL_SECONDS: f64 = 2.0;

#[derive(Clone, Debug)]
struct Channel {
    program: u8,
    bank_msb: u8,
    volume: f32,
    expression: f32,
    pan: f32,
    sustain: bool,
    /// Pitch bend in semitones.
    bend: f32,
    bend_range: f32,
    rpn: (u8, u8),
    /// The same and all the others, as a SoundFont's modulators read them.
    controls: Controls,
}

impl Channel {
    fn new() -> Channel {
        Channel {
            program: 0,
            bank_msb: 0,
            volume: 100.0 / 127.0,
            expression: 1.0,
            pan: 0.0,
            sustain: false,
            bend: 0.0,
            bend_range: 2.0,
            rpn: (127, 127),
            controls: Controls::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Delay,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
    Done,
}

/// A volume envelope's state: the level is linear in the attack and in decibels after.
#[derive(Clone, Copy, Debug)]
struct Env {
    e: crate::Envelope,
    stage: Stage,
    t: f32,
    /// Attenuation in dB (after the attack).
    db: f32,
    /// The linear level when released during the attack.
    gain: f32,
}

impl Env {
    fn new(e: crate::Envelope) -> Env {
        Env {
            e,
            stage: Stage::Delay,
            t: 0.0,
            db: 0.0,
            gain: 0.0,
        }
    }

    /// The gain for the next `dt` seconds.
    fn step(&mut self, dt: f32) -> f32 {
        loop {
            match self.stage {
                Stage::Delay => {
                    if self.t < self.e.delay {
                        self.t += dt;
                        return 0.0;
                    }
                    self.stage = Stage::Attack;
                    self.t = 0.0;
                }
                Stage::Attack => {
                    if self.t < self.e.attack {
                        self.t += dt;
                        self.gain = (self.t / self.e.attack).min(1.0);
                        return self.gain;
                    }
                    self.stage = Stage::Hold;
                    self.t = 0.0;
                    self.gain = 1.0;
                }
                Stage::Hold => {
                    if self.t < self.e.hold {
                        self.t += dt;
                        return 1.0;
                    }
                    self.stage = Stage::Decay;
                    self.t = 0.0;
                    self.db = 0.0;
                }
                Stage::Decay => {
                    // 100 dB over the decay time, down to the sustain level.
                    self.db += dt * 100.0 / self.e.decay.max(0.001);
                    if self.db >= self.e.sustain_db {
                        self.db = self.e.sustain_db;
                        self.stage = Stage::Sustain;
                    }
                    if self.db > 100.0 {
                        self.stage = Stage::Done;
                        return 0.0;
                    }
                    return db_gain(self.db);
                }
                Stage::Sustain => {
                    if self.db > 100.0 {
                        self.stage = Stage::Done;
                        return 0.0;
                    }
                    return db_gain(self.db);
                }
                Stage::Release => {
                    self.db += dt * 100.0 / self.e.release.max(0.001);
                    if self.db > 100.0 {
                        self.stage = Stage::Done;
                        return 0.0;
                    }
                    return db_gain(self.db) * self.gain;
                }
                Stage::Done => return 0.0,
            }
        }
    }

    /// Goes `secs` on at once: where stepping there would end up.
    fn advance(&mut self, mut secs: f32) {
        loop {
            let (long, next) = match self.stage {
                Stage::Delay => (self.e.delay, Stage::Attack),
                Stage::Attack => (self.e.attack, Stage::Hold),
                Stage::Hold => (self.e.hold, Stage::Decay),
                Stage::Decay => {
                    self.db += secs * 100.0 / self.e.decay.max(0.001);
                    if self.db >= self.e.sustain_db {
                        self.db = self.e.sustain_db;
                        self.stage = Stage::Sustain;
                    }
                    break;
                }
                Stage::Release => {
                    self.db += secs * 100.0 / self.e.release.max(0.001);
                    break;
                }
                Stage::Sustain | Stage::Done => break,
            };
            if self.t + secs < long {
                self.t += secs;
                if self.stage == Stage::Attack {
                    self.gain = self.t / long;
                }
                return;
            }
            secs -= (long - self.t).max(0.0);
            if self.stage == Stage::Attack {
                self.gain = 1.0;
            }
            self.stage = next;
            self.t = 0.0;
        }
        if self.db > 100.0 {
            self.stage = Stage::Done;
        }
    }

    /// The gain where the envelope stands.
    fn level(&self) -> f32 {
        match self.stage {
            Stage::Delay | Stage::Done => 0.0,
            Stage::Attack => self.gain,
            Stage::Hold => 1.0,
            Stage::Decay | Stage::Sustain => db_gain(self.db),
            Stage::Release => db_gain(self.db) * self.gain,
        }
    }

    /// The gains of the next `n` frames, `dt` seconds each: every one of an attack, a
    /// straight line for the rest.
    fn fill(&mut self, n: usize, dt: f32, out: &mut [f32; BLOCK]) {
        if matches!(self.stage, Stage::Delay | Stage::Attack) {
            out[..n].fill_with(|| self.step(dt));
            return;
        }
        let from = self.level();
        self.advance(n as f32 * dt);
        let by = (self.level() - from) / n as f32;
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = from + by * i as f32;
        }
    }

    fn release(&mut self) {
        if matches!(self.stage, Stage::Release | Stage::Done) {
            return;
        }
        // Released before the decay: continue from the linear level reached.
        if matches!(self.stage, Stage::Delay | Stage::Attack) {
            if self.gain <= 0.0 {
                self.stage = Stage::Done;
                return;
            }
        } else {
            self.gain = 1.0;
        }
        self.stage = Stage::Release;
    }
}

fn db_gain(db: f32) -> f32 {
    10f32.powf(-db / 20.0)
}

/// A two-pole low-pass filter (the RBJ cookbook's).
#[derive(Clone, Copy, Debug, Default)]
struct Lowpass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: [f32; 1],
    x2: [f32; 1],
    y1: [f32; 1],
    y2: [f32; 1],
}

impl Lowpass {
    fn new(fc: f32, q_db: f32, rate: f32) -> Option<Lowpass> {
        let fc = fc.min(rate * 0.45);
        if fc <= 10.0 {
            return None;
        }
        let q = 10f32.powf(q_db / 20.0).max(0.707);
        let w = 2.0 * std::f32::consts::PI * fc / rate;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b1 = (1.0 - c) / a0;
        Some(Lowpass {
            b0: b1 / 2.0,
            b1,
            b2: b1 / 2.0,
            a1: -2.0 * c / a0,
            a2: (1.0 - alpha) / a0,
            ..Lowpass::default()
        })
    }

    /// Moves the filter to another cut-off, going on from what it holds. A resonant one is
    /// turned down a little, as the SoundFont specification asks.
    fn tune(&mut self, fc: f32, q_db: f32, rate: f32) {
        let Some(new) = Lowpass::new(fc, q_db - 3.01, rate) else {
            return;
        };
        let down = 10f32.powf(-q_db / 40.0);
        (self.a1, self.a2) = (new.a1, new.a2);
        (self.b0, self.b1, self.b2) = (new.b0 * down, new.b1 * down, new.b2 * down);
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1[0] + self.b2 * self.x2[0]
            - self.a1 * self.y1[0]
            - self.a2 * self.y2[0];
        self.x2[0] = self.x1[0];
        self.x1[0] = x;
        self.y2[0] = self.y1[0];
        self.y1[0] = if y.abs() < 1e-20 { 0.0 } else { y };
        y
    }
}

/// Built-in voices' waves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wave {
    Sine,
    /// Sine with harmonics (piano, organ, bell): the second and third's levels.
    Harmonics(f32, f32),
    Saw,
    Square,
    Triangle,
    Noise,
}

#[derive(Clone, Debug)]
enum Source {
    Sampled {
        sample: usize,
        pos: f64,
        /// Frames of the sample per output frame, before the bend.
        step: f64,
        end: f64,
        loop_start: f64,
        loop_end: f64,
        mode: LoopMode,
    },
    Osc {
        wave: Wave,
        phase: f32,
        /// Cycles per output frame.
        step: f32,
        /// A second, detuned oscillator's phase (ensembles and pads).
        detune: Option<f32>,
        noise: u32,
    },
    Pluck {
        buf: Vec<f32>,
        at: usize,
        damping: f32,
    },
    Drum {
        /// Tone: start and end frequency (cycles per frame), sweep time constant.
        f0: f32,
        f1: f32,
        sweep: f32,
        tone: f32,
        noise_level: f32,
        phase: f32,
        t: f32,
        noise: u32,
        /// A high-passed noise (cymbals): the last noise value.
        bright: bool,
        last: f32,
        /// Seconds per frame.
        dt: f32,
    },
}

/// How a SoundFont's voice moves while it sounds.
#[derive(Clone, Debug)]
struct Live {
    rules: Arc<Rules>,
    vel: u8,
    now: Values,
    env: Ramp,
    /// Seconds since the key went down.
    t: f32,
    /// The left and right levels the last block ended at.
    level: Option<[f32; 2]>,
}

impl Live {
    /// The two LFOs where they stand.
    fn swings(&self) -> (f32, f32) {
        let now = &self.now;
        let swing = |delay, freq| triangle(self.t, seconds(now.get(delay)), hertz(now.get(freq)));
        (
            swing(g::LFO_DELAY, g::LFO_FREQ),
            swing(g::VIB_DELAY, g::VIB_FREQ),
        )
    }

    /// How much faster the sample goes now, under a bend of so many semitones; then `secs` on.
    fn pitch(&mut self, bend: f32, secs: f32) -> f64 {
        let (lfo, vib) = self.swings();
        self.t += secs;
        let env = self.env.step(secs);
        let now = &self.now;
        let cents = bend * 100.0
            + env * now.get(g::ENV_TO_PITCH)
            + lfo * now.get(g::LFO_TO_PITCH)
            + vib * now.get(g::VIB_TO_PITCH);
        2f64.powf(f64::from(cents) / 1200.0)
    }
}

#[derive(Clone, Debug)]
struct Voice {
    channel: u8,
    key: u8,
    src: Source,
    env: Env,
    gain: f32,
    pan: f32,
    filter: Option<Lowpass>,
    /// Released by its note off (but held while the pedal is down).
    held: bool,
    released: bool,
    exclusive: u16,
    born: u64,
    live: Option<Live>,
}

fn noise(state: &mut u32) -> f32 {
    // xorshift32
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// PolyBLEP: smooths a saw or square's jump at phase 0 (`t` the phase, `dt` the step).
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        2.0 * t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

fn osc(wave: Wave, ph: f32, dt: f32, noise_state: &mut u32) -> f32 {
    use std::f32::consts::TAU;
    match wave {
        Wave::Sine => (ph * TAU).sin(),
        Wave::Harmonics(h2, h3) => {
            ((ph * TAU).sin() + h2 * (2.0 * ph * TAU).sin() + h3 * (3.0 * ph * TAU).sin())
                / (1.0 + h2 + h3)
        }
        Wave::Saw => 2.0 * ph - 1.0 - blep(ph, dt),
        Wave::Square => {
            let s = if ph < 0.5 { 1.0 } else { -1.0 };
            s + blep(ph, dt) - blep((ph + 0.5) % 1.0, dt)
        }
        Wave::Triangle => 1.0 - 4.0 * (ph - 0.5).abs(),
        Wave::Noise => noise(noise_state),
    }
}

/// The frequency of a key in Hz.
fn key_hz(key: f32) -> f32 {
    440.0 * 2f32.powf((key - 69.0) / 12.0)
}

/// Plays a song.
#[derive(Clone)]
pub struct Synth {
    song: Arc<Song>,
    bank: Option<Arc<Bank>>,
    rate: u32,
    channels: [Channel; 16],
    parts: Parts,
    voices: Vec<Voice>,
    next: usize,
    /// Frames rendered.
    frame: u64,
    seed: u32,
    /// What a SoundFont's voices send there comes back from here; made when first needed.
    room: Option<Box<Room>>,
}

impl Synth {
    pub fn new(song: Arc<Song>, bank: Option<Arc<Bank>>, rate: u32) -> Synth {
        Synth {
            song,
            bank,
            rate: rate.max(8000),
            channels: std::array::from_fn(|_| Channel::new()),
            parts: Parts::default(),
            voices: Vec::with_capacity(POLYPHONY),
            next: 0,
            frame: 0,
            seed: 0x1234_5678,
            room: None,
        }
    }

    /// Which of `bank`'s samples `song` plays.
    pub fn samples_used(song: &Arc<Song>, bank: &Arc<Bank>) -> Vec<bool> {
        let mut s = Synth::new(Arc::clone(song), Some(Arc::clone(bank)), 44_100);
        let mut used = vec![false; bank.samples.len()];
        for e in &song.events {
            s.event(e);
            for v in s.voices.drain(..) {
                if let Source::Sampled { sample, .. } = v.src {
                    used[sample] = true;
                }
            }
        }
        used
    }

    /// The player as it stands, to go back to later. Leaves out the room's echo, which is
    /// large and soon gone.
    pub fn mark(&self) -> Synth {
        Synth {
            song: Arc::clone(&self.song),
            bank: self.bank.clone(),
            channels: self.channels.clone(),
            parts: self.parts,
            voices: self.voices.clone(),
            room: None,
            ..*self
        }
    }

    /// Frames of the whole song with its tail.
    pub fn length(song: &Song, rate: u32) -> u64 {
        ((song.length_us as f64 / 1e6 + TAIL_SECONDS) * f64::from(rate)).ceil() as u64
    }

    /// Renders `n` stereo frames into `out` (interleaved).
    pub fn render(&mut self, n: usize, out: &mut Vec<f32>) {
        let start = out.len();
        out.resize(start + 2 * n, 0.0);
        let mut done = 0;
        while done < n {
            // Up to the next event.
            let next_frame = self
                .song
                .events
                .get(self.next)
                .map(|e| self.frame_of(e))
                .unwrap_or(u64::MAX);
            if next_frame <= self.frame {
                let e = self.song.events[self.next];
                self.next += 1;
                self.event(&e);
                continue;
            }
            let run = ((next_frame - self.frame).min((n - done) as u64) as usize)
                .min(BLOCK - self.frame as usize % BLOCK);
            let o = &mut out[start + 2 * done..start + 2 * (done + run)];
            self.mix(o);
            self.frame += run as u64;
            done += run;
        }
    }

    /// Goes `n` frames on without keeping their sound (a seek): only the last ones are
    /// mixed, for the filters and the room to fill.
    pub fn skip(&mut self, n: u64) {
        let to = self.frame + n;
        let mixed = u64::from(self.rate);
        let mut scratch = Vec::with_capacity(8192);
        while self.frame < to {
            let next = self.song.events.get(self.next);
            let next = next.map_or(u64::MAX, |e| self.frame_of(e));
            if next <= self.frame {
                let e = self.song.events[self.next];
                self.next += 1;
                self.event(&e);
                continue;
            }
            let left = to - self.frame;
            if self.voices.is_empty() {
                // Nothing sounds: jump to the next event.
                self.frame += (next - self.frame).min(left);
                self.room = None;
            } else if left > mixed {
                let far = (left - mixed).min(next - self.frame).min(1024);
                self.coast(far as usize);
                self.frame += far;
            } else {
                scratch.clear();
                self.render(left.min(4096) as usize, &mut scratch);
            }
        }
    }

    /// Moves every voice `n` frames on, unheard.
    fn coast(&mut self, n: usize) {
        self.room = None;
        let (secs, bank) = (n as f32 / self.rate as f32, self.bank.clone());
        for v in self.voices.iter_mut() {
            let ch = &self.channels[usize::from(v.channel & 15)];
            let bend = match &mut v.live {
                Some(l) => {
                    let bend = l.pitch(ch.bend, secs);
                    l.level = None;
                    bend
                }
                None => 2f64.powf(f64::from(ch.bend) / 12.0),
            };
            v.env.advance(secs);
            if let Source::Sampled {
                pos,
                step,
                end,
                mode,
                ..
            } = &mut v.src
            {
                *pos += *step * bend * n as f64;
                let looping = match mode {
                    LoopMode::Continuous => true,
                    LoopMode::UntilRelease => !v.released,
                    LoopMode::None => false,
                };
                if !looping && *pos >= *end - 1.0 {
                    v.env.stage = Stage::Done;
                }
            } else {
                let mut some = [0.0; BLOCK];
                for k in (0..n).step_by(BLOCK) {
                    let some = &mut some[..BLOCK.min(n - k)];
                    fill(&mut v.src, bank.as_deref(), bend, v.released, some);
                }
            }
        }
        self.voices.retain(|v| v.env.stage != Stage::Done);
    }

    fn frame_of(&self, e: &Event) -> u64 {
        (e.us as u128 * u128::from(self.rate) / 1_000_000) as u64
    }

    fn event(&mut self, e: &Event) {
        let c = usize::from(e.channel & 15);
        self.parts.event(e);
        match e.kind {
            Kind::Drums(_) => {}
            Kind::NoteOn { key, vel } => self.note_on(c, key, vel),
            Kind::NoteOff { key } => {
                let sustain = self.channels[c].sustain;
                for v in self.voices.iter_mut() {
                    if usize::from(v.channel) == c && v.key == key && !v.released {
                        if sustain {
                            v.held = true;
                        } else {
                            release(v);
                        }
                    }
                }
            }
            Kind::Control { cc, value } => self.control(c, cc, value),
            Kind::Program(p) => self.channels[c].program = p,
            Kind::Bend(b) => {
                let ch = &mut self.channels[c];
                ch.bend = f32::from(b) / 8192.0 * ch.bend_range;
                ch.controls.bend = f32::from(b) / 8192.0;
                ch.controls.bend_range = ch.bend_range;
                self.refresh(c);
            }
            Kind::Pressure(p) => {
                self.channels[c].controls.pressure = p;
                self.refresh(c);
            }
            Kind::Reset => {
                self.channels = std::array::from_fn(|_| Channel::new());
                self.voices.clear();
            }
        }
    }

    fn control(&mut self, c: usize, cc: u8, value: u8) {
        let v = f32::from(value) / 127.0;
        let ch = &mut self.channels[c];
        ch.controls.cc[usize::from(cc & 127)] = value;
        match cc {
            0 => ch.bank_msb = value,
            6 if ch.rpn == (0, 0) => ch.bend_range = f32::from(value),
            7 => ch.volume = v,
            10 => ch.pan = (f32::from(value) - 64.0) / 64.0,
            11 => ch.expression = v,
            64 => {
                ch.sustain = value >= 64;
                if !ch.sustain {
                    for vo in self.voices.iter_mut() {
                        if usize::from(vo.channel) == c && vo.held {
                            vo.held = false;
                            release(vo);
                        }
                    }
                }
            }
            100 => ch.rpn.1 = value,
            101 => ch.rpn.0 = value,
            120 => self.voices.retain(|v| usize::from(v.channel) != c),
            121 => {
                // Program, bank, volume, pan and the sends stay (the MIDI Association's
                // RP-015).
                ch.expression = 1.0;
                ch.bend = 0.0;
                ch.rpn = (127, 127);
                let new = Controls::new();
                for k in [1, 2, 11, 64, 65, 66, 67] {
                    ch.controls.cc[k] = new.cc[k];
                }
                ch.controls.pressure = 0;
                ch.controls.bend = 0.0;
                self.control(c, 64, 0);
            }
            123 => {
                for vo in self.voices.iter_mut() {
                    if usize::from(vo.channel) == c {
                        release(vo);
                    }
                }
            }
            _ => {}
        }
        // Bank and parameter numbers move nothing that sounds.
        if !matches!(cc, 0 | 6 | 32 | 38 | 98..=101 | 120..) || cc == 121 {
            self.refresh(c);
        }
    }

    /// A controller moved: the channel's voices follow.
    fn refresh(&mut self, c: usize) {
        let controls = &self.channels[c].controls;
        for v in self
            .voices
            .iter_mut()
            .filter(|v| usize::from(v.channel) == c)
        {
            if let Some(l) = &mut v.live {
                l.now = l.rules.at(v.key, l.vel, controls);
            }
        }
    }

    fn note_on(&mut self, c: usize, key: u8, vel: u8) {
        let ch = &self.channels[c];
        let drum = self.parts.drums(c as u8);
        let rate = self.rate as f32;
        // Velocity: a square law, as the default modulator's concave curve roughly is.
        let velg = (f32::from(vel) / 127.0).powi(2);
        let mut new: Vec<Voice> = Vec::new();
        if let Some(bank) = self.bank.clone() {
            let bank_no = if drum { 128 } else { u16::from(ch.bank_msb) };
            let Some(p) = bank.find(bank_no, ch.program) else {
                return;
            };
            for z in p.zones.iter().filter(|z| {
                (z.keys.0..=z.keys.1).contains(&key) && (z.vels.0..=z.vels.1).contains(&vel)
            }) {
                let Some(s) = bank.samples.get(z.sample) else {
                    continue;
                };
                if let Some(v) = self.sampled(c, (key, vel), velg, z, s) {
                    new.push(v);
                }
            }
        } else {
            new.push(self.builtin(c, key, velg, drum, rate));
        }
        for v in new {
            if v.exclusive != 0 {
                for o in self.voices.iter_mut() {
                    // The left half of a note does not cut its right half.
                    let own = o.born == v.born && o.key == v.key;
                    if o.channel == v.channel && o.exclusive == v.exclusive && !own {
                        // Cut, but not with a click.
                        o.env.e.release = 0.01;
                        o.env.release();
                    }
                }
            }
            if self.voices.len() >= POLYPHONY {
                self.steal();
            }
            self.voices.push(v);
        }
    }

    /// Drops the voice that matters least: a finished one, else the oldest released, else
    /// the oldest.
    fn steal(&mut self) {
        let pick = self
            .voices
            .iter()
            .position(|v| v.env.stage == Stage::Done)
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.released)
                    .min_by_key(|(_, v)| v.born)
                    .map(|(i, _)| i)
            })
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.born)
                    .map(|(i, _)| i)
            });
        if let Some(i) = pick {
            self.voices.swap_remove(i);
        }
    }

    fn sampled(
        &self,
        c: usize,
        (key, vel): (u8, u8),
        velg: f32,
        z: &Zone,
        s: &Sample,
    ) -> Option<Voice> {
        let rate = self.rate as f64;
        let k = f32::from(z.fixed_key.unwrap_or(key));
        let cents = (k - f32::from(z.root)) * z.scale + z.tune;
        let step = f64::from(s.rate) / rate * 2f64.powf(f64::from(cents) / 1200.0);
        let len = s.len as i64;
        let start = z.start_off.clamp(0, len);
        let end = (len + z.end_off).clamp(start, len);
        if end <= start {
            return None;
        }
        let ls = (s.loop_start as i64 + z.loop_start_off).clamp(start, end);
        let le = (s.loop_end as i64 + z.loop_end_off).clamp(ls, end);
        let mode = if le - ls < 2 {
            LoopMode::None
        } else {
            z.loop_mode
        };
        let live = z.rules.as_ref().map(|r| {
            let now = r.at(key, vel, &self.channels[c].controls);
            Live {
                rules: Arc::clone(r),
                vel,
                env: now.modulation(key),
                now,
                t: 0.0,
                level: None,
            }
        });
        let env = live.as_ref().map_or(z.env, |l| l.now.volume(key));
        Some(Voice {
            channel: c as u8,
            key,
            src: Source::Sampled {
                sample: z.sample,
                pos: start as f64,
                step,
                end: end as f64,
                loop_start: ls as f64,
                loop_end: le as f64,
                mode,
            },
            env: Env::new(env),
            gain: db_gain(z.atten_db) * velg,
            pan: z.pan,
            filter: match live {
                Some(_) => None,
                None => z
                    .cutoff
                    .and_then(|fc| Lowpass::new(fc, z.q_db, self.rate as f32)),
            },
            held: false,
            released: false,
            exclusive: z.exclusive,
            born: self.frame,
            live,
        })
    }

    /// A voice of the built-in General MIDI approximation.
    fn builtin(&mut self, c: usize, key: u8, velg: f32, drum: bool, rate: f32) -> Voice {
        let program = self.channels[c].program;
        let env = |attack: f32, decay: f32, sustain_db: f32, release: f32| crate::Envelope {
            delay: 0.0,
            attack,
            hold: 0.0,
            decay,
            sustain_db,
            release,
        };
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223)
            | 1;
        let seed = self.seed;
        let hz = key_hz(f32::from(key));
        let step = hz / rate;
        let osc_src = |wave: Wave, detune: bool| Source::Osc {
            wave,
            phase: 0.0,
            step,
            detune: detune.then_some(0.25),
            noise: seed,
        };
        let (src, e, gain, exclusive) = if drum {
            let (src, e, gain, excl) = drum_voice(key, rate, seed);
            (src, e, gain, excl)
        } else {
            let family = program / 8;
            match family {
                // Pianos: harmonics fading out.
                0 => (
                    osc_src(Wave::Harmonics(0.5, 0.25), false),
                    env(0.002, 2.5, 100.0, 0.25),
                    0.9,
                    0,
                ),
                // Chromatic percussion: bells and mallets.
                1 => (
                    osc_src(Wave::Harmonics(0.0, 0.3), false),
                    env(0.001, 1.5, 100.0, 0.3),
                    0.8,
                    0,
                ),
                // Organs.
                2 => (
                    osc_src(Wave::Harmonics(0.8, 0.6), false),
                    env(0.01, 0.1, 1.0, 0.08),
                    0.6,
                    0,
                ),
                // Guitars, basses, ethnic plucks: plucked strings.
                3 | 4 | 13 => {
                    let n = ((rate / hz.max(20.0)) as usize).clamp(2, 4096);
                    let mut st = seed;
                    let buf: Vec<f32> = (0..n).map(|_| noise(&mut st)).collect();
                    let damping = if family == 4 { 0.996 } else { 0.994 };
                    (
                        Source::Pluck {
                            buf,
                            at: 0,
                            damping,
                        },
                        env(0.001, 4.0, 100.0, 0.15),
                        if family == 4 { 1.0 } else { 0.8 },
                        0,
                    )
                }
                // Strings and ensembles: slow bowed saws.
                5 | 6 => (osc_src(Wave::Saw, true), env(0.12, 1.0, 3.0, 0.35), 0.35, 0),
                // Brass.
                7 => (osc_src(Wave::Saw, false), env(0.04, 0.5, 4.0, 0.15), 0.4, 0),
                // Reeds.
                8 => (
                    osc_src(Wave::Square, false),
                    env(0.03, 0.5, 3.0, 0.1),
                    0.3,
                    0,
                ),
                // Pipes and flutes.
                9 => (
                    osc_src(Wave::Harmonics(0.15, 0.0), false),
                    env(0.05, 0.5, 2.0, 0.12),
                    0.6,
                    0,
                ),
                // Synth leads.
                10 => (
                    osc_src(Wave::Square, false),
                    env(0.005, 0.5, 4.0, 0.1),
                    0.3,
                    0,
                ),
                // Pads.
                11 => (
                    osc_src(Wave::Triangle, true),
                    env(0.3, 1.0, 2.0, 0.8),
                    0.5,
                    0,
                ),
                // Synth effects.
                12 => (
                    osc_src(Wave::Triangle, true),
                    env(0.05, 1.5, 6.0, 0.6),
                    0.45,
                    0,
                ),
                // Percussive.
                14 => (
                    osc_src(Wave::Sine, false),
                    env(0.001, 0.6, 100.0, 0.2),
                    0.8,
                    0,
                ),
                // Sound effects.
                _ => (
                    osc_src(Wave::Noise, false),
                    env(0.05, 1.0, 10.0, 0.3),
                    0.2,
                    0,
                ),
            }
        };
        Voice {
            channel: c as u8,
            key,
            src,
            env: Env::new(e),
            gain: gain * velg,
            pan: 0.0,
            filter: None,
            held: false,
            released: false,
            exclusive,
            born: self.frame,
            live: None,
        }
    }

    /// Mixes every voice into `out` (stereo, interleaved, at most [`BLOCK`] frames) and drops
    /// the finished ones.
    fn mix(&mut self, out: &mut [f32]) {
        let n = out.len() / 2;
        let dt = 1.0 / self.rate as f32;
        let bank = self.bank.clone();
        let font = bank
            .as_ref()
            .is_some_and(|b| b.kind == crate::BankKind::SoundFont);
        let (mut reverb, mut chorus) = ([0.0; BLOCK], [0.0; BLOCK]);
        for v in self.voices.iter_mut() {
            let ch = &self.channels[usize::from(v.channel & 15)];
            if let Some(l) = v.live.as_mut() {
                let ((lfo, _), env) = (l.swings(), l.env.level());
                let bend = l.pitch(ch.bend, n as f32 * dt);
                let now = &l.now;
                let (mut x, mut e) = ([0.0; BLOCK], [0.0; BLOCK]);
                let made = fill(&mut v.src, bank.as_deref(), bend, v.released, &mut x[..n]);
                let fc = now.get(g::FILTER_FC)
                    + env * now.get(g::ENV_TO_FC)
                    + lfo * now.get(g::LFO_TO_FC);
                let q = (now.get(g::FILTER_Q) / 10.0).clamp(0.0, 96.0);
                // Wide open it lets everything through.
                if fc < 13_500.0 || q > 0.0 || v.filter.is_some() {
                    let f = v.filter.get_or_insert_with(Lowpass::default);
                    f.tune(hertz(fc.clamp(1500.0, 13_500.0)), q, self.rate as f32);
                    x[..n].iter_mut().for_each(|x| *x = f.run(*x));
                }
                v.env.fill(n, dt, &mut e);
                x.iter_mut().zip(&e).for_each(|(x, e)| *x *= e);
                let level = now.gain() * 10f32.powf(lfo * now.get(g::LFO_TO_VOLUME) / 200.0);
                let angle = (now.pan() + 1.0) * std::f32::consts::FRAC_PI_4;
                let to = [angle.cos() * level * MASTER, angle.sin() * level * MASTER];
                let from = l.level.replace(to).unwrap_or(to);
                let by = [0, 1].map(|k| (to[k] - from[k]) / n as f32);
                for (i, (o, x)) in out.chunks_exact_mut(2).zip(&x).enumerate() {
                    o[0] += x * (from[0] + by[0] * i as f32);
                    o[1] += x * (from[1] + by[1] * i as f32);
                }
                let send = |g| (now.get(g) / 1000.0).clamp(0.0, 1.0) * level * MASTER;
                for (to, much) in [
                    (&mut reverb, send(g::REVERB)),
                    (&mut chorus, send(g::CHORUS)),
                ] {
                    if much > 0.0 {
                        to.iter_mut().zip(&x).for_each(|(o, x)| *o += x * much);
                    }
                }
                if made < n {
                    v.env.stage = Stage::Done;
                }
                continue;
            }
            let level = v.gain * ch.volume * ch.volume * ch.expression * ch.expression * MASTER;
            let pan = (v.pan + ch.pan).clamp(-1.0, 1.0);
            let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            let (gl, gr) = (angle.cos() * level, angle.sin() * level);
            let bend = 2f64.powf(f64::from(ch.bend) / 12.0);
            let mut some = [0.0; BLOCK];
            let made = fill(
                &mut v.src,
                bank.as_deref(),
                bend,
                v.released,
                &mut some[..n],
            );
            for i in 0..made {
                let g = v.env.step(dt);
                if v.env.stage == Stage::Done {
                    break;
                }
                let x = match v.filter.as_mut() {
                    Some(f) => f.run(some[i]),
                    None => some[i],
                } * g;
                out[2 * i] += x * gl;
                out[2 * i + 1] += x * gr;
            }
            if made < n {
                v.env.stage = Stage::Done;
            }
        }
        self.voices.retain(|v| v.env.stage != Stage::Done);
        if font {
            let rate = self.rate;
            let room = self.room.get_or_insert_with(|| Box::new(Room::new(rate)));
            room.mix(&reverb[..n], &chorus[..n], out);
        }
    }
}

fn release(v: &mut Voice) {
    v.released = true;
    v.held = false;
    v.env.release();
    if let Some(l) = &mut v.live {
        l.env.release();
    }
}

/// A drum of the General MIDI kit by key: source, envelope, gain, exclusive class.
fn drum_voice(key: u8, rate: f32, seed: u32) -> (Source, crate::Envelope, f32, u16) {
    let env = |decay: f32| crate::Envelope {
        delay: 0.0,
        attack: 0.0005,
        hold: 0.0,
        decay,
        sustain_db: 100.0,
        release: decay.min(0.3),
    };
    let drum =
        |f0: f32, f1: f32, sweep: f32, tone: f32, noise_level: f32, bright: bool| Source::Drum {
            f0: f0 / rate,
            f1: f1 / rate,
            sweep,
            tone,
            noise_level,
            phase: 0.0,
            t: 0.0,
            noise: seed,
            bright,
            last: 0.0,
            dt: 1.0 / rate,
        };
    match key {
        // Kicks.
        35 | 36 => (drum(160.0, 45.0, 0.04, 1.0, 0.05, false), env(0.35), 1.2, 0),
        // Snares and claps.
        38 | 40 => (drum(200.0, 160.0, 0.05, 0.4, 0.8, false), env(0.2), 0.8, 0),
        39 => (drum(1000.0, 1000.0, 1.0, 0.0, 1.0, true), env(0.15), 0.6, 0),
        37 => (drum(800.0, 600.0, 0.01, 0.5, 0.5, true), env(0.05), 0.5, 0),
        // Hi-hats (one class: an open hat is cut by a closed one).
        42 | 44 => (drum(0.0, 0.0, 1.0, 0.0, 1.0, true), env(0.06), 0.35, 1),
        46 => (drum(0.0, 0.0, 1.0, 0.0, 1.0, true), env(0.45), 0.35, 1),
        // Toms.
        41 | 43 | 45 | 47 | 48 | 50 => {
            let f = 70.0 * 2f32.powf(f32::from(key - 41) / 12.0);
            (drum(f * 1.6, f, 0.08, 1.0, 0.15, false), env(0.4), 0.9, 0)
        }
        // Cymbals.
        49 | 52 | 55 | 57 => (drum(0.0, 0.0, 1.0, 0.0, 1.0, true), env(1.5), 0.4, 0),
        51 | 53 | 59 => (drum(3000.0, 3000.0, 1.0, 0.15, 0.6, true), env(1.0), 0.3, 0),
        // Everything else: a pitched click by key.
        _ => {
            let f = key_hz(f32::from(key));
            (drum(f, f * 0.8, 0.05, 0.6, 0.4, true), env(0.12), 0.5, 0)
        }
    }
}

/// The source's next values, as many as fit in `out`; fewer (the number says how many, the
/// rest are 0) when it ends.
fn fill(
    src: &mut Source,
    bank: Option<&Bank>,
    bend: f64,
    released: bool,
    out: &mut [f32],
) -> usize {
    let long = out.len();
    let Source::Sampled {
        sample,
        pos,
        step,
        end,
        loop_start,
        loop_end,
        mode,
    } = src
    else {
        for o in out {
            *o = next_value(src, bend);
        }
        return long;
    };
    let some = bank.and_then(|b| Some((b, b.samples.get(*sample)?)));
    let Some((bank, s)) = some else {
        return 0;
    };
    let looping = match mode {
        LoopMode::Continuous => true,
        LoopMode::UntilRelease => !released,
        LoopMode::None => false,
    };
    // Straight from the bytes where all four frames lie before the seam or the end.
    let data: &[u8] = (*bank.data).as_ref();
    let pcm = match s.format {
        crate::SampleFormat::I16 => data.get(s.offset..s.offset + 2 * s.len),
        _ => None,
    }
    .unwrap_or_default();
    let (from, to) = (*loop_start as usize, *loop_end as usize);
    let seam = if looping { to.min(s.len) } else { s.len };
    let at = |k: usize| match looping && k >= to {
        true => bank.frame(s, from + (k - to) % (to - from).max(1)),
        false => bank.frame(s, k),
    };
    let step = *step * bend;
    for (n, o) in out.iter_mut().enumerate() {
        if looping && *pos >= *loop_end {
            *pos = *loop_start + (*pos - *loop_end) % (*loop_end - *loop_start);
        }
        if *pos >= *end - 1.0 {
            return n;
        }
        let i = *pos as usize;
        let f = (*pos - i as f64) as f32;
        let near = match i >= 1 && i + 2 < seam {
            true => pcm.get(2 * i - 2..2 * i + 6),
            false => None,
        };
        let [a, b, c, d] = match near {
            Some(p) => std::array::from_fn(|k| {
                f32::from(i16::from_le_bytes([p[2 * k], p[2 * k + 1]])) / 32768.0
            }),
            None => [at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2)],
        };
        *pos += step;
        // A cubic through the four (Catmull-Rom).
        let bow = 2.0 * a - 5.0 * b + 4.0 * c - d;
        *o = b + 0.5 * f * (c - a + f * (bow + f * (3.0 * (b - c) + d - a)));
    }
    long
}

/// The next value of a source that is no sample.
fn next_value(src: &mut Source, bend: f64) -> f32 {
    match src {
        Source::Sampled { .. } => 0.0,
        Source::Osc {
            wave,
            phase,
            step,
            detune,
            noise: n,
        } => {
            let dt = *step * bend as f32;
            let mut x = osc(*wave, *phase, dt, n);
            *phase = (*phase + dt) % 1.0;
            if let Some(p2) = detune {
                let dt2 = dt * 1.006;
                x = 0.5 * (x + osc(*wave, *p2, dt2, n));
                *p2 = (*p2 + dt2) % 1.0;
            }
            x
        }
        Source::Pluck { buf, at, damping } => {
            let n = buf.len();
            let x = buf[*at];
            let next = buf[(*at + 1) % n];
            buf[*at] = 0.5 * (x + next) * *damping;
            *at = (*at + 1) % n;
            x
        }
        Source::Drum {
            f0,
            f1,
            sweep,
            tone,
            noise_level,
            phase,
            t,
            noise: n,
            bright,
            last,
            dt,
        } => {
            let f = *f1 + (*f0 - *f1) * (-*t / sweep.max(1e-4)).exp();
            *t += *dt;
            let s = (*phase * std::f32::consts::TAU).sin();
            *phase = (*phase + f) % 1.0;
            let mut w = noise(n);
            if *bright {
                let hp = w - *last;
                *last = w;
                w = hp * 0.5;
            }
            s * *tone + w * *noise_level
        }
    }
}

/// A bank's samples played one after another at their own pitch, with a short gap between,
/// as a preview of what it holds.
#[derive(Clone)]
pub struct SampleList {
    bank: Arc<Bank>,
    rate: u32,
    /// Per sample: its first output frame and output length (gap included).
    spans: Vec<(u64, u64, usize)>,
    total: u64,
}

/// The gap between two samples, in seconds.
const GAP: f64 = 0.25;
/// The longest a sample is played for, in seconds (a looped pad would ring on).
const LONGEST: f64 = 8.0;

impl SampleList {
    pub fn new(bank: Arc<Bank>, rate: u32) -> SampleList {
        let mut spans = Vec::new();
        let mut t = 0u64;
        let gap = (GAP * f64::from(rate)) as u64;
        for (k, s) in bank.samples.iter().enumerate() {
            if s.len < 2 {
                continue;
            }
            let secs = (s.len as f64 / f64::from(s.rate)).min(LONGEST);
            let n = (secs * f64::from(rate)).ceil() as u64;
            spans.push((t, n, k));
            t += n + gap;
        }
        SampleList {
            bank,
            rate,
            spans,
            total: t,
        }
    }

    /// Output frames in all.
    pub fn length(&self) -> u64 {
        self.total
    }

    /// The samples heard in the `n` output frames from `from`.
    pub fn heard(&self, from: u64, n: usize) -> impl Iterator<Item = usize> + '_ {
        let end = from + n as u64;
        let first = self.spans.partition_point(|s| s.0 + s.1 <= from);
        let some = self.spans[first..].iter().take_while(move |s| s.0 < end);
        some.map(|s| s.2)
    }

    /// Plays from `bank` instead: the same one, with other samples unpacked.
    pub fn play_from(&mut self, bank: Arc<Bank>) {
        self.bank = bank;
    }

    /// The (sample index, first frame) of each sample played.
    pub fn starts(&self) -> impl Iterator<Item = (usize, u64)> + '_ {
        self.spans.iter().map(|&(t, _, k)| (k, t))
    }

    /// Renders `n` stereo frames from output frame `from`.
    pub fn render(&self, from: u64, n: usize, out: &mut Vec<f32>) {
        let start = out.len();
        out.resize(start + 2 * n, 0.0);
        let end = from + n as u64;
        let first = self.spans.partition_point(|s| s.0 + s.1 <= from);
        for &(t, len, k) in &self.spans[first..] {
            if t >= end {
                break;
            }
            let s = &self.bank.samples[k];
            let step = f64::from(s.rate) / f64::from(self.rate);
            let a = from.max(t);
            let b = end.min(t + len);
            for f in a..b {
                let pos = (f - t) as f64 * step;
                let i = pos as usize;
                let fr = (pos - i as f64) as f32;
                let x0 = self.bank.frame(s, i);
                let x1 = self.bank.frame(s, i + 1);
                let x = (x0 + (x1 - x0) * fr) * 0.8;
                let o = start + 2 * (f - from) as usize;
                out[o] += x;
                out[o + 1] += x;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn builtin_plays_and_stops() {
        for program in [0u8, 16, 24, 40, 56, 80, 88, 120] {
            let f = crate::smf::build("t", program, &[(60, 0, 480), (67, 480, 480)]);
            let song = Arc::new(crate::smf::parse(&f).unwrap());
            let mut s = Synth::new(song.clone(), None, 44_100);
            let n = Synth::length(&song, 44_100) as usize;
            let mut out = Vec::new();
            s.render(n, &mut out);
            assert_eq!(out.len(), 2 * n);
            let first = rms(&out[..2 * 22_050]);
            assert!(first > 0.002, "program {program}: {first}");
            assert!(out.iter().all(|v| v.is_finite() && v.abs() < 4.0));
            // Silent at the end of the tail.
            let tail = rms(&out[2 * (n - 2000)..]);
            assert!(tail < 0.01, "program {program}: tail {tail}");
        }
    }

    #[test]
    fn drums_and_skip_agree() {
        let mut f = crate::smf::build("d", 0, &[(36, 0, 240), (42, 240, 240), (38, 480, 240)]);
        // Move the events to channel 10 (status 0x99/0x89).
        for b in f.iter_mut().skip(22) {
            if *b == 0x90 {
                *b = 0x99;
            } else if *b == 0x80 {
                *b = 0x89;
            }
        }
        let song = Arc::new(crate::smf::parse(&f).unwrap());
        assert!(
            song.events.iter().any(|e| e.channel == 9),
            "{:?}",
            song.events
        );
        let mut a = Synth::new(song.clone(), None, 22_050);
        let mut out = Vec::new();
        a.render(30_000, &mut out);
        let r = rms(&out[..4000]);
        assert!(r > 0.01, "{r}");
        let mut b = Synth::new(song, None, 22_050);
        b.skip(10_000);
        let mut tail = Vec::new();
        b.render(20_000, &mut tail);
        let want = &out[20_000..];
        let diff = tail
            .iter()
            .zip(want)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max);
        assert!(diff < 1e-6, "{diff}");
    }

    #[test]
    fn bank_voices_follow_the_keyboard() {
        // One cycle of a 441 Hz sine at 44.1 kHz, looped: key 69 plays it at 441 Hz, key 81
        // an octave up.
        let cycle: Vec<i16> = (0..100)
            .map(|i| ((i as f32 / 100.0 * std::f32::consts::TAU).sin() * 20000.0) as i16)
            .collect();
        let mut sf = crate::sf2::build("b", &[("Sine", 0, 0)], &[("sine", 44_100, 69, &cycle)]);
        // Loop it: sampleModes 1 on the instrument zone (append a generator by hand is
        // awkward; set the loop mode after reading instead).
        let bank = crate::Bank::read(Arc::new(std::mem::take(&mut sf))).unwrap();
        let mut bank = bank;
        for z in bank.presets[0].zones.iter_mut() {
            z.loop_mode = LoopMode::Continuous;
        }
        bank.samples[0].loop_start = 0;
        bank.samples[0].loop_end = 100;
        let bank = Arc::new(bank);
        let f = crate::smf::build("s", 0, &[(81, 0, 960)]);
        let song = Arc::new(crate::smf::parse(&f).unwrap());
        let mut s = Synth::new(song, Some(bank), 44_100);
        let mut out = Vec::new();
        s.render(44_100, &mut out);
        // Count rising zero crossings over the held part: about 882 a second.
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        let part = &left[4410..44_100];
        let ups = part
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        let hz = ups as f32 / (part.len() as f32 / 44_100.0);
        assert!((hz - 882.0).abs() < 10.0, "{hz}");
    }

    /// Notes of 3 s each, two at a time, through a bank of one long sample that never
    /// repeats: any frame lost on the way shows.
    fn long_notes() -> (Arc<Song>, Arc<crate::Bank>) {
        let mut seed = 1u32;
        let mut last = 0.0f32;
        let long: Vec<i16> = (0..5 * 44_100)
            .map(|_| {
                last += 0.05 * (noise(&mut seed) - last);
                (last * 60_000.0) as i16
            })
            .collect();
        let sf = crate::sf2::build("b", &[("Long", 0, 0)], &[("long", 44_100, 60, &long)]);
        let bank = Arc::new(crate::Bank::read(Arc::new(sf)).unwrap());
        // 480 ticks are half a second.
        let notes: Vec<(u8, u32, u32)> = (0..8).map(|k| (55 + k as u8, k * 1440, 2880)).collect();
        let song = crate::smf::parse(&crate::smf::build("l", 0, &notes)).unwrap();
        (Arc::new(song), bank)
    }

    #[test]
    fn a_soundfont_goes_on_the_same_after_a_seek() {
        let (song, bank) = long_notes();
        let mut a = Synth::new(song.clone(), Some(bank.clone()), 44_100);
        let mut out = Vec::new();
        a.render(8 * 44_100, &mut out);
        let to = 4096 * 70;
        let mut b = Synth::new(song, Some(bank), 44_100);
        b.skip(to);
        let mut tail = Vec::new();
        b.render(44_100, &mut tail);
        let want = &out[2 * to as usize..][..tail.len()];
        let diff: Vec<f32> = tail.iter().zip(want).map(|(x, y)| x - y).collect();
        // Only what the room held from long before is missing.
        assert!(rms(want) > 0.01);
        assert!(
            rms(&diff) < 0.01 * rms(want),
            "{} of {}",
            rms(&diff),
            rms(want)
        );
        // A copy kept to seek to goes on from there too.
        let mut c = b.mark();
        let (mut x, mut y) = (Vec::new(), Vec::new());
        b.render(44_100, &mut x);
        c.render(44_100, &mut y);
        let diff: Vec<f32> = x.iter().zip(&y).map(|(x, y)| x - y).collect();
        assert!(rms(&diff) < 0.2 * rms(&x));
    }

    #[test]
    fn a_soundfont_hears_the_controllers() {
        let (song, bank) = long_notes();
        let level = |cc: &[(u8, u8)]| {
            let mut s = Synth::new(song.clone(), Some(bank.clone()), 44_100);
            for &(cc, value) in cc {
                s.control(0, cc, value);
            }
            let mut out = Vec::new();
            s.render(44_100, &mut out);
            let side = |k: usize| rms(&out.iter().skip(k).step_by(2).copied().collect::<Vec<_>>());
            (side(0), side(1))
        };
        // Dry, so that the room does not blur the sides.
        let (l, r) = level(&[(91, 0)]);
        assert!((l / r - 1.0).abs() < 0.01);
        let (half, _) = level(&[(91, 0), (7, 50)]);
        assert!((half / l - 0.25).abs() < 0.01, "{}", half / l);
        let (l, r) = level(&[(91, 0), (10, 127)]);
        assert!(l < 0.05 * r, "{l} {r}");
        assert_eq!(level(&[(91, 0), (11, 0)]), (0.0, 0.0));
    }

    #[test]
    fn sample_list_plays_each() {
        let a: Vec<i16> = vec![10000; 4410];
        let b: Vec<i16> = vec![-10000; 2205];
        let f = crate::sf2::build(
            "b",
            &[("P", 0, 0)],
            &[("a", 44_100, 60, &a), ("b", 22_050, 60, &b)],
        );
        let bank = Arc::new(crate::Bank::read(Arc::new(f)).unwrap());
        let l = SampleList::new(bank, 44_100);
        let starts: Vec<(usize, u64)> = l.starts().collect();
        assert_eq!(starts, vec![(0, 0), (1, 4410 + 11_025)]);
        let mut out = Vec::new();
        l.render(0, l.length() as usize, &mut out);
        assert!(out[2 * 100] > 0.2);
        assert!(out[2 * 6000].abs() < 1e-6);
        assert!(out[2 * (15_435 + 100)] < -0.2);
        let mut part = Vec::new();
        l.render(15_435 + 100, 1, &mut part);
        assert_eq!(part[0], out[2 * (15_435 + 100)]);
    }
}
