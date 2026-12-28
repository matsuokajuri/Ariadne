//! Word 97–2003 的 .doc 换成新格式的零件。
//!
//! 正文、脚注、页眉、文本框的字都接在一条长长的文字里，按位置（cp）切；
//! 格式存在另外的页里，按字在文件里的位置（fc）查。

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use specular_decode::DecodeError;

use super::escher::{self, Blip, Host, Shape};
use super::{NS, Parts, hex, i16_at, i32_at, moment, u8_at, u16_at, u32_at, wide, word6};
use crate::office::xml::{Package, escape};

/// 一条属性：编号和参数。
pub(super) type Sprm<'a> = (u16, &'a [u8]);

/// 拆开一串属性。
pub(super) fn sprms(d: &[u8]) -> Vec<Sprm<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(op) = u16_at(d, at) {
        at += 2;
        let (skip, len) = match (op, op >> 13) {
            // 表格的定义，长度占两个字节，还多算了一个。
            (0xD608, _) => (2, usize::from(u16_at(d, at).unwrap_or(1)).saturating_sub(1)),
            (0xC615, _) if u8_at(d, at) == Some(255) => {
                let del = usize::from(u8_at(d, at + 1).unwrap_or(0));
                let add = usize::from(u8_at(d, at + 2 + del * 4).unwrap_or(0));
                (1, 2 + del * 4 + add * 3)
            }
            (_, 0 | 1) => (0, 1),
            (_, 2 | 4 | 5) => (0, 2),
            (_, 3) => (0, 4),
            (_, 7) => (0, 3),
            _ => (1, usize::from(u8_at(d, at).unwrap_or(0))),
        };
        let from = (at + skip).min(d.len());
        let to = (from + len).min(d.len());
        out.push((op, &d[from..to]));
        at = from + len;
    }
    out
}

fn b(v: &[u8]) -> u8 {
    v.first().copied().unwrap_or(0)
}
fn i(v: &[u8]) -> i32 {
    i16_at(v, 0).unwrap_or(0).into()
}
fn u(v: &[u8]) -> u32 {
    u16_at(v, 0).unwrap_or(0).into()
}

/// 从第几个字起用哪些属性。
struct Span<'a> {
    from: usize,
    to: usize,
    /// 段落的样式。
    style: u16,
    list: &'a [u8],
    /// 快速保存时另外补的。
    more: &'a [u8],
}

struct Style<'a> {
    kind: u8,
    base: u16,
    id: u16,
    name: String,
    para: Vec<Sprm<'a>>,
    run: Vec<Sprm<'a>>,
}

/// 浮在文字上的图形放在哪。
#[derive(Clone, Copy)]
struct Spot {
    shape: u32,
    rect: [i32; 4],
    flags: u16,
}

struct Doc<'a> {
    main: &'a [u8],
    table: &'a [u8],
    data: &'a [u8],
    text: Vec<u16>,
    runs: Vec<Span<'a>>,
    paras: Vec<Span<'a>>,
    fonts: Vec<String>,
    styles: Vec<Option<Style<'a>>>,
    /// 图形：编号对应形状；文字里第几个字挂着哪个。
    shapes: HashMap<u32, Shape<'a>>,
    spots: HashMap<usize, Spot>,
    blips: Vec<Option<Blip>>,
    stored: HashMap<u32, Option<String>>,
    /// 嵌在文字里的图片自己带的内容。
    own: Option<Vec<Option<Blip>>>,
    /// 那张图片不在文件里，在哪儿。
    linked: Option<String>,
    pictures: u32,
    /// 文本框的文字在哪一段：正文的、页眉的。
    boxes: [Vec<(usize, usize)>; 2],
    in_head: bool,
    /// 脚注、尾注的记号在哪：编号、是不是自己写的记号。
    notes: HashMap<usize, (usize, usize, bool)>,
    /// 书签：从第几个字起，叫什么。
    marks: BTreeMap<usize, Vec<String>>,
    sections: Vec<(usize, Vec<Sprm<'a>>)>,
    /// 批注的头尾和记号，在第几个字前面。
    remarks: BTreeMap<usize, String>,
    /// 改过文件的人。
    people: Vec<String>,
    parts: Parts,
    part: String,
    deep: u32,
    /// 域：还在代码里没有。
    fields: Vec<bool>,
    /// 当项目符号用的图片，在第几个字。
    bullets: RefCell<BTreeSet<usize>>,
}

/// 97 版里第 `n` 对“位置、长度”指的数据。
fn block<'a>(fib: &[u8], table: &'a [u8], n: usize) -> &'a [u8] {
    let at = 0x9A + n * 8;
    let (Some(fc), Some(len)) = (u32_at(fib, at), u32_at(fib, at + 4)) else {
        return &[];
    };
    table
        .get(fc as usize..(fc as usize).saturating_add(len as usize).min(table.len()))
        .unwrap_or(&[])
}

/// 一串位置，后面跟着每段 `size` 个字节的数据。
pub(super) fn plc(d: &[u8], size: usize) -> (Vec<usize>, Vec<&[u8]>) {
    let n = d.len().saturating_sub(4) / (4 + size);
    if d.len() < 4 {
        return Default::default();
    }
    let at = (0..=n)
        .map_while(|i| u32_at(d, i * 4))
        .map(|v| v as usize)
        .collect();
    let from = (n + 1) * 4;
    (
        at,
        (0..n)
            .filter_map(|i| d.get(from + i * size..from + (i + 1) * size))
            .collect(),
    )
}

pub fn convert(file: &super::Streams<'_>) -> Result<Package, DecodeError> {
    let broken = || DecodeError::Malformed("not a Word document".into());
    let main = file.read("WordDocument").ok_or_else(broken)?;
    let main: &[u8] = &main;
    let flags = u16_at(main, 0x0A).ok_or_else(broken)?;
    if !matches!(u16_at(main, 0), Some(0xA5EC | 0xA5DC)) {
        return Err(broken());
    }
    if u16_at(main, 0) == Some(0xA5DC) {
        return older(main, &|id| {
            word6::metafile(&file.read(&format!("ObjectPool/_{id}/\u{3}META"))?)
        });
    }
    let table = file
        .read(if flags & 0x200 != 0 {
            "1Table"
        } else {
            "0Table"
        })
        .ok_or_else(broken)?;
    let table: &[u8] = &table;
    let data = file.read("Data").unwrap_or_default();
    let mut d = Doc::new(main, table, &data);
    d.read_text().ok_or_else(broken)?;
    Ok(build(d))
}

/// Word 95 和更早的：先换成 97 版的各种表。`object` 取嵌入对象的图像。
pub(super) fn older(
    main: &[u8],
    object: &dyn Fn(u32) -> Option<Vec<u8>>,
) -> Result<Package, DecodeError> {
    let broken = || DecodeError::Malformed("not a Word document".into());
    let mut old = word6::read(main, object).ok_or_else(broken)?;
    let text = std::mem::take(&mut old.text);
    let lacks = std::mem::take(&mut old.lacks);
    let mut d = Doc::new(&old.main, &old.table, &old.data);
    let spans = |list: &[word6::Piece]| {
        let cut = |r: &std::ops::Range<usize>| old.props.get(r.clone()).unwrap_or(&[]);
        list.iter()
            .map(|p| Span {
                from: p.from,
                to: p.to,
                style: p.style,
                list: cut(&p.list),
                more: cut(&p.more),
            })
            .collect()
    };
    d.text = text;
    d.runs = spans(&old.runs);
    d.paras = spans(&old.paras);
    d.parts.lacks = lacks;
    d.parts.skipped = old.skipped;
    Ok(build(d))
}

/// 有上千条属性的是坏文件，几千处都用它就装不下了：同一种只留最后一条，再多的不要。
fn few(mut list: Vec<Sprm<'_>>) -> Vec<Sprm<'_>> {
    const MOST: usize = 1000;
    if list.len() > MOST {
        let mut seen = HashSet::new();
        list.reverse();
        list.retain(|s| seen.insert(s.0) && seen.len() <= MOST);
        list.reverse();
        list.shrink_to_fit();
    }
    list
}

fn build(mut d: Doc<'_>) -> Package {
    let (main, table) = (d.main, d.table);
    let standard = d.read_styles();
    d.read_art();

    let count = |at: usize| u32_at(main, at).unwrap_or(0) as usize;
    let body = count(0x4C);
    let foot = body;
    let head = foot + count(0x50);
    let said = head + count(0x54) + count(0x58);
    let end = said + count(0x5C);
    let frames = end + count(0x60);
    let head_frames = frames + count(0x64);

    for (which, refs) in [2, 46].into_iter().enumerate() {
        let (at, kinds) = plc(block(main, table, refs), 2);
        for (n, (cp, k)) in at.iter().zip(kinds).enumerate() {
            d.notes.insert(*cp, (which, n + 1, u16_at(k, 0) == Some(0)));
        }
    }
    let (at, _) = plc(block(main, table, 22), 4);
    for (cp, name) in at.into_iter().zip(names(block(main, table, 21))) {
        d.marks.entry(cp).or_default().push(name);
    }
    for (which, (n, base)) in [(56, frames), (58, head_frames)].into_iter().enumerate() {
        let (at, _) = plc(block(main, table, n), 22);
        d.boxes[which] = at.windows(2).map(|w| (base + w[0], base + w[1])).collect();
    }
    let (at, seds) = plc(block(main, table, 6), 12);
    for (i, s) in seds.iter().enumerate() {
        // 正文以外的节没有内容。
        if i > 0 && at.get(i).is_some_and(|from| *from >= body) {
            break;
        }
        let fc = u32_at(s, 2).unwrap_or(u32::MAX) as usize;
        let list = u16_at(main, fc)
            .and_then(|n| main.get(fc + 2..(fc + 2 + usize::from(n)).min(main.len())))
            .map(sprms);
        d.sections.push((
            at.get(i + 1).copied().unwrap_or(body).min(body),
            few(list.unwrap_or_default()),
        ));
    }

    d.parts.link("", "officeDocument", DOC);
    // 页眉页脚：每节六段，头六段是脚注的分隔线。
    let (heads, _) = plc(block(main, table, 11), 0);
    let mut refs: Vec<String> = Vec::new();
    for s in 0..d.sections.len() {
        let mut out = String::new();
        for (k, (tag, kind)) in [
            ("header", "even"),
            ("header", "default"),
            ("footer", "even"),
            ("footer", "default"),
            ("header", "first"),
            ("footer", "first"),
        ]
        .into_iter()
        .enumerate()
        {
            let i = 6 + s * 6 + k;
            let (Some(a), Some(z)) = (heads.get(i), heads.get(i + 1)) else {
                continue;
            };
            // 空的沿用上一节；最后多一个段落标记。
            if *z <= *a + 1 {
                continue;
            }
            let path = format!("word/{tag}{i}.xml");
            d.part.clone_from(&path);
            d.in_head = true;
            let body = d.story(head + a, head + z - 1);
            d.in_head = false;
            let root = if tag == "header" { "hdr" } else { "ftr" };
            d.parts.put(&path, format!("<{root} {NS}>{body}</{root}>"));
            let id = d.parts.link(DOC, tag, &path);
            out.push_str(&format!("<{tag}Reference type=\"{kind}\" r:id=\"{id}\"/>"));
        }
        refs.push(out);
    }
    for (texts, base, name) in [(3, foot, "footnote"), (47, end, "endnote")] {
        let (at, _) = plc(block(main, table, texts), 0);
        if at.len() < 2 {
            continue;
        }
        let path = format!("word/{name}s.xml");
        d.part.clone_from(&path);
        let mut out = String::new();
        for (n, w) in at.windows(2).enumerate() {
            let text = d.story(base + w[0], base + w[1]);
            if !text.is_empty() {
                out.push_str(&format!("<{name} id=\"{}\">{text}</{name}>", n + 1));
            }
        }
        d.parts.put(&path, format!("<{name}s {NS}>{out}</{name}s>"));
        d.parts.link(DOC, &format!("{name}s"), &path);
    }

    d.comments(said);
    DOC.clone_into(&mut d.part);
    let ends: Vec<(usize, String)> = d
        .sections
        .iter()
        .zip(&refs)
        .map(|((to, list), refs)| (*to, section(list, refs)))
        .collect();
    let mut out = String::new();
    let mut from = 0;
    for (n, (to, props)) in ends.iter().enumerate() {
        let last = n + 1 == ends.len();
        let mut text = d.story(from, (*to).min(body));
        if last {
            text.push_str(props);
        } else if let Some(at) = text
            .rfind("<p>")
            .filter(|at| !text[*at..].contains("</tbl>"))
        {
            // 一节的最后一段带着这一节的设置。
            let rest = text.split_off(at + 3);
            match rest.strip_prefix("<pPr>") {
                Some(r) => text.push_str(&format!("<pPr>{props}{r}")),
                None => text.push_str(&format!("<pPr>{props}</pPr>{rest}")),
            }
        } else {
            text.push_str(&format!("<p><pPr>{props}</pPr></p>"));
        }
        out.push_str(&text);
        from = *to;
    }
    if ends.is_empty() {
        out = d.story(0, body);
    }
    d.parts
        .put(DOC, format!("<document {NS}><body>{out}</body></document>"));

    let styles = d.styles_xml(standard);
    d.parts.put("word/styles.xml", styles);
    d.parts.link(DOC, "styles", "word/styles.xml");
    let lists = d.numbering();
    d.parts.put("word/numbering.xml", lists);
    d.parts.link(DOC, "numbering", "word/numbering.xml");
    let dop = block(main, table, 31);
    // 2000 版起才有后面这些开关；97 版段前段后是相加的。
    let copts = u32_at(dop, 510).unwrap_or(0xC);
    let mut set = format!(
        "<defaultTabStop val=\"{}\"/>",
        u16_at(dop, 10).filter(|v| *v > 0).unwrap_or(720)
    );
    if dop.first().is_some_and(|v| v & 1 != 0) {
        set.push_str("<evenAndOddHeaders/>");
    }
    if dop.get(6).is_some_and(|v| v & 0x20 != 0) {
        set.push_str("<mirrorMargins/>");
    }
    for (at, tag) in [(2, "footnotePr"), (52, "endnotePr")] {
        if let Some(v) = u16_at(dop, at) {
            set.push_str(&note_rules(
                tag,
                None,
                Some(u32::from(v >> 2)),
                Some((v & 3) as u8),
            ));
        }
    }
    set.push_str(&format!(
        "<compat><doNotUseHTMLParagraphAutoSpacing val=\"{}\"/><adjustLineHeightInTable val=\"{}\"/></compat>",
        copts >> 2 & 1,
        1 - (copts >> 3 & 1)
    ));
    d.parts.put(
        "word/settings.xml",
        format!("<settings {NS}>{set}</settings>"),
    );
    d.parts.link(DOC, "settings", "word/settings.xml");
    d.parts.finish()
}

const DOC: &str = "word/document.xml";

/// 一串名字（书签的）：每个前面写着几个字。
fn names(d: &[u8]) -> Vec<String> {
    let n = usize::from(
        u16_at(d, 2)
            .filter(|_| u16_at(d, 0) == Some(0xFFFF))
            .unwrap_or(0),
    );
    let mut at = 6;
    (0..n)
        .map_while(|_| {
            let len = usize::from(u16_at(d, at)?) * 2;
            let s = d.get(at + 2..at + 2 + len)?;
            at += 2 + len;
            Some(wide(s))
        })
        .collect()
}

fn fonts(d: &[u8]) -> Vec<String> {
    let n = usize::from(u16_at(d, 0).unwrap_or(0));
    let mut at = 4;
    let mut out = Vec::new();
    for _ in 0..n {
        let Some(len) = u8_at(d, at) else { break };
        let one = d
            .get(at + 1..(at + 1 + usize::from(len)).min(d.len()))
            .unwrap_or(&[]);
        let name = one.get(39..).map(wide).unwrap_or_default();
        out.push(
            name.split('\0')
                .next()
                .unwrap_or("")
                .trim_start_matches('@')
                .to_owned(),
        );
        at += 1 + usize::from(len);
    }
    out
}

/// 16 种固定的颜色。
pub(super) const INKS: [[u8; 3]; 17] = [
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 255],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [255, 255, 0],
    [255, 255, 255],
    [0, 0, 128],
    [0, 128, 128],
    [0, 128, 0],
    [128, 0, 128],
    [128, 0, 0],
    [128, 128, 0],
    [128, 128, 128],
    [192, 192, 192],
];

