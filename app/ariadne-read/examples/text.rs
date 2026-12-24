//! 把每页读出来的文字、链接、目录写到屏幕上：`text 文件…`；`-t` 只报每个文件花的时间。

use std::sync::Arc;
use std::time::Instant;

use specular_core::{CancelToken, Source};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let brief = args.first().is_some_and(|a| a == "-t");
    if brief {
        args.remove(0);
    }
    for path in args {
        let Ok(source) = Source::open(std::path::Path::new(&path)) else {
            println!("读不了：{path}");
            continue;
        };
        let s = match ariadne_read::open(Arc::new(source)) {
            Ok(s) => s,
            Err(e) => {
                println!("打不开：{path}：{}", ariadne_read::explain(&e));
                continue;
            }
        };
        let start = Instant::now();
        let (mut chars, mut links, mut none, mut bad) = (0, 0, 0, 0);
        for n in 0..s.page_count() {
            let Ok(p) = s
                .open_page(n)
                .or_else(|e| if n == 0 { Ok(Arc::clone(&s)) } else { Err(e) })
            else {
                continue;
            };
            match p.page_text(&CancelToken::new()) {
                None => none += 1,
                Some(Err(e)) => {
                    bad += 1;
                    println!("第 {} 页：{e}", n + 1);
                }
                Some(Ok(t)) => {
                    chars += t.chars.len();
                    links += t.links.len();
                    if !brief {
                        println!(
                            "\u{c}{}",
                            t.chars
                                .iter()
                                .map(|&c| if c == '\r' { '↩' } else { c })
                                .collect::<String>()
                                .replace('↩', "↩\n")
                        );
                        for l in &t.links {
                            println!("→ {:?} {:.3?}", l.to, l.areas);
                        }
                    }
                }
            }
        }
        let spent = start.elapsed().as_millis();
        let contents = s.contents();
        if !brief {
            for c in contents.iter().flat_map(|c| c.iter()) {
                println!(
                    "{}* {} {:?}",
                    "  ".repeat(c.depth as usize),
                    c.title,
                    c.page
                );
            }
        }
        println!(
            "== {path}：{} 页，{chars} 字，{links} 个链接，{} 条目录；{none} 页没有文字层，{bad} 页出错；{spent} 毫秒",
            s.page_count(),
            contents.map_or(0, |c| c.len())
        );
    }
}
