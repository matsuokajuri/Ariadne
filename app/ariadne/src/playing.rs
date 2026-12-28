//! 正在播放的内容：画面跟着声音的时钟走。
//! 音画配合的做法取自 Specular 的 `app/specular/src/anim.rs`（MIT）。

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use ariadne_read::fields::Fields;
use specular_anim::{
    DelayPolicy, FrameRef, LoopMode, Player, PlayerConfig, StripConfig, TickResult, Waker,
};
use specular_core::Source;
use specular_decode::{AnimationInfo, Frames, Session};
use specular_video::audio::{AudioPlayer, OutputDevice, Silence};
use specular_video::play::track_interlaced;
use specular_video::session::VideoSession;

use crate::loader::as_sound;
use crate::sound::{Pulse, Speaker};
use crate::{settings, voices};

pub struct Playing {
    player: Player,
    /// 视频或者声音，不是动图。
    movie: bool,
    /// 还没开始做拖动预览的小图。
    strip: Option<Arc<dyn Session>>,
    /// 从这里开始放：时间轴要等第一批画面解出来才有，有了才能跳过去。
    start_at: Option<Duration>,
    /// 第一帧已经显示，在攒后面几帧；攒够再起步，开头就不会丢帧。
    warming: Option<Instant>,
    source: Arc<Source>,
    wake: Waker,
    sound: Option<AudioPlayer>,
    opening: Option<mpsc::Receiver<Heard>>,
    /// 正放着的设备有没有在来要声音。
    pulse: Option<Arc<Pulse>>,
    /// 本来有声音，只是没有设备可放。
    homeless: bool,
    /// 刚在哪个设备上开始放。
    settled: Option<OutputDevice>,
    lap: u64,
    clock_set: bool,
    /// 声音比画面晚多少毫秒放出来，负的是早：片子本来没对齐，或者耳机慢半拍。
    late: i64,
    /// 反复放的一段；只有头，就是还没定尾。
    span: Option<(Duration, Option<Duration>)>,
    /// 没有定过的时候反复放的一段：整轨唱片里单曲循环的那一首。
    piece: Option<(Duration, Duration)>,
    /// 上次更新时放到哪儿，看是不是刚好越过那一段的尾。
    last: Duration,
    /// 接在后面放的文件；换了设备还要再交代一遍。
    next: Option<Arc<Source>>,
    /// 声音是接着上一首来的，已经在放：画面跟上以前别去动它。
    carried: bool,
    /// 声音已经走到后面那个文件里去了。
    passed: bool,
    /// 放不下去的原因已经说过了。
    told: bool,
    /// 为什么没有声音，只说一次。
    silence: Option<Silence>,
    pub dropped: u64,
    /// 每次丢帧：片子放到第几秒、丢了几帧、离上次更新隔了多少毫秒（检查用）。
    #[cfg(feature = "script")]
    pub losses: Vec<(f32, u64, f32)>,
    /// 上次更新是什么时候。
    ticked: Instant,
}

/// 声音在后台打开以后交回来的。
type Heard = Result<Carried, Silence>;

/// 正放着的声音，可以交给下一首的画面。
pub type Carried = (AudioPlayer, Arc<Pulse>);

/// 不要的声音：马上静下来。关声音设备要等一下，别让界面等。
pub fn hush(old: Option<Carried>) {
    if let Some(old) = old {
        old.0.pause();
        specular_thread::spawn("ariadne-drop", move || drop(old));
    }
}

/// 声音此刻在哪儿放。
#[derive(Clone, Debug, PartialEq)]
pub enum Outlet {
    /// 没有声音，或者还在打开。
    None,
    /// 没有设备可放。
    Homeless,
    On {
        device: OutputDevice,
        lost: bool,
    },
}

