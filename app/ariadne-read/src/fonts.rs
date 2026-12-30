//! 字体样张：每个字体先看整体样子、各种大小、支持的文字，再列出全部字形。

mod drafts;

use std::collections::HashSet;
use std::sync::Arc;

use fontique::Blob;
use harfrust::{Direction, ShapeOptions, ShaperData, ShaperInstance, UnicodeBuffer};
use parley::FontData;
use skrifa::raw::types::F2Dot14;
use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, DecodeError, Format, Result, Session};
use specular_font::{Container, Face, FontFile, Limits, OutlineKind};
use unicode_bidi::BidiInfo;
use unicode_script::{Script, UnicodeScript};

use crate::page::{Glyphs, Mark, Pages, Rgba, Sheet, session, shifted};
use crate::typeset::{Look, setter};

pub use drafts::{draft, in_ufo};

const SIZE: (f32, f32) = (900.0, 640.0);
const MARGIN: f32 = 48.0;
const WIDE: f32 = SIZE.0 - 2.0 * MARGIN;

const INK: Rgba = [24, 26, 32, 255];
const SOFT: Rgba = [110, 116, 128, 255];
const RULE: Rgba = [226, 229, 234, 255];

/// 字形表：每行几个，格子多大。
const COLUMNS: usize = 16;
const CELL: (f32, f32) = (WIDE / COLUMNS as f32, 62.0);
const HEAD: f32 = 34.0;
const TOP: f32 = 40.0;
const BOTTOM: f32 = SIZE.1 - 30.0;

/// 各种文字的例句，都是常用的全字母句或古文。
const SAMPLES: &[(ariadne_lang::Key, &str)] = &[
    (
        key!("中文"),
        "永和九年，岁在癸丑，暮春之初，会于会稽山阴之兰亭",
    ),
    (
        key!("繁体中文"),
        "永和九年，歲在癸丑，暮春之初，會於會稽山陰之蘭亭",
    ),
    (
        key!("拉丁文"),
        "The quick brown fox jumps over the lazy dog",
    ),
    (
        key!("西欧"),
        "Voix ambiguë d’un cœur qui préfère les jattes de kiwis",
    ),
    (key!("中欧"), "Příliš žluťoučký kůň úpěl ďábelské ódy"),
    (
        key!("越南文"),
        "Trăm năm trong cõi người ta, chữ tài chữ mệnh khéo là ghét nhau",
    ),
    (
        key!("日文"),
        "いろはにほへと ちりぬるを わかよたれそ ツネナラム",
    ),
    (key!("韩文"), "다람쥐 헌 쳇바퀴에 타고파"),
    (key!("俄文"), "Съешь же ещё этих мягких французских булок"),
    (key!("希腊文"), "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία"),
    (key!("阿拉伯文"), "نص حكيم له سر قاطع وذو شأن عظيم"),
    (key!("希伯来文"), "דג סקרן שט בים מאוכזב ולפתע מצא חברה"),
    (key!("泰文"), "เป็นมนุษย์สุดประเสริฐเลิศคุณค่า"),
    (key!("天城文"), "ऋषियों को सताने वाले दुष्ट राक्षसों के राजा रावण"),
    (key!("格鲁吉亚文"), "აღმართ-აღმართ მივდიოდი"),
    (key!("亚美尼亚文"), "Բել դղյակի ձախ ժամն օֆ ազգությանը"),
    (key!("藏文"), "བོད་ཡིག་གི་དཔེ་ཚིག"),
    (key!("蒙古文"), "ᠮᠣᠩᠭᠣᠯ ᠪᠢᠴᠢᠭ"),
    (key!("数学符号"), "∀x∈ℝ: ⌈x⌉ = −⌊−x⌋, α ∧ ¬β ≡ ∑∫√∞ ≤ ≥ ≠ ±"),
];

enum Leaf {
    /// 整体样子。
    Whole,
    Sizes,
    Scripts,
    Styles,
    /// 字形表的哪几行。
    Chart(std::ops::Range<usize>),
}

enum Row {
    Head(String),
    /// `cells` 里的哪几个。
    Cells(std::ops::Range<usize>),
}

struct One {
    at: usize,
    font: FontData,
    /// 字符（没有编码的是 `None`）和字形。
    cells: Vec<(Option<u32>, u16)>,
    rows: Vec<Row>,
    leaves: Vec<Leaf>,
    scripts: Vec<usize>,
}

struct Book {
    file: Arc<FontFile>,
    faces: Vec<One>,
    /// 每个字体从第几页开始。
    starts: Vec<usize>,
    count: usize,
}

/// 字体文件变成一本样张；画不出字形的字体交回去。
pub fn open(
    file: &Arc<FontFile>,
    source: Arc<Source>,
    format: Format,
) -> Option<Result<Arc<dyn Session>>> {
    let faces: Vec<One> = file
        .faces
        .iter()
        .enumerate()
        .filter_map(|(i, f)| One::new(i, f))
        .collect();
    if faces.is_empty() {
        return None;
    }
    let mut starts = Vec::new();
    let mut count = 0;
    for f in &faces {
        starts.push(count);
        count += f.leaves.len();
    }
    let book = Book {
        file: Arc::clone(file),
        faces,
        starts,
        count,
    };
    Some(session(Arc::new(book), source, format))
}

