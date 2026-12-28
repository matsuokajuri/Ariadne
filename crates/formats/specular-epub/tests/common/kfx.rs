//! A writer of small KFX books, for tests here and in specular-decode.
#![allow(dead_code)]

/// A value of a fragment.
#[derive(Clone)]
pub enum V {
    Int(i64),
    /// Thousandths.
    Milli(i64),
    Str(String),
    /// A shared symbol, and one of the book's own.
    Sym(u32),
    Own(&'static str),
    List(Vec<V>),
    Struct(Vec<(u32, V)>),
}
use V::*;

pub fn s(t: &str) -> V {
    Str(t.into())
}

/// The number of the first of the book's own symbols.
pub const FIRST: u32 = 861;

pub struct Kfx {
    names: Vec<&'static str>,
    first: u32,
    pub index: Vec<u8>,
    body: Vec<u8>,
}

fn var(n: usize, out: &mut Vec<u8>) {
    for shift in [21, 14, 7] {
        if n >> shift != 0 {
            out.push((n >> shift & 0x7F) as u8);
        }
    }
    out.push(n as u8 | 0x80);
}

fn put(kind: u8, body: &[u8], out: &mut Vec<u8>) {
    if body.len() < 14 && !(kind == 13 && body.len() == 1) {
        out.push(kind << 4 | body.len() as u8);
    } else {
        out.push(kind << 4 | 14);
        var(body.len(), out);
    }
    out.extend(body);
}

fn digits(n: u64) -> Vec<u8> {
    let b = n.to_be_bytes();
    b[b.iter().take_while(|b| **b == 0).count()..].to_vec()
}

impl Kfx {
    pub fn new(first: u32) -> Kfx {
        Kfx {
            names: Vec::new(),
            first,
            index: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn own(&mut self, name: &'static str) -> u32 {
        let n = self.names.iter().position(|n| *n == name);
        let n = n.unwrap_or_else(|| {
            self.names.push(name);
            self.names.len() - 1
        });
        self.first + n as u32
    }

    fn ion(&mut self, v: &V, out: &mut Vec<u8>) {
        match v {
            Int(n) => put(if *n < 0 { 3 } else { 2 }, &digits(n.unsigned_abs()), out),
            Milli(n) => {
                let mut b = vec![0xC3];
                let mut d = digits(n.unsigned_abs());
                if d.first().is_some_and(|b| b & 0x80 != 0) {
                    d.insert(0, 0);
                }
                if *n < 0 {
                    d[0] |= 0x80;
                }
                b.extend(d);
                put(5, &b, out);
            }
            Str(t) => put(8, t.as_bytes(), out),
            Sym(n) => put(7, &digits(u64::from(*n)), out),
            Own(n) => {
                let n = self.own(n);
                put(7, &digits(u64::from(n)), out);
            }
            List(all) => {
                let mut b = Vec::new();
                all.iter().for_each(|v| self.ion(v, &mut b));
                put(11, &b, out);
            }
            Struct(all) => {
                let mut b = Vec::new();
                for (k, v) in all {
                    var(*k as usize, &mut b);
                    self.ion(v, &mut b);
                }
                put(13, &b, out);
            }
        }
    }

    fn whole(&mut self, v: &V) -> Vec<u8> {
        let mut out = vec![0xE0, 1, 0, 0xEA];
        self.ion(v, &mut out);
        out
    }

    pub fn raw(&mut self, kind: u32, name: u32, drm: i64, body: &[u8]) {
        let info = self.whole(&Struct(vec![(410, Int(0)), (411, Int(drm))]));
        let mut d = b"ENTY\x01\0".to_vec();
        d.extend((10 + info.len() as u32).to_le_bytes());
        d.extend(info);
        d.extend(body);
        self.index.extend(name.to_le_bytes());
        self.index.extend(kind.to_le_bytes());
        self.index.extend((self.body.len() as u64).to_le_bytes());
        self.index.extend((d.len() as u64).to_le_bytes());
        self.body.extend(d);
    }

    pub fn part(&mut self, kind: u32, name: &'static str, v: V) {
        let body = self.whole(&v);
        let name = match name {
            "" => 348,
            n => self.own(n),
        };
        self.raw(kind, name, 0, &body);
    }

    /// A section called `name` showing `story`, more said of its template.
    pub fn section(&mut self, name: &'static str, story: &'static str, more: Vec<(u32, V)>) {
        let mut t = vec![(176, Own(story))];
        t.extend(more);
        if !t.iter().any(|f| f.0 == 159) {
            t.push((159, Sym(269)));
        }
        let t = List(vec![Struct(t)]);
        self.part(260, name, Struct(vec![(174, Own(name)), (141, t)]));
    }

    pub fn story(&mut self, name: &'static str, all: Vec<V>) {
        self.part(259, name, Struct(vec![(176, Own(name)), (146, List(all))]));
    }

    pub fn order(&mut self, sections: &[&'static str], more: Vec<(u32, V)>) {
        let all = sections.iter().map(|s| Own(s)).collect();
        let order = Struct(vec![(178, Sym(351)), (170, List(all))]);
        let mut v = vec![(169, List(vec![order]))];
        v.extend(more);
        self.part(538, "", Struct(v));
    }

    pub fn finish(mut self, drm: i64, shared: u32) -> Vec<u8> {
        let import = Struct(vec![
            (4, s("YJ_symbols")),
            (5, Int(10)),
            (8, Int(shared.into())),
        ]);
        let names = self.names.iter().map(|n| s(n)).collect();
        let own = self.whole(&Struct(vec![(6, List(vec![import])), (7, List(names))]));
        // The header says where it ends: made again until the lengths are right.
        let mut info = Vec::new();
        for _ in 0..4 {
            let at = 18 + info.len() as i64 + 100;
            info = self.whole(&Struct(vec![
                (409, s("CR!TEST")),
                (410, Int(0)),
                (411, Int(drm)),
                (412, Int(4096)),
                (413, Int(at)),
                (414, Int(self.index.len() as i64)),
                (415, Int(at + self.index.len() as i64)),
                (416, Int(own.len() as i64)),
            ]));
        }
        let head = 18 + info.len() + 100 + self.index.len() + own.len();
        let mut d = b"CONT\x02\0".to_vec();
        d.extend((head as u32).to_le_bytes());
        d.extend(18u32.to_le_bytes());
        d.extend((info.len() as u32).to_le_bytes());
        d.extend(info);
        d.extend([0; 100]);
        d.extend(self.index);
        d.extend(own);
        d.extend(self.body);
        d
    }
}
