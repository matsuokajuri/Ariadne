use super::*;

const HEAD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 200">"#;

fn doc(inner: &str) -> Document {
    let text = format!("{HEAD}{inner}</svg>");
    Document::read(&text, &[]).expect("something to do")
}

/// The start tag of the element `id` at a moment, or of the resting document.
fn tag(d: &Document, id: &str, t: Option<f64>) -> String {
    let text = t.map_or_else(|| d.plain(), |t| d.at(t));
    roxmltree::Document::parse(&text).expect("still XML");
    let at = text.find(&format!("id=\"{id}\"")).expect("the element");
    let start = text[..at].rfind('<').unwrap();
    let end = start + text[start..].find('>').unwrap();
    text[start..end].to_owned()
}

fn has(d: &Document, id: &str, what: &str) {
    let t = tag(d, id, None);
    assert!(t.contains(what), "{what} not in {t}");
}

/// Every attribute and property at a moment, by name.
fn at(d: &Document, id: &str, t: f64) -> BTreeMap<String, String> {
    let text = d.at(t);
    let x = roxmltree::Document::parse(&text).unwrap();
    let n = x
        .descendants()
        .find(|n| n.attribute("id") == Some(id))
        .unwrap();
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for a in n.attributes() {
        out.insert(a.name().to_owned(), a.value().to_owned());
    }
    for p in css::split(n.attribute("style").unwrap_or_default(), b';') {
        if let Some((n, v)) = p.split_once(':') {
            out.insert(n.to_owned(), v.to_owned());
        }
    }
    out
}

fn matrix(d: &Document, id: &str, t: f64) -> [f64; 6] {
    let all = at(d, id, t);
    let m = &all["transform"];
    let v = m.trim_start_matches("matrix(").trim_end_matches(')');
    let v: Vec<f64> = v.split(' ').map(|v| v.parse().unwrap()).collect();
    v.try_into().unwrap()
}

fn near(a: &[f64], b: &[f64]) {
    let ok = a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    assert!(ok, "{a:?} is not {b:?}");
}

#[test]
fn nothing_to_do_is_nothing_done() {
    let plain = [
        r#"<rect fill="red" transform="rotate(45 1 2)"/>"#,
        "<path d='M0 0L1 1'/>",
        "",
    ];
    for inner in plain {
        let text = format!("{HEAD}{inner}</svg>");
        assert!(Document::read(&text, &[]).is_none(), "{inner}");
    }
    assert!(Document::read("<svg><style>", &[]).is_none());
}

