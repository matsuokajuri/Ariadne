//! 家谱（GEDCOM）：一个人一行、一家一行；语音和影像的标注（ELAN、Praat）：一段话一行。

use std::collections::HashMap;
use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::DecodeError;

use super::{Datum, Made, Records, extent};
use crate::office::xml::{El, parse};

pub fn is(ext: &str) -> bool {
    matches!(ext, "ged" | "gedcom" | "eaf" | "textgrid")
}

pub fn open(source: &Arc<Source>, stem: String) -> Option<Made> {
    let ext = crate::extension(source.path());
    let b = source.bytes();
    if matches!(&*ext, "ged" | "gedcom") {
        let head = String::from_utf8_lossy(&b[..b.len().min(4096)]).into_owned();
        let old = head.lines().any(|l| {
            let mut w = l.split_whitespace();
            w.next() == Some("1") && w.next() == Some("CHAR") && w.next() == Some("ANSEL")
        });
        let text = match old {
            true => ansel(b),
            false => text(source)?,
        };
        return family(&text);
    }
    let text = text(source)?;
    let rows = match &*ext {
        "eaf" => elan(&parse(&text)?)?,
        _ => praat(&text)?,
    };
    let heads = [
        t!("开始时间"),
        t!("结束时间"),
        t!("标注层"),
        t!("说话人"),
        t!("内容"),
    ];
    let what = if ext == "eaf" { "ELAN" } else { "Praat" };
    let own = super::pairs::flat(&heads, rows);
    let what = extent(what, own.rows.len(), own.heads.len());
    Some(Ok((what, vec![(stem, Box::new(own))], Vec::new())))
}

fn text(source: &Arc<Source>) -> Option<String> {
    let text = crate::plain::source_file(source, false).ok()?;
    Some(text.head_text(usize::MAX))
}

/// 图书馆用的老编码：音调写在字母前面。
fn ansel(b: &[u8]) -> String {
    const OVER: [u32; 32] = [
        0x309, 0x300, 0x301, 0x302, 0x303, 0x304, 0x306, 0x307, 0x308, 0x30C, 0x30A, 0xFE20,
        0xFE21, 0x315, 0x30B, 0x310, 0x327, 0x328, 0x323, 0x324, 0x325, 0x333, 0x332, 0x326, 0x31C,
        0x32E, 0xFE22, 0xFE23, 0, 0, 0x313, 0,
    ];
    let mut s = String::with_capacity(b.len());
    let mut held = Vec::new();
    for &c in b {
        if let Some(i) = c.checked_sub(0xE0) {
            let mark = OVER[usize::from(i)];
            held.extend(char::from_u32(mark).filter(|c| *c != '\0'));
            continue;
        }
        s.push(match c {
            0..0x80 => char::from(c),
            0xA1 => '\u{141}',
            0xA2 => '\u{D8}',
            0xA3 => '\u{110}',
            0xA4 => '\u{DE}',
            0xA5 => '\u{C6}',
            0xA6 => '\u{152}',
            0xA7 => '\u{2B9}',
            0xA8 => '\u{B7}',
            0xA9 => '\u{266D}',
            0xAA => '\u{AE}',
            0xAB => '\u{B1}',
            0xAC => '\u{1A0}',
            0xAD => '\u{1AF}',
            0xAE => '\u{2BC}',
            0xB0 => '\u{2BB}',
            0xB1 => '\u{142}',
            0xB2 => '\u{F8}',
            0xB3 => '\u{111}',
            0xB4 => '\u{FE}',
            0xB5 => '\u{E6}',
            0xB6 => '\u{153}',
            0xB7 => '\u{2BA}',
            0xB8 => '\u{131}',
            0xB9 => '\u{A3}',
            0xBA => '\u{F0}',
            0xBC => '\u{1A1}',
            0xBD => '\u{1B0}',
            0xC0 => '\u{B0}',
            0xC1 => '\u{2113}',
            0xC2 => '\u{2117}',
            0xC3 => '\u{A9}',
            0xC4 => '\u{266F}',
            0xC5 => '\u{BF}',
            0xC6 => '\u{A1}',
            0xCF => '\u{DF}',
            _ => '\u{FFFD}',
        });
        s.extend(held.drain(..));
    }
    // 合得成一个字的合起来，才查找得到。
    joined(&s)
}

