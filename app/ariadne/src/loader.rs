//! 在后台打开文件、解出画面，界面不等它。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use specular_core::{CancelToken, Raster, Source};
use specular_decode::remark::Remark;
use specular_decode::{ContentsEntry, DecodeError, DecodeRequest, Format, Session};
use specular_video::sound_view::SoundSession;

use ariadne_read::scratch::Scratch;
use ariadne_read::{Light, Window, explain};

use crate::disc::{self, Titles};
use crate::files;
use crate::hls;
use crate::lyrics::Words;
use crate::motion::{self, Clip};
use crate::pixels;
use crate::playing::Reel;
use crate::roll::Roll;
use crate::room::{self, Broke};
use crate::scene::{self, Scene};
use crate::settings;
use crate::sharp::Sheet;
use crate::shine;
use crate::sleeve;
use crate::tracks::Named;
use crate::{Desk, desk};

/// 从大到小、每级减半的画面，按当前缩放挑一级显示，缩小时才不会出现锯齿。
pub type Levels = Vec<SharedPixelBuffer<Rgba8Pixel>>;

pub struct Loaded {
    pub desk: Desk,
    /// 这一页（或整个文件）的会话。
    pub session: Arc<dyn Session>,
    /// 多页文档本身，翻页用。
    pub doc: Option<Arc<dyn Session>>,
    pub page: u32,
    pub pages: u32,
    /// 这一页的名字（章节、切片位置、工作表），没有就是空的。
    pub label: String,
    /// 刚打开时才有。
    pub contents: Option<Arc<[ContentsEntry]>>,
    /// 批注和修订。
    pub remarks: Arc<[Remark]>,
    /// 100% 时占多少物理像素；文档则是逻辑像素（按纸张大小）。
    pub size: (f32, f32),
    pub paper: bool,
    pub alpha: bool,
    /// 有透明的地方，看得见的又几乎全是浅色（真）或深色（假）：垫的颜色要分得开。
    pub light: Option<bool>,
    /// 适应窗口时可以放大。
    pub grow: bool,
    /// 画面；声音文件则是封面，没有封面时为空。
    pub levels: Levels,
    /// 比普通屏幕更亮、更艳的画面，大小和 `levels` 一级对一级；普通的画面没有。
    pub glow: Vec<pixels::Glow>,
    /// 画面本来更亮或更艳，打开时显示器显示不了。
    pub dimmed: bool,
    /// 只有声音、没有画面的文件。
    pub song: Option<Song>,
    /// 视频的解码器，准备好了就能放；建不出来就是为什么。
    pub reel: Option<Result<Reel, String>>,
    /// 能转着看的内容。
    pub scene: Option<Scene>,
    /// 图纸和地图：放大时重画，图层能开关。
    pub sheet: Option<Sheet>,
    /// 当表格看。
    pub table: Option<Arc<dyn ariadne_read::Table>>,
    /// 灰度扫描：文件自己定的明暗窗口，和数值从多少到多少。刚打开时才有。
    pub shade: Option<(Window, (f64, f64))>,
    /// 没有“原始大小”，百分比按刚好装满窗口算。
    pub free: bool,
    /// 标题旁的一行小字：类型、尺寸、大小。翻页时为空。
    pub note: String,
    /// 没读全的地方：缺字体、只有预览图之类。
    pub lacks: Vec<String>,
    /// 这一页的画面有一截是空的。
    pub torn: bool,
    /// 文件还占着，别的软件不能覆盖它。
    pub held: bool,
    /// 动态照片带着的短片。
    pub clip: Option<Clip>,
    /// 这就是照片带着的短片，不是文件本身。
    pub of_photo: bool,
    /// 看着的是接起来的临时文件，看完就删。
    pub keep: Option<Scratch>,
    /// 影碟里的一部影片，还有哪几部。
    pub titles: Option<Titles>,
}

