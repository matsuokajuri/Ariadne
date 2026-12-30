//! 蛋白质结构的两种二进制写法：BinaryCIF（`.bcif`）和 MMTF（`.mmtf`）。外面都是 MessagePack，
//! 里面一列一列压过。解开以后写成 mmCIF，交给上游。

use std::borrow::Cow;
use std::fmt::Write as _;

/// 一列最多这么多个数。
const MOST: usize = 60_000_000;
const DEEPEST: usize = 24;

/// MessagePack 里的一个值；字和数据都指回原来的文件。
#[derive(Debug, Clone, PartialEq)]
enum Val<'a> {
    Nil,
    Int(i64),
    Real(f64),
    Text(&'a str),
    Bytes(&'a [u8]),
    List(Vec<Val<'a>>),
    Map(Vec<(Val<'a>, Val<'a>)>),
}

impl<'a> Val<'a> {
    fn get(&self, key: &str) -> Option<&Val<'a>> {
        let Val::Map(all) = self else { return None };
        let own = all.iter().find(|(k, _)| *k == Val::Text(key))?;
        (own.1 != Val::Nil).then_some(&own.1)
    }

    fn list(&self) -> &[Val<'a>] {
        match self {
            Val::List(l) => l,
            _ => &[],
        }
    }

    fn text(&self) -> Option<&'a str> {
        match self {
            Val::Text(s) => Some(s),
            _ => None,
        }
    }

    fn bytes(&self) -> Option<&'a [u8]> {
        match self {
            Val::Bytes(b) => Some(b),
            _ => None,
        }
    }

    fn real(&self) -> Option<f64> {
        match self {
            Val::Real(v) => Some(*v),
            Val::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    fn int(&self) -> Option<i64> {
        match self {
            Val::Int(v) => Some(*v),
            Val::Real(v) if v.fract() == 0.0 => Some(*v as i64),
            _ => None,
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let own = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(own)
    }

    fn high(&mut self, n: usize) -> Option<u64> {
        let own = self.take(n)?;
        Some(own.iter().fold(0, |v, b| v << 8 | u64::from(*b)))
    }

    fn size(&mut self, n: usize) -> Option<usize> {
        usize::try_from(self.high(n)?).ok()
    }

    fn text(&mut self, n: usize) -> Option<Val<'a>> {
        let own = self.take(n)?;
        Some(std::str::from_utf8(own).map_or(Val::Bytes(own), Val::Text))
    }

    fn list(&mut self, n: usize, deep: usize) -> Option<Val<'a>> {
        // 一项至少占一个字节。
        if n > self.b.len() - self.at {
            return None;
        }
        (0..n)
            .map(|_| self.value(deep + 1))
            .collect::<Option<_>>()
            .map(Val::List)
    }

    fn map(&mut self, n: usize, deep: usize) -> Option<Val<'a>> {
        if n > self.b.len() - self.at {
            return None;
        }
        let each = (0..n).map(|_| Some((self.value(deep + 1)?, self.value(deep + 1)?)));
        each.collect::<Option<_>>().map(Val::Map)
    }

    fn value(&mut self, deep: usize) -> Option<Val<'a>> {
        if deep > DEEPEST {
            return None;
        }
        let head = self.high(1)? as u8;
        Some(match head {
            0..=0x7F => Val::Int(i64::from(head)),
            0xE0..=0xFF => Val::Int(i64::from(head as i8)),
            0x80..=0x8F => self.map(usize::from(head & 15), deep)?,
            0x90..=0x9F => self.list(usize::from(head & 15), deep)?,
            0xA0..=0xBF => self.text(usize::from(head & 31))?,
            0xC0 | 0xC1 => Val::Nil,
            0xC2 | 0xC3 => Val::Int(i64::from(head & 1)),
            0xC4..=0xC6 => {
                let n = self.size(1 << (head - 0xC4))?;
                Val::Bytes(self.take(n)?)
            }
            0xC7..=0xC9 => {
                let n = self.size(1 << (head - 0xC7))?;
                Val::Bytes(self.take(n.checked_add(1)?)?)
            }
            0xCA => Val::Real(f64::from(f32::from_bits(self.high(4)? as u32))),
            0xCB => Val::Real(f64::from_bits(self.high(8)?)),
            0xCC..=0xCF => Val::Int(self.high(1 << (head - 0xCC))? as i64),
            0xD0..=0xD3 => {
                let n = 1 << (head - 0xD0);
                let shift = 64 - 8 * n as u32;
                Val::Int((self.high(n)? << shift) as i64 >> shift)
            }
            0xD4..=0xD8 => Val::Bytes(self.take((1 << (head - 0xD4)) + 1)?),
            0xD9..=0xDB => {
                let n = self.size(1 << (head - 0xD9))?;
                self.text(n)?
            }
            0xDC | 0xDD => {
                let n = self.size(2 << (head - 0xDC))?;
                self.list(n, deep)?
            }
            0xDE | 0xDF => {
                let n = self.size(2 << (head - 0xDE))?;
                self.map(n, deep)?
            }
        })
    }
}

