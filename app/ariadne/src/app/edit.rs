//! 编辑：把正看着的文件交给编辑软件，人家存了新的内容，这边就换成新的（交给谁见 `editors.rs`）。
//!
//! Windows 不让别的程序截短、替换一个正映射在内存里的文件。平常打开的文件多半已经整个读进了内存；
//! 太大、太慢而没有这么做的，交出去以后重新读一遍（[`Job::Loose`]），不再占着它。
//!
//! 没有交出去的也盯着：用别的办法改了，或者文件夹里多了、少了什么，一样跟上。

use std::collections::{HashMap, HashSet};
use std::time::SystemTime;

use super::*;
use crate::editors::{self, Found, Program};
use crate::loader::{LOOSE, Shade};

/// 多久看一次文件和它的文件夹变了没有。
const LOOK: Duration = Duration::from_millis(400);
/// 正在放的音视频，隔这么久再看停下来没有。
const HUSH: Duration = Duration::from_secs(1);
/// 新的内容没读出来，过多久再试；一次比一次等得久。
const RETRY: Duration = Duration::from_millis(700);
/// 试过这么多次还不行，说一声。
const PATIENT: u32 = 4;

#[derive(Default)]
pub struct Editing {
    /// 每种格式找到过哪些程序。
    pub found: HashMap<String, Found>,
    /// 正在找的。
    asking: HashSet<String>,
    /// 等找到了马上交出去的是哪个文件。
    waiting: Option<PathBuf>,
    /// 菜单里现在列着的。
    listed: Vec<Program>,
    /// 交出去过的文件：再打开时不占着，改了就重新读。
    out: HashSet<PathBuf>,
    /// 正盯着变化的是第几次打开的文件。
    watching: Option<u64>,
    /// 新内容试着读了几次都没成。
    failed: u32,
}

/// 重新读同一个文件时，原来看到哪儿。
pub struct Stay {
    /// 别的软件存了新的内容；不然只是换个读法，不用声张。
    news: bool,
    turns: u8,
    shade: Option<Shade>,
    page: u32,
    /// 放到哪儿，在放着没有。
    at: Option<(Duration, bool)>,
    /// 动画在放着没有。
    pub flash: Option<(bool, bool)>,
}

/// 文件此刻的样子：什么时候改的，多大。不在了是 `None`。
fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// 隔一会儿看一次的东西变了没有。
struct Watched {
    known: Option<(SystemTime, u64)>,
    last: Option<(SystemTime, u64)>,
}

impl Watched {
    fn new(now: Option<(SystemTime, u64)>) -> Watched {
        Watched {
            known: now,
            last: now,
        }
    }

    /// 正写到一半的、暂时不在的，等它停下来才算。
    fn changed(&mut self, now: Option<(SystemTime, u64)>) -> bool {
        let new = now.is_some() && now != self.known && now == self.last;
        self.last = now;
        if new {
            self.known = now;
        }
        new
    }
}

/// 对话框开着的时候换了文件。
pub(super) fn moved_on() -> &'static str {
    t!("已切换到其他文件，请重新选择")
}

impl App {
    // --- 找程序 ---

    /// 打开了一个文件，看看它能用什么编辑；问系统要几十毫秒，等画面出来了再问。
    pub(super) fn seek_editors(&mut self) {
        self.show_editor();
        let known = |a: &App| {
            a.path()
                .is_none_or(|p| a.editing.found.contains_key(&editors::ext(p)))
        };
        if !known(self) {
            self.after(&self.editor_timer, Duration::from_millis(400), move |a| {
                if !known(a) {
                    a.ask_editors();
                }
            });
        }
    }

    fn ask_editors(&mut self) {
        let Some(ext) = self.path().map(|p| editors::ext(p)) else {
            return;
        };
        if self.editing.asking.insert(ext.clone()) {
            self.work("ariadne-editors", move || {
                let f = editors::find(&ext);
                Some(Reply::Editors(vec![(ext, f)]))
            });
        }
    }

