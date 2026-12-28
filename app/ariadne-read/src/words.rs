//! 正文里的选字、复制、查找和链接。
//!
//! 页上有什么字、每个字在哪，由各种格式自己给（[`PageText`]）；这里只管算：鼠标落在哪两个字
//! 中间、选中的画成哪几块、复制出来的断行怎么接、要找的字在哪儿。

use std::ops::Range;
use std::sync::LazyLock;

use icu_normalizer::ComposingNormalizerBorrowed;
use icu_normalizer::properties::CanonicalCombiningClassMapBorrowed;
use icu_segmenter::{WordSegmenter, WordSegmenterBorrowed, options::WordBreakInvariantOptions};
pub use specular_decode::page_text::{
    Area, BREAK, Flow, LinkTarget, PageLink, PageText, TextLine, WRAP, is_rtl, is_wide,
};

/// 长词硬从中间断开的地方，排在断行前面：接起来时不加空格。
pub const CUT: char = '\u{200b}';

/// 一行里顺着读的方向的两头。
fn along(flow: Flow, a: Area) -> (f32, f32) {
    match flow {
        Flow::Right | Flow::Left => (a[0], a[2]),
        Flow::Down | Flow::Up => (a[1], a[3]),
    }
}

fn upright(flow: Flow) -> bool {
    matches!(flow, Flow::Down | Flow::Up)
}

/// 离一段有多远，在里面是 0。
fn away(v: f32, (a, b): (f32, f32)) -> f32 {
    (a - v).max(v - b).max(0.0)
}

/// 鼠标在不在字上：在行里，或者紧挨着。`at` 是在页面的几分之几处，`size` 是页面多大。
pub fn over(t: &PageText, at: (f32, f32), size: (f32, f32)) -> bool {
    t.lines.iter().any(|l| {
        let x = away(at.0, (l.area[0], l.area[2])) * size.0;
        let y = away(at.1, (l.area[1], l.area[3])) * size.1;
        x.hypot(y) <= 3.0
    })
}

/// 离得最近的一行。先认是哪一块（一栏、一段），再认块里的哪一行：
/// 短行后面空着的地方还是那一行的，隔壁一栏的字再近也不算。
fn line_near(t: &PageText, at: (f32, f32), size: (f32, f32)) -> Option<usize> {
    let far = |a: &Area| {
        let x = away(at.0, (a[0], a[2])) * size.0;
        let y = away(at.1, (a[1], a[3])) * size.1;
        (x, y)
    };
    let mut best: Option<(f32, Range<usize>)> = None;
    let mut from = 0;
    while from < t.lines.len() {
        let mut to = from + 1;
        let mut block = t.lines[from].area;
        while to < t.lines.len() && follows(&t.lines[to - 1], &t.lines[to], size) {
            let a = t.lines[to].area;
            block = [
                block[0].min(a[0]),
                block[1].min(a[1]),
                block[2].max(a[2]),
                block[3].max(a[3]),
            ];
            to += 1;
        }
        let (x, y) = far(&block);
        let d = x.hypot(y);
        if best.as_ref().is_none_or(|(b, _)| d < *b) {
            best = Some((d, from..to));
        }
        from = to;
    }
    best?.1.min_by(|a, b| {
        let key = |i: usize| {
            let l = &t.lines[i];
            let (x, y) = far(&l.area);
            if upright(l.flow) { (x, y) } else { (y, x) }
        };
        let (a, b) = (key(*a), key(*b));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    })
}

/// `b` 紧跟在 `a` 下面（竖排是旁边），是同一块里的。
fn follows(a: &TextLine, b: &TextLine, size: (f32, f32)) -> bool {
    let up = upright(a.flow);
    if up != upright(b.flow) {
        return false;
    }
    // 顺着行的一段，和行的厚薄那一段。
    let split = |a: Area| {
        let (x, y) = ((a[0], a[2]), (a[1], a[3]));
        if up { (y, x) } else { (x, y) }
    };
    let ((a, thick), (b, next)) = (split(a.area), split(b.area));
    let deep = if up { size.0 } else { size.1 };
    let gap = (next.0 - thick.1).max(thick.0 - next.1) * deep;
    let tall = (thick.1 - thick.0).max(next.1 - next.0) * deep;
    a.0 < b.1 && b.0 < a.1 && gap < tall * 2.0
}

/// 鼠标在 `at` 时，光标落在第几个字前面。
pub fn caret(t: &PageText, at: (f32, f32), size: (f32, f32)) -> usize {
    let Some(i) = line_near(t, at, size) else {
        return 0;
    };
    on_line(t, i, at)
}

/// 停在第 `i` 行，光标离 `at` 最近的是第几个字前面。
fn on_line(t: &PageText, i: usize, at: (f32, f32)) -> usize {
    let l = &t.lines[i];
    let v = if upright(l.flow) { at.1 } else { at.0 };
    let near = l.chars.clone().min_by(|a, b| {
        let far = |c: usize| away(v, along(l.flow, t.areas[c]));
        far(*a).total_cmp(&far(*b))
    });
    let Some(c) = near else { return l.chars.start };
    let (a, b) = along(l.flow, t.areas[c]);
    let past = v > (a + b) / 2.0;
    let mut c = if past != backward(t, l, c) { c + 1 } else { c };
    while inner(t, l, c) {
        c += 1;
    }
    c
}

/// 从右往左写的字，左半边才是它的后面。
fn backward(t: &PageText, l: &TextLine, c: usize) -> bool {
    match l.flow {
        Flow::Up => true,
        Flow::Down => false,
        _ if is_rtl(t.chars[c]) => true,
        _ => l.flow == Flow::Left && !t.chars[c].is_alphanumeric(),
    }
}

