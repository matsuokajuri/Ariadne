//! 三维格式的灯光和材质：一个面朝哪边，看上去就是什么颜色。
//!
//! 每组灯有几盏、什么颜色、照向哪里，照微软公开的 [MS-OI29500] 2.1.1324；那份表格里的方向
//! 换到屏幕上，要转四分之一圈。灯跟着形状一起转，老格式的除外。

use super::draw::Color;
use super::xml::El;

pub type Vec3 = [f64; 3];

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn unit(v: Vec3) -> Vec3 {
    let l = dot(v, v).sqrt().max(1e-9);
    v.map(|c| c / l)
}

/// 一盏灯。
#[derive(Clone, Copy, Debug)]
struct Lamp {
    color: Vec3,
    /// 从面上看，灯在哪边：往右、往下、朝着人。
    at: Vec3,
    /// 背着灯的面也亮一些。
    soft: bool,
    /// 照出颜色来；留下高光。
    lights: bool,
    shines: bool,
}

/// 表格里的一行：颜色、照向哪里、照不照得出颜色、留不留高光。
type Row = (Vec3, Vec3, bool, bool);

const fn gray(v: f64) -> Vec3 {
    [v; 3]
}

/// 一组灯：名字、到处都有的光、几盏灯。
const RIGS: [(&str, Vec3, &[Row]); 15] = [
    (
        "threePt",
        gray(0.0),
        &[
            (gray(1.141), [-0.6515, -0.2693, -0.7093], true, true),
            (gray(0.5), [0.8482, 0.2469, -0.4686], true, true),
            (gray(1.0), [0.5634, -0.2812, 0.7769], true, true),
        ],
    ),
    (
        "balanced",
        gray(0.13),
        &[
            (gray(1.05), [0.5263, -0.4092, -0.7453], true, true),
            (gray(1.0), [-0.9386, 0.3426, -0.041], true, true),
            (gray(0.5), [0.0934, 0.763, 0.6396], true, true),
        ],
    ),
    (
        "soft",
        gray(0.3),
        &[(gray(0.8), [-0.6897, 0.2484, -0.6802], true, true)],
    ),
    (
        "harsh",
        gray(0.28),
        &[
            (gray(0.88), [0.6689, -0.6755, -0.3104], true, true),
            (gray(0.88), [-0.592, -0.7371, -0.326], true, true),
        ],
    ),
    (
        "flood",
        gray(0.13),
        &[
            (gray(1.1), [0.5685, -0.7651, -0.3022], true, true),
            (gray(1.1), [-0.2366, -0.9595, -0.1531], true, true),
            (gray(0.55), [-0.8982, 0.1386, -0.4171], true, true),
        ],
    ),
    (
        "contrasting",
        gray(1.0),
        &[
            (gray(1.0), [0.0, -1.0, 0.0], false, true),
            (gray(1.0), [0.0, 1.0, 0.0], false, true),
        ],
    ),
    (
        "morning",
        gray(0.0),
        &[
            (
                [0.669, 0.648, 0.596],
                [0.6574, -0.7316, -0.1806],
                true,
                true,
            ),
            (
                [0.459, 0.454, 0.385],
                [-0.2781, -0.4509, -0.8482],
                true,
                false,
            ),
            ([0.9, 0.86, 0.83], [0.672, -0.6185, -0.4073], true, false),
            ([0.911, 0.846, 0.728], [-0.1825, 0.968, 0.1722], true, true),
        ],
    ),
    (
        "sunrise",
        gray(0.0),
        &[
            ([0.667, 0.63, 0.527], [0.6574, -0.7316, -0.1806], true, true),
            (
                [0.459, 0.459, 0.371],
                [-0.2781, -0.4509, -0.8482],
                true,
                false,
            ),
            (
                [0.826, 0.712, 0.638],
                [0.672, -0.6185, -0.4073],
                true,
                false,
            ),
            ([1.511, 1.319, 0.994], [-0.1825, 0.968, 0.1722], true, true),
        ],
    ),
    (
        "sunset",
        gray(0.0),
        &[
            (
                [0.672, 0.169, 0.169],
                [0.6574, -0.7316, -0.1806],
                true,
                true,
            ),
            (
                [0.459, 0.448, 0.327],
                [0.0922, -0.3551, -0.9303],
                true,
                false,
            ),
            (
                [0.775, 0.612, 0.502],
                [0.672, -0.6185, -0.4073],
                true,
                false,
            ),
            ([0.761, 0.69, 0.397], [-0.424, 0.8891, 0.1722], true, true),
        ],
    ),
    (
        "chilly",
        gray(0.11),
        &[
            ([0.31, 0.32, 0.32], [0.6574, -0.7316, -0.1806], true, true),
            ([0.45, 0.45, 0.45], [-0.3539, -0.1505, -0.9231], true, false),
            ([1.03, 1.02, 1.15], [0.672, -0.6185, -0.4073], true, false),
            ([0.41, 0.45, 0.48], [-0.5781, 0.7976, 0.1722], true, true),
        ],
    ),
    (
        "freezing",
        gray(0.0),
        &[
            ([0.53, 0.567, 0.661], [0.6574, -0.7316, -0.1806], true, true),
            (
                [0.37, 0.461, 0.461],
                [-0.2781, -0.4509, -0.8482],
                true,
                false,
            ),
            (
                [0.649, 0.638, 0.904],
                [0.672, -0.6185, -0.4073],
                true,
                false,
            ),
            ([0.971, 1.19, 1.363], [-0.1825, 0.968, 0.1722], true, true),
        ],
    ),
    (
        "flat",
        gray(1.0),
        &[
            (gray(0.821), [-0.9546, -0.1619, -0.2502], false, true),
            ([2.072, 2.54, 2.91], [0.0009, 0.8605, 0.5095], false, true),
            (gray(3.843), [0.6574, -0.7316, -0.1806], false, true),
        ],
    ),
    (
        "twoPt",
        gray(0.25),
        &[
            (gray(0.84), [0.5266, -0.4089, -0.7454], true, true),
            (gray(0.3), [-0.8983, 0.2365, -0.3704], true, true),
        ],
    ),
    (
        "glow",
        gray(1.0),
        &[
            (gray(1.0), [0.0, -1.0, 0.0], true, true),
            (gray(0.7), [0.0, 1.0, 0.0], true, true),
        ],
    ),
    (
        "brightRoom",
        gray(1.5),
        &[
            (gray(1.0), [0.0, -1.0, 0.0], true, false),
            (gray(1.0), [0.8227, -0.1882, -0.5364], false, true),
            (gray(-0.5), [0.0, 0.0, -1.0], true, false),
            (gray(0.5), [0.0, 1.0, 0.0], true, false),
        ],
    ),
];

