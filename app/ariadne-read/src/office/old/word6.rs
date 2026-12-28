//! Word 6.0、95 和 Word for Windows 2.0 的 .doc：换成 97 版的各种表，往后的事由 [`super::doc`] 做。
//!
//! 和 97 版相比：数据都在一条流里；文字一个字符一个字节，用什么编码看字体；属性的编号只占
//! 一个字节；样式、字体、分节、表格、边框的记录短一些；编号的写法存在每一段里；图形是另一套记录。
//! 2.0 版又不一样：位置表小一圈，字符属性是一个定长结构的前半截，段落标记占两个字符。

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use encoding_rs::Encoding;
use specular_decode::DecodeError;

use super::doc::{INKS, last, plc, sprms};
use super::escher::{Made, record};
use super::{codepage, i16_at, u8_at, u16_at, u32_at};
use crate::office::xml::Package;

/// 从第几个字起用哪些属性；属性在 [`Old::props`] 里。
pub struct Piece {
    pub from: usize,
    pub to: usize,
    pub style: u16,
    pub list: Range<usize>,
    pub more: Range<usize>,
}

/// 换好的文件：各种表照 97 版写，文字和属性已经切开。
#[derive(Default)]
pub struct Old {
    pub main: Vec<u8>,
    pub table: Vec<u8>,
    pub data: Vec<u8>,
    pub props: Vec<u8>,
    pub text: Vec<u16>,
    pub runs: Vec<Piece>,
    pub paras: Vec<Piece>,
    /// 没能显示的。
    pub lacks: Vec<String>,
    /// 坏了、跳过去的有几处。
    pub skipped: usize,
}

impl Old {
    /// 97 版的第 `n` 对“位置、长度”指着 `body`。
    fn block(&mut self, n: usize, body: &[u8]) {
        let at = 0x9A + n * 8;
        self.main[at..at + 4].copy_from_slice(&(self.table.len() as u32).to_le_bytes());
        self.main[at + 4..at + 8].copy_from_slice(&(body.len() as u32).to_le_bytes());
        self.table.extend(body);
    }

    fn lack(&mut self, what: &str) {
        if !self.lacks.iter().any(|l| l == what) {
            self.lacks.push(what.to_owned());
        }
    }
}

/// 不是复合文件的：2.0 版，和读不了的更老的几种。
pub fn sniff(b: &[u8]) -> bool {
    matches!(
        (u16_at(b, 0), u16_at(b, 2)),
        (Some(0xA59B | 0xA59C), Some(20..=40))
            | (Some(0xA5DB), Some(40..=100))
            | (Some(0xA5DC), Some(101..=0xC0))
    ) || dos(b)
}

/// Word for DOS 和 Windows 3.x 的 Write。
fn dos(b: &[u8]) -> bool {
    b.starts_with(&[0x31, 0xBE, 0, 0, 0, 0xAB])
}

pub fn convert(b: &[u8]) -> Result<Package, DecodeError> {
    if dos(b) {
        return Err(crate::told(t!("不支持 Word for DOS 和 Write 的格式")));
    }
    if matches!(u16_at(b, 0), Some(0xA59B | 0xA59C)) {
        return Err(crate::told(t!("不支持 Word for Windows 1.x 的格式")));
    }
    if u16_at(b, 0x0A).is_some_and(|f| f & 0x100 != 0) {
        return Err(crate::office::crypt::unknown());
    }
    super::doc::older(b, &|_| None)
}

/// 嵌入对象的图像：开头八个字节写着大小（百分之一毫米），后面是 WMF。
/// 前面补上图片在文件里的那种头。
pub fn metafile(d: &[u8]) -> Option<Vec<u8>> {
    let size = |at: usize| {
        let v = i32::from(i16_at(d, at)?).abs() * 1440 / 2540;
        u16::try_from(v).ok().filter(|v| *v > 0)
    };
    let (w, h) = (size(2)?, size(4)?);
    let raw = d.get(8..).filter(|r| r.len() > 18)?;
    let mut out = (raw.len() as u32 + HEAD as u32).to_le_bytes().to_vec();
    out.extend([HEAD as u8, 0, 8, 0]);
    out.resize(HEAD, 0);
    for (at, v) in [(28, w), (30, h), (32, 1000), (34, 1000)] {
        out[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    out.extend(raw);
    Some(out)
}

/// 图片前面的那段说明有多长。
const HEAD: usize = 58;

/// 一条属性，编号都按 6.0 版的。
type Sprm<'a> = (u8, &'a [u8]);

/// 2.0 版的编号换成 6.0 版的。
fn renamed(op: u8) -> Option<u8> {
    Some(match op {
        // 编号直接写成了文字，这两条只是记着用的什么样子。
        12 | 13 => 0,
        0..=52 => op,
        53..=58 => op + 12,
        60..=145 => op + 25,
        146..=164 => op + 36,
        _ => return None,
    })
}

/// 参数从第几个字节起、有几个字节；不认识的是 `None`。
fn size(op: u8, d: &[u8]) -> Option<(usize, usize)> {
    let long = usize::from(u8_at(d, 0).unwrap_or(0));
    Some(match op {
        0 | 52 | 83 | 163 => (0, 0),
        23 if long == 255 => {
            let del = usize::from(u8_at(d, 1).unwrap_or(0));
            let add = usize::from(u8_at(d, 2 + del * 4).unwrap_or(0));
            (1, 2 + del * 4 + add * 3)
        }
        // 长度占两个字节，还多算了一个。
        190 => (2, usize::from(u16_at(d, 0)?).saturating_sub(1)),
        3 | 12 | 15 | 23 | 64 | 68 | 74 | 81 | 82 | 103 | 105 | 106 | 108 | 113 | 115 | 116
        | 120 | 133 | 188 | 191 => (1, long),
        4..=11
        | 13
        | 14
        | 24
        | 25
        | 29
        | 37
        | 44
        | 50
        | 51
        | 65..=67
        | 71
        | 75
        | 85..=92
        | 94
        | 98
        | 100
        | 102
        | 104
        | 117..=119
        | 131
        | 132
        | 138
        | 139
        | 142
        | 143
        | 146
        | 147
        | 150..=153
        | 158
        | 159
        | 162
        | 185
        | 186 => (0, 1),
        2
        | 16..=19
        | 21
        | 22
        | 26..=28
        | 30..=36
        | 38..=43
        | 45..=49
        | 69
        | 72
        | 80
        | 93
        | 96
        | 97
        | 99
        | 101
        | 107
        | 109..=112
        | 121..=124
        | 140
        | 141
        | 144
        | 145
        | 148
        | 149
        | 154..=157
        | 160
        | 161
        | 164..=171
        | 182..=184
        | 189
        | 195
        | 197
        | 198 => (0, 2),
        73 | 95 | 136 | 137 => (0, 3),
        20 | 70 | 192 | 194 | 196 | 200 => (0, 4),
        193 | 199 => (0, 5),
        187 => (0, 12),
        _ => return None,
    })
}

/// 拆开一串属性；碰到不认识的就停，后面没法接着读。
fn split(d: &[u8], two: bool) -> Vec<Sprm<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(raw) = u8_at(d, at) {
        at += 1;
        let Some(op) = (if two { renamed(raw) } else { Some(raw) }) else {
            break;
        };
        let rest = d.get(at..).unwrap_or(&[]);
        let long = match raw {
            2 | 12 | 13 | 74 | 76 if two => Some((0, 1)),
            20 if two => Some((0, 2)),
            _ => size(op, rest),
        };
        let Some(v) = long.and_then(|(skip, len)| rest.get(skip..skip + len)) else {
            break;
        };
        at += v.as_ptr() as usize - rest.as_ptr() as usize + v.len();
        out.push((op, v));
    }
    out
}

/// 一条边框，换成 97 版的四个字节。
pub fn edge(v: u16) -> [u8; 4] {
    let (width, kind) = ((v & 7) as u8, (v >> 3 & 3) as u8);
    // 6、7 不是粗细，是点线和虚线。
    let (width, kind) = match (width, kind) {
        (0, _) | (_, 0) => return [0; 4],
        (6 | 7, _) => (6, width),
        _ => (width * 6, kind),
    };
    [width, kind, (v >> 6 & 31) as u8, (v >> 11) as u8]
}

/// 更早的写法：两条线各自的粗细。
fn edge_old(v: u16) -> [u8; 4] {
    let (second, first) = (v & 7, v >> 6 & 7);
    let kind = if second > 0 { 3 } else { 1 };
    edge(first | kind << 3 | (v >> 9 & 31) << 11)
}

