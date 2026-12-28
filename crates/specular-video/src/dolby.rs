//! Dolby Vision's configuration record (`dvcC`, `dvvC`, `dvwC` in MP4 and Matroska, the
//! 0xB0 descriptor in transport streams): which profile a stream is, and whether its base
//! layer is a picture by itself.

use crate::mp4::{Codec, VideoTrack};

mod paint;
mod rpu;

pub(crate) use paint::{Painter, Sited};
use rpu::{Rpu, Shape};

/// A stream's profile and what its base layer is compatible with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dolby {
    pub profile: u8,
    /// 0: nothing; 1: HDR10; 2: SDR; 4: HLG; 6: Ultra HD Blu-ray's HDR10.
    pub base: Option<u8>,
}

impl Dolby {
    pub(crate) fn read(b: &[u8]) -> Option<Dolby> {
        let bits = u16::from_be_bytes([*b.get(2)?, *b.get(3)?]);
        Some(Dolby {
            profile: (bits >> 9) as u8,
            base: b.get(4).map(|c| c >> 4),
        })
    }

    /// The base layer's colours are Dolby's own (IPT), without the usual meaning.
    pub fn own_colours(self) -> bool {
        self.profile == 5 || self.base == Some(0) && matches!(self.profile, 8 | 10)
    }
}

/// How far back the curves a picture shares with an earlier one are looked for.
const BACK: usize = 600;

/// The metadata of a sample of `track`.
fn metadata(track: &VideoTrack, data: &[u8], sample: usize) -> Option<Rpu> {
    let s = track.sample_data(data, track.samples.get(sample)?)?;
    match track.codec? {
        Codec::Hevc => rpu::in_hevc(&s, usize::from(*track.config.get(21)? & 3) + 1),
        Codec::Av1 => rpu::in_av1(&s),
        _ => None,
    }
}

/// Whether the stream's first pictures say how to get from Dolby's colours to ordinary ones.
pub(crate) fn told(track: &VideoTrack, data: &[u8]) -> bool {
    (0..track.samples.len().min(8))
        .any(|i| metadata(track, data, i).is_some_and(|r| matches!(r.shape, Shape::Own(..))))
}

impl Painter {
    /// Takes the metadata of the picture in a sample, shown next.
    pub(crate) fn picture(&mut self, track: &VideoTrack, data: &[u8], sample: usize) {
        self.take(metadata(track, data, sample), |id| {
            (sample.saturating_sub(BACK)..sample).rev().find_map(|i| {
                match metadata(track, data, i)?.shape {
                    Shape::Own(n, curves) if n == id => Some(curves),
                    _ => None,
                }
            })
        });
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod records {
    use super::*;

    #[test]
    fn profiles() {
        let five = Dolby::read(&[1, 0, 0x0A, 0x0D, 0, 0]).unwrap();
        assert_eq!((five.profile, five.own_colours()), (5, true));
        // iPhone: profile 8.4, HLG underneath.
        let phone = Dolby::read(&[1, 0, 0x10, 0x25, 0x40, 0]).unwrap();
        assert_eq!((phone.profile, phone.base), (8, Some(4)));
        assert!(!phone.own_colours());
        assert_eq!(Dolby::read(&[1, 0, 0x0A]), None);
    }
}
