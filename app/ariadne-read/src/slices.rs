//! 一层一层的扫描和多维数据：每一层、每个时刻、每个通道摊成一页。
//!
//! 解码器各有各的取法：医学体数据按帧取，科学数据按坐标轴取，有的文件里还有好几份数据。
//! 这里统一成“第几页”，播放器那边和翻 PDF 没有区别。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

use rayon::prelude::*;
use specular_core::nd::{Limits, Stretch};
use specular_core::{CancelToken, PixelLayout, Raster, Source};
use specular_decode::science::{NdAxis, NdPlane, ScienceSummary, seismic_lut};
use specular_decode::{
    ContentsEntry, DecodeError, DecodeRequest, Format, ImageInfo, MedicalSummary, ModalityFrame,
    PageLabel, Result, Session,
};
use specular_dicom::{Rendered, Voi, VoiSource, series};

use crate::page::raster;

pub mod curve;
pub(crate) mod marks;

use marks::Drawn;

/// 文件里分开的数据超过这么多份时，只翻数据本身，不再展开每份里的层。
const OUTER: u32 = 256;

/// 能一层层看的就摊开，否则原样返回。
pub fn spread(s: Arc<dyn Session>) -> Arc<dyn Session> {
    let deck = match frames(&s).or_else(|| grid(&s)) {
        Some(d) => Arc::new(d),
        None => return s,
    };
    let at = deck.start;
    Deck::page(&deck, at).unwrap_or(s)
}

/// 和它合成一套的文件（同一次扫描的各层），包括它自己。
pub fn members(s: &dyn Session) -> Vec<PathBuf> {
    match s
        .as_any()
        .and_then(|a| a.downcast_ref::<Slide>())
        .map(|s| &s.deck.what)
    {
        Some(What::Files(v, _)) => v.iter().map(|f| f.0.clone()).collect(),
        _ => Vec::new(),
    }
}

/// 这一套里缺了什么。
pub fn missing(s: &dyn Session) -> Vec<String> {
    let own = s.as_any().and_then(|a| a.downcast_ref::<Slide>());
    own.map_or_else(Vec::new, |s| {
        let mut all = s.deck.lacks.clone();
        all.extend(crate::unshown(&*s.deck.base));
        all
    })
}

/// 医生画在这一层上的标注。
pub(crate) fn marks(s: &dyn Session, fine: f64) -> Vec<crate::bearings::Stroke> {
    let own = s.as_any().and_then(|a| a.downcast_ref::<Slide>());
    match own.map(|s| (&s.deck.what, s)) {
        Some((What::Files(_, drawn), s)) => {
            let size = s.info.display_size();
            drawn.on(s.at as usize, size, fine)
        }
        _ => Vec::new(),
    }
}

/// 摊开成一层层的扫描。
pub fn is_stack(s: &dyn Session) -> bool {
    s.as_any().is_some_and(|a| a.is::<Slide>())
}

/// 灰度扫描把哪一段数值画成从黑到白。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub center: f64,
    pub width: f64,
}

/// 文件自己定的窗口，和数值的范围；不是灰度的返回 `None`。
pub fn window(s: &dyn Session, cancel: &CancelToken) -> Option<(Window, (f64, f64))> {
    let f = s.modality_frame(cancel)?.ok()?;
    if !f.is_grey() {
        return None;
    }
    let range = f.value_range()?;
    let whole = Window {
        center: (range.0 + range.1) / 2.0,
        width: (range.1 - range.0).max(1.0),
    };
    let own = match f.default_voi().0 {
        Voi::Window { center, width, .. } => Window { center, width },
        Voi::Lut(_) => whole,
    };
    Some((own, range))
}

/// 换一个窗口画。
pub fn windowed(s: &dyn Session, w: Window, cancel: &CancelToken) -> Option<Result<Raster>> {
    let voi = Voi::Window {
        center: w.center,
        width: w.width.max(1.0),
        function: specular_dicom::VoiFunction::Linear,
    };
    let f = match s.modality_frame(cancel)? {
        Ok(f) => f,
        Err(e) => return Some(Err(e)),
    };
    Some(
        f.render(&voi)
            .map(picture)
            .map_err(|e| DecodeError::Malformed(e.to_string())),
    )
}

