//! Read-only Microsoft Access databases: Jet 3 and 4 (.mdb, Access 97 to 2003) and ACE 12 to 17
//! (.accdb, Access 2007 and later).
//!
//! [`Database::open`] reads the header and the list of objects from bytes in memory (a mapped
//! file: only the pages that are needed are touched). [`Database::table`] opens a table,
//! [`Database::index`] finds its rows, at once or some pages at a time, and [`Database::row`]
//! reads any row that has been found. [`Database::queries`] gives the SQL of saved queries. Of
//! forms, reports, macros and modules only the names are given.
//!
//! What can't be read is said, never left out in silence: values are [`Value::Damaged`] or
//! [`Value::Cut`], rows are `None`, tables count their [`Table::lost_pages`].
//!
//! The layout of the pages, the encryption, the properties and the rebuilding of SQL follow
//! jetdb 0.4.0 (MIT OR Apache-2.0, Copyright 2026 Dominion525,
//! <https://github.com/dominion525/jetdb>), whose sources are Jackcess and MDB Tools.

mod complex;
mod crypt;
mod pages;
mod props;
mod query;
mod table;
mod text;
mod value;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

pub use complex::{Attachment, Complex, ComplexKind, Version as MemoVersion};
pub use props::Properties;
pub use query::Query;
pub use table::{Column, Kind, Table};
pub use value::{DateTime, Decimal, Value};

use pages::{Head, Pages};

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum Error {
    #[error("not an Access database")]
    NotAccess,
    #[error("the database needs a password")]
    PasswordNeeded,
    #[error("the password is wrong")]
    PasswordWrong,
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
    #[error("damaged: {0}")]
    Damaged(&'static str),
    /// A linked table, or an object that is not a table.
    #[error("the object has no rows in this file")]
    NoRows,
}

/// The engine that made the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Version {
    /// Access 97.
    Jet3,
    /// Access 2000 to 2003.
    Jet4,
    /// Access 2007.
    Ace12,
    /// Access 2010.
    Ace14,
    /// Access 2013.
    Ace15,
    /// Access 2016, with Large Number columns.
    Ace16,
    /// Access 2019, with Date/Time Extended columns.
    Ace17,
}

/// Whether `data` starts like an Access database.
pub fn sniff(data: &[u8]) -> bool {
    matches!(
        data.get(4..20),
        Some(b"Standard Jet DB\0" | b"Standard ACE DB\0")
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Table,
    /// A table in another file or on a server: [`Object::link`].
    LinkedTable,
    Query,
    Form,
    Report,
    Macro,
    Module,
    /// A web page that shows data (Access 2000 to 2003).
    DataPage,
}

/// Where the data of a linked table is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The file or folder; empty when `connect` says it all.
    pub path: String,
    /// The name of the table there.
    pub table: String,
    /// The kind of source and its settings (`Excel 12.0;HDR=YES;...`, `ODBC;DSN=...`), without
    /// passwords; empty for another Access database.
    pub connect: String,
}

/// An entry of the database's list of objects.
#[derive(Clone, Debug)]
pub struct Object {
    pub name: String,
    pub kind: ObjectKind,
    /// A table of the engine or of Access itself, or a query the engine made out of another.
    pub system: bool,
    /// Not shown by default: hidden by the user, temporary, or part of a form or report.
    pub hidden: bool,
    pub link: Option<Link>,
    /// OLE dates, as in [`Value::Date`].
    pub created: Option<f64>,
    pub modified: Option<f64>,
    id: i32,
    /// Its row in the list of objects.
    row: u32,
    /// Its properties may be read; see [`MAX_SHARED`].
    properties: bool,
}

/// The three tables of a complex column, by the number that the column has.
struct ComplexLink {
    flat: u32,
    shape: u32,
    /// Shared by the columns that have this number: in a sound file, only one.
    kind: OnceLock<ComplexKind>,
    values: OnceLock<Option<Arc<complex::Values>>>,
}

/// An open database over its bytes.
pub struct Database<D> {
    data: D,
    head: Head,
    catalog: Table,
    objects: Vec<Object>,
    lost_objects: u32,
    links: OnceLock<HashMap<u32, ComplexLink>>,
}

/// Flag of the objects that the engine made for itself.
const SYSTEM: i64 = 0x8000_0000;

/// The page of the definition of the table that lists the objects.
const CATALOG: u32 = 2;

