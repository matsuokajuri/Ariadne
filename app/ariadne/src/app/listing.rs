//! 在后台列文件夹、读播放列表。网络盘、刚醒过来的硬盘、几万个文件的文件夹都要等一阵子，
//! 不能让界面跟着等：先把要看的那个文件打开，它旁边有哪些，列完了再补上。

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::disc;
use crate::files::Folder;
use crate::hls;
use crate::tracks::Named;

/// 界面最多等这么久。平常的文件夹早就列完了，一打开就知道有几个文件，不会先空着再补。
pub(super) const WAIT: Duration = Duration::from_millis(40);

/// 后台说的。
enum Step {
    /// 要打开的是 .cue，它写的这个音乐文件找不到；接着当文字打开它。
    Lost(String),
    /// 要打开的就是一个文件；它旁边还有哪些，接着说。
    File,
    Beside(Folder),
    /// 要打开的是文件夹。
    Dir(Folder),
    /// 要打开的是播放列表；读不出来就是 `None`。
    List(Option<Playlist>),
    /// 一次打开好几个。
    Many(Many),
}

struct Many {
    /// 能打开的。
    all: Vec<PathBuf>,
    /// 跳过了几个。
    skipped: usize,
    /// 里面的几个已经打开了，这次又多了几个。
    joined: bool,
}

/// 正在列的这一次。打开了别的就换掉，旧的结果没有人再收。
pub(super) struct Listing {
    rx: mpsc::Receiver<Step>,
    /// 要打开的。
    path: PathBuf,
    /// 已经在看了，等的只是它旁边的文件。
    seen: bool,
    /// 一起拖进来的字幕和歌词，还没有找到各自的文件。
    extras: Vec<PathBuf>,
    /// 列着的时候又变了，列完再列一遍。
    again: bool,
    /// 打开的 .cue 所指的音乐文件，没有找到。
    lost: Option<String>,
}

/// 检查用：装作列得很慢，毫秒。
#[cfg(feature = "script")]
fn drag(name: &str) {
    let ms = std::env::var(name).ok().and_then(|v| v.parse().ok());
    std::thread::sleep(Duration::from_millis(ms.unwrap_or(0)));
}

fn list(path: &Path, own: Option<&Path>) -> Folder {
    #[cfg(feature = "script")]
    drag("ARIADNE_SLOW_FOLDER");
    Folder::read(path, own)
}

fn around(path: &Path) -> Folder {
    if disc::is_inside(path) {
        return Folder::alone(path);
    }
    list(path.parent().unwrap_or(path), Some(path))
}

/// 一起拖进来的好几个：文件夹和播放列表换成里面的文件，排在单个的后面。
fn gather(mains: Vec<PathBuf>) -> (Vec<PathBuf>, usize) {
    let mut skipped = 0;
    let (groups, loose): (Vec<PathBuf>, Vec<PathBuf>) = mains
        .into_iter()
        .partition(|p| p.is_dir() || cue::is(p) || specular_playlist::Kind::of_path(p).is_some());
    let (fit, unfit): (Vec<_>, Vec<_>) = loose
        .into_iter()
        .partition(|p| files::is_media(p) || files::is_text(p));
    skipped += unfit.len();
    let mut all = files::arrange(fit);
    for p in groups {
        let inside = match p.is_dir() {
            true if disc::is_folder(&p) => vec![p],
            true => list(&p, None).shown().cloned().collect(),
            false if disc::of_cue(&p).is_some() => vec![p],
            false if cue::is(&p) => cue::opened(&p).map_or_else(Vec::new, |o| o.found),
            false if hls::is(&p) => vec![p],
            false => playlist(&p).map_or_else(Vec::new, |l| l.found),
        };
        skipped += usize::from(inside.is_empty());
        all.extend(inside);
    }
    let mut seen = std::collections::HashSet::new();
    all.retain(|p| seen.insert(p.clone()));
    (all, skipped)
}

impl App {
    /// 打开一个文件、文件夹或者播放列表。
    pub fn open(&mut self, path: &Path) {
        self.open_with(path, Vec::new());
    }

