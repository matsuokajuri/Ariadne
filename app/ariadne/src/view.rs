//! 画面放在窗口的哪里：缩放和平移，纯计算。单位是逻辑像素。

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 内容在 100% 时的大小、可用区域，以及适应窗口时是否允许放大。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub content: (f32, f32),
    pub win: (f32, f32),
    pub grow: bool,
    /// 适应窗口时填满它，多出来的裁掉。
    pub over: bool,
    /// 最多放大到几倍。
    pub max: f32,
}

pub const MAX_ZOOM: f32 = 32.0;
/// 图纸和地图：看得清最细的走线和街道。
pub const MAX_DEEP: f32 = 400.0;

/// 长宽比到了多少算长图；手机的整个屏幕是 2.2 上下。
const LONG: f32 = 2.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Zoom {
    /// 随窗口适应，看得到全部。
    #[default]
    Fit,
    /// 宽度随窗口适应，从上往下看；数字是窗口的上边对着内容的哪儿（100% 时的像素）。
    Wide(f32),
    /// 放大到几倍。
    At(f32),
}

/// `off` 是画面中心离窗口中心的距离；适合宽度时不用它。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    zoom: Zoom,
    off: (f32, f32),
}

impl Space {
    /// 适合宽度时几倍；不会放大。
    pub fn wide(&self) -> f32 {
        (self.win.0 / self.content.0.max(1.0)).clamp(0.001, 1.0)
    }

    /// 是不是长图：又长又窄，看得到全部的时候小得看不清。
    pub fn is_long(&self) -> bool {
        self.content.1 >= LONG * self.content.0
            && self.win.1 / self.content.1.max(1.0) < 0.6 * self.wide()
    }

    pub fn fit(&self) -> f32 {
        let (cw, ch) = (self.content.0.max(1.0), self.content.1.max(1.0));
        let (kw, kh) = (self.win.0 / cw, self.win.1 / ch);
        let s = if self.over { kw.max(kh) } else { kw.min(kh) }.max(0.001);
        if self.grow { s } else { s.min(1.0) }
    }
}

impl View {
    pub fn zoom(&self, s: Space) -> f32 {
        match self.zoom {
            Zoom::Fit => s.fit(),
            Zoom::Wide(_) => s.wide(),
            Zoom::At(z) => z,
        }
    }

    pub fn is_fit(&self) -> bool {
        self.zoom == Zoom::Fit
    }

    pub fn is_wide(&self) -> bool {
        matches!(self.zoom, Zoom::Wide(_))
    }

    /// 适合宽度，窗口的上边对着原来对着的地方；原来看着全部就从头看。
    pub fn set_wide(&mut self, s: Space) {
        self.zoom = Zoom::Wide(match self.zoom {
            Zoom::Fit => 0.0,
            _ => self.top(s),
        });
    }

    /// 窗口的上边对着内容的哪儿。
    fn top(&self, s: Space) -> f32 {
        (-self.rect(s).y / self.zoom(s)).max(0.0)
    }

    /// 上下还有多少看不到（逻辑像素），和看到了其中的几分之几。
    pub fn rest(&self, s: Space) -> (f32, f32) {
        let r = self.rect(s);
        let hidden = (r.h - s.win.1).max(0.0);
        (hidden, if hidden > 0.0 { -r.y / hidden } else { 0.0 })
    }

    /// 上下走到几分之几处。
    pub fn go(&mut self, f: f32, s: Space) {
        let (hidden, now) = self.rest(s);
        self.pan(0.0, (now - f.clamp(0.0, 1.0)) * hidden, s);
    }

    pub fn rect(&self, s: Space) -> Rect {
        let z = self.zoom(s);
        let (w, h) = (s.content.0 * z, s.content.1 * z);
        let (ox, oy) = self.clamped(s);
        Rect {
            x: (s.win.0 - w) / 2.0 + ox,
            y: (s.win.1 - h) / 2.0 + oy,
            w,
            h,
        }
    }

    /// 比窗口小就居中；比窗口大时边缘不会离开窗口边。
    fn clamped(&self, s: Space) -> (f32, f32) {
        let z = self.zoom(s);
        let lim = |c: f32, w: f32, o: f32| {
            let m = ((c * z - w) / 2.0).max(0.0);
            o.clamp(-m, m)
        };
        let off = match self.zoom {
            Zoom::Wide(top) => (0.0, (s.content.1 * z - s.win.1) / 2.0 - top * z),
            _ => self.off,
        };
        (
            lim(s.content.0, s.win.0, off.0),
            lim(s.content.1, s.win.1, off.1),
        )
    }

    pub fn set_fit(&mut self) {
        *self = View::default();
    }

    /// 换了一张差不多的图，还看着同一处：`old` 和 `new` 是两张图各自的大小。
    pub fn carried(self, old: (f32, f32), new: (f32, f32)) -> View {
        let k = old.0 / new.0.max(1.0);
        if (old.1 / new.1.max(1.0) / k - 1.0).abs() > 0.02 {
            return View::default();
        }
        View {
            zoom: match self.zoom {
                Zoom::Fit => return View::default(),
                Zoom::Wide(top) => Zoom::Wide(top / k),
                Zoom::At(z) => Zoom::At(z * k),
            },
            ..self
        }
    }

