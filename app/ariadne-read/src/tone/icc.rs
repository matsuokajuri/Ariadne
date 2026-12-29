//! 色彩配置（ICC）：说明是给什么用的，能表示多大范围的颜色，各通道走什么曲线。

use std::fmt::Write as _;

use ariadne_lang::{t, tf};
use specular_color::math::{D50, Mat3, bradford};
use specular_color::{ColorSpace, Profile};

use super::{EDGE, GREY, INKS, Line, Sheet, WIDE, byte};

/// 光谱色在色度图上走的线（CIE 1931，2 度）：从 380 纳米到 700 纳米。
const LOCUS: [[f64; 2]; 43] = [
    [0.1741, 0.0050],
    [0.1733, 0.0048],
    [0.1726, 0.0048],
    [0.1714, 0.0051],
    [0.1689, 0.0069],
    [0.1644, 0.0109],
    [0.1566, 0.0177],
    [0.1440, 0.0297],
    [0.1241, 0.0578],
    [0.1096, 0.0868],
    [0.0913, 0.1327],
    [0.0687, 0.2007],
    [0.0454, 0.2950],
    [0.0235, 0.4127],
    [0.0082, 0.5384],
    [0.0039, 0.6548],
    [0.0139, 0.7502],
    [0.0389, 0.8120],
    [0.0743, 0.8338],
    [0.1142, 0.8262],
    [0.1547, 0.8059],
    [0.1929, 0.7816],
    [0.2296, 0.7543],
    [0.2658, 0.7243],
    [0.3016, 0.6923],
    [0.3373, 0.6589],
    [0.3731, 0.6245],
    [0.4087, 0.5896],
    [0.4441, 0.5547],
    [0.4788, 0.5202],
    [0.5125, 0.4866],
    [0.5448, 0.4544],
    [0.5752, 0.4242],
    [0.6029, 0.3965],
    [0.6270, 0.3725],
    [0.6482, 0.3514],
    [0.6658, 0.3340],
    [0.6915, 0.3083],
    [0.7079, 0.2920],
    [0.7190, 0.2809],
    [0.7260, 0.2740],
    [0.7300, 0.2700],
    [0.7347, 0.2653],
];
/// 色度图画多大：横的 0 到 0.75，竖的 0 到 0.85。
const SPAN: [f64; 2] = [0.75, 0.85];

fn be32(b: &[u8], at: usize) -> Option<u32> {
    let b = b.get(at..at + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn be16(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 2)
        .map_or(0, |b| u32::from(u16::from_be_bytes([b[0], b[1]])))
}

/// 名字是 `name` 的那一项。
fn tag<'a>(b: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let n = be32(b, 128)?.min(1024) as usize;
    (0..n).find_map(|i| {
        let at = 132 + i * 12;
        if b.get(at..at + 4)? != name {
            return None;
        }
        let from = be32(b, at + 4)? as usize;
        b.get(from..from.checked_add(be32(b, at + 8)? as usize)?)
    })
}

