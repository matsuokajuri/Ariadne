//! 一页笔记的内容。第三、五版是一层层、一笔笔直接写下来的；第六版是一块块带编号的记录，
//! 图层、分组、笔画、文字各是一块，删掉的也留着位置。

use std::collections::HashMap;

use super::{Dot, Page, Para, Stroke, heights, tint};

type Id = (u8, u64);

const HEAD: usize = 43;
const MOST: usize = 4_000_000;

pub fn read(b: &[u8]) -> Option<Page> {
    let version = b.get(32)?;
    let rest = b.get(HEAD..)?;
    match version {
        b'3' => old(rest, false),
        b'5' => old(rest, true),
        b'6' => Some(new(rest)),
        _ => None,
    }
}

/// 小端的数。
struct Take<'a>(&'a [u8]);

impl<'a> Take<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (own, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(own)
    }

    fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.first_chunk().copied()
    }

    fn long(&mut self) -> Option<u32> {
        self.fixed().map(u32::from_le_bytes)
    }

    fn real(&mut self) -> Option<f64> {
        let v = f64::from(f32::from_le_bytes(self.fixed()?));
        Some(if v.is_finite() { v } else { 0.0 })
    }

    fn double(&mut self) -> Option<f64> {
        let v = f64::from_le_bytes(self.fixed()?);
        Some(if v.is_finite() { v } else { 0.0 })
    }

    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for k in 0..10 {
            let [x] = self.fixed()?;
            v |= u64::from(x & 0x7F) << (7 * k);
            if x & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    fn id(&mut self) -> Option<Id> {
        let [a] = self.fixed()?;
        Some((a, self.varint()?))
    }
}

fn old(b: &[u8], wider: bool) -> Option<Page> {
    let mut t = Take(b);
    let mut p = Page::default();
    let mut left = MOST;
    let mut go = || -> Option<()> {
        for _ in 0..t.long()? {
            for _ in 0..t.long()? {
                let (tool, color) = (t.long()?, t.long()?);
                t.long()?;
                let size = t.real()?;
                if wider {
                    t.long()?;
                }
                let n = t.long()? as usize;
                left = left.checked_sub(n)?;
                let mut s = Stroke {
                    tool,
                    color,
                    size,
                    ..Stroke::default()
                };
                for _ in 0..n {
                    s.dots.push(Dot {
                        x: t.real()?,
                        y: t.real()?,
                        speed: t.real()?,
                        lean: t.real()?,
                        width: t.real()?,
                        press: t.real()?,
                    });
                }
                p.strokes.push(s);
            }
        }
        Some(())
    };
    p.torn = go().is_none();
    Some(p)
}

// ---------------------------------------------------------------- 第六版

/// 一项的值。
#[derive(Clone, Copy)]
enum Item<'a> {
    Id(Id),
    Byte(u8),
    Long(u32),
    Double(f64),
    Part(&'a [u8]),
}

/// 一块里带编号的各项。
struct Items<'a>(Take<'a>);

impl<'a> Iterator for Items<'a> {
    type Item = (u64, Item<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let tag = self.0.varint()?;
        let own = match tag & 15 {
            0xF => Item::Id(self.0.id()?),
            0xC => {
                let n = self.0.long()? as usize;
                Item::Part(self.0.bytes(n)?)
            }
            8 => Item::Double(self.0.double()?),
            4 => Item::Long(self.0.long()?),
            1 => Item::Byte(self.0.fixed::<1>()?[0]),
            _ => return None,
        };
        Some((tag >> 4, own))
    }
}

/// 一块里编号 `n` 的那一项。
struct Block<'a>(Vec<(u64, Item<'a>)>);

impl<'a> Block<'a> {
    fn new(b: &'a [u8]) -> Self {
        Block(Items(Take(b)).collect())
    }

    fn get(&self, n: u64) -> Option<Item<'a>> {
        self.0.iter().find(|i| i.0 == n).map(|i| i.1)
    }

    fn id(&self, n: u64) -> Option<Id> {
        match self.get(n)? {
            Item::Id(v) => Some(v),
            _ => None,
        }
    }

    fn long(&self, n: u64) -> Option<u32> {
        match self.get(n)? {
            Item::Long(v) => Some(v),
            _ => None,
        }
    }

    fn real(&self, n: u64) -> Option<f64> {
        let v = f64::from(f32::from_bits(self.long(n)?));
        v.is_finite().then_some(v)
    }

    fn part(&self, n: u64) -> Option<&'a [u8]> {
        match self.get(n)? {
            Item::Part(v) => Some(v),
            _ => None,
        }
    }

    /// 带着改动时间的一项，真正的值是第二个。
    fn latest(&self, n: u64) -> Option<Block<'a>> {
        self.part(n).map(Block::new)
    }
}

