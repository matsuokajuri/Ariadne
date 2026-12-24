//! DVB subtitles (ETSI EN 300 743): the picture subtitles of European broadcasts, in transport
//! streams and Matroska's `S_DVBSUB`.
//!
//! A display set is a run of segments: the display's size (DDS), a page naming the regions it
//! shows and where (PCS), regions with their size and objects (RCS), colour tables (CDS) and
//! run-length coded objects (ODS), closed by END. A page lasts until the next one, or until its
//! time-out. Regions keep what was drawn in them until a page in state "mode change" (or
//! "acquisition point") starts them anew.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{Bitmap, Body, Cue, Track};

const PAGE: u8 = 0x10;
const REGION: u8 = 0x11;
const CLUT: u8 = 0x12;
const OBJECT: u8 = 0x13;
const DISPLAY: u8 = 0x14;
const END: u8 = 0x80;

/// The largest region side taken seriously.
const MAX_SIDE: u16 = 4096;

/// A colour table: the 2, 4 and 8-bit families.
#[derive(Clone)]
struct Table {
    c2: [[u8; 4]; 4],
    c4: [[u8; 4]; 16],
    c8: Box<[[u8; 4]; 256]>,
}

impl Default for Table {
    /// The default tables (EN 300 743 clause 10), which hold until entries are sent.
    fn default() -> Table {
        let bit = |v: usize, m: usize, on: u8| if v & m != 0 { on } else { 0 };
        let c4 = std::array::from_fn(|i| {
            if i == 0 {
                return [0; 4];
            }
            let on = if i & 8 != 0 { 127 } else { 255 };
            [bit(i, 1, on), bit(i, 2, on), bit(i, 4, on), 255]
        });
        let c8 = std::array::from_fn(|i| {
            if i == 0 {
                return [0; 4];
            }
            if i < 8 {
                return [bit(i, 1, 255), bit(i, 2, 255), bit(i, 4, 255), 63];
            }
            let two = |lo: usize, hi: usize, a: u8, b: u8| bit(i, lo, a) + bit(i, hi, b);
            let mix = |a: u8, b: u8, base: u8, alpha: u8| {
                [
                    base + two(0x01, 0x10, a, b),
                    base + two(0x02, 0x20, a, b),
                    base + two(0x04, 0x40, a, b),
                    alpha,
                ]
            };
            match i & 0x88 {
                0x00 => mix(85, 170, 0, 255),
                0x08 => mix(85, 170, 0, 127),
                0x80 => mix(43, 85, 127, 255),
                _ => mix(43, 85, 0, 255),
            }
        });
        Table {
            c2: [
                [0; 4],
                [255, 255, 255, 255],
                [0, 0, 0, 255],
                [127, 127, 127, 255],
            ],
            c4,
            c8: Box::new(c8),
        }
    }
}

struct Region {
    w: u16,
    h: u16,
    /// Bits per pixel: 2, 4 or 8.
    depth: u8,
    table: u8,
    px: Vec<u8>,
    /// Objects and where they go.
    objects: Vec<(u16, u16, u16)>,
}

/// Decodes a DVB subtitle stream packet by packet.
pub struct Decoder {
    /// The composition page and the ancillary page shared between languages.
    pages: (u16, u16),
    /// The display's size; and where a window in it starts.
    size: (u16, u16),
    window: (u16, u16),
    tables: HashMap<u8, Table>,
    regions: HashMap<u8, Region>,
    /// The regions the page shows, where.
    shown: Vec<(u8, u16, u16)>,
    /// How long the page may stand.
    timeout_us: i64,
    /// A page came in this display set.
    fresh: bool,
    /// Something was drawn since the page was put together.
    drawn: bool,
    open: Option<Cue>,
    /// When the open cue times out.
    limit_us: i64,
    done: Vec<Cue>,
}

