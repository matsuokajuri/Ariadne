//! 看一幅画面留着高光的版本：`glow 文件 [屏幕最亮是白的几倍]`。

use specular_core::{CancelToken, Source};
use specular_decode::DecodeRequest;

fn main() {
    ariadne_read::install();
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_default();
    let room = args.next().and_then(|r| r.parse().ok()).unwrap_or(12.5);
    let Ok(source) = Source::open(std::path::Path::new(&path)) else {
        return println!("打不开 {path}");
    };
    let s = match ariadne_read::open(std::sync::Arc::new(source)) {
        Ok(s) => s,
        Err(e) => return println!("{}", ariadne_read::explain(&e)),
    };
    let r = match s.decode(&DecodeRequest::full(1), &CancelToken::new()) {
        Ok(r) => r,
        Err(e) => return println!("{}", ariadne_read::explain(&e)),
    };
    println!(
        "{:?}，增益图 {}，色彩配置 {}",
        r.layout,
        s.has_gain_map(),
        !ariadne_read::pixels::plain(&*s)
    );
    let from = std::time::Instant::now();
    match ariadne_read::pixels::glow(&*s, &r, room) {
        Some(g) => {
            let f = |i: usize| specular_core::hdr::f16_to_f32(g.data[i]);
            let mid = (g.h / 2 * g.w + g.w / 2) as usize * 4;
            println!(
                "{} × {}，最亮是白的 {:.2} 倍，正中间 {:.3} {:.3} {:.3}，{:?}",
                g.w,
                g.h,
                g.most,
                f(mid),
                f(mid + 1),
                f(mid + 2),
                from.elapsed()
            );
        }
        None => println!("普通屏幕就放得下，{:?}", from.elapsed()),
    }
}