/// 老格式的灯：主灯、辅灯、到处都有的光有多亮，辅灯软不软。
const OLD: [(&str, [f64; 3], bool); 3] = [
    ("Flat", [0.58, 0.58, 0.305], true),
    ("Normal", [0.671, 0.366, 0.153], true),
    ("Harsh", [0.793, 0.214, 0.061], false),
];
/// 老格式的灯照向哪里，从 1 数到 4。
const OLD_WAYS: [Vec3; 4] = [
    [0.0, 0.0, -0.2],
    [-1.0, -1.0, -0.2],
    [0.0, -1.0, -0.2],
    [1.0, -1.0, -0.2],
];

/// 一种材质。
#[derive(Clone, Copy, Debug)]
struct Stuff {
    /// 高光多亮、多集中。
    shine: f64,
    power: f64,
    /// 高光带着自己的颜色。
    metal: bool,
    /// 透过去多少。
    clear: f64,
    /// 斜着看的地方变暗（负）或变亮（正）多少。
    edge: f64,
}

impl Stuff {
    fn named(name: &str) -> Stuff {
        let (shine, power, metal) = match name {
            "clear" => (0.6, 20.0, false),
            "dkEdge" | "softEdge" => (1.0, 35.0, false),
            "flat" => (0.8, 50.0, false),
            "matte" | "legacyMatte" | "legacyWireframe" => (0.0, 1.0, false),
            "legacyMetal" => (1.22, 32.0, true),
            "legacyPlastic" => (1.22, 32.0, false),
            "metal" => (1.0, 12.0, true),
            "softmetal" => (1.0, 8.0, true),
            "plastic" => (0.6, 12.0, false),
            "powder" | "translucentPowder" => (0.3, 10.0, false),
            _ => (0.3, 8.0, false),
        };
        Stuff {
            shine,
            power,
            metal,
            clear: match name {
                "clear" => 0.5,
                "translucentPowder" => 0.3,
                _ => 0.0,
            },
            edge: match name {
                "dkEdge" => -0.45,
                "softEdge" => 0.25,
                _ => 0.0,
            },
        }
    }
}

/// 灯光照在材质上。
#[derive(Clone, Debug)]
pub struct Shade {
    around: Vec3,
    lamps: Vec<Lamp>,
    stuff: Stuff,
    /// 正面受多少光、有多少高光；别的面都和它比。
    front: Vec3,
    glare: Vec3,
    /// 受的光乘多少，正面才差不多是本来的颜色。
    scale: f64,
}

