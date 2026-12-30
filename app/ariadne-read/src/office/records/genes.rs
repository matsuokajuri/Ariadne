//! 生物序列：FASTA、FASTQ 一条序列一行；GFF、GTF、BED、VCF 的注释和变异，SAM、BAM 的比对结果，
//! 本来就是一行一条。文件常有几个 GB，只先记下每一条从哪儿开始，看到哪里读哪里。

use std::ops::Range;
use std::sync::Arc;

use memchr::{memchr, memchr_iter};
use specular_core::Source;

use super::{Datum, Made, Records, extent};

/// 最多列出这么多条。
const MOST: usize = 20_000_000;
/// BAM 是压缩过的，不能跳着读，只解开前面这么多条。
const FIRST: usize = 200_000;
/// 一格里最多给这么长的序列；只看个样子时更短。
const LONG: usize = 1 << 20;
const BRIEF: usize = 400;

pub fn is(ext: &str, b: &[u8]) -> bool {
    match ext {
        "fa" | "fasta" | "fna" | "faa" | "ffn" | "frn" | "fas" | "fsa" => {
            matches!(b.trim_ascii_start().first(), Some(b'>' | b';'))
        }
        "fq" | "fastq" => b.starts_with(b"@"),
        "gff" | "gff3" | "gtf" | "bed" | "bedgraph" | "narrowpeak" | "broadpeak" | "sam" => {
            !b.is_empty() && !b[..b.len().min(4096)].contains(&0)
        }
        "vcf" => b.starts_with(b"##fileformat=VCF"),
        "bam" => b.starts_with(&[0x1f, 0x8b]),
        _ => false,
    }
}

pub fn open(source: &Arc<Source>, stem: String) -> Made {
    let b = source.bytes();
    let own = Arc::clone(source);
    let mut told = Vec::new();
    let (what, records): (&str, Box<dyn Records>) = match &*crate::extension(source.path()) {
        "fq" | "fastq" => ("FASTQ", Box::new(Reads::new(own))),
        "gff" | "gff3" => ("GFF", Box::new(Lines::new(own, features()))),
        "gtf" => ("GTF", Box::new(Lines::new(own, features()))),
        "bed" => ("BED", Box::new(Lines::new(own, ranges(BED)))),
        "bedgraph" => ("bedGraph", Box::new(Lines::new(own, ranges(&[])))),
        "narrowpeak" | "broadpeak" => {
            let more = &["signalValue", "pValue", "qValue", "peak"];
            ("BED", Box::new(Lines::new(own, ranges(more))))
        }
        "sam" => ("SAM", Box::new(Lines::new(own, names(&SAM)))),
        "vcf" => ("VCF", Box::new(Lines::new(own, variants(b)))),
        "bam" => {
            let (all, more) = Aligned::new(b).ok_or_else(crate::broken)?;
            if more {
                told.push(tf!("条目过多，仅显示前 {n} 条", n = all.at.len()));
            }
            ("BAM", Box::new(all))
        }
        _ => ("FASTA", Box::new(Chains::new(own))),
    };
    let n = usize::try_from(records.count()).unwrap_or(usize::MAX);
    if n == 0 {
        return Err(crate::told(t!("文件中没有任何条目")));
    }
    if n == MOST {
        told.push(tf!("条目过多，仅显示前 {n} 条", n = MOST));
    }
    let what = extent(what, n, records.heads().len());
    Ok((what, vec![(stem, records)], told))
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| (*s).to_owned()).collect()
}

const SAM: [&str; 12] = [
    "QNAME", "FLAG", "RNAME", "POS", "MAPQ", "CIGAR", "RNEXT", "PNEXT", "TLEN", "SEQ", "QUAL",
    "TAGS",
];

const BED: &[&str] = &[
    "thickStart",
    "thickEnd",
    "itemRgb",
    "blockCount",
    "blockSizes",
    "blockStarts",
];

fn features() -> Vec<String> {
    names(&[
        t!("序列"),
        t!("来源"),
        t!("类型"),
        t!("起点"),
        t!("终点"),
        t!("得分"),
        t!("链"),
        t!("相位"),
        t!("属性"),
    ])
}

