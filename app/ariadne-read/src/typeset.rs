//! 排字：选字体、断行、把一行字变成页面上的字形。

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use fontique::{Collection, CollectionOptions, FallbackKey, GenericFamily, Script};
use parley::{
    Alignment, AlignmentOptions, BreakReason, FontContext, FontFamily, FontStyle, FontWeight,
    IndentOptions, InlineBox, InlineBoxKind, LayoutContext, LineHeight, OverflowWrap,
    PositionedLayoutItem, StyleProperty,
};

use skrifa::MetadataProvider;

use crate::accents::Known;
use crate::home::home;
use crate::page::{BLACK, Glyphs, Letters, Mark, Rgba};

/// 正文默认的西文和等宽字体，前面的没装就用后面的；汉字的见 [`home`]。
pub const SANS: &str = "\"Segoe UI\", sans-serif";
pub const MONO: &str = "\"Cascadia Mono\", Consolas, monospace";

/// 一段字的样子。
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// 西文字体，CSS 写法的列表。
    pub latin: Arc<str>,
    /// 中日韩文字的字体。
    pub east: Arc<str>,
    pub size: f32,
    pub weight: f32,
    pub italic: bool,
    pub color: Rgba,
    pub back: Option<Rgba>,
    pub underline: bool,
    pub strike: bool,
    /// 上下标：基线移动多少，向下为正。
    pub shift: f32,
    pub spacing: f32,
}

impl Look {
    pub fn new(size: f32) -> Look {
        static LATIN: LazyLock<Arc<str>> = LazyLock::new(|| SANS.into());
        Look {
            latin: Arc::clone(&LATIN),
            east: home().css.into(),
            size,
            weight: 400.0,
            italic: false,
            color: BLACK,
            back: None,
            underline: false,
            strike: false,
            shift: 0.0,
            spacing: 0.0,
        }
    }

    pub fn mono(size: f32) -> Look {
        static MONO_FAMILY: LazyLock<Arc<str>> = LazyLock::new(|| MONO.into());
        Look {
            latin: Arc::clone(&MONO_FAMILY),
            ..Look::new(size)
        }
    }

    /// 先用 `name` 这个字体，里面没有的字再用原来的；空的就是不换。
    pub fn family(self, name: &str) -> Look {
        if name.is_empty() {
            return self;
        }
        let first = |rest: &str| -> Arc<str> {
            format!("\"{}\", {rest}", name.replace(['"', '\\'], "")).into()
        };
        Look {
            latin: first(&self.latin),
            east: first(&self.east),
            ..self
        }
    }

    pub fn bold(self) -> Look {
        Look {
            weight: 700.0,
            ..self
        }
    }

    pub fn color(self, color: Rgba) -> Look {
        Look { color, ..self }
    }
}

/// 一个字体名变成列表里的一项。
pub fn quoted(family: &str) -> String {
    format!("\"{}\"", family.replace(['"', '\\'], "").trim())
}

#[derive(Clone, Debug, PartialEq, Default)]
struct Ink {
    color: Rgba,
    back: Option<Rgba>,
    shift: f32,
}

/// 行里夹着的东西：图片、制表位、脚注号。
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    /// 在文字的第几个字节前。
    pub at: usize,
    pub w: f32,
    /// 高出基线多少。
    pub h: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// 排好的一行，原点在行首的基线上。
#[derive(Clone, Debug)]
pub struct Line {
    pub ascent: f32,
    pub descent: f32,
    /// 字体自带的行间空白。
    pub leading: f32,
    pub width: f32,
    pub marks: Vec<Mark>,
    /// 夹着的东西落在哪：序号和左边的位置。
    pub slots: Vec<(usize, f32)>,
    /// 这一行是文字的哪一段。
    pub range: std::ops::Range<usize>,
    /// 行里有中日韩文字。
    pub east: bool,
}