    /// `extras`：一起拖进来的字幕和歌词。
    pub(super) fn open_with(&mut self, path: &Path, extras: Vec<PathBuf>) {
        self.close_options();
        self.drop_extras();
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let own = path.clone();
        self.look(path, false, extras, WAIT, move |say| {
            if disc::is_folder(&own) || disc::is_index(&own) {
                say(Step::File);
                say(Step::Beside(around(&own)));
            } else if own.is_dir() {
                say(Step::Dir(list(&own, None)));
            } else if specular_playlist::Kind::of_path(&own).is_some() && !hls::is(&own) {
                say(Step::List(playlist(&own)));
            } else {
                let o = cue::is(&own).then(|| cue::opened(&own)).flatten();
                if let Some(o) = o.as_ref().filter(|o| !o.found.is_empty()) {
                    return say(Step::List(Some(Playlist {
                        all: o.found.len() + o.lost.len(),
                        online: 0,
                        lost: o.lost.len(),
                        found: o.found.clone(),
                        titles: Titles::new(),
                    })));
                }
                // 视频光盘的映像，不是音乐。
                let film = disc::of_cue(&own).is_some();
                if let Some(n) = o.and_then(|o| o.lost.into_iter().next()).filter(|_| !film) {
                    say(Step::Lost(n));
                }
                say(Step::File);
                say(Step::Beside(around(&own)));
            }
        });
    }

    /// 一次打开好几个：像播放列表那样只在它们中间换。`joined`：里面的几个已经打开了。
    pub(super) fn open_many(&mut self, mains: Vec<PathBuf>, extras: Vec<PathBuf>, joined: bool) {
        self.close_options();
        self.drop_extras();
        // 没有一个能打开的，说出第一个为什么不行。
        let first = mains[0].clone();
        self.look(first, false, extras, WAIT, move |say| {
            let (all, skipped) = gather(mains);
            say(Step::Many(Many {
                all,
                skipped,
                joined,
            }));
        });
    }

    /// 文件夹里的顺序改了，或者多了、少了文件；正看着的还是这个。最多等 `wait` 这么久，
    /// 列完了再换上。
    pub(super) fn relist(&mut self, wait: Duration) {
        // 正要打开别的：那边要紧，打开了再说。
        if let Some(l) = &mut self.listing {
            l.again = true;
            return;
        }
        let Some(own) = self.path().cloned().filter(|_| !self.queue) else {
            return;
        };
        self.look(own.clone(), true, Vec::new(), wait, move |say| {
            say(Step::Beside(around(&own)));
        });
    }

