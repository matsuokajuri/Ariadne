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
use crate::subs::{self, Screen, Subs};
use crate::tracks::{self, Named};
use crate::view::{Space, View};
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
        let (v, at) = files::siblings(&path);
        self.files = v;
        self.tracks.clear();
        self.at = at;
        self.load(false);
    }

    fn step_file(&mut self, forward: bool) {
        if self.files.len() < 2 {
            return self.toast("这个文件夹里没有别的文件了");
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
        let next = self.tracks.iter().copied().find(|&i| i > self.at);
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
                Reply::Opened(_, Ok(l)) => self.opened(*l),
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

    fn opened(&mut self, l: Loaded) {
        self.loading = false;
        let turned = l.kind == Kind::Pages && l.page > 0
            || self.land_at_end
            || self.kind() == Kind::Pages && l.doc.is_some() && self.same_doc(&l);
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
        });
        if !l.note.is_empty() {
            ui.set_note(l.note.as_str().into());
        }
        ui.set_pages(format!("{} / {}", l.page + 1, l.pages).into());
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
        self.item = Some(l);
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
                Err(e) => self.toast(&format!("放不了：{e}")),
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
            .filter(|&i| i == self.at || files::is_sound(&self.files[i]))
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
        Space {
            content: size,
            win: (ui.get_area_w().max(1.0), ui.get_area_h().max(1.0)),
            grow,
        }
    }

    /// 按当前缩放摆好画面，并换上清晰度合适的一级。
    pub fn layout(&mut self) {
        let Some(item) = &self.item else { return };
        let ui = self.ui();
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
        ui.set_zoom(format!("{:.0}%", self.view.zoom(s) * 100.0).into());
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

    /// 窗口就要刷新了：把卷帘画到此刻。在放的时候接着要下一次刷新，跟着屏幕的节奏滚。
    pub fn paint(&mut self) {
        // 正换文件时留着旧画面。
        if self.loading {
            return;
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

    pub fn hover_time(&mut self, f: f32) {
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
        if let (Some(t), Some(p)) = (self.at_fraction(f), &mut self.playing) {
            p.scrub(t);
            self.tick();
        }
    }

    pub fn seek(&mut self, f: f32) {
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
        let Some((doc, page, pages)) = self
            .item
            .as_ref()
            .and_then(|i| Some((i.doc.clone()?, i.page, i.pages)))
        else {
            return;
        };
        let next = match (forward, page) {
            (true, p) if p + 1 >= pages => return self.toast("已经是最后一页"),
            (false, 0) => return self.toast("已经是第一页"),
            (true, p) => p + 1,
            (false, p) => p - 1,
        };
        if self.loading {
            return;
        }
        self.start(Job::Page(doc, next));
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
        self.view
            .zoom_by(factor, at.unwrap_or((s.win.0 / 2.0, s.win.1 / 2.0)), s);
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
        self.toast(&if self.view.is_fit() {
            "适应窗口".to_owned()
        } else {
            format!("{:.0}%", self.view.zoom(s) * 100.0)
        });
    }

    fn fit(&mut self, fit: bool) {
        if self.item.is_none() {
            return;
        }
        if self.song().is_some() {
            return self.zoom_roll(1.0);
        }
        let s = self.space();
        if fit {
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

    pub fn drag(&mut self, dx: f32, dy: f32) {
        if self.song().is_some() {
            return self.drag_roll(dx);
        }
        let s = self.space();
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
        !self.loading && self.playing.as_ref().is_none_or(|p| !p.pending())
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
        if self.kind() == Kind::Pages {
            s += &format!(" | 页 {}", ui.get_pages());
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
