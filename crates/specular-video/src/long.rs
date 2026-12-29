//! Films that start to play before all of them has been read.
//!
//! Transport streams, the Blu-ray films made of them, and programme streams have no index:
//! listing their pictures reads every byte, which takes seconds on a fast drive and minutes on
//! a hard disk or over a network. [`Long`] reads the two ends of such a file and a few places
//! between them, enough to tell how long the film is and that its pictures come at an even
//! rate. From then on the film is an even row of frames, and only the stretch being watched is
//! listed ([`Reader`]): on from where it is while it plays, and after a jump from the place in
//! the file the time asked for is found at.
//!
//! A stretch is a run of the file's bytes parsed like a file of its own, so everything the
//! parsers know about these streams holds here too. Files whose clock starts again, or whose
//! pictures do not come evenly, are read whole as before.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use specular_core::Source;

use crate::disc;
use crate::mp4::{AudioTrack, Movie, Sample, VideoTrack};
use crate::{ps, ts};

/// Ticks in a second, in all of these streams.
const SECOND: i64 = 90_000;

/// Which files are worth it, and how much of them is read at a time.
#[derive(Clone, Copy, Debug)]
pub(crate) struct How {
    /// Smaller files are read whole.
    pub least: usize,
    /// So are those that take no longer than this to read.
    pub patience: Duration,
    /// Bytes parsed at a time (more where the key frames are further apart).
    pub slice: usize,
}

impl Default for How {
    fn default() -> How {
        How {
            least: 256 << 20,
            patience: Duration::from_secs(1),
            slice: 8 << 20,
        }
    }
}

/// A slice grows up to this looking for a key frame.
const LARGEST: usize = 256 << 20;

/// The even row of frames: `num / den` ticks each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rate {
    num: i64,
    den: i64,
}

/// Frames a second (over 1000 or 1001) such films are made with.
const RATES: [(i64, i64); 16] = [
    (24_000, 1001),
    (24_000, 1000),
    (25_000, 1000),
    (30_000, 1001),
    (30_000, 1000),
    (48_000, 1001),
    (48_000, 1000),
    (50_000, 1000),
    (60_000, 1001),
    (60_000, 1000),
    (100_000, 1000),
    (120_000, 1001),
    (120_000, 1000),
    (12_500, 1000),
    (15_000, 1001),
    (15_000, 1000),
];

impl Rate {
    fn ticks(self, frames: i64) -> i64 {
        let n = i128::from(frames) * i128::from(self.num);
        let d = i128::from(self.den);
        ((n + d / 2).div_euclid(d)) as i64
    }

    fn frames(self, ticks: i64) -> i64 {
        let n = i128::from(ticks) * i128::from(self.den);
        let d = i128::from(self.num);
        ((n + d / 2).div_euclid(d)) as i64
    }

    /// The usual rate at which frames are about `step` ticks apart.
    fn near(step: f64) -> Rate {
        let far = |(a, b): (i64, i64)| ((b * SECOND) as f64 / a as f64 - step).abs();
        let mut best = RATES[0];
        for r in RATES {
            if far(r) < far(best) {
                best = r;
            }
        }
        Rate {
            num: best.1 * SECOND,
            den: best.0,
        }
    }

    /// The rate of the closest of the frames shown at the ascending `times` (but for a few).
    fn finest(times: &[i64]) -> Option<Rate> {
        let mut steps: Vec<i64> = times.windows(2).map(|w| w[1] - w[0]).collect();
        steps.sort_unstable();
        Some(Rate::near(*steps.get(steps.len() / 10)? as f64))
    }

    /// The rate of the frames shown at the ascending `times`, when each is near its place.
    fn of(times: &[i64]) -> Option<Rate> {
        let (first, last) = (*times.first()?, *times.last()?);
        let n = times.len() as i64 - 1;
        if n < 7 {
            return None;
        }
        let rate = Rate::near((last - first) as f64 / n as f64);
        let step = rate.num as f64 / rate.den as f64;
        // Telecined films hold frames for three and two fields in turn: off by a quarter.
        let even = (0..).zip(times).all(|(k, &t)| {
            let at = first + rate.ticks(k);
            (t - at).abs() as f64 <= step * 0.4 + 1.0
        });
        even.then_some(rate)
    }
}

