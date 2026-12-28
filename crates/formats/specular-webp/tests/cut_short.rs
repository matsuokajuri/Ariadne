//! Files that end early show the rows (or frames) that are there.

use specular_webp::image::to_rgba;
use specular_webp::{Animation, Decoded, Pixels, WebpImage};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn rows(d: Decoded) -> Vec<Vec<u8>> {
    let Pixels::Rgba(p) = to_rgba(d).pixels else {
        unreachable!()
    };
    p.data.chunks(p.stride).map(<[u8]>::to_vec).collect()
}

/// Cuts a still image at every length: the rows said to be there are the whole image's
/// (the `margin` above the last may differ: filters reach across), and the rest is one
/// colour. Longer files never show less. How many of the lengths showed something.
fn check(name: &str, margin: usize) -> usize {
    let file = data(name);
    let whole = WebpImage::parse(&file[..]).unwrap();
    assert!(!whole.is_cut());
    let whole = whole.decode(1, false).unwrap();
    assert_eq!(whole.rows, whole.height);
    let whole = rows(whole);
    let (mut last, mut shown) = (0, 0);
    for n in 0..file.len() {
        let Ok(image) = WebpImage::parse(&file[..n]) else {
            continue;
        };
        let mut got = Vec::new();
        for parallel in [false, true] {
            if let Ok(d) = image.decode(1, parallel) {
                assert!(d.rows >= last && d.rows > 0, "{name} at {n}: {}", d.rows);
                last = d.rows;
                let there = d.rows as usize;
                let r = rows(d);
                for y in 0..there.saturating_sub(margin) {
                    assert_eq!(r[y], whole[y], "{name} at {n}, row {y}");
                }
                if there + 1 < whole.len() {
                    let rest = r[there + 1..].concat();
                    assert!(rest.chunks(4).all(|p| p == &rest[..4]), "{name} at {n}");
                }
                got.push(r);
            }
        }
        assert!(got.is_empty() || got[0] == got[1], "{name} at {n}");
        shown += usize::from(!got.is_empty());
        if !got.is_empty() {
            assert_eq!(image.decode(2, true).unwrap().rows, last);
        }
    }
    shown
}

#[test]
fn lossy_stills() {
    let mut shown = 0;
    for name in [
        "lossy-f100-67x45.webp",
        "lossy-nofilter-160x96.webp",
        "lossy-q95-33x200.webp",
        "lossy-simple-160x96.webp",
        "lossy-strong-67x45.webp",
    ] {
        shown += check(&format!("tests/data/{name}"), 8);
    }
    assert!(shown > 1000, "{shown}");
}

#[test]
fn lossless_and_clear_stills() {
    assert!(check("tests/data/lossless-cut-48x64.webp", 0) > 1000);
    assert!(check("tests/data/lossless-palette-61x50.webp", 0) > 50);
    assert!(check("tests/data/alpha-cut-80x90.webp", 8) > 1000);
}

#[test]
fn animations_keep_their_whole_frames() {
    for name in ["anim-lossless.webp", "anim-lossy.webp", "anim-mixed.webp"] {
        let file = data(&format!("tests/data/{name}"));
        let frames = |b: &[u8]| -> Option<Vec<Decoded>> {
            let mut a = Animation::new(b.to_vec()).ok()?;
            let mut out = Vec::new();
            while let Some(f) = a.next_frame() {
                out.push(f.ok()?.image);
            }
            Some(out)
        };
        let whole = frames(&file).unwrap();
        let mut most = 0;
        for n in 0..file.len() {
            let Some(got) = frames(&file[..n]) else {
                continue;
            };
            assert!(!got.is_empty() && got.len() >= most, "{name} at {n}");
            most = got.len();
            let info = WebpImage::parse(&file[..n]).unwrap();
            assert_eq!(info.info().frame_count as usize, got.len());
            for (i, (a, b)) in got.into_iter().zip(&whole).enumerate() {
                let there = a.rows;
                assert!(i == 0 || there == a.height);
                if there == a.height {
                    assert!(rows(a) == rows(b.clone()), "{name} at {n}, frame {i}");
                }
            }
        }
        assert!(most + 1 >= whole.len(), "{name}: {most}");
    }
}
