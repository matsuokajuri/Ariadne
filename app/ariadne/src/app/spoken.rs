//! 正看着的内容写给屏幕阅读器（见 `crate::aloud`），它要做的事在这里做；还有用键盘走的光标。

use std::hash::{DefaultHasher, Hash, Hasher};

use accesskit::{
    Action, ActionData, ActionRequest, Affine, Live, Node, NodeId, Role, TextPosition,
    TextSelection, Vec2,
};
use ariadne_read::words::{self, Flow as Way};

use super::*;
use crate::aloud::page::{Leaf, Title};
use crate::aloud::{Aloud, Batch, Scene, who};
use crate::seek::Spot;
use crate::words::{Due, Walked};

/// 正看的这一页往前、往后各写好几页，一共不超过多少个字。
const BEFORE: u32 = 2;
const AFTER: u32 = 6;
const LETTERS: usize = 200_000;
/// 滚动的时候隔这么久才说一次。
const PACE: Duration = Duration::from_millis(60);
/// 记着编号的格子太多了，就重新编。
const CELLS: usize = 100_000;

/// 内容自己、状态那一行的编号，前面还要带上是第几份内容。
const ROOT: u64 = 1;
const STATUS: u64 = 2;

/// 写好的一页。
struct Page {
    stamp: u64,
    /// 没有字的页，说的是什么；有字的是空的。
    said: Option<String>,
    leaf: Leaf,
    nodes: Rc<Vec<(NodeId, Node)>>,
}

/// 写好的一行格子。
struct Line {
    /// 照什么写的，变了就重写。
    mark: u64,
    stamp: u64,
    nodes: Rc<Vec<(NodeId, Node)>>,
    kids: Vec<NodeId>,
}

pub struct Spoken {
    aloud: Rc<Aloud>,
    /// 第几份内容：编号里带着它，换了内容，屏幕阅读器就当是新的来念。
    round: u64,
    stamp: u64,
    pages: HashMap<u32, Page>,
    lines: HashMap<u64, Line>,
    cells: HashMap<(usize, u64, u64), u64>,
    /// 状态那一行写着什么，是照什么写的。
    status: String,
    about: Option<String>,
    /// 上次光标在哪一格。
    cursor: Option<(u64, u64)>,
    /// 往旁边走的，说这一列叫什么；上下走的，说这一行叫什么。
    across: bool,
    last: Option<Instant>,
    timer: Timer,
    /// 过一会儿再看一眼。
    later: Timer,
    /// 有屏幕阅读器开着。
    heard: bool,
    /// 文件里写着的说明。
    told: Vec<String>,
    asked: bool,
}

impl Spoken {
    pub fn new(wake: Waker) -> Spoken {
        Spoken {
            aloud: Aloud::new(wake),
            round: 0,
            stamp: 0,
            pages: HashMap::new(),
            lines: HashMap::new(),
            cells: HashMap::new(),
            status: String::new(),
            about: None,
            cursor: None,
            across: true,
            last: None,
            timer: Timer::default(),
            later: Timer::default(),
            heard: false,
            told: Vec::new(),
            asked: false,
        }
    }

    /// 换了内容。
    pub fn renew(&mut self) {
        self.round = (self.round + 1) & 0xffff;
        self.clear();
        self.told.clear();
        self.asked = false;
    }

    fn clear(&mut self) {
        self.pages.clear();
        self.lines.clear();
        self.cells.clear();
        self.status.clear();
        self.about = None;
        self.cursor = None;
        self.across = true;
    }

    fn id(&self, n: u64) -> NodeId {
        NodeId(self.round << 48 | n)
    }

    fn next(&mut self) -> u64 {
        self.stamp += 1;
        self.stamp
    }

    /// 第 `n` 页的编号，里面的东西接着它往后编。
    fn page_id(&self, n: u32) -> NodeId {
        self.id((u64::from(n) + 1) << 20)
    }

    /// 状态变了才说；刚打开时的不说，那时念的是整个内容。
    fn say(&mut self, about: String, what: impl FnOnce() -> String) {
        if self.about.as_ref() == Some(&about) {
            return;
        }
        if self.about.replace(about).is_some() {
            self.status = what();
        }
    }

