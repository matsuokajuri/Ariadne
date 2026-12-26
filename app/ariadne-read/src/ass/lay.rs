//! 一句字幕排成一行行，摆到画面上，再变成要画的轮廓。

use std::sync::Arc;

use specular_drawpage::kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape, Stroke, stroke};
use unicode_bidi::{BidiInfo, Level};

use super::faces::{Face, Faces, Han};
use super::script::{Event, Script};
use super::tags::{Line, Look, Scroll, Song, What};
use crate::accents::is_mark;

/// 脚本里的长度在画面上是多少像素。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub size: (f64, f64),
    /// 它的左上角在哪里。
    pub from: (f64, f64),
    /// 视频原来的大小，或者脚本说的。
    real: (f64, f64),
    /// 底下被控件盖住多高，靠底的句子要让开。
    pub covered: f64,
    /// 位置。
    pub place: (f64, f64),
    /// 字和间距；横着的另外乘上 `wide`（画面像素不方的时候）。
    pub text: f64,
    pub wide: f64,
    /// 画出来的图和加的字距，横着照脚本的坐标拉。
    pub across: f64,
    /// 边和影子。
    pub edge: (f64, f64),
    pub blur: (f64, f64),
}

impl Stage {
    /// `film` 是视频原来的大小，`size` 是整幅画面现在的大小。
    pub fn new(s: &Script, film: (f64, f64), size: (f64, f64)) -> Stage {
        let real = s.layout.unwrap_or(film);
        let real = if real.0 > 0.0 && real.1 > 0.0 {
            real
        } else {
            s.play
        };
        let mut stage = Stage {
            size,
            from: (0.0, 0.0),
            real,
            place: (1.0, 1.0),
            text: 1.0,
            wide: (size.0 / size.1) / (real.0 / real.1),
            across: 1.0,
            edge: (1.0, 1.0),
            blur: (1.0, 1.0),
            covered: 0.0,
        };
        stage.fit(s, size, 1.0);
        stage
    }

    /// 改成排在 `size` 这么大的地方，字放大 `zoom` 倍。
    pub fn fit(&mut self, s: &Script, size: (f64, f64), zoom: f64) {
        let by = |of: (f64, f64)| (size.0 / of.0, size.1 / of.1);
        let (place, blur) = (by(s.play), by(self.real));
        let edge = if s.scaled { place } else { blur };
        let more = |v: (f64, f64)| (v.0 * zoom, v.1 * zoom);
        self.size = size;
        self.place = place;
        self.text = place.1 * zoom;
        self.across = place.0 / place.1;
        self.edge = more(edge);
        self.blur = more(blur);
    }
}

/// 一个字，或者一幅画。
struct Glyph {
    look: usize,
    sign: char,
    face: Option<Arc<Face>>,
    /// 字形编号和偏移（像素）。
    ids: Vec<(u32, f64, f64)>,
    drawing: Option<BezPath>,
    /// 字体单位变成像素。
    scale: (f64, f64),
    /// 要不要自己加粗、弄斜。
    fake: (bool, bool),
    /// 竖排的字，转过来放。
    upright: bool,
    step: f64,
    gap: f64,
    /// 墨迹从哪里到哪里，断行时看的是它。
    ink: (f64, f64),
    up: f64,
    down: f64,
    level: Level,
    /// 从它起另起一行：1 是放不下，2 是写明的。
    breaks: u8,
    skip: bool,
    /// 样子或者卡拉OK变了，从它起是新的一段。
    run: bool,
    song: Song,
    /// 这一段唱过了多宽；还没唱是负无穷，唱完是正无穷。
    sung: f64,
    x: f64,
    y: f64,
}

impl Glyph {
    fn wide(&self) -> f64 {
        self.step + self.gap
    }

    fn space(&self) -> bool {
        matches!(self.sign, ' ' | '\n')
    }
}

/// 一段样子相同的字，画出来的轮廓，都已经在画面上的位置。
pub struct Run {
    pub look: Look,
    pub fill: BezPath,
    /// 边、底框。
    pub edge: BezPath,
    /// 底框不把字挖掉。
    pub boxed: bool,
    pub song: Song,
    /// 唱到画面上哪个位置。
    pub sung: f64,
}

