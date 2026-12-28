//! CZI: files built here (mosaics, pyramids, scenes, codings, damage), and ZEN's own from
//! SPECULAR_CZI_SAMPLES (pylibCZIrw's test_data) against an independent decode.

#[path = "support/czi_writer.rs"]
mod czi_writer;

use czi_writer::{Doc, Tile};
use specular_micro::czi::{self, Coding, Czi, Pixel, Rect, Region, Values};
use specular_micro::{Error, Sample};

const NAN: f32 = f32::NAN;

/// A tile of one value everywhere.
fn flat(x: i32, y: i32, (w, h): (i32, i32), v: u8, dims: &[(char, i32)]) -> Tile {
    Tile {
        x,
        y,
        size: (w, h),
        dims: dims.to_vec(),
        data: vec![v; (w * h) as usize],
        ..Tile::default()
    }
}

fn doc(tiles: Vec<Tile>) -> Doc {
    Doc {
        tiles,
        id: 1,
        primary: 1,
        ..Doc::default()
    }
}

/// A region at the document's own size.
fn region(r: Rect, at: czi::Coords, scale: u32) -> Region<'static> {
    Region {
        at,
        x: r.x.into(),
        y: r.y.into(),
        width: r.w.div_ceil(scale),
        height: r.h.div_ceil(scale),
        scale,
        cancel: None,
        parallel: false,
    }
}

fn whole(c: &Czi, f: &[u8], given: &[(u8, i32)], scale: u32) -> Values<f32> {
    let r = region(c.bounds, c.at(given), scale);
    let one = c.channel(&[f], &r, 0).unwrap();
    // On every core: the same.
    let many = c
        .channel(
            &[f],
            &Region {
                parallel: true,
                ..r
            },
            0,
        )
        .unwrap();
    same(&one.data, &many.data);
    one
}

#[track_caller]
fn same(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        assert!(a == b || a.is_nan() && b.is_nan(), "{i}: {a} {b}");
    }
}

