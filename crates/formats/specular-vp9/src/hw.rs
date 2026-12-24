//! A stream's frames for a hardware decoder: the headers read and checked here, the
//! compressed bytes left to the device. [`Headers`] keeps what carries over from frame to
//! frame, except the pictures themselves.

use crate::header::{self, Persist};
pub use crate::header::{ColorConfig, FrameHeader, LoopFilter, Segmentation};
use crate::{Result, malformed};

/// A picture in a reference slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub ss_x: bool,
    pub ss_y: bool,
}

/// One frame, ready for the device.
#[derive(Clone, Debug)]
pub struct Frame {
    pub header: FrameHeader,
    /// The reference slots before this frame refreshes any.
    pub refs: [Option<Reference>; 8],
    /// The previous frame's motion vectors take part in prediction (UsePrevFrameMvs).
    pub use_prev_mvs: bool,
}

/// The header state of a stream.
#[derive(Default)]
pub struct Headers {
    persist: Persist,
    refs: [Option<Reference>; 8],
    last_size: Option<(u32, u32)>,
    last_show: bool,
}

/// The frames of a container block (annex B).
pub fn split(data: &[u8]) -> Vec<&[u8]> {
    header::split_superframe(data)
}

impl Headers {
    /// Forgets everything: the next frame must be a keyframe.
    pub fn reset(&mut self) {
        *self = Headers::default();
    }

    /// Reads one frame's header and moves on past the frame, its references refreshed.
    pub fn read(&mut self, data: &[u8]) -> Result<Frame> {
        let sizes: [Option<(u32, u32)>; 8] =
            std::array::from_fn(|i| self.refs[i].map(|r| (r.width, r.height)));
        let h = header::parse_uncompressed(data, &mut self.persist, &sizes)?;
        let refs = self.refs;
        if let Some(i) = h.show_existing {
            if refs[i].is_none() {
                return Err(malformed("show_existing_frame of an empty slot"));
            }
            return Ok(Frame {
                header: h,
                refs,
                use_prev_mvs: false,
            });
        }
        if h.header_size == 0 {
            return Err(malformed("empty compressed header"));
        }
        if h.uncomp_size + h.header_size > data.len() {
            return Err(malformed("frame shorter than its headers"));
        }
        let size = (h.width, h.height);
        let me = Reference {
            width: h.width,
            height: h.height,
            bit_depth: h.color.bit_depth,
            ss_x: h.color.ss_x,
            ss_y: h.color.ss_y,
        };
        if !h.intra {
            for &i in &h.ref_idx {
                let r = refs[i].ok_or_else(|| malformed("inter frame refers to an empty slot"))?;
                if (r.bit_depth, r.ss_x, r.ss_y) != (me.bit_depth, me.ss_x, me.ss_y) {
                    return Err(malformed("reference frame of another format"));
                }
                // The scaling limits of 8.5.2.3.
                let (w, hh) = (u64::from(h.width), u64::from(h.height));
                let (rw, rh) = (u64::from(r.width), u64::from(r.height));
                if 2 * w < rw || 2 * hh < rh || w > 16 * rw || hh > 16 * rh {
                    return Err(malformed("reference frame of an unusable size"));
                }
            }
        }
        let use_prev_mvs =
            self.last_size == Some(size) && self.last_show && !h.error_res && !h.intra;
        self.last_size = Some(size);
        self.last_show = h.show_frame;
        for (i, r) in self.refs.iter_mut().enumerate() {
            if (h.refresh_flags >> i) & 1 == 1 {
                *r = Some(me);
            }
        }
        Ok(Frame {
            header: h,
            refs,
            use_prev_mvs,
        })
    }
}
