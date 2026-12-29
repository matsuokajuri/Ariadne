//! 各家的文件读成同一棵树。

use std::collections::HashMap;

use serde_json::Value;
use specular_decode::Result;

use super::{Book, DEEPEST, Look, Sheet, Topic, Way};
use crate::office::xml::{El, Package, parse};
use crate::plist;

/// `None`：不是这种文件。
pub fn book(b: &[u8], ext: &str) -> Option<Result<Book>> {
    let text = || crate::mail::plain_text(b);
    let book = match ext {
        "xmind" | "mmap" | "mmat" | "smmx" | "itmz" => {
            let pkg = Package::open(b.to_vec())?;
            match ext {
                "xmind" => match xmind(&pkg)? {
                    Ok(b) => b,
                    Err(e) => return Some(Err(e)),
                },
                "smmx" => simple(&pkg)?,
                "itmz" => thoughts(&pkg)?,
                _ => manager(&pkg)?,
            }
        }
        "mindnode" => {
            let own = match b.starts_with(b"PK") {
                true => {
                    let pkg = Package::open(b.to_vec())?;
                    let name = pkg
                        .files()
                        .find(|n| n.to_lowercase().ends_with("contents.xml"));
                    pkg.read(name?)?
                }
                false => b.to_vec(),
            };
            node(&plist::read(&own)?)?
        }
        "km" => minder(&serde_json::from_str(&text()).ok()?)?,
        "opml" => outline(&parse(&text())?)?,
        "mm" => free(&parse(&text())?)?,
        _ => return None,
    };
    book.sheets.first()?;
    Some(Ok(book))
}

fn one(sheet: Sheet) -> Book {
    Book {
        sheets: vec![sheet],
        ..Book::default()
    }
}

/// `#rrggbb` 才要；`none`、`inherited` 这些不算颜色。
fn colour(v: Option<&str>) -> String {
    let v = v.unwrap_or("").trim();
    let good = |v: &str| {
        v.len() >= 4 && v.starts_with('#') && v[1..].bytes().all(|c| c.is_ascii_hexdigit())
    };
    if good(v) { v.to_owned() } else { String::new() }
}

fn number(v: Option<&str>) -> f64 {
    let v = v.unwrap_or("").trim();
    let end = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(v.len());
    v[..end].parse().unwrap_or(0.0)
}

// --- XMind ---

/// 图标的名字换成一个字和它的底色。
fn mark(id: &str) -> Option<(String, &'static str)> {
    const COLOURS: [(&str, &str); 9] = [
        ("dark-red", "#a8322a"),
        ("red", "#e0453a"),
        ("orange", "#f08c2e"),
        ("yellow", "#e8b400"),
        ("dark-green", "#2f7d46"),
        ("green", "#43a35f"),
        ("dark-blue", "#2456a6"),
        ("blue", "#3b82d6"),
        ("purple", "#8a5bd0"),
    ];
    let tint = COLOURS.iter().find(|c| id.ends_with(c.0)).map(|c| c.1);
    if let Some(n) = id.strip_prefix("priority-") {
        const ORDER: [&str; 5] = ["#e0453a", "#f08c2e", "#e8b400", "#43a35f", "#3b82d6"];
        let i: usize = n.parse().ok()?;
        let c = ORDER.get(i.checked_sub(1)?).copied().unwrap_or("#777777");
        return Some((n.to_owned(), c));
    }
    let sign = match id {
        "task-start" => "○",
        "task-oct" | "task-quarter" => "◔",
        "task-3oct" | "task-half" => "◑",
        "task-5oct" | "task-3quar" | "task-7oct" => "◕",
        "task-done" => "✔",
        "task-pause" => "⏸",
        "smiley-smile" | "smiley-happy" => "🙂",
        "smiley-laugh" => "😄",
        "smiley-angry" => "😠",
        "smiley-cry" => "😢",
        "smiley-surprise" => "😮",
        "smiley-boring" | "smiley-embarrass" => "😐",
        "c_symbol_question" | "symbol-question" | "other-question" => "❓",
        "c_symbol_exclam" | "symbol-exclam" | "symbol-attention" | "other-exclam" => "❗",
        "c_symbol_right" | "symbol-right" | "other-yes" => "✔",
        "c_symbol_wrong" | "symbol-wrong" | "other-no" => "✖",
        "c_symbol_plus" | "symbol-plus" => "➕",
        "c_symbol_minus" | "symbol-minus" => "➖",
        "c_symbol_like" | "symbol-thumbs-up" => "👍",
        "c_symbol_dislike" | "symbol-thumbs-down" => "👎",
        "c_symbol_heart" | "symbol-heart" => "❤",
        "c_symbol_music" => "♪",
        "c_symbol_telephone" | "other-phone" => "📞",
        "c_symbol_mail" | "other-email" => "✉",
        "c_symbol_bar_chart"
        | "symbol-bar-chart"
        | "c_symbol_line_graph"
        | "c_symbol_pie_chart" => "📊",
        "c_symbol_thermometer" => "🌡",
        "c_symbol_money" | "symbol-money" | "other-money" => "💰",
        "c_symbol_trophy" => "🏆",
        "c_symbol_medals" => "🏅",
        "c_symbol_calendar" | "symbol-calendar" | "other-calendar" => "📅",
        "c_symbol_contact" | "symbol-contact" => "👤",
        "c_symbol_pen" | "symbol-pen" => "✏",
        "c_symbol_exercise" | "symbol-code" => "◆",
        "symbol-lightning" | "c_symbol_lightning" => "⚡",
        "symbol-idea" | "other-lightbulb" | "c_symbol_idea" => "💡",
        "symbol-lock" => "🔒",
        "symbol-unlock" => "🔓",
        "symbol-pin" | "c_symbol_pin" => "📌",
        "symbol-attachment" => "📎",
        _ if id.starts_with("flag-") => "⚑",
        _ if id.starts_with("star-") => "★",
        _ if id.starts_with("people-") => "👤",
        _ if id.starts_with("arrow-") => match &id[6..] {
            "up" => "⬆",
            "down" => "⬇",
            "left" => "⬅",
            "up-right" => "↗",
            "down-right" => "↘",
            "up-left" => "↖",
            "down-left" => "↙",
            _ => "➡",
        },
        _ if id.starts_with("month-") => return Some((id[6..].to_uppercase(), "#3b82d6")),
        _ if id.starts_with("week-") => return Some((id[5..].to_uppercase(), "#43a35f")),
        _ => "◆",
    };
    // 有颜色的，写成“=颜色”：只给字上色。
    Some((
        sign.to_owned(),
        match tint {
            Some("#a8322a") => "=#a8322a",
            Some("#e0453a") => "=#e0453a",
            Some("#f08c2e") => "=#f08c2e",
            Some("#e8b400") => "=#e8b400",
            Some("#2f7d46") => "=#2f7d46",
            Some("#43a35f") => "=#43a35f",
            Some("#2456a6") => "=#2456a6",
            Some("#3b82d6") => "=#3b82d6",
            Some("#8a5bd0") => "=#8a5bd0",
            _ => "",
        },
    ))
}

