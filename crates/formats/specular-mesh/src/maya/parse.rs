//! The commands of a Maya ASCII file: nodes with their attributes, and the connections between
//! them. The values are kept as they stand in the file and read when they are asked for.

use std::collections::HashMap;

/// Nodes kept, at most.
const MOST: usize = 4_000_000;

/// A part of an attribute's values: the index the part starts at, and the text.
type Run<'a> = (usize, &'a [u8]);

#[derive(Default)]
pub(super) struct Node<'a> {
    pub kind: &'a str,
    pub name: String,
    /// More than one for an instance.
    pub parents: Vec<usize>,
    /// By the short name without its last index.
    attrs: HashMap<String, Vec<Run<'a>>>,
}

#[derive(Default)]
pub(super) struct File<'a> {
    pub nodes: Vec<Node<'a>>,
    by_name: HashMap<String, Vec<usize>>,
    /// What feeds each attribute of a node: another node and its attribute.
    from: HashMap<usize, Vec<(String, usize, String)>>,
    /// And the way round, in the order of the file.
    to: HashMap<usize, Vec<(String, usize, String)>>,
    /// Files loaded into the scene.
    pub others: usize,
    pub version: Option<String>,
    pub length: &'a str,
    pub radians: bool,
    /// Frames in a second.
    pub rate: f64,
    pub linear: bool,
}

/// A word of a command, without its quotes.
struct Words<'a>(&'a [u8]);

impl<'a> Iterator for Words<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let b = self.0;
        let from = b.iter().position(|c| !c.is_ascii_whitespace())?;
        if b[from] == b'"' {
            let end = close(b, from + 1);
            self.0 = b.get(end + 1..).unwrap_or_default();
            return Some(&b[from + 1..end]);
        }
        let n = b[from..].iter().position(|c| c.is_ascii_whitespace());
        let end = n.map_or(b.len(), |n| from + n);
        self.0 = &b[end..];
        Some(&b[from..end])
    }
}

/// Where the string that starts at `from` ends.
fn close(b: &[u8], from: usize) -> usize {
    let mut at = from;
    while let Some(n) = b.get(at..).and_then(|b| memchr::memchr2(b'"', b'\\', b)) {
        at += n;
        if b[at] == b'"' {
            return at;
        }
        at += 2;
    }
    b.len()
}

/// The commands of the file, without what ends them.
struct Commands<'a>(&'a [u8]);

impl<'a> Iterator for Commands<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        loop {
            let from = self.0.iter().position(|c| !c.is_ascii_whitespace())?;
            self.0 = &self.0[from..];
            if self.0.starts_with(b"//") {
                let n = memchr::memchr(b'\n', self.0);
                self.0 = &self.0[n.unwrap_or(self.0.len())..];
            } else if self.0.starts_with(b"/*") {
                let n = memchr::memmem::find(self.0, b"*/");
                self.0 = &self.0[n.map_or(self.0.len(), |n| n + 2)..];
            } else {
                break;
            }
        }
        let (b, mut at) = (self.0, 0);
        while let Some(n) = memchr::memchr2(b';', b'"', &b[at..]) {
            at += n;
            if b[at] == b';' {
                self.0 = &b[at + 1..];
                return Some(&b[..at]);
            }
            at = (close(b, at + 1) + 1).min(b.len());
        }
        // The file ends in the middle of it.
        self.0 = &[];
        None
    }
}

fn str(b: &[u8]) -> &str {
    std::str::from_utf8(b).unwrap_or_default()
}

/// The name an attribute goes by here: short, without its last index; and that index.
fn attribute(name: &str) -> (String, usize) {
    let name = name.trim_start_matches('.');
    // Weights without an index of their own name their joints among the values.
    if name.ends_with("].w") {
        return (format!("{name}*"), 0);
    }
    let (name, at) = match name.strip_suffix(']').and_then(|n| n.rsplit_once('[')) {
        Some((n, at)) => (
            n,
            at.split(':')
                .next()
                .and_then(|a| a.parse().ok())
                .unwrap_or(0),
        ),
        None => (name, 0),
    };
    let short = match name {
        "translate" => "t",
        "rotate" => "r",
        "scale" => "s",
        "visibility" => "v",
        "vrts" => "vt",
        "edge" => "ed",
        "face" => "fc",
        "pnts" => "pt",
        "inMesh" => "i",
        "outMesh" => "o",
        "color" => "c",
        "transparency" => "it",
        "outColor" => "oc",
        "fileTextureName" => "ftn",
        "surfaceShader" => "ss",
        n => n,
    };
    // `iog` is `iog[0]`.
    let short = match short.strip_prefix("iog") {
        Some("") => return ("iog".into(), at),
        Some(rest) if rest.starts_with('.') => format!("iog[0]{rest}"),
        _ => short.to_owned(),
    };
    (short, at)
}

