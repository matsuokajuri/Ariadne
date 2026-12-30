//! CorelDRAW 的文字：样式表、一段段文字和每个字的样子，还有怎么排进框里。

use std::collections::HashMap;

use encoding_rs::Encoding;
use serde_json::Value;

use super::chunks::Bytes;
use super::paint::{Color, Fill, Line};

/// 一篇文字最多多少个字。
const MOST: usize = 4_000_000;

/// 文字的样子；没写的跟着上一级。
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub font: Option<String>,
    /// 字符集，和 Windows 里的一样编号。
    pub charset: Option<u8>,
    /// 英寸。
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// 用第几号填充、第几号轮廓。
    pub fill: Option<u32>,
    pub line: Option<u32>,
    /// 1 左，2 中，3 右，4 两端对齐，5 强制两端对齐。
    pub align: Option<u32>,
    /// 行距、段前、段后：正的是字高的几倍，负的是多少英寸。
    pub spacing: Option<[f64; 3]>,
    /// 左边、首行、右边缩进，英寸。
    pub indent: Option<[f64; 3]>,
    /// 单独转多少弧度，挪开多少（按字的大小算）。
    pub turn: Option<f64>,
    pub shift: [f64; 2],
}

impl Look {
    /// 自己没写的，用 `base` 的。
    pub fn over(mut self, base: &Look) -> Look {
        self.font = self.font.or_else(|| base.font.clone());
        self.charset = self.charset.or(base.charset);
        self.size = self.size.or(base.size);
        self.bold = self.bold.or(base.bold);
        self.italic = self.italic.or(base.italic);
        self.fill = self.fill.or(base.fill);
        self.line = self.line.or(base.line);
        self.align = self.align.or(base.align);
        self.spacing = self.spacing.or(base.spacing);
        self.indent = self.indent.or(base.indent);
        self.turn = self.turn.or(base.turn);
        self
    }

    /// 粗细一对一对地排，每一对里后一个是斜的。
    fn weight(&mut self, bits: u16) {
        self.bold = Some(bits & 0xFC00 != 0);
        self.italic = Some(bits & 0xAAAA != 0);
    }
}

/// 一段文字，还没有解码：字符集要等样式都齐了才知道。
#[derive(Clone, Debug, Default)]
pub struct Para {
    pub style: u32,
    /// 整段共用的样子。
    pub base: Look,
    /// 每种样子的编号，都是偶数。
    pub looks: HashMap<u8, Look>,
    /// 每个字用哪种样子；末位是一，就是两个字节的。
    pub marks: Vec<u8>,
    pub raw: Vec<u8>,
    /// 沿着路径排的，每个字挪开多少、转多少。
    pub shifts: Vec<[f64; 3]>,
}

/// 一篇文字，可以接着排进好几个框。
#[derive(Clone, Debug, Default)]
pub struct Story {
    pub frames: Vec<u32>,
    pub paras: Vec<Para>,
}

/// 读的时候要用到、要添上的几样东西。
#[derive(Default)]
pub struct Styles {
    pub fonts: HashMap<u32, (String, u8)>,
    /// 上一级是谁，自己是什么样。
    pub styles: HashMap<u32, (u32, Look)>,
    /// 写在文字里的颜色和轮廓，另外编号。
    pub fills: Vec<(u32, Fill)>,
    pub lines: Vec<(u32, Line)>,
    pub next: u32,
}

/// 另外编的号从这儿起。
pub const OWN: u32 = 0xC000_0000;

impl Styles {
    pub fn fresh(&mut self) -> u32 {
        self.next += 1;
        OWN + self.next
    }

    /// 从上到下合起来的样子。
    pub fn look(&self, mut id: u32) -> Look {
        let mut all = Look::default();
        for _ in 0..32 {
            let Some((parent, own)) = self.styles.get(&id) else {
                break;
            };
            all = all.over(own);
            if *parent == id {
                break;
            }
            id = *parent;
        }
        all
    }