fn way(class: &str) -> Option<Way> {
    let c = class.strip_prefix("org.xmind.ui.")?;
    Some(match c {
        _ if c.starts_with("logic.left") || c.starts_with("brace.left") => Way::Left,
        _ if c.starts_with("logic") || c.starts_with("brace") => Way::Right,
        _ if c.starts_with("org-chart") => Way::Down,
        _ if c.starts_with("tree") || c.starts_with("spreadsheet") => Way::Tree,
        _ if c.starts_with("timeline") || c.starts_with("fishbone") => Way::Right,
        _ => Way::Both,
    })
}

/// 一组写着名字的样式。
fn styled(get: impl Fn(&str) -> Option<String>) -> Look {
    let shape = get("shape-class").unwrap_or_default();
    let shape = match shape.rsplit('.').next().unwrap_or("") {
        "roundedRect" | "roundedrect" => "round",
        "rect" => "rect",
        "ellipse" | "circle" | "ellipserect" => "ellipse",
        "underline" | "singleBreakAngle" => "under",
        "noBorder" | "no-border" => "none",
        _ => "",
    };
    let weight = get("fo:font-weight").or_else(|| get("font-weight"));
    let bold = weight.map(|w| w == "bold" || w.parse().is_ok_and(|w: f64| w >= 600.0));
    let deco = get("fo:text-decoration")
        .or_else(|| get("text-decoration"))
        .unwrap_or_default();
    let any = |a: &str, b: &str| get(a).or_else(|| get(b));
    Look {
        fill: colour(any("svg:fill", "fill").as_deref()),
        ink: colour(any("fo:color", "color").as_deref()),
        line: colour(any("line-color", "border-line-color").as_deref()),
        size: number(any("fo:font-size", "font-size").as_deref()),
        bold,
        italic: any("fo:font-style", "font-style").as_deref() == Some("italic"),
        strike: deco.contains("line-through"),
        shape,
    }
}

/// 后来加的图片，同一张只放一次。
struct Pictures<'a> {
    pkg: &'a Package,
    known: HashMap<String, Option<usize>>,
    all: Vec<Vec<u8>>,
    lost: usize,
}

impl Pictures<'_> {
    fn add(&mut self, src: &str) -> Option<usize> {
        let path = src
            .strip_prefix("xap:")
            .unwrap_or(src)
            .trim_start_matches('/');
        if let Some(n) = self.known.get(path) {
            return *n;
        }
        let n = self.pkg.read(path).map(|b| {
            self.all.push(b);
            self.all.len() - 1
        });
        self.lost += usize::from(n.is_none());
        self.known.insert(path.to_owned(), n);
        n
    }
}

