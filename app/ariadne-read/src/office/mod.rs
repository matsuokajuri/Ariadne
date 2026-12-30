//! Word、Excel、PowerPoint 文档。
//!
//! Word 和 PowerPoint 换成网页，请 Edge 排版（见 [`crate::web`]）；
//! 表格的格子位置是定死的，自己画，多少行都能马上翻到。

mod art;
mod bend;
mod chart;
pub mod corel;
mod crypt;
pub(crate) mod csv;
mod depth;
mod docx;
pub(crate) mod draw;
pub mod exchange;
mod field;
mod format;
mod formula;
mod geometry;
pub mod glimpse;
mod gnumeric;
pub mod grid;
mod hwp;
pub mod idml;
mod incell;
pub mod iwork;
mod leaves;
mod light;
pub(crate) mod link;
mod looks;
pub mod lotus;
mod math;
mod numbers;
mod odf;
pub mod ofd;
pub mod old;
pub mod onenote;
mod origin;
mod pdf;
mod places;
pub mod plans;
mod pptx;
pub mod project;
pub(crate) mod prose;
pub mod publisher;
pub mod records;
pub mod remarkable;
pub mod review;
mod rules;
pub mod sdocx;
mod shapes;
mod sheaf;
mod smart;
pub mod supernote;
pub mod table;
mod tablestyles;
mod uof;
mod vml;
mod xlsx;
pub(crate) mod xml;
pub mod xournal;

pub(crate) use crypt::unknown as unknown_lock;
pub(crate) use draw::{picture_url, png, web_kind};
pub(crate) use format::{civil, days};
pub(crate) use hwp::forbids_copying as hwp_forbids_copying;
pub(crate) use sheaf::covered;

use std::sync::Arc;

use draw::Kit;
use specular_core::{CancelToken, Raster, Source};
use specular_decode::page_text::PageText;
use specular_decode::remark::Remark;
use specular_decode::{
    ContentsEntry, DecodeError, DecodeRequest, Format, ImageInfo, PageLabel, Rect, Result, Session,
};

/// 目录里的一条，或者一页的名字。
#[derive(Clone, Debug)]
struct Page {
    name: String,
    level: u8,
    /// 演讲者备注。
    notes: String,
    /// 放映时跳过。
    hidden: bool,
}

/// 换好的网页。
struct Made {
    html: String,
    kit: Kit,
    size: (f64, f64),
    /// 每页一个名字（幻灯片）；文字文档分页以后才知道。
    pages: Vec<Page>,
    /// 要由脚本分页的。
    flow: bool,
    /// 一页一页的图，不是拿来放映的。
    drawing: bool,
    /// 按 LibreOffice 的办法算行距，不按 Word 的。
    open: bool,
    review: review::Review,
}

const STYLE: &str = include_str!("page.css");
const SCRIPT: &str = include_str!("page.js");

impl Made {
    fn document(&self) -> String {
        let mut s = String::with_capacity(self.html.len() + (1 << 16));
        s.push_str("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>");
        s.push_str(STYLE);
        s.push_str(&format!(
            "@page{{margin:0;size:{}pt {}pt}}\n",
            draw::r2(self.size.0),
            draw::r2(self.size.1)
        ));
        s.push_str(self.kit.css());
        s.push_str("</style></head><body class=\"");
        s.push_str(match (self.flow, self.open) {
            (true, true) => "flow open",
            (true, false) => "flow",
            (false, true) => "slides open",
            _ => "slides",
        });
        s.push_str("\">");
        s.push_str(&self.html);
        let pictures = &self.kit.pics.list;
        s.reserve(pictures.iter().map(|p| p.0.len() + 32).sum());
        draw::Pictures::write(pictures.iter().map(|p| p.0.as_str()), &mut s);
        s.push_str("<script>const H={");
        for (i, k) in self.kit.tall.iter().filter(|_| !self.open) {
            s.push_str(&format!("y{i}:{k:.3},"));
        }
        s.push_str("},LOST=");
        s.push_str(&serde_json::Value::from(t!("图片未显示")).to_string());
        s.push_str(";\n");
        s.push_str(SCRIPT);
        s.push_str("</script></body></html>");
        s
    }
}

fn broken() -> DecodeError {
    DecodeError::Malformed("not an Office document".into())
}

