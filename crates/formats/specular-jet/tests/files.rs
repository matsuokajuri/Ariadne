//! Files made here, page by page, and the samples in `SPECULAR_JET_SAMPLES`: a folder with the
//! databases of the jetdb tests (`V1997/testV1997.mdb`, `testdata/db2013-enc.accdb`, ...).

use std::path::PathBuf;

use specular_jet::*;

const BOOL: u8 = 1;
const LONG: u8 = 4;
const TEXT: u8 = 10;
const MEMO: u8 = 12;
const INTEGER: u8 = 3;
const COMPLEX: u8 = 18;

/// A field's bytes; Yes is `Some` of none.
type Cell = Option<Vec<u8>>;
type Columns<'a> = &'a [(&'a str, u8)];

fn rc4(key: &[u8], data: &mut [u8]) {
    let mut s: Vec<u8> = (0..=255).collect();
    let mut j = 0;
    for i in 0..256 {
        j = (j + usize::from(s[i]) + usize::from(key[i % key.len()])) % 256;
        s.swap(i, j);
    }
    let (mut i, mut j) = (0, 0);
    for b in data {
        i = (i + 1) % 256;
        j = (j + usize::from(s[i])) % 256;
        s.swap(i, j);
        *b ^= s[(usize::from(s[i]) + usize::from(s[j])) % 256];
    }
}

struct Maker {
    jet3: bool,
    /// The first two are the header and the usage maps.
    pages: Vec<Vec<u8>>,
    /// Of each usage map: the pages of a table.
    maps: Vec<Vec<usize>>,
}

impl Maker {
    fn new(jet3: bool) -> Maker {
        let mut m = Maker {
            jet3,
            pages: vec![],
            maps: vec![],
        };
        let mut head = vec![0; m.size()];
        head[..20].copy_from_slice(b"\0\x01\0\0Standard Jet DB\0");
        head[0x14] = u8::from(!jet3);
        head[0x3C..0x3E].copy_from_slice(&1251u16.to_le_bytes());
        m.pages = vec![head, vec![0; m.size()]];
        m
    }

    fn size(&self) -> usize {
        if self.jet3 { 2048 } else { 4096 }
    }

    /// Bytes of a data page before the slots.
    fn head(&self) -> usize {
        if self.jet3 { 10 } else { 14 }
    }

    fn data_page(&mut self, owner: u32) -> usize {
        let mut page = vec![0; self.size()];
        page[..2].copy_from_slice(&[1, 1]);
        page[4..8].copy_from_slice(&owner.to_le_bytes());
        self.pages.push(page);
        self.pages.len() - 1
    }

    /// Puts bytes in a new slot of a page, if there is room; gives the slot's number.
    fn put(&mut self, page: usize, flags: u16, bytes: &[u8]) -> Option<usize> {
        let (head, size) = (self.head(), self.size());
        let p = &mut self.pages[page];
        let at = |p: &[u8], i: usize| usize::from(u16::from_le_bytes([p[i], p[i + 1]]));
        let n = at(p, head - 2);
        let end = if n == 0 {
            size
        } else {
            at(p, head + 2 * n - 2) & 0x1FFF
        };
        let start = end.checked_sub(bytes.len())?;
        if start < head + 2 * n + 2 {
            return None;
        }
        p[start..end].copy_from_slice(bytes);
        p[head + 2 * n..][..2].copy_from_slice(&(start as u16 | flags).to_le_bytes());
        p[head - 2..head].copy_from_slice(&(n as u16 + 1).to_le_bytes());
        Some(n)
    }

    /// Makes the definition of a table; gives its page.
    fn table(&mut self, columns: Columns<'_>) -> usize {
        let (jet3, page) = (self.jet3, self.pages.len());
        let (body, span, count, owned) = if jet3 {
            (43, 18, 25, 35)
        } else {
            (63, 25, 45, 55)
        };
        let mut b = vec![0; body];
        b[..2].copy_from_slice(&[2, 1]);
        b[count..count + 2].copy_from_slice(&(columns.len() as u16).to_le_bytes());
        let map = (1 << 8 | self.maps.len() as u32).to_le_bytes();
        b[owned..owned + 4].copy_from_slice(&map);
        self.maps.push(vec![]);
        let (mut at, mut var) = (0u16, 0u16);
        for (i, (_, kind)) in columns.iter().enumerate() {
            let fixed = fixed(*kind);
            let mut c = vec![0; span];
            let order = [i as u16, var, i as u16].map(u16::to_le_bytes).concat();
            let place = [at, if *kind == TEXT { 100 } else { 0 }];
            let place = place.map(u16::to_le_bytes).concat();
            c[0] = *kind;
            let (number, flags, places) = if jet3 { (1, 13, 14) } else { (5, 15, 21) };
            c[number..number + 6].copy_from_slice(&order);
            c[flags] = u8::from(fixed.is_some());
            c[places..places + 4].copy_from_slice(&place);
            at += fixed.unwrap_or(0);
            var += u16::from(fixed.is_none());
            b.extend(c);
        }
        for (name, _) in columns {
            if jet3 {
                b.push(name.len() as u8);
                b.extend(name.bytes());
            } else {
                b.extend((name.len() as u16 * 2).to_le_bytes());
                b.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
            }
        }
        b.resize(self.size(), 0);
        self.pages.push(b);
        page
    }

    fn row(&self, columns: Columns<'_>, cells: &[Cell]) -> Vec<u8> {
        let mut b = vec![cells.len() as u8];
        if !self.jet3 {
            b.push(0);
        }
        let columns = columns.iter().zip(cells);
        let mut mask = vec![0u8; cells.len().div_ceil(8)];
        for (i, ((_, kind), cell)) in columns.clone().enumerate() {
            mask[i / 8] |= u8::from(cell.is_some()) << (i % 8);
            if let Some(size) = fixed(*kind) {
                let mut cell = cell.clone().unwrap_or_default();
                cell.resize(size.into(), 0);
                b.extend(cell);
            }
        }
        let mut starts = vec![];
        for (_, cell) in columns.filter(|((_, kind), _)| fixed(*kind).is_none()) {
            starts.push(b.len());
            b.extend(cell.iter().flatten());
        }
        let count = starts.len();
        starts.push(b.len());
        if self.jet3 {
            b.extend(starts.iter().rev().map(|s| *s as u8));
            // From which value on another 256 is added to the start.
            for jump in (1..=(b.len() + 1 + mask.len()) / 256).rev() {
                b.push(starts.partition_point(|s| *s < 256 * jump) as u8);
            }
            b.push(count as u8);
        } else {
            starts
                .iter()
                .rev()
                .chain([&count])
                .for_each(|s| b.extend((*s as u16).to_le_bytes()));
        }
        b.extend(mask);
        b
    }

    /// Adds a stored row to a table; gives its page and slot.
    fn add(&mut self, table: usize, flags: u16, row: &[u8]) -> (usize, usize) {
        // The map of a table is where its definition says.
        let at = if self.jet3 { 35 } else { 55 };
        let map = usize::from(self.pages[table][at]);
        let rows = if self.jet3 { 12 } else { 16 };
        if flags & 0x8000 == 0 {
            self.pages[table][rows] = self.pages[table][rows].wrapping_add(1);
        }
        let last = self.maps[map].last().copied();
        if let Some((page, slot)) = last.and_then(|p| Some((p, self.put(p, flags, row)?))) {
            return (page, slot);
        }
        let page = self.data_page(table as u32);
        self.maps[map].push(page);
        (page, self.put(page, flags, row).unwrap())
    }

    fn finish(mut self) -> Vec<u8> {
        self.pages[1][..2].copy_from_slice(&[1, 1]);
        for pages in std::mem::take(&mut self.maps) {
            let mut map = vec![0; 5 + 64];
            for p in pages {
                map[5 + p / 8] |= 1 << (p % 8);
            }
            self.put(1, 0, &map).unwrap();
        }
        rc4(&[0xC7, 0xDA, 0x39, 0x6B], &mut self.pages[0][0x18..0x96]);
        self.pages.concat()
    }
}

/// The size of a type of fixed size.
fn fixed(kind: u8) -> Option<u16> {
    match kind {
        BOOL => Some(0),
        INTEGER => Some(2),
        LONG | COMPLEX => Some(4),
        _ => None,
    }
}

const OBJECTS: Columns<'_> = &[
    ("Id", LONG),
    ("Name", TEXT),
    ("Type", INTEGER),
    ("Flags", LONG),
    ("Database", MEMO),
    ("ForeignName", TEXT),
    ("Connect", MEMO),
];
const THINGS: Columns<'_> = &[
    ("N", LONG),
    ("Yes", BOOL),
    ("Txt", TEXT),
    ("Mem", MEMO),
    ("Late", LONG),
];

