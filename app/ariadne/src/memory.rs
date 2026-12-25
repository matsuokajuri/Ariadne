//! 关掉以后还记得的事：每个文件放到哪儿、选了哪条字幕和音轨、音量。
//! 规则取自 Specular 的 `app/specular/src/app/player/resume.rs`（MIT）：文件用路径、大小和
//! 修改时间认，内容换过就从头开始；太短的、刚开头的、快放完的不记。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 短于这个长度的从头放：视频三分钟；歌要长得像有声书、播客才记。
const VIDEO: Duration = Duration::from_secs(3 * 60);
const SOUND: Duration = Duration::from_secs(20 * 60);
/// 刚开头和快结束的不值得记。
const START: Duration = Duration::from_secs(10);
const END: Duration = Duration::from_secs(20);
/// 最多记多少个文件，超出的先忘最久没放的。
const MOST: usize = 2000;

/// 一个文件上次的情况。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Left {
    /// 放到第几秒。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<f64>,
    /// 看到文档的几分之几。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<f64>,
    /// 亲自选过的字幕。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// 字幕、声音调晚了多少毫秒，负的是早。
    #[serde(skip_serializing_if = "is_zero")]
    pub subtitle_late: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub voice_late: i64,
    /// 亲自选过的音轨。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<u64>,
    /// 上次放是什么时候（1970 年起的秒数），由 [`Memory::put`] 填。
    pub used: u64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// 一类文档怎么摆。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    /// 0 往下滚，1 一次一页，2 两页并排。
    pub flow: u8,
    /// 0 适合宽度，1 整页。
    pub fit: u8,
    /// 0 白纸，1 米黄，2 夜间；没选过就跟着界面的深浅。
    pub tone: Option<u8>,
    /// 书里的字放大多少。
    pub letters: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    volume: f32,
    /// 字幕开着。
    subtitles: bool,
    /// 字幕的字放大多少。
    subtitle_size: f32,
    /// 音乐放完一首以后：0 停，1 整张循环，2 单曲循环，3 随便放。
    order: u8,
    /// 左边一栏、胶片条开着没有，按类别的名字。
    rails: HashMap<String, bool>,
    styles: HashMap<String, Style>,
    /// 窗口关掉时多大（逻辑像素），是不是铺满了屏幕。
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<(f32, f32, bool)>,
    files: HashMap<String, Left>,
}

impl Default for Saved {
    fn default() -> Saved {
        Saved {
            volume: 0.8,
            subtitles: true,
            subtitle_size: 1.0,
            order: 0,
            rails: HashMap::new(),
            styles: HashMap::new(),
            window: None,
            files: HashMap::new(),
        }
    }
}

#[derive(Clone)]
pub struct Memory {
    file: Option<PathBuf>,
    saved: Saved,
    /// 这次运行里改过的文件；`None` 表示不用再记它。
    changed: HashMap<String, Option<Left>>,
}

/// 同时只有一个线程在写。
static WRITING: Mutex<()> = Mutex::new(());

impl Memory {
    pub fn load(file: Option<PathBuf>) -> Memory {
        let saved = file.as_deref().map(read).unwrap_or_default();
        Memory {
            file,
            saved,
            changed: HashMap::new(),
        }
    }

    /// 存在本机的应用数据文件夹里；自动检查时存在当前文件夹，不碰用户的。
    pub fn place() -> Option<PathBuf> {
        if cfg!(feature = "script") {
            return Some("state.json".into());
        }
        let dir = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        let base = dir("LOCALAPPDATA")
            .or_else(|| dir("XDG_STATE_HOME"))
            .map(PathBuf::from)
            .or_else(|| dir("HOME").map(|h| Path::new(&h).join(".local/state")))?;
        Some(settle(&base))
    }

    pub fn volume(&self) -> f32 {
        self.saved.volume.clamp(0.0, 2.0)
    }

    pub fn set_volume(&mut self, v: f32) {
        self.saved.volume = v;
    }

    pub fn subtitles(&self) -> bool {
        self.saved.subtitles
    }