#[test]
fn rules_find_their_elements() {
    let d = doc(r#"<style>
            rect { fill: red }
            .a { fill: blue }
            #i3 { fill: green }
            g > rect:nth-child(2n+1) { stroke: #111 }
            rect:last-child { stroke-width: 7 }
            rect:not(.a) { opacity: .5 }
            rect + rect.b { rx: 3px }
            rect ~ circle { r: 9 }
            g:has(circle) { stroke-linecap: round }
            [data-x="1" i], [data-x^=q] { fill: pink !important }
            :is(ellipse, line):first-of-type { fill: gold }
            rect::before, rect:hover { fill: black }
            @media print { rect { fill: black } }
            @media (min-width: 50px) and (max-width: 200px) { ellipse { stroke: teal } }
            @supports (display: grid) { ellipse { stroke-width: 3 } }
        </style>
        <g id="g"><rect id="i1"/><rect id="i2" class="a x"/><rect id="i3" class="a b"/>
        <circle id="c" data-x="1"/><ellipse id="e"/></g>"#);
    has(&d, "i1", "fill:red;opacity:.5;stroke:#111");
    has(&d, "i2", "fill:blue");
    assert!(!tag(&d, "i2", None).contains("stroke"));
    has(&d, "i3", "fill:green;stroke:#111");
    has(&d, "i3", "rx=\"3\"");
    has(&d, "c", "r=\"9\"");
    has(&d, "c", "fill:pink");
    has(&d, "g", "stroke-linecap:round");
    has(&d, "e", "fill:gold;stroke:teal;stroke-width:3");
    assert!(!d.plain().contains("@media"));
}

#[test]
fn nested_rules_and_layers() {
    let d = doc(r#"<style><![CDATA[
            @layer low, high;
            @layer high { rect { fill: blue; stroke: blue !important } }
            @layer low { rect#a { fill: red; stroke: red !important } }
            .card { fill: gray;
                rect { stroke-width: 2 }
                & > .t, &.on { opacity: .3 }
                @media screen { stroke-dasharray: 1 2 }
                color: #222;
            }
        ]]></style><rect id="a"/>
        <g class="card" id="k"><g><rect id="b"/></g><circle id="t" class="t"/></g>
        <g class="card on" id="on"/>"#);
    has(&d, "a", "fill:blue;stroke:red");
    has(&d, "b", "stroke-width:2");
    has(&d, "t", "opacity:.3");
    has(&d, "on", "opacity:.3");
    has(&d, "k", "color:#222;fill:gray;stroke-dasharray:1 2");
}

#[test]
fn custom_properties_have_a_scope() {
    let d = doc(r#"<style><![CDATA[
            :root { --main: #123456; --w: 3px; --twice: calc(var(--w) * 2) }
            .dark { --main: #654321 }
            .p { fill: var(--main); stroke: var(--none, #0f0); stroke-width: var(--twice) }
            .q { fill: var(--none) }
            .loop { --a: var(--b); --b: var(--a); fill: var(--a, red) }
            @property --k { syntax: "<number>"; inherits: true; initial-value: 5 }
        ]]></style>
        <g fill="blue"><path class="p" id="a"/><g class="dark"><path class="p" id="b"/></g>
        <path class="q" id="c"/><path class="loop" id="d"/></g>
        <path id="e" fill="var(--main)"/><path id="f" style="stroke-width:var(--k)"/>"#);
    has(&d, "a", "fill:#123456;stroke:#0f0;stroke-width:6");
    has(&d, "b", "fill:#654321");
    has(&d, "c", "fill:inherit");
    has(&d, "d", "fill:red");
    has(&d, "e", "fill:#123456");
    has(&d, "f", "stroke-width:5");
}

#[test]
fn units_and_spaces() {
    let d = doc(
        r##"<style>.a { transform: translate(50, 20) } .t { white-space: pre }
            .r { transform: rotate(30) } .z { transform: translate(0, 5px) }</style>
        <rect id="a" class="a" transform="translate(7)"/><rect id="r" class="r"/>
        <rect id="z" class="z"/><rect id="s" transform="translate(3 4)"/>
        <text class="t">a  b</text><text xml:space="preserve">c  d</text>"##,
    );
    let shift = |x, y| [1.0, 0.0, 0.0, 1.0, x, y];
    // Without units it is no transform, and the attribute stays.
    near(&matrix(&d, "a", 0.0), &shift(7.0, 0.0));
    near(&matrix(&d, "z", 0.0), &shift(0.0, 5.0));
    let out = d.plain();
    assert!(!out.contains("30") || !out.contains("matrix(0.86"), "{out}");
    assert_eq!(out.matches("space=\"preserve\"").count(), 2, "{out}");
}

#[test]
fn transforms_with_their_origins() {
    let d = doc(r##"<style>
            .m { transform: translate(10px, 50%) }
            .r { transform-origin: center; transform: rotate(90deg) }
            .f { transform-box: fill-box; transform-origin: center; transform: scale(-1, 1) }
            .s { translate: 5px; rotate: 90deg; scale: 2 }
            .o { transform-origin: 10px 20px }
            .n { transform: none }
        </style>
        <rect class="m" id="m"/><rect class="r" id="r"/>
        <rect class="f" id="f" x="10" y="20" width="30" height="40"/>
        <g class="f" id="g"><circle cx="50" cy="50" r="10" transform="translate(5)"/></g>
        <rect class="s" id="s"/><rect class="o" id="o" transform="rotate(90)"/>
        <rect class="n" id="n" transform="rotate(90)"/>
        <linearGradient id="l" class="m"/>"##);
    near(&matrix(&d, "m", 0.0), &[1.0, 0.0, 0.0, 1.0, 10.0, 100.0]);
    near(&matrix(&d, "r", 0.0), &[0.0, 1.0, -1.0, 0.0, 150.0, 50.0]);
    near(&matrix(&d, "f", 0.0), &[-1.0, 0.0, 0.0, 1.0, 50.0, 0.0]);
    near(&matrix(&d, "g", 0.0), &[-1.0, 0.0, 0.0, 1.0, 110.0, 0.0]);
    near(&matrix(&d, "s", 0.0), &[0.0, 2.0, -2.0, 0.0, 5.0, 0.0]);
    near(&matrix(&d, "o", 0.0), &[0.0, 1.0, -1.0, 0.0, 30.0, 10.0]);
    near(&matrix(&d, "n", 0.0), &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    has(&d, "l", "gradientTransform=\"matrix(");
}

#[test]
fn newer_colours() {
    let read = |s: &str| value::color(s, value::Rgba([0.0, 0.0, 1.0, 1.0])).map(value::Rgba::css);
    let same = [
        ("rgb(255 0 0 / 50%)", "#ff000080"),
        ("rgba(255, 0, 0, .5)", "#ff000080"),
        ("RGB(100% 0% 0%)", "#ff0000"),
        ("hsl(120deg 100% 25%)", "#008000"),
        ("hwb(0 0% 0%)", "#ff0000"),
        ("oklch(0.628 0.2577 29.23)", "#ff0000"),
        ("oklab(1 0 0)", "#ffffff"),
        ("lab(54.29 80.82 69.91)", "#ff0000"),
        ("lch(54.29 106.84 40.86)", "#ff0000"),
        ("color(display-p3 1 1 1)", "#ffffff"),
        ("color(srgb 0 0.5 1)", "#0080ff"),
        ("color-mix(in srgb, red, blue)", "#800080"),
        ("color-mix(in srgb, currentColor 25%, white)", "#bfbfff"),
        ("color-mix(in srgb, red 50%, transparent)", "#ff000080"),
        ("light-dark(#123, #fff)", "#112233"),
        ("rgb(from red r g b / 0.5)", "#ff000080"),
        ("hsl(from #f00 calc(h + 120) s l)", "#00ff00"),
        ("#f008", "#ff000088"),
        ("rebeccapurple", "#663399"),
    ];
    for (a, b) in same {
        assert_eq!(read(a).as_deref(), Some(b), "{a}");
    }
    for bad in [
        "12px",
        "url(#a)",
        "rgb(1 2)",
        "none",
        "color-mix(in srgb, red)",
    ] {
        assert_eq!(read(bad), None, "{bad}");
    }
}

#[test]
fn lengths_shorthands_and_shapes() {
    let d = doc(r#"<style>
            text { font: italic bold 12px/1.5 "My Font", serif }
            .c { stroke-width: calc(1px + 2 * 2px); stroke-dasharray: 1rem, 50% 3; x: 10%; width: calc(100% - 20px) }
            .d { d: path("M1 2L3 4") }
            .k { clip-path: circle(50%) }
            .i { clip-path: inset(10px 0) }
        </style>
        <text id="t">a</text><rect class="c" id="c" x="3"/><path class="d" id="d" d="M0 0"/>
        <rect class="k" id="k" x="10" y="10" width="20" height="20"/>
        <rect class="i" id="i" x="10" y="10" width="20" height="40"/>"#);
    has(
        &d,
        "t",
        "font-family:&quot;My Font&quot;, serif;font-size:12px;font-stretch:normal;font-style:italic",
    );
    has(&d, "t", "font-weight:bold");
    has(&d, "c", "stroke-dasharray:16 50% 3;stroke-width:5");
    has(&d, "c", "width=\"80\"");
    has(&d, "c", "x=\"10\"");
    has(&d, "d", "d=\"M1 2L3 4\"");
    has(&d, "k", "clip-path:url(#own-clip-");
    let text = d.plain();
    assert!(text.contains("M10 20A10 10 0 1 1 30 20"), "{text}");
    assert!(text.contains("M10 20H30V40H10Z"), "{text}");
    assert!(text.ends_with("</clipPath></svg>"), "{text}");
}

#[test]
fn key_frames_go_from_one_to_the_next() {
    let d = doc(r#"<style>
            @keyframes fade { from { opacity: 0 } }
            @keyframes spin { to { transform: rotate(360deg) } }
            @keyframes three { 0%, 100% { fill: red } 50% { fill: blue; animation-timing-function: linear } }
            @keyframes jump { 50% { transform: translateY(-20px) scale(2) } }
            .f { animation: fade 2s linear 1s both }
            .s { animation: spin 1s linear infinite; transform-origin: 50px 50px }
            .t { animation: three 4s linear infinite alternate }
            .j { animation: jump 1s steps(2, end) infinite }
        </style>
        <rect id="f" class="f"/><rect id="s" class="s"/><rect id="t" class="t"/><rect id="j" class="j"/>"#);
    let time = d.time.unwrap();
    assert!(
        time.endless && time.still == 3.0 && time.start == 0.0,
        "{time:?}"
    );
    assert_eq!(at(&d, "f", 0.0)["opacity"], "0");
    assert_eq!(at(&d, "f", 2.0)["opacity"], "0.5");
    assert_eq!(at(&d, "f", 9.0)["opacity"], "1");
    near(&matrix(&d, "s", 0.25), &[0.0, 1.0, -1.0, 0.0, 100.0, 0.0]);
    near(&matrix(&d, "s", 7.5), &[-1.0, 0.0, 0.0, -1.0, 100.0, 100.0]);
    assert_eq!(at(&d, "t", 1.0)["fill"], "#800080");
    assert_eq!(at(&d, "t", 2.0)["fill"], "blue");
    near(&matrix(&d, "j", 0.3), &[1.5, 0.0, 0.0, 1.5, 0.0, -10.0]);
}

#[test]
fn animate_and_its_relatives() {
    let d = doc(
        r##"<circle id="a" cx="10" fill="red"><animate attributeName="cx" from="10" to="50" dur="2s" fill="freeze"/>
          <animate attributeName="fill" values="red;lime;blue" dur="2s" repeatCount="indefinite"/></circle>
        <g id="b" transform="translate(5)"><animateTransform attributeName="transform" type="rotate"
          values="0 50 50;360 50 50" dur="4s" repeatCount="indefinite"/></g>
        <g id="c" transform="translate(5)"><animateTransform attributeName="transform" type="scale"
          additive="sum" by="1" dur="1s" repeatCount="2" fill="freeze"/></g>
        <rect id="d"><animateMotion path="M0 0H100V100" dur="2s" rotate="auto"/></rect>
        <rect id="e" width="1"><set attributeName="width" to="9" begin="1s" dur="1s"/></rect>
        <path id="f" d="M0 0L10 10"><animate attributeName="d" to="M0 0L20 0" dur="1s" calcMode="spline"
          keySplines=".5 0 .5 1" keyTimes="0;1"/></path>
        <polygon id="p" points="0,0 10,10"><animate attributeName="points" dur="1s" calcMode="discrete"
          values="0,0 10,10;5,5 6,6"/></polygon>"##,
    );
    assert_eq!(at(&d, "a", 1.0)["cx"], "30");
    assert_eq!(at(&d, "a", 5.0)["cx"], "50");
    assert_eq!(at(&d, "a", 0.5)["fill"], "#808000");
    near(&matrix(&d, "b", 1.0), &[0.0, 1.0, -1.0, 0.0, 100.0, 0.0]);
    near(&matrix(&d, "c", 0.5), &[0.5, 0.0, 0.0, 0.5, 5.0, 0.0]);
    near(&matrix(&d, "d", 1.5), &[0.0, 1.0, -1.0, 0.0, 100.0, 50.0]);
    assert_eq!(at(&d, "e", 0.5)["width"], "1");
    assert_eq!(at(&d, "e", 1.5)["width"], "9");
    assert_eq!(at(&d, "e", 2.5)["width"], "1");
    assert_eq!(at(&d, "f", 0.5)["d"], "M0 0 L15 5");
    assert_eq!(at(&d, "p", 0.4)["points"], "0,0 10,10");
    assert_eq!(at(&d, "p", 0.6)["points"], "5,5 6,6");
}

#[test]
fn animations_that_wait_for_each_other() {
    let d = doc(
        r#"<circle id="c" r="1"><animate id="one" attributeName="r" values="1;5" dur="1s" begin="0s;two.end"/>
        <animate id="two" attributeName="r" values="5;1" dur="1s" begin="one.end"/></circle>
        <rect id="r"><set attributeName="x" to="7" begin="one.begin+0.25s" end="two.begin"/></rect>
        <rect id="k"><set attributeName="x" to="7" begin="click"/></rect>"#,
    );
    let r = |t: f64| at(&d, "c", t)["r"].parse::<f64>().unwrap();
    near(&[r(0.5), r(1.5), r(2.5), r(41.25)], &[3.0, 3.0, 3.0, 4.0]);
    assert!(!at(&d, "r", 0.1).contains_key("x"));
    assert_eq!(at(&d, "r", 0.5)["x"], "7");
    assert!(!at(&d, "r", 1.5).contains_key("x"));
    assert!(!at(&d, "k", 5.0).contains_key("x"));
    let time = d.time.unwrap();
    assert!(time.endless, "{time:?}");
}

#[test]
fn rounds_come_together() {
    assert!((together(&[1.5, 2.0]) - 6.0).abs() < 1e-9);
    assert!((together(&[0.8, 1.2, 0.4]) - 2.4).abs() < 1e-9);
    // 7 and 11.3 only meet after 791 s.
    assert!((together(&[7.0, 11.3]) - 56.5).abs() < 1e-9);
    assert!((together(&[300.0, 0.7]) - 300.0).abs() < 1e-9);
}

#[test]
fn a_document_that_only_repeats_starts_when_all_run() {
    let d = doc(
        r#"<style>@keyframes b { 50% { opacity: 0 } } circle { animation: b 1.2s infinite } #y { animation-delay: .4s }</style>
        <circle id="x"/><circle id="y"/>"#,
    );
    let t = d.time.unwrap();
    assert_eq!((t.start, t.length, t.endless), (0.4, 1.2, true));
}

#[test]
fn names_and_text_stay_as_they_were() {
    let text = r##"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY st "fill:red;">]>
<s:svg xmlns:s="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><s:style>.a{fill:blue}</s:style>
<s:rect class="a" id="a" data-t="&lt;&amp;"/><s:rect id="b" style="&st;stroke:calc(1px)"/>
<s:use xlink:href="#a" id="u" class="a"/><!-- .a{} --></s:svg>"##;
    let d = Document::read(text, &[]).unwrap();
    let out = d.plain();
    let x = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(&out, x).unwrap();
    assert!(
        out.contains(r#"data-t="&lt;&amp;" style="fill:blue""#),
        "{out}"
    );
    assert!(out.contains(r##"xlink:href="#a" id="u""##), "{out}");
    assert!(out.contains("<s:style></s:style>"), "{out}");
    assert!(out.contains("<!-- .a{} -->"), "{out}");
}

/// Nothing made to be slow or endless is.
#[test]
fn hostile_sheets_end() {
    let t = std::time::Instant::now();
    let mut vars = String::from(".x{");
    for k in 0..40 {
        let next = format!("var(--v{})", k + 1).repeat(64);
        vars += &format!("--v{k}:{next};");
    }
    vars += "--v40:abc;fill:var(--v0)}";
    let nested = "a{".repeat(5000);
    let media = "@media{".repeat(5000);
    let deep = format!(
        "{}rect{}{{fill:red}}",
        ":not(".repeat(3000),
        ")".repeat(3000)
    );
    let amps = format!(
        "a{{{}{{fill:red}}{}",
        "&&&&&&&& &&&&&&&&{".repeat(8),
        "}".repeat(9)
    );
    let calc = format!(
        "rect{{stroke-width:{}1{}}}",
        "calc(".repeat(3000),
        ")".repeat(3000)
    );
    let mix = "color-mix(in srgb,red,".repeat(3000);
    let mix = format!("rect{{fill:{mix}red{}}}", ")".repeat(3000));
    for css in [&vars, &nested, &media, &deep, &amps, &calc, &mix] {
        let text = format!("{HEAD}<style>{css}</style><rect class=\"x\" id=\"r\"/></svg>");
        if let Some(d) = Document::read(&text, &[]) {
            assert!(d.plain().len() < 1 << 20);
        }
    }
    let cycle = r##"<use id="a" href="#b" style="transform-box:fill-box;transform:rotate(1deg)"/><g id="b"><use href="#a"/></g>
        <animate id="p" attributeName="x" to="1" dur="0.001s" begin="p.end;0s"/>"##;
    let _ = doc(cycle).plain();
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
}

#[test]
fn cut_documents_never_panic() {
    let text = format!(
        "{HEAD}<style>@media (width>=1px){{a:not(b)>c,[d='e']{{--f:1;g:var(--f,h)}}}}@keyframes i{{0%{{x:1}}}}</style>\
         <rect style=\"animation:i 1s;clip-path:inset(1px round 2px);transform:rotate(1deg)\"/></svg>"
    );
    for n in 0..text.len() {
        let css = &text[HEAD.len()..n.max(HEAD.len())];
        let css = css.replace(['<', '&'], " ");
        let whole = format!(
            "{HEAD}<style>{css}</style><rect style=\"{}\"/></svg>",
            css.replace('"', " ")
        );
        if let Some(d) = Document::read(&whole, &[]) {
            let _ = d.at(0.5);
        }
    }
}

/// A drawing with a slip in it is set right; one that ends too early is drawn as far as it
/// goes.
#[test]
fn broken_xml_is_mended() {
    assert!(
        mend(&format!("{HEAD}<rect/></svg>")).is_none(),
        "nothing to mend"
    );
    let whole = |inner: &str| {
        let m = mend(&format!("{HEAD}{inner}</svg>")).expect(inner);
        roxmltree::Document::parse(&m.text).expect(inner);
        m
    };
    let m = whole("<text>A & B &lt; C&nbsp;D &copy;</text>");
    assert!(!m.cut);
    let x = roxmltree::Document::parse(&m.text).unwrap();
    let said: String = x
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect();
    assert_eq!(said, "A & B < C\u{a0}D ©");
    let m = whole(r##"<use xlink:href="#a" inkscape:label="x"/><rect id="r"/>"##);
    assert!(!m.cut && m.text.contains("id=\"r\""));

    let cut = format!(r#"{HEAD}<g><rect id="r" width="5"/><circle r="9" cx="#);
    let m = mend(&cut).expect("the start of it");
    let x = roxmltree::Document::parse(&m.text).unwrap();
    assert!(m.cut && x.descendants().any(|n| n.attribute("id") == Some("r")));
    assert!(mend("not a drawing <").is_none());
}