fn noise(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[test]
fn mosaics_are_laid_in_mosaic_order() {
    // The tile on top comes first in the file; the corner at the lower right is empty.
    let d = doc(vec![
        flat(-2, -1, (4, 3), 9, &[('C', 0), ('M', 7)]),
        flat(-4, -3, (4, 4), 5, &[('C', 0), ('M', 1)]),
        flat(0, -3, (3, 2), 6, &[('C', 0), ('M', 2)]),
        // Without an index: at the bottom.
        flat(-4, -3, (4, 4), 1, &[('C', 0)]),
    ]);
    let f = d.write();
    let c = czi::parse(&[&f]).unwrap();
    assert_eq!(
        c.bounds,
        Rect {
            x: -4,
            y: -3,
            w: 7,
            h: 5
        }
    );
    assert_eq!(c.mosaic, Some((1, 7)));
    assert_eq!((c.subblocks, c.unreadable, c.rebuilt), (4, 0, false));
    let v = whole(&c, &f, &[], 1);
    assert!(!v.truncated);
    #[rustfmt::skip]
    let want = [
        5., 5., 5., 5., 6., 6., 6.,
        5., 5., 5., 5., 6., 6., 6.,
        5., 5., 9., 9., 9., 9., NAN,
        5., 5., 9., 9., 9., 9., NAN,
        NAN, NAN, 9., 9., 9., 9., NAN,
    ];
    same(&v.data, &want);
    // Beyond every tile.
    let far = Region {
        x: 1 << 33,
        y: -(1 << 33),
        ..region(c.bounds, c.at(&[]), 1)
    };
    let v = c.channel(&[&f], &far, 0).unwrap();
    assert!(v.data.iter().all(|v| v.is_nan()) && !v.truncated);
}

#[test]
fn dimensions_scenes_and_channels() {
    let mut tiles = Vec::new();
    for (s, x) in [(2, 0), (5, 100)] {
        for c in 0..2 {
            for z in 0..3 {
                let v = (s * 10 + c * 5 + z) as u8;
                let mut t = flat(x, s, (8, 4), v, &[('Z', z - 1), ('C', c), ('S', s)]);
                if c == 1 {
                    t.pixel = 1;
                    t.data = t.data.iter().flat_map(|v| [*v, 1]).collect();
                }
                tiles.push(t);
            }
        }
    }
    let f = doc(tiles).write();
    let c = czi::parse(&[&f]).unwrap();
    let dims: Vec<_> = c.dims.iter().map(|d| (d.letter, d.start, d.size)).collect();
    assert_eq!(dims, [(b'Z', -1, 3), (b'C', 0, 2), (b'S', 2, 4)]);
    let scenes: Vec<_> = c.scenes.iter().map(|s| (s.index, s.bounds.x)).collect();
    assert_eq!(scenes, [(2, 0), (5, 100)]);
    assert_eq!((c.bounds.w, c.bounds.h), (108, 7));
    let pixels: Vec<_> = c.channels.iter().map(|c| c.pixel).collect();
    assert_eq!(pixels, [Some(Pixel::Gray8), Some(Pixel::Gray16)]);
    assert_eq!(c.pixels, [(Pixel::Gray8, 6), (Pixel::Gray16, 6)]);
    for s in &c.scenes {
        for ch in 0..2 {
            for z in 0..3 {
                let at = c.at(&[(b'S', s.index), (b'C', ch), (b'Z', z - 1)]);
                let v = c.channel(&[&f], &region(s.bounds, at, 1), 0).unwrap();
                let want = (s.index * 10 + ch * 5 + z + 256 * ch) as f32;
                same(&v.data, &[want; 32]);
            }
        }
    }
    // A plane nothing was recorded for.
    let at = c.at(&[(b'S', 3)]);
    let v = c.channel(&[&f], &region(c.bounds, at, 1), 0).unwrap();
    assert!(v.data.iter().all(|v| v.is_nan()));
}

/// Reading without a pyramid at 1/2, 1/3 and 1/4 is the average of each block, partial blocks
/// at the edges included, whatever tiles the picture is cut into.
#[test]
fn reductions_average_what_is_there() {
    let (w, h) = (53, 37);
    let mut seed = 5;
    let picture: Vec<u8> = (0..w * h).map(|_| noise(&mut seed) as u8).collect();
    let tile = |x: i32, y: i32, tw: i32, th: i32| Tile {
        x: x - 7,
        y: y + 3,
        size: (tw, th),
        data: (y..y + th)
            .flat_map(|y| (x..x + tw).map(move |x| (x, y)))
            .map(|(x, y)| picture[(y * w + x) as usize])
            .collect(),
        ..Tile::default()
    };
    // Cut where no block of 2, 3 or 4 is split.
    let cut = [tile(0, 0, 24, 12), tile(24, 0, 29, 12), tile(0, 12, 53, 25)];
    for tiles in [vec![tile(0, 0, w, h)], cut.to_vec()] {
        let f = doc(tiles).write();
        let c = czi::parse(&[&f]).unwrap();
        for s in [1, 2, 3, 4] {
            let v = whole(&c, &f, &[], s as u32);
            let mut want = Vec::new();
            for y in (0..h).step_by(s) {
                for x in (0..w).step_by(s) {
                    let (mut sum, mut n) = (0., 0.);
                    for y in y..(y + s as i32).min(h) {
                        for x in x..(x + s as i32).min(w) {
                            sum += f32::from(picture[(y * w + x) as usize]);
                            n += 1.;
                        }
                    }
                    want.push(sum / n);
                }
            }
            same(&v.data, &want);
        }
    }
}

/// A 200 × 90 picture of value 1 with levels of value 10, 20... at the given factors, in tiles
/// of 32 stored pixels, their stored size rounded up or down.
fn pyramid(factors: &[i32], up: bool) -> Vec<Tile> {
    let (w, h) = (200, 90);
    let mut tiles = vec![flat(5, 5, (w, h), 1, &[('M', 0)])];
    for (k, d) in factors.iter().enumerate() {
        for y in (0..h).step_by(32 * *d as usize) {
            for x in (0..w).step_by(32 * *d as usize) {
                let size = ((w - x).min(32 * d), (h - y).min(32 * d));
                let round = |n: i32| (if up { (n + d - 1) / d } else { n / d }).max(1);
                let stored = (round(size.0), round(size.1));
                tiles.push(Tile {
                    x: x + 5,
                    y: y + 5,
                    size,
                    stored: Some(stored),
                    data: vec![k as u8 * 10 + 10; (stored.0 * stored.1) as usize],
                    ..Tile::default()
                });
            }
        }
    }
    tiles
}

#[test]
fn pyramids_serve_the_level_each_scale_needs() {
    for up in [false, true] {
        for (factors, serve) in [
            (
                &[2, 4, 8][..],
                &[(1, 1.), (2, 10.), (4, 20.), (8, 30.), (16, 30.)][..],
            ),
            // Three between levels: a scale between two is reduced from the finer one.
            (&[3, 9], &[(1, 1.), (2, 1.), (4, 10.), (8, 10.), (16, 20.)]),
        ] {
            let f = doc(pyramid(factors, up)).write();
            let c = czi::parse(&[&f]).unwrap();
            assert_eq!(c.bounds.w, 200);
            let want: Vec<f64> = factors.iter().map(|d| f64::from(*d)).collect();
            assert_eq!(c.pyramid(None), want);
            for &(scale, v) in serve {
                let got = whole(&c, &f, &[], scale);
                assert!(got.data.iter().all(|g| *g == v), "{factors:?} 1/{scale}");
            }
        }
    }
    // A level that was not finished is left alone.
    let mut tiles = pyramid(&[2, 4], true);
    tiles.pop();
    let f = doc(tiles).write();
    let c = czi::parse(&[&f]).unwrap();
    assert!(whole(&c, &f, &[], 4).data.iter().all(|v| *v == 10.));
}

/// A gradient shrunk to a third sits where it belongs, to within one stored pixel.
#[test]
fn pyramid_tiles_are_placed_where_they_belong() {
    let ramp = |w: i32, h: i32, d: i32| -> Vec<u8> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| ((x + y) * d + d / 2) as u8))
            .collect()
    };
    let f = doc(vec![
        Tile {
            size: (120, 60),
            data: ramp(120, 60, 1),
            ..Tile::default()
        },
        Tile {
            size: (120, 60),
            stored: Some((40, 20)),
            data: ramp(40, 20, 3),
            ..Tile::default()
        },
    ])
    .write();
    let c = czi::parse(&[&f]).unwrap();
    let v = whole(&c, &f, &[], 4);
    for (i, v) in v.data.iter().enumerate() {
        let want = (i % 30 + i / 30) as f32 * 4. + 3.;
        assert!((v - want).abs() <= 3., "{i}: {v} {want}");
    }
}

