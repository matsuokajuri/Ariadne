//! 没读全的地方。上游读得不全时，在编码说明和模型的备注里用英文记了一句；这里换成给用户看的话，
//! 写在文件名旁边，不让人把残缺的画面当成完整的。

use ariadne_lang::{Key, fill};
use specular_decode::{Format, Session};

const NONE: Key = Key("");

/// 编码说明里的一句，和给用户看的话：不知道有几个时怎么说，知道时怎么说。
const IN_CODING: &[(&str, Key, Key)] = &[
    ("; effects not drawn", key!("部分特效未显示"), NONE),
    ("; layer styles not drawn", key!("部分图层样式未显示"), NONE),
    (
        "; expressions not drawn",
        key!("部分表达式未计算，动画可能与原文件不同"),
        NONE,
    ),
    (
        "; random text ranges not drawn",
        key!("部分文字效果未显示"),
        NONE,
    ),
    (
        "; text backgrounds not drawn",
        key!("部分文字效果未显示"),
        NONE,
    ),
    (
        "; vertical text not drawn",
        key!("部分文字效果未显示"),
        NONE,
    ),
    ("; sounds not drawn", key!("声音未播放"), NONE),
    ("; cameras not drawn", key!("未应用摄像机视角"), NONE),
    ("; video not drawn", key!("部分视频未显示"), NONE),
    ("; shape items not drawn", key!("部分图形未显示"), NONE),
    ("; layers not drawn", key!("部分图层未显示"), NONE),
    (
        "; blend modes of shapes not drawn",
        key!("部分图形的混合模式未应用"),
        NONE,
    ),
    ("; some gradients not drawn", key!("部分渐变未显示"), NONE),
    (
        "pictures not drawn",
        key!("部分图片未显示"),
        key!("{n} 张图片未显示"),
    ),
    (
        " more animations not drawn",
        key!("部分动画未显示"),
        key!("未显示的其他动画：{n}"),
    ),
    (
        " elements not drawn",
        key!("部分图形未显示"),
        key!("{n} 个图形未显示"),
    ),
    (
        " pictures not shown",
        key!("部分图片未显示"),
        key!("{n} 张图片未显示"),
    ),
    (
        " bitmaps not shown",
        key!("部分图片未显示"),
        key!("{n} 张图片未显示"),
    ),
    (
        " bitmaps skipped",
        key!("部分图片未显示"),
        key!("{n} 张图片未显示"),
    ),
    (
        " shapes drawn as boxes",
        key!("部分图形仅显示为方框"),
        key!("{n} 个图形仅显示为方框"),
    ),
    (
        " objects not drawn",
        key!("部分图形未显示"),
        key!("{n} 个图形未显示"),
    ),
    (
        " object not drawn",
        key!("部分图形未显示"),
        key!("{n} 个图形未显示"),
    ),
    (
        " record not drawn",
        key!("部分图形未显示"),
        key!("{n} 个图形未显示"),
    ),
    (
        " records not drawn",
        key!("部分图形未显示"),
        key!("{n} 个图形未显示"),
    ),
    (
        " image not drawn",
        key!("部分图片未显示"),
        key!("{n} 张图片未显示"),
    ),
    (
        " images not drawn",
        key!("部分图片未显示"),
        key!("{n} 张图片未显示"),
    ),
    (
        " bitmap not drawn",
        key!("部分图片未显示"),
        key!("{n} 张图片未显示"),
    ),
    (
        " bitmaps not drawn",
        key!("部分图片未显示"),
        key!("{n} 张图片未显示"),
    ),
    (
        "too large to draw in full",
        key!("内容过多，仅显示一部分"),
        NONE,
    ),
    ("limits reached", key!("内容过多，仅显示一部分"), NONE),
    (
        "PostScript data not drawn",
        key!("内嵌的 PostScript 内容未显示"),
        NONE,
    ),
    (
        " layer(s) not decodable",
        key!("部分图层无法解码"),
        key!("{n} 个图层无法解码"),
    ),
    (
        " adjustment layer not drawn",
        key!("部分调整图层未生效"),
        key!("{n} 个调整图层未生效"),
    ),
    (
        " adjustment layers not drawn",
        key!("部分调整图层未生效"),
        key!("{n} 个调整图层未生效"),
    ),
    ("layer effects not drawn", key!("图层效果未显示"), NONE),
    (
        " drawn as Normal)",
        key!("部分图层的混合模式不受支持，已按正常模式显示"),
        NONE,
    ),
    ("layer data missing", key!("部分图层缺少数据"), NONE),
    ("text not shown", key!("文字未显示"), NONE),
    (
        "HTML text simplified",
        key!("内嵌的 HTML 文字仅显示基本样式"),
        NONE,
    ),
    ("script not run", key!("内嵌的脚本未运行"), NONE),
    (
        "rest of the file unreadable",
        key!("文件已损坏，仅显示可读取的部分"),
        NONE,
    ),
    (
        "HTML content not shown",
        key!("部分内嵌的 HTML 内容未显示"),
        NONE,
    ),
    (
        "clipping ignored",
        key!("剪裁未生效，可能显示多余内容"),
        NONE,
    ),
    ("delta images not shown", key!("部分帧未显示"), NONE),
    (
        "first frame of an animation",
        key!("动态图像，仅显示第一帧"),
        NONE,
    ),
    (", first frame (", key!("仅显示第一帧"), NONE),
    ("file ends early", key!("文件不完整，末尾数据缺失"), NONE),
    (", truncated", key!("文件不完整，末尾数据缺失"), NONE),
];

