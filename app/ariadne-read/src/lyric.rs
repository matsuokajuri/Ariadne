//! 一句歌词的样子：排成一行或几行，一个词一块，各有各的轮廓和位置，好让它们各动各的。
//!
//! 怎么分块、注音放在哪，照搬自作者的另一个项目 Lyriplume（MIT 许可证）。

mod raster;

use std::ops::Range;
use std::sync::{LazyLock, Mutex};

use specular_drawpage::kurbo::{Affine, BezPath, Circle, Rect, Shape, Stroke, stroke};

pub use raster::Picture;

use crate::page::{Mark, outlines};
use crate::typeset::{Align, Line, Look, Setting, Slot, Type};

/// 注音多大：正文字号的几倍，至少多少。
const RUBY: f64 = 0.42;
const LEAST_RUBY: f64 = 8.0;
/// 注音离字多远：字号的几倍。
const RUBY_GAP: f64 = 0.2;
/// 注音的描边细一些。
const RUBY_STROKE: f64 = 0.65;

pub struct Ask<'a> {
    pub text: &'a str,
    /// 空的就用默认的字体。
    pub family: &'a str,
    pub size: f64,
    pub weight: f32,
    /// 多宽就折行；没有就排成一行。
    pub width: Option<f64>,
    pub middle: bool,
    /// 各自动的几段，依次盖住全文。
    pub pieces: &'a [Range<usize>],
    pub words: &'a [Range<usize>],
    /// 哪几个字节上面注着什么音。
    pub ruby: &'a [(Range<usize>, String)],
}

/// 一个词在一行里的那部分：第几个词，左右两边，是这个词从几分之几到几分之几。
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub word: usize,
    pub left: f64,
    pub right: f64,
    pub share: (f64, f64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub left: f64,
    pub right: f64,
    pub base: f64,
    /// 从右往左写。
    pub rtl: bool,
    pub parts: Vec<Part>,
}

/// 一块：一个词，或者它在一行里的那部分。
#[derive(Clone, Debug)]
pub struct Piece {
    /// 是 [`Ask::pieces`] 里的第几段。
    pub of: usize,
    pub row: usize,
    /// 轮廓；注音另放，描边时细一些。
    letters: BezPath,
    ruby: BezPath,
    /// 笔画占的框，连注音。
    pub bounds: Rect,
    /// 正文的正中，胀大时不动的那一点。
    pub middle: (f64, f64),
}

impl Piece {
    /// 一个圆点，圆心在原点：间奏时用。
    pub fn dot(radius: f64) -> Piece {
        let letters = Circle::new((0.0, 0.0), radius).to_path(0.01);
        Piece {
            of: 0,
            row: 0,
            bounds: letters.bounding_box(),
            letters,
            ruby: BezPath::new(),
            middle: (0.0, 0.0),
        }
    }
}

/// 排好的一句，原点在左上角。
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub rows: Vec<Row>,
    pub pieces: Vec<Piece>,
    /// 最宽的一行。
    pub width: f64,
    pub height: f64,
}

/// 排歌词的自己一台：文档在后台排着的时候，正在唱的不能等它。
static SETTER: LazyLock<Mutex<Type>> = LazyLock::new(|| Mutex::new(Type::fresh()));

/// 先把字体表备好，第一句排得快。
pub fn warm() {
    lay(&Ask {
        text: "♪",
        family: "",
        size: 16.0,
        weight: 600.0,
        width: None,
        middle: false,
        pieces: &[],
        words: &[],
        ruby: &[],
    });
}

