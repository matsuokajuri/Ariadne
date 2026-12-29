use super::*;

fn t(s: &str) -> SqlValue {
    SqlValue::Text(s.to_owned())
}

fn i(n: i64) -> SqlValue {
    SqlValue::Int(n)
}

fn part(k: u8, b: &[u8]) -> Vec<u8> {
    let mut o = vec![k << 3 | 2];
    let mut n = b.len();
    while n > 127 {
        o.push(n as u8 | 0x80);
        n >>= 7;
    }
    o.push(n as u8);
    o.extend(b);
    o
}

const NOTES: [(i64, i64, &str, i64, i64); 4] = [
    (
        30,
        1,
        "犬\u{1f} 犬[いぬ]\u{1f}<img src=\"a b.png\">[sound:x.mp3]",
        7,
        0,
    ),
    (31, 1, "猫\u{1f}\u{1f}\\(x^2\\)", 7, 1),
    (32, 2, "The {{c1::sun::star}} is {{c2::hot}}.\u{1f}", 5, 1),
    (33, 3, "only\u{1f}fields", 9, 0),
];

fn notes() -> Rows {
    let one =
        |n: &(i64, i64, &str, i64, i64)| vec![i(n.0), i(n.1), t(" tag "), t(n.2), i(n.3), i(n.4)];
    NOTES.iter().map(one).collect()
}

fn old() -> Book {
    let models = r#"{
"1":{"id":"1","name":"Words","type":0,"css":".card{color:red;background:url('_f.png')}</style>",
 "flds":[{"name":"Word"},{"name":"Reading"},{"name":"More"}],
 "tmpls":[{"ord":0,"name":"Read","qfmt":"{{Word}}","afmt":"{{FrontSide}}<hr id=answer>{{furigana:Reading}}{{#More}}<p>{{More}}</p>{{/More}}{{^More}}none{{/More}}"},
          {"ord":1,"name":"Say","qfmt":"{{#Reading}}R{{/Reading}}Q {{type:Word}}","afmt":"{{Word}} {{More}} {{Nope}}"}]},
"2":{"id":2,"name":"Cloze","type":1,"css":"","flds":[{"name":"Text"},{"name":"Extra"}],
 "tmpls":[{"ord":0,"name":"Cloze","qfmt":"{{cloze:Text}}","afmt":"{{cloze:Text}}<br>{{Extra}}"}]},
"3":{"id":3,"name":"Script","type":0,"css":"","flds":[{"name":"A"},{"name":"B"}],
 "tmpls":[{"ord":0,"name":"x","qfmt":"<div id=q></div>","afmt":"<div id=q></div><script>show('{{A}}')</script>"}]}}"#;
    let decks = r#"{"5":{"id":5,"name":"Sky"},"7":{"id":7,"name":"Japanese::Animals"},"9":{"id":9,"name":"Japanese::Zoo"}}"#;
    let ask = |sql: &str| {
        Ok(match sql {
            s if s.contains("sqlite_master") => vec![vec![t("col")], vec![t("notes")]],
            s if s.contains("models") => vec![vec![t(models), t(decks)]],
            s if s.contains("count(*)") => vec![vec![i(6)]],
            s if s.contains("flds") => notes(),
            s => panic!("{s}"),
        })
    };
    read(&ask).unwrap()
}

#[test]
fn small_words() {
    assert_eq!(
        card::parts(),
        [
            "(日本語|にほんご)を <b>(話|はな)す",
            "[sound:a.mp3](犬|いぬ)",
            "a <1:b <2:c:h>:> {{c3:x}} {{c4::",
            "x\ny &",
        ]
    );
}

