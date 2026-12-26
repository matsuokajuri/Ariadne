//! 工作表里不在绘图层的图：放进格子的图片（WPS 的 `=DISPIMG(…)`、Excel 的“置于单元格中”
//! 和 `IMAGE()`）、嵌入的对象和控件。都变成普通的图形，交给画图的那边。

use std::collections::HashMap;
use std::rc::Rc;

use super::xml::{El, Node, Package, Rels, parse, truth};

/// 一张图片元素，和它的编号往哪儿查。
type Shot = (El, Rc<Rels>);

/// 能放进格子的图片。
#[derive(Default)]
pub struct Shelf {
    /// WPS：编号 → 图片。
    named: HashMap<String, Shot>,
    /// Excel：格子的 `vm`（从 1 起）→ 图片。
    valued: Vec<Option<Shot>>,
}

fn node(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    El::new(Node {
        name: name.into(),
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect(),
        kids,
        text: String::new(),
    })
}

/// 引用编号 `id` 的一张图片，`cut` 是裁掉的边。
fn picture(id: &str, cut: Option<&El>) -> El {
    let blip = node("blip", &[("r:embed", id)], Vec::new());
    let fill = [blip].into_iter().chain(cut.cloned()).collect();
    node(
        "pic",
        &[],
        vec![node("blipFill", &[], fill), node("spPr", &[], Vec::new())],
    )
}

impl Shelf {
    pub fn new(pkg: &Package, rels: &Rels) -> Shelf {
        let mut out = Shelf::default();
        if let Some(path) = rels.of("cellImage") {
            let own = Rc::new(pkg.rels(path));
            let list = pkg.xml(path);
            for c in list.iter().flat_map(|x| x.all("cellImage")) {
                let name = c.down("pic/nvPicPr/cNvPr").and_then(|n| n.at("name"));
                let fill = c.down("pic/blipFill");
                let id = fill
                    .and_then(|f| f.kid("blip"))
                    .and_then(|b| b.at("r:embed"));
                if let (Some(name), Some(id)) = (name, id) {
                    let e = picture(id, fill.and_then(|f| f.kid("srcRect")));
                    out.named.insert(name.to_owned(), (e, own.clone()));
                }
            }
        }
        out.valued = valued(pkg, rels).unwrap_or_default();
        out
    }

    /// 公式 `=DISPIMG("编号",1)` 说的是哪张。
    pub fn of_formula(&self, text: &str) -> Option<&Shot> {
        self.named.get(shown(text)?)
    }

    pub fn of_value(&self, vm: u32) -> Option<&Shot> {
        self.valued.get(vm.checked_sub(1)? as usize)?.as_ref()
    }
}

/// WPS 的图片公式里的编号。
pub fn shown(formula: &str) -> Option<&str> {
    let rest = formula.split_once("DISPIMG(")?.1;
    rest.trim_start().strip_prefix('"')?.split('"').next()
}

