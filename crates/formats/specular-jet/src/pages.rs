//! Pages of the file: the layout of both engine generations, the header, decryption, the rows
//! on a page, usage maps and long values.

use std::collections::VecDeque;
use std::ops::{Deref, Range};
use std::sync::{Arc, Mutex, PoisonError};

use encoding_rs::Encoding;

use crate::crypt::{self, Lock};
use crate::{Error, Version, text};

/// Where things are on the pages of Jet 3, and of Jet 4 and later.
pub(crate) struct Layout {
    pub jet3: bool,
    pub page: usize,
    /// Data page: the number of rows, followed by where each starts.
    pub rows: usize,
    // Table definition.
    pub t_rows: usize,
    pub t_columns: usize,
    pub t_indexes: usize,
    pub t_owned: usize,
    pub t_body: usize,
    /// Bytes per index before the column entries.
    pub t_index: usize,
    // Column entry.
    pub c_span: usize,
    pub c_number: usize,
    pub c_var: usize,
    pub c_order: usize,
    pub c_flags: usize,
    pub c_fixed: usize,
    pub c_size: usize,
}

static JET3: Layout = Layout {
    jet3: true,
    page: 2048,
    rows: 8,
    t_rows: 12,
    t_columns: 25,
    t_indexes: 31,
    t_owned: 35,
    t_body: 43,
    t_index: 8,
    c_span: 18,
    c_number: 1,
    c_var: 3,
    c_order: 5,
    c_flags: 13,
    c_fixed: 14,
    c_size: 16,
};

static JET4: Layout = Layout {
    jet3: false,
    page: 4096,
    rows: 12,
    t_rows: 16,
    t_columns: 45,
    t_indexes: 51,
    t_owned: 55,
    t_body: 63,
    t_index: 12,
    c_span: 25,
    c_number: 5,
    c_var: 7,
    c_order: 9,
    c_flags: 15,
    c_fixed: 21,
    c_size: 23,
};

/// Slot flag: the slot holds the place of the row, which grew too long for its page.
const MOVED: u16 = 0x4000;
/// Slot flag: skipped when a table is read from its beginning. Alone it marks a row that a
/// `MOVED` slot leads to; with `MOVED`, a deleted row.
const SKIPPED: u16 = 0x8000;
const OFFSET: u16 = 0x1FFF;

/// The size in the first number of a long value; the other bits say where it is.
pub(crate) const LONG_SIZE: u32 = 0x3FFF_FFFF;

/// Decrypted pages kept: a screen of rows and the long values they use.
const KEPT: usize = 64;

pub(crate) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..)?.first_chunk().map(|c| u16::from_le_bytes(*c))
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..)?.first_chunk().map(|c| u32::from_le_bytes(*c))
}

/// What the header says, and the key that opens the other pages.
pub(crate) struct Head {
    pub layout: &'static Layout,
    pub version: Version,
    pub code_page: u16,
    /// The encoding of text in Jet 3; later engines store UTF-16.
    pub encoding: Option<&'static Encoding>,
    /// The password that only the applications ask for, as it is stored; empty when there is
    /// none. Nothing is encrypted with it.
    pub password: Vec<u8>,
    lock: Option<Lock>,
    kept: Mutex<VecDeque<(u32, Arc<[u8]>)>>,
}

impl Head {
    pub fn read(data: &[u8], password: Option<&str>, text_as: Option<u16>) -> Result<Head, Error> {
        if !crate::sniff(data) {
            return Err(Error::NotAccess);
        }
        let version = match data.get(0x14) {
            Some(0) => Version::Jet3,
            Some(1) => Version::Jet4,
            Some(2) => Version::Ace12,
            Some(3) => Version::Ace14,
            Some(4) => Version::Ace15,
            Some(5) => Version::Ace16,
            Some(6) => Version::Ace17,
            _ => return Err(Error::Unsupported("engine version")),
        };
        let layout = if version == Version::Jet3 {
            &JET3
        } else {
            &JET4
        };
        let first = data.get(..layout.page).ok_or(Error::Damaged("header"))?;
        let mut h = [0; 0x98];
        h.copy_from_slice(&first[..0x98]);
        let masked = if layout.jet3 { 0x96 } else { 0x98 };
        crypt::rc4(&[0xC7, 0xDA, 0x39, 0x6B], &mut h[0x18..masked]);
        let code_page = u16_at(&h, 0x3C).unwrap_or_default();
        let key = u32_at(&h, 0x3E).unwrap_or_default();
        let ace = !matches!(version, Version::Jet3 | Version::Jet4);
        Ok(Head {
            layout,
            version,
            code_page,
            encoding: layout
                .jet3
                .then(|| text::encoding(text_as.unwrap_or(code_page))),
            password: if ace {
                Vec::new()
            } else {
                stored_password(&h, layout.jet3)
            },
            lock: Lock::open(ace.then_some(first), key, password)?,
            kept: Mutex::default(),
        })
    }
}