pub struct Laid {
    pub runs: Vec<Run>,
    /// 占着画面的哪里，别的句子要让开。
    pub rect: Rect,
    /// 自己没有指定位置，被挡住了会让。
    pub yields: bool,
    /// 挡住了往下让，不然往上。
    pub downwards: bool,
    /// 滚动的只在这一段高度里看得见。
    pub band: Option<(f64, f64)>,
}

const KANA: std::ops::RangeInclusive<char> = '\u{3041}'..='\u{30ff}';

/// 跟着前一个字走的：组合符号、变体选择符、连字符。
fn follows(c: char) -> bool {
    is_mark(c)
        || matches!(c, '\u{200c}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0100}'..='\u{e01ef}')
}

pub fn lay(script: &Script, e: &Event, line: &Line, faces: &Faces, st: &Stage) -> Option<Laid> {
    let mut g = glyphs(script, line, faces, st);
    if g.is_empty() {
        return None;
    }
    let style = &script.styles[e.style];
    let margin = |i: usize| {
        if e.margins[i] != 0.0 {
            e.margins[i]
        } else {
            style.margins[i]
        }
    };
    let (left, right) = (margin(0) * st.place.0, margin(1) * st.place.0);
    let room = st.size.0 - left - right;
    // 先照书写的顺序排成一长条，好断行、算唱到哪里。
    let mut x = 0.0;
    for c in &mut g {
        c.x = x;
        x += c.wide();
    }
    wrap(&mut g, line.wrap, room);
    trim(&mut g);
    sing(line, &mut g);
    let col = (line.align - 1) % 3;
    let row = (line.align - 1) / 3;
    let lines = settle(&mut g, col, room);
    let height: f64 = lines.iter().map(|(a, d)| a + d).sum();
    let first = lines[0].0;
    // 整句的外框：第一行的基线是 0。
    let seen = || g.iter().filter(|c| !c.skip);
    let (x0, x1) = seen().fold((f64::MAX, f64::MIN), |(a, b), c| {
        (a.min(c.x), b.max(c.x + c.wide()))
    });
    let (x0, x1) = if x0 > x1 { (0.0, 0.0) } else { (x0, x1) };
    let (y0, y1) = (-first, height - first);
    let base = (
        [x0, (x0 + x1) / 2.0, x1][usize::from(col)],
        [y1, (y0 + y1) / 2.0, y0][usize::from(row)],
    );
    let mut at = match line.pos {
        Some(p) => (p.0 * st.place.0 - base.0, p.1 * st.place.1 - base.1),
        None => {
            let v = margin(2) * st.place.1;
            let y = match row {
                2 => v + first,
                1 => st.size.1 / 2.0 - (y0 + y1) / 2.0,
                _ => st.size.1 - v.max(st.covered) - height + first,
            };
            (left, y)
        }
    };
    let mut band = None;
    match line.scroll {
        Some(Scroll::Across(d, true)) => at.0 = d * st.place.0 - x1,
        Some(Scroll::Across(d, false)) => at.0 = st.size.0 - d * st.place.0 - x0,
        Some(Scroll::Along(d, a, b, down)) => {
            at.1 = if down {
                (a + d) * st.place.1 - y1
            } else {
                (b - d) * st.place.1 - y0
            };
            band = Some((a * st.place.1, b * st.place.1));
        }
        None => {}
    }
    slope(line, &mut g);
    let centre = match line.origin {
        Some(o) => (o.0 * st.place.0, o.1 * st.place.1),
        None => (at.0 + base.0, at.1 + base.1),
    };
    let seen = || g.iter().filter(|c| !c.skip);
    let widest = |f: fn(&Look) -> f64| seen().map(|c| f(&line.looks[c.look])).fold(0.0, f64::max);
    let edge = (
        widest(|l| l.outline.0) * st.edge.0,
        widest(|l| l.outline.1) * st.edge.1,
    );
    let rect = Rect::new(
        at.0 + x0 - edge.0,
        at.1 + y0 - edge.1,
        at.0 + x1 + edge.0,
        at.1 + y1 + edge.1,
    );
    Some(Laid {
        runs: runs(line, &g, st, at, centre, rect),
        rect,
        yields: line.pos.is_none() && line.scroll.is_none(),
        downwards: row > 0,
        band,
    })
}

