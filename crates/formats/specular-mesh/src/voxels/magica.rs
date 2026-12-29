//! MagicaVoxel (`.vox`): each model's voxels, coloured from the file's palette (or
//! MagicaVoxel's own) and its materials' glass and light, placed by the scene: its models may
//! be turned, mirrored, used more than once and hidden, by themselves or with their layer.

use std::collections::{HashMap, HashSet};

use super::{Cells, Look, Paint};
use crate::builder::Builder;
use crate::soup::Bin;
use crate::{Limits, Mesh, Result, Up, bad};

pub(crate) fn is_vox(d: &[u8]) -> bool {
    d.starts_with(b"VOX ") && d.get(8..12) == Some(b"MAIN")
}

/// One voxel model: its size and voxels (x, y, z, colour index).
struct Model {
    size: [i32; 3],
    voxels: Vec<[u8; 4]>,
}

/// A part of the scene.
enum Node {
    /// Moves and turns another.
    Put {
        of: i32,
        layer: i32,
        hidden: bool,
        place: Place,
    },
    Group {
        of: Vec<i32>,
        hidden: bool,
    },
    /// Models with the frame each is shown from.
    Shape(Vec<(i32, i32)>),
}

/// Turned by quarter turns, then moved.
#[derive(Clone, Copy)]
struct Place {
    turn: [[i32; 3]; 3],
    by: [i32; 3],
}

const NOWHERE: Place = Place {
    turn: [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
    by: [0; 3],
};

impl Place {
    /// The turn is written into the bits of one number: the column of the one in the first
    /// two rows, then the sign of each row.
    fn read(dict: &[(String, String)]) -> Place {
        let mut p = NOWHERE;
        if let Some(r) = of(dict, "_r").and_then(|v| v.trim().parse::<u8>().ok()) {
            let (a, b) = (usize::from(r & 3), usize::from(r >> 2 & 3));
            if a < 3 && b < 3 && a != b {
                let sign = |bit: u8| if r >> bit & 1 == 1 { -1 } else { 1 };
                p.turn = [[0; 3]; 3];
                p.turn[0][a] = sign(4);
                p.turn[1][b] = sign(5);
                p.turn[2][3 - a - b] = sign(6);
            }
        }
        if let Some(t) = of(dict, "_t") {
            let n: Vec<i32> = t
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [x, y, z] = n[..] {
                p.by = [x, y, z];
            }
        }
        p
    }

    fn at(&self, v: [i32; 3]) -> [i32; 3] {
        [0, 1, 2].map(|r| {
            let sum = (0..3).map(|c| self.turn[r][c].wrapping_mul(v[c]));
            sum.fold(self.by[r], i32::wrapping_add)
        })
    }

    /// `inner` first, then this.
    fn over(&self, inner: &Place) -> Place {
        Place {
            turn: [0, 1, 2].map(|r| {
                [0, 1, 2].map(|c| (0..3).map(|k| self.turn[r][k] * inner.turn[k][c]).sum())
            }),
            by: self.at(inner.by),
        }
    }
}

fn of<'a>(dict: &'a [(String, String)], key: &str) -> Option<&'a str> {
    dict.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn hidden(dict: &[(String, String)]) -> bool {
    of(dict, "_hidden") == Some("1")
}

/// A list of names and values, and where it ends.
fn dict(d: Bin<'_>, mut at: usize) -> (Vec<(String, String)>, usize) {
    let n = d.i32(at).clamp(0, 256);
    at += 4;
    let mut word = || {
        let long = d.i32(at).clamp(0, 4096) as usize;
        let v = String::from_utf8_lossy(d.raw(at + 4, long)).into_owned();
        at += 4 + long;
        v
    };
    let out = (0..n).map(|_| (word(), word())).collect();
    (out, at)
}

#[derive(Default)]
struct Scene {
    models: Vec<Model>,
    palette: Option<Vec<[u8; 4]>>,
    nodes: HashMap<i32, Node>,
    /// Layers that are switched off.
    off: HashSet<i32>,
    /// What can be seen through: by colour index.
    clear: HashMap<u8, f32>,
    glows: HashSet<u8>,
}