/// Bytes of names, connections and parts of queries kept. Rows of a few bytes may all lead to the
/// same long text.
const MAX_TEXTS: usize = 128 << 20;

/// Bytes of the properties of all objects, besides the size of the file: as each has its own,
/// they take no more than that, unless some lead to the same place.
const MAX_SHARED: usize = 16 << 20;

/// Bytes of the properties of one object.
const MAX_PROPERTIES: usize = 1 << 24;

impl<D: AsRef<[u8]>> Database<D> {
    /// Opens a database. An encrypted .accdb file needs its password. Nothing in an .mdb file is
    /// encrypted with its password: it opens without one, and whoever shows the file asks for it
    /// ([`Self::password_set`], [`Self::is_password`]) as Access does.
    pub fn open(data: D, password: Option<&str>) -> Result<Self, Error> {
        Self::open_as(data, password, None)
    }

    /// Opens a database, with another code page for the text of a Jet 3 file than the one in its
    /// header. The engine converts text with the code page of the computer it runs on, whatever
    /// the header says: a file with the default sort order, "General" (1252), made in Russia has
    /// text in 1251.
    pub fn open_as(data: D, password: Option<&str>, code_page: Option<u16>) -> Result<Self, Error> {
        let head = Head::read(data.as_ref(), password, code_page)?;
        let p = Pages {
            data: data.as_ref(),
            head: &head,
        };
        let mut catalog = Table::open(p, CATALOG, "MSysObjects")?;
        catalog.index(p, usize::MAX);
        let column = |n: &str| catalog.column(n).ok_or(Error::Damaged("list of objects"));
        let (id, name, kind) = (column("Id")?, column("Name")?, column("Type")?);
        let more = ["Flags", "DateCreate", "DateUpdate"].map(|n| catalog.column(n));
        let link = ["Database", "ForeignName", "Connect"].map(|n| catalog.column(n));
        let stored = catalog.column("LvProp");
        let mut left = MAX_TEXTS;
        let mut left_stored = p.data.len().saturating_add(MAX_SHARED);
        let mut seen = HashSet::new();
        let mut objects = Vec::new();
        let mut lost_objects = catalog.lost_pages;
        for row in 0..catalog.rows() {
            let Some(r) = catalog.row(p, row) else {
                lost_objects += 1;
                continue;
            };
            let value = |i: usize| r.value(p, &catalog.columns[i], 1 << 16);
            let (Some(id), Some(kind)) = (value(id).int(), value(kind).int()) else {
                lost_objects += 1;
                continue;
            };
            let kind = match kind {
                1 => ObjectKind::Table,
                4 | 6 => ObjectKind::LinkedTable,
                5 => ObjectKind::Query,
                -32768 => ObjectKind::Form,
                -32764 => ObjectKind::Report,
                -32766 => ObjectKind::Macro,
                -32761 => ObjectKind::Module,
                -32756 => ObjectKind::DataPage,
                _ => continue,
            };
            let id = id as i32;
            // The numbers are the key of the list. What comes again would be read again.
            let table = kind == ObjectKind::Table;
            if !seen.insert((table, if table { page_of(id) } else { id as u32 })) || left == 0 {
                lost_objects += 1;
                continue;
            }
            let size = stored.map_or(0, |i| r.long_size(&catalog.columns[i]));
            let after = left_stored.checked_sub(size.min(MAX_PROPERTIES));
            left_stored = after.unwrap_or(left_stored);
            lost_objects += u32::from(after.is_none());
            let mut text = |i: Option<usize>| {
                let v = i.map(value);
                left = left.saturating_sub(v.as_ref().map_or(0, Value::size));
                v.as_ref().and_then(Value::text).unwrap_or_default().into()
            };
            let date = |i: Option<usize>| match i.map(value) {
                Some(Value::Date(d)) => Some(d),
                _ => None,
            };
            let name: String = text(Some(name));
            let flags = more[0].and_then(|i| value(i).int()).unwrap_or_default();
            objects.push(Object {
                system: flags & SYSTEM != 0 || kind == ObjectKind::Table && flags & 2 != 0,
                hidden: flags & 9 != 0 || name.starts_with('~') || name.starts_with("USys"),
                link: (kind == ObjectKind::LinkedTable).then(|| {
                    let connect: String = text(link[2]);
                    let mut table: String = text(link[1]);
                    if connect.starts_with("Text;") {
                        // The name of a file, which can't have its dot as the name of a table.
                        table = table.replace('#', ".");
                    }
                    Link {
                        path: text(link[0]),
                        table,
                        connect: without_password(&connect),
                    }
                }),
                created: date(more[1]),
                modified: date(more[2]),
                name,
                kind,
                id,
                row,
                properties: after.is_some(),
            });
        }
        Ok(Database {
            data,
            head,
            catalog,
            objects,
            lost_objects,
            links: OnceLock::new(),
        })
    }

