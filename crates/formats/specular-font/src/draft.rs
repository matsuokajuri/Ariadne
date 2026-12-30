//! A font made here from outlines: what a font editor's source file holds, as the OpenType
//! (CFF) font it would export, for the text stack to load.

use crate::PathEl;
use crate::type1::{Glyph, Seg, Top, build, unicode_of};

/// The names and glyphs of a font to make.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    /// The PostScript name.
    pub font_name: String,
    pub family: String,
    pub full_name: String,
    /// "Bold", "Light Italic"…
    pub style: String,
    pub copyright: String,
    pub units_per_em: f64,
    /// Above the baseline; below it, negative.
    pub ascent: f64,
    pub descent: f64,
    pub italic_angle: f64,
    pub glyphs: Vec<DraftGlyph>,
}

#[derive(Clone, Debug, Default)]
pub struct DraftGlyph {
    pub name: String,
    /// What it stands for; without any, what its name says.
    pub chars: Vec<u32>,
    pub advance: f64,
    /// Font units, y up.
    pub path: Vec<PathEl>,
}

fn segs(path: &[PathEl]) -> Vec<Seg> {
    let mut out = Vec::with_capacity(path.len());
    let mut at = (0.0f64, 0.0f64);
    for el in path {
        let to = |x: f32, y: f32| (f64::from(x), f64::from(y));
        match *el {
            PathEl::MoveTo(x, y) => {
                at = to(x, y);
                out.push(Seg::Move(at.0, at.1));
            }
            PathEl::LineTo(x, y) => {
                at = to(x, y);
                out.push(Seg::Line(at.0, at.1));
            }
            PathEl::QuadTo(a, b, x, y) => {
                let (c, end) = (to(a, b), to(x, y));
                let two = |p: f64, c: f64| p + (c - p) * 2.0 / 3.0;
                let (a, b) = (two(at.0, c.0), two(at.1, c.1));
                let (c, d) = (two(end.0, c.0), two(end.1, c.1));
                out.push(Seg::Curve(a, b, c, d, end.0, end.1));
                at = end;
            }
            PathEl::CubicTo(a, b, c, d, x, y) => {
                let ((a, b), (c, d)) = (to(a, b), to(c, d));
                at = to(x, y);
                out.push(Seg::Curve(a, b, c, d, at.0, at.1));
            }
            // Contours of a charstring close themselves.
            PathEl::Close => {}
        }
    }
    out
}

impl Draft {
    /// The font as an OpenType file. Glyphs past the 65,535th are left out.
    pub fn to_opentype(&self) -> Vec<u8> {
        let mut glyphs: Vec<(String, Glyph)> = Vec::with_capacity(self.glyphs.len() + 1);
        let mut map: Vec<(u32, u16)> = Vec::new();
        let first = self.glyphs.iter().position(|g| g.name == ".notdef");
        let own = |g: &DraftGlyph| Glyph {
            segs: segs(&g.path),
            width: g.advance,
        };
        let notdef = first.map_or_else(Glyph::default, |i| own(&self.glyphs[i]));
        glyphs.push((".notdef".into(), notdef));
        for (i, g) in self.glyphs.iter().enumerate() {
            if Some(i) == first || glyphs.len() >= 0xFFFF {
                continue;
            }
            let id = glyphs.len() as u16;
            if g.chars.is_empty() {
                map.extend(unicode_of(&g.name).map(|c| (c, id)));
            } else {
                map.extend(g.chars.iter().map(|c| (*c, id)));
            }
            glyphs.push((g.name.clone(), own(g)));
        }
        map.retain(|m| m.0 != 0 && m.0 <= 0x10_FFFF);
        map.sort();
        map.dedup_by_key(|m| m.0);
        let em = self.units_per_em;
        let em = if em >= 16.0 { em.min(16384.0) } else { 1000.0 };
        let text = |s: &str| Some(s.to_owned()).filter(|s| !s.is_empty());
        let widths: Vec<f64> = (glyphs.iter())
            .map(|g| g.1.width)
            .filter(|w| *w > 0.0)
            .collect();
        let top = Top {
            font_name: self.font_name.clone(),
            family: text(&self.family),
            full: text(&self.full_name),
            weight: text(&self.style),
            notice: text(&self.copyright),
            italic_angle: self.italic_angle,
            fixed_pitch: widths.len() > 10 && widths.iter().all(|w| *w == widths[0]),
            underline_position: -em * 0.1,
            underline_thickness: em * 0.05,
            matrix: Some(vec![1.0 / em, 0.0, 0.0, 1.0 / em, 0.0, 0.0]),
            bbox: self.bounds(),
            ..Top::default()
        };
        build(&top, &glyphs, &map)
    }

    /// Lines are as high as the source says, and the widest and farthest glyphs fit.
    fn bounds(&self) -> [f64; 4] {
        let mut b = [0.0, self.descent.min(0.0), 0.0, self.ascent.max(0.0)];
        if b[1] == b[3] {
            (b[1], b[3]) = (-self.units_per_em * 0.2, self.units_per_em * 0.8);
        }
        for el in self.glyphs.iter().flat_map(|g| &g.path) {
            if let PathEl::MoveTo(x, _)
            | PathEl::LineTo(x, _)
            | PathEl::QuadTo(_, _, x, _)
            | PathEl::CubicTo(_, _, _, _, x, _) = el
            {
                b[0] = f64::from(*x).min(b[0]);
                b[2] = f64::from(*x).max(b[2]);
            }
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_of_two_glyphs() {
        let square = |x: f32, w: f32| {
            vec![
                PathEl::MoveTo(x, 0.0),
                PathEl::LineTo(x + w, 0.0),
                PathEl::QuadTo(x + w, w, x, w),
                PathEl::Close,
            ]
        };
        let glyph = |name: &str, chars: &[u32], x: f32| DraftGlyph {
            name: name.into(),
            chars: chars.to_vec(),
            advance: 600.0,
            path: square(x, 300.0),
        };
        let d = Draft {
            font_name: "Test-Bold".into(),
            family: "Test".into(),
            full_name: "Test Bold".into(),
            style: "Bold".into(),
            units_per_em: 2048.0,
            ascent: 1600.0,
            descent: -400.0,
            glyphs: vec![
                glyph("A", &[], 0.0),
                glyph("smile", &[0x1F600, 0x41F], 30.0),
                glyph("part", &[], 5.0),
            ],
            ..Draft::default()
        };
        let file = crate::open(&d.to_opentype(), Default::default()).unwrap();
        let f = &file.faces[0];
        assert_eq!(f.names.family, "Test");
        assert_eq!(f.metrics.units_per_em, 2048);
        assert_eq!(f.glyph_index('A'), Some(1));
        assert_eq!(f.glyph_index('П'), Some(2));
        assert_eq!(f.glyph_index('\u{1F600}'), Some(2));
        assert_eq!(f.advance(2), Some(600));
        assert_eq!(f.glyph_name(3).as_deref(), Some("part"));
        let o = f.outline(2).unwrap();
        assert_eq!((o.bbox[0], o.bbox[2]), (30.0, 330.0));
    }
}
