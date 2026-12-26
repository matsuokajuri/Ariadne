//! 列出文件里的批注和修订：`remarks [-m] 文件…`；`-m` 把改动标出来再排。

use std::sync::Arc;
use std::time::Instant;

use specular_core::{CancelToken, Source};

fn main() {
    ariadne_read::install();
    for f in std::env::args().skip(1) {
        if f == "-m" {
            ariadne_read::review::set_markup(true);
            continue;
        }
        let source = match Source::open(&f) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                println!("== {f}\n  读不到：{e}");
                continue;
            }
        };
        let short = ariadne_read::cut_short(source.bytes());
        let s = match ariadne_read::open(source) {
            Ok(s) => s,
            Err(e) => {
                println!("== {f}\n  {}", ariadne_read::explain(&e));
                continue;
            }
        };
        let t = Instant::now();
        let all = s.remarks(&CancelToken::new());
        println!("== {f}：{} 条，{:.1?}", all.len(), t.elapsed());
        for m in ariadne_read::missing(&*s, short) {
            println!("  {m}");
        }
        for r in &*all {
            println!(
                "  {}{:?} 第 {:?} 页 {} {} 「{}」{:?} {:?} {:?} {:.3?}",
                "    ".repeat(r.depth as usize),
                r.mark,
                r.page.map(|p| p + 1),
                r.author,
                r.date,
                r.quote,
                r.text,
                r.color,
                r.verdict,
                r.areas
            );
        }
    }
    ariadne_read::tidy();
}
