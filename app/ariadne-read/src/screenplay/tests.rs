use specular_core::CancelToken;

use super::*;
use Kind::*;

const FOUNTAIN: &str = "Title: **大雨**\n    _下集_\nCredit: written by\nAuthor: 某人\nDraft date: 2026\nContact:\n\t地址\n\nFADE IN:\n\nINT. HOUSE - NIGHT #1A#\n\nBob *looks* at **the /* cut\n\nthis */door**.\n  Second line.\n\n.forced scene\n\nBOB (V.O.)\n(quietly)\nHello <there>.\n  \nAgain.\n\nMARY ^\nHi!\n\n@McAVOY\n~la la\n\nCUT TO:\n\n> THE END <\n\n> Dissolve\n\n===\n\n# Act I\n\n= What happens\n\n[[a note]]\n\nINTERIOR DESIGN\n\nHe [[why?]] stops \\*here*.\n!BANG\n";

fn kinds(s: &Script) -> Vec<Kind> {
    s.paras.iter().map(|p| p.kind).collect()
}

#[test]
fn fountain_marks() {
    let s = fountain::read(FOUNTAIN);
    assert!(
        s.cover.contains("<p><b>大雨</b>\n<u>下集</u></p>"),
        "{}",
        s.cover
    );
    assert!(
        s.cover.contains(
            "<div class=\"low\"><p>地址</p></div><div class=\"low end\"><p>2026</p></div>"
        )
    );
    assert_eq!(
        kinds(&s),
        [
            Action,
            Scene,
            Action,
            Scene,
            Character,
            Aside,
            Dialogue,
            Character,
            Dialogue,
            Character,
            Lyrics,
            Transition,
            Centered,
            Transition,
            Break,
            Section(1),
            Synopsis,
            Note,
            Action,
            Action
        ]
    );
    assert_eq!(s.paras[1].number, "1A");
    assert_eq!(s.paras[1].words, "INT. HOUSE - NIGHT");
    assert_eq!(
        s.paras[2].words,
        "Bob <em>looks</em> at <b>the door</b>.\n  Second line."
    );
    assert_eq!(s.paras[3].words, "forced scene");
    assert_eq!(s.paras[6].words, "Hello &lt;there&gt;.\n\nAgain.");
    assert!(s.paras[7].beside && s.paras[7].words == "MARY");
    assert_eq!(s.paras[9].words, "McAVOY");
    let last = &s.paras[19].words;
    assert_eq!(
        last,
        "He <span class=\"note\">why?</span> stops *here*.\nBANG"
    );
    // 没有封面的，第一段里有冒号也不是封面。
    assert!(fountain::read("Note: this\n\nBOB\nHi").cover.is_empty());
}

const FDX: &str = r##"<?xml version="1.0" encoding="UTF-8" standalone="no" ?>
<FinalDraft DocumentType="Script" Template="No" Version="4"><Content>
<Paragraph Number="1" Type="Scene Heading"><SceneProperties Length="1/8" Page="1" Title=""/><Text>INT. 房间</Text></Paragraph>
<Paragraph Type="Action"><Text>He </Text><Text Color="#FFFF00000000" Style="Bold+Underline">runs &amp; stops</Text></Paragraph>
<Paragraph><DualDialogue><Paragraph Type="Character"><Text>A</Text></Paragraph><Paragraph Type="Dialogue"><Text>One</Text></Paragraph><Paragraph Type="Character"><Text>B</Text></Paragraph><Paragraph Type="Dialogue"><Text>Two</Text></Paragraph></DualDialogue></Paragraph>
<Paragraph Type="General" Alignment="Center" StartsNewPage="Yes"><Text>END</Text></Paragraph></Content>
<TitlePage><Content><Paragraph Alignment="Center"><Text>片名</Text></Paragraph><Paragraph/></Content></TitlePage>
<ElementSettings Type="Action"><FontSpec Style=""/><ParagraphSpec Alignment="Left" LeftIndent="1.25" RightIndent="7.25" SpaceBefore="24"/></ElementSettings>
<PageLayout><PageSize Height="11.69" Width="8.26"/></PageLayout></FinalDraft>"##;

