//! 声音在哪个设备上放：耳机拔了换到音箱，选定的设备接回来了换回去，系统默认的换了跟着换。

use super::*;
use crate::playing::Outlet;
use crate::sound::{self, Devices, Move, Watch};

/// 刚换过，等它安定下来再看。
const SETTLE: Duration = Duration::from_secs(2);
/// 没有设备能放的时候，隔多久再试一次。
const RETRY: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Outlets {
    watch: Option<Watch>,
    /// 上一次换是什么时候。
    moved: Option<Instant>,
    /// 断开的那个叫什么，换好以后告诉用户。
    gone: Option<String>,
    /// 换到选定的设备上去。
    back: bool,
    /// 上次想换到哪儿：换过去了却对不上号的，不反复换。
    aimed: Option<String>,
    /// 说过没有设备可用了。
    told: bool,
}

impl App {
    /// 要不要在后台看着有哪些设备：有声音在放，或者设置页开着。
    pub(super) fn watch_devices(&mut self) {
        let playing = self.playing.as_ref().is_some_and(Playing::is_playing);
        let on = playing || self.options.open;
        if on && self.outlets.watch.is_none() {
            let (tx, wake) = (self.tx.clone(), self.waker());
            self.outlets.watch = Some(Watch::start(move |d| {
                let _ = tx.send(Reply::Devices(d));
                wake();
            }));
        }
        if let Some(w) = &self.outlets.watch {
            w.keep(on);
        }
    }

    /// 设备有了变化。
    pub(super) fn devices_changed(&mut self, d: Devices) {
        self.outlets.aimed = None;
        // 刚插上设备，不用等下一次再试。
        self.outlets.moved = None;
        self.options.heard(d);
        self.show_options();
    }

    /// 声音该换一个设备放的时候就换。
    pub(super) fn follow_device(&mut self, now: Instant) {
        self.watch_devices();
        let Some(p) = &mut self.playing else { return };
        if let Some(d) = p.take_settled() {
            let back = std::mem::take(&mut self.outlets.back);
            let told = std::mem::take(&mut self.outlets.told);
            let text = match self.outlets.gone.take() {
                // 睡眠以后在原来的设备上重新打开，用不着说。
                Some(old) if old == d.name => None,
                Some(old) if !old.is_empty() => Some(tf!(
                    "“{old}”已断开，音频输出已切换到“{new}”",
                    old = old,
                    new = d.name
                )),
                None if !back && !told => None,
                _ => Some(tf!("音频输出已切换到“{name}”", name = d.name)),
            };
            if let Some(text) = text.filter(|_| !d.name.is_empty()) {
                self.toast(&text);
                self.hide_toast(Duration::from_secs(3));
            }
            return;
        }
        if !p.is_playing() {
            return;
        }
        let since = self.outlets.moved.map(|t| now.duration_since(t));
        let quiet = |d| since.is_none_or(|s| s >= d);
        match p.outlet() {
            Outlet::On { device, lost: true } if quiet(SETTLE) => {
                self.outlets.gone = Some(device.name);
            }
            Outlet::On {
                device,
                lost: false,
            } if quiet(SETTLE) => {
                let Some(all) = self.options.outlets() else {
                    return;
                };
                let own = settings::now().device.clone();
                let Some(to) = sound::decide(&own, &device.id, all) else {
                    return;
                };
                let aim = match to {
                    Move::Chosen => Some(own),
                    Move::Usual => all.usual.clone(),
                };
                // 选定的那个已经不在单子里了，只是还没报错。
                let there = all.list.iter().any(|(id, _)| *id == device.id);
                if aim == self.outlets.aimed {
                    return;
                }
                self.outlets.aimed = aim;
                self.outlets.back = to == Move::Chosen;
                self.outlets.gone = (!there).then_some(device.name);
            }
            // 一个设备也没有的时候不用试。
            Outlet::Homeless if quiet(RETRY) => {
                if self.options.outlets().is_none_or(|d| d.usual.is_none()) {
                    return;
                }
            }
            _ => return,
        }
        self.outlets.moved = Some(now);
        self.reopen_sound();
    }

    /// 检查用：在第几个设备上放，一共几个。
    #[cfg(feature = "script")]
    pub(super) fn describe_outlet(&self) -> String {
        let all = self.options.outlets().map_or(&[][..], |d| &d.list);
        let at = |id: &str| all.iter().position(|(i, _)| i == id);
        let own = at(&settings::now().device);
        match self.playing.as_ref().map(Playing::outlet) {
            Some(Outlet::On { device, lost }) => format!(
                "设备 {:?} 选定 {own:?} 共 {} 断开 {lost}",
                at(&device.id),
                all.len()
            ),
            o => format!("设备 {o:?} 共 {}", all.len()),
        }
    }

    /// 没有设备能放。隔一会儿会再试，只说一次。
    pub(super) fn no_device(&mut self) {
        if !std::mem::replace(&mut self.outlets.told, true) {
            self.toast(t!("没有可用的音频输出设备"));
        }
    }

    /// 在现在该用的设备上重新打开声音。
    pub(super) fn reopen_sound(&mut self) {
        let track = self.voices.chosen_id();
        if let Some(p) = &mut self.playing {
            p.reopen(track);
        }
        self.aim_flash();
    }
}