impl Loaded {
    /// 同一份里的另一页，或者同一个文件改过以后重新读的：视角、图层照原来的。
    pub fn like(&mut self, old: &Loaded) {
        if let (Some(new), Some(old)) = (&mut self.scene, &old.scene) {
            new.like(old);
        }
        if let (Some(new), Some(old)) = (&mut self.sheet, &old.sheet) {
            new.like(old);
        }
    }
}

pub struct Song {
    pub named: Named,
    /// 封面化开后的背景。
    pub haze: Option<SharedPixelBuffer<Rgba8Pixel>>,
    /// MIDI 才有。
    pub roll: Option<Roll>,
    pub words: Option<Words>,
}

/// 不照文件原来的明暗画：换一个窗口，或者换一盏灯。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shade {
    Window(Window),
    Light(Light),
}

pub enum Job {
    Open(PathBuf),
    /// 打开正交给别的软件编辑的文件：整个读进内存，不占着它，人家才存得了。
    Loose(PathBuf),
    /// 照片（第一个）带着的短片。
    Clip(PathBuf, Clip),
    /// 哪一页；扫描可以换个明暗窗口，可变光照的图像可以换个方向的光。
    Page(Arc<dyn Session>, u32, Option<Shade>),
}

/// 为什么没打开。
#[derive(Debug)]
pub struct Fail {
    pub why: String,
    /// 要输密码。
    pub locked: bool,
}

impl<S: Into<String>> From<S> for Fail {
    fn from(why: S) -> Fail {
        Fail {
            why: why.into(),
            locked: false,
        }
    }
}

type Opened = Result<Loaded, Fail>;

/// 启动时就在打开的那个文件。
struct Ahead {
    path: PathBuf,
    cancel: CancelToken,
    done: mpsc::Receiver<Opened>,
}

static AHEAD: Mutex<Option<Ahead>> = Mutex::new(None);

/// 双击文件启动时，显卡要两三百毫秒才准备好，窗口才出得来；文件先在后台打开，不用等它。
pub fn ahead(path: &Path) {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    // 是文件夹也没关系，读不出来而已；先问一声的话，网络盘上又得等。
    // 影碟要先想起来上次看的是哪一部。
    if specular_playlist::Kind::of_path(&path).is_some() || disc::maybe(&path) {
        return;
    }
    let (tx, done) = mpsc::channel();
    let cancel = CancelToken::new();
    run(Job::Open(path.clone()), cancel.clone(), move |r| {
        let _ = tx.send(r);
    });
    if let Ok(mut a) = AHEAD.lock() {
        *a = Some(Ahead { path, cancel, done });
    }
}

/// 要打开的正是启动时先打开的那个，就等它的结果；换了别的，它就不用做了。
fn begun(job: &Job) -> Option<mpsc::Receiver<Opened>> {
    let a = AHEAD.lock().ok()?.take()?;
    if matches!(job, Job::Open(p) if *p == a.path) {
        return Some(a.done);
    }
    a.cancel.cancel();
    None
}

/// 做完后调用 `reply`（在后台线程上）。
pub fn run(job: Job, cancel: CancelToken, reply: impl FnOnce(Opened) + Send + 'static) {
    let begun = begun(&job);
    let r = specular_thread::builder("ariadne-open").spawn(move || {
        if let Some(r) = begun.and_then(|b| b.recv().ok()) {
            return reply(r);
        }
        let r = room::within(|| match job {
            Job::Open(p) => open(&p, light, &cancel),
            Job::Loose(p) => open(&p, loose, &cancel),
            Job::Clip(p, c) => open_clip(&p, &c, &cancel),
            Job::Page(doc, n, w) => Ok(page(doc, n, w, &cancel)?),
        });
        let why = |b| match b {
            Broke::Room => t!("内存不足，无法打开此文件；文件可能过大或已损坏"),
            Broke::Else => t!("解码时出错，文件可能已损坏"),
        };
        reply(r.unwrap_or_else(|b| Err(why(b).into())));
    });
    if let Err(e) = r {
        eprintln!("无法启动后台线程：{e}");
    }
}