    pub(super) fn editors_found(&mut self, v: Vec<(String, Found)>) {
        for (ext, f) in v {
            self.editing.asking.remove(&ext);
            self.editing.found.insert(ext, f);
        }
        self.show_editor();
        self.show_options();
        let ready = self
            .path()
            .is_some_and(|p| self.editing.found.contains_key(&editors::ext(p)));
        // 等的时候换了文件，就不算了。
        if ready && self.editing.waiting.take().as_ref() == self.path() {
            self.edit();
        }
    }

    /// 这个文件会交给谁：用户指定过的，不然是找到的第一个编辑软件。
    fn editor(&self) -> Option<Program> {
        let ext = editors::ext(self.path()?);
        let set = settings::now();
        let found = self.editing.found.get(&ext);
        let own = editors::chosen(&set, &ext).map(|own| {
            // 商店里的程序更新以后换了地方，用现在的。
            let now = found.and_then(|f| f.all.iter().find(|p| editors::same(p, own)));
            now.unwrap_or(own).clone()
        });
        own.or_else(|| found?.best().cloned())
    }

    /// 按钮上的提示、菜单里的程序。
    pub(super) fn show_editor(&mut self) {
        let ui = self.ui();
        let e = ui.global::<Edit>();
        let Some(ext) = self.path().map(|p| editors::ext(p)) else {
            return;
        };
        let now = self.editor();
        let found = self.editing.found.get(&ext);
        let mut all = found.map(|f| f.all.clone()).unwrap_or_default();
        let mut sure = found.map_or(0, |f| f.sure);
        if let Some(p) = now.as_ref().filter(|p| !all.contains(p)) {
            all.insert(0, p.clone());
            sure += 1;
        }
        let at = now.as_ref().and_then(|p| all.iter().position(|o| o == p));
        e.set_name(now.map(|p| p.name).unwrap_or_default().into());
        e.set_kind(ext.to_uppercase().into());
        if self.editing.listed != all {
            let names = all.iter().map(|p| p.name.as_str().into());
            e.set_names(ModelRc::new(VecModel::from_iter(names)));
            self.editing.listed = all;
        }
        e.set_sure(sure as i32);
        e.set_at(at.map_or(-1, |i| i as i32));
        // 跟着文本文件走的代码，要改去改文本文件的。
        e.set_own(settings::now().editors.contains_key(&ext));
    }

    // --- 交出去 ---

    /// 按了“编辑”：知道用什么就直接打开，不知道就让用户挑。
    pub(super) fn edit(&mut self) {
        let Some(path) = self.path().cloned() else {
            return self.toast(t!("请先打开文件"));
        };
        if !path.is_file() {
            return self.toast(t!("文件不存在或已被移动"));
        }
        match self.editor() {
            Some(p) => self.hand_over(p),
            None if self.editing.found.contains_key(&editors::ext(&path)) => {
                self.leave_full();
                self.ui().invoke_edit_menu();
            }
            None => {
                self.editing.waiting = Some(path);
                self.ask_editors();
            }
        }
    }

    /// 菜单里挑了一个：用它打开，以后这种格式都用它。
    pub fn pick_editor(&mut self, i: i32) {
        let p = usize::try_from(i)
            .ok()
            .and_then(|i| self.editing.listed.get(i));
        if let Some(p) = p.cloned() {
            self.choose_editor(p);
        }
    }

    fn choose_editor(&mut self, p: Program) {
        let Some(ext) = self.path().map(|p| editors::ext(p)) else {
            return;
        };
        settings::change(|s| {
            s.editors.insert(ext, p.clone());
        });
        self.options_changed();
        self.show_editor();
        self.hand_over(p);
    }

    /// 不再指定，还是自动选。
    pub fn usual_editor(&mut self) {
        let Some(ext) = self.path().map(|p| editors::ext(p)) else {
            return;
        };
        settings::change(|s| {
            s.editors.remove(&ext);
        });
        self.options_changed();
        self.show_editor();
    }

    /// 自己去找一个程序文件。
    pub fn other_editor(&mut self) {
        self.ask_program(|a, p| a.choose_editor(p));
    }

