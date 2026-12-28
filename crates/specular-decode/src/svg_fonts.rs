//! `@font-face` rules of an SVG's style sheets: fonts given as `data:` URLs or as files in the
//! SVG's own folder (TTF, OTF, WOFF, WOFF2, read by `specular-font`), loaded into a copy of
//! the font database and chosen by their `font-family` name before usvg's own selection
//! (which ignores `@font-face`). Other sources (remote URLs, other folders) are left alone.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use resvg::usvg;
use resvg::usvg::fontdb;
use skrifa::raw::TableProvider;

/// At most this many faces, and this many bytes of font data, per document.
const MAX_FACES: usize = 32;
const MAX_BYTES: usize = 64 << 20;

/// A usable `@font-face` rule.
pub(crate) struct Face {
    family: String,
    /// The weights it is for, from lightest to heaviest.
    weight: (u16, u16),
    italic: bool,
    data: Vec<u8>,
}

/// The usable `@font-face` rules of a document.
pub(crate) fn faces(xml: &[u8], dir: Option<&Path>) -> Vec<Face> {
    let mut out = Vec::new();
    let mut total = 0usize;
    for at in memchr::memmem::find_iter(xml, b"@font-face") {
        if out.len() >= MAX_FACES {
            break;
        }
        let rest = &xml[at..];
        let (Some(open), Some(close)) = (memchr::memchr(b'{', rest), memchr::memchr(b'}', rest))
        else {
            continue;
        };
        if close < open {
            continue;
        }
        let block = String::from_utf8_lossy(&rest[open + 1..close]);
        let Some(family) = property(&block, "font-family") else {
            continue;
        };
        let family = family.trim().trim_matches(['"', '\'']).trim().to_owned();
        let Some(src) = property(&block, "src") else {
            continue;
        };
        for url in urls(&src) {
            if let Some(bytes) = fetch(&url, dir, MAX_BYTES - total)
                && let Some(sfnt) = sfnt(&bytes)
            {
                total += sfnt.len();
                out.push(Face {
                    family: family.clone(),
                    weight: weights(property(&block, "font-weight").as_deref()),
                    italic: property(&block, "font-style").is_some_and(|s| {
                        let s = s.to_ascii_lowercase();
                        s.starts_with("italic") || s.starts_with("oblique")
                    }),
                    data: sfnt,
                });
                break;
            }
        }
    }
    out
}

/// The weights that a `font-weight` in `@font-face` covers.
fn weights(v: Option<&str>) -> (u16, u16) {
    let mut all = v.unwrap_or("").split_whitespace().filter_map(|w| match w {
        "bold" => Some(700),
        "normal" => Some(400),
        w => w.parse().ok(),
    });
    let low = all.next().unwrap_or(400);
    (low, all.next().unwrap_or(low).max(low))
}

/// The value of `name: value;` in a declaration block (the last one wins, as in CSS).
fn property(block: &str, name: &str) -> Option<String> {
    let mut found = None;
    for decl in split_decls(block) {
        if let Some((k, v)) = decl.split_once(':')
            && k.trim().eq_ignore_ascii_case(name)
        {
            found = Some(v.trim().to_owned());
        }
    }
    found
}

/// Declarations split at `;` outside quotes and parentheses (data URLs hold `;`).
fn split_decls(block: &str) -> Vec<&str> {
    let (mut out, mut start, mut depth, mut quote) = (Vec::new(), 0, 0i32, None);
    for (i, c) in block.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, ';') if depth <= 0 => {
                out.push(&block[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&block[start..]);
    out
}

/// The `url(...)` arguments of a `src` value, in order.
fn urls(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(i) = rest.find("url(") {
        let s = &rest[i + 4..];
        let Some(end) = s.find(')') else { break };
        out.push(s[..end].trim().trim_matches(['"', '\'']).to_owned());
        rest = &s[end + 1..];
    }
    out
}

fn fetch(url: &str, dir: Option<&Path>, budget: usize) -> Option<Vec<u8>> {
    if let Some(data) = url.strip_prefix("data:") {
        let (head, body) = data.split_once(',')?;
        if !head.ends_with(";base64") {
            return None;
        }
        let v = base64(body)?;
        return (v.len() <= budget).then_some(v);
    }
    // A file next to the SVG: a bare name, no scheme, no other folder.
    let name = url.split(['?', '#']).next()?;
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
        return None;
    }
    let p = dir?.join(name);
    if std::fs::metadata(&p).ok()?.len() as usize > budget {
        return None;
    }
    std::fs::read(p).ok()
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut n) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            b'%' => return None,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    Some(out)
}

/// TTF/OTF bytes, unwrapping WOFF and WOFF2.
fn sfnt(bytes: &[u8]) -> Option<Vec<u8>> {
    let f = specular_font::open(
        bytes,
        specular_font::Limits {
            max_sfnt_bytes: MAX_BYTES,
            max_table_bytes: MAX_BYTES,
        },
    )
    .ok()?;
    let face = f.faces.first()?;
    Some(face.sfnt().as_ref().clone())
}

