//! 把表格里的字写出来：`cells 文件 [从第几行 几行]`。不写行数就是全部，用来核对和计时。

use std::path::Path;
use std::time::Instant;

fn main() {
    ariadne_read::install();
    let mut a = std::env::args().skip(1);
    let file = a.next().expect("要一个文件");
    let from: u64 = a.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let count: u64 = a
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(u64::MAX / 2);
    let t = Instant::now();
    let source = specular_core::Source::open(Path::new(&file)).expect("读不到文件");
    let s = match ariadne_read::open(source.into()) {
        Ok(s) => s,
        Err(e) => return eprintln!("打不开：{e}"),
    };
    eprintln!("打开 {} 毫秒，{}", t.elapsed().as_millis(), s.info().coding);
    let Some(table) = ariadne_read::table(&s) else {
        return eprintln!("不是表格");
    };
    for (i, p) in table.tabs().iter().enumerate() {
        let t = Instant::now();
        let last = (from + count).min(p.used.0).saturating_sub(1);
        let area = [from, 0, last, p.used.1.saturating_sub(1)];
        let text = table.text(i, area, &Default::default());
        let (rows, columns) = p.used;
        println!("── {}，{rows} 行 {columns} 列", p.name);
        println!("{}", text.as_deref().unwrap_or("（太多，写不下）"));
        eprintln!("  {} {} 毫秒", p.name, t.elapsed().as_millis());
    }
}