/// 一层上的原始数值，指到哪里读到哪里。
pub enum Values {
    Scan(Arc<ModalityFrame>),
    /// 一起画出来的几个通道和各自的单位；数是什么意思。
    Planes(Vec<(Arc<NdPlane>, String)>, Meaning),
}

/// 数值的意思。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Meaning {
    Amount,
    /// 是第几类。
    Class(specular_decode::science::ClassScheme),
    /// 每一位是一个标志。
    Flags,
}

/// 摊开的一页是哪份数据的哪个位置。
pub(crate) struct Now<'a> {
    pub session: &'a dyn Session,
    /// 各轴的位置。
    pub index: Vec<u32>,
    /// 合成颜色的那根轴；单看其中一个通道的是第几个。
    colors: Option<usize>,
    one: Option<u32>,
}

/// 不是科学数据的返回 `None`。
pub(crate) fn now(s: &dyn Session) -> Option<Now<'_>> {
    let slide = s.as_any().and_then(|a| a.downcast_ref::<Slide>());
    let own = slide.and_then(|d| match (&d.deck.what, &d.plane) {
        (What::Grid { parts, .. }, Some((i, index, one))) => {
            let p = parts.get(*i)?;
            Some(Now {
                session: &**p.session.as_ref()?,
                index: index.clone(),
                colors: p.colors,
                one: *one,
            })
        }
        _ => None,
    });
    match (own, slide) {
        (Some(mut own), _) => {
            if let (Some(a), Some(k)) = (own.colors, own.one)
                && let Some(at) = own.index.get_mut(a)
            {
                *at = k;
            }
            Some(own)
        }
        // 只有这一层。
        (None, Some(d)) => now(&**d.whole.as_ref()?),
        (None, None) => {
            let c = s.science()?;
            Some(Now {
                session: s,
                index: match c.start.len() == c.axes.len() {
                    true => c.start.clone(),
                    false => vec![0; c.axes.len()],
                },
                colors: c.channel_axis,
                one: None,
            })
        }
    }
}

/// 没有数值的（普通图片）返回 `None`。
pub fn values(s: &dyn Session, cancel: &CancelToken) -> Option<Values> {
    if let Some(f) = s.modality_frame(cancel) {
        return f.ok().map(Values::Scan);
    }
    let Now {
        session: s,
        index,
        colors,
        one,
    } = now(s)?;
    if let Some(f) = s.modality_frame(cancel) {
        return f.ok().map(Values::Scan);
    }
    let c = s.science()?;
    let shown = match (colors, one) {
        (Some(a), None) => (0..c.axes[a].len.min(4)).map(|k| (a, k)).collect(),
        (Some(a), Some(k)) => vec![(a, k)],
        (None, _) => Vec::new(),
    };
    let plane = |index: &[u32]| {
        let p = s.nd_plane(index, cancel)?.ok()?;
        let alike = (p.width, p.height) == (s.info().width, s.info().height);
        alike.then(|| (p, c.unit_at(index).unwrap_or_default().to_owned()))
    };
    let planes: Option<Vec<_>> = if shown.is_empty() {
        plane(&index).map(|p| vec![p])
    } else {
        let one = |&(a, k): &(usize, u32)| {
            let mut i = index.clone();
            i[a] = k;
            plane(&i)
        };
        shown.iter().map(one).collect()
    };
    let meaning = match c.classes {
        Some(scheme) => Meaning::Class(scheme),
        None if c.flags_at(&index) => Meaning::Flags,
        None => Meaning::Amount,
    };
    planes.map(|p| Values::Planes(p, meaning))
}