pub fn lay(ask: &Ask) -> Laid {
    if ask.text.trim().is_empty() {
        return Laid::default();
    }
    // 排坏了一句不影响下一句。
    let mut set = SETTER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set.follow();
    let look = |size: f64| Look {
        weight: ask.weight,
        ..Look::new(size as f32).family(ask.family)
    };
    let small = (ask.size * RUBY).max(LEAST_RUBY);
    let ruby: Vec<(Range<usize>, Line)> = ask
        .ruby
        .iter()
        .filter(|(r, over)| !over.is_empty() && ask.text.get(r.clone()).is_some())
        .map(|(r, over)| (r.clone(), set.plain(over, &look(small))))
        .collect();
    // 注音比字宽，字的两边让开一些。
    let mut slots = Vec::new();
    for (r, over) in &ruby {
        let own = set.plain(&ask.text[r.clone()], &look(ask.size)).width;
        if over.width > own {
            let w = (over.width - own) / 2.0;
            slots.extend([r.start, r.end].map(|at| Slot { at, w, h: 0.0 }));
        }
    }
    let whole = 0..ask.text.len();
    let pieces = if ask.pieces.is_empty() {
        std::slice::from_ref(&whole)
    } else {
        ask.pieces
    };
    // 每段一种“颜色”，排好以后认得出哪个字形是哪段的；颜色不同不影响字和字的间距。
    let spans: Vec<(Range<usize>, Look)> = pieces
        .iter()
        .enumerate()
        .map(|(i, r)| (r.clone(), look(ask.size).color(mark(i))))
        .collect();
    let setting = Setting {
        width: ask.width.map(|w| w as f32),
        align: if ask.middle {
            Align::Center
        } else {
            Align::Left
        },
        letters: true,
        ..Setting::default()
    };
    let lines = set.lines(ask.text, &spans, &slots, &setting);
    let space = ruby_space(&mut set, &ruby, &lines, &look, small, ask.size);
    drop(set);

    let mut laid = Laid::default();
    for (row, line) in lines.iter().enumerate() {
        let base = laid.height + space + f64::from(line.ascent);
        let extents = extents(ask.text, line);
        let mut found: Vec<Option<(BezPath, BezPath)>> = vec![None; pieces.len()];
        for m in &line.marks {
            let Mark::Glyphs(g) = m else { continue };
            let Some(own) = found.get_mut(which(g.color)) else {
                continue;
            };
            let (letters, _) = own.get_or_insert_default();
            for o in outlines(g) {
                push(
                    letters,
                    o,
                    (0.0, base),
                    g.bold.then(|| f64::from(g.size) / 28.0),
                );
            }
        }
        for (r, over) in &ruby {
            // 注音跟着它下面的头一个字。
            let Some((left, right)) = span(&extents, r).filter(|_| line.range.contains(&r.start))
            else {
                continue;
            };
            let piece = pieces.iter().position(|p| p.contains(&r.start));
            let Some(own) = piece.and_then(|p| found.get_mut(p)) else {
                continue;
            };
            let (_, above) = own.get_or_insert_default();
            let x = (left + right - f64::from(over.width)) / 2.0;
            let y = laid.height + f64::from(over.ascent);
            for m in &over.marks {
                let Mark::Glyphs(g) = m else { continue };
                for o in outlines(g) {
                    push(above, o, (x, y), g.bold.then(|| f64::from(g.size) / 28.0));
                }
            }
        }
        for (of, own) in found.into_iter().enumerate() {
            let Some((letters, above)) = own else {
                continue;
            };
            let text = letters.bounding_box();
            if letters.elements().is_empty() && above.elements().is_empty() {
                continue;
            }
            let bounds = match (letters.elements().is_empty(), above.elements().is_empty()) {
                (true, _) => above.bounding_box(),
                (_, true) => text,
                _ => text.union(above.bounding_box()),
            };
            let c = if letters.elements().is_empty() {
                bounds.center()
            } else {
                text.center()
            };
            laid.pieces.push(Piece {
                of,
                row,
                letters,
                ruby: above,
                bounds,
                middle: (c.x, c.y),
            });
        }
        let edge = |pick: fn(f64, f64) -> f64, from: f64, of: fn(&Extent) -> f64| {
            extents.iter().map(of).fold(from, pick)
        };
        let (left, right) = (
            edge(f64::min, f64::INFINITY, |e| e.1),
            edge(f64::max, f64::NEG_INFINITY, |e| e.2),
        );
        let (left, right) = if left < right {
            (left, right)
        } else {
            (0.0, 0.0)
        };
        laid.width = laid.width.max(f64::from(line.width));
        laid.rows.push(Row {
            left,
            right,
            base,
            rtl: line
                .marks
                .iter()
                .any(|m| matches!(m, Mark::Text(t) if t.rtl)),
            parts: parts(ask.text, ask.words, &extents),
        });
        laid.height += space + f64::from(line.ascent + line.descent);
    }
    laid.share_words(ask.words.len());
    laid
}

/// 一个字的位置：第几个字节，左右两边。
type Extent = (usize, f64, f64);

