//! 别的软件的计划：Primavera P6 的 XER 和 XML、GanttProject、Planner、ProjectLibre。
//! 都换成 Project 的那种，用同一种样子显示。

use std::collections::HashMap;

use specular_project::{
    Assignment, Calendar, Constraint, Currency, Custom, Duration, Error, Kind, Link, LinkKind,
    Missing, Project, Resource, ResourceKind, Result, Task, Time, Unit, Value, Version, read_xml,
};

use super::old::xml_text;
use super::xml::{self, El};

/// 一层套一层，最深几层。
const DEEPEST: usize = 60;
/// 自己定义的字段最多几个。
const FIELDS: usize = 200;

/// ProjectLibre 在自己的数据后面放了一份 Project 的 XML。
const LIBRE: &[u8] = b"@@@@@@@@@@ProjectLibreSeparator_MSXML@@@@@@@@@@";

/// 是不是这几种之一；`text` 是解好码的文字。
pub fn read(b: &[u8], text: &dyn Fn() -> Option<String>) -> Option<Result<Project>> {
    if b.starts_with(&[0xac, 0xed]) {
        let at = memchr::memmem::find(b, LIBRE)? + LIBRE.len();
        return Some(read_xml(&xml_text(&b[at..])));
    }
    if b.starts_with(b"ERMHDR") {
        return Some(xer(&text()?));
    }
    let head = xml_text(&b[..b.len().min(4096)]);
    let first = head
        .split('<')
        .skip(1)
        .find(|t| !t.starts_with(['?', '!']))?;
    let name = first.split([' ', '>', '\r', '\n', '\t']).next()?;
    let own = match name {
        "APIBusinessObjects" => pmxml as fn(&El) -> Project,
        "project" if first.contains("mrproject-version") => planner,
        "project" if head.contains("<taskproperties") || first.contains("view-date=") => gan,
        "project" if head.contains("<tasks") && first.contains("webLink=") => gan,
        _ => return None,
    };
    let text = xml_text(b);
    let root = xml::parse(&text).or_else(|| xml::parse(&xml::completed(&text)?));
    Some(root.map(|r| own(&r)).ok_or(Error::Damaged("not a plan")))
}

fn blank() -> Project {
    Project {
        version: Version::V14,
        title: String::new(),
        author: String::new(),
        company: String::new(),
        start: None,
        finish: None,
        currency: Currency {
            symbol: String::new(),
            digits: 2,
            after: false,
            space: false,
        },
        tasks: Vec::new(),
        links: Vec::new(),
        resources: Vec::new(),
        assignments: Vec::new(),
        calendar: Calendar::default(),
        names: Vec::new(),
        missing: Missing::default(),
    }
}

fn day_of(y: i64, m: i64, d: i64) -> Option<i32> {
    let fits = (1900..2200).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d);
    let day = super::format::days(y, m as u32, d as u32) - 5112;
    fits.then(|| i32::try_from(day).ok()).flatten()
}

/// `2024-03-05 08:00`、`2024-03-05T08:00:00`、`20240305T080000Z`、`2024-03-05`。
fn when(s: &str) -> Option<Time> {
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    let n = |a: usize, b: usize| digits.get(a..b).and_then(|d| d.parse::<i64>().ok());
    let day = day_of(n(0, 4)?, n(4, 6)?, n(6, 8)?)?;
    let (h, m) = (
        n(8, 10).unwrap_or(0).min(24),
        n(10, 12).unwrap_or(0).min(59),
    );
    let tenths = i32::try_from(h * 600 + m * 10).ok()?;
    Some(Time(day.checked_mul(14_400)?.checked_add(tenths)?))
}

fn days(value: f64) -> Duration {
    Duration {
        value,
        unit: Unit::Days,
        ..Duration::default()
    }
}

/// 一段网页里的字。
fn bare(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some((before, after)) = rest.split_once('<') {
        out.push_str(before);
        let Some((tag, more)) = after.split_once('>') else {
            rest = "";
            break;
        };
        let tag = tag.to_ascii_lowercase();
        if tag.starts_with("br") || tag.starts_with("/p") || tag.starts_with("/li") {
            out.push('\n');
        }
        rest = more;
    }
    out.push_str(rest);
    specular_epub::unescape(&out).trim().to_owned()
}

/// 自己定义的字段：按名字排号。
#[derive(Default)]
struct Fields(Vec<(Kind, u8, String)>);

impl Fields {
    fn add(&mut self, name: &str, value: Value, to: &mut Vec<Custom>) {
        let kind = match value {
            Value::Text(_) => Kind::Text,
            Value::Number(_) => Kind::Number,
            Value::Date(_) => Kind::Date,
            Value::Cost(_) => Kind::Cost,
            Value::Duration(_) => Kind::Duration,
        };
        let known = self.0.iter().find(|f| f.0 == kind && f.2 == name);
        let index = match known {
            Some(f) => f.1,
            None => {
                let n = self.0.iter().filter(|f| f.0 == kind).count();
                if n >= FIELDS {
                    return;
                }
                self.0.push((kind, n as u8 + 1, name.to_owned()));
                n as u8 + 1
            }
        };
        match to.iter_mut().find(|c| (c.kind, c.index) == (kind, index)) {
            // 一个字段有几个值的，写在一起。
            Some(Custom {
                value: Value::Text(old),
                ..
            }) => {
                if let Value::Text(more) = value {
                    old.push_str(", ");
                    old.push_str(&more);
                }
            }
            Some(_) => {}
            None => to.push(Custom { kind, index, value }),
        }
    }
}

// ───────────── Primavera P6 ─────────────

