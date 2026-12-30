//! 电路：立创 EDA（EasyEDA）的文件，和读取程序自己起的英文名怎么写。

use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::Source;
use specular_decode::{DecodeError, Format, Result, Session};
use specular_kicad::{Error, Limits, easyeda};

use crate::office::xml::Package;

/// 立创 EDA 标准版的文档也是 `.json`，看开头几个字才知道。
pub fn like(source: &Source) -> bool {
    let b = source.bytes();
    easyeda::is_standard(&b[..b.len().min(64 << 10)])
}

fn why(e: Error) -> DecodeError {
    match e {
        Error::NotThisFormat => crate::broken(),
        Error::Truncated(s) => DecodeError::Truncated(s),
        Error::Malformed(s) => DecodeError::Malformed(s),
        Error::Unsupported(s) => DecodeError::Unsupported(s),
        Error::TooLarge => DecodeError::TooLarge,
    }
}

/// 标准版的 `.json`，或专业版的工程和元件库。
pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let time = std::time::Instant::now();
    let limits = Limits::default();
    let scene = match like(source) {
        true => easyeda::standard(source.bytes(), &limits),
        false => {
            let pack = Package::open(source.bytes().to_vec()).ok_or_else(crate::broken)?;
            let names: Vec<String> = pack.files().map(str::to_owned).collect();
            easyeda::pro(&names, &|n| pack.read(n), &limits)
        }
    };
    let scene = scene.map_err(why)?;
    let board = (scene.sheets.iter())
        .any(|s| s.kind == specular_decode::drawing::specular_vector::SheetKind::Model);
    specular_decode::drawing_session(
        Arc::clone(source),
        scene,
        if board {
            Format::KicadPcb
        } else {
            Format::KicadSch
        },
        time.elapsed().as_secs_f64() * 1e3,
    )
}

/// 图纸没有名字时，读取程序按内容起的名字。
pub fn page(name: &str) -> Option<&'static str> {
    Some(match name {
        "Board" => t!("电路板"),
        "Schematic" => t!("原理图"),
        "Symbol" => t!("图纸", "元件符号"),
        "Footprint" => t!("封装"),
        _ => return None,
    })
}

/// 电路图的图层名：软件默认的名字和读取程序起的名字换成当前语言，别的照原样。
pub fn layer(name: &str) -> String {
    let own = match name {
        "Wires" => t!("导线"),
        "Buses" => t!("总线"),
        "Components" => t!("元器件"),
        "Symbols" => t!("元件符号"),
        "Pins" => t!("引脚"),
        "Pin names" | "Names" => t!("引脚名称"),
        "Labels" => t!("网络标签"),
        "Junctions" => t!("节点"),
        "Graphics" => t!("图形"),
        "Text" => t!("文字"),
        "Frame" => t!("图框"),
        "Sheets" => t!("子原理图"),
        "Comments" => t!("注释"),
        "SPICE directives" => t!("SPICE 指令"),
        "Top Layer" => t!("顶层"),
        "Bottom Layer" => t!("底层"),
        "Top Silkscreen Layer" | "Top Overlay" => t!("顶层丝印"),
        "Bottom Silkscreen Layer" | "Bottom Overlay" => t!("底层丝印"),
        "Top Solder Mask Layer" | "Top Solder" => t!("顶层阻焊"),
        "Bottom Solder Mask Layer" | "Bottom Solder" => t!("底层阻焊"),
        "Top Paste Mask Layer" | "Top Paste" => t!("顶层助焊"),
        "Bottom Paste Mask Layer" | "Bottom Paste" => t!("底层助焊"),
        "Top Assembly Layer" => t!("顶层装配"),
        "Bottom Assembly Layer" => t!("底层装配"),
        "Board Outline Layer" | "Board Shape" => t!("板框"),
        "Multi-Layer" => t!("多层"),
        "Document Layer" => t!("文档层"),
        "Mechanical Layer" => t!("机械层"),
        "Keep-Out Layer" => t!("禁止布线层"),
        "Drill Guide" | "Drill Drawing" => t!("钻孔图"),
        _ => "",
    };
    if !own.is_empty() {
        return own.to_owned();
    }
    let numbered = |head: &str| name.strip_prefix(head)?.parse::<u32>().ok();
    if let Some(n) = numbered("Inner Layer ").or_else(|| numbered("Mid-Layer ")) {
        tf!("内层 {n}", n)
    } else if let Some(n) = numbered("Internal Plane ") {
        tf!("内电层 {n}", n)
    } else if let Some(n) = numbered("Mechanical ") {
        tf!("机械层 {n}", n)
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_layers() {
        assert_eq!(layer("Top Overlay"), layer("Top Silkscreen Layer"));
        assert_ne!(layer("Mid-Layer 3"), "Mid-Layer 3");
        assert_eq!(layer("GND plane"), "GND plane");
        assert_eq!(page("Main"), None);
    }

    #[test]
    fn a_sheet_and_a_project() {
        let sheet = r##"{"docType":"1","editorVersion":"6.5","shape":
            ["W~0 0 100 0~#008800~1~0~none~g1","R~10~10~~~50~40~#FF0000~1~0~#00FF00~g2"]}"##;
        let open = |name: &str, b: Vec<u8>| crate::open(Arc::new(Source::from_vec(name, b)));
        let s = open("a.json", sheet.into()).unwrap();
        assert_eq!(s.info().format, Format::KicadSch);
        assert_eq!(s.drawing().unwrap().prepared.scene.sheets.len(), 1);
        let row = r#"["PAD","e1",0,"",1,"1",0,0,0,null,["RECT",30,40,0],[],0,0,null,1]"#;
        let pack = specular_office::fixture::zip(&[
            (
                "footprint.json",
                r#"{"footprints":{"f":{"title":"R0603"}}}"#.as_bytes(),
            ),
            ("FOOTPRINT/f.efoo", row.as_bytes()),
        ]);
        let s = open("a.elibz", pack).unwrap();
        assert_eq!(s.info().format, Format::KicadPcb);
        assert_eq!(s.drawing().unwrap().prepared.scene.sheets[0].name, "R0603");
        // 别的 JSON 还是文本。
        let s = open("b.json", br#"{"docType": 1}"#.to_vec()).unwrap();
        assert!(s.drawing().is_none());
        assert!(open("c.epro", b"PK".to_vec()).is_err());
    }
}
