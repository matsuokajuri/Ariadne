//! 进化树：Newick（`.nwk`、`.newick`、`.tre`……）和 NEXUS（`.nex`、`.nxs`）。画成从左往右分叉的
//! 图，写了枝长的按枝长画，下面有比例尺；没写的让叶子对齐。

use std::collections::HashMap;
use std::sync::Arc;

use ariadne_lang::{grouped, t, tf};
use specular_core::Source;
use specular_decode::drawing::specular_vector::kurbo::Rect;
use specular_decode::drawing::specular_vector::{
    Color, FontSpec, HAlign, Layer, Sheet, SheetKind, VectorScene, screen_weight,
};
use specular_decode::{Format, Result, Session};

use crate::facts::{self, Facts};
use crate::montage::draw::{Ink, width};
use crate::remarks;

/// 最多画这么多棵、每棵这么多个分叉和叶子。
const TREES: usize = 200;
const NODES: usize = 300_000;
/// 一片叶子占多高、枝一共画多宽。
const ROW: f64 = 16.0;
const WIDE: f64 = 760.0;

#[derive(Default)]
struct Node {
    name: String,
    long: Option<f64>,
    parent: usize,
    leaf: bool,
}

/// 先写的在前面：每个分叉都排在它的下一级前面。
type Tree = Vec<Node>;

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    /// 跳过空白和方括号里的话。
    fn next(&mut self) -> Option<u8> {
        loop {
            match *self.b.get(self.at)? {
                b'[' => {
                    let mut deep = 0usize;
                    loop {
                        match self.b.get(self.at)? {
                            b'[' => deep += 1,
                            b']' => deep -= 1,
                            _ => {}
                        }
                        self.at += 1;
                        if deep == 0 {
                            break;
                        }
                    }
                }
                c if c.is_ascii_whitespace() => self.at += 1,
                c => return Some(c),
            }
        }
    }

    /// 一个名字：可以用单引号括起来，里面两个单引号是一个。
    fn word(&mut self) -> String {
        let quote = match self.next() {
            Some(q @ (b'\'' | b'"')) => q,
            _ => {
                let from = self.at;
                while (self.b.get(self.at))
                    .is_some_and(|c| !c.is_ascii_whitespace() && !b"()[]:;,=".contains(c))
                {
                    self.at += 1;
                }
                let own = String::from_utf8_lossy(&self.b[from..self.at]);
                // 没括起来的，下划线当空格。
                return own.replace('_', " ");
            }
        };
        let mut own = Vec::new();
        self.at += 1;
        while let Some(c) = self.b.get(self.at) {
            self.at += 1;
            if *c == quote {
                if self.b.get(self.at) != Some(&quote) {
                    break;
                }
                self.at += 1;
            }
            own.push(*c);
        }
        String::from_utf8_lossy(&own).into_owned()
    }

    /// 从左括号读到分号；写得不对的是 `None`。
    fn tree(&mut self) -> Option<Tree> {
        let mut all: Tree = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        // 刚写完的那个，名字和枝长是它的。
        let mut last: Option<usize> = None;
        if self.next()? != b'(' {
            return None;
        }
        loop {
            let up = open.last().copied().unwrap_or(0);
            if all.len() > NODES {
                return None;
            }
            match self.next() {
                Some(b'(') if last.is_none() => {
                    self.at += 1;
                    open.push(all.len());
                    all.push(Node {
                        parent: up,
                        ..Node::default()
                    });
                }
                Some(c @ (b',' | b')')) => {
                    self.at += 1;
                    if last.take().is_none() {
                        // 没有名字的叶子。
                        all.push(Node {
                            parent: up,
                            leaf: true,
                            ..Node::default()
                        });
                    }
                    if c == b')' {
                        last = Some(open.pop()?);
                    } else if open.is_empty() {
                        return None;
                    }
                }
                Some(b':') => {
                    self.at += 1;
                    let v = self.word().parse::<f64>().ok();
                    let i = match last {
                        Some(i) => i,
                        None => {
                            all.push(Node {
                                parent: up,
                                leaf: true,
                                ..Node::default()
                            });
                            all.len() - 1
                        }
                    };
                    last = Some(i);
                    all[i].long = v.filter(|v| v.is_finite());
                }
                Some(b';') | None => {
                    self.at += 1;
                    return (open.is_empty() && all.len() > 1).then_some(all);
                }
                Some(_) => {
                    let from = self.at;
                    let name = self.word();
                    if self.at == from {
                        return None;
                    }
                    match last {
                        // 右括号后面写的是分叉的名字，常常是支持率。
                        Some(i) if all[i].name.is_empty() => all[i].name = name,
                        Some(_) => return None,
                        None => {
                            last = Some(all.len());
                            all.push(Node {
                                name,
                                parent: up,
                                leaf: true,
                                long: None,
                            });
                        }
                    }
                }
            }
        }
    }
}

