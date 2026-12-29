//! 刀路和打印路径：3D 打印和数控机床用的 G-code。
//!
//! `read` 逐行走一遍，记下每一段路是哪一种、有多宽多高；这里把打印的画成一条条有厚度的料，
//! 切削的画成线，交给看模型的那一套。每一层顶上有多高另外记着，界面上可以一层层看。

mod binary;
mod read;

use std::sync::{Arc, Mutex, PoisonError, Weak};

use specular_archive::{Archive, Options};
use specular_core::Source;
use specular_decode::{DecodeError, Format, HeaderFacts, Result, Session};
use specular_mesh::{Limits, Material, Mesh, Strand, Thin, Unit, Up};

use read::{Kind, Run, Walk};

/// 一份最多画多少段；再多的先把几乎在一条直线上的并起来。
const MANY: usize = 1_500_000;
const MOST: usize = 9_000_000;
/// 拐弯比这还急的，断开重画（两段夹角一半的余弦）。
const SHARP: f64 = 0.45;

/// 名字像刀路的；`nc`、`tap` 也有别的用处，还要看内容。
pub fn is_path(ext: &str) -> bool {
    matches!(
        ext,
        "gcode" | "gco" | "g" | "gc" | "nc" | "ngc" | "ncc" | "tap" | "cnc" | "bgcode"
    )
}

/// 里面没有刀路的返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if binary::sniff(b) {
        return Some(match binary::text(b) {
            Some((text, whole)) => {
                let torn = (!whole).then(crate::torn);
                show(source, &[text], torn)
            }
            None => Err(DecodeError::Malformed("not a whole binary G-code".into())),
        });
    }
    read::sniff(b).then(|| show(source, &[b.to_vec()], None))
}

/// 切好片的 3MF：模型已经去掉，只剩打印路径。
pub fn sliced(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if crate::extension(source.path()) != "3mf" || !b.starts_with(b"PK") {
        return None;
    }
    let pack = Archive::from_bytes(b.to_vec(), Options::default()).ok()?;
    let mut plates: Vec<(u32, usize)> = (pack.entries().iter().enumerate())
        .filter_map(|(i, e)| {
            let name = e.name.strip_prefix("Metadata/plate_")?;
            Some((name.strip_suffix(".gcode")?.parse().ok()?, i))
        })
        .collect();
    plates.sort_unstable();
    let all: Vec<Vec<u8>> = (plates.iter())
        .filter_map(|(_, i)| pack.read(*i).ok())
        .collect();
    let torn = (all.len() < plates.len()).then(crate::torn);
    (!all.is_empty()).then(|| show(source, &all, torn))
}

fn show(source: &Arc<Source>, all: &[Vec<u8>], torn: Option<&str>) -> Result<Arc<dyn Session>> {
    let mut walks: Vec<Walk> = all.iter().map(|b| read::read(b)).collect();
    walks.retain(|w| !w.runs.is_empty());
    if walks.is_empty() {
        return Err(crate::told(t!("文件中没有刀具或打印头的移动路径")));
    }
    let print = walks.iter().any(|w| w.print);
    let header = facts(&walks);
    let mut notes: Vec<String> = torn.into_iter().map(str::to_owned).collect();
    let odd: usize = walks.iter().map(|w| w.unread).sum();
    if odd > 0 {
        notes.push(tf!("{n} 行使用了变量、子程序或宏，未显示", n = odd));
    }
    let mut layers: Vec<f32> = Vec::new();
    for w in &walks {
        layers.extend(w.layers.iter().map(|z| *z as f32));
    }
    layers.sort_by(f32::total_cmp);
    layers.dedup_by(|a, b| *a - *b < 0.005);
    beside(&mut walks);
    let runs: Vec<Run> = walks.into_iter().flat_map(|w| w.runs).collect();
    let mesh = if print {
        printed(runs)?
    } else {
        layers.clear();
        cut(runs)?
    };
    keep(source, layers);
    crate::remarks::put(source, notes);
    Ok(specular_decode::mesh_session(
        Arc::clone(source),
        Format::ThreeMf,
        mesh,
        Some(header),
    ))
}

/// 几张打印板并排放着。
fn beside(walks: &mut [Walk]) {
    let mut right = 0.0;
    for (n, w) in walks.iter_mut().enumerate() {
        let xs = || w.runs.iter().flat_map(|r| &r.at).map(|p| p[0]);
        let (low, high) = xs().fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)));
        if n == 0 {
            right = high;
            continue;
        }
        let gap = (high - low) * 0.15 + 10.0;
        let by = right + gap - low;
        w.runs
            .iter_mut()
            .flat_map(|r| &mut r.at)
            .for_each(|p| p[0] += by);
        right = high + by;
    }
}

