//! 自己写好的网页在后台的 Edge 里排好，印成一份 PDF。

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use specular_core::Source;
use specular_decode::{ContentsEntry, Format, Result, Session};

use crate::web::{self, Batch, Paper};

/// 一个要印的网页，和它用到的东西。
#[derive(Default)]
pub struct Page {
    pub html: String,
    /// 目录里叫什么、第几层；空的不进目录。
    pub titles: Vec<(String, u32)>,
    pub files: Vec<Vec<u8>>,
    /// `html` 只是 `body` 里的内容，不带样式和文件，有且只有一个 `h1`：可以和前后几个一起印。
    ///
    /// 每一份 PDF 都要把用到的字体裁一遍嵌进去，汉字的要一百多毫秒；几页合成一份，就只裁一次。
    pub leaf: bool,
}

/// 合成一份的，最多几页。
const SHEAF: usize = 16;

type Titles = Vec<(String, u32)>;

/// 一份 PDF。
struct Doc<'a> {
    html: Cow<'a, str>,
    files: &'a [Vec<u8>],
    /// 每一页的标题；不是合成的只有一页的。
    titles: Vec<&'a Titles>,
    how: How<'a>,
}

/// 纸多大。
enum How<'a> {
    /// 照内容多宽多高。
    Fit,
    /// 网页自己定的：怎么印，是 `Page.printToPDF` 的参数。
    Own(&'a Value),
    /// 几页合成的一份，每页照自己的内容。
    Leaves,
}

type Picture = Arc<Vec<u8>>;

struct Job<'a> {
    docs: Vec<Doc<'a>>,
    /// 要过、没给成的图片。
    lost: Mutex<HashSet<String>>,
    /// 换过格式的图片。
    made: Mutex<HashMap<(usize, usize), Option<Picture>>>,
}

/// 网页排多宽（CSS 像素）；信里的内容更宽时照它的，但有个头。
const WIDTH: f64 = 820.0;
const WIDEST: f64 = 2600.0;
const TALL: f64 = 1.414;
/// 四边留多宽的白，英寸。
const EDGE: f64 = 0.35;

/// 在这个宽度下，内容实际占到多宽、多高，有没有底色。
const LOOK: &str = include_str!("look.js");
const LEAVES: &str = include_str!("leaves.js");

impl Batch for Job<'_> {
    fn address(&self, i: usize, _: bool) -> String {
        format!("{}{i}/", crate::site::HOME)
    }

    fn serve(&self, address: &str, picture: bool) -> Option<(Vec<u8>, String)> {
        let find = || {
            let own = address.strip_prefix(crate::site::HOME)?;
            let (i, file) = own.split_once('/')?;
            let i: usize = i.parse().ok()?;
            let page = self.docs.get(i)?;
            if file.is_empty() {
                let html = page.html.as_bytes().to_vec();
                return Some((html, "text/html; charset=utf-8".to_owned()));
            }
            let n: usize = file.strip_prefix('p')?.parse().ok()?;
            let b = page.files.get(n)?;
            if let Some(kind) = crate::office::web_kind(b) {
                return Some((b.clone(), kind.to_owned()));
            }
            // 浏览器不认识的，换成 PNG。
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            let png = made.entry((i, n)).or_insert_with(|| {
                let p = crate::pixels::decode_rgba("picture", b)?;
                crate::office::png(&p).map(Arc::new)
            });
            png.as_ref().map(|b| (b.to_vec(), "image/png".to_owned()))
        };
        let found = find().filter(|f| f.0.len() <= web::MOST);
        if picture && found.is_none() {
            let mut lost = self.lost.lock().unwrap_or_else(PoisonError::into_inner);
            lost.insert(address.to_owned());
        }
        found
    }

    fn look(&self, i: usize) -> String {
        match self.docs[i].how {
            How::Leaves => format!("{LEAVES}({WIDTH}, {WIDEST}, {TALL}, {})", EDGE * 96.0),
            _ => LOOK.to_owned(),
        }
    }

    fn paper(&self, i: usize, seen: &Value) -> Paper {
        match &self.docs[i].how {
            How::Fit => {}
            How::Own(how) => return Paper::Print((*how).clone()),
            How::Leaves => {
                // 书签要连着给朗读用的标记一起才有。
                return Paper::Print(json!({
                    "printBackground": true,
                    "preferCSSPageSize": true,
                    "generateTaggedPDF": true,
                    "generateDocumentOutline": true,
                }));
            }
        }
        let n = |i: usize| seen[i].as_f64();
        let wide = n(0).unwrap_or(WIDTH).ceil().clamp(WIDTH, WIDEST);
        // 有底色的铺满，免得露出白条。
        let edge = if n(2) == Some(1.0) { 0.0 } else { EDGE };
        // 短的信，纸也短一些。
        let long = n(1).unwrap_or(f64::MAX) + edge * 2.0 * 96.0 + 24.0;
        let wide = wide + edge * 2.0 * 96.0;
        let tall = long.clamp(wide * 0.5, wide * TALL);
        Paper::Print(json!({
            "printBackground": true,
            "paperWidth": wide / 96.0,
            "paperHeight": tall / 96.0,
            "marginTop": edge, "marginBottom": edge, "marginLeft": edge, "marginRight": edge,
            "generateTaggedPDF": web::tagged(),
        }))
    }
}

