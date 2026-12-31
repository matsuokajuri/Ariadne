//! 一卷纸：很多页接着排，窗口露出哪一段。纯计算，单位是逻辑像素。
//!
//! 位置记成“第几页、页内多少”，不记离开头多远：几千页的文档不用先量完每一页，
//! 前面的页后来才知道有多高，正看着的地方也不会跳。

/// 怎么翻。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// 一页接一页往下滚。
    Scroll,
    /// 一次一页。
    Page,
    /// 两页并排。
    Spread,
}

/// 多大。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    Width,
    Page,
    Free(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub page: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 版式里不随操作变的那些。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// 上下两页隔多远。
    pub gap: f32,
    /// 纸离窗口边多远。
    pub pad: f32,
    /// 并排的两页隔多远。
    pub gutter: f32,
    /// 适合宽度时最多放到几倍，再大字就太大了。
    pub cap: f32,
    /// 靠左放，内容少的也从最上面开始（代码）。
    pub corner: bool,
}

/// 对开时，这一页是一对里的哪一页。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    First,
    Second,
    Alone,
}

/// 对开时怎么配对。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pairs {
    /// 从右往左翻：先看右边那页。
    pub leftward: bool,
    /// 照书说的配，不是从头两页两页地配。没说的：封面和跨两页的大图自己占一屏。
    pub by_book: bool,
    pub halves: Vec<Option<Half>>,
}

pub struct Strip {
    /// 每页在 100% 时多大。
    pub sizes: Vec<(f32, f32)>,
    pub flow: Flow,
    pub fit: Fit,
    pub frame: Frame,
    pub win: (f32, f32),
    /// 窗口四边以外还看得见多少：左、上、右、下。那里是标题栏、侧栏这些玻璃，内容从底下过。
    pub past: [f32; 4],
    /// 一个逻辑像素有几个物理像素：位置都落在物理像素上，字才不糊。
    pub unit: f32,
    pairs: Pairs,
    /// 对开的每一屏从哪页开始；空的就是两页两页地配。
    starts: Vec<u32>,
    /// 窗口的上边在哪一页（并排时是左边那页）往下多少。
    at: u32,
    off: f32,
    /// 页比窗口宽时，往右挪了多少。
    dx: f32,
}

pub const LEAST: f32 = 0.1;
/// 离窗口的边不到这么远，算没露出来。
const EDGE: f32 = 24.0;
pub const MOST: f32 = 32.0;

impl Strip {
    pub fn new(sizes: Vec<(f32, f32)>, flow: Flow, fit: Fit, frame: Frame) -> Strip {
        Strip {
            sizes,
            flow,
            fit,
            frame,
            win: (1.0, 1.0),
            past: [0.0; 4],
            unit: 1.0,
            pairs: Pairs::default(),
            starts: Vec::new(),
            at: 0,
            off: f32::MIN,
            // 窗口多大还不知道，先记成最左边。
            dx: if frame.corner { -1e9 } else { 0.0 },
        }
    }

    pub fn count(&self) -> u32 {
        self.sizes.len() as u32
    }

    pub fn set_pairs(&mut self, pairs: Pairs) {
        self.pairs = pairs;
        self.pair();
    }

    /// 按左右键时，往左是不是往后翻。
    pub fn leftward(&self) -> bool {
        self.pairs.leftward && self.flow != Flow::Scroll
    }

    fn pair(&mut self) {
        self.starts.clear();
        if !self.pairs.by_book {
            return;
        }
        let half = |p: usize| {
            self.pairs.halves.get(p).copied().flatten().or_else(|| {
                let (w, h) = self.sizes[p];
                (p == 0 || w > h * 1.1).then_some(Half::Alone)
            })
        };
        let mut p = 0;
        while p < self.sizes.len() {
            self.starts.push(p as u32);
            let single = matches!(half(p), Some(Half::Alone | Half::Second))
                || p + 1 < self.sizes.len()
                    && matches!(half(p + 1), Some(Half::Alone | Half::First));
            p += if single { 1 } else { 2 };
        }
    }

    fn last_row(&self) -> u32 {
        self.row(self.count().saturating_sub(1))
    }

    /// 这一页所在那一排的头一页。
    fn row(&self, page: u32) -> u32 {
        match self.flow {
            Flow::Spread if self.starts.is_empty() => page & !1,
            Flow::Spread => {
                let k = self.starts.partition_point(|s| *s <= page);
                self.starts[k.max(1) - 1]
            }
            _ => page,
        }
    }

