use super::*;

fn plan(b: &[u8]) -> Project {
    let text = || Some(encoding_rs::WINDOWS_1252.decode(b).0.into_owned());
    read(b, &text).unwrap().unwrap()
}

fn row(t: &Task) -> String {
    let time = |t: Option<Time>| {
        t.map_or("-".to_owned(), |t| {
            let ((_, m, d), (h, n)) = (t.date(), t.clock());
            format!("{m}/{d} {h}:{n:02}")
        })
    };
    let sign = match (t.summary, t.milestone) {
        (true, _) => "+",
        (_, true) => "*",
        _ => "",
    };
    let long = t.duration.map_or(0.0, |d| d.value);
    format!(
        "{}{sign}{}|{} {}|{}..{}|{long}d|{}%",
        ">".repeat(usize::from(t.level)),
        t.code,
        t.wbs,
        t.name,
        time(t.start),
        time(t.finish),
        t.percent
    )
}

fn rows(p: &Project) -> Vec<String> {
    p.tasks.iter().map(row).collect()
}

fn links(p: &Project) -> Vec<(i32, i32, LinkKind, f64)> {
    p.links
        .iter()
        .map(|l| (l.from, l.to, l.kind, l.lag.value))
        .collect()
}

fn own(t: &Task, p: &Project) -> Vec<String> {
    let name = |c: &Custom| {
        let of = p.names.iter().find(|n| (n.0, n.1) == (c.kind, c.index));
        of.unwrap().2.clone()
    };
    t.custom
        .iter()
        .map(|c| format!("{}={:?}", name(c), c.value))
        .collect()
}

#[test]
fn a_primavera_plan() {
    let p = plan(include_bytes!("samples/bridge.xer"));
    assert_eq!(p.title, "Bridge over the Field");
    assert_eq!(
        rows(&p),
        [
            ">+|BRG Bridge over the Field|6/3 8:00..7/5 17:00|25d|50%",
            ">>+|A Piers|6/3 8:00..6/21 17:00|15d|66%",
            ">>>A1000| Dig|6/3 8:00..6/7 17:00|5d|100%",
            ">>>A1010| Lay stones, \"dry\"|6/10 8:00..6/21 17:00|10d|50%",
            ">>+|B Deck|6/24 8:00..7/5 17:00|10d|0%",
            ">>>B1000| Pour the deck|6/24 8:00..6/28 18:00|5d|0%",
            ">>>*B1010| Open|-..7/5 17:00|0d|0%",
        ]
    );
    // 指到没有的作业的那条不算。
    use LinkKind::{FinishToFinish, FinishToStart};
    assert_eq!(
        links(&p),
        [
            (3, 4, FinishToStart, 0.0),
            (4, 6, FinishToStart, 2.0),
            (6, 7, FinishToFinish, 0.0)
        ]
    );
    let stones = &p.tasks[3];
    assert_eq!(
        own(stones, &p),
        ["Crew=Text(\"N North\")", "Drawing=Text(\"D-17\")"]
    );
    assert_eq!(own(&p.tasks[5], &p), ["Height=Number(4.25)"]);
    assert_eq!(stones.notes, b"Mind the gap.\n\n\nTwice & more");
    assert_eq!((stones.cost, stones.work), (2510.0, 80.0));
    let last = p.tasks[6].constraint.unwrap();
    assert_eq!(
        last,
        (Constraint::FinishNoLaterThan, when("2024-07-05 17:00"))
    );
    // 六月七日放假，八日那个星期六上半天班。
    let day = |s| p.calendar.works(when(s).unwrap().day());
    assert_eq!(
        [
            "2024-06-06",
            "2024-06-07",
            "2024-06-08",
            "2024-06-09",
            "2024-06-10"
        ]
        .map(day),
        [true, false, true, false, true]
    );
    assert_eq!((p.currency.symbol.as_str(), p.currency.after), ("$", false));
    let mason = &p.resources[0];
    assert_eq!((mason.rate, mason.max_units, mason.work), (30.0, 2.0, 80.0));
    assert_eq!(p.resources[1].kind, ResourceKind::Material);
    assert_eq!(p.assignments.len(), 2);
    assert!(!p.missing.end);
    let half = include_bytes!("samples/bridge.xer");
    assert!(plan(&half[..half.len() - 200]).missing.end);
}