/// 工作分解结构里的一项。
struct Branch {
    id: String,
    up: String,
    code: String,
    name: String,
    order: f64,
}

/// 一项作业，属于哪一支。
struct Job {
    id: String,
    branch: String,
    task: Task,
}

#[derive(Default)]
struct P6 {
    branches: Vec<Branch>,
    jobs: Vec<Job>,
    fields: Fields,
    /// 人和材料在文件里的编号。
    people: HashMap<String, i32>,
    /// 一天几个小时。
    day: f64,
}

impl P6 {
    fn hours(&self) -> f64 {
        if self.day > 0.0 { self.day } else { 8.0 }
    }

    /// 排成一棵树，写进计划；返回作业在计划里的编号。
    fn lay(self, p: &mut Project) -> HashMap<String, i32> {
        let known: HashMap<&str, usize> = self
            .branches
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.as_str(), i))
            .collect();
        let mut under: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
        for (i, b) in self.branches.iter().enumerate() {
            let up = known.get(b.up.as_str()).copied().filter(|u| *u != i);
            under.entry(up).or_default().push(i);
        }
        for v in under.values_mut() {
            v.sort_by(|a, b| {
                let (a, b) = (&self.branches[*a], &self.branches[*b]);
                a.order
                    .total_cmp(&b.order)
                    .then_with(|| a.code.cmp(&b.code))
            });
        }
        let mut own: HashMap<Option<usize>, Vec<Job>> = HashMap::new();
        for j in self.jobs {
            own.entry(known.get(j.branch.as_str()).copied())
                .or_default()
                .push(j);
        }
        for v in own.values_mut() {
            v.sort_by(|a, b| a.task.code.cmp(&b.task.code));
        }
        let mut tree = Tree {
            branches: &self.branches,
            under,
            own,
            ids: HashMap::new(),
            seen: vec![false; self.branches.len()],
            p,
        };
        tree.lay(None, 0);
        // 绕成一圈的，从头一个起。
        for i in 0..self.branches.len() {
            if !tree.seen[i] {
                tree.branch(i, 0);
            }
        }
        let ids = tree.ids;
        p.names = self.fields.0;
        for (i, t) in p.tasks.iter_mut().enumerate() {
            t.id = i as i32 + 1;
        }
        ids
    }
}

struct Tree<'a> {
    branches: &'a [Branch],
    under: HashMap<Option<usize>, Vec<usize>>,
    own: HashMap<Option<usize>, Vec<Job>>,
    ids: HashMap<String, i32>,
    seen: Vec<bool>,
    p: &'a mut Project,
}

impl Tree<'_> {
    fn lay(&mut self, at: Option<usize>, level: usize) {
        for j in self.own.remove(&at).unwrap_or_default() {
            let uid = self.p.tasks.len() as i32 + 1;
            self.ids.insert(j.id, uid);
            self.p.tasks.push(Task {
                uid,
                level: level as u16 + 1,
                ..j.task
            });
        }
        for i in self.under.get(&at).cloned().unwrap_or_default() {
            self.branch(i, level);
        }
    }

    fn branch(&mut self, i: usize, level: usize) {
        if std::mem::replace(&mut self.seen[i], true) || level > DEEPEST {
            return;
        }
        let row = self.p.tasks.len();
        let b = &self.branches[i];
        self.p.tasks.push(Task {
            uid: row as i32 + 1,
            level: level as u16 + 1,
            name: b.name.clone(),
            wbs: b.code.clone(),
            summary: true,
            priority: 500,
            ..Task::default()
        });
        self.lay(Some(i), level + 1);
        let (first, rest) = self.p.tasks.split_at_mut(row + 1);
        total(&mut first[row], rest, &self.p.calendar);
    }
}

/// 一组任务合起来的日期、工期和完成了多少。
fn total(sum: &mut Task, rest: &[Task], calendar: &Calendar) {
    let own = || rest.iter().filter(|t| !t.summary);
    sum.start = own().filter_map(|t| t.start.or(t.finish)).min();
    sum.finish = own().filter_map(|t| t.finish.or(t.start)).max();
    if let (Some(a), Some(b)) = (sum.start, sum.finish) {
        let last = b.day().min(a.day().saturating_add(40_000));
        let n = (a.day()..=last).filter(|d| calendar.works(*d)).count();
        sum.duration = Some(days(n as f64));
    }
    let long = |t: &Task| t.duration.map_or(0.0, |d| d.value);
    let all: f64 = own().map(long).sum();
    if all > 0.0 {
        let done: f64 = own().map(|t| long(t) * f64::from(t.percent)).sum();
        sum.percent = (done / all).clamp(0.0, 100.0) as u8;
    }
}

fn limit(code: &str) -> Option<Constraint> {
    Some(match code {
        "CS_MSO" | "CS_MANDSTART" | "Start On" | "Mandatory Start" => Constraint::MustStartOn,
        "CS_MEO" | "CS_MANDFIN" | "Finish On" | "Mandatory Finish" => Constraint::MustFinishOn,
        "CS_MSOA" | "Start On or After" => Constraint::StartNoEarlierThan,
        "CS_MSOB" | "Start On or Before" => Constraint::StartNoLaterThan,
        "CS_MEOA" | "Finish On or After" => Constraint::FinishNoEarlierThan,
        "CS_MEOB" | "Finish On or Before" => Constraint::FinishNoLaterThan,
        "CS_ALAP" | "As Late As Possible" => Constraint::AsLateAsPossible,
        _ => return None,
    })
}

fn joined(code: &str) -> LinkKind {
    match code {
        "PR_SS" | "Start to Start" | "SS" => LinkKind::StartToStart,
        "PR_FF" | "Finish to Finish" | "FF" => LinkKind::FinishToFinish,
        "PR_SF" | "Start to Finish" | "SF" => LinkKind::StartToFinish,
        _ => LinkKind::FinishToStart,
    }
}