impl<'a> File<'a> {
    pub fn read(d: &'a [u8]) -> Option<File<'a>> {
        let mut f = File {
            rate: 24.0,
            length: "cm",
            ..File::default()
        };
        let mut now = None;
        for c in Commands(d) {
            let mut w = Words(c);
            match w.next()? {
                b"createNode" => now = f.create(w),
                b"setAttr" => f.set(now, w),
                b"connectAttr" => f.connect(w),
                b"select" => {
                    now = w.find(|w| !w.starts_with(b"-")).and_then(|n| f.old(str(n)));
                }
                b"parent" => f.instance(w),
                b"currentUnit" => f.units(w),
                b"requires" => {
                    let what: Vec<&[u8]> = w.collect();
                    if let [b"maya", v, ..] = what[..] {
                        f.version = Some(String::from_utf8_lossy(v).into_owned());
                    }
                }
                // `file -r` loads another file, `-rdi` says so again.
                b"file" => {
                    let what: Vec<&[u8]> = w.collect();
                    f.others += usize::from(what.contains(&b"-r".as_slice()));
                }
                _ => {}
            }
            if f.nodes.len() > MOST {
                return None;
            }
        }
        f.linear = memchr::memmem::find(d, b"defaultColorMgtGlobals").is_some();
        (!f.nodes.is_empty()).then_some(f)
    }

    fn create(&mut self, mut w: Words<'a>) -> Option<usize> {
        let mut node = Node {
            kind: str(w.next()?),
            ..Node::default()
        };
        while let Some(flag) = w.next() {
            match flag {
                b"-n" | b"-name" => node.name = str(w.next()?).to_owned(),
                b"-p" | b"-parent" => node.parents.extend(self.find(str(w.next()?))),
                _ => {}
            }
        }
        Some(self.add(node))
    }

    fn add(&mut self, node: Node<'a>) -> usize {
        let n = self.nodes.len();
        self.by_name.entry(node.name.clone()).or_default().push(n);
        self.nodes.push(node);
        n
    }

    /// A node that every scene has; it is made when it is spoken of.
    fn old(&mut self, name: &str) -> Option<usize> {
        let name = name.trim_start_matches(':');
        if let Some(n) = self.find(name) {
            return Some(n);
        }
        let kind = match name {
            "initialShadingGroup" | "initialParticleSE" => "shadingEngine",
            "lambert1" => "lambert",
            "standardSurface1" => "standardSurface",
            _ => "",
        };
        Some(self.add(Node {
            kind,
            name: name.to_owned(),
            ..Node::default()
        }))
    }

    /// The node of a name, or a path of names with `|` between them.
    pub fn find(&self, path: &str) -> Option<usize> {
        let path = path.trim_start_matches(':');
        let (above, name) = path.rsplit_once('|').unwrap_or(("", path));
        let all = self.by_name.get(name)?;
        if all.len() == 1 {
            return all.first().copied();
        }
        let fits = |n: &usize| {
            let mut now = *n;
            above.rsplit('|').filter(|a| !a.is_empty()).all(|a| {
                let up = self.nodes[now].parents.first();
                up.is_some_and(|u| {
                    now = *u;
                    self.nodes[now].name == a
                })
            })
        };
        all.iter().copied().find(fits)
    }

    fn set(&mut self, now: Option<usize>, mut w: Words<'a>) {
        let mut name = None;
        loop {
            let rest = w.0;
            let Some(word) = w.next() else { break };
            if word.first() == Some(&b'-') && word.get(1).is_some_and(u8::is_ascii_alphabetic) {
                let bare = matches!(word, b"-av" | b"-alteredValue" | b"-ca" | b"-clamp");
                if !bare {
                    w.next();
                }
            } else if name.is_none() {
                name = Some(str(word));
            } else {
                w.0 = rest;
                break;
            }
        }
        let Some(name) = name.filter(|_| !w.0.trim_ascii().is_empty()) else {
            return;
        };
        let (own, name) = match name.split_once('.') {
            Some(("", n)) => (now, n),
            Some((node, n)) => (self.find(node), n),
            None => return,
        };
        let (name, at) = attribute(name);
        if let Some(n) = own {
            self.nodes[n].attrs.entry(name).or_default().push((at, w.0));
        }
    }

    fn connect(&mut self, w: Words<'a>) {
        let ends: Vec<&str> = w
            .filter(|w| !w.starts_with(b"-"))
            .take(2)
            .map(str)
            .collect();
        let [from, to] = ends[..] else { return };
        let mut end = |e: &str| {
            let (node, attr) = e.split_once('.')?;
            let n = match node.starts_with(':') {
                true => self.old(node),
                false => self.find(node),
            }?;
            // The index matters here.
            let (name, at) = attribute(attr);
            let name = match attr.ends_with(']') || name == "iog" {
                true => format!("{name}[{at}]"),
                false => name,
            };
            Some((n, name))
        };
        if let (Some(from), Some(to)) = (end(from), end(to)) {
            let out = self.to.entry(from.0).or_default();
            out.push((from.1.clone(), to.0, to.1.clone()));
            let ways = self.from.entry(to.0).or_default();
            ways.push((to.1, from.0, from.1));
        }
    }

    /// `parent -s -nc -r -add "shape" "transform"`: the shape is shown there too.
    fn instance(&mut self, w: Words<'a>) {
        let all: Vec<&[u8]> = w.collect();
        if !all.iter().any(|w| matches!(*w, b"-add" | b"-addObject")) {
            return;
        }
        let ends: Vec<&str> = (all.iter())
            .filter(|w| !w.starts_with(b"-"))
            .map(|w| str(w))
            .collect();
        if let [what, on] = ends[..]
            && let (Some(what), Some(on)) = (self.find(what), self.find(on))
            && what != on
        {
            self.nodes[what].parents.push(on);
        }
    }

    fn units(&mut self, mut w: Words<'a>) {
        while let Some(flag) = w.next() {
            let v = w.next().map_or("", str);
            match flag {
                b"-l" | b"-linear" => self.length = v,
                b"-a" | b"-angle" => self.radians = v.starts_with("rad"),
                b"-t" | b"-time" => {
                    self.rate = match v {
                        "game" => 15.0,
                        "film" => 24.0,
                        "pal" => 25.0,
                        "ntsc" => 30.0,
                        "show" => 48.0,
                        "palf" => 50.0,
                        "ntscf" => 60.0,
                        "sec" => 1.0,
                        v => {
                            let n = v.trim_end_matches(|c: char| c.is_ascii_alphabetic());
                            n.parse().ok().filter(|n| *n > 0.0).unwrap_or(24.0)
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// What feeds an attribute of a node.
    pub fn input(&self, node: usize, attr: &str) -> Option<(usize, &str)> {
        let (_, n, a) = self.inputs(node).iter().rfind(|i| i.0 == attr)?;
        Some((*n, a))
    }

    /// Everything that feeds a node: the attribute, the other node and the attribute there.
    pub fn inputs(&self, node: usize) -> &[(String, usize, String)] {
        self.from.get(&node).map_or(&[], Vec::as_slice)
    }

    /// What a node feeds: its attribute, the other node and the attribute there.
    pub fn outputs(&self, node: usize) -> &[(String, usize, String)] {
        self.to.get(&node).map_or(&[], Vec::as_slice)
    }
}

impl<'a> Node<'a> {
    pub fn has(&self, attr: &str) -> bool {
        self.attrs.contains_key(attr)
    }

    /// The names of the attributes that start with `head`.
    pub fn named<'s>(&'s self, head: &'s str) -> impl Iterator<Item = &'s str> {
        let all = self.attrs.keys().map(String::as_str);
        all.filter(move |k| k.starts_with(head))
    }

    pub fn runs(&self, attr: &str) -> &[Run<'a>] {
        self.attrs.get(attr).map_or(&[], Vec::as_slice)
    }

    /// The words of a value.
    pub fn words(&self, attr: &str) -> impl Iterator<Item = &'a str> {
        let all = self.runs(attr).last().map_or(&[] as &[u8], |r| r.1);
        Words(all).map(str)
    }

    pub fn word(&self, attr: &str) -> Option<&'a str> {
        self.words(attr).next()
    }

    pub fn yes(&self, attr: &str) -> Option<bool> {
        Some(matches!(self.word(attr)?, "yes" | "on" | "true" | "1"))
    }

    pub fn num(&self, attr: &str) -> Option<f64> {
        self.word(attr)?
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite())
    }

    /// The value at an index of a list.
    pub fn at(&self, attr: &str, index: usize) -> Option<f64> {
        self.runs(attr).iter().rev().find_map(|(from, text)| {
            let k = index.checked_sub(*from)?;
            Words(text).nth(k).and_then(|w| str(w).parse().ok())
        })
    }

    pub fn three(&self, attr: &str) -> Option<[f64; 3]> {
        let mut w = self.words(attr).map(|w| w.parse().ok());
        Some([w.next()??, w.next()??, w.next()??])
    }

    /// Sixteen numbers, by rows with the points as rows too.
    pub fn matrix(&self, attr: &str, index: usize) -> Option<[f64; 16]> {
        let own = self.runs(attr).iter().rfind(|r| r.0 == index)?;
        let mut out = [0.0; 16];
        // Newer files name the parts first: `-type "matrix" "xform"` is something else.
        let mut w = Words(own.1);
        for v in &mut out {
            *v = str(w.next()?).parse().ok()?;
        }
        Some(out)
    }

    /// A list of `N` numbers each, put together from its parts.
    pub fn list<const N: usize>(&self, attr: &str, none: f32) -> Vec<[f32; N]> {
        let mut out: Vec<[f32; N]> = Vec::new();
        for (from, text) in self.runs(attr) {
            let mut w = Words(text).map(|w| str(w).parse::<f32>().unwrap_or(0.0));
            let mut at = *from;
            // Lists with great holes in them are not what they seem.
            if at > out.len() + MOST {
                continue;
            }
            while let Some(first) = w.next() {
                let mut v = [none; N];
                v[0] = first;
                v[1..].iter_mut().for_each(|v| *v = w.next().unwrap_or(0.0));
                if out.len() <= at {
                    out.resize(at + 1, [none; N]);
                }
                out[at] = v;
                at += 1;
            }
        }
        out
    }
}
