//! Plans of Project 2010 made here, to be damaged in ways that the real ones are not.

use specular_project::{Missing, Project, open};

/// Folders end with a slash, and what follows is in them.
type Files = Vec<(&'static str, Vec<u8>)>;

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// A compound file with one folder level, whose streams are all in sectors of the usual size.
/// The first sector of the stream `broken` leads nowhere.
fn compound(files: &[(String, Vec<u8>)], broken: &str) -> Vec<u8> {
    const NONE: u32 = u32::MAX;
    const END: u32 = 0xFFFF_FFFE;
    let mut tree: Vec<(String, u8, [u32; 3], u32, usize)> =
        vec![("Root Entry".into(), 5, [NONE; 3], END, 0)];
    let (mut fat, mut sectors) = (Vec::new(), Vec::new());
    let mut put = |b: &[u8]| {
        let start = fat.len() as u32;
        let count = b.len().div_ceil(512) as u32;
        fat.extend((1..count).map(|i| start + i));
        fat.push(END);
        sectors.extend_from_slice(b);
        sectors.resize(fat.len() * 512, 0);
        start
    };
    for (path, data) in files {
        let mut parent = 0;
        let parts: Vec<&str> = path.split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            let mut child = tree[parent].2[2];
            let mut last = None;
            while child != NONE && tree[child as usize].0 != *part {
                last = Some(child as usize);
                child = tree[child as usize].2[1];
            }
            if child == NONE {
                child = tree.len() as u32;
                match last {
                    Some(last) => tree[last].2[1] = child,
                    None => tree[parent].2[2] = child,
                }
                let stream = i + 1 == parts.len();
                let start = if stream { put(data) } else { END };
                let size = if stream { data.len() } else { 0 };
                let kind = if stream { 2 } else { 1 };
                tree.push(((*part).to_owned(), kind, [NONE; 3], start, size));
                if path == broken {
                    tree.last_mut().unwrap().3 = 1 << 24;
                }
            }
            parent = child as usize;
        }
    }
    let mut listing = Vec::new();
    for (name, kind, links, start, size) in &tree {
        let mut e: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let long = e.len() as u16 + 2;
        e.resize(64, 0);
        e.extend(long.to_le_bytes());
        e.extend([*kind, 1]);
        e.extend(words(links));
        e.resize(116, 0);
        e.extend(words(&[*start, *size as u32, 0]));
        listing.extend(e);
    }
    let listing = put(&listing);
    let count = (fat.len() + 1).div_ceil(127);
    let first = fat.len() as u32;
    fat.resize(first as usize + count, 0xFFFF_FFFD);
    fat.resize(count * 128, NONE);
    let mut b = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1".to_vec();
    b.resize(24, 0);
    b.extend([0x3E, 3, 0xFFFE, 9, 6].map(u16::to_le_bytes).concat());
    b.resize(44, 0);
    b.extend(words(&[count as u32, listing, 0, 0, END, 0, END, 0]));
    b.extend(words(&(0..109).map(|i| first + i).collect::<Vec<_>>()));
    b[76 + 4 * count..].fill(0xFF);
    b.extend(sectors);
    b.extend(words(&fat));
    b
}

/// The list of where records of `size` bytes begin.
fn meta(count: usize, width: usize, size: usize) -> Vec<u8> {
    let mut b = words(&[0xFADF_ADBA, 0, count as u32, 0]);
    for i in 0..count {
        let row = words(&[0, (i * size) as u32]);
        b.extend(row);
        b.resize(16 + (i + 1) * width, 0);
    }
    b
}

/// The list of texts: whose they are, which, and where.
fn var_meta(all: &[[u32; 3]]) -> Vec<u8> {
    let mut b = words(&[0xFADF_ADBA, 0, all.len() as u32, 0, 0, 0]);
    b.extend(
        all.iter()
            .flat_map(|[owner, key, at]| words(&[*owner, *at, *key])),
    );
    b
}

fn value(b: &[u8]) -> Vec<u8> {
    [&(b.len() as u32).to_le_bytes(), b].concat()
}

const NAME: u32 = 0x0E;
const NOTES: u32 = 0x0F;

