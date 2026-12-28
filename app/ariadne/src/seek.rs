//! 查找：一份东西分成许多段（正文一页一段，表格几千行一段），几个人在后台一起找；
//! 前台从正看着的地方往后，停在头一处。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use ariadne_read::words::{How, Needle};
use specular_anim::Waker;
use specular_core::CancelToken;

/// 几个人一起找。
const SEEKERS: u32 = 4;
/// 找到这么多处就够了。
const MOST: usize = 100_000;

/// 一个位置：第几段，段里的第几个。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub page: u32,
    pub at: usize,
}

/// 找到的一处。
pub trait Hit: Send + 'static {
    /// 在这一段里从第几个开始。
    fn at(&self) -> usize;
}

struct Page<H> {
    page: u32,
    hits: Vec<H>,
    letters: bool,
}

pub struct Finding<H> {
    pub text: String,
    pub how: How,
    cancel: CancelToken,
    hits: BTreeMap<u32, Vec<H>>,
    count: usize,
    /// 从哪儿往后找；停在它后面的头一处。
    from: Spot,
    now: Option<(u32, usize)>,
    done: Vec<bool>,
    /// 从 `from` 那段起，连着找完了几段。
    front: u32,
    left: u32,
    /// 整份里有没有字。
    letters: bool,
    rx: mpsc::Receiver<Page<H>>,
    /// 已经叫过界面、它还没来得及收：别再叫了，不然几千段就是几千次重摆。
    rung: Arc<AtomicBool>,
}

impl<H: Hit> Finding<H> {
    /// 开始找。`seek` 找一段：找到的几处，段里有没有字；半路取消的是 `None`。
    pub fn start(
        text: &str,
        how: How,
        from: Spot,
        pages: u32,
        wake: &Waker,
        seek: impl Fn(u32, &Needle, &CancelToken) -> Option<(Vec<H>, bool)> + Send + Sync + 'static,
    ) -> Option<Finding<H>> {
        let needle = Needle::with(text, how)?;
        let (tx, rx) = mpsc::channel();
        let mut f = Finding::new(text, from, pages, rx);
        f.how = how;
        let seek = Arc::new(seek);
        let next = Arc::new(AtomicU32::new(0));
        let found = Arc::new(AtomicUsize::new(0));
        for _ in 0..SEEKERS.min(pages) {
            let (seek, tx, wake) = (Arc::clone(&seek), tx.clone(), Arc::clone(wake));
            let (needle, cancel) = (needle.clone(), f.cancel.clone());
            let (next, found) = (Arc::clone(&next), Arc::clone(&found));
            let rung = Arc::clone(&f.rung);
            let ring = move || {
                if !rung.swap(true, Ordering::AcqRel) {
                    wake();
                }
            };
            specular_thread::spawn("ariadne-find", move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= pages {
                        break;
                    }
                    let page = ((u64::from(from.page) + u64::from(i)) % u64::from(pages)) as u32;
                    // 已经多得数不过来了，剩下的不用再找。
                    let enough = found.load(Ordering::Relaxed) >= MOST;
                    let Some((hits, letters)) = (if enough {
                        Some((Vec::new(), true))
                    } else {
                        seek(page, &needle, &cancel)
                    }) else {
                        return;
                    };
                    let worth = !hits.is_empty() || i % 64 == 63;
                    found.fetch_add(hits.len(), Ordering::Relaxed);
                    let got = Page {
                        page,
                        hits,
                        letters,
                    };
                    if cancel.is_cancelled() || tx.send(got).is_err() {
                        return;
                    }
                    if worth {
                        ring();
                    }
                }
                ring();
            });
        }
        Some(f)
    }

    fn new(text: &str, from: Spot, pages: u32, rx: mpsc::Receiver<Page<H>>) -> Finding<H> {
        Finding {
            text: text.to_owned(),
            how: How::default(),
            cancel: CancelToken::new(),
            hits: BTreeMap::new(),
            count: 0,
            from,
            now: None,
            done: vec![false; pages as usize],
            front: 0,
            left: pages,
            letters: false,
            rx,
            rung: Arc::default(),
        }
    }

    /// 收下后台找到的。返回是不是刚知道该停在哪一处。
    pub fn take(&mut self) -> bool {
        self.rung.store(false, Ordering::Release);
        let mut stop = false;
        while let Ok(p) = self.rx.try_recv() {
            stop |= self.page_done(p.page, p.hits, p.letters);
        }
        stop
    }

    /// 换了要找的字，从哪儿接着找。
    pub fn resume(&self) -> Spot {
        self.stop()
            .map_or(self.from, |(page, h)| Spot { page, at: h.at() })
    }

    /// 停着的那一处。
    pub fn stop(&self) -> Option<(u32, &H)> {
        let (page, i) = self.now?;
        Some((page, self.hits.get(&page)?.get(i)?))
    }

    /// 停着的是哪一段的第几处。
    pub fn now(&self) -> Option<(u32, usize)> {
        self.now
    }

    pub fn on(&self, page: u32) -> &[H] {
        self.hits.get(&page).map_or(&[], Vec::as_slice)
    }

    #[cfg(feature = "script")]
    pub fn busy(&self) -> bool {
        self.left > 0
    }

    /// 这一段找完了。返回是不是刚知道该停在哪一处。
    fn page_done(&mut self, page: u32, hits: Vec<H>, letters: bool) -> bool {
        if std::mem::replace(&mut self.done[page as usize], true) {
            return false;
        }
        self.left -= 1;
        self.letters |= letters;
        self.count += hits.len();
        if !hits.is_empty() {
            self.hits.insert(page, hits);
        }
        let n = self.done.len() as u32;
        while self.front < n {
            let page = ((u64::from(self.from.page) + u64::from(self.front)) % u64::from(n)) as u32;
            if !self.done[page as usize] {
                break;
            }
            self.front += 1;
            if self.now.is_none() {
                // 头一段里，在正看的地方前面的，要转完一圈才轮到。
                let skip = if self.front == 1 { self.from.at } else { 0 };
                let i = self.on(page).iter().position(|h| h.at() >= skip);
                self.now = i.map(|i| (page, i));
                if self.now.is_some() {
                    return true;
                }
            }
        }
        if self.now.is_none() && self.left == 0 {
            self.now = self.hits.keys().next().map(|p| (*p, 0));
            return self.now.is_some();
        }
        false
    }

    /// 下一处、上一处；返回是不是绕过了头。
    pub fn step(&mut self, forward: bool) -> Option<bool> {
        let (page, i) = self.now?;
        let here = self.hits.get(&page)?.len();
        if forward && i + 1 < here {
            self.now = Some((page, i + 1));
            return Some(false);
        }
        if !forward && i > 0 {
            self.now = Some((page, i - 1));
            return Some(false);
        }
        let last = |(p, h): (&u32, &Vec<H>)| (*p, h.len() - 1);
        let next = if forward {
            self.hits.range(page + 1..).next().map(|(p, _)| (*p, 0))
        } else {
            self.hits.range(..page).next_back().map(last)
        };
        // 还没找完，不能说后面没有了。
        if next.is_none() && self.left > 0 {
            return None;
        }
        let round = next.is_none();
        self.now = next.or_else(|| {
            if forward {
                self.hits.keys().next().map(|p| (*p, 0))
            } else {
                self.hits.iter().next_back().map(last)
            }
        });
        Some(round)
    }

    /// 查找框里的那行小字。
    pub fn said(&self) -> String {
        let more = if self.left > 0 { "…" } else { "" };
        match self.now {
            Some((page, i)) => {
                let before: usize = self.hits.range(..page).map(|(_, h)| h.len()).sum();
                let plus = if self.count >= MOST { "+" } else { "" };
                format!("{} / {}{plus}{more}", before + i + 1, self.count.min(MOST))
            }
            None if self.left > 0 => t!("正在查找…").into(),
            None if self.letters => t!("未找到").into(),
            None => t!("没有可查找的文字").into(),
        }
    }
}