/// 一个字由几个字符组成（带声调的、表情）时，光标不停在它们中间。
fn inner(t: &PageText, l: &TextLine, c: usize) -> bool {
    l.chars.contains(&c) && c > l.chars.start && (t.chars[c] == CUT || t.areas[c] == t.areas[c - 1])
}

// --- 用键盘走的光标 ---

/// 光标往哪边走。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walk {
    Letter,
    Word,
    Line,
    /// 这一行的头和尾。
    Edge,
}

/// 光标从第 `at` 个字前面走一步，返回停在哪儿；走出了这一页是 `None`。
/// `goal`：上下走的时候想停在的横的（竖排是竖的）位置。
pub fn walk(t: &PageText, at: usize, how: Walk, forward: bool, goal: Option<f32>) -> Option<usize> {
    let i = line_index(t, at)?;
    let l = &t.lines[i];
    let beside = if forward {
        t.lines.get(i + 1)
    } else {
        i.checked_sub(1).map(|i| &t.lines[i])
    };
    match how {
        Walk::Letter if forward => {
            if at >= l.chars.end {
                return beside.map(|n| n.chars.start);
            }
            let mut c = at + 1;
            while inner(t, l, c) {
                c += 1;
            }
            // 排不下才换的行，行尾和下一行的头是同一个地方。
            let wraps = c == l.chars.end && t.chars.get(c) == Some(&WRAP);
            Some(beside.filter(|_| wraps).map_or(c, |n| n.chars.start))
        }
        Walk::Letter => {
            let (l, mut c) = if at > l.chars.start {
                (l, at.min(l.chars.end) - 1)
            } else {
                let p = beside?;
                if t.chars.get(p.chars.end) != Some(&WRAP) {
                    return Some(p.chars.end);
                }
                (p, p.chars.end.saturating_sub(1).max(p.chars.start))
            };
            while inner(t, l, c) {
                c -= 1;
            }
            Some(c)
        }
        // 停在每个词的头上，一段的末尾也停一下。
        Walk::Word => {
            let p = paragraph(t, at);
            let own = starts(t, &p);
            if forward {
                let next = own.into_iter().find(|s| *s > at);
                let next = next.or((at < p.end).then_some(p.end));
                return next.or((p.end + 1 < t.chars.len()).then_some(p.end + 1));
            }
            if let Some(s) = own.into_iter().rfind(|s| *s < at) {
                return Some(s);
            }
            if at > p.start {
                return Some(p.start);
            }
            let p = paragraph(t, p.start.checked_sub(1)?);
            Some(starts(t, &p).pop().unwrap_or(p.start))
        }
        Walk::Line => {
            let n = beside?;
            let side = goal.unwrap_or_else(|| {
                let b = bar(t, at).unwrap_or_default();
                if upright(l.flow) { b[1] } else { b[0] }
            });
            let next = if forward { i + 1 } else { i - 1 };
            // 横排的下一行是竖的：没有可比的位置，停在头上。
            if upright(n.flow) != upright(l.flow) {
                return Some(n.chars.start);
            }
            Some(on_line(t, next, (side, side)))
        }
        Walk::Edge if forward => Some(l.chars.end),
        Walk::Edge => Some(l.chars.start),
    }
}

/// 光标停在第 `at` 个字前面时画在哪儿：一条没有厚度的线。没有字的页是 `None`。
pub fn bar(t: &PageText, at: usize) -> Option<Area> {
    let l = &t.lines[line_index(t, at)?];
    let last = l.chars.end.checked_sub(1).filter(|e| l.chars.contains(e))?;
    let c = at.clamp(l.chars.start, last);
    let (a, b) = along(l.flow, t.areas[c]);
    // 过了最后一个字，就在它的后面。
    let v = if (at > last) != backward(t, l, c) {
        b
    } else {
        a
    };
    Some(if upright(l.flow) {
        [l.area[0], v, l.area[2], v]
    } else {
        [v, l.area[1], v, l.area[3]]
    })
}

/// 第 `at` 个字所在的行往哪边写。
pub fn flow(t: &PageText, at: usize) -> Flow {
    line_index(t, at).map_or(Flow::Right, |i| t.lines[i].flow)
}

/// 从页面的这个高度往下，第一行的头。
pub fn first_from(t: &PageText, down: f32) -> Option<usize> {
    let l = t.lines.iter().find(|l| l.area[1] >= down - 0.002);
    l.or(t.lines.last()).map(|l| l.chars.start)
}

/// 鼠标压着哪个字；没压在字上是 `None`。
pub fn letter(t: &PageText, at: (f32, f32), size: (f32, f32)) -> Option<usize> {
    if !over(t, at, size) {
        return None;
    }
    let l = &t.lines[line_near(t, at, size)?];
    let v = if upright(l.flow) { at.1 } else { at.0 };
    let far = |c: usize| away(v, along(l.flow, t.areas[c]));
    l.chars.clone().min_by(|a, b| far(*a).total_cmp(&far(*b)))
}

/// 选中的这一段画成哪几块：每行一块，中间隔开的分开画。
pub fn areas(t: &PageText, r: &Range<usize>) -> Vec<Area> {
    let mut out = Vec::new();
    for l in &t.lines {
        let from = l.chars.start.max(r.start);
        let to = l.chars.end.min(r.end);
        if from >= to {
            continue;
        }
        let mut spans: Vec<(f32, f32)> = t.areas[from..to]
            .iter()
            .map(|a| along(l.flow, *a))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        // 挨着的并成一块；字距里露出的缝也盖上。
        let slack = if upright(l.flow) {
            (l.area[3] - l.area[1]) * 0.02
        } else {
            (l.area[2] - l.area[0]) * 0.02
        };
        let mut whole: Vec<(f32, f32)> = Vec::new();
        for s in spans {
            match whole.last_mut() {
                Some(w) if s.0 <= w.1 + slack => w.1 = w.1.max(s.1),
                _ => whole.push(s),
            }
        }
        out.extend(whole.into_iter().map(|(a, b)| {
            if upright(l.flow) {
                [l.area[0], a, l.area[2], b]
            } else {
                [a, l.area[1], b, l.area[3]]
            }
        }));
    }
    out
}

