use specular_hwdec::video::{Chroma, VideoFrame};

use super::rpu::{Curve, crc, in_av1, in_hevc};
use super::*;

/// Writes metadata the way encoders do.
#[derive(Default)]
struct Pen(Vec<bool>);

impl Pen {
    fn u(&mut self, n: u32, v: u32) {
        self.0.extend((0..n).rev().map(|i| v >> i & 1 == 1));
    }

    fn ue(&mut self, v: u32) {
        let n = (v + 1).ilog2();
        self.u(n, 0);
        self.u(n + 1, v + 1);
    }

    /// A coefficient: its whole part, then 23 bits.
    fn coefficient(&mut self, v: f64) {
        let whole = v.floor() as i32;
        self.ue(if whole > 0 {
            2 * whole as u32 - 1
        } else {
            2 * whole.unsigned_abs()
        });
        self.u(23, ((v - v.floor()) * f64::from(1 << 23)) as u32);
    }

    fn bytes(&self) -> Vec<u8> {
        (self.0.chunks(8))
            .map(|c| (c.iter().enumerate()).fold(0, |a, (i, &b)| a | u8::from(b) << (7 - i)))
            .collect()
    }
}

/// One component's curve: where its pieces end, and each piece's factors (three for a
/// polynomial, one and seven for each power for a regression).
type Drawn<'a> = (&'a [u32], &'a [&'a [f64]]);

fn written(curves: Option<[Drawn; 3]>, colours: bool) -> Vec<u8> {
    let mut p = Pen::default();
    p.u(6, 2);
    p.u(11, 18);
    p.u(8, 0x10);
    p.u(1, 1);
    p.u(3, 0);
    p.ue(23);
    p.u(3, 0b011);
    for depth in [2, 2, 4] {
        p.ue(depth);
    }
    p.u(5, 0);
    p.u(1, 1);
    p.u(1, u32::from(colours));
    p.u(1, u32::from(curves.is_none()));
    p.ue(0);
    if let Some(curves) = curves {
        p.ue(0);
        p.ue(0);
        for (ends, _) in curves {
            p.ue(ends.len() as u32 - 1);
            let mut last = 0;
            for e in [0].iter().chain(ends) {
                p.u(10, e - last);
                last = *e;
            }
        }
        p.ue(0);
        p.ue(0);
        for f in curves.iter().flat_map(|c| c.1) {
            if f.len() == 3 {
                p.ue(0);
                p.ue(1);
            } else {
                p.ue(1);
                p.u(2, f.len() as u32 / 7 - 1);
            }
            f.iter().for_each(|&v| p.coefficient(v));
        }
    }
    if colours {
        for v in [0, 0, 1] {
            p.ue(v);
        }
        for v in [8192, 799, 1681, 8192, -933, 1091, 8192, 267, -5545] {
            p.u(16, v as u32 & 0xFFFF);
        }
        for v in [0, 1 << 27, 1 << 27] {
            p.u(32, v);
        }
        for v in [17081, -349, -349, -349, 17081, -349, -349, -349, 17081] {
            p.u(16, v as u32 & 0xFFFF);
        }
    }
    let mut b = p.bytes();
    let sum = crc(&b);
    b.extend(sum.to_be_bytes());
    b.push(0x80);
    b
}

const STRAIGHT: Drawn = (&[1023], &[&[0.0, 1.0, 0.0]]);

/// The metadata of a picture whose luma is lifted by `more`, as an HEVC NAL unit with its
/// 4-byte length.
pub(crate) fn nal(more: f64) -> Vec<u8> {
    let luma: &[&[f64]] = &[&[more, 0.9, 0.0]];
    let b = written(Some([(&[1023], luma), STRAIGHT, STRAIGHT]), true);
    let mut out = vec![0x7C, 1, 25];
    for x in b {
        if x < 4 && out.ends_with(&[0, 0]) {
            out.push(3);
        }
        out.push(x);
    }
    [&(out.len() as u32).to_be_bytes()[..], &out].concat()
}

