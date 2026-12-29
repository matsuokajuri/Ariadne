//! Minecraft's named binary tags: big-endian on computers (usually in gzip), little-endian
//! in the Bedrock edition.

/// Tags inside tags.
const DEEPEST: usize = 64;

#[derive(Debug)]
pub(crate) enum Tag<'a> {
    Whole(i64),
    Real,
    Bytes(&'a [u8]),
    Text(String),
    List(Vec<Tag<'a>>),
    Map(Vec<(String, Tag<'a>)>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
}

impl<'a> Tag<'a> {
    pub fn get(&self, name: &str) -> Option<&Tag<'a>> {
        match self {
            Tag::Map(all) => all.iter().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn map(&self) -> &[(String, Tag<'a>)] {
        match self {
            Tag::Map(all) => all,
            _ => &[],
        }
    }

    pub fn list(&self) -> &[Tag<'a>] {
        match self {
            Tag::List(all) => all,
            _ => &[],
        }
    }

    pub fn whole(&self) -> Option<i64> {
        match self {
            Tag::Whole(v) => Some(*v),
            _ => None,
        }
    }

    pub fn bytes(&self) -> Option<&'a [u8]> {
        match self {
            Tag::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// Whole numbers, however they are kept.
    pub fn wholes(&self) -> Vec<i64> {
        match self {
            Tag::List(all) => all.iter().filter_map(Tag::whole).collect(),
            Tag::Ints(all) => all.iter().map(|v| i64::from(*v)).collect(),
            Tag::Longs(all) => all.clone(),
            _ => Vec::new(),
        }
    }

    /// A value as it is written after the name of a block.
    pub fn text(&self) -> String {
        match self {
            Tag::Text(t) => t.clone(),
            Tag::Whole(v) => v.to_string(),
            _ => String::new(),
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    little: bool,
}

/// The outermost tag, without its name.
pub(crate) fn read(b: &[u8], little: bool) -> Option<Tag<'_>> {
    let mut r = Reader { b, at: 0, little };
    let kind = r.take(1)?[0];
    if kind != 10 {
        return None;
    }
    r.text()?;
    r.tag(kind, 0)
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(b)
    }

    fn whole(&mut self, n: usize) -> Option<i64> {
        let own = self.take(n)?;
        let mut all = [0; 8];
        all[..n].copy_from_slice(own);
        if !self.little {
            all[..n].reverse();
        }
        let empty = 64 - 8 * n as u32;
        Some(i64::from_le_bytes(all) << empty >> empty)
    }

    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.whole(4)?).ok()
    }

    fn text(&mut self) -> Option<String> {
        let n = self.whole(2)? as u16;
        Some(String::from_utf8_lossy(self.take(usize::from(n))?).into_owned())
    }

    fn tag(&mut self, kind: u8, deep: usize) -> Option<Tag<'a>> {
        if deep > DEEPEST {
            return None;
        }
        Some(match kind {
            1 => Tag::Whole(self.whole(1)?),
            2 => Tag::Whole(self.whole(2)?),
            3 => Tag::Whole(self.whole(4)?),
            4 => Tag::Whole(self.whole(8)?),
            5 => {
                self.take(4)?;
                Tag::Real
            }
            6 => {
                self.take(8)?;
                Tag::Real
            }
            7 => {
                let n = self.count()?;
                Tag::Bytes(self.take(n)?)
            }
            8 => Tag::Text(self.text()?),
            9 => {
                let kind = self.take(1)?[0];
                let n = self.count()?;
                // Ends take no room; a list of them is empty.
                if kind == 0 {
                    return Some(Tag::List(Vec::new()));
                }
                let mut all = Vec::with_capacity(n.min(self.b.len() - self.at));
                for _ in 0..n {
                    all.push(self.tag(kind, deep + 1)?);
                }
                Tag::List(all)
            }
            10 => {
                let mut all = Vec::new();
                loop {
                    let kind = self.take(1)?[0];
                    if kind == 0 {
                        break;
                    }
                    let name = self.text()?;
                    all.push((name, self.tag(kind, deep + 1)?));
                }
                Tag::Map(all)
            }
            11 => {
                let n = self.count()?;
                let mut all = Vec::with_capacity(n.min(self.b.len() / 4));
                for _ in 0..n {
                    all.push(self.whole(4)? as i32);
                }
                Tag::Ints(all)
            }
            12 => {
                let n = self.count()?;
                let mut all = Vec::with_capacity(n.min(self.b.len() / 8));
                for _ in 0..n {
                    all.push(self.whole(8)?);
                }
                Tag::Longs(all)
            }
            _ => return None,
        })
    }
}
