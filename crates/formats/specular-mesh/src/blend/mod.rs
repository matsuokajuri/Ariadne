//! Blender's own files (`.blend`), of any version: the objects of the scene that show, with
//! their places, meshes, curves, text, copies of collections, the modifiers that shape a
//! model most, armatures as they stand, and materials as one colour and one picture each.
//! What Blender would have to compute (other modifiers, hair, node-made geometry) is counted.

mod change;
mod curves;
mod file;
mod look;
mod scene;
mod shape;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::rc::Rc;

use change::Rest;
use file::{File, View};
use look::{Look, Looks};
use scene::Scene;
use shape::Shape;

use crate::builder::{Affine, Builder};
use crate::poly::{Attr, Creases, Poly, emit, emit_smooth};
use crate::{Limits, Mesh, Resolver, Result, Unit, Up};

/// Copies of collections in copies of collections.
const DEEP: usize = 12;

type Made = Rc<(Shape, Rest)>;

/// What there is but is not shown.
#[derive(Default)]
struct Left {
    steps: usize,
    kinds: usize,
    linked: usize,
    hair: usize,
    copies: usize,
    lines: usize,
    rough: usize,
}

struct Out<'f, 'a, 'r> {
    scene: Scene<'f, 'a>,
    b: Builder,
    looks: Looks<'r>,
    shapes: HashMap<usize, Option<Made>>,
    left: Left,
    /// How many objects were drawn, copies counted.
    drawn: usize,
}

/// Reads an uncompressed file.
pub fn read(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let f = File::open(d)?;
    let scene = Scene::new(&f);
    let all = scene.shown();
    let mut out = Out {
        scene,
        b: Builder::new(limits),
        looks: Looks::new(resolver),
        shapes: HashMap::new(),
        left: Left::default(),
        drawn: 0,
    };
    for ob in &all {
        out.object(ob, &Affine::IDENTITY, 0)?;
    }
    let Out {
        scene,
        mut b,
        looks,
        left,
        drawn,
        ..
    } = out;
    b.up = Up::Z;
    b.unit = Unit::Metre;
    let mut tell = |n: usize, what: &str| {
        if n > 0 {
            b.note(format!("{n} {what}"));
        }
    };
    tell(left.steps, "modifiers not applied");
    tell(scene.held.get(), "constraints not applied");
    tell(left.kinds, "objects of other kinds not shown");
    tell(left.linked, "objects from other Blender files not shown");
    tell(left.hair, "particle systems not shown");
    tell(left.copies, "objects repeated over another not shown");
    tell(left.lines, "objects displayed as outlines left out");
    tell(left.rough, "curves drawn simplified");
    tell(looks.made_up, "procedural materials drawn in one colour");
    b.note(format!("{drawn} objects"));
    let (major, minor) = (f.version / 100, f.version % 100);
    b.generator = Some(format!("Blender {major}.{minor}"));
    let mut mesh = b.finish()?;
    mesh.format = None;
    Ok(mesh)
}