    pub(super) fn ask_program(&self, then: impl Fn(&mut App, Program) + 'static) {
        let d = rfd::AsyncFileDialog::new()
            .set_title(t!("选择编辑软件"))
            .add_filter(t!("程序"), &["exe"]);
        let visit = self.visit;
        self.ask(d, move |a, p| {
            if a.visit != visit {
                return a.toast(moved_on());
            }
            let path = p.to_string_lossy().into_owned();
            let name = editors::called(&path);
            if name.eq_ignore_ascii_case("ariadne") {
                return a.toast(t!("Ariadne 不提供编辑功能，请选择其他程序"));
            }
            then(a, Program { name, path });
        });
    }

    pub(super) fn leave_full(&mut self) {
        if self.show.is_some() {
            self.leave_show();
        }
        if self.full {
            self.set_full(false);
        }
    }

    fn hand_over(&mut self, p: Program) {
        let Some(path) = self.path().cloned() else {
            return;
        };
        self.leave_full();
        if self.flash_plays() {
            self.play_flash(false);
        }
        if desk::plays(self.desk())
            && let Some(playing) = self.playing.as_mut().filter(|p| p.is_playing())
        {
            playing.toggle(Instant::now());
            self.tick();
        }
        let held = self.item.as_ref().is_none_or(|l| l.held);
        let big = held && std::fs::metadata(&path).is_ok_and(|m| m.len() > LOOSE);
        if self.editing.out.insert(path.clone()) && held && !big {
            self.reload(false);
        }
        let name = p.name.clone();
        self.toast(&tf!("正在使用“{name}”打开…", name));
        self.hide_toast(Duration::from_secs(2));
        if self.silent {
            println!("编辑：{} ← {}", p.path, path.display());
            return;
        }
        self.work("ariadne-edit", move || {
            Some(Reply::Handed(name, big, editors::hand(&p, &path)))
        });
    }

    pub(super) fn handed(&mut self, name: &str, big: bool, r: Result<(), String>) {
        match r {
            Ok(()) if big => {
                self.toast(t!(
                    "文件较大，Ariadne 仍在读取。若需覆盖保存，请先在此处切换到其他文件"
                ));
            }
            Ok(()) => return,
            Err(why) => self.toast(&tf!("无法启动“{name}”：{why}", name, why)),
        }
        self.hide_toast(Duration::from_secs(6));
    }

    // --- 改过以后 ---

    /// 打开 `path` 该怎么读：交出去过的不占着。
    pub(super) fn job(&self, path: PathBuf) -> Job {
        if self.editing.out.contains(&path) {
            Job::Loose(path)
        } else {
            Job::Open(path)
        }
    }

    /// 盯着正看的文件和它所在的文件夹，直到换了文件：存了新的内容就重新读，多了、少了文件就重新列。
    pub(super) fn watch_file(&mut self) {
        let Some(path) = self.path().cloned() else {
            return;
        };
        if self.editing.watching == Some(self.visit) {
            return;
        }
        self.editing.watching = Some(self.visit);
        // 播放列表里的文件哪儿都有，不管它们旁边的。
        let folder = path.parent().filter(|_| !self.queue).map(PathBuf::from);
        let (visit, cancel) = (self.visit, self.visiting.clone());
        let (tx, wake) = (self.tx.clone(), self.waker());
        specular_thread::spawn("ariadne-watch", move || {
            let around = || folder.as_deref().and_then(stamp);
            let mut file = Watched::new(stamp(&path));
            let mut beside = Watched::new(around());
            loop {
                std::thread::sleep(LOOK);
                if cancel.is_cancelled() {
                    return;
                }
                let news = [
                    (file.changed(stamp(&path)), Reply::Changed(visit)),
                    (beside.changed(around()), Reply::Around(visit)),
                ];
                for (_, r) in news.into_iter().filter(|(new, _)| *new) {
                    let _ = tx.send(r);
                    wake();
                }
            }
        });
    }

    pub(super) fn file_changed(&mut self) {
        let given = self.path().is_some_and(|p| self.editing.out.contains(p));
        // 正放着的不打断：可能还在录、还在下载。停下来或者放完了再换。
        let running = self.playing.as_ref().is_some_and(Playing::is_playing);
        if !given && running && desk::plays(self.desk()) {
            let visit = self.visit;
            return self.after(&self.reload_timer, HUSH, move |a| {
                if a.visit == visit {
                    a.file_changed();
                }
            });
        }
        self.editing.failed = 0;
        self.reload(true);
    }