/// 旧网页和老 Mac 的字体：外面多包了一层，里面是普通的字体。不是的返回 `None`。
pub fn open_wrapped(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let all = match ext {
        "eot" => match web_font(source.bytes())? {
            Ok(f) => vec![f],
            Err(e) => return Some(Err(e)),
        },
        "dfont" | "suit" => suitcase(source.bytes())?,
        _ => return None,
    };
    let faces: Vec<Arc<Face>> = all
        .iter()
        .filter_map(|b| specular_font::open(b, Limits::default()).ok())
        .flat_map(|f| f.faces)
        .collect();
    let file = FontFile {
        container: Container::Collection,
        faces,
        woff_metadata: None,
        woff_private_len: 0,
    };
    open(&Arc::new(file), Arc::clone(source), Format::FontCollection)
}

/// IE 的网页字体（EOT）：一段说明，后面是原来的字体，有时每个字节都异或过。
fn web_font(b: &[u8]) -> Option<Result<Vec<u8>>> {
    let word = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let (all, size, flags) = (word(0)? as usize, word(4)? as usize, word(12)?);
    if b.get(34..36)? != b"LP" || all > b.len() || size > all {
        return None;
    }
    if flags & 4 != 0 {
        let what = "MicroType Express compression";
        return Some(Err(DecodeError::Unsupported(what.into())));
    }
    let mut font = b[all - size..all].to_vec();
    if flags & 0x1000_0000 != 0 {
        font.iter_mut().for_each(|c| *c ^= 0x50);
    }
    Some(Ok(font))
}

/// Mac 的字体手提箱（dfont）：资源分支的写法，每个 `sfnt` 资源是一个字体。
fn suitcase(b: &[u8]) -> Option<Vec<Vec<u8>>> {
    let long = |i: usize| {
        let v = b.get(i..i + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(v) as usize)
    };
    let short = |i: usize| {
        Some(usize::from(u16::from_be_bytes([
            *b.get(i)?,
            *b.get(i + 1)?,
        ])))
    };
    let (data, map) = (long(0)?, long(4)?);
    let types = map + short(map + 24)?;
    let mut out = Vec::new();
    for t in 0..=short(types)?.min(256) {
        let at = types + 2 + t * 8;
        if b.get(at..at + 4)? != b"sfnt" {
            continue;
        }
        let list = types + short(at + 6)?;
        for r in 0..=short(at + 4)?.min(1024) {
            let at = data + (long(list + r * 12 + 4)? & 0xFF_FFFF);
            out.push(b.get(at + 4..at + 4 + long(at)?)?.to_vec());
        }
    }
    (!out.is_empty()).then_some(out)
}

impl One {
    fn new(at: usize, face: &Face) -> Option<One> {
        if face.outlines == OutlineKind::None && !face.colour.any() {
            return None;
        }
        let font = FontData::new(Blob::new(face.sfnt()), face.index());
        skrifa::FontRef::from_index(font.data.data(), font.index).ok()?;
        let mut cells: Vec<(Option<u32>, u16)> =
            face.chars().iter().map(|&(c, g)| (Some(c), g)).collect();
        let mut rows = Vec::new();
        let mut from = 0;
        while from < cells.len() {
            let (name, end) = block(cells[from].0.unwrap_or(0));
            let n = cells[from..]
                .iter()
                .take_while(|c| c.0.is_some_and(|c| c <= end))
                .count()
                .max(1);
            rows.push(Row::Head(name));
            rows.extend(chunks(from..from + n));
            from += n;
        }
        // 连字、异体这些没有自己的字符，也列出来。
        let coded: HashSet<u16> = cells.iter().map(|c| c.1).collect();
        let first = cells.len();
        cells.extend(
            (1..face.glyph_count)
                .filter(|g| !coded.contains(g))
                .map(|g| (None, g)),
        );
        if cells.len() > first {
            rows.push(Row::Head(t!("未编码的字形").into()));
            rows.extend(chunks(first..cells.len()));
        }
        let scripts: Vec<usize> = (0..SAMPLES.len())
            .filter(|&i| covers(face, SAMPLES[i].1))
            .collect();
        let mut leaves = vec![Leaf::Whole, Leaf::Sizes];
        if scripts.len() > 1 {
            leaves.push(Leaf::Scripts);
        }
        if face.instances.len() > 1 {
            leaves.push(Leaf::Styles);
        }
        let mut top = 0;
        while top < rows.len() {
            let mut y = TOP;
            let mut n = 0;
            for (i, r) in rows[top..].iter().enumerate() {
                let h = match r {
                    // 标题不能孤零零留在页尾。
                    Row::Head(_) if i > 0 && y + HEAD + CELL.1 > BOTTOM => break,
                    Row::Head(_) => HEAD,
                    Row::Cells(_) => CELL.1,
                };
                if y + h > BOTTOM && n > 0 {
                    break;
                }
                y += h;
                n += 1;
            }
            leaves.push(Leaf::Chart(top..top + n));
            top += n;
        }
        Some(One {
            at,
            font,
            cells,
            rows,
            leaves,
            scripts,
        })
    }
}

fn chunks(r: std::ops::Range<usize>) -> impl Iterator<Item = Row> {
    let end = r.end;
    r.step_by(COLUMNS)
        .map(move |a| Row::Cells(a..(a + COLUMNS).min(end)))
}