/// 图层或者分组。
#[derive(Default)]
struct Group {
    up: Option<Id>,
    hidden: bool,
    /// 跟着哪个字、横着挪了多少。
    anchor: Option<Id>,
    x: f64,
}

/// 一段字：编号从哪里起、接在哪个字后面、写了什么（删掉的只有长度）。
struct Run {
    id: Id,
    after: Id,
    text: Vec<Option<char>>,
}

fn new(mut b: &[u8]) -> Page {
    let mut p = Page {
        middle: true,
        ..Page::default()
    };
    let mut groups: HashMap<Id, Group> = HashMap::new();
    let mut lines: Vec<(Id, Stroke)> = Vec::new();
    let mut letters: Vec<(Id, char)> = Vec::new();
    let mut styles: HashMap<Id, u8> = HashMap::new();
    let mut left = MOST;
    while let Some((head, rest)) = b.split_first_chunk::<8>() {
        let size = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let Some((own, rest)) = rest.split_at_checked(size) else {
            p.torn = true;
            break;
        };
        b = rest;
        let version = head[6];
        let k = Block::new(own);
        match head[7] {
            1 => {
                let up = k.part(4).and_then(|p| Block::new(p).id(1));
                if let Some(id) = k.id(2) {
                    groups.entry(id).or_default().up = up;
                }
            }
            2 => {
                let Some(id) = k.id(1) else { continue };
                let g = groups.entry(id).or_default();
                let shown = k.latest(3).and_then(|b| b.get(2));
                g.hidden = matches!(shown, Some(Item::Byte(0)));
                g.anchor = k.latest(7).and_then(|b| b.id(2));
                g.x = k.latest(10).and_then(|b| b.real(2)).unwrap_or(0.0);
            }
            4 => {
                // 分组挂在哪里，这里也写着。
                let own = k.part(6).and_then(|v| v.get(1..));
                let node = own.and_then(|v| Block::new(v).id(2));
                if let (Some(node), Some(up)) = (node, k.id(1)) {
                    groups.entry(node).or_default().up.get_or_insert(up);
                }
            }
            3 => {
                let own = k.part(6).and_then(|v| v.get(1..));
                p.marks.extend(own.and_then(marked).into_iter().flatten());
            }
            5 => {
                let own = k.part(6).and_then(|v| v.get(1..));
                let line = own.and_then(|v| stroke(v, version, &mut left));
                if let (Some(line), Some(up)) = (line, k.id(1)) {
                    lines.push((up, line));
                }
            }
            7 => {
                if let Some(own) = k.part(2) {
                    let own = Block::new(own);
                    letters = own.part(1).map(ordered).unwrap_or_default();
                    styles = own.part(2).map(looks).unwrap_or_default();
                }
                if let Some(at) = k.part(3) {
                    let mut at = Take(at);
                    p.text_at = [at.double().unwrap_or(0.0), at.double().unwrap_or(0.0)];
                }
                p.text_wide = k.real(4).unwrap_or(936.0);
            }
            _ => {}
        }
    }
    // 每段以前一个换行的编号认样式。
    let first = styles.get(&(0, 0)).copied().unwrap_or(1);
    let mut paras = vec![Para {
        style: first,
        text: String::new(),
    }];
    let mut where_is: HashMap<Id, usize> = HashMap::new();
    for (id, c) in &letters {
        if *c == '\n' {
            paras.push(Para {
                style: styles.get(id).copied().unwrap_or(1),
                text: String::new(),
            });
        } else if let Some(p) = paras.last_mut() {
            p.text.push(*c);
        }
        where_is.insert(*id, paras.len() - 1);
    }
    if letters.is_empty() {
        paras.clear();
    }
    let tops = heights(&paras, p.text_at[1]);
    let place = |id: Id| -> f64 {
        match id {
            (0, 0xFFFF_FFFF_FFFE) => tops.first().copied().unwrap_or(0.0),
            (0, 0xFFFF_FFFF_FFFF) => tops.last().copied().unwrap_or(0.0),
            id => where_is.get(&id).map_or(0.0, |i| tops[*i]),
        }
    };
    for (up, mut s) in lines {
        let mut now = Some(up);
        let mut hidden = false;
        for _ in 0..40 {
            let Some(g) = now.and_then(|id| groups.get(&id)) else {
                break;
            };
            hidden |= g.hidden;
            if let Some(a) = g.anchor {
                s.at[0] += g.x;
                s.at[1] += place(a);
            }
            now = g.up;
        }
        if !hidden {
            p.strokes.push(s);
        }
    }
    p.text = paras;
    p
}

