//! 一首接一首，中间不停：快放完时在后台打开下一首，交给正放着的声音，由它一个采样不差地接上；
//! 声卡不用重开，界面随后跟过去。

use super::*;
use crate::playing::{self, Carried};

/// 还剩这么久就去打开下一首；慢的网络盘也来得及。
const EARLY: Duration = Duration::from_secs(20);

/// 接在正放着的后面的那一首。
pub(super) struct Coming {
    /// `files` 里的第几个；播放列表里同一个文件可以有好几处。
    at: usize,
    path: PathBuf,
    /// 已经打开了，换过去时不用再读。
    ready: Option<Box<Loaded>>,
}

impl App {
    /// 已经挑好接着放它。
    pub(super) fn lined_up(&self, path: &Path) -> bool {
        self.coming.as_ref().is_some_and(|c| c.path == path)
    }

    /// 快放完了：备好下一首。顺序、文件有了变化，就换成现在该放的。
    pub(super) fn line_up(&mut self, now: Instant) {
        let (Some(p), Some(_)) = (&self.playing, self.song()) else {
            return;
        };
        let left = p.duration().unwrap_or_default().saturating_sub(p.time(now));
        if self.coming.is_none() && left.as_secs_f64() / self.speed > EARLY.as_secs_f64() {
            return;
        }
        // 正反复放一段的，不往下走。
        let round = matches!(p.span(), Some((_, Some(_))));
        let next = (!round).then(|| self.after_this()).flatten();
        let own = next == Some(self.at);
        let next = next.filter(|&i| files::is_sound(&self.files[i]));
        match (&mut self.coming, next) {
            (None, None) => return,
            (Some(c), Some(at)) if c.path == self.files[at] => {
                c.at = at;
                return;
            }
            _ => {}
        }
        let Some(p) = &mut self.playing else { return };
        p.set_next(None);
        self.coming = next.map(|at| Coming {
            at,
            path: self.files[at].clone(),
            ready: None,
        });
        let Some(path) = self.coming.as_ref().map(|c| c.path.clone()) else {
            return;
        };
        if own {
            // 就是正放着的这一首。
            let source = self.item.as_ref().map(|i| Arc::clone(i.session.source()));
            return p.set_next(source);
        }
        let (tx, seq, wake) = (self.tx.clone(), self.seq, self.waker());
        let job = self.job(path.clone());
        loader::run(job, self.visiting.clone(), move |r| {
            // 打不开的，到时候照常打开，说出原因。
            if let Ok(l) = r {
                let whole = joins(&l);
                let _ = tx.send(Reply::Next(seq, path, Box::new(l), whole));
                wake();
            }
        });
    }

    /// 下一首打开了；`whole`：能直接接在后面放。
    pub(super) fn next_ready(&mut self, path: &Path, l: Box<Loaded>, whole: bool) {
        let c = self.coming.as_mut().filter(|c| c.path == path);
        let Some(c) = c.filter(|_| l.song.is_some()) else {
            return;
        };
        if whole && let Some(p) = &mut self.playing {
            p.set_next(Some(Arc::clone(l.session.source())));
        }
        c.ready = Some(l);
    }

    /// 要打开的正是备好的那一首。
    pub(super) fn take_ready(&mut self, path: &Path) -> Option<Box<Loaded>> {
        let c = self.coming.take().filter(|c| c.path == path)?;
        c.ready
    }

    /// 声音已经走进下一首了：界面跟过去。
    pub(super) fn go_along(&mut self) {
        let now = Instant::now();
        // 文件夹里多了、少了文件，就重新数是第几个。
        let next = self.coming.as_ref().and_then(|c| {
            let same = |p: &PathBuf| *p == c.path;
            let at = Some(c.at).filter(|&i| self.files.get(i).is_some_and(same));
            let at = at.or_else(|| self.files.iter().position(same))?;
            Some((at, c.path.clone()))
        });
        let Some(p) = &mut self.playing else { return };
        if next.as_ref().is_some_and(|(at, _)| *at == self.at) {
            p.again(now);
            self.coming = None;
            self.done = false;
            return self.after(&self.tick_timer, Duration::ZERO, App::tick);
        }
        let sound = p.hand_over();
        let Some((at, path)) = next else {
            // 刚从文件夹里拿走了。
            playing::hush(sound);
            return self.ended();
        };
        self.at = at;
        self.load(true);
        self.carried = sound.map(|s| (path, s));
    }

    /// 检查用：接着放哪一首，打开了没有，一共开过几次声音。
    #[cfg(feature = "script")]
    pub(super) fn describe_next(&self) -> String {
        let n = playing::OPENED.load(std::sync::atomic::Ordering::Relaxed);
        let c = self.coming.as_ref();
        let c = c.map(|c| (files::name(&c.path), c.ready.is_some()));
        format!("接着放 {c:?} 开过 {n} 次声音")
    }

    /// 接着上一首、已经在放的声音，是给正打开的这个文件的才要。
    pub(super) fn take_carried(&mut self) -> Option<Carried> {
        let (path, sound) = self.carried.take()?;
        if self.path() == Some(&path) && self.song().is_some() {
            return Some(sound);
        }
        playing::hush(Some(sound));
        None
    }
}

/// 能不能直接接在后面放：有好几条音轨、又说过想听哪种语言的，要单独去挑。
fn joins(l: &Loaded) -> bool {
    settings::now().voice().is_empty() || {
        let x = specular_video::extras::read(l.session.source().bytes());
        x.audio.len() < 2
    }
}
