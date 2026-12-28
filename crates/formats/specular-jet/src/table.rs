//! Table definitions, the index of a table's rows, and the fields of a row.

use std::sync::{Arc, OnceLock};

use crate::Error;
use crate::complex::{ComplexKind, Values};
use crate::pages::{LONG_SIZE, Pages, Slot, u16_at, u32_at};
use crate::props::Properties;
use crate::text;
use crate::value::{DateTime, Decimal, Value, guid};

/// Columns of a table: Access allows 255. Many definitions may lead to the same long list.
const MAX_COLUMNS: usize = 1024;

/// The type of a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Yes/No.
    Bool,
    Byte,
    /// 16 bits.
    Integer,
    /// 32 bits.
    Long,
    Currency,
    Single,
    Double,
    /// Date/Time.
    Date,
    Binary,
    /// Short Text.
    Text,
    /// OLE Object.
    Ole,
    /// Long Text.
    Memo,
    /// Replication ID.
    Guid,
    Decimal,
    /// Attachments, multiple values or versions: [`Column::complex`].
    Complex,
    /// Large Number, 64 bits.
    BigInt,
    /// Date/Time Extended.
    DateExt,
    Unknown(u8),
}

impl From<u8> for Kind {
    fn from(b: u8) -> Kind {
        match b {
            1 => Kind::Bool,
            2 => Kind::Byte,
            3 => Kind::Integer,
            4 => Kind::Long,
            5 => Kind::Currency,
            6 => Kind::Single,
            7 => Kind::Double,
            8 => Kind::Date,
            9 => Kind::Binary,
            10 => Kind::Text,
            11 => Kind::Ole,
            12 => Kind::Memo,
            15 => Kind::Guid,
            16 => Kind::Decimal,
            18 => Kind::Complex,
            19 => Kind::BigInt,
            20 => Kind::DateExt,
            b => Kind::Unknown(b),
        }
    }
}

impl Kind {
    /// The value of a type of fixed size at the start of `b`.
    pub(crate) fn number(self, b: &[u8], scale: u8) -> Option<Value> {
        Some(match self {
            Kind::Byte => Value::Int((*b.first()?).into()),
            Kind::Integer => Value::Int(i16::from_le_bytes(*b.first_chunk()?).into()),
            Kind::Long => Value::Int(i32::from_le_bytes(*b.first_chunk()?).into()),
            Kind::BigInt => Value::Int(i64::from_le_bytes(*b.first_chunk()?)),
            Kind::Currency => Value::Money(i64::from_le_bytes(*b.first_chunk()?)),
            Kind::Single => Value::Single(f32::from_le_bytes(*b.first_chunk()?)),
            Kind::Double => Value::Real(f64::from_le_bytes(*b.first_chunk()?)),
            Kind::Date => Value::Date(f64::from_le_bytes(*b.first_chunk()?)),
            Kind::Guid => Value::Guid(guid(b.first_chunk()?)),
            Kind::Decimal => Value::Decimal(Decimal::stored(b, scale)?),
            Kind::DateExt => Value::DateExt(DateTime::extended(b)?),
            _ => return None,
        })
    }
}

/// A column of a table.
#[derive(Debug)]
pub struct Column {
    pub name: String,
    /// The type of the values; of a calculated column, the type of the results.
    pub kind: Kind,
    /// The size as the designer shows it: characters for Short Text, bytes for others; 0 for Long
    /// Text, OLE Object and most calculated columns.
    pub size: u16,
    /// Of a Decimal column.
    pub precision: u8,
    pub scale: u8,
    pub auto_number: bool,
    /// Text of the form `shown#address#place in it#`.
    pub hyperlink: bool,
    /// The values are the stored results of the property `Expression`.
    pub calculated: bool,
    /// Kept by Access for itself and not shown (replication columns, versions of Long Text).
    pub hidden: bool,
    /// What the values of a [`Kind::Complex`] column are.
    pub complex: Option<ComplexKind>,
    pub properties: Properties,
    fixed: bool,
    number: u16,
    /// Among the columns of variable length.
    var: u16,
    /// Where a fixed value is in the row.
    at: u16,
    order: u16,
    pub(crate) complex_id: u32,
    pub(crate) values: OnceLock<Option<Arc<Values>>>,
}

impl Column {
    /// How many values of a complex column, or pages of them, can't be read. Which rows miss
    /// them is not known, and nor is the number before the first value has been read.
    pub fn lost_values(&self) -> u32 {
        let values = self.values.get().and_then(Option::as_ref);
        values.map_or(0, |v| v.lost)
    }
}

