//! The text stream (`Quill/QuillSub/CONTENTS`) of Publisher 98 and later.
//!
//! The layout of the chunks and the numbers of most text properties follow libmspub 0.1.6
//! (Mozilla Public License 2.0, <https://wiki.documentfoundation.org/DLP/Libraries/libmspub>).
//! This file is subject to the terms of that licence, version 2.0; a copy is at
//! <https://mozilla.org/MPL/2.0/>. Character spacing, links (`TOKN`) and the sizes of the
//! frames (`MCLD`) were read from the test files.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use crate::blocks::{Block, blocks};
use crate::bytes::{part, u16, u32, wide};
use crate::old;
use crate::shape::EMU;
use crate::text::{Align, CharStyle, MAX_RUNS, Para, ParaStyle, Run, Spacing, Story};

/// Bytes of style records read at most, all together.
const MAX_STYLES: usize = 64 << 20;
const MAX_CHUNKS: usize = 4096;
const MAX_STORIES: usize = 20_000;
const MAX_SPANS: usize = 2_000_000;
/// Bytes of the ends of cells and of links read at most, besides the length of the stream:
/// thousands of them may be in the same place.
const MAX_SHARED: usize = 16 << 20;
/// Letters of the name of a font.
const MAX_NAME: usize = 64;

#[derive(Default)]
pub(crate) struct Text {
    /// By the number shapes refer to them with.
    pub stories: HashMap<u32, Story>,
    /// Tab stops with more than a place.
    pub tabs: u32,
    pub truncated: bool,
}

struct Chunk<'a> {
    name: [u8; 4],
    id: usize,
    at: usize,
    data: &'a [u8],
}

fn chunks(d: &[u8]) -> (Vec<Chunk<'_>>, bool) {
    let (mut out, mut at, mut cut) = (Vec::new(), 0x18, false);
    // Each list names the next one; a list that leads back would never end.
    for _ in 0..64 {
        let (Some(n), Some(next)) = (u16(d, at + 2), u32(d, at + 4)) else {
            return (out, true);
        };
        for i in 0..usize::from(n) {
            let e = part(d, at + 8 + i * 24, 24);
            let (Some(name), Some(id), Some(start), Some(len)) =
                (e.get(2..6), u16(e, 6), u32(e, 16), u32(e, 20))
            else {
                return (out, true);
            };
            let data = part(d, start as usize, len as usize);
            cut |= data.len() < len as usize;
            if out.len() < MAX_CHUNKS {
                out.push(Chunk {
                    name: name.try_into().unwrap_or_default(),
                    id: id.into(),
                    at: start as usize,
                    data,
                });
            }
        }
        at = next as usize;
        if next == u32::MAX || at >= d.len() {
            break;
        }
    }
    (out, cut)
}

/// `count` numbers from `at` on.
fn numbers(d: &[u8], at: usize, count: usize) -> Vec<u32> {
    (0..count).map_while(|i| u32(d, at + i * 4)).collect()
}

/// Where the text of each stretch ends (in characters) and the record of its style.
fn spans<'a>(chunks: &[Chunk<'a>], name: &[u8; 4], text_at: usize) -> Vec<(usize, &'a [u8])> {
    let mut out = Vec::new();
    for c in chunks.iter().filter(|c| c.name == *name) {
        let n = usize::from(u16(c.data, 0).unwrap_or(0));
        for i in 0..n {
            let (Some(end), Some(style)) = (u32(c.data, 8 + i * 4), u16(c.data, 8 + n * 4 + i * 2))
            else {
                break;
            };
            let end = (end as usize).saturating_sub(text_at) / 2;
            out.push((end, body(c.data, style.into())));
        }
        if out.len() > MAX_SPANS {
            break;
        }
    }
    out.sort_by_key(|s| s.0);
    out
}

/// What is inside a record that starts with its own length.
fn body(d: &[u8], at: usize) -> &[u8] {
    let len = u32(d, at).unwrap_or(0) as usize;
    part(d, at.saturating_add(4), len.saturating_sub(4))
}

struct Reader {
    fonts: Vec<String>,
    colors: Vec<u32>,
    /// The text styles of the file.
    styles: Vec<(CharStyle, ParaStyle)>,
    /// Bytes of style records still to be read.
    left: Cell<usize>,
    odd_tabs: Cell<u32>,
    runs: Cell<usize>,
}

