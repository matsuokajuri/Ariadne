//! Plans written for other programs: XML and MPX.

use specular_project::{Constraint, Error, Kind, LinkKind, Project, ResourceKind, Time, Unit};
use specular_project::{Value, date, read_mpx, read_xml, sniff_xml};

fn when(t: Option<Time>) -> String {
    let Some(t) = t else { return "-".into() };
    let ((y, m, d), (h, n)) = (t.date(), t.clock());
    format!("{y}-{m:02}-{d:02} {h:02}:{n:02}")
}

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Project xmlns="http://schemas.microsoft.com/project"><SaveVersion>14</SaveVersion>
<Name>house.xml</Name><Title>House &amp; garden</Title><Author>Ann</Author>
<StartDate>2026-09-14T08:00:00</StartDate><FinishDate>2026-10-02T17:00:00</FinishDate>
<CurrencyDigits>2</CurrencyDigits><CurrencySymbol>€</CurrencySymbol>
<CurrencySymbolPosition>3</CurrencySymbolPosition><CalendarUID>1</CalendarUID>
<MinutesPerDay>420</MinutesPerDay><MinutesPerWeek>2100</MinutesPerWeek><DaysPerMonth>20</DaysPerMonth>
<DurationFormat>7</DurationFormat>
<ExtendedAttributes><ExtendedAttribute><FieldID>188743731</FieldID><FieldName>Text1</FieldName>
<Alias>Room</Alias></ExtendedAttribute></ExtendedAttributes>
<Calendars><Calendar><UID>1</UID><Name>Standard</Name><IsBaseCalendar>1</IsBaseCalendar>
<BaseCalendarUID>-1</BaseCalendarUID><WeekDays>
<WeekDay><DayType>1</DayType><DayWorking>0</DayWorking></WeekDay>
<WeekDay><DayType>6</DayType><DayWorking>0</DayWorking></WeekDay>
<WeekDay><DayType>7</DayType><DayWorking>1</DayWorking></WeekDay>
<WeekDay><DayType>0</DayType><DayWorking>0</DayWorking><TimePeriod><FromDate>2026-09-22T00:00:00</FromDate>
<ToDate>2026-09-23T23:59:00</ToDate></TimePeriod></WeekDay></WeekDays>
<Exceptions><Exception><TimePeriod><FromDate>2026-09-22T00:00:00</FromDate>
<ToDate>2026-09-23T23:59:00</ToDate></TimePeriod><Type>1</Type><DayWorking>0</DayWorking></Exception>
<Exception><TimePeriod><FromDate>2026-01-01T00:00:00</FromDate><ToDate>2028-12-31T23:59:00</ToDate>
</TimePeriod><Type>3</Type><Month>10</Month><MonthPosition>3</MonthPosition><MonthItem>7</MonthItem>
<DayWorking>0</DayWorking></Exception></Exceptions>
<WorkWeeks><WorkWeek><TimePeriod><FromDate>2026-10-05T00:00:00</FromDate><ToDate>2026-10-18T23:59:00</ToDate>
</TimePeriod><WeekDays><WeekDay><DayType>6</DayType><DayWorking>1</DayWorking></WeekDay></WeekDays></WorkWeek>
</WorkWeeks></Calendar></Calendars>
<Tasks><Task><UID>0</UID><ID>0</ID><Name>House</Name><OutlineLevel>0</OutlineLevel></Task>
<Task><UID>7</UID><ID>1</ID><Name>Build</Name><WBS>1</WBS><OutlineLevel>1</OutlineLevel>
<Start>2026-09-14T08:00:00</Start><Finish>2026-09-18T17:00:00</Finish><Duration>PT35H0M0S</Duration>
<DurationFormat>39</DurationFormat><PercentComplete>40</PercentComplete></Task>
<Task><UID>3</UID><ID>2</ID><Name>Walls</Name><OutlineLevel>2</OutlineLevel><Priority>700</Priority>
<Start>2026-09-14T08:00:00</Start><Finish>2026-09-15T17:00:00</Finish><Duration>PT14H0M0S</Duration>
<DurationFormat>7</DurationFormat><Work>PT28H30M0S</Work><Cost>123456</Cost><ConstraintType>4</ConstraintType>
<ConstraintDate>2026-09-14T08:00:00</ConstraintDate><Notes>First
second</Notes>
<ExtendedAttribute><FieldID>188743731</FieldID><Value>Kitchen</Value></ExtendedAttribute>
<ExtendedAttribute><FieldID>188743783</FieldID><Value>PT7H0M0S</Value><DurationFormat>5</DurationFormat></ExtendedAttribute>
<Baseline><Number>1</Number><Start>2020-01-01T08:00:00</Start></Baseline>
<Baseline><Number>0</Number><Start>2026-09-13T08:00:00</Start><Finish>2026-09-14T17:00:00</Finish></Baseline>
<TimephasedData><Type>1</Type><Value>PT8H0M0S</Value></TimephasedData></Task>
<Task><UID>9</UID><ID>3</ID><IsNull>1</IsNull></Task>
<Task><UID>4</UID><ID>4</ID><Name>Roof</Name><OutlineLevel>1</OutlineLevel><Active>0</Active>
<Manual>1</Manual><Start>2026-09-21T08:00:00</Start><ManualStart>2026-09-24T08:00:00</ManualStart>
<StartText>soon</StartText><Duration>PT0H0M0S</Duration><Milestone>1</Milestone>
<PredecessorLink><PredecessorUID>3</PredecessorUID><Type>3</Type><LinkLag>8400</LinkLag><LagFormat>7</LagFormat></PredecessorLink>
<PredecessorLink><PredecessorUID>99</PredecessorUID></PredecessorLink></Task></Tasks>
<Resources><Resource><UID>0</UID><ID>0</ID><Type>1</Type></Resource>
<Resource><UID>1</UID><ID>1</ID><Name>Bob</Name><Type>1</Type><MaxUnits>0.5</MaxUnits><Work>PT28H30M0S</Work>
<StandardRate>20</StandardRate><StandardRateFormat>3</StandardRateFormat></Resource>
<Resource><UID>2</UID><ID>2</ID><Name>Bricks</Name><Type>0</Type><MaterialLabel>t</MaterialLabel>
<StandardRate>9.5</StandardRate><StandardRateFormat>8</StandardRateFormat></Resource></Resources>
<Assignments><Assignment><UID>1</UID><TaskUID>3</TaskUID><ResourceUID>1</ResourceUID><Units>0.5</Units>
<Work>PT28H30M0S</Work></Assignment><Assignment><UID>2</UID><TaskUID>3</TaskUID><ResourceUID>-65535</ResourceUID></Assignment>
</Assignments></Project>"#;

