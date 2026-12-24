//! How a document's pages are bound: what they are numbered, which way the book opens, and
//! whether its first page stands alone.

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Name, Object, String as PdfString};

/// How the pages of a document belong together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Binding {
    /// The next page lies to the left (Japanese and Arabic books).
    pub right_to_left: bool,
    /// Whether the first page stands alone when two are shown side by side, if the document
    /// says how it wants to be shown.
    pub cover: Option<bool>,
    /// The number printed on each page; empty when the pages just count from 1.
    pub labels: Vec<String>,
}

/// Ranges of page labels read of one document.
const MAX_RANGES: usize = 100_000;

pub(crate) fn read(pdf: &Pdf) -> Binding {
    let xref = pdf.xref();
    let Some(root) = xref.get::<Dict<'_>>(xref.root_id()) else {
        return Binding::default();
    };
    let is = |n: Option<Name<'_>>, what: &[&[u8]]| n.is_some_and(|n| what.contains(&n.as_ref()));
    let view = root.get::<Dict<'_>>(b"ViewerPreferences");
    let direction = view.and_then(|v| v.get::<Name<'_>>(b"Direction"));
    let layout = || root.get::<Name<'_>>(b"PageLayout");
    let cover = if is(layout(), &[b"TwoPageRight", b"TwoColumnRight"]) {
        Some(true)
    } else if is(layout(), &[b"TwoPageLeft", b"TwoColumnLeft"]) {
        Some(false)
    } else {
        None
    };
    Binding {
        right_to_left: is(direction, &[b"R2L"]),
        cover,
        labels: labels(&root, pdf.pages().len()),
    }
}

fn labels(root: &Dict<'_>, pages: usize) -> Vec<String> {
    // The number tree: from which page on, how.
    let mut ranges: Vec<(usize, Dict<'_>)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut todo: Vec<Dict<'_>> = root.get(b"PageLabels").into_iter().collect();
    while let Some(node) = todo.pop() {
        if ranges.len() > MAX_RANGES || node.obj_id().is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        if let Some(list) = node.get::<Array<'_>>(b"Nums") {
            let mut it = list.iter::<Object<'_>>();
            while let (Some(from), Some(how)) = (it.next(), it.next()) {
                let from = match from {
                    Object::Number(n) => usize::try_from(n.as_i64()).ok(),
                    _ => None,
                };
                if let (Some(from), Object::Dict(how)) = (from, how) {
                    ranges.push((from, how));
                }
            }
        }
        if let Some(kids) = node.get::<Array<'_>>(b"Kids") {
            todo.extend(kids.filter_iter::<Dict<'_>>().take(MAX_RANGES));
        }
    }
    ranges.sort_by_key(|r| r.0);
    if ranges.is_empty() {
        return Vec::new();
    }
    // Pages before the first range just count.
    let mut out: Vec<String> = (1..=ranges[0].0.min(pages))
        .map(|n| n.to_string())
        .collect();
    for (i, (from, how)) in ranges.iter().enumerate() {
        let to = ranges.get(i + 1).map_or(pages, |r| r.0).min(pages);
        let prefix = how.get::<PdfString<'_>>(b"P");
        let prefix = prefix.map(|p| crate::text::characters(p.as_bytes()));
        let prefix = prefix.unwrap_or_default();
        let style = how.get::<Name<'_>>(b"S");
        let first = how.get::<u32>(b"St").unwrap_or(1).max(1);
        for n in *from..to {
            let n = first.saturating_add(u32::try_from(n - from).unwrap_or(u32::MAX));
            let n = match style.as_ref().map(AsRef::as_ref) {
                Some(b"D") => n.to_string(),
                Some(b"R") => roman(n).to_uppercase(),
                Some(b"r") => roman(n),
                Some(b"A") => letters(n).to_uppercase(),
                Some(b"a") => letters(n),
                _ => String::new(),
            };
            out.push(format!("{prefix}{n}").trim().to_owned());
        }
    }
    let plain = |(i, l): (usize, &String)| *l == (i + 1).to_string();
    if out.iter().enumerate().all(plain) || out.iter().all(String::is_empty) {
        return Vec::new();
    }
    out
}

fn roman(mut n: u32) -> String {
    const SIGNS: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    if n > 9999 {
        return n.to_string();
    }
    let mut out = String::new();
    for (v, s) in SIGNS {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

/// a to z, then aa to zz, then aaa…
fn letters(n: u32) -> String {
    let (k, times) = ((n - 1) % 26, (n - 1) / 26 + 1);
    let c = char::from(b'a' + k as u8);
    std::iter::repeat_n(c, times.min(40) as usize).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::fixture::{Page, build};

    fn of(pages: usize, catalog: &str) -> Binding {
        let page = || Page {
            width: 100.0,
            height: 100.0,
            content: "",
        };
        let pages: Vec<_> = (0..pages).map(|_| page()).collect();
        let doc = crate::Document::open(Arc::new(build(&pages, catalog, None, "", &[]))).unwrap();
        doc.binding()
    }

    #[test]
    fn pages_are_called_what_is_printed_on_them() {
        let b = of(
            9,
            "/PageLabels << /Nums [0 << /P (Cover) >> 1 << /S /r /St 3 >> 4 << /S /D >> \
             7 << /S /A /St 26 /P (App. ) >>] >>",
        );
        let want = [
            "Cover", "iii", "iv", "v", "1", "2", "3", "App. Z", "App. AA",
        ];
        assert_eq!(b.labels, want);
        assert_eq!((b.right_to_left, b.cover), (false, None));
    }

    #[test]
    fn plain_counting_is_no_label() {
        assert!(of(3, "").labels.is_empty());
        assert!(
            of(3, "/PageLabels << /Nums [0 << /S /D >>] >>")
                .labels
                .is_empty()
        );
        assert!(of(3, "/PageLabels << /Nums [0 << >>] >>").labels.is_empty());
        // A tree that leads back to itself.
        assert!(of(3, "/PageLabels 1 0 R").labels.is_empty());
        assert_eq!(
            of(3, "/PageLabels << /Nums [1 << /S /D >>] >>").labels,
            ["1", "1", "2"]
        );
    }

    #[test]
    fn books_that_open_from_the_right() {
        let b = of(
            2,
            "/ViewerPreferences << /Direction /R2L >> /PageLayout /TwoPageRight",
        );
        assert_eq!((b.right_to_left, b.cover), (true, Some(true)));
        assert_eq!(of(2, "/PageLayout /TwoColumnLeft").cover, Some(false));
        assert_eq!(of(2, "/PageLayout /OneColumn").cover, None);
    }

    #[test]
    fn numerals() {
        let r: Vec<_> = [4, 9, 14, 40, 90, 1999].map(roman).into();
        assert_eq!(r, ["iv", "ix", "xiv", "xl", "xc", "mcmxcix"]);
        assert_eq!([letters(1), letters(26), letters(28)], ["a", "z", "bb"]);
    }
}
