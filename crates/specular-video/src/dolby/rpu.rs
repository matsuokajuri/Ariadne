//! The metadata Dolby Vision carries with each picture (the RPU): how the base layer's
//! samples are reshaped, and the matrices from there to the light of a BT.2020 display.
//!
//! In HEVC it is a NAL unit of type 62 at the end of the access unit; in AV1 a T.35
//! metadata OBU holding the same bits in an EMDF container. Only what a stream without an
//! enhancement layer has is read; the trims for dimmer displays are left alone.

/// How a stretch of one component's samples is reshaped.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    /// `c0 + c1·x + c2·x²`.
    Poly([f32; 3]),
    /// Multivariate multiple regression over all three components: a constant, then seven
    /// factors for each power.
    Mmr(f32, Vec<[f32; 7]>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Curve {
    /// Where the pieces begin, and where the last one ends (0 to 1).
    pivots: Vec<f32>,
    pieces: Vec<Piece>,
}

impl Curve {
    pub(super) fn straight() -> Curve {
        Curve {
            pivots: vec![0.0, 1.0],
            pieces: vec![Piece::Poly([0.0, 1.0, 0.0])],
        }
    }

    /// The reshaped value of component `c` of the samples `v` (0 to 1).
    pub(super) fn at(&self, v: [f32; 3], c: usize) -> f32 {
        let x = v[c];
        let inner = &self.pivots[1..self.pivots.len() - 1];
        let y = match &self.pieces[inner.iter().take_while(|&&p| x >= p).count()] {
            Piece::Poly([a, b, c]) => a + x * (b + x * c),
            Piece::Mmr(first, powers) => {
                let [i, t, p] = v;
                let one = [i, t, p, i * t, i * p, t * p, i * t * p];
                let mut now = one;
                let mut sum = *first;
                for (n, factors) in powers.iter().enumerate() {
                    if n > 0 {
                        now.iter_mut().zip(one).for_each(|(a, b)| *a *= b);
                    }
                    sum += now.iter().zip(factors).map(|(a, b)| a * b).sum::<f32>();
                }
                sum
            }
        };
        let (lo, hi) = (self.pivots[0], self.pivots[self.pivots.len() - 1]);
        y.max(lo).min(hi)
    }

    /// The reshaped values of component `c` along a row of samples, given as codes to be
    /// taken `scale` times.
    pub(super) fn over(&self, c: usize, scale: f32, rows: [&[f32]; 3], out: &mut [f32]) {
        let samples = (rows[0].iter().zip(rows[1]).zip(rows[2]))
            .map(|((&a, &b), &c)| [a * scale, b * scale, c * scale]);
        // One regression for the whole range is what streams have.
        if let [Piece::Mmr(first, powers)] = &self.pieces[..] {
            let mut f = [[0.0; 7]; 3];
            f[..powers.len()].copy_from_slice(powers);
            let (lo, hi) = (self.pivots[0], self.pivots[1]);
            for (o, [i, t, p]) in out.iter_mut().zip(samples) {
                let one = [i, t, p, i * t, i * p, t * p, i * t * p];
                let mut sum = *first;
                for k in 0..7 {
                    let v = one[k];
                    sum += v * (f[0][k] + v * (f[1][k] + v * f[2][k]));
                }
                *o = sum.max(lo).min(hi);
            }
        } else {
            for (o, v) in out.iter_mut().zip(samples) {
                *o = self.at(v, c);
            }
        }
    }

    /// Whether the value depends on the component alone.
    pub(super) fn alone(&self) -> bool {
        self.pieces.iter().all(|p| matches!(p, Piece::Poly(_)))
    }
}

pub(super) type Matrix = [[f32; 3]; 3];

/// From the reshaped samples to light.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Colours {
    /// To cone responses in PQ, after taking `offset` off.
    pub(super) to_cones: Matrix,
    pub(super) offset: [f32; 3],
    /// The same responses as light, with the crosstalk taken out.
    pub(super) clear: Matrix,
}

impl Default for Colours {
    /// IPT with 2 % crosstalk, what every stream of profile 5 has.
    fn default() -> Colours {
        let m = |v: [i32; 9], one: f32| [0, 3, 6].map(|r| [0, 1, 2].map(|c| v[r + c] as f32 / one));
        Colours {
            to_cones: m(
                [8192, 799, 1681, 8192, -933, 1091, 8192, 267, -5545],
                8192.0,
            ),
            offset: [0.0, 0.5, 0.5],
            clear: m(
                [17081, -349, -349, -349, 17081, -349, -349, -349, 17081],
                16384.0,
            ),
        }
    }
}