fn ranges(more: &[&str]) -> Vec<String> {
    let mut all = names(&[t!("序列"), t!("起点"), t!("终点")]);
    if more.is_empty() {
        all.push(t!("值").into());
        return all;
    }
    all.extend(names(&[t!("名称"), t!("得分"), t!("链")]));
    all.extend(names(more));
    all
}

/// 变异文件自己写着列名：`#CHROM  POS  ID …`，后面是一个个样本。
fn variants(b: &[u8]) -> Vec<String> {
    let line = b.split(|c| *c == b'\n').find(|l| !l.starts_with(b"##"));
    let line = line
        .and_then(|l| l.strip_prefix(b"#"))
        .unwrap_or(b"CHROM\tPOS");
    let line = String::from_utf8_lossy(line);
    line.trim_end().split('\t').map(str::to_owned).collect()
}

fn letters(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// 一段序列，去掉换行；太长的截断。
fn chain(b: &[u8], brief: bool) -> Datum {
    let most = if brief { BRIEF } else { LONG };
    let own = b.iter().filter(|c| !c.is_ascii_whitespace());
    let mut s: String = own.clone().take(most).map(|c| char::from(*c)).collect();
    if own.take(most + 1).count() > most {
        s.push('…');
    }
    Datum::text(s)
}

/// FASTA 的一条：名字从哪儿起、序列从哪儿起、到哪儿为止、有多长。
struct Chain {
    from: usize,
    body: usize,
    end: usize,
    long: usize,
}

struct Chains {
    source: Arc<Source>,
    heads: Vec<String>,
    all: Vec<Chain>,
    /// 都是碱基，不是氨基酸：才有 GC 含量。
    bases: bool,
}

impl Chains {
    fn new(source: Arc<Source>) -> Chains {
        let b = source.bytes();
        let starts =
            memchr_iter(b'>', b).filter(|i| *i == 0 || b[i - 1] == b'\n' || b[i - 1] == b'\r');
        let starts: Vec<usize> = starts.take(MOST).collect();
        let ends = starts.iter().skip(1).copied().chain([b.len()]);
        let all: Vec<Chain> = (starts.iter().zip(ends))
            .map(|(from, end)| {
                let own = &b[*from..end];
                let body = memchr(b'\n', own).map_or(end, |n| from + n + 1);
                let own = &b[body..end];
                let gaps = memchr_iter(b'\n', own).count() + memchr_iter(b'\r', own).count();
                Chain {
                    from: from + 1,
                    body,
                    end,
                    long: own.trim_ascii_end().len() - gaps.min(own.trim_ascii_end().len()),
                }
            })
            .collect();
        let mut all = all;
        for c in &mut all {
            // 末尾的空行也数过一遍，短的重新数准。
            let own = &b[c.body..c.end];
            if own.len() < 1 << 20 {
                c.long = own.iter().filter(|c| !c.is_ascii_whitespace()).count();
            }
        }
        let bases = all.iter().take(100).all(|c| {
            let own = &b[c.body..c.end.min(c.body + 2000)];
            own.iter().all(|c| {
                c.is_ascii_whitespace() || b"ACGTUNRYSWKMBDHVacgtunryswkmbdhv-.*".contains(c)
            })
        });
        let mut heads = names(&[t!("名称"), t!("说明"), t!("长度")]);
        if bases {
            heads.push(t!("GC 含量").into());
        }
        heads.push(t!("序列").into());
        drop(starts);
        Chains {
            heads,
            all,
            bases,
            source,
        }
    }
}

/// G 和 C 占多少。
fn rich(b: &[u8]) -> Datum {
    let (mut gc, mut all) = (0u64, 0u64);
    for c in b {
        match c.to_ascii_uppercase() {
            b'G' | b'C' | b'S' => (gc, all) = (gc + 1, all + 1),
            b'A' | b'T' | b'U' | b'W' => all += 1,
            _ => {}
        }
    }
    if all == 0 {
        return Datum::null();
    }
    Datum::text(format!(
        "{}%",
        crate::facts::trim(gc as f64 / all as f64 * 100.0, 1)
    ))
}

impl Records for Chains {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.all.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, brief: bool) -> Vec<Vec<Datum>> {
        let b = self.source.bytes();
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let one = |c: &Chain| {
            let head = letters(b[c.from..c.body].trim_ascii());
            let (name, more) = head.split_once(char::is_whitespace).unwrap_or((&head, ""));
            let cell = |k: usize| match (k, self.bases) {
                (0, _) => Datum::text(name),
                (1, _) => Datum::text(more.trim()),
                (2, _) => Datum::int(c.long as i64),
                (3, true) => rich(&b[c.body..c.end.min(c.body + (64 << 20))]),
                _ => chain(&b[c.body..c.end], brief),
            };
            cols.clone().map(cell).collect()
        };
        self.all.iter().skip(from).take(n).map(one).collect()
    }
}