impl Decoder {
    /// `private`: the composition and ancillary page ids (Matroska's codec data, and the
    /// subtitling descriptor's last four bytes). Without them every page is taken.
    pub fn new(private: &[u8]) -> Decoder {
        let id = |i: usize| match private.get(i..i + 2) {
            Some(b) => u16::from_be_bytes([b[0], b[1]]),
            None => 0,
        };
        Decoder {
            pages: if private.len() >= 4 {
                (id(0), id(2))
            } else {
                (0, 0)
            },
            size: (720, 576),
            window: (0, 0),
            tables: HashMap::new(),
            regions: HashMap::new(),
            shown: Vec::new(),
            timeout_us: 0,
            fresh: false,
            drawn: false,
            open: None,
            limit_us: i64::MAX,
            done: Vec::new(),
        }
    }

    /// One PES packet's payload, or a Matroska block (without the two bytes before the first
    /// segment).
    /// `dur_us`: how long the container says it stands.
    pub fn packet(&mut self, data: &[u8], pts_us: i64, dur_us: Option<i64>) {
        let mut d = match data {
            [0x20, _, rest @ ..] => rest,
            d => d,
        };
        while let [0x0F, kind, p1, p2, l1, l2, rest @ ..] = d {
            let page = u16::from_be_bytes([*p1, *p2]);
            let len = usize::from(u16::from_be_bytes([*l1, *l2]));
            let body = &rest[..len.min(rest.len())];
            d = &rest[body.len()..];
            let mine = self.pages == (0, 0) || page == self.pages.0 || page == self.pages.1;
            if mine {
                self.segment(*kind, body, pts_us);
            }
        }
        // Some encoders leave the END segment out: a page ends with its packet.
        self.end(pts_us);
        if let Some(d) = dur_us.filter(|d| *d > 0) {
            self.limit_us = pts_us + d;
        }
    }

    fn segment(&mut self, kind: u8, d: &[u8], pts_us: i64) {
        // A broken segment changes nothing.
        let _ = match kind {
            PAGE => self.page(d),
            REGION => self.region(d),
            CLUT => self.clut(d),
            OBJECT => self.object(d),
            DISPLAY => self.display(d),
            END => {
                self.end(pts_us);
                Some(())
            }
            _ => None,
        };
    }

