//! 看 Office 文档换成的网页：`html 文件 输出.html`。

fn main() {
    let a: Vec<_> = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect();
    let s = std::sync::Arc::new(specular_core::Source::open(&a[0]).expect("打不开"));
    std::fs::write(&a[1], ariadne_read::office::html(&s).expect("换不了")).expect("写不了");
}