/// 交给别的软件编辑的文件，比这还大的不往内存里读，仍然占着；多半是录像，编辑软件也不会写回
/// 原来的文件。
pub const LOOSE: u64 = 512 << 20;

fn loose(path: &Path) -> std::io::Result<Source> {
    Source::light(path, LOOSE, Duration::MAX)
}

/// 平时打开的文件也读进内存，别的软件随时能覆盖保存。录像看得久、多半很大，要小一些才读。
const LIGHT: u64 = 256 << 20;
const LIGHT_FILM: u64 = 64 << 20;
/// 这么久还没读完的（网络盘、很慢的硬盘），改成边看边读，不让人等。
const PATIENCE: Duration = Duration::from_millis(250);

fn light(path: &Path) -> std::io::Result<Source> {
    let most = match files::is_video(path) {
        true => LIGHT_FILM,
        false => LIGHT,
    };
    Source::light(path, most, PATIENCE)
}

type Way = fn(&Path) -> std::io::Result<Source>;

fn open(path: &Path, way: Way, cancel: &CancelToken) -> Opened {
    if let Some(j) = hls::open(path, cancel) {
        let j = j?;
        let mut l = open_from(path, j.source, cancel)?;
        l.lacks.splice(0..0, j.lacks);
        // 占着的是临时文件，不是用户的。
        l.held = false;
        l.keep = j.keep;
        return Ok(l);
    }
    if let Some(d) = disc::open(path) {
        let (source, titles) = d?;
        let mut l = open_from(path, source, cancel)?;
        l.titles = Some(titles);
        l.note = note(path, &l);
        return Ok(l);
    }
    let source = way(path).map_err(|e| explain(&e.into()))?;
    open_from(path, source, cancel)
}

/// 照片带着的短片，当影片打开。
fn open_clip(photo: &Path, clip: &Clip, cancel: &CancelToken) -> Opened {
    let whole = light(clip.file(photo)).map_err(|e| explain(&e.into()))?;
    let source = clip.part(whole).ok_or_else(|| gone().to_owned())?;
    let path = source.path().to_path_buf();
    let l = open_from(&path, source, cancel)?;
    Ok(Loaded {
        of_photo: true,
        ..l
    })
}

fn open_from(path: &Path, source: Source, cancel: &CancelToken) -> Opened {
    let source = Arc::new(source);
    let l = read(path, &source, cancel);
    if source.lost() {
        return Err(gone().into());
    }
    let mut l = l?;
    l.held = source.holds_file();
    l.note = note(path, &l);
    // 有的格式是换成别的再打开的，所以看原来的文件。
    let short = ariadne_read::cut_short(source.bytes()) || as_sound(&*l.session).is_some_and(short);
    l.lacks = ariadne_read::missing(&*l.session, short);
    // 没下载完的已经说过了。
    if l.torn && l.lacks.is_empty() {
        l.lacks.push(ariadne_read::torn().to_owned());
    }
    Ok(l)
}

/// 文件所在的设备读到一半断开了。
pub fn gone() -> &'static str {
    t!("无法继续读取此文件，它所在的存储设备可能已断开连接")
}

