//! 幻灯片：每张一页，形状照着位置摆。

use std::collections::HashMap;
use std::fmt::Write;

use super::draw::{Color, ColorMap, EMU, Fill, Kit, Look, Place, Theme, r2};
use super::review::{self, Draft, Mark, Review};
use super::shapes::{self, Host, Levels, TextSetup};
use super::xml::{El, Package, Rels};
use super::{Made, Page, link};

/// 一张版式或母版。
struct Sheet {
    e: El,
    rels: Rels,
}

impl Sheet {
    fn read(pkg: &Package, path: &str) -> Option<Sheet> {
        Some(Sheet {
            e: pkg.xml(path)?,
            rels: pkg.rels(path),
        })
    }

    fn shapes(&self) -> Option<&El> {
        self.e.down("cSld/spTree")
    }
}

/// 占位符的种类和编号。
fn holder(sp: &El) -> Option<(&str, &str)> {
    let nv = sp.kids.iter().find(|k| k.name.starts_with("nv"))?;
    let ph = nv.down("nvPr/ph")?;
    Some((ph.at("type").unwrap_or("body"), ph.at("idx").unwrap_or("0")))
}

/// 这一张的演讲者备注，一段一行。
fn speech(pkg: &Package, slide: &Sheet) -> Option<String> {
    let page = pkg.xml(slide.rels.of("notesSlide")?)?;
    let body = page
        .down("cSld/spTree")?
        .kids
        .iter()
        .find(|k| holder(k).is_some_and(|h| h.0 == "body"))?
        .kid("txBody")?;
    let lines: Vec<String> = body.all("p").map(|p| p.words()).collect();
    Some(lines.join("\n").trim().to_owned())
}

/// 谁写的批注：编号对名字。新老两种批注各有各的名单。
fn people(pkg: &Package, rels: &Rels) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for kind in ["commentAuthors", "authors"] {
        let list = rels.of(kind).and_then(|p| pkg.xml(p));
        for a in list.iter().flat_map(|l| &l.kids) {
            if let (Some(id), Some(name)) = (a.at("id"), a.at("name")) {
                out.insert(id.to_owned(), name.to_owned());
            }
        }
    }
    out
}

/// 老的批注直接写着字，新的一段一段。
fn said(e: &El) -> String {
    if e.is("text") {
        e.words()
    } else {
        review::words(e)
    }
}

/// 这一张上的批注。
fn remarks(
    pkg: &Package,
    slide: &Sheet,
    who: &HashMap<String, String>,
    page: u32,
    (w, h): (f64, f64),
    host: &Slide<'_>,
    out: &mut Review,
) {
    let person = |c: &El| {
        let id = c.at("authorId").unwrap_or("");
        let name = who.get(id).map(String::as_str).or(c.at("author"));
        name.unwrap_or("").to_owned()
    };
    // 说的是哪个形状，就标在那个形状上。
    let shape = |id: &str| {
        let has = |k: &El| {
            let mut all = Vec::new();
            k.find_all("cNvPr", &mut all);
            all.iter().any(|c| c.at("id") == Some(id))
        };
        let sp = slide.shapes()?.kids.iter().find(|k| has(k))?;
        let own = sp
            .down("spPr/xfrm")
            .or_else(|| sp.down("grpSpPr/xfrm"))
            .or_else(|| sp.kid("xfrm"));
        let p = own.and_then(Place::read).or_else(|| host.inherit(sp).0)?;
        Some([p.x / w, p.y / h, (p.x + p.w) / w, (p.y + p.h) / h].map(|v| v as f32))
    };
    let mut parts: Vec<&str> = slide
        .rels
        .list()
        .filter(|r| r.1 == "comments")
        .map(|r| r.0)
        .collect();
    parts.sort_unstable();
    for part in parts {
        let Some(list) = pkg.xml(part) else { continue };
        let mut seen: HashMap<(String, String), usize> = HashMap::new();
        for c in list.all("cm") {
            let text = c.kid("txBody").or(c.kid("text"));
            // 新的批注记的是世界时间。
            let when = c.at("created").map(review::local);
            let when = when.or(c.at("dt").map(str::to_owned));
            let mut d = Draft::new(Mark::Note, &person(c), &when.unwrap_or_default());
            d.text = text.map(said).unwrap_or_default();
            d.done = c.at("status") == Some("resolved");
            d.page = Some(page);
            let spot = c.kid("pos").and_then(|p| Some((p.num("x")?, p.num("y")?)));
            // 新的批注记着形状的编号；老的按 1/576 英寸记一个点。
            let old = c.at("idx").is_some();
            let target = c.find("spMk").or_else(|| c.find("picMk"));
            let target = target.or_else(|| c.find("graphicFrameMk"));
            let around = target.and_then(|t| shape(t.at("id")?));
            d.areas.extend(around.or_else(|| {
                let (x, y) = spot?;
                let k = if old { 8.0 } else { EMU };
                let (x, y) = ((x / k / w) as f32, (y / k / h) as f32);
                let (x, y) = (x.clamp(0.0, 0.98), y.clamp(0.0, 0.98));
                Some([x, y, x, y])
            }));
            let key = |c: &El| {
                Some((
                    c.at("authorId")?.to_owned(),
                    c.at("idx").or(c.at("id"))?.to_owned(),
                ))
            };
            let parent = c.find("parentCm").and_then(key);
            let to = parent.and_then(|k| seen.get(&k).copied());
            let at = out.push(d, to);
            if let Some(k) = key(c) {
                seen.insert(k, at);
            }
            for r in c.kid("replyLst").iter().flat_map(|l| l.all("reply")) {
                let mut d = Draft::new(
                    Mark::Note,
                    &person(r),
                    &review::local(r.at("created").unwrap_or("")),
                );
                d.text = r.kid("txBody").map(review::words).unwrap_or_default();
                d.page = Some(page);
                out.push(d, Some(at));
            }
        }
    }
}