/// 模型备注里的一句，写法同上；空的是无关紧要、不用说的。
const IN_NOTES: &[(&str, Key, Key)] = &[
    ("unit: ", NONE, NONE),
    // Blender 的。
    (
        "modifiers not applied",
        NONE,
        key!("未应用的修改器：{n}，外形可能与原文件不同"),
    ),
    (
        "constraints not applied",
        NONE,
        key!("未应用的约束：{n}，位置可能不准确"),
    ),
    (
        "objects of other kinds not shown",
        NONE,
        key!("未显示的其他类型物体：{n}"),
    ),
    (
        "objects from other Blender files",
        NONE,
        key!("引用自其他 Blender 文件、未显示的物体：{n}"),
    ),
    (
        "particle systems not shown",
        NONE,
        key!("未显示的粒子系统：{n}"),
    ),
    (
        "objects repeated over another",
        NONE,
        key!("未显示的重复物体：{n}"),
    ),
    (
        "objects displayed as outlines",
        NONE,
        key!("原文件中仅以线框显示、已略去的物体：{n}"),
    ),
    (
        "curves drawn simplified",
        NONE,
        key!("倒角或锥化未完全还原的曲线：{n}"),
    ),
    (
        "procedural materials",
        NONE,
        key!("以单一颜色显示的程序化材质：{n}"),
    ),
    // Maya 的。
    (
        "construction history not shown",
        NONE,
        key!("仅保存建模历史、未显示的物体：{n}"),
    ),
    (
        "referenced scenes not loaded",
        NONE,
        key!("未加载的引用场景：{n}"),
    ),
    (
        "trimmed surfaces drawn whole",
        NONE,
        key!("未按修剪边界显示的曲面：{n}"),
    ),
    (
        "holes in faces drawn closed",
        NONE,
        key!("未显示的面内孔洞：{n}"),
    ),
    ("curves not shown", key!("曲线未显示"), NONE),
    ("coordinates shifted", NONE, NONE),
    ("after the last triangle ignored", NONE, NONE),
    ("too many textures", key!("未加载贴图"), NONE),
    ("textures are not loaded", key!("未加载贴图"), NONE),
    ("movie textures", key!("未加载贴图"), NONE),
    (
        "some animations are not played",
        key!("部分动画未显示"),
        NONE,
    ),
    (
        "motion capture skeleton",
        key!("仅含动作数据，显示为骨架"),
        NONE,
    ),
    ("bind pose", key!("动态模型，显示为初始姿态"), NONE),
    (
        "animations are not played",
        key!("动态模型，显示为初始姿态"),
        NONE,
    ),
    ("cut short", key!("文件不完整，末尾数据缺失"), NONE),
    ("light maps are", key!("光照贴图未显示"), NONE),
    (
        "point of the terrain",
        key!("地形数据过大，仅显示部分采样点"),
        NONE,
    ),
    (
        "motion capture of",
        key!("动作捕捉数据，显示各标记点的位置"),
        NONE,
    ),
    (
        "blocks are shown in plain colours",
        key!("方块显示为纯色，未使用游戏贴图"),
        NONE,
    ),
    (
        "blocks are of an unknown kind",
        key!("部分方块无法识别，显示为灰色"),
        NONE,
    ),
    ("points and lines", key!("点和线未显示"), NONE),
    ("points, lines and curves", key!("点和线未显示"), NONE),
    ("free-form curves", key!("曲线未显示"), NONE),
    ("edges that make no sense", key!("部分曲面未显示"), NONE),
    (
        "annotations or hatches",
        key!("部分标注或填充未显示"),
        key!("{n} 个标注或填充未显示"),
    ),
    (
        "SubD objects",
        key!("部分细分曲面未显示"),
        key!("{n} 个细分曲面未显示"),
    ),
    ("control cage", key!("细分曲面未平滑，显示为控制网格"), NONE),
    ("curved triangle edges", key!("曲边显示为直线"), NONE),
    (
        "hidden objects",
        key!("部分隐藏对象未显示"),
        key!("{n} 个隐藏对象未显示"),
    ),
    (
        "damaged records",
        key!("已跳过损坏的数据"),
        key!("已跳过 {n} 处损坏的数据"),
    ),
    (
        "layers not found or unreadable",
        key!("缺少引用文件"),
        key!("缺少 {n} 个引用文件"),
    ),
    (
        "unreadable",
        key!("已跳过损坏的数据"),
        key!("已跳过 {n} 处损坏的数据"),
    ),
    (
        "bad indices",
        key!("已跳过损坏的数据"),
        key!("已跳过 {n} 处损坏的数据"),
    ),
    ("fewer face indices", key!("已跳过损坏的数据"), NONE),
    (
        "the package holds several",
        key!("包含多个模型，仅显示第一个"),
        NONE,
    ),
    ("material library", key!("缺少材质文件"), NONE),
    (
        "model part that is missing",
        key!("引用的零件不在文件中"),
        NONE,
    ),
    ("does not exist", key!("引用的零件不在文件中"), NONE),
    ("the file does not have", key!("引用的零件不在文件中"), NONE),
    (
        "definition the file lacks",
        key!("引用的零件不在文件中"),
        NONE,
    ),
    ("operands not subtracted", key!("部分开洞未扣除"), NONE),
    ("B-rep", key!("部分曲面未显示"), NONE),
    (
        "required extension",
        key!("使用了不支持的扩展，显示效果可能有误"),
        NONE,
    ),
    ("not applied", key!("部分变形未生效"), NONE),
    ("(the cap)", key!("重复零件过多，仅显示一部分"), NONE),
    (
        "used too many times",
        key!("重复零件过多，仅显示一部分"),
        NONE,
    ),
    (
        "referenced too many times",
        key!("重复零件过多，仅显示一部分"),
        NONE,
    ),
    (
        "instanced too many times",
        key!("重复零件过多，仅显示一部分"),
        NONE,
    ),
    ("too many prims", key!("零件过多，仅显示一部分"), NONE),
    ("too large", key!("零件过多，仅显示一部分"), NONE),
    (" is missing", key!("缺少引用文件"), NONE),
];