impl Scene {
    fn chunk(&mut self, r: Bin<'_>, id: &[u8], body: usize, size: &mut [i32; 3]) {
        let node = r.i32(body);
        match id {
            b"SIZE" => *size = [0, 4, 8].map(|k| r.i32(body + k).clamp(0, 256)),
            b"XYZI" => {
                let n = r.len(body).min(r.0.len() / 4);
                let v = r.bytes(body + 4, 4 * n).chunks_exact(4);
                self.models.push(Model {
                    size: *size,
                    voxels: v.map(|c| [c[0], c[1], c[2], c[3]]).collect(),
                });
            }
            b"RGBA" => {
                let p = r.bytes(body, 1024).chunks_exact(4);
                self.palette = Some(p.map(|c| [c[0], c[1], c[2], c[3]]).collect());
            }
            b"nTRN" => {
                let (own, at) = dict(r, body + 4);
                // The one it moves, a number without use, the layer, and the frames.
                let place = match r.i32(at + 12) {
                    n if n > 0 => Place::read(&dict(r, at + 16).0),
                    _ => NOWHERE,
                };
                let put = Node::Put {
                    of: r.i32(at),
                    layer: r.i32(at + 8),
                    hidden: hidden(&own),
                    place,
                };
                self.nodes.insert(node, put);
            }
            b"nGRP" => {
                let (own, at) = dict(r, body + 4);
                let n = r.len(at).min(1 << 16);
                let of = (1..=n).map(|i| r.i32(at + 4 * i)).collect();
                let hidden = hidden(&own);
                self.nodes.insert(node, Node::Group { of, hidden });
            }
            b"nSHP" => {
                let (_, at) = dict(r, body + 4);
                let mut next = at + 4;
                let mut all = Vec::new();
                for _ in 0..r.len(at).min(1 << 12) {
                    let model = r.i32(next);
                    let own;
                    (own, next) = dict(r, next + 4);
                    let frame = of(&own, "_f").and_then(|f| f.parse().ok());
                    all.push((model, frame.unwrap_or(0)));
                }
                self.nodes.insert(node, Node::Shape(all));
            }
            b"LAYR" if hidden(&dict(r, body + 4).0) => {
                self.off.insert(node);
            }
            b"MATL" => self.material(node as u8, &dict(r, body + 4).0),
            _ => {}
        }
    }

    fn material(&mut self, index: u8, d: &[(String, String)]) {
        let num = |k: &str| of(d, k).and_then(|v| v.parse::<f32>().ok());
        match of(d, "_type") {
            Some("_glass" | "_blend" | "_media") => {
                let through = num("_trans").or(num("_alpha")).unwrap_or(0.0);
                self.clear.insert(index, through);
            }
            Some("_emit") if num("_emit").unwrap_or(0.0) > 0.0 => {
                self.glows.insert(index);
            }
            _ => {}
        }
    }

    fn look(&self, i: u8) -> Look {
        let color = match &self.palette {
            // The first is that of index 1.
            Some(p) => p.get(usize::from(i).wrapping_sub(1)).copied(),
            None => Some(crate::games::DEFAULT_PALETTE[usize::from(i)].to_le_bytes()),
        };
        let mut look = Look {
            color: color.unwrap_or([255; 4]),
            glows: self.glows.contains(&i),
        };
        look.color[3] = match self.clear.get(&i) {
            // Enough is left to see that something is there.
            Some(t) => 255 - (t.clamp(0.0, 1.0) * 175.0) as u8,
            None => 255,
        };
        look
    }

