//! 审阅：别人写的批注，和改过没定下来的字（修订）。
//!
//! 换成网页时只在字上记下归第几条管（`data-rc`），删掉的字没有地方，记在旁边那个字的
//! 前面或者后面（`data-rb`、`data-ra`）；排完以后由 `page.js` 量出它们在哪一页、哪几块。

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use specular_decode::page_text::Area;
pub use specular_decode::remark::Mark;
use specular_decode::remark::{Remark, Verdict};

use super::xml::{El, Node, Package, Rels, escape};

/// 修订是照改好的样子排，还是把改动标出来。
static MARKUP: AtomicBool = AtomicBool::new(false);

/// 之后打开的文档把改动标出来：加的画线，删的划掉。
pub fn set_markup(on: bool) {
    MARKUP.store(on, Ordering::Relaxed);
}

pub fn markup() -> bool {
    MARKUP.load(Ordering::Relaxed)
}

/// 每个人一种颜色；和 `page.css` 里的 `.r0`–`.r7` 是一套。
const PEOPLE: [[u8; 3]; 8] = [
    [0xc0, 0x39, 0x2b],
    [0x1f, 0x6f, 0xb2],
    [0x2e, 0x7d, 0x32],
    [0x8e, 0x44, 0xad],
    [0xb9, 0x77, 0x0e],
    [0x11, 0x7a, 0x65],
    [0xad, 0x14, 0x57],
    [0x5d, 0x40, 0x37],
];

/// 一条里最多留这么多字的原文。
const QUOTE: usize = 400;
/// 一条批注、一处改动最多这么多字。
const LONG: usize = 20_000;

/// 一条批注或者一处改动。
#[derive(Clone, Debug)]
pub struct Draft {
    pub mark: Mark,
    pub author: String,
    pub date: String,
    pub text: String,
    /// 说的是原文里的哪些字。
    pub quote: String,
    pub done: bool,
    pub depth: u32,
    pub page: Option<u32>,
    pub areas: Vec<Area>,
}

impl Draft {
    pub fn new(mark: Mark, author: &str, date: &str) -> Draft {
        Draft {
            mark,
            author: author.trim().to_owned(),
            date: day(date),
            text: String::new(),
            quote: String::new(),
            done: false,
            depth: 0,
            page: None,
            areas: Vec::new(),
        }
    }

    pub fn finish(self) -> Remark {
        Remark {
            page: self.page,
            areas: self.areas,
            mark: self.mark,
            author: self.author.into(),
            date: self.date.into(),
            text: self.text.trim().into(),
            quote: self.quote.trim().into(),
            color: None,
            verdict: self.done.then_some(Verdict::Completed),
            depth: self.depth,
        }
    }
}

/// `2024-05-01T13:20:00Z` 写成 `2024-05-01 13:20`；看不懂的照原样。
pub fn day(s: &str) -> String {
    let s = s.trim();
    match s.split_once('T') {
        Some((d, t)) if d.len() >= 8 => match t.get(..5) {
            Some("00:00") | None => d.to_owned(),
            Some(t) => format!("{d} {t}"),
        },
        _ => s.to_owned(),
    }
}

/// 世界时间换成这里的时间。
pub fn local(utc: &str) -> String {
    let n = |r: std::ops::Range<usize>| utc.get(r)?.parse::<u16>().ok();
    let get = || Some([n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?]);
    let Some([year, month, day, hour, minute]) = get() else {
        return utc.to_owned();
    };
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::SYSTEMTIME;
        let from = SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDay: day,
            wHour: hour,
            wMinute: minute,
            ..Default::default()
        };
        let mut t = SYSTEMTIME::default();
        // SAFETY: 两个指针都指着这里的结构，时区用系统现在的。
        #[allow(unsafe_code)]
        let done = unsafe {
            windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime(None, &from, &mut t)
        };
        if done.is_ok() {
            return format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
            );
        }
    }
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}")
}

/// 上一处改动，紧挨着的同一个人同一时候的改动并进去。
#[derive(Clone, Debug, PartialEq)]
struct Last {
    at: usize,
    author: String,
    date: String,
}