fn zstd(b: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(b, ruzstd::encoding::CompressionLevel::Fastest)
}

/// One tile of `pixel` and `coding`, read as its first sample and as RGB.
fn one(pixel: i32, coding: i32, (w, h): (i32, i32), data: Vec<u8>) -> (Values<f32>, Vec<[f32; 3]>) {
    let f = doc(vec![Tile {
        size: (w, h),
        pixel,
        coding,
        data,
        ..Tile::default()
    }])
    .write();
    let c = czi::parse(&[&f]).unwrap();
    assert_eq!(c.codings, [(Coding(coding), 1)]);
    let r = region(c.bounds, c.at(&[]), 1);
    let rgb = c.rgb(&[&f], &r).unwrap();
    // A second read comes from the cache.
    let kept = c.memory_bytes();
    assert_eq!(kept > 0, coding != 0);
    let v = c.channel(&[&f], &r, 0).unwrap();
    assert_eq!(
        (c.memory_bytes(), c.trim(), c.memory_bytes()),
        (kept, kept, 0)
    );
    (v, rgb.data)
}

#[test]
fn every_pixel_type_and_lossless_coding() {
    let (w, h) = (31, 9);
    let n = w * h;
    for (id, samples, kind) in [
        (0, 1, Sample::U8),
        (1, 1, Sample::U16),
        (2, 1, Sample::F32),
        (3, 3, Sample::U8),
        (4, 3, Sample::U16),
        (8, 3, Sample::F32),
        (9, 4, Sample::U8),
        (12, 1, Sample::U32),
        (13, 1, Sample::F64),
    ] {
        let value = |i: usize| (i * 7 % 251) as u32;
        let bytes: Vec<u8> = (0..n as usize * samples)
            .flat_map(|i| match kind {
                Sample::U8 => vec![value(i) as u8],
                Sample::U16 => (value(i) as u16 * 260).to_le_bytes().to_vec(),
                Sample::U32 => (value(i) * 260).to_le_bytes().to_vec(),
                Sample::F32 => (value(i) as f32 * 260.).to_le_bytes().to_vec(),
                _ => (f64::from(value(i)) * 260.).to_le_bytes().to_vec(),
            })
            .collect();
        let k = if kind == Sample::U8 { 1. } else { 260. };
        let want = |i: usize| value(i) as f32 * k;
        let mut stored = vec![(0, bytes.clone()), (5, zstd(&bytes))];
        stored.push((6, [vec![1], zstd(&bytes)].concat()));
        stored.push((6, [vec![3, 1, 0], zstd(&bytes)].concat()));
        if kind == Sample::U16 {
            let half = |k: usize| bytes.iter().skip(k).step_by(2);
            let split: Vec<u8> = half(0).chain(half(1)).copied().collect();
            stored.push((6, [vec![3, 1, 1], zstd(&split)].concat()));
        }
        for (coding, data) in stored {
            let (v, rgb) = one(id, coding, (w, h), data);
            assert!(!v.truncated);
            let first: Vec<f32> = (0..n as usize).map(|i| want(i * samples)).collect();
            same(&v.data, &first);
            for (i, p) in rgb.iter().enumerate() {
                let c = |k: usize| want(i * samples + if samples > 1 { k } else { 0 });
                assert_eq!(*p, [c(2), c(1), c(0)], "type {id} coding {coding}");
            }
        }
    }
}