    /// 以窗口里的点 `at` 为中心缩放：那一点下面的内容不动。
    pub fn zoom_by(&mut self, factor: f32, at: (f32, f32), s: Space) {
        self.zoom_to(self.zoom(s) * factor, at, s);
    }

    pub fn zoom_to(&mut self, zoom: f32, at: (f32, f32), s: Space) {
        let old = self.zoom(s);
        let new = zoom.clamp(s.fit().min(0.1), s.max);
        let off = self.clamped(s);
        let k = new / old;
        let p = (at.0 - s.win.0 / 2.0, at.1 - s.win.1 / 2.0);
        self.zoom = Zoom::At(new);
        self.off = (p.0 - (p.0 - off.0) * k, p.1 - (p.1 - off.1) * k);
        self.off = self.clamped(s);
    }

    /// 让内容里的一块看得清：至少放大到 `tall` 那么高，摆到窗口中间。已经看得清的不动。
    /// 左上右下按内容的几分之几给；窗口上边 `bar` 那么高有东西压着。
    pub fn show(&mut self, area: [f32; 4], tall: f32, bar: f32, s: Space) {
        let [x0, y0, x1, y1] = area;
        let now = self.zoom(s);
        // 竖着写的字，窄的那边才是字的大小。
        let (w, h) = ((x1 - x0) * s.content.0, (y1 - y0) * s.content.1);
        let fits = (s.win.0 * 0.6 / w.max(1e-3)).min(s.win.1 * 0.6 / h.max(1e-3));
        let short = w.min(h).max(1e-3);
        let zoom = now.max((tall / short).min(fits)).min(s.max);
        let r = self.rect(s);
        let clear = r.x + x0 * r.w >= 0.0
            && r.x + x1 * r.w <= s.win.0
            && r.y + y0 * r.h >= bar
            && r.y + y1 * r.h <= s.win.1;
        if zoom <= now * 1.001 && clear {
            return;
        }
        self.zoom = Zoom::At(zoom);
        let off = |a: f32, b: f32, long: f32| (0.5 - (a + b) / 2.0) * long * zoom;
        self.off = (off(x0, x1, s.content.0), off(y0, y1, s.content.1));
        self.off = self.clamped(s);
    }

