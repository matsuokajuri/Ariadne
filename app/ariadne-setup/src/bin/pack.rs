//! 打包：`ariadne-pack 安装程序 版本 压缩级别 写到哪里 文件…`，由 `app/package.ps1` 调用。

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [stub, version, level, to, files @ ..] = args.as_slice() else {
        eprintln!("ariadne-pack 安装程序 版本 压缩级别 写到哪里 文件…");
        return ExitCode::FAILURE;
    };
    let files: Vec<&Path> = files.iter().map(Path::new).collect();
    let level = level.parse().unwrap_or(6);
    match ariadne_setup::pack::pack(Path::new(stub), &files, version, level, Path::new(to)) {
        Ok(list) => {
            println!("{} 个文件，装好以后 {} 字节", list.files.len(), list.size());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("没有打成：{e}");
            ExitCode::FAILURE
        }
    }
}