    pub fn set_subtitles(&mut self, on: bool) {
        self.saved.subtitles = on;
    }

    pub fn subtitle_size(&self) -> f32 {
        self.saved.subtitle_size.clamp(0.5, 3.0)
    }

    pub fn set_subtitle_size(&mut self, v: f32) {
        self.saved.subtitle_size = v;
    }

    pub fn order(&self) -> u8 {
        self.saved.order.min(3)
    }

    pub fn set_order(&mut self, o: u8) {
        self.saved.order = o;
    }

    pub fn rail(&self, desk: &str) -> Option<bool> {
        self.saved.rails.get(desk).copied()
    }

    pub fn set_rail(&mut self, desk: &str, on: bool) {
        self.saved.rails.insert(desk.to_owned(), on);
    }

    pub fn style(&self, desk: &str) -> Option<Style> {
        self.saved.styles.get(desk).copied()
    }

    pub fn set_style(&mut self, desk: &str, s: Style) {
        self.saved.styles.insert(desk.to_owned(), s);
    }

    /// 这一类怎么摆，回到没改过的样子。
    pub fn forget_style(&mut self, desk: &str) {
        self.saved.styles.remove(desk);
    }

    pub fn window(&self) -> Option<(f32, f32, bool)> {
        self.saved
            .window
            .filter(|(w, h, _)| w.is_finite() && h.is_finite())
    }

    pub fn set_window(&mut self, w: (f32, f32, bool)) {
        self.saved.window = Some(w);
    }

    /// 记着多少个文件。
    pub fn count(&self) -> usize {
        let new = |k: &&String| !self.saved.files.contains_key(*k);
        let gone = |k: &&String| self.saved.files.contains_key(*k);
        let of = |some: bool| {
            let v = self
                .changed
                .iter()
                .filter(move |(_, v)| v.is_some() == some);
            v.map(|(k, _)| k)
        };
        self.saved.files.len() + of(true).filter(new).count() - of(false).filter(gone).count()
    }

    /// 忘掉所有文件的情况，马上写到磁盘。
    pub fn forget(&mut self) {
        self.saved.files.clear();
        self.changed.clear();
        let Some(file) = &self.file else { return };
        let _one = WRITING.lock();
        if let Err(e) = write(file, &self.saved) {
            eprintln!("无法清除记录：{e}");
        }
    }

    pub fn get(&self, key: &str) -> Left {
        match self.changed.get(key) {
            Some(c) => c.clone().unwrap_or_default(),
            None => self.saved.files.get(key).cloned().unwrap_or_default(),
        }
    }

    /// 什么都没有的就是不用再记它。
    pub fn put(&mut self, key: &str, mut left: Left) {
        left.used = 0;
        let left = (left != Left::default()).then(|| Left {
            used: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            ..left
        });
        self.changed.insert(key.to_owned(), left);
    }

    /// 写到磁盘。可能同时开着几个窗口，所以先读回来，只改自己动过的。
    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        let _one = WRITING.lock();
        let mut all = Saved {
            files: read(file).files,
            ..self.saved.clone()
        };
        for (k, v) in &self.changed {
            match v {
                Some(l) => all.files.insert(k.clone(), l.clone()),
                None => all.files.remove(k),
            };
        }
        if all.files.len() > MOST {
            let mut ages: Vec<u64> = all.files.values().map(|l| l.used).collect();
            ages.sort_unstable();
            let oldest = ages[ages.len() - MOST];
            all.files.retain(|_, l| l.used >= oldest);
        }
        if let Err(e) = write(file, &all) {
            eprintln!("无法保存播放位置：{e}");
        }
    }
}

/// 改名叫 Ariadne 之前，记录存在 `specular-player` 里；头一次用新名字时搬过来接着用。
fn settle(base: &Path) -> PathBuf {
    let old = base.join("specular-player");
    let new = base.join("Ariadne");
    let file = new.join("state.json");
    if !file.exists()
        && old.join("state.json").exists()
        && std::fs::create_dir_all(&new).is_ok()
        && std::fs::rename(old.join("state.json"), &file).is_ok()
    {
        // 里面还有别的东西时系统不让删，正好留着。
        let _ = std::fs::remove_dir(&old);
    }
    file
}