    /// 要播报的一句；没有就不留一个空的在那儿。
    fn status(&self) -> Option<(NodeId, Node)> {
        if self.status.is_empty() {
            return None;
        }
        let mut n = Node::new(Role::Label);
        n.set_value(self.status.as_str());
        n.set_live(Live::Polite);
        Some((self.id(STATUS), n))
    }

    /// 这一格的编号。
    fn cell(&mut self, at: (usize, u64, u64)) -> NodeId {
        let n = self.cells.len() as u64 + 16;
        let n = *self.cells.entry(at).or_insert(n);
        // 行用的是另外一截。
        self.id(n)
    }
}

/// 逗在一起的几句，空的不算。
fn joined<'a>(all: impl IntoIterator<Item = &'a str>) -> String {
    let all = all.into_iter().map(str::trim).filter(|s| !s.is_empty());
    all.collect::<Vec<_>>().join(", ")
}

fn frame(ui: &AppWindow) -> accesskit::Rect {
    accesskit::Rect {
        x0: 0.0,
        y0: 0.0,
        x1: ui.get_area_w().max(1.0).into(),
        y1: ui.get_area_h().max(1.0).into(),
    }
}

impl App {
    // --- 说给它听 ---

    /// 内容变了，或者挪了地方。没有谁在读的时候马上就回来。
    pub(super) fn retell(&mut self) {
        let ui = self.ui.unwrap();
        if !self.spoken.aloud.wanted(ui.window()) {
            if self.spoken.last.take().is_some() {
                self.spoken.aloud.forget();
                self.spoken.clear();
            }
            return;
        }
        if self.spoken.last.is_none() {
            // 屏幕阅读器刚启动的时候，先来读，过一会儿才留下记号。
            self.after(
                &self.spoken.later,
                Duration::from_secs(2),
                App::look_for_reader,
            );
        }
        let early = self.spoken.last.map(|t| t.elapsed()).filter(|t| *t < PACE);
        match early {
            Some(_) if self.spoken.timer.running() => {}
            Some(t) => self.after(&self.spoken.timer, PACE - t, App::retell_now),
            None => self.retell_now(),
        }
    }

    fn retell_now(&mut self) {
        let ui = self.ui.unwrap();
        if !self.spoken.aloud.wanted(ui.window()) {
            return;
        }
        self.spoken.last = Some(Instant::now());
        if !self.spoken.heard {
            self.look_for_reader();
        }
        if self.item.is_some() && !std::mem::replace(&mut self.spoken.asked, true) {
            self.ask_told();
        }
        let scene = match () {
            () if self.item.is_none() => None,
            () if self.reader.is_some() => self.tell_pages(&ui),
            () if self.grid.is_some() => Some(self.tell_cells(&ui)),
            () => Some(self.tell_other(&ui)),
        };
        self.spoken.aloud.show(ui.window(), scene);
    }

    /// 它要做的事。
    pub(super) fn take_asked(&mut self) {
        let asks = self.spoken.aloud.take();
        if !asks.is_empty() && !self.spoken.heard {
            self.look_for_reader();
        }
        for q in asks {
            self.asked_to(q);
        }
    }

    /// 内容叫什么、是什么、在文件夹里第几个。
    fn root(&self, ui: &AppWindow, role: Role) -> Node {
        let mut n = Node::new(role);
        n.set_label(ui.get_name().as_str());
        let lacks = self.item.as_ref().map(|i| i.lacks.join(", "));
        let place = if self.files.len() > 1 && self.listing.is_none() {
            tf!(
                "第 {n} 个文件，共 {all} 个",
                n = self.at + 1,
                all = self.files.len()
            )
        } else {
            String::new()
        };
        let told = self.spoken.told.iter().map(String::as_str);
        let note = ui.get_note().replace("  ", " ");
        n.set_description(joined(told.chain([
            note.as_str(),
            lacks.as_deref().unwrap_or_default(),
            place.as_str(),
        ])));
        n.set_bounds(frame(ui));
        n.add_action(Action::Focus);
        n
    }