#[test]
fn jpeg_and_jpeg_xr_tiles() {
    let (w, h) = (64, 40);
    let encode = |px: &[u8], c| {
        let mut out = Vec::new();
        let mut e = jpeg_encoder::Encoder::new(&mut out, 98);
        e.set_sampling_factor(jpeg_encoder::SamplingFactor::R_4_4_4);
        e.encode(px, w as u16, h as u16, c).unwrap();
        out
    };
    let grey: Vec<u8> = (0..w * h).map(|i| (i % w * 3 + i / w) as u8).collect();
    let (v, _) = one(0, 1, (w, h), encode(&grey, jpeg_encoder::ColorType::Luma));
    for (a, b) in v.data.iter().zip(&grey) {
        assert!((a - f32::from(*b)).abs() <= 3., "{a} {b}");
    }
    // Red on the left, blue on the right.
    let rgb: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            if i % w < w / 2 {
                [220, 30, 10]
            } else {
                [15, 40, 200]
            }
        })
        .collect();
    let (_, v) = one(3, 1, (w, h), encode(&rgb, jpeg_encoder::ColorType::Rgb));
    for (a, b) in v.iter().zip(rgb.chunks_exact(3)) {
        for (a, b) in a.iter().zip(b) {
            assert!((a - f32::from(*b)).abs() <= 6., "{a} {b}");
        }
    }

    // JPEG XR: the reference encoder's files the JPEG XR reader is tested with.
    for (id, file) in [
        (
            0,
            &include_bytes!("../../specular-jxr/tests/vectors/gray8-lossless.jxr")[..],
        ),
        (
            1,
            include_bytes!("../../specular-jxr/tests/vectors/gray16-q.jxr"),
        ),
        (
            2,
            include_bytes!("../../specular-jxr/tests/vectors/gray32f-q.jxr"),
        ),
        (
            3,
            include_bytes!("../../specular-jxr/tests/vectors/bgr24-q.jxr"),
        ),
        (
            4,
            include_bytes!("../../specular-jxr/tests/vectors/rgb48-q.jxr"),
        ),
    ] {
        let img = specular_jxr::decode(file, &Default::default()).unwrap();
        let want: Vec<f32> = match &img.pixels {
            specular_jxr::Pixels::U8(v) => v.iter().map(|v| f32::from(*v)).collect(),
            specular_jxr::Pixels::U16(v) => v.iter().map(|v| f32::from(*v)).collect(),
            specular_jxr::Pixels::F32(v) => v.clone(),
        };
        let size = (img.width as i32, img.height as i32);
        let (v, rgb) = one(id, 4, size, file.to_vec());
        match img.channels() {
            1 => same(&v.data, &want),
            _ => same(rgb.as_flattened(), &want),
        }
    }
}

#[test]
fn what_cannot_be_read_is_counted_and_marked() {
    // Two good tiles, one in a coding that is not read, one complex, one of a missing file.
    let d = doc(vec![
        flat(0, 0, (4, 4), 1, &[]),
        flat(4, 0, (4, 4), 2, &[]),
        Tile {
            coding: 2,
            ..flat(8, 0, (4, 4), 3, &[])
        },
        Tile {
            pixel: 10,
            ..flat(12, 0, (4, 4), 4, &[])
        },
        Tile {
            part: 3,
            ..flat(16, 0, (4, 4), 5, &[])
        },
    ]);
    let f = d.write();
    let c = czi::parse(&[&f]).unwrap();
    assert_eq!((c.subblocks, c.unreadable), (5, 3));
    assert_eq!(c.bounds.w, 20);
    let v = whole(&c, &f, &[], 1);
    assert!(v.truncated);
    let mut row = vec![1., 1., 1., 1., 2., 2., 2., 2.];
    row.extend([NAN; 12]);
    same(&v.data, &row.repeat(4));
    let left = Region {
        width: 8,
        ..region(c.bounds, c.at(&[]), 1)
    };
    assert!(!c.channel(&[&f], &left, 0).unwrap().truncated);

    // Fewer bytes than the tile has: the rows there are.
    let mut t = flat(0, 0, (4, 4), 7, &[]);
    for (coding, data) in [(0, vec![7; 10]), (5, zstd(&[7; 10]))] {
        (t.coding, t.data) = (coding, data);
        let f = doc(vec![t.clone()]).write();
        let c = czi::parse(&[&f]).unwrap();
        let v = whole(&c, &f, &[], 1);
        assert!(v.truncated);
        same(&v.data, &[vec![7.; 8], vec![NAN; 8]].concat());
    }

    // Nothing in the file can be read: that is said at once.
    t.coding = 2;
    let r = |t: &Tile| czi::parse(&[&doc(vec![t.clone()]).write()]).err();
    assert!(matches!(r(&t), Some(Error::Unsupported(_))));
    (t.coding, t.pixel) = (0, 11);
    assert!(matches!(r(&t), Some(Error::Unsupported(_))));
    (t.pixel, t.part) = (0, 2);
    assert!(matches!(r(&t), Some(Error::Truncated(_))));
    assert_eq!(
        czi::parse(&[&doc(Vec::new()).write()]).err(),
        Some(Error::NoImage)
    );
    assert!(matches!(
        czi::parse(&[b"ZISRAWFILE"]).err(),
        Some(Error::Malformed(_))
    ));
}

