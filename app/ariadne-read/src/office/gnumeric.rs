//! Gnumeric 的表格：整本写在一个 XML 里，外面大多压了一层 gzip。换成 Excel 的零件。
//!
//! 公式和 Excel 的写法一样，但文件里不存算好的结果，要自己算。

use std::collections::HashMap;
use std::fmt::Write;

use roxmltree::Node;
use specular_decode::DecodeError;

use super::grid::letters;
use super::old::{NS, Parts};
use super::xml::{Package, escape};

const BOOK: &str = "xl/workbook.xml";
const COLS: usize = 16_384;
const ROWS: usize = 1_048_576;
/// 解开以后最多多大。
const MOST: u64 = 1 << 30;

type E<'a> = Node<'a, 'a>;

fn kid<'a>(n: E<'a>, name: &str) -> Option<E<'a>> {
    n.children().find(|k| k.tag_name().name() == name)
}

fn all<'a>(n: E<'a>, name: &'static str) -> impl Iterator<Item = E<'a>> {
    n.children().filter(move |k| k.tag_name().name() == name)
}

fn num(n: E<'_>, name: &str) -> Option<f64> {
    n.attribute(name)?.trim().parse().ok()
}

fn count(n: E<'_>, name: &str) -> Option<usize> {
    n.attribute(name)?.trim().parse().ok()
}

/// 开关：有写 `1` 的，也有写 `TRUE` 的。
fn on(n: E<'_>, name: &str) -> bool {
    matches!(n.attribute(name), Some("1" | "TRUE" | "true"))
}

/// 解开压着的那层，看是不是。
fn text(b: &[u8], limit: u64) -> Option<String> {
    let own;
    let b = if b.starts_with(&[0x1F, 0x8B]) {
        own = specular_archive::unpacked(b, limit).ok()?;
        &own
    } else {
        b
    };
    let head = String::from_utf8_lossy(&b[..b.len().min(2048)]).into_owned();
    (head.contains("Workbook") && head.contains("gnumeric")).then(|| super::old::xml_text(b))
}

/// 开头像不像：压着的只解开一点。
pub fn sniff(b: &[u8]) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    if b.starts_with(&[0x1F, 0x8B]) {
        let part = &b[..b.len().min(8192)];
        let mut all = flate2::read::GzDecoder::new(part).take(2048);
        // 只给了开头一截，读到头会报错，读出来的还是好的。
        let _ = all.read_to_end(&mut head);
    } else {
        head.extend_from_slice(&b[..b.len().min(2048)]);
    }
    let head = String::from_utf8_lossy(&head);
    head.contains("Workbook") && head.contains("gnumeric")
}

/// `FFFF:FFFF:0`，十六位一种颜色；新的后面还有透明度。
fn color(v: Option<&str>) -> Option<String> {
    let mut it = v?.split(':').map(|p| u32::from_str_radix(p.trim(), 16));
    let mut one = || Some(it.next()?.ok()?.min(0xFFFF) >> 8);
    let (r, g, b) = (one()?, one()?, one()?);
    Some(format!("{r:02X}{g:02X}{b:02X}"))
}

/// 图表里的颜色：`FF0000`、`FF0000FF`，或者 `#…`、`rgb(…)`；`auto` 是自动的。
fn paint(v: Option<&str>) -> Option<String> {
    let v = v?.trim_start_matches('#');
    if v.contains(':') {
        let p: Vec<u32> = (v.split(':'))
            .map(|p| u32::from_str_radix(p, 16).unwrap_or(0).min(255))
            .collect();
        let [r, g, b, ..] = p[..] else { return None };
        return Some(format!("{r:02X}{g:02X}{b:02X}"));
    }
    let hex = v.get(..6)?;
    (hex.bytes().all(|c| c.is_ascii_hexdigit())).then(|| hex.to_uppercase())
}

fn edge(n: &str) -> Option<&'static str> {
    Some(match n {
        "1" => "thin",
        "2" => "medium",
        "3" => "dashed",
        "4" => "dotted",
        "5" => "thick",
        "6" => "double",
        "7" => "hair",
        "8" => "mediumDashed",
        "9" => "dashDot",
        "10" => "mediumDashDot",
        "11" => "dashDotDot",
        "12" => "mediumDashDotDot",
        "13" => "slantDashDot",
        _ => return None,
    })
}

fn pattern(n: &str) -> &'static str {
    match n {
        "1" => "solid",
        "2" => "darkGray",
        "3" => "mediumGray",
        "4" => "lightGray",
        "5" => "gray125",
        "6" => "gray0625",
        "7" => "darkHorizontal",
        "8" => "darkVertical",
        "9" => "darkDown",
        "10" => "darkUp",
        "11" => "darkGrid",
        "12" => "darkTrellis",
        "13" => "lightHorizontal",
        "14" => "lightVertical",
        "15" => "lightDown",
        "16" => "lightUp",
        "17" => "lightGrid",
        "18" => "lightTrellis",
        _ => "none",
    }
}

fn across(v: Option<&str>) -> &'static str {
    match v.unwrap_or("1") {
        "2" | "GNM_HALIGN_LEFT" => "left",
        "4" | "GNM_HALIGN_RIGHT" => "right",
        "8" | "GNM_HALIGN_CENTER" => "center",
        "16" | "GNM_HALIGN_FILL" => "fill",
        "32" | "GNM_HALIGN_JUSTIFY" => "justify",
        "64" | "GNM_HALIGN_CENTER_ACROSS_SELECTION" => "centerContinuous",
        "128" | "GNM_HALIGN_DISTRIBUTED" => "distributed",
        _ => "general",
    }
}