/// 排不下才断开的两行，接起来时中间放什么；`true` 是连同前面那个连字符一起去掉。
pub fn joint(t: &PageText, wrap: usize) -> (&'static str, bool) {
    let before = |n: usize| wrap.checked_sub(n).and_then(|i| t.chars.get(i)).copied();
    let (Some(a), Some(b)) = (before(1), t.chars.get(wrap + 1).copied()) else {
        return ("", false);
    };
    if a == CUT || a.is_whitespace() || b.is_whitespace() || is_wide(a) || is_wide(b) {
        return ("", false);
    }
    // inter-↩national 接回 international；well-↩Known、1-↩2 的连字符是它自己的。
    let word = before(2).is_some_and(char::is_lowercase) && b.is_lowercase();
    match a {
        '\u{ad}' => ("", true),
        '-' | '\u{2010}' if word => ("", true),
        '-' | '\u{2010}' | '/' | '\u{2014}' => ("", false),
        _ => (" ", false),
    }
}

/// 复制出来的样子：一段还是一段，行里的断开接上。
pub fn copy(t: &PageText, r: &Range<usize>) -> String {
    let mut out = String::new();
    let end = r.end.min(t.chars.len());
    for i in r.start.min(end)..end {
        match t.chars[i] {
            // 选到这里为止的，断行不算数。
            WRAP if i + 1 >= end => {}
            WRAP => {
                let (gap, drop) = joint(t, i);
                if drop {
                    out.pop();
                }
                out.push_str(gap);
            }
            CUT => {}
            '\u{ad}' if t.chars.get(i + 1) != Some(&WRAP) => {}
            c => out.push(c),
        }
    }
    out
}

/// 这几块底下压着的字，最多 `most` 个。
pub fn under(t: &PageText, areas: &[Area], most: usize) -> String {
    let inside = |c: &usize| {
        let a = t.areas[*c];
        let (x, y) = ((a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0);
        let holds = |b: &Area| (b[0]..=b[2]).contains(&x) && (b[1]..=b[3]).contains(&y);
        a[2] > a[0] && areas.iter().any(holds)
    };
    let mut picked: Vec<usize> = t.lines.iter().flat_map(|l| l.chars.clone()).collect();
    picked.retain(inside);
    picked.sort_unstable();
    let more = picked.len() > most;
    picked.truncate(most);
    // 中间只隔着空格和断行的，还是连着的一段。
    let blank = |c: &char| c.is_whitespace() || matches!(*c, WRAP | CUT | BREAK);
    let mut out = String::new();
    for run in picked.chunk_by(|a, b| t.chars[a + 1..*b].iter().all(blank)) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&copy(t, &(run[0]..run[run.len() - 1] + 1)));
    }
    if more {
        out.push('…');
    }
    out
}

/// 照着部首编的字，和平常的字长得一样；有些 PDF 复制出来的是它们。标准里没有说等于哪个字的，
/// 一对一对列在这里。（康熙部首标准里说了，不用列。）
const RADICALS: &str = "⺟母⺠民⺜日⺝月⺬示⺮竹⺶羊⺼肉⺽臼⻄西⻅见⻆角⻉贝⻋车⻑長⻓长⻔门⻗雨⻘青⻙韦⻚页⻛风⻜飞⻝食⻢马⻣骨⻤鬼⻥鱼⻦鸟⻧卤⻨麦⻩黄⻪黾⻫斉⻬齐⻭歯⻮齿⻯竜⻰龙⻱龜⻲亀⻳龟";

static COMPOSE: ComposingNormalizerBorrowed<'static> = ComposingNormalizerBorrowed::new_nfkc();
static CLASSES: CanonicalCombiningClassMapBorrowed<'static> =
    CanonicalCombiningClassMapBorrowed::new();

/// 要和前面的字合成一个：é 的那一撇、分开写的谚文、半角片假名的浊点。
fn joins(c: char) -> bool {
    match c {
        '\0'..='\u{2ff}' | '\u{4e00}'..='\u{9fff}' => false,
        '\u{1160}'..='\u{11ff}' | '\u{ff9e}' | '\u{ff9f}' => true,
        _ => CLASSES.get_u8(c) != 0,
    }
}

/// 一个字（连同跟着它的那些记号）怎么比：不分全角半角（`cased` 以外也不分大小写），写法不同的
/// 同一个字算一样的。
fn fold(cluster: &str, cased: bool, mut put: impl FnMut(char)) {
    let mut lower = |c: char| {
        let c = match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2010}' | '\u{2011}' | '\u{2212}' => '-',
            '\u{2e80}'..='\u{2eff}' => {
                let mut pairs = RADICALS.chars();
                match pairs.by_ref().step_by(2).position(|r| r == c) {
                    Some(i) => RADICALS.chars().nth(i * 2 + 1).unwrap_or(c),
                    None => c,
                }
            }
            c => c,
        };
        if cased {
            put(c);
        } else {
            c.to_lowercase().for_each(&mut put);
        }
    };
    let mut all = cluster.chars();
    match (all.next(), all.next()) {
        // 平常的字母、汉字、假名、谚文，不会变。
        (
            Some(
                c @ ('\0'..='\u{9f}'
                | '\u{3041}'..='\u{3096}'
                | '\u{30a1}'..='\u{30fc}'
                | '\u{4e00}'..='\u{9fff}'
                | '\u{ac00}'..='\u{d7a3}'),
            ),
            None,
        ) => lower(c),
        _ => COMPOSE.normalize(cluster).chars().for_each(lower),
    }
}

