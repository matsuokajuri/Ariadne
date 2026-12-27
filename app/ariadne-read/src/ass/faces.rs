//! 给字幕找字体：先用附在视频里的，再用电脑上装的，缺的字换一种有的字体写。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use harfrust::{Direction, Feature, ShapeOptions, ShaperData, ShaperInstance, UnicodeBuffer};
use rayon::prelude::*;
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag;
use skrifa::string::StringId;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use specular_core::Source;
use specular_drawpage::kurbo::{Affine, BezPath, Shape, Stroke, stroke};

pub type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

#[derive(Clone)]
enum Data {
    File(PathBuf),
    Here(Bytes),
}

/// 一个字体叫什么、什么样，用到时才真的打开。
struct Entry {
    /// 家族名，都是小写。
    families: Vec<String>,
    /// 单独这一个的全名。
    names: Vec<String>,
    weight: f32,
    italic: bool,
    data: Data,
    index: u32,
}

/// 打开了的字体。长度都以字号为单位。
pub struct Face {
    /// 每个打开的字体自己的号码。
    id: u64,
    data: Bytes,
    index: u32,
    pub em: f64,
    /// Windows 排字用的上下高度，加起来就是字幕里说的字号。
    pub up: f64,
    pub down: f64,
    /// 竖排时字往下多少。
    pub sink: f64,
    pub underline: (f64, f64),
    pub strike: (f64, f64),
    weight: f32,
    italic: bool,
    location: Location,
    shaper: ShaperData,
    drawn: Mutex<HashMap<u32, Arc<BezPath>>>,
}

/// 排好的一个字形：第几个字、字形编号、走多远、偏多少（字体单位）。
#[derive(Clone, Copy, Debug)]
pub struct Shaped {
    pub cluster: usize,
    pub id: u32,
    pub step: f64,
    pub shift: (f64, f64),
}

struct Mapped(Source);

impl AsRef<[u8]> for Mapped {
    fn as_ref(&self) -> &[u8] {
        self.0.bytes()
    }
}

impl Data {
    fn open(&self) -> Option<Bytes> {
        match self {
            Data::File(p) => Some(Arc::new(Mapped(Source::open(p).ok()?))),
            Data::Here(b) => Some(Arc::clone(b)),
        }
    }
}

fn entries(data: Data) -> Vec<Entry> {
    let Some(open) = data.open() else {
        return Vec::new();
    };
    let bytes = (*open).as_ref();
    let mut out = Vec::new();
    for index in 0.. {
        let Ok(font) = FontRef::from_index(bytes, index) else {
            break;
        };
        let named = |ids: &[StringId]| {
            let mut v: Vec<String> = ids
                .iter()
                .flat_map(|id| font.localized_strings(*id))
                .map(|s| s.to_string().trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            v.sort();
            v.dedup();
            v
        };
        let a = font.attributes();
        out.push(Entry {
            families: named(&[StringId::FAMILY_NAME, StringId::TYPOGRAPHIC_FAMILY_NAME]),
            names: named(&[StringId::FULL_NAME, StringId::POSTSCRIPT_NAME]),
            weight: a.weight.value(),
            italic: a.style != skrifa::attribute::Style::Normal,
            data: data.clone(),
            index,
        });
        if !bytes.starts_with(b"ttcf") {
            break;
        }
    }
    out
}

/// 电脑上装的。第一次用到时翻一遍，只读名字。
static INSTALLED: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let own =
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Microsoft\Windows\Fonts"));
    let files: Vec<PathBuf> = [Some(crate::substitute::folder()), own]
        .into_iter()
        .flatten()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten().map(|e| e.path()))
        .filter(|p| {
            let e = crate::extension(p);
            ["ttf", "otf", "ttc", "otc"].contains(&e.as_str())
        })
        .collect();
    files
        .into_par_iter()
        .flat_map_iter(|f| entries(Data::File(f)))
        .collect()
});

/// 缺字时依次试的，常见的文字都有。
const REST: &[&str] = &[
    "microsoft yahei",
    "yu gothic",
    "malgun gothic",
    "segoe ui",
    "segoe ui symbol",
    "leelawadee ui",
    "nirmala ui",
    "arial",
    "tahoma",
    "ebrima",
    "gadugi",
    "microsoft himalaya",
    "mongolian baiti",
    "myanmar text",
    "sylfaen",
    "segoe ui historic",
    "simsun-extb",
    "mingliu-extb",
    "simsun-extg",
    "segoe ui emoji",
];

/// 名字、字重、斜不斜。
type Key = (String, i32, bool);

/// 一部片子的字幕用得到的字体。
pub struct Faces {
    own: Vec<Entry>,
    open: Mutex<HashMap<Key, Option<Arc<Face>>>>,
}

impl Faces {
    /// `own`：附在视频里、写在脚本里的字体文件。
    pub fn new(own: Vec<Bytes>) -> Faces {
        Faces {
            own: own
                .into_par_iter()
                .flat_map_iter(|b| entries(Data::Here(b)))
                .collect(),
            open: Mutex::default(),
        }
    }

