//! Outlook 的邮件：一封信、每个收件人、每个附件都是一组有编号的属性（MAPI）。
//! 存成 .msg 时每个属性是复合文档里的一条流。

use std::collections::HashMap;

use specular_cfb::Cfb;

use super::{Body, Event, File, Letter, rtf, words};

/// 信里夹信，最多多深。
const DEEPEST: usize = 20;

/// 自定义的属性按它在约定里的编号记，和自带的错开。
pub const NAMED: u32 = 0x1_0000;

pub enum Value {
    Text(String),
    Bytes(Vec<u8>),
    Number(i64),
    /// 从 1970 年起多少秒。
    Time(i64),
}

/// 读出来还没解的一个属性：编号、类型、内容。
pub struct Raw {
    pub id: u32,
    pub kind: u16,
    pub data: Vec<u8>,
}

#[derive(Default)]
pub struct Props {
    all: HashMap<u32, Value>,
    /// 单字节文字用的代码页，和正文用的。
    page: u32,
    body_page: u32,
}

/// 从 1601 年起多少个千万分之一秒，换成从 1970 年起多少秒。
pub fn moment(b: &[u8]) -> Option<i64> {
    let v = i64::from_le_bytes(b.get(..8)?.try_into().ok()?);
    // 4501 年是“没有”。
    (0..=915_000_000_000_000_000)
        .contains(&v)
        .then_some(v / 10_000_000 - 11_644_473_600)
        .filter(|_| v > 0)
}

impl Props {
    /// `page`：自己没写用哪个代码页时用的。
    pub fn new(raw: Vec<Raw>, page: u32) -> Props {
        let word = |id: u32| {
            let r = raw.iter().find(|r| r.id == id && r.kind == 3)?;
            Some(u32::from_le_bytes(r.data.get(..4)?.try_into().ok()?))
        };
        let own = word(0x3FFD).or_else(|| word(0x3FDE)).unwrap_or(page);
        let mut out = Props {
            page: own,
            body_page: word(0x3FDE).unwrap_or(own),
            all: HashMap::new(),
        };
        for r in raw {
            let d = &r.data[..];
            let number = |n: usize| {
                let mut v = [0; 8];
                v[..n].copy_from_slice(d.get(..n)?);
                Some(i64::from_le_bytes(v))
            };
            let page = if r.id == 0x1000 { out.body_page } else { own };
            let v = match r.kind {
                0x1F => Some(Value::Text(words::paged(d, 1200))),
                0x1E => Some(Value::Text(words::paged(d, page))),
                0x02 => number(2).map(Value::Number),
                0x03 => number(4).map(Value::Number),
                0x0B => number(1).map(Value::Number),
                0x14 => number(8).map(Value::Number),
                0x40 => moment(d).map(Value::Time),
                0x102 => Some(Value::Bytes(r.data)),
                _ => None,
            };
            let v = match v {
                Some(Value::Text(t)) => Some(Value::Text(t.trim_end_matches('\0').to_owned())),
                v => v,
            };
            if let Some(v) = v {
                out.all.insert(r.id, v);
            }
        }
        out
    }

    pub fn text(&self, id: u32) -> Option<&str> {
        match self.all.get(&id)? {
            Value::Text(t) if !t.trim().is_empty() => Some(t.trim_end()),
            _ => None,
        }
    }

