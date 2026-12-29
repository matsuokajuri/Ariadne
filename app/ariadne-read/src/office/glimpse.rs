//! 写法不公开的设计文件（SolidWorks、Inventor、CATIA、Revit、InDesign、Tableau……）：内容读不了，
//! 但软件存的时候夹了一张预览图。只拿出这张图，并且说清楚看到的只是预览图。

use std::path::Path;
use std::sync::Arc;

use memchr::memmem;
use specular_cfb::Cfb;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::old::escher;
use super::pdf::{self, Pdf};
use super::xml::Package;
use crate::pixels;

/// 复合文件里的：零件、装配、图纸、建筑、场景。
const BOXED: &str = " sldprt sldasm slddrw prtdot asmdot drwdot ipt iam idw ipn ide par psm asm dft pwd prt max \
rvt rfa rte rft dgn ";
/// 压缩包里的。
const ZIPPED: &str = " xd f3d f3z scdoc curve vectornator pxd ggb ggt mscz goodnotes emmx eddx ";
/// 开头写着 `V5_CFV2` 的。
const CATIA: &str = " catpart catproduct catdrawing catshape cgr ";
const PAGES: &str = " indd indt indl indb ";
/// Tableau 的工作簿：每张工作表、仪表板各有一张缩略图。
const SHEETS: &str = " twb twbx ";

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = b"\xFF\xD8\xFF";
/// 一张预览图不会比这更大。
const MOST: usize = 32 << 20;

fn among(all: &str, ext: &str) -> bool {
    all.split_whitespace().any(|t| t == ext)
}

/// 扩展名是不是这里管的；`prt`、`asm`、`max` 这样的别处也用，内容不像就不管。
pub fn is_glimpse(ext: &str) -> bool {
    [BOXED, ZIPPED, CATIA, PAGES, SHEETS]
        .iter()
        .any(|all| among(all, ext))
}

pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let found = if among(BOXED, ext) && specular_cfb::sniff(b) {
        boxed(b).into_iter().collect()
    } else if matches!(ext, "sldprt" | "sldasm" | "slddrw") {
        solidworks(b).into_iter().collect()
    } else if among(ZIPPED, ext) && b.starts_with(b"PK") {
        zipped(b).into_iter().collect()
    } else if b.starts_with(b"V5_CFV2") {
        best(pictures(b)).into_iter().collect()
    } else if b.starts_with(b"\x06\x06\xED\xF5\xD8\x1D\x46\xE5") {
        pages(b)
    } else if among(SHEETS, ext) {
        let all = sheets(b)?;
        // 没有存缩略图的 .twb 是文本，照原文显示。
        if all.is_empty() && ext == "twb" {
            return None;
        }
        all
    } else {
        return None;
    };
    Some(show(source, found))
}

fn show(source: &Arc<Source>, mut found: Vec<Vec<u8>>) -> Result<Arc<dyn Session>> {
    if found.is_empty() {
        return Err(crate::told(t!("文件不包含预览图，暂不支持读取其内容")));
    }
    let as_name = |ext: &str| Path::new(source.path()).with_extension(ext);
    let (made, s) = if found.len() > 1 {
        let made = Arc::new(Source::from_vec(as_name("pdf"), book(&found)));
        let s = crate::registry().open_as(Arc::clone(&made), Format::Pdf)?;
        (made, s)
    } else {
        let b = found.remove(0);
        let ext = match () {
            () if b.starts_with(PNG) => "png",
            () if b.starts_with(JPEG) => "jpg",
            () if b.starts_with(b"BM") => "bmp",
            () if b.get(40..44) == Some(b" EMF") => "emf",
            () => "wmf",
        };
        let made = Arc::new(Source::from_vec(as_name(ext), b));
        let s = crate::open(Arc::clone(&made))?;
        (made, s)
    };
    let told = t!("仅显示文件内嵌的预览图，暂不支持读取其内容");
    // 图元文件会换成另一份内容，两边都记下。
    crate::remarks::put(&made, vec![told.to_owned()]);
    if !Arc::ptr_eq(&made, s.source()) {
        crate::remarks::put(s.source(), vec![told.to_owned()]);
    }
    Ok(s)
}

