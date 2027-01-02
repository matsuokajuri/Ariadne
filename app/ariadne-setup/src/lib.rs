//! Ariadne 的安装和卸载里和界面无关的部分；界面在 `main.rs`，打包在 `bin/pack.rs`。
//!
//! 有几个文件是 `app/ariadne` 的，用 `#[path]` 接过来：两边做的是同一件事，改一处两边都变。

#[macro_use]
extern crate ariadne_lang;

#[path = "../../ariadne/src/opens/clear.rs"]
pub mod clear;
pub mod pack;
#[path = "../../ariadne/src/registry.rs"]
#[allow(unsafe_code)]
pub mod registry;
#[allow(unsafe_code)]
pub mod system;
pub mod work;
