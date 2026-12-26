//! The font context of one book: the bundled fonts, the platform's when asked for, and the
//! book's own (`@font-face`), each registered under a family name of its own so a book's
//! "Garamond" never mixes with an installed one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use fontique::{
    Blob, Collection, CollectionOptions, FontInfoOverride, FontStyle, FontWeight, GenericFamily,
    SourceCache,
};
use parley::FontContext;

use crate::css::FontFace;
use crate::package::resolve;

/// Bundled families, the last resort of every family list.
pub const BUNDLED: [&str; 3] = [
    specular_theme::fonts::UI_FAMILY,
    specular_theme::fonts::ARABIC_FAMILY,
    specular_theme::fonts::HEBREW_FAMILY,
];

/// Most font files a book may register.
const MAX_BOOK_FONTS: usize = 64;

/// Platform fonts an application lays every book out with ([`use_platform_fonts`]).
#[derive(Clone, Copy, Debug)]
pub struct PlatformFonts {
    /// What the generic families stand for, best first (names not installed are skipped).
    pub serif: &'static [&'static str],
    pub sans: &'static [&'static str],
    pub mono: &'static [&'static str],
    /// The families of a Chinese, Japanese or Korean book by its language's first letters
    /// ("zh"), tried ahead of the generic ones so the Latin letters match the ideographs.
    pub by_language: &'static [(&'static str, &'static [&'static str])],
    /// Tried after a book's own families, ahead of the bundled fonts.
    pub fallback: &'static [&'static str],
}

static PLATFORM: RwLock<Option<PlatformFonts>> = RwLock::new(None);

/// What [`use_platform_fonts`] was last given.
pub fn platform_fonts() -> Option<PlatformFonts> {
    *PLATFORM.read().unwrap_or_else(|e| e.into_inner())
}

/// Reads the platform's fonts for every book from now on, whatever its
/// [`crate::PageSetup::system_fonts`] says: the bundled fonts have no ideographs. A
/// later call changes the languages' families and the fallback for the books opened after
/// it; what the generic families stand for is settled by the first book.
pub fn use_platform_fonts(fonts: PlatformFonts) {
    *PLATFORM.write().unwrap_or_else(|e| e.into_inner()) = Some(fonts);
}

/// The platform's fonts with the bundled ones, found once and copied for every book.
fn platform_collection(p: &PlatformFonts) -> Collection {
    static BASE: Mutex<Option<Collection>> = Mutex::new(None);
    let mut base = BASE.lock().unwrap_or_else(|e| e.into_inner());
    base.get_or_insert_with(|| {
        let mut c = bundled_collection(true);
        for (generic, names) in [
            (GenericFamily::Serif, p.serif),
            (GenericFamily::SansSerif, p.sans),
            (GenericFamily::SystemUi, p.sans),
            (GenericFamily::Monospace, p.mono),
        ] {
            let ids: Vec<_> = names.iter().filter_map(|n| c.family_id(n)).collect();
            if !ids.is_empty() {
                c.set_generic_families(generic, ids.into_iter());
            }
        }
        c
    })
    .clone()
}

fn bundled_collection(system: bool) -> Collection {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: system,
    });
    for data in specular_theme::fonts::all() {
        collection.register_fonts(Blob::new(Arc::new(data)), None);
    }
    collection
}

pub struct BookFonts {
    pub fcx: FontContext,
    /// CSS family (lower case) to the family it was registered as.
    families: HashMap<String, String>,
    /// Font files already registered, by archive path and face descriptor.
    loaded: HashMap<(String, u32, bool), ()>,
    /// The memory budget's share of the registered files (the collection keeps them).
    held: Vec<specular_core::Reservation>,
    /// The families of the book's language ([`PlatformFonts::by_language`]).
    native: &'static [&'static str],
    /// The reader's own family ([`crate::PageSetup::font`]).
    pub own: Option<String>,
}

