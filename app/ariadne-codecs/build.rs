//! 把 ffmpeg 里用到的几个解码器（`third_party/ffmpeg`）和 `src/ffmpeg.c` 编进来。

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // 配置是按 Windows 和 MSVC 做的。
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    // 用不绕路的完整路径：编译器不认 260 个字符以上的，`../..` 也算在内。
    let here = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it");
    let root = Path::new(&here)
        .ancestors()
        .nth(2)
        .expect("the workspace")
        .join("third_party")
        .join("ffmpeg");
    let list = root.join("sources.txt");
    println!("cargo:rerun-if-changed={}", root.display());
    println!("cargo:rerun-if-changed=src/ffmpeg.c");
    let list = std::fs::read_to_string(&list).expect("third_party/ffmpeg/sources.txt");

    let mut b = cc::Build::new();
    // ffmpeg 靠优化去掉用不到的分支，不开优化链接不起来；调试版也开着，不然放不动。
    b.opt_level(2).debug(false).warnings(false);
    b.flag("/std:c17").flag("/utf-8");
    b.include(&root);
    for d in ["atomics", "atomics\\win32", "stdbit"] {
        b.include(root.join("compat").join(d));
    }
    for d in [
        "_ISOC11_SOURCE",
        "WIN32_LEAN_AND_MEAN",
        "_USE_MATH_DEFINES",
        "_CRT_SECURE_NO_WARNINGS",
        "_CRT_NONSTDC_NO_WARNINGS",
        "HAVE_AV_CONFIG_H",
        "BUILDING_avcodec",
        "BUILDING_avutil",
    ] {
        b.define(d, None);
    }
    b.file("src/ffmpeg.c");
    b.files(list.lines().map(|l| root.join(l.replace('/', "\\"))));
    b.compile("ariadne_ffmpeg");
    // 随机数用系统的。
    println!("cargo:rustc-link-lib=bcrypt");
}
