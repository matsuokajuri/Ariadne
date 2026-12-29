//! Kindle 的“复刻版”（Print Replica，`.azw4`）：外面是 MOBI，里面装着整份 PDF。

use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::MOST;
use super::palm::{doc, records, u2, u4};

/// 不是复刻版的返回 `None`。
pub fn replica(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if b.get(60..68) != Some(b"BOOKMOBI") {
        return None;
    }
    let list = records(b);
    let head = *list.first()?;
    // 压缩过的头几个字也照样写着。
    let first = *list.get(1)?;
    if !first[..first.len().min(8)].windows(4).any(|w| w == b"%MOP") {
        return None;
    }
    if u2(head, 12) != 0 {
        return Some(Err(crate::told(t!("文件受版权保护"))));
    }
    let pdf = pdf(head, &list)?;
    let own = Source::from_vec(source.path().with_extension("pdf"), pdf);
    Some(crate::registry().open_as(Arc::new(own), Format::Pdf))
}

/// 正文记录末尾添的几段，各有多长写在自己的最后。
fn trimmed(mut b: &[u8], flags: usize) -> &[u8] {
    for _ in 0..(flags >> 1).count_ones() {
        let mut n = 0usize;
        for c in &b[b.len().saturating_sub(4)..] {
            if c & 0x80 != 0 {
                n = 0;
            }
            n = n << 7 | usize::from(c & 0x7F);
        }
        b = &b[..b.len().saturating_sub(n)];
    }
    if flags & 1 == 1 {
        let n = b.last().map_or(0, |c| usize::from(c & 3) + 1);
        b = &b[..b.len().saturating_sub(n)];
    }
    b
}

fn pdf(head: &[u8], list: &[&[u8]]) -> Option<Vec<u8>> {
    let long = u4(head, 20);
    let flags = if long >= 0xE4 { u2(head, 242) } else { 0 };
    let mut all = Vec::new();
    for r in list.iter().skip(1).take(u2(head, 8)) {
        let r = trimmed(r, flags);
        match u2(head, 0) {
            1 => all.extend_from_slice(r),
            2 => all.extend(doc(r)),
            _ => return None,
        }
        if all.len() as u64 > MOST * 4 {
            return None;
        }
    }
    // 开头：有几张表，每张几节；接着是每一节在哪儿、多长。第一节就是 PDF。
    let tables = u4(&all, 4);
    let at = 8usize.checked_add(tables.checked_mul(4)?)?;
    let (from, long) = (u4(&all, at), u4(&all, at + 4));
    let end = from.checked_add(long)?.min(all.len());
    let one = all.get(from..end)?;
    one[..one.len().min(1024)]
        .windows(5)
        .any(|w| w == b"%PDF-")
        .then(|| one.to_vec())
}