fn covers(face: &Face, text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || face.glyph_index(c).is_some_and(|g| g != 0))
}

/// 一行分成几段，从左到右排着；每段只有一种文字、一个方向（真：从右往左）。
fn runs(text: &str) -> Vec<(std::ops::Range<usize>, bool)> {
    let bidi = BidiInfo::new(text, None);
    let mut out = Vec::new();
    for p in &bidi.paragraphs {
        let (levels, parts) = bidi.visual_runs(p, p.range.clone());
        for part in parts {
            let rtl = levels[part.start].is_rtl();
            let from = out.len();
            let (mut start, mut now) = (part.start, None);
            for (i, c) in text[part.clone()].char_indices() {
                // 空格、标点跟着前面的文字；假名和汉字算一种。
                let s = match c.script() {
                    Script::Common | Script::Inherited | Script::Unknown => continue,
                    Script::Hiragana | Script::Katakana => Script::Han,
                    s => s,
                };
                if now.is_some_and(|n| n != s) {
                    out.push((start..part.start + i, rtl));
                    start = part.start + i;
                }
                now = Some(s);
            }
            out.push((start..part.end, rtl));
            if rtl {
                out[from..].reverse();
            }
        }
    }
    out
}

fn buffer(text: &str, rtl: bool) -> UnicodeBuffer {
    let mut b = UnicodeBuffer::new();
    b.push_str(text);
    b.guess_segment_properties();
    b.set_direction(match rtl {
        true => Direction::RightToLeft,
        false => Direction::LeftToRight,
    });
    b
}

/// 用字体本身排一行字，返回它的宽度；超出 `room` 的不画。
struct Setter<'a> {
    font: skrifa::FontRef<'a>,
    data: &'a FontData,
    shaper: ShaperData,
    em: f32,
    marks: Vec<Mark>,
}

impl<'a> Setter<'a> {
    fn new(data: &'a FontData, em: u16) -> Result<Setter<'a>> {
        let font = skrifa::FontRef::from_index(data.data.data(), data.index)
            .map_err(|e| DecodeError::Malformed(e.to_string()))?;
        let shaper = ShaperData::new(&font);
        Ok(Setter {
            font,
            data,
            shaper,
            em: f32::from(em.max(1)),
            marks: Vec::new(),
        })
    }

    /// 一行放得下几个字节，尽量在空格处断开。至少一个字。
    fn fits(&self, text: &str, size: f32, room: f32) -> usize {
        let shaper = self.shaper.shaper(&self.font).build();
        let mut steps: Vec<(usize, f32)> = Vec::new();
        for (run, rtl) in runs(text) {
            let out = shaper.shape(buffer(&text[run.clone()], rtl), ShapeOptions::new());
            let all = out.glyph_infos().iter().zip(out.glyph_positions());
            steps.extend(all.map(|(g, p)| {
                let step = p.x_advance as f32 * size / self.em;
                (run.start + g.cluster as usize, step)
            }));
        }
        // 从右往左的文字，次序是反的。
        steps.sort_by_key(|s| s.0);
        let mut pen = 0.0;
        let end = steps.iter().find(|(_, w)| {
            pen += w;
            pen > room
        });
        let Some(&(end, _)) = end else {
            return text.len();
        };
        let end = text.floor_char_boundary(end);
        if end == 0 {
            return text.chars().next().map_or(0, char::len_utf8);
        }
        match text[..end].rfind(' ') {
            Some(i) if i > 0 && !text[end..].starts_with(' ') => i,
            _ => end,
        }
    }

    /// 从 `x` 开始、基线在 `y`。
    fn text(
        &mut self,
        text: &str,
        size: f32,
        (x, y): (f32, f32),
        room: f32,
        style: Option<usize>,
    ) -> f32 {
        let instance = style.map(|i| ShaperInstance::from_named_instance(&self.font, i));
        let shaper = self
            .shaper
            .shaper(&self.font)
            .instance(instance.as_ref())
            .build();
        let k = size / self.em;
        let coords: Arc<[i16]> = instance
            .iter()
            .flat_map(|i| i.coords())
            .map(|c: &F2Dot14| c.to_bits())
            .collect();
        let mut at = Vec::new();
        let mut pen = 0.0;
        'line: for (run, rtl) in runs(text) {
            let out = shaper.shape(buffer(&text[run], rtl), ShapeOptions::new());
            for (g, p) in out.glyph_infos().iter().zip(out.glyph_positions()) {
                let step = p.x_advance as f32 * k;
                if pen + step > room {
                    break 'line;
                }
                at.push((
                    g.glyph_id,
                    x + pen + p.x_offset as f32 * k,
                    y - p.y_offset as f32 * k,
                ));
                pen += step;
            }
        }
        self.glyphs(size, coords, at);
        pen
    }

    fn glyphs(&mut self, size: f32, coords: Arc<[i16]>, at: Vec<(u32, f32, f32)>) {
        self.marks.push(Mark::Glyphs(Glyphs {
            font: self.data.clone(),
            size,
            coords,
            color: INK,
            skew: 0.0,
            bold: false,
            at,
        }));
    }
}