    /// 从 `row` 开始的这一排有几页。
    fn step(&self, row: u32) -> u32 {
        match self.flow {
            Flow::Spread if self.starts.is_empty() => 2,
            Flow::Spread => {
                let k = self.starts.partition_point(|s| *s <= row);
                self.starts.get(k).copied().unwrap_or(self.count()) - row
            }
            _ => 1,
        }
    }

    /// 第几排，和一共多少排。
    fn rows(&self) -> (u32, u32) {
        match self.flow {
            Flow::Spread if self.starts.is_empty() => (self.at / 2, self.last_row() / 2 + 1),
            Flow::Spread => {
                let k = self.starts.partition_point(|s| *s <= self.at);
                (k.max(1) as u32 - 1, self.starts.len() as u32)
            }
            _ => (self.at, self.count()),
        }
    }

    fn pages_of(&self, row: u32) -> std::ops::Range<u32> {
        row..(row + self.step(row)).min(self.count())
    }

    /// 此刻看的这一屏，只有一页放在正中间。
    pub fn alone(&self) -> bool {
        self.sizes.is_empty() || self.centred(self.at)
    }

    /// 自己占一屏，放在正中间的。
    fn centred(&self, row: u32) -> bool {
        self.flow != Flow::Spread || !self.starts.is_empty() && self.step(row) == 1
    }

    /// 一排在 100% 时多大。
    fn natural(&self, row: u32) -> (f32, f32) {
        let mut it = self.pages_of(row).map(|p| self.sizes[p as usize]);
        let first = it.next().unwrap_or((1.0, 1.0));
        let (mut w, mut h) = first;
        // 落单的那一页也按两页宽算，翻到最后大小不变。
        let other = it.next().unwrap_or(first);
        if !self.centred(row) {
            w += other.0;
            h = h.max(other.1);
        }
        (w.max(1.0), h.max(1.0))
    }

    /// 这一排此刻放大几倍。
    pub fn zoom_of(&self, row: u32) -> f32 {
        let (w, h) = self.natural(row);
        let gutter = if self.centred(row) {
            0.0
        } else {
            self.frame.gutter
        };
        let kw = (self.win.0 - 2.0 * self.frame.pad - gutter).max(40.0) / w;
        let kh = (self.win.1 - 2.0 * self.frame.pad).max(40.0) / h;
        match self.fit {
            Fit::Free(z) => z,
            Fit::Width => kw.min(self.frame.cap),
            Fit::Page => kw.min(kh),
        }
        .clamp(0.01, MOST)
    }

    pub fn zoom(&self) -> f32 {
        self.zoom_of(self.at.min(self.last_row()))
    }

    fn snap(&self, v: f32) -> f32 {
        (v * self.unit).round() / self.unit
    }

    /// 一页此刻多大，物理像素的整数倍。
    pub fn size(&self, page: u32) -> (f32, f32) {
        let z = self.zoom_of(self.row(page));
        let (w, h) = self.sizes[page as usize];
        let least = 1.0 / self.unit;
        (self.snap(w * z).max(least), self.snap(h * z).max(least))
    }

    fn height(&self, row: u32) -> f32 {
        self.pages_of(row)
            .map(|p| self.size(p).1)
            .fold(0.0, f32::max)
    }

    fn width(&self, row: u32) -> f32 {
        let one = self.pages_of(row).map(|p| self.size(p).0).sum::<f32>();
        if !self.centred(row) {
            let alone = self.pages_of(row).len() == 1;
            self.frame.gutter + if alone { one * 2.0 } else { one }
        } else {
            one
        }
    }

    fn advance(&self, row: u32) -> f32 {
        self.height(row) + self.frame.gap
    }

    /// 最多能滚到哪儿：最后一页的底边停在窗口底边上面一点。整卷比窗口短时是居中的位置。
    fn bottom(&self) -> (u32, f32) {
        let need = self.win.1 - self.frame.pad;
        let mut row = self.last_row();
        let mut sum = self.height(row);
        loop {
            if sum >= need {
                return (row, sum - need);
            }
            if row == 0 {
                let spare = if self.frame.corner {
                    self.frame.pad
                } else {
                    ((self.win.1 - sum) / 2.0).max(self.frame.pad)
                };
                return (0, -spare);
            }
            row = self.row(row - 1);
            sum += self.advance(row);
        }
    }

