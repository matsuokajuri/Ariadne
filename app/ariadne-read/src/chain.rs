//! 图片太多、一次印不出来的文档，分成几份 PDF 印，这里再首尾接起来，看着还是一份。

use std::collections::HashMap;
use std::sync::Arc;

use specular_core::{CancelToken, Raster, Source};
use specular_decode::page_text::{LinkTarget, PageLink, PageText};
use specular_decode::{DecodeError, DecodeRequest, Format, ImageInfo, Rect, Result, Session};

use crate::web::Parts;

/// 打开印好的一份或者几份；`source` 是原来的文件。
pub fn open(source: &Source, made: Parts) -> Result<Arc<dyn Session>> {
    bind(source, made).map(|b| b.0)
}

/// 同上，还有每一份从第几页开始。
pub fn bind(source: &Source, made: Parts) -> Result<(Arc<dyn Session>, Vec<u32>)> {
    let Parts { mut pdfs, links } = made;
    let one = |pdf: Vec<u8>| {
        let name = source.path().with_extension("pdf");
        crate::registry().open_as(Arc::new(Source::from_vec(name, pdf)), Format::Pdf)
    };
    if pdfs.len() == 1 {
        return Ok((one(pdfs.remove(0))?, vec![0]));
    }
    let mut pages = 0;
    let mut parts = Vec::new();
    for pdf in pdfs {
        let first = one(pdf)?;
        parts.push((pages, Arc::clone(&first)));
        pages += first.page_count();
    }
    let mut whole = Whole {
        parts,
        pages,
        links: HashMap::new(),
    };
    for (from, area, to, down) in links {
        if to < pages && whole.part(from) != whole.part(to) {
            whole.links.entry(from).or_default().push(PageLink {
                areas: vec![area],
                to: LinkTarget::Page(to, Some(down)),
            });
        }
    }
    let starts = whole.parts.iter().map(|p| p.0).collect();
    Ok((page(&Arc::new(whole), 0)?, starts))
}

struct Whole {
    /// 从第几页开始，那一份的第一页。
    parts: Vec<(u32, Arc<dyn Session>)>,
    pages: u32,
    /// 每一页上指到别的一份里的链接。
    links: HashMap<u32, Vec<PageLink>>,
}

impl Whole {
    /// 第 `n` 页在第几份里，从 1 数起。
    fn part(&self, n: u32) -> usize {
        self.parts.partition_point(|p| p.0 <= n)
    }
}

fn page(whole: &Arc<Whole>, n: u32) -> Result<Arc<dyn Session>> {
    let k = whole.part(n);
    let part = k.checked_sub(1).map(|k| &whole.parts[k]);
    let (start, first) = part
        .filter(|_| n < whole.pages)
        .ok_or_else(|| DecodeError::Unsupported(format!("no page {n}")))?;
    let inner = match n - start {
        0 => Arc::clone(first),
        n => first.open_page(n)?,
    };
    Ok(Arc::new(Link {
        whole: Arc::clone(whole),
        start: *start,
        inner,
    }))
}

struct Link {
    whole: Arc<Whole>,
    start: u32,
    inner: Arc<dyn Session>,
}

impl Session for Link {
    fn info(&self) -> &ImageInfo {
        self.inner.info()
    }
    fn source(&self) -> &Arc<Source> {
        self.inner.source()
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
        let all = self.whole.parts.iter();
        all.map(|p| p.1.memory_bytes()).sum()
    }
    fn scaled_decode_cheap(&self) -> bool {
        self.inner.scaled_decode_cheap()
    }
    fn page_count(&self) -> u32 {
        self.whole.pages
    }
    fn page_index(&self) -> u32 {
        self.start + self.inner.page_index()
    }
    fn open_page(&self, n: u32) -> Result<Arc<dyn Session>> {
        page(&self.whole, n)
    }
    fn page_text(&self, cancel: &CancelToken) -> Option<Result<Arc<PageText>>> {
        let more = self.whole.links.get(&self.page_index());
        let text = match self.inner.page_text(cancel)? {
            Ok(t) if more.is_some() || self.start > 0 && !t.links.is_empty() => t,
            other => return Some(other),
        };
        let mut text = PageText::clone(&text);
        for l in &mut text.links {
            if let LinkTarget::Page(n, _) = &mut l.to {
                *n += self.start;
            }
        }
        text.links.extend(more.into_iter().flatten().cloned());
        Some(Ok(Arc::new(text)))
    }
    fn page_points(&self) -> Option<(f32, f32)> {
        self.inner.page_points()
    }
}