fn down(v: Option<&str>) -> &'static str {
    match v.unwrap_or("2") {
        "1" | "GNM_VALIGN_TOP" => "top",
        "4" | "GNM_VALIGN_CENTER" => "center",
        "8" | "GNM_VALIGN_JUSTIFY" => "justify",
        "16" | "GNM_VALIGN_DISTRIBUTED" => "distributed",
        _ => "bottom",
    }
}

/// 攒着的格式：一样的只写一份。
#[derive(Default)]
struct Styles {
    known: HashMap<String, usize>,
    fonts: String,
    fills: String,
    borders: String,
    codes: String,
    xfs: String,
}

impl Styles {
    fn xf(&mut self, s: Option<E<'_>>) -> usize {
        let font = s.and_then(|s| kid(s, "Font"));
        let ink = |n: Option<E<'_>>, k: &str| n.and_then(|n| color(n.attribute(k)));
        let mut face = format!(
            "<font><name val=\"{}\"/><sz val=\"{}\"/>",
            escape(font.and_then(|f| f.text()).unwrap_or("Sans").trim()),
            font.and_then(|f| num(f, "Unit")).unwrap_or(10.0)
        );
        if let Some(f) = font {
            for (name, tag) in [("Bold", "b"), ("Italic", "i"), ("StrikeThrough", "strike")] {
                if on(f, name) {
                    let _ = write!(face, "<{tag}/>");
                }
            }
            match f.attribute("Underline") {
                Some("1" | "3") => face.push_str("<u/>"),
                Some("2" | "4") => face.push_str("<u val=\"double\"/>"),
                _ => {}
            }
            match f.attribute("Script") {
                Some("1") => face.push_str("<vertAlign val=\"superscript\"/>"),
                Some("-1") => face.push_str("<vertAlign val=\"subscript\"/>"),
                _ => {}
            }
        }
        if let Some(c) = ink(s, "Fore").filter(|c| c != "000000") {
            let _ = write!(face, "<color rgb=\"FF{c}\"/>");
        }
        face.push_str("</font>");

        let kind = pattern(s.and_then(|s| s.attribute("Shade")).unwrap_or("0"));
        // 整片涂满的，涂的是底色；有花纹的，花纹用花纹的颜色。
        let (front, back) = match kind {
            "solid" => (ink(s, "Back"), None),
            _ => (ink(s, "PatternColor"), ink(s, "Back")),
        };
        let part = |n: &str, c: Option<String>| {
            c.map_or(String::new(), |c| format!("<{n} rgb=\"FF{c}\"/>"))
        };
        let fill = format!(
            "<fill><patternFill patternType=\"{kind}\">{}{}</patternFill></fill>",
            part("fgColor", front),
            part("bgColor", back)
        );

        let (mut lines, mut slant) = (String::new(), String::new());
        for b in (s.and_then(|s| kid(s, "StyleBorder")).into_iter())
            .flat_map(|b| b.children())
            .filter(Node::is_element)
        {
            let Some(style) = b.attribute("Style").and_then(edge) else {
                continue;
            };
            let side = match b.tag_name().name() {
                "Left" => "left",
                "Right" => "right",
                "Top" => "top",
                "Bottom" => "bottom",
                "Diagonal" => {
                    slant.push_str(" diagonalUp=\"1\"");
                    "diagonal"
                }
                "Rev-Diagonal" => {
                    slant.push_str(" diagonalDown=\"1\"");
                    "diagonal"
                }
                _ => continue,
            };
            let c = color(b.attribute("Color")).unwrap_or_else(|| "000000".into());
            let _ = write!(
                lines,
                "<{side} style=\"{style}\"><color rgb=\"FF{c}\"/></{side}>"
            );
        }
        let border = format!("<border{slant}>{lines}</border>");

        let at = |n: &str| s.and_then(|s| s.attribute(n));
        let turn = match at("Rotation").and_then(|r| r.parse::<i32>().ok()) {
            None => 0,
            // 竖着一个字一行。
            Some(-1) => 255,
            Some(r) => match r.rem_euclid(360) {
                r @ 0..=90 => r,
                r @ 270.. => 90 + (360 - r),
                _ => 0,
            },
        };
        let looks = format!(
            "<alignment horizontal=\"{}\" vertical=\"{}\" indent=\"{}\" textRotation=\"{turn}\" wrapText=\"{}\" shrinkToFit=\"{}\"/>",
            across(at("HAlign")),
            down(at("VAlign")),
            at("Indent").and_then(|i| i.parse::<u8>().ok()).unwrap_or(0),
            u8::from(at("WrapText") == Some("1")),
            u8::from(at("ShrinkToFit") == Some("1")),
        );
        let code = at("Format").unwrap_or("General");
        let key = format!("{face}{fill}{border}{looks}{code}");
        if let Some(i) = self.known.get(&key) {
            return *i;
        }
        let i = self.known.len();
        self.known.insert(key, i);
        self.fonts.push_str(&face);
        self.fills.push_str(&fill);
        self.borders.push_str(&border);
        let id = if code == "General" { 0 } else { 200 + i };
        if id > 0 {
            let _ = write!(
                self.codes,
                "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                escape(code)
            );
        }
        let _ = write!(
            self.xfs,
            "<xf numFmtId=\"{id}\" fontId=\"{i}\" fillId=\"{i}\" borderId=\"{i}\">{looks}</xf>"
        );
        i
    }
}