pub(crate) fn read(d: &[u8]) -> Text {
    let (chunks, truncated) = chunks(d);
    let find = |name: &[u8; 4], id: Option<usize>| {
        let mut named = chunks.iter().filter(|c| c.name == *name);
        named
            .find(|c| id.is_none_or(|id| id == c.id))
            .map(|c| c.data)
    };
    let Some(text) = chunks.iter().find(|c| c.name == *b"TEXT") else {
        return Text {
            truncated: true,
            ..Text::default()
        };
    };
    let units: Vec<u16> = (0..text.data.len() / 2)
        .map_while(|i| u16(text.data, i * 2))
        .collect();
    let ids = find(b"SYID", None).map_or(Vec::new(), |d| {
        numbers(d, 8, u32(d, 4).unwrap_or(0) as usize)
    });
    let lengths = find(b"STRS", None).map_or(Vec::new(), |d| {
        let skip = u32(d, 4).unwrap_or(0) as usize;
        numbers(d, skip.saturating_add(4), u32(d, 0).unwrap_or(0) as usize)
    });
    let sizes = find(b"MCLD", None).map_or(Vec::new(), frames);
    let mut reader = Reader {
        fonts: find(b"FONT", None).map_or(Vec::new(), fonts),
        colors: find(b"PL  ", None).map_or(Vec::new(), colors),
        styles: Vec::new(),
        left: Cell::new(MAX_STYLES),
        odd_tabs: Cell::new(0),
        runs: Cell::new(0),
    };
    reader.styles = find(b"STSH", Some(1)).map_or(Vec::new(), |d| reader.styles(d));
    let letters = spans(&chunks, b"FDPC", text.at);
    let paras = spans(&chunks, b"FDPP", text.at);

    let left = Cell::new(MAX_SHARED + d.len());
    let extra = |name: &[u8; 4], story: usize| {
        let found = find(name, Some(story)).unwrap_or(&[]);
        let rest = left.get().checked_sub(found.len());
        left.set(rest.unwrap_or(0));
        rest.map_or(&[][..], |_| found)
    };
    let mut stories = HashMap::new();
    let mut start = 0usize;
    for (i, (id, len)) in ids.iter().zip(&lengths).enumerate().take(MAX_STORIES) {
        let end = start.saturating_add(*len as usize).min(units.len());
        // Where the text of each cell of a table ends.
        let ends = extra(b"TCD ", i);
        let count = (u32(ends, 0).unwrap_or(0) as usize).saturating_add(1);
        let cells = numbers(ends, 12, count);
        let links = links(extra(b"TOKN", i));
        let mut story = Story {
            frames: sizes.get(i).cloned().unwrap_or_default(),
            ..Story::default()
        };
        let mut at = start;
        for text in units[start..end].split_inclusive(|u| *u == 13) {
            if reader.runs.get() > MAX_RUNS {
                break;
            }
            let last = at + text.len() - 1;
            let style = paras
                .get(paras.partition_point(|s| s.0 <= last))
                .map_or(&[][..], |s| s.1);
            let style = reader.para(style);
            story.paras.push(Para {
                runs: reader.runs(text, at, &letters, style.base, start, &links),
                style,
                cell: cells.partition_point(|e| (*e as usize) < at - start),
            });
            at = last + 1;
        }
        start = end;
        stories.insert(*id, story);
    }
    let missing = start < units.len()
        || ids.len() != lengths.len()
        || reader.left.get() == 0
        || left.get() == 0
        || reader.runs.get() > MAX_RUNS;
    Text {
        stories,
        tabs: reader.odd_tabs.get(),
        truncated: truncated || missing,
    }
}

impl Reader {
    /// The styles come in pairs: letters, then the paragraph.
    fn styles(&self, d: &[u8]) -> Vec<(CharStyle, ParaStyle)> {
        let offsets = numbers(d, 20, u32(d, 4).unwrap_or(0) as usize);
        let style = |at: &u32| body(d, (*at as usize).saturating_add(22));
        offsets
            .chunks(2)
            .map(|pair| {
                let letters = self.letters(CharStyle::default(), style(&pair[0]));
                let para = pair.get(1).map_or(&[][..], style);
                (letters, self.para_from(ParaStyle::default(), para))
            })
            .collect()
    }

    fn spend(&self, d: &[u8]) -> bool {
        let left = self.left.get();
        self.left.set(left.saturating_sub(d.len()));
        left >= d.len()
    }