fn note(path: &Path, l: &Loaded) -> String {
    let mut v = Vec::new();
    let packed = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gz"));
    let inner = path.file_stem().map(Path::new).filter(|_| packed);
    if let Some(t) = &l.titles {
        v.push(t.kind.to_owned());
    } else if let Some(e) = inner.and_then(|p| p.extension()).or(path.extension()) {
        v.push(e.to_string_lossy().to_uppercase());
    }
    if l.scene.is_some() {
        v.extend(scene::note(&*l.session));
    } else if l.sheet.is_some() {
        if l.pages > 1 {
            v.push(tf!("{n} 张图", n = l.pages));
        }
    } else if let Some(t) = &l.table {
        // 图表工作表没有行列。
        if let Some(p) = t.tabs().first().filter(|p| p.chart.is_none()) {
            v.push(p.extent());
        }
        if t.tabs().len() > 1 {
            v.push(tf!("{n} 张表", n = t.tabs().len()));
        }
    } else if l.desk == Desk::Slides {
        v.push(tf!("{n} 张幻灯片", n = l.pages));
    } else if l.desk == Desk::Scan && l.pages > 1 {
        v.push(tf!("{n} 层", n = l.pages));
    } else if desk::reads(l.desk) {
        v.push(tf!("{n} 页", n = l.pages));
    } else if l.song.is_none() {
        let (w, h) = ariadne_read::flash::stage(&*l.session)
            .unwrap_or_else(|| l.session.info().display_size());
        v.push(format!("{w} × {h}"));
        if l.pages > 1 {
            v.push(tf!("{n} 幅", n = l.pages));
        }
        if l.clip.is_some() || l.of_photo {
            v.push(t!("动态照片").to_owned());
        }
    }
    if let Some(c) = l
        .session
        .video()
        .map(|v| &v.codec)
        .filter(|c| l.song.is_none() && !c.is_empty())
    {
        v.push(c.split(", raw stream").next().unwrap_or(c).to_owned());
    }
    let changes = l.remarks.iter().filter(|r| r.mark.is_change()).count();
    let notes = l.remarks.iter().filter(|r| r.depth == 0).count() - changes;
    if notes > 0 {
        v.push(tf!("{n} 条批注", n = notes));
    }
    if changes > 0 {
        v.push(tf!("{n} 处修订", n = changes));
    }
    v.push(ariadne_read::size(path, &*l.session));
    ariadne_lang::row(&v, "  ·  ")
}

fn read(path: &Path, source: &Arc<Source>, cancel: &CancelToken) -> Opened {
    let session = ariadne_read::open(Arc::clone(source)).map_err(|e| {
        let locked = ariadne_read::is_locked(&e);
        let why = if !locked && ariadne_read::cut_short(source.bytes()) {
            explain(&DecodeError::Truncated(String::new()))
        } else {
            explain(&e)
        };
        Fail { why, locked }
    })?;
    let desk = desk::of(&*session);
    let table = (desk == Desk::Table)
        .then(|| ariadne_read::table(&session))
        .flatten();
    if desk::reads(desk) || table.is_some() {
        return Ok(Loaded {
            page: session.page_index(),
            pages: session.page_count().max(1),
            contents: session.contents(),
            // 两万页的 PDF 也只要四十毫秒。
            remarks: session.remarks(cancel),
            size: leaf_size(&*session),
            doc: Some(Arc::clone(&session)),
            table,
            ..Loaded::new(desk, session)
        });
    }
    let lit = ariadne_read::lights::has(&*session);
    if session.page_count() > 1
        || desk == Desk::Scan
        || lit
        || ariadne_read::paper(&*session).is_some()
    {
        let n = session.page_index();
        let contents = session.contents();
        let shade = (desk == Desk::Scan)
            .then(|| ariadne_read::window(&*session, cancel))
            .flatten();
        let l = page(session, n, None, cancel)?;
        return Ok(Loaded {
            contents,
            shade,
            ..l
        });
    }
    let (w, h) = session.info().display_size();
    if let Some(s) = as_sound(&*session) {
        let (roll, sung) = Roll::read(session.source().bytes()).unzip();
        let cover = s.cover().map(|(w, h, data)| pixels::Rgba {
            w,
            h,
            data: data.to_vec(),
        });
        // 卷帘占满了画面，没有地方放封面。
        let cover = cover.or_else(|| roll.is_none().then(|| sleeve::beside(path, cancel))?);
        let song = Song {
            named: Named::of(path, s.tags()),
            haze: cover.as_ref().map(|c| {
                let h = pixels::haze(c);
                SharedPixelBuffer::clone_from_slice(&h.data, h.w, h.h)
            }),
            words: match sung {
                // 卷帘上只显示正唱的那句，没有时间的显示不了。
                Some(own) => Words::beside(path).filter(|w| w.timed).or(own),
                None => Words::of(path, s.tags()),
            },
            roll,
        };
        if song.words.is_some() {
            ariadne_read::lyric::warm();
        }
        let levels = cover.map_or_else(Vec::new, |c| halved(pixels::within_limit(c)));
        return Ok(Loaded {
            size: levels
                .first()
                .map_or((1.0, 1.0), |l| (l.width() as f32, l.height() as f32)),
            grow: true,
            levels,
            ..Loaded::new(
                if song.roll.is_some() {
                    Desk::Midi
                } else {
                    Desk::Music
                },
                session,
            )
        }
        .with(song));
    }
    let timeline = session.video().is_some() && session.animation().is_some();
    let mut l = Loaded {
        size: (w as f32, h as f32 * ariadne_read::stretch(&*session)),
        alpha: session.info().has_alpha && desk != Desk::Flash,
        // 矢量图和地图的像素大小没有意义，铺满了看。
        grow: timeline
            || desk == Desk::Map
            || matches!(session.info().format, Format::Svg | Format::Swf),
        ..Loaded::new(if timeline { Desk::Video } else { desk }, session)
    };
    if timeline {
        // 像素不是方的（DVD 等）：按显示比例拉宽。
        if let Some((a, b)) = l.session.video().and_then(|v| v.pixel_aspect)
            && a > 0
            && b > 0
        {
            l.size.0 *= a as f32 / b as f32;
        }
        l.alpha = false;
        // 建解码器要几十毫秒；隔行的还要把整个文件翻一遍，看每一场在哪儿。
        if !cancel.is_cancelled() {
            let info = l.session.animation();
            l.reel = info.map(|i| Reel::of(&*l.session, i, true));
        }
    } else {
        l.show(None, cancel)?;
        if l.desk == Desk::Picture {
            l.clip = motion::clip(path, &*l.session);
        }
    }
    Ok(l)
}