/// 第几行：这一行的属性，和写好的第几列的格子。
type Rows = std::collections::BTreeMap<usize, (String, Vec<(usize, String)>)>;

/// 一片格子用一种样子。
struct Patch {
    cols: (usize, usize),
    rows: (usize, usize),
    xf: usize,
}

struct Maker {
    parts: Parts,
    styles: Styles,
    pictures: usize,
    charts: usize,
    /// 没画出来的图表。
    missed: usize,
}

/// 一格的位置：`$B$3`。
fn spot(s: &str) -> Option<(usize, usize)> {
    let s = s.rsplit('!').next()?.replace('$', "");
    let split = s.find(|c: char| c.is_ascii_digit())?;
    let col = (s[..split].bytes()).try_fold(0usize, |n, c| {
        let c = c.to_ascii_uppercase();
        (c.is_ascii_uppercase() && n < COLS).then(|| n * 26 + usize::from(c - b'A') + 1)
    })?;
    let row: usize = s[split..].parse().ok()?;
    Some((row.checked_sub(1)?, col.checked_sub(1)?))
}

/// `A1:B3`，只写一格的也行。
fn block(s: &str) -> Option<((usize, usize), (usize, usize))> {
    let (a, b) = s.split_once(':').unwrap_or((s, s));
    Some((spot(a)?, spot(b)?))
}

impl Maker {
    fn sheet(&mut self, s: E<'_>, index: usize, path: &str) -> String {
        let mut patches = Vec::new();
        let mut links = String::new();
        for r in kid(s, "Styles")
            .into_iter()
            .flat_map(|s| all(s, "StyleRegion"))
        {
            let n = |k: &str| count(r, k);
            let (Some(c0), Some(r0), Some(c1), Some(r1)) =
                (n("startCol"), n("startRow"), n("endCol"), n("endRow"))
            else {
                continue;
            };
            let style = kid(r, "Style");
            patches.push(Patch {
                cols: (c0, c1),
                rows: (r0, r1),
                xf: self.styles.xf(style),
            });
            if let Some(h) = style.and_then(|s| kid(s, "HyperLink"))
                && let Some(to) = h.attribute("target").filter(|t| !t.is_empty())
            {
                let kind = h.attribute("type").unwrap_or("");
                let to = if kind.ends_with("CurWB") {
                    format!("location=\"{}\"", escape(to))
                } else {
                    format!("web=\"{}\"", escape(to))
                };
                let _ = write!(
                    links,
                    "<hyperlink ref=\"{}{}:{}{}\" {to}/>",
                    letters(c0 as u32),
                    r0 + 1,
                    letters(c1.min(COLS - 1) as u32),
                    r1.min(ROWS - 1) + 1
                );
            }
        }
        patches.sort_by_key(|p| p.cols.0);
        // 这一格是哪种样子：一格只落在一片里。
        let look = |r: usize, c: usize| {
            let end = patches.partition_point(|p| p.cols.0 <= c);
            (patches[..end].iter())
                .find(|p| p.cols.1 >= c && (p.rows.0..=p.rows.1).contains(&r))
                .map(|p| p.xf)
        };

        let mut rows = Rows::new();
        let sizes = kid(s, "Rows");
        for r in sizes.into_iter().flat_map(|r| all(r, "RowInfo")) {
            let Some(from) = count(r, "No") else { continue };
            let mut own = String::new();
            // 自己拉过高度的才照它，不然按字自己定。
            if let Some(h) = num(r, "Unit") {
                let _ = write!(own, " ht=\"{h}\"");
            }
            if on(r, "Hidden") {
                own.push_str(" hidden=\"1\"");
            }
            let n = count(r, "Count").unwrap_or(1).min(100_000);
            for i in from..from.saturating_add(n).min(ROWS) {
                rows.insert(i, (own.clone(), Vec::new()));
            }
        }
        for c in kid(s, "Cells").into_iter().flat_map(|c| all(c, "Cell")) {
            let (Some(r), Some(k)) = (count(c, "Row"), count(c, "Col")) else {
                continue;
            };
            if r >= ROWS || k >= COLS {
                continue;
            }
            let xf = look(r, k).unwrap_or(0);
            let (v, kind) = value(c, (r, k));
            let one = format!(
                "<c r=\"{}{}\" s=\"{xf}\"{kind}>{v}</c>",
                letters(k as u32),
                r + 1
            );
            rows.entry(r).or_default().1.push((k, one));
        }
        self.blank(&patches, &mut rows);
        let mut data = String::new();
        for (n, (own, mut cells)) in rows {
            cells.sort_by_key(|c| c.0);
            let _ = write!(data, "<row r=\"{}\"{own}>", n + 1);
            cells.iter().for_each(|c| data.push_str(&c.1));
            data.push_str("</row>");
        }

        let mut cols = String::new();
        let widths = kid(s, "Cols");
        for c in widths.into_iter().flat_map(|c| all(c, "ColInfo")) {
            let Some(from) = count(c, "No").filter(|c| *c < COLS) else {
                continue;
            };
            let to = (from + count(c, "Count").unwrap_or(1).clamp(1, COLS)).min(COLS);
            let _ = write!(
                cols,
                "<col min=\"{}\" max=\"{to}\" hidden=\"{}\" points=\"{}\"/>",
                from + 1,
                u8::from(on(c, "Hidden")),
                num(c, "Unit").unwrap_or(48.0)
            );
        }
        let wide = widths
            .and_then(|c| num(c, "DefaultSizePts"))
            .unwrap_or(48.0);
        let tall = sizes
            .and_then(|c| num(c, "DefaultSizePts"))
            .unwrap_or(12.75);

        let mut merges = String::new();
        for m in kid(s, "MergedRegions")
            .into_iter()
            .flat_map(|m| all(m, "Merge"))
        {
            let _ = write!(
                merges,
                "<mergeCell ref=\"{}\"/>",
                escape(m.text().unwrap_or("").trim())
            );
        }
        let objects = kid(s, "Objects");
        let drawing = objects.map_or(String::new(), |o| self.objects(o, path, index));
        let tint = color(s.attribute("TabColor")).map_or(String::new(), |c| {
            format!("<sheetPr><tabColor rgb=\"FF{c}\"/></sheetPr>")
        });
        let pane = kid(s, "SheetLayout")
            .and_then(|l| kid(l, "FreezePanes"))
            .and_then(|p| {
                let from = spot(p.attribute("FrozenTopLeft")?)?;
                let to = spot(p.attribute("UnfrozenTopLeft")?)?;
                Some((to.0.checked_sub(from.0)?, to.1.checked_sub(from.1)?))
            })
            .map_or(String::new(), |(r, c)| {
                format!("<pane xSplit=\"{c}\" ySplit=\"{r}\" state=\"frozen\"/>")
            });
        let view = format!(
            "<sheetView breaks=\"1\" showGridLines=\"{}\" showZeros=\"{}\" rightToLeft=\"{}\" showFormulas=\"{}\">{pane}</sheetView>",
            u8::from(!on(s, "HideGrid")),
            u8::from(!on(s, "HideZero")),
            u8::from(on(s, "RTL_Layout")),
            u8::from(on(s, "DisplayFormulas")),
        );
        format!(
            "<worksheet {NS}>{tint}<sheetViews>{view}</sheetViews><sheetFormatPr defaultColPoints=\"{wide}\" defaultRowHeight=\"{tall}\"/><cols>{cols}</cols>\
             <sheetData>{data}</sheetData><mergeCells>{merges}</mergeCells><hyperlinks>{links}</hyperlinks>{drawing}</worksheet>"
        )
    }