/// 在版式、母版里找对应的占位符。
fn matching<'a>(tree: &'a El, kind: &str, idx: &str, by_index: bool) -> Option<&'a El> {
    let same = |a: &str, b: &str| {
        let title = |k: &str| matches!(k, "title" | "ctrTitle");
        let body = |k: &str| {
            matches!(
                k,
                "body" | "obj" | "subTitle" | "chart" | "tbl" | "dgm" | "media" | "clipArt" | "pic"
            )
        };
        a == b || (title(a) && title(b)) || (body(a) && body(b))
    };
    let all = || tree.kids.iter().filter_map(|k| Some((k, holder(k)?)));
    if by_index
        && let Some((k, _)) = all().find(|(_, (k, i))| *i == idx && (same(k, kind) || idx != "0"))
    {
        return Some(k);
    }
    all()
        .find(|(_, (k, _))| *k == kind)
        .or_else(|| all().find(|(_, (k, _))| same(k, kind)))
        .map(|(k, _)| k)
}

struct Slide<'a> {
    layout: Option<&'a Sheet>,
    master: Option<&'a Sheet>,
    defaults: Option<&'a El>,
    page: u32,
    /// 正在画的是母版或版式上的装饰，占位符不画。
    backdrop: bool,
}

impl Host for Slide<'_> {
    fn skip(&self, sp: &El) -> bool {
        self.backdrop && holder(sp).is_some()
    }

    fn inherit(&self, sp: &El) -> (Option<Place>, Vec<El>, TextSetup) {
        let mut setup = TextSetup {
            page: Some(self.page),
            ..TextSetup::default()
        };
        let mut props = Vec::new();
        let mut place = None;
        let styles = self.master.and_then(|m| m.e.kid("txStyles"));
        let mut kind = "";
        if let Some((k, idx)) = holder(sp) {
            kind = k;
            let layout = self
                .layout
                .and_then(Sheet::shapes)
                .and_then(|t| matching(t, k, idx, true));
            // 版式里写的种类比幻灯片自己的可靠。
            let real = layout.and_then(holder).map_or(k, |h| h.0);
            let master = self
                .master
                .and_then(Sheet::shapes)
                .and_then(|t| matching(t, real, idx, false));
            for s in [layout, master].into_iter().flatten() {
                place = place.or_else(|| s.down("spPr/xfrm").and_then(Place::read));
                props.extend(s.kid("spPr").cloned());
                setup.levels.0.extend(s.down("txBody/lstStyle").cloned());
                setup.body.extend(s.down("txBody/bodyPr").cloned());
                if setup.color.is_none() && s.down("style/fontRef").is_some() {
                    setup.major =
                        s.down("style/fontRef").and_then(|f| f.at("idx")) == Some("major");
                }
            }
        }
        let list = match kind {
            "title" | "ctrTitle" => "titleStyle",
            "body" | "subTitle" | "obj" | "chart" | "tbl" | "dgm" | "media" | "clipArt" | "pic" => {
                "bodyStyle"
            }
            _ => "otherStyle",
        };
        // 普通的文本框和形状听演示文稿的，不听母版的“其他”样式；那个是给表格的。
        if list == "otherStyle" {
            setup.levels.0.extend(self.defaults.cloned());
        }
        setup
            .levels
            .0
            .extend(styles.and_then(|s| s.kid(list)).cloned());
        setup.levels.0.extend(self.defaults.cloned());
        (place, props, setup)
    }

    fn cells(&self) -> Levels {
        let mut l = Levels::default();
        if let Some(o) = self.master.and_then(|m| m.e.down("txStyles/otherStyle")) {
            // 只要字号，颜色归表格样式管。
            let mut x = String::from("<x>");
            for k in &o.kids {
                if let Some(n) = k.kid("defRPr").and_then(|d| d.num("sz")) {
                    let _ = write!(x, "<{0}><defRPr sz=\"{n}\"/></{0}>", k.name);
                }
            }
            x.push_str("</x>");
            l.0.extend(super::xml::parse(&x));
        }
        l.0.extend(shapes::default_levels().0);
        l
    }

    fn text(
        &mut self,
        sp: &El,
        setup: &TextSetup,
        look: &Look<'_>,
        kit: &mut Kit,
    ) -> Option<String> {
        // 页脚、日期、页码：母版上有不等于这一页有，只看幻灯片自己的。
        let tx = sp.kid("txBody")?;
        let filled =
            !tx.words().trim().is_empty() || tx.find("oMath").is_some() || tx.find("fld").is_some();
        filled.then(|| shapes::paragraphs(tx, setup, look, kit))
    }
}