/// 几页预览拼成一份 PDF。
fn book(all: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Pdf::default();
    let tree = out.reserve();
    let mut kids = String::new();
    for b in all {
        let Some(size) = pixels::decode_rgba("picture", b).map(|p| (p.w, p.h)) else {
            continue;
        };
        let Some(id) = super::ofd::put_picture(&mut out, b, None) else {
            continue;
        };
        let (w, h) = size;
        let draw = out.stream("", format!("{w} 0 0 {h} 0 0 cm /P Do").as_bytes());
        let page = out.add(format!(
            "<</Type/Page/Parent {tree} 0 R/MediaBox[0 0 {w} {h}]/Contents {draw} 0 R\
             /Resources<</XObject<</P {id} 0 R>>>>>>"
        ));
        kids += &format!("{page} 0 R ");
    }
    let count = kids.matches('R').count();
    out.put(tree, format!("<</Type/Pages/Count {count}/Kids[{kids}]>>"));
    let root = out.add(format!("<</Type/Catalog/Pages {tree} 0 R>>"));
    let info = out.add(format!("<</Producer{}>>", pdf::string("Ariadne")));
    out.finish(root, info)
}

/// 夹在里面的 PNG 和 JPEG，从头到尾各算一张。
fn pictures(b: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    for at in memmem::find_iter(b, PNG).take(64) {
        let end = memmem::find(&b[at..], b"IEND").map_or(b.len(), |n| at + n + 8);
        out.push(&b[at..end.min(b.len())]);
    }
    for at in memmem::find_iter(b, JPEG).take(64) {
        // 夹在里面的缩略图也有自己的结尾：多给一些，解码时到了结尾自己会停。
        out.push(&b[at..b.len().min(at + MOST)]);
    }
    out
}

/// 能解开的里面最大的一张。
fn best(all: Vec<&[u8]>) -> Option<Vec<u8>> {
    let size = |b: &[u8]| {
        let p = pixels::decode_rgba("picture", b)?;
        // 一小条的是图标，不是预览。
        (p.w.min(p.h) >= 24).then_some(u64::from(p.w) * u64::from(p.h))
    };
    let sized = all.into_iter().filter_map(|b| Some((size(b)?, b)));
    let (_, b) = sized.max_by_key(|p| p.0)?;
    Some(b.to_vec())
}

fn boxed(b: &[u8]) -> Option<Vec<u8>> {
    let c = Cfb::open(b).ok()?;
    let read = |name: &str| c.read(name).ok().filter(|b| b.len() < MOST);
    // SolidWorks 和 Revit 单独放着。
    for name in ["PreviewPNG", "RevitPreview4.0"] {
        if let Some(found) = read(name).and_then(|b| best(pictures(&b))) {
            return Some(found);
        }
    }
    let names: Vec<String> = c.list().map(|(n, _)| n.to_owned()).collect();
    let of_kind = |n: &&String| n.rsplit('/').next().is_some_and(|n| n.starts_with('\x05'));
    // 别的放在属性里：先看里面有没有现成的图，再照剪贴板的写法找。
    let sets: Vec<_> = names
        .iter()
        .filter(of_kind)
        .filter_map(|n| read(n))
        .collect();
    let ready = sets.iter().flat_map(|b| pictures(b)).collect();
    best(ready)
        .or_else(|| sets.iter().find_map(|b| clipped(b)))
        .or_else(|| read("Preview").and_then(|b| bitmap(&b)))
        .or_else(|| {
            // 哪里都没有写：整个翻一遍小的那几个流。
            let small = names
                .iter()
                .filter(|n| c.entry(n).is_some_and(|e| e.size < 4 << 20));
            let all: Vec<_> = small.filter_map(|n| read(n)).collect();
            best(all.iter().flat_map(|b| pictures(b)).collect())
        })
}

/// 没有文件头的位图，补上。
fn bitmap(b: &[u8]) -> Option<Vec<u8>> {
    let made = escher::bitmap(b)?;
    pixels::decode_rgba("picture", &made).map(|_| made)
}

