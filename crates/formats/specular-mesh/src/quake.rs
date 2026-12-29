//! Quake's models (`.mdl`, "IDPO" version 6, with their skins and palette) and Quake III's
//! (`.md3`, "IDP3" version 15; its pictures lie beside it, `.skin` files say which). The first
//! frame of an animation is shown.

use std::collections::HashMap;

use crate::builder::Builder;
use crate::soup::{Bin, Skins, Soup, tga, wearing};
use crate::{Limits, Mesh, Resolver, Result, Up, bad};

pub(crate) fn is_md3(d: &[u8]) -> bool {
    d.starts_with(b"IDP3") && Bin(d).u32(4) == 15
}

pub(crate) fn is_mdl(d: &[u8]) -> bool {
    d.starts_with(b"IDPO") && Bin(d).u32(4) == 6
}

pub(crate) fn read_md3(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let r = Bin(d);
    let mut b = Builder::new(limits);
    b.up = Up::Z;
    let mut skins = Skins::new(resolver);
    let worn = skin_file(resolver, limits);
    let mut at = r.len(100);
    for _ in 0..r.len(84).min(1024) {
        if at + 108 > d.len() {
            break;
        }
        let name = r.text(at + 4, 64);
        let n = r.len(at + 80);
        let shader = r.text(at + r.len(at + 92), 64);
        let mut s = Soup::default();
        let st = at + r.len(at + 96);
        let xyz = at + r.len(at + 100);
        for (p, t) in r.table(xyz, n, 8)?.zip(r.table(st, n, 8)?) {
            s.at.push([0, 2, 4].map(|k| f32::from(r.i16(p + k)) / 64.0));
            let turn = |v: u8| f32::from(v) * std::f32::consts::TAU / 256.0;
            let ((sa, ca), (sb, cb)) = (turn(r.u8(p + 7)).sin_cos(), turn(r.u8(p + 6)).sin_cos());
            s.normals.push([ca * sb, sa * sb, cb]);
            s.uv.push(r.v2(t));
        }
        let picture = worn.get(&name.to_ascii_lowercase()).unwrap_or(&shader);
        let t = skins.named(picture, &mut b);
        let m = wearing(name, t, &b);
        let m = b.add_material(m);
        for f in r.table(at + r.len(at + 88), r.len(at + 84), 12)? {
            s.faces.push(([0, 4, 8].map(|k| r.u32(f + k)), Some(m)));
        }
        s.pour(&mut b)?;
        let end = r.len(at + 104);
        if end == 0 {
            break;
        }
        at += end;
    }
    if r.len(76) > 1 {
        b.note(format!("first of {} animation frames", r.len(76)));
    }
    let title = r.text(8, 64);
    let mut m = b.finish()?;
    m.title = Some(title).filter(|t| !t.is_empty());
    Ok(m)
}

/// The pictures the surfaces wear, from `<model>_default.skin`.
fn skin_file(resolver: &dyn Resolver, limits: &Limits) -> HashMap<String, String> {
    let text = resolver
        .stem()
        .and_then(|s| {
            resolver
                .read(&format!("{s}_default.skin"), limits.max_side_file)
                .ok()
        })
        .unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|l| l.split_once(','))
        .map(|(a, b)| (a.trim().to_ascii_lowercase(), b.trim().to_owned()))
        .filter(|(_, b)| !b.is_empty())
        .collect()
}