/// 常见的带音调的字母合成一个字。
fn joined(s: &str) -> String {
    const PAIRS: [(char, &str, &str); 10] = [
        (
            '\u{300}',
            "AEIOUaeiou",
            "\u{C0}\u{C8}\u{CC}\u{D2}\u{D9}\u{E0}\u{E8}\u{EC}\u{F2}\u{F9}",
        ),
        (
            '\u{301}',
            "AEIOUYaeiouyCcNnSsZz",
            "\u{C1}\u{C9}\u{CD}\u{D3}\u{DA}\u{DD}\u{E1}\u{E9}\u{ED}\u{F3}\u{FA}\u{FD}\u{106}\u{107}\u{143}\u{144}\u{15A}\u{15B}\u{179}\u{17A}",
        ),
        (
            '\u{302}',
            "AEIOUaeiou",
            "\u{C2}\u{CA}\u{CE}\u{D4}\u{DB}\u{E2}\u{EA}\u{EE}\u{F4}\u{FB}",
        ),
        ('\u{303}', "ANOano", "\u{C3}\u{D1}\u{D5}\u{E3}\u{F1}\u{F5}"),
        (
            '\u{308}',
            "AEIOUaeiouy",
            "\u{C4}\u{CB}\u{CF}\u{D6}\u{DC}\u{E4}\u{EB}\u{EF}\u{F6}\u{FC}\u{FF}",
        ),
        (
            '\u{30C}',
            "CcSsZzRrEeNnDd",
            "\u{10C}\u{10D}\u{160}\u{161}\u{17D}\u{17E}\u{158}\u{159}\u{11A}\u{11B}\u{147}\u{148}\u{10E}\u{10F}",
        ),
        ('\u{30A}', "AaUu", "\u{C5}\u{E5}\u{16E}\u{16F}"),
        (
            '\u{327}',
            "CcSsTt",
            "\u{C7}\u{E7}\u{15E}\u{15F}\u{162}\u{163}",
        ),
        ('\u{328}', "AaEe", "\u{104}\u{105}\u{118}\u{119}"),
        ('\u{30B}', "OoUu", "\u{150}\u{151}\u{170}\u{171}"),
    ];
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let pair = PAIRS.iter().find(|p| p.0 == c);
        let whole = pair.and_then(|(_, from, to)| {
            let last = out.chars().next_back()?;
            to.chars().nth(from.chars().position(|f| f == last)?)
        });
        match whole {
            Some(w) => {
                out.pop();
                out.push(w);
            }
            None => out.push(c),
        }
    }
    out
}

/// GEDCOM 的一行，和它底下的几行。
#[derive(Default)]
struct Line {
    id: String,
    tag: String,
    value: String,
    kids: Vec<Line>,
}

impl Line {
    fn down(&self, tag: &str) -> Option<&Line> {
        self.kids.iter().find(|k| k.tag == tag)
    }

    fn all<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Line> {
        self.kids.iter().filter(move |k| k.tag == tag)
    }

    /// 一段话可能分成好几行写：`CONT` 换行，`CONC` 接着写。
    fn words(&self) -> String {
        let mut s = self.value.clone();
        for k in &self.kids {
            match &*k.tag {
                "CONT" => {
                    s.push('\n');
                    s.push_str(&k.value);
                }
                "CONC" => s.push_str(&k.value),
                _ => {}
            }
        }
        s
    }

    fn at(&self, path: &[&str]) -> String {
        let mut at = self;
        for p in path {
            let Some(n) = at.down(p) else {
                return String::new();
            };
            at = n;
        }
        at.words()
    }
}