fn int(n: i32) -> Cell {
    Some(n.to_le_bytes().into())
}

fn short(jet3: bool, s: &str) -> Vec<u8> {
    match jet3 {
        true => s.bytes().collect(),
        false => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
    }
}

/// The field of a long value that is in the row.
fn inline(jet3: bool, s: &str) -> Vec<u8> {
    let s = short(jet3, s);
    let head = [0x8000_0000 | s.len() as u32, 0, 0].map(u32::to_le_bytes);
    [head.concat(), s].concat()
}

/// A database with the table `Things` of `many` rows and a few special ones.
fn made(jet3: bool, many: i32) -> Vec<u8> {
    let mut m = Maker::new(jet3);
    let objects = m.table(OBJECTS);
    assert_eq!(objects, 2);
    let things = m.table(THINGS);
    for (id, name, kind, flags, link) in [
        (2, "MSysObjects", 1, i32::MIN, None),
        (things as i32, "Things", 1, 0, None),
        (900, "Far", 6, 0, Some(("C:\\x.mdb", "Near", ";PWD=p"))),
        (901, "A form", -32768, 8, None),
        (902, "Tables", 3, 0, None),
    ] {
        let part = |s: Option<&str>| s.map(|s| inline(jet3, s));
        let cells = [
            int(id),
            Some(short(jet3, name)),
            Some((kind as i16).to_le_bytes().into()),
            int(flags),
            part(link.map(|l| l.0)),
            link.map(|l| short(jet3, l.1)),
            part(link.map(|l| l.2)),
        ];
        let row = m.row(OBJECTS, &cells);
        m.add(objects, 0, &row);
    }
    // Long values: one that fits on a page, and one in three pieces.
    let page = m.data_page(u32::from_le_bytes(*b"LVAL"));
    let slot = m.put(page, 0, &short(jet3, &"one ".repeat(200))).unwrap();
    let one = [
        0x4000_0000 | (800 * if jet3 { 1 } else { 2 }),
        (page << 8 | slot) as u32,
        0,
    ];
    let text = short(jet3, &"three ".repeat(400));
    let mut next = 0u32;
    for piece in text.chunks(text.len() / 3).rev() {
        let page = m.data_page(u32::from_le_bytes(*b"LVAL"));
        let slot = m.put(page, 0, &[&next.to_le_bytes(), piece].concat());
        next = (page << 8 | slot.unwrap()) as u32;
    }
    let three = [text.len() as u32, next, 0];
    let [one, three] = [one, three].map(|h| h.map(u32::to_le_bytes).concat());

    let full = |n: i32, text: &str, memo: Vec<u8>| {
        let text = Some(short(jet3, text));
        [int(n), Some(vec![]), text, Some(memo), int(n * 2)]
    };
    let row = m.row(THINGS, &full(1, "one", one));
    m.add(things, 0, &row);
    let row = m.row(THINGS, &full(2, &"long".repeat(60), three));
    m.add(things, 0, &row);
    let row = m.row(THINGS, &[None, None, None, None, None]);
    m.add(things, 0, &row);
    // Written before the last column was made.
    let row = m.row(&THINGS[..4], &[int(4), None, Some(vec![]), Some(vec![])]);
    m.add(things, 0, &row);
    // Deleted, then moved.
    let row = m.row(THINGS, &full(5, "deleted", inline(jet3, "")));
    m.add(things, 0xC000, &row);
    let row = m.row(THINGS, &full(6, "moved", inline(jet3, "in the row")));
    let (page, slot) = m.add(things, 0x8000, &row);
    m.add(things, 0x4000, &((page << 8 | slot) as u32).to_le_bytes());
    for n in 100..100 + many {
        let row = m.row(THINGS, &full(n, &format!("row {n}"), inline(jet3, "m")));
        m.add(things, 0, &row);
    }
    m.finish()
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

fn memo(s: &str) -> Value {
    Value::Memo(s.into())
}

#[test]
fn made_databases() {
    for jet3 in [true, false] {
        let data = made(jet3, 3000);
        assert!(sniff(&data));
        let db = Database::open(&data[..], None).unwrap();
        let version = if jet3 { Version::Jet3 } else { Version::Jet4 };
        assert_eq!((db.version(), db.code_page()), (version, 1251));
        assert!(!db.password_set() && !db.truncated() && db.lost_objects() == 0);
        let [system, things, far, form] = db.objects() else {
            panic!("{:?}", db.objects());
        };
        assert!(system.system && !things.system && !things.hidden);
        assert_eq!((form.kind, form.hidden), (ObjectKind::Form, true));
        assert_eq!(form.name, "A form");
        assert_eq!(far.kind, ObjectKind::LinkedTable);
        let link = Link {
            path: "C:\\x.mdb".into(),
            table: "Near".into(),
            connect: String::new(),
        };
        assert_eq!(far.link, Some(link));
        assert_eq!(db.table(far).err(), Some(Error::NoRows));

        let mut t = db.table(things).unwrap();
        let kinds: Vec<_> = t.columns.iter().map(|c| (&*c.name, c.kind)).collect();
        assert_eq!(
            kinds[1..4],
            [
                ("Yes", Kind::Bool),
                ("Txt", Kind::Text),
                ("Mem", Kind::Memo)
            ]
        );
        assert!(!db.index(&mut t, 1));
        let first = t.rows();
        assert!((5..3000).contains(&first));
        assert!(db.index(&mut t, usize::MAX));
        assert_eq!((t.rows(), t.lost_pages), (3005, 0));
        let row = |n, limit| db.row(&t, n, limit).unwrap();
        let (int, yes) = (Value::Int, Value::Bool(true));
        assert_eq!(
            row(0, 9999),
            [
                int(1),
                yes.clone(),
                text("one"),
                memo(&"one ".repeat(200)),
                int(2)
            ]
        );
        let long = "long".repeat(60);
        assert_eq!(
            row(1, 9999),
            [
                int(2),
                yes.clone(),
                text(&long),
                memo(&"three ".repeat(400)),
                int(4)
            ]
        );
        assert_eq!(
            row(1, 6)[3],
            Value::Cut {
                start: memo(if jet3 { "three " } else { "thr" }).into(),
                size: if jet3 { 2400 } else { 4800 },
                damaged: false,
            }
        );
        let null = || Value::Null;
        assert_eq!(
            row(2, 9),
            [null(), Value::Bool(false), null(), null(), null()]
        );
        assert_eq!(
            row(3, 9),
            [int(4), Value::Bool(false), text(""), memo(""), null()]
        );
        assert_eq!(
            row(4, 99),
            [
                int(6),
                yes.clone(),
                text("moved"),
                memo("in the row"),
                int(12)
            ]
        );
        for n in [5, first - 1, first, 1777, 3004] {
            let number = i64::from(n) + 95;
            assert_eq!(row(n, 9)[0], int(number));
            assert_eq!(db.cell(&t, n, 2, 9), Some(text(&format!("row {number}"))));
        }
        assert_eq!(db.row(&t, 3005, 9), None);
        assert_eq!(db.cell(&t, 0, 5, 9), None);
    }
}

#[test]
fn what_is_missing_is_told() {
    let data = made(false, 3000);
    let whole = data.len();
    // Without the last two pages, and with one that is written over.
    let mut cut = data[..whole - 2 * 4096 - 100].to_vec();
    let page = cut.len() / 4096 - 1;
    cut[page * 4096..][..4096].fill(0);
    let db = Database::open(cut, None).unwrap();
    assert!(db.truncated());
    let mut t = db.table(&db.objects()[1]).unwrap();
    assert!(db.index(&mut t, usize::MAX));
    assert_eq!(t.lost_pages, 3);
    let unreadable = (0..t.rows()).filter(|n| db.row(&t, *n, 99).is_none());
    // The page that is cut lacks its end, where its first rows are.
    assert!(unreadable.count() > 0);
    // The code page may be another one than the header says.
    let mut data = made(true, 0);
    let at = data.windows(8).position(|w| w == b"MSysObje").unwrap();
    data[at..at + 8].copy_from_slice(&[0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2, b' ', b' ']);
    let name = |code_page| {
        let db = Database::open_as(&data[..], None, code_page).unwrap();
        db.objects()[0].name.clone()
    };
    assert!(name(None).starts_with("Привет"));
    assert!(name(Some(1252)).starts_with("Ïðèâåò"));
}

/// A field with a text of `size` bytes, which is one page that leads to itself. A file must be as
/// long as that.
fn endless(m: &mut Maker, size: u32) -> Vec<u8> {
    let page = m.data_page(u32::from_le_bytes(*b"LVAL"));
    let text = short(false, &"字".repeat(2000));
    let next = (page as u32) << 8;
    m.put(page, 0, &[&next.to_le_bytes(), &text[..]].concat());
    [size, next, 0].map(u32::to_le_bytes).concat()
}

fn object(m: &mut Maker, id: i32, name: &str, kind: i16, long: Option<&[u8]>) {
    let cells = [
        int(id),
        Some(short(false, name)),
        Some(kind.to_le_bytes().into()),
        int(0),
        long.map(Into::into),
        None,
        long.map(Into::into),
    ];
    let row = m.row(OBJECTS, &cells);
    m.add(2, 0, &row);
}

#[test]
fn many_objects_with_the_same_text() {
    let mut m = Maker::new(false);
    m.table(OBJECTS);
    let things = m.table(THINGS) as i32;
    // Longer ones are not read.
    let long = endless(&mut m, 1 << 16);
    // Its number, that of a table with another flag, and that of a form: an object of its own.
    for (id, kind) in [
        (things, 1),
        (things, 1),
        (things | 1 << 24, 1),
        (things, -32768),
    ] {
        object(&mut m, id, "Things", kind, None);
    }
    for id in 0..900 {
        object(&mut m, 1000 + id, "Far", 6, Some(&long));
    }
    let mut data = m.finish();
    data.resize(data.len() + (1 << 16), 0);
    let db = Database::open(data, None).unwrap();
    let kinds: Vec<_> = db.objects().iter().map(|o| o.kind).collect();
    assert_eq!(kinds[..2], [ObjectKind::Table, ObjectKind::Form]);
    let links = || db.objects().iter().filter_map(|o| o.link.as_ref());
    assert!(links().all(|l| l.path.len() == 3 << 15 && l.connect.len() == 3 << 15));
    let size: usize = links().map(|l| l.path.len() + l.connect.len()).sum();
    assert!((128 << 20..129 << 20).contains(&size), "{size}");
    assert_eq!(db.lost_objects() as usize, 2 + 900 - links().count());
}

#[test]
fn many_queries_with_the_same_text() {
    const SIZE: usize = 2 << 20;
    const PARTS: Columns<'_> = &[
        ("ObjectId", LONG),
        ("Attribute", INTEGER),
        ("Flag", INTEGER),
        ("Name1", TEXT),
        ("Expression", MEMO),
    ];
    let mut m = Maker::new(false);
    m.table(OBJECTS);
    let parts = m.table(PARTS);
    let long = endless(&mut m, SIZE as u32);
    object(&mut m, parts as i32, "MSysQueries", 1, None);
    for id in 100..150 {
        object(&mut m, id, "Q", 5, None);
        for (part, name, expression) in [(5, Some("T"), None), (6, None, Some(long.clone()))] {
            let part = Some(i16::to_le_bytes(part).into());
            let name = name.map(|n| short(false, n));
            let row = m.row(PARTS, &[int(id), part, None, name, expression]);
            m.add(parts, 0, &row);
        }
    }
    let mut data = m.finish();
    data.resize(data.len() + SIZE, 0);
    let db = Database::open(data, None).unwrap();
    let queries = db.queries();
    let whole = queries.iter().take_while(|q| q.sql.is_some()).count();
    // What does not fit is damaged, not left out.
    assert_eq!(whole, (128 << 20) / (SIZE / 2 * 3));
    assert!(queries[whole..].iter().all(|q| q.sql.is_none()));
    assert_eq!(queries.len(), 50);
}

