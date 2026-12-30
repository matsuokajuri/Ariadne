//! 2013 年以后的存法：一堆互相指着的对象。字和样子分开放，按第几个字对上。

use std::cell::{Cell as Slot, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::iwa::{Msg, Pool};
use super::model::*;
use super::nine::{arrow_end, cropped, grouped, heading, trimmed, words};
use super::{App, Files, Missed, Tally, app, figures};

pub struct New<'a> {
    files: &'a Files,
    pub pool: Pool,
    pictures: RefCell<HashMap<u64, Option<Bytes>>>,
    looks: RefCell<HashMap<u64, Look>>,
    forms: RefCell<HashMap<u64, Form>>,
    missed: RefCell<Missed>,
    /// 注放在文末，不在每页下面。
    ends: Slot<bool>,
    /// 正在读第几张幻灯片：页码直接写成数。
    number: Slot<Option<usize>>,
    /// 套了几层，一共读了多少样：防着互相指着绕圈的。
    deep: Slot<usize>,
    made: Slot<usize>,
}

/// 一份文字里用到的一节：它的编号，分几栏、隔多宽。
type Part = (u64, Option<(u32, f64)>);

const DEEPEST: usize = 24;
const MANY: usize = 400_000;

pub fn read(f: &Files) -> Option<Doc> {
    let which = app(f)?;
    let n = New {
        files: f,
        pool: Pool::open(f)?,
        pictures: RefCell::default(),
        looks: RefCell::default(),
        forms: RefCell::default(),
        missed: RefCell::default(),
        ends: Slot::new(false),
        number: Slot::new(None),
        deep: Slot::new(0),
        made: Slot::new(0),
    };
    let body = match which {
        App::Pages => n.pages(),
        App::Keynote => n.show(),
        App::Numbers => n.sheets(),
    }?;
    let mut lacks = n.missed.borrow().told();
    if n.pool.torn {
        lacks.push(t!("已跳过损坏的数据").to_owned());
    }
    Some(Doc { body, lacks })
}

// ---- 一层层的样式 ----

/// 近的一层里写了的。
fn near(l: &[Msg], f: u32) -> Option<&Msg> {
    l.iter().find(|m| m.has(f))
}

fn num(l: &[Msg], f: u32) -> Option<f64> {
    near(l, f)?.num(f)
}

fn whole(l: &[Msg], f: u32) -> Option<u64> {
    near(l, f)?.whole(f)
}

fn flag(l: &[Msg], f: u32) -> Option<bool> {
    near(l, f)?.flag(f)
}

fn msg(l: &[Msg], f: u32) -> Option<Msg> {
    near(l, f)?.msg(f)
}

/// 明写着“没有”的是 `Some(None)`，盖掉上一层的。
fn maybe<T>(l: &[Msg], null: u32, f: u32, read: impl Fn(&Msg) -> Option<T>) -> Option<Option<T>> {
    for m in l {
        if m.flag(null) == Some(true) {
            return Some(None);
        }
        if let Some(v) = m.msg(f) {
            return Some(read(&v));
        }
    }
    None
}

pub fn color(m: &Msg) -> Option<Ink> {
    let a = m.num(6).unwrap_or(1.0);
    let v = |f: u32| m.num(f).unwrap_or(0.0);
    match m.whole(1)? {
        1 => Some(Ink::new([v(3), v(4), v(5)], a)),
        2 => Some(Ink::cmyk([v(7), v(8), v(9), v(10)], a)),
        3 => Some(Ink::new([v(11); 3], a)),
        _ => None,
    }
}

pub fn stroke(m: &Msg) -> Option<Edge> {
    let p = m.msg(6);
    let kind = p.as_ref().and_then(|p| p.whole(1)).unwrap_or(1);
    let wide = m.num(2).unwrap_or(1.0);
    if kind == 2 || wide <= 0.0 {
        return None;
    }
    let first = p.and_then(|p| p.nums(4).first().copied());
    Some(Edge {
        wide,
        ink: m.msg(1).as_ref().and_then(color).unwrap_or(BLACK),
        dash: if kind != 0 {
            Dash::Solid
        } else if first.is_none_or(|v| v > 1.5) {
            Dash::Dashes
        } else {
            Dash::Dots
        },
    })
}

pub fn shade(m: &Msg) -> Option<Shade> {
    if m.flag(6) == Some(false) {
        return None;
    }
    let a = m.num(2).unwrap_or(315.0).to_radians();
    let far = m.num(3).unwrap_or(5.0);
    let mut ink = m.msg(1).as_ref().and_then(color).unwrap_or(BLACK);
    ink.a *= m.num(5).unwrap_or(1.0);
    Some(Shade {
        ink,
        x: a.cos() * far,
        y: -a.sin() * far,
        blur: m.num(4).unwrap_or(1.0),
    })
    .filter(|s| s.ink.a > 0.0)
}

/// 分几栏，栏与栏隔多远。
fn columns(m: &Msg) -> Option<(u32, f64)> {
    if let Some(e) = m.msg(1) {
        let n = e.whole(1)?.clamp(1, 20) as u32;
        return Some((n, e.num(2).unwrap_or(18.0)));
    }
    let more = m.msg(2)?.msgs(2);
    let gap = more.first().and_then(|c| c.num(1));
    Some((more.len().min(19) as u32 + 1, gap.unwrap_or(18.0)))
}

fn spacing(m: &Msg) -> Option<Lead> {
    let v = m.num(2).unwrap_or(1.0);
    Some(match m.whole(1).unwrap_or(0) {
        1 => Lead::AtLeast(v),
        2 | 3 => Lead::Exact(v),
        4 => Lead::Between(v),
        _ if v > 0.0 => Lead::Times(v),
        _ => return None,
    })
}