fn extents(text: &str, line: &Line) -> Vec<Extent> {
    let own = text.get(line.range.clone()).unwrap_or_default();
    let places = own.char_indices().filter(|c| !c.1.is_control());
    let places = places.map(|(i, _)| line.range.start + i);
    let letters = line.marks.iter().find_map(|m| match m {
        Mark::Text(t) => Some(&t.chars[..]),
        _ => None,
    });
    let sides = letters.unwrap_or_default().iter();
    places
        .zip(sides)
        .map(|(i, c)| (i, f64::from(c.1), f64::from(c.2)))
        .collect()
}

fn span(all: &[Extent], r: &Range<usize>) -> Option<(f64, f64)> {
    let own = all.iter().filter(|e| r.contains(&e.0));
    own.fold(None, |s: Option<(f64, f64)>, e| {
        let (a, b) = s.unwrap_or((f64::INFINITY, f64::NEG_INFINITY));
        Some((a.min(e.1), b.max(e.2)))
    })
}

/// 每个词在这一行里的部分；宽度先记在 `share` 里，[`Laid::share_words`] 再换成几分之几。
fn parts(text: &str, words: &[Range<usize>], extents: &[Extent]) -> Vec<Part> {
    let mut all = Vec::new();
    for (word, r) in words.iter().enumerate() {
        let r = r.start.min(text.len())..r.end.min(text.len());
        if let Some((left, right)) = span(extents, &r) {
            all.push(Part {
                word,
                left,
                right,
                share: (0.0, 1.0),
            });
        }
    }
    all
}

impl Laid {
    /// 一个词折成了几行：按宽度分时间。
    fn share_words(&mut self, count: usize) {
        for word in 0..count {
            let wide = |p: &Part| (p.right - p.left).max(0.0);
            let own = || self.rows.iter().flat_map(|r| &r.parts);
            let mine: Vec<f64> = own().filter(|p| p.word == word).map(wide).collect();
            let all: f64 = mine.iter().sum();
            if mine.len() < 2 || all <= 0.0 {
                continue;
            }
            let mut gone = 0.0;
            for p in self.rows.iter_mut().flat_map(|r| &mut r.parts) {
                if p.word == word {
                    let next = gone + wide(p) / all;
                    p.share = (gone, next);
                    gone = next;
                }
            }
        }
    }
}

/// 字在注音下面多远。行高里含着字体自己的空白，有的有半个字高，所以按笔画量；
/// 不会比两行字叠起来还远，那时行高连字体要的行距也算上，上下各一半。
fn ruby_space(
    set: &mut Type,
    ruby: &[(Range<usize>, Line)],
    lines: &[Line],
    look: &dyn Fn(f64) -> Look,
    small: f64,
    size: f64,
) -> f64 {
    let most = |f: &dyn Fn(&Line) -> f32| {
        let all = ruby.iter().map(|(_, l)| f64::from(f(l)));
        all.reduce(f64::max)
    };
    let high = |l: &Line| l.ascent + l.descent + l.leading;
    let base = |l: &Line| l.ascent + l.leading / 2.0;
    let (Some(height), Some(over)) = (most(&high), most(&base)) else {
        return 0.0;
    };
    let mut ink = |text: &str, size: f64| {
        let line = set.plain(text, &look(size));
        let mut all = BezPath::new();
        for m in &line.marks {
            if let Mark::Glyphs(g) = m {
                outlines(g).into_iter().for_each(|o| all.extend(o));
            }
        }
        all.bounding_box()
    };
    let least = |f: &dyn Fn(&Line) -> f32| {
        let all = lines.iter().map(|l| f64::from(f(l)));
        all.fold(f64::INFINITY, f64::min)
    };
    let bottom = over + ink("あ", small).y1;
    let top = least(&base) + ink("国", size).y0;
    let space = (height + (size * 0.035).max(1.0)).min(bottom + size * RUBY_GAP - top);
    // 换成从我们的行高算起，那里没有行距。
    let own = most(&|l| l.ascent).unwrap_or(over);
    space + (least(&base) - least(&|l| l.ascent)) - (over - own)
}

/// 第 `i` 段的记号，不透明的才会画出来。
fn mark(i: usize) -> [u8; 4] {
    let [a, b, c, _] = (i as u32).to_le_bytes();
    [a, b, c, 255]
}

fn which([a, b, c, _]: [u8; 4]) -> usize {
    u32::from_le_bytes([a, b, c, 0]) as usize
}