    /// The letters of one paragraph, cut where their style or link changes.
    fn runs(
        &self,
        text: &[u16],
        mut at: usize,
        letters: &[(usize, &[u8])],
        base: usize,
        story: usize,
        links: &[(usize, usize, Arc<str>)],
    ) -> Vec<Run> {
        let base = self.styles.get(base).or(self.styles.first());
        let base = base.map_or(CharStyle::default(), |s| s.0.clone());
        let mut out = Vec::new();
        let end = at + text.len();
        let text = text.strip_suffix(&[13]).unwrap_or(text);
        let mut span = letters.partition_point(|s| s.0 <= at);
        let first = at;
        while at < end {
            let (mut stop, style) = letters.get(span).map_or((end, &[][..]), |s| *s);
            span += 1;
            if stop <= at {
                continue;
            }
            stop = stop.min(end);
            let style = self.letters(base.clone(), style);
            while at < stop {
                let here = at - story;
                // The link that starts last before here, and the next one.
                let after = links.partition_point(|l| l.0 <= here);
                let link = links[..after].last().filter(|l| here < l.1);
                let start = links.get(after).map_or(usize::MAX, |l| l.0);
                let edge = link.map_or(start, |l| start.min(l.1));
                let next = edge.saturating_add(story).min(stop);
                let units = part_of(text, at - first, next - first);
                // The style of the mark at its end gives an empty paragraph its height.
                if !units.is_empty() || out.is_empty() {
                    out.push(Run {
                        text: String::from_utf16_lossy(units),
                        style: style.clone(),
                        link: link.map(|l| l.2.clone()),
                    });
                }
                at = next;
            }
        }
        self.runs.set(self.runs.get() + out.len());
        out
    }

    fn letters(&self, mut s: CharStyle, d: &[u8]) -> CharStyle {
        if !self.spend(d) {
            return s;
        }
        for b in blocks(d) {
            // Property numbers of this stream are 0x200 and up.
            match b.id & 0xFF {
                0x00 => s.special = b.int() as u8,
                0x02 => s.bold = b.on(),
                0x03 => s.italic = b.on(),
                0x04 => s.outline = b.on(),
                0x05 => s.shadow = b.on(),
                0x0C => s.size = (f64::from(b.int()) / EMU).clamp(0.5, 2000.0),
                0x0F => s.script = b.int() as u8,
                0x12 => s.lang = b.int() as u16,
                0x13 => s.small_caps = b.on(),
                0x14 => s.all_caps = b.on(),
                0x16 => s.emboss = b.on(),
                0x17 => s.engrave = b.on(),
                0x1E => s.underline = b.int() as u8,
                0x1F => s.tracking = (f64::from(b.int()) / 10.0).clamp(10.0, 1000.0),
                0x20 => s.scale = (f64::from(b.int()) / 10.0).clamp(10.0, 1000.0),
                0x24 => {
                    if let Some(font) = self.font(&b) {
                        s.font = font;
                    }
                }
                // Publisher 98 and 2000 write the colour itself, later ones its number in a list.
                0x2E => s.color = old::color(b.int()),
                0x44 => {
                    if let Some(c) = b.inner().find(|c| c.id & 0xFF == 0)
                        && let Some(c) = self.colors.get(c.int() as usize)
                    {
                        s.color = *c;
                    }
                }
                _ => {}
            }
        }
        s
    }

    /// The font for Latin letters out of a list with one for each script.
    fn font(&self, b: &Block<'_>) -> Option<String> {
        let first = b.inner().next()?;
        // The number itself, or inside one more property.
        let n = first.inner().next().unwrap_or(first).int();
        self.fonts.get(n as usize).cloned()
    }

    fn para(&self, d: &[u8]) -> ParaStyle {
        let base = blocks(d).find(|b| b.id & 0xFF == 0x19);
        let base = base.map_or(0, |b| b.int() as usize);
        let from = self.styles.get(base).or(self.styles.first());
        let from = from.map_or(ParaStyle::default(), |s| s.1.clone());
        self.para_from(ParaStyle { base, ..from }, d)
    }