    fn all(&self) -> impl Iterator<Item = &Entry> {
        self.own.iter().chain(INSTALLED.iter())
    }

    /// 就叫这个名字的字体；没有就是 `None`。
    pub fn named(&self, name: &str, weight: i32, italic: bool) -> Option<Arc<Face>> {
        let name = name.trim().trim_start_matches('@').to_lowercase();
        let key = (name, weight, italic);
        let lock = || self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(f) = lock().get(&key) {
            return f.clone();
        }
        let (name, ..) = &key;
        // 家族里挑最像的；直接写了某一个的全名就是它。
        let far = |e: &Entry| {
            let slant = if e.italic == italic { 0.0 } else { 500.0 };
            slant + (e.weight - weight as f32).abs()
        };
        let whole = |e: &&Entry| e.names.contains(name) && !e.families.contains(name);
        let found = self.all().find(whole).or_else(|| {
            self.all()
                .filter(|e| e.families.contains(name))
                .min_by(|a, b| far(a).total_cmp(&far(b)))
        });
        let face = found
            .and_then(|e| Face::open(e, weight as f32))
            .map(Arc::new);
        lock().insert(key, face.clone());
        face
    }

    /// 写 `c` 用的字体；`first` 里没有这个字就换一种。
    pub fn for_char(
        &self,
        first: Option<&Arc<Face>>,
        c: char,
        weight: i32,
        italic: bool,
        han: Han,
    ) -> Option<Arc<Face>> {
        if let Some(f) = first.filter(|f| f.has(c) || f.places(c)) {
            return Some(Arc::clone(f));
        }
        let han = match han {
            // 游ゴシック的常规体太细，屏幕上看不清。
            Han::Japanese if weight < 600 => {
                &["yu gothic medium", "yu gothic", "meiryo", "ms gothic"][..]
            }
            Han::Japanese => &["yu gothic", "meiryo", "ms gothic"],
            Han::Traditional => &["microsoft jhenghei", "mingliu"],
            Han::Korean => &["malgun gothic"],
            Han::Simplified => &[],
        };
        let mut list = han.iter().chain(REST);
        list.find_map(|n| self.named(n, weight, italic).filter(|f| f.has(c)))
    }
}

/// 汉字照哪里的写法。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Han {
    Simplified,
    Traditional,
    Japanese,
    Korean,
}

struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), -f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), -f64::from(y)));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0
            .quad_to((f64::from(a), -f64::from(b)), (f64::from(x), -f64::from(y)));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.curve_to(
            (f64::from(a), -f64::from(b)),
            (f64::from(c), -f64::from(d)),
            (f64::from(x), -f64::from(y)),
        );
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

/// 字体没有粗体时自己加粗：四周粗六十四分之一个字，左边和底边不动。
pub fn thick(mut o: BezPath, em: f64) -> BezPath {
    let more = em / 64.0;
    let s = stroke(
        o.elements().iter().copied(),
        &Stroke::new(more),
        &Default::default(),
        2.0,
    );
    o.extend(same_way(&o, s));
    o.apply_affine(Affine::translate((more / 2.0, -more / 2.0)));
    o
}

/// 叠上去的轮廓和原来的转同一个方向，不然重叠的地方会互相抵消。
pub fn same_way(a: &BezPath, b: BezPath) -> BezPath {
    if a.area() * b.area() < 0.0 {
        b.reverse_subpaths()
    } else {
        b
    }
}

