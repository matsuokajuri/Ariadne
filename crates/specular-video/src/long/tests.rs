//! A film listed as it plays has the pictures and the sound it has when it is read whole.

use std::sync::Arc;
use std::time::Duration;

use specular_core::{CancelToken, Source};
use specular_decode::Frames;

use super::words::Along;
use super::{How, Long, Place, parse};
use crate::mp4::{Movie, Sample};
use crate::play::{Clip, VideoFrames};

/// Small stretches of small files.
const HOW: How = How {
    least: 0,
    patience: Duration::ZERO,
    slice: 24 << 10,
};

/// 16 seconds each: H.264 with open groups of pictures and AAC; MPEG-2 with 29.97 frames a
/// second and MP2, in packs; interlaced H.264 and AC-3 in Blu-ray's packets.
const FILMS: [(&str, &[u8]); 3] = [
    ("avc.ts", include_bytes!("../../tests/data/long/avc.ts.gz")),
    (
        "mpeg2.vob",
        include_bytes!("../../tests/data/long/mpeg2.vob.gz"),
    ),
    (
        "fields.m2ts",
        include_bytes!("../../tests/data/long/fields.m2ts.gz"),
    ),
];

/// Each film with its movie read whole and as far as it is listed to begin with.
pub(crate) fn films() -> Vec<(&'static str, Arc<Source>, Movie, Movie)> {
    FILMS
        .iter()
        .map(|&(name, gz)| {
            let data = specular_png::inflate_gzip(gz, 16 << 20).unwrap();
            let source = Arc::new(Source::from_vec(name, data));
            let long = Arc::new(Long::look(&source, HOW).expect(name));
            let whole = parse(long.kind, source.bytes(), None).unwrap();
            let start = long.start(None).unwrap();
            (name, source, whole, start)
        })
        .collect()
}

fn long(m: &Movie) -> &Arc<Long> {
    &m.rest.as_ref().unwrap().long
}

/// (When a picture is decoded is made up where the stream does not say.)
fn same(name: &str, a: &[Sample], b: &[Sample]) {
    let key = |s: &Sample| (s.offset, s.size, s.cts, s.sync);
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        assert_eq!(key(a), key(b), "{name} {i}");
    }
}

#[test]
fn the_stretches_make_the_whole() {
    for (name, _, whole, start) in films() {
        let (v, a) = (whole.video.unwrap(), whole.audio.unwrap());
        assert!(start.video.as_ref().unwrap().samples.len() < v.samples.len() / 2);
        let l = long(&start);
        let rate = if name == "mpeg2.vob" { 3003 } else { 3600 };
        assert_eq!(l.rate.ticks(1), rate, "{name}");
        let (n, all) = (l.frames() as usize, crate::play::plain_timeline(&v).len());
        let frames = if name == "fields.m2ts" { 400 } else { all };
        assert!((frames..frames + 10).contains(&n), "{name}: {n} {frames}");

        let (mut pictures, mut sound) = (
            start.video.as_ref().unwrap().samples.clone(),
            start.audio.as_ref().unwrap().samples.clone(),
        );
        let mut rest = start.rest.as_ref().unwrap().reader(None);
        while let Some(m) = rest.next() {
            pictures.extend(m.video.unwrap().samples);
            sound.extend(m.audio.into_iter().flat_map(|a| a.samples));
        }
        assert_eq!(pictures.len(), v.samples.len(), "{name}");
        assert_eq!(sound.len(), a.samples.len(), "{name}");
        same(name, &pictures, &v.samples);
        same(name, &sound, &a.samples);
    }
}

