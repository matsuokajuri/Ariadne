//! 键盘的焦点：在菜单里上下走，菜单开了、关了各停到哪里，停着的控件没了就回到内容上。

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use i_slint_core::input::FocusReason;
use i_slint_core::item_tree::ItemWeak;
use i_slint_core::items::ScrollBehavior;
use i_slint_core::window::WindowInner;
use slint::{ComponentHandle, Timer};

use crate::{AppWindow, Keys};

/// 点了这么久以内开的菜单，是鼠标开的。
const CLICKED: Duration = Duration::from_millis(600);

/// 菜单里最多越过几个不在菜单里的（输入框、内容）。
const OUTSIDE: usize = 16;

thread_local! {
    /// 上一次按下鼠标或者手指。
    static POINTED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// 开菜单以前停在哪里。
    static OPENER: RefCell<Option<ItemWeak>> = const { RefCell::new(None) };
    /// 上一回说的是开着哪个菜单。
    static OPEN: Cell<i32> = const { Cell::new(0) };
}

/// 鼠标或者手指按下了。
pub fn pointed() {
    POINTED.set(Some(Instant::now()));
}

/// 在菜单里走：1、-1 是下一项、上一项，2、-2 是第一项、最后一项。到了头绕回去。
pub fn walk(ui: &AppWindow, by: i32) {
    let window = WindowInner::from_pub(ui.window());
    let keys = ui.global::<Keys>();
    if keys.get_menu() == 0 {
        return;
    }
    window.ensure_tree_instantiated();
    if by.abs() > 1 || lost(ui) {
        ui.invoke_back_to_keys();
    }
    for _ in 0..OUTSIDE {
        if by > 0 {
            window.focus_next_item();
        } else {
            window.focus_previous_item();
        }
        if keys.get_held_menu() {
            // 长单子里下面的几行，露出来才做好；慢慢滚的话，按得快就走到单子外面去了。
            let now = window.focus_item.borrow().upgrade();
            if let Some(i) = now {
                i.try_scroll_into_visible(ScrollBehavior::Instant);
            }
            return;
        }
    }
    ui.invoke_back_to_keys();
}

/// 换了一个菜单，或者关上了（0）。
pub fn turned(ui: &AppWindow, menu: i32) {
    if OPEN.replace(menu) == 0 && menu != 0 {
        let now = WindowInner::from_pub(ui.window())
            .focus_item
            .borrow()
            .clone();
        OPENER.with(|o| *o.borrow_mut() = Some(now));
    }
    let weak = ui.as_weak();
    // 菜单这时还没有做出来，下一轮再停进去。
    Timer::single_shot(Duration::ZERO, move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.global::<Keys>().get_menu() != menu {
            return;
        }
        if menu != 0 {
            let clicked = POINTED.get().is_some_and(|t| t.elapsed() < CLICKED);
            if !clicked {
                walk(&ui, 2);
            }
            return;
        }
        let from = OPENER.with(|o| o.borrow_mut().take());
        // 已经停到别处去了（查找框、别的页面）就不动它。
        if !lost(&ui) && !ui.global::<Keys>().get_held_menu() {
            return;
        }
        ui.invoke_back_to_keys();
        if let Some(i) = from.and_then(|i| i.upgrade()).filter(|i| i.is_visible()) {
            WindowInner::from_pub(ui.window()).set_focus_item(&i, true, FocusReason::Programmatic);
        }
    });
}

/// 哪里都没有停着：停着的那个控件不在了。
fn lost(ui: &AppWindow) -> bool {
    let window = WindowInner::from_pub(ui.window());
    window.focus_item.borrow().upgrade().is_none()
}

/// 停着的控件不在了，就回到内容上，按键才有人收。
pub fn keep(ui: &AppWindow) {
    if lost(ui) {
        ui.invoke_back_to_keys();
    }
}

/// 按了键以后，停着的控件也许跟着没了（面板关上了、提示收起了），过一会儿看看。
pub fn check_soon(ui: &AppWindow) {
    if !ui.global::<Keys>().get_held() {
        return;
    }
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(80), move || {
        if let Some(ui) = weak
            .upgrade()
            .filter(|ui| ui.global::<Keys>().get_menu() == 0)
        {
            keep(&ui);
        }
    });
}