#[test]
fn cards_are_set() {
    let book = old();
    assert_eq!(
        book.notes.iter().map(|n| n.id).collect::<Vec<_>>(),
        [30, 31, 33, 32]
    );
    let png = crate::office::png(&crate::pixels::Rgba {
        w: 1,
        h: 1,
        data: vec![255; 4],
    })
    .unwrap();
    let find = |n: &str| matches!(n, "a b.png" | "_f.png").then(|| png.clone());
    let (pages, told) = pages(&book, &find);
    assert_eq!(told.len(), 1, "{told:?}");
    let titles: Vec<_> = pages.iter().map(|p| p.titles.clone()).collect();
    let said = |s: &str, d: u32| (s.to_owned(), d);
    assert_eq!(
        titles,
        [
            vec![said("Japanese", 0), said("Animals", 1)],
            vec![said("Zoo", 1)],
            vec![said("Sky", 0)],
        ]
    );
    let one = &pages[0].html;
    let has = |s: &str| assert!(one.contains(s), "{s}\n{one}");
    has(
        "<div class=\"card card1\">犬<hr id=answer><ruby>犬<rt>いぬ</rt></ruby><p><img src=\"p0\">",
    );
    has("♪ x.mp3");
    has("url(data:image/png;base64,");
    has("<\\/style>");
    // 第二条笔记的头一张卡片是第二种。
    has("<div class=\"card card2\">");
    has("<math");
    has("{{Nope}}");
    assert!(!one.contains("[sound:"));
    assert_eq!(pages[0].files, [png]);
    // 内容全靠脚本写的，照字段列出来。
    let two = &pages[1].html;
    assert!(
        two.contains("<b>A</b>only") && two.contains("<b>B</b>fields"),
        "{two}"
    );
    let three = &pages[2].html;
    assert_eq!(
        three
            .matches("The <span class=\"cloze\">sun</span> is")
            .count(),
        1,
        "{three}"
    );
    let facts = about(&book);
    assert_eq!(facts.rows[0].1, "3");
    assert_eq!(facts.rows[2].1, "6");
}

#[test]
fn a_table_of_notes() {
    let (_, list, _) = table(&old());
    let names: Vec<_> = list.iter().map(|l| l.0.as_str()).collect();
    assert_eq!(names, ["Words", "Cloze", "Script"]);
    let rows = list[1].1.read(0, 9, 0..4, false);
    let rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|r| r.into_iter().map(|d| d.text).collect())
        .collect();
    assert_eq!(rows, [["The sun is hot.", "", "tag", "Sky"]]);
}

#[test]
fn the_newer_kind() {
    let kind = [&[1 << 3, 1][..], &part(3, b".card{}")].concat();
    let form = [
        part(1, "{{cloze:文字}}".as_bytes()),
        part(2, "{{cloze:文字}}!".as_bytes()),
    ]
    .concat();
    let ask = |sql: &str| {
        Ok(match sql {
            s if s.contains("sqlite_master") => vec![vec![t("notetypes")]],
            s if s.contains("FROM notetypes") => {
                vec![vec![i(2), t("填空"), SqlValue::Blob(kind.clone())]]
            }
            s if s.contains("FROM fields") => vec![vec![i(2), t("文字")], vec![i(2), t("备注")]],
            s if s.contains("FROM templates") => {
                vec![vec![i(2), i(0), t("卡片"), SqlValue::Blob(form.clone())]]
            }
            s if s.contains("FROM decks") => vec![vec![i(5), t("天\u{1f}地")]],
            s if s.contains("count(*)") => vec![vec![i(2)]],
            s if s.contains("flds") => vec![notes().remove(2)],
            s => panic!("{s}"),
        })
    };
    let book = read(&ask).unwrap();
    assert!(book.kinds[&2].cloze);
    assert_eq!(book.decks[&5], "天::地");
    let (pages, _) = pages(&book, &|_| None);
    assert!(pages[0].html.contains("<span class=\"cloze\">hot</span>.!"));
    // 图片的名单：老的是 JSON，新的也是压缩过的 protobuf。
    let zip = specular_office::fixture::zip(&[("media", br#"{"0":"a.png","1":"b.mp3"}"#)]);
    let list = media(&Package::open(zip).unwrap());
    assert_eq!(list["b.mp3"], ("1".to_owned(), false));
}

#[test]
fn odd_templates_end() {
    let mut book = old();
    for form in [
        "{{#Word}}{{#Word}}x{{/Word}}",
        "{{",
        "{{}}",
        "{{#}}{{/}}",
        "{{^Word}}",
        "{{/Word}}{{cloze:Word}}",
        "<img src=><img src='x><img",
        "\\(\\frac\\)[latex]",
        "[sound:",
        "{{:::Word}}",
    ] {
        let k = book.kinds.get_mut(&1).unwrap();
        k.forms = vec![(0, String::new(), [form.to_owned(), form.to_owned()])];
        assert!(!pages(&book, &|_| None).0.is_empty());
    }
}
