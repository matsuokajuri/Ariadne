//! 一页文字写成屏幕阅读器读得懂的样子：段落、标题、链接、图片，和每个字在哪儿。
//!
//! 位置都是页面的几分之几，页在窗口里挪动、缩放时，只有页自己那一个节点要改。

use std::ops::Range;
use std::sync::Arc;

use accesskit::{Action, Node, NodeId, Rect, Role, TextDirection, TextPosition};
use ariadne_read::links;
use ariadne_read::words::{self, Area, BREAK, CUT, Flow, LinkTarget, PageLink, PageText, WRAP};

/// 一段连着的字最多几个：AccessKit 用一个字节记词从第几个字起。
const RUN: usize = 250;
/// 比页面的这么多分之一还小的图，是装饰。
const TINY: f32 = 0.0015;

/// 一张图片，和文件里写的替代文字。
type Picture = (Area, Option<Arc<str>>);

/// 正写着的一个链接：是第几个，编号，里面有哪些，占着哪一块。
type Open = (usize, NodeId, Vec<NodeId>, Area);

/// 这一页的一节标题：写着什么，第几层（从 0 数起）。
pub type Title = (String, usize);

/// 一段连着的字：节点，和里面每个字是页上的第几个。
struct Run {
    id: NodeId,
    from: Vec<usize>,
    area: Area,
}

/// 写好的一页，不含页自己那个节点。
#[derive(Default)]
pub struct Leaf {
    pub nodes: Vec<(NodeId, Node)>,
    /// 页自己的那个节点下面直接是哪些。
    pub children: Vec<NodeId>,
    runs: Vec<Run>,
    pub links: Vec<(NodeId, LinkTarget)>,
}

/// 一个字：看得见的一个，可能由几个字符组成。
struct Letter {
    text: String,
    from: usize,
    area: Area,
}

fn union(a: Area, b: Area) -> Area {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// `a` 的中间在不在 `all` 里。
fn middle_in(a: Area, all: &Area) -> bool {
    let (x, y) = ((a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0);
    (all[0]..=all[2]).contains(&x) && (all[1]..=all[3]).contains(&y)
}

/// 一块在行里占的一段，和行的厚薄那一段。
fn split(flow: Flow, a: Area) -> ((f32, f32), (f32, f32)) {
    let (x, y) = ((a[0], a[2]), (a[1], a[3]));
    match flow {
        Flow::Right | Flow::Left => (x, y),
        Flow::Down | Flow::Up => (y, x),
    }
}

/// 两段重着多长。
fn shared(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.1.min(b.1) - a.0.max(b.0)).max(0.0)
}

/// 重着的够不够短的那一段的 `part`。
fn meets(a: (f32, f32), b: (f32, f32), part: f32) -> bool {
    shared(a, b) > (a.1 - a.0).min(b.1 - b.0) * part
}

/// 图片夹在一段字的中间时，排在页上的第几个字前面，是不是自己占一行；不在这一段里是 `None`。
fn inside(t: &PageText, lines: &Range<usize>, picture: Area) -> Option<(usize, bool)> {
    let of = t.lines.get(lines.clone())?;
    let flow = of.first()?.flow;
    let (wide, tall) = split(flow, picture);
    // 图片挨着的是哪几行：同一行可能断成了几截。
    let row = |l: &words::TextLine| split(l.flow, l.area).1;
    let own = |l: &words::TextLine| l.flow == flow && meets(row(l), tall, 0.5);
    let Some(a) = of.iter().position(own) else {
        // 自己占一行，上一行、下一行都是这一段的。
        let mid = |a: (f32, f32)| f32::midpoint(a.0, a.1);
        let whole = of.iter().map(|l| l.area).reduce(union)?;
        let next = of.windows(2).position(|w| {
            let (a, b) = (mid(row(&w[0])), mid(row(&w[1])));
            (a.min(b)..a.max(b)).contains(&mid(tall))
        })?;
        let over = shared(split(flow, whole).0, wide) > 0.0;
        return over.then(|| (of[next + 1].chars.start, true));
    };
    let b = of.iter().rposition(own)?;
    let here = &of[a..=b];
    if !here.iter().all(|l| meets(row(l), row(&here[0]), 0.5)) {
        // 旁边有好几行：是字绕着它排的插图。
        return None;
    }
    let all = here.iter().flat_map(|l| l.chars.clone());
    let all = all.filter(|c| !t.chars[*c].is_whitespace());
    let cells: Vec<(usize, (f32, f32))> = all.map(|c| (c, split(flow, t.areas[c]).0)).collect();
    // 垫在字下面的不算；离得远的，是旁边另一栏的。
    if cells.iter().any(|(_, c)| meets(*c, wide, 0.3)) {
        return None;
    }
    let gap = |c: (f32, f32)| (c.0 - wide.1).max(wide.0 - c.1);
    let near = cells.iter().map(|(_, c)| gap(*c)).reduce(f32::min)?;
    let size = cells.iter().map(|(_, c)| c.1 - c.0).fold(0.0, f32::max);
    if near > size * 1.5 {
        return None;
    }
    let past = |c: (f32, f32)| match flow {
        Flow::Right | Flow::Down => c.0 + c.1 > wide.0 + wide.1,
        Flow::Left | Flow::Up => c.0 + c.1 < wide.0 + wide.1,
    };
    // 图片占着的地方，有的文件里算一个空格：排在它前面，图片才挨着前面的字。
    let mut all = here.iter().flat_map(|l| l.chars.clone());
    let after = all.find(|c| {
        let cell = split(flow, t.areas[*c]).0;
        past(cell) || t.chars[*c].is_whitespace() && meets(cell, wide, 0.3)
    });
    // 在一行的末尾：排在行尾的空格、换行后面。
    let at = after.or(here.last().map(|l| l.chars.end + 1))?;
    Some((at, false))
}

/// 两块差多少。
fn off(a: &Area, b: &Area) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum()
}

