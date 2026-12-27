//! 键盘上的媒体键和系统的媒体控件：告诉系统在放什么，照它的按键做。

use super::*;
use crate::media::{About, Panel, Press, State};

/// 位置由系统照速度自己往前推，隔这么久对一次。
const EVERY: Duration = Duration::from_secs(5);
/// 差得比这还多，就是跳过去了，马上说。
const JUMP: f64 = 1.0;
/// 封面至少这么大，系统的面板上够用了。
const COVER: u32 = 300;

#[derive(Default)]
pub(super) struct Controls {
    panel: Option<Panel>,
    /// 说过的是哪一次打开的文件，和它前后还有没有能放的。
    about: Option<(u64, bool, bool)>,
    said: Option<(State, Instant)>,
    /// 自动检查时不碰系统的控件，除非脚本要。
    #[cfg(feature = "script")]
    barred: bool,
}

/// 系统照上次说的推算，此刻该在 `now` 说的地方；差得多了或者别的变了，就得再说一次。
fn stale(said: &State, ago: Duration, now: &State) -> bool {
    let run = if said.playing { said.speed } else { 0.0 };
    let guess = said.at.as_secs_f64() + ago.as_secs_f64() * run;
    let same = State {
        at: said.at,
        ..*now
    };
    same != *said || (guess - now.at.as_secs_f64()).abs() > JUMP || said.playing && ago > EVERY
}

impl App {
    /// 放的东西变了、放到了别处，都告诉系统。每次更新画面都会来问，没变就什么也不做。
    pub(super) fn tell_controls(&mut self) {
        let on = settings::now().panel;
        #[cfg(feature = "script")]
        let on = on && !self.controls.barred;
        // 会动的图片也在播放，但不归媒体键管。
        let plays = self.playing.is_some() && desk::plays(self.desk());
        let on = on && (plays || self.unplayed());
        if !on {
            return self.hush_controls();
        }
        let now = Instant::now();
        let p = self.playing.as_ref();
        let mut state = State {
            playing: p.is_some_and(Playing::is_playing),
            at: p.map(|p| p.time(now)).unwrap_or_default(),
            length: p.and_then(Playing::duration).unwrap_or_default(),
            speed: self.speed,
            next: false,
            previous: false,
        };
        let known = self.controls.about.filter(|a| a.0 == self.visit);
        let (_, next, previous) = known.unwrap_or_else(|| {
            let song = self.sings();
            let next = match song {
                true => self.tracks.len() > 1 || self.album.is_some(),
                false => self.film_beside(true).is_some(),
            };
            // 歌总能回到开头。
            (self.visit, next, song || self.film_beside(false).is_some())
        });
        (state.next, state.previous) = (next, previous);
        if self.controls.panel.is_none() {
            let Some(window) = crate::frame::handle(self.ui().window()) else {
                return;
            };
            self.controls.panel = Some(Panel::start(window, self.waker()));
        }
        let fresh = known.is_none().then(|| self.about_playing());
        let c = &mut self.controls;
        let Some(panel) = &c.panel else { return };
        if let Some(a) = fresh {
            panel.about(a);
            c.about = Some((self.visit, next, previous));
            c.said = None;
        }
        let old = c.said.is_none_or(|(s, at)| stale(&s, now - at, &state));
        if old {
            panel.state(state);
            c.said = Some((state, now));
        }
    }

    /// 检查用：碰不碰系统的控件。
    #[cfg(feature = "script")]
    pub fn bar_controls(&mut self, bar: bool) {
        self.controls.barred = bar;
        self.tell_controls();
    }

    /// 文件夹里多了、少了什么：前后还有没有，重新看。
    pub(super) fn recount_controls(&mut self) {
        self.controls.about = None;
        // 停着的时候没有人来问，现在就说。
        if self.playing.is_some() {
            self.tell_controls();
        }
    }

    /// 正看着的是歌，放得了放不了都算。
    pub(super) fn sings(&self) -> bool {
        self.song().is_some()
            || self.item.is_none() && self.path().is_some_and(|p| files::is_sound(p))
    }