    /// 在后台做 `f`，`wait` 以内做得完就等它，慢就先不等。
    fn look(
        &mut self,
        path: PathBuf,
        seen: bool,
        extras: Vec<PathBuf>,
        wait: Duration,
        f: impl FnOnce(&dyn Fn(Step)) + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let wake = self.waker();
        specular_thread::spawn("ariadne-list", move || {
            #[cfg(feature = "script")]
            drag("ARIADNE_SLOW_DRIVE");
            let say = |s| {
                let _ = tx.send(s);
                wake();
            };
            // 中途出错也要叫一声，不然界面一直等着。
            let _ = catch_unwind(AssertUnwindSafe(|| f(&say)));
            drop(tx);
            wake();
        });
        self.listing = Some(Listing {
            rx,
            path,
            seen,
            extras,
            again: false,
            lost: None,
        });
        let end = Instant::now() + wait;
        let mut file = false;
        while let Some(l) = &self.listing {
            match l
                .rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(Step::File) => file = true,
                Ok(s @ Step::Lost(_)) => self.looked(s),
                Ok(s) => return self.looked(s),
                Err(_) => break,
            }
        }
        if file {
            self.looked(Step::File);
        } else if !seen {
            // 还不知道是什么。原来看着的先留着，也许这个打不开。
            self.toast(t!("正在打开…"));
            self.hide_toast(Duration::from_secs(600));
        }
    }

    /// 后台又说了什么。
    pub(super) fn take_listing(&mut self) {
        while let Some(l) = &self.listing {
            match l.rx.try_recv() {
                Ok(s) => self.looked(s),
                Err(mpsc::TryRecvError::Empty) => return,
                // 列的时候出错了，至少把文件本身打开。
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.looked(Step::File);
                    self.listing = None;
                    self.show_place();
                }
            }
        }
    }

    fn looked(&mut self, s: Step) {
        // 一个文件：不等旁边的，先打开它。
        if matches!(s, Step::File) {
            let Some(l) = self.listing.as_mut().filter(|l| !l.seen) else {
                return;
            };
            l.seen = true;
            let (path, extras) = (l.path.clone(), std::mem::take(&mut l.extras));
            let lost = l.lost.take();
            self.open_among(vec![path], 0);
            self.tell_lost(lost);
            return self.bring(extras, false);
        }
        if let Step::Lost(name) = s {
            if let Some(l) = &mut self.listing {
                l.lost = Some(name);
            }
            return;
        }
        let Some(l) = self.listing.take() else { return };
        if !l.seen {
            self.hide_toast(Duration::ZERO);
        }
        if l.again {
            self.after(&self.relist_timer, Duration::ZERO, |a| a.relist(WAIT));
        }
        let mut many = false;
        match s {
            Step::File | Step::Lost(_) => {}
            Step::Beside(all) if l.seen => self.placed(&all),
            Step::Beside(all) => {
                let (v, at) = all.beside(&l.path);
                self.open_among(v, at);
                self.tell_lost(l.lost);
            }
            // 打开文件夹：从第一个文件开始。
            Step::Dir(all) => match all.shown().next() {
                Some(first) => {
                    let (v, at) = all.beside(first);
                    self.open_among(v, at);
                }
                None => {
                    self.toast(t!("此文件夹中没有支持的文件"));
                    // 还看着原来的；它旁边的可能刚才没列完。
                    self.after(&self.relist_timer, Duration::ZERO, |a| a.relist(WAIT));
                }
            },
            Step::List(list) => self.open_list(&l.path, list),
            Step::Many(m) if m.all.is_empty() => {
                return self.open_with(&l.path, l.extras);
            }
            Step::Many(m) => {
                if !self.open_all(m, l.extras.is_empty()) {
                    return;
                }
                many = true;
            }
        }
        self.bring(l.extras, many);
    }

    fn tell_lost(&mut self, name: Option<String>) {
        if let Some(name) = name {
            self.toast(&tf!("找不到 CUE 文件所指的音频文件：{name}", name));
            self.hide_toast(Duration::from_secs(6));
        }
    }

    /// 打开文件夹里的一个；`v` 是能换着看的。
    fn open_among(&mut self, v: Vec<PathBuf>, at: usize) {
        self.queue = false;
        self.cue = None;
        self.titles = Arc::default();
        self.drops.began = v.get(at).cloned();
        self.files = v;
        self.tracks.clear();
        self.at = at;
        self.load(false);
    }

    /// 文件已经在看了，它旁边有哪些才列完，或者重新排过。
    fn placed(&mut self, all: &Folder) {
        let Some(own) = self.path().cloned().filter(|_| !self.queue) else {
            return;
        };
        if !all.has(&own) {
            // 列着的时候又换了一个。
            return self.relist(WAIT);
        }
        (self.files, self.at) = all.beside(&own);
        self.gone = (!all.real).then_some(own);
        self.regrouped();
    }

    /// 正看着的没变，和它一起的变了。
    fn regrouped(&mut self) {
        let session = self.item.as_ref().map(|i| Arc::clone(&i.session));
        if let Some(s) = session {
            self.join_series(&*s);
        }
        self.show_place();
        // 曲目和胶片条记的是第几个，得跟着换。
        if self.ui().get_song_list() {
            self.show_list(true);
        }
        if !self.loading {
            self.show_films();
        }
        if self.desk() == Desk::Picture && self.show.is_some() {
            let deck = self.deck();
            if let Some(s) = &mut self.show {
                s.deck = deck;
            }
        }
        self.recount_controls();
    }

    /// 换了文件：原来要打开的不等了。只是在列旁边的文件，就接着列。
    pub(super) fn stop_looking(&mut self) {
        if self.listing.as_ref().is_some_and(|l| !l.seen) {
            self.listing = None;
        }
    }

    /// 换了别的文件：已经不在文件夹里的那个不再列着。
    pub(super) fn forget_gone(&mut self) {
        let Some(own) = self.path().cloned() else {
            return;
        };
        let Some(gone) = self.gone.take().filter(|_| !self.queue) else {
            return;
        };
        if gone == own {
            self.gone = Some(gone);
            return;
        }
        self.files.retain(|p| *p != gone);
        self.at = self.files.iter().position(|p| *p == own).unwrap_or(0);
    }

    /// 还没打开，不知道是什么。
    #[cfg(feature = "script")]
    pub(super) fn looking(&self) -> bool {
        self.listing.as_ref().is_some_and(|l| !l.seen)
    }

    /// 播放列表：里面的文件按它的顺序放。不联网，所以网络地址跳过。
    fn open_list(&mut self, path: &Path, list: Option<Playlist>) {
        let refuse = |a: &mut App, why: &str| {
            a.depart();
            a.queue = false;
            a.gone = None;
            a.files = vec![path.to_path_buf()];
            a.at = 0;
            a.ui().set_name(files::called(path).into());
            a.show_place();
            a.fail(why);
        };
        let Some(Playlist {
            all,
            online,
            lost,
            found,
            titles,
        }) = list
        else {
            return refuse(self, t!("无法读取此播放列表"));
        };
        if found.is_empty() {
            return refuse(
                self,
                match (all, online) {
                    (0, _) => t!("播放列表为空"),
                    (_, 0) => t!("播放列表中的文件均不存在"),
                    _ => t!("播放列表仅包含网络地址，Ariadne 只支持本地文件"),
                },
            );
        }
        self.open_queue(found, cue::is(path).then(|| path.to_path_buf()), titles);
        let mut skipped = Vec::new();
        if lost > 0 {
            skipped.push(tf!("{n} 个不存在的文件", n = lost));
        }
        if online > 0 {
            skipped.push(tf!("{n} 个网络地址", n = online));
        }
        if !skipped.is_empty() {
            self.toast(&tf!("已跳过 {what}", what = ariadne_lang::list(&skipped)));
            self.hide_toast(Duration::from_secs(4));
        }
    }

    /// 一起打开的好几个；`bare`：没有带着字幕和歌词。返回 `false` 是没有理会。
    fn open_all(&mut self, m: Many, bare: bool) -> bool {
        let Many {
            all,
            skipped,
            joined,
        } = m;
        let n = all.len();
        let own = self.path().cloned().filter(|_| joined);
        // 前几个打开之后，用户又换了别的。
        let moved = own.is_some() && own != self.drops.began;
        let here = all.iter().position(|p| Some(p) == own.as_ref());
        match here {
            Some(at) if moved || (at == 0 && bare) => {
                self.queue = true;
                self.gone = None;
                self.files = all;
                self.tracks.clear();
                self.at = at;
                self.regrouped();
            }
            None if moved => return false,
            _ => self.open_queue(all, None, Titles::new()),
        }
        let opened = tf!("已打开 {n} 个文件", n);
        self.toast(&match skipped {
            0 => opened,
            _ => {
                let skipped = tf!("{n} 个不支持的文件", n = skipped);
                let skipped = tf!("已跳过 {what}", what = skipped);
                ariadne_lang::row(&[&opened, &skipped], " · ")
            }
        });
        self.hide_toast(Duration::from_secs(4));
        true
    }

    /// 只在这几个文件里换，从第一个开始。`cue`：它们是这个 .cue 所指的；`titles`：播放列表里写的名字。
    fn open_queue(&mut self, list: Vec<PathBuf>, cue: Option<PathBuf>, titles: Titles) {
        self.queue = true;
        self.cue = cue;
        self.titles = Arc::new(titles);
        self.drops.began = list.first().cloned();
        self.files = list;
        self.tracks.clear();
        self.at = 0;
        self.load(false);
    }
}

