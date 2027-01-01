//! 有没有新版本，和怎么反馈问题：设置里“关于”那一页的几个按钮，以及发现新版本时的提示。

use super::*;
use crate::update::{self, Asked};
use crate::{crash, frame};

/// “发现新版本”的提示留多久。
const LINGER: Duration = Duration::from_secs(8);

impl App {
    /// 打开一会儿以后，自动看看有没有新版本。
    pub fn await_update(&self) {
        // 自动操作检查时不冒出别的提示，除非正是要看它。
        if cfg!(feature = "script") && std::env::var_os("ARIADNE_LATEST").is_none() {
            return;
        }
        self.after(&self.update_timer, update::SETTLE, |a| {
            if !settings::now().updates {
                return;
            }
            // 别的窗口可能刚问过。
            if update::due(a.memory.reread_update().asked, update::now()) {
                a.ask_update(false);
            } else {
                a.tell_update();
            }
        });
    }

    /// 问到了什么；这次还没问，就照上次问到的说。
    pub(super) fn update_state(&self) -> Asked {
        match &self.upkeep {
            Asked::Not => update::newer(&self.memory.update().newest, update::OWN)
                .map_or(Asked::Not, Asked::Newer),
            a => a.clone(),
        }
    }

    pub(super) fn ask_update(&mut self, by_hand: bool) {
        if self.upkeep == Asked::Asking {
            return;
        }
        self.upkeep = Asked::Asking;
        self.work("ariadne-update", move || {
            Some(Reply::Update(update::ask(), by_hand))
        });
        self.show_options();
    }

    pub(super) fn update_asked(&mut self, found: Asked, by_hand: bool) {
        let newest = match &found {
            Asked::Newer(v) => Some(v.clone()),
            Asked::Newest => Some(String::new()),
            _ => None,
        };
        if let Some(newest) = newest {
            let mut u = self.memory.update().clone();
            (u.asked, u.newest) = (update::now(), newest);
            self.memory.set_update(u);
            self.save_later();
        }
        self.upkeep = found;
        self.show_options();
        if !by_hand {
            self.tell_update();
        }
    }

    /// 每个新版本只提示一次；全屏、放映时不打扰，开着设置时那里就看得到。
    fn tell_update(&mut self) {
        let u = self.memory.update();
        let Some(v) = update::newer(&u.newest, update::OWN) else {
            return;
        };
        if u.told == v || self.full || self.show.is_some() || self.options.open {
            return;
        }
        let told = v.clone();
        self.memory.set_update(Update { told, ..u.clone() });
        self.save_later();
        self.toast_with(&tf!("发现新版本 {version}", version = v), t!("查看"));
        self.offer.set(Offer::Update);
        self.hide_toast(LINGER);
    }

    /// 新版本在网页上看，下不下载由用户决定。
    pub(super) fn see_update(&mut self) {
        self.to_web(update::PAGE);
    }

    /// 网址交给浏览器，没有打开文件时也行。
    pub(super) fn to_web(&self, a: &str) {
        if self.silent {
            return println!("打开网址：{a}");
        }
        self.toast(if frame::browse(a) {
            t!("已在浏览器中打开")
        } else {
            t!("无法打开此链接")
        });
    }

    pub(super) fn see_crashes(&mut self) {
        let dir = crash::folder().filter(|d| d.is_dir());
        if !dir.is_some_and(|d| frame::browse(&d.to_string_lossy())) {
            self.toast(t!("无法打开此文件夹"));
        }
    }
}