/// 编号的种类：每三个一组，组里依次是“1.”“(1)”“1)”。
pub fn numbering(n: u64) -> (&'static str, u64) {
    const KINDS: [&str; 16] = [
        "decimal",
        "upperRoman",
        "lowerRoman",
        "upperLetter",
        "lowerLetter",
        "japaneseCounting",
        "hiragana",
        "aiueo",
        "hiraganaIroha",
        "iroha",
        "chineseCounting",
        "chineseCountingThousand",
        "japaneseLegal",
        "chineseLegalSimplified",
        "ideographLegalTraditional",
        "ganada",
    ];
    match n {
        0..=47 => (KINDS[n as usize / 3], n % 3),
        48 => ("decimalEnclosedCircle", 3),
        49..=51 => ("hindiNumbers", n - 49),
        52..=54 => ("arabicAlpha", n - 52),
        55..=57 => ("arabicAbjad", n - 55),
        58..=60 => ("hebrew1", n - 58),
        61 => ("hebrew2", 0),
        62..=64 => ("hebrew2", n - 62),
        _ => ("decimal", 0),
    }
}

/// 一张对照表：从第几个字起，是什么。
struct Track(Vec<(usize, u64, u64)>);

impl Track {
    /// 指着对象的。
    fn objects(m: &Msg, f: u32) -> Track {
        Track::read(m, f, |e| (e.to(2).unwrap_or(0), 0))
    }

    fn data(m: &Msg, f: u32) -> Track {
        Track::read(m, f, |e| (e.whole(2).unwrap_or(0), e.whole(3).unwrap_or(0)))
    }

    fn read(m: &Msg, f: u32, each: impl Fn(&Msg) -> (u64, u64)) -> Track {
        let mut all: Vec<(usize, u64, u64)> = m
            .msg(f)
            .map(|t| t.msgs(1))
            .unwrap_or_default()
            .iter()
            .filter_map(|e| {
                let v = each(e);
                Some((usize::try_from(e.whole(1)?).ok()?, v.0, v.1))
            })
            .collect();
        all.sort_by_key(|e| e.0);
        Track(all)
    }

    /// 到这个字为止，最后一次说的。
    fn at(&self, pos: usize) -> u64 {
        let n = self.0.partition_point(|e| e.0 <= pos);
        n.checked_sub(1).map_or(0, |i| self.0[i].1)
    }

    /// 刚好写在这个字上的。
    fn here(&self, pos: usize) -> Option<(u64, u64)> {
        let i = self.0.binary_search_by_key(&pos, |e| e.0).ok()?;
        Some((self.0[i].1, self.0[i].2)).filter(|v| *v != (0, 0))
    }
}

/// 一份文字的各张对照表。
struct Tracks {
    styles: Track,
    levels: Track,
    lists: Track,
    letters: Track,
    things: Track,
    fields: Track,
    layouts: Track,
    starts: Track,
    notes: Track,
    sections: Track,
    remarks: Vec<(usize, u64)>,
}

impl Tracks {
    fn read(m: &Msg) -> Tracks {
        let mut remarks: Vec<(usize, u64)> =
            Track::objects(m, 23).0.iter().map(|e| (e.0, e.1)).collect();
        for e in m.msg(25).map(|t| t.msgs(1)).unwrap_or_default() {
            let from = e.msg(1).and_then(|r| r.whole(1));
            if let (Some(p), Some(to)) = (from, e.to(2)) {
                remarks.push((p as usize, to));
            }
        }
        remarks.retain(|r| r.1 != 0);
        remarks.sort_unstable();
        remarks.dedup_by_key(|r| r.1);
        Tracks {
            styles: Track::objects(m, 5),
            levels: Track::data(m, 6),
            lists: Track::objects(m, 7),
            letters: Track::objects(m, 8),
            things: Track::objects(m, 9),
            fields: Track::objects(m, 11),
            layouts: Track::objects(m, 12),
            starts: Track::data(m, 14),
            notes: Track::objects(m, 16),
            sections: Track::objects(m, 17),
            remarks,
        }
    }

    /// 位置是按 UTF-16 数的，还是按字符数的：只有表情这类字会让两种数法不一样，
    /// 看哪种数法对得上段落的开头和占位的字。
    fn by_unit(&self, text: &str) -> bool {
        if text.chars().all(|c| c.len_utf16() == 1) {
            return false;
        }
        let score = |unit: bool| {
            let (mut pos, mut hits, mut fresh) = (0, 0, true);
            for c in text.chars() {
                let marked = |t: &Track| t.0.binary_search_by_key(&pos, |e| e.0).is_ok();
                hits += usize::from(fresh && marked(&self.levels));
                hits += usize::from(fresh && marked(&self.styles));
                hits += usize::from(c == '\u{FFFC}' && marked(&self.things));
                hits += usize::from(c == '\u{E}' && marked(&self.notes));
                fresh = c == '\n';
                pos += if unit { c.len_utf16() } else { 1 };
            }
            hits
        };
        score(true) >= score(false)
    }
}

impl<'a> New<'a> {
    /// 往里走一层；太深、太多了就不走。
    fn deeper<T>(&self, f: impl FnOnce() -> Option<T>) -> Option<T> {
        let (d, n) = (self.deep.get(), self.made.get());
        if d >= DEEPEST || n >= MANY {
            return None;
        }
        self.deep.set(d + 1);
        self.made.set(n + 1);
        let v = f();
        self.deep.set(d);
        v
    }

    /// 样式和它的祖先里，`path` 那一层写着的。
    pub fn layers(&self, id: u64, path: &[u32]) -> Vec<Msg> {
        self.pool
            .chain(id)
            .iter()
            .filter_map(|m| {
                if path.is_empty() {
                    Some((**m).clone())
                } else {
                    m.down(path)
                }
            })
            .collect()
    }

    pub fn look(&self, id: u64) -> Look {
        if id == 0 {
            return Look::default();
        }
        if let Some(l) = self.looks.borrow().get(&id) {
            return l.clone();
        }
        let l = self.look_of(&self.layers(id, &[11]));
        self.looks.borrow_mut().insert(id, l.clone());
        l
    }