fn xmind(pkg: &Package) -> Option<Result<Book>> {
    let locked = |t: &str| t.contains("encryption-data");
    if ["META-INF/manifest.xml", "manifest.json"]
        .iter()
        .any(|p| pkg.text(p).is_some_and(|t| locked(&t)))
    {
        return Some(Err(crate::office::unknown_lock()));
    }
    let mut pics = Pictures {
        pkg,
        known: HashMap::new(),
        all: Vec::new(),
        lost: 0,
    };
    let new = pkg
        .text("content.json")
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let sheets: Vec<Sheet> = match new {
        Some(v) => v
            .as_array()?
            .iter()
            .map(|s| new_sheet(s, &mut pics))
            .collect(),
        None => {
            let root = pkg.xml("content.xml")?;
            let styles = pkg.xml("styles.xml").unwrap_or_default();
            let mut all = Vec::new();
            styles.find_all("style", &mut all);
            let looks: HashMap<&str, Look> = all
                .into_iter()
                .filter_map(|s| {
                    let p = s.kid("topic-properties")?;
                    let get = |n: &str| {
                        let n = n.rsplit(':').next()?;
                        p.at(n).map(str::to_owned)
                    };
                    Some((s.at("id")?, styled(get)))
                })
                .collect();
            let sheets = root.all("sheet");
            sheets.map(|s| old_sheet(s, &looks, &mut pics)).collect()
        }
    };
    Some(Ok(Book {
        sheets,
        pictures: pics.all,
        lost: pics.lost,
    }))
}

fn new_sheet(s: &Value, pics: &mut Pictures<'_>) -> Sheet {
    let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let theme = &s["theme"];
    let part = |name: &str| {
        let p = &theme[name]["properties"];
        styled(|n| p[n].as_str().map(str::to_owned))
    };
    let own = |n: &str| {
        s["style"]["properties"][n]
            .as_str()
            .or(theme["map"]["properties"][n].as_str())
    };
    let palette = own("multi-line-colors")
        .or_else(|| own("color-list"))
        .unwrap_or("");
    let links = s["relationships"].as_array().into_iter().flatten();
    let root = &s["rootTopic"];
    let (root_topic, loose) = new_topic(root, pics, 0);
    Sheet {
        title: text(&s["title"]),
        way: root["structureClass"]
            .as_str()
            .and_then(way)
            .unwrap_or_default(),
        root: root_topic,
        loose,
        links: links
            .map(|l| (text(&l["end1Id"]), text(&l["end2Id"]), text(&l["title"])))
            .collect(),
        back: colour(own("svg:fill")),
        colours: palette
            .split_whitespace()
            .map(|c| colour(Some(c)))
            .filter(|c| !c.is_empty())
            .collect(),
        usual: [part("centralTopic"), part("mainTopic"), part("subTopic")],
    }
}

/// `(1,3)`：第几个到第几个。
fn range(v: &str, most: usize) -> Option<(usize, usize)> {
    if v == "master" {
        return most.checked_sub(1).map(|m| (0, m));
    }
    let (a, b) = v.trim_matches(['(', ')']).split_once(',')?;
    let (a, b) = (a.trim().parse().ok()?, b.trim().parse::<usize>().ok()?);
    (a <= b && a < most).then(|| (a, b.min(most - 1)))
}

/// 第二个是不连着它的主题，只有中心主题有。
fn new_topic(t: &Value, pics: &mut Pictures<'_>, depth: usize) -> (Topic, Vec<Topic>) {
    let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut grow = |kind: &str| -> Vec<Topic> {
        if depth > DEEPEST {
            return Vec::new();
        }
        let all = t["children"][kind].as_array().into_iter().flatten();
        all.map(|k| new_topic(k, pics, depth + 1).0).collect()
    };
    let kids = grow("attached");
    let (loose, calls, sums) = (grow("detached"), grow("callout"), grow("summary"));
    let most = kids.len();
    let range = |v: &Value| range(v["range"].as_str().unwrap_or(""), most);
    let sums = list(&t["summaries"])
        .iter()
        .filter_map(|s| {
            let (a, b) = range(s)?;
            let own = sums
                .iter()
                .find(|t| Some(t.id.as_str()) == s["topicId"].as_str())?;
            Some((a, b, own.clone()))
        })
        .collect();
    let frames = list(&t["boundaries"])
        .iter()
        .filter_map(|f| range(f).map(|(a, b)| (a, b, text(&f["title"]))))
        .collect();
    let picture = t["image"]["src"].as_str().and_then(|src| {
        let size = |n: &str| t["image"][n].as_f64().unwrap_or(0.0);
        Some((pics.add(src)?, size("width"), size("height")))
    });
    let marks = list(&t["markers"]);
    let p = &t["style"]["properties"];
    let topic = Topic {
        id: text(&t["id"]),
        text: text(&t["title"]),
        kids,
        note: text(&t["notes"]["plain"]["content"]),
        labels: list(&t["labels"]).iter().map(text).collect(),
        marks: marks
            .iter()
            .filter_map(|m| mark(m["markerId"].as_str()?))
            .collect(),
        href: text(&t["href"]),
        picture,
        look: styled(|n| p[n].as_str().map(str::to_owned)),
        calls: calls.into_iter().map(|c| c.text).collect(),
        sums,
        frames,
        ..Topic::default()
    };
    (topic, loose)
}

