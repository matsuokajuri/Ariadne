use super::*;

/// 一份文字排成的网页，和照原文写的有几处、缺几个文件。
fn made(kind: Kind, text: &str) -> (String, usize, usize) {
    let mut tex = Tex::default();
    let none = |_: &str| None;
    let near = |rel: &str| (rel == "part.txt").then(|| "Included *part*\n".to_owned());
    let mut desk = Desk {
        w: Writer::new(&none, Formulas::Source, &mut tex),
        near: &near,
        there: &|rel| rel == "../man3/open.3",
        raw: 0,
        lost: 0,
        odd: 0,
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
pub(super) fn sound(html: &str) {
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
        (Kind::Man, include_str!("samples/guide.1"), 1, 0),
        (Kind::Man, include_str!("samples/guide.3"), 0, 0),
    ] {
        let (html, r, l) = made(kind, text);
        sound(&html);
        assert_eq!((r, l), (raw, lost), "{kind:?}\n{html}");
        assert!(!html.contains("never shown"), "{html}");
        has(&html, &["Field", "<li>", "<h2>"]);
    }
}

#[test]
fn manual_pages() {
    let (html, ..) = made(Kind::Man, include_str!("samples/guide.1"));
    has(
        &html,
        &[
            "<h1>GUIDE(1)</h1>\n<p>Field Tools Manual</p>",
            "<b>guide</b> [<b>-v</b>] [<b>-o</b> <em>file</em>] <em>name</em>...<br/>",
            "'quotes', a dash -- here, \u{a9} 2024, caf\u{e9}, nai\u{308}ve, x<sup>2</sup>",
            "<b>bold</b>, <em>lean </em><b>both</b><em> words</em>. See",
            "<a class=\"link\" href=\"beside:../man3/open.3\"><b>open</b>(3)</a>",
            "<b>absent</b>(3), or <a class=\"link\" href=\"https://example.com/a_b\">",
            "word and word again (2) <b>more</b></p>",
            "Joined-up words. <a class=\"link\" href=\"https://example.org/\">the site</a>.",
            "<a class=\"link\" href=\"mailto:someone@example.org\">someone@example.org</a>",
            "<dt><b>-v</b>, <b>--verbose</b></dt><dd>Say more.</dd>",
            "<p>A second paragraph.</p>\n<ul><li>one",
            "<dt><b>-a</b></dt><dt><b>--all</b></dt><dd>Everything.</dd>",
            "<ol><li value=\"1\">first",
            "<pre>if (a &lt; b)\n        return\u{a0}\\;</pre>",
            "<ul><li>from another tool",
            "<pre>  verbatim line</pre>",
            "<th><b>Field</b></th><th colspan=\"2\"",
            "rowspan=\"2\"><b>long</b> cell</td>",
            "Compared. Counted.",
            "Field 2.1 \u{b7} 2024-06-07",
        ],
    );
    let (html, ..) = made(Kind::Man, include_str!("samples/guide.3"));
    has(
        &html,
        &[
            "<h1>GUIDE(3)</h1>\n<p>Library Functions Manual</p>",
            "<b>guide</b>, <b>guide_open</b> \u{2013} find the way",
            "Standard C Library (libc, -lc)",
            "<b>#include &lt;guide.h&gt;</b><br/>",
            "<em>int</em><br/><b>guide</b>(<em>const char *path</em>, <em>int flags</em>);<br/>",
            "<b>guide_open</b>(<em>const char *path</em>, <em>size_t len</em>);<br/>",
            "<b>guide</b> [<b>-abc</b>] [<b>-o</b> <em>file</em>] <em>file</em> ...",
            "The <b>guide</b> utility reads <em>/etc/guide.conf</em>, then",
            "\u{201c}<code>quoted</code>\u{201d} words (see <a class=\"link\"",
            "open(3)</a>).",
            "<b>--long</b>=<em>value</em> and [<b>-x</b>].",
            "<dt><b>-a</b>, <b>--all</b></dt><dd><p>Everything:</p>",
            "<ul><li>one\n</li>\n<li>two\n</li>\n</ul>",
            "<dt><b>-s</b> <em>size</em></dt><dd>Of that size.</dd>",
            "<ol><li>first",
            "<tr><td><b>Name</b></td><td><b>Value</b></td></tr>",
            "<pre>int main(void);\n        x &lt; y</pre>",
            "The <b>guide</b>() function returns the value 0",
            "[<code>ENOENT</code>]",
            "utility exits 0 on success, and &gt;0",
            "A. Writer and B. Other, \u{201c}A Paper\u{201d}, <em>Journal</em>, 1999.",
            "IEEE Std 1003.1-2008",
            "4.4BSD and FreeBSD 5.0. Someone &lt;",
            "href=\"https://example.org/\">the site</a>",
            "June 7 2024",
        ],
    );
    assert!(man::is(".\\\" x\n.\n.TH A 1\n") && man::is(".Dd x"));
    assert!(!man::is("10:22 started\n.TH A 1") && !man::is("...\n") && !man::is(""));
}

/// 列在一份清单里的手册，不进仓库。
#[test]
fn listed_manuals() {
    let Ok(list) = std::env::var("ARIADNE_MANUALS") else {
        return;
    };
    let mut all: std::collections::BTreeMap<String, usize> = Default::default();
    let list = std::fs::read_to_string(list).unwrap();
    for f in list.lines() {
        let f = f
            .trim()
            .strip_prefix("/c/")
            .map_or(f.to_owned(), |f| format!("C:/{f}"));
        let Ok(b) = std::fs::read(&f) else { continue };
        let text = String::from_utf8_lossy(&b);
        if !man::is(&text) {
            println!("NOT {f}");
            continue;
        }
        let t = std::time::Instant::now();
        let (html, raw, lost) = made(Kind::Man, &text);
        sound(&html);
        if raw > 0 {
            for c in html.split("<pre><code>").skip(1) {
                let own = c.split(['\n', ' ', '<']).next().unwrap_or("");
                *all.entry(own.to_owned()).or_default() += 1;
            }
            println!("RAW {raw} {f}");
        }
        if lost > 0 {
            println!("LOST {f}");
        }
        if t.elapsed().as_millis() > 200 || html.len() < 300 {
            println!("LEN {} {} {f}", t.elapsed().as_millis(), html.len());
        }
        if std::env::var("ARIADNE_MANUAL_SHOWN").is_ok_and(|n| f.contains(&n)) {
            println!("{html}");
        }
    }
    println!("{all:?}");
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

#[test]
fn a_lyx_document() {
    let whole = include_str!("samples/guide.lyx");
    let (html, raw, lost) = made(Kind::Lyx, whole);
    sound(&html);
    assert_eq!((raw, lost), (1, 0));
    has(
        &html,
        &[
            "<h1 align=\"center\">On tides",
            "A.\u{a0}Lee",
            "<h2>1 <a id=\"u-sec:one\"></a>Moon</h2>",
            "The <strong>moon</strong> pulls<em> hard</em>, see ",
            "“half” is ",
            " &amp; 1 &lt; 2.",
            "<a id=\"u-eq:pull\"></a>",
            "<h3>1.1 Lists</h3>",
            "<li>one<ol>\n<li>inner</li>\n</ol>\n</li>",
            "<dt>Neap</dt><dd>a small tide</dd>",
            "<h2>Table</h2>",
            " 1</strong> Heights</p>",
            "<td align=\"center\" colspan=\"2\">wide</td></tr>",
            "<td align=\"center\">a</td><td align=\"right\">",
            "<code>\\unknown{x}</code>",
            "let a = 1;\na &lt; 2",
            "<a id=\"u-cite-a\"></a>[1] Lee, Tides.",
            "<li><a id=\"u-note-1\"></a>Thanks to the harbour.</li>",
        ],
    );
    assert!(!html.contains("SECRET"));
    let lines: Vec<&str> = whole.lines().collect();
    for n in 0..lines.len() {
        sound(&made(Kind::Lyx, &lines[..n].join("\n")).0);
        sound(&made(Kind::Lyx, &lines[n..].join("\n")).0);
    }
}
