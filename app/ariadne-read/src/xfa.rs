//! 动态表单（XFA）：PDF 里只有一页“请用 Adobe Acrobat 打开”，真正的内容是一份模板和填好的
//! 数据，要由程序排成一页页。排版的是 pdf.js（`components/`），在后台的 Edge 里跑，排好以后
//! 印成普通的 PDF。模板里的脚本不跑。

use std::io::Read;
use std::sync::Arc;

use base64::Engine;
use serde_json::json;
use specular_core::Source;
use specular_decode::remark::Unshown;
use specular_decode::{Format, Result, Session};

use crate::{keys, remarks, web};

const LAY: &str = include_str!("xfa/lay.js");
const STYLE: &str = include_str!("../components/xfa.css");
/// 网页里的名字和内容，都压缩过。
const PARTS: [(&str, &[u8]); 6] = [
    ("program", include_bytes!("../components/pdf.min.mjs.gz")),
    (
        "worker",
        include_bytes!("../components/pdf.worker.min.mjs.gz"),
    ),
    // 表单里没带的字体用它代替，排版也照它的宽度。
    (
        "LiberationSans-Regular.ttf",
        include_bytes!("../components/LiberationSans-Regular.ttf.gz"),
    ),
    (
        "LiberationSans-Bold.ttf",
        include_bytes!("../components/LiberationSans-Bold.ttf.gz"),
    ),
    (
        "LiberationSans-Italic.ttf",
        include_bytes!("../components/LiberationSans-Italic.ttf.gz"),
    ),
    (
        "LiberationSans-BoldItalic.ttf",
        include_bytes!("../components/LiberationSans-BoldItalic.ttf.gz"),
    ),
];
/// 表单设计软件常用、Windows 不带的字体。
const STAND_INS: &str = "@font-face{font-family:'Courier Std';src:local('Courier New')}\
    @font-face{font-family:'Courier Std';font-weight:700;src:local('Courier New Bold')}\
    @font-face{font-family:'Minion Pro';src:local('Times New Roman')}\
    @font-face{font-family:'Minion Pro';font-weight:700;src:local('Times New Roman Bold')}";
/// 占位的内容只有一两页。
const FEW: u32 = 4;

/// `s` 是照平常打开的；不是动态表单、或者排不出来时返回 `None`，照旧显示占位的那一页。
pub fn open(source: &Arc<Source>, s: &dyn Session) -> Option<Result<Arc<dyn Session>>> {
    let form = s.info().format == Format::Pdf
        && s.page_count() <= FEW
        && s.unshown().contains(&Unshown::LiveForm);
    if !form {
        return None;
    }
    let setter = web::typesetter()?;
    let (pdf, seen) = setter
        .typeset(&page(source.bytes()), web::tagged())
        .inspect_err(|e| {
            specular_log::warn!(target: specular_log::DECODE, "动态表单按原样显示：{e}");
        })
        .ok()?;
    if seen.as_u64().unwrap_or(0) == 0 {
        return None;
    }
    let name = source.path().with_extension("pdf");
    let pdf = Arc::new(Source::from_vec(name, pdf));
    web::printed(&pdf, web::tagged());
    let told = t!("动态表单按已保存的数据显示，不运行其中的脚本");
    remarks::put(&pdf, vec![told.into()]);
    Some(crate::registry().open_as(pdf, Format::Pdf))
}

