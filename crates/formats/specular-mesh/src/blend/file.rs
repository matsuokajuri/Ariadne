//! Blender's file: blocks of memory as the program held them, and a table (`DNA1`) of what
//! the fields of every structure were called and where they were. Everything is looked up by
//! name, so a file of any version reads the same way.

use std::collections::HashMap;

use crate::{Result, bad};

struct Field {
    kind: usize,
    /// How many `*` stand before the name.
    pointer: bool,
    count: usize,
    at: usize,
}

struct Struct {
    kind: usize,
    fields: HashMap<String, Field>,
}

#[derive(Clone, Copy)]
struct Block {
    code: [u8; 4],
    at: usize,
    len: usize,
    kind: usize,
    count: usize,
    /// The datablock it belongs to (its own number for a datablock).
    owner: usize,
}

pub(super) struct File<'a> {
    b: &'a [u8],
    wide: usize,
    big: bool,
    pub version: u32,
    types: Vec<String>,
    sizes: Vec<usize>,
    structs: Vec<Struct>,
    of: HashMap<usize, usize>,
    blocks: Vec<Block>,
    /// Memory of a datablock: addresses are used again by others.
    own: HashMap<(usize, u64), usize>,
    ids: HashMap<u64, usize>,
}

/// One structure in the file.
#[derive(Clone, Copy)]
pub(super) struct View<'f, 'a> {
    f: &'f File<'a>,
    kind: usize,
    pub at: usize,
    owner: usize,
}

pub(super) fn is_blend(b: &[u8]) -> bool {
    b.starts_with(b"BLENDER")
}