/// 排成字形，还没有位置。
fn glyphs(script: &Script, line: &Line, faces: &Faces, st: &Stage) -> Vec<Glyph> {
    let signs: Vec<char> = line
        .bits
        .iter()
        .map(|b| match b.what {
            What::Char(c) => c,
            What::Drawing(_) => '\u{fffc}',
        })
        .collect();
    let japanese = signs.iter().any(|c| KANA.contains(c));
    // 样式写明的编码说得出是哪里的字；有假名的一定是日文。
    let han = |l: &Look| match l.encoding {
        _ if japanese => Han::Japanese,
        128 => Han::Japanese,
        129 => Han::Korean,
        136 => Han::Traditional,
        _ => Han::Simplified,
    };
    let levels = levels(line, &signs);
    let mut before: Option<(usize, Arc<Face>)> = None;
    let mut out: Vec<Glyph> = Vec::with_capacity(signs.len());
    for (i, b) in line.bits.iter().enumerate() {
        let l = &line.looks[b.look];
        let mut g = Glyph {
            look: b.look,
            sign: signs[i],
            face: None,
            ids: Vec::new(),
            drawing: None,
            scale: (0.0, 0.0),
            fake: (false, false),
            upright: false,
            step: 0.0,
            gap: 0.0,
            ink: (0.0, 0.0),
            up: 0.0,
            down: 0.0,
            level: levels[i],
            breaks: 0,
            skip: false,
            run: i == 0,
            song: b.beat.song,
            sung: 0.0,
            x: 0.0,
            y: 0.0,
        };
        if let What::Drawing(d) = &b.what {
            let deep = 0.5f64.powi(l.draw as i32 - 1);
            let k = (
                deep * l.scale.0 * st.text * st.across,
                deep * l.scale.1 * st.text,
            );
            let mut p = drawing(d);
            p.apply_affine(Affine::scale_non_uniform(k.0, k.1));
            let b = p.control_box();
            g.ink = (b.x0, b.x1);
            let drop = l.drop * k.1;
            g.step = b.width();
            g.up = b.height() - drop;
            g.down = drop;
            p.apply_affine(Affine::translate((0.0, -g.up)));
            g.drawing = Some(p);
            before = None;
        } else {
            let named = faces
                .named(&l.font, l.bold, l.italic)
                .or_else(|| faces.named("Arial", l.bold, l.italic));
            let face = match &before {
                Some((n, f)) if follows(signs[i]) && *n == b.look => Some(Arc::clone(f)),
                _ => {
                    // 音调跟在字母后面单独写的，照合起来的那个字母挑字体。
                    let next = line.bits[i + 1..].iter().zip(&signs[i + 1..]);
                    let marks = next
                        .take_while(|(n, c)| n.look == b.look && is_mark(**c))
                        .map(|(_, c)| *c);
                    let one = specular_marks::whole([signs[i]].into_iter().chain(marks));
                    let find = |c| faces.for_char(named.as_ref(), c, l.bold, l.italic, han(l));
                    one.and_then(find).or_else(|| find(signs[i]))
                }
            };
            if let Some(f) = face.or(named) {
                let k = l.size * st.text / (f.up + f.down);
                g.scale = (k * l.scale.0 * st.wide, k * l.scale.1);
                (g.up, g.down) = (f.up * g.scale.1, f.down * g.scale.1);
                g.fake = f.fake(l.bold, l.italic);
                g.upright = l.font.trim_start().starts_with('@') && signs[i] >= '\u{2f1}';
                before = Some((b.look, Arc::clone(&f)));
                g.face = Some(f);
            }
            g.gap = l.spacing * l.scale.0 * st.text * st.across;
        }
        out.push(g);
    }
    shape(script, line, &mut out);
    starts(line, &mut out);
    out
}

/// 从右往左写的文字（阿拉伯文、希伯来文）混在里面时，每个字的层次。
fn levels(line: &Line, signs: &[char]) -> Vec<Level> {
    if signs
        .iter()
        .all(|c| *c < '\u{590}' || KANA.contains(c) || ('\u{2e80}'..'\u{fb00}').contains(c))
    {
        return vec![Level::ltr(); signs.len()];
    }
    let text: String = signs.iter().collect();
    let auto = line.looks.first().is_some_and(|l| l.encoding == -1);
    let info = BidiInfo::new(&text, (!auto).then(Level::ltr));
    text.char_indices().map(|(i, _)| info.levels[i]).collect()
}