fn rect(a: Area) -> Rect {
    let [x0, y0, x1, y1] = a.map(f64::from);
    Rect { x0, y0, x1, y1 }
}

/// 比较标题用：去掉空白，不分大小写。
fn bare(s: &str) -> String {
    let s = s.chars().filter(|c| !c.is_whitespace() && *c != CUT);
    s.flat_map(char::to_lowercase).collect()
}

struct Maker<'a> {
    t: &'a PageText,
    base: u64,
    leaf: Leaf,
}

impl Maker<'_> {
    fn id(&mut self) -> NodeId {
        self.base += 1;
        NodeId(self.base)
    }

    /// 一行里的字，连同行尾：一段完了是换行，排不下才换的看接起来要不要空格。
    fn letters(&self, line: &words::TextLine) -> Vec<Letter> {
        let t = self.t;
        let mut out: Vec<Letter> = Vec::new();
        for i in line.chars.clone() {
            let c = t.chars[i];
            match out.last_mut() {
                _ if c == CUT => {}
                Some(l) if t.areas[i] == l.area && l.text.len() < 200 => l.text.push(c),
                _ => out.push(Letter {
                    // 正文里的制表符之类念不出来，算空格。
                    text: if c.is_control() { ' ' } else { c }.to_string(),
                    from: i,
                    area: t.areas[i],
                }),
            }
        }
        let end = line.chars.end;
        let tail = match t.chars.get(end) {
            Some(&WRAP) => match words::joint(t, end) {
                (_, true) => {
                    out.pop();
                    ""
                }
                (s, _) => s,
            },
            _ => "\n",
        };
        if !tail.is_empty() {
            let (at, flow) = (line.area, line.flow);
            let last = out.last().map_or(at, |l| l.area);
            let area = match flow {
                Flow::Right => [last[2], at[1], last[2], at[3]],
                Flow::Left => [last[0], at[1], last[0], at[3]],
                Flow::Down => [at[0], last[3], at[2], last[3]],
                Flow::Up => [at[0], last[1], at[2], last[1]],
            };
            out.push(Letter {
                text: tail.to_owned(),
                from: end,
                area,
            });
        }
        out
    }

    /// 一段字写成一个节点。
    fn run(&mut self, letters: &[Letter], flow: Flow, starts: &[usize]) -> NodeId {
        let area = letters.iter().map(|l| l.area).reduce(union);
        let area = area.unwrap_or_default();
        let mut n = Node::new(Role::TextRun);
        n.set_value(letters.iter().map(|l| l.text.as_str()).collect::<String>());
        n.set_character_lengths(
            letters
                .iter()
                .map(|l| l.text.len() as u8)
                .collect::<Vec<_>>(),
        );
        let heads = letters.iter().enumerate();
        let heads = heads.filter(|(_, l)| starts.binary_search(&l.from).is_ok());
        n.set_word_starts(heads.map(|(i, _)| i as u8).collect::<Vec<_>>());
        // 从这一段的头上起，顺着读的方向有多远、多长。
        let span = |a: Area| match flow {
            Flow::Right => (a[0] - area[0], a[2] - a[0]),
            Flow::Left => (area[2] - a[2], a[2] - a[0]),
            Flow::Down => (a[1] - area[1], a[3] - a[1]),
            Flow::Up => (area[3] - a[3], a[3] - a[1]),
        };
        let spans: Vec<_> = letters.iter().map(|l| span(l.area)).collect();
        n.set_character_positions(spans.iter().map(|s| s.0).collect::<Vec<_>>());
        n.set_character_widths(spans.iter().map(|s| s.1).collect::<Vec<_>>());
        n.set_text_direction(match flow {
            Flow::Right => TextDirection::LeftToRight,
            Flow::Left => TextDirection::RightToLeft,
            Flow::Down => TextDirection::TopToBottom,
            Flow::Up => TextDirection::BottomToTop,
        });
        n.set_bounds(rect(area));
        n.add_action(Action::ScrollIntoView);
        let id = self.id();
        self.leaf.nodes.push((id, n));
        self.leaf.runs.push(Run {
            id,
            from: letters.iter().map(|l| l.from).collect(),
            area,
        });
        id
    }

    /// 一段：`lines` 是哪几行，`within` 是夹在里面的图片、排在第几个字前面，`links` 是全页的
    /// 链接，`titles` 是这一页上还没对上的标题。
    fn paragraph(
        &mut self,
        lines: Range<usize>,
        within: Vec<(usize, Picture)>,
        links: &[(Range<usize>, LinkTarget)],
        titles: &mut Vec<Title>,
    ) {
        let t = self.t;
        let of = &t.lines[lines.clone()];
        let (Some(a), Some(b)) = (of.first(), of.last()) else {
            return;
        };
        let whole = a.chars.start..b.chars.end;
        let starts = words::starts(t, &whole);
        // 折行的链接是一个节点，所以先收着这一段的孩子。
        let mut kids: Vec<NodeId> = Vec::new();
        let mut open: Option<Open> = None;
        let mut within = within.into_iter().peekable();
        for l in of {
            let letters = self.letters(l);
            let mut before: Option<NodeId> = None;
            let on = |l: &Letter| links.iter().position(|(r, _)| r.contains(&l.from));
            let mut from = 0;
            while from < letters.len() {
                let link = on(&letters[from]);
                while let Some((_, p)) = within.next_if(|(at, _)| *at <= letters[from].from) {
                    kids.extend(self.picture_within(p, link, &mut open, links));
                }
                let end = within.peek().map_or(usize::MAX, |(at, _)| *at);
                let mut to = from + 1;
                while to < letters.len()
                    && to - from < RUN
                    && letters[to].from < end
                    && on(&letters[to]) == link
                {
                    to += 1;
                }
                let id = self.run(&letters[from..to], l.flow, &starts);
                // 同一行里前后连着的。
                if let Some(b) = before.replace(id) {
                    let n = self.leaf.nodes.len();
                    self.leaf.nodes[n - 1].1.set_previous_on_line(b);
                    let old = self.leaf.nodes[..n - 1].iter_mut().rfind(|(i, _)| *i == b);
                    if let Some((_, old)) = old {
                        old.set_next_on_line(id);
                    }
                }
                let area = self.leaf.runs.last().map_or(l.area, |r| r.area);
                match (&mut open, link) {
                    (Some((k, _, own, all)), Some(n)) if *k == n => {
                        own.push(id);
                        *all = union(*all, area);
                    }
                    (_, link) => {
                        self.close(open.take(), links);
                        match link {
                            Some(n) => {
                                let own = self.id();
                                kids.push(own);
                                open = Some((n, own, vec![id], area));
                            }
                            None => kids.push(id),
                        }
                    }
                }
                from = to;
            }
        }
        for (_, p) in within {
            kids.extend(self.picture_within(p, None, &mut open, links));
        }
        self.close(open.take(), links);
        if kids.is_empty() {
            return;
        }
        let area = of.iter().map(|l| l.area).reduce(union).unwrap_or_default();
        let text = bare(&words::copy(t, &whole));
        let title = titles
            .iter()
            .position(|(s, _)| !text.is_empty() && bare(s) == text);
        let title = title.map(|i| titles.remove(i));
        // 正文里自己写着第几层的，照它的：和目录里没有的小标题才接得上。
        let own = self.head(area).filter(|_| !text.is_empty());
        let mut n = match (title, own) {
            (None, None) => Node::new(Role::Label),
            (title, own) => {
                let (name, level) =
                    title.unwrap_or_else(|| (words::copy(t, &whole).trim().to_owned(), 0));
                let mut n = Node::new(Role::Heading);
                n.set_label(name);
                n.set_level(own.unwrap_or(level));
                n
            }
        };
        n.set_children(kids);
        n.set_bounds(rect(area));
        n.add_action(Action::ScrollIntoView);
        let id = self.id();
        self.leaf.nodes.push((id, n));
        self.leaf.children.push(id);
    }

    /// 文件自己说这里是标题：第几层，从 0 数起。
    fn head(&self, area: Area) -> Option<usize> {
        let (_, level) = self.t.heads.iter().find(|(a, _)| middle_in(area, a))?;
        Some(usize::from(*level).saturating_sub(1))
    }

    fn close(&mut self, link: Option<Open>, links: &[(Range<usize>, LinkTarget)]) {
        let Some((n, id, own, area)) = link else {
            return;
        };
        let (r, to) = &links[n];
        let name = words::copy(self.t, r).trim().to_owned();
        self.link(id, name, to, area, own);
    }

    fn link(&mut self, id: NodeId, name: String, to: &LinkTarget, area: Area, own: Vec<NodeId>) {
        let mut n = Node::new(Role::Link);
        n.set_label(name);
        n.set_children(own);
        n.set_bounds(rect(area));
        n.add_action(Action::Click);
        n.add_action(Action::Focus);
        n.add_action(Action::ScrollIntoView);
        if let LinkTarget::Web(a) = to {
            n.set_url(links::shown(a).into_owned());
        }
        self.leaf.nodes.push((id, n));
        self.leaf.links.push((id, to.clone()));
    }

    /// 盖着图片的链接。
    fn over(&self, area: Area) -> Option<LinkTarget> {
        let over = self.t.links.iter();
        let over = over.filter(|l| l.areas.iter().any(|a| middle_in(*a, &area)));
        let over = over.min_by(|a, b| {
            let far = |l: &PageLink| l.areas.iter().map(|a| off(a, &area)).fold(9.0, f32::min);
            far(a).total_cmp(&far(b))
        });
        over.map(|l| l.to.clone())
    }

    fn image(&mut self, id: NodeId, (area, shows): Picture) {
        let mut n = Node::new(Role::Image);
        n.set_label(shows.as_deref().unwrap_or(t!("图像")));
        n.set_bounds(rect(area));
        self.leaf.nodes.push((id, n));
    }

    /// 夹在一段里的图片；`next` 是它后面的字属于哪个链接。返回直接放在这一段下面的。
    fn picture_within(
        &mut self,
        picture: Picture,
        next: Option<usize>,
        open: &mut Option<Open>,
        links: &[(Range<usize>, LinkTarget)],
    ) -> Option<NodeId> {
        let area = picture.0;
        let to = self.over(area);
        let same = |n: usize| to.as_ref().is_none_or(|t| links[n].1 == *t);
        // 和前面的字是同一个链接，或者夹在一个链接的字中间。
        if let Some((n, _, own, all)) = open
            && same(*n)
            && (to.is_some() || next == Some(*n))
        {
            let id = self.id();
            own.push(id);
            *all = union(*all, area);
            self.image(id, picture);
            return None;
        }
        self.close(open.take(), links);
        let id = self.id();
        // 和后面的字是同一个链接。
        if let Some(n) = next.filter(|n| to.is_some() && same(*n)) {
            let own = self.id();
            self.image(own, picture);
            *open = Some((n, id, vec![own], area));
        } else {
            self.picture(id, picture);
        }
        Some(id)
    }

    /// 一张图片；`shows` 是文件里写的替代文字。
    fn picture(&mut self, id: NodeId, (area, shows): Picture) {
        match self.over(area) {
            Some(to) => {
                let name = match &to {
                    _ if shows.is_some() => shows.as_deref().unwrap_or_default().to_owned(),
                    LinkTarget::Page(n, _) => tf!("图片，链接到第 {page} 页", page = n + 1),
                    LinkTarget::Web(a) => {
                        tf!("图片，链接到 {address}", address = links::shown(a))
                    }
                };
                self.link(id, name, &to, area, Vec::new());
            }
            None => self.image(id, (area, shows)),
        }
    }

    /// 单独放着的一张图片。
    fn alone(&mut self, picture: Picture) {
        let id = self.id();
        self.picture(id, picture);
        self.leaf.children.push(id);
    }
}