#[derive(Default)]
pub struct Review {
    pub list: Vec<Draft>,
    /// 批注的编号是第几条。
    ids: HashMap<String, usize>,
    /// 每条批注后面跟着的回复。
    answers: HashMap<usize, Vec<usize>>,
    /// 在文中出现的先后。
    order: Vec<usize>,
    /// 正在写的字归哪几条批注管。
    open: Vec<usize>,
    /// 正在写的字是哪几处改动。
    changes: Vec<usize>,
    /// 等着记在下一个字前面的。
    points: Vec<usize>,
    /// 头尾分开写着的改动，编号是第几处。
    spans: HashMap<String, usize>,
    last: Option<Last>,
    /// 改动标出来。
    pub markup: bool,
    /// 有没有改动。
    pub changed: bool,
    /// 有哪些人，照头一次出现的先后；`list` 里数过了几条。
    people: Vec<String>,
    counted: usize,
}

const LETTER: &str = "<span class=\"t ";
const LINKED: &str = "<span data-h=\"";
const PICTURE: &str = "<span class=\"il\" ";

impl Review {
    pub fn read(pkg: &Package, rels: &Rels) -> Review {
        let mut r = Review {
            markup: markup(),
            ..Review::default()
        };
        let Some(part) = rels.of("comments").and_then(|p| pkg.xml(p)) else {
            return r;
        };
        // 回复、已解决记在另一个零件里，靠批注最后一段的编号对上。
        let more = rels.of("commentsExtended").and_then(|p| pkg.xml(p));
        let mut threads: HashMap<&str, (Option<&str>, bool)> = HashMap::new();
        for e in more.iter().flat_map(|m| m.all("w14:commentEx")) {
            if let Some(id) = e.at("w14:paraId") {
                let done = e.flag("w14:done") == Some(true);
                threads.insert(id, (e.at("w14:paraIdParent"), done));
            }
        }
        let mut by_para: HashMap<&str, usize> = HashMap::new();
        // 每条批注：最后一段的编号，回的是哪一条（别的格式换过来的直接写着）。
        let mut paras = Vec::new();
        for c in part.all("comment") {
            let Some(id) = c.at("id") else { continue };
            let mut d = Draft::new(
                Mark::Note,
                c.at("author").unwrap_or(""),
                c.at("date").unwrap_or(""),
            );
            d.text = words(c);
            d.done = c.flag("done") == Some(true);
            let at = r.list.len();
            r.ids.insert(id.to_owned(), at);
            let own: Vec<&str> = c.all("p").filter_map(|p| p.at("w14:paraId")).collect();
            by_para.extend(own.iter().map(|p| (*p, at)));
            paras.push((at, own.last().copied(), c.at("parent")));
            r.list.push(d);
        }
        let mut to: Vec<Option<usize>> = vec![None; r.list.len()];
        for (at, para, parent) in paras {
            let known = para.and_then(|p| threads.get(p));
            r.list[at].done |= known.is_some_and(|k| k.1);
            to[at] = known
                .and_then(|k| by_para.get(k.0?).copied())
                .or_else(|| r.ids.get(parent?).copied());
        }
        for at in 0..to.len() {
            // 往上数到头；绕成圈的当作没有回谁。
            let up = |i: &usize| to[*i];
            let depth = std::iter::successors(to[at], up).take(to.len()).count();
            if let Some(p) = to[at].filter(|_| depth < to.len()) {
                r.list[at].depth = depth as u32;
                r.answers.entry(p).or_default().push(at);
            }
        }
        r
    }

    /// 位置已经知道的一条；`to` 是它回的那一条。返回是第几条。
    pub fn push(&mut self, mut d: Draft, to: Option<usize>) -> usize {
        let at = self.list.len();
        match to {
            Some(to) => {
                d.depth = self.list[to].depth + 1;
                self.answers.entry(to).or_default().push(at);
            }
            None => self.order.push(at),
        }
        self.list.push(d);
        at
    }

    /// 批注管的一段从这儿开始。
    pub fn start(&mut self, id: Option<&str>) {
        let Some(&at) = id.and_then(|id| self.ids.get(id)) else {
            return;
        };
        // 回复和它回的那条管着同样的字，不用再记一遍。
        if self.list[at].depth == 0 && !self.open.contains(&at) {
            self.open.push(at);
            self.meet(at);
        }
    }

    pub fn end(&mut self, id: Option<&str>) {
        if let Some(at) = id.and_then(|id| self.ids.get(id)) {
            self.open.retain(|o| o != at);
        }
    }

    /// 批注写在这儿：没说管哪些字的，就是这一处。
    pub fn at(&mut self, id: Option<&str>) {
        let Some(&at) = id.and_then(|id| self.ids.get(id)) else {
            return;
        };
        if self.list[at].depth == 0 && !self.order.contains(&at) {
            self.meet(at);
            self.points.push(at);
        }
    }

