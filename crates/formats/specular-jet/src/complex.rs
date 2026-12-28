//! Complex columns (Access 2007 and later): attachments, multiple values and the versions of
//! Long Text fields.
//!
//! A row of the table holds a number. The values are rows of a hidden table that have the same
//! number in one of their columns; their other columns are those of a third table, which only
//! describes the kind of the values. The system table `MSysComplexColumns` names both tables.

use std::cell::Cell;
use std::io::{self, Read};

use flate2::read::ZlibDecoder;

use crate::pages::{Pages, u32_at};
use crate::table::{Kind, Row, Table};
use crate::value::Value;

/// What a complex column holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComplexKind {
    Attachments,
    /// Several values of this type.
    Values(Kind),
    /// The earlier texts of a Long Text field that keeps its history.
    Versions,
    Unknown,
}

/// Bytes of the name of an attachment.
const LONGEST_NAME: usize = 1 << 16;
/// Bytes of the listed values of one row, besides the first: many may lead to the same long value.
pub(crate) const MAX_LISTED: usize = 256 << 20;
/// What a value takes from that at least, which also bounds how many there are.
const LEAST: usize = 1 << 12;

/// The values of a complex column in one row, in the order they were added.
#[derive(Clone, Debug, PartialEq)]
pub enum Complex {
    Attachments(Vec<Attachment>),
    Values(Vec<Value>),
    Versions(Vec<Version>),
    /// Of a kind that is not known, or the tables that hold the values can't be read.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub name: String,
    /// The extension, without the dot.
    pub extension: String,
    /// The file: [`Value::Bytes`], decompressed; or [`Value::Cut`] with its true size.
    pub data: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub text: Value,
    /// A [`Value::Date`].
    pub written: Value,
}

/// The rows of a complex column's values, by the number in the main table.
#[derive(Debug)]
pub(crate) struct Values {
    flat: Table,
    columns: Columns,
    /// Number, order in which the value was added, row; sorted.
    rows: Vec<(i32, i32, u32)>,
    /// Rows, or pages of them, that can't be read.
    pub lost: u32,
}

#[derive(Debug)]
enum Columns {
    Attachments {
        name: Option<usize>,
        extension: Option<usize>,
        data: usize,
    },
    Values(usize),
    Versions {
        text: usize,
        written: usize,
    },
}

/// The kind that the table `shape` describes.
pub(crate) fn kind(shape: &Table) -> ComplexKind {
    let first = |kind| shape.columns.iter().position(|c| c.kind == kind);
    match &shape.columns[..] {
        [one] if one.kind != Kind::Complex => ComplexKind::Values(one.kind),
        _ if shape.column("FileData").is_some() => ComplexKind::Attachments,
        [_, _] if first(Kind::Memo).is_some() && first(Kind::Date).is_some() => {
            ComplexKind::Versions
        }
        _ => ComplexKind::Unknown,
    }
}

impl Values {
    /// Finds the values in `flat`; `shape` describes their kind.
    pub fn read(p: Pages<'_>, shape: &Table, mut flat: Table) -> Option<Values> {
        let of = |kind| {
            let mut all = flat.columns.iter();
            all.position(|c| c.kind == kind && shape.column(&c.name).is_some())
        };
        let columns = match kind(shape) {
            ComplexKind::Attachments => Columns::Attachments {
                name: flat.column("FileName"),
                extension: flat.column("FileType"),
                data: of(Kind::Ole)?,
            },
            ComplexKind::Values(kind) => Columns::Values(of(kind)?),
            ComplexKind::Versions => Columns::Versions {
                text: of(Kind::Memo)?,
                written: of(Kind::Date)?,
            },
            ComplexKind::Unknown => return None,
        };
        let number = flat.columns.iter().position(|c| {
            c.kind == Kind::Long && !c.auto_number && shape.column(&c.name).is_none()
        })?;
        let order = flat.columns.iter().position(|c| c.auto_number);
        flat.index(p, usize::MAX);
        let mut rows = Vec::new();
        let mut lost = flat.lost_pages;
        for n in 0..flat.rows() {
            let row = flat.row(p, n);
            let int = |i: usize| match row.as_ref()?.value(p, &flat.columns[i], 0) {
                Value::Int(v) => i32::try_from(v).ok(),
                _ => None,
            };
            match int(number) {
                Some(number) => rows.push((number, order.and_then(int).unwrap_or(i32::MAX), n)),
                None => lost += 1,
            }
        }
        rows.sort_unstable();
        Some(Values {
            flat,
            columns,
            rows,
            lost,
        })
    }

