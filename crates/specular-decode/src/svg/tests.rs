//! Goldens for text (bundled fonts only, so the render does not depend on the machine) and for
//! embedded rasters. `SPECULAR_BLESS=1` rewrites them.

use super::*;

fn open(xml: &str, set: FontSet) -> Arc<dyn Session> {
    open_svg(
        Arc::new(Source::from_vec("t.svg", xml.as_bytes().to_vec())),
        set,
    )
    .unwrap()
}

fn open_bytes(data: Vec<u8>) -> Arc<dyn Session> {
    open_svg(
        Arc::new(Source::from_vec("t.svg", data)),
        FontSet::BundledOnly,
    )
    .unwrap()
}

/// SVGs in the encodings editors leave behind, declared or not.
#[test]
fn older_encodings() {
    let doc = |head: &str| {
        format!(
            r##"{head}<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><title>国标编码的说明文字</title><rect id="矩形" width="8" height="8" fill="#0a0"/></svg>"##
        )
    };
    let declared = doc(r#"<?xml version="1.0" encoding="GB2312"?>"#);
    let wide = doc(r#"<?xml version="1.0" encoding="UTF-16"?>"#);
    let mut utf16 = vec![0xff, 0xfe];
    utf16.extend(wide.encode_utf16().flat_map(u16::to_le_bytes));
    for data in [
        encoding_rs::GBK.encode(&declared).0.into_owned(),
        encoding_rs::GBK.encode(&doc("")).0.into_owned(),
        utf16,
    ] {
        let s = open_bytes(data);
        assert_eq!(px(&render(s.as_ref(), 1), 4, 4), [0, 170, 0, 255]);
    }
}

/// What moves is played, and its still picture is the one after everything has come in.
#[test]
fn animations_play() {
    let doc = |body: &str| {
        let xml = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">{body}</svg>"#
        );
        open(&xml, FontSet::BundledOnly)
    };
    let s = doc("<rect width='20' height='10' fill='red'/><script>go()</script>");
    assert!(s.animation().is_none());
    assert!(s.info().coding.contains("script not run"));
    let s = doc(
        "<style>@keyframes in { from { opacity: 0 } to { opacity: 1 } }
         rect { animation: in 1s linear }</style><rect width='20' height='10' fill='red'/>",
    );
    assert!(s.animation().is_some());
    assert_eq!(px(&render(s.as_ref(), 1), 5, 5), [255, 0, 0, 255]);
    let mut frames = s.frames(1).unwrap();
    let mut seen = Vec::new();
    let mut length = Duration::ZERO;
    while let Some(f) = frames.next_frame(&CancelToken::new()) {
        let f = f.unwrap();
        length += f.delay;
        seen.push(px(&f.raster, 5, 5)[3]);
    }
    assert_eq!((seen[0], seen.last()), (0, Some(&255)));
    assert!(seen.is_sorted(), "{seen:?}");
    let ms = length.as_millis();
    assert!((1000..=1100).contains(&ms), "{ms} ms");
}

/// A stroke that keeps its width whatever the scale, also when stretched one way only.
#[test]
fn strokes_that_do_not_scale() {
    let s = open(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 10 100" preserveAspectRatio="none">
        <path d="M5 0V60" stroke="red" stroke-width="4" vector-effect="non-scaling-stroke"/>
        <path d="M0 80H10" stroke="red" stroke-width="4" vector-effect="non-scaling-stroke"/></svg>"#,
        FontSet::BundledOnly,
    );
    let r = render(s.as_ref(), 1);
    // Drawings are drawn larger than they say.
    let k = r.width / 100;
    let red = |x, y| px(&r, x, y)[3] == 255;
    let across = (0..r.width).filter(|x| red(*x, 30 * k)).count();
    let down = (70 * k..90 * k).filter(|y| red(20 * k, *y)).count();
    assert_eq!((across as u32, down as u32), (4 * k, 4 * k));
}

/// Bold and slanted text in a font that has neither (one that comes with Windows, as the
/// bundled ones have every weight), and text that runs from the right.
#[test]
fn made_up_faces_and_direction() {
    let draw = |set: FontSet, family: &str, attrs: &str| {
        let s = open(
            &format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="30"><text x="40" y="24" font-size="24" font-family="{family}" {attrs}>lH</text></svg>"#
            ),
            set,
        );
        let r = render(s.as_ref(), 1);
        let k = r.width / 80;
        let dark = |x: u32, y: u32| u32::from(px(&r, x * k, y * k)[3]);
        let sum = |top: u32| -> u32 {
            let all = (top..top + 10).flat_map(|y| (0..80).map(move |x| (x, y)));
            all.map(|(x, y)| dark(x, y) * x).sum::<u32>()
        };
        let ink: u32 = (0..30).flat_map(|y| (0..80).map(move |x| dark(x, y))).sum();
        let left = (0..80).find(|x| (0..30).any(|y| dark(*x, y) > 60)).unwrap();
        // How far right the upper half is of the lower one.
        (ink, left, i64::from(sum(5)) - i64::from(sum(15)))
    };
    let own = specular_theme::fonts::UI_FAMILY;
    assert!(draw(FontSet::BundledOnly, own, "").1 >= 40);
    assert!(draw(FontSet::BundledOnly, own, "direction='rtl'").1 < 20);
    let name = "Segoe UI Symbol";
    let there = fonts(FontSet::System)
        .db
        .faces()
        .any(|f| f.families[0].0 == name);
    if there {
        let plain = draw(FontSet::System, name, "");
        let heavy = draw(FontSet::System, name, "font-weight='700'");
        let slanted = draw(FontSet::System, name, "font-style='italic'");
        assert!(heavy.0 > plain.0 * 11 / 10, "{plain:?} {heavy:?}");
        assert!(slanted.2 > plain.2, "{plain:?} {slanted:?}");
    }
}