fn stroke(b: &[u8], version: u8, left: &mut usize) -> Option<Stroke> {
    let k = Block::new(b);
    let dots = k.part(5)?;
    let size = match k.get(3) {
        Some(Item::Double(v)) => v,
        _ => 2.0,
    };
    let mut s = Stroke {
        tool: k.long(1)?,
        color: k.long(2)?,
        own: k.long(8).map(tint),
        size,
        ..Stroke::default()
    };
    let one = if version >= 2 { 14 } else { 24 };
    let n = dots.len() / one;
    *left = left.checked_sub(n)?;
    let turn = std::f64::consts::TAU;
    for d in dots.chunks_exact(one) {
        let mut t = Take(d);
        let (x, y) = (t.real()?, t.real()?);
        s.dots.push(if version >= 2 {
            let [speed, width] = [t.fixed()?, t.fixed()?].map(|v| f64::from(u16::from_le_bytes(v)));
            let [lean, press] = t.fixed()?;
            Dot {
                x,
                y,
                speed: speed / 4.0,
                lean: f64::from(lean) * turn / 255.0,
                width: width / 4.0,
                press: f64::from(press) / 255.0,
            }
        } else {
            Dot {
                x,
                y,
                speed: t.real()?,
                lean: t.real()?,
                width: t.real()?,
                press: t.real()?,
            }
        });
    }
    Some(s)
}

/// 在 PDF 的字上标的颜色：几块方框。
fn marked(b: &[u8]) -> Option<Vec<([f64; 4], [u8; 4])>> {
    let k = Block::new(b);
    let base = super::paint(k.long(4)?);
    let color = k.long(10).map(tint);
    let color = color.unwrap_or([base[0], base[1], base[2], 255]);
    let mut t = Take(k.part(6)?);
    let mut out = Vec::new();
    for _ in 0..t.varint()?.min(10_000) {
        let own = [t.double()?, t.double()?, t.double()?, t.double()?];
        out.push((own, color));
    }
    Some(out)
}

/// 页上的字，照先后排好。每一段接在另一个字后面，同一处接了几段的，后写的在前。
fn ordered(b: &[u8]) -> Vec<(Id, char)> {
    let mut runs: Vec<Run> = Vec::new();
    let mut read = || -> Option<()> {
        let inner = Block::new(b).part(1)?;
        let mut t = Take(inner);
        for _ in 0..t.varint()? {
            // 每一段是编号为零的一小块。
            t.varint()?;
            let n = t.long()? as usize;
            let k = Block::new(t.bytes(n)?);
            let (id, after) = (k.id(2)?, k.id(3)?);
            let gone = k.long(5).unwrap_or(0) as usize;
            let mut text = vec![None; gone.min(MOST)];
            if let Some(own) = k.part(6) {
                let mut s = Take(own);
                let size = s.varint()? as usize;
                s.fixed::<1>()?;
                let own = String::from_utf8_lossy(s.bytes(size)?).into_owned();
                // 后面跟着数的是“从这里起加粗”之类的记号，占一个编号，不是字。
                if own.is_empty() && !s.0.is_empty() {
                    text.push(None);
                }
                text.extend(own.chars().map(Some));
            }
            runs.push(Run { id, after, text });
        }
        Some(())
    };
    read();
    // 每个字后面另外接着哪几段。
    let mut next: HashMap<Id, Vec<usize>> = HashMap::new();
    for (i, r) in runs.iter().enumerate() {
        next.entry(r.after).or_default().push(i);
    }
    for all in next.values_mut() {
        // 从后往前取，所以小的在前。
        all.sort_by_key(|i| (runs[*i].id.1, runs[*i].id.0));
    }
    let mut out = Vec::new();
    // 正在走的：哪一段、走到第几个字。
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let begin = next.remove(&(0, 0)).unwrap_or_default();
    stack.extend(begin.into_iter().map(|i| (i, 0)));
    while let Some((i, at)) = stack.pop() {
        let r = &runs[i];
        let Some(c) = r.text.get(at) else { continue };
        let id = (r.id.0, r.id.1 + at as u64);
        out.extend(c.map(|c| (id, c)));
        // 这一段接下去的字，编号比后来插进来的小。
        stack.push((i, at + 1));
        let more = next.remove(&id).unwrap_or_default();
        stack.extend(more.into_iter().map(|i| (i, 0)));
    }
    out
}

/// 每一段什么样式。
fn looks(b: &[u8]) -> HashMap<Id, u8> {
    let mut out = HashMap::new();
    let mut read = || -> Option<()> {
        let mut t = Take(Block::new(b).part(1)?);
        for _ in 0..t.varint()? {
            let id = t.id()?;
            // 改动的时间。
            t.varint()?;
            t.id()?;
            t.varint()?;
            let n = t.long()? as usize;
            let own = t.bytes(n)?;
            out.insert(id, *own.get(1)?);
        }
        Some(())
    };
    read();
    out
}