    fn para_from(&self, mut s: ParaStyle, d: &[u8]) -> ParaStyle {
        if !self.spend(d) {
            return s;
        }
        let points = |b: &Block<'_>| f64::from(b.signed()) / EMU;
        let mut list = s.list.unwrap_or_default();
        let mut listed = s.list.is_some();
        for b in blocks(d) {
            match b.id & 0xFF {
                0x04 => {
                    s.align = match b.int() & 0xFF {
                        0 => Align::Left,
                        1 => Align::Right,
                        2 => Align::Center,
                        _ => Align::Justify,
                    }
                }
                0x08 => s.initial.0 = b.int(),
                0x2D => s.initial.1 = b.int(),
                0x0C => s.first = points(&b),
                0x0D => s.left = points(&b),
                0x0E => s.right = points(&b),
                0x12 => s.before = points(&b),
                0x13 => s.after = points(&b),
                0x15 => list.restart = Some(b.int()),
                0x32 => {
                    let stops = b.inner().filter(|b| b.id & 0xFF == 0x28);
                    let stops = stops.flat_map(|b| b.inner());
                    s.tabs = stops
                        .filter_map(|t| {
                            let mut parts = t.inner();
                            let at = points(&parts.next()?);
                            let more = u32::from(parts.next().is_some());
                            self.odd_tabs.set(self.odd_tabs.get() + more);
                            Some(at)
                        })
                        .take(100)
                        .collect();
                }
                0x34 => {
                    let v = f64::from(b.int() & !7) / 8.0 / EMU;
                    s.spacing = match b.int() & 3 {
                        1 => Some(Spacing::Points(v)),
                        // One line is written as twelve points.
                        2 => Some(Spacing::Lines(v / 12.0)),
                        _ => None,
                    };
                }
                0x57 => {
                    listed = false;
                    for b in b.inner().filter(|b| b.id & 0xFF < 2) {
                        listed = true;
                        match b.id & 0xFF {
                            0 => list.numbering = b.int() as u8,
                            _ => list.bullet = char::from_u32(b.int()).filter(|c| *c != '\0'),
                        }
                    }
                }
                0x58 => list.around = b.int() as u8,
                _ => {}
            }
        }
        s.list = listed.then_some(list);
        s
    }
}

fn part_of(d: &[u16], from: usize, to: usize) -> &[u16] {
    let to = to.min(d.len());
    &d[from.min(to)..to]
}

fn fonts(d: &[u8]) -> Vec<String> {
    let offsets = numbers(d, 20, u32(d, 4).unwrap_or(0) as usize);
    offsets
        .iter()
        .map(|at| {
            let at = (*at as usize).saturating_add(20);
            let len = usize::from(u16(d, at).unwrap_or(0)).min(MAX_NAME) * 2;
            wide(part(d, at.saturating_add(2), len))
        })
        .collect()
}

/// The colours of the text, as the drawing records write them.
fn colors(d: &[u8]) -> Vec<u32> {
    let mut at = 12;
    (0..u32(d, 0).unwrap_or(0))
        .map_while(|_| {
            let d = d.get(at..)?;
            at += (u32(d, 0)? as usize).max(4);
            let color = blocks(body(d, 0)).find(|b| b.id & 0xFF == 1);
            Some(color.map_or(0, |c| c.int()))
        })
        .collect()
}

/// Reads records that start with their own length, one after the other.
struct Records<'a>(&'a [u8]);

impl<'a> Records<'a> {
    fn next(&mut self) -> Option<&'a [u8]> {
        let len = (u32(self.0, 0)? as usize).max(4);
        let record = body(self.0, 0);
        self.0 = self.0.get(len..)?;
        Some(record)
    }
    fn number(&mut self) -> Option<u32> {
        let n = u32(self.0, 0)?;
        self.0 = &self.0[4..];
        Some(n)
    }
}

/// The sizes of the frames of every story.
fn frames(d: &[u8]) -> Vec<Vec<(f64, f64)>> {
    let mut out = Vec::new();
    let skip = u32(d, 4).map_or(usize::MAX, |n| (n as usize).saturating_mul(4) + 8);
    let mut r = Records(d.get(skip..).unwrap_or(&[]));
    for _ in 0..u32(d, 0).unwrap_or(0) {
        let mut sizes = Vec::new();
        let Some(n) = r.next().and_then(|_| r.number()) else {
            break;
        };
        for _ in 0..n {
            let Some(frame) = r.next() else { break };
            let size = |id| {
                let found = blocks(frame).find(|b| b.id & 0xFF == id);
                found.map_or(0.0, |b| f64::from(b.int()) / EMU)
            };
            sizes.push((size(4), size(5)));
        }
        out.push(sizes);
    }
    out
}

