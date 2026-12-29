//! 放大着看的视频交给 RTX 视频超分（`upscale.rs`）。

use slint::wgpu_30::wgpu;
use specular_core::PixelLayout;

use super::*;
use crate::upscale::{self, Pace, Status, Why};

/// 停着的画面，窗口变了大小以后等多久重做一遍。
const SOON: Duration = Duration::from_millis(200);

impl App {
    /// 这一帧能超分就换成超分过的，不能就原样给回来。
    pub(super) fn upscaled(&mut self, t: wgpu::Texture, lit: bool) -> wgpu::Texture {
        let before = self.upscale.status();
        if !settings::now().vsr {
            if before.is_some() {
                self.upscale.rest();
            }
            return t;
        }
        // 拖着进度条时先给的小图，马上就换掉。
        if self.frame.as_ref().is_some_and(|f| f.strip) {
            return t;
        }
        let still = !self.playing.as_ref().is_some_and(Playing::is_playing);
        let hdr = lit
            || self.frame.as_ref().is_some_and(
                |f| matches!(f.raster.layout, PixelLayout::Yuv(e) if e.colour.is_hdr()),
            );
        let better = if hdr {
            self.upscale.off(Why::Hdr);
            None
        } else {
            let want = self.shown_at((t.width(), t.height()));
            let pace = self.pace(still);
            let gpu = self.gpu.as_ref().map(gpu::Gpu::device);
            gpu.and_then(|d| self.upscale.run(d, &t, want, pace))
        };
        if still && self.upscale.restless() {
            self.after(&self.upscale_timer, SOON, App::upscale_again);
        }
        if self.upscale.status() != before {
            self.recount_facts();
        }
        better.unwrap_or(t)
    }

    /// 现在隔多久一帧，倍速也算上。
    fn pace(&self, still: bool) -> Pace {
        let delay = self.frame.as_ref().map(|f| f.delay);
        match delay.filter(|d| !still && !d.is_zero()) {
            Some(d) => Pace::Every(d.div_f64(self.speed.max(0.1))),
            None => Pace::Still,
        }
    }

    /// 这么大的画面在屏幕上占多大；没有放大就是 `None`。
    fn shown_at(&self, from: (u32, u32)) -> Option<(u32, u32)> {
        let s = self.space();
        let r = self.view.rect(s);
        let k = self.ui().window().scale_factor();
        let turned = |w: f32, h: f32| {
            if self.turns % 2 == 1 {
                (h * k, w * k)
            } else {
                (w * k, h * k)
            }
        };
        upscale::target(from, turned(r.w, r.h), turned(s.win.0, s.win.1))
    }

    /// 窗口变了大小。在放的下一帧就跟上了，停着的要自己重做。
    pub(super) fn follow_size(&self) {
        let still = self.playing.as_ref().is_some_and(|p| !p.is_playing());
        if still && self.upscale.status().is_some() {
            self.after(&self.upscale_timer, SOON, App::upscale_again);
        }
    }

    fn upscale_again(&mut self) {
        let still = self.playing.as_ref().is_some_and(|p| !p.is_playing());
        if let Some(f) = self.frame.clone().filter(|_| still) {
            self.show_frame(&f);
        }
    }

    /// 信息面板里的一行；没打开这个设置，或者看的不是视频，就没有。
    pub(super) fn upscale_status(&self) -> Option<Status> {
        let on = settings::now().vsr && self.desk() == Desk::Video;
        self.upscale.status().filter(|_| on)
    }
}
