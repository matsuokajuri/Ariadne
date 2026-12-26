//! 后台画画的几个工人。界面每次把此刻想要的全部列出来，按先后排好；不在单子上的就不画了，
//! 翻得再快，画的也总是眼前的那几样。

use std::collections::VecDeque;
use std::hash::Hash;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use specular_core::CancelToken;

pub struct Press<K: Copy + Eq + Hash + Send + 'static> {
    shared: Arc<Shared<K>>,
}

struct Shared<K> {
    state: Mutex<State<K>>,
    bell: Condvar,
}

struct State<K> {
    /// 急不急（正看着的才急），要画什么。
    todo: VecDeque<(bool, K)>,
    doing: Vec<(K, CancelToken)>,
    closed: bool,
}

impl<K: Copy + Eq + Hash + Send + 'static> Press<K> {
    /// `work` 在后台线程上跑，自己把结果送回去；被取消的就别送了。它中途出错时叫 `broke`，
    /// 界面好知道这一件没做成，不再等。
    pub fn new(
        name: &'static str,
        workers: usize,
        work: impl Fn(K, &CancelToken) + Send + Sync + 'static,
        broke: impl Fn(K) + Send + Sync + 'static,
    ) -> Press<K> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                todo: VecDeque::new(),
                doing: Vec::new(),
                closed: false,
            }),
            bell: Condvar::new(),
        });
        let work = Arc::new((work, broke));
        for i in 0..workers.max(1) {
            let (shared, work) = (Arc::clone(&shared), Arc::clone(&work));
            // 头一个工人只做急的：别人都在画缩略图时，翻到新的一页也马上有人画。
            let urgent = i == 0 && workers > 1;
            specular_thread::spawn(name, move || {
                while let Some((k, cancel)) = shared.take(urgent) {
                    let (work, broke) = &*work;
                    let r = catch_unwind(AssertUnwindSafe(|| work(k, &cancel)));
                    if r.is_err() && !cancel.is_cancelled() {
                        broke(k);
                    }
                    shared.lock().doing.retain(|(d, _)| *d != k);
                }
            });
        }
        Press { shared }
    }

    /// 此刻想要的全部，先要的在前。
    pub fn want(&self, list: impl IntoIterator<Item = (bool, K)>) {
        let mut s = self.shared.lock();
        s.todo = list.into_iter().collect();
        let State { todo, doing, .. } = &mut *s;
        for (k, cancel) in doing.iter() {
            if !todo.iter().any(|(_, t)| t == k) {
                cancel.cancel();
            }
        }
        todo.retain(|(_, t)| !doing.iter().any(|(k, c)| k == t && !c.is_cancelled()));
        drop(s);
        self.shared.bell.notify_all();
    }
}

impl<K: Copy + Eq + Hash + Send + 'static> Drop for Press<K> {
    fn drop(&mut self) {
        let mut s = self.shared.lock();
        s.closed = true;
        s.todo.clear();
        s.doing.iter().for_each(|(_, c)| c.cancel());
        drop(s);
        self.shared.bell.notify_all();
    }
}

impl<K: Copy + Eq> Shared<K> {
    fn lock(&self) -> std::sync::MutexGuard<'_, State<K>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self, urgent: bool) -> Option<(K, CancelToken)> {
        let mut s = self.lock();
        loop {
            if s.closed {
                return None;
            }
            // 刚被取消的那一件可能还没收尾，等它收了再重画。
            let State { todo, doing, .. } = &mut *s;
            let next = todo
                .iter()
                .position(|(now, k)| (*now || !urgent) && !doing.iter().any(|(d, _)| d == k));
            if let Some((_, k)) = next.and_then(|i| todo.remove(i)) {
                let cancel = CancelToken::new();
                doing.push((k, cancel.clone()));
                return Some((k, cancel));
            }
            s = self.bell.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn only_what_is_still_wanted_gets_done() {
        let (tx, rx) = mpsc::channel();
        let (go, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let p = Press::new(
            "test-press",
            1,
            move |k: u32, c| {
                if k == 1 {
                    let _ = gate.lock().unwrap().recv();
                }
                let _ = tx.send((k, c.is_cancelled()));
            },
            |_| {},
        );
        p.want([(true, 1), (true, 2), (true, 3)]);
        // 等 1 开了工再改主意。
        while p.shared.lock().doing.is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        p.want([(true, 4), (true, 3)]);
        go.send(()).unwrap();
        let got: Vec<_> = (0..3)
            .map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(got, [(1, true), (4, false), (3, false)]);
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn what_breaks_is_told() {
        let (tx, rx) = mpsc::channel();
        let p = Press::new(
            "test-press",
            1,
            |k: u32, _| assert!(k != 1),
            move |k| {
                let _ = tx.send(k);
            },
        );
        p.want([(true, 1), (true, 2)]);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(1));
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn one_worker_is_kept_for_the_page_in_view() {
        let (tx, rx) = mpsc::channel();
        let (go, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let p = Press::new(
            "test-press",
            2,
            move |k: u32, _| {
                if k >= 100 {
                    let _ = gate.lock().unwrap().recv();
                }
                let _ = tx.send(k);
            },
            |_| {},
        );
        p.want([(false, 100), (false, 101)]);
        while p.shared.lock().doing.is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        p.want([(true, 1), (false, 100), (false, 101)]);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(1));
        drop(go);
    }
}
