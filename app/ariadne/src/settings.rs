//! 设置：每一项叫什么、有哪些选法、平时是什么样，全在 [`TABS`] 这张表里；界面照着表画。
//!
//! 存在 `%LOCALAPPDATA%\Ariadne\settings.json`。别的地方要用就问 [`now`]，拿到的是一份快照。
//! 有几项（字幕开关、怎么翻页……）在用的时候也能随手改，它们和文件记录一起存在 `memory.rs`，
//! 表里写成 [`At::App`]，由 `app/options.rs` 去读写，不另存一份。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};
use std::time::Duration;

use ariadne_lang::Key;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use specular_video::dialogue;
use specular_video::dsp::SoundSettings;
use specular_video::eq::{self, EqSettings};
use specular_video::levelling::{Levelling, Mode};

/// 登记“打开方式”时，一类文件里要哪些格式。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// 0 全开，1 全关，2 自己选。
    pub how: u8,
    /// 自己选的有哪些；没选过是空的。
    pub own: Option<BTreeSet<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // --- 通用 ---
    /// 界面的语言，见 [`ariadne_lang::Lang::tag`]；空的是跟着系统。
    pub lang: String,
    /// 0 跟随系统，1 浅色，2 深色。
    pub theme: u8,
    pub mica: bool,
    /// 按钮、菜单和面板的材质：0 看显卡，1 折射，2 只磨砂，3 不透明（见 `glass/mod.rs`）。
    pub panes: u8,
    /// 界面的动画；系统关了动画效果，开着也没有。
    pub moves: bool,
    pub hints: bool,
    /// 0 和上次一样大，1 平常的大小。
    pub window: u8,
    /// 0 不用，1 放着视频的时候，2 一直。
    pub top: u8,
    /// 再打开一个文件时：0 另开一个窗口，1 用已经开着的。
    pub single: u8,
    pub hide: u8,
    /// 0 名字，1 时间，2 大小，3 类型。
    pub sort: u8,
    /// 0 能看能放的都算，1 只走同一类。
    pub around: u8,
    pub wrap: bool,
    /// 登记“打开方式”时每一类要哪些格式；没动过的类不在里面（见 `opens.rs`）。登记了
    /// 没有不记在这里，看注册表。
    pub opens: BTreeMap<String, Choice>,
    /// 给哪种格式指定了哪个编辑软件；没指定的不在里面（见 `editors.rs`）。
    pub editors: BTreeMap<String, crate::editors::Program>,
    pub remember: bool,
    /// 自动检查有没有新版本（见 `update.rs`）。
    pub updates: bool,

    // --- 播放 ---
    pub autoplay: bool,
    /// 0 接着上次的地方，1 从头。
    pub resume: u8,
    /// 视频放完以后：0 停在最后，1 放下一个，2 从头再放。
    pub after: u8,
    pub keep_speed: bool,
    /// 上次的倍速，`keep_speed` 开着才用。
    pub speed: f64,
    pub pause_hidden: bool,
    pub awake: bool,
    /// 响应媒体键，在系统的媒体面板上显示。
    pub panel: bool,
    pub step: u8,
    /// 0 播放、暂停，1 什么也不做。
    pub click: u8,
    /// 0 全屏，1 播放、暂停，2 什么也不做。
    pub double: u8,
    /// 0 调音量，1 前进后退。
    pub video_wheel: u8,
    /// 0 完整显示，1 填满窗口。
    pub fill: u8,
    pub bright: i32,
    pub contrast: i32,
    pub vivid: i32,
    pub hdr: bool,
    pub deinterlace: bool,
    pub gpu: bool,
    /// 放大时用 NVIDIA 的视频超分。
    pub vsr: bool,

    // --- 声音 ---
    /// 声卡的编号；空的是系统默认的那个。
    pub device: String,
    /// 选它的时候叫什么，拔掉以后还能说出是哪个。
    pub device_name: String,
    pub mono: bool,
    /// −100 只有左边，100 只有右边。
    pub balance: i32,
    pub volume_step: u8,
    pub volume_most: u8,
    /// 0 不管，1 每个文件一样响，2 整张专辑一样响。
    pub level: u8,
    pub measure: bool,
    pub speech: u8,
    pub eq: bool,
    pub bands: [f32; 10],
    /// 先听哪种话，[`VOICES`] 里的第几个。
    pub voice: u8,
    pub lyric_size: u8,
    pub lyric_more: bool,
    /// 罗马字、拼音。
    pub lyric_sound: bool,
    /// 词一个一个地亮。
    pub lyric_words: bool,
    /// MIDI 用的音色库；空的是自己找，找不到用自带的。
    pub soundfont: String,

    // --- 字幕 ---
    /// 先看哪种语言，[`SUBTITLES`] 里的第几个。
    pub sub_lang: u8,
    /// 带特效的：0 照作者画的，1 用自己的样子。
    pub sub_ass: u8,
    pub sub_font: String,
    pub sub_bold: u8,
    pub sub_color: u8,
    pub sub_edge: u8,
    pub sub_back: u8,
    /// 离画面底边多远，百分之几。
    pub sub_margin: i32,
    /// 0 留在画面里，1 放到下面的黑边上。
    pub sub_place: u8,

    // --- 图片 ---
    /// 0 看到全部，1 原始大小。
    pub photo_fit: u8,
    /// 0 原来多大就多大，1 放大到窗口。
    pub photo_grow: u8,
    pub photo_keep: bool,
    /// 又长又窄的图片从顶上开始，按宽度看。
    pub photo_long: bool,
    pub backdrop: u8,
    pub pixels: bool,
    /// 会动的图：0 照文件里写的次数，1 一直重复，2 先停着。
    pub gif: u8,
    /// 0 放大缩小，1 上一张下一张。
    pub photo_wheel: u8,
    pub zoom: u8,
    pub hold: u8,
    /// 0 顺着放，1 随机。
    pub shuffle: u8,
    /// 0 从头再来，1 结束放映。
    pub show_end: u8,
    pub spin: bool,

    // --- 文档和书 ---
    pub smooth: bool,
    /// 0 点一下就打开，1 按住 Ctrl 点才打开。
    pub links: u8,
    /// 有修订的文档：0 看改好的，1 标出改了什么。
    pub changes: u8,
    pub obey_pdf: bool,
    /// 光标浏览：0 开着屏幕阅读器的时候用，1 用，2 不用。
    pub caret: u8,
    pub book_font: String,
    pub book_line: u8,
    pub book_margin: u8,
    pub code_numbers: bool,
    pub code_wrap: bool,
    pub code_tab: u8,
    pub code_color: bool,

    // --- 快捷键 ---
    /// 换过的键：做什么 → 哪个键（见 `keys.rs`）。
    pub keys: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            lang: String::new(),
            theme: 0,
            mica: true,
            panes: 0,
            moves: true,
            hints: true,
            window: 0,
            top: 0,
            single: 0,
            hide: 1,
            sort: 0,
            around: 0,
            wrap: false,
            opens: BTreeMap::new(),
            editors: BTreeMap::new(),
            remember: true,
            updates: true,

            autoplay: true,
            resume: 0,
            after: 0,
            keep_speed: false,
            speed: 1.0,
            pause_hidden: false,
            awake: true,
            panel: true,
            step: 1,
            click: 0,
            double: 0,
            video_wheel: 0,
            fill: 0,
            bright: 0,
            contrast: 0,
            vivid: 0,
            hdr: true,
            deinterlace: true,
            gpu: true,
            vsr: false,

            device: String::new(),
            device_name: String::new(),
            mono: false,
            balance: 0,
            volume_step: 2,
            volume_most: 0,
            level: 0,
            measure: true,
            speech: 0,
            eq: false,
            bands: [0.0; 10],
            voice: 0,
            lyric_size: 1,
            lyric_more: true,
            lyric_sound: false,
            lyric_words: true,
            soundfont: String::new(),

            sub_lang: 0,
            sub_ass: 0,
            sub_font: String::new(),
            sub_bold: 1,
            sub_color: 0,
            sub_edge: 2,
            sub_back: 0,
            sub_margin: 5,
            sub_place: 0,

            photo_fit: 0,
            photo_grow: 0,
            photo_keep: false,
            photo_long: true,
            backdrop: 0,
            pixels: false,
            gif: 0,
            photo_wheel: 0,
            zoom: 1,
            hold: 2,
            shuffle: 0,
            show_end: 0,
            spin: false,

            smooth: true,
            links: 0,
            changes: 0,
            obey_pdf: false,
            caret: 0,
            book_font: String::new(),
            book_line: 1,
            book_margin: 1,
            code_numbers: true,
            code_wrap: true,
            code_tab: 1,
            code_color: true,

            keys: BTreeMap::new(),
        }
    }
}

