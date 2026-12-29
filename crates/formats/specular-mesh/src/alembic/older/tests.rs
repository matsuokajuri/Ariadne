//! The archives of the other tests, written out again in the older container.

use super::super::fixture::{moving_archive, quad_archive, strand_archive};
use super::super::{Kind, Pod, Reader, archive, read};
use crate::Limits;
use specular_hdf5::writer::{AttrValue, ROOT, Storage, Ty, Writer};
use std::collections::HashMap;

struct Copy<'a> {
    r: Reader<'a>,
    w: Writer,
    /// Arrays written: those alike are kept once.
    sets: HashMap<(u32, Vec<u8>), usize>,
}

impl Copy<'_> {
    /// `d`, with its second list of times as one time for each sample when `each`.
    fn of(d: &[u8], each: bool) -> Vec<u8> {
        let (r, top, meta) = Reader::open(d).unwrap();
        let mut w = Writer::new();
        w.attr(ROOT, "abc_version", AttrValue::I32(vec![-8]));
        for (i, t) in r.times.iter().enumerate().skip(1) {
            let mut at = t.at.clone();
            if each {
                at = (0..3).map(|i| t.of(i)).collect();
                w.attr(
                    ROOT,
                    &format!("{i}.tspc"),
                    AttrValue::I64(vec![0xFFFF_FFFF]),
                );
            } else {
                w.attr(ROOT, &format!("{i}.ttpc"), AttrValue::F64(vec![t.cycle]));
            }
            w.attr(ROOT, &format!("{i}.time"), AttrValue::F64(at));
        }
        let node = w.group(ROOT, "ABC");
        w.str_attr(node, ".prop.meta", &meta);
        let sets = HashMap::new();
        let mut c = Copy { r, w, sets };
        c.object(top, node);
        c.w.finish()
    }

    fn object(&mut self, g: u64, node: usize) {
        w_info(&mut self.w, node, ".prop", &[0]);
        let own = self.w.group(node, ".prop");
        let props = self.r.own(g).unwrap();
        self.properties(props, own);
        for (name, meta, kid) in self.r.child_objects(g).unwrap() {
            let to = self.w.group(node, &name);
            self.w.str_attr(to, ".prop.meta", &meta);
            self.object(kid, to);
        }
    }

    fn properties(&mut self, all: Vec<super::Property>, node: usize) {
        for p in all {
            if p.kind == Kind::Compound {
                w_info(&mut self.w, node, &p.name, &[0]);
                let to = self.w.group(node, &p.name);
                let own = self.r.properties(p.raw).unwrap();
                self.properties(own, to);
                continue;
            }
            let pod = p.pod.unwrap();
            let kind = if p.kind == Kind::Array { 2 } else { 1 };
            let word = kind | (pod as i64) << 2 | (p.extent as i64) << 8;
            let n = i64::from(p.samples);
            let time = i64::from(p.time);
            match n {
                1 => w_info(&mut self.w, node, &p.name, &[word]),
                2 => w_info(&mut self.w, node, &p.name, &[word | 0xC0, n, time]),
                _ => w_info(
                    &mut self.w,
                    node,
                    &p.name,
                    &[word | 0x40, n, 1, n - 1, time],
                ),
            }
            let mut rest = None;
            for i in 0..n as usize {
                let (at, name) = match i {
                    0 => (node, format!("{}.smp0", p.name)),
                    _ => {
                        let mut new = || self.w.group(node, &format!("{}.smpi", p.name));
                        (*rest.get_or_insert_with(&mut new), format!("{i:04}"))
                    }
                };
                if p.kind == Kind::Scalar {
                    let v = match pod {
                        Pod::F32 | Pod::F64 => AttrValue::F64(self.r.f64s(&p, i).unwrap()),
                        _ => AttrValue::I64(self.r.ints(&p, i).unwrap()),
                    };
                    self.w.attr(at, &name, v);
                    continue;
                }
                let raw = self.r.raw(&p, i).unwrap().into_owned();
                let ty = match pod {
                    Pod::F32 => Ty::F32,
                    Pod::I32 => Ty::I32,
                    _ => Ty::I64,
                };
                let key = (pod as u32, raw.clone());
                if let Some(old) = self.sets.get(&key) {
                    self.w.hard(at, &name, *old);
                    continue;
                }
                let shape = [(raw.len() / ty.size()) as u64];
                let set = self
                    .w
                    .dataset(at, &name, ty, &shape, raw, Storage::Contiguous);
                self.sets.insert(key, set);
            }
        }
    }
}

fn w_info(w: &mut Writer, node: usize, name: &str, all: &[i64]) {
    w.attr(node, &format!("{name}.info"), AttrValue::I64(all.to_vec()));
}

#[test]
fn alike_in_both() {
    for (d, each) in [
        (quad_archive(), false),
        (strand_archive(), false),
        (moving_archive(), false),
        (moving_archive(), true),
    ] {
        let old = Copy::of(&d, each);
        assert!(crate::alembic::is_hdf5(&old));
        let mut names = [&d, &old].map(|d| {
            let a = archive(d).unwrap();
            let all = a.objects.into_iter().map(|o| (o.path, o.schema));
            all.collect::<Vec<_>>()
        });
        names.iter_mut().for_each(|n| n.sort());
        assert_eq!(names[0], names[1]);
        let [mut a, mut b] = [&d, &old].map(|d| read(d, &Limits::default()).unwrap());
        assert_eq!(b.notes, Vec::<String>::new());
        assert_eq!(b.generator.as_deref(), Some("Specular test"));
        assert_eq!(a.triangle_count(), b.triangle_count());
        let clips = |m: &crate::Mesh| m.motion.as_ref().map_or(0, |m| m.clips.len());
        assert_eq!(clips(&a), clips(&b));
        // Objects may be in another order.
        let points = |m: &crate::Mesh| {
            let mut all: Vec<_> = m
                .positions
                .iter()
                .map(|p| p.map(|v| (v * 1000.0) as i64))
                .collect();
            all.sort_unstable();
            all
        };
        for t in [0.0, 0.05, 0.1, 0.17, 0.2] {
            if clips(&a) > 0 {
                a.move_to(Some(0), t);
                b.move_to(Some(0), t);
            }
            assert_eq!(points(&a), points(&b), "at {t}");
        }
    }
}

#[test]
fn damage() {
    let d = Copy::of(&moving_archive(), false);
    for i in (8..d.len()).step_by(13) {
        let mut x = d.clone();
        x[i] ^= 0x5A;
        let _ = read(&x, &Limits::default());
    }
    for n in (0..d.len()).step_by(97) {
        let _ = read(&d[..n], &Limits::default());
    }
    let mut w = Writer::new();
    w.group(ROOT, "data");
    assert!(read(&w.finish(), &Limits::default()).is_err());
}
