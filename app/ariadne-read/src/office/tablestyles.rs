//! PowerPoint 自带的表格样式。文件里往往只写一个编号，内容要自己知道；
//! 这里照 PowerPoint 存进文件时的写法拼出来，和文件里带着的同样处理。

use super::xml::{El, parse};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bare,
    Grid,
    Themed1,
    Themed2,
    Light1,
    Light2,
    Light3,
    Medium1,
    Medium2,
    Medium3,
    Medium4,
    Dark1,
    Dark2,
}

/// 编号、样子、用第几种强调色（0 是不用）。
const LIST: [(&str, Kind, u8); 74] = {
    use Kind::*;
    [
        ("2D5ABB26-0587-4C30-8999-92F81FD0307C", Bare, 0),
        ("5940675A-B579-460E-94D1-54222C63F5DA", Grid, 0),
        ("3C2FFA5D-87B4-456A-9821-1D502468CF0F", Themed1, 1),
        ("284E427A-3D55-4303-BF80-6455036E1DE7", Themed1, 2),
        ("69C7853C-536D-4A76-A0AE-DD22124D55A5", Themed1, 3),
        ("775DCB02-9BB8-47FD-8907-85C794F793BA", Themed1, 4),
        ("35758FB7-9AC5-4552-8A53-C91805E547FA", Themed1, 5),
        ("08FB837D-C827-4EFA-A057-4D05807E0F7C", Themed1, 6),
        ("D113A9D2-9D6B-4929-AA2D-F23B5EE8CBE7", Themed2, 1),
        ("18603FDC-E32A-4AB5-989C-0864C3EAD2B8", Themed2, 2),
        ("306799F8-075E-4A3A-A7F6-7FBC6576F1A4", Themed2, 3),
        ("E269D01E-BC32-4049-B463-5C60D7B0CCD2", Themed2, 4),
        ("327F97BB-C833-4FB7-BDE5-3F7075034690", Themed2, 5),
        ("638B1855-1B75-4FBE-930C-398BA8C253C6", Themed2, 6),
        ("9D7B26C5-4107-4FEC-AEDC-1716B250A1EF", Light1, 0),
        ("3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5", Light1, 1),
        ("0E3FDE45-AF77-4B5C-9715-49D594BDF05E", Light1, 2),
        ("C083E6E3-FA7D-4D7B-A595-EF9225AFEA82", Light1, 3),
        ("D27102A9-8310-4765-A935-A1911B00CA55", Light1, 4),
        ("5FD0F851-EC5A-4D38-B0AD-8093EC10F338", Light1, 5),
        ("68D230F3-CF80-4859-8CE7-A43EE81993B5", Light1, 6),
        ("7E9639D4-E3E2-4D34-9284-5A2195B3D0D7", Light2, 0),
        ("69012ECD-51FC-41F1-AA8D-1B2483CD663E", Light2, 1),
        ("72833802-FEF1-4C79-8D5D-14CF1EAF98D9", Light2, 2),
        ("F2DE63D5-997A-4646-A377-4702673A728D", Light2, 3),
        ("17292A2E-F333-43FB-9621-5CBBE7FDCDCB", Light2, 4),
        ("5A111915-BE36-4E01-A7E5-04B1672EAD32", Light2, 5),
        ("912C8C85-51F0-491E-9774-3900AFEF0FD7", Light2, 6),
        ("616DA210-FB5B-4158-B5E0-FEB733F419BA", Light3, 0),
        ("BC89EF96-8CEA-46FF-86C4-4CE0E7609802", Light3, 1),
        ("5DA37D80-6434-44D0-A028-1B22A696006F", Light3, 2),
        ("8799B23B-EC83-4686-B30A-512413B5E67A", Light3, 3),
        ("ED083AE6-46FA-4A59-8FB0-9F97EB10719F", Light3, 4),
        ("BDBED569-4797-4DF1-A0F4-6AAB3CD982D8", Light3, 5),
        ("E8B1032C-EA38-4F05-BA0D-38AFFFC7BED3", Light3, 6),
        ("793D81CF-94F2-401A-BA57-92F5A7B2D0C5", Medium1, 0),
        ("B301B821-A1FF-4177-AEE7-76D212191A09", Medium1, 1),
        ("9DCAF9ED-07DC-4A11-8D7F-57B35C25682E", Medium1, 2),
        ("1FECB4D8-DB02-4DC6-A0A2-4F2EBAE1DC90", Medium1, 3),
        ("1E171933-4619-4E11-9A3F-F7608DF75F80", Medium1, 4),
        ("FABFCF23-3B69-468F-B69F-88F6DE6A72F2", Medium1, 5),
        ("10A1B5D5-9B99-4C35-A422-299274C87663", Medium1, 6),
        ("073A0DAA-6AF3-43AB-8588-CEC1D06C72B9", Medium2, 0),
        ("5C22544A-7EE6-4342-B048-85BDC9FD1C3A", Medium2, 1),
        ("21E4AEA4-8DFA-4A89-87EB-49C32662AFE0", Medium2, 2),
        ("F5AB1C69-6EDB-4FF4-983F-18BD219EF322", Medium2, 3),
        ("00A15C55-8517-42AA-B614-E9B94910E393", Medium2, 4),
        ("7DF18680-E054-41AD-8BC1-D1AEF772440D", Medium2, 5),
        ("93296810-A885-4BE3-A3E7-6D5BEEA58F35", Medium2, 6),
        ("8EC20E35-A176-4012-BC5E-935CFFF8708E", Medium3, 0),
        ("6E25E649-3F16-4E02-A733-19D2CDBF48F0", Medium3, 1),
        ("85BE263C-DBD7-4A20-BB59-AAB30ACAA65A", Medium3, 2),
        ("EB344D84-9AFB-497E-A393-DC336BA19D2E", Medium3, 3),
        ("EB9631B5-78F2-41C9-869B-9F39066F8104", Medium3, 4),
        ("74C1A8A3-306A-4EB7-A6B1-4F7E0EB9C5D6", Medium3, 5),
        ("2A488322-F2BA-4B5B-9748-0D474271808F", Medium3, 6),
        ("D7AC3CCA-C797-4891-BE02-D94E43425B78", Medium4, 0),
        ("69CF1AB2-1976-4502-BF36-3FF5EA218861", Medium4, 1),
        ("8A107856-5554-42FB-B03E-39F5DBC370BA", Medium4, 2),
        ("0505E3EF-67EA-436B-97B2-0124C06EBD24", Medium4, 3),
        ("C4B1156A-380E-4F78-BDF5-A606A8083BF9", Medium4, 4),
        ("22838BEF-8BB2-4498-84A7-C5851F593DF1", Medium4, 5),
        ("16D9F66E-5EB9-4882-86FB-DCBF35E3C3E4", Medium4, 6),
        ("E8034E78-7F5D-4C2E-B375-FC64B27BC917", Dark1, 0),
        ("125E5076-3810-47DD-B79F-674D7AD40C01", Dark1, 1),
        ("37CE84F3-28C3-443E-9E96-99CF82512B78", Dark1, 2),
        ("D03447BB-5D67-496B-8E87-E561075AD55C", Dark1, 3),
        ("E929F9F4-4A8F-4326-A1B4-22849713DDAB", Dark1, 4),
        ("8FD4443E-F989-4FC4-A0C8-D5A2AF1F390B", Dark1, 5),
        ("AF606853-7671-496A-8E4F-DF71F8EC918B", Dark1, 6),
        ("5202B0CA-FC54-4496-8BCA-5EF66A818D29", Dark2, 0),
        ("0660B408-B3CF-4A94-85FC-2B1E0A45F4A2", Dark2, 1),
        ("91EBBBCC-DAD2-459C-BE2E-F6DE35CF9A28", Dark2, 3),
        ("46F890A9-2807-4EBB-B81D-B2AA78EC7F39", Dark2, 5),
    ]
};