#[test]
fn final_draft_and_others() {
    let s = final_draft::read(&parse(FDX).unwrap()).unwrap();
    assert_eq!(s.paper, Some((8.26, 11.69)));
    assert_eq!(
        kinds(&s),
        [
            Scene, Action, Character, Dialogue, Character, Dialogue, Break, Action
        ]
    );
    assert_eq!(s.paras[0].number, "1");
    assert_eq!(
        s.paras[1].words,
        "He <span style=\"font-weight:bold;text-decoration:underline;color:#FF0000;\">runs &amp; stops</span>"
    );
    assert!(
        s.paras[1].style.starts_with(
            "margin-left:1.25in;margin-right:1.010in;margin-top:calc(var(--line) * 2);"
        )
    );
    assert!(!s.paras[2].beside && s.paras[4].beside);
    assert!(s.paras[7].style.contains("center"));
    assert_eq!(
        s.cover,
        "<p style=\"text-align:center;\">片名</p><p style=\"\"><br></p>"
    );
    assert!(body(&s.paras).contains("<div class=\"both\"><div><p class=\"who\""));

    let osf = "<document type=\"Open Screenplay Format document\" version=\"30\"><settings page_width=\"8.5\" page_height=\"11\"/><paragraphs><para number=\"3\"><style basestylename=\"Scene Heading\"/><text>EXT. A</text></para><para dualdialogue=\"1\"><style basestylename=\"Character\"/><text>A</text></para><para><style basestylename=\"Dialogue\"/><text bold=\"1\">x</text><text> y</text></para><para><style basestylename=\"Character\"/><text>B</text></para></paragraphs></document>";
    let s = osf::read(&parse(osf).unwrap()).unwrap();
    assert_eq!(kinds(&s), [Scene, Character, Dialogue, Character]);
    assert_eq!(s.paras[2].words, "<b>x</b> y");
    assert!(s.paras[3].beside);

    let html = "<html><body><p class=\"sceneheading\" id=\"a\" scenenumber=\"2\">INT.\n  ROOM</p><p class=\"dialog\">a &amp; <b>b</b><br>c<br></p></body></html>";
    let zip =
        specular_office::fixture::zip(&[("script-1.html", html.as_bytes()), ("project.rdf", b"")]);
    let s = celtx::read(&Package::open(zip).unwrap()).unwrap();
    assert_eq!(kinds(&s), [Scene, Dialogue]);
    assert_eq!(s.paras[0].words, "INT. ROOM");
    assert_eq!(s.paras[1].words, "a &amp; <b>b</b>\nc");
}

#[test]
fn set_as_pages() {
    let source = Arc::new(Source::from_vec("a.fountain", FOUNTAIN.as_bytes().to_vec()));
    let s = open(&source, "fountain").unwrap().unwrap();
    if !crate::web::ready() {
        return;
    }
    // 封面、正文、`===` 以后的一页。
    let text = |i: u32| -> String {
        let p = s.open_page(i).unwrap();
        let t = p.page_text(&CancelToken::new()).unwrap().unwrap();
        t.chars.iter().collect()
    };
    let all: Vec<String> = (0..s.page_count()).map(text).collect();
    assert_eq!(all.len(), 3, "{all:#?}");
    assert!(text(0).contains("大雨"));
    assert!(text(1).contains("INT. HOUSE - NIGHT") && text(1).contains("Hello <there>."));
    let toc = s.contents().unwrap();
    let toc: Vec<(&str, Option<u32>)> = toc.iter().map(|e| (&*e.title, e.page)).collect();
    assert_eq!(toc.len(), 3, "{toc:?}");
    assert_eq!(toc[2], ("Act I", Some(2)));
}

#[test]
fn never_ends_badly() {
    for t in [
        "",
        "Title:",
        "Title: a",
        "[[",
        "/*",
        "@",
        "@A",
        ">",
        "><",
        ".",
        "#",
        "*",
        "**a*",
        "\\",
        "A\n(",
        "INT",
        "INT.\n\n#",
        "a\n!",
    ] {
        body(&fountain::read(t).paras);
    }
}