/// 同一种字体、同一个方向的连着的字一起排：连笔、合字、音调符号。
fn shape(script: &Script, line: &Line, g: &mut [Glyph]) {
    let same = |a: &Glyph, b: &Glyph| {
        let (l, m) = (&line.looks[a.look], &line.looks[b.look]);
        let face = match (&a.face, &b.face) {
            (Some(x), Some(y)) => Arc::ptr_eq(x, y),
            _ => false,
        };
        face && a.level == b.level
            && a.scale == b.scale
            && a.gap == b.gap
            && a.upright == b.upright
            && l.italic == m.italic
            && l.bold == m.bold
            && a.sign != '\n'
            && b.sign != '\n'
    };
    let mut from = 0;
    while from < g.len() {
        let mut to = from + 1;
        while to < g.len() && same(&g[to - 1], &g[to]) {
            to += 1;
        }
        let run = &mut g[from..to];
        from = to;
        if run[0].sign == '\n' {
            continue;
        }
        let Some(face) = run[0].face.clone() else {
            continue;
        };
        let signs: Vec<char> = run.iter().map(|c| c.sign).collect();
        let k = run[0].scale;
        let shaped = face.shape(
            &signs,
            run[0].level.is_rtl(),
            script.kerning,
            run[0].gap == 0.0,
            run[0].upright,
        );
        for s in shaped {
            let Some(c) = run.get_mut(s.cluster) else {
                continue;
            };
            let at = c.step + s.shift.0 * k.0;
            let ink = face.outline(s.id).control_box();
            if ink.width() > 0.0 {
                let (a, b) = (at + ink.x0 * k.0, at + ink.x1 * k.0);
                c.ink = if c.ink == (0.0, 0.0) {
                    (a, b)
                } else {
                    (c.ink.0.min(a), c.ink.1.max(b))
                };
            }
            c.ids.push((s.id, at, -s.shift.1 * k.1));
            c.step += if c.upright {
                face.em * k.0
            } else {
                s.step * k.0
            };
        }
    }
}

/// 从哪些字起是新的一段。
fn starts(line: &Line, g: &mut [Glyph]) {
    let mut song = Song::None;
    for i in 0..g.len() {
        let beat = line.bits[i].beat;
        let new = i == 0
            || beat.long != 0
            || beat.song != Song::None && beat.song != song
            || g[i].drawing.is_some()
            || g[i - 1].drawing.is_some()
            || g[i].look != g[i - 1].look;
        g[i].run = new;
        if beat.song != Song::None {
            song = beat.song;
        }
    }
}

/// 太长的行断开：只在空格的地方断。
fn wrap(g: &mut [Glyph], style: u8, room: f64) {
    let (mut start, mut space) = (0, None);
    let mut i = 0;
    while i < g.len() {
        let end = g[i].x + g[i].ink.1 - g[start].x - g[start].ink.0;
        let cut = if g[i].sign == '\n' {
            Some((i, 2))
        } else if g[i].sign == ' ' {
            space = Some(i);
            None
        } else if end >= room && style != 2 {
            space.map(|s| (s, 1))
        } else {
            None
        };
        if let Some((at, kind)) = cut
            && at + 1 < g.len()
        {
            g[at + 1].breaks = kind;
            start = at + 1;
            space = None;
        }
        i += 1;
    }
    // 自动断开的行尽量一样长。
    while style != 1 && even(g) {}
}

/// 把上一行最后一个词挪到下一行，更匀称就挪。
fn even(g: &mut [Glyph]) -> bool {
    let mut heads: Vec<usize> = (0..g.len())
        .filter(|&i| i == 0 || g[i].breaks > 0)
        .collect();
    heads.push(g.len());
    let mut moved = false;
    for h in heads.windows(3) {
        let (a, b, c) = (h[0], h[1], h[2]);
        if g[b].breaks != 1 {
            continue;
        }
        let mut w = b - 1;
        while w > a && g[w].sign == ' ' {
            w -= 1;
        }
        while w > a && g[w].sign != ' ' {
            w -= 1;
        }
        let mut e = w;
        while e > a && g[e].sign == ' ' {
            e -= 1;
        }
        if g[w].sign == ' ' {
            w += 1;
        }
        let long = |from: usize, last: usize| g[last].x + g[last].ink.1 - g[from].x - g[from].ink.0;
        let old = (long(a, b - 1) - long(b, c - 1)).abs();
        let new = (long(a, e) - long(w, c - 1)).abs();
        if new < old && w > 0 && w != b {
            g[w].breaks = 1;
            g[b].breaks = 0;
            moved = true;
            break;
        }
    }
    moved
}