/// Excel 的一格要绕几道：`vm` → 元数据 → 丰富的值 → 图片的编号。
fn valued(pkg: &Package, rels: &Rels) -> Option<Vec<Option<Shot>>> {
    let meta = pkg.xml(rels.of("sheetMetadata")?)?;
    let values = pkg.xml(rels.of("rdRichValue")?)?;
    let shapes = pkg.xml(rels.of("rdRichValueStructure")?)?;
    let load = |kind: &str| {
        let path = rels.of(kind)?;
        Some((pkg.xml(path)?, Rc::new(pkg.rels(path))))
    };
    let (local, web) = (load("richValueRel"), load("rdRichValueWebImage"));

    let kinds: Vec<&El> = meta
        .kid("metadataTypes")
        .iter()
        .flat_map(|t| t.all("metadataType"))
        .collect();
    let rich = kinds
        .iter()
        .position(|k| k.at("name") == Some("XLRICHVALUE"))?;
    let store = meta
        .all("futureMetadata")
        .find(|f| f.at("name") == Some("XLRICHVALUE"))?;
    // 第几条元数据 → 第几个丰富的值。
    let places: Vec<Option<usize>> = store
        .all("bk")
        .map(|b| b.find("rvb")?.at("i")?.parse().ok())
        .collect();
    let values: Vec<&El> = values.all("rv").collect();
    let shapes: Vec<&El> = shapes.all("s").collect();

    let shot = |bk: &El| -> Option<Shot> {
        let rc = bk
            .all("rc")
            .find(|r| r.at("t").and_then(|t| t.parse::<usize>().ok()) == Some(rich + 1))?;
        let at = (*places.get(rc.at("v")?.parse::<usize>().ok()?)?)?;
        let value = values.get(at)?;
        let shape = shapes.get(value.at("s")?.parse::<usize>().ok()?)?;
        let part = |key: &str| {
            let i = shape.all("k").position(|k| k.at("n") == Some(key))?;
            value.all("v").nth(i)?.words().trim().parse::<usize>().ok()
        };
        if let Some(i) = part("_rvRel:LocalImageIdentifier") {
            let (list, own) = local.as_ref()?;
            let id = list.all("rel").nth(i)?.at("r:id")?;
            return Some((picture(id, None), own.clone()));
        }
        let (list, own) = web.as_ref()?;
        let one = list.all("webImageSrd").nth(part("WebImageIdentifier")?)?;
        Some((picture(one.kid("blip")?.at("r:id")?, None), own.clone()))
    };
    Some(meta.kid("valueMetadata")?.all("bk").map(shot).collect())
}

/// 嵌入的对象或者控件：摆在哪儿（`from`、`to` 的那一层）、什么样子。
pub enum Extra {
    Shown {
        anchor: El,
        e: El,
        rels: Rc<Rels>,
    },
    /// 样子在绘图层里藏着，编号是它：显示出来，文字前面添上记号。那里没有的，照 `spare` 画。
    Hidden {
        id: String,
        mark: &'static str,
        spare: Option<(El, El)>,
    },
    /// 没有存样子，画不出来：是不是控件。
    Lost {
        control: bool,
    },
}

/// 表里的对象和控件。`x` 是工作表去掉格子的部分。
pub fn extras(x: &El, pkg: &Package, rels: &Rc<Rels>) -> Vec<Extra> {
    let objects = x.all("oleObjects").flat_map(|o| o.all("oleObject"));
    let controls = x.all("controls").flat_map(|c| c.all("control"));
    let all = objects
        .map(|o| (o, "objectPr", false))
        .chain(controls.map(|c| (c, "controlPr", true)));
    // 老文件把样子放在 VML 里；有的程序只写 VML，工作表里不提。
    let path = x
        .kid("legacyDrawing")
        .and_then(|d| d.at("r:id"))
        .and_then(|id| rels.target(id));
    let read = |p: &str| Some((parse(&pkg.text(p)?)?, Rc::new(pkg.rels(p))));
    let (vml, own) = path.and_then(read).unwrap_or_default();
    let mut met = Vec::new();
    let mut out: Vec<Extra> = all
        .map(|(e, props, control)| {
            let shape = e.at("shapeId").unwrap_or("");
            met.push(shape.to_owned());
            let props = e.kid(props);
            let id = props.and_then(|p| p.at("r:id"));
            let anchor = props.and_then(|p| p.kid("anchor"));
            if let (Some(id), Some(anchor)) = (id, anchor) {
                return Extra::Shown {
                    anchor: anchor.clone(),
                    e: picture(id, None),
                    rels: rels.clone(),
                };
            }
            let old = vml.all("shape").find(|s| number(s) == Some(shape));
            let form = e
                .at("r:id")
                .and_then(|id| rels.target(id))
                .filter(|p| p.contains("ctrlProp"))
                .and_then(|p| pkg.xml(p));
            if let Some(mark) = form.as_ref().and_then(mark) {
                return Extra::Hidden {
                    id: shape.to_owned(),
                    mark,
                    spare: old.and_then(|s| {
                        let anchor = anchor.cloned().or_else(|| place(s))?;
                        Some((anchor, form_shape(s, mark)))
                    }),
                };
            }
            old.and_then(|s| from_vml(s, &own))
                .unwrap_or(Extra::Lost { control })
        })
        .collect();
    let rest = vml.all("shape").filter(|s| {
        let kind = s.kid("ClientData").and_then(|c| c.at("ObjectType"));
        // 批注另有地方显示；图片是上面那些对象的样子。
        !matches!(kind, None | Some("Note" | "Pict"))
            && !number(s).is_some_and(|n| met.iter().any(|m| m == n))
    });
    out.extend(rest.map(|s| from_vml(s, &own).unwrap_or(Extra::Lost { control: true })));
    out
}