fn lines(text: &str) -> Vec<Line> {
    let mut held: Vec<Line> = Vec::new();
    let mut out = Vec::new();
    let settle = |held: &mut Vec<Line>, to: usize, out: &mut Vec<Line>| {
        while held.len() > to {
            let Some(l) = held.pop() else { break };
            match held.last_mut() {
                Some(up) => up.kids.push(l),
                None => out.push(l),
            }
        }
    };
    for line in text.lines() {
        let line = line.trim_start_matches(['\u{FEFF}', ' ', '\t']);
        let Some((level, rest)) = line.split_once(' ') else {
            continue;
        };
        let Ok(level) = level.parse::<usize>() else {
            // 没写层数的是上一行接着写的。
            if let Some(l) = held.last_mut() {
                l.value.push('\n');
                l.value.push_str(line);
            }
            continue;
        };
        let mut l = Line::default();
        let mut rest = rest.trim_start();
        if rest.starts_with('@')
            && let Some((id, more)) = rest.split_once(' ')
        {
            l.id = id.trim_matches('@').to_owned();
            rest = more;
        }
        let (tag, value) = rest.split_once(' ').unwrap_or((rest, ""));
        l.tag = tag.trim_end().to_owned();
        l.value = value.replace("@@", "@");
        settle(&mut held, level, &mut out);
        held.push(l);
    }
    settle(&mut held, 0, &mut out);
    out
}

/// 姓写在两道斜线中间。
fn person(l: &Line) -> String {
    let name = l.at(&["NAME"]);
    let whole: Vec<&str> = name.split(['/', ' ']).filter(|w| !w.is_empty()).collect();
    if whole.is_empty() {
        let part = |t| l.at(&["NAME", t]);
        return format!("{} {}", part("GIVN"), part("SURN"))
            .trim()
            .to_owned();
    }
    whole.join(" ")
}

