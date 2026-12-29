use super::*;

/// 一份文字排成的网页，和照原文写的有几处、缺几个文件。
fn made(kind: Kind, text: &str) -> (String, usize, usize) {
    let mut tex = Tex::default();
    let none = |_: &str| None;
    let near = |rel: &str| (rel == "part.txt").then(|| "Included *part*\n".to_owned());
    let mut desk = Desk {
        w: Writer::new(&none, Formulas::Source, &mut tex),
        near: &near,
        raw: 0,
        lost: 0,
    };
    let html = body(kind, text, &mut desk);
    (html, desk.raw, desk.lost)
}

fn has(html: &str, all: &[&str]) {
    for w in all {
        assert!(html.contains(w), "缺 {w}\n{html}");
    }
}

/// 开了的都关上了，次序也对。
fn sound(html: &str) {
    let mut open: Vec<&str> = Vec::new();
    for part in html.split('<').skip(1) {
        let Some((tag, _)) = part.split_once('>') else {
            panic!("没有收尾：{part}");
        };
        if tag.ends_with('/') || tag.starts_with(['!', '?']) {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(open.pop(), Some(name), "{html}");
            continue;
        }
        let name = tag.split(char::is_whitespace).next().unwrap_or("");
        if !matches!(name, "br" | "hr" | "img" | "col" | "input") {
            open.push(name);
        }
    }
    assert!(open.is_empty(), "{open:?}\n{html}");
}

#[test]
fn samples_come_out_whole() {
    for (kind, text, raw, lost) in [
        (Kind::Rst, include_str!("samples/guide.rst"), 1, 0),
        (Kind::Adoc, include_str!("samples/guide.adoc"), 0, 0),
        (Kind::Org, include_str!("samples/guide.org"), 1, 0),
        (Kind::Textile, include_str!("samples/guide.textile"), 0, 0),
        (Kind::Wiki, include_str!("samples/guide.wiki"), 1, 0),
        (Kind::Pod, include_str!("samples/guide.pod"), 0, 0),
    ] {
        let (html, r, l) = made(kind, text);
        sound(&html);
        assert_eq!((r, l), (raw, lost), "{kind:?}\n{html}");
        assert!(!html.contains("never shown"), "{html}");
        has(&html, &["Field", "<li>", "<h2>"]);
    }
}

#[test]
fn restructured_text() {
    let (html, ..) = made(Kind::Rst, include_str!("samples/guide.rst"));
    has(
        &html,
        &[
            "<b>strong</b>",
            "<em>emphasis</em>",
            "<em>the logo</em>",
            "href=\"https://example.com/a_b\"",
            "href=\"https://example.org/\"",
            "colspan=\"2\"",
            "Mind the gap.",
            "&lt;raw&gt;",
            "<dt>",
        ],
    );
}

#[test]
fn ascii_doc() {
    let (html, ..) = made(Kind::Adoc, include_str!("samples/guide.adoc"));
    has(
        &html,
        &[
            "A Widget is <b>strong</b>, <em>slanted</em>, <code>mono</code>, <mark>marked</mark>",
            "H<sub>2</sub>O and x<sup>2</sup>",
            "“nothing”",
            "©",
            "href=\"https://example.com\"",
            "joined paragraph",
            "☑",
            "<dt>",
            "shown when set",
            "colspan=\"2\"",
            "\\sqrt{4}",
            "\\frac{n(n+1)}{2}",
            "Somebody, A book",
            "<kbd>Ctrl</kbd>+<kbd>C</kbd>",
            "a, b",
        ],
    );
    let (html, _, lost) = made(Kind::Adoc, "include::part.txt[]\n\ninclude::gone.txt[]\n");
    has(&html, &["Included <b>part</b>"]);
    assert_eq!(lost, 1);
}

#[test]
fn org_mode() {
    let (html, ..) = made(Kind::Org, include_str!("samples/guide.org"));
    has(
        &html,
        &[
            "<b>strong</b>, <em>slanted</em>, <u>under</u>, <s>gone</s>, <code>code</code>",
            "<code>kept *so*</code>",
            "H<sub>2</sub>O",
            "x<sup>2</sup>",
            "α",
            "href=\"https://example.com/page\"",
            "work · home",
            "☑ two",
            "<td align=\"right\">20</td>",
            "<blockquote>",
            "fixed &lt;width&gt;",
        ],
    );
    assert!(!html.contains("Hidden"));
}

