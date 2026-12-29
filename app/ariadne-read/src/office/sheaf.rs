//! 别处换好的一页页网页，每页大小各不相同（OneNote、Publisher），排成一份。

use std::sync::Arc;

use specular_core::Source;
use specular_decode::{ContentsEntry, Result, Session};

use super::draw::{Pictures, r2};
use super::{Book, Leaf};
use crate::web::{Parts, Typesetter};

const SCRIPT: &str = include_str!("sheaf.js");

/// 一页。
pub struct Sheet {
    pub title: String,
    /// 目录里第几层，从 0 起。
    pub depth: u8,
    /// 目录里排在它前面、没有自己的页的几条（分区的名字）：名字、第几层。
    pub over: Vec<(String, u8)>,
    /// 里面只有一个元素，和页面一样大。
    pub html: String,
    /// 宽和高，磅。
    pub size: (f64, f64),
}

#[derive(Default)]
pub struct Sheaf<'a> {
    pub sheets: Vec<Sheet>,
    /// 页面里写作 `pic:0`、`pic:1` 的图片。
    pub pictures: Vec<&'a [u8]>,
    pub css: &'a str,
    /// 排好以后先跑的脚本，里面有一个 `flow()`。
    pub script: &'a str,
    /// 内容比页面大时，页面跟着变大。
    pub grow: bool,
}

impl Sheaf<'_> {
    /// 第二个是换不成浏览器认识的图片有几张。
    fn document(&self) -> (String, usize) {
        let mut s = String::from("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>");
        s.push_str(
            "html,body{margin:0;padding:0;background:#fff;-webkit-print-color-adjust:exact;\
             print-color-adjust:exact}.sheet{position:relative;overflow:hidden;contain:strict;\
             break-after:page;break-inside:avoid}.sheet:last-of-type{break-after:auto}\
             .miss{display:flex;align-items:center;justify-content:center;\
             border:.75pt dashed #999;color:#666;font:10pt/1.4 'Microsoft YaHei',sans-serif;\
             text-align:center;box-sizing:border-box}",
        );
        s.push_str(self.css);
        s.push_str("</style></head><body>");
        for p in &self.sheets {
            let (w, h) = (r2(p.size.0), r2(p.size.1));
            s.push_str(&format!(
                "<div class=\"sheet\" style=\"width:{w}pt;height:{h}pt\">"
            ));
            s.push_str(&p.html);
            s.push_str("</div>");
        }
        // 排不出来的留个空的，号码不能错开。
        let list: Vec<Option<String>> = (self.pictures.iter())
            .map(|b| {
                let mut one = Pictures::default();
                one.add(b)?;
                one.list.pop().map(|p| p.0)
            })
            .collect();
        let unread = list.iter().filter(|d| d.is_none()).count();
        Pictures::write(list.iter().map(|d| d.as_deref().unwrap_or("")), &mut s);
        let lost = serde_json::Value::from(t!("图片未显示"));
        s.push_str(&format!("<script>const GROW={},LOST={lost};\n", self.grow));
        s.push_str(self.script);
        s.push('\n');
        s.push_str(SCRIPT);
        s.push_str("</script></body></html>");
        (s, unread)
    }
}

/// 边写网页边启动浏览器：先 [`Press::start`]，网页好了再 [`Press::bind`]。
pub struct Press(Option<Typesetter>);

/// 排好的一份里没显示出来的。
#[derive(Default)]
pub struct Lacks {
    /// 几张图片已经知道没有数据。
    pub pictures: usize,
    /// 别的话。
    pub told: Vec<String>,
    /// `flow()` 数出来的不是零时说什么。
    pub over: Option<fn(u64) -> String>,
}

impl Press {
    pub fn start() -> Press {
        Press(crate::web::typesetter())
    }

    pub fn bind(
        self,
        source: &Arc<Source>,
        sheaf: Sheaf<'_>,
        lacks: Lacks,
    ) -> Result<Arc<dyn Session>> {
        let tagged = crate::web::tagged();
        let (html, unread) = sheaf.document();
        let (pdf, seen) = self
            .0
            .ok_or_else(|| crate::told(t!("排版需要 Microsoft Edge，但未在此计算机上找到")))?
            .typeset_all(&html, tagged)?;
        crate::web::printed(source, tagged);
        let mut torn = Vec::new();
        let lost = seen["lost"].as_u64().unwrap_or(0).max(unread as u64) + lacks.pictures as u64;
        if lost > 0 {
            torn.push(tf!("{n} 张图片未显示", n = lost));
        }
        let over = seen["over"].as_u64().unwrap_or(0);
        torn.extend(lacks.over.filter(|_| over > 0).map(|say| say(over)));
        torn.extend(lacks.told);
        session(source, pdf, &sheaf.sheets, torn)
    }
}

fn session(
    source: &Arc<Source>,
    pdf: Parts,
    sheets: &[Sheet],
    torn: Vec<String>,
) -> Result<Arc<dyn Session>> {
    let inner = crate::chain::open(source, pdf)?;
    let mut contents = Vec::new();
    for (i, p) in sheets.iter().enumerate() {
        let own = (p.title.clone(), p.depth);
        for (title, depth) in p.over.iter().chain([&own]).filter(|c| !c.0.is_empty()) {
            contents.push(ContentsEntry {
                title: title.as_str().into(),
                depth: (*depth).into(),
                page: Some(i as u32),
            });
        }
    }
    let book = Book {
        slides: false,
        notes: Vec::new(),
        hidden: Vec::new(),
        names: sheets.iter().map(|p| p.title.as_str().into()).collect(),
        contents: (contents.len() > 1).then(|| contents.into()),
        markup: None,
        remarks: Arc::default(),
        torn,
    };
    Ok(Arc::new(Leaf {
        inner,
        source: Arc::clone(source),
        book: Arc::new(book),
    }))
}

/// 排好的一份，加上目录和没显示出来的。
pub fn covered(
    source: &Arc<Source>,
    inner: Arc<dyn Session>,
    contents: Vec<ContentsEntry>,
    torn: Vec<String>,
) -> Arc<dyn Session> {
    let book = Book {
        slides: false,
        notes: Vec::new(),
        hidden: Vec::new(),
        names: Vec::new(),
        contents: (contents.len() > 1).then(|| contents.into()),
        markup: None,
        remarks: Arc::default(),
        torn,
    };
    Arc::new(Leaf {
        inner,
        source: Arc::clone(source),
        book: Arc::new(book),
    })
}