    fn pages(&self) -> Pages<'_> {
        Pages {
            data: self.data.as_ref(),
            head: &self.head,
        }
    }

    pub fn version(&self) -> Version {
        self.head.version
    }

    /// The Windows code page that the header names: of the text in a Jet 3 file (but see
    /// [`Self::open_as`]), or of the language a later one was made for.
    pub fn code_page(&self) -> u16 {
        self.head.code_page
    }

    /// Whether Access asks for a password before it opens this .mdb file.
    pub fn password_set(&self) -> bool {
        !self.head.password.is_empty()
    }

    /// Whether `password` is the one that Access asks for.
    pub fn is_password(&self, password: &str) -> bool {
        let jet3 = self.version() == Version::Jet3;
        text::is_stored(&self.head.password, password, jet3)
    }

    /// Whether the file ends in the middle of a page.
    pub fn truncated(&self) -> bool {
        !self
            .data
            .as_ref()
            .len()
            .is_multiple_of(self.head.layout.page)
    }

    /// Tables, queries, forms, reports, macros and modules, in the order of the file.
    pub fn objects(&self) -> &[Object] {
        &self.objects
    }

    /// Entries of the list of objects that can't be read, or only without the properties of the
    /// object, as far as it is known.
    pub fn lost_objects(&self) -> u32 {
        self.lost_objects
    }

    /// Opens a table. Its rows are found by [`Self::index`].
    pub fn table(&self, object: &Object) -> Result<Table, Error> {
        if object.kind != ObjectKind::Table {
            return Err(Error::NoRows);
        }
        let p = self.pages();
        let mut table = Table::open(p, page_of(object.id), &object.name)?;
        let stored = self.catalog.column("LvProp").filter(|_| object.properties);
        let stored = stored.and_then(|i| self.cell(&self.catalog, object.row, i, MAX_PROPERTIES));
        if let Some(Value::Bytes(b)) = stored {
            for (name, properties) in props::read(&b, self.head.encoding) {
                match table.column(&name) {
                    Some(i) => table.columns[i].properties = properties,
                    None if name.is_empty() => table.properties = properties,
                    None => {}
                }
            }
        }
        for c in &mut table.columns {
            if c.calculated {
                // The type in the definition is only a stand-in.
                c.kind = match c.properties.int("ResultType") {
                    Some(kind) => Kind::from(kind as u8),
                    None => Kind::Unknown(0),
                };
                if c.kind != Kind::Text {
                    c.size = 0;
                }
            }
            if c.kind == Kind::Complex {
                let link = self.complex_link(c.complex_id);
                c.complex = Some(link.map_or(ComplexKind::Unknown, |l| {
                    *l.kind.get_or_init(|| {
                        let shape = Table::open(p, l.shape, "").ok();
                        shape.map_or(ComplexKind::Unknown, |s| complex::kind(&s))
                    })
                }));
            }
        }
        Ok(table)
    }

    /// Looks for rows on up to `pages` more pages of the table; true when all have been found.
    /// Rows come in the order of the file.
    pub fn index(&self, table: &mut Table, pages: usize) -> bool {
        table.index(self.pages(), pages);
        table.indexed()
    }

    /// The values of a row, one per column; `None` when it can't be read. At most `limit` bytes
    /// of each long value (Long Text, OLE Object, attachment) are read.
    pub fn row(&self, table: &Table, row: u32, limit: usize) -> Option<Vec<Value>> {
        let r = table.row(self.pages(), row)?;
        let columns = table.columns.iter();
        let left = Cell::new(limit.saturating_add(complex::MAX_LISTED));
        Some(columns.map(|c| self.value(&r, c, limit, &left)).collect())
    }

    /// One value of a row.
    pub fn cell(&self, table: &Table, row: u32, column: usize, limit: usize) -> Option<Value> {
        let r = table.row(self.pages(), row)?;
        let left = Cell::new(limit.saturating_add(complex::MAX_LISTED));
        Some(self.value(&r, table.columns.get(column)?, limit, &left))
    }

    /// The saved queries, with their SQL where it can be rebuilt.
    pub fn queries(&self) -> Vec<Query> {
        let system = self.system("MSysQueries").filter(|t| t.lost_pages == 0);
        let rows = system.and_then(|t| query::rows(self.pages(), &t));
        let rows = rows.unwrap_or_default();
        let queries = self.objects.iter().filter(|o| o.kind == ObjectKind::Query);
        queries
            .map(|o| {
                let from = rows.partition_point(|r| r.query < o.id);
                let to = rows.partition_point(|r| r.query <= o.id);
                Query {
                    name: o.name.clone(),
                    hidden: o.hidden,
                    sql: query::sql(&rows[from..to]),
                }
            })
            .collect()
    }

    /// A system table, with all its rows found.
    fn system(&self, name: &str) -> Option<Table> {
        let mut tables = self.objects.iter().filter(|o| o.kind == ObjectKind::Table);
        let object = tables.find(|o| o.name == name)?;
        let mut table = Table::open(self.pages(), page_of(object.id), name).ok()?;
        table.index(self.pages(), usize::MAX);
        Some(table)
    }

    /// `left` is what the values of complex columns may still take.
    fn value(
        &self,
        row: &table::Row<'_>,
        column: &Column,
        limit: usize,
        left: &Cell<usize>,
    ) -> Value {
        let p = self.pages();
        let value = row.value(p, column, limit);
        let (Kind::Complex, Value::Int(number)) = (column.kind, &value) else {
            return value;
        };
        let values = column.values.get_or_init(|| {
            let link = self.complex_link(column.complex_id)?;
            let read = || {
                let shape = Table::open(p, link.shape, "").ok()?;
                let flat = Table::open(p, link.flat, "").ok()?;
                complex::Values::read(p, &shape, flat).map(Arc::new)
            };
            link.values.get_or_init(read).clone()
        });
        Value::Complex(match values {
            Some(v) => v.list(p, *number, limit, left),
            None => Complex::Unknown,
        })
    }

    fn complex_link(&self, id: u32) -> Option<&ComplexLink> {
        let links = self.links.get_or_init(|| {
            let read = || {
                let t = self.system("MSysComplexColumns")?;
                let p = self.pages();
                let id = t.column("ComplexID")?;
                let flat = t.column("FlatTableID")?;
                let shape = t.column("ComplexTypeObjectID")?;
                let rows = (0..t.rows()).filter_map(|n| t.row(p, n));
                let links = rows.filter_map(|r| {
                    let int = |i: usize| {
                        let n = r.value(p, &t.columns[i], 0).int()?;
                        u32::try_from(n).ok()
                    };
                    let link = ComplexLink {
                        flat: int(flat)?,
                        shape: int(shape)?,
                        kind: OnceLock::new(),
                        values: OnceLock::new(),
                    };
                    Some((int(id)?, link))
                });
                let (mut all, mut seen) = (HashMap::new(), HashSet::new());
                for (id, link) in links {
                    // Each column has its own table of values.
                    if seen.insert(link.flat) {
                        all.entry(id).or_insert(link);
                    }
                }
                Some(all)
            };
            read().unwrap_or_default()
        });
        links.get(&id)
    }
}

/// The page of the definition of a table, by its number in the list of objects.
fn page_of(id: i32) -> u32 {
    id as u32 & 0xFF_FFFF
}

/// A connection string without the parts that hold a password.
fn without_password(connect: &str) -> String {
    let secret = |part: &str| {
        let key = part.split('=').next().unwrap_or_default().trim();
        part.contains('=')
            && (key.eq_ignore_ascii_case("pwd") || key.eq_ignore_ascii_case("password"))
    };
    let parts: Vec<_> = connect.split(';').filter(|p| !secret(p)).collect();
    parts.join(";")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections() {
        assert_eq!(
            without_password("ODBC;DSN=a;UID=b;PWD=c;DATABASE=d"),
            "ODBC;DSN=a;UID=b;DATABASE=d"
        );
        assert_eq!(
            without_password("MS Access;Password=x;DATABASE=C:\\a.mdb"),
            "MS Access;DATABASE=C:\\a.mdb"
        );
    }
}
