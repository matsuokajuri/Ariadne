use super::super::xml::Package;
use super::*;

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="s" xmlns:text="t" xmlns:table="b" xmlns:draw="d" xmlns:fo="f" xmlns:svg="v" xmlns:number="n" xmlns:calcext="c" xmlns:loext="l" xmlns:presentation="p" xmlns:chart="h" xmlns:xlink="x""#;

/// 拼一份不打包的文档，换成 Office 的部件。
fn made(kind: &str, styles: &str, body: &str) -> Package {
    let x = format!(
        r#"<?xml version="1.0"?><office:document {NS} office:mimetype="application/vnd.oasis.opendocument.{kind}">{styles}<office:body><office:{kind}>{body}</office:{kind}></office:body></office:document>"#
    );
    assert!(sniff(x.as_bytes()));
    assert_eq!(is_sheet(x.as_bytes()), kind == "spreadsheet");
    convert(x.as_bytes()).unwrap()
}

fn sheet(p: &Package) -> String {
    let name = p
        .names()
        .find(|n| n.starts_with("xl/") && n.contains("sheet") && !n.contains("rels"))
        .unwrap()
        .to_owned();
    p.text(&name).unwrap()
}

#[test]
fn lists_without_a_style_and_cells_with_pictures() {
    let p = made(
        "text",
        "<office:automatic-styles><style:style style:name=\"c\" style:family=\"table-cell\"><style:table-cell-properties><style:background-image style:repeat=\"stretch\"><office:binary-data>iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==</office:binary-data></style:background-image></style:table-cell-properties></style:style>\
         <style:style style:name=\"p\" style:family=\"paragraph\"><style:paragraph-properties style:shadow=\"#808080 0.2cm 0.2cm\"/><style:text-properties style:text-emphasize=\"dot above\"/></style:style></office:automatic-styles>",
        "<text:list><text:list-item><text:p>甲</text:p><text:list><text:list-item><text:p>乙</text:p></text:list-item></text:list></text:list-item></text:list>\
         <text:numbered-paragraph text:list-id=\"n\"><text:p>丙</text:p></text:numbered-paragraph>\
         <text:h text:outline-level=\"1\">丁</text:h><text:p text:style-name=\"p\">戊</text:p>\
         <table:table><table:table-column/><table:table-row><table:table-cell table:style-name=\"c\"><text:p>己</text:p></table:table-cell></table:table-row></table:table>",
    );
    let d = document(&p);
    let left = |w: &str| {
        let head = &d[..d.find(&format!(">{w}<")).unwrap()];
        head[head.rfind("<ind ").unwrap()..]
            .split('"')
            .nth(1)
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        (left("甲"), left("乙"), left("丙")),
        ("720".into(), "1080".into(), "720".into()),
        "{d}"
    );
    // 没有编号样式的标题不带圆点。
    assert_eq!(d.matches("<numPr>").count(), 3, "{d}");
    assert!(
        d.contains("<cast color=\"808080\"") && d.contains("overDot"),
        "{d}"
    );
    assert!(d.contains("how=\"stretch\""), "{d}");
}

#[test]
fn crops_measured_on_an_enlarged_screen() {
    let k = |cut: [f64; 4], frame| draw::scale_said(&cut, (150.0, 112.5), frame);
    assert!((k([0.0, 50.0, 0.0, 0.0], (50.0, 75.0)) - 1.0 / 1.5).abs() < 1e-9);
    // 照 96 dpi 量的，和拉变了形的，都照原来的大小。
    assert_eq!(k([0.0, 75.0, 0.0, 0.0], (75.0, 112.5)), 1.0);
    assert_eq!(k([0.0, 50.0, 0.0, 0.0], (100.0, 10.0)), 1.0);
    assert_eq!(k([10.0, 10.0, 10.0, 10.0], (150.0, 112.5)), 1.0);
}