fn old_sheet(s: &El, looks: &HashMap<&str, Look>, pics: &mut Pictures<'_>) -> Sheet {
    let words = |e: Option<&El>| e.map(|e| e.words()).unwrap_or_default();
    let none = El::default();
    let root = s.kid("topic").unwrap_or(&none);
    let (topic, loose) = old_topic(root, looks, pics, 0);
    let links = s.kid("relationships");
    let links = links.iter().flat_map(|l| l.all("relationship"));
    let end = |l: &El, n: &str| l.at(n).unwrap_or("").to_owned();
    Sheet {
        title: words(s.kid("title")),
        way: root.at("structure-class").and_then(way).unwrap_or_default(),
        root: topic,
        loose,
        links: links
            .map(|l| (end(l, "end1"), end(l, "end2"), words(l.kid("title"))))
            .collect(),
        ..Sheet::default()
    }
}

fn old_topic(
    t: &El,
    looks: &HashMap<&str, Look>,
    pics: &mut Pictures<'_>,
    depth: usize,
) -> (Topic, Vec<Topic>) {
    let words = |e: Option<&El>| e.map(|e| e.words()).unwrap_or_default();
    let mut grow = |kind: &str| -> Vec<Topic> {
        if depth > DEEPEST {
            return Vec::new();
        }
        let all = t.kid("children");
        let all = all.iter().flat_map(|c| c.all("topics"));
        let all = all.filter(|l| l.at("type").unwrap_or("attached") == kind);
        all.flat_map(|l| l.all("topic"))
            .map(|k| old_topic(k, looks, pics, depth + 1).0)
            .collect()
    };
    let kids = grow("attached");
    let (loose, calls, sums) = (grow("detached"), grow("callout"), grow("summary"));
    let most = kids.len();
    let range = |e: &El| range(e.at("range").unwrap_or(""), most);
    let all = t.kid("summaries");
    let sums = (all.iter().flat_map(|s| s.all("summary")))
        .filter_map(|s| {
            let (a, b) = range(s)?;
            let own = sums
                .iter()
                .find(|t| Some(t.id.as_str()) == s.at("topic-id"))?;
            Some((a, b, own.clone()))
        })
        .collect();
    let all = t.kid("boundaries");
    let frames = (all.iter().flat_map(|s| s.all("boundary")))
        .filter_map(|f| range(f).map(|(a, b)| (a, b, words(f.kid("title")))))
        .collect();
    let picture = t.kid("img").and_then(|i| {
        let size = |n: &str| number(i.at(n));
        Some((pics.add(i.at("src")?)?, size("width"), size("height")))
    });
    let marks = t.kid("marker-refs");
    let marks = marks.iter().flat_map(|m| m.all("marker-ref"));
    let labels = t.kid("labels");
    let topic = Topic {
        id: t.at("id").unwrap_or("").to_owned(),
        text: words(t.kid("title")),
        kids,
        note: words(t.down("notes/plain")),
        labels: labels
            .iter()
            .flat_map(|l| l.all("label"))
            .map(|l| l.words())
            .collect(),
        marks: marks.filter_map(|m| mark(m.at("marker-id")?)).collect(),
        href: t.at("href").unwrap_or("").to_owned(),
        picture,
        look: t
            .at("style-id")
            .and_then(|s| looks.get(s))
            .cloned()
            .unwrap_or_default(),
        calls: calls.into_iter().map(|c| c.text).collect(),
        sums,
        frames,
        ..Topic::default()
    };
    (topic, loose)
}

// --- FreeMind、Freeplane ---