/// `thick`：字体没有粗体，把笔画描粗这么多。
fn push(all: &mut BezPath, mut o: BezPath, at: (f64, f64), thick: Option<f64>) {
    if let Some(w) = thick {
        let edge = pen(&o, w, true);
        o.extend(crate::ass::faces::same_way(&o, edge));
    }
    o.apply_affine(Affine::translate(at));
    all.extend(o);
}

/// 沿着轮廓描一圈。
fn pen(o: &BezPath, width: f64, round: bool) -> BezPath {
    let how = match round {
        true => Stroke::new(width),
        // 和 WPF 的笔一样：尖角是尖的。
        false => Stroke::new(width)
            .with_join(specular_drawpage::kurbo::Join::Miter)
            .with_miter_limit(10.0)
            .with_caps(specular_drawpage::kurbo::Cap::Butt),
    };
    stroke(
        o.elements().iter().copied(),
        &how,
        &Default::default(),
        0.01,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask<'a>(text: &'a str, pieces: &'a [Range<usize>]) -> Ask<'a> {
        Ask {
            text,
            family: "Segoe UI",
            size: 36.0,
            weight: 700.0,
            width: None,
            middle: false,
            pieces,
            words: pieces,
            ruby: &[],
        }
    }

    #[test]
    fn words_keep_their_places_in_the_line() {
        // 分成几块，字距（“AV”）也不变。
        let whole = lay(&ask("AVA Tone", &[]));
        let apart = lay(&ask("AVA Tone", &[0..1, 1..2, 2..4, 4..8]));
        assert_eq!((whole.rows.len(), apart.pieces.len()), (1, 4));
        assert_eq!(whole.width, apart.width);
        let ends = |l: &Laid| {
            let all = l.pieces.iter().map(|p| p.bounds);
            all.reduce(|a, b| a.union(b)).unwrap()
        };
        assert_eq!(ends(&whole), ends(&apart));
        let parts = &apart.rows[0].parts;
        assert!(parts.windows(2).all(|p| p[0].right <= p[1].left + 0.01));
        assert!(parts.iter().all(|p| p.share == (0.0, 1.0)));
    }

    #[test]
    fn long_lines_wrap_and_words_share_their_time() {
        let text = "一二三四五六七八九十";
        let laid = lay(&Ask {
            width: Some(36.0 * 4.5),
            ..ask(text, &[0..6, 6..30])
        });
        assert_eq!(laid.rows.len(), 3);
        // 第二个词跨了三行，每行占多少时间按宽度算。
        let shares: Vec<(f64, f64)> = laid
            .rows
            .iter()
            .flat_map(|r| r.parts.iter().filter(|p| p.word == 1).map(|p| p.share))
            .collect();
        let want = [(0.0, 0.25), (0.25, 0.75), (0.75, 1.0)];
        for (a, b) in shares.iter().zip(want) {
            assert!((a.0 - b.0).abs() < 0.001 && (a.1 - b.1).abs() < 0.001);
        }
        assert_eq!(laid.pieces.iter().filter(|p| p.of == 1).count(), 3);
    }

    #[test]
    fn readings_sit_over_their_words() {
        let text = "志の中";
        let ruby = [(0..3, "こころざし".to_owned()), (6..9, "なか".to_owned())];
        let plain = lay(&Ask {
            family: "Yu Gothic UI",
            ..ask(text, &[0..3, 3..6, 6..9])
        });
        let laid = lay(&Ask {
            family: "Yu Gothic UI",
            ruby: &ruby,
            ..ask(text, &[0..3, 3..6, 6..9])
        });
        assert!(laid.height > plain.height + 8.0);
        // “こころざし”比“志”宽，后面的字让开了。
        assert!(laid.width > plain.width + 1.0);
        let p = &laid.pieces[0];
        let (a, b) = (p.letters.bounding_box(), p.ruby.bounding_box());
        assert!(b.y1 < a.y0 && (a.center().x - b.center().x).abs() < 3.0);
        assert!(laid.pieces[1].ruby.elements().is_empty());
    }

    #[test]
    fn arabic_runs_from_the_right() {
        let text = "نور القمر";
        let laid = lay(&ask(text, &[0..7, 7..17]));
        assert!(laid.rows[0].rtl);
        let parts = &laid.rows[0].parts;
        assert!(parts[0].left > parts[1].right - 0.01);
    }
}