/// 老格式的工作簿，或者扩展名写错了的。
fn workbook(source: &Source) -> Result<grid::Book> {
    let pkg = if specular_cfb::sniff(source.bytes()) {
        old::convert(source.bytes())?
    } else if old::flat(source.bytes()).is_some() {
        old::unfold(source.bytes())?
    } else if odf::sniff(source.bytes()) {
        odf::convert(source.bytes())?
    } else if gnumeric::sniff(source.bytes()) {
        gnumeric::convert(source.bytes())?
    } else if origin::sniff(source.bytes()) {
        origin::convert(source.bytes())?
    } else if uof::sniff(source.bytes()) {
        uof::convert(source.bytes())?
    } else if iwork::sniff(source.bytes()) {
        iwork::convert(source.bytes())?
    } else {
        let mut pkg = package(source)?;
        let main = pkg.rels("").of("officeDocument").map(str::to_owned);
        if let Some(main) = main.filter(|m| m.ends_with(".bin")) {
            old::xlsb::convert(&mut pkg, &main).ok_or_else(broken)?;
        }
        pkg
    };
    xlsx::read(pkg).ok_or_else(broken)
}

/// 叫作 .xls 的网页，或者 Excel 自己存的网页。不适合当表格看的返回 `None`，照网页排。
pub fn open_web(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    use old::webbook::{Answer, convert, site};
    let text = match convert(&site(source.bytes(), source.path())) {
        Answer::Book(t) => t,
        Answer::Page => return None,
        Answer::Hollow(name) => {
            return Some(Err(crate::told(tf!(
                "缺少存放表格内容的 {name}，请将同名文件夹与此文件放在同一位置",
                name
            ))));
        }
    };
    let book = old::bookxml::convert(&text).and_then(xlsx::read)?;
    let pages = Arc::new(book.into_pages());
    Some(crate::page::session(
        pages,
        Arc::clone(source),
        Format::MsOffice,
    ))
}

fn package(source: &Source) -> Result<xml::Package> {
    xml::Package::open(source.bytes().to_vec()).ok_or_else(broken)
}

fn make(source: &Arc<Source>) -> Result<Made> {
    if prose::knows(source) {
        return docx::convert(prose::convert(source)?).ok_or_else(broken);
    }
    if hwp::sniff(source.bytes()) {
        return docx::convert(hwp::convert(source.bytes())?).ok_or_else(broken);
    }
    if specular_cfb::sniff(source.bytes()) || old::sniff(source.bytes()) {
        let pkg = old::convert(source.bytes())?;
        return if pkg.has("ppt/presentation.xml") {
            pptx::convert(pkg)
        } else {
            docx::convert(pkg)
        }
        .ok_or_else(broken);
    }
    let pkg = if odf::sniff(source.bytes()) {
        odf::convert(source.bytes())?
    } else if uof::sniff(source.bytes()) {
        uof::convert(source.bytes())?
    } else if iwork::sniff(source.bytes()) {
        iwork::convert(source.bytes())?
    } else if is_flat(source.bytes()) {
        old::unfold(source.bytes())?
    } else {
        package(source)?
    };
    if pkg.names().any(|n| n.starts_with("ppt/")) {
        pptx::convert(pkg)
    } else {
        docx::convert(pkg)
    }
    .ok_or_else(broken)
}

/// 里面是电子表格还是别的，看内容，不信扩展名；看不出来的返回 `None`。
fn holds_sheet(source: &Source) -> Option<bool> {
    let b = source.bytes();
    if hwp::sniff(b) || prose::sniff(b) {
        return Some(false);
    }
    if specular_cfb::sniff(b) {
        let file = specular_cfb::Cfb::open(b).ok()?;
        return old::kind(&file).map(|k| k == old::Kind::Excel);
    }
    if let Some(k) = old::flat(b) {
        return Some(match k {
            old::Flat::Book => true,
            old::Flat::Doc => false,
            old::Flat::Pack => old::unfold(b).ok()?.names().any(|n| n.starts_with("xl/")),
        });
    }
    if odf::sniff(b) {
        return Some(odf::is_sheet(b));
    }
    if gnumeric::sniff(b) || origin::sniff(b) {
        return Some(true);
    }
    if uof::sniff(b) {
        return Some(uof::is_sheet(b));
    }
    if let Some(k) = iwork::is_sheet(b) {
        return Some(k);
    }
    if !b.starts_with(b"PK") {
        return None;
    }
    let pkg = xml::Package::open(b.to_vec())?;
    let has = |dir: &str| pkg.names().any(|n| n.starts_with(dir));
    if has("xl/") {
        Some(true)
    } else {
        (has("word/") || has("ppt/")).then_some(false)
    }
}