impl BookFonts {
    pub fn new(system: bool, language: Option<&str>) -> BookFonts {
        let platform = platform_fonts();
        let collection = platform
            .as_ref()
            .map_or_else(|| bundled_collection(system), platform_collection);
        let native = platform
            .zip(language)
            .and_then(|(p, l)| {
                let l = l.trim().to_ascii_lowercase();
                p.by_language.iter().find(|(k, _)| l.starts_with(k))
            })
            .map_or(&[][..], |(_, f)| f);
        BookFonts {
            native,
            own: None,
            fcx: FontContext {
                collection,
                source_cache: SourceCache::default(),
            },
            families: HashMap::new(),
            loaded: HashMap::new(),
            held: Vec::new(),
        }
    }

    /// The reservations of the registered font files, for whoever keeps their data.
    pub fn into_held(self) -> Vec<specular_core::Reservation> {
        self.held
    }

    /// Registers the faces of `rules` whose files `read` returns (TrueType/OpenType, and
    /// WOFF/WOFF2 unwrapped by `specular-font`).
    pub fn register(&mut self, rules: &[FontFace], read: &dyn Fn(&str) -> Option<crate::Part>) {
        for f in rules {
            if self.loaded.len() >= MAX_BOOK_FONTS {
                return;
            }
            let fam = f.family.to_ascii_lowercase();
            let weight = f.weight.unwrap_or(400.0);
            for src in &f.src {
                let Some((path, _)) = resolve(&f.base, src) else {
                    continue;
                };
                let key = (path.clone(), weight as u32, f.italic);
                if self.loaded.contains_key(&key) {
                    self.families
                        .entry(fam.clone())
                        .or_insert_with(|| format!("epub {fam}"));
                    break;
                }
                let Some(part) = read(&path) else { continue };
                let (data, held) = part.into_parts();
                // WOFF and WOFF2 are unwrapped to the SFNT the text stack reads.
                let data = if is_sfnt(&data) {
                    data
                } else {
                    match specular_font::open(&data, Default::default()) {
                        Ok(f) if !f.faces.is_empty() && f.faces[0].index() == 0 => {
                            f.faces[0].sfnt().as_ref().clone()
                        }
                        _ => continue,
                    }
                };
                let name = format!("epub {fam}");
                let got = self.fcx.collection.register_fonts(
                    Blob::new(Arc::new(data)),
                    Some(FontInfoOverride {
                        family_name: Some(&name),
                        weight: Some(FontWeight::new(weight)),
                        style: Some(if f.italic {
                            FontStyle::Italic
                        } else {
                            FontStyle::Normal
                        }),
                        ..Default::default()
                    }),
                );
                if !got.is_empty() {
                    self.held.push(held);
                    self.loaded.insert(key, ());
                    self.families.insert(fam.clone(), name);
                    break;
                }
            }
        }
    }

    /// A CSS family list as parley's source: book families mapped to their registered
    /// names, generic families kept, the bundled families last.
    pub fn stack(&self, families: &[String]) -> String {
        let mut out = String::new();
        if let Some(f) = &self.own
            && !families.iter().any(|f| f == "monospace")
        {
            quoted(&mut out, &f.replace('"', ""));
        }
        for f in families {
            let name = match self.families.get(f) {
                Some(n) => n.clone(),
                None => f.clone(),
            };
            if matches!(
                name.as_str(),
                "serif" | "sans-serif" | "monospace" | "cursive" | "fantasy" | "system-ui"
            ) {
                if name != "monospace" {
                    self.native.iter().for_each(|n| quoted(&mut out, n));
                }
                separate(&mut out);
                out.push_str(&name);
            } else {
                quoted(&mut out, &name.replace('"', ""));
            }
        }
        let fallback = platform_fonts().map_or(&[][..], |p| p.fallback);
        for b in self.native.iter().chain(fallback).chain(&BUNDLED) {
            quoted(&mut out, b);
        }
        out
    }
}

fn separate(list: &mut String) {
    if !list.is_empty() {
        list.push_str(", ");
    }
}

fn quoted(list: &mut String, family: &str) {
    separate(list);
    list.push('"');
    list.push_str(family);
    list.push('"');
}

fn is_sfnt(d: &[u8]) -> bool {
    d.len() > 12 && matches!(&d[..4], [0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf")
}