/// 怎样才算找到。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct How {
    /// 区分大小写。
    pub cased: bool,
    /// 要是一整个词。
    pub whole: bool,
}

/// 要找的字，已经换成好比的样子。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needle {
    chars: Vec<char>,
    how: How,
}

/// 挨在一起算一个词的。中文、日文没有空格，每个字都可以是词的边上。
fn spells(c: char) -> bool {
    (c.is_alphanumeric() || c == '_') && !is_wide(c)
}

impl Needle {
    /// 什么都没写就是 `None`。
    pub fn new(text: &str) -> Option<Needle> {
        Needle::with(text, How::default())
    }

    pub fn with(text: &str, how: How) -> Option<Needle> {
        let mut f = Folded::new(how.cased);
        for (i, c) in text.trim().chars().enumerate() {
            f.push(c, i);
        }
        f.close();
        (!f.chars.is_empty()).then_some(Needle {
            chars: f.chars,
            how,
        })
    }

    fn at(&self, hay: &[char], from: usize) -> Option<usize> {
        let what = &self.chars[..];
        let last = hay.len().checked_sub(what.len())?;
        let edge = |i: usize| i == 0 || i == hay.len() || !(spells(hay[i - 1]) && spells(hay[i]));
        (from..=last).find(|&i| {
            let end = i + what.len();
            hay[i] == what[0] && hay[i..end] == *what && (!self.how.whole || edge(i) && edge(end))
        })
    }

    pub fn within(&self, text: &str) -> bool {
        let mut f = Folded::new(self.how.cased);
        for c in text.chars() {
            f.push(c, 0);
        }
        f.close();
        self.at(&f.chars, 0).is_some()
    }
}

/// 换成好比的样子的一串字，每个都记着原来从第几个到第几个。
#[derive(Default)]
struct Folded {
    chars: Vec<char>,
    from: Vec<Range<usize>>,
    /// 欠着一个空格：后面还有字才写上。
    space: Option<usize>,
    /// 等着看后面还有没有要和它合成一个的。
    waiting: String,
    held: Range<usize>,
    cased: bool,
}

impl Folded {
    fn new(cased: bool) -> Folded {
        Folded {
            cased,
            ..Folded::default()
        }
    }

    fn push(&mut self, c: char, at: usize) {
        if c.is_whitespace() {
            self.settle();
            self.space = self.space.or(Some(at));
            return;
        }
        // 看不见的连字符和占位。
        if matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{feff}') {
            return;
        }
        if !self.waiting.is_empty() && self.space.is_none() && joins(c) {
            self.waiting.push(c);
            self.held.end = at + 1;
            return;
        }
        self.settle();
        if let Some(s) = self.space.take()
            && let Some(&last) = self.chars.last()
            // 汉字之间的空格只是排版。
            && !(is_wide(last) && is_wide(c))
        {
            self.chars.push(' ');
            self.from.push(s..s + 1);
        }
        self.waiting.push(c);
        self.held = at..at + 1;
    }

    /// 等着的那个字齐了。
    fn settle(&mut self) {
        let (chars, from, held) = (&mut self.chars, &mut self.from, &self.held);
        if !self.waiting.is_empty() {
            fold(&self.waiting, self.cased, |c| {
                chars.push(c);
                from.push(held.clone());
            });
            self.waiting.clear();
        }
    }

    /// 行末断词的连字符不算。
    fn drop_last(&mut self) {
        self.settle();
        self.chars.pop();
        self.from.pop();
    }

    fn close(&mut self) {
        self.settle();
        self.space = None;
    }
}

/// 要找的字在这一页的哪几处。
pub fn find(t: &PageText, what: &Needle) -> Vec<Range<usize>> {
    let mut f = Folded::new(what.how.cased);
    for (i, &c) in t.chars.iter().enumerate() {
        if c != WRAP {
            f.push(c, i);
            continue;
        }
        match joint(t, i) {
            // 看不见的连字符本来就没有放进来。
            (_, true) if t.chars[i - 1] == '\u{ad}' => {}
            (_, true) => f.drop_last(),
            (" ", _) => f.push(' ', i),
            _ => {}
        }
    }
    f.close();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = what.at(&f.chars, from) {
        let end = i + what.chars.len();
        out.push(f.from[i].start..f.from[end - 1].end);
        from = end;
    }
    out
}

/// 这个字所在的词。中文、日文按词典分，标点和空白各算各的。
pub fn word(t: &PageText, at: usize) -> Range<usize> {
    let Some(l) = line_of(t, at) else {
        return at..at;
    };
    // 点在一行的最后面，算最后那个字的。
    let at = at.min(l.chars.end.saturating_sub(1));
    // 换行连着的上下两行一起看，断开的词也能整个选上。
    let mut run = l.chars.clone();
    while run.start > 1 && t.chars[run.start - 1] == WRAP {
        run.start = line_of(t, run.start - 2).map_or(run.start - 1, |l| l.chars.start);
    }
    while t.chars.get(run.end) == Some(&WRAP) && run.end + 1 < t.chars.len() {
        run.end = line_of(t, run.end + 1).map_or(run.end + 1, |l| l.chars.end);
    }
    let (text, from) = joined(t, run);
    let Some(n) = from.iter().position(|&i| i == at) else {
        return at..at + 1;
    };
    let byte = text.char_indices().nth(n).map_or(0, |(b, _)| b);
    let mut start = 0;
    for end in WORDS.segment_str(&text) {
        if end > byte {
            let count = |b: usize| text[..b].chars().count();
            let (a, b) = (count(start), count(end));
            return from[a]..from[b.max(a + 1) - 1] + 1;
        }
        start = end;
    }
    at..at + 1
}

