//! 一块玻璃这一帧是什么样子（[`Lens`]），以及由它算出着色器要的全部参数（[`Uniforms`]）。
//! 逐行照搬 liquid-glass 的 engine.ts（`GlassLens` 和 `draw`），字段沿用原名，方便对照。
//! 长度都是界面像素，角度是弧度，y 向下。

use bytemuck::{Pod, Zeroable};

use super::spring::{mirror, unit};

pub type Rgb = [f64; 3];

/// 奶白色的面（glass-surface.tsx 的 `frosted` 和 `hybrid`）。
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub dark: bool,
    pub gamma: f64,
    pub lift: f64,
    pub gain: f64,
    pub curve: f64,
    pub saturation: f64,
    pub bezel: f64,
    pub pull: f64,
    pub shine: f64,
    pub sheen: f64,
    pub hairline: f64,
    pub hairline_cap: f64,
    pub follow: f64,
    pub kit_light: Option<f64>,
    pub share: f64,
    pub spread: f64,
    pub frost: Option<f64>,
    pub split: f64,
    pub dim: f64,
    pub tint: Option<(Rgb, f64)>,
    pub squircle: bool,
    pub shadow: Cast,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cast {
    pub y: f64,
    pub sigma: f64,
    pub alpha: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub shine: f64,
    pub sheen: f64,
    pub hairline: f64,
    pub hairline_cap: f64,
    pub body: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Droplet {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub k: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub frost: f64,
    pub blur: f64,
    pub bend_curve: f64,
    pub bend_depth: f64,
    pub border_alpha: f64,
    pub border_width: f64,
    pub color: Option<Rgb>,
    pub saturation: Option<f64>,
    pub border_shade: f64,
}

/// 融在一起的第二团玻璃（菜单和它的按钮）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blob {
    pub x: f64,
    pub y: f64,
    pub hx: f64,
    pub hy: f64,
    pub r: f64,
    pub k: f64,
    pub neck: Option<[f64; 2]>,
    pub fade: Option<[f64; 2]>,
    pub material: Option<Material>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bezel {
    pub depth: f64,
    pub bend: f64,
    pub zoom: f64,
    pub split: f64,
    pub shine: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tab {
    pub lift: f64,
    pub size: f64,
    pub zoom: f64,
    pub dark: bool,
    pub px: f64,
}

/// 透过玻璃看到的东西怎么弯、怎么糊。
#[derive(Clone, Debug, PartialEq)]
pub struct Refraction {
    pub refract: f64,
    pub magnify: f64,
    pub dispersion: f64,
    pub blur_center: f64,
    pub blur_edge: f64,
    pub frost: f64,
    pub blur: f64,
    pub blur_mix: f64,
    pub radial: f64,
    pub bezel: Option<Bezel>,
    pub tab: Option<Tab>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub rim: f64,
    pub rim_width: f64,
    pub fresnel: f64,
    pub inner: f64,
    pub reflection: f64,
    pub caustic: f64,
    pub mirror: f64,
    pub bend_curve: f64,
    pub bend_depth: f64,
    pub saturation: f64,
    pub frost_edge: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            rim: 1.0,
            rim_width: 1.0,
            fresnel: 1.0,
            inner: 1.0,
            reflection: 1.0,
            caustic: 1.0,
            mirror: 1.0,
            bend_curve: 1.6,
            bend_depth: 1.0,
            saturation: 1.0,
            frost_edge: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Halo {
    Body(f64),
    Blob(f64),
}

/// 按下时那团光。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glowing {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub amount: f64,
    pub blob: f64,
    pub halo: Option<Halo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lens {
    /// 画这块玻璃用的那块地方，相对它的宿主。
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub room: [f64; 2],
    pub unit: f64,
    pub cx: f64,
    pub cy: f64,
    pub hx: f64,
    pub hy: f64,
    pub radius: f64,
    pub corners: Option<[f64; 4]>,
    pub body_x: f64,
    pub droplet: Droplet,
    pub droplets: Vec<Droplet>,
    pub blob: Option<Blob>,
    pub bevel: f64,
    pub band: f64,
    pub shadow: f64,
    pub shadow_softness: f64,
    pub shadow_offset: f64,
    pub shadow_flush: bool,
    pub face: Option<Face>,
    pub frame: Option<Frame>,
    pub strength: f64,
    pub color: Rgb,
    pub surface: Rgb,
    pub edge_clear: f64,
    pub border: Option<Rgb>,
    pub border_alpha: f64,
    pub border_width: f64,
    pub outline: Option<(Rgb, f64, f64)>,
    pub refraction: Option<Refraction>,
    /// 边缘映出四周：按多高的玻璃算能映多远。
    pub reflection: Option<f64>,
    pub tune: Tuning,
    pub cursor_light: bool,
    pub glow: Option<Glowing>,
    pub pointer_light: bool,
    pub screen: [f64; 2],
    pub scale: f64,
}

pub const DESIGN_HEIGHT: f64 = 120.0;
/// 能融进来的邻居最多几个。
pub const NEAR: usize = 4;
const DROPS: usize = 4;
/// 奶白面的边映得比原来那种远。
const FACE_REACH: f64 = 84.0;
/// 映出来的四周：一个界面像素画几个点。
pub const AROUND_SCALE: f64 = 0.5;

/// 一个邻居：它的形状、颜色、边线、光，都换成这块玻璃自己的单位（着色器的 uNear…）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Near(pub [[f64; 4]; 9], pub [f64; 2]);

/// 鼠标在哪、有多“在”（光从鼠标那边来）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointer {
    pub x: f64,
    pub y: f64,
    pub mix: f64,
}

/// 除了镜片本身，这一帧还要知道的。
#[derive(Clone, Copy, Debug)]
pub struct Around<'a> {
    pub dpr: f64,
    pub window: [f64; 2],
    pub pointer: Pointer,
    pub glow: Option<Glowing>,
    pub light: Option<[f64; 4]>,
    pub near: &'a [Near],
}

/// 着色器的参数，顺序和 lens.wgsl 的 `struct Lens` 一样。
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[allow(non_snake_case)]
pub struct Uniforms {
    pub uCorners: [f32; 4],
    pub uFieldCorners: [f32; 4],
    pub uDrops: [[f32; 4]; DROPS],
    pub uBlob: [f32; 4],
    pub uBlobLine: [f32; 4],
    pub uOutline: [f32; 4],
    pub uBezel: [f32; 4],
    pub uTab: [f32; 4],
    pub uFace: [f32; 4],
    pub uFaceBend: [f32; 4],
    pub uFaceLight: [f32; 4],
    pub uFaceCast: [f32; 4],
    pub uFaceTint: [f32; 4],
    pub uFrame: [f32; 4],
    pub uGlow: [f32; 4],
    pub uLight: [f32; 4],
    pub uBlobMat: [f32; 4],
    pub uBlobLook: [f32; 4],
    pub uFrostPass: [f32; 4],
    pub uAroundBox: [f32; 4],
    pub uMirror: [f32; 4],
    pub uSeen: [f32; 4],
    pub uNear: [[[f32; 4]; NEAR]; 9],
    pub uNearPair: [[f32; 4]; NEAR],
    pub uPage: [f32; 4],
    pub uPageAround: [f32; 4],
    pub uAroundTile: [f32; 4],
    pub uGrow: [f32; 4],
    pub uDrop: [f32; 3],
    pub uDropCount: f32,
    pub uSurface: [f32; 3],
    pub uRim: f32,
    pub uColor: [f32; 3],
    pub uCaustic: f32,
    pub uBorder: [f32; 3],
    pub uInner: f32,
    pub uFaceMore: [f32; 3],
    pub uFaceAim: f32,
    pub uSize: [f32; 2],
    pub uCenter: [f32; 2],
    pub uHalf: [f32; 2],
    pub uLightDir: [f32; 2],
    pub uRoom: [f32; 2],
    pub uAt: [f32; 2],
    pub uBlobShape: [f32; 2],
    pub uBlobNeck: [f32; 2],
    pub uBlobFade: [f32; 2],
    pub uRadial: [f32; 2],
    pub uFaceMade: [f32; 2],
    pub uFrameOn: [f32; 2],
    pub uGlowHalo: [f32; 2],
    pub uBounce: [f32; 2],
    pub uUnder: [f32; 2],
    pub uUnit: f32,
    pub uDevicePx: f32,
    pub uRadius: f32,
    pub uBevel: f32,
    pub uBodyX: f32,
    pub uBand: f32,
    pub uFieldRadius: f32,
    pub uTopRefl: f32,
    pub uTopBase: f32,
    pub uRimWidth: f32,
    pub uFresnel: f32,
    pub uShadow: f32,
    pub uShadowSoft: f32,
    pub uShadowOffset: f32,
    pub uShadowFlush: f32,
    pub uLightMix: f32,
    pub uEdgeClear: f32,
    pub uBorderWidth: f32,
    pub uBorderAlpha: f32,
    pub uOutlineWidth: f32,
    pub uTextured: f32,
    pub uRefract: f32,
    pub uMag: f32,
    pub uDisp: f32,
    pub uBlurCenter: f32,
    pub uBlurEdge: f32,
    pub uBlurShift: f32,
    pub uFrost: f32,
    pub uFrostBlur: f32,
    pub uFrostMix: f32,
    pub uFrostEdge: f32,
    pub uSaturation: f32,
    pub uBendCurve: f32,
    pub uEdgeBand: f32,
    pub uBezelShine: f32,
    pub uGlowBlob: f32,
    pub uBackSkip: f32,
    pub uCssPx: f32,
    pub uAroundScale: f32,
    pub uReach: f32,
    pub uFall: f32,
    pub uSoft: f32,
    pub uNearCount: f32,
    pub uNearFade: f32,
    pub uNever: f32,
    pub uPad: f32,
}

fn f<const N: usize>(v: [f64; N]) -> [f32; N] {
    v.map(|x| x as f32)
}

fn four([r, g, b]: Rgb, a: f64) -> [f32; 4] {
    f([r, g, b, a])
}

impl Face {
    /// 整张脸都由它自己画（不是正在和原来那种玻璃交换）。
    fn whole(&self) -> bool {
        self.bezel > 0.0 && self.share >= 1.0
    }
}

impl Lens {
    /// 光从哪边来（弧度）、有多跟着鼠标。
    pub fn aim(&self, p: Pointer) -> (f64, f64) {
        let (dx, dy) = (p.x - self.screen[0], p.y - self.screen[1]);
        let follows = self.cursor_light || self.face.as_ref().is_some_and(|x| x.follow != 0.0);
        let mix = if follows { p.mix } else { 0.0 };
        let half = std::f64::consts::PI / 360.0;
        // 半度一格：鼠标挪一丁点不必重画。
        let aim = if mix > 0.0 && dx.hypot(dy) > 0.5 {
            ((dy.atan2(dx) / half) + 0.5).floor() * half
        } else {
            -std::f64::consts::FRAC_PI_2
        };
        (aim, mix)
    }

    fn clear(&self) -> f64 {
        self.refraction.as_ref().map_or(0.0, |r| {
            let covered = self
                .face
                .as_ref()
                .and_then(|x| x.kit_light)
                .unwrap_or(r.frost);
            unit((1.0 - covered) / 0.4)
        })
    }

    /// 边缘映出四周的强弱。
    pub fn mirrors(&self) -> f64 {
        self.strength * self.tune.mirror.max(0.0) * self.clear()
    }

    fn reached(&self) -> f64 {
        self.reflection.map_or(0.0, |h| {
            (h * mirror::REACH).clamp(mirror::REACH_MIN, mirror::REACH_MAX)
        })
    }

    /// 映出来的那圈：多深、够多远、多糊。
    pub fn mirror_shape(&self) -> [f64; 3] {
        let reached = self.reached();
        let within = if reached == 0.0 {
            f64::INFINITY
        } else {
            reached
        };
        let deep = mirror::DEPTH.max(0.01) * self.hx.min(self.hy).min(within).max(1.0);
        let reach = if self.mirrors() > 0.0 { reached } else { 0.0 };
        [deep, reach, mirror::SOFT * reached]
    }

    /// 四周要取多远；`None` 是这块玻璃不映四周。
    pub fn around(&self) -> Option<f64> {
        let lit = self.face.as_ref().is_some_and(|x| x.kit_light.is_none());
        let height = self.reflection.filter(|_| lit || self.mirrors() > 1e-3)?;
        let (least, most) = if lit {
            (FACE_REACH, mirror::REACH_MAX.max(FACE_REACH))
        } else {
            (mirror::REACH_MIN, mirror::REACH_MAX)
        };
        Some((height * mirror::REACH).clamp(least, most))
    }

    /// 要取多糊的底图才够（磨砂分两步算时用）。
    pub fn frost_sigma(&self, dpr: f64) -> f64 {
        match &self.refraction {
            Some(r) if self.blob.as_ref().is_none_or(|b| b.material.is_none()) => {
                r.blur.max(0.0) * self.tune.frost_edge.clamp(0.05, 1.0) * dpr
            }
            _ => 0.0,
        }
    }

    /// 磨砂先画成一张小图再用：一个点盖几个屏幕像素；0 是不用分两步。原版只有大块才这样，
    /// `thrifty` 是小块也这样：只磨砂的那档给慢的显卡用。
    pub fn frost_texel(&self, dpr: f64, thrifty: bool) -> f64 {
        let sigma = self.frost_sigma(dpr);
        let large = 4.0 * self.hx * self.hy * dpr * dpr >= 150_000.0;
        if sigma < 5.0 || !large && !thrifty {
            return 0.0;
        }
        let texel = (sigma / 2.5).floor().min(3.0);
        if texel >= 2.0 { texel } else { 0.0 }
    }

    /// 底图可以先缩几级再取。
    pub fn back_skip(&self, dpr: f64) -> f64 {
        if self.refraction.as_ref().is_some_and(|r| r.blur_mix < 1.0) {
            return 0.0;
        }
        let soft = self.frost_sigma(dpr);
        if soft > 0.0 {
            ((soft * 0.8).log2() - 0.5).floor().clamp(0.0, 2.0)
        } else {
            0.0
        }
    }

    /// 这块玻璃要用到着色器的哪些部分。
    pub fn parts(&self, melted: bool, passes: bool) -> Parts {
        let r = self.refraction.as_ref();
        let bezel = self.face.as_ref().map_or(0.0, |x| x.bezel);
        let faced = self.face.as_ref().is_some_and(Face::whole);
        let kitless = self.face.as_ref().is_none_or(|x| x.kit_light.is_none());
        let lifted = r.and_then(|r| r.tab).is_some_and(|t| t.lift > 0.0);
        // 原版的 `whole`：边框和标签页的镜片由画脸的那段来画，没有脸的都靠自带的光，弯的连着磨砂那一遍。
        let tab = r.is_some_and(|r| r.tab.is_some());
        let frame = self.frame.is_some();
        let face = self.face.is_some() || tab || frame;
        let bend =
            !faced && r.is_some_and(|r| r.radial > 0.0 || r.bezel.is_some_and(|b| b.depth > 0.0));
        Parts {
            drops: self.droplet.r > 0.0 || !self.droplets.is_empty(),
            blob: self.blob.is_some(),
            near: melted,
            bend,
            face,
            tab,
            frame,
            pass: passes || bend,
            lit: !(faced && kitless) && !(bezel > 0.0 && lifted) || frame || !face,
        }
    }

    /// 着色器的全部参数。`uPage`、`uPageAround`、`uAroundTile`、`uFrostPass`、`uAroundBox` 里和底图放在哪有关的由画的人填。
    pub fn uniforms(&self, a: &Around<'_>) -> Uniforms {
        let m = self;
        let mut u = Uniforms::zeroed();
        let to = m.unit;
        let dpr = a.dpr;
        let clear = m.clear();
        let mirrors = m.mirrors();
        let (dev_w, dev_h) = (
            (m.width * dpr).round().max(2.0),
            (m.height * dpr).round().max(2.0),
        );
        u.uPage = [0.0, 0.0, 1.0, 1.0];
        u.uPageAround = u.uPage;
        u.uGrow = [1.0, 1.0, 1.0, 0.0];
        u.uAroundBox = [0.0, 0.0, 1.0, 1.0];
        u.uAroundScale = 1.0;
        if let Some(reach) = m.around() {
            // 点数往上取整，所以比要的大一点，位置照取整以后的算。
            let side = |v: f64| ((v + 2.0 * reach) * AROUND_SCALE).ceil().max(2.0) / AROUND_SCALE;
            u.uAroundBox = f([
                -reach / to,
                -reach / to,
                side(m.width) / to,
                side(m.height) / to,
            ]);
            u.uAroundScale = (AROUND_SCALE * to) as f32;
            u.uReach = (reach / to) as f32;
        }
        let r = m.refraction.as_ref();
        u.uTextured = f32::from(u8::from(r.is_some()));
        u.uBlurShift = ((to * dpr) / 2.27).max(1e-3).log2() as f32;
        u.uBackSkip = m.back_skip(dpr) as f32;
        u.uFrostMix = 1.0;
        u.uBezel = [0.0, 0.0, 1.0, 0.0];
        let bezel = r.and_then(|r| r.bezel).filter(|b| b.depth > 0.0);
        if let Some(r) = r {
            u.uRefract = r.refract as f32;
            u.uMag = r.magnify as f32;
            u.uDisp = r.dispersion as f32;
            u.uBlurCenter = r.blur_center as f32;
            u.uBlurEdge = r.blur_edge as f32;
            u.uFrost = r.frost as f32;
            u.uFrostBlur = (r.blur.max(0.0) / to) as f32;
            u.uFrostMix = unit(r.blur_mix) as f32;
            let radial = r.radial.max(0.0);
            u.uRadial = f(a.window.map(|side| radial * side / to));
        }
        if let Some(b) = bezel {
            u.uBezel = f([
                b.depth / to,
                b.bend / to,
                b.zoom.clamp(0.25, 8.0),
                b.split.max(0.0),
            ]);
            u.uBezelShine = unit(b.shine) as f32;
        }
        let tab = r.and_then(|r| r.tab);
        let (aim, mix) = m.aim(a.pointer);
        if m.face.is_some() || tab.is_some() || m.frame.is_some() {
            let frame = m.frame;
            if let Some(x) = frame {
                u.uFrame = f([x.shine, x.sheen, x.hairline, x.hairline_cap]);
                u.uFrameOn = f([unit(x.body), 1.0]);
            }
            u.uTab = tab.map_or([0.0, 0.0, 1.0, 0.0], |t| {
                f([t.lift, t.size, t.zoom, f64::from(u8::from(t.dark))])
            });
            u.uFaceBend = [0.0, 0.0, 0.0, 1.0];
            let body = frame.map_or(0.0, |x| unit(x.body));
            u.uFaceMade = f([0.0, body]);
            u.uFaceCast = f([0.0, 1.0, 0.0, tab.map_or(1.0, |t| t.px)]);
            let blur = r.map_or(0.0, |r| r.blur);
            u.uFaceMore = f([1.0, blur.max(0.0) / to, 3.0 / to]);
            if let Some(x) = &m.face {
                u.uFace = f([x.lift, x.gain, x.curve, x.saturation]);
                u.uFaceBend = f([x.bezel, x.pull, unit(x.dim), x.gamma]);
                u.uFaceLight = f([x.shine, x.sheen, x.hairline, x.hairline_cap]);
                u.uFaceMore = f([
                    unit(x.share),
                    x.frost.unwrap_or(blur).max(0.0) / to,
                    x.spread.max(1.0) / to,
                ]);
                if let Some((color, alpha)) = x.tint {
                    u.uFaceTint = four(color, unit(alpha));
                }
                u.uFaceMade = f([x.split, if x.squircle { 1.0 } else { body }]);
                u.uFaceAim = if x.kit_light.is_some() {
                    -1.0
                } else {
                    (x.follow * mix) as f32
                };
                u.uFaceCast = f([
                    x.shadow.y,
                    x.shadow.sigma,
                    x.shadow.alpha,
                    tab.map_or(1.0, |t| t.px),
                ]);
            }
        }
        u.uCssPx = (1.0 / to) as f32;
        u.uSize = f([dev_w, dev_h]);
        u.uRoom = f(m.room.map(|v| v.max(0.0) * dpr));
        u.uUnit = (to * dpr) as f32;
        u.uDevicePx = (1.0 / (to * dpr)) as f32;
        u.uCenter = f([m.cx / to, m.cy / to]);
        u.uHalf = f([(m.hx / to).max(0.5), (m.hy / to).max(0.5)]);
        let round = |corner: f64| (corner.min(m.hx - 0.5).min(m.hy - 0.5) / to).max(0.0);
        let radius = round(m.radius);
        u.uRadius = radius as f32;
        let band = match (r, bezel) {
            (None, _) => 0.0,
            (_, Some(b)) => b.depth / to,
            _ => m.band,
        };
        u.uBand = band as f32;
        let field =
            |corner: f64| corner.max(band).min(((m.hx.min(m.hy) - 0.5) / to).max(0.0)) as f32;
        [u.uFieldRadius] = [radius].map(field);
        let corners = m.corners.map_or([radius; 4], |c| c.map(round));
        u.uCorners = f(corners);
        u.uFieldCorners = corners.map(field);
        u.uBodyX = (m.body_x / to) as f32;
        u.uDrop = f([m.droplet.x / to, m.droplet.r / to, m.droplet.k / to]);
        let drops = m.droplets.len().min(DROPS);
        u.uDropCount = drops as f32;
        for (into, d) in u.uDrops.iter_mut().zip(&m.droplets) {
            *into = f([d.x / to, d.y / to, d.r / to, d.k / to]);
        }
        u.uBlobLook = four(m.color, m.tune.saturation.max(0.0));
        u.uBlobMat = f([0.0, 0.0, 1.6, 0.35]);
        u.uBlobLine = [0.0, 0.0, 0.0, 1.0];
        u.uBlobFade = [0.0, 0.5];
        if let Some(b) = &m.blob {
            u.uBlob = f([b.x / to, b.y / to, b.hx / to, b.hy / to]);
            u.uBlobShape = f([b.r / to, b.k / to]);
            u.uBlobNeck = f(b.neck.unwrap_or_default().map(|v| v / to));
            u.uBlobFade = f(b.fade.unwrap_or([0.0, 0.5]));
            if let Some(x) = &b.material {
                u.uBlobMat = f([
                    unit(x.frost),
                    x.blur.max(0.0) / to,
                    x.bend_curve.max(0.05),
                    0.35 * x.bend_depth.max(0.05),
                ]);
                u.uBlobLine = f([
                    x.border_width.max(0.0) / to,
                    unit(x.border_alpha),
                    1.0,
                    unit(x.border_shade),
                ]);
                let deep = x.saturation.unwrap_or(m.tune.saturation).max(0.0);
                u.uBlobLook = four(x.color.unwrap_or(m.color), deep);
            }
        }
        u.uBevel = m.bevel.max(2.0) as f32;
        let k = m.tune;
        u.uRim = (0.55 * m.strength * k.rim) as f32;
        u.uCaustic = (0.08 * m.strength * k.caustic) as f32;
        u.uInner = (0.1 * m.strength * k.inner) as f32;
        u.uTopRefl = (0.3 * m.strength * k.reflection) as f32;
        u.uTopBase = (0.02 * m.strength * k.reflection) as f32;
        u.uRimWidth = k.rim_width.max(0.05) as f32;
        u.uFresnel = (0.02 * k.fresnel) as f32;
        let [deep, _, soft] = m.mirror_shape();
        u.uMirror = f([
            unit(mirror::LINE) * mirrors,
            mirror::BAND * mirrors,
            deep / to,
            unit(mirror::DIM),
        ]);
        u.uSoft = (soft / to) as f32;
        let shares = mirror::NEAR + mirror::MID + mirror::FAR;
        u.uSeen = f([
            mirror::NEAR / shares,
            mirror::MID / shares,
            mirror::FAR / shares,
            mirror::GAIN,
        ]);
        u.uBounce = f([mirror::BOUNCE, unit(mirror::TINT) * clear]);
        u.uFall = mirror::FALL as f32;
        u.uUnder = f([mirror::UNDER, mirror::UNDER_FULL]);
        u.uBendCurve = k.bend_curve.max(0.05) as f32;
        u.uEdgeBand = (0.35 * k.bend_depth.max(0.05)) as f32;
        u.uSaturation = k.saturation.max(0.0) as f32;
        u.uFrostEdge = k.frost_edge.max(0.05) as f32;
        u.uShadow = (m.shadow * m.strength) as f32;
        u.uShadowSoft = m.shadow_softness as f32;
        u.uShadowOffset = m.shadow_offset as f32;
        u.uShadowFlush = f32::from(u8::from(m.shadow_flush));
        u.uSurface = f(m.surface);
        u.uColor = f(m.color);
        u.uEdgeClear = m.edge_clear as f32;
        u.uBorder = f(m.border.unwrap_or(m.color));
        let outlined = m.outline.map_or(
            0.0,
            |(_, alpha, w)| if alpha > 0.0 { w.max(0.0) } else { 0.0 },
        );
        if m.border.is_some() {
            u.uBorderWidth = ((m.border_width.max(0.0) + outlined) / to) as f32;
        }
        u.uOutline = m.outline.map_or(four(m.color, 0.0), |(color, alpha, _)| {
            four(color, if outlined > 0.0 { unit(alpha) } else { 0.0 })
        });
        u.uOutlineWidth = (outlined / to) as f32;
        u.uBorderAlpha = unit(m.border_alpha) as f32;
        u.uLightDir = f([aim.cos(), aim.sin()]);
        u.uLightMix = mix as f32;
        u.uGlowBlob = 1.0;
        if let Some(g) = m.glow.or(a.glow) {
            u.uGlow = f([g.x / to, g.y / to, g.r / to, g.amount.max(0.0)]);
            u.uGlowHalo = f(match g.halo {
                None => [0.0, 0.0],
                Some(Halo::Blob(x)) if m.blob.is_some() => [2.0, unit(x)],
                Some(Halo::Blob(x) | Halo::Body(x)) => [1.0, unit(x)],
            });
            u.uGlowBlob = unit(g.blob) as f32;
        }
        u.uLight = a.light.map_or([0.0, 0.0, 1.0, 0.0], |[x, y, r, on]| {
            f([x / to, y / to, r / to, on])
        });
        for (i, Near(values, pair)) in a.near.iter().take(NEAR).enumerate() {
            u.uNearCount = (i + 1) as f32;
            u.uNearFade = super::spring::cohesion::LIGHT_FADE.max(0.01) as f32;
            for (into, v) in u.uNear.iter_mut().zip(values) {
                into[i] = f(*v);
            }
            u.uNearPair[i] = f([pair[0], pair[1], 0.0, 0.0]);
        }
        u
    }
}

/// 着色器里要用的部分：不用的不编进去，画得快。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools)]
pub struct Parts {
    pub drops: bool,
    pub blob: bool,
    pub near: bool,
    pub bend: bool,
    pub face: bool,
    pub tab: bool,
    pub frame: bool,
    pub pass: bool,
    pub lit: bool,
}

impl Parts {
    pub fn constants(self) -> [(&'static str, f64); 9] {
        let on = |b: bool| f64::from(u8::from(b));
        [
            ("DROPS", on(self.drops)),
            ("BLOB", on(self.blob)),
            ("NEAR", on(self.near)),
            ("BEND", on(self.bend)),
            ("FACE", on(self.face)),
            ("TAB", on(self.tab)),
            ("FRAME", on(self.frame)),
            ("PASS", on(self.pass)),
            ("LIT", on(self.lit)),
        ]
    }
}
