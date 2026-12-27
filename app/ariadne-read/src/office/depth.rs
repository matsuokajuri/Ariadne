//! 三维格式：镜头、厚度、棱台、内阴影。
//!
//! 只画看得出来的形状变化和大致的明暗：形状按镜头转过去，厚度用一层层的侧面叠出来，
//! 棱台是沿着边的一圈亮和一圈暗。材质和灯光不算。

use std::fmt::Write;

use super::draw::{Color, EMU, Fill, Kit, Line, Look, Place, r2};
use super::geometry::{Outline, Tone};
use super::xml::{El, number};

/// 百分之一毫米合多少磅。
const HMM: f64 = 72.0 / 2540.0;

/// 预设镜头的角度：绕横轴、绕竖轴、在平面里，单位是六十分之一度。
const TURNED: [(&str, [f64; 3]); 35] = [
    ("isometricBottomDown", [2124.0, 18882.0, 17988.0]),
    ("isometricBottomUp", [2124.0, 2718.0, 3612.0]),
    ("isometricLeftDown", [2100.0, 2700.0, 0.0]),
    ("isometricLeftUp", [19500.0, 2700.0, 0.0]),
    ("isometricOffAxis1Left", [1080.0, 3840.0, 0.0]),
    ("isometricOffAxis1Right", [1080.0, 20040.0, 0.0]),
    ("isometricOffAxis1Top", [18078.0, 18390.0, 3456.0]),
    ("isometricOffAxis2Left", [1080.0, 1560.0, 0.0]),
    ("isometricOffAxis2Right", [1080.0, 17760.0, 0.0]),
    ("isometricOffAxis2Top", [18078.0, 3210.0, 18144.0]),
    ("isometricOffAxis3Bottom", [3522.0, 18390.0, 18144.0]),
    ("isometricOffAxis3Left", [20520.0, 3840.0, 0.0]),
    ("isometricOffAxis3Right", [20520.0, 20040.0, 0.0]),
    ("isometricOffAxis4Bottom", [3522.0, 3210.0, 3456.0]),
    ("isometricOffAxis4Left", [20520.0, 1560.0, 0.0]),
    ("isometricOffAxis4Right", [20520.0, 17760.0, 0.0]),
    ("isometricRightDown", [19500.0, 18900.0, 0.0]),
    ("isometricRightUp", [2100.0, 18900.0, 0.0]),
    ("isometricTopDown", [19476.0, 2718.0, 17988.0]),
    ("isometricTopUp", [19476.0, 18882.0, 3612.0]),
    ("perspectiveAbove", [20400.0, 0.0, 0.0]),
    ("perspectiveAboveLeftFacing", [2358.0, 858.0, 20466.0]),
    ("perspectiveAboveRightFacing", [2358.0, 20742.0, 1134.0]),
    ("perspectiveBelow", [1200.0, 0.0, 0.0]),
    ("perspectiveContrastingLeftFacing", [624.0, 2634.0, 21384.0]),
    ("perspectiveContrastingRightFacing", [624.0, 18966.0, 216.0]),
    (
        "perspectiveHeroicExtremeLeftFacing",
        [486.0, 2070.0, 21426.0],
    ),
    (
        "perspectiveHeroicExtremeRightFacing",
        [486.0, 19530.0, 174.0],
    ),
    ("perspectiveHeroicLeftFacing", [20940.0, 858.0, 156.0]),
    ("perspectiveHeroicRightFacing", [20940.0, 20742.0, 21444.0]),
    ("perspectiveLeft", [0.0, 1200.0, 0.0]),
    ("perspectiveRelaxed", [18576.0, 0.0, 0.0]),
    ("perspectiveRelaxedModerately", [19488.0, 0.0, 0.0]),
    ("perspectiveRight", [0.0, 20400.0, 0.0]),
    ("perspectiveFront", [0.0; 3]),
];

