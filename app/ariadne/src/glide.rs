//! 滚轮一格一格地拨，画面平顺地走；触摸板给的是连续的小步，直接跟着手；手指松开后再滑一段。

use std::time::Instant;

use crate::settings;

/// 滚轮拨一格，走完大半要多久（秒）；手指甩出去的慢慢停。
const NOTCHED: f32 = 0.055;
const FLUNG: f32 = 0.325;
/// 比这还慢（一秒多少逻辑像素）就是停住了才松手的。
const STILL: f32 = 80.0;

pub struct Glide {
    left: f32,
    pace: f32,
    at: Instant,
}

impl Default for Glide {
    fn default() -> Glide {
        Glide {
            left: 0.0,
            pace: NOTCHED,
            at: Instant::now(),
        }
    }
}

impl Glide {
    /// `d` 是整格的就收下，之后由 [`Glide::step`] 慢慢走完；不是整格的返回 `false`，直接走。
    pub fn push(&mut self, d: f32, notch: f32) -> bool {
        if d == 0.0 || (d / notch).fract().abs() > 1e-3 || !settings::now().smooth {
            return false;
        }
        if self.left == 0.0 {
            self.at = Instant::now();
        }
        // 换了方向，没走完的就不走了。
        if self.left * d < 0.0 {
            self.left = 0.0;
        }
        self.left += d * 1.6;
        self.pace = NOTCHED;
        true
    }

    /// 手指松开时一秒走这么远：接着往前滑，越来越慢。
    pub fn fling(&mut self, speed: f32) {
        if speed.abs() < STILL || !settings::now().smooth {
            return;
        }
        self.at = Instant::now();
        self.left = speed.clamp(-8000.0, 8000.0) * FLUNG;
        self.pace = FLUNG;
    }

    /// 从上次到现在该走多少；0 是不用再走。
    pub fn step(&mut self, now: Instant) -> f32 {
        let dt = now.duration_since(self.at).as_secs_f32().min(0.05);
        self.at = now;
        let d = if self.left.abs() < 1.0 {
            self.left
        } else {
            self.left * (1.0 - (-dt / self.pace).exp())
        };
        self.left -= d;
        d
    }

    pub fn stop(&mut self) {
        self.left = 0.0;
    }

    pub fn moving(&self) -> bool {
        self.left != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_notch_goes_all_the_way_and_stops() {
        let mut g = Glide::default();
        assert!(!g.push(7.5, 60.0), "触摸板");
        assert!(g.push(-120.0, 60.0));
        let (mut sum, mut at) = (0.0, Instant::now());
        for _ in 0..100 {
            at += Duration::from_millis(8);
            sum += g.step(at);
        }
        assert!((sum + 192.0).abs() < 0.01, "{sum}");
        assert!(!g.moving());
    }

    #[test]
    fn a_flung_page_slows_down() {
        let mut g = Glide::default();
        g.fling(30.0);
        assert!(!g.moving(), "停住了才松手");
        g.fling(1000.0);
        let mut at = Instant::now();
        let mut steps = Vec::new();
        while g.moving() {
            at += Duration::from_millis(10);
            steps.push(g.step(at));
        }
        assert!((steps.iter().sum::<f32>() - 325.0).abs() < 1.0);
        assert!((9.0..10.5).contains(&steps[1]), "{}", steps[1]);
        assert!(steps[50] < steps[1] / 3.0);
    }

    #[test]
    fn turning_back_drops_what_is_left() {
        let mut g = Glide::default();
        g.push(-600.0, 60.0);
        g.push(60.0, 60.0);
        assert!(g.left > 0.0);
    }
}