// --- 几档的真数值，和表里的名字一一对应 ---

const HIDE: [u64; 5] = [1, 2, 3, 5, 10];
const STEPS: [u64; 6] = [3, 5, 10, 15, 30, 60];
const VOLUME_STEPS: [f32; 4] = [0.01, 0.02, 0.05, 0.10];
const VOLUME_MOST: [f32; 3] = [1.0, 1.5, 2.0];
const SPEECH: [f32; 3] = [0.25, dialogue::DEFAULT_STRENGTH, 0.85];
const LYRICS: [f32; 4] = [0.85, 1.0, 1.25, 1.6];
const WEIGHTS: [i32; 3] = [400, 600, 700];
const EDGES: [f32; 4] = [0.0, 0.04, 0.07, 0.12];
const ZOOMS: [f32; 4] = [1.1, 1.25, 1.5, 2.0];
const HOLDS: [u64; 8] = [2, 3, 5, 8, 10, 15, 30, 60];
/// 行距是平常的几倍。
const LINES: [f32; 4] = [0.875, 1.0, 1.2, 1.45];
const MARGINS: [f32; 3] = [0.5, 1.0, 1.7];
const TABS_WIDE: [usize; 3] = [2, 4, 8];

/// 先听哪种话；空的是片子自己默认的。
pub const VOICES: [&str; 21] = [
    "", "cmn", "yue", "en", "ja", "ko", "fr", "de", "es", "ru", "it", "pt", "pl", "uk", "tr", "vi",
    "id", "th", "hi", "bn", "ar",
];
/// 先看哪种字幕；空的是片子自己标为默认的，`own` 是界面用的那种。存的是第几个，只能往后加。
pub const SUBTITLES: [&str; 22] = [
    "own", "hant", "en", "ja", "ko", "fr", "de", "es", "ru", "", "hans", "it", "pt", "pl", "uk",
    "tr", "vi", "id", "th", "hi", "bn", "ar",
];
/// 在设置里从上到下的顺序。
pub const SUBTITLES_SHOWN: [u8; 22] = [
    0, 9, 10, 1, 2, 3, 4, 5, 6, 7, 8, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,
];

/// 字幕的颜色。
pub const INKS: [u32; 6] = [0xffffff, 0xfff3a6, 0xffd84d, 0xa8e8ff, 0xb9f5b0, 0xcfcfcf];
/// 透明图片底下垫的颜色；最后两个是棋盘格和不垫。
pub const BACKDROPS: [u32; 6] = [0xf2f2f2, 0xffffff, 0x3a3a3a, 0x000000, 0, 0];
pub const CHECKER: u8 = 4;
pub const NOTHING: u8 = 5;

/// 透明的地方垫什么颜色；`light` 是看得见的内容几乎全是浅色或深色。
/// 选的颜色和内容分不开的，换成深浅相反的。
pub fn under(backdrop: u8, light: Option<bool>) -> Option<u32> {
    let i = match (backdrop, light) {
        (CHECKER | NOTHING, _) => return None,
        (0 | 1, Some(true)) => 2,
        (2 | 3, Some(false)) => 0,
        (i, _) => i.min(3),
    };
    Some(BACKDROPS[usize::from(i)])
}

fn at<T: Copy>(list: &[T], i: u8) -> T {
    list[usize::from(i).min(list.len() - 1)]
}

/// 界面现在用的语言，写法和 [`SUBTITLES`] 里的一样。
pub fn own_words() -> &'static str {
    match ariadne_lang::current().tag {
        "zh-CN" => "hans",
        "zh-TW" => "hant",
        t => t.split('-').next().unwrap_or(t),
    }
}

impl Settings {
    pub fn hide(&self) -> Duration {
        Duration::from_secs(at(&HIDE, self.hide))
    }

    pub fn step(&self) -> Duration {
        Duration::from_secs(at(&STEPS, self.step))
    }

    pub fn volume_step(&self) -> f32 {
        at(&VOLUME_STEPS, self.volume_step)
    }

    pub fn volume_most(&self) -> f32 {
        at(&VOLUME_MOST, self.volume_most)
    }

    pub fn lyric_scale(&self) -> f32 {
        at(&LYRICS, self.lyric_size)
    }

    pub fn sub_weight(&self) -> i32 {
        at(&WEIGHTS, self.sub_bold)
    }

    pub fn sub_edge(&self) -> f32 {
        at(&EDGES, self.sub_edge)
    }

    pub fn sub_ink(&self) -> u32 {
        at(&INKS, self.sub_color)
    }

    pub fn zoom(&self) -> f32 {
        at(&ZOOMS, self.zoom)
    }

    pub fn hold(&self) -> Duration {
        Duration::from_secs(at(&HOLDS, self.hold))
    }