    pub fn font(&mut self, r: &mut Bytes) -> Option<()> {
        let id = u32::from(r.u16()?);
        let mut charset = 0;
        if r.v >= 500 {
            charset = r.u16()? as u8;
            r.skip(14)?;
        }
        let rest = r.b.get(r.at..)?;
        let name = if r.v >= 1200 {
            let units = rest.as_chunks::<2>().0.iter();
            let units = units
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|c| *c != 0);
            char::decode_utf16(units)
                .map(|c| c.unwrap_or('\u{FFFD}'))
                .collect()
        } else {
            let end = rest.iter().position(|c| *c == 0).unwrap_or(rest.len());
            coding(charset).decode(&rest[..end]).0.into_owned()
        };
        // 同一个编号，先来的算数。
        self.fonts.entry(id).or_insert((name, narrow(charset, r.v)));
        Some(())
    }

    /// 样式表（7 以后的版本）。
    pub fn sheet(&mut self, r: &mut Bytes) -> Option<()> {
        if r.u32()? == 0 {
            return Some(());
        }
        let v = r.v;
        let pairs = |r: &mut Bytes, more: usize| {
            let mut all = HashMap::new();
            for _ in 0..r.u32()? {
                let id = r.u32()?;
                r.skip(4)?;
                all.insert(id, r.u32()?);
                r.skip(more)?;
            }
            Some(all)
        };
        let jump = |r: &mut Bytes, each: usize| {
            let n = r.u32()? as usize;
            r.skip(n.checked_mul(each)?)
        };
        let fills = pairs(r, if v >= 1300 { 48 } else { 0 })?;
        let lines = pairs(r, 0)?;
        let mut fonts = HashMap::new();
        for _ in 0..r.u32()? {
            let id = r.u32()?;
            r.skip(if v < 1000 { 12 } else { 20 })?;
            let (font, charset) = (u32::from(r.u16()?), r.u16()? as u8);
            r.skip(8)?;
            let mut look = Look {
                size: Some(r.coord()?),
                ..Look::default()
            };
            if v >= 1000 {
                r.skip(8)?;
            }
            look.weight(r.u32()? as u16);
            r.skip(8)?;
            self.face(&mut look, font, charset);
            fonts.insert(id, look);
        }
        let aligns = pairs(r, 0)?;
        let mut spaces = HashMap::new();
        for _ in 0..r.u32()? {
            let id = r.u32()?;
            r.skip(8 + 4 + 4 + 4)?;
            let v = [r.i32()?, r.i32()?, r.i32()?].map(f64::from);
            r.skip(12)?;
            let unit = r.u32()?;
            let v = v.map(|v| if unit == 0 { v / 1e6 } else { -v / 254_000.0 });
            spaces.insert(id, v);
        }
        jump(r, 152)?;
        jump(r, 784)?;
        for _ in 0..r.u32()? {
            r.skip(if v > 1300 { 44 } else { 40 })?;
            if v >= 1300 {
                let long = r.u32()? != 0;
                r.skip(if long { 68 } else { 12 })?;
            } else {
                r.skip(if v >= 1000 { 28 } else { 20 })?;
                let long = r.u32()? != 0;
                r.skip(if long { 16 } else { 8 })?;
            }
        }
        let mut indents = HashMap::new();
        for _ in 0..r.u32()? {
            let id = r.u32()?;
            r.skip(12)?;
            let (right, first, left) = (r.coord()?, r.coord()?, r.coord()?);
            indents.insert(id, [left, first, right]);
        }
        jump(r, if v >= 1300 { 36 } else { 32 })?;
        jump(r, 28)?;
        let eleven = v > 800;
        if eleven {
            jump(r, 12)?;
        }
        while r.left() >= 32 {
            let more = r.u32()?;
            let (id, parent) = (r.u32()?, r.u32()?);
            r.skip(8)?;
            let name = r.u32()? as usize;
            r.skip(if v >= 1200 {
                name.checked_mul(2)?
            } else {
                name
            })?;
            let (fill, line) = (r.u32()?, r.u32()?);
            let mut look = Look::default();
            if more > 1 {
                look = fonts.get(&r.u32()?).cloned().unwrap_or_default();
                look.align = aligns.get(&r.u32()?).copied();
                look.spacing = spaces.get(&r.u32()?).copied();
                r.skip(if eleven { 8 } else { 4 })?;
            }
            if more > 2 {
                r.skip(8)?;
                look.indent = indents.get(&r.u32()?).copied();
                r.skip(8)?;
            }
            look.fill = fills.get(&fill).copied();
            look.line = lines.get(&line).copied();
            self.styles.insert(id, (parent, look));
        }
        Some(())
    }

    fn face(&self, look: &mut Look, font: u32, charset: u8) {
        if let Some((name, own)) = self.fonts.get(&font) {
            look.font = Some(name.clone());
            look.charset = Some(if charset == 0 { *own } else { charset });
        } else if charset != 0 {
            look.charset = Some(charset);
        }
    }

    /// 早先的样式，一条一条的。
    pub fn single(&mut self, r: &mut Bytes) -> Option<()> {
        if r.v >= 700 {
            return Some(());
        }
        let id = u32::from(r.u16()?);
        r.word()?;
        let (n, args, kinds) = (r.word()?, r.word()? as usize, r.word()? as usize);
        let parent = r.word()?;
        let mut look = Look::default();
        for (kind, at) in arguments(r, n, args, kinds)? {
            let mut r = Bytes { b: r.b, at, v: r.v };
            // 某一项读不出，别的照样用。
            let _ = self.part(kind, &mut r, &mut look);
        }
        self.styles.insert(id, (parent, look));
        Some(())
    }

    fn part(&mut self, kind: u32, r: &mut Bytes, look: &mut Look) -> Option<()> {
        match kind {
            0xCD => look.fill = Some(r.u32()?),
            0xD2 => look.line = Some(r.u32()?),
            0xDC => {
                let (font, charset) = if r.short() {
                    (r.u8()?.into(), r.u8()?)
                } else {
                    r.skip(4)?;
                    let pair = (r.u16()?.into(), r.u16()? as u8);
                    r.skip(8)?;
                    pair
                };
                self.face(look, font, narrow(u16::from(charset) as u8, r.v));
                look.size = Some(r.coord()?);
                match r.v {
                    ..500 => {
                        let style = r.u16()?;
                        look.bold = Some(style & 2 != 0);
                        look.italic = Some(style & 4 != 0);
                    }
                    500..600 => look.weight(r.u16()?),
                    _ => {}
                }
            }
            0xE1 => look.align = Some(r.word()?),
            0xEB => {
                r.skip(4)?;
                let v = [r.u16()?, r.u16()?, r.u16()?];
                if v[0] > 0 && v.iter().all(|v| *v < 10_000) {
                    look.spacing = Some(v.map(|v| f64::from(v) / 100.0));
                }
            }
            _ => {}
        }
        Some(())
    }

    /// 一篇文字。
    pub fn story(&mut self, r: &mut Bytes) -> Option<Story> {
        match r.v {
            ..500 => None,
            500..600 => self.five(r),
            600..700 => self.six(r),
            700..1600 => self.seven(r),
            _ => self.sixteen(r),
        }
    }

    fn five(&mut self, r: &mut Bytes) -> Option<Story> {
        let mut story = Story::default();
        r.skip(2)?;
        for _ in 0..r.u16()? {
            story.frames.push(r.u16()?.into());
            r.skip(2)?;
        }
        for _ in 0..r.u16()? {
            let mut para = Para {
                style: r.u16()?.into(),
                ..Para::default()
            };
            for i in 0..r.u16()? {
                let mut look = Look::default();
                let flags = r.u8()?;
                r.skip(1)?;
                let (font, charset) = (r.u8()?, r.u8()?);
                if flags & 1 != 0 {
                    self.face(&mut look, font.into(), narrow(charset, r.v));
                }
                let style = r.u16()?;
                if flags & 2 != 0 {
                    look.weight(style);
                }
                r.skip(4)?;
                let size = r.coord()?;
                look.size = (flags & 4 != 0).then_some(size);
                let turn = f64::from(r.i16()?) / 10.0;
                look.turn = (flags & 8 != 0).then(|| turn.to_radians());
                let (fill, line) = (r.u32()?, r.u32()?);
                look.fill = (flags & 0x10 != 0).then_some(fill);
                look.line = (flags & 0x20 != 0).then_some(line);
                let (x, y) = (r.i16()?, r.i16()?);
                if flags & 0x40 != 0 {
                    look.shift[0] = f64::from(x) / 100.0;
                }
                if flags & 0x80 != 0 {
                    look.shift[1] = f64::from(y) / 100.0;
                }
                r.skip(10)?;
                para.looks.insert((i as u8) << 1, look);
            }
            for _ in 0..r.u16()? {
                r.skip(4)?;
                para.raw.push(r.u8()?);
                r.skip(1)?;
                para.marks.push((r.u16()? >> 3) as u8 & 0xFE);
            }
            story.paras.push(para);
        }
        Some(story)
    }

    fn six(&mut self, r: &mut Bytes) -> Option<Story> {
        let mut story = Story::default();
        let framed = r.u32()? != 0;
        r.skip(0x18)?;
        if r.u32()? == 1 {
            r.skip(32)?;
        }
        for _ in 0..r.u32()? {
            story.frames.push(r.u32()?);
            r.skip(if framed { 48 } else { 56 })?;
        }
        for _ in 0..r.u32()? {
            let mut para = Para {
                style: r.u32()?,
                ..Para::default()
            };
            for i in 0..r.u32()? {
                let mut look = Look::default();
                let flags = r.u8()?;
                r.skip(3)?;
                let (font, charset) = (r.u16()?, r.u16()?);
                if flags & 1 != 0 {
                    self.face(&mut look, font.into(), charset as u8);
                }
                r.skip(4)?;
                let size = r.coord()?;
                look.size = (flags & 4 != 0).then_some(size);
                r.skip(44)?;
                if flags & 0x10 != 0 {
                    look.fill = Some(r.u32()?);
                }
                if flags & 0x20 != 0 {
                    look.line = Some(r.u32()?);
                }
                para.looks.insert((i as u8) << 1, look);
            }
            let n = r.u32()?;
            r.skip(4)?;
            for _ in 0..n {
                para.raw.push(r.u8()?);
                r.skip(5)?;
                para.marks.push(r.u8()? << 1);
                r.skip(5)?;
            }
            story.paras.push(para);
        }
        Some(story)
    }

    fn seven(&mut self, r: &mut Bytes) -> Option<Story> {
        let v = r.v;
        let mut story = Story::default();
        let framed = r.u32()? != 0;
        r.skip(if v >= 1500 { 33 } else { 32 })?;
        let mut fitted = false;
        if v <= 700 && r.u32()? == 1 {
            fitted = true;
            r.skip(32)?;
        }
        for _ in 0..r.u32()? {
            story.frames.push(r.u32()?);
            r.skip(48)?;
            if v > 700 {
                if r.u32()? == 1 {
                    fitted = true;
                    r.skip(match v {
                        1500.. => 48,
                        1201.. => 40,
                        _ => 32,
                    })?;
                } else if v >= 1500 {
                    r.skip(8)?;
                }
            }
            r.skip(match v {
                1500.. if framed => 4,
                _ if framed => 0,
                1500.. => 40,
                1400.. => 36,
                801.. => 34,
                800 => 32,
                _ => 36,
            })?;
        }
        for _ in 0..r.u32()? {
            let mut para = Para {
                style: r.u32()?,
                ..Para::default()
            };
            r.skip(if v > 1200 && framed { 2 } else { 1 })?;
            for i in 0..r.u32()? {
                let look = self.run(r)?;
                para.looks.insert((i as u8) << 1, look);
            }
            self.letters(r, &mut para, fitted)?;
            story.paras.push(para);
        }
        Some(story)
    }

    /// 一种样子，只写着和整段不同的几项。
    fn run(&mut self, r: &mut Bytes) -> Option<Look> {
        let v = r.v;
        let mut look = Look::default();
        r.skip(2)?;
        let flags = r.u8()?;
        let more = if v >= 800 { r.u8()? } else { 0 };
        if flags & 1 != 0 {
            let (font, charset) = (r.u16()?, r.u16()?);
            self.face(&mut look, font.into(), charset as u8);
        }
        if flags & 2 != 0 {
            look.weight(r.u32()? as u16);
        }
        if flags & 4 != 0 {
            look.size = Some(r.coord()?);
        }
        if flags & 8 != 0 {
            look.turn = Some((f64::from(r.i32()?) / 1e6).to_radians());
        }
        if flags & 0x10 != 0 {
            look.shift[0] = f64::from(r.i32()?) / 100.0;
        }
        if flags & 0x20 != 0 {
            look.shift[1] = f64::from(r.i32()?) / 100.0;
        }
        if flags & 0x40 != 0 {
            look.fill = Some(r.u32()?);
            r.skip(if v >= 1300 { 48 } else { 0 })?;
        }
        if flags & 0x80 != 0 {
            look.line = Some(r.u32()?);
        }
        if more & 8 != 0 {
            let n = r.u32()? as usize;
            r.skip(if v >= 1300 { n.checked_mul(2)? } else { 0 })?;
        }
        if more & 0x20 != 0 && r.u8()? != 0 {
            r.skip(if v >= 1500 { 3 + 48 } else { 3 })?;
        }
        Some(look)
    }

    /// 每个字是什么样子，然后是文字本身。
    fn letters(&mut self, r: &mut Bytes, para: &mut Para, fitted: bool) -> Option<()> {
        let n = r.u32()? as usize;
        if n > MOST {
            return None;
        }
        for _ in 0..n {
            let mark = r.u32()?;
            if r.v >= 1200 {
                r.skip(4)?;
            }
            para.marks.push((mark >> 16) as u8 & 0xFE | mark as u8 & 1);
        }
        let len = if r.v >= 1200 { r.u32()? as usize } else { n };
        para.raw = r.take(len)?.to_vec();
        r.skip(1)?;
        for _ in 0..if fitted { n } else { 0 } {
            let (x, y) = (r.i32()?, r.i32()?);
            let turn = f64::from(r.i32()?) / 1e6;
            r.skip(12)?;
            let part = |v| f64::from(v) / 100.0;
            para.shifts.push([part(x), part(y), turn.to_radians()]);
        }
        Some(())
    }

    fn sixteen(&mut self, r: &mut Bytes) -> Option<Story> {
        let wide = r.v < 1700;
        fn long<'a>(r: &mut Bytes<'a>, wide: bool) -> Option<&'a [u8]> {
            let n = r.u32()? as usize;
            r.take(if wide { n.checked_mul(2)? } else { n })
        }
        let mut story = Story::default();
        let framed = r.u32()? != 0;
        r.skip(37)?;
        let mut fitted = false;
        for _ in 0..r.u32()? {
            story.frames.push(r.u32()?);
            r.skip(48)?;
            let on = r.u32()? == 1;
            fitted |= on;
            r.skip(if on { 48 } else { 8 })?;
            if !framed {
                r.skip(16)?;
                let n = r.u32()? as usize;
                r.skip(if r.v > 1600 { n } else { n.checked_mul(2)? })?;
            }
        }
        for _ in 0..r.u32()? {
            let mut para = Para {
                style: r.u32()?,
                ..Para::default()
            };
            r.skip(if framed { 2 } else { 1 })?;
            para.base = self.told(long(r, wide)?, wide);
            for i in 0..r.u32()? {
                r.skip(2)?;
                let (first, second) = (r.u16()?, r.u16()?);
                if second & 4 != 0 {
                    long(r, wide)?;
                }
                if first != 0 || second & 4 != 0 {
                    let look = self.told(long(r, wide)?, wide);
                    para.looks.insert((i as u8) << 1, look);
                }
            }
            self.letters(r, &mut para, fitted)?;
            story.paras.push(para);
        }
        Some(story)
    }

    /// 写成 JSON 的样子。
    fn told(&mut self, b: &[u8], wide: bool) -> Look {
        let text = if wide {
            encoding_rs::UTF_16LE.decode(b).0
        } else {
            String::from_utf8_lossy(b)
        };
        let mut look = Look::default();
        let Ok(all) = serde_json::from_str::<Value>(text.trim_end_matches('\0')) else {
            return look;
        };
        let at = |path: &str| path.split('.').try_fold(&all, |v, name| v.get(name));
        let num = |path: &str| {
            let v = at(path)?;
            v.as_f64()
                .or_else(|| v.as_str()?.trim().parse().ok())
                .or_else(|| v.as_bool().map(f64::from))
        };
        let own = |path: &str| {
            let v = at(path)?;
            Some(v.as_str()?.to_owned())
        };
        look.font = own("character.latin.font").filter(|f| !f.is_empty());
        look.charset = num("character.latin.charset").map(|v| v as u8);
        look.size = num("character.latin.size").map(|v| v / 254_000.0);
        look.bold = num("character.latin.weight").map(|v| v >= 1024.0);
        look.italic = num("character.latin.italic")
            .or_else(|| match own("character.latin.italic")?.as_str() {
                "true" => Some(1.0),
                _ => Some(0.0),
            })
            .map(|v| v != 0.0);
        look.align = num("paragraph.justify").map(|v| v as u32);
        let color = |path: &str| Color::told(&own(path)?).map(|c| c.0);
        let fill = match num("character.fill.type").map(|v| v as u32) {
            Some(0) => Some(Fill::None),
            _ => color("character.fill.primaryColor").map(Fill::Solid),
        };
        let width = num("character.outline.width").map(|v| v / 254_000.0);
        let kind = num("character.outline.type").map(|v| v as u16);
        let line = color("character.outline.color").zip(width);
        if let Some(fill) = fill {
            let id = self.fresh();
            self.fills.push((id, fill));
            look.fill = Some(id);
        }
        if let Some((color, width)) = line {
            let id = self.fresh();
            let line = Line {
                kind: kind.unwrap_or(1),
                cap: 0,
                join: 0,
                width,
                stretch: 1.0,
                color,
                dashes: Vec::new(),
                arrows: [0; 2],
            };
            self.lines.push((id, line));
            look.line = Some(id);
        }
        look
    }
}