/// 每行头尾的空格不占地方。
fn trim(g: &mut [Glyph]) {
    let mut from = 0;
    while from < g.len() {
        let mut to = from + 1;
        while to < g.len() && g[to].breaks == 0 {
            to += 1;
        }
        let line = &mut g[from..to];
        line.iter_mut()
            .take_while(|c| c.space())
            .for_each(|c| c.skip = true);
        line.iter_mut()
            .rev()
            .take_while(|c| c.space())
            .for_each(|c| c.skip = true);
        if let Some(c) = line.iter_mut().find(|c| !c.skip) {
            c.run = true;
        }
        line[0].run = true;
        from = to;
    }
}

/// 卡拉OK唱到了哪里。此刻的时间已经在 `line` 里。
fn sing(line: &Line, g: &mut [Glyph]) {
    let mut song = Song::None;
    let (mut clock, mut reset, mut skipped) = (0, false, 0);
    let mut from = 0;
    while from < g.len() {
        let mut to = from + 1;
        while to < g.len() && !g[to].run {
            if line.bits[to].beat.reset {
                reset = true;
                skipped = 0;
            }
            skipped += line.bits[to].beat.skip;
            to += 1;
        }
        let beat = line.bits[from].beat;
        if beat.song != Song::None {
            song = beat.song;
        }
        if song == Song::None {
            from = to;
            continue;
        }
        if beat.reset {
            clock = 0;
        }
        let start = clock + beat.skip;
        let mut end = start + beat.long;
        clock = if reset { skipped } else { end + skipped };
        (reset, skipped) = (false, 0);
        if song != Song::Fill {
            end = start;
        }
        let now = line.now;
        let sung = if now < start {
            f64::NEG_INFINITY
        } else if now >= end {
            f64::INFINITY
        } else {
            let run = &g[from..to];
            let first = run.iter().find(|c| !c.skip).unwrap_or(&run[0]);
            let last = run.iter().rfind(|c| !c.skip).unwrap_or(&run[0]);
            let k = (now - start) as f64 / (end - start) as f64;
            // 倒着写的从右往左唱。
            let back = line.looks[first.look].backwards();
            (last.x + last.wide() - first.x) * if back { 1.0 - k } else { k }
        };
        for c in &mut g[from..to] {
            c.song = song;
            c.sung = sung;
        }
        from = to;
    }
}

/// 每行照显示的顺序放好，左右对齐；返回每行基线上下的高。
fn settle(g: &mut [Glyph], col: u8, room: f64) -> Vec<(f64, f64)> {
    let mut lines = Vec::new();
    let mut from = 0;
    let mut y = 0.0;
    while from < g.len() {
        let mut to = from + 1;
        while to < g.len() && g[to].breaks == 0 {
            to += 1;
        }
        let line = &mut g[from..to];
        // 行首行尾的空格不算高度，除非整行都是空格。
        let empty = line.iter().all(|c| c.skip);
        let tall = |f: fn(&Glyph) -> f64| {
            line.iter()
                .filter(|c| empty || !c.skip)
                .map(f)
                .fold(0.0, f64::max)
        };
        let mut size = (tall(|c| c.up), tall(|c| c.down));
        if empty && line.iter().all(|c| c.sign == '\n') {
            size = (size.0 / 2.0, size.1 / 2.0);
        }
        let levels: Vec<Level> = line.iter().map(|c| c.level).collect();
        let order = BidiInfo::reorder_visual(&levels);
        let wide: f64 = line.iter().filter(|c| !c.skip).map(Glyph::wide).sum();
        let mut x = match col {
            0 => 0.0,
            1 => (room - wide) / 2.0,
            _ => room - wide,
        };
        if let Some((_, down)) = lines.last() {
            y += down + size.0;
        }
        for i in order {
            let c = &mut line[i];
            (c.x, c.y) = (x, y);
            if !c.skip {
                x += c.wide();
            }
        }
        lines.push(size);
        from = to;
    }
    lines
}

