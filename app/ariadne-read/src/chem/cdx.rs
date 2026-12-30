//! 二进制的 CDX 换成和 CDXML 一样的树：标号换成名字，数值换成同样的写法。
//!
//! 标号和数值的意思取自 CambridgeSoft 公开的格式说明。

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::office::xml::{El, Node};

const HEAD: usize = 28;
const DEEPEST: usize = 64;
/// 最多多少个对象；再多就是坏了。
const MOST: usize = 2_000_000;

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"VjCD0100")
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    count: usize,
    /// 字体编号对应的编码：老的文字照它解。
    coding: HashMap<u16, u16>,
}

fn u2(b: &[u8], at: usize) -> Option<u16> {
    let b = b.get(at..at + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn i4(b: &[u8], at: usize) -> Option<i32> {
    let b = b.get(at..at + 4)?;
    Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// 一个整数，几个字节的都有。
fn whole(b: &[u8]) -> i64 {
    match *b {
        [a] => i64::from(a.cast_signed()),
        [a, b] => i64::from(i16::from_le_bytes([a, b])),
        [a, b, c, d, ..] => i64::from(i32::from_le_bytes([a, b, c, d])),
        _ => 0,
    }
}

/// 65536 分之一。
fn part(b: &[u8], at: usize) -> f64 {
    f64::from(i4(b, at).unwrap_or(0)) / 65536.0
}

/// 字号：二十分之一磅；有的直接写磅。
fn points(v: i64) -> String {
    let v = v as f64;
    if v < 40.0 { v } else { v / 20.0 }.to_string()
}

fn object(tag: u16) -> &'static str {
    match tag {
        0x8000 => "CDXML",
        0x8001 => "page",
        0x8002 => "group",
        0x8003 => "fragment",
        0x8004 => "n",
        0x8005 => "b",
        0x8006 => "t",
        0x8007 => "graphic",
        0x8008 => "curve",
        0x8009 => "embeddedobject",
        0x800A => "altgroup",
        0x800D => "scheme",
        0x800E => "step",
        0x8010 => "spectrum",
        0x8011 => "objecttag",
        0x8016 => "table",
        0x8017 => "bracketedgroup",
        0x801A => "border",
        0x801D => "tlcplate",
        0x801E => "tlclane",
        0x801F => "tlcspot",
        0x8020 => "chemicalproperty",
        0x8021 => "arrow",
        0x8022 => "stoichiometrygrid",
        0x8025 => "bioshape",
        0x8026 => "plasmidmap",
        0x802C => "gepplate",
        _ => "unknown",
    }
}

/// 几位各有意思的，写成用空格隔开的名字；`none` 是一位都没有。
fn bits(v: i64, none: &str, names: &[&str]) -> String {
    let all: Vec<&str> = names
        .iter()
        .enumerate()
        .filter(|(i, _)| v >> i & 1 == 1)
        .map(|(_, n)| *n)
        .collect();
    if all.is_empty() {
        none.to_owned()
    } else {
        all.join(" ")
    }
}

fn pick(v: i64, names: &[&str]) -> String {
    let own = usize::try_from(v).ok().and_then(|i| names.get(i));
    own.map_or_else(|| v.to_string(), |n| (*n).to_owned())
}

const HEADS: &[&str] = &["Unspecified", "None", "Full", "HalfLeft", "HalfRight"];
const DISPLAY: &[&str] = &[
    "Solid",
    "Dash",
    "Hash",
    "WedgedHashBegin",
    "WedgedHashEnd",
    "Bold",
    "WedgeBegin",
    "WedgeEnd",
    "Wavy",
    "HollowWedgeBegin",
    "HollowWedgeEnd",
    "WavyWedgeBegin",
    "WavyWedgeEnd",
    "Dot",
    "DashDot",
];
const JUSTIFY: &[&str] = &[
    "Left",
    "Center",
    "Full",
    "Above",
    "Below",
    "Auto",
    "BestInitial",
];
const ORBITALS: &[&str] = &[
    "s",
    "oval",
    "lobe",
    "p",
    "hybridPlus",
    "hybridMinus",
    "dz2Plus",
    "dz2Minus",
    "dxy",
];

fn justify(v: i64) -> String {
    if v == -1 {
        "Right".to_owned()
    } else {
        pick(v, JUSTIFY)
    }
}

/// 键级：一位一种，写成 CDXML 里的数。
fn order(v: i64) -> &'static str {
    match v {
        0x0002 => "2",
        0x0004 => "3",
        0x0008 => "4",
        0x0010 => "5",
        0x0020 => "6",
        0x0040 => "0.5",
        0x0080 => "1.5",
        0x0100 => "2.5",
        0x0200 => "3.5",
        0x1000 => "dative",
        0x2000 => "ionic",
        0x4000 => "hydrogen",
        -0x8000 => "threecenter",
        _ => "1",
    }
}

/// 一项性质的名字和值；`None` 是用不着的。
fn property(tag: u16, b: &[u8]) -> Option<(&'static str, String)> {
    let n = || whole(b);
    let small = || n().to_string();
    // 不带符号的两个字节。
    let plain = || u2(b, 0).map_or(0, i64::from).to_string();
    let point = |at: usize| format!("{} {}", part(b, at + 4), part(b, at));
    let point3 = || format!("{} {} {}", part(b, 8), part(b, 4), part(b, 0));
    let length = || part(b, 0).to_string();
    let yes = || {
        let on = b.is_empty() || b[0] != 0;
        if on { "yes" } else { "no" }.to_owned()
    };
    Some(match tag {
        0x000A => ("Z", small()),
        0x0011 => ("Visible", yes()),
        0x0012 => ("SupersededBy", small()),
        0x0200 => ("p", point(0)),
        0x0202 => ("extent", point(0)),
        0x0204 => ("BoundingBox", format!("{} {}", point(0), point(8))),
        0x0205 => ("RotationAngle", small()),
        0x0206 => ("BoundsInParent", format!("{} {}", point(0), point(8))),
        0x0207 => ("Head3D", point3()),
        0x0208 => ("Tail3D", point3()),
        0x0209 => ("TopLeft", point(0)),
        0x020A => ("TopRight", point(0)),
        0x020B => ("BottomRight", point(0)),
        0x020C => ("BottomLeft", point(0)),
        0x020D => ("Center3D", point3()),
        0x020E => ("MajorAxisEnd3D", point3()),
        0x020F => ("MinorAxisEnd3D", point3()),
        0x0301 => ("color", plain()),
        0x0302 => ("bgcolor", plain()),
        0x0400 => (
            "NodeType",
            pick(
                n(),
                &[
                    "Unspecified",
                    "Element",
                    "ElementList",
                    "ElementListNickname",
                    "Nickname",
                    "Fragment",
                    "Formula",
                    "GenericNickname",
                    "AnonymousAlternativeGroup",
                    "NamedAlternativeGroup",
                    "MultiAttachment",
                    "VariableAttachment",
                    "ExternalConnectionPoint",
                    "LinkNode",
                    "Monomer",
                ],
            ),
        ),
        0x0402 => ("Element", small()),
        0x0421 => ("Charge", small()),
        0x042B => ("NumHydrogens", plain()),
        0x0440 => (
            "ExternalConnectionType",
            pick(
                n(),
                &["Unspecified", "Diamond", "Star", "PolymerBead", "Wavy"],
            ),
        ),
        0x0600 => ("Order", order(n()).to_owned()),
        0x0601 => ("Display", pick(n(), DISPLAY)),
        0x0602 => ("Display2", pick(n(), DISPLAY)),
        0x0603 => (
            "DoublePosition",
            pick(n() & 0xFF, &["Center", "Right", "Left"]),
        ),
        0x0604 => ("B", small()),
        0x0605 => ("E", small()),
        0x060E => (
            "CrossingBonds",
            b.chunks_exact(4)
                .map(|c| whole(c).to_string())
                .collect::<Vec<_>>()
                .join(" "),
        ),
        0x0701 => ("Justification", justify(n())),
        0x0702 => ("LineHeight", plain()),
        0x0705 => ("LabelAlignment", justify(n())),
        0x0706 => ("LabelLineHeight", plain()),
        0x0707 => ("CaptionLineHeight", plain()),
        // 千分之几；有的写的是百分之几。
        0x0804 => {
            let v = n() as f64;
            (
                "BondSpacing",
                if v < 60.0 { v } else { v / 10.0 }.to_string(),
            )
        }
        0x0805 => ("BondLength", length()),
        0x0806 => ("BoldWidth", length()),
        0x0807 => ("LineWidth", length()),
        0x0808 => ("MarginWidth", length()),
        0x0809 => ("HashSpacing", length()),
        0x080C => ("CaptionJustification", justify(n())),
        0x081C => ("LabelSize", points(n())),
        0x0822 => ("BondSpacingAbs", length()),
        0x0823 => ("LabelJustification", justify(n())),
        0x082F => ("BondSpacingType", pick(n(), &["relative", "absolute"])),
        0x0A00 => (
            "GraphicType",
            pick(
                n(),
                &[
                    "Undefined",
                    "Line",
                    "Arc",
                    "Rectangle",
                    "Oval",
                    "Orbital",
                    "Bracket",
                    "Symbol",
                ],
            ),
        ),
        0x0A01 => ("LineType", bits(n(), "Solid", &["Dashed", "Bold", "Wavy"])),
        0x0A02 => (
            "ArrowType",
            bits(
                n(),
                "NoHead",
                &[
                    "HalfHead",
                    "FullHead",
                    "Resonance",
                    "Equilibrium",
                    "Hollow",
                    "RetroSynthetic",
                    "NoGo",
                    "Dipole",
                ],
            ),
        ),
        0x0A03 => (
            "RectangleType",
            bits(
                n(),
                "Plain",
                &["RoundEdge", "Shadow", "Shaded", "Filled", "Dashed", "Bold"],
            ),
        ),
        0x0A04 => (
            "OvalType",
            bits(
                n(),
                "Plain",
                &["Circle", "Shaded", "Filled", "Dashed", "Bold", "Shadowed"],
            ),
        ),
        0x0A05 => {
            let mut name = pick(n() & 0xFF, ORBITALS);
            name.push_str(match n() >> 8 {
                1 => "Shaded",
                2 => "Filled",
                _ => "",
            });
            ("OrbitalType", name)
        }
        0x0A06 => (
            "BracketType",
            pick(
                n(),
                &[
                    "RoundPair",
                    "SquarePair",
                    "CurlyPair",
                    "Square",
                    "Curly",
                    "Round",
                    "SquareR",
                    "CurlyR",
                    "RoundR",
                ],
            ),
        ),
        0x0A07 => (
            "SymbolType",
            pick(
                n(),
                &[
                    "LonePair",
                    "Electron",
                    "RadicalCation",
                    "RadicalAnion",
                    "CirclePlus",
                    "CircleMinus",
                    "Dagger",
                    "DoubleDagger",
                    "Plus",
                    "Minus",
                    "Racemic",
                    "Absolute",
                    "Relative",
                    "LonePairBar",
                ],
            ),
        ),
        0x0A08 => ("CurveType", small()),
        0x0A20 => ("HeadSize", plain()),
        0x0A21 => ("AngularSize", (n() as f64 / 10.0).to_string()),
        0x0A22 => ("LipSize", plain()),
        0x0A23 => {
            // 先是几个点，再是每个点。
            let all = b.get(2..)?.chunks_exact(8);
            let mut out = String::new();
            for p in all {
                let _ = write!(out, "{} {} ", part(p, 4), part(p, 0));
            }
            ("CurvePoints", out)
        }
        0x0A2F => (
            "ArrowheadType",
            pick(n(), &["Unspecified", "Solid", "Hollow", "Angle"]),
        ),
        0x0A30 => ("ArrowheadCenterSize", plain()),
        0x0A31 => ("ArrowheadWidth", plain()),
        0x0A33 => ("ArrowShaftSpacing", plain()),
        0x0A34 => ("ArrowEquilibriumRatio", plain()),
        0x0A35 => ("ArrowheadHead", pick(n(), HEADS)),
        0x0A36 => ("ArrowheadTail", pick(n(), HEADS)),
        0x0A37 => (
            "FillType",
            bits(
                n(),
                "Unspecified",
                &["None", "Solid", "Shaded", "Gradient", "Pattern"],
            ),
        ),
        0x0A39 => ("Closed", yes()),
        0x0A3A => ("Dipole", yes()),
        0x0A3B => ("NoGo", pick(n(), &["Unspecified", "None", "Cross", "Hash"])),
        0x0A3C => ("CornerRadius", plain()),
        0x0AA0 => ("OriginFraction", double(b)),
        0x0AA1 => ("SolventFrontFraction", double(b)),
        0x0AA2 => ("ShowOrigin", yes()),
        0x0AA3 => ("ShowSolventFront", yes()),
        0x0AA4 => ("ShowBorders", yes()),
        0x0AB0 => ("Rf", double(b)),
        0x0B00 => ("TextFrame", format!("{} {}", point(0), point(8))),
        0x0B01 => ("GroupFrame", format!("{} {}", point(0), point(8))),
        _ => return None,
    })
}

fn double(b: &[u8]) -> String {
    let b = b.get(..8).and_then(|b| b.try_into().ok());
    b.map_or(0.0, f64::from_le_bytes).to_string()
}

/// 压缩过的图片：外面可能还有一层 BASE64。
fn picture(tag: u16, b: &[u8]) -> Option<(&'static str, String)> {
    let name = match tag {
        0x0A63 => "WindowsMetafile",
        0x0A65 => "EnhancedMetafile",
        0x0A67 => "CompressedWindowsMetafile",
        0x0A69 => "CompressedEnhancedMetafile",
        0x0A6E => "GIF",
        0x0A6F => "TIFF",
        0x0A70 => "PNG",
        0x0A71 => "JPEG",
        0x0A72 => "BMP",
        _ => return None,
    };
    let mut hex = String::with_capacity(b.len() * 2);
    for b in b {
        let _ = write!(hex, "{b:02x}");
    }
    Some((name, hex))
}

fn made(name: &str) -> Node {
    Node {
        name: name.into(),
        ..Node::default()
    }
}

fn put(n: &mut Node, name: &str, value: impl Into<String>) {
    let value: String = value.into();
    n.attrs.push((name.into(), value.into()));
}

impl Reader<'_> {
    /// 一段文字：几种样子各从第几个字节起，后面是字。
    fn text(&self, b: &[u8], unicode: bool, out: &mut Vec<El>) -> Option<()> {
        let runs = usize::from(u2(b, 0)?);
        let body = b.get(2 + runs * 10..)?;
        let mut all = Vec::with_capacity(runs.max(1));
        for i in 0..runs {
            let at = 2 + i * 10;
            let v: [u16; 5] = std::array::from_fn(|k| u2(b, at + k * 2).unwrap_or(0));
            all.push(v);
        }
        if runs == 0 {
            all.push([0; 5]);
        }
        for (i, v) in all.iter().enumerate() {
            let from = usize::from(v[0]).min(body.len());
            let to = all.get(i + 1).map_or(body.len(), |n| usize::from(n[0]));
            let own = body.get(from..to.min(body.len())).unwrap_or_default();
            let text = if unicode {
                String::from_utf8_lossy(own).into_owned()
            } else {
                let page = self.coding.get(&v[1]).copied().unwrap_or(1252);
                let page = crate::office::old::codepage(page);
                page.decode_without_bom_handling(own).0.into_owned()
            };
            let mut s = made("s");
            s.text = text.replace("\r\n", "\n").replace('\r', "\n");
            if runs > 0 {
                put(&mut s, "font", v[1].to_string());
                put(&mut s, "face", v[2].to_string());
                put(&mut s, "size", points(i64::from(v[3])));
                put(&mut s, "color", v[4].to_string());
            }
            out.push(El::new(s));
        }
        Some(())
    }

    fn fonts(&mut self, b: &[u8]) -> Node {
        let mut table = made("fonttable");
        let mut at = 4;
        for _ in 0..u2(b, 2).unwrap_or(0) {
            let (Some(id), Some(set), Some(n)) = (u2(b, at), u2(b, at + 2), u2(b, at + 4)) else {
                break;
            };
            at += 6;
            let name = b.get(at..at + usize::from(n)).unwrap_or_default();
            at += usize::from(n);
            self.coding.insert(id, set);
            let mut f = made("font");
            put(&mut f, "id", id.to_string());
            put(&mut f, "name", String::from_utf8_lossy(name));
            table.kids.push(El::new(f));
        }
        table
    }

    /// 一个对象，读到它的结尾。文件断了的，有多少算多少。
    fn object(&mut self, deep: usize) -> Option<Node> {
        let tag = u2(self.b, self.at)?;
        let id = i4(self.b, self.at + 2)?;
        self.at += 6;
        self.count += 1;
        if deep > DEEPEST || self.count > MOST {
            return None;
        }
        let mut n = made(object(tag));
        put(&mut n, "id", id.to_string());
        Some(self.inside(n, deep))
    }

    /// 一个对象的属性和里面的对象，直到它结束。
    fn inside(&mut self, mut n: Node, deep: usize) -> Node {
        let mut old = Vec::new();
        let mut new = Vec::new();
        while let Some(tag) = u2(self.b, self.at) {
            if tag == 0 {
                self.at += 2;
                break;
            }
            if tag & 0x8000 != 0 {
                let Some(k) = self.object(deep + 1) else {
                    break;
                };
                n.kids.push(El::new(k));
                continue;
            }
            let Some(size) = u2(self.b, self.at + 2) else {
                break;
            };
            self.at += 4;
            let mut size = usize::from(size);
            if size == 0xFFFF {
                let long = i4(self.b, self.at).and_then(|n| usize::try_from(n).ok());
                let Some(long) = long else { break };
                size = long;
                self.at += 4;
            }
            let Some(b) = self
                .at
                .checked_add(size)
                .and_then(|e| self.b.get(self.at..e))
            else {
                self.at = self.b.len();
                break;
            };
            self.at += size;
            match tag {
                0x0100 => {
                    let t = self.fonts(b);
                    n.kids.push(El::new(t));
                }
                0x0300 => {
                    let mut t = made("colortable");
                    for c in b.get(2..).unwrap_or_default().chunks_exact(6) {
                        let mut one = made("color");
                        for (i, name) in ["r", "g", "b"].into_iter().enumerate() {
                            let v = f64::from(u2(c, i * 2).unwrap_or(0)) / 65535.0;
                            put(&mut one, name, v.to_string());
                        }
                        t.kids.push(El::new(one));
                    }
                    n.kids.push(El::new(t));
                }
                0x0700 => {
                    self.text(b, false, &mut old);
                }
                0x0709 => {
                    self.text(b, true, &mut new);
                }
                // 标签默认的样子：字体、样式、大小、颜色。
                0x080A | 0x080B => {
                    let v = |i: usize| u2(b, i * 2).unwrap_or(0);
                    let names = if tag == 0x080A {
                        ["LabelFont", "LabelFace", "LabelSize"]
                    } else {
                        ["CaptionFont", "CaptionFace", "CaptionSize"]
                    };
                    put(&mut n, names[0], v(0).to_string());
                    put(&mut n, names[1], v(1).to_string());
                    put(&mut n, names[2], points(i64::from(v(2))));
                }
                _ => {
                    if let Some((k, v)) = property(tag, b).or_else(|| picture(tag, b)) {
                        put(&mut n, k, v);
                    }
                }
            }
        }
        n.kids.extend(if new.is_empty() { old } else { new });
        n
    }
}

pub fn read(b: &[u8]) -> Option<El> {
    let mut r = Reader {
        b,
        at: HEAD,
        count: 0,
        coding: HashMap::new(),
    };
    // 有的文件最外面没有文档这一层，直接就是它的内容。
    if u2(b, HEAD)? == 0x8000 {
        return r.object(0).map(El::new);
    }
    // 有的开头短六个字节，这里已经是文档的属性了。
    let mut root = made("CDXML");
    if u2(b, HEAD)? & 0x8000 == 0 {
        root = r.inside(root, 0);
    }
    while u2(b, r.at).is_some_and(|t| t & 0x8000 != 0) {
        let Some(k) = r.object(1) else { break };
        root.kids.push(El::new(k));
    }
    (!root.kids.is_empty()).then(|| El::new(root))
}