/// One run of the file's bytes on the film's timeline.
#[derive(Clone, Debug)]
struct Part {
    bytes: Range<usize>,
    /// What plays of it, by its own clock.
    from: i64,
    to: i64,
    /// When it starts, on the line all parts share.
    at: i64,
}

impl Part {
    /// A 33-bit time of the part's own clock on the line all parts share.
    fn line(&self, raw: i64) -> i64 {
        let middle = self.from + (self.to - self.from) / 2;
        ts::unwrap(raw, middle) - self.from + self.at
    }

    fn end(&self) -> i64 {
        self.at + self.to - self.from
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Transport,
    Programme,
}

/// A film too long to be listed whole before it plays.
pub struct Long {
    source: Arc<Source>,
    kind: Kind,
    parts: Vec<Part>,
    /// Only what its times say plays of each part: a Blu-ray disc's clips.
    cut: bool,
    /// The time on the parts' line that is the film's 0.
    origin: i64,
    rate: Rate,
    /// When the first picture is shown, and how long the film is.
    first: i64,
    length: i64,
    /// Frames from one key frame to the next, about.
    every: u32,
    /// How many bytes were needed at a time so far.
    slice: AtomicUsize,
}

impl std::fmt::Debug for Long {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Long")
            .field("parts", &self.parts.len())
            .field("rate", &self.rate)
            .field("frames", &self.frames())
            .finish_non_exhaustive()
    }
}

/// Where listing goes on: a part, the byte to parse from (a key frame before what is wanted, so
/// that nothing is lost at the joint), and the first sample wanted ([`Long::mark`]).
#[derive(Clone, Copy, Debug)]
struct Place {
    part: usize,
    from: usize,
    own: u64,
}

impl Place {
    /// From the byte `from` of a part on.
    fn at(part: usize, from: usize) -> Place {
        Place {
            part,
            from,
            own: (from as u64) << 16,
        }
    }
}

/// A film of which a movie lists only the start.
#[derive(Clone, Debug)]
pub struct Rest {
    pub(crate) long: Arc<Long>,
    next: Option<Place>,
}

impl Rest {
    /// The film goes on being listed after what the movie has of it, with the sound stream
    /// `audio` (the default one when `None`).
    pub(crate) fn reader(&self, audio: Option<u64>) -> Reader {
        Reader {
            long: Arc::clone(&self.long),
            audio,
            place: self.next,
        }
    }
}

/// Lists a film stretch by stretch.
#[derive(Debug)]
pub(crate) struct Reader {
    long: Arc<Long>,
    audio: Option<u64>,
    place: Option<Place>,
}

impl Reader {
    /// The next stretch, its samples where they are in the file and when they are in the film.
    /// `None`: there is no more.
    pub fn next(&mut self) -> Option<Movie> {
        loop {
            let (movie, next) = self.long.piece(self.place?, self.audio);
            self.place = next;
            if movie.is_some() {
                return movie;
            }
        }
    }
}

/// The film in `source` as far as it is listed to begin with, when reading all of it would
/// take long; with the sound stream `audio`.
pub(crate) fn begin(source: &Arc<Source>, audio: Option<u64>) -> Option<Movie> {
    of(source, How::default())?.start(audio)
}

/// [`Long::look`], or what it found the last time: the picture, the sound and the small
/// pictures are opened one after another.
pub(crate) fn of(source: &Arc<Source>, how: How) -> Option<Arc<Long>> {
    if source.bytes().len() < how.least || kind(source.bytes()).is_none() {
        return None;
    }
    type Seen = (Weak<Source>, Option<Weak<Long>>);
    static LAST: Mutex<Option<Seen>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((s, long)) = &*last
        && s.upgrade().is_some_and(|s| Arc::ptr_eq(&s, source))
    {
        match long.as_ref().map(Weak::upgrade) {
            None => return None,
            Some(Some(l)) => return Some(l),
            Some(None) => {}
        }
    }
    let long = Long::look(source, how).map(Arc::new);
    *last = Some((Arc::downgrade(source), long.as_ref().map(Arc::downgrade)));
    long
}

fn kind(data: &[u8]) -> Option<Kind> {
    if ts::sniff(data) {
        Some(Kind::Transport)
    } else if ps::sniff(data) && !ps::bare(data) {
        Some(Kind::Programme)
    } else {
        None
    }
}

