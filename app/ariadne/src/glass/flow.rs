//! 菜单从按钮里长出来的样子：按钮上先缩出一滴，胖起来，再拉长成菜单；关上时先鼓一下，整滴流回去。
//!
//! 照搬 rust-glass 0.5.1 的 `animation.rs`（`Liquid`、`Flow`）和 `widgets/popup.rs`
//! （<https://github.com/MasterKPG/rust-glass>，MIT，全文见 `licenses/rust-glass.txt`）。它每帧往前
//! 走一步，这里从出发的那一刻算起，说过了多久就是什么样，界面（`parts.slint` 的 `Grown`）只要一个
//! 走着的钟。

use crate::Blob;

/// 一根弹簧：多久走一趟（秒），多稳。
#[derive(Clone, Copy, Debug)]
struct Tuning {
    response: f32,
    damping: f32,
}

const fn tuned(response: f32, damping: f32) -> Tuning {
    Tuning { response, damping }
}

#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    value: f32,
    velocity: f32,
}

impl Spring {
    fn at(value: f32) -> Spring {
        Spring {
            value,
            velocity: 0.0,
        }
    }

    /// 往 `target` 走 `dt` 秒，和走几步无关。
    fn step(&mut self, target: f32, to: Tuning, dt: f32) {
        let w = std::f32::consts::TAU / to.response;
        let z = to.damping;
        let (x0, v0) = (self.value - target, self.velocity);
        let (x, v) = if z > 0.999 {
            let c = v0 + w * x0;
            let e = (-w * dt).exp();
            ((x0 + c * dt) * e, (v0 - w * c * dt) * e)
        } else {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let b = (v0 + z * w * x0) / wd;
            (
                e * (x0 * c + b * s),
                e * (v0 * c - (z * w * b + wd * x0) * s),
            )
        };
        self.value = target + x;
        self.velocity = v;
    }
}

/// 一滴怎么流：长的一边和位置、面积各用一根弹簧；`drain` 是面积先撑多久再跟着小；`kick` 是出发时
/// 推一把。
#[derive(Clone, Copy, Debug)]
struct Flow {
    stretch: Tuning,
    volume: Tuning,
    drain: f32,
    kick: f32,
}

/// 长大：面积先灌进来，短的一边胖过头，长的一边拉开时再收回去。
const GROW: Flow = Flow {
    stretch: tuned(0.355, 0.81),
    volume: tuned(0.22, 0.71),
    drain: 0.0,
    kick: 6.8,
};
/// 缩回去：轮廓先收，面积还撑着，鼓一下，再整滴流走。
const SHRINK: Flow = Flow {
    stretch: tuned(0.42, 0.83),
    volume: tuned(0.20, 0.63),
    drain: 0.26,
    kick: 0.0,
};
/// 按钮缩成一滴，很快，不弹。
const PINCH: Flow = Flow {
    stretch: tuned(0.06, 1.0),
    volume: tuned(0.06, 1.0),
    drain: 0.0,
    kick: 0.0,
};

/// 短的一边最多胖到两头大的那个的几倍；长大的时候不会比长的一边还长。
const SPREAD: f32 = 1.3;
const ROUND: f32 = 1.0;

/// 长多久算完，秒。
const LONG: f32 = 1.2;
/// 一步多久，秒。
const STEP: f32 = 1.0 / 240.0;

/// 左上角和大小。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    min: [f32; 2],
    size: [f32; 2],
}

impl Rect {
    fn around(center: [f32; 2], size: [f32; 2]) -> Rect {
        let size = size.map(|v| v.max(1.0));
        Rect {
            min: std::array::from_fn(|i| center[i] - size[i] / 2.0),
            size,
        }
    }

    fn center(&self) -> [f32; 2] {
        std::array::from_fn(|i| self.min[i] + self.size[i] / 2.0)
    }

    fn area(&self) -> f32 {
        self.size[0] * self.size[1]
    }