/// 自带的图标，换成一个字。
fn builtin(name: &str) -> (String, &'static str) {
    if let Some(n) = name.strip_prefix("full-") {
        return (n.to_owned(), "#3b82d6");
    }
    let (sign, tint) = match name {
        "idea" => ("💡", ""),
        "help" => ("❓", ""),
        "yes" | "messagebox_warning" | "clanbomber" => ("❗", ""),
        "stop-sign" | "stop" | "closed" => ("⛔", ""),
        "info" => ("ℹ", ""),
        "button_ok" | "checked" => ("✔", "=#43a35f"),
        "button_cancel" => ("✖", "=#e0453a"),
        "back" => ("⬅", ""),
        "forward" => ("➡", ""),
        "up" => ("⬆", ""),
        "down" => ("⬇", ""),
        "attach" => ("📎", ""),
        "ksmiletris" | "smiley-neutral" => ("🙂", ""),
        "smily_bad" => ("🙁", ""),
        "smiley-angry" => ("😠", ""),
        "bookmark" => ("★", "=#e8b400"),
        "wizard" => ("🪄", ""),
        "calendar" => ("📅", ""),
        "clock" | "clock2" | "hourglass" => ("⏰", ""),
        "password" => ("🔑", ""),
        "pencil" | "edit" => ("✏", ""),
        "Mail" | "kmail" => ("✉", ""),
        "gohome" => ("🏠", ""),
        "group" | "male1" | "male2" | "female1" | "female2" | "penguin" => ("👤", ""),
        "list" => ("☰", ""),
        "xmag" => ("🔍", ""),
        "bell" => ("🔔", ""),
        "launch" => ("🚀", ""),
        "broken-line" => ("〰", ""),
        "encrypted" => ("🔒", ""),
        "decrypted" => ("🔓", ""),
        "flag" => ("⚑", "=#e0453a"),
        "flag-blue" => ("⚑", "=#3b82d6"),
        "flag-green" => ("⚑", "=#43a35f"),
        "flag-orange" => ("⚑", "=#f08c2e"),
        "flag-pink" | "flag-black" | "flag-yellow" => ("⚑", ""),
        _ => ("◆", ""),
    };
    (sign.to_owned(), tint)
}

/// 用网页写的内容，只要文字；每一段一行。
fn prose(e: &El) -> String {
    let mut out = String::new();
    fn walk(e: &El, out: &mut String) {
        if matches!(&*e.name, "head" | "style" | "script") {
            return;
        }
        let block = matches!(
            &*e.name,
            "p" | "li" | "div" | "tr" | "br" | "h1" | "h2" | "h3" | "ul" | "ol" | "table"
        );
        if block && !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if e.is("li") {
            out.push_str("• ");
        }
        let words: Vec<&str> = e.text.split_whitespace().collect();
        if !words.is_empty() {
            if e.text.starts_with(char::is_whitespace)
                && !out.is_empty()
                && !out.ends_with(['\n', ' '])
            {
                out.push(' ');
            }
            out.push_str(&words.join(" "));
            if e.text.ends_with(char::is_whitespace) {
                out.push(' ');
            }
        }
        for k in &e.kids {
            walk(k, out);
        }
        if e.is("td") {
            out.push('\t');
        }
    }
    walk(e, &mut out);
    let lines: Vec<&str> = out
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    lines.join("\n")
}

fn free(root: &El) -> Option<Book> {
    if !root.is("map") {
        return None;
    }
    let mut sheet = Sheet::default();
    let mut lost = 0;
    let top = root.kid("node")?;
    sheet.root = free_topic(top, &mut sheet.links, &mut lost, 0);
    Some(Book { lost, ..one(sheet) })
}

fn free_topic(
    n: &El,
    links: &mut Vec<(String, String, String)>,
    lost: &mut usize,
    depth: usize,
) -> Topic {
    let mut t = Topic {
        id: n.at("ID").unwrap_or("").to_owned(),
        text: n
            .at("TEXT")
            .or(n.at("LOCALIZED_TEXT"))
            .unwrap_or("")
            .to_owned(),
        href: n.at("LINK").unwrap_or("").to_owned(),
        side: match n.at("POSITION").or(n.at("SIDE")) {
            Some("left" | "LEFT") => "l",
            Some("right" | "RIGHT") => "r",
            _ => "",
        },
        look: Look {
            fill: colour(n.at("BACKGROUND_COLOR")),
            ink: colour(n.at("COLOR")),
            shape: match n.at("STYLE") {
                Some("bubble") => "round",
                Some("fork") => "under",
                _ => "",
            },
            ..Look::default()
        },
        ..Topic::default()
    };
    for k in &n.kids {
        match &*k.name {
            "node" if depth < DEEPEST => t.kids.push(free_topic(k, links, lost, depth + 1)),
            "richcontent" => {
                let mut images = Vec::new();
                k.find_all("img", &mut images);
                *lost += images.len();
                let text = prose(k);
                match k.at("TYPE") {
                    Some("NODE") if !text.is_empty() => t.text = text,
                    Some("NODE") => {}
                    _ if t.note.is_empty() => t.note = text,
                    _ => {
                        t.note.push('\n');
                        t.note.push_str(&text);
                    }
                }
            }
            "font" => {
                t.look.bold = k.flag("BOLD");
                t.look.italic = k.flag("ITALIC") == Some(true);
                t.look.size = k.num("SIZE").unwrap_or(0.0) * 1.2;
            }
            "icon" => t.marks.push(builtin(k.at("BUILTIN").unwrap_or(""))),
            "edge" => t.look.line = colour(k.at("COLOR")),
            "arrowlink" => {
                let to = k.at("DESTINATION").unwrap_or("").to_owned();
                let text = k.at("MIDDLE_LABEL").unwrap_or("").to_owned();
                links.push((t.id.clone(), to, text));
            }
            "attribute" => {
                let of = |n: &str| k.at(n).unwrap_or("");
                t.labels.push(format!("{}: {}", of("NAME"), of("VALUE")));
            }
            _ => {}
        }
    }
    t
}