fn page(
    doc: Arc<dyn Session>,
    n: u32,
    shade: Option<Shade>,
    cancel: &CancelToken,
) -> Result<Loaded, String> {
    let session = leaf(&doc, n).map_err(|e| explain(&e))?;
    let mut l = Loaded {
        page: n,
        pages: doc.page_count().max(1),
        label: session
            .page_label()
            .and_then(|l| ariadne_read::page_name(&l))
            .unwrap_or_default(),
        size: leaf_size(&*session),
        paper: ariadne_read::paper(&*session).is_some(),
        alpha: session.info().has_alpha,
        // 一幅画的几个部分照原来的大小看。
        grow: desk::of(&*doc) != Desk::Picture,
        ..Loaded::new(desk::of(&*doc), session)
    };
    l.doc = Some(doc);
    l.show(shade, cancel)?;
    Ok(l)
}

/// 文档的第 `n` 页。
pub fn leaf(doc: &Arc<dyn Session>, n: u32) -> specular_decode::Result<Arc<dyn Session>> {
    if n == doc.page_index() {
        Ok(Arc::clone(doc))
    } else {
        doc.open_page(n)
    }
}

/// 100% 时多大：有纸张大小的是逻辑像素（1 点 = 1/72 英寸，屏幕按 96 dpi），别的一格一个像素。
pub fn leaf_size(s: &dyn Session) -> (f32, f32) {
    let (w, h) = s.info().display_size();
    ariadne_read::paper(s).map_or((w as f32, h as f32 * ariadne_read::stretch(s)), |(w, h)| {
        (w * 96.0 / 72.0, h * 96.0 / 72.0)
    })
}

