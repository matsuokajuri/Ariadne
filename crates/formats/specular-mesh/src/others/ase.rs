//! 3ds Max's ASCII scene export (`.ase`): meshes with smoothing groups, texture coordinates,
//! vertex colours and materials of several parts, the lines of shapes, and what moves (keys
//! and samples of positions, turns and sizes). The normals such files hold are wrong as often
//! as not: they are worked out from the smoothing groups.

use std::collections::HashMap;

use super::{dyed, num, nums, rows};
use crate::bones::Place;
use crate::builder::{Affine, Builder};
use crate::motion::{Clip, Hold, How, Keys, Local, Motion, Part, Track};
use crate::poly::{Attr, Poly, emit, keys_by_group};
use crate::soup::Skins;
use crate::{Limits, Mesh, PARTLY, Resolver, Result, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    let d = d.strip_prefix(b"\xef\xbb\xbf").unwrap_or(d);
    if let Some(d) = d.strip_prefix(b"\xff\xfe") {
        let own = d.iter().step_by(2).take(16).copied();
        return own.eq(*b"*3DSMAX_ASCIIEXP");
    }
    d.trim_ascii_start().starts_with(b"*3DSMAX_ASCIIEXP")
}

/// A line `*KEY words` with what stands in its braces.
#[derive(Default)]
struct Item<'a> {
    key: &'a str,
    words: Vec<&'a str>,
    kids: Vec<Item<'a>>,
}

impl<'a> Item<'a> {
    fn all(&self, key: &'a str) -> impl Iterator<Item = &Item<'a>> {
        self.kids.iter().filter(move |k| k.key == key)
    }

    /// Its first word: a number, or what it is.
    fn first(&self) -> &'a str {
        self.words.first().copied().unwrap_or("")
    }

    fn kid(&self, key: &str) -> Option<&Item<'a>> {
        self.kids.iter().find(|k| k.key == key)
    }

    fn word(&self, key: &str) -> Option<&'a str> {
        self.kid(key)?.words.first().copied()
    }

    fn numbers<const N: usize>(&self, key: &str) -> Option<[f64; N]> {
        Some(nums(&self.kid(key)?.words))
    }

    fn find(&self, key: &str) -> Option<&Item<'a>> {
        let own = |k: &'_ Item<'a>| k.key == key;
        (self.kids.iter().find(|k| own(k))).or_else(|| self.kids.iter().find_map(|k| k.find(key)))
    }
}

/// The items of a file, and whether it stops within one.
fn parse(text: &str) -> Result<(Item<'_>, bool)> {
    let mut open = vec![Item::default()];
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '\0');
        let Some(top) = open.last_mut() else {
            return bad("ASE: braces do not match");
        };
        let end = |c: char| c.is_whitespace() || c == '{' || c == '}';
        match rest.bytes().next() {
            None => break,
            Some(b'{') => {
                rest = &rest[1..];
                let own = top.kids.pop().unwrap_or_default();
                if open.len() > 64 {
                    return bad("ASE: too deep");
                }
                open.push(own);
            }
            Some(b'}') => {
                rest = &rest[1..];
                if open.len() > 1
                    && let Some(own) = open.pop()
                    && let Some(up) = open.last_mut()
                {
                    up.kids.push(own);
                }
            }
            Some(b'*') => {
                let n = rest.find(end).unwrap_or(rest.len());
                top.kids.push(Item {
                    key: &rest[1..n],
                    ..Item::default()
                });
                rest = &rest[n..];
            }
            Some(first) => {
                let word = match first {
                    b'"' => {
                        let n = rest[1..].find(['"', '\n']).map_or(rest.len(), |n| n + 1);
                        let own = &rest[1..n];
                        rest = &rest[(n + 1).min(rest.len())..];
                        own
                    }
                    _ => {
                        let n = rest.find(end).unwrap_or(rest.len());
                        let (own, after) = rest.split_at(n);
                        rest = after;
                        own
                    }
                };
                match top.kids.last_mut() {
                    Some(k) => k.words.push(word),
                    None => top.words.push(word),
                }
            }
        }
    }
    let short = open.len() > 1;
    while open.len() > 1 {
        if let Some(own) = open.pop()
            && let Some(up) = open.last_mut()
        {
            up.kids.push(own);
        }
    }
    Ok((open.pop().unwrap_or_default(), short))
}