fn family(text: &str) -> Option<Made> {
    let all = lines(text);
    if all.first()?.tag != "HEAD" {
        return None;
    }
    let of = |tag: &'static str| all.iter().filter(move |l| l.tag == tag);
    let names: HashMap<&str, String> = of("INDI").map(|l| (&*l.id, person(l))).collect();
    let homes: HashMap<&str, &Line> = of("FAM").map(|l| (&*l.id, l)).collect();
    let notes: HashMap<&str, &Line> = of("NOTE").map(|l| (&*l.id, l)).collect();
    let bare = |s: &str| s.trim().trim_matches('@').to_owned();
    let called = |l: &Line, tag: &str| -> Vec<String> {
        let own = l.kids.iter().filter(|k| k.tag == tag);
        own.filter_map(|k| names.get(&*bare(&k.value)).cloned())
            .filter(|n| !n.is_empty())
            .collect()
    };
    let said = |l: &Line| -> String {
        let own = l.all("NOTE").map(|n| match notes.get(&*bare(&n.value)) {
            Some(n) => n.words(),
            None => n.words(),
        });
        own.collect::<Vec<_>>().join("\n")
    };
    let people = of("INDI").map(|l| {
        let mut parents = [Vec::new(), Vec::new()];
        for f in l.all("FAMC").filter_map(|f| homes.get(&*bare(&f.value))) {
            parents[0].extend(called(f, "HUSB"));
            parents[1].extend(called(f, "WIFE"));
        }
        let (mut mates, mut kids) = (Vec::new(), Vec::new());
        for f in l.all("FAMS").filter_map(|f| homes.get(&*bare(&f.value))) {
            for who in ["HUSB", "WIFE"] {
                let own = f.all(who).filter(|k| bare(&k.value) != l.id);
                mates.extend(own.filter_map(|k| names.get(&*bare(&k.value)).cloned()));
            }
            kids.extend(called(f, "CHIL"));
        }
        let sex = match &*l.at(&["SEX"]) {
            "M" => t!("性别", "男"),
            "F" => t!("性别", "女"),
            _ => "",
        };
        let sep = "; ";
        [
            person(l),
            sex.to_owned(),
            l.at(&["BIRT", "DATE"]),
            l.at(&["BIRT", "PLAC"]),
            l.at(&["DEAT", "DATE"]),
            l.at(&["DEAT", "PLAC"]),
            parents[0].join(sep),
            parents[1].join(sep),
            mates.join(sep),
            kids.join(sep),
            l.at(&["OCCU"]),
            said(l),
        ]
        .map(Datum::text)
        .to_vec()
    });
    let people = super::pairs::flat(
        &[
            t!("姓名"),
            t!("性别"),
            t!("出生日期"),
            t!("出生地"),
            t!("逝世日期"),
            t!("逝世地"),
            t!("父亲"),
            t!("母亲"),
            t!("配偶"),
            t!("子女"),
            t!("职业"),
            t!("备注"),
        ],
        people.collect(),
    );
    if people.rows.is_empty() {
        return Some(Err(DecodeError::Malformed("no people".into())));
    }
    let couples = of("FAM").map(|l| {
        [
            called(l, "HUSB").join("; "),
            called(l, "WIFE").join("; "),
            l.at(&["MARR", "DATE"]),
            l.at(&["MARR", "PLAC"]),
            l.at(&["DIV", "DATE"]),
            called(l, "CHIL").join("; "),
            said(l),
        ]
        .map(Datum::text)
        .to_vec()
    });
    let couples = super::pairs::flat(
        &[
            t!("丈夫"),
            t!("妻子"),
            t!("结婚日期"),
            t!("结婚地"),
            t!("离婚日期"),
            t!("子女"),
            t!("备注"),
        ],
        couples.collect(),
    );
    let what = extent("GEDCOM", people.rows.len(), people.heads.len());
    let mut list: Vec<(String, Box<dyn Records>)> = vec![(t!("人物").into(), Box::new(people))];
    if !couples.rows.is_empty() {
        list.push((t!("家庭").into(), Box::new(couples)));
    }
    Some(Ok((what, list, Vec::new())))
}

/// `1:02:03.456`。
fn clock(ms: i64) -> Datum {
    let (s, ms) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    Datum::text(format!(
        "{}:{:02}:{:02}.{ms:03}",
        s / 3600,
        s / 60 % 60,
        s % 60
    ))
}

fn row(from: Option<i64>, to: Option<i64>, tier: &str, who: &str, says: String) -> Vec<Datum> {
    let at = |t: Option<i64>| t.map(clock).unwrap_or_default();
    vec![
        at(from),
        at(to),
        Datum::text(tier),
        Datum::text(who),
        Datum::text(says),
    ]
}

fn elan(root: &El) -> Option<Vec<Vec<Datum>>> {
    if &*root.name != "ANNOTATION_DOCUMENT" {
        return None;
    }
    let mut slots: HashMap<&str, i64> = HashMap::new();
    for s in root.kid("TIME_ORDER")?.all("TIME_SLOT") {
        if let (Some(id), Some(t)) = (s.at("TIME_SLOT_ID"), s.at("TIME_VALUE"))
            && let Ok(t) = t.parse()
        {
            slots.insert(id, t);
        }
    }
    let mut spans: HashMap<&str, (Option<i64>, Option<i64>)> = HashMap::new();
    let mut up: HashMap<&str, &str> = HashMap::new();
    let mut all = Vec::new();
    for tier in root.all("TIER") {
        for a in tier.all("ANNOTATION").filter_map(|a| a.kids.first()) {
            let id = a.at("ANNOTATION_ID").unwrap_or_default();
            if let Some(to) = a.at("ANNOTATION_REF") {
                up.insert(id, to);
            } else {
                let t = |n| a.at(n).and_then(|s| slots.get(s)).copied();
                spans.insert(id, (t("TIME_SLOT_REF1"), t("TIME_SLOT_REF2")));
            }
            let says = a.kid("ANNOTATION_VALUE").map(|v| v.words());
            all.push((tier, id, says.unwrap_or_default()));
        }
    }
    let mut rows: Vec<(i64, Vec<Datum>)> = all
        .into_iter()
        .map(|(tier, id, says)| {
            // 跟着别的标注走的，时间在那一条上。
            let mut at = id;
            for _ in 0..64 {
                match up.get(at) {
                    Some(to) => at = to,
                    None => break,
                }
            }
            let (from, to) = spans.get(at).copied().unwrap_or_default();
            let get = |n| tier.at(n).unwrap_or_default();
            let row = row(from, to, get("TIER_ID"), get("PARTICIPANT"), says);
            (from.unwrap_or(i64::MAX), row)
        })
        .collect();
    rows.sort_by_key(|r| r.0);
    Some(rows.into_iter().map(|r| r.1).collect())
}