/// 颜色，和改它的一步（`("tint", 20)` 是淡到两成）。
type Ink<'a> = (&'a str, Option<(&'a str, u32)>);

fn ink((name, change): Ink<'_>) -> String {
    let change = change.map_or_else(String::new, |(how, v)| {
        format!(r#"<{how} val="{}"/>"#, v * 1000)
    });
    format!(r#"<solidFill><schemeClr val="{name}">{change}</schemeClr></solidFill>"#)
}

const OUTER: [&str; 4] = ["left", "right", "top", "bottom"];
const ALL: [&str; 6] = ["left", "right", "top", "bottom", "insideH", "insideV"];

/// `sides` 这几条边，`w` 是线宽（EMU）；50800 的是双线。
fn edges(sides: &[&str], w: u32, color: Ink<'_>) -> String {
    let kind = if w == 50800 { "dbl" } else { "sng" };
    let ln = format!(r#"<ln w="{w}" cmpd="{kind}">{}</ln>"#, ink(color));
    sides.iter().map(|s| format!("<{s}>{ln}</{s}>")).collect()
}

#[derive(Default)]
struct Style(String);

impl Style {
    /// 表的一块：字的颜色（粗不粗）、边线、底色。
    fn part(
        &mut self,
        name: &str,
        text: Option<&str>,
        bold: bool,
        edges: &str,
        fill: Option<Ink<'_>>,
    ) {
        let text = text.map_or_else(String::new, |t| format!(r#"<schemeClr val="{t}"/>"#));
        let bold = if bold { r#" b="on""# } else { "" };
        let fill = fill.map_or_else(String::new, |f| format!("<fill>{}</fill>", ink(f)));
        self.0 += &format!(
            "<{name}><tcTxStyle{bold}>{text}</tcTxStyle><tcStyle><tcBdr>{edges}</tcBdr>{fill}</tcStyle></{name}>"
        );
    }

    fn bands(&mut self, fill: Ink<'_>) {
        self.part("band1H", None, false, "", Some(fill));
        self.part("band1V", None, false, "", Some(fill));
    }

    fn columns(&mut self, text: Option<&str>, fill: Option<Ink<'_>>) {
        self.part("lastCol", text, true, "", fill);
        self.part("firstCol", text, true, "", fill);
    }
}

pub fn built_in(id: &str) -> Option<El> {
    let id = id.trim_matches(['{', '}', ' ']);
    let (_, kind, n) = LIST.iter().find(|l| l.0.eq_ignore_ascii_case(id))?;
    let named = format!("accent{n}");
    // 不用强调色的，用文字的颜色。
    let or = |plain: &'static str| if *n == 0 { plain } else { named.as_str() };
    let mut s = Style::default();
    const THIN: u32 = 12700;
    match kind {
        Kind::Bare => s.part("wholeTbl", Some("tx1"), false, "", None),
        Kind::Grid => {
            let e = edges(&ALL, THIN, ("tx1", None));
            s.part("wholeTbl", Some("tx1"), false, &e, None);
        }
        Kind::Themed1 => {
            let a = (or("dk1"), None);
            s.part("wholeTbl", Some("dk1"), false, &edges(&ALL, THIN, a), None);
            s.bands((a.0, Some(("alpha", 40))));
            s.columns(None, None);
            s.part("lastRow", None, true, &edges(&["top"], 25400, a), None);
            s.part("firstRow", Some("lt1"), true, "", Some(a));
        }
        Kind::Themed2 => {
            let (a, white) = (or("dk1"), ("lt1", None));
            s.0 += &format!("<tblBg><fill>{}</fill></tblBg>", ink((a, None)));
            let e = edges(&OUTER, THIN, (a, Some(("tint", 50))));
            s.part("wholeTbl", Some("lt1"), false, &e, None);
            s.bands(("lt1", Some(("alpha", 20))));
            s.part("lastCol", None, true, &edges(&["left"], 25400, white), None);
            s.part(
                "firstCol",
                None,
                true,
                &edges(&["right"], 25400, white),
                None,
            );
            s.part("lastRow", None, true, &edges(&["top"], 25400, white), None);
            let e = edges(&["bottom"], 38100, white);
            s.part("firstRow", None, true, &e, None);
        }
        Kind::Light1 => {
            let a = (or("tx1"), None);
            let e = edges(&["top", "bottom"], THIN, a);
            s.part("wholeTbl", Some("tx1"), false, &e, None);
            s.bands((a.0, Some(("alpha", 20))));
            s.columns(None, None);
            s.part("lastRow", None, true, &edges(&["top"], THIN, a), None);
            s.part("firstRow", None, true, &edges(&["bottom"], THIN, a), None);
        }
        Kind::Light2 => {
            let a = (or("tx1"), None);
            s.part(
                "wholeTbl",
                Some("tx1"),
                false,
                &edges(&OUTER, THIN, a),
                None,
            );
            let e = edges(&["top", "bottom"], THIN, a);
            s.part("band1H", None, false, &e, None);
            let e = edges(&["left", "right"], THIN, a);
            s.part("band1V", None, false, &e, None);
            s.part("band2V", None, false, &e, None);
            s.columns(None, None);
            s.part("lastRow", None, true, &edges(&["top"], 50800, a), None);
            s.part("firstRow", Some("bg1"), true, "", Some(a));
        }
        Kind::Light3 => {
            let a = (or("tx1"), None);
            s.part("wholeTbl", Some("tx1"), false, &edges(&ALL, THIN, a), None);
            s.bands((a.0, Some(("alpha", 20))));
            s.columns(None, None);
            s.part("lastRow", None, true, &edges(&["top"], 50800, a), None);
            let e = edges(&["bottom"], 25400, a);
            s.part("firstRow", Some(a.0), true, &e, None);
        }
        Kind::Medium1 => {
            let (a, white) = ((or("dk1"), None), ("lt1", None));
            let e = edges(&["left", "right", "top", "bottom", "insideH"], THIN, a);
            s.part("wholeTbl", Some("dk1"), false, &e, Some(white));
            s.bands((a.0, Some(("tint", 20))));
            s.columns(None, None);
            let e = edges(&["top"], 50800, a);
            s.part("lastRow", None, true, &e, Some(white));
            s.part("firstRow", Some("lt1"), true, "", Some(a));
        }
        Kind::Medium2 => {
            let (a, white) = ((or("dk1"), None), ("lt1", None));
            let tint = |v| Some((a.0, Some(("tint", v))));
            let e = edges(&ALL, THIN, white);
            s.part("wholeTbl", Some("dk1"), false, &e, tint(20));
            s.bands((a.0, Some(("tint", 40))));
            s.columns(Some("lt1"), Some(a));
            let e = edges(&["top"], 38100, white);
            s.part("lastRow", Some("lt1"), true, &e, Some(a));
            let e = edges(&["bottom"], 38100, white);
            s.part("firstRow", Some("lt1"), true, &e, Some(a));
        }
        Kind::Medium3 => {
            let (a, dark, white) = ((or("dk1"), None), ("dk1", None), ("lt1", None));
            let e = edges(&["top", "bottom"], 25400, dark);
            s.part("wholeTbl", Some("dk1"), false, &e, Some(white));
            s.bands(("dk1", Some(("tint", 20))));
            s.columns(Some("lt1"), Some(a));
            let e = edges(&["top"], 50800, dark);
            s.part("lastRow", None, true, &e, Some(white));
            // 末行是白底，它两头的字不能跟着首末列变白。
            s.part("seCell", Some("dk1"), true, "", None);
            s.part("swCell", Some("dk1"), true, "", None);
            let e = edges(&["bottom"], 25400, dark);
            s.part("firstRow", Some("lt1"), true, &e, Some(a));
        }
        Kind::Medium4 => {
            let a = (or("dk1"), None);
            let tint = |v| (a.0, Some(("tint", v)));
            let e = edges(&ALL, THIN, a);
            s.part("wholeTbl", Some("dk1"), false, &e, Some(tint(20)));
            s.bands(tint(40));
            s.columns(None, None);
            let e = edges(&["top"], 25400, a);
            s.part("lastRow", None, true, &e, Some(tint(20)));
            s.part("firstRow", Some(a.0), true, "", Some(tint(20)));
        }
        Kind::Dark1 => {
            let (a, white) = (or("dk1"), ("lt1", None));
            // 深的一档档加深；没有强调色的，是一档档变淡的黑。
            let (text, body, band, side, foot) = if *n == 0 {
                let t = |v| (a, Some(("tint", v)));
                ("dk1", t(20), t(40), t(60), t(60))
            } else {
                let d = |v| (a, Some(("shade", v)));
                ("lt1", (a, None), d(60), d(60), d(40))
            };
            s.part("wholeTbl", Some(text), false, "", Some(body));
            s.bands(band);
            let e = edges(&["left"], 25400, white);
            s.part("lastCol", Some("lt1"), true, &e, Some(side));
            let e = edges(&["right"], 25400, white);
            s.part("firstCol", Some("lt1"), true, &e, Some(side));
            let e = edges(&["top"], 25400, white);
            s.part("lastRow", Some("lt1"), true, &e, Some(foot));
            let e = edges(&["bottom"], 25400, white);
            s.part("firstRow", Some("lt1"), true, &e, Some(("dk1", None)));
        }
        Kind::Dark2 => {
            let a = or("dk1");
            let tint = |v| (a, Some(("tint", v)));
            // 表头用紧挨着的下一种强调色。
            let head = format!("accent{}", n + 1);
            let head = if *n == 0 { "dk1" } else { &head };
            s.part("wholeTbl", Some("dk1"), false, "", Some(tint(20)));
            s.bands(tint(40));
            s.columns(None, None);
            let e = edges(&["top"], 50800, ("dk1", None));
            s.part("lastRow", None, true, &e, Some(tint(20)));
            s.part("firstRow", Some("lt1"), true, "", Some((head, None)));
        }
    }
    parse(&format!("<tblStyle>{}</tblStyle>", s.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_style_reads() {
        for (i, (id, ..)) in LIST.iter().enumerate() {
            let s = built_in(&format!("{{{id}}}")).unwrap();
            assert!(s.kid("wholeTbl").is_some(), "{id}");
            assert_eq!(LIST.iter().position(|l| l.0 == *id), Some(i), "{id}");
        }
        assert!(built_in("{00000000-0000-0000-0000-000000000000}").is_none());
        let s = built_in("{0660b408-b3cf-4a94-85fc-2b1e0a45f4a2}").unwrap();
        let head = s.down("firstRow/tcStyle/fill/solidFill/schemeClr").unwrap();
        assert_eq!(head.at("val"), Some("accent2"));
    }
}