/// 换成 97 版的属性。
fn modern(list: &[Sprm<'_>], out: &mut Vec<u8>) {
    let mut put = |op: u16, v: &[u8]| {
        out.extend(op.to_le_bytes());
        if op == 0xD608 {
            out.extend((v.len() as u16 + 1).to_le_bytes());
        } else if op >> 13 == 6 {
            out.push(v.len().min(255) as u8);
        }
        out.extend(v);
    };
    for &(op, v) in list {
        // 参数一样，只是编号不同的。
        let same = match op {
            5 => 0x2403,
            7 => 0x2405,
            8 => 0x2406,
            9 => 0x2407,
            14 => 0x240C,
            15 => 0xC60D,
            16 => 0x840E,
            17 => 0x840F,
            19 => 0x8411,
            21 => 0xA413,
            22 => 0xA414,
            23 => 0xC615,
            24 => 0x2416,
            25 => 0x2417,
            26 => 0x8418,
            27 => 0x8419,
            28 => 0x841A,
            29 => 0x261B,
            36 | 49 => 0x842F,
            37 => 0x2423,
            44 => 0x242A,
            45 => 0x442B,
            46 => 0x442C,
            47 => 0x442D,
            48 => 0x842E,
            51 => 0x2431,
            65 => 0x0800,
            66 => 0x0801,
            69 => 0x4804,
            70 => 0x6805,
            71 => 0x0806,
            75 => 0x080A,
            80 => 0x4A30,
            85..=92 => 0x0835 + u16::from(op - 85),
            94 => 0x2A3E,
            96 => 0x8840,
            98 => 0x2A42,
            104 => 0x2A48,
            107 => 0x484B,
            117 => 0x0855,
            136 => 0xF203,
            137 => 0xF204,
            138 => 0x3005,
            142 => 0x3009,
            143 => 0x300A,
            144 => 0x500B,
            145 => 0x900C,
            147 => 0x300E,
            150 => 0x3011,
            152 => 0x3013,
            154 => 0x5015,
            155 => 0x9016,
            156 => 0xB017,
            157 => 0xB018,
            158 => 0x3019,
            159 => 0x301A,
            160 => 0x501B,
            161 => 0x501C,
            164..=167 => 0xB01F + u16::from(op - 164),
            168 => 0x9023,
            169 => 0x9024,
            170 => 0xB025,
            182 => 0x5400,
            183 => 0x9601,
            184 => 0x9602,
            185 => 0x3403,
            186 => 0x3404,
            189 => 0x9407,
            191 => 0xD609,
            196 => 0x7623,
            197 => 0x5624,
            200 => 0x7627,
            _ => 0,
        };
        if same != 0 {
            put(same, v);
            continue;
        }
        let word = |at: usize| u16_at(v, at).unwrap_or(0);
        match op {
            // 2.0 版只有行距，没有“几倍”。
            20 => put(0x6412, &[v, &[0; 4][..4 - v.len().min(4)]].concat()),
            30..=34 | 38..=42 => {
                let (n, e) = if op < 38 {
                    (op - 30, edge_old(word(0)))
                } else {
                    (op - 38, edge(word(0)))
                };
                // 写明了没有的，不能当作没写。
                let e = if e == [0; 4] { [255; 4] } else { e };
                put(0x6424 + u16::from(n), &e);
            }
            68 if v.len() >= 4 => {
                put(0x0855, &[1]);
                put(0x6A03, &v[..4]);
            }
            74 if v.len() >= 3 => {
                put(0x0855, &[1]);
                put(0x6A09, &[v[0], v[1], v[2], 0xF0]);
            }
            93 => {
                for op in [0x4A4F, 0x4A50, 0x4A51] {
                    put(op, v);
                }
            }
            95 => {
                if v[0] != 0 {
                    put(0x4A43, &[v[0], 0]);
                }
                if v[2] != 0x80 {
                    put(0x4845, &i16::from(v[2] as i8).to_le_bytes());
                }
            }
            99 => put(0x4A43, &[v[0], v.get(1).copied().unwrap_or(0)]),
            101 => {
                let n = i16_at(v, 0).unwrap_or(i16::from(v[0] as i8));
                put(0x4845, &n.to_le_bytes());
            }
            187 => {
                let all: Vec<u8> = (0..6).flat_map(|i| edge(word(i * 2))).collect();
                put(0xD605, &all);
            }
            188 | 190 => {
                let n = usize::from(u8_at(v, 0).unwrap_or(0));
                let from = 1 + (n + 1) * 2;
                let mut all = v[..from.min(v.len())].to_vec();
                for c in v.get(from..).unwrap_or(&[]).chunks_exact(10).take(n) {
                    all.extend([c[0] & 3, 0, 0, 0]);
                    for e in c[2..].chunks_exact(2) {
                        let e = u16::from_le_bytes([e[0], e[1]]);
                        all.extend(if op == 188 { edge_old(e) } else { edge(e) });
                    }
                }
                put(0xD608, &all);
            }
            193 | 199 => {
                let e = if op == 193 {
                    edge(word(3))
                } else {
                    edge_old(word(3))
                };
                put(0xD620, &[&v[..3], &e].concat());
            }
            _ => {}
        }
    }
}

/// 2.0 版的字符属性：一个结构的前几个字节，后面的都是 0。开关是“和样式相反”，
/// 别的几样各有一位说明算不算数。
fn image(d: &[u8], out: &mut Vec<u8>) {
    let at = |i: usize| d.get(i).copied().unwrap_or(0);
    let mut put = |op: u16, v: &[u8]| {
        out.extend(op.to_le_bytes());
        out.extend(v);
    };
    for (i, bit, op) in [
        (0, 0, 0x0835),
        (0, 1, 0x0836),
        (0, 3, 0x0838),
        (0, 5, 0x083A),
        (0, 6, 0x083B),
        (0, 7, 0x083C),
        (1, 2, 0x0837),
    ] {
        if at(i) >> bit & 1 != 0 {
            put(op, &[0x81]);
        }
    }
    for (i, bit, op) in [(0, 2, 0x0800), (1, 0, 0x0801), (1, 1, 0x0855)] {
        if at(i) >> bit & 1 != 0 {
            put(op, &[1]);
        }
    }
    let said = |bit: u8| at(2) >> bit & 1 != 0;
    if said(1) {
        for op in [0x4A4F, 0x4A50, 0x4A51] {
            put(op, &[at(4), at(5)]);
        }
    }
    if said(2) {
        put(0x4A43, &[at(6), at(7)]);
    }
    if said(5) {
        // 六位的有符号数，四分之一磅。
        let n = i16::from((at(8) << 2) as i8 >> 2) * 5;
        put(0x8840, &n.to_le_bytes());
    }
    if said(0) {
        put(0x2A42, &[at(9) & 31]);
    }
    if said(3) {
        put(0x2A3E, &[at(9) >> 5]);
    }
    if said(4) {
        put(0x4845, &i16::from(at(10) as i8).to_le_bytes());
    }
    if at(1) & 2 != 0 && d.len() >= 24 {
        put(0x6A03, &d[20..24]);
    }
}

/// 字体用的代码页；`None` 是西文的，要看文件本身是哪种语言。
pub fn page_of(set: u8, name: &str) -> Option<u16> {
    Some(match set {
        77 => 10000,
        128 => 932,
        129 | 130 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        // 名字里带着文种的老字体，常常没写字符集。
        _ => match name.rsplit(' ').next().unwrap_or("") {
            "Cyr" | "CYR" => 1251,
            "CE" => 1250,
            "Greek" => 1253,
            "Tur" | "TUR" => 1254,
            "Baltic" => 1257,
            _ => return None,
        },
    })
}

/// 语言编号对应的代码页。
fn page_of_language(lid: u16) -> u16 {
    match lid & 0x3FF {
        0x04 if lid == 0x0804 || lid == 0x1004 => 936,
        0x04 => 950,
        0x11 => 932,
        0x12 => 949,
        0x19 | 0x22 | 0x23 | 0x02 | 0x2F => 1251,
        0x05 | 0x0E | 0x15 | 0x18 | 0x1A | 0x1B | 0x1C | 0x24 => 1250,
        0x08 => 1253,
        0x1F => 1254,
        0x0D => 1255,
        0x01 | 0x20 | 0x29 => 1256,
        0x25..=0x27 => 1257,
        0x1E => 874,
        0x2A => 1258,
        _ => 1252,
    }
}

/// 2.0 版自带的样式：97 版的编号和名字；自己起名的是 4094。
fn built_in(n: usize) -> (u16, String) {
    let one = |id: u16, name: &str| (id, name.to_owned());
    match n {
        0 => one(0, "Normal"),
        247..=255 => (256 - n as u16, format!("heading {}", 256 - n)),
        226..=233 => (18 + 234 - n as u16, format!("toc {}", 234 - n)),
        234..=240 => (9 + 241 - n as u16, format!("index {}", 241 - n)),
        223 => one(28, "Normal Indent"),
        224 => one(39, "annotation reference"),
        225 => one(30, "annotation text"),
        241 => one(40, "line number"),
        242 => one(33, "index heading"),
        243 => one(32, "footer"),
        244 => one(31, "header"),
        245 => one(38, "footnote reference"),
        246 => one(29, "footnote text"),
        _ => one(4094, ""),
    }
}

/// 开头的一个字，和它占几个字节。
pub fn letter(d: &[u8], e: &'static Encoding) -> (String, usize) {
    // 前一个字节单独不成字的，和后一个合起来。
    if is_double(e)
        && let Some((s, false)) = d.get(..2).map(|p| e.decode_without_bom_handling(p))
        && s.chars().count() == 1
    {
        return (s.into_owned(), 2);
    }
    let one = d.get(..1).unwrap_or(&[]);
    (e.decode_without_bom_handling(one).0.into_owned(), 1)
}

fn is_double(e: &'static Encoding) -> bool {
    [932, 936, 949, 950].iter().any(|n| codepage(*n) == e)
}

/// 编号写在段落里的：第几级（10 是一级的编号，11 是项目符号，12 是跳过这一段）、什么样子。
#[derive(Clone, Copy, Default)]
struct Mark<'a> {
    level: Option<u8>,
    look: Option<&'a [u8]>,
}

/// 样式里后面要用到的几样。
struct Kept<'a> {
    base: u16,
    font: Option<u16>,
    mark: Mark<'a>,
}

/// 存属性的页里的一条：文字从哪个字节到哪个字节，属性在哪。
#[derive(Clone, Copy)]
struct Slot {
    from: usize,
    to: usize,
    at: usize,
    len: usize,
}

struct Reader<'a> {
    d: &'a [u8],
    two: bool,
    /// 一个字占几个字节。
    unit: usize,
    /// 没写明用哪种编码的文字。
    page: u16,
    fonts: Vec<(String, u8)>,
    styles: Vec<Option<Kept<'a>>>,
    /// 样式里都没写时的字体。
    plain: u16,
    /// 老的位置换成新的：两个字节的汉字合成了一个字，2.0 版的段落标记也是。
    at: Vec<u32>,
    /// 翻译过的属性：段落的样式、在哪、编号。
    seen: HashMap<usize, (u16, Range<usize>, Mark<'a>)>,
    /// 每一条段落的编号，和 [`Old::paras`] 一一对应。
    marks: Vec<Mark<'a>>,
    fields: Vec<bool>,
    /// 各节结束的位置，按老的数法。
    cuts: HashSet<usize>,
    /// 放好了的嵌入对象图像：几号对象的从哪个字节起，原来是哪条属性、换成了哪条。
    images: HashMap<u32, Option<u32>>,
    placed: HashMap<(usize, usize, u32), Range<usize>>,
    object: &'a dyn Fn(u32) -> Option<Vec<u8>>,
    out: Old,
}

/// `object` 取嵌入对象的图像：编号 → 带着大小的 WMF。
pub fn read<'a>(d: &'a [u8], object: &'a dyn Fn(u32) -> Option<Vec<u8>>) -> Option<Old> {
    let two = u16_at(d, 0) == Some(0xA5DB);
    let flags = u16_at(d, 0x0A)?;
    let lid = u16_at(d, 6)?;
    let mut r = Reader {
        d,
        two,
        unit: if !two && flags & 0x1000 != 0 { 2 } else { 1 },
        page: if u16_at(d, 0x14) == Some(256) {
            10000
        } else {
            page_of_language(lid)
        },
        fonts: Vec::new(),
        styles: Vec::new(),
        plain: 0,
        at: Vec::new(),
        seen: HashMap::new(),
        marks: Vec::new(),
        fields: Vec::new(),
        cuts: HashSet::new(),
        images: HashMap::new(),
        placed: HashMap::new(),
        object,
        out: Old {
            main: vec![0; 0x400],
            data: d.to_vec(),
            ..Old::default()
        },
    };
    r.out.main[..4].copy_from_slice(&[0xEC, 0xA5, 0xC1, 0]);
    r.read_fonts();
    r.read_styles();
    let sections = r.pair(6);
    r.cuts = plc(sections, if two { 6 } else { 12 })
        .0
        .into_iter()
        .collect();
    r.read_text(flags & 4 != 0)?;
    r.stories();
    Some(r.out)
}