/// 是不是 Office 自己的格式；有些软件把网页、文本也叫作 .xls、.doc。
pub fn is_genuine(b: &[u8]) -> bool {
    prose::sniff(b)
        || specular_cfb::sniff(b)
        || b.starts_with(b"PK")
        || old::sniff(b)
        || odf::sniff(b)
        || is_flat(b)
        || gnumeric::sniff(b)
        || origin::sniff(b)
        || uof::sniff(b)
}

/// 整份写在一个 XML 里的 Office 文档。
pub fn is_flat(b: &[u8]) -> bool {
    old::flat(b).is_some()
}

/// 开放文档（LibreOffice 的格式）。
pub fn is_open(b: &[u8]) -> bool {
    odf::sniff(b)
}

pub fn is_office(ext: &str) -> bool {
    is_sheet(ext)
        || matches!(
            ext,
            "pptx"
                | "pptm"
                | "potx"
                | "potm"
                | "ppsx"
                | "ppsm"
                | "docx"
                | "docm"
                | "dotx"
                | "dotm"
                | "doc"
                | "dot"
                | "wps"
                | "wpt"
                | "ppt"
                | "pot"
                | "pps"
                | "dps"
                | "dpt"
                | "rtf"
                | "odt"
                | "ott"
                | "oth"
                | "fodt"
                | "odm"
                | "odp"
                | "otp"
                | "fodp"
                | "odg"
                | "otg"
                | "fodg"
                | "sxw"
                | "stw"
                | "sxg"
                | "sxi"
                | "sti"
                | "sxd"
                | "std"
                | "sxm"
                | "odf"
                | "hwp"
                | "hwpx"
                | "hwt"
                | "hwtx"
                | "wri"
                | "wpd"
                | "wp"
                | "wp4"
                | "wp5"
                | "wp6"
                | "wp7"
                | "wpw"
                | "abw"
                | "zabw"
                | "awt"
                | "uof"
                | "uot"
                | "uop"
        )
}

/// 电子表格，自己画。
pub fn is_sheet(ext: &str) -> bool {
    matches!(
        ext,
        "xlsx"
            | "xlsm"
            | "xltx"
            | "xltm"
            | "xlam"
            | "xls"
            | "xlsb"
            | "uos"
            | "xlt"
            | "xla"
            | "et"
            | "ett"
            | "ods"
            | "sxc"
            | "stc"
            | "ots"
            | "fods"
            | "gnumeric"
            | "opj"
            | "opju"
            | "xlr"
    )
}

/// 现在是第几天零几点，按 Excel 的数法，本地时间。
pub(super) fn local_now() -> f64 {
    #[cfg(windows)]
    {
        // SAFETY: 没有参数，只返回一个结构，任何时候都能调用。
        #[allow(unsafe_code)]
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let day = format::days(t.wYear.into(), t.wMonth.into(), t.wDay.into()) + 25569;
        let s = f64::from(t.wHour) * 3600.0 + f64::from(t.wMinute) * 60.0 + f64::from(t.wSecond);
        day as f64 + s / 86400.0
    }
    #[cfg(not(windows))]
    {
        let s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64());
        s / 86400.0 + 25569.0
    }
}

/// 老格式换成的零件，调试时看。
pub fn parts(source: &Arc<Source>) -> Result<Vec<(String, Vec<u8>)>> {
    let p = if prose::knows(source) {
        prose::convert(source)?
    } else if hwp::sniff(source.bytes()) {
        hwp::convert(source.bytes())?
    } else if odf::sniff(source.bytes()) {
        odf::convert(source.bytes())?
    } else if uof::sniff(source.bytes()) {
        uof::convert(source.bytes())?
    } else if iwork::sniff(source.bytes()) {
        iwork::convert(source.bytes())?
    } else if origin::sniff(source.bytes()) {
        origin::convert(source.bytes())?
    } else if old::flat(source.bytes()).is_some() {
        old::unfold(source.bytes())?
    } else {
        old::convert(source.bytes())?
    };
    Ok(p.names()
        .filter_map(|n| Some((n.to_owned(), p.read(n)?)))
        .collect())
}