/// 在后台打开声音：第 `track` 条；没有指定的，先找设置里想听的那种话，再是文件默认的。
fn open_sound(source: Arc<Source>, track: Option<u64>, wake: Waker) -> mpsc::Receiver<Heard> {
    let (tx, rx) = mpsc::channel();
    specular_thread::spawn("ariadne-sound", move || {
        let set = settings::now();
        let track = track.or_else(|| {
            let want = Some(set.voice()).filter(|v| !v.is_empty())?;
            let x = specular_video::extras::read_source(&source);
            voices::prefer(&x.audio, want)
        });
        let out = Box::new(Speaker::default());
        let pulse = out.pulse();
        let got = specular_video::session::open_sound_track_with(source, out, track, &set.sound());
        let _ = tx.send(got.map(|s| (s, pulse)));
        wake();
    });
    #[cfg(feature = "script")]
    OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    rx
}

/// 一共开过几次声音（检查一首接一首时有没有重开）。
#[cfg(feature = "script")]
pub static OPENED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 放着的时候每秒更新十次以上；隔了这么久，不是界面卡住了，就是电脑睡着了。
const GAP: Duration = Duration::from_secs(2);

/// 解码太慢时最多等这么久就起步。
const WARM_LIMIT: Duration = Duration::from_millis(500);

/// 留多少解好的画面：二十来帧，够顶住偶尔的停顿。
fn cache_bytes(s: &dyn Session) -> usize {
    let info = s.info();
    let (w, h) = info.display_size();
    // 每个像素一个半采样（4:2:0），超过 8 位的每个采样占两字节。
    let frame = w as usize * h as usize * if info.bit_depth > 8 { 3 } else { 1 };
    let frame = if info.bit_depth > 8 {
        frame
    } else {
        frame * 3 / 2
    };
    (frame * 24).clamp(48 << 20, 256 << 20)
}

/// 隔行扫描的录像，每一场出一幅画面，动作和电视上一样顺。别的给 `None`。
fn fields(s: &dyn Session) -> Option<Fields> {
    let s: &VideoSession = s.as_any()?.downcast_ref()?;
    // 先看文件里怎么说：建一个硬件解码器要几十毫秒，逐行的不白建。
    if !settings::now().deinterlace || !s.movie().video.as_ref().is_some_and(track_interlaced) {
        return None;
    }
    let mut f = s.video_frames().ok()?;
    let delays = f.delays()?;
    // 已经够快的不用再加倍。
    let long = delays.iter().sum::<Duration>() / u32::try_from(delays.len()).ok()?.max(1);
    if !f.deinterlacing() || long < Duration::from_millis(25) {
        return None;
    }
    f.set_deinterlace(false);
    let bottom = s.movie().video.as_ref().is_some_and(|v| v.bottom_first);
    Some(Fields::new(Box::new(f), bottom))
}

/// 设置里说了别去隔行的，两场照原样叠在一起。
fn woven(s: &dyn Session) -> Option<Box<dyn Frames>> {
    let s: &VideoSession = s.as_any()?.downcast_ref()?;
    if settings::now().deinterlace || !s.movie().video.as_ref().is_some_and(track_interlaced) {
        return None;
    }
    let mut f = s.video_frames().ok()?;
    f.set_deinterlace(false);
    Some(Box::new(f))
}

/// 视频的解码器和时间表。大文件要准备一阵子，在后台做好了再交给界面。
pub struct Reel {
    frames: Box<dyn Frames>,
    info: AnimationInfo,
}

impl Reel {
    /// `movie` 是视频，不是动图：隔行的要另外处理。
    pub fn of(s: &dyn Session, info: &AnimationInfo, movie: bool) -> Result<Reel, String> {
        if let Some(f) = movie.then(|| fields(s)).flatten() {
            return Ok(Reel {
                frames: Box::new(f),
                info: AnimationInfo {
                    frame_count: info.frame_count.map(|n| n * 2),
                    ..info.clone()
                },
            });
        }
        let frames = match movie.then(|| woven(s)).flatten() {
            Some(f) => f,
            None => s.frames(1).map_err(|e| e.to_string())?,
        };
        Ok(Reel {
            frames,
            info: info.clone(),
        })
    }
}

/// 往后挪 `ms` 毫秒；挪到开头以前就是 `None`。
fn shift(t: Duration, ms: i64) -> Option<Duration> {
    let by = Duration::from_millis(ms.unsigned_abs());
    if ms < 0 {
        t.checked_sub(by)
    } else {
        Some(t + by)
    }
}