    fn display(&mut self, d: &[u8]) -> Option<()> {
        let at = |i: usize| Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]));
        self.size = (at(1)?.saturating_add(1), at(3)?.saturating_add(1));
        self.window = if d[0] & 0x08 != 0 {
            (at(5)?, at(9)?)
        } else {
            (0, 0)
        };
        Some(())
    }

    fn page(&mut self, d: &[u8]) -> Option<()> {
        let (timeout, state) = (*d.first()?, (*d.get(1)? >> 2) & 3);
        // Acquisition point and mode change: everything is sent again.
        if state != 0 {
            self.regions.clear();
            self.tables.clear();
        }
        // 0 would take the page away at once.
        self.timeout_us = i64::from(if timeout == 0 { 30 } else { timeout }) * 1_000_000;
        self.shown = d[2..]
            .chunks_exact(6)
            .map(|r| {
                (
                    r[0],
                    u16::from_be_bytes([r[2], r[3]]),
                    u16::from_be_bytes([r[4], r[5]]),
                )
            })
            .collect();
        self.fresh = true;
        Some(())
    }

    fn region(&mut self, d: &[u8]) -> Option<()> {
        let id = *d.first()?;
        let fill = d.get(1)? & 0x08 != 0;
        let w = u16::from_be_bytes([*d.get(2)?, *d.get(3)?]);
        let h = u16::from_be_bytes([*d.get(4)?, *d.get(5)?]);
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
            return None;
        }
        let depth = match (d.get(6)? >> 2) & 7 {
            1 => 2,
            2 => 4,
            3 => 8,
            _ => return None,
        };
        let (table, c8, rest) = (*d.get(7)?, *d.get(8)?, *d.get(9)?);
        let colour = match depth {
            2 => (rest >> 2) & 3,
            4 => rest >> 4,
            _ => c8,
        };
        let r = self.regions.entry(id).or_insert_with(|| Region {
            w: 0,
            h: 0,
            depth,
            table,
            px: Vec::new(),
            objects: Vec::new(),
        });
        if (r.w, r.h) != (w, h) || fill {
            r.px.clear();
            r.px.resize(
                usize::from(w) * usize::from(h),
                if fill { colour } else { 0 },
            );
        }
        (r.w, r.h, r.depth, r.table) = (w, h, depth, table);
        r.objects.clear();
        let mut p = 10;
        while let Some(o) = d.get(p..p + 6) {
            let kind = o[2] >> 6;
            let x = u16::from_be_bytes([o[2] & 0x0F, o[3]]);
            let y = u16::from_be_bytes([o[4] & 0x0F, o[5]]);
            r.objects.push((u16::from_be_bytes([o[0], o[1]]), x, y));
            // Characters carry their two colours.
            p += if kind == 1 || kind == 2 { 8 } else { 6 };
        }
        Some(())
    }

    fn clut(&mut self, d: &[u8]) -> Option<()> {
        let t = self.tables.entry(*d.first()?).or_default();
        let mut p = 2;
        while let Some(&[id, flags]) = d.get(p..).and_then(|r| r.first_chunk::<2>()) {
            p += 2;
            let (y, cr, cb, t_) = if flags & 1 != 0 {
                let &[y, cr, cb, t] = d.get(p..)?.first_chunk::<4>()?;
                p += 4;
                (y, cr, cb, t)
            } else {
                let &[a, b] = d.get(p..)?.first_chunk::<2>()?;
                p += 2;
                let v = u16::from_be_bytes([a, b]);
                (
                    (v >> 10) as u8 * 4,
                    ((v >> 6) & 15) as u8 * 16,
                    ((v >> 2) & 15) as u8 * 16,
                    (v & 3) as u8 * 64,
                )
            };
            // Luma 0 means fully transparent.
            let c = if y == 0 {
                [0; 4]
            } else {
                bt601(y, cb, cr, 255 - t_)
            };
            let i = usize::from(id);
            if flags & 0x80 != 0 && i < 4 {
                t.c2[i] = c;
            }
            if flags & 0x40 != 0 && i < 16 {
                t.c4[i] = c;
            }
            if flags & 0x20 != 0 {
                t.c8[i] = c;
            }
        }
        Some(())
    }

    fn object(&mut self, d: &[u8]) -> Option<()> {
        let id = u16::from_be_bytes([*d.first()?, *d.get(1)?]);
        let flags = *d.get(2)?;
        let keep = flags & 0x02 != 0;
        // Coded as characters: rare, and their font is the receiver's own business.
        if (flags >> 2) & 3 != 0 {
            return None;
        }
        let top = usize::from(u16::from_be_bytes([*d.get(3)?, *d.get(4)?]));
        let bottom = usize::from(u16::from_be_bytes([*d.get(5)?, *d.get(6)?]));
        let data = d.get(7..)?;
        let a = &data[..top.min(data.len())];
        let b = data.get(top..).unwrap_or_default();
        let b = &b[..bottom.min(b.len())];
        // Without its own lines the bottom field repeats the top one's.
        let b = if bottom == 0 { a } else { b };
        for r in self.regions.values_mut() {
            for k in 0..r.objects.len() {
                let (o, x, y) = r.objects[k];
                if o == id {
                    self.drawn = true;
                    r.draw(a, x, y, keep);
                    r.draw(b, x, y.saturating_add(1), keep);
                }
            }
        }
        Some(())
    }

    /// The display set is complete: what stood before ends, what it shows begins.
    fn end(&mut self, pts_us: i64) {
        let drawn = std::mem::take(&mut self.drawn);
        if !std::mem::take(&mut self.fresh) {
            // The rest of a display set split over packets of the same time.
            if drawn
                && self.open.as_ref().is_some_and(|c| c.start_us == pts_us)
                && let Some(b) = self.compose()
                && let Some(c) = &mut self.open
            {
                c.body = Body::Bitmap(b);
            }
            return;
        }
        let cue = self.compose().map(|b| Cue {
            start_us: pts_us,
            end_us: pts_us,
            body: Body::Bitmap(b),
        });
        // The same page sent again (for viewers who tune in now) goes on.
        if let (Some(a), Some(b)) = (&self.open, &cue)
            && a.body == b.body
            && pts_us <= self.limit_us
        {
            self.limit_us = pts_us + self.timeout_us;
            return;
        }
        self.close(pts_us);
        self.open = cue;
        self.limit_us = pts_us + self.timeout_us;
    }

    fn close(&mut self, at_us: i64) {
        if let Some(mut c) = self.open.take() {
            c.end_us = at_us.min(self.limit_us);
            self.done.push(c);
        }
    }

    /// The page's regions as one picture, cropped to what is not transparent.
    fn compose(&self) -> Option<Bitmap> {
        let default = Table::default();
        let mut rows: Vec<(i64, i64, usize, &Region, &Table)> = Vec::new();
        for (id, x, y) in &self.shown {
            let Some(r) = self.regions.get(id) else {
                continue;
            };
            let t = self.tables.get(&r.table).unwrap_or(&default);
            let (x, y) = (
                i64::from(*x) + i64::from(self.window.0),
                i64::from(*y) + i64::from(self.window.1),
            );
            rows.extend((0..usize::from(r.h)).map(|k| (x, y + k as i64, k, r, t)));
        }
        let ink = |r: &Region, t: &Table, k: usize| {
            let w = usize::from(r.w);
            let row = &r.px[k * w..(k + 1) * w];
            let clear = |c: &u8| t.colour(r.depth, *c)[3] == 0;
            let a = row.iter().position(|c| !clear(c))?;
            let b = row.iter().rposition(|c| !clear(c))?;
            Some((a as i64, b as i64 + 1))
        };
        // The box around the ink.
        let mut edge: Option<[i64; 4]> = None;
        for &(x, y, k, r, t) in &rows {
            let Some((a, b)) = ink(r, t, k) else {
                continue;
            };
            let e = edge.get_or_insert([x + a, y, x + b, y + 1]);
            *e = [
                e[0].min(x + a),
                e[1].min(y),
                e[2].max(x + b),
                e[3].max(y + 1),
            ];
        }
        let [x0, y0, x1, y1] = edge?;
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        if w * h > 1 << 25 {
            return None;
        }
        let mut rgba = vec![0u8; w * h * 4];
        for (x, y, k, r, t) in rows {
            let rw = usize::from(r.w);
            for (i, &c) in r.px[k * rw..(k + 1) * rw].iter().enumerate() {
                let c = t.colour(r.depth, c);
                let (px, py) = (x + i as i64 - x0, y - y0);
                if c[3] > 0 && (0..w as i64).contains(&px) && (0..h as i64).contains(&py) {
                    let at = (py as usize * w + px as usize) * 4;
                    rgba[at..at + 4].copy_from_slice(&c);
                }
            }
        }
        // A region may reach past the display its stream claims.
        let canvas = (
            u32::from(self.size.0).max(x1 as u32),
            u32::from(self.size.1).max(y1 as u32),
        );
        Some(Bitmap {
            x: x0 as u32,
            y: y0 as u32,
            w: w as u32,
            h: h as u32,
            canvas,
            rgba: Arc::from(rgba),
        })
    }

    /// The cues; the last one ends at its time-out, or at `end_us`.
    pub fn finish(mut self, end_us: Option<i64>) -> Track {
        self.close(end_us.unwrap_or(i64::MAX));
        Track::new(self.done)
    }
}

