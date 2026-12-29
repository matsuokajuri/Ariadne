//! The samples are made by hand around films of coloured bars: a DVD of a title that plays
//! its three cells out of order, one with two camera angles, and the first once more; a
//! Blu-ray disc of a title of two clips, one of the middle of a clip, and the first once
//! more; a Video CD of two tracks.

use super::*;
use crate::extras;
use crate::mp4::Movie;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let p = std::env::temp_dir().join(format!("disc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Folder(p)
    }

    /// The sample `gz` as an image of the name given.
    fn image(&self, name: &str, gz: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, specular_png::inflate_gzip(gz, 16 << 20).unwrap()).unwrap();
        p
    }

    /// What is on an image, as files of a folder.
    fn unpack(&self, image: &Path, name: impl Fn(&str) -> String) -> PathBuf {
        let v = Volume::image(image).unwrap();
        let Place::Image { tree, .. } = &v.0 else {
            unreachable!()
        };
        let root = self.0.join("files");
        for n in tree.files.keys() {
            let p = root.join(name(n));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let b = if n.ends_with(".DAT") {
                v.raw_at(n, 0, v.raw_len(n).unwrap() as usize)
            } else {
                v.read_at(n, 0, v.len(n).unwrap() as usize)
            };
            std::fs::write(&p, b.unwrap()).unwrap();
        }
        root
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const DVD: &[u8] = include_bytes!("../../tests/data/discs/dvd.iso.gz");
const BLURAY: &[u8] = include_bytes!("../../tests/data/discs/bd.iso.gz");
const VCD: &[u8] = include_bytes!("../../tests/data/discs/vcd.bin.gz");

fn film(d: &Disc, n: usize) -> (Source, Movie) {
    let s = d.source(n, Path::new("film.vob")).unwrap();
    let m = crate::parse_movie(s.bytes(), true).unwrap();
    // What is said without reading all of it agrees.
    let short = crate::parse_movie(s.bytes(), false).unwrap().duration_us;
    let (a, b) = (m.duration_us.unwrap(), short.unwrap());
    assert!(a.abs_diff(b) < 150_000, "{a} {b}");
    (s, m)
}

/// How many pictures there are; they follow each other without holes.
fn pictures(m: &Movie) -> usize {
    let v = m.video.as_ref().unwrap();
    let mut t: Vec<i64> = v.samples.iter().map(|s| v.us(s.cts)).collect();
    t.sort_unstable();
    assert!(t[0] < 50_000);
    let even = |w: &[i64]| (30_000..45_000).contains(&(w[1] - w[0]));
    assert!(t.windows(2).all(even), "{t:?}");
    t.len()
}

fn chapters(x: &extras::Extras) -> Vec<i64> {
    x.chapters.iter().map(|c| c.start_us / 100_000).collect()
}

fn dvd(path: &Path) {
    let d = Disc::open(path).unwrap();
    assert_eq!((d.kind, d.main), (Kind::Dvd, 0));
    // The third is the first again.
    let list: Vec<_> = d
        .titles
        .iter()
        .map(|t| (t.number, t.angle, t.angles))
        .collect();
    assert_eq!(list, [(1, 1, 1), (2, 1, 2), (2, 2, 2)]);
    let (s, m) = film(&d, 0);
    assert_eq!(pictures(&m), 180);
    let x = extras::read(s.bytes());
    assert_eq!(chapters(&x), [0, 17, 38]);
    let who: Vec<_> = x
        .audio
        .iter()
        .map(|t| (t.id, t.lang.as_deref(), t.default, t.commentary))
        .collect();
    let (en, ja) = (Some("en"), Some("ja"));
    assert_eq!(who, [(0xBD80, en, true, false), (0xBD81, ja, false, true)]);
    let words: Vec<_> = x
        .subtitles
        .iter()
        .map(|w| {
            (
                w.info.lang.as_deref(),
                w.info.hearing_impaired,
                w.packets.len(),
            )
        })
        .collect();
    assert_eq!(words, [(en, true, 3), (Some("zh"), false, 3)]);
    // Told from the disc's own colours.
    let private = String::from_utf8_lossy(&x.subtitles[0].private);
    assert!(private.contains("palette: 000000, fe0000, 00c801, 2950ff"));
    // The second and third cell are shown the other way round.
    let late: Vec<i64> = x.subtitles[0]
        .packets
        .iter()
        .map(|p| p.start_us / 100_000)
        .collect();
    assert!(late.is_sorted());
    assert!(late[1] < 38 && late[2] >= 38, "{late:?}");
    // The two angles: the same sounds with other pictures from the second chapter on.
    let bytes = |n: usize| {
        let (s, m) = film(&d, n);
        assert_eq!(pictures(&m), 142);
        let v = m.video.as_ref().unwrap();
        let of = |k: usize| {
            v.sample_data(s.bytes(), &v.samples[k])
                .unwrap()
                .into_owned()
        };
        (of(0), of(60))
    };
    let (one, two) = (bytes(1), bytes(2));
    assert_eq!(one.0, two.0);
    assert_ne!(one.1, two.1);
}

#[test]
fn a_dvd_as_an_image_and_as_files() {
    let f = Folder::new("dvd");
    let image = f.image("film.iso", DVD);
    assert_eq!(Disc::open(&image).unwrap().label, "FILM");
    dvd(&image);
    let root = f.unpack(&image, |n| n.replace("VIDEO_TS/", "My film/"));
    let folder = root.join("My film");
    dvd(&folder);
    dvd(&folder.join("VIDEO_TS.IFO"));
    assert!(is_disc(&folder) && !is_disc(&root) && !is_disc(&folder.join("VTS_01_1.VOB")));
}

#[test]
fn a_protected_dvd_is_refused() {
    let f = Folder::new("css");
    let root = f.unpack(&f.image("film.iso", DVD), str::to_owned);
    let vob = root.join("VIDEO_TS/VTS_01_1.VOB");
    let mut b = std::fs::read(&vob).unwrap();
    for pack in b.chunks_exact_mut(2048) {
        if matches!(pack[17], 0xBD | 0xC0..=0xEF) {
            pack[20] |= 0x10;
        }
    }
    std::fs::write(&vob, &b).unwrap();
    let d = Disc::open(&root).unwrap();
    assert!(matches!(
        d.source(0, Path::new("film.vob")),
        Err(Refusal::Protected)
    ));
    // The file alone, too.
    let e = crate::parse_movie(&b, true).unwrap_err().to_string();
    assert!(e.contains("protected"), "{e}");
}

fn bluray(path: &Path) {
    let d = Disc::open(path).unwrap();
    assert_eq!((d.kind, d.main, d.titles.len()), (Kind::BluRay, 0, 2));
    let (s, m) = film(&d, 0);
    assert_eq!(pictures(&m), 192);
    let x = extras::read(s.bytes());
    assert_eq!(chapters(&x), [0, 20, 50]);
    let who: Vec<_> = x.audio.iter().map(|t| (t.id, t.lang.as_deref())).collect();
    assert_eq!(who, [(0x1100, Some("eng")), (0x1101, Some("jpn"))]);
    // Three seconds from the middle of the first clip.
    let (_, m) = film(&d, 1);
    assert_eq!(pictures(&m), 72);
}

#[test]
fn a_bluray_disc_as_an_image_and_as_files() {
    let f = Folder::new("bluray");
    let image = f.image("film.iso", BLURAY);
    bluray(&image);
    let root = f.unpack(&image, str::to_owned);
    bluray(&root);
    bluray(&root.join("BDMV"));
    bluray(&root.join("BDMV/index.bdmv"));
    let one = Disc::open(&root.join("BDMV/PLAYLIST/00001.mpls")).unwrap();
    assert_eq!(one.titles.len(), 1);
}

/// A camera's card names the same files in short.
#[test]
fn a_cameras_card() {
    let f = Folder::new("card");
    let image = f.image("film.iso", BLURAY);
    let root = f.unpack(&image, |n| {
        n.replace(".MPLS", ".MPL")
            .replace(".M2TS", ".MTS")
            .replace(".CLPI", ".CPI")
    });
    bluray(&root);
    // The card itself.
    let card = f.0.join("card");
    std::fs::create_dir_all(card.join("PRIVATE")).unwrap();
    std::fs::rename(&root, card.join("PRIVATE/AVCHD")).unwrap();
    bluray(&card);
}

fn vcd(path: &Path) {
    let d = Disc::open(path).unwrap();
    assert_eq!((d.kind, d.main, d.titles.len()), (Kind::Vcd, 0, 2));
    let (s, m) = film(&d, 0);
    assert_eq!(pictures(&m), 90);
    let x = extras::read(s.bytes());
    assert_eq!(x.chapters.len(), 2);
    assert!((200_000..2_900_000).contains(&x.chapters[1].start_us));
    assert_eq!(pictures(&film(&d, 1).1), 60);
}

#[test]
fn a_video_cd_as_an_image_and_as_files() {
    let f = Folder::new("vcd");
    let image = f.image("film.bin", VCD);
    vcd(&image);
    let root = f.unpack(&image, str::to_owned);
    vcd(&root);
    // One of its files, as sectors of the disc.
    let b = std::fs::read(root.join("MPEGAV/AVSEQ01.DAT")).unwrap();
    assert_eq!(pictures(&crate::parse_movie(&b, true).unwrap()), 90);
}

#[test]
fn what_is_no_film() {
    let f = Folder::new("none");
    let other = f.0.join("data.iso");
    std::fs::write(&other, vec![0; 1 << 20]).unwrap();
    assert!(matches!(Disc::open(&other), Err(Refusal::NoFilm)));
    assert!(!is_disc(&f.0) && !is_disc(&f.0.join("setup.exe")));
}

/// A disc's film starts to play before all of it has been read.
#[test]
fn a_film_is_listed_as_it_plays() {
    let f = Folder::new("long");
    for (name, gz) in [("dvd.iso", DVD), ("bd.iso", BLURAY)] {
        let d = Disc::open(&f.image(name, gz)).unwrap();
        for n in 0..d.titles.len() {
            let s = std::sync::Arc::new(d.source(n, Path::new("film.vob")).unwrap());
            crate::long::tests::compare(&format!("{name} {n}"), &s, 1000);
        }
    }
}