    /// 差得最多的一条边差多少。
    fn off(&self, to: &Rect) -> f32 {
        (0..2)
            .map(|i| {
                let (a, b) = (self.min[i], to.min[i]);
                (a - b).abs().max((a + self.size[i] - b - to.size[i]).abs())
            })
            .fold(0.0, f32::max)
    }
}

/// 一滴正从一块长方形流成另一块。
struct Liquid {
    /// 两块里位置都一样的那一点，和它在这一滴里占几分之几处。
    pivot: [Spring; 2],
    hold: [f32; 2],
    /// 变得最多的一边：0 是宽。
    axis: usize,
    stretch: Spring,
    volume: Spring,
    drain: Spring,
    target: Rect,
    spread: f32,
    round: f32,
    flow: Flow,
}

impl Liquid {
    /// 从 `r` 出发，那时左上角和大小各变得 `rate` 这么快，往 `target` 流。
    fn new(r: Rect, rate: [[f32; 2]; 2], target: Rect, flow: Flow) -> Liquid {
        let [dmin, ds] = rate;
        let hold: [f32; 2] = std::array::from_fn(|i| {
            let grows = target.size[i] - r.size[i];
            if grows.abs() > 0.5 {
                ((r.min[i] - target.min[i]) / grows).clamp(0.0, 1.0)
            } else {
                0.5
            }
        });
        let change = |i: usize| (target.size[i] / r.size[i]).ln().abs();
        let axis = usize::from(change(0) < change(1));
        let other = 1 - axis;
        let aspect = |v: [f32; 2]| v[other] / v[axis];
        let mut stretch = Spring {
            value: r.size[axis],
            velocity: ds[axis],
        };
        if dmin.iter().chain(&ds).all(|v| v.abs() < 1.0) {
            stretch.velocity += flow.kick * (target.size[axis] - r.size[axis]);
        }
        Liquid {
            pivot: std::array::from_fn(|i| Spring {
                value: r.min[i] + hold[i] * r.size[i],
                velocity: dmin[i] + hold[i] * ds[i],
            }),
            hold,
            axis,
            stretch,
            volume: Spring {
                value: r.area(),
                velocity: ds[0] * r.size[1] + r.size[0] * ds[1],
            },
            drain: Spring::at(r.area()),
            target,
            spread: r.size[other].max(target.size[other]) * SPREAD,
            round: ROUND.max(aspect(r.size)).max(aspect(target.size)),
            flow,
        }
    }

    fn step(&mut self, dt: f32) {
        let to = self.target;
        for i in 0..2 {
            let pivot = to.min[i] + self.hold[i] * to.size[i];
            self.pivot[i].step(pivot, self.flow.stretch, dt);
        }
        self.stretch.step(to.size[self.axis], self.flow.stretch, dt);
        let fill = if self.flow.drain > 0.0 {
            self.drain.step(to.area(), tuned(self.flow.drain, 1.0), dt);
            self.drain.value
        } else {
            to.area()
        };
        self.volume.step(fill, self.flow.volume, dt);
        // 表面绷着，短的一边胖不了太多
        let major = self.stretch.value.max(1.0);
        let (side, rate) = if major * self.round < self.spread {
            (major * self.round, 2.0 * self.round * self.stretch.velocity)
        } else {
            (self.spread, self.stretch.velocity * self.spread / major)
        };
        if self.volume.value > major * side {
            self.volume.value = major * side;
            self.volume.velocity = self.volume.velocity.min(rate * major);
        }
    }

    fn rect(&self) -> Rect {
        let major = self.stretch.value.max(1.0);
        let minor = (self.volume.value / major).max(1.0);
        let mut size = [minor; 2];
        size[self.axis] = major;
        Rect {
            min: std::array::from_fn(|i| self.pivot[i].value - self.hold[i] * size[i]),
            size,
        }
    }