/// 竖着斜切（`\fay`）时，一段里的字一个比一个高。
fn slope(line: &Line, g: &mut [Glyph]) {
    let mut off = 0.0;
    for c in g.iter_mut() {
        if c.run || c.breaks > 0 {
            off = 0.0;
        }
        let l = &line.looks[c.look];
        if c.skip || l.shear.1 == 0.0 || l.scale.0 <= 0.0 {
            continue;
        }
        c.y += off;
        off += l.shear.1 * l.scale.1 / l.scale.0 * c.wide();
    }
}

/// 转、斜切、透视：字的局部坐标变成画面上的位置。
struct Turn {
    at: (f64, f64),
    centre: (f64, f64),
    wide: f64,
    shear: (f64, f64),
    up: f64,
    sin: [f64; 3],
    cos: [f64; 3],
    far: f64,
    flat: bool,
}

impl Turn {
    fn new(l: &Look, g: &Glyph, at: (f64, f64), centre: (f64, f64), st: &Stage) -> Turn {
        let a = l.turn.map(f64::to_radians);
        let (x, y) = l.scale;
        let ratio = |v: f64, k: f64| if v == 0.0 { 0.0 } else { v * k };
        let shear = (
            ratio(l.shear.0, if y > 0.0 { x / y } else { 0.0 }),
            ratio(l.shear.1, if x > 0.0 { y / x } else { 0.0 }),
        );
        Turn {
            at: (at.0 + g.x, at.1 + g.y),
            // 影子偏多少，圆心也偏多少：老播放器就是这样转的。
            centre: (
                centre.0 - l.shadow.0 * st.edge.0,
                centre.1 - l.shadow.1 * st.edge.1,
            ),
            wide: st.wide,
            shear,
            up: g.up,
            sin: [-a[0].sin(), a[1].sin(), -a[2].sin()],
            cos: a.map(f64::cos),
            far: 312.5 * st.blur.1,
            flat: a.iter().all(|a| *a == 0.0) && shear == (0.0, 0.0),
        }
    }

    fn point(&self, p: Point) -> Point {
        if self.flat {
            return Point::new(p.x + self.at.0, p.y + self.at.1);
        }
        let px = p.x / self.wide;
        let x = px + self.shear.0 * (p.y + self.up) + (self.at.0 - self.centre.0) / self.wide;
        let y = p.y + self.shear.1 * px + self.at.1 - self.centre.1;
        let (x2, y2) = (
            x * self.cos[2] - y * self.sin[2],
            x * self.sin[2] + y * self.cos[2],
        );
        let (y3, z3) = (y2 * self.cos[0], y2 * self.sin[0]);
        let (x4, z4) = (
            x2 * self.cos[1] - z3 * self.sin[1],
            x2 * self.sin[1] + z3 * self.cos[1],
        );
        let k = self.far / (z4 + self.far).max(self.far * 0.05);
        Point::new(x4 * k * self.wide + self.centre.0, y3 * k + self.centre.1)
    }

    fn path(&self, p: &BezPath, to: &mut BezPath) {
        // 数字写得离谱的不画。
        if !sane(p) {
            return;
        }
        let from = to.elements().len();
        for e in p.elements() {
            to.push(match *e {
                PathEl::MoveTo(a) => PathEl::MoveTo(self.point(a)),
                PathEl::LineTo(a) => PathEl::LineTo(self.point(a)),
                PathEl::QuadTo(a, b) => PathEl::QuadTo(self.point(a), self.point(b)),
                PathEl::CurveTo(a, b, c) => {
                    PathEl::CurveTo(self.point(a), self.point(b), self.point(c))
                }
                PathEl::ClosePath => PathEl::ClosePath,
            });
        }
        let new = BezPath::from_vec(to.elements()[from..].to_vec());
        if !sane(&new) {
            to.truncate(from);
        }
    }
}

/// 大小还说得过去：再大的屏幕也用不着这么大的字。
fn sane(p: &BezPath) -> bool {
    let b = p.control_box();
    [b.x0, b.y0, b.x1, b.y1]
        .iter()
        .all(|v| v.is_finite() && v.abs() < 1e6)
}

fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
    Rect::new(x0, y0, x1, y1).to_path(0.1)
}