// --- MindNode ---

/// 属性列表：`canvas` 里有几张图，每张从 `mainNode` 起一层套一层。字是一小段 HTML。
fn node(v: &plist::Value) -> Option<Book> {
    let canvas = v.get("canvas").unwrap_or(v);
    let mut sheets: Vec<Sheet> = (canvas.get("mindMaps")?.list().iter())
        .filter_map(|m| {
            Some(Sheet {
                root: node_topic(m.get("mainNode")?, 0),
                ..Sheet::default()
            })
        })
        .collect();
    // 几张图在同一块画布上：都放在一页里。
    let mut first = sheets.drain(..1.min(sheets.len())).next()?;
    first.loose = sheets.into_iter().map(|s| s.root).collect();
    let links = canvas.get("crossConnections").map_or(&[][..], |c| c.list());
    for c in links {
        let plist::Value::Dict(all) = c else { continue };
        // 两头的号码叫什么，几个版本不一样。
        let end = |word: &str| {
            let own = |(k, v): &&(String, plist::Value)| {
                k.to_lowercase().contains(word) && v.text().is_some()
            };
            Some(all.iter().find(own)?.1.text()?.to_owned())
        };
        if let (Some(a), Some(b)) = (end("start"), end("end")) {
            first.links.push((a, b, node_text(c.get("title"))));
        }
    }
    Some(one(first))
}

fn node_text(v: Option<&plist::Value>) -> String {
    let v = v.and_then(|v| v.get("text").or(Some(v)));
    let html = v.and_then(plist::Value::text).unwrap_or("");
    crate::office::records::access::untagged(html)
}

fn node_topic(n: &plist::Value, depth: usize) -> Topic {
    use plist::Value;
    let kids = n.get("subnodes").map_or(&[][..], Value::list);
    let task = n
        .get("task")
        .and_then(|t| match t.get("state").unwrap_or(t) {
            Value::Int(i) => Some(*i),
            _ => None,
        });
    let marks = match task {
        Some(2) => vec![("☑".to_owned(), "")],
        Some(1) => vec![("☐".to_owned(), "")],
        _ => Vec::new(),
    };
    Topic {
        id: n
            .get("nodeID")
            .and_then(Value::text)
            .unwrap_or("")
            .to_owned(),
        text: node_text(n.get("title")),
        note: node_text(n.get("note")),
        marks,
        kids: match depth < DEEPEST {
            true => kids.iter().map(|k| node_topic(k, depth + 1)).collect(),
            false => Vec::new(),
        },
        ..Topic::default()
    }
}

// --- MindManager ---

fn manager(pkg: &Package) -> Option<Book> {
    let root = pkg.xml("Document.xml")?;
    let top = root.down("OneTopic/Topic")?;
    let (mut pictures, mut lost) = (Vec::new(), 0);
    let mut sheet = Sheet {
        root: manager_topic(top, pkg, &mut pictures, &mut lost, 0),
        ..Sheet::default()
    };
    // 不连着中心的几个。
    let loose = top.kid("FloatingTopics");
    let loose = loose.iter().flat_map(|l| l.all("Topic"));
    sheet.loose = loose
        .map(|t| manager_topic(t, pkg, &mut pictures, &mut lost, 1))
        .collect();
    let links = root.kid("Relationships");
    for l in links.iter().flat_map(|l| l.all("Relationship")) {
        let mut ends = Vec::new();
        l.find_all("ObjectReference", &mut ends);
        let mut ends = ends.iter().filter_map(|e| e.at("OIdRef"));
        if let (Some(a), Some(b)) = (ends.next(), ends.next()) {
            sheet
                .links
                .push((a.to_owned(), b.to_owned(), String::new()));
        }
    }
    Some(Book {
        pictures,
        lost,
        ..one(sheet)
    })
}