    /// 文件里自己写着的标题和说明，在后台取。
    fn ask_told(&mut self) {
        let (Some(item), Some(path)) = (&self.item, self.path().cloned()) else {
            return;
        };
        // 正文里有的不用再说。
        if self.reader.is_some() || self.grid.is_some() {
            return;
        }
        let session = Arc::clone(&item.session);
        let visit = self.visit;
        self.work("ariadne-told", move || {
            let all = ariadne_read::facts(&path, &*session);
            let own = [t!("标题"), t!("说明"), t!("备注")];
            let rows = all.into_iter().flat_map(|f| f.rows);
            let rows = rows.filter(|(k, _)| own.contains(&k.as_str()));
            let mut said: Vec<String> = Vec::new();
            for (_, v) in rows {
                if !said.contains(&v) {
                    said.push(v);
                }
            }
            Some(Reply::Told(visit, said))
        });
    }

    pub(super) fn told(&mut self, all: Vec<String>) {
        self.spoken.told = all;
    }

    // --- 文档 ---

    /// 光标要走过去的、屏幕阅读器要接着念的几页，字也先取来。
    pub(super) fn near_pages(&self) -> Vec<u32> {
        let (Some(r), Some(ui)) = (&self.reader, self.ui.upgrade()) else {
            return Vec::new();
        };
        let read = self.spoken.aloud.wanted(ui.window());
        if !read && !r.words.browsing {
            return Vec::new();
        }
        let at = r.words.caret_page().filter(|_| r.words.browsing);
        let at = at.unwrap_or(r.page());
        let (before, after) = if read { (BEFORE, AFTER) } else { (1, 1) };
        let last = r.strip.count().saturating_sub(1);
        // 近的先取。
        let mut v: Vec<u32> =
            (at.saturating_sub(before)..=at.saturating_add(after).min(last)).collect();
        v.sort_by_key(|n| n.abs_diff(at));
        v
    }

    /// 目录里说在第 `n` 页上的标题。
    fn titles(&self, n: u32) -> Vec<Title> {
        let all = self.item.as_ref().and_then(|i| i.contents.as_deref());
        let all = all.unwrap_or_default().iter().zip(&self.chapters);
        let own = all.filter(|(_, p)| **p == n);
        own.map(|(e, _)| (e.title.trim().to_owned(), e.depth as usize))
            .collect()
    }

    /// 写好第 `n` 页，写过的就用写过的。返回页上有多少字；字还没取来、后面的不必再写是 `None`。
    fn write_page(&mut self, n: u32, must: bool) -> Option<usize> {
        let r = self.reader.as_ref()?;
        let t = r.words.texts.got(n);
        let why = r.broken.get(&n);
        let said = match (&t, why) {
            (Some(t), _) if !t.is_empty() => None,
            (_, Some(why)) => Some(why.clone()),
            (Some(_), _) => Some(t!("此页没有可以朗读的文字").to_owned()),
            (None, _) if must => Some(t!("正在读取此页…").to_owned()),
            (None, _) => return None,
        };
        let long = t.as_ref().map_or(0, |t| t.chars.len());
        if self.spoken.pages.get(&n).is_some_and(|p| p.said == said) {
            return Some(long);
        }
        let base = self.spoken.page_id(n).0;
        let leaf = match (&said, &t) {
            (None, Some(t)) => Leaf::of(t, base, self.titles(n)),
            (Some(s), _) => Leaf::said(s, base),
            _ => return None,
        };
        let page = Page {
            stamp: self.spoken.next(),
            said,
            nodes: Rc::new(leaf.nodes.clone()),
            leaf,
        };
        self.spoken.pages.insert(n, page);
        Some(long)
    }