    /// 空着、但有底色或者边线的格子。整张表都是一种样子的不写。
    fn blank(&self, patches: &[Patch], rows: &mut Rows) {
        let end = (rows.iter().rev())
            .find(|r| !r.1.1.is_empty())
            .map_or(0, |r| r.0 + 1);
        let wide = (rows.values().flat_map(|r| &r.1).map(|c| c.0 + 1).max()).unwrap_or(0);
        let mut left = 400_000usize;
        for p in patches.iter().filter(|p| p.xf != 0) {
            // 后面空着的留一小段。
            let (r1, c1) = (p.rows.1.min(end + 60), p.cols.1.min(wide + 12));
            for r in p.rows.0..=r1 {
                let row = rows.entry(r).or_default();
                let taken: std::collections::HashSet<usize> = row.1.iter().map(|c| c.0).collect();
                for c in (p.cols.0..=c1).filter(|c| !taken.contains(c)) {
                    left = left.saturating_sub(1);
                    if left == 0 {
                        return;
                    }
                    let one = format!("<c r=\"{}{}\" s=\"{}\"/>", letters(c as u32), r + 1, p.xf);
                    row.1.push((c, one));
                }
            }
        }
    }

    /// 图片、图表、批注。
    fn objects(&mut self, o: E<'_>, path: &str, index: usize) -> String {
        let part = format!("xl/drawings/drawing{index}.xml");
        let (mut out, mut notes) = (String::new(), String::new());
        for k in o.children().filter(Node::is_element) {
            let name = k.tag_name().name();
            let bound = k.attribute("ObjectBound").and_then(block);
            if name == "CellComment" {
                let Some((at, _)) = bound else { continue };
                let who = k.attribute("Author").unwrap_or("").trim();
                let who = match who {
                    "" => String::new(),
                    w => ariadne_lang::pair(w, ""),
                };
                let _ = write!(
                    notes,
                    "<comment ref=\"{}{}\"><text><t>{}</t></text></comment>",
                    letters(at.1 as u32),
                    at.0 + 1,
                    escape(&format!("{who}{}", k.attribute("Text").unwrap_or("")))
                );
                continue;
            }
            let body = match name {
                "SheetObjectImage" => self.picture(k, &part),
                "SheetObjectGraph" => {
                    let made = chart(k);
                    self.missed += usize::from(made.is_none());
                    made.map(|xml| {
                        self.charts += 1;
                        let p = format!("xl/charts/chart{}.xml", self.charts);
                        self.parts.put(&p, xml);
                        let id = self.parts.link(&part, "chart", &p);
                        format!("<graphicFrame><graphic><graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><chart r:id=\"{id}\"/></graphicData></graphic></graphicFrame>")
                    })
                }
                "SheetObjectFilled" | "SheetObjectText" | "SheetObjectGraphic" => shape(k),
                _ => {
                    self.parts.skipped += 1;
                    None
                }
            };
            let (Some(body), Some((a, b))) = (body, bound) else {
                continue;
            };
            // 每一头离格子左上角多远，写成占这一格的几成。
            let off: Vec<f64> = (k.attribute("ObjectOffset").unwrap_or(""))
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            let off = |i: usize| off.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let _ = write!(
                out,
                "<twoCellAnchor><from><col>{}</col><colPart>{}</colPart><row>{}</row><rowPart>{}</rowPart></from><to><col>{}</col><colPart>{}</colPart><row>{}</row><rowPart>{}</rowPart></to>{body}</twoCellAnchor>",
                a.1,
                off(0),
                a.0,
                off(1),
                b.1,
                off(2),
                b.0,
                off(3)
            );
        }
        if !notes.is_empty() {
            let p = format!("xl/comments{index}.xml");
            let xml = format!("<comments><commentList>{notes}</commentList></comments>");
            self.parts.put(&p, xml);
            self.parts.link(path, "comments", &p);
        }
        if out.is_empty() {
            return String::new();
        }
        self.parts.put(&part, format!("<wsDr {NS}>{out}</wsDr>"));
        format!(
            "<drawing r:id=\"{}\"/>",
            self.parts.link(path, "drawing", &part)
        )
    }