    /// 平移；返回是否真的动了（到头了就没动，文档据此翻页）。
    pub fn pan(&mut self, dx: f32, dy: f32, s: Space) -> bool {
        let before = self.clamped(s);
        let to = (before.0 + dx, before.1 + dy);
        if self.is_wide() {
            let z = self.zoom(s);
            self.zoom = Zoom::Wide(((s.content.1 * z - s.win.1) / 2.0 - to.1) / z);
            // 走过了头的不记着，往回走马上就动。
            self.zoom = Zoom::Wide(self.top(s));
        } else {
            self.off = to;
            self.off = self.clamped(s);
        }
        let now = self.clamped(s);
        (now.0 - before.0).abs() + (now.1 - before.1).abs() > 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_a_small_piece_large_enough() {
        let mut v = View::default();
        // 内容 4000 × 3000 里 80 × 20 的一小块，适应窗口时只有 4 高。
        let area = [0.75, 0.5, 0.77, 0.5 + 20.0 / 3000.0];
        v.show(area, 16.0, 40.0, S);
        assert!((v.zoom(S) - 0.8).abs() < 1e-3);
        let r = v.rect(S);
        let (x, y) = (r.x + 0.76 * r.w, r.y + (area[1] + area[3]) / 2.0 * r.h);
        assert!(
            (x - 500.0).abs() < 0.5 && (y - 300.0).abs() < 0.5,
            "{x} {y}"
        );
        // 已经看得清了，下一次不动。
        let was = v;
        v.show(area, 16.0, 40.0, S);
        assert_eq!(v, was);
    }

    const S: Space = Space {
        content: (4000.0, 3000.0),
        win: (1000.0, 600.0),
        grow: false,
        over: false,
        max: MAX_ZOOM,
    };

    #[test]
    fn filling_the_window_cuts_the_sides() {
        let s = Space {
            over: true,
            grow: true,
            ..S
        };
        let r = View::default().rect(s);
        assert_eq!((r.x, r.y, r.w, r.h), (0.0, -75.0, 1000.0, 750.0));
    }

    #[test]
    fn the_next_photo_shows_the_same_spot() {
        let mut v = View::default();
        assert!(v.carried((40.0, 30.0), (40.0, 30.0)).is_fit());
        v.zoom_to(1.0, (900.0, 100.0), S);
        let half = Space {
            content: (2000.0, 1500.0),
            ..S
        };
        let (a, b) = (v.rect(S), v.carried(S.content, half.content).rect(half));
        assert!((a.x - b.x).abs() < 0.1 && (a.w - b.w).abs() < 0.1);
        // 竖的换成横的，没有同一处可说。
        assert!(v.carried((4000.0, 3000.0), (3000.0, 4000.0)).is_fit());
    }

    #[test]
    fn fits_and_centres() {
        let r = View::default().rect(S);
        assert_eq!((r.w, r.h), (800.0, 600.0));
        assert_eq!((r.x, r.y), (100.0, 0.0));
        // 小图不放大，视频放大铺满。
        let small = Space {
            content: (100.0, 50.0),
            ..S
        };
        assert_eq!(small.fit(), 1.0);
        assert_eq!(
            Space {
                grow: true,
                ..small
            }
            .fit(),
            10.0
        );
    }

    /// 画面比窗口窄的那个方向始终居中，所以用和窗口同比例的画面来验。
    #[test]
    fn zoom_keeps_the_point_under_the_pointer() {
        const S: Space = Space {
            content: (5000.0, 3000.0),
            ..super::tests::S
        };
        let mut v = View::default();
        let at = (400.0, 250.0);
        let under = |v: &View| {
            let r = v.rect(S);
            ((at.0 - r.x) / r.w, (at.1 - r.y) / r.h)
        };
        let before = under(&v);
        for _ in 0..6 {
            v.zoom_by(1.25, at, S);
        }
        let after = under(&v);
        assert!((before.0 - after.0).abs() < 0.01, "{before:?} {after:?}");
        assert!((before.1 - after.1).abs() < 0.01, "{before:?} {after:?}");
    }

    #[test]
    fn pan_stops_at_the_edge() {
        let mut v = View::default();
        assert!(!v.pan(50.0, 50.0, S), "适应窗口时不能拖走");
        v.zoom_to(1.0, (500.0, 300.0), S);
        assert!(v.pan(1e6, 0.0, S));
        assert_eq!(v.rect(S).x, 0.0);
        assert!(!v.pan(10.0, 0.0, S));
    }

    /// 手机上的长截图，1.5 倍缩放的屏幕。
    const TALL: Space = Space {
        content: (720.0, 13_000.0),
        win: (1180.0, 736.0),
        ..S
    };

    #[test]
    fn long_pictures_are_told_from_tall_ones() {
        assert!(TALL.is_long());
        let of = |w: f32, h: f32| Space {
            content: (w, h),
            ..TALL
        };
        // 一屏的截图、竖着拍的照片。
        assert!(!of(720.0, 1600.0).is_long());
        assert!(!of(2000.0, 3000.0).is_long());
        // 又窄又长，但是窗口里放得下。
        assert!(!of(60.0, 700.0).is_long());
        assert!(!of(13_000.0, 720.0).is_long());
        assert!(of(4000.0, 20_000.0).is_long());
    }

    #[test]
    fn long_pictures_start_at_the_top() {
        let mut v = View::default();
        v.set_wide(TALL);
        // 比窗口窄的不放大，居中。
        let r = v.rect(TALL);
        assert_eq!((r.x, r.y, r.w), (230.0, 0.0, 720.0));
        assert!(!v.pan(0.0, 100.0, TALL));
        assert!(v.pan(0.0, -600.0, TALL));
        assert!((v.rect(TALL).y + 600.0).abs() < 0.01);
        // 到了头就停住，往回走马上就动。
        assert!(v.pan(0.0, -1e6, TALL));
        assert!(!v.pan(0.0, -50.0, TALL));
        assert!((v.rest(TALL).1 - 1.0).abs() < 1e-4);
        assert!(v.pan(0.0, 50.0, TALL));
        v.go(0.5, TALL);
        assert!((v.rest(TALL).1 - 0.5).abs() < 1e-4);
        v.go(0.0, TALL);
        assert_eq!(v.rect(TALL).y, 0.0);
    }

    /// 窗口变窄，图跟着变窄，窗口上边对着的还是那一行。
    #[test]
    fn the_same_line_stays_at_the_top() {
        let mut v = View::default();
        v.set_wide(TALL);
        v.pan(0.0, -3000.0, TALL);
        let slim = Space {
            win: (360.0, 736.0),
            ..TALL
        };
        let r = v.rect(slim);
        assert_eq!((r.x, r.w), (0.0, 360.0));
        assert!((r.y + 1500.0).abs() < 0.01, "{r:?}");
        // 放大到 100%，再回到适合宽度，还是那一行。
        v.zoom_to(1.0, (180.0, 0.0), slim);
        assert!(!v.is_wide());
        assert!((v.rect(slim).y + 3000.0).abs() < 0.1);
        v.set_wide(slim);
        assert!((v.rect(slim).y + 1500.0).abs() < 0.1);
        // 清楚一倍的同一张。
        let big = (1440.0, 26_000.0);
        let twice = Space {
            content: big,
            ..slim
        };
        let r = v.carried(slim.content, big).rect(twice);
        assert!((r.y + 1500.0).abs() < 0.1, "{r:?}");
    }
}
