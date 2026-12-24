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
    /// 最多放大到几倍。
    pub max: f32,
}

pub const MAX_ZOOM: f32 = 32.0;
/// 图纸和地图：看得清最细的走线和街道。
pub const MAX_DEEP: f32 = 400.0;

/// `zoom` 为 `None` 时随窗口适应；`off` 是画面中心离窗口中心的距离。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    zoom: Option<f32>,
    off: (f32, f32),
}

impl Space {
    pub fn fit(&self) -> f32 {
        let (cw, ch) = (self.content.0.max(1.0), self.content.1.max(1.0));
        let s = (self.win.0 / cw).min(self.win.1 / ch).max(0.001);
        if self.grow { s } else { s.min(1.0) }
    }
}

impl View {
    pub fn zoom(&self, s: Space) -> f32 {
        self.zoom.unwrap_or_else(|| s.fit())
    }

    pub fn is_fit(&self) -> bool {
        self.zoom.is_none()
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
        (
            lim(s.content.0, s.win.0, self.off.0),
            lim(s.content.1, s.win.1, self.off.1),
        )
    }

    pub fn set_fit(&mut self) {
        *self = View::default();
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
        self.zoom = Some(new);
        self.off = (p.0 - (p.0 - off.0) * k, p.1 - (p.1 - off.1) * k);
        self.off = self.clamped(s);
    }

    /// 平移；返回是否真的动了（到头了就没动，文档据此翻页）。
    pub fn pan(&mut self, dx: f32, dy: f32, s: Space) -> bool {
        let before = self.clamped(s);
        self.off = (before.0 + dx, before.1 + dy);
        self.off = self.clamped(s);
        (self.off.0 - before.0).abs() + (self.off.1 - before.1).abs() > 0.5
    }

    /// 翻页后停在新页的顶部或底部，缩放不变。
    pub fn move_to_edge(&mut self, top: bool, s: Space) {
        self.off.1 = if top { f32::MAX / 4.0 } else { f32::MIN / 4.0 };
        self.off = self.clamped(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Space = Space {
        content: (4000.0, 3000.0),
        win: (1000.0, 600.0),
        grow: false,
        max: MAX_ZOOM,
    };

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

    #[test]
    fn page_edges() {
        let mut v = View::default();
        v.zoom_to(1.0, (500.0, 300.0), S);
        v.move_to_edge(true, S);
        assert_eq!(v.rect(S).y, 0.0);
        v.move_to_edge(false, S);
        assert_eq!(v.rect(S).y, 600.0 - 3000.0);
    }
}
