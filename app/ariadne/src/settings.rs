//! 设置：每一项叫什么、有哪些选法、平时是什么样，全在 [`TABS`] 这张表里；界面照着表画。
//!
//! 存在 `%LOCALAPPDATA%\Ariadne\settings.json`。别的地方要用就问 [`now`]，拿到的是一份快照。
//! 有几项（字幕开关、怎么翻页……）在用的时候也能随手改，它们和文件记录一起存在 `memory.rs`，
//! 表里写成 [`At::App`]，由 `app/options.rs` 去读写，不另存一份。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};
use std::time::Duration;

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
    /// 0 跟随系统，1 浅色，2 深色。
    pub theme: u8,
    pub mica: bool,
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
    /// MIDI 用的音色库；空的是自己找。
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
            theme: 0,
            mica: true,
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

            autoplay: true,
            resume: 0,
            after: 0,
            keep_speed: false,
            speed: 1.0,
            pause_hidden: false,
            awake: true,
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
pub const VOICES: [&str; 11] = [
    "", "cmn", "yue", "en", "ja", "ko", "fr", "de", "es", "ru", "it",
];
/// 先看哪种字幕；空的是片子自己标为默认的。
pub const SUBTITLES: [&str; 10] = ["hans", "hant", "en", "ja", "ko", "fr", "de", "es", "ru", ""];

/// 字幕的颜色。
pub const INKS: [u32; 6] = [0xffffff, 0xfff3a6, 0xffd84d, 0xa8e8ff, 0xb9f5b0, 0xcfcfcf];
/// 透明图片底下垫的颜色；最后两个是棋盘格和不垫。
pub const BACKDROPS: [u32; 6] = [0xf2f2f2, 0xffffff, 0x3a3a3a, 0x000000, 0, 0];
pub const CHECKER: u8 = 4;
pub const NOTHING: u8 = 5;

fn at<T: Copy>(list: &[T], i: u8) -> T {
    list[usize::from(i).min(list.len() - 1)]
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
        at(&SUBTITLES, self.sub_lang)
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
    Pick(&'static [&'static str], At<u8>),
    Step(Span, At<i32>),
    /// 一排颜色。
    Ink(&'static [u32], At<u8>),
    /// 有哪些可选要到时候才知道：声卡、字体、均衡器的预设。
    List,
    /// 选一个文件；没选就是自己找。
    File,
    Bands,
    Button(&'static str),
    /// 点进去另有一页。
    Enter,
    /// 一句话，不能改。
    Said,
    /// 照现在的样子画给人看。
    Sample,
}

pub struct Row {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub kind: Kind,
}

pub struct Group {
    pub name: &'static str,
    pub rows: &'static [Row],
}

pub struct Tab {
    pub name: &'static str,
    pub groups: &'static [Group],
}

const fn row(id: &'static str, name: &'static str, note: &'static str, kind: Kind) -> Row {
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
        0 => "默认".into(),
        1.. => format!("+{v}"),
        _ => format!("−{}", -v),
    }
}

fn sides(v: i32) -> String {
    match v {
        0 => "居中".into(),
        1.. => format!("右 {v}%"),
        _ => format!("左 {}%", -v),
    }
}

const TONES: &[&str] = &["跟随主题", "白色", "米黄", "夜间"];
const FLOWS: &[&str] = &["连续滚动", "单页", "双页"];

use At::{App, Own};
use Kind::{Bands, Button, Enter, File, Ink, List, Pick, Said, Sample, Step, Switch};

/// 快捷键那一页的内容由 `keys.rs` 给。
pub const KEYS: usize = 6;