/// An open table. [`crate::Database::index`] finds its rows.
#[derive(Debug)]
pub struct Table {
    pub name: String,
    /// In the order of the designer.
    pub columns: Vec<Column>,
    /// How many rows the table says it has. When all have been looked for and [`Table::rows`]
    /// counts fewer, the others are probably missing from the file; a change that failed can also
    /// leave this number a little too high.
    pub declared_rows: u32,
    pub properties: Properties,
    /// Pages of the table that are not in the file or have been written over, as far as they have
    /// been looked at.
    pub lost_pages: u32,
    owner: u32,
    /// Pages that may hold rows, and how many of them have been looked at.
    pages: Vec<u32>,
    /// Whether the table's own list says so; without it every page is looked at.
    listed: bool,
    looked: usize,
    /// Pages with rows, and the number of rows up to the end of each.
    found: Vec<(u32, u32)>,
}

impl Table {
    /// The number of rows found so far.
    pub fn rows(&self) -> u32 {
        self.found.last().map_or(0, |f| f.1)
    }

    /// Whether all of the rows have been found.
    pub fn indexed(&self) -> bool {
        self.looked == self.pages.len()
    }

    /// The column called `name`.
    pub(crate) fn column(&self, name: &str) -> Option<usize> {
        let mut all = self.columns.iter();
        all.position(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// Reads the definition at `page`.
    pub(crate) fn open(p: Pages<'_>, page: u32, name: &str) -> Result<Table, Error> {
        let bad = Error::Damaged("table definition");
        let l = p.head.layout;
        let first = p.page(page).filter(|b| b.first() == Some(&2));
        let mut b = first.ok_or(bad.clone())?.to_vec();
        let mut next = u32_at(&b, 4).unwrap_or_default();
        // 255 columns with the longest names, and 32 indexes, take fewer pages.
        for _ in 0..64 {
            let Some(more) = p.page(next).filter(|b| next != 0 && b.first() == Some(&2)) else {
                break;
            };
            b.extend_from_slice(more.get(8..).unwrap_or_default());
            next = u32_at(&more, 4).unwrap_or_default();
        }
        let read = || {
            let count = usize::from(u16_at(&b, l.t_columns)?);
            if count > MAX_COLUMNS {
                return None;
            }
            let indexes = u32_at(&b, l.t_indexes)? as usize;
            let entries = indexes.checked_mul(l.t_index)?.checked_add(l.t_body)?;
            let names = entries.checked_add(count * l.c_span)?;
            let mut names = b.get(names..)?;
            let entries = b.get(entries..)?.chunks_exact(l.c_span).take(count);
            let mut columns = Vec::new();
            for entry in entries {
                let size;
                (size, names) = if l.jet3 {
                    let (n, rest) = names.split_first()?;
                    (usize::from(*n), rest)
                } else {
                    (u16_at(names, 0)?.into(), &names[2..])
                };
                let name;
                (name, names) = names.split_at_checked(size)?;
                columns.push(column(p, entry, text::plain(name, p.head.encoding))?);
            }
            Some(columns)
        };
        let mut columns = read().ok_or(bad)?;
        // System tables leave the designer's order at 0.
        columns.sort_by_key(|c| (c.order, c.number));
        let owned = u32_at(&b, l.t_owned).and_then(|m| p.usage(m));
        let listed = owned.is_some();
        let (pages, lost_pages) = owned.unwrap_or_else(|| ((1..p.count()).collect(), 0));
        Ok(Table {
            name: name.into(),
            columns,
            declared_rows: u32_at(&b, l.t_rows).unwrap_or_default(),
            properties: Properties::default(),
            lost_pages,
            owner: page,
            pages,
            listed,
            looked: 0,
            found: Vec::new(),
        })
    }

    /// Looks for rows on `pages` more pages.
    pub(crate) fn index(&mut self, p: Pages<'_>, pages: usize) {
        let owner = self.owner.to_le_bytes();
        let end = self.looked.saturating_add(pages).min(self.pages.len());
        for &n in &self.pages[self.looked..end] {
            let Some(page) = p.data_page(n, owner) else {
                self.lost_pages += u32::from(self.listed);
                continue;
            };
            let live = p.live(&page).count() as u32;
            let before = self.found.last().map_or(0, |f| f.1);
            if live > 0 {
                self.found.push((n, before.saturating_add(live)));
            }
        }
        self.looked = end;
        if self.indexed() {
            (self.looked, self.pages) = (0, Vec::new());
        }
    }

    /// Row `row` of those found.
    pub(crate) fn row<'a>(&self, p: Pages<'a>, row: u32) -> Option<Row<'a>> {
        let i = self.found.partition_point(|f| f.1 <= row);
        let (page, _) = *self.found.get(i)?;
        let before = i.checked_sub(1).map_or(0, |i| self.found[i].1);
        let page = p.page(page)?;
        let slot = p.live(&page).nth((row - before) as usize)?;
        Row::new(p.row(page, slot)?, p.head.layout.jet3)
    }
}