    /// The values listed under `number`, with at most `limit` bytes of each long one, and of all
    /// of them what is `left`.
    pub fn list(&self, p: Pages<'_>, number: i64, limit: usize, left: &Cell<usize>) -> Complex {
        let from = self.rows.partition_point(|r| i64::from(r.0) < number);
        let to = self.rows.partition_point(|r| i64::from(r.0) <= number);
        let Some(after) = left.get().checked_sub((to - from).saturating_mul(LEAST)) else {
            return Complex::Unknown;
        };
        left.set(after);
        let rows = self.rows[from..to].iter();
        let rows = rows.map(|r| self.flat.row(p, r.2));
        let value = |row: &Option<Row<'_>>, i: usize, limit: usize| {
            let Some(row) = row else {
                return Value::Damaged;
            };
            let v = row.value(p, &self.flat.columns[i], limit.min(left.get()));
            left.set(left.get().saturating_sub(v.size()));
            v
        };
        let text = |row: &_, i: Option<usize>| {
            let v = i.map(|i| value(row, i, LONGEST_NAME));
            v.as_ref().and_then(Value::text).unwrap_or_default().into()
        };
        match self.columns {
            Columns::Attachments {
                name,
                extension,
                data,
            } => Complex::Attachments(
                rows.map(|row| {
                    let (name, extension) = (text(&row, name), text(&row, extension));
                    // Compressed data takes a little more room at worst.
                    let stored = limit.saturating_add(limit / 1000 + 4096);
                    let stored = value(&row, data, stored);
                    let data = file(stored, limit.min(left.get()));
                    left.set(left.get().saturating_sub(data.size()));
                    Attachment {
                        name,
                        extension,
                        data,
                    }
                })
                .collect(),
            ),
            Columns::Values(i) => Complex::Values(rows.map(|r| value(&r, i, limit)).collect()),
            Columns::Versions { text, written } => Complex::Versions(
                rows.map(|r| Version {
                    text: value(&r, text, limit),
                    written: value(&r, written, limit),
                })
                .collect(),
            ),
        }
    }
}

/// More than any header, whose variable part is an extension.
const LONGEST_HEADER: u32 = 1 << 16;

/// The file in the data of an attachment: whether it is compressed, the length of what follows,
/// a header that begins with its own length, and the file.
fn file(stored: Value, limit: usize) -> Value {
    let stored = match stored {
        Value::Cut { start, .. } => *start,
        whole => whole,
    };
    let b = match stored {
        Value::Null => return Value::Null,
        Value::Bytes(b) => b,
        _ => return Value::Damaged,
    };
    let read = || {
        let body = b.get(8..)?;
        let mut body: Box<dyn Read> = match u32_at(&b, 0)? {
            0 => Box::new(body),
            1 => Box::new(ZlibDecoder::new(body)),
            _ => return None,
        };
        let mut header = [0; 4];
        body.read_exact(&mut header).ok()?;
        let header = u32::from_le_bytes(header);
        if header > LONGEST_HEADER {
            return None;
        }
        let size = u32_at(&b, 4)?.checked_sub(header)?;
        let rest = header.checked_sub(4)?.into();
        io::copy(&mut body.by_ref().take(rest), &mut io::sink()).ok()?;
        let want = (size as usize).min(limit);
        let mut data = Vec::new();
        // What came before an error is kept.
        _ = body.take(want as u64).read_to_end(&mut data);
        Some(if data.len() == size as usize {
            Value::Bytes(data)
        } else {
            Value::Cut {
                size,
                damaged: data.len() < want,
                start: Value::Bytes(data).into(),
            }
        })
    };
    read().unwrap_or(Value::Damaged)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn stored(content: &[u8], compress: bool) -> Value {
        // The header Access writes: its length, a number, the extension with a zero at its end.
        let mut body = [&12u32.to_le_bytes()[..], &1u32.to_le_bytes(), b"b\0\0\0"].concat();
        body.extend_from_slice(content);
        let mut all = [u32::from(compress), body.len() as u32]
            .map(u32::to_le_bytes)
            .concat();
        if compress {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
            z.write_all(&body).unwrap();
            body = z.finish().unwrap();
        }
        all.extend(body);
        Value::Bytes(all)
    }

    #[test]
    fn files() {
        let content: Vec<u8> = (0..50_000u32).map(|i| (i / 7) as u8).collect();
        for compress in [false, true] {
            let whole = file(stored(&content, compress), usize::MAX);
            assert_eq!(whole, Value::Bytes(content.clone()));
            let cut = file(stored(&content, compress), 10);
            assert_eq!(
                cut,
                Value::Cut {
                    start: Value::Bytes(content[..10].into()).into(),
                    size: 50_000,
                    damaged: false,
                }
            );
            let Value::Bytes(mut b) = stored(&content, compress) else {
                unreachable!()
            };
            b.truncate(b.len() / 2);
            let damaged = file(Value::Bytes(b), usize::MAX);
            assert!(matches!(damaged, Value::Cut { damaged: true, .. }));
        }
        assert_eq!(file(Value::Bytes(vec![1; 9]), 9), Value::Damaged);
    }
}