pub(crate) fn read_mdl(d: &[u8], limits: &Limits) -> Result<Mesh> {
    let r = Bin(d);
    let (scale, origin) = (r.v3(8), r.v3(20));
    let (skins, w, h) = (r.len(48), r.len(52), r.len(56));
    let (nv, nt) = (r.len(60), r.len(64));
    if nv == 0 || nt == 0 || w * h > d.len() {
        return bad("MDL counts");
    }
    let mut b = Builder::new(limits);
    b.up = Up::Z;
    let mut at = 84;
    let mut picture = None;
    for _ in 0..skins {
        // One skin, or several that take turns.
        let n = match r.u32(at) {
            0 => {
                at += 4;
                1
            }
            _ => {
                let n = r.len(at + 4);
                at += 8 + 4 * n.min(d.len());
                n
            }
        };
        if picture.is_none() {
            picture = d.get(at..at + w * h);
        }
        at = match n.checked_mul(w * h) {
            Some(size) if at + size <= d.len() => at + size,
            _ => return bad("MDL skins"),
        };
    }
    let texture = picture.and_then(|p| {
        let pixels = p.iter().map(|i| {
            let [r, g, b] = PALETTE[usize::from(*i)];
            [r, g, b, 255]
        });
        b.add_image(tga(w, h, pixels))
    });
    let m = wearing(String::new(), texture, &b);
    let m = b.add_material(m);
    let seams = r.table(at, nv, 12)?;
    let st: Vec<_> = seams
        .map(|v| (r.u32(v) != 0, r.i32(v + 4) as f32, r.i32(v + 8) as f32))
        .collect();
    let faces = r.table(at + 12 * nv, nt, 16)?;
    let mut frame = at + 12 * nv + 16 * nt;
    let mut frames = r.len(68);
    if r.u32(frame) == 0 {
        frame += 4;
    } else {
        let n = r.len(frame + 4);
        frames = frames.max(n);
        frame += 16 + 4 * n.min(d.len());
    }
    let title = r.text(frame + 8, 16);
    let at: Vec<[f32; 3]> = r
        .table(frame + 24, nv, 4)?
        .map(|v| [0, 1, 2].map(|k| f32::from(r.u8(v + k)) * scale[k] + origin[k]))
        .collect();
    let mut s = Soup::default();
    // A vertex on the seam has two places in the picture: front and back.
    let mut made: HashMap<(usize, bool), u32> = HashMap::new();
    for f in faces {
        let front = r.u32(f) != 0;
        let mut corner = [u32::MAX; 3];
        for (k, c) in corner.iter_mut().enumerate() {
            let v = r.len(f + 4 + 4 * k);
            let (Some(p), Some((seam, x, y))) = (at.get(v), st.get(v)) else {
                continue;
            };
            let back = !front && *seam;
            *c = *made.entry((v, back)).or_insert_with(|| {
                let x = if back { x + w as f32 / 2.0 } else { *x };
                s.at.push(*p);
                s.uv.push([(x + 0.5) / w as f32, (y + 0.5) / h as f32]);
                (s.at.len() - 1) as u32
            });
        }
        // Quake lists them clockwise.
        s.faces.push(([corner[0], corner[2], corner[1]], Some(m)));
    }
    s.pour(&mut b)?;
    if frames > 1 {
        b.note(format!("first of {frames} animation frames"));
    }
    let mut m = b.finish()?;
    m.title = Some(title).filter(|t| !t.is_empty());
    Ok(m)
}

