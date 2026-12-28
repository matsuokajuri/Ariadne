//! The property lists of Publisher 98 and later.
//!
//! A property is two bytes and its data: the low 11 bits are its number, the upper 5 its type,
//! and the type alone gives the length of the data. (libmspub reads the two bytes as separate
//! number and type; the split used here was checked against every property of the test files.)

use crate::bytes::{self, i32, u32};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Block<'a> {
    pub id: u16,
    kind: u8,
    pub data: &'a [u8],
}

/// The properties in `d`; ends early where the data makes no sense.
pub(crate) fn blocks(d: &[u8]) -> impl Iterator<Item = Block<'_>> {
    let mut rest = d;
    std::iter::from_fn(move || {
        let head = bytes::u16(rest, 0)?;
        let kind = (head >> 8) as u8 & 0xF8;
        let body = &rest[2..];
        let (skip, len) = match kind {
            0x00 | 0x08 | 0x78 => (0, 0),
            0x10 | 0x18 => (0, 2),
            0x20 | 0x30 | 0x40 | 0x50 | 0x58 | 0x60 | 0x68 | 0x70 | 0xB8 => (0, 4),
            0x28 => (0, 8),
            0x38 => (0, 16),
            0x48 => (0, 24),
            0x80 | 0x88 | 0x90 | 0x98 | 0xA0 | 0xC0 => {
                (4, (u32(body, 0)? as usize).checked_sub(4)?)
            }
            _ => return None,
        };
        let data = body.get(skip..(skip + len).min(body.len()))?;
        if data.len() < len && kind < 0x80 {
            return None;
        }
        rest = body.get(skip + len..).unwrap_or(&[]);
        Some(Block {
            id: head & 0x7FF,
            kind,
            data,
        })
    })
}

/// The properties of a record that starts with its own length.
pub(crate) fn record(d: &[u8], at: usize) -> impl Iterator<Item = Block<'_>> {
    let len = u32(d, at).map_or(0, |n| (n as usize).saturating_sub(4));
    blocks(bytes::part(d, at.saturating_add(4), len))
}

impl<'a> Block<'a> {
    /// The number; 1 or 0 for the types that are a yes or no.
    pub fn int(&self) -> u32 {
        match self.kind {
            0x08 => 1,
            _ => u32(self.data, 0)
                .or_else(|| bytes::u16(self.data, 0).map(u32::from))
                .unwrap_or(0),
        }
    }
    pub fn signed(&self) -> i32 {
        i32(self.data, 0).unwrap_or(self.int() as i32)
    }
    pub fn on(&self) -> bool {
        self.int() != 0
    }
    /// Stands for nothing, but counts as an entry of a list.
    pub fn is_gap(&self) -> bool {
        self.kind == 0x78
    }
    pub fn text(&self) -> String {
        bytes::wide(self.data)
    }
    pub fn inner(&self) -> impl Iterator<Item = Block<'a>> + use<'a> {
        blocks(if self.kind >= 0x80 && self.kind != 0xB8 {
            self.data
        } else {
            &[]
        })
    }
    /// The first property with this number inside.
    pub fn get(&self, id: u16) -> Option<Block<'a>> {
        self.inner().find(|b| b.id == id)
    }
}