#[test]
fn values_of_complex_columns() {
    const LINKS: Columns<'_> = &[
        ("ComplexID", LONG),
        ("FlatTableID", LONG),
        ("ComplexTypeObjectID", LONG),
    ];
    const SHAPE: Columns<'_> = &[("Value", TEXT)];
    const FLAT: Columns<'_> = &[("Value", TEXT), ("Of", LONG)];
    const MAIN: Columns<'_> = &[("A", COMPLEX), ("B", COMPLEX), ("C", COMPLEX)];
    let mut m = Maker::new(false);
    m.table(OBJECTS);
    let [links, shape, flat, main] = [LINKS, SHAPE, FLAT, MAIN].map(|c| m.table(c));
    object(&mut m, links as i32, "MSysComplexColumns", 1, None);
    object(&mut m, main as i32, "Main", 1, None);
    // Two columns have the same number; that of the third leads to the same values.
    for (i, id) in [7, 7, 8].into_iter().enumerate() {
        m.pages[main][63 + 25 * i + 11] = id;
    }
    for id in [7, 8] {
        let row = m.row(LINKS, &[int(id), int(flat as i32), int(shape as i32)]);
        m.add(links, 0, &row);
    }
    let many = [
        (1, "one", 1),
        (1, "two", 1),
        (2, "", 40_000),
        (3, "", 70_000),
    ];
    for (of, text, times) in many {
        let text = Some(short(false, text));
        let row = m.row(FLAT, &[text, int(of)]);
        (0..times).for_each(|_| _ = m.add(flat, 0, &row));
    }
    for of in 1..4 {
        let row = m.row(MAIN, &[int(of), int(of), int(of)]);
        m.add(main, 0, &row);
    }
    let db = Database::open(m.finish(), None).unwrap();
    let mut t = db.table(&db.objects()[1]).unwrap();
    assert!(db.index(&mut t, usize::MAX));
    let kinds: Vec<_> = t.columns.iter().map(|c| c.complex.unwrap()).collect();
    let texts = ComplexKind::Values(Kind::Text);
    assert_eq!(kinds, [texts, texts, ComplexKind::Unknown]);
    let unknown = Value::Complex(Complex::Unknown);
    let one = Value::Complex(Complex::Values(vec![text("one"), text("two")]));
    let row = db.row(&t, 0, 99).unwrap();
    assert_eq!(row, [one.clone(), one, unknown.clone()]);
    // As many values as no column has are not listed, nor are more than that in a row.
    let row = db.row(&t, 1, 99).unwrap();
    assert!(matches!(&row[0], Value::Complex(Complex::Values(v)) if v.len() == 40_000));
    assert_eq!(row[1], unknown);
    assert_eq!(db.cell(&t, 2, 0, 99), Some(unknown));
}

