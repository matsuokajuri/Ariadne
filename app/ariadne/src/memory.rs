//! 关掉以后还记得的事：每个文件放到哪儿、选了哪条字幕和音轨、音量。
//! 规则取自 Specular 的 `app/specular/src/app/player/resume.rs`（MIT）：文件用路径、大小和
//! 修改时间认，内容换过就从头开始；太短的、刚开头的、快放完的不记。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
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
    /// 亲自选过的文字编码。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coding: Option<String>,
    /// 影碟上次看的是哪一部；放到第几秒每部分开记。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<usize>,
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

/// 检查更新时记下来的（见 `update.rs`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Update {
    /// 上次问到是什么时候，1970 年以来的秒数。
    pub asked: u64,
    /// 比那时用的新的一版；没有就是空的。
    pub newest: String,
    /// 已经提示过的那一版。
    pub told: String,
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
    /// 平时在屏幕上的哪里：左、上、宽、高，屏幕的像素。
    #[serde(skip_serializing_if = "Option::is_none")]
    spot: Option<[i32; 4]>,
    /// 在哪块显卡上，用得起哪种玻璃，见 `glass.rs`。
    #[serde(skip_serializing_if = "Option::is_none")]
    glass: Option<(String, u8)>,
    /// 检查更新。
    update: Update,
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
            spot: None,
            glass: None,
            update: Update::default(),
            files: HashMap::new(),
        }
    }
}

/// 改过、还没写到磁盘的。写的时候只动这些：别的窗口可能刚改了别的。
#[derive(Default)]
struct Fresh {
    volume: Option<f32>,
    subtitles: Option<bool>,
    subtitle_size: Option<f32>,
    order: Option<u8>,
    window: Option<(f32, f32, bool)>,
    spot: Option<[i32; 4]>,
    glass: Option<(String, u8)>,
    update: Option<Update>,
    rails: HashMap<String, bool>,
    /// `None` 是回到没改过的样子。
    styles: HashMap<String, Option<Style>>,
    /// `None` 是不用再记它。
    files: HashMap<String, Option<Left>>,
}

impl Fresh {
    fn apply(&self, all: &mut Saved) {
        fn put<T: Copy>(to: &mut T, new: Option<T>) {
            if let Some(v) = new {
                *to = v;
            }
        }
        fn each<T: Clone>(to: &mut HashMap<String, T>, new: &HashMap<String, Option<T>>) {
            for (k, v) in new {
                match v {
                    Some(v) => to.insert(k.clone(), v.clone()),
                    None => to.remove(k),
                };
            }
        }
        put(&mut all.volume, self.volume);
        put(&mut all.subtitles, self.subtitles);
        put(&mut all.subtitle_size, self.subtitle_size);
        put(&mut all.order, self.order);
        all.window = self.window.or(all.window);
        all.spot = self.spot.or(all.spot);
        if self.glass.is_some() {
            all.glass.clone_from(&self.glass);
        }
        if let Some(u) = &self.update {
            all.update.clone_from(u);
        }
        all.rails.extend(self.rails.clone());
        each(&mut all.styles, &self.styles);
        each(&mut all.files, &self.files);
    }

    /// 没写成的放回来；这期间又改了的，听新的。
    fn put_back(&mut self, old: Fresh) {
        fn under<T>(new: &mut HashMap<String, T>, old: HashMap<String, T>) {
            for (k, v) in old {
                new.entry(k).or_insert(v);
            }
        }
        self.volume = self.volume.or(old.volume);
        self.subtitles = self.subtitles.or(old.subtitles);
        self.subtitle_size = self.subtitle_size.or(old.subtitle_size);
        self.order = self.order.or(old.order);
        self.window = self.window.or(old.window);
        self.spot = self.spot.or(old.spot);
        self.glass = self.glass.take().or(old.glass);
        self.update = self.update.take().or(old.update);
        under(&mut self.rails, old.rails);
        under(&mut self.styles, old.styles);
        under(&mut self.files, old.files);
    }
}

pub struct Memory {
    saved: Saved,
    book: Book,
}

/// 往磁盘上写的，能交给别的线程。
#[derive(Clone)]
pub struct Book {
    file: Option<PathBuf>,
    fresh: Arc<Mutex<Fresh>>,
}

/// 同时只有一个线程在写。
static WRITING: Mutex<()> = Mutex::new(());

impl Memory {
    pub fn load(file: Option<PathBuf>) -> Memory {
        let saved = file.as_deref().and_then(|f| read(f).ok());
        Memory {
            saved: saved.unwrap_or_default(),
            book: Book {
                file,
                fresh: Arc::default(),
            },
        }
    }

    /// 交给后台去写。
    pub fn book(&self) -> Book {
        self.book.clone()
    }