#[test]
fn formulas_become_excel() {
    let f = formula::convert;
    assert_eq!(f("of:=SUM([.A1:.B3];2)"), "SUM(A1:B3,2)");
    assert_eq!(f("of:=[$表1.$A$1]*2"), "表1!$A$1*2");
    assert_eq!(f("of:=['a.b c'.C3]"), "'a.b c'!C3");
    assert_eq!(f(r#"of:=IF([.A1]="x;y";1;0)"#), r#"IF(A1="x;y",1,0)"#);
    assert_eq!(f("of:=SUM({1;2|3;4})"), "SUM({1,2;3,4})");
    assert_eq!(f("of:=$$总数+1"), "总数+1");
    assert_eq!(f("of:=COM.MICROSOFT.CONCAT([.A1])"), "CONCAT(A1)");
}

#[test]
fn a_row_may_hold_a_chart_with_its_own_rows() {
    let row = "<table:table-row><table:table-cell><table:table><table:table-row table:x=\"1\"><a/></table:table-row><table:table-row/><table:table-rows/></table:table></table:table-cell></table:table-row>";
    let text = format!("{row}<b/>");
    assert_eq!(row_end(&text, "<table:table-row>".len()), Some(row.len()));
    assert_eq!(row_end("<table:table-row>", 17), None);
}

#[test]
fn cells_keep_values_and_formats() {
    let p = made(
        "spreadsheet",
        r##"<office:automatic-styles>
        <number:date-style style:name="N1"><number:year number:style="long"/><number:text>年</number:text><number:month/><number:text>-</number:text><number:day number:style="long"/></number:date-style>
        <number:number-style style:name="N3P0"><number:number number:decimal-places="2" number:min-integer-digits="1" number:grouping="true"/></number:number-style>
        <number:number-style style:name="N3"><style:text-properties fo:color="#ff0000"/><number:text>-</number:text><number:number number:decimal-places="2" number:min-integer-digits="1"/><style:map style:condition="value()&gt;=0" style:apply-style-name="N3P0"/></number:number-style>
        <number:time-style style:name="N4" number:truncate-on-overflow="false"><number:hours/><number:text>:</number:text><number:minutes number:style="long"/></number:time-style>
        <style:style style:name="c1" style:family="table-cell" style:data-style-name="N1"/>
        <style:style style:name="c3" style:family="table-cell" style:data-style-name="N3"/>
        <style:style style:name="c4" style:family="table-cell" style:data-style-name="N4"/></office:automatic-styles>"##,
        r#"<table:table table:name="甲"><table:table-row>
        <table:table-cell table:style-name="c1" office:value-type="date" office:date-value="2024-02-29T18:00:00"/>
        <table:table-cell table:style-name="c3" office:value-type="float" office:value="-1.5"/>
        <table:table-cell table:style-name="c4" office:value-type="time" office:time-value="PT36H30M00S"/>
        <table:table-cell office:value-type="string"><text:p>一</text:p><text:p>二</text:p></table:table-cell>
        <table:table-cell table:formula="of:=[.B1]*2" office:value-type="float" office:value="-3"/>
        <table:table-cell office:value-type="boolean" office:boolean-value="true"/>
        </table:table-row></table:table>"#,
    );
    let (s, styles) = (sheet(&p), p.text("xl/styles.xml").unwrap());
    for want in [
        "<v>45351.75</v>",
        "<v>-1.5</v>",
        "<v>1.52083",
        "<v>-3</v>",
        "一\n二",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    for want in ["yyyy&quot;年&quot;m-dd", "#,##0.00;[Red]-0.00", "[h]:mm"] {
        assert!(styles.contains(want), "{want}\n{styles}");
    }
}

#[test]
fn merged_cells_share_their_frame() {
    let p = made(
        "spreadsheet",
        r##"<office:automatic-styles><style:style style:name="c1" style:family="table-cell"><style:table-cell-properties fo:border="1pt solid #000000"/></style:style></office:automatic-styles>"##,
        r#"<table:table table:name="甲"><table:table-row><table:table-cell table:style-name="c1" table:number-columns-spanned="2" table:number-rows-spanned="1" office:value-type="string"><text:p>宽</text:p></table:table-cell><table:covered-table-cell/></table:table-row></table:table>"#,
    );
    let s = sheet(&p);
    assert!(s.contains(r#"<mergeCell ref="A1:B1"/>"#), "{s}");
    let style = |cell: &str| {
        s.split(&format!("r=\"{cell}\""))
            .nth(1)
            .and_then(|t| t.split("s=\"").nth(1)?.split('"').next().map(str::to_owned))
    };
    assert_eq!(style("A1"), style("B1"));
}

#[test]
fn conditions_and_sparklines() {
    let p = made(
        "spreadsheet",
        r##"<office:styles><style:style style:name="Bad" style:display-name="坏" style:family="table-cell"><style:text-properties fo:color="#cc0000"/></style:style></office:styles>"##,
        r##"<table:table table:name="甲"><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row>
        <calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="甲.A1:甲.A9">
        <calcext:condition calcext:apply-style-name="坏" calcext:value="between(1,MAX(2,3))" calcext:base-cell-address="甲.A1"/>
        <calcext:condition calcext:apply-style-name="坏" calcext:value="formula-is([.$A1]&gt;3)" calcext:base-cell-address="甲.A1"/>
        </calcext:conditional-format></calcext:conditional-formats>
        <calcext:sparkline-groups><calcext:sparkline-group calcext:type="column" calcext:color-series="#112233"><calcext:sparklines><calcext:sparkline calcext:cell-address="甲.C1" calcext:data-range="甲.A1:甲.A9"/></calcext:sparklines></calcext:sparkline-group></calcext:sparkline-groups>
        </table:table>"##,
    );
    let s = sheet(&p);
    for want in [
        r#"operator="between""#,
        "<formula>1</formula><formula>MAX(2,3)</formula>",
        r#"type="expression""#,
        r#"home="A1""#,
        "$A1&gt;3",
        r#"type="column""#,
        "C1</",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    assert!(p.text("xl/styles.xml").unwrap().contains("CC0000"));
}

#[test]
fn sheets_keep_their_direction_colour_and_hints() {
    let p = made(
        "spreadsheet",
        r##"<office:automatic-styles>
        <style:style style:name="ta" style:family="table"><style:table-properties style:writing-mode="rl-tb" table:tab-color="#ff8800"/></style:style>
        <style:style style:name="c1" style:family="table-cell"><style:table-cell-properties style:diagonal-bl-tr="1pt solid #000000" style:diagonal-tl-br="1pt solid #000000"/><style:text-properties style:text-underline-style="solid" style:text-underline-type="double"/></style:style>
        </office:automatic-styles>"##,
        r#"<table:content-validations><table:content-validation table:name="v1"><table:help-message table:title="日期" table:display="true"><text:p>写今天</text:p></table:help-message></table:content-validation></table:content-validations>
        <table:table table:name="甲" table:style-name="ta">
        <table:table-row><table:table-cell table:style-name="c1" office:value-type="string"><text:p>一</text:p><text:p>    二</text:p></table:table-cell><table:table-cell table:content-validation-name="v1"/></table:table-row>
        <table:table-row table:visibility="filter"><table:table-cell office:value-type="float" office:value="1"/></table:table-row>
        </table:table>"#,
    );
    let (s, styles) = (sheet(&p), p.text("xl/styles.xml").unwrap());
    for want in [
        r#"rightToLeft="1""#,
        "<tabColor rgb=\"FFFF8800\"/>",
        "一\n    二",
        r#"promptTitle="日期" prompt="写今天" sqref="B1:B1""#,
        "<filterColumn/>",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    for want in [r#"diagonalUp="1" diagonalDown="1""#, r#"<u val="double"/>"#] {
        assert!(styles.contains(want), "{want}\n{styles}");
    }
}

#[test]
fn packages_without_their_mark_are_known() {
    use std::io::{Cursor, Write};
    let made = |files: &[(&str, &str)]| {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    };
    let mime = "application/vnd.oasis.opendocument.spreadsheet";
    let list = format!(
        r#"<manifest:manifest xmlns:manifest="m"><manifest:file-entry manifest:full-path="/" manifest:media-type="{mime}"/></manifest:manifest>"#
    );
    // 压缩过、不在最前面；只剩清单里写着。
    let late = made(&[("content.xml", "<a/>"), ("mimetype", mime)]);
    let list = made(&[("content.xml", "<a/>"), ("META-INF/manifest.xml", &list)]);
    for b in [&late, &list] {
        assert!(sniff(b) && is_sheet(b));
    }
    assert!(!sniff(&made(&[("content.xml", "<a/>"), ("a.txt", "b")])));
}

fn document(p: &Package) -> String {
    p.text("word/document.xml").unwrap()
}

#[test]
fn text_keeps_lists_sections_and_breaks() {
    let p = made(
        "text",
        r##"<office:automatic-styles>
        <style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:break-before="page" fo:text-align="center" fo:margin-left="1cm"/></style:style>
        <style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold" fo:color="#ff0000" fo:font-size="14pt"/></style:style>
        <text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-0.6cm" fo:margin-left="1.2cm"/></style:list-level-properties></text:list-level-style-number></text:list-style>
        <style:style style:name="S1" style:family="section"><style:section-properties><style:columns fo:column-count="2" fo:column-gap="1cm"/></style:section-properties></style:style>
        </office:automatic-styles>"##,
        r#"<text:p>头<text:s text:c="3"/>尾<text:tab/><text:line-break/></text:p>
        <text:p text:style-name="P1">中<text:span text:style-name="T1">红</text:span></text:p>
        <text:list text:style-name="L1"><text:list-item><text:p>甲</text:p></text:list-item><text:list-item><text:p>乙</text:p></text:list-item></text:list>
        <text:section text:style-name="S1"><text:p>两栏</text:p></text:section>"#,
    );
    let d = document(&p);
    for want in [
        "<t xml:space=\"preserve\">   </t>",
        "<tab/>",
        "<cols num=\"2\"",
        "left=\"680\" right=\"0\" hanging=\"340\"",
        "<br/>",
        "FF0000",
        "甲",
        "乙",
    ] {
        assert!(d.contains(want), "{want}\n{d}");
    }
    assert_eq!(d.matches("<pageBreakBefore/>").count(), 1);
    let numbers = p.text("word/numbering.xml").unwrap();
    assert!(
        numbers.contains("decimal") && numbers.contains("%1."),
        "{numbers}"
    );
}

#[test]
fn tables_span_rows_and_columns() {
    let p = made(
        "text",
        "",
        r#"<table:table><table:table-column table:number-columns-repeated="3"/>
        <table:table-row><table:table-cell table:number-rows-spanned="2"><text:p>高</text:p></table:table-cell><table:table-cell table:number-columns-spanned="2"><text:p>宽</text:p></table:table-cell><table:covered-table-cell/></table:table-row>
        <table:table-row><table:covered-table-cell/><table:table-cell><text:p>一</text:p></table:table-cell><table:table-cell><text:p>二</text:p></table:table-cell></table:table-row></table:table>"#,
    );
    let d = document(&p);
    assert!(
        d.contains("gridSpan") && d.matches("vMerge").count() == 2,
        "{d}"
    );
    let at = |s: &str| d.find(s).unwrap_or_else(|| panic!("{s}\n{d}"));
    assert!(at("高") < at("宽") && at("宽") < at("一") && at("一") < at("二"));
}

#[test]
fn slides_place_their_shapes() {
    let p = made(
        "presentation",
        r##"<office:automatic-styles>
        <style:page-layout style:name="PM1"><style:page-layout-properties fo:page-width="25.4cm" fo:page-height="19.05cm"/></style:page-layout>
        <style:style style:name="g1" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#00aa00" draw:stroke="none"/></style:style>
        </office:automatic-styles><office:master-styles><style:master-page style:name="M" style:page-layout-name="PM1"/></office:master-styles>"##,
        r#"<draw:page draw:name="第一页" draw:master-page-name="M"><draw:custom-shape draw:style-name="g1" svg:x="2.54cm" svg:y="1in" svg:width="5.08cm" svg:height="72pt"><svg:title>框</svg:title><svg:desc>绿色的“框”</svg:desc><text:p>你好</text:p><draw:enhanced-geometry svg:viewBox="0 0 21600 21600" draw:type="rectangle" draw:enhanced-path="M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N"/></draw:custom-shape></draw:page>
        <draw:page draw:master-page-name="M"/>"#,
    );
    assert_eq!(
        p.names()
            .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
            .count(),
        2
    );
    let s = p.text("ppt/slides/slide1.xml").unwrap();
    for want in [
        r#" cx="9144000" cy="6858000">"#,
        r#"<off x="914400" y="914400"/>"#,
        r#"<ext cx="1828800" cy="914400"/>"#,
        "00AA00",
        "你好",
        r#"<cNvPr descr="绿色的“框”"/>"#,
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
}

#[test]
fn slides_have_notes_and_shapes_may_sit_on_a_page() {
    let p = made(
        "presentation",
        "",
        r#"<draw:page draw:name="一"><presentation:notes><draw:frame presentation:class="notes"><draw:text-box><text:p>先问好</text:p><text:p>再翻页</text:p></draw:text-box></draw:frame>
        <draw:frame presentation:class="page-number"><draw:text-box><text:p>9</text:p></draw:text-box></draw:frame></presentation:notes></draw:page>"#,
    );
    let n = p.text("ppt/notesSlides/notesSlide1.xml").unwrap();
    assert!(
        n.contains("<t>先问好</t>") && n.contains("<t>再翻页</t>") && !n.contains('9'),
        "{n}"
    );
    let shape = |n: u8| {
        format!(
            r#"<draw:rect text:anchor-type="page" text:anchor-page-number="{n}" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"/>"#
        )
    };
    let p = made(
        "text",
        "",
        &format!("{}{}<text:p>字</text:p>", shape(1), shape(3)),
    );
    let d = document(&p);
    assert_eq!(d.matches("<anchor ").count(), 2, "{d}");
    assert_eq!(d.matches(" onPage=\"2\"").count(), 1, "{d}");
}

/// 形状先转再翻；渐变不跟着转；发光、柔边、立体、阴影线、半透明的图片都带过去。
#[test]
fn slides_keep_turns_and_effects() {
    let style = |n: &str, p: &str| {
        format!(
            r#"<style:style style:name="{n}" style:family="graphic"><style:graphic-properties {p}/></style:style>"#
        )
    };
    let styles = format!(
        r##"<office:styles><draw:gradient draw:name="G" draw:style="linear" draw:start-color="#ffffff" draw:end-color="#00b050" draw:angle="0deg"/><draw:hatch draw:name="H" draw:style="double" draw:color="#ff0000" draw:distance="0.1cm" draw:rotation="450"/></office:styles><office:automatic-styles>{}{}{}</office:automatic-styles>"##,
        style("g1", r#"draw:fill="gradient" draw:fill-gradient-name="G""#),
        style(
            "g2",
            r##"draw:fill="hatch" draw:fill-hatch-name="H" loext:glow-radius="0.1in" loext:glow-color="#70ad47" loext:glow-transparency="40%" loext:softedge-radius="0.1in" draw:shadow="visible" draw:shadow-offset-x="1in" draw:shadow-offset-y="0in" loext:shadow-blur="0.1in""##
        ),
        style(
            "g3",
            r##"draw:fill="solid" draw:fill-color="#ed7d31" draw:secondary-fill-color="#aa0000""##
        ),
    );
    let shape = |style: &str, turn: &str, geometry: &str| {
        format!(
            r#"<draw:custom-shape draw:style-name="{style}" svg:width="4cm" svg:height="2cm" draw:transform="{turn} translate (5cm 5cm)"><draw:enhanced-geometry svg:viewBox="0 0 21600 21600" draw:type="rectangle" draw:enhanced-path="M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N" {geometry}/></draw:custom-shape>"#
        )
    };
    let p = made(
        "presentation",
        &styles,
        &format!(
            "<draw:page>{}{}{}</draw:page>",
            shape(
                "g1",
                "rotate (-0.5235987756)",
                r#"draw:mirror-horizontal="true""#
            ),
            shape("g2", "rotate (-0.5235987756)", ""),
            shape(
                "g3",
                "",
                r#"draw:extrusion="true" draw:extrusion-depth="1in 0" draw:extrusion-color="true" draw:extrusion-rotation-angle="-18 -26" draw:extrusion-skew="0 0""#
            ),
        ),
    );
    let s = p.text("ppt/slides/slide1.xml").unwrap();
    for want in [
        // 只往一边翻过的，看上去往回转。
        r#"rot="19800000" flipH="1""#,
        r#"rot="1800000""#,
        r#"<gradFill rotWithShape="0">"#,
        r#"<lin ang="5400000" scaled="0"/>"#,
        r#"<glow rad="91440"><srgbClr val="70AD47"><alpha val="60000"/>"#,
        r#"<softEdge rad="91440"/>"#,
        r#"<outerShdw blurRad="91440" dist="914400""#,
        "hatch:2.8",
        r#"<rot lat="1080000" lon="20040000" rev="0"/>"#,
        r#"<sp3d extrusionH="914400" prstMaterial="legacyMatte"><extrusionClr><srgbClr val="AA0000"/>"#,
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
}

/// 绘图：每页有自己的大小；藏起来的图层不画；尺寸线写出长度；标注有引线；沿路径写的字留着路径。
#[test]
fn drawings_keep_their_pages_and_marks() {
    let layout = |name: &str, w: &str, h: &str| {
        format!(
            r#"<style:page-layout style:name="{name}"><style:page-layout-properties fo:page-width="{w}" fo:page-height="{h}"/></style:page-layout>"#
        )
    };
    let styles = format!(
        r##"<office:automatic-styles>{}{}
        <style:style style:name="g1" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#00aa00"/></style:style>
        <style:style style:name="m1" style:family="graphic"><style:graphic-properties draw:unit="mm" draw:show-unit="true" draw:decimal-places="0"/></style:style>
        </office:automatic-styles><office:master-styles>
        <draw:layer-set><draw:layer draw:name="layout"/><draw:layer draw:name="草稿" draw:display="none"/></draw:layer-set>
        <style:master-page style:name="A" style:page-layout-name="PA"/><style:master-page style:name="B" style:page-layout-name="PB"/></office:master-styles>"##,
        layout("PA", "20cm", "10cm"),
        layout("PB", "10cm", "20cm"),
    );
    let p = made(
        "drawing",
        &styles,
        r#"<draw:page draw:name="横页" draw:master-page-name="A">
        <draw:rect draw:style-name="g1" draw:layer="草稿" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><text:p>看不见</text:p></draw:rect>
        <draw:rect draw:style-name="g1" draw:layer="layout" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><text:p>看得见</text:p></draw:rect>
        <draw:measure draw:style-name="m1" svg:x1="2cm" svg:y1="5cm" svg:x2="7cm" svg:y2="5cm"><text:p><text:measure text:kind="value">50</text:measure></text:p></draw:measure>
        <draw:line draw:style-name="g1" svg:x1="5cm" svg:y1="4cm" svg:x2="1cm" svg:y2="8cm"><text:p>线上的字</text:p></draw:line>
        </draw:page><draw:page draw:name="竖页" draw:master-page-name="B"><draw:custom-shape draw:style-name="g1" svg:x="1cm" svg:y="1cm" svg:width="5cm" svg:height="2cm"><text:p>弯的字</text:p><draw:enhanced-geometry svg:viewBox="0 0 21600 21600" draw:type="fontwork-arch-up-curve" draw:text-path="true" draw:enhanced-path="M 0 10800 C 0 0 21600 0 21600 10800 N"/></draw:custom-shape></draw:page>"#,
    );
    let one = p.text("ppt/slides/slide1.xml").unwrap();
    let two = p.text("ppt/slides/slide2.xml").unwrap();
    assert!(
        one.contains(r#"cx="7200000""#) && one.contains(r#"cy="3600000""#),
        "{one}"
    );
    assert!(
        two.contains(r#"cx="3600000""#) && two.contains(r#"cy="7200000""#),
        "{two}"
    );
    assert!(one.contains("看得见") && !one.contains("看不见"), "{one}");
    // 从右上画到左下的线，字往右上斜着写，不倒过来。
    let words = one.split("<sp>").find(|s| s.contains("线上的字")).unwrap();
    assert!(words.contains(r#"<xfrm rot="18900000">"#), "{words}");
    assert!(one.contains("50"), "{one}");
    assert!(
        two.contains("弯的字") && two.contains("<prstTxWarp") && two.contains(" d=\"M"),
        "{two}"
    );
}

#[test]
fn a_bare_equation_is_a_document() {
    let x = r#"<?xml version="1.0"?><math xmlns="http://www.w3.org/1998/Math/MathML"><semantics><mfrac><mi>a</mi><mn>2</mn></mfrac></semantics></math>"#;
    let mut o = Odf::default();
    let root = o.tree(x.into(), false).unwrap();
    let o = o.sorted(&root).unwrap();
    let p = Maker::new(&o, o.kind).document().unwrap();
    let d = document(&p);
    assert!(d.contains("mfrac") || d.contains("<f>"), "{d}");
}

#[test]
fn lengths_and_colours() {
    assert_eq!(length("2.54cm").map(f64::round), Some(72.0));
    assert_eq!(length("1in"), Some(72.0));
    assert_eq!(length("12pt"), Some(12.0));
    assert_eq!(length("auto"), None);
    assert_eq!(percent("150%"), Some(1.5));
    assert_eq!(ink("#a1b2c3").as_deref(), Some("A1B2C3"));
    assert_eq!(ink("transparent"), None);
}

#[test]
fn rubbish_is_refused() {
    for x in [
        "",
        "PK\u{3}\u{4}",
        "<office:document",
        "<?xml version=\"1.0\"?><office:document></office:document>",
    ] {
        assert!(convert(x.as_bytes()).is_err());
    }
}