/// XER 的一张表：列名，和一行一行。
#[derive(Default)]
struct Table<'t> {
    heads: Vec<&'t str>,
    rows: Vec<Vec<&'t str>>,
}

struct Row<'a, 't>(&'a Table<'t>, &'a [&'t str]);

impl<'t> Table<'t> {
    fn iter(&self) -> impl Iterator<Item = Row<'_, 't>> {
        self.rows.iter().map(move |r| Row(self, r))
    }
}

impl<'t> Row<'_, 't> {
    fn at(&self, name: &str) -> &'t str {
        let i = self.0.heads.iter().position(|h| *h == name);
        i.and_then(|i| self.1.get(i)).copied().unwrap_or("")
    }

    fn num(&self, name: &str) -> f64 {
        // 有的地方小数点写成逗号。
        self.at(name).replace(',', ".").parse().unwrap_or(0.0)
    }

    fn time(&self, name: &str) -> Option<Time> {
        when(self.at(name))
    }
}

fn xer(text: &str) -> Result<Project> {
    let mut all: HashMap<&str, Table> = HashMap::new();
    let mut now = "";
    let mut ended = false;
    let head: Vec<&str> = text.lines().next().unwrap_or("").split('\t').collect();
    for l in text.lines() {
        let mut cells = l.trim_end_matches('\r').split('\t');
        match cells.next() {
            Some("%T") => {
                now = cells.next().unwrap_or("");
                all.entry(now).or_default();
            }
            Some("%F") => all.entry(now).or_default().heads = cells.collect(),
            Some("%R") => all.entry(now).or_default().rows.push(cells.collect()),
            Some("%E") => ended = true,
            _ => {}
        }
    }
    let empty = Table::default();
    let of = |name: &str| all.get(name).unwrap_or(&empty);
    let mut p = blank();
    p.missing.end = !ended;
    p.company = String::new();
    let projects = of("PROJECT");
    if let Some(r) = projects.iter().next() {
        p.start = r.time("plan_start_date");
        p.finish = r.time("scd_end_date").or_else(|| r.time("plan_end_date"));
    }
    let money = head
        .iter()
        .rev()
        .find(|c| c.len() == 3)
        .copied()
        .unwrap_or("");
    let money = of("CURRTYPE")
        .iter()
        .find(|r| r.at("curr_short_name") == money);
    if let Some(r) = money {
        let how = r.at("pos_curr_fmt_type");
        p.currency = Currency {
            symbol: r.at("curr_symbol").to_owned(),
            digits: r.num("decimal_digit_cnt").clamp(0.0, 4.0) as u8,
            after: how.ends_with('#'),
            space: how.contains(' '),
        };
    }
    let mut own = P6::default();
    // 几种日历：各自一天几个小时；画图用计划自己的那种。
    let main = projects.iter().next().map_or("", |r| r.at("clndr_id"));
    let mut hours: HashMap<&str, f64> = HashMap::new();
    for r in of("CALENDAR").iter() {
        hours.insert(r.at("clndr_id"), r.num("day_hr_cnt"));
        if r.at("clndr_id") == main || main.is_empty() && r.at("default_flag") == "Y" {
            own.day = r.num("day_hr_cnt");
            p.calendar = shifts(r.at("clndr_data")).unwrap_or_default();
        }
    }
    for r in of("PROJWBS").iter() {
        own.branches.push(Branch {
            id: r.at("wbs_id").to_owned(),
            up: r.at("parent_wbs_id").to_owned(),
            code: r.at("wbs_short_name").to_owned(),
            name: r.at("wbs_name").to_owned(),
            order: r.num("seq_num"),
        });
        if r.at("proj_node_flag") == "Y" && p.title.is_empty() {
            p.title = r.at("wbs_name").to_owned();
        }
    }
    // 分类码、自己加的字段、记事，按作业收好。
    let mut more: HashMap<&str, Vec<(String, Value)>> = HashMap::new();
    let kinds: HashMap<&str, &str> = of("ACTVTYPE")
        .iter()
        .map(|r| (r.at("actv_code_type_id"), r.at("actv_code_type")))
        .collect();
    let codes: HashMap<&str, (&str, String)> = of("ACTVCODE")
        .iter()
        .map(|r| {
            let (short, long) = (r.at("short_name"), r.at("actv_code_name"));
            let shown = if long.is_empty() || long == short {
                short.to_owned()
            } else {
                format!("{short} {long}")
            };
            (r.at("actv_code_id"), (r.at("actv_code_type_id"), shown))
        })
        .collect();
    for r in of("TASKACTV").iter() {
        if let Some((kind, shown)) = codes.get(r.at("actv_code_id")) {
            let name = kinds.get(kind).copied().unwrap_or("");
            let value = Value::Text(shown.clone());
            more.entry(r.at("task_id"))
                .or_default()
                .push((name.to_owned(), value));
        }
    }
    let extra: HashMap<&str, &str> = of("UDFTYPE")
        .iter()
        .filter(|r| r.at("table_name") == "TASK")
        .map(|r| (r.at("udf_type_id"), r.at("udf_type_label")))
        .collect();
    for r in of("UDFVALUE").iter() {
        let Some(name) = extra.get(r.at("udf_type_id")) else {
            continue;
        };
        let value = if let Some(t) = r.time("udf_date") {
            Value::Date(t)
        } else if !r.at("udf_number").is_empty() {
            Value::Number(r.num("udf_number"))
        } else {
            Value::Text(r.at("udf_text").to_owned())
        };
        more.entry(r.at("fk_id"))
            .or_default()
            .push(((*name).to_owned(), value));
    }
    let mut notes: HashMap<&str, String> = HashMap::new();
    for r in of("TASKMEMO").iter() {
        let text = bare(&r.at("task_memo").replace('\u{7f}', "\n"));
        let own = notes.entry(r.at("task_id")).or_default();
        if !own.is_empty() {
            own.push('\n');
        }
        own.push_str(&text);
    }
    for r in of("RSRC").iter() {
        let uid = own.people.len() as i32 + 1;
        own.people.insert(r.at("rsrc_id").to_owned(), uid);
        p.resources.push(Resource {
            uid,
            id: uid,
            kind: match r.at("rsrc_type") {
                "RT_Mat" => ResourceKind::Material,
                _ => ResourceKind::Work,
            },
            name: r.at("rsrc_name").to_owned(),
            initials: r.at("rsrc_short_name").to_owned(),
            email: r.at("email_addr").to_owned(),
            ..Resource::default()
        });
    }
    for r in of("RSRCRATE").iter() {
        let found = own.people.get(r.at("rsrc_id")).map(|u| *u as usize - 1);
        if let Some(own) = found.and_then(|i| p.resources.get_mut(i)) {
            own.rate = r.num("cost_per_qty");
            own.rate_unit = (own.kind == ResourceKind::Work).then_some(Unit::Hours);
            own.max_units = r.num("max_qty_per_hr");
        }
    }
    let mut costs: HashMap<&str, f64> = HashMap::new();
    for r in of("TASKRSRC").iter() {
        let real = r.num("act_reg_cost") + r.num("act_ot_cost") + r.num("remain_cost");
        let cost = if real > 0.0 {
            real
        } else {
            r.num("target_cost")
        };
        *costs.entry(r.at("task_id")).or_default() += cost;
    }
    for r in of("TASK").iter() {
        let day = hours.get(r.at("clndr_id")).copied().filter(|h| *h > 0.0);
        let day = day.unwrap_or(own.hours());
        let (target, left) = (r.num("target_drtn_hr_cnt"), r.num("remain_drtn_hr_cnt"));
        let status = r.at("status_code");
        let (done, rest) = (
            r.num("act_work_qty") + r.num("act_equip_qty"),
            r.num("remain_work_qty") + r.num("remain_equip_qty"),
        );
        let part = |a: f64, b: f64| if b > 0.0 { a / b * 100.0 } else { 0.0 };
        let percent = match (status, r.at("complete_pct_type")) {
            ("TK_Complete", _) => 100.0,
            ("TK_NotStart", _) => 0.0,
            (_, "CP_Drtn") => part(target - left, target),
            (_, "CP_Units") => part(done, done + rest),
            _ => r.num("phys_complete_pct"),
        };
        let id = r.at("task_id");
        let mut task = Task {
            name: r.at("task_name").to_owned(),
            code: r.at("task_code").to_owned(),
            milestone: matches!(r.at("task_type"), "TT_Mile" | "TT_FinMile"),
            start: r
                .time("act_start_date")
                .or_else(|| r.time("early_start_date"))
                .or_else(|| r.time("target_start_date")),
            finish: r
                .time("act_end_date")
                .or_else(|| r.time("early_end_date"))
                .or_else(|| r.time("target_end_date")),
            duration: Some(days(target / day)),
            percent: percent.clamp(0.0, 100.0) as u8,
            actual_start: r.time("act_start_date"),
            actual_finish: r.time("act_end_date"),
            constraint: limit(r.at("cstr_type")).map(|c| (c, r.time("cstr_date"))),
            priority: 500,
            work: done + rest,
            cost: costs.get(id).copied().unwrap_or(0.0),
            notes: notes.remove(id).unwrap_or_default().into_bytes(),
            ..Task::default()
        };
        // 改过计划日期的，原来的当作基线。
        if task.actual_start.is_some() {
            task.baseline_start = r.time("target_start_date");
            task.baseline_finish = r.time("target_end_date");
        }
        for (name, value) in more.remove(id).unwrap_or_default() {
            own.fields.add(&name, value, &mut task.custom);
        }
        own.jobs.push(Job {
            id: id.to_owned(),
            branch: r.at("wbs_id").to_owned(),
            task,
        });
    }
    let day = own.hours();
    let people = std::mem::take(&mut own.people);
    let ids = own.lay(&mut p);
    for r in of("TASKPRED").iter() {
        let (from, to) = (ids.get(r.at("pred_task_id")), ids.get(r.at("task_id")));
        let (Some(&from), Some(&to)) = (from, to) else {
            continue;
        };
        p.links.push(Link {
            from,
            to,
            kind: joined(r.at("pred_type")),
            lag: days(r.num("lag_hr_cnt") / day),
        });
    }
    for r in of("TASKRSRC").iter() {
        let (task, who) = (ids.get(r.at("task_id")), people.get(r.at("rsrc_id")));
        if let (Some(&task), Some(&resource)) = (task, who) {
            let work = r.num("act_reg_qty") + r.num("act_ot_qty") + r.num("remain_qty");
            give(&mut p, task, resource, r.num("target_qty_per_hr"), work);
        }
    }
    if p.tasks.is_empty() {
        return Err(Error::Damaged("no tasks"));
    }
    Ok(p)
}

