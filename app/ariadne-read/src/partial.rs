//! 没读全的地方。上游读得不全时，在编码说明和模型的备注里用英文记了一句；这里翻成中文，
//! 写在文件名旁边，不让人把残缺的画面当成完整的。

use specular_decode::{Format, Session};

/// 编码说明里的一句，和中文怎么说。`{}` 是它前面的数。
const IN_CODING: &[(&str, &str)] = &[
    (" elements not drawn", "有 {} 个图形没画出来"),
    (" pictures not shown", "有 {} 张图片没显示"),
    (" bitmaps not shown", "有 {} 张图片没显示"),
    (" bitmaps skipped", "有 {} 张图片没显示"),
    (" shapes drawn as boxes", "有 {} 个图形只画成方框"),
    (" layer(s) not decodable", "有 {} 个图层解不出来"),
    (" adjustment layer not drawn", "有 {} 个调整图层没生效"),
    (" adjustment layers not drawn", "有 {} 个调整图层没生效"),
    ("layer effects not drawn", "图层效果没画出来"),
    (" drawn as Normal)", "有的图层混合方式不认识，按普通的画"),
    ("layer data missing", "有的图层缺数据"),
    ("text not shown", "文字没画出来"),
    ("clipping ignored", "裁剪没生效，可能多画了一些"),
    ("delta images not shown", "有几帧没显示"),
    ("first frame of an animation", "会动的图，只显示第一帧"),
    (", first frame (", "只显示第一帧"),
    ("file ends early", "文件不完整，后面缺了一截"),
    (", truncated", "文件不完整，后面缺了一截"),
];

/// 模型备注里的一句，和中文怎么说；空的是无关紧要、不用说的。
const IN_NOTES: &[(&str, &str)] = &[
    ("unit: ", ""),
    ("coordinates shifted", ""),
    ("after the last triangle ignored", ""),
    ("PCX pictures beside the model", "贴图没有读"),
    ("textures are not loaded", "贴图没有读"),
    ("animation frames", "会动的模型，只显示第一帧"),
    ("frames of motion not played", "动作不会放，只显示骨架"),
    ("motion capture skeleton", "只有动作数据，显示的是骨架"),
    ("bind pose", "会动的模型，显示的是没动时的样子"),
    ("cut short", "文件不完整，后面缺了一截"),
    ("points and lines", "点和线没画出来"),
    ("points, lines and curves", "点和线没画出来"),
    ("line cells not drawn", "点和线没画出来"),
    ("COLLADA lines", "点和线没画出来"),
    ("splines and convex meshes", "曲线没画出来"),
    (
        "no saved render mesh",
        "有 {} 个曲面没存显示用的网格，画不出来",
    ),
    (
        "curves, points, annotations or lights",
        "有 {} 个曲线、点或标注没画出来",
    ),
    ("SubD objects", "有 {} 个细分曲面没画出来"),
    ("control cage", "细分曲面没有磨圆，显示的是控制网格"),
    ("curved triangle edges", "弯的边按直的画"),
    ("hidden objects", "有 {} 个隐藏的对象没显示"),
    ("damaged records", "有 {} 处坏了，跳过去了"),
    (
        "the package holds several",
        "里面有好几个模型，只显示第一个",
    ),
    ("material library", "缺材质文件"),
    ("layers not found or unreadable", "缺 {} 个引用的文件"),
    ("model part that is missing", "引用的零件不在文件里"),
    ("does not exist", "引用的零件不在文件里"),
    ("definition the file lacks", "引用的零件不在文件里"),
    ("operands not subtracted", "有的开洞没有挖掉"),
    ("B-rep", "有的曲面没画出来"),
    ("required extension", "用到了还不支持的扩展，样子可能不对"),
    ("not applied", "有的变形没有照做"),
    ("(the cap)", "重复的零件太多，只画了一部分"),
    ("used too many times", "重复的零件太多，只画了一部分"),
    ("referenced too many times", "重复的零件太多，只画了一部分"),
    ("instanced too many times", "重复的零件太多，只画了一部分"),
    ("too many prims", "零件太多，只画了一部分"),
    ("too large", "零件太多，只画了一部分"),
];

