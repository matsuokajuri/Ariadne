//! 程序的状态：打开了什么、放到哪儿、怎么显示。所有动作都从 [`App::act`] 进来。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Image, Model, ModelRc, Timer, TimerMode, VecModel, Weak};
use specular_anim::{FrameRef, Waker};
use specular_core::{CancelToken, Orientation};
use specular_subs::Track as Cues;
use specular_video::extras::Extras;

use crate::files;
use crate::gpu::Gpu;
use crate::input::{self, Act, Kind, Wheel};
use crate::loader::{self, Job, Loaded, Song};
use crate::lyrics::Words;
use crate::memory::{self, Left, Memory};
use crate::pixels;
use crate::playing::Playing;
use crate::roll::{self, Look, Quad, Roll};
use crate::scene::{Paint, Way};
use crate::sharp::{self, Ask, Got, Part};
use crate::subs::{self, Screen, Subs};
use crate::tracks::{self, Named};
use crate::view::{MAX_DEEP, MAX_ZOOM, Space, View};
use crate::voices::Voices;
use crate::{AppWindow, Choice, KeyName, Lyric, Track};

/// 左右键在视频里一次走多少。
const STEP: Duration = Duration::from_secs(5);
const VOLUME_STEP: f32 = 0.05;
const ZOOM_STEP: f32 = 1.25;
/// 一格滚轮的距离（逻辑像素）。
const NOTCH: f32 = 60.0;

/// 菜单里的倍速；`[` 和 `]` 也在这几档之间走。
const SPEEDS: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0];
/// 播放时隔多久存一次位置，万一没能正常关闭也丢不了多少。
const SAVE_EVERY: Duration = Duration::from_secs(10);

/// 手指按着动不到这么远算点击（逻辑像素，和界面里一致）。
const CLICK: f32 = 5.0;

/// 后台线程交回来的东西，带着编号；编号旧了就扔掉。
enum Reply {
    Opened(u64, Result<Box<Loaded>, String>),
    Names(u64, Vec<(usize, Named)>),
    /// 片子里带的字幕。
    Extras(u64, Box<Extras>),
    /// 选中的字幕读好了。
    Cues(u64, String, Result<Cues, String>),
    /// 放大后重画好了。
    Sharp(u64, Got),
}

/// “看法”菜单里能选的。
#[derive(Clone, Copy)]
enum Pick {
    Way(Way),
    Layer(usize),
    AllLayers,
}

/// 正按着卷帘拖。
#[derive(Clone, Copy)]
struct Grab {
    from: Duration,
    dx: f32,
    moved: bool,
}