impl<'a> File<'a> {
    pub fn open(b: &'a [u8]) -> Result<File<'a>> {
        let digits = |r: std::ops::Range<usize>| {
            let own = b.get(r).and_then(|d| str::from_utf8(d).ok());
            own.and_then(|d| d.parse::<u32>().ok())
        };
        let Some(sign) = b.get(7).filter(|_| is_blend(b)) else {
            return bad("not a Blender file");
        };
        // From Blender 5 on the header says how long it is.
        let long = sign.is_ascii_digit();
        let (mut at, wide, big, version) = match long {
            true => {
                let size = digits(7..9).unwrap_or(17) as usize;
                (size, 8, b.get(12) == Some(&b'V'), digits(13..17))
            }
            false => {
                let wide = if *sign == b'-' { 8 } else { 4 };
                (12, wide, b.get(8) == Some(&b'V'), digits(9..12))
            }
        };
        let mut f = File {
            b,
            wide,
            big,
            version: version.unwrap_or(0),
            types: Vec::new(),
            sizes: Vec::new(),
            structs: Vec::new(),
            of: HashMap::new(),
            blocks: Vec::new(),
            own: HashMap::new(),
            ids: HashMap::new(),
        };
        let mut names = None;
        let mut owner = 0;
        loop {
            let head = if long { 32 } else { 16 + wide };
            let Some(h) = b.get(at..at + head) else { break };
            let code = [h[0], h[1], h[2], h[3]];
            let (len, old, kind, count) = match long {
                true => (f.long(h, 16), f.long(h, 8), f.int(h, 4), f.long(h, 24)),
                false => (
                    u64::from(f.int(h, 4)),
                    f.address(h, 8),
                    f.int(h, 8 + wide),
                    u64::from(f.int(h, 12 + wide)),
                ),
            };
            let body = at + head;
            let len = usize::try_from(len).unwrap_or(usize::MAX);
            let end = body.saturating_add(len);
            if &code == b"ENDB" || end > b.len() {
                break;
            }
            at = end;
            if &code == b"DNA1" {
                names = Some(body..end);
                continue;
            }
            let i = f.blocks.len();
            // Two letters and two zeros: a datablock (`ID` itself: one of another file).
            let first = code[2] == 0 && code[3] == 0;
            if first || &code != b"DATA" {
                owner = i;
            }
            if first {
                f.ids.entry(old).or_insert(i);
            } else {
                f.own.entry((owner, old)).or_insert(i);
            }
            f.blocks.push(Block {
                code,
                at: body,
                len,
                kind: kind as usize,
                count: count as usize,
                owner,
            });
        }
        let Some(names) = names.and_then(|r| b.get(r)) else {
            return bad("a Blender file without its table of names");
        };
        if f.learn(names).is_none() {
            return bad("a Blender file whose table of names is damaged");
        }
        Ok(f)
    }

    /// The table: names, types, their sizes, and which of both make up each structure.
    fn learn(&mut self, d: &[u8]) -> Option<()> {
        let mut at = 4usize;
        let mut words = |sign: &[u8]| -> Option<Vec<String>> {
            at = at.next_multiple_of(4);
            (d.get(at..at + 4)? == sign).then_some(())?;
            let n = self.int(d.get(at + 4..at + 8)?, 0) as usize;
            at += 8;
            let mut out = Vec::new();
            for _ in 0..n {
                let rest = d.get(at..)?;
                let end = rest.iter().position(|c| *c == 0)?;
                out.push(String::from_utf8_lossy(&rest[..end]).into_owned());
                at += end + 1;
            }
            Some(out)
        };
        let names = words(b"NAME")?;
        let types = words(b"TYPE")?;
        at = at.next_multiple_of(4) + 4;
        let mut sizes = Vec::new();
        for i in 0..types.len() {
            sizes.push(self.short(d.get(at + i * 2..at + i * 2 + 2)?, 0) as usize);
        }
        at = (at + types.len() * 2).next_multiple_of(4) + 4;
        let n = self.int(d.get(at..at + 4)?, 0) as usize;
        at += 4;
        let mut structs = Vec::new();
        let mut of = HashMap::new();
        for i in 0..n {
            let mut two = || {
                let own = d.get(at..at + 4)?;
                at += 4;
                Some((self.short(own, 0) as usize, self.short(own, 2) as usize))
            };
            let (kind, fields) = two()?;
            let mut own = Struct {
                kind,
                fields: HashMap::new(),
            };
            let mut place = 0;
            for _ in 0..fields {
                let (kind, name) = two()?;
                let name = names.get(name)?;
                let pointer = name.starts_with(['*', '(']);
                let bare = name.trim_start_matches(['*', '(']);
                let bare = bare.split(['[', ')']).next()?;
                let count = name.split('[').skip(1).map(|n| {
                    let n = n.trim_end_matches(']');
                    n.parse::<usize>().unwrap_or(1)
                });
                let count = count.product::<usize>();
                let size = if pointer {
                    self.wide
                } else {
                    *sizes.get(kind)?
                };
                own.fields.insert(
                    bare.to_owned(),
                    Field {
                        kind,
                        pointer,
                        count,
                        at: place,
                    },
                );
                place = place.checked_add(size.checked_mul(count)?)?;
            }
            structs.push(own);
            of.insert(kind, i);
        }
        self.types = types;
        self.sizes = sizes;
        self.structs = structs;
        self.of = of;
        Some(())
    }

    pub fn short(&self, b: &[u8], at: usize) -> u16 {
        let v = [b[at], b[at + 1]];
        match self.big {
            true => u16::from_be_bytes(v),
            false => u16::from_le_bytes(v),
        }
    }

    pub fn int(&self, b: &[u8], at: usize) -> u32 {
        let v = [b[at], b[at + 1], b[at + 2], b[at + 3]];
        match self.big {
            true => u32::from_be_bytes(v),
            false => u32::from_le_bytes(v),
        }
    }

    pub fn real(&self, b: &[u8], at: usize) -> f32 {
        f32::from_bits(self.int(b, at))
    }

    fn long(&self, b: &[u8], at: usize) -> u64 {
        let (a, b) = (u64::from(self.int(b, at)), u64::from(self.int(b, at + 4)));
        match self.big {
            true => a << 32 | b,
            false => b << 32 | a,
        }
    }

    fn address(&self, b: &[u8], at: usize) -> u64 {
        match self.wide {
            8 => self.long(b, at),
            _ => u64::from(self.int(b, at)),
        }
    }

    /// All datablocks of a kind: `OB`, `SC`, …
    pub fn ids(&self, code: &[u8; 2]) -> impl Iterator<Item = View<'_, 'a>> {
        let own = |b: &&Block| b.code == [code[0], code[1], 0, 0];
        self.blocks.iter().filter(own).map(|b| self.view(b))
    }

    pub fn first(&self, code: &[u8; 4]) -> Option<View<'_, 'a>> {
        self.blocks
            .iter()
            .find(|b| b.code == *code)
            .map(|b| self.view(b))
    }

    fn view(&self, b: &Block) -> View<'_, 'a> {
        View {
            f: self,
            kind: b.kind,
            at: b.at,
            owner: b.owner,
        }
    }

    pub fn size(&self, name: &str) -> Option<usize> {
        let kind = self.types.iter().position(|t| t == name)?;
        self.sizes.get(kind).copied()
    }

    /// How long a structure is, and where a field of it is.
    pub fn place(&self, name: &str, field: &str) -> Option<(usize, usize)> {
        let kind = self.types.iter().position(|t| t == name)?;
        let own = self.structs.get(*self.of.get(&kind)?)?;
        let at = field.split('|').find_map(|n| own.fields.get(n))?.at;
        Some((*self.sizes.get(kind)?, at))
    }
}

impl<'f, 'a> View<'f, 'a> {
    /// `a|b`: what it was called at one time or another.
    fn field(&self, names: &str) -> Option<&'f Field> {
        let own = self.f.structs.get(self.kind)?;
        names.split('|').find_map(|n| own.fields.get(n))
    }

