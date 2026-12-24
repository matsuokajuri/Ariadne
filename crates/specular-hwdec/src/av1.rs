//! AV1 headers for the hardware decoder: the sequence header, the frame headers and the tile
//! groups (AV1 Bitstream & Decoding Process Specification, sections 5 and 7), read and checked
//! in safe Rust. The device gets the values and the tiles' bytes; the pictures' slots are the
//! device's business ([`crate::d3d12`]).

use crate::Error;

/// Reference slots of a stream.
pub const SLOTS: usize = 8;
/// References of an inter frame (LAST to ALTREF).
pub const REFS: usize = 7;
/// `primary_ref_frame` of a frame that starts from the defaults.
pub const NO_PRIMARY: u8 = 7;
/// The largest number of tile columns and rows.
pub const MAX_TILES: usize = 64;

/// `frame_type`.
pub const KEY: u8 = 0;
pub const INTER: u8 = 1;
pub const INTRA_ONLY: u8 = 2;
pub const SWITCH: u8 = 3;

type R<T> = Result<T, Error>;

fn bad(s: &str) -> Error {
    Error::Malformed(format!("AV1: {s}"))
}

// ------------------------------------------------------------------------------------- bits

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, pos: 0 }
    }
    fn bit(&mut self) -> R<u32> {
        let b = *self
            .data
            .get(self.pos / 8)
            .ok_or_else(|| bad("header cut short"))?;
        let v = (b >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Ok(u32::from(v))
    }
    fn flag(&mut self) -> R<bool> {
        Ok(self.bit()? == 1)
    }
    /// `f(n)`, `n` up to 32.
    fn f(&mut self, n: u32) -> R<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Ok(v)
    }
    fn u8(&mut self, n: u32) -> R<u8> {
        Ok(self.f(n)? as u8)
    }
    /// `su(n)`: `n` bits, two's complement.
    fn su(&mut self, n: u32) -> R<i32> {
        let v = self.f(n)? as i32;
        Ok(if v & (1 << (n - 1)) != 0 {
            v - (1 << n)
        } else {
            v
        })
    }
    /// `ns(n)`: a value below `n`.
    fn ns(&mut self, n: u32) -> R<u32> {
        if n <= 1 {
            return Ok(0);
        }
        let w = 32 - n.leading_zeros();
        let m = (1u32 << w) - n;
        let v = self.f(w - 1)?;
        if v < m {
            return Ok(v);
        }
        Ok((v << 1) - m + self.bit()?)
    }
    fn uvlc(&mut self) -> R<()> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
        }
        self.f(zeros.min(32))?;
        Ok(())
    }
    fn align(&mut self) {
        self.pos = self.pos.next_multiple_of(8);
    }
}

