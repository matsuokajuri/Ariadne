//! 编 AVS2、AVS3 和 EVC 的解码器（`third_party/{davs2,uavs3d,xevd}`），头文件的位置告诉用它们的包。

use std::path::{Path, PathBuf};

fn files(dirs: &[PathBuf], ending: &str) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for d in dirs {
        let list = std::fs::read_dir(d).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        let list = list.map(|f| f.expect("a file").path());
        all.extend(list.filter(|p| p.extension().is_some_and(|e| e == ending)));
    }
    all.sort();
    all
}

fn build(here: &Path) -> cc::Build {
    let mut b = cc::Build::new();
    // 调试版也开着优化，不然放不动。
    b.opt_level(2).debug(false).warnings(false);
    b.flag("/utf-8")
        .flag("/wd4828")
        // 没声明就用的函数当成返回 int，指针会被截断：当错误。
        .flag("/we4013")
        .flag("/FI")
        .flag(here.join("src").join("quiet.h"));
    b.define("NDEBUG", None)
        .define("WIN32_LEAN_AND_MEAN", None)
        .define("_CRT_SECURE_NO_WARNINGS", None);
    b
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/quiet.h");
    // 只按 Windows 和 MSVC 配过。
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let root = here
        .ancestors()
        .nth(2)
        .expect("the workspace")
        .join("third_party");
    let [avs2, avs3, evc] = ["davs2", "uavs3d", "xevd"].map(|d| root.join(d));
    for d in [&avs2, &avs3, &evc] {
        println!("cargo:rerun-if-changed={}", d.display());
    }

    // 10 位的这一版也解 8 位的。它的快速代码大半只有 8 位的，靠编译器自己并行；AVX2 是
    // 整个程序本来就要的（`.cargo/config.toml`）。
    let common = avs2.join("source").join("common");
    let mut b = build(&here);
    b.cpp(true).define("HIGH_BIT_DEPTH", "1");
    b.define("BIT_DEPTH", "10").flag("/arch:AVX2");
    b.includes([avs2.join("source"), common.clone(), common.join("vec")]);
    b.files(files(&[common.clone(), common.join("vec")], "cc"));
    b.compile("ariadne_davs2");

    let core = avs3.join("source").join("decore");
    let mut b = build(&here);
    b.define("COMPILE_10BIT", "1");
    b.include(&core);
    let dirs = [
        avs3.join("source").join("decoder"),
        core.clone(),
        core.join("sse"),
        core.join("avx2"),
    ];
    b.files(files(&dirs, "c"));
    b.compile("ariadne_uavs3d");

    let (base, main) = (evc.join("src_base"), evc.join("src_main"));
    let dirs = [
        base.clone(),
        base.join("sse"),
        base.join("avx"),
        main.clone(),
        main.join("sse"),
        main.join("avx"),
    ];
    let mut b = build(&here);
    // 用上 SSE 和 AVX2 的版本；线程用 Windows 自己的。
    b.define("X86", None).define("WIN32", None);
    b.include(evc.join("inc")).includes(&dirs);
    b.files(files(&dirs, "c"));
    b.compile("ariadne_xevd");

    let include = [
        avs2.join("source"),
        avs3.join("source").join("decoder"),
        evc.join("inc"),
    ];
    let include = include.map(|p| p.display().to_string());
    println!("cargo:include={}", include.join("|"));
}