fn whole(b: &[u8]) -> Option<Val<'_>> {
    Reader { b, at: 0 }.value(0)
}

// ---- 几种压法，两种格式共用 ----

/// 数一个、个数一个，成对放。
fn repeated(v: &[i32]) -> Option<Vec<i32>> {
    let (pairs, _) = v.as_chunks::<2>();
    let n = pairs
        .iter()
        .try_fold(0usize, |n, p| n.checked_add(usize::try_from(p[1]).ok()?))?;
    if n > MOST {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for p in pairs {
        out.extend(std::iter::repeat_n(p[0], p[1] as usize));
    }
    Some(out)
}

fn summed(mut v: Vec<i32>, from: i32) -> Vec<i32> {
    let mut last = from;
    for x in &mut v {
        last = last.wrapping_add(*x);
        *x = last;
    }
    v
}

/// 写到头的数和后面一个加在一起。
fn joined(v: &[i32], low: i32, high: i32) -> Vec<i32> {
    let mut out = Vec::with_capacity(v.len());
    let mut sum = 0i32;
    for x in v {
        sum = sum.wrapping_add(*x);
        if *x != low && *x != high {
            out.push(std::mem::take(&mut sum));
        }
    }
    out
}

// ---- BinaryCIF ----

/// 解出来的一列数。
enum Numbers {
    Int(Vec<i32>),
    Single(Vec<f32>),
    Real(Vec<f64>),
}

impl Numbers {
    fn ints(self) -> Option<Vec<i32>> {
        match self {
            Numbers::Int(v) => Some(v),
            _ => None,
        }
    }

    fn len(&self) -> usize {
        match self {
            Numbers::Int(v) => v.len(),
            Numbers::Single(v) => v.len(),
            Numbers::Real(v) => v.len(),
        }
    }
}

fn stored(b: &[u8], kind: i64) -> Option<Numbers> {
    fn each<const N: usize, T>(b: &[u8], f: impl Fn([u8; N]) -> T) -> Vec<T> {
        b.as_chunks::<N>().0.iter().map(|c| f(*c)).collect()
    }
    if b.len() > MOST * 8 {
        return None;
    }
    Some(match kind {
        1 => Numbers::Int(b.iter().map(|v| i32::from(*v as i8)).collect()),
        2 => Numbers::Int(each(b, |c| i32::from(i16::from_le_bytes(c)))),
        3 | 6 => Numbers::Int(each(b, i32::from_le_bytes)),
        4 => Numbers::Int(b.iter().map(|v| i32::from(*v)).collect()),
        5 => Numbers::Int(each(b, |c| i32::from(u16::from_le_bytes(c)))),
        32 => Numbers::Single(each(b, f32::from_le_bytes)),
        33 => Numbers::Real(each(b, f64::from_le_bytes)),
        _ => return None,
    })
}

fn numbers(b: &[u8], steps: &[Val<'_>]) -> Option<Numbers> {
    let mut steps = steps.iter().rev();
    let first = steps.next()?;
    if first.get("kind")?.text()? != "ByteArray" {
        return None;
    }
    let mut own = stored(b, first.get("type")?.int()?)?;
    for s in steps {
        let real = |k: &str| s.get(k).and_then(Val::real);
        own = match s.get("kind")?.text()? {
            "FixedPoint" => {
                let by = real("factor").filter(|f| *f != 0.0)?;
                Numbers::Real(own.ints()?.iter().map(|v| f64::from(*v) / by).collect())
            }
            "IntervalQuantization" => {
                let (low, high, n) = (real("min")?, real("max")?, real("numSteps")?);
                let step = (high - low) / (n - 1.0).max(1.0);
                let put = |v: &i32| (low + step * f64::from(*v)) as f32;
                Numbers::Single(own.ints()?.iter().map(put).collect())
            }
            "RunLength" => Numbers::Int(repeated(&own.ints()?)?),
            "Delta" => {
                let from = s.get("origin").and_then(Val::int).unwrap_or(0);
                Numbers::Int(summed(own.ints()?, from as i32))
            }
            "IntegerPacking" => {
                let wide = s.get("byteCount")?.int()? == 1;
                let plain = s.get("isUnsigned").and_then(Val::int) == Some(1);
                let (low, high) = match (wide, plain) {
                    (true, true) => (i32::MIN, 0xFF),
                    (false, true) => (i32::MIN, 0xFFFF),
                    (true, false) => (-0x80, 0x7F),
                    (false, false) => (-0x8000, 0x7FFF),
                };
                Numbers::Int(joined(&own.ints()?, low, high))
            }
            _ => return None,
        };
    }
    Some(own)
}

enum Data<'a> {
    Numbers(Numbers),
    /// 全部的字连在一起，每个从哪儿开始，每一行是第几个。
    Words(&'a str, Vec<i32>, Vec<i32>),
}

impl Data<'_> {
    fn of<'a>(own: &Val<'a>) -> Option<Data<'a>> {
        let b = own.get("data")?.bytes()?;
        let steps = own.get("encoding")?.list();
        let first = steps.first()?;
        if first.get("kind")?.text()? != "StringArray" {
            return Some(Data::Numbers(numbers(b, steps)?));
        }
        let rows = numbers(b, first.get("dataEncoding")?.list())?.ints()?;
        let from = first.get("offsets")?.bytes()?;
        let from = numbers(from, first.get("offsetEncoding")?.list())?.ints()?;
        Some(Data::Words(first.get("stringData")?.text()?, from, rows))
    }

    fn len(&self) -> usize {
        match self {
            Data::Numbers(n) => n.len(),
            Data::Words(_, _, rows) => rows.len(),
        }
    }

    fn put(&self, i: usize, out: &mut String) {
        let _ = match self {
            Data::Numbers(Numbers::Int(v)) => write!(out, "{}", v[i]),
            Data::Numbers(Numbers::Single(v)) => write!(out, "{}", v[i]),
            Data::Numbers(Numbers::Real(v)) => write!(out, "{}", v[i]),
            Data::Words(all, from, rows) => {
                let one = usize::try_from(rows[i]).ok().and_then(|k| {
                    let (a, b) = (*from.get(k)?, *from.get(k + 1)?);
                    all.get(usize::try_from(a).ok()?..usize::try_from(b).ok()?)
                });
                match one {
                    Some(s) => word(s, out),
                    None => out.push('.'),
                }
                Ok(())
            }
        };
    }
}

