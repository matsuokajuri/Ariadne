//! Dolby Vision's configuration record (`dvcC`, `dvvC`, `dvwC` in MP4 and Matroska, the
//! 0xB0 descriptor in transport streams): which profile a stream is, and whether its base
//! layer is a picture by itself.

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

#[cfg(test)]
mod tests {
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