/// 没列在上面、但看得出是缺了东西的说法。
const LACKS: &[&str] = &[
    "not shown",
    "not drawn",
    "not loaded",
    "not found",
    "not read",
    "not computed",
    "skipped",
    "missing",
    "shorter than",
    "fewer",
    "too deep",
    "faces read",
];

/// `at` 前面紧挨着的数。
fn number(text: &str, at: usize) -> &str {
    let head = &text[..at];
    let from = head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    &head[from..]
}

/// 中文的一句，填上数；原文没写是几个的就不说。
fn say(chinese: &str, n: &str) -> String {
    if n.is_empty() {
        chinese
            .replace("有 {} 个", "有的")
            .replace("有 {} 张", "有的")
            .replace(" {} 个", "")
    } else {
        chinese.replace("{}", n)
    }
}

/// 编码说明里说没读全的地方。
pub(crate) fn of_coding(s: &dyn Session) -> Vec<String> {
    let i = s.info();
    coding(i.format, &i.coding)
}

fn coding(format: Format, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    if text.contains("embedded preview only") {
        let what = if format == Format::Raw {
            "只是相机存的预览图，这种原始数据还解不了"
        } else {
            "只是文件自带的预览图，里面的内容还读不了"
        };
        out.push(what.to_owned());
    }
    if format == Format::Swf {
        // “3 frames at 12 fps”：不止一帧的本来会动。
        let frames = text.find(" frames").map(|p| number(text, p));
        if frames.is_some_and(|n| n != "1" && !n.is_empty()) || text.contains("ActionScript") {
            out.push("Flash 动画不会动，只显示第一帧".into());
        }
    }
    for (english, chinese) in IN_CODING {
        if let Some(p) = text.find(english) {
            out.push(say(chinese, number(text, p)));
        }
    }
    out.dedup();
    out
}

/// 模型的备注里说没读全的地方。已经是中文的是自己写的，照原样。
pub(crate) fn of_notes(notes: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in notes {
        let t = if !n.is_ascii() && n.chars().any(|c| c > '\u{2e7f}') {
            n.clone()
        } else if let Some((english, chinese)) = IN_NOTES.iter().find(|(e, _)| n.contains(e)) {
            // 数写在句子最前面，或者紧挨着这个词。
            let near = number(n, n.find(english).map_or(0, |p| n[..p].trim_end().len()));
            let first = n.split(' ').next().unwrap_or_default();
            let lead = first.bytes().all(|c| c.is_ascii_digit());
            say(chinese, if near.is_empty() && lead { first } else { near })
        } else if LACKS.iter().any(|l| n.contains(l)) {
            "有一部分没画出来".to_owned()
        } else {
            continue;
        };
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_say_what_they_are() {
        let of = |f, t: &str| coding(f, t).join("；");
        assert!(
            of(
                Format::Blend,
                "Blender file, embedded preview only (PNG 8-bit)"
            )
            .contains("预览图")
        );
        assert!(of(Format::Raw, "Canon CR3, embedded preview only (x)").contains("相机"));
        assert_eq!(of(Format::Png, "PNG, 8-bit"), "");
        assert_eq!(
            of(
                Format::Cgm,
                "CGM (binary), 12 elements not drawn, file ends early"
            ),
            "有 12 个图形没画出来；文件不完整，后面缺了一截"
        );
        assert_eq!(
            of(Format::Psd, "8-bit (1 adjustment layer not drawn)"),
            "有 1 个调整图层没生效"
        );
    }

    #[test]
    fn notes_of_models() {
        let of = |n: &[&str]| of_notes(&n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert!(
            of(&[
                "unit: 1 cm",
                "coordinates shifted by (1, 2, 3) m to near the origin"
            ])
            .is_empty()
        );
        assert_eq!(
            of(&[
                "7 surfaces or polysurfaces have no saved render mesh and are not shown",
                "3 SubD objects are not shown yet",
                "points and lines are not shown",
                "2 vertex and 5 line cells not drawn",
                "something strange was skipped",
                "三维实体画成了线框",
            ]),
            [
                "有 7 个曲面没存显示用的网格，画不出来",
                "有 3 个细分曲面没画出来",
                "点和线没画出来",
                "有一部分没画出来",
                "三维实体画成了线框",
            ]
        );
        assert_eq!(
            of(&["2 layers not found or unreadable: a, b"]),
            ["缺 2 个引用的文件"]
        );
    }
}