impl Values {
    /// 这一点的数值，带单位；这里没有数据的是 `None`。
    pub fn at(&self, x: u32, y: u32) -> Option<String> {
        match self {
            Values::Scan(f) => Some(with_unit(f.value_at(x, y)?, f.unit().unwrap_or_default())),
            Values::Planes(all, meaning) => {
                if let ([(p, _)], Meaning::Class(scheme)) = (&all[..], meaning) {
                    let v = p.value(x, y)?;
                    let name = crate::bearings::class(*scheme, v)?;
                    return Some(match v.is_finite() {
                        true => format!("{v}  {name}"),
                        false => name.to_owned(),
                    });
                }
                let one = |(p, unit): &(Arc<NdPlane>, String)| {
                    let v = p.value(x, y).filter(|v| v.is_finite())?;
                    let own = with_unit(f64::from(v), unit);
                    let bits = (*meaning == Meaning::Flags).then(|| crate::bearings::flags(v));
                    Some(match bits.flatten() {
                        Some(bits) => tf!("{value}（标志位 {bits}）", value = own, bits = bits),
                        None => own,
                    })
                };
                let all: Vec<String> = all.iter().filter_map(one).collect();
                (!all.is_empty()).then(|| all.join("  "))
            }
        }
    }

    /// 画面上朝这个方向是病人的哪一侧（L、R、A、P、S、I）。
    pub fn toward(&self, dx: f64, dy: f64) -> Option<String> {
        match self {
            Values::Scan(f) => f.patient_axes()?.label(dx, dy),
            Values::Planes(..) => None,
        }
    }

    /// 两点（像素）之间实际有多远：数、单位，和是不是只能估计。没写实际大小的是 `None`。
    pub fn distance(&self, a: (f64, f64), b: (f64, f64)) -> Option<(f64, &'static str, bool)> {
        use specular_decode::drawing::specular_measure::P;
        let Values::Scan(f) = self else {
            return None;
        };
        let (a, b) = (P::new(a.0, a.1), P::new(b.0, b.1));
        let c = f.calibration().measure(&[a, b]).ok()?;
        Some((c.distance(a, b), c.unit.symbol(), c.source.is_approximate()))
    }
}

/// 位数按大小定：几千的不要小数，零点几的多留几位。
fn with_unit(v: f64, unit: &str) -> String {
    let digits = match v.abs() {
        _ if v.fract() == 0.0 => 0,
        a if a >= 1000.0 => 1,
        a if a >= 1.0 => 3,
        a if a >= 1e-4 => 6,
        _ => return format!("{v:.3e} {unit}").trim_end().to_owned(),
    };
    format!("{} {unit}", crate::trim(v, digits))
        .trim_end()
        .to_owned()
}

struct Deck {
    base: Arc<dyn Session>,
    what: What,
    count: u32,
    /// 一打开停在哪页。
    start: u32,
    contents: Arc<[ContentsEntry]>,
    /// 缺了什么，给用户看的话。
    lacks: Vec<String>,
}

/// 哪一份数据、停在哪几层，最小和最大的值是多少。
type Known = HashMap<(usize, Vec<u32>), Option<(f32, f32)>>;

enum What {
    /// 一帧帧的：每卷多少层，一共几卷。
    Frames {
        layers: u32,
        volumes: u32,
        voi: OnceLock<Option<Voi>>,
    },
    /// 同一次检查的许多文件：文件和其中第几帧。
    Files(Vec<(PathBuf, u32)>, Drawn),
    Grid {
        parts: Vec<Part>,
        limits: Mutex<Known>,
    },
}

/// 文件里的一份数据。
struct Part {
    /// 它是解码器的第几页。
    page: u32,
    /// 从第几页开始、一共几页。
    first: u32,
    count: u32,
    /// 有多个维度时，要翻的那些轴（在摘要里的序号），最后一个翻得最快。
    axes: Vec<usize>,
    /// 当颜色合在一起看的轴。
    colors: Option<usize>,
    session: Option<Arc<dyn Session>>,
}

fn frames(s: &Arc<dyn Session>) -> Option<Deck> {
    s.medical()?;
    let count = s.page_count();
    if count > 1 {
        let volumes = s.research_volume().map_or(1, |v| v.volumes.max(1) as u32);
        return Some(Deck {
            base: Arc::clone(s),
            what: What::Frames {
                layers: (count / volumes).max(1),
                volumes,
                voi: OnceLock::new(),
            },
            count,
            start: s.page_index(),
            contents: Arc::new([]),
            lacks: Vec::new(),
        });
    }
    let (files, drawn, lacks) = same_series(s)?;
    let own = s.source().path();
    let start = files.iter().position(|f| f.0 == own)?;
    Some(Deck {
        base: Arc::clone(s),
        count: files.len() as u32,
        start: start as u32,
        what: What::Files(files, drawn),
        contents: Arc::new([]),
        lacks,
    })
}

