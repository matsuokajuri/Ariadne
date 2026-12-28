//! VDX (and VTX, VSX): the XML drawings of Visio 2003 to 2010.
//!
//! The same ShapeSheet as VSDX spelled out in one document: a cell is an element with its value
//! as text (`<PinX>2.5</PinX>`), the cells of a shape stand in groups (`XForm`, `Line`,
//! `Fill`…), the rows of a section are elements (`Char`, `Para`, `Geom` with its `MoveTo`…),
//! and images are base64 inside `ForeignData`. All of it is read into the [`Sheet`]s the VSDX
//! reader makes.

use std::collections::HashMap;

use specular_drawpage::xml::{self, roxmltree::Node};

use crate::draw::Master;
use crate::sheet::{Cell, MAX_DEPTH, MAX_SHAPES, Row, Section, Sheet, parse_text};
use crate::{Error, Facts, PageInfo, Parts, attr_u32};

/// Bytes of the head looked at for the root element.
const HEAD: usize = 4096;
/// Most rows per section.
const MAX_ROWS: usize = 100_000;
/// Most bytes of images in one drawing.
const MAX_MEDIA: usize = 512 << 20;

/// An XML document whose root element is a `VisioDocument`.
pub fn probe(head: &[u8]) -> bool {
    let head = &head[..head.len().min(HEAD)];
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    let xml = head.trim_ascii_start().starts_with(b"<");
    xml && crate::find(head, b"<VisioDocument") && !crate::find(head, b"2011/1/core")
}

fn kids<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(Node::is_element)
}

fn kid<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    kids(n).find(|c| c.tag_name().name() == name)
}

/// A cell element: its value, and its formula unless that only says "inherited".
fn cell(n: Node) -> Cell {
    Cell {
        v: n.text().unwrap_or("").to_string(),
        f: n.attribute("F")
            .filter(|f| *f != "Inh" && *f != "No Formula")
            .map(str::to_string),
    }
}

fn cells(n: Node) -> HashMap<String, Cell> {
    kids(n)
        .filter(|c| !c.children().any(|x| x.is_element()))
        .map(|c| (c.tag_name().name().to_string(), cell(c)))
        .collect()
}

fn row(n: Node, t: Option<&str>, at: usize) -> Row {
    Row {
        t: t.map(str::to_string),
        key: n
            .attribute("IX")
            .map_or_else(|| format!("#{at}"), str::to_string),
        del: n.attribute("Del") == Some("1"),
        cells: cells(n),
    }
}

/// The images of a drawing: their bytes by the name given to them here.
#[derive(Default)]
struct Media {
    list: HashMap<String, Vec<u8>>,
    size: usize,
}

struct Reader {
    media: Media,
    count: usize,
}

impl Reader {
    /// A `Shape`, `StyleSheet` or `PageSheet`.
    fn sheet(&mut self, n: Node, depth: usize) -> Sheet {
        self.count += 1;
        let mut s = Sheet {
            id: attr_u32(n, "ID").unwrap_or(0),
            kind: n.attribute("Type").unwrap_or("Shape").to_string(),
            master: attr_u32(n, "Master"),
            master_shape: attr_u32(n, "MasterShape"),
            line_style: attr_u32(n, "LineStyle"),
            fill_style: attr_u32(n, "FillStyle"),
            text_style: attr_u32(n, "TextStyle"),
            del: n.attribute("Del") == Some("1"),
            ..Sheet::default()
        };
        for c in kids(n) {
            match c.tag_name().name() {
                "Shapes" if depth < MAX_DEPTH => s.children = self.shapes(c, depth + 1),
                "Shapes" => {}
                "Text" => s.text = Some(parse_text(c)),
                "ForeignData" => {
                    s.foreign_type = c.attribute("ForeignType").map(str::to_string);
                    let bytes = xml::all_text(c);
                    let bytes = base64(&bytes);
                    if self.media.size + bytes.len() <= MAX_MEDIA && !bytes.is_empty() {
                        let name = format!("image{}", self.media.list.len());
                        self.media.size += bytes.len();
                        self.media.list.insert(name.clone(), bytes);
                        s.foreign = Some(name);
                    }
                }
                "Geom" => {
                    let mut sec = Section {
                        n: "Geometry".into(),
                        ix: attr_u32(c, "IX"),
                        del: c.attribute("Del") == Some("1"),
                        ..Section::default()
                    };
                    for r in kids(c) {
                        let name = r.tag_name().name();
                        if r.attribute("IX").is_none() {
                            sec.cells.insert(name.to_string(), cell(r));
                        } else if sec.rows.len() < MAX_ROWS {
                            sec.rows.push(row(r, Some(name), sec.rows.len()));
                        }
                    }
                    s.sections.push(sec);
                }
                // The rows of a section, one element each.
                name if c.attribute("IX").is_some() || c.attribute("ID").is_some() => {
                    let n = match name {
                        "Char" => "Character",
                        "Para" => "Paragraph",
                        other => other,
                    };
                    if s.section(n, None).is_none() {
                        s.sections.push(Section {
                            n: n.to_string(),
                            ..Section::default()
                        });
                    }
                    if let Some(sec) = s.sections.iter_mut().find(|x| x.n == n)
                        && sec.rows.len() < MAX_ROWS
                    {
                        sec.rows.push(row(c, None, sec.rows.len()));
                    }
                }
                // A group of the shape's own cells.
                _ => s.cells.extend(cells(c)),
            }
        }
        s
    }

