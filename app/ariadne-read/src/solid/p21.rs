//! STEP 文件（ISO 10303-21）的写法：`#12=NAME(参数,…);`，一个编号可以有好几个名字。

use std::collections::HashMap;

#[derive(Clone, Debug)]
pub enum Val<'a> {
    Ref(u64),
    Num(f64),
    Str(&'a [u8]),
    Enum(&'a str),
    /// 带类型的值：`LENGTH_MEASURE(25.4)`，类型名用不着。
    Typed(Vec<Val<'a>>),
    List(Vec<Val<'a>>),
    /// `$` 和 `*`。
    None,
}

impl<'a> Val<'a> {
    pub fn id(&self) -> Option<u64> {
        if let Val::Ref(n) = self {
            Some(*n)
        } else {
            None
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Val::Num(n) => Some(*n),
            Val::Typed(v) => v.first()?.num(),
            _ => None,
        }
    }
    pub fn list(&self) -> &[Val<'a>] {
        if let Val::List(v) = self { v } else { &[] }
    }
    /// `.T.` 是真；没写时当真。
    pub fn yes(&self) -> bool {
        !matches!(self, Val::Enum("F"))
    }
    pub fn text(&self) -> Option<String> {
        if let Val::Str(s) = self {
            Some(words(s)).filter(|s| !s.trim().is_empty())
        } else {
            None
        }
    }
    /// 里面提到的所有编号。
    pub fn each_ref(&self, f: &mut impl FnMut(u64)) {
        match self {
            Val::Ref(n) => f(*n),
            Val::List(v) | Val::Typed(v) => v.iter().for_each(|v| v.each_ref(f)),
            _ => {}
        }
    }
}

#[derive(Debug)]
pub struct Entity<'a> {
    pub name: &'a str,
    pub args: Vec<Val<'a>>,
}

#[derive(Debug, Default)]
pub struct File<'a> {
    pub header: Vec<Entity<'a>>,
    list: Vec<(u64, Vec<Entity<'a>>)>,
    index: HashMap<u64, u32>,
}

impl<'a> File<'a> {
    pub fn parse(b: &'a [u8]) -> Option<File<'a>> {
        let mut r = Reader { b, at: 0 };
        let mut f = File::default();
        r.skip();
        if !r.b[r.at..].starts_with(b"ISO-10303-21") {
            return None;
        }
        r.past(b';');
        loop {
            r.skip();
            match r.peek() {
                None => break,
                Some(b'#') => {
                    // 写坏了的一条跳过去，不影响别的。
                    let at = r.at;
                    if let Some((n, e)) = r.instance() {
                        f.index.insert(n, f.list.len() as u32);
                        f.list.push((n, e));
                    } else {
                        r.at = at;
                        r.past(b';');
                    }
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    let at = r.at;
                    match r.entity() {
                        Some(e) => f.header.push(e),
                        None => r.at = at,
                    }
                    r.past(b';');
                }
                _ => r.past(b';'),
            }
        }
        Some(f)
    }

    pub fn all(&self) -> impl Iterator<Item = (u64, &[Entity<'a>])> {
        self.list.iter().map(|(n, e)| (*n, &e[..]))
    }

    pub fn get(&self, id: u64) -> &[Entity<'a>] {
        self.index
            .get(&id)
            .map_or(&[], |i| &self.list[*i as usize].1)
    }

    /// 只有一个名字时的名字；有几个的返回空的。
    pub fn name(&self, id: u64) -> &'a str {
        if let [e] = self.get(id) { e.name } else { "" }
    }

    pub fn is(&self, id: u64, name: &str) -> bool {
        self.get(id).iter().any(|e| e.name == name)
    }

    pub fn args(&self, id: u64) -> &[Val<'a>] {
        if let [e] = self.get(id) { &e.args } else { &[] }
    }

    /// 某个名字下的参数，不算开头的说明文字（合写时说明文字不在这里）。
    pub fn part(&self, id: u64, name: &str) -> Option<&[Val<'a>]> {
        let list = self.get(id);
        let e = list.iter().find(|e| e.name == name)?;
        if list.len() == 1 {
            e.args.get(1..)
        } else {
            Some(&e.args)
        }
    }

    /// 某一种东西的全部。
    pub fn kind(&self, name: &'static str) -> impl Iterator<Item = u64> {
        self.all()
            .filter(move |(_, e)| e.iter().any(|e| e.name == name))
            .map(|(n, _)| n)
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.at).copied()
    }

    /// 空白和注释。
    fn skip(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_ascii_whitespace() || c == 0 || c == 0xEF || c == 0xBB || c == 0xBF {
                self.at += 1;
            } else if self.b[self.at..].starts_with(b"/*") {
                let rest = &self.b[self.at + 2..];
                self.at += 2 + rest
                    .windows(2)
                    .position(|w| w == b"*/")
                    .map_or(rest.len(), |i| i + 2);
            } else {
                return;
            }
        }
    }

    /// 走到这个字符后面，引号里的不算。
    fn past(&mut self, end: u8) {
        let mut quoted = false;
        while let Some(c) = self.peek() {
            self.at += 1;
            if c == b'\'' {
                quoted = !quoted;
            } else if c == end && !quoted {
                return;
            }
        }
    }

    fn take(&mut self, c: u8) -> Option<()> {
        self.skip();
        (self.peek() == Some(c)).then(|| self.at += 1)
    }

    fn word(&mut self) -> Option<&'a str> {
        let from = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'!')
        {
            self.at += 1;
        }
        std::str::from_utf8(&self.b[from..self.at])
            .ok()
            .filter(|w| !w.is_empty())
    }

    fn number(&mut self) -> Option<u64> {
        let mut n = 0u64;
        let from = self.at;
        while let Some(c) = self.peek().filter(u8::is_ascii_digit) {
            n = n.checked_mul(10)?.checked_add(u64::from(c - b'0'))?;
            self.at += 1;
        }
        (self.at > from).then_some(n)
    }

    fn instance(&mut self) -> Option<(u64, Vec<Entity<'a>>)> {
        self.take(b'#')?;
        let n = self.number()?;
        self.take(b'=')?;
        self.skip();
        let e = if self.peek() == Some(b'(') {
            self.at += 1;
            let mut v = vec![];
            loop {
                self.skip();
                if self.peek()? == b')' {
                    self.at += 1;
                    break v;
                }
                v.push(self.entity()?);
            }
        } else {
            vec![self.entity()?]
        };
        self.take(b';')?;
        Some((n, e))
    }

    fn entity(&mut self) -> Option<Entity<'a>> {
        let name = self.word()?;
        self.take(b'(')?;
        Some(Entity {
            name,
            args: self.values(0)?,
        })
    }

    /// 括号里的，一直到右括号。
    fn values(&mut self, depth: u32) -> Option<Vec<Val<'a>>> {
        if depth > 60 {
            return None;
        }
        let mut v = vec![];
        loop {
            self.skip();
            match self.peek()? {
                b')' => {
                    self.at += 1;
                    return Some(v);
                }
                b',' => self.at += 1,
                _ => v.push(self.value(depth)?),
            }
        }
    }

    fn value(&mut self, depth: u32) -> Option<Val<'a>> {
        Some(match self.peek()? {
            b'#' => {
                self.at += 1;
                Val::Ref(self.number()?)
            }
            b'$' | b'*' => {
                self.at += 1;
                Val::None
            }
            b'\'' => {
                self.at += 1;
                let from = self.at;
                loop {
                    match self.peek()? {
                        b'\'' if self.b.get(self.at + 1) == Some(&b'\'') => self.at += 2,
                        b'\'' => break,
                        _ => self.at += 1,
                    }
                }
                self.at += 1;
                Val::Str(&self.b[from..self.at - 1])
            }
            b'"' => {
                self.at += 1;
                self.past(b'"');
                Val::None
            }
            b'.' if self
                .b
                .get(self.at + 1)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') =>
            {
                self.at += 1;
                let w = self.word()?;
                self.take(b'.')?;
                Val::Enum(w)
            }
            b'(' => {
                self.at += 1;
                Val::List(self.values(depth + 1)?)
            }
            b'+' | b'-' | b'.' | b'0'..=b'9' => {
                let from = self.at;
                while self.peek().is_some_and(|c| {
                    matches!(c, b'+' | b'-' | b'.' | b'0'..=b'9' | b'e' | b'E' | b'D')
                }) {
                    self.at += 1;
                }
                let s = std::str::from_utf8(&self.b[from..self.at]).ok()?;
                Val::Num(
                    s.parse()
                        .ok()
                        .or_else(|| s.replace('D', "E").parse().ok())?,
                )
            }
            c if c.is_ascii_alphabetic() || c == b'!' => {
                self.word()?;
                self.take(b'(')?;
                Val::Typed(self.values(depth + 1)?)
            }
            _ => return None,
        })
    }
}