fn samples() -> Vec<(PathBuf, Vec<u8>, Option<&'static str>)> {
    let Some(dir) = std::env::var_os("SPECULAR_JET_SAMPLES").map(PathBuf::from) else {
        return vec![];
    };
    [
        ("V1997/testV1997.mdb", None),
        ("V2000/delColTestV2000.mdb", None),
        ("V2010/testV2010.accdb", None),
        ("testdata/db2013-enc.accdb", Some("1234")),
    ]
    .map(|(name, password)| {
        let path = dir.join(name);
        let data = std::fs::read(&path).unwrap();
        (path, data, password)
    })
    .into()
}

/// Reads everything there is; gives the number of rows, and of values and rows that are damaged.
fn read_all(data: &[u8], password: Option<&str>) -> Result<(u64, u64), Error> {
    let db = Database::open(data, password)?;
    let (mut rows, mut bad) = (0, db.lost_objects().into());
    for o in db.objects() {
        let mut t = match db.table(o) {
            Ok(t) => t,
            Err(Error::NoRows) => continue,
            Err(_) => {
                bad += 1;
                continue;
            }
        };
        while !db.index(&mut t, 100) {}
        bad += u64::from(t.declared_rows != t.rows()) + u64::from(t.lost_pages);
        rows += u64::from(t.rows());
        for n in 0..t.rows() {
            let Some(row) = db.row(&t, n, 1 << 16) else {
                bad += 1;
                continue;
            };
            assert_eq!(row.len(), t.columns.len());
            let damaged = |v: &&Value| {
                matches!(v, Value::Damaged | Value::Cut { damaged: true, .. })
                    || matches!(v, Value::Complex(Complex::Unknown))
            };
            bad += row.iter().filter(damaged).count() as u64;
        }
    }
    db.queries();
    Ok((rows, bad))
}

