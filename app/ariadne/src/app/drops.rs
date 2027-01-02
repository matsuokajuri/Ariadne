//! 一次打开的好几个文件：拖进来的、在资源管理器里选中一起打开的，还可能带着字幕和歌词。

use super::*;

/// 系统把一起拖进来的文件一个个说，隔这么久没有下一个就是齐了；一起启动的程序交过来的也是。
const GATHER: Duration = Duration::from_millis(60);

#[derive(Default)]
pub(super) struct Drops {
    /// 这一次拖进来的，还没收齐。
    fresh: Vec<PathBuf>,
    /// 是别的程序交过来的，不是拖进来的。
    handed: bool,
    /// 和它们一起的，前面已经打开了。
    before: Vec<PathBuf>,
    timer: Timer,
    /// 打开时从哪个文件开始的；正看着的不是它，就是用户又换了别的。
    pub(super) began: Option<PathBuf>,
    /// 一起拖进来的字幕和歌词，各配哪个视频、哪首歌；那个文件打开了才加得上。
    brought: Vec<(PathBuf, PathBuf)>,
}

fn is_extra(p: &Path) -> bool {
    subs::is_subtitle(p) || lyrics::is(p)
}

/// 字幕配视频，歌词配歌；有几种格式两边都用。
fn goes_with(extra: &Path, main: &Path) -> bool {
    lyrics::is(extra) && files::is_sound(main) && !files::is_midi(main)
        || subs::is_subtitle(extra) && files::is_video(main)
}

/// `extra` 配 `mains` 里的哪一个：只有一个能配的就是它；有好几个，看谁的名字是它的开头，
/// 都是的话取最长的（“第1集”和“第1集 导演版”）。后面紧跟数字的不算（“E1”和“E10”）。
fn partner<'a>(extra: &Path, mains: &'a [PathBuf]) -> Option<&'a PathBuf> {
    let stem = |p: &Path| {
        let s = p.file_stem().unwrap_or_default();
        s.to_string_lossy().to_lowercase()
    };
    let fits: Vec<&PathBuf> = mains.iter().filter(|m| goes_with(extra, m)).collect();
    if let [one] = fits[..] {
        return Some(one);
    }
    let own = stem(extra);
    let named = fits.iter().copied().filter(|m| {
        let rest = own.strip_prefix(&stem(m));
        rest.is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_digit()))
    });
    // 名字都对不上：LRC 先给歌，别的先给视频。
    let lrc = extra
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("lrc"));
    let likely = || {
        let first = |m: &&PathBuf| files::is_video(m) != lrc;
        let mut all = fits.iter().copied().filter(first);
        all.next().filter(|_| all.next().is_none())
    };
    named.max_by_key(|m| stem(m).len()).or_else(likely)
}

impl App {
    /// 拖进来一个文件。先记下，等这一次的都到齐。
    pub fn dropped(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.drops.before.clear();
        self.drops.handed = false;
        self.drops.fresh.push(path);
        self.after(&self.drops.timer, GATHER, App::take_drops);
    }

    /// 启动时要打开的。
    pub fn begin(&mut self, files: Vec<PathBuf>) {
        let files = files
            .into_iter()
            .map(|p| std::path::absolute(&p).unwrap_or(p));
        self.drops.fresh = files.collect();
        self.drops.handed = true;
        if crate::anew::again() {
            self.toast(t!("显卡驱动程序已重置，已重新打开窗口"));
        }
        // 窗口还没画出来的时候，一起启动的多半都已经交过来了。
        for h in crate::gate::handed() {
            self.drops.fresh.extend(h.files);
        }
        if !self.drops.fresh.is_empty() {
            self.take_drops();
        }
    }

    /// 后启动的程序交过来的。
    pub(super) fn take_handed(&mut self) {
        for h in crate::gate::handed() {
            if !h.more {
                self.drops.fresh.clear();
                self.drops.before.clear();
            }
            self.drops.handed = true;
            self.drops.fresh.extend(h.files);
            self.after(&self.drops.timer, GATHER, App::take_drops);
        }
    }

    /// 都处理完了。
    #[cfg(feature = "script")]
    pub(super) fn drops_done(&self) -> bool {
        self.drops.fresh.is_empty()
    }

    fn take_drops(&mut self) {
        let all = std::mem::take(&mut self.drops.fresh);
        // 给的是快捷方式，看的是它指着的。
        let mut all: Vec<PathBuf> = all.into_iter().map(crate::shell::target).collect();
        if !self.drops.handed {
            if all.iter().all(|p| is_extra(p)) {
                all.sort_by(|a, b| files::natural(&files::name(a), &files::name(b)));
                return all.iter().for_each(|p| self.add_extra(p));
            }
            return self.open_these(all);
        }
        let mut before = std::mem::take(&mut self.drops.before);
        let joined = !before.is_empty();
        // 重复的不用再开一遍。
        all.retain(|p| !before.contains(p));
        if all.is_empty() {
            self.drops.before = before;
            return;
        }
        before.append(&mut all);
        self.drops.before.clone_from(&before);
        self.open_all_of(before, joined);
    }