/// The reshaping a picture has: its own, or that of an earlier one.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Shape {
    Own(u32, [Curve; 3]),
    Earlier(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Rpu {
    pub(super) shape: Shape,
    pub(super) colours: Option<Colours>,
}

impl Rpu {
    /// Reads the metadata from its first byte (after the prefix HEVC puts before it) to the
    /// checksum and the final 0x80. `None` when it is damaged or needs an enhancement layer.
    pub(super) fn read(b: &[u8]) -> Option<Rpu> {
        let end = b.iter().rposition(|&x| x != 0)?;
        let b = &b[..end];
        if b.len() < 5 || crc(b) != 0 {
            return None;
        }
        let mut r = Bits { b, at: 0 };
        (r.u(6)? == 2).then_some(())?;
        let format = r.u(11)?;
        // Profile and level.
        r.u(8)?;
        // The sequence's values are always there.
        (r.u(1)? == 1 && format & 0x700 == 0).then_some(())?;
        // How a chroma filter is given: not used.
        r.u(1)?;
        let whole = r.u(2)? == 0;
        let denominator = if whole {
            r.ue().filter(|n| (13..=32).contains(n))?
        } else {
            0
        };
        // How far the values are normalized; the range, which the curves see to.
        r.u(3)?;
        let base_bits = r.ue().filter(|n| *n <= 8)? + 8;
        r.ue()?;
        r.ue()?;
        r.u(5)?;
        let no_residual = r.u(1)? == 1;
        no_residual.then_some(())?;
        let has_colours = r.u(1)? == 1;
        let coefficient = |r: &mut Bits| -> Option<f32> {
            if whole {
                let n = i64::from(r.se()?);
                let part = i64::from(r.u(denominator)?);
                Some(((n << denominator) + part) as f32 / (1u64 << denominator) as f32)
            } else {
                Some(f32::from_bits(r.u(32)?)).filter(|v| v.is_finite())
            }
        };
        let shape = if r.u(1)? == 1 {
            Shape::Earlier(r.ue()?)
        } else {
            let id = r.ue()?;
            // Colour space and chroma format of the mapping.
            r.ue()?;
            r.ue()?;
            let mut pivots: [Vec<f32>; 3] = Default::default();
            for p in &mut pivots {
                let n = r.ue().filter(|n| *n < 8)? + 2;
                let mut sum = 0;
                for _ in 0..n {
                    sum += r.u(base_bits)?;
                    p.push((sum as f32 / ((1u32 << base_bits) - 1) as f32).min(1.0));
                }
            }
            // One partition, or the same curves for all.
            r.ue()?;
            r.ue()?;
            let mut curves = [(); 3].map(|()| None);
            for (pivots, out) in pivots.into_iter().zip(&mut curves) {
                let mut pieces = Vec::new();
                for _ in 1..pivots.len() {
                    pieces.push(match r.ue()? {
                        0 => {
                            let order = r.ue().filter(|n| *n < 2)? + 1;
                            // Straight lines given by their ends: nothing is known to do it.
                            if order == 1 && r.u(1)? == 1 {
                                return None;
                            }
                            let mut c = [0.0; 3];
                            for c in &mut c[..=order as usize] {
                                *c = coefficient(&mut r)?;
                            }
                            Piece::Poly(c)
                        }
                        1 => {
                            let order = r.u(2).filter(|n| *n < 3)? + 1;
                            let first = coefficient(&mut r)?;
                            let mut powers = Vec::new();
                            for _ in 0..order {
                                let mut f = [0.0; 7];
                                for f in &mut f {
                                    *f = coefficient(&mut r)?;
                                }
                                powers.push(f);
                            }
                            Piece::Mmr(first, powers)
                        }
                        _ => return None,
                    });
                }
                *out = Some(Curve { pivots, pieces });
            }
            let [Some(a), Some(b), Some(c)] = curves else {
                return None;
            };
            Shape::Own(id, [a, b, c])
        };
        let mut colours = None;
        if has_colours {
            // Which set this is, which one is current, and whether a scene begins.
            for _ in 0..3 {
                r.ue()?;
            }
            let matrix = |r: &mut Bits, one: f32| -> Option<Matrix> {
                let mut m = [[0.0; 3]; 3];
                for v in m.iter_mut().flatten() {
                    *v = f32::from(r.u(16)? as u16 as i16) / one;
                }
                Some(m)
            };
            let to_cones = matrix(&mut r, 8192.0)?;
            let mut offset = [0.0; 3];
            for o in &mut offset {
                *o = r.u(32)? as f32 / (1u32 << 28) as f32;
            }
            colours = Some(Colours {
                to_cones,
                offset,
                clear: matrix(&mut r, 16384.0)?,
            });
        }
        Some(Rpu { shape, colours })
    }
}

/// CRC-32 with the most significant bit first, from all ones: 0 over data and its checksum.
pub(super) fn crc(b: &[u8]) -> u32 {
    b.iter().fold(!0, |c, &x| {
        (0..8).fold(c ^ u32::from(x) << 24, |c, _| {
            c << 1 ^ if c >> 31 == 1 { 0x04C1_1DB7 } else { 0 }
        })
    })
}

struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn u(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u64;
        for _ in 0..n {
            let x = *self.b.get(self.at / 8)? >> (7 - self.at % 8) & 1;
            v = v << 1 | u64::from(x);
            self.at += 1;
        }
        Some(v as u32)
    }

    /// Exp-Golomb.
    fn ue(&mut self) -> Option<u32> {
        let mut n = 0;
        while self.u(1)? == 0 {
            n += 1;
            if n > 31 {
                return None;
            }
        }
        Some((1u32 << n) - 1 + self.u(n)?)
    }

    fn se(&mut self) -> Option<i32> {
        let v = i64::from(self.ue()?);
        Some(if v % 2 == 1 { (v + 1) / 2 } else { -(v / 2) } as i32)
    }
}

