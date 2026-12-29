//! 印章：签名文件说盖在哪一页的哪儿，图片在印章数据（ASN.1）里。

use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use specular_drawpage::kurbo::{Affine, Rect};

use super::super::pdf::{Id, matrix};
use super::super::xml::{El, Package};
use super::draw::{Canvas, Sink, area, put_picture, within};
use super::res::{Res, find};
use super::{Doc, layers};

/// 盖在页面上的一个章。
pub struct Stamp {
    at: Rect,
    /// 骑缝章：只显示这一块，从章的左上角算。
    clip: Option<Rect>,
    picture: Rc<Picture>,
}

struct Picture {
    /// 算第几份文件：和正文的编号错开。
    file: usize,
    kind: String,
    data: Vec<u8>,
    /// 放进 PDF 以后是几号。
    made: OnceCell<Option<Id>>,
}

/// 按页的编号。
pub fn read(pkg: &Package, doc: &Doc, body: &El, sink: &mut Sink) -> HashMap<String, Vec<Stamp>> {
    let mut out: HashMap<String, Vec<Stamp>> = HashMap::new();
    for list in body.all("Signatures") {
        let at = find(pkg, "", &list.words());
        let Some(all) = pkg.xml(&at) else { continue };
        for s in all.all("Signature") {
            let Some(own) = s.at("BaseLoc").map(|b| find(pkg, &at, b)) else {
                continue;
            };
            let Some(e) = pkg.xml(&own) else { continue };
            let Some(signed) = e.kid("SignedInfo") else {
                continue;
            };
            let places: Vec<&El> = signed.all("StampAnnot").collect();
            if places.is_empty() {
                // 只有签名，没有章。
                continue;
            }
            let value = e.kid("SignedValue").map(|v| find(pkg, &own, &v.words()));
            let base = signed.down("Seal/BaseLoc");
            let base = base.map(|b| find(pkg, &own, &b.words()));
            let picture = [value, base]
                .into_iter()
                .flatten()
                .find_map(|p| picture(&pkg.read(&p)?, 0));
            let Some((kind, data)) = picture else {
                sink.missing.seals += places.len() as u32;
                continue;
            };
            let picture = Rc::new(Picture {
                file: sink.file(),
                kind,
                data,
                made: OnceCell::new(),
            });
            for p in places {
                let (Some(page), Some(at)) = (p.at("PageRef"), area(p.at("Boundary"))) else {
                    continue;
                };
                // 页的编号就在这份文档里才算。
                if doc.pages.iter().any(|d| d.id == page) {
                    out.entry(page.to_owned()).or_default().push(Stamp {
                        at,
                        clip: area(p.at("Clip")),
                        picture: Rc::clone(&picture),
                    });
                }
            }
        }
    }
    out
}

impl Stamp {
    pub fn draw(
        &self,
        pkg: &Package,
        res: &Res,
        shared: Id,
        to: Affine,
        sink: &mut Sink,
    ) -> String {
        let place = Affine::translate(self.at.origin().to_vec2());
        let clip = self.clip.map(within).unwrap_or_default();
        let head = format!("q {} cm {clip}", matrix(place));
        let size = Affine::scale_non_uniform(self.at.width(), self.at.height());
        if self.picture.kind == "ofd" {
            // 章本身也是一份 OFD：把它的第一页缩放到这么大。
            let made = self.nested(shared, to * place, sink);
            if made.is_none() {
                sink.missing.seals += 1;
            }
            return made.map_or_else(String::new, |m| format!("{head}{m}Q "));
        }
        let (pdf, data) = (&mut sink.pdf, &self.picture.data);
        let made = &self.picture.made;
        let Some(id) = *made.get_or_init(|| put_picture(pdf, data, None)) else {
            sink.missing.seals += 1;
            return String::new();
        };
        let mut c = Canvas::new(sink, pkg, res, shared, to).dark();
        c.whole(id, size);
        format!("{head}{}Q ", c.out)
    }

    fn nested(&self, shared: Id, to: Affine, sink: &mut Sink) -> Option<String> {
        let pkg = Package::open(self.picture.data.clone())?;
        let root = pkg.xml("OFD.xml")?;
        let at = root.down("DocBody/DocRoot")?.words();
        let doc = Doc::read(&pkg, find(&pkg, "", &at), sink)?;
        let mut res = Res::new(self.picture.file);
        if let Some(c) = doc.root.kid("CommonData") {
            res.load_all(&pkg, &doc.path, c);
        }
        let p = doc.pages.first()?;
        for r in p.e.all("PageRes") {
            res.load(&pkg, &find(&pkg, &p.path, &r.words()));
        }
        let fit = Affine::scale_non_uniform(
            self.at.width() / p.size.width(),
            self.at.height() / p.size.height(),
        ) * Affine::translate(-p.size.origin().to_vec2());
        let mut c = Canvas::new(sink, &pkg, &res, shared, to * fit).dark();
        layers(&mut c, &p.e);
        Some(format!("{} cm {}", matrix(fit), c.out))
    }
}

/// 一段 ASN.1：种类、内容、后面剩下的。
fn part(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (kind, first) = (*b.first()?, usize::from(*b.get(1)?));
    let (len, at) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7F;
        if n == 0 || n > 4 {
            return None;
        }
        let len = b
            .get(2..2 + n)?
            .iter()
            .fold(0, |l, b| l << 8 | usize::from(*b));
        (len, 2 + n)
    };
    let end = at.checked_add(len)?;
    Some((kind, b.get(at..end)?, &b[end..]))
}

/// 印章的图片：一组里依次是格式的名字、内容、宽、高。不同年份的标准套法不同，都这么找。
fn picture(b: &[u8], depth: usize) -> Option<(String, Vec<u8>)> {
    const GROUP: u8 = 0x30;
    if depth > 16 {
        return None;
    }
    let mut rest = b;
    while let Some((kind, own, next)) = part(rest) {
        if kind == GROUP {
            if let Some((0x16 | 0x0C | 0x13, name, more)) = part(own)
                && let Some((0x04, data, more)) = part(more)
                && let Some((0x02, _, more)) = part(more)
                && let Some((0x02, _, _)) = part(more)
            {
                let name = String::from_utf8_lossy(name).to_lowercase();
                return Some((name, data.to_vec()));
            }
            if let Some(p) = picture(own, depth + 1) {
                return Some(p);
            }
        } else if kind & 0xE0 == 0xA0 || kind == 0x04 && own.first() == Some(&GROUP) {
            // 有的整个包在签名（CMS）里面。
            if let Some(p) = picture(own, depth + 1) {
                return Some(p);
            }
        }
        rest = next;
    }
    None
}