fn ink(i: u8) -> String {
    match INKS.get(usize::from(i)).filter(|_| i > 0) {
        Some(c) => hex(*c),
        None => "auto".into(),
    }
}

fn color_ref(v: u32) -> String {
    if v >> 24 != 0 {
        "auto".into()
    } else {
        hex([v as u8, (v >> 8) as u8, (v >> 16) as u8])
    }
}

const BORDERS: [&str; 28] = [
    "none",
    "single",
    "thick",
    "double",
    "single",
    "single",
    "dotted",
    "dashed",
    "dotDash",
    "dotDotDash",
    "triple",
    "thinThickSmallGap",
    "thickThinSmallGap",
    "thinThickThinSmallGap",
    "thinThickMediumGap",
    "thickThinMediumGap",
    "thinThickThinMediumGap",
    "thinThickLargeGap",
    "thickThinLargeGap",
    "thinThickThinLargeGap",
    "wave",
    "doubleWave",
    "dashSmallGap",
    "dashDotStroked",
    "threeDEmboss",
    "threeDEngrave",
    "outset",
    "inset",
];

/// 一条边框：4 个字节的老写法，或 8 个字节带真彩色的。没写是 `None`，写明没有的是 `none`。
fn border(name: &str, d: &[u8]) -> Option<String> {
    let (width, kind, color, space) = if d.len() >= 8 {
        (d[4], d[5], color_ref(u32_at(d, 0)?), d[6])
    } else {
        (*d.first()?, *d.get(1)?, ink(*d.get(2)?), *d.get(3)?)
    };
    if d.len() < 8 && d[..4] == [0; 4] {
        return None;
    }
    if kind == 0 || kind == 255 {
        return Some(format!("<{name} val=\"nil\"/>"));
    }
    let k = BORDERS.get(usize::from(kind)).unwrap_or(&"single");
    Some(format!(
        "<{name} val=\"{k}\" sz=\"{width}\" space=\"{}\" color=\"{color}\"/>",
        space & 31
    ))
}

const SHADES: [&str; 38] = [
    "clear",
    "solid",
    "pct5",
    "pct10",
    "pct20",
    "pct25",
    "pct30",
    "pct40",
    "pct50",
    "pct60",
    "pct70",
    "pct75",
    "pct80",
    "pct90",
    "horzStripe",
    "vertStripe",
    "reverseDiagStripe",
    "diagStripe",
    "horzCross",
    "diagCross",
    "thinHorzStripe",
    "thinVertStripe",
    "thinReverseDiagStripe",
    "thinDiagStripe",
    "thinHorzCross",
    "thinDiagCross",
    "clear",
    "clear",
    "clear",
    "clear",
    "clear",
    "clear",
    "clear",
    "clear",
    "clear",
    "pct2",
    "pct7",
    "pct12",
];

fn shade(d: &[u8]) -> Option<String> {
    let (fore, back, kind) = if d.len() >= 10 {
        (
            color_ref(u32_at(d, 0)?),
            color_ref(u32_at(d, 4)?),
            u16_at(d, 8)?,
        )
    } else {
        let v = u16_at(d, 0)?;
        if v == 0xFFFF {
            return None;
        }
        (ink((v & 31) as u8), ink((v >> 5 & 31) as u8), v >> 10)
    };
    if kind == 0xFFFF {
        return None;
    }
    let k = match kind {
        38 => "pct15",
        39 => "pct17",
        40 => "pct22",
        41 => "pct27",
        42 => "pct32",
        43 => "pct35",
        44 => "pct37",
        45 => "pct42",
        46 => "pct45",
        47 => "pct47",
        48 => "pct52",
        49 => "pct55",
        50 => "pct57",
        51 => "pct62",
        k => SHADES.get(usize::from(k)).unwrap_or(&"clear"),
    };
    Some(format!(
        "<shd val=\"{k}\" color=\"{fore}\" fill=\"{back}\"/>"
    ))
}

/// 编号的写法，和新格式的名字一一对应。
const COUNTS: [&str; 58] = [
    "decimal",
    "upperRoman",
    "lowerRoman",
    "upperLetter",
    "lowerLetter",
    "ordinal",
    "cardinalText",
    "ordinalText",
    "hex",
    "chicago",
    "ideographDigital",
    "japaneseCounting",
    "aiueo",
    "iroha",
    "decimalFullWidth",
    "decimalHalfWidth",
    "japaneseLegal",
    "japaneseDigitalTenThousand",
    "decimalEnclosedCircle",
    "decimalFullWidth2",
    "aiueoFullWidth",
    "irohaFullWidth",
    "decimalZero",
    "bullet",
    "ganada",
    "chosung",
    "decimalEnclosedFullstop",
    "decimalEnclosedParen",
    "decimalEnclosedCircleChinese",
    "ideographEnclosedCircle",
    "ideographTraditional",
    "ideographZodiac",
    "ideographZodiacTraditional",
    "taiwaneseCounting",
    "ideographLegalTraditional",
    "taiwaneseCountingThousand",
    "taiwaneseDigital",
    "chineseCounting",
    "chineseLegalSimplified",
    "chineseCountingThousand",
    "koreanDigital",
    "koreanCounting",
    "koreanLegal",
    "koreanDigital2",
    "hebrew1",
    "arabicAlpha",
    "hebrew2",
    "arabicAbjad",
    "hindiVowels",
    "hindiConsonants",
    "hindiNumbers",
    "hindiCounting",
    "thaiLetters",
    "thaiNumbers",
    "thaiCounting",
    "vietnameseCounting",
    "decimal",
    "numberInDash",
];

pub fn count_name(n: u8) -> &'static str {
    COUNTS.get(usize::from(n)).copied().unwrap_or("none")
}

/// 一段：从哪到哪（不含结尾的标记），结尾是什么。
struct Para<'a> {
    from: usize,
    to: usize,
    style: u16,
    list: Vec<Sprm<'a>>,
    /// 套在第几层表格里；是不是一行的结尾、一格的结尾。
    depth: i32,
    row: bool,
    cell: bool,
}

/// 表格的一格。
#[derive(Clone, Default)]
struct Cell<'a> {
    left: i32,
    right: i32,
    flags: u16,
    /// 上、左、下、右。
    /// 上、左、下、右、两条斜线。
    edges: [Option<Edge<'a>>; 6],
    shade: Option<String>,
    pad: [Option<i32>; 4],
}

#[derive(Clone)]
struct Edge<'a> {
    d: &'a [u8],
    color: Option<u32>,
}

impl Edge<'_> {
    fn xml(&self, name: &str) -> Option<String> {
        if let (Some(c), 4) = (self.color.filter(|c| *c != 0xFF00_0000), self.d.len()) {
            let mut v = [0u8; 8];
            v[..4].copy_from_slice(&c.to_le_bytes());
            v[4..7].copy_from_slice(&[self.d[0], self.d[1], self.d[3]]);
            return if self.d == [0; 4] {
                None
            } else {
                border(name, &v)
            };
        }
        border(name, self.d)
    }
}

struct Row<'a> {
    cells: Vec<Cell<'a>>,
    table: Vec<Sprm<'a>>,
}

fn row<'a>(list: &[Sprm<'a>]) -> Row<'a> {
    let mut cells: Vec<Cell<'a>> = Vec::new();
    let range =
        |v: &[u8], n: usize| usize::from(b(v)).min(n)..usize::from(u8_at(v, 1).unwrap_or(0)).min(n);
    for (op, v) in list {
        match op {
            0xD608 => {
                let n = usize::from(b(v));
                let at = |i: usize| i32::from(i16_at(v, 1 + i * 2).unwrap_or(0));
                cells = (0..n)
                    .map(|i| Cell {
                        left: at(i),
                        right: at(i + 1),
                        ..Cell::default()
                    })
                    .collect();
                for (i, c) in cells.iter_mut().enumerate() {
                    let Some(t) = v.get(1 + (n + 1) * 2 + i * 20..1 + (n + 1) * 2 + (i + 1) * 20)
                    else {
                        break;
                    };
                    c.flags = u16_at(t, 0).unwrap_or(0);
                    for (k, e) in c.edges.iter_mut().take(4).enumerate() {
                        *e = Some(Edge {
                            d: &t[4 + k * 4..8 + k * 4],
                            color: None,
                        });
                    }
                }
            }
            0xD609 => {
                for (c, s) in cells.iter_mut().zip(v.chunks_exact(2)) {
                    c.shade = shade(s);
                }
            }
            0xD612 | 0xD616 | 0xD60C => {
                let skip = match op {
                    0xD612 => 0,
                    0xD616 => 22,
                    _ => 44,
                };
                for (c, s) in cells.iter_mut().skip(skip).zip(v.chunks_exact(10)) {
                    c.shade = shade(s);
                }
            }
            0xD61A..=0xD61D => {
                for (c, s) in cells.iter_mut().zip(v.chunks_exact(4)) {
                    if let Some(e) = &mut c.edges[usize::from(op - 0xD61A)] {
                        e.color = u32_at(s, 0);
                    }
                }
            }
            0xD620 | 0xD62F => {
                let (r, which) = (range(v, cells.len()), u8_at(v, 2).unwrap_or(0));
                let Some(d) = v.get(3..).filter(|d| d.len() >= 4 && !r.is_empty()) else {
                    continue;
                };
                for c in &mut cells[r] {
                    for (k, e) in c.edges.iter_mut().enumerate() {
                        if which >> k & 1 != 0 {
                            *e = Some(Edge { d, color: None });
                        }
                    }
                }
            }
            0x7627 => {
                for c in cells.get_mut(range(v, usize::MAX)).unwrap_or(&mut []) {
                    c.shade = shade(v.get(2..).unwrap_or(&[]));
                }
            }
            0xD62B => {
                if let Some(c) = cells.get_mut(usize::from(b(v))) {
                    c.flags = c.flags & !0x60 | u16::from(u8_at(v, 1).unwrap_or(0) & 3) << 5;
                }
            }
            0x7629 => {
                for c in cells.get_mut(range(v, usize::MAX)).unwrap_or(&mut []) {
                    c.flags = c.flags & !0x1C | (u16_at(v, 2).unwrap_or(0) & 7) << 2;
                }
            }
            0xD62C => {
                for c in cells.get_mut(range(v, usize::MAX)).unwrap_or(&mut []) {
                    c.flags = c.flags & !0x180 | u16::from(u8_at(v, 2).unwrap_or(0) & 3) << 7;
                }
            }
            0xD632 => {
                let (r, which) = (range(v, cells.len()), u8_at(v, 2).unwrap_or(0));
                if !r.is_empty() && u8_at(v, 3) == Some(3) {
                    for c in &mut cells[r] {
                        for (k, p) in c.pad.iter_mut().enumerate() {
                            if which >> k & 1 != 0 {
                                *p = i16_at(v, 4).map(i32::from);
                            }
                        }
                    }
                }
            }
            0x5624 => {
                let r = range(v, cells.len());
                for (k, c) in cells.iter_mut().enumerate().filter(|(k, _)| r.contains(k)) {
                    c.flags = c.flags & !3 | if k == r.start { 1 } else { 2 };
                }
            }
            0x7623 => {
                let r = range(v, cells.len());
                let w = i(v.get(2..).unwrap_or(&[]));
                for k in r {
                    let more = w - (cells[k].right - cells[k].left);
                    cells[k].right += more;
                    for c in &mut cells[k + 1..] {
                        c.left += more;
                        c.right += more;
                    }
                }
            }
            _ => {}
        }
    }
    Row {
        cells,
        table: list.to_vec(),
    }
}

