//! Maya ASCII scenes (`.ma`): the polygon meshes and NURBS surfaces where their transforms
//! put them, with their materials and textures, moved by keyed transforms, skins and blend
//! shapes.
//!
//! A scene keeps how a mesh was made rather than the mesh wherever it can. The plain shapes
//! at the start of such a history are made here; other steps of it are passed over and
//! counted, and a mesh with nothing left of it is counted as not shown.

mod look;
mod moves;
mod parse;
mod shapes;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use crate::builder::{Affine, Builder, Own};
use crate::curved::geom::{Sheet, Surface};
use crate::curved::{full, untrimmed};
use crate::poly::{Attr, Creases, Poly, emit, emit_smooth};
use crate::{Error, Limits, Mesh, Resolver, Result, Unit, Up};

use look::Looks;
use moves::Rig;
use parse::File;

/// Groups within groups, and steps of a history.
const DEEP: usize = 200;
/// Places one thing is shown at.
const PLACES: usize = 10_000;

/// Whether `d` starts like a Maya ASCII scene.
pub fn is_maya(d: &[u8]) -> bool {
    let head = &d[..d.len().min(4096)];
    head.starts_with(b"//Maya ASCII")
        || memchr::memmem::find(head, b"requires maya").is_some()
            && memchr::memmem::find(d, b"createNode ").is_some()
}

/// Polygons before they are put anywhere.
#[derive(Clone, Default)]
struct Net {
    points: Vec<[f32; 3]>,
    counts: Vec<u32>,
    corners: Vec<u32>,
    /// One for each corner, or none.
    uvs: Vec<[f32; 2]>,
    colors: Vec<[u8; 4]>,
    normals: Vec<[f32; 3]>,
    /// Corners with the same key share a normal.
    keys: Vec<u32>,
    /// Of its faces, drawn closed.
    holes: usize,
}

/// What could not be shown.
#[derive(Default)]
struct Left {
    history: usize,
    steps: usize,
    hidden: usize,
    trims: usize,
    curves: usize,
    kinds: usize,
    holes: usize,
}

pub fn read(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let f = File::read(d).ok_or(Error::Empty)?;
    let mut b = Builder::new(limits);
    let mut left = Left::default();
    let mut looks = Looks::new(resolver);
    let mut rig = Rig::of(&f);
    let mut drawn = 0;
    for (n, node) in f.nodes.iter().enumerate() {
        match node.kind {
            "mesh" | "nurbsSurface" | "subdiv" => {}
            "nurbsCurve" => {
                left.curves += usize::from(node.yes("io") != Some(true));
                continue;
            }
            "gpuCache" | "aiStandIn" | "bezierCurve" | "pfxHair" | "fluidShape" => {
                left.kinds += 1;
                continue;
            }
            _ => continue,
        }
        // What only feeds a step of another's history.
        if node.yes("io") == Some(true) {
            continue;
        }
        let mut places = Vec::new();
        for (i, p) in node.parents.iter().enumerate() {
            let from = places.len();
            put(&f, *p, 0, &mut places);
            places[from..].iter_mut().for_each(|p| p.2 = i);
        }
        if places.is_empty() || off(&f, n) {
            left.hidden += 1;
            continue;
        }
        if node.kind == "nurbsSurface" {
            match sheet(&f, n, &places, &mut looks, &mut b, &mut left)? {
                true => drawn += 1,
                false => left.history += 1,
            }
            continue;
        }
        let mut steps = 0;
        let Some(net) = made(&f, n, &mut steps, 0) else {
            left.history += 1;
            continue;
        };
        left.steps += usize::from(steps > 0);
        left.holes += net.holes;
        drawn += 1;
        let creases = (node.word("dsm") == Some("2")).then(|| Creases {
            round: true,
            ..Creases::default()
        });
        let alone = places.len() == 1;
        for (world, parent, instance) in &places {
            let faces = looks.faces(&f, n, *instance, net.counts.len(), &mut b);
            let mut p = Poly::new(&net.points, &net.counts, &net.corners);
            let one = net.corners.len();
            if net.uvs.len() == one {
                p.uvs = Attr::Corner(&net.uvs);
            }
            if net.colors.len() == one {
                p.colors = Attr::Corner(&net.colors);
            }
            if net.normals.len() == one {
                p.normals = Attr::Corner(&net.normals);
            } else if net.keys.len() == one {
                p.smooth_keys = Some(&net.keys);
            }
            p.face_materials = faces.each.as_deref();
            p.material = faces.all;
            if let Some(c) = &creases {
                emit_smooth(&mut b, &p, c, world)?;
                continue;
            }
            let first = b.vertex_count();
            let held = rig.as_mut().filter(|_| alone);
            b.own = held.is_some().then(Own::default);
            emit(&mut b, &p, world)?;
            if let Some(r) = held {
                r.hold(&mut b, first, &net.points, (n, *parent, world));
            }
        }
    }
    if let Some(r) = rig {
        r.done(&mut b);
    }
    finish(b, &f, &left, &looks, drawn)
}

