//! 编 ffmpeg 的拆包器和解码器（`third_party/ffmpeg`），头文件的位置告诉用它的包。
//! AVS2、AVS3 和 EVC 的解码器是 `ariadne-decoders` 编的，由 `src/decoders.c` 接进来。

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/decoders.c");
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
    println!("cargo:rerun-if-changed={}", root.display());
    let list = std::fs::read_to_string(root.join("sources.txt")).expect("sources.txt");

    let mut include = vec![root.clone()];
    include.extend(["atomics", "atomics\\win32", "stdbit"].map(|d| root.join("compat").join(d)));
    // 解压用 `libz-sys` 带的 zlib。
    include.push(
        std::env::var("DEP_Z_INCLUDE")
            .expect("libz-sys sets it")
            .into(),
    );

    let mut b = build(&include);
    b.files(list.lines().map(|l| root.join(l.replace('/', "\\"))));
    b.compile("ariadne_ffmpeg");
    let own = std::env::var("DEP_ARIADNE_DECODERS_INCLUDE").expect("ariadne-decoders sets it");
    let mut b = build(&include);
    b.includes(own.split('|')).file("src/decoders.c");
    b.compile("ariadne_ffmpeg_decoders");
    // 随机数用系统的。
    println!("cargo:rustc-link-lib=bcrypt");
    let include: Vec<_> = include.iter().map(|p| p.display().to_string()).collect();
    println!("cargo:include={}", include.join("|"));
}

fn build(include: &[PathBuf]) -> cc::Build {
    let mut b = cc::Build::new();
    // ffmpeg 靠优化去掉用不到的分支，不开优化链接不起来；调试版也开着，不然放不动。
    b.opt_level(2).debug(false).warnings(false);
    // 没声明就用的函数当成返回 int，指针会被截断：当错误（ffmpeg 自己也这样编）。
    b.flag("/std:c17").flag("/utf-8").flag("/we4013");
    b.includes(include);
    for d in [
        "_ISOC11_SOURCE",
        "WIN32_LEAN_AND_MEAN",
        "_USE_MATH_DEFINES",
        "_CRT_SECURE_NO_WARNINGS",
        "_CRT_NONSTDC_NO_WARNINGS",
        "HAVE_AV_CONFIG_H",
        "BUILDING_avcodec",
        "BUILDING_avutil",
        "BUILDING_avformat",
        "ZLIB_CONST",
    ] {
        b.define(d, None);
    }
    b
}