    /// 走过了头的拉回来。
    fn settle(&mut self) {
        if self.sizes.is_empty() {
            return;
        }
        self.at = self.row(self.at.min(self.count() - 1));
        if self.flow != Flow::Scroll {
            let spare = self.height(self.at) + 2.0 * self.frame.pad - self.win.1;
            // 放得下就居中，放不下才能上下挪。
            self.off = if spare <= 0.0 {
                -(self.win.1 - self.height(self.at)) / 2.0
            } else {
                self.off.clamp(-self.frame.pad, spare - self.frame.pad)
            };
        } else {
            if self.off == f32::MIN {
                self.off = -self.frame.pad;
            }
            while self.off < 0.0 && self.at > 0 {
                self.at -= 1;
                self.off += self.advance(self.at);
            }
            while self.at < self.last_row() && self.off >= self.advance(self.at) {
                self.off -= self.advance(self.at);
                self.at += 1;
            }
            let end = self.bottom();
            if (self.at, self.off) > end {
                (self.at, self.off) = end;
            }
            if self.at == 0 && self.off < -self.frame.pad && end.0 > 0 {
                self.off = -self.frame.pad;
            }
            if end.0 == 0 {
                self.off = self.off.max(end.1.min(-self.frame.pad));
            }
        }
        let lim = self.sideways(self.at);
        self.dx = self.dx.clamp(-lim, lim);
    }

    /// 这一排左右能挪多少。
    fn sideways(&self, row: u32) -> f32 {
        ((self.width(row) + 2.0 * self.frame.pad - self.win.0) / 2.0).max(0.0)
    }

    fn left(&self, row: u32) -> f32 {
        let lim = self.sideways(row);
        let spare = (self.win.0 - self.width(row)) / 2.0;
        if self.frame.corner && lim == 0.0 {
            return self.frame.pad.min(spare);
        }
        spare - self.dx.clamp(-lim, lim)
    }

    pub fn resize(&mut self, win: (f32, f32), unit: f32) {
        if win == self.win && unit == self.unit {
            return;
        }
        // 窗口宽窄变了，正看的那一行还在原处。
        let keep = self.inside();
        let head = self.at_head();
        (self.win, self.unit) = (win, unit);
        self.stick(head);
        self.back_to(keep);
    }

    /// 代码从行首看起；没有左右挪过，就一直贴着左边。
    fn at_head(&self) -> bool {
        self.frame.corner
            && !self.sizes.is_empty()
            && self.dx <= 0.5 - self.sideways(self.at.min(self.last_row()))
    }

    fn stick(&mut self, yes: bool) {
        if yes {
            self.dx = -self.sideways(self.at.min(self.last_row()));
        }
    }

    /// 窗口上边在这一排的几分之几处；还在页外的话是离页边多远。
    fn inside(&self) -> f32 {
        if self.off > 0.0 && !self.sizes.is_empty() {
            self.off / self.height(self.at.min(self.last_row())).max(1.0)
        } else {
            self.off
        }
    }

    fn back_to(&mut self, inside: f32) {
        self.off = if inside > 0.0 && !self.sizes.is_empty() {
            inside * self.height(self.at.min(self.last_row()))
        } else {
            inside
        };
        self.settle();
    }

    /// 后来才知道的几页的大小。
    pub fn measured(&mut self, from: u32, sizes: &[(f32, f32)]) {
        let keep = self.inside();
        for (i, s) in sizes.iter().enumerate() {
            if let Some(have) = self.sizes.get_mut(from as usize + i) {
                *have = *s;
            }
        }
        if self.pairs.by_book {
            // 知道了哪些是跨页的大图，重新配；正看的那页还在眼前。
            self.pair();
            self.at = self.row(self.at);
        }
        self.back_to(keep);
    }

    pub fn set_flow(&mut self, flow: Flow) {
        let page = self.page();
        self.flow = flow;
        self.go(page);
    }

    pub fn set_fit(&mut self, fit: Fit) {
        let keep = self.inside();
        let head = self.at_head();
        self.fit = fit;
        self.dx = 0.0;
        self.stick(head);
        self.back_to(keep);
    }

    /// 露在窗口里的每一页。
    pub fn seen(&self) -> Vec<Placed> {
        self.within(0.0, 0.0)
    }

    /// 要画的每一页：连同从标题栏这些玻璃底下过的。
    pub fn shown(&self) -> Vec<Placed> {
        self.within(self.past[1], self.past[3])
    }

    /// 露在窗口里，或者离窗口上边不到 `above`、离下边不到 `below` 的。
    fn within(&self, above: f32, below: f32) -> Vec<Placed> {
        let mut v = Vec::new();
        if self.sizes.is_empty() {
            return v;
        }
        let mut row = self.at;
        let mut y = -self.off;
        while above > 0.0 && self.flow == Flow::Scroll && row > 0 && y - self.frame.gap > -above {
            row = self.row(row - 1);
            y -= self.advance(row);
        }
        loop {
            let h = self.height(row);
            let mut x = self.left(row);
            let whole = self.width(row) + 2.0 * x;
            let mirror = self.pairs.leftward && !self.centred(row);
            for p in self.pages_of(row) {
                let (w, ph) = self.size(p);
                v.push(Placed {
                    page: p,
                    x: self.snap(if mirror { whole - x - w } else { x }),
                    y: self.snap(y + (h - ph) / 2.0),
                    w,
                    h: ph,
                });
                x += w + self.frame.gutter;
            }
            y += self.advance(row);
            row += self.step(row);
            if self.flow != Flow::Scroll || y >= self.win.1 + below || row >= self.count() {
                return v;
            }
        }
    }