/// 从哪儿看。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Camera {
    /// 绕横轴、绕竖轴、在平面里转多少度。
    turn: [f64; 3],
    /// 眼睛离多远（磅）；`None` 是平行的，不分远近。
    away: Option<f64>,
    /// 斜着看：每深一磅，往右、往下偏多少。
    slant: (f64, f64),
    /// 眼睛不正对着中心的，偏在哪儿（磅）。
    eye: (f64, f64),
}

impl Camera {
    fn read(e: &El) -> Camera {
        let name = e.at("prst").unwrap_or("orthographicFront");
        let mut c = Camera::default();
        if let Some((_, t)) = TURNED.iter().find(|t| t.0 == name) {
            c.turn = t.map(|v| v / 60.0);
        }
        let side = name
            .strip_prefix("legacyOblique")
            .or(name.strip_prefix("legacyPerspective"))
            .map(|s| (s, 0.5))
            .or(name.strip_prefix("oblique").map(|s| (s, 0.3)));
        if let Some((side, k)) = side {
            let k = if side.ends_with("Left") || side.ends_with("Right") {
                // 往角上去的，横竖两个方向分。
                if side.starts_with("Top") || side.starts_with("Bottom") {
                    k * std::f64::consts::FRAC_1_SQRT_2
                } else {
                    k
                }
            } else {
                k
            };
            c.slant = (
                if side.ends_with("Left") {
                    -k
                } else if side.ends_with("Right") {
                    k
                } else {
                    0.0
                },
                if side.starts_with("Top") {
                    -k
                } else if side.starts_with("Bottom") {
                    k
                } else {
                    0.0
                },
            );
        }
        if name.starts_with("perspective") {
            let far = match e.num("fov") {
                Some(f) => 15976.0 / (f / 60000.0 / 2.0).clamp(0.25, 89.0).to_radians().tan(),
                None if name.contains("Extreme") => 18981.0,
                None => 38451.0,
            };
            c.away = Some(far * HMM);
        }
        // 老格式直接说了偏多少（见 [`Extrusion`]）。
        let pair = |n: &str| {
            let (x, y) = e.at(n)?.split_once(' ')?;
            Some((number(x)?, number(y)?))
        };
        c.slant = pair("slant").unwrap_or(c.slant);
        c.eye = pair("eye").unwrap_or_default();
        if let Some(d) = e.num("away") {
            c.away = Some(d.max(1.0));
        }
        if let Some(r) = e.kid("rot") {
            c.turn = ["lat", "lon", "rev"].map(|n| r.num(n).unwrap_or(0.0) / 60000.0);
        }
        c
    }

    /// 正对着，看不出转过。
    fn straight(&self) -> bool {
        self.turn
            .iter()
            .all(|t| (t.rem_euclid(360.0) - 180.0).abs() > 179.99)
    }

    /// 写成 CSS 的变形；`back` 是离正面多深。先绕竖轴、再绕横轴、最后在平面里转。
    fn css(&self, back: f64) -> String {
        let mut s = String::new();
        if let Some(d) = self.away {
            let (x, y) = (r2(self.eye.0), r2(self.eye.1));
            if (x, y) == (0.0, 0.0) {
                let _ = write!(s, "perspective({}pt) ", r2(d));
            } else {
                let _ = write!(
                    s,
                    "translate({x}pt,{y}pt) perspective({}pt) translate({}pt,{}pt) ",
                    r2(d),
                    -x,
                    -y
                );
            }
        }
        let (dx, dy) = (self.slant.0 * back, self.slant.1 * back);
        if (dx, dy) != (0.0, 0.0) {
            let _ = write!(s, "translate({}pt,{}pt) ", r2(dx), r2(dy));
        }
        let [lat, lon, rev] = self.turn;
        for (axis, v) in [("Z", rev), ("X", lat), ("Y", lon)] {
            if v != 0.0 {
                let _ = write!(s, "rotate{axis}({}deg) ", r2(-v));
            }
        }
        if back != 0.0 {
            let _ = write!(s, "translateZ({}pt) ", r2(-back));
        }
        s
    }