#[test]
fn a_lost_directory_is_rebuilt() {
    let mut d = doc(vec![
        flat(0, 0, (40, 40), 1, &[('C', 0), ('M', 0)]),
        flat(40, 0, (40, 40), 2, &[('C', 0), ('M', 1)]),
        flat(80, 0, (40, 40), 3, &[('C', 0), ('M', 2)]),
    ]);
    d.metadata = "<Information><Document><Title>T</Title></Document></Information>".into();
    d.attachments = vec![("Thumbnail".into(), "JPG".into(), vec![1, 2, 3])];
    let (good, places) = d.write_with(&[]);
    let want = whole(&czi::parse(&[&good]).unwrap(), &good, &[], 1);
    let at = |k: usize| u64::from_le_bytes(good[k..k + 8].try_into().unwrap()) as usize;
    let directory = at(32 + 52);

    // The header names none (ZEN was stopped while it wrote), a wrong place, or a directory
    // whose second entry is damaged.
    let mut none = good.clone();
    none[32 + 52..32 + 80].fill(0);
    let mut wrong = good.clone();
    wrong[32 + 52] ^= 32;
    let mut torn = good.clone();
    torn[directory + 32 + 128 + 112] = 0;
    // And cut off before the directory.
    let cut = &good[..directory];
    for f in [&none[..], &wrong, &torn, cut] {
        let c = czi::parse(&[f]).unwrap();
        assert!(c.rebuilt);
        assert_eq!((c.subblocks, c.unreadable), (3, 0));
        assert_eq!(c.mosaic, Some((0, 2)));
        assert_eq!(c.meta.title.as_deref(), Some("T"));
        same(&whole(&c, f, &[], 1).data, &want.data);
        let a = &c.attachments[0];
        assert_eq!((&a.name[..], &a.kind[..]), ("Thumbnail", "JPG"));
        assert_eq!(c.attached(&[f], a), Some(&[1, 2, 3][..]));
    }

    // A segment in between is damaged too: the others are found behind it.
    let mut f = none.clone();
    f[places[1] as usize..][..40].fill(0xee);
    let c = czi::parse(&[&f]).unwrap();
    assert_eq!(c.subblocks, 2);
    assert_eq!(c.bounds.w, 120);
    // Its size is: the same.
    let mut f = none.clone();
    f[places[0] as usize + 16..][..8].fill(0x7f);
    assert_eq!(czi::parse(&[&f]).unwrap().subblocks, 3);
    // Deleted tiles stay deleted.
    let mut f = none;
    let name = &mut f[places[2] as usize..][..16];
    name.fill(0);
    name[..7].copy_from_slice(b"DELETED");
    assert_eq!(czi::parse(&[&f]).unwrap().subblocks, 2);

    // A file cut in its second tile keeps its size when the directory comes first.
    let (body, _) = d.write_with(&[]);
    let short = &body[..places[1] as usize + 32 + 268 + 40 * 10];
    let c = czi::parse(&[short]).unwrap();
    let v = whole(&c, short, &[], 1);
    assert!(v.truncated);
    assert_eq!(v.data.iter().filter(|v| **v == 2.).count(), 400);
}

