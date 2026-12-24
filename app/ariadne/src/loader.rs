//! 在后台打开文件、解出画面，界面不等它。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, DecodeRequest, Format, Session};
use specular_video::sound_view::SoundSession;

use ariadne_read::explain;

use crate::input::Kind;
use crate::lyrics::Words;
use crate::pixels;
use crate::roll::Roll;
use crate::scene::{self, Scene};
use crate::sharp::Sheet;
use crate::tracks::Named;

/// 从大到小、每级减半的画面，按当前缩放挑一级显示，缩小时才不会出现锯齿。
pub type Levels = Vec<SharedPixelBuffer<Rgba8Pixel>>;

pub struct Loaded {
    pub kind: Kind,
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
    /// 100% 时占多少物理像素；文档则是逻辑像素（按纸张大小）。
    pub size: (f32, f32),
    pub paper: bool,
    pub alpha: bool,
    /// 适应窗口时可以放大。
    pub grow: bool,
    /// 画面；声音文件则是封面，没有封面时为空。
    pub levels: Levels,
    /// 只有声音、没有画面的文件。
    pub song: Option<Song>,
    /// 能转着看的内容。
    pub scene: Option<Scene>,
    /// 图纸和地图：放大时重画，图层能开关。
    pub sheet: Option<Sheet>,
    /// 没有“原始大小”，百分比按刚好装满窗口算。
    pub free: bool,
    /// 标题旁的一行小字：类型、尺寸、大小。翻页时为空。
    pub note: String,
}

pub struct Song {
    pub named: Named,
    /// 封面化开后的背景。
    pub haze: Option<SharedPixelBuffer<Rgba8Pixel>>,
    /// MIDI 才有。
    pub roll: Option<Roll>,
    pub words: Option<Words>,
}

pub enum Job {
    Open(PathBuf),
    Page(Arc<dyn Session>, u32),
}

/// 做完后调用 `reply`（在后台线程上）。
pub fn run(
    job: Job,
    cancel: CancelToken,
    reply: impl FnOnce(Result<Loaded, String>) + Send + 'static,
) {
    let r = specular_thread::builder("ariadne-open").spawn(move || {
        let r = catch_unwind(AssertUnwindSafe(|| match job {
            Job::Open(p) => open(&p, &cancel),
            Job::Page(doc, n) => page(doc, n, &cancel),
        }));
        reply(r.unwrap_or_else(|_| Err("解码时出错，这个文件可能已损坏".into())));
    });
    if let Err(e) = r {
        eprintln!("无法启动后台线程：{e}");
    }
}

fn open(path: &Path, cancel: &CancelToken) -> Result<Loaded, String> {
    let mut l = read(path, cancel)?;
    l.note = note(path, &l);
    Ok(l)
}

fn note(path: &Path, l: &Loaded) -> String {
    let mut v = Vec::new();
    let packed = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gz"));
    let inner = path.file_stem().map(Path::new).filter(|_| packed);
    if let Some(e) = inner.and_then(|p| p.extension()).or(path.extension()) {
        v.push(e.to_string_lossy().to_uppercase());
    }
    if l.scene.is_some() {
        v.extend(scene::note(&*l.session));
    } else if l.sheet.is_some() {
        if l.pages > 1 {
            v.push(format!("{} 张图", l.pages));
        }
    } else if l.kind == Kind::Pages && l.paper {
        v.push(format!("{} 页", l.pages));
    } else if l.song.is_none() {
        let (w, h) = l.session.info().display_size();
        v.push(format!("{w} × {h}"));
        if l.pages > 1 {
            v.push(format!("{} 幅", l.pages));
        }
    }
    if let Some(c) = l
        .session
        .video()
        .map(|v| &v.codec)
        .filter(|c| l.song.is_none() && !c.is_empty())
    {
        v.push(c.clone());
    }
    // 网页这样先换个样子再显示的，看的也是原来的文件。
    let on_disk = std::fs::metadata(path).ok().filter(|m| m.is_file());
    v.push(bytes(on_disk.map_or_else(
        || l.session.source().bytes().len(),
        |m| m.len() as usize,
    )));
    v.extend(ariadne_read::missing(&*l.session));
    v.join("  ·  ")
}

/// 三位有效数字的文件大小。
fn bytes(n: usize) -> String {
    let mut v = n as f64;
    let mut unit = "B";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1000.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    let digits = match v {
        _ if unit == "B" => 0,
        v if v < 9.995 => 2,
        v if v < 99.95 => 1,
        _ => 0,
    };
    format!("{v:.digits$} {unit}")
}

