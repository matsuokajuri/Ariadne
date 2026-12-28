//! 触摸屏。界面收到的手指和鼠标长得一样，这里在它收到以前先记下按着的是什么、有几根手指。

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use slint::winit_030::winit::event::{Touch, TouchPhase};

thread_local! {
    static DOWN: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static BY: Cell<bool> = const { Cell::new(false) };
    static MANY: Cell<bool> = const { Cell::new(false) };
}

/// 手指按下、动了、抬起来了。
pub fn finger(t: &Touch) {
    let on = matches!(t.phase, TouchPhase::Started | TouchPhase::Moved);
    put(t.id, on);
}

fn put(id: u64, on: bool) {
    BY.set(true);
    DOWN.with_borrow_mut(|d| {
        if on && d.is_empty() {
            MANY.set(false);
        }
        d.retain(|i| *i != id);
        if on {
            d.push(id);
        }
        if d.len() > 1 {
            MANY.set(true);
        }
    });
}

/// 换成鼠标了。
pub fn mouse() {
    BY.set(false);
    MANY.set(false);
    DOWN.with_borrow_mut(Vec::clear);
}

/// 自动检查用：当作按下的是手指，还是鼠标。
#[cfg(feature = "script")]
pub fn pretend(finger: bool) {
    mouse();
    BY.set(finger);
}

/// 最近按下的是手指，不是鼠标。
pub fn on() -> bool {
    BY.get()
}

/// 这一次按下过不止一根手指：不算点击，也不算拖。
pub fn many() -> bool {
    BY.get() && MANY.get()
}

/// 松手前走得有多快。
#[derive(Default)]
pub struct Flick(Vec<(Instant, f32)>);

/// 只看松手前这么一小会儿。
const LATELY: Duration = Duration::from_millis(90);

impl Flick {
    pub fn start(&mut self) {
        self.0.clear();
    }

    pub fn moved(&mut self, now: Instant, d: f32) {
        self.0.retain(|(t, _)| now - *t < LATELY);
        self.0.push((now, d));
    }

    /// 一秒走多远。停了一下才松手的是 0。
    pub fn speed(&self, now: Instant) -> f32 {
        let mut lately = self.0.iter().filter(|(t, _)| now - *t < LATELY);
        let Some((first, _)) = lately.next() else {
            return 0.0;
        };
        let gone: f32 = lately.map(|(_, d)| d).sum();
        let took = (now - *first).as_secs_f32();
        if took < 0.005 { 0.0 } else { gone / took }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_fingers_are_no_click() {
        put(1, true);
        assert!(on() && !many());
        put(2, true);
        put(2, false);
        assert!(many(), "全都抬起来以前都不算");
        put(1, false);
        assert!(many(), "松手的那一下还要看");
        put(3, true);
        assert!(!many());
        mouse();
        assert!(!on());
    }

    #[test]
    fn a_flick_is_measured_at_the_end() {
        let mut f = Flick::default();
        let from = Instant::now();
        let at = |ms| from + Duration::from_millis(ms);
        for i in 0..20 {
            f.moved(at(i * 10), -10.0);
        }
        let v = f.speed(at(190));
        assert!((-1100.0..-900.0).contains(&v), "{v}");
        assert_eq!(f.speed(at(400)), 0.0, "停住了再松手");
    }
}
