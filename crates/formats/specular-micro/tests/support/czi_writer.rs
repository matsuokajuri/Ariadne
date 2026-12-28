//! A tiny CZI writer for tests: tiles, metadata and attachments in, a file out.

/// One tile. `dims`: its position in the dimensions besides X, Y (letter, start).
#[derive(Clone, Default)]
pub struct Tile {
    pub dims: Vec<(char, i32)>,
    pub x: i32,
    pub y: i32,
    /// What it covers, and its stored size when that is smaller.
    pub size: (i32, i32),
    pub stored: Option<(i32, i32)>,
    pub pixel: i32,
    pub coding: i32,
    pub part: i32,
    pub data: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct Doc {
    pub tiles: Vec<Tile>,
    /// What goes inside `<Metadata>`.
    pub metadata: String,
    /// Name, type, bytes.
    pub attachments: Vec<(String, String, Vec<u8>)>,
    pub id: u8,
    pub primary: u8,
    pub part: i32,
}

fn segment(out: &mut Vec<u8>, name: &[u8], data: &[u8]) -> u64 {
    let pos = out.len() as u64;
    out.extend(name);
    out.resize(pos as usize + 16, 0);
    out.extend((data.len().next_multiple_of(32) as u64).to_le_bytes());
    out.extend((data.len() as u64).to_le_bytes());
    out.extend(data);
    out.resize(out.len().next_multiple_of(32), 0);
    pos
}

fn entry(t: &Tile, pos: u64) -> Vec<u8> {
    let mut b = b"DV".to_vec();
    b.extend(t.pixel.to_le_bytes());
    b.extend(pos.to_le_bytes());
    b.extend(t.part.to_le_bytes());
    b.extend(t.coding.to_le_bytes());
    b.extend([u8::from(t.stored.is_some()), 0, 0, 0, 0, 0]);
    b.extend((t.dims.len() as i32 + 2).to_le_bytes());
    let mut dim = |c: char, start: i32, size: i32, stored: i32| {
        b.extend([c as u8, 0, 0, 0]);
        b.extend(start.to_le_bytes());
        b.extend(size.to_le_bytes());
        b.extend((start as f32).to_le_bytes());
        b.extend(stored.to_le_bytes());
    };
    // A stored size of 0 means the size itself.
    let stored = t.stored.unwrap_or((0, 0));
    dim('X', t.x, t.size.0, stored.0);
    dim('Y', t.y, t.size.1, stored.1);
    for &(c, v) in &t.dims {
        dim(c, v, 1, 1);
    }
    b
}

impl Doc {
    /// The file. `others`: the tiles in further files of the document, with their positions.
    pub fn write_with(&self, others: &[(Tile, u64)]) -> (Vec<u8>, Vec<u64>) {
        let mut out = Vec::new();
        segment(&mut out, b"ZISRAWFILE", &[0; 512]);
        let mut places = Vec::new();
        for t in &self.tiles {
            let pos = out.len() as u64;
            let meta = b"<METADATA />";
            let mut d = Vec::new();
            d.extend((meta.len() as i32).to_le_bytes());
            d.extend(0i32.to_le_bytes());
            d.extend((t.data.len() as u64).to_le_bytes());
            d.extend(entry(t, pos));
            d.resize(d.len().max(256), 0);
            d.extend(meta);
            d.extend(&t.data);
            segment(&mut out, b"ZISRAWSUBBLOCK", &d);
            places.push(pos);
        }
        let xml = format!(
            "<?xml version=\"1.0\"?><ImageDocument><Metadata>{}</Metadata></ImageDocument>",
            self.metadata
        );
        let mut d = (xml.len() as i32).to_le_bytes().to_vec();
        d.resize(256, 0);
        d.extend(xml.as_bytes());
        let metadata = segment(&mut out, b"ZISRAWMETADATA", &d);

        let mut list = (self.attachments.len() as i32).to_le_bytes().to_vec();
        list.resize(256, 0);
        for (name, kind, bytes) in &self.attachments {
            let mut e = b"A1".to_vec();
            e.resize(12, 0);
            e.extend((out.len() as u64).to_le_bytes());
            e.resize(40, 0);
            e.extend(kind.as_bytes());
            e.resize(48, 0);
            e.extend(name.as_bytes());
            e.resize(128, 0);
            list.extend(&e);
            let mut d = (bytes.len() as i32).to_le_bytes().to_vec();
            d.resize(16, 0);
            d.extend(&e);
            d.resize(256, 0);
            d.extend(bytes);
            segment(&mut out, b"ZISRAWATTACH", &d);
        }
        let attachments = segment(&mut out, b"ZISRAWATTDIR", &list);

        let all = self.tiles.iter().zip(places.iter().copied());
        let all: Vec<_> = all.chain(others.iter().map(|(t, pos)| (t, *pos))).collect();
        let mut d = (all.len() as i32).to_le_bytes().to_vec();
        d.resize(128, 0);
        for (t, pos) in all {
            d.extend(entry(t, pos));
        }
        let directory = segment(&mut out, b"ZISRAWDIRECTORY", &d);

        let h = &mut out[32..];
        h[..4].copy_from_slice(&1i32.to_le_bytes());
        h[16..32].fill(self.primary);
        h[32..48].fill(self.id);
        h[48..52].copy_from_slice(&self.part.to_le_bytes());
        h[52..60].copy_from_slice(&directory.to_le_bytes());
        h[60..68].copy_from_slice(&metadata.to_le_bytes());
        h[72..80].copy_from_slice(&attachments.to_le_bytes());
        (out, places)
    }

    pub fn write(&self) -> Vec<u8> {
        self.write_with(&[]).0
    }
}