fn page(form: &[u8]) -> String {
    let code = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let mut parts = String::new();
    let mut part = |id: &str, b: &[u8]| {
        parts.push_str("<script type=\"text/plain\" id=\"");
        parts.push_str(id);
        parts.push_str("\">");
        parts.push_str(&code(b));
        parts.push_str("</script>");
    };
    part("data", form);
    for (id, gz) in PARTS {
        let mut b = Vec::new();
        // 自己带着的，不会坏。
        let _ = flate2::read::GzDecoder::new(gz).read_to_end(&mut b);
        part(id, &b);
    }
    let words = json!(keys::used()).to_string().replace('<', "\\u003c");
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>@page{{margin:0}}\
         html{{-webkit-print-color-adjust:exact;print-color-adjust:exact}}body{{margin:0}}\
         .page{{position:relative;overflow:hidden;break-after:page}}\
         .page:last-of-type{{break-after:auto}}{STYLE}\
         .xfaRich b{{font-weight:bold}}.xfaRich i{{font-style:italic}}\
         .xfaRich :is(sub,sup){{font-size:smaller;line-height:0}}\
         .xfaLayer *:required{{outline:0}}{STAND_INS}</style></head><body>{parts}\
         <script>const PASSWORDS={words};{LAY}</script></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一份最小的动态表单：两页，数据另外写着，没有带字体，第二页的字有粗有斜。
    fn form() -> Vec<u8> {
        let template = r##"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/"><config
xmlns="http://www.xfa.org/schema/xci/3.0/"/><template
xmlns="http://www.xfa.org/schema/xfa-template/3.0/"><subform name="form1" layout="tb"><pageSet><pageArea
name="P1" id="P1"><contentArea x="20pt" y="20pt" w="260pt" h="160pt"/><medium stock="default" short="200pt"
long="300pt" orientation="landscape"/></pageArea></pageSet><subform name="A" w="260pt" h="100pt"><field name="who"
x="10pt" y="10pt" w="200pt" h="20pt"><ui><textEdit/></ui><font typeface="Arial" size="12pt"/><caption
reserve="60pt"><value><text>Name:</text></value></caption></field></subform><subform name="B" w="260pt"
h="100pt"><draw x="10pt" y="10pt" w="200pt" minH="20pt"><value><exData
contentType="text/html"><body xmlns="http://www.w3.org/1999/xhtml"><p><b>Second</b> <i>page</i></p></body></exData></value></draw></subform></subform></template><xfa:datasets
xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form1><A><who>Zhang San</who></A></form1></xfa:data></xfa:datasets></xdp:xdp>"##;
        let objects = [
            "<</Type/Catalog/Pages 2 0 R/NeedsRendering true/AcroForm<</Fields[]/XFA 4 0 R>>>>"
                .into(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 5 0 R/Resources<<>>>>".into(),
            format!(
                "<</Length {}>>stream\n{template}\nendstream",
                template.len()
            ),
            "<</Length 1>>stream\nn\nendstream".to_owned(),
        ];
        let mut out = String::from("%PDF-1.7\n");
        let mut at = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            at.push(out.len());
            out += &format!("{} 0 obj{o}endobj\n", i + 1);
        }
        let xref = out.len();
        out += "xref\n0 6\n0000000000 65535 f \n";
        for a in at {
            out += &format!("{a:010} 00000 n \n");
        }
        out += &format!("trailer<</Size 6/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n");
        out.into_bytes()
    }

    #[test]
    fn a_live_form_is_laid_out_with_its_data() {
        if web::typesetter().is_none() {
            return;
        }
        let source = Arc::new(Source::from_vec("表单.pdf", form()));
        let s = crate::open(source).unwrap();
        assert_eq!(s.page_count(), 2);
        let text = |s: &dyn Session| -> String {
            let page = s.page_text(&specular_core::CancelToken::new());
            page.unwrap().unwrap().chars.iter().collect()
        };
        let first = text(s.as_ref());
        assert!(
            first.contains("Name:") && first.contains("Zhang San"),
            "{first}"
        );
        let second = text(s.open_page(1).unwrap().as_ref());
        assert!(second.contains("Second page"), "{second}");
        let size = s.info();
        let size = (size.width, size.height);
        let wide = f64::from(size.0) / f64::from(size.1);
        assert!((wide - 1.5).abs() < 0.01, "{size:?}");
        assert_eq!(remarks::of(s.as_ref()).len(), 1);
    }
}
