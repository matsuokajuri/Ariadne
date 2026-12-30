//! 统计软件的数据：照各自的写法造几份小的，读出来对一对。

use specular_core::Source;

use super::*;
use crate::office::records::{Datum, Made, Records, dta, rdata, sas as table, sav as spss};

type Open = fn(&Arc<Source>, String) -> Made;

type Sheets = Vec<(String, Box<dyn Records>)>;

fn opened(name: &str, b: Vec<u8>, open: Open) -> (String, Sheets) {
    let source = Arc::new(Source::from_vec(name, b));
    let (what, sheets, torn) = open(&source, "a".into()).unwrap();
    assert!(torn.is_empty(), "{torn:?}");
    (what, sheets)
}

fn rows(r: &dyn Records) -> Vec<Vec<String>> {
    let all = r.read(0, 1000, 0..r.heads().len(), true);
    let text = |r: Vec<Datum>| r.into_iter().map(|d| d.text).collect();
    all.into_iter().map(text).collect()
}

fn padded(s: &str, n: usize) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.resize(n, b' ');
    b
}

fn zeroed(s: &str, n: usize) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.resize(n, 0);
    b
}

// ---- SPSS ----

/// 性别（1 男、2 女）、日期、名字（10 个字节，占两段）；`way` 是压缩的办法。
fn sav(way: u32) -> Vec<u8> {
    let i = |v: i32| v.to_le_bytes();
    let mut b = if way == 2 { b"$FL3" } else { b"$FL2" }.to_vec();
    b.extend(padded("@(#) SPSS DATA FILE", 60));
    b.extend(i(2));
    b.extend(i(4));
    b.extend(way.to_le_bytes());
    b.extend(i(0));
    b.extend(i(3));
    b.extend(100f64.to_le_bytes());
    b.extend(padded("01 Jan 2610:00:00", 17));
    b.extend(padded("调查", 64));
    b.extend([0; 3]);
    let mut field = |wide: i32, label: &str, lost: Option<f64>, print: i32, name: &str| {
        for v in [
            2,
            wide,
            i32::from(!label.is_empty()),
            i32::from(lost.is_some()),
            print,
            print,
        ] {
            b.extend(i(v));
        }
        b.extend(padded(name, 8));
        if !label.is_empty() {
            b.extend(i(label.len() as i32));
            b.extend(zeroed(label, label.len().next_multiple_of(4)));
        }
        b.extend(lost.iter().flat_map(|v| v.to_le_bytes()));
    };
    field(0, "您的性别", Some(9.0), 5 << 16 | 1 << 8, "SEX");
    field(0, "", None, 20 << 16 | 11 << 8, "WHEN");
    field(10, "", None, 1 << 16 | 10 << 8, "NAME");
    field(-1, "", None, 0, "");
    b.extend(i(3));
    b.extend(i(2));
    for (v, l) in [(1.0f64, "男"), (2.0, "女")] {
        b.extend(v.to_le_bytes());
        b.push(l.len() as u8);
        b.extend(padded(l, 7));
    }
    for v in [4, 1, 1] {
        b.extend(i(v));
    }
    let mut extra = |kind: i32, size: i32, body: &[u8]| {
        for v in [7, kind, size, body.len() as i32 / size] {
            b.extend(i(v));
        }
        b.extend(body);
    };
    extra(13, 1, "SEX=Gender\tNAME=姓名".as_bytes());
    extra(20, 1, b"UTF-8");
    b.extend(i(999));
    b.extend(i(0));
    let day = 13_654_224_000f64.to_le_bytes();
    let gone = (-f64::MAX).to_le_bytes();
    let data = match way {
        0 => {
            let mut d = Vec::new();
            for (sex, when, name) in [
                (1.0f64, day, "张三"),
                (2.0, gone, "Li Si Wang"),
                (9.0, day, ""),
            ] {
                d.extend(sex.to_le_bytes());
                d.extend(when);
                d.extend(padded(name, 16));
            }
            d
        }
        _ => {
            // 1、原样、原样、空格｜2、没有、原样、原样｜9 …
            let mut d = vec![101, 253, 253, 254, 102, 255, 253, 253];
            d.extend(day);
            d.extend(padded("张三", 8));
            d.extend(padded("Li Si Wang", 16));
            d.extend([109, 253, 254, 254, 252, 0, 0, 0]);
            d.extend(day);
            d
        }
    };
    if way < 2 {
        b.extend(data);
        return b;
    }
    // 切成两块压缩。
    let start = b.len() as u64;
    let halves = [&data[..12], &data[12..]].map(|p| {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(p).unwrap();
        (p.len(), z.finish().unwrap())
    });
    let tail = start + 24 + (halves[0].1.len() + halves[1].1.len()) as u64;
    for v in [start, tail, 24 + 48] {
        b.extend(v.to_le_bytes());
    }
    let (mut from, mut at) = (start, start + 24);
    let mut index = Vec::new();
    for (n, z) in &halves {
        index.extend(from.to_le_bytes());
        index.extend(at.to_le_bytes());
        index.extend((*n as u32).to_le_bytes());
        index.extend((z.len() as u32).to_le_bytes());
        from += *n as u64;
        at += z.len() as u64;
        b.extend(z);
    }
    b.extend((-100i64).to_le_bytes());
    b.extend(0u64.to_le_bytes());
    b.extend(12u32.to_le_bytes());
    b.extend(2u32.to_le_bytes());
    b.extend(index);
    b
}

