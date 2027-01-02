//! 程序的状态：打开了什么、放到哪儿、怎么显示。所有动作都从 [`App::act`] 进来。
//!
//! 每一类内容自己的部分在下面几个模块里：`read` 文档、书、表格、字体，`look` 图片、三维、
//! 图纸、地图、扫描，`play` 音视频，`browse` 换文件、胶片条、放映、两边的板子，
//! `find` 选字、复制、查找、点链接，`edit` 把文件交给编辑软件。

mod aim;
mod browse;
mod controls;
mod drops;
mod edit;
mod enlarge;
mod find;
mod fingers;
mod flash;
mod listing;
mod look;
mod onward;
mod options;
mod outlet;
mod plans;
mod play;
mod probe;
mod read;
mod share;
mod sing;
mod spoken;
mod updates;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use ariadne_read::Facts;
use slint::platform::Key;
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Image, Model, ModelRc, Timer, TimerMode, VecModel, Weak};
use specular_anim::{FrameRef, Waker};
use specular_core::{CancelToken, Orientation};
use specular_video::extras::Extras;

use crate::cells::Grid;
use crate::cue;
use crate::desk;
use crate::disc::{self, Titles};
use crate::files;
use crate::films::Films;
use crate::glide::Glide;
use crate::gpu::{self, Gpu};
use crate::input::{self, Act, Wheel};
use crate::keys;
use crate::loader::{self, Fail, Job, Loaded, Shade, Song};
use crate::lyrics::{self, Words};
use crate::memory::{self, Left, Memory, Style, Update};
use crate::notes::{self, Notes};
use crate::pixels;
use crate::playing::Playing;
use crate::reader::{self, Reader};
use crate::roll::{self, Look, Quad, Roll};
use crate::scene::{Paint, Way};
use crate::settings;
use crate::sharp::{self, Ask, Got, Part};
use crate::shine;
use crate::signs::Sign;
use crate::strip::{Fit, Flow, Frame, Placed};
use crate::subs::{self, Now, Screen, Subs, Words as Cues};
use crate::tracks::{self, Named};
use crate::upscale::Upscale;
use crate::view::{MAX_DEEP, MAX_ZOOM, Space, View};
use crate::voices::Voices;
use crate::{AppWindow, Choice, Desk, Doc, Edit, Fact, KeyName, Lock, Lyric, Side, Track, Tune};

use play::{choices, row};

/// 一格滚轮的距离（逻辑像素）。
const NOTCH: f32 = 60.0;

/// 菜单里的倍速；`[` 和 `]` 也在这几档之间走。
const SPEEDS: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0];
/// 播放时隔多久存一次位置，万一没能正常关闭也丢不了多少。
const SAVE_EVERY: Duration = Duration::from_secs(10);

/// 手指按着动不到这么远算点击（逻辑像素，和界面里一致）。
const CLICK: f32 = 5.0;

/// 提示后面的按钮按下去做什么。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Offer {
    /// 从头再来。
    #[default]
    Again,
    /// 回到跳过来以前的地方。
    Back,
    /// 看看新版本。
    Update,
}

/// 后台线程交回来的东西，带着编号；编号旧了就扔掉。
enum Reply {
    Opened(u64, Result<Box<Loaded>, Fail>),
    Names(u64, Vec<(usize, Named)>),
    /// 片子里带的字幕、音轨、章节。
    Extras(u64, Box<Extras>),
    /// 整轨唱片旁边的 .cue 里写着的。
    Album(u64, cue::Album),
    /// 片子旁边的字幕文件，和上次选的那个（还在的话）。
    Near(u64, Vec<subs::Found>, Option<subs::Found>),
    /// 选中的字幕读好了。
    Cues(u64, String, usize, Result<Cues, String>),
    /// 放大后重画好了。
    Sharp(u64, Got),
    /// 文件里每一部分（图层、工作表、图纸）的名字和大小。
    Parts(u64, Vec<(String, String)>),
    /// 信息面板。
    Facts(u64, Vec<Facts>),
    /// 这一幅的原始数值，给指着的地方报数用。
    Values(
        u64,
        Arc<dyn specular_decode::Session>,
        Option<ariadne_read::Values>,
    ),
    /// 指着的那个像素自己的谱线。
    Curve(
        u64,
        Arc<dyn specular_decode::Session>,
        Option<ariadne_read::Curve>,
    ),
    /// 文件里自己写着的标题和说明，念给用屏幕阅读器的人听。
    Told(u64, Vec<String>),
    /// 批注说的是原文里的哪些字。
    Quotes(u64, notes::Quotes),
    /// 设置页要列的：声卡、字体。
    Devices(crate::sound::Devices),
    Fonts(Vec<(String, bool)>),
    /// 有没有新版本；是不是用户自己点了问的。
    Update(crate::update::Asked, bool),
    /// “打开方式”重新登记过了；没做成就是为什么。
    Enrolled(Option<String>),
    /// 每种格式能用哪些程序编辑。
    Editors(Vec<(String, crate::editors::Found)>),
    /// 交给编辑软件了：叫什么，文件是不是太大，成没成。
    Handed(String, bool, Result<(), String>),
    /// 接着要放的那一首打开了，和能不能直接接在后面。
    Next(u64, PathBuf, Box<Loaded>, bool),
    /// 正看的文件，别的软件存了新的内容。
    Changed(u64),
    /// 它的文件夹里多了、少了文件。
    Around(u64),
    /// 在后台做的事做完了，或者没做成：要说的一句话。
    Said(String),
    /// 试写画好了。
    Trial(u64, slint::SharedPixelBuffer<slint::Rgba8Pixel>),
}

/// “看法”里能选的。
#[derive(Clone, Copy)]
enum Pick {
    Way(Way),
    Layer(usize),
    AllLayers,
    /// 图纸的线条照自己的粗细画。
    Thick,
    /// MIDI 的一个声部。
    Channel(u8),
    /// 画在图像上面的标注、坐标网格……
    Over(ariadne_read::bearings::Over),
    /// 图像四边的坐标轴。
    Axes,
}

/// 正拖着卷帘。
#[derive(Clone, Copy)]
struct Grab {
    /// 从哪一刻开始拖的。
    from: Duration,
    /// 往右拖了多远（逻辑像素）。
    dx: f32,
    moved: bool,
}

/// 正在放映。
struct Show {
    /// 放映以前是怎么摆的，放完了摆回去。
    kept: Option<(Flow, Fit, Frame)>,
    /// 图片自己一张张往下换。
    run: bool,
    /// 放完最后一张了。
    over: bool,
    /// 放映以前就是全屏。
    full: bool,
    /// 放照片的顺序。
    deck: Vec<PathBuf>,
    /// 0 照常，1 黑屏，2 白屏。
    blank: i32,
    /// 按了几个数字，等着按 Enter 键去那一张。
    typed: String,
}

pub struct App {
    ui: Weak<AppWindow>,
    me: std::rc::Weak<RefCell<App>>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,

    // --- 打开的文件 ---
    /// 每次打开、翻页加一；旧的结果回来就扔掉。
    seq: u64,
    cancel: CancelToken,
    loading: bool,
    /// 每换一个文件加一：名字、信息这些按文件算的，照它认。
    visit: u64,
    visiting: CancelToken,
    files: Vec<PathBuf>,
    at: usize,
    /// `files` 是播放列表里的，不是文件夹里的；全部接着放。
    queue: bool,
    /// 正在后台列文件夹。
    listing: Option<listing::Listing>,
    /// 拖进来的，和一起拖进来的字幕、歌词。
    drops: drops::Drops,
    item: Option<Loaded>,
    /// 目录每一条在第几页。
    chapters: Vec<u32>,
    /// 左边那一栏里有哪几页。
    tabs: Vec<i32>,
    /// 在看的文件，记位置用。
    mark: Option<String>,
    memory: Memory,
    saved_at: Instant,