    /// 左上角和大小各变得多快，每秒。
    fn rates(&self) -> [[f32; 2]; 2] {
        let major = self.stretch.value.max(1.0);
        let dm = self.stretch.velocity;
        let mut ds = [(self.volume.velocity * major - self.volume.value * dm) / (major * major); 2];
        ds[self.axis] = dm;
        [
            std::array::from_fn(|i| self.pivot[i].velocity - self.hold[i] * ds[i]),
            ds,
        ]
    }

    /// 离要去的样子还差多少：1 是差得远，路上都是圆的；0 是到了。
    fn unsettled(&self) -> f32 {
        let size = self.rect().size;
        let off = (0..2)
            .map(|i| (size[i] / self.target.size[i]).ln().abs())
            .fold(0.0, f32::max);
        super::material::smoothstep(0.0, 0.3, off)
    }
}

/// 从哪儿长出来。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum From {
    /// 一颗按钮
    Control,
    /// 右键点的地方
    Point,
    /// 上一层菜单
    Menu,
}

/// 按钮上缩出的那一滴：比按钮的短边小一点，往菜单那边挪一点。右键点的地方，是紧挨着的一小滴。
fn seed(from: From, r: Rect, full: Rect) -> Rect {
    let [a, b] = [r.center(), full.center()];
    let way = [b[0] - a[0], b[1] - a[1]];
    let long = way[0].hypot(way[1]).max(1e-3);
    let (d, by) = match from {
        From::Point => (22.0, 11.0),
        _ => {
            let short = r.size[0].min(r.size[1]);
            (short * 0.85, short * 0.2)
        }
    };
    Rect::around(std::array::from_fn(|i| a[i] + way[i] / long * by), [d, d])
}

fn blob(l: &Liquid, t: Spring, home: Option<f32>) -> Blob {
    let r = l.rect();
    let [dmin, ds] = l.rates();
    Blob {
        x: r.min[0],
        y: r.min[1],
        w: r.size[0],
        h: r.size[1],
        vx: dmin[0],
        vy: dmin[1],
        vw: ds[0],
        vh: ds[1],
        grown: t.value,
        rate: t.velocity,
        round: l.unsettled(),
        home: home.unwrap_or(f32::MAX),
    }
}