    fn picture(&mut self, k: E<'_>, part: &str) -> Option<String> {
        let c = kid(k, "Content")?;
        let bytes = crate::mail::base64(c.text()?.as_bytes());
        let kind = c.attribute("image-type").unwrap_or("png");
        self.pictures += 1;
        let p = format!("xl/media/image{}.{}", self.pictures, escape(kind));
        self.parts.put(&p, bytes);
        let id = self.parts.link(part, "image", &p);
        let crop = |n: &str| (num(k, n).unwrap_or(0.0) * 100_000.0).round();
        Some(format!(
            "<pic><blipFill><blip r:embed=\"{id}\"/><srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/><stretch/></blipFill><spPr><prstGeom prst=\"rect\"/></spPr></pic>",
            crop("crop-left"),
            crop("crop-top"),
            crop("crop-right"),
            crop("crop-bottom")
        ))
    }
}

/// 格子里的值，和它的类型。公式写在内容里，用同一条公式的只写编号。
fn value(c: E<'_>, at: (usize, usize)) -> (String, &'static str) {
    let t = c.text().unwrap_or("");
    let id = c.attribute("ExprID");
    let formula = c.attribute("ValueType").is_none() && t.starts_with('=');
    if formula {
        let body = escape(&t[1..]);
        // 一条公式算出一片。
        if let (Some(r), Some(k)) = (count(c, "Rows"), count(c, "Cols")) {
            let to = (at.0 + r.max(1) - 1, at.1 + k.max(1) - 1);
            return (
                format!(
                    "<f t=\"array\" ref=\"{}{}:{}{}\">{body}</f>",
                    letters(at.1 as u32),
                    at.0 + 1,
                    letters(to.1.min(COLS - 1) as u32),
                    to.0.min(ROWS - 1) + 1
                ),
                "",
            );
        }
        return match id {
            Some(id) => (
                format!("<f t=\"shared\" si=\"{}\">{body}</f>", escape(id)),
                "",
            ),
            None => (format!("<f>{body}</f>"), ""),
        };
    }
    if let Some(id) = id.filter(|_| t.is_empty()) {
        return (format!("<f t=\"shared\" si=\"{}\"/>", escape(id)), "");
    }
    let v = format!("<v>{}</v>", escape(t));
    match c.attribute("ValueType") {
        Some("10") => (String::new(), ""),
        Some("20") => (
            format!("<v>{}</v>", u8::from(t.eq_ignore_ascii_case("true"))),
            " t=\"b\"",
        ),
        Some("30" | "40") => (v, ""),
        Some("50") => (v, " t=\"e\""),
        Some("60") => (v, " t=\"str\""),
        // 很早的版本不写类型。
        _ if t.trim().parse::<f64>().is_ok() => (v, ""),
        _ => (v, " t=\"str\""),
    }
}