#[test]
fn a_primavera_plan_in_xml() {
    let p = plan(include_bytes!("samples/bridge.xml"));
    assert_eq!(
        rows(&p),
        [
            ">+|BRG Bridge|6/3 8:00..6/20 17:00|11d|25%",
            ">>+|A Piers|6/3 8:00..6/6 17:00|4d|25%",
            ">>>A1000| Dig|6/3 8:00..6/6 17:00|4d|25%",
            ">>+|B Deck|6/20 17:00..6/20 17:00|1d|0%",
            ">>>*B1000| Open|-..6/20 17:00|0d|0%",
        ]
    );
    assert_eq!(links(&p), [(3, 5, LinkKind::FinishToStart, 1.0)]);
    assert_eq!(own(&p.tasks[2], &p), ["Crew=Text(\"N North\")"]);
    assert_eq!(p.tasks[2].notes, b"Mind the gap");
    assert_eq!((p.tasks[2].cost, p.resources[0].work), (960.0, 32.0));
}

#[test]
fn a_gantt_project() {
    let p = plan(include_bytes!("samples/bridge.gan"));
    assert_eq!(
        (p.title.as_str(), p.company.as_str()),
        ("Bridge", "Field & Co")
    );
    assert_eq!(
        rows(&p),
        [
            ">+| Piers|6/3 0:00..6/15 0:00|9d|50%",
            ">>| Dig|6/3 0:00..6/8 0:00|5d|100%",
            // 十二日放假。
            ">>| Lay stones|6/11 0:00..6/15 0:00|3d|20%",
            ">*| Open|6/17 0:00..6/17 0:00|0d|0%",
        ]
    );
    assert_eq!(p.tasks[2].finish_text, "2024-06-14");
    assert_eq!(
        links(&p),
        [
            (2, 3, LinkKind::FinishToStart, 1.0),
            (3, 4, LinkKind::FinishToFinish, 0.0)
        ]
    );
    assert!(own(&p.tasks[1], &p)[0].ends_with("=Text(\"https://example.org/dig\")"));
    let day = when("2024-06-14").unwrap();
    assert_eq!(
        own(&p.tasks[2], &p),
        [
            "Drawing=Text(\"D-17\")".to_owned(),
            format!("Checked=Date({day:?})")
        ]
    );
    assert_eq!((p.tasks[2].cost, p.tasks[2].priority), (250.0, 700));
    let r = &p.resources[0];
    assert_eq!(
        (r.group.as_str(), r.rate, p.assignments[0].units),
        ("Builder", 240.0, 0.5)
    );
}

#[test]
fn a_planner_plan() {
    let p = plan(include_bytes!("samples/bridge.planner"));
    assert_eq!(
        rows(&p),
        [
            ">+| Piers|6/3 8:00..6/7 17:00|5d|0%",
            ">>| Dig|6/3 8:00..6/5 17:00|3d|40%",
            ">>| Lay stones|6/6 8:00..6/7 17:00|2d|0%",
            ">*| Open|6/7 17:00..6/7 17:00|0d|0%",
        ]
    );
    assert_eq!(links(&p), [(2, 3, LinkKind::FinishToStart, 1.0)]);
    assert!(p.calendar.works(when("20240608").unwrap().day()));
    assert_eq!(
        (p.resources[0].group.as_str(), p.resources[0].rate),
        ("Builders", 30.0)
    );
}

/// ProjectLibre：前面是 Java 的数据，后面是 Project 的 XML。
#[test]
fn a_project_libre_plan() {
    let mut b = vec![0xac, 0xed, 0, 5, 1, 2, 3];
    b.extend(LIBRE);
    b.extend(
        "<?xml version=\"1.0\"?><Project xmlns=\"http://schemas.microsoft.com/project\"><Tasks>\
         <Task><UID>1</UID><ID>1</ID><Name>Dig</Name><OutlineLevel>1</OutlineLevel></Task>\
         </Tasks></Project>"
            .bytes(),
    );
    assert_eq!(plan(&b).tasks[0].name, "Dig");
}

/// 断开的、改坏的，不出错也不停住。
#[test]
fn broken_plans_are_harmless() {
    for b in [
        &include_bytes!("samples/bridge.xer")[..],
        include_bytes!("samples/bridge.gan"),
        include_bytes!("samples/bridge.planner"),
        include_bytes!("samples/bridge.xml"),
    ] {
        for i in (0..b.len()).step_by(97) {
            let text = |b: &[u8]| Some(String::from_utf8_lossy(b).into_owned());
            let _ = read(&b[..i], &|| text(&b[..i]));
            let mut other = b.to_vec();
            other[i] = b'(';
            let _ = read(&other, &|| text(&other));
        }
    }
}
