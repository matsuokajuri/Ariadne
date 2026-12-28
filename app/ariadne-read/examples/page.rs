//! 把文件的某几页画成 PNG，检查排版用：`page 文件 输出前缀 [页码…]`（从 1 数，默认第 1 页）。
//! 会动的图片用 `@毫秒` 画打开后那一刻的样子。

use std::sync::Arc;
use std::time::{Duration, Instant};

use specular_core::{CancelToken, Raster, Source};
use specular_decode::{DecodeRequest, Session};

fn main() {
    // 环境变量 SPECULAR_LOG 说记到多细。
    specular_log::init(None);
    ariadne_read::install();
    let mut args = std::env::args().skip(1);
    let (Some(file), Some(out)) = (args.next(), args.next()) else {
        eprintln!("page 文件 输出前缀 [页码…]");
        return;
    };
    let args: Vec<String> = args.collect();
    let moment = args.iter().find_map(|a| a.strip_prefix('@')?.parse().ok());
    let mut pages: Vec<u32> = args.iter().filter_map(|a| a.parse().ok()).collect();
    if pages.is_empty() {
        pages.push(1);
    }
    let source = Arc::new(Source::open(&file).expect("读不到文件"));
    let t = Instant::now();
    let session = match ariadne_read::open(source) {
        Ok(s) => s,
        Err(e) => {
            println!("{file}\n  {}", ariadne_read::explain(&e));
            return ariadne_read::tidy();
        }
    };
    println!(
        "{file}\n  打开 {} 毫秒，{} 页，{} × {}，{}，目录 {} 条",
        t.elapsed().as_millis(),
        session.page_count(),
        session.info().width,
        session.info().height,
        session.info().coding,
        session.contents().map_or(0, |c| c.len()),
    );
    for m in ariadne_read::missing(&*session, false) {
        println!("  {m}");
    }
    for n in pages {
        let t = Instant::now();
        let page: Arc<dyn Session> = if n - 1 == session.page_index() {
            Arc::clone(&session)
        } else {
            session
                .open_page((n - 1).min(session.page_count().max(1) - 1))
                .expect("没有这一页")
        };
        let mut scale = 1;
        while page.info().width.max(page.info().height) / scale > 1700 {
            scale *= 2;
        }
        let moving = moment.filter(|_| page.animation().is_some());
        let r = match moving {
            Some(ms) => frame_at(&*page, scale, ms),
            None => page
                .decode(&DecodeRequest::full(scale), &CancelToken::new())
                .expect("画不出来"),
        };
        let ms = t.elapsed().as_millis();
        let (w, h) = (r.width, r.height);
        let p = &r.planes[0];
        let bytes = r.layout.pixel_bytes();
        let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h as usize {
            for px in p.data[y * p.stride..][..w as usize * bytes].chunks(bytes) {
                match *px {
                    [a] => rgba.extend([a, a, a, 255]),
                    [_, a] => rgba.extend([a, a, a, 255]),
                    [a, b, c] => rgba.extend([a, b, c, 255]),
                    [a, b, c, d] => rgba.extend([a, b, c, d]),
                    // 每样十六位的，只看高八位。
                    [_, a, _, b, _, c, _, d] => rgba.extend([a, b, c, d]),
                    _ => rgba.extend([255, 0, 255, 255]),
                }
            }
        }
        let png = specular_png::encode(w, h, specular_png::ColorType::Rgba, &rgba).expect("PNG");
        let name = format!("{out}-{n}.png");
        std::fs::write(&name, png).expect("写不了");
        let label = page
            .page_label()
            .and_then(|l| ariadne_read::page_name(&l))
            .unwrap_or_default();
        println!("  第 {n} 页 {label} {ms} 毫秒 {w} × {h}");
    }
    ariadne_read::tidy();
}

/// 放到第 `ms` 毫秒时的那一帧；放完了就是最后一帧。
fn frame_at(s: &dyn Session, scale: u32, ms: u64) -> Raster {
    let mut frames = s.frames(scale).expect("取不出帧");
    let mut end = Duration::ZERO;
    let mut last = None;
    while let Some(f) = frames.next_frame(&CancelToken::new()) {
        let f = f.expect("画不出来");
        end += f.delay;
        last = Some(f.raster);
        if end > Duration::from_millis(ms) {
            break;
        }
    }
    last.expect("一帧也没有")
}
