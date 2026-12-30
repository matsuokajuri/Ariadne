//! 把测井记录读成一组组数据。2.0 及以前只有一组曲线；3.0 还可以有钻井、岩心、分层、射孔……
//! 每组自己有栏名（`~X_Definition`）和数据（`~X_Data | X_Definition`）。

/// `名称.单位  值 : 说明` 这样的一行。
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub unit: String,
    pub value: String,
    pub note: String,
}

fn entry(l: &str) -> Option<Entry> {
    let (name, rest) = l.split_once('.')?;
    let cut = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let cut = cut.min(rest.find(':').unwrap_or(rest.len()));
    let (unit, rest) = rest.split_at(cut);
    // 值里可能有冒号（时间），说明里很少有。
    let (value, note) = rest.rsplit_once(':').unwrap_or((rest, ""));
    Some(Entry {
        name: name.trim().to_owned(),
        unit: unit.trim().to_owned(),
        value: value.trim().to_owned(),
        note: note.trim().to_owned(),
    })
}

/// 一格：数，或者文字（岩性、日期）。
#[derive(Clone, Debug)]
enum Cell {
    Number(f64),
    Word(String),
}

/// 除了主要的那组，别的组最多留这么多行。
const ROWS: usize = 20_000;

/// 一组数据。
#[derive(Debug, Default)]
pub struct Group {
    /// 是哪一组：主要的那组没有名字。
    pub name: String,
    /// 第一条是深度。
    pub curves: Vec<Entry>,
    /// 每条曲线一串数，没有测到的是 NaN。
    pub data: Vec<Vec<f32>>,
    /// 一个数也没有的那些栏里的文字：在多深、写着什么。同样的只留第一个。
    pub words: Vec<Vec<(f64, String)>>,
    pub depth: Vec<f64>,
    pub short: bool,
    /// 深度在哪一栏；还没看到数据，或者哪一栏都不像，就没有。
    index: Option<usize>,
    /// 原样留着的行，画不成曲线时列成表。
    pub rows: Vec<Vec<String>>,
    /// 比 `ROWS` 还多，没有留下的。
    pub dropped: usize,
    seen: bool,
    left: Vec<Cell>,
}

/// 数据怎么写的。
#[derive(Clone, Copy)]
struct Way {
    wrap: bool,
    none: f64,
    mark: char,
}

impl Group {
    fn feed(&mut self, l: &str, way: Way) {
        let n = self.curves.len();
        if n == 0 {
            return;
        }
        let cell = |s: &str| {
            let s = s.trim();
            match s.parse::<f64>() {
                Ok(v) if (v - way.none).abs() < 1e-6 => Cell::Number(f64::NAN),
                Ok(v) => Cell::Number(v),
                Err(_) => Cell::Word(s.trim_matches('"').to_owned()),
            }
        };
        if way.mark == ' ' {
            self.left.extend(l.split_whitespace().map(cell));
        } else {
            self.left.extend(l.split(way.mark).map(cell));
        }
        // 一行写不下、折了行的，凑够一组才算；不折行的，少了的当作没有测。
        if !way.wrap {
            self.left.resize(n, Cell::Number(f64::NAN));
        }
        while self.left.len() >= n {
            let row: Vec<Cell> = self.left.drain(..n).collect();
            self.push(row);
        }
    }

    fn push(&mut self, mut row: Vec<Cell>) {
        if !self.name.is_empty() {
            if self.rows.len() < ROWS {
                let word = |c: &Cell| match c {
                    Cell::Number(v) if v.is_nan() => String::new(),
                    Cell::Number(v) => v.to_string(),
                    Cell::Word(s) => s.clone(),
                };
                self.rows.push(row.iter().map(word).collect());
            } else {
                self.dropped += 1;
            }
        }
        if !self.seen {
            self.seen = true;
            // 深度多半在第一栏；第一栏是时间、日期的，找叫深度的。
            let number = |i: &usize| matches!(row.get(*i), Some(Cell::Number(_)));
            let deep = |e: &Entry| e.name.to_uppercase().starts_with("DEPT");
            self.index = Some(0)
                .filter(number)
                .or_else(|| self.curves.iter().position(deep).filter(number));
            if let Some(i) = self.index {
                let own = self.curves.remove(i);
                self.curves.insert(0, own);
            }
            self.data.resize(self.curves.len() - 1, Vec::new());
            self.words.resize(self.curves.len() - 1, Vec::new());
        }
        let Some(i) = self.index else { return };
        let Cell::Number(depth) = row.remove(i) else {
            return;
        };
        if !depth.is_finite() {
            return;
        }
        self.depth.push(depth);
        for (k, c) in row.into_iter().enumerate() {
            self.data[k].push(match c {
                Cell::Number(v) => v as f32,
                Cell::Word(s) => {
                    let own = &mut self.words[k];
                    if !s.is_empty() && own.last().is_none_or(|l| l.1 != s) {
                        own.push((depth, s));
                    }
                    f32::NAN
                }
            });
        }
    }