/// The password in the header of an .mdb file: bytes in some code page, or UTF-16.
fn stored_password(h: &[u8; 0x98], jet3: bool) -> Vec<u8> {
    // Jet 4 mixes the day the file was made into it.
    let day = h[0x72..].first_chunk().map(|d| f64::from_le_bytes(*d));
    let mask = match day {
        Some(day) if !jet3 => (day as i32).to_le_bytes(),
        _ => [0; 4],
    };
    let field = &h[0x42..][..if jet3 { 20 } else { 40 }];
    let field = field.iter().zip(mask.iter().cycle());
    let field: Vec<u8> = field.map(|(a, b)| a ^ b).collect();
    let char = if jet3 { 1 } else { 2 };
    let chars = field.chunks_exact(char);
    let used = chars.take_while(|c| c.iter().any(|b| *b != 0)).count();
    field[..used * char].to_vec()
}

/// A page as it is in the file, or decrypted.
#[derive(Clone)]
pub(crate) enum Page<'a> {
    Plain(&'a [u8]),
    Opened(Arc<[u8]>),
}

impl Deref for Page<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Page::Plain(b) => b,
            Page::Opened(b) => b,
        }
    }
}

/// The bytes of a row, with the page they are on.
pub(crate) struct Slot<'a> {
    page: Page<'a>,
    at: Range<usize>,
}

impl Deref for Slot<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.page.get(self.at.clone()).unwrap_or_default()
    }
}

/// A long value, or the part of it that was asked for or is still there.
pub(crate) struct Long {
    pub bytes: Vec<u8>,
    pub size: u32,
    pub damaged: bool,
}

impl Long {
    pub fn whole(&self) -> bool {
        !self.damaged && self.bytes.len() == self.size as usize
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Pages<'a> {
    pub data: &'a [u8],
    pub head: &'a Head,
}

impl<'a> Pages<'a> {
    pub fn count(&self) -> u32 {
        u32::try_from(self.data.len().div_ceil(self.head.layout.page)).unwrap_or(u32::MAX)
    }

    /// Page `n`; the last one may be shorter than a page when the file is cut.
    pub fn page(&self, n: u32) -> Option<Page<'a>> {
        let size = self.head.layout.page;
        let start = (n as usize).checked_mul(size)?;
        let end = start.saturating_add(size).min(self.data.len());
        let raw = self.data.get(start..end).filter(|b| !b.is_empty())?;
        let Some(lock) = self.head.lock.as_ref().filter(|_| n != 0) else {
            return Some(Page::Plain(raw));
        };
        let kept = || {
            let kept = self.head.kept.lock();
            kept.unwrap_or_else(PoisonError::into_inner)
        };
        if let Some((_, p)) = kept().iter().find(|(k, _)| *k == n) {
            return Some(Page::Opened(p.clone()));
        }
        let mut page = raw.to_vec();
        lock.page(n, &mut page);
        let page: Arc<[u8]> = page.into();
        let mut kept = kept();
        if kept.len() >= KEPT {
            kept.pop_front();
        }
        kept.push_back((n, page.clone()));
        Some(Page::Opened(page))
    }