/// 用界面字体写说明。`right` 是靠右对齐到 `x`。
fn note(
    marks: &mut Vec<Mark>,
    text: &str,
    look: &Look,
    (x, y): (f32, f32),
    room: f32,
    right: bool,
) {
    let mut kit = setter();
    let mut line = kit.plain(text, look);
    let mut n = text.chars().count();
    while line.width > room && n > 1 {
        n = (n * 9 / 10).min(n - 1);
        let short: String = text.chars().take(n).chain(['…']).collect();
        line = kit.plain(&short, look);
    }
    let x = if right { x - line.width } else { x };
    marks.extend(shifted(line.marks, x, y));
}

fn grey(size: f32) -> Look {
    Look::new(size).color(SOFT)
}

impl Book {
    fn leaf(&self, n: u32) -> Option<(&One, &Leaf)> {
        let n = n as usize;
        let i = self.starts.partition_point(|&s| s <= n).checked_sub(1)?;
        let one = self.faces.get(i)?;
        Some((one, one.leaves.get(n - self.starts[i])?))
    }

    fn face(&self, one: &One) -> &Face {
        &self.file.faces[one.at]
    }

    fn whole(&self, one: &One, sheet: &mut Sheet) -> Result<()> {
        let face = self.face(one);
        let mut set = Setter::new(&one.font, face.metrics.units_per_em)?;
        let m = &mut sheet.marks;
        note(
            m,
            &title(face),
            &Look::new(24.0).bold().color(INK),
            (MARGIN, 72.0),
            WIDE,
            false,
        );
        note(m, &facts(face), &grey(12.5), (MARGIN, 96.0), WIDE, false);
        // 大字：西文、汉字、假名、谚文里有的各来一个。
        let mut big: String = ["Ag", "永", "あ", "한"]
            .iter()
            .filter(|t| covers(face, t))
            .copied()
            .collect();
        if big.is_empty() {
            big = some(face, one, 4);
        }
        // 数学符号这类字体的字有几倍高，缩到放得下。
        let (up, down) = reach(face, big.chars().filter_map(|c| face.glyph_index(c)));
        let size = (196.0 / (up + down).max(0.1)).min(170.0);
        let base = 278.0f32.max(114.0 + up * size).min(314.0 - down * size);
        set.text(&big, size, (MARGIN - 4.0, base), WIDE + 8.0, None);
        let mut y = 348.0;
        let rows = [
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
            "abcdefghijklmnopqrstuvwxyz",
            "0123456789  .,:;!?&@#$%()[]{}*/+-=",
            "天地玄黄宇宙洪荒日月盈昃辰宿列张寒来暑往",
        ];
        let mut any = false;
        for r in rows.iter().filter(|r| covers(face, r)) {
            set.text(r, 28.0, (MARGIN, y), WIDE, None);
            y += 44.0;
            any = true;
        }
        if !any {
            let all: Vec<char> = some(face, one, 90).chars().collect();
            let (up, down) = reach(face, all.iter().filter_map(|c| face.glyph_index(*c)));
            let size = (42.0 / (up + down).max(0.1)).min(28.0);
            for r in all.chunks(22) {
                set.text(&r.iter().collect::<String>(), size, (MARGIN, y), WIDE, None);
                y += 44.0;
            }
        }
        sheet.marks.append(&mut set.marks);
        let n = &face.names;
        let by = [
            (t!("设计"), &n.designer),
            (t!("厂商"), &n.manufacturer),
            (t!("版权"), &n.copyright),
            (t!("许可"), &n.licence),
        ];
        let lines: Vec<String> = by
            .iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| ariadne_lang::pair(k, v.split_whitespace().collect::<Vec<_>>().join(" ")))
            .collect();
        let mut y = SIZE.1 - 36.0 - 16.0 * lines.len().saturating_sub(1) as f32;
        for l in lines {
            note(&mut sheet.marks, &l, &grey(10.5), (MARGIN, y), WIDE, false);
            y += 16.0;
        }
        Ok(())
    }

    fn sizes(&self, one: &One, sheet: &mut Sheet) -> Result<()> {
        let face = self.face(one);
        let mut set = Setter::new(&one.font, face.metrics.units_per_em)?;
        let han = [
            "永和九年，岁在癸丑，暮春之初",
            "永和九年，歲在癸丑，暮春之初",
        ];
        let latin = "The quick brown fox jumps over the lazy dog";
        let mut text = han
            .iter()
            .find(|t| covers(face, t))
            .map_or(String::new(), |t| (*t).into());
        if covers(face, latin) {
            text = if text.is_empty() {
                latin.into()
            } else {
                format!("{text}  {latin}")
            };
        }
        if text.is_empty() {
            text = one
                .scripts
                .first()
                .map_or_else(|| some(face, one, 60), |&i| SAMPLES[i].1.into());
        }
        let mut y = 34.0;
        for size in [
            72.0, 60.0, 48.0, 36.0, 28.0, 22.0, 18.0, 16.0, 14.0, 12.0, 10.0, 9.0, 8.0f32,
        ] {
            y += size * 0.95 + 12.0;
            note(
                &mut sheet.marks,
                &format!("{size}"),
                &grey(10.0),
                (MARGIN + 18.0, y),
                40.0,
                true,
            );
            set.text(&text, size, (MARGIN + 34.0, y), WIDE - 34.0 + MARGIN, None);
            y += size * 0.28;
        }
        sheet.marks.append(&mut set.marks);
        Ok(())
    }

    fn scripts(&self, one: &One, sheet: &mut Sheet) -> Result<()> {
        let face = self.face(one);
        let mut set = Setter::new(&one.font, face.metrics.units_per_em)?;
        let step = ((SIZE.1 - 80.0) / one.scripts.len() as f32).min(62.0);
        let size = (step * 0.5).min(26.0);
        let mut y = 40.0;
        for &i in &one.scripts {
            let (name, text) = SAMPLES[i];
            y += step;
            note(
                &mut sheet.marks,
                name.text(),
                &grey(11.0),
                (MARGIN, y),
                118.0,
                false,
            );
            set.text(text, size, (MARGIN + 130.0, y), WIDE - 130.0 + MARGIN, None);
        }
        sheet.marks.append(&mut set.marks);
        Ok(())
    }

    fn styles(&self, one: &One, sheet: &mut Sheet) -> Result<()> {
        let face = self.face(one);
        let mut set = Setter::new(&one.font, face.metrics.units_per_em)?;
        let axes: Vec<String> = face
            .axes
            .iter()
            .filter(|a| !a.hidden)
            .map(|a| format!("{} {}–{}", a.name, a.min, a.max))
            .collect();
        note(
            &mut sheet.marks,
            &ariadne_lang::pair(t!("可变字体"), ariadne_lang::list(&axes)),
            &grey(12.5),
            (MARGIN, 52.0),
            WIDE,
            false,
        );
        let n = face.instances.len().min(24);
        let step = ((SIZE.1 - 110.0) / n as f32).min(56.0);
        let text = ["Ag 永和九年，岁在癸丑", "The quick brown fox jumps"]
            .iter()
            .find(|t| covers(face, t))
            .map_or_else(|| some(face, one, 24), |t| (*t).into());
        for (i, inst) in face.instances.iter().take(n).enumerate() {
            let y = 72.0 + step * (i as f32 + 0.7);
            note(
                &mut sheet.marks,
                &inst.name,
                &grey(11.0),
                (MARGIN, y),
                180.0,
                false,
            );
            set.text(
                &text,
                (step * 0.62).min(32.0),
                (MARGIN + 196.0, y),
                WIDE - 196.0 + MARGIN,
                Some(i),
            );
        }
        sheet.marks.append(&mut set.marks);
        Ok(())
    }

    fn chart(&self, one: &One, rows: &[Row], sheet: &mut Sheet) -> Result<()> {
        let face = self.face(one);
        let mut set = Setter::new(&one.font, face.metrics.units_per_em)?;
        let size = 30.0;
        let k = size / f32::from(face.metrics.units_per_em.max(1));
        // 字的上下留白按字体自己的高度居中。
        let (up, down) = (
            f32::from(face.metrics.ascender),
            f32::from(face.metrics.descender),
        );
        let mid = if up > down {
            (up + down) / 2.0 * k
        } else {
            size * 0.36
        };
        let mid = mid.clamp(size * 0.1, size * 0.6);
        let small = grey(7.5);
        let mut at = Vec::new();
        let mut y = TOP;
        for r in rows {
            match r {
                Row::Head(name) => {
                    note(
                        &mut sheet.marks,
                        name,
                        &Look::new(12.0).bold().color(INK),
                        (MARGIN, y + 21.0),
                        WIDE,
                        false,
                    );
                    y += HEAD;
                }
                Row::Cells(range) => {
                    sheet.marks.push(Mark::Rect {
                        x: MARGIN,
                        y,
                        w: WIDE,
                        h: 0.6,
                        color: RULE,
                    });
                    for (i, &(c, g)) in one.cells[range.clone()].iter().enumerate() {
                        let x = MARGIN + CELL.0 * i as f32;
                        let w = f32::from(face.advance(g).unwrap_or(0)) * k;
                        let (up, down) = reach(face, [g]);
                        let room = (46.0 / (up + down).max(0.1)).min(size * 50.0 / w.max(1.0));
                        if room < size {
                            // 特别高、特别宽的缩小，放在格子正中。
                            let left = x + (CELL.0 - w * room / size) / 2.0;
                            let base = y + 26.0 + (up - down) / 2.0 * room;
                            set.glyphs(room, Arc::default(), vec![(u32::from(g), left, base)]);
                        } else {
                            at.push((u32::from(g), x + (CELL.0 - w) / 2.0, y + 26.0 + mid));
                        }
                        let label = c.map_or_else(|| format!("#{g}"), |c| format!("{c:04X}"));
                        let mut kit = setter();
                        let line = kit.plain(&label, &small);
                        let left = x + (CELL.0 - line.width) / 2.0;
                        sheet
                            .marks
                            .extend(shifted(line.marks, left, y + CELL.1 - 5.0));
                    }
                    y += CELL.1;
                }
            }
        }
        set.glyphs(size, Arc::default(), at);
        sheet.marks.append(&mut set.marks);
        Ok(())
    }
}

