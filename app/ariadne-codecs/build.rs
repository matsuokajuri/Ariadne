//! 编 `src/ffmpeg.c`；ffmpeg 本体在 `ariadne-ffmpeg` 里编好了。

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ffmpeg.c");
    let Ok(include) = std::env::var("DEP_ARIADNE_FFMPEG_INCLUDE") else {
        return;
    };
    cc::Build::new()
        .opt_level(2)
        .flag("/std:c17")
        .flag("/utf-8")
        .warnings(false)
        .define("WIN32_LEAN_AND_MEAN", None)
        .define("_CRT_SECURE_NO_WARNINGS", None)
        .includes(include.split('|'))
        .file("src/ffmpeg.c")
        .compile("ariadne_ffmpeg_glue");
}