impl<H> Drop for Finding<H> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Hit for usize {
        fn at(&self) -> usize {
            *self
        }
    }

    fn finding(pages: u32, page: u32, at: usize) -> Finding<usize> {
        Finding::new("x", Spot { page, at }, pages, mpsc::channel().1)
    }

    #[test]
    fn stops_at_the_first_one_after_where_you_are() {
        let mut f = finding(4, 1, 10);
        // 后面的页先找完，也不急着跳过去。
        assert!(!f.page_done(3, vec![1], true));
        assert_eq!(f.said(), "正在查找…");
        // 正看的这页上，前面的那一处不算。
        assert!(!f.page_done(1, vec![2], true));
        assert!(f.page_done(2, vec![], true));
        assert_eq!(f.now, Some((3, 0)));
        assert_eq!(f.said(), "2 / 2…");
        assert!(!f.page_done(0, vec![7, 8], true));
        assert_eq!(f.said(), "4 / 4");
    }

    #[test]
    fn next_goes_round() {
        let mut f = finding(3, 0, 0);
        f.page_done(0, vec![1, 5], true);
        assert_eq!(f.now, Some((0, 0)));
        assert_eq!(f.step(true), Some(false));
        // 后面还没找完，先等着。
        assert_eq!(f.step(true), None);
        f.page_done(1, vec![], true);
        f.page_done(2, vec![3], true);
        assert_eq!(f.step(true), Some(false));
        assert_eq!(f.now, Some((2, 0)));
        assert_eq!(f.step(true), Some(true));
        assert_eq!(f.now, Some((0, 0)));
        assert_eq!(f.step(false), Some(true));
        assert_eq!(f.now, Some((2, 0)));
    }

    #[test]
    fn only_a_hit_before_the_start_is_still_found() {
        let mut f = finding(2, 1, 10);
        f.page_done(1, vec![2], true);
        assert!(f.page_done(0, vec![], true));
        assert_eq!(f.now, Some((1, 0)));
    }

    #[test]
    fn says_why_nothing_was_found() {
        let mut f = finding(1, 0, 0);
        f.page_done(0, vec![], true);
        assert_eq!(f.said(), "未找到");
        let mut f = finding(1, 0, 0);
        f.page_done(0, vec![], false);
        assert_eq!(f.said(), "没有可查找的文字");
    }

    #[test]
    fn finds_every_part_in_the_background() {
        let wake: Waker = Arc::new(|| {});
        let look = |p: u32, _: &Needle, _: &CancelToken| Some((vec![p as usize; 2], true));
        let mut f = Finding::start(
            "a",
            How::default(),
            Spot { page: 5, at: 0 },
            200,
            &wake,
            look,
        )
        .unwrap();
        while f.left > 0 {
            f.take();
            std::thread::yield_now();
        }
        assert_eq!(f.now, Some((5, 0)));
        assert_eq!(f.said(), "11 / 400");
        assert_eq!(f.on(3).len(), 2);
        assert!(
            Finding::<usize>::start("", How::default(), Spot { page: 0, at: 0 }, 1, &wake, look)
                .is_none()
        );
    }
}