#[test]
fn documents_of_several_files() {
    let part = |n: i32, v: u8| {
        let mut d = doc(vec![Tile {
            part: n,
            ..flat(n * 4, 0, (4, 2), v, &[])
        }]);
        (d.id, d.part) = (n as u8 + 1, n);
        d
    };
    // The main file's directory lists the tiles of the first further file; the second one is
    // only in its own.
    let (one, places) = part(1, 20).write_with(&[]);
    let two = part(2, 30).write();
    let listed = (part(1, 20).tiles[0].clone(), places[0]);
    let (main, _) = part(0, 10).write_with(&[listed]);
    assert!(czi::is_part(&main, &one) && czi::is_part(&main, &two));
    // A copy, another document, no CZI file.
    let mut other = part(1, 1);
    other.primary = 9;
    assert!(!czi::is_part(&main, &main) && !czi::is_part(&main, &other.write()));
    assert!(!czi::is_part(&main, b"ZISRAWFILE") && !czi::is_part(&one, &main));

    for files in [[&main[..], &one, &two], [&main, &two, &one]] {
        let c = czi::parse(&files).unwrap();
        assert_eq!((c.subblocks, c.unreadable, c.part), (3, 0, 0));
        let v = c.channel(&files, &region(c.bounds, c.at(&[]), 1), 0);
        let row = [[10.; 4], [20.; 4], [30.; 4]].concat();
        same(&v.unwrap().data, &row.repeat(2));
    }
    // Without them: what the main file has, and that something is missing.
    let c = czi::parse(&[&main]).unwrap();
    assert_eq!((c.subblocks, c.unreadable), (2, 1));
    assert_eq!(c.bounds.w, 8);
    // A further file by itself.
    let c = czi::parse(&[&one]).unwrap();
    assert_eq!((c.subblocks, c.unreadable, c.part), (1, 0, 1));
    assert_eq!(whole(&c, &one, &[], 1).data, [20.; 8]);
}

#[test]
fn metadata() {
    let mut d = doc(vec![flat(0, 0, (4, 4), 1, &[])]);
    d.metadata = r##"<Information>
        <Application><Name>ZEN</Name><Version>3.4</Version></Application>
        <Document><Name>n</Name><UserName>u</UserName></Document>
        <Image><AcquisitionDateAndTime>2021-06-15T06:14:13Z</AcquisitionDateAndTime>
          <ObjectiveSettings><ObjectiveRef Id="Objective:2"/></ObjectiveSettings>
          <Dimensions><Channels>
            <Channel Id="Channel:0" Name="DAPI"><Fluor>DAPI</Fluor>
              <ExcitationWavelength>353</ExcitationWavelength>
              <EmissionWavelength>465</EmissionWavelength>
              <ComponentBitCount>14</ComponentBitCount></Channel>
            <Channel Id="Channel:1" Name="T-PMT"><Color>#FF102030</Color></Channel>
          </Channels>
          <T><Positions><Interval><Increment>2.5</Increment></Interval></Positions></T>
          </Dimensions></Image>
        <Instrument><Microscopes><Microscope Name="Celldiscoverer 7"/></Microscopes>
          <Detectors><Detector Id="D"><Model>Axiocam</Model></Detector></Detectors>
          <Objectives><Objective Id="Objective:1" Name="A"/>
            <Objective Id="Objective:2" Name="Plan-Apochromat 5x/0.35"><LensNA>0.35</LensNA>
            <NominalMagnification>5</NominalMagnification></Objective></Objectives>
        </Instrument></Information>
      <Scaling><Items><Distance Id="X"><Value>3.25E-07</Value></Distance>
        <Distance Id="Y"><Value>0</Value></Distance>
        <Distance Id="Z"><Value>1e-6</Value></Distance></Items></Scaling>
      <DisplaySetting><Channels>
        <Channel Id="Channel:1"><Low>0.1</Low><High>0.5</High><IsSelected>false</IsSelected></Channel>
        <Channel Id="Channel:0"><Color>#FF00A0FF</Color></Channel>
      </Channels></DisplaySetting>"##
        .into();
    let m = czi::parse(&[&d.write()]).unwrap().meta;
    assert_eq!(m.scaling, [Some(3.25e-7), None, Some(1e-6)]);
    assert_eq!(m.t_step, Some(2.5));
    assert_eq!(m.microscope.as_deref(), Some("Celldiscoverer 7"));
    assert_eq!(m.objective.as_deref(), Some("Plan-Apochromat 5x/0.35"));
    assert_eq!((m.magnification, m.na), (Some(5.), Some(0.35)));
    assert_eq!(m.application.as_deref(), Some("ZEN 3.4"));
    assert_eq!(m.acquired.as_deref(), Some("2021-06-15T06:14:13Z"));
    assert_eq!(
        (m.name.as_deref(), m.user.as_deref()),
        (Some("n"), Some("u"))
    );
    let [a, b] = &m.channels[..] else {
        panic!("{:?}", m.channels)
    };
    assert_eq!((&a.name[..], a.bits), ("DAPI", Some(14)));
    assert_eq!((a.excitation, a.emission), (Some(353.), Some(465.)));
    let (a, b) = (a.display.unwrap(), b.display.unwrap());
    assert_eq!((a.colour, a.low, a.high), (Some([0, 160, 255]), 0., 1.));
    assert!(a.enabled && !b.enabled);
    assert_eq!((b.colour, b.low, b.high), (Some([16, 32, 48]), 0.1, 0.5));
    // Not XML, or another document.
    assert_eq!(czi::Meta::read("<a><b"), czi::Meta::default());
    assert_eq!(czi::Meta::read("<a/>"), czi::Meta::default());
}