pub struct Type {
    fonts: FontContext,
    layout: LayoutContext<Ink>,
    /// 汉字现在按哪里的字形（[`home`]）。
    han: &'static str,
    /// 按名字查过的字体，和写不好的字母换成什么写（[`crate::accents`]）。
    pub(crate) known: HashMap<String, Option<Arc<Known>>>,
    pub(crate) accented: HashMap<(Arc<str>, char), &'static [&'static str]>,
}

impl Type {
    pub(crate) fn fresh() -> Type {
        Type {
            fonts: context(),
            layout: LayoutContext::new(),
            han: home().tag,
            known: HashMap::new(),
            accented: HashMap::new(),
        }
    }

    /// 界面换了语言，汉字的字形也换。
    pub(crate) fn follow(&mut self) {
        let home = home();
        if self.han != home.tag {
            self.han = home.tag;
            prefer(&mut self.fonts.collection, "Hani", home.sans);
        }
    }

    /// 这一家里最平常的那个：字体文件和它是文件里的第几个。
    pub(crate) fn plain_face(&mut self, family: &str) -> Option<(fontique::Blob<u8>, u32)> {
        let f = self.fonts.collection.family_by_name(family)?;
        let one = f.match_font(
            fontique::FontWidth::NORMAL,
            FontStyle::Normal,
            FontWeight::NORMAL,
            false,
        )?;
        Some((one.load(Some(&mut self.fonts.source_cache))?, one.index()))
    }

    /// 这一家的每一个：全名、粗细、直的还是斜的。CSS 里用 `local()` 引用。
    pub(crate) fn faces(&mut self, family: &str) -> Vec<(String, u32, &'static str)> {
        use skrifa::string::StringId;
        let Some(f) = self.fonts.collection.family_by_name(family) else {
            return Vec::new();
        };
        let all = f.fonts().iter();
        all.filter(|f| f.width() == fontique::FontWidth::NORMAL)
            .filter_map(|one| {
                let data = one.load(Some(&mut self.fonts.source_cache))?;
                let font = skrifa::FontRef::from_index(data.data(), one.index()).ok()?;
                let names = font.localized_strings(StringId::FULL_NAME);
                let style = match one.style() {
                    FontStyle::Normal => "normal",
                    _ => "italic",
                };
                let name = names.english_or_first()?.to_string();
                Some((name, one.weight().value().round() as u32, style))
            })
            .collect()
    }

    /// 这个字体有没有粗体；没装这个字体返回 `None`。
    pub fn has_bold(&mut self, family: &str) -> Option<bool> {
        let f = self.fonts.collection.family_by_name(family)?;
        Some(
            f.fonts()
                .iter()
                .any(|f| f.weight().value() >= 600.0 || f.has_weight_axis()),
        )
    }

    pub fn has_italic(&mut self, family: &str) -> Option<bool> {
        let f = self.fonts.collection.family_by_name(family)?;
        Some(
            f.fonts().iter().any(|f| {
                f.style() != FontStyle::Normal || f.has_italic_axis() || f.has_slant_axis()
            }),
        )
    }

    /// 基线以上占整个字高的多少（按 Windows 的字体尺寸）。
    pub fn rise(&mut self, family: &str) -> Option<f32> {
        use skrifa::raw::TableProvider;
        let f = self.fonts.collection.family_by_name(family)?;
        let one = f.fonts().first()?;
        let data = one.load(Some(&mut self.fonts.source_cache))?;
        let os2 = skrifa::FontRef::from_index(data.data(), one.index())
            .ok()?
            .os2()
            .ok()?;
        let (up, down) = (
            f32::from(os2.us_win_ascent()),
            f32::from(os2.us_win_descent()),
        );
        (up > 0.0).then(|| up / (up + down))
    }

