//! 曲目的名字：音乐页的标题和旁边的曲目列表都从这里取。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use specular_core::{CancelToken, Source};
use specular_video::sound_tags::{self, Tags};

use crate::cue;
use crate::disc;
use crate::files;
use crate::text::Tongue;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Named {
    pub title: String,
    pub artist: String,
    pub album: String,
}

impl Named {
    /// 没有标签时用文件名。
    pub fn of_file(path: &Path) -> Named {
        Named {
            title: match path.file_stem() {
                Some(s) if disc::name(path).is_none() && !path.is_dir() => {
                    s.to_string_lossy().into_owned()
                }
                _ => files::called(path),
            },
            ..Named::default()
        }
    }

    pub fn of(path: &Path, tags: &Tags) -> Named {
        let mut n = Named::of_file(path);
        // MIDI 的“标题”多半是第一条音轨的名字（Piano、Track 1），不如文件名好认。
        if files::is_midi(path) {
            return n;
        }
        let own = ["title", "artist", "album-artist", "album"];
        let tongue = Tongue::of(own.iter().filter_map(|k| tags.get(k)));
        let get = |k| {
            let v = tags.get(k).map(|v| tongue.read(v));
            v.filter(|v| !v.trim().is_empty())
        };
        if let Some(t) = get("title") {
            n.title = t;
        }
        n.artist = get("artist")
            .or_else(|| get("album-artist"))
            .unwrap_or_default();
        n.album = get("album").unwrap_or_default();
        n
    }
}

/// 在后台逐个读标签，从 `from` 开始往后再绕回来，攒一小批就交一次。
/// `cue`：这些是跟着它打开的，没有标签的照它写的叫；`titles`：播放列表里写的名字。
pub fn read(
    paths: Vec<PathBuf>,
    from: usize,
    cue: Option<PathBuf>,
    titles: Arc<HashMap<PathBuf, Named>>,
    cancel: CancelToken,
    send: impl Fn(Vec<(usize, Named)>) + Send + 'static,
) {
    let r = specular_thread::builder("ariadne-tags").spawn(move || {
        let written = cue.map(|c| cue::names(&c, &paths));
        let mut written = written.unwrap_or_default();
        let mut batch = Vec::new();
        let mut last = Instant::now();
        for k in 0..paths.len() {
            if cancel.is_cancelled() {
                return;
            }
            let i = (from + k) % paths.len();
            let path = &paths[i];
            // 还在网盘上的，为了一个歌名就要整首下载。
            if files::is_midi(path) || crate::shell::is_away(path) {
                continue;
            }
            // 损坏的文件最多是没有歌名，不能带倒整个列表。
            let named = std::panic::catch_unwind(|| {
                let s = Source::open(path).ok()?;
                Some(Named::of(path, &sound_tags::read(s.bytes())))
            });
            if let Ok(Some(n)) = named {
                let bare = n == Named::of_file(path);
                let other = written.get_mut(i).and_then(Option::take);
                let other = other.or_else(|| titles.get(path).cloned());
                batch.push((i, other.filter(|_| bare).unwrap_or(n)));
            }
            if last.elapsed() > Duration::from_millis(80) && !batch.is_empty() {
                send(std::mem::take(&mut batch));
                last = Instant::now();
            }
        }
        if !batch.is_empty() {
            send(batch);
        }
    });
    if let Err(e) = r {
        eprintln!("无法启动后台线程：{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_the_file_name() {
        let n = Named::of(Path::new("x/03. 夜曲.mp3"), &Tags::default());
        assert_eq!(n.title, "03. 夜曲");
        assert!(n.artist.is_empty() && n.album.is_empty());
    }

    #[test]
    fn midi_keeps_its_file_name() {
        let mut tags = Tags::default();
        tags.fields.push(("title", "Track 1".into()));
        assert_eq!(Named::of(Path::new("x/canon.mid"), &tags).title, "canon");
        assert_eq!(Named::of(Path::new("x/canon.mp3"), &tags).title, "Track 1");
    }
}