    /// Page `n`, when it is a data page of `owner` (a table's definition page).
    pub fn data_page(&self, n: u32, owner: [u8; 4]) -> Option<Page<'a>> {
        let page = self.page(n)?;
        (page.first() == Some(&1) && page.get(4..8) == Some(&owner)).then_some(page)
    }

    /// The flags of slot `n` of a data page, and where its bytes are.
    fn slot(&self, page: &[u8], n: usize) -> Option<(u16, Range<usize>)> {
        let table = self.head.layout.rows + 2;
        if n >= usize::from(u16_at(page, self.head.layout.rows)?) {
            return None;
        }
        let entry = u16_at(page, table + 2 * n)?;
        let end = match n.checked_sub(1) {
            Some(before) => usize::from(u16_at(page, table + 2 * before)? & OFFSET),
            None => self.head.layout.page,
        };
        let start = usize::from(entry & OFFSET);
        (start <= end && end <= page.len()).then_some((entry & !OFFSET, start..end))
    }

    /// The slots of a data page that hold a row of the table, or lead to one.
    pub fn live<'p>(&self, page: &'p [u8]) -> impl Iterator<Item = usize> + use<'p> {
        let table = self.head.layout.rows;
        let count = usize::from(u16_at(page, table).unwrap_or_default());
        let entries = page.get(table + 2..).unwrap_or_default();
        let entries = entries.as_chunks::<2>().0.iter().take(count).enumerate();
        entries.filter_map(|(i, e)| (u16::from_le_bytes(*e) & SKIPPED == 0).then_some(i))
    }

    /// The row in slot `n` of a data page, wherever it moved to.
    pub fn row(&self, page: Page<'a>, n: usize) -> Option<Slot<'a>> {
        let (flags, at) = self.slot(&page, n)?;
        if flags & MOVED == 0 {
            return Some(Slot { page, at });
        }
        let place = u32_at(page.get(at)?, 0)?;
        let next = self.page(place >> 8)?;
        let (flags, at) = self.slot(&next, (place & 0xFF) as usize)?;
        (next.first() == Some(&1) && flags & MOVED == 0).then_some(Slot { page: next, at })
    }

    /// The bytes at a place outside of tables: a page number and a slot in the low byte.
    fn place(&self, place: u32) -> Option<Slot<'a>> {
        let page = self.page(place >> 8)?;
        let (_, at) = self.slot(&page, (place & 0xFF) as usize)?;
        (page.first() == Some(&1)).then_some(Slot { page, at })
    }

    /// The pages in the usage map at `place`, and how many are missing from the file (a missing
    /// part of the map counts as one).
    pub fn usage(&self, place: u32) -> Option<(Vec<u32>, u32)> {
        let map = self.place(place)?;
        let mut pages = Vec::new();
        let count = self.count();
        let mut add = |bits: &[u8], start: u32| {
            let mut lost = 0;
            for (i, &b) in (0u32..).zip(bits).filter(|(_, b)| **b != 0) {
                for bit in (0..8).filter(|bit| b >> bit & 1 != 0) {
                    let n = start.saturating_add(i * 8 + bit);
                    if n < count {
                        pages.push(n);
                    } else {
                        lost += 1;
                    }
                }
            }
            lost
        };
        let mut lost = 0;
        match map.split_first()? {
            (0, rest) => lost = add(rest.get(4..)?, u32_at(rest, 0)?),
            (1, rest) => {
                let covers = (self.head.layout.page as u32 - 4) * 8;
                let parts = (0u32..).zip(rest.as_chunks::<4>().0);
                for (i, at) in parts.map(|(i, at)| (i, u32::from_le_bytes(*at))) {
                    if at != 0 {
                        let bits = self.page(at).filter(|p| p.first() == Some(&5));
                        lost += match bits.as_ref().and_then(|p| p.get(4..)) {
                            Some(bits) => add(bits, i.saturating_mul(covers)),
                            None => 1,
                        };
                    }
                }
            }
            _ => return None,
        }
        Some((pages, lost))
    }

    /// The long value (memo, OLE object) that `field` holds or leads to; at most `limit` bytes.
    pub fn long(&self, field: &[u8], limit: usize) -> Option<Long> {
        let head = u32_at(field, 0)?;
        let size = head & LONG_SIZE;
        let want = (size as usize).min(limit);
        let mut bytes = Vec::new();
        match head >> 30 {
            2 | 3 => {
                let b = field.get(12..).unwrap_or_default();
                bytes.extend_from_slice(&b[..want.min(b.len())]);
            }
            1 => {
                if let Some(b) = self.place(u32_at(field, 4)?) {
                    bytes.extend_from_slice(&b[..want.min(b.len())]);
                }
            }
            _ => {
                let mut next = u32_at(field, 4)?;
                // A chain that runs in a circle ends when it is longer than the file.
                while bytes.len() < want && bytes.len() <= self.data.len() {
                    let Some(part) = self.place(next).filter(|p| p.len() > 4) else {
                        break;
                    };
                    next = u32_at(&part, 0)?;
                    let part = &part[4..];
                    bytes.extend_from_slice(&part[..part.len().min(want - bytes.len())]);
                }
            }
        }
        let damaged = bytes.len() < want;
        Some(Long {
            bytes,
            size,
            damaged,
        })
    }
}
