//! 三维格式：镜头、厚度、棱台、内阴影。
//!
//! 形状按镜头转过去；厚度是沿着边的一个个侧面，棱台是边上一圈斜面，各自按灯光和材质
//! （[`super::light`]）算颜色。

use std::fmt::Write;

use specular_drawpage::kurbo::{self, BezPath, PathEl};

use super::draw::{self, Color, EMU, Fill, Kit, Line, Look, Place, r2};
use super::geometry::{Outline, Tone};
use super::light::{self, Shade};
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
    /// 老格式的镜头：转的是形状，灯留在原地。
    old: bool,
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
        c.old = name.starts_with("legacy") || e.at("slant").or(e.at("away")).is_some();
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

    /// 离中心 `(x, y)`、比正面深 `back` 的一点，看上去在哪儿；和 [`Camera::css`] 是同一回事。
    fn see(&self, (x, y): (f64, f64), back: f64) -> (f64, f64) {
        let [x, y, z] = light::turned([x, y, -back], self.turn);
        let (x, y) = (x + self.slant.0 * back, y + self.slant.1 * back);
        match self.away {
            Some(d) => {
                let k = d / (d - z).max(d * 0.05);
                let (ex, ey) = self.eye;
                ((x - ex) * k + ex, (y - ey) * k + ey)
            }
            None => (x, y),
        }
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
    pub lights: Lights,
}

/// 老格式的灯光和材质。
#[derive(Clone, Debug)]
pub struct Lights {
    /// 到处都有的光多亮。
    pub around: f64,
    /// 两盏灯：在形状的哪边（往右、往下、朝着人）、多亮、硬不硬。
    pub key: ([f64; 3], f64, bool),
    pub fill: ([f64; 3], f64, bool),
    /// 有没有高光，是不是金属。
    pub shine: bool,
    pub metal: bool,
}

impl Default for Lights {
    fn default() -> Self {
        Lights {
            around: 0.305,
            key: ([50000.0, 0.0, 10000.0], 0.58, true),
            fill: ([-50000.0, 0.0, 10000.0], 0.58, false),
            shine: false,
            metal: false,
        }
    }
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
            lights: Lights::default(),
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
        let l = &self.lights;
        let way = |v: [f64; 3]| format!("{:.0} {:.0} {:.0}", v[0], v[1], v[2]);
        let stuff = match (l.shine, l.metal) {
            (false, false) => "legacyMatte",
            (_, true) => "legacyMetal",
            (true, false) => "legacyPlastic",
        };
        format!(
            "<scene3d><camera {camera}><rot lat=\"{}\" lon=\"{}\" rev=\"0\"/></camera><lightRig key=\"{}\" fill=\"{}\" levels=\"{:.3} {:.3} {:.3}\" hard1=\"{}\" hard2=\"{}\"/></scene3d><sp3d extrusionH=\"{:.0}\" prstMaterial=\"{stuff}\">{color}</sp3d>",
            turn(-self.turn.0),
            turn(self.turn.1),
            way(l.key.0),
            way(l.fill.0),
            l.around.clamp(0.0, 4.0),
            l.key.1.clamp(0.0, 4.0),
            l.fill.1.clamp(0.0, 4.0),
            l.key.2,
            l.fill.2,
            self.depth.clamp(0.0, 1e8)
        )
    }
}

/// 沿着边的斜面。
#[derive(Clone, Debug)]
struct Bevel {
    w: f64,
    h: f64,
    /// 侧影是什么样的，见 [`light::slope`]。
    kind: String,
}

/// 一个图形的三维格式。
#[derive(Clone, Default)]
pub struct Depth {
    camera: Camera,
    /// 厚度，和侧面的颜色。
    thick: f64,
    side: Option<Color>,
    /// 外面包的一圈边。
    rim: Option<(f64, Color)>,
    bevel: Option<Bevel>,
    /// 灯光和材质；没有厚度、棱台，也没写材质的，不用算。
    shade: Option<Shade>,
    /// 轮廓叠着的地方也是实心的（字）。
    pub glyphs: bool,
    /// 内阴影：颜色、模糊、偏移。
    hollow: Option<(Color, f64, (f64, f64))>,
}

