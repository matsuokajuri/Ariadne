//! Prototypes: nodes made of others. An instance becomes a copy of its prototype's first
//! node with the values it was given; what no value reaches is shared, not copied.

use std::collections::HashMap;

use super::scene::{Route, SNode, Scene, Val};
use crate::Result;

#[derive(Clone, Debug, Default)]
pub(crate) struct Proto {
    /// What its fields are when an instance does not say.
    pub defaults: Vec<(String, Val)>,
    /// Its nodes; `None` for one in another file.
    pub body: Option<Vec<u32>>,
    /// Between nodes of its body.
    pub routes: Vec<Route>,
    /// Where that file is, and the name in it after `#`.
    pub urls: Vec<String>,
}

/// Nodes inside nodes followed, and copies made.
const DEEP: usize = 400;
const COPIES: usize = 1_000_000;

/// Reads a prototype out of another file.
pub(super) type Load<'a> = &'a mut dyn FnMut(&mut Scene, &str, &[String]) -> Option<Proto>;

pub(super) struct Settle<'a> {
    pub scene: &'a mut Scene,
    pub load: Load<'a>,
    /// Nodes done, and what each has become.
    done: HashMap<u32, u32>,
    /// Whether a node of a prototype has a value of an instance somewhere in it.
    varies: HashMap<u32, bool>,
    /// The prototypes this is in: none is made of itself.
    within: Vec<String>,
    copies: usize,
}

impl<'a> Settle<'a> {
    pub fn new(scene: &'a mut Scene, load: Load<'a>) -> Settle<'a> {
        Settle {
            scene,
            load,
            done: HashMap::new(),
            varies: HashMap::new(),
            within: Vec::new(),
            copies: 0,
        }
    }

    /// What stands for `n`, with the instances in it replaced.
    pub fn node(&mut self, n: u32, depth: usize) -> Result<u32> {
        if let Some(d) = self.done.get(&n) {
            return Ok(*d);
        }
        if depth > DEEP {
            return Ok(n);
        }
        self.done.insert(n, n);
        let Some(own) = self.scene.nodes.get(n as usize) else {
            return Ok(n);
        };
        let lists: Vec<(usize, Vec<u32>)> = (own.fields.iter().enumerate())
            .filter_map(|(i, (_, v))| match v {
                Val::Nodes(v) if !v.is_empty() => Some((i, v.clone())),
                _ => None,
            })
            .collect();
        for (i, list) in lists {
            let mut now = Vec::with_capacity(list.len());
            for k in list {
                now.push(self.node(k, depth + 1)?);
            }
            self.scene.nodes[n as usize].fields[i].1 = Val::Nodes(now);
        }
        let name = self.scene.kind(n).to_owned();
        let Some(proto) = self.scene.protos.get(&name) else {
            return Ok(n);
        };
        if self.within.contains(&name) {
            return Ok(n);
        }
        let mut proto = proto.clone();
        if proto.body.is_none() {
            let Some(there) = (self.load)(self.scene, &name, &proto.urls) else {
                return Ok(n);
            };
            self.scene.protos.insert(name.clone(), there.clone());
            proto = there;
        }
        let Some(first) = proto.body.as_ref().and_then(|b| b.first()).copied() else {
            return Ok(n);
        };
        if self.copies > COPIES {
            return Ok(n);
        }
        let mut given: HashMap<String, Val> = proto.defaults.into_iter().collect();
        given.extend(self.scene.nodes[n as usize].fields.iter().cloned());
        let mut made = HashMap::new();
        let copy = self.copy(first, &given, &mut made, 0)?;
        for r in proto.routes {
            let r = Route {
                from: self.copy(r.from, &given, &mut made, 0)?,
                to: self.copy(r.to, &given, &mut made, 0)?,
                ..r
            };
            // Copies made of one that is shared are all the same.
            if !self.scene.routes.contains(&r) {
                self.scene.routes.push(r);
            }
        }
        // Prototypes are made of prototypes.
        self.within.push(name);
        let copy = self.node(copy, depth + 1);
        self.within.pop();
        let copy = copy?;
        self.done.insert(n, copy);
        Ok(copy)
    }

    fn varies(&mut self, n: u32, depth: usize) -> bool {
        if let Some(v) = self.varies.get(&n) {
            return *v;
        }
        self.varies.insert(n, false);
        let Some(own) = self.scene.nodes.get(n as usize) else {
            return false;
        };
        let mut kids = Vec::new();
        let mut any = false;
        for (_, v) in &own.fields {
            match v {
                Val::Is(_) => any = true,
                Val::Nodes(v) => kids.extend_from_slice(v),
                _ => {}
            }
        }
        if depth < DEEP {
            for k in kids {
                any |= self.varies(k, depth + 1);
            }
        }
        self.varies.insert(n, any);
        any
    }

    fn copy(
        &mut self,
        n: u32,
        given: &HashMap<String, Val>,
        made: &mut HashMap<u32, u32>,
        depth: usize,
    ) -> Result<u32> {
        if let Some(m) = made.get(&n) {
            return Ok(*m);
        }
        if depth > DEEP || !self.varies(n, 0) {
            return Ok(n);
        }
        self.copies += 1;
        let own = self.scene.nodes[n as usize].clone();
        let mut fields = Vec::with_capacity(own.fields.len());
        for (name, v) in own.fields {
            let v = match v {
                Val::Is(from) => match given.get(&from) {
                    Some(v) => v.clone(),
                    None => continue,
                },
                Val::Nodes(list) => {
                    let mut now = Vec::with_capacity(list.len());
                    for k in list {
                        now.push(self.copy(k, given, made, depth + 1)?);
                    }
                    Val::Nodes(now)
                }
                v => v,
            };
            fields.push((name, v));
        }
        let m = self.scene.add(SNode {
            kind: own.kind,
            name: own.name,
            fields,
        })?;
        made.insert(n, m);
        Ok(m)
    }
}