    /// 正看的是哪一页：露出了大半、或者占了大半个窗口的那一页，一样多的是前面那页。在最上面就是
    /// 第一页，到底了就是最后一页。
    pub fn page(&self) -> u32 {
        let seen = self.seen();
        if self.flow != Flow::Scroll {
            return self.at;
        }
        if self.at == 0 && self.off <= 0.0 {
            return 0;
        }
        if self.at_end() {
            return self.count() - 1;
        }
        let shown = |p: &Placed| {
            let h = (p.y + p.h).min(self.win.1) - p.y.max(0.0);
            (h / p.h.max(1.0)).max(h / self.win.1.max(1.0))
        };
        let mut best = (self.at, 0.0);
        for p in &seen {
            let s = shown(p);
            if s > best.1 + 0.01 {
                best = (p.page, s);
            }
        }
        best.0
    }

    pub fn at_end(&self) -> bool {
        if self.flow != Flow::Scroll {
            return self.at >= self.last_row();
        }
        let (row, off) = self.bottom();
        (self.at, self.off + 0.5) >= (row, off)
    }

    /// 滚动；返回真的动了没有。
    pub fn scroll(&mut self, dx: f32, dy: f32) -> bool {
        let before = (self.at, self.off, self.dx);
        self.off -= dy;
        self.dx -= dx;
        self.settle();
        let moved = (self.off - before.1).abs() + (self.dx - before.2).abs() > 0.05;
        self.at != before.0 || moved
    }

    /// 前一排、后一排；到头了返回 `false`。
    pub fn turn(&mut self, forward: bool) -> bool {
        if self.flow == Flow::Scroll {
            let page = self.page();
            let to = if forward {
                page + 1
            } else if self.at == page && self.off > 1.0 {
                // 看到半截往回翻，先回到这一页的开头。
                page
            } else {
                match page.checked_sub(1) {
                    Some(p) => p,
                    None => return self.scroll(0.0, self.win.1),
                }
            };
            if to >= self.count() {
                return self.scroll(0.0, -self.win.1);
            }
            let before = (self.at, self.off);
            self.go(to);
            if !forward && before == (self.at, self.off) {
                // 缩小以后几页一起露着，已经到底：从最上面的那页往回翻。
                match self.at.checked_sub(u32::from(self.off <= 1.0)) {
                    Some(p) => self.go(p),
                    None => return false,
                }
            }
            return before != (self.at, self.off);
        }
        let to = if forward {
            Some(self.at + self.step(self.at)).filter(|&r| r <= self.last_row())
        } else {
            self.at.checked_sub(1).map(|p| self.row(p))
        };
        let Some(to) = to else { return false };
        self.go(to);
        true
    }

    /// 往下看一屏；一屏装得下整页的就翻一页。
    pub fn screen(&mut self, forward: bool) -> bool {
        // 留两行接得上。
        let most = (self.win.1 - 48.0).max(self.win.1 * 0.6);
        let d = if forward { -most } else { most };
        if self.flow == Flow::Scroll {
            let fits = |n: f32| {
                let h = n * self.height(self.at) + (n - 1.0) * self.frame.gap;
                h + 2.0 * self.frame.pad <= self.win.1 + 1.0
            };
            // 一屏能放好几页的，照样往前走一屏。
            if fits(1.0) && !fits(2.0) && !self.frame.corner {
                return self.turn(forward);
            }
            return self.scroll(0.0, d);
        }
        if self.scroll(0.0, d) {
            return true;
        }
        let turned = self.turn(forward);
        if turned && !forward {
            self.off = f32::MAX / 4.0;
            self.settle();
        }
        turned
    }

    /// 去第 `page` 页的开头。
    pub fn go(&mut self, page: u32) {
        if self.sizes.is_empty() {
            return;
        }
        self.at = self.row(page.min(self.count() - 1));
        self.off = -self.frame.pad.min(self.frame.gap.max(1.0));
        if self.at == 0 || self.flow != Flow::Scroll {
            self.off = -self.frame.pad;
        }
        self.settle();
    }

