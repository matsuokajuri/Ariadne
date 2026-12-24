//! AV1 and VP9 video (made by ffmpeg from its test source, a keyframe a second, hidden
//! frames between): the hardware decoder shows what the software one does, sample for sample,
//! and any frame seeked to is the one playing reaches.

#![allow(clippy::disallowed_methods)]

use std::path::Path;
use std::sync::Arc;

use specular_core::{CancelToken, Source};
use specular_decode::{Format, Frames};
use specular_video::play::VideoFrames;

const CLIPS: [(&str, Format); 4] = [
    ("av1-8.mp4", Format::Mp4),
    ("av1-10-grain.mkv", Format::Matroska),
    ("vp9.webm", Format::WebM),
    ("vp9-10.webm", Format::WebM),
];

fn open(name: &str, format: Format) -> VideoFrames {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/small")
        .join(name);
    let s = specular_video::session::open(Arc::new(Source::open(&path).unwrap()), format).unwrap();
    s.video_frames().unwrap()
}

type Planes = Vec<Vec<u8>>;

fn next(f: &mut VideoFrames) -> Option<(u32, Planes)> {
    let f = f.next_frame(&CancelToken::new())?.unwrap();
    let planes = f.raster.planes.iter().map(|p| p.data.to_vec()).collect();
    Some((f.index, planes))
}

fn whole(f: &mut VideoFrames) -> Vec<Planes> {
    let mut all = Vec::new();
    while let Some((i, p)) = next(f) {
        assert_eq!(i as usize, all.len());
        all.push(p);
    }
    all
}

/// One test: the switch is the process's.
#[test]
fn hardware_and_software_agree_wherever_playing_starts() {
    for (name, format) in CLIPS {
        specular_hwdec::set_enabled(false);
        let mut soft = open(name, format);
        assert_eq!(soft.backend(), "software");
        let all = whole(&mut soft);
        assert_eq!(all.len(), 60, "{name}");
        specular_hwdec::set_enabled(true);
        let mut hard = open(name, format);
        let got = whole(&mut hard);
        // (Without a decoder for the codec this is the software one again.)
        eprintln!("{name}: {}", hard.backend());
        assert_eq!(got.len(), all.len(), "{name}");
        for (i, (a, b)) in got.iter().zip(&all).enumerate() {
            assert!(a == b, "{name}: frame {i} differs ({})", hard.backend());
        }
        for f in [&mut soft, &mut hard] {
            // Back and forth: within a second, over a keyframe, the last frame, the first.
            for to in [59, 0, 30, 31, 29, 58, 59, 24, 26, 25, 50, 10, 11, 57] {
                assert!(f.seek(to).unwrap());
                for k in to..(to + 3).min(60) {
                    let (i, p) = next(f).unwrap();
                    assert_eq!(i, k, "{name}: seek to {to}");
                    assert!(
                        p == all[k as usize],
                        "{name}: frame {k} after a seek to {to}"
                    );
                }
            }
        }
    }
}