    pub fn has(&self, names: &str) -> bool {
        self.field(names).is_some()
    }

    pub fn nums(&self, names: &str) -> Vec<f64> {
        let Some(field) = self.field(names).filter(|f| !f.pointer) else {
            return Vec::new();
        };
        let f = self.f;
        let kind = f.types.get(field.kind).map_or("", String::as_str);
        let size = f.sizes.get(field.kind).copied().unwrap_or(0);
        let from = self.at + field.at;
        let read = |i: usize| -> Option<f64> {
            let b = f.b.get(from + i * size..from + (i + 1) * size)?;
            Some(match (kind, size) {
                ("float", 4) => f64::from(f.real(b, 0)),
                ("double", 8) => f64::from_bits(f.long(b, 0)),
                (k, 1) if k.starts_with('u') => f64::from(b[0]),
                (_, 1) => f64::from(b[0] as i8),
                (k, 2) if k.starts_with('u') => f64::from(f.short(b, 0)),
                (_, 2) => f64::from(f.short(b, 0) as i16),
                (k, 4) if k.starts_with('u') => f64::from(f.int(b, 0)),
                (_, 4) => f64::from(f.int(b, 0) as i32),
                (_, 8) => f.long(b, 0) as i64 as f64,
                _ => return None,
            })
        };
        (0..field.count.min(4096)).map_while(read).collect()
    }

    pub fn num(&self, names: &str) -> f64 {
        self.nums(names).first().copied().unwrap_or(0.0)
    }

    pub fn int(&self, names: &str) -> i64 {
        self.num(names) as i64
    }

    /// Whether a field holds floating-point numbers.
    pub fn is_real(&self, names: &str) -> bool {
        let kind = self.field(names).and_then(|f| self.f.types.get(f.kind));
        kind.is_some_and(|k| k == "float")
    }

    pub fn three(&self, names: &str) -> Option<[f64; 3]> {
        let v = self.nums(names);
        v.first_chunk().copied()
    }

    /// Letters held in the structure itself.
    pub fn word(&self, names: &str) -> String {
        let Some(field) = self.field(names).filter(|f| !f.pointer) else {
            return String::new();
        };
        let from = self.at + field.at;
        let own = self.f.b.get(from..from + field.count).unwrap_or_default();
        let own = own.split(|c| *c == 0).next().unwrap_or_default();
        String::from_utf8_lossy(own).into_owned()
    }

    /// The name of a datablock, without the two letters of its kind.
    pub fn title(&self) -> String {
        let own = self.own("id").unwrap_or(*self).word("name");
        own.get(2..).unwrap_or("").to_owned()
    }

    /// The two letters.
    pub fn code(&self) -> String {
        let own = self.own("id").unwrap_or(*self).word("name");
        own.get(..2).unwrap_or("").to_owned()
    }

    /// A structure inside this one.
    pub fn own(&self, names: &str) -> Option<View<'f, 'a>> {
        let field = self.field(names).filter(|f| !f.pointer)?;
        Some(View {
            f: self.f,
            kind: *self.f.of.get(&field.kind)?,
            at: self.at + field.at,
            owner: self.owner,
        })
    }

    /// The structures of an array inside this one.
    pub fn items(&self, names: &str) -> Vec<View<'f, 'a>> {
        let (Some(first), Some(field)) = (self.own(names), self.field(names)) else {
            return Vec::new();
        };
        let size = self.f.sizes.get(field.kind).copied().unwrap_or(0);
        (0..field.count.min(4096))
            .map(|i| View {
                at: first.at + i * size,
                ..first
            })
            .collect()
    }

