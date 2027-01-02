//! 备用的字体。安装程序（`app/ariadne-setup`）用的也是这个文件。

use slint::fontique_012::{fontique, shared_collection};

/// 界面字体里没有的汉字、假名和谚文用哪些字体，前面的优先。
///
/// 不指定的话，系统只给一个字体，而且按 Windows 的语言给：日文字体里没有的简体字会显示成方框。
pub fn use_fallbacks() {
    // 雅黑里简体、繁体和日文汉字都有，一行字不会一半一个样子。
    let han = [
        "Microsoft YaHei UI",
        "Microsoft JhengHei UI",
        "Yu Gothic UI",
        "Malgun Gothic",
        "SimSun-ExtB",
        "MingLiU-ExtB",
    ];
    let kana = ["Yu Gothic UI", "Microsoft YaHei UI"];
    let mut fonts = shared_collection();
    for (script, names) in [
        (b"Hani", &han[..]),
        (b"Hira", &kana),
        (b"Kana", &kana),
        (b"Hang", &["Malgun Gothic"]),
    ] {
        let ids: Vec<_> = names.iter().filter_map(|n| fonts.family_id(n)).collect();
        let script = fontique::Script::from_bytes(*script);
        fonts.set_fallbacks(fontique::FallbackKey::new(script, None), ids.into_iter());
    }
}