/// 一项文字；有几种语言的，先找界面语言，再找英文。
fn words(b: &[u8]) -> Option<String> {
    let text = match b.get(..4)? {
        b"desc" => {
            let n = be32(b, 8)? as usize;
            latin(b.get(12..12usize.checked_add(n)?.min(b.len()))?)
        }
        b"text" => latin(b.get(8..)?),
        b"mluc" => {
            let n = be32(b, 8)?.min(200) as usize;
            let size = be32(b, 12)? as usize;
            let tag = ariadne_lang::current().tag;
            let own = |i: usize| {
                let at = size.checked_mul(i)?.checked_add(16)?;
                Some((b.get(at..at.checked_add(4)?)?, at))
            };
            let find = |want: &[u8]| (0..n).filter_map(own).find(|r| r.0.starts_with(want));
            let (_, at) = find(tag.as_bytes().get(..2)?)
                .or_else(|| find(b"en"))
                .or_else(|| own(0))?;
            let (long, from) = (be32(b, at + 4)? as usize, be32(b, at + 8)? as usize);
            let own = b.get(from..from.checked_add(long)?)?;
            let units: Vec<u16> = own
                .chunks_exact(2)
                .map(|p| u16::from_be_bytes([p[0], p[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => return None,
    };
    let text = text.trim_matches('\0').trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn latin(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or_default();
    std::str::from_utf8(b).map_or_else(
        |_| b.iter().map(|c| char::from(*c)).collect(),
        str::to_owned,
    )
}

/// 四个字母的代号；空的不要。
fn sign(b: &[u8], at: usize) -> String {
    let b = b.get(at..at + 4).unwrap_or_default();
    let fine = b
        .iter()
        .all(|c| c.is_ascii_graphic() || *c == b' ' || *c == 0);
    let t: String = b
        .iter()
        .filter(|c| **c != 0)
        .map(|c| char::from(*c))
        .collect();
    if fine {
        t.trim().to_owned()
    } else {
        String::new()
    }
}

fn xy([x, y, z]: [f64; 3]) -> Option<[f64; 2]> {
    let sum = x + y + z;
    (sum > 1e-6).then(|| [x / sum, y / sum])
}

/// 从换算到 D50 的颜色，换回设备自己的白点。
struct Home(Option<Mat3>);

impl Home {
    fn find(b: &[u8], p: &Profile) -> Home {
        let chad = tag(b, b"chad").filter(|t| t.starts_with(b"sf32") && t.len() >= 44);
        let num = |t: &[u8], i: usize| {
            be32(t, 8 + i * 4).map_or(0.0, |v| f64::from(v.cast_signed()) / 65536.0)
        };
        if let Some(t) = chad {
            let col = |c: usize| [num(t, c), num(t, c + 3), num(t, c + 6)];
            return Home(Mat3::from_cols(col(0), col(1), col(2)).inverse());
        }
        // 第二版没有写换算的：白点写的就是设备的。
        let white = p.white.map(f64::from);
        let plain = D50.map(f64::from);
        let same = white.iter().zip(plain).all(|(a, b)| (a - b).abs() < 0.003);
        // 打印的白是纸的颜色，本来就按它算。
        if same || p.version >= 4 || &p.class == b"prtr" {
            return Home(None);
        }
        Home(Some(bradford(plain, white)))
    }

    fn turn(&self, v: [f64; 3]) -> [f64; 3] {
        self.0.as_ref().map_or(v, |m| m.apply64(v))
    }
}

/// 设备的一种颜色，换成 D50 下的 XYZ。
fn device(p: &Profile, v: &[f32]) -> Option<[f64; 3]> {
    if let (Some(m), Some(t)) = (&p.matrix, &p.trc) {
        let v: [f64; 3] = std::array::from_fn(|i| f64::from(t[i].eval(v[i])));
        return Some(m.apply64(v));
    }
    let lut = p.a2b_for(1)?;
    let mut buf = [0.0f32; specular_color::lut::MAX_CH];
    buf.get_mut(..v.len())?.copy_from_slice(v);
    lut.pipe.eval(&mut buf);
    Some(lut.pcs.decode([buf[0], buf[1], buf[2]]).map(f64::from))
}

/// 能表示的颜色在色度图上的一圈，和各个颜色的样子。
fn reach(p: &Profile, home: &Home) -> Vec<[f64; 2]> {
    let corner: &[&[f32]] = match p.color_space {
        ColorSpace::Rgb => &[&[1.0, 0.0, 0.0], &[0.0, 1.0, 0.0], &[0.0, 0.0, 1.0]],
        ColorSpace::Cmyk => &[
            &[0.0, 1.0, 1.0, 0.0],
            &[0.0, 0.0, 1.0, 0.0],
            &[1.0, 0.0, 1.0, 0.0],
            &[1.0, 0.0, 0.0, 0.0],
            &[1.0, 1.0, 0.0, 0.0],
            &[0.0, 1.0, 0.0, 0.0],
        ],
        ColorSpace::Cmy => &[
            &[0.0, 1.0, 1.0],
            &[0.0, 0.0, 1.0],
            &[1.0, 0.0, 1.0],
            &[1.0, 0.0, 0.0],
            &[1.0, 1.0, 0.0],
            &[0.0, 1.0, 0.0],
        ],
        _ => return Vec::new(),
    };
    let all = corner
        .iter()
        .filter_map(|v| xy(home.turn(device(p, v)?)))
        .collect::<Vec<_>>();
    if all.len() == corner.len() {
        all
    } else {
        Vec::new()
    }
}

fn area(p: &[[f64; 2]]) -> f64 {
    let next = p.iter().cycle().skip(1);
    let sum: f64 = p
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    sum.abs() / 2.0
}

/// 色度图：底上是大概的颜色，再画出能表示的范围。
fn diagram(
    s: &mut Sheet,
    [x0, y0, w, h]: [f64; 4],
    [own, plain]: [&[[f64; 2]]; 2],
    white: Option<[f64; 2]>,
) {
    let at = |p: &[f64; 2]| (x0 + p[0] / SPAN[0] * w, y0 + h - p[1] / SPAN[1] * h);
    let path = |all: &[[f64; 2]]| {
        let mut d = String::new();
        for (i, p) in all.iter().enumerate() {
            let (x, y) = at(p);
            let _ = write!(d, "{}{x:.1} {y:.1}", if i == 0 { 'M' } else { 'L' });
        }
        d.push('Z');
        d
    };
    const N: usize = 220;
    let mut rgb = Vec::with_capacity(N * N * 3);
    for j in 0..N {
        for i in 0..N {
            let x = (i as f64 + 0.5) / N as f64 * SPAN[0];
            let y = (1.0 - (j as f64 + 0.5) / N as f64) * SPAN[1];
            let y = y.max(1e-3);
            let (u, v) = (x / y, (1.0 - x - y) / y);
            let c = [
                3.2406 * u - 1.5372 - 0.4986 * v,
                -0.9689 * u + 1.8758 + 0.0415 * v,
                0.0557 * u - 0.2040 + 1.0570 * v,
            ];
            let most = c.iter().fold(1e-6f64, |a, b| a.max(*b));
            rgb.extend(c.map(|c| byte(((c / most).max(0.0) as f32).powf(1.0 / 2.2) * 0.9 + 0.1)));
        }
    }
    let _ = write!(
        s.out,
        "<rect x=\"{x0:.1}\" y=\"{y0:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" fill=\"#fafafa\"/>\
         <clipPath id=\"locus\"><path d=\"{}\"/></clipPath>",
        path(&LOCUS)
    );
    s.image(
        [x0, y0, w, h],
        (N as u32, N as u32),
        &rgb,
        "clip-path=\"url(#locus)\"",
    );
    let mut grid = String::new();
    for i in 0..=7 {
        let x = x0 + f64::from(i) * 0.1 / SPAN[0] * w;
        let _ = write!(grid, "M{x:.1} {y0:.1}V{:.1}", y0 + h);
    }
    for i in 0..=8 {
        let y = y0 + h - f64::from(i) * 0.1 / SPAN[1] * h;
        let _ = write!(grid, "M{x0:.1} {y:.1}H{:.1}", x0 + w);
    }
    let _ = write!(
        s.out,
        "<path fill=\"none\" stroke=\"#000\" stroke-opacity=\".12\" d=\"{grid}\"/>\
         <path fill=\"none\" stroke=\"#666\" d=\"{}\"/>\
         <path fill=\"none\" stroke=\"#fff\" stroke-width=\"1.5\" stroke-dasharray=\"5 4\" d=\"{}\"/>",
        path(&LOCUS),
        path(plain)
    );
    if !own.is_empty() {
        let _ = write!(
            s.out,
            "<path fill=\"none\" stroke=\"#111\" stroke-width=\"2.5\" stroke-linejoin=\"round\" d=\"{}\"/>",
            path(own)
        );
    }
    if let Some(p) = white {
        let (x, y) = at(&p);
        let _ = write!(
            s.out,
            "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"4\" fill=\"#fff\" stroke=\"#111\" stroke-width=\"1.5\"/>"
        );
    }
}

/// 各通道的曲线：屏幕的是数值对亮度，印刷的是墨量对深浅。
fn curves(p: &Profile) -> (String, Vec<Line>) {
    let steps = || (0..=128).map(|i| i as f32 / 128.0);
    if let Some(t) = &p.trc {
        let line = |c: usize| Line {
            color: INKS[c],
            points: steps()
                .map(|v| [f64::from(v), f64::from(t[c].eval(v))])
                .collect(),
        };
        return (t!("色调曲线").to_owned(), (0..3).map(line).collect());
    }
    if let Some(g) = &p.gray_trc {
        let points = steps()
            .map(|v| [f64::from(v), f64::from(g.eval(v))])
            .collect();
        let line = Line {
            color: GREY,
            points,
        };
        return (t!("色调曲线").to_owned(), vec![line]);
    }
    let colors: &[&str] = match p.color_space {
        ColorSpace::Cmyk => &["#00a0d0", "#d0208a", "#d8b400", "#222"],
        ColorSpace::Cmy => &["#00a0d0", "#d0208a", "#d8b400"],
        ColorSpace::Rgb => &INKS,
        _ => return (String::new(), Vec::new()),
    };
    let n = p.color_space.channels();
    let line = |(c, color): (usize, &&'static str)| {
        let points = steps().filter_map(|v| {
            let mut all = vec![0.0f32; n];
            all[c] = v;
            let xyz = device(p, &all)?;
            let l = specular_color::math::xyz_to_lab(xyz.map(|v| v as f32))[0];
            Some([f64::from(v), f64::from(l) / 100.0])
        });
        Line {
            color,
            points: points.collect(),
        }
    };
    let lines = colors.iter().enumerate().map(line).collect();
    (t!("各通道的明度").to_owned(), lines)
}

pub fn draw(b: &[u8], name: &str) -> Option<Sheet> {
    if b.get(36..40)? != b"acsp" {
        return None;
    }
    let own = tag(b, b"desc").and_then(words);
    let mut s = Sheet::new(own.as_deref().unwrap_or(name));
    let class = match b.get(12..16)? {
        b"mntr" => t!("色彩配置", "显示设备"),
        b"scnr" => t!("色彩配置", "输入设备（扫描仪、相机）"),
        b"prtr" => t!("色彩配置", "输出设备（打印机、印刷机）"),
        b"spac" => t!("色彩配置", "色彩空间转换"),
        b"link" => t!("色彩配置", "设备链接"),
        b"abst" => t!("色彩配置", "抽象效果"),
        b"nmcl" => t!("色彩配置", "专色表"),
        _ => "",
    };
    s.row(t!("色彩配置", "用途"), class);
    s.row(t!("色彩空间"), &sign(b, 16));
    s.row(t!("色彩配置", "连接空间"), &sign(b, 20));
    let version = format!("{}.{}", b[8], b[9] >> 4);
    s.row(t!("版本"), &format!("ICC {version}"));
    let when = [24, 26, 28, 30, 32].map(|at| be16(b, at));
    if when[0] > 1900 && (1..=12).contains(&when[1]) && (1..=31).contains(&when[2]) {
        let [y, m, d, h, min] = when;
        s.row(
            t!("创建时间"),
            &format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}"),
        );
    }
    let intent = match be32(b, 64)? {
        0 => t!("色彩配置", "可感知"),
        1 => t!("色彩配置", "相对比色"),
        2 => t!("色彩配置", "饱和度优先"),
        3 => t!("色彩配置", "绝对比色"),
        _ => "",
    };
    s.row(t!("渲染方式"), intent);
    let maker = tag(b, b"dmnd").and_then(words);
    s.row(t!("制造商"), &maker.unwrap_or_else(|| sign(b, 48)));
    let model = tag(b, b"dmdd").and_then(words);
    s.row(t!("型号"), &model.unwrap_or_else(|| sign(b, 52)));
    let right = tag(b, b"cprt").and_then(words);
    s.row(t!("版权"), &right.unwrap_or_default());

    // 设备链接、专色表和新一代的：没有可以画的范围。
    let Ok(p) = Profile::parse(b) else {
        return Some(s);
    };
    let home = Home::find(b, &p);
    let range = reach(&p, &home);
    // 比较用的 sRGB，和它用同一个白点。
    let plain = specular_color::math::bt709_to_pcs().0;
    let plain: Vec<[f64; 2]> = (0..3)
        .filter_map(|c| xy(home.turn([plain[0][c], plain[1][c], plain[2][c]])))
        .collect();
    // 印刷品的白是纸的颜色。
    let white = match p.color_space {
        ColorSpace::Rgb => device(&p, &[1.0; 3]),
        ColorSpace::Cmyk => device(&p, &[0.0; 4]),
        ColorSpace::Cmy => device(&p, &[0.0; 3]),
        ColorSpace::Gray => Some(D50.map(f64::from)),
        _ => None,
    };
    let white = white.and_then(|w| xy(home.turn(w)));
    if let Some(w) = white {
        s.row(t!("白点"), &format!("x {:.4}  y {:.4}", w[0], w[1]));
    }
    if range.len() == 3 {
        let k = area(&range) / area(&plain) * 100.0;
        s.row(t!("色域大小"), &tf!("sRGB 的 {n}%", n = format!("{k:.0}")));
    }
    let (label, lines) = curves(&p);
    s.y += 36.0;
    let y = s.y;
    let (w, h) = (440.0, 440.0 * SPAN[1] / SPAN[0]);
    let mut x = EDGE;
    let mut high: f64 = 0.0;
    if !range.is_empty() {
        s.head(x, y, t!("可表示的颜色范围（虚线为 sRGB）"));
        diagram(&mut s, [x, y + 12.0, w, h], [&range, &plain], white);
        x = WIDE / 2.0 + 20.0;
        high = h;
    }
    if !lines.is_empty() {
        s.head(x, y, &label);
        s.chart([x, y + 12.0, w, w], &lines, p.a2b_for(1).is_none());
        high = high.max(w);
    }
    if high > 0.0 {
        s.y += 12.0 + high;
    }
    Some(s)
}

/// 有没有能用的描述：两种读法应该一致。
#[cfg(test)]
pub(super) fn named(b: &[u8]) -> (Option<String>, Option<String>) {
    (
        tag(b, b"desc").and_then(words),
        specular_color::icc::description(b),
    )
}