/// 线框、椭圆、箭头和文本框。
fn shape(k: E<'_>) -> Option<String> {
    let name = k.tag_name().name();
    let kind = match (name, k.attribute("Type")) {
        ("SheetObjectGraphic", _) => "line",
        (_, Some("102")) => "ellipse",
        _ => "rect",
    };
    let style = k.descendants().find(|n| n.tag_name().name() == "Style");
    let line = style.and_then(|s| kid(s, "line"));
    let ink = |v: Option<&str>| {
        paint(v).map(|c| format!("<solidFill><srgbClr val=\"{c}\"/></solidFill>"))
    };
    let edge = match line {
        Some(l) if l.attribute("dash") == Some("none") => "<ln><noFill/></ln>".to_owned(),
        Some(l) => format!(
            "<ln w=\"{}\">{}</ln>",
            (num(l, "width").unwrap_or(1.0).max(0.75) * 12_700.0).round(),
            ink(l.attribute("color")).unwrap_or_else(black)
        ),
        None => format!("<ln w=\"9525\">{}</ln>", black()),
    };
    let fill = style
        .and_then(|s| kid(s, "fill"))
        .filter(|f| f.attribute("type") != Some("none"))
        .and_then(|f| kid(f, "pattern"))
        .and_then(|p| ink(p.attribute("back")))
        .unwrap_or_else(|| "<noFill/>".into());
    // 从右往左、从下往上画的线。
    let way: u32 = (k.attribute("Direction").and_then(|d| d.parse().ok())).unwrap_or(17);
    let flip = if kind == "line" {
        format!(
            " flipH=\"{}\" flipV=\"{}\"",
            u8::from(way & 1 == 0),
            u8::from(way & 16 == 0)
        )
    } else {
        String::new()
    };
    let head = match num(k, "ArrowShapeA") {
        Some(v) if v > 0.0 => "<tailEnd type=\"triangle\"/>",
        _ => "",
    };
    let edge = edge.replace("</ln>", &format!("{head}</ln>"));
    let words: String = (k.attribute("Label").unwrap_or("").lines())
        .map(|l| format!("<p><r><rPr sz=\"1000\"/><t>{}</t></r></p>", escape(l)))
        .collect();
    let words = match words.as_str() {
        "" => words,
        w => format!("<txBody><bodyPr/>{w}</txBody>"),
    };
    Some(format!(
        "<sp><spPr><xfrm{flip}/><prstGeom prst=\"{kind}\"/>{fill}{edge}</spPr>{words}</sp>"
    ))
}

fn black() -> String {
    "<solidFill><srgbClr val=\"000000\"/></solidFill>".into()
}

/// 图表里的一个部件：`<GogObject role="…" type="…">`。
fn roles<'a>(n: E<'a>, role: &'static str) -> impl Iterator<Item = E<'a>> {
    all(n, "GogObject").filter(move |k| k.attribute("role") == Some(role))
}

fn property<'a>(n: E<'a>, name: &str) -> Option<&'a str> {
    all(n, "property")
        .find(|p| p.attribute("name") == Some(name))
        .and_then(|p| p.text())
        .map(str::trim)
}

/// 一组数写在哪儿：几号是哪一样，看是哪种图。
fn source<'a>(n: E<'a>, id: &str) -> Option<&'a str> {
    let d = kid(n, "data")?;
    all(d, "dimension")
        .find(|k| k.attribute("id") == Some(id))
        .and_then(|k| k.text())
        .map(|t| t.trim().trim_start_matches('='))
        .filter(|t| !t.is_empty())
}

/// 标题一类：写着字，或者指着一格。
fn label(n: E<'_>) -> Option<String> {
    let t = source(n, "0")?;
    let body = match t.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        Some(t) => format!(
            "<rich><p><r><t>{}</t></r></p></rich>",
            escape(&t.replace("\"\"", "\""))
        ),
        None => format!("<strRef><f>{}</f></strRef>", escape(t)),
    };
    Some(format!(
        "<title><tx>{body}</tx><overlay val=\"0\"/></title>"
    ))
}

/// 一组数：指着一片格子，或者直接写着 `{1,2,3}`。
fn figures(tag: &str, t: &str, words: bool) -> String {
    let (reference, literal) = match words {
        true => ("strRef", "strLit"),
        false => ("numRef", "numLit"),
    };
    let Some(list) = t.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
        return format!(
            "<{tag}><{reference}><f>{}</f></{reference}></{tag}>",
            escape(t)
        );
    };
    let list: Vec<&str> = list.split([',', ';']).map(str::trim).collect();
    let mut out = format!("<{tag}><{literal}><ptCount val=\"{}\"/>", list.len());
    for (i, v) in list.iter().enumerate() {
        let _ = write!(
            out,
            "<pt idx=\"{i}\"><v>{}</v></pt>",
            escape(v.trim_matches('"'))
        );
    }
    let _ = write!(out, "</{literal}></{tag}>");
    out
}

/// 一条数据的颜色和线。
fn dressed(s: E<'_>, line: bool) -> (String, bool) {
    let style = all(s, "property").find(|p| p.attribute("name") == Some("style"));
    let auto = |n: E<'_>, k: &str| matches!(n.attribute(k), Some("1" | "true" | "TRUE"));
    let solid = |c: String| format!("<solidFill><srgbClr val=\"{c}\"/></solidFill>");
    let mut out = String::new();
    let edge = style.and_then(|s| kid(s, "line"));
    let none = edge.is_some_and(|l| l.attribute("dash") == Some("none"));
    if !line {
        let fill = style.and_then(|s| kid(s, "fill"));
        match fill.filter(|f| f.attribute("type") == Some("none")) {
            Some(_) => out.push_str("<noFill/>"),
            None => {
                let p = fill.and_then(|f| kid(f, "pattern"));
                let own = p.filter(|_| !fill.is_some_and(|f| auto(f, "is-auto")));
                let own = own.filter(|p| !auto(*p, "auto-back"));
                if let Some(c) = own.and_then(|p| paint(p.attribute("back"))) {
                    out.push_str(&solid(c));
                }
            }
        }
    }
    if let Some(l) = edge {
        if none {
            out.push_str("<ln><noFill/></ln>");
        } else if line || !auto(l, "auto-color") {
            let c = (!auto(l, "auto-color"))
                .then(|| paint(l.attribute("color")))
                .flatten();
            let wide = num(l, "width").unwrap_or(0.0);
            let wide = match wide > 0.0 {
                true => format!(" w=\"{}\"", (wide * 12_700.0).round()),
                false => String::new(),
            };
            let _ = write!(out, "<ln{wide}>{}</ln>", c.map(solid).unwrap_or_default());
        }
    }
    let spots = style
        .and_then(|s| kid(s, "marker"))
        .is_none_or(|m| m.attribute("shape") != Some("none"));
    match out.as_str() {
        "" => (out, spots),
        o => (format!("<spPr>{o}</spPr>"), spots),
    }
}

