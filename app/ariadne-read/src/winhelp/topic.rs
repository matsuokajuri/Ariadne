//! 主题：一条条记录连成一串，标题一条，正文的每一段一条。
//!
//! 每条记录分两半：一半是字，一段段隔开；一半是格式，和字轮流读。

use super::store::{PIECE, Phrases, Store, line, u16_at, u32_at};

/// 全部主题解开以后最多这么大。
const MOST: usize = 256 << 20;
/// 一行表格最多几列。
const COLUMNS: usize = 32;

#[derive(Default)]
pub struct Topic {
    pub title: Vec<u8>,
    /// 标题那条记录在哪儿：3.0 的链接用它认。
    pub pos: u32,
    /// 前面有几块、几个字：3.1 起的链接用它认。
    pub offset: u32,
    pub parts: Vec<Part>,
}

/// 一条正文：普通的一段段，或表格的一行。
pub struct Part {
    pub offset: u32,
    pub columns: Vec<Column>,
    /// 每一段在第几列；不是表格的都是 0。
    pub paras: Vec<(usize, Para)>,
    /// 列宽按比例，不是固定的。
    pub loose: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Column {
    pub gap: i16,
    pub width: i16,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Side {
    #[default]
    Left,
    Center,
    Right,
}

/// 段落的样子，长度的单位看字体表是哪一种。
#[derive(Clone, Default)]
pub struct Look {
    pub above: i32,
    pub below: i32,
    pub line: i32,
    pub left: i32,
    pub right: i32,
    pub first: i32,
    pub frame: u8,
    pub tabs: Vec<(i32, Side)>,
    pub side: Side,
    /// 不自动换行。
    pub whole: bool,
}

#[derive(Default)]
pub struct Para {
    pub look: Look,
    pub runs: Vec<Run>,
}

pub enum Run {
    Text {
        text: Vec<u8>,
        font: Option<u16>,
        link: Option<Link>,
    },
    Break,
    Tab,
    /// 不换行的空格。
    Space,
    Picture {
        which: Which,
        /// 靠左、靠右的，字绕着它排。
        side: Option<Side>,
        link: Option<Link>,
    },
    /// 按钮、播放器之类，和这时用的字体。
    Object(Vec<u8>, Option<u16>),
}

pub enum Which {
    Number(u16),
    Own(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Hash(u32),
    Macro(Vec<u8>),
    /// 去别的帮助文件。
    Away,
}

/// 一条记录。
struct Entry<'a> {
    kind: u8,
    form: &'a [u8],
    text: Vec<u8>,
    pos: u32,
    block: u32,
}

/// 全部主题；`true`：后面断了，只读到前面的。
pub fn read(s: &Store<'_>, minor: u16, flags: u16) -> Option<(Vec<Topic>, bool)> {
    let old = minor <= 16;
    let raw = s.file("TOPIC")?;
    let packed = !old && flags != 0;
    let size = if old || packed && flags != 4 {
        2048
    } else {
        4096
    };
    let mut buf = Vec::new();
    let mut starts = Vec::new();
    for block in raw.chunks(size) {
        starts.push(buf.len());
        let own = block.get(12..).unwrap_or(&[]);
        if packed {
            buf.extend(super::store::unpack(own, 0x4000));
        } else {
            buf.extend(own);
        }
    }
    // 不压缩的，几种算法都有人写；看每块开头记的第一条在不在这一块里。
    let strides = if packed {
        vec![0x4000]
    } else {
        vec![size, size - 12, 0x4000]
    };
    let fits = |stride: usize| {
        raw.chunks(size).enumerate().filter(move |(i, b)| {
            let first = u32_at(b, 4).unwrap_or(0) as usize;
            first >= 12 && (first - 12) / stride == *i
        })
    };
    let stride = strides.iter().rev().max_by_key(|k| fits(**k).count())?;

    let phrases = Phrases::read(s, old);
    let mut topics: Vec<Topic> = Vec::new();
    let (mut pos, mut room) = (12u32, MOST);
    // 这一块里已经过了多少个字。
    let mut chars = (0, 0);
    let mut torn = false;
    loop {
        let at = pos as usize - 12;
        let start = starts.get(at / stride).map(|s| s + at % stride);
        // 一条接到下一块去的，中间可能垫了几个零：按下一条在哪儿算出来，去掉。
        let mended = start.and_then(|i| {
            let (long, next) = (u32_at(&buf, i)? as usize, u32_at(&buf, i + 12)? as usize);
            let next = (
                if old {
                    at + next
                } else {
                    next.checked_sub(12)?
                },
                at / stride + 1,
            );
            let end = *starts.get(next.1).filter(|_| next.0 / stride == next.1)?;
            let extra = (end + next.0 % stride).checked_sub(i + long)?;
            let pad = buf.get(end.checked_sub(extra)?..end)?;
            let torn = i + long > end - extra && extra > 0 && pad.iter().all(|c| *c == 0);
            torn.then(|| [&buf[i..end - extra], &buf[end..end + next.0 % stride]].concat())
        });
        let entry = start.and_then(|i| {
            let e = mended.as_deref().or_else(|| buf.get(i..))?;
            let (long, two) = (u32_at(e, 0)? as usize, u32_at(e, 4)? as usize);
            let one = u32_at(e, 16)? as usize;
            let e = &e[..long.min(e.len())];
            let text = e.get(one..)?;
            let text = if two > text.len() {
                phrases.expand(text, two.min(PIECE).min(room))
            } else {
                text[..two].to_vec()
            };
            Some(Entry {
                kind: *e.get(20)?,
                form: e.get(21..one)?,
                text,
                pos,
                block: (at / stride) as u32,
            })
        });
        let Some(e) = entry else {
            // 一条都没有的不是帮助文件；写到一半的留下前面的。
            torn = true;
            break;
        };
        room = room.saturating_sub(e.text.len());
        if e.block != chars.0 {
            chars = (e.block, 0);
        }
        let offset = e.block << 15 | chars.1;
        if e.kind == 2 {
            topics.push(Topic {
                title: line(&e.text).to_vec(),
                pos: e.pos,
                offset,
                parts: Vec::new(),
            });
        } else if matches!(e.kind, 1 | 0x20 | 0x23) {
            let (part, n) = body(&e, offset);
            chars.1 += n;
            if topics.is_empty() {
                topics.push(Topic::default());
            }
            topics.last_mut()?.parts.push(part);
        }
        let next = u32_at(&buf, start? + 12)?;
        let to = if old { pos.wrapping_add(next) } else { next };
        if next == 0 || next == u32::MAX {
            break;
        }
        if to <= pos || room == 0 {
            torn = true;
            break;
        }
        pos = to;
    }
    (!topics.is_empty()).then_some((topics, torn))
}

/// 格式那一半：一样样按次序取，取完了就一直是 0。
struct Form<'a>(&'a [u8]);

impl<'a> Form<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n.min(self.0.len()));
        self.0 = b;
        a
    }

    fn byte(&mut self) -> u8 {
        self.take(1).first().copied().unwrap_or(0)
    }

    fn two(&mut self) -> u16 {
        u16_at(self.take(2), 0).unwrap_or(0)
    }

    fn four(&mut self) -> u32 {
        u32_at(self.take(4), 0).unwrap_or(0)
    }

    /// 小的数少占地方：最低一位说占几个字节。
    fn small(&mut self) -> u16 {
        if self.0.first().is_some_and(|b| b & 1 == 1) {
            self.two() >> 1
        } else {
            u16::from(self.byte() >> 1)
        }
    }

    fn signed(&mut self) -> i32 {
        if self.0.first().is_some_and(|b| b & 1 == 1) {
            i32::from(self.two() >> 1) - 0x4000
        } else {
            i32::from(self.byte() >> 1) - 0x40
        }
    }

    fn long(&mut self) -> i32 {
        if self.0.first().is_some_and(|b| b & 1 == 1) {
            (self.four() >> 1) as i32 - 0x4000_0000
        } else {
            i32::from(self.two() >> 1) - 0x4000
        }
    }
}

