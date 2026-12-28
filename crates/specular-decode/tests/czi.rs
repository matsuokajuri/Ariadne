//! Zeiss CZI through the registry: files built here (scenes, slides, stacks, attachments,
//! documents of several files, damage), ZEN's own from SPECULAR_CZI_SAMPLES (pylibCZIrw's
//! test_data), and each corpus file (tools/corpus/fetch-czi.sh; skipped when absent): scenes
//! and associated images as pages, facts (pixel size, channels and their colours, Z) as the
//! oracles give them (tools/corpus/czi-oracle.py), stacks as science planes equal to the
//! oracle's pixels, every level decoded.

#[path = "../../formats/specular-micro/tests/support/czi_writer.rs"]
mod czi_writer;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use czi_writer::{Doc, Tile};
use specular_core::{CancelToken, Source};
use specular_decode::remark::Unshown;
use specular_decode::science::ScienceKind;
use specular_decode::{
    DecodeError, DecodeRequest, Format, PageLabel, Rect, Registry, Session, SlideImage,
};

fn corpus() -> Option<PathBuf> {
    let d = std::env::var_os("SPECULAR_CZI_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/corpus/czi"));
    d.join("expected.tsv").is_file().then_some(d)
}

fn sha(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// expected.tsv by file.
fn expected(dir: &Path) -> BTreeMap<String, Vec<Vec<String>>> {
    let mut m: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
    for l in std::fs::read_to_string(dir.join("expected.tsv"))
        .unwrap()
        .lines()
    {
        let f: Vec<String> = l.split('\t').map(str::to_owned).collect();
        m.entry(f[1].clone()).or_default().push(f);
    }
    m
}

#[test]
fn corpus_opens_through_the_registry() {
    let Some(dir) = corpus() else {
        eprintln!("SKIP: CZI corpus absent: run tools/corpus/fetch-czi.sh");
        return;
    };
    let reg = Registry::new();
    let cancel = CancelToken::new();
    let mut checked = 0;
    for (file, lines) in expected(&dir) {
        let path = dir.join(&file);
        let t0 = Instant::now();
        let s = reg.open(Arc::new(Source::open(&path).unwrap()));
        let s = s.unwrap_or_else(|e| panic!("{file}: {e}"));
        eprintln!(
            "{file}: opened in {:.1} ms, {} pages",
            t0.elapsed().as_secs_f64() * 1e3,
            s.page_count()
        );
        assert_eq!(s.info().format, Format::Czi, "{file}");
        let scenes: Vec<&Vec<String>> = lines.iter().filter(|l| l[0] == "scene").collect();
        let attachments = lines.iter().filter(|l| l[0] == "attach").count() as u32;
        let images = if scenes.len() > 1 {
            scenes.len() as u32
        } else {
            1
        };
        assert_eq!(s.page_count(), images + attachments, "{file}");
        // Facts: microns per pixel.
        let sci = s.science().expect("science summary");
        let scaling = lines.iter().find(|l| l[0] == "scaling").unwrap();
        let x: Option<f64> = scaling[2].split(',').next().unwrap().parse().ok();
        match (sci.pixel.as_ref(), x) {
            (Some(p), Some(x)) => {
                assert!(
                    (p.x.step - x * 1e6).abs() < 1e-9 * x * 1e6,
                    "{file}: {}",
                    p.x.step
                )
            }
            (None, None) => {}
            (p, x) => panic!("{file}: pixel {p:?} vs {x:?}"),
        }
        assert_eq!(sci.vendor.as_deref(), Some("Zeiss"));
        for page in 0..s.page_count() {
            let p = s.open_page(page).unwrap();
            let (w, h) = (p.info().width, p.info().height);
            assert!(w > 0 && h > 0);
            if page >= images {
                assert!(
                    matches!(p.page_label(), Some(PageLabel::Slide(_))),
                    "{file}"
                );
                let r = p.decode(&DecodeRequest::full(1), &cancel).unwrap();
                assert_eq!((r.width, r.height), (w, h));
                continue;
            }
            // The page's scene as the oracle sees it.
            if scenes.len() > 1 {
                let want = &scenes[page as usize][3];
                let v: Vec<u32> = want
                    .split(',')
                    .skip(2)
                    .map(|x| x.parse().unwrap())
                    .collect();
                assert_eq!((w, h), (v[0], v[1]), "{file} page {page}");
                assert!(matches!(
                    p.page_label(),
                    Some(PageLabel::Slide(SlideImage::Other(_)))
                ));
            }
            // Every offered scale decodes to its size; a region at full resolution too.
            for &sc in p.info().scales.iter().take(6) {
                // Whole slides are never decoded at full size (the viewer reads tiles).
                if u64::from(w.div_ceil(sc)) * u64::from(h.div_ceil(sc)) > 1 << 25 {
                    continue;
                }
                let t0 = Instant::now();
                let r = p.decode(&DecodeRequest::full(sc), &cancel).unwrap();
                assert_eq!(
                    (r.width, r.height),
                    (w.div_ceil(sc), h.div_ceil(sc)),
                    "{file} 1/{sc}"
                );
                if sc == 1 || r.width <= 1024 {
                    eprintln!(
                        "  page {page}: 1/{sc} {}×{} in {:.1} ms",
                        r.width,
                        r.height,
                        t0.elapsed().as_secs_f64() * 1e3
                    );
                }
            }
            let req = DecodeRequest {
                region: Some(Rect {
                    x: w / 3,
                    y: h / 3,
                    w: (w / 3).max(1),
                    h: (h / 3).max(1),
                }),
                ..DecodeRequest::full(1)
            };
            let r = p.decode(&req, &cancel).unwrap();
            assert_eq!((r.width, r.height), ((w / 3).max(1), (h / 3).max(1)));
            // Science planes of a stack: the oracle's whole-scene plane at full resolution.
            let sci = p.science().unwrap();
            if sci.raster_only {
                assert_eq!(sci.kind, ScienceKind::Slide);
                continue;
            }
            let scene = if scenes.len() > 1 {
                scenes[page as usize][2].clone()
            } else {
                "-1".into()
            };
            for l in lines.iter().filter(|l| {
                l[0] == "plane"
                    && l[2] == scene
                    && l[7] == "1.0"
                    && l[5] == w.to_string()
                    && l[6] == h.to_string()
            }) {
                let coords: BTreeMap<&str, u32> = l[8]
                    .split(',')
                    .filter_map(|c| c.split_once('='))
                    .map(|(k, v)| (k, v.parse().unwrap()))
                    .collect();
                let pixel: u8 = l[9].parse().unwrap();
                if pixel != 1 {
                    continue;
                }
                let index: Vec<u32> = sci
                    .axes
                    .iter()
                    .map(|a| *coords.get(a.name.as_str()).unwrap_or(&0))
                    .collect();
                let plane = p.nd_plane(&index, &cancel).unwrap().unwrap();
                let bytes: Vec<u8> = plane
                    .values
                    .iter()
                    .flat_map(|v| (*v as u16).to_le_bytes())
                    .collect();
                assert_eq!(sha(&bytes), l[12], "{file} plane {index:?}");
                checked += 1;
            }
            // Channel colours and names from the display settings.
            let chans: Vec<&Vec<String>> = lines.iter().filter(|l| l[0] == "channel").collect();
            if let Some(ca) = sci.channel_axis {
                assert_eq!(sci.axes[ca].len as usize, chans.len(), "{file}");
                if !sci.channel_colours.is_empty() {
                    for (c, l) in sci.channel_colours.iter().zip(&chans) {
                        let tint = l[3].split('|').nth(1).unwrap();
                        let got = format!(
                            "#{:02X}{:02X}{:02X}",
                            (c[0] * 255.0).round() as u8,
                            (c[1] * 255.0).round() as u8,
                            (c[2] * 255.0).round() as u8
                        );
                        assert_eq!(got, tint, "{file}");
                    }
                }
            }
        }
    }
    eprintln!("{checked} science planes equal to the oracle's");
    assert!(checked >= 3, "{checked}");
}

/// A tile of one value, 8 bits a sample.
fn flat(x: i32, y: i32, (w, h): (i32, i32), v: u8, dims: &[(char, i32)]) -> Tile {
    Tile {
        x,
        y,
        size: (w, h),
        dims: dims.to_vec(),
        data: vec![v; (w * h) as usize],
        ..Tile::default()
    }
}

/// Every pixel of a colour tile the same blue, green and red.
fn bgr(t: Tile, p: [u8; 3]) -> Tile {
    Tile {
        pixel: 3,
        data: p.repeat(t.data.len()),
        ..t
    }
}

fn open(f: Vec<u8>) -> Result<Arc<dyn Session>, DecodeError> {
    Registry::new().open(Arc::new(Source::from_vec("a.czi", f)))
}

fn pixel(s: &dyn Session, scale: u32, x: usize, y: usize) -> [u8; 4] {
    let r = s.decode(&DecodeRequest::full(scale), &CancelToken::new());
    let p = &r.unwrap().planes[0];
    p.data[y * p.stride + x * 4..][..4].try_into().unwrap()
}

const METADATA: &str = r##"<Information><Image><Dimensions><Channels>
    <Channel Id="Channel:0" Name="DAPI"/><Channel Id="Channel:1" Name="GFP"/>
    </Channels></Dimensions></Image></Information>
    <Scaling><Items><Distance Id="X"><Value>5E-07</Value></Distance>
    <Distance Id="Y"><Value>5E-07</Value></Distance>
    <Distance Id="Z"><Value>2E-06</Value></Distance></Items></Scaling>
    <DisplaySetting><Channels>
    <Channel Id="Channel:0"><Color>#FF0000FF</Color><High>0.8</High></Channel>
    <Channel Id="Channel:1"><Color>#FF00FF00</Color><Low>0.2</Low></Channel>
    </Channels></DisplaySetting>"##;

#[test]
fn a_slide_of_two_scenes_with_its_attachments() {
    let mut d = Doc::default();
    for (s, x, w) in [(0, -50, 5000), (1, 6000, 60)] {
        for (c, v) in [(0, 102), (1, 153)] {
            let dims = [('C', c), ('S', s), ('M', 0)];
            d.tiles.push(flat(x, 10, (w, 4000), v, &dims));
        }
    }
    // A level of the first scene, with other values.
    for (c, v) in [(0, 204), (1, 51)] {
        d.tiles.push(Tile {
            stored: Some((1250, 1000)),
            ..flat(-50, 10, (5000, 4000), v, &[('C', c), ('S', 0)])
        });
        let t = d.tiles.last_mut().unwrap();
        t.data.truncate(1250 * 1000);
    }
    d.metadata = METADATA.into();
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 90)
        .encode(&[200; 40 * 30], 40, 30, jpeg_encoder::ColorType::Luma)
        .unwrap();
    let label = Doc {
        tiles: vec![bgr(flat(7, 7, (30, 20), 0, &[('C', 0)]), [10, 20, 30])],
        ..Doc::default()
    };
    d.attachments = [
        ("TimeStamps", "CZTIMS", vec![0; 16]),
        ("Thumbnail", "JPG", jpeg),
        ("Label", "CZI", label.write()),
        ("Notes", "TXT", b"hello".to_vec()),
    ]
    .map(|(name, kind, b)| (name.to_owned(), kind.to_owned(), b))
    .into();

    let s = open(d.write()).unwrap();
    assert_eq!(s.info().format, Format::Czi);
    assert_eq!((s.info().width, s.info().height), (5000, 4000));
    assert_eq!(s.unshown(), [Unshown::Attachment("Notes".into())]);
    let labels: Vec<_> = (0..s.page_count())
        .map(|p| s.open_page(p).unwrap().page_label())
        .collect();
    let other = |n: &str| Some(PageLabel::Slide(SlideImage::Other(n.into())));
    assert_eq!(
        labels,
        [
            other("Scene 1"),
            other("Scene 2"),
            Some(PageLabel::Slide(SlideImage::Label)),
            Some(PageLabel::Slide(SlideImage::Thumbnail)),
        ]
    );
    let sci = s.science().unwrap();
    assert_eq!((sci.kind, sci.raster_only), (ScienceKind::Slide, true));
    assert_eq!(sci.levels, [(5000, 4000), (1250, 1000)]);
    assert!((sci.pixel.as_ref().unwrap().x.step - 0.5).abs() < 1e-9);
    // 102 of 0..204 in blue, 153 of 51..255 in green; the level likewise.
    assert_eq!(pixel(&*s, 2, 100, 100), [0, 128, 128, 255]);
    assert_eq!(pixel(&*s, 4, 100, 100), [0, 0, 255, 255]);
    // The second scene is a stack of two channels.
    let s = s.open_page(1).unwrap();
    assert_eq!((s.info().width, s.info().height), (60, 4000));
    let sci = s.science().unwrap();
    assert!(!sci.raster_only);
    assert_eq!(sci.axes[0].labels, ["DAPI", "GFP"]);
    assert_eq!(sci.channel_colours, [[0., 0., 1.], [0., 1., 0.]]);
    assert_eq!(sci.display_ranges, [(0., 204.), (51., 255.)]);
    // Label and thumbnail; the thumbnail is the preview too.
    let label = s.open_page(2).unwrap();
    assert_eq!((label.info().width, label.info().height), (30, 20));
    assert_eq!(pixel(&*label, 1, 29, 19), [30, 20, 10, 255]);
    let preview = s.decode_preview().unwrap().unwrap();
    assert_eq!((preview.width, preview.height), (40, 30));
}