fn manager_topic(
    t: &El,
    pkg: &Package,
    pictures: &mut Vec<Vec<u8>>,
    lost: &mut usize,
    depth: usize,
) -> Topic {
    let text = t.kid("Text");
    let of = |e: Option<&El>, n: &str| e.and_then(|e| e.at(n)).unwrap_or("").to_owned();
    let font = text.and_then(|t| t.kid("Font"));
    // 颜色写成 `ffrrggbb`。
    let tint = |v: Option<&str>| {
        let v = v.unwrap_or("");
        let faint = v.starts_with("00");
        let v = v.get(v.len().saturating_sub(6)..).unwrap_or("");
        if v.len() == 6 && !faint {
            colour(Some(&format!("#{v}")))
        } else {
            String::new()
        }
    };
    let mut marks = Vec::new();
    let mut icons = Vec::new();
    if let Some(g) = t.kid("IconsGroup") {
        g.find_all("Icon", &mut icons);
    }
    for i in icons {
        let kind = i
            .at("IconType")
            .unwrap_or("")
            .rsplit(':')
            .next()
            .unwrap_or("");
        marks.push(match kind {
            _ if kind.starts_with("Flag") => (
                "⚑".to_owned(),
                match kind {
                    "FlagRed" => "=#e0453a",
                    "FlagGreen" => "=#43a35f",
                    "FlagBlue" => "=#3b82d6",
                    "FlagOrange" => "=#f08c2e",
                    "FlagYellow" => "=#e8b400",
                    "FlagPurple" => "=#8a5bd0",
                    _ => "",
                },
            ),
            _ if kind.starts_with("Smiley") => ("🙂".to_owned(), ""),
            _ if kind.starts_with("Arrow") => ("➡".to_owned(), ""),
            "QuestionMark" => ("❓".to_owned(), ""),
            "ExclamationMark" | "Emergency" | "StopSign" => ("❗".to_owned(), ""),
            "Bulb" | "LightBulb" => ("💡".to_owned(), ""),
            "Check" | "ThumbsUp" => ("✔".to_owned(), "=#43a35f"),
            "No" | "ThumbsDown" | "Cross" => ("✖".to_owned(), "=#e0453a"),
            _ => ("◆".to_owned(), ""),
        });
    }
    if let Some(p) = t.kid("Task").and_then(|k| k.at("TaskPriority")) {
        let n = p
            .rsplit(':')
            .next()
            .unwrap_or("")
            .trim_start_matches("Prio");
        marks.extend(mark(&format!("priority-{n}")));
    }
    // 图片在压缩包里，网址写成 `mmarch://bin/….bin`。
    let mut picture = None;
    if let Some(i) = t.kid("OneImage") {
        let at = i.find("Uri").map(|u| u.words()).unwrap_or_default();
        match pkg.read(at.trim().trim_start_matches("mmarch://")) {
            Some(b) => {
                let size = i.find("ImageSize");
                let n = |k: &str| size.and_then(|s| s.num(k)).unwrap_or(0.0) * 96.0 / 25.4;
                picture = Some((pictures.len(), n("Width"), n("Height")));
                pictures.push(b);
            }
            None => *lost += 1,
        }
    }
    let kids = t.kid("SubTopics").filter(|_| depth < DEEPEST);
    let kids = kids.iter().flat_map(|k| k.all("Topic"));
    let note = t.down("NotesGroup/NotesXhtmlData");
    Topic {
        id: t.at("OId").unwrap_or("").to_owned(),
        text: of(text, "PlainText"),
        kids: kids
            .map(|k| manager_topic(k, pkg, pictures, lost, depth + 1))
            .collect(),
        note: note.map_or_else(String::new, |n| match n.at("PreviewPlainText") {
            _ if !n.kids.is_empty() => prose(n),
            t => t.unwrap_or("").to_owned(),
        }),
        href: of(
            t.kid("Hyperlink")
                .or_else(|| t.down("HyperlinkGroup/Hyperlink")),
            "Url",
        ),
        marks,
        picture,
        look: Look {
            fill: tint(t.kid("Color").and_then(|c| c.at("FillColor"))),
            line: tint(t.kid("Color").and_then(|c| c.at("LineColor"))),
            ink: tint(font.and_then(|f| f.at("Color"))),
            size: font.and_then(|f| f.num("Size")).unwrap_or(0.0) * 1.2,
            bold: font.and_then(|f| f.flag("Bold")),
            italic: font.and_then(|f| f.flag("Italic")) == Some(true),
            ..Look::default()
        },
        ..Topic::default()
    }
}

// --- 百度脑图 ---

fn minder(v: &Value) -> Option<Book> {
    fn grow(v: &Value, depth: usize) -> Topic {
        let d = &v["data"];
        let text = |n: &str| d[n].as_str().unwrap_or("").to_owned();
        let kids = v["children"].as_array().filter(|_| depth < DEEPEST);
        let mut marks = Vec::new();
        if let Some(n) = d["priority"].as_u64().filter(|n| *n > 0) {
            marks.extend(mark(&format!("priority-{n}")));
        }
        if let Some(n) = d["progress"].as_u64().filter(|n| *n > 0) {
            let sign = match n {
                1 => "○",
                2..=3 => "◔",
                4..=6 => "◑",
                7..=8 => "◕",
                _ => "✔",
            };
            marks.push((sign.to_owned(), "=#43a35f"));
        }
        let labels = d["resource"].as_array().into_iter().flatten();
        Topic {
            id: text("id"),
            text: text("text"),
            note: text("note"),
            href: text("hyperlink"),
            labels: labels
                .filter_map(|l| l.as_str().map(str::to_owned))
                .collect(),
            marks,
            kids: kids
                .into_iter()
                .flatten()
                .map(|k| grow(k, depth + 1))
                .collect(),
            look: Look {
                fill: colour(d["background"].as_str()),
                ink: colour(d["color"].as_str()),
                size: d["font-size"].as_f64().unwrap_or(0.0),
                bold: d["font-weight"].as_str().map(|w| w == "bold"),
                italic: d["font-style"].as_str() == Some("italic"),
                ..Look::default()
            },
            ..Topic::default()
        }
    }
    let root = &v["root"];
    root["data"]["text"].as_str()?;
    let way = match v["template"].as_str() {
        Some("right" | "fish-bone") => Way::Right,
        Some("structure") => Way::Down,
        Some("filetree") => Way::Tree,
        _ => Way::Both,
    };
    Some(one(Sheet {
        root: grow(root, 0),
        way,
        ..Sheet::default()
    }))
}