#[test]
fn curves_of_both_kinds() {
    let regression: Vec<f64> = (0..15).map(|i| f64::from(i) / 16.0 - 0.4).collect();
    let b = written(
        Some([
            (&[300, 1023], &[&[0.0, 0.5, 0.25], &[0.0625, 0.75, -0.125]]),
            (&[1023], &[&regression]),
            STRAIGHT,
        ]),
        true,
    );
    let rpu = Rpu::read(&b).unwrap();
    let Shape::Own(0, curves) = &rpu.shape else {
        panic!("{rpu:?}")
    };
    let v = [0.25, 0.5, 0.75];
    let near = |a: f32, b: f64| assert!((f64::from(a) - b).abs() < 1e-5, "{a} {b}");
    near(curves[0].at(v, 0), 0.25 * 0.5 + 0.25 * 0.25 * 0.25);
    near(
        curves[0].at([0.5, 0.0, 0.0], 0),
        0.0625 + 0.375 - 0.125 * 0.25,
    );
    let [i, t, p] = [0.25, 0.5, 0.75f64];
    let one = [i, t, p, i * t, i * p, t * p, i * t * p];
    let want = regression[0]
        + (0..7)
            .map(|k| one[k] * regression[1 + k] + one[k] * one[k] * regression[8 + k])
            .sum::<f64>();
    near(curves[1].at(v, 1), want.clamp(0.0, 1.0));
    near(curves[2].at(v, 2), 0.75);
    assert!(curves[0].alone() && !curves[1].alone());
    assert_eq!(rpu.colours, Some(rpu::Colours::default()));

    // Damage shows in the checksum.
    for i in 0..b.len() - 1 {
        let mut b = b.clone();
        b[i] ^= 4;
        assert_eq!(Rpu::read(&b), None, "{i}");
    }
    for n in 0..b.len() {
        Rpu::read(&b[..n]);
    }
}

#[test]
fn found_in_both_codings() {
    let slice = [0, 0, 0, 3, 0x02, 1, 9];
    let sample = [&slice[..], &nal(0.05)].concat();
    assert!(matches!(
        in_hevc(&sample, 4).unwrap().shape,
        Shape::Own(0, _)
    ));
    assert_eq!(in_hevc(&slice, 4), None);

    let rpu = written(None, false);
    let mut p = Pen::default();
    p.u(27, 0x01BE_6841);
    assert!(rpu.len() < 256);
    p.u(8, rpu.len() as u32);
    p.u(1, 0);
    rpu.iter().for_each(|&x| p.u(8, x.into()));
    p.u(5, 0);
    p.u(17, 0x400);
    let mut body = vec![4, 0xB5, 0, 0x3B, 0, 0, 8, 0];
    body.extend(p.bytes());
    let mut sample = vec![0x12, 0, 0x2A, body.len() as u8];
    sample.extend(&body);
    sample.extend([0x32, 1, 0]);
    let found = in_av1(&sample).unwrap();
    assert_eq!((found.shape, found.colours), (Shape::Earlier(0), None));
    assert_eq!(in_av1(&[0x12, 0, 0x32, 1, 0]), None);
}

fn light(v: f64) -> f64 {
    let p = v.max(0.0).powf(32.0 / 2523.0);
    ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(16384.0 / 2610.0)
}

fn pq(l: f64) -> f64 {
    let p = l.max(0.0).powf(2610.0 / 16384.0);
    ((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p)).powf(2523.0 / 32.0)
}