/// 每棵树的名字和内容。
fn read(b: &[u8]) -> Option<Vec<(String, Tree)>> {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let mut r = Reader { b, at: 0 };
    let mut out = Vec::new();
    if !b.get(..6)?.eq_ignore_ascii_case(b"#NEXUS") {
        while r.next().is_some() && out.len() < TREES {
            out.push((String::new(), r.tree()?));
        }
        return (!out.is_empty()).then_some(out);
    }
    r.at = 6;
    let mut names: HashMap<String, String> = HashMap::new();
    let mut inside = false;
    // 一条命令到分号为止。
    while r.next().is_some() && out.len() < TREES {
        let word = r.word().to_ascii_lowercase();
        match &*word {
            "begin" => inside = r.word().eq_ignore_ascii_case("trees"),
            "translate" if inside => loop {
                let key = r.word();
                let own = r.word();
                names.insert(key, own);
                match r.next() {
                    Some(b',') => r.at += 1,
                    _ => break,
                }
            },
            "tree" | "utree" if inside => {
                if r.next() == Some(b'*') {
                    r.at += 1;
                }
                let name = r.word().trim_start_matches('*').to_owned();
                if r.next() == Some(b'=') {
                    r.at += 1;
                    let mut own = r.tree()?;
                    for n in own.iter_mut().filter(|n| n.leaf) {
                        if let Some(v) = names.get(&n.name) {
                            n.name.clone_from(v);
                        }
                    }
                    out.push((name, own));
                    continue;
                }
            }
            _ => {}
        }
        // 剩下的跳过；引号里的分号不算。
        while let Some(c) = r.next() {
            match c {
                b';' => {
                    r.at += 1;
                    break;
                }
                b'\'' => {
                    r.word();
                }
                _ => r.at += 1,
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

const LINES: u32 = 0;
const LEAVES: u32 = 1;
const FORKS: u32 = 2;
const RULER: u32 = 3;

fn draw(name: String, all: &Tree) -> Sheet {
    let n = all.len();
    // 每个离根多远；没写枝长的，一级算一。
    let measured = all.iter().any(|n| n.long.is_some_and(|v| v > 0.0));
    let mut x = vec![0.0f64; n];
    let mut y = vec![0.0f64; n];
    let mut depth = vec![0u32; n];
    for i in 1..n {
        let up = all[i].parent;
        depth[i] = depth[up] + 1;
        x[i] = x[up] + all[i].long.unwrap_or(0.0).max(0.0);
    }
    let mut ends: Vec<Option<(f64, f64)>> = vec![None; n];
    let mut rows = 0.0;
    for i in (0..n).filter(|i| all[*i].leaf) {
        y[i] = rows;
        rows += ROW;
    }
    if !measured {
        // 叶子对齐：离叶子最远几级，就离右边多远。
        let mut high = vec![0u32; n];
        for i in (1..n).rev() {
            let up = all[i].parent;
            high[up] = high[up].max(high[i] + 1);
        }
        for i in 0..n {
            x[i] = f64::from(high[0] - high[i]);
        }
    }
    for i in (0..n).rev() {
        if let Some((a, b)) = ends[i] {
            y[i] = (a + b) / 2.0;
        }
        if i > 0 {
            let e = &mut ends[all[i].parent];
            *e = Some(e.map_or((y[i], y[i]), |(a, b)| (a.min(y[i]), b.max(y[i]))));
        }
    }
    let far = x.iter().copied().fold(0.0, f64::max);
    let scale = WIDE / if far > 0.0 { far } else { 1.0 };
    let mut ink = Ink::default();
    let mut right = WIDE;
    for i in 0..n {
        let at = (x[i] * scale, y[i]);
        if i > 0 {
            let from = x[all[i].parent] * scale;
            ink.line(LINES, Color::Foreground, &[(from, at.1), at]);
        }
        if let Some((a, b)) = ends[i].filter(|e| e.1 > e.0) {
            ink.line(LINES, Color::Foreground, &[(at.0, a), (at.0, b)]);
        }
        let own = &all[i];
        if own.leaf {
            ink.text(LEAVES, &own.name, (at.0 + 5.0, at.1), 11.0, HAlign::Left);
            right = right.max(at.0 + 5.0 + width(&own.name, 11.0));
        } else if !own.name.is_empty() {
            let at = (at.0 - 2.0, at.1 - 5.0);
            ink.text(FORKS, &own.name, at, 7.5, HAlign::Right);
        }
    }
    let mut bottom = rows;
    if measured {
        // 比例尺：五分之一上下的整数。
        let rough = far / 5.0;
        let ten = 10f64.powf(rough.log10().floor());
        let k = [5.0, 2.0, 1.0].into_iter().find(|k| k * ten <= rough);
        let step = k.unwrap_or(1.0) * ten;
        let (y, end) = (rows + 14.0, step * scale);
        ink.line(RULER, Color::Foreground, &[(0.0, y - 3.0), (0.0, y + 3.0)]);
        ink.line(RULER, Color::Foreground, &[(end, y - 3.0), (end, y + 3.0)]);
        ink.line(RULER, Color::Foreground, &[(0.0, y), (end, y)]);
        let said = format!("{}", (step * 1e12).round() / 1e12);
        ink.text(RULER, &said, (end / 2.0, y + 9.0), 9.0, HAlign::Center);
        bottom = y + 18.0;
    }
    let mut s = Sheet::new(name, SheetKind::Layout);
    s.items = ink.items;
    s.extents = Some(Rect::new(-24.0, -bottom - 12.0, right + 24.0, ROW + 8.0));
    s
}

/// 不是进化树的给 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let time = std::time::Instant::now();
    let all = read(source.bytes())?;
    let leaves = all[0].1.iter().filter(|n| n.leaf).count();
    let about = Facts {
        title: t!("进化树").to_owned(),
        rows: vec![(t!("末端节点").to_owned(), grouped(leaves as u64))],
    };
    facts::put(source, about);
    if all.len() == TREES {
        remarks::put(source, vec![tf!("仅显示前 {n} 棵进化树", n = TREES)]);
    }
    let names = [t!("分支"), t!("名称"), t!("标注"), t!("比例尺")];
    let several = all.len() > 1;
    let named = |i: usize, name: String| match name.is_empty() {
        true if several => (i + 1).to_string(),
        true => t!("进化树").to_owned(),
        false => name,
    };
    let sheets: Vec<Sheet> = (all.into_iter().enumerate())
        .map(|(i, (name, tree))| draw(named(i, name), &tree))
        .collect();
    let mut count = [0u64; 4];
    for i in sheets.iter().flat_map(|s| &s.items) {
        count[i.layer as usize] += 1;
    }
    let layers = names.into_iter().zip(count).map(|(name, items)| Layer {
        name: name.to_owned(),
        generated: None,
        color: Color::Foreground,
        linetype: None,
        lineweight: screen_weight(1.0),
        on: true,
        frozen: false,
        plot: true,
        items,
    });
    let scene = VectorScene {
        format: "Newick".to_owned(),
        layers: layers.collect(),
        fonts: vec![FontSpec::default()],
        sheets,
        ..VectorScene::default()
    };
    Some(specular_decode::drawing_session(
        Arc::clone(source),
        scene,
        Format::Graph,
        time.elapsed().as_secs_f64() * 1e3,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_decode::drawing::specular_vector::Shape;

    #[test]
    fn trees_are_read() {
        let all =
            read(b"((A:0.1,'B''s one':0.2)95:0.3,C_x[note [x]]:1e-1,(,D):2);\n(a,(b,c));").unwrap();
        assert_eq!(all.len(), 2);
        let names: Vec<&str> = all[0].1.iter().map(|n| &*n.name).collect();
        assert_eq!(names, ["", "95", "A", "B's one", "C x", "", "", "D"]);
        assert_eq!(all[0].1[1].long, Some(0.3));
        assert_eq!(all[0].1[4].long, Some(0.1));
        assert_eq!(all[0].1[7].parent, 5);
        let nexus = b"#NEXUS\n[x;y]\nbegin taxa; dimensions ntax=2; title 'a;b'; end;\nBegin trees;\n translate 1 Homo_sapiens, 2 'Pan t.';\n tree * one = [&R] (1:1,2:2);\nend;";
        let all = read(nexus).unwrap();
        assert_eq!(all[0].0, "one");
        assert_eq!(all[0].1[1].name, "Homo sapiens");
        assert_eq!(all[0].1[2].name, "Pan t.");
        for bad in [
            &b"plain text here"[..],
            b"(a,b",
            b"(a b)",
            b"#NEXUS begin data; end;",
            b"(a,b));",
        ] {
            assert!(read(bad).is_none(), "{:?}", String::from_utf8_lossy(bad));
        }
        // 套得再深也不会撑破。
        let deep = [vec![b'('; 100_000], b"a,b".to_vec(), vec![b')'; 100_000]].concat();
        assert_eq!(read(&deep).unwrap()[0].1.len(), 100_002);
    }

    #[test]
    fn trees_are_drawn() {
        let all = read(b"((A:1,B:1)x:1,C:4);").unwrap();
        let s = draw("t".to_owned(), &all[0].1);
        let says = |w: &str| {
            let mut at = s.items.iter().filter_map(|i| match &i.shape {
                Shape::Text(t) if t.plain() == w => Some(t.transform.translation()),
                _ => None,
            });
            at.next().unwrap()
        };
        // 四份画满，C 在最右边，A 在一半。
        assert_eq!((says("C").x, says("A").x), (WIDE + 5.0, WIDE / 2.0 + 5.0));
        assert_eq!(says("B").y, -ROW);
        assert_eq!(says("0.5").x, WIDE / 16.0);
        // 没写枝长的，叶子对齐。
        let all = read(b"((A,B),C);").unwrap();
        let s = draw("t".to_owned(), &all[0].1);
        let at = s.items.iter().filter_map(|i| match &i.shape {
            Shape::Text(t) => Some(t.transform.translation().x),
            _ => None,
        });
        assert_eq!(at.collect::<Vec<_>>(), [WIDE + 5.0; 3]);
        let source = Arc::new(Source::from_vec("a.nwk", b"(A,B);(C,D);".to_vec()));
        assert_eq!(open(&source).unwrap().unwrap().page_count(), 2);
    }
}