    // --- 看图、三维、图纸、扫描 ---
    view: View,
    /// 当长图看着：滚轮往下走，不是缩放。
    long: bool,
    /// 长图平顺地滚动，和上次滚动是什么时候。
    slide: Glide,
    slid: Instant,
    /// 转过来看：几个直角。
    turns: u8,
    /// 右边“看法”的每一行，分隔线是 `None`。
    ways: Vec<Option<Pick>>,
    /// 画面上叠着的清楚的那一块。
    detail: Option<Part>,
    /// 正在画哪一块，编号和取消。
    asked: Option<Part>,
    /// 上一次去取的是哪一块；取回来的还是不够，就不再取同一块。
    tried: Option<Part>,
    sharp_seq: u64,
    sharp_cancel: CancelToken,
    /// 开关过图层，整张图还没重画。
    stale: bool,
    /// 照片这样的画面，放大了也没有更多细节。
    plain: bool,
    level: Option<usize>,
    /// 留着高光的静态画面，已经传给显卡的那一级。
    lit: Option<shine::Lit>,
    /// 正放的 HDR 视频到现在最亮有多亮，尼特。
    most: f32,
    /// 正显示着的视频帧，显示器变了好重画。
    frame: Option<FrameRef>,
    /// 放大着看的视频用显卡超分。
    upscale: Upscale,
    upscale_timer: Timer,
    /// 窗口在哪台显示器上，什么时候看的。
    monitor: Option<String>,
    looked: Option<Instant>,
    /// 正在解上一页时又要去的那页，解完就去。
    want: Option<u32>,
    /// 正在去的那一页。
    going: Option<u32>,
    /// 滚轮攒着的，够一格才走一层。
    steps: f32,
    /// 自己一层层往下放。
    cine: bool,
    /// 换过的明暗窗口；画面上的是照哪个画的。
    shade: Option<Shade>,
    drawn: Option<Shade>,
    /// 转台上一次转是什么时候。
    spinning: Option<Instant>,
    /// 量尺的两头，按画面的几分之几记。
    ruler: Option<[(f64, f64); 2]>,
    /// 正在图纸、地图上找字。
    plan: Option<crate::plan::Plan>,
    /// 正拖着量尺：从窗口里哪儿开始，走了多远。
    ruling: Option<((f32, f32), (f32, f32))>,
    probe: probe::Probe,
    overs: probe::Overs,
    pressed: (f32, f32),
    hand: fingers::Hand,
    /// 按下时按着 Shift：接着原来的选。
    more: bool,
    /// 刚双击选了一个词：什么时候，在哪儿。
    doubled: Option<(Instant, (f32, f32))>,
    /// 刚才点了链接。
    followed: Option<Instant>,
    /// 提示里的按钮是“回去”，不是“从头”。
    offer: Cell<Offer>,
    /// 有没有新版本，这一次问到了什么。
    upkeep: crate::update::Asked,
    update_timer: Timer,
    /// 从哪个文件里的链接到了哪个文件，后来的在后面。
    trail: Vec<(PathBuf, PathBuf)>,

    // --- 文档、书、表格 ---
    reader: Option<Reader>,
    notes: Option<Notes>,
    grid: Option<Grid>,
    /// 正看的这一类文档怎么摆。
    style: Style,
    /// 书是照多大的页排的。
    leaf: (f32, f32, f32),
    /// 换了窗口大小或字号，重新排的时候从哪儿接着看。
    again: Option<f64>,
    /// 那儿是第几章、章里的几分之几，和头几个字：页数变了，靠它们找准。
    chapter: Option<(usize, f32)>,
    first: Option<(String, f32)>,

    // --- 两边和底下 ---
    films: Option<Films>,
    show: Option<Show>,

    // --- 播放 ---
    playing: Option<Playing>,
    /// 放到第几微秒了，说给边放边找字幕的听；关掉文件就没有了。
    watched: Option<Arc<AtomicI64>>,
    /// 换文件也保持；关掉程序就回到 1，除非设置里说了记住。
    speed: f64,
    subs: Option<Subs>,
    /// 屏幕上画成图的字幕。
    signs: RefCell<Vec<Sign>>,
    voices: Voices,
    /// 音轨、字幕、章节还没读出来。
    searching: bool,
    /// 声音比画面晚多少毫秒放，负的是早。
    voice_late: i64,
    /// 片子的每一章从第几秒开始。
    marks: Vec<f64>,
    /// 目录里第一章前面有几行：影碟的别的影片。
    lead: usize,
    /// 整轨唱片：一个文件里的每一首；正放着第几首。
    album: Option<cue::Album>,
    piece: Option<usize>,
    /// 用户打开的 .cue，音乐文件是跟着它打开的。
    cue: Option<PathBuf>,
    /// 用户打开的播放列表给文件起的名字。
    titles: Arc<listing::Titles>,
    /// 曲目列表的每一行是 `files` 里的第几个。
    tracks: Vec<usize>,
    /// 列表里此刻是哪些文件；没变就不重读歌名。
    listed: Vec<PathBuf>,
    list_seq: u64,
    list_cancel: CancelToken,
    rows: Rc<VecModel<Track>>,
    /// 这一首是接着上一首自动放的，放不了就再往下。
    auto: bool,
    /// 自己接着放时没放成的，不再去试。
    missed: std::collections::HashSet<PathBuf>,
    /// 给正看的文件选过的文字编码。
    coding: Option<String>,
    /// 放完了，该做的已经做过。
    done: bool,
    /// 接在后面放的那一首。
    coming: Option<onward::Coming>,
    /// 接着上一首、已经在放的声音，等它的文件打开。
    carried: Option<(PathBuf, crate::playing::Carried)>,
    /// 正看着的文件已经从文件夹里删掉、移走了；换了别的就不再列着它。
    gone: Option<PathBuf>,
    roll_zoom: f32,
    /// 卷帘里没有选中的声部，画得淡。
    faded: u16,
    grab: Option<Grab>,
    /// 卷帘上一次画的是什么，没变就不重画。
    painted: Option<(f64, Look, u64, u16)>,
    quads: Vec<Quad>,
    #[cfg(feature = "script")]
    smooth: RefCell<play::Smooth>,
    volume: f32,
    muted: bool,
    /// 自动检查时真的不出声，不管界面上的音量。
    silent: bool,
    outlets: outlet::Outlets,
    controls: controls::Controls,

    full: bool,
    /// 窗口没铺满时多大（逻辑像素），和现在铺满没有；下次打开还这么大。
    sized: Option<(f32, f32, bool)>,
    /// 窗口平时在屏幕上的哪里。
    spot: Option<[i32; 4]>,
    minimized: bool,
    /// 因为最小化才停住的，回来接着放。
    paused_away: bool,
    options: options::Options,
    spoken: spoken::Spoken,
    editing: edit::Editing,
    /// 正重新读同一个文件：原来看到哪儿。
    staying: Option<edit::Stay>,
    pub gpu: Option<Gpu>,
    tick_timer: Timer,
    singing: sing::Singing,
    /// 进度条上的小图还没解出来，等会儿再看。
    peek_timer: Timer,
    /// 进度条上正显示的小图。
    peeked: Option<FrameRef>,
    toast_timer: Timer,
    idle_timer: Timer,
    slow_timer: Timer,
    scene_timer: Timer,
    sharp_timer: Timer,
    lit_timer: Timer,
    /// 放映自动换下一张、一层层放。
    step_timer: Timer,
    /// 重新排书、重画试写。
    reflow_timer: Timer,
    /// 点了书上的字，等着看是不是双击。
    turn_timer: Timer,
    /// 设置改了，停手以后写到硬盘。
    keep_timer: Timer,
    /// 挑的格式改了，停手以后重新登记。
    enrol_timer: Timer,
    /// 画面出来以后，再问能用什么编辑。
    editor_timer: Timer,
    /// 文件改过了，等一下重新读。
    reload_timer: Timer,
    flash: Option<flash::Flash>,
    /// 停下来看了再放动画；窗口大小定了再换大小。
    flash_timer: Timer,
    /// 鼠标走得太快，过一会儿再告诉动画走到哪儿了。
    move_timer: Timer,
    /// 换了字体、行距、代码的显示方式，正等着重新排。
    retaste: bool,
    /// 该重新列文件夹了。
    relist_timer: Timer,
}

/// 一条提示要留多久才读得完。一个汉字算两个字母。
fn reading(text: &str) -> Duration {
    let wide = |c: char| if c >= '\u{2E80}' { 2 } else { 1 };
    let n: u64 = text.chars().map(wide).sum();
    Duration::from_millis((400 + 60 * n).clamp(1100, 7000))
}

fn waker(ui: Weak<AppWindow>) -> Waker {
    Arc::new(move || {
        let _ = ui.upgrade_in_event_loop(|ui| ui.invoke_wake());
    })
}