    /// 音视频没能打开：媒体键还能换到前后的文件。
    fn unplayed(&self) -> bool {
        let plays = |p: &PathBuf| files::is_sound(p) || files::is_video(p);
        self.item.is_none() && self.ui().get_failed() && self.path().is_some_and(plays)
    }

    /// 没有在放的：不占着媒体键。
    pub(super) fn hush_controls(&mut self) {
        self.controls.about = None;
        if self.controls.said.take().is_some()
            && let Some(p) = &self.controls.panel
        {
            p.off();
        }
    }

    fn about_playing(&self) -> About {
        let song = self.song();
        let film = !self.sings();
        let named = match (song, self.path()) {
            (Some(s), _) => self.piece().unwrap_or(&s.named).clone(),
            (None, Some(p)) => Named::of_file(p),
            _ => Named::default(),
        };
        // 从大到小排着，取够用的里面最小的。
        let covers = self.item.as_ref().filter(|_| song.is_some());
        let covers = covers.map_or(&[][..], |i| &i.levels);
        let big = |l: &&slint::SharedPixelBuffer<_>| l.width().max(l.height()) >= COVER;
        About {
            film,
            title: named.title,
            artist: named.artist,
            album: named.album,
            cover: covers
                .iter()
                .rev()
                .find(big)
                .or_else(|| covers.first())
                .cloned(),
        }
    }

    /// 前面或后面能接着放的那个视频或音乐；文件夹里还可能有图片和文档，跳过去。
    fn film_beside(&self, forward: bool) -> Option<usize> {
        let plays = |i: &usize| {
            let p = &self.files[*i];
            files::is_video(p) || files::is_sound(p)
        };
        let (before, after) = (0..self.at, self.at + 1..self.files.len());
        let wrap = settings::now().wrap;
        match forward {
            true => after.chain(before.filter(|_| wrap)).find(|i| plays(i)),
            false => before
                .rev()
                .chain(after.rev().filter(|_| wrap))
                .find(|i| plays(i)),
        }
    }

    /// 照系统的控件上按的做。
    pub(super) fn take_presses(&mut self) {
        let presses = self.controls.panel.as_ref().map(Panel::presses);
        for press in presses.unwrap_or_default() {
            match press {
                Press::Play | Press::Pause => {
                    if let Some(p) = &mut self.playing
                        && p.is_playing() != (press == Press::Play)
                    {
                        p.toggle(Instant::now());
                    }
                }
                Press::Seek(t) => {
                    if let Some(p) = &mut self.playing {
                        p.seek(t);
                    }
                }
                Press::Next | Press::Previous => {
                    let forward = press == Press::Next;
                    if self.sings() {
                        self.step_track(forward);
                    } else if let Some(at) = self.film_beside(forward) {
                        self.go_file(at);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_only_what_changed() {
        let s = |playing, at, speed| State {
            playing,
            at: Duration::from_secs_f64(at),
            length: Duration::from_secs(100),
            speed,
            next: true,
            previous: false,
        };
        let sec = Duration::from_secs_f64;
        // 照常往前走、停着不动，都不用说。
        assert!(!stale(&s(true, 10.0, 1.0), sec(2.0), &s(true, 12.1, 1.0)));
        assert!(!stale(&s(true, 10.0, 2.0), sec(2.0), &s(true, 14.0, 2.0)));
        assert!(!stale(
            &s(false, 10.0, 1.0),
            sec(60.0),
            &s(false, 10.0, 1.0)
        ));
        // 停了、换了速度、跳了，都要说；放得久了也对一次。
        assert!(stale(&s(true, 10.0, 1.0), sec(2.0), &s(false, 12.0, 1.0)));
        assert!(stale(&s(true, 10.0, 1.0), sec(2.0), &s(true, 12.0, 1.5)));
        assert!(stale(&s(true, 10.0, 1.0), sec(1.0), &s(true, 6.0, 1.0)));
        assert!(stale(&s(false, 10.0, 1.0), sec(1.0), &s(false, 15.0, 1.0)));
        assert!(stale(&s(true, 10.0, 1.0), sec(6.0), &s(true, 16.0, 1.0)));
    }
}