/// 照 CIF 的规矩写一个字。
fn word(s: &str, out: &mut String) {
    let plain = !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+-/()*:,".contains(&c))
        && !["loop_", "stop_", "global_"]
            .iter()
            .any(|w| s.eq_ignore_ascii_case(w));
    if plain {
        out.push_str(s);
    } else if s.contains(['\n', '\r']) || s.contains('\'') && s.contains('"') {
        // 一行开头的分号会当成结束。
        let s = s.replace("\n;", "\n ;");
        let _ = write!(out, "\n;{s}\n;\n");
    } else {
        let q = if s.contains('\'') { '"' } else { '\'' };
        let _ = write!(out, "{q}{s}{q}");
    }
}

/// 上游用得着的几类。
const KEPT: &str = " entry struct struct_keywords exptl refine reflns cell symmetry space_group \
    entity struct_conf struct_sheet_range em_3d_reconstruction citation pdbx_database_status \
    atom_site ";

fn category(own: &Val<'_>, out: &mut String) -> Option<()> {
    let name = own.get("name")?.text()?.trim_start_matches('_');
    if !KEPT.split_whitespace().any(|k| k == name) {
        return Some(());
    }
    let mut n = usize::try_from(own.get("rowCount")?.int()?).ok()?;
    let mut columns = Vec::new();
    for c in own.get("columns")?.list() {
        let tag = c.get("name")?.text()?;
        let data = Data::of(c.get("data")?)?;
        let mask = c.get("mask").and_then(Data::of);
        let mask = match mask {
            Some(Data::Numbers(Numbers::Int(m))) => m,
            _ => Vec::new(),
        };
        n = n.min(data.len());
        columns.push((tag, data, mask));
    }
    let put = |c: &(&str, Data<'_>, Vec<i32>), i: usize, out: &mut String| match c.2.get(i) {
        Some(1) => out.push('.'),
        Some(2) => out.push('?'),
        _ => c.1.put(i, out),
    };
    if n == 1 {
        for c in &columns {
            let _ = write!(out, "_{name}.{} ", c.0);
            put(c, 0, out);
            out.push('\n');
        }
    } else if n > 1 && !columns.is_empty() {
        out.push_str("loop_\n");
        for c in &columns {
            let _ = writeln!(out, "_{name}.{}", c.0);
        }
        for i in 0..n {
            for c in &columns {
                put(c, i, out);
                out.push(' ');
            }
            out.push('\n');
        }
    }
    out.push_str("#\n");
    Some(())
}