fn finish(mut b: Builder, f: &File, left: &Left, looks: &Looks, drawn: usize) -> Result<Mesh> {
    b.up = Up::Y;
    b.unit = match f.length {
        "mm" | "millimeter" => Unit::Millimetre,
        "m" | "meter" => Unit::Metre,
        "in" | "inch" => Unit::Inch,
        "ft" | "foot" => Unit::Foot,
        "cm" | "centimeter" => Unit::Centimetre,
        _ => Unit::Unknown,
    };
    let mut tell = |n: usize, what: &str| {
        if n > 0 {
            b.note(format!("{n} {what}"));
        }
    };
    tell(
        left.history,
        "objects kept only as their construction history not shown",
    );
    tell(left.steps, "modifiers not applied");
    tell(f.others, "referenced scenes not loaded");
    tell(left.hidden, "hidden objects left out");
    tell(left.trims, "trimmed surfaces drawn whole");
    tell(left.curves, "curves not shown");
    tell(left.kinds, "objects of other kinds not shown");
    tell(left.holes, "holes in faces drawn closed");
    tell(looks.made_up, "procedural materials drawn in one colour");
    if drawn == 0 && (left.history > 0 || f.others > 0) {
        return Err(Error::Unsupported(
            "only kept as a construction history".into(),
        ));
    }
    b.note(format!("{drawn} objects"));
    b.generator = Some(match &f.version {
        Some(v) => format!("Maya {v}"),
        None => "Maya".to_owned(),
    });
    let mut mesh = b.finish()?;
    mesh.format = None;
    Ok(mesh)
}

/// Whether a node is not to be seen.
fn off(f: &File, n: usize) -> bool {
    let node = &f.nodes[n];
    let layer = || {
        let from = f.input(n, "do").or_else(|| f.input(n, "do.drawInfo"));
        from.is_some_and(|(l, _)| f.nodes[l].yes("v") == Some(false))
    };
    let own = |v: &str| node.yes(v) == Some(false);
    own("v") || own("lodv") || node.yes("ove") == Some(true) && own("ovv") || layer()
}

/// All places a transform is at: its world, itself, and room for which instance it is.
fn put(f: &File, n: usize, deep: usize, out: &mut Vec<(Affine, usize, usize)>) {
    if deep > DEEP || out.len() >= PLACES || off(f, n) {
        return;
    }
    let own = moves::Own::of(f, n).rest();
    let node = &f.nodes[n];
    if node.parents.is_empty() || node.yes("it") == Some(false) {
        out.push((own, n, 0));
        return;
    }
    for p in &node.parents {
        let from = out.len();
        put(f, *p, deep + 1, out);
        for o in &mut out[from..] {
            *o = (o.0.then_after(&own), n, 0);
        }
    }
}

/// The polygons of a mesh node, or of what comes before it in its history. `steps`: how many
/// steps were passed over that change them.
fn made(f: &File, n: usize, steps: &mut usize, deep: usize) -> Option<Net> {
    if deep > DEEP {
        return None;
    }
    let node = &f.nodes[n];
    if node.kind == "mesh" && node.has("fc") {
        return saved(node);
    }
    if let Some(net) = shapes::made(node) {
        return Some(net);
    }
    match node.kind {
        "mesh" | "groupParts" | "tweak" | "polySoftEdge" | "polyNormal" | "skinCluster"
        | "blendShape" | "transformGeometry" | "polyMapSewMove" | "polyMapCut" | "polyAutoProj"
        | "polyPlanarProj" | "polyCylProj" | "polySphProj" | "polyTweakUV" | "polyLayoutUV"
        | "deleteComponent" | "polyColorPerVertex" | "createColorSet" => {}
        _ => *steps += 1,
    }
    // The ways in, by the names they have in the steps there are.
    let mut ways: Vec<(&str, usize)> = Vec::new();
    for (attr, from, _) in f.inputs(n) {
        let head = attr.split(['[', '.']).next().unwrap_or_default();
        if matches!(
            head,
            "i" | "ip" | "ig" | "im" | "inputPolymesh" | "inputGeometry"
        ) {
            ways.push((attr, *from));
        }
    }
    ways.sort_unstable();
    let mut all = ways.iter().filter_map(|w| made(f, w.1, steps, deep + 1));
    let mut net = all.next()?;
    if node.kind == "polyUnite" || node.kind == "polyCombine" {
        for more in all {
            net.join(more);
        }
    }
    if node.kind == "transformGeometry"
        && let Some(m) = node.matrix("txf", 0)
    {
        let m = moves::affine(&m);
        net.points.iter_mut().for_each(|p| *p = m.point(*p));
        net.normals.clear();
    }
    Some(net)
}

