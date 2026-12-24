//! 每一页叫第几页。书常常前面几页写 i、ii、iii，正文从 1 重新数：印在纸上的是几，就说是几。

use std::sync::Arc;

use specular_decode::{Binding, Session};

#[derive(Clone, Default)]
pub struct Numbers(Option<Arc<Binding>>);

impl Numbers {
    pub fn of(s: &dyn Session) -> Numbers {
        Numbers(s.binding().filter(|b| !b.labels.is_empty()))
    }

    /// 印着的页码；没有另外编页码的是 `None`。
    pub fn printed(&self, page: u32) -> Option<&str> {
        let l = self.0.as_ref()?.labels.get(page as usize)?;
        Some(l.as_str()).filter(|l| !l.is_empty())
    }

    pub fn called(&self, page: u32) -> String {
        self.printed(page)
            .map_or_else(|| (page + 1).to_string(), str::to_owned)
    }

    /// 写的是哪一页：先认印着的页码，再当成从头数第几页。
    pub fn find(&self, text: &str, pages: u32) -> Option<u32> {
        let text = text.trim();
        let own = self.0.iter().flat_map(|b| &b.labels);
        let same = |l: &String| l.eq_ignore_ascii_case(text);
        let at = own.clone().position(|l| l == text);
        let at = at.or_else(|| own.clone().position(same)).map(|i| i as u32);
        at.filter(|_| !text.is_empty()).or_else(|| {
            let n: u32 = text.parse().ok()?;
            n.checked_sub(1).filter(|n| *n < pages)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printed_numbers_come_first() {
        let labels = ["", "i", "ii", "1", "2", "3", "A-1"].map(String::from);
        let n = Numbers(Some(Arc::new(Binding {
            labels: labels.into(),
            ..Binding::default()
        })));
        assert_eq!(
            [n.called(0), n.called(2), n.called(3)],
            ["1", "ii", "1"].map(String::from)
        );
        assert_eq!(n.printed(0), None);
        assert_eq!(n.find("2", 7), Some(4));
        assert_eq!(n.find(" II ", 7), Some(2));
        assert_eq!(n.find("a-1", 7), Some(6));
        // 没印这个页码的，从头数。
        assert_eq!(n.find("7", 7), Some(6));
        assert_eq!(n.find("8", 7), None);
        assert_eq!(n.find("", 7), None);
        let plain = Numbers::default();
        assert_eq!((plain.called(4), plain.find("5", 5)), ("5".into(), Some(4)));
        assert_eq!(plain.find("0", 5), None);
    }
}
