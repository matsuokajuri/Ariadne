//! Checks on real files, which are not part of the repository: `SPECULAR_PUBLISHER_CORPUS` names
//! a folder with Sample98.pub, Sample2000.pub, Sample_2010.pub and SampleBrochure.pub (test files
//! of Apache POI) and fdo59355-1.pub (test file of libmspub). Without it nothing is checked.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use specular_publisher::{Publication, open, sniff};

fn files() -> Vec<(String, Vec<u8>)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "pub") {
                out.push(path);
            }
        }
    }
    let Some(dir) = std::env::var_os("SPECULAR_PUBLISHER_CORPUS") else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    walk(Path::new(&dir), &mut paths);
    paths.sort();
    let read = |p: PathBuf| {
        let name = p.file_stem().unwrap().to_string_lossy().into_owned();
        (name, std::fs::read(p).unwrap())
    };
    paths.into_iter().map(read).collect()
}

/// The text of a page, a line for each paragraph.
fn text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some((before, tag)) = rest.split_once('<') {
        out.push_str(before);
        let (tag, after) = tag.split_once('>').unwrap();
        out.push_str(match tag {
            "/p" => "\n",
            t if t.contains("tab") => "\t",
            _ => "",
        });
        rest = after;
    }
    out.replace("&#39;", "'").replace("&amp;", "&")
}

fn size(p: &Publication) -> (f64, f64) {
    let (w, h) = p.pages[0].size;
    (w.round(), h.round())
}

#[test]
fn known_text() {
    for (name, data) in files() {
        assert!(sniff(&data), "{name}");
        let p = open(&data).unwrap();
        assert!(!p.truncated, "{name}");
        let pages: Vec<String> = p.pages.iter().map(|g| text(&g.html)).collect();
        match name.as_str() {
            "Sample98" | "Sample2000" | "Sample_2010" => {
                assert_eq!((pages.len(), size(&p)), (2, (595.0, 842.0)), "{name}");
                assert_eq!(p.author.as_deref(), Some("Nick Burch"));
                assert_eq!(
                    pages[0],
                    "This is some text on the first page\n\
                     It\u{2019}s in times new roman, font size 10, all normal\n\
                     This is in bold and italic\n\
                     It\u{2019}s Arial, 20 point font\n\
                     It\u{2019}s in the second textbox on the first page\n"
                );
                assert_eq!(
                    pages[1],
                    "This is the second page\n\n\
                     It is also times new roman, 10 point\n\
                     Table on page 2\nTop right\nP2 table left\nP2 table right\n\
                     Bottom Left\nBottom Right\n\
                     This text is on page two\n#This is a link to Apache POI\n\
                     More normal text\nLink to a file\n\
                     More text, more hyperlinks\nemail link\nFinal hyperlink\n\
                     Within doc to page 1\n"
                );
                let html = &p.pages[1].html;
                assert!(
                    html.contains("<a href=\"http://poi.apache.org/\""),
                    "{name}"
                );
                assert!(html.contains("<a href=\"mailto:"), "{name}");
            }
            "SampleBrochure" => {
                assert_eq!((pages.len(), size(&p)), (2, (842.0, 595.0)));
                assert_eq!(p.pictures.len(), 8);
                assert!(pages[0].contains("\nOpening hours\nMonday \u{2013} Friday"));
                assert!(pages[1].contains("Vincent Van Gogh"));
            }
            "fdo59355-1" => {
                // Cyrillic letters in their code page.
                assert_eq!(pages.len(), 1);
                let want = "\u{420}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439} \u{442}\u{435}\u{43a}\u{441}\u{442}...";
                assert_eq!(pages[0].trim(), want);
            }
            _ => {}
        }
    }
}

/// Damaged files end in an error or in what can be read, soon and without a panic.
#[test]
fn damaged_files() {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as usize % n
    };
    for (name, data) in files() {
        let check = |d: &[u8], what: &str| {
            let start = Instant::now();
            sniff(d);
            if let Ok(p) = open(d) {
                let html: usize = p.pages.iter().map(|g| g.html.len()).sum();
                assert!(html < 300 << 20, "{name} {what}");
            }
            let time = start.elapsed();
            assert!(time < Duration::from_secs(5), "{name} {what}: {time:?}");
        };
        for i in 0..200 {
            let n = data.len() * i / 200;
            check(&data[..n], &format!("cut at {n}"));
        }
        for round in 0..3000 {
            let mut d = data.clone();
            for _ in 0..1 + random(8) {
                let at = random(d.len());
                // Extreme values are more telling than others.
                d[at] = [0, 0xFF, 0x7F, 0x80, random(256) as u8][random(5)];
            }
            check(&d, &format!("round {round}"));
        }
    }
}