impl Shade {
    /// `rig` 是灯光，`stuff` 是材质的名字；`old` 是老格式的，不写灯光时另有一组。
    pub fn read(rig: Option<&El>, stuff: Option<&str>, old: bool) -> Shade {
        let usual = if old { "legacyFlat3" } else { "threePt" };
        let name = rig.and_then(|r| r.at("rig")).unwrap_or(usual);
        // 从老格式换过来的，灯在哪儿、多亮都写明了（见 [`super::depth::Lights`]）。
        let list = |n: &str| -> Option<Vec3> {
            let mut v = rig?.at(n)?.split(' ').filter_map(super::xml::number);
            Some([v.next()?, v.next()?, v.next()?])
        };
        let own = list("key").zip(list("fill")).zip(list("levels"));
        let legacy = OLD.iter().find_map(|(k, v, soft)| {
            let n = name.strip_prefix("legacy")?.strip_prefix(k)?;
            Some((v, *soft, n.parse::<usize>().ok()?))
        });
        // 表格里的方向换到屏幕上，再掉个头：灯在哪边。
        let at = |v: Vec3| unit([v[1], v[0], -v[2]]);
        let (around, lamps) = match (own, legacy) {
            (Some(((key, fill), levels)), _) => {
                let hard = |n| rig.and_then(|r| r.flag(n)) == Some(true);
                let lamp = |v: f64, at, soft, shines| Lamp {
                    color: gray(v),
                    at: unit(at),
                    soft,
                    lights: true,
                    shines,
                };
                (
                    gray(levels[0]),
                    vec![
                        lamp(levels[1], key, !hard("hard1"), true),
                        lamp(levels[2], fill, !hard("hard2"), false),
                    ],
                )
            }
            (None, Some((v, soft, n))) => {
                let key = OLD_WAYS[n.clamp(1, 4) - 1];
                let fill = if n <= 1 { key } else { [0.0, 1.0, -0.2] };
                let lamp = |v: f64, way, soft, shines| Lamp {
                    color: gray(v),
                    at: at(way),
                    soft,
                    lights: true,
                    shines,
                };
                (
                    gray(v[2]),
                    vec![lamp(v[0], key, false, true), lamp(v[1], fill, soft, false)],
                )
            }
            (None, None) => {
                let (_, around, rows) = RIGS.iter().find(|r| r.0 == name).unwrap_or(&RIGS[0]);
                let lamps = rows.iter().map(|&(color, way, lights, shines)| Lamp {
                    color,
                    at: at(way),
                    soft: name == "soft",
                    lights,
                    shines,
                });
                (*around, lamps.collect())
            }
        };
        let mut s = Shade {
            around,
            lamps,
            stuff: Stuff::named(stuff.unwrap_or("warmMatte")),
            front: gray(1.0),
            glare: gray(0.0),
            scale: 1.0,
        };
        let turn = match rig.and_then(|r| r.kid("rot")) {
            Some(r) => ["lat", "lon", "rev"].map(|n| r.num(n).unwrap_or(0.0) / 60000.0),
            // 不写转多少的，写灯在哪边；上面是不用转的。
            None => {
                let usual = if old && own.is_none() { "b" } else { "t" };
                let to = match rig.and_then(|r| r.at("dir")).unwrap_or(usual) {
                    "tr" => 45.0,
                    "r" => 90.0,
                    "br" => 135.0,
                    "b" => 180.0,
                    "bl" => 225.0,
                    "l" => 270.0,
                    "tl" => 315.0,
                    _ => 0.0,
                };
                [0.0, 0.0, -to]
            }
        };
        s.spin(turn);
        s.settle();
        s
    }

    /// 灯绕着形状转：绕横轴、绕竖轴、在平面里各多少度，和镜头的写法一样。
    fn spin(&mut self, turn: Vec3) {
        for l in &mut self.lamps {
            l.at = turned(l.at, turn);
        }
    }

    /// 灯不跟着转：形状转了 `turn`，从形状上看，灯就往回转了这么多。
    pub fn stay(&mut self, turn: Vec3) {
        for l in &mut self.lamps {
            l.at = turned_back(l.at, turn);
        }
        self.settle();
    }

    /// 量一量正面受多少光。
    fn settle(&mut self) {
        let up = [0.0, 0.0, 1.0];
        (self.front, self.glare) = (self.lit(up), self.gleam(up));
        let m = self.front.iter().copied().fold(0.05, f64::max);
        // 老格式的正面就是本来的颜色；别的灯暗的，正面也暗一点。
        self.scale = if self.lamps.iter().any(|l| l.at[2] < 0.25) && m < 0.8 {
            0.88 / m
        } else {
            1.0 / m.max(1.0)
        };
    }

