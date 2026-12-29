//! Where the objects of a Blender file are, which of them show, and how their bones stand.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::file::{File, View};
use crate::builder::Affine;

/// Bones by name: from where each rests to where it is.
type Bones = Rc<HashMap<String, Affine>>;

pub(super) struct Scene<'f, 'a> {
    pub f: &'f File<'a>,
    worlds: RefCell<HashMap<usize, Affine>>,
    bones: RefCell<HashMap<usize, Option<Bones>>>,
    /// Objects whose constraints are not known to have done anything.
    pub held: Cell<usize>,
}

/// Four columns of four.
fn matrix(v: &[f64]) -> Option<Affine> {
    let v: &[f64; 16] = v.first_chunk()?;
    let mut a = Affine::IDENTITY;
    for (r, row) in a.0.iter_mut().enumerate() {
        for (c, x) in row.iter_mut().enumerate() {
            *x = v[c * 4 + r];
        }
    }
    let good = v.iter().all(|x| x.is_finite()) && a.det() != 0.0;
    good.then_some(a)
}

fn turned(axis: usize, by: f64) -> Affine {
    let (sin, cos) = by.sin_cos();
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut m = Affine::IDENTITY;
    m.0[a][a] = cos;
    m.0[b][b] = cos;
    m.0[a][b] = -sin;
    m.0[b][a] = sin;
    m
}

/// Around x, y and z, in the order of `mode`.
fn angles(v: [f64; 3], mode: i64) -> Affine {
    let order = match mode {
        2 => [0, 2, 1],
        3 => [1, 0, 2],
        4 => [1, 2, 0],
        5 => [2, 0, 1],
        6 => [2, 1, 0],
        _ => [0, 1, 2],
    };
    order
        .iter()
        .fold(Affine::IDENTITY, |m, k| turned(*k, v[*k]).then_after(&m))
}

/// w first.
fn quaternion(q: &[f64]) -> Affine {
    let l = q.iter().map(|c| c * c).sum::<f64>().sqrt();
    let [w, x, y, z] = match q {
        [w, x, y, z] if l > 1e-9 => [w / l, x / l, y / l, z / l],
        _ => return Affine::IDENTITY,
    };
    Affine([
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
            0.0,
        ],
        [
            2.0 * (x * y + w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - w * x),
            0.0,
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
        ],
    ])
}

/// What an object's own numbers say, before its parent.
fn local(ob: &View<'_, '_>) -> Affine {
    let three = |n: &str| ob.three(n).unwrap_or_default();
    let mode = if ob.has("rotmode") {
        ob.int("rotmode")
    } else {
        1
    };
    let turn = match mode {
        0 => quaternion(&ob.nums("dquat")).then_after(&quaternion(&ob.nums("quat"))),
        -1 => {
            let about = |axis: &str, by: &str| {
                let (a, by) = (three(axis), ob.num(by));
                let l = a.iter().map(|c| c * c).sum::<f64>().sqrt();
                if l < 1e-9 {
                    return Affine::IDENTITY;
                }
                let (sin, cos) = (by / 2.0).sin_cos();
                quaternion(&[cos, a[0] / l * sin, a[1] / l * sin, a[2] / l * sin])
            };
            about("drotAxis", "drotAngle").then_after(&about("rotAxis", "rotAngle"))
        }
        _ => angles(three("drot"), mode).then_after(&angles(three("rot"), mode)),
    };
    let size = ob.three("size|scale").unwrap_or([1.0; 3]);
    let more = ob.three("dscale").unwrap_or([1.0; 3]);
    let old = ob.three("dsize").unwrap_or_default();
    let (at, by) = (three("loc"), three("dloc"));
    let mut m = turn;
    for r in 0..3 {
        for c in 0..3 {
            m.0[r][c] *= (size[c] + old[c]) * more[c];
        }
        m.0[r][3] = at[r] + by[r];
    }
    m
}