    fn fresh(&self) -> std::sync::MutexGuard<'_, Fresh> {
        self.book
            .fresh
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// 存在本机的应用数据文件夹里，免安装版存在程序旁边；自动检查时存在当前文件夹，不碰用户的。
    pub fn place() -> Option<PathBuf> {
        if cfg!(feature = "script") {
            return Some("state.json".into());
        }
        if let Some(p) = std::env::current_exe().ok().and_then(|e| beside(&e)) {
            return Some(p);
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
        if self.saved.volume != v {
            self.saved.volume = v;
            self.fresh().volume = Some(v);
        }
    }

    pub fn subtitles(&self) -> bool {
        self.saved.subtitles
    }

    pub fn set_subtitles(&mut self, on: bool) {
        if self.saved.subtitles != on {
            self.saved.subtitles = on;
            self.fresh().subtitles = Some(on);
        }
    }

    pub fn subtitle_size(&self) -> f32 {
        self.saved.subtitle_size.clamp(0.5, 3.0)
    }

    pub fn set_subtitle_size(&mut self, v: f32) {
        if self.saved.subtitle_size != v {
            self.saved.subtitle_size = v;
            self.fresh().subtitle_size = Some(v);
        }
    }

    pub fn order(&self) -> u8 {
        self.saved.order.min(3)
    }

    pub fn set_order(&mut self, o: u8) {
        if self.saved.order != o {
            self.saved.order = o;
            self.fresh().order = Some(o);
        }
    }

    pub fn rail(&self, desk: &str) -> Option<bool> {
        self.saved.rails.get(desk).copied()
    }

    pub fn set_rail(&mut self, desk: &str, on: bool) {
        if self.saved.rails.insert(desk.to_owned(), on) != Some(on) {
            self.fresh().rails.insert(desk.to_owned(), on);
        }
    }

    pub fn style(&self, desk: &str) -> Option<Style> {
        self.saved.styles.get(desk).copied()
    }

    pub fn set_style(&mut self, desk: &str, s: Style) {
        if self.saved.styles.insert(desk.to_owned(), s) != Some(s) {
            self.fresh().styles.insert(desk.to_owned(), Some(s));
        }
    }

    /// 这一类怎么摆，回到没改过的样子。
    pub fn forget_style(&mut self, desk: &str) {
        self.saved.styles.remove(desk);
        self.fresh().styles.insert(desk.to_owned(), None);
    }

    pub fn window(&self) -> Option<(f32, f32, bool)> {
        self.saved
            .window
            .filter(|(w, h, _)| w.is_finite() && h.is_finite())
    }

    pub fn set_window(&mut self, w: (f32, f32, bool)) {
        self.saved.window = Some(w);
        self.fresh().window = Some(w);
    }

    pub fn spot(&self) -> Option<[i32; 4]> {
        // 坐标大得离谱的是坏数据，加减会溢出。
        self.saved
            .spot
            .filter(|s| s.iter().all(|v| v.abs() < 1 << 20) && s[2] > 0 && s[3] > 0)
    }

    pub fn set_spot(&mut self, s: [i32; 4]) {
        self.saved.spot = Some(s);
        self.fresh().spot = Some(s);
    }

    pub fn glass(&self) -> Option<(&str, u8)> {
        self.saved.glass.as_ref().map(|(k, s)| (k.as_str(), *s))
    }

    pub fn set_glass(&mut self, to: (String, u8)) {
        self.saved.glass = Some(to.clone());
        self.fresh().glass = Some(to);
    }

    pub fn update(&self) -> &Update {
        &self.saved.update
    }

    /// 别的窗口可能刚问过，从磁盘上再读一次。
    pub fn reread_update(&mut self) -> &Update {
        if let Some(s) = self.book.file.as_deref().and_then(|f| read(f).ok()) {
            self.saved.update = s.update;
        }
        &self.saved.update
    }

    pub fn set_update(&mut self, to: Update) {
        self.saved.update.clone_from(&to);
        self.fresh().update = Some(to);
    }

    /// 记着多少个文件。
    pub fn count(&self) -> usize {
        self.saved.files.len()
    }

    /// 忘掉所有文件的情况，马上写到磁盘。
    pub fn forget(&mut self) {
        self.saved.files.clear();
        self.fresh().files.clear();
        self.book.write_all(true);
    }

    pub fn get(&self, key: &str) -> Left {
        self.saved.files.get(key).cloned().unwrap_or_default()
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
        match &left {
            Some(l) => self.saved.files.insert(key.to_owned(), l.clone()),
            None => self.saved.files.remove(key),
        };
        self.fresh().files.insert(key.to_owned(), left);
    }

    /// 马上写到磁盘。
    pub fn save(&self) {
        self.book.save();
    }
}

impl Book {
    /// 写到磁盘。可能同时开着几个窗口，所以先读回来，只改自己动过的。
    pub fn save(&self) {
        self.write_all(false);
    }

