//! 编译界面；在 Windows 上再把图标和版本信息放进程序文件。

/// 资源管理器的文件属性、任务管理器和“打开方式”里显示的名字。
const NAME: &str = "Ariadne";

fn main() {
    // 检查用的那份多一个测试页。
    let script = std::env::var_os("CARGO_FEATURE_SCRIPT").is_some();
    let page = if script {
        "ui/lab.slint"
    } else {
        "ui/app.slint"
    };
    slint_build::compile(page).expect("编译界面");
    resource();
}

/// 图标是 1 号资源，窗口和任务栏也从这里取（`src/frame.rs`）。
///
/// `icon/ariadne.ico` 从 16 到 256 像素共 15 个尺寸：40 像素起照 `ariadne.svg` 画，更小的照
/// `ariadne-small.svg` 画，线更粗，缩小了才看得清。
fn resource() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon/ariadne.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let var = |k: &str| std::env::var(k).expect("cargo 会设好");
    let version = var("CARGO_PKG_VERSION");
    // FILEVERSION 要四个数字。
    let numeric = [
        var("CARGO_PKG_VERSION_MAJOR"),
        var("CARGO_PKG_VERSION_MINOR"),
        var("CARGO_PKG_VERSION_PATCH"),
        "0".into(),
    ]
    .join(",");
    let dir = std::path::PathBuf::from(var("CARGO_MANIFEST_DIR"));
    // 资源脚本里的字符串和 C 一样，反斜杠要写两遍。
    let icon = dir.join("icon/ariadne.ico").display().to_string();
    let icon = icon.replace('\\', "\\\\");
    // 65001 是 UTF-8，804 是简体中文。
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404B0"
    BEGIN
      VALUE "FileDescription", "{NAME}"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "ariadne"
      VALUE "OriginalFilename", "ariadne.exe"
      VALUE "ProductName", "{NAME}"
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
    let out = std::path::PathBuf::from(var("OUT_DIR")).join("ariadne.rc");
    std::fs::write(&out, rc).expect("写资源脚本");
    match embed_resource::compile(&out, embed_resource::NONE) {
        embed_resource::CompilationResult::Ok | embed_resource::CompilationResult::NotWindows => {}
        // 没装资源编译器（有些交叉编译环境）：照样能用，只是没有图标。
        embed_resource::CompilationResult::NotAttempted(why) => {
            println!("cargo:warning=没有 Windows 资源编译器（{why}），程序文件没有图标");
        }
        failed => panic!("Windows 资源：{failed}"),
    }
}