impl Table {
    fn colour(&self, depth: u8, c: u8) -> [u8; 4] {
        match depth {
            2 => self.c2[usize::from(c & 3)],
            4 => self.c4[usize::from(c & 15)],
            _ => self.c8[usize::from(c)],
        }
    }
}

/// Bits from the most significant on.
struct Bits<'a>(&'a [u8], usize);

impl Bits<'_> {
    fn take(&mut self, n: usize) -> Option<u8> {
        let mut v = 0;
        for _ in 0..n {
            let b = self.0.get(self.1 / 8)?;
            v = v << 1 | (b >> (7 - self.1 % 8)) & 1;
            self.1 += 1;
        }
        Some(v)
    }

    /// Bytes up to the next whole one.
    fn used(&self) -> usize {
        self.1.div_ceil(8)
    }
}

impl Region {
    /// Every other line of an object, from line `y` on.
    fn draw(&mut self, mut d: &[u8], x: u16, mut y: u16, keep: bool) {
        // Maps from few to many colours (they can be sent anew).
        let mut up24: [u8; 4] = [0x0, 0x7, 0x8, 0xF];
        let mut up28: [u8; 4] = [0x00, 0x77, 0x88, 0xFF];
        let mut up48: [u8; 16] = std::array::from_fn(|i| i as u8 * 0x11);
        let mut at = x;
        while let [kind, rest @ ..] = d {
            d = rest;
            match kind {
                0x10..=0x12 => {
                    let mut b = Bits(d, 0);
                    let bits = [2, 4, 8][usize::from(kind - 0x10)];
                    while let Some((n, c)) = run(&mut b, bits) {
                        if n == 0 {
                            break;
                        }
                        // What the code means in a region of more (or fewer) colours.
                        let to = match (bits, self.depth) {
                            (2, 4) => up24[usize::from(c)],
                            (2, 8) => up28[usize::from(c)],
                            (4, 8) => up48[usize::from(c)],
                            (4, 2) => c >> 2,
                            (8, 4) => c >> 4,
                            (8, 2) => c >> 6,
                            _ => c,
                        };
                        // A non-modifying colour leaves what is there.
                        if !(keep && c == 1) {
                            self.fill(at, y, n, to);
                        }
                        at = at.saturating_add(n);
                    }
                    d = d.get(b.used()..).unwrap_or_default();
                }
                0x20 => {
                    let Some(&[a, b]) = d.first_chunk::<2>() else {
                        return;
                    };
                    up24 = [a >> 4, a & 15, b >> 4, b & 15];
                    d = &d[2..];
                }
                0x21 => {
                    let Some(m) = d.first_chunk::<4>() else {
                        return;
                    };
                    up28 = *m;
                    d = &d[4..];
                }
                0x22 => {
                    let Some(m) = d.first_chunk::<16>() else {
                        return;
                    };
                    up48 = *m;
                    d = &d[16..];
                }
                0xF0 => {
                    at = x;
                    y = y.saturating_add(2);
                }
                _ => return,
            }
        }
    }