/// How texture coordinates are moved for a texture: offset, tiling, and an angle.
type Tiles = ([f64; 2], [f64; 2], f64);

/// A material as the builder has it, with what its texture does.
type Look = (u32, Option<Tiles>);

fn look(m: &Item<'_>, b: &mut Builder, skins: &mut Skins<'_>) -> Look {
    let colour = m.numbers::<3>("MATERIAL_DIFFUSE").unwrap_or([0.6; 3]);
    let clear = m.word("MATERIAL_TRANSPARENCY").map_or(0.0, num);
    let map = m.kid("MAP_DIFFUSE");
    let bitmap = map.and_then(|m| m.find("BITMAP"));
    let file = bitmap.and_then(|b| b.words.first().copied());
    let file = file.filter(|f| *f != "None").unwrap_or_default();
    let own = (colour.map(|c| c as f32), 1.0 - clear as f32);
    let id = dyed(
        b,
        skins,
        m.word("MATERIAL_NAME").unwrap_or_default(),
        own,
        file,
    );
    let own = map.map(|m| {
        let of = |k: &str, none: f64| m.word(k).map_or(none, num);
        (
            [of("UVW_U_OFFSET", 0.0), of("UVW_V_OFFSET", 0.0)],
            [of("UVW_U_TILING", 1.0), of("UVW_V_TILING", 1.0)],
            of("UVW_ANGLE", 0.0),
        )
    });
    let plain = ([0.0; 2], [1.0; 2], 0.0);
    (id, own.filter(|t| *t != plain))
}

fn tiled(uv: [f32; 2], how: Option<&Tiles>) -> [f32; 2] {
    let Some((by, times, angle)) = how else {
        return [uv[0], 1.0 - uv[1]];
    };
    let [u, v] = [0, 1].map(|k| (f64::from(uv[k]) - by[k] - 0.5) * times[k]);
    let (s, c) = angle.sin_cos();
    let [u, v] = [u * c - v * s + 0.5, u * s + v * c + 0.5];
    [u as f32, 1.0 - v as f32]
}

/// The triangles of a mesh by their number: three corners each.
fn corners(list: Option<&Item<'_>>, key: &str, n: usize) -> Vec<Option<[u32; 3]>> {
    let mut out = vec![None; n];
    for k in list.iter().flat_map(|l| l.kids.iter()) {
        if k.key != key {
            continue;
        }
        let at = k.words.first().map_or(0.0, |w| num(w)) as usize;
        if let Some(o) = out.get_mut(at) {
            *o = Some(nums::<3, _>(k.words.get(1..).unwrap_or_default()).map(|v| v as u32));
        }
    }
    out
}

/// A list of numbered points.
fn points(list: Option<&Item<'_>>, key: &str, most: usize) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for k in list.iter().flat_map(|l| l.kids.iter()) {
        if k.key != key || k.words.len() < 3 {
            continue;
        }
        let at = num(k.first()) as usize;
        if at >= most.min(2 * out.len() + 1000) {
            continue;
        }
        if out.len() <= at {
            out.resize(at + 1, [0.0; 3]);
        }
        out[at] = nums::<3, _>(k.words.get(1..).unwrap_or_default()).map(|v| v as f32);
    }
    out
}

struct Face {
    at: [u32; 3],
    group: u32,
    part: usize,
}

fn faces(list: Option<&Item<'_>>) -> Vec<Face> {
    let mut out: Vec<Face> = Vec::new();
    for k in list.iter().flat_map(|l| l.kids.iter()) {
        match k.key {
            "MESH_FACE" => {
                // `0: A: 1 B: 2 C: 3 AB: 1 …`, where a number may touch its colon.
                let mut at = [0; 3];
                let mut own = None;
                for w in &k.words[1.min(k.words.len())..] {
                    let (name, value) = w.split_once(':').unwrap_or(("", w));
                    match name {
                        "A" => own = Some(0),
                        "B" => own = Some(1),
                        "C" => own = Some(2),
                        "" => {}
                        _ => own = None,
                    }
                    if !value.is_empty()
                        && let Some(i) = own.take()
                    {
                        at[i] = num(value) as u32;
                    }
                }
                out.push(Face {
                    at,
                    group: 0,
                    part: 0,
                });
            }
            "MESH_SMOOTHING" => {
                let all = k.words.iter().flat_map(|w| w.split(','));
                let bits = all
                    .filter_map(|w| w.trim().parse::<u32>().ok())
                    .filter(|g| (1..=32).contains(g))
                    .fold(0, |m, g| m | 1 << (g - 1));
                if let Some(f) = out.last_mut() {
                    f.group = bits;
                }
            }
            "MESH_MTLID" => {
                if let Some(f) = out.last_mut() {
                    f.part = k.words.first().map_or(0.0, |w| num(w)) as usize;
                }
            }
            _ => {}
        }
    }
    out
}