#[test]
fn spss_in_every_packing() {
    for way in 0..3 {
        let (what, sheets) = opened("a.sav", sav(way), spss::open);
        assert!(
            what.contains("3 行 × 3 列") && what.contains("调查"),
            "{what}"
        );
        let names: Vec<&str> = sheets.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(names, ["a", "原始值", "变量"]);
        assert_eq!(sheets[0].1.heads(), ["Gender", "WHEN", "姓名"]);
        assert_eq!(
            rows(&*sheets[0].1),
            [
                ["男", "2015-06-21", "张三"],
                ["女", ".", "Li Si Wang"],
                ["9", "2015-06-21", ""]
            ],
            "{way}"
        );
        assert_eq!(rows(&*sheets[1].1)[0][0], "1");
        // 从中间读起也一样。
        assert_eq!(sheets[0].1.read(1, 1, 2..3, false)[0][0].text, "Li Si Wang");
        let about = rows(&*sheets[2].1);
        assert_eq!(about[0][..3], ["Gender", "您的性别", "数字"]);
        assert!(
            about[0].contains(&"1 = 男; 2 = 女".to_owned()) && about[0].contains(&"9".to_owned())
        );
        assert!(about[1].contains(&"DATE11".to_owned()), "{about:?}");
    }
}

/// 三十进制写的一份：数字、分数、负数、缺失，和文字。
#[test]
fn spss_portable() {
    let mut head = vec![b'0'; 200];
    let mut table = vec![b'0'; 256];
    let codes = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz .<(+|&[]!$*);^-/|,%_>?`:#@'=\"";
    table[64..64 + codes.len()].copy_from_slice(codes);
    head.extend(table);
    let mut body = String::from("SPSSPORTA8/202601016/10000042/5B/70/3/AGE5/8/2/5/8/2/C7/How old");
    body.push_str("74/4/NAME1/4/0/1/4/0/D1/3/AGE1/K/6/twentyF");
    body.push_str("K/3/Ann1.F/3/Bob-3/0/*.4/Carl");
    body.push_str(&"Z".repeat(90));
    head.extend(body.bytes());
    let lines: Vec<&[u8]> = head.chunks(80).collect();
    let b = lines.join(&b"\r\n"[..]);
    assert!(spss::is_por(&b));
    let (what, sheets) = opened("a.por", b, spss::open_por);
    assert!(what.contains("4 行 × 2 列"), "{what}");
    assert_eq!(
        rows(&*sheets[0].1),
        [
            ["twenty", "Ann"],
            ["1.50", "Bob"],
            ["-3.00", ""],
            [".", "Carl"]
        ]
    );
}

// ---- Stata ----

/// 第 114 版：一个字节的编码、日期、字。
fn dta_old() -> Vec<u8> {
    let mut b = vec![114, 2, 1, 0];
    b.extend(3u16.to_le_bytes());
    b.extend(3u32.to_le_bytes());
    b.extend(zeroed("Old data", 81));
    b.extend(zeroed("01 Jan 2026 10:00", 18));
    b.extend([251, 253, 6]);
    for n in ["sex", "born", "name"] {
        b.extend(zeroed(n, 33));
    }
    b.extend([0; 8]);
    for f in ["%8.0g", "%td", "%6s"] {
        b.extend(zeroed(f, 49));
    }
    for l in ["sexes", "", ""] {
        b.extend(zeroed(l, 33));
    }
    for l in ["Sex", "", "Name"] {
        b.extend(zeroed(l, 81));
    }
    b.extend([0; 5]);
    for (s, d, n) in [
        (1u8, 20_000i32, "Ann"),
        (2, 2_147_483_621, "M\u{fc}"),
        (102, 0, ""),
    ] {
        b.push(s);
        b.extend(d.to_le_bytes());
        let mut n: Vec<u8> = n.chars().map(|c| c as u8).collect();
        n.resize(6, 0);
        b.extend(n);
    }
    let text = b"male\0female\0";
    b.extend((8 + 16 + text.len() as u32).to_le_bytes());
    b.extend(zeroed("sexes", 36));
    for v in [2, text.len() as u32, 0, 5, 1, 2] {
        b.extend(v.to_le_bytes());
    }
    b.extend(text);
    b
}

/// 第 118 版：两种小数、长文字。
fn dta_new() -> Vec<u8> {
    let mut b = b"<stata_dta><header><release>118</release><byteorder>LSF</byteorder><K>".to_vec();
    b.extend(3u16.to_le_bytes());
    b.extend(b"</K><N>");
    b.extend(2u64.to_le_bytes());
    b.extend(b"</N><label>");
    b.extend(6u16.to_le_bytes());
    b.extend("中文".as_bytes());
    b.extend(b"</label><timestamp>\0</timestamp></header>");
    let map = b.len() + 5;
    b.extend(b"<map>");
    b.extend([0; 112]);
    b.extend(b"</map>");
    let mut at = vec![0, map as u64 - 5];
    let mut part = |b: &mut Vec<u8>, tag: &str, body: Vec<u8>| {
        at.push(b.len() as u64);
        b.extend(format!("<{tag}>").bytes());
        b.extend(body);
        b.extend(format!("</{tag}>").bytes());
    };
    let words = |all: [&str; 3], n| all.iter().flat_map(|s| zeroed(s, n)).collect::<Vec<u8>>();
    let kinds = [65_527u16, 65_526, 32_768];
    part(
        &mut b,
        "variable_types",
        kinds.iter().flat_map(|k| k.to_le_bytes()).collect(),
    );
    part(&mut b, "varnames", words(["价格", "t", "note"], 129));
    part(&mut b, "sortlist", vec![0; 8]);
    part(&mut b, "formats", words(["%9.0g", "%tc", "%9s"], 57));
    part(&mut b, "value_label_names", words(["", "", ""], 129));
    part(&mut b, "variable_labels", words(["", "", ""], 321));
    part(&mut b, "characteristics", Vec::new());
    let mut data = Vec::new();
    for (f, d, o) in [
        (0.1f32.to_bits(), 1000f64.to_bits(), 1u8),
        (0x7F00_0800, 0x7FE0_0000_0000_0000, 0),
    ] {
        data.extend(f.to_le_bytes());
        data.extend(d.to_le_bytes());
        data.extend([3 * o, 0, o, 0, 0, 0, 0, 0]);
    }
    part(&mut b, "data", data);
    let mut long = b"GSO".to_vec();
    long.extend(3u32.to_le_bytes());
    long.extend(1u64.to_le_bytes());
    long.push(130);
    long.extend(7u32.to_le_bytes());
    long.extend("长文\0".as_bytes());
    part(&mut b, "strls", long);
    part(&mut b, "value_labels", Vec::new());
    b.extend(b"</stata_dta>");
    at.resize(14, b.len() as u64);
    for (i, v) in at.iter().enumerate() {
        b[map + i * 8..map + i * 8 + 8].copy_from_slice(&v.to_le_bytes());
    }
    b
}

#[test]
fn stata_old_and_new() {
    let b = dta_old();
    assert!(dta::is_dta(&b));
    let (what, sheets) = opened("a.dta", b, dta::open);
    assert!(
        what.contains("3 行 × 3 列") && what.contains("Old data"),
        "{what}"
    );
    assert_eq!(
        rows(&*sheets[0].1),
        [
            ["male", "2014-10-04", "Ann"],
            ["female", ".", "Mü"],
            [".a", "1960-01-01", ""]
        ]
    );
    // Stata 13 有时把变量说明的位置写成 0。
    let mut zero = dta_new();
    let map = memchr::memmem::find(&zero, b"<map>").unwrap() + 5;
    zero[map + 7 * 8..map + 8 * 8].fill(0);
    for b in [dta_new(), zero] {
        let (what, sheets) = opened("a.dta", b, dta::open);
        assert!(what.contains("中文"), "{what}");
        assert_eq!(sheets[0].1.heads()[0], "价格");
        assert_eq!(
            rows(&*sheets[0].1),
            [["0.1", "1960-01-01 00:00:01", "长文"], [".a", ".", ""]]
        );
    }
}

// ---- SAS ----

/// 一页说明、一页数据的一份；`packed` 时数据一行行压缩着，和说明放在一起。
fn sas(packed: bool) -> Vec<u8> {
    const PAGE: usize = 1024;
    let mut b = zeroed("", 1024);
    b[12..32].copy_from_slice(
        b"\xC2\xEA\x81\x60\xB3\x14\x11\xCF\xBD\x92\x08\0\x09\xC7\x31\x8C\x18\x1F\x10\x11",
    );
    b[37] = 1;
    b[70] = 20;
    b[196..200].copy_from_slice(&1024u32.to_le_bytes());
    b[200..204].copy_from_slice(&(PAGE as u32).to_le_bytes());
    let put = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let half = |b: &mut [u8], at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let sign = |n: usize, v: u32| {
        let mut b = vec![0u8; n];
        b[..4].copy_from_slice(&v.to_le_bytes());
        b
    };
    let row = 16;
    let mut size = sign(480, 0xF7F7_F7F7);
    put(&mut size, 20, row);
    put(&mut size, 24, 2);
    let mut count = sign(12, 0xF6F6_F6F6);
    put(&mut count, 4, 2);
    let words = "xxxxxxxxxxxxSASYZCRLwhenname出生DATE";
    let words = if packed {
        words.into()
    } else {
        words.replace("SASY", "    ")
    };
    let mut text = sign(4, 0xFFFF_FFFD);
    text.extend((words.len() as u16).to_le_bytes());
    text.extend(words.bytes().skip(2));
    text.extend([0; 8]);
    let mut names = sign(4 + 8 + 16 + 8, 0xFFFF_FFFF);
    for (i, (at, n)) in [(20u16, 4u16), (24, 4)].into_iter().enumerate() {
        half(&mut names, 4 + 8 * (i + 1) + 2, at);
        half(&mut names, 4 + 8 * (i + 1) + 4, n);
    }
    let mut places = sign(4 + 8 + 24 + 8, 0xFFFF_FFFC);
    for (i, (at, n, k)) in [(0u32, 8u32, 1u8), (8, 8, 2)].into_iter().enumerate() {
        put(&mut places, 12 + i * 12, at);
        put(&mut places, 16 + i * 12, n);
        places[22 + i * 12] = k;
    }
    let form = |f: (u16, u16), l: (u16, u16)| {
        let mut b = sign(52, 0xFFFF_FBFE);
        half(&mut b, 12, 9);
        half(&mut b, 36, f.0);
        half(&mut b, 38, f.1);
        half(&mut b, 42, l.0);
        half(&mut b, 44, l.1);
        b
    };
    let forms = [form((34, 4), (28, 6)), form((0, 0), (0, 0))];
    let one = |v: u64, name: &str| [v.to_le_bytes().to_vec(), padded(name, 8)].concat();
    let data = [
        one(20_000f64.to_bits(), "王五"),
        one(0xFFFF_FD00_0000_0000, "Zoë"),
    ];
    let mut told = vec![size, count, text, names, places];
    told.extend(forms);
    let known = told.len();
    if packed {
        // 五个零，照抄 11 个字节；照抄 13 个再补三个空格。
        told.push([vec![0xF3, 0x8A], data[0][5..].to_vec()].concat());
        let short = [vec![0x8C], data[1][..13].to_vec(), vec![0xE1]].concat();
        told.push(short);
    }
    let mut page = vec![0u8; PAGE];
    let total = told.len();
    half(&mut page, 20, total as u16);
    let mut end = PAGE;
    for (i, body) in told.iter().enumerate() {
        end -= body.len().next_multiple_of(4);
        page[end..end + body.len()].copy_from_slice(body);
        put(&mut page, 24 + i * 12, end as u32);
        put(&mut page, 28 + i * 12, body.len() as u32);
        if i >= known {
            page[32 + i * 12] = 4;
            page[33 + i * 12] = 1;
        }
    }
    b.extend(page);
    if !packed {
        let mut page = vec![0u8; PAGE];
        half(&mut page, 16, 0x100);
        half(&mut page, 18, 2);
        page[24..56].copy_from_slice(&data.concat());
        b.extend(page);
    }
    b
}

#[test]
fn sas_tables() {
    for packed in [false, true] {
        let b = sas(packed);
        assert!(table::is_table(&b));
        let (what, sheets) = opened("a.sas7bdat", b, table::open);
        assert!(what.contains("2 行 × 2 列"), "{what}");
        assert_eq!(sheets[0].1.heads(), ["when", "name"]);
        assert_eq!(
            rows(&*sheets[0].1),
            [["2014-10-04", "王五"], [".A", "Zoë"]],
            "{packed}"
        );
        let about = rows(&*sheets[1].1);
        assert_eq!(about[0], ["when", "出生", "数字", "DATE9."]);
    }
}

#[test]
fn sas_transport() {
    let head = |name: &str, tail: &str| {
        let mut b = format!("HEADER RECORD*******{name:<8}HEADER RECORD!!!!!!!").into_bytes();
        b.extend(tail.bytes());
        b.resize(80, b' ');
        b
    };
    let zeros = "0".repeat(30);
    let mut b = head("LIBRARY", &zeros);
    b.extend(padded("SAS     SAS     SASLIB  9.4", 80));
    b.extend(padded("01JAN26:10:00:00", 80));
    b.extend(head("MEMBER", "000000000000000001600000000140"));
    b.extend(head("DSCRPTR", &zeros));
    b.extend(padded("SAS     PEOPLE  SASDATA 9.4", 80));
    b.extend(padded("01JAN26:10:00:00                Some people", 80));
    b.extend(head("NAMESTR", "000000000200000000000000000000"));
    let mut names = Vec::new();
    for (kind, len, name, form, at) in [(1u16, 8u16, "BORN", "DATE", 0u32), (2, 5, "NAME", "", 8)] {
        let mut one = Vec::new();
        for v in [kind, 0, len, 0] {
            one.extend(v.to_be_bytes());
        }
        one.extend(padded(name, 8));
        one.extend(padded("", 40));
        one.extend(padded(form, 8));
        one.extend([0; 4]);
        one.resize(84, 0);
        one.extend(at.to_be_bytes());
        one.resize(140, 0);
        names.extend(one);
    }
    names.resize(names.len().next_multiple_of(80), b' ');
    b.extend(names);
    b.extend(head("OBS", &zeros));
    // 20000 = 0x4E20，指数 4。
    let mut data = vec![0x44, 0x4E, 0x20, 0, 0, 0, 0, 0];
    data.extend(b"Ann  ");
    data.extend(b".\0\0\0\0\0\0\0Bobby");
    data.resize(80, b' ');
    b.extend(data);
    let source = Arc::new(Source::from_vec("a.xpt", b));
    assert!(table::is_transport(source.bytes()));
    let (what, sheets, _) = table::open_transport(&source).unwrap();
    assert!(
        what.contains("2 行 × 2 列") && what.contains("Some people"),
        "{what}"
    );
    assert_eq!(sheets[0].0, "PEOPLE");
    assert_eq!(rows(&*sheets[0].1), [["2014-10-04", "Ann"], [".", "Bobby"]]);
}

// ---- R ----

/// 写 R 的对象。
struct R(Vec<u8>);

impl R {
    fn int(&mut self, v: i32) -> &mut R {
        self.0.extend(v.to_be_bytes());
        self
    }
    fn chars(&mut self, s: &str) -> &mut R {
        self.int(9 | 8 << 12).int(s.len() as i32);
        self.0.extend(s.bytes());
        self
    }
    fn texts(&mut self, flags: i32, all: &[&str]) -> &mut R {
        self.int(16 | flags).int(all.len() as i32);
        for s in all {
            if *s == "NA" {
                self.int(9).int(-1);
            } else {
                self.chars(s);
            }
        }
        self
    }
    fn tag(&mut self, name: &str) -> &mut R {
        self.int(2 | 0x400).int(1).chars(name)
    }
    fn end(&mut self) -> &mut R {
        self.int(254)
    }
}

fn frame(r: &mut R) {
    // list(4)，有属性、有类。
    r.int(19 | 0x300).int(4);
    // 因子。
    r.int(13 | 0x300).int(3).int(2).int(1).int(i32::MIN);
    r.tag("levels").texts(0, &["低", "高"]);
    r.int(2 | 0x400)
        .int(1)
        .chars("class")
        .texts(0, &["factor"])
        .end();
    // 日期。
    r.int(14 | 0x300).int(3);
    for v in [16_000f64, 16_000.5, f64::NAN] {
        r.0.extend(v.to_be_bytes());
    }
    // `class` 用过一次了，写编号。
    r.int(2 | 0x400).int(2 << 8 | 255).texts(0, &["Date"]).end();
    // 1:3 的省写。
    r.int(238);
    r.int(2).int(1).chars("compact_intseq");
    r.int(2)
        .int(1)
        .chars("base")
        .int(2)
        .int(13)
        .int(1)
        .int(13)
        .end();
    r.int(14).int(3);
    for v in [3f64, 1.0, 1.0] {
        r.0.extend(v.to_be_bytes());
    }
    r.end();
    r.texts(0, &["a", "NA", "c"]);
    r.tag("names").texts(0, &["level", "day", "n", "s"]);
    r.int(2 | 0x400).int(2 << 8 | 255).texts(0, &["data.frame"]);
    r.tag("row.names")
        .int(13)
        .int(2)
        .int(i32::MIN)
        .int(-3)
        .end();
}

#[test]
fn r_objects() {
    let start = |b: &[u8]| {
        let mut r = R(b.to_vec());
        r.int(3).int(4 << 16).int(3 << 16 | 5 << 8).int(5);
        r.0.extend(b"UTF-8");
        r
    };
    let expect = [
        ["高", "2013-10-22", "1", "a"],
        ["低", "2013-10-22", "2", "NA"],
        ["NA", "NaN", "3", "c"],
    ];
    let mut r = start(b"X\n");
    frame(&mut r);
    assert!(rdata::is_r(&r.0));
    let (what, sheets) = opened("a.rds", r.0, rdata::open);
    assert!(what.contains("3 行 × 4 列"), "{what}");
    assert_eq!(sheets[0].1.heads(), ["level", "day", "n", "s"]);
    assert_eq!(rows(&*sheets[0].1), expect);

    // 一批对象，压缩过：矩阵、函数、数据框。
    let mut r = start(b"RDX3\nX\n");
    r.tag("m")
        .int(13 | 0x200)
        .int(4)
        .int(1)
        .int(2)
        .int(3)
        .int(4);
    r.tag("dim").int(13).int(2).int(2).int(2).end();
    r.tag("f")
        .int(3 | 0x400)
        .int(253)
        .end()
        .int(6)
        .int(1)
        .chars("g")
        .end();
    r.tag("d");
    // `names` 是新的，`levels`、`class` 也还没出现过：名字的编号从 `dim` 之后数。
    frame_at(&mut r);
    r.end();
    use std::io::Write;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&r.0).unwrap();
    let b = z.finish().unwrap();
    assert!(rdata::is_r(&b));
    let (what, sheets) = opened("a.RData", b, rdata::open);
    assert!(what.contains("3 个对象"), "{what}");
    assert_eq!(
        rows(&*sheets[0].1),
        [
            ["m", "matrix", "2 × 2"],
            ["f", "function", ""],
            ["d", "character", "1"]
        ]
    );
    assert_eq!(sheets[1].0, "m");
    assert_eq!(rows(&*sheets[1].1), [["1", "3"], ["2", "4"]]);
}

fn frame_at(r: &mut R) {
    r.texts(0, &["one"]);
}

#[test]
fn broken_files_are_refused() {
    let all: [(Vec<u8>, Open); 5] = [
        (sav(1), spss::open),
        (dta_old(), dta::open),
        (dta_new(), dta::open),
        (sas(true), table::open),
        (sas(false), table::open),
    ];
    for (b, open) in all {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        for i in 0..400 {
            let mut b = b.clone();
            if i % 2 == 0 {
                b.truncate(b.len() * i / 400);
            }
            for _ in 0..3 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let n = b.len().max(1);
                if let Some(c) = b.get_mut(x as usize % n) {
                    *c = (x >> 32) as u8;
                }
            }
            let source = Arc::new(Source::from_vec("a", b));
            if let Ok((_, sheets, _)) = open(&source, "a".into()) {
                for (_, r) in sheets {
                    let n = r.heads().len();
                    r.read(0, 20, 0..n, true);
                    r.read(r.count().saturating_sub(5), 20, 0..n, false);
                }
            }
        }
    }
}

// ---- 写法 ----

#[test]
fn writes_numbers_the_way_their_format_says() {
    let spss = |upto| Show::Date(Since::new((1582, 10, 14), 86_400.0), upto);
    let v = 13_654_224_000.0 + 3661.5;
    assert_eq!(spss(Upto::Day).write(v), "2015-06-21");
    assert_eq!(spss(Upto::Second).write(v), "2015-06-21 01:01:01.5");
    assert_eq!(spss(Upto::Quarter).write(v), "2015 Q2");
    assert_eq!(spss(Upto::Week).write(v), "2015 W25");
    assert_eq!(Show::Comma(2).write(-1_234_567.891), "-1,234,567.89");
    assert_eq!(Show::Dot(1).write(1234.5), "1.234,5");
    assert_eq!(Show::Comma(0).write(-0.2), "0");
    assert_eq!(Show::Percent(1, true).write(0.123), "12.3%");
    assert_eq!(Show::Time(1000.0).write(90_061_000.0), "25:01:01");
    assert_eq!(Show::Count(Upto::Month).write(-1.0), "1959-12");
    assert_eq!(Show::Count(Upto::Quarter).write(257.0), "2024 Q2");
}

#[test]
fn a_rounded_number_is_whole_when_copied() {
    let v = Stored::Number(6.28125);
    assert_eq!(datum(v.clone(), Show::Fixed(2), false).text, "6.28");
    assert_eq!(datum(v, Show::Fixed(2), true).text, "6.28125");
}