#[test]
fn a_place_is_found_by_its_time() {
    for (name, _, whole, start) in films() {
        let (v, a) = (whole.video.unwrap(), whole.audio.unwrap());
        let l = long(&start);
        for k in 0..32 {
            let t = k * 45_000 + 1234;
            let (got, _) = l.pictures(t).unwrap();
            let first = got.samples[0];
            assert!(first.sync, "{name} {t}");
            assert!(first.cts <= t || k == 0, "{name} {t}: {}", first.cts);
            let at = v.samples.iter().position(|s| s.offset == first.offset);
            // (Those shown before the key frame need what comes before it.)
            let after = |all: &[Sample]| -> Vec<Sample> {
                let all = all.iter().filter(|s| s.cts >= first.cts);
                all.copied().collect()
            };
            same(
                name,
                &after(&got.samples),
                &after(&v.samples[at.unwrap()..]),
            );

            let (got, _) = l.sound(t, None).unwrap();
            let first = got.samples[0];
            assert!(first.cts <= t || k < 5, "{name} {t}: {}", first.cts);
            assert!(got.samples.last().unwrap().cts > t || k > 30);
            let at = a.samples.iter().position(|s| s.offset == first.offset);
            same(name, &got.samples, &a.samples[at.unwrap()..]);
        }
    }
}

/// Bytes that do not matter: a place in the middle of a packet is one to start at too.
#[test]
fn any_byte_is_a_place_to_start() {
    let (_, _, whole, start) = films().remove(0);
    let v = whole.video.unwrap();
    let l = long(&start);
    for from in (5000..60_000).step_by(7777) {
        let (m, next) = l.piece(Place::at(0, from), None);
        let got = m.unwrap().video.unwrap().samples;
        let at = v.samples.iter().position(|s| s.offset == got[0].offset);
        same("middle", &got, &v.samples[at.unwrap()..]);
        assert!(next.unwrap().own >> 16 > from as u64);
    }
}

fn picture(f: &mut VideoFrames) -> Option<(u32, Vec<u8>)> {
    let f = f.next_frame(&CancelToken::new())?.unwrap();
    Some((f.index, f.raster.planes[0].data.clone()))
}

#[test]
fn it_shows_the_same_pictures() {
    for (name, source, whole, start) in films() {
        let open = |m: Movie| {
            let clip = Clip::from_source(Arc::clone(&source), m).unwrap();
            clip.plain_frames().unwrap()
        };
        let ((mut a, all), (mut b, info)) = (open(whole), open(start));
        let count = all.frame_count.unwrap();
        assert!(info.frame_count.unwrap() >= count, "{name}");
        assert_eq!(a.first_frame_us(), b.first_frame_us(), "{name}");
        for n in 0..count {
            assert!(picture(&mut a) == picture(&mut b), "{name} {n}");
        }
        // The sound goes on a little longer: the last picture stays.
        while picture(&mut b).is_some() {}
        for n in [200, 13, 14, 60, 399, 0, 350, 100, 111, 398, 250] {
            let n = n.min(count - 1);
            assert!(a.seek(n).unwrap() && b.seek(n).unwrap());
            for k in 0..3 {
                let (x, y) = (picture(&mut a), picture(&mut b));
                assert!(x.is_none() || x == y, "{name} {n}+{k}");
            }
        }
        b.rewind().unwrap();
        assert_eq!(picture(&mut b).unwrap().0, 0);
        assert_eq!(
            b.delays().unwrap().len(),
            info.frame_count.unwrap() as usize
        );
        assert!(b.sync_frames().unwrap().len() > 8);
    }
}

/// What a film that starts to play before it is read has in all, next to what it has when
/// it is read whole: the same pictures and sounds, no more than `off` ticks from their times.
pub(crate) fn compare(name: &str, source: &Arc<Source>, off: i64) {
    let whole = crate::parse_movie(source.bytes(), true).unwrap();
    let long = Arc::new(Long::look(source, HOW).expect(name));
    let start = long.start(None).unwrap();
    let (mut pictures, mut sound) = (Vec::new(), Vec::new());
    let mut rest = start.rest.as_ref().unwrap().reader(None);
    let mut next = Some(start);
    while let Some(m) = next {
        pictures.extend(m.video.unwrap().samples);
        sound.extend(m.audio.into_iter().flat_map(|a| a.samples));
        next = rest.next();
    }
    let v = whole.video.unwrap();
    for (what, a, b) in [
        ("picture", &pictures, &v.samples),
        ("sound", &sound, &whole.audio.unwrap().samples),
    ] {
        assert!(
            a.len().abs_diff(b.len()) < 3,
            "{name}: {what} {} {}",
            a.len(),
            b.len()
        );
        for (i, (a, b)) in a.iter().zip(b.iter()).enumerate() {
            let near = (a.cts - b.cts).abs() <= off;
            assert!(near, "{name}: {what} {i} at {} for {}", a.cts, b.cts);
            assert_eq!((a.offset, a.size), (b.offset, b.size), "{name}: {what} {i}");
        }
    }
    let frames = crate::play::plain_timeline(&v).len();
    assert!(
        long.frames().abs_diff(frames as u32) < 10,
        "{name}: {frames}"
    );
}

