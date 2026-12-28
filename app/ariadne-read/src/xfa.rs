//! 动态表单（XFA）：PDF 里只有一页“请用 Adobe Acrobat 打开”，真正的内容是一份模板和填好的
//! 数据，要由程序排成一页页。排版的是 pdf.js（`components/`），在后台的 Edge 里跑，排好以后
//! 印成普通的 PDF。模板里打开时就该跑的脚本（计算、显示隐藏）在一个断了网的线程里跑，只改排版用的
//! 那份抄本；等人来点、来填才跑的不跑。

use std::io::Read;
use std::sync::Arc;

use base64::Engine;
use serde_json::json;
use specular_core::Source;
use specular_decode::remark::Unshown;
use specular_decode::{Format, Result, Session};

use crate::{keys, remarks, web};

const LAY: &str = include_str!("xfa/lay.js");
/// 跑脚本的那几份，按名字放进网页。
const SCRIPTS: [(&str, &str); 5] = [
    ("pictures", include_str!("xfa/pictures.js")),
    ("formcalc", include_str!("xfa/formcalc.js")),
    ("scripts", include_str!("xfa/scripts.js")),
    ("calc", include_str!("xfa/calc.js")),
    ("thread", include_str!("xfa/thread.js")),
];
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
    if seen["pages"].as_u64().unwrap_or(0) == 0 {
        return None;
    }
    let name = source.path().with_extension("pdf");
    let pdf = Arc::new(Source::from_vec(name, pdf));
    web::printed(&pdf, web::tagged());
    let failed = seen["failed"].as_array().map_or(0, Vec::len);
    if failed > 0 {
        specular_log::warn!(target: specular_log::DECODE, "表单脚本：{}", seen["failed"]);
        let told = t!("部分表单脚本无法运行，内容可能与 Adobe Acrobat 中不同");
        remarks::put(&pdf, vec![told.into()]);
    }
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
    for (id, js) in SCRIPTS {
        parts.push_str(&format!(
            "<script type=\"text/plain\" id=\"{id}\">{js}</script>"
        ));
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
        pdf(r##"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/"><config
xmlns="http://www.xfa.org/schema/xci/3.0/"/><template
xmlns="http://www.xfa.org/schema/xfa-template/3.0/"><subform name="form1" layout="tb"><pageSet><pageArea
name="P1" id="P1"><contentArea x="20pt" y="20pt" w="260pt" h="160pt"/><medium stock="default" short="200pt"
long="300pt" orientation="landscape"/></pageArea></pageSet><subform name="A" w="260pt" h="100pt"><field name="who"
x="10pt" y="10pt" w="200pt" h="20pt"><ui><textEdit/></ui><font typeface="Arial" size="12pt"/><caption
reserve="60pt"><value><text>Name:</text></value></caption></field></subform><subform name="B" w="260pt"
h="100pt"><draw x="10pt" y="10pt" w="200pt" minH="20pt"><value><exData
contentType="text/html"><body xmlns="http://www.w3.org/1999/xhtml"><p><b>Second</b> <i>page</i></p></body></exData></value></draw></subform></subform></template><xfa:datasets
xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form1><A><who>Zhang San</who></A></form1></xfa:data></xfa:datasets></xdp:xdp>"##)
    }

    fn pdf(template: &str) -> Vec<u8> {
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
        assert!(remarks::of(s.as_ref()).is_empty());
    }

    /// 两行明细、合计、说明和页码都由脚本来填；`extra` 是另加的一个字段。
    fn scripted(state: &str, extra: &str, saved: &str) -> String {
        let field = |name: &str, y: u32, more: &str| {
            format!(
                "<field name=\"{name}\" x=\"10pt\" y=\"{y}pt\" w=\"240pt\" h=\"14pt\"><ui><textEdit/></ui>\
                 <font typeface=\"Arial\" size=\"9pt\"/>{more}</field>"
            )
        };
        let fc = |t: &str| format!("<calculate><script>{t}</script></calculate>");
        let js = |when: &str, t: &str| {
            format!(
                "<event {when}><script contentType=\"application/x-javascript\">{t}</script></event>"
            )
        };
        let start = "activity=\"initialize\"";
        let money = "<format><picture>num{$z,zz9.99}</picture></format>";
        let row = [
            field("Qty", 0, ""),
            field("Price", 15, ""),
            field("Amount", 30, &(fc("Qty * Price") + money)),
        ]
        .concat();
        let page_number = field(
            "No",
            2,
            &js(
                "activity=\"ready\" ref=\"$layout\"",
                "this.rawValue = 'Sheet ' + xfa.layout.page(this) + ' of ' + xfa.layout.pageCount();",
            ),
        );
        let hidden = field(
            "Note",
            60,
            &js(
                start,
                "if (Total.rawValue == null &amp;&amp; Lib.big(200)) { this.presence = 'visible'; \
                 this.rawValue = 'Shown by script'; }",
            ),
        )
        .replace("name=\"Note\"", "name=\"Note\" presence=\"hidden\"");
        let foot = [
            field("Total", 0, &(fc("Sum(Row[*].Amount)") + money)),
            field("Day", 15, "<value><date>2024-05-01</date></value><format><picture>date{D MMMM YYYY}</picture></format>"),
            field("Kept", 30, &js(start, "this.rawValue = 'overwritten';")),
            field("More", 45, &js(start, "_Row.addInstance(1); this.rawValue = 'rows ' + _Row.count;")),
            hidden,
            extra.to_owned(),
        ]
        .concat();
        let template = format!(
            "<template xmlns=\"http://www.xfa.org/schema/xfa-template/3.0/\"><subform name=\"form1\" \
             layout=\"tb\" {state}><variables><script name=\"Lib\" \
             contentType=\"application/x-javascript\">var least = 100; function big(n) {{ return n &gt; least; }}\
             </script></variables><pageSet><pageArea name=\"P1\" id=\"P1\"><contentArea x=\"20pt\" y=\"20pt\" \
             w=\"260pt\" h=\"160pt\"/><medium stock=\"default\" short=\"200pt\" long=\"300pt\" \
             orientation=\"landscape\"/>{page_number}</pageArea></pageSet><subform name=\"Row\" w=\"260pt\" \
             h=\"50pt\"><occur min=\"0\" max=\"-1\"/>{row}</subform><subform name=\"Foot\" w=\"260pt\" \
             h=\"100pt\">{foot}</subform></subform></template>"
        );
        let row = |q: u32, p: &str| format!("<Row><Qty>{q}</Qty><Price>{p}</Price></Row>");
        let data = format!(
            "<form1>{}{}<Foot><Kept>As it was</Kept></Foot></form1>",
            row(3, "7.5"),
            row(400, "3")
        );
        format!(
            "<xdp:xdp xmlns:xdp=\"http://ns.adobe.com/xdp/\"><config \
             xmlns=\"http://www.xfa.org/schema/xci/3.0/\"/>{template}<xfa:datasets \
             xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"><xfa:data>{data}</xfa:data>\
             </xfa:datasets>{saved}</xdp:xdp>"
        )
    }

    fn all_text(s: &dyn Session) -> Vec<String> {
        (0..s.page_count())
            .map(|n| {
                let page = s.open_page(n).unwrap();
                let text = page.page_text(&specular_core::CancelToken::new());
                text.unwrap().unwrap().chars.iter().collect()
            })
            .collect()
    }

    #[test]
    fn scripts_reckon_show_and_number() {
        if web::typesetter().is_none() {
            return;
        }
        let source = Source::from_vec("算.pdf", pdf(&scripted("", "", "")));
        let s = crate::open(Arc::new(source)).unwrap();
        let text = all_text(s.as_ref());
        assert_eq!(text.len(), 2, "{text:?}");
        assert!(text[0].contains("Sheet 1 of 2") && text[1].contains("Sheet 2 of 2"));
        let all = text.concat();
        for want in [
            "$22.50",
            "$1,200.00",
            "$1,222.50",
            "1 May 2024",
            "As it was",
            "rows 3",
            "Shown by script",
        ] {
            assert!(all.contains(want), "{want}: {text:?}");
        }
        assert!(!all.contains("overwritten"));
        assert!(remarks::of(s.as_ref()).is_empty());
    }

    /// 停不下来的脚本不会拖住表单；存着的显示状态比脚本算的更要紧。
    #[test]
    fn scripts_that_never_end_and_saved_states() {
        if web::typesetter().is_none() {
            return;
        }
        let stuck = "<field name=\"Stuck\" w=\"9pt\" h=\"9pt\"><event activity=\"initialize\"><script \
                     contentType=\"application/x-javascript\">while (true) {}</script></event></field>";
        let source = Source::from_vec("停.pdf", pdf(&scripted("", stuck, "")));
        let s = crate::open(Arc::new(source)).unwrap();
        assert!(all_text(s.as_ref()).concat().contains("As it was"));
        assert_eq!(remarks::of(s.as_ref()).len(), 1);

        let state = "<form xmlns=\"http://www.xfa.org/schema/xfa-form/2.8/\"><subform name=\"form1\">\
                     <subform name=\"Row\"/><subform name=\"Row\"/><subform name=\"Foot\"><field \
                     name=\"Note\" presence=\"hidden\"/><field name=\"Day\" presence=\"invisible\"/>\
                     </subform></subform></form>";
        let saved = scripted("restoreState=\"auto\"", "", state);
        let source = Source::from_vec("存.pdf", pdf(&saved));
        let s = crate::open(Arc::new(source)).unwrap();
        let all = all_text(s.as_ref()).concat();
        assert!(
            all.contains("rows 3") && !all.contains("Shown by script"),
            "{all}"
        );
        assert!(!all.contains("May 2024"), "{all}");
    }
}
