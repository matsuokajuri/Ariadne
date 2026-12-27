//! 把每页读出来的文字、链接、目录写到屏幕上：`text 文件…`；`-t` 只报每个文件花的时间，`-p 密码` 用来开加了密码的，`-z 倍数` 是书的字号。

use std::sync::Arc;
use std::time::Instant;

use ariadne_read::Table;
use specular_core::{CancelToken, Source};

/// 表格：每张的内容，能点的格子、有批注的格子。
fn print_table(path: &str, t: &dyn Table, brief: bool) {
    let cancel = CancelToken::new();
    let start = Instant::now();
    let (mut bytes, mut links, mut notes) = (0, 0, 0);
    for (i, p) in t.tabs().iter().enumerate() {
        let (rows, columns) = p.used;
        if rows == 0 || columns == 0 {
            continue;
        }
        let text = t.text(i, [0, 0, rows - 1, columns - 1], &cancel);
        let text = text.unwrap_or_else(|| "（太多了）".into());
        bytes += text.len();
        if !brief {
            println!("## {}（{rows} × {columns}）\n{text}", p.name);
        }
        for r in 0..rows.min(20_000) {
            for c in 0..columns.min(200) {
                if let Some(j) = t.jump(i, (r, c), (-1.0, -1.0), None) {
                    links += 1;
                    if !brief {
                        println!("→ {} {j:?}", t.spot(i, r, c).name);
                    }
                }
                let spot = (!brief).then(|| t.spot(i, r, c));
                if let Some(f) = spot.as_ref().and_then(|s| s.formula.as_ref()) {
                    println!("{} {f}", spot.as_ref().map_or("", |s| &s.name));
                }
                if let Some(n) = t.note(i, (r, c)) {
                    notes += 1;
                    if !brief {
                        println!("批注 {}：{n}", t.spot(i, r, c).name);
                    }
                }
            }
        }
    }
    println!(
        "== {path}：{} 张表，{bytes} 字节，{links} 个链接，{notes} 条批注；{} 毫秒",
        t.tabs().len(),
        start.elapsed().as_millis()
    );
}

fn main() {
    ariadne_read::install();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let brief = args.first().is_some_and(|a| a == "-t");
    if brief {
        args.remove(0);
    }
    if args.len() > 1 && args[0] == "-p" {
        ariadne_read::remember(&args[1]);
        args.drain(..2);
    }
    if args.len() > 1 && args[0] == "-z" {
        ariadne_read::set_leaf(ariadne_read::Leaf {
            size: (560.0, 794.0),
            margin: 50.0,
            letters: args[1].parse().unwrap_or(1.0),
        });
        args.drain(..2);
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
        if let Some(t) = ariadne_read::table(&s) {
            print_table(&path, &*t, brief);
            continue;
        }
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