/// 一个字的轮廓，原点在它的基线开头。
fn outline(g: &Glyph, l: &Look) -> BezPath {
    if let Some(d) = &g.drawing {
        return d.clone();
    }
    let mut p = BezPath::new();
    let Some(f) = &g.face else { return p };
    let k = g.scale;
    for &(id, x, y) in &g.ids {
        let o = f.outline(id);
        if o.elements().is_empty() {
            continue;
        }
        let mut t = Affine::IDENTITY;
        if g.fake.1 {
            t = Affine::new([1.0, 0.0, -0.34, 1.0, 0.0, 0.0]) * t;
        }
        if g.upright {
            // 竖排的字先逆时针转一个直角，整句再转回来就是竖着写。
            t = Affine::translate((f.em + f.sink, -f.sink))
                * Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, 0.0])
                * t;
        }
        let mut o = t * &*o;
        if g.fake.0 {
            // 四周加粗六十四分之一个字，左边和底边不动。
            let more = f.em / 64.0;
            let s = stroke(
                o.elements().iter().copied(),
                &Stroke::new(more),
                &Default::default(),
                2.0,
            );
            o.extend(same_way(&o, s));
            o.apply_affine(Affine::translate((more / 2.0, -more / 2.0)));
        }
        p.extend(Affine::translate((x, y)) * Affine::scale_non_uniform(k.0, k.1) * o);
    }
    let wide = g.step;
    if l.underline && f.underline.0 <= 0.0 && f.underline.1 > 0.0 {
        let (at, half) = (-f.underline.0 * k.1, f.underline.1 * k.1 / 2.0);
        p.extend(same_way(&p, block(0.0, at - half, wide, at + half)));
    }
    if l.strike && f.strike.0 >= 0.0 && f.strike.1 > 0.0 {
        let (at, half) = (-f.strike.0 * k.1, f.strike.1 * k.1 / 2.0);
        p.extend(same_way(&p, block(0.0, at - half, wide, at + half)));
    }
    p
}

/// 叠上去的轮廓和原来的转同一个方向，不然重叠的地方会互相抵消。
fn same_way(a: &BezPath, b: BezPath) -> BezPath {
    if a.area() * b.area() < 0.0 {
        b.reverse_subpaths()
    } else {
        b
    }
}

/// 四周加一圈边。横竖不一样宽时先拉成一样的。
fn edge(p: &BezPath, x: f64, y: f64) -> BezPath {
    let w = x.max(y);
    if w <= 0.0 || p.elements().is_empty() {
        return BezPath::new();
    }
    let k = ((x / w).max(0.02), (y / w).max(0.02));
    let q = Affine::scale_non_uniform(1.0 / k.0, 1.0 / k.1) * p;
    let mut closed = BezPath::new();
    for (i, e) in q.elements().iter().enumerate() {
        if matches!(e, PathEl::MoveTo(_))
            && i > 0
            && !matches!(q.elements()[i - 1], PathEl::ClosePath)
        {
            closed.push(PathEl::ClosePath);
        }
        closed.push(*e);
    }
    if !matches!(closed.elements().last(), Some(PathEl::ClosePath)) {
        closed.push(PathEl::ClosePath);
    }
    let s = stroke(
        closed.elements().iter().copied(),
        &Stroke::new(2.0 * w),
        &Default::default(),
        0.05,
    );
    Affine::scale_non_uniform(k.0, k.1) * s
}