impl Leaf {
    /// 写一页。节点从 `base` 之后编起；`titles` 是目录里说在这一页上的标题。
    pub fn of(t: &PageText, base: u64, mut titles: Vec<Title>) -> Leaf {
        let mut m = Maker {
            t,
            base,
            leaf: Leaf::default(),
        };
        let mut links = words::linked(t);
        links.retain(|(r, _)| !t.chars[r.clone()].iter().all(|c| c.is_whitespace()));
        // 有替代文字的一张不漏；替代文字是空的，是说它只为了好看。
        let bare = t.pictures.iter();
        let bare = bare.filter(|a| (a[2] - a[0]) * (a[3] - a[1]) > TINY);
        let bare = bare.filter(|a| !t.told.iter().any(|(all, _)| middle_in(**a, all)));
        let told = t.told.iter().filter(|(_, s)| !s.is_empty());
        let mut pictures: Vec<Picture> = told
            .map(|(a, s)| (*a, Some(Arc::clone(s))))
            .chain(bare.map(|a| (*a, None)))
            .collect();
        pictures.sort_by(|(a, _), (b, _)| a[1].total_cmp(&b[1]));
        let mut from = 0;
        while from < t.lines.len() {
            let mut to = from + 1;
            while to < t.lines.len() && t.chars.get(t.lines[to - 1].chars.end) != Some(&BREAK) {
                to += 1;
            }
            // 夹在这一段里的，读到那儿再说。
            let of = from..to;
            let own = pictures.extract_if(.., |(p, _)| inside(t, &of, *p).is_some());
            let own = own.filter_map(|p| Some((inside(t, &of, p.0)?, p)));
            let mut own: Vec<((usize, bool), Picture)> = own.collect();
            let flow = t.lines[from].flow;
            let start = |p: Area| match split(flow, p).0.0 {
                v if matches!(flow, Flow::Left | Flow::Up) => -v,
                v => v,
            };
            own.sort_by(|(a, (p, _)), (b, (q, _))| a.cmp(b).then(start(*p).total_cmp(&start(*q))));
            // 图排在同一栏里它下面的那一段前面。
            let first = t.lines[from].area;
            let above = pictures.extract_if(.., |(p, _)| {
                let (middle, beside) = ((p[1] + p[3]) / 2.0, p[0] < first[2] && first[0] < p[2]);
                beside && middle < first[1]
            });
            for p in above {
                m.alone(p);
            }
            let own = own.into_iter().map(|((at, _), p)| (at, p)).collect();
            m.paragraph(of, own, &links, &mut titles);
            from = to;
        }
        for p in pictures {
            m.alone(p);
        }
        m.leaf
    }