pub(super) fn last<'a>(list: &[Sprm<'a>], ids: &[u16]) -> Option<&'a [u8]> {
    list.iter().rev().find(|s| ids.contains(&s.0)).map(|s| s.1)
}

impl<'a> Doc<'a> {
    fn new(main: &'a [u8], table: &'a [u8], data: &'a [u8]) -> Doc<'a> {
        Doc {
            main,
            table,
            data,
            text: Vec::new(),
            runs: Vec::new(),
            paras: Vec::new(),
            fonts: fonts(block(main, table, 15)),
            styles: Vec::new(),
            shapes: HashMap::new(),
            spots: HashMap::new(),
            blips: Vec::new(),
            stored: HashMap::new(),
            own: None,
            linked: None,
            pictures: 0,
            boxes: Default::default(),
            in_head: false,
            notes: HashMap::new(),
            marks: BTreeMap::new(),
            sections: Vec::new(),
            remarks: BTreeMap::new(),
            people: names(block(main, table, 51)),
            parts: Parts::default(),
            part: DOC.into(),
            deep: 0,
            bullets: RefCell::default(),
            fields: Vec::new(),
        }
    }

    /// 文字，和每个字、每一段的属性。
    fn read_text(&mut self) -> Option<()> {
        let clx = block(self.main, self.table, 33);
        let mut at = 0;
        let mut extra: Vec<&'a [u8]> = Vec::new();
        while clx.get(at) == Some(&1) {
            let n = usize::from(u16_at(clx, at + 1)?);
            extra.push(clx.get(at + 3..at + 3 + n)?);
            at += 3 + n;
        }
        let pieces = clx.get(at + 5..).filter(|_| clx.get(at) == Some(&2))?;
        let (cps, pcds) = plc(pieces, 8);
        let runs = self.pages(12, false);
        let paras = self.pages(13, true);
        for (k, p) in pcds.iter().enumerate() {
            // 字数是文件里写的，不能信：总共不会比文件长。
            let (from, to) = (cps[k], cps[k + 1].min(self.main.len()));
            self.parts.skipped += usize::from(to < cps[k + 1]);
            if to <= from || from != self.text.len() {
                continue;
            }
            let fc = u32_at(p, 2)?;
            let prm = usize::from(u16_at(p, 6)?);
            let more = if prm & 1 != 0 {
                extra.get(prm >> 1).copied().unwrap_or(&[])
            } else {
                &[]
            };
            let (start, wide) = if fc & 0x4000_0000 != 0 {
                ((fc & 0x3FFF_FFFF) as usize / 2, 1)
            } else {
                (fc as usize, 2)
            };
            let n = to - from;
            let bytes = self
                .main
                .get(start..(start + n * wide).min(self.main.len()))?;
            if wide == 2 {
                self.text.extend(
                    bytes
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]])),
                );
            } else {
                self.text.extend(
                    encoding_rs::WINDOWS_1252
                        .decode_without_bom_handling(bytes)
                        .0
                        .encode_utf16(),
                );
            }
            self.text.resize(to, 0x20);
            for (list, out) in [(&runs, &mut self.runs), (&paras, &mut self.paras)] {
                let mut at = start;
                let end = start + n * wide;
                let mut i = list.partition_point(|r| r.1 <= start);
                while at < end {
                    let (a, z, style, props) = match list.get(i) {
                        Some(r) if r.0 <= at => (at, r.1.min(end), r.2, r.3),
                        Some(r) => (at, r.0.min(end), 0, &[][..]),
                        None => (at, end, 0, &[][..]),
                    };
                    out.push(Span {
                        from: from + (a - start) / wide,
                        to: from + (z - start).div_ceil(wide),
                        style,
                        list: props,
                        more,
                    });
                    at = z;
                    if list.get(i).is_some_and(|r| r.1 <= at) {
                        i += 1;
                    }
                }
            }
        }
        Some(())
    }

    /// 存属性的那些 512 字节的页：从哪个字节到哪个字节、样式、属性。
    fn pages(&self, n: usize, para: bool) -> Vec<(usize, usize, u16, &'a [u8])> {
        let (_, list) = plc(block(self.main, self.table, n), 4);
        let mut out = Vec::new();
        // 每一页只用一次，不会比文件里的多。
        for p in list.into_iter().take(self.main.len() / 512 + 1) {
            let at = (u32_at(p, 0).unwrap_or(0) & 0x3F_FFFF) as usize * 512;
            let Some(page) = self.main.get(at..at + 512) else {
                continue;
            };
            let count = usize::from(page[511]);
            let size = if para { 13 } else { 1 };
            for i in 0..count {
                let (Some(a), Some(z)) = (u32_at(page, i * 4), u32_at(page, i * 4 + 4)) else {
                    break;
                };
                let Some(o) = page
                    .get((count + 1) * 4 + i * size)
                    .map(|o| usize::from(*o) * 2)
                else {
                    break;
                };
                let mut one = (a as usize, z as usize, 0u16, &[][..]);
                if o > 0 {
                    let cb = usize::from(page[o.min(510)]);
                    let (from, len) = match (para, cb) {
                        (false, _) => (o + 1, cb),
                        (true, 0) => (o + 2, usize::from(page[(o + 1).min(510)]) * 2),
                        (true, _) => (o + 1, cb * 2 - 1),
                    };
                    let d = page.get(from..(from + len).min(511)).unwrap_or(&[]);
                    if para {
                        one.2 = u16_at(d, 0).unwrap_or(0);
                        one.3 = d.get(2..).unwrap_or(&[]);
                    } else {
                        one.3 = d;
                    }
                }
                out.push(one);
            }
        }
        out.sort_by_key(|r| r.0);
        // 一个字只归一条管；坏文件里才会叠着。
        let mut end = 0;
        out.retain_mut(|r| {
            r.0 = r.0.max(end);
            end = end.max(r.1);
            r.0 < r.1
        });
        out
    }

    /// 样式表；返回默认的三种字体。
    fn read_styles(&mut self) -> [u16; 3] {
        let d = block(self.main, self.table, 1);
        let head = usize::from(u16_at(d, 0).unwrap_or(0));
        let n = usize::from(u16_at(d, 2).unwrap_or(0));
        let base = usize::from(u16_at(d, 4).unwrap_or(10));
        let fonts = [14, 16, 18].map(|i| u16_at(d, i).unwrap_or(0));
        let mut at = 2 + head;
        for _ in 0..n {
            let Some(len) = u16_at(d, at).map(usize::from) else {
                break;
            };
            let s = d.get(at + 2..(at + 2 + len).min(d.len())).unwrap_or(&[]);
            at += 2 + len + len % 2;
            self.styles.push(style(s, base));
        }
        fonts
    }

    fn read_art(&mut self) {
        let d = block(self.main, self.table, 50);
        // 总表后面跟着正文的画、页眉的画，每幅前面多一个字节。
        let size = |at: usize| u32_at(d, at + 4).map(|n| at + 8 + n as usize);
        let Some(mut at) = size(0) else { return };
        if let Some(store) = escher::records(&d[..at.min(d.len())])
            .first()
            .and_then(|g| g.kid(0xF001))
        {
            self.blips = escher::blips(store, self.main);
        }
        while at + 9 <= d.len() {
            let Some(end) = size(at + 1) else { break };
            for dg in escher::records(&d[at + 1..end.min(d.len())])
                .iter()
                .filter(|r| r.kind == 0xF002)
            {
                let (list, _) = escher::shapes(dg);
                self.shapes.extend(list.into_iter().map(|s| (s.id, s)));
            }
            at = end;
        }
        let count = |at: usize| u32_at(self.main, at).unwrap_or(0) as usize;
        for (n, base) in [(40, 0), (41, count(0x4C) + count(0x50))] {
            let (at, spas) = plc(block(self.main, self.table, n), 26);
            for (cp, s) in at.iter().zip(spas) {
                let v = |i: usize| i32_at(s, i).unwrap_or(0);
                let rect = [v(4), v(8), v(12), v(16)];
                self.spots.insert(
                    base + cp,
                    Spot {
                        shape: v(0) as u32,
                        rect,
                        flags: u16_at(s, 20).unwrap_or(0),
                    },
                );
            }
        }
    }

    // ---- 段落 ----

    fn split(&self, from: usize, to: usize) -> Vec<Para<'a>> {
        let to = to.min(self.text.len());
        let mut out = Vec::new();
        let mut start = from;
        let mut push = |start: usize, at: usize, mark: u16| {
            let i = self.paras.partition_point(|s| s.to <= at);
            let s = self.paras.get(i).filter(|s| s.from <= at);
            let mut list = s.map(|s| sprms(s.list)).unwrap_or_default();
            // 属性太长的，搬到了另一条流里。
            if let Some(v) = last(&list, &[0x6646, 0x6645]) {
                let at = u32_at(v, 0).unwrap_or(0) as usize;
                if let Some(d) = u16_at(self.data, at)
                    .and_then(|n| self.data.get(at + 2..at + 2 + usize::from(n)))
                {
                    list = sprms(d);
                }
            }
            list.extend(
                s.map(|s| sprms(s.more))
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|s| matches!(s.0 >> 10 & 7, 1 | 5)),
            );
            let on = |ids: &[u16]| last(&list, ids).is_some_and(|v| b(v) != 0);
            let inside = on(&[0x2416]);
            let depth = last(&list, &[0x6649])
                .and_then(|v| i32_at(v, 0))
                .unwrap_or(0)
                .max(i32::from(inside));
            let row = if depth > 1 {
                on(&[0x244C])
            } else {
                on(&[0x2417])
            };
            let cell = if depth > 1 { on(&[0x244B]) } else { mark == 7 };
            out.push(Para {
                from: start,
                to: at,
                style: s.map_or(0, |s| s.style),
                list,
                depth,
                row,
                cell,
            });
        };
        for at in from..to {
            let c = self.text[at];
            let end = c == 13 || c == 7 || (c == 12 && self.sections.iter().any(|s| s.0 == at + 1));
            if end {
                push(start, at, c);
                start = at + 1;
            }
        }
        if start < to {
            push(start, to, 0);
        }
        out
    }

    fn story(&mut self, from: usize, to: usize) -> String {
        if self.deep > 8 {
            return String::new();
        }
        self.deep += 1;
        let fields = std::mem::take(&mut self.fields);
        let list = self.split(from, to);
        let out = self.blocks(&list, 0);
        self.fields = fields;
        self.deep -= 1;
        out
    }

    fn blocks(&mut self, list: &[Para<'a>], depth: i32) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < list.len() {
            if list[i].depth <= depth || depth > 20 {
                self.paragraph(&list[i], &mut out);
                i += 1;
            } else {
                let n = list[i..].iter().take_while(|p| p.depth > depth).count();
                self.table(&list[i..i + n], depth + 1, &mut out);
                i += n;
            }
        }
        out
    }

    fn table(&mut self, list: &[Para<'a>], depth: i32, out: &mut String) {
        let mut rows: Vec<(Row<'a>, Vec<&[Para<'a>]>)> = Vec::new();
        let mut cells: Vec<&[Para<'a>]> = Vec::new();
        let mut start = 0;
        for (k, p) in list.iter().enumerate().filter(|(_, p)| p.depth == depth) {
            if p.row {
                let r = row(&p.list);
                rows.push((r, std::mem::take(&mut cells)));
                start = k + 1;
            } else if p.cell {
                cells.push(&list[start..=k]);
                start = k + 1;
            }
        }
        // 没有结尾的，当普通段落写出来，别丢了字。
        let rest: Vec<&Para<'a>> = cells
            .iter()
            .flat_map(|c| c.iter())
            .chain(&list[start..])
            .collect();
        // 浮动的位置不一样的行，是紧挨着的另一个表格。
        let spot =
            |r: &Row<'a>| [0x940E, 0x940F, 0x360D].map(|id| last(&r.table, &[id]).unwrap_or(&[]));
        let mut rows = &rows[..];
        while let Some((first, _)) = rows.first() {
            let n = rows
                .iter()
                .take_while(|r| spot(&r.0) == spot(first))
                .count();
            self.grid(&rows[..n], depth, out);
            rows = &rows[n..];
        }
        for p in rest {
            self.paragraph(p, out);
        }
    }

    fn grid(&mut self, rows: &[(Row<'a>, Vec<&[Para<'a>]>)], depth: i32, out: &mut String) {
        // 各行的格子边对齐成一套列。
        let mut edges: Vec<i32> = rows
            .iter()
            .flat_map(|r| r.0.cells.iter().flat_map(|c| [c.left, c.right]))
            .collect();
        edges.sort_unstable();
        edges.dedup_by(|a, b| *a - *b < 12);
        let col = |x: i32| edges.partition_point(|e| *e <= x + 11).saturating_sub(1);
        if let Some((first, _)) = rows.first() {
            out.push_str("<tbl>");
            out.push_str(&table_props(first, edges.first().copied().unwrap_or(0)));
            out.push_str("<tblGrid>");
            for w in edges.windows(2) {
                out.push_str(&format!("<gridCol w=\"{}\"/>", w[1] - w[0]));
            }
            out.push_str("</tblGrid>");
        }
        for (y, (r, texts)) in rows.iter().enumerate() {
            // 每一行都带着整个表格的边框；和头一行不一样的，落实到格子上。
            let pad = padding(&r.table);
            let pad = (pad != padding(&rows[0].0.table)).then_some(pad);
            let own =
                table_borders(&r.table).filter(|b| Some(*b) != table_borders(&rows[0].0.table));
            out.push_str("<tr><trPr>");
            let before = r.cells.first().map_or(0, |c| col(c.left));
            if before > 0 {
                out.push_str(&format!("<gridBefore val=\"{before}\"/>"));
            }
            if let Some(h) = last(&r.table, &[0x9407]).map(i).filter(|h| *h != 0) {
                out.push_str(&format!(
                    "<trHeight val=\"{}\" hRule=\"{}\"/>",
                    h.abs(),
                    if h < 0 { "exact" } else { "atLeast" }
                ));
            }
            if last(&r.table, &[0x3403, 0x3466]).is_some_and(|v| b(v) != 0) {
                out.push_str("<cantSplit/>");
            }
            if last(&r.table, &[0x3404]).is_some_and(|v| b(v) != 0) {
                out.push_str("<tblHeader/>");
            }
            out.push_str("</trPr>");
            let mut k = 0;
            while k < r.cells.len() {
                let mut c = r.cells[k].clone();
                let text = texts.get(k).copied().unwrap_or(&[]);
                k += 1;
                // 横着并掉的，宽度归前一格。
                while c.flags & 3 == 1 && r.cells.get(k).is_some_and(|n| n.flags & 3 == 2) {
                    c.right = r.cells[k].right;
                    c.edges[3].clone_from(&r.cells[k].edges[3]);
                    k += 1;
                }
                let span = col(c.right).saturating_sub(col(c.left)).max(1);
                out.push_str(&format!(
                    "<tc><tcPr><tcW w=\"{}\" type=\"dxa\"/>",
                    c.right - c.left
                ));
                if span > 1 {
                    out.push_str(&format!("<gridSpan val=\"{span}\"/>"));
                }
                let joined = c.flags >> 5 & 3;
                match joined {
                    0 => {}
                    1 => out.push_str("<vMerge/>"),
                    _ => out.push_str("<vMerge val=\"restart\"/>"),
                }
                out.push_str("<tcBorders>");
                let inner = [
                    y > 0,
                    c.left != r.cells[0].left,
                    y + 1 < rows.len(),
                    k < r.cells.len(),
                ];
                for (i, name) in ["top", "left", "bottom", "right"].into_iter().enumerate() {
                    let x = c.edges[i].as_ref().and_then(|e| e.xml(name)).or_else(|| {
                        let (d, size) = own?;
                        let i = if inner[i] { 4 + i % 2 } else { i };
                        Some(
                            border(name, d.get(i * size..(i + 1) * size)?)
                                .unwrap_or_else(|| format!("<{name} val=\"nil\"/>")),
                        )
                    });
                    out.push_str(&x.unwrap_or_default());
                }
                for (e, name) in c.edges[4..].iter().zip(["tl2br", "tr2bl"]) {
                    let x = e.as_ref().and_then(|e| e.xml(name));
                    out.push_str(&x.unwrap_or_default());
                }
                out.push_str("</tcBorders>");
                out.push_str(c.shade.as_deref().unwrap_or(""));
                if let Some(pad) = pad {
                    for (p, d) in c.pad.iter_mut().zip(pad) {
                        p.get_or_insert(d);
                    }
                }
                if c.pad.iter().any(Option::is_some) {
                    out.push_str("<tcMar>");
                    for (p, name) in c.pad.iter().zip(["top", "left", "bottom", "right"]) {
                        if let Some(p) = p {
                            out.push_str(&format!("<{name} w=\"{p}\" type=\"dxa\"/>"));
                        }
                    }
                    out.push_str("</tcMar>");
                }
                let flow = match c.flags >> 2 & 7 {
                    1 | 5 => "tbRl",
                    3 => "btLr",
                    _ => "",
                };
                if !flow.is_empty() {
                    out.push_str(&format!("<textDirection val=\"{flow}\"/>"));
                }
                let v = ["top", "center", "bottom", "top"][usize::from(c.flags >> 7 & 3)];
                out.push_str(&format!("<vAlign val=\"{v}\"/></tcPr>"));
                let inner = if joined == 1 {
                    String::new()
                } else {
                    self.blocks(text, depth)
                };
                out.push_str(if inner.is_empty() { "<p/>" } else { &inner });
                out.push_str("</tc>");
            }
            out.push_str("</tr>");
        }
        if !rows.is_empty() {
            out.push_str("</tbl>");
        }
    }

    fn paragraph(&mut self, p: &Para<'a>, out: &mut String) {
        let mark = self.runs_in(p.to, p.to + 1).into_iter().next();
        let mark = mark
            .map(|(_, _, l)| {
                let mut s = self.run_props(&l, Some(p.style));
                if last(&l, &[0x0800]).is_some_and(|v| b(v) != 0) {
                    s.push_str(&format!("<del{}/>", self.by(&l, 0x4863, 0x6864)));
                }
                s
            })
            .unwrap_or_default();
        // 浮动的表格里，每段都带着给老版本看的图文框，不能当真。
        let mut props = self.para_props(&p.list, if p.depth > 0 { None } else { Some(p.style) });
        if p.style != 0
            && self
                .styles
                .get(usize::from(p.style))
                .is_some_and(Option::is_some)
        {
            props.insert_str(0, &format!("<pStyle val=\"s{}\"/>", p.style));
        }
        if !mark.is_empty() {
            props.push_str(&format!("<rPr>{mark}</rPr>"));
        }
        out.push_str("<p>");
        if !props.is_empty() {
            out.push_str(&format!("<pPr>{props}</pPr>"));
        }
        for name in self
            .marks
            .range(p.from..=p.to.max(p.from))
            .flat_map(|m| m.1)
        {
            out.push_str(&format!("<bookmarkStart name=\"{}\"/>", escape(name)));
        }
        let marks: Vec<(usize, String)> = if self.part == DOC {
            let some = self.remarks.range(p.from..=p.to.max(p.from));
            some.map(|(at, s)| (*at, s.clone())).collect()
        } else {
            Vec::new()
        };
        let mut marks = marks.into_iter().peekable();
        for (mut from, to, list) in self.runs_in(p.from, p.to) {
            while let Some((at, s)) = marks.next_if(|m| m.0 < to) {
                if at > from {
                    self.run(from, at, &list, p.style, out);
                    from = at;
                }
                out.push_str(&s);
            }
            self.run(from, to, &list, p.style, out);
        }
        for (_, s) in marks {
            out.push_str(&s);
        }
        out.push_str("</p>");
    }

    /// 批注：内容另成一篇，正文里留个记号；管哪些字，写在一种书签里。
    fn comments(&mut self, base: usize) {
        let (refs, what) = plc(block(self.main, self.table, 4), 30);
        let (texts, _) = plc(block(self.main, self.table, 5), 0);
        if what.is_empty() {
            return;
        }
        let mut owners = Vec::new();
        let mut rest = block(self.main, self.table, 36);
        while let Some(n) = u16_at(rest, 0).map(usize::from) {
            let Some(s) = rest.get(2..2 + n * 2) else {
                break;
            };
            owners.push(wide(s));
            rest = &rest[2 + n * 2..];
        }
        // 日期、回的是谁，2002 版起才有。
        let more = if u16_at(self.main, 0x98).is_some_and(|n| n > 112) {
            block(self.main, self.table, 112)
        } else {
            &[]
        };
        let tags = block(self.main, self.table, 37);
        let (starts, to) = plc(block(self.main, self.table, 42), 4);
        let (ends, _) = plc(block(self.main, self.table, 43), 0);
        let path = "word/comments.xml";
        path.clone_into(&mut self.part);
        let mut out = String::new();
        for (n, a) in what.iter().enumerate() {
            let (Some(from), Some(till)) = (texts.get(n), texts.get(n + 1)) else {
                break;
            };
            let body = self.story(base + from, base + till);
            let who = u16_at(a, 20).and_then(|i| owners.get(usize::from(i)));
            let extra = more.get(n * 18..n * 18 + 18).unwrap_or(&[]);
            let up = i32_at(extra, 10).filter(|v| *v < 0);
            let up = up.and_then(|v| n.checked_sub(v.unsigned_abs() as usize));
            let up = up.map(|u| format!(" parent=\"{u}\"")).unwrap_or_default();
            out.push_str(&format!(
                "<comment id=\"{n}\" author=\"{}\" date=\"{}\"{up}>{body}</comment>",
                escape(who.map_or("", String::as_str)),
                moment(i32_at(extra, 0).unwrap_or(0)),
            ));
            let tag = i32_at(a, 26).filter(|t| *t != -1);
            // 每条记号十二个字节，编号在第四个字节起。
            let range = tag.and_then(|t| {
                let at = (0..to.len()).find(|i| i32_at(tags, 6 + i * 12 + 4) == Some(t))?;
                let last = usize::from(u16_at(to[at], 0)?);
                Some((*starts.get(at)?, *ends.get(last)?))
            });
            if let Some((a, z)) = range.filter(|(a, z)| a <= z) {
                for (at, k) in [(a, "Start"), (z, "End")] {
                    let s = self.remarks.entry(at).or_default();
                    s.push_str(&format!("<commentRange{k} id=\"{n}\"/>"));
                }
            }
            if let Some(at) = refs.get(n) {
                let s = self.remarks.entry(*at).or_default();
                s.push_str(&format!("<r><commentReference id=\"{n}\"/></r>"));
            }
        }
        self.parts
            .put(path, format!("<comments {NS}>{out}</comments>"));
        self.parts.link(DOC, "comments", path);
    }

    /// 谁、什么时候改的；属性里一样写编号，一样写日期。
    fn by(&self, list: &[Sprm<'a>], who: u16, when: u16) -> String {
        let who = last(list, &[who]).and_then(|v| u16_at(v, 0));
        let who = who.and_then(|i| self.people.get(usize::from(i)));
        let who = who.filter(|w| *w != "Unknown").map_or("", String::as_str);
        let when = last(list, &[when]).and_then(|v| i32_at(v, 0)).unwrap_or(0);
        format!(" author=\"{}\" date=\"{}\"", escape(who), moment(when))
    }

    /// 这几个字分成几段不同的格式。
    fn runs_in(&self, from: usize, to: usize) -> Vec<(usize, usize, Vec<Sprm<'a>>)> {
        let mut out = Vec::new();
        // 接连几段补的常是同一份。
        let mut more: (&[u8], Vec<Sprm<'a>>) = Default::default();
        for s in &self.runs[self.runs.partition_point(|s| s.to <= from)..] {
            if s.from >= to {
                break;
            }
            if !std::ptr::eq(more.0, s.more) {
                let mut list = sprms(s.more);
                list.retain(|s| s.0 >> 10 & 7 == 2);
                more = (s.more, few(list));
            }
            let mut list = sprms(s.list);
            list.extend_from_slice(&more.1);
            out.push((s.from.max(from), s.to.min(to), list));
        }
        out
    }

    fn run(&mut self, from: usize, to: usize, list: &[Sprm<'a>], style: u16, out: &mut String) {
        let on = |id: u16| last(list, &[id]).is_some_and(|v| b(v) != 0);
        let special = on(0x0855);
        let mut props = self.run_props(list, Some(style));
        // 改过格式：有没有、谁、什么时候。
        if let Some(v) = last(list, &[0xCA89, 0xCA57]).filter(|v| b(v) != 0) {
            let who = u16_at(v, 1).and_then(|i| self.people.get(usize::from(i)));
            props.push_str(&format!(
                "<rPrChange author=\"{}\" date=\"{}\"/>",
                escape(who.map_or("", String::as_str)),
                moment(i32_at(v, 3).unwrap_or(0))
            ));
        }
        let (added, gone) = (on(0x0801), on(0x0800));
        let mut s = String::new();
        let mut text = String::new();
        let mut held: Vec<u16> = Vec::new();
        for at in from..to {
            let c = self.text[at];
            let code = self.fields.last() == Some(&true);
            let note = self.notes.get(&at).copied();
            let mut put = String::new();
            if let Some((which, n, custom)) = note.filter(|n| n.2 || c == 2) {
                let tag = ["footnoteReference", "endnoteReference"][which];
                put = format!(
                    "<{tag} id=\"{n}\"{}/>",
                    if custom {
                        " customMarkFollows=\"1\""
                    } else {
                        ""
                    }
                );
            }
            let plain = match c {
                // 嵌在行里的图形后面垫着的空图片。
                1 if special && at > 0 && self.text[at - 1] == 8 && self.sits(at - 1) => false,
                1 if special => {
                    let from = last(list, &[0x6A03]).and_then(|v| u32_at(v, 0));
                    if let (Some(from), false) = (from, on(0x0806) || on(0x080A)) {
                        put = self.inline(from as usize).unwrap_or_default();
                    }
                    false
                }
                2 if special => {
                    if put.is_empty() {
                        put = if self.part.contains("endnotes") {
                            "<endnoteRef/>"
                        } else {
                            "<footnoteRef/>"
                        }
                        .into();
                    }
                    false
                }
                8 if special => {
                    let sits = self.sits(at);
                    put = self.floating(at, sits).unwrap_or_default();
                    false
                }
                0x28 if special && last(list, &[0x6A09]).is_some() => {
                    let v = last(list, &[0x6A09]).unwrap_or(&[]);
                    let font = self.font(u16_at(v, 0).unwrap_or(0)).to_owned();
                    put = format!(
                        "<sym font=\"{}\" char=\"{:04X}\"/>",
                        escape(&font),
                        u16_at(v, 2).unwrap_or(0)
                    );
                    false
                }
                0x13 => {
                    self.fields.push(true);
                    put = "<fldChar fldCharType=\"begin\"/>".into();
                    false
                }
                0x14 => {
                    if let Some(f) = self.fields.last_mut() {
                        *f = false;
                    }
                    put = "<fldChar fldCharType=\"separate\"/>".into();
                    false
                }
                0x15 => {
                    self.fields.pop();
                    put = "<fldChar fldCharType=\"end\"/>".into();
                    false
                }
                9 => {
                    put = "<tab/>".into();
                    false
                }
                0x0B => {
                    put = "<br/>".into();
                    false
                }
                0x0C => {
                    put = "<br type=\"page\"/>".into();
                    false
                }
                0x0E => {
                    put = "<br type=\"column\"/>".into();
                    false
                }
                0x1E => {
                    put = "<noBreakHyphen/>".into();
                    false
                }
                0x1F => {
                    put = "<softHyphen/>".into();
                    false
                }
                0..0x20 => false,
                _ => true,
            };
            if !put.is_empty() || (!plain && !held.is_empty()) {
                if !held.is_empty() {
                    text = String::from_utf16_lossy(&held);
                    held.clear();
                }
                flush(&mut text, code, &mut s);
            }
            if !put.is_empty() && !(code && put == "<tab/>") {
                s.push_str(&put);
            }
            if plain {
                held.push(c);
            }
        }
        if !held.is_empty() {
            text = String::from_utf16_lossy(&held);
        }
        flush(&mut text, self.fields.last() == Some(&true), &mut s);
        if !s.is_empty() {
            if added {
                out.push_str(&format!("<ins{}>", self.by(list, 0x4804, 0x6805)));
            }
            if gone {
                out.push_str(&format!("<del{}>", self.by(list, 0x4863, 0x6864)));
            }
            out.push_str("<r>");
            if !props.is_empty() {
                out.push_str(&format!("<rPr>{props}</rPr>"));
            }
            out.push_str(&s);
            out.push_str("</r>");
            if gone {
                out.push_str("</del>");
            }
            if added {
                out.push_str("</ins>");
            }
        }
    }

    fn font(&self, n: u16) -> &str {
        self.fonts.get(usize::from(n)).map_or("", String::as_str)
    }

    /// 样式里这个开关开没开。
    fn style_on(&self, mut n: u16, op: u16) -> bool {
        for _ in 0..12 {
            let Some(Some(s)) = self.styles.get(usize::from(n)) else {
                return false;
            };
            if let Some(v) = last(&s.run, &[op]) {
                return b(v) & 1 != 0;
            }
            n = s.base;
        }
        false
    }

    /// 样式里定的是不是从右往左的段落。
    fn reversed(&self, mut n: u16) -> bool {
        for _ in 0..12 {
            let Some(Some(s)) = self.styles.get(usize::from(n)) else {
                return false;
            };
            if let Some(v) = last(&s.para, &[0x2441]) {
                return b(v) != 0;
            }
            n = s.base;
        }
        false
    }

    fn run_props(&self, list: &[Sprm<'a>], style: Option<u16>) -> String {
        let mut m: BTreeMap<&str, String> = BTreeMap::new();
        let mut faces: BTreeMap<&str, String> = BTreeMap::new();
        let (mut line, mut line_color) = (None, None);
        for (op, v) in list {
            let toggle = |name: &'static str| -> Option<String> {
                let v = match b(v) {
                    0x80 => return None,
                    0x81 => !style.is_some_and(|s| self.style_on(s, *op)),
                    v => v != 0,
                };
                Some(if v {
                    format!("<{name}/>")
                } else {
                    format!("<{name} val=\"0\"/>")
                })
            };
            let flag = match op {
                0x0835 => "b",
                0x0836 => "i",
                0x0837 => "strike",
                0x0838 => "outline",
                0x083A => "smallCaps",
                0x083B => "caps",
                0x083C => "vanish",
                0x2A53 => "dstrike",
                0x0839 => "shadow",
                0x0854 => "imprint",
                0x0858 => "emboss",
                0x085C => "bCs",
                0x085D => "iCs",
                0x085A => "rtl",
                0x0882 => "cs",
                0x0868 => "snapToGrid",
                _ => "",
            };
            if !flag.is_empty() {
                match toggle(flag) {
                    Some(x) => m.insert(flag, x),
                    None => m.remove(flag),
                };
                continue;
            }
            match op {
                0x4A30 => {
                    // 换了字符样式，前面的都不算。
                    m.clear();
                    faces.clear();
                    let n = u(v) as u16;
                    if n != 10
                        && self
                            .styles
                            .get(usize::from(n))
                            .is_some_and(|s| s.as_ref().is_some_and(|s| s.kind == 2))
                    {
                        m.insert("", format!("<rStyle val=\"s{n}\"/>"));
                    }
                }
                0x4A4F | 0x4A50 | 0x4A51 | 0x4A5E => {
                    let k = match op {
                        0x4A4F => "ascii",
                        0x4A50 => "eastAsia",
                        0x4A51 => "hAnsi",
                        _ => "cs",
                    };
                    let f = self.font(u(v) as u16);
                    if !f.is_empty() {
                        faces.insert(k, escape(f));
                    }
                }
                0x286F => {
                    let h = ["default", "eastAsia", "cs"]
                        .get(usize::from(b(v)))
                        .unwrap_or(&"default");
                    faces.insert("hint", (*h).into());
                }
                0x4A43 => {
                    m.insert("sz", format!("<sz val=\"{}\"/>", u(v)));
                }
                0x4A61 => {
                    m.insert("szCs", format!("<szCs val=\"{}\"/>", u(v)));
                }
                0xCA76 => {
                    let id = u32_at(v, 4).unwrap_or(0);
                    m.insert(
                        "fitText",
                        format!(
                            "<fitText val=\"{}\" id=\"{id}\"/>",
                            u32_at(v, 0).unwrap_or(0)
                        ),
                    );
                }
                // 两个字节：纵横混排还是双行合一，用什么括号、要不要压扁。
                0xCA78 => {
                    let more = usize::from(u8_at(v, 1).unwrap_or(0));
                    let kinds = ["none", "round", "square", "angle", "curly"];
                    let x = match b(v) & 3 {
                        2 => format!(
                            "<eastAsianLayout combine=\"1\" combineBrackets=\"{}\"/>",
                            kinds.get(more).unwrap_or(&"none")
                        ),
                        1 => format!(
                            "<eastAsianLayout vert=\"1\" vertCompress=\"{}\"/>",
                            u8::from(more != 0)
                        ),
                        _ => String::new(),
                    };
                    m.insert("eastAsianLayout", x);
                }
                0x4845 => {
                    m.insert("position", format!("<position val=\"{}\"/>", i(v)));
                }
                0x2A48 => {
                    let k = ["baseline", "superscript", "subscript"][usize::from(b(v).min(2))];
                    m.insert("vertAlign", format!("<vertAlign val=\"{k}\"/>"));
                }
                0x4852 => {
                    m.insert("w", format!("<w val=\"{}\"/>", u(v)));
                }
                0x8840 => {
                    m.insert("spacing", format!("<spacing val=\"{}\"/>", i(v)));
                }
                0x484B => {
                    m.insert("kern", format!("<kern val=\"{}\"/>", u(v)));
                }
                0x2A42 => {
                    m.insert("color", format!("<color val=\"{}\"/>", ink(b(v))));
                }
                0x6870 => {
                    m.insert(
                        "color",
                        format!("<color val=\"{}\"/>", color_ref(u32_at(v, 0).unwrap_or(0))),
                    );
                }
                0x2A0C => {
                    let names = [
                        "none",
                        "black",
                        "blue",
                        "cyan",
                        "green",
                        "magenta",
                        "red",
                        "yellow",
                        "white",
                        "darkBlue",
                        "darkCyan",
                        "darkGreen",
                        "darkMagenta",
                        "darkRed",
                        "darkYellow",
                        "darkGray",
                        "lightGray",
                    ];
                    m.insert(
                        "highlight",
                        format!(
                            "<highlight val=\"{}\"/>",
                            names.get(usize::from(b(v))).unwrap_or(&"none")
                        ),
                    );
                }
                0x2A3E => {
                    line = Some(match b(v) {
                        0 => "none",
                        2 => "words",
                        3 => "double",
                        4 => "dotted",
                        6 => "thick",
                        7 => "dash",
                        9 => "dotDash",
                        10 => "dotDotDash",
                        11 => "wave",
                        20 => "dottedHeavy",
                        23 => "dashedHeavy",
                        25 => "dashDotHeavy",
                        26 => "dashDotDotHeavy",
                        27 => "wavyHeavy",
                        39 => "dashLong",
                        43 => "wavyDouble",
                        55 => "dashLongHeavy",
                        _ => "single",
                    });
                }
                0x6877 => line_color = u32_at(v, 0).map(color_ref),
                0x2A34 => {
                    let k = ["none", "dot", "comma", "circle", "underDot"]
                        .get(usize::from(b(v)))
                        .unwrap_or(&"none");
                    m.insert("em", format!("<em val=\"{k}\"/>"));
                }
                0x4866 | 0xCA71 => {
                    m.insert("shd", shade(v).unwrap_or_default());
                }
                0x6865 | 0xCA72 => {
                    m.insert("bdr", border("bdr", v).unwrap_or_default());
                }
                _ => {}
            }
        }
        if let Some(l) = line {
            let c = line_color
                .map(|c| format!(" color=\"{c}\""))
                .unwrap_or_default();
            m.insert("u", format!("<u val=\"{l}\"{c}/>"));
        }
        let mut out = m.remove("").unwrap_or_default();
        if !faces.is_empty() {
            out.push_str("<rFonts");
            for (k, v) in &faces {
                out.push_str(&format!(" {k}=\"{v}\""));
            }
            out.push_str("/>");
        }
        out.extend(m.into_values());
        out
    }

    fn para_props(&self, list: &[Sprm<'a>], style: Option<u16>) -> String {
        let mut m: BTreeMap<&str, String> = BTreeMap::new();
        // 几条属性合成一个标签的。
        let mut group: BTreeMap<&str, BTreeMap<&str, String>> = BTreeMap::new();
        let mut edges: BTreeMap<u16, String> = BTreeMap::new();
        let mut tabs = String::new();
        let mut frame: HashMap<u16, i32> = HashMap::new();
        // 老的写法里，左右是纸上的左右；从右往左的段落要对调。
        let turned = match last(list, &[0x2441]) {
            Some(v) => b(v) != 0,
            None => style.is_some_and(|s| self.reversed(s)),
        };
        let has = |id: u16| last(list, &[id]).is_some();
        for (op, v) in list {
            let flag = match op {
                0x2405 => "keepLines",
                0x2406 => "keepNext",
                0x2407 => "pageBreakBefore",
                0x2431 => "widowControl",
                0x2437 => "autoSpaceDE",
                0x2438 => "autoSpaceDN",
                0x2441 => "bidi",
                0x240C => "suppressLineNumbers",
                0x2447 => "snapToGrid",
                0x246D => "contextualSpacing",
                _ => "",
            };
            if !flag.is_empty() {
                m.insert(flag, format!("<{flag} val=\"{}\"/>", u8::from(b(v) != 0)));
                continue;
            }
            let mut set = |tag: &'static str, k: &'static str, x: String| {
                group.entry(tag).or_default().insert(k, x);
            };
            match op {
                0x2403 | 0x2461 => {
                    let k = [
                        "left",
                        "center",
                        "right",
                        "both",
                        "distribute",
                        "both",
                        "both",
                        "both",
                        "both",
                        "both",
                    ];
                    let mut n = usize::from(b(v));
                    if turned && *op == 0x2403 && !has(0x2461) {
                        n = [2, 1, 0].get(n).copied().unwrap_or(n);
                    }
                    m.insert(
                        "jc",
                        format!("<jc val=\"{}\"/>", k.get(n).unwrap_or(&"left")),
                    );
                }
                0x840F if turned => {
                    if !has(0x845D) {
                        set("ind", "right", i(v).to_string());
                    }
                }
                0x840E if turned => {
                    if !has(0x845E) {
                        set("ind", "left", i(v).to_string());
                    }
                }
                0x840F | 0x845E => set("ind", "left", i(v).to_string()),
                0x840E | 0x845D => set("ind", "right", i(v).to_string()),
                0x8411 | 0x8460 | 0x4457 => {
                    let chars = *op == 0x4457;
                    let (a, z) = if chars {
                        ("firstLineChars", "hangingChars")
                    } else {
                        ("firstLine", "hanging")
                    };
                    let g = group.entry("ind").or_default();
                    g.remove(a);
                    g.remove(z);
                    g.insert(if i(v) < 0 { z } else { a }, i(v).abs().to_string());
                }
                0x4456 => set("ind", "leftChars", i(v).to_string()),
                0x4455 => set("ind", "rightChars", i(v).to_string()),
                0xA413 => set("spacing", "before", u(v).to_string()),
                0xA414 => set("spacing", "after", u(v).to_string()),
                0x4458 => set("spacing", "beforeLines", i(v).to_string()),
                0x4459 => set("spacing", "afterLines", i(v).to_string()),
                0x245B => set("spacing", "beforeAutospacing", b(v).to_string()),
                0x245C => set("spacing", "afterAutospacing", b(v).to_string()),
                0x6412 => {
                    let (n, many) = (i(v), u16_at(v, 2).unwrap_or(0) != 0);
                    let (rule, n) = match (many, n) {
                        (true, _) => ("auto", n),
                        (_, 0) => ("auto", 240),
                        (_, n) if n < 0 => ("exact", -n),
                        _ => ("atLeast", n),
                    };
                    set("spacing", "line", n.to_string());
                    set("spacing", "lineRule", rule.into());
                }
                0x260A => set("numPr", "ilvl", b(v).to_string()),
                0x460B => {
                    let n = i(v);
                    set(
                        "numPr",
                        "numId",
                        if (1..0x7FF).contains(&n) { n } else { 0 }.to_string(),
                    );
                }
                0x2640 => {
                    m.insert("outlineLvl", format!("<outlineLvl val=\"{}\"/>", b(v)));
                }
                0x442D | 0xC64D => {
                    m.insert("shd", shade(v).unwrap_or_default());
                }
                0x6424..=0x6428 | 0xC64E..=0xC652 => {
                    let k = if *op >= 0xC64E {
                        op - 0xC64E
                    } else {
                        op - 0x6424
                    };
                    let name = ["top", "left", "bottom", "right", "between"][usize::from(k)];
                    edges.insert(k, border(name, v).unwrap_or_default());
                }
                0xC60D | 0xC615 => {
                    let del = usize::from(b(v));
                    let step = if *op == 0xC615 { 4 } else { 2 };
                    for k in 0..del {
                        tabs.push_str(&format!(
                            "<tab val=\"clear\" pos=\"{}\"/>",
                            i16_at(v, 1 + k * 2).unwrap_or(0)
                        ));
                    }
                    let at = 1 + del * step;
                    let add = usize::from(u8_at(v, at).unwrap_or(0));
                    for k in 0..add {
                        let (Some(pos), Some(t)) =
                            (i16_at(v, at + 1 + k * 2), u8_at(v, at + 1 + add * 2 + k))
                        else {
                            break;
                        };
                        let kind = [
                            "left", "center", "right", "decimal", "bar", "left", "num", "left",
                        ][usize::from(t & 7)];
                        let leader = [
                            "none",
                            "dot",
                            "hyphen",
                            "underscore",
                            "heavy",
                            "middleDot",
                            "none",
                            "none",
                        ][usize::from(t >> 3 & 7)];
                        tabs.push_str(&format!(
                            "<tab val=\"{kind}\" pos=\"{pos}\" leader=\"{leader}\"/>"
                        ));
                    }
                }
                0x261B | 0x2423 => {
                    frame.insert(*op, b(v).into());
                }
                0x8418 | 0x8419 | 0x841A | 0x442B | 0x442C | 0x842E | 0x842F => {
                    frame.insert(*op, i(v));
                }
                _ => {}
            }
        }
        if let Some(s) = style {
            // 样式里定了图文框的，段落自己可以不写。
            let mut n = s;
            for _ in 0..12 {
                let Some(Some(s)) = self.styles.get(usize::from(n)) else {
                    break;
                };
                for (op, v) in s.para.iter().rev() {
                    let x = match op {
                        0x261B | 0x2423 => b(v).into(),
                        0x8418 | 0x8419 | 0x841A | 0x442B | 0x442C | 0x842E | 0x842F => i(v),
                        _ => continue,
                    };
                    frame.entry(*op).or_insert(x);
                }
                n = s.base;
            }
            if let Some(f) = frame_props(&frame) {
                m.insert("framePr", f);
            }
        }
        for (tag, g) in group {
            let x = if tag == "numPr" {
                g.iter()
                    .map(|(k, v)| format!("<{k} val=\"{v}\"/>"))
                    .collect::<String>()
            } else {
                g.iter().map(|(k, v)| format!(" {k}=\"{v}\"")).collect()
            };
            m.insert(
                tag,
                if tag == "numPr" {
                    format!("<numPr>{x}</numPr>")
                } else {
                    format!("<{tag}{x}/>")
                },
            );
        }
        if !edges.is_empty() {
            m.insert(
                "pBdr",
                format!("<pBdr>{}</pBdr>", edges.into_values().collect::<String>()),
            );
        }
        if !tabs.is_empty() {
            m.insert("tabs", format!("<tabs>{tabs}</tabs>"));
        }
        m.into_values().collect()
    }

    // ---- 图 ----

    /// 嵌在一行字里的图片。
    fn inline(&mut self, at: usize) -> Option<String> {
        let d = self.data.get(at..)?;
        let len = (u32_at(d, 0)? as usize).min(d.len());
        let d = &d[..len];
        let head = usize::from(u16_at(d, 4)?);
        let kind = u16_at(d, 6)?;
        let size = |at: usize, k: usize| {
            Some(f64::from(u16_at(d, at)?) * f64::from(u16_at(d, k)?) / 1000.0 * 635.0)
        };
        let (mut w, mut h) = (size(28, 32)?, size(30, 34)?);
        let mut from = head;
        if kind == 0x66 {
            from += 1 + usize::from(u8_at(d, from)?);
        }
        let body = d.get(from..)?;
        let list = escher::records(body);
        let mut shape = list.iter().find(|r| r.kind == 0xF004).map(escher::alone);
        let mut blips: Vec<Option<Blip>> = list
            .iter()
            .filter(|r| r.kind == 0xF007 || (0xF018..=0xF117).contains(&r.kind))
            .map(|r| {
                if r.kind == 0xF007 {
                    escher::entry(r.data, &[])
                } else {
                    escher::blip(r)
                }
            })
            .collect();
        if shape.is_none() {
            // 97 以前留下来的：图片直接跟在后面。
            let mut s = Shape {
                kind: 75,
                ..Shape::default()
            };
            s.props.put(260, 1, &[]);
            // 四边裁掉多少，占原来大小的几分之几。
            for (id, at, all) in [(258, 36, 28), (256, 38, 30), (259, 40, 28), (257, 42, 30)] {
                let all = f64::from(u16_at(d, all)?).max(1.0);
                let cut = f64::from(i16_at(d, at).unwrap_or(0)) / all;
                s.props.put(id, (cut * 65536.0) as i32 as u32, &[]);
            }
            // 四边的边框是一样的，看上面那条。
            let edge = if head == 58 {
                word6::edge(u16_at(d, 46)?)
            } else {
                *d.get(46..50)?.first_chunk()?
            };
            if let ([width, kind @ 1..=7, ..], Some(c)) = (edge, INKS.get(usize::from(edge[2]))) {
                s.props
                    .put(448, u32::from_le_bytes([c[0], c[1], c[2], 0]), &[]);
                s.props.put(459, u32::from(width) * 12700 / 8, &[]);
                s.props.put(461, u32::from(kind == 3), &[]);
                s.props.put(511, 0x8_0008, &[]);
            }
            let (own, link) = plain_picture(kind, d, body, (w / 635.0, h / 635.0));
            blips = vec![own];
            self.linked = link;
            shape = Some(s);
        }
        let s = shape?;
        let cut = |i: u16| s.props.fixed(i).unwrap_or(0.0).clamp(-3.0, 0.98);
        w *= (1.0 - cut(258) - cut(259)).max(0.01);
        h *= (1.0 - cut(256) - cut(257)).max(0.01);
        if w < 1.0 || h < 1.0 {
            return None;
        }
        let mut out = String::new();
        self.own = Some(blips);
        escher::draw(&s, [0.0, 0.0, w, h], self, &mut out);
        self.own = None;
        self.linked = None;
        if out.is_empty() {
            return None;
        }
        Some(seated(w, h, &out))
    }

    /// 浮在页面上的图形。
    fn floating(&mut self, at: usize, sits: bool) -> Option<String> {
        let spot = *self.spots.get(&at)?;
        let s = self.shapes.get(&spot.shape)?.clone();
        let [l, t, r, b] = spot.rect.map(|v| f64::from(v) * 635.0);
        let (w, h) = ((r - l).abs(), (b - t).abs());
        let mut out = String::new();
        escher::draw(&s, [0.0, 0.0, w, h], self, &mut out);
        if out.is_empty() {
            return None;
        }
        if sits {
            return Some(seated(w, h, &out));
        }
        Some(anchored(&s, [l, t, r, b], spot.flags.into(), &out))
    }

    /// 第 `at` 个字的图形是不是嵌在行里的：这样的包在一个 `SHAPE` 域里。
    fn sits(&self, at: usize) -> bool {
        let before = &self.text[at.saturating_sub(64)..at];
        let Some((0x14, code)) = before.split_last() else {
            return false;
        };
        let from = code.iter().rposition(|c| *c == 0x13).map_or(0, |i| i + 1);
        String::from_utf16_lossy(&code[from..])
            .trim_start()
            .to_ascii_uppercase()
            .starts_with("SHAPE")
    }

    // ---- 样式和编号 ----

    fn styles_xml(&self, fonts: [u16; 3]) -> String {
        let f = fonts.map(|f| escape(self.font(f)));
        let mut out = format!(
            "<styles {NS}><docDefaults><rPrDefault><rPr><rFonts ascii=\"{}\" eastAsia=\"{}\" hAnsi=\"{}\"/><sz val=\"20\"/></rPr></rPrDefault></docDefaults>",
            f[0], f[1], f[2]
        );
        for (n, s) in self.styles.iter().enumerate() {
            let Some(s) = s else { continue };
            let kind = match s.kind {
                1 => "paragraph",
                2 => "character",
                3 => "table",
                _ => continue,
            };
            let name = match s.id {
                0 => "Normal".into(),
                1..=9 => format!("heading {}", s.id),
                19..=27 => format!("toc {}", s.id - 18),
                _ => escape(&s.name),
            };
            out.push_str(&format!(
                "<style type=\"{kind}\" styleId=\"s{n}\"{}><name val=\"{name}\"/>",
                if n == 0 { " default=\"1\"" } else { "" }
            ));
            if s.base != 0xFFF && usize::from(s.base) != n {
                out.push_str(&format!("<basedOn val=\"s{}\"/>", s.base));
            }
            let mut p = self.para_props(&s.para, None);
            if (1..=9).contains(&s.id) && !p.contains("<outlineLvl") {
                p.push_str(&format!("<outlineLvl val=\"{}\"/>", s.id - 1));
            }
            out.push_str(&format!(
                "<pPr>{p}</pPr><rPr>{}</rPr></style>",
                self.run_props(&s.run, Some(s.base))
            ));
        }
        out.push_str("</styles>");
        out
    }

    fn numbering(&mut self) -> String {
        "word/numbering.xml".clone_into(&mut self.part);
        let list = self.lists();
        // 用到的图片项目符号，写在最前面。
        let mut marks = String::new();
        let used = self.bullets.take();
        for m in used {
            let from = self
                .runs_in(m, m + 1)
                .first()
                .and_then(|r| last(&r.2, &[0x6A03]));
            let from = from.and_then(|v| u32_at(v, 0));
            let x = from
                .and_then(|f| self.inline(f as usize))
                .unwrap_or_default();
            if let Some(id) = x
                .split("r:embed=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
            {
                marks.push_str(&format!(
                    "<numPicBullet numPicBulletId=\"{m}\"><pict><imagedata r:id=\"{id}\"/></pict></numPicBullet>"
                ));
            }
        }
        format!("<numbering {NS}>{marks}{list}</numbering>")
    }

    fn lists(&self) -> String {
        let mut out = String::new();
        // 各级的内容接在表的后面，不算在长度里。
        let at = 0x9A + 73 * 8;
        let fc = u32_at(self.main, at).unwrap_or(0) as usize;
        let len = u32_at(self.main, at + 4).unwrap_or(0) as usize;
        let d = if len > 0 {
            self.table.get(fc..).unwrap_or(&[])
        } else {
            &[]
        };
        let n = usize::from(u16_at(d, 0).unwrap_or(0)).min(5000);
        let mut at = 2 + n * 28;
        let mut ids: Vec<i32> = Vec::new();
        for i in 0..n {
            let head = 2 + i * 28;
            let Some(id) = i32_at(d, head) else { break };
            ids.push(id);
            let single = d.get(head + 26).is_some_and(|f| f & 1 != 0);
            out.push_str(&format!("<abstractNum abstractNumId=\"{i}\">"));
            for k in 0..if single { 1 } else { 9 } {
                let Some((x, used)) = self.level(d.get(at..).unwrap_or(&[]), k) else {
                    break;
                };
                out.push_str(&x);
                at += used;
            }
            out.push_str("</abstractNum>");
        }
        let d = block(self.main, self.table, 74);
        let n = u32_at(d, 0).unwrap_or(0).min(5000) as usize;
        let mut at = 4 + n * 16;
        for i in 0..n {
            let one = 4 + i * 16;
            let Some(base) = i32_at(d, one).and_then(|id| ids.iter().position(|x| *x == id)) else {
                at += 4;
                continue;
            };
            out.push_str(&format!(
                "<num numId=\"{}\"><abstractNumId val=\"{base}\"/>",
                i + 1
            ));
            at += 4;
            for _ in 0..u8_at(d, one + 12).unwrap_or(0) {
                let (Some(start), Some(f)) = (i32_at(d, at), u32_at(d, at + 4)) else {
                    break;
                };
                at += 8;
                let k = f & 15;
                out.push_str(&format!("<lvlOverride ilvl=\"{k}\">"));
                if f & 0x20 != 0 {
                    if let Some((x, used)) = self.level(d.get(at..).unwrap_or(&[]), k as usize) {
                        out.push_str(&x);
                        at += used;
                    }
                } else if f & 0x10 != 0 {
                    out.push_str(&format!("<startOverride val=\"{start}\"/>"));
                }
                out.push_str("</lvlOverride>");
            }
            out.push_str("</num>");
        }
        out
    }

    /// 编号的一级；返回它和占了几个字节。
    fn level(&self, d: &[u8], n: usize) -> Option<(String, usize)> {
        let flags = u8_at(d, 5)?;
        let (runs, paras) = (usize::from(u8_at(d, 24)?), usize::from(u8_at(d, 25)?));
        let para = d.get(28..28 + paras)?;
        let run = d.get(28 + paras..28 + paras + runs)?;
        let at = 28 + paras + runs;
        let len = usize::from(u16_at(d, at)?);
        let text = d.get(at + 2..at + 2 + len * 2)?;
        let mut words = String::new();
        for c in char::decode_utf16(
            text.chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]])),
        ) {
            match c.unwrap_or(' ') {
                // 几号字符代表第几级的数。
                c @ '\0'..='\u{8}' => words.push_str(&format!("%{}", c as u32 + 1)),
                '%' => words.push('%'),
                c => words.push(c),
            }
        }
        let kind = u8_at(d, 4)?;
        let mut out = format!(
            "<lvl ilvl=\"{n}\"><start val=\"{}\"/><numFmt val=\"{}\"/><lvlText val=\"{}\"/><lvlJc val=\"{}\"/><suff val=\"{}\"/>",
            i32_at(d, 0)?,
            count_name(kind),
            escape(&words),
            ["left", "center", "right", "left"][usize::from(flags & 3)],
            ["tab", "space", "nothing"]
                .get(usize::from(u8_at(d, 15)?))
                .unwrap_or(&"tab")
        );
        if flags & 4 != 0 {
            out.push_str("<isLgl/>");
        }
        if flags & 8 != 0 {
            out.push_str(&format!("<lvlRestart val=\"{}\"/>", u8_at(d, 26)?));
        }
        // 属性借用的是这一小段数据，换成自己的再翻译。
        let (p, r) = (props_text(para), props_text(run));
        // 用图片当符号的：图片放在一个专门的书签里，写的是第几个。
        if last(&r, &[0x4888]).is_some_and(|v| b(v) & 1 != 0)
            && let Some(n) = last(&r, &[0x6887]).and_then(|v| u32_at(v, 0))
            && let Some(at) = self.home_of("_PictureBullets")
        {
            let at = at + n as usize;
            self.bullets.borrow_mut().insert(at);
            out.push_str(&format!("<lvlPicBulletId val=\"{at}\"/>"));
        }
        out.push_str(&format!(
            "<pPr>{}</pPr><rPr>{}</rPr></lvl>",
            self.para_props_of(&p),
            self.run_props_of(&r)
        ));
        Some((out, at + 2 + len * 2))
    }

    fn home_of(&self, mark: &str) -> Option<usize> {
        let mut all = self.marks.iter();
        all.find(|m| m.1.iter().any(|n| n == mark)).map(|m| *m.0)
    }

    fn para_props_of(&self, d: &[Sprm<'_>]) -> String {
        // 只读不留，寿命长短不要紧。
        let short: &Doc<'_> = self;
        short.para_props(d, None)
    }

    fn run_props_of(&self, d: &[Sprm<'_>]) -> String {
        let short: &Doc<'_> = self;
        short.run_props(d, None)
    }
}

fn props_text(d: &[u8]) -> Vec<Sprm<'_>> {
    sprms(d)
}

fn flush(text: &mut String, code: bool, out: &mut String) {
    if !text.is_empty() {
        let tag = if code { "instrText" } else { "t" };
        out.push_str(&format!(
            "<{tag} xml:space=\"preserve\">{}</{tag}>",
            escape(text)
        ));
        text.clear();
    }
}

fn style(d: &[u8], base: usize) -> Option<Style<'_>> {
    let (id, kind, more) = (u16_at(d, 0)? & 0xFFF, u16_at(d, 2)?, u16_at(d, 4)?);
    let len = usize::from(u16_at(d, base)?);
    let name = wide(d.get(base + 2..base + 2 + len * 2)?);
    let mut at = base + 2 + len * 2 + 2;
    let mut list: Vec<&[u8]> = Vec::new();
    for _ in 0..more & 15 {
        let Some(n) = u16_at(d, at).map(usize::from) else {
            break;
        };
        list.push(d.get(at + 2..(at + 2 + n).min(d.len())).unwrap_or(&[]));
        at += 2 + n + n % 2;
    }
    let get = |i: usize| list.get(i).copied().unwrap_or(&[]);
    let para = |d: &'_ [u8]| -> usize { if d.len() >= 2 { 2 } else { 0 } };
    let (p, r) = match kind & 15 {
        1 => (&get(0)[para(get(0))..], get(1)),
        2 => (&[][..], get(0)),
        3 => (&get(1)[para(get(1))..], get(2)),
        _ => (&[][..], &[][..]),
    };
    Some(Style {
        kind: (kind & 15) as u8,
        base: kind >> 4,
        id,
        name,
        para: sprms(p),
        run: sprms(r),
    })
}

