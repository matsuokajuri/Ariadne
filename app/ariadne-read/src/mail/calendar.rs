//! 日历（.ics、.vcs）和名片（.vcf）：一行一项，`名字;参数=值:内容`。

use super::words::{self, base64, decode, quoted};
use super::{Card, Event, Field};

/// 一份里最多多少条。
const MOST: usize = 20_000;

struct Line {
    name: String,
    params: Vec<(String, String)>,
    /// 还没解开转义的内容。
    value: String,
}

impl Line {
    fn get(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|p| p.0 == name)
            .map(|p| p.1.as_str())
    }

    fn text(&self) -> String {
        plain(&self.value).trim().to_owned()
    }

    /// 用分号隔开的几项。
    fn parts(&self) -> Vec<String> {
        let mut out = vec![String::new()];
        let mut chars = self.value.chars().peekable();
        while let Some(c) = chars.next() {
            let last = out.last_mut().unwrap();
            match c {
                '\\' => {
                    last.push(c);
                    last.extend(chars.next());
                }
                ';' => out.push(String::new()),
                c => last.push(c),
            }
        }
        out.iter().map(|p| plain(p).trim().to_owned()).collect()
    }
}

fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

fn lines(text: &str) -> Vec<Line> {
    let text = words::even(text);
    let mut whole: Vec<String> = Vec::new();
    for l in text.split('\n') {
        // 太长的折成几行：后面的行以空白开头；老名片用行末的等号。
        let soft = whole.last().is_some_and(|w| {
            w.ends_with('=') && w.to_ascii_uppercase().contains("QUOTED-PRINTABLE")
        });
        match whole.last_mut() {
            Some(w) if soft => {
                w.pop();
                w.push_str(l);
            }
            Some(w) if l.starts_with([' ', '\t']) => w.push_str(&l[1..]),
            _ if l.trim().is_empty() => {}
            _ => whole.push(l.to_owned()),
        }
    }
    whole.iter().filter_map(|l| line(l)).collect()
}

fn line(l: &str) -> Option<Line> {
    let mut inside = false;
    let end = l.char_indices().find(|(_, c)| {
        inside ^= *c == '"';
        *c == ':' && !inside
    })?;
    let (head, value) = (&l[..end.0], &l[end.0 + 1..]);
    let mut pieces = Vec::new();
    let (mut from, mut inside) = (0, false);
    for (i, c) in head.char_indices() {
        inside ^= c == '"';
        if c == ';' && !inside {
            pieces.push(&head[from..i]);
            from = i + 1;
        }
    }
    pieces.push(&head[from..]);
    // 有的软件在名字前面加组名：`item1.TEL`。
    let name = pieces[0].rsplit('.').next()?.trim().to_ascii_uppercase();
    let params: Vec<(String, String)> = pieces[1..]
        .iter()
        .map(|p| {
            let (n, v) = p.split_once('=').unwrap_or(("TYPE", p));
            (
                n.trim().to_ascii_uppercase(),
                v.trim().trim_matches('"').to_owned(),
            )
        })
        .collect();
    let find = |n: &str| params.iter().find(|p| p.0 == n).map(|p| p.1.as_str());
    let coded = params
        .iter()
        .any(|p| p.1.eq_ignore_ascii_case("quoted-printable"));
    let value = if coded {
        let label = find("CHARSET").unwrap_or("utf-8");
        // 老格式里分号、逗号不转义，反斜杠也没有别的意思。
        decode(&quoted(value.as_bytes(), false), Some(label)).replace('\n', "\\n")
    } else {
        value.to_owned()
    };
    Some(Line {
        name,
        params,
        value,
    })
}

/// `20230405T102000Z`，写成 `2023-04-05T10:20`；世界时间换成这里的，别处的时间注明是哪儿的。
fn when(l: &Line) -> Option<String> {
    let v = l.value.trim();
    let digits = |r: std::ops::Range<usize>| {
        let d = v.get(r)?;
        d.bytes().all(|c| c.is_ascii_digit()).then_some(d)
    };
    // 也有写成 `2023-04-05` 的。
    if let (Some(y), Some("-"), Some(m), Some(d)) =
        (digits(0..4), v.get(4..5), digits(5..7), digits(8..10))
    {
        return Some(format!("{y}-{m}-{d}"));
    }
    let day = format!("{}-{}-{}", digits(0..4)?, digits(4..6)?, digits(6..8)?);
    let (Some("T"), Some(h), Some(m)) = (v.get(8..9), digits(9..11), digits(11..13)) else {
        return Some(day);
    };
    let at = format!("{day}T{h}:{m}");
    if v.ends_with('Z') {
        return Some(crate::office::review::local(&at));
    }
    Some(match l.get("TZID") {
        Some(z) => format!(
            "{at} ({})",
            z.rsplit("/").next().unwrap_or(z).replace('_', " ")
        ),
        None => at,
    })
}