    /// What the pointers of an array inside this one lead to.
    pub fn pins(&self, names: &str) -> Vec<Option<View<'f, 'a>>> {
        let Some(field) = self.field(names).filter(|f| f.pointer) else {
            return Vec::new();
        };
        let wide = self.f.wide;
        (0..field.count.min(4096))
            .map(|i| {
                let from = self.at + field.at + i * wide;
                let own = self.f.b.get(from..from + wide)?;
                self.block(self.f.address(own, 0)).map(|b| self.f.view(b))
            })
            .collect()
    }

    fn block(&self, address: u64) -> Option<&'f Block> {
        if address == 0 {
            return None;
        }
        let own = self.f.own.get(&(self.owner, address));
        own.or_else(|| self.f.ids.get(&address))
            .map(|i| &self.f.blocks[*i])
    }

    fn address(&self, names: &str) -> Option<(u64, &'f Field)> {
        let field = self.field(names).filter(|f| f.pointer)?;
        let own = self.f.b.get(self.at + field.at..)?.get(..self.f.wide)?;
        Some((self.f.address(own, 0), field))
    }

    /// Whether a pointer is set, wherever it leads.
    pub fn set(&self, names: &str) -> bool {
        self.address(names).is_some_and(|a| a.0 != 0)
    }

    /// All structures a pointer leads to.
    pub fn each(&self, names: &str) -> Vec<View<'f, 'a>> {
        let Some((address, field)) = self.address(names) else {
            return Vec::new();
        };
        let Some(b) = self.block(address) else {
            return Vec::new();
        };
        let size = |kind: usize| {
            let own = self.f.structs.get(kind)?;
            self.f.sizes.get(own.kind).copied().filter(|n| *n > 0)
        };
        // What the block says it holds; for bare memory, what the field says.
        let told = self.f.of.get(&field.kind).copied();
        let fits = |k: &usize| size(*k).is_some_and(|n| n * b.count.max(1) <= b.len);
        let kind = Some(b.kind).filter(|k| *k > 1 || told.is_none());
        let Some(kind) = kind.filter(fits).or(told) else {
            return Vec::new();
        };
        let Some(size) = size(kind) else {
            return Vec::new();
        };
        (0..b.count.max(1).min(b.len / size))
            .map(|i| View {
                f: self.f,
                kind,
                at: b.at + i * size,
                owner: b.owner,
            })
            .collect()
    }

    /// What a pointer leads to in the memory of another datablock.
    pub fn within(&self, names: &str, other: &View<'f, 'a>) -> Option<View<'f, 'a>> {
        let own = self.f.own.get(&(other.owner, self.address(names)?.0))?;
        Some(self.f.view(&self.f.blocks[*own]))
    }

    pub fn to(&self, names: &str) -> Option<View<'f, 'a>> {
        self.each(names).first().copied()
    }

    /// The bare memory a pointer leads to.
    pub fn raw(&self, names: &str) -> Option<&'a [u8]> {
        let b = self.block(self.address(names)?.0)?;
        self.f.b.get(b.at..b.at + b.len)
    }

    /// The structures of a list.
    pub fn list(&self, names: &str) -> Vec<View<'f, 'a>> {
        let mut out: Vec<View<'f, 'a>> = Vec::new();
        let Some(list) = self.own(names) else {
            return out;
        };
        let mut next = list.address("first").map(|a| a.0);
        while let Some(b) = next.and_then(|a| self.block(a)) {
            if out.len() >= self.f.blocks.len() || out.first().is_some_and(|o| o.at == b.at) {
                break;
            }
            out.push(self.f.view(b));
            // Whatever is in a list begins with the address of the next.
            let own = self.f.b.get(b.at..b.at + self.f.wide);
            next = own.map(|own| self.f.address(own, 0));
        }
        out
    }

    /// What an array of pointers leads to.
    pub fn many(&self, names: &str) -> Vec<Option<View<'f, 'a>>> {
        let raw = self.raw(names).unwrap_or_default();
        raw.chunks_exact(self.f.wide)
            .map(|p| self.block(self.f.address(p, 0)).map(|b| self.f.view(b)))
            .collect()
    }

    pub fn file(&self) -> &'f File<'a> {
        self.f
    }
}