/// 换成的网页，调试时看。
pub fn html(source: &Arc<Source>) -> Result<String> {
    make(source).map(|m| m.document())
}

pub fn open(source: &Arc<Source>, ext: &str) -> Result<Arc<dyn Session>> {
    let plain = crypt::unlock(source.bytes())?;
    let plain = plain.map(|b| Arc::new(Source::from_vec(source.path(), b)));
    let source = plain.as_ref().unwrap_or(source);
    if holds_sheet(source).unwrap_or(is_sheet(ext)) {
        let b = source.bytes();
        let format = if specular_cfb::sniff(b) {
            Format::MsOffice
        } else if odf::sniff(b) || uof::sniff(b) {
            Format::OpenDocument
        } else if iwork::sniff(b) {
            Format::Iwork
        } else if is_flat(b) {
            Format::MsOffice
        } else {
            Format::Ooxml
        };
        return crate::page::session(
            Arc::new(workbook(source)?.into_pages()),
            Arc::clone(source),
            format,
        );
    }
    // 边写网页边启动浏览器。
    let setter = crate::web::typesetter();
    let tagged = crate::web::tagged();
    let made = make(source)?;
    let (pdf, seen) = setter
        .ok_or_else(|| crate::told(t!("排版需要 Microsoft Edge，但未在此计算机上找到")))?
        .typeset_all(&made.document(), tagged)?;
    crate::web::printed(source, tagged);
    let inner = crate::chain::open(source, pdf)?;
    let (mut names, mut contents) = (Vec::new(), Vec::new());
    if made.flow {
        for m in seen["marks"].as_array().into_iter().flatten() {
            contents.push(ContentsEntry {
                title: m[0].as_str().unwrap_or("").into(),
                depth: m[1].as_u64().unwrap_or(0) as _,
                page: m[2].as_u64().map(|p| p as u32),
            });
        }
    } else {
        (names, contents) = titles(&made.pages);
    }
    let book = Arc::new(Book {
        slides: !made.flow && !made.drawing,
        notes: made.pages.iter().map(|p| p.notes.clone()).collect(),
        hidden: skipped(&made.pages),
        names,
        contents: (contents.len() > 1).then(|| contents.into()),
        markup: made.review.changed.then_some(made.review.markup),
        remarks: made.review.done(&seen["remarks"]).into(),
        torn: made.kit.torn(seen["lost"].as_u64().unwrap_or(0) as usize),
    });
    Ok(Arc::new(Leaf {
        inner,
        source: Arc::clone(source),
        book,
    }))
}

/// 每页的名字，和用它们做的目录。
fn titles(pages: &[Page]) -> (Vec<Arc<str>>, Vec<ContentsEntry>) {
    let names = pages.iter().map(|p| p.name.as_str().into()).collect();
    let contents = (0..)
        .zip(pages)
        .filter(|(_, p)| !p.name.is_empty())
        .map(|(i, p)| ContentsEntry {
            title: p.name.as_str().into(),
            depth: p.level.into(),
            page: Some(i),
        })
        .collect();
    (names, contents)
}

/// 放映时跳过的几页。
fn skipped(pages: &[Page]) -> Vec<u32> {
    (0..)
        .zip(pages)
        .filter(|(_, p)| p.hidden)
        .map(|(n, _)| n)
        .collect()
}

struct Book {
    slides: bool,
    notes: Vec<String>,
    /// 设成隐藏的幻灯片。
    hidden: Vec<u32>,
    names: Vec<Arc<str>>,
    contents: Option<Arc<[ContentsEntry]>>,
    /// 有没定下来的改动的，现在是不是标出来了。
    markup: Option<bool>,
    remarks: Arc<[Remark]>,
    torn: Vec<String>,
}

/// 印好的一页，加上原来文档里的目录和页名。
struct Leaf {
    inner: Arc<dyn Session>,
    source: Arc<Source>,
    book: Arc<Book>,
}

