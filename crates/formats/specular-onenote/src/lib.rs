//! Microsoft OneNote: section files (`.one`) as the desktop program writes them and as
//! OneDrive and SharePoint hand them out, and the tables of contents of notebooks
//! (`.onetoc2`).
//!
//! Every page becomes a piece of HTML for a browser to lay out: outlines, pictures and ink at
//! their places, text with its styles, lists, tables, links, tags and equations. What a page
//! holds but paper cannot show, and what is lost, is counted in [`Missing`].
//!
//! The formats are documented in [MS-ONESTORE], [MS-ONE] and [MS-FSSHTTPB]. Where those leave
//! something open, onenote_parser 2.1.1 by Markus Siemens (MPL-2.0,
//! <https://github.com/msiemens/onenote.rs>) was read to learn it.

#[cfg(test)]
mod build;
mod bytes;
mod desktop;
mod html;
mod ink;
mod list;
mod look;
mod math;
mod names;
mod package;
mod page;
mod store;
mod tag;
#[cfg(test)]
mod tests;
mod text;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use bytes::{Bytes, Guid};
use desktop::Desktop;
use names::{kind, prop};
use package::Package;
use page::{Shared, Writer};
use store::{HISTORY, Id, Place, Props, Reader, Store};

/// Why a file could not be read at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not a OneNote file")]
    NotOneNote,
    /// The section has a password.
    #[error("the section is encrypted")]
    Encrypted,
    /// A table of contents where a section was asked for; [`contents`] reads it.
    #[error("a table of contents, not a section")]
    Contents,
    /// Written by OneNote 2003 or older, or a section where a table of contents was asked for.
    #[error("not a kind of OneNote file that is read here")]
    Unsupported,
    #[error("nothing in the file can be read")]
    Damaged,
}

/// A section: its pages in the order OneNote lists them.
#[derive(Debug, Clone)]
pub struct Notes<'a> {
    /// The section's name; empty when only the file name has it, which is usual.
    pub section: String,
    pub pages: Vec<Page>,
    /// What the pages refer to as `src="pic:N"`, `N` counting from zero.
    pub pictures: Vec<Picture<'a>>,
    /// Goes into a `<style>` element of the document the pages are put into. All its rules
    /// lie under `.on-page`.
    pub css: &'static str,
    pub missing: Missing,
    /// The file ends early.
    pub truncated: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Page {
    pub title: String,
    /// 1 for a page, 2 for a subpage, 3 for a subpage of that.
    pub level: u32,
    /// One `<div class="on-page">`, positioned relatively, with its size set.
    pub html: String,
    /// Width and height in points, at least what the file says and large enough for everything
    /// on the page. How far text reaches is an estimate: a caller that lays the page out
    /// should take `scrollWidth` and `scrollHeight` of the element where they are larger.
    pub size: (f64, f64),
    /// When the page was made, in seconds since 1970.
    pub created: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct Picture<'a> {
    /// The file name, if the picture came from a file.
    pub name: String,
    /// Told from the data; `application/octet-stream` when unknown.
    pub mime: &'static str,
    pub data: &'a [u8],
}

/// What the pages of a section don't show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Missing {
    /// Pages in the recycle bin. Shown after all when the section has no others.
    pub deleted: u32,
    /// Copies of pages from two people changing them at once.
    pub conflicts: u32,
    /// Older versions of pages.
    pub versions: u32,
    /// Pages the section lists but the file doesn't have, by title.
    pub pages: Vec<String>,
    /// Attached files, by name. The page shows a box with name and size.
    pub files: Vec<String>,
    /// Attached sound and film, by name; shown like files.
    pub recordings: Vec<String>,
    /// Addresses of films and pages from the web that OneNote shows in place.
    pub frames: Vec<String>,
    /// Pictures whose data is lost or empty.
    pub pictures: u32,
    /// Pictures and attached files kept in a folder next to the section.
    pub outside: u32,
    /// Numbers of the object kinds on pages that are not known here.
    pub unknown: Vec<u32>,
    /// Places where the file doesn't make sense and something may have been left out.
    pub damaged: u32,
}

/// What a notebook or section group holds, in the order OneNote shows it.
#[derive(Debug, Clone, Default)]
pub struct Toc {
    pub entries: Vec<Entry>,
    pub damaged: u32,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name of the section file (`Name.one`) or of the section group's folder, next to
    /// the table of contents.
    pub name: String,
    pub is_section: bool,
    /// Red, green and blue of the section's tab.
    pub colour: Option<[u8; 3]>,
}