fn matrix(n: &Item<'_>) -> Affine {
    let Some(t) = n.kid("NODE_TM") else {
        return Affine::IDENTITY;
    };
    let mut m = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];
    for (r, k) in ["TM_ROW0", "TM_ROW1", "TM_ROW2", "TM_ROW3"]
        .iter()
        .enumerate()
    {
        if let Some(v) = t.numbers(k) {
            m[r] = v;
        }
    }
    let a = rows(&m);
    match a.inverse() {
        Some(_) => a,
        None => Affine::IDENTITY,
    }
}

/// A turn about an axis; 3ds Max turns with the clock.
fn turn(v: [f64; 4]) -> [f64; 4] {
    let [x, y, z, angle] = v;
    let l = (x * x + y * y + z * z).sqrt();
    if l <= 0.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let (s, c) = (-angle / 2.0).sin_cos();
    [x / l * s, y / l * s, z / l * s, c]
}

/// The turn `b` and then `a`.
fn after(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// What a node's animation says of one part of it. Samples are only written where something
/// changes from the one before.
fn keys(a: &Item<'_>, part: Part, per: f64, start: f64) -> Option<Keys> {
    let word = match part {
        Part::Move => "_POS_",
        Part::Turn => "_ROT_",
        Part::Size => "_SCALE_",
    };
    let own = |k: &&Item<'_>| k.key.starts_with("CONTROL_") && k.key.contains(word);
    let list = (a.kids.iter()).find(|k| own(k) && !k.kids.is_empty())?;
    let rows: Vec<(f64, &Item<'_>)> = (list.kids.iter())
        .filter(|k| own(k) && k.words.len() > 3)
        .map(|k| (num(k.first()), k))
        .collect();
    let sampled = rows.first()?.1.key.ends_with("_SAMPLE");
    // Turns are given one from the other, but by the keys of the plainer controllers.
    let on = sampled || rows.first()?.1.key.contains("_TCB_");
    let step = (rows.windows(2)).fold(f64::INFINITY, |m, w| m.min(w[1].0 - w[0].0));
    let mut out = Keys {
        times: Vec::new(),
        values: Vec::new(),
        width: if part == Part::Turn { 4 } else { 3 },
        how: How::Line,
    };
    let mut last: Option<(f64, [f64; 4])> = None;
    let mut add = |time: f64, v: [f64; 4], width: usize| {
        let time = (time / per) as f32;
        if out.times.last().is_none_or(|t| *t < time) {
            out.times.push(time);
            out.values.extend(v[..width].iter().map(|v| *v as f32));
        }
    };
    let width = if part == Part::Turn { 4 } else { 3 };
    for (time, k) in rows {
        let v: [f64; 4] = nums(k.words.get(1..).unwrap_or_default());
        let v = match part {
            Part::Turn => {
                let own = turn(v);
                match &last {
                    Some((_, before)) if on => after(own, *before),
                    None if sampled && time > start => {
                        last = Some((start, [0.0, 0.0, 0.0, 1.0]));
                        add(start, [0.0, 0.0, 0.0, 1.0], width);
                        own
                    }
                    _ => own,
                }
            }
            _ => v,
        };
        if let Some((t, before)) = last
            && sampled
            && step > 0.0
            && time - t > 1.5 * step
        {
            add(time - step, before, width);
        }
        add(time, v, width);
        last = Some((time, v));
    }
    Some(out)
}

/// Objects wherever they stand: in groups too.
fn gather<'a, 'b>(top: &'b Item<'a>, out: &mut Vec<&'b Item<'a>>) {
    for k in &top.kids {
        match k.key {
            "GEOMOBJECT" | "SHAPEOBJECT" | "HELPEROBJECT" | "CAMERAOBJECT" | "LIGHTOBJECT" => {
                out.push(k);
            }
            "GROUP" => gather(k, out),
            _ => {}
        }
    }
}

/// The nodes in an order that has what each hangs on before it, with the place of that one.
fn order(nodes: &[&Item<'_>]) -> Vec<(usize, Option<u32>)> {
    let named: HashMap<&str, usize> = (nodes.iter().enumerate().rev())
        .filter_map(|(i, n)| Some((n.word("NODE_NAME")?, i)))
        .collect();
    let up = |i: usize| {
        let own = nodes[i].word("NODE_PARENT").and_then(|n| named.get(n));
        own.copied().filter(|p| *p != i)
    };
    let mut place: Vec<Option<u32>> = vec![None; nodes.len()];
    let mut out: Vec<(usize, Option<u32>)> = Vec::with_capacity(nodes.len());
    for i in 0..nodes.len() {
        let mut chain = Vec::new();
        let mut at = Some(i);
        while let Some(k) = at.filter(|k| place[*k].is_none() && !chain.contains(k)) {
            chain.push(k);
            at = up(k);
        }
        for k in chain.into_iter().rev() {
            place[k] = Some(out.len() as u32);
            out.push((k, up(k).and_then(|p| place[p])));
        }
    }
    out
}

pub(crate) fn read(bytes: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let text = crate::text::whole(bytes);
    let (top, short) = parse(&text)?;
    let mut b = Builder::new(limits);
    let scene = top.kid("SCENE");
    let of = |k: &str, none: f64| {
        let own = scene.and_then(|s| s.word(k)).map(num);
        own.filter(|v| *v > 0.0).unwrap_or(none)
    };
    let tick = of("SCENE_TICKSPERFRAME", 160.0);
    let per = of("SCENE_FRAMESPEED", 30.0) * tick;
    let start = of("SCENE_FIRSTFRAME", 0.0) * tick;

    let mut skins = Skins::new(resolver);
    let mut looks: HashMap<usize, Vec<Look>> = HashMap::new();
    for m in top
        .all("MATERIAL_LIST")
        .flat_map(|l| l.all("MATERIAL"))
        .take(100_000)
    {
        let n = m.words.first().map_or(0.0, |w| num(w)) as usize;
        let mut parts: Vec<Look> = (m.all("SUBMATERIAL"))
            .map(|s| look(s, &mut b, &mut skins))
            .collect();
        if parts.is_empty() {
            parts.push(look(m, &mut b, &mut skins));
        }
        looks.insert(n, parts);
    }

    let mut nodes = Vec::new();
    gather(&top, &mut nodes);
    let order = order(&nodes);
    let moves = |n: &Item<'_>| {
        n.all("TM_ANIMATION")
            .any(|a| a.kids.iter().any(|k| !k.kids.is_empty()))
    };
    let mut rig = nodes.iter().any(|n| moves(n)).then(Motion::default);
    let mut tracks = Vec::new();
    let mut whole: Vec<Affine> = Vec::with_capacity(order.len());
    for (joint, (i, up)) in order.iter().enumerate() {
        let n = nodes[*i];
        let at = matrix(n);
        whole.push(at);
        if let Some(rig) = &mut rig {
            let back = up.and_then(|p| whole[p as usize].inverse());
            let own = back.map_or(at, |b| b.then_after(&at));
            let moving = moves(n);
            // As parts only where something is put in their place: a skewed one has none.
            rig.joint(
                *up,
                match moving {
                    true => Place::of(&own).local(),
                    false => Local::Whole(own),
                },
            );
            for a in n.all("TM_ANIMATION") {
                for part in [Part::Move, Part::Turn, Part::Size] {
                    if let Some(keys) = keys(a, part, per, start) {
                        tracks.push(Track::Part {
                            joint: joint as u32,
                            part,
                            keys,
                        });
                    }
                }
            }
        }
        for s in n.all("SHAPE_LINE") {
            line(s, &mut b);
        }
        if n.key != "GEOMOBJECT" {
            continue;
        }
        if n.kid("MESH_ANIMATION").is_some() {
            b.note_once(PARTLY);
        }
        let look = n
            .word("MATERIAL_REF")
            .and_then(|w| looks.get(&(num(w) as usize)));
        for m in n.all("MESH") {
            let held = rig.is_some().then_some(joint as u32);
            mesh(m, n, look, (&at, held), &mut b)?;
        }
    }
    if let Some(mut rig) = rig {
        rig.clips.push(Clip::new("", tracks));
        b.animated = true;
        if let Some(held) = b.motion.take() {
            rig.pieces = held.pieces;
            b.motion = Some(rig);
        }
    }
    if short {
        b.note("the file is cut short");
    }
    b.finish()
}

fn line(s: &Item<'_>, b: &mut Builder) {
    let mut at: Vec<[f32; 3]> = Vec::new();
    for k in &s.kids {
        if k.key.starts_with("SHAPE_VERTEX_") && k.words.len() > 3 {
            at.push(nums::<3, _>(k.words.get(1..).unwrap_or_default()).map(|v| v as f32));
        }
    }
    if s.kid("SHAPE_CLOSED").is_some() {
        at.extend(at.first().copied());
    }
    if at.len() > 1 {
        b.strokes.line(at, Vec::new(), crate::strokes::PLAIN);
    }
}

fn mesh(
    m: &Item<'_>,
    n: &Item<'_>,
    look: Option<&Vec<Look>>,
    (at, joint): (&Affine, Option<u32>),
    b: &mut Builder,
) -> Result<()> {
    let most = b.limits.max_vertices;
    let back = at.inverse().unwrap_or(Affine::IDENTITY);
    let mut own = points(m.kid("MESH_VERTEX_LIST"), "MESH_VERTEX", most);
    for p in &mut own {
        *p = back.point(*p);
    }
    let faces = faces(m.kid("MESH_FACE_LIST"));
    let of = |f: &Face| look.and_then(|l| l.get(f.part % l.len().max(1)));
    let indices: Vec<u32> = faces.iter().flat_map(|f| f.at).collect();
    let counts = vec![3; faces.len()];
    let uvs: Option<Vec<[f32; 2]>> = {
        let at = points(m.kid("MESH_TVERTLIST"), "MESH_TVERT", most);
        let by = corners(m.kid("MESH_TFACELIST"), "MESH_TFACE", faces.len());
        (!at.is_empty() && by.iter().any(Option::is_some)).then(|| {
            let each = faces.iter().zip(&by).flat_map(|(f, by)| {
                let how = of(f).and_then(|l| l.1.as_ref());
                by.unwrap_or_default().map(|i| {
                    let p = at.get(i as usize).copied().unwrap_or_default();
                    tiled([p[0], p[1]], how)
                })
            });
            each.collect()
        })
    };
    let colors: Option<Vec<[u8; 4]>> = {
        let at = points(m.kid("MESH_CVERTLIST"), "MESH_VERTCOL", most);
        let by = corners(m.kid("MESH_CFACELIST"), "MESH_CFACE", faces.len());
        (!at.is_empty() && by.iter().any(Option::is_some)).then(|| {
            let each = by.iter().flat_map(|by| {
                by.map_or([[255; 4]; 3], |c| {
                    c.map(|i| {
                        let c = at.get(i as usize).copied().unwrap_or([1.0; 3]);
                        let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                        [r, g, b, 255]
                    })
                })
            });
            each.collect()
        })
    };
    let keys = keys_by_group(&indices, |f| faces[f].group);
    let materials: Vec<Option<u32>> = faces.iter().map(|f| of(f).map(|l| l.0)).collect();
    let mut p = Poly::new(&own, &counts, &indices);
    p.uvs = uvs.as_deref().map_or(Attr::None, Attr::Corner);
    p.colors = colors.as_deref().map_or(Attr::None, Attr::Corner);
    p.smooth_keys = Some(&keys);
    p.face_materials = Some(&materials);
    // What a mirrored object's faces look like is already the right way out.
    p.clockwise = at.det() < 0.0;
    if look.is_none() {
        let c = n.numbers::<3>("WIREFRAME_COLOR").unwrap_or([0.6; 3]);
        let c = c.map(|c| crate::builder::srgb_to_linear(c as f32));
        p.material = Some(b.add_material(crate::Material {
            name: n.word("NODE_NAME").unwrap_or_default().to_owned(),
            base_color: [c[0], c[1], c[2], 1.0],
            ..Default::default()
        }));
        p.face_materials = None;
    }
    let Some(joint) = joint else {
        return emit(b, &p, at);
    };
    let first = b.vertex_count();
    b.own = Some(Default::default());
    emit(b, &p, at)?;
    let none = (&[][..], Vec::new());
    b.hold(first, &own, joint, none, |_| Hold::Joint(joint));
    Ok(())
}