    fn meet(&mut self, at: usize) {
        self.order.push(at);
    }

    /// 改动的头尾分开写着的（开放文档）：从 `e` 开始。
    pub fn enter(&mut self, e: &El) {
        let mark = match e.at("kind") {
            Some("ins") => Mark::Added,
            Some("moveTo") => Mark::MovedHere,
            _ => Mark::Restyled,
        };
        let at = if mark == Mark::Restyled {
            self.restyle(e, t!("格式更改").into());
            self.changes.last().copied()
        } else {
            Some(self.begin(mark, e))
        };
        if let (Some(id), Some(at)) = (e.at("id"), at) {
            self.spans.insert(id.to_owned(), at);
        }
    }

    pub fn leave(&mut self, e: &El) {
        let at = e.at("id").and_then(|id| self.spans.remove(id));
        if let Some(i) = at.and_then(|at| self.changes.iter().rposition(|c| *c == at)) {
            self.changes.remove(i);
        }
    }

    /// 改动的一段开始了；返回是第几处。
    pub fn begin(&mut self, mark: Mark, e: &El) -> usize {
        self.changed = true;
        let author = e.at("author").unwrap_or("").to_owned();
        let date = e.at("date").unwrap_or("").to_owned();
        let same = self
            .last
            .as_ref()
            .filter(|l| l.author == author && l.date == date && self.list[l.at].mark == mark);
        let at = same.map_or(self.list.len(), |l| l.at);
        if at == self.list.len() {
            self.list.push(Draft::new(mark, &author, &date));
            self.meet(at);
        }
        self.last = Some(Last { at, author, date });
        self.changes.push(at);
        at
    }

    pub fn finish(&mut self) {
        self.changes.pop();
    }

    /// 写下了这些字：批注管着的、改动里的都记一份。
    pub fn hear(&mut self, s: &str) {
        if self.open.is_empty() && self.changes.is_empty() {
            return;
        }
        for &i in &self.open {
            add(&mut self.list[i].quote, s, QUOTE);
        }
        for (n, &i) in self.changes.iter().enumerate() {
            // 套着的两处并成了一处的，只记一遍。
            if self.changes[..n].contains(&i) {
                continue;
            }
            let d = &mut self.list[i];
            let to = if d.mark == Mark::Restyled {
                &mut d.quote
            } else {
                &mut d.text
            };
            add(to, s, LONG);
        }
    }

    /// 删掉的一段，不画出来，只记下说了什么、在哪儿。`by` 上写着是谁删的。
    pub fn gone(&mut self, mark: Mark, by: &El, what: &El) {
        self.changed = true;
        let said = spoken(what, false);
        if said.is_empty() {
            return;
        }
        let new = self.list.len();
        let at = self.begin(mark, by);
        self.finish();
        add(&mut self.list[at].text, &said, LONG);
        if at == new {
            self.points.push(at);
        }
    }

    /// 接下来的字改过样子，`what` 是改了什么；写完了调 [`Review::finish`]。
    pub fn restyle(&mut self, by: &El, what: String) {
        let new = self.list.len();
        let at = self.begin(Mark::Restyled, by);
        if at == new {
            self.list[at].text = what;
        }
    }

    /// 整段的样子改了，记在段落开头。
    pub fn reshaped(&mut self, by: &El, what: String) {
        if what.is_empty() {
            return;
        }
        let new = self.list.len();
        self.restyle(by, what);
        self.finish();
        if self.list.len() > new {
            self.points.push(new);
        }
    }

    /// 刚写好的一串字，记上归哪几条管。
    pub fn tie(&mut self, html: String) -> String {
        if html.is_empty() {
            return html;
        }
        if self.changes.is_empty() && !html.starts_with("<!") {
            self.last = None;
        }
        if self.open.is_empty() && self.changes.is_empty() && self.points.is_empty() {
            return html;
        }
        let mut s = html;
        let mut all: Vec<usize> = self.open.clone();
        all.extend(&self.changes);
        if !all.is_empty() {
            let ids = join(&all);
            for tag in [LETTER, LINKED, PICTURE] {
                s = s.replace(
                    tag,
                    &tag.replacen("<span ", &format!("<span data-rc=\"{ids}\" "), 1),
                );
            }
            if self.markup
                && let Some(at) = self.changes.last()
            {
                let look = self.look(*at);
                s = s.replace(" class=\"t ", &format!(" class=\"t {look} "));
            }
        }
        if !self.points.is_empty()
            && let Some(i) = s.find(" class=\"t ")
        {
            let ids = join(&std::mem::take(&mut self.points));
            s.insert_str(i, &format!(" data-rb=\"{ids}\""));
        }
        s
    }