fn read(path: &Path, cancel: &CancelToken) -> Result<Loaded, String> {
    let source = Source::open(path).map_err(|e| format!("读不到文件：{e}"))?;
    let session = ariadne_read::open(Arc::new(source)).map_err(|e| explain(&e))?;
    if ariadne_read::paper(&*session).is_some() || ariadne_read::is_paged(&*session) {
        let n = session.page_index();
        let contents = session.contents();
        return page(session, n, cancel).map(|l| Loaded { contents, ..l });
    }
    let (w, h) = session.info().display_size();
    if let Some(s) = as_sound(&*session) {
        let cover = s.cover().map(|(w, h, data)| pixels::Rgba {
            w,
            h,
            data: data.to_vec(),
        });
        let roll = Roll::read(session.source().bytes());
        let song = Song {
            named: Named::of(path, s.tags()),
            haze: cover.as_ref().map(|c| {
                let h = pixels::haze(c);
                SharedPixelBuffer::clone_from_slice(&h.data, h.w, h.h)
            }),
            // 卷帘占满了画面，没有地方放歌词。
            words: roll.is_none().then(|| Words::of(path, s.tags())).flatten(),
            roll,
        };
        let levels = cover.map_or_else(Vec::new, |c| halved(pixels::within_limit(c)));
        return Ok(Loaded {
            kind: Kind::Timeline,
            doc: None,
            page: 0,
            pages: 1,
            label: String::new(),
            contents: None,
            size: levels
                .first()
                .map_or((1.0, 1.0), |l| (l.width() as f32, l.height() as f32)),
            paper: false,
            alpha: false,
            grow: true,
            levels,
            song: Some(song),
            scene: None,
            sheet: None,
            free: false,
            note: String::new(),
            session,
        });
    }
    let timeline = session.video().is_some() && session.animation().is_some();
    let mut l = Loaded {
        kind: if timeline {
            Kind::Timeline
        } else {
            Kind::Image
        },
        doc: None,
        page: 0,
        pages: 1,
        label: String::new(),
        contents: None,
        size: (w as f32, h as f32 * ariadne_read::stretch(&*session)),
        paper: false,
        alpha: session.info().has_alpha,
        grow: timeline || session.info().format == Format::Svg,
        levels: Vec::new(),
        song: None,
        scene: None,
        sheet: None,
        free: false,
        note: String::new(),
        session,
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
    } else {
        l.show(cancel)?;
    }
    Ok(l)
}

fn page(doc: Arc<dyn Session>, n: u32, cancel: &CancelToken) -> Result<Loaded, String> {
    let pages = doc.page_count().max(1);
    let session = if n == doc.page_index() {
        Arc::clone(&doc)
    } else {
        doc.open_page(n).map_err(|e| explain(&e))?
    };
    let (w, h) = session.info().display_size();
    // 纸张大小：1 点 = 1/72 英寸，屏幕按 96 dpi。
    let paper = ariadne_read::paper(&*session).map(|(w, h)| (w * 96.0 / 72.0, h * 96.0 / 72.0));
    let mut l = Loaded {
        kind: Kind::Pages,
        page: n,
        pages,
        label: session
            .page_label()
            .and_then(|l| ariadne_read::page_name(&l))
            .unwrap_or_default(),
        contents: None,
        size: paper.unwrap_or((w as f32, h as f32 * ariadne_read::stretch(&*session))),
        paper: paper.is_some(),
        alpha: session.info().has_alpha,
        grow: true,
        levels: Vec::new(),
        song: None,
        scene: None,
        sheet: None,
        free: false,
        note: String::new(),
        doc: Some(doc),
        session,
    };
    l.show(cancel)?;
    Ok(l)
}

impl Loaded {
    /// 准备画面：能转的内容传给显卡，其余解成图片。
    fn show(&mut self, cancel: &CancelToken) -> Result<(), String> {
        self.scene = scene::of(&*self.session);
        if self.scene.is_some() {
            self.kind = Kind::Solid;
            self.alpha = false;
            return Ok(());
        }
        if let Some(sheet) = Sheet::of(&self.session)
            && let Some(levels) = sheet.whole()
        {
            self.kind = Kind::Solid;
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
        self.levels = still(&*self.session, cancel)?;
        Ok(())
    }
}

pub fn as_sound(s: &dyn Session) -> Option<&SoundSession> {
    s.as_any().and_then(|a| a.downcast_ref())
}

fn still(s: &dyn Session, cancel: &CancelToken) -> Result<Levels, String> {
    let info = s.info();
    // 特大的画面直接按解码器的缩小倍数解，省内存。
    let side = info.width.max(info.height);
    let scale = [1, 2, 4, 8]
        .into_iter()
        .find(|k| side.div_ceil(*k) <= pixels::MAX_SIDE)
        .unwrap_or(8);
    let raster = s
        .decode(&DecodeRequest::full(scale), cancel)
        .map_err(|e| explain(&e))?;
    Ok(halved(pixels::within_limit(pixels::to_rgba(
        raster,
        info.orientation,
    )?)))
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
    use super::bytes;

    #[test]
    fn sizes_people_read() {
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1000), "0.98 KB");
        assert_eq!(bytes(20_030_345), "19.1 MB");
        assert_eq!(bytes(150_067_927), "143 MB");
        assert_eq!(bytes(5 << 30), "5.00 GB");
    }
}