/// 直接跟在头后面的图片：WMF、TIFF、位图；只写着文件名的，返回那个名字。
/// 认不出来的照样交出去，画的时候会说明没有显示。
fn plain_picture(
    kind: u16,
    head: &[u8],
    body: &[u8],
    (w, h): (f64, f64),
) -> (Option<Blip>, Option<String>) {
    let made = |ext, bytes| (Some(Blip { ext, bytes }), None);
    let tiff = (0..body.len().min(300)).find(|i| {
        matches!(
            body[*i..],
            [0x49, 0x49, 0x2A, 0, ..] | [0x4D, 0x4D, 0, 0x2A, ..]
        )
    });
    match kind {
        94 => {
            let n = usize::from(u8_at(body, 0).unwrap_or(0));
            let name = body.get(1..1 + n).unwrap_or(&[]);
            let name = encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(name)
                .0;
            (None, Some(name.into_owned()))
        }
        98 if tiff.is_some() => made("tiff", body[tiff.unwrap_or(0)..].to_vec()),
        99 => match escher::raster(head.get(14..).unwrap_or(&[]), body) {
            Some(b) => made("bmp", b),
            None => made("bin", body.to_vec()),
        },
        // Mac 版写的是 PICT。
        _ if body.get(10..14) == Some(&[0, 0x11, 2, 0xFF]) => {
            made("pict", escher::pict(body.to_vec()))
        }
        _ => made("wmf", escher::with_size(w, h, body)),
    }
}