pub fn print(source: &Arc<Source>, pages: &[Page], told: Vec<String>) -> Result<Arc<dyn Session>> {
    print_with(source, "body{margin:0}", pages, told)
}

/// 同上；`style` 是可以合着印的那些用的样式。
pub fn print_with(
    source: &Arc<Source>,
    style: &str,
    pages: &[Page],
    told: Vec<String>,
) -> Result<Arc<dyn Session>> {
    run(source, sheaves(style, pages), told)
}

/// 同上；`how` 是 `Page.printToPDF` 的参数，照它印，目录用印出来的标题。
pub fn print_on(
    source: &Arc<Source>,
    pages: &[Page],
    told: Vec<String>,
    how: &Value,
) -> Result<Arc<dyn Session>> {
    let docs = pages.iter().map(|p| single(p, How::Own(how))).collect();
    run(source, docs, told)
}

fn single<'a>(p: &'a Page, how: How<'a>) -> Doc<'a> {
    Doc {
        html: Cow::Borrowed(&p.html),
        files: &p.files,
        titles: vec![&p.titles],
        how,
    }
}

/// 连着的几页能合的合成一份。
fn sheaves<'a>(style: &str, pages: &'a [Page]) -> Vec<Doc<'a>> {
    let mut docs = Vec::new();
    for run in pages.chunk_by(|a, b| a.leaf && b.leaf) {
        if !run[0].leaf {
            docs.push(single(&run[0], How::Fit));
            continue;
        }
        for some in run.chunks(SHEAF) {
            let mut html =
                format!("<!DOCTYPE html><html><head><style>{style}</style></head><body>");
            match some {
                [one] => html.push_str(&one.html),
                _ => (some.iter()).for_each(|p| html.extend(["<div>", &p.html, "</div>"])),
            }
            html.push_str("</body></html>");
            docs.push(Doc {
                html: Cow::Owned(html),
                files: &[],
                titles: some.iter().map(|p| &p.titles).collect(),
                how: match some.len() {
                    1 => How::Fit,
                    _ => How::Leaves,
                },
            });
        }
    }
    docs
}

/// 一份的目录，页码从这一份的头一页数起。
fn listed(source: &Source, doc: &Doc<'_>, pdf: &[u8]) -> Vec<ContentsEntry> {
    let entry = |(title, depth): &(String, u32), page| ContentsEntry {
        title: title.as_str().into(),
        depth: *depth,
        page,
    };
    let first = || doc.titles.iter().flat_map(|t| t.iter());
    if matches!(doc.how, How::Fit) {
        return first().map(|t| entry(t, Some(0))).collect();
    }
    // 在印出来的书签里。
    let own = Source::from_vec(source.path().with_extension("pdf"), pdf.to_vec());
    let own = crate::registry().open_as(Arc::new(own), Format::Pdf).ok();
    let marks = own.and_then(|s| s.contents());
    let marks = marks.as_deref().unwrap_or_default();
    if matches!(doc.how, How::Own(_)) {
        return first()
            .map(|t| entry(t, Some(0)))
            .chain(marks.iter().cloned())
            .collect();
    }
    // 小标题不算。对不上的（Edge 太旧，没有书签），不说在哪一页。
    let tops: Vec<_> = marks.iter().filter(|e| e.depth == 0).collect();
    let good = tops.len() == doc.titles.len();
    let page = |i: usize| if good { tops[i].page } else { None };
    (doc.titles.iter().enumerate())
        .flat_map(|(i, t)| t.iter().map(move |t| (i, t)))
        .map(|(i, t)| entry(t, page(i)))
        .collect()
}

fn run(
    source: &Arc<Source>,
    docs: Vec<Doc<'_>>,
    mut told: Vec<String>,
) -> Result<Arc<dyn Session>> {
    let setter = web::typesetter();
    let setter =
        setter.ok_or_else(|| crate::told(t!("排版需要 Microsoft Edge，但未在此计算机上找到")))?;
    let job = Job {
        docs,
        lost: Mutex::default(),
        made: Mutex::default(),
    };
    let pdfs = setter.print_all(job.docs.len(), &job)?;
    // 一份也不会是空白的；真有，它的目录也不要。
    let lists: Vec<_> = (job.docs.iter().zip(&pdfs))
        .filter_map(|(d, pdf)| Some(listed(source, d, pdf.as_ref()?)))
        .collect();
    let parts = web::Parts {
        pdfs: pdfs.into_iter().flatten().collect(),
        links: Vec::new(),
    };
    let (inner, starts) = crate::chain::bind(source, parts)?;
    let plain = job.docs.iter().any(|d| matches!(d.how, How::Fit));
    web::printed(source, web::tagged() || !plain);
    let contents = lists.into_iter().zip(starts).flat_map(|(all, from)| {
        all.into_iter().map(move |e| ContentsEntry {
            page: e.page.map(|p| p + from),
            ..e
        })
    });
    let contents = contents.collect();
    let lost = job
        .lost
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    if !lost.is_empty() {
        told.push(tf!(
            "{n} 个图片或样式文件未加载（文件不存在，或需要连接网络）",
            n = lost.len()
        ));
    }
    Ok(crate::office::covered(source, inner, contents, told))
}