/// The links of a story: first letter, end, address. The address is empty for those that lead to
/// another page or to a file.
fn links(d: &[u8]) -> Vec<(usize, usize, Arc<str>)> {
    let read = || {
        let n = u32(d, 0)? as usize;
        let starts = numbers(d, 12, n);
        let mut r = Records(d.get(n.checked_mul(4)?.checked_add(16)?..)?);
        let lengths: Vec<u32> = (0..n).map_while(|_| Some(number(r.next()?, 1))).collect();
        let which: Vec<u32> = (0..n).map_while(|_| Some(number(r.next()?, 0))).collect();
        let strings = r.0.get(20..)?;
        let address = |i: u32| {
            let at = u32(strings, (i as usize).checked_mul(4)?)? as usize;
            let len = usize::from(u16(strings, at)?) * 2;
            let s = wide(part(strings, at + 2, len.min(4096)));
            let kind: String = s.chars().take(8).collect::<String>().to_lowercase();
            let known = ["http://", "https://", "mailto:", "ftp://"];
            known.iter().any(|k| kind.starts_with(k)).then(|| s.into())
        };
        let all = starts.iter().zip(&lengths).zip(&which);
        let found = all.map(|((start, len), i)| {
            let start = *start as usize;
            (
                start,
                start.saturating_add(*len as usize),
                address(*i).unwrap_or_else(|| "".into()),
            )
        });
        let mut found: Vec<_> = found.take(10_000).collect();
        found.sort_by_key(|l| l.0);
        Some(found)
    };
    read().unwrap_or_default()
}

