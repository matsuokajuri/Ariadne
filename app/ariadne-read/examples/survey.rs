//! 把文件夹里的文件全部打开一遍，每个一行：格式、尺寸、页数、能不能翻页、属于哪一类。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;
use specular_core::{CancelToken, Source};
use specular_decode::{DecodeRequest, Registry};

fn walk(d: &Path, v: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, v);
        } else {
            v.push(p);
        }
    }
}

fn main() {
    ariadne_read::install();
    let mut files = Vec::new();
    let raw = std::env::args().any(|a| a == "--raw");
    for a in std::env::args().skip(1).filter(|a| a != "--raw") {
        let p = PathBuf::from(a);
        if p.is_dir() {
            walk(&p, &mut files)
        } else {
            files.push(p)
        }
    }
    let registry = Registry::default();
    let mut lines: Vec<String> = files
        .par_iter()
        .map(|p| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| look(&registry, p, raw)))
                .unwrap_or_else(|_| "崩溃".into())
                + "\t"
                + &p.display().to_string()
        })
        .collect();
    lines.sort();
    for l in lines {
        println!("{l}");
    }
    ariadne_read::tidy();
}

fn look(registry: &Registry, p: &Path, raw: bool) -> String {
    let Ok(source) = Source::open(p).map(Arc::new) else {
        return "读不到".into();
    };
    let own = !raw;
    let s = match if raw {
        registry.open(source)
    } else {
        ariadne_read::open(source)
    } {
        Ok(s) => s,
        Err(e) => {
            return format!(
                "打不开 {}",
                e.to_string()
                    .chars()
                    .take(60)
                    .collect::<String>()
                    .replace(['\n', '\t'], " ")
            );
        }
    };
    let i = s.info();
    let n = s.page_count();
    let mut v = vec![
        format!("{:?}{}", i.format, if own { "*" } else { "" }),
        format!("{}x{}", i.width, i.height),
        format!("{n}页@{}", s.page_index()),
    ];
    if n > 1 {
        let other = if s.page_index() == 0 { 1 } else { 0 };
        v.push(match s.open_page(other) {
            Ok(q) => format!(
                "能翻({:?})",
                q.page_label().and_then(|l| ariadne_read::page_name(&l))
            ),
            Err(e) => format!(
                "不能翻({})",
                e.to_string().chars().take(30).collect::<String>()
            ),
        });
        if s.modality_frame_at(other, &CancelToken::new()).is_some() {
            v.push("帧".into());
        }
    }
    if let Some(c) = s.science() {
        v.push(format!(
            "科学{:?}/{}",
            c.axes
                .iter()
                .map(|a| (a.name.as_str(), a.len))
                .collect::<Vec<_>>(),
            c.raster_only
        ));
    }
    let mut tag = |b: bool, t: &str| {
        if b {
            v.push(t.into())
        }
    };
    tag(s.research_volume().is_some(), "体");
    tag(s.prepared_volume().is_some(), "备好的体");
    tag(s.mesh().is_some(), "网格");
    tag(s.points().is_some(), "点云");
    tag(s.splats().is_some(), "泼溅");
    tag(s.molecule().is_some(), "分子");
    tag(s.tracts().is_some(), "纤维");
    tag(s.tiles3d().is_some(), "瓦片");
    tag(s.drawing().is_some(), "图纸");
    tag(s.font().is_some(), "字体");
    tag(s.text().is_some(), "文本");
    tag(s.document().is_some(), "文档");
    tag(s.animation().is_some(), "动画");
    tag(s.video().is_some(), "视频");
    tag(s.page_points().is_some(), "纸");
    if s.video().is_none() {
        let mut k = 1;
        while i.width.max(i.height) / k > 2000 && k < 8 {
            k *= 2
        }
        if let Err(e) = s.decode(&DecodeRequest::full(k), &CancelToken::new()) {
            v.push(format!(
                "画不出({})",
                e.to_string().chars().take(50).collect::<String>()
            ));
        }
    }
    v.join(" ").replace(['\n', '\t'], " ")
}