/// The document's own faces by family name (lower case).
pub(crate) type Own = HashMap<String, Vec<(fontdb::ID, (u16, u16), bool)>>;

/// A font database with the document's faces added, and which they are.
pub(crate) fn database(
    base: &Arc<fontdb::Database>,
    faces: Vec<Face>,
) -> (Arc<fontdb::Database>, Own) {
    let mut db = (**base).clone();
    let mut own = Own::new();
    for f in faces {
        let ids = db.load_font_source(fontdb::Source::Binary(Arc::new(f.data)));
        if let Some(&id) = ids.first() {
            let same = own.entry(f.family.to_lowercase()).or_default();
            same.push((id, f.weight, f.italic));
        }
    }
    (Arc::new(db), own)
}

/// usvg's font selection with the document's `@font-face` families, names in any case, the
/// PostScript names that Illustrator writes (`MyriadPro-Bold`), and the fonts that stand for
/// missing ones everywhere (Arial for Helvetica).
pub(crate) fn selector(own: Own) -> usvg::FontSelectionFn<'static> {
    enum Known {
        /// A family, by its exact name.
        Family(String),
        Face(fontdb::ID),
        None,
    }
    let default = usvg::FontResolver::default_font_selector();
    let known: Mutex<HashMap<String, Arc<Known>>> = Mutex::default();
    let look = move |name: &str, db: &fontdb::Database| {
        let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
        let made = known.entry(name.to_owned()).or_insert_with(|| {
            let family = |name: &str| {
                let mut all = db.faces().flat_map(|f| f.families.iter());
                let same = all.find(|(n, _)| n.to_lowercase() == name);
                same.map(|(n, _)| Known::Family(n.clone()))
            };
            let face = || {
                let mut all = db.faces();
                let same = all.find(|f| f.post_script_name.to_lowercase() == name);
                same.map(|f| Known::Face(f.id))
            };
            let other = || family(&stand_in(name)?.to_lowercase());
            let found = family(name).or_else(face).or_else(other);
            Arc::new(found.unwrap_or(Known::None))
        });
        made.clone()
    };
    Box::new(move |font, db| {
        let heavy = font.weight();
        let slanted = font.style() != usvg::FontStyle::Normal;
        for f in font.families() {
            let family = if let usvg::FontFamily::Named(n) = f {
                let name = n.to_lowercase();
                if let Some(faces) = own.get(&name) {
                    let far = |f: &&(fontdb::ID, (u16, u16), bool)| {
                        let (low, high) = f.1;
                        let near = heavy.clamp(low, high);
                        // Lighter ones for light text, heavier ones for bold text.
                        let wrong = (near > heavy) != (heavy > 500);
                        (f.2 != slanted, near.abs_diff(heavy) * 2 + u16::from(wrong))
                    };
                    return faces.iter().min_by_key(far).map(|f| f.0);
                }
                match &*look(&name, db) {
                    Known::Family(n) => usvg::FontFamily::Named(n.clone()),
                    Known::Face(id) => return Some(*id),
                    Known::None => continue,
                }
            } else {
                f.clone()
            };
            return default(&font.in_family(family), db);
        }
        default(font, db)
    })
}

/// The font that stands in for a missing one: made to have the same widths, or what browsers
/// take on Windows.
fn stand_in(name: &str) -> Option<&'static str> {
    Some(match name {
        "helvetica" | "helvetica neue" | "helveticaneue" | "liberation sans" | "arimo"
        | "nimbus sans" | "nimbus sans l" => "Arial",
        "times" | "liberation serif" | "tinos" | "nimbus roman" => "Times New Roman",
        "courier" | "liberation mono" | "cousine" | "nimbus mono" => "Courier New",
        "carlito" => "Calibri",
        "caladea" => "Cambria",
        "system-ui" | "ui-sans-serif" | "-apple-system" | "blinkmacsystemfont" => "Segoe UI",
        "ui-monospace" | "menlo" | "monaco" => "Consolas",
        "pingfang sc" | "hiragino sans gb" => "Microsoft YaHei",
        "pingfang tc" => "Microsoft JhengHei",
        "hiragino sans" | "hiragino kaku gothic pron" => "Yu Gothic",
        "songti sc" | "stsong" => "SimSun",
        "kaiti sc" | "stkaiti" => "KaiTi",
        _ => return None,
    })
}

/// usvg's choice of a font for a character the text's own font lacks: the ones an application
/// lays its books out with first ([`specular_epub::use_platform_fonts`]), of the same kind as
/// the text's font, then whichever is closest in slant and weight. usvg's own choice is the
/// first font with the character, bold or not.
pub(crate) fn fallback() -> usvg::FallbackSelectionFn<'static> {
    // Asking every font takes a while, and the next line of text asks the same.
    type Known = HashMap<(Vec<fontdb::ID>, char), Option<fontdb::ID>>;
    let known: Mutex<Known> = Mutex::default();
    Box::new(move |c, used, db| {
        let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
        *known
            .entry((used.to_vec(), c))
            .or_insert_with(|| nearest(c, used, db))
    })
}