/// VML 图形的编号。
fn number(s: &El) -> Option<&str> {
    s.at("id")?.strip_prefix("_x0000_s")
}

/// 表单控件显示成什么：复选框、单选钮带着选没选的记号，别的只有文字。列表之类的没存
/// 看得见的内容，`None`。
fn mark(form: &El) -> Option<&'static str> {
    let on = form
        .at("checked")
        .is_some_and(|c| c.eq_ignore_ascii_case("checked") || c == "1");
    mark_of(form.at("objectType")?, on)
}

fn mark_of(kind: &str, on: bool) -> Option<&'static str> {
    Some(match kind {
        "CheckBox" | "Checkbox" => ["☐ ", "☑ "][usize::from(on)],
        "Radio" => ["○ ", "◉ "][usize::from(on)],
        "Button" | "Label" | "GBox" => "",
        _ => return None,
    })
}

/// VML 里的一个对象或控件：存了图的用图，不然照文字画。
fn from_vml(s: &El, rels: &Rc<Rels>) -> Option<Extra> {
    let anchor = place(s)?;
    let id = s.kid("imagedata").and_then(|image| {
        let names = ["o:relid", "relid", "r:id"];
        names.iter().find_map(|k| image.at(k))
    });
    let e = match id {
        Some(id) => picture(id, None),
        None => {
            let data = s.kid("ClientData")?;
            let on = data.kid("Checked").is_some_and(|c| c.words().trim() == "1");
            form_shape(s, mark_of(data.at("ObjectType")?, on)?)
        }
    };
    Some(Extra::Shown {
        anchor,
        e,
        rels: rels.clone(),
    })
}

/// 照 VML 里的文字画一个控件：按钮有边框，字在中间；别的只有字。
fn form_shape(s: &El, mark: &str) -> El {
    let kind = s.kid("ClientData").and_then(|c| c.at("ObjectType"));
    let colour = |name: &str, v: &str| {
        let fill = node(
            "solidFill",
            &[],
            vec![node("srgbClr", &[("val", v)], Vec::new())],
        );
        match name {
            "ln" => node("ln", &[("w", "9525")], vec![fill]),
            _ => fill,
        }
    };
    let mut look = vec![node("prstGeom", &[("prst", "rect")], Vec::new())];
    if kind == Some("Button") {
        look.extend([colour("solidFill", "F0F0F0"), colour("ln", "8C8C8C")]);
    }
    let text = s.find("textbox").map(|t| t.words()).unwrap_or_default();
    let text = El::new(Node {
        name: "t".into(),
        text: text.trim().to_owned(),
        ..Node::default()
    });
    let small = node("rPr", &[("sz", "900")], vec![colour("solidFill", "000000")]);
    let align = [("algn", if kind == Some("Button") { "ctr" } else { "l" })];
    let line = vec![
        node("pPr", &align, Vec::new()),
        node("r", &[], vec![small, text]),
    ];
    let body = node(
        "bodyPr",
        &[
            ("anchor", "ctr"),
            ("lIns", "0"),
            ("tIns", "0"),
            ("rIns", "0"),
            ("bIns", "0"),
        ],
        Vec::new(),
    );
    node(
        "sp",
        &[],
        vec![
            node("nvSpPr", &[], Vec::new()),
            node("spPr", &[], look),
            node(
                "txBody",
                &[],
                vec![body, marked(&node("p", &[], line), mark)],
            ),
        ],
    )
}