/// The metadata of an HEVC access unit whose NAL units have lengths of `ls` bytes.
pub(super) fn in_hevc(sample: &[u8], ls: usize) -> Option<Rpu> {
    let mut rest = sample;
    let mut found = None;
    while rest.len() > ls {
        let (n, after) = rest.split_at(ls);
        let n = n.iter().fold(0usize, |a, &x| a << 8 | usize::from(x));
        let nal = after.get(..n).unwrap_or(after);
        if nal.len() > 3 && nal[0] >> 1 & 63 == 62 && nal[2] == 25 {
            found = Some(nal);
        }
        rest = &after[nal.len()..];
    }
    Rpu::read(&crate::ts::unescape(&found?[3..]))
}

/// The metadata of an AV1 temporal unit.
pub(super) fn in_av1(sample: &[u8]) -> Option<Rpu> {
    let leb = |b: &[u8], at: &mut usize| -> Option<usize> {
        let mut v = 0usize;
        for i in 0..8 {
            let x = *b.get(*at)?;
            *at += 1;
            v |= usize::from(x & 0x7F) << (7 * i);
            if x < 0x80 {
                return Some(v);
            }
        }
        None
    };
    let mut at = 0;
    while at < sample.len() {
        let head = sample[at];
        at += 1 + usize::from(head >> 2 & 1);
        let size = match head >> 1 & 1 {
            1 => leb(sample, &mut at)?,
            _ => sample.len().checked_sub(at)?,
        };
        let body = sample.get(at..at.checked_add(size)?)?;
        at += size;
        // Metadata of kind T.35, from Dolby (country, provider, the provider's own code).
        let mark = [4, 0xB5, 0x00, 0x3B, 0x00, 0x00, 0x08, 0x00];
        if head >> 3 & 15 == 5
            && let Some(emdf) = body.strip_prefix(&mark)
        {
            return Rpu::read(&unwrapped(emdf)?);
        }
    }
    None
}

/// What the EMDF container holds; its fields always have the same values here.
fn unwrapped(b: &[u8]) -> Option<Vec<u8>> {
    let mut r = Bits { b, at: 0 };
    (r.u(27)? == 0x01BE_6841).then_some(())?;
    let mut size = r.u(8)?;
    while r.u(1)? == 1 {
        size = (size + 1).checked_mul(256)? + r.u(8)?;
        (size < 4096).then_some(())?;
    }
    (0..size).map(|_| r.u(8).map(|v| v as u8)).collect()
}