/// `bytes` of the file parsed like a file of their own.
fn parse(kind: Kind, bytes: &[u8], audio: Option<u64>) -> Option<Movie> {
    let mut m = match kind {
        Kind::Transport => ts::parse_with(bytes, true, audio),
        Kind::Programme => ps::parse_with(bytes, true, audio),
    }
    .ok()?;
    crate::complete(bytes, &mut m);
    m.video.as_ref().filter(|v| !v.samples.is_empty())?;
    Some(m)
}

/// When the frames of a stretch are shown, without those at its ends whose neighbours are
/// not in it: from the first key frame to the last picture before the last one. (Pictures
/// shown before a key frame may come after it.)
fn shown(bytes: &[u8], v: &VideoTrack) -> Vec<i64> {
    let key = |s: &Sample| s.sync;
    let from = v
        .samples
        .iter()
        .find(|s| s.sync)
        .map_or(i64::MIN, |s| s.cts);
    let last = v.samples.iter().rposition(key).unwrap_or(0);
    let to = v.samples[..last].iter().map(|s| s.cts).max();
    let mut all = crate::play::plain_timeline_in(bytes, v);
    all.retain(|&t| t >= from && to.is_none_or(|to| t <= to));
    if to.is_none() {
        all.truncate(all.len().saturating_sub(8));
    }
    all
}

impl Long {
    /// Looks at the ends of a file and at places between. `None` when it is read whole soon
    /// enough, or has to be.
    fn look(source: &Arc<Source>, how: How) -> Option<Long> {
        let data = source.bytes();
        let kind = kind(data)?;
        // (What is still being fetched comes in the order it is asked for.)
        if specular_core::fill::pending(data) {
            return None;
        }
        let sheet = disc::sheet(data);
        let clips = sheet.as_ref().map_or(&[][..], |s| &s.clips);
        let mut parts = Vec::new();
        for c in clips {
            parts.extend(c.stretches.iter().map(|r| Part {
                bytes: r.clone(),
                from: c.from,
                to: c.to,
                at: c.at,
            }));
        }
        let ranges: Vec<Range<usize>> = match &sheet {
            Some(s) if clips.is_empty() => s.stretches.clone(),
            Some(_) => parts.iter().map(|p| p.bytes.clone()).collect(),
            None => std::iter::once(0..data.len()).collect(),
        };
        let total: usize = ranges.iter().map(|r| r.len()).sum();
        if total < how.least {
            return None;
        }
        // How fast it goes, away from the start (which has been read already).
        let big = ranges.iter().max_by_key(|r| r.len())?;
        let some = how.slice.min(big.len());
        let middle = big.start + (big.len() - some) / 2;
        let clock = Instant::now();
        let _ = parse(kind, piece(data, kind, middle..middle + some)?.1, None);
        let whole = clock.elapsed().as_secs_f64() * total as f64 / some.max(1) as f64;
        if whole < how.patience.as_secs_f64() {
            return None;
        }
        // From a disc's drive less is read at a time.
        let quick = total as f64 / whole > 4e7;
        let slice = if quick || how.least == 0 {
            how.slice
        } else {
            how.slice / 4
        };
        let mut long = Long {
            source: Arc::clone(source),
            kind,
            cut: !parts.is_empty(),
            parts,
            origin: 0,
            rate: Rate { num: 1, den: 1 },
            first: 0,
            length: 0,
            every: 24,
            slice: AtomicUsize::new(slice),
        };
        if long.parts.is_empty() {
            long.lay_out(&ranges, slice)?;
        }
        let (times, span) = long.first_look(slice)?;
        long.rate = long.pace(times, slice, if quick { 8 } else { 3 }, whole > 10.0)?;
        long.every = u32::try_from(long.rate.frames(span)).unwrap_or(1).max(1);
        (long.frames() > 0).then_some(long)
    }