/// 文字里的转义：`''`、`\X\E9`、`\X2\4E2D6587\X0\`、`\X4\…`、`\S\i`。
/// 不少国产软件直接写 GBK 或 UTF-8，也认。
pub fn words(s: &[u8]) -> String {
    let raw = |b: &[u8]| match std::str::from_utf8(b) {
        Ok(t) => t.to_owned(),
        Err(_) => encoding_rs::GBK
            .decode_without_bom_handling(b)
            .0
            .into_owned(),
    };
    let hex = |b: &[u8]| {
        std::str::from_utf8(b)
            .ok()
            .and_then(|t| u32::from_str_radix(t, 16).ok())
    };
    let (mut out, mut plain, mut i) = (String::new(), vec![], 0);
    while i < s.len() {
        let rest = &s[i..];
        let wide = if rest.starts_with(b"\\X2\\") {
            4
        } else if rest.starts_with(b"\\X4\\") {
            8
        } else {
            0
        };
        let more: Option<(String, usize)> = if wide > 0 {
            let end = rest[4..]
                .windows(4)
                .position(|w| w == b"\\X0\\")
                .unwrap_or(rest.len() - 4);
            let units: Vec<u32> = rest[4..4 + end].chunks(wide).filter_map(hex).collect();
            let t = if wide == 4 {
                String::from_utf16_lossy(&units.iter().map(|u| *u as u16).collect::<Vec<_>>())
            } else {
                units.into_iter().filter_map(char::from_u32).collect()
            };
            Some((t, (4 + end + 4).min(rest.len())))
        } else if rest.starts_with(b"\\X\\") && rest.len() >= 5 {
            hex(&rest[3..5])
                .and_then(char::from_u32)
                .map(|c| (c.to_string(), 5))
        } else if rest.starts_with(b"\\S\\") && rest.len() >= 4 {
            Some((char::from(rest[3] | 0x80).to_string(), 4))
        } else if rest.starts_with(b"''") {
            Some(("'".into(), 2))
        } else if rest.starts_with(b"\\\\") {
            Some(("\\".into(), 2))
        } else {
            None
        };
        if let Some((t, n)) = more {
            out += &raw(&plain);
            plain.clear();
            out += &t;
            i += n;
        } else {
            plain.push(s[i]);
            i += 1;
        }
    }
    out + &raw(&plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_notation() {
        let f = File::parse(b"ISO-10303-21;\nHEADER;\nFILE_NAME('a;b','',(''),(''),'','','');\nENDSEC;\nDATA;\n#1=POINT('',(1.,-2.5E-1,0.));/* #9=X(); */\n#2 = ( A(3,.T.) B(#1,$,LENGTH_MEASURE(25.4)) );\n#3=BAD(((;\n#4=C('\\X2\\4E2D6587\\X0\\it''s');\nENDSEC;\nEND-ISO-10303-21;\n").unwrap();
        assert_eq!(
            f.args(1)[1]
                .list()
                .iter()
                .filter_map(Val::num)
                .collect::<Vec<_>>(),
            [1.0, -0.25, 0.0]
        );
        assert_eq!(f.part(2, "B").unwrap()[2].num(), Some(25.4));
        assert!(f.is(2, "A") && f.part(2, "A").unwrap()[1].yes());
        assert_eq!(f.args(4)[0].text().as_deref(), Some("中文it's"));
        assert_eq!((f.header[0].name, f.all().count()), ("FILE_NAME", 3));
    }
}