    fn fill(&mut self, x: u16, y: u16, n: u16, c: u8) {
        if y >= self.h || x >= self.w {
            return;
        }
        let from = usize::from(y) * usize::from(self.w) + usize::from(x);
        let n = usize::from(n.min(self.w - x));
        self.px[from..from + n].fill(c);
    }
}

/// One run of a pixel string: its length and colour. Length 0 ends the string.
fn run(b: &mut Bits, bits: usize) -> Option<(u16, u8)> {
    let c = b.take(bits)?;
    if c != 0 {
        return Some((1, c));
    }
    let long = |b: &mut Bits, n: usize, plus: u16| Some(u16::from(b.take(n)?) + plus);
    match bits {
        2 => {
            if b.take(1)? == 1 {
                let n = long(b, 3, 3)?;
                return Some((n, b.take(2)?));
            }
            if b.take(1)? == 1 {
                return Some((1, 0));
            }
            match b.take(2)? {
                0 => Some((0, 0)),
                1 => Some((2, 0)),
                2 => {
                    let n = long(b, 4, 12)?;
                    Some((n, b.take(2)?))
                }
                _ => {
                    let n = long(b, 8, 29)?;
                    Some((n, b.take(2)?))
                }
            }
        }
        4 => {
            if b.take(1)? == 0 {
                let n = b.take(3)?;
                return Some(if n == 0 {
                    (0, 0)
                } else {
                    (u16::from(n) + 2, 0)
                });
            }
            if b.take(1)? == 0 {
                let n = long(b, 2, 4)?;
                return Some((n, b.take(4)?));
            }
            match b.take(2)? {
                0 => Some((1, 0)),
                1 => Some((2, 0)),
                2 => {
                    let n = long(b, 4, 9)?;
                    Some((n, b.take(4)?))
                }
                _ => {
                    let n = long(b, 8, 25)?;
                    Some((n, b.take(4)?))
                }
            }
        }
        _ => {
            let coloured = b.take(1)? == 1;
            let n = u16::from(b.take(7)?);
            if coloured {
                Some((n.max(1), b.take(8)?))
            } else {
                Some((n, 0))
            }
        }
    }
}

