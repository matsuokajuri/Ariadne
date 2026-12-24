//! 画出字幕某一刻的样子：`ass 文件.ass 秒 宽 高 输出.png [底色RRGGBB] [片子宽 高]`。

use ariadne_read::ass::{Ass, Film, Script, View};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [file, at, w, h, out, ..] = &a[..] else {
        return println!("ass 文件.ass 秒 宽 高 输出.png [底色RRGGBB]");
    };
    let text = String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()).into_owned();
    let (w, h): (u32, u32) = (w.parse().unwrap_or(1280), h.parse().unwrap_or(720));
    let of = |i: usize, d: u32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let film = Film {
        size: (of(6, w), of(7, h)),
        hd: false,
    };
    let from = std::time::Instant::now();
    let ass = Ass::new(Script::read(&text), Vec::new());
    let view = View {
        film,
        picture: [0.0, 0.0, f64::from(w), f64::from(h)],
        seen: [0, 0, w as i32, h as i32],
        covered: 0.0,
        zoom: 1.0,
    };
    let read = from.elapsed();
    let back = a
        .get(5)
        .and_then(|c| u32::from_str_radix(c, 16).ok())
        .unwrap_or(0x80_8080)
        .to_be_bytes();
    let mut px: Vec<u8> = (0..w * h)
        .flat_map(|_| [back[1], back[2], back[3]])
        .collect();
    for (n, at) in at.split(',').enumerate() {
        let ms = (at.parse::<f64>().unwrap_or(0.0) * 1000.0).round() as i64;
        let from = std::time::Instant::now();
        let pieces = ass.draw(ms, &view).unwrap_or_default();
        let boxes: Vec<_> = pieces.iter().map(|p| (p.x, p.y, p.w, p.h)).collect();
        println!(
            "{at}：{:?}，读 {read:?}，{} 块 {boxes:?}",
            from.elapsed(),
            pieces.len()
        );
        if n > 0 {
            continue;
        }
        for p in pieces {
            for (i, c) in p.rgba.chunks_exact(4).enumerate() {
                let (x, y) = (p.x as u32 + i as u32 % p.w, p.y as u32 + i as u32 / p.w);
                let at = ((y * w + x) * 3) as usize;
                for k in 0..3 {
                    let under = u32::from(px[at + k]) * (255 - u32::from(c[3])) / 255;
                    px[at + k] = (under + u32::from(c[k])).min(255) as u8;
                }
            }
        }
    }
    let f = std::fs::File::create(out).expect("写不了");
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    e.set_color(png::ColorType::Rgb);
    e.write_header()
        .and_then(|mut w| w.write_image_data(&px))
        .expect("写不了");
}