/// 200 000 tiles open quickly, and a small region reads only its own.
#[test]
fn many_tiles() {
    let mut d = doc(Vec::new());
    for i in 0..200_000 {
        d.tiles.push(Tile {
            x: i % 500 * 8,
            y: i / 500 * 8,
            size: (8, 8),
            dims: vec![('C', 0), ('S', 0), ('M', i)],
            data: vec![i as u8; 64],
            ..Tile::default()
        });
    }
    let f = d.write();
    let t = std::time::Instant::now();
    let c = czi::parse(&[&f]).unwrap();
    let opened = t.elapsed();
    let r = Region {
        x: 1604,
        y: 1604,
        width: 256,
        height: 256,
        ..region(c.bounds, c.at(&[]), 1)
    };
    let t = std::time::Instant::now();
    let v = c.channel(&[&f], &r, 0).unwrap();
    eprintln!("200000 tiles: open {opened:?}, region {:?}", t.elapsed());
    for (i, v) in v.data.iter().enumerate() {
        let (x, y) = (1604 + i % 256, 1604 + i / 256);
        assert_eq!(*v, f32::from((y / 8 * 500 + x / 8) as u8));
    }
}

/// Thousands of entries for one piece of data: it is decoded once, or tried once.
#[test]
fn many_tiles_with_the_same_data() {
    let side = 1024;
    let tile = |i: i32, data: &[u8]| Tile {
        x: i % 50 * 4,
        y: i / 50 * 4,
        size: (side, side),
        coding: 5,
        dims: vec![('M', i)],
        data: data.to_vec(),
        ..Tile::default()
    };
    let whole = zstd(&vec![7; (side * side) as usize]);
    for data in [&whole[..], &[1, 2, 3]] {
        let (_, at) = doc(vec![tile(0, data)]).write_with(&[]);
        let others: Vec<_> = (1..3000).map(|i| (tile(i, &[]), at[0])).collect();
        let (f, _) = doc(vec![tile(0, data)]).write_with(&others);
        let c = czi::parse(&[&f]).unwrap();
        assert_eq!(c.subblocks, 3000);
        let r = Region {
            x: 200,
            y: 240,
            width: 64,
            height: 64,
            ..region(c.bounds, c.at(&[]), 1)
        };
        let v = c.channel(&[&f], &r, 0).unwrap();
        let good = data.len() > 3;
        assert_eq!(v.truncated, !good);
        let kept = if good { (side * side) as usize } else { 0 };
        assert_eq!(c.memory_bytes(), kept);
        let is = |v: &f32| if good { *v == 7. } else { v.is_nan() };
        assert!(v.data.iter().all(is));
    }
}

/// Reads everything a file offers, a little of each.
fn exercise(f: &[u8]) {
    let Ok(c) = czi::parse(&[f]) else { return };
    let b = c.bounds;
    for s in c.scenes.iter().take(3) {
        for ch in c.channels.iter().take(3) {
            let at = c.at(&[(b'S', s.index), (b'C', ch.index)]);
            let long = b.w.max(b.h);
            for scale in [1, 3, long.div_ceil(64).max(1)] {
                let r = Region {
                    width: 64,
                    height: 64,
                    ..region(s.bounds, at, scale)
                };
                let _ = c.channel(&[f], &r, 1);
                let _ = c.rgb(&[f], &r);
            }
        }
    }
    for a in c.attachments.iter().take(8) {
        let _ = c.attached(&[f], a);
    }
}