pub struct App {
    ui: Weak<AppWindow>,
    me: std::rc::Weak<RefCell<App>>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
    /// 每次打开加一；旧的结果回来就扔掉。
    seq: u64,
    cancel: CancelToken,
    loading: bool,
    files: Vec<PathBuf>,
    at: usize,
    item: Option<Loaded>,
    /// “看法”菜单的每一行，分隔线是 `None`。
    ways: Vec<Option<Pick>>,
    /// 画面上叠着的清楚的那一块。
    detail: Option<Part>,
    /// 正在画哪一块，编号和取消。
    asked: Option<Part>,
    sharp_seq: u64,
    sharp_cancel: CancelToken,
    /// 开关过图层，整张图还没重画。
    stale: bool,
    /// 照片这样的画面，放大了也没有更多细节。
    plain: bool,
    /// 目录每一条在第几页。
    chapters: Vec<u32>,
    /// 正在解上一页时又要去的那页，解完就去。
    /// `files` 是播放列表里的，不是文件夹里的；全部接着放。
    queue: bool,
    want: Option<u32>,
    /// 正在去的那一页。
    going: Option<u32>,
    /// 翻回上一页时停在页尾。
    land_at_end: bool,
    level: Option<usize>,
    playing: Option<Playing>,
    /// 在放的文件，记播放位置用。
    mark: Option<String>,
    memory: Memory,
    saved_at: Instant,
    /// 换文件也保持，关掉程序才回到 1。
    speed: f64,
    subs: Option<Subs>,
    voices: Voices,
    view: View,
    /// 曲目列表的每一行是 `files` 里的第几个。
    tracks: Vec<usize>,
    /// 列表里此刻是哪些文件；没变就不重读歌名。
    listed: Vec<PathBuf>,
    list_seq: u64,
    list_cancel: CancelToken,
    rows: Rc<VecModel<Track>>,
    /// 这一首是接着上一首自动放的，放不了就再往下。
    auto: bool,
    roll_zoom: f32,
    grab: Option<Grab>,
    /// 卷帘上一次画的是什么，没变就不重画。
    painted: Option<(f64, Look, u64)>,
    quads: Vec<Quad>,
    #[cfg(feature = "script")]
    smooth: std::cell::RefCell<Smooth>,
    volume: f32,
    muted: bool,
    /// 自动检查时真的不出声，不管界面上的音量。
    silent: bool,
    full: bool,
    page_turned: Instant,
    pub gpu: Option<Gpu>,
    tick_timer: Timer,
    toast_timer: Timer,
    idle_timer: Timer,
    slow_timer: Timer,
    scene_timer: Timer,
    sharp_timer: Timer,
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
                files: Vec::new(),
                at: 0,
                item: None,
                ways: Vec::new(),
                detail: None,
                asked: None,
                sharp_seq: 0,
                sharp_cancel: CancelToken::new(),
                stale: false,
                plain: false,
                chapters: Vec::new(),
                queue: false,
                want: None,
                going: None,
                land_at_end: false,
                level: None,
                playing: None,
                mark: None,
                memory: Memory::load(Memory::place()),
                saved_at: Instant::now(),
                speed: 1.0,
                subs: None,
                voices: Voices::default(),
                view: View::default(),
                tracks: Vec::new(),
                listed: Vec::new(),
                list_seq: 0,
                list_cancel: CancelToken::new(),
                rows: Rc::default(),
                auto: false,
                roll_zoom: 1.0,
                grab: None,
                painted: None,
                quads: Vec::new(),
                #[cfg(feature = "script")]
                smooth: Default::default(),
                volume: 0.0,
                muted: false,
                silent: false,
                full: false,
                page_turned: Instant::now(),
                gpu: None,
                tick_timer: Timer::default(),
                toast_timer: Timer::default(),
                idle_timer: Timer::default(),
                slow_timer: Timer::default(),
                scene_timer: Timer::default(),
                sharp_timer: Timer::default(),
            })
        });
        let mut a = app.borrow_mut();
        a.volume = a.memory.volume();
        a.show_volume();
        a.show_speed();
        ui.set_tracks(ModelRc::from(Rc::clone(&a.rows)));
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
        let ui = self.ui.clone();
        Arc::new(move || {
            let _ = ui.upgrade_in_event_loop(|ui| ui.invoke_wake());
        })
    }

    pub fn kind(&self) -> Kind {
        self.item.as_ref().map_or(Kind::Empty, |i| i.kind)
    }

    // --- 打开 ---

    /// 拖进来的：字幕加给正在放的片子，歌词给正在放的歌，别的直接打开。
    pub fn dropped(&mut self, path: &Path) {
        if self.song().is_some_and(|s| s.roll.is_none()) && files::is_lyrics(path) {
            self.add_lyrics(path);
        } else if !subs::is_subtitle(path) {
            self.open(path);
        } else if self.subs.is_some() {
            self.add_sub(path);
        } else {
            self.toast("先打开视频，再把字幕拖进来");
        }
    }

    pub fn open(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if path.is_dir() {
            // 打开文件夹：从第一个文件开始。
            let (mut v, _) = files::siblings(&path.join("\u{0}"));
            v.retain(|p| p.is_file());
            match v.first().cloned() {
                Some(first) => self.open(&first),
                None => self.toast("这个文件夹里没有能打开的文件"),
            }
            return;
        }
        if specular_playlist::Kind::of_path(&path).is_some() {
            return self.open_list(&path);
        }
        let (v, at) = files::siblings(&path);
        self.queue = false;
        self.files = v;
        self.tracks.clear();
        self.at = at;
        self.load(false);
    }

    /// 播放列表：里面的文件按它的顺序放。不联网，所以网络地址跳过。
    fn open_list(&mut self, path: &Path) {
        let refuse = |a: &mut App, why: &str| {
            a.stop_playing();
            a.files = vec![path.to_path_buf()];
            a.at = 0;
            a.ui().set_name(files::name(path).into());
            a.ui().set_place("1 / 1".into());
            a.ui().set_has_files(false);
            a.clear_picture(why);
        };
        let read = || {
            let text = ariadne_read::text_of(std::fs::read(path).ok()?)?;
            let kind = specular_playlist::Kind::of_path(path)?;
            specular_playlist::read(text.as_bytes(), kind, path.parent()?).ok()
        };
        let Some(list) = read() else {
            return refuse(self, "这个播放列表读不出来");
        };
        let all = list.entries.len();
        let known: Vec<PathBuf> = list
            .entries
            .iter()
            .filter_map(|e| e.location.path().map(Path::to_path_buf))
            .collect();
        let online = all - known.len();
        let found: Vec<PathBuf> = known.iter().filter(|p| p.is_file()).cloned().collect();
        let lost = known.len() - found.len();
        if found.is_empty() {
            return refuse(
                self,
                match (all, online) {
                    (0, _) => "这个播放列表是空的",
                    (_, 0) => "列表里的文件都不在原来的位置了",
                    _ => "列表里是网络地址，Ariadne 只放本地文件",
                },
            );
        }
        self.queue = true;
        self.files = found;
        self.tracks.clear();
        self.at = 0;
        self.load(false);
        let mut skipped = Vec::new();
        if lost > 0 {
            skipped.push(format!("{lost} 个找不到的文件"));
        }
        if online > 0 {
            skipped.push(format!("{online} 个网络地址"));
        }
        if !skipped.is_empty() {
            self.toast(&format!("跳过了 {}", skipped.join("、")));
            self.hide_toast(Duration::from_secs(4));
        }
    }

    fn step_file(&mut self, forward: bool) {
        if self.files.len() < 2 {
            return self.toast(if self.queue {
                "播放列表里只有这一个文件"
            } else {
                "这个文件夹里没有别的文件了"
            });
        }
        let last = self.files.len() - 1;
        self.at = match (forward, self.at) {
            (true, at) if at == last => return self.toast("已经是最后一个文件"),
            (false, 0) => return self.toast("已经是第一个文件"),
            (true, at) => at + 1,
            (false, at) => at - 1,
        };
        self.load(false);
    }

    /// 点了曲目列表的第 `row` 行。
    pub fn play_track(&mut self, row: i32) {
        let at = usize::try_from(row)
            .ok()
            .and_then(|r| self.tracks.get(r).copied());
        if let Some(at) = at.filter(|&at| at != self.at) {
            self.at = at;
            self.load(false);
        }
    }

    /// 接着放列表里的下一首；已经是最后一首就停在这里。
    fn next_track(&mut self) -> bool {
        let next = if self.queue {
            Some(self.at + 1).filter(|&i| i < self.files.len())
        } else {
            self.tracks.iter().copied().find(|&i| i > self.at)
        };
        if let Some(at) = next {
            self.at = at;
            self.load(true);
        }
        next.is_some()
    }

    /// 打开 `files[at]`。旧画面留到新的准备好，中间不闪黑。
    fn load(&mut self, auto: bool) {
        self.auto = auto;
        let Some(path) = self.files.get(self.at).cloned() else {
            return;
        };
        self.stop_playing();
        self.want = None;
        self.going = None;
        // 上一个文件的提示不带到这一个。
        self.hide_toast(Duration::ZERO);
        self.start(Job::Open(path.clone()));
        let ui = self.ui();
        ui.set_name(files::name(&path).into());
        ui.set_place(format!("{} / {}", self.at + 1, self.files.len()).into());
        ui.set_has_files(self.files.len() > 1);
        self.after(&self.slow_timer, Duration::from_millis(400), |a| {
            if a.loading {
                a.clear_picture("正在打开…");
            }
        });
    }

    fn start(&mut self, job: Job) {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        self.seq += 1;
        self.loading = true;
        self.submit(job);
    }

    fn submit(&self, job: Job) {
        let (tx, seq, wake) = (self.tx.clone(), self.seq, self.waker());
        loader::run(job, self.cancel.clone(), move |r| {
            let _ = tx.send(Reply::Opened(seq, r.map(Box::new)));
            wake();
        });
    }

    fn clear_picture(&mut self, message: &str) {
        self.item = None;
        self.drop_detail();
        self.level = None;
        let ui = self.ui();
        ui.set_has_picture(false);
        ui.set_picture(Image::default());
        ui.set_message(message.into());
        ui.set_kind(0);
        ui.set_page(0);
        ui.set_note(slint::SharedString::default());
        ui.set_can_play(false);
        ui.set_playing(false);
        ui.set_long_doc(false);
        ui.set_ways(ModelRc::default());
        // 歌放不了时列表还在，点别的就能离开。
        let song = self.files.get(self.at).is_some_and(|p| files::is_sound(p));
        self.show_list(song);
    }

    fn stop_playing(&mut self) {
        self.remember();
        self.save_later();
        self.mark = None;
        self.subs = None;
        self.voices = Voices::default();
        self.show_voices();
        self.show_cues(Screen::default());
        self.tick_timer.stop();
        self.grab = None;
        if let Some(p) = self.playing.take() {
            p.set_volume(0.0, true);
            // 关声音设备要等一下，别让界面等。
            specular_thread::spawn("ariadne-drop", move || drop(p));
        }
    }

    fn finish_jobs(&mut self) {
        while let Ok(r) = self.rx.try_recv() {
            match r {
                Reply::Opened(seq, _) if seq != self.seq => {}
                Reply::Opened(_, Ok(l)) => {
                    self.opened(*l);
                    self.going = None;
                    if let Some(n) = self.want.take() {
                        self.go_page(n);
                    }
                }
                Reply::Opened(_, Err(why)) => {
                    self.loading = false;
                    if !(self.auto && self.next_track()) {
                        self.clear_picture(&why);
                    }
                }
                Reply::Extras(seq, _) | Reply::Cues(seq, ..) if seq != self.seq => {}
                Reply::Extras(_, x) => {
                    if let Some(id) = self.voices.found(&x.audio) {
                        self.listen(id);
                    }
                    self.show_voices();
                    if let Some(s) = &mut self.subs {
                        s.found(*x);
                        self.read_sub();
                    }
                }
                Reply::Cues(_, key, r) => self.sub_ready(key, r),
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
            }
        }
    }

    fn opened(&mut self, mut l: Loaded) {
        self.loading = false;
        self.slow_timer.stop();
        self.join_series(&l);
        let turned = self.land_at_end || self.same_doc(&l);
        let movie = l.kind == Kind::Timeline;
        let page = match &l.song {
            None => 0,
            Some(Song { roll: None, .. }) => 1,
            Some(_) => 2,
        };
        let animated = l.session.animation().is_some();
        let session = Arc::clone(&l.session);
        let video = movie && l.song.is_none();
        self.level = None;
        let ui = self.ui();
        ui.set_message(slint::SharedString::default());
        ui.set_backdrop(l.alpha);
        ui.set_kind(match l.kind {
            Kind::Empty => 0,
            Kind::Image => 1,
            Kind::Pages => 2,
            Kind::Timeline => 3,
            Kind::Solid => 4,
        });
        if !l.note.is_empty() {
            ui.set_note(l.note.as_str().into());
        }
        ui.set_can_play(animated);
        ui.set_playing(false);
        ui.set_progress(0.0);
        ui.set_time_hover(slint::SharedString::default());
        if movie {
            ui.set_has_picture(false);
        }
        ui.set_page(page);
        if let Some(s) = &l.song {
            ui.set_song_title(s.named.title.as_str().into());
            ui.set_song_artist(s.named.artist.as_str().into());
            ui.set_song_album(s.named.album.as_str().into());
            ui.set_cover_aspect(l.size.0 / l.size.1);
            ui.set_cover(Image::default());
            ui.set_haze(s.haze.clone().map(Image::from_rgba8).unwrap_or_default());
        }
        if turned
            && let (Some(new), Some(old)) = (
                &mut l.scene,
                self.item.as_ref().and_then(|i| i.scene.as_ref()),
            )
        {
            new.like(old);
        }
        if !turned || l.doc.is_none() {
            self.show_contents(l.contents.as_deref().unwrap_or_default());
        }
        if turned
            && let (Some(new), Some(old)) = (
                &mut l.sheet,
                self.item.as_ref().and_then(|i| i.sheet.as_ref()),
            )
        {
            new.like(old);
            self.stale = true;
        } else {
            self.stale = false;
        }
        ui.set_flat(l.sheet.is_some());
        self.drop_detail();
        self.plain = movie;
        self.item = Some(l);
        self.show_page();
        self.show_ways();
        self.show_lyrics();
        self.show_list(page > 0);
        if turned {
            // 翻页不改缩放，只回到页首（往回翻则到页尾）。
            if !self.view.is_fit() {
                let s = self.space();
                self.view.move_to_edge(!self.land_at_end, s);
            }
        } else {
            self.view = View::default();
        }
        self.land_at_end = false;
        if animated {
            let left = if movie {
                self.recall()
            } else {
                Left::default()
            };
            match Playing::new(&session, movie, left.voice, self.waker()) {
                Ok(p) => self.playing = p,
                Err(e) => self.toast(&ariadne_read::reason(&e.to_string())),
            }
            if movie {
                self.resume(video, left);
            }
        } else if movie {
            self.toast("这个文件的声音暂时放不了");
            if self.auto && self.next_track() {
                return;
            }
        }
        self.layout();
        self.tick();
    }

    /// 一层一个文件的扫描已经合成一套，换文件时就不再一层层停。
    fn join_series(&mut self, l: &Loaded) {
        let Some(own) = self.files.get(self.at).cloned() else {
            return;
        };
        let members: std::collections::HashSet<_> =
            ariadne_read::members(&*l.session).into_iter().collect();
        if !members.contains(&own) || self.files.len() < 2 {
            return;
        }
        self.files.retain(|p| *p == own || !members.contains(p));
        self.at = self.files.iter().position(|p| *p == own).unwrap_or(0);
        let ui = self.ui();
        ui.set_place(format!("{} / {}", self.at + 1, self.files.len()).into());
        ui.set_has_files(self.files.len() > 1);
    }

    fn show_contents(&mut self, c: &[specular_decode::ContentsEntry]) {
        // 没有落点的条目（只是分组）去它下面第一条的那页。
        let mut next = 0;
        let mut pages: Vec<u32> = c
            .iter()
            .rev()
            .map(|e| {
                next = e.page.unwrap_or(next);
                next
            })
            .collect();
        pages.reverse();
        self.chapters = pages;
        self.ui()
            .set_chapters(choices(c.iter().zip(&self.chapters).map(|(e, p)| Choice {
                text: ("　".repeat(e.depth.min(6) as usize) + e.title.trim()).into(),
                note: format!("{}", p + 1).into(),
                on: false,
                ..Choice::default()
            })));
    }

    /// 页码、页名、目录里正看的那一条、进度。
    fn show_page(&self) {
        let Some(l) = &self.item else { return };
        let ui = self.ui();
        let paged = matches!(l.kind, Kind::Pages | Kind::Solid);
        ui.set_pages(format!("{} / {}", l.page + 1, l.pages).into());
        // 三四页的用不着进度条。
        ui.set_many(l.pages > 1);
        ui.set_long_doc(paged && l.pages > 4);
        let at = self.chapters.iter().rposition(|&p| p <= l.page);
        let chapter = at.and_then(|i| ui.get_chapters().row_data(i));
        ui.set_page_name(match chapter.filter(|_| l.label.is_empty()) {
            Some(c) => c.text.trim().into(),
            None => l.label.as_str().into(),
        });
        if paged {
            ui.set_chapter_at(at.map_or(-1, |i| i as i32));
            ui.set_progress(l.page as f32 / (l.pages.max(2) - 1) as f32);
        }
    }

    fn show_ways(&mut self) {
        let line = || (None, Choice::default());
        let mut rows: Vec<(Option<Pick>, Choice)> = Vec::new();
        if let Some(s) = self.item.as_ref().and_then(|i| i.scene.as_ref()) {
            rows.extend(s.ways().into_iter().map(|w| match w {
                Some((way, name, on)) => (
                    Some(Pick::Way(way)),
                    Choice {
                        text: name.into(),
                        on,
                        ..Choice::default()
                    },
                ),
                None => line(),
            }));
        } else if let Some(s) = self.item.as_ref().and_then(|i| i.sheet.as_ref()) {
            let layers = s.layers();
            // 只有一层就没什么可选的。
            if layers.len() > 1 {
                rows.push((
                    Some(Pick::AllLayers),
                    Choice {
                        text: "全部图层".into(),
                        on: layers.iter().all(|l| l.shown),
                        ..Choice::default()
                    },
                ));
                rows.push(line());
                rows.extend(layers.into_iter().map(|l| {
                    let [r, g, b] = l.color;
                    (
                        Some(Pick::Layer(l.index)),
                        Choice {
                            text: l.name.into(),
                            on: l.shown,
                            swatch: slint::Color::from_rgb_u8(r, g, b),
                            ..Choice::default()
                        },
                    )
                }));
            }
        }
        let (ways, rows): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let ui = self.ui();
        ui.set_way_lines(ways.iter().filter(|w| w.is_none()).count() as i32);
        // 原地改勾选，长列表滚到哪儿就停在哪儿。
        let old = ui.get_ways();
        if old.row_count() == rows.len() && !rows.is_empty() {
            for (i, r) in rows.into_iter().enumerate() {
                if old.row_data(i).as_ref() != Some(&r) {
                    old.set_row_data(i, r);
                }
            }
        } else {
            ui.set_ways(choices(rows.into_iter()));
        }
        self.ways = ways;
    }

    pub fn pick_way(&mut self, row: i32) {
        let way = usize::try_from(row)
            .ok()
            .and_then(|i| self.ways.get(i).copied().flatten());
        let (Some(way), Some(item)) = (way, &mut self.item) else {
            return;
        };
        match (way, &mut item.scene, &mut item.sheet) {
            (Pick::Way(w), Some(s), _) => s.pick(w),
            (Pick::Layer(i), _, Some(s)) => s.toggle(i),
            (Pick::AllLayers, _, Some(s)) => s.toggle_all(),
            _ => return,
        }
        if item.sheet.is_some() {
            self.stale = true;
            self.sharpen();
        }
        self.show_ways();
        self.layout();
    }

    pub fn pick_chapter(&mut self, row: i32) {
        let page = usize::try_from(row)
            .ok()
            .and_then(|i| self.chapters.get(i).copied());
        if let Some(n) = page {
            self.go_page(n);
        }
    }

    /// 正要放的文件上次的情况。
    fn recall(&mut self) -> Left {
        self.mark = self.files.get(self.at).and_then(|p| memory::key(p));
        self.mark
            .as_deref()
            .map(|k| self.memory.get(k))
            .unwrap_or_default()
    }

    /// 刚打开的音视频：接着上次的地方放，找它的字幕和音轨。
    fn resume(&mut self, video: bool, left: Left) {
        let Some(path) = self.files.get(self.at).cloned() else {
            return;
        };
        let now = Instant::now();
        if let Some(p) = &mut self.playing {
            p.set_speed(self.speed, now);
            // 自动接着放下一首时从头开始。
            if let Some(at) = left.position.filter(|_| !self.auto) {
                let (at, d) = (
                    Duration::from_secs_f64(at),
                    p.duration().unwrap_or_default(),
                );
                p.start_from(at);
                self.toast(&format!("从 {} 接着放", clock(at, d)));
                self.ui().set_toast_button("从头放".into());
                self.hide_toast(Duration::from_secs(5));
            }
        }
        if !video {
            return;
        }
        self.voices = Voices::new(left.voice);
        self.subs = Some(Subs::new(&path, left.subtitle));
        self.read_sub();
        let source = self.item.as_ref().map(|i| Arc::clone(i.session.source()));
        if let Some(source) = source {
            let (tx, seq, wake) = (self.tx.clone(), self.seq, self.waker());
            specular_thread::spawn("ariadne-extras", move || {
                let x = specular_video::extras::read(source.bytes());
                let _ = tx.send(Reply::Extras(seq, Box::new(x)));
                wake();
            });
        }
    }

    /// 记下在放的文件此刻的情况（先记在内存里）。
    fn remember(&mut self) {
        let (Some(p), Some(key)) = (&self.playing, &self.mark) else {
            return;
        };
        let d = p.duration().unwrap_or_default();
        let at = (!p.finished())
            .then(|| memory::worth(p.time(Instant::now()), d, self.song().is_some()))
            .flatten();
        let left = Left {
            position: at,
            subtitle: self.subs.as_ref().and_then(Subs::remembered),
            voice: self.voices.remembered(),
            ..Left::default()
        };
        self.memory.put(key, left);
    }

    /// 在后台写到磁盘，不耽误画面。
    fn save_later(&mut self) {
        self.saved_at = Instant::now();
        let m = self.memory.clone();
        specular_thread::spawn("ariadne-save", move || m.save());
    }

    /// 窗口关了：记住放到哪儿再退出。
    pub fn quit(&mut self) {
        self.remember();
        self.memory.save();
        // 接下来可能还要等一会儿临时文件，窗口都关了，声音不能还响着。
        if let Some(p) = &self.playing {
            p.set_volume(0.0, true);
        }
    }

    fn same_doc(&self, l: &Loaded) -> bool {
        match (self.item.as_ref().and_then(|i| i.doc.as_ref()), &l.doc) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// 列出同一文件夹里的曲目，并标出正在放的这一首。
    fn show_list(&mut self, on: bool) {
        self.ui().set_song_list(on);
        if !on {
            return;
        }
        self.tracks = (0..self.files.len())
            .filter(|&i| self.queue || i == self.at || files::is_sound(&self.files[i]))
            .collect();
        let at = self.tracks.iter().position(|&i| i == self.at).unwrap_or(0);
        let listed: Vec<_> = self.tracks.iter().map(|&i| self.files[i].clone()).collect();
        if listed != self.listed {
            // 先用文件名顶着，读到歌名再换。
            self.rows.set_vec(
                listed
                    .iter()
                    .map(|p| row(&Named::of_file(p)))
                    .collect::<Vec<_>>(),
            );
            self.listed = listed;
            self.list_seq += 1;
            self.list_cancel.cancel();
            self.list_cancel = CancelToken::new();
            let (tx, seq, wake) = (self.tx.clone(), self.list_seq, self.waker());
            tracks::read(
                self.listed.clone(),
                at,
                self.list_cancel.clone(),
                move |names| {
                    let _ = tx.send(Reply::Names(seq, names));
                    wake();
                },
            );
        }
        let ui = self.ui();
        ui.set_track_at(at as i32);
        ui.invoke_reveal_track();
    }

    fn song(&self) -> Option<&Song> {
        self.item.as_ref()?.song.as_ref()
    }

    fn roll(&self) -> Option<&Roll> {
        self.song()?.roll.as_ref()
    }

    // --- 显示 ---

    fn space(&self) -> Space {
        let ui = self.ui();
        let sf = ui.window().scale_factor().max(0.1);
        let (size, grow) = self.item.as_ref().map_or(((1.0, 1.0), false), |i| {
            let k = if i.paper { 1.0 } else { 1.0 / sf };
            ((i.size.0 * k, i.size.1 * k), i.grow)
        });
        let deep = self.item.as_ref().is_some_and(|i| i.sheet.is_some());
        Space {
            content: size,
            win: (ui.get_area_w().max(1.0), ui.get_area_h().max(1.0)),
            grow,
            max: if deep { MAX_DEEP } else { MAX_ZOOM },
        }
    }

    /// 按当前缩放摆好画面，并换上清晰度合适的一级。
    pub fn layout(&mut self) {
        let ui = self.ui();
        let (w, h) = self.space().win;
        if let Some(scene) = self.scene() {
            // 三维画面铺满整个区域，由 `paint` 按镜头画。
            scene.refit((w, h));
            ui.set_pic_x(0.0);
            ui.set_pic_y(0.0);
            ui.set_pic_w(w);
            ui.set_pic_h(h);
            ui.set_zoom(format!("{:.0}%", scene.zoom() * 100.0).into());
            ui.window().request_redraw();
            return;
        }
        let Some(item) = &self.item else { return };
        if let Some(song) = &item.song {
            if let Some(roll) = &song.roll {
                let names = roll.names(look(&ui, self.roll_zoom));
                ui.set_key_names(ModelRc::new(VecModel::from_iter(names.into_iter().map(
                    |(name, y)| KeyName {
                        name: name.into(),
                        y,
                    },
                ))));
                ui.set_zoom(format!("{:.0}%", self.roll_zoom * 100.0).into());
                ui.window().request_redraw();
            }
            let need = ui.get_cover_side() * ui.window().scale_factor();
            let level = item
                .levels
                .iter()
                .rposition(|l| l.width().max(l.height()) as f32 >= need * 0.999)
                .unwrap_or(0);
            if self.level != Some(level)
                && let Some(l) = item.levels.get(level)
            {
                self.level = Some(level);
                ui.set_cover(Image::from_rgba8(l.clone()));
            }
            return;
        }
        let s = self.space();
        let r = self.view.rect(s);
        ui.set_pic_x(r.x);
        ui.set_pic_y(r.y);
        ui.set_pic_w(r.w);
        ui.set_pic_h(r.h);
        ui.set_zoom(format!("{:.0}%", self.percent(s)).into());
        self.watch_detail();
        let Some(item) = &self.item else { return };
        // 动图由播放器给画面。
        if item.levels.is_empty() || item.kind != Kind::Timeline && self.playing.is_some() {
            return;
        }
        let need = r.w * ui.window().scale_factor();
        let level = item
            .levels
            .iter()
            .rposition(|l| l.width() as f32 >= need * 0.999)
            .unwrap_or(0);
        if self.level != Some(level) {
            self.level = Some(level);
            ui.set_picture(Image::from_rgba8(item.levels[level].clone()));
            ui.set_has_picture(true);
        }
    }

    /// 界面换了深浅，图纸的底色也换。
    pub fn themed(&mut self) {
        sharp::set_dark(self.ui().get_dark_ui());
        if self.item.as_ref().is_some_and(|i| i.sheet.is_some()) {
            self.stale = true;
            self.show_ways();
            self.sharpen();
        }
    }

    /// 此刻放大到百分之几。
    fn percent(&self, s: Space) -> f32 {
        let free = self.item.as_ref().is_some_and(|i| i.free);
        self.view.zoom(s) / if free { s.fit() } else { 1.0 } * 100.0
    }

    /// 画面在窗口里的大小和位置，物理像素。
    fn place(&self, spare: f64) -> Option<Part> {
        let s = self.space();
        let r = self.view.rect(s);
        let unit = f64::from(self.ui().window().scale_factor().max(0.1));
        let px = |v: f32| f64::from(v) * unit;
        // 一张贴图放得下多少就多画多少。
        let room = f64::from(pixels::MAX_SIDE) / px(s.win.0.max(s.win.1));
        Part::seen(
            (px(r.w), px(r.h)),
            (px(r.x), px(r.y)),
            (px(s.win.0), px(s.win.1)),
            spare.min((room - 1.0) / 2.0).max(0.0),
        )
    }

    /// 叠着的那一块跟着画面走；现有的像素不够清楚就去重画。
    fn watch_detail(&mut self) {
        let ui = self.ui();
        let r = self.view.rect(self.space());
        if let Some(p) = &self.detail {
            let (kx, ky) = (f64::from(r.w) / p.full.0, f64::from(r.h) / p.full.1);
            ui.set_detail_x(r.x + (f64::from(p.x) * kx) as f32);
            ui.set_detail_y(r.y + (f64::from(p.y) * ky) as f32);
            ui.set_detail_w((f64::from(p.w) * kx) as f32);
            ui.set_detail_h((f64::from(p.h) * ky) as f32);
        }
        let Some(item) = &self.item else { return };
        let Some(have) = item.levels.first().filter(|_| !self.plain) else {
            return;
        };
        let need = f64::from(r.w * ui.window().scale_factor());
        if item.sheet.is_none() && need <= f64::from(have.width()) * 1.05 {
            return self.drop_detail();
        }
        let Some(seen) = self.place(0.0) else { return };
        let done = |p: &Option<Part>| p.is_some_and(|p| p.covers(&seen));
        if done(&self.detail) || done(&self.asked) {
            return;
        }
        self.after(&self.sharp_timer, Duration::from_millis(40), App::sharpen);
    }

    fn drop_detail(&mut self) {
        self.sharp_seq += 1;
        self.sharp_cancel.cancel();
        self.sharp_timer.stop();
        self.asked = None;
        if self.detail.take().is_some() {
            let ui = self.ui();
            ui.set_has_detail(false);
            ui.set_detail(Image::default());
        }
    }

    fn sharpen(&mut self) {
        let part = self.place(0.25);
        let Some(item) = &self.item else { return };
        let ask = Ask {
            session: Arc::clone(&item.session),
            sheet: item.sheet.clone(),
            part,
            unit: f64::from(self.ui().window().scale_factor()),
            whole: self.stale,
        };
        self.asked = part;
        self.sharp_seq += 1;
        self.sharp_cancel.cancel();
        self.sharp_cancel = CancelToken::new();
        let (tx, seq, wake) = (self.tx.clone(), self.sharp_seq, self.waker());
        sharp::run(ask, self.sharp_cancel.clone(), move |got| {
            let _ = tx.send(Reply::Sharp(seq, got));
            wake();
        });
    }

    fn sharpened(&mut self, got: Got) {
        self.asked = None;
        let Some(item) = &mut self.item else { return };
        if let Some(w) = got.whole {
            item.levels = w;
            self.level = None;
            self.stale = false;
        }
        match got.detail {
            Some((part, pixels)) => {
                let ui = self.ui();
                ui.set_detail(Image::from_rgba8(pixels));
                ui.set_has_detail(true);
                self.detail = Some(part);
            }
            None => self.plain = item.sheet.is_none(),
        }
        self.layout();
    }

    fn show_frame(&mut self, f: &FrameRef) {
        let Some(item) = &self.item else { return };
        if item.song.is_some() {
            return;
        }
        let o: Orientation = item.session.info().orientation;
        let texture = self.gpu.as_mut().and_then(|g| g.convert(&f.raster, o));
        let image = match texture.map(Image::try_from) {
            Some(Ok(i)) => i,
            _ => match pixels::to_rgba(f.raster.clone(), o) {
                Ok(r) => {
                    let r = pixels::within_limit(r);
                    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                        &r.data, r.w, r.h,
                    ))
                }
                Err(e) => return self.toast(&e),
            },
        };
        let ui = self.ui();
        ui.set_picture(image);
        ui.set_has_picture(true);
    }

    /// 三维画面按镜头重画；还在读的边读边画。
    fn paint_scene(&mut self) {
        let ui = self.ui();
        let unit = ui.window().scale_factor().max(0.1);
        let side = |v: f32| (v * unit).round().clamp(1.0, pixels::MAX_SIDE as f32) as u32;
        let size = (side(ui.get_area_w()), side(ui.get_area_h()));
        let Some(scene) = self.item.as_mut().and_then(|i| i.scene.as_mut()) else {
            return;
        };
        let more = match scene.paint(size, unit) {
            Paint::Same => false,
            Paint::Later => true,
            Paint::New(t, more) => {
                match Image::try_from(t) {
                    Ok(i) => {
                        ui.set_picture(i);
                        ui.set_has_picture(true);
                    }
                    Err(e) => eprintln!("三维画面画不出来：{e}"),
                }
                more
            }
        };
        if more {
            self.after(&self.scene_timer, Duration::from_millis(15), |a| {
                a.ui().window().request_redraw();
            });
        }
    }

    /// 窗口就要刷新了：把卷帘画到此刻。在放的时候接着要下一次刷新，跟着屏幕的节奏滚。
    pub fn paint(&mut self) {
        // 正换文件时留着旧画面。
        if self.loading {
            return;
        }
        if self.item.as_ref().is_some_and(|i| i.scene.is_some()) {
            return self.paint_scene();
        }
        let Some(roll) = self
            .item
            .as_ref()
            .and_then(|i| i.song.as_ref()?.roll.as_ref())
        else {
            return;
        };
        let Some(gpu) = &mut self.gpu else { return };
        let ui = self.ui.unwrap();
        let look = look(&ui, self.roll_zoom);
        let now = Instant::now();
        let t = match (&self.grab, &self.playing) {
            (Some(g), Some(p)) if g.moved => g.time(look, p),
            (_, Some(p)) => p.time(now).as_secs_f64(),
            _ => 0.0,
        };
        if self.painted != Some((t, look, self.seq)) {
            self.painted = Some((t, look, self.seq));
            roll.scene(t, look, &mut self.quads);
            let texture = gpu.draw(&self.quads, (look.w as u32, look.h as u32), roll::BACK);
            match Image::try_from(texture) {
                Ok(i) => ui.set_roll(i),
                Err(e) => eprintln!("卷帘画不出来：{e}"),
            }
            #[cfg(feature = "script")]
            self.smooth.get_mut().paint(now, t);
        }
        if self.playing.as_ref().is_some_and(Playing::is_playing) {
            ui.window().request_redraw();
        }
    }

    // --- 播放 ---

    /// 后台有结果、或者到了该换画面的时候。
    pub fn tick(&mut self) {
        self.finish_jobs();
        let now = Instant::now();
        let Some(p) = &mut self.playing else { return };
        let r = p.tick(now, self.volume, self.muted || self.silent);
        let silence = p.take_silence();
        let error = p.error();
        let ended = p.ended();
        let song = self.song().is_some();
        if let Some(f) = r.show {
            self.show_frame(&f);
        }
        self.follow_subs(now);
        if self.saved_at.elapsed() > SAVE_EVERY
            && self.playing.as_ref().is_some_and(Playing::is_playing)
        {
            self.remember();
            self.save_later();
        }
        if let Some(why) = silence {
            use specular_video::audio::Silence as S;
            match why {
                S::NoTrack => {}
                S::Unsupported(c) if song => {
                    self.toast(&format!("放不了：{c} 声音暂时不支持"));
                    if self.auto && self.next_track() {
                        return;
                    }
                }
                S::Unsupported(c) => self.voice_failed(&c),
                S::NoDevice(_) => self.toast("没有可用的声音设备"),
                S::Failed(_) => self.toast("声音解码中断了"),
            }
        }
        if let Some(e) = error {
            self.toast(&format!("播放中断：{e}"));
        }
        self.show_transport(now);
        if let Some(at) = r.next_deadline {
            self.after(
                &self.tick_timer,
                at.saturating_duration_since(now),
                App::tick,
            );
        }
        if self.roll().is_some() {
            self.ui().window().request_redraw();
        }
        if song && ended {
            self.next_track();
        }
    }

    fn show_transport(&self, now: Instant) {
        let Some(p) = &self.playing else { return };
        let ui = self.ui();
        ui.set_playing(p.is_playing());
        let (t, d) = (p.time(now), p.duration().unwrap_or_default());
        // 总长四舍五入（2.99 秒是 3 秒的片子），放完时两边一致。
        let total = Duration::from_secs((d.as_secs_f64() + 0.5) as u64);
        let t = if p.finished() { d } else { t };
        ui.set_time_now(clock(if p.finished() { total } else { t }, d).into());
        ui.set_time_total(clock(total, d).into());
        ui.set_progress(if d.is_zero() {
            0.0
        } else {
            (t.as_secs_f64() / d.as_secs_f64()) as f32
        });
        if let Some(w) = self.song().and_then(|s| s.words.as_ref()) {
            ui.set_lyric_at(w.at(t.as_secs_f64()).map_or(-1, |i| i as i32));
        }
    }

    fn at_fraction(&self, f: f32) -> Option<Duration> {
        let d = self.playing.as_ref()?.duration()?;
        Some(d.mul_f64(f64::from(f).clamp(0.0, 1.0)))
    }

    /// 进度条上的位置是第几页。
    fn page_at(&self, f: f32) -> Option<u32> {
        let l = self
            .item
            .as_ref()
            .filter(|l| matches!(l.kind, Kind::Pages | Kind::Solid))?;
        Some((f.clamp(0.0, 1.0) * (l.pages - 1) as f32).round() as u32)
    }

    pub fn hover_time(&mut self, f: f32) {
        if let Some(n) = self.page_at(f) {
            let i = self.chapters.iter().rposition(|&p| p <= n);
            let name = i.and_then(|i| self.ui().get_chapters().row_data(i));
            let text = match name {
                Some(c) => format!("{} · {}", n + 1, c.text.trim()),
                None => format!("{}", n + 1),
            };
            return self.ui().set_time_hover(text.into());
        }
        if let Some(p) = &mut self.playing {
            p.prepare_scrub();
        }
        if let Some(t) = self.at_fraction(f) {
            let d = self
                .playing
                .as_ref()
                .and_then(Playing::duration)
                .unwrap_or_default();
            self.ui().set_time_hover(clock(t, d).into());
        }
    }

    pub fn scrub(&mut self, f: f32) {
        self.hover_time(f);
        if let Some(n) = self.page_at(f) {
            return self.go_page(n);
        }
        if let (Some(t), Some(p)) = (self.at_fraction(f), &mut self.playing) {
            p.scrub(t);
            self.tick();
        }
    }

    pub fn seek(&mut self, f: f32) {
        if let Some(n) = self.page_at(f) {
            return self.go_page(n);
        }
        if let (Some(t), Some(p)) = (self.at_fraction(f), &mut self.playing) {
            p.seek(t);
            self.tick();
        }
    }

    fn seek_by(&mut self, forward: bool) {
        let now = Instant::now();
        let Some(p) = &mut self.playing else { return };
        let (at, d) = (p.time(now), p.duration().unwrap_or_default());
        let t = if forward {
            (at + STEP).min(d)
        } else {
            at.saturating_sub(STEP)
        };
        p.seek(t);
        self.toast(&format!(
            "{}  {}",
            if forward {
                "前进 5 秒"
            } else {
                "后退 5 秒"
            },
            clock(t, d)
        ));
        self.tick();
    }

    // --- 倍速 ---

    pub fn pick_speed(&mut self, i: i32) {
        if let Some(&v) = usize::try_from(i).ok().and_then(|i| SPEEDS.get(i)) {
            self.set_speed(v);
        }
    }

    fn step_speed(&mut self, up: bool) {
        let next = if up {
            SPEEDS.iter().find(|v| **v > self.speed)
        } else {
            SPEEDS.iter().rev().find(|v| **v < self.speed)
        };
        self.set_speed(next.copied().unwrap_or(self.speed));
    }

    fn set_speed(&mut self, v: f64) {
        self.speed = v;
        if let Some(p) = &mut self.playing {
            p.set_speed(v, Instant::now());
        }
        self.show_speed();
        self.toast(&format!("{v}× 速度"));
        self.tick();
    }

    fn show_speed(&self) {
        let ui = self.ui();
        ui.set_speed(format!("{}×", self.speed).into());
        ui.set_speeds(choices(SPEEDS.iter().map(|v| {
            Choice {
                text: if *v == 1.0 {
                    "正常".into()
                } else {
                    format!("{v}×").into()
                },
                note: match *v {
                    0.5 => "[",
                    3.0 => "]",
                    _ => "",
                }
                .into(),
                on: *v == self.speed,
                ..Choice::default()
            }
        })));
    }

    // --- 字幕 ---

    /// 菜单里选了第 `row` 条；-1 是不显示。
    pub fn pick_sub(&mut self, row: i32) {
        let Some(s) = &mut self.subs else { return };
        if let Ok(row) = usize::try_from(row) {
            s.choose(row);
        }
        self.show_subs(row >= 0);
    }

    fn add_sub(&mut self, file: &Path) {
        if let Some(s) = &mut self.subs {
            s.add(file);
            self.show_subs(true);
        }
    }

    fn toggle_subs(&mut self) {
        let Some(s) = &mut self.subs else { return };
        if s.sources.is_empty() {
            return self.toast("这个视频没有字幕");
        }
        let on = !(self.memory.subtitles() && s.current().is_some());
        if on && s.current().is_none() {
            s.choose(0);
        }
        self.show_subs(on);
    }

    fn show_subs(&mut self, on: bool) {
        self.memory.set_subtitles(on);
        let name = self
            .subs
            .as_ref()
            .and_then(Subs::current)
            .map(|c| c.label.clone());
        self.toast(&match name.filter(|_| on) {
            Some(n) => format!("字幕：{n}"),
            None => "字幕已关闭".into(),
        });
        self.read_sub();
        self.tick();
    }

    /// 更新菜单；选中的那条还没读就去读。
    fn read_sub(&mut self) {
        let on = self.memory.subtitles();
        let Some(s) = &mut self.subs else { return };
        s.refresh();
        let ui = self.ui.unwrap();
        ui.set_subs(choices(s.sources.iter().map(|c| Choice {
            text: c.label.as_str().into(),
            note: c.note.as_str().into(),
            on: Some(&c.key) == s.chosen.as_ref(),
            ..Choice::default()
        })));
        ui.set_subs_on(on && s.current().is_some());
        if let Some(job) = s.job().filter(|_| on) {
            let (tx, seq, wake) = (self.tx.clone(), self.seq, self.waker());
            specular_thread::spawn("ariadne-subs", move || {
                let (key, r) = job();
                let _ = tx.send(Reply::Cues(seq, key, r));
                wake();
            });
        }
    }

    fn sub_ready(&mut self, key: String, r: Result<Cues, String>) {
        let Some(s) = &mut self.subs else { return };
        if s.chosen.as_ref() != Some(&key) {
            return;
        }
        match r {
            Ok(t) => s.loaded(key, t),
            Err(e) => {
                s.failed(key);
                self.toast(&format!("字幕{e}"));
                self.read_sub();
            }
        }
    }

    /// 换上此刻该显示的字幕。
    fn follow_subs(&mut self, now: Instant) {
        let on = self.memory.subtitles();
        let aspect = self.item.as_ref().map_or(1.0, |i| i.size.0 / i.size.1);
        let (Some(s), Some(p)) = (&mut self.subs, &self.playing) else {
            return;
        };
        if let Some(screen) = s.at(p.time(now).as_secs_f64(), on, aspect) {
            self.show_cues(screen);
        }
    }

    fn show_cues(&self, s: Screen) {
        let ui = self.ui();
        ui.set_caps_bottom(ModelRc::new(VecModel::from(s.bottom)));
        ui.set_caps_top(ModelRc::new(VecModel::from(s.top)));
        ui.set_caps_free(ModelRc::new(VecModel::from(s.free)));
        ui.set_cap_pictures(ModelRc::new(VecModel::from(s.pictures)));
    }

    // --- 音轨 ---

    /// 菜单里选了第 `row` 条。
    pub fn pick_voice(&mut self, row: i32) {
        if let Some(id) = usize::try_from(row)
            .ok()
            .and_then(|r| self.voices.choose(r))
        {
            self.listen(id);
            self.show_voices();
        }
        if let Some(v) = self.voices.current() {
            self.toast(&format!("音轨：{}", v.label));
        }
    }

    fn next_voice(&mut self) {
        // 只有视频才分音轨。
        if self.subs.is_none() {
            return;
        }
        match self.voices.next() {
            Some(i) => self.pick_voice(i as i32),
            None => self.toast("没有别的音轨"),
        }
    }

    fn listen(&mut self, id: u64) {
        if let Some(p) = &mut self.playing {
            p.listen(id);
            self.tick();
        }
    }

    /// 正在听的这条放不了：换一条能放的。
    fn voice_failed(&mut self, codec: &str) {
        let next = self.voices.failed();
        let name = self.voices.current().map(|v| v.label.clone());
        self.toast(&match (next, name) {
            (Some(_), Some(n)) => format!("{codec} 声音暂时不支持，换成：{n}"),
            _ => format!("只有画面：{codec} 声音暂时不支持"),
        });
        if let Some(id) = next {
            self.listen(id);
        }
        self.show_voices();
    }

    fn show_voices(&self) {
        let at = self.voices.at();
        self.ui()
            .set_voices(choices(self.voices.list.iter().enumerate().map(
                |(i, v)| Choice {
                    text: v.label.as_str().into(),
                    note: v.note.as_str().into(),
                    on: Some(i) == at,
                    ..Choice::default()
                },
            )));
    }

    // --- 歌词 ---

    fn add_lyrics(&mut self, file: &Path) {
        let Some(words) = Words::read(file) else {
            return self.toast("这个歌词文件读不了");
        };
        if let Some(s) = self.item.as_mut().and_then(|i| i.song.as_mut()) {
            s.words = Some(words);
        }
        self.show_lyrics();
        self.layout();
        self.show_transport(Instant::now());
        self.toast("已换上这份歌词");
    }

    fn show_lyrics(&self) {
        let ui = self.ui();
        let words = self.song().and_then(|s| s.words.as_ref());
        ui.set_lyric_at(-1);
        ui.set_lyrics_timed(words.is_some_and(|w| w.timed));
        ui.set_lyrics(ModelRc::new(VecModel::from_iter(
            words.iter().flat_map(|w| &w.lines).map(|l| Lyric {
                text: l.text.as_str().into(),
                more: l.more.as_str().into(),
            }),
        )));
    }

    /// 点了第 `row` 句：从那里唱。
    pub fn pick_lyric(&mut self, row: i32) {
        let at = usize::try_from(row)
            .ok()
            .and_then(|i| self.song()?.words.as_ref()?.start(i));
        if let (Some(t), Some(p)) = (at, &mut self.playing) {
            p.seek(Duration::from_secs_f64(t));
            self.tick();
        }
    }

    // --- 音量 ---

    pub fn set_volume(&mut self, v: f32) {
        // 静音时调音量就是想听到声音。
        self.muted = false;
        self.volume = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.memory.set_volume(self.volume);
        self.apply_volume();
    }

    #[cfg(feature = "script")]
    pub fn be_silent(&mut self) {
        self.silent = true;
    }

    fn apply_volume(&mut self) {
        if let Some(p) = &self.playing {
            p.set_volume(self.volume, self.muted || self.silent);
        }
        self.show_volume();
        self.toast(&if self.muted {
            "静音".to_owned()
        } else {
            format!("音量 {:.0}%", self.volume * 100.0)
        });
    }

    fn show_volume(&self) {
        let ui = self.ui();
        ui.set_volume(self.volume);
        ui.set_muted(self.muted);
    }

    // --- 动作 ---

    pub fn toast(&self, text: &str) {
        self.ui().set_toast(text.into());
        self.ui().set_toast_button(slint::SharedString::default());
        self.hide_toast(Duration::from_millis(1100));
    }

    fn hide_toast(&self, after: Duration) {
        self.after(&self.toast_timer, after, |a| {
            a.ui().set_toast(slint::SharedString::default());
        });
    }

    fn turn_page(&mut self, forward: bool) {
        let Some((page, pages)) = self
            .item
            .as_ref()
            .filter(|i| i.doc.is_some())
            .map(|i| (self.going.unwrap_or(i.page), i.pages))
        else {
            // 一个模型和一张图片一样没有“里面”，一步就是一个文件。
            if self.kind() == Kind::Solid {
                self.step_file(forward);
            }
            return;
        };
        let next = match (forward, page) {
            (true, p) if p + 1 >= pages => return self.toast("已经是最后一页"),
            (false, 0) => return self.toast("已经是第一页"),
            (true, p) => p + 1,
            (false, p) => p - 1,
        };
        self.go_page(next);
    }

    /// 拖进度时一路上要去很多页：解完一页再去最新要的那页，画面跟着手走。
    fn go_page(&mut self, n: u32) {
        let Some((doc, page)) = self
            .item
            .as_ref()
            .and_then(|i| Some((i.doc.clone()?, i.page)))
        else {
            return;
        };
        if self.loading {
            self.want = Some(n);
            self.going = Some(n);
        } else if n != page {
            self.start(Job::Page(doc, n));
            self.going = Some(n);
        }
    }

    fn toggle_contents(&self) {
        if self.chapters.is_empty() {
            return self.toast("这个文件没有目录");
        }
        let ui = self.ui();
        ui.set_menu(if ui.get_menu() == 4 { 0 } else { 4 });
    }

    fn set_full(&mut self, on: bool) {
        self.full = on;
        let ui = self.ui();
        ui.set_full(on);
        crate::frame::fullscreen(ui.window(), on);
        self.stirred();
    }

    /// 鼠标动了：全屏时亮出控件，停两秒再收起。
    pub fn stirred(&self) {
        self.ui().set_idle(false);
        if self.full {
            self.after(&self.idle_timer, Duration::from_secs(2), |a| {
                a.ui().set_idle(a.full)
            });
        }
    }

    fn zoom_by(&mut self, factor: f32, at: Option<(f32, f32)>) {
        if self.item.is_none() {
            return;
        }
        if self.song().is_some() {
            return self.zoom_roll(self.roll_zoom * factor);
        }
        let s = self.space();
        let at = at.unwrap_or((s.win.0 / 2.0, s.win.1 / 2.0));
        if let Some(scene) = self.scene() {
            scene.zoom_by(factor, at, s.win);
            return self.zoomed(s);
        }
        self.view.zoom_by(factor, at, s);
        self.zoomed(s);
    }

    /// 卷帘的缩放是一秒画多宽。音乐页没有能缩放的东西。
    fn zoom_roll(&mut self, z: f32) {
        if self.roll().is_none() {
            return;
        }
        self.roll_zoom = z.clamp(*roll::ZOOM.start(), *roll::ZOOM.end());
        self.layout();
        self.toast(&format!("{:.0}%", self.roll_zoom * 100.0));
    }

    fn zoomed(&mut self, s: Space) {
        self.layout();
        let fit = (self.view.is_fit(), self.percent(s));
        let (fit, zoom) = self.scene().map_or(fit, |c| (c.is_fit(), c.zoom() * 100.0));
        self.toast(&if fit {
            "适应窗口".to_owned()
        } else {
            format!("{zoom:.0}%")
        });
    }

    fn scene(&mut self) -> Option<&mut crate::scene::Scene> {
        self.item.as_mut()?.scene.as_mut()
    }

    fn fit(&mut self, fit: bool) {
        if self.item.is_none() {
            return;
        }
        if self.song().is_some() {
            return self.zoom_roll(1.0);
        }
        let s = self.space();
        if let Some(scene) = self.scene() {
            // 模型没有“原始大小”，1 就是回到刚打开的角度。
            if fit {
                scene.fit();
            } else {
                scene.reset();
            }
            self.zoomed(s);
            return self.show_ways();
        }
        // 地图和芯片也没有原始大小。
        if fit || self.item.as_ref().is_some_and(|i| i.free) {
            self.view.set_fit();
        } else {
            self.view.zoom_to(1.0, (s.win.0 / 2.0, s.win.1 / 2.0), s);
        }
        self.zoomed(s);
    }

    pub fn act(&mut self, a: Act) {
        match a {
            Act::NextFile => self.step_file(true),
            Act::PrevFile => self.step_file(false),
            Act::NextPage => self.turn_page(true),
            Act::PrevPage => self.turn_page(false),
            Act::FirstPage => self.go_page(0),
            Act::LastPage => {
                let last = self.item.as_ref().map_or(0, |i| i.pages.saturating_sub(1));
                self.go_page(last);
            }
            Act::SeekForward => self.seek_by(true),
            Act::SeekBack => self.seek_by(false),
            Act::PlayPause => {
                if let Some(p) = &mut self.playing {
                    p.toggle(Instant::now());
                    self.tick();
                }
            }
            Act::Slower => self.step_speed(false),
            Act::Faster => self.step_speed(true),
            Act::Subtitles => self.toggle_subs(),
            Act::NextVoice => self.next_voice(),
            Act::Contents => self.toggle_contents(),
            Act::VolumeUp => self.set_volume(self.volume + VOLUME_STEP),
            Act::VolumeDown => self.set_volume(self.volume - VOLUME_STEP),
            Act::Mute => {
                self.muted = !self.muted;
                self.apply_volume();
            }
            Act::Fullscreen => self.set_full(!self.full),
            Act::LeaveFullscreen => {
                if self.full {
                    self.set_full(false);
                }
            }
            Act::Fit => self.fit(true),
            Act::ActualSize => self.fit(false),
            Act::ZoomIn => self.zoom_by(ZOOM_STEP, None),
            Act::ZoomOut => self.zoom_by(1.0 / ZOOM_STEP, None),
            Act::OpenDialog => self.ask_file(),
        }
    }

    /// 界面上的按钮。
    pub fn button(&mut self, name: &str) {
        match name {
            "prev" => self.act(Act::PrevFile),
            "next" => self.act(Act::NextFile),
            "play" => self.act(Act::PlayPause),
            "page-prev" => self.act(Act::PrevPage),
            "page-next" => self.act(Act::NextPage),
            "mute" => self.act(Act::Mute),
            "full" => self.act(Act::Fullscreen),
            "open" => self.act(Act::OpenDialog),
            "sub-file" => self.ask_sub(),
            "restart" => {
                if let Some(p) = &mut self.playing {
                    p.seek(Duration::ZERO);
                }
                self.toast("从头开始放");
                self.tick();
            }
            "minimize" => self.ui().window().set_minimized(true),
            "maximize" => crate::frame::maximize(self.ui().window()),
            "close" => {
                let _ = self.ui().hide();
            }
            "zoom-in" => self.act(Act::ZoomIn),
            "zoom-out" => self.act(Act::ZoomOut),
            "fit-toggle" if self.scene().is_some() => self.act(Act::ActualSize),
            "fit-toggle" => self.act(if self.view.is_fit() {
                Act::ActualSize
            } else {
                Act::Fit
            }),
            _ => {}
        }
    }

    pub fn key(&mut self, text: &str, ctrl: bool, alt: bool) -> bool {
        match input::key(self.kind(), text, ctrl, alt) {
            Some(a) => {
                self.act(a);
                true
            }
            None => false,
        }
    }

    pub fn wheel(&mut self, dx: f32, dy: f32, at: (f32, f32), ctrl: bool) -> bool {
        match input::wheel(self.kind(), ctrl) {
            Wheel::Zoom => self.zoom_by(ZOOM_STEP.powf(dy / NOTCH), Some(at)),
            Wheel::Volume => self.set_volume(self.volume + VOLUME_STEP * dy / NOTCH),
            Wheel::Scroll => {
                let s = self.space();
                if self.view.pan(dx, dy, s) {
                    self.layout();
                } else if dy != 0.0 && self.page_turned.elapsed() > Duration::from_millis(180) {
                    // 到了页边再滚就翻页。
                    self.page_turned = Instant::now();
                    self.land_at_end = dy > 0.0 && self.item.as_ref().is_some_and(|i| i.page > 0);
                    self.turn_page(dy < 0.0);
                }
            }
        }
        true
    }

    /// `slide`：按着右键或 Shift 拖。能转的内容，左键是转，这样是挪。
    pub fn drag(&mut self, dx: f32, dy: f32, slide: bool) {
        if self.song().is_some() {
            return self.drag_roll(dx);
        }
        let s = self.space();
        if let Some(scene) = self.scene() {
            if slide {
                scene.slide(dx, dy, s.win);
            } else {
                scene.turn(dx, dy);
            }
            return self.layout();
        }
        if self.item.is_some() && self.view.pan(dx, dy, s) {
            self.layout();
        }
    }

    /// 拖动卷帘：画面跟着手走，松手后从那里接着放。
    fn drag_roll(&mut self, dx: f32) {
        if self.roll().is_none() {
            return;
        }
        let look = look(&self.ui(), self.roll_zoom);
        let Some(p) = &mut self.playing else { return };
        let mut g = self.grab.unwrap_or_else(|| Grab {
            from: p.time(Instant::now()),
            dx: 0.0,
            moved: false,
        });
        g.dx += dx;
        g.moved |= g.dx.abs() >= CLICK;
        self.grab = Some(g);
        if g.moved {
            p.scrub(Duration::from_secs_f64(g.time(look, p)));
            self.tick();
        }
    }

    pub fn release(&mut self) {
        if self.scene().is_some() {
            // 转过以后就不是“正面”“侧面”了。
            return self.show_ways();
        }
        let Some(g) = self.grab.take().filter(|g| g.moved) else {
            return;
        };
        let look = look(&self.ui(), self.roll_zoom);
        if let Some(p) = &mut self.playing {
            // 播放位置以十分之一秒为一格，取最近的一格。
            p.seek(Duration::from_secs_f64(g.time(look, p) + 0.05));
            self.tick();
        }
    }

    /// 单击画面：音视频播放或暂停，别的内容不动。
    pub fn click(&mut self) {
        if self.kind() == Kind::Timeline {
            self.act(Act::PlayPause);
        }
    }

    fn ask_file(&self) {
        self.ask(rfd::AsyncFileDialog::new().set_title("打开文件"), App::open);
    }

    fn ask_sub(&self) {
        let mut d = rfd::AsyncFileDialog::new()
            .set_title("选择字幕文件")
            .add_filter("字幕", subs::TYPES);
        if let Some(dir) = self.files.get(self.at).and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        self.ask(d, App::add_sub);
    }

    fn ask(&self, mut dialog: rfd::AsyncFileDialog, then: fn(&mut App, &Path)) {
        let me = self.me.clone();
        self.ui().window().with_winit_window(|w| {
            dialog = std::mem::take(&mut dialog).set_parent(w);
        });
        let _ = slint::spawn_local(async move {
            let picked = dialog.pick_file().await;
            if let (Some(f), Some(a)) = (picked, me.upgrade()) {
                then(&mut a.borrow_mut(), f.path());
            }
        });
    }

    /// 打开和跳转都完成了，画面已经是要的那一张。
    #[cfg(feature = "script")]
    pub fn settled(&self) -> bool {
        !self.loading
            && self.asked.is_none()
            && self.playing.as_ref().is_none_or(|p| !p.pending())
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
            self.kind(),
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
        if let Some(p) = &self.detail {
            s += &format!(" | 细节 {},{} {}x{}", p.x, p.y, p.w, p.h);
        }
        if !self.ways.is_empty() {
            let on = ui.get_ways().iter().filter(|w| w.on).count();
            s += &format!(" | 看法 {on}/{}", self.ways.len());
        }
        if matches!(self.kind(), Kind::Pages | Kind::Solid) {
            s += &format!(
                " | 页 {}「{}」目录 {}/{}",
                ui.get_pages(),
                ui.get_page_name(),
                ui.get_chapter_at() + 1,
                self.chapters.len()
            );
        }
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
            let line = usize::try_from(at).ok().and_then(|i| w.lines.get(i));
            s += &format!(
                " | 歌词 {}/{} 跟唱 {}「{}」",
                at + 1,
                w.lines.len(),
                w.timed,
                line.map_or("", |l| l.text.as_str()),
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

fn row(n: &Named) -> Track {
    Track {
        title: n.title.as_str().into(),
        artist: n.artist.as_str().into(),
    }
}

fn choices(v: impl Iterator<Item = Choice>) -> ModelRc<Choice> {
    ModelRc::new(VecModel::from_iter(v))
}

fn look(ui: &AppWindow, zoom: f32) -> Look {
    let unit = ui.window().scale_factor().max(0.1);
    let side = |v: f32| (v * unit).round().clamp(1.0, pixels::MAX_SIDE as f32);
    Look {
        w: side(ui.get_page_w()),
        h: side(ui.get_area_h()),
        unit,
        zoom,
    }
}

impl Grab {
    /// 往右拖是往回看。
    fn time(&self, look: Look, p: &Playing) -> f64 {
        let end = p.duration().unwrap_or_default().as_secs_f64();
        (self.from.as_secs_f64() - look.seconds(self.dx)).clamp(0.0, end)
    }
}

/// 卷帘滚得匀不匀：相邻两次画的时间差，和真正过去的时间差多少。
#[cfg(feature = "script")]
#[derive(Default)]
struct Smooth {
    last: Option<(Instant, f64)>,
    count: u32,
    gap: f64,
    worst: f64,
}

#[cfg(feature = "script")]
impl Smooth {
    fn paint(&mut self, now: Instant, t: f64) {
        if let Some((at, was)) = self.last {
            let real = now.duration_since(at).as_secs_f64();
            // 跳转、暂停之后重新算。
            if (t - was - real).abs() < 0.05 && real < 0.2 {
                self.count += 1;
                self.gap = self.gap.max(real);
                self.worst = self.worst.max((t - was - real).abs());
            } else {
                *self = Smooth::default();
            }
        }
        self.last = Some((now, t));
    }
}

#[cfg(feature = "script")]
impl std::fmt::Display for Smooth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "连画 {} 次 最长间隔 {:.1}ms 最大偏差 {:.2}ms",
            self.count,
            self.gap * 1e3,
            self.worst * 1e3
        )
    }
}

/// `1:23` 或 `1:02:03`，位数跟着总长走，数字不会跳动。
fn clock(t: Duration, total: Duration) -> String {
    let s = t.as_secs();
    if total.as_secs() >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_text() {
        let s = Duration::from_secs;
        assert_eq!(clock(s(83), s(200)), "1:23");
        assert_eq!(clock(s(83), s(7200)), "0:01:23");
    }
}