/// 反复放的一段最短多长。
const SHORTEST: Duration = Duration::from_millis(300);

/// 该不该从 B 回到 A：上次更新放到 `before`，这次到 `t`，尾是 `b`。
///
/// 照常放着，刚越过 B 才回去；停在 B 上再放的（定尾时正停着）也算。自己跳到 B 后面的不拉回来。
/// B 就是片尾（`tail`）时，
/// 时间走不过去，放完就是到了，不管是怎么走到那儿的。
fn turns_back(before: Duration, t: Duration, b: Duration, tail: bool, now: Going) -> bool {
    match now {
        Going::On => before <= b && t >= b,
        Going::Over => before < b || tail,
        Going::Held => false,
    }
}

/// 在放、放完了，还是停着。
#[derive(Clone, Copy)]
enum Going {
    On,
    Over,
    Held,
}

/// 小图离指着的地方最远能差多久；再远就不是那里的画面了。
const PEEK: Duration = Duration::from_secs(8);

impl Playing {
    /// 不会动的内容给 `None`。`reel` 是准备好的视频，没有就现在准备。
    /// `track` 是要听的音轨，不指定就用文件默认的。`carried` 是接着上一首、已经在放它的声音。
    /// `go_on`：上一个放完了自己接着来的，设置成打开时先停着也照样放。
    pub fn new(
        session: &Arc<dyn Session>,
        movie: bool,
        go_on: bool,
        reel: Option<Result<Reel, String>>,
        track: Option<u64>,
        carried: Option<Carried>,
        wake: Waker,
    ) -> Result<Option<Playing>, String> {
        let cfg = if movie {
            PlayerConfig {
                delay_policy: DelayPolicy::AS_STORED,
                loop_mode: LoopMode::Times(1),
                budget_bytes: cache_bytes(&**session),
                ..PlayerConfig::default()
            }
        } else {
            PlayerConfig {
                loop_mode: match settings::now().gif {
                    1 => LoopMode::Forever,
                    _ => LoopMode::File,
                },
                ..PlayerConfig::default()
            }
        };
        let sound_file = as_sound(&**session);
        let player = match (sound_file, session.animation()) {
            (Some(s), Some(info)) => Some(Player::new(
                s.clock_frames(),
                info,
                cfg,
                Some(Arc::clone(&wake)),
            )),
            (None, Some(info)) => {
                let r = reel.unwrap_or_else(|| Reel::of(&**session, info, movie))?;
                Some(Player::new(r.frames, &r.info, cfg, Some(Arc::clone(&wake))))
            }
            (_, None) => None,
        };
        let Some(mut player) = player else {
            return Ok(None);
        };
        let now = Instant::now();
        let video = movie && sound_file.is_none();
        let set = settings::now();
        // 先停着的，等人按播放。
        let wait = if movie {
            video && !set.autoplay && !go_on
        } else {
            set.gif == 2
        };
        if video || wait {
            player.pause(now);
        }
        let source = Arc::clone(session.source());
        let has_sound = carried.is_some();
        let opening = match carried {
            Some(s) => {
                let (tx, rx) = mpsc::channel();
                let _ = tx.send(Ok(s));
                Some(rx)
            }
            None => movie.then(|| open_sound(Arc::clone(&source), track, Arc::clone(&wake))),
        };
        Ok(Some(Playing {
            player,
            movie,
            strip: video.then(|| Arc::clone(session)),
            start_at: has_sound.then_some(Duration::ZERO),
            warming: (video && !wait).then_some(now),
            source,
            wake,
            sound: None,
            opening,
            pulse: None,
            homeless: false,
            settled: None,
            lap: 0,
            clock_set: false,
            late: 0,
            span: None,
            piece: None,
            last: Duration::ZERO,
            next: None,
            carried: has_sound,
            passed: false,
            told: false,
            silence: None,
            dropped: 0,
            #[cfg(feature = "script")]
            losses: Vec::new(),
            ticked: now,
        }))
    }

