use super::*;

fn req(w: u32, h: u32, s: f64) -> RenderRequest {
    RenderRequest {
        scale_x: s,
        scale_y: s,
        x: 0,
        y: 0,
        width: w,
        height: h,
    }
}

fn px(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

#[test]
fn fills_strokes_gradients_images() {
    let mut p = Page::new("p", (100.0, 100.0));
    p.ops.push(Op::Fill {
        path: Rect::new(0.0, 0.0, 50.0, 50.0).to_path(0.1),
        even_odd: false,
        paint: Paint::Solid([255, 0, 0, 255]),
    });
    p.ops.push(Op::Fill {
        path: Rect::new(50.0, 0.0, 100.0, 50.0).to_path(0.1),
        even_odd: false,
        paint: Paint::Linear {
            start: Point::new(50.0, 0.0),
            end: Point::new(100.0, 0.0),
            stops: vec![
                Stop {
                    offset: 0.0,
                    color: [0, 0, 0, 255],
                },
                Stop {
                    offset: 1.0,
                    color: [255, 255, 255, 255],
                },
            ],
        },
    });
    let img = Arc::new(Image::from_rgba(2, 1, vec![0, 255, 0, 255, 0, 0, 255, 255]).unwrap());
    p.ops.push(Op::Image {
        image: img,
        transform: Affine::translate((0.0, 50.0)) * Affine::scale_non_uniform(25.0, 50.0),
        opacity: 1.0,
    });
    p.ops.push(Op::PushOpacity(0.5));
    p.ops.push(Op::Fill {
        path: Rect::new(50.0, 50.0, 100.0, 100.0).to_path(0.1),
        even_odd: false,
        paint: Paint::Solid([0, 0, 0, 255]),
    });
    p.ops.push(Op::Pop);
    let b = render(&p, req(100, 100, 1.0), &|| false).unwrap();
    assert_eq!(px(&b, 100, 10, 10), [255, 0, 0, 255]);
    let g = px(&b, 100, 75, 10);
    assert!((100..160).contains(&g[0]), "{g:?}");
    assert_eq!(px(&b, 100, 10, 75)[1], 255);
    assert_eq!(px(&b, 100, 40, 75)[2], 255);
    let half = px(&b, 100, 75, 75);
    assert!((120..136).contains(&half[0]), "{half:?}");
    // Region rendering at scale 2: pixel (100, 100) of the scaled page is page (50, 50).
    let r = RenderRequest {
        scale_x: 2.0,
        scale_y: 2.0,
        x: 90,
        y: 10,
        width: 20,
        height: 20,
    };
    let b = render(&p, r, &|| false).unwrap();
    assert_eq!(px(&b, 20, 2, 2), [255, 0, 0, 255]);
    assert!(px(&b, 20, 18, 2)[0] < 30);
}

#[test]
fn clip_and_bounds() {
    let mut p = Page::new("p", (10.0, 10.0));
    p.ops.push(Op::PushClip {
        path: Rect::new(0.0, 0.0, 5.0, 10.0).to_path(0.1),
        even_odd: false,
    });
    p.ops.push(Op::Fill {
        path: Rect::new(0.0, 0.0, 10.0, 10.0).to_path(0.1),
        even_odd: false,
        paint: Paint::BLACK,
    });
    p.ops.push(Op::Pop);
    // An unbalanced pop is ignored.
    p.ops.push(Op::Pop);
    let b = render(&p, req(10, 10, 1.0), &|| false).unwrap();
    assert_eq!(px(&b, 10, 2, 5), [0, 0, 0, 255]);
    assert_eq!(px(&b, 10, 8, 5), [255, 255, 255, 255]);
    let r = content_bounds(&p.ops).unwrap();
    assert_eq!(r, Rect::new(0.0, 0.0, 10.0, 10.0));
    translate_ops(&mut p.ops, kurbo::Vec2::new(1.0, 2.0));
    assert_eq!(
        content_bounds(&p.ops).unwrap(),
        Rect::new(1.0, 2.0, 11.0, 12.0)
    );
    assert!(matches!(
        render(&p, req(0, 10, 1.0), &|| false),
        Err(RenderError::TooLarge(..))
    ));
    assert_eq!(
        render(&p, req(10, 10, 1.0), &|| true),
        Err(RenderError::Cancelled)
    );
}

fn ink_columns(b: &[u8], w: u32, h: u32) -> (u32, u32) {
    let (mut lo, mut hi) = (u32::MAX, 0);
    for y in 0..h {
        for x in 0..w {
            if px(b, w, x, y)[0] < 128 {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
    }
    (lo, hi)
}

#[test]
fn text_wraps_and_aligns() {
    let mut t = TextBlock::new(Affine::translate((10.0, 10.0)), 80.0, 80.0);
    t.paragraphs.push(Paragraph {
        runs: vec![Run::new("Hello wrapping world of text", "Arial", 12.0)],
        align: HAlign::Centre,
        ..Paragraph::default()
    });
    let (glyphs, _) = text::layout(&t);
    let ys: std::collections::BTreeSet<i64> = glyphs.iter().map(|g| g.y.round() as i64).collect();
    assert!(ys.len() >= 2, "wrapped into lines: {ys:?}");
    for g in &glyphs {
        assert!(g.x >= -0.01 && g.x <= 80.0, "{}", g.x);
    }
    let mut p = Page::new("p", (100.0, 100.0));
    p.ops.push(Op::Text(Box::new(t.clone())));
    let b = render(&p, req(100, 100, 1.0), &|| false).unwrap();
    let (lo, hi) = ink_columns(&b, 100, 100);
    assert!(lo >= 10 && hi <= 90, "{lo}..{hi}");
    // Right-aligned, no wrap, anchored at the bottom.
    let mut t2 = t;
    t2.wrap = false;
    t2.valign = VAlign::Bottom;
    t2.paragraphs[0].align = HAlign::Right;
    t2.paragraphs[0].runs[0].text = "Hi".into();
    let (glyphs, _) = text::layout(&t2);
    assert!(glyphs.iter().all(|g| g.x > 60.0 && g.y > 70.0));
}

#[test]
fn vertical_text_runs_down_from_the_right() {
    let mut t = TextBlock::new(Affine::translate((10.0, 10.0)), 40.0, 30.0);
    t.vertical = true;
    t.paragraphs.push(Paragraph {
        runs: vec![Run::new("一二三四，A", "SimSun", 10.0)],
        ..Paragraph::default()
    });
    let mut p = Page::new("p", (100.0, 100.0));
    p.ops.push(Op::Text(Box::new(t.clone())));
    let l = letters(&p);
    // Three to a column; the second column stands to the left of the first. The comma does
    // not begin a line of its own.
    let [a, b, c, d, ..] = l.as_slice() else {
        panic!("{l:?}")
    };
    let middle = |l: &Letter| {
        (
            l.at[0] + (l.along[0] + l.up[0]) / 2.0,
            l.at[1] + (l.along[1] + l.up[1]) / 2.0,
        )
    };
    assert!(middle(a).0 > 35.0 && middle(a).0 < 50.0, "{a:?}");
    assert!((middle(a).0 - middle(b).0).abs() < 0.1 && middle(b).1 > middle(a).1 + 9.0);
    assert!((middle(a).0 - middle(c).0).abs() < 0.1 && middle(d).0 < middle(a).0 - 9.0);
    // Ideographs stand upright, letters lie on their side.
    assert!(a.along[0] > 9.0 && a.along[1].abs() < 0.01 && a.up[1] < -9.0);
    let last = l.last().unwrap();
    assert!(last.c == 'A' && last.along[1] > 1.0 && last.along[0].abs() < 0.01);
    // The comma is still a comma to who searches for it.
    assert_eq!(l[4].c, '，');
    // Its room is in the box, on the right.
    let r = t.extent().unwrap();
    assert!(
        r.x1 > 39.9 && r.x0 > 5.0 && r.y0.abs() < 0.01 && r.y1 <= 30.01,
        "{r:?}"
    );
    // And ink falls there.
    let b = render(&p, req(100, 100, 1.0), &|| false).unwrap();
    let (lo, hi) = ink_columns(&b, 100, 100);
    assert!(lo > 15 && (40..=50).contains(&hi), "{lo}..{hi}");
}

#[test]
fn hex_colours() {
    assert_eq!(hex_color("#fff"), Some([255, 255, 255, 255]));
    assert_eq!(hex_color("#102030"), Some([16, 32, 48, 255]));
    assert_eq!(hex_color("#10203080"), Some([16, 32, 48, 128]));
    assert_eq!(hex_color("red"), None);
}

#[test]
fn soft_masks_and_blends() {
    let fill = |x: (f64, f64), color| Op::Fill {
        path: Rect::new(x.0, 0.0, x.1, 100.0).to_path(0.1),
        even_odd: false,
        paint: Paint::Solid(color),
    };
    let ramp = |from, to| Op::Fill {
        path: Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1),
        even_odd: false,
        paint: Paint::Linear {
            start: Point::new(0.0, 0.0),
            end: Point::new(100.0, 0.0),
            stops: vec![
                Stop {
                    offset: 0.0,
                    color: from,
                },
                Stop {
                    offset: 1.0,
                    color: to,
                },
            ],
        },
    };
    let show = |mask: Mask| {
        let mut p = Page::new("p", (100.0, 100.0));
        p.ops = vec![
            Op::PushMask(Box::new(mask)),
            fill((0.0, 80.0), [0, 0, 0, 255]),
            Op::Pop,
        ];
        let b = render(&p, req(100, 100, 1.0), &|| false).unwrap();
        [10, 40, 70, 90].map(|x| px(&b, 100, x, 50)[0])
    };
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 6);
    // More and more opaque, then the same written as brightness, then the other way round.
    let clear = Mask {
        ops: vec![ramp([255, 255, 255, 0], [255, 255, 255, 255])],
        luminance: false,
        inverted: false,
    };
    let grey = Mask {
        ops: vec![ramp([0, 0, 0, 255], [255, 255, 255, 255])],
        luminance: true,
        ..clear.clone()
    };
    let turned = Mask {
        inverted: true,
        ..grey.clone()
    };
    let a = show(clear);
    assert!(near(a, [229, 152, 75, 255]), "{a:?}");
    let a = show(grey);
    assert!(near(a, [229, 152, 75, 255]), "{a:?}");
    let a = show(turned);
    assert!(near(a, [27, 103, 180, 255]), "{a:?}");

    let mut p = Page::new("p", (100.0, 100.0));
    p.ops = vec![
        fill((0.0, 100.0), [200, 100, 50, 255]),
        Op::PushBlend(Blend::Multiply),
        fill((0.0, 50.0), [128, 128, 128, 255]),
        Op::Pop,
        Op::PushBlend(Blend::Add),
        fill((50.0, 100.0), [30, 30, 30, 255]),
        Op::Pop,
    ];
    let b = render(&p, req(100, 100, 1.0), &|| false).unwrap();
    let [r, g, b2, _] = px(&b, 100, 20, 50);
    assert!(near([r, g, b2, 0], [100, 50, 25, 0]), "{r} {g} {b2}");
    let [r, g, b2, _] = px(&b, 100, 80, 50);
    assert!(near([r, g, b2, 0], [230, 130, 80, 0]), "{r} {g} {b2}");
}

/// What is drawn apart (filters, masks) is only drawn where it is seen: a part of the page
/// looks the same as in the whole page.
#[test]
fn parts_look_like_the_whole() {
    let fill = |x0: f64, y0: f64, x1: f64, y1: f64, c: Rgba| Op::Fill {
        path: Rect::new(x0, y0, x1, y1).to_path(0.1),
        even_odd: false,
        paint: Paint::Solid(c),
    };
    let shadow = |alone: bool, alpha: u8| {
        Op::PushFilter(Filter::Shadow {
            dx: 12.0,
            dy: 5.0,
            blur: 3.0,
            color: [0, 0, 200, alpha],
            alone,
        })
    };
    let mask = |ops: Vec<Op>, inverted: bool| {
        Op::PushMask(Box::new(Mask {
            ops,
            luminance: false,
            inverted,
        }))
    };
    let red = [255, 0, 0, 255];
    let mut p = Page::new("p", (100.0, 100.0));
    p.background = [0; 4];
    p.ops = vec![
        shadow(false, 255),
        fill(10.0, 10.0, 30.0, 30.0, red),
        Op::Pop,
        // A shadow of what itself lies outside the page.
        shadow(true, 255),
        fill(-12.0, 60.0, 0.0, 80.0, red),
        Op::Pop,
        // Nothing but an unseen shadow.
        shadow(true, 0),
        fill(0.0, 0.0, 100.0, 5.0, red),
        Op::Pop,
        mask(vec![fill(50.0, 10.0, 60.0, 90.0, red)], false),
        mask(vec![fill(0.0, 40.0, 100.0, 50.0, red)], true),
        fill(40.0, 20.0, 70.0, 80.0, [0, 160, 0, 255]),
        Op::Pop,
        Op::Pop,
        // The mask is elsewhere: nothing is seen, or all of it.
        mask(vec![fill(0.0, 0.0, 5.0, 5.0, red)], false),
        fill(80.0, 0.0, 90.0, 90.0, red),
        Op::Pop,
        mask(vec![fill(0.0, 0.0, 5.0, 5.0, red)], true),
        fill(92.0, 10.0, 98.0, 90.0, red),
        Op::Pop,
        // Clipped to a place it does not reach.
        Op::PushClip {
            path: Rect::new(75.0, 95.0, 79.0, 99.0).to_path(0.1),
            even_odd: false,
        },
        Op::PushFilter(Filter::Blur { x: 2.0, y: 2.0 }),
        fill(70.0, 10.0, 80.0, 60.0, red),
        Op::Pop,
        Op::Pop,
        // Opacity where there was none paints the whole page.
        Op::PushClip {
            path: Rect::new(0.0, 90.0, 20.0, 100.0).to_path(0.1),
            even_odd: false,
        },
        Op::PushFilter(Filter::Matrix(Box::new({
            let mut m = [0.0; 20];
            (m[4], m[19]) = (1.0, 1.0);
            m
        }))),
        Op::Pop,
        Op::Pop,
    ];
    let whole = render(&p, req(200, 200, 2.0), &|| false).unwrap();
    let at = |x: u32, y: u32| px(&whole, 200, x, y);
    let white = [255; 4];
    assert_eq!(at(40, 40), red);
    let [r, _, b, _] = at(70, 50);
    assert!(r < 20 && b.abs_diff(200) < 9, "{r} {b}");
    assert!(at(10, 144)[0] < 80, "{:?}", at(10, 144));
    assert_eq!([at(100, 4), at(170, 100), at(150, 60)], [white; 3]);
    assert_eq!([at(110, 60), at(110, 90)], [[0, 160, 0, 255], white]);
    assert_eq!([at(190, 100), at(20, 190), at(60, 190)], [red, red, white]);
    let clear = render_clear(&p, req(200, 200, 2.0), &|| false).unwrap();
    assert_eq!(px(&clear, 200, 40, 40), red);
    assert_eq!(px(&clear, 200, 100, 4)[3], 0);
    let [r, _, b, a] = px(&clear, 200, 82, 60);
    assert!(
        r < 6 && b.abs_diff(200) < 6 && (40..230).contains(&a),
        "{r} {b} {a}"
    );
    for (x, y) in [(0, 0), (50, 30), (120, 100), (61, 47)] {
        let part = RenderRequest {
            x,
            y,
            ..req(70, 60, 2.0)
        };
        let part = render(&p, part, &|| false).unwrap();
        for (i, j) in (0..60).flat_map(|j| (0..70).map(move |i| (i, j))) {
            let (a, b) = (px(&part, 70, i, j), at(x + i, y + j));
            let same = a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(same, "{x}+{i} {y}+{j}: {a:?} {b:?}");
        }
    }
}
