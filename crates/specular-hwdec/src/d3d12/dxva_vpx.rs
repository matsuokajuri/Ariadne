//! `DXVA_PicParams_AV1`, `DXVA_Tile_AV1` and `DXVA_PicParams_VP9` (`dxva.h`, byte-packed),
//! filled from the headers [`crate::av1`] and `specular_vp9::hw` read. The bit-field unions are
//! plain integers, LSB first, as MSVC lays them out; sizes and offsets are checked against the
//! Windows SDK's in the tests.

use std::ffi::c_void;

use specular_vp9::hw;

use super::dxva::{BITSTREAM_ALIGN, Blob, SliceShort, blob};
use crate::av1;

/// An unused picture entry.
const NONE: u8 = 0xFF;

fn bits(list: &[(u32, u32)]) -> u32 {
    let mut at = 0;
    let mut v = 0;
    for &(x, n) in list {
        v |= (x & ((1 << n) - 1)) << at;
        at += n;
    }
    v
}

// -------------------------------------------------------------------------------------- AV1

#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default)]
pub struct EntryAv1 {
    pub width: u32,
    pub height: u32,
    pub wmmat: [i32; 6],
    /// `wminvalid` (1), `wmtype` (2).
    pub motion: u8,
    pub index: u8,
    pub reserved: u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct TilesAv1 {
    pub cols: u8,
    pub rows: u8,
    pub context_update_id: u16,
    pub widths: [u16; 64],
    pub heights: [u16; 64],
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LoopFilterAv1 {
    pub filter_level: [u8; 2],
    pub filter_level_u: u8,
    pub filter_level_v: u8,
    pub sharpness_level: u8,
    pub flags: u8,
    pub ref_deltas: [i8; 8],
    pub mode_deltas: [i8; 2],
    pub delta_lf_res: u8,
    pub restoration_type: [u8; 3],
    pub log2_restoration_unit_size: [u16; 3],
    pub reserved: u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default)]
pub struct QuantAv1 {
    pub flags: u8,
    pub base_qindex: u8,
    pub y_dc: i8,
    pub u_dc: i8,
    pub v_dc: i8,
    pub u_ac: i8,
    pub v_ac: i8,
    pub qm: [u8; 3],
    pub reserved: u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CdefAv1 {
    pub flags: u8,
    /// `primary` (6), `secondary` (2).
    pub y: [u8; 8],
    pub uv: [u8; 8],
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SegAv1 {
    pub flags: u8,
    pub reserved: [u8; 3],
    pub mask: [u8; 8],
    pub data: [[i16; 8]; 8],
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct GrainAv1 {
    pub flags: u16,
    pub seed: u16,
    pub points_y: [[u8; 2]; 14],
    pub num_y: u8,
    pub points_cb: [[u8; 2]; 10],
    pub num_cb: u8,
    pub points_cr: [[u8; 2]; 10],
    pub num_cr: u8,
    pub ar_y: [u8; 24],
    pub ar_cb: [u8; 25],
    pub ar_cr: [u8; 25],
    pub cb_mult: u8,
    pub cb_luma_mult: u8,
    pub cr_mult: u8,
    pub cr_luma_mult: u8,
    pub reserved: u8,
    pub cb_offset: i16,
    pub cr_offset: i16,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct PicParamsAv1 {
    pub width: u32,
    pub height: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub curr_pic: u8,
    pub superres_denom: u8,
    pub bitdepth: u8,
    pub seq_profile: u8,
    pub tiles: TilesAv1,
    pub coding: u32,
    pub format: u8,
    pub primary_ref_frame: u8,
    pub order_hint: u8,
    pub order_hint_bits: u8,
    pub frame_refs: [EntryAv1; 7],
    pub ref_frame_map: [u8; 8],
    pub loop_filter: LoopFilterAv1,
    pub quant: QuantAv1,
    pub cdef: CdefAv1,
    pub interp_filter: u8,
    pub seg: SegAv1,
    pub grain: GrainAv1,
    pub reserved: u32,
    pub status: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileAv1 {
    pub offset: u32,
    pub size: u32,
    pub row: u16,
    pub column: u16,
    pub reserved: u16,
    pub anchor_frame: u8,
    pub reserved2: u8,
}

blob!(PicParamsAv1);

impl Blob for Vec<TileAv1> {
    fn blob(&mut self) -> (*mut c_void, u32) {
        (self.as_mut_ptr().cast(), size_of_val(&self[..]) as u32)
    }
}

/// The picture parameters of `f`, decoded into slot `current`; `map` are the slots of the
/// stream's reference pictures.
pub fn pic_params_av1(
    seq: &av1::Sequence,
    f: &av1::Frame,
    current: u8,
    map: &[Option<u8>; av1::SLOTS],
) -> PicParamsAv1 {
    let h = &f.header;
    let b = u32::from;
    let mut tiles = TilesAv1 {
        cols: h.tile_cols.len() as u8,
        rows: h.tile_rows.len() as u8,
        context_update_id: h.context_tile,
        widths: [0; 64],
        heights: [0; 64],
    };
    let (mut widths, mut heights) = ([0; 64], [0; 64]);
    widths[..h.tile_cols.len()].copy_from_slice(&h.tile_cols);
    heights[..h.tile_rows.len()].copy_from_slice(&h.tile_rows);
    (tiles.widths, tiles.heights) = (widths, heights);
    let coding = bits(&[
        (b(seq.sb128), 1),
        (b(seq.intra_edge_filter), 1),
        (b(seq.interintra_compound), 1),
        (b(seq.masked_compound), 1),
        (b(h.warped_motion), 1),
        (b(seq.dual_filter), 1),
        (b(seq.jnt_comp), 1),
        (b(h.screen_content), 1),
        (b(h.integer_mv), 1),
        (b(seq.cdef), 1),
        (b(seq.restoration), 1),
        (b(seq.film_grain), 1),
        (b(h.intrabc), 1),
        (b(h.high_precision_mv), 1),
        (b(h.switchable_motion), 1),
        (b(seq.filter_intra), 1),
        (b(h.disable_frame_end_update), 1),
        (b(h.disable_cdf_update), 1),
        (b(h.reference_select), 1),
        (b(h.skip_mode), 1),
        (b(h.reduced_tx_set), 1),
        (b(h.superres_denom != 8), 1),
        (u32::from(h.tx_mode), 2),
        (b(h.use_ref_mvs), 1),
        (b(seq.ref_frame_mvs), 1),
        // reference_frame_update: 0 only when a shown keyframe refreshes the slots.
        (1, 1),
    ]);
    let format = bits(&[
        (u32::from(h.frame_type), 2),
        (b(h.show_frame), 1),
        (b(h.showable), 1),
        (b(seq.ss_x), 1),
        (b(seq.ss_y), 1),
        (b(seq.mono), 1),
    ]) as u8;
    let mut frame_refs = [EntryAv1 {
        index: NONE,
        ..Default::default()
    }; 7];
    if !h.intra() {
        for (i, e) in frame_refs.iter_mut().enumerate() {
            let slot = h.ref_idx[i];
            let Some(r) = &f.refs[usize::from(slot)] else {
                continue;
            };
            let m = h.motion[i];
            *e = EntryAv1 {
                width: r.width,
                height: r.height,
                wmmat: m.params,
                motion: bits(&[(b(m.invalid), 1), (u32::from(m.kind), 2)]) as u8,
                index: slot,
                reserved: 0,
            };
        }
    }
    let mut lf = LoopFilterAv1 {
        filter_level: [h.lf_level[0], h.lf_level[1]],
        filter_level_u: h.lf_level[2],
        filter_level_v: h.lf_level[3],
        sharpness_level: h.lf_sharpness,
        flags: bits(&[
            (b(h.lf_delta_enabled), 1),
            (b(h.lf_delta_update), 1),
            (b(h.delta_lf_multi), 1),
            (b(h.delta_lf.is_some()), 1),
        ]) as u8,
        ref_deltas: h.lf_deltas.refs,
        mode_deltas: h.lf_deltas.modes,
        delta_lf_res: h.delta_lf.unwrap_or(0),
        restoration_type: h.lr_type,
        ..Default::default()
    };
    lf.log2_restoration_unit_size = h.lr_size.map(u16::from);
    let cdef = |s: &[(u8, u8); 8]| s.map(|(p, s)| (p & 63) | (s << 6));
    PicParamsAv1 {
        width: h.width,
        height: h.height,
        max_width: seq.max_width,
        max_height: seq.max_height,
        curr_pic: current,
        superres_denom: h.superres_denom,
        bitdepth: seq.bit_depth,
        seq_profile: seq.profile,
        tiles,
        coding,
        format,
        primary_ref_frame: h.primary_ref,
        order_hint: h.order_hint as u8,
        order_hint_bits: seq.order_hint_bits as u8,
        frame_refs,
        ref_frame_map: map.map(|m| m.unwrap_or(NONE)),
        loop_filter: lf,
        quant: QuantAv1 {
            flags: bits(&[
                (b(h.delta_q.is_some()), 1),
                (u32::from(h.delta_q.unwrap_or(0)), 2),
            ]) as u8,
            base_qindex: h.base_q,
            y_dc: h.dq_y_dc,
            u_dc: h.dq_uv[0],
            v_dc: h.dq_uv[2],
            u_ac: h.dq_uv[1],
            v_ac: h.dq_uv[3],
            qm: h.qm.unwrap_or([NONE; 3]),
            reserved: 0,
        },
        cdef: CdefAv1 {
            flags: h.cdef_damping_minus_3 | (h.cdef_bits << 2),
            y: cdef(&h.cdef_y),
            uv: cdef(&h.cdef_uv),
        },
        interp_filter: h.interp_filter,
        seg: SegAv1 {
            flags: bits(&[
                (b(h.seg.enabled), 1),
                (b(h.seg.update_map), 1),
                (b(h.seg.update_data), 1),
                (b(h.seg.temporal_update), 1),
            ]) as u8,
            reserved: [0; 3],
            mask: h.seg.mask,
            data: h.seg.data,
        },
        grain: grain(seq, &h.grain),
        reserved: 0,
        // A nonzero number here breaks decoding on some NVIDIA drivers; nothing reads it.
        status: 0,
    }
}

fn grain(seq: &av1::Sequence, g: &av1::Grain) -> GrainAv1 {
    let b = u32::from;
    fn points<const N: usize>(p: &[[u8; 2]]) -> [[u8; 2]; N] {
        std::array::from_fn(|i| p.get(i).copied().unwrap_or_default())
    }
    GrainAv1 {
        flags: if g.apply {
            bits(&[
                (1, 1),
                (u32::from(g.scaling_minus_8), 2),
                (b(g.chroma_from_luma), 1),
                (u32::from(g.ar_lag), 2),
                (u32::from(g.ar_shift_minus_6), 2),
                (u32::from(g.scale_shift), 2),
                (b(g.overlap), 1),
                (b(g.clip), 1),
                (b(seq.matrix == 0), 1),
            ]) as u16
        } else {
            0
        },
        seed: g.seed,
        points_y: points(&g.y),
        num_y: g.y.len() as u8,
        points_cb: points(&g.cb),
        num_cb: g.cb.len() as u8,
        points_cr: points(&g.cr),
        num_cr: g.cr.len() as u8,
        ar_y: g.ar_y,
        ar_cb: g.ar_cb,
        ar_cr: g.ar_cr,
        cb_mult: g.cb_mult.0,
        cb_luma_mult: g.cb_mult.1,
        cr_mult: g.cr_mult.0,
        cr_luma_mult: g.cr_mult.1,
        reserved: 0,
        cb_offset: g.cb_mult.2 as i16,
        cr_offset: g.cr_mult.2 as i16,
    }
}

/// The bitstream buffer and tile controls: the tiles of `f` (from the temporal unit `data`)
/// one after the other, zero-padded.
pub fn bitstream_av1(data: &[u8], f: &av1::Frame) -> (Vec<u8>, Vec<TileAv1>) {
    let total: usize = f.tiles.iter().map(|t| t.size).sum();
    let mut buf = Vec::with_capacity(total.next_multiple_of(BITSTREAM_ALIGN));
    let mut ctl = Vec::with_capacity(f.tiles.len());
    for t in &f.tiles {
        ctl.push(TileAv1 {
            offset: buf.len() as u32,
            size: t.size as u32,
            row: t.row,
            column: t.col,
            anchor_frame: NONE,
            ..Default::default()
        });
        buf.extend_from_slice(&data[t.offset..t.offset + t.size]);
    }
    buf.resize(buf.len().next_multiple_of(BITSTREAM_ALIGN), 0);
    (buf, ctl)
}

// -------------------------------------------------------------------------------------- VP9

#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SegVp9 {
    pub flags: u8,
    pub tree_probs: [u8; 7],
    pub pred_probs: [u8; 3],
    pub data: [[i16; 4]; 8],
    pub mask: [u8; 8],
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PicParamsVp9 {
    pub curr_pic: u8,
    pub profile: u8,
    pub format: u16,
    pub width: u32,
    pub height: u32,
    pub bit_depth_luma_minus8: u8,
    pub bit_depth_chroma_minus8: u8,
    pub interp_filter: u8,
    pub reserved: u8,
    pub ref_frame_map: [u8; 8],
    pub ref_width: [u32; 8],
    pub ref_height: [u32; 8],
    pub frame_refs: [u8; 3],
    pub sign_bias: [i8; 4],
    pub filter_level: i8,
    pub sharpness_level: i8,
    pub control: u8,
    pub ref_deltas: [i8; 4],
    pub mode_deltas: [i8; 2],
    pub base_qindex: i16,
    pub y_dc: i8,
    pub uv_dc: i8,
    pub uv_ac: i8,
    pub seg: SegVp9,
    pub log2_tile_cols: u8,
    pub log2_tile_rows: u8,
    pub uncompressed_header_size: u16,
    pub first_partition_size: u16,
    pub reserved16: u16,
    pub reserved32: u32,
    pub status: u32,
}

blob!(PicParamsVp9);

/// The picture parameters of `f`, decoded into slot `current`; `map` are the slots of the
/// stream's reference pictures.
pub fn pic_params_vp9(
    f: &hw::Frame,
    current: u8,
    map: &[Option<u8>; 8],
    status: u32,
) -> PicParamsVp9 {
    let h = &f.header;
    let b = u32::from;
    let format = bits(&[
        (b(!h.key), 1),
        (b(h.show_frame), 1),
        (b(h.error_res), 1),
        (b(h.color.ss_x), 1),
        (b(h.color.ss_y), 1),
        (0, 1),
        (b(h.refresh_ctx), 1),
        (b(h.parallel), 1),
        (b(h.intra_only), 1),
        (h.ctx_idx as u32, 2),
        (u32::from(h.reset_ctx), 2),
        (b(h.allow_hp), 1),
    ]) as u16;
    let map = map.map(|m| m.unwrap_or(NONE));
    let seg = &h.seg;
    // The map's own flags count only when the frame updates it.
    let update_map = seg.enabled && seg.update_map;
    let temporal = update_map && seg.temporal_update;
    PicParamsVp9 {
        curr_pic: current,
        profile: h.profile,
        format,
        width: h.width,
        height: h.height,
        bit_depth_luma_minus8: h.color.bit_depth - 8,
        bit_depth_chroma_minus8: h.color.bit_depth - 8,
        interp_filter: h.interp_filter,
        reserved: 0,
        ref_frame_map: map,
        ref_width: f.refs.map(|r| r.map_or(0, |r| r.width)),
        ref_height: f.refs.map(|r| r.map_or(0, |r| r.height)),
        frame_refs: if h.intra {
            [NONE; 3]
        } else {
            h.ref_idx.map(|i| map[i])
        },
        sign_bias: h.sign_bias.map(i8::from),
        filter_level: h.lf.level as i8,
        sharpness_level: h.lf.sharpness as i8,
        control: bits(&[
            (b(h.lf.delta_enabled), 1),
            (b(h.lf.delta_update), 1),
            (b(f.use_prev_mvs), 1),
        ]) as u8,
        ref_deltas: h.lf.ref_deltas.map(|d| d as i8),
        mode_deltas: h.lf.mode_deltas.map(|d| d as i8),
        base_qindex: h.base_q as i16,
        y_dc: h.dq_y_dc as i8,
        uv_dc: h.dq_uv_dc as i8,
        uv_ac: h.dq_uv_ac as i8,
        seg: SegVp9 {
            flags: bits(&[
                (b(seg.enabled), 1),
                (b(update_map), 1),
                (b(temporal), 1),
                (b(seg.abs_delta), 1),
            ]) as u8,
            tree_probs: if update_map { seg.tree_probs } else { [255; 7] },
            pred_probs: if temporal { seg.pred_probs } else { [255; 3] },
            data: seg.feature_data.map(|s| s.map(|v| v as i16)),
            mask: seg
                .feature_enabled
                .map(|s| (0..4).fold(0, |m, j| m | (u8::from(s[j]) << j))),
        },
        log2_tile_cols: h.tile_cols_log2 as u8,
        log2_tile_rows: h.tile_rows_log2 as u8,
        uncompressed_header_size: h.uncomp_size as u16,
        first_partition_size: h.header_size as u16,
        reserved16: 0,
        reserved32: 0,
        status,
    }
}

/// The bitstream buffer and its control: the whole frame, zero-padded.
pub fn bitstream_vp9(frame: &[u8]) -> (Vec<u8>, Vec<SliceShort>) {
    let len = frame.len().next_multiple_of(BITSTREAM_ALIGN);
    let mut buf = Vec::with_capacity(len);
    buf.extend_from_slice(frame);
    buf.resize(len, 0);
    let ctl = vec![SliceShort {
        nal_unit_data_location: 0,
        slice_bytes_in_buffer: len as u32,
        bad_slice_chopping: 0,
    }];
    (buf, ctl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn layouts_are_the_sdk_s() {
        assert_eq!(size_of::<EntryAv1>(), 36);
        assert_eq!(offset_of!(EntryAv1, index), 33);
        assert_eq!(size_of::<TileAv1>(), 16);
        assert_eq!(size_of::<PicParamsAv1>(), 912);
        assert_eq!(offset_of!(PicParamsAv1, tiles), 20);
        assert_eq!(offset_of!(PicParamsAv1, coding), 280);
        assert_eq!(offset_of!(PicParamsAv1, format), 284);
        assert_eq!(offset_of!(PicParamsAv1, frame_refs), 288);
        assert_eq!(offset_of!(PicParamsAv1, ref_frame_map), 540);
        assert_eq!(offset_of!(PicParamsAv1, loop_filter), 548);
        assert_eq!(offset_of!(PicParamsAv1, quant), 576);
        assert_eq!(offset_of!(PicParamsAv1, cdef), 588);
        assert_eq!(offset_of!(PicParamsAv1, interp_filter), 605);
        assert_eq!(offset_of!(PicParamsAv1, seg), 606);
        assert_eq!(offset_of!(PicParamsAv1, grain), 746);
        assert_eq!(offset_of!(PicParamsAv1, status), 908);
        assert_eq!(size_of::<PicParamsVp9>(), 208);
        assert_eq!(offset_of!(PicParamsVp9, width), 4);
        assert_eq!(offset_of!(PicParamsVp9, ref_frame_map), 16);
        assert_eq!(offset_of!(PicParamsVp9, frame_refs), 88);
        assert_eq!(offset_of!(PicParamsVp9, filter_level), 95);
        assert_eq!(offset_of!(PicParamsVp9, base_qindex), 104);
        assert_eq!(offset_of!(PicParamsVp9, seg), 109);
        assert_eq!(offset_of!(PicParamsVp9, log2_tile_cols), 192);
        assert_eq!(offset_of!(PicParamsVp9, status), 204);
    }
}