/// The first field of a section file, as stored.
const ONE: Guid = [
    0xE4, 0x52, 0x5C, 0x7B, 0x8C, 0xD8, 0xA7, 0x4D, 0xAE, 0xB1, 0x53, 0x78, 0xD0, 0x29, 0x96, 0xD3,
];
/// That of a table of contents.
const ONETOC2: Guid = [
    0xA1, 0x2F, 0xFF, 0x43, 0xD9, 0xEF, 0x76, 0x4C, 0x9E, 0xE2, 0x10, 0xEA, 0x57, 0x22, 0x76, 0x5F,
];
/// The fourth field says how the rest is stored.
const REVISION_STORE: Guid = [
    0x3F, 0xDD, 0x9A, 0x10, 0x1B, 0x91, 0xF5, 0x49, 0xA5, 0xD0, 0x17, 0x91, 0xED, 0xC8, 0xAE, 0xD8,
];
const PACKAGE_STORE: Guid = [
    0x2F, 0xE9, 0x8D, 0x63, 0xD4, 0xA6, 0xC1, 0x4B, 0x9A, 0x36, 0xB3, 0xFC, 0x25, 0x11, 0xA5, 0xB7,
];

/// Reads a section file.
pub fn open(data: &[u8]) -> Result<Notes<'_>, Error> {
    let store = container(data)?;
    let root = store.root();
    let section = root.and_then(|p| store.space(p));
    let start = section.as_ref().and_then(|s| s.root(1));
    if start.is_some_and(|o| o.kind == kind::CONTENTS) {
        return Err(Error::Contents);
    }
    let reader = Reader::new(data.len(), store.faults());
    let mut listed = Vec::new();
    let mut name = String::new();
    if let (Some(space), Some(start)) = (&section, start) {
        let start = reader.props(start);
        let about = space.root(2).map(|o| reader.props(o));
        name = [Some(&start), about.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|p| p.text(prop::SECTION_NAME).or(p.text(prop::SECTION_FILE)))
            .unwrap_or_default();
        let mut seen = HashSet::new();
        let mut titles: HashMap<Id, Rc<str>> = HashMap::new();
        for id in start.objects(prop::CHILDREN) {
            let series = id.filter(|id| seen.insert(*id));
            let Some(series) = series.and_then(|id| space.objects.get(&id)) else {
                store.faults().damage();
                continue;
            };
            let series = reader.props(series);
            let about = series.objects(prop::METADATA);
            for (i, place) in series.spaces(prop::CHILD_SPACES).iter().enumerate() {
                let about = about.get(i).copied().flatten();
                let title = about.filter(|_| place.is_some()).and_then(|id| {
                    let object = space.objects.get(&id)?;
                    let title = titles.entry(id).or_insert_with(|| {
                        let title = reader.props(object).text(prop::CACHED_TITLE);
                        title.unwrap_or_default().into()
                    });
                    Some(title.clone())
                });
                listed.push((*place, title.unwrap_or_default()));
            }
        }
    }
    let lost = listed.is_empty() && start.is_none_or(|o| o.kind != kind::SECTION);
    if lost {
        // Without the list of the section, every page there is.
        let own = root.map(|r| r.0);
        let places = store.places().into_iter();
        let pages = places.filter(|p| own.map_or(p.0.guid != HISTORY, |own| p.0 == own));
        listed.extend(pages.map(|p| (Some(p), Rc::default())));
        if listed.is_empty() {
            return Err(failed(&store));
        }
        store.faults().damage();
    }

    let mut shared = Shared::new(data.len());
    let (mut pages, mut deleted) = (Vec::new(), Vec::new());
    let mut seen: HashSet<Place> = HashSet::new();
    let mut unnamed = 0;
    for (place, title) in listed {
        let place = place.filter(|p| seen.insert(*p));
        let space = place.and_then(|p| store.space(p));
        if store.faults().encrypted.get() {
            return Err(Error::Encrypted);
        }
        let Some(space) = space else {
            if title.is_empty() {
                unnamed += u32::from(!lost);
            } else if !lost {
                shared.lost_page(&title);
            }
            continue;
        };
        let about = space.root(2);
        let what = about.map(|o| o.kind);
        if lost && !matches!(what, Some(kind::PAGE_METADATA | kind::CONFLICT_METADATA)) {
            continue;
        }
        let about = about.map(|o| reader.props(o)).unwrap_or_default();
        if what == Some(kind::CONFLICT_METADATA) || about.flag(prop::CONFLICT) {
            shared.missing.conflicts += 1;
            continue;
        }
        shared.missing.versions = shared.missing.versions.saturating_add(space.versions);
        let gone = about.flag(prop::DELETED);
        if gone {
            shared.missing.deleted += 1;
            deleted.push(place);
        } else {
            write(&space, &mut shared, &about, &title, &mut pages);
        }
    }
    if pages.is_empty() {
        // The recycle bin of a notebook is a section of its own.
        shared.missing.deleted = 0;
        for place in deleted.into_iter().flatten() {
            if let Some(space) = store.space(place) {
                let about = space.root(2).map(|o| reader.props(o)).unwrap_or_default();
                write(&space, &mut shared, &about, "", &mut pages);
            }
        }
    }
    let faults = store.faults();
    if faults.encrypted.get() {
        return Err(Error::Encrypted);
    }
    // OneNote leaves the numbers of pages it has cleared away in the list, without a title.
    // Only in a file that has lost something else too may they be pages that are gone.
    if faults.damaged.get() > 0 || faults.truncated.get() {
        (0..unnamed).for_each(|_| shared.lost_page(""));
    }
    if pages.is_empty() && lost {
        return Err(failed(&store));
    }
    let mut missing = shared.missing;
    missing.damaged = missing.damaged.saturating_add(faults.damaged.get());
    Ok(Notes {
        section: name.trim().trim_end_matches(".one").to_owned(),
        pages,
        pictures: shared.pictures,
        css: CSS,
        missing,
        truncated: faults.truncated.get(),
    })
}

