use specular_core::CancelToken;

use super::*;

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let all: Vec<_> = files.iter().map(|f| (f.0, f.1.as_bytes())).collect();
    specular_office::fixture::zip(&all)
}

/// 一棵树写成 `a(b,c(d))`。
fn shape(t: &Topic) -> String {
    let kids: Vec<_> = t.kids.iter().map(shape).collect();
    match kids.is_empty() {
        true => t.text.clone(),
        false => format!("{}({})", t.text, kids.join(",")),
    }
}

fn book(b: &[u8], ext: &str) -> Book {
    read::book(b, ext).unwrap().unwrap()
}

const NEW: &str = r##"[{"id":"s","title":"画布 1","rootTopic":{"id":"r","title":"中心主题","structureClass":"org.xmind.ui.map.unbalanced","children":{"attached":[{"id":"a","title":"分支一","children":{"attached":[{"id":"a1","title":"子主题一"},{"id":"a2","title":"子主题二","notes":{"plain":{"content":"这里是备注"}}}],"summary":[{"id":"z","title":"概要文字"}]},"summaries":[{"range":"(0,1)","topicId":"z"}],"boundaries":[{"range":"(0,1)","title":"外框"}],"markers":[{"markerId":"priority-1"},{"markerId":"flag-red"}]},{"id":"b","title":"分支二","labels":["标签"],"style":{"properties":{"svg:fill":"#ffdd00","fo:font-weight":"700"}},"children":{"callout":[{"title":"标注"}]}},{"id":"c","title":"分支三","href":"https://example.com","image":{"src":"xap:resources/a.png","width":40,"height":20}}],"detached":[{"id":"f","title":"自由主题"}]}},"relationships":[{"end1Id":"a2","end2Id":"c","title":"关系"}]}]"##;

#[test]
fn every_program_gives_the_same_tree() {
    let b = book(&zip(&[("content.json", NEW)]), "xmind");
    let s = &b.sheets[0];
    assert_eq!(
        shape(&s.root),
        "中心主题(分支一(子主题一,子主题二),分支二,分支三)"
    );
    assert_eq!(
        (s.title.as_str(), s.loose[0].text.as_str(), b.lost),
        ("画布 1", "自由主题", 1)
    );
    let a = &s.root.kids[0];
    assert_eq!(
        (a.sums[0].0, a.sums[0].1, a.sums[0].2.text.as_str()),
        (0, 1, "概要文字")
    );
    assert_eq!(a.frames, [(0, 1, "外框".to_owned())]);
    assert_eq!(
        a.marks,
        [("1".to_owned(), "#e0453a"), ("⚑".to_owned(), "=#e0453a")]
    );
    assert_eq!(
        (s.root.kids[1].look.fill.as_str(), s.root.kids[1].look.bold),
        ("#ffdd00", Some(true))
    );
    assert_eq!(s.root.kids[1].calls, ["标注"]);

    let old = r#"<xmap-content xmlns="urn:xmind:xmap:xmlns:content:2.0" xmlns:xhtml="http://www.w3.org/1999/xhtml" xmlns:xlink="http://www.w3.org/1999/xlink"><sheet id="s"><topic id="r" structure-class="org.xmind.ui.org-chart.down"><title>root</title><children><topics type="attached"><topic id="a" xlink:href="https://a.b" style-id="q"><title>one</title><notes><plain>note</plain></notes></topic><topic id="b"><title>two</title></topic></topics><topics type="detached"><topic id="c"><title>free</title></topic></topics></children></topic><title>Sheet</title></sheet></xmap-content>"#;
    let styles = r##"<xmap-styles xmlns="urn:xmind:xmap:xmlns:style:2.0" xmlns:svg="http://www.w3.org/2000/svg"><styles><style id="q" type="topic"><topic-properties svg:fill="#112233" shape-class="org.xmind.topicShape.ellipse"/></style></styles></xmap-styles>"##;
    let b = book(
        &zip(&[("content.xml", old), ("styles.xml", styles)]),
        "xmind",
    );
    let s = &b.sheets[0];
    assert_eq!(
        (shape(&s.root).as_str(), s.way, s.loose.len()),
        ("root(one,two)", Way::Down, 1)
    );
    let one = &s.root.kids[0];
    assert_eq!(
        (
            one.look.fill.as_str(),
            one.look.shape,
            one.note.as_str(),
            one.href.as_str()
        ),
        ("#112233", "ellipse", "note", "https://a.b")
    );
    let locked = zip(&[
        ("content.json", "x"),
        (
            "manifest.json",
            r#"{"file-entries":{"content.json":{"encryption-data":{}}}}"#,
        ),
    ]);
    assert!(read::book(&locked, "xmind").unwrap().is_err());

    let free = r##"<map version="1.0.1"><node ID="r" TEXT="root"><node ID="a" POSITION="left" BACKGROUND_COLOR="#ff0000" TEXT="one&#xa;line"><font BOLD="true" SIZE="20"/><icon BUILTIN="full-2"/><arrowlink DESTINATION="b"/></node><node ID="b" POSITION="right"><richcontent TYPE="NODE"><html><head><style>p{}</style></head><body><p>rich <b>text</b></p><p>second</p></body></html></richcontent><richcontent TYPE="NOTE"><html><body><ul><li>x</li></ul></body></html></richcontent></node></node></map>"##;
    let b = book(free.as_bytes(), "mm");
    let s = &b.sheets[0];
    assert_eq!(shape(&s.root), "root(one\nline,rich text\nsecond)");
    assert_eq!(
        (s.root.kids[0].side, s.root.kids[1].note.as_str()),
        ("l", "• x")
    );
    assert_eq!(s.links[0], ("a".to_owned(), "b".to_owned(), String::new()));
    assert!(read::book(b"#import <Foundation/Foundation.h>", "mm").is_none());

    let opml = r#"<opml version="2.0"><head><title>list</title></head><body><outline text="a" _note="n"><outline text="b"/></outline><outline title="c" xmlUrl="https://x.y/feed"/></body></opml>"#;
    let b = book(opml.as_bytes(), "opml");
    assert_eq!(shape(&b.sheets[0].root), "list(a(b),c)");
    let km = r#"{"root":{"data":{"text":"根","priority":0},"children":[{"data":{"text":"甲","priority":2,"progress":9}}]},"template":"right"}"#;
    let b = book(km.as_bytes(), "km");
    assert_eq!(
        (shape(&b.sheets[0].root).as_str(), b.sheets[0].way),
        ("根(甲)", Way::Right)
    );
    assert_eq!(b.sheets[0].root.kids[0].marks.len(), 2);
    let mj = r#"<ap:Map xmlns:ap="http://schemas.mindjet.com/MindManager/Application/2003"><ap:OneTopic><ap:Topic OId="1"><ap:SubTopics><ap:Topic OId="2"><ap:Text PlainText="kid"><ap:Font Color="ff0000ff" Bold="true"/></ap:Text><ap:Color FillColor="ffffee00"/><ap:IconsGroup><ap:Icons><ap:Icon IconType="urn:mindjet:FlagRed"/></ap:Icons></ap:IconsGroup></ap:Topic></ap:SubTopics><ap:Text PlainText="top"/></ap:Topic></ap:OneTopic></ap:Map>"#;
    let b = book(&zip(&[("Document.xml", mj)]), "mmap");
    let k = &b.sheets[0].root.kids[0];
    assert_eq!(
        (
            shape(&b.sheets[0].root).as_str(),
            k.look.fill.as_str(),
            k.look.ink.as_str(),
            k.marks.len()
        ),
        ("top(kid)", "#ffee00", "#0000ff", 1)
    );
    let sm = r#"<simplemind-mindmaps><mindmap><meta><title text="m"/></meta><topics><topic id="0" parent="-1" text="top"/><topic id="1" parent="0" text="a\Nb"><note>hi</note></topic></topics><relations><relation source="0" target="1"/></relations></mindmap></simplemind-mindmaps>"#;
    let b = book(&zip(&[("document/mindmap.xml", sm)]), "smmx");
    assert_eq!(
        (shape(&b.sheets[0].root).as_str(), b.sheets[0].links.len()),
        ("top(a\nb)", 1)
    );
    let it = r#"<iThoughts><topics><topic uuid="A" text="top"><topic text="k" note="n"/></topic></topics></iThoughts>"#;
    assert_eq!(
        shape(&book(&zip(&[("mapdata.xml", it)]), "itmz").sheets[0].root),
        "top(k)"
    );
}

