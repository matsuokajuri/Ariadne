//! TIFFs that are pictures and not measurements, drawn as they are meant to be seen: more
//! than four channels, 12-bit samples in 16 bits, the pixels of a fax.

use std::sync::Arc;

use specular_core::{CancelToken, Source};
use specular_decode::{DecodeRequest, Registry, Session};

/// One strip of 16- or 8-bit samples. `tags` take the place of the usual ones.
fn tiff(
    size: (u32, u32),
    samples: u16,
    bits: u16,
    data: &[u8],
    tags: &[(u16, u16, u32)],
) -> Vec<u8> {
    let mut all: Vec<(u16, u16, u32)> = vec![
        (256, 4, size.0),
        (257, 4, size.1),
        (259, 3, 1),
        (262, 3, if samples >= 3 { 2 } else { 1 }),
        (277, 3, samples.into()),
        (278, 4, size.1),
    ];
    for t in tags {
        all.retain(|a| a.0 != t.0);
        all.push(*t);
    }
    // What does not fit in four bytes comes after the header.
    let mut out = b"II\x2a\0\0\0\0\0".to_vec();
    let mut later: Vec<(u16, u16, u32, u32)> = Vec::new();
    later.push((273, 4, 1, out.len() as u32));
    out.extend_from_slice(data);
    later.push((279, 4, 1, data.len() as u32));
    out.resize(out.len().next_multiple_of(2), 0);
    let several = |out: &mut Vec<u8>, v: Vec<u16>| {
        let at = out.len() as u32;
        out.extend(v.iter().flat_map(|v| v.to_le_bytes()));
        at
    };
    match samples {
        1 => later.push((258, 3, 1, bits.into())),
        2 => later.push((258, 3, 2, u32::from(bits) << 16 | u32::from(bits))),
        _ => {
            let at = several(&mut out, vec![bits; samples.into()]);
            later.push((258, 3, samples.into(), at));
        }
    }
    let mut dir: Vec<(u16, u16, u32, u32)> = later;
    for (tag, kind, v) in all {
        if kind == 5 {
            let at = out.len() as u32;
            out.extend(v.to_le_bytes());
            out.extend(1u32.to_le_bytes());
            dir.push((tag, 5, 1, at));
        } else {
            dir.push((tag, kind, 1, v));
        }
    }
    dir.sort_unstable();
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&at.to_le_bytes());
    out.extend((dir.len() as u16).to_le_bytes());
    for (tag, kind, n, v) in dir {
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(n.to_le_bytes());
        out.extend(v.to_le_bytes());
    }
    out.extend([0; 4]);
    out
}

fn open(b: Vec<u8>) -> Arc<dyn Session> {
    Registry::default()
        .open(Arc::new(Source::from_vec("a.tif", b)))
        .expect("opens")
}

fn first_pixel(s: &dyn Session) -> Vec<u8> {
    let r = s.decode(&DecodeRequest::full(1), &CancelToken::new());
    let r = r.expect("decodes");
    // 8 bits a channel, or 16 with the high byte last.
    let data = &r.planes[0].data;
    let n = data.len() / (r.width * r.height) as usize;
    match n {
        4 => data[..4].to_vec(),
        8 => data[..8].chunks(2).map(|b| b[1]).collect(),
        _ => panic!("{n} bytes a pixel"),
    }
}

/// A camera with an infrared channel beside red, green and blue writes a colour picture.
#[test]
fn channels_beyond_the_colours_are_left_out() {
    for samples in [5u16, 6] {
        let mut px = vec![200, 30, 40];
        px.resize(samples.into(), 77);
        let s = open(tiff((4, 4), samples, 8, &px.repeat(16), &[]));
        assert_eq!(s.colour_model(), Some("RGB"));
        assert_eq!(&first_pixel(&*s)[..3], [200, 30, 40]);
    }
}

/// 12 bits in 16 would be all but black; a picture that uses more of them stays as it is.
#[test]
fn twelve_bits_in_sixteen_are_lightened() {
    let picture = |most: u16| {
        let px: Vec<u8> = (0..64u16)
            .flat_map(|i| [most, most / 2, i % 8 * (most / 8)])
            .flat_map(u16::to_le_bytes)
            .collect();
        open(tiff((8, 8), 3, 16, &px, &[]))
    };
    let dark = picture(4000);
    let (_, high) = dark.shown_range(&CancelToken::new()).expect("a range");
    assert!((3900.0..=4095.0).contains(&high), "{high}");
    let c = first_pixel(&*dark);
    assert!(c[0] > 240 && (100..160).contains(&c[1]), "{c:?}");
    let light = picture(60_000);
    assert_eq!(light.shown_range(&CancelToken::new()), None);
}

/// A fax line is twice as tall as its dots are wide.
#[test]
fn pixels_need_not_be_square() {
    let page = |x: u32, y: u32| {
        let tags = [(282, 5, x), (283, 5, y), (296, 3, 2)];
        open(tiff((8, 8), 1, 8, &[255; 64], &tags)).pixel_shape()
    };
    assert!((page(204, 98) - 204.0 / 98.0).abs() < 1e-3);
    assert_eq!(page(300, 300), 1.0);
    assert_eq!(page(300, 1), 1.0, "nothing likely");
}