/// Quake's colours, which its author put in the public domain.
#[rustfmt::skip]
const PALETTE: [[u8; 3]; 256] = [
    [0, 0, 0], [15, 15, 15], [31, 31, 31], [47, 47, 47], [63, 63, 63], [75, 75, 75], [91, 91, 91], [107, 107, 107],
    [123, 123, 123], [139, 139, 139], [155, 155, 155], [171, 171, 171], [187, 187, 187], [203, 203, 203], [219, 219, 219], [235, 235, 235],
    [15, 11, 7], [23, 15, 11], [31, 23, 11], [39, 27, 15], [47, 35, 19], [55, 43, 23], [63, 47, 23], [75, 55, 27],
    [83, 59, 27], [91, 67, 31], [99, 75, 31], [107, 83, 31], [115, 87, 31], [123, 95, 35], [131, 103, 35], [143, 111, 35],
    [11, 11, 15], [19, 19, 27], [27, 27, 39], [39, 39, 51], [47, 47, 63], [55, 55, 75], [63, 63, 87], [71, 71, 103],
    [79, 79, 115], [91, 91, 127], [99, 99, 139], [107, 107, 151], [115, 115, 163], [123, 123, 175], [131, 131, 187], [139, 139, 203],
    [0, 0, 0], [7, 7, 0], [11, 11, 0], [19, 19, 0], [27, 27, 0], [35, 35, 0], [43, 43, 7], [47, 47, 7],
    [55, 55, 7], [63, 63, 7], [71, 71, 7], [75, 75, 11], [83, 83, 11], [91, 91, 11], [99, 99, 11], [107, 107, 15],
    [7, 0, 0], [15, 0, 0], [23, 0, 0], [31, 0, 0], [39, 0, 0], [47, 0, 0], [55, 0, 0], [63, 0, 0],
    [71, 0, 0], [79, 0, 0], [87, 0, 0], [95, 0, 0], [103, 0, 0], [111, 0, 0], [119, 0, 0], [127, 0, 0],
    [19, 19, 0], [27, 27, 0], [35, 35, 0], [47, 43, 0], [55, 47, 0], [67, 55, 0], [75, 59, 7], [87, 67, 7],
    [95, 71, 7], [107, 75, 11], [119, 83, 15], [131, 87, 19], [139, 91, 19], [151, 95, 27], [163, 99, 31], [175, 103, 35],
    [35, 19, 7], [47, 23, 11], [59, 31, 15], [75, 35, 19], [87, 43, 23], [99, 47, 31], [115, 55, 35], [127, 59, 43],
    [143, 67, 51], [159, 79, 51], [175, 99, 47], [191, 119, 47], [207, 143, 43], [223, 171, 39], [239, 203, 31], [255, 243, 27],
    [11, 7, 0], [27, 19, 0], [43, 35, 15], [55, 43, 19], [71, 51, 27], [83, 55, 35], [99, 63, 43], [111, 71, 51],
    [127, 83, 63], [139, 95, 71], [155, 107, 83], [167, 123, 95], [183, 135, 107], [195, 147, 123], [211, 163, 139], [227, 179, 151],
    [171, 139, 163], [159, 127, 151], [147, 115, 135], [139, 103, 123], [127, 91, 111], [119, 83, 99], [107, 75, 87], [95, 63, 75],
    [87, 55, 67], [75, 47, 55], [67, 39, 47], [55, 31, 35], [43, 23, 27], [35, 19, 19], [23, 11, 11], [15, 7, 7],
    [187, 115, 159], [175, 107, 143], [163, 95, 131], [151, 87, 119], [139, 79, 107], [127, 75, 95], [115, 67, 83], [107, 59, 75],
    [95, 51, 63], [83, 43, 55], [71, 35, 43], [59, 31, 35], [47, 23, 27], [35, 19, 19], [23, 11, 11], [15, 7, 7],
    [219, 195, 187], [203, 179, 167], [191, 163, 155], [175, 151, 139], [163, 135, 123], [151, 123, 111], [135, 111, 95], [123, 99, 83],
    [107, 87, 71], [95, 75, 59], [83, 63, 51], [67, 51, 39], [55, 43, 31], [39, 31, 23], [27, 19, 15], [15, 11, 7],
    [111, 131, 123], [103, 123, 111], [95, 115, 103], [87, 107, 95], [79, 99, 87], [71, 91, 79], [63, 83, 71], [55, 75, 63],
    [47, 67, 55], [43, 59, 47], [35, 51, 39], [31, 43, 31], [23, 35, 23], [15, 27, 19], [11, 19, 11], [7, 11, 7],
    [255, 243, 27], [239, 223, 23], [219, 203, 19], [203, 183, 15], [187, 167, 15], [171, 151, 11], [155, 131, 7], [139, 115, 7],
    [123, 99, 7], [107, 83, 0], [91, 71, 0], [75, 55, 0], [59, 43, 0], [43, 31, 0], [27, 15, 0], [11, 7, 0],
    [0, 0, 255], [11, 11, 239], [19, 19, 223], [27, 27, 207], [35, 35, 191], [43, 43, 175], [47, 47, 159], [47, 47, 143],
    [47, 47, 127], [47, 47, 111], [47, 47, 95], [43, 43, 79], [35, 35, 63], [27, 27, 47], [19, 19, 31], [11, 11, 15],
    [43, 0, 0], [59, 0, 0], [75, 7, 0], [95, 7, 0], [111, 15, 0], [127, 23, 7], [147, 31, 7], [163, 39, 11],
    [183, 51, 15], [195, 75, 27], [207, 99, 43], [219, 127, 59], [227, 151, 79], [231, 171, 95], [239, 191, 119], [247, 211, 139],
    [167, 123, 59], [183, 155, 55], [199, 195, 55], [231, 227, 87], [127, 191, 255], [171, 231, 255], [215, 255, 255], [103, 0, 0],
    [139, 0, 0], [179, 0, 0], [215, 0, 0], [255, 0, 0], [255, 243, 147], [255, 247, 199], [255, 255, 255], [159, 91, 83],
];