    /// 同一个文件重新读一遍，还停在原来看的地方。
    pub(super) fn reload(&mut self, news: bool) {
        let visit = self.visit;
        if self.loading {
            // 正在打开、正在翻页，等它完了再说。
            return self.after(&self.reload_timer, Duration::from_millis(100), move |a| {
                if a.visit == visit {
                    a.reload(news);
                }
            });
        }
        let Some(path) = self.path().cloned() else {
            return;
        };
        let now = Instant::now();
        self.staying = Some(Stay {
            news,
            turns: self.turns,
            shade: self.shade,
            page: self.item.as_ref().map_or(0, |i| i.page),
            at: self.playing.as_ref().map(|p| (p.time(now), p.is_playing())),
            flash: self.flash.as_ref().map(flash::Flash::going),
        });
        if self.reader.is_some() {
            return self.reflow();
        }
        if desk::plays(self.desk()) {
            self.stop_playing();
        }
        self.start(self.job(path));
    }

    /// 重新读的没读出来：旧的画面留着，过一会儿再试。返回 `false` 是没有旧的可留。
    pub(super) fn reload_failed(&mut self, stay: Stay, why: &str) -> bool {
        self.again = None;
        if self.item.is_none() || desk::plays(self.desk()) {
            return false;
        }
        if !stay.news {
            return true;
        }
        self.editing.failed += 1;
        let n = self.editing.failed;
        if n == PATIENT {
            self.toast(&tf!("文件已更改。{why}", why));
            self.hide_toast(Duration::from_secs(5));
        }
        let visit = self.visit;
        self.after(&self.reload_timer, RETRY * n.min(8), move |a| {
            // 这段时间里又变了的话，盯着的那边会叫。
            if a.visit == visit {
                a.reload(true);
            }
        });
        true
    }

    /// 新的已经摆上来了：回到原来看的地方。
    pub(super) fn settle_in(&mut self, stay: &Stay, table: Option<Grid>) {
        self.editing.failed = 0;
        let ui = self.ui();
        self.turns = stay.turns;
        ui.set_turns(i32::from(stay.turns));
        if let (Some(old), Some(g)) = (table, &mut self.grid) {
            g.take_over(&ui, &old);
        }
        let (page, pages) = self.item.as_ref().map_or((0, 1), |i| (i.page, i.pages));
        if self.reader.is_none() && self.grid.is_none() {
            self.shade = stay.shade;
            let to = stay.page.min(pages.saturating_sub(1));
            if to != page || self.shade.is_some() {
                self.fetch(to, true);
            }
        }
        if stay.news {
            if let (Some(f), Some(own)) = (&mut self.films, self.files.get(self.at)) {
                f.stale(own);
                f.layout(&ui);
            }
            self.toast(t!("已显示更改后的内容"));
        }
    }

    /// 音视频：从原来放到的地方接着，原来停着的还停着。
    pub(super) fn settle_time(&mut self, stay: &Stay) {
        let (Some(p), Some((at, on))) = (&mut self.playing, stay.at) else {
            return;
        };
        let end = p.duration().unwrap_or(at);
        p.start_from(at.min(end));
        if p.is_playing() != on {
            p.toggle(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_counts_once_it_has_settled() {
        let at = |s, n| Some((SystemTime::UNIX_EPOCH + Duration::from_secs(s), n));
        let mut w = Watched::new(at(1, 10));
        let mut seen = |now| w.changed(now);
        assert!(!seen(at(1, 10)));
        // 正在写。
        assert!(!seen(at(2, 0)));
        assert!(!seen(at(2, 5)));
        assert!(seen(at(2, 5)));
        assert!(!seen(at(2, 5)));
        // 先删掉，再存一个新的。
        assert!(!seen(None));
        assert!(!seen(None));
        assert!(!seen(at(3, 7)));
        assert!(seen(at(3, 7)));
    }
}