/// VML 图形摆在哪儿：左上、右下各四个数，是列、列内偏移（像素）、行、行内偏移。
fn place(s: &El) -> Option<El> {
    let at = s.find("Anchor")?.words();
    let n: Vec<f64> = at
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    let [a, b, c, d, e, f, g, h] = n[..] else {
        return None;
    };
    let corner = |name: &str, v: [f64; 4]| {
        let part = |name: &str, v: f64| {
            El::new(Node {
                name: name.into(),
                text: v.to_string(),
                ..Node::default()
            })
        };
        let px = 9525.0;
        node(
            name,
            &[],
            vec![
                part("col", v[0]),
                part("colOff", v[1] * px),
                part("row", v[2]),
                part("rowOff", v[3] * px),
            ],
        )
    };
    Some(node(
        "anchor",
        &[],
        vec![corner("from", [a, b, c, d]), corner("to", [e, f, g, h])],
    ))
}

/// 图形的编号是不是 `id`。
pub fn is_shape(e: &El, id: &str) -> bool {
    let own = e.kid("nvSpPr").and_then(|n| n.kid("cNvPr"));
    own.is_some_and(|n| n.at("id") == Some(id) && n.at("hidden").is_some_and(truth))
}

/// 不再藏着的图形，第一段文字前面添上 `mark`。
pub fn uncover(e: &El, mark: &str) -> El {
    let mut n = Node::clone(e);
    if n.is("cNvPr") {
        n.attrs.retain(|a| &*a.0 != "hidden");
        return n.into();
    }
    let mut first = !mark.is_empty();
    for k in &mut n.kids {
        if k.is("nvSpPr") || k.is("cNvPr") {
            *k = uncover(k, "");
        } else if k.is("txBody") {
            let mut body = Node::clone(k);
            for p in body.kids.iter_mut().filter(|p| p.is("p")).take(1) {
                *p = marked(p, mark);
                first = false;
            }
            *k = body.into();
        }
    }
    if first {
        let p = marked(&node("p", &[], Vec::new()), mark);
        n.kids.push(node("txBody", &[], vec![p]));
    }
    n.into()
}