/// 播放列表里的文件；`all` 条里有 `online` 条是网络地址，`lost` 个文件已经不在了。
#[derive(Default)]
struct Playlist {
    all: usize,
    online: usize,
    lost: usize,
    found: Vec<PathBuf>,
    titles: Titles,
}

/// 播放列表给文件起的名字，文件自己的标签里没有才用。
pub(super) type Titles = HashMap<PathBuf, Named>;

/// 列表里还可以套着列表，最多往里看这么多层。
const DEEPEST: usize = 8;
/// 一共最多这么多个文件。
const MOST: usize = 100_000;

fn playlist(path: &Path) -> Option<Playlist> {
    #[cfg(feature = "script")]
    drag("ARIADNE_SLOW_FOLDER");
    let mut out = Playlist::default();
    let mut within = Vec::new();
    unroll(path, &mut within, &mut out).then_some(out)
}

/// 把列表 `path` 里的都加进来。`within`：它套在哪些列表里面。读不出来返回 `false`。
fn unroll(path: &Path, within: &mut Vec<PathBuf>, out: &mut Playlist) -> bool {
    let Some(kind) = specular_playlist::Kind::of_path(path) else {
        return false;
    };
    let text = std::fs::read(path).ok().and_then(ariadne_read::text_of);
    let list = text
        .zip(path.parent())
        .and_then(|(text, base)| specular_playlist::read(text.as_bytes(), kind, base).ok());
    let Some(list) = list else {
        return false;
    };
    within.push(path.to_path_buf());
    for e in list.entries {
        if out.all >= MOST {
            break;
        }
        let Some(p) = e.location.path() else {
            out.all += 1;
            out.online += 1;
            continue;
        };
        let real = [Some(p.to_path_buf()), specular_playlist::unescaped(p)];
        let Some(p) = real.into_iter().flatten().find(|p| p.is_file()) else {
            out.all += 1;
            out.lost += 1;
            continue;
        };
        if specular_playlist::Kind::of_path(&p).is_some() && !hls::is(&p) {
            // 套着自己的，已经在里面了。
            if within.contains(&p) {
                continue;
            }
            if within.len() < DEEPEST && unroll(&p, within, out) {
                continue;
            }
        }
        out.all += 1;
        if let Some(t) = e.title.filter(|t| !t.trim().is_empty()) {
            out.titles.entry(p.clone()).or_insert_with(|| titled(&t));
        }
        out.found.push(p);
    }
    within.pop();
    true
}