    fn look_of(&self, l: &[Msg]) -> Look {
        let small = |f: u32, most: u64| whole(l, f).map(|v| v.min(most) as u8);
        // 新一些的把字的颜色写成填充。
        let ink = l.iter().find_map(|m| {
            let fill = m.msg(46).and_then(|f| self.fill(&f));
            match fill {
                Some(Fill::Plain(c)) => Some(c),
                Some(Fill::Ramp { stops, .. }) => stops.first().map(|s| s.1),
                _ => m.msg(7).as_ref().and_then(color),
            }
        });
        Look {
            bold: flag(l, 1),
            italic: flag(l, 2),
            size: num(l, 3).filter(|s| *s > 0.0),
            font: near(l, 5).and_then(|m| m.text(5)),
            ink,
            back: maybe(l, 25, 26, color),
            under: small(11, 3),
            strike: small(12, 2),
            caps: small(13, 3),
            script: small(10, 2),
            raise: num(l, 14),
            track: num(l, 27),
        }
    }

    pub fn form(&self, id: u64) -> Form {
        if id == 0 {
            return Form::default();
        }
        if let Some(f) = self.forms.borrow().get(&id) {
            return f.clone();
        }
        let l = &self.layers(id, &[12])[..];
        let f = Form {
            way: whole(l, 1).map(|v| match v {
                0 => Way::Left,
                1 => Way::Right,
                2 => Way::Center,
                3 => Way::Justify,
                _ => Way::Natural,
            }),
            left: num(l, 11),
            right: num(l, 19),
            first: num(l, 7),
            before: num(l, 21),
            after: num(l, 20),
            lead: msg(l, 13).as_ref().and_then(spacing),
            back: maybe(l, 5, 6, color),
            rule: maybe(l, 31, 32, stroke),
            sides: whole(l, 45).map(|v| v as u8 & 15).or_else(|| {
                whole(l, 15).map(|v| match v {
                    1..=3 => v as u8,
                    4 => 15,
                    _ => 0,
                })
            }),
            stops: maybe(l, 24, 25, |t| {
                let stop = |s: &Msg| {
                    Some(Stop {
                        at: s.num(1)?,
                        kind: s.whole(2).unwrap_or(0).min(3) as u8,
                        lead: s.text(3).unwrap_or_default(),
                    })
                };
                Some(t.msgs(1).iter().filter_map(stop).collect())
            })
            .flatten(),
            turn: flag(l, 14),
            keep: flag(l, 9),
            next: flag(l, 10),
            rtl: whole(l, 38).map(|v| v == 1),
        };
        self.forms.borrow_mut().insert(id, f.clone());
        f
    }

    pub fn fill(&self, m: &Msg) -> Option<Fill> {
        if let Some(c) = m.msg(1).as_ref().and_then(color) {
            return Some(Fill::Plain(c));
        }
        if let Some(g) = m.msg(2) {
            let dim = g.num(3).unwrap_or(1.0);
            let mut stops: Vec<(f64, Ink)> = g
                .msgs(2)
                .iter()
                .filter_map(|s| {
                    let mut c = color(&s.msg(1)?)?;
                    c.a *= dim;
                    Some((s.num(2).unwrap_or(0.0).clamp(0.0, 1.0), c))
                })
                .collect();
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            if stops.len() < 2 {
                return stops.first().map(|s| Fill::Plain(s.1));
            }
            // 弧度，往上是正的。
            let mut angle = -g.msg(5).and_then(|a| a.num(2)).unwrap_or(0.0).to_degrees();
            if let Some(t) = g.msg(6)
                && let (Some(a), Some(b)) = (t.pair(1), t.pair(2))
            {
                angle = (b.1 - a.1).atan2(b.0 - a.0).to_degrees();
            }
            return Some(Fill::Ramp {
                round: g.whole(1) == Some(1),
                angle,
                stops,
            });
        }
        let i = m.msg(3)?;
        if let Some(data) = i.to(6).or_else(|| i.to(7)).and_then(|d| self.picture(d)) {
            return Some(Fill::Picture {
                data,
                spread: match i.whole(2).unwrap_or(0) {
                    0 => Spread::Natural,
                    2 => Spread::Tile,
                    _ => Spread::Stretch,
                },
            });
        }
        let tint = i.msg(9).or_else(|| i.msg(3));
        tint.as_ref().and_then(color).map(Fill::Plain)
    }

    /// 包里的一张图片。
    fn picture(&self, id: u64) -> Option<Bytes> {
        if let Some(b) = self.pictures.borrow().get(&id) {
            return b.clone();
        }
        let b = self.pool.file(id).and_then(|n| {
            self.files
                .read(&format!("Data/{n}"))
                .filter(|b| !b.is_empty())
        });
        let b = b.map(Arc::new);
        self.pictures.borrow_mut().insert(id, b.clone());
        b
    }

    // ---- 文字 ----

    pub fn story(&self, id: u64, base: &Look) -> Story {
        self.tell(id, base).0
    }

    /// 一份文字的各段，和里面用到的各节、各节分几栏。
    fn tell(&self, id: u64, base: &Look) -> (Story, Vec<Part>) {
        self.deeper(|| Some(self.told(&*self.pool.get(id)?, base)))
            .unwrap_or_default()
    }