    /// The models of the scene with their places.
    fn placed(&self, out: &mut Placed) {
        let mut stack = vec![(0, NOWHERE, 0)];
        while let Some((node, at, deep)) = stack.pop() {
            if deep > 64 || out.all.len() > 1 << 16 {
                out.cut = true;
                continue;
            }
            match self.nodes.get(&node) {
                Some(Node::Put {
                    of,
                    layer,
                    hidden,
                    place,
                }) => {
                    if *hidden || self.off.contains(layer) {
                        out.hidden += 1;
                    } else {
                        stack.push((*of, at.over(place), deep + 1));
                    }
                }
                Some(Node::Group { of, hidden }) => {
                    if *hidden {
                        out.hidden += 1;
                    } else {
                        stack.extend(of.iter().rev().map(|k| (*k, at, deep + 1)));
                    }
                }
                Some(Node::Shape(all)) => {
                    out.moves |= all.len() > 1;
                    // The first frame.
                    let first = all.iter().min_by_key(|m| m.1);
                    let model = first.and_then(|m| usize::try_from(m.0).ok());
                    out.all.extend(model.map(|m| (m, at)));
                }
                None => {}
            }
        }
    }
}

#[derive(Default)]
struct Placed {
    all: Vec<(usize, Place)>,
    hidden: usize,
    moves: bool,
    cut: bool,
}

pub(crate) fn read_vox(d: &[u8], limits: &Limits) -> Result<Mesh> {
    let r = Bin(d);
    let mut s = Scene::default();
    let mut at = 20;
    let mut size = [0; 3];
    while at + 12 <= d.len() {
        let id = &d[at..at + 4];
        let body = at + 12;
        s.chunk(r, id, body, &mut size);
        // MAIN holds the rest as its children.
        let kids = if id == b"MAIN" { 0 } else { r.len(at + 8) };
        at = body.saturating_add(r.len(at + 4)).saturating_add(kids);
    }
    if s.models.is_empty() {
        return bad("a VOX file without voxels");
    }
    let mut placed = Placed::default();
    s.placed(&mut placed);
    if s.nodes.is_empty() {
        // Without a scene, side by side.
        let mut x = 0;
        for (i, m) in s.models.iter().enumerate() {
            let mut p = NOWHERE;
            p.by[0] = x + m.size[0] / 2;
            x += m.size[0] + 2;
            placed.all.push((i, p));
        }
    }
    let looks: Vec<Look> = (0..=255).map(|i| s.look(i)).collect();
    let mut b = Builder::new(limits);
    let mut paint = Paint::default();
    let mut count = 0;
    for (i, place) in &placed.all {
        let Some(m) = s.models.get(*i) else { continue };
        count += m.voxels.len();
        // It turns about the corner nearest its middle.
        let middle = m.size.map(|v| v / 2);
        let spots = || {
            m.voxels.iter().map(|v| {
                let v3 = [0, 1, 2].map(|k| i32::from(v[k]) - middle[k]);
                // Both ends of the cube, whichever way it is turned.
                let (a, z) = (place.at(v3), place.at(v3.map(|c| c + 1)));
                ([0, 1, 2].map(|k| a[k].min(z[k])), v[3])
            })
        };
        let Some(first) = spots().next() else {
            continue;
        };
        let (low, high) = spots().fold((first.0, first.0), |(l, h), (p, _)| {
            (
                [0, 1, 2].map(|k| l[k].min(p[k])),
                [0, 1, 2].map(|k| h[k].max(p[k])),
            )
        });
        let size = [0, 1, 2].map(|k| (high[k] - low[k] + 1) as usize);
        let mut cells = Cells {
            size,
            at: vec![0; size.iter().product()],
        };
        for (p, c) in spots() {
            let [x, y, z] = [0, 1, 2].map(|k| (p[k] - low[k]) as usize);
            cells.at[(z * size[1] + y) * size[0] + x] = u16::from(c) + 1;
        }
        let from = low.map(|v| v as f32);
        let place = |p: [f32; 3]| [0, 1, 2].map(|k| p[k] + from[k]);
        cells.pour(&mut b, &mut paint, &looks, place)?;
    }
    b.up = Up::Z;
    b.animated = placed.moves;
    if placed.hidden > 0 {
        b.note(format!("{} hidden objects", placed.hidden));
    }
    if placed.cut {
        b.note("cut short: too many objects");
    }
    b.note(format!("{} models, {count} voxels", placed.all.len()));
    let mut mesh = b.finish()?;
    mesh.flat = true;
    Ok(mesh)
}
