//! The document's elements, with where their tags and attributes are in its text.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
/// Elements a selector may look at in all: enough for any drawing, and an end for sheets made
/// to never finish.
const MAX_LOOKS: u64 = 400_000_000;

#[derive(Debug)]
pub struct Attr {
    /// Without a prefix.
    pub name: String,
    pub value: String,
    /// `name="value"` in the text.
    pub at: Range<usize>,
    /// Not in a namespace (`xlink:href` is).
    pub plain: bool,
}

#[derive(Debug)]
pub struct El {
    pub tag: String,
    /// Of SVG, not HTML or an editor's.
    pub svg: bool,
    pub parent: Option<usize>,
    pub kids: Vec<usize>,
    pub has_text: bool,
    pub attrs: Vec<Attr>,
    /// The whole element in the text.
    pub at: Range<usize>,
    /// Where another attribute can go: just after the name.
    pub head: usize,
    /// The text inside, piece by piece (for style sheets and lengths of text).
    pub text: Vec<Range<usize>>,
    pub content: String,
    /// Which of the parent's children this is, and which of those with its name, from the
    /// start and from the end.
    place: usize,
    like: (usize, usize),
    /// Written in an entity: its text is not this element's alone.
    pub shared: bool,
}

impl El {
    pub fn attr(&self, name: &str) -> Option<&str> {
        let mut found = self.attrs.iter().filter(|a| a.name == name);
        // `href` goes before `xlink:href`.
        let one = found.clone().find(|a| a.plain).or_else(|| found.next());
        one.map(|a| a.value.as_str())
    }
}

#[derive(Debug, Default)]
pub struct Tree {
    pub els: Vec<El>,
    pub ids: HashMap<String, usize>,
    pub looks: Looks,
}

/// How much matching has been done.
#[derive(Debug, Default)]
pub struct Looks(std::sync::atomic::AtomicU64);

impl Looks {
    pub fn go_on(&self) -> bool {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < MAX_LOOKS
    }
}

impl Tree {
    pub fn read(text: &str) -> Option<Tree> {
        let opt = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..roxmltree::ParsingOptions::default()
        };
        let doc = roxmltree::Document::parse_with_options(text, opt).ok()?;
        let root = doc.root_element();
        let start = root.range().start;
        let mut tree = Tree::default();
        // Parents come before their children; each node knows the number of its own.
        let mut known: HashMap<roxmltree::NodeId, usize> = HashMap::new();
        for n in root.descendants() {
            let parent = n.parent().and_then(|p| known.get(&p.id()).copied());
            if n.is_text() {
                let (Some(p), Some(t)) = (parent, n.text()) else {
                    continue;
                };
                let el = &mut tree.els[p];
                el.has_text |= !t.is_empty();
                if matches!(el.tag.as_str(), "style" | "text" | "tspan") {
                    el.text.push(n.range());
                    el.content.push_str(t);
                }
                continue;
            }
            if !n.is_element() {
                continue;
            }
            let i = tree.els.len();
            known.insert(n.id(), i);
            let at = n.range();
            let own = text.get(at.clone()).unwrap_or_default();
            let name = own
                .find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'))
                .unwrap_or(own.len());
            let attrs = n.attributes().map(|a| Attr {
                name: a.name().to_owned(),
                value: a.value().to_owned(),
                at: a.range(),
                plain: a.namespace().is_none(),
            });
            let place = parent.map_or(0, |p| tree.els[p].kids.len());
            let ns = n.tag_name().namespace();
            tree.els.push(El {
                tag: n.tag_name().name().to_owned(),
                svg: matches!(ns, None | Some(SVG_NS)),
                parent,
                kids: Vec::new(),
                has_text: false,
                attrs: attrs.collect(),
                head: at.start + name,
                shared: at.start < start,
                at,
                text: Vec::new(),
                content: String::new(),
                place,
                like: (0, 0),
            });
            if let Some(p) = parent {
                tree.els[p].kids.push(i);
            }
            if let Some(id) = n.attribute("id") {
                tree.ids.entry(id.to_owned()).or_insert(i);
            }
        }
        for i in 0..tree.els.len() {
            let kids = std::mem::take(&mut tree.els[i].kids);
            let mut seen: HashMap<String, usize> = HashMap::new();
            for &k in &kids {
                let n = seen.entry(tree.els[k].tag.clone()).or_default();
                tree.els[k].like.0 = *n;
                *n += 1;
            }
            for &k in &kids {
                let all = seen[&tree.els[k].tag];
                tree.els[k].like.1 = all - 1 - tree.els[k].like.0;
            }
            tree.els[i].kids = kids;
        }
        Some(tree)
    }

    /// The elements before and after `i` with the same parent.
    pub fn siblings(&self, i: usize) -> (&[usize], &[usize]) {
        let el = &self.els[i];
        let Some(p) = el.parent else {
            return (&[], &[]);
        };
        let all = &self.els[p].kids;
        (&all[..el.place], &all[el.place + 1..])
    }

    /// How many are before `i`, or after it; only those with its name if `typed`.
    pub fn beside(&self, i: usize, end: bool, typed: bool) -> usize {
        let (before, after) = self.siblings(i);
        match (typed, end) {
            (true, false) => self.els[i].like.0,
            (true, true) => self.els[i].like.1,
            (false, false) => before.len(),
            (false, true) => after.len(),
        }
    }

    /// The element `#id` names.
    pub fn link(&self, href: &str) -> Option<usize> {
        self.ids.get(href.trim().strip_prefix('#')?).copied()
    }

    /// `i` and those around it, from the inside out.
    pub fn up(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(i), |&k| self.els[k].parent)
    }
}

thread_local! {
    /// Guards against references in circles.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Runs `f` unless this is `most` levels deep already.
pub fn deeper<T>(most: usize, f: impl FnOnce() -> Option<T>) -> Option<T> {
    let d = DEPTH.get();
    if d >= most {
        return None;
    }
    DEPTH.set(d + 1);
    let out = f();
    DEPTH.set(d);
    out
}
