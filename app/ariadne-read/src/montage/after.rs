//! After Effects 的工程：`.aep` 是一块套一块的二进制，`.aepx` 是同样的东西写成 XML。
//! 一个合成一条时间线，一个图层一行。

use std::collections::HashMap;

use ariadne_lang::t;

use super::{CLIPS, CUTS, Clip, Cut, Kind, Track, What, file_name};

/// 最多套几层。
const DEEPEST: usize = 60;
/// 没有名字的东西，里面写的是这个。
const NAMELESS: &str = "-_0_/-";

/// 一块：叫什么、里面的数据，或者里面的块。
struct Chunk<'a> {
    id: String,
    data: std::borrow::Cow<'a, [u8]>,
    kids: Vec<Chunk<'a>>,
}

impl Chunk<'_> {
    fn kid(&self, id: &str) -> Option<&Self> {
        self.kids.iter().find(|k| k.id == id)
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b = self.data.get(at..at + 2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b = self.data.get(at..at + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// 几秒：分子和跟在后面的分母。
    fn time(&self, at: usize) -> Option<f64> {
        let under = self.u32(at + 4).filter(|v| *v != 0)?;
        Some(f64::from(self.u32(at)? as i32) / f64::from(under))
    }

    /// 从这里起、到零为止的一段文字。
    fn text(&self, at: usize) -> String {
        let b = self.data.get(at..).unwrap_or_default();
        let b = b.split(|c| *c == 0).next().unwrap_or_default();
        String::from_utf8_lossy(b).trim().to_owned()
    }

    /// 它自己的名字。
    fn name(&self) -> String {
        let own = self.kid("Utf8").map_or(String::new(), |k| k.text(0));
        if own == NAMELESS { String::new() } else { own }
    }
}

fn chunks(mut b: &[u8], deep: usize) -> Vec<Chunk<'_>> {
    let mut out = Vec::new();
    while let Some((head, rest)) = b.split_at_checked(8) {
        let long = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let data = &rest[..long.min(rest.len())];
        let next = long.saturating_add(long & 1).min(rest.len());
        b = &rest[next..];
        let id = String::from_utf8_lossy(&head[..4]).into_owned();
        // 文字图层的内容是另一种写法，不往里走。
        if id == "LIST" && data.len() >= 4 && deep < DEEPEST && &data[..4] != b"btdk" {
            let id = String::from_utf8_lossy(&data[..4]).into_owned();
            let kids = chunks(&data[4..], deep + 1);
            let data = Default::default();
            out.push(Chunk { id, data, kids });
        } else {
            let data = data.into();
            let kids = Vec::new();
            out.push(Chunk { id, data, kids });
        }
    }
    out
}

fn from_xml<'a>(n: roxmltree::Node<'_, '_>, deep: usize) -> Chunk<'a> {
    let name = n.tag_name().name();
    let kids = n.children().filter(|k| k.is_element() && deep < DEEPEST);
    let kids = kids.map(|k| from_xml(k, deep + 1)).collect();
    // 数据写成十六进制；名字和文件的位置直接写着。
    let data = if let Some(hex) = n.attribute("bdata") {
        let digits = hex.as_bytes().as_chunks::<2>().0.iter();
        let one = |c: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok();
        digits.map_while(one).collect()
    } else if let Some(path) = n.attribute("fullpath") {
        path.as_bytes().to_vec()
    } else {
        n.text().unwrap_or_default().trim().as_bytes().to_vec()
    };
    Chunk {
        id: match name {
            "string" => "Utf8".to_owned(),
            "Pin" => "Pin ".to_owned(),
            _ => name.to_owned(),
        },
        data: data.into(),
        kids,
    }
}

/// 项目里的一样东西。
struct Item<'a> {
    name: String,
    path: String,
    kind: u16,
    own: &'a Chunk<'a>,
    /// 纯色、占位的画面。
    made: bool,
}

fn items<'a>(list: &'a Chunk<'a>, out: &mut Vec<(u32, Item<'a>)>, deep: usize) {
    for k in &list.kids {
        if k.id == "Sfdr" && deep < DEEPEST {
            items(k, out, deep + 1);
        }
        let Some(head) = k.kid("idta").filter(|_| k.id == "Item") else {
            continue;
        };
        if let (Some(kind), Some(id)) = (head.u16(0), head.u32(16)) {
            out.push((id, item(k, kind)));
        }
        if deep < DEEPEST {
            items(k, out, deep + 1);
        }
    }
}