    /// 朝 `n` 的面受多少光。
    fn lit(&self, n: Vec3) -> Vec3 {
        let mut c = self.around;
        for l in self.lamps.iter().filter(|l| l.lights) {
            let d = dot(n, l.at);
            let d = if l.soft { d * 0.5 + 0.5 } else { d.max(0.0) };
            for (c, l) in c.iter_mut().zip(l.color) {
                *c += l * d;
            }
        }
        // 别处反射过来的光，背着灯的面也不会一片漆黑。
        for c in &mut c {
            *c = c.max(0.22 + *c * 0.63);
        }
        let edge = 1.0 + self.stuff.edge * (1.0 - n[2].clamp(0.0, 1.0));
        c.map(|c| (c * edge).max(0.0))
    }

    /// 朝 `n` 的面有多少高光。
    fn gleam(&self, n: Vec3) -> Vec3 {
        let mut c = gray(0.0);
        for l in self.lamps.iter().filter(|l| l.shines) {
            if self.stuff.shine <= 0.0 || dot(n, l.at) <= 0.0 {
                continue;
            }
            let half = unit([l.at[0], l.at[1], l.at[2] + 1.0]);
            let k = dot(n, half).max(0.0).powf(self.stuff.power) * self.stuff.shine;
            for (c, l) in c.iter_mut().zip(l.color) {
                *c += l * k;
            }
        }
        c
    }

    /// 颜色是 `c` 的面，朝着 `n`，看上去是什么颜色。
    pub fn color(&self, c: Color, n: Vec3) -> Color {
        let (lit, gleam) = (self.lit(n), self.gleam(n));
        let rgb = [0, 1, 2].map(|i| {
            let own = if self.stuff.metal {
                c.rgb[i] * 0.8 + 0.2
            } else {
                1.0
            };
            let more = (gleam[i] - self.glare[i]).max(0.0) * own;
            (c.rgb[i] * lit[i] * self.scale + more).clamp(0.0, 1.0)
        });
        Color { rgb, a: c.a }
    }

    /// 盖在 `c` 上面、看上去就成了 `to` 的颜色。
    pub fn over(c: Color, to: Color) -> Color {
        let mut a = 0.0_f64;
        for (c, t) in c.rgb.into_iter().zip(to.rgb) {
            a = a.max(if t > c {
                (t - c) / (1.0 - c).max(1e-6)
            } else {
                (c - t) / c.max(1e-6)
            });
        }
        let a = a.clamp(0.0, 1.0);
        if a < 0.004 {
            return Color { rgb: c.rgb, a: 0.0 };
        }
        let mut rgb = c.rgb;
        for (c, t) in rgb.iter_mut().zip(to.rgb) {
            *c = (*c + (t - *c) / a).clamp(0.0, 1.0);
        }
        Color { rgb, a }
    }

    /// 材质透过去多少。
    pub fn clear(&self) -> f64 {
        self.stuff.clear
    }
}

/// 一个方向按 `turn`（绕横轴、绕竖轴、在平面里，度）转过去；先竖轴，再横轴，最后在平面里。
pub fn turned([x, y, z]: Vec3, [lat, lon, rev]: Vec3) -> Vec3 {
    let (s, c) = (-lon).to_radians().sin_cos();
    let (x, z) = (x * c + z * s, -x * s + z * c);
    let (s, c) = (-lat).to_radians().sin_cos();
    let (y, z) = (y * c - z * s, y * s + z * c);
    let (s, c) = (-rev).to_radians().sin_cos();
    [x * c - y * s, x * s + y * c, z]
}

/// 倒着转回去。
pub fn turned_back([x, y, z]: Vec3, [lat, lon, rev]: Vec3) -> Vec3 {
    let (s, c) = rev.to_radians().sin_cos();
    let (x, y) = (x * c - y * s, x * s + y * c);
    let (s, c) = lat.to_radians().sin_cos();
    let (y, z) = (y * c - z * s, y * s + z * c);
    let (s, c) = lon.to_radians().sin_cos();
    [x * c + z * s, y, -x * s + z * c]
}

