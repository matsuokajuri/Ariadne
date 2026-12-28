//! Real files, which can't be kept here: `SPECULAR_PROJECT_SAMPLES` is the folder they are in.

use specular_project::{Constraint, Error, Kind, LinkKind, Project, Time, Unit, Value, Version};

fn sample(name: &str) -> Option<Vec<u8>> {
    let folder = std::env::var_os("SPECULAR_PROJECT_SAMPLES")?;
    Some(std::fs::read(std::path::Path::new(&folder).join(name)).expect(name))
}

fn when(t: Option<Time>) -> String {
    t.map_or_else(String::new, |t| {
        let ((y, m, d), (h, n)) = (t.date(), t.clock());
        format!("{y}-{m:02}-{d:02} {h:02}:{n:02}")
    })
}

fn row(p: &Project, id: i32) -> (u16, &str, String, String, f64) {
    let t = p.tasks.iter().find(|t| t.id == id).unwrap();
    let days = t.duration.unwrap().value;
    (t.level, &t.name, when(t.start), when(t.finish), days)
}

#[test]
fn project_2010() {
    let Some(b) = sample("02_auto_basic.mpp") else {
        return;
    };
    let p = specular_project::open(&b).unwrap();
    assert_eq!(p.version, Version::V14);
    assert_eq!(p.tasks.len(), 19);
    // The names say how long the tasks are; one is stretched over a day off.
    for t in p.tasks.iter().filter(|t| !t.summary) {
        let told = t.name.rsplit("— ").next().unwrap();
        let days = told.strip_suffix('d').map_or(0.0, |n| n.parse().unwrap());
        let d = t.duration.unwrap();
        assert_eq!(
            (d.value, d.unit, d.elapsed),
            (days, Unit::Days, false),
            "{}",
            t.name
        );
        assert_eq!(t.milestone, days == 0.0, "{}", t.name);
        let (from, to) = (t.start.unwrap().day(), t.finish.unwrap().day());
        let worked = (from..=to).filter(|&d| p.calendar.works(d)).count();
        assert!(t.milestone || worked as f64 == days, "{}: {worked}", t.name);
    }
    let first = "2026-09-01 08:00".to_owned();
    let row2 = (1, "2. Analysis", first, "2026-09-07 17:00".to_owned(), 5.0);
    assert_eq!(row(&p, 3), row2);
    let summaries = p.tasks.iter().filter(|t| t.summary).map(|t| t.id);
    assert_eq!(summaries.collect::<Vec<_>>(), [1, 3, 6, 12, 16]);
    assert_eq!(p.links.len(), 15);
    let start = p
        .links
        .iter()
        .find(|l| l.kind == LinkKind::StartToStart)
        .unwrap();
    assert_eq!((start.from, start.to, start.lag.value), (10, 12, 1.0));
    let early = p.links.iter().find(|l| l.lag.value < 0.0).unwrap();
    assert_eq!((early.from, early.to, early.lag.value), (14, 15, -1.0));
    // Company Holiday.
    assert_eq!(p.calendar.exceptions, [(15_598, 15_598, false)]);
    assert_eq!(p.missing, specular_project::Missing::default());
    assert!(p.resources.is_empty() && p.assignments.is_empty());
}

#[test]
fn project_2007() {
    let Some(b) = sample("mpp12relations.mpp") else {
        return;
    };
    let p = specular_project::open(&b).unwrap();
    assert_eq!(
        (p.version, p.tasks.len(), p.links.len()),
        (Version::V12, 5, 4)
    );
    let kinds: Vec<_> = p.links.iter().map(|l| (l.from, l.to, l.kind)).collect();
    let want = [
        (1, 2, LinkKind::FinishToStart),
        (2, 3, LinkKind::StartToStart),
        (3, 4, LinkKind::FinishToFinish),
        (4, 5, LinkKind::StartToFinish),
    ];
    assert_eq!(kinds, want);
    assert_eq!(p.links[1].lag.value, 1.0);
    assert_eq!(p.missing, specular_project::Missing::default());
}

#[test]
fn project_2000() {
    let Some(b) = sample("mpp9task.mpp") else {
        return;
    };
    let p = specular_project::open(&b).unwrap();
    assert_eq!(p.version, Version::V9);
    assert_eq!(p.title, "MPP12 Test");
    let t = &p.tasks[0];
    assert_eq!(
        (t.name.as_str(), t.percent, t.priority),
        ("Task #1", 45, 600)
    );
    assert_eq!(
        (t.duration.unwrap().value, t.duration.unwrap().unit),
        (1.0, Unit::Weeks)
    );
    assert_eq!(when(t.start), "2006-08-23 08:00");
    assert_eq!(t.work, 40.0);
    let text = |i| {
        let mut all = t.custom.iter();
        all.find(|c| (c.kind, c.index) == (Kind::Text, i))
            .map(|c| c.value.clone())
    };
    for i in 1..=10 {
        assert_eq!(text(i), Some(Value::Text(i.to_string())));
    }
    assert_eq!(p.resources.len(), 1);
    let r = &p.resources[0];
    assert_eq!(
        (r.name.as_str(), r.initials.as_str()),
        ("Wade Golden", "WG")
    );
    assert_eq!(
        (r.group.as_str(), r.rate, r.max_units),
        ("Group1", 100.0, 1.0)
    );
    assert_eq!(p.assignments.len(), 1);
    let a = p.assignments[0];
    assert_eq!((a.task, a.resource, a.units), (1, 1, 1.0));
}

#[test]
fn project_98() {
    let Some(b) = sample("mpp8recurring.mpp") else {
        return;
    };
    let p = specular_project::open(&b).unwrap();
    // Twelve more are in the file, but were deleted.
    let ids: Vec<i32> = p.tasks.iter().map(|t| t.id).collect();
    assert_eq!((p.version, ids), (Version::V8, (1..=27).collect()));
    let t = &p.tasks[0];
    assert_eq!(
        (t.name.as_str(), t.level, t.summary),
        ("Daily Every Day", 1, true)
    );
    let t = &p.tasks[1];
    assert_eq!((t.name.as_str(), t.level), ("Daily Every Day 1", 2));
    assert_eq!(when(t.finish), "2008-06-16 09:00");
    assert_eq!(t.duration.unwrap().unit, Unit::Hours);
    assert!(p.tasks.iter().all(|t| !t.name.is_empty()));
    let last = p.tasks[1].constraint.map(|c| (c.0, when(c.1)));
    assert_eq!(
        last,
        Some((Constraint::StartNoEarlierThan, "2008-06-15 08:00".into()))
    );
}

/// Damaged in any way, a file is read as far as it goes or refused.
#[test]
fn damage() {
    let mut seed = 7_u64;
    let mut dice = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    for name in [
        "02_auto_basic.mpp",
        "mpp12relations.mpp",
        "mpp9task.mpp",
        "mpp8recurring.mpp",
    ] {
        let Some(b) = sample(name) else {
            return;
        };
        for i in 0..400 {
            let mut bad = b.clone();
            if i % 4 == 0 {
                bad.truncate(dice() % b.len());
            } else {
                for _ in 0..1 + dice() % 40 {
                    let at = dice() % bad.len();
                    bad[at] = dice() as u8;
                }
            }
            let _ = specular_project::open(&bad);
        }
    }
    assert!(matches!(
        specular_project::open(b"MPX,Microsoft"),
        Err(Error::NotProject)
    ));
}