/// 属性集里的 17 号：剪贴板上的一张图。
fn clipped(b: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| {
        let v = b.get(at..at + 4)?;
        Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    };
    for set in 0..word(24)?.min(8) as usize {
        let Some(from) = word(28 + 20 * set + 16).map(|v| v as usize) else {
            break;
        };
        for i in 0..word(from + 4)?.min(4096) as usize {
            let Some((17, at)) = word(from + 8 + 8 * i).zip(word(from + 12 + 8 * i)) else {
                continue;
            };
            let at = from + at as usize;
            // 类型是剪贴板的；大小里算上了后面的标记和格式。
            if word(at)? != 71 {
                continue;
            }
            let size = word(at + 4)? as usize;
            let body = b.get(at + 8..(at + 8 + size).min(b.len()))?;
            let kind = body.get(4..8)?[0];
            let body = &body[8..];
            let made = match kind {
                // 前面八个字节说明有多大，后面才是图元文件。
                3 => crate::metafile::unpack(body.get(8..)?).map(|b| {
                    let long = |at: usize| f64::from(i16::from_le_bytes([body[at], body[at + 1]]));
                    // 单位是 0.01 毫米，换成缇。
                    let (w, h) = (long(2) * 0.567, long(4) * 0.567);
                    if w > 0.0 && h > 0.0 && b.starts_with(&[1, 0]) {
                        escher::with_size(w, h, &b)
                    } else {
                        b
                    }
                }),
                8 | 17 => bitmap(body),
                14 => crate::metafile::unpack(body),
                _ => best(pictures(body)),
            };
            if made.is_some() {
                return made;
            }
        }
    }
    None
}

/// 2015 年以后的 SolidWorks 不用复合文件了：一段段压缩的内容，名字的每个字节都转过几位。
fn solidworks(b: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    for turn in 1..8 {
        let name: Vec<u8> = b"PreviewPNG".iter().map(|c| c.rotate_left(turn)).collect();
        for at in memmem::find_iter(b, &name) {
            let mut out = Vec::new();
            let from = flate2::read::DeflateDecoder::new(&b[at + name.len()..]);
            // 后面接着别的内容，读到哪里算哪里。
            let _ = from.take(MOST as u64).read_to_end(&mut out);
            if let Some(found) = best(pictures(&out)) {
                return Some(found);
            }
        }
    }
    None
}

fn zipped(b: &[u8]) -> Option<Vec<u8>> {
    let pack = Package::open(b.to_vec())?;
    let own = |n: &&str| {
        let n = n.to_lowercase();
        let named = n.contains("preview") || n.contains("thumbnail");
        named && [".png", ".jpg", ".jpeg"].iter().any(|e| n.ends_with(e))
    };
    let mut names: Vec<String> = pack.files().filter(own).map(str::to_owned).collect();
    names.sort();
    let all: Vec<_> = names.iter().take(32).filter_map(|n| pack.read(n)).collect();
    best(all.iter().map(Vec::as_slice).collect())
}

/// InDesign：说明（XMP）里夹着每一页的预览，没有的话有封面的缩略图。
fn pages(b: &[u8]) -> Vec<Vec<u8>> {
    // 存过几次的，前面还留着旧的；最后一份才是现在的。
    let Some(from) = memmem::rfind(b, b"<x:xmpmeta") else {
        return Vec::new();
    };
    let own = &b[from..];
    let own = &own[..memmem::find(own, b"</x:xmpmeta>").unwrap_or(own.len())];
    let within = |tag: &str| {
        let from = memmem::find(own, format!("<xmp:{tag}").as_bytes())?;
        let end = memmem::find(&own[from..], format!("</xmp:{tag}>").as_bytes())?;
        Some(images(&own[from..from + end]))
    };
    let all = within("PageInfo").filter(|a| !a.is_empty());
    all.or_else(|| within("Thumbnails"))
        .unwrap_or_else(|| images(own))
}