fn on(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

/// Colours brought into Dolby's and back come out as they were: grey steps, dark and bright,
/// and colours across the BT.2020 gamut.
#[test]
fn colours_come_back() {
    let mut colours: Vec<[f64; 3]> = (0..=16).map(|i| [f64::from(i) / 20.0; 3]).collect();
    for l in [0.2, 0.45, 0.6] {
        for c in 1..7 {
            colours.push([0, 1, 2].map(|k| if c >> k & 1 == 1 { l } else { l * 0.75 }));
        }
    }
    // Each colour fills a block of 8 × 8.
    let (w, h) = (8 * colours.len(), 8);
    let to_cones = [
        [0.440_823, 0.535_364, 0.023_817],
        [0.161_986, 0.758_641, 0.079_375],
        [0.0, 0.025_777, 0.974_218],
    ];
    let mix = [[0.96, 0.02, 0.02], [0.02, 0.96, 0.02], [0.02, 0.02, 0.96]];
    let ipt = [
        [0.4, 0.4, 0.2],
        [4.455, -4.851, 0.396],
        [0.8056, 0.3572, -1.1628],
    ];
    let made: Vec<[u16; 3]> = colours
        .iter()
        .map(|c| {
            let cones = on(mix, on(to_cones, c.map(light))).map(pq);
            let [i, p, t] = on(ipt, cones);
            [i, p + 0.5, t + 0.5].map(|v| (v * 1023.0).round() as u16)
        })
        .collect();
    let plane = |c: usize, w: usize, h: usize, block: usize| -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| made[i % w / block][c].to_le_bytes())
            .collect()
    };
    let mut f = VideoFrame {
        width: w as u32,
        height: h as u32,
        bit_depth: 10,
        chroma: Chroma::Yuv420,
        planes: [
            plane(0, w, h, 8),
            plane(1, w / 2, 4, 4),
            plane(2, w / 2, 4, 4),
        ],
        signal: None,
    };
    let mut p = Painter::new();
    // Curves that change nothing, one of them a regression.
    let same: Vec<f64> = (0..8).map(|i| if i == 2 { 1.0 } else { 0.0 }).collect();
    let rpu = written(Some([STRAIGHT, (&[1023], &[&same]), STRAIGHT]), true);
    p.take(Rpu::read(&rpu), |_| None);
    for (left, top) in [(true, false), (true, true), (false, false)] {
        let mut f = VideoFrame {
            planes: f.planes.clone(),
            ..f
        };
        p.paint(&mut f, Sited { left, top });
        assert_eq!(f.bit_depth, 12);
        let at = |plane: &[u8], i: usize| {
            f64::from(u16::from_le_bytes([plane[2 * i], plane[2 * i + 1]])) / 4095.0
        };
        for (n, c) in colours.iter().enumerate() {
            let y = at(&f.planes[0], 3 * w + 8 * n + 3);
            let i = w / 2 + 4 * n + 1;
            let half = 2048.0 / 4095.0;
            let (cb, cr) = (at(&f.planes[1], i) - half, at(&f.planes[2], i) - half);
            let (r, b) = (y + 1.4746 * cr, y + 1.8814 * cb);
            let g = (y - 0.2627 * r - 0.0593 * b) / 0.678;
            for (got, want) in [r, g, b].into_iter().zip(c) {
                // The ten bits of the base layer are coarse for the colours' differences.
                assert!((got - want).abs() < 0.006, "{c:?}: {:?}", [r, g, b]);
            }
        }
    }
    // A picture without metadata goes on with the last one's.
    let before = p.picture_key();
    p.take(None, |_| None);
    p.take(Rpu::read(&written(None, false)), |_| None);
    assert_eq!(p.picture_key(), before);
    p.take(Rpu::read(&written(None, false)), |id| {
        assert_eq!(id, 0);
        Some([(); 3].map(|()| Curve::straight()))
    });
    assert_ne!(p.picture_key(), before);
    f.planes = [vec![], vec![], vec![]];
    p.paint(
        &mut f,
        Sited {
            left: true,
            top: false,
        },
    );
}

/// Looking the PQ curve up does not show. In saturated colours next to the gamut's edge a
/// little in one of the cone responses is much in the colour; there the steps of a stream's
/// ten bits, 16 times as large, already make more than this.
#[test]
fn steps_are_close_to_the_formula() {
    let worst = paint::error();
    assert!(worst[0] < 1.0 / 1023.0, "{worst:?}");
    assert!(worst[1] < 8.0 / 1023.0, "{worst:?}");
}

/// How long an Ultra HD picture takes (run by hand).
#[test]
#[ignore = "a measurement"]
fn time_for_a_big_picture() {
    let (w, h) = (3840, 2160);
    // Slow changes with some grain, as in films.
    let grain = |w: usize, h: usize, range: u32, grain: u32| -> Vec<u8> {
        (0..(w * h) as u32)
            .flat_map(|i| {
                let slow = (i % w as u32 + i / w as u32) * range / (w + h) as u32;
                let fast = (i.wrapping_mul(2_654_435_761) >> 20) % grain;
                (300 + slow + fast).to_le_bytes()[..2].to_vec()
            })
            .collect()
    };
    let planes = [
        grain(w, h, 400, 9),
        grain(w / 2, h / 2, 300, 5),
        grain(w / 2, h / 2, 300, 5),
    ];
    let mut p = Painter::new();
    let same: Vec<f64> = (0..22).map(|i| if i == 2 { 1.0 } else { 0.0 }).collect();
    let rpu = written(Some([STRAIGHT, (&[1023], &[&same]), STRAIGHT]), true);
    p.take(Rpu::read(&rpu), |_| None);
    let mut all = Vec::new();
    for _ in 0..20 {
        let mut f = VideoFrame {
            width: w as u32,
            height: h as u32,
            bit_depth: 10,
            chroma: Chroma::Yuv420,
            planes: planes.clone(),
            signal: None,
        };
        let from = std::time::Instant::now();
        p.paint(
            &mut f,
            Sited {
                left: true,
                top: false,
            },
        );
        all.push(from.elapsed());
    }
    all.sort();
    println!("{:?} median, {:?} most", all[10], all[19]);
}