/// Gnumeric 的图表换成 Excel 的写法。一种也认不出来的返回 `None`。
fn chart(k: E<'_>) -> Option<String> {
    let graph = k
        .descendants()
        .find(|n| n.attribute("type") == Some("GogGraph"))?;
    let one = roles(graph, "Chart").next()?;
    let mut plots = String::new();
    let mut n = 0;
    let (mut round, mut crossed, mut sideways) = (false, false, false);
    for p in roles(one, "Plot") {
        let kind = p.attribute("type").unwrap_or("");
        let flat = property(p, "horizontal").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let stack = match property(p, "type") {
            Some("stacked") => "stacked",
            Some("as_percentage" | "percentage") => "percentStacked",
            _ => "standard",
        };
        let (tag, head) = match kind {
            "GogBarColPlot" => (
                "barChart",
                format!(
                    "<barDir val=\"{}\"/><grouping val=\"{}\"/>",
                    if flat { "bar" } else { "col" },
                    if stack == "standard" {
                        "clustered"
                    } else {
                        stack
                    }
                ),
            ),
            "GogLinePlot" => ("lineChart", format!("<grouping val=\"{stack}\"/>")),
            "GogAreaPlot" => ("areaChart", format!("<grouping val=\"{stack}\"/>")),
            "GogPiePlot" => ("pieChart", "<varyColors val=\"1\"/>".to_owned()),
            "GogRingPlot" => ("doughnutChart", "<varyColors val=\"1\"/>".to_owned()),
            "GogXYPlot" => (
                "scatterChart",
                "<scatterStyle val=\"lineMarker\"/>".to_owned(),
            ),
            "GogBubblePlot" => ("bubbleChart", String::new()),
            "GogRadarPlot" => ("radarChart", "<radarStyle val=\"marker\"/>".to_owned()),
            "GogRadarAreaPlot" => ("radarChart", "<radarStyle val=\"filled\"/>".to_owned()),
            _ => continue,
        };
        let pairs = matches!(tag, "scatterChart" | "bubbleChart");
        let lines = matches!(tag, "lineChart" | "scatterChart");
        round |= matches!(tag, "pieChart" | "doughnutChart");
        crossed |= pairs;
        sideways |= tag == "barChart" && flat;
        let _ = write!(plots, "<{tag}>{head}");
        for s in roles(p, "Series") {
            let Some(v) = source(s, "1") else { continue };
            let _ = write!(plots, "<ser><idx val=\"{n}\"/><order val=\"{n}\"/>");
            n += 1;
            match source(s, "-1") {
                Some(t) if t.starts_with('"') => {
                    let _ = write!(plots, "<tx><v>{}</v></tx>", escape(t.trim_matches('"')));
                }
                Some(t) => {
                    let _ = write!(plots, "<tx><strRef><f>{}</f></strRef></tx>", escape(t));
                }
                None => {}
            }
            let (looks, spots) = dressed(s, lines);
            plots.push_str(&looks);
            if lines && !spots {
                plots.push_str("<marker><symbol val=\"none\"/></marker>");
            }
            let (across, up) = if pairs {
                ("xVal", "yVal")
            } else {
                ("cat", "val")
            };
            if let Some(x) = source(s, "0") {
                plots.push_str(&figures(across, x, !pairs));
            }
            plots.push_str(&figures(up, v, false));
            if let Some(size) = source(s, "2").filter(|_| tag == "bubbleChart") {
                plots.push_str(&figures("bubbleSize", size, false));
            }
            if lines {
                let bent = property(s, "interpolation").is_some_and(|i| i.contains("spline"));
                let _ = write!(plots, "<smooth val=\"{}\"/>", u8::from(bent));
            }
            plots.push_str("</ser>");
        }
        if tag == "barChart" {
            let gap = property(p, "gap-percentage").and_then(|g| g.parse::<f64>().ok());
            let lap = property(p, "overlap-percentage").and_then(|g| g.parse::<f64>().ok());
            let _ = write!(
                plots,
                "<gapWidth val=\"{}\"/><overlap val=\"{}\"/>",
                gap.unwrap_or(150.0),
                lap.unwrap_or(if stack == "standard" { 0.0 } else { 100.0 })
            );
        }
        if !matches!(tag, "pieChart" | "doughnutChart") {
            plots.push_str("<axId val=\"1\"/><axId val=\"2\"/>");
        }
        let _ = write!(plots, "</{tag}>");
    }
    if n == 0 {
        return None;
    }
    let mut axes = String::new();
    if !round {
        let axis = |role: &'static str, id: u8, other: u8, tag: &str, side: &str| {
            let a = roles(one, role).next();
            let name = a.and_then(|a| roles(a, "Label").next()).and_then(label);
            let grid = a.is_some_and(|a| roles(a, "MajorGrid").next().is_some());
            let turned = a
                .and_then(|a| property(a, "invert-axis"))
                .is_some_and(|v| v.eq_ignore_ascii_case("true"));
            let bound = |i: &str| {
                let v = a.and_then(|a| source(a, i))?;
                v.parse::<f64>().ok()
            };
            let least = bound("0").map_or(String::new(), |v| format!("<min val=\"{v}\"/>"));
            let most = bound("1").map_or(String::new(), |v| format!("<max val=\"{v}\"/>"));
            let log = a
                .and_then(|a| property(a, "map-name"))
                .is_some_and(|v| v == "Log");
            format!(
                "<{tag}><axId val=\"{id}\"/><scaling>{}<orientation val=\"{}\"/>{most}{least}</scaling><delete val=\"0\"/><axPos val=\"{side}\"/>{}{}<crossAx val=\"{other}\"/></{tag}>",
                if log { "<logBase val=\"10\"/>" } else { "" },
                if turned { "maxMin" } else { "minMax" },
                if grid { "<majorGridlines/>" } else { "" },
                name.unwrap_or_default(),
            )
        };
        let (x, y) = if sideways { ("l", "b") } else { ("b", "l") };
        // 横着的条形图，写着 X 的那条轴是数值。
        let (first, second) = if sideways {
            ("Y-Axis", "X-Axis")
        } else {
            ("X-Axis", "Y-Axis")
        };
        axes.push_str(&axis(
            first,
            1,
            2,
            if crossed { "valAx" } else { "catAx" },
            x,
        ));
        axes.push_str(&axis(second, 2, 1, "valAx", y));
    }
    let title = (roles(one, "Title").chain(roles(graph, "Title")))
        .find_map(label)
        .unwrap_or_else(|| "<autoTitleDeleted val=\"1\"/>".into());
    let legend = roles(one, "Legend").next().map_or(String::new(), |l| {
        let side = match property(l, "compass").unwrap_or("right") {
            "top" => "t",
            "bottom" => "b",
            "left" => "l",
            _ => "r",
        };
        format!("<legend><legendPos val=\"{side}\"/></legend>")
    });
    Some(format!(
        "<chartSpace {NS}><chart>{title}<plotArea>{plots}{axes}</plotArea>{legend}<plotVisOnly val=\"1\"/></chart><spPr><solidFill><srgbClr val=\"FFFFFF\"/></solidFill><ln w=\"9525\">{}</ln></spPr></chartSpace>",
        black()
    ))
}