/// 图文框的位置和大小；没有框就是 `None`。
/// 和字排在一行里的图。
fn seated(w: f64, h: f64, out: &str) -> String {
    format!(
        "<drawing><inline><extent cx=\"{w:.0}\" cy=\"{h:.0}\"/><docPr id=\"1\" name=\"\"/><graphic><graphicData>{out}</graphicData></graphic></inline></drawing>"
    )
}

/// 浮动图形的位置和绕排。`rect` 是 EMU，`f` 是文件里那几位标志。
pub(super) fn anchored(s: &Shape<'_>, [l, t, r, b]: [f64; 4], f: u32, out: &str) -> String {
    let (w, h) = ((r - l).abs(), (b - t).abs());
    let p = |id: u16| s.props.get(id);
    let across = match p(912) {
        Some(0) => "margin",
        Some(1) => "page",
        Some(3) => "character",
        Some(_) => "column",
        None => ["margin", "page", "column", "column"][(f >> 1 & 3) as usize],
    };
    let down = match p(914) {
        Some(0) => "margin",
        Some(1) => "page",
        Some(3) => "line",
        Some(_) => "paragraph",
        None => ["margin", "page", "paragraph", "paragraph"][(f >> 3 & 3) as usize],
    };
    let place = |tag: &str, from: &str, kind: Option<u32>, names: [&str; 5], v: f64| {
        let inner = match kind {
            Some(k @ 1..=5) => format!("<align>{}</align>", names[k as usize - 1]),
            _ => format!("<posOffset>{v:.0}</posOffset>"),
        };
        format!("<{tag} relativeFrom=\"{from}\">{inner}</{tag}>")
    };
    let x = place(
        "positionH",
        across,
        p(911),
        ["left", "center", "right", "inside", "outside"],
        l.min(r),
    );
    let y = place(
        "positionV",
        down,
        p(913),
        ["top", "center", "bottom", "inside", "outside"],
        t.min(b),
    );
    let side = ["bothSides", "left", "right", "largest"][(f >> 9 & 3) as usize];
    let wrap = match f >> 5 & 15 {
        1 => "<wrapTopAndBottom/>".to_owned(),
        3 => "<wrapNone/>".to_owned(),
        _ => format!("<wrapSquare wrapText=\"{side}\"/>"),
    };
    let behind = f & 0x4000 != 0 || s.props.flag(959, 5) == Some(true);
    let gap = |id: u16, d: u32| p(id).unwrap_or(d);
    format!(
        "<drawing><anchor distT=\"{}\" distB=\"{}\" distL=\"{}\" distR=\"{}\" behindDoc=\"{}\">{x}{y}<extent cx=\"{w:.0}\" cy=\"{h:.0}\"/>{wrap}<docPr id=\"{}\" name=\"\"/><graphic><graphicData>{out}</graphicData></graphic></anchor></drawing>",
        gap(901, 0),
        gap(903, 0),
        gap(900, 114_300),
        gap(902, 114_300),
        u8::from(behind),
        s.id
    )
}