/// Converts one page; one without content is counted as missing.
fn write<'a>(
    space: &store::Space<'a>,
    shared: &mut Shared<'a>,
    about: &Props,
    listed: &str,
    pages: &mut Vec<Page>,
) {
    let own = about.text(prop::CACHED_TITLE);
    let cached = own.as_deref().unwrap_or(listed);
    let Some(mut page) = Writer::new(space, shared).page() else {
        shared.lost_page(cached);
        return;
    };
    if page.title.is_empty() {
        // OneNote then lists the page by its first words.
        cached.trim().clone_into(&mut page.title);
    }
    page.title = html::clip(&page.title, 250).to_owned();
    page.level = about.word(prop::PAGE_LEVEL).unwrap_or(1).clamp(1, 9);
    page.created = about.number(prop::CREATED).and_then(unix);
    pages.push(page);
}

/// Hundred nanoseconds since 1601 as seconds since 1970.
fn unix(filetime: u64) -> Option<i64> {
    let seconds = i64::try_from(filetime / 10_000_000).ok()?;
    (filetime != 0).then_some(seconds - 11_644_473_600)
}

/// Reads the table of contents of a notebook or section group.
pub fn contents(data: &[u8]) -> Result<Toc, Error> {
    let store = container(data)?;
    let Some(space) = store.root().and_then(|p| store.space(p)) else {
        return Err(failed(&store));
    };
    let start = space.roots.get(&1).copied();
    if space.root(1).is_some_and(|o| o.kind != kind::CONTENTS) {
        return Err(Error::Unsupported);
    }
    let reader = Reader::new(data.len(), store.faults());
    let mut found: Vec<(u32, Entry)> = Vec::new();
    let mut next: Vec<Id> = start.into_iter().collect();
    // Those that were put into `next`.
    let mut seen: HashSet<Id> = start.into_iter().collect();
    while let Some(id) = next.pop() {
        let Some(object) = space.objects.get(&id) else {
            store.faults().damage();
            continue;
        };
        let p = reader.props(object);
        for id in p.objects(prop::TOC_CHILDREN).iter().rev().flatten() {
            if seen.insert(*id) {
                next.push(*id);
            } else {
                store.faults().damage();
            }
        }
        let Some(name) = p.text(prop::TOC_NAME).filter(|n| !n.is_empty()) else {
            continue;
        };
        // Two signs cannot stand in the names of files on some servers.
        let name = name.replace("^M", "+").replace("^J", ",");
        let is_section = name
            .rsplit_once('.')
            .is_some_and(|(_, end)| end.eq_ignore_ascii_case("one"));
        let colour = p.word(prop::SECTION_COLOUR).and_then(html::known);
        let entry = Entry {
            name,
            is_section,
            colour: colour.map(|c| {
                let [r, g, b, _] = c.to_le_bytes();
                [r, g, b]
            }),
        };
        found.push((p.word(prop::TOC_ORDER).unwrap_or(u32::MAX), entry));
    }
    found.sort_by_key(|(order, _)| *order);
    let faults = store.faults();
    Ok(Toc {
        entries: found.into_iter().map(|(_, e)| e).collect(),
        damaged: faults.damaged.get(),
        truncated: faults.truncated.get(),
    })
}

fn failed(store: &Store) -> Error {
    if store.faults().encrypted.get() {
        Error::Encrypted
    } else {
        Error::Damaged
    }
}