    /// 打开这几个，字幕和歌词配给里面的视频和歌。
    pub(super) fn open_these(&mut self, all: Vec<PathBuf>) {
        self.open_all_of(all, false);
    }

    /// `joined`：里面的几个已经打开了，这次又多了几个。
    fn open_all_of(&mut self, mut all: Vec<PathBuf>, joined: bool) {
        all.sort_by(|a, b| files::natural(&files::name(a), &files::name(b)));
        all.dedup();
        let (mut extras, mut mains): (Vec<_>, Vec<_>) = all.into_iter().partition(|p| is_extra(p));
        // 只有字幕，就看字幕本身写了什么。
        if mains.is_empty() {
            mains = std::mem::take(&mut extras);
        }
        match &mains[..] {
            [] => {}
            [one] => self.open_with(one, extras),
            _ => self.open_many(mains, extras, joined),
        }
    }

    /// 只拖了字幕或歌词：加给正在放的。
    fn add_extra(&mut self, path: &Path) {
        if self.song().is_some() && lyrics::is(path) {
            self.add_lyrics(path);
        } else if !subs::is_subtitle(path) {
            self.open(path);
        } else if self.subs.is_some() {
            self.add_sub(path);
        } else {
            self.toast(t!("请先打开视频，再拖入字幕文件"));
        }
    }

    /// 给一起拖进来的字幕和歌词找到各自的文件；没找到的说一声。
    pub(super) fn bring(&mut self, extras: Vec<PathBuf>, many: bool) {
        let here = self.path().cloned();
        let mains = if many {
            self.files.clone()
        } else {
            here.into_iter().collect()
        };
        let mut alone = None;
        for e in extras {
            match partner(&e, &mains) {
                Some(m) => {
                    let m = m.clone();
                    self.drops.brought.push((e, m));
                }
                None => alone = Some(e),
            }
        }
        if let Some(e) = alone {
            self.toast(&tf!(
                "未找到与“{name}”对应的视频或音乐",
                name = files::name(&e)
            ));
            self.hide_toast(Duration::from_secs(4));
        }
    }

    /// 打开了别的，之前一起拖进来的就不再有关系。
    pub(super) fn drop_extras(&mut self) {
        self.drops.brought.clear();
    }

    /// 刚打开的视频或音乐：把和它一起拖进来的字幕、歌词加上。
    pub(super) fn add_brought(&mut self) {
        let Some(path) = self.path().cloned() else {
            return;
        };
        let own = self.drops.brought.iter().filter(|(_, m)| *m == path);
        let own: Vec<PathBuf> = own.map(|(e, _)| e.clone()).collect();
        // 最后加的会选上，所以倒着来，选上的是第一个。
        for e in own.iter().rev() {
            if self.song().is_some() {
                self.add_lyrics(e);
            } else {
                self.add_sub(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitles_find_their_film() {
        let list = |v: &[&str]| v.iter().map(PathBuf::from).collect::<Vec<_>>();
        let find = |e: &str, v: &[&str]| {
            partner(Path::new(e), &list(v)).map(|p| p.to_string_lossy().into_owned())
        };
        // 只有一个视频，名字不一样也是它的；图片和歌不算。
        let one = ["封面.jpg", "a.mkv", "b.mp3"];
        assert_eq!(find("字幕.srt", &one).as_deref(), Some("a.mkv"));
        assert_eq!(find("字幕.lrc", &one).as_deref(), Some("b.mp3"));
        assert_eq!(find("b.srt", &one).as_deref(), Some("b.mp3"));
        assert_eq!(find("词.srt", &["b.mp3"]).as_deref(), Some("b.mp3"));
        let two = ["第1集.mkv", "第1集 导演版.mkv", "第2集.MKV"];
        assert_eq!(find("第2集.chs.ass", &two).as_deref(), Some("第2集.MKV"));
        assert_eq!(find("第1集.srt", &two).as_deref(), Some("第1集.mkv"));
        assert_eq!(
            find("第1集 导演版.srt", &two).as_deref(),
            Some("第1集 导演版.mkv")
        );
        assert_eq!(find("第3集.srt", &two), None);
        let short = ["剧 E1.mkv", "剧 E2.mkv"];
        assert_eq!(find("剧 E10.srt", &short), None);
        assert_eq!(find("剧 E1.en.srt", &short).as_deref(), Some("剧 E1.mkv"));
        assert_eq!(find("a.srt", &["a.jpg", "a.mid"]), None);
    }
}