    /// Lines up the runs of the file between which its clock starts again.
    fn lay_out(&mut self, ranges: &[Range<usize>], slice: usize) -> Option<()> {
        // What lies next to each other on a disc goes on, mostly.
        let mut joined: Vec<Range<usize>> = Vec::new();
        for r in ranges {
            match joined.last_mut() {
                Some(l) if l.end == r.start => l.end = r.end,
                _ => joined.push(r.clone()),
            }
        }
        let mut runs = Vec::new();
        for r in joined {
            runs.extend(self.runs(r)?);
        }
        if runs.len() > 64 {
            return None;
        }
        let alone = runs.len() == 1;
        let data = self.source.bytes();
        let look = |r: Range<usize>| parse(self.kind, piece(data, self.kind, r)?.1, None);
        let mut at = 0;
        let mut parts = Vec::new();
        for r in runs {
            let size = slice.min(r.len());
            let ends = (look(r.start..r.start + size), look(r.end - size..r.end));
            let (head, tail) = match ends {
                (Some(h), Some(t)) => (h, t),
                // A scrap without pictures.
                _ if r.len() <= size && !alone => continue,
                _ => return None,
            };
            // One run is all there is, sound before the first picture and after the last one
            // too; several follow each other picture by picture.
            let pictures = |m: &Movie| {
                let v = &m.video.as_ref()?.samples;
                let first = v.iter().map(|s| s.cts).min()?;
                let last = v.iter().map(|s| s.cts + i64::from(s.duration)).max()?;
                Some((m.origin + first, m.origin + last))
            };
            let (mut from, mut to) = (pictures(&head)?.0, pictures(&tail)?.1);
            if alone {
                from = head.origin;
                let sound = tail.audio.iter().flat_map(|a| &a.samples);
                let last = sound.map(|s| s.cts + i64::from(s.duration)).max();
                to = to.max(tail.origin + last.unwrap_or(0));
            }
            let length = (to - from).rem_euclid(ts::WRAP);
            parts.push(Part {
                bytes: r,
                from,
                to: from + length,
                at,
            });
            at += length;
        }
        if at < SECOND {
            return None;
        }
        self.parts = parts;
        Some(())
    }

    /// The runs of `r` in which the clock goes on evenly, as far as looking in many places
    /// tells.
    fn runs(&self, r: Range<usize>) -> Option<Vec<Range<usize>>> {
        const PLACES: usize = 16;
        /// Two places this near, and the clock's step is one.
        const NEAR: usize = 128 << 10;
        let data = self.source.bytes();
        let clock = |at: usize| {
            let bytes = data.get(at..r.end.min(at + (16 << 20)))?;
            match self.kind {
                Kind::Transport => ts::first_time(bytes),
                Kind::Programme => ps::clock_in(bytes, false),
            }
        };
        let step = r.len() / PLACES;
        if step == 0 {
            return Some(vec![r]);
        }
        let seen: Vec<(usize, i64)> = (0..PLACES)
            .map(|k| r.start + step * k)
            .filter_map(|at| Some((at, clock(at)?)))
            .collect();
        // Wrapped round or set back: half the clock's range tells which.
        let since = |a: i64, b: i64| ts::unwrap(b, a) - a;
        let mut steps: Vec<i64> = (seen.windows(2))
            .map(|w| since(w[0].1, w[1].1))
            .filter(|&d| d > 0)
            .collect();
        steps.sort_unstable();
        let Some(&usual) = steps.get(steps.len() / 2) else {
            return Some(vec![r]);
        };
        let usual = usual as f64 / step as f64;
        let mut cuts = Vec::new();
        let mut open: Vec<_> = seen.windows(2).rev().map(|w| (w[0], w[1])).collect();
        let mut looks = 0;
        while let Some((a, b)) = open.pop() {
            let (far, d) = (b.0 - a.0, since(a.1, b.1));
            let fair = usual * far as f64 * 3.0;
            if d >= 0 && (d < 10 * SECOND || d as f64 <= fair) {
                continue;
            }
            if far <= NEAR {
                // Where exactly, only the packs say.
                let cut = match self.kind {
                    Kind::Transport => return None,
                    Kind::Programme => ps::clock_jump(data, a.0..b.0 + NEAR)?,
                };
                cuts.push(cut);
                continue;
            }
            looks += 1;
            if looks > 400 {
                return None;
            }
            let at = a.0 + far / 2;
            let m = (at, clock(at)?);
            open.push((m, b));
            open.push((a, m));
        }
        cuts.dedup();
        let starts: Vec<usize> = std::iter::once(r.start)
            .chain(cuts.iter().copied())
            .collect();
        let ends = cuts.into_iter().chain([r.end]);
        Some(starts.into_iter().zip(ends).map(|(a, b)| a..b).collect())
    }

