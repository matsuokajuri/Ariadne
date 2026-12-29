//! 别的软件存的整个邮箱：Outlook Express 的 .dbx、Mac 版 Outlook 导出的 .olm。

use std::collections::{HashMap, HashSet};

use specular_archive::{Archive, Options};

use super::{Body, File, Folder, Letter, Person, words};
use crate::office::xml::{self, El};

fn u4(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4)
        .map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize)
}

pub fn is_express(b: &[u8]) -> bool {
    b.starts_with(&[0xCF, 0xAD, 0x12, 0xFE])
}

/// 里面的一封封信，原样；`None`：是文件夹的目录等别的内容，没有信。
pub fn express(b: &[u8]) -> Option<Vec<Vec<u8>>> {
    if b.get(4..8) != Some(&[0xC5, 0xFD, 0x74, 0x6F]) {
        return None;
    }
    let mut out = Vec::new();
    express_node(b, u4(b, 0xE4), 0, &mut HashSet::new(), &mut out);
    Some(out)
}

/// 按号码排的树：每一格指着一封信的说明，和比它大的那些；最小的那些在开头。
fn express_node(
    b: &[u8],
    at: usize,
    depth: usize,
    seen: &mut HashSet<usize>,
    out: &mut Vec<Vec<u8>>,
) {
    if at == 0 || at + 24 > b.len() || depth > 50 || !seen.insert(at) {
        return;
    }
    express_node(b, u4(b, at + 8), depth + 1, seen, out);
    for i in 0..usize::from(b[at + 17]) {
        let e = at + 24 + 12 * i;
        out.extend(express_one(b, u4(b, e)));
        express_node(b, u4(b, e + 4), depth + 1, seen, out);
    }
}

/// 一封信的说明：一格一样，要找的是正文从哪里开始；正文一段一段连着。
fn express_one(b: &[u8], at: usize) -> Option<Vec<u8>> {
    let count = usize::from(*b.get(at + 10).filter(|_| at > 0)?);
    let data = at + 12 + 4 * count;
    let place = (0..count).find_map(|i| {
        let v = u4(b, at + 12 + 4 * i);
        match v & 0xFF {
            // 第七位说值就写在这里。
            0x84 => Some(v >> 8),
            0x04 => Some(u4(b, data + (v >> 8))),
            _ => None,
        }
    })?;
    let mut out = Vec::new();
    let mut next = place;
    while next != 0 && out.len() < 256 << 20 {
        let size = u4(b, next + 8);
        let text = b
            .get(next + 16..next + 16 + size)
            .filter(|t| !t.is_empty())?;
        out.extend_from_slice(text);
        let to = u4(b, next + 12);
        next = if to == next { 0 } else { to };
    }
    (!out.is_empty()).then_some(out)
}

/// `2023-04-05T10:20:30`（世界时间）换成从 1970 年起多少秒。
fn moment(t: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let day = crate::office::days(n(0..4)?, n(5..7)? as u32, n(8..10)? as u32);
    let s = n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19).unwrap_or(0);
    Some(day * 86400 + s)
}

/// Mac 版 Outlook 导出的：每封信一份 XML，附件另放。
pub fn olm(b: &[u8], most: usize) -> Option<Vec<Folder>> {
    let pack = Archive::from_bytes(b.to_vec(), Options::default()).ok()?;
    let at: HashMap<&str, usize> = (pack.entries().iter().enumerate())
        .map(|(i, e)| (e.name.as_str(), i))
        .collect();
    let mut folders: Vec<(String, Folder)> = Vec::new();
    let mut left = most;
    for (i, e) in pack.entries().iter().enumerate() {
        let Some((folder, file)) = e.name.rsplit_once('/') else {
            continue;
        };
        if !file.starts_with("message_") || !file.ends_with(".xml") {
            continue;
        }
        let Some(tree) = pack
            .read(i)
            .ok()
            .and_then(|b| xml::parse(&String::from_utf8_lossy(&b)))
        else {
            continue;
        };
        let path = folder.split_once("com.microsoft.__Messages");
        let path = path.map_or(folder, |p| p.1).trim_matches('/');
        if folders.last().is_none_or(|f| f.0 != path) {
            // 中间的文件夹没有信，也列出来。
            let had = folders.last().map(|f| f.0.clone()).unwrap_or_default();
            let had: Vec<&str> = had.split('/').collect();
            let own: Vec<&str> = path.split('/').collect();
            let same = had.iter().zip(&own).take_while(|(a, b)| a == b).count();
            for (d, name) in own.iter().enumerate().skip(same.min(own.len() - 1)) {
                let folder = Folder {
                    name: (*name).to_owned(),
                    depth: d as u32,
                    ..Folder::default()
                };
                folders.push((own[..=d].join("/"), folder));
            }
        }
        let Some((_, to)) = folders.last_mut() else {
            continue;
        };
        let mut mails = Vec::new();
        tree.find_all("email", &mut mails);
        for m in mails {
            let mut l = olm_one(m);
            to.list.push(l.brief());
            if left == 0 {
                continue;
            }
            left -= 1;
            let mut all = Vec::new();
            m.find_all("messageAttachment", &mut all);
            for a in all {
                let text = |k: &str| a.at(k).unwrap_or("").to_owned();
                let i = at.get(text("OPFAttachmentURL").as_str());
                l.files.push(File {
                    name: text("OPFAttachmentName"),
                    kind: text("OPFAttachmentContentType").to_ascii_lowercase(),
                    id: Some(text("OPFAttachmentContentID")).filter(|i| !i.is_empty()),
                    data: i.and_then(|i| pack.read(*i).ok()).unwrap_or_default(),
                    ..File::default()
                });
            }
            to.letters.push(l);
        }
    }
    (!folders.is_empty()).then(|| folders.into_iter().map(|f| f.1).collect())
}

fn olm_one(m: &El) -> Letter {
    let text = |k: &str| m.find(k).map(|e| e.words()).unwrap_or_default();
    let people = |k: &str| -> Vec<Person> {
        let mut all = Vec::new();
        if let Some(e) = m.find(k) {
            e.find_all("emailAddress", &mut all);
        }
        all.iter()
            .map(|a| {
                let t = |k: &str| a.at(k).unwrap_or("").to_owned();
                (
                    t("OPFContactEmailAddressName"),
                    t("OPFContactEmailAddressAddress"),
                )
            })
            .collect()
    };
    let mut from = people("OPFMessageCopyFromAddresses");
    if from.is_empty() {
        from = people("OPFMessageCopySenderAddress");
    }
    let when = |k: &str| moment(text(k).trim());
    let html = text("OPFMessageCopyHTMLBody");
    let plain = text("OPFMessageCopyBody");
    // 有的把网页写在“正文”里。
    let body = if !html.trim().is_empty() {
        Some(Body::Html(html))
    } else if plain.trim_start().starts_with("<html") || plain.contains("<body") {
        Some(Body::Html(plain))
    } else {
        (!plain.trim().is_empty()).then(|| Body::Text(words::even(&plain).into_owned()))
    };
    Letter {
        subject: text("OPFMessageCopySubject"),
        from,
        to: people("OPFMessageCopyToAddresses"),
        cc: people("OPFMessageCopyCCAddresses"),
        bcc: people("OPFMessageCopyBCCAddresses"),
        date: when("OPFMessageCopySentTime").or_else(|| when("OPFMessageCopyReceivedTime")),
        bodies: body.into_iter().collect(),
        ..Letter::default()
    }
}