pub(super) fn bcif(b: &[u8]) -> Option<String> {
    let b = open(b)?;
    let all = whole(&b)?;
    let block = all.get("dataBlocks")?.list();
    let parts = |b: &Val<'_>| b.get("categories").map_or(0, |c| c.list().len());
    let block = block.iter().find(|b| parts(b) > 0)?;
    let name = block.get("header").and_then(Val::text).unwrap_or("");
    let name: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    let mut out = format!("data_{name}\n");
    for c in block.get("categories")?.list() {
        category(c, &mut out)?;
    }
    Some(out)
}

/// 常常外面还套了一层 gzip。
fn open(b: &[u8]) -> Option<Cow<'_, [u8]>> {
    if !b.starts_with(&[0x1F, 0x8B]) {
        return Some(Cow::Borrowed(b));
    }
    let mut out = Vec::new();
    let most = flate2::read::MultiGzDecoder::new(b);
    let mut most = std::io::Read::take(most, 2 << 30);
    std::io::Read::read_to_end(&mut most, &mut out).ok()?;
    Some(Cow::Owned(out))
}

// ---- MMTF ----

/// 前面 12 个字节：压法、个数、用到的一个数。
struct Packed<'a> {
    how: u32,
    count: usize,
    by: u32,
    body: &'a [u8],
}