/// Praat 的文字有长短两种写法，长的多写了每一项叫什么；数和引号里的字都一样。
fn praat(text: &str) -> Option<Vec<Vec<Datum>>> {
    enum Bit {
        Number(f64),
        Text(String),
    }
    if !text.contains("TextGrid") {
        return None;
    }
    let mut bits = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut s = String::new();
            while let Some(c) = chars.next() {
                if c == '"' && chars.next_if_eq(&'"').is_none() {
                    break;
                }
                s.push(c);
            }
            bits.push(Bit::Text(s));
        } else if !c.is_whitespace() {
            let mut s = c.to_string();
            while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
                s.push(c);
            }
            if let Ok(v) = s.parse::<f64>() {
                bits.push(Bit::Number(v));
            }
        }
    }
    // 开头的文件类型，后面是起止时间和几层。
    let mut bits = bits
        .into_iter()
        .skip_while(|b| matches!(b, Bit::Text(_)))
        .skip(3);
    let mut next = || bits.next();
    let mut rows = Vec::new();
    while let Some(Bit::Text(kind)) = next() {
        let Some(Bit::Text(name)) = next() else { break };
        let mut num = || match next() {
            Some(Bit::Number(v)) => Some(v),
            _ => None,
        };
        let (Some(_), Some(_), Some(n)) = (num(), num(), num()) else {
            break;
        };
        let ms = |s: f64| (s * 1000.0).round() as i64;
        for _ in 0..n as usize {
            let Some(Bit::Number(from)) = next() else {
                break;
            };
            let to = match &*kind {
                "TextTier" => None,
                _ => match next() {
                    Some(Bit::Number(v)) => Some(ms(v)),
                    _ => break,
                },
            };
            let Some(Bit::Text(says)) = next() else { break };
            if !says.trim().is_empty() {
                let from = ms(from);
                rows.push((from, row(Some(from), to, &name, "", says)));
            }
        }
    }
    rows.sort_by_key(|r| r.0);
    Some(rows.into_iter().map(|r| r.1).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(f: &dyn Records) -> Vec<Vec<String>> {
        let all = f.read(0, 100, 0..f.heads().len(), false);
        let one = |r: Vec<Datum>| r.into_iter().map(|d| d.text).collect();
        all.into_iter().map(one).collect()
    }

    #[test]
    fn a_family() {
        let text = "0 HEAD\n1 CHAR UTF-8\n0 @I1@ INDI\n1 NAME Ann /Lee/\n1 SEX F\n1 BIRT\n2 DATE 1 JAN 1900\n2 PLAC Bath\n1 FAMS @F1@\n1 NOTE one\n2 CONC two\n2 CONT three\n0 @I2@ INDI\n1 NAME Bob /Ray/\n1 FAMS @F1@\n0 @I3@ INDI\n1 NAME Cy /Ray/\n1 FAMC @F1@\n0 @F1@ FAM\n1 HUSB @I2@\n1 WIFE @I1@\n1 CHIL @I3@\n1 MARR\n2 DATE 1920\n0 TRLR\n";
        let (_, list, _) = family(text).unwrap().unwrap();
        let all = show(&*list[0].1);
        let female = t!("性别", "女");
        assert_eq!(
            all[0],
            [
                "Ann Lee",
                female,
                "1 JAN 1900",
                "Bath",
                "",
                "",
                "Bob Ray",
                "Cy Ray",
                "onetwo\nthree"
            ]
        );
        assert_eq!(all[2][4..6], ["Bob Ray", "Ann Lee"]);
        assert_eq!(
            show(&*list[1].1),
            [["Bob Ray", "Ann Lee", "1920", "Cy Ray"]]
        );
    }

    #[test]
    fn marks_before_letters() {
        assert_eq!(
            ansel(b"M\xE8uller \xE2E\xB1 \xF2o"),
            "M\u{FC}ller \u{C9}\u{142} o\u{323}"
        );
    }

    #[test]
    fn annotations() {
        let x = "<ANNOTATION_DOCUMENT><TIME_ORDER><TIME_SLOT TIME_SLOT_ID=\"a\" TIME_VALUE=\"3661500\"/><TIME_SLOT TIME_SLOT_ID=\"b\" TIME_VALUE=\"3662000\"/></TIME_ORDER><TIER TIER_ID=\"talk\" PARTICIPANT=\"K\"><ANNOTATION><ALIGNABLE_ANNOTATION ANNOTATION_ID=\"1\" TIME_SLOT_REF1=\"a\" TIME_SLOT_REF2=\"b\"><ANNOTATION_VALUE>hi</ANNOTATION_VALUE></ALIGNABLE_ANNOTATION></ANNOTATION></TIER><TIER TIER_ID=\"gloss\"><ANNOTATION><REF_ANNOTATION ANNOTATION_ID=\"2\" ANNOTATION_REF=\"1\"><ANNOTATION_VALUE>hey</ANNOTATION_VALUE></REF_ANNOTATION></ANNOTATION></TIER></ANNOTATION_DOCUMENT>";
        let rows = elan(&parse(x).unwrap()).unwrap();
        let one = |r: &Vec<Datum>| r.iter().map(|d| d.text.clone()).collect::<Vec<_>>();
        assert_eq!(
            one(&rows[0]),
            ["1:01:01.500", "1:01:02.000", "talk", "K", "hi"]
        );
        assert_eq!(one(&rows[1])[..3], ["1:01:01.500", "1:01:02.000", "gloss"]);
        let long = "File type = \"ooTextFile\"\nObject class = \"TextGrid\"\n\nxmin = 0 \nxmax = 2 \ntiers? <exists> \nsize = 2 \nitem []: \n    item [1]:\n        class = \"IntervalTier\" \n        name = \"w\" \n        xmin = 0 \n        xmax = 2 \n        intervals: size = 2 \n        intervals [1]:\n            xmin = 0 \n            xmax = 1 \n            text = \"say \"\"a\"\"\" \n        intervals [2]:\n            xmin = 1 \n            xmax = 2 \n            text = \"\" \n    item [2]:\n        class = \"TextTier\" \n        name = \"p\" \n        xmin = 0 \n        xmax = 2 \n        points: size = 1 \n        points [1]:\n            number = 0.5 \n            mark = \"x\" \n";
        let short = "File type = \"ooTextFile\"\nObject class = \"TextGrid\"\n\n0\n2\n<exists>\n2\n\"IntervalTier\"\n\"w\"\n0\n2\n2\n0\n1\n\"say \"\"a\"\"\"\n1\n2\n\"\"\n\"TextTier\"\n\"p\"\n0\n2\n1\n0.5\n\"x\"\n";
        for t in [long, short] {
            let rows = praat(t).unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(
                one(&rows[0]),
                ["0:00:00.000", "0:00:01.000", "w", "", "say \"a\""]
            );
            assert_eq!(one(&rows[1]), ["0:00:00.500", "", "p", "", "x"]);
        }
    }
}