/// A programme stream whose clock starts again goes on where it was; a transport stream
/// whose clock does is read whole.
#[test]
fn two_films_in_one_file() {
    let twice = |name: &str| {
        let gz = FILMS.iter().find(|f| f.0 == name).unwrap().1;
        let data = specular_png::inflate_gzip(gz, 16 << 20).unwrap();
        Arc::new(Source::from_vec(name, [&data[..], &data].concat()))
    };
    assert!(Long::look(&twice("avc.ts"), HOW).is_none());
    let two = twice("mpeg2.vob");
    assert_eq!(Long::look(&two, HOW).unwrap().parts.len(), 2);
    compare("mpeg2.vob twice", &two, 1000);
}

/// Whatever is read first, in the end the subtitles are those of the whole film.
#[test]
fn its_subtitles_are_found_bit_by_bit() {
    for (name, source, _, start) in films() {
        let whole = crate::extras::read(source.bytes());
        let mut along = Along::new(Arc::clone(long(&start)));
        // At once: which there are, without a word of them.
        let first = along.extras();
        assert!(first.more, "{name}");
        assert_eq!(first.picture_start_us, whole.picture_start_us, "{name}");
        if name == "fields.m2ts" {
            assert_eq!(first.subtitles.len(), 2);
            assert!(first.subtitles.iter().all(|s| s.packets.is_empty()));
        }
        let at = along.film_time(9_000_000);
        let mut lots = 0;
        while let Some((k, here)) = along.next(at) {
            along.take(k);
            lots += 1;
            assert_eq!(here, lots == 1, "{name}");
            // What is being watched, and what comes next.
            if lots == 2 && name != "avc.ts" {
                let near = 9_000_000..11_000_000;
                let x = along.extras();
                let mut times = x.subtitles[0].packets.iter().map(|p| p.start_us);
                assert!(times.any(|t| near.contains(&t)), "{name}");
            }
        }
        assert_eq!(along.read().0, along.read().1);
        assert_eq!(along.extras(), whole, "{name}");
        assert_eq!(whole.subtitles.len(), if name == "avc.ts" { 0 } else { 2 });
    }
}

/// Film and television in turn, as American discs have it: the finer rate holds both.
#[test]
fn uneven_rates_find_a_grid() {
    let tv: Vec<i64> = (0..60).map(|k| k * 3003).collect();
    let film: Vec<i64> = (0..60).map(|k| (k * 15_015 + 2) / 4).collect();
    let pulled: Vec<i64> = (0..60).map(|k| k / 2 * 15_015 / 2 + k % 2 * 4504).collect();
    let rate = |t: &[i64]| super::Rate::of(t).map(|r| (r.den, r.num / 90_000));
    assert_eq!(rate(&tv), Some((30_000, 1001)));
    assert_eq!(rate(&film), Some((24_000, 1001)));
    assert_eq!(rate(&pulled), Some((24_000, 1001)));
    let mixed: Vec<i64> = tv
        .iter()
        .copied()
        .chain(film.iter().map(|t| t + 180_180))
        .collect();
    assert_eq!(rate(&mixed), None);
    let finest = super::Rate::finest(&mixed).unwrap();
    assert_eq!((finest.den, finest.num / 90_000), (30_000, 1001));
}