impl Net {
    fn join(&mut self, o: Net) {
        let n = self.points.len() as u32;
        let whole = |a: usize, corners: usize| a == corners;
        let (mine, more) = (self.corners.len(), o.corners.len());
        let both = |a: usize, b: usize| whole(a, mine) && whole(b, more);
        match both(self.uvs.len(), o.uvs.len()) {
            true => self.uvs.extend(o.uvs),
            false => self.uvs.clear(),
        }
        match both(self.colors.len(), o.colors.len()) {
            true => self.colors.extend(o.colors),
            false => self.colors.clear(),
        }
        match both(self.normals.len(), o.normals.len()) {
            true => self.normals.extend(o.normals),
            false => self.normals.clear(),
        }
        match both(self.keys.len(), o.keys.len()) {
            true => self.keys.extend(o.keys.iter().map(|k| k + mine as u32)),
            false => self.keys.clear(),
        }
        self.points.extend(o.points);
        self.counts.extend(o.counts);
        self.corners.extend(o.corners.iter().map(|c| c + n));
        self.holes += o.holes;
    }
}

/// The polygons as the file has them.
fn saved(node: &parse::Node) -> Option<Net> {
    let mut points = node.list::<3>("vt", 0.0);
    for (p, by) in points.iter_mut().zip(node.list::<3>("pt", 0.0)) {
        (0..3).for_each(|k| p[k] += by[k]);
    }
    let edges = node.list::<3>("ed", 0.0);
    // The set of texture coordinates in use, by its name.
    let set = |list: &str, name: &str, now: &str| {
        let now = node.word(now);
        let own = (0..64).find(|i| node.word(&format!("{list}[{i}].{name}")) == now);
        own.filter(|_| now.is_some()).unwrap_or(0)
    };
    let map = set("uvst", "uvsn", "cuvs");
    let uvs = node.list::<2>(&format!("uvst[{map}].uvsp"), 0.0);
    let paint = set("clst", "clsn", "ccls");
    let colors = match node.yes("dcol") {
        Some(true) => node.list::<4>(&format!("clst[{paint}].clsp"), 1.0),
        _ => Vec::new(),
    };
    let mut net = Net::default();
    let mut signs: Vec<(u32, bool)> = Vec::new();
    let (mut uv, mut color): (Vec<i64>, Vec<i64>) = (Vec::new(), Vec::new());
    let mut runs: Vec<_> = node.runs("fc").to_vec();
    runs.sort_by_key(|r| r.0);
    for (_, text) in runs {
        let mut w = text
            .split(u8::is_ascii_whitespace)
            .filter(|w| !w.is_empty());
        let mut from = net.corners.len();
        while let Some(what) = w.next() {
            let mut n = || -> Option<i64> { std::str::from_utf8(w.next()?).ok()?.parse().ok() };
            match what {
                b"f" => {
                    from = net.corners.len();
                    let count = usize::try_from(n()?).ok()?;
                    for _ in 0..count {
                        let e = n()?;
                        // `-1` is the first edge the other way round.
                        let (i, back) = if e < 0 { (-e - 1, true) } else { (e, false) };
                        let i = usize::try_from(i).ok()?;
                        let e = edges.get(i)?;
                        net.corners.push(if back { e[1] } else { e[0] } as u32);
                        signs.push((i as u32, back));
                    }
                    net.counts.push(count as u32);
                    uv.resize(net.corners.len(), -1);
                    color.resize(net.corners.len(), -1);
                }
                b"h" => {
                    for _ in 0..n()? {
                        n()?;
                    }
                    net.holes += 1;
                }
                b"mu" | b"mc" => {
                    let (set, count) = (n()?, n()?);
                    let (list, now) = match what {
                        b"mu" => (&mut uv, map),
                        _ => (&mut color, paint),
                    };
                    for k in 0..count {
                        let v = n()?;
                        if set == now as i64
                            && let Some(slot) = list.get_mut(from + usize::try_from(k).ok()?)
                        {
                            *slot = v;
                        }
                    }
                }
                b"fc" | b"mf" | b"mh" => {
                    for _ in 0..n()? {
                        n()?;
                    }
                }
                // Numbers of something else.
                _ => {}
            }
        }
    }
    if net.counts.is_empty() || net.corners.iter().any(|c| *c as usize >= points.len()) {
        return None;
    }
    let at = |i: &i64| usize::try_from(*i).ok();
    if uv.iter().any(|i| *i >= 0) {
        let one = |i| {
            at(i)
                .and_then(|i| uvs.get(i))
                .map_or([0.0; 2], |p| [p[0], 1.0 - p[1]])
        };
        net.uvs = uv.iter().map(one).collect();
    }
    if !colors.is_empty() && color.iter().any(|i| *i >= 0) {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let one = |i| {
            at(i)
                .and_then(|i| colors.get(i))
                .map_or([255; 4], |c| c.map(byte))
        };
        net.colors = color.iter().map(one).collect();
    }
    let normals = node.list::<3>("n", 0.0);
    // 1e20 stands for "work it out".
    if normals.len() == net.corners.len() && normals.iter().all(|n| n[0].abs() < 1e10) {
        net.normals = normals;
    } else {
        net.keys = keys(&net, &signs, |e| edges[e as usize][2] != 0.0);
    }
    net.points = points;
    Some(net)
}