/// 图纸和地图的备注，写法同上；先写的先认。
const IN_DRAWINGS: &[(&str, Key, Key)] = &[
    (
        "images are drawn as their frames",
        key!("外部图片仅显示边框"),
        NONE,
    ),
    ("viewports are not shown", key!("部分视口未显示"), NONE),
    (
        "Copper pours are drawn as outlines",
        key!("覆铜区仅显示轮廓：文件未保存填充后的形状"),
        NONE,
    ),
    (
        " parts without a ",
        key!("部分元件缺少定义，未显示"),
        key!("{n} 个元件缺少定义，未显示"),
    ),
    (
        "a dimension was not drawn",
        key!("部分尺寸标注未显示"),
        NONE,
    ),
    ("Barcodes are drawn as text", key!("条形码显示为文字"), NONE),
    (
        "Boards embedded in this one",
        key!("嵌入的其他电路板未显示"),
        NONE,
    ),
    (
        "objects of other kinds are not drawn",
        key!("部分类型的图形不受支持，未显示"),
        NONE,
    ),
    (
        "-cache.lib is not beside",
        key!("缺少符号库文件（-cache.lib），部分元件符号显示为方框"),
        NONE,
    ),
    (
        "Some symbols are missing",
        key!("部分元件符号缺少定义，显示为方框"),
        NONE,
    ),
    ("Sheet file ", key!("缺少部分子图文件"), NONE),
    ("contains itself", NONE, NONE),
    ("reference cycle", NONE, NONE),
    (
        "nested too deeply",
        key!("图块嵌套过深，部分内容未显示"),
        NONE,
    ),
    ("linetype ", NONE, NONE),
    ("is not defined", key!("部分图块缺少定义，未显示"), NONE),
    ("control polygon", key!("部分样条曲线的形状不准确"), NONE),
    ("drawn solid", key!("部分填充图案显示为纯色"), NONE),
    (
        "drawn as filled rectangles",
        key!("图形过多，缩小时以方块表示"),
        NONE,
    ),
    (
        "unknown commands skipped",
        key!("已跳过无法识别的指令"),
        NONE,
    ),
    ("skipped a ", key!("已跳过损坏的数据"), NONE),
    // 太大、太多的。
    ("too much tag text", NONE, NONE),
    ("too many", key!("内容过多，仅显示一部分"), NONE),
    (" limit", key!("内容过多，仅显示一部分"), NONE),
    (" array was cut", key!("内容过多，仅显示一部分"), NONE),
    ("cut short after", key!("内容过多，仅显示一部分"), NONE),
    ("only the first", key!("内容过多，仅显示一部分"), NONE),
    ("only its first", key!("内容过多，仅显示一部分"), NONE),
    // 没读完的。
    ("stopped at line", key!("文件不完整，末尾数据缺失"), NONE),
    ("ends inside", key!("文件不完整，末尾数据缺失"), NONE),
    ("truncated", key!("文件不完整，末尾数据缺失"), NONE),
    (
        "the header promises",
        key!("文件不完整，末尾数据缺失"),
        NONE,
    ),
    // 地图自己的说法。
    (
        "update to a chart cell",
        key!("此文件为海图更新，仅包含变更部分；完整海图请打开同名的 .000 文件"),
        NONE,
    ),
    (
        "network links are not followed",
        key!("网络链接中的内容未加载"),
        NONE,
    ),
    (
        "ground overlays are not shown",
        key!("地面叠加图像未显示"),
        NONE,
    ),
    (
        "geometries are not shown",
        key!("部分类型的图形不受支持，未显示"),
        NONE,
    ),
    (
        "drawn as stored",
        key!("部分图层使用其他坐标系，位置可能不准确"),
        NONE,
    ),
    (
        "different coordinate systems",
        key!("部分图层使用其他坐标系，位置可能不准确"),
        NONE,
    ),
    ("(.dbf) is unreadable", key!("属性表已损坏，无法读取"), NONE),
    (
        "no attribute table (.dbf)",
        key!("缺少属性表文件（.dbf）"),
        NONE,
    ),
    (
        "no attribute file (.mid)",
        key!("缺少属性表文件（.mid）"),
        NONE,
    ),
    (
        "could not be projected",
        key!("部分位置无法换算，未显示"),
        NONE,
    ),
    ("have no position", NONE, NONE),
    ("nodes outside the file", NONE, NONE),
    ("heights and measures", NONE, NONE),
    ("nested columns are not shown", NONE, NONE),
    ("layer ", key!("部分图层无法读取，未显示"), NONE),
    // 坏了的。
    (
        "checksum does not match",
        key!("文件校验不一致，数据可能已损坏"),
        NONE,
    ),
    (
        "wrong checksum",
        key!("已跳过损坏的数据"),
        key!("已跳过 {n} 处损坏的数据"),
    ),
    (
        "damaged records",
        key!("已跳过损坏的数据"),
        key!("已跳过 {n} 处损坏的数据"),
    ),
    ("damaged", key!("已跳过损坏的数据"), NONE),
    ("unreadable", key!("已跳过损坏的数据"), NONE),
    ("points outside", key!("已跳过损坏的数据"), NONE),
    ("negative length", key!("已跳过损坏的数据"), NONE),
    ("is not a Feature", key!("已跳过损坏的数据"), NONE),
    ("has no definition", key!("已跳过损坏的数据"), NONE),
];

