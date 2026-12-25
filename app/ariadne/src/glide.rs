//! 滚轮一格一格地拨，画面平顺地走；触摸板给的是连续的小步，直接跟着手。

use std::time::Instant;

use crate::settings;

pub struct Glide {
    left: f32,
    at: Instant,
}

impl Default for Glide {
    fn default() -> Glide {
        Glide {
            left: 0.0,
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
        true
    }

    /// 从上次到现在该走多少；0 是不用再走。
    pub fn step(&mut self, now: Instant) -> f32 {
        let dt = now.duration_since(self.at).as_secs_f32().min(0.05);
        self.at = now;
        let d = if self.left.abs() < 1.0 {
            self.left
        } else {
            self.left * (1.0 - (-dt / 0.055).exp())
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
    fn turning_back_drops_what_is_left() {
        let mut g = Glide::default();
        g.push(-600.0, 60.0);
        g.push(60.0, 60.0);
        assert!(g.left > 0.0);
    }
}