fn item<'a>(own: &'a Chunk<'a>, kind: u16) -> Item<'a> {
    let mut out = Item {
        name: own.name(),
        path: String::new(),
        kind,
        own,
        made: false,
    };
    let Some(pin) = own.kid("Pin ") else {
        return out;
    };
    if let Some(o) = pin.kid("opti") {
        let solid = o.data.starts_with(b"Soli");
        let wait = !solid && o.data.starts_with(&[0; 4]) && o.u16(4) == Some(2);
        out.made = solid || wait;
        if out.name.is_empty() && out.made {
            out.name = o.text(if solid { 26 } else { 10 });
        }
    }
    let file = pin.kid("Als2").and_then(|a| {
        if let Some(j) = a.kid("alas") {
            let v: serde_json::Value = serde_json::from_slice(&j.data).ok()?;
            return Some(v["fullpath"].as_str()?.to_owned());
        }
        Some(a.kid("fileReference")?.text(0))
    });
    out.path = file.unwrap_or_default();
    if out.name.is_empty() {
        out.name = file_name(&out.path);
    }
    out
}

/// 一个图层是什么。
fn what(kind: u8, flags: u8, from: Option<&Item<'_>>) -> (What, &'static str) {
    if flags & 0x80 != 0 {
        return (What::Title, t!("空对象"));
    }
    match (kind, from) {
        (1, _) => (What::Title, t!("灯光")),
        (2, _) => (What::Title, t!("摄像机")),
        (3, _) => (What::Title, t!("文本")),
        (4, _) => (What::Title, t!("形状图层")),
        (_, Some(i)) if i.kind == 4 => (What::Nested, ""),
        (_, Some(i)) if i.made => (What::Title, ""),
        _ => (What::Shot, ""),
    }
}

fn composition(i: &Item<'_>, held: &HashMap<u32, &Item<'_>>) -> Option<Cut> {
    let head = i.own.kid("cdta")?;
    let mut out = Cut {
        title: i.name.clone(),
        ..Cut::default()
    };
    let whole = f64::from(head.u16(156)?) + f64::from(head.u16(158)?) / 65536.0;
    out.rate = Some(whole).filter(|r| (1.0..1000.0).contains(r));
    let size = (u32::from(head.u16(140)?), u32::from(head.u16(142)?));
    out.size = Some(size).filter(|s| s.0 > 0 && s.1 > 0);
    out.start = head.time(164).unwrap_or(0.0).max(0.0);
    let long = head.time(44).filter(|v| *v > 0.0);
    for l in i.own.kids.iter().filter(|k| k.id == "Layr").take(CLIPS) {
        let Some(d) = l.kid("ldta") else { continue };
        let (Some(from), Some(first), Some(last)) = (d.time(12), d.time(20), d.time(28)) else {
            continue;
        };
        let own = d.u32(40).and_then(|n| held.get(&n)).copied();
        let flags = d.data.get(38).copied().unwrap_or(0);
        let shown = d.data.get(39).copied().unwrap_or(1);
        let (what, kind) = what(d.data.get(131).copied().unwrap_or(0), flags, own);
        let mut name = l.name();
        if name.is_empty() {
            name = own.map_or(kind, |i| &*i.name).to_owned();
        }
        // 比合成还长的部分看不到。
        let (mut a, mut b) = (from + first.min(last), from + first.max(last));
        if let Some(long) = long {
            (a, b) = (a.max(0.0), b.min(long));
        }
        let off = shown & 1 == 0 && shown & 2 == 0;
        out.tracks.push(Track {
            name: (out.tracks.len() + 1).to_string(),
            kind: match shown & 3 {
                2 => Kind::Sound,
                _ => Kind::Video,
            },
            off,
            clips: vec![Clip {
                name,
                at: a,
                long: b - a,
                from: matches!(what, What::Shot | What::Nested).then_some(a - from),
                media: own.map_or(String::new(), |i| i.path.clone()),
                what,
                off,
                ..Clip::default()
            }],
        });
    }
    Some(out)
}

pub fn read(b: &[u8]) -> Option<Vec<Cut>> {
    let own;
    let root = if b.starts_with(b"RIFX") && b.get(8..12) == Some(b"Egg!") {
        Chunk {
            id: String::new(),
            data: Default::default(),
            kids: chunks(&b[12..], 0),
        }
    } else {
        own = String::from_utf8(b.to_vec()).ok()?;
        let set = roxmltree::ParsingOptions {
            nodes_limit: u32::MAX,
            ..Default::default()
        };
        let own = roxmltree::Document::parse_with_options(&own, set).ok()?;
        let root = own.root_element();
        if !root.has_tag_name("AfterEffectsProject") {
            return None;
        }
        from_xml(root, 0)
    };
    let mut all = Vec::new();
    items(root.kid("Fold")?, &mut all, 0);
    let held: HashMap<u32, &Item<'_>> = all.iter().map(|(id, i)| (*id, i)).collect();
    let cuts = all.iter().filter(|(_, i)| i.kind == 4);
    let cuts = cuts.filter_map(|(_, i)| composition(i, &held));
    Some(cuts.take(CUTS).collect())
}