impl App {
    pub fn new(ui: &AppWindow) -> Rc<RefCell<App>> {
        let (tx, rx) = mpsc::channel();
        let app = Rc::new_cyclic(|me| {
            RefCell::new(App {
                ui: ui.as_weak(),
                me: me.clone(),
                tx,
                rx,
                seq: 0,
                cancel: CancelToken::new(),
                loading: false,
                visit: 0,
                visiting: CancelToken::new(),
                files: Vec::new(),
                at: 0,
                queue: false,
                listing: None,
                drops: drops::Drops::default(),
                item: None,
                chapters: Vec::new(),
                tabs: Vec::new(),
                mark: None,
                memory: Memory::load(Memory::place()),
                saved_at: Instant::now(),
                view: View::default(),
                long: false,
                slide: Glide::default(),
                slid: Instant::now(),
                turns: 0,
                ways: Vec::new(),
                detail: None,
                asked: None,
                tried: None,
                sharp_seq: 0,
                sharp_cancel: CancelToken::new(),
                stale: false,
                plain: false,
                level: None,
                lit: None,
                most: 0.0,
                frame: None,
                upscale: Upscale::default(),
                upscale_timer: Timer::default(),
                monitor: None,
                looked: None,
                want: None,
                going: None,
                steps: 0.0,
                cine: false,
                shade: None,
                drawn: None,
                spinning: None,
                ruler: None,
                plan: None,
                ruling: None,
                probe: probe::Probe::default(),
                overs: probe::Overs::default(),
                pressed: (0.0, 0.0),
                hand: fingers::Hand::default(),
                more: false,
                doubled: None,
                followed: None,
                offer: Cell::default(),
                upkeep: Default::default(),
                update_timer: Timer::default(),
                trail: Vec::new(),
                reader: None,
                notes: None,
                grid: None,
                style: reader::style(Desk::Paper, None, false),
                leaf: (0.0, 0.0, 0.0),
                again: None,
                chapter: None,
                first: None,
                films: None,
                show: None,
                playing: None,
                watched: None,
                speed: 1.0,
                subs: None,
                signs: RefCell::default(),
                voices: Voices::default(),
                searching: false,
                voice_late: 0,
                marks: Vec::new(),
                lead: 0,
                album: None,
                piece: None,
                cue: None,
                titles: Arc::default(),
                tracks: Vec::new(),
                listed: Vec::new(),
                list_seq: 0,
                list_cancel: CancelToken::new(),
                rows: Rc::default(),
                auto: false,
                missed: std::collections::HashSet::new(),
                coding: None,
                done: false,
                coming: None,
                carried: None,
                gone: None,
                roll_zoom: 1.0,
                faded: 0,
                grab: None,
                painted: None,
                quads: Vec::new(),
                #[cfg(feature = "script")]
                smooth: RefCell::default(),
                volume: 0.0,
                muted: false,
                silent: false,
                outlets: outlet::Outlets::default(),
                controls: controls::Controls::default(),
                full: false,
                sized: None,
                spot: None,
                minimized: false,
                paused_away: false,
                options: options::Options::default(),
                spoken: spoken::Spoken::new(waker(ui.as_weak())),
                editing: edit::Editing::default(),
                staying: None,
                gpu: None,
                tick_timer: Timer::default(),
                singing: sing::Singing::default(),
                peek_timer: Timer::default(),
                peeked: None,
                toast_timer: Timer::default(),
                idle_timer: Timer::default(),
                slow_timer: Timer::default(),
                scene_timer: Timer::default(),
                sharp_timer: Timer::default(),
                lit_timer: Timer::default(),
                step_timer: Timer::default(),
                reflow_timer: Timer::default(),
                turn_timer: Timer::default(),
                keep_timer: Timer::default(),
                enrol_timer: Timer::default(),
                editor_timer: Timer::default(),
                reload_timer: Timer::default(),
                flash: None,
                flash_timer: Timer::default(),
                move_timer: Timer::default(),
                retaste: false,
                relist_timer: Timer::default(),
            })
        });
        let mut a = app.borrow_mut();
        a.volume = a.memory.volume().min(settings::now().volume_most());
        if settings::now().keep_speed {
            a.speed = settings::now().speed;
        }
        a.sized = a.memory.window();
        a.show_volume();
        a.show_speed();
        ui.set_order(a.memory.order().into());
        ui.set_tracks(ModelRc::from(Rc::clone(&a.rows)));
        ui.global::<Side>()
            .set_strip(a.memory.rail("picture").unwrap_or(true));
        crate::glass::recall(a.memory.glass());
        a.dress();
        drop(a);
        app
    }

    fn ui(&self) -> AppWindow {
        self.ui.unwrap()
    }

    fn after(&self, timer: &Timer, d: Duration, f: impl Fn(&mut App) + 'static) {
        let me = self.me.clone();
        timer.start(TimerMode::SingleShot, d, move || {
            if let Some(a) = me.upgrade() {
                f(&mut a.borrow_mut());
            }
        });
    }

    /// 从任何线程叫醒界面。
    fn waker(&self) -> Waker {
        waker(self.ui.clone())
    }

    pub fn desk(&self) -> Desk {
        self.item.as_ref().map_or(Desk::Empty, |i| i.desk)
    }

    /// 正看着的文件。
    fn path(&self) -> Option<&PathBuf> {
        self.files.get(self.at)
    }

    /// 在后台做一件事，做完交回来。
    fn work(&self, name: &'static str, f: impl FnOnce() -> Option<Reply> + Send + 'static) {
        let (tx, wake) = (self.tx.clone(), self.waker());
        specular_thread::spawn(name, move || {
            if let Some(r) = f() {
                let _ = tx.send(r);
                wake();
            }
        });
    }

    // --- 打开 ---

    fn go_file(&mut self, at: usize) {
        if at != self.at && at < self.files.len() {
            self.at = at;
            self.load(false);
        }
    }

    fn step_file(&mut self, forward: bool) {
        if self.files.len() < 2 {
            return self.toast(if self.listing.is_some() {
                t!("正在读取文件夹…")
            } else if self.queue {
                t!("播放列表中只有一个文件")
            } else if settings::now().around == 1 {
                t!("此文件夹中没有其他同类文件")
            } else {
                t!("此文件夹中没有其他文件")
            });
        }
        let last = self.files.len() - 1;
        let wrap = settings::now().wrap;
        self.at = match (forward, self.at) {
            (true, at) if at == last && wrap => 0,
            (false, 0) if wrap => last,
            (true, at) if at == last => return self.toast(t!("已经是最后一个文件")),
            (false, 0) => return self.toast(t!("已经是第一个文件")),
            (true, at) => at + 1,
            (false, at) => at - 1,
        };
        self.load(false);
    }

    /// 打开 `files[at]`。旧画面留到新的准备好，中间不闪黑。
    fn load(&mut self, auto: bool) {
        self.auto = auto;
        let Some(path) = self.path().cloned() else {
            return;
        };
        // 自己接着放的下一首，不耽误正要打开的。
        if !auto {
            self.stop_looking();
        }
        self.forget_gone();
        let ready = self.take_ready(&path);
        self.depart();
        crate::crash::viewing(&path);
        crate::anew::viewing(&path);
        self.recall_coding(&path);
        self.recall_title(&path);
        ariadne_read::turn(&path, 0);
        if !auto {
            self.missed.clear();
        }
        let ui = self.ui();
        self.fit_book(&ui);
        self.watch_file();
        match ready {
            // 早就在后台打开了。
            Some(l) => {
                self.seq += 1;
                self.loading = true;
                let _ = self.tx.send(Reply::Opened(self.seq, Ok(l)));
                self.waker()();
            }
            None => self.start(self.job(path.clone())),
        }
        self.seek_editors();
        ui.set_name(files::called(&path).into());
        if !ui.get_message().is_empty() {
            // 上一个没打开的原因不留给这一个；全空的话会闪一下欢迎页。
            ui.set_message(" ".into());
            ui.set_failed(false);
        }
        self.show_place();
        self.after(&self.slow_timer, Duration::from_millis(400), |a| {
            if a.loading && a.show.is_none() {
                a.clear_picture(t!("正在打开…"));
            }
        });
    }

    /// 不看原来的了：为它做的、等着做的都不要了。
    fn depart(&mut self) {
        self.stop_playing();
        self.drop_flash();
        self.cancel.cancel();
        self.seq += 1;
        self.loading = false;
        self.want = None;
        self.going = None;
        self.again = None;
        self.chapter = None;
        self.first = None;
        self.staying = None;
        self.retaste = false;
        self.done = false;
        self.coming = None;
        crate::playing::hush(self.carried.take().map(|(_, s)| s));
        self.visit += 1;
        self.visiting.cancel();
        self.visiting = CancelToken::new();
        self.reload_timer.stop();
        self.step_timer.stop();
        self.reflow_timer.stop();
        self.slow_timer.stop();
        // 上一个文件的菜单和提示不带到这一个。
        self.ui().set_menu(0);
        self.hide_toast(Duration::ZERO);
        self.drop_lock();
    }

    fn show_place(&self) {
        let ui = self.ui();
        // 旁边有几个还不知道。
        let waiting = self.listing.is_some() && self.files.len() < 2;
        ui.set_place(if waiting {
            slint::SharedString::default()
        } else {
            format!("{} / {}", self.at + 1, self.files.len()).into()
        });
        ui.set_has_files(self.files.len() > 1);
    }

    fn start(&mut self, job: Job) {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        self.seq += 1;
        self.loading = true;
        let (tx, seq, wake) = (self.tx.clone(), self.seq, self.waker());
        loader::run(job, self.cancel.clone(), move |r| {
            let _ = tx.send(Reply::Opened(seq, r.map(Box::new)));
            wake();
        });
    }