    pub fn voice(&self) -> &'static str {
        at(&VOICES, self.voice)
    }

    pub fn sub_lang(&self) -> &'static str {
        match at(&SUBTITLES, self.sub_lang) {
            "own" => own_words(),
            w => w,
        }
    }

    /// 界面用哪种语言。
    pub fn language(&self) -> &'static ariadne_lang::Lang {
        ariadne_lang::by_tag(&self.lang).unwrap_or_else(ariadne_lang::system)
    }

    /// 界面这时该是浅色还是深色；跟着系统就是 `None`。
    pub fn light(&self) -> Option<bool> {
        match self.theme {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    /// 书和代码怎么排，交给 `ariadne-read`。
    pub fn setting(&self) -> ariadne_read::Taste {
        ariadne_read::Taste {
            font: self.book_font.clone(),
            line: at(&LINES, self.book_line),
            tab: at(&TABS_WIDE, self.code_tab),
            numbers: self.code_numbers,
            wrap: self.code_wrap,
            color: self.code_color,
        }
    }

    /// 书的页边是平常的几倍。
    pub fn book_margin(&self) -> f32 {
        at(&MARGINS, self.book_margin)
    }

    /// 声音从解码到声卡之间要做的。
    pub fn sound(&self) -> SoundSettings {
        SoundSettings {
            levelling: Levelling {
                mode: [Mode::Off, Mode::Track, Mode::Album][usize::from(self.level.min(2))],
                measure: self.measure,
                ..Levelling::default()
            },
            eq: self.eq.then_some(EqSettings {
                bands: self.bands,
                preamp: 0.0,
            }),
            dialogue: (self.speech > 0).then(|| at(&SPEECH, self.speech - 1)),
            balance: self.balance as f32 / 100.0,
            mono: self.mono,
            ..SoundSettings::default()
        }
    }

    /// 画面的亮度、对比度、鲜艳程度；0、1、1 是不动。
    pub fn grade(&self) -> [f32; 3] {
        [
            self.bright as f32 / 200.0,
            1.0 + self.contrast as f32 / 100.0,
            1.0 + self.vivid as f32 / 50.0,
        ]
    }

    /// 均衡器现在是哪一套；自己调的是最后一个。
    pub fn preset(&self) -> usize {
        eq::PRESETS
            .iter()
            .position(|(_, g)| *g == self.bands)
            .unwrap_or(eq::PRESETS.len())
    }

    /// 改坏了的文件里可能有表里没有的选法。
    fn tidied(mut self) -> Settings {
        for r in rows() {
            match &r.kind {
                Kind::Pick(names, At::Own(f)) => {
                    let v = f(&mut self);
                    *v = (*v).min(names.len() as u8 - 1);
                }
                Kind::Ink(list, At::Own(f)) => {
                    let v = f(&mut self);
                    *v = (*v).min(list.len() as u8 - 1);
                }
                Kind::Step(s, At::Own(f)) => {
                    let v = f(&mut self);
                    *v = (*v).clamp(s.from, s.to);
                }
                _ => {}
            }
        }
        self.editors.retain(|_, p| !p.path.is_empty());
        for c in self.opens.values_mut() {
            c.how = c.how.min(crate::opens::SOME);
        }
        for b in &mut self.bands {
            *b = if b.is_finite() { *b } else { 0.0 }.clamp(-eq::MAX_DB, eq::MAX_DB);
        }
        if !(0.25..=4.0).contains(&self.speed) {
            self.speed = 1.0;
        }
        self
    }
}

// --- 存取 ---

static NOW: LazyLock<RwLock<Arc<Settings>>> = LazyLock::new(RwLock::default);

/// 现在的设置。
pub fn now() -> Arc<Settings> {
    Arc::clone(&NOW.read().unwrap_or_else(PoisonError::into_inner))
}

/// 启动时叫一次，要在用到任何设置以前。
pub fn load() {
    let read = |p: PathBuf| serde_json::from_slice::<Settings>(&std::fs::read(p).ok()?).ok();
    put(place().and_then(read).unwrap_or_default().tidied());
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = Some(fields(&now()));
}

fn put(s: Settings) {
    *NOW.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(s);
}

/// 改一项，马上算数；不写硬盘（见 [`save`]）。
pub fn change(f: impl FnOnce(&mut Settings)) {
    let mut s = Settings::clone(&now());
    f(&mut s);
    put(s.tidied());
}

/// 上次读出来、写进去的样子。
static KEPT: Mutex<Option<Map<String, Value>>> = Mutex::new(None);

fn fields(s: &Settings) -> Map<String, Value> {
    match serde_json::to_value(s) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// 写到硬盘。可能同时开着几个窗口，所以先读回来，只改这个窗口动过的几项。
pub fn save() {
    let Some(file) = place() else { return };
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let mine = fields(&now());
    if kept.as_ref() == Some(&mine) {
        return;
    }
    let there = std::fs::read(&file).ok();
    let there = there.and_then(|b| serde_json::from_slice(&b).ok());
    let all = merged(there.unwrap_or_default(), kept.as_ref(), &mine);
    match crate::memory::write(&file, &all) {
        Ok(()) => *kept = Some(mine),
        Err(e) => eprintln!("无法保存设置：{e}"),
    }
}

fn merged(
    mut there: Map<String, Value>,
    before: Option<&Map<String, Value>>,
    mine: &Map<String, Value>,
) -> Map<String, Value> {
    for (k, v) in mine {
        let same = before.and_then(|b| b.get(k)) == Some(v);
        if !same || !there.contains_key(k) {
            there.insert(k.clone(), v.clone());
        }
    }
    there
}

/// 和 `state.json` 放在一起。
fn place() -> Option<PathBuf> {
    crate::memory::Memory::place().map(|p| p.with_file_name("settings.json"))
}

/// 放设置和记录的文件夹。
pub fn folder() -> Option<PathBuf> {
    let p = std::path::absolute(place()?).ok()?;
    p.parent().map(Path::to_path_buf)
}

// --- 表 ---

/// 一项存在哪儿。
pub enum At<T> {
    Own(fn(&mut Settings) -> &mut T),
    /// 在用的时候也能改的，存在别处。
    App,
}

pub struct Span {
    pub from: i32,
    pub to: i32,
    pub by: i32,
    /// 点一下中间的字回到这里。
    pub usual: i32,
    pub say: fn(i32) -> String,
}

pub enum Kind {
    Switch(At<bool>),
    Pick(&'static [Key], At<u8>),
    Step(Span, At<i32>),
    /// 一排颜色。
    Ink(&'static [u32], At<u8>),
    /// 有哪些可选要到时候才知道：声卡、字体、均衡器的预设。
    List,
    /// 选一个文件；没选就是自己找。
    File,
    Bands,
    Button(Key),
    /// 点进去另有一页。
    Enter,
    /// 一句话，不能改。
    Said,
    /// 照现在的样子画给人看。
    Sample,
}

pub struct Row {
    pub id: &'static str,
    pub name: Key,
    pub note: Key,
    pub kind: Kind,
}

pub struct Group {
    pub name: Key,
    pub rows: &'static [Row],
}

pub struct Tab {
    pub name: Key,
    pub groups: &'static [Group],
}

const fn row(id: &'static str, name: Key, note: Key, kind: Kind) -> Row {
    Row {
        id,
        name,
        note,
        kind,
    }
}

fn percent(v: i32) -> String {
    format!("{v}%")
}

fn signed(v: i32) -> String {
    match v {
        0 => t!("默认").into(),
        1.. => format!("+{v}"),
        _ => format!("−{}", -v),
    }
}

fn sides(v: i32) -> String {
    match v {
        0 => t!("居中").into(),
        1.. => tf!("右 {n}%", n = v),
        _ => tf!("左 {n}%", n = -v),
    }
}

const TONES: &[Key] = &[key!("跟随主题"), key!("白色"), key!("米黄"), key!("夜间")];
const FLOWS: &[Key] = &[key!("连续滚动"), key!("单页"), key!("双页")];

/// 按钮、菜单和面板的材质，见 `glass/mod.rs`。
pub const PANES: &[Key] = &[key!("自动"), key!("折射"), key!("毛玻璃"), key!("不透明")];

use At::{App, Own};
use Kind::{Bands, Button, Enter, File, Ink, List, Pick, Said, Sample, Step, Switch};

/// 快捷键那一页的内容由 `keys.rs` 给。
pub const KEYS: usize = 6;

pub const TABS: &[Tab] = &[
    Tab {
        name: key!("通用"),
        groups: &[
            Group {
                name: key!("外观"),
                rows: &[
                    row("lang", key!("语言"), Key("Language"), List),
                    row(
                        "theme",
                        key!("主题"),
                        Key(""),
                        Pick(
                            &[key!("跟随系统"), key!("浅色"), key!("深色")],
                            Own(|s| &mut s.theme),
                        ),
                    ),
                    row(
                        "mica",
                        key!("窗口透明效果"),
                        key!("窗口背景透出桌面颜色。重新启动 Ariadne 后生效"),
                        Switch(Own(|s| &mut s.mica)),
                    ),
                    row(
                        "panes",
                        key!("玻璃效果"),
                        key!("按钮、菜单和面板的材质"),
                        Pick(PANES, Own(|s| &mut s.panes)),
                    ),
                    row(
                        "moves",
                        key!("界面动画"),
                        key!(
                            "切换页面和打开菜单时显示过渡动画。Windows 的动画效果关闭时始终不显示"
                        ),
                        Switch(Own(|s| &mut s.moves)),
                    ),
                    row(
                        "hints",
                        key!("显示按钮提示"),
                        key!("鼠标悬停时显示按钮的功能和快捷键"),
                        Switch(Own(|s| &mut s.hints)),
                    ),
                ],
            },
            Group {
                name: key!("窗口"),
                rows: &[
                    row(
                        "window",
                        key!("启动时的窗口大小"),
                        Key(""),
                        Pick(
                            &[key!("上次的大小"), key!("默认大小")],
                            Own(|s| &mut s.window),
                        ),
                    ),
                    row(
                        "top",
                        key!("窗口置顶"),
                        key!("使窗口始终位于其他窗口之前"),
                        Pick(
                            &[key!("选项", "关闭"), key!("播放视频时"), key!("始终")],
                            Own(|s| &mut s.top),
                        ),
                    ),
                    row(
                        "single",
                        key!("打开新文件时"),
                        key!("从资源管理器打开文件时的行为"),
                        Pick(
                            &[key!("新建窗口"), key!("使用现有窗口")],
                            Own(|s| &mut s.single),
                        ),
                    ),
                    row(
                        "hide",
                        key!("自动隐藏控件"),
                        key!("全屏、放映和播放视频时，鼠标静止后的等待时间"),
                        Pick(
                            &[
                                key!("1 秒"),
                                key!("2 秒"),
                                key!("3 秒"),
                                key!("5 秒"),
                                key!("10 秒"),
                            ],
                            Own(|s| &mut s.hide),
                        ),
                    ),
                ],
            },
            Group {
                name: key!("文件切换"),
                rows: &[
                    row(
                        "sort",
                        key!("排序方式"),
                        Key(""),
                        Pick(
                            &[
                                key!("名称"),
                                key!("修改时间（从新到旧）"),
                                key!("大小（从大到小）"),
                                key!("类型"),
                            ],
                            Own(|s| &mut s.sort),
                        ),
                    ),
                    row(
                        "around",
                        key!("切换范围"),
                        key!("仅同类文件：浏览图片时只切换图片，播放视频时只切换视频"),
                        Pick(
                            &[key!("所有支持的文件"), key!("仅同类文件")],
                            Own(|s| &mut s.around),
                        ),
                    ),
                    row(
                        "wrap",
                        key!("循环切换"),
                        key!("在最后一个文件之后返回第一个文件"),
                        Switch(Own(|s| &mut s.wrap)),
                    ),
                ],
            },
            Group {
                name: key!("文件关联"),
                rows: &[
                    row(
                        "opens",
                        key!("注册文件关联"),
                        key!(
                            "在 Windows 注册表中注册，将 Ariadne 添加到“打开方式”菜单。关闭后移除所有注册信息"
                        ),
                        Switch(App),
                    ),
                    row(
                        "opens_video",
                        key!("视频"),
                        key!("mp4、mkv、mov、avi、ts、rmvb 等"),
                        Enter,
                    ),
                    row(
                        "opens_sound",
                        key!("音乐和 MIDI"),
                        key!("mp3、flac、m4a、wav、ape、mid 等，包括播放列表"),
                        Enter,
                    ),
                    row(
                        "opens_picture",
                        key!("图片"),
                        key!("jpg、png、webp、heic、gif、svg、psd、相机 RAW 等"),
                        Enter,
                    ),
                    row(
                        "opens_paper",
                        key!("文档和电子书"),
                        key!("PDF、Word、Excel、PowerPoint、epub、mobi、djvu 等"),
                        Enter,
                    ),
                    row(
                        "opens_text",
                        key!("文本和数据"),
                        key!("txt、md、csv、json、html、sqlite 等"),
                        Enter,
                    ),
                    row(
                        "opens_special",
                        key!("三维模型、图纸、地图和专业数据"),
                        key!("stl、step、dwg、ttf、shp、gpx、dcm、fits 等"),
                        Enter,
                    ),
                    row(
                        "opens_pick",
                        key!("设为默认应用"),
                        key!(
                            "默认应用须由用户在 Windows 设置中指定。请在打开的页面中为所需格式选择 Ariadne"
                        ),
                        Button(key!("打开 Windows 设置…")),
                    ),
                ],
            },
            Group {
                name: key!("设置", "编辑"),
                rows: &[row(
                    "editors",
                    key!("编辑软件"),
                    key!("Ariadne 不修改文件。单击“编辑”按钮时，将使用此处指定的软件打开当前文件"),
                    Enter,
                )],
            },
            Group {
                name: key!("历史记录"),
                rows: &[
                    row(
                        "remember",
                        key!("记住浏览和播放位置"),
                        key!("同时保存所选的字幕和音轨。记录仅保存在本机，不包含文件名"),
                        Switch(Own(|s| &mut s.remember)),
                    ),
                    row("forget", key!("清除记录"), Key(""), Button(key!("清除"))),
                ],
            },
        ],
    },
    Tab {
        name: key!("设置", "播放"),
        groups: &[
            Group {
                name: key!("播放行为"),
                rows: &[
                    row(
                        "autoplay",
                        key!("打开视频后自动播放"),
                        Key(""),
                        Switch(Own(|s| &mut s.autoplay)),
                    ),
                    row(
                        "resume",
                        key!("未播放完的文件"),
                        Key(""),
                        Pick(
                            &[key!("从上次位置继续"), key!("从头播放")],
                            Own(|s| &mut s.resume),
                        ),
                    ),
                    row(
                        "after",
                        key!("视频播放结束后"),
                        key!("播放列表始终自动播放下一个文件"),
                        Pick(
                            &[key!("停止"), key!("播放下一个文件"), key!("重复播放")],
                            Own(|s| &mut s.after),
                        ),
                    ),
                    row(
                        "keep_speed",
                        key!("记住播放速度"),
                        key!("下次启动时沿用当前的播放速度"),
                        Switch(Own(|s| &mut s.keep_speed)),
                    ),
                    row(
                        "pause_hidden",
                        key!("最小化时暂停视频"),
                        Key(""),
                        Switch(Own(|s| &mut s.pause_hidden)),
                    ),
                    row(
                        "awake",
                        key!("播放时保持唤醒"),
                        key!("播放视频和放映时不关闭屏幕，播放音乐时不进入睡眠"),
                        Switch(Own(|s| &mut s.awake)),
                    ),
                    row(
                        "panel",
                        key!("系统媒体控件"),
                        key!("响应键盘上的媒体键，并在系统媒体面板和锁定屏幕上显示正在播放的内容"),
                        Switch(Own(|s| &mut s.panel)),
                    ),
                ],
            },
            Group {
                name: key!("操作"),
                rows: &[
                    row(
                        "step",
                        key!("快进和快退的步长"),
                        Key(""),
                        Pick(
                            &[
                                key!("3 秒"),
                                key!("5 秒"),
                                key!("10 秒"),
                                key!("15 秒"),
                                key!("30 秒"),
                                key!("1 分钟"),
                            ],
                            Own(|s| &mut s.step),
                        ),
                    ),
                    row(
                        "video_wheel",
                        key!("在画面上滚动滚轮"),
                        Key(""),
                        Pick(
                            &[key!("调节音量"), key!("快进和快退")],
                            Own(|s| &mut s.video_wheel),
                        ),
                    ),
                    row(
                        "click",
                        key!("单击画面"),
                        Key(""),
                        Pick(&[key!("播放/暂停"), key!("无操作")], Own(|s| &mut s.click)),
                    ),
                    row(
                        "double",
                        key!("双击画面"),
                        Key(""),
                        Pick(
                            &[key!("全屏"), key!("播放/暂停"), key!("无操作")],
                            Own(|s| &mut s.double),
                        ),
                    ),
                ],
            },
            Group {
                name: key!("画面"),
                rows: &[
                    row("look_sample", Key(""), Key(""), Sample),
                    row(
                        "fill",
                        key!("画面与窗口比例不同时"),
                        Key(""),
                        Pick(
                            &[key!("保留黑边"), key!("裁剪以填满窗口")],
                            Own(|s| &mut s.fill),
                        ),
                    ),
                    row(
                        "bright",
                        key!("亮度"),
                        Key(""),
                        Step(LOOKS, Own(|s| &mut s.bright)),
                    ),
                    row(
                        "contrast",
                        key!("对比度"),
                        Key(""),
                        Step(LOOKS, Own(|s| &mut s.contrast)),
                    ),
                    row(
                        "vivid",
                        key!("饱和度"),
                        Key(""),
                        Step(LOOKS, Own(|s| &mut s.vivid)),
                    ),
                    row(
                        "hdr",
                        key!("HDR 输出"),
                        key!(
                            "在 HDR 显示器上呈现完整的亮度范围，同时适用于照片。关闭后按标准动态范围显示"
                        ),
                        Switch(Own(|s| &mut s.hdr)),
                    ),
                    row(
                        "deinterlace",
                        key!("反交错"),
                        key!("消除隔行扫描视频在运动时出现的横纹。下次打开视频时生效"),
                        Switch(Own(|s| &mut s.deinterlace)),
                    ),
                    row(
                        "gpu",
                        key!("硬件解码"),
                        key!(
                            "使用显卡解码以降低功耗、提高流畅度。画面异常时可尝试关闭。下次打开视频时生效"
                        ),
                        Switch(Own(|s| &mut s.gpu)),
                    ),
                    row(
                        "vsr",
                        key!("RTX 视频超分"),
                        key!(
                            "放大播放视频时由 NVIDIA RTX 显卡重建细节，功耗会随之增加。是否生效可在信息面板中查看"
                        ),
                        Switch(Own(|s| &mut s.vsr)),
                    ),
                ],
            },
        ],
    },
    Tab {
        name: key!("声音"),
        groups: &[
            Group {
                name: key!("输出"),
                rows: &[
                    row("device", key!("输出设备"), Key(""), List),
                    row(
                        "balance",
                        key!("声道平衡"),
                        Key(""),
                        Step(
                            Span {
                                from: -100,
                                to: 100,
                                by: 5,
                                usual: 0,
                                say: sides,
                            },
                            Own(|s| &mut s.balance),
                        ),
                    ),
                    row(
                        "mono",
                        key!("合并为单声道"),
                        key!("将左右声道混合输出，适合使用单侧耳机时"),
                        Switch(Own(|s| &mut s.mono)),
                    ),
                ],
            },
            Group {
                name: key!("音量"),
                rows: &[
                    row(
                        "volume_step",
                        key!("音量调节步长"),
                        key!("方向键和滚轮每次调节的幅度"),
                        Pick(
                            &[Key("1%"), Key("2%"), Key("5%"), Key("10%")],
                            Own(|s| &mut s.volume_step),
                        ),
                    ),
                    row(
                        "volume_most",
                        key!("最大音量"),
                        key!("超过 100% 时放大音量，适合音量过小的文件。峰值会自动限制，避免失真"),
                        Pick(
                            &[Key("100%"), Key("150%"), Key("200%")],
                            Own(|s| &mut s.volume_most),
                        ),
                    ),
                    row(
                        "level",
                        key!("音量均衡"),
                        key!("统一不同文件的响度"),
                        Pick(
                            &[key!("选项", "关闭"), key!("按文件"), key!("按专辑")],
                            Own(|s| &mut s.level),
                        ),
                    ),
                    row(
                        "measure",
                        key!("实时测量响度"),
                        key!("用于未包含响度信息的文件"),
                        Switch(Own(|s| &mut s.measure)),
                    ),
                    row(
                        "speech",
                        key!("人声增强"),
                        key!("提高对白音量，抑制突发的响声"),
                        Pick(
                            &[
                                key!("选项", "关闭"),
                                key!("弱"),
                                key!("强弱", "中"),
                                key!("强"),
                            ],
                            Own(|s| &mut s.speech),
                        ),
                    ),
                ],
            },
            Group {
                name: key!("均衡器"),
                rows: &[
                    row(
                        "eq",
                        key!("启用均衡器"),
                        Key(""),
                        Switch(Own(|s| &mut s.eq)),
                    ),
                    row("preset", key!("预设"), Key(""), List),
                    row("bands", Key(""), Key(""), Bands),
                ],
            },
            Group {
                name: key!("音轨"),
                rows: &[row(
                    "voice",
                    key!("首选音轨语言"),
                    key!("没有匹配的语言时使用文件的默认音轨。对单个文件手动选择的音轨优先"),
                    List,
                )],
            },
            Group {
                name: key!("音乐"),
                rows: &[
                    row(
                        "order",
                        key!("播放顺序"),
                        Key(""),
                        Pick(
                            &[
                                key!("顺序播放"),
                                key!("列表循环"),
                                key!("单曲循环"),
                                key!("随机"),
                            ],
                            App,
                        ),
                    ),
                    row(
                        "lyric_size",
                        key!("歌词字号"),
                        Key(""),
                        Pick(
                            &[key!("小"), key!("大小", "中"), key!("大"), key!("特大")],
                            Own(|s| &mut s.lyric_size),
                        ),
                    ),
                    row(
                        "lyric_words",
                        key!("逐字显示歌词"),
                        key!("仅适用于包含逐字时间信息的歌词"),
                        Switch(Own(|s| &mut s.lyric_words)),
                    ),
                    row(
                        "lyric_more",
                        key!("显示歌词翻译"),
                        Key(""),
                        Switch(Own(|s| &mut s.lyric_more)),
                    ),
                    row(
                        "lyric_sound",
                        key!("显示歌词发音"),
                        key!("歌词文件提供的罗马字、拼音等"),
                        Switch(Own(|s| &mut s.lyric_sound)),
                    ),
                    row(
                        "soundfont",
                        key!("MIDI 音色库"),
                        key!(
                            "未选择时使用内置的 MuseScore General。支持 SoundFont 文件（SF2、SF3），下次打开 MIDI 文件时生效"
                        ),
                        File,
                    ),
                ],
            },
        ],
    },
    Tab {
        name: key!("字幕"),
        groups: &[
            Group {
                name: key!("显示"),
                rows: &[
                    row("subs", key!("显示字幕"), Key(""), Switch(App)),
                    row(
                        "sub_lang",
                        key!("首选字幕语言"),
                        key!("没有匹配的语言时，依次使用界面语言的字幕和文件的默认字幕"),
                        List,
                    ),
                    row(
                        "sub_ass",
                        key!("ASS 特效字幕"),
                        key!("包含字体、颜色和动画的字幕"),
                        Pick(
                            &[key!("使用原有样式"), key!("使用以下样式")],
                            Own(|s| &mut s.sub_ass),
                        ),
                    ),
                ],
            },
            Group {
                name: key!("样式"),
                rows: &[
                    row("sub_sample", Key(""), Key(""), Sample),
                    row("sub_font", key!("字体"), Key(""), List),
                    row(
                        "sub_size",
                        key!("大小"),
                        Key(""),
                        Step(
                            Span {
                                from: 50,
                                to: 250,
                                by: 10,
                                usual: 100,
                                say: percent,
                            },
                            App,
                        ),
                    ),
                    row(
                        "sub_bold",
                        key!("粗细"),
                        Key(""),
                        Pick(
                            &[key!("细"), key!("粗细", "中"), key!("粗")],
                            Own(|s| &mut s.sub_bold),
                        ),
                    ),
                    row(
                        "sub_color",
                        key!("颜色"),
                        key!("字幕自带的颜色优先"),
                        Ink(&INKS, Own(|s| &mut s.sub_color)),
                    ),
                    row(
                        "sub_edge",
                        key!("描边"),
                        Key(""),
                        Pick(
                            &[key!("无"), key!("细"), key!("粗细", "中"), key!("粗")],
                            Own(|s| &mut s.sub_edge),
                        ),
                    ),
                    row(
                        "sub_back",
                        key!("背景"),
                        Key(""),
                        Pick(
                            &[key!("无"), key!("半透明"), key!("黑色")],
                            Own(|s| &mut s.sub_back),
                        ),
                    ),
                ],
            },
            Group {
                name: key!("位置"),
                rows: &[
                    row(
                        "sub_margin",
                        key!("与底边的距离"),
                        key!("占画面高度的百分比"),
                        Step(
                            Span {
                                from: 0,
                                to: 40,
                                by: 1,
                                usual: 5,
                                say: percent,
                            },
                            Own(|s| &mut s.sub_margin),
                        ),
                    ),
                    row(
                        "sub_place",
                        key!("画面下方有黑边时"),
                        key!("不影响图形字幕（如蓝光字幕）和使用原有样式的 ASS 字幕"),
                        Pick(
                            &[key!("显示在画面内"), key!("显示在黑边上")],
                            Own(|s| &mut s.sub_place),
                        ),
                    ),
                ],
            },
        ],
    },
    Tab {
        name: key!("图片"),
        groups: &[
            Group {
                name: key!("初始大小"),
                rows: &[
                    row(
                        "photo_fit",
                        key!("图片大于窗口时"),
                        Key(""),
                        Pick(
                            &[key!("适应窗口"), key!("原始大小")],
                            Own(|s| &mut s.photo_fit),
                        ),
                    ),
                    row(
                        "photo_grow",
                        key!("图片小于窗口时"),
                        Key(""),
                        Pick(
                            &[key!("原始大小"), key!("放大至窗口")],
                            Own(|s| &mut s.photo_grow),
                        ),
                    ),
                    row(
                        "photo_long",
                        key!("长图适合宽度"),
                        key!("高度远大于宽度的图片从顶部开始显示，使用滚轮上下滚动"),
                        Switch(Own(|s| &mut s.photo_long)),
                    ),
                    row(
                        "photo_keep",
                        key!("切换图片时保持缩放位置"),
                        key!("便于对比多张相似照片的同一区域"),
                        Switch(Own(|s| &mut s.photo_keep)),
                    ),
                    row(
                        "gif",
                        key!("动态图片"),
                        Key(""),
                        Pick(
                            &[
                                key!("按文件设定的次数"),
                                key!("始终循环"),
                                key!("不自动播放"),
                            ],
                            Own(|s| &mut s.gif),
                        ),
                    ),
                    row("strip", key!("显示胶片条"), Key(""), Switch(App)),
                ],
            },
            Group {
                name: key!("操作"),
                rows: &[
                    row(
                        "photo_wheel",
                        key!("滚轮和上下方向键"),
                        key!("按住 Ctrl 滚动始终为缩放"),
                        Pick(
                            &[key!("缩放"), key!("切换图片")],
                            Own(|s| &mut s.photo_wheel),
                        ),
                    ),
                    row(
                        "zoom",
                        key!("缩放步长"),
                        Key(""),
                        Pick(
                            &[Key("10%"), Key("25%"), Key("50%"), Key("100%")],
                            Own(|s| &mut s.zoom),
                        ),
                    ),
                ],
            },
            Group {
                name: key!("显示"),
                rows: &[
                    row(
                        "backdrop",
                        key!("透明区域的背景"),
                        key!("内容与所选背景颜色相近时，自动改用对比明显的背景"),
                        Pick(
                            &[
                                key!("浅灰"),
                                key!("白色"),
                                key!("深灰"),
                                key!("黑色"),
                                key!("棋盘格"),
                                key!("无"),
                            ],
                            Own(|s| &mut s.backdrop),
                        ),
                    ),
                    row(
                        "pixels",
                        key!("放大时保留像素边缘"),
                        key!("关闭后使用平滑插值"),
                        Switch(Own(|s| &mut s.pixels)),
                    ),
                ],
            },
            Group {
                name: key!("放映"),
                rows: &[
                    row(
                        "hold",
                        key!("每张停留时间"),
                        Key(""),
                        Pick(
                            &[
                                key!("2 秒"),
                                key!("3 秒"),
                                key!("5 秒"),
                                key!("8 秒"),
                                key!("10 秒"),
                                key!("15 秒"),
                                key!("30 秒"),
                                key!("1 分钟"),
                            ],
                            Own(|s| &mut s.hold),
                        ),
                    ),
                    row(
                        "shuffle",
                        key!("放映顺序"),
                        Key(""),
                        Pick(&[key!("顺序播放"), key!("随机")], Own(|s| &mut s.shuffle)),
                    ),
                    row(
                        "show_end",
                        key!("放映到最后一张后"),
                        Key(""),
                        Pick(
                            &[key!("重新开始"), key!("结束放映")],
                            Own(|s| &mut s.show_end),
                        ),
                    ),
                ],
            },
            Group {
                name: key!("三维模型"),
                rows: &[row(
                    "spin",
                    key!("打开后自动旋转"),
                    Key(""),
                    Switch(Own(|s| &mut s.spin)),
                )],
            },
        ],
    },
    Tab {
        name: key!("文档和电子书"),
        groups: &[
            Group {
                name: key!("文档"),
                rows: &[
                    row("paper_flow", key!("翻页方式"), Key(""), Pick(FLOWS, App)),
                    row(
                        "paper_fit",
                        key!("页面缩放"),
                        Key(""),
                        Pick(&[key!("适合宽度"), key!("适合整页")], App),
                    ),
                    row(
                        "paper_tone",
                        key!("页面颜色"),
                        Key(""),
                        Pick(&TONES_PAPER, App),
                    ),
                    row(
                        "changes",
                        key!("修订"),
                        Key(""),
                        Pick(
                            &[key!("显示最终版本"), key!("显示修订标记")],
                            Own(|s| &mut s.changes),
                        ),
                    ),
                    row(
                        "obey_pdf",
                        key!("遵守 PDF 的复制限制"),
                        key!("启用后，无法从禁止复制的 PDF 中复制文字"),
                        Switch(Own(|s| &mut s.obey_pdf)),
                    ),
                    row(
                        "caret",
                        key!("光标浏览"),
                        key!("在页面中显示光标，使用方向键移动，按住 Shift 键选择文字"),
                        Pick(
                            &[key!("使用屏幕阅读器时"), key!("始终"), key!("从不")],
                            Own(|s| &mut s.caret),
                        ),
                    ),
                ],
            },
            Group {
                name: key!("电子书和小说"),
                rows: &[
                    row("book_flow", key!("翻页方式"), Key(""), Pick(FLOWS, App)),
                    row(
                        "book_letters",
                        key!("字号"),
                        Key(""),
                        Step(
                            Span {
                                from: 60,
                                to: 260,
                                by: 10,
                                usual: 100,
                                say: percent,
                            },
                            App,
                        ),
                    ),
                    row(
                        "book_font",
                        key!("字体"),
                        key!("选择其他字体后，将应用于所有书籍"),
                        List,
                    ),
                    row(
                        "book_line",
                        key!("行距"),
                        Key(""),
                        Pick(
                            &[key!("紧凑"), key!("标准"), key!("宽"), key!("特宽")],
                            Own(|s| &mut s.book_line),
                        ),
                    ),
                    row(
                        "book_margin",
                        key!("页边距"),
                        Key(""),
                        Pick(
                            &[key!("窄"), key!("标准"), key!("宽")],
                            Own(|s| &mut s.book_margin),
                        ),
                    ),
                    row("book_tone", key!("页面颜色"), Key(""), Pick(TONES, App)),
                ],
            },
            Group {
                name: key!("代码和日志"),
                rows: &[
                    row(
                        "code_color",
                        key!("语法高亮"),
                        Key(""),
                        Switch(Own(|s| &mut s.code_color)),
                    ),
                    row(
                        "code_numbers",
                        key!("显示行号"),
                        Key(""),
                        Switch(Own(|s| &mut s.code_numbers)),
                    ),
                    row(
                        "code_wrap",
                        key!("自动换行"),
                        key!("关闭后可横向滚动查看"),
                        Switch(Own(|s| &mut s.code_wrap)),
                    ),
                    row(
                        "code_tab",
                        key!("制表符宽度"),
                        Key(""),
                        Pick(&[Key("2"), Key("4"), Key("8")], Own(|s| &mut s.code_tab)),
                    ),
                    row("text_tone", key!("背景颜色"), Key(""), Pick(TONES, App)),
                ],
            },
            Group {
                name: key!("所有文档"),
                rows: &[
                    row(
                        "smooth",
                        key!("平滑滚动"),
                        key!("关闭后按固定步长滚动"),
                        Switch(Own(|s| &mut s.smooth)),
                    ),
                    row(
                        "links",
                        key!("打开网址链接"),
                        key!("选择“按住 Ctrl 单击”可避免误操作"),
                        Pick(
                            &[key!("单击"), key!("按住 Ctrl 单击")],
                            Own(|s| &mut s.links),
                        ),
                    ),
                ],
            },
        ],
    },
    Tab {
        name: key!("快捷键"),
        groups: &[],
    },
    Tab {
        name: key!("关于"),
        groups: &[
            Group {
                name: Key("Ariadne"),
                rows: &[
                    row("version", key!("版本"), Key(""), Said),
                    row(
                        "update",
                        key!("检查更新"),
                        Key(""),
                        Button(key!("立即检查")),
                    ),
                    row(
                        "updates",
                        key!("自动检查更新"),
                        key!("每天最多一次，仅向 GitHub 查询最新版本号，不会自动下载或安装"),
                        Switch(Own(|s| &mut s.updates)),
                    ),
                    row(
                        "home",
                        key!("项目主页"),
                        key!("源代码、文档和问题反馈。以 GPL-3.0 许可证发布"),
                        Button(key!("打开")),
                    ),
                    row(
                        "sounds",
                        key!("内置 MIDI 音色库"),
                        key!(
                            "MuseScore General 0.2，以 MIT 许可证发布。© Frank Wen、Michael Cowgill、S. Christian Collins、Ethan Winer、Michael Schorsch"
                        ),
                        Button(key!("查看许可证")),
                    ),
                ],
            },
            Group {
                name: key!("反馈"),
                rows: &[
                    row(
                        "report",
                        key!("反馈问题"),
                        key!(
                            "在浏览器中打开 GitHub 的反馈页面，自动填写版本和系统版本，不附带任何文件"
                        ),
                        Button(key!("打开")),
                    ),
                    row(
                        "crashes",
                        key!("崩溃记录"),
                        Key(""),
                        Button(key!("打开文件夹")),
                    ),
                ],
            },
            Group {
                name: key!("数据"),
                rows: &[
                    row(
                        "folder",
                        key!("数据文件夹"),
                        key!("用于保存设置、历史记录和崩溃记录。Ariadne 不会修改所打开的文件"),
                        Button(key!("打开文件夹")),
                    ),
                    row(
                        "reset",
                        key!("恢复默认设置"),
                        key!("重置所有设置并移除文件关联。历史记录不受影响"),
                        Button(key!("恢复")),
                    ),
                ],
            },
        ],
    },
];

/// 文档平常就是白纸，不跟着界面变。
const TONES_PAPER: [Key; 3] = [key!("白色"), key!("米黄"), key!("夜间")];

const LOOKS: Span = Span {
    from: -50,
    to: 50,
    by: 5,
    usual: 0,
    say: signed,
};

/// 所有的项。
pub fn rows() -> impl Iterator<Item = &'static Row> {
    TABS.iter()
        .flat_map(|t| t.groups)
        .flat_map(|g| g.rows.iter())
}

pub fn find(id: &str) -> Option<&'static Row> {
    rows().find(|r| r.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_row_has_its_own_id() {
        let mut seen = HashSet::new();
        for r in rows() {
            assert!(seen.insert(r.id), "{} 重复了", r.id);
        }
        assert_eq!(TABS[KEYS].name.text(), "快捷键");
    }

    /// 每一项都真的改到自己那个数上，没有接错线的。
    #[test]
    fn rows_change_different_things() {
        let mut seen: Vec<Settings> = vec![Settings::default()];
        for r in rows() {
            let mut s = Settings::default();
            match &r.kind {
                Kind::Switch(At::Own(f)) => {
                    let v = f(&mut s);
                    *v = !*v;
                }
                Kind::Pick(_, At::Own(f)) | Kind::Ink(_, At::Own(f)) => {
                    let v = f(&mut s);
                    *v = u8::from(*v == 0);
                }
                Kind::Step(_, At::Own(f)) => *f(&mut s) += 1,
                _ => continue,
            }
            assert!(!seen.contains(&s), "{} 改的不是自己的", r.id);
            seen.push(s);
        }
    }

    /// 名字和数值要一样多，平常的那一档也要在里面。
    #[test]
    fn names_match_values() {
        let names = |id: &str| match &find(id).unwrap().kind {
            Kind::Pick(n, _) => n.len(),
            Kind::Ink(n, _) => n.len(),
            _ => 0,
        };
        for (id, n) in [
            ("hide", HIDE.len()),
            ("step", STEPS.len()),
            ("volume_step", VOLUME_STEPS.len()),
            ("volume_most", VOLUME_MOST.len()),
            ("speech", SPEECH.len() + 1),
            ("lyric_size", LYRICS.len()),
            ("sub_bold", WEIGHTS.len()),
            ("sub_edge", EDGES.len()),
            ("sub_color", INKS.len()),
            ("zoom", ZOOMS.len()),
            ("hold", HOLDS.len()),
            ("book_line", LINES.len()),
            ("book_margin", MARGINS.len()),
            ("code_tab", TABS_WIDE.len()),
            ("backdrop", BACKDROPS.len()),
        ] {
            assert_eq!(names(id), n, "{id}");
        }
        assert_eq!(
            [
                under(0, None),
                under(0, Some(true)),
                under(3, Some(false)),
                under(3, Some(true)),
                under(CHECKER, Some(true)),
            ],
            [
                Some(0xf2f2f2),
                Some(0x3a3a3a),
                Some(0xf2f2f2),
                Some(0),
                None
            ]
        );
        let s = Settings::default();
        assert_eq!(s.clone().tidied(), s);
        assert_eq!(s.step().as_secs(), 5);
        assert_eq!(s.hold().as_secs(), 5);
        assert_eq!(s.hide().as_secs(), 2);
        assert_eq!(
            s.sound(),
            SoundSettings {
                levelling: Levelling {
                    measure: true,
                    ..Levelling::default()
                },
                ..SoundSettings::default()
            }
        );
    }

    /// 两个窗口各改各的，后存的不把先存的盖掉。
    #[test]
    fn two_windows_do_not_undo_each_other() {
        let start = Settings::default();
        let theirs = Settings {
            theme: 2,
            ..start.clone()
        };
        let mine = Settings {
            step: 3,
            ..start.clone()
        };
        let all = merged(fields(&theirs), Some(&fields(&start)), &fields(&mine));
        let all: Settings = serde_json::from_value(Value::Object(all)).unwrap();
        assert_eq!((all.theme, all.step), (2, 3));
        // 还没有这个文件时，写全。
        assert_eq!(merged(Map::new(), None, &fields(&mine)), fields(&mine));
    }

    #[test]
    fn broken_files_do_not_break_the_program() {
        let read = |t: &str| {
            serde_json::from_str::<Settings>(t)
                .unwrap_or_default()
                .tidied()
        };
        // 以前的版本没有的项用默认的，不认识的项不管。
        let s = read(r#"{"step": 3, "后来的": 1}"#);
        assert_eq!((s.step, s.gpu), (3, true));
        let s = read(r#"{"step": 200, "balance": 9000, "speed": 0.0}"#);
        assert_eq!((s.step().as_secs(), s.balance, s.speed), (60, 100, 1.0));
        assert_eq!(read("[]"), Settings::default());
    }
}