fn give(p: &mut Project, task: i32, resource: i32, units: f64, work: f64) {
    p.assignments.push(Assignment {
        task,
        resource,
        units,
        work,
    });
    if let Some(r) = p.resources.get_mut(resource as usize - 1) {
        r.work += work;
    }
}

/// P6 日历里的一段：`(0||名字(参数)(里面的))`。
struct Shift {
    name: String,
    args: String,
    inside: Vec<Shift>,
}

fn shift(s: &[u8], at: &mut usize, deep: usize) -> Option<Shift> {
    let skip = |at: &mut usize| {
        while s
            .get(*at)
            .is_some_and(|c| c.is_ascii_whitespace() || *c == 0x7f)
        {
            *at += 1;
        }
    };
    let until = |at: &mut usize, stop: u8| {
        let from = *at;
        while s.get(*at).is_some_and(|c| *c != stop) {
            *at += 1;
        }
        String::from_utf8_lossy(s.get(from..*at).unwrap_or(&[])).into_owned()
    };
    skip(at);
    if s.get(*at) != Some(&b'(') || deep > 12 {
        return None;
    }
    *at += 1;
    let name = until(at, b'(');
    *at += 1;
    let args = until(at, b')');
    *at += 1;
    skip(at);
    let mut inside = Vec::new();
    if s.get(*at) == Some(&b'(') {
        *at += 1;
        while let Some(x) = shift(s, at, deep + 1) {
            inside.push(x);
        }
        skip(at);
        *at += 1;
    }
    skip(at);
    *at += 1;
    let name = name.trim().rsplit('|').next().unwrap_or("").to_owned();
    Some(Shift { name, args, inside })
}