impl Depth {
    /// 测试用：直接从 `scene3d` 和 `sp3d` 读。
    #[cfg(test)]
    pub fn sample(xml: &str) -> Depth {
        let (theme, map, rels) = Default::default();
        let look = Look {
            theme: &theme,
            map: &map,
            rels: &rels,
            ph: None,
            group: None,
            cast: None,
        };
        let e = super::xml::parse(&format!("<spPr>{xml}</spPr>")).unwrap();
        Depth::read(&look, &e, &e, None)
    }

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
                    Bevel {
                        w: v("w"),
                        h: v("h"),
                        kind: b.at("prst").unwrap_or("circle").to_owned(),
                    }
                })
                .filter(|b| b.w > 0.0 && b.h > 0.0);
            let stuff = s.at("prstMaterial");
            if out.thick > 0.0 || out.bevel.is_some() || stuff.is_some() {
                let rig = scene.as_ref().and_then(|(s, _)| s.kid("lightRig"));
                let mut shade = Shade::read(rig, stuff, out.camera.old);
                if out.camera.old {
                    shade.stay(out.camera.turn);
                }
                out.shade = Some(shade);
            }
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

    /// 从侧面看的，或者转过去的。
    fn aside(&self) -> bool {
        !self.camera.straight() || self.camera.slant != (0.0, 0.0) || self.camera.away.is_some()
    }

    /// 形状里的字自己的三维格式。形状已经转过去的，字跟着它转。
    pub fn of_text(&self, body: &[El], look: &Look<'_>) -> Option<Depth> {
        let b = body
            .iter()
            .find(|b| b.kid("sp3d").is_some() || b.kid("scene3d").is_some())?;
        let mut d = Depth::read(look, b, &El::default(), None);
        d.glyphs = true;
        if self.aside() {
            d.camera = self.camera;
        }
        Some(d)
    }

    /// 看上去和平的不一样。
    pub fn shows(&self) -> bool {
        self.solid() || !self.camera.straight()
    }

    /// 有厚度、棱台、包边的，要照着轮廓画。
    pub fn solid(&self) -> bool {
        self.thick * self.camera.shift() >= 0.3 || self.bevel.is_some() || self.rim.is_some()
    }

    /// 盖在形状上的明暗：灯光、棱台和内阴影。
    pub fn relief(&self, o: &Outline, p: &Place, fill: &Fill, kit: &mut Kit) -> String {
        let mut out = String::new();
        if let Some(s) = &self.shade
            && let Some(c) = plain(fill, None)
        {
            let d = shown(o);
            // 有颜色的灯、不对着正面的灯，正面也变色。
            let tint = Shade::over(c, s.color(c, [0.0, 0.0, 1.0]));
            if tint.a > 0.02 && !d.is_empty() {
                let _ = write!(
                    out,
                    r#"<svg class="g dp" aria-hidden="true" width="{0}pt" height="{1}pt" viewBox="0 0 {0} {1}"><path d="{d}"{2} fill="{3}" fill-rule="{4}"/></svg>"#,
                    r2(p.w.max(1.0)),
                    r2(p.h.max(1.0)),
                    flipped(p),
                    tint.css(),
                    self.rule(),
                );
            }
            if let Some(b) = &self.bevel {
                out.push_str(&self.slopes(b, s, c, &d, p, kit).unwrap_or_default());
            }
        }
        if let Some((c, blur, at)) = self.hollow {
            out.push_str(&inside(o, p, c, blur, at, kit));
        }
        out
    }

    /// 半透明的材质，填充也透过去一些。
    pub fn thin(&self, fill: Fill) -> Fill {
        let k = 1.0 - self.shade.as_ref().map_or(0.0, Shade::clear);
        if k > 0.99 {
            return fill;
        }
        let thin = |c: Color| Color { a: c.a * k, ..c };
        match fill {
            Fill::Solid(c) => Fill::Solid(thin(c)),
            Fill::Gradient {
                mut stops,
                angle,
                round,
            } => {
                for s in &mut stops {
                    s.1 = thin(s.1);
                }
                Fill::Gradient {
                    stops,
                    angle,
                    round,
                }
            }
            f => f,
        }
    }

    fn rule(&self) -> &'static str {
        if self.glyphs { "nonzero" } else { "evenodd" }
    }

    /// 边上的一圈斜面：一点点算出朝哪边、多亮，画成一张透明的图片盖上去。
    fn slopes(
        &self,
        b: &Bevel,
        shade: &Shade,
        base: Color,
        d: &str,
        p: &Place,
        kit: &mut Kit,
    ) -> Option<String> {
        // 一磅几个点；大的形状稀一些。
        let most = if self.glyphs { 2800.0 } else { 1100.0 };
        let k = (most / p.w.max(p.h).max(1.0)).clamp(0.5, 4.0);
        let (w, h) = ((p.w * k).ceil() as usize + 2, (p.h * k).ceil() as usize + 2);
        let deep = b.w.min(p.w.max(p.h) / 2.0);
        let key = format!("{d}{b:?}{shade:?}{base:?}{}{}{w}x{h}", p.flip_h, p.flip_v);
        let index = match kit.pics.made(&key) {
            Some(i) => i,
            None => {
                let rings = rings(d, p, self.glyphs);
                let mut near = vec![(f32::INFINITY, 0.0_f32, 0.0_f32); w * h];
                for r in &rings {
                    r.near(&mut near, (w, h), k, deep);
                }
                let mut image = crate::pixels::Rgba {
                    w: w as u32,
                    h: h as u32,
                    data: vec![0; w * h * 4],
                };
                let steep = b.h / deep;
                for (px, &(far, x, y)) in image.data.chunks_exact_mut(4).zip(&near) {
                    let t = f64::from(far) / deep;
                    if t >= 1.0 {
                        continue;
                    }
                    let s = light::slope(&b.kind, t) * steep;
                    let n = light::unit([f64::from(x) * s, f64::from(y) * s, 1.0]);
                    let c = Shade::over(base, shade.color(base, n)).to_bytes();
                    px.copy_from_slice(&c);
                }
                let i = draw::png(&image).and_then(|b| kit.pics.add(&b));
                kit.pics.keep(key, i);
                i
            }
        }?;
        let id = kit.id();
        Some(format!(
            r##"<svg class="g dp" aria-hidden="true" width="{w}pt" height="{h}pt" viewBox="0 0 {w} {h}"><defs><clipPath id="u{id}"><path d="{d}"{flip} clip-rule="{rule}"/></clipPath></defs><image href="{url}" width="{iw}" height="{ih}" preserveAspectRatio="none" clip-path="url(#u{id})"/></svg>"##,
            w = r2(p.w.max(1.0)),
            h = r2(p.h.max(1.0)),
            flip = flipped(p),
            rule = self.rule(),
            url = kit.pics.list[index].0,
            iw = w as f64 / k,
            ih = h as f64 / k,
        ))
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

    /// 露在外面的侧面，垫在形状后面。
    pub fn sides(&self, o: &Outline, p: &Place, fill: &Fill, line: Option<&Line>) -> String {
        let far = self.thick * self.camera.shift();
        let bare = matches!(fill, Fill::None);
        if far < 0.3 && self.rim.is_none() || bare && line.is_none() {
            return String::new();
        }
        let side = self.side.or(plain(fill, line)).unwrap_or(Color::BLACK);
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
        if far >= 0.3 && bare {
            // 只有线的，一层层往后叠；每一层差大半磅，斜着的边看不出台阶，路径长的少叠几层。
            let most = if d.len() > 3000 { 24.0 } else { 120.0 };
            let n = (far / 0.75).ceil().clamp(1.0, most) as usize;
            let color = side.shade(-0.3).css();
            for i in (1..=n).rev() {
                let back = self.thick * i as f64 / n as f64;
                out.push_str(&layer(back, &color, own));
            }
        } else if far >= 0.3 {
            out.push_str(&self.walls(&d, p, side, own));
        }
        if let Some((w, c)) = self.rim {
            out.push_str(&layer(0.0, &c.css(), own + w * 2.0));
        }
        let at = Place { turn: 0.0, ..*p }.css();
        format!(r#"<div class="s" aria-hidden="true" style="{at}">{out}</div>"#)
    }

    /// 沿着边的一个个侧面：朝着人的才画，远的先画；颜色差不多、连着的并成一片。
    fn walls(&self, d: &str, p: &Place, side: Color, line: f64) -> String {
        let (cx, cy) = (p.w / 2.0, p.h / 2.0);
        let (sin, cos) = p.turn.to_radians().sin_cos();
        let see = |(x, y): (f64, f64), back: f64| {
            let (x, y) = (x - cx, y - cy);
            let (x, y) = self
                .camera
                .see((x * cos - y * sin, x * sin + y * cos), back);
            (x + cx, y + cy)
        };
        let (from, to) = (see((cx, cy), 0.0), see((cx, cy), self.thick));
        let shift = (to.0 - from.0, to.1 - from.1);
        // 正面背过去的，朝外的方向也反过来。
        let (a, b, c) = (
            see((0.0, 0.0), 0.0),
            see((p.w, 0.0), 0.0),
            see((0.0, p.h), 0.0),
        );
        let hand = ((b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)).signum();
        struct Wall {
            key: f64,
            tone: [u8; 3],
            front: Vec<(f64, f64)>,
            back: Vec<(f64, f64)>,
        }
        let mut walls: Vec<Wall> = Vec::new();
        let longest = p.w.max(p.h).max(1.0) / 6.0;
        for r in rings(d, p, self.glyphs) {
            let mut open = false;
            for (a, b, n) in r.edges() {
                let pieces = ((b.0 - a.0).hypot(b.1 - a.1) / longest).ceil().max(1.0);
                for i in 0..pieces as usize {
                    let at = |i: usize| {
                        let t = i as f64 / pieces;
                        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
                    };
                    let (a, b) = (at(i), at(i + 1));
                    let (a0, b0) = (see(a, 0.0), see(b, 0.0));
                    let (a1, b1) = (see(a, self.thick), see(b, self.thick));
                    // 边在屏幕上朝外的方向；后面的边落在外面，这一面才看得见。
                    let out = ((b0.1 - a0.1) * hand * r.out, -(b0.0 - a0.0) * hand * r.out);
                    let back = (
                        (a1.0 + b1.0 - a0.0 - b0.0) / 2.0,
                        (a1.1 + b1.1 - a0.1 - b0.1) / 2.0,
                    );
                    // 正好顺着看过去的，只剩一条线，不画。
                    let wide = out.0 * back.0 + out.1 * back.1;
                    if wide <= 0.05 * out.0.hypot(out.1) {
                        open = false;
                        continue;
                    }
                    let c = match &self.shade {
                        Some(s) => s.color(side, [n.0, n.1, 0.0]),
                        None => side.shade(-0.3),
                    };
                    let [r, g, b, _] = c.to_bytes();
                    let tone = [r, g, b].map(|c| (c / 5 * 5).saturating_add(2));
                    let mid = ((a0.0 + b0.0) / 2.0, (a0.1 + b0.1) / 2.0);
                    let key = mid.0 * shift.0 + mid.1 * shift.1;
                    match walls.last_mut() {
                        // 直着接下去的才并，拐过弯去的可能互相挡着。
                        Some(w) if open && w.tone == tone && w.front.len() < 6 => {
                            w.key = w.key.max(key);
                            w.front.push(b0);
                            w.back.push(b1);
                        }
                        _ => walls.push(Wall {
                            key,
                            tone,
                            front: vec![a0, b0],
                            back: vec![a1, b1],
                        }),
                    }
                    open = true;
                }
            }
        }
        walls.sort_by(|a, b| a.key.total_cmp(&b.key));
        let mut out = String::new();
        for w in &walls {
            let mut d = String::new();
            for (i, (x, y)) in w.front.iter().chain(w.back.iter().rev()).enumerate() {
                let _ = write!(d, "{}{} {}", if i == 0 { 'M' } else { 'L' }, r2(*x), r2(*y));
            }
            let c = Color::bytes(w.tone).css();
            let _ = write!(
                out,
                r#"<path d="{d}Z" fill="{c}" stroke="{c}" stroke-width="{}"/>"#,
                r2(line.max(0.25))
            );
        }
        let clear = self.shade.as_ref().map_or(0.0, Shade::clear);
        // 没另写颜色的，用的是填充的颜色，已经透过去了。
        let a = side.a * self.side.map_or(1.0, |_| 1.0 - clear);
        let faint = if a < 0.995 {
            format!(r#" opacity="{}""#, r2(a))
        } else {
            String::new()
        };
        format!(
            r#"<svg class="g" width="{0}pt" height="{1}pt" viewBox="0 0 {0} {1}"><g stroke-linejoin="round"{faint}>{out}</g></svg>"#,
            r2(p.w.max(1.0)),
            r2(p.h.max(1.0)),
        )
    }
}

/// 填充大致是什么颜色；没有填充的看线。
fn plain(fill: &Fill, line: Option<&Line>) -> Option<Color> {
    match fill {
        Fill::Solid(c) => Some(*c),
        Fill::Gradient { stops, .. } => Some(stops[stops.len() / 2].1),
        Fill::Pattern { fore, .. } => Some(*fore),
        Fill::Picture { .. } => Some(Color {
            rgb: [0.6; 3],
            a: 1.0,
        }),
        Fill::None => line.map(|l| l.color),
    }
}

/// 填了颜色的那几条轮廓。
fn shown(o: &Outline) -> String {
    let some = |f: &dyn Fn(Tone) -> bool| -> String {
        let list = o.pieces.iter().filter(|p| f(p.tone));
        list.map(|p| p.d.as_str()).collect()
    };
    let d = some(&|t| t == Tone::Plain);
    if d.is_empty() {
        some(&|t| t != Tone::Empty)
    } else {
        d
    }
}

type Spot = (f64, f64);

/// 一圈边；顺着走，`out` 是 1 的朝外在左手边（屏幕上，竖轴朝下），是 -1 的在右手边。
struct Ring {
    dots: Vec<Spot>,
    out: f64,
}

impl Ring {
    /// 一条条边：两头，和朝外的方向。
    fn edges(&self) -> impl Iterator<Item = (Spot, Spot, Spot)> {
        self.dots.windows(2).map(|w| {
            let (a, b) = (w[0], w[1]);
            let (x, y) = (b.0 - a.0, b.1 - a.1);
            let l = x.hypot(y).max(1e-9);
            (a, b, (y / l * self.out, -x / l * self.out))
        })
    }

    /// 图上离边不到 `deep` 的点：离得多远，最近的边朝哪边。
    fn near(&self, to: &mut [(f32, f32, f32)], (w, h): (usize, usize), k: f64, deep: f64) {
        let edge = deep + 1.0 / k;
        let span = |lo: f64, hi: f64, most: usize| {
            let from = ((lo - edge) * k - 0.5).floor().clamp(0.0, most as f64) as usize;
            let to = ((hi + edge) * k + 0.5).ceil().clamp(0.0, most as f64) as usize;
            from..to
        };
        for (a, b, n) in self.edges() {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = (dx * dx + dy * dy).max(1e-12);
            for row in span(a.1.min(b.1), a.1.max(b.1), h) {
                let y = (row as f64 + 0.5) / k;
                for col in span(a.0.min(b.0), a.0.max(b.0), w) {
                    let x = (col as f64 + 0.5) / k;
                    let t = (((x - a.0) * dx + (y - a.1) * dy) / l).clamp(0.0, 1.0);
                    let (px, py) = (x - a.0 - dx * t, y - a.1 - dy * t);
                    let far = px.hypot(py);
                    let at = &mut to[row * w + col];
                    if far as f32 >= at.0 {
                        continue;
                    }
                    // 正对着边的，就是边的方向；拐角上的，从那一点散开。
                    let (nx, ny) = if t > 0.0 && t < 1.0 || far < 1e-6 {
                        n
                    } else {
                        let side = if px * n.0 + py * n.1 > 0.0 { 1.0 } else { -1.0 };
                        (px / far * side, py / far * side)
                    };
                    *at = (far as f32, nx as f32, ny as f32);
                }
            }
        }
    }
}

/// 路径展成一圈圈折线，翻过来的已经翻好；`glyphs` 的叠着也算实心。
fn rings(d: &str, p: &Place, glyphs: bool) -> Vec<Ring> {
    let Ok(path) = BezPath::from_svg(d) else {
        return Vec::new();
    };
    let mut all: Vec<Vec<Spot>> = Vec::new();
    let put = |q: kurbo::Point| {
        (
            if p.flip_h { p.w - q.x } else { q.x },
            if p.flip_v { p.h - q.y } else { q.y },
        )
    };
    let fine = (p.w.max(p.h) / 4000.0).clamp(0.02, 0.2);
    kurbo::flatten(&path, fine, |e| match e {
        PathEl::MoveTo(q) => all.push(vec![put(q)]),
        PathEl::LineTo(q) => {
            if let Some(l) = all.last_mut()
                && l.last() != Some(&put(q))
            {
                l.push(put(q));
            }
        }
        _ => {}
    });
    for l in &mut all {
        if l.first() != l.last() {
            l.extend(l.first().copied());
        }
    }
    all.retain(|l| l.len() > 3 && l.iter().all(|p| p.0.is_finite() && p.1.is_finite()));
    // 绕着 `(x, y)` 转了几圈，穿过几条边。
    let wound = |(x, y): Spot| {
        let (mut turns, mut hits) = (0i32, 0u32);
        for w in all.iter().flat_map(|l| l.windows(2)) {
            let (a, b) = (w[0], w[1]);
            if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                turns += if b.1 > a.1 { 1 } else { -1 };
                hits += 1;
            }
        }
        if glyphs { turns != 0 } else { hits % 2 == 1 }
    };
    let outs: Vec<f64> = all
        .iter()
        .map(|l| {
            // 最长的那条边，看哪一侧是实心的。
            let long = |w: &&[Spot]| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
            let w = l.windows(2).max_by(|a, b| long(a).total_cmp(&long(b)));
            let Some(w) = w else { return 1.0 };
            let (x, y) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let k = 0.01 / x.hypot(y).max(1e-9);
            let (mx, my) = ((w[0].0 + w[1].0) / 2.0, (w[0].1 + w[1].1) / 2.0);
            if wound((mx + y * k, my - x * k)) {
                -1.0
            } else {
                1.0
            }
        })
        .collect();
    all.into_iter()
        .zip(outs)
        .map(|(dots, out)| Ring { dots, out })
        .collect()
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
    let d = shown(o);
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

    fn rgb(c: [f64; 3]) -> Color {
        Color {
            rgb: c.map(|c| c / 255.0),
            a: 1.0,
        }
    }

    fn square() -> (Outline, Place) {
        let piece = super::super::geometry::Piece {
            d: "M0 0H100V100H0Z".into(),
            tone: Tone::Plain,
            stroke: true,
        };
        let o = Outline {
            pieces: vec![piece],
            text: [0.0; 4],
        };
        let p = Place {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
            turn: 0.0,
            flip_h: false,
            flip_v: false,
        };
        (o, p)
    }

    /// 画面里填的颜色，按出现的先后。
    fn fills(html: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in html.split(" fill=\"").skip(1) {
            let c = c.split('"').next().unwrap().to_owned();
            if !out.contains(&c) {
                out.push(c);
            }
        }
        out
    }

    /// 斜着看的方块：看得见的只有两个侧面，照到的光不一样，颜色也不一样。
    #[test]
    fn walls_take_the_light() {
        let (o, p) = square();
        let red = Fill::Solid(rgb([200.0, 40.0, 40.0]));
        let sides = |rig: &str, more: &str| {
            let d = Depth::sample(&format!(
                r#"<scene3d><camera prst="obliqueTopRight"/><lightRig rig="{rig}" dir="t"/></scene3d><sp3d extrusionH="254000"{more}</sp3d>"#
            ));
            assert!(d.solid());
            fills(&d.sides(&o, &p, &red, None))
        };
        let lit = sides("threePt", ">");
        assert_eq!(lit.len(), 2, "{lit:?}");
        // 换一种灯光、材质，或者另定侧面的颜色，都看得出来。
        assert_ne!(lit, sides("sunset", ">"));
        assert_ne!(lit, sides("threePt", r#" prstMaterial="dkEdge">"#));
        let blue = sides(
            "threePt",
            r#"><extrusionClr><srgbClr val="2040C0"/></extrusionClr>"#,
        );
        assert!(blue.iter().all(|c| !lit.contains(c)), "{blue:?}");
    }

    /// 棱台盖一层明暗；没有厚度、棱台和材质的，什么都不加。
    #[test]
    fn relief_only_where_there_is_some() {
        let (o, p) = square();
        let fill = Fill::Solid(rgb([90.0, 140.0, 200.0]));
        let relief = |x: &str| Depth::sample(x).relief(&o, &p, &fill, &mut Kit::new(None));
        assert_eq!(relief(""), "");
        assert_eq!(
            relief(
                r#"<scene3d><camera prst="orthographicFront"/><lightRig rig="threePt" dir="t"/></scene3d>"#
            ),
            ""
        );
        let round = relief(
            r#"<scene3d><camera prst="orthographicFront"/><lightRig rig="threePt" dir="t"/></scene3d><sp3d><bevelT w="127000" h="127000"/></sp3d>"#,
        );
        assert!(!round.is_empty());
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