impl Leaf {
    /// 现成的 PDF，配上另外读出来的页名和讲稿。
    fn bound(
        inner: Arc<dyn Session>,
        source: &Arc<Source>,
        pages: &[Page],
        slides: bool,
    ) -> Arc<dyn Session> {
        let (names, contents) = titles(pages);
        Arc::new(Leaf {
            inner,
            source: Arc::clone(source),
            book: Arc::new(Book {
                slides,
                notes: pages.iter().map(|p| p.notes.clone()).collect(),
                hidden: skipped(pages),
                names,
                contents: (contents.len() > 1).then(|| contents.into()),
                markup: None,
                remarks: Arc::new([]),
                torn: Vec::new(),
            }),
        })
    }
}

impl Session for Leaf {
    fn info(&self) -> &ImageInfo {
        self.inner.info()
    }
    fn source(&self) -> &Arc<Source> {
        &self.source
    }
    fn decode_preview(&self) -> Option<Result<Raster>> {
        self.inner.decode_preview()
    }
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        self.inner.decode(req, cancel)
    }
    fn decode_zoomed(
        &self,
        zoom: f64,
        region: Rect,
        cancel: &CancelToken,
    ) -> Option<Result<Raster>> {
        self.inner.decode_zoomed(zoom, region, cancel)
    }
    fn decode_memory(&self, req: &DecodeRequest) -> u64 {
        self.inner.decode_memory(req)
    }
    fn memory_bytes(&self) -> usize {
        self.inner.memory_bytes()
    }
    fn scaled_decode_cheap(&self) -> bool {
        self.inner.scaled_decode_cheap()
    }
    fn page_count(&self) -> u32 {
        self.inner.page_count()
    }
    fn page_index(&self) -> u32 {
        self.inner.page_index()
    }
    fn page_label(&self) -> Option<PageLabel> {
        let name = self.book.names.get(self.inner.page_index() as usize)?;
        (!name.is_empty()).then(|| PageLabel::Sheet {
            name: Arc::clone(name),
            model: false,
        })
    }
    fn open_page(&self, page: u32) -> Result<Arc<dyn Session>> {
        Ok(Arc::new(Leaf {
            inner: self.inner.open_page(page)?,
            source: Arc::clone(&self.source),
            book: Arc::clone(&self.book),
        }))
    }
    fn contents(&self) -> Option<Arc<[ContentsEntry]>> {
        self.book.contents.clone()
    }
    fn page_text(&self, cancel: &CancelToken) -> Option<Result<Arc<PageText>>> {
        self.inner.page_text(cancel)
    }
    fn remarks(&self, _: &CancelToken) -> Arc<[Remark]> {
        Arc::clone(&self.book.remarks)
    }
    fn page_points(&self) -> Option<(f32, f32)> {
        self.inner.page_points()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

fn leaf(s: &dyn Session) -> Option<&Leaf> {
    s.as_any()?.downcast_ref()
}

/// 坏了、没读全的地方。
pub fn torn(s: &dyn Session) -> Vec<String> {
    leaf(s).map_or_else(Vec::new, |l| l.book.torn.clone())
}

/// 是演示文稿，不是一般的文档。
pub fn is_slides(s: &dyn Session) -> bool {
    leaf(s).is_some_and(|l| l.book.slides)
}

/// 文档里有没定下来的改动时，现在是不是标出来了。
pub fn shows_changes(s: &dyn Session) -> Option<bool> {
    leaf(s)?.book.markup
}

/// 批注、改动只在 [`Session::remarks`] 里说，页面上没有画（PDF 自己画着）。
pub fn bare(s: &dyn Session) -> bool {
    leaf(s).is_some()
}

/// 放映时跳过的幻灯片，第几张（从 0 数）。
pub fn hidden(s: &dyn Session) -> &[u32] {
    leaf(s).map_or(&[], |l| &l.book.hidden)
}

pub fn has_notes(s: &dyn Session) -> bool {
    leaf(s).is_some_and(|l| l.book.notes.iter().any(|n| !n.trim().is_empty()))
}

pub fn notes(s: &dyn Session) -> Option<&str> {
    let l = leaf(s)?;
    let n = l.book.notes.get(l.inner.page_index() as usize)?;
    (!n.is_empty()).then_some(n.as_str())
}
