//! Binary Ion 1.0, the data notation inside KFX: read whole into a tree of values. Written from
//! the public description of the format (amazon-ion.github.io/ion-docs/docs/binary.html).
//! Annotations are dropped, and what KFX has no use for (blobs, timestamps, nulls) comes as
//! [`Value::Other`].

use std::borrow::Cow;

/// Containers inside containers that are followed.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    Bool(bool),
    Int(i64),
    Num(f64),
    /// A symbol's number.
    Sym(u32),
    Str(Cow<'a, str>),
    List(Vec<Value<'a>>),
    /// By the number of their name, and in that order.
    Struct(Vec<(u32, Value<'a>)>),
    Other,
}

impl<'a> Value<'a> {
    pub fn get(&self, field: u32) -> Option<&Value<'a>> {
        match self {
            Value::Struct(f) => {
                let first = f.get(f.partition_point(|f| f.0 < field))?;
                (first.0 == field).then_some(&first.1)
            }
            _ => None,
        }
    }

    /// The members of a list field.
    pub fn list(&self, field: u32) -> &[Value<'a>] {
        match self.get(field) {
            Some(Value::List(v)) => v,
            _ => &[],
        }
    }

    pub fn int(&self, field: u32) -> Option<i64> {
        match self.get(field)? {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn sym(&self, field: u32) -> Option<u32> {
        match self.get(field)? {
            Value::Sym(n) => Some(*n),
            _ => None,
        }
    }

    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
}

/// The first value in `data`. `left` is how many more values may be read, of all a book has:
/// one byte can be a value, and takes forty in memory.
pub fn read<'a>(mut data: &'a [u8], left: &mut usize) -> Option<Value<'a>> {
    loop {
        // Version markers.
        if let Some(rest) = data.strip_prefix(&[0xE0, 1, 0, 0xEA]) {
            data = rest;
            continue;
        }
        let v = value(&mut data, 0, left)?;
        if let Some(v) = v {
            return Some(v);
        }
    }
}

fn take<'a>(data: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = data.split_at_checked(n)?;
    *data = rest;
    Some(head)
}

/// An unsigned number in groups of seven bits, the last marked with the high bit.
fn var_uint(data: &mut &[u8]) -> Option<usize> {
    let mut n = 0usize;
    for _ in 0..5 {
        let b = take(data, 1)?[0];
        n = n.checked_mul(128)? + usize::from(b & 0x7F);
        if b & 0x80 != 0 {
            return Some(n);
        }
    }
    None
}

fn magnitude(b: &[u8]) -> Option<u64> {
    let b = &b[b.iter().take_while(|b| **b == 0).count()..];
    (b.len() <= 8).then(|| b.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
}

/// An exponent (signed, in groups of seven bits), then a signed number.
fn decimal(b: &[u8]) -> Option<f64> {
    let end = b.iter().position(|b| b & 0x80 != 0);
    let Some(end) = end.filter(|e| *e < 4) else {
        return b.is_empty().then_some(0.0);
    };
    let first = i32::from(b[0] & 0x3F);
    let e = b[1..=end]
        .iter()
        .fold(first, |n, b| n << 7 | i32::from(b & 0x7F));
    let e = if b[0] & 0x40 != 0 { -e } else { e };
    let mut rest = b[end + 1..].to_vec();
    let minus = rest.first().is_some_and(|b| b & 0x80 != 0);
    if let Some(b) = rest.first_mut() {
        *b &= 0x7F;
    }
    let n = magnitude(&rest)? as f64;
    // Dividing by a whole power keeps 0.1 what it is.
    let n = match e {
        0.. => n * 10f64.powi(e.min(300)),
        _ => n / 10f64.powi(e.saturating_neg().min(300)),
    };
    Some(if minus { -n } else { n })
}

/// The value at the start of `data`, which goes past it; `Some(None)` for padding.
fn value<'a>(data: &mut &'a [u8], depth: usize, left: &mut usize) -> Option<Option<Value<'a>>> {
    *left = left.checked_sub(1)?;
    if depth > MAX_DEPTH {
        return None;
    }
    let head = take(data, 1)?[0];
    let (kind, short) = (head >> 4, usize::from(head & 15));
    if short == 15 {
        return Some(Some(Value::Other));
    }
    if kind == 1 {
        return Some(Some(Value::Bool(short == 1)));
    }
    // A struct of "length 1" has its fields in order, and its length after.
    let len = match short {
        14 => var_uint(data)?,
        1 if kind == 13 => var_uint(data)?,
        n => n,
    };
    let mut b = take(data, len)?;
    Some(Some(match kind {
        0 => return Some(None),
        2 | 3 => match magnitude(b).and_then(|n| i64::try_from(n).ok()) {
            Some(n) => Value::Int(if kind == 3 { -n } else { n }),
            None => Value::Other,
        },
        4 => match *b {
            [] => Value::Num(0.0),
            [a, b, c, d] => Value::Num(f32::from_be_bytes([a, b, c, d]).into()),
            _ => Value::Num(f64::from_be_bytes(b.try_into().ok()?)),
        },
        5 => decimal(b).map_or(Value::Other, Value::Num),
        7 => Value::Sym(u32::try_from(magnitude(b)?).ok()?),
        8 => Value::Str(String::from_utf8_lossy(b)),
        11 | 12 => {
            let mut all = Vec::new();
            while !b.is_empty() {
                all.extend(value(&mut b, depth + 1, left)?);
            }
            Value::List(all)
        }
        13 => {
            let mut all = Vec::new();
            while !b.is_empty() {
                let name = u32::try_from(var_uint(&mut b)?).ok()?;
                if let Some(v) = value(&mut b, depth + 1, left)? {
                    all.push((name, v));
                }
            }
            // A struct may have a million fields, and be looked at a million times.
            all.sort_by_key(|f: &(u32, _)| f.0);
            Value::Struct(all)
        }
        14 => {
            let n = var_uint(&mut b)?;
            take(&mut b, n)?;
            return value(&mut b, depth + 1, left);
        }
        15 => return None,
        _ => Value::Other,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(b: &[u8]) -> Option<Value<'_>> {
        read(b, &mut 100)
    }

    #[test]
    fn values() {
        assert_eq!(one(&[0xE0, 1, 0, 0xEA, 0x21, 7]), Some(Value::Int(7)));
        assert_eq!(one(&[0x31, 7]), Some(Value::Int(-7)));
        assert_eq!(one(&[0x20]), Some(Value::Int(0)));
        assert_eq!(one(&[0x11]), Some(Value::Bool(true)));
        assert_eq!(one(&[0x72, 1, 0]), Some(Value::Sym(256)));
        assert_eq!(one(&[0x82, b'h', b'i']), Some(Value::Str("hi".into())));
        // 12 × 10⁻¹, −35 × 10⁻², and nothing at all.
        assert_eq!(one(&[0x52, 0xC1, 12]), Some(Value::Num(1.2)));
        assert_eq!(one(&[0x52, 0xC2, 0x80 | 35]), Some(Value::Num(-0.35)));
        assert_eq!(one(&[0x50]), Some(Value::Num(0.0)));
        let half = [0x48, 0x3F, 0xE0, 0, 0, 0, 0, 0, 0];
        assert_eq!(one(&half), Some(Value::Num(0.5)));
        // Padding, then an annotated list with a null in it.
        let list = [0x01, 0, 0xE6, 0x82, 0x83, 0x84, 0xB2, 0x21, 1];
        assert_eq!(one(&list[..2]), None);
        assert_eq!(one(&list), Some(Value::List(vec![Value::Int(1)])));
        assert_eq!(one(&[0xB1, 0x8F]), Some(Value::List(vec![Value::Other])));
        let s = one(&[0xD4, 0x84, 0x21, 5, 0x85, 0x10]);
        assert_eq!(s, None);
        let s = one(&[0xD5, 0x84, 0x21, 5, 0x85, 0x10]).unwrap();
        assert_eq!((s.int(4), s.int(5)), (Some(5), None));
        // Fields in any order, the first of two of a name.
        let s = one(&[0xD9, 0x87, 0x21, 1, 0x85, 0x21, 2, 0x87, 0x21, 3]).unwrap();
        assert_eq!(
            [5, 6, 7, 8].map(|n| s.int(n)),
            [Some(2), None, Some(1), None]
        );
    }

    #[test]
    fn stops() {
        // A list in a list, and so on.
        let mut deep = vec![0x21, 1];
        for _ in 0..200 {
            let mut outer = vec![0xBE, (deep.len() >> 7) as u8, deep.len() as u8 | 0x80];
            outer.append(&mut deep);
            deep = outer;
        }
        assert_eq!(read(&deep, &mut 1000), None);
        // More values than allowed, and lengths past the end.
        let many = [vec![0xBE, 1, 0x80 | 72], vec![0x20; 200]].concat();
        assert!(read(&many, &mut 300).is_some());
        assert_eq!(read(&many, &mut 100), None);
        for bad in [
            &[0x8E, 0x7F, 0x7F, 0x7F, 0x7F, 0xFF][..],
            &[0xBE, 1, 1, 1, 1, 1, 1],
            &[0x84, b'a'],
            &[0xF0],
            &[],
        ] {
            assert_eq!(one(bad), None);
        }
    }
}