/// 哪几天上班：每周的，和单独说的。
fn shifts(data: &str) -> Option<Calendar> {
    let all = shift(data.as_bytes(), &mut 0, 0)?;
    let part = |name: &str| all.inside.iter().find(|s| s.name == name);
    let mut out = Calendar {
        week: [false; 7],
        exceptions: Vec::new(),
    };
    for d in &part("DaysOfWeek")?.inside {
        let n = d.name.parse::<usize>().ok()?;
        if let Some(own) = n.checked_sub(1).and_then(|n| out.week.get_mut(n)) {
            *own = !d.inside.is_empty();
        }
    }
    if !out.week.contains(&true) {
        return None;
    }
    for d in part("Exceptions").map_or(&[][..], |e| &e.inside) {
        let day = d.args.split('|').skip_while(|a| *a != "d").nth(1);
        // 和电子表格一样，从 1899 年最后一天的前一天数起。
        if let Some(n) = day.and_then(|d| d.parse::<i32>().ok()) {
            let day = n - 25_569 - 5112;
            out.exceptions.push((day, day, !d.inside.is_empty()));
        }
    }
    Some(out)
}

fn said<'a>(e: &'a El, name: &str) -> std::borrow::Cow<'a, str> {
    e.kid(name)
        .map_or_else(Default::default, |k| k.words().into())
}