impl<'a> Packed<'a> {
    fn of(own: &Val<'a>) -> Option<Packed<'a>> {
        let b = own.bytes()?;
        let part = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
        let count = part(4)? as usize;
        (count <= MOST).then_some(Packed {
            how: part(0)?,
            count,
            by: part(8)?,
            body: &b[12..],
        })
    }

    fn wide(&self) -> Vec<i32> {
        let own = self.body.as_chunks::<4>().0;
        own.iter().map(|c| i32::from_be_bytes(*c)).collect()
    }

    fn narrow(&self) -> Vec<i32> {
        let own = self.body.as_chunks::<2>().0;
        own.iter()
            .map(|c| i32::from(i16::from_be_bytes(*c)))
            .collect()
    }

    fn tiny(&self) -> Vec<i32> {
        self.body.iter().map(|c| i32::from(*c as i8)).collect()
    }

    fn ints(&self) -> Option<Vec<i32>> {
        let long = |v: &[i32]| joined(v, -0x8000, 0x7FFF);
        let own = match self.how {
            2 => self.tiny(),
            3 | 11 => self.narrow(),
            4 => self.wide(),
            6 | 7 | 9 => repeated(&self.wide())?,
            8 => summed(repeated(&self.wide())?, 0),
            10 => summed(long(&self.narrow()), 0),
            12 | 14 => long(&self.narrow()),
            13 | 15 => joined(&self.tiny(), -0x80, 0x7F),
            _ => return None,
        };
        (own.len() >= self.count).then_some(own)
    }

    fn reals(&self) -> Option<Vec<f32>> {
        if self.how == 1 {
            let own = self.body.as_chunks::<4>().0;
            return Some(own.iter().map(|c| f32::from_be_bytes(*c)).collect());
        }
        let by = if self.by == 0 {
            1.0
        } else {
            f64::from(self.by)
        };
        let own = self.ints()?;
        Some(own.iter().map(|v| (f64::from(*v) / by) as f32).collect())
    }

    /// 每个占一样多的字节，不够的补零。
    fn words(&self) -> Option<Vec<String>> {
        if self.how != 5 || self.by == 0 {
            return None;
        }
        let own = self.body.chunks_exact(self.by as usize);
        Some(
            own.map(|c| String::from_utf8_lossy(c).trim_matches('\0').to_owned())
                .collect(),
        )
    }
}

pub(super) fn mmtf(b: &[u8]) -> Option<String> {
    let b = open(b)?;
    let all = whole(&b)?;
    let packed = |k: &str| all.get(k).and_then(Packed::of);
    let reals = |k: &str| packed(k).and_then(|p| p.reals());
    let ints = |k: &str| match all.get(k) {
        Some(Val::List(l)) => l.iter().map(|v| v.int().map(|v| v as i32)).collect(),
        Some(own) => Packed::of(own).and_then(|p| p.ints()),
        None => None,
    };
    let text = |k: &str| all.get(k).and_then(Val::text).unwrap_or("");
    let (x, y, z) = (
        reals("xCoordList")?,
        reals("yCoordList")?,
        reals("zCoordList")?,
    );
    let kinds = ints("groupTypeList")?;
    let numbers = ints("groupIdList")?;
    let groups = all.get("groupList")?.list();
    let names = |k: &str| packed(k).and_then(|p| p.words()).unwrap_or_default();
    let (ids, said) = (names("chainIdList"), names("chainNameList"));
    let per_chain = ints("groupsPerChain")?;
    let per_model = ints("chainsPerModel").unwrap_or_else(|| vec![per_chain.len() as i32]);
    let (b_factor, full) = (reals("bFactorList"), reals("occupancyList"));
    let (serial, order) = (ints("atomIdList"), ints("sequenceIndexList"));
    let (alt, code) = (ints("altLocList"), ints("insCodeList"));

    let id: String = text("structureId")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let mut out = format!("data_{id}\n");
    let mut item = |tag: &str, v: &str| {
        if !v.is_empty() {
            let _ = write!(out, "_{tag} ");
            word(v, &mut out);
            out.push('\n');
        }
    };
    item("entry.id", &id);
    item("struct.title", text("title"));
    item("symmetry.space_group_name_H-M", text("spaceGroup"));
    let method = all
        .get("experimentalMethods")
        .and_then(|m| m.list().first());
    item("exptl.method", method.and_then(Val::text).unwrap_or(""));
    let given = text("depositionDate");
    item("pdbx_database_status.recvd_initial_deposition_date", given);
    if let Some(r) = all.get("resolution").and_then(Val::real) {
        item("refine.ls_d_res_high", &format!("{:.2}", r));
    }
    let cell = all.get("unitCell").map_or(&[][..], |c| c.list());
    let tags = [
        "length_a",
        "length_b",
        "length_c",
        "angle_alpha",
        "angle_beta",
        "angle_gamma",
    ];
    if cell.len() == 6 {
        for (t, v) in tags.iter().zip(cell) {
            item(&format!("cell.{t}"), &format!("{:.3}", v.real()?));
        }
    }
    out.push_str("loop_\n");
    for t in [
        "group_PDB",
        "id",
        "type_symbol",
        "label_atom_id",
        "label_alt_id",
        "label_comp_id",
        "label_asym_id",
        "auth_asym_id",
        "label_seq_id",
        "auth_seq_id",
        "pdbx_PDB_ins_code",
        "Cartn_x",
        "Cartn_y",
        "Cartn_z",
        "occupancy",
        "B_iso_or_equiv",
        "pdbx_formal_charge",
        "pdbx_PDB_model_num",
    ] {
        let _ = writeln!(out, "_atom_site.{t}");
    }
    let letter = |own: &Option<Vec<i32>>, i: usize, out: &mut String| {
        let c = own
            .as_ref()
            .and_then(|v| v.get(i))
            .and_then(|c| u8::try_from(*c).ok());
        match c.filter(u8::is_ascii_alphanumeric) {
            Some(c) => out.push(char::from(c)),
            None => out.push('.'),
        }
        out.push(' ');
    };
    let (mut chain, mut group, mut atom) = (0usize, 0usize, 0usize);
    for (model, chains) in per_model.iter().enumerate() {
        for _ in 0..*chains {
            for _ in 0..*per_chain.get(chain)? {
                let kind = groups.get(usize::try_from(*kinds.get(group)?).ok()?)?;
                let (atoms, what) = (
                    kind.get("atomNameList")?.list(),
                    kind.get("elementList")?.list(),
                );
                let charge = kind.get("formalChargeList").map_or(&[][..], |c| c.list());
                let name = kind.get("groupName").and_then(Val::text).unwrap_or("UNK");
                let own = kind.get("chemCompType").and_then(Val::text).unwrap_or("");
                let own = own.to_ascii_uppercase();
                let long = own.contains("LINKING") && !own.contains("SACCHARIDE");
                for (k, a) in atoms.iter().enumerate() {
                    out.push_str(if long { "ATOM " } else { "HETATM " });
                    let n = serial.as_ref().and_then(|s| s.get(atom));
                    let _ = write!(out, "{} ", n.map_or(atom as i32 + 1, |n| *n));
                    word(what.get(k).and_then(Val::text).unwrap_or("X"), &mut out);
                    out.push(' ');
                    word(a.text().unwrap_or("X"), &mut out);
                    out.push(' ');
                    letter(&alt, atom, &mut out);
                    word(name, &mut out);
                    out.push(' ');
                    let id = ids.get(chain).map_or("A", |s| s);
                    word(id, &mut out);
                    out.push(' ');
                    word(said.get(chain).map_or(id, |s| s), &mut out);
                    match order
                        .as_ref()
                        .and_then(|o| o.get(group))
                        .filter(|o| **o >= 0)
                    {
                        Some(o) => _ = write!(out, " {} ", o + 1),
                        None => out.push_str(" . "),
                    }
                    let _ = write!(out, "{} ", numbers.get(group)?);
                    letter(&code, group, &mut out);
                    let (x, y, z) = (x.get(atom)?, y.get(atom)?, z.get(atom)?);
                    let more = |v: &Option<Vec<f32>>, or: f32| {
                        *v.as_ref().and_then(|v| v.get(atom)).unwrap_or(&or)
                    };
                    let (full, b) = (more(&full, 1.0), more(&b_factor, 0.0));
                    let charge = charge.get(k).and_then(Val::int).unwrap_or(0);
                    let _ = writeln!(
                        out,
                        "{x:.3} {y:.3} {z:.3} {full:.2} {b:.2} {charge} {}",
                        model + 1
                    );
                    atom += 1;
                }
                group += 1;
            }
            chain += 1;
        }
    }
    (atom > 0).then_some(out)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn text(s: &str) -> Vec<u8> {
        let mut o = match s.len() {
            n @ 0..32 => vec![0xA0 | n as u8],
            n => vec![0xD9, n as u8],
        };
        o.extend(s.bytes());
        o
    }

    fn map(all: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut o = vec![0xDE, 0, all.len() as u8];
        for (k, v) in all {
            o.extend(text(k));
            o.extend(v);
        }
        o
    }

    fn list(all: &[Vec<u8>]) -> Vec<u8> {
        let mut o = vec![0xDC, 0, all.len() as u8];
        o.extend(all.concat());
        o
    }

    fn bytes(b: &[u8]) -> Vec<u8> {
        [&[0xC5, (b.len() >> 8) as u8, b.len() as u8][..], b].concat()
    }

    fn int(v: i32) -> Vec<u8> {
        [&[0xD2][..], &v.to_be_bytes()].concat()
    }

    fn step(kind: &str, more: &[(&str, i32)]) -> Vec<u8> {
        let mut all = vec![("kind", text(kind))];
        all.extend(more.iter().map(|(k, v)| (*k, int(*v))));
        map(&all)
    }

    fn data(b: &[u8], steps: &[Vec<u8>]) -> Vec<u8> {
        map(&[("data", bytes(b)), ("encoding", list(steps))])
    }

    fn little(v: &[i32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// 一个水分子旁边一个甘氨酸的骨架。
    pub fn small_bcif() -> Vec<u8> {
        let raw = || step("ByteArray", &[("type", 3)]);
        let words = |all: &str, from: &[i32], rows: &[i32]| {
            let own = map(&[
                ("kind", text("StringArray")),
                ("dataEncoding", list(&[step("ByteArray", &[("type", 1)])])),
                ("stringData", text(all)),
                (
                    "offsetEncoding",
                    list(&[step("Delta", &[("origin", 0)]), raw()]),
                ),
                ("offsets", bytes(&little(from))),
            ]);
            let rows: Vec<u8> = rows.iter().map(|v| *v as u8).collect();
            data(&rows, &[own])
        };
        let place = |v: &[i32]| {
            let mut last = 0;
            let mut packed = Vec::new();
            for v in v {
                let mut d = v - last;
                last = *v;
                while d >= 0x7FFF {
                    packed.push(0x7FFFi16);
                    d -= 0x7FFF;
                }
                while d <= -0x8000 {
                    packed.push(-0x8000);
                    d += 0x8000;
                }
                packed.push(d as i16);
            }
            let b: Vec<u8> = packed.iter().flat_map(|v| v.to_le_bytes()).collect();
            data(
                &b,
                &[
                    step("FixedPoint", &[("factor", 1000)]),
                    step("Delta", &[("origin", 0)]),
                    step("IntegerPacking", &[("byteCount", 2), ("isUnsigned", 0)]),
                    step("ByteArray", &[("type", 2)]),
                ],
            )
        };
        let own = |name: &str, d: Vec<u8>, mask: Vec<u8>| {
            map(&[("name", text(name)), ("data", d), ("mask", mask)])
        };
        let nil = || vec![0xC0];
        let mask = data(&[0, 0, 0, 0, 1], &[step("ByteArray", &[("type", 4)])]);
        let seq = data(&little(&[7, 4, 0, 1]), &[step("RunLength", &[]), raw()]);
        let atoms = list(&[
            own(
                "group_PDB",
                words("ATOMHETATM", &[0, 4, 6], &[0, 0, 0, 0, 1]),
                nil(),
            ),
            own(
                "id",
                data(&little(&[1, 1, 1, 1, 1]), &[step("Delta", &[]), raw()]),
                nil(),
            ),
            own(
                "type_symbol",
                words("NCO", &[0, 1, 1, 1], &[0, 1, 1, 2, 2]),
                nil(),
            ),
            own(
                "label_atom_id",
                words("NCACO", &[0, 1, 2, 1, 1], &[0, 1, 2, 3, 3]),
                nil(),
            ),
            own(
                "label_comp_id",
                words("GLYHOH", &[0, 3, 3], &[0, 0, 0, 0, 1]),
                nil(),
            ),
            own(
                "label_asym_id",
                words("AB", &[0, 1, 1], &[0, 0, 0, 0, 1]),
                nil(),
            ),
            own("label_seq_id", seq, mask),
            own("Cartn_x", place(&[0, 1458, 2009, 1251, 40_000]), nil()),
            own("Cartn_y", place(&[0, 0, 1420, 2390, -40_000]), nil()),
            own("Cartn_z", place(&[0, 0, 0, 0, 5]), nil()),
        ]);
        let cell = list(&[own(
            "length_a",
            data(
                &50.5f32.to_le_bytes(),
                &[step("ByteArray", &[("type", 32)])],
            ),
            nil(),
        )]);
        let part = |name: &str, n: i32, c: Vec<u8>| {
            map(&[("name", text(name)), ("rowCount", int(n)), ("columns", c)])
        };
        let title = list(&[own("title", words("It's\u{4e00}", &[0, 7], &[0]), nil())]);
        map(&[
            ("version", text("0.3.0")),
            (
                "dataBlocks",
                list(&[map(&[
                    ("header", text("1ABC")),
                    (
                        "categories",
                        list(&[
                            part("_struct", 1, title),
                            part("_cell", 1, cell),
                            part("_atom_site", 5, atoms),
                        ]),
                    ),
                ])]),
            ),
        ])
    }

    pub fn small_mmtf() -> Vec<u8> {
        let head = |how: i32, n: i32, by: i32, b: &[u8]| {
            let all = [
                &how.to_be_bytes()[..],
                &n.to_be_bytes(),
                &by.to_be_bytes(),
                b,
            ];
            bytes(&all.concat())
        };
        let big = |v: &[i32]| -> Vec<u8> { v.iter().flat_map(|v| v.to_be_bytes()).collect() };
        let short = |v: &[i16]| -> Vec<u8> { v.iter().flat_map(|v| v.to_be_bytes()).collect() };
        let words = |all: &[&str]| list(&all.iter().map(|s| text(s)).collect::<Vec<_>>());
        let group = |name: &str, kind: &str, atoms: &[&str], what: &[&str]| {
            map(&[
                ("groupName", text(name)),
                ("chemCompType", text(kind)),
                ("atomNameList", words(atoms)),
                ("elementList", words(what)),
                ("formalChargeList", list(&vec![int(0); atoms.len()])),
            ])
        };
        map(&[
            ("structureId", text("9XYZ")),
            ("title", text("小样")),
            (
                "xCoordList",
                head(10, 5, 1000, &short(&[0, 1458, 551, -758, 0x7FFF, 5982])),
            ),
            (
                "yCoordList",
                head(10, 5, 1000, &short(&[0, 0, 1420, 970, 10])),
            ),
            ("zCoordList", head(10, 5, 1000, &short(&[0, 0, 0, 0, 0]))),
            ("atomIdList", head(8, 5, 0, &big(&[1, 5]))),
            ("altLocList", head(6, 5, 0, &big(&[0, 5]))),
            ("occupancyList", head(9, 5, 100, &big(&[100, 5]))),
            ("groupIdList", head(8, 2, 0, &big(&[7, 1, 100, 1]))),
            ("groupTypeList", head(4, 2, 0, &big(&[0, 1]))),
            ("chainIdList", head(5, 2, 4, b"A\0\0\0B\0\0\0")),
            ("groupsPerChain", list(&[int(1), int(1)])),
            ("chainsPerModel", list(&[int(2)])),
            (
                "groupList",
                list(&[
                    group(
                        "GLY",
                        "PEPTIDE LINKING",
                        &["N", "CA", "C", "O"],
                        &["N", "C", "C", "O"],
                    ),
                    group("HOH", "NON-POLYMER", &["O"], &["O"]),
                ]),
            ),
        ])
    }

    #[test]
    fn columns_come_apart() {
        let t = bcif(&small_bcif()).unwrap();
        assert!(t.contains("_struct.title \"It's\u{4e00}\"\n"), "{t}");
        assert!(t.contains("_cell.length_a 50.5\n"), "{t}");
        assert!(t.contains("\nATOM 2 C CA GLY A 7 1.458 0 0 \n"), "{t}");
        assert!(t.contains("\nHETATM 5 O O HOH B . 40 -40 0.005 \n"), "{t}");
        assert!(bcif(b"\x81\xa1a\x01").is_none());
        let t = mmtf(&small_mmtf()).unwrap();
        assert!(t.contains("_struct.title '小样'\n"), "{t}");
        assert!(
            t.contains("\nATOM 3 C C . GLY A A . 7 . 2.009 1.420 0.000 1.00 0.00 0 1\n"),
            "{t}"
        );
        assert!(
            t.contains("\nHETATM 5 O O . HOH B B . 107 . 40.000 2.400 "),
            "{t}"
        );
    }
}