#[test]
fn xml() {
    assert!(sniff_xml(XML));
    assert!(!sniff_xml(
        "<Project xmlns=\"http://schemas.microsoft.com/developer/msbuild/2003\">"
    ));
    assert!(matches!(read_xml("<a/>"), Err(Error::NotProject)));
    let p = read_xml(XML).unwrap();
    assert_eq!(p.missing, Default::default());
    assert_eq!(
        (p.title.as_str(), p.author.as_str()),
        ("House & garden", "Ann")
    );
    let c = &p.currency;
    assert_eq!((c.symbol.as_str(), c.after, c.space), ("€", true, true));
    let ids: Vec<_> = p
        .tasks
        .iter()
        .map(|t| (t.id, t.uid, t.summary, t.blank))
        .collect();
    let want = [
        (1, 7, true, false),
        (2, 3, false, false),
        (3, 9, false, true),
        (4, 4, false, false),
    ];
    assert_eq!(ids, want);
    // Seven hours a day.
    let d = p.tasks[0].duration.unwrap();
    assert_eq!((d.value, d.unit, d.estimated), (5.0, Unit::Days, true));
    let t = &p.tasks[1];
    assert_eq!((t.work, t.cost, t.priority), (28.5, 1234.56, 700));
    assert_eq!(t.notes, b"First\nsecond");
    assert_eq!(when(t.baseline_finish), "2026-09-14 17:00");
    let (limit, at) = t.constraint.unwrap();
    assert_eq!(
        (limit, when(at)),
        (Constraint::StartNoEarlierThan, "2026-09-14 08:00".into())
    );
    assert_eq!(p.names, [(Kind::Text, 1, "Room".into())]);
    assert_eq!(t.custom[0].value, Value::Text("Kitchen".into()));
    let Value::Duration(d) = t.custom[1].value else {
        panic!("{:?}", t.custom)
    };
    assert_eq!(
        (t.custom[1].kind, d.value, d.unit),
        (Kind::Duration, 7.0, Unit::Hours)
    );
    let t = &p.tasks[3];
    assert!(t.inactive && t.manual && t.milestone);
    assert_eq!(
        (when(t.start), t.start_text.as_str()),
        ("2026-09-24 08:00".into(), "soon")
    );
    assert_eq!(p.links.len(), 1);
    let l = p.links[0];
    assert_eq!(
        (l.from, l.to, l.kind, l.lag.value),
        (3, 4, LinkKind::StartToStart, 2.0)
    );
    // The rate is kept per hour, and shown per day.
    let r = &p.resources[0];
    assert_eq!(
        (r.name.as_str(), r.rate, r.rate_unit),
        ("Bob", 140.0, Some(Unit::Days))
    );
    assert_eq!((r.max_units, r.work), (0.5, 28.5));
    let r = &p.resources[1];
    assert_eq!(
        (r.kind, r.rate, r.rate_unit),
        (ResourceKind::Material, 9.5, None)
    );
    assert_eq!(p.assignments.len(), 1);
    days(&p);
}

