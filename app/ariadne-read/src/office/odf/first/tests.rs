use specular_office::fixture::zip;

use super::*;

const NS: &str = "xmlns:office=\"http://openoffice.org/2000/office\" xmlns:style=\"http://openoffice.org/2000/style\" \
    xmlns:text=\"http://openoffice.org/2000/text\" xmlns:table=\"http://openoffice.org/2000/table\" \
    xmlns:draw=\"http://openoffice.org/2000/drawing\" xmlns:svg=\"http://www.w3.org/2000/svg\" \
    xmlns:fo=\"http://www.w3.org/1999/XSL/Format\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"";

fn file(kind: &str, class: &str, auto: &str, body: &str) -> Vec<u8> {
    let doc = format!(
        "<?xml version=\"1.0\"?><!DOCTYPE office:document-content PUBLIC \"x\" \"office.dtd\">\
         <office:document-content {NS} office:class=\"{class}\">\
         <office:automatic-styles>{auto}</office:automatic-styles>\
         <office:body>{body}</office:body></office:document-content>"
    );
    let kind = format!("application/vnd.sun.xml.{kind}");
    zip(&[
        ("mimetype", kind.as_bytes()),
        ("content.xml", doc.as_bytes()),
    ])
}

#[test]
fn a_letter() {
    let b = file(
        "writer",
        "text",
        "<style:style style:name=\"P1\" style:family=\"paragraph\"><style:properties \
         fo:text-align=\"center\" fo:background-color=\"#ffe0a0\" fo:color=\"#cc0000\" \
         style:text-underline=\"bold-dash\" style:text-background-color=\"#ffff00\"/></style:style>\
         <style:style style:name=\"fr\" style:family=\"graphics\"><style:properties \
         style:wrap=\"none\"/></style:style>",
        "<text:p text:style-name=\"P1\">One<text:tab-stop/>two<text:footnote>\
         <text:footnote-citation>1</text:footnote-citation><text:footnote-body><text:p>Note</text:p>\
         </text:footnote-body></text:footnote></text:p><text:p><draw:text-box \
         draw:style-name=\"fr\" text:anchor-type=\"paragraph\" svg:width=\"3cm\" svg:height=\"2cm\">\
         <text:p>In a box</text:p></draw:text-box></text:p>",
    );
    assert!(super::super::sniff(&b) && !super::super::is_sheet(&b));
    let p = super::super::convert(&b).unwrap();
    let s = p.text("word/document.xml").unwrap();
    for w in [
        "val=\"center\"",
        "fill=\"FFE0A0\"",
        "val=\"CC0000\"",
        "val=\"dash\"",
        "fill=\"FFFF00\"",
        "<tab/>",
        "<footnoteReference",
        "In a box",
    ] {
        assert!(s.contains(w), "{w}: {s}");
    }
}

#[test]
fn a_sheet() {
    let b = file(
        "calc",
        "spreadsheet",
        "",
        "<table:table table:name=\"S\"><table:table-row><table:table-cell \
         table:formula=\"=SUM([.B1:.B2])\" table:value-type=\"float\" table:value=\"4.5\">\
         <text:p>4.5</text:p></table:table-cell></table:table-row></table:table>",
    );
    assert!(super::super::is_sheet(&b));
    let p = super::super::convert(&b).unwrap();
    let name = p.names().find(|n| n.contains("worksheets/")).unwrap();
    let s = p.text(name).unwrap();
    assert!(s.contains("<v>4.5</v>"), "{s}");
}

#[test]
fn torn_and_new() {
    // 断了的补上，新写法的不动。
    let s = format!(
        "<office:document-content {NS} office:class=\"text\"><office:body><text:p>Half a sen"
    );
    let new = rewrite(&s).unwrap();
    assert!(
        new.contains("<office:text><text:p>Half a sen</text:p>"),
        "{new}"
    );
    assert!(rewrite("<a/>").is_none());
    let b = file(
        "impress",
        "presentation",
        "",
        "<draw:page><draw:image xlink:href=\"#Pictures/a.png\"/></draw:page>",
    );
    for n in 0..b.len() {
        let _ = super::super::convert(&b[..n]);
    }
}