/// 从 `start` 出发 `age` 秒以后是什么样。
///
/// `anchor` 是按钮，`full` 是整个菜单，都是中点和大小。`from` 是从哪儿来：0 按钮，1 右键点的地方，
/// 2 上一层菜单。`start` 的 `w` 是 0，就是刚出来。
pub fn flow(
    start: &Blob,
    anchor: [f32; 4],
    full: [f32; 2],
    from: i32,
    going: bool,
    age: f32,
) -> Blob {
    let from = match from {
        1 => From::Point,
        2 => From::Menu,
        _ => From::Control,
    };
    let [cx, cy, w, h] = anchor;
    let anchor = Rect::around([cx, cy], [w, h]);
    let full = Rect::around([full[0] / 2.0, full[1] / 2.0], full);
    let drop = seed(from, anchor, full);
    let end = match (going, from) {
        (false, _) => full,
        (true, From::Point) => drop,
        (true, _) => anchor,
    };
    let goal = f32::from(u8::from(!going));
    if age >= LONG {
        let l = Liquid::new(end, [[0.0; 2]; 2], end, GROW);
        return blob(&l, Spring::at(goal), going.then_some(0.0));
    }
    let new = start.w <= 0.0;
    let mut t = Spring {
        value: start.grown,
        velocity: start.rate,
    };
    let grow = |r: Rect, rate, to: Rect| {
        Liquid::new(
            r,
            rate,
            to,
            if to.area() < r.area() - 0.5 {
                SHRINK
            } else {
                GROW
            },
        )
    };
    let mut l = if !new {
        let r = Rect {
            min: [start.x, start.y],
            size: [start.w.max(1.0), start.h.max(1.0)],
        };
        grow(r, [[start.vx, start.vy], [start.vw, start.vh]], end)
    } else {
        match from {
            From::Control => Liquid::new(anchor, [[0.0; 2]; 2], drop, PINCH),
            From::Point => grow(drop, [[0.0; 2]; 2], full),
            From::Menu => {
                t = Spring::at(1.0);
                grow(anchor, [[0.0; 2]; 2], full)
            }
        }
    };
    let mut pinching = new && from == From::Control;
    let pace = tuned(if going { 0.24 } else { 0.30 }, 1.0);
    // 到过家就算到了：弹簧冲过头再回来，也不重新冒出来
    let mut home = l.rect().off(&end);
    let mut left = age.max(0.0);
    while left > 0.0 {
        let dt = left.min(STEP);
        left -= dt;
        if pinching && l.rect().off(&drop) < 0.5 {
            pinching = false;
            l = grow(l.rect(), l.rates(), full);
        }
        l.step(dt);
        // 那一滴还没成形，菜单不急着出来
        t.step(if pinching { 0.2 } else { goal }, pace, dt);
        home = home.min(l.rect().off(&end));
    }
    blob(&l, t, going.then_some(home))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTON: [f32; 4] = [120.0, 430.0, 36.0, 32.0];
    const MENU: [f32; 2] = [240.0, 400.0];

    fn new() -> Blob {
        Blob::default()
    }

    #[test]
    fn a_menu_swells_out_of_its_button_and_settles() {
        let at = |age: f32| flow(&new(), BUTTON, MENU, 0, false, age);
        let first = at(0.0);
        assert!((first.w - 36.0).abs() < 0.1 && (first.h - 32.0).abs() < 0.1);
        // 先缩成比按钮小的一滴
        let drop = at(0.05);
        assert!(drop.w < 34.0, "{}", drop.w);
        // 半路胖过头，是圆的
        let widest = (0..60).map(|i| at(i as f32 / 60.0).w).fold(0.0, f32::max);
        assert!(widest > 250.0 && widest < 320.0, "{widest}");
        assert!(at(0.12).round > 0.9);
        let end = at(LONG);
        assert_eq!((end.x, end.y, end.w, end.h), (0.0, 0.0, 240.0, 400.0));
        let near = at(1.0);
        assert!((near.w - 240.0).abs() < 0.5 && (near.h - 400.0).abs() < 0.5);
    }

    #[test]
    fn closing_and_opening_again_goes_on_from_where_it_was() {
        let half = flow(&new(), BUTTON, MENU, 0, false, 0.2);
        let back = flow(&half, BUTTON, MENU, 0, true, 0.0);
        assert!((back.w - half.w).abs() < 0.1 && (back.y - half.y).abs() < 0.1);
        assert!((back.vh - half.vh).abs() < half.vh.abs() * 0.01 + 1.0);
        let home = flow(&half, BUTTON, MENU, 0, true, 0.5);
        assert!(home.home < 4.0 && home.grown < 0.05, "{home:?}");
        let again = flow(&home, BUTTON, MENU, 0, false, 1.0);
        assert!((again.h - 400.0).abs() < 1.0);
    }

    #[test]
    fn a_drop_that_is_home_stays_home() {
        let full = flow(&new(), BUTTON, MENU, 0, false, LONG);
        let mut last = f32::MAX;
        for i in 0..70 {
            let home = flow(&full, BUTTON, MENU, 0, true, i as f32 / 60.0).home;
            assert!(home <= last, "{i}: {home} {last}");
            last = home;
        }
        assert!(last < 1.0);
    }

    #[test]
    fn one_menu_turns_into_the_next_without_shrinking_first() {
        let was = [120.0, 250.0, 240.0, 300.0];
        for i in 0..40 {
            let b = flow(&new(), was, MENU, 2, false, i as f32 / 60.0);
            assert!(b.h > 295.0 && b.w > 200.0 && b.grown == 1.0, "{b:?}");
        }
    }
}