    /// 深一磅，看上去挪多远。
    fn shift(&self) -> f64 {
        let [lat, lon, _] = self.turn.map(f64::to_radians);
        lon.sin().hypot(lon.cos() * lat.sin())
            + self.slant.0.hypot(self.slant.1)
            + self.away.map_or(0.0, |d| self.eye.0.hypot(self.eye.1) / d)
    }
}

/// 老格式、VML 和 ODF 的立体样式。长度是 EMU，角度是度，没写的照 Office 的默认值。
#[derive(Clone, Debug)]
pub struct Extrusion {
    pub depth: f64,
    /// 绕横轴、绕竖轴转多少。
    pub turn: (f64, f64),
    /// 平行的，不分远近；这时往 `skew` 的方向偏（偏深度的几成、哪个方向）。
    pub parallel: bool,
    pub skew: (f64, f64),
    /// 眼睛的位置，从 `origin`（形状大小的几成，从中心算）数起。
    pub eye: [f64; 3],
    pub origin: (f64, f64),
    pub color: Option<String>,
}

impl Default for Extrusion {
    fn default() -> Self {
        Extrusion {
            depth: 457_200.0,
            turn: (0.0, 0.0),
            parallel: true,
            skew: (0.5, -135.0),
            eye: [1_250_000.0, -1_250_000.0, 9_000_000.0],
            origin: (0.5, -0.5),
            color: None,
        }
    }
}

impl Extrusion {
    /// 换成三维格式的写法；`w`、`h` 是形状的大小。
    pub fn xml(&self, (w, h): (f64, f64)) -> String {
        let camera = if self.parallel {
            let (s, c) = self.skew.1.to_radians().sin_cos();
            format!("slant=\"{:.4} {:.4}\"", -c * self.skew.0, s * self.skew.0)
        } else {
            format!(
                "away=\"{:.2}\" eye=\"{:.2} {:.2}\"",
                self.eye[2].abs() / EMU,
                (self.eye[0] + self.origin.0 * w) / EMU,
                (self.eye[1] + self.origin.1 * h) / EMU
            )
        };
        let turn = |v: f64| (v.rem_euclid(360.0) * 60000.0).round();
        let color = self.color.as_ref().map_or(String::new(), |c| {
            format!("<extrusionClr><srgbClr val=\"{c}\"/></extrusionClr>")
        });
        format!(
            "<scene3d><camera {camera}><rot lat=\"{}\" lon=\"{}\" rev=\"0\"/></camera></scene3d><sp3d extrusionH=\"{:.0}\">{color}</sp3d>",
            turn(-self.turn.0),
            turn(self.turn.1),
            self.depth.clamp(0.0, 1e8)
        )
    }
}

/// 沿着边的斜面。
#[derive(Clone, Copy, Debug)]
struct Bevel {
    w: f64,
    /// 多陡：决定明暗的深浅。
    steep: f64,
    /// 棱角分明，不是圆的。
    hard: bool,
    /// 光从哪边来（指向光照去的方向）。
    light: (f64, f64),
}

/// 一个图形的三维格式。
#[derive(Default)]
pub struct Depth {
    camera: Camera,
    /// 厚度，和侧面的颜色。
    thick: f64,
    side: Option<Color>,
    /// 外面包的一圈边。
    rim: Option<(f64, Color)>,
    bevel: Option<Bevel>,
    /// 内阴影：颜色、模糊、偏移。
    hollow: Option<(Color, f64, (f64, f64))>,
}