    /// 去第 `page` 页往下几分之几的地方，那儿停在窗口上边一点。
    pub fn go_to(&mut self, page: u32, down: f32) {
        self.go(page);
        if self.sizes.is_empty() || down <= 0.0 {
            return;
        }
        let page = page.min(self.count() - 1);
        // `go` 会让上一页露出一点边，这时最上面的是上一页。
        self.at = self.row(page);
        self.off = self.inner(page) + down * self.size(page).1 - self.frame.pad.max(16.0);
        self.settle();
    }

    /// 让一页里的这一块露出来；本来就看得见的不动。
    pub fn reveal(&mut self, page: u32, [left, top, right, bottom]: [f32; 4]) {
        if page >= self.count() {
            return;
        }
        let find = |s: &Strip| s.seen().into_iter().find(|p| p.page == page);
        let clear = |p: &Placed| p.y + top * p.h >= EDGE && p.y + bottom * p.h <= self.win.1 - EDGE;
        if !find(self).is_some_and(|p| clear(&p)) {
            self.at = self.row(page);
            self.off = self.inner(page) + top * self.size(page).1 - self.win.1 * 0.3;
            self.settle();
        }
        // 放大了看的，左右也挪过去。
        if let Some(p) = find(self) {
            let (a, b) = (p.x + left * p.w, p.x + right * p.w);
            if a < EDGE || b > self.win.0 - EDGE {
                self.dx += (a + b - self.win.0) / 2.0;
                self.settle();
            }
        }
    }

    /// 这一页比它那一排的上边低多少：并排的两页高矮不同时，矮的居中。
    fn inner(&self, page: u32) -> f32 {
        (self.height(self.row(page)) - self.size(page).1) / 2.0
    }

    /// 翻回来时停在页尾。
    pub fn go_tail(&mut self) {
        if self.flow != Flow::Scroll {
            self.off = f32::MAX / 4.0;
            self.settle();
        }
    }

    pub fn go_end(&mut self) {
        self.at = self.last_row();
        self.off = f32::MAX / 4.0;
        if self.flow == Flow::Scroll {
            (self.at, self.off) = self.bottom();
        }
        self.settle();
    }

    /// 走了整卷的几分之几，关掉以后接着看用。
    pub fn place(&self) -> f64 {
        if self.sizes.is_empty() {
            return 0.0;
        }
        let inside = f64::from(self.off.max(0.0) / self.advance(self.at).max(1.0)).min(0.999);
        (f64::from(self.at) + inside) / f64::from(self.count())
    }

    /// 看完了几分之几：窗口底边在哪儿。
    pub fn place_end(&self) -> f64 {
        if self.at_end() {
            return 1.0;
        }
        let shown = f64::from(self.win.1 / self.advance(self.at).max(1.0));
        let one = match self.flow {
            Flow::Scroll => shown / f64::from(self.count().max(1)),
            _ => f64::from(self.step(self.at)) / f64::from(self.count().max(1)),
        };
        (self.place() + one).min(1.0)
    }

    pub fn set_place(&mut self, f: f64) {
        if self.sizes.is_empty() || f <= 0.0 {
            return self.go(0);
        }
        let p = f.min(1.0) * f64::from(self.count());
        self.at = self.row((p as u32).min(self.count() - 1));
        self.off = (p.fract() as f32) * self.advance(self.at);
        if p.fract() < 1e-6 {
            self.go(self.at);
        }
        self.settle();
    }

    /// 滚动条：走到几分之几，露出几分之几。
    pub fn bar(&self) -> (f32, f32) {
        if self.sizes.is_empty() {
            return (0.0, 1.0);
        }
        if self.flow != Flow::Scroll {
            let (at, rows) = self.rows();
            let (at, rows) = (at as f32, rows - 1);
            let inside = self.off.max(0.0) / self.height(self.at).max(1.0);
            let whole =
                rows == 0 && self.height(self.at) + 2.0 * self.frame.pad <= self.win.1 + 1.0;
            return if whole {
                (0.0, 1.0)
            } else {
                (
                    ((at + inside) / rows.max(1) as f32).min(1.0),
                    1.0 / (rows + 1) as f32,
                )
            };
        }
        let (row, off) = self.bottom();
        let end = f64::from(row) + f64::from(off / self.advance(row));
        if end <= 0.0 {
            return (0.0, 1.0);
        }
        let now = f64::from(self.at) + f64::from(self.off / self.advance(self.at));
        let n = f64::from(self.count());
        (
            (now / end).clamp(0.0, 1.0) as f32,
            ((n - end) / n).clamp(0.0, 0.99) as f32,
        )
    }