/// 这些字形最高伸到基线上面多少、最低到下面多少，字号的倍数。
fn reach(face: &Face, glyphs: impl IntoIterator<Item = u16>) -> (f32, f32) {
    let shape = face.outliner();
    let em = f32::from(face.metrics.units_per_em.max(1));
    glyphs
        .into_iter()
        .filter_map(|g| shape.outline(g))
        .fold((0.0, 0.0), |(up, down), o| {
            (
                f32::max(up, o.bbox[3] / em),
                f32::max(down, -o.bbox[1] / em),
            )
        })
}

/// 字体里开头的一些字符，给只有图标的字体当例子。
fn some(face: &Face, one: &One, n: usize) -> String {
    let shape = face.outliner();
    let ink = |g: u16| shape.outline(g).is_none_or(|o| !o.path.is_empty());
    let shown = one
        .cells
        .iter()
        .filter(|c| ink(c.1))
        .filter_map(|c| char::from_u32(c.0?));
    shown
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .take(n)
        .collect()
}

fn title(face: &Face) -> String {
    let n = &face.names;
    let name = [&n.full_name, &n.family, &n.postscript]
        .into_iter()
        .find(|s| !s.trim().is_empty());
    name.map_or_else(|| t!("未命名字体").into(), |s| s.trim().to_owned())
}