/// The other side's name of what is named after a side.
fn other_side(name: &str) -> Option<String> {
    let ends = [('l', 'r'), ('L', 'R')];
    let marks = ['.', '_', '-', ' '];
    for (a, b) in ends.into_iter().chain(ends.map(|(a, b)| (b, a))) {
        let last = name.strip_suffix(a);
        if let Some(rest) = last.filter(|r| r.ends_with(marks)) {
            return Some(format!("{rest}{b}"));
        }
        let first = name.strip_prefix(a);
        if let Some(rest) = first.filter(|r| r.starts_with(marks)) {
            return Some(format!("{b}{rest}"));
        }
    }
    let words = [("left", "right"), ("Left", "Right"), ("LEFT", "RIGHT")];
    for (a, b) in words.into_iter().chain(words.map(|(a, b)| (b, a))) {
        if name.starts_with(a) || name.ends_with(a) {
            return Some(name.replacen(a, b, 1));
        }
    }
    None
}

impl<'f, 'a> Scene<'f, 'a> {
    pub fn new(f: &'f File<'a>) -> Scene<'f, 'a> {
        Scene {
            f,
            worlds: RefCell::default(),
            bones: RefCell::default(),
            held: Cell::new(0),
        }
    }

    /// Where an object is.
    pub fn world(&self, ob: &View<'_, '_>) -> Affine {
        if let Some(w) = self.worlds.borrow().get(&ob.at) {
            return *w;
        }
        let own = local(ob);
        // Should a parent be its own child.
        self.worlds.borrow_mut().insert(ob.at, own);
        let made = self.placed(ob, own);
        self.worlds.borrow_mut().insert(ob.at, made);
        made
    }

    fn placed(&self, ob: &View<'_, '_>, own: Affine) -> Affine {
        let stored = || matrix(&ob.nums("obmat|object_to_world"));
        // What pulls it about is only known in the matrix that was saved.
        let held = ob.list("constraints").iter().any(|c| {
            let off = c.int("flag") & (1 << 9) != 0;
            !off && c.num("enforce") != 0.0
        });
        if held {
            match stored() {
                Some(m) => return m,
                None => self.held.set(self.held.get() + 1),
            }
        }
        let Some(parent) = ob.to("parent") else {
            return own;
        };
        if parent.int("type") == 0 && parent.code() != "OB" {
            // In another file.
            return stored().unwrap_or(own);
        }
        let kind = ob.int("partype");
        if matches!(kind, 5 | 6)
            && let Some(m) = stored()
        {
            return m;
        }
        let mut to = self.world(&parent);
        if kind == 7 {
            let name = ob.word("parsubstr");
            let all = parent.to("pose").map(|p| p.list("chanbase"));
            let mut all = all.unwrap_or_default().into_iter();
            let bone = all.find(|b| b.word("name") == name);
            let end = bone.and_then(|b| {
                let mut m = matrix(&b.nums("pose_mat"))?;
                // From the tail of the bone.
                let ends = (b.three("pose_head")?, b.three("pose_tail")?);
                for k in 0..3 {
                    m.0[k][3] += ends.1[k] - ends.0[k];
                }
                Some(m)
            });
            match end {
                Some(m) => to = to.then_after(&m),
                None => return stored().unwrap_or(own),
            }
        }
        let back = matrix(&ob.nums("parentinv")).unwrap_or(Affine::IDENTITY);
        to.then_after(&back).then_after(&own)
    }

    /// The names of an object's groups of points.
    pub fn groups(&self, ob: &View<'_, '_>) -> Vec<String> {
        let names =
            |l: Vec<View<'_, '_>>| -> Vec<String> { l.iter().map(|g| g.word("name")).collect() };
        let own = names(ob.list("defbase"));
        match own.is_empty() {
            true => ob
                .to("data")
                .map_or(own, |d| names(d.list("vertex_group_names"))),
            false => own,
        }
    }

    /// Which group stands for which on the other side.
    pub fn sides(&self, ob: &View<'_, '_>) -> HashMap<u16, u16> {
        let names = self.groups(ob);
        let at = |n: &str| names.iter().position(|o| o == n);
        let pairs = names.iter().enumerate();
        pairs
            .filter_map(|(i, n)| Some((i as u16, at(&other_side(n)?)? as u16)))
            .collect()
    }