    /// 一段写完了，还没有地方记的记在最后一个字后面。
    pub fn settle(&mut self, parts: &mut [String]) {
        self.last = None;
        if self.points.is_empty() {
            return;
        }
        for p in parts.iter_mut().rev() {
            if let Some(i) = p.rfind(" class=\"t ") {
                let ids = join(&std::mem::take(&mut self.points));
                p.insert_str(i, &format!(" data-ra=\"{ids}\""));
                return;
            }
        }
    }

    /// 一处改动画成什么样：加的画线，删的划掉，每个人一种颜色。
    fn look(&mut self, at: usize) -> String {
        let who = self.who(at);
        let how = match self.list[at].mark {
            Mark::Added => "ra",
            Mark::Removed => "rd",
            Mark::MovedHere => "ra rm",
            Mark::MovedAway => "rd rm",
            _ => return "rs".into(),
        };
        format!("{how} r{who}")
    }

    /// 第 `at` 条是谁的，用哪种颜色。
    fn who(&mut self, at: usize) -> usize {
        for d in &self.list[self.counted.min(at)..=at] {
            if !self.people.contains(&d.author) {
                self.people.push(d.author.clone());
            }
        }
        self.counted = self.counted.max(at + 1);
        let author = &self.list[at].author;
        self.people.iter().position(|p| p == author).unwrap_or(0) % PEOPLE.len()
    }

    /// 排完了：`seen` 是量出来的位置，每条是编号、第几页、左上右下。
    pub fn done(mut self, seen: &serde_json::Value) -> Vec<Remark> {
        for m in seen.as_array().into_iter().flatten() {
            let n = |i: usize| m[i].as_f64().unwrap_or(0.0);
            let (Some(at), Some(page)) = (m[0].as_u64(), m[1].as_u64()) else {
                continue;
            };
            let Some(d) = self.list.get_mut(at as usize) else {
                continue;
            };
            let page = page as u32;
            // 跨页的只标头一页。
            if *d.page.get_or_insert(page) == page {
                d.areas.push([2, 3, 4, 5].map(|i| n(i) as f32));
            }
        }
        for i in 0..self.list.len() {
            for a in self.answers.get(&i).cloned().unwrap_or_default() {
                self.list[a].page = self.list[a].page.or(self.list[i].page);
            }
        }
        let mut order = std::mem::take(&mut self.order);
        let rest = (0..self.list.len()).filter(|i| self.list[*i].depth == 0);
        let rest: Vec<usize> = rest.filter(|i| !order.contains(i)).collect();
        order.extend(rest);
        let mut out = Vec::new();
        let mut todo: Vec<usize> = order.into_iter().rev().collect();
        while let Some(i) = todo.pop() {
            let answers = self.answers.remove(&i).unwrap_or_default();
            todo.extend(answers.into_iter().rev());
            // 加了又删掉的，什么也没剩下。
            if !self.list[i].mark.is_change() || !self.list[i].text.trim().is_empty() {
                out.push(Remark {
                    color: Some(PEOPLE[self.who(i)]),
                    ..self.list[i].clone().finish()
                });
            }
        }
        out
    }
}

/// 别的格式里的一条批注，写成 Word 的。`text` 里一行一段。
pub fn comment(id: &str, author: &str, date: &str, more: &str, text: &str) -> String {
    let mut s = format!(
        "<comment id=\"{}\" author=\"{}\" date=\"{}\"{more}>",
        escape(id),
        escape(author),
        escape(date)
    );
    for line in text.lines() {
        let _ = write!(s, "<p><r><t>{}</t></r></p>", escape(line));
    }
    s.push_str("</comment>");
    s
}

fn join(v: &[usize]) -> String {
    let mut s = String::new();
    for i in v {
        let _ = write!(s, "{}{i}", if s.is_empty() { "" } else { " " });
    }
    s
}

/// 接上去，太长的到此为止。
fn add(to: &mut String, s: &str, most: usize) {
    let room = most.saturating_sub(to.chars().count());
    if room > 0 {
        to.extend(s.chars().take(room));
        if s.chars().count() >= room {
            to.push('…');
        }
    }
}