fn pmxml(root: &El) -> Project {
    let mut p = blank();
    let mut own = P6::default();
    let num = |e: &El, k: &str| said(e, k).trim().parse::<f64>().unwrap_or(0.0);
    let time = |e: &El, k: &str| when(&said(e, k));
    let currency = root.all("Currency").next();
    if let Some(c) = currency {
        p.currency.symbol = said(c, "Symbol").into_owned();
        p.currency.digits = num(c, "DecimalPlaces").clamp(0.0, 4.0) as u8;
    }
    let mut hours: HashMap<String, f64> = HashMap::new();
    let plans: Vec<&El> = root.all("Project").collect();
    let main = plans
        .first()
        .map(|e| said(e, "ActivityDefaultCalendarObjectId"));
    let mut calendars: Vec<&El> = root.all("Calendar").collect();
    calendars.extend(plans.iter().flat_map(|e| e.all("Calendar")));
    for c in calendars {
        let id = said(c, "ObjectId").into_owned();
        hours.insert(id.clone(), num(c, "HoursPerDay"));
        if main.as_deref() == Some(&*id) {
            own.day = num(c, "HoursPerDay");
            p.calendar = weeks(c);
        }
    }
    for r in root.all("Resource") {
        let uid = own.people.len() as i32 + 1;
        own.people.insert(said(r, "ObjectId").into_owned(), uid);
        p.resources.push(Resource {
            uid,
            id: uid,
            kind: match &*said(r, "ResourceType") {
                "Material" => ResourceKind::Material,
                _ => ResourceKind::Work,
            },
            name: said(r, "Name").into_owned(),
            initials: said(r, "Id").into_owned(),
            email: said(r, "EmailAddress").into_owned(),
            ..Resource::default()
        });
    }
    let codes: HashMap<String, (String, String)> = root
        .all("ActivityCode")
        .chain(plans.iter().flat_map(|e| e.all("ActivityCode")))
        .map(|c| {
            let shown = format!("{} {}", said(c, "CodeValue"), said(c, "Description"));
            let kind = said(c, "CodeTypeName").into_owned();
            (
                said(c, "ObjectId").into_owned(),
                (kind, shown.trim().to_owned()),
            )
        })
        .collect();
    for (n, e) in plans.iter().enumerate() {
        let top = format!("p{n}");
        let name = said(e, "Name").into_owned();
        if n == 0 {
            p.title.clone_from(&name);
            p.start = time(e, "PlannedStartDate");
            p.finish = time(e, "ScheduledFinishDate").or_else(|| time(e, "FinishDate"));
        }
        own.branches.push(Branch {
            id: top.clone(),
            up: String::new(),
            code: said(e, "Id").into_owned(),
            name,
            order: n as f64,
        });
        for b in e.all("WBS") {
            let up = said(b, "ParentObjectId").into_owned();
            own.branches.push(Branch {
                id: said(b, "ObjectId").into_owned(),
                up: if up.is_empty() { top.clone() } else { up },
                code: said(b, "Code").into_owned(),
                name: said(b, "Name").into_owned(),
                order: num(b, "SequenceNumber"),
            });
        }
        for a in e.all("Activity") {
            let day = hours.get(&*said(a, "CalendarObjectId")).copied();
            let day = day.filter(|h| *h > 0.0).unwrap_or(own.hours());
            let branch = said(a, "WBSObjectId").into_owned();
            let percent = match &*said(a, "Status") {
                "Completed" => 100.0,
                "Not Started" => 0.0,
                _ => num(a, "PercentComplete") * 100.0,
            };
            let kind = said(a, "PrimaryConstraintType");
            let mut task = Task {
                name: said(a, "Name").into_owned(),
                code: said(a, "Id").into_owned(),
                milestone: said(a, "Type").ends_with("Milestone"),
                start: time(a, "ActualStartDate")
                    .or_else(|| time(a, "StartDate"))
                    .or_else(|| time(a, "PlannedStartDate")),
                finish: time(a, "ActualFinishDate")
                    .or_else(|| time(a, "FinishDate"))
                    .or_else(|| time(a, "PlannedFinishDate")),
                duration: Some(days(num(a, "PlannedDuration") / day)),
                percent: percent.clamp(0.0, 100.0) as u8,
                actual_start: time(a, "ActualStartDate"),
                actual_finish: time(a, "ActualFinishDate"),
                constraint: limit(&kind).map(|c| (c, time(a, "PrimaryConstraintDate"))),
                priority: 500,
                work: num(a, "PlannedLaborUnits") + num(a, "PlannedNonLaborUnits"),
                cost: num(a, "PlannedLaborCost")
                    + num(a, "PlannedNonLaborCost")
                    + num(a, "PlannedMaterialCost"),
                ..Task::default()
            };
            let mut notes = Vec::new();
            for note in e.all("ActivityNote") {
                if said(note, "ActivityObjectId") == said(a, "ObjectId") {
                    notes.push(bare(&said(note, "RawTextNote")));
                }
            }
            task.notes = notes.join("\n").into_bytes();
            for c in a.all("Code") {
                if let Some((kind, shown)) = codes.get(&*said(c, "ValueObjectId")) {
                    own.fields
                        .add(kind, Value::Text(shown.clone()), &mut task.custom);
                }
            }
            own.jobs.push(Job {
                id: said(a, "ObjectId").into_owned(),
                branch: if branch.is_empty() {
                    top.clone()
                } else {
                    branch
                },
                task,
            });
        }
    }
    let day = own.hours();
    let people = std::mem::take(&mut own.people);
    let ids = own.lay(&mut p);
    for e in &plans {
        let links = e
            .all("Relationship")
            .chain(root.all("Relationship").filter(|_| plans.len() == 1));
        for r in links {
            let of = |k: &str| ids.get(&*said(r, k)).copied();
            let ends = (
                of("PredecessorActivityObjectId"),
                of("SuccessorActivityObjectId"),
            );
            if let (Some(from), Some(to)) = ends {
                p.links.push(Link {
                    from,
                    to,
                    kind: joined(&said(r, "Type")),
                    lag: days(num(r, "Lag") / day),
                });
            }
        }
        for r in e.all("ResourceAssignment") {
            let task = ids.get(&*said(r, "ActivityObjectId"));
            let who = people.get(&*said(r, "ResourceObjectId"));
            if let (Some(&task), Some(&who)) = (task, who) {
                give(
                    &mut p,
                    task,
                    who,
                    num(r, "PlannedUnitsPerTime"),
                    num(r, "PlannedUnits"),
                );
            }
        }
    }
    p
}

/// `StandardWorkWeek` 和 `HolidayOrExceptions`。
fn weeks(c: &El) -> Calendar {
    const NAMES: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let works = |e: &El| e.all("WorkTime").any(|w| w.kid("Start").is_some());
    let mut out = Calendar::default();
    if let Some(w) = c.kid("StandardWorkWeek") {
        for d in w.all("StandardWorkHours") {
            let day = said(d, "DayOfWeek");
            if let Some(i) = NAMES.iter().position(|n| *n == &*day) {
                out.week[i] = works(d);
            }
        }
    }
    if !out.week.contains(&true) {
        out = Calendar::default();
    }
    if let Some(all) = c.kid("HolidayOrExceptions") {
        for d in all.all("HolidayOrException") {
            if let Some(t) = when(&said(d, "Date")) {
                out.exceptions.push((t.day(), t.day(), works(d)));
            }
        }
    }
    out
}

// ───────────── GanttProject ─────────────