    pub fn bytes(&self, id: u32) -> Option<&[u8]> {
        match self.all.get(&id)? {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn number(&self, id: u32) -> Option<i64> {
        match self.all.get(&id)? {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn time(&self, id: u32) -> Option<i64> {
        match self.all.get(&id)? {
            Value::Time(n) => Some(*n),
            _ => None,
        }
    }

    pub fn page(&self) -> u32 {
        self.page
    }

    /// 名字和地址；`/O=…` 是公司内部的写法，对人没有用。
    fn person(&self, name: &[u32], address: &[u32]) -> Option<(String, String)> {
        let first = |ids: &[u32]| ids.iter().find_map(|id| self.text(*id));
        let mail = address
            .iter()
            .filter_map(|id| self.text(*id))
            .find(|a| a.contains('@'))
            .unwrap_or("");
        let name = first(name).unwrap_or("").trim_matches('\'');
        (!name.is_empty() || !mail.is_empty()).then(|| (name.to_owned(), mail.to_owned()))
    }
}

/// 一个附件；夹着的是信的，`letter` 是它。
#[derive(Default)]
pub struct Attached {
    pub props: Props,
    pub data: Vec<u8>,
    pub size: Option<u64>,
    pub letter: Option<Letter>,
}

impl Attached {
    pub fn new(props: Props, letter: Option<Letter>) -> Attached {
        Attached {
            data: props.bytes(0x3701).unwrap_or(&[]).to_vec(),
            props,
            letter,
            size: None,
        }
    }
}

/// 一封信和它的收件人、附件，换成给人看的。
pub fn letter(p: &Props, people: &[Props], files: Vec<Attached>) -> Letter {
    // 邮箱里存的主题，前面可能有两个字符，说“回复：”那样的词有多长。
    let subject = p.text(0x0037).unwrap_or("");
    let subject = match subject.strip_prefix('\u{1}') {
        Some(s) => s
            .get(s.chars().next().map_or(0, char::len_utf8)..)
            .unwrap_or(""),
        None => subject,
    };
    let mut l = Letter {
        subject: subject.to_owned(),
        date: p.time(0x0039).or_else(|| p.time(0x0E06)),
        ..Letter::default()
    };
    l.from = (p.person(&[0x0042, 0x0C1A], &[0x5D02, 0x5D01, 0x0065, 0x0C1F]))
        .into_iter()
        .collect();
    for one in people {
        let Some(who) = one.person(&[0x3001, 0x5FF6], &[0x39FE, 0x3003]) else {
            continue;
        };
        match one.number(0x0C15).unwrap_or(1) & 0xF {
            2 => l.cc.push(who),
            3 => l.bcc.push(who),
            _ => l.to.push(who),
        }
    }
    // 没有一个个列出来的，用写好的一行。
    let shown = |id: u32| -> Vec<(String, String)> {
        let all = p.text(id).unwrap_or("").split(';');
        let all = all.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        all.map(|n| (n, String::new())).collect()
    };
    if people.is_empty() {
        (l.to, l.cc, l.bcc) = (shown(0x0E04), shown(0x0E03), shown(0x0E02));
    }
    if let Some(b) = body(p) {
        l.bodies.push(b);
    }
    let class = p.text(0x001A).unwrap_or("").to_ascii_lowercase();
    if class.starts_with("ipm.appointment") || class.starts_with("ipm.schedule") {
        l.events.push(Event {
            title: String::new(),
            start: p.time(NAMED | 0x820D).map(super::utc),
            end: p.time(NAMED | 0x820E).map(super::utc),
            place: p.text(NAMED | 0x8208).unwrap_or("").to_owned(),
            whole_day: p.number(NAMED | 0x8215) == Some(1),
            repeat: p.text(NAMED | 0x8232).unwrap_or("").to_owned(),
            ..Event::default()
        });
    }
    // 任务的开始和到期只到日子。
    if class.starts_with("ipm.task") {
        let day = |id: u32| p.time(NAMED | id).map(|t| super::stamp(t)[..10].to_owned());
        l.events.push(Event {
            start: day(0x8104),
            due: day(0x8105),
            whole_day: true,
            ..Event::default()
        });
    }
    if class.starts_with("ipm.contact") {
        l.card = Some(card(p));
    }
    for a in files {
        let f = a.props;
        if let Some(l2) = a.letter {
            l.inside.push(l2);
            continue;
        }
        let name = [0x3707, 0x3704, 0x3001].iter().find_map(|id| f.text(*id));
        l.files.push(File {
            name: name.unwrap_or("").to_owned(),
            kind: f.text(0x370E).unwrap_or("").to_ascii_lowercase(),
            id: f.text(0x3712).map(str::to_owned),
            place: f.text(0x3713).map(str::to_owned),
            data: a.data,
            size: a.size,
        });
    }
    l
}

/// 正文：网页的、富文本的、纯文字的，有哪种用哪种。
fn body(p: &Props) -> Option<Body> {
    let label = format!("cp{}", p.body_page);
    if let Some(t) = p.text(0x1013) {
        return Some(Body::Html(t.to_owned()));
    }
    if let Some(b) = p.bytes(0x1013).filter(|b| !b.is_empty()) {
        let label = (p.body_page != 0).then_some(label.as_str());
        return Some(Body::Html(words::decode(b, label)));
    }
    let text = p.text(0x1000);
    if let Some(b) = p.bytes(0x1009)
        && let Some(r) = rtf::unpack(b)
        && let Some(html) = rtf::html(&r)
    {
        return Some(Body::Html(html));
    }
    text.map(|t| Body::Text(words::even(t).into_owned()))
}

/// 联系人的几样：编号照 Outlook 的约定。
fn card(p: &Props) -> super::Card {
    use super::Field;
    let mut c = super::Card {
        name: p.text(0x3001).or(p.text(0x0037)).unwrap_or("").to_owned(),
        ..super::Card::default()
    };
    let mut add = |f: Field, id: u32| {
        if let Some(t) = p.text(id) {
            c.fields.push((f, words::even(t).into_owned()));
        }
    };
    add(Field::Company, 0x3A16);
    add(Field::Department, 0x3A18);
    add(Field::Title, 0x3A17);
    for id in [0x3A1C, 0x3A08, 0x3A1B, 0x3A09, 0x3A2F, 0x3A1A] {
        add(Field::Phone, id);
    }
    for id in [0x3A24, 0x3A23, 0x3A25] {
        add(Field::Fax, id);
    }
    for id in [0x8083, 0x8093, 0x80A3] {
        add(Field::Mail, NAMED | id);
    }
    for id in [0x801B, 0x801A, 0x801C] {
        add(Field::Address, NAMED | id);
    }
    add(Field::Web, 0x3A51);
    add(Field::Web, 0x3A50);
    c
}

/// 打开一份 .msg；`None`：不是。
pub fn msg(b: &[u8]) -> Option<Letter> {
    let file = Cfb::open(b).ok()?;
    file.exists("__properties_version1.0").then_some(())?;
    let names = names(&file);
    Some(storage(&file, "", 32, 0, &names, 0))
}

/// 自定义属性：在这份文件里的编号 → 约定的编号。
fn names(file: &Cfb<'_>) -> HashMap<u32, u32> {
    let Ok(b) = file.read("__nameid_version1.0/__substg1.0_00030102") else {
        return HashMap::new();
    };
    named(&b)
}

/// 每八个字节一条：约定的编号、哪一组、在这份文件里排第几。
pub fn named(b: &[u8]) -> HashMap<u32, u32> {
    b.chunks_exact(8)
        .filter_map(|e| {
            let id = u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
            let kind = u16::from_le_bytes([e[4], e[5]]);
            let n = u16::from_le_bytes([e[6], e[7]]);
            // 最低位是 1 的用名字，不用编号。
            (kind & 1 == 0).then_some((0x8000 + u32::from(n), id))
        })
        .collect()
}

/// 一个文件夹里的属性；`skip`：开头那几个字节是别的。
fn props(file: &Cfb<'_>, at: &str, skip: usize, page: u32, names: &HashMap<u32, u32>) -> Props {
    let mut raw = Vec::new();
    let known = |id: u32| match names.get(&id) {
        Some(n) if id >= 0x8000 => NAMED | n,
        _ => id,
    };
    if let Ok(b) = file.read(&format!("{at}__properties_version1.0")) {
        for e in b.get(skip..).unwrap_or(&[]).chunks_exact(16) {
            let kind = u16::from_le_bytes([e[0], e[1]]);
            let id = u32::from(u16::from_le_bytes([e[2], e[3]]));
            // 短的直接写在这里，长的在自己的流里。
            if matches!(kind, 0x02 | 0x03 | 0x0B | 0x14 | 0x40) {
                raw.push(Raw {
                    id: known(id),
                    kind,
                    data: e[8..].to_vec(),
                });
            }
        }
    }
    for (path, _) in file.list() {
        let Some(name) = path.strip_prefix(at).filter(|n| !n.contains('/')) else {
            continue;
        };
        let Some(tag) = name
            .strip_prefix("__substg1.0_")
            .filter(|t| t.len() == 8)
            .and_then(|t| u32::from_str_radix(t, 16).ok())
        else {
            continue;
        };
        let kind = tag as u16;
        if !matches!(kind, 0x1E | 0x1F | 0x102) {
            continue;
        }
        if let Ok(d) = file.read(path) {
            raw.push(Raw {
                id: known(tag >> 16),
                kind,
                data: d.into_owned(),
            });
        }
    }
    Props::new(raw, page)
}

fn storage(
    file: &Cfb<'_>,
    at: &str,
    skip: usize,
    page: u32,
    names: &HashMap<u32, u32>,
    depth: usize,
) -> Letter {
    let own = props(file, at, skip, page, names);
    let folders = |kind: &str| -> Vec<String> {
        let mut all: Vec<String> = file
            .list()
            .filter_map(|(p, _)| {
                let name = p.strip_prefix(at)?;
                (name.starts_with(kind) && !name.contains('/')).then(|| format!("{p}/"))
            })
            .collect();
        all.sort();
        all
    };
    let people: Vec<Props> = folders("__recip_version1.0_#")
        .iter()
        .map(|f| props(file, f, 8, own.page(), names))
        .collect();
    let mut files = Vec::new();
    for f in folders("__attach_version1.0_#") {
        let p = props(file, &f, 8, own.page(), names);
        let inner = format!("{f}__substg1.0_3701000D/");
        let letter = file.exists(&format!("{inner}__properties_version1.0"));
        let letter = (letter && depth < DEEPEST)
            .then(|| storage(file, &inner, 24, own.page(), names, depth + 1));
        files.push(Attached::new(p, letter));
    }
    letter(&own, &people, files)
}