/// 播放列表里习惯写成“歌手 - 歌名”。
fn titled(t: &str) -> Named {
    let (artist, title) = t.split_once(" - ").unwrap_or(("", t));
    let (artist, title) = (artist.trim(), title.trim());
    match artist.is_empty() || title.is_empty() {
        true => Named {
            title: t.trim().to_owned(),
            ..Named::default()
        },
        false => Named {
            title: title.to_owned(),
            artist: artist.to_owned(),
            ..Named::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlists_within_playlists() {
        let dir = std::env::temp_dir().join(format!("ariadne-lists-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("里")).unwrap();
        let put = |n: &str, s: &str| std::fs::write(dir.join(n), s).unwrap();
        for n in ["甲.mp3", "乙 1.mp3", "里/丙.mp3"] {
            put(n, "x");
        }
        put(
            "外.m3u8",
            "#EXTM3U\n#EXTINF:5,歌手 - 甲标题\n甲.mp3\n%E4%B9%99%201.mp3\n里/内.m3u8\n没有.mp3\nhttps://h.example/a.mp3\n",
        );
        put("里/内.m3u8", "#EXTINF:3,丙标题\n丙.mp3\n../外.m3u8\n");
        let l = playlist(&dir.join("外.m3u8")).unwrap();
        assert_eq!((l.all, l.online, l.lost), (5, 1, 1));
        let found: Vec<_> = l.found.iter().map(|p| crate::files::name(p)).collect();
        assert_eq!(found, ["甲.mp3", "乙 1.mp3", "丙.mp3"]);
        let named = |i: usize| l.titles.get(&l.found[i]).cloned().unwrap_or_default();
        assert_eq!(
            (named(0).title, named(0).artist),
            ("甲标题".into(), "歌手".into())
        );
        assert_eq!(named(1), Named::default());
        assert_eq!(named(2).title, "丙标题");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