fn gan(root: &El) -> Project {
    let mut p = blank();
    let text = |e: &El, k: &str| e.at(k).unwrap_or("").to_owned();
    p.title = text(root, "name");
    p.company = text(root, "company");
    if let Some(c) = root.kid("calendars") {
        let week = c.down("day-types/default-week");
        if let Some(w) = week {
            // 0 是上班，1 是休息。
            let names = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
            for (own, n) in p.calendar.week.iter_mut().zip(names) {
                *own = w.at(n).map_or(*own, |v| v == "0");
            }
        }
        for d in c.all("date") {
            let n = |k: &str| d.at(k).and_then(|v| v.parse::<i64>().ok());
            let (Some(m), Some(day)) = (n("month"), n("date")) else {
                continue;
            };
            let works = d.at("type") == Some("WORKING_DAY");
            // 没有写哪一年的，每年都是。
            let years = match n("year") {
                Some(y) => y..=y,
                None => 1990..=2060,
            };
            for day in years.filter_map(|y| day_of(y, m, day)) {
                p.calendar.exceptions.push((day, day, works));
            }
        }
    }
    let mut fields = Fields::default();
    let mut names: HashMap<&str, (&str, &str)> = HashMap::new();
    let mut ids: HashMap<&str, i32> = HashMap::new();
    let mut found = Vec::new();
    if let Some(all) = root.kid("tasks") {
        for k in all
            .down("taskproperties")
            .into_iter()
            .flat_map(|t| t.all("taskproperty"))
        {
            if let (Some(id), Some("custom")) = (k.at("id"), k.at("type")) {
                let kind = k.at("valuetype").unwrap_or("");
                names.insert(id, (k.at("name").unwrap_or(""), kind));
            }
        }
        gather(all, 1, &mut found);
    }
    for (row, (level, e)) in found.iter().enumerate() {
        let uid = row as i32 + 1;
        ids.insert(e.at("id").unwrap_or(""), uid);
        let start = when(e.at("start").unwrap_or(""));
        let long = e.num("duration").unwrap_or(0.0).clamp(0.0, 36_500.0);
        let milestone = e.at("meeting") == Some("true");
        // 只数上班的日子，数够了那天就是最后一天。
        let last = start.map(|s| {
            let mut day = s.day();
            let mut left = long as i64;
            for _ in 0..200_000 {
                left -= i64::from(p.calendar.works(day));
                if left <= 0 {
                    break;
                }
                day += 1;
            }
            day
        });
        let on = |d: i32| {
            let (y, m, d) = Time::midnight(d).date();
            format!("{y}-{m:02}-{d:02}")
        };
        let mut task = Task {
            uid,
            id: uid,
            level: *level,
            name: text(e, "name"),
            summary: e.kid("task").is_some(),
            milestone,
            start,
            finish: match milestone {
                true => start,
                false => last.map(|d| Time::midnight(d + 1)),
            },
            start_text: start.map(|s| on(s.day())).unwrap_or_default(),
            finish_text: last.map(on).unwrap_or_default(),
            duration: Some(days(if milestone { 0.0 } else { long })),
            percent: e.num("complete").unwrap_or(0.0).clamp(0.0, 100.0) as u8,
            priority: match e.at("priority") {
                Some("3") => 100,
                Some("0") => 300,
                Some("2") => 700,
                Some("4") => 900,
                _ => 500,
            },
            cost: match e.at("cost-calculated") {
                Some("true") => 0.0,
                _ => e.num("cost-manual-value").unwrap_or(0.0),
            },
            notes: e
                .kid("notes")
                .map(|n| bare(&n.words()))
                .unwrap_or_default()
                .into(),
            ..Task::default()
        };
        if let Some(link) = e.at("webLink").filter(|l| !l.is_empty() && *l != "http://") {
            let link = specular_epub::unescape(&unquoted(link));
            fields.add(t!("超链接"), Value::Text(link), &mut task.custom);
        }
        for c in e.all("customproperty") {
            let own = c.at("taskproperty-id").and_then(|id| names.get(id));
            let (Some((name, kind)), Some(v)) = (own, c.at("value").filter(|v| *v != "null"))
            else {
                continue;
            };
            let value = match *kind {
                "date" => when(v).map(Value::Date),
                "int" | "double" => xml::number(v).map(Value::Number),
                _ => None,
            };
            let value = value.unwrap_or_else(|| Value::Text(v.to_owned()));
            fields.add(name, value, &mut task.custom);
        }
        p.tasks.push(task);
    }
    // 写在前一个任务里：谁要等它。
    for (row, (_, e)) in found.iter().enumerate() {
        for d in e.all("depend") {
            let Some(&to) = d.at("id").and_then(|id| ids.get(id)) else {
                continue;
            };
            p.links.push(Link {
                from: row as i32 + 1,
                to,
                kind: match d.at("type") {
                    Some("1") => LinkKind::StartToStart,
                    Some("3") => LinkKind::FinishToFinish,
                    Some("4") => LinkKind::StartToFinish,
                    _ => LinkKind::FinishToStart,
                },
                lag: days(d.num("difference").unwrap_or(0.0)),
            });
        }
    }
    let roles: HashMap<&str, &str> = root
        .all("roles")
        .flat_map(|r| r.all("role"))
        .filter_map(|r| Some((r.at("id")?, r.at("name")?)))
        .collect();
    let mut people: HashMap<&str, i32> = HashMap::new();
    for r in root
        .kid("resources")
        .into_iter()
        .flat_map(|r| r.all("resource"))
    {
        let uid = p.resources.len() as i32 + 1;
        people.insert(r.at("id").unwrap_or(""), uid);
        let role = r.at("function").and_then(|f| roles.get(f)).copied();
        let rate = r.all("rate").find(|r| r.at("name") == Some("standard"));
        let rate = rate.and_then(|r| r.num("value")).unwrap_or(0.0);
        p.resources.push(Resource {
            uid,
            id: uid,
            name: text(r, "name"),
            email: text(r, "contacts"),
            code: text(r, "phone"),
            group: role.unwrap_or("").to_owned(),
            rate,
            rate_unit: (rate > 0.0).then_some(Unit::Days),
            ..Resource::default()
        });
    }
    for a in root
        .kid("allocations")
        .into_iter()
        .flat_map(|a| a.all("allocation"))
    {
        let task = a.at("task-id").and_then(|t| ids.get(t));
        let who = a.at("resource-id").and_then(|r| people.get(r));
        if let (Some(&task), Some(&who)) = (task, who) {
            give(
                &mut p,
                task,
                who,
                a.num("load").unwrap_or(100.0) / 100.0,
                0.0,
            );
        }
    }
    p.names = fields.0;
    p
}