impl<'a> Reader<'a> {
    /// 第 `n` 对“位置、长度”指的数据；次序和 97 版一样。
    fn pair(&mut self, n: usize) -> &'a [u8] {
        let at = match (self.two, n) {
            (true, 0..38) => 0x58 + n * 6,
            (true, _) => return &[],
            (false, 0..38) => 0x58 + n * 8,
            (false, _) => 0x192 + (n - 38) * 8,
        };
        let from = u32_at(self.d, at).unwrap_or(0) as usize;
        let len = if self.two {
            u16_at(self.d, at + 4).map(u32::from)
        } else {
            u32_at(self.d, at + 4)
        };
        let mut len = len.unwrap_or(0) as usize;
        if self.two && n == 15 && len == 0 {
            // 有些 2.0 版的文件，字体表的长度写成 0。
            len = (u32_at(self.d, at + 6).unwrap_or(0) as usize).saturating_sub(from);
        }
        if from == 0 || len == 0 {
            return &[];
        }
        match self.d.get(from..from.saturating_add(len)) {
            Some(d) => d,
            None => {
                self.out.skipped += 1;
                self.d.get(from..).unwrap_or(&[])
            }
        }
    }

    fn read_fonts(&mut self) {
        let d = self.pair(15);
        // 每种字体：长度、类别、（粗细）、字符集、（另一个名字在哪）、名字。
        let (set, name) = if self.two { (2, 3) } else { (4, 6) };
        let mut at = 2;
        while let Some(len) = u8_at(d, at) {
            let one = d.get(at..(at + 1 + usize::from(len)).min(d.len()));
            let one = one.unwrap_or(&[]);
            at += 1 + usize::from(len);
            let set = u8_at(one, set).unwrap_or(0);
            let raw = one.get(name..).unwrap_or(&[]);
            let raw = raw.split(|b| *b == 0).next().unwrap_or(&[]);
            let page = page_of(set, "").unwrap_or(self.page);
            let name = codepage(page).decode_without_bom_handling(raw).0;
            let name = name.trim_start_matches('@').to_owned();
            self.fonts.push((name, set));
        }
        // 写成 97 版的字体表。
        let mut out = (self.fonts.len() as u16).to_le_bytes().to_vec();
        out.extend([0; 2]);
        for (name, _) in &self.fonts {
            let name: Vec<u16> = name.encode_utf16().take(100).collect();
            out.push(39 + name.len() as u8 * 2 + 2);
            out.extend([0; 39]);
            out.extend(name.iter().flat_map(|c| c.to_le_bytes()));
            out.extend([0; 2]);
        }
        self.out.block(15, &out);
    }

    /// 第 `n` 种字体的文字用什么编码；符号字体是 `None`。
    fn encoding(&self, n: u16) -> Option<&'static Encoding> {
        let (name, set) = self
            .fonts
            .get(usize::from(n))
            .map_or(("", 0), |f| (&f.0, f.1));
        if set == 2 {
            return None;
        }
        Some(codepage(page_of(set, name).unwrap_or(self.page)))
    }

    /// 样式里定的，自己没写就看它照着的那个。
    fn styled<T>(&self, mut n: u16, get: impl Fn(&Kept<'a>) -> Option<T>) -> Option<T> {
        for _ in 0..12 {
            let s = self.styles.get(usize::from(n))?.as_ref()?;
            if let Some(v) = get(s) {
                return Some(v);
            }
            n = s.base;
        }
        None
    }

    fn mark(list: &[Sprm<'a>]) -> Mark<'a> {
        let get = |op: u8| list.iter().rev().find(|s| s.0 == op).map(|s| s.1);
        Mark {
            level: get(13).and_then(|v| u8_at(v, 0)),
            look: get(12).filter(|v| v.len() >= 20),
        }
    }

    fn read_styles(&mut self) {
        let d = self.pair(1);
        let mut out = Vec::new();
        let add = if self.two {
            Self::styles_two
        } else {
            Self::styles_six
        };
        let count = add(self, d, &mut out);
        let mut all = 18u16.to_le_bytes().to_vec();
        for v in [count, 10, 0, 0, 0, 0] {
            all.extend(v.to_le_bytes());
        }
        // 三种默认字体是同一种。
        for _ in 0..3 {
            all.extend(self.plain.to_le_bytes());
        }
        all.extend(out);
        self.out.block(1, &all);
    }

    fn styles_six(&mut self, d: &'a [u8], out: &mut Vec<u8>) -> u16 {
        let head = usize::from(u16_at(d, 0).unwrap_or(0));
        let count = u16_at(d, 2).unwrap_or(0);
        let base = usize::from(u16_at(d, 4).unwrap_or(8));
        self.plain = u16_at(d, 14).filter(|_| head >= 14).unwrap_or(0);
        let mut at = 2 + head;
        for n in 0..count {
            let Some(len) = u16_at(d, at).map(usize::from) else {
                self.out.skipped += 1;
                return n;
            };
            let s = d.get(at + 2..(at + 2 + len).min(d.len())).unwrap_or(&[]);
            at += 2 + len + len % 2;
            let one = self.style_six(s, base);
            if one.is_none() {
                self.styles.push(None);
            }
            out.extend(one.unwrap_or_else(|| vec![0; 2]));
        }
        count
    }

    fn style_six(&mut self, d: &'a [u8], base: usize) -> Option<Vec<u8>> {
        let (id, kind, more) = (u16_at(d, 0)?, u16_at(d, 2)?, u16_at(d, 4)?);
        let len = usize::from(u8_at(d, base)?);
        let name = d.get(base + 1..base + 1 + len)?;
        let mut at = base + 2 + len;
        let mut list = Vec::new();
        for _ in 0..(more & 15).min(2) {
            let Some(n) = u16_at(d, at).map(usize::from) else {
                break;
            };
            list.push(d.get(at + 2..(at + 2 + n).min(d.len())).unwrap_or(&[]));
            at += 2 + n + n % 2;
        }
        let get = |i: usize| list.get(i).copied().unwrap_or(&[]);
        let (para, run) = match kind & 15 {
            1 => (get(0).get(2..).unwrap_or(&[]), get(1)),
            _ => (&[][..], get(0)),
        };
        let para = split(para, false);
        let mark = Self::mark(&para);
        let (mut p, mut r) = (Vec::new(), Vec::new());
        modern(&para, &mut p);
        modern(&split(run, false), &mut r);
        let name = codepage(self.page).decode_without_bom_handling(name).0;
        Some(self.style(id & 0xFFF, kind, &name, mark, &p, &r))
    }

    /// 记下样式，写成 97 版的一条。
    fn style(
        &mut self,
        id: u16,
        kind: u16,
        name: &str,
        mark: Mark<'a>,
        para: &[u8],
        run: &[u8],
    ) -> Vec<u8> {
        let font = last(&sprms(run), &[0x4A4F]).and_then(|v| u16_at(v, 0));
        let nth = self.styles.len() as u16;
        self.styles.push(Some(Kept {
            base: kind >> 4,
            font,
            mark,
        }));
        let mut s = Vec::new();
        let count = if kind & 15 == 1 { 2u16 } else { 1 };
        for v in [id, kind, count | nth << 4, 0, 0] {
            s.extend(v.to_le_bytes());
        }
        let name: Vec<u16> = name.encode_utf16().collect();
        s.extend((name.len() as u16).to_le_bytes());
        s.extend(name.iter().chain(&[0]).flat_map(|c| c.to_le_bytes()));
        let mut put = |d: &[u8]| {
            s.extend((d.len() as u16).to_le_bytes());
            s.extend(d);
            s.extend(&[0][..d.len() % 2]);
        };
        if kind & 15 == 1 {
            put(&[&nth.to_le_bytes(), para].concat());
        }
        put(run);
        [&(s.len() as u16).to_le_bytes()[..], &s].concat()
    }

    /// 2.0 版：名字、字符属性、段落属性分在三张表里，后面是各自照着谁。
    fn styles_two(&mut self, d: &'a [u8], out: &mut Vec<u8>) -> u16 {
        let first = u16_at(d, 0).unwrap_or(0);
        let mut tables = [&[][..]; 3];
        let mut at = 2;
        for t in &mut tables {
            let len = usize::from(u16_at(d, at).unwrap_or(0));
            *t = d.get(at + 2..(at + len).min(d.len())).unwrap_or(&[]);
            at += len;
        }
        let bases = d.get(at + 2..).unwrap_or(&[]);
        // 一张表里的每一条：长度（255 是没有这个样式）、内容。
        let items = |d: &'a [u8]| {
            let mut at = 0;
            let mut out: Vec<Option<&'a [u8]>> = Vec::new();
            while let Some(n) = u8_at(d, at).filter(|_| out.len() < 256) {
                at += 1;
                let len = if n == 255 { 0 } else { usize::from(n) };
                out.push(d.get(at..at + len).filter(|_| n != 255));
                at += len;
            }
            out
        };
        let [names, runs, paras] = tables.map(items);
        let mut list: Vec<Option<(u16, usize)>> = vec![None; 256];
        for i in 0..names.len().max(runs.len()).max(paras.len()) {
            let used = [&names, &runs, &paras]
                .iter()
                .any(|t| t.get(i).is_some_and(Option::is_some));
            let n = (i as u16).wrapping_sub(first) & 255;
            let base = u8_at(bases, i * 2 + 1).map_or(222, u16::from);
            let base = if base == 222 || base == n {
                0xFFF
            } else {
                base
            };
            if used {
                list[usize::from(n)] = Some((base, i));
            }
        }
        for (n, one) in list.into_iter().enumerate() {
            let Some((base, i)) = one else {
                self.styles.push(None);
                out.extend([0; 2]);
                continue;
            };
            let get = |t: &[Option<&'a [u8]>]| t.get(i).copied().flatten().unwrap_or(&[]);
            let (id, own) = built_in(n);
            let raw = codepage(self.page)
                .decode_without_bom_handling(get(&names))
                .0;
            let name = if raw.is_empty() {
                own
            } else {
                raw.into_owned()
            };
            let para = split(get(&paras).get(7..).unwrap_or(&[]), true);
            let (mut p, mut r) = (Vec::new(), Vec::new());
            // 孤行控制是整篇文档的设置。
            let dop = self.pair(31);
            if n == 0 && dop.first().is_some_and(|b| b & 2 == 0) {
                p.extend([0x31, 0x24, 0]);
            }
            modern(&para, &mut p);
            image(get(&runs), &mut r);
            let kind = 1 | base << 4;
            let mark = Mark::default();
            out.extend(self.style(id, kind, &name, mark, &p, &r));
        }
        256
    }

    // ---- 文字和属性 ----

    /// 存属性的那些页里的每一条。
    fn slots(&mut self, n: usize, para: bool) -> Vec<Slot> {
        let (_, list) = plc(self.pair(n), 2);
        let mut pages: Vec<u16> = list.iter().filter_map(|p| u16_at(p, 0)).collect();
        // 每一页只用一次，不会比文件里的多。
        pages.truncate(self.d.len() / 512 + 1);
        // 位置表没写全的，那些页是挨着的。
        let at = if self.two { 0x13E } else { 0x18A } + if para { 2 } else { 0 };
        let first = u16_at(self.d, at).unwrap_or(0);
        let count = u16_at(self.d, at + 4).unwrap_or(0);
        if usize::from(count) > pages.len() {
            pages = (first..first.saturating_add(count)).collect();
        }
        let step = match (para, self.two) {
            (true, false) => 7,
            _ => 1,
        };
        let mut out = Vec::new();
        for p in pages {
            let start = usize::from(p) * 512;
            let Some(page) = self.d.get(start..start + 512) else {
                self.out.skipped += 1;
                continue;
            };
            let count = usize::from(page[511]);
            for i in 0..count {
                let (Some(from), Some(to)) = (u32_at(page, i * 4), u32_at(page, i * 4 + 4)) else {
                    break;
                };
                let Some(o) = page.get((count + 1) * 4 + i * step) else {
                    break;
                };
                let o = usize::from(*o) * 2;
                let mut one = Slot {
                    from: from as usize,
                    to: to as usize,
                    at: 0,
                    len: 0,
                };
                if o > 0 {
                    one.at = start + o + 1;
                    one.len = usize::from(page[o]) * if para { 2 } else { 1 };
                    one.len = one.len.min(510 - o);
                }
                if one.from < one.to {
                    out.push(one);
                }
            }
        }
        out.sort_by_key(|s| s.from);
        // 一个字只归一条管；坏文件里才会叠着。
        let mut end = 0;
        out.retain_mut(|s| {
            s.from = s.from.max(end);
            end = end.max(s.to);
            s.from < s.to
        });
        out
    }

    /// 翻译一条属性，翻译过的不再翻译。
    fn props(&mut self, s: Slot, para: bool) -> (u16, Range<usize>, Mark<'a>) {
        if s.len == 0 {
            return (0, 0..0, Mark::default());
        }
        if let Some(v) = self.seen.get(&s.at) {
            return v.clone();
        }
        let d = self.d.get(s.at..s.at + s.len).unwrap_or(&[]);
        let from = self.out.props.len();
        let mut style = 0;
        let mut mark = Mark::default();
        if para {
            let skip = if self.two {
                style = u8_at(d, 0).unwrap_or(0).into();
                7
            } else {
                style = u16_at(d, 0).unwrap_or(0);
                2
            };
            let list = split(d.get(skip..).unwrap_or(&[]), self.two);
            mark = Self::mark(&list);
            modern(&list, &mut self.out.props);
        } else if self.two {
            image(d, &mut self.out.props);
        } else {
            modern(&split(d, false), &mut self.out.props);
        }
        let v = (style, from..self.out.props.len(), mark);
        self.seen.insert(s.at, v.clone());
        v
    }

    /// 文字分几块存放，和给它们补的那些属性。
    fn pieces(&mut self, complex: bool, total: usize) -> Option<(Vec<Chunk>, Extra)> {
        let start = u32_at(self.d, 0x18)? as usize;
        if !complex {
            return Some((vec![(total, start, 0)], Extra::new()));
        }
        let clx = self.pair(33);
        let mut at = 0;
        let mut extra: Vec<&[u8]> = Vec::new();
        while clx.get(at) == Some(&1) {
            let n = usize::from(u16_at(clx, at + 1)?);
            extra.push(clx.get(at + 3..at + 3 + n)?);
            at += 3 + n;
        }
        let list = clx.get(at + 5..).filter(|_| clx.get(at) == Some(&2))?;
        let (cps, pcds) = plc(list, 8);
        let (mut out, mut kinds) = (Vec::new(), Extra::new());
        for (w, p) in cps.windows(2).zip(pcds) {
            let from = u32_at(p, 2)? as usize;
            let prm = u16_at(p, 6)?;
            kinds.entry(prm).or_insert_with(|| match prm {
                0 => Vec::new(),
                n if n & 1 != 0 => extra
                    .get(usize::from(n >> 1))
                    .map_or(Vec::new(), |d| d.to_vec()),
                n => vec![(n >> 1 & 127) as u8, (n >> 8) as u8],
            });
            out.push((w[1].checked_sub(w[0])?, from, prm));
        }
        Some((out, kinds))
    }

    /// 各篇的长度：正文、脚注、页眉、宏、批注、尾注、文本框、页眉里的文本框。
    fn lengths(&self) -> [usize; 8] {
        let count = |i: usize| u32_at(self.d, 0x34 + i * 4).unwrap_or(0) as usize;
        [0, 1, 2, 3, 4, 5, 6, 7].map(|i| if self.two && i > 4 { 0 } else { count(i) })
    }

    fn read_text(&mut self, complex: bool) -> Option<()> {
        let total = self
            .lengths()
            .iter()
            .fold(0usize, |a, b| a.saturating_add(*b));
        let (pieces, extra) = self.pieces(complex, total)?;
        // 几块用同一种的，只翻译一次。
        let extra: HashMap<u16, (Range<usize>, Option<u16>)> = extra
            .iter()
            .map(|(prm, d)| {
                let from = self.out.props.len();
                let more = split(d, self.two);
                modern(&more, &mut self.out.props);
                let style = more.iter().rev().find(|s| s.0 == 2);
                let style =
                    style.and_then(|s| u16_at(s.1, 0).or_else(|| u8_at(s.1, 0).map(u16::from)));
                (*prm, (from..self.out.props.len(), style))
            })
            .collect();
        let runs = self.slots(12, false);
        let paras = self.slots(13, true);
        let starts: HashSet<usize> = paras.iter().map(|p| p.from).collect();
        // 字数是文件里写的，不能信：总共不会比文件长。
        let mut room = self.d.len();
        for (count, start, prm) in pieces {
            let have = self.d.len().saturating_sub(start) / self.unit;
            let n = count.min(have).min(room);
            room -= n;
            let base = self.at.len();
            let (extra, style) = extra.get(&prm).cloned().unwrap_or((0..0, None));
            let end = start + n * self.unit;
            let (mut i, mut j) = (
                runs.partition_point(|r| r.to <= start),
                paras.partition_point(|r| r.to <= start),
            );
            let mut pos = start;
            while pos < end {
                let next = |list: &[Slot], k: &mut usize| {
                    while list.get(*k).is_some_and(|s| s.to <= pos) {
                        *k += 1;
                    }
                    match list.get(*k) {
                        Some(s) if s.from <= pos => (s.to.min(end), Some(*s)),
                        Some(s) => (s.from.min(end), None),
                        None => (end, None),
                    }
                };
                let (a, run) = next(&runs, &mut i);
                let (b, para) = next(&paras, &mut j);
                let to = pos + (a.min(b) - pos).next_multiple_of(self.unit);
                let own = style.or_else(|| para.map(|p| self.props(p, true).0));
                self.words(pos..to, run, own.unwrap_or(0), &extra, &starts);
                pos = to;
            }
            if n < count {
                self.out.skipped += 1;
            }
            self.at.push(self.out.text.len() as u32);
            // 段落的属性。
            let mut j = paras.partition_point(|r| r.to <= start);
            while let Some(p) = paras.get(j).filter(|p| p.from < end) {
                j += 1;
                let (own, list, mark) = self.props(*p, true);
                let cp = |fc: usize| {
                    let k = base + (fc.clamp(start, end) - start) / self.unit;
                    self.at.get(k).copied().unwrap_or(0) as usize
                };
                let (from, to) = (cp(p.from), cp(p.to));
                if from < to {
                    self.out.paras.push(Piece {
                        from,
                        to,
                        style: style.unwrap_or(own),
                        list,
                        more: extra.clone(),
                    });
                    self.marks.push(mark);
                }
            }
            self.at.pop();
            if n < count {
                break;
            }
        }
        self.at.push(self.out.text.len() as u32);
        Some(())
    }

    /// 同一种格式的一段文字。
    fn words(
        &mut self,
        at: Range<usize>,
        run: Option<Slot>,
        style: u16,
        more: &Range<usize>,
        starts: &HashSet<usize>,
    ) {
        let own_list = run.map_or(0..0, |s| self.props(s, false).1);
        let mut list = own_list.clone();
        let own = sprms(&self.out.props[list.clone()]);
        let on = |id: u16| last(&own, &[id]).is_some_and(|v| v.first() != Some(&0));
        let special = on(0x0855);
        let symbol = last(&own, &[0x6A09]).is_some();
        let font = |v: &[u8]| u16_at(v, 0);
        let font = last(&own, &[0x4A4F]).and_then(font).or_else(|| {
            let char_style = last(&own, &[0x4A30]).and_then(font);
            char_style.and_then(|s| self.styled(s, |k| k.font))
        });
        let font = font.or_else(|| self.styled(style, |k| k.font));
        let encoding = self.encoding(font.unwrap_or(self.plain));
        let object = on(0x080A)
            .then(|| last(&own, &[0x6A03]).and_then(|v| u32_at(v, 0)))
            .flatten();
        let from = self.out.text.len();
        let bytes = &self.d[at.clone()];
        let mut i = 0;
        while i < bytes.len() {
            self.at.push(self.out.text.len() as u32);
            let c = if self.unit == 2 {
                i += 2;
                u16_at(bytes, i - 2).unwrap_or(0x20)
            } else {
                i += 1;
                u16::from(bytes[i - 1])
            };
            let fc = at.start + i - 1;
            if self.two && matches!(c, 10 | 13) && !starts.contains(&fc) {
                let before = fc.checked_sub(1).and_then(|k| self.d.get(k));
                let cut = self.cuts.contains(&(self.at.len() + 1));
                // 段落标记是两个字符，格子、一节的结尾是三个，都只算一个。
                if c == 10 && before == Some(&13)
                    || c == 13 && (before == Some(&7) || before == Some(&12) && cut)
                {
                    continue;
                }
            }
            match c {
                0x13 => self.fields.push(true),
                0x14 => {
                    if let Some(f) = self.fields.last_mut() {
                        *f = false;
                    }
                }
                0x15 => {
                    self.fields.pop();
                }
                // 页码：换成域。
                0 if special => {
                    let page = "\u{13} PAGE \u{14}1\u{15}";
                    self.out.text.extend(page.encode_utf16());
                    continue;
                }
                1 if object.is_some() && self.fields.last() != Some(&true) => {
                    let id = object.unwrap_or(0);
                    // 图像接在后面，属性改成指着它。
                    let to = *self.images.entry(id).or_insert_with(|| {
                        let picture = (self.object)(id)?;
                        let to = self.out.data.len() as u32;
                        self.out.data.extend(picture);
                        Some(to)
                    });
                    match to {
                        Some(to) => {
                            let props = &mut self.out.props;
                            let key = (own_list.start, own_list.end, to);
                            let made = self.placed.entry(key).or_insert_with(|| {
                                let start = props.len();
                                props.extend_from_within(own_list.clone());
                                props.extend([0x0A, 0x08, 0, 0x03, 0x6A]);
                                props.extend(to.to_le_bytes());
                                start..props.len()
                            });
                            list = made.clone();
                        }
                        None => self.out.lack(t!("文档中的部分内容不受支持，未显示")),
                    }
                }
                // 日期、时间之类，由 Word 当场写出来的字。
                6 | 10..=12 | 14..=18 | 22..=39 | 41 if special && !symbol => {
                    self.out.lack(t!("文档中的部分内容不受支持，未显示"));
                    continue;
                }
                _ => {}
            }
            if c < 0x80 && encoding.is_some() || special || c < 0x20 {
                self.out.text.push(c);
                continue;
            }
            let Some(e) = encoding else {
                self.out.text.push(0xF000 | c & 0xFF);
                continue;
            };
            let raw = c.to_be_bytes();
            let (s, used) = match self.unit {
                2 if c >= 0x100 => letter(&raw, e),
                2 => letter(&raw[1..], e),
                _ => letter(&bytes[i - 1..], e),
            };
            if self.unit == 1 && used == 2 {
                self.at.push(self.out.text.len() as u32);
                i += 1;
            }
            self.out.text.extend(s.encode_utf16());
        }
        let to = self.out.text.len();
        if from < to {
            self.out.runs.push(Piece {
                from,
                to,
                style: 0,
                list,
                more: more.clone(),
            });
        }
    }
}

/// 从额度里用掉 `n`；不够的不用，返回 `false`。几处指着同一份内容的坏文件，展开后不会没完没了。
fn spend(room: &mut usize, n: usize) -> bool {
    let left = room.checked_sub(n);
    *room = left.unwrap_or(*room);
    left.is_some()
}

/// 一块文字：几个字、从哪个字节起、另外补的属性是哪一种。
type Chunk = (usize, usize, u16);
/// 一块文字可以指明的补充属性。
type Extra = HashMap<u16, Vec<u8>>;

/// 换成新位置以后，一篇的开头和长度。
#[derive(Clone, Copy, Default)]
struct Story {
    old: usize,
    len: usize,
}

fn numbers(list: impl IntoIterator<Item = u32>) -> Vec<u8> {
    list.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// 一串名字，每个前面写着多长；头上是整串占几个字节。
fn strings(d: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(n) = u8_at(d, at).map(usize::from) {
        let Some(s) = d.get(at + 1..at + 1 + n) else {
            break;
        };
        out.push(s);
        at += 1 + n;
    }
    out
}

impl<'a> Reader<'a> {
    fn cp(&self, old: usize) -> usize {
        let last = self.out.text.len();
        self.at.get(old).map_or(last, |v| *v as usize)
    }

    /// 一篇里的位置，换成新的。
    fn moved(&self, s: Story, at: &[usize]) -> Vec<u32> {
        let base = self.cp(s.old);
        let new = |a: &usize| self.cp(s.old + (*a).min(s.len + 1)).saturating_sub(base);
        at.iter().map(|a| new(a) as u32).collect()
    }

    fn name(&self, s: &[u8]) -> Vec<u16> {
        let s = codepage(self.page).decode_without_bom_handling(s).0;
        s.encode_utf16().collect()
    }

    /// 写成 97 版的一串名字。
    fn names(&self, list: &[&[u8]]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xFF];
        out.extend((list.len() as u16).to_le_bytes());
        out.extend([0; 2]);
        for s in list {
            out.extend(self.name_bytes(s));
        }
        out
    }

    fn name_bytes(&self, s: &[u8]) -> Vec<u8> {
        let s = self.name(s);
        let head = (s.len() as u16).to_le_bytes();
        let body = s.iter().flat_map(|c| c.to_le_bytes());
        head.into_iter().chain(body).collect()
    }

    /// 文字以外的各张表。
    fn stories(&mut self) {
        let mut old = 0;
        let list = self.lengths().map(|len| {
            let s = Story { old, len };
            old = old.saturating_add(len);
            s
        });
        for (i, s) in list.iter().enumerate() {
            let n = self.cp(s.old + s.len).saturating_sub(self.cp(s.old));
            let at = 0x4C + i * 4;
            self.out.main[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
        }
        let [body, foot, head, _, said, end, frames, head_frames] = list;

        // 脚注、尾注：记号在哪、各条从哪到哪。
        for (refs, texts, s) in [(2, 3, foot), (46, 47, end)] {
            let (at, kinds) = plc(self.pair(refs), 2);
            if kinds.is_empty() {
                continue;
            }
            let mut v = numbers(self.moved(body, &at));
            v.extend(kinds.concat());
            self.out.block(refs, &v);
            let (at, _) = plc(self.pair(texts), 0);
            let v = numbers(self.moved(s, &at));
            self.out.block(texts, &v);
        }
        self.comments(body, said);

        // 书签。
        let list = strings(self.pair(21).get(2..).unwrap_or(&[]));
        let d = self.pair(22);
        if let Some(size) = (d.len().saturating_sub(4)).checked_div(list.len()) {
            let (at, _) = plc(d, size.saturating_sub(4));
            let mut v = numbers(self.moved(body, &at));
            v.resize(v.len() + at.len().saturating_sub(1) * 4, 0);
            let names = self.names(&list);
            self.out.block(21, &names);
            self.out.block(22, &v);
        }
        // 改过文件的人。
        let list = strings(self.pair(51).get(2..).unwrap_or(&[]));
        let v = self.names(&list);
        self.out.block(51, &v);

        let mut dop = self.pair(31).to_vec();
        if self.two {
            // 脚注从几开始、什么时候重来：少一位，没有尾注。
            dop.truncate(48);
            if let Some(v) = u16_at(&dop, 2) {
                let v = (v & 1) << 1 | (v >> 1) << 2;
                dop[2..4].copy_from_slice(&v.to_le_bytes());
            }
        }
        self.out.block(31, &dop);

        for (n, s) in [(56, frames), (58, head_frames)] {
            let (at, _) = plc(self.pair(n), 0);
            if at.len() > 1 {
                let mut v = numbers(self.moved(s, &at));
                v.resize(v.len() + (at.len() - 1) * 22, 0);
                self.out.block(n, &v);
            }
        }
        let outlines = self.sections(body, head, dop.get(1).copied().unwrap_or(0));
        self.drawings(body, head);
        self.numbering(&outlines);
    }

    /// 批注：记号的位置、是谁的、内容。管着哪些字没有写。
    fn comments(&mut self, body: Story, said: Story) {
        let (at, what) = plc(self.pair(4), 20);
        if what.is_empty() {
            return;
        }
        let mut v = numbers(self.moved(body, &at));
        for a in what {
            let mut one = [0; 30];
            one[20..22].copy_from_slice(&a[10..12]);
            one[26..].fill(0xFF);
            v.extend(one);
        }
        self.out.block(4, &v);
        let (at, _) = plc(self.pair(5), 0);
        let v = numbers(self.moved(said, &at));
        self.out.block(5, &v);
        let mut v = Vec::new();
        for s in strings(self.pair(36)) {
            v.extend(self.name_bytes(s));
        }
        self.out.block(36, &v);
    }

    /// 各节的设置和页眉页脚。返回各节到哪为止、标题怎么编号。
    fn sections(&mut self, body: Story, head: Story, notes: u8) -> Vec<(usize, Option<&'a [u8]>)> {
        let (at, seds) = plc(self.pair(6), if self.two { 6 } else { 12 });
        let (heads, _) = plc(self.pair(11), 0);
        let mut out = Vec::new();
        let mut v = numbers(self.moved(body, &at));
        let ends = v.clone();
        // 先是脚注的几种分隔线，然后每一节只有写明了的几种，次序和 97 版一样。
        let mut k = notes.count_ones() as usize;
        let mut stories: Vec<usize> = vec![heads.get(k).copied().unwrap_or(0); 6];
        let mut room = self.d.len();
        for (i, s) in seds.iter().enumerate() {
            let from = u32_at(s, 2).unwrap_or(u32::MAX) as usize;
            let (len, skip) = if self.two {
                (u8_at(self.d, from).map(usize::from), 1)
            } else {
                (u16_at(self.d, from).map(usize::from), 2)
            };
            let list = len.and_then(|n| self.d.get(from + skip..from + skip + n));
            let list = list.filter(|d| spend(&mut room, d.len()));
            if list.is_none() && from != u32::MAX as usize && !self.d.is_empty() {
                self.out.skipped += 1;
            }
            let list = split(list.unwrap_or(&[]), self.two);
            let get = |op: u8| list.iter().rev().find(|s| s.0 == op).map(|s| s.1);
            let has = get(153).and_then(|v| u8_at(v, 0)).unwrap_or(0);
            for bit in 0..6 {
                stories.push(heads.get(k).or(heads.last()).copied().unwrap_or(0));
                k += usize::from(has >> bit & 1);
            }
            out.push((
                u32_at(&ends, i * 4 + 4).unwrap_or(u32::MAX) as usize,
                get(133).filter(|v| v.len() >= 212),
            ));
            let mut sep = Vec::new();
            modern(&list, &mut sep);
            let to = self.out.main.len() as u32;
            self.out.main.extend((sep.len() as u16).to_le_bytes());
            self.out.main.extend(sep);
            v.extend([0; 2]);
            v.extend(to.to_le_bytes());
            v.extend([0; 6]);
        }
        self.out.block(6, &v);
        if !heads.is_empty() {
            stories.push(heads.get(k).or(heads.last()).copied().unwrap_or(0));
            let v = numbers(self.moved(head, &stories));
            self.out.block(11, &v);
        }
        out
    }
}

// ---- 图形 ----

/// 画里的一个形状。
struct Drawn {
    /// 左、上、右、下，缇。
    rect: [i32; 4],
    shape: Made,
}

const EMU: i32 = 635;

fn color(d: &[u8], at: usize) -> u32 {
    let v = u32_at(d, at).unwrap_or(0);
    if v >> 24 & 1 != 0 {
        let [r, g, b] = INKS.get((v & 255) as usize).copied().unwrap_or([0; 3]);
        u32::from_le_bytes([r, g, b, 0])
    } else {
        v & 0xFF_FFFF
    }
}

impl Drawn {
    fn new(kind: u16, rect: [i32; 4]) -> Drawn {
        Drawn {
            rect,
            shape: Made::new(kind),
        }
    }

    fn set(&mut self, id: u16, v: i32) {
        self.shape.set(id, v);
    }

    fn line(&mut self, d: &[u8]) {
        let style = u16_at(d, 6).unwrap_or(0);
        self.set(448, color(d, 0) as i32);
        self.set(459, i32::from(u16_at(d, 4).unwrap_or(15).max(1)) * EMU);
        if let Some(k @ 1..=4) = Some(i32::from(style)) {
            self.set(462, k);
        }
        self.set(511, if style == 5 { 0x8_0000 } else { 0x8_0008 });
    }

    fn fill(&mut self, d: &[u8]) {
        /// 前景色占百分之几；后面的各种条纹，照它们的疏密当作一种颜色。
        const PARTS: [u32; 26] = [
            0, 0, 5, 10, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90, 50, 50, 50, 50, 50, 50, 25, 25,
            25, 25, 25, 25,
        ];
        let pattern = usize::from(u16_at(d, 8).unwrap_or(0));
        let (fore, back) = (color(d, 0).to_le_bytes(), color(d, 4).to_le_bytes());
        let part = PARTS.get(pattern).copied().unwrap_or(0);
        let mut c = [0; 4];
        for (i, c) in c.iter_mut().take(3).enumerate() {
            let sum = u32::from(fore[i]) * part + u32::from(back[i]) * (100 - part);
            *c = (sum / 100) as u8;
        }
        self.set(385, i32::from_le_bytes(c));
        self.set(447, if pattern == 0 { 0x10_0000 } else { 0x10_0010 });
    }

    fn shadow(&mut self, d: &[u8]) {
        if u16_at(d, 0).unwrap_or(0) != 0 {
            self.set(517, i32::from(i16_at(d, 2).unwrap_or(0)) * EMU);
            self.set(518, i32::from(i16_at(d, 4).unwrap_or(0)) * EMU);
            self.set(575, 0x2_0002);
        }
    }

    fn arrows(&mut self, d: &[u8]) {
        for (i, [kind, width, length]) in [[464, 466, 467], [465, 468, 469]].into_iter().enumerate()
        {
            let v = i32::from(u16_at(d, i * 2).unwrap_or(0));
            if v & 3 != 0 {
                self.set(kind, 1);
                self.set(width, (v >> 2 & 3).clamp(1, 3) - 1);
                self.set(length, (v >> 4 & 3).clamp(1, 3) - 1);
            }
        }
    }

    /// 文本框：第几个的字。
    fn words(&mut self, d: &[u8], nth: usize) {
        let gap = i32::from(u16_at(d, 26).unwrap_or(0));
        for id in 129..=132 {
            self.set(id, gap * EMU);
        }
        self.set(128, (nth as i32 + 1) << 16);
    }

    fn polygon(&mut self, d: &[u8]) {
        self.line(d);
        self.fill(d.get(8..).unwrap_or(&[]));
        self.arrows(d.get(18..).unwrap_or(&[]));
        self.shadow(d.get(22..).unwrap_or(&[]));
        let bits = u16_at(d, 28).unwrap_or(0);
        let at = |i: usize| Some([i16_at(d, 30 + i * 4)?.into(), i16_at(d, 32 + i * 4)?.into()]);
        let mut points: Vec<[i32; 2]> = (0..usize::from(bits >> 1)).map_while(at).collect();
        if bits & 1 != 0
            && let Some(p) = points.first().copied()
        {
            points.push(p);
        }
        self.shape.points = points;
        let [l, t, r, b] = self.rect;
        self.set(322, (r - l).max(1));
        self.set(323, (b - t).max(1));
        if bits & 1 == 0 {
            self.set(447, 0x10_0000);
        }
    }

    /// `child` 是在组里的。
    fn write(&self, id: u32, child: bool) -> Vec<u8> {
        let mut s = self.shape.clone();
        if child {
            s.more = record(0, 0xF00F, &area(self.rect));
        }
        s.write(id)
    }
}

fn area(r: [i32; 4]) -> Vec<u8> {
    numbers(r.map(|v| v as u32))
}

/// 一幅画里的形状。`nth` 是下一个文本框的编号；第二个返回值说明有没有不认识的。
fn shapes(d: &[u8], mut nth: usize) -> (Vec<Drawn>, bool) {
    let mut out: Vec<Drawn> = Vec::new();
    let mut groups: Vec<[i32; 2]> = vec![[0; 2]];
    let mut odd = false;
    let mut at = 10;
    while let (Some(kind), Some(len)) = (u16_at(d, at), u16_at(d, at + 2)) {
        let len = usize::from(len).max(12);
        let one = d.get(at..(at + len).min(d.len())).unwrap_or(&[]);
        at += len;
        let n = |i: usize| i32::from(i16_at(one, i).unwrap_or(0));
        let [x, y] = groups.last().copied().unwrap_or_default();
        let (l, t) = (x + n(4), y + n(6));
        let rect = [l, t, l + n(8), t + n(10)];
        let body = one.get(12..).unwrap_or(&[]);
        let rest = |at: usize| body.get(at..).unwrap_or(&[]);
        let rounded = |at: usize| u16_at(body, at).is_some_and(|v| v & 1 != 0);
        match kind & 255 {
            0 if groups.len() < 30 => groups.push([l, t]),
            8 => {
                if groups.len() > 1 {
                    groups.pop();
                }
            }
            1 => {
                let [x0, y0, x1, y1] =
                    [0, 2, 4, 6].map(|i| i32::from(i16_at(body, i).unwrap_or(0)));
                let mut s = Drawn::new(
                    20,
                    [
                        l + x0.min(x1),
                        t + y0.min(y1),
                        l + x0.max(x1),
                        t + y0.max(y1),
                    ],
                );
                s.shape.flags = if x0 > x1 { 0x40 } else { 0 } | if y0 > y1 { 0x80 } else { 0 };
                s.line(rest(8));
                s.arrows(rest(16));
                s.shadow(rest(20));
                out.push(s);
            }
            kind @ 2..=5 => {
                let shape = match kind {
                    4 => 19,
                    5 => 3,
                    _ if rounded(24) => 2,
                    2 => 202,
                    _ => 1,
                };
                let mut s = Drawn::new(shape, rect);
                s.line(body);
                s.fill(rest(8));
                s.shadow(rest(18));
                if kind == 4 {
                    // 四分之一个椭圆，默认是右上角的那块。
                    let (left, up) = (u8_at(body, 24), u8_at(body, 25));
                    s.shape.flags = if up == Some(0) { 0x40 } else { 0 }
                        | if left == Some(0) { 0x80 } else { 0 };
                }
                if kind == 2 {
                    s.words(body, nth);
                    nth += 1;
                }
                out.push(s);
            }
            6 => {
                let mut s = Drawn::new(0, rect);
                s.polygon(body);
                out.push(s);
            }
            7 => {
                // 标注：一个文本框，一条折线，各自带着位置。
                let at = |i: usize| i32::from(i16_at(body, i).unwrap_or(0));
                let place = |i: usize| {
                    let (l, t) = (l + at(i + 4), t + at(i + 6));
                    [l, t, l + at(i + 8), t + at(i + 10)]
                };
                let mut line = Drawn::new(0, place(48));
                line.polygon(rest(60));
                out.push(line);
                let mut s = Drawn::new(if rounded(20 + 24) { 2 } else { 202 }, place(8));
                let own = rest(20);
                s.line(own);
                s.fill(own.get(8..).unwrap_or(&[]));
                s.shadow(own.get(18..).unwrap_or(&[]));
                s.words(own, nth);
                nth += 1;
                out.push(s);
            }
            _ => odd = true,
        }
    }
    (out, odd)
}

impl Reader<'_> {
    /// 画的东西：正文的、页眉的。
    fn drawings(&mut self, body: Story, head: Story) {
        let mut pages = Vec::new();
        let mut id = 1024u32;
        let mut room = self.d.len();
        for (n, spots, s) in [(38, 40, body), (39, 41, head)] {
            let (at, list) = plc(self.pair(n), 6);
            let places = self.moved(s, &at);
            let (mut kept, mut spa) = (Vec::new(), Vec::new());
            let mut all = record(15, 0xF004, &record(2, 0xF00A, &[0; 8]));
            let mut box_nth = 0;
            for (one, place) in list.iter().zip(&places) {
                let from = u32_at(one, 0).unwrap_or(0) as usize;
                let len = u16_at(self.d, from.saturating_add(2)).unwrap_or(0);
                let end = from.saturating_add(len.into()).min(self.d.len());
                let d = self.d.get(from..end).unwrap_or(&[]);
                if !spend(&mut room, d.len()) {
                    self.out.skipped += 1;
                    continue;
                }
                let (shapes, odd) = shapes(d, box_nth);
                box_nth += usize::from(u16_at(one, 4).unwrap_or(0));
                if odd || shapes.is_empty() {
                    self.out.lack(t!("文档中的部分内容不受支持，未显示"));
                }
                let Some(first) = shapes.first() else {
                    continue;
                };
                let rect = shapes.iter().fold(first.rect, |a, s| {
                    let [l, t, r, b] = s.rect;
                    [a[0].min(l), a[1].min(t), a[2].max(r), a[3].max(b)]
                });
                id += 1;
                let own = id;
                if shapes.len() == 1 {
                    all.extend(first.write(id, false));
                } else {
                    let mut g = record(1, 0xF009, &area(rect));
                    g.extend(record(2, 0xF00A, &numbers([id, 1])));
                    let mut g = record(15, 0xF004, &g);
                    for s in &shapes {
                        id += 1;
                        g.extend(s.write(id, true));
                    }
                    all.extend(record(15, 0xF003, &g));
                }
                let (x, y) = (u8_at(d, 4).unwrap_or(0), u8_at(d, 5).unwrap_or(0));
                // 没写明在文字上面的，垫在文字下面。
                let under = u16_at(d, 6).unwrap_or(0) & 0x2000 == 0;
                let flags = u16::from(x & 3) << 1 | u16::from(y & 3) << 3 | 3 << 5;
                let flags = flags | if under { 0x4000 } else { 0 };
                let mut v = own.to_le_bytes().to_vec();
                v.extend(area(rect));
                v.extend(flags.to_le_bytes());
                v.extend([0; 4]);
                spa.extend(v);
                kept.push(*place);
            }
            let last = kept.last().map_or(0, |v| v + 1);
            let mut v = numbers(kept.into_iter().chain([last]));
            v.extend(spa);
            self.out.block(spots, &v);
            pages.extend([(n - 38) as u8]);
            pages.extend(record(15, 0xF002, &record(15, 0xF003, &all)));
        }
        let mut v = record(15, 0xF000, &[]);
        v.extend(pages);
        self.out.block(50, &v);
    }
}

// ---- 编号 ----

/// 一套编号：每一级什么样子。标题的编号有九级。
struct List {
    levels: Vec<Option<Vec<u8>>>,
}

/// 一级编号，从第几个字节起的 16 个字节，和它前后的字。
struct Level<'a> {
    d: &'a [u8],
    before: &'a [u8],
    after: &'a [u8],
}

impl<'a> Level<'a> {
    /// `d` 开头是 `count` 级的设置，字从 `text` 起，一级接一级。
    fn new(d: &'a [u8], nth: usize, text: usize) -> Level<'a> {
        let len = |i: usize, k: usize| usize::from(u8_at(d, i * 16 + k).unwrap_or(0));
        let from = text + (0..nth).map(|i| len(i, 1) + len(i, 2)).sum::<usize>();
        let (a, b) = (len(nth, 1), len(nth, 2));
        Level {
            d: d.get(nth * 16..nth * 16 + 16).unwrap_or(&[]),
            before: d.get(from..from + a).unwrap_or(&[]),
            after: d.get(from + a..from + a + b).unwrap_or(&[]),
        }
    }

    /// 两段的编号是不是一样的，能接着数下去。
    fn same(&self, other: &Level<'_>) -> bool {
        self.d.first() == other.d.first()
            && self.d.get(10..12) == other.d.get(10..12)
            && self.before == other.before
            && self.after == other.after
    }
}

impl<'a> Reader<'a> {
    fn letters(&self, s: &[u8], font: Option<u16>) -> Vec<u16> {
        let e = match font {
            Some(f) => self.encoding(f),
            None => Some(codepage(self.page)),
        };
        match e {
            Some(e) => e.decode_without_bom_handling(s).0.encode_utf16().collect(),
            None => s.iter().map(|b| 0xF000 | u16::from(*b)).collect(),
        }
    }

    /// 写成 97 版的一级。`above` 是上一级的字，要带在前面的才用。
    fn level(&self, l: &Level<'_>, nth: usize, bullet: bool, above: &[u16]) -> (Vec<u8>, Vec<u16>) {
        let at = |i: usize| u8_at(l.d, i).unwrap_or(0);
        let word = |i: usize| u16_at(l.d, i).unwrap_or(0);
        let font = bullet.then(|| word(6));
        let mut words = if at(3) & 4 != 0 {
            above.to_vec()
        } else {
            Vec::new()
        };
        words.extend(self.letters(l.before, font));
        if !bullet {
            words.push(nth as u16);
        }
        words.extend(self.letters(l.after, font));

        let mut run = Vec::new();
        let mut put = |op: u16, v: &[u8]| {
            run.extend(op.to_le_bytes());
            run.extend(v);
        };
        // 写明了的才算数，没写明的跟着段落里的字。
        for (said, on, op) in [
            (at(3) >> 4, at(4) >> 3, 0x0835),
            (at(3) >> 5, at(4) >> 4, 0x0836),
            (at(3) >> 6, at(4) >> 5, 0x083A),
            (at(3) >> 7, at(4) >> 6, 0x083B),
            (at(4), at(4) >> 7, 0x0837),
        ] {
            if said & 1 != 0 {
                put(op, &[on & 1]);
            }
        }
        if at(4) >> 1 & 1 != 0 {
            put(0x2A3E, &[at(5) & 7]);
        }
        if at(5) >> 3 != 0 {
            put(0x2A42, &[at(5) >> 3]);
        }
        if let Some(f) = font {
            for op in [0x4A4F, 0x4A50, 0x4A51] {
                put(op, &f.to_le_bytes());
            }
        }
        if word(8) != 0 {
            put(0x4A43, &word(8).to_le_bytes());
        }

        let mut out = u32::from(word(10)).to_le_bytes().to_vec();
        out.push(if bullet { 23 } else { at(0) });
        out.push(at(3) & 3);
        out.extend([0; 9]);
        // 悬挂的，字对齐到缩进的地方；不悬挂的，空一格。
        out.push(if at(3) & 8 != 0 { 0 } else { 1 });
        out.extend([0; 8]);
        out.extend([run.len() as u8, 0, 0, 0]);
        out.extend(run);
        out.extend((words.len() as u16).to_le_bytes());
        out.extend(words.iter().flat_map(|c| c.to_le_bytes()));
        (out, words)
    }

    /// 编号写在每一段里，换成 97 版那样的一套套编号。`outlines` 是各节的标题怎么编号。
    fn numbering(&mut self, outlines: &[(usize, Option<&'a [u8]>)]) {
        /// 段落里的编号只能写到这么多。
        const MOST: usize = 0x7FE;
        let mut lists: Vec<List> = Vec::new();
        // 一级的编号正数到哪一套；表格里每一列各数各的。
        let mut running: HashMap<usize, (usize, &'a [u8])> = HashMap::new();
        let mut bullets: HashMap<&'a [u8], usize> = HashMap::new();
        // 标题编号：照哪一套设置、是哪一节的（各节重新数的才分）、换成了第几套。
        let mut outline: Option<(Option<&'a [u8]>, usize, usize)> = None;
        let mut above: Vec<Vec<u16>> = vec![Vec::new(); 9];
        let (mut column, mut inside, mut story) = (0, false, 0);
        let mut ends: Vec<usize> = Vec::new();
        for len in (0..8).filter_map(|i| u32_at(&self.out.main, 0x4C + i * 4)) {
            ends.push(ends.last().copied().unwrap_or(0) + len as usize);
        }
        // 没写编号的属性，和写了的放在哪：一样的段落用同一条。
        let origin: Vec<Range<usize>> = self.out.paras.iter().map(|p| p.list.clone()).collect();
        let mut written: HashMap<(usize, usize, usize, u8), Range<usize>> = HashMap::new();
        let mut k = 0;
        for at in 0..self.out.text.len() {
            if !matches!(self.out.text[at], 7 | 12 | 13) {
                continue;
            }
            while ends.get(story).is_some_and(|e| *e <= at) {
                story += 1;
                running.clear();
                column = 0;
            }
            while self.out.paras.get(k).is_some_and(|p| p.to <= at) {
                k += 1;
            }
            let Some(p) = self.out.paras.get(k).filter(|p| p.from <= at) else {
                continue;
            };
            let own = sprms(&self.out.props[origin[k].clone()]);
            let on = |id: u16| last(&own, &[id]).is_some_and(|v| v.first() != Some(&0));
            let (table, end_of_row) = (on(0x2416), on(0x2417));
            if !table && inside {
                running.clear();
            }
            inside = table;
            if !table || end_of_row {
                column = 0;
            }
            if end_of_row {
                continue;
            }
            let mine = self.marks.get(k).copied().unwrap_or_default();
            let level = mine
                .level
                .or_else(|| self.styled(p.style, |s| s.mark.level));
            let look = mine.look.or_else(|| self.styled(p.style, |s| s.mark.look));
            let across = look.and_then(|v| u8_at(v, 17)).unwrap_or(0) != 0;
            let key = match (table, across) {
                (false, _) => 0,
                (true, true) => usize::MAX,
                (true, false) => column + 1,
            };
            if self.out.text[at] == 7 {
                column += 1;
            }
            let found = match (level.unwrap_or(0), look) {
                (0, _) => {
                    running.remove(&key);
                    None
                }
                (11, Some(look)) => {
                    running.remove(&key);
                    let n = *bullets.entry(look).or_insert_with(|| {
                        let l = self.level(&Level::new(look, 0, 20), 0, true, &[]).0;
                        lists.push(List {
                            levels: vec![Some(l)],
                        });
                        lists.len() - 1
                    });
                    Some((n, 0))
                }
                (10, Some(look)) => {
                    let one = Level::new(look, 0, 20);
                    let same = running
                        .get(&key)
                        .filter(|r| one.same(&Level::new(r.1, 0, 20)))
                        .map(|r| r.0);
                    let n = same.unwrap_or_else(|| {
                        let l = (lists.len() < MOST).then(|| self.level(&one, 0, false, &[]).0);
                        lists.push(List { levels: vec![l] });
                        lists.len() - 1
                    });
                    running.insert(key, (n, look));
                    Some((n, 0))
                }
                (level @ 1..=9, look) => {
                    let nth = usize::from(level) - 1;
                    let section = outlines.partition_point(|s| s.0 <= at);
                    let set = outlines.get(section).and_then(|s| s.1);
                    let again = set.is_some_and(|v| v[144] != 0);
                    let section = if again { section + 1 } else { 0 };
                    let n = match outline {
                        Some((s, k, n)) if s == set && k == section => n,
                        _ => {
                            lists.push(List {
                                levels: vec![None; 9],
                            });
                            above = vec![Vec::new(); 9];
                            outline = Some((set, section, lists.len() - 1));
                            lists.len() - 1
                        }
                    };
                    // 有这一节的设置，就一次写全；没有的，照段落自己写的。
                    let want = if set.is_some() { 0..9 } else { nth..nth + 1 };
                    for i in want {
                        if n >= MOST || lists[n].levels[i].is_some() {
                            continue;
                        }
                        let one = match (set, look) {
                            (Some(d), _) => Level::new(d, i, 148),
                            (None, Some(d)) => Level::new(d, 0, 20),
                            _ => break,
                        };
                        let before = i.checked_sub(1).map_or(&[][..], |i| &above[i]);
                        let (l, words) = self.level(&one, i, false, before);
                        lists[n].levels[i] = Some(l);
                        above[i] = words;
                    }
                    Some((n, nth as u8))
                }
                _ => None,
            };
            let Some((n, nth)) = found else { continue };
            if n >= MOST {
                self.out.lack(t!("文档中的部分内容不受支持，未显示"));
                continue;
            }
            let list = origin[k].clone();
            let props = &mut self.out.props;
            let made = written.entry((list.start, list.end, n, nth));
            let made = made.or_insert_with(|| {
                let from = props.len();
                props.extend_from_within(list);
                props.extend([0x0A, 0x26, nth, 0x0B, 0x46]);
                props.extend((n as u16 + 1).to_le_bytes());
                from..props.len()
            });
            self.out.paras[k].list = made.clone();
        }
        lists.truncate(MOST);
        let mut heads = (lists.len() as u16).to_le_bytes().to_vec();
        let mut levels: Vec<u8> = Vec::new();
        let mut uses = (lists.len() as u32).to_le_bytes().to_vec();
        for (n, l) in lists.iter().enumerate() {
            let id = (n as u32 + 1).to_le_bytes();
            heads.extend(id);
            heads.extend([0; 22]);
            heads.extend([u8::from(l.levels.len() == 1), 0]);
            uses.extend(id);
            uses.extend([0; 12]);
            for one in &l.levels {
                // 没有用到的一级，写一个空的。
                levels.extend(one.as_deref().unwrap_or(&[0; 30]));
            }
        }
        uses.resize(uses.len() + lists.len() * 4, 0xFF);
        // 各级接在表的后面，不算在长度里。
        self.out.block(73, &heads);
        self.out.table.extend(levels);
        self.out.block(74, &uses);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 拼一个 6.0 版的文件：文字、字符属性和段落属性（到哪为止、内容）、各篇的长度、别的表。
    struct Made {
        d: Vec<u8>,
    }

    impl Made {
        const TEXT: usize = 0x400;

        fn new(text: &[u8], lengths: [u32; 8]) -> Made {
            let mut d = vec![0; Self::TEXT];
            d[..4].copy_from_slice(&[0xDC, 0xA5, 0x65, 0]);
            d[6..8].copy_from_slice(&[9, 4]);
            d.extend(text);
            let mut m = Made { d };
            m.word(0x18, Self::TEXT as u32);
            for (i, n) in lengths.into_iter().enumerate() {
                m.word(0x34 + i * 4, n);
            }
            m
        }

        fn word(&mut self, at: usize, v: u32) {
            self.d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }

        fn pair(&mut self, n: usize, body: &[u8]) -> usize {
            let at = if n < 38 {
                0x58 + n * 8
            } else {
                0x192 + (n - 38) * 8
            };
            let from = self.d.len();
            self.word(at, from as u32);
            self.word(at + 4, body.len() as u32);
            self.d.extend(body);
            from
        }

        /// 一页只放一条，省得算放不放得下。
        fn pages(&mut self, n: usize, list: &[(usize, Vec<u8>)]) {
            let mut numbers = Vec::new();
            let mut from = 0;
            let mut starts = Vec::new();
            for (to, body) in list {
                self.d.resize(self.d.len().next_multiple_of(512), 0);
                numbers.extend(((self.d.len() / 512) as u16).to_le_bytes());
                starts.push((Self::TEXT + from) as u32);
                let mut page = vec![0; 512];
                page[..4].copy_from_slice(&((Self::TEXT + from) as u32).to_le_bytes());
                page[4..8].copy_from_slice(&((Self::TEXT + to) as u32).to_le_bytes());
                page[8] = 10;
                page[20] = body.len() as u8;
                if n == 13 {
                    page[20] = body.len().div_ceil(2) as u8;
                }
                page[21..21 + body.len()].copy_from_slice(body);
                page[511] = 1;
                self.d.extend(page);
                from = *to;
            }
            starts.push((Self::TEXT + from) as u32);
            let table: Vec<u8> = starts
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .chain(numbers)
                .collect();
            self.pair(n, &table);
        }

        /// 字体：名字、字符集。
        fn fonts(&mut self, list: &[(&str, u8)]) {
            let mut v = vec![0; 2];
            for (name, set) in list {
                v.push(name.len() as u8 + 6);
                v.extend([0, 144, 1, *set, 0]);
                v.extend(name.as_bytes());
                v.push(0);
            }
            self.pair(15, &v);
        }

        fn plc(&mut self, n: usize, at: &[u32], data: &[u8]) {
            let v: Vec<u8> = at
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .chain(data.iter().copied())
                .collect();
            self.pair(n, &v);
        }

        fn part(&self, name: &str) -> String {
            convert(&self.d).unwrap().text(name).unwrap_or_default()
        }
    }

    /// 段落属性：样式是 0。
    fn para(sprms: &[u8]) -> Vec<u8> {
        [&[0, 0], sprms].concat()
    }

    /// 段落里的编号：第几级、写法、前后的字、从几开始、字体。
    fn numbered(level: u8, kind: u8, before: &[u8], after: &[u8], start: u8, font: u8) -> Vec<u8> {
        let mut v = vec![
            13,
            level,
            12,
            52,
            kind,
            before.len() as u8,
            after.len() as u8,
            8,
            0,
            0,
        ];
        v.extend([font, 0, 0, 0, start, 0, 0x68, 1, 0, 0]);
        v.extend([0; 4]);
        v.extend(before);
        v.extend(after);
        v.resize(4 + 52, 0);
        // 缩进 360，头一行往回。
        v.extend([17, 0x68, 1, 19, 0x98, 0xFE]);
        v
    }

    /// 一份什么都有一点的文件。
    pub fn sample() -> Vec<u8> {
        made().d
    }

    fn made() -> Made {
        // 正文 | 脚注 | 批注 | 文本框
        let body: &[&[u8]] = &[
            b"one\r",
            b"two\r",
            b"dot\r",
            b"plain\r",
            b"again\r",
            b"a\x07",
            b"\xCF\xF0\x07",
            b"\x07",
            b"Note\x02 said\x05 drawn\x08 pic\x01 sym( end\r",
            b"\r",
        ];
        let parts: [&[u8]; 3] = [b"\x02 foot\r", b"\x05 remark\r", b"in the box\r\r"];
        let mut text = body.concat();
        let main = text.len();
        text.extend(parts.concat());
        let [foot, said, boxed] = parts.map(<[u8]>::len);
        let mut m = Made::new(
            &text,
            [
                main as u32,
                foot as u32,
                0,
                0,
                said as u32,
                0,
                boxed as u32,
                0,
            ],
        );
        m.fonts(&[("Times New Roman", 0), ("Symbol", 2), ("Arial Cyr", 0)]);

        // 段落。
        let bullet = numbered(11, 0, &[0xB7], b"", 0, 1);
        let number = numbered(10, 2, b"(", b")", 3, 0);
        let cell = [24, 1];
        let mut row = vec![24, 1, 25, 1, 184, 108, 0];
        let table = [
            &[2, 0xD0, 0xFF, 0x60, 9, 0x40, 0x1F][..],
            // 左格四边单线，右格没有。
            &[0, 0, 9, 0, 9, 0, 9, 0, 9, 0],
            &[0; 10],
        ]
        .concat();
        row.push(190);
        row.extend((table.len() as u16 + 1).to_le_bytes());
        row.extend(&table);
        row.extend([191, 4, 0xE0, 0, 0, 0]);
        let mut paras = Vec::new();
        let mut at = 0;
        let props = [
            para(&number),
            para(&number),
            para(&bullet),
            para(&[5, 1]),
            para(&number),
            para(&cell),
            para(&cell),
            para(&row),
            para(&[39, 0x51, 0x08]),
            para(&[]),
        ];
        for (p, v) in body.iter().zip(props) {
            at += p.len();
            paras.push((at, v));
        }
        for p in parts {
            at += p.len();
            paras.push((at, para(&[])));
        }
        m.pages(13, &paras);

        // 文字：西里尔字母、脚注、批注、图形、图片、符号。
        let find = |c: &[u8]| text.windows(c.len()).position(|w| w == c).unwrap();
        let picture = m.d.len();
        let wmf = metafile(&[&[8, 0, 0xEC, 9, 0xF6, 4, 0, 0][..], &wmf()].concat()).unwrap();
        m.d.extend(wmf);
        let mut runs = Vec::new();
        for (at, len, v) in [
            (find(b"\xCF"), 2, vec![93, 2, 0, 85, 1]),
            (find(b"\x02"), 1, vec![117, 1, 104, 1]),
            (find(b"\x05"), 1, vec![117, 1]),
            (find(b"\x08"), 1, vec![117, 1]),
            (
                find(b"\x01"),
                1,
                [&[68, 4][..], &(picture as u32).to_le_bytes()].concat(),
            ),
            (find(b"("), 1, vec![74, 3, 1, 0, 0x61]),
            (main, 1, vec![117, 1, 104, 1]),
            (main + foot, 1, vec![117, 1]),
        ] {
            runs.push((at, Vec::new()));
            runs.push((at + len, v));
        }
        runs.push((text.len(), Vec::new()));
        m.pages(12, &runs);

        let at = |c: &[u8]| find(c) as u32;
        let main = main as u32;
        m.plc(2, &[at(b"\x02"), main], &[1, 0]);
        m.plc(3, &[0, foot as u32, foot as u32 + 1], &[]);
        let mut atrd = vec![2, b'J', b'D'];
        atrd.resize(20, 0);
        m.plc(4, &[at(b"\x05"), main], &atrd);
        m.plc(5, &[0, said as u32, said as u32 + 1], &[]);
        m.pair(36, b"\x08Jane Doe");
        m.plc(56, &[0, boxed as u32 - 1, boxed as u32], &[]);
        // 一节，横过来。
        let sep = [162, 2, 164, 0xE0, 0x3D, 165, 0xD0, 0x2F, 133];
        let from = m.d.len() as u32;
        m.d.extend([8, 0]);
        m.d.extend(&sep[..8]);
        m.plc(
            6,
            &[0, main],
            &[&[0, 0][..], &from.to_le_bytes(), &[0; 6]].concat(),
        );
        // 图形：一个文本框，一条带箭头的线。
        let from = m.d.len() as u32;
        let line = |v: &[u16]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let mut one = line(&[0, 0, 0x0202, 0x2000, 0]);
        one.extend(line(&[2, 12 + 28, 0, 0, 2880, 720]));
        one.extend(line(&[
            0x00FF, 0, 20, 0, 0xFFFF, 0xFF, 0xFF00, 0xFF, 1, 0, 0, 0, 1, 144,
        ]));
        one.extend(line(&[1, 12 + 26, 0, 1000, 1000, 500]));
        one.extend(line(&[
            1000,
            500,
            0,
            0,
            0,
            0,
            15,
            1,
            0,
            2 | 2 << 2 | 2 << 4,
            0,
            0,
            0,
        ]));
        one[2..4].copy_from_slice(&90u16.to_le_bytes());
        m.d.extend(one);
        m.plc(
            38,
            &[at(b"\x08"), main],
            &[&from.to_le_bytes()[..], &[1, 0]].concat(),
        );
        m
    }

    /// 一个画着对角线的 WMF。
    fn wmf() -> Vec<u8> {
        let words: &[u16] = &[
            1, 9, 0x300, 39, 0, 0, 5, 0, // 头
            5, 0, 0x20B, 0, 0, // 原点
            5, 0, 0x20C, 100, 200, // 大小
            7, 0, 0x41B, 90, 190, 10, 10, // 方框
            5, 0, 0x214, 0, 0, // 移到
            5, 0, 0x213, 100, 200, // 画线
            3, 0, 0,
        ];
        let mut v: Vec<u8> = words.iter().flat_map(|v| v.to_le_bytes()).collect();
        v.splice(16..16, [0, 0]);
        v
    }

    #[test]
    fn reads_everything() {
        let m = made();
        let pkg = convert(&m.d).unwrap();
        assert_eq!((pkg.lacks.len(), pkg.skipped), (0, 0), "{:?}", pkg.lacks);
        let doc = m.part("word/document.xml");
        // 编号：头两段一起数，隔开以后重新数。
        for (words, id) in [("one", 1), ("two", 1), ("dot", 2), ("again", 3)] {
            let p = doc.split("<p>").find(|p| p.contains(words)).unwrap();
            assert!(p.contains(&format!("<numId val=\"{id}\"/>")), "{p}");
        }
        let lists = m.part("word/numbering.xml");
        assert!(
            lists.contains("<start val=\"3\"/><numFmt val=\"lowerRoman\"/><lvlText val=\"(%1)\"/>"),
            "{lists}"
        );
        assert!(
            lists.contains("<numFmt val=\"bullet\"/><lvlText val=\"\u{F0B7}\"/>"),
            "{lists}"
        );
        // 表格。
        assert!(doc.contains("<tcW w=\"2448\" type=\"dxa\"/>"), "{doc}");
        assert!(doc.contains("<left val=\"single\" sz=\"6\" space=\"0\" color=\"auto\"/>"));
        assert!(doc.contains("<shd val=\"clear\" color=\"auto\" fill=\"FFFF00\"/>"));
        assert!(doc.contains(">Пр<"), "{doc}");
        // 记号和它们的内容。
        assert!(doc.contains("<footnoteReference id=\"1\"/>"));
        assert!(m.part("word/footnotes.xml").contains(" foot<"));
        assert!(doc.contains("<commentReference id=\"0\"/>"));
        let said = m.part("word/comments.xml");
        assert!(
            said.contains("author=\"Jane Doe\"") && said.contains(" remark<"),
            "{said}"
        );
        assert!(doc.contains("<sym font=\"Symbol\" char=\"F061\"/>"));
        // 图片和图形。
        assert!(
            doc.contains("<extent cx=\"914400\" cy=\"457200\"/>"),
            "{doc}"
        );
        assert!(pkg.names().any(|n| n.ends_with(".wmf")));
        assert!(
            doc.contains(">in the box<") && doc.contains("prst=\"line\""),
            "{doc}"
        );
        assert!(doc.contains("<pgSz w=\"15840\" h=\"12240\"/>"), "{doc}");
        assert!(doc.contains("<left val=\"thick\" sz=\"6\" space=\"1\" color=\"000000\"/>"));
    }

    #[test]
    fn follows_the_piece_table() {
        // 快速保存：两块文字掉了个儿，后一块补了加粗和居中。
        let mut m = Made::new(b"second\rfirst ", [13, 0, 0, 0, 0, 0, 0, 0]);
        m.d[0x0A] = 4;
        m.fonts(&[("Arial", 0)]);
        m.pages(12, &[(13, vec![])]);
        m.pages(13, &[(7, para(&[])), (13, para(&[]))]);
        let mut v = vec![1, 4, 0, 85, 1, 5, 1, 2];
        let list: Vec<u8> = [0u32, 6, 13]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        let pcd = |fc: usize, prm: u16| {
            [&[0, 0][..], &(fc as u32).to_le_bytes(), &prm.to_le_bytes()].concat()
        };
        v.extend((list.len() as u32 + 16).to_le_bytes());
        v.extend(list);
        v.extend(pcd(Made::TEXT + 7, 0));
        v.extend(pcd(Made::TEXT, 1));
        m.pair(33, &v);
        let doc = m.part("word/document.xml");
        assert!(doc.contains("<jc val=\"center\"/>"), "{doc}");
        assert!(
            doc.contains(">first </t></r><r><rPr><b/></rPr><t xml:space=\"preserve\">second<"),
            "{doc}"
        );
    }

    #[test]
    fn joins_double_bytes() {
        let mut m = Made::new(b"\xD6\xD0\xCE\xC4ab\r", [7, 0, 0, 0, 0, 0, 0, 0]);
        m.fonts(&[("\u{0}", 134)]);
        m.pages(12, &[(4, vec![85, 1]), (7, vec![])]);
        m.pages(13, &[(7, para(&[]))]);
        let old = read(&m.d, &|_| None).unwrap();
        assert_eq!(String::from_utf16_lossy(&old.text), "中文ab\r");
        assert_eq!((old.runs[0].to, old.paras[0].to), (2, 5));
        assert_eq!(u32_at(&old.main, 0x4C), Some(5));
    }

    #[test]
    fn numbers_headings_by_section() {
        // 两级的标题，设置写在这一节里。
        let mut olst = vec![0; 212];
        for (i, (a, b, prev)) in [(0, 1, 0), (0, 1, 4)].into_iter().enumerate() {
            olst[i * 16 + 1] = a;
            olst[i * 16 + 2] = b;
            olst[i * 16 + 3] = prev;
            olst[i * 16 + 10] = 1;
        }
        olst[148..150].copy_from_slice(b"..");
        let mut m = Made::new(b"A\rB\rC\r", [6, 0, 0, 0, 0, 0, 0, 0]);
        m.fonts(&[("Arial", 0)]);
        m.pages(12, &[(6, vec![])]);
        m.pages(
            13,
            &[
                (2, para(&[13, 1])),
                (4, para(&[13, 2])),
                (6, para(&[13, 1])),
            ],
        );
        let from = m.d.len() as u32;
        m.d.extend([214, 0, 133, 212]);
        m.d.extend(olst);
        m.plc(
            6,
            &[0, 6],
            &[&[0, 0][..], &from.to_le_bytes(), &[0; 6]].concat(),
        );
        let doc = m.part("word/document.xml");
        assert_eq!(doc.matches("<numId val=\"1\"/>").count(), 3, "{doc}");
        assert!(doc.contains("<ilvl val=\"1\"/>"));
        let lists = m.part("word/numbering.xml");
        assert!(lists.contains("<lvlText val=\"%1.%2.\"/>"), "{lists}");
    }

    #[test]
    fn older_ones_are_refused() {
        for b in [
            &[0x9B, 0xA5, 0x21, 0, 0, 0][..],
            &[0x31, 0xBE, 0, 0, 0, 0xAB],
        ] {
            assert!(sniff(b) && convert(b).is_err());
        }
        assert!(!sniff(b"plain text"));
    }

    /// 样本不在仓库里，指明了文件夹才查。
    #[test]
    fn samples() {
        let Some(dir) = std::env::var_os("ARIADNE_OLD_SAMPLES") else {
            return;
        };
        let read = |n: &str| std::fs::read(std::path::Path::new(&dir).join(n)).unwrap();
        let words = |n: &str| {
            let pkg = super::super::convert(&read(n)).unwrap();
            assert_eq!(
                (pkg.lacks.len(), pkg.skipped),
                (0, 0),
                "{n} {:?}",
                pkg.lacks
            );
            let doc = pkg.xml("word/document.xml").unwrap();
            let mut all = Vec::new();
            doc.find_all("p", &mut all);
            all.iter().map(|p| p.words()).collect::<Vec<_>>()
        };
        assert_eq!(
            words("document/Word6.doc"),
            ["The quick brown fox jumps over the lazy dog"]
        );
        let v = words("document/Word95.doc");
        assert_eq!((v.len(), v[2].as_str()), (7, "Paragraph 2"));
        assert_eq!(
            v[4],
            "Paragraph 3. Has some RED text and some BLUE BOLD text in it."
        );
        let v = words("document/Word6_sections2.doc");
        // 整个文件 57 段，正文占 43 段，其余是页眉页脚。
        assert_eq!(v.len(), 43);
        assert_eq!(
            (v[0].as_str(), v[1].as_str()),
            ("", "STATEMENT  OF  INSOLVENCY  PRACTICE  10  (SCOTLAND)")
        );
        let v = words("document/word2.doc");
        assert!(v[0].contains("Member of 3GPP (ARIB)"));
        assert!(v.iter().any(|p| p.contains("Frédéric Bonneau")));
    }
}