#[test]
fn known_contents() {
    for (path, data, password) in samples() {
        let (rows, bad) = read_all(&data, password).unwrap();
        assert!(
            rows > 50 && bad == 0,
            "{path:?}: {rows} rows, {bad} damaged"
        );
        let db = Database::open(&data[..], password).unwrap();
        let user = db.objects().iter().filter(|o| !o.system);
        let table = user.clone().find(|o| o.kind == ObjectKind::Table).unwrap();
        let mut t = db.table(table).unwrap();
        assert!(db.index(&mut t, usize::MAX));
        let rows: Vec<_> = (0..t.rows()).map(|n| db.row(&t, n, 99).unwrap()).collect();
        let int = Value::Int;
        match &*table.name {
            "Table1" if t.columns[0].name == "A" => {
                assert_eq!(
                    rows[1],
                    [
                        text("abcdefg"),
                        text("hijklmnop"),
                        int(2),
                        int(222),
                        int(333_333_333),
                        Value::Real(444.555),
                        Value::Date(27_293.0),
                        Value::Money(35_000),
                        Value::Bool(true),
                    ]
                );
                assert_eq!(rows[0][..3], [text("a"), text("b"), int(0)]);
                let money = &t.columns[7].properties;
                assert_eq!(money.text("Format"), Some("$#,##0.00;($#,##0.00)"));
                let last = db.objects().last().unwrap();
                assert!(db.table(last).unwrap().columns[1].auto_number);
            }
            "Table1" => {
                let row = |a, b, c, d| [int(a), int(b), text(c), text(d)];
                assert_eq!(rows, [row(0, 2, "foo", "foo2"), row(3, 5, "bar", "bar2")]);
            }
            "Customers" => {
                let field: Vec<_> = rows.iter().map(|r| r[1].clone()).collect();
                let [test, test2, a, c, d, f] = ["Test", "Test2", "a", "c", "d", "f"].map(text);
                assert_eq!(field, [test, test2, a, Value::Null, c, d, f]);
                let open = |p| Database::open(&data[..], p).err();
                assert_eq!(open(None), Some(Error::PasswordNeeded));
                assert_eq!(open(Some("1235")), Some(Error::PasswordWrong));
            }
            name => panic!("{name}"),
        }
    }
}

/// Files that are cut or damaged at any place are read as far as possible, without a panic and
/// without an end that never comes.
#[test]
fn damaged_files() {
    let mut files = vec![(made(true, 40), None), (made(false, 40), None)];
    files.extend(
        samples()
            .into_iter()
            .map(|(_, data, password)| (data, password)),
    );
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for (data, password) in files {
        // Checking the password takes most of the time.
        let rounds = if password.is_some() { 25 } else { 250 };
        for i in 0..rounds {
            let cut = data.len() * i / rounds + random(50);
            _ = read_all(&data[..cut.min(data.len())], password);
        }
        for _ in 0..rounds {
            let mut data = data.clone();
            for _ in 0..1 + random(200) {
                let at = random(data.len());
                data[at] = [0, 0xFF, 0x80, data[at] ^ 1 << random(8), random(256) as u8][random(5)];
            }
            _ = read_all(&data, password);
        }
        // The first pages have the most structure.
        for _ in 0..rounds {
            let mut data = data.clone();
            for _ in 0..1 + random(20) {
                let at = 0x98 + random(data.len().min(5 * 4096) - 0x98);
                data[at] = random(256) as u8;
            }
            _ = read_all(&data, password);
        }
    }
}
