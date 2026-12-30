//! OriginLab 项目文件的结构：开头一行版本号，后面一块接一块，每块前面写着有多长。
//! 先是全部数据列，再是一个个窗口（工作表、矩阵、图形），最后是笔记和项目的目录。
//! 按 liborigin 的读法。

/// 文件里表示“没有值”的数。
const NOTHING: f64 = -1.234_567_89E-300;
/// 组里套组最多几层。
const DEEP: usize = 16;

pub fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub fn i16_at(b: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub fn f64_at(b: &[u8], at: usize) -> Option<f64> {
    let v = f64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?);
    Some(v).filter(|v| v.is_finite())
}

/// 从 `at` 起最多 `most` 个字节，到零为止。
pub fn name_at(b: &[u8], at: usize, most: usize) -> &[u8] {
    let own = b.get(at..).unwrap_or_default();
    until_zero(&own[..own.len().min(most)])
}

pub fn until_zero(b: &[u8]) -> &[u8] {
    b.split(|c| *c == 0).next().unwrap_or_default()
}

/// 一列数据，或者一张矩阵、一条函数曲线。
pub struct Set<'a> {
    /// 所在的工作表，或者矩阵自己的名字。
    pub home: &'a [u8],
    /// 列名；矩阵和函数没有。
    pub column: Option<&'a [u8]>,
    /// 第几张：一本里可以有好几张。
    pub leaf: usize,
    kind: u16,
    unsigned: bool,
    size: usize,
    data: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item<'a> {
    Nothing,
    Number(f64),
    Text(&'a [u8]),
}

impl<'a> Set<'a> {
    fn new(head: &'a [u8], data: &'a [u8], early: bool) -> Option<Set<'a>> {
        let whole = name_at(head, if early { 0x57 } else { 0x58 }, 25);
        let split = whole.iter().rposition(|c| *c == b'_');
        let (home, column) = match split {
            Some(i) if i + 1 < whole.len() => (&whole[..i], Some(&whole[i + 1..])),
            Some(i) => (&whole[..i], None),
            None => (whole, None),
        };
        // 第二张起，名字后面写着 `@2`。
        let own = column.unwrap_or(home);
        let at = own.iter().rposition(|c| *c == b'@');
        let leaf = at.and_then(|i| std::str::from_utf8(&own[i + 1..]).ok()?.parse().ok());
        let own = match (at, leaf) {
            (Some(i), Some(_)) => &own[..i],
            _ => own,
        };
        let (home, column) = match column {
            Some(_) => (home, Some(own)),
            None => (own, None),
        };
        let size = usize::from(*head.get(if early { 0x36 } else { 0x3D })?);
        Some(Set {
            home,
            column,
            leaf: leaf.unwrap_or(1usize).clamp(1, 4096) - 1,
            kind: u16_at(head, 0x16)?,
            unsigned: head.get(0x3F) == Some(&8),
            size: if size == 0 { 8 } else { size },
            data,
        })
    }

    /// 不是数，是一条公式画出的曲线。
    pub fn is_function(&self) -> bool {
        self.column.is_none() && self.kind == 0x6081
    }

    pub fn count(&self) -> usize {
        self.data.len() / self.size
    }

    pub fn get(&self, i: usize) -> Item<'a> {
        let Some(from) = i.checked_mul(self.size) else {
            return Item::Nothing;
        };
        let Some(d) = self.data.get(from..from + self.size) else {
            return Item::Nothing;
        };
        // 数字和文字混着的：第一个字节是 1 的是字。
        let (words, d) = match self.size {
            0..=8 => (false, d),
            _ if self.kind & 0x100 != 0 => (d[0] == 1, d.get(2..).unwrap_or_default()),
            _ => (true, d),
        };
        if words {
            let s = until_zero(d);
            // 不是写给人看的。
            let odd = s
                .iter()
                .any(|c| *c < b' ' && !matches!(c, b'\t' | b'\r' | b'\n'));
            return match s {
                [] => Item::Nothing,
                _ if odd => Item::Nothing,
                _ => Item::Text(s),
            };
        }
        let v = match (self.size.min(d.len()), self.kind & !0x100, self.unsigned) {
            (4, 0x6801, false) => u32_at(d, 0).map(|v| f64::from(v.cast_signed())),
            (4, 0x6801, true) => u32_at(d, 0).map(f64::from),
            (4, ..) => u32_at(d, 0).map(|v| f64::from(f32::from_bits(v))),
            (2, _, false) => i16_at(d, 0).map(f64::from),
            (2, _, true) => u16_at(d, 0).map(f64::from),
            (1, _, false) => d.first().map(|v| f64::from(v.cast_signed())),
            (1, _, true) => d.first().map(|v| f64::from(*v)),
            _ => f64_at(d, 0),
        };
        match v {
            Some(v) if v.is_finite() && v != NOTHING => Item::Number(v),
            _ => Item::Nothing,
        }
    }
}

