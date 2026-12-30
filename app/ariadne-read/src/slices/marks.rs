//! 医生画在片子上的标注：和影像放在同一个文件夹里的呈现状态文件（GSPS）。
//!
//! 只取里面的图形和文字；文件自己定的明暗、旋转不强加给看片的人。

use std::path::PathBuf;

use specular_dicom::gsps::{Annotation, GraphicKind, PresentationState, Sizes, Units};
use specular_dicom::series::Instance;

use crate::bearings::{INK, Stroke};

/// 一个呈现状态文件最大这么多。
const MOST: u64 = 32 << 20;

/// 同一套片子的标注，和每一层影像的编号。
#[derive(Default)]
pub struct Drawn {
    states: Vec<PresentationState>,
    /// 每一层：影像的编号，第几帧（从零数）。
    pub sops: Vec<(String, u32)>,
}

impl Drawn {
    /// 说到这套片子的那些，按写的时间排。
    pub fn read(found: &[(PathBuf, Instance)], sops: Vec<(String, u32)>) -> Drawn {
        let mut states: Vec<PresentationState> = (found.iter())
            .filter(|(_, i)| i.references.iter().any(|r| sops.iter().any(|s| s.0 == *r)))
            .filter_map(|(path, _)| {
                let long = std::fs::metadata(path).ok()?.len();
                let b = (long <= MOST).then(|| std::fs::read(path).ok()).flatten()?;
                PresentationState::parse(&b).ok()
            })
            .filter(|s| !s.annotations.is_empty())
            .collect();
        states.sort_by(|a, b| a.created.cmp(&b.created));
        Drawn { states, sops }
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// 第 `at` 层上的标注；`size` 是这一层的宽和高，`fine` 是屏幕上一个点合几个像素。
    pub fn on(&self, at: usize, size: (u32, u32), fine: f64) -> Vec<Stroke> {
        let Some((sop, frame)) = self.sops.get(at) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for s in &self.states {
            let paper = Paper::new(s, sop, *frame, size);
            for a in s.annotations_for(sop, *frame) {
                let own = s.layer(&a.layer).and_then(|l| l.srgb());
                annotation(a, own.unwrap_or(INK), &paper, fine, &mut out);
            }
        }
        out
    }
}

/// 单独打开这样一个文件：里面没有画面，说清楚该开哪个。
pub fn alone(b: &[u8]) -> Option<String> {
    PresentationState::parse(b).ok()?;
    Some(t!("此文件仅保存影像上的标注，不含影像。请打开同一文件夹中的影像文件").into())
}

/// 按显示区域写的坐标（几分之几）落在存着的画面的哪儿。
struct Paper {
    area: (f64, f64, f64, f64),
    turns: u8,
    flip: bool,
}

impl Paper {
    fn new(s: &PresentationState, sop: &str, frame: u32, (w, h): (u32, u32)) -> Paper {
        let area = s.area_for(sop, frame).map(|a| a.stored_rect());
        let (turns, flip) = s.rotation_flip();
        Paper {
            area: area.unwrap_or((0.0, 0.0, f64::from(w), f64::from(h))),
            turns,
            flip,
        }
    }

    fn at(&self, units: Units, (x, y): (f64, f64)) -> (f64, f64) {
        if units == Units::Pixel {
            return (x, y);
        }
        // 显示时先左右翻，再顺时针转；这里倒着来。
        let (u, v) = match self.turns {
            1 => (y, 1.0 - x),
            2 => (1.0 - x, 1.0 - y),
            3 => (1.0 - y, x),
            _ => (x, y),
        };
        let u = if self.flip { 1.0 - u } else { u };
        let (x0, y0, x1, y1) = self.area;
        (x0 + (x1 - x0) * u, y0 + (y1 - y0) * v)
    }