pub(super) fn frame_props(f: &HashMap<u16, i32>) -> Option<String> {
    let get = |k: u16| f.get(&k).copied().unwrap_or(0);
    let drop = get(0x442C);
    if get(0x8418) == 0 && get(0x8419) == 0 && get(0x841A) == 0 && get(0x442B) == 0 && drop & 7 == 0
    {
        return None;
    }
    let pc = get(0x261B);
    let mut out = String::from("<framePr");
    let mut put = |k: &str, v: String| out.push_str(&format!(" {k}=\"{v}\""));
    match drop & 7 {
        1 => put("dropCap", "drop".into()),
        2 => put("dropCap", "margin".into()),
        _ => {}
    }
    if drop & 7 != 0 {
        put("lines", (drop >> 3 & 31).to_string());
    }
    if get(0x841A) > 0 {
        put("w", get(0x841A).to_string());
    }
    let h = get(0x442B);
    if h != 0 {
        put("h", (h & 0x7FFF).to_string());
        put(
            "hRule",
            if h & 0x8000 != 0 { "atLeast" } else { "exact" }.into(),
        );
    }
    put("hSpace", get(0x842F).to_string());
    put("vSpace", get(0x842E).to_string());
    put(
        "wrap",
        ["auto", "notBeside", "around", "none", "tight", "through"]
            .get(get(0x2423) as usize)
            .unwrap_or(&"around")
            .to_string(),
    );
    put(
        "vAnchor",
        ["margin", "page", "text", "text"][(pc >> 4 & 3) as usize].into(),
    );
    put(
        "hAnchor",
        ["text", "margin", "page", "text"][(pc >> 6 & 3) as usize].into(),
    );
    match get(0x8418) {
        0 => {}
        -4 => put("xAlign", "center".into()),
        -8 => put("xAlign", "right".into()),
        -12 => put("xAlign", "inside".into()),
        -16 => put("xAlign", "outside".into()),
        x => put("x", x.to_string()),
    }
    match get(0x8419) {
        0 => {}
        -4 => put("yAlign", "top".into()),
        -8 => put("yAlign", "center".into()),
        -12 => put("yAlign", "bottom".into()),
        -16 => put("yAlign", "inside".into()),
        -20 => put("yAlign", "outside".into()),
        y => put("y", y.to_string()),
    }
    out.push_str("/>");
    Some(out)
}