    /// The film's 0, its first picture and its length; when its first pictures are shown, and
    /// how far apart its key frames are.
    fn first_look(&mut self, slice: usize) -> Option<(Vec<i64>, i64)> {
        let mut size = slice;
        let m = loop {
            let r = self.parts[0].bytes.clone();
            let whole = r.start + size >= r.end;
            let r = r.start..(r.start + size).min(r.end);
            if let Some(m) = self.read(0, r, None) {
                let v = m.video.as_ref()?;
                if whole || v.samples.iter().filter(|s| s.sync).count() > 2 {
                    break m;
                }
            }
            if whole || size >= LARGEST {
                return None;
            }
            size *= 2;
        };
        self.slice.store(size, Ordering::Relaxed);
        let data = self.source.bytes();
        let v = m.video.as_ref()?;
        let sound = m.audio.iter().flat_map(|a| &a.samples);
        self.origin = v.samples.iter().chain(sound).map(|s| s.cts).min()?;
        self.first = crate::play::plain_timeline_in(data, v).first()? - self.origin;
        self.length = self.parts.iter().map(Part::end).max()? - self.origin;
        let keys: Vec<i64> = (v.samples.iter())
            .filter(|s| s.sync)
            .map(|s| s.cts)
            .collect();
        let span = (keys.last()? - keys.first()?) / (keys.len() as i64 - 1).max(1);
        Some((shown(data, v), span))
    }

    /// The rate of the film's pictures, shown at `head` at its start and looked at in some
    /// more places. When it is not the same everywhere (a disc with film and television on
    /// it), that is the finest one if reading all of it would take too long (`patient`):
    /// where they come more slowly, some are held for longer.
    fn pace(&self, head: Vec<i64>, slice: usize, places: usize, patient: bool) -> Option<Rate> {
        // The largest parts; in one alone, places all over it.
        let mut big: Vec<usize> = (0..self.parts.len()).collect();
        big.sort_by_key(|&k| std::cmp::Reverse(self.parts[k].bytes.len()));
        big.truncate(places);
        let each = places / big.len();
        let seen = ts::in_order(4, 0..big.len() * each, |i| {
            let r = &self.parts[big[i / each]].bytes;
            let size = slice.min(r.len());
            let at = r.start + (r.len() - size) / (each + 1) * (i % each + 1);
            let data = self.source.bytes();
            let bytes = piece(data, self.kind, at..at + size)?.1;
            let m = parse(self.kind, bytes, None)?;
            Some(shown(bytes, m.video.as_ref()?))
        });
        let mut all = vec![head];
        all.extend(seen.into_iter().filter_map(|s| s.1));
        // (Too few to tell in a slice of the highest bit rates.)
        all.retain(|t| t.len() >= 8);
        let rates: Vec<_> = all.iter().map(|t| Rate::of(t)).collect();
        let first = *rates.first()?;
        if first.is_some() && rates.iter().all(|r| *r == first) {
            return first;
        }
        let finest = |(r, t): (Option<Rate>, &Vec<i64>)| r.or_else(|| Rate::finest(t));
        (rates.into_iter().zip(&all).filter_map(finest))
            .filter(|_| patient)
            .min_by_key(|r| r.ticks(1000))
    }