fn color_map(e: Option<&El>) -> ColorMap {
    e.iter()
        .flat_map(|m| m.attrs.iter())
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// 里面的字用什么语言；英语到处都标，不算数。
fn spoken(e: &El) -> Option<&str> {
    e.at("lang")
        .filter(|l| !l.starts_with("en"))
        .or_else(|| e.kids.iter().find_map(spoken))
}

fn background(e: &El, look: &Look<'_>, kit: &mut Kit) -> Option<Fill> {
    let bg = e.down("cSld/bg")?;
    if let Some(p) = bg.kid("bgPr") {
        return look.fill(p, kit);
    }
    look.style_fill(bg.kid("bgRef")?, kit)
}

/// 主题跟着母版走，几张母版各有各的。
struct Master {
    sheet: Sheet,
    theme: Theme,
    map: ColorMap,
}

pub fn convert(pkg: Package) -> Option<Made> {
    let main = pkg
        .rels("")
        .of("officeDocument")
        .unwrap_or("ppt/presentation.xml")
        .to_owned();
    let show = pkg.xml(&main)?;
    let rels = pkg.rels(&main);
    let size = show.kid("sldSz");
    let get = |n: &str, d: f64| size.and_then(|s| s.num(n)).unwrap_or(d) / super::draw::EMU;
    let (w, h) = (get("cx", 9_144_000.0), get("cy", 6_858_000.0));
    let usual = (w, h);
    let drawing = show.flag("drawing") == Some(true);
    let mut masters: HashMap<String, Master> = HashMap::new();
    let mut layouts: HashMap<String, Sheet> = HashMap::new();
    let defaults = show.kid("defaultTextStyle").cloned();
    let mut slides: Vec<(String, bool)> = show
        .kid("sldIdLst")
        .iter()
        .flat_map(|l| l.all("sldId"))
        .filter_map(|s| Some((rels.target(s.at("r:id")?)?.to_owned(), false)))
        .collect();
    // 模板里可能一张幻灯片也没有，那就看它的版式。
    if slides.is_empty() {
        for m in show
            .kid("sldMasterIdLst")
            .iter()
            .flat_map(|l| l.all("sldMasterId"))
        {
            let Some(m) = m.at("r:id").and_then(|id| rels.target(id)) else {
                continue;
            };
            let (x, r) = (pkg.xml(m)?, pkg.rels(m));
            let of = x
                .kid("sldLayoutIdLst")
                .iter()
                .flat_map(|l| l.all("sldLayoutId"))
                .filter_map(|l| r.target(l.at("r:id")?).map(|t| (t.to_owned(), true)))
                .collect::<Vec<_>>();
            slides.extend(of);
        }
    }
    let mut kit = Kit::new(None);
    kit.open = show.at("open") == Some("1");
    let mut html = String::new();
    // 第一页多大。
    let mut first = None;
    let mut pages = Vec::new();
    let mut review = Review::default();
    let who = people(&pkg, &rels);
    kit.pkg = Some(pkg);
    for (n, (path, is_layout)) in slides.iter().enumerate() {
        let pkg = kit.pkg.as_ref()?;
        let Some(slide) = Sheet::read(pkg, path) else {
            pages.push(Page {
                name: tf!("无法读取第 {n} 张幻灯片", n = n + 1),
                level: 0,
                notes: String::new(),
                hidden: false,
            });
            let _ = write!(
                html,
                r#"<div class="page" style="width:{0}pt;height:{1}pt">{2}</div>"#,
                r2(w),
                r2(h),
                shapes::note(t!("无法读取此幻灯片"), w, h)
            );
            continue;
        };
        // 从开放文档换来的，每一页自己写着多大；网页里和第一页不一样的另起一种纸。
        let own = |n: &str| slide.e.num(n).map(|v| v / super::draw::EMU);
        let (w, h) = (own("cx").unwrap_or(w), own("cy").unwrap_or(h));
        let first = *first.get_or_insert((w, h));
        let paper = if (w - first.0).abs() < 0.01 && (h - first.1).abs() < 0.01 {
            String::new()
        } else {
            let _ = write!(
                html,
                "<style>@page p{n}{{margin:0;size:{}pt {}pt}}</style>",
                r2(w),
                r2(h)
            );
            format!("page:p{n};")
        };
        let layout_path = if *is_layout {
            Some(path.clone())
        } else {
            slide.rels.of("slideLayout").map(str::to_owned)
        };
        if let Some(l) = &layout_path
            && !layouts.contains_key(l)
            && let Some(s) = Sheet::read(pkg, l)
        {
            layouts.insert(l.clone(), s);
        }
        let layout = layout_path.as_ref().and_then(|l| layouts.get(l));
        let master_path = layout
            .and_then(|l| l.rels.of("slideMaster"))
            .map(str::to_owned);
        if let Some(m) = &master_path
            && !masters.contains_key(m)
            && let Some(sheet) = Sheet::read(pkg, m)
        {
            let theme = sheet.rels.of("theme").and_then(|t| pkg.xml(t));
            let map = color_map(sheet.e.kid("clrMap"));
            masters.insert(
                m.clone(),
                Master {
                    theme: Theme::new(theme.as_ref()),
                    map,
                    sheet,
                },
            );
        }
        let empty = Master {
            sheet: Sheet {
                e: El::default(),
                rels: Rels::default(),
            },
            theme: Theme::new(None),
            map: ColorMap::new(),
        };
        let master = master_path
            .as_ref()
            .and_then(|m| masters.get(m))
            .unwrap_or(&empty);
        // 这一页可以另用一套颜色对应。
        let own = |s: &Sheet| {
            s.e.down("clrMapOvr/overrideClrMapping")
                .map(|m| color_map(Some(m)))
        };
        let layout_map = layout.and_then(own);
        let slide_map = own(&slide).or_else(|| layout_map.clone());
        let map = slide_map.as_ref().unwrap_or(&master.map);
        let look = |rels, map| Look {
            theme: &master.theme,
            map,
            rels,
            ph: None,
            group: None,
            cast: None,
        };
        let here = look(&slide.rels, map);

        kit.lang = spoken(&slide.e)
            .or(defaults.as_ref().and_then(spoken))
            .unwrap_or("")
            .to_owned();
        let mut back = background(&slide.e, &here, &mut kit);
        if back.is_none()
            && let Some(l) = layout
        {
            back = background(&l.e, &look(&l.rels, map), &mut kit);
        }
        let back =
            back.or_else(|| background(&master.sheet.e, &look(&master.sheet.rels, map), &mut kit));
        let mut host = Slide {
            layout,
            master: Some(&master.sheet),
            defaults: defaults.as_ref(),
            page: n as u32 + show.num("firstSlideNum").unwrap_or(1.0) as u32,
            backdrop: true,
        };
        let _ = write!(
            html,
            r#"<div class="page"{} style="{paper}width:{}pt;height:{}pt">"#,
            link::marks(
                &std::iter::once(path.as_str())
                    .chain(slide.e.at("name"))
                    .map(link::name)
                    .collect::<Vec<_>>()
            ),
            r2(w),
            r2(h)
        );
        let whole = Place {
            w,
            h,
            ..Place::default()
        };
        let frame = super::geometry::preset("rect", w, h, &super::geometry::Adjust::new());
        let paper = back.unwrap_or(Fill::Solid(here.scheme("bg1").unwrap_or(Color::WHITE)));
        html.push_str(&super::draw::paint(
            &frame, &whole, &paper, None, None, &mut kit,
        ));
        let shows = |s: &Sheet| s.e.flag("showMasterSp") != Some(false);
        if !is_layout && shows(&slide) {
            if let Some(t) = master.sheet.shapes().filter(|_| layout.is_none_or(shows)) {
                html.push_str(&shapes::tree(
                    t,
                    None,
                    &look(&master.sheet.rels, map),
                    &mut kit,
                    &mut host,
                ));
            }
            if let Some(l) = layout
                && let Some(t) = l.shapes()
            {
                html.push_str(&shapes::tree(
                    t,
                    None,
                    &look(&l.rels, map),
                    &mut kit,
                    &mut host,
                ));
            }
        } else if *is_layout
            && shows(&slide)
            && let Some(t) = master.sheet.shapes()
        {
            html.push_str(&shapes::tree(
                t,
                None,
                &look(&master.sheet.rels, map),
                &mut kit,
                &mut host,
            ));
        }
        host.backdrop = false;
        if let Some(t) = slide.shapes() {
            html.push_str(&shapes::tree(t, None, &here, &mut kit, &mut host));
        }
        // 控件（按钮、网页、播放器）只有一张最后看到的样子。
        for c in slide.e.down("cSld/controls").iter().flat_map(|c| &c.kids) {
            match c.find("pic") {
                Some(p) => html.push_str(&shapes::shape(p, None, &here, &mut kit, &mut host)),
                None => kit.lack(t!("部分控件未显示")),
            }
        }
        html.push_str("</div>\n");
        if let Some(pkg) = &kit.pkg {
            remarks(pkg, &slide, &who, n as u32, (w, h), &host, &mut review);
        }
        let title = slide
            .shapes()
            .and_then(|t| {
                t.kids
                    .iter()
                    .find(|k| holder(k).is_some_and(|h| matches!(h.0, "title" | "ctrTitle")))
            })
            .and_then(|t| t.kid("txBody"))
            .map(|t| t.all("p").map(|p| p.words()).collect::<Vec<_>>().join(" "));
        let title = if drawing {
            // 自动起的名字（“page1”）不算。
            slide.e.at("name").map(str::to_owned).filter(|n| {
                !n.strip_prefix("page")
                    .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
            })
        } else if *is_layout {
            slide
                .e
                .kid("cSld")
                .and_then(|c| c.at("name"))
                .map(str::to_owned)
        } else {
            title
        };
        let mut name = title
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let notes = kit
            .pkg
            .as_ref()
            .and_then(|pkg| speech(pkg, &slide))
            .unwrap_or_default();
        let hidden = slide.e.flag("show") == Some(false);
        if hidden {
            name = tf!("（隐藏）{name}", name);
        }
        pages.push(Page {
            name,
            level: 0,
            notes,
            hidden,
        });
    }
    if pages.is_empty() {
        return None;
    }
    Some(Made {
        html,
        kit,
        size: first.unwrap_or(usual),
        pages,
        flow: false,
        drawing,
        open: show.at("open") == Some("1"),
        review,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck(slides: &[&str]) -> Made {
        const NS: &str = r#"xmlns:a="a" xmlns:p="p" xmlns:r="x/relationships""#;
        let mut parts = HashMap::new();
        let mut put = |n: &str, s: String| parts.insert(n.to_owned(), s.into_bytes());
        let (mut list, mut rels) = (String::new(), String::new());
        for (i, s) in slides.iter().enumerate() {
            list.push_str(&format!(r#"<p:sldId id="{}" r:id="r{i}"/>"#, 256 + i));
            rels.push_str(&format!(
                r#"<Relationship Id="r{i}" Type="x/slide" Target="slides/slide{i}.xml"/>"#
            ));
            put(
                &format!("ppt/slides/slide{i}.xml"),
                s.replacen("<p:sld", &format!("<p:sld {NS}"), 1),
            );
        }
        put(
            "ppt/presentation.xml",
            format!(
                r#"<p:presentation {NS}><p:sldIdLst>{list}</p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#
            ),
        );
        put(
            "ppt/_rels/presentation.xml.rels",
            format!("<Relationships>{rels}</Relationships>"),
        );
        convert(Package::made(parts)).unwrap()
    }

    /// 隐藏的幻灯片照样在，只是记下来。
    #[test]
    fn hidden_slides_are_marked() {
        let page = "<p:cSld><p:spTree/></p:cSld></p:sld>";
        let made = deck(&[
            &format!("<p:sld>{page}"),
            &format!(r#"<p:sld show="0">{page}"#),
            &format!(r#"<p:sld show="1">{page}"#),
        ]);
        let hidden: Vec<bool> = made.pages.iter().map(|p| p.hidden).collect();
        assert_eq!(hidden, [false, true, false]);
    }

    /// 单元格：渐变、斜线画得出来；字的影子和倒影另画一份，读屏和查找只认一份。
    #[test]
    fn cells_and_letters_have_their_effects() {
        let run = |props: &str, t: &str| {
            format!(r#"<a:r><a:rPr sz="2400">{props}</a:rPr><a:t>{t}</a:t></a:r>"#)
        };
        let ramp = r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"/></a:gs><a:gs pos="100000"><a:srgbClr val="00FF00"/></a:gs></a:gsLst><a:lin ang="0"/></a:gradFill>"#;
        let cast = r#"<a:effectLst><a:outerShdw dist="25400" dir="0"><a:srgbClr val="808080"/></a:outerShdw><a:reflection stA="50000" endPos="60000"/></a:effectLst>"#;
        let letters = format!(
            r#"<p:sp><p:nvSpPr/><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="4000000" cy="1000000"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:p>{}{}</a:p></p:txBody></p:sp>"#,
            run(&format!("{ramp}{cast}"), "倒着"),
            run(
                r#"<a:uFill><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:uFill>"#,
                "平常"
            )
            .replace("sz=", r#"u="sng" sz="#),
        );
        let table = format!(
            r#"<p:graphicFrame><p:xfrm><a:off x="0" y="0"/><a:ext cx="4000000" cy="1000000"/></p:xfrm><a:graphic><a:graphicData><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="2000000"/></a:tblGrid><a:tr h="500000"><a:tc><a:txBody><a:bodyPr/><a:p/></a:txBody><a:tcPr><a:lnTlToBr w="12700"><a:solidFill><a:srgbClr val="123456"/></a:solidFill></a:lnTlToBr>{ramp}</a:tcPr></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#
        );
        let made = deck(&[&format!(
            "<p:sld><p:cSld><p:spTree>{letters}{table}</p:spTree></p:cSld></p:sld>"
        )]);
        let html = format!("<style>{}</style>{}", made.kit.css(), made.html);
        assert_eq!(html.matches("倒着").count(), 3, "{html}");
        assert_eq!(html.matches(r#"aria-hidden="true""#).count(), 2, "{html}");
        for want in [
            "linear-gradient(90deg,#ff0000 0%,#00ff00 100%)",
            "text-decoration-color:#ff0000",
            r#"<svg class="cf""#,
            "#123456",
        ] {
            assert!(html.contains(want), "{want}\n{html}");
        }
    }
}