fn column(p: Pages<'_>, b: &[u8], name: String) -> Option<Column> {
    let l = p.head.layout;
    let kind = Kind::from(*b.first()?);
    let flags = *b.get(l.c_flags)?;
    let number = u16_at(b, l.c_number)?;
    let bytes = u16_at(b, l.c_size)?;
    let decimal = kind == Kind::Decimal && !l.jet3;
    let calculated = !l.jet3 && b[16] & 0xC0 != 0;
    Some(Column {
        name,
        kind,
        size: match kind {
            Kind::Text if calculated => bytes.saturating_sub(RESULT + 3) / 2,
            Kind::Text if !l.jet3 => bytes / 2,
            _ if calculated => 0,
            _ => bytes,
        },
        precision: if decimal { b[11] } else { 0 },
        scale: if decimal { b[12] } else { 0 },
        auto_number: match kind {
            Kind::Long => flags & 0x04 != 0,
            Kind::Guid => flags & 0x40 != 0,
            _ => false,
        },
        hyperlink: kind == Kind::Memo && flags & 0x80 != 0,
        calculated,
        hidden: flags & 0x10 != 0,
        complex: None,
        properties: Properties::default(),
        fixed: flags & 1 != 0,
        number,
        var: u16_at(b, l.c_var)?,
        at: u16_at(b, l.c_fixed)?,
        order: u16_at(b, l.c_order)?,
        complex_id: if kind == Kind::Complex && !l.jet3 {
            u32_at(b, 11)?
        } else {
            0
        },
        values: OnceLock::new(),
    })
}

/// A row: the number of columns it was written with, the fixed values, the others, where each of
/// those starts (backwards), their number, and a bit per column that is set when it has a value.
pub(crate) struct Row<'a> {
    bytes: Slot<'a>,
    jet3: bool,
    /// Where the bits start.
    bits: usize,
}