    /// How many frames the film has, at its even rate.
    pub fn frames(&self) -> u32 {
        let n = self.rate.frames(self.length - self.first).max(1);
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// Frames from one key frame to the next, about.
    pub(crate) fn every(&self) -> u32 {
        self.every
    }

    /// When frame `n` is shown (ticks from the film's 0).
    pub(crate) fn time(&self, n: u32) -> i64 {
        self.first + self.rate.ticks(i64::from(n))
    }

    /// Half of how long a frame is shown: how far a picture may be from its place.
    pub(crate) fn half(&self) -> i64 {
        self.rate.ticks(1) / 2
    }

    /// How long each frame is shown.
    pub(crate) fn delays(&self) -> Vec<Duration> {
        let at = |n: u32| {
            let ns = i128::from(n) * i128::from(self.rate.num) * 1_000_000_000
                / (i128::from(self.rate.den) * i128::from(SECOND));
            Duration::from_nanos(u64::try_from(ns).unwrap_or(u64::MAX))
        };
        (0..self.frames()).map(|n| at(n + 1) - at(n)).collect()
    }

    /// The bytes `r` of part `k`, their samples where they are in the file, when they are in
    /// the film and only what plays of them.
    fn read(&self, k: usize, r: Range<usize>, audio: Option<u64>) -> Option<Movie> {
        let part = &self.parts[k];
        let (base, bytes) = piece(self.source.bytes(), self.kind, r)?;
        let mut m = parse(self.kind, bytes, audio)?;
        let shift = part.line(m.origin) - self.origin;
        let (from, to) = (part.at - self.origin, part.end() - self.origin);
        let settle = |list: &mut Vec<Sample>| {
            for s in list.iter_mut() {
                s.offset += base as u64;
                s.cts += shift;
                s.dts = (s.dts as i64 + shift).max(0) as u64;
            }
            list.retain(|s| !self.cut || (from..to).contains(&s.cts));
        };
        settle(&mut m.video.as_mut()?.samples);
        if let Some(a) = m.audio.as_mut() {
            settle(&mut a.samples);
        }
        Some(m)
    }

    /// The stretch at `p`, up to a key frame, and where the next one is.
    fn piece(&self, p: Place, audio: Option<u64>) -> (Option<Movie>, Option<Place>) {
        let end = self.parts[p.part].bytes.end;
        let after = (p.part + 1 < self.parts.len())
            .then(|| Place::at(p.part + 1, self.parts[p.part + 1].bytes.start));
        let mut size = self.slice.load(Ordering::Relaxed);
        loop {
            let to = p.from.saturating_add(size).min(end);
            let whole = to == end;
            let read = self.read(p.part, p.from..to, audio);
            // The last key frame with enough after it for the sound around it to be whole.
            let room = to.saturating_sub((size / 8).min(1 << 20));
            let keys: Vec<u64> = (read.iter())
                .filter_map(|m| m.video.as_ref())
                .flat_map(|v| v.samples.iter().filter(|s| s.sync))
                .map(|s| self.mark(s))
                .filter(|&at| at >> 16 < room as u64)
                .collect();
            let cut = keys.last().copied().filter(|&at| at > p.own && !whole);
            if !whole && cut.is_none() {
                if size < LARGEST {
                    size *= 2;
                    self.slice.fetch_max(size, Ordering::Relaxed);
                    continue;
                }
                // Nothing to go by for very long: on behind it.
                return (read, Some(Place::at(p.part, to)));
            }
            let mine = p.own..cut.unwrap_or(u64::MAX);
            let movie = read.and_then(|mut m| {
                let v = m.video.as_mut()?;
                v.samples.retain(|s| mine.contains(&self.mark(s)));
                if let Some(a) = m.audio.as_mut() {
                    a.samples.retain(|s| mine.contains(&self.mark(s)));
                }
                Some(m)
            });
            let next = match cut {
                None => after,
                Some(own) => {
                    let before = keys.len().checked_sub(2);
                    let before = before.map(|k| (keys[k] >> 16) as usize);
                    let from = match self.kind {
                        Kind::Transport => before.unwrap_or(p.from),
                        Kind::Programme => before
                            .and_then(|at| ps::pack_before(self.source.bytes(), at))
                            .unwrap_or(p.from),
                    };
                    Some(Place {
                        part: p.part,
                        from,
                        own,
                    })
                }
            };
            return (movie, next);
        }
    }

    /// Where a sample is in the file: its packet, and how far in that it starts (several
    /// pictures may).
    fn mark(&self, s: &Sample) -> u64 {
        match self.kind {
            Kind::Transport => s.offset << 16,
            Kind::Programme => ps::place_of(s),
        }
    }

    /// The film's start as a movie, with the sound stream `audio`.
    pub(crate) fn start(self: &Arc<Long>, audio: Option<u64>) -> Option<Movie> {
        let from = self.parts[0].bytes.start;
        let mut reader = self.reader(Place::at(0, from), audio);
        let mut m = reader.next()?;
        let length = self.length.max(0) as u64;
        if let Some(v) = m.video.as_mut() {
            v.duration = length;
            v.sample_count = self.frames();
        }
        if let Some(a) = m.audio.as_mut() {
            a.duration = length;
        }
        m.duration_us = Some(length * 100 / 9);
        m.picked = audio;
        m.rest = Some(Rest {
            long: Arc::clone(self),
            next: reader.place,
        });
        Some(m)
    }

    fn reader(self: &Arc<Long>, place: Place, audio: Option<u64>) -> Reader {
        Reader {
            long: Arc::clone(self),
            audio,
            place: Some(place),
        }
    }

    /// The pictures from a key frame shown no later than `t` on, and what comes after them.
    pub(crate) fn pictures(self: &Arc<Long>, t: i64) -> Option<(VideoTrack, Reader)> {
        let (part, mut from) = self.find(t);
        let start = self.parts[part].bytes.start;
        let mut back = self.slice.load(Ordering::Relaxed);
        loop {
            let mut reader = self.reader(Place::at(part, from), None);
            let mut v = reader.next()?.video?;
            let key = v.samples.iter().position(|s| s.sync);
            let served = |k: usize| v.samples[k].cts <= t;
            if key.is_some_and(served) || from <= start {
                v.samples.drain(..key.unwrap_or(0));
                return Some((v, reader));
            }
            from = from.saturating_sub(back).max(start);
            back = back.saturating_mul(2);
        }
    }

    /// The sound from a little before `t` on, and what comes after it.
    pub(crate) fn sound(
        self: &Arc<Long>,
        t: i64,
        audio: Option<u64>,
    ) -> Option<(AudioTrack, Reader)> {
        let (part, from) = self.find(t - 2 * SECOND);
        let mut reader = self.reader(Place::at(part, from), audio);
        let mut a = reader.next()?.audio?;
        while a.samples.last().is_none_or(|s| s.cts <= t) {
            let Some(m) = reader.next() else { break };
            a.samples
                .extend(m.audio.into_iter().flat_map(|a| a.samples));
        }
        Some((a, reader))
    }

    /// The part and a place in the file somewhat before the time `t`.
    fn find(&self, t: i64) -> (usize, usize) {
        let line = t + self.origin;
        let part = self
            .parts
            .iter()
            .rposition(|p| p.at <= line)
            .unwrap_or_default();
        // (Pieces of one clip share its times: the first that reaches it.)
        let part = self.parts[..=part]
            .iter()
            .position(|p| p.at == self.parts[part].at)
            .unwrap_or(part);
        let p = &self.parts[part];
        let least = self.slice.load(Ordering::Relaxed).min(4 << 20);
        let (mut lo, mut hi) = (p.bytes.start, p.bytes.end);
        let (mut lo_at, mut hi_at) = (p.at, p.end());
        for _ in 0..32 {
            let width = hi - lo;
            if width <= least || line - lo_at < 3 * SECOND / 2 {
                break;
            }
            // Where it would be if every second took as many bytes; a second before it.
            let share = (line - lo_at - SECOND) as f64 / (hi_at - lo_at).max(1) as f64;
            let at = lo + (width as f64 * share.clamp(1.0 / 64.0, 63.0 / 64.0)) as usize;
            match self.time_near(part, at) {
                Some(x) if x <= line - SECOND / 2 && x >= lo_at => (lo, lo_at) = (at, x),
                Some(x) => (hi, hi_at) = (at, x.clamp(lo_at, hi_at)),
                None => hi = at,
            }
        }
        (part, lo)
    }

    /// The first picture's time at or after the byte `at` of a part.
    fn time_near(&self, part: usize, at: usize) -> Option<i64> {
        let p = &self.parts[part];
        let bytes = &self.source.bytes()[at..p.bytes.end.min(at + (16 << 20))];
        let raw = match self.kind {
            Kind::Transport => ts::first_time(bytes),
            Kind::Programme => ps::first_time(bytes),
        }?;
        Some(p.line(raw))
    }
}

/// The bytes `r`, from the first one a parser can start at, and where that is.
fn piece(data: &[u8], kind: Kind, r: Range<usize>) -> Option<(usize, &[u8])> {
    let bytes = data.get(r.clone())?;
    specular_core::will_need(bytes);
    let skip = match kind {
        Kind::Transport => 0,
        Kind::Programme => ps::first_pack(bytes)?,
    };
    Some((r.start + skip, &bytes[skip..]))
}

pub(crate) mod words;

#[cfg(test)]
pub(crate) mod tests;