fn marked(p: &El, mark: &str) -> El {
    if mark.is_empty() {
        return p.clone();
    }
    let mut n = Node::clone(p);
    // 指定字体，不然会画成彩色的表情。
    let mut look = p.kid("r").and_then(|r| r.kid("rPr")).map_or_else(
        || Node::clone(&node("rPr", &[], Vec::new())),
        |l| Node::clone(l),
    );
    look.kids.retain(|k| !k.is("latin") && !k.is("ea"));
    for k in ["latin", "ea"] {
        let face = node(k, &[("typeface", "Segoe UI Symbol")], Vec::new());
        look.kids.push(face);
    }
    let text = El::new(Node {
        name: "t".into(),
        text: mark.to_owned(),
        ..Node::default()
    });
    let run = node("r", &[], vec![look.into(), text]);
    let at = n.kids.iter().take_while(|k| k.is("pPr")).count();
    n.kids.insert(at, run);
    n.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    fn made(files: &[(&str, String)]) -> Package {
        let all = files
            .iter()
            .map(|(p, t)| ((*p).to_owned(), t.clone().into_bytes()));
        Package::made(all.collect())
    }

    fn links(list: &[(&str, &str, &str)]) -> String {
        let all: String = list
            .iter()
            .map(|(id, kind, to)| {
                format!(r#"<Relationship Id="{id}" Type="{R}/{kind}" Target="{to}"/>"#)
            })
            .collect();
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{all}</Relationships>"#
        )
    }

    fn path(s: Option<&Shot>) -> Option<String> {
        let (e, rels) = s?;
        let id = e.down("blipFill/blip")?.at("r:embed")?;
        rels.target(id).map(str::to_owned)
    }

    #[test]
    fn finds_pictures_in_cells() {
        let pkg = made(&[
            (
                "xl/_rels/workbook.xml.rels",
                links(&[
                    ("a", "cellImage", "cellimages.xml"),
                    ("b", "sheetMetadata", "metadata.xml"),
                    ("c", "rdRichValue", "richData/rdrichvalue.xml"),
                    ("d", "rdRichValueStructure", "richData/rdrichvaluestructure.xml"),
                    ("e", "richValueRel", "richData/richValueRel.xml"),
                    ("f", "rdRichValueWebImage", "richData/rdRichValueWebImage.xml"),
                ]),
            ),
            (
                "xl/cellimages.xml",
                format!(
                    r#"<c:cellImages xmlns:c="http://www.wps.cn/officeDocument/2017/etCustomData" xmlns:x="u:x" xmlns:a="u:a" xmlns:r="{R}"><c:cellImage><x:pic><x:nvPicPr><x:cNvPr id="1" name="ID_AB"/></x:nvPicPr><x:blipFill><a:blip r:embed="rId1"/></x:blipFill></x:pic></c:cellImage></c:cellImages>"#
                ),
            ),
            (
                "xl/_rels/cellimages.xml.rels",
                links(&[("rId1", "image", "media/w.png")]),
            ),
            (
                "xl/metadata.xml",
                r#"<metadata><metadataTypes><metadataType name="XLDAPR"/><metadataType name="XLRICHVALUE"/></metadataTypes><futureMetadata name="XLRICHVALUE"><bk><extLst><ext><rvb i="1"/></ext></extLst></bk><bk><extLst><ext><rvb i="0"/></ext></extLst></bk></futureMetadata><valueMetadata><bk><rc t="2" v="0"/></bk><bk><rc t="2" v="1"/></bk><bk><rc t="1" v="0"/></bk></valueMetadata></metadata>"#.into(),
            ),
            (
                "xl/richData/rdrichvalue.xml",
                r#"<rvData><rv s="1"><v>0</v><v>1</v></rv><rv s="0"><v>1</v><v>5</v></rv></rvData>"#.into(),
            ),
            (
                "xl/richData/rdrichvaluestructure.xml",
                r#"<rvStructures><s t="_localImage"><k n="_rvRel:LocalImageIdentifier" t="i"/><k n="CalcOrigin" t="i"/></s><s t="_webimage"><k n="WebImageIdentifier" t="i"/><k n="CalcOrigin" t="i"/></s></rvStructures>"#.into(),
            ),
            (
                "xl/richData/richValueRel.xml",
                format!(r#"<richValueRels xmlns:r="{R}"><rel r:id="rId7"/><rel r:id="rId8"/></richValueRels>"#),
            ),
            (
                "xl/richData/_rels/richValueRel.xml.rels",
                links(&[("rId8", "image", "../media/e.png")]),
            ),
            (
                "xl/richData/rdRichValueWebImage.xml",
                format!(r#"<webImagesSrd xmlns:r="{R}"><webImageSrd><address r:id="rId1"/><blip r:id="rId2"/></webImageSrd></webImagesSrd>"#),
            ),
            (
                "xl/richData/_rels/rdRichValueWebImage.xml.rels",
                links(&[("rId2", "image", "../media/n.png")]),
            ),
        ]);
        let s = Shelf::new(&pkg, &pkg.rels("xl/workbook.xml"));
        let named = |f: &str| path(s.of_formula(f));
        assert_eq!(
            named(r#"_xlfn.DISPIMG("ID_AB",1)"#).as_deref(),
            Some("xl/media/w.png")
        );
        assert_eq!(named(r#"DISPIMG("ID_X",1)"#), None);
        let valued = |vm| path(s.of_value(vm));
        assert_eq!(valued(1).as_deref(), Some("xl/media/e.png"));
        assert_eq!(valued(2).as_deref(), Some("xl/media/n.png"));
        assert_eq!((valued(0), valued(3), valued(4)), (None, None, None));
    }

    #[test]
    fn objects_and_controls() {
        let pkg = made(&[
            (
                "s/_rels/a.xml.rels",
                links(&[
                    ("p", "image", "o.emf"),
                    ("c", "ctrlProp", "ctrlProps/ctrlProp1.xml"),
                    ("l", "ctrlProp", "ctrlProps/ctrlProp2.xml"),
                    ("v", "vmlDrawing", "v.vml"),
                ]),
            ),
            (
                "s/ctrlProps/ctrlProp1.xml",
                r#"<formControlPr objectType="CheckBox" checked="Checked"/>"#.into(),
            ),
            (
                "s/ctrlProps/ctrlProp2.xml",
                r#"<formControlPr objectType="List"/>"#.into(),
            ),
            (
                "s/v.vml",
                r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:x"><v:shape id="_x0000_s9"><v:imagedata o:relid="r1"/><x:ClientData><x:Anchor>1, 2, 3, 4, 5, 6, 7, 8</x:Anchor></x:ClientData></v:shape><v:shape id="_x0000_s20"><v:textbox><div>开始</div></v:textbox><x:ClientData ObjectType="Button"><x:Anchor>1, 2, 3, 4, 5, 6, 7, 8</x:Anchor></x:ClientData></v:shape><v:shape id="_x0000_s21"><x:ClientData ObjectType="Drop"/></v:shape><v:shape id="_x0000_s22"><x:ClientData ObjectType="Note"/></v:shape></xml>"#.into(),
            ),
        ]);
        let x = parse(&format!(
            r#"<worksheet xmlns:r="{R}"><legacyDrawing r:id="v"/><oleObjects><oleObject shapeId="8"><objectPr r:id="p"><anchor><from/><to/></anchor></objectPr></oleObject><oleObject shapeId="9" r:id="z"/><oleObject shapeId="10"/></oleObjects><controls><control shapeId="3" r:id="c"><controlPr/></control><control shapeId="4" r:id="l"/></controls></worksheet>"#
        ))
        .unwrap();
        let all = extras(&x, &pkg, &Rc::new(pkg.rels("s/a.xml")));
        assert!(matches!(&all[0], Extra::Shown { rels, .. } if rels.target("p").is_some()));
        assert!(
            matches!(&all[1], Extra::Shown { anchor, .. } if anchor.down("to/rowOff").unwrap().words() == "76200")
        );
        assert!(matches!(all[2], Extra::Lost { control: false }));
        assert!(matches!(&all[3], Extra::Hidden { id, mark: "☑ ", spare: None } if id == "3"));
        assert!(matches!(all[4], Extra::Lost { control: true }));
        // 只写在 VML 里的：按钮照文字画，下拉框画不了，批注不算。
        assert!(matches!(&all[5], Extra::Shown { e, .. } if e.words() == "开始"));
        assert!(matches!(all[6], Extra::Lost { control: true }));
        assert_eq!(all.len(), 7);
    }

    #[test]
    fn hidden_shapes_come_out() {
        let e = parse(r#"<sp><nvSpPr><cNvPr id="3" hidden="1"/></nvSpPr><txBody><p><pPr/><r><rPr sz="900"/><t>同意</t></r></p><p><r><t>乙</t></r></p></txBody></sp>"#).unwrap();
        assert!(is_shape(&e, "3") && !is_shape(&e, "4"));
        let e = uncover(&e, "☑ ");
        assert!(!is_shape(&e, "3"));
        let body = e.kid("txBody").unwrap();
        assert_eq!(body.words(), "☑ 同意乙");
        assert_eq!(body.down("p/r/rPr").unwrap().at("sz"), Some("900"));
        let bare = parse(r#"<sp><nvSpPr><cNvPr id="3" hidden="1"/></nvSpPr></sp>"#).unwrap();
        assert_eq!(uncover(&bare, "○ ").words(), "○ ");
        assert!(uncover(&bare, "").kid("txBody").is_none());
    }
}