impl<'a> Row<'a> {
    fn new(bytes: Slot<'a>, jet3: bool) -> Option<Row<'a>> {
        let count = if jet3 {
            usize::from(*bytes.first()?)
        } else {
            usize::from(u16_at(&bytes, 0)?)
        };
        let bits = bytes.len().checked_sub(count.div_ceil(8))?;
        (bits >= if jet3 { 1 } else { 2 }).then_some(Row { bytes, jet3, bits })
    }

    /// Whether the row has a value for a column; the value itself, for Yes/No.
    fn set(&self, column: &Column) -> bool {
        let n = usize::from(column.number);
        let count = if self.jet3 {
            self.bytes[0].into()
        } else {
            usize::from(u16_at(&self.bytes, 0).unwrap_or_default())
        };
        let bits = self.bytes.get(self.bits + n / 8);
        n < count && bits.is_some_and(|b| b >> (n % 8) & 1 != 0)
    }

    /// How long a long value says it is.
    pub fn long_size(&self, column: &Column) -> usize {
        let stored = self.set(column).then(|| self.stored(column)).flatten();
        let head = stored.and_then(|b| u32_at(b, 0)).unwrap_or(0);
        (head & LONG_SIZE) as usize
    }

    /// The stored bytes of a column that has a value.
    fn stored(&self, column: &Column) -> Option<&[u8]> {
        if column.fixed {
            let at = usize::from(column.at) + if self.jet3 { 1 } else { 2 };
            return self.bytes.get(at..self.bits);
        }
        let n = usize::from(column.var);
        let (start, end) = if self.jet3 {
            (self.short_offset(n)?, self.short_offset(n + 1)?)
        } else {
            let count = self.bits.checked_sub(2)?;
            if n >= u16_at(&self.bytes, count)?.into() {
                return None;
            }
            let at = count.checked_sub(2 + 2 * n)?;
            let end = at.checked_sub(2)?;
            (
                u16_at(&self.bytes, at)?.into(),
                u16_at(&self.bytes, end)?.into(),
            )
        };
        self.bytes.get(start..end)
    }

    /// Where value `n` of variable length starts in Jet 3: a byte, and a table of the values
    /// from which on another 256 is added.
    fn short_offset(&self, n: usize) -> Option<usize> {
        let count_at = self.bits.checked_sub(1)?;
        let count = usize::from(self.bytes[count_at]);
        if n > count {
            return None;
        }
        let mut jumps = (self.bytes.len() - 1) / 256;
        let table = count_at.checked_sub(jumps + 1)?;
        // The last jump is left unused when only the table is past the boundary.
        if table.saturating_sub(count) / 256 < jumps {
            jumps -= 1;
        }
        let jumps = self.bytes[count_at - jumps..count_at].iter().rev();
        let passed = jumps.take_while(|j| usize::from(**j) <= n).count();
        Some(usize::from(self.bytes[table.checked_sub(n)?]) + 256 * passed)
    }

    /// The value of a column, with at most `limit` bytes of a long value. A complex column
    /// gives the number that its values are listed under.
    pub fn value(&self, p: Pages<'_>, column: &Column, limit: usize) -> Value {
        if column.kind == Kind::Bool && (column.fixed || !column.calculated) {
            return Value::Bool(self.set(column));
        }
        if !self.set(column) {
            return Value::Null;
        }
        let read = || {
            let b = self.stored(column)?;
            if column.calculated {
                return result(p, column.kind, b, limit);
            }
            match column.kind {
                Kind::Text | Kind::Binary | Kind::Unknown(_) => {
                    // Text of a fixed length is filled up with spaces, as Access shows it.
                    let bytes = if column.kind == Kind::Text && !self.jet3 {
                        usize::from(column.size) * 2
                    } else {
                        column.size.into()
                    };
                    let b = if column.fixed { b.get(..bytes)? } else { b };
                    Some(if column.kind == Kind::Text {
                        Value::Text(text::field(b, p.head.encoding))
                    } else {
                        Value::Bytes(b.into())
                    })
                }
                Kind::Memo | Kind::Ole if b.is_empty() => Some(match column.kind {
                    Kind::Memo => Value::Memo(String::new()),
                    _ => Value::Bytes(Vec::new()),
                }),
                Kind::Memo | Kind::Ole => long(p, column.kind, b, limit),
                Kind::Complex => Kind::Long.number(b, 0),
                kind => kind.number(b, column.scale),
            }
        };
        read().unwrap_or(Value::Damaged)
    }
}

fn long(p: Pages<'_>, kind: Kind, field: &[u8], limit: usize) -> Option<Value> {
    let long = p.long(field, limit)?;
    let whole = long.whole();
    let start = if kind == Kind::Memo {
        let mut s = text::field(&long.bytes, p.head.encoding);
        // The cut may be inside of a character.
        if !whole && s.ends_with(char::REPLACEMENT_CHARACTER) {
            s.pop();
        }
        Value::Memo(s)
    } else {
        Value::Bytes(long.bytes)
    };
    Some(if whole {
        start
    } else {
        Value::Cut {
            start: start.into(),
            size: long.size,
            damaged: long.damaged,
        }
    })
}

/// What comes before the value of a calculated column.
const RESULT: u16 = 20;

/// The stored result of an expression: an error number, 12 unknown bytes, the size of the value
/// and the value.
fn result(p: Pages<'_>, kind: Kind, field: &[u8], limit: usize) -> Option<Value> {
    let long;
    let b = if matches!(kind, Kind::Memo | Kind::Ole) {
        long = p.long(field, limit.saturating_add(RESULT.into()))?;
        &long.bytes[..]
    } else {
        field
    };
    let size = u32_at(b, 16)?;
    if size == 0 {
        return Some(match u32_at(b, 0)? {
            // The engine reads a missing Long Text as an empty one.
            0 if kind == Kind::Memo => Value::Memo(String::new()),
            0 => Value::Null,
            error => Value::Error(error),
        });
    }
    let b = &b[RESULT.into()..];
    let whole = b.get(..size as usize);
    let b = whole.unwrap_or(b);
    Some(match kind {
        Kind::Bool => Value::Bool(*b.first()? != 0),
        Kind::Text => Value::Text(text::field(b, None)),
        Kind::Memo if whole.is_some() => Value::Memo(text::field(b, None)),
        Kind::Memo => Value::Cut {
            start: Value::Memo(text::field(b, None)).into(),
            size,
            damaged: b.len() < limit,
        },
        Kind::Decimal => Value::Decimal(Decimal::ole(b)?),
        kind => kind.number(b, 0)?,
    })
}