#[test]
fn textile() {
    let (html, ..) = made(Kind::Textile, include_str!("samples/guide.textile"));
    has(
        &html,
        &[
            "<strong>strong</strong>, <em>slanted</em>, <code>code</code>",
            "<del>gone</del>, <ins>new</ins>",
            "href=\"https://example.com/a_(b)\"",
            "# still code",
            "color:red",
            "H<sub>2</sub>O, x<sup>2</sup>",
            "<th>",
            "colspan=\"2\"",
        ],
    );
}

#[test]
fn media_wiki() {
    let (html, ..) = made(Kind::Wiki, include_str!("samples/guide.wiki"));
    has(
        &html,
        &[
            "<b>Field guide</b> is a <i>sample</i>",
            "<b><i>both</i></b>",
            "'''kept'''",
            "wordss",
            "href=\"https://example.org\"",
            "<dt>Term</dt>",
            "<caption>Prices</caption>",
            "colspan=\"2\"",
            "|size=3}}",
            "fixed <i>width</i>",
        ],
    );
    assert_eq!(html.matches("[1]").count(), 3, "{html}");
    assert!(!html.contains("Category"));
}

#[test]
fn plain_old_documentation() {
    let (html, ..) = made(Kind::Pod, include_str!("samples/guide.pod"));
    has(
        &html,
        &[
            "<b>strong</b>, <em>slanted</em>, <code>$a &lt;=&gt; $b</code>",
            "&lt;tag&gt;",
            "href=\"https://example.com/\"",
            "<dt><code>new</code></dt>",
            "As <b>HTML</b>",
        ],
    );
    assert!(!html.contains("$never"));
}

/// 截断的、嵌得很深的、乱写的，都不能停住，也不能崩。
#[test]
fn broken_texts_are_harmless() {
    let all = [
        (Kind::Rst, include_str!("samples/guide.rst")),
        (Kind::Adoc, include_str!("samples/guide.adoc")),
        (Kind::Org, include_str!("samples/guide.org")),
        (Kind::Textile, include_str!("samples/guide.textile")),
        (Kind::Wiki, include_str!("samples/guide.wiki")),
        (Kind::Pod, include_str!("samples/guide.pod")),
    ];
    let signs = [
        "*",
        "**",
        "_",
        "`",
        "[",
        "[[",
        "{{",
        "{|",
        "|",
        "||",
        "+",
        "::",
        ":",
        "\"",
        "''",
        "'''",
        "=",
        "<",
        "<<",
        "\n",
        "\n\n",
        " ",
        "  ",
        "-",
        "#",
        "!",
        "^",
        "~",
        "\u{301}",
        "字",
        "a",
        "1.",
        "|===\n",
        "----\n",
        ".. ",
        "=over\n\n",
        "=item\n\n",
        "#+begin_src\n",
        "\\",
        "$",
        "@",
        "(",
    ];
    for (kind, text) in all {
        for n in (0..text.len())
            .step_by(37)
            .filter(|n| text.is_char_boundary(*n))
        {
            for part in [&text[..n], &text[n..]] {
                let html = made(kind, part).0;
                // 别的几种里可以直接写网页，截断了自然不成对。
                if matches!(kind, Kind::Rst | Kind::Org) {
                    sound(&html);
                }
            }
        }
        let mut seed = 7u32;
        for _ in 0..400 {
            let mut own = String::new();
            for _ in 0..60 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                own.push_str(signs[(seed >> 16) as usize % signs.len()]);
            }
            sound(&made(kind, &own).0);
        }
        for s in [
            "*",
            "[",
            "[[",
            "{{",
            "''",
            "<b>",
            "- ",
            "* ",
            "> ",
            "{|\n|",
            "=over\n\n",
            "a<",
        ] {
            made(kind, &s.repeat(4000));
        }
    }
}
