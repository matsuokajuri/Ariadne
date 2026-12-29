//! OFD 里的一种字体：文件里带着的，或者照名字在这台电脑上找的。

use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{GlyphId, MetadataProvider};
use specular_drawpage::kurbo::BezPath;
use specular_font::{Face, Limits, PathEl};
use specular_pdf::FontData;

use super::super::pdf::{Glyph, Letters};
use crate::substitute;

/// 轮廓按一千分之一个字算。
const UNIT: f64 = 1000.0;

pub struct Font {
    own: Option<Arc<Face>>,
    name: String,
    family: String,
    pub bold: bool,
    pub italic: bool,
    /// 电脑上的，先用前面的，没有这个字再看后面的。
    others: OnceCell<Vec<(FontData, u32, bool)>>,
    known: HashMap<(Option<u16>, Box<str>), Rc<Letter>>,
    pub letters: Letters,
}

/// 写在页面上的一个字。
pub struct Letter {
    /// 用第几份字体、编号多少。
    pub set: usize,
    pub code: u8,
    /// 占多宽，按一个字高算。
    pub width: f64,
    /// 要粗体，可是找到的不粗。
    pub thin: bool,
    /// 要斜体，可是找到的不斜。
    pub upright: bool,
    /// 轮廓，一千分之一个字的坐标。
    pub path: BezPath,
}

impl Font {
    pub fn new(file: Option<Vec<u8>>, name: &str, family: &str, bold: bool, italic: bool) -> Font {
        let own = file.and_then(|b| specular_font::open(&b, Limits::default()).ok());
        Font {
            own: own.and_then(|f| f.faces.into_iter().next()),
            name: name.to_owned(),
            family: family.to_owned(),
            bold,
            italic,
            others: OnceCell::new(),
            known: HashMap::new(),
            letters: Letters::default(),
        }
    }

    pub fn embedded(&self) -> bool {
        self.own.is_some()
    }

    fn others(&self) -> &[(FontData, u32, bool)] {
        let find = || substitute::named(&self.name, &self.family, self.bold);
        self.others.get_or_init(find)
    }

    /// `gid`：文件说明了用自己带的字体里的第几个字形。`text` 是它代表的文字，可以是空的。
    pub fn letter(&mut self, gid: Option<u16>, text: &str) -> Rc<Letter> {
        let key = (gid, text.into());
        if let Some(l) = self.known.get(&key) {
            return Rc::clone(l);
        }
        let l = Rc::new(self.make(gid, text));
        self.known.insert(key, Rc::clone(&l));
        l
    }

    fn make(&mut self, gid: Option<u16>, text: &str) -> Letter {
        let c = text.chars().next();
        let own = self.own.as_ref().and_then(|f| {
            let id = gid.filter(|g| *g < f.glyph_count).or_else(|| {
                let c = c?;
                // 符号字体的字编在另一处。
                let low = u32::from(c);
                let sign = (low < 0x100)
                    .then(|| char::from_u32(0xF000 + low))
                    .flatten();
                f.glyph_index(c).or_else(|| f.glyph_index(sign?))
            })?;
            Some((u64::from(id), own_glyph(f, id)))
        });
        let given = own.is_some();
        let other = || c.and_then(|c| self.borrowed(c));
        let (id, glyph, heavy) = match own.map(|(id, g)| (id, g, true)).or_else(other) {
            Some(found) => found,
            None => {
                // 哪儿都没有的字，留出地方。
                let wide = c.is_some_and(|c| u32::from(c) > 0x2E80);
                let width = if wide { UNIT } else { UNIT / 2.0 };
                let path = BezPath::new();
                (u64::MAX, Glyph { path, width }, true)
            }
        };
        let (path, width) = (glyph.path.clone(), glyph.width / UNIT);
        let (set, code) = self.letters.code(id, text, || glyph);
        Letter {
            set,
            code,
            width,
            thin: self.bold && !heavy,
            upright: self.italic && !given,
            path,
        }
    }

    /// 电脑上的字体里的 `c`。编号的高 32 位是第几种字体，从 1 数起。
    fn borrowed(&self, c: char) -> Option<(u64, Glyph, bool)> {
        self.others()
            .iter()
            .zip(1u64..)
            .find_map(|((data, i, heavy), n)| {
                let font = skrifa::FontRef::from_index((**data).as_ref(), *i).ok()?;
                let id = font.charmap().map(c).filter(|g| g.to_u32() != 0)?;
                let mut pen = Pen(BezPath::new());
                let at = LocationRef::default();
                let size = Size::new(UNIT as f32);
                if let Some(o) = font.outline_glyphs().get(id) {
                    o.draw(DrawSettings::unhinted(size, at), &mut pen).ok()?;
                }
                let width = font.glyph_metrics(size, at).advance_width(id);
                let glyph = Glyph {
                    path: pen.0,
                    width: width.map_or(UNIT, f64::from),
                };
                Some((n << 32 | u64::from(GlyphId::to_u32(id)), glyph, *heavy))
            })
    }
}

fn own_glyph(f: &Face, id: u16) -> Glyph {
    let k = UNIT / f64::from(f.metrics.units_per_em.max(1));
    let at = |x: f32, y: f32| (f64::from(x) * k, f64::from(y) * k);
    let mut path = BezPath::new();
    for e in f.outline(id).unwrap_or_default().path {
        // 第一笔没有起点的，算从原点起。
        if path.is_empty() && !matches!(e, PathEl::MoveTo(..)) {
            path.move_to((0.0, 0.0));
        }
        match e {
            PathEl::MoveTo(x, y) => path.move_to(at(x, y)),
            PathEl::LineTo(x, y) => path.line_to(at(x, y)),
            PathEl::QuadTo(a, b, x, y) => path.quad_to(at(a, b), at(x, y)),
            PathEl::CubicTo(a, b, c, d, x, y) => path.curve_to(at(a, b), at(c, d), at(x, y)),
            PathEl::Close => path.close_path(),
        }
    }
    Glyph {
        path,
        width: f.advance(id).map_or(UNIT, |w| f64::from(w) * k),
    }
}

struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let at = |x: f32, y: f32| (f64::from(x), f64::from(y));
        self.0.quad_to(at(a, b), at(x, y));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let at = |x: f32, y: f32| (f64::from(x), f64::from(y));
        self.0.curve_to(at(a, b), at(c, d), at(x, y));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}
