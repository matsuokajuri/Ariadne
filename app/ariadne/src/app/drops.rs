//! 拖进来的文件：一次可能有好几个，还可能带着字幕和歌词。

use super::*;

/// 系统把一起拖进来的文件一个个说，隔这么久没有下一个就是齐了。
const GATHER: Duration = Duration::from_millis(60);

#[derive(Default)]
pub(super) struct Drops {
    /// 这一次拖进来的，还没收齐。
    fresh: Vec<PathBuf>,
    timer: Timer,
    /// 一起拖进来的字幕和歌词，各配哪个视频、哪首歌；那个文件打开了才加得上。
    brought: Vec<(PathBuf, PathBuf)>,
}

fn is_extra(p: &Path) -> bool {
    subs::is_subtitle(p) || files::is_lyrics(p)
}

/// 字幕配视频，歌词配歌。
fn goes_with(extra: &Path, main: &Path) -> bool {
    match files::is_lyrics(extra) {
        true => files::is_sound(main) && !files::is_midi(main),
        false => files::is_video(main),
    }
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
    let named = fits.into_iter().filter(|m| {
        let rest = own.strip_prefix(&stem(m));
        rest.is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_digit()))
    });
    named.max_by_key(|m| stem(m).len())
}

impl App {
    /// 拖进来一个文件。先记下，等这一次的都到齐。
    pub fn dropped(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.drops.fresh.push(path);
        self.after(&self.drops.timer, GATHER, App::take_drops);
    }

    /// 都处理完了。
    #[cfg(feature = "script")]
    pub(super) fn drops_done(&self) -> bool {
        self.drops.fresh.is_empty()
    }

    fn take_drops(&mut self) {
        let mut all = std::mem::take(&mut self.drops.fresh);
        all.sort_by(|a, b| files::natural(&files::name(a), &files::name(b)));
        all.dedup();
        let (extras, mains): (Vec<_>, Vec<_>) = all.into_iter().partition(|p| is_extra(p));
        match &mains[..] {
            [] => return extras.iter().for_each(|p| self.add_extra(p)),
            [one] => self.open(one),
            _ => self.open_many(&mains),
        }
        self.bring(extras, mains.len() > 1);
    }

    /// 只拖了字幕或歌词：加给正在放的。
    fn add_extra(&mut self, path: &Path) {
        if files::is_lyrics(path) && self.song().is_some_and(|s| s.roll.is_none()) {
            self.add_lyrics(path);
        } else if !subs::is_subtitle(path) {
            self.open(path);
        } else if self.subs.is_some() {
            self.add_sub(path);
        } else {
            self.toast(t!("请先打开视频，再拖入字幕文件"));
        }
    }

    /// 一次打开好几个：像播放列表那样只在它们中间换。文件夹和播放列表换成里面的文件。
    fn open_many(&mut self, mains: &[PathBuf]) {
        let mut list = Vec::new();
        let mut skipped = 0;
        let (loose, groups): (Vec<PathBuf>, Vec<PathBuf>) = mains
            .iter()
            .cloned()
            .partition(|p| !p.is_dir() && specular_playlist::Kind::of_path(p).is_none());
        for p in loose {
            if files::is_media(&p) || files::is_text(&p) {
                list.push(p);
            } else {
                skipped += 1;
            }
        }
        files::arrange(&mut list);
        for p in groups {
            let inside = match p.is_dir() {
                true => files::inside(&p),
                false => playlist(&p).map_or_else(Vec::new, |l| l.found),
            };
            skipped += usize::from(inside.is_empty());
            list.extend(inside);
        }
        let mut seen = std::collections::HashSet::new();
        list.retain(|p| seen.insert(p.clone()));
        if list.is_empty() {
            // 没有一个能打开的，说出第一个为什么不行。
            return self.open(&mains[0]);
        }
        self.close_options();
        let n = list.len();
        self.open_queue(list);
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
    }

    /// 给一起拖进来的字幕和歌词找到各自的文件；没找到的说一声。
    fn bring(&mut self, extras: Vec<PathBuf>, many: bool) {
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
            if files::is_lyrics(e) {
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