/// 图层上的一件东西：标题、图例、文本框、线条。
pub struct Mark<'a> {
    pub name: &'a [u8],
    pub head: &'a [u8],
    pub look: &'a [u8],
    pub text: &'a [u8],
}

#[derive(Default)]
pub struct Layer<'a> {
    pub head: &'a [u8],
    pub marks: Vec<Mark<'a>>,
    /// 工作表的一列，或者图上的一条曲线：说明和附带的字。
    pub curves: Vec<(&'a [u8], &'a [u8])>,
    /// 横轴、竖轴的网格、刻度和轴线。
    pub axes: [Vec<&'a [u8]>; 3],
}

pub struct Window<'a> {
    pub name: &'a [u8],
    pub head: &'a [u8],
    pub layers: Vec<Layer<'a>>,
}

pub struct Note<'a> {
    pub name: &'a [u8],
    pub text: &'a [u8],
    /// 不是笔记，是分析结果的记录。
    pub log: bool,
}

#[derive(Default)]
pub struct Project<'a> {
    pub sets: Vec<Set<'a>>,
    pub windows: Vec<Window<'a>>,
    pub notes: Vec<Note<'a>>,
    /// 夹带的其他文件有几个。
    pub enclosed: usize,
    /// 读到一半断了。
    pub torn: bool,
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    /// 一块：长度、换行、内容、换行；空的没有最后那个换行。
    fn block(&mut self) -> Option<&'a [u8]> {
        let n = u32_at(self.b, self.i)? as usize;
        if self.b.get(self.i + 4) != Some(&b'\n') {
            return None;
        }
        let from = self.i + 5;
        let d = self.b.get(from..from.checked_add(n)?)?;
        self.i = from + n + usize::from(n > 0);
        Some(d)
    }

    fn line(&mut self) -> Option<&'a [u8]> {
        let own = self.b.get(self.i..)?;
        let n = memchr::memchr(b'\n', own)?;
        self.i += n + 1;
        Some(&own[..n])
    }

    /// 一串块，到空的为止。
    fn list(&mut self) -> Option<Vec<&'a [u8]>> {
        let mut out = Vec::new();
        loop {
            match self.block()? {
                [] => return Some(out),
                b => out.push(b),
            }
        }
    }

    fn marks(&mut self, deep: usize, out: &mut Vec<Mark<'a>>) -> Option<()> {
        loop {
            let head = self.block()?;
            if head.is_empty() {
                return Some(());
            }
            let look = self.block()?;
            // 一组：长度写着 4，后面直接是组里的每一件。
            let group = matches!(look.len(), 0x5E | 0x0A) && u32_at(self.b, self.i) == Some(4);
            let text = if group {
                if deep == 0 || self.b.get(self.i + 4) != Some(&b'\n') {
                    return None;
                }
                self.i += 5;
                self.marks(deep - 1, out)?;
                &[]
            } else {
                self.block()?
            };
            self.block()?;
            if !group {
                out.push(Mark {
                    name: name_at(head, 0x46, 41),
                    head,
                    look,
                    text,
                });
            }
        }
    }

    fn layer(&mut self) -> Option<Option<Layer<'a>>> {
        let head = self.block()?;
        if head.is_empty() {
            return Some(None);
        }
        let mut out = Layer {
            head,
            ..Layer::default()
        };
        self.marks(DEEP, &mut out.marks)?;
        loop {
            let head = self.block()?;
            if head.is_empty() {
                break;
            }
            out.curves.push((head, self.block()?));
        }
        // 轴上断开的地方。
        self.list()?;
        for a in &mut out.axes {
            *a = self.list()?;
        }
        Some(Some(out))
    }

    fn set(&mut self, early: bool) -> Option<Option<Set<'a>>> {
        let head = self.block()?;
        if head.is_empty() {
            return Some(None);
        }
        let data = self.block()?;
        self.block()?;
        Some(Set::new(head, data, early))
    }

    fn folder(&mut self, deep: usize) -> Option<()> {
        self.block()?;
        self.block()?;
        self.block()?;
        // 只写有几项，后面跟着每一项。
        let n = u32_at(self.b, self.i)?;
        self.i += 5;
        for _ in 0..n {
            self.block()?;
        }
        for _ in 0..u32_at(self.block()?, 0)? {
            (0..3).try_for_each(|_| self.block().map(|_| ()))?;
        }
        for _ in 0..u32_at(self.block()?, 0)? {
            self.folder(deep.checked_sub(1)?)?;
        }
        Some(())
    }

    /// 笔记后面的目录和夹带的文件；很早的版本没有。
    fn tail(&mut self) -> Option<usize> {
        self.block()?;
        self.block()?;
        self.folder(64)?;
        self.block()?;
        let head = self.block()?;
        (head.len() == 8)
            .then(|| u32_at(head, 4))?
            .map(|n| n as usize)
    }

    fn project(&mut self, out: &mut Project<'a>) -> Option<()> {
        let first = self.line()?;
        let early = first.get(5) == Some(&b'3');
        self.block()?;
        self.block()?;
        loop {
            // 每一列都占一个号，读不懂的也要占着。
            let from = self.i;
            match self.set(early)? {
                Some(s) => out.sets.push(s),
                None if self.i > from + 5 => out.sets.push(Set {
                    home: &[],
                    column: None,
                    leaf: 0,
                    kind: 0x6081,
                    unsigned: false,
                    size: 8,
                    data: &[],
                }),
                None => break,
            }
        }
        loop {
            let head = self.block()?;
            if head.is_empty() {
                break;
            }
            out.windows.push(Window {
                name: name_at(head, 2, 25),
                head,
                layers: Vec::new(),
            });
            while let Some(l) = self.layer()? {
                out.windows.last_mut()?.layers.push(l);
            }
        }
        // 用户自己的参数：名字一行，后面是一个数。
        while !matches!(self.line()?, [] | [0, ..]) {
            self.i += 9;
        }
        self.block()?;
        if self.i >= self.b.len() {
            return Some(());
        }
        loop {
            let head = self.block()?;
            if head.is_empty() {
                break;
            }
            let (name, text) = (self.block()?, self.block()?);
            let side = |at| u32_at(head, at).unwrap_or(0);
            // 开头可以另有一段标题。
            let label = u32_at(head, 0x3C).map_or(0, |n| n as usize);
            let log = side(8) == 0 || side(12) == 0;
            let skip = if log || label <= 1 { 0 } else { label };
            out.notes.push(Note {
                name: until_zero(name),
                text: until_zero(text.get(skip..).unwrap_or(text)),
                log,
            });
        }
        out.enclosed = self.tail().unwrap_or(0);
        Some(())
    }
}

/// 2018 版起换了写法的那种。
pub fn is_new(b: &[u8]) -> bool {
    b.starts_with(b"CPYUA ")
}

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"CPYA ") || is_new(b)
}

pub fn read(b: &[u8]) -> Project<'_> {
    let mut out = Project::default();
    out.torn = Reader { b, i: 0 }.project(&mut out).is_none();
    out
}