impl<'f, 'a> Out<'f, 'a, '_> {
    /// Adds an object, seen through `by` when it is a copy.
    fn object(&mut self, ob: &View<'f, 'a>, by: &Affine, deep: usize) -> Result<()> {
        if ob.code() != "OB" || !ob.has("type") {
            self.left.linked += 1;
            return Ok(());
        }
        let world = by.then_after(&self.scene.world(ob));
        let copies = ob.int("transflag");
        if copies & (1 << 8) != 0
            && let Some(c) = ob.to("dup_group|instance_collection")
        {
            if !c.has("gobject") {
                self.left.linked += 1;
            } else if deep < DEEP {
                let from = c.three("dupli_ofs|instance_offset").unwrap_or_default();
                let mut back = Affine::IDENTITY;
                (0..3).for_each(|k| back.0[k][3] = -from[k]);
                let by = world.then_after(&back);
                for o in self.scene.inside(&c) {
                    self.object(&o, &by, deep + 1)?;
                }
            }
        }
        let parent = ob.to("parent");
        if parent.is_some_and(|p| p.int("transflag") & (1 << 4 | 1 << 9) != 0) {
            // Shown only at the points or faces of another.
            self.left.copies += 1;
            return Ok(());
        }
        self.left.hair += ob.list("particlesystem").len();
        match ob.int("type") {
            1..=4 => {}
            // Nothing to see: lights, cameras, bones, grids and the like.
            0 | 10..=13 | 22 | 25 => return Ok(()),
            _ => {
                self.left.kinds += 1;
                return Ok(());
            }
        }
        if matches!(ob.int("dt"), 1 | 2) {
            self.left.lines += 1;
            return Ok(());
        }
        let made = match self.shapes.get(&ob.at) {
            Some(s) => s.clone(),
            None => {
                let own = self.made(ob).map(Rc::new);
                self.shapes.insert(ob.at, own.clone());
                own
            }
        };
        match made {
            Some(s) => self.draw(ob, &s, &world),
            None => Ok(()),
        }
    }

    fn made(&mut self, ob: &View<'f, 'a>) -> Option<(Shape, Rest)> {
        let data = ob.to("data")?;
        let mut s = match ob.int("type") {
            1 if data.has("totvert|verts_num") => shape::Reader { m: data }.shape(),
            2..=4 if data.has("nurb|nurbs") => match curves::made(ob) {
                Some((s, all)) => {
                    self.left.rough += usize::from(!all);
                    s
                }
                None => {
                    self.left.kinds += 1;
                    return None;
                }
            },
            _ => {
                self.left.linked += 1;
                return None;
            }
        };
        let rest = change::all(&self.scene, ob, &mut s);
        self.left.steps += rest.left;
        Some((s, rest))
    }

    /// The materials of an object: its own or those of what it shows, slot by slot.
    fn slots(&mut self, ob: &View<'f, 'a>) -> Vec<Look> {
        let theirs = ob.to("data").map(|d| d.many("mat")).unwrap_or_default();
        let (own, which) = (ob.many("mat"), ob.raw("matbits").unwrap_or_default());
        let n = theirs.len().max(own.len());
        (0..n)
            .map(|i| {
                let at = |l: &[Option<View<'f, 'a>>]| l.get(i).copied().flatten();
                let m = match which.get(i) {
                    Some(1) => at(&own),
                    _ => at(&theirs),
                };
                let m = m.filter(|m| m.has("r"));
                m.map_or(Look::default(), |m| self.looks.of(&m, &mut self.b))
            })
            .collect()
    }

    fn draw(&mut self, ob: &View<'f, 'a>, (s, rest): &(Shape, Rest), world: &Affine) -> Result<()> {
        if s.counts.is_empty() {
            return Ok(());
        }
        self.drawn += 1;
        let looks = self.slots(ob);
        let look = |slot: u16| {
            let last = looks.len().saturating_sub(1);
            looks
                .get(usize::from(slot).min(last))
                .copied()
                .unwrap_or_default()
        };
        let mats: Vec<Option<u32>> = s.slots.iter().map(|s| look(*s).index).collect();
        // Pictures repeated, moved or turned by their material.
        let mut uvs = s.uvs.clone();
        let mut colours = s.colours.clone();
        let painted = looks.iter().any(|l| l.tint) || looks.is_empty();
        for (face, r) in s.runs().enumerate() {
            let l = look(s.slots[face]);
            for uv in uvs.get_mut(r.clone()).into_iter().flatten() {
                let Some(t) = l.turn else { break };
                let (u, v) = (f64::from(uv[0]), 1.0 - f64::from(uv[1]));
                let own = t.map(|r| r[0] * u + r[1] * v + r[2]);
                *uv = [own[0] as f32, 1.0 - own[1] as f32];
            }
            if painted && !looks.is_empty() && !l.tint {
                for c in colours.get_mut(r).into_iter().flatten() {
                    *c = [255; 4];
                }
            }
        }
        // Alpha that was painted is not meant to be seen through.
        colours.iter_mut().for_each(|c| c[3] = 255);
        let keys = s.keys();
        let mut p = Poly::new(&s.at, &s.counts, &s.corners);
        if uvs.len() == s.corners.len() {
            p.uvs = Attr::Corner(&uvs);
        }
        if painted && colours.len() == s.corners.len() {
            p.colors = Attr::Corner(&colours);
        }
        p.face_materials = Some(&mats);
        p.smooth_keys = keys.as_deref();
        if !rest.smooth {
            return emit(&mut self.b, &p, world);
        }
        let mut creases = Creases {
            round: !rest.square,
            ..Creases::default()
        };
        for e in s.edges.iter().filter(|e| e.crease > 0.0) {
            creases.runs.extend(e.ends);
            creases.lengths.push(2);
            let c = f64::from(e.crease);
            creases.sharpness.push(c * c * 10.0);
        }
        p.smooth_keys = None;
        emit_smooth(&mut self.b, &p, &creases, world)
    }
}
