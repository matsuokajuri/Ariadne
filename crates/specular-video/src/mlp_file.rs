//! Bare Dolby TrueHD and MLP streams (`.thd`, `.mlp`): one track sample a few access units. This
//! crate has no decoder for them; the app may bring one ([`crate::foreign`]).

use crate::mp4::{AudioCodec, AudioTrack, Error, Result, Sample};

/// What a major sync says.
struct Sync {
    truehd: bool,
    channels: u16,
    rate: u32,
    /// Samples in an access unit.
    unit: u32,
}

fn sync(unit: &[u8]) -> Option<Sync> {
    let truehd = match unit.get(4..8)? {
        [0xF8, 0x72, 0x6F, 0xBA] => true,
        [0xF8, 0x72, 0x6F, 0xBB] => false,
        _ => return None,
    };
    let info = u32::from_be_bytes(unit.get(8..12)?.try_into().ok()?);
    let (rate, channels) = if truehd {
        // Bits of L/R, C, LFE, Ls/Rs, the heights, Lc/Rc, Lb/Rb, Cb, Tc, Lsd/Rsd, Lw/Rw,
        // the front height centre and the second LFE.
        const EACH: [u16; 13] = [2, 1, 1, 2, 2, 2, 2, 1, 1, 2, 2, 1, 1];
        let seven = info & 0x1FFF;
        let set = if seven != 0 { seven } else { info >> 15 & 31 };
        let n = (0..13).filter(|i| set >> i & 1 != 0).map(|i| EACH[i]).sum();
        (info >> 28, n)
    } else {
        const OF: [u16; 21] = [
            1, 2, 3, 4, 3, 4, 5, 3, 4, 5, 4, 5, 6, 4, 5, 4, 5, 6, 5, 5, 6,
        ];
        (info >> 20 & 15, *OF.get((info & 31) as usize)?)
    };
    let fold = rate & 7;
    (fold <= 2 && channels > 0).then(|| Sync {
        truehd,
        channels,
        rate: (if rate & 8 != 0 { 44_100 } else { 48_000 }) << fold,
        unit: 40 << fold,
    })
}

/// The bytes of the access unit at the start of `d`.
fn unit_len(d: &[u8]) -> Option<usize> {
    let n = usize::from(u16::from_be_bytes([*d.first()?, *d.get(1)?]) & 0xFFF) * 2;
    (n >= 4).then_some(n)
}

pub(crate) fn sniff(d: &[u8]) -> bool {
    sync(d).is_some() && unit_len(d).is_some()
}

pub(crate) fn track(d: &[u8]) -> Result<AudioTrack> {
    let s = sync(d).ok_or_else(|| Error::Malformed("no TrueHD sync".into()))?;
    let mut samples: Vec<Sample> = Vec::new();
    let (mut at, mut t) = (0, 0);
    while at < d.len() && samples.len() < crate::sound_file::MAX_SAMPLES {
        // A unit lasts 1/1200 s: some forty milliseconds of them.
        let from = at;
        let mut units = 0;
        while units < 48
            && let Some(n) = unit_len(d.get(at..).unwrap_or_default())
            && at + n <= d.len()
        {
            at += n;
            units += 1;
        }
        if units == 0 {
            break;
        }
        let long = units * u64::from(s.unit);
        samples.push(crate::sound_file::sample(from, at - from, t, long));
        t += long;
    }
    let codec = if s.truehd { *b"mlpa" } else { *b"mlp " };
    Ok(crate::sound_file::track(
        AudioCodec::Other(codec, 0),
        s.channels,
        s.rate,
        samples,
    ))
}

/// Fills in a track's channels and rate from its first sync (transport streams don't say).
pub(crate) fn complete(data: &[u8], t: &mut AudioTrack) {
    let found = t.samples.iter().take(300).find_map(|s| {
        let b = t.sample_data(data, s)?;
        // A packet may begin with other units.
        let at = b
            .windows(4)
            .position(|w| matches!(w, [0xF8, 0x72, 0x6F, 0xBA | 0xBB]))?;
        sync(b.get(at.checked_sub(4)?..)?)
    });
    if let Some(s) = found {
        t.channels = s.channels;
        t.sample_rate = s.rate;
    }
}
