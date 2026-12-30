//! Anki 的牌组（`.apkg`、`.colpkg`）：一个包，里面是 SQLite 数据库和图片、录音。
//!
//! 每条笔记照它的卡片模板排成翻开后的样子，按牌组分开。笔记很多的，和没有 Edge 的，列成表。

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::sync::Arc;

use serde_json::Value;
use specular_core::Source;
use specular_decode::{DecodeError, Session};
use specular_sandbox::{Host, SqlLimits, SqlSource, SqlValue};

use super::orc::{Item, Proto};
use super::{Datum, Records, extent, pairs};
use crate::facts::{self, Facts};
use crate::mail::Page;
use crate::office::xml::{Package, escape};
use card::{Desk, set};

mod card;

/// 一种笔记：有哪些字段，卡片的正面、反面怎么写。
#[derive(Debug, Default)]
struct Kind {
    name: String,
    css: String,
    cloze: bool,
    fields: Vec<String>,
    /// 第几种卡片、名字、正面、反面。
    forms: Vec<(i64, String, [String; 2])>,
}

#[derive(Debug, Default)]
struct Note {
    id: i64,
    kind: i64,
    deck: i64,
    /// 头一张卡片是哪一种。
    form: i64,
    tags: String,
    fields: Vec<String>,
}

#[derive(Debug, Default)]
struct Book {
    kinds: BTreeMap<i64, Kind>,
    /// 名字里一层一层用 `::` 隔开。
    decks: BTreeMap<i64, String>,
    notes: Vec<Note>,
    cards: i64,
}

/// 多过这些就列成表。
const PRINTED: usize = 5000;
/// 一份网页里排几条。
const TOGETHER: usize = 150;
const MOST: usize = 1_000_000;
/// 一次取几条。
const TAKE: i64 = 20_000;
/// 解开之后的数据库、一个图片最多多大。
const LARGE: usize = 2 << 30;
const PICTURE: usize = 256 << 20;

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>, DecodeError>> {
    let pack = Package::open(source.bytes().to_vec())?;
    let db = collection(&pack)?;
    Some(whole(source, &pack, db))
}

/// 新的包里也放着老格式的，只有一张请人更新软件的卡片，所以从新的找起。
fn collection(pack: &Package) -> Option<Result<Vec<u8>, DecodeError>> {
    if let Some(b) = pack.read("collection.anki21b") {
        let b = specular_gis::codec::zstd(&b, LARGE);
        return Some(b.map_err(DecodeError::Malformed));
    }
    let old = ["collection.anki21", "collection.anki2"];
    old.iter()
        .find_map(|n| pack.read(n))
        .map(|b| Ok(b.to_vec()))
}

fn whole(
    source: &Arc<Source>,
    pack: &Package,
    db: Result<Vec<u8>, DecodeError>,
) -> Result<Arc<dyn Session>, DecodeError> {
    let db = SqlSource::from_bytes(&db?).map_err(|e| super::sqlite::wrong(&e))?;
    let ask = |sql: &str| {
        let limits = SqlLimits {
            millis: 60_000,
            max_bytes: 512 << 20,
            ..SqlLimits::default()
        };
        let rows = Host::global().sql_query(&db, sql, &[], limits);
        rows.map(specular_sandbox::SqlRows::into_rows)
            .map_err(|e| super::sqlite::wrong(&e))
    };
    let book = read(&ask)?;
    let much = book.notes.len() > PRINTED;
    if much || !crate::web::ready() {
        let (what, list, mut torn) = table(&book);
        torn.push(match much {
            true => t!("笔记较多，以表格显示，不显示卡片样式和图片").to_owned(),
            false => t!("无法使用 Microsoft Edge 排版，以表格显示").to_owned(),
        });
        return super::given(source, (what, list, torn));
    }
    let store = media(pack);
    let find = |name: &str| {
        let (file, packed) = store.get(name)?;
        let b = pack.read(file)?;
        match packed {
            true => specular_gis::codec::zstd(&b, PICTURE).ok(),
            false => Some(b.to_vec()),
        }
    };
    let (pages, told) = pages(&book, &find);
    facts::put(source, about(&book));
    crate::mail::print(source, &pages, told)
}

/// 图片叫什么、在包里是哪个文件、是不是另外压缩过。
type Media = HashMap<String, (String, bool)>;

fn media(pack: &Package) -> Media {
    let Some(list) = pack.read("media") else {
        return Media::new();
    };
    if let Ok(Value::Object(all)) = serde_json::from_slice(&list) {
        let one = |(k, v): (String, Value)| Some((v.as_str()?.to_owned(), (k, false)));
        return all.into_iter().filter_map(one).collect();
    }
    let Ok(list) = specular_gis::codec::zstd(&list, PICTURE) else {
        return Media::new();
    };
    let mut out = Media::new();
    let entries = Proto(&list).filter_map(|(k, v)| match (k, v) {
        (1, Item::Bytes(b)) => Some(b),
        _ => None,
    });
    for (i, e) in entries.enumerate() {
        let (mut name, mut at) = (String::new(), i as u64);
        for f in Proto(e) {
            match f {
                (1, Item::Bytes(b)) => name = String::from_utf8_lossy(b).into_owned(),
                (255, Item::Int(n)) => at = n,
                _ => {}
            }
        }
        out.insert(name, (at.to_string(), true));
    }
    out
}