impl Face {
    fn open(e: &Entry, weight: f32) -> Option<Face> {
        let data = e.data.open()?;
        let font = FontRef::from_index((*data).as_ref(), e.index).ok()?;
        let shaper = ShaperData::new(&font);
        let location = font.axes().location([("wght", weight)]);
        let varies = font.axes().iter().any(|a| a.tag() == Tag::new(b"wght"));
        let em = f64::from(font.head().ok()?.units_per_em()).max(1.0);
        let hhea = font.hhea().ok();
        let (mut up, mut down) = hhea.as_ref().map_or((0.8 * em, 0.2 * em), |h| {
            (
                f64::from(h.ascender().to_i16()),
                -f64::from(h.descender().to_i16()),
            )
        });
        let os2 = font.os2().ok();
        let mut sink = 0.0;
        let mut strike = (0.25 * em, 0.05 * em);
        if let Some(o) = &os2 {
            let (a, d) = (o.us_win_ascent() as i16, o.us_win_descent() as i16);
            if i32::from(a) + i32::from(d) != 0 {
                (up, down) = (f64::from(a), f64::from(d));
            }
            sink = f64::from(o.s_typo_descender());
            strike = (
                f64::from(o.y_strikeout_position()),
                f64::from(o.y_strikeout_size()),
            );
        }
        if up + down <= 0.0 {
            (up, down) = (0.8 * em, 0.2 * em);
        }
        let underline = font.post().map_or((-0.1 * em, 0.05 * em), |p| {
            (
                f64::from(p.underline_position().to_i16()),
                f64::from(p.underline_thickness().to_i16()),
            )
        });
        // 排字库给字体编的号从 1 往上数，这边从另一头数，不会重。
        static NEXT: AtomicU64 = AtomicU64::new(u64::MAX);
        Some(Face {
            id: NEXT.fetch_sub(1, Ordering::Relaxed),
            index: e.index,
            em,
            up,
            down,
            sink,
            underline,
            strike,
            weight: if varies { weight } else { e.weight },
            italic: e.italic,
            location,
            shaper,
            drawn: Mutex::default(),
            data,
        })
    }

    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index((*self.data).as_ref(), self.index).ok()
    }

    pub fn has(&self, c: char) -> bool {
        self.font().is_some_and(|f| f.charmap().map(c).is_some())
    }

    /// 没有 `c` 这个带音调的字母，但拼得出来，音调也在该在的地方。
    fn places(&self, c: char) -> bool {
        specular_marks::whole([c]).is_some()
            && specular_marks::placed_by(self.id, (*self.data).as_ref(), self.index, c)
    }

    /// 要粗体而字体本身不粗，要斜体而字体本身不斜：自己加粗、弄斜。
    pub fn fake(&self, weight: i32, italic: bool) -> (bool, bool) {
        (weight as f32 > self.weight + 150.0, italic && !self.italic)
    }

    /// 把一段同方向的字排成字形，从左往右给出。
    pub fn shape(
        &self,
        text: &[char],
        rtl: bool,
        kern: bool,
        ligatures: bool,
        upright: bool,
    ) -> Vec<Shaped> {
        let Some(font) = self.font() else {
            return Vec::new();
        };
        let mut b = UnicodeBuffer::new();
        for (i, c) in text.iter().enumerate() {
            b.add(*c, i as u32);
        }
        b.guess_segment_properties();
        b.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        let off = |t: &[u8; 4]| Feature::new(Tag::new(t), 0, ..);
        let mut features = Vec::new();
        if !kern {
            features.push(off(b"kern"));
        }
        if !ligatures {
            features.extend([off(b"liga"), off(b"clig")]);
        }
        if upright {
            features.push(Feature::new(Tag::new(b"vert"), 1, ..));
        }
        let instance = ShaperInstance::from_coords(&font, self.location.coords().iter().copied());
        let shaper = self.shaper.shaper(&font).instance(Some(&instance)).build();
        let out = shaper.shape(b, ShapeOptions::new().features(&features));
        out.glyph_infos()
            .iter()
            .zip(out.glyph_positions())
            .map(|(g, p)| Shaped {
                cluster: g.cluster as usize,
                id: g.glyph_id,
                step: f64::from(p.x_advance),
                shift: (f64::from(p.x_offset), f64::from(p.y_offset)),
            })
            .collect()
    }

    /// 字形的轮廓，字体单位，y 朝下。
    pub fn outline(&self, id: u32) -> Arc<BezPath> {
        let lock = || self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = lock().get(&id) {
            return Arc::clone(p);
        }
        let mut pen = Pen(BezPath::new());
        if let Some(g) = self
            .font()
            .and_then(|f| f.outline_glyphs().get(GlyphId::new(id)))
        {
            let s = DrawSettings::unhinted(Size::unscaled(), self.location.coords());
            let _ = g.draw(s, &mut pen);
        }
        let p = Arc::new(pen.0);
        lock().insert(id, Arc::clone(&p));
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_installed_fonts() {
        let f = Faces::new(Vec::new());
        let a = f.named("Arial", 400, false).unwrap();
        assert!(a.has('a') && !a.has('字'));
        assert_eq!(a.fake(700, true), (true, true));
        let b = f.named("ARIAL", 700, true).unwrap();
        assert_eq!(b.fake(700, true), (false, false));
        assert!(f.named("没有这种字体", 400, false).is_none());
        // 直接写某一个的全名。
        assert_eq!(f.named("Arial Bold", 400, false).unwrap().weight, 700.0);
        let han = f
            .for_char(Some(&a), '字', 400, false, Han::Simplified)
            .unwrap();
        assert!(han.has('字'));
        // 上下加起来是 Windows 的行高。
        assert!((1.1..1.2).contains(&((a.up + a.down) / a.em)));
    }

    #[test]
    fn shapes_and_draws() {
        let f = Faces::new(Vec::new());
        let a = f.named("Arial", 400, false).unwrap();
        let g = a.shape(&['A', 'V'], false, false, true, false);
        assert_eq!(g.len(), 2);
        assert!(g[0].step > 0.0);
        let near = a.shape(&['A', 'V'], false, true, true, false);
        assert!(near[0].step < g[0].step, "字偶间距");
        assert!(a.outline(g[0].id).elements().len() > 5);
    }
}