/// FASTQ：四行一条，第四行是每个碱基有多可靠。
struct Reads {
    source: Arc<Source>,
    heads: Vec<String>,
    all: Vec<usize>,
}

/// 从 `at` 起的一行，和下一行从哪儿起。
fn line(b: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let own = b.get(at..).filter(|r| !r.is_empty())?;
    let n = memchr(b'\n', own).unwrap_or(own.len());
    Some((own[..n].trim_ascii_end(), at + n + 1))
}

impl Reads {
    fn new(source: Arc<Source>) -> Reads {
        let b = source.bytes();
        let mut all = Vec::new();
        let mut at = 0;
        while all.len() < MOST && b.get(at) == Some(&b'@') {
            all.push(at);
            let next = |at| memchr(b'\n', b.get(at..)?).map(|n| at + n + 1);
            let Some(end) = next(at).and_then(next).and_then(next) else {
                break;
            };
            at = next(end).unwrap_or(b.len());
        }
        let heads = names(&[
            t!("名称"),
            t!("长度"),
            t!("平均质量"),
            t!("序列"),
            t!("质量"),
        ]);
        Reads { source, heads, all }
    }
}

impl Records for Reads {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.all.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, brief: bool) -> Vec<Vec<Datum>> {
        let b = self.source.bytes();
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let one = |at: &usize| {
            let mut own = [&b[..0]; 4];
            let mut next = *at;
            for l in &mut own {
                if let Some((text, after)) = line(b, next) {
                    (*l, next) = (text, after);
                }
            }
            let [name, seq, _, sure] = own;
            let mean = sure
                .iter()
                .map(|c| f64::from(c.saturating_sub(33)))
                .sum::<f64>();
            let cell = |k: usize| match k {
                0 => Datum::text(letters(name.get(1..).unwrap_or_default())),
                1 => Datum::int(seq.len() as i64),
                2 if sure.is_empty() => Datum::null(),
                2 => Datum::real((mean / sure.len() as f64 * 10.0).round() / 10.0),
                3 => chain(seq, brief),
                _ => chain(sure, brief),
            };
            cols.clone().map(cell).collect()
        };
        self.all.iter().skip(from).take(n).map(one).collect()
    }
}

/// 电路仿真只算了一个点的结果（工作点）：一个个数，不是曲线。
pub fn points(b: &[u8]) -> Option<Made> {
    let own = specular_decode::specular_jcamp::spice::open(Arc::new(b.to_vec())).ok()?;
    let rows = own.points()?.into_iter();
    let rows =
        rows.map(|(name, unit, v)| vec![Datum::text(name), Datum::real(v), Datum::text(unit)]);
    let all = super::pairs::flat(&[t!("名称"), t!("值"), t!("单位")], rows.collect());
    let what = extent("SPICE", all.rows.len(), all.heads.len());
    Some(Ok((
        what,
        vec![(t!("工作点").into(), Box::new(all))],
        Vec::new(),
    )))
}

/// 一行一条、用制表符隔开的。
struct Lines {
    source: Arc<Source>,
    heads: Vec<String>,
    all: Vec<usize>,
}