#[test]
fn stacks_have_an_axis_for_every_dimension() {
    let mut d = Doc {
        metadata: METADATA.into(),
        ..Doc::default()
    };
    // The last phase of the second channel was not recorded.
    let all = (0..2 * 3 * 2).map(|i| (i / 6, i / 2 % 3, i % 2));
    for (c, z, h) in all.filter(|p| *p != (1, 2, 1)) {
        let v = (c * 100 + z * 10 + h) as u8;
        let dims = [('Z', z), ('C', c), ('H', h + 4), ('B', 0)];
        d.tiles.push(flat(0, 0, (6, 5), v, &dims));
    }
    let s = open(d.write()).unwrap();
    assert_eq!((s.page_count(), s.page_label()), (1, None));
    let sci = s.science().unwrap();
    assert_eq!(sci.kind, ScienceKind::Microscopy);
    let axes: Vec<_> = sci.axes.iter().map(|a| (&a.name[..], a.len)).collect();
    assert_eq!(axes, [("C", 2), ("Z", 3), ("Phase", 2)]);
    assert!((sci.axes[1].linear.unwrap().step - 2.0).abs() < 1e-9);
    let cancel = CancelToken::new();
    for (c, z, h) in [(0, 0, 0), (0, 2, 1), (1, 1, 0), (1, 0, 1)] {
        let p = s.nd_plane(&[c, z, h], &cancel).unwrap().unwrap();
        assert_eq!(p.values, [(c * 100 + z * 10 + h) as f32; 30]);
    }
    let gap = s.nd_plane(&[1, 2, 1], &cancel).unwrap().unwrap();
    assert!(gap.values.iter().all(|v| v.is_nan()));
    assert!(s.nd_plane(&[0, 3, 0], &cancel).unwrap().is_err());

    // A colour stack's channels are its red, green and blue.
    let z = |z, p| bgr(flat(0, 0, (4, 4), 0, &[('Z', z), ('C', 0)]), p);
    let s = open(
        Doc {
            tiles: vec![z(0, [1, 2, 3]), z(1, [4, 5, 6])],
            ..Doc::default()
        }
        .write(),
    )
    .unwrap();
    let sci = s.science().unwrap();
    assert_eq!(sci.axes[0].labels, ["R", "G", "B"]);
    for (index, v) in [([0, 0], 3.), ([2, 0], 1.), ([1, 1], 5.)] {
        let p = s.nd_plane(&index, &cancel).unwrap().unwrap();
        assert_eq!(p.values, [v; 16]);
    }
    assert_eq!(pixel(&*s, 1, 0, 0), [3, 2, 1, 255]);
}