    /// LibreOffice 眼里这个字体的上沿和下沿（字号的几倍），不含另外的行距。
    pub fn span(&mut self, family: &str) -> Option<(f32, f32)> {
        use skrifa::raw::TableProvider;
        let f = self.fonts.collection.family_by_name(family)?;
        let one = f.fonts().first()?;
        let data = one.load(Some(&mut self.fonts.source_cache))?;
        let font = skrifa::FontRef::from_index(data.data(), one.index()).ok()?;
        let em = f32::from(font.head().ok()?.units_per_em());
        let (hhea, os2) = (font.hhea().ok()?, font.os2().ok());
        let (mut up, mut down) = (
            f32::from(hhea.ascender().to_i16()),
            -f32::from(hhea.descender().to_i16()),
        );
        if let Some(o) = os2 {
            if up <= 0.0 && down <= 0.0 {
                (up, down) = (f32::from(o.us_win_ascent()), f32::from(o.us_win_descent()));
            }
            let (a, d) = (
                f32::from(o.s_typo_ascender()),
                -f32::from(o.s_typo_descender()),
            );
            if o.fs_selection().bits() >> 7 & 1 == 1 && a >= 0.0 && d >= 0.0 && a + d > 0.0 {
                (up, down) = (a, d);
            }
        }
        (up + down > 0.0).then_some((up / em, down / em))
    }

    /// 中日韩字体在 Word 里一行有多高（字号的几倍）。西文字体、没装的字体返回 `None`。
    pub fn word_line(&mut self, family: &str) -> Option<f32> {
        word_line(&mut self.fonts, family)
    }
}

/// 见 [`Type::word_line`]。
fn word_line(fonts: &mut FontContext, family: &str) -> Option<f32> {
    use skrifa::raw::TableProvider;
    let f = fonts.collection.family_by_name(family)?;
    let one = f.fonts().first()?;
    let data = one.load(Some(&mut fonts.source_cache))?;
    let font = skrifa::FontRef::from_index(data.data(), one.index()).ok()?;
    let os2 = font.os2().ok()?;
    // 支持的代码页：日文、简体、韩文、繁体、朝鲜文组合式。
    if os2.ul_code_page_range_1()? >> 17 & 0b1_1111 == 0 {
        return None;
    }
    let em = f32::from(font.head().ok()?.units_per_em());
    Some(1.3 * (f32::from(os2.us_win_ascent()) + f32::from(os2.us_win_descent())) / em)
}

/// 排字机，文档合用一台。
pub fn setter() -> MutexGuard<'static, Type> {
    static TYPE: LazyLock<Mutex<Type>> = LazyLock::new(|| Mutex::new(Type::fresh()));
    // 排坏了一份文档不影响下一份：字体表没有写坏的可能。
    let mut t = TYPE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    t.follow();
    t
}

/// 一种文字没有指定的字体时用哪些。
fn prefer(c: &mut Collection, script: &str, names: &[&str]) {
    let v: Vec<_> = names.iter().filter_map(|n| c.family_id(n)).collect();
    if let Ok(s) = script.parse::<Script>()
        && !v.is_empty()
    {
        c.set_fallbacks(FallbackKey::new(s, None), v.into_iter());
    }
}

fn context() -> FontContext {
    let mut c = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    // 不指定的话，系统按 Windows 的语言挑汉字字体，不管界面和文档。
    for (script, names) in [
        ("Hani", home().sans),
        ("Hira", &["Yu Gothic", "Meiryo", "MS Gothic"][..]),
        ("Kana", &["Yu Gothic", "Meiryo", "MS Gothic"]),
        ("Hang", &["Malgun Gothic"]),
    ] {
        prefer(&mut c, script, names);
    }
    let sans: Vec<_> = ["Segoe UI", "Arial"]
        .iter()
        .filter_map(|n| c.family_id(n))
        .collect();
    c.set_generic_families(GenericFamily::SansSerif, sans.into_iter());
    FontContext {
        collection: c,
        source_cache: fontique::SourceCache::default(),
    }
}

