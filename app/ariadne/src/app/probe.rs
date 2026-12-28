//! 图片和扫描片上指着的地方：坐标、颜色和数值，两点之间多远；还有信息面板里的直方图。

use ariadne_read::{Values, trim};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use specular_decode::Session;

use super::look::neat;
use super::*;

/// 直方图画多大。
const GRAPH: (u32, u32) = (512, 144);

/// 这一幅的原始数值。
#[derive(Default)]
pub(super) struct Probe {
    /// 是哪一幅的；读着的时候就记下了。
    of: Option<Arc<dyn Session>>,
    values: Option<Values>,
    /// 指针最后停在画面的哪儿（几分之几）。
    last: Option<(f64, f64)>,
}

impl App {
    /// 能测量的画面。
    pub(super) fn measures(&self) -> bool {
        match self.desk() {
            Desk::Drawing | Desk::Map => true,
            Desk::Picture | Desk::Scan => self.item.as_ref().is_some_and(|i| i.scene.is_none()),
            _ => false,
        }
    }

    /// 图片和扫描片，不是图纸。
    pub(super) fn probes(&self) -> bool {
        matches!(self.desk(), Desk::Picture | Desk::Scan)
    }

    /// 有原始数值的，在后台读出来；换了一层就重新读。
    pub(super) fn ask_values(&mut self) {
        let Some(s) = self.item.as_ref().map(|i| Arc::clone(&i.session)) else {
            return;
        };
        if self.probe.of.as_ref().is_some_and(|o| Arc::ptr_eq(o, &s)) {
            return;
        }
        self.probe.of = Some(Arc::clone(&s));
        self.probe.values = None;
        let visit = self.visit;
        self.work("ariadne-values", move || {
            let v = ariadne_read::values(&*s, &specular_core::CancelToken::new())?;
            Some(Reply::Values(visit, s, v))
        });
    }

    pub(super) fn values_read(&mut self, of: &Arc<dyn Session>, v: Values) {
        if self.probe.of.as_ref().is_some_and(|o| Arc::ptr_eq(o, of)) {
            self.probe.values = Some(v);
            self.show_ruler();
            if let Some(at) = self.probe.last {
                self.probe_at(at);
            }
        }
    }

    pub(super) fn drop_probe(&mut self) {
        self.probe = Probe::default();
        self.probe_text("", None);
    }

    /// 画面（转过来看的，先转回去）的几分之几处，是图上的第几个像素；连同图有多大。
    fn pixel(&self, at: (f64, f64)) -> Option<((f64, f64), (f64, f64))> {
        let i = self.item.as_ref()?.session.info();
        let (w, h) = i.orientation.display_size(i.width, i.height);
        let (w, h) = (f64::from(w), f64::from(h));
        let (u, v) = turned_back(at, self.turns);
        Some(((u * w, v * h), (w, h)))
    }

    /// 指着的地方是什么颜色、什么数值。
    pub(super) fn probe_at(&mut self, at: (f64, f64)) {
        self.probe.last = Some(at);
        self.ask_values();
        let inside = (0.0..1.0).contains(&at.0) && (0.0..1.0).contains(&at.1);
        let Some(((x, y), (w, h))) = self.pixel(at).filter(|_| inside) else {
            return self.probe_text("", None);
        };
        let place = format!("{}, {}", x.floor(), y.floor());
        // 正动着的，画面不在这里。
        let still = self.item.as_ref().filter(|_| self.playing.is_none());
        let colour = still.and_then(|i| i.levels.first()).and_then(|l| {
            let (lw, lh) = (l.width(), l.height());
            let of = |v: f64, long: f64, n: u32| ((v / long * f64::from(n)) as u32).min(n - 1);
            let k = of(y, h, lh) as usize * lw as usize + of(x, w, lw) as usize;
            l.as_slice().get(k).copied()
        });
        let value = self.probe.values.as_ref();
        let value = value.and_then(|v| v.at(x as u32, y as u32));
        let mut parts = vec![place];
        match (value, colour) {
            (Some(v), _) => parts.push(v),
            (None, Some(c)) => {
                parts.push(hex(c));
                parts.push(format!("{}, {}, {}", c.r, c.g, c.b));
            }
            (None, None) => {}
        }
        self.probe_text(&parts.join("    "), colour);
    }

    fn probe_text(&self, text: &str, colour: Option<Rgba8Pixel>) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        side.set_readout(text.into());
        side.set_swatch(colour.map_or(slint::Color::default(), |c| {
            slint::Color::from_argb_u8(c.a, c.r, c.g, c.b)
        }));
        side.set_swatch_text(colour.map(hex).unwrap_or_default().into());
    }

    /// 图片和扫描片上两点之间有多远：写着实际大小的说实际大小，别的说像素。
    pub(super) fn apart(&self, a: (f64, f64), b: (f64, f64)) -> Option<String> {
        let ((a, _), (b, _)) = (self.pixel(a)?, self.pixel(b)?);
        if let Some((d, unit, rough)) = self.probe.values.as_ref().and_then(|v| v.distance(a, b)) {
            let about = if rough { "≈ " } else { "" };
            return Some(format!("{about}{} {unit}", neat(d)));
        }
        let (w, h) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        let far = tf!("{n} 像素", n = trim(w.hypot(h), 0));
        Some(format!("{far}    {} × {}", trim(w, 0), trim(h, 0)))
    }

    /// 信息面板里的直方图；没有静止画面的就不要。
    pub(super) fn show_histogram(&self) {
        let still = self.item.as_ref().filter(|_| self.probes());
        let still = still.filter(|i| self.playing.is_none() && i.scene.is_none());
        // 缩小过的一级数起来快，分布几乎一样。
        let level = still.and_then(|i| {
            let big = |l: &&SharedPixelBuffer<Rgba8Pixel>| l.as_slice().len() >= 250_000;
            i.levels.iter().rfind(big).or(i.levels.first())
        });
        let graph = level.and_then(|l| graph(&count(l.as_slice())));
        self.ui()
            .global::<Side>()
            .set_histogram(graph.map(Image::from_rgba8).unwrap_or_default());
    }
}