    /// 没有字可读的页：一句话说明是怎么回事。
    pub fn said(text: &str, base: u64) -> Leaf {
        let mut t = PageText::default();
        let chars = text.chars().count().max(1) as f32;
        let cell = |(i, c): (usize, char)| {
            let x = i as f32 / chars;
            (c, [x, 0.0, x + 1.0 / chars, 0.05])
        };
        let letters: Vec<_> = text.chars().enumerate().map(cell).collect();
        t.push_line(Flow::Right, false, letters);
        let mut l = Leaf::of(&t, base, Vec::new());
        for r in &mut l.runs {
            r.from.fill(0);
        }
        l
    }

    /// 页上第 `at` 个字前面，在哪个节点的第几个字前面。
    pub fn place(&self, at: usize) -> Option<TextPosition> {
        let i = self
            .runs
            .partition_point(|r| r.from.first().is_some_and(|f| *f <= at));
        let r = self.runs.get(i.saturating_sub(1))?;
        let n = r.from.partition_point(|f| *f < at);
        // 一行的末尾停在换行前面。
        let n = n.min(r.from.len().saturating_sub(1));
        Some(TextPosition {
            node: r.id,
            character_index: n,
        })
    }

    /// [`Leaf::place`] 反过来：这个节点的第几个字，是页上的第几个。
    pub fn spot(&self, p: TextPosition) -> Option<usize> {
        let r = self.runs.iter().find(|r| r.id == p.node)?;
        let from = r.from.get(p.character_index).copied();
        from.or(r.from.last().map(|l| l + 1))
    }