    /// 从 `at` 往两边写哪几页，中间不缺。
    fn write_pages(&mut self, at: u32, count: u32, seen: &[Placed]) -> Vec<u32> {
        let mut room = LETTERS.saturating_sub(self.write_page(at, true).unwrap_or(0));
        let mut all = vec![at];
        let after: Vec<u32> = (at + 1..count).take(AFTER as usize).collect();
        let before: Vec<u32> = (0..at).rev().take(BEFORE as usize).collect();
        for side in [after, before] {
            for n in side {
                let Some(long) = self.write_page(n, false).filter(|l| *l <= room) else {
                    break;
                };
                room -= long;
                all.push(n);
            }
        }
        for p in seen {
            if !all.contains(&p.page) && self.write_page(p.page, false).is_some() {
                all.push(p.page);
            }
        }
        all.sort_unstable();
        self.spoken
            .pages
            .retain(|n, _| all.binary_search(n).is_ok());
        all
    }

    /// 光标或者选中的一头，在写好的几页里是哪儿；在别的页上的，算在离它最近的头或尾。
    fn position(&self, pages: &[u32], s: Spot) -> Option<TextPosition> {
        let (n, at) = match pages.binary_search(&s.page) {
            Ok(i) => (pages[i], s.at),
            Err(0) => (*pages.first()?, 0),
            Err(i) => (pages[i - 1], usize::MAX),
        };
        self.spoken.pages.get(&n)?.leaf.place(at)
    }