    pub fn tick(&mut self, now: Instant, volume: f32, muted: bool) -> TickResult {
        self.take_sound(volume, muted);
        self.wake_up(now);
        let mut r = self.player.tick(now);
        if let Some(t) = self.start_at {
            // 还没跳过去：开头的画面和声音都不放出来。
            if self.player.index_at(t).is_none() {
                r.show = None;
                return r;
            }
            if self.carried {
                self.catch_up(now);
            } else {
                self.seek(t);
            }
            r = self.player.tick(now);
        }
        self.dropped += r.dropped;
        if let Some(since) = self.warming {
            if self.warm(since, now) {
                self.warming = None;
                self.player.play(now);
                r.next_deadline = Some(now);
            } else {
                r.next_deadline = Some(now + Duration::from_millis(5));
            }
        }
        self.go_round(now);
        self.follow(now);
        self.passed |= self.sound.as_ref().is_some_and(|s| s.take_advanced() > 0);
        // 一幅画面可能停很久，进度条和字幕照样往前走。
        if self.movie && self.is_playing() {
            let mut soon = now + Duration::from_millis(100);
            // 快到那一段的尾了：到了就回头，不多放出后面的。
            if let Some((_, b)) = self.round()
                && let Some(left) = b.checked_sub(self.time(now))
            {
                soon = soon.min(now + left.max(Duration::from_millis(1)));
            }
            r.next_deadline = Some(r.next_deadline.map_or(soon, |t| t.min(soon)));
        }
        #[cfg(feature = "script")]
        if r.dropped > 0 {
            let gap = now.saturating_duration_since(self.ticked).as_secs_f32() * 1e3;
            let t = self.time(now).as_secs_f32();
            self.losses.push((t, r.dropped, gap));
        }
        self.ticked = now;
        r
    }

    /// 画面直接到声音所在的地方，声音照常走。
    fn catch_up(&mut self, now: Instant) {
        self.start_at = None;
        let heard = self.sound.as_ref().and_then(|s| s.clock()(now));
        self.last = heard.unwrap_or_default();
        self.player.seek_time(self.last);
    }

    /// 接在后面放哪个文件：声音放到头就走进去，中间不停；`None` 是没有。
    pub fn set_next(&mut self, next: Option<Arc<Source>>) {
        if let Some(s) = self.sound.as_ref().filter(|_| {
            // 本来就没有的，不用再说一遍。
            next.is_some() || self.next.is_some()
        }) {
            s.set_next(next.clone());
        }
        self.next = next;
    }

    /// 声音已经在放后面那个文件了。
    pub fn passed(&self) -> bool {
        self.passed
    }

    /// 接在后面的还是这个文件：画面也回到开头。
    pub fn again(&mut self, now: Instant) {
        self.passed = false;
        self.next = None;
        self.carried = true;
        self.start_at = Some(Duration::ZERO);
        self.player.play(now);
    }

    /// 把正放着的声音交出去，给后面那个文件的画面。
    pub fn hand_over(&mut self) -> Option<Carried> {
        self.player.set_clock(None);
        self.clock_set = false;
        self.sound.take().zip(self.pulse.take())
    }

    /// 画面到头了，声音正要接着走到后面的文件里去。
    fn crossing(&self) -> bool {
        let p = self.player.position();
        let next = |s: &AudioPlayer| s.has_next();
        p.finished && !p.scrubbing && p.pending.is_none() && self.sound.as_ref().is_some_and(next)
    }

    /// 电脑睡着的那段时间不算放过：醒来从睡着的地方接着放。
    /// 只是界面卡住的话，声音一直在放，不往回跳。
    fn wake_up(&mut self, now: Instant) {
        let broke = self.pulse.as_ref().is_none_or(|p| p.broke(now));
        if broke
            && self.movie
            && self.is_playing()
            && self.start_at.is_none()
            && self.warming.is_none()
            && now.saturating_duration_since(self.ticked) > GAP
        {
            self.seek(self.last);
        }
    }

