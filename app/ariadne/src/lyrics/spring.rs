//! 歌词滚动用的弹簧，和淡入淡出的快慢，照搬自作者的另一个项目 Lyriplume（MIT 许可证）。
//! 弹簧半路换了要去的地方，速度接着原来的，不会顿一下。

/// 一行字往上走的弹簧：多重、多大的阻力、多硬。
const MOVE: [f64; 3] = [0.9, 28.684_490_582_891_66, 170.0];
/// 一行字变大变小的。
const SIZE: [f64; 3] = [2.0, 25.0, 100.0];
/// 离得这么近又这么慢，就算到了。
const CLOSE: f64 = 0.0001;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub at: f64,
    pub to: f64,
    speed: f64,
    kind: [f64; 3],
}

impl Spring {
    pub fn moving(at: f64) -> Spring {
        Spring::new(at, MOVE)
    }

    pub fn sizing(at: f64) -> Spring {
        Spring::new(at, SIZE)
    }

    fn new(at: f64, kind: [f64; 3]) -> Spring {
        Spring {
            at,
            to: at,
            speed: 0.0,
            kind,
        }
    }

    /// 直接到那儿，不动。
    pub fn jump(&mut self, to: f64) {
        (self.at, self.to, self.speed) = (to, to, 0.0);
    }

    pub fn settled(&self) -> bool {
        (self.to - self.at).abs() < CLOSE && self.speed.abs() < CLOSE
    }

    /// 过了 `dt` 秒。
    pub fn step(&mut self, dt: f64) {
        if self.settled() {
            return self.jump(self.to);
        }
        let [mass, damping, stiffness] = self.kind;
        let gap = self.to - self.at;
        if damping / (2.0 * (stiffness * mass).sqrt()) >= 1.0 {
            // 阻力再大也按刚好不晃的算。
            let pace = (stiffness / mass).sqrt();
            let left = pace * gap - self.speed;
            let decay = (-pace * dt).exp();
            let now = gap + dt * left;
            self.at = self.to - now * decay;
            self.speed = (pace * now - left) * decay;
            return;
        }
        let wave = (4.0 * mass * stiffness - damping * damping).sqrt();
        let left = (damping * gap - 2.0 * mass * self.speed) / wave;
        let turn = 0.5 * wave / mass;
        let fade = -0.5 * damping / mass;
        let (sin, cos) = (dt * turn).sin_cos();
        let now = gap * cos + left * sin;
        let slope = -gap * turn * sin + left * turn * cos;
        let decay = (dt * fade).exp();
        self.at = self.to - now * decay;
        self.speed = -(slope + fade * now) * decay;
    }
}

/// 淡入淡出要多久；让位给同一排里下一句的那句走得快些。
pub const FADE: f64 = 0.4;
pub const REPLACED: f64 = 0.18;

/// 从一个数慢慢变到另一个数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    from: f64,
    pub to: f64,
    gone: f64,
    long: f64,
}

impl Fade {
    pub fn new(at: f64) -> Fade {
        Fade {
            from: at,
            to: at,
            gone: 0.0,
            long: 0.0,
        }
    }

    /// `long` 秒之后到 `to`；0 就是马上到。从此刻的样子开始。
    pub fn go(&mut self, to: f64, long: f64) {
        let now = self.now();
        let moves = long > 0.0 && (now - to).abs() >= 0.001;
        *self = Fade {
            from: now,
            to,
            gone: 0.0,
            long: if moves { long } else { 0.0 },
        };
    }

    pub fn now(&self) -> f64 {
        if self.gone >= self.long {
            return self.to;
        }
        self.from + (self.to - self.from) * ease(self.gone / self.long)
    }

    pub fn step(&mut self, dt: f64) {
        self.gone += dt;
    }

    pub fn settled(&self) -> bool {
        self.gone >= self.long
    }
}

/// CSS 里的 `ease`：`cubic-bezier(.25, .1, .25, 1)`。
pub fn ease(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    let curve = |a: f64, b: f64, t: f64| {
        let s = 1.0 - t;
        3.0 * s * s * t * a + 3.0 * s * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if curve(0.25, 0.25, mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    curve(0.1, 1.0, (lo + hi) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_arrive_and_keep_their_speed() {
        assert!((MOVE[1] - 170.0f64.sqrt() * 2.2).abs() < 1e-9);
        for start in [Spring::moving(0.0), Spring::sizing(0.0)] {
            let mut s = start;
            s.to = 100.0;
            // 走得再碎，到的地方也一样。
            let mut whole = s;
            whole.step(0.2);
            (0..200).for_each(|_| s.step(0.001));
            assert!((s.at - whole.at).abs() < 1e-6, "{} {}", s.at, whole.at);
            // 半路换了方向，下一小步还在往前。
            let before = s.at;
            s.to = 0.0;
            s.step(0.001);
            assert!(s.at > before);
            (0..5000).for_each(|_| s.step(0.001));
            assert!(s.settled() && s.at.abs() < 0.001);
        }
    }

    #[test]
    fn fades_start_from_where_they_are() {
        // CSS 的 ease 在一半时走了八成。
        assert!((ease(0.5) - 0.8024).abs() < 0.0005, "{}", ease(0.5));
        assert!(ease(0.0).abs() < 1e-9 && (ease(1.0) - 1.0).abs() < 1e-9);
        let mut f = Fade::new(0.0);
        f.go(1.0, FADE);
        f.step(0.1);
        let half = f.now();
        assert!(half > 0.3 && half < 0.5, "{half}");
        f.go(0.0, FADE);
        assert!((f.now() - half).abs() < 1e-9);
        f.step(1.0);
        assert!(f.settled() && f.now() == 0.0);
    }
}