fn read(file: &Path) -> Saved {
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// 先写到旁边再换名，中途断电也不会留下半个文件。
pub fn write(file: &Path, all: &impl Serialize) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&new, serde_json::to_vec(all)?)?;
    std::fs::rename(&new, file)
}

/// 在 `total` 长的内容里停在 `at`，值不值得记住。
pub fn worth(at: Duration, total: Duration, song: bool) -> Option<f64> {
    let long = total >= if song { SOUND } else { VIDEO };
    (long && at >= START && at + END < total).then_some(at.as_secs_f64())
}

/// 认文件用的记号。
pub fn key(path: &Path) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    let time = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let name = path.to_string_lossy();
    // FNV-1a：换了版本算出来也一样。
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name
        .bytes()
        .chain(m.len().to_le_bytes())
        .chain(time.to_le_bytes())
    {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    Some(format!("{h:016x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_worth_keeping() {
        let s = Duration::from_secs;
        assert_eq!(worth(s(60), s(600), false), Some(60.0));
        assert_eq!(worth(s(60), s(100), false), None);
        assert_eq!(worth(s(5), s(600), false), None);
        assert_eq!(worth(s(590), s(600), false), None);
        assert_eq!(worth(s(60), s(600), true), None);
        assert_eq!(worth(s(600), s(3600), true), Some(600.0));
    }

    #[test]
    fn two_windows_do_not_forget_each_other() {
        let dir = std::env::temp_dir().join(format!("ariadne-memory-{}", std::process::id()));
        let file = dir.join("state.json");
        let mut a = Memory::load(Some(file.clone()));
        let mut b = Memory::load(Some(file.clone()));
        let at = |t| Left {
            position: Some(t),
            ..Left::default()
        };
        a.put("a", at(61.5));
        a.put("done", at(20.0));
        a.save();
        b.put(
            "b",
            Left {
                subtitle: Some("track:3".into()),
                voice: Some(2),
                ..Left::default()
            },
        );
        b.set_volume(0.3);
        b.save();
        a.put("done", Left::default());
        a.save();
        let c = Memory::load(Some(file));
        assert_eq!(c.get("a").position, Some(61.5));
        assert_eq!(c.get("b").subtitle.as_deref(), Some("track:3"));
        assert_eq!(c.get("b").voice, Some(2));
        assert_eq!(c.get("done").position, None);
        let mut c = c;
        assert_eq!(c.count(), 2);
        c.put("c", at(70.0));
        c.put("a", Left::default());
        assert_eq!(c.count(), 2);
        // 只忘掉看到哪里，音量还在。
        c.set_volume(0.3);
        c.forget();
        assert_eq!((c.count(), c.get("b").voice), (0, None));
        let d = Memory::load(Some(dir.join("state.json")));
        assert_eq!((d.count(), d.volume()), (0, 0.3));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_old_name_hands_over_what_it_knew() {
        let base = std::env::temp_dir().join(format!("ariadne-settle-{}", std::process::id()));
        let old = base.join("specular-player");
        let save = |file: PathBuf, volume| {
            let mut m = Memory::load(Some(file));
            m.set_volume(volume);
            m.save();
        };
        // 什么都没有时只是给出地方。
        assert_eq!(settle(&base), base.join("Ariadne").join("state.json"));
        save(old.join("state.json"), 0.3);
        assert_eq!(Memory::load(Some(settle(&base))).volume(), 0.3);
        assert!(!old.exists());
        // 已经有新的记录，就不让旧的盖过去。
        save(old.join("state.json"), 0.9);
        assert_eq!(Memory::load(Some(settle(&base))).volume(), 0.3);
        assert!(old.join("state.json").exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_broken_file_is_a_fresh_start() {
        let m = Memory::load(Some("没有这个文件夹/state.json".into()));
        assert_eq!(m.volume(), 0.8);
        assert!(m.subtitles());
    }
}