impl Loaded {
    fn new(desk: Desk, session: Arc<dyn Session>) -> Loaded {
        Loaded {
            desk,
            session,
            doc: None,
            page: 0,
            pages: 1,
            label: String::new(),
            contents: None,
            remarks: Arc::default(),
            size: (1.0, 1.0),
            paper: false,
            alpha: false,
            light: None,
            grow: false,
            levels: Vec::new(),
            glow: Vec::new(),
            dimmed: false,
            song: None,
            reel: None,
            scene: None,
            sheet: None,
            table: None,
            shade: None,
            free: false,
            note: String::new(),
            lacks: Vec::new(),
            held: false,
            torn: false,
            clip: None,
            of_photo: false,
            keep: None,
            titles: None,
        }
    }

    fn with(self, song: Song) -> Loaded {
        Loaded {
            song: Some(song),
            ..self
        }
    }

    /// 准备画面：能转的内容传给显卡，其余解成图片。
    fn show(&mut self, shade: Option<Shade>, cancel: &CancelToken) -> Result<(), String> {
        self.scene = scene::of(&*self.session);
        // 和会动的图一样：设置里说先停着的，等人按播放。
        if let Some(s) = self.scene.as_mut().filter(|_| settings::now().gif != 2) {
            s.act_on(true);
        }
        if self.scene.is_some() {
            self.desk = Desk::Model;
            self.alpha = false;
            return Ok(());
        }
        if let Some(sheet) = Sheet::of(&self.session)
            && let Some(levels) = sheet.whole()
        {
            self.desk = if self.session.geo().is_some() {
                Desk::Map
            } else {
                Desk::Drawing
            };
            self.grow = true;
            let paper = sheet.paper();
            self.paper = paper.is_some();
            self.free = paper.is_none();
            if let Some(p) = paper {
                self.size = p;
            }
            self.levels = levels;
            self.sheet = Some(sheet);
            return Ok(());
        }
        let shaded = shade.and_then(|s| match s {
            Shade::Window(w) => ariadne_read::windowed(&*self.session, w, cancel),
            Shade::Light(l) => ariadne_read::lights::relit(&*self.session, l, cancel),
        });
        self.levels = match shaded {
            Some(r) => {
                let r = r.map_err(|e| explain(&e))?;
                self.torn = r.truncated;
                let turned = pixels::shown(&*self.session, r)?;
                halved(pixels::within_limit(turned))
            }
            None => {
                let (raster, whole) = decoded(&*self.session, cancel)?;
                self.torn = raster.truncated;
                if whole && let Some(room) = shine::room() {
                    self.glow = pixels::glow(&*self.session, &raster, room)
                        .map(halved_glow)
                        .unwrap_or_default();
                }
                self.dimmed =
                    whole && self.glow.is_empty() && pixels::may_glow(&*self.session, &raster);
                halved(pixels::within_limit(pixels::shown(&*self.session, raster)?))
            }
        };
        if self.glow.len() != self.levels.len() {
            self.glow.clear();
        }
        if self.alpha {
            self.light = self.tone(cancel);
        }
        Ok(())
    }

    fn tone(&self, cancel: &CancelToken) -> Option<bool> {
        let mut seen = Tone::default();
        // 最小的一级已经够看了。
        seen.add(self.levels.last()?.as_bytes());
        // 矢量动画每一帧都能直接画：开头可能还没有东西，后面的颜色也可能不一样。
        let s = &*self.session;
        if s.info().format == Format::Lottie
            && let Some(n) = s.animation().and_then(|a| a.frame_count)
            && let Ok(mut frames) = s.frames(8)
        {
            for k in 1..4 {
                frames.seek(n * k / 4).ok()?;
                let f = frames.next_frame(cancel)?.ok()?;
                seen.add(&pixels::shown(s, f.raster).ok()?.data);
            }
        }
        seen.told()
    }
}

/// 看得见的内容有多少是浅色、多少是深色。
#[derive(Default)]
struct Tone {
    all: u64,
    light: u64,
    dark: u64,
    /// 多少个像素，里面多少个透得过去。
    count: u64,
    clear: u64,
}