/// 最多看多少个文件。
const MOST_FILES: usize = 5000;

/// 一层的文件，读进内存，不占着它。
fn one_layer(path: &std::path::Path) -> std::io::Result<Source> {
    Source::light(path, 64 << 20, std::time::Duration::from_millis(100))
}

/// 一套片子：每一层在哪个文件的第几页；画在上面的标注；还有缺了什么。
type Series = (Vec<(PathBuf, u32)>, Drawn, Vec<String>);

/// CT、核磁共振常常一层一个文件：同一个文件夹里属于同一次扫描的排成一套。
fn same_series(s: &Arc<dyn Session>) -> Option<Series> {
    if s.info().format != Format::Dicom {
        return None;
    }
    let path = s.source().path();
    let limits = series::ScanLimits {
        files: MOST_FILES,
        dicomdir_levels: 0,
    };
    let scan = series::scan(path, limits, &AtomicBool::new(false)).ok()?;
    let mine = scan
        .series
        .into_iter()
        .find(|s| s.items.iter().any(|i| i.key == path))?;
    let gaps = mine.missing();
    let lacks = (gaps > 0)
        .then(|| tf!("扫描不连续，约缺少 {n} 层", n = gaps))
        .into_iter()
        .chain(
            scan.capped
                .then(|| tf!("文件夹中的文件过多，仅读取了前 {n} 个", n = MOST_FILES)),
        )
        .collect();
    let layers = mine
        .items
        .into_iter()
        .filter(|i| i.instance.has_image())
        .flat_map(|i| {
            (0..i.instance.frames).map(move |k| (i.key.clone(), i.instance.sop_uid.clone(), k))
        });
    let (files, sops): (Vec<_>, Vec<_>) =
        layers.map(|(path, sop, k)| ((path, k), (sop, k))).unzip();
    let drawn = Drawn::read(&scan.presentations, sops);
    (files.len() > 1 || !drawn.is_empty()).then_some((files, drawn, lacks))
}