type Rows = Vec<Vec<SqlValue>>;

fn text(v: Option<&SqlValue>) -> String {
    v.and_then(SqlValue::to_text).unwrap_or_default()
}

fn read(ask: &dyn Fn(&str) -> Result<Rows, DecodeError>) -> Result<Book, DecodeError> {
    let mut book = Book::default();
    let tables = ask("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let new = tables.iter().any(|r| text(r.first()) == "notetypes");
    if new {
        named(ask, &mut book)?;
    } else {
        let row = ask("SELECT models, decks FROM col LIMIT 1")?;
        let row = row.first().ok_or_else(crate::broken)?;
        let json = |i: usize| serde_json::from_str(&text(row.get(i))).unwrap_or(Value::Null);
        written(&json(0), &json(1), &mut book);
    }
    let one = |sql: &str| Ok::<_, DecodeError>(ask(sql)?.first().and_then(|r| r[0].as_i64()));
    book.cards = one("SELECT count(*) FROM cards")?.unwrap_or(0);
    let mut last = i64::MIN;
    loop {
        let rows = ask(&format!(
            "SELECT id, mid, tags, flds, \
             (SELECT CASE WHEN odid != 0 THEN odid ELSE did END FROM cards WHERE nid = notes.id ORDER BY ord LIMIT 1), \
             (SELECT min(ord) FROM cards WHERE nid = notes.id) \
             FROM notes WHERE id > {last} ORDER BY id LIMIT {TAKE}"
        ))?;
        let whole = rows.len() as i64 == TAKE;
        for r in rows {
            let int = |i: usize| r.get(i).and_then(SqlValue::as_i64);
            last = int(0).unwrap_or(i64::MAX);
            let fields = text(r.get(3));
            book.notes.push(Note {
                id: last,
                kind: int(1).unwrap_or(0),
                deck: int(4).unwrap_or(0),
                form: int(5).unwrap_or(0),
                tags: text(r.get(2)).trim().to_owned(),
                fields: fields.split('\u{1f}').map(str::to_owned).collect(),
            });
        }
        if !whole || last == i64::MAX || book.notes.len() >= MOST {
            break;
        }
    }
    // 按牌组排，同一个牌组里先加的在前。
    let decks = &book.decks;
    let place = |n: &Note| (decks.get(&n.deck).map(|d| d.to_lowercase()), n.deck, n.id);
    book.notes.sort_by_cached_key(place);
    Ok(book)
}

/// 老写法：笔记类型和牌组各是一段 JSON。
fn written(models: &Value, decks: &Value, book: &mut Book) {
    let key = |k: &String, v: &Value| v["id"].as_i64().or(k.parse().ok()).unwrap_or(0);
    let say = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    for (k, m) in models.as_object().into_iter().flatten() {
        let list = |n: &str| m[n].as_array().map_or(&[][..], Vec::as_slice);
        let forms = list("tmpls").iter().enumerate();
        book.kinds.insert(
            // 里面写的编号可能是文字，外面的一定对。
            k.parse().unwrap_or_else(|_| key(k, m)),
            Kind {
                name: say(&m["name"]),
                css: say(&m["css"]),
                cloze: m["type"].as_i64() == Some(1),
                fields: list("flds").iter().map(|f| say(&f["name"])).collect(),
                forms: forms
                    .map(|(i, t)| {
                        let ord = t["ord"].as_i64().unwrap_or(i as i64);
                        (ord, say(&t["name"]), [say(&t["qfmt"]), say(&t["afmt"])])
                    })
                    .collect(),
            },
        );
    }
    for (k, d) in decks.as_object().into_iter().flatten() {
        book.decks.insert(key(k, d), say(&d["name"]));
    }
}

/// 新写法：各有一张表，样子写成一串二进制。
fn named(
    ask: &dyn Fn(&str) -> Result<Rows, DecodeError>,
    book: &mut Book,
) -> Result<(), DecodeError> {
    let blob = |v: Option<&SqlValue>| match v {
        Some(SqlValue::Blob(b)) => b.clone(),
        _ => Vec::new(),
    };
    let int = |v: Option<&SqlValue>| v.and_then(SqlValue::as_i64).unwrap_or(0);
    for r in ask("SELECT id, name, config FROM notetypes")? {
        let mut k = Kind {
            name: text(r.get(1)),
            ..Kind::default()
        };
        for f in Proto(&blob(r.get(2))) {
            match f {
                (1, Item::Int(n)) => k.cloze = n == 1,
                (3, Item::Bytes(b)) => k.css = String::from_utf8_lossy(b).into_owned(),
                _ => {}
            }
        }
        book.kinds.insert(int(r.first()), k);
    }
    for r in ask("SELECT ntid, name FROM fields ORDER BY ntid, ord")? {
        if let Some(k) = book.kinds.get_mut(&int(r.first())) {
            k.fields.push(text(r.get(1)));
        }
    }
    for r in ask("SELECT ntid, ord, name, config FROM templates ORDER BY ntid, ord")? {
        let mut sides = [String::new(), String::new()];
        for f in Proto(&blob(r.get(3))) {
            if let (n @ 1..=2, Item::Bytes(b)) = f {
                sides[n as usize - 1] = String::from_utf8_lossy(b).into_owned();
            }
        }
        if let Some(k) = book.kinds.get_mut(&int(r.first())) {
            k.forms.push((int(r.get(1)), text(r.get(2)), sides));
        }
    }
    for r in ask("SELECT id, name FROM decks")? {
        let name = text(r.get(1)).replace('\u{1f}', "::");
        book.decks.insert(int(r.first()), name);
    }
    Ok(())
}

fn about(book: &Book) -> Facts {
    let mut decks: Vec<i64> = book.notes.iter().map(|n| n.deck).collect();
    decks.dedup();
    let count = |n: usize| ariadne_lang::grouped(n as u64);
    Facts {
        title: t!("牌组").to_owned(),
        rows: vec![
            (t!("牌组").to_owned(), count(decks.len())),
            (t!("笔记").to_owned(), count(book.notes.len())),
            (t!("卡片").to_owned(), count(book.cards as usize)),
        ],
    }
}

/// 一种笔记一张表。
fn table(book: &Book) -> super::Whole {
    let mut list: Vec<(String, Box<dyn Records>)> = Vec::new();
    let mut wide = 0;
    for (id, k) in &book.kinds {
        let mine = book.notes.iter().filter(|n| n.kind == *id);
        let row = |n: &Note| {
            let mut row: Vec<Datum> = (0..k.fields.len())
                .map(|i| Datum::text(card::plain(n.fields.get(i).map_or("", String::as_str))))
                .collect();
            row.push(Datum::text(n.tags.clone()));
            row.push(Datum::faint(
                book.decks.get(&n.deck).cloned().unwrap_or_default(),
            ));
            row
        };
        let rows: Vec<_> = mine.map(row).collect();
        if rows.is_empty() {
            continue;
        }
        let mut heads = k.fields.clone();
        heads.extend([t!("标签"), t!("牌组")].map(str::to_owned));
        wide = wide.max(heads.len());
        list.push((k.name.clone(), Box::new(pairs::Flat { heads, rows })));
    }
    (extent("Anki", book.notes.len(), wide), list, Vec::new())
}

const STYLE: &str = include_str!("anki.css");

/// 一个牌组起头时把名字写上；换了牌组、换了笔记类型就另起一份网页。
fn pages(book: &Book, find: &dyn Fn(&str) -> Option<Vec<u8>>) -> (Vec<Page>, Vec<String>) {
    let mut out: Vec<Page> = Vec::new();
    let mut desk = Desk::new(find);
    let nothing = Kind::default();
    let mut path: Vec<&str> = Vec::new();
    let mut last = None;
    let mut from = 0;
    while let Some(n) = book.notes.get(from) {
        let same = |m: &&Note| (m.deck, m.kind) == (n.deck, n.kind);
        let group = book.notes[from..].iter().take(TOGETHER).take_while(same);
        let count = group.clone().count();
        let kind = book.kinds.get(&n.kind).unwrap_or(&nothing);
        let deck = book.decks.get(&n.deck).map_or("", String::as_str);
        let (mut titles, mut body) = (Vec::new(), String::new());
        if last.replace(n.deck) != Some(n.deck) {
            let now: Vec<&str> = deck.split("::").collect();
            let kept = path.iter().zip(&now).take_while(|(a, b)| a == b).count();
            for (depth, name) in now.iter().enumerate().skip(kept.min(now.len() - 1)) {
                titles.push(((*name).to_owned(), depth as u32));
            }
            let _ = write!(
                body,
                "<h1 class=\"ariadne-deck\">{}</h1>",
                escape(&now.join(" › "))
            );
            path = now;
        }
        for n in group {
            let inner = set(kind, n, deck, &mut desk);
            let _ = write!(
                body,
                "<div class=\"ariadne-note\"><div class=\"card card{}\">{inner}</div></div>",
                n.form + 1
            );
        }
        let css = desk.style(&kind.css);
        let html = format!(
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>{STYLE}</style><style>{css}</style></head><body>{body}</body></html>"
        );
        out.push(Page {
            html,
            titles,
            files: desk.take(),
            ..Page::default()
        });
        from += count;
    }
    if out.is_empty() {
        out.push(Page {
            html: format!("<!DOCTYPE html><p>{}</p>", escape(t!("牌组为空"))),
            titles: Vec::new(),
            ..Page::default()
        });
    }
    (out, desk.told())
}

#[cfg(test)]
mod tests;