static WORDS: LazyLock<WordSegmenterBorrowed<'static>> =
    LazyLock::new(|| WordSegmenter::new_auto(WordBreakInvariantOptions::default()));

/// 这些字去掉排版的断行接成一串，每个都记着原来在第几个。
fn joined(t: &PageText, run: Range<usize>) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut from = Vec::new();
    for i in run {
        match t.chars[i] {
            WRAP => match joint(t, i) {
                (_, true) => {
                    text.pop();
                    from.pop();
                }
                (" ", _) => {
                    text.push(' ');
                    from.push(i);
                }
                _ => {}
            },
            CUT => {}
            c => {
                text.push(c);
                from.push(i);
            }
        }
    }
    (text, from)
}

/// 这个字所在的一段。
pub fn paragraph(t: &PageText, at: usize) -> Range<usize> {
    let Some(l) = line_of(t, at) else {
        return at..at;
    };
    let mut r = l.chars.clone();
    while r.start > 0 && t.chars[r.start - 1] != BREAK {
        r.start -= 1;
    }
    while r.end < t.chars.len() && t.chars[r.end] != BREAK {
        r.end += 1;
    }
    r
}

fn line_of(t: &PageText, at: usize) -> Option<&TextLine> {
    line_index(t, at).map(|i| &t.lines[i])
}

fn line_index(t: &PageText, at: usize) -> Option<usize> {
    let i = t.lines.partition_point(|l| l.chars.end < at);
    (!t.lines.is_empty()).then(|| i.min(t.lines.len() - 1))
}

/// 每个词从第几个字起：`r` 是整段。空白算在前面的词里。
pub fn starts(t: &PageText, r: &Range<usize>) -> Vec<usize> {
    let (text, from) = joined(t, r.start..r.end.min(t.chars.len()));
    let mut out = Vec::new();
    let (mut byte, mut n) = (0, 0);
    for end in WORDS.segment_str(&text) {
        let one = &text[byte..end];
        if one.chars().any(|c| !c.is_whitespace()) {
            out.push(from[n]);
        }
        n += one.chars().count();
        byte = end;
    }
    out
}

/// 页上的链接各盖着哪些字：文档自己标的，和写在正文里的网址。按先后排，互不重叠；
/// 没盖着字的（图片上的）不在里面。
pub fn linked(t: &PageText) -> Vec<(Range<usize>, LinkTarget)> {
    let mut on: Vec<Option<usize>> = vec![None; t.chars.len()];
    for (i, link) in t.links.iter().enumerate() {
        for a in &link.areas {
            for l in t.lines.iter().filter(|l| meets(&l.area, a)) {
                for c in l.chars.clone() {
                    let m = t.areas[c];
                    let (x, y) = ((m[0] + m[2]) / 2.0, (m[1] + m[3]) / 2.0);
                    if (a[0]..=a[2]).contains(&x) && (a[1]..=a[3]).contains(&y) {
                        on[c] = Some(i);
                    }
                }
            }
        }
    }
    let mut out: Vec<(Range<usize>, LinkTarget)> = Vec::new();
    let mut last = None;
    for (c, i) in on.iter().enumerate() {
        // 折到下一行的，中间的断行也算在里面。
        if t.chars[c] == WRAP && last.is_some() && on.get(c + 1).copied().flatten() == last {
            continue;
        }
        match (i, out.last_mut()) {
            (Some(_), Some((r, _))) if *i == last => r.end = c + 1,
            (Some(n), _) => out.push((c..c + 1, t.links[*n].to.clone())),
            _ => {}
        }
        last = *i;
    }
    // 正文里写着的网址。
    let mut c = 0;
    while c + 4 < t.chars.len() {
        let head = |s: &str| {
            let mut own = t.chars[c..].iter();
            s.chars()
                .all(|w| own.next().is_some_and(|o| o.eq_ignore_ascii_case(&w)))
        };
        if on[c].is_none()
            && (head("http://") || head("https://") || head("www."))
            && let Some((r, a)) = address(t, c)
        {
            c = r.end.max(c + 1);
            if on[r.clone()].iter().all(Option::is_none) {
                out.push((r, LinkTarget::Web(a.into())));
            }
            continue;
        }
        c += 1;
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

fn meets(a: &Area, b: &Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// 鼠标下面的链接：文档自己标的，或者写在正文里的网址。
pub fn link(t: &PageText, at: (f32, f32)) -> Option<PageLink> {
    let within = |a: &Area| (a[0]..=a[2]).contains(&at.0) && (a[1]..=a[3]).contains(&at.1);
    // 叠着的（形状有链接，里面的字也有），最小的那个；一样大的，后面的在上面。
    let size = |l: &&PageLink| {
        let one = |a: &Area| (a[2] - a[0]) * (a[3] - a[1]);
        l.areas.iter().map(one).sum::<f32>()
    };
    let over = t.links.iter().rev();
    let over = over.filter(|l| l.areas.iter().any(within));
    if let Some(l) = over.min_by(|a, b| size(a).total_cmp(&size(b))) {
        return Some(l.clone());
    }
    let line = t.lines.iter().find(|l| within(&l.area))?;
    let i = line.chars.clone().find(|&i| within(&t.areas[i]))?;
    let (r, address) = address(t, i)?;
    Some(PageLink {
        areas: areas(t, &r),
        to: LinkTarget::Web(address.into()),
    })
}

/// 第 `at` 个字在不在一个网址里：网址占哪几个字、写全了是什么。
fn address(t: &PageText, at: usize) -> Option<(Range<usize>, String)> {
    let part = |c: char| c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c);
    // 网址写到行尾没写完的，接着看下一行。
    let goes_on = |i: usize| {
        let next = |n: usize| t.chars.get(i + n).copied();
        let on = |n: usize| next(n).is_some_and(part);
        match t.chars[i] {
            CUT => next(1) == Some(WRAP) && on(2),
            WRAP => i > 0 && format!("/-_?&=%.{CUT}").contains(t.chars[i - 1]) && on(1),
            _ => false,
        }
    };
    let mut r = at..at;
    while r.start > 0 && (part(t.chars[r.start - 1]) || goes_on(r.start - 1)) {
        r.start -= 1;
    }
    while r.end < t.chars.len() && (part(t.chars[r.end]) || goes_on(r.end)) {
        r.end += 1;
    }
    let text: Vec<char> = t.chars[r.clone()].to_vec();
    let low: String = text.iter().collect::<String>().to_ascii_lowercase();
    // 网址前面可能连着别的字：“见http://…”“(www…”。
    let (skip, plain) = ["https://", "http://", "www."]
        .iter()
        .filter_map(|p| Some((low.find(p)?, *p == "www.")))
        .min()?;
    r.start += skip;
    // 句末的标点不是网址的；括号成对的才留。
    while r.end > r.start {
        let c = t.chars[r.end - 1];
        let open = |o: char| t.chars[r.clone()].iter().filter(|c| **c == o).count();
        let stray = match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | WRAP | CUT => true,
            ')' => open(')') > open('('),
            ']' => open(']') > open('['),
            _ => false,
        };
        if !stray {
            break;
        }
        r.end -= 1;
    }
    let body: String = t.chars[r.clone()]
        .iter()
        .filter(|c| !matches!(**c, WRAP | CUT))
        .collect();
    let host = if plain {
        &body[4..]
    } else {
        body.split_once("//")?.1
    };
    if !r.contains(&at) || !host.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '[') {
        return None;
    }
    let whole = if plain {
        format!("https://{body}")
    } else {
        body
    };
    Some((r, whole))
}

