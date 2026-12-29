//! 老格式换成的零件：`parts 文件 [只看名字里有这个的]`。

fn main() {
    let mut a = std::env::args().skip(1);
    let path = a.next().expect("要一个文件");
    let want = a.next();
    let s = specular_core::Source::open(std::path::Path::new(&path)).expect("打不开");
    let s = std::sync::Arc::new(s);
    let mut p = ariadne_read::office::parts(&s).expect("换不了");
    p.sort();
    for (n, b) in p {
        println!("== {n} {}", b.len());
        if want.as_ref().is_some_and(|w| n.contains(w.as_str())) {
            match std::env::args().nth(3) {
                Some(to) => std::fs::write(to, &b).expect("写不了"),
                None => println!("{}", String::from_utf8_lossy(&b)),
            }
        }
    }
}