/// Tableau：`<thumbnail …>` 里是 base64 的 PNG；打了包的，工作簿在里面。
fn sheets(b: &[u8]) -> Option<Vec<Vec<u8>>> {
    use base64::Engine;
    let unpacked;
    let mut rest = if b.starts_with(b"PK") {
        let pack = Package::open(b.to_vec())?;
        let name = pack.files().find(|n| n.to_lowercase().ends_with(".twb"));
        unpacked = pack.read(name?)?;
        &unpacked[..]
    } else {
        memmem::find(b, b"<workbook").map(|_| b)?
    };
    let mut out = Vec::new();
    while let Some(at) = memmem::find(rest, b"<thumbnail ") {
        rest = &rest[at..];
        let Some(from) = memchr::memchr(b'>', rest) else {
            break;
        };
        rest = &rest[from + 1..];
        let own = &rest[..memchr::memchr(b'<', rest).unwrap_or(rest.len())];
        let plain: Vec<u8> = own
            .iter()
            .copied()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let made = base64::engine::general_purpose::STANDARD.decode(plain);
        out.extend(made.ok().and_then(|b| best(pictures(&b))));
    }
    Some(out)
}

fn images(b: &[u8]) -> Vec<Vec<u8>> {
    use base64::Engine;
    let mut out = Vec::new();
    let mut rest = b;
    // 写成属性的和写成元素的都有。
    while let Some(at) = memmem::find(rest, b"xmpGImg:image") {
        rest = &rest[at + 13..];
        let end = memchr::memchr2(b'<', b'"', rest.get(2..).unwrap_or_default());
        let own = &rest[1..end.map_or(rest.len(), |n| n + 2)];
        // 换行写成了 `&#xA;`。
        let text = String::from_utf8_lossy(own)
            .replace("&#xA;", "")
            .replace("&#10;", "");
        let plain: String = text
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/'))
            .collect();
        let made = base64::engine::general_purpose::STANDARD_NO_PAD.decode(plain);
        if let Some(found) = made.ok().and_then(|b| best(pictures(&b))) {
            out.push(found);
        }
        rest = &rest[own.len()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use specular_office::fixture::{cfb, zip};

    use super::*;

    fn picture(w: u32, h: u32) -> Vec<u8> {
        let data = [200, 30, 30, 255].repeat((w * h) as usize);
        super::super::draw::png(&pixels::Rgba { w, h, data }).unwrap()
    }

    /// 打开以后有多大，说没说只是预览。
    fn seen(name: &str, b: Vec<u8>) -> (u32, u32) {
        let s = crate::open(Arc::new(Source::from_vec(name, b))).unwrap();
        let told = crate::missing(&*s, false);
        assert_eq!(told.len(), 1, "{name}: {told:?}");
        let i = s.info();
        (i.width, i.height)
    }

    #[test]
    fn sheets_of_a_workbook() {
        use base64::Engine;
        let text = |p: &[u8]| base64::engine::general_purpose::STANDARD.encode(p);
        let one = |n: &str, p: Vec<u8>| {
            format!(
                "<thumbnail height='192' name='{n}' width='192'>\n  {}\n  </thumbnail>",
                text(&p)
            )
        };
        let (a, b) = (one("A", picture(192, 192)), one("B", picture(192, 100)));
        let book = |t: &str| {
            format!("<?xml version='1.0'?><workbook><thumbnails>{t}</thumbnails></workbook>")
        };
        assert_eq!(seen("a.twb", book(&a).into_bytes()), (192, 192));
        let both = book(&(a + &b));
        let s = crate::open(Arc::new(Source::from_vec(
            "a.twbx",
            zip(&[("Data/x.hyper", b""), ("book.twb", both.as_bytes())]),
        )));
        assert_eq!(s.unwrap().page_count(), 2);
        let bare = Arc::new(Source::from_vec("a.twb", book("").into_bytes()));
        assert!(open(&bare, "twb").is_none());
    }

    #[test]
    fn previews_of_parts_and_buildings() {
        let head = |b: Vec<u8>| [&b"\0\x01\x02\x03some header"[..], &b].concat();
        let p = head(picture(40, 30));
        assert_eq!(seen("a.sldprt", cfb(&[("PreviewPNG", &p)])), (40, 30));
        assert_eq!(seen("a.rfa", cfb(&[("RevitPreview4.0", &p)])), (40, 30));
        // Inventor：在它自己的属性里，还有更小的图标。
        let both = [p.clone(), head(picture(26, 26))].concat();
        assert_eq!(
            seen("a.ipt", cfb(&[("\x05Zrxrt4arFafyu34gYa3l3ohgHg", &both)])),
            (40, 30)
        );
        // 没有预览的，说清楚。
        let none = Source::from_vec("b.ipt", cfb(&[("Data", b"abc")]));
        let e = crate::open(Arc::new(none)).err().unwrap();
        assert!(e.to_string().contains("预览图"), "{e}");
    }

    /// 3ds Max：摘要里的 17 号，一张没有文件头的位图。
    #[test]
    fn pictures_from_the_clipboard() {
        let mut dib = Vec::new();
        for v in [40u32, 32, 28, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
            dib.extend(v.to_le_bytes());
        }
        dib.extend([10u8, 200, 90].repeat(32 * 28));
        let mut value = Vec::new();
        for v in [71u32, dib.len() as u32 + 8, u32::MAX, 8] {
            value.extend(v.to_le_bytes());
        }
        value.extend(&dib);
        let mut b = vec![0u8; 24];
        b[..4].copy_from_slice(&[0xFE, 0xFF, 0, 0]);
        b.extend(1u32.to_le_bytes());
        b.extend([0u8; 16]);
        b.extend(48u32.to_le_bytes());
        for v in [value.len() as u32 + 16, 1, 17, 16] {
            b.extend(v.to_le_bytes());
        }
        b.extend(&value);
        assert_eq!(
            seen("a.max", cfb(&[("\x05SummaryInformation", &b)])),
            (32, 28)
        );
    }

    #[test]
    fn newer_solidworks_and_packed_files() {
        use std::io::Write;
        let name: Vec<u8> = b"PreviewPNG".iter().map(|c| c.rotate_left(4)).collect();
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&picture(48, 36)).unwrap();
        let b = [
            &b"\x14\0\x06\0\x08\0\x01\x04"[..],
            &[7; 22],
            &name,
            &z.finish().unwrap(),
            &[9; 50],
        ];
        assert_eq!(seen("b.sldasm", b.concat()), (48, 36));
        let (small, large) = (picture(30, 30), picture(64, 40));
        let b = zip(&[("thumbnail.png", &small), ("preview.png", &large)]);
        assert_eq!(seen("b.xd", b), (64, 40));
        let b = [&b"V5_CFV2\0\0"[..], &large, b"tail"].concat();
        assert_eq!(seen("b.CATPart", b), (64, 40));
    }

    #[test]
    fn pages_of_indesign() {
        use base64::Engine;
        let one = |w: u32| {
            let b = base64::engine::general_purpose::STANDARD.encode(picture(w, 50));
            let lines: Vec<&str> = b
                .as_bytes()
                .chunks(76)
                .map(|c| std::str::from_utf8(c).unwrap())
                .collect();
            format!(
                "<rdf:li><xmpGImg:image>{}</xmpGImg:image></rdf:li>",
                lines.join("&#xA;")
            )
        };
        let xmp =
            |inner: String| format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">{inner}</x:xmpmeta>");
        let magic = b"\x06\x06\xED\xF5\xD8\x1D\x46\xE5\xBD\x31\xEF\xE7\xFE\x74\xB7\x1DDOCUMENT";
        let old = xmp(format!("<xmp:Thumbnails>{}</xmp:Thumbnails>", one(99)));
        let new = xmp(format!(
            "<xmp:Thumbnails>{}</xmp:Thumbnails><xmp:PageInfo>{}{}</xmp:PageInfo>",
            one(30),
            one(40),
            one(60)
        ));
        let b = [
            &magic[..],
            &[0; 300],
            old.as_bytes(),
            &[0; 50],
            new.as_bytes(),
        ]
        .concat();
        let s = crate::open(Arc::new(Source::from_vec("a.indd", b))).unwrap();
        assert_eq!((s.info().format, s.page_count()), (Format::Pdf, 2));
        assert_eq!(crate::missing(&*s, false).len(), 1);
    }
}
