//! 触摸屏：手指拖着纸走，松手还滑一段；横着划翻页、换文件；两根手指缩放；按住不动是快捷菜单。

use super::*;
use crate::touch::{self, Flick};

/// 按住这么久不动，就是要快捷菜单。
const HOLD: Duration = Duration::from_millis(600);
/// 横着划过这么远（逻辑像素）才算翻页。
const SWIPE: f32 = 60.0;

/// 按着的这根手指。
#[derive(Default)]
pub(super) struct Hand {
    /// 按下的是手指，不是鼠标。
    pub on: bool,
    /// 快捷菜单已经出来了，松手不算点击。
    held: bool,
    /// 走了多远。
    gone: (f32, f32),
    /// 画面跟着走过。
    moved: bool,
    flick: Flick,
    timer: Timer,
}

impl Hand {
    fn dragged(&self) -> bool {
        self.gone.0.hypot(self.gone.1) >= CLICK
    }

    fn go(&mut self, dx: f32, dy: f32) {
        self.gone = (self.gone.0 + dx, self.gone.1 + dy);
        self.flick.moved(Instant::now(), dy);
        if self.dragged() {
            self.timer.stop();
        }
    }

    /// 横着划了：`true` 是往后。
    fn swiped(&self) -> Option<bool> {
        let (x, y) = self.gone;
        (!self.moved && x.abs() > SWIPE && x.abs() > 2.0 * y.abs()).then_some(x < 0.0)
    }
}

impl App {
    /// 按下了。
    pub(super) fn hand_down(&mut self, table: bool) {
        self.hand.timer.stop();
        self.hand.on = touch::on();
        self.hand.held = false;
        self.hand.gone = (0.0, 0.0);
        self.hand.moved = false;
        self.hand.flick.start();
        // 动画里按住不动，可能是按着一个按钮。
        if self.hand.on && self.flash.is_none() {
            self.after(&self.hand.timer, HOLD, move |a| a.hold(table));
        }
    }

    fn hold(&mut self, table: bool) {
        if touch::many() {
            return;
        }
        let at = self.pressed;
        if table {
            self.cell_menu(at);
        } else {
            // 手指没有别的办法选字：按住哪个词就选中它。
            if let Some(r) = self.reader.as_mut().filter(|_| self.show.is_none())
                && !r.words.any()
            {
                r.words.pick(&r.strip.seen(), at, false);
                self.layout();
            }
            self.click(at.0, at.1, true);
        }
        self.hand.held = true;
    }

    /// 手指拖着走。照鼠标那样办的返回 `false`。
    pub(super) fn hand_drag(&mut self, dx: f32, dy: f32) -> bool {
        if !self.hand.on {
            return false;
        }
        if self.hand.held || touch::many() {
            return true;
        }
        self.hand.go(dx, dy);
        if self.show.is_some() {
            return true;
        }
        if let Some(r) = &mut self.reader {
            if r.strip.scroll(dx, dy) {
                self.hand.moved = true;
                self.layout();
            }
            return true;
        }
        let ruler = self.ui().global::<Side>().get_ruler();
        if self.desk() == Desk::Picture && !ruler && self.scene().is_none() {
            self.slide.stop();
            let s = self.space();
            if self.view.pan(dx, dy, s) {
                self.hand.moved = true;
                self.layout();
            }
            return true;
        }
        false
    }

    /// 手指在表格里拖着走；鼠标拖的返回 `false`。
    pub(super) fn hand_drag_cells(&mut self, at: (f32, f32)) -> bool {
        if !self.hand.on {
            return false;
        }
        if self.hand.held || touch::many() {
            return true;
        }
        let (from, gone) = (self.pressed, self.hand.gone);
        let (dx, dy) = (at.0 - from.0 - gone.0, at.1 - from.1 - gone.1);
        self.hand.go(dx, dy);
        self.on_table(|g, ui| {
            g.scroll(ui, dx, dy);
        });
        true
    }

    /// 松手了。
    pub(super) fn hand_up(&mut self) {
        self.hand.timer.stop();
        if !self.hand.on || self.hand.held || touch::many() || !self.hand.dragged() {
            return;
        }
        if let Some(on) = self.hand.swiped() {
            if self.show.is_some() {
                return self.step_show(on != self.backwards());
            }
            let pages = self
                .reader
                .as_ref()
                .is_some_and(|r| r.strip.flow != Flow::Scroll);
            if pages {
                return self.turn_page(on != self.leftward());
            }
            let photo = self.reader.is_none() && self.desk() == Desk::Picture;
            if photo && !self.ui().global::<Side>().get_ruler() {
                return self.turn_page(on != self.backwards());
            }
        }
        let speed = self.hand.flick.speed(Instant::now());
        if let Some(r) = &mut self.reader {
            if r.strip.flow == Flow::Scroll && self.show.is_none() {
                r.fling(speed);
            }
        } else if let Some(g) = &mut self.grid {
            g.fling(speed);
        } else if self.long {
            self.slide.fling(speed);
        }
        self.ui().window().request_redraw();
    }

    /// 松手的这一下不是点击：按出了快捷菜单，或者有别的手指。
    pub(super) fn hand_was_busy(&self) -> bool {
        self.hand.on && (self.hand.held || touch::many())
    }

    /// 手指点了一格（按下时还不知道是点还是拖）。
    pub(super) fn hand_tap_cell(&mut self, at: (f32, f32)) {
        if self.hand.on {
            self.on_table(|g, ui| g.press(ui, at.0, at.1, false));
        }
    }

    /// 两根手指：张开多少倍，中间挪了多远。
    pub fn pinch(&mut self, factor: f32, dx: f32, dy: f32, at: (f32, f32)) {
        if self.show.is_some() || self.desk() == Desk::Empty {
            return;
        }
        if factor > 0.0 && factor != 1.0 {
            self.zoom_by(factor, Some(at));
        }
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        if self.reader.is_some() {
            self.push_paper(dx, dy);
        } else if self.grid.is_some() {
            self.on_table(|g, ui| {
                g.scroll(ui, dx, dy);
            });
        } else if self.song().is_none() {
            self.drag_picture(dx, dy, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swipe_goes_sideways() {
        let gone = |x, y, moved| Hand {
            gone: (x, y),
            moved,
            ..Hand::default()
        };
        assert_eq!(gone(-120.0, 10.0, false).swiped(), Some(true));
        assert_eq!(gone(120.0, -10.0, false).swiped(), Some(false));
        assert_eq!(gone(-120.0, 90.0, false).swiped(), None, "斜着的");
        assert_eq!(gone(-30.0, 0.0, false).swiped(), None, "太短");
        assert_eq!(gone(-120.0, 0.0, true).swiped(), None, "是在挪放大的图");
    }
}