#[test]
fn of_mindnode() {
    let one = |id: &str, title: &str, more: &str| {
        format!(
            "<dict><key>nodeID</key><string>{id}</string><key>title</key><dict><key>text</key><string>{title}</string></dict>{more}</dict>"
        )
    };
    let p = "&lt;p style='color: rgba(0, 0, 0, 1.000000);'&gt;A &amp;amp; B&lt;/p&gt;";
    let kid = one(
        "k",
        "kid",
        "<key>task</key><dict><key>state</key><integer>2</integer></dict><key>note</key><dict><key>text</key><string>&lt;p&gt;n&lt;/p&gt;</string></dict>",
    );
    let top = one("t", p, &format!("<key>subnodes</key><array>{kid}</array>"));
    let map = |n: &str| format!("<dict><key>mainNode</key>{n}</dict>");
    let text = format!(
        "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>canvas</key><dict><key>mindMaps</key><array>{}{}</array><key>crossConnections</key><array><dict><key>startNodeID</key><string>t</string><key>endNodeID</key><string>k</string></dict></array></dict></dict></plist>",
        map(&top),
        map(&one("o", "other", ""))
    );
    let b = read::book(text.as_bytes(), "mindnode").unwrap().unwrap();
    let s = &b.sheets[0];
    assert_eq!(shape(&s.root), "A & B(kid)");
    assert_eq!(s.root.kids[0].note, "n");
    assert_eq!(s.root.kids[0].marks[0].0, "☑");
    assert_eq!((s.loose.len(), s.links.len()), (1, 1));
    let packed = zip(&[("contents.xml", &text)]);
    assert_eq!(book(&packed, "mindnode").sheets.len(), 1);
    let own = |n: &str| Source::from_vec(n, text.clone().into_bytes());
    assert!(is_node(&own("x.mindnode/contents.xml")) && !is_node(&own("a.xml")));
}

#[test]
fn a_map_is_drawn() {
    if web::typesetter().is_none() {
        return;
    }
    let source = Arc::new(Source::from_vec("a.xmind", zip(&[("content.json", NEW)])));
    let s = crate::open(source).unwrap();
    // 一张图，后面一页备注。
    assert_eq!(s.page_count(), 2);
    let text = s.page_text(&CancelToken::new()).unwrap().unwrap();
    let text: String = text.chars.iter().collect();
    for want in [
        "中心主题",
        "分支一",
        "子主题二",
        "概要文字",
        "外框",
        "标签",
        "标注",
        "自由主题",
        "关系",
    ] {
        assert!(text.contains(want), "{want}：{text}");
    }
    let c = s.contents().unwrap();
    let list: Vec<_> = c.iter().map(|e| (&*e.title, e.page)).collect();
    assert_eq!(list, [("画布 1", Some(0)), ("备注", Some(1))]);
    let lacks = crate::missing(&*s, false);
    assert!(lacks.iter().any(|l| l.contains('1')), "{lacks:?}");
}