/// The property with this number.
fn number(d: &[u8], id: u16) -> u32 {
    let found = blocks(d).find(|b| b.id & 0xFF == id);
    found.map_or(0, |b| b.int())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(id: u8, v: u32) -> Vec<u8> {
        [&[id, 0x22][..], &v.to_le_bytes()].concat()
    }
    fn list(id: u8, items: &[Vec<u8>]) -> Vec<u8> {
        let d = items.concat();
        [&[id, 0x8A][..], &(d.len() as u32 + 4).to_le_bytes(), &d].concat()
    }
    fn record(items: &[Vec<u8>]) -> Vec<u8> {
        list(0, items)[2..].to_vec()
    }
    fn words(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
    /// Stretches of text: where they end in the stream, and their styles.
    fn plc(spans: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let n = spans.len();
        let mut o = vec![n as u8, 0, 0, 0, 0, 0, 0, 0];
        o.extend(spans.iter().flat_map(|s| s.0.to_le_bytes()));
        let mut at = o.len() + n * 2;
        for s in spans {
            o.extend((at as u16).to_le_bytes());
            at += s.1.len();
        }
        o.extend(spans.iter().flat_map(|s| s.1.clone()));
        o
    }

    fn sample() -> Vec<u8> {
        let text = "One two\rThree\rNext\r";
        let first = 0x200;
        let end = |chars: u32| first + chars * 2;
        let sizes = record(&[int(4, 1_270_000), int(5, 635_000)]);
        // One paragraph style with its letters: 12 points, centred.
        let style = [&[0, 0][..], &record(&[int(0x0C, 152_400)])].concat();
        let para = [&[0, 0][..], &record(&[int(4, 2)])].concat();
        let mut styles = words(&[0, 2, 0, 0, 0, 8, 8 + style.len() as u32]);
        styles.extend([style, para].concat());
        let mut fonts = words(&[0, 1, 0, 0, 0, 4]);
        fonts.extend([5, 0]);
        fonts.extend(wide("Arial"));
        let address = "https://example.org/";
        let mut links = words(&[1, 12, 0x1_FFFF, 4, 7]);
        links.extend(record(&[int(1, 3)]));
        links.extend(record(&[int(0, 0)]));
        links.extend(words(&[0, 1, 0, 0, 0, 4]));
        links.extend([address.len() as u8, 0]);
        links.extend(wide(address));
        let chunks: Vec<(&[u8; 4], u16, Vec<u8>)> = vec![
            (b"TEXT", 0, wide(text)),
            (b"SYID", 0, words(&[0, 2, 7, 9])),
            (b"STRS", 0, words(&[2, 8, 0xFF, 14, 5])),
            (b"STSH", 1, styles),
            (b"FONT", 0, fonts),
            (
                b"PL  ",
                0,
                [words(&[1, 0, 0]), record(&[int(1, 0x0800_0002)])].concat(),
            ),
            (
                b"FDPC",
                0,
                plc(&[
                    (end(3), record(&[int(2, 1), list(0x44, &[int(0, 0)])])),
                    (end(19), record(&[list(0x24, &[list(0, &[int(0, 0)])])])),
                ]),
            ),
            (
                b"FDPP",
                0,
                plc(&[
                    (end(8), record(&[int(0x0C, 127_000), int(0x34, 1_524_002)])),
                    (end(19), record(&[list(0x57, &[int(0, 3)]), int(0x58, 2)])),
                ]),
            ),
            (
                b"MCLD",
                0,
                [words(&[1, 0]), record(&[]), words(&[1]), sizes].concat(),
            ),
            (b"TOKN", 0, links),
        ];
        let mut d = vec![0; 0x200];
        d[0x18..0x20].copy_from_slice(&[0, 0, 10, 0, 255, 255, 255, 255]);
        for (i, (name, id, data)) in chunks.iter().enumerate() {
            let e = 0x20 + i * 24;
            d[e + 2..e + 6].copy_from_slice(&name[..]);
            d[e + 6..e + 8].copy_from_slice(&id.to_le_bytes());
            let place = words(&[d.len() as u32, data.len() as u32]);
            d[e + 16..e + 24].copy_from_slice(&place);
            d.extend(data);
        }
        d
    }

    #[test]
    fn stories_with_styles() {
        let d = sample();
        let got = read(&d);
        assert!(!got.truncated);
        let paras = &got.stories[&7].paras;
        let texts: Vec<Vec<&str>> = paras
            .iter()
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
            .collect();
        assert_eq!(texts, [vec!["One", " ", "two"], vec!["Three"]]);
        let one = &paras[0].runs[0].style;
        assert_eq!((one.bold, one.size, one.color), (true, 12.0, 0x0800_0002));
        let two = &paras[0].runs[2];
        assert_eq!((two.style.bold, &two.style.font[..]), (false, "Arial"));
        assert_eq!(two.link.as_deref(), Some("https://example.org/"));
        let style = &paras[0].style;
        assert_eq!((style.align, style.first), (Align::Center, 10.0));
        assert_eq!(style.spacing, Some(Spacing::Lines(1.25)));
        let list = paras[1].style.list.unwrap();
        assert_eq!((list.numbering, list.around, list.bullet), (3, 2, None));
        assert_eq!(got.stories[&7].frames, [(100.0, 50.0)]);
        assert_eq!(got.stories[&9].paras.len(), 1);
    }

    #[test]
    fn many_lists_in_the_same_place() {
        const N: u32 = 4000;
        let mut d = vec![0; 4 << 20];
        let end = d.len() as u32;
        // Read as links, the whole stream has many of them.
        d[..4].copy_from_slice(&500_000u32.to_le_bytes());
        d[0x18..0x20].copy_from_slice(&[0, 0, 0, 0, 255, 255, 255, 255]);
        d[0x1A..0x1C].copy_from_slice(&(N as u16 + 3).to_le_bytes());
        let ids: Vec<u32> = [0, N].into_iter().chain(0..N).collect();
        let lengths = [vec![N, 0], vec![1; N as usize]].concat();
        let own = [
            (b"TEXT", vec![0x0078_0078; N as usize / 2]),
            (b"SYID", ids),
            (b"STRS", lengths),
        ];
        let mut at = 0x20 + 24 * (N as usize + 3);
        let mut entry = |i: usize, name: &[u8; 4], id: u16, start: u32, len: u32| {
            let e = 0x20 + i * 24;
            d[e + 2..e + 6].copy_from_slice(name);
            d[e + 6..e + 8].copy_from_slice(&id.to_le_bytes());
            d[e + 16..e + 24].copy_from_slice(&words(&[start, len]));
        };
        for i in 0..N {
            entry(i as usize, b"TOKN", i as u16, 0, end);
        }
        let mut data = Vec::new();
        for (i, (name, v)) in own.into_iter().enumerate() {
            let v = words(&v);
            entry(N as usize + i, name, 0, at as u32, v.len() as u32);
            at += v.len();
            data.extend(v);
        }
        d[at - data.len()..at].copy_from_slice(&data);
        let got = read(&d);
        assert_eq!((got.stories.len(), got.truncated), (N as usize, true));
    }

    #[test]
    fn damaged_text() {
        let d = sample();
        for n in 0..d.len() {
            read(&d[..n]);
            let mut e = d.clone();
            e[n] ^= 0xFF;
            read(&e);
        }
    }
}