/// 批注里写的话，一段一行。
pub fn words(c: &El) -> String {
    let mut out = String::new();
    fn lines(e: &El, out: &mut String) {
        for k in &e.kids {
            match &*k.name {
                "p" => {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&spoken(k, false));
                }
                _ => lines(k, out),
            }
        }
    }
    lines(c, &mut out);
    out.trim().to_owned()
}

/// 一段里的字。`live`：标题、正文，照改好以后的算；不然连删掉的也算，图记一笔。
pub fn spoken(e: &El, live: bool) -> String {
    let mut s = String::new();
    for k in &e.kids {
        match &*k.name {
            "t" => s.push_str(&k.text),
            "delText" if !live => s.push_str(&k.text),
            "tab" | "ptab" if e.is("r") => s.push('\t'),
            "br" | "cr" => s.push('\n'),
            "noBreakHyphen" => s.push('-'),
            "del" | "moveFrom" if live => {}
            "pPr" | "rPr" | "instrText" | "delInstrText" | "Fallback" => {}
            "drawing" | "pict" | "object" => s.push_str(if live { "" } else { t!("［图］") }),
            _ => s.push_str(&spoken(k, live)),
        }
    }
    s
}

/// 改之前是 `old`，现在是 `new`：改了哪些样子。
pub fn differences(old: Option<&El>, new: &El) -> String {
    const NAMES: [(&str, ariadne_lang::Key); 25] = [
        ("rFonts", key!("字体")),
        ("sz", key!("字号")),
        ("b", key!("粗体")),
        ("i", key!("斜体")),
        ("u", key!("下划线")),
        ("strike", key!("删除线")),
        ("dstrike", key!("双删除线")),
        ("color", key!("颜色")),
        ("highlight", key!("突出显示")),
        ("shd", key!("底纹")),
        ("vertAlign", key!("上下标")),
        ("caps", key!("大写")),
        ("smallCaps", key!("小型大写")),
        ("vanish", key!("隐藏")),
        ("spacing", key!("间距")),
        ("w", key!("字宽")),
        ("rStyle", key!("字符样式")),
        ("pStyle", key!("段落样式")),
        ("jc", key!("对齐")),
        ("ind", key!("缩进")),
        ("numPr", key!("格式", "编号")),
        ("tabs", key!("制表位")),
        ("pBdr", key!("边框")),
        ("keepNext", key!("与下段同页")),
        ("pageBreakBefore", key!("段前分页")),
    ];
    let blank = El::new(Node::default());
    let old = old.unwrap_or(&blank);
    let mut out: Vec<String> = Vec::new();
    for (tag, name) in NAMES {
        let name = name.text();
        let (a, b) = (old.kid(tag), new.kid(tag));
        let same = match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => a.attrs == b.attrs && a.kids.len() == b.kids.len(),
            _ => false,
        };
        if same {
            continue;
        }
        let value = b.and_then(|b| match tag {
            "sz" => Some(format!(" {}", b.num("val")? / 2.0)),
            "rFonts" => {
                let f = b.at("eastAsia").or(b.at("ascii"))?;
                Some(format!(" {f}"))
            }
            _ => None,
        });
        out.push(match (b, value) {
            (Some(_), Some(v)) => format!("{name}{v}"),
            (Some(b), _) if new.on(tag) == Some(false) && b.at("val").is_some() => {
                tf!("取消{name}", name)
            }
            (Some(_), _) => name.to_owned(),
            (None, _) => tf!("取消{name}", name),
        });
    }
    ariadne_lang::list(&out)
}