impl Lines {
    fn new(source: Arc<Source>, mut heads: Vec<String>) -> Lines {
        let b = source.bytes();
        let mut all = Vec::new();
        let mut at = 0;
        let mut wide = 0;
        while let Some((own, next)) = line(b, at) {
            // GFF 后面可以接着写序列。
            if own.starts_with(b"##FASTA") || own.starts_with(b">") || all.len() == MOST {
                break;
            }
            let skip = own.is_empty()
                || own.starts_with(b"#")
                || own.starts_with(b"@") && heads[0] == SAM[0]
                || own.starts_with(b"track")
                || own.starts_with(b"browser");
            if !skip {
                if all.len() < 1000 {
                    wide = wide.max(memchr_iter(b'\t', own).count() + 1);
                }
                all.push(at);
            }
            at = next;
        }
        heads.truncate(wide.max(1));
        Lines { source, heads, all }
    }
}

/// 数按数写，别的按字写。
fn cell(b: &[u8], brief: bool) -> Datum {
    let b = if brief { &b[..b.len().min(2000)] } else { b };
    let s = letters(b);
    match s.parse::<i64>() {
        Ok(v) => Datum::int(v),
        Err(_) => match s.parse::<f64>() {
            Ok(v) if v.is_finite() && s.starts_with(|c: char| c.is_ascii_digit() || c == '-') => {
                Datum::real(v)
            }
            _ => Datum::text(s),
        },
    }
}

impl Records for Lines {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.all.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, brief: bool) -> Vec<Vec<Datum>> {
        let b = self.source.bytes();
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let last = self.heads.len().saturating_sub(1);
        let one = |at: &usize| {
            let own = line(b, *at).map_or(&b[..0], |l| l.0);
            // 多出来的都放在最后一格。
            let parts: Vec<&[u8]> = own.splitn(last + 1, |c| *c == b'\t').collect();
            let of = |k: usize| parts.get(k).map_or_else(Datum::null, |p| cell(p, brief));
            cols.clone().map(of).collect()
        };
        self.all.iter().skip(from).take(n).map(one).collect()
    }
}

/// BAM：和 SAM 一样的内容，写成了二进制再压缩。
struct Aligned {
    heads: Vec<String>,
    refs: Vec<String>,
    data: Vec<u8>,
    at: Vec<Range<usize>>,
}

/// 压缩成一块块的，解开前面的，到够 `most` 个字节为止；到头了是 `true`。
fn blocks(b: &[u8], from: &mut usize, out: &mut Vec<u8>, most: usize) -> Option<bool> {
    use std::io::Read as _;
    while out.len() < most {
        let own = &b[(*from).min(b.len())..];
        if own.len() < 18 || !own.starts_with(&[0x1f, 0x8b, 8]) {
            return Some(true);
        }
        let extra = usize::from(u16::from_le_bytes([own[10], own[11]]));
        let mut field = own.get(12..12 + extra)?;
        let mut size = None;
        while let [a, c, l0, l1, rest @ ..] = field {
            let n = usize::from(u16::from_le_bytes([*l0, *l1]));
            if (*a, *c) == (b'B', b'C') && n == 2 {
                size = Some(usize::from(u16::from_le_bytes([*rest.first()?, *rest.get(1)?])) + 1);
            }
            field = rest.get(n..)?;
        }
        let size = size?;
        let body = own.get(12 + extra..size.checked_sub(8)?)?;
        let block = flate2::read::DeflateDecoder::new(body);
        block.take(1 << 17).read_to_end(out).ok()?;
        *from += size;
    }
    Some(false)
}

