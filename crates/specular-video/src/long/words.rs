//! The subtitles, sound tracks and chapters of a film that is listed as it plays.
//!
//! Subtitles are everywhere in such a file, and finding all of them takes reading all of it.
//! [`Along`] reads it in lots: the one being watched first, then those after it, then the rest.
//! What was found so far can be shown at any time.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::{Kind, Long, SECOND, piece};
use crate::extras::{Extras, Packet, TrackInfo};
use crate::{captions, disc, ps, ts};

/// What a lot is longer than its bytes: subtitles that begin in it end there.
const BEYOND: usize = 1 << 20;

/// When a packet is shown, and its bytes.
type Timed = (Option<i64>, Arc<[u8]>);

/// What was found in one lot.
struct Lot {
    /// When its first picture is shown.
    from: i64,
    /// By stream.
    words: BTreeMap<u16, Vec<Timed>>,
    captions: Vec<captions::Frame>,
}

/// Reads a film's subtitles.
pub(crate) struct Along {
    long: Arc<Long>,
    /// The parts of the film and their bytes, in turn.
    lots: Vec<(usize, Range<usize>)>,
    found: Vec<Option<Lot>>,
    /// The programme's map (transport streams), or the size of the pictures.
    map: Vec<u8>,
    size: (u32, u32),
    sound: Vec<TrackInfo>,
    services: Vec<captions::ServiceLang>,
    /// Chapters by the pictures they begin with.
    chapters: BTreeMap<(usize, usize), i64>,
    start_us: i64,
    /// How long the last lot took, for its size (seconds a byte).
    pace: f64,
}

impl Along {
    pub fn new(long: Arc<Long>) -> Along {
        let data = long.source.bytes();
        let size = (4 * long.slice.load(Ordering::Relaxed)).max(1);
        let mut lots = Vec::new();
        for (k, p) in long.parts.iter().enumerate() {
            // Pieces with the same bytes are read once.
            let mut at = p.bytes.start;
            while at < p.bytes.end {
                let mut to = p.bytes.end.min(at + size);
                if p.bytes.end - to < size / 2 {
                    to = p.bytes.end;
                }
                lots.push((k, at..to));
                at = to;
            }
        }
        let mut chapters = BTreeMap::new();
        if let Some(s) = disc::sheet(data).filter(|s| s.kind == disc::Kind::Dvd) {
            for &(k, at, _) in &s.chapters {
                let time = s.stretches.get(k).and_then(|r| long.shown_at(r.start + at));
                chapters.extend(time.map(|t| ((k, at), t * 100 / 9)));
            }
        }
        let (sound, services) = match long.kind {
            Kind::Transport => (ts::audio_tracks(data), ts::caption_services(data)),
            Kind::Programme => (ps::audio_tracks(data), Vec::new()),
        };
        Along {
            found: lots.iter().map(|_| None).collect(),
            lots,
            map: ts::map(data).unwrap_or_default(),
            size: (0, 0),
            sound,
            services,
            chapters,
            start_us: long.time(0) * 100 / 9,
            pace: 0.0,
            long,
        }
    }

    /// How many lots were read, and how many there are.
    pub fn read(&self) -> (usize, usize) {
        let done = self.found.iter().flatten().count();
        (done, self.lots.len())
    }

    /// The lot with what is shown at `t`.
    fn lot_at(&self, t: i64) -> usize {
        let known = |l: &Option<Lot>| l.as_ref().is_some_and(|l| l.from <= t);
        // Soon after a lot that was read: that one, or the one after it.
        if let Some(k) = self.found.iter().rposition(known) {
            let from = self.found[k].as_ref().map_or(0, |l| l.from);
            let next = self.found.get(k + 1).and_then(|l| l.as_ref());
            if next.is_some() || t < from + 60 * SECOND {
                return k;
            }
        }
        let (part, at) = self.long.find(t);
        let here = |(k, r): &(usize, Range<usize>)| *k == part && r.contains(&at);
        self.lots.iter().position(here).unwrap_or(0)
    }

    /// The lot to read next when `t` is being watched, and whether that is the one with it.
    /// `None`: nothing is left to read, or (from a slow disc) nothing for now.
    pub fn next(&self, t: i64) -> Option<(usize, bool)> {
        let here = self.lot_at(t);
        let open = |k: &usize| self.found[*k].is_none();
        let ahead = (here..self.lots.len()).find(open);
        // What is read ahead of a slow disc's film is there when it is played, too; more
        // than a little would keep it from being played.
        if self.pace > 1.0 / 4e7 {
            return ahead.filter(|k| k - here < 4).map(|k| (k, k == here));
        }
        let k = ahead.or_else(|| (0..here).find(open))?;
        Some((k, k == here))
    }

    /// Reads a lot; whether there was anything in it.
    pub fn take(&mut self, k: usize) -> bool {
        let clock = Instant::now();
        let (part, own) = self.lots[k].clone();
        let lot = self.look(part, &own);
        self.pace = clock.elapsed().as_secs_f64() / own.len().max(1) as f64;
        let lot = lot.unwrap_or_else(|| Lot {
            from: i64::MAX,
            words: BTreeMap::new(),
            captions: Vec::new(),
        });
        let some = !lot.captions.is_empty() || lot.words.values().any(|w| !w.is_empty());
        self.found[k] = Some(lot);
        some
    }