/// 电脑上装了的字体，给人挑的：认得出汉字的在前，各自按名字排。
pub fn families() -> Vec<(String, bool)> {
    // 每个字体文件都要打开看一眼，得好几秒。不能占着排字机，这期间打开的文档要用它。
    let mut fonts = context();
    let names: Vec<String> = fonts
        .collection
        .family_names()
        .filter(|n| !n.starts_with(['@', '.']))
        .map(str::to_owned)
        .collect();
    let mut all: Vec<(String, bool)> = Vec::new();
    for n in names {
        let east = word_line(&mut fonts, &n).is_some();
        all.push((n, east));
    }
    all.sort_by_key(|(n, east)| (!east, n.to_lowercase()));
    all.dedup_by(|a, b| a.0 == b.0);
    all
}

/// 中日韩文字和它们的标点。
pub fn is_east(c: char) -> bool {
    matches!(u32::from(c),
        0x1100..=0x11FF | 0x2E80..=0x2FFF | 0x3000..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF
        | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x1F200..=0x1F2FF | 0x20000..=0x3FFFF)
}

/// 中西文共用的标点，跟着旁边的字走。
pub fn shared(c: char) -> bool {
    matches!(c, '“' | '”' | '‘' | '’' | '…' | '—' | '·' | '‖' | '※' | '①'..='⓿' | '■'..='◿' | '★' | '☆' | '→' | '←' | '↑' | '↓' | '×' | '÷' | '°' | '±' | '§')
}

/// 把 `range` 按中西文切开，每段说明是不是中日韩文字。
fn scripts(text: &str, range: std::ops::Range<usize>) -> Vec<(std::ops::Range<usize>, bool)> {
    let mut out: Vec<(std::ops::Range<usize>, bool)> = Vec::new();
    let s = &text[range.clone()];
    if s.is_ascii() {
        return vec![(range, false)];
    }
    let mut last = text[..range.start].chars().next_back().is_some_and(is_east);
    for (i, c) in s.char_indices() {
        let at = range.start + i;
        let east = if is_east(c) {
            true
        } else if shared(c) {
            last || text[at + c.len_utf8()..]
                .chars()
                .find(|c| !shared(*c))
                .is_some_and(is_east)
        } else if c == ' ' {
            last
        } else {
            false
        };
        last = east;
        match out.last_mut() {
            Some((r, e)) if *e == east => r.end = at + c.len_utf8(),
            _ => out.push((at..at + c.len_utf8(), east)),
        }
    }
    out
}

/// 一行能用的位置：左边让开多少、有多宽。
pub type Room<'a> = &'a dyn Fn(f32, f32) -> (f32, f32);

pub struct Setting<'a> {
    /// 宽度；没有就不换行。
    pub width: Option<f32>,
    /// 第一行缩进，负数是悬挂。
    pub first: f32,
    pub align: Align,
    /// 旁边有图时，按行的位置（顶边、高度）给宽度。
    pub room: Option<Room<'a>>,
    /// 留下每行写的是什么、每个字在哪（[`Mark::Text`]）。
    pub letters: bool,
}

impl Default for Setting<'_> {
    fn default() -> Self {
        Setting {
            width: None,
            first: 0.0,
            align: Align::Left,
            room: None,
            letters: false,
        }
    }
}