    /// 放过了那一段的尾，回到头上。自己跳到别处去的不拉回来。
    fn go_round(&mut self, now: Instant) {
        let p = self.player.position();
        if p.scrubbing || p.pending.is_some() || self.start_at.is_some() {
            return;
        }
        let t = self.time(now);
        let before = std::mem::replace(&mut self.last, t);
        let going = match (p.finished, p.playing) {
            (true, _) => Going::Over,
            (_, true) => Going::On,
            _ => Going::Held,
        };
        if let Some((a, b)) = self.round()
            && turns_back(before, t, b, self.is_tail(b), going)
        {
            self.seek(a);
            self.player.play(now);
        }
    }

    /// `t` 落在最后一帧上，后面没有了。
    fn is_tail(&self, t: Duration) -> bool {
        let count = self.player.position().count;
        let at = self.player.index_at(t);
        self.duration().is_some_and(|d| t >= d) || at.zip(count).is_some_and(|(i, n)| i + 1 >= n)
    }

    /// 定头、定尾、不再反复，三下一轮。
    pub fn mark(&mut self, now: Instant) -> Option<(Duration, Option<Duration>)> {
        let t = self.time(now);
        // 停在最后一帧上，就是要到片尾为止。
        let end = self.duration().filter(|_| self.is_tail(t));
        let t = end.unwrap_or(t);
        self.span = match self.span {
            None => Some((t, None)),
            // 尾在头前面，或者太短：当作重新定头。
            Some((a, None)) if t < a + SHORTEST => Some((t, None)),
            Some((a, None)) => {
                self.last = Duration::ZERO;
                Some((a, Some(t)))
            }
            Some(_) => None,
        };
        self.span
    }

    pub fn span(&self) -> Option<(Duration, Option<Duration>)> {
        self.span
    }

    /// 正反复放的那一段。
    pub fn round(&self) -> Option<(Duration, Duration)> {
        match self.span {
            Some((a, b)) => Some((a, b?)),
            None => self.piece,
        }
    }

    pub fn set_piece(&mut self, piece: Option<(Duration, Duration)>) {
        if self.piece != piece {
            self.piece = piece;
            self.last = Duration::ZERO;
        }
    }

    /// 停住，往前或往后走一帧。到头了就是 `false`。
    pub fn step(&mut self, forward: bool, now: Instant) -> bool {
        self.warming = None;
        if self.start_at.is_some() {
            return false;
        }
        let p = self.player.position();
        let at = p.pending.or(p.index).unwrap_or(0);
        let edge = if forward {
            p.count.is_some_and(|n| at + 1 >= n)
        } else {
            at == 0
        };
        if edge {
            self.player.pause(now);
            return false;
        }
        if forward {
            self.player.step_forward();
        } else {
            self.player.step_back();
        }
        self.jumped();
        true
    }

    /// 停在第几帧（从 0 数）、一共几帧。
    pub fn frame(&self) -> (u32, Option<u32>) {
        let p = self.player.position();
        (p.pending.or(p.index).unwrap_or(0), p.count)
    }

    /// 后面几帧解好了，或者等得够久了。
    fn warm(&self, since: Instant, now: Instant) -> bool {
        let Some(at) = self.player.current().map(|f| f.index) else {
            return false;
        };
        let end = self.player.frame_count().unwrap_or(u32::MAX);
        let ready = |i| i >= end || self.player.cached(i).is_some();
        self.player.position().pending.is_none()
            && ((at + 1..=at + 4).all(ready) || now.duration_since(since) > WARM_LIMIT)
    }

    /// 刚打开时用：第一眼看到的就是 `t` 处的画面。
    pub fn start_from(&mut self, t: Duration) {
        self.start_at = Some(t);
    }

    /// 换一条音轨：画面照常走，新的声音准备好了从那时的位置接上。
    pub fn listen(&mut self, track: u64) {
        self.change_sound(Some(track));
    }

    fn change_sound(&mut self, track: Option<u64>) {
        if self.sound.is_some() {
            hush(self.hand_over());
        }
        self.silence = None;
        self.pulse = None;
        self.homeless = false;
        self.opening = Some(open_sound(
            Arc::clone(&self.source),
            track,
            Arc::clone(&self.wake),
        ));
    }