fn render(s: &dyn Session, scale: u32) -> Raster {
    s.decode(&DecodeRequest::full(scale), &CancelToken::new())
        .unwrap()
}

fn px(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let p = &r.planes[0];
    let i = y as usize * p.stride + x as usize * 4;
    p.data[i..i + 4].try_into().unwrap()
}

/// Compares with `tests/svg_goldens/<name>.png`: at most 1 in 2000 pixels may differ by more
/// than 16 in a channel (rasteriser and font-hinting noise).
fn golden(name: &str, r: &Raster) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/svg_goldens")
        .join(format!("{name}.png"));
    let (w, h, got) = to_rgba8(r.clone()).unwrap();
    if std::env::var_os("SPECULAR_BLESS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let png = specular_png::encode(w, h, specular_png::ColorType::Rgba, &got).unwrap();
        std::fs::write(&path, png).unwrap();
        return;
    }
    let want = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (bless with SPECULAR_BLESS=1)", path.display()));
    let (ww, wh, want) = decode_rgba(&want).unwrap();
    assert_eq!((w, h), (ww, wh), "{name}: size");
    let bad = got
        .chunks_exact(4)
        .zip(want.chunks_exact(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 16))
        .count();
    assert!(
        bad * 2000 <= (w * h) as usize,
        "{name}: {bad} of {} pixels differ",
        w * h
    );
}