/// 照改好的样子排：段落标记删掉了的，和后面一段接成一段，样子听后面那段的。
/// 没有这种段落的返回 `None`。
pub fn joined(parent: &El) -> Option<El> {
    let cut = |p: &El| {
        p.is("p")
            && p.down("pPr/rPr")
                .is_some_and(|r| r.kid("del").is_some() || r.kid("moveFrom").is_some())
    };
    if !parent.kids.iter().any(cut) {
        return None;
    }
    let mut kids: Vec<El> = Vec::new();
    let mut held: Vec<El> = Vec::new();
    // 后面不是段落，接不上：还有字的自己成一段。
    let alone = |held: &mut Vec<El>, kids: &mut Vec<El>| {
        let p = El::new(Node {
            name: "p".into(),
            kids: std::mem::take(held),
            ..Node::default()
        });
        if !spoken(&p, true).trim().is_empty() || p.find("drawing").is_some() {
            kids.push(p);
        }
    };
    for k in &parent.kids {
        if !k.is("p") {
            // 书签、批注的头尾写在段落之间的，不算隔开了。
            let thin = k.name.ends_with("Start") || k.name.ends_with("End");
            if !held.is_empty() && !thin {
                alone(&mut held, &mut kids);
            }
            kids.push(k.clone());
        } else if cut(k) && k.down("pPr/sectPr").is_none() {
            held.extend(k.kids.iter().filter(|c| !c.is("pPr")).cloned());
        } else if held.is_empty() {
            kids.push(k.clone());
        } else {
            let own = k.kids.iter().filter(|c| c.is("pPr"));
            let mut all: Vec<El> = own.cloned().collect();
            all.append(&mut held);
            all.extend(k.kids.iter().filter(|c| !c.is("pPr")).cloned());
            kids.push(El::new(Node {
                name: "p".into(),
                attrs: k.attrs.clone(),
                kids: all,
                text: String::new(),
            }));
        }
    }
    if !held.is_empty() {
        alone(&mut held, &mut kids);
        // 单元格里至少要有一段。
        if !kids.iter().any(|k| k.is("p")) {
            kids.push(El::new(Node {
                name: "p".into(),
                ..Node::default()
            }));
        }
    }
    Some(El::new(Node {
        name: parent.name.clone(),
        attrs: parent.attrs.clone(),
        kids,
        text: parent.text.clone(),
    }))
}

#[cfg(test)]
mod tests {
    use super::super::xml::parse;
    use super::*;

    #[test]
    fn dates_are_short() {
        assert_eq!(day("2024-05-01T13:20:00Z"), "2024-05-01 13:20");
        assert_eq!(day("2024-05-01T00:00:00"), "2024-05-01");
        assert_eq!(day("昨天"), "昨天");
    }

    #[test]
    fn deleted_marks_join_paragraphs() {
        let e = parse(
            "<body><p><pPr><rPr><del/></rPr></pPr><r><t>甲</t></r></p>\
             <p><pPr><jc val=\"right\"/></pPr><r><t>乙</t></r></p>\
             <p><pPr><rPr><del/></rPr></pPr><del><r><delText>没了</delText></r></del></p>\
             <tbl/></body>",
        )
        .unwrap();
        let j = joined(&e).unwrap();
        let names: Vec<&str> = j.kids.iter().map(|k| &*k.name).collect();
        assert_eq!(names, ["p", "tbl"]);
        assert_eq!(spoken(&j.kids[0], true), "甲乙");
        assert!(j.kids[0].down("pPr/jc").is_some());
        assert!(joined(&parse("<body><p/></body>").unwrap()).is_none());
    }

    #[test]
    fn words_carry_their_remarks() {
        let mut r = Review {
            list: vec![Draft::new(Mark::Note, "甲", "")],
            ids: HashMap::from([("7".into(), 0)]),
            ..Review::default()
        };
        let t = |s: &str| format!("<span class=\"t c1\">{s}</span>");
        r.start(Some("7"));
        r.hear("好");
        assert_eq!(
            r.tie(t("好")),
            "<span data-rc=\"0\" class=\"t c1\">好</span>"
        );
        r.end(Some("7"));
        let del = parse("<del author=\"乙\"><r><delText>坏</delText></r></del>").unwrap();
        r.gone(Mark::Removed, &del, &del);
        // 紧挨着的并成一处。
        r.gone(Mark::Removed, &del, &del);
        assert_eq!(
            r.tie(t("天")),
            "<span data-rb=\"1\" class=\"t c1\">天</span>"
        );
        r.gone(Mark::Removed, &del, &del);
        let mut parts = vec![t("气")];
        r.settle(&mut parts);
        assert_eq!(parts[0], "<span data-ra=\"2\" class=\"t c1\">气</span>");
        let all = r.done(&serde_json::json!([
            [0, 1, 0.1, 0.2, 0.3, 0.4],
            [1, 1, 0.3, 0.2, 0.3, 0.4]
        ]));
        assert_eq!(all.len(), 3);
        assert_eq!((&*all[0].quote, all[0].page), ("好", Some(1)));
        assert_eq!((&*all[1].text, &*all[1].author), ("坏坏", "乙"));
        assert_eq!(all[2].page, None);
    }

    #[test]
    fn styles_are_named() {
        let new = parse("<rPr><b/><sz val=\"28\"/><i val=\"0\"/></rPr>").unwrap();
        let old = parse("<rPr><u val=\"single\"/></rPr>").unwrap();
        assert_eq!(
            differences(Some(&old), &new),
            "字号 14、粗体、取消斜体、取消下划线"
        );
    }
}