/// Cut off at many lengths, and with bytes changed at random: never a panic or a hang.
fn torture(f: &[u8], rounds: usize) {
    for k in 0..rounds {
        exercise(&f[..f.len() * k / rounds]);
    }
    let mut seed = 0x9e37_79b9;
    let mut g = f.to_vec();
    // Half of the changes go where the structure is.
    let ends: Vec<usize> = (0..f.len())
        .step_by(32)
        .filter(|&i| f[i..].starts_with(b"ZISRAW"))
        .collect();
    for _ in 0..rounds {
        for _ in 0..1 + noise(&mut seed) % 6 {
            let any = noise(&mut seed) as usize;
            let i = if any.is_multiple_of(2) {
                any / 2 % f.len()
            } else {
                (ends[any / 2 % ends.len()] + noise(&mut seed) as usize % 400).min(f.len() - 1)
            };
            g[i] = noise(&mut seed) as u8;
        }
        exercise(&g);
        g.copy_from_slice(f);
    }
}

#[test]
fn damaged_files_never_panic() {
    let jpeg = {
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, 80)
            .encode(&[90; 32 * 32 * 3], 32, 32, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        out
    };
    let jxr = include_bytes!("../../specular-jxr/tests/vectors/bgr24-q.jxr");
    let split: Vec<u8> = [vec![3, 1, 1], zstd(&[5; 32 * 32 * 2])].concat();
    let mut d = doc(vec![
        flat(0, 0, (32, 32), 1, &[('C', 0), ('S', 0), ('M', 0)]),
        Tile {
            pixel: 3,
            coding: 1,
            data: jpeg,
            ..flat(32, 0, (32, 32), 1, &[('C', 0), ('S', 0), ('M', 1)])
        },
        Tile {
            pixel: 3,
            coding: 4,
            data: jxr.to_vec(),
            ..flat(0, 32, (37, 19), 1, &[('C', 1), ('S', 1)])
        },
        Tile {
            pixel: 1,
            coding: 6,
            data: split,
            ..flat(9, 9, (32, 32), 1, &[('C', 1), ('S', 0)])
        },
        Tile {
            stored: Some((16, 16)),
            ..flat(0, 0, (32, 32), 1, &[('C', 0), ('S', 0)])
        },
    ]);
    d.metadata = "<Scaling/>".into();
    d.attachments = vec![("Label".into(), "CZI".into(), vec![0; 64])];
    torture(&d.write(), 4000);
}

fn crc32(v: &[f32]) -> u32 {
    let crc = v.iter().flat_map(|v| v.to_le_bytes()).fold(!0u32, |c, b| {
        (0..8).fold(c ^ u32::from(b), |c, _| {
            (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg())
        })
    });
    !crc
}

/// ZEN's files: planes as a separate program (numpy on the raw bytes) reads them.
#[test]
fn samples() {
    let Some(dir) = std::env::var_os("SPECULAR_CZI_SAMPLES") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    for (name, pixel, planes, crc) in [
        ("c1_gray8.czi", Pixel::Gray8, 1, 0xfe76_becc),
        ("c1_gray16.czi", Pixel::Gray16, 1, 0x8934_959d),
        ("c1_bgr24.czi", Pixel::Bgr24, 1, 0x08f9_0117),
        ("c2_gray8_t3_z5.czi", Pixel::Gray8, 30, 0xfe76_becc),
    ] {
        let f = std::fs::read(dir.join(name)).unwrap();
        let c = czi::parse(&[&f]).unwrap();
        assert_eq!((c.subblocks, c.unreadable, c.rebuilt), (planes, 0, false));
        assert_eq!(c.version, (1, 0));
        assert_eq!(c.pixels, [(pixel, planes)]);
        assert_eq!((c.bounds.w, c.bounds.h), (256, 256));
        assert!(c.scenes.is_empty());
        assert_eq!(c.attachments.len(), 3);
        assert_eq!(
            c.meta.objective.as_deref(),
            Some("EC Plan-Neofluar 10x/0.30 M27")
        );
        let mut read = 0;
        let size = |l| c.dims.iter().find(|d| d.letter == l).map_or(1, |d| d.size) as i32;
        for z in 0..size(b'Z') {
            for ch in 0..size(b'C') {
                for t in 0..size(b'T') {
                    let at = c.at(&[(b'Z', z), (b'C', ch), (b'T', t)]);
                    let r = region(c.bounds, at, 1);
                    let v = if pixel.is_colour() {
                        c.rgb(&[&f], &r).unwrap().data.into_flattened()
                    } else {
                        c.channel(&[&f], &r, 0).unwrap().data
                    };
                    assert_eq!(crc32(&v), crc, "{name} z{z} c{ch} t{t}");
                    read += 1;
                }
            }
        }
        assert_eq!(read, planes);
        torture(&f, 150);
    }
}