/// 一条记录里的几项：是哪一种，从哪儿起。`r` 里的 `chunk` 从头算起。
pub fn arguments(r: &Bytes, n: u32, args: usize, kinds: usize) -> Option<Vec<(u32, usize)>> {
    let n = n as usize;
    let list = |at: usize| {
        let mut r = Bytes { b: r.b, at, v: r.v };
        if n > r.b.len() {
            return None;
        }
        (0..n).map(|_| r.word()).collect::<Option<Vec<u32>>>()
    };
    let (at, mut kinds) = (list(args)?, list(kinds)?);
    // 种类是倒着写的。
    kinds.reverse();
    let at = at.into_iter().map(|v| v as usize);
    Some(kinds.into_iter().zip(at).collect())
}

/// 5 以前的版本，东亚的字符集写得不对，不能当真。
fn narrow(charset: impl Into<u16>, v: u16) -> u8 {
    let charset = charset.into() as u8;
    if v < 600 && matches!(charset, 0x80 | 0x81 | 0x86 | 0x88) {
        0
    } else {
        charset
    }
}

pub fn coding(charset: impl Into<u16>) -> &'static Encoding {
    match charset.into() {
        0x80 => encoding_rs::SHIFT_JIS,
        0x81 | 0x82 => encoding_rs::EUC_KR,
        0x86 => encoding_rs::GBK,
        0x88 => encoding_rs::BIG5,
        0xA1 => encoding_rs::WINDOWS_1253,
        0xA2 => encoding_rs::WINDOWS_1254,
        0xA3 => encoding_rs::WINDOWS_1258,
        0xB1 => encoding_rs::WINDOWS_1255,
        0xB2 => encoding_rs::WINDOWS_1256,
        0xBA => encoding_rs::WINDOWS_1257,
        0xCC => encoding_rs::WINDOWS_1251,
        0xDE => encoding_rs::WINDOWS_874,
        0xEE => encoding_rs::WINDOWS_1250,
        _ => encoding_rs::WINDOWS_1252,
    }
}