    fn write_all(&self, forget: bool) {
        let Some(file) = &self.file else { return };
        let _one = WRITING.lock();
        let fresh = || self.fresh.lock().unwrap_or_else(PoisonError::into_inner);
        let mine = std::mem::take(&mut *fresh());
        // 别的窗口正好也在写的时候，系统会拒绝，过一会儿再来。
        let mut done = Ok(());
        for again in 0..5 {
            if again > 0 {
                std::thread::sleep(Duration::from_millis(40));
            }
            done = read(file).and_then(|mut all| {
                if forget {
                    all.files.clear();
                }
                mine.apply(&mut all);
                if all.files.len() > MOST {
                    let mut ages: Vec<u64> = all.files.values().map(|l| l.used).collect();
                    ages.sort_unstable();
                    let oldest = ages[ages.len() - MOST];
                    all.files.retain(|_, l| l.used >= oldest);
                }
                write(file, &all)
            });
            if done.is_ok() {
                return;
            }
        }
        if let Err(e) = done {
            eprintln!("无法保存播放位置：{e}");
        }
        fresh().put_back(mine);
    }
}

/// 免安装版：程序旁边有 `ariadne-data` 文件夹，就什么都存在那里，带着走。
fn beside(exe: &Path) -> Option<PathBuf> {
    let dir = exe.with_file_name("ariadne-data");
    dir.is_dir().then(|| dir.join("state.json"))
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

/// 没有这个文件、内容坏了，都当作头一次用；别的读不出来的情况是暂时的，不能拿空的去盖它。
fn read(file: &Path) -> std::io::Result<Saved> {
    match std::fs::read(file) {
        Ok(b) => Ok(serde_json::from_slice(&b).unwrap_or_default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(e) => Err(e),
    }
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
        a.set_glass(("卡 2560x1440".into(), 2));
        a.put("done", Left::default());
        a.save();
        let found = Update {
            asked: 5,
            newest: "9.0.0".into(),
            ..Update::default()
        };
        a.set_update(found.clone());
        a.save();
        assert_eq!(b.update(), &Update::default());
        assert_eq!(b.reread_update(), &found);
        let c = Memory::load(Some(file));
        assert_eq!(c.get("a").position, Some(61.5));
        assert_eq!(c.glass(), Some(("卡 2560x1440", 2)));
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
    fn a_window_only_writes_what_it_changed() {
        let dir = std::env::temp_dir().join(format!("ariadne-windows-{}", std::process::id()));
        let file = dir.join("state.json");
        let paper = |tone| Style {
            flow: 0,
            fit: 0,
            tone: Some(tone),
            letters: 1.0,
        };
        let mut a = Memory::load(Some(file.clone()));
        let mut b = Memory::load(Some(file.clone()));
        a.set_volume(0.4);
        a.set_style("book", paper(1));
        a.save();
        b.set_subtitles(false);
        b.set_rail("paper", true);
        b.set_style("text", paper(2));
        b.save();
        // 甲早就写过音量了，乙后来改的，甲再存别的时不能改回去。
        b.set_volume(0.9);
        b.save();
        a.set_order(2);
        a.save();
        let c = Memory::load(Some(file.clone()));
        assert_eq!((c.volume(), c.subtitles(), c.order()), (0.9, false, 2));
        assert_eq!(c.style("book"), Some(paper(1)));
        assert_eq!(c.style("text"), Some(paper(2)));
        assert_eq!(c.rail("paper"), Some(true));
        // 清除记录时，别的窗口改的也还在。
        a.forget_style("book");
        a.forget();
        let c = Memory::load(Some(file.clone()));
        assert_eq!((c.volume(), c.style("book")), (0.9, None));
        // 写不了的先留着，能写了再写上。
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        b.set_volume(0.2);
        b.save();
        std::fs::remove_dir(&file).unwrap();
        b.save();
        assert_eq!(Memory::load(Some(file)).volume(), 0.2);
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
    fn the_portable_copy_keeps_its_own_things() {
        let base = std::env::temp_dir().join(format!("ariadne-beside-{}", std::process::id()));
        let exe = base.join("ariadne.exe");
        std::fs::create_dir_all(&base).unwrap();
        assert_eq!(beside(&exe), None);
        let own = base.join("ariadne-data");
        std::fs::create_dir(&own).unwrap();
        assert_eq!(beside(&exe), Some(own.join("state.json")));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_broken_file_is_a_fresh_start() {
        let m = Memory::load(Some("没有这个文件夹/state.json".into()));
        assert_eq!(m.volume(), 0.8);
        assert!(m.subtitles());
    }
}