fn base64(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            s.push(if i <= c.len() {
                A[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    s
}

#[test]
fn text_golden() {
    let xml = r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="72" viewBox="0 0 240 72">
  <text x="8" y="40" font-family="sans-serif" font-size="36" fill="#1a1a1a">Specular</text>
  <text x="8" y="64" font-size="16" fill="#c00000">Serif? שלום · Ωμέγα</text>
</svg>"##;
    assert!(needs_fonts(xml.as_bytes()));
    let s = open(xml, FontSet::BundledOnly);
    assert!(s.info().coding.contains("text"), "{}", s.info().coding);
    let r = render(s.as_ref(), 4);
    let inked = r.planes[0]
        .data
        .chunks_exact(4)
        .filter(|p| p[3] > 128)
        .count();
    assert!(inked > 500, "text drawn: {inked} px");
    golden("text", &r);
}

#[test]
fn data_png_golden_and_cache() {
    // 4×4: opaque red/blue checks, a half-transparent green row, a transparent pixel.
    let mut rgba = Vec::new();
    for y in 0..4u32 {
        for x in 0..4u32 {
            rgba.extend_from_slice(&match (x, y) {
                (3, 3) => [0, 0, 0, 0],
                (_, 3) => [0, 255, 0, 128],
                _ if (x + y) % 2 == 0 => [255, 0, 0, 255],
                _ => [0, 0, 255, 255],
            });
        }
    }
    let png = specular_png::encode(4, 4, specular_png::ColorType::Rgba, &rgba).unwrap();
    let xml = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="64" height="64">
  <rect x="0" y="32" width="64" height="32" fill="#ffff00"/>
  <image x="0" y="0" width="64" height="64" image-rendering="optimizeSpeed" xlink:href="data:image/png;base64,{}"/>
</svg>"##,
        base64(&png)
    );
    let s = open(&xml, FontSet::BundledOnly);
    assert!(!s.info().coding.contains("text"));
    let r = render(s.as_ref(), 8);
    assert_eq!((r.width, r.height), (128, 128));
    assert_eq!(px(&r, 8, 8), [255, 0, 0, 255]);
    assert_eq!(px(&r, 40, 8), [0, 0, 255, 255]);
    // Half-transparent green over yellow.
    let g = px(&r, 8, 120);
    assert!(
        g[0].abs_diff(127) <= 2 && g[1] == 255 && g[2] == 0 && g[3] == 255,
        "{g:?}"
    );
    assert_eq!(px(&r, 120, 120), [255, 255, 0, 255]);
    golden("data-png", &r);

    // Decoded once per session, kept for later renders, dropped by a trim.
    assert_eq!(s.memory_bytes(), 4 * 4 * 4);
    let _ = render(s.as_ref(), 4);
    assert_eq!(s.memory_bytes(), 4 * 4 * 4);
    assert_eq!(s.trim_memory(), 64);
    assert_eq!(s.memory_bytes(), 0);
    assert_eq!(px(&render(s.as_ref(), 8), 8, 8), [255, 0, 0, 255]);
}

/// Open + render times: a text-less SVG through the old path (usvg with default options) and
/// the new one, then the first and second opens of an SVG with text (the first loads the
/// system fonts). Run alone, so the font database is cold:
/// `cargo test -p specular-decode --lib svg::tests::timings -- --ignored --nocapture`, with
/// `SPECULAR_SVG_BENCH_TEXT=<file.svg>` for the text SVG.
#[test]
#[ignore]
fn timings() {
    let best = |f: &mut dyn FnMut()| {
        (0..7)
            .map(|_| {
                let t = std::time::Instant::now();
                f();
                t.elapsed().as_secs_f64() * 1e3
            })
            .fold(f64::MAX, f64::min)
    };
    let mut plain = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600"><style>.k{stroke:#123}</style>"#,
    );
    for i in 0..4000u32 {
        let (x, y) = (i % 80 * 10, i / 80 * 12);
        plain.push_str(&format!(
            r##"<path class="k" d="M{x} {y} l8 0 l-4 9 z" fill="#{:06x}"/>"##,
            i.wrapping_mul(2654435761) & 0xffffff
        ));
    }
    plain.push_str("</svg>");
    let old = best(&mut || {
        let tree = usvg::Tree::from_data(plain.as_bytes(), &usvg::Options::default()).unwrap();
        let mut pm = tiny_skia::Pixmap::new(400, 300).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(0.5, 0.5),
            &mut pm.as_mut(),
        );
    });
    let new = best(&mut || {
        let s = open(&plain, FontSet::System);
        assert!(!s.info().coding.contains("text"));
        let _ = render(s.as_ref(), 4);
    });
    let scan = best(&mut || {
        assert!(
            !needs_fonts(plain.as_bytes())
                && specular_svgstyle::Document::read(&plain, &[]).is_none()
        );
    });
    eprintln!(
        "text-less SVG ({} KB, 4000 paths), open + render 400×300: old path {old:.2} ms, new {new:.2} ms (pre-scans {scan:.3} ms)",
        plain.len() / 1024
    );
    let small = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="40"><text x="4" y="30" font-size="24">Hello, world</text></svg>"#;
    let t = std::time::Instant::now();
    let s = open(small, FontSet::System);
    let first = t.elapsed().as_secs_f64() * 1e3;
    let _ = render(s.as_ref(), 1);
    let later = best(&mut || {
        let _ = render(open(small, FontSet::System).as_ref(), 1);
    });
    eprintln!(
        "small text SVG: first open {first:.1} ms (builds the font database: {} faces), later open + render {later:.2} ms",
        fonts(FontSet::System).db.len()
    );
    if let Some(path) = std::env::var_os("SPECULAR_SVG_BENCH_TEXT") {
        let src = Arc::new(Source::open(&path).unwrap());
        let t = std::time::Instant::now();
        let s = open_svg(src.clone(), FontSet::System).unwrap();
        let first = t.elapsed().as_secs_f64() * 1e3;
        let t = std::time::Instant::now();
        let _ = render(s.as_ref(), 8);
        let render_ms = t.elapsed().as_secs_f64() * 1e3;
        let second = best(&mut || {
            let _ = open_svg(src.clone(), FontSet::System).unwrap();
        });
        eprintln!(
            "text SVG {} ({} KB): first open {first:.1} ms (system fonts loaded), later opens {second:.1} ms, render at 1/8 {render_ms:.1} ms; {} faces",
            Path::new(&path).display(),
            src.len() / 1024,
            fonts(FontSet::System).db.len()
        );
    }
}