/// 转过 `turns` 个直角以后的几分之几处，原来在哪儿。
fn turned_back((u, v): (f64, f64), turns: u8) -> (f64, f64) {
    match turns % 4 {
        1 => (v, 1.0 - u),
        2 => (1.0 - u, 1.0 - v),
        3 => (1.0 - v, u),
        _ => (u, v),
    }
}

/// 网页上的写法；不透明的不写最后两位。
fn hex(c: Rgba8Pixel) -> String {
    let own = format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b);
    if c.a == 255 {
        own
    } else {
        format!("{own}{:02X}", c.a)
    }
}

/// 红、绿、蓝每一级亮度各有多少像素；透明的不算。
fn count(px: &[Rgba8Pixel]) -> [[u32; 256]; 3] {
    let mut n = [[0; 256]; 3];
    for p in px.iter().filter(|p| p.a > 0) {
        n[0][usize::from(p.r)] += 1;
        n[1][usize::from(p.g)] += 1;
        n[2][usize::from(p.b)] += 1;
    }
    n
}

/// 画出来：三种颜色叠在一起，重合的地方是灰的。
fn graph(n: &[[u32; 256]; 3]) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    // 全黑和全白的常常特别多（黑边、过曝的天空），高矮按中间的来。
    let mid = n.iter().flat_map(|c| &c[1..255]).copied().max()?;
    let most = match mid {
        0 => n.iter().flatten().copied().max().filter(|m| *m > 0)?,
        m => m,
    };
    let (w, h) = GRAPH;
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let tall = |c: &[u32; 256], x: u32| {
        // 两级之间连着画，不要一格一格的。
        let at = f64::from(x) / f64::from(w - 1) * 255.0;
        let (k, part) = (at as usize, at.fract());
        let of = |k: usize| f64::from(c[k.min(255)]);
        let v = of(k) * (1.0 - part) + of(k + 1) * part;
        ((v / f64::from(most)).min(1.0) * f64::from(h)).ceil() as u32
    };
    let px = out.make_mut_slice();
    for x in 0..w {
        let up = [tall(&n[0], x), tall(&n[1], x), tall(&n[2], x)];
        for y in 0..h {
            let has = up.map(|u| h - y <= u);
            let [r, g, b] = match has {
                [false, false, false] => continue,
                [true, true, true] => [0x8E, 0x8E, 0x93],
                [true, true, false] => [0xC9, 0xA2, 0x27],
                [true, false, true] => [0xB0, 0x5A, 0xC8],
                [false, true, true] => [0x2B, 0xA3, 0xB0],
                [true, false, false] => [0xE0, 0x4F, 0x4F],
                [false, true, false] => [0x4C, 0xA8, 0x5A],
                [false, false, true] => [0x3D, 0x7D, 0xE0],
            };
            px[(y * w + x) as usize] = Rgba8Pixel { r, g, b, a: 255 };
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(r: u8, g: u8, b: u8, a: u8) -> Rgba8Pixel {
        Rgba8Pixel { r, g, b, a }
    }

    #[test]
    fn points_go_back_to_where_they_were() {
        // 顺时针转一次，左上角到了右上角。
        assert_eq!(turned_back((1.0, 0.0), 1), (0.0, 0.0));
        assert_eq!(turned_back((1.0, 1.0), 2), (0.0, 0.0));
        assert_eq!(turned_back((0.0, 1.0), 3), (0.0, 0.0));
        assert_eq!(turned_back((0.25, 0.5), 4), (0.25, 0.5));
    }

    #[test]
    fn colours_are_written_as_on_the_web() {
        assert_eq!(hex(px(58, 123, 213, 255)), "#3A7BD5");
        assert_eq!(hex(px(0, 0, 0, 128)), "#00000080");
    }

    #[test]
    fn the_graph_stands_on_the_counts() {
        let n = count(&[px(0, 9, 255, 255), px(0, 9, 200, 255), px(7, 7, 7, 0)]);
        assert_eq!(
            (n[0][0], n[1][9], n[2][255], n[2][200], n[0][7]),
            (2, 2, 1, 1, 0)
        );
        let g = graph(&n).unwrap();
        let at = |x: u32, y: u32| g.as_slice()[(y * GRAPH.0 + x) as usize];
        assert_eq!(at(0, 0).a, 255, "全是黑的那一列顶到了头");
        assert_eq!(at(256, 0).a, 0);
        assert!(graph(&count(&[])).is_none(), "什么都没有就不画");
        assert!(graph(&count(&[px(0, 0, 0, 255)])).is_some(), "全黑的也有");
    }
}