    fn shapes(&mut self, list: Node, depth: usize) -> Vec<Sheet> {
        let mut out = Vec::new();
        for n in kids(list).filter(|n| n.tag_name().name() == "Shape") {
            if self.count >= MAX_SHAPES {
                break;
            }
            out.push(self.sheet(n, depth));
        }
        out
    }

    /// The page sheet and the shapes of a `Page` or a `Master`.
    fn page(&mut self, n: Node) -> (Sheet, Vec<Sheet>) {
        self.count = 0;
        let sheet = kid(n, "PageSheet").map(|p| self.sheet(p, 1));
        let shapes = kid(n, "Shapes").map(|s| self.shapes(s, 1));
        (sheet.unwrap_or_default(), shapes.unwrap_or_default())
    }
}

/// Images are looked up by name through a part's relationships; here every name is its own.
/// Those read since there were `from`.
fn own_names(media: &Media, from: usize) -> HashMap<String, String> {
    (from..media.list.len())
        .map(|i| (format!("image{i}"), format!("image{i}")))
        .collect()
}

/// Reads the document, and the images its shapes refer to.
pub(crate) fn read(data: &[u8]) -> Result<(Parts, HashMap<String, Vec<u8>>), Error> {
    let bad = |e: String| Error::Malformed(e);
    let text = xml::text_of(data).ok_or_else(|| bad("the text cannot be read".into()))?;
    let doc = xml::parse(&text).map_err(|e| bad(format!("document: {e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "VisioDocument" {
        return Err(Error::NotVisio);
    }
    let mut parts = Parts {
        facts: Facts {
            kind: "drawing",
            extension: "VDX",
            ..Facts::default()
        },
        ..Parts::default()
    };
    if let Some(p) = kid(root, "DocumentProperties") {
        let get = |n: &str| {
            let t = kid(p, n)?.text()?.trim();
            (!t.is_empty()).then(|| t.to_string())
        };
        let f = &mut parts.facts;
        f.title = get("Title");
        f.author = get("Creator");
        f.subject = get("Subject");
        f.keywords = get("Keywords");
        f.description = get("Desc");
    }
    for n in kid(root, "FaceNames").into_iter().flat_map(kids) {
        if let (Some(id), Some(name)) = (attr_u32(n, "ID"), n.attribute("Name")) {
            parts.faces.insert(id, name.to_string());
        }
    }
    for n in kid(root, "Colors").into_iter().flat_map(kids) {
        parts.color(attr_u32(n, "IX"), n.attribute("RGB"));
    }
    let mut r = Reader {
        media: Media::default(),
        count: 0,
    };
    for n in kid(root, "StyleSheets").into_iter().flat_map(kids) {
        let s = r.sheet(n, 1);
        parts.styles.insert(s.id, s);
    }
    for n in kid(root, "Masters").into_iter().flat_map(kids) {
        let Some(id) = attr_u32(n, "ID").filter(|_| n.tag_name().name() == "Master") else {
            continue;
        };
        let from = r.media.list.len();
        let (sheet, shapes) = r.page(n);
        if n.attribute("Hidden") != Some("1") {
            let name = n.attribute("NameU").or(n.attribute("Name")).unwrap_or("");
            parts.master_order.push((id, name.to_string(), sheet));
        }
        let rels = own_names(&r.media, from);
        parts.masters.insert(id, Master { shapes, rels });
    }
    for n in kid(root, "Pages").into_iter().flat_map(kids) {
        if n.tag_name().name() != "Page" {
            continue;
        }
        let from = r.media.list.len();
        let (sheet, shapes) = r.page(n);
        let name = n.attribute("Name").or(n.attribute("NameU")).unwrap_or("");
        parts.pages.push(PageInfo {
            id: attr_u32(n, "ID").unwrap_or(parts.pages.len() as u32),
            name: name.to_string(),
            background: n.attribute("Background") == Some("1"),
            back_page: attr_u32(n, "BackPage"),
            sheet,
            shapes,
            rels: own_names(&r.media, from),
        });
    }
    Ok((parts, r.media.list))
}

/// Base64 with any whitespace in it; what cannot be a digit is passed over.
fn base64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut have, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        have = have << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((have >> bits) as u8);
            have &= (1 << bits) - 1;
        }
    }
    out
}