/// 离前后两点的连线不到 `near` 的点去掉。
fn thinned(at: &[[f64; 3]], near: f64) -> Vec<[f64; 3]> {
    let mut out: Vec<[f64; 3]> = Vec::with_capacity(at.len());
    let mut first = 0;
    let Some(start) = at.first() else { return out };
    out.push(*start);
    let mut last = 1;
    while last < at.len() {
        let next = last + 1;
        let straight = next < at.len()
            && next - first < 64
            && (first + 1..next).all(|k| off(at[k], at[first], at[next]) < near);
        if !straight {
            out.push(at[last]);
            first = last;
        }
        last = next;
    }
    out
}

/// 点离一段线有多远。
fn off(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = [0, 1, 2].map(|i| b[i] - a[i]);
    let v = [0, 1, 2].map(|i| p[i] - a[i]);
    let l: f64 = d.iter().map(|c| c * c).sum();
    let t = if l > 0.0 {
        ((0..3).map(|i| d[i] * v[i]).sum::<f64>() / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (0..3)
        .map(|i| (v[i] - d[i] * t).powi(2))
        .sum::<f64>()
        .sqrt()
}

fn segments(runs: &[Run]) -> usize {
    runs.iter().map(|r| r.at.len().saturating_sub(1)).sum()
}

/// 太多就并一并，还是太多就说清楚。
fn fewer(runs: &mut [Run]) -> Result<()> {
    for near in [0.01, 0.04] {
        if near > 0.02 && segments(runs) <= MANY {
            break;
        }
        for r in runs.iter_mut() {
            r.at = thinned(&r.at, near);
        }
    }
    match segments(runs) > MOST {
        true => Err(crate::told(t!("路径过多，超出可显示的范围"))),
        false => Ok(()),
    }
}

fn linear(c: [u8; 3]) -> [f32; 4] {
    let l = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    [l(c[0]), l(c[1]), l(c[2]), 1.0]
}

/// 打印出来的料：横着看是个扁的菱形，边上的光滑过渡，看上去就是一条圆滚滚的料。
fn printed(mut runs: Vec<Run>) -> Result<Mesh> {
    fewer(&mut runs)?;
    // 用了不止一种料的，按料的颜色；不然按是哪一种路径。
    let mut tools: Vec<[u8; 3]> = runs.iter().filter_map(|r| r.ink).collect();
    tools.sort_unstable();
    tools.dedup();
    let by_ink = tools.len() > 1;
    let look = |r: &Run| match r.ink.filter(|_| by_ink) {
        Some(c) => (String::new(), c),
        None => (r.kind.name().to_owned(), r.kind.colour()),
    };
    runs.sort_by_key(|r| {
        if by_ink {
            (r.ink, Kind::Other)
        } else {
            (None, r.kind)
        }
    });
    let many = segments(&runs);
    // 特别多的不画底下那一半。
    let sides: u32 = if many > MANY { 3 } else { 4 };
    let mut at: Vec<[f32; 3]> = Vec::with_capacity((many + runs.len()) * sides as usize);
    let mut faces: Vec<u32> = Vec::with_capacity(many * sides as usize * 6);
    let mut looks: Vec<((String, [u8; 3]), u32)> = Vec::new();
    for r in &runs {
        let own = look(r);
        if looks.last().is_none_or(|l| l.0 != own) {
            looks.push((own, (faces.len() / 3) as u32));
        }
        strand(r, sides, &mut at, &mut faces);
    }
    let limits = Limits::default();
    let mut m = specular_mesh::from_triangles(at, faces, None, &limits)
        .map_err(|e| DecodeError::Malformed(e.to_string()))?;
    let all = (m.indices.len() / 3) as u32;
    m.parts.clear();
    m.materials.clear();
    for (n, ((name, colour), first)) in looks.iter().enumerate() {
        let end = looks.get(n + 1).map_or(all, |l| l.1).min(all);
        if end > *first {
            m.parts.push(specular_mesh::Part {
                first: *first,
                count: end - first,
                material: Some(m.materials.len() as u32),
            });
            m.materials.push(Material {
                name: name.clone(),
                base_color: linear(*colour),
                ..Material::default()
            });
        }
    }
    m.thin = Thin {
        segments: many,
        points: 0,
        triangles: m.indices.len() / 3,
        vertices: m.positions.len(),
    };
    (m.unit, m.up) = (Unit::Millimetre, Up::Z);
    Ok(m)
}

fn strand(r: &Run, sides: u32, at: &mut Vec<[f32; 3]>, faces: &mut Vec<u32>) {
    let (half, tall) = (r.wide * 0.5, r.tall);
    // 每一段朝哪儿走；原地不动的跳过。
    let mut way: Vec<(usize, [f64; 2])> = Vec::with_capacity(r.at.len());
    let mut last = 0;
    for i in 1..r.at.len() {
        let d = [r.at[i][0] - r.at[last][0], r.at[i][1] - r.at[last][1]];
        let l = d[0].hypot(d[1]);
        if l > 1e-4 {
            way.push((last, d.map(|c| c / l)));
            last = i;
        }
    }
    let mut ring = |i: usize, side: [f64; 2]| {
        let from = at.len() as u32;
        let [x, y, z] = r.at[i];
        let mid = z - tall * 0.5;
        let mut put = |x: f64, y: f64, z: f64| at.push([x as f32, y as f32, z as f32]);
        put(x + side[0], y + side[1], mid);
        put(x, y, z);
        put(x - side[0], y - side[1], mid);
        if sides == 4 {
            put(x, y, z - tall);
        }
        from
    };
    let square = |d: [f64; 2]| [-d[1] * half, d[0] * half];
    let Some(&(first, d)) = way.first() else {
        return;
    };
    let mut from = ring(first, square(d));
    let shut = |faces: &mut Vec<u32>, i: u32, end: bool| {
        for (a, b) in [(1, 2), (2, 3)].into_iter().take(sides as usize - 2) {
            let (a, b) = if end { (a, b) } else { (b, a) };
            faces.extend_from_slice(&[i, i + a, i + b]);
        }
    };
    shut(faces, from, false);
    for (k, &(_, d)) in way.iter().enumerate() {
        let ahead = way.get(k + 1);
        let here = ahead.map_or(last, |a| a.0);
        // 两段的边正好接上，太尖的除外。
        let meet = ahead.and_then(|&(_, e)| {
            let n = [-d[1] - e[1], d[0] + e[0]];
            let l = n[0].hypot(n[1]);
            let n = n.map(|c| c / l);
            let c = n[0] * -d[1] + n[1] * d[0];
            (l > 1e-6 && c > SHARP).then(|| n.map(|v| v * half / c))
        });
        let to = ring(here, meet.unwrap_or(square(d)));
        for a in 0..sides - (4 - sides) {
            let b = (a + 1) % sides;
            faces.extend_from_slice(&[from + a, to + b, to + a, from + a, from + b, to + b]);
        }
        from = match (meet, ahead) {
            (None, Some(&(_, e))) => ring(here, square(e)),
            _ => to,
        };
    }
    shut(faces, from, true);
}

/// 刀具走的路：切削的、抬起来挪地方的各是一种颜色的线。
fn cut(mut runs: Vec<Run>) -> Result<Mesh> {
    fewer(&mut runs)?;
    let strands = runs
        .into_iter()
        .map(|r| Strand {
            joined: true,
            at: r.at.iter().map(|p| p.map(|c| c as f32)).collect(),
            base: linear(r.kind.colour()),
            ..Strand::default()
        })
        .collect();
    let mut m = specular_mesh::from_triangles_and_strands(
        Vec::new(),
        Vec::new(),
        None,
        strands,
        &Limits::default(),
    )
    .map_err(|e| DecodeError::Malformed(e.to_string()))?;
    (m.unit, m.up) = (Unit::Millimetre, Up::Z);
    Ok(m)
}

fn facts(walks: &[Walk]) -> HeaderFacts {
    let mut fields: Vec<(String, String)> = Vec::new();
    for (n, w) in walks.iter().enumerate() {
        if walks.len() > 1 {
            fields.push((t!("打印板").into(), (n + 1).to_string()));
        }
        fields.extend(w.facts().into_iter().map(|(k, v)| (k.to_owned(), v)));
    }
    HeaderFacts {
        fields,
        ..Default::default()
    }
}

/// 哪份内容、每一层顶上有多高。
type Kept = (Weak<Source>, Arc<[f32]>);

static LAYERS: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

fn keep(source: &Arc<Source>, layers: Vec<f32>) {
    let mut all = LAYERS.lock().unwrap_or_else(PoisonError::into_inner);
    let own = Arc::as_ptr(source);
    all.retain(|(w, _)| w.strong_count() > 0 && w.as_ptr() != own);
    if layers.len() > 1 {
        all.push((Arc::downgrade(source), layers.into()));
    }
}

/// 一层层打印的：每一层顶上有多高，从下往上。
pub fn layers(s: &dyn Session) -> Option<Arc<[f32]>> {
    let own = Arc::as_ptr(s.source());
    let all = LAYERS.lock().unwrap_or_else(PoisonError::into_inner);
    let found = all.iter().find(|(w, _)| w.as_ptr() == own);
    found.map(|(_, l)| Arc::clone(l))
}

#[cfg(test)]
mod tests;