    /// 从浅到深排好。
    fn finish(&mut self) {
        self.short = !self.left.is_empty();
        for (d, w) in self.data.iter().zip(&mut self.words) {
            // 偶尔写着别的的数（`ERR`、`-`），不算文字。
            if d.iter().any(|v| v.is_finite()) {
                w.clear();
            }
            w.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        if self.depth.first() > self.depth.last() {
            self.depth.reverse();
            self.data.iter_mut().for_each(|c| c.reverse());
        }
        // 深浅交错的画不成一条线，照深度排好。
        if self.depth.windows(2).any(|d| d[0] > d[1]) {
            let mut order: Vec<usize> = (0..self.depth.len()).collect();
            order.sort_by(|a, b| self.depth[*a].total_cmp(&self.depth[*b]));
            self.depth = order.iter().map(|i| self.depth[*i]).collect();
            for c in &mut self.data {
                *c = order.iter().map(|i| c[*i]).collect();
            }
        }
    }

    /// 像一条条曲线：第一栏一直往一个方向走，行数也够多。
    pub fn is_run(&self) -> bool {
        let up = self.depth.windows(2).all(|d| d[0] < d[1]);
        self.index == Some(0) && self.depth.len() >= 20 && up
    }
}

#[derive(Debug, Default)]
pub struct Well {
    pub facts: Vec<Entry>,
    /// 主要的那组在最前面。
    pub groups: Vec<Group>,
}

/// 正在读哪一节。
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Version,
    Facts { well: bool },
    Heads,
    Data,
    Other,
}

/// 一节的名字：哪一组、是什么。
fn section(line: &str) -> (Part, String) {
    let n = line.to_uppercase();
    let n = n.split('|').next().unwrap_or("").trim_end();
    let main = |g: String| if g == "LOG" { String::new() } else { g };
    for (word, part) in [
        ("_DEFINITION", Part::Heads),
        ("_DATA", Part::Data),
        ("_PARAMETER", Part::Facts { well: false }),
    ] {
        if n.contains(word) && !n.starts_with('A') {
            let own = n.replacen(word, "", 1);
            return (part, main(own.trim().to_owned()));
        }
    }
    let part = match n.chars().next() {
        Some('V') => Part::Version,
        Some('W') => Part::Facts { well: true },
        Some('P') => Part::Facts { well: false },
        Some('C') => Part::Heads,
        // 有的软件不写名字，后面直接是栏名。
        Some('A' | ' ' | '\t') => Part::Data,
        _ => Part::Other,
    };
    (part, String::new())
}

pub fn read(text: &str) -> Option<Well> {
    let mut w = Well::default();
    let (mut old, mut part, mut own) = (false, Part::Other, 0);
    let mut way = Way {
        wrap: false,
        none: -999.25,
        mark: ' ',
    };
    // 只有数据、没有别的说明的，栏名写在 `~A` 后面。
    let mut titles: Vec<String> = Vec::new();
    for l in text.lines() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(n) = l.strip_prefix('~') {
            let name;
            (part, name) = section(n);
            if matches!(part, Part::Heads | Part::Data) {
                // `Core_Data[2]` 是同一种的第二组，栏名也一样。
                let (base, more) = name.split_once('[').unwrap_or((&name, ""));
                let (base, name) = (base.trim(), name.trim());
                let at = |w: &Well, n: &str| w.groups.iter().position(|g| g.name == n);
                own = at(&w, name).unwrap_or_else(|| {
                    let head = at(&w, base).filter(|_| !more.is_empty());
                    let curves = head.map_or_else(Vec::new, |i| w.groups[i].curves.clone());
                    w.groups.push(Group {
                        name: name.to_owned(),
                        curves,
                        ..Group::default()
                    });
                    w.groups.len() - 1
                });
                // 又来一段主要的数据（有的软件把两次测的接在一起）：只看第一段。
                if part == Part::Data && w.groups[own].seen {
                    part = Part::Other;
                }
                titles = n.split_whitespace().skip(1).map(str::to_owned).collect();
            }
            continue;
        }
        match part {
            Part::Version => {
                let Some(e) = entry(l) else { continue };
                match &*e.name.to_uppercase() {
                    "WRAP" => way.wrap = e.value.to_uppercase().starts_with('Y'),
                    "VERS" => old = e.value.starts_with("1."),
                    "DLM" => {
                        way.mark = match &*e.value.to_uppercase() {
                            "COMMA" => ',',
                            "TAB" => '\t',
                            _ => ' ',
                        }
                    }
                    _ => {}
                }
            }
            Part::Facts { well } => {
                let Some(mut e) = entry(l) else { continue };
                let name = e.name.to_uppercase();
                let range = matches!(&*name, "STRT" | "STOP" | "STEP" | "NULL");
                // 1.2 版里值和说明是反过来写的。
                if old && well && !range {
                    std::mem::swap(&mut e.value, &mut e.note);
                }
                if name == "NULL" {
                    way.none = e.value.parse().unwrap_or(way.none);
                } else if !e.value.is_empty() {
                    w.facts.push(e);
                }
            }
            Part::Heads => w.groups[own].curves.extend(entry(l)),
            Part::Data => {
                let g = &mut w.groups[own];
                if g.curves.is_empty() {
                    let named = |n: &String| Entry {
                        name: n.clone(),
                        ..Entry::default()
                    };
                    g.curves = titles.iter().map(named).collect();
                }
                g.feed(l, way);
            }
            Part::Other => {}
        }
    }
    w.groups.retain(|g| g.seen);
    w.groups.iter_mut().for_each(Group::finish);
    // 主要的那组放最前面，别的照文件里的顺序。
    w.groups.sort_by_key(|g| !g.name.is_empty());
    (!w.groups.is_empty()).then_some(w)
}