    fn tell_pages(&mut self, ui: &AppWindow) -> Option<Scene> {
        let r = self.reader.as_ref()?;
        let (count, seen, page) = (r.strip.count(), r.strip.seen(), r.page());
        // 放映的时候光标留在原来的页上，读的是正放着的这一张。
        let shows = self.show.is_some();
        let caret = r.words.caret_page();
        let caret = caret.filter(|_| r.words.browsing && !shows);
        let at = caret.unwrap_or(page).min(count.saturating_sub(1));
        let pages = self.write_pages(at, count, &seen);

        let r = self.reader.as_ref()?;
        // 没有光标的，算停在露着的第一行。
        let top = || {
            let p = seen.iter().find(|p| p.page == at);
            let t = r.words.texts.got(at);
            let down = p.map_or(0.0, |p| -p.y / p.h);
            let first = t.and_then(|t| words::first_from(&t, down));
            let s = Spot {
                page: at,
                at: first.unwrap_or(0),
            };
            (s, s)
        };
        let ends = r.words.ends().filter(|_| !shows);
        let (from, to) = ends.unwrap_or_else(top);
        let selection = self
            .position(&pages, from)
            .zip(self.position(&pages, to))
            .map(|(anchor, focus)| TextSelection { anchor, focus });

        let called = tf!(
            "第 {page} 页，共 {all} 页",
            page = r.numbers.called(page),
            all = count
        );
        let found = r.words.found_in();
        let found = found.map(|(n, text)| {
            let page = tf!("第 {page} 页", page = r.numbers.called(n));
            ariadne_lang::pair(&page, text.trim())
        });
        // 找到的一处比到了第几页要紧。
        let about = found.clone().unwrap_or_else(|| called.clone());
        self.spoken.say(about, || found.unwrap_or(called));

        let r = self.reader.as_ref()?;
        let mut own = Vec::new();
        for n in &pages {
            let Some(p) = self.spoken.pages.get(n) else {
                continue;
            };
            let (w, h) = r.strip.size(*n);
            let at = seen.iter().find(|p| p.page == *n);
            let (x, y) = at.map_or_else(
                || {
                    // 没露着的，在露着的上面或者下面。
                    let up = seen.first().is_some_and(|s| *n < s.page);
                    (0.0, if up { -h } else { r.strip.win.1 + 1.0 })
                },
                |p| (p.x, p.y),
            );
            // 只有一页的，不用说这是哪一页。
            let mut g = Node::new(if count > 1 {
                Role::Group
            } else {
                Role::GenericContainer
            });
            if count > 1 {
                g.set_label(tf!("第 {page} 页", page = r.numbers.called(*n)));
            }
            g.set_children(p.leaf.children.clone());
            g.set_transform(
                Affine::translate(Vec2::new(x.into(), y.into()))
                    * Affine::scale_non_uniform(w.max(1.0).into(), h.max(1.0).into()),
            );
            g.set_bounds(accesskit::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 1.0,
                y1: 1.0,
            });
            own.push((self.spoken.page_id(*n), g));
        }
        own.extend(self.spoken.status());
        let mut root = self.root(ui, Role::Document);
        root.set_children(own.iter().map(|(i, _)| *i).collect::<Vec<_>>());
        // 不写的话，整篇字会被当成它的值，一打开就从头念到尾。
        root.set_value("");
        root.add_action(Action::SetTextSelection);
        if let Some(s) = selection {
            root.set_text_selection(s);
        }
        let id = self.spoken.id(ROOT);
        own.push((id, root));
        let batches = pages.iter().filter_map(|n| {
            let p = self.spoken.pages.get(n)?;
            Some(Batch {
                key: u64::from(*n),
                stamp: p.stamp,
                nodes: Rc::clone(&p.nodes),
            })
        });
        Some(Scene {
            root: id,
            focus: id,
            batches: batches.collect(),
            own,
        })
    }

    // --- 表格 ---

    /// 一格念出来是什么。
    fn cell_said(g: &Grid, area: [u64; 4]) -> String {
        let s = g.spot(area[0], area[1]);
        let text = s.text.trim();
        if text.is_empty() {
            tf!("空白 {cell}", cell = s.name)
        } else {
            format!("{text} {}", s.name)
        }
    }

    fn cell_node(g: &Grid, c: &crate::cells::Cell) -> Node {
        let mut n = Node::new(Role::Cell);
        n.set_label(Self::cell_said(g, c.area));
        n.set_bounds(accesskit::Rect {
            x0: c.x.0.into(),
            y0: 0.0,
            x1: c.x.1.into(),
            y1: c.h.into(),
        });
        n.add_action(Action::Focus);
        n
    }

    fn tell_cells(&mut self, ui: &AppWindow) -> Scene {
        if self.spoken.cells.len() > CELLS {
            self.spoken.cells.clear();
            self.spoken.lines.clear();
        }
        let id = self.spoken.id(ROOT);
        let mut root = self.root(ui, Role::Table);
        let Some(g) = &self.grid else {
            return Scene {
                root: id,
                focus: id,
                batches: Vec::new(),
                own: vec![(id, root)],
            };
        };
        let (tab, at) = (g.tab, g.cursor());
        let rows = g.heard(ui);
        let (name, extent, chart) = g.sheet();
        let called = ariadne_lang::pair(if chart { t!("图表") } else { t!("工作表") }, name);
        root.set_value(if chart {
            called.clone()
        } else {
            format!("{name}, {extent}")
        });

        // 换了表、选了一片、点了文本框，都说一声；光标走到哪儿它自己会念。
        let range = g.range().map(|a| {
            let name = |r, c| g.spot(r, c).name;
            tf!(
                "已选择 {from} 到 {to}",
                from = name(a[0], a[1]),
                to = name(a[2], a[3])
            )
        });
        let boxed = g.boxed().map(|t| ariadne_lang::pair(t!("文本框"), t));
        let what = boxed.or(range).unwrap_or(called);
        self.spoken.say(what.clone(), || what);

        // 光标往旁边走就说列名，上下走就说行名。
        if let Some(was) = self.spoken.cursor.replace(at)
            && was != at
        {
            self.spoken.across = was.1 != at.1;
        }
        let (column, row) = g.heads();
        let head = if self.spoken.across { column } else { row };

        let mut own = Vec::new();
        let mut batches = Vec::new();
        let mut kids = Vec::new();
        let mut focus = id;
        for l in &rows {
            // 一行的格子和它们横着的位置没变，就不用重写。
            let mut h = DefaultHasher::new();
            (tab, l.cells.len(), l.row == at.0).hash(&mut h);
            for c in &l.cells {
                (c.area, c.x.0.to_bits(), c.x.1.to_bits(), c.h.to_bits()).hash(&mut h);
                (c.area[..2] == [at.0, at.1]).hash(&mut h);
            }
            let mark = h.finish();
            let Some(g) = &self.grid else { break };
            let old = self.spoken.lines.get(&l.row);
            if old.is_none_or(|o| o.mark != mark) {
                let (mut nodes, mut kids) = (Vec::new(), Vec::new());
                for c in &l.cells {
                    let own = self.spoken.cell((tab, c.area[0], c.area[1]));
                    kids.push(own);
                    // 光标那一格另外写。
                    if c.area[..2] != [at.0, at.1] {
                        nodes.push((own, Self::cell_node(g, c)));
                    }
                }
                let line = Line {
                    mark,
                    stamp: self.spoken.next(),
                    nodes: Rc::new(nodes),
                    kids,
                };
                self.spoken.lines.insert(l.row, line);
            }
            if let Some(c) = l.cells.iter().find(|c| c.area[..2] == [at.0, at.1]) {
                let s = g.spot(at.0, at.1);
                let mut n = Self::cell_node(g, c);
                let formula = s.formula.map(|f| ariadne_lang::pair(t!("公式"), &f));
                let note = g.note_of(at).map(|t| ariadne_lang::pair(t!("批注"), t));
                n.set_description(joined([
                    head.as_str(),
                    formula.as_deref().unwrap_or_default(),
                    note.as_deref().unwrap_or_default(),
                ]));
                focus = self.spoken.cell((tab, at.0, at.1));
                own.push((focus, n));
            }
            let Some(line) = self.spoken.lines.get(&l.row) else {
                continue;
            };
            batches.push(Batch {
                key: l.row,
                stamp: line.stamp,
                nodes: Rc::clone(&line.nodes),
            });
            // 行号能到几百万，和格子的编号分开。
            let i = self.spoken.id(1 << 47 | l.row);
            // 只为了摆位置，不念。
            let mut n = Node::new(Role::GenericContainer);
            n.set_children(line.kids.clone());
            n.set_transform(Affine::translate(Vec2::new(0.0, l.y.into())));
            n.set_bounds(accesskit::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: ui.get_area_w().max(1.0).into(),
                y1: l.h.into(),
            });
            kids.push(i);
            own.push((i, n));
        }
        self.spoken
            .lines
            .retain(|r, _| rows.iter().any(|l| l.row == *r));
        if let Some(s) = self.spoken.status() {
            kids.push(s.0);
            own.push(s);
        }
        root.set_children(kids);
        own.push((id, root));
        Scene {
            root: id,
            focus,
            batches,
            own,
        }
    }

    // --- 图片、影音、模型这些 ---

    fn tell_other(&mut self, ui: &AppWindow) -> Scene {
        let role = if desk::moves(self.desk()) {
            Role::Group
        } else {
            Role::Image
        };
        let mut root = self.root(ui, role);
        let page = self.item.as_ref().filter(|i| i.pages > 1).map(|i| {
            let all = tf!("第 {n} 张，共 {all} 张", n = i.page + 1, all = i.pages);
            joined([i.label.as_str(), all.as_str()])
        });
        if let Some(p) = page {
            root.set_value(p.as_str());
            self.spoken.say(p.clone(), || p);
        }
        let id = self.spoken.id(ROOT);
        let mut own = Vec::from_iter(self.spoken.status());
        root.set_children(own.iter().map(|(i, _)| *i).collect::<Vec<_>>());
        own.push((id, root));
        Scene {
            root: id,
            focus: id,
            batches: Vec::new(),
            own,
        }
    }

    // --- 它要做的 ---

    fn asked_to(&mut self, q: ActionRequest) {
        let id = q.target_node;
        if id.0 >> 48 != self.spoken.round {
            return;
        }
        let ui = self.ui.unwrap();
        let cell = || {
            let cells = self.spoken.cells.iter();
            let own = cells.filter(|(_, n)| self.spoken.id(**n) == id);
            own.map(|(at, _)| *at).next()
        };
        let page = ((id.0 & 0xffff_ffff_ffff) >> 20)
            .checked_sub(1)
            .and_then(|n| u32::try_from(n).ok());
        match (q.action, q.data) {
            (Action::Focus, _) => {
                ui.invoke_back_to_keys();
                let at = cell().filter(|_| self.grid.is_some());
                if let (Some((_, row, column)), Some(g)) = (at, &mut self.grid) {
                    g.choose_cell(&ui, (row, column));
                    self.layout();
                    return;
                }
                // 停到一段、一个标题、一个链接上，光标跟着过去。
                let to = page.and_then(|n| {
                    let at = self.spoken.pages.get(&n)?.leaf.first(id)?;
                    Some(Spot { page: n, at })
                });
                let to = to.filter(|_| self.browses());
                if let (Some(to), Some(r)) = (to, &mut self.reader) {
                    r.words.select(to, to);
                    self.show_caret();
                }
            }
            (Action::Click, _) => {
                let p = page.and_then(|n| self.spoken.pages.get(&n));
                let to = p.and_then(|p| p.leaf.links.iter().find(|(i, _)| *i == id));
                if let Some((_, to)) = to {
                    let to = to.clone();
                    self.follow_plainly(&to);
                }
            }
            (Action::ScrollIntoView, _) => {
                let Some(n) = page else { return };
                let area = self.spoken.pages.get(&n).and_then(|p| p.leaf.area(id));
                if let (Some(a), Some(r)) = (area, &mut self.reader) {
                    r.stop();
                    r.strip.reveal(n, a);
                    self.layout();
                }
            }
            (Action::SetTextSelection, Some(ActionData::SetTextSelection(s))) => {
                let spot = |p: TextPosition| {
                    let n = ((p.node.0 & 0xffff_ffff_ffff) >> 20).checked_sub(1)?;
                    let page = u32::try_from(n).ok()?;
                    let at = self.spoken.pages.get(&page)?.leaf.spot(p)?;
                    Some(Spot { page, at })
                };
                let (Some(from), Some(to)) = (spot(s.anchor), spot(s.focus)) else {
                    return;
                };
                if let Some(r) = &mut self.reader {
                    r.words.select(from, to);
                    self.show_caret();
                }
            }
            _ => {}
        }
    }

    // --- 光标浏览 ---

    /// 电脑上刚刚有、刚刚没有屏幕阅读器：回到这个窗口、有谁来读内容的时候看一眼。
    pub fn look_for_reader(&mut self) {
        self.note_reader();
        self.add_tags();
    }

    /// 先打开了文档，后来才启动屏幕阅读器：排版的时候没有写上哪里是标题、图片上是什么，
    /// 重新排一次，还停在原来那儿。
    pub(super) fn add_tags(&mut self) {
        if !self.spoken.heard {
            return;
        }
        if self.loading {
            let wait = Duration::from_millis(200);
            return self.after(&self.spoken.later, wait, App::add_tags);
        }
        let item = self.item.as_ref();
        if item.is_some_and(|i| ariadne_read::untagged(&*i.session)) {
            self.reload(false);
        }
    }

    pub(super) fn note_reader(&mut self) {
        let heard = who::listens();
        ariadne_read::set_heard(heard);
        if std::mem::replace(&mut self.spoken.heard, heard) != heard {
            self.follow_caret();
            self.stirred();
        }
    }

    /// 有屏幕阅读器在用。
    pub fn heard(&self) -> bool {
        self.spoken.heard
    }

    fn browses(&self) -> bool {
        match settings::now().caret {
            0 => self.spoken.heard,
            n => n == 1,
        }
    }

    /// 照设置和屏幕阅读器，光标该不该有。
    pub(super) fn follow_caret(&mut self) {
        let on = self.browses();
        let Some(r) = &mut self.reader else { return };
        if r.words.browsing != on {
            r.words.browsing = on;
            self.layout();
        }
    }

    /// 按 F7。
    fn toggle_caret(&mut self) {
        if self.reader.is_none() {
            return self.toast(t!("仅支持在文档中使用光标浏览"));
        }
        let on = !self.browses();
        let heard = self.spoken.heard;
        settings::change(|s| {
            s.caret = match on {
                _ if on == heard => 0,
                true => 1,
                false => 2,
            }
        });
        self.follow_caret();
        self.show_options();
        self.toast(if on {
            t!("光标浏览已启用")
        } else {
            t!("光标浏览已关闭")
        });
    }

    /// 光标露出来，说一声到了哪儿。
    fn show_caret(&mut self) {
        let Some(r) = &mut self.reader else { return };
        r.stop();
        if let Some((page, area)) = r.words.caret_area() {
            r.strip.reveal(page, area);
        } else if let Some(n) = r.words.caret_page().filter(|n| *n != r.page()) {
            r.strip.go(n);
        }
        self.layout();
        self.retell_now();
    }

    /// 画面自己翻到了别处，光标跟到露着的第一行。
    pub(super) fn caret_follows(&mut self) {
        if let Some(r) = &mut self.reader {
            r.words.head_for(Due::Top, false);
        }
    }

    /// 走光标的几个动作；不是的话返回 `false`。
    pub(super) fn walk_caret(&mut self, a: Act) -> bool {
        use words::Walk;
        if a == Act::Caret {
            self.toggle_caret();
            return true;
        }
        let Some(r) = self.reader.as_mut().filter(|r| r.words.browsing) else {
            return false;
        };
        let pages = r.strip.count();
        let (how, forward, more) = match a {
            Act::Walk(x, y, more) => {
                // 从右往左写的、竖着写的，往哪边是下一个字、下一行不一样。
                let (how, forward) = match (r.words.caret_flow(), y != 0) {
                    (Way::Right | Way::Left, true) => (Walk::Line, y > 0),
                    (Way::Right, _) => (Walk::Letter, x > 0),
                    (Way::Left, _) => (Walk::Letter, x < 0),
                    (Way::Down, true) => (Walk::Letter, y > 0),
                    (Way::Up, true) => (Walk::Letter, y < 0),
                    (Way::Down | Way::Up, _) => (Walk::Line, x < 0),
                };
                (how, forward, more)
            }
            Act::WalkWord(forward) => (Walk::Word, forward, true),
            Act::WalkEdge(start, more) => (Walk::Edge, !start, more),
            Act::WalkEnd(start, more) => {
                r.stop();
                r.words.head_for(
                    if start {
                        Due::Head(0)
                    } else {
                        Due::Tail(pages.saturating_sub(1))
                    },
                    more,
                );
                if start {
                    r.strip.go(0);
                } else {
                    r.strip.go_end();
                }
                self.layout();
                return true;
            }
            Act::Follow => {
                if let Some(to) = r.words.caret_link() {
                    self.follow_plainly(&to);
                }
                return true;
            }
            _ => return false,
        };
        match r.words.walk(how, forward, more, pages) {
            Walked::Here => self.show_caret(),
            Walked::Wait => self.layout(),
            Walked::End => self.toast(if forward {
                t!("已到达末尾")
            } else {
                t!("已到达开头")
            }),
        }
        true
    }

    /// 键盘打开快捷菜单：在光标、选中的格子旁边，没有就在中间。
    pub(super) fn open_menu(&mut self) {
        let ui = self.ui.unwrap();
        if self.item.is_none() || self.show.is_some() {
            return;
        }
        let middle = (ui.get_area_w() / 2.0, ui.get_area_h() / 2.0);
        if let Some(g) = &mut self.grid {
            let c = ui.global::<crate::Cells>();
            let at = g.beside(&ui).unwrap_or(middle);
            let left = if c.get_turned() { 0.0 } else { c.get_gutter() };
            return self.cell_menu((at.0 - left, at.1 - c.get_strip()));
        }
        let at = self.reader.as_ref().and_then(|r| {
            let (page, a) = r.words.caret_area()?;
            let p = r.strip.seen().into_iter().find(|p| p.page == page)?;
            let at = (p.x + a[2] * p.w, p.y + a[3] * p.h);
            let (w, h) = r.strip.win;
            ((0.0..w).contains(&at.0) && (0.0..h).contains(&at.1)).then_some(at)
        });
        let at = at.unwrap_or(middle);
        self.click(at.0, at.1, true);
    }
}