fn days(p: &Project) {
    let works = |y, m, d| {
        let day = (0..40_000).find(|&n| date(n) == (y, m, d)).unwrap();
        p.calendar.works(day)
    };
    // Saturday, Friday, the exception, the fourth Thursday of November.
    assert!(works(2026, 9, 19) && !works(2026, 9, 18));
    assert!(!works(2026, 9, 22) && !works(2026, 9, 23) && works(2026, 9, 24));
    assert!(!works(2026, 11, 26) && !works(2027, 11, 25) && works(2027, 11, 18));
    // Two weeks with work on Fridays.
    assert!(works(2026, 10, 9) && works(2026, 10, 16) && !works(2026, 10, 23));
}

#[test]
fn xml_cut_off_anywhere() {
    let end = XML.find("<Resources>").unwrap();
    let p = read_xml(&XML[..end]).unwrap();
    assert!(p.missing.end);
    assert_eq!(p.tasks.len(), 4);
    for cut in (120..XML.len())
        .step_by(37)
        .filter(|&i| XML.is_char_boundary(i))
    {
        if let Ok(p) = read_xml(&XML[..cut]) {
            assert!(p.missing.end || cut + 1 >= XML.len(), "{cut}");
        }
    }
}

const MPX: &str = "MPX;Microsoft Project for Windows;4.0;ANSI\r\n\
10;DM;2;2;.;,\r\n\
11;2;0;1;8,00;40,00;20,00/h;30,00/h;1;0\r\n\
12;1;1;480;.;:;AM;PM;20;0\r\n\
20;Standard;0;1;1;1;1;1;0\r\n\
25;2;08:00;12:00;13:00;17:00;;\r\n\
26;01.05.1998;01.05.1998;0\r\n\
30;Haus;Firma;;Standard;27.04.1998 08:00;08.05.1998 17:00;0\r\n\
40;Name;ID;Unique ID;Standard Rate;Max Units\r\n\
41;1;40;49;42;41\r\n\
50;Anna;1;5;160,00/d;1,00\r\n\
51;Meisterin\r\n\
55;Standard;2;2;2;2;2;2;2\r\n\
26;02.05.1998;;1\r\n\
60;ID;Name;Outline Level;Duration;Start;Finish;Predecessors;% Complete\r\n\
61;90;1;3;40;50;51;70;44;98;4;91;68;95\r\n\
70;1;Bau;1;10d;27.04.1998 08:00;08.05.1998 17:00;;25%;11;;;;\r\n\
70;2;\"Mauern; \"\"Süd\"\"\";2;2,5d;27.04.1998 08:00;29.04.1998 12:00;;100%;12;Keller;Must Start On;27.04.1998 08:00;High\r\n\
71;\"Zeile 1\u{7F}Zeile 2\"\r\n\
75;1;0,50;20h;;;;;;;;;;5\r\n\
70;3;Dach;2;0d;08.05.1998 17:00;08.05.1998 17:00;\"2FS+1d;1SS\";0%;13;;;;\r\n\
70;4;;1;;;;;;14;;;;\r\n";