fn runs(
    line: &Line,
    g: &[Glyph],
    st: &Stage,
    at: (f64, f64),
    centre: (f64, f64),
    whole: Rect,
) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    // 整句一个底框。
    let l = &line.looks[0];
    if l.border == 4 {
        let more = (
            l.shadow.0.max(0.0) * st.edge.0,
            l.shadow.1.max(0.0) * st.edge.1,
        );
        let mut look = l.clone();
        look.colours[2] = look.colours[3];
        look.shadow = (0.0, 0.0);
        (look.blur, look.soft) = (0.0, 0.0);
        out.push(Run {
            look,
            fill: BezPath::new(),
            edge: whole.inflate(more.0, more.1).to_path(0.1),
            boxed: true,
            song: Song::None,
            sung: 0.0,
        });
    }
    let mut open = false;
    for c in g {
        open &= !c.run && c.breaks == 0;
        if c.skip || c.scale == (0.0, 0.0) && c.drawing.is_none() {
            continue;
        }
        let l = &line.looks[c.look];
        if l.scale.0 <= 0.0 || l.scale.1 <= 0.0 {
            continue;
        }
        if !open {
            let mut look = l.clone();
            if look.border == 4 {
                look.shadow = (0.0, 0.0);
            }
            out.push(Run {
                look,
                fill: BezPath::new(),
                edge: BezPath::new(),
                boxed: l.border == 3,
                song: c.song,
                sung: c.sung,
            });
            open = true;
        }
        let Some(run) = out.last_mut() else { continue };
        let turn = Turn::new(l, c, at, centre, st);
        let p = outline(c, l);
        turn.path(&p, &mut run.fill);
        if !sane(&p) {
            continue;
        }
        let widest = 2.0 * st.size.0.max(st.size.1);
        let (x, y) = (
            (l.outline.0 * st.edge.0).min(widest),
            (l.outline.1 * st.edge.1).min(widest),
        );
        if l.border == 3 {
            if x > 0.0 || y > 0.0 {
                let b = block(-x, -c.up - y, c.wide() + x, c.down + y);
                turn.path(&b, &mut run.edge);
            }
        } else {
            turn.path(&edge(&p, x, y), &mut run.edge);
        }
    }
    // 从墨迹的最左边量起。
    for r in &mut out {
        r.sung += r.fill.control_box().x0;
    }
    out
}

/// `\p` 画图和 `\clip` 剪出的形状。
pub fn drawing(s: &str) -> BezPath {
    let mut p = BezPath::new();
    let mut open = false;
    let mut pen = Point::ZERO;
    // 命令，和跟着它的点。
    let mut parts: Vec<(char, Vec<Point>)> = Vec::new();
    let mut half: Option<f64> = None;
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_alphabetic() {
            parts.push((c.to_ascii_lowercase(), Vec::new()));
            half = None;
            rest = &rest[1..];
        } else if c.is_ascii_digit() || matches!(c, '-' | '+' | '.') {
            let v = super::script::real(rest);
            let used = rest[1..]
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .map_or(rest.len(), |i| i + 1);
            rest = &rest[used..];
            match (half.take(), parts.last_mut()) {
                (Some(x), Some((_, v2))) => v2.push(Point::new(x, v)),
                _ => half = Some(v),
            }
        } else {
            rest = &rest[c.len_utf8()..];
        }
    }
    let line_to = |p: &mut BezPath, open: &mut bool, pen: Point, to: Point| {
        if !*open {
            p.move_to(pen);
            *open = true;
        }
        p.line_to(to);
    };
    let mut i = 0;
    while i < parts.len() {
        let (c, v) = &parts[i];
        i += 1;
        match c {
            'm' | 'n' => {
                for q in v {
                    if open {
                        p.close_path();
                        open = false;
                    }
                    pen = *q;
                }
            }
            'l' => {
                for q in v {
                    line_to(&mut p, &mut open, pen, *q);
                    pen = *q;
                }
            }
            'b' => {
                for q in v.chunks_exact(3) {
                    if !open {
                        p.move_to(pen);
                        open = true;
                    }
                    p.curve_to(q[0], q[1], q[2]);
                    pen = q[2];
                }
            }
            's' => {
                // 后面接着的 p 是同一条曲线，c 是首尾相接。
                let mut all = vec![pen];
                all.extend(v);
                while let Some((c, v)) = parts.get(i) {
                    match c {
                        'p' => all.extend(v),
                        'c' => {
                            let head: Vec<Point> = all.iter().copied().take(3).collect();
                            all.extend(head);
                        }
                        _ => break,
                    }
                    i += 1;
                }
                for q in all.windows(4) {
                    let mean = |a: Point, b: Point, k: f64| a + (b - a) * k;
                    let (c1, c2) = (mean(q[1], q[2], 1.0 / 3.0), mean(q[1], q[2], 2.0 / 3.0));
                    let start = mean(mean(q[0], q[1], 2.0 / 3.0), c1, 0.5);
                    let end = mean(c2, mean(q[2], q[3], 1.0 / 3.0), 0.5);
                    if !open {
                        p.move_to(start);
                        open = true;
                    }
                    p.curve_to(c1, c2, end);
                }
                if let Some(q) = all.last() {
                    pen = *q;
                }
            }
            _ => {}
        }
    }
    if open {
        p.close_path();
    }
    p
}