/// 谱图、波形的库说的。
const IN_SPECTRA: &[(&str, Key, Key)] = &[
    ("noise figures", key!("噪声系数未显示"), NONE),
    ("nly the first", key!("内容过多，仅显示一部分"), NONE),
    ("truncated", key!("文件不完整，末尾数据缺失"), NONE),
    ("cut short", key!("文件不完整，末尾数据缺失"), NONE),
    ("file ends", key!("文件不完整，末尾数据缺失"), NONE),
    ("incomplete point", key!("文件不完整，末尾数据缺失"), NONE),
    ("points but holds", key!("文件不完整，末尾数据缺失"), NONE),
    ("fewer X values", key!("已跳过损坏的数据"), NONE),
    ("skipped", key!("已跳过损坏的数据"), NONE),
    (
        "failed their",
        key!("部分数据未通过校验，文件可能已损坏"),
        NONE,
    ),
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

/// 给用户看的一句，填上数；原文没写是几个的就不说。
fn say(bare: Key, counted: Key, n: &str) -> String {
    if n.is_empty() || counted.is_empty() {
        bare.text().to_owned()
    } else {
        fill(counted.text(), &[("n", &n)])
    }
}

/// 自己写的备注前面的记号，[`of_notes`] 照原样给用户看。
const OWN: char = '\u{1}';

/// 自己写进模型备注里的话。
pub(crate) fn own(note: impl std::fmt::Display) -> String {
    format!("{OWN}{note}")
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
            t!("仅显示相机内嵌的预览图，暂不支持此 RAW 格式")
        } else {
            t!("仅显示文件内嵌的预览图，暂不支持读取其内容")
        };
        out.push(what.to_owned());
    }
    // 有 Edge 就整个交给 Ruffle 放，上游读第一帧时没读懂的不算。
    if format == Format::Swf && crate::flash::ready() {
        return out;
    }
    if format == Format::Swf {
        // “3 frames at 12 fps”：不止一帧的本来会动。
        let frames = text.find(" frames").map(|p| number(text, p));
        if frames.is_some_and(|n| n != "1" && !n.is_empty()) || text.contains("ActionScript") {
            out.push(t!("无法使用 Microsoft Edge 播放 Flash 动画，当前仅显示第一帧").into());
        }
    }
    for (english, bare, counted) in IN_CODING {
        if let Some(p) = text.find(english) {
            out.push(say(*bare, *counted, number(text, p)));
        }
    }
    out.dedup();
    out
}