fn leb128(data: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for i in 0..8 {
        let b = *data.get(i)?;
        v |= u64::from(b & 0x7F) << (7 * i);
        if b & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

// --------------------------------------------------------------------------------- sequence

/// The sequence header, as far as decoding needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sequence {
    pub profile: u8,
    reduced: bool,
    /// `operating_point_idc[0]`: the layers of the first operating point.
    idc: u32,
    /// Per operating point: its layers when it has decoder model parameters.
    op_model: Vec<Option<u32>>,
    decoder_model: bool,
    equal_interval: bool,
    removal_time_bits: u32,
    presentation_time_bits: u32,
    width_bits: u32,
    height_bits: u32,
    pub max_width: u32,
    pub max_height: u32,
    /// Lengths of `delta_frame_id_minus_1` and `current_frame_id`, when frames have ids.
    frame_ids: Option<(u32, u32)>,
    pub sb128: bool,
    pub filter_intra: bool,
    pub intra_edge_filter: bool,
    pub interintra_compound: bool,
    pub masked_compound: bool,
    pub warped_motion: bool,
    pub dual_filter: bool,
    pub order_hint: bool,
    pub jnt_comp: bool,
    pub ref_frame_mvs: bool,
    /// 0, 1, or 2: each frame says.
    screen_content: u8,
    integer_mv: u8,
    pub order_hint_bits: u32,
    superres: bool,
    pub cdef: bool,
    pub restoration: bool,
    pub bit_depth: u8,
    pub mono: bool,
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub full_range: bool,
    pub ss_x: bool,
    pub ss_y: bool,
    /// `chroma_sample_position`: 1 left, 2 top-left.
    pub chroma_position: u8,
    separate_uv_delta_q: bool,
    pub film_grain: bool,
}

const SELECT: u8 = 2;

impl Sequence {
    fn read(data: &[u8]) -> R<Sequence> {
        let mut r = Bits::new(data);
        let mut s = Sequence {
            profile: r.u8(3)?,
            ..Default::default()
        };
        r.bit()?; // still_picture
        s.reduced = r.flag()?;
        if s.reduced {
            r.f(5)?;
            s.op_model = vec![None];
        } else {
            let mut delay_bits = 0;
            if r.flag()? {
                r.f(32)?;
                r.f(32)?;
                s.equal_interval = r.flag()?;
                if s.equal_interval {
                    r.uvlc()?;
                }
                s.decoder_model = r.flag()?;
                if s.decoder_model {
                    delay_bits = r.f(5)? + 1;
                    r.f(32)?;
                    s.removal_time_bits = r.f(5)? + 1;
                    s.presentation_time_bits = r.f(5)? + 1;
                }
            }
            let display_delay = r.flag()?;
            for i in 0..=r.f(5)? {
                let idc = r.f(12)?;
                if i == 0 {
                    s.idc = idc;
                }
                if r.f(5)? > 7 {
                    r.bit()?;
                }
                let mut model = None;
                if s.decoder_model && r.flag()? {
                    model = Some(idc);
                    r.f(delay_bits)?;
                    r.f(delay_bits)?;
                    r.bit()?;
                }
                s.op_model.push(model);
                if display_delay && r.flag()? {
                    r.f(4)?;
                }
            }
        }
        s.width_bits = r.f(4)? + 1;
        s.height_bits = r.f(4)? + 1;
        s.max_width = r.f(s.width_bits)? + 1;
        s.max_height = r.f(s.height_bits)? + 1;
        if !s.reduced && r.flag()? {
            let delta = r.f(4)? + 2;
            s.frame_ids = Some((delta, delta + r.f(3)? + 1));
        }
        s.sb128 = r.flag()?;
        s.filter_intra = r.flag()?;
        s.intra_edge_filter = r.flag()?;
        s.screen_content = SELECT;
        s.integer_mv = SELECT;
        if !s.reduced {
            s.interintra_compound = r.flag()?;
            s.masked_compound = r.flag()?;
            s.warped_motion = r.flag()?;
            s.dual_filter = r.flag()?;
            s.order_hint = r.flag()?;
            if s.order_hint {
                s.jnt_comp = r.flag()?;
                s.ref_frame_mvs = r.flag()?;
            }
            if !r.flag()? {
                s.screen_content = r.u8(1)?;
            }
            if s.screen_content > 0 && !r.flag()? {
                s.integer_mv = r.u8(1)?;
            }
            if s.order_hint {
                s.order_hint_bits = r.f(3)? + 1;
            }
        }
        s.superres = r.flag()?;
        s.cdef = r.flag()?;
        s.restoration = r.flag()?;
        s.color(&mut r)?;
        s.film_grain = r.flag()?;
        Ok(s)
    }

    fn color(&mut self, r: &mut Bits) -> R<()> {
        let high = r.flag()?;
        self.bit_depth = if self.profile == 2 && high {
            if r.flag()? { 12 } else { 10 }
        } else if high {
            10
        } else {
            8
        };
        self.mono = self.profile != 1 && r.flag()?;
        (self.primaries, self.transfer, self.matrix) = if r.flag()? {
            (r.u8(8)?, r.u8(8)?, r.u8(8)?)
        } else {
            (2, 2, 2)
        };
        if self.mono {
            self.full_range = r.flag()?;
            (self.ss_x, self.ss_y) = (true, true);
            return Ok(());
        }
        if (self.primaries, self.transfer, self.matrix) == (1, 13, 0) {
            self.full_range = true;
        } else {
            self.full_range = r.flag()?;
            (self.ss_x, self.ss_y) = match self.profile {
                0 => (true, true),
                1 => (false, false),
                _ if self.bit_depth == 12 => {
                    let x = r.flag()?;
                    (x, x && r.flag()?)
                }
                _ => (true, false),
            };
            if self.ss_x && self.ss_y {
                self.chroma_position = r.u8(2)?;
            }
        }
        self.separate_uv_delta_q = r.flag()?;
        Ok(())
    }

    /// More than one spatial layer: which picture to show depends on the layers.
    pub fn layered(&self) -> bool {
        (self.idc >> 8).count_ones() > 1
    }

    /// The distance of two order hints (`get_relative_dist`).
    fn distance(&self, a: u32, b: u32) -> i32 {
        if !self.order_hint {
            return 0;
        }
        let m = 1i32 << (self.order_hint_bits - 1);
        let d = a as i32 - b as i32;
        (d & (m - 1)) - (d & m)
    }
}

// ------------------------------------------------------------------------------------ frame

/// `film_grain_params`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grain {
    pub apply: bool,
    pub seed: u16,
    pub y: Vec<[u8; 2]>,
    pub cb: Vec<[u8; 2]>,
    pub cr: Vec<[u8; 2]>,
    pub chroma_from_luma: bool,
    pub scaling_minus_8: u8,
    pub ar_lag: u8,
    pub ar_y: [u8; 24],
    pub ar_cb: [u8; 25],
    pub ar_cr: [u8; 25],
    pub ar_shift_minus_6: u8,
    pub scale_shift: u8,
    /// Multiplier, luma multiplier, offset.
    pub cb_mult: (u8, u8, u16),
    pub cr_mult: (u8, u8, u16),
    pub overlap: bool,
    pub clip: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Segments {
    pub enabled: bool,
    pub update_map: bool,
    pub temporal_update: bool,
    pub update_data: bool,
    /// Bit `j` of entry `i`: feature `j` of segment `i` is on.
    pub mask: [u8; 8],
    pub data: [[i16; 8]; 8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deltas {
    pub refs: [i8; 8],
    pub modes: [i8; 2],
}

impl Default for Deltas {
    fn default() -> Self {
        Deltas {
            refs: [1, 0, 0, 0, -1, 0, -1, -1],
            modes: [0, 0],
        }
    }
}

/// The global motion of one reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    /// Identity, translation, rotation and zoom, affine.
    pub kind: u8,
    pub params: [i32; 6],
    /// The parameters can't drive a warp (`warpValid` 0).
    pub invalid: bool,
}

const WARP_BITS: u32 = 16;

impl Default for Motion {
    fn default() -> Self {
        Motion {
            kind: 0,
            params: [0, 0, 1 << WARP_BITS, 0, 0, 1 << WARP_BITS],
            invalid: false,
        }
    }
}

/// The frame header.
#[derive(Clone, Debug, Default)]
pub struct Header {
    pub frame_type: u8,
    pub show_frame: bool,
    pub showable: bool,
    pub error_res: bool,
    pub disable_cdf_update: bool,
    pub screen_content: bool,
    pub integer_mv: bool,
    pub order_hint: u32,
    pub primary_ref: u8,
    pub refresh: u8,
    pub ref_idx: [u8; REFS],
    /// The size after super-resolution.
    pub width: u32,
    pub height: u32,
    /// The coded width.
    pub coded_width: u32,
    pub superres_denom: u8,
    pub intrabc: bool,
    pub high_precision_mv: bool,
    pub interp_filter: u8,
    pub switchable_motion: bool,
    pub use_ref_mvs: bool,
    pub disable_frame_end_update: bool,
    /// Tile column widths and row heights in superblocks.
    pub tile_cols: Vec<u16>,
    pub tile_rows: Vec<u16>,
    tile_cols_log2: u32,
    tile_rows_log2: u32,
    pub context_tile: u16,
    tile_size_bytes: u32,
    pub base_q: u8,
    pub dq_y_dc: i8,
    /// U DC, U AC, V DC, V AC.
    pub dq_uv: [i8; 4],
    /// Quantiser matrix levels, when used.
    pub qm: Option<[u8; 3]>,
    pub seg: Segments,
    pub delta_q: Option<u8>,
    pub delta_lf: Option<u8>,
    pub delta_lf_multi: bool,
    pub lf_level: [u8; 4],
    pub lf_sharpness: u8,
    pub lf_delta_enabled: bool,
    pub lf_delta_update: bool,
    pub lf_deltas: Deltas,
    pub cdef_damping_minus_3: u8,
    pub cdef_bits: u8,
    /// Primary, secondary strengths.
    pub cdef_y: [(u8, u8); 8],
    pub cdef_uv: [(u8, u8); 8],
    /// None, Wiener, self-guided, switchable.
    pub lr_type: [u8; 3],
    /// Log2 of the restoration unit sizes.
    pub lr_size: [u8; 3],
    pub tx_mode: u8,
    pub reference_select: bool,
    pub skip_mode: bool,
    pub warped_motion: bool,
    pub reduced_tx_set: bool,
    pub motion: [Motion; REFS],
    pub grain: Grain,
}

impl Header {
    pub fn intra(&self) -> bool {
        matches!(self.frame_type, KEY | INTRA_ONLY)
    }
}

/// What a reference slot keeps of its frame.
#[derive(Clone, Debug, Default)]
pub struct Slot {
    pub frame_type: u8,
    showable: bool,
    pub width: u32,
    pub height: u32,
    order_hint: u32,
    pub bit_depth: u8,
    seg_mask: [u8; 8],
    seg_data: [[i16; 8]; 8],
    lf_deltas: Deltas,
    motion: [Motion; REFS],
    grain: Grain,
}

/// One tile's bytes in the temporal unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub row: u16,
    pub col: u16,
    pub offset: usize,
    pub size: usize,
}

/// A frame to decode, and what becomes of it.
#[derive(Clone, Debug)]
pub struct Frame {
    pub header: Header,
    pub tiles: Vec<Tile>,
    /// The reference slots before this frame refreshes any.
    pub refs: [Option<Slot>; SLOTS],
}

/// What a temporal unit asks of the device, in order.
#[derive(Clone, Debug)]
pub enum Step {
    /// A new sequence header: another size or format may follow.
    Sequence(Box<Sequence>),
    Frame(Box<Frame>),
    /// The picture of a slot is shown; a keyframe's then fills every slot.
    Show {
        slot: usize,
        refresh: bool,
    },
}

/// The header state of a stream.
#[derive(Default)]
pub struct Stream {
    seq: Option<Sequence>,
    refs: [Option<Slot>; SLOTS],
}

/// A frame header whose tiles have not all come yet.
struct Open {
    header: Header,
    tiles: Vec<Tile>,
}

const OBU_SEQUENCE: u8 = 1;
const OBU_FRAME_HEADER: u8 = 3;
const OBU_TILE_GROUP: u8 = 4;
const OBU_FRAME: u8 = 6;
const OBU_REDUNDANT_HEADER: u8 = 7;

/// The sequence header in `obus` (a temporal unit, or the OBUs of an `av1C` record).
pub fn sequence(obus: &[u8]) -> Option<Sequence> {
    let mut at = 0;
    while at < obus.len() {
        let (kind, _, body, next) = obu(obus, at).ok()?;
        if kind == OBU_SEQUENCE {
            return Sequence::read(&obus[body.0..body.1]).ok();
        }
        at = next;
    }
    None
}

/// One OBU at `at`: its type, its temporal and spatial layer when it has them, where its
/// payload is, and where the next OBU starts.
#[allow(clippy::type_complexity)]
fn obu(data: &[u8], at: usize) -> R<(u8, Option<(u32, u32)>, (usize, usize), usize)> {
    let cut = || bad("OBU cut short");
    let h = *data.get(at).ok_or_else(cut)?;
    if h & 0x80 != 0 {
        return Err(bad("forbidden bit set in an OBU header"));
    }
    let mut p = at + 1;
    let layer = if h & 4 != 0 {
        let e = u32::from(*data.get(p).ok_or_else(cut)?);
        p += 1;
        Some((e >> 5, (e >> 3) & 3))
    } else {
        None
    };
    let end = if h & 2 != 0 {
        let (n, used) = leb128(&data[p..]).ok_or_else(cut)?;
        p += used;
        usize::try_from(n)
            .ok()
            .and_then(|n| p.checked_add(n))
            .filter(|&e| e <= data.len())
            .ok_or_else(cut)?
    } else {
        data.len()
    };
    Ok(((h >> 3) & 15, layer, (p, end), end))
}

impl Stream {
    /// Forgets the references: the next frame must be a keyframe. The sequence header stays.
    pub fn reset(&mut self) {
        self.refs = Default::default();
    }

    /// Reads a temporal unit. The state has moved on past it when this returns, whatever
    /// becomes of the pictures.
    pub fn read(&mut self, data: &[u8]) -> R<Vec<Step>> {
        let mut steps = Vec::new();
        let mut open: Option<Open> = None;
        let mut at = 0;
        while at < data.len() {
            let (kind, layer, (start, end), next) = obu(data, at)?;
            at = next;
            if kind == OBU_SEQUENCE {
                let s = Sequence::read(&data[start..end])?;
                if self.seq.as_ref() != Some(&s) {
                    // A changed sequence starts anew.
                    self.refs = Default::default();
                    self.seq = Some(s.clone());
                    steps.push(Step::Sequence(Box::new(s)));
                }
                continue;
            }
            let Some(seq) = self.seq.clone() else {
                continue;
            };
            if let Some((t, s)) = layer
                && seq.idc != 0
                && ((seq.idc >> t) & 1 == 0 || (seq.idc >> (s + 8)) & 1 == 0)
            {
                continue;
            }
            match kind {
                OBU_FRAME | OBU_FRAME_HEADER | OBU_REDUNDANT_HEADER => {
                    if open.is_some() {
                        // The header again, before the rest of its tiles.
                        if kind == OBU_FRAME {
                            return Err(bad("a frame starts within another"));
                        }
                        continue;
                    }
                    let mut r = Bits::new(&data[start..end]);
                    let Some(header) =
                        self.header(&seq, &mut r, layer.unwrap_or_default(), &mut steps)?
                    else {
                        continue;
                    };
                    let mut o = Open {
                        header,
                        tiles: Vec::new(),
                    };
                    if kind == OBU_FRAME {
                        r.align();
                        tile_group(data, start + r.pos / 8, end, &mut o)?;
                    }
                    open = Some(o);
                }
                OBU_TILE_GROUP => {
                    let o = open
                        .as_mut()
                        .ok_or_else(|| bad("tiles without a frame header"))?;
                    tile_group(data, start, end, o)?;
                }
                _ => {}
            }
            if let Some(o) = open
                .take_if(|o| o.tiles.len() == o.header.tile_cols.len() * o.header.tile_rows.len())
            {
                let refs = self.refs.clone();
                self.refresh(&seq, &o.header);
                steps.push(Step::Frame(Box::new(Frame {
                    header: o.header,
                    tiles: o.tiles,
                    refs,
                })));
            }
        }
        if open.is_some() {
            return Err(bad("tiles missing"));
        }
        Ok(steps)
    }

    /// The reference frame update process (7.20).
    fn refresh(&mut self, seq: &Sequence, h: &Header) {
        let slot = Slot {
            frame_type: h.frame_type,
            showable: h.showable,
            width: h.width,
            height: h.height,
            order_hint: h.order_hint,
            bit_depth: seq.bit_depth,
            seg_mask: h.seg.mask,
            seg_data: h.seg.data,
            lf_deltas: h.lf_deltas,
            motion: h.motion,
            grain: h.grain.clone(),
        };
        for (i, r) in self.refs.iter_mut().enumerate() {
            if (h.refresh >> i) & 1 == 1 {
                *r = Some(slot.clone());
            }
        }
    }

    fn slot(&self, i: u8) -> R<&Slot> {
        self.refs[usize::from(i & 7)]
            .as_ref()
            .ok_or_else(|| bad("a frame refers to an empty slot"))
    }

    /// `uncompressed_header`; `None` when it only shows a slot.
    fn header(
        &mut self,
        seq: &Sequence,
        r: &mut Bits,
        (temporal, spatial): (u32, u32),
        steps: &mut Vec<Step>,
    ) -> R<Option<Header>> {
        let mut h = Header::default();
        if seq.reduced {
            h.frame_type = KEY;
            h.show_frame = true;
            h.error_res = true;
        } else {
            let timed = seq.decoder_model && !seq.equal_interval;
            if r.flag()? {
                let i = r.u8(3)?;
                if timed {
                    r.f(seq.presentation_time_bits)?;
                }
                if let Some((_, bits)) = seq.frame_ids {
                    r.f(bits)?;
                }
                let s = self.slot(i)?.clone();
                if !s.showable {
                    return Err(bad("a frame not to be shown again is shown"));
                }
                let refresh = s.frame_type == KEY;
                if refresh {
                    self.refs = std::array::from_fn(|_| Some(s.clone()));
                }
                steps.push(Step::Show {
                    slot: usize::from(i),
                    refresh,
                });
                return Ok(None);
            }
            h.frame_type = r.u8(2)?;
            h.show_frame = r.flag()?;
            if h.show_frame && timed {
                r.f(seq.presentation_time_bits)?;
            }
            h.showable = if h.show_frame {
                h.frame_type != KEY
            } else {
                r.flag()?
            };
            h.error_res =
                h.frame_type == SWITCH || h.frame_type == KEY && h.show_frame || r.flag()?;
        }
        if h.frame_type == KEY && h.show_frame {
            self.refs = Default::default();
        }
        let intra = h.intra();
        h.disable_cdf_update = r.flag()?;
        h.screen_content = if seq.screen_content == SELECT {
            r.flag()?
        } else {
            seq.screen_content == 1
        };
        if h.screen_content {
            h.integer_mv = if seq.integer_mv == SELECT {
                r.flag()?
            } else {
                seq.integer_mv == 1
            };
        }
        h.integer_mv |= intra;
        if let Some((_, bits)) = seq.frame_ids {
            r.f(bits)?;
        }
        let size_override = h.frame_type == SWITCH || !seq.reduced && r.flag()?;
        h.order_hint = r.f(seq.order_hint_bits)?;
        h.primary_ref = if intra || h.error_res {
            NO_PRIMARY
        } else {
            r.u8(3)?
        };
        if seq.decoder_model && r.flag()? {
            for idc in seq.op_model.iter().flatten() {
                if *idc == 0 || (idc >> temporal) & 1 == 1 && (idc >> (spatial + 8)) & 1 == 1 {
                    r.f(seq.removal_time_bits)?;
                }
            }
        }
        h.refresh = if h.frame_type == SWITCH || h.frame_type == KEY && h.show_frame {
            0xFF
        } else {
            r.u8(8)?
        };
        if h.frame_type == INTRA_ONLY && h.refresh == 0xFF {
            return Err(bad("an intra-only frame refreshes every slot"));
        }
        if (!intra || h.refresh != 0xFF) && h.error_res && seq.order_hint {
            for i in 0..SLOTS {
                let hint = r.f(seq.order_hint_bits)?;
                if self.refs[i].as_ref().is_some_and(|s| s.order_hint != hint) {
                    // The slot's frame was lost.
                    self.refs[i] = None;
                }
            }
        }
        if intra {
            self.frame_size(seq, r, size_override, &mut h)?;
            render_size(r)?;
            h.intrabc = h.screen_content && h.width == h.coded_width && r.flag()?;
        } else {
            let short = seq.order_hint && r.flag()?;
            if short {
                let (last, gold) = (r.u8(3)?, r.u8(3)?);
                h.ref_idx = self.short_refs(seq, h.order_hint, last, gold)?;
            }
            for i in 0..REFS {
                if !short {
                    h.ref_idx[i] = r.u8(3)?;
                }
                if let Some((bits, _)) = seq.frame_ids {
                    r.f(bits)?;
                }
            }
            for i in h.ref_idx {
                let s = self.slot(i)?;
                if s.bit_depth != seq.bit_depth {
                    return Err(bad("a reference of another bit depth"));
                }
            }
            let mut found = false;
            if size_override && !h.error_res {
                for i in 0..REFS {
                    if r.flag()? {
                        let s = self.slot(h.ref_idx[i])?;
                        (h.width, h.height) = (s.width, s.height);
                        found = true;
                        break;
                    }
                }
            }
            if found {
                superres(seq, r, &mut h)?;
            } else {
                self.frame_size(seq, r, size_override, &mut h)?;
                render_size(r)?;
            }
            for i in h.ref_idx {
                // The scaling limits of 7.9.2.
                let s = self.slot(i)?;
                if 2 * h.coded_width < s.width
                    || 2 * h.height < s.height
                    || h.coded_width > 16 * s.width
                    || h.height > 16 * s.height
                {
                    return Err(bad("a reference of an unusable size"));
                }
            }
            h.high_precision_mv = !h.integer_mv && r.flag()?;
            h.interp_filter = if r.flag()? { 4 } else { r.u8(2)? };
            h.switchable_motion = r.flag()?;
            h.use_ref_mvs = !h.error_res && seq.ref_frame_mvs && r.flag()?;
        }
        h.disable_frame_end_update = seq.reduced || h.disable_cdf_update || r.flag()?;
        // setup_past_independence, or what the primary reference left.
        let mut before = [Motion::default(); REFS];
        if h.primary_ref != NO_PRIMARY {
            let s = self.slot(h.ref_idx[usize::from(h.primary_ref)])?;
            h.lf_deltas = s.lf_deltas;
            h.seg.mask = s.seg_mask;
            h.seg.data = s.seg_data;
            before = s.motion;
        }
        tile_info(seq, r, &mut h)?;
        quantization(seq, r, &mut h)?;
        segmentation(r, &mut h)?;
        if h.base_q > 0 && r.flag()? {
            h.delta_q = Some(r.u8(2)?);
            if !h.intrabc && r.flag()? {
                h.delta_lf = Some(r.u8(2)?);
                h.delta_lf_multi = r.flag()?;
            }
        }
        let lossless = h.dq_y_dc == 0
            && h.dq_uv == [0; 4]
            && (0..8).all(|i| {
                let q = i32::from(h.base_q);
                if h.seg.enabled && h.seg.mask[i] & 1 != 0 {
                    (q + i32::from(h.seg.data[i][0])).clamp(0, 255) == 0
                } else {
                    q == 0
                }
            });
        loop_filter(seq, r, &mut h, lossless)?;
        cdef(seq, r, &mut h, lossless)?;
        restoration(seq, r, &mut h, lossless)?;
        h.tx_mode = if lossless { 0 } else { 1 + r.u8(1)? };
        h.reference_select = !intra && r.flag()?;
        h.skip_mode = self.skip_mode_allowed(seq, &h)? && r.flag()?;
        h.warped_motion = !intra && !h.error_res && seq.warped_motion && r.flag()?;
        h.reduced_tx_set = r.flag()?;
        h.motion = [Motion::default(); REFS];
        if !intra {
            for (m, b) in h.motion.iter_mut().zip(&before) {
                *m = motion(r, h.high_precision_mv, b)?;
            }
        }
        if seq.film_grain && (h.show_frame || h.showable) {
            h.grain = self.grain(seq, r, &h)?;
        }
        Ok(Some(h))
    }

    fn frame_size(&self, seq: &Sequence, r: &mut Bits, over: bool, h: &mut Header) -> R<()> {
        (h.width, h.height) = if over {
            (r.f(seq.width_bits)? + 1, r.f(seq.height_bits)? + 1)
        } else {
            (seq.max_width, seq.max_height)
        };
        if h.width > seq.max_width || h.height > seq.max_height {
            return Err(bad("a frame larger than its sequence"));
        }
        superres(seq, r, h)
    }

    /// `set_frame_refs` (7.8): the references from the last and golden frames' slots and the
    /// order hints.
    fn short_refs(&self, seq: &Sequence, hint: u32, last: u8, gold: u8) -> R<[u8; REFS]> {
        let mut idx: [Option<u8>; REFS] = [None; REFS];
        idx[0] = Some(last);
        idx[3] = Some(gold);
        let mut used = [false; SLOTS];
        used[usize::from(last)] = true;
        used[usize::from(gold)] = true;
        let now = 1i32 << (seq.order_hint_bits - 1);
        let mut shifted = [0i32; SLOTS];
        for (i, s) in shifted.iter_mut().enumerate() {
            *s = now + seq.distance(self.slot(i as u8)?.order_hint, hint);
        }
        if shifted[usize::from(last)] >= now || shifted[usize::from(gold)] >= now {
            return Err(bad("a last or golden frame from the future"));
        }
        // The latest of the later frames is ALTREF, the two earliest BWDREF and ALTREF2.
        let pick = |used: &[bool; SLOTS], later: bool, latest: bool| -> Option<u8> {
            let mut best: Option<usize> = None;
            for i in 0..SLOTS {
                if used[i] || (shifted[i] >= now) != later {
                    continue;
                }
                let better = best.is_none_or(|b| {
                    if latest {
                        shifted[i] >= shifted[b]
                    } else {
                        shifted[i] < shifted[b]
                    }
                });
                if better {
                    best = Some(i);
                }
            }
            best.map(|b| b as u8)
        };
        for (to, latest) in [(6, true), (4, false), (5, false)] {
            if let Some(i) = pick(&used, true, latest) {
                idx[to] = Some(i);
                used[usize::from(i)] = true;
            }
        }
        // The rest, latest first: LAST2, LAST3, BWDREF, ALTREF2, ALTREF.
        for to in [1, 2, 4, 5, 6] {
            if idx[to].is_none()
                && let Some(i) = pick(&used, false, true)
            {
                idx[to] = Some(i);
                used[usize::from(i)] = true;
            }
        }
        // Whatever is left takes the earliest frame of all.
        let mut first = 0;
        for i in 1..SLOTS {
            if shifted[i] < shifted[first] {
                first = i;
            }
        }
        Ok(idx.map(|i| i.unwrap_or(first as u8)))
    }

    /// Whether `skip_mode_present` is coded (5.9.22).
    fn skip_mode_allowed(&self, seq: &Sequence, h: &Header) -> R<bool> {
        if h.intra() || !h.reference_select || !seq.order_hint {
            return Ok(false);
        }
        let mut hints = [0u32; REFS];
        for (o, &i) in hints.iter_mut().zip(&h.ref_idx) {
            *o = self.slot(i)?.order_hint;
        }
        let (mut forward, mut backward): (Option<u32>, bool) = (None, false);
        for &o in &hints {
            let d = seq.distance(o, h.order_hint);
            if d < 0 {
                if forward.is_none_or(|f| seq.distance(o, f) > 0) {
                    forward = Some(o);
                }
            } else if d > 0 {
                backward = true;
            }
        }
        let Some(f) = forward else {
            return Ok(false);
        };
        Ok(backward || hints.iter().any(|&o| seq.distance(o, f) < 0))
    }

    fn grain(&self, seq: &Sequence, r: &mut Bits, h: &Header) -> R<Grain> {
        if !r.flag()? {
            return Ok(Grain::default());
        }
        let seed = r.f(16)? as u16;
        if h.frame_type == INTER && !r.flag()? {
            let i = r.u8(3)?;
            if !h.ref_idx.contains(&i) {
                return Err(bad("film grain of a frame not referred to"));
            }
            let mut g = self.slot(i)?.grain.clone();
            g.seed = seed;
            return Ok(g);
        }
        let mut g = Grain {
            apply: true,
            seed,
            ..Default::default()
        };
        let points = |r: &mut Bits, max: usize| -> R<Vec<[u8; 2]>> {
            let n = r.f(4)? as usize;
            if n > max {
                return Err(bad("too many film grain points"));
            }
            (0..n).map(|_| Ok([r.u8(8)?, r.u8(8)?])).collect()
        };
        g.y = points(r, 14)?;
        g.chroma_from_luma = !seq.mono && r.flag()?;
        if !(seq.mono || g.chroma_from_luma || seq.ss_x && seq.ss_y && g.y.is_empty()) {
            g.cb = points(r, 10)?;
            g.cr = points(r, 10)?;
        }
        g.scaling_minus_8 = r.u8(2)?;
        g.ar_lag = r.u8(2)?;
        let lag = usize::from(g.ar_lag);
        let luma = 2 * lag * (lag + 1);
        let mut chroma = luma;
        if !g.y.is_empty() {
            chroma += 1;
            for c in &mut g.ar_y[..luma] {
                *c = r.u8(8)?;
            }
        }
        if g.chroma_from_luma || !g.cb.is_empty() {
            for c in &mut g.ar_cb[..chroma] {
                *c = r.u8(8)?;
            }
        }
        if g.chroma_from_luma || !g.cr.is_empty() {
            for c in &mut g.ar_cr[..chroma] {
                *c = r.u8(8)?;
            }
        }
        g.ar_shift_minus_6 = r.u8(2)?;
        g.scale_shift = r.u8(2)?;
        if !g.cb.is_empty() {
            g.cb_mult = (r.u8(8)?, r.u8(8)?, r.f(9)? as u16);
        }
        if !g.cr.is_empty() {
            g.cr_mult = (r.u8(8)?, r.u8(8)?, r.f(9)? as u16);
        }
        g.overlap = r.flag()?;
        g.clip = r.flag()?;
        Ok(g)
    }
}

fn render_size(r: &mut Bits) -> R<()> {
    if r.flag()? {
        r.f(32)?;
    }
    Ok(())
}

fn superres(seq: &Sequence, r: &mut Bits, h: &mut Header) -> R<()> {
    h.superres_denom = if seq.superres && r.flag()? {
        r.u8(3)? + 9
    } else {
        8
    };
    let d = u32::from(h.superres_denom);
    h.coded_width = (h.width * 8 + d / 2) / d;
    Ok(())
}

/// The smallest `k` with `size << k` at least `target`.
fn tile_log2(size: u32, target: u32) -> u32 {
    let mut k = 0;
    while (size << k) < target {
        k += 1;
    }
    k
}

fn tile_info(seq: &Sequence, r: &mut Bits, h: &mut Header) -> R<()> {
    let sb_log2 = if seq.sb128 { 7 } else { 6 };
    let sbs = |px: u32| px.next_multiple_of(8).div_ceil(1 << sb_log2);
    let (cols, rows) = (sbs(h.coded_width), sbs(h.height));
    let max_width = 4096u32 >> sb_log2;
    let mut max_area = (4096u32 * 2304) >> (2 * sb_log2);
    let min_cols = tile_log2(max_width, cols);
    let max_cols = tile_log2(1, cols.min(64));
    let max_rows = tile_log2(1, rows.min(64));
    let min_tiles = min_cols.max(tile_log2(max_area, rows * cols));
    let even = |total: u32, log2: u32| -> Vec<u16> {
        let each = (total + (1 << log2) - 1) >> log2;
        (0..total.div_ceil(each))
            .map(|i| each.min(total - i * each) as u16)
            .collect()
    };
    if r.flag()? {
        h.tile_cols_log2 = min_cols;
        while h.tile_cols_log2 < max_cols && r.flag()? {
            h.tile_cols_log2 += 1;
        }
        h.tile_cols = even(cols, h.tile_cols_log2);
        h.tile_rows_log2 = min_tiles.saturating_sub(h.tile_cols_log2);
        while h.tile_rows_log2 < max_rows && r.flag()? {
            h.tile_rows_log2 += 1;
        }
        h.tile_rows = even(rows, h.tile_rows_log2);
    } else {
        let mut split = |total: u32, most: u32| -> R<Vec<u16>> {
            let (mut v, mut at) = (Vec::new(), 0);
            while at < total {
                let n = r.ns((total - at).min(most))? + 1;
                v.push(n as u16);
                at += n;
            }
            Ok(v)
        };
        h.tile_cols = split(cols, max_width)?;
        h.tile_cols_log2 = tile_log2(1, h.tile_cols.len() as u32);
        max_area = if min_tiles > 0 {
            (rows * cols) >> (min_tiles + 1)
        } else {
            rows * cols
        };
        let widest = u32::from(h.tile_cols.iter().copied().max().unwrap_or(1));
        h.tile_rows = split(rows, (max_area / widest).max(1))?;
        h.tile_rows_log2 = tile_log2(1, h.tile_rows.len() as u32);
    }
    if h.tile_cols.len() > MAX_TILES || h.tile_rows.len() > MAX_TILES {
        return Err(bad("too many tiles"));
    }
    if h.tile_cols_log2 > 0 || h.tile_rows_log2 > 0 {
        h.context_tile = r.f(h.tile_cols_log2 + h.tile_rows_log2)? as u16;
        if usize::from(h.context_tile) >= h.tile_cols.len() * h.tile_rows.len() {
            return Err(bad("the contexts come from a tile that is not there"));
        }
        h.tile_size_bytes = r.f(2)? + 1;
    }
    Ok(())
}

fn quantization(seq: &Sequence, r: &mut Bits, h: &mut Header) -> R<()> {
    fn delta(r: &mut Bits) -> R<i8> {
        Ok(if r.flag()? { r.su(7)? as i8 } else { 0 })
    }
    h.base_q = r.u8(8)?;
    h.dq_y_dc = delta(r)?;
    if !seq.mono {
        let differ = seq.separate_uv_delta_q && r.flag()?;
        let (dc, ac) = (delta(r)?, delta(r)?);
        h.dq_uv = if differ {
            [dc, ac, delta(r)?, delta(r)?]
        } else {
            [dc, ac, dc, ac]
        };
    }
    if r.flag()? {
        let (y, u) = (r.u8(4)?, r.u8(4)?);
        let v = if seq.separate_uv_delta_q { r.u8(4)? } else { u };
        h.qm = Some([y, u, v]);
    }
    Ok(())
}

fn segmentation(r: &mut Bits, h: &mut Header) -> R<()> {
    const BITS: [u32; 8] = [8, 6, 6, 6, 6, 3, 0, 0];
    const MAX: [i32; 8] = [255, 63, 63, 63, 63, 7, 0, 0];
    let s = &mut h.seg;
    s.enabled = r.flag()?;
    if !s.enabled {
        *s = Segments::default();
        return Ok(());
    }
    if h.primary_ref == NO_PRIMARY {
        (s.update_map, s.update_data) = (true, true);
    } else {
        s.update_map = r.flag()?;
        s.temporal_update = s.update_map && r.flag()?;
        s.update_data = r.flag()?;
    }
    if s.update_data {
        for i in 0..8 {
            s.mask[i] = 0;
            for j in 0..8 {
                let mut v = 0;
                if r.flag()? {
                    s.mask[i] |= 1 << j;
                    v = if j < 5 {
                        r.su(1 + BITS[j])?.clamp(-MAX[j], MAX[j])
                    } else {
                        (r.f(BITS[j])? as i32).min(MAX[j])
                    };
                }
                s.data[i][j] = v as i16;
            }
        }
    }
    Ok(())
}

fn loop_filter(seq: &Sequence, r: &mut Bits, h: &mut Header, lossless: bool) -> R<()> {
    if lossless || h.intrabc {
        h.lf_deltas = Deltas::default();
        h.lf_delta_enabled = true;
        return Ok(());
    }
    h.lf_level[0] = r.u8(6)?;
    h.lf_level[1] = r.u8(6)?;
    if !seq.mono && (h.lf_level[0] > 0 || h.lf_level[1] > 0) {
        h.lf_level[2] = r.u8(6)?;
        h.lf_level[3] = r.u8(6)?;
    }
    h.lf_sharpness = r.u8(3)?;
    h.lf_delta_enabled = r.flag()?;
    h.lf_delta_update = h.lf_delta_enabled && r.flag()?;
    if h.lf_delta_update {
        let Deltas { refs, modes } = &mut h.lf_deltas;
        for d in refs.iter_mut().chain(modes) {
            if r.flag()? {
                *d = r.su(7)? as i8;
            }
        }
    }
    Ok(())
}

fn cdef(seq: &Sequence, r: &mut Bits, h: &mut Header, lossless: bool) -> R<()> {
    if lossless || h.intrabc || !seq.cdef {
        return Ok(());
    }
    h.cdef_damping_minus_3 = r.u8(2)?;
    h.cdef_bits = r.u8(2)?;
    for i in 0..1 << h.cdef_bits {
        h.cdef_y[i] = (r.u8(4)?, r.u8(2)?);
        if !seq.mono {
            h.cdef_uv[i] = (r.u8(4)?, r.u8(2)?);
        }
    }
    Ok(())
}

fn restoration(seq: &Sequence, r: &mut Bits, h: &mut Header, lossless: bool) -> R<()> {
    h.lr_size = [8; 3];
    if lossless && h.width == h.coded_width || h.intrabc || !seq.restoration {
        return Ok(());
    }
    for i in 0..if seq.mono { 1 } else { 3 } {
        // None, switchable, Wiener, self-guided, as coded.
        h.lr_type[i] = [0, 3, 1, 2][r.f(2)? as usize];
    }
    if h.lr_type == [0; 3] {
        return Ok(());
    }
    let mut shift = r.u8(1)?;
    if seq.sb128 {
        shift += 1;
    } else if shift == 1 {
        shift += r.u8(1)?;
    }
    let chroma = h.lr_type[1] != 0 || h.lr_type[2] != 0;
    let uv = if seq.ss_x && seq.ss_y && chroma {
        r.u8(1)?
    } else {
        0
    };
    h.lr_size = [6 + shift, 6 + shift - uv, 6 + shift - uv];
    Ok(())
}

/// `global_motion_params` for one reference (5.9.24), `before` being the previous values.
fn motion(r: &mut Bits, high_precision: bool, before: &Motion) -> R<Motion> {
    let mut m = Motion::default();
    if !r.flag()? {
        return Ok(m);
    }
    m.kind = if r.flag()? {
        2
    } else if r.flag()? {
        1
    } else {
        3
    };
    let mut read = |i: usize, kind: u8| -> R<i32> {
        let (abs_bits, prec) = match (i < 2, kind) {
            (true, 1) => {
                let less = u32::from(!high_precision);
                (9 - less, 3 - less)
            }
            (true, _) => (12, 6),
            _ => (12, 15),
        };
        let diff = WARP_BITS - prec;
        let one = i % 3 == 2;
        let (round, sub) = if one {
            (1 << WARP_BITS, 1 << prec)
        } else {
            (0, 0)
        };
        let mx = 1i32 << abs_bits;
        let near = (before.params[i] >> diff) - sub;
        let v = signed_near(r, -mx, mx + 1, near)?;
        Ok((v << diff) + round)
    };
    if m.kind >= 2 {
        m.params[2] = read(2, m.kind)?;
        m.params[3] = read(3, m.kind)?;
        if m.kind == 3 {
            m.params[4] = read(4, m.kind)?;
            m.params[5] = read(5, m.kind)?;
        } else {
            m.params[4] = -m.params[3];
            m.params[5] = m.params[2];
        }
    }
    m.params[0] = read(0, m.kind)?;
    m.params[1] = read(1, m.kind)?;
    m.invalid = !shear_valid(&m.params);
    Ok(m)
}

/// `decode_signed_subexp_with_ref`.
fn signed_near(r: &mut Bits, low: i32, high: i32, near: i32) -> R<i32> {
    let (mx, near) = (high - low, near - low);
    let v = subexp(r, mx)?;
    let recentre = |c: i32, v: i32| {
        if v > 2 * c {
            v
        } else if v & 1 == 1 {
            c - ((v + 1) >> 1)
        } else {
            c + (v >> 1)
        }
    };
    let x = if near * 2 <= mx {
        recentre(near, v)
    } else {
        mx - 1 - recentre(mx - 1 - near, v)
    };
    Ok(x + low)
}

fn subexp(r: &mut Bits, n: i32) -> R<i32> {
    let (mut i, mut mk) = (0, 0);
    loop {
        let b = if i > 0 { 2 + i } else { 3 };
        let a = 1i32 << b;
        if n <= mk + 3 * a {
            return Ok(r.ns((n - mk) as u32)? as i32 + mk);
        }
        if !r.flag()? {
            return Ok(r.f(b)? as i32 + mk);
        }
        i += 1;
        mk += a;
    }
}

/// `setupShear` (7.11.3.6): whether the warp's shears are in range.
fn shear_valid(p: &[i32; 6]) -> bool {
    if p[2] <= 0 {
        return false;
    }
    let one = 1i64 << WARP_BITS;
    let round = |v: i64, n: u32| if n == 0 { v } else { (v + (1 << (n - 1))) >> n };
    let round_signed = |v: i64, n: u32| if v < 0 { -round(-v, n) } else { round(v, n) };
    let clip = |v: i64| v.clamp(-32768, 32767);
    // resolveDivisor.
    let d = i64::from(p[2]);
    let n = d.ilog2();
    let e = d - (1 << n);
    let f = if n > 8 { round(e, n - 8) } else { e << (8 - n) };
    let shift = n + 14;
    let div = ((1i64 << 22) + (256 + f) / 2) / (256 + f);
    let reduce = |v: i64| round_signed(v, 6) << 6;
    let alpha = reduce(clip(d - one));
    let beta = reduce(clip(i64::from(p[3])));
    let v = i64::from(p[4]) << WARP_BITS;
    let gamma = reduce(clip(round_signed(v * div, shift)));
    let w = i64::from(p[3]) * i64::from(p[4]);
    let delta = reduce(clip(i64::from(p[5]) - round_signed(w * div, shift) - one));
    4 * alpha.abs() + 7 * beta.abs() < one && 4 * gamma.abs() + 4 * delta.abs() < one
}

/// `tile_group_obu`: where the tiles of `data[start..end]` are.
fn tile_group(data: &[u8], start: usize, end: usize, o: &mut Open) -> R<()> {
    let h = &o.header;
    let cols = h.tile_cols.len();
    let total = cols * h.tile_rows.len();
    let mut r = Bits::new(&data[start..end]);
    let (mut first, mut last) = (0, total - 1);
    if total > 1 && r.flag()? {
        let bits = h.tile_cols_log2 + h.tile_rows_log2;
        first = r.f(bits)? as usize;
        last = r.f(bits)? as usize;
    }
    if first != o.tiles.len() || last < first || last >= total {
        return Err(bad("tiles out of order"));
    }
    r.align();
    let mut at = start + r.pos / 8;
    for i in first..=last {
        let size = if i == last {
            end.saturating_sub(at)
        } else {
            let n = h.tile_size_bytes as usize;
            let b = data[..end]
                .get(at..at + n)
                .ok_or_else(|| bad("tile size cut short"))?;
            at += n;
            b.iter()
                .rev()
                .fold(0usize, |v, &b| (v << 8) | usize::from(b))
                + 1
        };
        if size == 0 || size > end.saturating_sub(at) {
            return Err(bad("a tile runs past its group"));
        }
        o.tiles.push(Tile {
            row: (i / cols) as u16,
            col: (i % cols) as u16,
            offset: at,
            size,
        });
        at += size;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Twenty frames of ffmpeg's test source by libaom, hidden frames among them.
    const CLIP: &[u8] = include_bytes!("../tests/small/av1.obu");

    fn frames(steps: &[Step]) -> impl Iterator<Item = &Frame> {
        steps.iter().filter_map(|s| match s {
            Step::Frame(f) => Some(&**f),
            _ => None,
        })
    }

    #[test]
    fn reads_a_clip_to_its_end() {
        let steps = Stream::default().read(CLIP).unwrap();
        let Step::Sequence(s) = &steps[0] else {
            panic!("no sequence header");
        };
        assert_eq!((s.max_width, s.max_height, s.bit_depth), (160, 136, 8));
        let shown = steps
            .iter()
            .filter(|s| match s {
                Step::Frame(f) => f.header.show_frame,
                Step::Show { .. } => true,
                Step::Sequence(_) => false,
            })
            .count();
        assert_eq!(shown, 20);
        assert!(frames(&steps).any(|f| !f.header.show_frame));
        for f in frames(&steps) {
            let h = &f.header;
            assert_eq!((h.width, h.height, h.coded_width), (160, 136, 160));
            assert_eq!(f.tiles.len(), 1);
            assert_eq!((&h.tile_cols[..], &h.tile_rows[..]), (&[3][..], &[3][..]));
        }
    }

    #[test]
    fn garbled_and_cut_headers_never_panic() {
        for i in 0..CLIP.len().min(3000) {
            for v in [0, 0xFF, CLIP[i] ^ 0x10, CLIP[i] ^ 1] {
                let mut b = CLIP.to_vec();
                b[i] = v;
                let _ = Stream::default().read(&b);
            }
            let _ = Stream::default().read(&CLIP[..i]);
        }
    }

    #[test]
    fn subexponential_values_are_centred() {
        // Zero bits: the smallest code, which stands for the value expected.
        for near in [-4096, -5, 0, 7, 4096] {
            let v = signed_near(&mut Bits::new(&[0; 8]), -4096, 4097, near).unwrap();
            assert_eq!(v, near);
        }
    }

    #[test]
    fn shears_out_of_range_are_invalid() {
        assert!(shear_valid(&Motion::default().params));
        assert!(!shear_valid(&[0, 0, 0, 0, 0, 1 << 16]));
        assert!(!shear_valid(&[0, 0, 1 << 16, 1 << 14, 0, 1 << 16]));
        assert!(shear_valid(&[0, 0, 1 << 16, 1 << 12, 0, 1 << 16]));
    }
}