/// 多久：`PT1H30M`，换成秒。
fn span(v: &str) -> Option<i64> {
    let (mut all, mut n) = (0, 0);
    let v = v.trim().trim_start_matches('+');
    for c in v.strip_prefix('P')?.chars() {
        let k = match c {
            '0'..='9' => {
                n = (n * 10 + i64::from(c.to_digit(10)?)).min(1 << 32);
                continue;
            }
            'T' => continue,
            'W' => 604_800,
            'D' => 86_400,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        all += n * k;
        n = 0;
    }
    Some(all)
}

/// `2023-04-05T10:20` 以后多少秒。
fn after(start: &str, seconds: i64) -> Option<String> {
    let n = |r: std::ops::Range<usize>| start.get(r)?.parse::<i64>().ok();
    let days = crate::office::days(n(0..4)?, n(5..7)? as u32, n(8..10)? as u32);
    let whole = start.len() < 16;
    let clock = if whole {
        0
    } else {
        n(11..13)? * 3600 + n(14..16)? * 60
    };
    let t = super::stamp(days * 86400 + clock + seconds);
    let zone = start.get(16..).unwrap_or("");
    Some(if whole { t[..10].to_owned() } else { t + zone })
}

/// 谁：名字，没有名字的用地址。
fn who(l: &Line) -> String {
    let at = l.value.trim();
    let mail = at.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:"));
    let mail = mail.map_or(at, |_| &at[7..]);
    match l.get("CN").filter(|n| !n.is_empty() && *n != mail) {
        Some(n) if mail.contains('@') => format!("{n} <{mail}>"),
        Some(n) => n.to_owned(),
        None => mail.to_owned(),
    }
}

/// 日历叫什么。
pub fn title(text: &str) -> Option<String> {
    let all = lines(text);
    let l = all.iter().find(|l| l.name == "X-WR-CALNAME")?;
    Some(l.text()).filter(|t| !t.is_empty())
}

/// 日历里的事项，按时间先后。
pub fn events(text: &str) -> Vec<Event> {
    let mut out: Vec<Event> = Vec::new();
    // 现在在哪一层里面：事项里面还有提醒，也有自己的说明。
    let mut inside: Vec<String> = Vec::new();
    let mut now: Option<Event> = None;
    let mut long = None;
    let mut cancelled = false;
    for l in lines(text) {
        match l.name.as_str() {
            "BEGIN" => {
                let kind = l.value.trim().to_ascii_uppercase();
                if now.is_none() && matches!(kind.as_str(), "VEVENT" | "VTODO" | "VJOURNAL") {
                    now = Some(Event {
                        cancelled,
                        ..Event::default()
                    });
                    long = None;
                    inside.clear();
                } else {
                    inside.push(kind);
                }
                continue;
            }
            "END" => {
                if inside.pop().is_none()
                    && let Some(mut e) = now.take()
                {
                    if let (Some(s), None, Some(d)) = (&e.start, &e.end, long) {
                        e.end = after(s, d);
                    }
                    // 整天的，写的是结束后的那一天。
                    if e.whole_day
                        && let Some(end) = &e.end
                    {
                        e.end = after(end, -86400).filter(|d| Some(d) != e.start.as_ref());
                    }
                    out.push(e);
                    if out.len() >= MOST {
                        break;
                    }
                }
                continue;
            }
            "METHOD" if now.is_none() => cancelled = l.value.trim().eq_ignore_ascii_case("CANCEL"),
            _ => {}
        }
        let Some(e) = now.as_mut().filter(|_| inside.is_empty()) else {
            continue;
        };
        match l.name.as_str() {
            "SUMMARY" => e.title = l.text(),
            "DTSTART" => {
                e.start = when(&l);
                e.whole_day = e.start.as_ref().is_some_and(|s| s.len() == 10);
            }
            "DTEND" => e.end = when(&l),
            "DUE" => e.due = when(&l),
            "DURATION" => long = span(&l.value),
            "LOCATION" => e.place = l.text(),
            "DESCRIPTION" => e.note = l.text(),
            "URL" => e.address = l.value.trim().to_owned(),
            "ORGANIZER" => e.host = who(&l),
            "ATTENDEE" => e.people.push(who(&l)),
            "RRULE" => e.repeat = rule(&l.value),
            "STATUS" => e.cancelled |= l.value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }
    out.sort_by(|a, b| {
        let key = |e: &Event| e.start.clone().or_else(|| e.due.clone());
        key(a).cmp(&key(b))
    });
    out
}

/// 多久重复一次，写成一句话。
fn rule(v: &str) -> String {
    let get = |name: &str| {
        v.split(';').find_map(|p| {
            let (n, v) = p.split_once('=')?;
            n.trim().eq_ignore_ascii_case(name).then(|| v.trim())
        })
    };
    let n = get("INTERVAL")
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(1)
        .max(1);
    let mut out = match (get("FREQ").unwrap_or("").to_ascii_uppercase().as_str(), n) {
        ("DAILY", 1) => t!("每天").to_owned(),
        ("DAILY", n) => tf!("每 {n} 天", n),
        ("WEEKLY", 1) => t!("每周").to_owned(),
        ("WEEKLY", n) => tf!("每 {n} 周", n),
        ("MONTHLY", 1) => t!("每月").to_owned(),
        ("MONTHLY", n) => tf!("每 {n} 个月", n),
        ("YEARLY", 1) => t!("每年").to_owned(),
        ("YEARLY", n) => tf!("每 {n} 年", n),
        // 每小时、每分钟的，照原样给人看。
        _ => return v.trim().to_owned(),
    };
    let days: Vec<&str> = (get("BYDAY").unwrap_or("").split(','))
        .filter_map(|d| {
            // 前面可以有“第几个”。
            let d = d.trim();
            Some(match d.get(d.len().checked_sub(2)?..)? {
                "MO" => t!("周一"),
                "TU" => t!("周二"),
                "WE" => t!("周三"),
                "TH" => t!("周四"),
                "FR" => t!("周五"),
                "SA" => t!("周六"),
                "SU" => t!("周日"),
                _ => return None,
            })
        })
        .collect();
    if !days.is_empty() {
        out = ariadne_lang::aside(&out, ariadne_lang::list(&days));
    }
    let mut all = vec![out];
    if let Some(n) = get("COUNT").and_then(|n| n.parse::<u32>().ok()) {
        all.push(tf!("共 {n} 次", n));
    }
    let until = get("UNTIL").and_then(|u| {
        let l = Line {
            name: String::new(),
            params: Vec::new(),
            value: u.to_owned(),
        };
        when(&l)
    });
    if let Some(d) = until {
        all.push(tf!("直到 {date}", date = &d[..10]));
    }
    ariadne_lang::clauses(&all)
}

/// 一份名片文件里的每一张。
pub fn cards(text: &str) -> Vec<Card> {
    let mut out = Vec::new();
    let mut now: Option<Card> = None;
    let mut depth = 0;
    let mut spare = String::new();
    for l in lines(text) {
        match l.name.as_str() {
            "BEGIN" if l.value.trim().eq_ignore_ascii_case("VCARD") => {
                if now.is_none() {
                    now = Some(Card::default());
                    spare.clear();
                } else {
                    // 名片里夹的名片（助理的）不算。
                    depth += 1;
                }
                continue;
            }
            "END" if l.value.trim().eq_ignore_ascii_case("VCARD") => {
                if depth > 0 {
                    depth -= 1;
                } else if let Some(mut c) = now.take() {
                    if c.name.is_empty() {
                        c.name = std::mem::take(&mut spare);
                    }
                    out.push(c);
                    if out.len() >= MOST {
                        break;
                    }
                }
                continue;
            }
            _ => {}
        }
        let Some(c) = now.as_mut().filter(|_| depth == 0) else {
            continue;
        };
        let mut add = |f: Field, t: String| {
            if !t.trim().is_empty() {
                c.fields.push((f, t.trim().to_owned()));
            }
        };
        let joined = |l: &Line, between: &str| {
            let parts = l.parts();
            let parts: Vec<&str> = parts
                .iter()
                .map(String::as_str)
                .filter(|p| !p.is_empty())
                .collect();
            parts.join(between)
        };
        match l.name.as_str() {
            "FN" => c.name = l.text(),
            "N" => {
                // 姓、名、中间名、前缀、后缀。
                let p = l.parts();
                let get = |i: usize| p.get(i).map_or("", String::as_str);
                let east = get(0)
                    .chars()
                    .chain(get(1).chars())
                    .any(|c| u32::from(c) > 0x2E80);
                let order = if east {
                    [3, 0, 1, 2, 4]
                } else {
                    [3, 1, 2, 0, 4]
                };
                let all: Vec<&str> = order
                    .map(get)
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .collect();
                spare = all.join(if east { "" } else { " " });
            }
            "NICKNAME" => add(Field::Nickname, l.text()),
            "ORG" => {
                let p = l.parts();
                add(Field::Company, p[0].clone());
                add(Field::Department, p[1..].join(" "));
            }
            "TITLE" | "ROLE" => add(Field::Title, l.text()),
            "TEL" => {
                let fax = l
                    .params
                    .iter()
                    .any(|p| p.1.to_ascii_uppercase().contains("FAX"));
                let t = l.text();
                let t = t.strip_prefix("tel:").unwrap_or(&t).to_owned();
                add(if fax { Field::Fax } else { Field::Phone }, t);
            }
            "EMAIL" => add(Field::Mail, l.text()),
            "ADR" => add(Field::Address, joined(&l, " ")),
            "URL" => add(Field::Web, l.text()),
            "BDAY" => {
                let day = when(&l).unwrap_or_else(|| l.text());
                add(Field::Birthday, day.get(..10).unwrap_or(&day).to_owned());
            }
            "NOTE" => add(Field::Note, l.text()),
            "IMPP" | "X-QQ" | "X-SKYPE" | "X-JABBER" | "X-MSN" | "X-AIM" | "X-ICQ" => {
                add(Field::Chat, l.text());
            }
            "PHOTO" => {
                let v = l.value.trim();
                let data = match v.split_once(";base64,") {
                    Some((_, d)) => base64(d.as_bytes()),
                    // 只写了网址的不去拿。
                    None if v.contains("://") => continue,
                    None => base64(v.as_bytes()),
                };
                c.photo = Some(data).filter(|d| d.len() > 32);
            }
            _ => {}
        }
    }
    out
}