#[test]
fn mpx() {
    assert!(matches!(read_mpx("MPXABC"), Err(Error::NotProject)));
    let p = read_mpx(MPX).unwrap();
    assert_eq!(p.missing, Default::default());
    assert_eq!((p.title.as_str(), p.company.as_str()), ("Haus", "Firma"));
    assert_eq!((p.currency.after, p.currency.space), (true, true));
    assert_eq!(when(p.start), "1998-04-27 08:00");
    let names: Vec<_> = p
        .tasks
        .iter()
        .map(|t| (t.uid, t.name.as_str(), t.summary, t.blank))
        .collect();
    assert_eq!(
        names,
        [
            (11, "Bau", true, false),
            (12, "Mauern; \"Süd\"", false, false),
            (13, "Dach", false, false),
            (14, "", false, true)
        ]
    );
    let t = &p.tasks[1];
    assert_eq!(
        (t.duration.unwrap().value, t.percent, t.priority),
        (2.5, 100, 600)
    );
    assert_eq!(
        (when(t.finish), t.notes.as_slice()),
        ("1998-04-29 12:00".into(), &b"Zeile 1\nZeile 2"[..])
    );
    let limit = t.constraint.map(|c| (c.0, when(c.1)));
    assert_eq!(
        limit,
        Some((Constraint::MustStartOn, "1998-04-27 08:00".into()))
    );
    assert_eq!(t.custom[0].value, Value::Text("Keller".into()));
    assert!(p.tasks[2].milestone);
    let links: Vec<_> = p
        .links
        .iter()
        .map(|l| (l.from, l.to, l.kind, l.lag.value))
        .collect();
    assert_eq!(
        links,
        [
            (12, 13, LinkKind::FinishToStart, 1.0),
            (11, 13, LinkKind::StartToStart, 0.0)
        ]
    );
    let r = &p.resources[0];
    assert_eq!(
        (r.uid, r.rate, r.rate_unit, r.max_units),
        (5, 160.0, Some(Unit::Days), 1.0)
    );
    assert_eq!(r.notes, b"Meisterin");
    let a = p.assignments[0];
    assert_eq!((a.task, a.resource, a.units, a.work), (12, 5, 0.5, 20.0));
    // The first of May; what is the resource's own is not the plan's.
    let day = (0..40_000).find(|&n| date(n) == (1998, 5, 1)).unwrap();
    assert!(!p.calendar.works(day) && !p.calendar.works(day + 1) && p.calendar.works(day + 3));
    for cut in 0..MPX.len() {
        if MPX.is_char_boundary(cut) {
            let _ = read_mpx(&MPX[..cut]);
        }
    }
}
