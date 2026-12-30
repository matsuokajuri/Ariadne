//! What a drawing shows from elsewhere: the drawings it refers to, its pictures, the pages of
//! the PDF files under it and the look of the objects embedded in it. Files are looked for in
//! the drawing's own folder only, never on a network or anywhere else on the disk.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use specular_cad::Outside;
use specular_core::{CancelToken, Source};
use specular_vector::kurbo::{Affine, BezPath, Rect, Shape as _};
use specular_vector::{Item, Picture, PictureKind, Shape, VectorScene};

use crate::{DecodeRequest, Session};

/// Straight-alpha RGBA8: width, height, rows.
pub type Rgba8 = (u32, u32, Vec<u8>);

/// What an app reads itself.
pub struct Readers {
    /// A drawing that is not DXF, or one of these it reads more of; `None` for the others.
    pub drawing: fn(&[u8], &Outside<'_>) -> Option<VectorScene>,
    /// A picture of any format.
    pub picture: fn(&[u8]) -> Option<Rgba8>,
}

static READERS: OnceLock<Readers> = OnceLock::new();

/// Sets the app's readers. The first call counts.
pub fn set_readers(readers: Readers) {
    let _ = READERS.set(readers);
}

/// Pixels a drawing's pictures may have in all.
const MAX_PIXELS: u64 = 96_000_000;
/// A file may be this large.
const MAX_BYTES: u64 = 256 << 20;
/// The drawings a drawing refers to, and those they refer to: how many, and how deep.
const MAX_DRAWINGS: u32 = 64;
const MAX_DEPTH: usize = 8;

/// Reads a drawing with the ones it refers to.
pub fn with_outside<T>(source: &Source, read: impl FnOnce(&Outside<'_>) -> T) -> T {
    let own = crate::geo::on_disk(source)
        .then(|| source.path().canonicalize().ok())
        .flatten();
    let left = Left {
        drawings: Cell::new(MAX_DRAWINGS),
        bytes: Cell::new(MAX_BYTES),
        pixels: Cell::new(MAX_PIXELS),
    };
    let chain: Vec<PathBuf> = own.into_iter().collect();
    read(&Outside {
        read: &|name| drawing(&chain, &left, name),
        nested: false,
    })
}

/// What may still be read.
struct Left {
    drawings: Cell<u32>,
    bytes: Cell<u64>,
    pixels: Cell<u64>,
}

/// The drawing `name`, referred to by the last of `chain`.
fn drawing(chain: &[PathBuf], left: &Left, name: &str) -> Option<VectorScene> {
    let dir = chain.last()?.parent()?;
    // A reference may leave the extension out, and a converted drawing's references may have
    // been converted too.
    let bare = name.trim();
    let stem = bare
        .rsplit_once('.')
        .filter(|(_, e)| !e.contains(['/', '\\']))
        .map_or(bare, |(s, _)| s);
    let path = [
        bare.to_owned(),
        format!("{stem}.dwg"),
        format!("{stem}.dxf"),
    ]
    .iter()
    .find_map(|n| find(dir, n))?
    .canonicalize()
    .ok()?;
    // In a circle, each is shown once.
    if chain.contains(&path) || chain.len() > MAX_DEPTH || left.drawings.get() == 0 {
        return None;
    }
    left.drawings.set(left.drawings.get() - 1);
    let size = std::fs::metadata(&path).ok()?.len();
    left.bytes.set(left.bytes.get().checked_sub(size)?);
    let data = std::fs::read(&path).ok()?;
    let dir = path.parent()?.to_owned();
    let inner: Vec<PathBuf> = chain.iter().cloned().chain([path]).collect();
    let outside = Outside {
        read: &|name| drawing(&inner, left, name),
        nested: true,
    };
    let own = READERS.get().and_then(|r| (r.drawing)(&data, &outside));
    let mut scene = own.or_else(|| {
        specular_cad::parse_with(&data, &specular_cad::Limits::default(), &outside).ok()
    })?;
    // Only its model space is shown.
    scene.sheets.truncate(1);
    scene.sheets.iter_mut().for_each(|s| s.views.clear());
    fill(&mut scene, &left.pixels, &|name| read(&dir, name));
    Some(scene)
}

/// Reads the pictures a drawing shows: those in it, and those whose file is in the drawing's
/// folder.
pub(crate) fn attach_pictures(scene: &mut VectorScene, source: &Source) {
    let dir = source
        .path()
        .parent()
        .filter(|_| crate::geo::on_disk(source));
    fill_pictures(scene, &|name| read(dir?, name));
}

/// Decodes the pictures of `scene`, `file` giving the bytes of one that is in a file. How many
/// there are to show nothing for.
pub(crate) fn fill_pictures(
    scene: &mut VectorScene,
    file: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> usize {
    fill(scene, &Cell::new(MAX_PIXELS), file)
}

fn fill(
    scene: &mut VectorScene,
    left: &Cell<u64>,
    file: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> usize {
    let mut documents: HashMap<String, Option<Arc<dyn Session>>> = HashMap::new();
    let mut pages: HashMap<*const Picture, Option<[f64; 2]>> = HashMap::new();
    let mut lost = [0usize; 3];
    for sheet in &mut scene.sheets {
        let plan = std::iter::once((&mut sheet.items, Some(&mut sheet.extents)));
        let turned = sheet.views.iter_mut().map(|v| (v, None));
        for (items, extents) in plan.chain(turned) {
            let mut under = false;
            for item in &mut *items {
                let Shape::Picture {
                    picture, path, to, ..
                } = &mut item.shape
                else {
                    continue;
                };
                let new = !picture.looked_for();
                let kind = match picture.kind {
                    PictureKind::Image => 0,
                    PictureKind::Page(_) => 1,
                    PictureKind::Object => 2,
                };
                let keep = |pixels: Option<Rgba8>| {
                    let size = |p: &Rgba8| u64::from(p.0) * u64::from(p.1);
                    let pixels = pixels.filter(|p| size(p) <= left.get());
                    left.set(left.get() - pixels.as_ref().map_or(0, size));
                    picture.fill(pixels);
                };
                match picture.kind {
                    PictureKind::Image if new && picture.data.is_empty() => {
                        keep(file(&picture.name).and_then(|d| decode(&d)));
                    }
                    PictureKind::Image if new => keep(decode(&picture.data)),
                    PictureKind::Object if new => {
                        keep(look(&picture.data).and_then(|d| decode(&d)));
                    }
                    PictureKind::Page(n) => {
                        under = true;
                        let key = Arc::as_ptr(picture);
                        if new {
                            let document = documents
                                .entry(picture.name.clone())
                                .or_insert_with(|| pdf(file(&picture.name)?));
                            let page = document.as_ref().and_then(|d| page(&**d, n, left.get()));
                            pages.insert(key, page.as_ref().map(|p| p.0));
                            keep(page.map(|p| p.1));
                        }
                        // One from a drawing referred to has its place already.
                        if let Some(Some(size)) = pages.get(&key) {
                            place(path, to, *size);
                        }
                    }
                    _ => {}
                }
                if extents.is_some() {
                    lost[kind] += usize::from(picture.at(0.0, 0.0).is_none());
                }
            }
            if under {
                lay_under(items, extents);
            }
        }
    }
    let said = [
        "images are drawn as their frames",
        "PDFUNDERLAY entities are not drawn",
        "OLE2FRAME entities are not drawn",
    ];
    for (n, said) in lost.iter().zip(said) {
        if *n > 0 && !scene.warnings.iter().any(|w| w == said) {
            scene.warnings.push(said.to_owned());
        }
    }
    lost.iter().sum()
}

/// Puts the pages under everything else, being opaque and there to be drawn over, and leaves
/// out those of a document not found.
fn lay_under(items: &mut Vec<Item>, extents: Option<&mut Option<Rect>>) {
    let page = |i: &Item| match &i.shape {
        Shape::Picture { picture, path, .. } if matches!(picture.kind, PictureKind::Page(_)) => {
            (!path.elements().is_empty()).then(|| path.bounding_box())
        }
        _ => None,
    };
    items.retain(|i| {
        page(i).is_some()
            || !matches!(&i.shape, Shape::Picture { path, .. } if path.elements().is_empty())
    });
    items.sort_by_key(|i| page(i).is_none());
    if let Some(extents) = extents {
        for b in items.iter().map_while(page) {
            *extents = Some(extents.map_or(b, |e| e.union(b)));
        }
    }
}

fn decode(data: &[u8]) -> Option<Rgba8> {
    READERS
        .get()
        .and_then(|r| (r.picture)(data))
        .or_else(|| crate::svg::decode_rgba(data))
}

fn pdf(data: Vec<u8>) -> Option<Arc<dyn Session>> {
    let source = Arc::new(Source::from_vec("underlay.pdf", data));
    let session = crate::svg::registry().open(source).ok()?;
    session.page_points().is_some().then_some(session)
}

/// A page's size in inches and its pixels, as fine as `left` allows.
fn page(document: &dyn Session, n: u32, left: u64) -> Option<([f64; 2], Rgba8)> {
    let page = document.open_page(n - 1).ok()?;
    let (w, h) = page.page_points()?;
    let size = [f64::from(w) / 72.0, f64::from(h) / 72.0];
    let i = page.info();
    let all = u64::from(i.width) * u64::from(i.height);
    let most = left.min(MAX_PIXELS / 2);
    let scale = *i
        .scales
        .iter()
        .find(|s| all / (u64::from(**s) * u64::from(**s)) <= most)?;
    let raster = page
        .decode(&DecodeRequest::full(scale), &CancelToken::new())
        .ok()?;
    let pixels = crate::svg::to_rgba8(raster)?;
    (u64::from(pixels.0) * u64::from(pixels.1) <= left).then_some((size, pixels))
}

/// Lays a page of `size` inches where its underlay is: `to` maps the page's units upwards from
/// its lower left. They are inches, but a clip larger than the page tells of others.
fn place(path: &mut BezPath, to: &mut Affine, size: [f64; 2]) {
    let mut unit = 1.0;
    if !path.elements().is_empty() && to.determinant().abs() > 1e-12 {
        let clip = (to.inverse() * &*path).bounding_box();
        let fits = |k: f64| clip.x1 <= size[0] * k * 1.02 && clip.y1 <= size[1] * k * 1.02;
        unit = [1.0, 25.4, 72.0]
            .into_iter()
            .find(|k| fits(*k))
            .unwrap_or(1.0);
    }
    let [w, h] = size.map(|s| s * unit);
    if path.elements().is_empty() {
        *path = *to * Rect::new(0.0, 0.0, w, h).to_path(0.1);
    }
    *to *= Affine::new([w, 0.0, 0.0, -h, 0.0, h]);
}

/// The look an OLE object saved for programs that can not run its own: a metafile or bitmap in
/// a form a decoder knows.
fn look(data: &[u8]) -> Option<Vec<u8>> {
    const COMPOUND: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";
    let at = memchr::memmem::find(&data[..data.len().min(4096)], COMPOUND)?;
    let file = specular_cfb::Cfb::open(&data[at..]).ok()?;
    let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_owned();
    let mut paths: Vec<&str> = file.list().map(|e| e.0).collect();
    paths.sort_by_key(|p| (p.matches('/').count(), name(p)));
    let of = |test: &dyn Fn(&str) -> bool, read: &dyn Fn(&[u8]) -> Option<Vec<u8>>| {
        let mut found = paths.iter().filter(|p| test(&name(p)));
        found.find_map(|p| read(&file.read(p).ok()?))
    };
    of(&|n| n == "\u{3}EPRINT", &|d| {
        crate::metafile::probe_emf(d).then(|| d.to_vec())
    })
    .or_else(|| of(&|n| n.starts_with("\u{2}OlePres"), &presentation))
    .or_else(|| {
        of(&|n| n == "\u{1}Ole10Native" || n == "CONTENTS", &|d| {
            let d = if d.starts_with(b"BM") { d } else { d.get(4..)? };
            d.starts_with(b"BM").then(|| d.to_vec())
        })
    })
}

/// The picture in an `OlePres` stream ([MS-OLEDS] 2.3.4).
fn presentation(d: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?));
    let mut at = 4;
    let format = match u32_at(0)? {
        0 => return None,
        u32::MAX | 0xFFFF_FFFE => {
            at += 4;
            u32_at(4)?
        }
        // A registered format, by name.
        n => {
            at += n as usize;
            0
        }
    };
    // The device it was made for: a length that counts itself, 4 for none.
    at = at.checked_add((u32_at(at)? as usize).max(4))?;
    let [aspect, _, _, _, _, _, size] = {
        let mut f = [0u32; 7];
        for (i, v) in f.iter_mut().enumerate() {
            *v = u32_at(at + 4 * i)?;
        }
        f
    };
    // An icon stands for the object and does not show it.
    if aspect == 4 {
        return None;
    }
    let from = at + 28;
    let body = d.get(from..)?;
    let body = &body[..body.len().min(size as usize)];
    match format {
        8 => dib(body),
        _ if crate::metafile::probe_wmf(body) || crate::metafile::probe_emf(body) => {
            Some(body.to_vec())
        }
        _ => None,
    }
}

/// A bitmap without its file header, with one.
fn dib(d: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?));
    let header = u32_at(0)?;
    let bits = u16::from_le_bytes([*d.get(14)?, *d.get(15)?]);
    let masks = if header == 40 && u32_at(16)? == 3 {
        12
    } else {
        0
    };
    let colours = match u32_at(32)? {
        0 if bits <= 8 => 1u32 << bits,
        n => n.min(256),
    };
    if !(40..=124).contains(&header) {
        return None;
    }
    let pixels = 14 + header + masks + colours * 4;
    let mut out = b"BM".to_vec();
    out.extend((d.len() as u32 + 14).to_le_bytes());
    out.extend([0; 4]);
    out.extend(pixels.to_le_bytes());
    out.extend_from_slice(d);
    Some(out)
}