/// `%3A` 这样写的换回来。
fn unquoted(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(c) => {
                out.push(c);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

fn gather<'a>(e: &'a El, level: u16, out: &mut Vec<(u16, &'a El)>) {
    if usize::from(level) > DEEPEST {
        return;
    }
    for t in e.all("task") {
        out.push((level, t));
        gather(t, level + 1, out);
    }
}

// ───────────── Planner ─────────────

fn planner(root: &El) -> Project {
    let mut p = blank();
    let text = |e: &El, k: &str| e.at(k).unwrap_or("").to_owned();
    p.title = text(root, "name");
    p.company = text(root, "company");
    p.author = text(root, "manager");
    p.start = root.at("project-start").and_then(when);
    let mut calendars = Vec::new();
    if let Some(c) = root.kid("calendars") {
        c.find_all("calendar", &mut calendars);
    }
    let main = root.at("calendar");
    let own = calendars
        .iter()
        .find(|c| c.at("id") == main)
        .or(calendars.first());
    if let Some(c) = own {
        // 这一种日子里有几点到几点的，才上班；自带的 0 是上班，1 是休息。
        let kinds: HashMap<&str, bool> = c
            .kid("overridden-day-types")
            .into_iter()
            .flat_map(|o| o.all("overridden-day-type"))
            .filter_map(|o| Some((o.at("id")?, o.kid("interval").is_some())))
            .collect();
        let works = |id: &str| kinds.get(id).copied().unwrap_or(id != "1");
        if let Some(w) = c.kid("default-week") {
            let names = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
            for (own, n) in p.calendar.week.iter_mut().zip(names) {
                *own = w.at(n).map_or(*own, works);
            }
        }
        for d in c.kid("days").into_iter().flat_map(|d| d.all("day")) {
            if let (Some(t), Some(id)) = (d.at("date").and_then(when), d.at("id")) {
                p.calendar.exceptions.push((t.day(), t.day(), works(id)));
            }
        }
    }
    let mut found = Vec::new();
    if let Some(all) = root.kid("tasks") {
        gather(all, 1, &mut found);
    }
    let mut ids: HashMap<&str, i32> = HashMap::new();
    for (row, (level, e)) in found.iter().enumerate() {
        let uid = row as i32 + 1;
        ids.insert(e.at("id").unwrap_or(""), uid);
        let time = |k: &str| e.at(k).and_then(when);
        let hours = |k: &str| e.num(k).unwrap_or(0.0) / 3600.0;
        let milestone = e.at("type") == Some("milestone");
        let limits = e.kid("constraint").and_then(|c| {
            let kind = match c.at("type")? {
                "must-start-on" => Constraint::MustStartOn,
                "start-no-earlier-than" => Constraint::StartNoEarlierThan,
                "finish-no-later-than" => Constraint::FinishNoLaterThan,
                "as-late-as-possible" => Constraint::AsLateAsPossible,
                _ => return None,
            };
            Some((kind, c.at("time").and_then(when)))
        });
        p.tasks.push(Task {
            uid,
            id: uid,
            level: *level,
            name: text(e, "name"),
            summary: e.kid("task").is_some(),
            milestone,
            start: time("work-start").or_else(|| time("start")),
            finish: time("end"),
            duration: Some(days(if milestone {
                0.0
            } else {
                hours("duration") / 8.0
            })),
            percent: e.num("percent-complete").unwrap_or(0.0).clamp(0.0, 100.0) as u8,
            constraint: limits,
            priority: 500,
            work: hours("work"),
            notes: text(e, "note").into_bytes(),
            ..Task::default()
        });
    }
    for (row, (_, e)) in found.iter().enumerate() {
        for d in e
            .kid("predecessors")
            .into_iter()
            .flat_map(|p| p.all("predecessor"))
        {
            if let Some(&from) = d.at("predecessor-id").and_then(|id| ids.get(id)) {
                p.links.push(Link {
                    from,
                    to: row as i32 + 1,
                    kind: joined(d.at("type").unwrap_or("")),
                    lag: days(d.num("lag").unwrap_or(0.0) / 28_800.0),
                });
            }
        }
    }
    let groups: HashMap<&str, &str> = root
        .kid("resource-groups")
        .into_iter()
        .flat_map(|g| g.all("group"))
        .filter_map(|g| Some((g.at("id")?, g.at("name")?)))
        .collect();
    let mut people: HashMap<&str, i32> = HashMap::new();
    for r in root
        .kid("resources")
        .into_iter()
        .flat_map(|r| r.all("resource"))
    {
        let uid = p.resources.len() as i32 + 1;
        people.insert(r.at("id").unwrap_or(""), uid);
        let group = r.at("group").and_then(|g| groups.get(g)).copied();
        let rate = r.num("std-rate").unwrap_or(0.0);
        p.resources.push(Resource {
            uid,
            id: uid,
            kind: match r.at("type") {
                Some("2") => ResourceKind::Material,
                _ => ResourceKind::Work,
            },
            name: text(r, "name"),
            initials: text(r, "short-name"),
            email: text(r, "email"),
            group: group.unwrap_or("").to_owned(),
            rate,
            rate_unit: (rate > 0.0).then_some(Unit::Hours),
            notes: text(r, "note").into_bytes(),
            ..Resource::default()
        });
    }
    for a in root
        .kid("allocations")
        .into_iter()
        .flat_map(|a| a.all("allocation"))
    {
        let task = a.at("task-id").and_then(|t| ids.get(t));
        let who = a.at("resource-id").and_then(|r| people.get(r));
        if let (Some(&task), Some(&who)) = (task, who) {
            give(
                &mut p,
                task,
                who,
                a.num("units").unwrap_or(100.0) / 100.0,
                0.0,
            );
        }
    }
    p
}

#[cfg(test)]
mod tests;