fn body(e: &Entry<'_>, offset: u32) -> (Part, u32) {
    let mut f = Form(e.form);
    let mut count = 0;
    if e.kind != 1 {
        f.long();
        count = u32::from(f.small());
    }
    let table = e.kind == 0x23;
    let (mut columns, mut loose) = (Vec::new(), false);
    if table {
        let n = usize::from(f.byte());
        loose = matches!(f.byte(), 0 | 2);
        if loose {
            f.two();
        }
        for _ in 0..n {
            let (gap, width) = (f.two() as i16, f.two() as i16);
            columns.push(Column { gap, width });
        }
        columns.truncate(COLUMNS);
    }
    let mut words = e.text.split(|c| *c == 0);
    let mut paras = Vec::new();
    while !f.0.is_empty() {
        let mut column = 0;
        if table {
            let c = f.two() as i16;
            if c < 0 {
                break;
            }
            column = usize::from(c.unsigned_abs()).min(columns.len().max(1) - 1);
            f.take(3);
        }
        f.take(if e.kind == 1 { 6 } else { 4 });
        let look = look(&mut f);
        runs(&mut f, &mut words, |runs| {
            let look = look.clone();
            paras.push((column, Para { look, runs }));
        });
        if !table {
            break;
        }
    }
    let part = Part {
        offset,
        columns,
        paras,
        loose,
    };
    (part, count)
}