impl Depth {
    pub fn read(look: &Look<'_>, props: &El, shadowed: &El, style: Option<&El>) -> Depth {
        let mut out = Depth::default();
        let scene = look.themed("scene3d", props, style);
        if let Some(c) = scene.as_ref().and_then(|(s, _)| s.kid("camera")) {
            out.camera = Camera::read(c);
        }
        if let Some((s, look)) = look.themed("sp3d", props, style) {
            out.thick = s.num("extrusionH").unwrap_or(0.0).max(0.0) / EMU;
            out.side = s.kid("extrusionClr").and_then(|c| look.color_in(c));
            let rim = s.num("contourW").unwrap_or(0.0) / EMU;
            out.rim = s
                .kid("contourClr")
                .and_then(|c| look.color_in(c))
                .filter(|_| rim > 0.0)
                .map(|c| (rim, c));
            out.bevel = s
                .kid("bevelT")
                .filter(|b| b.at("prst") != Some("none"))
                .map(|b| {
                    let v = |n: &str| b.num(n).unwrap_or(76200.0) / EMU;
                    let (w, h) = (v("w"), v("h"));
                    let dir = scene
                        .as_ref()
                        .and_then(|(s, _)| s.kid("lightRig")?.at("dir"));
                    let d = std::f64::consts::FRAC_1_SQRT_2;
                    Bevel {
                        w,
                        steep: (h / w.max(0.1)).clamp(0.25, 1.0),
                        hard: matches!(
                            b.at("prst"),
                            Some("angle" | "hardEdge" | "slope" | "cross" | "coolSlant" | "riblet")
                        ),
                        light: match dir {
                            Some("tl") => (d, d),
                            Some("tr") => (-d, d),
                            Some("l") => (1.0, 0.0),
                            Some("r") => (-1.0, 0.0),
                            Some("bl") => (d, -d),
                            Some("br") => (-d, -d),
                            Some("b") => (0.0, -1.0),
                            _ => (0.0, 1.0),
                        },
                    }
                })
                .filter(|b| b.w > 0.0);
        }
        if let Some((s, look)) = look.effect("innerShdw", shadowed, style)
            && let Some(c) = look.color_in(&s)
        {
            let d = s.num("dist").unwrap_or(0.0) / EMU;
            let a = (s.num("dir").unwrap_or(0.0) / 60000.0).to_radians();
            out.hollow = Some((
                c,
                s.num("blurRad").unwrap_or(0.0) / EMU / 2.0,
                (d * a.cos(), d * a.sin()),
            ));
        }
        out
    }

    /// 盖在形状上的明暗：棱台和内阴影。
    pub fn relief(&self, o: &Outline, p: &Place, kit: &mut Kit) -> String {
        let mut out = String::new();
        if let Some(b) = self.bevel {
            let w = b.w.min(p.w.min(p.h) / 2.0).max(0.1);
            let blur = w * if b.hard { 0.08 } else { 0.3 };
            for (sign, c, a) in [(1.0, 1.0, 0.6), (-1.0, 0.0, 0.4)] {
                let to = (b.light.0 * w * 0.6 * sign, b.light.1 * w * 0.6 * sign);
                let c = Color {
                    rgb: [c; 3],
                    a: a * b.steep,
                };
                out.push_str(&inside(o, p, c, blur, to, kit));
            }
        }
        if let Some((c, blur, at)) = self.hollow {
            out.push_str(&inside(o, p, c, blur, at, kit));
        }
        out
    }

    /// 形状按镜头变形；正对着的返回 `None`。
    pub fn pose(&self, p: &Place) -> Option<String> {
        if self.camera.straight() {
            return None;
        }
        Some(format!(
            "{}transform:{}rotate({}deg);",
            Place { turn: 0.0, ..*p }.css(),
            self.camera.css(0.0),
            r2(p.turn)
        ))
    }

    /// 只有镜头的变形，绕着 `p` 的中心。
    pub fn frame(&self, p: &Place) -> Option<String> {
        if self.camera.straight() {
            return None;
        }
        Some(format!(
            "{}transform:{};",
            Place { turn: 0.0, ..*p }.css(),
            self.camera.css(0.0).trim_end()
        ))
    }