impl Type {
    /// 把 `text` 排成若干行。`spans` 依次盖住全文，空段落由调用者处理。
    pub fn lines(
        &mut self,
        text: &str,
        spans: &[(std::ops::Range<usize>, Look)],
        slots: &[Slot],
        set: &Setting,
    ) -> Vec<Line> {
        let base = spans
            .first()
            .map_or_else(|| Look::new(10.0), |s| s.1.clone());
        let weak: Vec<_> = spans
            .iter()
            .flat_map(|(r, l)| {
                let found = self.weak(text, r.clone(), &l.latin);
                found.into_iter().map(move |(r, kin)| (r, kin, l))
            })
            .collect();
        let mut b = self
            .layout
            .ranged_builder(&mut self.fonts, text, 1.0, false);
        let han = home().css;
        let families = |l: &Look, east: bool| {
            let list = if east {
                format!("{}, {}, {han}", l.east, l.latin)
            } else {
                format!("{}, {}, {han}", l.latin, l.east)
            };
            StyleProperty::FontFamily(FontFamily::Source(Cow::Owned(list)))
        };
        b.push_default(families(&base, false));
        b.push_default(StyleProperty::FontSize(base.size));
        b.push_default(StyleProperty::LineHeight(LineHeight::MetricsRelative(1.0)));
        b.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        for (r, l) in spans {
            if r.is_empty() {
                continue;
            }
            for (part, east) in scripts(text, r.clone()) {
                b.push(families(l, east), part);
            }
            b.push(
                StyleProperty::FontSize(l.size.clamp(0.5, 2000.0)),
                r.clone(),
            );
            b.push(
                StyleProperty::FontWeight(FontWeight::new(l.weight)),
                r.clone(),
            );
            if l.italic {
                b.push(StyleProperty::FontStyle(FontStyle::Italic), r.clone());
            }
            if l.spacing != 0.0 {
                b.push(StyleProperty::LetterSpacing(l.spacing), r.clone());
            }
            b.push(StyleProperty::Underline(l.underline), r.clone());
            b.push(StyleProperty::Strikethrough(l.strike), r.clone());
            let ink = Ink {
                color: l.color,
                back: l.back,
                shift: l.shift,
            };
            b.push(StyleProperty::Brush(ink), r.clone());
        }
        // 写不好的字母先试样子相近的字体，不要直接跳到汉字的字体去。
        for (r, kin, l) in weak {
            let kin = kin.join("\", \"");
            let list = format!("{}, \"{kin}\", {}, {han}", l.latin, l.east);
            b.push(
                StyleProperty::FontFamily(FontFamily::Source(Cow::Owned(list))),
                r,
            );
        }
        for (i, s) in slots.iter().enumerate() {
            b.push_inline_box(InlineBox {
                id: i as u64,
                kind: InlineBoxKind::InFlow,
                index: s.at.min(text.len()),
                width: s.w,
                height: s.h.max(0.0),
            });
        }
        let mut layout = b.build(text);
        if set.first != 0.0 {
            layout.set_text_indent(set.first, IndentOptions::default());
        }
        let mut offsets = Vec::new();
        match (set.room, set.width) {
            (Some(room), Some(width)) => {
                let mut lines = layout.break_lines();
                lines.state_mut().set_layout_max_advance(width);
                let guess = base.size * 1.4;
                loop {
                    let y = lines.committed_y() as f32;
                    let (x, w) = room(y, guess);
                    let s = lines.state_mut();
                    s.set_line_max_advance(w.max(1.0));
                    offsets.push(x);
                    if lines.break_next().is_none() {
                        break;
                    }
                }
                lines.finish();
            }
            (_, width) => layout.break_all_lines(width),
        }
        let align = match set.align {
            Align::Left => Alignment::Left,
            Align::Center => Alignment::Center,
            Align::Right => Alignment::Right,
            Align::Justify => Alignment::Justify,
        };
        // 从右往左的段落，“左对齐”指从右边开始。
        let align = if layout.is_rtl() && set.align == Align::Left {
            Alignment::Start
        } else {
            align
        };
        layout.align(align, AlignmentOptions::default());
        layout
            .lines()
            .enumerate()
            .map(|(i, line)| {
                let dx = offsets.get(i).copied().unwrap_or(0.0);
                let mut l = take(&line);
                if set.letters {
                    l.marks.push(Mark::Text(letters(&line, text)));
                }
                if dx != 0.0 {
                    l.marks.iter_mut().for_each(|m| m.shift(dx, 0.0));
                    l.slots.iter_mut().for_each(|s| s.1 += dx);
                }
                l.east = text
                    .get(l.range.clone())
                    .is_some_and(|t| t.chars().any(is_east));
                l
            })
            .collect()
    }