fn look(f: &mut Form<'_>) -> Look {
    let bits = f.two();
    let mut l = Look::default();
    if bits & 1 != 0 {
        f.long();
    }
    let all = [
        &mut l.above,
        &mut l.below,
        &mut l.line,
        &mut l.left,
        &mut l.right,
        &mut l.first,
    ];
    for (i, to) in all.into_iter().enumerate() {
        if bits & 2 << i != 0 {
            *to = f.signed();
        }
    }
    if bits & 0x100 != 0 {
        l.frame = f.byte();
        f.two();
    }
    if bits & 0x200 != 0 {
        for _ in 0..f.signed().clamp(0, 64) {
            let v = f.small();
            let side = match v & 0x4000 != 0 {
                true => match f.small() {
                    1 => Side::Right,
                    2 => Side::Center,
                    _ => Side::Left,
                },
                false => Side::Left,
            };
            l.tabs.push((i32::from(v & 0x3FFF), side));
        }
    }
    l.side = match bits & 0xC00 {
        0x400 => Side::Right,
        0x800 => Side::Center,
        _ => Side::Left,
    };
    l.whole = bits & 0x1000 != 0;
    l
}

/// 一段字、一个格式，轮流读到完；每段结束交给 `done`。
fn runs<'t>(
    f: &mut Form<'_>,
    words: &mut impl Iterator<Item = &'t [u8]>,
    mut done: impl FnMut(Vec<Run>),
) {
    let mut own: Vec<Run> = Vec::new();
    let mut font = None;
    let mut link: Option<Link> = None;
    loop {
        if let Some(t) = words.next().filter(|t| !t.is_empty()) {
            own.push(Run::Text {
                text: t.to_vec(),
                font,
                link: link.clone(),
            });
        }
        if f.0.is_empty() {
            break;
        }
        let code = f.byte();
        match code {
            0x20 => drop(f.four()),
            0x21 => drop(f.two()),
            0x80 => font = Some(f.two()),
            0x81 => own.push(Run::Break),
            0x82 => done(std::mem::take(&mut own)),
            0x83 => own.push(Run::Tab),
            0x86..=0x88 => {
                let kind = f.byte();
                let size = f.long().max(0) as usize;
                if kind == 0x22 {
                    f.small();
                }
                let d = f.take(size);
                let link = link.clone();
                let side = match code {
                    0x87 => Some(Side::Left),
                    0x88 => Some(Side::Right),
                    _ => None,
                };
                if kind == 5 {
                    own.push(Run::Object(line(d.get(6..).unwrap_or(&[])).to_vec(), font));
                } else if let Some(own_data) = u16_at(d, 0) {
                    let which = if own_data == 0 {
                        Which::Number(u16_at(d, 2).unwrap_or(0))
                    } else {
                        Which::Own(d[2..].to_vec())
                    };
                    own.push(Run::Picture { which, side, link });
                }
            }
            0x89 => link = None,
            0x8B => own.push(Run::Space),
            0xC8 | 0xCC => {
                let n = usize::from(f.two());
                link = Some(Link::Macro(line(f.take(n)).to_vec()));
            }
            0xE0..=0xE3 | 0xE6 | 0xE7 => link = Some(Link::Hash(f.four())),
            0xEA | 0xEB | 0xEE | 0xEF => {
                let n = usize::from(f.two());
                let d = f.take(n);
                let here = matches!(d.first(), Some(0 | 1));
                let to = u32_at(d, 1).filter(|_| here);
                link = Some(to.map_or(Link::Away, Link::Hash));
            }
            0xFF => break,
            _ => {}
        }
    }
    if !own.is_empty() {
        done(own);
    }
}