/// Which corners share a normal: those at one point with soft edges between them. `signs`:
/// the edge that starts at each corner, and whether it runs backwards.
fn keys(net: &Net, signs: &[(u32, bool)], soft: impl Fn(u32) -> bool) -> Vec<u32> {
    let mut up: Vec<u32> = (0..net.corners.len() as u32).collect();
    fn top(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    // Each edge's first face: the corners at the start and the end of the edge.
    let mut first: HashMap<u32, (u32, u32)> = HashMap::new();
    let mut at = 0;
    for &n in &net.counts {
        for k in 0..n {
            let (a, b) = (at + k, at + (k + 1) % n);
            let (e, back) = signs[a as usize];
            if !soft(e) {
                continue;
            }
            let ends = if back { (b, a) } else { (a, b) };
            if let Some(o) = first.insert(e, ends) {
                for (x, y) in [(o.0, ends.0), (o.1, ends.1)] {
                    let (x, y) = (top(&mut up, x), top(&mut up, y));
                    up[x.max(y) as usize] = x.min(y);
                }
            }
        }
        at += n;
    }
    (0..up.len() as u32).map(|i| top(&mut up, i)).collect()
}

/// A NURBS surface as the file has it; false when it has none.
fn sheet(
    f: &File,
    n: usize,
    places: &[(Affine, usize, usize)],
    looks: &mut Looks,
    b: &mut Builder,
    left: &mut Left,
) -> Result<bool> {
    let node = &f.nodes[n];
    let Some((sheet, trimmed)) = surface(node) else {
        return Ok(false);
    };
    left.trims += usize::from(trimmed);
    let face = untrimmed(Surface::Sheet(sheet), [None, None], false);
    let made: Option<Vec<_>> = crate::curved::patches(&[face]).into_iter().collect();
    let Some(made) = made else { return Ok(false) };
    for (world, _, instance) in places {
        let all = looks.faces(f, n, *instance, 0, b).all;
        b.material(all);
        for p in &made {
            crate::curved::add(b, p, world)?;
        }
    }
    Ok(true)
}

fn surface(node: &parse::Node) -> Option<(Sheet, bool)> {
    let mut w = node.words("cc").peekable();
    let count = |w: &mut dyn Iterator<Item = &str>| w.next()?.parse::<usize>().ok();
    let degree = [count(&mut w)?, count(&mut w)?];
    // Open, closed or periodic: the points are all there either way.
    count(&mut w)?;
    count(&mut w)?;
    let rational = matches!(w.next()?, "yes" | "on" | "true" | "1");
    let mut knots = [Vec::new(), Vec::new()];
    for k in &mut knots {
        for _ in 0..count(&mut w)? {
            k.push(w.next()?.parse::<f64>().ok()?);
        }
    }
    let mut trimmed = false;
    if w.peek().is_some_and(|s| s.contains("TRIM")) {
        trimmed = w.next() == Some("TRIM");
    }
    let n = [0, 1].map(|a| (knots[a].len() + 1).saturating_sub(degree[a]));
    let all = count(&mut w)?;
    if degree.contains(&0) || n[0].checked_mul(n[1])? != all || all == 0 || all > 10_000_000 {
        return None;
    }
    let (mut points, mut weights) = (Vec::new(), Vec::new());
    for _ in 0..all {
        let mut one = || w.next()?.parse::<f64>().ok();
        points.push([one()?, one()?, one()?]);
        weights.push(if rational { one()? } else { 1.0 });
    }
    let k = [
        full(degree[0], &knots[0], n[0])?,
        full(degree[1], &knots[1], n[1])?,
    ];
    Some((Sheet::new(degree, k, n, &points, Some(&weights))?, trimmed))
}