pub fn convert(b: &[u8]) -> Result<Package, DecodeError> {
    let broken = || crate::told(crate::torn());
    let text = text(b, MOST).ok_or_else(broken)?;
    let doc = roxmltree::Document::parse(&text).map_err(|_| broken())?;
    let root = doc.root_element();
    let mut m = Maker {
        parts: Parts::default(),
        styles: Styles::default(),
        pictures: 0,
        charts: 0,
        missed: 0,
    };
    m.parts.link("", "officeDocument", BOOK);
    m.styles.xf(None);
    let mut sheets = String::new();
    let list: Vec<E<'_>> = (kid(root, "Sheets").into_iter())
        .flat_map(|s| all(s, "Sheet"))
        .collect();
    let mut names = String::new();
    let mut define = |of: E<'_>, own: Option<usize>| {
        for n in kid(of, "Names").into_iter().flat_map(|n| all(n, "Name")) {
            let get = |k: &str| kid(n, k).and_then(|k| k.text()).unwrap_or("").trim();
            let (name, value) = (get("name"), get("value"));
            // 打印用的那几个不是用户起的。
            if name.is_empty() || matches!(name, "Print_Area" | "Sheet_Title") {
                continue;
            }
            let own = own.map_or(String::new(), |i| format!(" localSheetId=\"{i}\""));
            let _ = write!(
                names,
                "<definedName name=\"{}\"{own}>{}</definedName>",
                escape(name),
                escape(value.trim_start_matches('='))
            );
        }
    };
    define(root, None);
    for (i, s) in list.iter().enumerate() {
        define(*s, Some(i));
        let name = kid(*s, "Name").and_then(|n| n.text()).unwrap_or("");
        let path = format!("xl/worksheets/sheet{i}.xml");
        let xml = m.sheet(*s, i, &path);
        m.parts.put(&path, xml);
        let id = m.parts.link(BOOK, "worksheet", &path);
        let state = match s.attribute("Visibility") {
            Some(v) if v.contains("HIDDEN") => "hidden",
            _ => "visible",
        };
        let _ = write!(
            sheets,
            "<sheet name=\"{}\" state=\"{state}\" r:id=\"{id}\"/>",
            escape(name)
        );
    }
    if list.is_empty() {
        return Err(broken());
    }
    let st = &m.styles;
    let looks = format!(
        "<styleSheet><numFmts>{}</numFmts><fonts>{}</fonts><fills>{}</fills><borders>{}</borders><cellXfs>{}</cellXfs></styleSheet>",
        st.codes, st.fonts, st.fills, st.borders, st.xfs
    );
    m.parts.put("xl/styles.xml", looks);
    m.parts.link(BOOK, "styles", "xl/styles.xml");
    m.parts.put(BOOK, format!("<workbook {NS}><workbookPr/><sheets>{sheets}</sheets><definedNames>{names}</definedNames></workbook>"));
    if m.missed > 0 {
        let n = m.missed;
        m.parts.lacks.push(tf!("{n} 个图表未显示", n));
    }
    Ok(m.parts.finish())
}

#[cfg(test)]
mod tests;