    /// How the bones of an armature stand; none while it rests.
    pub fn skeleton(&self, ob: &View<'_, '_>) -> Option<Bones> {
        if let Some(b) = self.bones.borrow().get(&ob.at) {
            return b.clone();
        }
        let made = self.standing(ob).map(Rc::new);
        self.bones.borrow_mut().insert(ob.at, made.clone());
        made
    }

    fn standing(&self, ob: &View<'_, '_>) -> Option<HashMap<String, Affine>> {
        let own = ob.to("data").filter(|_| ob.int("type") == 25)?;
        if own.int("flag") & 1 != 0 {
            return None;
        }
        let mut rest = HashMap::new();
        let mut all = own.list("bonebase");
        while let Some(b) = all.pop() {
            if rest.len() > 100_000 {
                break;
            }
            if let Some(m) = matrix(&b.nums("arm_mat")).and_then(|m| m.inverse()) {
                rest.insert(b.word("name"), m);
            }
            all.extend(b.list("childbase"));
        }
        let mut out = HashMap::new();
        for p in ob.to("pose")?.list("chanbase") {
            let name = p.word("name");
            let (Some(back), Some(m)) = (rest.get(&name), matrix(&p.nums("pose_mat"))) else {
                continue;
            };
            out.insert(name, m.then_after(back));
        }
        (!out.is_empty()).then_some(out)
    }

    /// The objects of the scene the file was saved in that show in a window.
    pub fn shown(&self) -> Vec<View<'f, 'a>> {
        let own = self.f.first(b"GLOB").and_then(|g| g.to("curscene"));
        let Some(s) = own.or_else(|| self.f.ids(b"SC").next()) else {
            return self.f.ids(b"OB").collect();
        };
        let mut out: Vec<View<'f, 'a>> = Vec::new();
        let mut known = HashSet::new();
        let off = |o: &View<'f, 'a>| o.int("restrictflag|visibility_flag") & 1 != 0;
        let mut put = |o: View<'f, 'a>, hidden: bool| {
            if !hidden && !off(&o) && known.insert(o.at) {
                out.push(o);
            }
        };
        let layers = s.list("view_layers");
        if layers.is_empty() {
            // Until 2.7: twenty numbered layers, some switched on.
            let on = s.int("lay");
            for b in s.list("base") {
                if let Some(o) = b.to("object") {
                    put(o, b.int("lay") & on == 0);
                }
            }
            return out;
        }
        let g = self.f.first(b"GLOB");
        let layer = g.and_then(|g| g.within("cur_view_layer", &s));
        let layer = layer.filter(|l| l.has("object_bases")).unwrap_or(layers[0]);
        let away: HashSet<usize> = (layer.list("object_bases").iter())
            .filter(|b| b.int("flag") & (1 << 8) != 0)
            .filter_map(|b| b.to("object").map(|o| o.at))
            .collect();
        let mut all = layer.list("layer_collections");
        all.reverse();
        let mut seen = 0;
        while let Some(l) = all.pop() {
            seen += 1;
            let Some(c) = l.to("collection").filter(|_| seen < 1_000_000) else {
                continue;
            };
            // Hidden for good with all that is in it.
            if l.int("flag") & (1 << 7) != 0 || c.int("flag") & 1 != 0 {
                continue;
            }
            // Left out: what is inside it may still be in.
            if l.int("flag") & (1 << 4) == 0 {
                for o in c.list("gobject").iter().filter_map(|g| g.to("ob")) {
                    put(o, away.contains(&o.at));
                }
            }
            all.extend(l.list("layer_collections").into_iter().rev());
        }
        out
    }

    /// The objects of a collection and of those in it.
    pub fn inside(&self, c: &View<'f, 'a>) -> Vec<View<'f, 'a>> {
        let mut out = Vec::new();
        let mut known = HashSet::new();
        let mut all = vec![*c];
        while let Some(c) = all.pop() {
            if !known.insert(c.at) || c.int("flag") & 1 != 0 && known.len() > 1 {
                continue;
            }
            let own = c.list("gobject");
            let own = own.iter().filter_map(|g| g.to("ob"));
            out.extend(own.filter(|o| o.int("restrictflag|visibility_flag") & 1 == 0));
            let more = c.list("children");
            all.extend(more.iter().filter_map(|c| c.to("collection")));
        }
        out
    }
}