    /// 露在外面的侧面，垫在形状后面：一层层往后叠。
    pub fn sides(&self, o: &Outline, p: &Place, fill: &Fill, line: Option<&Line>) -> String {
        let far = self.thick * self.camera.shift();
        let bare = matches!(fill, Fill::None);
        if far < 0.3 && self.rim.is_none() || bare && line.is_none() {
            return String::new();
        }
        let front = match fill {
            Fill::Solid(c) => Some(*c),
            Fill::Gradient { stops, .. } => Some(stops[stops.len() / 2].1),
            Fill::Pattern { fore, .. } => Some(*fore),
            Fill::Picture { .. } => Some(Color {
                rgb: [0.6; 3],
                a: 1.0,
            }),
            Fill::None => line.map(|l| l.color),
        };
        let side = self
            .side
            .or(front)
            .unwrap_or(Color::BLACK)
            .shade(-0.3)
            .css();
        let d: String = o
            .pieces
            .iter()
            .filter(|p| bare || p.tone != Tone::Empty)
            .map(|p| p.d.as_str())
            .collect();
        let flip = flipped(p);
        let layer = |back: f64, color: &str, wide: f64| {
            format!(
                r#"<svg class="g" width="{0}pt" height="{1}pt" viewBox="0 0 {0} {1}" style="transform:{2}rotate({3}deg)"><path d="{d}"{flip} fill="{4}" stroke="{color}" stroke-width="{5}" stroke-linejoin="round"/></svg>"#,
                r2(p.w.max(1.0)),
                r2(p.h.max(1.0)),
                self.camera.css(back),
                r2(p.turn),
                if bare { "none" } else { color },
                r2(wide)
            )
        };
        let own = line.map_or(0.0, |l| l.width);
        let mut out = String::new();
        if far >= 0.3 {
            // 每一层差大半磅，斜着的边看不出台阶；路径长的少叠几层。
            let most = if d.len() > 3000 { 24.0 } else { 120.0 };
            let n = (far / 0.75).ceil().clamp(1.0, most) as usize;
            for i in (1..=n).rev() {
                let back = self.thick * i as f64 / n as f64;
                out.push_str(&layer(back, &side, own));
            }
        }
        if let Some((w, c)) = self.rim {
            out.push_str(&layer(0.0, &c.css(), own + w * 2.0));
        }
        let at = Place { turn: 0.0, ..*p }.css();
        format!(r#"<div class="s" aria-hidden="true" style="{at}">{out}</div>"#)
    }
}

/// 路径绕中心翻过来。
fn flipped(p: &Place) -> String {
    if !p.flip_h && !p.flip_v {
        return String::new();
    }
    let one = |on: bool, all: f64| if on { (-1.0, r2(all)) } else { (1.0, 0.0) };
    let ((a, x), (d, y)) = (one(p.flip_h, p.w), one(p.flip_v, p.h));
    format!(r#" transform="matrix({a} 0 0 {d} {x} {y})""#)
}

/// 形状里面沿着边的一圈：形状以外的那一片往里挪、糊开，只留落在形状里的部分。
fn inside(
    o: &Outline,
    p: &Place,
    c: Color,
    blur: f64,
    (dx, dy): (f64, f64),
    kit: &mut Kit,
) -> String {
    let some = |f: &dyn Fn(Tone) -> bool| -> String {
        let list = o.pieces.iter().filter(|p| f(p.tone));
        list.map(|p| p.d.as_str()).collect()
    };
    let mut d = some(&|t| t == Tone::Plain);
    if d.is_empty() {
        d = some(&|t| t != Tone::Empty);
    }
    if d.is_empty() {
        return String::new();
    }
    // 形状转过去以后，光还是从原来的方向来。
    let (s, k) = (-p.turn).to_radians().sin_cos();
    let (dx, dy) = (dx * k - dy * s, dx * s + dy * k);
    let id = kit.id();
    let m = blur * 3.0 + dx.hypot(dy) + 2.0;
    let flip = flipped(p);
    format!(
        r##"<svg class="g dp" aria-hidden="true" width="{w}pt" height="{h}pt" viewBox="0 0 {w} {h}"><defs><clipPath id="u{id}"><path d="{d}"{flip} clip-rule="evenodd"/></clipPath><filter id="u{id}f" filterUnits="userSpaceOnUse" x="{near}" y="{near}" width="{fw}" height="{fh}"><feGaussianBlur stdDeviation="{blur}"/></filter></defs><g clip-path="url(#u{id})"><g transform="translate({dx} {dy})" filter="url(#u{id}f)"><path d="M{out} {out}H{ow}V{oh}H{out}Z{d}"{flip} fill="{c}" fill-rule="evenodd"/></g></g></svg>"##,
        w = r2(p.w.max(1.0)),
        h = r2(p.h.max(1.0)),
        near = r2(-m),
        fw = r2(p.w + 2.0 * m),
        fh = r2(p.h + 2.0 * m),
        blur = r2(blur.max(0.05)),
        dx = r2(dx),
        dy = r2(dy),
        out = r2(-2.0 * m),
        ow = r2(p.w + 2.0 * m),
        oh = r2(p.h + 2.0 * m),
        c = c.css()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 正面上的一点经过镜头落在哪儿。
    fn seen(name: &str, (x, y): (f64, f64)) -> (f64, f64) {
        let e = super::super::xml::parse(&format!("<camera prst=\"{name}\"/>")).unwrap();
        let [lat, lon, rev] = Camera::read(&e).turn.map(|t| (-t).to_radians());
        let (x, z) = (x * lon.cos(), -x * lon.sin());
        let (y, _) = (y * lat.cos() - z * lat.sin(), 0.0);
        (x * rev.cos() - y * rev.sin(), x * rev.sin() + y * rev.cos())
    }

    #[test]
    fn isometric_faces_lean_as_named() {
        // 左面朝下：横边往右下斜 30 度，竖边还是竖的。
        let (x, y) = seen("isometricLeftDown", (1.0, 0.0));
        assert!((y / x - 0.577).abs() < 0.02, "{x} {y}");
        assert!(seen("isometricLeftDown", (0.0, 1.0)).0.abs() < 1e-9);
        let (x, y) = seen("isometricRightUp", (1.0, 0.0));
        assert!((y / x + 0.577).abs() < 0.02, "{x} {y}");
        // 顶面：横边往右上，竖边往左上，各 30 度。
        let (x, y) = seen("isometricTopUp", (1.0, 0.0));
        assert!(x > 0.0 && (y / x + 0.577).abs() < 0.02, "{x} {y}");
        let (x, y) = seen("isometricTopUp", (0.0, -1.0));
        assert!(x < 0.0 && (y / x - 0.577).abs() < 0.02, "{x} {y}");
    }

    #[test]
    fn plain_cameras_change_nothing() {
        for name in ["orthographicFront", "obliqueTopRight", "perspectiveFront"] {
            let e = super::super::xml::parse(&format!("<camera prst=\"{name}\"/>")).unwrap();
            assert!(Camera::read(&e).straight(), "{name}");
        }
        let e = super::super::xml::parse("<camera prst=\"obliqueTopRight\"/>").unwrap();
        let (x, y) = Camera::read(&e).slant;
        assert!(x > 0.0 && y < 0.0);
    }

    /// 老格式的立体：平行的往指定的方向偏，透视的朝眼睛那边收。
    #[test]
    fn old_solids_lean_their_way() {
        let camera = |e: &Extrusion| {
            let x = format!("<a>{}</a>", e.xml((127_000.0, 127_000.0)));
            let x = super::super::xml::parse(&x).unwrap();
            assert_eq!(
                x.kid("sp3d").and_then(|s| s.num("extrusionH")),
                Some(e.depth)
            );
            Camera::read(x.down("scene3d/camera").unwrap())
        };
        // 不说的，往右上偏深度的一半。
        let c = camera(&Extrusion::default());
        assert!((c.slant.0 - 0.3536).abs() < 1e-3 && (c.slant.1 + 0.3536).abs() < 1e-3);
        assert!(c.straight() && c.away.is_none());
        let c = camera(&Extrusion {
            parallel: false,
            turn: (18.0, -26.0),
            ..Extrusion::default()
        });
        assert_eq!(c.turn, [342.0, 334.0, 0.0]);
        assert!((c.away.unwrap() - 708.66).abs() < 0.1);
        assert!((c.eye.0 - 103.43).abs() < 0.1 && (c.eye.1 + 103.43).abs() < 0.1);
    }
}