/// BT.601 limited-range YCbCr and alpha to straight RGBA.
fn bt601(y: u8, cb: u8, cr: u8, a: u8) -> [u8; 4] {
    let y = (f32::from(y) - 16.0) * 1.164;
    let (cb, cr) = (f32::from(cb) - 128.0, f32::from(cr) - 128.0);
    let c = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    [
        c(y + 1.596 * cr),
        c(y - 0.392 * cb - 0.813 * cr),
        c(y + 2.017 * cb),
        a,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(kind: u8, page: u16, body: &[u8]) -> Vec<u8> {
        let mut s = vec![0x0F, kind];
        s.extend(page.to_be_bytes());
        s.extend((body.len() as u16).to_be_bytes());
        s.extend(body);
        s
    }

    /// A page with one region at 100, 200 of 8×4 dots, `depth` bits each, filled with colour
    /// 1, and an object of two lines a field at 2, 0.
    fn set(page: u16, depth: u8, top: &[u8], bottom: &[u8]) -> Vec<u8> {
        let d = depth.trailing_zeros() as u8;
        let mut out = vec![0x20, 0];
        out.extend(segment(DISPLAY, page, &[0, 4, 0xFF, 2, 0xCF]));
        out.extend(segment(PAGE, page, &[5, 0x08, 0, 0xFF, 0, 100, 0, 200]));
        let region = [
            0,
            0x0F,
            0,
            8,
            0,
            4,
            d << 5 | d << 2,
            0,
            1,
            0x14,
            0,
            7,
            0,
            2,
            0,
            0,
        ];
        out.extend(segment(REGION, page, &region));
        // Colour 1 of the 4-bit table is red (in full), of the 8-bit one half clear (short).
        let red = [1, 0x41, 81, 240, 90, 0];
        let half = [1, 0x20, 0x55, 0x83];
        out.extend(segment(CLUT, page, &[&[0, 0][..], &red, &half].concat()));
        let mut object = vec![0, 7, 0];
        object.extend((top.len() as u16).to_be_bytes());
        object.extend((bottom.len() as u16).to_be_bytes());
        object.extend(top);
        object.extend(bottom);
        out.extend(segment(OBJECT, page, &object));
        out.extend(segment(END, page, &[]));
        out.push(0xFF);
        out
    }

    fn bitmap(t: &Track, i: usize) -> &Bitmap {
        match &t.cues[i].body {
            Body::Bitmap(b) => b,
            Body::Text(_) => panic!("bitmap"),
        }
    }

    fn row(b: &Bitmap, y: usize) -> Vec<[u8; 4]> {
        let w = b.w as usize * 4;
        let row = &b.rgba[y * w..(y + 1) * w];
        row.chunks_exact(4).map(|c| c.try_into().unwrap()).collect()
    }

    #[test]
    fn four_bit_objects_in_two_fields() {
        // Colour 8, three of 2, two of 0; next line: five of 9. The bottom field repeats it.
        let lines = [0x11, 0x82, 0x22, 0x0D, 0, 0xF0, 0x11, 0x09, 0x90, 0];
        let mut d = Decoder::new(&[0, 1, 0, 2]);
        d.packet(&set(1, 4, &lines, &[]), 1_000_000, None);
        d.packet(&set(9, 4, &lines, &[]), 1_500_000, None);
        d.packet(&set(1, 4, &lines, &[]), 3_000_000, None);
        let t = d.finish(None);
        // The other service's page is not ours, and ours sent again goes on to its time-out.
        assert_eq!(t.cues.len(), 1);
        assert_eq!(
            (t.cues[0].start_us, t.cues[0].end_us),
            (1_000_000, 8_000_000)
        );
        let b = bitmap(&t, 0);
        assert_eq!((b.x, b.y, b.w, b.h), (100, 200, 8, 4));
        assert_eq!(b.canvas, (1280, 720));
        let (red, black, green) = ([254, 0, 0, 255], [0, 0, 0, 255], [0, 255, 0, 255]);
        let first = row(b, 0);
        assert_eq!(first[..3], [red, red, black]);
        assert_eq!(first[3..], [green, green, green, [0; 4], [0; 4]]);
        assert_eq!(first, row(b, 1));
    }

    #[test]
    fn runs_of_every_depth() {
        let take = |bits: usize, d: &[u8]| {
            let mut b = Bits(d, 0);
            let mut out = Vec::new();
            while let Some((n, c)) = run(&mut b, bits)
                && n > 0
            {
                out.push((n, c));
            }
            (out, b.used())
        };
        // 2 bits: one of 3; 0 0 0 1 → two of 0; 1 + 3 bits → 3–10; 4 bits → 12–27; 8 → 29 on.
        let two = [
            0b1100_0001,
            0b0011_0110,
            0b0000_1000,
            0b0101_0000,
            0b1100_0000,
            0b0111_0000,
        ];
        let (runs, _) = take(2, &two);
        assert_eq!(runs, [(1, 3), (2, 0), (8, 2), (13, 1), (30, 3)]);
        // 4 bits: one of 5; three of 0; four of 7; nine of 2; 25 of 1; one of 0.
        let four = [0x50, 0x10, 0x87, 0x0E, 0x02, 0x0F, 0x00, 0x10, 0xC0, 0x00];
        assert_eq!(
            take(4, &four),
            (vec![(1, 5), (3, 0), (4, 7), (9, 2), (25, 1), (1, 0)], 10)
        );
        let eight = [0x12, 0x00, 0x05, 0x00, 0x84, 0x33, 0x00, 0x00, 0x99];
        assert_eq!(take(8, &eight), (vec![(1, 0x12), (5, 0), (4, 0x33)], 8));
    }

    #[test]
    fn few_colours_in_a_region_of_many() {
        // 2-bit pixels in a region of 8 bits, through a table sent with them.
        let lines = [0x21, 0, 0x77, 0x11, 0xFF, 0x10, 0b0110_1100, 0, 0xF0];
        let mut d = Decoder::new(&[]);
        d.packet(&set(3, 8, &lines, &lines), 0, Some(2_000_000));
        let t = d.finish(None);
        assert_eq!(t.cues[0].end_us, 2_000_000);
        let table = Table::default();
        let line = row(bitmap(&t, 0), 0);
        assert_eq!(line[1][3], 63, "the short form of colour 1: {line:?}");
        let want = [0x77, 0x11, 0xFF].map(|c: usize| table.c8[c]);
        assert_eq!(line[2..5], want);
    }

    #[test]
    fn an_empty_page_clears() {
        let lines = [0x11, 0x33, 0x30, 0];
        let mut d = Decoder::new(&[0, 1, 0, 1]);
        d.packet(&set(1, 4, &lines, &[]), 1_000_000, None);
        let clear = [segment(PAGE, 1, &[5, 0x10]), segment(END, 1, &[])].concat();
        // Matroska leaves the two bytes before the segments out.
        d.packet(&clear, 2_500_000, None);
        let t = d.finish(None);
        assert_eq!(t.cues.len(), 1);
        assert_eq!(t.cues[0].end_us, 2_500_000);
    }

    #[test]
    fn broken_data_is_harmless() {
        let whole = set(1, 8, &[0x12, 5, 0, 0x90, 7, 0, 0, 0xF0], &[]);
        for i in 0..whole.len() {
            let mut d = Decoder::new(&[]);
            d.packet(&whole[..i], 0, None);
            for v in [0, 0x7F, 0xFF] {
                let mut w = whole.clone();
                w[i] = v;
                d.packet(&w, 1000 * i as i64, None);
            }
            d.finish(None);
        }
    }
}