// --- OPML、iThoughts、SimpleMind ---

fn outline(root: &El) -> Option<Book> {
    fn grow(o: &El, depth: usize) -> Topic {
        let of = |n: &str| o.at(n).unwrap_or("").to_owned();
        let link = ["url", "htmlUrl", "xmlUrl"]
            .iter()
            .map(|n| of(n))
            .find(|t| !t.is_empty());
        let text = if of("text").is_empty() {
            of("title")
        } else {
            of("text")
        };
        Topic {
            text,
            note: of("_note"),
            href: link.unwrap_or_default(),
            kids: match depth < DEEPEST {
                true => o.all("outline").map(|k| grow(k, depth + 1)).collect(),
                false => Vec::new(),
            },
            ..Topic::default()
        }
    }
    let body = root.kid("body").filter(|_| root.is("opml"))?;
    let title = root
        .down("head/title")
        .map(|t| t.words())
        .unwrap_or_default();
    let mut kids: Vec<Topic> = body.all("outline").map(|k| grow(k, 0)).collect();
    // 只有一条最上层的，它就是标题。
    let root = match kids.len() {
        1 if title.is_empty() || title == kids[0].text => kids.remove(0),
        _ => Topic {
            text: title,
            kids,
            ..Topic::default()
        },
    };
    Some(one(Sheet {
        root,
        way: Way::Tree,
        ..Sheet::default()
    }))
}

fn thoughts(pkg: &Package) -> Option<Book> {
    fn grow(t: &El, depth: usize) -> Topic {
        let of = |n: &str| t.at(n).unwrap_or("").to_owned();
        let kids = t.all("topic").filter(|_| depth < DEEPEST);
        Topic {
            id: of("uuid"),
            text: of("text"),
            note: of("note"),
            href: of("link"),
            kids: kids.map(|k| grow(k, depth + 1)).collect(),
            look: Look {
                fill: colour(
                    t.at("color")
                        .map(|c| format!("#{}", c.trim_start_matches('#')))
                        .as_deref(),
                ),
                ..Look::default()
            },
            ..Topic::default()
        }
    }
    let root = pkg.xml("mapdata.xml")?;
    let all = root.kid("topics")?;
    let mut tops: Vec<Topic> = all.all("topic").map(|t| grow(t, 0)).collect();
    if tops.is_empty() {
        return None;
    }
    Some(one(Sheet {
        root: tops.remove(0),
        loose: tops,
        ..Sheet::default()
    }))
}

fn simple(pkg: &Package) -> Option<Book> {
    let root = pkg.xml("document/mindmap.xml")?;
    let map = root.find("mindmap")?;
    let mut all = Vec::new();
    map.kid("topics")?.find_all("topic", &mut all);
    let mut under: HashMap<&str, Vec<&El>> = HashMap::new();
    for t in &all {
        under
            .entry(t.at("parent").unwrap_or("-1"))
            .or_default()
            .push(t);
    }
    fn grow(t: &El, under: &HashMap<&str, Vec<&El>>, depth: usize) -> Topic {
        let id = t.at("id").unwrap_or("");
        let kids = under.get(id).filter(|_| depth < DEEPEST && !id.is_empty());
        let words = |n: &str| t.kid(n).map(|e| e.words()).unwrap_or_default();
        Topic {
            id: id.to_owned(),
            // 换行写成 `\N`。
            text: t.at("text").unwrap_or("").replace("\\N", "\n"),
            note: words("note").replace("\\N", "\n"),
            href: t
                .kid("link")
                .and_then(|l| l.at("urllink"))
                .unwrap_or("")
                .to_owned(),
            kids: kids
                .into_iter()
                .flatten()
                .map(|k| grow(k, under, depth + 1))
                .collect(),
            ..Topic::default()
        }
    }
    let tops = under.get("-1")?;
    let mut tops: Vec<Topic> = tops.iter().map(|t| grow(t, &under, 0)).collect();
    let links = map.kid("relations");
    let links = links.iter().flat_map(|l| l.all("relation"));
    let end = |l: &El, n: &str| l.at(n).unwrap_or("").to_owned();
    let title = map
        .down("meta/title")
        .and_then(|t| t.at("text"))
        .unwrap_or("");
    Some(one(Sheet {
        title: title.to_owned(),
        root: tops.remove(0),
        loose: tops,
        links: links
            .map(|l| (end(l, "source"), end(l, "target"), String::new()))
            .collect(),
        ..Sheet::default()
    }))
}