fn facts(face: &Face) -> String {
    let mut v = Vec::new();
    let sub = face.names.subfamily.trim();
    if !sub.is_empty() {
        v.push(sub.to_owned());
    }
    v.push(tf!("字重 {n}", n = face.weight));
    if face.monospaced {
        v.push(t!("等宽").into());
    }
    v.push(tf!("{n} 个字符", n = thousands(face.chars().len())));
    v.push(tf!(
        "{n} 个字形",
        n = thousands(usize::from(face.glyph_count))
    ));
    if face.colour.any() {
        v.push(t!("彩色").into());
    }
    if !face.axes.is_empty() {
        v.push(t!("可变字体").into());
    }
    let version = face.names.version.trim();
    if !version.is_empty() {
        let short = version.trim_start_matches("Version").trim();
        v.push(tf!(
            "版本 {number}",
            number = short.split(';').next().unwrap_or(short).trim()
        ));
    }
    ariadne_lang::row(&v, "  ·  ")
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 试写最多排多少行。
const MOST_LINES: usize = 60;

impl Pages for Book {
    fn shape(&self) -> crate::Shape {
        crate::Shape::Font
    }

    fn write(&self, n: u32, text: &str, size: f32, width: f32) -> Option<Sheet> {
        let (one, _) = self.leaf(n)?;
        let face = self.face(one);
        let mut set = Setter::new(&one.font, face.metrics.units_per_em).ok()?;
        let step = size * 1.35;
        let mut lines = Vec::new();
        for l in text.lines() {
            let mut rest = l;
            while lines.len() < MOST_LINES {
                let n = set.fits(rest, size, width);
                lines.push(&rest[..n]);
                rest = rest[n..].trim_start();
                if rest.is_empty() {
                    break;
                }
            }
        }
        for (i, l) in lines.iter().enumerate() {
            let y = step * i as f32 + size * 1.02;
            set.text(l, size, (0.0, y), f32::MAX, None);
        }
        let mut sheet = Sheet::new((width, step * lines.len().max(1) as f32));
        sheet.marks = set.marks;
        Some(sheet)
    }

    fn count(&self) -> u32 {
        self.count as u32
    }
    fn size(&self, _: u32) -> (f32, f32) {
        SIZE
    }
    fn draw(&self, n: u32, _: &CancelToken) -> Result<Sheet> {
        let (one, leaf) = self
            .leaf(n)
            .ok_or_else(|| DecodeError::Unsupported(format!("no page {n}")))?;
        let mut sheet = Sheet::new(SIZE);
        match leaf {
            Leaf::Whole => self.whole(one, &mut sheet)?,
            Leaf::Sizes => self.sizes(one, &mut sheet)?,
            Leaf::Scripts => self.scripts(one, &mut sheet)?,
            Leaf::Styles => self.styles(one, &mut sheet)?,
            Leaf::Chart(r) => self.chart(one, &one.rows[r.clone()], &mut sheet)?,
        }
        Ok(sheet)
    }
    fn name(&self, n: u32) -> Option<String> {
        let (one, _) = self.leaf(n)?;
        (self.faces.len() > 1).then(|| title(self.face(one)))
    }
    fn contents(&self) -> Vec<ContentsEntry> {
        let mut out = Vec::new();
        let mut add = |title: &str, depth, page: usize| {
            out.push(ContentsEntry {
                title: title.into(),
                depth,
                page: Some(page as u32),
            });
        };
        let many = self.faces.len() > 1;
        for (one, &start) in self.faces.iter().zip(&self.starts) {
            if many {
                add(&title(self.face(one)), 0, start);
            }
            let depth = u32::from(many);
            for (i, l) in one.leaves.iter().enumerate() {
                match l {
                    Leaf::Whole => add(t!("样张"), depth, start + i),
                    Leaf::Sizes => add(t!("字号示例"), depth, start + i),
                    Leaf::Scripts => add(t!("支持的文字"), depth, start + i),
                    Leaf::Styles => add(t!("样式示例"), depth, start + i),
                    Leaf::Chart(r) => {
                        for row in &one.rows[r.clone()] {
                            if let Row::Head(name) = row {
                                add(name, depth, start + i);
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

/// 字符属于哪一区：名字和最后一个字符。没写名字的按 256 个一段。
fn block(c: u32) -> (String, u32) {
    let i = BLOCKS.partition_point(|b| b.0 <= c);
    let known = i.checked_sub(1).map(|i| BLOCKS[i]).filter(|b| c <= b.1);
    match known {
        Some((_, end, name)) => (name.text().into(), end),
        None => {
            let next = BLOCKS.get(i).map_or(u32::MAX, |b| b.0 - 1);
            (
                tf!("{code} 起", code = format!("U+{:04X}", c & !0xFF)),
                (c | 0xFF).min(next),
            )
        }
    }
}

const BLOCKS: &[(u32, u32, ariadne_lang::Key)] = &[
    (0x0000, 0x007F, key!("基本拉丁文")),
    (0x0080, 0x00FF, key!("拉丁文补充")),
    (0x0100, 0x024F, key!("拉丁文扩展")),
    (0x0250, 0x02AF, key!("国际音标")),
    (0x02B0, 0x036F, key!("修饰符号和附加符号")),
    (0x0370, 0x03FF, key!("希腊文")),
    (0x0400, 0x052F, key!("西里尔文")),
    (0x0530, 0x058F, key!("亚美尼亚文")),
    (0x0590, 0x05FF, key!("希伯来文")),
    (0x0600, 0x06FF, key!("阿拉伯文")),
    (0x0700, 0x074F, key!("叙利亚文")),
    (0x0750, 0x077F, key!("阿拉伯文补充")),
    (0x0780, 0x07BF, key!("它拿文")),
    (0x0900, 0x097F, key!("天城文")),
    (0x0980, 0x09FF, key!("孟加拉文")),
    (0x0A00, 0x0A7F, key!("果鲁穆奇文")),
    (0x0A80, 0x0AFF, key!("古吉拉特文")),
    (0x0B00, 0x0B7F, key!("奥里亚文")),
    (0x0B80, 0x0BFF, key!("泰米尔文")),
    (0x0C00, 0x0C7F, key!("泰卢固文")),
    (0x0C80, 0x0CFF, key!("卡纳达文")),
    (0x0D00, 0x0D7F, key!("马拉雅拉姆文")),
    (0x0D80, 0x0DFF, key!("僧伽罗文")),
    (0x0E00, 0x0E7F, key!("泰文")),
    (0x0E80, 0x0EFF, key!("老挝文")),
    (0x0F00, 0x0FFF, key!("藏文")),
    (0x1000, 0x109F, key!("缅甸文")),
    (0x10A0, 0x10FF, key!("格鲁吉亚文")),
    (0x1100, 0x11FF, key!("谚文字母")),
    (0x1200, 0x139F, key!("埃塞俄比亚文")),
    (0x13A0, 0x13FF, key!("切罗基文")),
    (0x1400, 0x167F, key!("加拿大原住民音节文字")),
    (0x1680, 0x169F, key!("欧甘文")),
    (0x16A0, 0x16FF, key!("卢恩文")),
    (0x1780, 0x17FF, key!("高棉文")),
    (0x1800, 0x18AF, key!("蒙古文")),
    (0x1950, 0x197F, key!("德宏傣文")),
    (0x1980, 0x19DF, key!("新傣仂文")),
    (0x1A20, 0x1AAF, key!("老傣文")),
    (0x1D00, 0x1DBF, key!("音标扩展")),
    (0x1DC0, 0x1DFF, key!("附加符号补充")),
    (0x1E00, 0x1EFF, key!("拉丁文扩展附加")),
    (0x1F00, 0x1FFF, key!("希腊文扩展")),
    (0x2000, 0x206F, key!("常用标点")),
    (0x2070, 0x209F, key!("上标和下标")),
    (0x20A0, 0x20CF, key!("货币符号")),
    (0x20D0, 0x20FF, key!("符号用附加符号")),
    (0x2100, 0x214F, key!("字母式符号")),
    (0x2150, 0x218F, key!("数字形式")),
    (0x2190, 0x21FF, key!("箭头")),
    (0x2200, 0x22FF, key!("数学运算符")),
    (0x2300, 0x23FF, key!("杂项技术符号")),
    (0x2400, 0x243F, key!("控制图片")),
    (0x2440, 0x245F, key!("光学识别")),
    (0x2460, 0x24FF, key!("带圈字母数字")),
    (0x2500, 0x257F, key!("制表符")),
    (0x2580, 0x259F, key!("方块元素")),
    (0x25A0, 0x25FF, key!("几何图形")),
    (0x2600, 0x26FF, key!("杂项符号")),
    (0x2700, 0x27BF, key!("装饰符号")),
    (0x27C0, 0x27EF, key!("数学符号甲")),
    (0x27F0, 0x27FF, key!("箭头补充甲")),
    (0x2800, 0x28FF, key!("盲文图案")),
    (0x2900, 0x297F, key!("箭头补充乙")),
    (0x2980, 0x29FF, key!("数学符号乙")),
    (0x2A00, 0x2AFF, key!("数学运算符补充")),
    (0x2B00, 0x2BFF, key!("杂项符号和箭头")),
    (0x2C60, 0x2C7F, key!("拉丁文扩展丙")),
    (0x2D30, 0x2D7F, key!("提非纳文")),
    (0x2E00, 0x2E7F, key!("标点补充")),
    (0x2E80, 0x2EFF, key!("汉字部首补充")),
    (0x2F00, 0x2FDF, key!("康熙部首")),
    (0x2FF0, 0x2FFF, key!("表意文字描述字符")),
    (0x3000, 0x303F, key!("中日韩符号和标点")),
    (0x3040, 0x309F, key!("平假名")),
    (0x30A0, 0x30FF, key!("片假名")),
    (0x3100, 0x312F, key!("注音符号")),
    (0x3130, 0x318F, key!("谚文兼容字母")),
    (0x3190, 0x319F, key!("汉文训读符号")),
    (0x31A0, 0x31BF, key!("注音符号扩展")),
    (0x31C0, 0x31EF, key!("汉字笔画")),
    (0x31F0, 0x31FF, key!("片假名音标扩展")),
    (0x3200, 0x32FF, key!("带圈中日韩文字")),
    (0x3300, 0x33FF, key!("中日韩兼容字符")),
    (0x3400, 0x4DBF, key!("汉字扩展 A")),
    (0x4DC0, 0x4DFF, key!("易经六十四卦")),
    (0x4E00, 0x9FFF, key!("基本汉字")),
    (0xA000, 0xA4CF, key!("彝文")),
    (0xA720, 0xA7FF, key!("拉丁文扩展丁")),
    (0xA960, 0xA97F, key!("谚文字母扩展")),
    (0xAC00, 0xD7AF, key!("谚文音节")),
    (0xD7B0, 0xD7FF, key!("谚文字母扩展")),
    (0xE000, 0xF8FF, key!("专用区")),
    (0xF900, 0xFAFF, key!("兼容汉字")),
    (0xFB00, 0xFB4F, key!("字母连写形式")),
    (0xFB50, 0xFDFF, key!("阿拉伯文连写形式")),
    (0xFE00, 0xFE0F, key!("异体选择符")),
    (0xFE10, 0xFE1F, key!("竖排标点")),
    (0xFE20, 0xFE2F, key!("半附加符号")),
    (0xFE30, 0xFE4F, key!("中日韩兼容标点")),
    (0xFE50, 0xFE6F, key!("小型变体")),
    (0xFE70, 0xFEFF, key!("阿拉伯文连写形式乙")),
    (0xFF00, 0xFFEF, key!("半角和全角字符")),
    (0xFFF0, 0xFFFF, key!("特殊字符")),
    (0x1D400, 0x1D7FF, key!("数学字母")),
    (0x1F000, 0x1F02F, key!("麻将牌")),
    (0x1F030, 0x1F09F, key!("多米诺骨牌")),
    (0x1F0A0, 0x1F0FF, key!("扑克牌")),
    (0x1F100, 0x1F1FF, key!("带框字母")),
    (0x1F200, 0x1F2FF, key!("带框汉字")),
    (0x1F300, 0x1F5FF, key!("图画符号")),
    (0x1F600, 0x1F64F, key!("表情")),
    (0x1F650, 0x1F67F, key!("装饰花纹")),
    (0x1F680, 0x1F6FF, key!("交通和地图符号")),
    (0x1F780, 0x1F7FF, key!("几何图形扩展")),
    (0x1F800, 0x1F8FF, key!("箭头补充丙")),
    (0x1F900, 0x1F9FF, key!("图画符号补充")),
    (0x1FA70, 0x1FAFF, key!("图画符号扩展")),
    (0x20000, 0x2A6DF, key!("汉字扩展 B")),
    (0x2A700, 0x2B73F, key!("汉字扩展 C")),
    (0x2B740, 0x2B81F, key!("汉字扩展 D")),
    (0x2B820, 0x2CEAF, key!("汉字扩展 E")),
    (0x2CEB0, 0x2EBEF, key!("汉字扩展 F")),
    (0x2EBF0, 0x2EE5F, key!("汉字扩展 I")),
    (0x2F800, 0x2FA1F, key!("兼容汉字补充")),
    (0x30000, 0x3134F, key!("汉字扩展 G")),
    (0x31350, 0x323AF, key!("汉字扩展 H")),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_in_two_directions() {
        let of = |t: &str| {
            let all = runs(t).into_iter();
            all.map(|(r, rtl)| (t[r].to_owned(), rtl))
                .collect::<Vec<_>>()
        };
        let run = |t: &str, rtl| (t.to_owned(), rtl);
        assert_eq!(of("Aa 123"), [run("Aa 123", false)]);
        assert_eq!(of("かな漢字"), [run("かな漢字", false)]);
        // 从右往左的一段在它原来的位置上，自己反着走。
        assert_eq!(
            of("Aa אבג 永"),
            [run("Aa ", false), run("אבג", true), run(" 永", false)]
        );
        // 开头是从右往左的：整行从右边开始。
        assert_eq!(of("אב Aa"), [run("Aa", false), run("אב ", true)]);
        assert_eq!(of("Aa हि"), [run("Aa ", false), run("हि", false)]);
    }

    #[test]
    fn blocks_are_in_order() {
        for w in BLOCKS.windows(2) {
            assert!(w[0].0 <= w[0].1 && w[0].1 < w[1].0, "{:X}", w[1].0);
        }
        assert_eq!(block(0x4E2D), ("基本汉字".into(), 0x9FFF));
        assert_eq!(block(0x0860).1, 0x08FF);
        assert_eq!(block(0x18B5), ("U+1800 起".into(), 0x18FF));
        assert_eq!(thousands(29354), "29,354");
    }
}