fn nearest(c: char, used: &[fontdb::ID], db: &fontdb::Database) -> Option<fontdb::ID> {
    let base = db.face(*used.first()?)?;
    // A variable font is listed with its lightest weight, whatever it is used at.
    let weight = match base.weight.0 {
        0..400 if varies(db, base) => 400,
        w => w,
    };
    let far = |f: &fontdb::FaceInfo| {
        let slant = (f.style == fontdb::Style::Normal) != (base.style == fontdb::Style::Normal);
        let width = f.stretch.to_number().abs_diff(base.stretch.to_number());
        (slant, width, f.weight.0.abs_diff(weight))
    };
    let fits = |f: &&fontdb::FaceInfo| !used.contains(&f.id) && has(db, f.id, c);
    let platform = specular_epub::platform_fonts();
    let first = platform.iter().flat_map(|p| {
        let kin = match kind(db, base) {
            Kind::Serif => p.serif,
            Kind::Sans => p.sans,
            Kind::Mono => p.mono,
        };
        kin.iter().chain(p.fallback)
    });
    for name in first {
        let family = db.faces().filter(|f| {
            let mut names = f.families.iter();
            names.any(|(n, _)| n.eq_ignore_ascii_case(name))
        });
        if let Some(f) = family.min_by_key(|f| far(f)).filter(fits) {
            return Some(f.id);
        }
    }
    let mut rest: Vec<_> = db.faces().collect();
    rest.sort_by_key(|f| far(f));
    rest.into_iter().find(fits).map(|f| f.id)
}

/// Whether a face has a glyph for `c`.
fn has(db: &fontdb::Database, id: fontdb::ID, c: char) -> bool {
    db.with_face_data(id, |data, index| {
        let font = skrifa::FontRef::from_index(data, index).ok()?;
        skrifa::charmap::Charmap::new(&font).map(c)
    })
    .flatten()
    .is_some_and(|g| g.to_u32() != 0)
}

/// Whether a face comes in any weight.
fn varies(db: &fontdb::Database, face: &fontdb::FaceInfo) -> bool {
    let axes = db.with_face_data(face.id, |data, index| {
        let font = skrifa::FontRef::from_index(data, index).ok()?;
        Some(font.fvar().ok()?.axis_count() > 0)
    });
    axes.flatten().unwrap_or(false)
}

enum Kind {
    Serif,
    Sans,
    Mono,
}

/// What a face looks like, by the classification in its OS/2 table.
fn kind(db: &fontdb::Database, face: &fontdb::FaceInfo) -> Kind {
    if face.monospaced {
        return Kind::Mono;
    }
    let panose = db.with_face_data(face.id, |data, index| {
        let font = skrifa::FontRef::from_index(data, index).ok()?;
        let panose = font.os2().ok()?.panose_10();
        Some((*panose.first()?, *panose.get(1)?))
    });
    match panose.flatten() {
        // Latin text with serifs: cove to triangle, before the sans ones.
        Some((2, 2..=10)) => Kind::Serif,
        _ => Kind::Sans,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rules() {
        let css = br#"<style>@font-face { font-family: "My Face"; src: local(x), url('data:font/ttf;base64,AAEC') format("truetype"); } @font-face{font-family:Other;src:url(../up.ttf)}</style>"#;
        let mut found = Vec::new();
        for at in memchr::memmem::find_iter(css, b"@font-face") {
            let rest = String::from_utf8_lossy(&css[at..]).to_string();
            let open = rest.find('{').unwrap();
            let close = rest.find('}').unwrap();
            let block = &rest[open + 1..close];
            assert_eq!(
                weights(property(block, "font-weight").as_deref()),
                (400, 400)
            );
            found.push((
                property(block, "font-family"),
                urls(&property(block, "src").unwrap()),
            ));
        }
        assert_eq!(found[0].0.as_deref(), Some("\"My Face\""));
        assert_eq!(found[0].1, vec!["data:font/ttf;base64,AAEC".to_owned()]);
        assert_eq!(found[1].1, vec!["../up.ttf".to_owned()]);
        assert_eq!(weights(Some("bold")), (700, 700));
        assert_eq!(weights(Some("100 900")), (100, 900));
        assert_eq!(base64("AAEC").unwrap(), vec![0, 1, 2]);
        // Not fonts, or not reachable: nothing.
        assert!(faces(css, None).is_empty());
        assert!(fetch("../up.ttf", Some(Path::new("/")), 1 << 20).is_none());
        assert!(fetch("https://x/y.ttf", Some(Path::new("/")), 1 << 20).is_none());
    }
}