    pub fn bar_to(&mut self, f: f32) {
        if self.sizes.is_empty() {
            return;
        }
        let f = f64::from(f.clamp(0.0, 1.0));
        if self.flow != Flow::Scroll {
            let k = (f * f64::from(self.rows().1 - 1)).round() as u32;
            return self.go(match (self.flow, self.starts.get(k as usize)) {
                (Flow::Spread, Some(p)) => *p,
                (Flow::Spread, None) => k * 2,
                _ => k,
            });
        }
        let (row, off) = self.bottom();
        let end = f64::from(row) + f64::from(off / self.advance(row));
        let to = f * end.max(0.0);
        self.at = to as u32;
        self.off = (to.fract() as f32) * self.advance(self.at);
        if f == 0.0 {
            self.off = -self.frame.pad;
        }
        self.settle();
    }

    /// 放大到 `zoom` 倍，窗口里 `at` 那一点下面的内容不动。
    pub fn zoom_to(&mut self, zoom: f32, at: (f32, f32)) {
        if self.sizes.is_empty() {
            return;
        }
        let zoom = zoom.clamp(LEAST, MOST);
        // 找到那一点落在哪一排的哪儿。
        let (mut row, mut y) = (self.at, -self.off);
        if self.flow == Flow::Scroll {
            while row < self.last_row() && at.1 >= y + self.advance(row) {
                y += self.advance(row);
                row += 1;
            }
        }
        let fy = (at.1 - y) / self.height(row).max(1.0);
        let fx = (at.0 - self.left(row)) / self.width(row).max(1.0);
        self.fit = Fit::Free(zoom);
        self.at = row;
        self.off = fy * self.height(row) - at.1;
        let w = self.width(row);
        self.dx = (self.win.0 - w) / 2.0 - (at.0 - fx * w);
        self.settle();
    }

