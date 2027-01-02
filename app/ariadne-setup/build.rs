//! 编译界面；再把图标、版本信息和清单放进程序文件。

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../ariadne/icon/ariadne.ico");
    println!("cargo:rerun-if-changed=setup.manifest");
    slint_build::compile("ui/setup.slint").expect("编译界面");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        resource();
        // 一开始就要加载的 DLL 只到 System32 里找：安装程序常常放在“下载”里运行，旁边有什么说不准。
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}

/// 清单里写明不要管理员权限：名字里有 setup 的程序，Windows 会以为非要不可，一打开就弹出提示。
fn resource() {
    let var = |k: &str| std::env::var(k).expect("cargo 会设好");
    let version = var("CARGO_PKG_VERSION");
    // FILEVERSION 要四个数字。
    let numeric = ["MAJOR", "MINOR", "PATCH"]
        .map(|n| var(&format!("CARGO_PKG_VERSION_{n}")))
        .join(",");
    let dir = std::path::PathBuf::from(var("CARGO_MANIFEST_DIR"));
    // 资源脚本里的字符串和 C 一样，反斜杠要写两遍。
    let at = |p: &str| dir.join(p).display().to_string().replace('\\', "\\\\");
    let (icon, manifest) = (at("../ariadne/icon/ariadne.ico"), at("setup.manifest"));
    // 65001 是 UTF-8，804 是简体中文；24 是清单。
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 24 "{manifest}"

1 VERSIONINFO
FILEVERSION {numeric},0
PRODUCTVERSION {numeric},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404B0"
    BEGIN
      VALUE "FileDescription", "Ariadne Setup"
      VALUE "FileVersion", "{version}"
      VALUE "OriginalFilename", "ariadne-setup.exe"
      VALUE "ProductName", "Ariadne"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 1200
  END
END
"#
    );
    let out = std::path::PathBuf::from(var("OUT_DIR")).join("setup.rc");
    std::fs::write(&out, rc).expect("写资源脚本");
    embed_resource::compile_for(&out, ["ariadne-setup"], embed_resource::NONE)
        .manifest_required()
        .expect("Windows 资源");
}