    fn look(&mut self, part: usize, own: &Range<usize>) -> Option<Lot> {
        let long = Arc::clone(&self.long);
        let data = long.source.bytes();
        let p = &long.parts[part];
        let r = own.start..p.bytes.end.min(own.end + BEYOND);
        let mut words: BTreeMap<u16, Vec<_>> = BTreeMap::new();
        let (base, bytes) = piece(data, long.kind, r.clone())?;
        let mine = |at: usize| own.contains(&(base + at));
        let inside = |t: i64| !long.cut || (p.from..p.to).contains(&t);
        let film = |t: i64| p.line(t) - long.origin;
        match long.kind {
            Kind::Transport => {
                let w = ts::words(bytes)?;
                for (pid, list) in w.list {
                    let list = list.into_iter().filter(|x| mine(x.at));
                    let list = list.map(|x| (x.time.map(|t| w.origin + t), x.data));
                    let list = list.filter(|x| {
                        let near = |t| ts::unwrap(t, p.from + (p.to - p.from) / 2);
                        x.0.is_none_or(|t| inside(near(t)))
                    });
                    let list = list.map(|(t, d)| (t.map(film), d.into()));
                    words.insert(pid, list.collect());
                }
            }
            Kind::Programme => {
                if let Some(w) = ps::words(bytes) {
                    self.size = w.size;
                    for (sub, list) in w.list {
                        let list = list.into_iter().filter(|x| mine(x.0));
                        let list = list.map(|x| (Some(film(w.origin + x.1)), x.2.into()));
                        words.insert(u16::from(sub), list.collect());
                    }
                }
            }
        }
        let mut movie = long.read(part, r, None)?;
        let v = movie.video.as_mut()?;
        v.samples
            .retain(|s| own.contains(&((long.mark(s) >> 16) as usize)));
        let from = v.samples.iter().map(|s| s.cts).min()?;
        Some(Lot {
            from,
            words,
            captions: captions::in_video(data, &movie),
        })
    }

    /// The film's 0 for the player, in the film's own ticks.
    pub fn film_time(&self, us: i64) -> i64 {
        self.long.time(0) + us * 9 / 100
    }

    /// Everything found so far.
    pub fn extras(&self) -> Extras {
        let more = self.found.iter().any(Option::is_none);
        let mut list: BTreeMap<u16, Vec<Packet>> = BTreeMap::new();
        for lot in self.found.iter().flatten() {
            for (&id, words) in &lot.words {
                let all = list.entry(id).or_default();
                for (t, data) in words {
                    // A packet without a time belongs to the one before.
                    let before = all.last().map_or(0, |p| p.start_us);
                    all.push(Packet {
                        start_us: t.map_or(before, |t| t * 100 / 9),
                        dur_us: None,
                        data: Arc::clone(data),
                    });
                }
            }
        }
        let sheet = disc::sheet(self.long.source.bytes());
        let mut x = Extras {
            audio: self.sound.clone(),
            picture_start_us: self.start_us,
            more,
            ..Extras::default()
        };
        x.subtitles = match self.long.kind {
            Kind::Transport => ts::sub_streams(&self.map, &list, more),
            Kind::Programme => {
                let list = list.into_iter().filter(|l| !l.1.is_empty());
                let stream = |(sub, l): (u16, Vec<Packet>)| {
                    ps::sub_stream(sub as u8, self.size, sheet.as_ref(), l.into_iter())
                };
                list.map(stream).collect()
            }
        };
        if let Some(s) = &sheet {
            crate::extras::of_disc(&mut x, s, |k, at| self.chapters.get(&(k, at)).copied());
        }
        for t in x.audio.iter_mut() {
            t.flags_from_name();
        }
        for s in x.subtitles.iter_mut() {
            s.info.flags_from_name();
        }
        let lots = self.found.iter().flatten();
        let frames = lots.flat_map(|l| l.captions.iter().cloned()).collect();
        x.subtitles
            .extend(captions::streams(frames, &self.services));
        x
    }
}

impl Long {
    /// When the first picture at or after a byte of the file is shown.
    fn shown_at(&self, at: usize) -> Option<i64> {
        let part = self.parts.iter().position(|p| p.bytes.contains(&at))?;
        Some(self.time_near(part, at)? - self.origin)
    }
}

/// Reads the subtitles of `long` for as long as `watched` says what is being watched (µs from
/// the player's 0), telling `say` of all that was found each time there is a good deal more.
pub(crate) fn follow(
    long: Arc<Long>,
    watched: impl Fn() -> Option<i64>,
    mut say: impl FnMut(Extras),
) {
    let mut all = Along::new(long);
    say(all.extras());
    let (mut told, mut new) = (0, false);
    while let Some(us) = watched() {
        let (done, of) = all.read();
        if done == of {
            break;
        }
        let Some((k, here)) = all.next(all.film_time(us)) else {
            if std::mem::take(&mut new) {
                told = done;
                say(all.extras());
            }
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        let clock = Instant::now();
        let some = all.take(k);
        new |= some;
        // What is being watched at once, the rest in ever larger lots.
        if new && (some && here || done + 1 >= told * 3 / 2 + 2) {
            new = false;
            told = done + 1;
            if done + 1 < of {
                say(all.extras());
            }
        }
        // The film comes first.
        std::thread::sleep(clock.elapsed().min(Duration::from_secs(2)));
    }
    if all.read().0 == all.read().1 {
        say(all.extras());
    }
}