pub const TABS: &[Tab] = &[
    Tab {
        name: "通用",
        groups: &[
            Group {
                name: "外观",
                rows: &[
                    row(
                        "theme",
                        "主题",
                        "",
                        Pick(&["跟随系统", "浅色", "深色"], Own(|s| &mut s.theme)),
                    ),
                    row(
                        "mica",
                        "窗口透明效果",
                        "窗口背景透出桌面颜色。重新启动 Ariadne 后生效",
                        Switch(Own(|s| &mut s.mica)),
                    ),
                    row(
                        "hints",
                        "显示按钮提示",
                        "鼠标悬停时显示按钮的功能和快捷键",
                        Switch(Own(|s| &mut s.hints)),
                    ),
                ],
            },
            Group {
                name: "窗口",
                rows: &[
                    row(
                        "window",
                        "启动时的窗口大小",
                        "",
                        Pick(&["上次的大小", "默认大小"], Own(|s| &mut s.window)),
                    ),
                    row(
                        "top",
                        "窗口置顶",
                        "使窗口始终位于其他窗口之前",
                        Pick(&["关闭", "播放视频时", "始终"], Own(|s| &mut s.top)),
                    ),
                    row(
                        "single",
                        "打开新文件时",
                        "从资源管理器打开文件时的行为",
                        Pick(&["新建窗口", "使用现有窗口"], Own(|s| &mut s.single)),
                    ),
                    row(
                        "hide",
                        "自动隐藏控件",
                        "全屏、放映和播放视频时，鼠标静止后的等待时间",
                        Pick(
                            &["1 秒", "2 秒", "3 秒", "5 秒", "10 秒"],
                            Own(|s| &mut s.hide),
                        ),
                    ),
                ],
            },
            Group {
                name: "文件切换",
                rows: &[
                    row(
                        "sort",
                        "排序方式",
                        "",
                        Pick(
                            &["名称", "修改时间（从新到旧）", "大小（从大到小）", "类型"],
                            Own(|s| &mut s.sort),
                        ),
                    ),
                    row(
                        "around",
                        "切换范围",
                        "仅同类文件：浏览图片时只切换图片，播放视频时只切换视频",
                        Pick(&["所有支持的文件", "仅同类文件"], Own(|s| &mut s.around)),
                    ),
                    row(
                        "wrap",
                        "循环切换",
                        "在最后一个文件之后返回第一个文件",
                        Switch(Own(|s| &mut s.wrap)),
                    ),
                ],
            },
            Group {
                name: "文件关联",
                rows: &[
                    row(
                        "opens",
                        "注册文件关联",
                        "在 Windows 注册表中注册，将 Ariadne 添加到“打开方式”菜单。关闭后移除所有注册信息",
                        Switch(App),
                    ),
                    row(
                        "opens_video",
                        "视频",
                        "mp4、mkv、mov、avi、ts、rmvb 等",
                        Enter,
                    ),
                    row(
                        "opens_sound",
                        "音乐和 MIDI",
                        "mp3、flac、m4a、wav、ape、mid 等，包括播放列表",
                        Enter,
                    ),
                    row(
                        "opens_picture",
                        "图片",
                        "jpg、png、webp、heic、gif、svg、psd、相机 RAW 等",
                        Enter,
                    ),
                    row(
                        "opens_paper",
                        "文档和电子书",
                        "PDF、Word、Excel、PowerPoint、epub、mobi、djvu 等",
                        Enter,
                    ),
                    row(
                        "opens_text",
                        "文本和数据",
                        "txt、md、csv、json、html、sqlite 等",
                        Enter,
                    ),
                    row(
                        "opens_special",
                        "三维模型、图纸、地图和专业数据",
                        "stl、step、dwg、ttf、shp、gpx、dcm、fits 等",
                        Enter,
                    ),
                    row(
                        "opens_pick",
                        "设为默认应用",
                        "默认应用须由用户在 Windows 设置中指定。请在打开的页面中为所需格式选择 Ariadne",
                        Button("打开 Windows 设置…"),
                    ),
                ],
            },
            Group {
                name: "编辑",
                rows: &[row(
                    "editors",
                    "编辑软件",
                    "Ariadne 不修改文件。单击“编辑”按钮时，将使用此处指定的软件打开当前文件",
                    Enter,
                )],
            },
            Group {
                name: "历史记录",
                rows: &[
                    row(
                        "remember",
                        "记住浏览和播放位置",
                        "同时保存所选的字幕和音轨。记录仅保存在本机，不包含文件名",
                        Switch(Own(|s| &mut s.remember)),
                    ),
                    row("forget", "清除记录", "", Button("清除")),
                ],
            },
        ],
    },
    Tab {
        name: "播放",
        groups: &[
            Group {
                name: "播放行为",
                rows: &[
                    row(
                        "autoplay",
                        "打开视频后自动播放",
                        "",
                        Switch(Own(|s| &mut s.autoplay)),
                    ),
                    row(
                        "resume",
                        "未播放完的文件",
                        "",
                        Pick(&["从上次位置继续", "从头播放"], Own(|s| &mut s.resume)),
                    ),
                    row(
                        "after",
                        "视频播放结束后",
                        "播放列表始终自动播放下一个文件",
                        Pick(
                            &["停止", "播放下一个文件", "重复播放"],
                            Own(|s| &mut s.after),
                        ),
                    ),
                    row(
                        "keep_speed",
                        "记住播放速度",
                        "下次启动时沿用当前的播放速度",
                        Switch(Own(|s| &mut s.keep_speed)),
                    ),
                    row(
                        "pause_hidden",
                        "最小化时暂停视频",
                        "",
                        Switch(Own(|s| &mut s.pause_hidden)),
                    ),
                    row(
                        "awake",
                        "播放时保持唤醒",
                        "播放视频和放映时不关闭屏幕，播放音乐时不进入睡眠",
                        Switch(Own(|s| &mut s.awake)),
                    ),
                ],
            },
            Group {
                name: "操作",
                rows: &[
                    row(
                        "step",
                        "快进和快退的步长",
                        "",
                        Pick(
                            &["3 秒", "5 秒", "10 秒", "15 秒", "30 秒", "1 分钟"],
                            Own(|s| &mut s.step),
                        ),
                    ),
                    row(
                        "video_wheel",
                        "在画面上滚动滚轮",
                        "",
                        Pick(&["调节音量", "快进和快退"], Own(|s| &mut s.video_wheel)),
                    ),
                    row(
                        "click",
                        "单击画面",
                        "",
                        Pick(&["播放/暂停", "无操作"], Own(|s| &mut s.click)),
                    ),
                    row(
                        "double",
                        "双击画面",
                        "",
                        Pick(&["全屏", "播放/暂停", "无操作"], Own(|s| &mut s.double)),
                    ),
                ],
            },
            Group {
                name: "画面",
                rows: &[
                    row("look_sample", "", "", Sample),
                    row(
                        "fill",
                        "画面与窗口比例不同时",
                        "",
                        Pick(&["保留黑边", "裁剪以填满窗口"], Own(|s| &mut s.fill)),
                    ),
                    row("bright", "亮度", "", Step(LOOKS, Own(|s| &mut s.bright))),
                    row(
                        "contrast",
                        "对比度",
                        "",
                        Step(LOOKS, Own(|s| &mut s.contrast)),
                    ),
                    row("vivid", "饱和度", "", Step(LOOKS, Own(|s| &mut s.vivid))),
                    row(
                        "hdr",
                        "HDR 输出",
                        "在 HDR 显示器上呈现完整的亮度范围，同时适用于照片。关闭后按标准动态范围显示",
                        Switch(Own(|s| &mut s.hdr)),
                    ),
                    row(
                        "deinterlace",
                        "反交错",
                        "消除隔行扫描视频在运动时出现的横纹。下次打开视频时生效",
                        Switch(Own(|s| &mut s.deinterlace)),
                    ),
                    row(
                        "gpu",
                        "硬件解码",
                        "使用显卡解码以降低功耗、提高流畅度。画面异常时可尝试关闭。下次打开视频时生效",
                        Switch(Own(|s| &mut s.gpu)),
                    ),
                ],
            },
        ],
    },
    Tab {
        name: "声音",
        groups: &[
            Group {
                name: "输出",
                rows: &[
                    row("device", "输出设备", "", List),
                    row(
                        "balance",
                        "声道平衡",
                        "",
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
                        "合并为单声道",
                        "将左右声道混合输出，适合使用单侧耳机时",
                        Switch(Own(|s| &mut s.mono)),
                    ),
                ],
            },
            Group {
                name: "音量",
                rows: &[
                    row(
                        "volume_step",
                        "音量调节步长",
                        "方向键和滚轮每次调节的幅度",
                        Pick(&["1%", "2%", "5%", "10%"], Own(|s| &mut s.volume_step)),
                    ),
                    row(
                        "volume_most",
                        "最大音量",
                        "超过 100% 时放大音量，适合音量过小的文件。峰值会自动限制，避免失真",
                        Pick(&["100%", "150%", "200%"], Own(|s| &mut s.volume_most)),
                    ),
                    row(
                        "level",
                        "音量均衡",
                        "统一不同文件的响度",
                        Pick(&["关闭", "按文件", "按专辑"], Own(|s| &mut s.level)),
                    ),
                    row(
                        "measure",
                        "实时测量响度",
                        "用于未包含响度信息的文件",
                        Switch(Own(|s| &mut s.measure)),
                    ),
                    row(
                        "speech",
                        "人声增强",
                        "提高对白音量，抑制突发的响声",
                        Pick(&["关闭", "弱", "中", "强"], Own(|s| &mut s.speech)),
                    ),
                ],
            },
            Group {
                name: "均衡器",
                rows: &[
                    row("eq", "启用均衡器", "", Switch(Own(|s| &mut s.eq))),
                    row("preset", "预设", "", List),
                    row("bands", "", "", Bands),
                ],
            },
            Group {
                name: "音轨",
                rows: &[row(
                    "voice",
                    "首选音轨语言",
                    "没有匹配的语言时使用文件的默认音轨。对单个文件手动选择的音轨优先",
                    Pick(
                        &[
                            "文件默认",
                            "普通话",
                            "粤语",
                            "英语",
                            "日语",
                            "韩语",
                            "法语",
                            "德语",
                            "西班牙语",
                            "俄语",
                            "意大利语",
                        ],
                        Own(|s| &mut s.voice),
                    ),
                )],
            },
            Group {
                name: "音乐",
                rows: &[
                    row(
                        "order",
                        "播放顺序",
                        "",
                        Pick(&["顺序播放", "列表循环", "单曲循环", "随机"], App),
                    ),
                    row(
                        "lyric_size",
                        "歌词字号",
                        "",
                        Pick(&["小", "中", "大", "特大"], Own(|s| &mut s.lyric_size)),
                    ),
                    row(
                        "lyric_more",
                        "显示歌词翻译",
                        "",
                        Switch(Own(|s| &mut s.lyric_more)),
                    ),
                    row(
                        "soundfont",
                        "MIDI 音色库",
                        "支持 SoundFont（.sf2）文件。下次打开 MIDI 文件时生效",
                        File,
                    ),
                ],
            },
        ],
    },
    Tab {
        name: "字幕",
        groups: &[
            Group {
                name: "显示",
                rows: &[
                    row("subs", "显示字幕", "", Switch(App)),
                    row(
                        "sub_lang",
                        "首选字幕语言",
                        "没有匹配的语言时，依次使用中文字幕和文件的默认字幕",
                        Pick(
                            &[
                                "简体中文",
                                "繁体中文",
                                "英语",
                                "日语",
                                "韩语",
                                "法语",
                                "德语",
                                "西班牙语",
                                "俄语",
                                "文件默认",
                            ],
                            Own(|s| &mut s.sub_lang),
                        ),
                    ),
                    row(
                        "sub_ass",
                        "ASS 特效字幕",
                        "包含字体、颜色和动画的字幕",
                        Pick(&["使用原有样式", "使用以下样式"], Own(|s| &mut s.sub_ass)),
                    ),
                ],
            },
            Group {
                name: "样式",
                rows: &[
                    row("sub_sample", "", "", Sample),
                    row("sub_font", "字体", "", List),
                    row(
                        "sub_size",
                        "大小",
                        "",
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
                        "粗细",
                        "",
                        Pick(&["细", "中", "粗"], Own(|s| &mut s.sub_bold)),
                    ),
                    row(
                        "sub_color",
                        "颜色",
                        "字幕自带的颜色优先",
                        Ink(&INKS, Own(|s| &mut s.sub_color)),
                    ),
                    row(
                        "sub_edge",
                        "描边",
                        "",
                        Pick(&["无", "细", "中", "粗"], Own(|s| &mut s.sub_edge)),
                    ),
                    row(
                        "sub_back",
                        "背景",
                        "",
                        Pick(&["无", "半透明", "黑色"], Own(|s| &mut s.sub_back)),
                    ),
                ],
            },
            Group {
                name: "位置",
                rows: &[
                    row(
                        "sub_margin",
                        "与底边的距离",
                        "占画面高度的百分比",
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
                        "画面下方有黑边时",
                        "不影响图形字幕（如蓝光字幕）和使用原有样式的 ASS 字幕",
                        Pick(&["显示在画面内", "显示在黑边上"], Own(|s| &mut s.sub_place)),
                    ),
                ],
            },
        ],
    },
    Tab {
        name: "图片",
        groups: &[
            Group {
                name: "初始大小",
                rows: &[
                    row(
                        "photo_fit",
                        "图片大于窗口时",
                        "",
                        Pick(&["适应窗口", "原始大小"], Own(|s| &mut s.photo_fit)),
                    ),
                    row(
                        "photo_grow",
                        "图片小于窗口时",
                        "",
                        Pick(&["原始大小", "放大至窗口"], Own(|s| &mut s.photo_grow)),
                    ),
                    row(
                        "photo_keep",
                        "切换图片时保持缩放位置",
                        "便于对比多张相似照片的同一区域",
                        Switch(Own(|s| &mut s.photo_keep)),
                    ),
                    row(
                        "gif",
                        "动态图片",
                        "",
                        Pick(
                            &["按文件设定的次数", "始终循环", "不自动播放"],
                            Own(|s| &mut s.gif),
                        ),
                    ),
                    row("strip", "显示胶片条", "", Switch(App)),
                ],
            },
            Group {
                name: "操作",
                rows: &[
                    row(
                        "photo_wheel",
                        "滚轮和上下方向键",
                        "按住 Ctrl 滚动始终为缩放",
                        Pick(&["缩放", "切换图片"], Own(|s| &mut s.photo_wheel)),
                    ),
                    row(
                        "zoom",
                        "缩放步长",
                        "",
                        Pick(&["10%", "25%", "50%", "100%"], Own(|s| &mut s.zoom)),
                    ),
                ],
            },
            Group {
                name: "显示",
                rows: &[
                    row(
                        "backdrop",
                        "透明区域的背景",
                        "",
                        Pick(
                            &["浅灰", "白色", "深灰", "黑色", "棋盘格", "无"],
                            Own(|s| &mut s.backdrop),
                        ),
                    ),
                    row(
                        "pixels",
                        "放大时保留像素边缘",
                        "关闭后使用平滑插值",
                        Switch(Own(|s| &mut s.pixels)),
                    ),
                ],
            },
            Group {
                name: "放映",
                rows: &[
                    row(
                        "hold",
                        "每张停留时间",
                        "",
                        Pick(
                            &[
                                "2 秒", "3 秒", "5 秒", "8 秒", "10 秒", "15 秒", "30 秒", "1 分钟",
                            ],
                            Own(|s| &mut s.hold),
                        ),
                    ),
                    row(
                        "shuffle",
                        "放映顺序",
                        "",
                        Pick(&["顺序播放", "随机"], Own(|s| &mut s.shuffle)),
                    ),
                    row(
                        "show_end",
                        "放映到最后一张后",
                        "",
                        Pick(&["重新开始", "结束放映"], Own(|s| &mut s.show_end)),
                    ),
                ],
            },
            Group {
                name: "三维模型",
                rows: &[row(
                    "spin",
                    "打开后自动旋转",
                    "",
                    Switch(Own(|s| &mut s.spin)),
                )],
            },
        ],
    },
    Tab {
        name: "文档和电子书",
        groups: &[
            Group {
                name: "文档",
                rows: &[
                    row("paper_flow", "翻页方式", "", Pick(FLOWS, App)),
                    row(
                        "paper_fit",
                        "页面缩放",
                        "",
                        Pick(&["适合宽度", "适合整页"], App),
                    ),
                    row("paper_tone", "页面颜色", "", Pick(&TONES_PAPER, App)),
                    row(
                        "changes",
                        "修订",
                        "",
                        Pick(&["显示最终版本", "显示修订标记"], Own(|s| &mut s.changes)),
                    ),
                    row(
                        "obey_pdf",
                        "遵守 PDF 的复制限制",
                        "启用后，无法从禁止复制的 PDF 中复制文字",
                        Switch(Own(|s| &mut s.obey_pdf)),
                    ),
                ],
            },
            Group {
                name: "电子书和小说",
                rows: &[
                    row("book_flow", "翻页方式", "", Pick(FLOWS, App)),
                    row(
                        "book_letters",
                        "字号",
                        "",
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
                        "字体",
                        "选择其他字体后，将应用于所有书籍",
                        List,
                    ),
                    row(
                        "book_line",
                        "行距",
                        "",
                        Pick(&["紧凑", "标准", "宽", "特宽"], Own(|s| &mut s.book_line)),
                    ),
                    row(
                        "book_margin",
                        "页边距",
                        "",
                        Pick(&["窄", "标准", "宽"], Own(|s| &mut s.book_margin)),
                    ),
                    row("book_tone", "页面颜色", "", Pick(TONES, App)),
                ],
            },
            Group {
                name: "代码和日志",
                rows: &[
                    row(
                        "code_color",
                        "语法高亮",
                        "",
                        Switch(Own(|s| &mut s.code_color)),
                    ),
                    row(
                        "code_numbers",
                        "显示行号",
                        "",
                        Switch(Own(|s| &mut s.code_numbers)),
                    ),
                    row(
                        "code_wrap",
                        "自动换行",
                        "关闭后可横向滚动查看",
                        Switch(Own(|s| &mut s.code_wrap)),
                    ),
                    row(
                        "code_tab",
                        "制表符宽度",
                        "",
                        Pick(&["2", "4", "8"], Own(|s| &mut s.code_tab)),
                    ),
                    row("text_tone", "背景颜色", "", Pick(TONES, App)),
                ],
            },
            Group {
                name: "所有文档",
                rows: &[
                    row(
                        "smooth",
                        "平滑滚动",
                        "关闭后按固定步长滚动",
                        Switch(Own(|s| &mut s.smooth)),
                    ),
                    row(
                        "links",
                        "打开网址链接",
                        "选择“按住 Ctrl 单击”可避免误操作",
                        Pick(&["单击", "按住 Ctrl 单击"], Own(|s| &mut s.links)),
                    ),
                ],
            },
        ],
    },
    Tab {
        name: "快捷键",
        groups: &[],
    },
    Tab {
        name: "关于",
        groups: &[
            Group {
                name: "Ariadne",
                rows: &[
                    row("version", "版本", "", Said),
                    row(
                        "home",
                        "项目主页",
                        "源代码、文档和问题反馈。以 GPL-3.0 许可证发布",
                        Button("打开"),
                    ),
                ],
            },
            Group {
                name: "数据",
                rows: &[
                    row(
                        "folder",
                        "数据文件夹",
                        "用于保存设置和历史记录。Ariadne 不会修改所打开的文件",
                        Button("打开文件夹"),
                    ),
                    row(
                        "reset",
                        "恢复默认设置",
                        "重置所有设置并移除文件关联。历史记录不受影响",
                        Button("恢复"),
                    ),
                ],
            },
        ],
    },
];

/// 文档平常就是白纸，不跟着界面变。
const TONES_PAPER: [&str; 3] = ["白色", "米黄", "夜间"];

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
        assert_eq!(TABS[KEYS].name, "快捷键");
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
            ("voice", VOICES.len()),
            ("sub_lang", SUBTITLES.len()),
            ("backdrop", BACKDROPS.len()),
        ] {
            assert_eq!(names(id), n, "{id}");
        }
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