/// Tasks that each have the first text as their name and as their notes, a link and a calendar.
fn plan(tasks: usize, text: &str) -> Files {
    let program = |s: &str| value(&[s.as_bytes(), b"\0"].concat());
    let names = [
        program("Microsoft Project 14.0"),
        program("MSProject.MPP14"),
    ];
    // Where the fields lie: these are texts, and the last one says how long a record is.
    let mut map = Vec::new();
    for (id, at, long) in [(NAME, 0xFFFF, 0), (NOTES, 0xFFFF, 0), (5, 150, 8)] {
        map.extend(words(&[0, at, 0, id | 0x0B40 << 16, 0, long << 16, 0]));
    }
    let size = map.len() as u32;
    let props = [vec![0; 16], words(&[size, 131_092, 0]), map].concat();
    let mut records = Vec::new();
    for uid in 1..=tasks as u32 {
        let mut r = words(&[uid, uid]);
        r.resize(170, 0);
        r[40] = 1;
        records.extend(r);
    }
    let ids = 1..=tasks as u32;
    let texts: Vec<_> = ids.flat_map(|i| [[i, NAME, 0], [i, NOTES, 0]]).collect();
    let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    // From the first task to the second, once.
    let link = words(&[1, 1, 2, 1, 0]);
    let mut calendar = vec![0; 420];
    calendar.extend(words(&[0]));
    vec![
        ("\u{1}CompObj", [vec![0; 28], names.concat()].concat()),
        ("Props14", vec![0; 16]),
        ("   114/Props", props),
        ("   114/TBkndTask/FixedMeta", meta(tasks, 47, 170)),
        ("   114/TBkndTask/FixedData", records),
        ("   114/TBkndTask/VarMeta", var_meta(&texts)),
        ("   114/TBkndTask/Var2Data", value(&text)),
        ("   114/TBkndCons/FixedMeta", meta(1, 10, 20)),
        ("   114/TBkndCons/FixedData", link),
        ("   114/TBkndCal/FixedMeta", meta(1, 10, 12)),
        ("   114/TBkndCal/FixedData", words(&[1, 0, 0])),
        ("   114/TBkndCal/VarMeta", var_meta(&[[1, 8, 0]])),
        ("   114/TBkndCal/Var2Data", value(&calendar)),
    ]
}

fn read(files: Files, broken: &str) -> Project {
    let files: Vec<_> = files.into_iter().map(|(n, d)| (n.into(), d)).collect();
    open(&compound(&files, broken)).unwrap()
}

#[test]
fn streams_that_can_not_be_read_are_told() {
    let p = read(plan(3, "A name"), "");
    assert_eq!((p.tasks.len(), p.links.len()), (3, 1));
    assert_eq!(p.tasks[2].name, "A name");
    assert_eq!(p.missing, Missing::default());
    // Without the stream there is nothing to miss.
    let mut files = plan(3, "A name");
    files.retain(|f| !f.0.contains("Cons"));
    let p = read(files, "");
    assert_eq!((p.links.len(), p.missing), (0, Missing::default()));
    for broken in [
        "Props14",
        "   114/TBkndTask/VarMeta",
        "   114/TBkndCons/FixedMeta",
        "   114/TBkndCal/FixedMeta",
        "   114/TBkndCal/VarMeta",
    ] {
        assert_eq!(
            read(plan(3, "A name"), broken).missing.values,
            1,
            "{broken}"
        );
    }
    // A stream that is not what it should be.
    let mut files = plan(3, "A name");
    files[7].1[0] = 0;
    assert_eq!(read(files, "").missing.links, 1);
}

#[test]
fn many_tasks_with_the_same_text() {
    let text = "字".repeat(1 << 18);
    let p = read(plan(300, &text), "");
    let names = p.tasks.iter().filter(|t| !t.name.is_empty()).count();
    let notes = p.tasks.iter().filter(|t| !t.notes.is_empty()).count();
    // Half a megabyte each, in 16 MB and eight times the file.
    assert!((32..60).contains(&(names + notes)), "{names} {notes}");
    assert_eq!(names + notes + p.missing.values as usize, 600);
    assert_eq!(p.tasks.len(), 300);
}