    /// 一行不换行的字，和它的宽度。
    pub fn plain(&mut self, text: &str, look: &Look) -> Line {
        let spans = [(0..text.len(), look.clone())];
        self.lines(text, &spans, &[], &Setting::default())
            .into_iter()
            .next()
            .unwrap_or_else(|| Line {
                ascent: look.size,
                descent: look.size * 0.25,
                leading: 0.0,
                width: 0.0,
                marks: Vec::new(),
                slots: Vec::new(),
                range: 0..0,
                east: false,
            })
    }
}

/// 一行里每个字在哪，原点和 [`take`] 的一样。
fn letters(line: &parley::Line<'_, Ink>, text: &str) -> Letters {
    // 一簇一簇从左到右量，再按文字的顺序排。
    let mut all = Vec::new();
    let mut last = None;
    for item in line.items() {
        let PositionedLayoutItem::GlyphRun(g) = item else {
            continue;
        };
        // 一段里有几种样子的，会来几次，头一次是最左边的。
        let run = g.run();
        if last.replace(run.index()) == Some(run.index()) {
            continue;
        }
        let mut x = g.offset();
        for c in run.visual_clusters() {
            let end = x + c.advance();
            all.push((c.text_range(), x, end, c.is_rtl()));
            x = end;
        }
    }
    let rtl = all.iter().filter(|c| c.3).count() * 2 > all.len();
    all.sort_by_key(|c| c.0.start);
    let m = line.metrics();
    Letters {
        chars: all
            .into_iter()
            .flat_map(|(r, a, b, _)| {
                let s = text.get(r).unwrap_or_default();
                s.chars().map(move |c| (c, a, b))
            })
            .filter(|c| !c.0.is_control())
            .collect(),
        top: -m.ascent,
        bottom: m.descent,
        wraps: matches!(
            line.break_reason(),
            BreakReason::Regular | BreakReason::Emergency
        ),
        rtl,
    }
}