/// 模型的备注里说没读全的地方。
pub(crate) fn of_notes(notes: &[String]) -> Vec<String> {
    told(notes, IN_NOTES)
}

/// 图纸和地图的备注里说没读全的地方。
pub(crate) fn of_drawing(warnings: &[String]) -> Vec<String> {
    told(warnings, IN_DRAWINGS)
}

/// 谱图的备注里说没读全的地方。
pub(crate) fn of_spectrum(warnings: &[String]) -> Vec<String> {
    told(warnings, IN_SPECTRA)
}

fn told(notes: &[String], known: &[(&str, Key, Key)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in notes {
        let t = if let Some(own) = n.strip_prefix(OWN) {
            own.to_owned()
        } else if let Some((english, bare, counted)) = known.iter().find(|(e, ..)| n.contains(e)) {
            // 数写在句子最前面，或者紧挨着这个词。
            let near = number(n, n.find(english).map_or(0, |p| n[..p].trim_end().len()));
            let first = n.split(' ').next().unwrap_or_default();
            let lead = first.bytes().all(|c| c.is_ascii_digit());
            say(
                *bare,
                *counted,
                if near.is_empty() && lead { first } else { near },
            )
        } else if LACKS.iter().any(|l| n.contains(l)) {
            t!("部分内容未显示").to_owned()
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
            "12 个图形未显示；文件不完整，末尾数据缺失"
        );
        assert_eq!(
            of(Format::Psd, "8-bit (1 adjustment layer not drawn)"),
            "1 个调整图层未生效"
        );
        // 绘图各有各的说法，单数复数都要认得。
        for (text, told) in [
            ("Visio drawing (vsdx), 1 image not drawn", "1 张图片未显示"),
            ("Visio drawing (vsdx), 3 images not drawn", "3 张图片未显示"),
            (
                "Visio drawing (vsdx), too large to draw in full",
                "内容过多，仅显示一部分",
            ),
            (
                "OpenDocument drawing, page 1, 2 objects not drawn",
                "2 个图形未显示",
            ),
            (
                "WordPerfect Graphics 2, PostScript data not drawn, 1 record not drawn, limits reached",
                "1 个图形未显示；内容过多，仅显示一部分；内嵌的 PostScript 内容未显示",
            ),
        ] {
            assert_eq!(of(Format::Visio, text), told);
        }
    }

    #[test]
    fn warnings_of_drawings() {
        let of = |n: &[&str]| of_drawing(&n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(
            of(&[
                "linetype DASH is not defined",
                "block A is not defined",
                "block B is not defined",
                "12 damaged records were skipped",
                "too many features; the rest are not shown",
                "3 records have no position and are not drawn",
                "layer roads is not shown: bad blob",
            ]),
            [
                "部分图块缺少定义，未显示",
                "已跳过 12 处损坏的数据",
                "内容过多，仅显示一部分",
                "部分图层无法读取，未显示",
            ]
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
                "7 annotations or hatches are not drawn",
                "3 SubD objects are not shown yet",
                "points and lines are not shown",
                "points, lines and curves are not shown",
                "something strange was skipped",
                &own("三维实体画成了线框"),
            ]),
            [
                "7 个标注或填充未显示",
                "3 个细分曲面未显示",
                "点和线未显示",
                "部分内容未显示",
                "三维实体画成了线框",
            ]
        );
        assert_eq!(
            of(&["2 layers not found or unreadable: a, b"]),
            ["缺少 2 个引用文件"]
        );
        // 没写是几个的就不说。
        assert_eq!(
            say(Key("部分图形未显示"), Key("{n} 个图形未显示"), ""),
            "部分图形未显示"
        );
    }
}