    fn take_sound(&mut self, volume: f32, muted: bool) {
        let Some(rx) = &self.opening else { return };
        match rx.try_recv() {
            Ok(Ok((s, pulse))) => {
                s.set_volume(volume);
                s.set_muted(muted);
                // 打开的时候设置可能又变了。
                s.set_sound(&settings::now().sound());
                // 倍速时音调不变，它的时钟也按倍速走。
                s.set_speed(self.player.speed());
                if self.next.is_some() {
                    s.set_next(self.next.clone());
                }
                self.settled = Some(s.output().device);
                self.pulse = Some(pulse);
                self.sound = Some(s);
            }
            Ok(Err(why)) => {
                self.homeless = matches!(why, Silence::NoDevice(_));
                self.silence = Some(why);
            }
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
        self.opening = None;
    }

    /// 让声音和画面的状态一致：画面在放它就响，跳转、重播时从画面的位置重新开始。
    fn follow(&mut self, now: Instant) {
        let Some(s) = &self.sound else { return };
        if !self.clock_set {
            let (clock, late) = (s.clock(), self.late);
            self.player.set_clock(Some(match late {
                0 => clock,
                _ => Arc::new(move |now| shift(clock(now)?, late)),
            }));
            self.clock_set = true;
        }
        let p = self.player.position();
        if self.carried {
            if p.pending.is_some() || p.index.is_none() {
                return;
            }
            self.carried = false;
            self.lap = p.lap;
        }
        // 后面接着放的，到了头也不停。
        let on = p.playing && !p.finished || p.finished && s.has_next();
        if !on || p.pending.is_some() || p.scrubbing {
            if s.is_playing() {
                s.pause();
            }
            return;
        }
        if (!s.is_playing() || p.lap != self.lap)
            && let Some(t) = self.player.time(now)
        {
            match shift(t, -self.late) {
                Some(t) => {
                    s.play(t);
                    self.lap = p.lap;
                }
                // 画面先走，声音还没到开头。
                None if s.is_playing() => s.pause(),
                None => {}
            }
        }
    }

    /// 声音晚 `ms` 毫秒放，负的是早。
    pub fn set_late(&mut self, ms: i64) {
        self.late = ms;
        self.clock_set = false;
        self.player.set_clock(None);
        self.jumped();
    }

    fn jumped(&self) {
        if let Some(s) = &self.sound {
            s.pause();
        }
    }

    pub fn toggle(&mut self, now: Instant) {
        // 还没起步就按了暂停：停在第一帧。
        if self.warming.take().is_some() {
            return;
        }
        // 停着的时候不更新，不能算睡着了。
        self.ticked = now;
        if self.finished() {
            self.jumped();
            self.player.play(now);
        } else {
            self.player.toggle(now);
        }
    }

    /// 换了声卡：在新的上面接着放，还是第 `track` 条。本来就没有声音的不用管。
    pub fn reopen(&mut self, track: Option<u64>) {
        if self.sound.is_some() || self.opening.is_some() || self.homeless {
            self.change_sound(track);
        }
    }

    pub fn outlet(&self) -> Outlet {
        match &self.sound {
            Some(s) => Outlet::On {
                device: s.output().device,
                lost: s.lost(),
            },
            None if self.homeless => Outlet::Homeless,
            None => Outlet::None,
        }
    }

    /// 刚换到哪个设备上放，只说一次。
    pub fn take_settled(&mut self) -> Option<OutputDevice> {
        self.settled.take()
    }

    /// 均衡器、响度这些改了，正放着的马上变。
    pub fn set_sound(&self) {
        if let Some(s) = &self.sound {
            s.set_sound(&settings::now().sound());
        }
    }

    pub fn set_speed(&mut self, speed: f64, now: Instant) {
        self.player.set_speed(speed, now);
        if let Some(s) = &self.sound {
            s.set_speed(self.player.speed());
        }
    }

    pub fn is_playing(&self) -> bool {
        let p = self.player.position();
        (p.playing || self.warming.is_some()) && !p.finished || self.crossing()
    }

    pub fn finished(&self) -> bool {
        self.passed || self.player.position().finished
    }

    /// 自己放完的，不是正拖着进度条停在末尾，后面也没有接着放的。
    pub fn ended(&self) -> bool {
        let p = self.player.position();
        p.finished && !p.scrubbing && p.pending.is_none() && !self.passed && !self.crossing()
    }

    pub fn time(&self, now: Instant) -> Duration {
        self.start_at
            .or_else(|| self.player.time(now))
            .unwrap_or_default()
    }

    pub fn duration(&self) -> Option<Duration> {
        self.player.duration()
    }

    /// 还在等要显示的那一帧。
    #[cfg(feature = "script")]
    pub fn pending(&self) -> bool {
        self.start_at.is_some() || self.player.position().pending.is_some()
    }

    /// 声音此刻放到哪儿（检查音画是否同步用）。
    #[cfg(feature = "script")]
    pub fn heard(&self, now: Instant) -> Option<Duration> {
        self.sound.as_ref().and_then(|s| s.clock()(now))
    }

    /// 画面上这一帧的时间。
    #[cfg(feature = "script")]
    pub fn frame_index(&self) -> Option<u32> {
        self.player.current().map(|f| f.index)
    }

    pub fn seek(&mut self, t: Duration) {
        self.start_at = None;
        self.carried = false;
        self.last = t;
        let end = self.duration().unwrap_or(t);
        if self.player.seek_time(t.min(end)) {
            self.jumped();
        }
    }

    /// 快要拖进度条了：在后台备好小图，拖动时先显示附近的，不用等解码。
    /// 它要另开一个解码器，很占内存，所以不碰进度条就不做。
    pub fn prepare_scrub(&mut self) {
        if let Some(s) = self.strip.take() {
            let cfg = StripConfig {
                budget_bytes: 64 << 20,
                ..StripConfig::default()
            };
            let small = move || match fields(&*s) {
                Some(f) => Ok(Box::new(f.rough()) as Box<dyn Frames>),
                None => s.frames(1),
            };
            self.player.start_strip(Box::new(small), cfg);
        }
    }

    pub fn scrub(&mut self, t: Duration) {
        self.prepare_scrub();
        self.start_at = None;
        self.carried = false;
        if self.player.scrub_time(t) {
            self.jumped();
        }
    }

    pub fn set_volume(&self, volume: f32, muted: bool) {
        if let Some(s) = &self.sound {
            s.set_volume(volume);
            s.set_muted(muted);
        }
    }

    pub fn take_silence(&mut self) -> Option<Silence> {
        let failed = self.sound.as_ref().and_then(AudioPlayer::take_failed);
        failed.map(Silence::Failed).or_else(|| self.silence.take())
    }

    /// 放不下去的原因，只说一次。中途解不出来的，放到那里才说。
    pub fn take_error(&mut self) -> Option<String> {
        if self.told {
            return None;
        }
        let cut = || self.player.cut().filter(|_| self.movie && self.ended());
        let e = self.player.error().or_else(cut);
        self.told = e.is_some();
        e
    }

    /// 指着进度条时，那附近的小图；还没解出来就没有。
    pub fn peek(&mut self, t: Duration) -> Option<FrameRef> {
        self.player.peek_time(t, PEEK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_goes_round() {
        let s = Duration::from_secs_f64;
        use Going::{Held, On, Over};
        // 中间的一段：越过 B 就回去，跳到后面的、停着的不管。
        assert!(turns_back(s(4.9), s(5.0), s(5.0), false, On));
        assert!(!turns_back(s(4.0), s(4.1), s(5.0), false, On));
        assert!(!turns_back(s(7.0), s(7.1), s(5.0), false, On));
        assert!(turns_back(s(5.0), s(5.0), s(5.0), false, On));
        assert!(!turns_back(s(7.0), s(9.0), s(5.0), false, Over));
        assert!(!turns_back(s(4.9), s(5.0), s(5.0), false, Held));
        // B 在片尾：放完就回去，跳到片尾再放完的也是；停着的不动。
        assert!(turns_back(s(8.9), s(9.0), s(9.0), true, Over));
        assert!(turns_back(s(9.0), s(9.0), s(9.0), true, Over));
        assert!(!turns_back(s(9.0), s(9.0), s(9.0), true, Held));
    }
}