fn take(line: &parley::Line<'_, Ink>) -> Line {
    let m = line.metrics();
    let mut marks = Vec::new();
    let mut backs = Vec::new();
    let mut slots = Vec::new();
    for item in line.items() {
        match item {
            PositionedLayoutItem::GlyphRun(g) => {
                let run = g.run();
                let ink = &g.style().brush;
                let rm = run.metrics();
                let dy = ink.shift - m.baseline;
                let base = g.baseline() + dy;
                let bar = |offset: f32, thick: f32| Mark::Rect {
                    x: g.offset(),
                    y: base - offset - thick / 2.0,
                    w: g.advance(),
                    h: thick,
                    color: ink.color,
                };
                if let Some(back) = ink.back {
                    backs.push(Mark::Rect {
                        x: g.offset(),
                        y: base - rm.ascent,
                        w: g.advance(),
                        h: rm.ascent + rm.descent,
                        color: back,
                    });
                }
                if g.style().underline.is_some() {
                    marks.push(bar(rm.underline_offset, rm.underline_size.max(0.5)));
                }
                if g.style().strikethrough.is_some() {
                    marks.push(bar(rm.strikethrough_offset, rm.strikethrough_size.max(0.5)));
                }
                let at: Vec<_> = g
                    .positioned_glyphs()
                    .map(|p| (p.id, p.x, p.y + dy))
                    .collect();
                if !at.is_empty() && ink.color[3] > 0 {
                    let syn = run.synthesis();
                    marks.push(Mark::Glyphs(Glyphs {
                        font: run.font().clone(),
                        size: run.font_size(),
                        coords: run.normalized_coords().into(),
                        color: ink.color,
                        skew: syn.skew().unwrap_or(0.0),
                        bold: syn.embolden(),
                        at,
                    }));
                }
            }
            PositionedLayoutItem::InlineBox(b) => slots.push((b.id as usize, b.x)),
        }
    }
    backs.append(&mut marks);
    Line {
        ascent: m.ascent,
        descent: m.descent,
        leading: m.leading.max(0.0),
        width: m.advance - m.trailing_whitespace,
        marks: backs,
        slots,
        range: line.text_range(),
        east: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rare_characters_have_fonts() {
        let mut set = setter();
        let have = |t: &mut Type, n| t.fonts.collection.family_by_name(n).is_some();
        if !have(&mut set, "SimSun-ExtB") || !have(&mut set, "Yu Gothic") {
            return;
        }
        for look in [Look::new(10.0), Look::mono(10.0)] {
            let l = set.plain("𠮷野家 𡈽 𪚥 ㍿ A㍿ 𝒜 ✓", &look);
            let glyphs = l.marks.iter().filter_map(|m| match m {
                Mark::Glyphs(g) => Some(g),
                _ => None,
            });
            for g in glyphs {
                assert!(g.at.iter().all(|a| a.0 != 0), "{g:?}");
            }
        }
    }

    #[test]
    fn complex_scripts_keep_their_line_ends() {
        let mut set = setter();
        let look = Look::new(10.0);
        for s in [
            "ไทยภาษา\nabc\nไทย\nไทย",
            "ລາວ\nລາວ",
            "ខ្មែរ\nខ្មែរ",
            "မြန်မာ\nမြန်မာ",
            "क\nक",
        ] {
            let all = set.lines(s, &[(0..s.len(), look.clone())], &[], &Setting::default());
            assert_eq!(all.len(), s.lines().count(), "{s:?}");
        }
    }

    #[test]
    fn splits_scripts() {
        let s = "他说“Hello”，再见—";
        let parts: Vec<_> = scripts(s, 0..s.len())
            .into_iter()
            .map(|(r, e)| (&s[r], e))
            .collect();
        assert_eq!(
            parts,
            [("他说“", true), ("Hello", false), ("”，再见—", true)]
        );
        assert_eq!(scripts("abc", 0..3), [(0..3, false)]);
    }

    /// Georgia 没有“ế”“ǎ”，只有零件：要换字体写整个的，不能拼成“ê´”。
    #[test]
    fn accents_stay_on_their_letters() {
        let look = Look {
            latin: "Georgia".into(),
            ..Look::new(12.0)
        };
        let mut set = setter();
        let mut draw = |s: &str| -> Vec<(u64, u32, i32)> {
            let l = set.plain(s, &look);
            let glyphs = l.marks.iter().filter_map(|m| match m {
                Mark::Glyphs(g) => Some(g),
                _ => None,
            });
            glyphs
                .flat_map(|g| {
                    let font = g.font.data.id();
                    g.at.iter()
                        .map(move |a| (font, a.0, (a.1 * 100.0).round() as i32))
                })
                .collect()
        };
        for (whole, apart) in [
            ("Tiếng Việt", "Tie\u{302}\u{301}ng Vie\u{323}\u{302}t"),
            ("Nǐ hǎo", "Ni\u{30c} ha\u{30c}o"),
        ] {
            let g = draw(whole);
            assert_eq!(g.len(), whole.chars().count(), "{g:?}");
            assert!(g.iter().any(|a| a.0 != g[0].0), "换了字体");
            assert_eq!(draw(apart), g);
        }
    }

    /// 汉字要由有这个字的字体来画，不能是方块（字形 0）。
    #[test]
    fn han_has_glyphs() {
        let l = setter().plain("汉字 abc かな 한국어", &Look::new(12.0));
        let mut n = 0;
        for m in &l.marks {
            if let Mark::Glyphs(g) = m {
                assert!(g.at.iter().all(|p| p.0 != 0), "{g:?}");
                n += g.at.len();
            }
        }
        assert_eq!(n, "汉字 abc かな 한국어".chars().count());
        assert!(l.width > 60.0);
    }

    #[test]
    fn wraps_and_indents() {
        let text = "一二三四五六七八九十".repeat(4);
        let look = Look::new(10.0);
        let set = Setting {
            width: Some(100.0),
            first: 20.0,
            ..Setting::default()
        };
        let lines = setter().lines(&text, &[(0..text.len(), look)], &[], &set);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0].range.len(), 8 * 3);
        assert_eq!(lines[1].range.len(), 10 * 3);
    }
}