/// 整个表格的六条边框：上、左、下、右、横、竖，和每条占几个字节。
fn table_borders<'a>(t: &[Sprm<'a>]) -> Option<(&'a [u8], usize)> {
    let v = last(t, &[0xD613]).or_else(|| last(t, &[0xD605]))?;
    Some((v, if v.len() >= 48 { 8 } else { 4 }))
}

/// 格子默认的边距：上、左、下、右。
fn padding(t: &[Sprm<'_>]) -> [i32; 4] {
    let gap = last(t, &[0x9602]).map_or(0, i);
    let mut pad = [0, gap, 0, gap];
    for (_, v) in t.iter().filter(|s| s.0 == 0xD634) {
        for (k, p) in pad.iter_mut().enumerate() {
            if u8_at(v, 2).unwrap_or(0) >> k & 1 != 0 && u8_at(v, 3) == Some(3) {
                *p = i16_at(v, 4).unwrap_or(0).into();
            }
        }
    }
    pad
}

fn table_props(r: &Row<'_>, left: i32) -> String {
    let t = &r.table;
    let mut out = String::from("<tblPr>");
    let sum = r.cells.last().map_or(0, |c| c.right) - r.cells.first().map_or(0, |c| c.left);
    out.push_str(&format!(
        "<tblW w=\"{sum}\" type=\"dxa\"/><tblLayout type=\"fixed\"/><tblLook val=\"0000\"/>"
    ));
    if last(t, &[0x560B, 0x5664]).is_some_and(|v| b(v) != 0) {
        out.push_str("<bidiVisual/>");
    }
    let pad = padding(t);
    let jc = last(t, &[0x5400, 0x548A]).map_or(0, u);
    if (1..=2).contains(&jc) {
        out.push_str(&format!(
            "<jc val=\"{}\"/>",
            ["left", "center", "right"][jc as usize]
        ));
    }
    // 第一格的字和正文对齐时，左边往外伸出一个边距。
    out.push_str(&format!("<tblInd w=\"{}\" type=\"dxa\"/>", left + pad[1]));
    let names = ["top", "left", "bottom", "right", "insideH", "insideV"];
    if let Some((v, size)) = table_borders(t) {
        out.push_str("<tblBorders>");
        for (n, d) in names.iter().zip(v.chunks_exact(size)) {
            out.push_str(&border(n, d).unwrap_or_default());
        }
        out.push_str("</tblBorders>");
    }
    out.push_str("<tblCellMar>");
    for (n, p) in names.iter().zip(pad) {
        out.push_str(&format!("<{n} w=\"{p}\" type=\"dxa\"/>"));
    }
    out.push_str("</tblCellMar>");
    let (x, y) = (
        last(t, &[0x940E]).map_or(0, i),
        last(t, &[0x940F]).map_or(0, i),
    );
    if x != 0 || y != 0 {
        let pc = last(t, &[0x360D]).map_or(0, b);
        out.push_str(&format!(
            "<tblpPr vertAnchor=\"{}\" horzAnchor=\"{}\"",
            ["margin", "page", "text", "text"][usize::from(pc >> 4 & 3)],
            ["text", "margin", "page", "text"][usize::from(pc >> 6 & 3)]
        ));
        for (k, id) in [
            ("leftFromText", 0x9410),
            ("topFromText", 0x9411),
            ("rightFromText", 0x941E),
            ("bottomFromText", 0x941F),
        ] {
            out.push_str(&format!(" {k}=\"{}\"", last(t, &[id]).map_or(0, i)));
        }
        out.push_str(&match x {
            -4 => " tblpXSpec=\"center\"".into(),
            -8 => " tblpXSpec=\"right\"".into(),
            -12 => " tblpXSpec=\"inside\"".into(),
            -16 => " tblpXSpec=\"outside\"".into(),
            x => format!(" tblpX=\"{x}\""),
        });
        out.push_str(&match y {
            -4 => " tblpYSpec=\"top\"".into(),
            -8 => " tblpYSpec=\"center\"".into(),
            -12 => " tblpYSpec=\"bottom\"".into(),
            y => format!(" tblpY=\"{y}\""),
        });
        out.push_str("/>");
    }
    out.push_str("</tblPr>");
    out
}

/// 脚注、尾注怎么编号：什么样的数、从几开始、什么时候重来。
fn note_rules(tag: &str, kind: Option<u8>, start: Option<u32>, again: Option<u8>) -> String {
    let mut out = String::new();
    if let Some(k) = kind {
        out.push_str(&format!("<numFmt val=\"{}\"/>", count_name(k)));
    }
    if let Some(n) = start {
        out.push_str(&format!("<numStart val=\"{}\"/>", n.max(1)));
    }
    if let Some(k) = again {
        let k = ["continuous", "eachSect", "eachPage"][usize::from(k.min(2))];
        out.push_str(&format!("<numRestart val=\"{k}\"/>"));
    }
    if out.is_empty() {
        return out;
    }
    format!("<{tag}>{out}</{tag}>")
}

fn section(list: &[Sprm<'_>], refs: &str) -> String {
    let get = |ids: &[u16]| last(list, ids);
    let num = |ids: &[u16], d: i32| get(ids).map_or(d, i);
    let on = |id: u16| get(&[id]).is_some_and(|v| b(v) != 0);
    let mut out = format!("<sectPr>{refs}");
    let kind = [
        "continuous",
        "nextColumn",
        "nextPage",
        "evenPage",
        "oddPage",
    ];
    out.push_str(&format!(
        "<type val=\"{}\"/>",
        kind.get(get(&[0x3009]).map_or(2, |v| usize::from(b(v))))
            .unwrap_or(&"nextPage")
    ));
    out.push_str(&format!(
        "<pgSz w=\"{}\" h=\"{}\"/>",
        get(&[0xB01F]).map_or(12240, u),
        get(&[0xB020]).map_or(15840, u)
    ));
    out.push_str(&format!(
        "<pgMar top=\"{}\" right=\"{}\" bottom=\"{}\" left=\"{}\" header=\"{}\" footer=\"{}\" gutter=\"{}\"/>",
        num(&[0x9023], 1440),
        num(&[0xB022], 1800),
        num(&[0x9024], 1440),
        num(&[0xB021], 1800),
        num(&[0xB017], 720),
        num(&[0xB018], 720),
        num(&[0xB025], 0)
    ));
    let mut edges = String::new();
    for (k, name) in ["top", "left", "bottom", "right"].iter().enumerate() {
        let k = k as u16;
        edges.push_str(
            &get(&[0xD234 + k, 0x702B + k])
                .and_then(|v| border(name, v))
                .unwrap_or_default(),
        );
    }
    if edges.contains("sz=") {
        let how = get(&[0x522F]).map_or(0, u);
        let from = if how >> 5 & 7 == 1 { "page" } else { "text" };
        let on = ["allPages", "firstPage", "notFirstPage"]
            .get((how & 7) as usize)
            .unwrap_or(&"allPages");
        out.push_str(&format!(
            "<pgBorders offsetFrom=\"{from}\" display=\"{on}\">{edges}</pgBorders>"
        ));
    }
    let count = num(&[0x500B], 0) + 1;
    let space = num(&[0x900C], 720);
    let equal = get(&[0x3005]).is_none_or(|v| b(v) != 0);
    out.push_str(&format!(
        "<cols num=\"{count}\" space=\"{space}\" sep=\"{}\" equalWidth=\"{}\">",
        u8::from(on(0x3019)),
        u8::from(equal)
    ));
    if !equal {
        for k in 0..count {
            let of = |op: u16| {
                list.iter()
                    .rev()
                    .find(|s| s.0 == op && i32::from(b(s.1)) == k)
                    .and_then(|s| i16_at(s.1, 1))
                    .unwrap_or(0)
            };
            out.push_str(&format!(
                "<col w=\"{}\" space=\"{}\"/>",
                of(0xF203),
                of(0xF204)
            ));
        }
    }
    out.push_str("</cols>");
    if on(0x300A) {
        out.push_str("<titlePg/>");
    }
    out.push_str(&format!(
        "<pgNumType fmt=\"{}\"",
        count_name(get(&[0x300E]).map_or(0, b))
    ));
    if on(0x3011) {
        out.push_str(&format!(
            " start=\"{}\"",
            get(&[0x7044])
                .and_then(|v| u32_at(v, 0))
                .or_else(|| get(&[0x501C]).map(u))
                .unwrap_or(1)
        ));
    }
    out.push_str("/>");
    for ([kind, start, again], tag) in [
        ([0x5040, 0x503F, 0x303C], "footnotePr"),
        ([0x5042, 0x5041, 0x303E], "endnotePr"),
    ] {
        out.push_str(&note_rules(
            tag,
            get(&[kind]).map(b),
            get(&[start]).map(u),
            get(&[again]).map(b),
        ));
    }
    // 行号：每几行写一个，0 是没有。
    let by = get(&[0x5015]).map_or(0, u);
    if by > 0 {
        out.push_str(&format!(
            "<lnNumType countBy=\"{by}\" start=\"{}\" restart=\"{}\"",
            get(&[0x501B]).map_or(0, u),
            ["newPage", "newSection", "continuous"]
                [usize::from(get(&[0x3013]).map_or(0, b).min(2))]
        ));
        if let Some(d) = get(&[0x9016]).map(i).filter(|d| *d > 0) {
            out.push_str(&format!(" distance=\"{d}\""));
        }
        out.push_str("/>");
    }
    if on(0x3228) {
        out.push_str("<bidi/>");
    }
    match get(&[0x5033]).map_or(0, u) {
        1 | 5 => out.push_str("<textDirection val=\"tbRl\"/>"),
        3 => out.push_str("<textDirection val=\"btLr\"/>"),
        _ => {}
    }
    let align = ["top", "center", "both", "bottom"];
    out.push_str(&format!(
        "<vAlign val=\"{}\"/>",
        align
            .get(get(&[0x301A]).map_or(0, |v| usize::from(b(v))))
            .unwrap_or(&"top")
    ));
    let grid = ["default", "linesAndChars", "lines", "snapToChars"];
    out.push_str(&format!(
        "<docGrid type=\"{}\" linePitch=\"{}\" charSpace=\"{}\"/></sectPr>",
        grid.get(get(&[0x5032]).map_or(0, u) as usize)
            .unwrap_or(&"default"),
        num(&[0x9031], 360),
        get(&[0x7030]).and_then(|v| i32_at(v, 0)).unwrap_or(0)
    ));
    out
}

impl Host for Doc<'_> {
    fn color(&self, index: u32) -> [u8; 3] {
        INKS.get(index as usize).copied().unwrap_or([0; 3])
    }

    fn picture(&mut self, index: u32) -> Option<String> {
        let at = index.checked_sub(1)? as usize;
        if let Some(to) = &self.linked {
            return Some(self.parts.external(&self.part, "image", to));
        }
        if let Some(own) = &self.own {
            let b = own.get(at).or_else(|| own.first())?.clone()?;
            return self.embed(b);
        }
        let path = match self.stored.get(&index) {
            Some(p) => p.clone(),
            None => {
                let p = self.blips.get(at).cloned().flatten().map(|b| {
                    let p = format!("word/media/image{index}.{}", b.ext);
                    self.parts.put(&p, b.bytes);
                    p
                });
                self.stored.insert(index, p.clone());
                p
            }
        }?;
        Some(self.parts.link(&self.part, "image", &path))
    }

    fn embed(&mut self, b: escher::Blip) -> Option<String> {
        self.pictures += 1;
        let p = format!("word/media/inline{}.{}", self.pictures, b.ext);
        self.parts.put(&p, b.bytes);
        Some(self.parts.link(&self.part, "image", &p))
    }

    fn text(&mut self, s: &Shape<'_>) -> Option<String> {
        let id = s
            .words
            .and_then(|w| u32_at(w, 0))
            .or_else(|| s.props.get(128))?;
        // 几个框连着的，字都放在头一个里。
        if id & 0xFFFF != 0 {
            return None;
        }
        let (from, to) =
            *self.boxes[usize::from(self.in_head)].get((id >> 16).checked_sub(1)? as usize)?;
        let to = if to > from && self.text.get(to - 1) == Some(&13) {
            to - 1
        } else {
            to
        };
        Some(self.story(from, to.max(from))).filter(|t| !t.is_empty())
    }

    fn word(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_properties() {
        // 加粗、字号 24、表格定义（1 格）、制表位。
        let d = [
            0x35, 0x08, 1, 0x43, 0x4A, 48, 0, 0x08, 0xD6, 6, 0, 1, 0, 0, 100, 0, 0x0D, 0xC6, 5, 0,
            1, 100, 0, 1,
        ];
        let v = sprms(&d);
        assert_eq!(
            v.iter().map(|s| s.0).collect::<Vec<_>>(),
            [0x0835, 0x4A43, 0xD608, 0xC60D]
        );
        assert_eq!(v[2].1, [1, 0, 0, 100, 0]);
        let r = row(&v);
        assert_eq!((r.cells.len(), r.cells[0].right), (1, 100));
    }

    /// Word 95 和更早的图片，图元文件以外的几种。
    #[test]
    fn plain_pictures() {
        let make = |kind, head: &[u8], body: &[u8]| {
            let mut all = vec![0; 14];
            all.extend(head);
            all.resize(58, 0);
            let (blip, link) = plain_picture(kind, &all, body, (1.0, 1.0));
            (blip.map(|b| (b.ext, b.bytes)), link)
        };
        let (blip, link) = make(94, &[], b"\x0AC:\\A\\B.BMP rest");
        assert_eq!((blip, link.as_deref()), (None, Some("C:\\A\\B.BMP")));
        let (blip, _) = make(98, &[], b"name\x49\x49\x2A\0\x08");
        assert_eq!(blip.unwrap(), ("tiff", b"\x49\x49\x2A\0\x08".to_vec()));
        // 两行，每行两个字节，四层：第一点是 1，第二点是 8。
        let head = [0u16, 2, 2, 2, 0x0104].map(u16::to_le_bytes).concat();
        let row = [0x80, 0, 0, 0, 0, 0, 0x40, 0];
        let (blip, _) = make(99, &head, &[&row[..], &[0; 8]].concat());
        let (ext, d) = blip.unwrap();
        assert_eq!(
            (ext, &d[d.len() - 8..]),
            ("bmp", &[0, 0, 0, 0, 0x18, 0, 0, 0][..])
        );
        // 点的数据不够的，照样留着，好让读的人知道少了一张。
        assert_eq!(make(99, &head, &row).0.unwrap().0, "bin");
    }

    #[test]
    fn borders_and_shades() {
        assert_eq!(
            border("top", &[4, 1, 6, 0]).as_deref(),
            Some("<top val=\"single\" sz=\"4\" space=\"0\" color=\"FF0000\"/>")
        );
        assert_eq!(border("top", &[0; 4]), None);
        assert_eq!(
            border("top", &[255; 4]).as_deref(),
            Some("<top val=\"nil\"/>")
        );
        assert_eq!(
            shade(&[0, 0, 0, 255, 0x10, 0x20, 0x30, 0, 0, 0]).as_deref(),
            Some("<shd val=\"clear\" color=\"auto\" fill=\"102030\"/>")
        );
    }

    #[test]
    fn positions_with_data() {
        let d = [0, 0, 0, 0, 5, 0, 0, 0, 9, 0, 0, 0, 1, 2, 3, 4];
        let (at, v) = plc(&d, 2);
        assert_eq!(at, [0, 5, 9]);
        assert_eq!(v, [[1, 2], [3, 4]]);
    }
}