impl Para {
    /// 解开成一个个字，每个带着是哪种样子和（沿路径排的）挪动。
    pub fn letters(&self, looks: &dyn Fn(u8) -> Look) -> Vec<(char, u8, [f64; 3])> {
        let mut out = Vec::new();
        let (mut i, mut at) = (0, 0);
        while i < self.marks.len() && at < self.raw.len() {
            let mark = self.marks[i];
            let n = self.marks[i..].iter().take_while(|m| **m == mark).count();
            let wide = mark & 1 != 0;
            let len = if wide { n * 2 } else { n };
            let part = &self.raw[at..(at + len).min(self.raw.len())];
            let key = mark & 0xFE;
            let text = if wide {
                encoding_rs::UTF_16LE.decode_without_bom_handling(part).0
            } else {
                let charset = looks(key).charset.unwrap_or(0);
                coding(charset).decode_without_bom_handling(part).0
            };
            for (k, c) in text.chars().enumerate() {
                let shift = self.shifts.get(i + k).copied().unwrap_or_default();
                out.push((c, key, shift));
            }
            i += n;
            at += len;
        }
        // 段落开头有时先来一个换行。
        if out.first().is_some_and(|(c, ..)| *c == '\r') {
            out.remove(0);
        }
        if out.last().is_some_and(|(c, ..)| matches!(c, '\r' | '\n')) {
            out.pop();
        }
        out
    }
}