    pub fn zoom_by(&mut self, k: f32, at: (f32, f32)) {
        self.zoom_to(self.zoom() * k, at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Frame = Frame {
        gap: 10.0,
        pad: 20.0,
        gutter: 0.0,
        cap: 1.3,
        corner: false,
    };

    fn strip(n: usize, flow: Flow, fit: Fit) -> Strip {
        let mut s = Strip::new(vec![(600.0, 800.0); n], flow, fit, FRAME);
        s.resize((640.0, 500.0), 1.0);
        s
    }

    #[test]
    fn what_was_found_comes_into_view() {
        let mut s = strip(5, Flow::Scroll, Fit::Width);
        // 已经看得见的，纸不动。
        let before = s.seen();
        s.reveal(0, [0.1, 0.1, 0.2, 0.12]);
        assert_eq!(s.seen(), before);
        s.reveal(3, [0.1, 0.5, 0.2, 0.52]);
        let p = *s.seen().iter().find(|p| p.page == 3).unwrap();
        let y = p.y + 0.5 * p.h;
        assert!((y - 150.0).abs() < 2.0, "停在窗口上面三分之一：{y}");
        // 一次一页、放大了看的，上下左右都挪过去。
        let mut s = strip(5, Flow::Page, Fit::Free(3.0));
        s.reveal(2, [0.9, 0.9, 0.95, 0.92]);
        let p = s.seen()[0];
        assert_eq!(p.page, 2);
        let (x, y) = (p.x + 0.9 * p.w, p.y + 0.9 * p.h);
        assert!((0.0..640.0).contains(&x) && (0.0..500.0).contains(&y));
    }

    #[test]
    fn pages_that_pass_under_the_glass_are_drawn_but_not_counted() {
        let pages = |v: Vec<Placed>| v.iter().map(|p| p.page).collect::<Vec<_>>();
        let mut s = strip(5, Flow::Scroll, Fit::Width);
        // 第二页的上边在窗口上面 140，前一页还要再上去 10
        s.go_to(2, 0.2);
        assert_eq!(pages(s.seen()), [2]);
        assert_eq!(pages(s.shown()), [2]);
        s.past = [0.0, 44.0, 0.0, 44.0];
        assert_eq!(pages(s.shown()), [2]);
        s.past = [0.0, 160.0, 0.0, 400.0];
        assert_eq!(pages(s.seen()), [2]);
        assert_eq!(pages(s.shown()), [1, 2, 3]);
        assert_eq!(s.page(), 2);
    }

    #[test]
    fn a_link_goes_to_its_place_on_the_page() {
        let mut s = strip(5, Flow::Scroll, Fit::Width);
        s.go_to(2, 0.5);
        let p = *s.seen().iter().find(|p| p.page == 2).unwrap();
        assert!((p.y + 0.5 * p.h - 20.0).abs() < 2.0, "{p:?}");
        s.go_to(1, 0.0);
        assert_eq!(s.page(), 1);
    }

    #[test]
    fn the_first_of_the_pages_that_are_wholly_seen() {
        let page = |h| (600.0, h);
        let mut s = Strip::new(
            vec![page(200.0), page(400.0)],
            Flow::Scroll,
            Fit::Free(0.5),
            FRAME,
        );
        s.resize((640.0, 500.0), 1.0);
        // 两页都放得下，第二页高一些。
        assert_eq!((s.page(), s.at_end()), (0, true));
        let all = [100.0, 1600.0, 200.0, 400.0, 1600.0].map(page).to_vec();
        let mut s = Strip::new(all, Flow::Scroll, Fit::Free(0.5), FRAME);
        s.resize((640.0, 500.0), 1.0);
        assert_eq!(s.page(), 0);
        for next in 1..=4 {
            assert!(s.turn(true));
            assert_eq!(s.page(), next);
        }
    }

    #[test]
    fn zoomed_out_pages_turn_back_from_the_end() {
        // 缩小到一屏露着好几页。
        let mut s = strip(10, Flow::Scroll, Fit::Free(0.2));
        while s.scroll(0.0, -300.0) {}
        for back in [Strip::turn, Strip::screen] {
            let end = s.seen()[0].page;
            let mut steps = 0;
            while back(&mut s, false) {
                steps += 1;
                assert!(steps <= 10, "每次都要往前走");
            }
            assert!(steps > 0 && end > 0);
            assert_eq!(s.seen()[0].page, 0);
            while s.scroll(0.0, -300.0) {}
        }
    }

    #[test]
    fn a_scroll_starts_at_the_top_and_stops_at_the_bottom() {
        let mut s = strip(3, Flow::Scroll, Fit::Width);
        assert_eq!(s.zoom(), 1.0);
        let first = s.seen()[0];
        assert_eq!(
            (first.x, first.y, first.w, first.h),
            (20.0, 20.0, 600.0, 800.0)
        );
        assert!(!s.scroll(0.0, 50.0), "已经在最上面");
        assert_eq!(s.bar().0, 0.0);
        while s.scroll(0.0, -300.0) {}
        let last = *s.seen().last().unwrap();
        assert_eq!((last.page, last.y + last.h), (2, 480.0));
        assert_eq!(s.bar().0, 1.0);
        assert_eq!(s.page(), 2);
        s.bar_to(0.0);
        assert_eq!(s.seen()[0].y, 20.0);
    }

    #[test]
    fn scrolling_down_and_back_up_ends_where_it_started() {
        let mut s = strip(40, Flow::Scroll, Fit::Width);
        s.scroll(0.0, -5000.0);
        let there = (s.at, s.off);
        for _ in 0..20 {
            s.scroll(0.0, -333.0);
        }
        for _ in 0..20 {
            s.scroll(0.0, 333.0);
        }
        assert_eq!(s.at, there.0);
        assert!((s.off - there.1).abs() < 0.1);
    }

    #[test]
    fn learning_the_sizes_of_other_pages_does_not_move_this_one() {
        let mut s = strip(50, Flow::Scroll, Fit::Width);
        s.go(20);
        s.scroll(0.0, -100.0);
        let before = s.seen()[0];
        s.measured(0, &[(600.0, 300.0); 15]);
        assert_eq!(s.seen()[0], before);
    }

    #[test]
    fn a_short_document_sits_in_the_middle() {
        let mut s = Strip::new(vec![(300.0, 200.0)], Flow::Scroll, Fit::Free(1.0), FRAME);
        s.resize((640.0, 500.0), 1.0);
        let p = s.seen()[0];
        assert_eq!((p.x, p.y), (170.0, 150.0));
        assert_eq!(s.bar(), (0.0, 1.0));
        assert!(!s.scroll(0.0, -50.0) && !s.scroll(0.0, 50.0));
        // 代码从左上角开始。
        s.frame.corner = true;
        s.go(0);
        let p = s.seen()[0];
        assert_eq!((p.x, p.y), (20.0, 20.0));
        // 窗口比一行窄，也从行首看起；往右挪过就不再拉回来。
        s.resize((200.0, 500.0), 1.0);
        assert_eq!(s.seen()[0].x, 20.0);
        assert!(s.scroll(-60.0, 0.0));
        assert_eq!(s.seen()[0].x, -40.0);
        s.resize((190.0, 500.0), 1.0);
        assert!(s.seen()[0].x < 0.0);
        // 一打开窗口就窄，也是从行首看起。
        let frame = Frame {
            corner: true,
            ..FRAME
        };
        let mut s = Strip::new(vec![(300.0, 200.0)], Flow::Scroll, Fit::Free(1.0), frame);
        s.resize((200.0, 500.0), 1.0);
        s.set_fit(Fit::Free(0.9));
        assert_eq!(s.seen()[0].x, 20.0);
    }

    #[test]
    fn one_page_at_a_time() {
        let mut s = strip(4, Flow::Page, Fit::Page);
        let p = s.seen();
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].h, p[0].y), (460.0, 20.0));
        assert!(s.turn(true) && s.turn(true) && s.turn(true) && !s.turn(true));
        assert_eq!((s.page(), s.at_end()), (3, true));
        assert_eq!(s.bar().0, 1.0);
        s.bar_to(0.5);
        assert_eq!(s.page(), 2);
    }

    #[test]
    fn a_screenful_goes_down_the_page_then_to_the_next() {
        let mut s = strip(3, Flow::Page, Fit::Width);
        assert!(s.screen(true));
        assert_eq!(s.page(), 0);
        assert!(s.screen(true));
        assert_eq!((s.page(), s.seen()[0].y), (1, 20.0));
        // 往回是上一页的页尾。
        assert!(s.screen(false));
        let p = s.seen()[0];
        assert_eq!((p.page, p.y + p.h), (0, 480.0));
    }

    #[test]
    fn two_pages_side_by_side() {
        let mut s = strip(5, Flow::Spread, Fit::Page);
        s.resize((1400.0, 500.0), 1.0);
        let p = s.seen();
        assert_eq!((p[0].page, p[1].page), (0, 1));
        assert_eq!(p[0].x + p[0].w, p[1].x);
        assert!(
            (p[0].x + p[1].x + p[1].w - 1400.0).abs() < 1.0,
            "左右一样宽"
        );
        s.go(3);
        assert_eq!(s.page(), 2);
        s.go_end();
        let last = s.seen();
        assert_eq!((last.len(), last[0].x), (1, p[0].x), "落单的也在左边");
    }

    #[test]
    fn comics_open_from_the_right() {
        let mut s = strip(8, Flow::Spread, Fit::Page);
        s.resize((1400.0, 500.0), 1.0);
        s.set_pairs(Pairs {
            leftward: true,
            by_book: true,
            halves: Vec::new(),
        });
        // 封面自己在中间。
        let p = s.seen();
        assert_eq!(p.len(), 1);
        assert!((p[0].x + p[0].w / 2.0 - 700.0).abs() < 1.0);
        // 往后是右边第 2 页、左边第 3 页，挨在一起。
        assert!(s.turn(true));
        let p = s.seen();
        assert_eq!((p[0].page, p[1].page), (1, 2));
        assert!((p[1].x + p[1].w - p[0].x).abs() < 1.0 && p[1].x < p[0].x);
        assert!((p[0].x + p[0].w + p[1].x - 1400.0).abs() < 1.0);
        // 第 4 页是跨页的大图：自己一屏，后面的重新配。
        s.measured(3, &[(1200.0, 800.0)]);
        assert_eq!((s.page(), s.starts.as_slice()), (1, &[0, 1, 3, 4, 6][..]));
        assert!(s.turn(true));
        assert_eq!((s.page(), s.seen().len()), (3, 1));
        assert!(s.turn(false));
        assert_eq!(s.page(), 1);
        s.bar_to(1.0);
        assert_eq!((s.page(), s.at_end()), (6, true));
        // 书说了哪页在哪边，就照书的。
        s.set_pairs(Pairs {
            leftward: true,
            by_book: true,
            halves: vec![Some(Half::Second), None, None, Some(Half::First)],
        });
        assert_eq!(s.starts, [0, 1, 3, 5, 7]);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut s = strip(20, Flow::Scroll, Fit::Width);
        s.go(7);
        s.scroll(0.0, -350.0);
        let at = (400.0, 300.0);
        let under = |s: &Strip| {
            let p = s
                .seen()
                .into_iter()
                .find(|p| p.y <= at.1 && at.1 < p.y + p.h)
                .unwrap();
            (p.page, (at.0 - p.x) / p.w, (at.1 - p.y) / p.h)
        };
        let before = under(&s);
        s.zoom_by(2.5, at);
        let after = under(&s);
        assert_eq!(before.0, after.0);
        assert!((before.1 - after.1).abs() < 0.002 && (before.2 - after.2).abs() < 0.002);
    }

    #[test]
    fn the_place_survives_another_window_size() {
        let mut s = strip(100, Flow::Scroll, Fit::Width);
        s.set_place(0.4242);
        let f = s.place();
        assert!((f - 0.4242).abs() < 1e-4, "{f}");
        s.resize((900.0, 700.0), 1.5);
        assert!((s.place() - 0.4242).abs() < 1e-3);
    }
}
