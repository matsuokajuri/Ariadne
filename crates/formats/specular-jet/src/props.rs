//! Properties of tables and columns (Caption, Format, ...), which the catalog keeps with each
//! object.

use std::sync::Arc;

use encoding_rs::Encoding;

use crate::pages::{u16_at, u32_at};
use crate::table::Kind;
use crate::text;
use crate::value::Value;

/// Properties by name, as Access and DAO call them. A column's may be `Caption`, `Format`,
/// `DecimalPlaces`, `InputMask`, `Description`, `TextFormat` (1: HTML), `DisplayControl` (106 check
/// box, 109 text box, 110 list box, 111 combo box), and for lookups `RowSourceType`, `RowSource`,
/// `BoundColumn`, `ColumnCount`, `ColumnWidths`; a calculated column has `Expression`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties(pub Vec<(Arc<str>, Value)>);

impl Properties {
    pub fn get(&self, name: &str) -> Option<&Value> {
        let mut all = self.0.iter();
        all.find(|(n, _)| **n == *name).map(|(_, v)| v)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.get(name)?.text()
    }

    pub fn int(&self, name: &str) -> Option<i64> {
        self.get(name)?.int()
    }
}

/// The groups of properties in `data`: the object's own come without a name, and each column's
/// with the column's name.
pub(crate) fn read(data: &[u8], jet3: Option<&'static Encoding>) -> Vec<(String, Properties)> {
    let mut groups = Vec::new();
    let mut names = Vec::new();
    let mut rest = match data.split_at_checked(4) {
        Some((b"MR2\0" | b"KKD\0", rest)) => rest,
        _ => return groups,
    };
    while let (Some(size), Some(kind)) = (u32_at(rest, 0), u16_at(rest, 4)) {
        let Some((block, next)) = rest.split_at_checked((size as usize).max(6)) else {
            break;
        };
        let block = &block[6..];
        match kind {
            // Shared by the properties, which are as short as 8 bytes. Their numbers have two.
            0x80 => names = sized(block, jet3).take(1 << 16).map(Arc::from).collect(),
            0..=2 => groups.extend(group(block, &names, jet3)),
            _ => {}
        }
        rest = next;
    }
    groups
}

/// Texts after their lengths.
fn sized(mut b: &[u8], jet3: Option<&'static Encoding>) -> impl Iterator<Item = String> {
    std::iter::from_fn(move || {
        let (name, next) = b.get(2..)?.split_at_checked(u16_at(b, 0)?.into())?;
        b = next;
        Some(text::plain(name, jet3))
    })
}

fn group(
    b: &[u8],
    names: &[Arc<str>],
    jet3: Option<&'static Encoding>,
) -> Option<(String, Properties)> {
    let (head, mut b) = b.split_at_checked(u32_at(b, 0)?.max(4) as usize)?;
    let name = sized(&head[4..], jet3).next();
    let mut all = Vec::new();
    while let Some(size) = u16_at(b, 0) {
        let Some((entry, next)) = b.split_at_checked(size.into()).filter(|_| size >= 8) else {
            break;
        };
        let value = u16_at(entry, 6).and_then(|n| entry.get(8..)?.get(..n.into()));
        let name = u16_at(entry, 4).and_then(|n| names.get(usize::from(n)));
        if let (Some(value), Some(name)) = (value, name) {
            all.push((name.clone(), decode(entry[3], value, jet3)));
        }
        b = next;
    }
    Some((name.unwrap_or_default(), Properties(all)))
}

fn decode(kind: u8, b: &[u8], jet3: Option<&'static Encoding>) -> Value {
    match Kind::from(kind) {
        Kind::Bool => Value::Bool(b.first().is_some_and(|b| *b != 0)),
        Kind::Text => Value::Text(text::plain(b, jet3)),
        Kind::Memo => Value::Memo(text::plain(b, jet3)),
        kind => kind.number(b, 0).unwrap_or_else(|| Value::Bytes(b.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_shared() {
        let block = |kind: u16, d: &[u8]| {
            let size = (d.len() as u32 + 6).to_le_bytes();
            [&size[..], &kind.to_le_bytes(), d].concat()
        };
        let names = [&[250, 0][..], &[b'n'; 250], &[1, 0, b'm']].concat();
        // Yes/No properties without a value, the last one of the second name.
        let one = [8, 0, 0, 1, 0, 0, 0, 0];
        let mut all = [&[4, 0, 0, 0][..], &one.repeat(1000)].concat();
        let last = all.len() - 4;
        all[last] = 1;
        let data = [b"KKD\0".to_vec(), block(0x80, &names), block(0, &all)].concat();
        let groups = read(&data, Some(encoding_rs::WINDOWS_1252));
        let [(owner, Properties(all))] = &groups[..] else {
            panic!("{}", groups.len());
        };
        assert_eq!((&**owner, all.len(), &*all[999].0), ("", 1000, "m"));
        assert_eq!(all[0], ("n".repeat(250).into(), Value::Bool(false)));
        assert!(all[..999].iter().all(|p| Arc::ptr_eq(&p.0, &all[0].0)));
    }
}