    fn told(&self, m: &Msg, base: &Look) -> (Story, Vec<Part>) {
        let text = m.texts(3).concat();
        let t = Tracks::read(m);
        let unit = t.by_unit(&text);
        let mut out = Vec::new();
        let mut sections = Vec::new();
        let mut tallies: HashMap<u64, Tally> = HashMap::new();
        let mut remarks = t.remarks.iter().peekable();
        let mut pos = 0;
        let mut p = self.para(&t, pos, base, &mut tallies, &mut sections);
        // 攒着的一截字，和它的样式、链接。
        let mut said = (String::new(), 0, 0);
        for c in text.chars() {
            let now = (t.letters.at(pos), t.fields.at(pos));
            if now != (said.1, said.2) {
                self.say(&mut said, &mut p);
                (said.1, said.2) = now;
            }
            while let Some(r) = remarks.next_if(|r| r.0 <= pos) {
                self.say(&mut said, &mut p);
                p.runs.extend(self.remark(r.1));
            }
            let look = |p: &Para| {
                let mut l = p.look.clone();
                l.over(&self.look(now.0));
                l
            };
            let next = pos + if unit { c.len_utf16() } else { 1 };
            let mut over = false;
            match c {
                '\n' | '\u{2029}' | '\u{4}' => over = true,
                '\r' | '\u{2028}' => {
                    self.say(&mut said, &mut p);
                    p.runs.push(Run::Line);
                }
                '\u{5}' | '\u{C}' => {
                    self.say(&mut said, &mut p);
                    p.runs
                        .push(if c == '\u{5}' { Run::Page } else { Run::Column });
                    // 后面另起一段的，换页就在两段之间。
                    let fresh = |t: &Track| t.0.binary_search_by_key(&next, |e| e.0).is_ok();
                    over = fresh(&t.levels) || fresh(&t.styles);
                }
                '\u{E}' => {
                    self.say(&mut said, &mut p);
                    let note = t.notes.here(pos).and_then(|n| self.pool.get(n.0));
                    if let Some(s) = note.and_then(|n| n.to(2)) {
                        p.runs.push(Run::Note {
                            end: self.ends.get(),
                            story: trimmed(self.story(s, &Look::default())),
                        });
                    }
                }
                '\u{FFFC}' => {
                    self.say(&mut said, &mut p);
                    if let Some(a) = t.things.here(pos) {
                        p.runs.extend(self.attached(a.0, look(&p)));
                    }
                }
                '\t' => said.0.push(c),
                c if c.is_control() => {}
                c => said.0.push(c),
            }
            pos = next;
            if over {
                self.say(&mut said, &mut p);
                let fresh = self.para(&t, pos, base, &mut tallies, &mut sections);
                out.push(std::mem::replace(&mut p, fresh));
            }
        }
        self.say(&mut said, &mut p);
        out.push(p);
        (out, sections)
    }

    /// 攒着的字放进段落。
    fn say(&self, said: &mut (String, u64, u64), p: &mut Para) {
        if said.0.is_empty() {
            return;
        }
        let mut look = p.look.clone();
        look.over(&self.look(said.1));
        let link = (self.pool.kind(said.2) == Some(2032))
            .then(|| self.pool.get(said.2)?.text(2))
            .flatten();
        p.runs.push(Run::Text {
            text: std::mem::take(&mut said.0),
            look,
            link: link.filter(|l| !l.is_empty()),
        });
    }

    /// 从 `pos` 开始的一段，还没有字。
    fn para(
        &self,
        t: &Tracks,
        pos: usize,
        base: &Look,
        tallies: &mut HashMap<u64, Tally>,
        sections: &mut Vec<(u64, Option<(u32, f64)>)>,
    ) -> Para {
        let style = t.styles.at(pos);
        let mut look = base.clone();
        look.over(&self.look(style));
        let mut p = Para {
            form: self.form(style),
            ..Para::default()
        };
        if let Some(s) = t.sections.here(pos) {
            let c = self.layers(t.layouts.at(pos), &[11]);
            sections.push((s.0, msg(&c, 7).as_ref().and_then(columns)));
            p.section = Some(sections.len() - 1);
        }
        let own = &self.layers(style, &[12])[..];
        let list = match t.lists.at(pos) {
            0 => near(own, 40).and_then(|m| m.to(40)).unwrap_or(0),
            l => l,
        };
        if list != 0 {
            let level = t.levels.at(pos).min(20) as usize;
            let start = t.starts.here(pos).map(|s| s.0.max(s.1) as u32);
            let tally = tallies.entry(list).or_default();
            let (label, far) = self.label(list, level, start, tally, &look);
            p.label = label;
            if far != 0.0 && p.label.is_none() {
                p.form.left = Some(p.form.left.unwrap_or(0.0) + far);
                p.form.first = Some(p.form.first.unwrap_or(0.0) + far);
            }
        }
        let names = self.pool.names(style);
        p.level = names.iter().find_map(|n| heading(n)).or_else(|| {
            let level = whole(own, 27).unwrap_or(0);
            (level > 0 && flag(own, 33) == Some(true)).then(|| level.min(9) as u8)
        });
        p.look = look;
        p
    }

    /// 行首的记号；没有记号的，整段往里缩多少。
    fn label(
        &self,
        list: u64,
        level: usize,
        start: Option<u32>,
        tally: &mut Tally,
        look: &Look,
    ) -> (Option<Label>, f64) {
        let l = &self.layers(list, &[])[..];
        let nth = |f: u32| near(l, f).and_then(|m| m.nums(f).get(level).copied());
        let code = |f: u32| near(l, f).and_then(|m| m.wholes(f).get(level).copied());
        let shape = near(l, 14).and_then(|m| m.msgs(14).into_iter().nth(level));
        let shape = shape.unwrap_or_default();
        let size = look.size.unwrap_or(12.0);
        let at = nth(13).unwrap_or(0.0);
        // 记号到字的宽度是跟着字号走的。
        let wide = nth(12).unwrap_or(0.0)
            * if shape.flag(3) == Some(false) {
                1.0
            } else {
                size
            };
        let mut own = look.clone();
        own.size = Some(size * shape.num(1).unwrap_or(1.0).clamp(0.1, 10.0));
        if let Some(r) = shape.num(2).filter(|r| *r != 0.0) {
            own.raise = Some(own.raise.unwrap_or(0.0) + r);
        }
        if let Some(Some(c)) = maybe(l, 20, 21, color) {
            own.ink = Some(c);
        }
        if near(l, 22).is_none_or(|m| m.flag(22) != Some(true))
            && let Some(f) = near(l, 23).and_then(|m| m.text(23))
        {
            own.font = Some(f);
        }
        own.under = Some(0);
        own.strike = Some(0);
        let text = match code(11).unwrap_or(0) {
            0 => {
                tally.stop(level);
                return (None, if level == 0 { at } else { at + wide });
            }
            3 => {
                let (kind, form) = numbering(code(15).unwrap_or(0));
                let fresh = tally.at.get(level).is_none_or(|a| a.0 == 0);
                let from = start.filter(|s| *s > 0).or(fresh.then_some(1));
                let mut n = tally.next(level, from, kind).to_owned();
                if code(25) == Some(1) {
                    n.insert_str(0, &tally.above(level));
                }
                match form {
                    0 => n + ".",
                    1 => format!("({n})"),
                    2 => n + ")",
                    _ => n,
                }
            }
            2 => near(l, 16)
                .and_then(|m| m.texts(16).into_iter().nth(level))
                .unwrap_or_else(|| "\u{2022}".to_owned()),
            // 图片做的记号，画一个圆点。
            _ => "\u{2022}".to_owned(),
        };
        let words = at + wide.max(size * 0.3);
        let label = Label {
            text,
            look: own,
            at,
            words,
        };
        (Some(label), 0.0)
    }