fn container(data: &[u8]) -> Result<Store<'_>, Error> {
    let field = |at: usize| Bytes(data.get(at..).unwrap_or_default()).guid();
    match field(0) {
        Some(ONE | ONETOC2) => {}
        _ => return Err(Error::NotOneNote),
    }
    match field(48) {
        Some(PACKAGE_STORE) => Ok(Store::Package(Box::new(Package::open(data)))),
        Some(REVISION_STORE) => {
            // OneNote keeps sections it has fetched as a package behind a header of its own.
            let inside = Desktop::after_log(data)
                .filter(|at| at.checked_add(48).and_then(field) == Some(PACKAGE_STORE))
                .and_then(|at| data.get(at..));
            Ok(match inside {
                Some(package) => Store::Package(Box::new(Package::open(package))),
                None => Store::Desktop(Box::new(Desktop::open(data))),
            })
        }
        Some(_) => Err(Error::Unsupported),
        None => Err(Error::Damaged),
    }
}

/// The type of a picture by its first bytes.
fn mime(data: &[u8]) -> &'static str {
    let at = |i: usize, magic: &[u8]| data.get(i..).is_some_and(|d| d.starts_with(magic));
    let table: [(usize, &[u8], &'static str); 15] = [
        (0, b"\x89PNG\r\n\x1A\n", "image/png"),
        (0, b"\xFF\xD8\xFF", "image/jpeg"),
        (0, b"GIF8", "image/gif"),
        (0, b"BM", "image/bmp"),
        (0, b"II*\0", "image/tiff"),
        (0, b"MM\0*", "image/tiff"),
        (8, b"WEBP", "image/webp"),
        (40, b" EMF", "image/emf"),
        (0, b"\xD7\xCD\xC6\x9A", "image/wmf"),
        (0, b"\x01\0\x09\0\0", "image/wmf"),
        (0, b"\0\0\x01\0", "image/x-icon"),
        (0, b"II\xBC", "image/jxr"),
        (4, b"ftypavif", "image/avif"),
        (4, b"ftyphei", "image/heic"),
        (0, b"<svg", "image/svg+xml"),
    ];
    let known = table.iter().find(|(i, magic, _)| at(*i, magic));
    known.map_or("application/octet-stream", |(.., mime)| mime)
}

const CSS: &str = "\
.on-page{position:relative;box-sizing:border-box;background:#fff;color:#000;\
font:11pt Calibri,Carlito,sans-serif;text-align:start;white-space:pre-wrap;\
overflow-wrap:break-word;tab-size:36pt;print-color-adjust:exact;\
-webkit-print-color-adjust:exact}
.on-page *{box-sizing:content-box}
.on-page p,.on-page h1,.on-page h2,.on-page h3,.on-page h4,.on-page h5,.on-page h6\
{margin:0;font:inherit}
.on-page sup,.on-page sub{font-size:66%;line-height:0}
.on-page a{color:#0563c1;text-decoration:underline}
.on-page .on-at{position:absolute}
.on-page .on-o{width:max-content}
.on-page .on-head{width:max-content;min-width:162pt;padding-right:18pt;\
border-bottom:.75pt solid #c8c8c8}
.on-page .on-date{display:flex;gap:14pt;padding-top:3pt;white-space:nowrap}
.on-page .on-e{position:relative}
.on-page .on-m{display:flex;align-items:baseline}
.on-page .on-n{flex:none;display:flex;justify-content:flex-end;align-items:baseline;\
width:0;white-space:nowrap}
.on-page .on-n+div{flex:1 1 auto;min-width:0}
.on-page .on-n>*{flex:none}
.on-page .on-g{width:11pt;height:11pt;margin-inline-end:3pt;align-self:center}
.on-page .on-tags{position:absolute;right:100%;top:0;white-space:nowrap}
.on-page table{border-collapse:collapse;font:inherit;white-space:inherit}
.on-page td{padding:4pt;vertical-align:top;text-align:start}
.on-page .on-b td{border:.75pt solid #a3a3a3}
.on-page .on-i{display:block}
.on-page .on-lost{border:.75pt dashed #999;color:#666;overflow:hidden}
.on-page .on-f{display:inline-block;box-sizing:border-box;max-width:300pt;padding:4pt 8pt;\
border:.75pt solid #c8c8c8;border-radius:3pt;overflow-wrap:anywhere}
.on-page .on-s{color:#666;font-size:9pt}
.on-page .on-w{display:block;overflow:visible;fill:none;stroke-linecap:round;\
stroke-linejoin:round}
.on-page .on-l{display:inline-block;vertical-align:bottom}
.on-page math{font-family:'Cambria Math',math}
";