#[test]
fn font_detection() {
    assert!(!needs_fonts(
        br#"<svg><rect class="text-x" id="text"/></svg>"#
    ));
    assert!(!needs_fonts(
        br#"<svg><style>.text{fill:red}</style></svg>"#
    ));
    assert!(needs_fonts(br#"<svg><text>a</text></svg>"#));
    assert!(needs_fonts(
        br#"<svg:svg><svg:text x="1">a</svg:text></svg:svg>"#
    ));
    assert!(needs_fonts(br#"<svg><text/></svg>"#));
    assert!(needs_fonts(
        br#"<svg><image href="data:image/svg+xml;base64,AA"/></svg>"#
    ));
    assert!(needs_fonts(br#"<svg><image href="b.svg"/></svg>"#));
}

#[test]
fn references() {
    for refused in [
        "http://example.com/a.png",
        "https://example.com/a.png",
        "file:///etc/passwd",
        "//example.com/a.png",
        "/etc/passwd",
        "../a.png",
        "sub/../../a.png",
        "a%2F..%2F..%2Fb.png",
        "C:\\a.png",
        "",
    ] {
        assert!(local_reference(refused).is_none(), "{refused}");
    }
    assert_eq!(
        local_reference("sub/my%20pic.png?v=2#frag"),
        Some(PathBuf::from("sub/my pic.png"))
    );
    assert_eq!(local_reference("./a.png"), Some(PathBuf::from("./a.png")));
}

fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// SVG `data:` images nested 80 deep (gzip'd) stop at
/// [`MAX_NESTED_SVG`]: on a small stack the file opens instead of overflowing it.
#[test]
fn nested_svg_images_stop() {
    let mut svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>"#.to_owned();
    for _ in 0..80 {
        svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><image width="8" height="8" href="data:image/svg+xml;base64,{}"/></svg>"#,
            base64(&gzip(svg.as_bytes()))
        );
    }
    assert!(svg.len() < 4_000_000, "{}", svg.len());
    specular_thread::on_stack(256 << 10, || {
        let s = open(&svg, FontSet::BundledOnly);
        render(s.as_ref(), 1);
    });
}

/// usvg refuses elements nested deeper than 1024 itself; its converter and resvg's renderer
/// recurse once per level below that, which must fit a decode thread's 2 MiB stack.
#[test]
fn deeply_nested_groups_fit_the_stack() {
    let svg = |depth: usize| {
        let mut s = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">"#.to_owned();
        s.push_str(&r#"<g opacity="0.9">"#.repeat(depth));
        s.push_str(r#"<rect width="8" height="8" fill="red"/>"#);
        s.push_str(&"</g>".repeat(depth));
        s.push_str("</svg>");
        s
    };
    specular_thread::on_stack(2 << 20, || {
        let open = |depth| {
            open_svg(
                Arc::new(Source::from_vec("t.svg", svg(depth).into_bytes())),
                FontSet::BundledOnly,
            )
        };
        if let Ok(s) = open(1000) {
            let _ = s.decode(&DecodeRequest::full(1), &CancelToken::new());
        }
        assert!(open(100_000).is_err());
    });
}

/// `@font-face` with a `data:` font: text in the rule's family draws exactly as with the
/// font's own family name, and not as the fallback face does without the rule.
#[test]
fn font_face_data_url() {
    // The bundled face least like the default (the last one listed).
    let fonts = specular_theme::fonts::all();
    let data = fonts[fonts.len() - 1];
    let mut db = fontdb::Database::new();
    db.load_font_data(data.to_vec());
    let real = db.faces().next().unwrap().families[0].0.clone();
    let doc = |rule: bool, family: &str| {
        let style = if rule {
            format!(
                "<style>@font-face {{ font-family: 'Zed Face'; src: url(\"data:font/ttf;base64,{}\") format('truetype'); }}</style>",
                base64(data)
            )
        } else {
            String::new()
        };
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="60">{style}<text x="4" y="44" font-family="{family}" font-size="36">Wy0Ag</text></svg>"##
        )
    };
    let draw = |xml: String| {
        let s = open(&xml, FontSet::BundledOnly);
        (
            s.info().coding.clone(),
            render(s.as_ref(), 1).planes[0].data.clone(),
        )
    };
    let (coding, with_rule) = draw(doc(true, "Zed Face"));
    assert!(coding.contains("embedded fonts"), "{coding}");
    let (_, by_name) = draw(doc(false, &real));
    let (_, fallback) = draw(doc(false, "Zed Face"));
    assert_eq!(with_rule, by_name, "the @font-face face is the font's own");
    assert_ne!(with_rule, fallback, "without the rule another face draws");
}

/// Another font takes over only the letters the text's own can't show, and an accent written
/// after its letter makes one glyph with it. Georgia has "ê" and "´" but no "ế".
#[cfg(windows)]
#[test]
fn borrows_single_letters() {
    let f = fonts(FontSet::System);
    let mut opt = usvg::Options {
        fontdb: f.db.clone(),
        ..Default::default()
    };
    opt.font_resolver.select_fallback = crate::svg_fonts::fallback();
    let draw = |text: &str| -> Vec<(String, String)> {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="40"><text y="30" font-family="Georgia">{text}</text></svg>"#
        );
        let tree = usvg::Tree::from_data(svg.as_bytes(), &opt).unwrap();
        let mut out = Vec::new();
        for node in tree.root().children() {
            let usvg::Node::Text(t) = node else { continue };
            for g in t.layouted().iter().flat_map(|s| &s.positioned_glyphs) {
                let face = tree.fontdb().face(g.font).unwrap();
                out.push((g.text.clone(), face.families[0].0.clone()));
            }
        }
        out
    };
    let whole = draw("Tiếng");
    if whole[0].1 != "Georgia" {
        return; // not installed here
    }
    let mine: Vec<bool> = whole.iter().map(|g| g.1 == "Georgia").collect();
    assert_eq!(mine, [true, true, false, true, true], "{whole:?}");
    let apart = draw("Tie\u{302}\u{301}ng");
    assert_eq!(apart.len(), 5, "{apart:?}");
    assert_eq!(apart[2].1, whole[2].1);
}

/// Lossy WebP comes as brightness and colour apart.
#[test]
fn yuv_pictures_become_rgba() {
    use specular_core::{RasterPlane, YuvEncoding};
    let plane = |w: u32, h: u32, div: u8, v: u8| RasterPlane {
        width: w,
        height: h,
        stride: w as usize,
        data: vec![v; (w * h) as usize],
        h_div: div,
        v_div: div,
    };
    let r = Raster {
        width: 4,
        height: 2,
        origin: (0, 0),
        scale: 1,
        layout: PixelLayout::Yuv(YuvEncoding {
            matrix: specular_core::YuvMatrix::Bt601,
            full_range: true,
            bits: 8,
            cosited_x: false,
            cosited_y: false,
            bottom_y: false,
            right_x: false,
            alpha: false,
            colour: specular_core::HdrEncoding::SRGB,
        }),
        planes: vec![plane(4, 2, 1, 76), plane(2, 1, 2, 85), plane(2, 1, 2, 255)],
        truncated: false,
    };
    let (w, h, px) = to_rgba8(r).unwrap();
    assert_eq!((w, h, px.len()), (4, 2, 32));
    assert!(
        px[0] > 240 && px[1] < 15 && px[2] < 15 && px[3] == 255,
        "{:?}",
        &px[..4]
    );
}
