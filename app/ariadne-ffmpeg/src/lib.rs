//! 只为了把 `third_party/ffmpeg` 编成静态库，单独一个包：改 Ariadne 自己的代码时不用重编它。

#[cfg(windows)]
use {ariadne_decoders as _, libz_sys as _};