/// 棱台的侧影：从边上（0）到里面（1），走到 `t` 时有多陡，平均是 1。
pub fn slope(kind: &str, t: f64) -> f64 {
    use std::f64::consts::PI;
    match kind {
        // 从陡到平的四分之一圆。
        "circle" | "" => (1.0 - t) / (1.0 - (1.0 - t) * (1.0 - t)).max(0.012).sqrt(),
        "softRound" | "convex" => PI / 2.0 * (PI / 2.0 * t).cos(),
        "relaxedInset" => 6.0 * t * (1.0 - t),
        "cross" => {
            if (0.35..0.65).contains(&t) {
                0.0
            } else {
                1.43
            }
        }
        "artDeco" => {
            if (t * 3.0).fract() < 0.5 {
                1.9
            } else {
                0.1
            }
        }
        "divot" => {
            if t < 0.5 {
                PI * (PI * t).cos()
            } else {
                PI * 0.35 * (PI * t).cos()
            }
        }
        "riblet" => 1.0 + 1.3 * (4.0 * PI * t).cos(),
        "coolSlant" => {
            if t < 0.6 {
                1.5
            } else {
                0.25
            }
        }
        // 直的斜面。
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shade(rig: &str, stuff: &str) -> Shade {
        let e = super::super::xml::parse(rig).unwrap();
        Shade::read(Some(&e), Some(stuff), false)
    }

    #[test]
    fn fronts_keep_their_colour_and_edges_catch_the_light() {
        let c = Color {
            rgb: [0.2, 0.4, 0.8],
            a: 1.0,
        };
        for (name, _, _) in RIGS {
            let s = shade(&format!(r#"<l rig="{name}" dir="t"/>"#), "warmMatte");
            let f = s.color(c, [0.0, 0.0, 1.0]);
            // 带颜色的灯（日出、日落）只留住最亮的那一样。
            let kept = (0..3).map(|i| f.rgb[i] / c.rgb[i]).fold(0.0, f64::max);
            assert!((0.75..1.02).contains(&kept), "{name} {f:?}");
        }
        // 灯在上面：朝上的面亮，朝下的面暗；灯挪到下面就反过来。
        let (up, down) = (unit([0.0, -1.0, 1.0]), unit([0.0, 1.0, 1.0]));
        let s = shade(r#"<l rig="threePt" dir="t"/>"#, "matte");
        assert!(s.color(c, up).light() > s.color(c, down).light() + 0.05);
        let s = shade(r#"<l rig="threePt" dir="b"/>"#, "matte");
        assert!(s.color(c, up).light() + 0.05 < s.color(c, down).light());
        let s = shade(
            r#"<l rig="threePt" dir="t"><rot lat="0" lon="0" rev="10800000"/></l>"#,
            "matte",
        );
        assert!(s.color(c, up).light() + 0.05 < s.color(c, down).light());
        // 老格式的灯一左一右，上下一样。
        let s = shade(r#"<l rig="legacyFlat3" dir="t"/>"#, "legacyMatte");
        assert!((s.color(c, up).light() - s.color(c, down).light()).abs() < 0.01);
    }

    #[test]
    fn overlays_give_the_colour_asked_for() {
        let c = |rgb| Color { rgb, a: 1.0 };
        for (from, to) in [
            (c([0.2, 0.4, 0.8]), c([0.1, 0.2, 0.4])),
            (c([0.2, 0.4, 0.8]), c([0.6, 0.7, 0.9])),
            (c([0.5, 0.5, 0.5]), c([0.6, 0.4, 0.5])),
        ] {
            let o = Shade::over(from, to);
            for i in 0..3 {
                let seen = from.rgb[i] * (1.0 - o.a) + o.rgb[i] * o.a;
                assert!((seen - to.rgb[i]).abs() < 1e-6, "{seen} {to:?}");
            }
        }
    }

    #[test]
    fn turning_back_undoes_a_turn() {
        let (v, t) = (unit([0.3, -0.5, 0.8]), [20.0, 340.0, 75.0]);
        let back = turned_back(turned(v, t), t);
        assert!((0..3).all(|i| (back[i] - v[i]).abs() < 1e-9), "{back:?}");
    }

    #[test]
    fn bevels_rise_to_their_height() {
        for k in [
            "circle",
            "softRound",
            "convex",
            "relaxedInset",
            "cross",
            "artDeco",
            "riblet",
            "coolSlant",
            "angle",
        ] {
            let n = 2000;
            let all: f64 = (0..n)
                .map(|i| slope(k, (f64::from(i) + 0.5) / f64::from(n)))
                .sum();
            // 四分之一圆的最边上陡得没有边，压住了一点。
            assert!(
                (all / f64::from(n) - 1.0).abs() < 0.06,
                "{k} {}",
                all / f64::from(n)
            );
        }
    }
}