/// 能交给浏览器或邮件程序的地址；别的（本机文件、脚本、程序自己的协议）不碰。
pub fn safe(address: &str) -> Option<&str> {
    let a = address.trim();
    let ok = ["http://", "https://", "mailto:"].iter().any(|p| {
        a.get(..p.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(p) && a.len() > p.len())
    });
    (ok && !a.chars().any(|c| c.is_control() || c.is_whitespace())).then_some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (100.0, 100.0);

    /// 每个字占 5 宽、行高 10；`↩` 结尾的行只是排不下。
    fn page(lines: &[&str]) -> PageText {
        let mut t = PageText::default();
        for (n, l) in lines.iter().enumerate() {
            let (l, wraps) = match l.strip_suffix('↩') {
                Some(l) => (l, true),
                None => (*l, false),
            };
            let y = n as f32 * 10.0;
            let mut x = 0.0;
            let chars: Vec<_> = l
                .chars()
                .map(|c| {
                    x += 5.0;
                    (c, x - 5.0, x)
                })
                .collect();
            t.push_row(false, wraps, (y, y + 10.0), chars, SIZE);
        }
        t
    }

    fn at(x: f32, y: f32) -> (f32, f32) {
        (x / 100.0, y / 100.0)
    }

    fn all(t: &PageText) -> Range<usize> {
        0..t.chars.len() - 1
    }

    fn said(t: &PageText, r: Range<usize>) -> String {
        t.chars[r].iter().collect()
    }

    #[test]
    fn caret_falls_between_letters() {
        let t = page(&["abcd", "efgh"]);
        assert_eq!(caret(&t, at(1.0, 5.0), SIZE), 0);
        assert_eq!(caret(&t, at(4.0, 5.0), SIZE), 1);
        // 行尾的空白处，是这一行的最后。
        assert_eq!(caret(&t, at(90.0, 5.0), SIZE), 4);
        // 纸的最下面，是最后一行。
        assert_eq!(caret(&t, at(11.0, 95.0), SIZE), 5 + 2);
        assert!(over(&t, at(10.0, 5.0), SIZE));
        assert!(!over(&t, at(60.0, 60.0), SIZE));
    }

    #[test]
    fn the_caret_walks_by_letter_word_and_line() {
        let t = page(&["the quick↩", "brown", "fox"]);
        let go = |at, how, on| walk(&t, at, how, on, None);
        assert_eq!(go(0, Walk::Letter, true), Some(1));
        // “quick”后面接着就是“brown”的头；“brown”是一段的末尾，停一下。
        assert_eq!(go(8, Walk::Letter, true), Some(10));
        assert_eq!(go(10, Walk::Letter, false), Some(8));
        assert_eq!(go(14, Walk::Letter, true), Some(15));
        assert_eq!(go(15, Walk::Letter, true), Some(16));
        assert_eq!(go(16, Walk::Letter, false), Some(15));
        assert_eq!(go(0, Walk::Letter, false), None);
        assert_eq!(go(19, Walk::Letter, true), None);

        assert_eq!(go(0, Walk::Word, true), Some(4));
        assert_eq!(go(4, Walk::Word, true), Some(10));
        assert_eq!(go(10, Walk::Word, true), Some(15));
        assert_eq!(go(15, Walk::Word, true), Some(16));
        assert_eq!(go(16, Walk::Word, false), Some(10));
        assert_eq!(go(6, Walk::Word, false), Some(4));
        assert_eq!(go(0, Walk::Word, false), None);

        assert_eq!(go(2, Walk::Line, true), Some(12));
        assert_eq!(go(0, Walk::Line, false), None);
        // 经过短的一行，还回到原来的那一列。
        assert_eq!(walk(&t, 15, Walk::Line, false, Some(0.4)), Some(8));
        assert_eq!(go(12, Walk::Edge, true), Some(15));
        assert_eq!(go(12, Walk::Edge, false), Some(10));

        assert_eq!(bar(&t, 2), Some([0.1, 0.0, 0.1, 0.1]));
        assert_eq!(bar(&t, 15), Some([0.25, 0.1, 0.25, 0.2]));
        assert_eq!(bar(&PageText::default(), 0), None);
        assert_eq!(first_from(&t, 0.05), Some(10));
        assert_eq!(starts(&t, &(0..15)), [0, 4, 10]);
    }

    #[test]
    fn links_cover_their_letters() {
        let mut t = page(&["see the↩", "docs now", "at www.a.b/c, ok"]);
        t.links.push(PageLink {
            areas: vec![[0.2, 0.0, 0.36, 0.1], [0.0, 0.1, 0.21, 0.2]],
            to: LinkTarget::Page(4, None),
        });
        let got = linked(&t);
        assert_eq!(got.len(), 2);
        assert_eq!(said(&t, got[0].0.clone()), "the\rdocs");
        assert_eq!(got[0].1, LinkTarget::Page(4, None));
        assert_eq!(said(&t, got[1].0.clone()), "www.a.b/c");
        assert_eq!(got[1].1, LinkTarget::Web("https://www.a.b/c".into()));
    }

    #[test]
    fn letters_under_a_highlight() {
        let t = page(&["one two↩", "three.", "four"]);
        let on = |x: f32, y: f32, to: f32| [x / 100.0, y / 100.0, to / 100.0, (y + 10.0) / 100.0];
        // 荧光笔画了两行：接起来是一段；少盖了半个字的不算。
        let two = [on(20.0, 0.0, 35.0), on(0.0, 10.0, 27.0)];
        assert_eq!(under(&t, &two, 100), "two three");
        assert_eq!(under(&t, &two, 4), "two t…");
        let apart = [on(0.0, 0.0, 15.0), on(0.0, 20.0, 20.0)];
        assert_eq!(under(&t, &apart, 100), "one four");
        assert_eq!(under(&t, &[on(60.0, 60.0, 90.0)], 100), "");
    }

    #[test]
    fn caret_stays_in_its_column_and_row() {
        let mut t = PageText::default();
        let mut row = |x: f32, y: f32, s: &str| {
            let cells = s.chars().enumerate().map(|(i, c)| {
                let x = x + i as f32 * 4.0;
                (c, x, x + 4.0)
            });
            t.push_row(false, false, (y, y + 8.0), cells.collect::<Vec<_>>(), SIZE);
        };
        // 左栏三行，中间那行短；右栏只有一行。
        row(0.0, 0.0, "aaaaaaaaaa");
        row(0.0, 10.0, "bb");
        row(0.0, 20.0, "cccccccccc");
        row(50.0, 0.0, "dddddddddd");
        let end = |c: char| t.chars.iter().rposition(|x| *x == c).unwrap() + 1;
        // 短行后面空着的地方，还是这一行。
        assert_eq!(caret(&t, at(30.0, 14.0), SIZE), end('b'));
        // 右栏下面空着的地方，是右栏的结尾，不是左栏那一行。
        assert_eq!(caret(&t, at(95.0, 24.0), SIZE), end('d'));
    }

    #[test]
    fn right_to_left_letters_end_on_their_left() {
        let mut t = PageText::default();
        let cells = [('א', 20.0, 25.0), ('ב', 15.0, 20.0), ('ג', 10.0, 15.0)];
        t.push_row(true, false, (0.0, 10.0), cells, SIZE);
        assert_eq!(caret(&t, at(24.0, 5.0), SIZE), 0);
        assert_eq!(caret(&t, at(21.0, 5.0), SIZE), 1);
        assert_eq!(caret(&t, at(2.0, 5.0), SIZE), 3);
    }

    #[test]
    fn one_block_for_each_line() {
        let t = page(&["abcd↩", "efgh"]);
        let a = areas(&t, &(2..7));
        assert_eq!(a.len(), 2);
        assert_eq!(a[0], [0.1, 0.0, 0.2, 0.1]);
        assert_eq!(a[1], [0.0, 0.1, 0.1, 0.2]);
    }

    #[test]
    fn copied_lines_are_joined_again() {
        let t = page(&["the quick↩", "brown inter-↩", "national fox", "end"]);
        let r = all(&t);
        assert_eq!(copy(&t, &r), "the quick brown international fox\nend");
        let t = page(&["中文的一↩", "段话 and↩", "more"]);
        assert_eq!(copy(&t, &all(&t)), "中文的一段话 and more");
        // 长网址硬断开的，接上不加空格。
        let t = page(&["https://a.b/lo\u{200b}↩", "ng"]);
        assert_eq!(copy(&t, &all(&t)), "https://a.b/long");
        assert_eq!(find(&t, &Needle::new("long").unwrap()).len(), 1);
        // 只选到断行为止，不多带东西。
        let t = page(&["one↩", "two"]);
        assert_eq!(copy(&t, &(0..4)), "one");
    }

    /// 写法不同的同一个字找得到，圈出来的是原文里的那几个。
    #[test]
    fn finds_other_ways_to_write_a_letter() {
        let on = |line: &str, what: &str| {
            let t = page(&[line]);
            let r = find(&t, &Needle::new(what).unwrap());
            let got = r
                .first()
                .map(|r| t.chars[r.clone()].iter().collect::<String>());
            got.unwrap_or_default()
        };
        // 康熙部首、部首补充。
        assert_eq!(on("一⼈民⺠主", "人民"), "⼈民");
        assert_eq!(on("一人民⺠主", "民主"), "⺠主");
        assert_eq!(on("⻓江⻩河", "长江黄河"), "⻓江⻩河");
        assert_eq!(on("长江黄河", "⻓江"), "长江");
        // 半角片假名，浊点是单独一个字。
        assert_eq!(on("あｶﾞｲﾄﾞい", "ガイド"), "ｶﾞｲﾄﾞ");
        assert_eq!(on("ガイド", "ｶﾞｲﾄﾞ"), "ガイド");
        // 字母和音调分开写的，连着写的。
        assert_eq!(on("un cafe\u{301} noir", "café"), "cafe\u{301}");
        assert_eq!(on("un café noir", "cafe\u{301} n"), "café n");
        assert_eq!(on("un café noir", "cafe"), "", "音调不一样的是两个字母");
        assert_eq!(
            on("\u{1112}\u{1161}\u{11ab}글", "한글"),
            "\u{1112}\u{1161}\u{11ab}글"
        );
        // 连成一个的字母。
        assert_eq!(on("the oﬃce ﬁle", "office fi"), "oﬃce ﬁ");
        assert_eq!(on("共５０％", "50%"), "５０％");
        // 换行处看不见的连字符。
        let t = page(&["inter\u{ad}↩", "national"]);
        assert_eq!(find(&t, &Needle::new("international").unwrap()).len(), 1);
    }

    #[test]
    fn every_radical_has_its_letter() {
        let all: Vec<char> = RADICALS.chars().collect();
        assert_eq!(all.len() % 2, 0);
        for p in all.chunks(2) {
            assert!(('\u{2e80}'..='\u{2ef3}').contains(&p[0]), "{p:?}");
            assert!(('\u{4e00}'..='\u{9fff}').contains(&p[1]), "{p:?}");
        }
    }

    #[test]
    fn finds_across_lines_case_and_width() {
        let t = page(&["The Quick↩", "Brown inter-↩", "national", "ＡＢＣ１２３"]);
        let has = |s: &str| {
            let r = find(&t, &Needle::new(s).unwrap());
            r.into_iter().map(|r| copy(&t, &r)).collect::<Vec<_>>()
        };
        assert_eq!(has("quick brown"), ["Quick Brown"]);
        assert_eq!(has("INTERNATIONAL"), ["international"]);
        assert_eq!(has("abc123"), ["ＡＢＣ１２３"]);
        assert_eq!(has("  the   quick "), ["The Quick"]);
        assert_eq!(has("zebra").len(), 0);
        assert_eq!(has("n").len(), 4);
        assert!(Needle::new(" \t").is_none());
        let t = page(&["中 文 排 开↩", "的字"]);
        let r = find(&t, &Needle::new("排开的").unwrap());
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn finds_by_case_and_by_word() {
        let t = page(&["Cat concat cat's", "一只Cat和 cat_2"]);
        let n = |s: &str, cased, whole| {
            let what = Needle::with(s, How { cased, whole }).unwrap();
            find(&t, &what).len()
        };
        assert_eq!(n("cat", false, false), 5);
        assert_eq!(n("Cat", true, false), 2);
        // “只”和“和”不是同一个词里的字。
        assert_eq!(n("cat", false, true), 3);
        assert_eq!(n("Cat", true, true), 2);
        assert_eq!(n("一只", true, true), 1);
    }

    #[test]
    fn double_click_takes_a_word() {
        let t = page(&["Hello, big world", "今天天气很好。", "inter-↩", "national"]);
        assert_eq!(said(&t, word(&t, 1)), "Hello");
        assert_eq!(said(&t, word(&t, 8)), "big");
        let i = t.chars.iter().position(|c| *c == '气').unwrap();
        assert_eq!(said(&t, word(&t, i)), "天气");
        let i = t.chars.iter().position(|c| *c == '-').unwrap();
        assert_eq!(copy(&t, &word(&t, i - 2)), "international");
        let r = paragraph(&t, i);
        assert_eq!(copy(&t, &r), "international");
    }

    #[test]
    fn a_link_inside_a_linked_shape_wins() {
        let mut t = page(&["文字"]);
        let link = |areas: Vec<Area>, to: &str| PageLink {
            areas,
            to: LinkTarget::Web(to.into()),
        };
        t.links = vec![
            link(vec![[0.0, 0.0, 0.1, 0.1]], "字"),
            link(vec![[0.0, 0.0, 0.5, 0.5]], "形状"),
        ];
        let to = |x, y| super::link(&t, at(x, y)).map(|l| l.to);
        assert_eq!(to(5.0, 5.0), Some(LinkTarget::Web("字".into())));
        assert_eq!(to(40.0, 40.0), Some(LinkTarget::Web("形状".into())));
        assert_eq!(to(60.0, 40.0), None);
    }

    #[test]
    fn addresses_in_the_text_are_links() {
        let t = page(&[
            "见 http://a.cn/x(1).",
            "www.b.com/c↩",
            "plain (https://d.e/↩",
            "f?g=1)",
        ]);
        let hit = |x: f32, y: f32| link(&t, at(x, y)).map(|l| l.to);
        let web = |s: &str| Some(LinkTarget::Web(s.into()));
        assert_eq!(hit(30.0, 5.0), web("http://a.cn/x(1)"));
        assert_eq!(hit(2.0, 5.0), None);
        assert_eq!(hit(12.0, 15.0), web("https://www.b.com/c"));
        assert_eq!(hit(12.0, 25.0), None);
        assert_eq!(hit(50.0, 25.0), web("https://d.e/f?g=1"));
        assert_eq!(hit(7.0, 35.0), web("https://d.e/f?g=1"));
    }

    #[test]
    fn only_web_and_mail_leave_the_program() {
        assert!(safe("https://a.b/c").is_some());
        assert!(safe("MAILTO:a@b.c").is_some());
        for bad in [
            "file:///c:/x.exe",
            "javascript:1",
            "ms-settings:",
            "http://",
            "https://a b",
        ] {
            assert!(safe(bad).is_none(), "{bad}");
        }
    }
}