fn grid(s: &Arc<dyn Session>) -> Option<Deck> {
    let pages = s.page_count();
    if pages > 1 && !crate::is_paged(&**s) || pages > OUTER {
        return None;
    }
    let sessions: Vec<Option<Arc<dyn Session>>> = (0..pages.max(1))
        .into_par_iter()
        .map(|p| {
            if p == s.page_index() || pages <= 1 {
                Some(Arc::clone(s))
            } else {
                s.open_page(p).ok()
            }
        })
        .collect();
    let mut parts = Vec::new();
    let mut lost = 0;
    let mut first = 0;
    for (page, session) in sessions.into_iter().enumerate() {
        // 打不开的那一份跳过，别让整个文件都看不了。
        let Some(session) = session else {
            lost += 1;
            continue;
        };
        let science = session
            .science()
            .filter(|c| !c.raster_only && s.info().format != Format::Grib || pages <= 1);
        let colors = science
            .and_then(|c| c.channel_axis)
            .filter(|&a| science.is_some_and(|c| c.axes[a].len > 1));
        let axes: Vec<usize> = science
            .filter(|c| !c.raster_only)
            .into_iter()
            .flat_map(|c| c.axes.iter().enumerate())
            .filter(|(i, a)| a.len > 1 && Some(*i) != colors)
            .map(|(i, _)| i)
            .collect();
        let mut count = science
            .map_or(1, |c| axes.iter().map(|&a| c.axes[a].len).product::<u32>())
            .max(1);
        // 荧光图的几个通道：先看合在一起的，再逐个看。
        if let (Some(a), Some(c)) = (colors, science)
            && apart(c, a)
        {
            count *= 1 + c.axes[a].len;
        }
        parts.push(Part {
            page: page as u32,
            first,
            count,
            axes,
            colors,
            session: Some(session),
        });
        first += count;
    }
    let special = s
        .science()
        .is_some_and(|c| !c.raster_only && (c.seismic.is_some() || !c.luts.is_empty()));
    if parts.iter().all(|p| p.count == 1) && !special {
        return None;
    }
    let start = parts
        .iter()
        .find(|p| p.page == s.page_index())
        .map_or(0, |p| {
            let start = s.science().map(|c| c.start.clone()).unwrap_or_default();
            let c = s.science();
            p.first
                + p.axes.iter().fold(0, |n, &a| {
                    n * c.map_or(1, |c| c.axes[a].len) + start.get(a).copied().unwrap_or(0)
                })
        });
    let contents = if parts.len() > 1 {
        parts
            .iter()
            .map(|p| ContentsEntry {
                title: p
                    .session
                    .as_ref()
                    .and_then(title)
                    .unwrap_or_else(|| (p.page + 1).to_string())
                    .into(),
                depth: 0,
                page: Some(p.first),
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(Deck {
        base: Arc::clone(s),
        count: first,
        start,
        what: What::Grid {
            parts,
            limits: Mutex::default(),
        },
        contents: contents.into(),
        lacks: (lost > 0)
            .then(|| tf!("{n} 份数据无法读取，未显示", n = lost))
            .into_iter()
            .collect(),
    })
}

/// 一份数据的名字。
fn title(s: &Arc<dyn Session>) -> Option<String> {
    let c = s.science();
    s.page_label()
        .and_then(|l| crate::page_name(&l))
        .or_else(|| c.and_then(|c| c.title.clone().or_else(|| c.dataset.clone())))
        .filter(|t| !t.trim().is_empty())
}

/// 通道是各拍各的（荧光），不是一张彩色照片的红绿蓝。
fn apart(c: &ScienceSummary, axis: usize) -> bool {
    !c.channel_colours.is_empty()
        || c.axes[axis].labels.iter().any(|l| {
            !matches!(
                l.to_ascii_uppercase().as_str(),
                "R" | "G" | "B" | "RED" | "GREEN" | "BLUE" | ""
            )
        })
}

/// 摊开后的一页。
struct Slide {
    deck: Arc<Deck>,
    at: u32,
    info: ImageInfo,
    label: Option<PageLabel>,
    /// 这一页就是别的会话的画面（单独一个文件，或者文件里的一份平面数据）。
    whole: Option<Arc<dyn Session>>,
    /// 平面数据：哪一份、各轴的位置、单看哪个通道。
    plane: Option<(usize, Vec<u32>, Option<u32>)>,
}

impl Deck {
    fn page(deck: &Arc<Deck>, at: u32) -> Result<Arc<dyn Session>> {
        let missing = || DecodeError::Unsupported(format!("no page {at}"));
        if at >= deck.count {
            return Err(missing());
        }
        let mut slide = Slide {
            deck: Arc::clone(deck),
            at,
            info: deck.base.info().clone(),
            label: None,
            whole: None,
            plane: None,
        };
        let name = match &deck.what {
            What::Frames {
                layers, volumes, ..
            } => (*volumes > 1).then(|| {
                tf!(
                    "第 {volume} 卷，第 {layer} 层",
                    volume = at / layers + 1,
                    layer = at % layers + 1
                )
            }),
            What::Files(files, _) => {
                let (path, frame) = files.get(at as usize).ok_or_else(missing)?;
                let s = if path == deck.base.source().path() {
                    Arc::clone(&deck.base)
                } else {
                    crate::registry().open(Arc::new(one_layer(path)?))?
                };
                slide.info = s.info().clone();
                slide.whole = Some(match frame {
                    0 => s,
                    k => frames(&s)
                        .map(Arc::new)
                        .ok_or_else(missing)
                        .and_then(|d| Deck::page(&d, *k))?,
                });
                None
            }
            What::Grid { parts, .. } => {
                let i = parts.partition_point(|p| p.first <= at) - 1;
                let p = &parts[i];
                let s = p.session.clone().ok_or_else(missing)?;
                slide.info = s.info().clone();
                let mut name: Vec<String> =
                    title(&s).into_iter().filter(|_| parts.len() > 1).collect();
                if let Some(c) = s
                    .science()
                    .filter(|c| p.count > 1 || c.seismic.is_some() || !c.luts.is_empty())
                {
                    let mut rest = at - p.first;
                    let mut index = vec![0; c.axes.len()];
                    let mut one = None;
                    if let Some(a) = p.colors.filter(|&a| apart(c, a)) {
                        let n = p.count / (1 + c.axes[a].len);
                        one = (rest / n).checked_sub(1);
                        rest %= n;
                    }
                    for &a in p.axes.iter().rev() {
                        index[a] = rest % c.axes[a].len;
                        rest /= c.axes[a].len;
                    }
                    if let (Some(a), Some(k)) = (p.colors, one) {
                        name.push(position(c, a, k));
                    }
                    // 只有一个没名字的维度时，页码已经说清楚了。
                    let bare =
                        |a: &usize| c.axes[*a].name.is_empty() && c.axes[*a].labels.is_empty();
                    if !(name.is_empty() && p.axes.len() == 1 && p.axes.iter().all(bare)) {
                        name.extend(p.axes.iter().map(|&a| position(c, a, index[a])));
                    }
                    slide.info.icc_profile = None;
                    slide.info.has_alpha = false;
                    slide.plane = Some((i, index, one));
                } else {
                    slide.whole = Some(s);
                }
                (!name.is_empty()).then(|| ariadne_lang::row(&name, " · "))
            }
        };
        slide.label = name.map(|n| PageLabel::Map { name: n.into() });
        Ok(Arc::new(slide))
    }
}

/// “时间 3 / 12”这样的一小段；文件里有名字的用名字。
fn position(c: &ScienceSummary, axis: usize, at: u32) -> String {
    let a = &c.axes[axis];
    if let Some(l) = a.labels.get(at as usize).filter(|l| !l.trim().is_empty()) {
        return l.clone();
    }
    let name = match a.name.to_ascii_lowercase().as_str() {
        "" => return format!("{}/{}", at + 1, a.len),
        "time" | "t" => t!("切面", "时刻"),
        "channel" => t!("切面", "通道"),
        "level" => t!("切面", "层"),
        "parameter" => t!("切面", "量"),
        "member" => t!("切面", "成员"),
        "frame" => t!("切面", "帧"),
        _ => a.name.as_str(),
    };
    format!("{name} {}/{}", at + 1, a.len)
}

impl Slide {
    fn frame(
        &self,
        layers: u32,
        voi: &OnceLock<Option<Voi>>,
        cancel: &CancelToken,
    ) -> Result<Raster> {
        let base = &self.deck.base;
        let get = |k| {
            base.modality_frame_at(k, cancel)
                .unwrap_or_else(|| Err(DecodeError::Unsupported("frame".into())))
        };
        let frame = get(self.at)?;
        // 文件没写窗宽窗位时按数值范围定。每层各定各的会一页亮一页暗，统一用中间那层的。
        let fixed = voi.get_or_init(|| {
            let middle = get(layers / 2).ok()?;
            let (v, from) = middle.default_voi();
            (from == VoiSource::MinMax && middle.is_grey()).then_some(v)
        });
        let img = match fixed {
            Some(v) => frame.render(v),
            None => frame.render_default(),
        }
        .map_err(|e| DecodeError::Malformed(e.to_string()))?;
        Ok(picture(img))
    }

    fn plane(
        &self,
        part: usize,
        index: &[u32],
        one: Option<u32>,
        cancel: &CancelToken,
    ) -> Result<Raster> {
        let What::Grid { parts, limits } = &self.deck.what else {
            return Err(DecodeError::UnsupportedFormat);
        };
        let p = &parts[part];
        let none = || DecodeError::Unsupported("no such plane".into());
        let s = p.session.as_ref().ok_or_else(none)?;
        let c = s.science().ok_or_else(none)?;
        let read = |index: &[u32]| s.nd_plane(index, cancel).unwrap_or_else(|| Err(none()));
        // 一组（同一通道、同一时刻……）共用一套明暗，翻层时才不会忽明忽暗。几种不同的量
        // （数值和它的误差、高度和亮度）差着好几个数量级，各用各的。
        let range = |index: &[u32], plane: &NdPlane| -> Option<(f32, f32)> {
            let channel = c.channel_axis.map_or(0, |a| index[a] as usize);
            if let Some(&(lo, hi)) = c.display_ranges.get(channel).or(c.display_ranges.first()) {
                return Some((lo as f32, hi as f32));
            }
            let mut key = index.to_vec();
            let alike = |a: &usize| !own(&c.axes[*a]);
            let fastest = p.axes.last().copied().filter(alike);
            if let Some(a) = fastest {
                key[a] = u32::MAX;
            }
            let key = (part, key);
            if let Some(r) = limits.lock().ok().and_then(|m| m.get(&key).copied()) {
                return r;
            }
            let how = if c.seismic.is_some() {
                Limits::SEISMIC
            } else {
                Limits::ZScale
            };
            let mut sample = plane.values.clone();
            if let Some(a) = fastest {
                let n = c.axes[a].len;
                for k in [0, n / 2, n - 1] {
                    let mut i = index.to_vec();
                    i[a] = k;
                    if k != index[a]
                        && let Ok(q) = read(&i)
                        && q.width == plane.width
                    {
                        sample.extend_from_slice(&q.values);
                    }
                }
            }
            let r = how.compute(&sample, plane.width as usize);
            if let Ok(mut m) = limits.lock() {
                m.insert(key, r);
            }
            r
        };
        let shades = |index: &[u32]| -> Result<(u32, u32, Vec<u8>)> {
            let plane = read(index)?;
            let r = range(index, &plane);
            Ok((plane.width, plane.height, grey(&plane.values, r)))
        };
        let mut out: Vec<[f32; 3]> = Vec::new();
        let (mut w, mut h) = (0, 0);
        match p.colors.filter(|_| one.is_none()) {
            Some(a) => {
                for k in 0..c.axes[a].len.min(8) {
                    let mut i = index.to_vec();
                    i[a] = k;
                    let (pw, ph, g) = shades(&i)?;
                    if out.is_empty() {
                        (w, h) = (pw, ph);
                        out = vec![[0.0; 3]; g.len()];
                    }
                    let tint = tint(c, a, k);
                    out.par_iter_mut().zip(&g).for_each(|(o, &g)| {
                        for (o, t) in o.iter_mut().zip(tint) {
                            *o += f32::from(g) * t;
                        }
                    });
                }
            }
            None => {
                let mut i = index.to_vec();
                if let (Some(a), Some(k)) = (p.colors, one) {
                    i[a] = k;
                }
                let channel = c.channel_axis.map_or(0, |a| i[a] as usize);
                let (pw, ph, g) = shades(&i)?;
                (w, h) = (pw, ph);
                let lut = c
                    .luts
                    .get(channel)
                    .or(c.luts.first())
                    .cloned()
                    .or_else(|| c.seismic.is_some().then(seismic_lut));
                out = g
                    .par_iter()
                    .map(|&g| {
                        lut.as_ref()
                            .map_or([f32::from(g); 3], |l| l[usize::from(g)].map(f32::from))
                    })
                    .collect();
            }
        }
        let data = out
            .par_iter()
            .flat_map_iter(|p| {
                [
                    p[0].min(255.0) as u8,
                    p[1].min(255.0) as u8,
                    p[2].min(255.0) as u8,
                    255,
                ]
            })
            .collect();
        Ok(raster(data, (0, 0), (w, h), 1))
    }
}

/// 沿着这条轴换的是另一种量，不是同一种量的另一层。
fn own(a: &NdAxis) -> bool {
    use specular_decode::science::AxisKind;
    let kinds = [AxisKind::Extension, AxisKind::Field, AxisKind::Part];
    kinds.contains(&a.kind) || a.kind == AxisKind::Channel && !a.labels.is_empty()
}

/// 数值变成明暗；没有数值的地方是黑的。
fn grey(values: &[f32], range: Option<(f32, f32)>) -> Vec<u8> {
    let Some((lo, hi)) = range else {
        return vec![0; values.len()];
    };
    let k = if hi > lo { 1.0 / (hi - lo) } else { 0.0 };
    values
        .par_iter()
        .map(|&v| {
            let x = if v.is_finite() {
                ((v - lo) * k).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (specular_core::nd::apply(Stretch::Linear, x, &[]) * 255.0 + 0.5) as u8
        })
        .collect()
}

/// 第 `k` 个通道的颜色。
fn tint(c: &ScienceSummary, axis: usize, k: u32) -> [f32; 3] {
    if let Some(&t) = c.channel_colours.get(k as usize) {
        return t;
    }
    let n = c.axes[axis].len;
    if n <= 3 {
        return std::array::from_fn(|i| if i as u32 == k { 1.0 } else { 0.0 });
    }
    // 荧光图习惯的次序：蓝绿红，再是紫红、青、黄、白。
    const MORE: [[f32; 3]; 8] = [
        [0.1, 0.35, 1.0],
        [0.0, 1.0, 0.2],
        [1.0, 0.1, 0.1],
        [1.0, 0.0, 1.0],
        [0.0, 1.0, 1.0],
        [1.0, 1.0, 0.0],
        [0.6, 0.6, 0.6],
        [1.0, 0.5, 0.0],
    ];
    MORE[k as usize % MORE.len()]
}

fn picture(img: specular_dicom::Image) -> Raster {
    let wide = |v: Vec<u16>| {
        v.into_iter()
            .flat_map(|x| x.to_ne_bytes())
            .collect::<Vec<u8>>()
    };
    let (layout, data) = match img.pixels {
        Rendered::Gray16(v) => (PixelLayout::Gray16, wide(v)),
        Rendered::Rgba8(v) => (PixelLayout::Rgba, v),
        Rendered::Rgba16(v) => (
            PixelLayout::Rgba16(specular_core::HdrEncoding::SRGB),
            wide(v),
        ),
    };
    let mut r = raster(data, (0, 0), (img.width, img.height), 1);
    r.planes[0].stride = img.width as usize * layout.pixel_bytes();
    r.layout = layout;
    r.truncated = img.truncated;
    r
}

impl Session for Slide {
    fn info(&self) -> &ImageInfo {
        &self.info
    }
    fn source(&self) -> &Arc<Source> {
        self.whole.as_ref().unwrap_or(&self.deck.base).source()
    }
    fn decode_preview(&self) -> Option<Result<Raster>> {
        None
    }
    /// 切片没有缩小的版本，总是给原大的；界面自己会缩。
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        if let Some(s) = &self.whole {
            return s.decode(req, cancel);
        }
        let full = match (&self.deck.what, &self.plane) {
            (What::Frames { layers, voi, .. }, _) => self.frame(*layers, voi, cancel)?,
            (_, Some((part, index, one))) => self.plane(*part, index, *one, cancel)?,
            _ => return Err(DecodeError::UnsupportedFormat),
        };
        if cancel.is_cancelled() {
            return Err(DecodeError::Cancelled);
        }
        Ok(full)
    }
    fn page_count(&self) -> u32 {
        self.deck.count
    }
    fn page_index(&self) -> u32 {
        self.at
    }
    fn page_label(&self) -> Option<PageLabel> {
        self.label.clone()
    }
    fn open_page(&self, page: u32) -> Result<Arc<dyn Session>> {
        Deck::page(&self.deck, page)
    }
    fn contents(&self) -> Option<Arc<[ContentsEntry]>> {
        (!self.deck.contents.is_empty()).then(|| Arc::clone(&self.deck.contents))
    }
    fn page_points(&self) -> Option<(f32, f32)> {
        self.whole.as_ref().and_then(|s| s.page_points())
    }
    fn medical(&self) -> Option<&MedicalSummary> {
        self.whole.as_ref().unwrap_or(&self.deck.base).medical()
    }
    fn science(&self) -> Option<&ScienceSummary> {
        match (&self.whole, &self.plane, &self.deck.what) {
            (Some(s), ..) => s.science(),
            (_, Some((i, ..)), What::Grid { parts, .. }) => parts[*i].session.as_ref()?.science(),
            _ => None,
        }
    }
    fn modality_frame(&self, cancel: &CancelToken) -> Option<Result<Arc<ModalityFrame>>> {
        match &self.whole {
            Some(s) => s.modality_frame(cancel),
            None => self.deck.base.modality_frame_at(self.at, cancel),
        }
    }
    fn mesh(&self) -> Option<&specular_decode::MeshModel> {
        self.whole.as_ref()?.mesh()
    }
    fn drawing(&self) -> Option<&specular_decode::drawing::DrawingPage> {
        self.whole.as_ref()?.drawing()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