    /// 一个单位合几个像素。
    fn unit(&self, units: Units) -> f64 {
        match units {
            Units::Pixel => 1.0,
            Units::Display => (self.area.2 - self.area.0).max(1.0),
        }
    }
}

fn annotation(a: &Annotation, layer: [u8; 3], paper: &Paper, fine: f64, out: &mut Vec<Stroke>) {
    // 复合图形自己会画；它们的普通画法是给不认识的软件准备的，两份只画一份。
    let known = |id: Option<u32>| id.is_some() && a.compounds.iter().any(|c| c.id == id);
    let mut add = |points: Vec<(f64, f64)>, closed, color, label: String| {
        out.push(Stroke {
            points,
            closed,
            color,
            label,
        });
    };
    for g in a.graphics.iter().filter(|g| !known(g.compound)) {
        let color = g.style.colour.unwrap_or(layer);
        let (points, closed) = g.outline();
        let points: Vec<_> = points.iter().map(|p| paper.at(g.units, *p)).collect();
        if g.kind != GraphicKind::Point {
            add(points, closed, color, String::new());
            continue;
        }
        let r = 5.0 * fine;
        for (x, y) in points {
            add(vec![(x - r, y), (x + r, y)], false, color, String::new());
            add(vec![(x, y - r), (x, y + r)], false, color, String::new());
        }
    }
    for c in &a.compounds {
        let color = c.style.colour.unwrap_or(layer);
        let k = paper.unit(c.units);
        let display = (paper.area.2 - paper.area.0).max(1.0) / k;
        let (lines, labels) = c.draw(&Sizes {
            display,
            reach: 4.0 * display,
            head: 8.0 * fine / k,
        });
        for l in lines {
            let points = l.points.iter().map(|p| paper.at(c.units, *p)).collect();
            add(points, l.closed, color, String::new());
        }
        for l in labels {
            add(vec![paper.at(c.units, l.at)], false, color, l.text);
        }
    }
    for t in a.texts.iter().filter(|t| !known(t.compound)) {
        let color = t.colour.unwrap_or(layer);
        let words = t.lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty());
        let words = words.collect::<Vec<_>>().join("\n");
        // 转过、翻过的，框的左上角不一定还在左上。
        let corner = t.bbox.map(|(u, a, b)| {
            let (a, b) = (paper.at(u, a), paper.at(u, b));
            (a.0.min(b.0), a.1.min(b.1))
        });
        let anchor = t.anchor.map(|(u, p, line)| (paper.at(u, p), line));
        let points = match (corner, anchor) {
            (Some(c), Some((p, true))) => vec![c, p],
            (Some(c), _) => vec![c],
            (None, Some((p, _))) => vec![p],
            (None, None) => continue,
        };
        add(points, false, color, words);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use specular_core::{CancelToken, Source};

    use crate::bearings::{self, Over};

    /// 一项：标签、类型、内容。
    fn put(out: &mut Vec<u8>, tag: u32, vr: &[u8; 2], v: &[u8]) {
        let mut v = v.to_vec();
        if v.len() % 2 == 1 {
            v.push(if vr == b"UI" { 0 } else { b' ' });
        }
        out.extend(((tag >> 16) as u16).to_le_bytes());
        out.extend((tag as u16).to_le_bytes());
        out.extend(vr);
        if matches!(vr, b"SQ" | b"OW") {
            out.extend([0, 0]);
            out.extend((v.len() as u32).to_le_bytes());
        } else {
            out.extend((v.len() as u16).to_le_bytes());
        }
        out.extend(v);
    }

    fn list(out: &mut Vec<u8>, tag: u32, items: &[Vec<u8>]) {
        let mut own = Vec::new();
        for i in items {
            own.extend([0xfe, 0xff, 0x00, 0xe0]);
            own.extend((i.len() as u32).to_le_bytes());
            own.extend(i);
        }
        put(out, tag, b"SQ", &own);
    }

    fn file(body: &[u8]) -> Vec<u8> {
        let mut head = Vec::new();
        put(&mut head, 0x0002_0010, b"UI", b"1.2.840.10008.1.2.1");
        let mut out = vec![0; 128];
        out.extend(b"DICM");
        put(
            &mut out,
            0x0002_0000,
            b"UL",
            &(head.len() as u32).to_le_bytes(),
        );
        out.extend(head);
        out.extend(body);
        out
    }

    fn layer() -> Vec<u8> {
        let mut w = Vec::new();
        put(&mut w, 0x0008_0016, b"UI", b"1.2.840.10008.5.1.4.1.1.2");
        put(&mut w, 0x0008_0018, b"UI", b"1.2.3.4");
        put(&mut w, 0x0008_0060, b"CS", b"CT");
        put(&mut w, 0x0020_000d, b"UI", b"1.2");
        put(&mut w, 0x0020_000e, b"UI", b"1.2.3");
        put(&mut w, 0x0020_0032, b"DS", b"0\\0\\0");
        put(&mut w, 0x0020_0037, b"DS", b"1\\0\\0\\0\\1\\0");
        put(&mut w, 0x0028_0002, b"US", &1u16.to_le_bytes());
        put(&mut w, 0x0028_0004, b"CS", b"MONOCHROME2");
        put(&mut w, 0x0028_0010, b"US", &20u16.to_le_bytes());
        put(&mut w, 0x0028_0011, b"US", &40u16.to_le_bytes());
        put(&mut w, 0x0028_0030, b"DS", b"0.5\\0.5");
        put(&mut w, 0x0028_0100, b"US", &16u16.to_le_bytes());
        put(&mut w, 0x0028_0101, b"US", &16u16.to_le_bytes());
        put(&mut w, 0x0028_0102, b"US", &15u16.to_le_bytes());
        put(&mut w, 0x0028_0103, b"US", &0u16.to_le_bytes());
        put(&mut w, 0x7fe0_0010, b"OW", &[0; 1600]);
        file(&w)
    }

    fn state() -> Vec<u8> {
        let points = |v: &[f32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let mut image = Vec::new();
        put(&mut image, 0x0008_1150, b"UI", b"1.2.840.10008.5.1.4.1.1.2");
        put(&mut image, 0x0008_1155, b"UI", b"1.2.3.4");
        let mut series = Vec::new();
        list(&mut series, 0x0008_1140, &[image]);
        put(&mut series, 0x0020_000e, b"UI", b"1.2.3");
        let mut words = Vec::new();
        put(&mut words, 0x0070_0004, b"CS", b"PIXEL");
        put(&mut words, 0x0070_0006, b"ST", b"Lesion");
        put(&mut words, 0x0070_0014, b"FL", &points(&[5.0, 6.0]));
        put(&mut words, 0x0070_0015, b"CS", b"Y");
        let mut line = Vec::new();
        put(&mut line, 0x0070_0005, b"CS", b"DISPLAY");
        put(&mut line, 0x0070_0020, b"US", &2u16.to_le_bytes());
        put(&mut line, 0x0070_0021, b"US", &2u16.to_le_bytes());
        put(
            &mut line,
            0x0070_0022,
            b"FL",
            &points(&[0.0, 0.5, 1.0, 0.5]),
        );
        put(&mut line, 0x0070_0023, b"CS", b"POLYLINE");
        let mut note = Vec::new();
        put(&mut note, 0x0070_0002, b"CS", b"TOP");
        list(&mut note, 0x0070_0008, &[words]);
        list(&mut note, 0x0070_0009, &[line]);
        let mut w = Vec::new();
        put(&mut w, 0x0008_0016, b"UI", b"1.2.840.10008.5.1.4.1.1.11.1");
        put(&mut w, 0x0008_0018, b"UI", b"9.9.9");
        put(&mut w, 0x0008_0060, b"CS", b"PR");
        list(&mut w, 0x0008_1115, &[series]);
        put(&mut w, 0x0020_000d, b"UI", b"1.2");
        put(&mut w, 0x0020_000e, b"UI", b"1.2.9");
        list(&mut w, 0x0070_0001, &[note]);
        file(&w)
    }

    #[test]
    fn a_doctors_marks_show_on_the_layer() {
        let dir = std::env::temp_dir().join(format!("ariadne-marks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.dcm"), layer()).unwrap();
        std::fs::write(dir.join("b.dcm"), state()).unwrap();
        let open = |name: &str| crate::open(Arc::new(Source::open(dir.join(name)).unwrap()));
        let s = open("a.dcm").unwrap();
        assert_eq!(bearings::overs(&*s), [(Over::Marks, true)]);
        let all = bearings::strokes(&*s, Over::Marks, [0.0; 4], 1.0);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].points, [(0.0, 10.0), (40.0, 10.0)]);
        assert_eq!(
            (&*all[1].label, &all[1].points[..]),
            ("Lesion", &[(5.0, 6.0)][..])
        );
        let v = crate::values(&*s, &CancelToken::new()).unwrap();
        assert_eq!(v.toward(1.0, 0.0).as_deref(), Some("L"));
        assert_eq!(v.toward(0.0, -1.0).as_deref(), Some("A"));
        // 标注文件自己没有画面，要说清楚。
        let told = open("b.dcm").map(|_| ()).unwrap_err();
        assert!(crate::explain(&told).contains("标注"));

        drop(s);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