    /// 这个节点里的第一个字，是页上的第几个。
    pub fn first(&self, id: NodeId) -> Option<usize> {
        if let Some(r) = self.runs.iter().find(|r| r.id == id) {
            return r.from.first().copied();
        }
        let (_, n) = self.nodes.iter().find(|(i, _)| *i == id)?;
        n.children().iter().find_map(|k| self.first(*k))
    }

    /// 这个节点在页上的哪一块。
    pub fn area(&self, id: NodeId) -> Option<Area> {
        if let Some(r) = self.runs.iter().find(|r| r.id == id) {
            return Some(r.area);
        }
        let n = &self.nodes.iter().find(|(i, _)| *i == id)?.1;
        let b = n.bounds()?;
        Some([b.x0, b.y0, b.x1, b.y1].map(|v| v as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::{TextSelection, TreeId, TreeInfo, TreeUpdate};
    use accesskit_consumer::{NodeRef, Tree};

    /// 每个字占 0.05 宽、行高 0.1；`↩` 结尾的行只是排不下。
    fn page(lines: &[&str]) -> PageText {
        let mut t = PageText::default();
        for (n, l) in lines.iter().enumerate() {
            let (l, wraps) = match l.strip_suffix('↩') {
                Some(l) => (l, true),
                None => (*l, false),
            };
            let y = n as f32 * 0.1;
            let cell = |(i, c)| (c, [i as f32 * 0.05, y, (i + 1) as f32 * 0.05, y + 0.1]);
            let cells: Vec<_> = l.chars().enumerate().map(cell).collect();
            t.push_line(Flow::Right, wraps, cells);
        }
        t
    }

    fn tree(l: &Leaf, caret: Option<usize>) -> Tree {
        let mut doc = Node::new(Role::Document);
        doc.set_children(l.children.clone());
        if let Some(p) = caret.and_then(|c| l.place(c)) {
            doc.set_text_selection(TextSelection {
                anchor: p,
                focus: p,
            });
        }
        let mut nodes = l.nodes.clone();
        nodes.push((NodeId(1), doc));
        Tree::new(
            TreeUpdate {
                nodes,
                tree: Some(TreeInfo::new(NodeId(1))),
                tree_id: TreeId::ROOT,
                focus: NodeId(1),
            },
            true,
        )
    }

    fn told(n: &NodeRef, out: &mut Vec<String>) {
        for c in n.children() {
            match c.role() {
                Role::TextRun => {}
                Role::Label => out.push(format!("段落 {:?}", c.value().unwrap_or_default())),
                r => out.push(format!("{r:?} {:?}", c.label().unwrap_or_default())),
            }
            told(&c, out);
        }
    }

    #[test]
    fn a_tagged_page_says_more() {
        let mut t = page(&["标题", "正文", "尾巴"]);
        t.heads.push(([0.0, 0.0, 0.2, 0.1], 2));
        t.pictures = vec![[0.0, 0.0, 0.9, 0.09], [0.0, 0.3, 0.9, 0.4]];
        t.told.push(([0.05, 0.19, 0.06, 0.2], "很小的湖".into()));
        t.told.push(([0.0, 0.3, 0.9, 0.4], "".into()));
        t.links.push(PageLink {
            areas: vec![[0.05, 0.19, 0.06, 0.2]],
            to: LinkTarget::Web("https://a.b/".into()),
        });
        let l = Leaf::of(&t, 9, Vec::new());
        let role = |n: &Node| (n.role(), n.level(), n.label().map(str::to_owned));
        let node = |id: &NodeId| &l.nodes.iter().find(|(i, _)| i == id).unwrap().1;
        let all: Vec<_> = l.children.iter().map(|i| role(node(i))).collect();
        assert_eq!(
            all,
            [
                (Role::Heading, Some(1), Some("标题".to_owned())),
                (Role::Image, None, Some("图像".to_owned())),
                (Role::Label, None, None),
                (Role::Link, None, Some("很小的湖".to_owned())),
                (Role::Label, None, None),
            ]
        );
        assert_eq!(l.first(l.children[2]), Some(3));
        assert_eq!(l.first(l.children[3]), None);
    }

    #[test]
    fn a_page_reads_as_paragraphs_headings_links_and_pictures() {
        let mut t = page(&["Intro", "see the↩", "docs inter-↩", "national", "bye"]);
        t.links.push(PageLink {
            areas: vec![[0.2, 0.1, 0.36, 0.2], [0.0, 0.2, 0.21, 0.3]],
            to: LinkTarget::Page(4, None),
        });
        t.pictures.push([0.0, 0.31, 0.5, 0.39]);
        t.pictures.push([0.0, 0.0, 0.01, 0.01]);
        let l = Leaf::of(&t, 100, vec![("INTRO ".into(), 1)]);
        let tree = tree(&l, Some(0));
        let mut out = Vec::new();
        told(&tree.state().root(), &mut out);
        assert_eq!(
            out,
            [
                "Heading \"INTRO \"",
                "段落 \"see the docs international\\n\"",
                "Link \"the docs\"",
                "Image \"图像\"",
                "段落 \"bye\\n\"",
            ]
        );
        assert_eq!(l.links.len(), 1);
        // 整篇连着读。
        let doc = tree.state().root();
        assert!(doc.supports_text_ranges());
        let all = doc.document_range().text();
        assert_eq!(all, "Intro\nsee the docs international\nbye\n");
    }

    /// 夹在一段里的图片，读到那儿就说，不在这一段的前面或后面。
    #[test]
    fn a_picture_in_a_line_is_read_in_its_place() {
        let read = |t: &PageText| {
            let l = Leaf::of(t, 100, Vec::new());
            let tree = tree(&l, None);
            let mut out = Vec::new();
            fn walk(n: &NodeRef, out: &mut Vec<String>) {
                for c in n.children() {
                    match c.role() {
                        Role::TextRun => out.push(c.value().unwrap_or_default()),
                        Role::Image => out.push(format!("[{}]", c.label().unwrap_or_default())),
                        r => {
                            out.push(format!("{r:?}("));
                            walk(&c, out);
                            out.push(")".into());
                        }
                    }
                }
            }
            walk(&tree.state().root(), &mut out);
            (out.concat(), tree.state().root().document_range().text())
        };
        // 第二行的“ab”后面空出两格放图片，图片比字高得多。
        let row = |t: &mut PageText, y: f32, from: usize, s: &str, wraps: bool| {
            let cell = |(i, c)| {
                let x = (from + i) as f32 * 0.05;
                (c, [x, y, x + 0.05, y + 0.05])
            };
            t.push_line(Flow::Right, wraps, s.chars().enumerate().map(cell));
        };
        let page = |split: bool, wraps: bool| {
            let mut t = PageText::default();
            row(&mut t, 0.0, 0, "head", false);
            row(&mut t, 0.3, 0, "ab ", true);
            if split {
                row(&mut t, 0.3, 5, " cd", wraps);
            } else {
                let n = t.lines.len() - 1;
                t.chars.truncate(t.lines[n].chars.start);
                t.areas.truncate(t.lines[n].chars.start);
                t.lines.pop();
                let own = "ab ".chars().enumerate().chain((5..).zip(" cd".chars()));
                let cell = |(i, c): (usize, char)| {
                    let x = i as f32 * 0.05;
                    (c, [x, 0.3, x + 0.05, 0.35])
                };
                t.push_line(Flow::Right, wraps, own.map(cell));
            }
            row(&mut t, 0.4, 0, "ef", false);
            t.told.push(([0.15, 0.12, 0.25, 0.34], "猫".into()));
            t
        };
        for split in [false, true] {
            let (seen, all) = read(&page(split, true));
            let gap = if split { "ab  " } else { "ab " };
            assert!(
                seen.starts_with(&format!("Label(head\n)Label({}", gap.trim_end())),
                "{seen}"
            );
            assert!(seen.contains("[猫]") && seen.find("ab") < seen.find("[猫]"));
            assert!(seen.find("[猫]") < seen.find("cd"), "{seen}");
            assert!(all.contains("cd ef"), "{all}");
        }
        // 一行的开头、末尾，自己占一行。
        let mut t = PageText::default();
        row(&mut t, 0.1, 2, "ab", true);
        row(&mut t, 0.2, 0, "cd", true);
        row(&mut t, 0.5, 0, "ef", false);
        row(&mut t, 0.6, 0, "gh", false);
        for (area, name) in [
            ([0.0, 0.0, 0.1, 0.14], "一"),
            ([0.1, 0.18, 0.15, 0.24], "二"),
            ([0.0, 0.26, 0.5, 0.49], "三"),
            ([0.0, 0.7, 0.5, 0.9], "四"),
        ] {
            t.told.push((area, name.into()));
        }
        assert_eq!(read(&t).0, "Label([一]ab cd [二][三]ef\n)Label(gh\n)[四]");
        // 旁边有好几行字的插图、垫在字下面的底图，照旧。
        let mut t = PageText::default();
        row(&mut t, 0.1, 0, "ab", true);
        row(&mut t, 0.2, 0, "cd", false);
        t.told.push(([0.1, 0.08, 0.5, 0.3], "旁".into()));
        t.told.push(([0.0, 0.1, 0.5, 0.15], "底".into()));
        assert_eq!(read(&t).0, "Label(ab cd\n)[旁][底]");
    }

    /// 文字后面带的小图标和文字是同一个链接，读作一个。
    #[test]
    fn a_picture_in_a_link_belongs_to_it() {
        let mut t = page(&["ab  cd"]);
        let icon = [0.1, 0.0, 0.2, 0.1];
        t.told.push((icon, "外部".into()));
        for a in [[0.0, 0.0, 0.1, 0.1], icon] {
            t.links.push(PageLink {
                areas: vec![a],
                to: LinkTarget::Web("https://a.b/".into()),
            });
        }
        let l = Leaf::of(&t, 100, Vec::new());
        assert_eq!(l.links.len(), 1, "{:?}", l.links);
        let link = l.nodes.iter().find(|n| n.1.role() == Role::Link).unwrap();
        assert_eq!(link.1.label(), Some("ab"));
        let kids = link.1.children();
        let last = l.nodes.iter().find(|n| Some(&n.0) == kids.last()).unwrap();
        assert_eq!(last.1.label(), Some("外部"));
    }

    #[test]
    fn the_caret_and_the_page_agree() {
        let t = page(&["see the↩", "docs", "ok"]);
        let l = Leaf::of(&t, 100, Vec::new());
        for at in [0, 3, 7, 8, 12, 13, 15] {
            let p = l.place(at).unwrap();
            assert_eq!(l.spot(p), Some(at), "第 {at} 个字");
        }
        // 光标在第二行，读这一行，读这个词。
        let tree = tree(&l, Some(9));
        let doc = tree.state().root();
        let at = doc.text_selection_focus().unwrap();
        let mut line = at.to_degenerate_range();
        line.set_start(at.backward_to_line_start());
        line.set_end(at.forward_to_line_end());
        assert_eq!(line.text(), "docs\n");
    }

    #[test]
    fn long_lines_are_cut_but_stay_one_line() {
        let long = "ab ".repeat(200);
        let t = page(&[&long]);
        let l = Leaf::of(&t, 100, Vec::new());
        assert_eq!(l.runs.len(), 3);
        assert_eq!(l.place(500).map(|p| p.character_index), Some(0));
        let tree = tree(&l, None);
        assert_eq!(
            tree.state().root().document_range().text(),
            format!("{long}\n")
        );
    }

    #[test]
    fn a_page_without_letters_says_so() {
        let l = Leaf::said("此页没有文字", 7);
        let tree = tree(&l, Some(0));
        assert_eq!(
            tree.state().root().document_range().text(),
            "此页没有文字\n"
        );
        assert_eq!(l.spot(l.place(0).unwrap()), Some(0));
        assert_eq!(l.spot(l.place(9).unwrap()), Some(0));
    }
}
