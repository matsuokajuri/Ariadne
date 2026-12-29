//! Outlook 发到外面的 `winmail.dat`（TNEF）：正文和附件都在里面。

use super::Letter;
use super::mapi::{self, NAMED, Props, Raw};

/// 附件的内容、名字，和一组属性。
const ATTACH_START: u32 = 0x0006_9002;
const ATTACH_DATA: u32 = 0x0006_800F;
const ATTACH_NAME: u32 = 0x0001_8010;
const ATTACH_PROPS: u32 = 0x0006_9005;
const LETTER_PROPS: u32 = 0x0006_9003;
const PAGE: u32 = 0x0006_9007;

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn word(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn half(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
}

/// 把里面的正文和附件并进 `l`；不是 TNEF 的返回假。
pub fn read(b: &[u8], l: &mut Letter) -> bool {
    let mut b = Bytes(b);
    if b.word() != Some(0x223E_9F78) {
        return false;
    }
    let _ = b.half();
    let mut page = 0;
    let mut own = None;
    let mut files: Vec<(Vec<Raw>, Vec<u8>, Vec<u8>)> = Vec::new();
    let mut attribute = || {
        b.take(1)?;
        let (id, len) = (b.word()?, b.word()? as usize);
        let data = b.take(len)?;
        // 校验和不看。
        let _ = b.half();
        Some((id, data))
    };
    while let Some((id, data)) = attribute() {
        match id {
            PAGE => page = Bytes(data).word().unwrap_or(0),
            LETTER_PROPS => own = Some(props(data)),
            ATTACH_START => files.push(Default::default()),
            ATTACH_DATA => {
                if let Some(f) = files.last_mut() {
                    f.2 = data.to_vec();
                }
            }
            ATTACH_NAME => {
                if let Some(f) = files.last_mut() {
                    f.1 = data.to_vec();
                }
            }
            ATTACH_PROPS => {
                if let Some(f) = files.last_mut() {
                    f.0 = props(data);
                }
            }
            _ => {}
        }
    }
    let raw = own.unwrap_or_default();
    let own = Props::new(raw, page);
    let files = files.into_iter().map(|(mut raw, name, data)| {
        let put = |raw: &mut Vec<Raw>, id: u32, kind: u16, data: Vec<u8>| {
            if !raw.iter().any(|r| r.id == id) {
                raw.push(Raw { id, kind, data });
            }
        };
        // 名字只写了八个字符加扩展名的，用属性里的全名。
        put(&mut raw, 0x3704, 0x1E, name);
        put(&mut raw, 0x3701, 0x102, data);
        mapi::Attached::new(Props::new(raw, own.page()), None)
    });
    let files = files.collect();
    let mut inner = mapi::letter(&own, &[], files);
    l.files.append(&mut inner.files);
    l.events.append(&mut inner.events);
    // 外面那份正文是给不认得它的软件看的，常常没有格式。
    let better = inner
        .bodies
        .iter()
        .map(super::Body::rank)
        .max()
        .unwrap_or(0);
    let have = l.bodies.iter().map(super::Body::rank).max().unwrap_or(0);
    if better > have {
        l.bodies = inner.bodies;
    }
    if l.subject.is_empty() {
        l.subject = inner.subject;
    }
    true
}

/// 一组 MAPI 属性，一个接一个。
fn props(b: &[u8]) -> Vec<Raw> {
    let mut b = Bytes(b);
    let mut out = Vec::new();
    let count = b.word().unwrap_or(0);
    for _ in 0..count {
        let Some(()) = one(&mut b, &mut out) else {
            break;
        };
    }
    out
}

fn one(b: &mut Bytes<'_>, out: &mut Vec<Raw>) -> Option<()> {
    let (kind, id) = (b.half()?, u32::from(b.half()?));
    let id = if id >= 0x8000 {
        // 自定义的：哪一组、用编号还是名字。
        b.take(16)?;
        if b.word()? == 0 {
            NAMED | b.word()?
        } else {
            let n = b.word()? as usize;
            b.take(n.checked_next_multiple_of(4)?)?;
            u32::MAX
        }
    } else {
        id
    };
    let many = kind & 0x1000 != 0;
    let plain = kind & 0xFFF;
    let long = matches!(plain, 0x1E | 0x1F | 0x102 | 0x0D);
    let count = if many || long { b.word()? } else { 1 };
    for i in 0..count {
        let data = if long {
            let n = b.word()? as usize;
            let d = b.take(n)?;
            b.take(n.checked_next_multiple_of(4)? - n)?;
            d
        } else {
            let n = match plain {
                0x05..=0x07 | 0x14 | 0x40 => 8,
                0x48 => 16,
                _ => 4,
            };
            b.take(n)?
        };
        if i == 0 && id != u32::MAX {
            out.push(Raw {
                id,
                kind: plain,
                data: data.to_vec(),
            });
        }
    }
    Some(())
}
