//! 三维场景里的文字：把一行字排好，交出每个字形的轮廓，由三维那边铺成平面。

use specular_decode::specular_mesh::letters::{Font, Glyph, Line};
use specular_drawpage::kurbo::{self, PathEl, Point};

use crate::page::{Glyphs, Mark, outlines};
use crate::typeset::{Look, Setting, setter};

/// 按多大排；交出去时缩成一个单位高。
const SIZE: f32 = 100.0;

pub fn line(text: &str, font: &Font) -> Line {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    let name = match font.family {
        "" | "SERIF" => "Times New Roman",
        "SANS" => "Arial",
        "TYPEWRITER" => "Courier New",
        name => name,
    };
    let look = Look {
        weight: if font.bold { 700.0 } else { 400.0 },
        italic: font.italic,
        ..Look::new(SIZE).family(name)
    };
    let spans = [(0..text.len(), look)];
    let lines = setter().lines(&text, &spans, &[], &Setting::default());
    let mut out = Line::default();
    for l in lines {
        out.width = out.width.max(f64::from(l.width / SIZE));
        for m in &l.marks {
            if let Mark::Glyphs(g) = m {
                out.glyphs.extend(glyphs(g));
            }
        }
    }
    out
}

/// 每个字形的轮廓，向上为正。
fn glyphs(g: &Glyphs) -> impl Iterator<Item = Glyph> {
    outlines(g).into_iter().filter_map(|path| {
        let mut all: Glyph = Vec::new();
        let put = |p: Point| [p.x / f64::from(SIZE), -p.y / f64::from(SIZE)];
        kurbo::flatten(path, 0.15, |e| match e {
            PathEl::MoveTo(p) => all.push(vec![put(p)]),
            PathEl::LineTo(p) => all.extend_last(put(p)),
            _ => {}
        });
        for l in &mut all {
            l.dedup();
            if l.len() > 1 && l.first() == l.last() {
                l.pop();
            }
        }
        all.retain(|l| l.len() > 2);
        (!all.is_empty()).then_some(all)
    })
}

trait ExtendLast {
    fn extend_last(&mut self, p: [f64; 2]);
}

impl ExtendLast for Glyph {
    fn extend_last(&mut self, p: [f64; 2]) {
        if let Some(l) = self.last_mut() {
            l.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry;
    use specular_core::Source;

    #[test]
    fn letters_have_holes_and_stand_up() {
        let l = line("Ho", &Font::default());
        assert_eq!(l.glyphs.len(), 2);
        assert_eq!((l.glyphs[0].len(), l.glyphs[1].len()), (1, 2));
        let top = l.glyphs[0][0].iter().map(|p| p[1]).fold(0.0, f64::max);
        let low = l.glyphs[0][0].iter().map(|p| p[1]).fold(1.0, f64::min);
        assert!((0.5..0.8).contains(&top) && low.abs() < 0.02, "{top} {low}");
        assert!((0.9..1.6).contains(&l.width), "{}", l.width);
    }

    /// 场景里的字是一个个铺满的面，一个也不缺。
    #[test]
    fn text_in_a_scene() {
        let src = "#VRML V2.0 utf8\nShape { geometry Text { string \"Ariadne 図面 & 8%\" \
                   fontStyle FontStyle { family \"SANS\" style \"BOLD\" } } }";
        let source = Source::from_vec("text.wrl", src.as_bytes().to_vec());
        let session = registry().open(std::sync::Arc::new(source)).unwrap();
        let mesh = &session.mesh().unwrap().mesh;
        assert!(mesh.notes.is_empty(), "{:?}", mesh.notes);
        assert_eq!(mesh.thin.segments, 0);
        assert!(mesh.triangle_count() > 300);
        assert!(mesh.bounds.max[0] > 6.0 && mesh.bounds.max[2] == 0.0);
    }
}