fn int(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn size(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(int(b, at)?).ok()
}

impl Aligned {
    /// 还有没有没读的。
    fn new(b: &[u8]) -> Option<(Aligned, bool)> {
        let (mut from, mut data) = (0, Vec::new());
        let mut end = blocks(b, &mut from, &mut data, 4 << 20)?;
        if !data.starts_with(b"BAM\x01") {
            return None;
        }
        let mut at = 8 + size(&data, 4)?;
        let mut more = |data: &mut Vec<u8>, need: usize, end: &mut bool| {
            while data.len() < need && !*end {
                *end = blocks(b, &mut from, data, need + (4 << 20))?;
            }
            Some(data.len() >= need)
        };
        more(&mut data, at + 4, &mut end)?;
        let n = size(&data, at)?;
        at += 4;
        let mut refs = Vec::new();
        for _ in 0..n {
            more(&mut data, at + 4, &mut end)?;
            let long = size(&data, at)?;
            if long > 1 << 16 || !more(&mut data, at + 8 + long, &mut end)? {
                return None;
            }
            refs.push(letters(data[at + 4..at + 4 + long].trim_ascii_end_zero()));
            at += 8 + long;
        }
        let mut all = Vec::new();
        while all.len() < FIRST && data.len() < 1 << 30 {
            if !more(&mut data, at + 4, &mut end)? {
                break;
            }
            let long = size(&data, at)?;
            if long < 32 || !more(&mut data, at + 4 + long, &mut end)? {
                break;
            }
            all.push(at + 4..at + 4 + long);
            at += 4 + long;
        }
        let left = !end || data.len() > at + 4;
        let own = Aligned {
            heads: names(&SAM),
            refs,
            data,
            at: all,
        };
        Some((own, left))
    }

    fn name(&self, n: Option<i32>) -> Datum {
        let own = n.and_then(|n| self.refs.get(usize::try_from(n).ok()?));
        Datum::text(own.map_or("*", |s| s))
    }

    fn one(&self, r: &[u8], k: usize, brief: bool) -> Option<Datum> {
        let short = |at: usize| Some(u16::from_le_bytes([*r.get(at)?, *r.get(at + 1)?]));
        let named = usize::from(*r.get(8)?);
        let steps = usize::from(short(12)?);
        let long = size(r, 16)?;
        let cigar = 32 + named;
        let seq = cigar + steps * 4;
        let sure = seq + long.div_ceil(2);
        let tags = sure + long;
        let most = if brief { BRIEF } else { LONG }.min(long);
        Some(match k {
            0 => Datum::text(letters(r.get(32..cigar)?.trim_ascii_end_zero())),
            1 => Datum::int(i64::from(short(14)?)),
            2 => self.name(int(r, 0)),
            3 => Datum::int(i64::from(int(r, 4)?) + 1),
            4 => Datum::int(i64::from(*r.get(9)?)),
            5 => {
                let own = r.get(cigar..seq)?.as_chunks::<4>().0.iter();
                let own = own.map(|c| u32::from_le_bytes(*c));
                let s: String = own
                    .map(|c| {
                        let what = b"MIDNSHP=X???????"[(c & 15) as usize];
                        format!("{}{}", c >> 4, char::from(what))
                    })
                    .collect();
                Datum::text(if s.is_empty() { "*".to_owned() } else { s })
            }
            6 => match (int(r, 20)?, int(r, 0)?) {
                (a, b) if a == b && a >= 0 => Datum::text("="),
                (a, _) => self.name(Some(a)),
            },
            7 => Datum::int(i64::from(int(r, 24)?) + 1),
            8 => Datum::int(i64::from(int(r, 28)?)),
            9 => {
                let own = r.get(seq..sure)?;
                let base = |i: usize| {
                    let c = own[i / 2];
                    let c = if i.is_multiple_of(2) { c >> 4 } else { c & 15 };
                    char::from(b"=ACMGRSVTWYHKDBN"[usize::from(c)])
                };
                let s: String = (0..most).map(base).collect();
                Datum::text(if most < long { s + "…" } else { s })
            }
            10 => {
                let own = r.get(sure..tags)?;
                if own.first() == Some(&0xff) {
                    return Some(Datum::text("*"));
                }
                let s: String = own[..most]
                    .iter()
                    .map(|q| char::from(q.saturating_add(33)))
                    .collect();
                Datum::text(if most < long { s + "…" } else { s })
            }
            _ => Datum::text(marks(r.get(tags..)?)),
        })
    }
}

/// 一条后面附的标记：`NM:i:2  MD:Z:50`。
fn marks(mut b: &[u8]) -> String {
    let mut out: Vec<String> = Vec::new();
    while let [a, c, kind, rest @ ..] = b {
        let own = |n: usize| rest.get(..n);
        let (text, used) = match kind {
            b'A' => match own(1) {
                Some(v) => (format!("A:{}", char::from(v[0])), 1),
                None => break,
            },
            b'Z' | b'H' => {
                let n = memchr(0, rest).unwrap_or(rest.len());
                (
                    format!("{}:{}", char::from(*kind), letters(&rest[..n])),
                    n + 1,
                )
            }
            b'B' => {
                let (Some(kind), Some(n)) = (rest.first(), size(rest, 1)) else {
                    break;
                };
                let Some((_, each)) = number(*kind, &[0; 4]) else {
                    break;
                };
                let all = rest.get(5..).unwrap_or_default().chunks_exact(each);
                let all: Vec<String> = all
                    .take(n.min(1000))
                    .filter_map(|v| number(*kind, v).map(|v| v.0))
                    .collect();
                (
                    format!("B:{},{}", char::from(*kind), all.join(",")),
                    5 + n.saturating_mul(each),
                )
            }
            k => match number(*k, rest) {
                Some((v, n)) => (format!("{}:{v}", if *k == b'f' { 'f' } else { 'i' }), n),
                None => break,
            },
        };
        out.push(format!("{}{}:{text}", char::from(*a), char::from(*c)));
        b = rest.get(used..).unwrap_or_default();
    }
    out.join("  ")
}

/// 一个数，和它占几个字节。
fn number(kind: u8, b: &[u8]) -> Option<(String, usize)> {
    let two = || Some([*b.first()?, *b.get(1)?]);
    let four = || b.get(..4)?.try_into().ok();
    Some(match kind {
        b'c' => (b.first()?.cast_signed().to_string(), 1),
        b'C' => (b.first()?.to_string(), 1),
        b's' => (i16::from_le_bytes(two()?).to_string(), 2),
        b'S' => (u16::from_le_bytes(two()?).to_string(), 2),
        b'i' => (i32::from_le_bytes(four()?).to_string(), 4),
        b'I' => (u32::from_le_bytes(four()?).to_string(), 4),
        b'f' => (f32::from_le_bytes(four()?).to_string(), 4),
        _ => return None,
    })
}

trait Zero {
    /// 去掉末尾的零字节。
    fn trim_ascii_end_zero(&self) -> &[u8];
}

impl Zero for [u8] {
    fn trim_ascii_end_zero(&self) -> &[u8] {
        let n = self.iter().rposition(|c| *c != 0).map_or(0, |n| n + 1);
        &self[..n]
    }
}

impl Records for Aligned {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.at.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, brief: bool) -> Vec<Vec<Datum>> {
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let one = |at: &Range<usize>| {
            let r = &self.data[at.clone()];
            let cell = |k| self.one(r, k, brief).unwrap_or_else(Datum::null);
            cols.clone().map(cell).collect()
        };
        self.at.iter().skip(from).take(n).map(one).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(name: &str, b: &[u8]) -> (Vec<String>, Vec<Vec<String>>, Vec<String>) {
        assert!(is(&crate::extension(name.as_ref()), b), "{name}");
        let source = Arc::new(Source::from_vec(name, b.to_vec()));
        let (_, list, told) = open(&source, "a".into()).unwrap();
        let r = &list[0].1;
        let all = r.read(0, 100, 0..r.heads().len(), false);
        let all = all
            .into_iter()
            .map(|r| r.into_iter().map(|d| d.text).collect());
        (r.heads().to_vec(), all.collect(), told)
    }

    #[test]
    fn chains_of_letters() {
        let (heads, all, _) = rows("a.fasta", b">one first  gene\nACGT\r\nGG\n\n>two\nNNAC\n");
        assert_eq!((heads.len(), all.len()), (5, 2));
        assert_eq!(all[0][..3], ["one", "first  gene", "6"]);
        assert!(all[0][3].starts_with("66"));
        assert_eq!((&*all[0][4], &*all[1][4]), ("ACGTGG", "NNAC"));
        let (heads, all, _) = rows("a.faa", b">p\nMKVLE\n");
        assert_eq!((heads.len(), &*all[0][3]), (4, "MKVLE"));
        let (_, all, _) = rows("a.fq", b"@r1 x\nACGT\n+\nIIII\n@r2\nAC\n+\n!!");
        assert_eq!(all[0], ["r1 x", "4", "40.0", "ACGT", "IIII"]);
        assert_eq!(all[1], ["r2", "2", "0.0", "AC", "!!"]);
    }

    #[test]
    fn one_a_line() {
        let gff =
            b"##gff-version 3\nchr1\tx\tgene\t10\t20\t.\t+\t.\tID=g1;Name=a\n##FASTA\n>chr1\nAC\n";
        let (heads, all, _) = rows("a.gff3", gff);
        assert_eq!((heads.len(), all.len()), (9, 1));
        assert_eq!((&*all[0][3], &*all[0][8]), ("10", "ID=g1;Name=a"));
        let (heads, all, _) = rows("a.bed", b"track name=x\nchr1\t0\t100\tp\nchr2\t5\t9\tq\n");
        assert_eq!((heads.len(), all.len(), &*all[1][3]), (4, 2, "q"));
        let vcf = b"##fileformat=VCFv4.2\n#CHROM\tPOS\tID\tREF\tALT\n1\t100\trs1\tA\tG\n";
        let (heads, all, _) = rows("a.vcf", vcf);
        assert_eq!((&*heads[0], &*all[0][4]), ("CHROM", "G"));
        assert!(!is("vcf", b"BEGIN:VCARD"));
        let sam = b"@HD\tVN:1.6\nr1\t0\tchr1\t7\t30\t4M\t*\t0\t0\tACGT\tIIII\tNM:i:0\tMD:Z:4\n";
        let (_, all, _) = rows("a.sam", sam);
        assert_eq!(all[0][11], "NM:i:0\tMD:Z:4");
    }

    #[test]
    fn packed_alignments() {
        let mut b = b"BAM\x01\0\0\0\0".to_vec();
        b.extend(1i32.to_le_bytes());
        b.extend(5i32.to_le_bytes());
        b.extend(b"chr1\0");
        b.extend(1000i32.to_le_bytes());
        let mut r = Vec::new();
        r.extend(0i32.to_le_bytes());
        r.extend(6i32.to_le_bytes());
        r.extend([3, 30, 0, 0, 1, 0, 16, 0]);
        r.extend(3i32.to_le_bytes());
        r.extend((-1i32).to_le_bytes());
        r.extend((-1i32).to_le_bytes());
        r.extend(0i32.to_le_bytes());
        r.extend(b"r1\0");
        r.extend((3u32 << 4).to_le_bytes());
        r.extend([0x12, 0x40, 40, 40, 40]);
        r.extend(b"NMC\x02MDZ3\0XBBs\x02\0\0\0\x01\0\xff\xff");
        b.extend((r.len() as i32).to_le_bytes());
        b.extend(&r);
        let block = |b: &[u8]| {
            use std::io::Write as _;
            let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            z.write_all(b).unwrap();
            let z = z.finish().unwrap();
            let mut out = vec![0x1f, 0x8b, 8, 4, 0, 0, 0, 0, 0, 255, 6, 0, b'B', b'C', 2, 0];
            out.extend((z.len() as u16 + 25).to_le_bytes());
            out.extend(z);
            out.extend([0; 8]);
            out
        };
        // 一条记录可以断在两块里。
        let mut file = block(&b[..40]);
        file.extend(block(&b[40..]));
        file.extend(block(&[]));
        let (_, all, told) = rows("a.bam", &file);
        assert!(told.is_empty());
        let want = [
            "r1", "16", "chr1", "7", "30", "3M", "*", "0", "0", "ACG", "III",
        ];
        assert_eq!(all[0][..11], want);
        assert_eq!(all[0][11], "NM:i:2  MD:Z:3  XB:B:s,1,-1");
        for n in 0..file.len() {
            let _ = Aligned::new(&file[..n]);
        }
    }
}