    fn remark(&self, id: u64) -> Option<Run> {
        let m = self.pool.get(id)?;
        let c = self.pool.get(m.to(1)?)?;
        let text = c.text(1).filter(|t| !t.trim().is_empty())?;
        let who = self.pool.at(&c, 3).and_then(|a| a.text(1));
        Some(Run::Remark {
            who: who.unwrap_or_default(),
            when: String::new(),
            text,
        })
    }

    /// 占着一个字的位置的：页码、图形、图片、表格。
    fn attached(&self, id: u64, look: Look) -> Option<Run> {
        let m = self.pool.get(id)?;
        let page = |look: Look| match self.number.get() {
            Some(n) => Run::Text {
                text: n.to_string(),
                look,
                link: None,
            },
            None => Run::Number(look),
        };
        match self.pool.kind(id)? {
            2003 => {
                let f = self.drawable(m.to(1)?)?;
                Some(match f.thing {
                    Thing::Table(g) => Run::Table(g),
                    _ => Run::Thing(Box::new(f)),
                })
            }
            22 => Some(page(look)),
            2004 | 2007 | 2009 | 2043 => {
                let t = m
                    .msg(1)
                    .filter(|i| i.has(2))
                    .unwrap_or_else(|| (*m).clone());
                match t.whole(2).unwrap_or(0) {
                    0 => Some(page(look)),
                    1 => Some(Run::Count(look)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    // ---- 摆着的东西 ----

    pub fn drawable(&self, id: u64) -> Option<Frame> {
        self.deeper(|| self.drawn(id))
    }

    fn drawn(&self, id: u64) -> Option<Frame> {
        let m = self.pool.get(id)?;
        match self.pool.kind(id)? {
            3004 => self.shape(&m, None, false),
            2011 => self.shape(&m.msg(1)?, m.to(4).or_else(|| m.to(2)), false),
            7 | 12 | 2240 => {
                let i = m.msg(1)?;
                self.shape(&i.msg(1)?, i.to(4).or_else(|| i.to(2)), false)
            }
            3009 => self.shape(&m.msg(1)?, None, true),
            3005 => self.photo(&m),
            3007 => {
                self.missed.borrow_mut().movies += 1;
                let data = [15, 16].iter().find_map(|f| self.picture(m.to(*f)?))?;
                let style = self.layers(m.to(19).unwrap_or(0), &[11]);
                let thing = Thing::Image {
                    data,
                    crop: None,
                    edge: msg(&style, 1).as_ref().and_then(stroke),
                };
                self.placed(&m.msg(1)?, thing)
            }
            3008 => {
                let kids: Vec<Frame> = m
                    .tos(2)
                    .into_iter()
                    .filter_map(|k| self.drawable(k))
                    .collect();
                if kids.is_empty() {
                    return None;
                }
                let f = self.placed(&m.msg(1)?, Thing::Group(Vec::new()))?;
                Some(grouped(f, kids))
            }
            6000 => self.framed(&m),
            6007 => self.framed(&m.msg(1)?),
            5021 => {
                let Some(c) = self.chart(&m) else {
                    self.missed.borrow_mut().charts += 1;
                    return None;
                };
                self.placed(&m.msg(1)?, Thing::Chart(Box::new(c)))
            }
            5000 => {
                self.missed.borrow_mut().charts += 1;
                None
            }
            _ => {
                if m.down(&[1, 1]).is_some_and(|g| g.pair(1).is_some()) {
                    self.missed.borrow_mut().other += 1;
                }
                None
            }
        }
    }

    /// 摆在哪里。
    fn placed(&self, d: &Msg, thing: Thing) -> Option<Frame> {
        let g = d.msg(1)?;
        let sane = |p: (f64, f64)| p.0.abs() < 1e6 && p.1.abs() < 1e6;
        let at = g.pair(1).filter(|p| sane(*p)).unwrap_or((0.0, 0.0));
        let size = g.pair(2).filter(|p| sane(*p)).unwrap_or((0.0, 0.0));
        let mut f = Frame::new(
            Spot {
                x: at.0,
                y: at.1,
                w: size.0.max(0.0),
                h: size.1.max(0.0),
            },
            thing,
        );
        // 逆时针是正的。
        f.turn = -g.num(4).unwrap_or(0.0);
        let bits = g.whole(3).unwrap_or(0);
        f.flip = (bits & 4 != 0, bits & 8 != 0);
        f.link = d.text(4).filter(|l| !l.is_empty());
        Some(f)
    }

    fn framed(&self, info: &Msg) -> Option<Frame> {
        let g = self.grid(info)?;
        let high = g.rows.iter().filter(|r| !r.hidden).map(|r| r.high).sum();
        let wide = g.wide();
        let mut f = self.placed(&info.msg(1)?, Thing::Table(Box::new(g)))?;
        f.spot.w = wide;
        f.spot.h = high;
        Some(f)
    }

    fn photo(&self, m: &Msg) -> Option<Frame> {
        let data = [15, 11, 13, 12]
            .iter()
            .find_map(|f| self.picture(m.to(*f)?));
        let Some(data) = data else {
            self.missed.borrow_mut().pictures += 1;
            return None;
        };
        let style = &self.layers(m.to(3).unwrap_or(0), &[11])[..];
        let edge = msg(style, 1).as_ref().and_then(stroke);
        let mut f = self.placed(
            &m.msg(1)?,
            Thing::Image {
                data,
                crop: None,
                edge,
            },
        )?;
        // 裁剪框的位置相对图片。
        let cut = self
            .pool
            .at(m, 5)
            .and_then(|k| self.placed(&k.msg(1)?, Thing::Group(Vec::new())))
            .map(|k| k.spot);
        let (spot, cut) = cropped(f.spot, cut);
        f.spot = spot;
        if let Thing::Image { crop, .. } = &mut f.thing {
            *crop = cut;
        }
        f.clear = num(style, 2).unwrap_or(1.0);
        f.shade = msg(style, 3).as_ref().and_then(shade);
        Some(f)
    }

    /// 图形、文字框、线。
    fn shape(&self, m: &Msg, storage: Option<u64>, line: bool) -> Option<Frame> {
        let id = m.to(2).unwrap_or(0);
        // 能装字的，外面多包一层。
        let text = self.pool.kind(id) == Some(2025);
        let look = &self.layers(id, if text { &[1, 11] } else { &[11] })[..];
        let mut g = Figure {
            fill: msg(look, 1).and_then(|f| self.fill(&f)).filter(|_| !line),
            edge: msg(look, 2).as_ref().and_then(stroke),
            ..Figure::default()
        };
        for (i, f) in [6, 7].into_iter().enumerate() {
            g.ends[i] = msg(look, f)
                .and_then(|e| e.text(5))
                .and_then(|n| arrow_end(&n));
        }
        let source = m.msg(3).unwrap_or_default();
        g.path = path(&source).filter(|p| !figures::is_box(p));
        if text {
            let l = &self.layers(id, &[11])[..];
            self.layout(l, &mut g);
            let base = near(l, 10).and_then(|m| m.to(10)).unwrap_or(0);
            if let Some(s) = storage {
                g.text = trimmed(self.story(s, &self.look(base)));
            }
        }
        if g.fill.is_none() && g.edge.is_none() && g.text.is_empty() {
            return None;
        }
        let mut f = self.placed(&m.msg(1)?, Thing::Group(Vec::new()))?;
        let turned = |n: u32| source.flag(n) == Some(true);
        f.flip = (f.flip.0 || turned(1), f.flip.1 || turned(2));
        // 跟着字长大的框，存的大小可能是 0：位置是对齐的那一边。
        if let Some(p) = g.text.first() {
            let size = p.look.size.unwrap_or(12.0);
            if f.spot.w < 1.0 {
                let long = words(&g.text).chars().count().min(60) as f64;
                f.spot.w = (long * size).max(size * 4.0);
                f.spot.x -= f.spot.w
                    * match p.form.way {
                        Some(Way::Center) => 0.5,
                        Some(Way::Right) => 1.0,
                        _ => 0.0,
                    };
            }
            if f.spot.h < 1.0 {
                f.spot.h = size * 1.4;
                f.spot.y -= f.spot.h
                    * match g.up {
                        Up::Top => 0.0,
                        Up::Middle => 0.5,
                        Up::Bottom => 1.0,
                    };
            }
        }
        f.clear = num(look, 3).unwrap_or(1.0);
        f.shade = msg(look, 4).as_ref().and_then(shade);
        f.thing = Thing::Shape(Box::new(g));
        Some(f)
    }

    /// 字在框里怎么摆。
    fn layout(&self, l: &[Msg], g: &mut Figure) {
        if let Some(p) = msg(l, 6) {
            g.pad = [1, 2, 3, 4].map(|f| p.num(f).unwrap_or(0.0));
        }
        g.up = up(whole(l, 2));
        g.shrink = flag(l, 1) == Some(true);
        g.upright = flag(l, 8).or_else(|| flag(l, 11)) == Some(true);
        g.columns = maybe(l, 3, 4, columns).flatten();
    }

    fn chart(&self, m: &Msg) -> Option<Chart> {
        let c = m.msg(10000)?;
        let (kind, stacked) = match c.whole(1)? {
            1 | 10 | 11 | 12 | 20 => (Kind::Column, false),
            2 | 13 | 21 => (Kind::Bar, false),
            3 | 14 => (Kind::Line, false),
            4 | 15 => (Kind::Area, false),
            5 | 16 => (Kind::Pie, false),
            6 | 17 => (Kind::Column, true),
            7 | 18 => (Kind::Bar, true),
            8 | 19 => (Kind::Area, true),
            25 | 26 => (Kind::Ring, false),
            27 => (Kind::Radar, false),
            // 散点、气泡的横坐标混在数据里，哪一列是哪个没有写明。
            _ => return None,
        };
        let g = c.msg(7)?;
        let rows: Vec<Vec<Option<f64>>> = g
            .msgs(3)
            .iter()
            .map(|r| {
                r.msgs(1)
                    .iter()
                    .map(|v| [1, 3].iter().find_map(|f| v.num(*f)))
                    .collect()
            })
            .collect();
        let (across, down) = (g.texts(2), g.texts(1));
        let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
        if wide == 0 || rows.len() * wide > 1_000_000 {
            return None;
        }
        let name = |all: &[String], i: usize| all.get(i).cloned().unwrap_or_default();
        let by_row = c.whole(5) != Some(2);
        let (groups, series) = if by_row {
            let all = rows
                .into_iter()
                .enumerate()
                .map(|(i, r)| (name(&down, i), r, None))
                .collect();
            (across, all)
        } else {
            let all = (0..wide)
                .map(|i| {
                    let v = rows.iter().map(|r| r.get(i).copied().flatten()).collect();
                    (name(&across, i), v, None)
                })
                .collect();
            (down, all)
        };
        let more = c
            .refs()
            .into_iter()
            .find(|i| self.pool.kind(*i) == Some(5023))
            .and_then(|i| self.pool.get(i)?.msg(10000))
            .unwrap_or_default();
        Some(Chart {
            kind,
            stacked,
            title: (more.flag(21) == Some(true))
                .then(|| more.text(23))
                .flatten()
                .filter(|t| !t.trim().is_empty()),
            legend: more.flag(20) != Some(false),
            groups,
            series,
        })
    }

    // ---- 三种文档 ----

    /// 摆在这一页上的，后面的盖住前面的。
    fn order(&self, slide: &Msg) -> Vec<u64> {
        let mut all = slide.tos(42);
        all.extend(slide.tos(7));
        let mut seen = HashSet::new();
        all.retain(|i| seen.insert(*i));
        all
    }

    fn show(&self) -> Option<Body> {
        let doc = self.pool.first(1)?;
        let show = self.pool.at(&doc, 2)?;
        let size = show.pair(4).filter(|s| s.0 > 0.0 && s.1 > 0.0);
        let tree = show.msg(3)?;
        let mut nodes = Vec::new();
        let flat = tree.tos(2);
        if flat.is_empty() {
            self.nodes(tree.to(1)?, &mut nodes, &mut HashSet::new());
        } else {
            nodes = flat;
        }
        let mut slides = Vec::new();
        for id in nodes.into_iter().take(20_000) {
            let Some(node) = self.pool.get(id) else {
                continue;
            };
            let Some(s) = self.pool.at(&node, 2) else {
                continue;
            };
            let number = slides.len() + 1;
            self.number.set(Some(number));
            slides.push(self.slide(&node, &s));
        }
        (!slides.is_empty()).then_some(Body::Show {
            size: size.unwrap_or((1024.0, 768.0)),
            slides,
            drawing: false,
        })
    }

    /// 有下级的一棵树，从上往下数。
    fn nodes(&self, id: u64, out: &mut Vec<u64>, seen: &mut HashSet<u64>) {
        if !seen.insert(id) || seen.len() > 20_000 || self.deep.get() > 200 {
            return;
        }
        let Some(m) = self.pool.get(id) else { return };
        if m.has(2) {
            out.push(id);
        }
        self.deep.set(self.deep.get() + 1);
        for k in m.tos(1) {
            self.nodes(k, out, seen);
        }
        self.deep.set(self.deep.get() - 1);
    }

    fn slide(&self, node: &Msg, s: &Msg) -> Slide {
        let held = |id: u64| matches!(self.pool.kind(id), Some(7 | 12));
        let style = |s: &Msg| self.layers(s.to(1).unwrap_or(0), &[11]);
        let mut things = Vec::new();
        // 版式上的图形照画，占位的框不画。
        let mut masters = Vec::new();
        let mut up = self.pool.at(s, 17);
        while let Some(m) = up.filter(|_| masters.len() < 8) {
            up = self.pool.at(&m, 17);
            masters.push(m);
        }
        for m in masters.iter().rev() {
            for id in self.order(m).into_iter().filter(|i| !held(*i)) {
                things.extend(self.drawable(id));
            }
        }
        let own = style(s);
        let order = self.order(s);
        things.extend(order.iter().filter_map(|id| self.drawable(*id)));
        let numbered = node.flag(18) == Some(true) || flag(&own, 6) == Some(true);
        if let Some(n) = s.to(20).filter(|n| numbered && !order.contains(n)) {
            things.extend(self.drawable(n));
        }
        let back = std::iter::once(own)
            .chain(masters.iter().map(|m| style(m)))
            .find_map(|l| msg(&l, 1))
            .and_then(|f| self.fill(&f));
        let title = s.to(5).and_then(|t| self.pool.get(t)).and_then(|t| {
            let i = t.msg(1)?;
            Some(words(
                &self.story(i.to(4).or_else(|| i.to(2))?, &Look::default()),
            ))
        });
        let notes = self
            .pool
            .at(s, 27)
            .and_then(|n| n.to(1))
            .map(|n| trimmed(self.story(n, &Look::default())))
            .unwrap_or_default();
        Slide {
            name: title
                .unwrap_or_default()
                .replace('\n', " ")
                .trim()
                .to_owned(),
            hidden: node.flag(4) == Some(true),
            back,
            things,
            notes,
        }
    }

    fn pages(&self) -> Option<Body> {
        let doc = self.pool.first(10000)?;
        let side = |f: u32, usual: f64| doc.num(f).filter(|v| *v >= 0.0).unwrap_or(usual);
        let size = (side(30, 595.0).max(1.0), side(31, 842.0).max(1.0));
        let paper = Paper {
            size,
            margin: [
                side(32, 72.0),
                side(34, 72.0),
                side(33, 72.0),
                side(35, 72.0),
            ],
            bands: (side(36, 36.0), side(37, 36.0)),
        };
        if let Some(s) = self.pool.at(&doc, 7) {
            self.ends.set(s.whole(30).unwrap_or(0) > 0);
        }
        let mut floats = Vec::new();
        let mut seen = HashSet::new();
        for g in self.pool.at(&doc, 3).map(|f| f.msgs(1)).unwrap_or_default() {
            let page = g.whole(1).unwrap_or(0).min(100_000) as usize;
            for f in [2, 3, 4] {
                for id in g.msgs(f).iter().filter_map(|e| e.to(1)) {
                    if seen.insert(id) {
                        floats.extend(self.drawable(id).map(|f| (page, f)));
                    }
                }
            }
        }
        let (story, used) = match doc.to(4) {
            Some(b) => self.tell(b, &Look::default()),
            None => Default::default(),
        };
        if story.iter().all(|p| p.runs.is_empty()) && !floats.is_empty() {
            return Some(super::laid(size, floats));
        }
        let wide = size.0 - paper.margin[0] - paper.margin[2];
        let sections = used
            .iter()
            .map(|(id, columns)| {
                let mut s = self
                    .pool
                    .get(*id)
                    .map(|m| self.section(&m, wide))
                    .unwrap_or_default();
                s.columns = *columns;
                s
            })
            .collect();
        Some(Body::Text {
            paper,
            sections,
            story,
            floats,
        })
    }

    /// 一节的页眉页脚：各分左、中、右三份。
    fn section(&self, m: &Msg, wide: f64) -> Section {
        let mut out = Section::default();
        for (i, (f, on)) in [
            (23, m.flag(18) == Some(true)),
            (24, m.flag(19) == Some(true)),
            (25, true),
        ]
        .into_iter()
        .enumerate()
        {
            let Some(k) = self.pool.at(m, f).filter(|_| on) else {
                continue;
            };
            let bare = i == 0 && m.flag(28) == Some(true);
            let band = |f: u32| {
                let all: Vec<Story> = k
                    .tos(f)
                    .into_iter()
                    .map(|s| trimmed(self.story(s, &Look::default())))
                    .collect();
                let one = if bare { Vec::new() } else { band(&all, wide) };
                // 首页说了不同，又什么都没写的，就是空的。
                (i < 2 || !one.is_empty()).then_some(one)
            };
            out.heads[i] = band(1);
            out.feet[i] = band(2);
            self.missed.borrow_mut().other += k.tos(3).len();
        }
        if m.whole(21) == Some(1) {
            out.start = m.whole(22).map(|v| v as u32);
        }
        out
    }

    fn sheets(&self) -> Option<Body> {
        let doc = self.pool.first(1)?;
        let mut all = Vec::new();
        for s in doc.tos(1) {
            let Some(s) = self.pool.get(s) else { continue };
            let name = s.text(1).unwrap_or_default();
            for d in s.tos(2) {
                let info = self.pool.get(d);
                let g = match self.pool.kind(d) {
                    Some(6000) => info.and_then(|m| self.grid(&m)),
                    Some(6007) => info.and_then(|m| self.grid(&m.msg(1)?)),
                    Some(5000 | 5021) => {
                        self.missed.borrow_mut().charts += 1;
                        continue;
                    }
                    _ => None,
                };
                match g {
                    Some(g) => all.push((name.clone(), g)),
                    None => self.missed.borrow_mut().floats += 1,
                }
            }
        }
        (!all.is_empty()).then_some(Body::Sheets(all))
    }
}

pub fn up(v: Option<u64>) -> Up {
    match v {
        Some(1) => Up::Middle,
        Some(2) => Up::Bottom,
        _ => Up::Top,
    }
}

/// 左、中、右三份并成一行一行的，中间用制表位隔开。
fn band(all: &[Story], wide: f64) -> Story {
    let lines = all.iter().map(Vec::len).max().unwrap_or(0);
    // 只有一份有字的，按它在哪边对齐。
    let mut used = all.iter().enumerate().filter(|s| !s.1.is_empty());
    if let (Some((i, one)), None) = (used.next(), used.next()) {
        let mut one = one.clone();
        for p in &mut one {
            let own = p.form.way.unwrap_or(Way::Natural);
            if matches!(own, Way::Natural | Way::Left) && all.len() == 3 {
                p.form.way = Some([own, Way::Center, Way::Right][i]);
            }
        }
        return one;
    }
    (0..lines)
        .map(|i| {
            let first = all.iter().find_map(|s| s.get(i));
            let mut p = Para {
                look: first.map(|p| p.look.clone()).unwrap_or_default(),
                form: first.map(|p| p.form.clone()).unwrap_or_default(),
                ..Para::default()
            };
            p.form.way = Some(Way::Left);
            p.form.stops = Some(vec![
                Stop {
                    at: wide / 2.0,
                    kind: 1,
                    lead: String::new(),
                },
                Stop {
                    at: wide,
                    kind: 2,
                    lead: String::new(),
                },
            ]);
            for (k, s) in all.iter().enumerate() {
                if k > 0 {
                    p.runs.push(Run::Text {
                        text: "\t".to_owned(),
                        look: p.look.clone(),
                        link: None,
                    });
                }
                p.runs
                    .extend(s.get(i).map(|q| q.runs.clone()).unwrap_or_default());
            }
            p
        })
        .collect()
}

/// 形状：直接写着的路径，或者只写几个数的。
pub fn path(m: &Msg) -> Option<Path> {
    if let Some(p) = m.msg(3) {
        let size = p.pair(3)?;
        let (x, y) = p.pair(2).unwrap_or((0.0, 0.0));
        return Some(match p.whole(1).unwrap_or(0) {
            100 => figures::star(size, x, y),
            200 => figures::plus(size, x, y),
            t => figures::arrow(size, x, y, t == 0, t == 10),
        });
    }
    if let Some(p) = m.msg(4) {
        let size = p.pair(3)?;
        let v = p.num(2).unwrap_or(0.0);
        return Some(match p.whole(1).unwrap_or(0) {
            1 => figures::polygon(size, v),
            2 => figures::chevron(size, v),
            _ => figures::rounded(size, v),
        });
    }
    if let Some(p) = m.msg(6) {
        let size = p.pair(1)?;
        return Some(figures::bubble(
            size,
            p.pair(2).unwrap_or((size.0 / 2.0, size.1)),
            p.num(3).unwrap_or(20.0),
            p.num(4).unwrap_or(0.0),
            p.flag(5) == Some(true),
        ));
    }
    if let Some(p) = m.msg(8) {
        let mut segs = Vec::new();
        for s in p.msgs(1) {
            let nodes: Vec<[(f64, f64); 3]> = s
                .msgs(1)
                .iter()
                .filter_map(|n| {
                    let mid = n.pair(2)?;
                    Some([n.pair(1).unwrap_or(mid), mid, n.pair(3).unwrap_or(mid)])
                })
                .collect();
            figures::joined(&nodes, s.flag(2) == Some(true), &mut segs);
        }
        return figures::snug(segs);
    }
    let line = m.msg(7);
    let b = match &line {
        Some(l) => l.msg(1)?,
        None => m.msg(5)?,
    };
    let mut segs = Vec::new();
    match b.msg(3) {
        Some(p) => {
            for e in p.msgs(1) {
                let at: Vec<(f64, f64)> = e
                    .msgs(2)
                    .iter()
                    .map(|p| (p.num(1).unwrap_or(0.0), p.num(2).unwrap_or(0.0)))
                    .collect();
                segs.push(match (e.whole(1)?, &at[..]) {
                    (1, [a, ..]) => Seg::Move(a.0, a.1),
                    (2, [a, ..]) => Seg::Line(a.0, a.1),
                    (3, [a, b, ..]) => Seg::Quad([a.0, a.1, b.0, b.1]),
                    (4, [a, b, c, ..]) => Seg::Curve([a.0, a.1, b.0, b.1, c.0, c.1]),
                    (5, _) => Seg::Close,
                    _ => return None,
                });
            }
        }
        None => segs = figures::path(&b.text(1)?, (1.0, 1.0))?.segs,
    }
    // 连线只写了三个点：弯的是一段曲线，折的是两段直线。
    if let Some(l) = &line
        && let [Seg::Move(..), Seg::Line(a, b), Seg::Line(c, d)] = segs[..]
        && l.whole(2).unwrap_or(0) == 0
    {
        segs.truncate(1);
        segs.push(Seg::Quad([a, b, c, d]));
    }
    figures::snug(segs)
}