/// The bytes of a file in the folder of `source`, however its path is written.
pub(crate) fn file(source: &Source, name: &str) -> Option<Vec<u8>> {
    let dir = source.path().parent();
    read(dir.filter(|_| crate::geo::on_disk(source))?, name)
}

fn read(dir: &Path, name: &str) -> Option<Vec<u8>> {
    std::fs::read(find(dir, name)?).ok()
}

/// The file a drawing names, where it says relative to its folder, or by its name alone in the
/// folder: drawings mostly store the path it had on another computer.
fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let alone = name.rsplit('/').next()?;
    let within = !name.starts_with('/') && !name.contains(':') && !name.contains("..");
    [name.as_str(), alone]
        .into_iter()
        .filter(|n| !n.is_empty() && (within || *n == alone) && !n.contains(':'))
        .map(|n| dir.join(n))
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Registry;

    /// A drawing of these blocks and entities, and objects.
    fn dxf(blocks: &str, entities: &str, objects: &str) -> String {
        let section = |name: &str, body: &str| format!("0\nSECTION\n2\n{name}\n{body}0\nENDSEC\n");
        let header = "9\n$ACADVER\n1\nAC1032\n9\n$INSUNITS\n70\n4\n";
        section("HEADER", header)
            + &section("BLOCKS", blocks)
            + &section("ENTITIES", entities)
            + &section("OBJECTS", objects)
            + "0\nEOF\n"
    }

    fn line(layer: &str, to: i32) -> String {
        format!("0\nLINE\n8\n{layer}\n10\n0\n20\n0\n11\n{to}\n21\n{to}\n")
    }

    fn reference(name: &str, flags: i32, path: &str) -> String {
        format!(
            "0\nBLOCK\n8\n0\n2\n{name}\n70\n{flags}\n10\n0\n20\n0\n1\n{path}\n0\nENDBLK\n8\n0\n"
        )
    }

    fn insert(name: &str, x: i32) -> String {
        format!("0\nINSERT\n8\nREFS\n2\n{name}\n10\n{x}\n20\n0\n")
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("specular-{name}-{}", std::process::id()));
            std::fs::create_dir_all(dir.join("refs")).unwrap();
            Folder(dir)
        }
        fn put(&self, name: &str, data: impl AsRef<[u8]>) {
            std::fs::write(self.0.join(name), data).unwrap();
        }
        fn scene(&self, name: &str) -> Arc<VectorScene> {
            let source = Source::open(self.0.join(name)).unwrap();
            let s = Registry::default().open(Arc::new(source)).unwrap();
            s.drawing().unwrap().prepared.scene.clone()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn drawings_referred_to_are_shown() {
        let f = Folder::new("xref");
        let grid =
            reference("axes", 4, "refs\\axes.dxf") + &reference("notes", 12, "refs/notes.dxf");
        f.put(
            "plan.dxf",
            dxf(
                &grid,
                &(line("WALLS", 10) + &insert("axes", 5) + &insert("notes", 0)),
                "",
            ),
        );
        // One it only overlays, seen from its own drawing only; and the way back.
        let more = reference("deep", 4, "D:\\old\\deep.dwg")
            + &reference("over", 12, "deep.dxf")
            + &reference("plan", 4, "..\\plan.dxf");
        f.put(
            "refs/axes.dxf",
            dxf(
                &more,
                &(line("0", 20)
                    + &insert("deep", 100)
                    + &insert("over", 500)
                    + &insert("plan", 900)),
                "",
            ),
        );
        f.put("refs/deep.dxf", dxf("", &line("GRID", 30), ""));
        f.put("refs/notes.dxf", dxf("", &line("0", 40), ""));
        let s = f.scene("plan.dxf");
        assert!(
            s.warnings.iter().all(|w| w.contains("reference plan ")),
            "{:?}",
            s.warnings
        );
        let names = |i: &Item| s.layers[i.layer as usize].name.clone();
        let got: Vec<(String, f64)> = s.sheets[0]
            .items
            .iter()
            .map(|i| match &i.shape {
                Shape::Stroke { path, .. } => (names(i), path.bounding_box().x1),
                other => panic!("{other:?}"),
            })
            .collect();
        let want = [
            ("WALLS", 10.0),
            ("REFS", 25.0),
            ("deep|GRID", 135.0),
            ("REFS", 40.0),
        ];
        assert_eq!(got, want.map(|(l, x)| (l.to_owned(), x)));
    }

    #[test]
    fn drawings_not_found_are_named() {
        let f = Folder::new("xref-gone");
        for path in [
            "gone.dwg",
            "..\\out.dxf",
            "\\\\server\\share\\out.dxf",
            "plan.dxf",
        ] {
            f.put(
                "plan.dxf",
                dxf(
                    &reference("site", 4, path),
                    &(line("0", 1) + &insert("site", 0)),
                    "",
                ),
            );
            let warnings = &f.scene("plan.dxf").warnings;
            assert_eq!(
                warnings,
                &["external reference site is not loaded"],
                "{path}"
            );
        }
    }

    /// One page of 2 × 1 inches, its left half red.
    fn page() -> Vec<u8> {
        let draw = "1 0 0 rg 0 0 72 72 re f";
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 144 72]/Contents 4 0 R>>".to_owned(),
            format!("<</Length {}>>stream\n{draw}\nendstream", draw.len()),
        ];
        let mut out = "%PDF-1.4\n".to_owned();
        let mut at = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            at.push(out.len());
            out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
        }
        let xref = out.len();
        out += "xref\n0 5\n0000000000 65535 f \n";
        for a in at {
            out += &format!("{a:010} 00000 n \n");
        }
        out += &format!("trailer<</Size 5/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n");
        out.into_bytes()
    }

    #[test]
    fn pdf_pages_lie_under_the_drawing() {
        let f = Folder::new("underlay");
        f.put("site.pdf", page());
        let under = |file: &str, clip: &str| {
            let entity = format!(
                "0\nPDFUNDERLAY\n8\nPDF\n340\nAF\n10\n100\n20\n50\n41\n10\n42\n10\n50\n90\n280\n3\n281\n100\n282\n20\n{clip}"
            );
            f.put(
                "a.dxf",
                dxf(
                    "",
                    &(line("0", 10) + &entity),
                    &format!("0\nPDFDEFINITION\n5\nAF\n1\n{file}\n2\n1\n"),
                ),
            );
            f.scene("a.dxf")
        };
        let whole = Rect::new(90.0, 50.0, 100.0, 70.0);
        for (clip, want) in [
            ("", whole),
            ("11\n0\n21\n0\n11\n2\n21\n1\n", whole),
            // Its size in points.
            (
                "11\n0\n21\n0\n11\n144\n21\n72\n",
                Rect::new(-620.0, 50.0, 100.0, 1490.0),
            ),
            (
                "11\n0\n21\n0\n11\n1\n21\n1\n",
                Rect::new(90.0, 50.0, 100.0, 60.0),
            ),
        ] {
            let s = under("C:\\work\\site.pdf", clip);
            assert!(s.warnings.is_empty(), "{:?}", s.warnings);
            let sheet = &s.sheets[0];
            let Shape::Picture {
                path,
                picture,
                to,
                opacity,
            } = &sheet.items[0].shape
            else {
                panic!("{:?}", sheet.items);
            };
            let b = path.bounding_box();
            assert!((b.origin() - want.origin()).hypot() < 1e-6, "{b:?}");
            assert!((b.size() - want.size()).to_vec2().hypot() < 1e-6, "{b:?}");
            assert_eq!(*opacity, 204);
            assert_eq!(
                sheet.extents,
                Some(b.union(Rect::new(0.0, 0.0, 10.0, 10.0)))
            );
            // The red half is at the insertion point, the page turned to the left.
            let p = picture.at(0.0, 0.0).unwrap();
            let k = f64::from(p.width) * 0.25;
            assert_eq!(p.data[k as usize * 4..][..4], [255, 0, 0, 255]);
            let red = *to * specular_vector::kurbo::Point::new(0.25, 0.5);
            assert!((red.y - 50.0) / (to.as_coeffs()[1]) < 0.26, "{red:?}");
        }
        let s = under("gone.pdf", "");
        assert_eq!(s.warnings, ["PDFUNDERLAY entities are not drawn"]);
        assert_eq!(s.sheets[0].items.len(), 1);
    }

    #[test]
    fn looks_of_embedded_objects() {
        let u = |v: &[u32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        // Two pixels: blue, red.
        let bitmap = [
            u(&[40, 2, 1, 1 | 24 << 16, 0, 8, 0, 0, 0, 0]),
            vec![255, 0, 0, 0, 0, 255, 0, 0],
        ]
        .concat();
        let head = |aspect: u32| {
            u(&[
                u32::MAX,
                8,
                4,
                aspect,
                0,
                0,
                0,
                100,
                50,
                bitmap.len() as u32,
            ])
        };
        let content = [head(1), bitmap.clone()].concat();
        let p = presentation(&content).unwrap();
        assert_eq!(
            decode(&p),
            Some((2, 1, vec![0, 0, 255, 255, 255, 0, 0, 255]))
        );
        // An icon, one cut off, and none.
        assert_eq!(presentation(&[head(4), bitmap.clone()].concat()), None);
        assert_eq!(presentation(&content[..20]), None);
        assert_eq!(presentation(&u(&[0, 4, 1, 0, 0, 0, 0, 0, 0])), None);
        assert_eq!(look(b"no compound file"), None);
    }
}