    /// 没能打开，说出为什么。
    fn fail(&mut self, why: &str) {
        crate::playing::hush(self.carried.take().map(|(_, s)| s));
        // 上面已经写着“无法打开此文件”，这里只说原因。
        let whole = tf!("无法打开：{why}", why = "\u{1}");
        let (before, after) = whole.split_once('\u{1}').unwrap_or_default();
        let bare = why.strip_prefix(before);
        let bare = bare.and_then(|w| w.strip_suffix(after)).unwrap_or(why);
        self.clear_picture(bare);
        self.ui().set_failed(true);
        self.tell_controls();
    }

    fn clear_picture(&mut self, message: &str) {
        self.item = None;
        self.singing = sing::Singing::default();
        self.drop_flash();
        self.unlight();
        self.reader = None;
        self.grid = None;
        self.fresh_words(None, false);
        self.drop_detail();
        self.level = None;
        self.chapters.clear();
        self.ways.clear();
        self.stop_moving();
        let ui = self.ui();
        ui.set_has_picture(false);
        ui.set_picture(Image::default());
        ui.set_message(message.into());
        ui.set_failed(false);
        ui.set_desk(Desk::Empty);
        ui.set_note(slint::SharedString::default());
        ui.set_lacks(slint::SharedString::default());
        ui.set_can_play(false);
        ui.set_playing(false);
        ui.set_ways(ModelRc::default());
        ui.set_parts(ModelRc::default());
        ui.set_chapters(ModelRc::default());
        ui.global::<crate::Coding>().set_shown(false);
        let side = ui.global::<Side>();
        side.set_tabs(ModelRc::default());
        side.set_tab_inks(ModelRc::default());
        side.set_panel(0);
        self.notes = None;
        self.show_rail(false);
        // 歌放不了时列表还在，点别的就能离开。
        let song = self.path().is_some_and(|p| files::is_sound(p));
        self.show_list(song);
        self.hush_controls();
        self.retell();
    }

    /// 换了内容：先当普通的看，是不是 HDR 等画出来再说。
    fn unlight(&mut self) {
        self.most = 0.0;
        self.frame = None;
        self.lit = None;
        self.upscale.anew();
        shine::look(None);
    }