#[test]
fn further_files_beside_the_first() {
    let part = |n: i32| Doc {
        tiles: vec![Tile {
            part: n,
            ..flat(n * 4, 0, (4, 4), 50 + n as u8, &[])
        }],
        id: 10 + n as u8,
        primary: 10,
        part: n,
        ..Doc::default()
    };
    let (second, places) = part(1).write_with(&[]);
    let listed = (part(1).tiles[0].clone(), places[0]);
    let main = part(0).write_with(&[listed]).0;
    let dir = std::env::temp_dir().join(format!("specular-czi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("scan.czi");
    std::fs::write(&path, &main).unwrap();
    // The width (with the place of what is missing), what is said to be lost, and whether the
    // picture says so.
    let open = || {
        let s = Registry::new().open(Arc::new(Source::open(&path).unwrap()));
        let s = s.unwrap();
        let r = s.decode(&DecodeRequest::full(1), &CancelToken::new());
        (s.info().width, s.unshown(), r.unwrap().truncated)
    };
    // A copy of the file itself is no part of it.
    std::fs::write(dir.join("scan (1).czi"), &main).unwrap();
    assert_eq!(open(), (8, vec![Unshown::Damaged(1)], true));
    std::fs::write(dir.join("scan(1).czi"), &second).unwrap();
    assert_eq!(open(), (8, vec![], false));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn damaged_files_never_panic() {
    let mut d = Doc {
        metadata: METADATA.into(),
        ..Doc::default()
    };
    for (s, c, z) in [(0, 0, 0), (0, 1, 1), (1, 0, 0)] {
        let dims = [('S', s), ('C', c), ('Z', z)];
        d.tiles.push(flat(s * 50, 0, (40, 40), 9, &dims));
    }
    let label = Doc {
        tiles: vec![flat(0, 0, (30, 20), 0, &[])],
        ..Doc::default()
    };
    d.attachments = vec![("Label".into(), "CZI".into(), label.write())];
    let good = d.write();
    let cancel = CancelToken::new();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut noise = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize % n
    };
    for i in 0..600 {
        let mut f = good.clone();
        if i < 200 {
            f.truncate(good.len() * i / 200);
        } else {
            for _ in 0..1 + noise(5) {
                let at = noise(f.len());
                f[at] = noise(256) as u8;
            }
        }
        let Ok(s) = open(f) else { continue };
        s.unshown();
        for page in 0..s.page_count().min(4) {
            let Ok(p) = s.open_page(page) else { continue };
            let scale = *p.info().scales.last().unwrap();
            let _ = p.decode(&DecodeRequest::full(scale), &cancel);
            let region = Some(Rect {
                x: 0,
                y: 0,
                w: 16.min(p.info().width),
                h: 16.min(p.info().height),
            });
            let part = DecodeRequest {
                region,
                ..DecodeRequest::full(1)
            };
            let _ = p.decode(&part, &cancel);
            let _ = p.nd_plane(&[1, 1], &cancel);
        }
    }
}

/// ZEN's files; the sums are of what numpy reads from the raw tiles.
#[test]
fn samples() {
    let Some(dir) = std::env::var_os("SPECULAR_CZI_SAMPLES").map(PathBuf::from) else {
        return;
    };
    let cancel = CancelToken::new();
    let open = |name: &str| {
        let s = Registry::new().open(Arc::new(Source::open(dir.join(name)).unwrap()));
        let s = s.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((s.info().width, s.info().height), (256, 256));
        // The picture and its thumbnail.
        assert_eq!((s.page_count(), s.unshown()), (2, vec![]));
        let sci = s.science().unwrap();
        assert_eq!(
            sci.detector.as_deref(),
            Some("EC Plan-Neofluar 10x/0.30 M27")
        );
        assert_eq!(sci.magnification, Some(10.0));
        s
    };
    let s = open("c1_bgr24.czi");
    let r = s.decode(&DecodeRequest::full(1), &cancel).unwrap();
    let rgb = r.planes[0].data.chunks_exact(4).flat_map(|p| &p[..3]);
    assert_eq!(rgb.map(|v| u64::from(*v)).sum::<u64>(), 6_871_122);
    for name in ["c1_gray8.czi", "c1_gray16.czi"] {
        let r = open(name).decode(&DecodeRequest::full(1), &cancel).unwrap();
        assert!(r.planes[0].data.chunks_exact(4).any(|p| p[..3] != [0; 3]));
    }
    let s = open("c2_gray8_t3_z5.czi");
    let axes = &s.science().unwrap().axes;
    let axes: Vec<_> = axes.iter().map(|a| (&a.name[..], a.len)).collect();
    assert_eq!(axes, [("C", 2), ("Z", 5), ("T", 3)]);
    let p = s.nd_plane(&[1, 4, 2], &cancel).unwrap().unwrap();
    assert_eq!(
        p.values.iter().map(|v| f64::from(*v)).sum::<f64>(),
        2_290_374.0
    );
}