impl Tone {
    fn add(&mut self, rgba: &[u8]) {
        for &[r, g, b, a] in rgba.as_chunks::<4>().0 {
            let weight = u64::from(a);
            self.all += weight;
            self.count += 1;
            self.clear += u64::from(a < 128);
            if r.min(g).min(b) >= 205 {
                self.light += weight;
            } else if r.max(g).max(b) <= 80 {
                self.dark += weight;
            }
        }
    }

    fn told(&self) -> Option<bool> {
        if self.all == 0 || self.clear * 20 < self.count {
            return None;
        }
        let most = |n: u64| n * 100 >= self.all * 97;
        match (most(self.light), most(self.dark)) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        }
    }
}

pub fn as_sound(s: &dyn Session) -> Option<&SoundSession> {
    s.as_any().and_then(|a| a.downcast_ref())
}

/// 无损的声音在开头写着总共多长；找到的声音不够这么长，后面就是没有了。
fn short(s: &SoundSession) -> bool {
    use specular_video::mp4::AudioCodec;
    s.movie().audio.as_ref().is_some_and(|t| {
        let whole = matches!(
            t.codec,
            AudioCodec::Flac(_) | AudioCodec::WavPack { .. } | AudioCodec::Ape { .. }
        );
        let end = t.samples.last();
        let end = end.map_or(0, |s| s.dts + u64::from(s.duration));
        // Musepack 的长度写在另一处。
        let mpc = matches!(t.codec, AudioCodec::Other([b'M', b'P', b'C', _], _));
        let told = t.edit.length_us.filter(|_| mpc).unwrap_or(0);
        whole && t.duration > end + u64::from(t.timescale / 10)
            || told > t.us(end as i64).max(0) as u64 + 100_000
    })
}

/// 还有画面是不是缺了一截。
pub fn still(s: &dyn Session, cancel: &CancelToken) -> Result<(Levels, bool), String> {
    let (raster, _) = decoded(s, cancel)?;
    let torn = raster.truncated;
    let all = halved(pixels::within_limit(pixels::shown(s, raster)?));
    Ok((all, torn))
}

/// 解出来的画面，和它是不是原大。
fn decoded(s: &dyn Session, cancel: &CancelToken) -> Result<(Raster, bool), String> {
    let info = s.info();
    // 特大的画面直接按解码器的缩小倍数解，省内存。
    let side = info.width.max(info.height);
    let scale = [1, 2, 4, 8]
        .into_iter()
        .find(|k| side.div_ceil(*k) <= pixels::MAX_SIDE)
        .unwrap_or(8);
    let mut ask = DecodeRequest::full(scale);
    if scale > 1 {
        // 看得见的那一块马上要用原来的像素，顺便准备好。
        s.want_levels(&[1, scale]);
        ask.prepare_regions = true;
    }
    let raster = s.decode(&ask, cancel).map_err(|e| explain(&e))?;
    Ok((raster, scale == 1))
}

/// 一张小图：长边不小于 `side` 就行，能用文件里自带的就不解整张。
pub fn small(s: &dyn Session, side: u32, cancel: &CancelToken) -> Option<pixels::Rgba> {
    let info = s.info();
    let turned = |r| pixels::shown(s, r).ok();
    let own = s
        .decode_preview_for(side)
        .and_then(Result::ok)
        .and_then(turned)
        .filter(|p| p.w.max(p.h) * 5 / 4 >= side);
    let r = own
        .or_else(|| s.decode_sampled(side, cancel)?.ok().and_then(turned))
        .or_else(|| {
            let long = info.width.max(info.height);
            let scale = [8, 4, 2]
                .into_iter()
                .find(|k| long / k >= side)
                .unwrap_or(1);
            turned(s.decode(&DecodeRequest::full(scale), cancel).ok()?)
        })?;
    let k = (r.w.max(r.h) / side.max(1)) as usize;
    Some(if k > 1 { pixels::shrink(&r, k) } else { r })
}