    /// 窗口到了别的显示器上，或者那台的 HDR 刚开、刚关。
    fn follow_screen(&mut self, now: Instant) {
        if shine::changed() {
            self.after(&self.lit_timer, Duration::ZERO, App::relight);
        }
        if self
            .looked
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1))
        {
            return;
        }
        self.looked = Some(now);
        let name = self.ui.upgrade().and_then(|ui| {
            ui.window()
                .with_winit_window(|w| w.current_monitor()?.name())?
        });
        if self.monitor != name {
            self.monitor.clone_from(&name);
            let weak = self.ui.clone();
            shine::on_monitor(name, move || {
                let _ = weak.upgrade_in_event_loop(|ui| ui.window().request_redraw());
            });
        }
    }

    /// 照现在的显示器重新画一遍。
    fn relight(&mut self) {
        if let Some(f) = self.frame.clone().filter(|_| self.playing.is_some()) {
            self.show_frame(&f);
        } else if self.item.as_ref().is_some_and(|i| !i.glow.is_empty()) {
            self.level = None;
            self.layout();
        } else if shine::room().is_some() && self.item.as_ref().is_some_and(|i| i.dimmed) {
            // 打开的时候还没开 HDR，高光没有留下来。
            self.reload(false);
        }
    }

    /// 自己在动的都停下：转台、一层层放、量尺。
    fn stop_moving(&mut self) {
        self.spinning = None;
        self.cine = false;
        self.ruler = None;
        self.ruling = None;
        self.steps = 0.0;
        let ui = self.ui();
        let side = ui.global::<Side>();
        side.set_spinning(false);
        side.set_ruler(false);
        side.set_ruler_shown(false);
        side.set_scale_w(0.0);
        side.set_axes(crate::Leaf::default());
        self.drop_probe();
        self.drop_overs();
    }

    fn finish_jobs(&mut self) {
        while let Ok(r) = self.rx.try_recv() {
            match r {
                // 过时的。
                Reply::Opened(seq, _) if seq != self.seq => {}
                Reply::Opened(_, Ok(l)) => {
                    self.opened(*l);
                    self.going = None;
                    if let Some(n) = self.want.take() {
                        self.go_page(n);
                    }
                }
                // 只是这一页打不开，别的还能看。
                Reply::Opened(_, Err(e)) if self.going.take().is_some() => {
                    self.loading = false;
                    self.toast(&e.why);
                    if let Some(n) = self.want.take() {
                        self.go_page(n);
                    }
                }
                Reply::Opened(_, Err(e)) => {
                    self.loading = false;
                    self.slow_timer.stop();
                    if let Some(s) = self.staying.take()
                        && self.reload_failed(s, &e.why)
                    {
                        continue;
                    }
                    if e.locked && !self.auto {
                        self.ask_password();
                    } else if !(self.auto && self.skip_missed()) {
                        self.fail(&e.why);
                        self.keep_showing();
                    }
                }
                Reply::Extras(seq, _)
                | Reply::Album(seq, _)
                | Reply::Cues(seq, ..)
                | Reply::Near(seq, ..)
                | Reply::Next(seq, ..)
                    if seq != self.seq => {}
                Reply::Next(_, path, l, whole) => self.next_ready(&path, l, whole),
                Reply::Near(_, files, chosen) => {
                    if let Some(s) = &mut self.subs {
                        s.near(files, chosen);
                        self.read_sub();
                    }
                }
                Reply::Extras(_, x) => {
                    self.searching = false;
                    if let Some(id) = self.voices.found(&x.audio) {
                        self.listen(id);
                    }
                    self.show_voices();
                    self.show_marks(&x);
                    if let Some(a) = x.sheet.as_ref().and_then(cue::within) {
                        self.show_album(a);
                    }
                    if let Some(s) = &mut self.subs {
                        s.found(*x);
                        self.read_sub();
                    }
                }
                Reply::Album(_, a) => self.show_album(a),
                Reply::Cues(_, key, count, r) => self.sub_ready(key, count, r),
                Reply::Sharp(seq, _) if seq != self.sharp_seq => {}
                Reply::Sharp(_, got) => self.sharpened(got),
                Reply::Names(seq, _) if seq != self.list_seq => {}
                Reply::Names(_, names) => {
                    for (i, n) in names {
                        if i < self.rows.row_count() {
                            self.rows.set_row_data(i, row(&n));
                        }
                    }
                }
                Reply::Devices(v) => self.devices_changed(v),
                Reply::Fonts(v) => {
                    self.options.lettered(v);
                    self.show_options();
                }
                Reply::Update(found, by_hand) => self.update_asked(found, by_hand),
                Reply::Enrolled(bad) => self.enrolled(bad),
                Reply::Editors(v) => self.editors_found(v),
                Reply::Handed(name, big, r) => self.handed(&name, big, r),
                Reply::Said(what) => {
                    self.toast(&what);
                    self.hide_toast(Duration::from_secs(2));
                }
                Reply::Changed(v) | Reply::Around(v) if v != self.visit => {}
                Reply::Changed(_) => self.file_changed(),
                Reply::Around(_) => self.relist(Duration::ZERO),
                Reply::Parts(v, _)
                | Reply::Facts(v, _)
                | Reply::Values(v, ..)
                | Reply::Curve(v, ..)
                | Reply::Told(v, _)
                | Reply::Trial(v, _)
                | Reply::Quotes(v, _)
                    if v != self.visit => {}
                Reply::Parts(_, names) => self.parts_named(names),
                Reply::Facts(_, f) => self.show_facts(&f),
                Reply::Values(_, of, v) => self.values_read(&of, v),
                Reply::Curve(_, of, c) => self.curve_read(&of, c),
                Reply::Told(_, t) => self.told(t),
                Reply::Quotes(_, q) => {
                    if let Some(n) = &mut self.notes {
                        n.quoted(q);
                    }
                }
                Reply::Trial(_, p) => self.show_trial(p),
            }
        }
    }

    /// 要密码的文件：在画面中间输。
    fn ask_password(&mut self) {
        let ui = self.ui();
        let lock = ui.global::<Lock>();
        if lock.get_busy() {
            ariadne_read::forget(&lock.get_text());
            lock.set_tries(lock.get_tries() + 1);
        } else {
            self.clear_picture(" ");
            lock.set_tries(0);
            lock.set_text(slint::SharedString::default());
            lock.set_open(true);
        }
        lock.set_busy(false);
    }

    pub fn unlock(&mut self, password: &str) {
        let ui = self.ui();
        let lock = ui.global::<Lock>();
        let Some(path) = self.path().filter(|_| !lock.get_busy()).cloned() else {
            return;
        };
        if password.is_empty() {
            return;
        }
        ariadne_read::remember(password);
        lock.set_busy(true);
        self.start(self.job(path));
    }

    /// 不用再输了：打开了，或者去了别的文件。
    fn drop_lock(&self) {
        let ui = self.ui();
        let lock = ui.global::<Lock>();
        if lock.get_open() {
            lock.set_open(false);
            lock.set_busy(false);
            lock.set_text(slint::SharedString::default());
            ui.invoke_back_to_keys();
        }
    }

    fn opened(&mut self, mut l: Loaded) {
        self.loading = false;
        self.slow_timer.stop();
        self.drop_lock();
        if self.same_doc(&l) {
            return self.turned(l);
        }
        self.join_series(&*l.session);
        self.spoken.renew();
        self.note_reader();
        let again = self.again.take();
        let stay = self.staying.take();
        let desk = l.desk;
        let ui = self.ui();
        ui.set_message(slint::SharedString::default());
        ui.set_note(l.note.as_str().into());
        ui.set_lacks(l.lacks.join("\n").into());
        ui.set_time_hover(slint::SharedString::default());
        ui.set_progress(0.0);
        ui.set_playing(false);
        let (old, same) = (self.reader.take(), again.is_some());
        let table = self.grid.take();
        self.drop_detail();
        self.drop_flash();
        self.stop_moving();
        self.shade = None;
        self.drawn = None;
        self.stale = false;
        self.turns = 0;
        let was = self.item.as_ref().filter(|i| i.desk == desk);
        if let Some(old) = was.filter(|_| stay.is_some()) {
            l.like(old);
        }
        self.long = false;
        self.slide.stop();
        self.view = match was {
            Some(old) if stay.is_some() => self.view.carried(old.size, l.size),
            Some(old) if desk == Desk::Picture && settings::now().photo_keep => {
                self.view.carried(old.size, l.size)
            }
            _ => View::default(),
        };
        self.level = None;
        ui.set_turns(0);
        ui.set_turnable(match desk {
            Desk::Picture | Desk::Video => true,
            _ => desk::reads(desk) && ariadne_read::can_turn(&*l.session),
        });
        if self.show.is_some() && desk != Desk::Picture && !desk::reads(desk) {
            self.leave_show();
        }
        // 黑着屏打开了别的文件，是要看它。
        if desk != Desk::Picture {
            self.unblank();
        }
        let side = ui.global::<Side>();
        side.set_tabs(ModelRc::default());
        side.set_tab_inks(ModelRc::default());
        side.set_tab_at(0);
        ui.set_parts(ModelRc::default());
        ui.set_backdrop(l.alpha);
        self.lay_under(l.light);
        ui.set_can_play(false);
        ui.set_has_clip(l.clip.is_some());
        self.stale = stay.is_some() && l.sheet.is_some();
        // 照片、模型的旧画面留到新的画出来；别的类别有自己的地方。
        if desk != Desk::Picture {
            ui.set_has_picture(false);
        }
        ui.set_desk(desk);
        let contents = l.contents.clone();
        self.plain = l.scene.is_some() || desk::plays(desk) || desk == Desk::Flash;
        self.item = Some(l);
        self.show_contents(contents.as_deref().unwrap_or_default());
        self.unlight();
        self.show_page();
        self.show_ways();
        self.open_notes();
        self.show_coding();
        self.show_rail(same);
        self.show_panel();
        if desk::reads(desk) {
            self.open_reader(again);
        } else if desk == Desk::Table {
            self.open_table();
        } else if desk::plays(desk) {
            self.open_player(stay.as_ref());
        } else {
            self.open_picture(stay.is_none());
        }
        if desk == Desk::Flash {
            self.open_flash(stay.as_ref().and_then(|s| s.flash));
        }
        if let Some(s) = &stay {
            self.settle_in(s, table);
        }
        self.fresh_words(old, same);
        self.show_list(matches!(desk, Desk::Music | Desk::Midi));
        self.show_films();
        self.name_parts();
        self.keep_showing();
        self.stirred();
        self.layout();
        self.tell_controls();
        self.add_tags();
        self.tick();
    }

    /// 一层一个文件的扫描已经合成一套，换文件时就不再一层层停。
    fn join_series(&mut self, s: &dyn specular_decode::Session) {
        let Some(own) = self.path().cloned() else {
            return;
        };
        let members: std::collections::HashSet<_> = ariadne_read::members(s).into_iter().collect();
        if !members.contains(&own) || self.files.len() < 2 {
            return;
        }
        self.files.retain(|p| *p == own || !members.contains(p));
        self.at = self.files.iter().position(|p| *p == own).unwrap_or(0);
        self.show_place();
    }

    fn same_doc(&self, l: &Loaded) -> bool {
        match (self.item.as_ref().and_then(|i| i.doc.as_ref()), &l.doc) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    // --- 显示 ---

    /// 内容的区域变了大小：重新摆，书还要重新排。
    pub fn resized(&mut self) {
        self.layout();
        self.reflow_later();
        if let Some(f) = &mut self.films {
            let ui = self.ui.unwrap();
            f.layout(&ui);
        }
    }

    /// 按此刻的缩放和位置摆好画面。
    pub fn layout(&mut self) {
        let ui = self.ui();
        if self.reader.is_some() {
            self.lay_reader();
        } else if let Some(g) = &mut self.grid {
            g.layout(&ui);
        } else if self.song().is_some() {
            self.lay_song(&ui);
        } else {
            self.lay_picture(&ui);
        }
        self.retell();
    }

    /// 界面换了深浅：图纸的底色、没选过纸色的书也换。
    pub fn themed(&mut self) {
        let dark = self.ui().get_dark_ui();
        sharp::set_dark(dark);
        if self.item.as_ref().is_some_and(|i| i.sheet.is_some()) {
            self.stale = true;
            self.show_ways();
            self.sharpen();
        }
        self.retone();
    }

    /// 窗口就要刷新了：滚动走一小步，转台转一点，卷帘画到此刻。
    /// 还在动的接着要下一次刷新，跟着屏幕的节奏走。
    pub fn paint(&mut self) {
        let now = Instant::now();
        let ui = self.ui.unwrap();
        self.follow_screen(now);
        let rolled = match (&mut self.reader, &mut self.grid) {
            (Some(r), _) => r.glide(now),
            (_, Some(g)) => g.glide(&ui, now),
            _ if self.long => self.slide_on(now),
            _ => false,
        };
        if rolled {
            self.layout();
            ui.window().request_redraw();
        }
        // 正换文件时留着旧画面。
        if self.loading {
            return;
        }
        if self.item.as_ref().is_some_and(|i| i.scene.is_some()) {
            return self.paint_scene();
        }
        self.paint_roll();
        self.paint_lyrics();
    }

    /// 后台有结果，或者到了该换画面的时候。
    pub fn tick(&mut self) {
        self.take_asked();
        self.finish_jobs();
        self.take_listing();
        self.take_presses();
        self.check_storage();
        self.take_pages();
        self.take_films();
        self.tick_playing();
        self.take_flash();
        self.watch();
        self.take_handed();
        self.take_glass();
        self.retell();
    }

    /// 文件所在的 U 盘拔了、网络断了：读出来的已经不是它的内容，不能接着当真的给人看。
    fn check_storage(&mut self) {
        if self
            .item
            .as_ref()
            .is_some_and(|i| i.session.source().lost())
        {
            self.stop_playing();
            self.leave_show();
            self.fail(loader::gone());
        }
    }

    // --- 动作 ---

    pub fn toast(&self, text: &str) {
        self.offer.set(Offer::Again);
        self.ui().set_toast(text.into());
        self.ui().set_toast_button(slint::SharedString::default());
        self.hide_toast(reading(text));
    }

    /// 带一个按钮的提示，多留一会儿。
    fn toast_with(&self, text: &str, button: &str) {
        self.toast(text);
        self.ui().set_toast_button(button.into());
        self.hide_toast(Duration::from_secs(5));
    }

    fn hide_toast(&self, after: Duration) {
        self.after(&self.toast_timer, after, |a| {
            a.ui().set_toast(slint::SharedString::default());
        });
    }

    fn set_full(&mut self, on: bool) {
        self.full = on;
        let ui = self.ui();
        ui.set_full(on);
        crate::frame::fullscreen(ui.window(), on);
        self.stirred();
    }

    /// 鼠标动了：盖在画面上的控件都出来，停一会儿再收起。用屏幕阅读器时一直留着，
    /// 收起来的控件是找不到的。
    pub fn stirred(&self) {
        self.ui().set_idle(false);
        let hides = |a: &App| (a.full || a.show.is_some() || a.desk() == Desk::Video) && !a.heard();
        if hides(self) {
            self.after(&self.idle_timer, settings::now().hide(), move |a| {
                a.ui().set_idle(hides(a));
            });
        }
    }

    pub fn act(&mut self, a: Act) {
        if self.show.is_some() && self.act_in_show(a) || self.walk_caret(a) {
            return;
        }
        match a {
            Act::NextFile => self.step_file(true),
            Act::PrevFile => self.step_file(false),
            Act::FirstFile => self.go_file(0),
            Act::LastFile => self.go_file(self.files.len().saturating_sub(1)),
            Act::NextPage | Act::PrevPage => {
                self.turn_page((a == Act::NextPage) != self.leftward());
            }
            Act::NextTab => self.step_tab(1),
            Act::PrevTab => self.step_tab(-1),
            Act::ScreenDown => self.screen(true),
            Act::ScreenUp => self.screen(false),
            Act::LineDown => self.line(true),
            Act::LineUp => self.line(false),
            Act::Start if self.flash.is_some() => self.replay_flash(),
            Act::Start => self.go_edge(true),
            Act::End => self.go_edge(false),
            Act::Move(x, y, more) => self.move_cell(x, y, more),
            Act::RowEdge(start, more) => self.on_table(|g, ui| g.row_edge(ui, start, more)),
            Act::SeekForward => self.seek_by(true),
            Act::SeekBack => self.seek_by(false),
            Act::PlayPause => self.go_on(),
            Act::Slower => self.step_speed(false),
            Act::Faster => self.step_speed(true),
            Act::Frame(forward) if self.flash.is_some() => self.step_flash(forward),
            Act::Frame(forward) => self.step_frame(forward),
            Act::Keyed => self.toggle_keyed(),
            Act::Repeat => self.mark_span(),
            Act::Subtitles => self.toggle_subs(),
            Act::SubtitleLate(late) => self.shift_subs(if late { 1 } else { -1 }),
            Act::NextVoice => self.next_voice(),
            Act::VolumeUp => self.set_volume(self.volume + settings::now().volume_step()),
            Act::VolumeDown => self.set_volume(self.volume - settings::now().volume_step()),
            Act::Mute => {
                self.muted = !self.muted;
                self.apply_volume();
            }
            Act::Show => self.start_show(),
            // 只在放映时有。
            Act::Blank(_) => {}
            Act::Rail => self.toggle_rail(),
            Act::Panel => self.toggle_panel(self.own_panel()),
            Act::Info => self.toggle_panel(1),
            Act::Rotate => self.rotate(),
            Act::Ruler => self.toggle_ruler(),
            Act::Fullscreen => self.set_full(!self.full),
            Act::Leave => {
                if self.ui().global::<crate::Find>().get_open() {
                    self.close_find();
                } else if self.reader.as_mut().is_some_and(|r| r.words.drop()) {
                    self.layout();
                } else if self.item.as_ref().is_some_and(|i| i.of_photo) {
                    self.load(false);
                } else if self.full {
                    self.set_full(false);
                } else if self.ui().global::<Side>().get_rail_over() {
                    self.ui().global::<Side>().set_rail_over(false);
                } else if self.ui().global::<Side>().get_ruler() {
                    self.toggle_ruler();
                }
            }
            Act::Fit => self.fit(true),
            Act::ActualSize => self.fit(false),
            Act::ZoomIn => self.zoom_by(settings::now().zoom(), None),
            Act::ZoomOut => self.zoom_by(1.0 / settings::now().zoom(), None),
            Act::OpenDialog => self.ask_file(),
            Act::Edit => self.edit(),
            Act::Settings => self.toggle_options(),
            Act::Reveal => self.reveal(),
            Act::Copy => self.copy(),
            Act::All => self.choose_all(),
            Act::Find => self.open_find(),
            Act::GoTo => self.ask_page(),
            Act::FindNext(forward) => self.find_step(forward),
            Act::Back => self.go_back(),
            Act::Menu => self.open_menu(),
            // 在上面的 `walk_caret` 里做了；光标没开着就不管。
            Act::Caret
            | Act::Walk(..)
            | Act::WalkWord(_)
            | Act::WalkEdge(..)
            | Act::WalkEnd(..)
            | Act::Follow => {}
        }
    }

    /// 空格：继续。在放的就停住、接着放；不会动的，模型转起来，别的看下一个。
    fn go_on(&mut self) {
        if self.flash.is_some() {
            return self.play_flash(!self.flash_plays());
        }
        if let Some(p) = &mut self.playing {
            p.toggle(Instant::now());
            return self.tick();
        }
        if self.play_clip() {
            return;
        }
        match self.desk() {
            Desk::Model => {
                if !self.toggle_act() {
                    self.toggle_spin();
                }
            }
            Desk::Scan if self.item.as_ref().is_some_and(|i| i.pages > 1) => self.toggle_cine(),
            Desk::Empty | Desk::Video | Desk::Music | Desk::Midi | Desk::Flash => {}
            _ => self.step_file(true),
        }
    }

    /// 界面上的按钮。
    pub fn button(&mut self, name: &str) {
        match name {
            "prev" => self.act(Act::PrevFile),
            "next" => self.act(Act::NextFile),
            "song-prev" => self.step_track(false),
            "song-next" => self.step_track(true),
            "order" => self.step_order(),
            "play" => self.act(Act::PlayPause),
            "spin" => self.toggle_spin(),
            "mute" => self.act(Act::Mute),
            "full" => self.act(Act::Fullscreen),
            "open" => self.act(Act::OpenDialog),
            "edit" => self.act(Act::Edit),
            "copy" => self.act(Act::Copy),
            "reveal" => self.act(Act::Reveal),
            "show" => self.toggle_show(),
            "show-back" => self.step_show(false),
            "show-blank" => {
                self.act_in_show(Act::NextPage);
            }
            "show-next" => self.step_show(true),
            "show-hold" => self.hold_show(),
            "rotate" => self.act(Act::Rotate),
            "strip" => self.act(Act::Rail),
            "ruler" => self.act(Act::Ruler),
            "copy-color" => {
                let text = self.ui().global::<Side>().get_swatch_text().to_string();
                let said = text.clone();
                self.put(text, &said);
            }
            "sub-file" => self.ask_sub(),
            "again" => self.act(Act::Start),
            "keyed" => self.act(Act::Keyed),
            "frame-back" => self.act(Act::Frame(false)),
            "frame-next" => self.act(Act::Frame(true)),
            "repeat" => self.act(Act::Repeat),
            "find" => self.toggle_find(),
            "settings" => self.act(Act::Settings),
            "restart" => self.restart(),
            "minimize" => self.ui().window().set_minimized(true),
            "maximize" => crate::frame::maximize(self.ui().window()),
            "close" => {
                let _ = self.ui().hide();
            }
            "zoom-in" => self.act(Act::ZoomIn),
            "zoom-out" => self.act(Act::ZoomOut),
            "fit-toggle" => self.fit(!self.fits()),
            "fit" => self.act(Act::Fit),
            "actual" => self.act(Act::ActualSize),
            _ => {}
        }
    }

    /// 提示里的“从头放”“回到开头”“回去”“查看”。
    fn restart(&mut self) {
        self.hide_toast(Duration::ZERO);
        match self.offer.get() {
            Offer::Again => {}
            Offer::Back => return self.go_back(),
            Offer::Update => return self.see_update(),
        }
        if self.reader.is_some() {
            return self.go_edge(true);
        }
        if let Some(p) = &mut self.playing {
            p.seek(Duration::ZERO);
        }
        self.toast(t!("从头播放"));
        self.tick();
    }

    pub fn key(&mut self, text: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
        let whole = text.to_owned();
        let text = &*input::plain(text);
        let show = self.show.is_some();
        let press = keys::Press::new(text, ctrl, alt, shift);
        if self.options.open {
            return self.option_key(press.as_ref(), text, shift);
        }
        if self.keyed() && self.key_flash(&whole) {
            return true;
        }
        if show && !ctrl && !alt && self.type_in_show(text) {
            return true;
        }
        // 放映时翻页的键是固定的，换过别的键也照样管用。
        let fixed = show.then(|| input::in_show(text, ctrl, alt)).flatten();
        let side = [Key::LeftArrow, Key::RightArrow].map(slint::SharedString::from);
        let fixed = match fixed {
            Some(a) if self.backwards() && side.iter().any(|k| k == text) => match a {
                Act::NextPage => Some(Act::PrevPage),
                _ => Some(Act::NextPage),
            },
            a => a,
        };
        let act = match press.map(|p| keys::act(self.desk(), &p)) {
            _ if fixed.is_some() => fixed,
            Some(keys::Said::Does(a)) => Some(a),
            Some(keys::Said::Gone) => None,
            _ => input::caret(text, ctrl, alt, shift)
                .filter(|_| !show && self.reader.as_ref().is_some_and(|r| r.words.browsing))
                .or_else(|| input::key(self.desk(), show, text, ctrl, alt, shift)),
        };
        // 设置里说了上下键和滚轮换图。
        let up_down = [Key::UpArrow, Key::DownArrow].map(slint::SharedString::from);
        // 长图和文档一样从上往下看，到了头才换文件。
        let act = act.map(|a| {
            if self.rolls() {
                self.along(a, text, shift)
            } else if self.is_cut() {
                App::through(a, text)
            } else {
                a
            }
        });
        let act = match act {
            Some(a @ (Act::ZoomIn | Act::ZoomOut))
                if self.desk() == Desk::Picture
                    && settings::now().photo_wheel == 1
                    && up_down.iter().any(|k| k == text) =>
            {
                Some(if a == Act::ZoomIn {
                    Act::PrevPage
                } else {
                    Act::NextPage
                })
            }
            a => a,
        };
        if input::again() && act.is_some_and(|a| !a.goes_on()) {
            return true;
        }
        if let Some(a) = act {
            self.act(a);
            // 用键盘打开的设置，就接着用键盘走。
            if a == Act::Settings && self.options.open {
                self.aim(Some(aim::Aim::Tabs));
            }
        }
        act.is_some()
    }

    /// 正一层层看着剖面：翻页键和切片影像一样，一次走十层，头尾两个键到头到尾。
    fn through(a: Act, text: &str) -> Act {
        let is = |k: Key| slint::SharedString::from(k) == text;
        match a {
            Act::NextFile if is(Key::PageDown) => Act::ScreenDown,
            Act::PrevFile if is(Key::PageUp) => Act::ScreenUp,
            Act::FirstFile if is(Key::Home) => Act::Start,
            Act::LastFile if is(Key::End) => Act::End,
            a => a,
        }
    }

    /// 看着长图的时候，这个键该做什么。换过的键不在这里面。
    fn along(&self, a: Act, text: &str, shift: bool) -> Act {
        let is = |k: Key| slint::SharedString::from(k) == text;
        match a {
            Act::ZoomIn if is(Key::UpArrow) => Act::LineUp,
            Act::ZoomOut if is(Key::DownArrow) => Act::LineDown,
            Act::NextFile if is(Key::PageDown) => Act::ScreenDown,
            Act::PrevFile if is(Key::PageUp) => Act::ScreenUp,
            Act::FirstFile if is(Key::Home) => Act::Start,
            Act::LastFile if is(Key::End) => Act::End,
            // 会动的，空格还是停住、接着放。
            Act::PlayPause if text == " " && self.playing.is_none() => {
                if shift {
                    Act::ScreenUp
                } else {
                    Act::ScreenDown
                }
            }
            a => a,
        }
    }

    /// 设置里说了滚轮和上下键换图：长图到了头，停一下再滚才换。
    pub(super) fn leaves_long(&mut self, up: bool) -> bool {
        let now = Instant::now();
        let rested = now.duration_since(self.slid) > Duration::from_millis(300);
        let leaves = settings::now().photo_wheel == 1 && rested && self.slid_out(up);
        if !leaves {
            self.slid = now;
            self.steps = 0.0;
        }
        leaves
    }

    pub fn wheel(&mut self, dx: f32, dy: f32, at: (f32, f32), ctrl: bool) -> bool {
        let set = settings::now();
        if self.keyed() && !ctrl && self.wheel_flash(at, dy) {
            return true;
        }
        let w = match input::wheel(self.desk(), self.show.is_some(), ctrl) {
            Wheel::Zoom if !ctrl && self.rolls() => {
                if self.leaves_long(dy > 0.0) {
                    Wheel::Step
                } else {
                    Wheel::Scroll
                }
            }
            Wheel::Zoom if !ctrl && self.desk() == Desk::Picture && set.photo_wheel == 1 => {
                Wheel::Step
            }
            Wheel::Volume if self.desk() == Desk::Video && set.video_wheel == 1 => Wheel::Step,
            w => w,
        };
        match w {
            Wheel::Zoom => self.zoom_by(set.zoom().powf(dy / NOTCH), Some(at)),
            Wheel::Volume => self.set_volume(self.volume + set.volume_step() * dy / NOTCH),
            Wheel::Scroll => self.roll_by(dx, dy),
            Wheel::Step => {
                self.steps -= dy / NOTCH;
                let n = self.steps.trunc();
                self.steps -= n;
                if n == 0.0 {
                    return true;
                }
                if self.show.is_some() {
                    self.step_show(n > 0.0);
                } else if self.desk() == Desk::Video {
                    // 往上滚是往前走，和进度条上往右一样。
                    self.seek_by(n < 0.0);
                } else if self.desk() == Desk::Picture {
                    self.turn_page(n > 0.0);
                } else {
                    self.step_slices(n as i64);
                }
            }
        }
        true
    }

    /// 按下了，还不知道是点是拖。
    pub fn press(&mut self, x: f32, y: f32, right: bool, more: bool) {
        self.pressed = (x, y);
        self.hand_down(false);
        if !right {
            self.press_flash((x, y));
        }
        self.press_page((x, y), right, more);
    }

    /// `slide`：按着右键或 Shift 拖。能转的内容，左键是转，这样是挪。
    pub fn drag(&mut self, dx: f32, dy: f32, slide: bool) {
        if self.hand_drag(dx, dy) || self.flash.is_some() && !slide {
            return;
        }
        if self.song().is_some() {
            return self.drag_roll(dx);
        }
        if self.reader.is_some() {
            if !self.drag_words(dx, dy) {
                self.push_paper(dx, dy);
            }
            return;
        }
        self.drag_picture(dx, dy, slide);
    }

    pub fn release(&mut self) {
        self.hand_up();
        self.release_flash();
        self.ruling = None;
        if let Some(r) = &mut self.reader {
            return r.words.release();
        }
        if self.scene().is_some() {
            // 转过以后就不是“正面”“侧面”了。
            return self.show_ways();
        }
        self.drop_roll();
    }

    /// 单击画面：视频播放或暂停；放映时往前往后；文档里点链接，书点两边翻页。
    pub fn click(&mut self, x: f32, y: f32, right: bool) {
        if self.hand_was_busy() {
            return;
        }
        if self.show.is_some() {
            if right || !self.follow_at((x, y)) {
                self.step_show(!right);
            }
            return;
        }
        if self.reader.is_some() {
            return self.click_page((x, y), right);
        }
        if right {
            if self.desk() != Desk::Empty {
                self.ui().set_copies(self.is_photo());
                self.plan_menu((x, y));
                self.ui().invoke_media_menu(x, y);
            }
            return;
        }
        if self.has_plan() && !self.ui().global::<Side>().get_ruler() {
            return self.click_plan((x, y));
        }
        let video = self.desk() == Desk::Video && settings::now().click == 0;
        if video || self.desk() == Desk::Midi {
            self.act(Act::PlayPause);
        }
    }

    pub fn double_click(&mut self) {
        // 在动画上连着点，是点给动画的。
        if self.show.is_some() || self.flash.is_some() || self.pick_word() {
            return;
        }
        match settings::now().double {
            1 if self.desk() == Desk::Video => {
                // 单击那一下已经停住或接着放了；单击不管用的，这一下才算。
                if settings::now().click != 0 {
                    self.act(Act::PlayPause);
                }
            }
            2 if self.desk() == Desk::Video => {}
            _ => self.act(Act::Fullscreen),
        }
    }

    fn zoom_by(&mut self, factor: f32, at: Option<(f32, f32)>) {
        if self.reader.is_some() {
            return self.zoom_reader(factor, at);
        }
        if self.grid.is_some() {
            return self.zoom_table(factor, at);
        }
        if self.song().is_some() {
            return self.zoom_roll(self.roll_zoom * factor);
        }
        self.zoom_picture(factor, at);
    }

    /// 0 是看到全部，1 是原来的大小（文档是适合宽度）。
    fn fit(&mut self, all: bool) {
        if self.reader.is_some() {
            return self.fit_reader(all);
        }
        if let Some(g) = &mut self.grid {
            let ui = self.ui.unwrap();
            g.zoom_to(&ui, 1.0, None);
            g.layout(&ui);
            return self.toast("100%");
        }
        if self.song().is_some() {
            return self.zoom_roll(1.0);
        }
        self.fit_picture(all);
    }

    /// 现在是不是“看到全部”。
    fn fits(&self) -> bool {
        match (&self.reader, &self.item) {
            (Some(r), _) => r.strip.fit == Fit::Page,
            (_, Some(i)) if i.scene.is_some() => true,
            _ => self.view.is_fit(),
        }
    }

    fn ask_file(&self) {
        let dialog = rfd::AsyncFileDialog::new().set_title(t!("打开文件"));
        self.ask_with(
            dialog,
            |d| d.pick_files(),
            |a, all| {
                a.open_these(all.iter().map(|f| f.path().to_path_buf()).collect());
            },
        );
    }

    fn ask_sub(&self) {
        let mut d = rfd::AsyncFileDialog::new()
            .set_title(t!("选择字幕文件"))
            .add_filter(t!("字幕"), subs::TYPES);
        if let Some(dir) = self.path().and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        let visit = self.visit;
        self.ask(d, move |a, p| {
            if a.visit == visit {
                a.add_sub(p);
            } else {
                a.toast(edit::moved_on());
            }
        });
    }

    fn ask(&self, dialog: rfd::AsyncFileDialog, then: impl Fn(&mut App, &Path) + 'static) {
        self.ask_with(dialog, |d| d.pick_file(), move |a, f| then(a, f.path()));
    }

    /// `pick`：选一个，还是好几个。
    fn ask_with<T, F: Future<Output = Option<T>> + 'static>(
        &self,
        mut dialog: rfd::AsyncFileDialog,
        pick: impl FnOnce(rfd::AsyncFileDialog) -> F + 'static,
        then: impl FnOnce(&mut App, T) + 'static,
    ) {
        let me = self.me.clone();
        self.ui().window().with_winit_window(|w| {
            dialog = std::mem::take(&mut dialog).set_parent(w);
        });
        let _ = slint::spawn_local(async move {
            let picked = pick(dialog).await;
            if let (Some(f), Some(a)) = (picked, me.upgrade()) {
                then(&mut a.borrow_mut(), f);
            }
        });
    }

    /// 打开和跳转都完成了，画面已经是要的那一张。
    #[cfg(feature = "script")]
    pub fn settled(&self) -> bool {
        !self.loading
            && !self.looking()
            && self.drops_done()
            && self.asked.is_none()
            && self.playing.as_ref().is_none_or(|p| !p.pending())
            && (self.playing.as_ref().is_some_and(Playing::is_playing)
                || self.subs.as_ref().is_none_or(Subs::idle))
            && self.reader.as_ref().is_none_or(Reader::settled)
            && self.grid.as_ref().is_none_or(Grid::settled)
            && self.plan.as_ref().is_none_or(|p| !p.busy())
            && self
                .item
                .as_ref()
                .and_then(|i| i.scene.as_ref())
                .is_none_or(|s| !s.busy())
    }

    /// 给自动检查看的一行状态。
    #[cfg(feature = "script")]
    pub fn describe(&self) -> String {
        let now = Instant::now();
        let ui = self.ui();
        let mut s = format!(
            "{} | {} | {:?} | 缩放 {} | 画面 {:.0},{:.0} {:.0}x{:.0} | 音量 {} 静音 {} | 全屏 {} | 提示「{}」 | 消息「{}」",
            ui.get_place(),
            ui.get_name(),
            self.desk(),
            ui.get_zoom(),
            ui.get_pic_x(),
            ui.get_pic_y(),
            ui.get_pic_w(),
            ui.get_pic_h(),
            ui.get_volume(),
            ui.get_muted(),
            self.full,
            ui.get_toast(),
            ui.get_message(),
        );
        if let Some(m) = shine::state() {
            s += &format!(" | {m}");
        }
        let e = ui.global::<Edit>();
        if self.path().is_some() {
            let (name, n, own) = (e.get_name(), e.get_names().row_count(), e.get_own());
            s += &format!(" | 编辑「{name}」 {}/{n} 指定 {own}", e.get_sure());
        }
        let lock = ui.global::<Lock>();
        if lock.get_open() {
            s += &format!(" | 要密码，错了 {} 次", lock.get_tries());
        }
        if let Some(p) = &self.detail {
            s += &format!(" | 细节 {},{} {}x{}", p.x, p.y, p.w, p.h);
        }
        #[cfg(feature = "script")]
        if self.playing.is_some() {
            s += &format!(" | {}", self.describe_outlet());
        }
        s += &self.describe_flash();
        if self.shade != self.drawn {
            s += " | 明暗还没画上";
        }
        if !self.ways.is_empty() {
            let on = ui.get_ways().iter().filter(|w| w.on).count();
            s += &format!(" | 看法 {on}/{}", self.ways.len());
        }
        if let Some(r) = &self.reader {
            let d = ui.global::<Doc>();
            s += &format!(
                " | 页 {} / {} {:?} {:?} 纸 {} 备注 {} 字号 {} 章「{}」",
                d.get_page_no(),
                d.get_pages(),
                r.strip.flow,
                r.strip.fit,
                d.get_tone(),
                d.get_notes().chars().count(),
                d.get_letters(),
                d.get_chapter(),
            );
            let f = ui.global::<crate::Find>();
            s += &format!(
                " | {} | 查找 {}「{}」{} 光标 {} 去「{}」",
                r.words.describe(),
                f.get_open(),
                f.get_text(),
                f.get_count(),
                d.get_pointer(),
                d.get_address(),
            );
        }
        if let Some(g) = &self.grid {
            s += &format!(" | {}", g.describe());
        }
        if let Some(n) = &self.notes {
            s += &format!(" | {}", n.describe());
        }
        if let Some(l) = self.item.as_ref().filter(|l| l.pages > 1) {
            s += &format!(
                " | 部分 {} / {}「{}」",
                l.page + 1,
                l.pages,
                ui.get_page_name()
            );
        }
        let side = ui.global::<Side>();
        s += &format!(
            " | 目录 {}/{} 栏 {} 面板 {} 标签 {} 放映 {} 读数「{}」",
            ui.get_chapter_at() + 1,
            ui.get_chapters().row_count(),
            if side.get_has_rail() {
                i32::from(side.get_rail())
            } else {
                -1
            },
            side.get_panel(),
            side.get_tabs().row_count(),
            self.show.is_some(),
            side.get_readout(),
        );
        if self.song().is_some() {
            s += &format!(
                " | 「{}」「{}」「{}」 封面 {} | 列表 {}/{}",
                ui.get_song_title(),
                ui.get_song_artist(),
                ui.get_song_album(),
                ui.get_cover().size().width,
                ui.get_track_at() + 1,
                self.rows.row_count(),
            );
        }
        if let Some(r) = self.roll() {
            s += &format!(
                " | 卷帘 {} 方块 {} {}",
                r.describe(),
                self.quads.len(),
                self.smooth.take(),
            );
        }
        if let Some(w) = self.song().and_then(|s| s.words.as_ref()) {
            let at = ui.get_lyric_at();
            let line = usize::try_from(at)
                .ok()
                .and_then(|i| ui.get_lyrics().row_data(i));
            s += &format!(
                " | 歌词 {}/{} 跟唱 {}「{}」",
                at + 1,
                ui.get_lyrics().row_count(),
                w.timed,
                line.map_or_else(String::new, |l| l.text.replace('\n', " / ")),
            );
        }
        if !self.voices.list.is_empty() {
            let v = self.voices.list.iter();
            let names: Vec<_> = v.map(|v| format!("{} {}", v.label, v.note)).collect();
            s += &format!(
                " | 音轨 {}/{}：{}",
                self.voices.at().map_or(0, |i| i + 1),
                names.len(),
                names.join("、")
            );
        }
        if let Some(x) = &self.subs {
            let text = |m: ModelRc<crate::Caption>| {
                m.iter()
                    .map(|c| c.text.replace('\n', "/"))
                    .collect::<Vec<_>>()
                    .join("|")
            };
            s += &format!(
                " | 字幕 {} {:?} 共 {}：上「{}」下「{}」定位「{}」图 {}",
                ui.get_subs_on(),
                x.current().map(|c| &c.label),
                x.sources.len(),
                text(ui.get_caps_top()),
                text(ui.get_caps_bottom()),
                text(ui.get_caps_free()),
                ui.get_cap_pictures().row_count(),
            );
        }
        s += &format!(" | {} | {}", ui.get_speed(), ui.get_note());
        s += &format!(
            " | 设置 {} 在最前 {} 收起 {} 鼠标收起 {} 深色 {} 窗口 {:.0}x{:.0}",
            self.options.open,
            ui.get_top(),
            ui.get_idle(),
            ui.get_pointer_away(),
            ui.get_dark_ui(),
            ui.window().size().width as f32 / ui.window().scale_factor(),
            ui.window().size().height as f32 / ui.window().scale_factor(),
        );
        if self.song().is_some() {
            s += &format!(" | {}", self.describe_next());
        }
        let lacks = ui.get_lacks();
        if !lacks.is_empty() {
            s += &format!(" | 没读全「{}」", lacks.replace('\n', "；"));
        }
        if let Some(u) = self.upscale.status() {
            s += &format!(" | 超分 {} 每帧 {:?}", u.text(), self.upscale.took());
        }
        if let Some(p) = &self.playing {
            let (t, heard) = (p.time(now), p.heard(now));
            s += &format!(
                " | 播放 {} 时间 {:.3} / {} 帧 {:?} 声音 {} 差 {} 丢帧 {}",
                p.is_playing(),
                t.as_secs_f64(),
                ui.get_time_total(),
                p.frame_index(),
                heard.map_or("-".into(), |h| format!("{:.3}", h.as_secs_f64())),
                heard.map_or("-".into(), |h| format!(
                    "{:.1}ms",
                    (t.as_secs_f64() - h.as_secs_f64()) * 1e3
                )),
                p.dropped,
            );
            for (at, n, gap) in &p.losses {
                s += &format!(" [{at:.2}秒丢{n} 隔{gap:.0}ms]");
            }
        }
        s
    }
}
