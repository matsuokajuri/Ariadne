//! 打开时就知道缺了什么、但排好以后看不出来的（印成 PDF 的网页、换成预览图的 EPS……）：
//! 先记在这里，等 [`missing`](crate::missing) 来取，写在文件名旁边。

use std::sync::{Arc, Mutex, PoisonError, Weak};

use specular_core::Source;
use specular_decode::Session;

/// 哪份内容、什么话。
static NOTES: Mutex<Vec<(Weak<Source>, Vec<String>)>> = Mutex::new(Vec::new());

/// 记下 `source` 缺什么；一句也没有就是不缺。
pub fn put(source: &Arc<Source>, what: Vec<String>) {
    let mut notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    let own = Arc::as_ptr(source);
    notes.retain(|(w, _)| w.strong_count() > 0 && w.as_ptr() != own);
    if !what.is_empty() {
        notes.push((Arc::downgrade(source), what));
    }
}

pub fn of(s: &dyn Session) -> Vec<String> {
    let own = Arc::as_ptr(s.source());
    let notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    let found = notes.iter().find(|(w, _)| w.as_ptr() == own);
    found.map_or_else(Vec::new, |(_, what)| what.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remark_stays_with_its_file() {
        let own = Arc::new(Source::from_vec("甲.txt", b"a".to_vec()));
        let other = Arc::new(Source::from_vec("乙.txt", b"b".to_vec()));
        put(&own, vec!["缺了".into()]);
        let open = |s: &Arc<Source>| crate::open(Arc::clone(s)).unwrap();
        assert_eq!(of(&*open(&own)), ["缺了"]);
        assert!(of(&*open(&other)).is_empty());
        put(&own, Vec::new());
        assert!(of(&*open(&own)).is_empty());
    }
}