/// 交给界面的画面。有透明的先乘上不透明度：放大缩小时相邻的点会混在一起，
/// 不乘的话全透明的点记着的颜色会混进边缘。
pub fn image(p: SharedPixelBuffer<Rgba8Pixel>) -> Image {
    if p.as_slice().iter().all(|p| p.a == 255) {
        return Image::from_rgba8(p);
    }
    let mut p = p;
    for px in p.make_mut_slice() {
        let by = |c: u8| ((u32::from(c) * u32::from(px.a) + 127) / 255) as u8;
        *px = Rgba8Pixel {
            r: by(px.r),
            g: by(px.g),
            b: by(px.b),
            a: px.a,
        };
    }
    Image::from_rgba8_premultiplied(p)
}

/// 和 [`halved`] 分一样多级。
fn halved_glow(g: pixels::Glow) -> Vec<pixels::Glow> {
    let mut v = vec![g];
    while let Some(l) = v.last()
        && l.w.max(l.h) >= 512
    {
        let next = l.half();
        v.push(next);
    }
    v
}

pub fn halved(mut r: pixels::Rgba) -> Levels {
    let mut v = Vec::new();
    loop {
        v.push(SharedPixelBuffer::clone_from_slice(&r.data, r.w, r.h));
        if r.w.max(r.h) < 512 {
            return v;
        }
        r = pixels::shrink(&r, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_seen_is_light_or_dark() {
        let of = |all: &[([u8; 4], usize)]| {
            let mut t = Tone::default();
            for (c, n) in all {
                t.add(&c.repeat(*n));
            }
            t.told()
        };
        let clear = ([0; 4], 50);
        assert_eq!(of(&[clear]), None);
        assert_eq!(of(&[clear, ([255, 255, 255, 60], 9)]), Some(true));
        assert_eq!(of(&[clear, ([20, 20, 30, 255], 9)]), Some(false));
        assert_eq!(of(&[clear, ([255; 4], 9), ([255, 0, 0, 255], 1)]), None);
        // 没有透明的地方，不用垫。
        assert_eq!(of(&[([255; 4], 9)]), None);
    }

    /// 交给编辑软件的文件，这边还开着也要能照常存：截短了重写、改名、换成新的。
    #[test]
    fn a_loose_file_can_be_saved_over() {
        let dir = std::env::temp_dir().join(format!("ariadne-loose-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 小文件本来就整个读进内存，要大一些的才说明问题。
        let bmp = {
            let (w, h) = (300u32, 300u32);
            let mut b = b"BM".to_vec();
            b.extend((54 + w * h * 3).to_le_bytes());
            b.extend([0; 4]);
            for v in [54, 40, w, h] {
                b.extend(v.to_le_bytes());
            }
            b.extend([1, 0, 24, 0]);
            b.extend([0; 24]);
            b.resize((54 + w * h * 3) as usize, 90);
            b
        };
        let text = "湖边的一天，风很轻。\n".repeat(20_000).into_bytes();
        let table = "日期,水位,气温\n1,2.5,18\n".repeat(20_000).into_bytes();
        let mut svg =
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">"#.to_vec();
        for i in 0..3000 {
            svg.extend(format!(r#"<rect x="{}" y="3" width="2" height="2"/>"#, i % 40).bytes());
        }
        svg.extend(b"</svg>");
        for (name, bytes) in [
            ("a.bmp", bmp),
            ("a.txt", text),
            ("a.csv", table),
            ("a.svg", svg),
        ] {
            assert!(bytes.len() > 64 << 10, "{name}");
            let (file, other) = (dir.join(name), dir.join(format!("new-{name}")));
            std::fs::write(&file, &bytes).unwrap();
            let kept = open(&file, loose, &CancelToken::new());
            let kept = kept.map_err(|e| e.why).unwrap();
            std::fs::write(&file, &bytes[..100]).unwrap();
            std::fs::write(&other, &bytes).unwrap();
            std::fs::rename(&other, &file).unwrap();
            std::fs::remove_file(&file).unwrap();
            // 手里的这一份还是原来的样子。
            assert_eq!(kept.session.source().bytes(), bytes, "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
