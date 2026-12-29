//! 一张张“卡片”写成的计算输入文件：Abaqus 的 `.inp`，Nastran 的 `.bdf`、`.nas`。

use std::collections::HashMap;

use super::{DEEPEST, Model, Shape, Side, real};

/// Abaqus 的单元叫什么、几个节点。`T3D3`、`B32` 的两头是第一个和最后一个。
fn element(name: &str) -> Option<(Shape, usize)> {
    const FAMILIES: [(&str, u8); 27] = [
        ("DCOUP3D", 0),
        ("DC3D", 3),
        ("AC3D", 3),
        ("COH3D", 3),
        ("CCL", 3),
        ("C3D", 3),
        ("CSS", 3),
        ("SC", 3),
        ("CPEG", 2),
        ("CPS", 2),
        ("CPE", 2),
        ("CGAX", 2),
        ("CAX", 2),
        ("DC2D", 2),
        ("DCAX", 2),
        ("AC2D", 2),
        ("ACAX", 2),
        ("COH2D", 2),
        ("COHAX", 2),
        ("SFM3D", 2),
        ("M3D", 2),
        ("R3D", 2),
        ("DS", 2),
        ("T2D", 1),
        ("T3D", 1),
        ("R2D", 1),
        ("CONN3D", 1),
    ];
    let name = name.trim().to_ascii_uppercase();
    let digits = |s: &str| {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        s[..n].parse::<usize>().ok()
    };
    match name.as_str() {
        "STRI3" => return Some((Shape::Tri, 3)),
        "STRI65" => return Some((Shape::Tri, 6)),
        "RAX2" | "SAX1" | "SPRINGA" | "DASHPOTA" | "GAPUNI" => return Some((Shape::Line, 2)),
        "SAX2" => return Some((Shape::Line, 3)),
        "MASS" | "ROTARYI" | "SPRING1" | "HEATCAP" => return Some((Shape::Dot, 1)),
        _ => {}
    }
    // 梁、管子：第二个数字是几次的。
    for f in ["PIPE", "ELBOW", "B"] {
        if let Some(rest) = name.strip_prefix(f)
            && let Some(n) = digits(rest)
        {
            let nodes = if n % 10 == 2 { 3 } else { 2 };
            return Some((Shape::Line, nodes));
        }
    }
    let (rest, dim) = (FAMILIES.iter())
        .find_map(|(f, dim)| Some((name.strip_prefix(f)?, *dim)))
        .or_else(|| Some((name.strip_prefix('S')?, 2)))?;
    let n = digits(rest)?;
    Some((Shape::of(dim, n)?, n))
}

/// 一行里的字段。
fn fields(l: &str) -> impl Iterator<Item = &str> {
    l.split(',').map(str::trim)
}

/// 装配里的一件：先挪，再绕一条轴转。
#[derive(Default)]
struct Instance {
    part: String,
    name: String,
    shift: [f64; 3],
    turn: Option<([f64; 3], [f64; 3], f64)>,
}

impl Instance {
    fn put(&self, p: [f64; 3]) -> [f64; 3] {
        let p = [0, 1, 2].map(|k| p[k] + self.shift[k]);
        let Some((a, b, angle)) = self.turn else {
            return p;
        };
        let axis = [0, 1, 2].map(|k| b[k] - a[k]);
        let l = axis.iter().map(|v| v * v).sum::<f64>().sqrt();
        if l == 0.0 {
            return p;
        }
        let u = axis.map(|v| v / l);
        let v = [0, 1, 2].map(|k| p[k] - a[k]);
        let (s, c) = angle.to_radians().sin_cos();
        let dot: f64 = (0..3).map(|k| u[k] * v[k]).sum();
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        [0, 1, 2].map(|k| a[k] + v[k] * c + cross[k] * s + u[k] * dot * (1.0 - c))
    }
}

/// 一个部件：节点和单元，单元按 `ELSET` 分组。
#[derive(Default)]
struct Piece {
    nodes: Vec<(u64, [f64; 3])>,
    cells: Vec<(Shape, String, [u64; 8])>,
}

/// 正在读哪一段的数据。
enum Now {
    Nothing,
    Heading,
    Node { round: bool },
    Element(Shape, usize, String),
    Instance(u8),
}

struct Abaqus {
    pieces: HashMap<String, Piece>,
    order: Vec<String>,
    /// 正在写哪个部件；不分部件的写在没有名字的里。
    part: String,
    instances: Vec<Instance>,
    now: Now,
    /// 单元的节点写到一半，下一行接着写。
    half: Vec<u64>,
    model: Model,
}

pub fn abaqus(text: &str, side: &mut Side) -> Option<Model> {
    let mut a = Abaqus {
        pieces: HashMap::new(),
        order: Vec::new(),
        part: String::new(),
        instances: Vec::new(),
        now: Now::Nothing,
        half: Vec::new(),
        model: Model {
            from: "Abaqus",
            ..Model::default()
        },
    };
    a.lines(text, side, 0);
    let mut m = a.model;
    // 没有装配的，每个部件原样放一份；名字不一样长的编号错开。
    if a.instances.is_empty() {
        a.instances = (a.order.iter())
            .map(|n| Instance {
                part: n.clone(),
                name: n.clone(),
                ..Instance::default()
            })
            .collect();
    } else if a.pieces.contains_key("") {
        a.instances.push(Instance::default());
    }
    let several = a.instances.len() > 1;
    for i in &a.instances {
        let Some(p) = a.pieces.get(&i.part) else {
            continue;
        };
        m.ids.clear();
        for (id, at) in &p.nodes {
            m.node(*id, i.put(*at));
        }
        for (shape, set, at) in &p.cells {
            let name = match (several && !i.name.is_empty(), set.is_empty()) {
                (true, _) => &i.name,
                (_, false) => set,
                _ => "",
            };
            let g = m.group(name);
            m.cell(*shape, g, at);
        }
    }
    Some(m)
}

impl Abaqus {
    fn piece(&mut self) -> &mut Piece {
        if !self.pieces.contains_key(&self.part) {
            self.order.push(self.part.clone());
        }
        self.pieces.entry(self.part.clone()).or_default()
    }

    fn lines(&mut self, text: &str, side: &mut Side, depth: usize) {
        let mut all = text.lines().peekable();
        while let Some(l) = all.next() {
            let l = l.trim();
            if l.starts_with("**") || l.is_empty() {
                continue;
            }
            if !l.starts_with('*') {
                self.data(l);
                continue;
            }
            // 关键字行末尾是逗号的，下一行接着写。
            let mut whole = l.to_owned();
            while whole.ends_with(',')
                && let Some(more) = all.next_if(|n| !n.trim_start().starts_with('*'))
            {
                whole.push_str(more.trim());
            }
            self.keyword(&whole, side, depth);
        }
    }

    fn keyword(&mut self, l: &str, side: &mut Side, depth: usize) {
        let mut parts = fields(l);
        let word = parts.next().unwrap_or("")[1..]
            .trim_start()
            .to_ascii_uppercase();
        let given: Vec<(String, &str)> = parts
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap_or((p, ""));
                (k.trim().to_ascii_uppercase(), v.trim().trim_matches('"'))
            })
            .collect();
        let get = |k: &str| given.iter().find(|g| g.0 == k).map(|g| g.1);
        self.half.clear();
        self.now = Now::Nothing;
        match word.as_str() {
            "HEADING" => self.now = Now::Heading,
            "PART" => self.part = get("NAME").unwrap_or("").to_ascii_uppercase(),
            "END PART" => self.part.clear(),
            "NODE" => {
                let round = get("SYSTEM").is_some_and(|s| s.eq_ignore_ascii_case("c"));
                self.now = Now::Node { round };
            }
            "ELEMENT" => {
                let kind = get("TYPE").unwrap_or("");
                match element(kind) {
                    Some((shape, n)) => {
                        let set = get("ELSET").unwrap_or("").to_owned();
                        self.now = Now::Element(shape, n, set);
                    }
                    None => self.model.strange(kind),
                }
            }
            "INSTANCE" => {
                self.instances.push(Instance {
                    part: get("PART").unwrap_or("").to_ascii_uppercase(),
                    name: get("NAME").unwrap_or("").to_owned(),
                    ..Instance::default()
                });
                self.now = Now::Instance(0);
            }
            // 照规律生成的节点和单元。
            "NGEN" | "NFILL" | "ELGEN" | "NCOPY" | "ELCOPY" => {
                self.model.strange(&format!("*{word}"));
            }
            "INCLUDE" => {
                let name = get("INPUT").unwrap_or("").to_owned();
                match side.read(&name).filter(|_| depth < DEEPEST) {
                    Some(text) => self.lines(&text, side, depth + 1),
                    None => self.model.missing.push(name),
                }
            }
            _ => {}
        }
    }

    fn data(&mut self, l: &str) {
        match &mut self.now {
            Now::Nothing => {}
            Now::Heading => {
                self.model.title = l.to_owned();
                self.now = Now::Nothing;
            }
            Now::Node { round } => {
                let mut f = fields(l);
                let Some(id) = f.next().and_then(|v| v.parse().ok()) else {
                    return;
                };
                let mut at = [0.0; 3];
                for (slot, v) in at.iter_mut().zip(f) {
                    *slot = real(v).unwrap_or(0.0);
                }
                if *round {
                    let (s, c) = at[1].to_radians().sin_cos();
                    at = [at[0] * c, at[0] * s, at[2]];
                }
                self.piece().nodes.push((id, at));
            }
            Now::Element(shape, n, set) => {
                let (shape, n) = (*shape, *n);
                self.half
                    .extend(fields(l).filter_map(|v| v.parse::<u64>().ok()));
                if self.half.len() <= n {
                    return;
                }
                let own = &self.half[1..=n];
                let mut at = [0; 8];
                at.iter_mut().zip(own).for_each(|(a, b)| *a = *b);
                if shape == Shape::Line {
                    at[1] = own[n - 1];
                }
                let set = set.clone();
                self.half.clear();
                self.piece().cells.push((shape, set, at));
            }
            Now::Instance(line) => {
                let v: Vec<f64> = fields(l).map(|v| real(v).unwrap_or(0.0)).collect();
                let get = |i: usize| v.get(i).copied().unwrap_or(0.0);
                if let Some(i) = self.instances.last_mut() {
                    match line {
                        0 => i.shift = [get(0), get(1), get(2)],
                        1 => {
                            let (a, b) = ([get(0), get(1), get(2)], [get(3), get(4), get(5)]);
                            i.turn = Some((a, b, get(6)));
                        }
                        _ => {}
                    }
                }
                *line = line.saturating_add(1);
            }
        }
    }
}

/// Nastran 的一张卡片拆成字段；第一个是名字。三种写法：逗号分开的，每格 8 个字的，名字带 `*`
/// 每格 16 个字的。
fn card(l: &str) -> (Vec<String>, bool) {
    let l = l.trim_end();
    let first: String = l.chars().take(8).collect();
    let wide = first.contains('*');
    if l.contains(',') {
        let mut own: Vec<String> = l.split(',').map(|f| f.trim().to_owned()).collect();
        // 末尾第十格是接着写的记号。
        own.truncate(if wide { 5 } else { 9 });
        return (own, wide);
    }
    // 制表符跳到下一格。
    let mut flat = String::with_capacity(l.len());
    for c in l.chars() {
        match c {
            '\t' => {
                let n = flat.chars().count();
                flat.extend(std::iter::repeat_n(' ', 8 - n % 8));
            }
            _ => flat.push(c),
        }
    }
    let c: Vec<char> = flat.chars().collect();
    let part = |a: usize, b: usize| {
        let own = c.get(a.min(c.len())..b.min(c.len())).unwrap_or(&[]);
        own.iter().collect::<String>().trim().to_owned()
    };
    let mut own = vec![part(0, 8)];
    let (step, n) = if wide { (16, 4) } else { (8, 8) };
    own.extend((0..n).map(|i| part(8 + i * step, 8 + (i + 1) * step)));
    (own, wide)
}

/// 坐标系：原点、三条轴，和种类（`R`、`C`、`S`）。
#[derive(Clone, Copy)]
struct System {
    from: [f64; 3],
    axes: [[f64; 3]; 3],
    kind: char,
}

impl System {
    fn put(&self, p: [f64; 3]) -> [f64; 3] {
        let p = match self.kind {
            'C' => {
                let (s, c) = p[1].to_radians().sin_cos();
                [p[0] * c, p[0] * s, p[2]]
            }
            'S' => {
                let (st, ct) = p[1].to_radians().sin_cos();
                let (sp, cp) = p[2].to_radians().sin_cos();
                [p[0] * st * cp, p[0] * st * sp, p[0] * ct]
            }
            _ => p,
        };
        [0, 1, 2].map(|k| self.from[k] + (0..3).map(|a| p[a] * self.axes[a][k]).sum::<f64>())
    }

    /// 从原点、z 轴上一点、xz 平面里一点。
    fn new(kind: char, a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> System {
        let unit = |v: [f64; 3]| {
            let l = v.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-300);
            v.map(|v| v / l)
        };
        let less = |p: [f64; 3]| [0, 1, 2].map(|k| p[k] - a[k]);
        let cross = |u: [f64; 3], v: [f64; 3]| {
            [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ]
        };
        let z = unit(less(b));
        let y = unit(cross(z, less(c)));
        System {
            from: a,
            axes: [cross(y, z), y, z],
            kind,
        }
    }
}

/// 单元卡片：形状、从第几格起写节点。
fn solid(name: &str) -> Option<(Shape, usize)> {
    Some(match name {
        "CTRIA3" | "CTRIAR" | "CTRIA6" | "CPLSTN3" | "CPLSTS3" => (Shape::Tri, 3),
        "CTRIAX6" | "CTRIAX" => (Shape::Tri, 3),
        "CQUAD4" | "CQUADR" | "CQUAD8" | "CQUAD" | "CSHEAR" | "CPLSTN4" | "CPLSTS4" => {
            (Shape::Quad, 3)
        }
        "CTETRA" => (Shape::Tet, 3),
        "CPYRAM" => (Shape::Pyramid, 3),
        "CPENTA" => (Shape::Wedge, 3),
        "CHEXA" => (Shape::Hex, 3),
        "CROD" | "CTUBE" | "CBAR" | "CBEAM" | "CBEND" | "CBUSH" => (Shape::Line, 3),
        "CONROD" => (Shape::Line, 2),
        _ => return None,
    })
}

#[derive(Default)]
struct Bulk {
    cards: Vec<Vec<String>>,
    /// 第几号属性叫什么（HyperMesh、ANSA 写在注释里）。
    names: HashMap<u64, String>,
    title: String,
}

impl Bulk {
    fn lines(&mut self, text: &str, side: &mut Side, m: &mut Model, depth: usize) {
        for l in text.lines() {
            if let Some(note) = l.trim_start().strip_prefix('$') {
                self.note(note);
                continue;
            }
            let l = l.split('$').next().unwrap_or("");
            if l.trim().is_empty() {
                continue;
            }
            let upper = l.trim().to_ascii_uppercase();
            if upper.starts_with("INCLUDE") {
                let name = l.trim()[7..].trim();
                match side.read(name).filter(|_| depth < DEEPEST) {
                    Some(text) => self.lines(&text, side, m, depth + 1),
                    None => m.missing.push(name.trim_matches(['"', '\'']).to_owned()),
                }
                continue;
            }
            if upper.starts_with("ENDDATA") {
                break;
            }
            if let Some(t) = upper.strip_prefix("TITLE") {
                let own = &l.trim()[upper.len() - t.len()..];
                self.title = own.trim_start_matches(['=', ' ']).to_owned();
                continue;
            }
            let (own, _) = card(l);
            // 名字空着，或者是 `+…`、`*…`：接着上一张。
            if own[0].is_empty() || own[0].starts_with(['+', '*']) {
                if let Some(last) = self.cards.last_mut()
                    && last.len() < 40
                {
                    last.extend(own.into_iter().skip(1));
                }
                continue;
            }
            let mut own = own;
            own[0] = own[0].trim_end_matches('*').trim().to_ascii_uppercase();
            let known = solid(&own[0]).is_some()
                || matches!(
                    own[0].as_str(),
                    "GRID" | "GRDSET" | "CORD2R" | "CORD2C" | "CORD2S"
                )
                || own[0].starts_with("CORD1");
            // 别的卡片也得占个位置，不然接着写的会接到前一张上；只留最近的一张。
            if self.cards.last().is_some_and(|c| c[0].is_empty()) {
                self.cards.pop();
            }
            self.cards
                .push(if known { own } else { vec![String::new()] });
        }
    }

    fn note(&mut self, l: &str) {
        let upper = l.to_ascii_uppercase();
        if let Some(rest) = upper.strip_prefix("HMNAME PROP") {
            // `$HMNAME PROP                   1"名字" 4`
            let own = &l[l.len() - rest.len()..];
            let mut w = own.split('"');
            if let (Some(Ok(id)), Some(name)) = (w.next().map(|i| i.trim().parse()), w.next()) {
                self.names.insert(id, name.to_owned());
            }
        } else if upper.starts_with("ANSA_NAME_COMMENT;") || upper.starts_with("ANSA_NAME;") {
            // `$ANSA_NAME_COMMENT;2;PSHELL;名字;…`
            let mut w = l.split(';').skip(1);
            if let (Some(Ok(id)), Some(kind), Some(name)) =
                (w.next().map(str::parse), w.next(), w.next())
                && kind.starts_with('P')
            {
                self.names.insert(id, name.to_owned());
            }
        }
    }
}

pub fn nastran(text: &str, side: &mut Side) -> Option<Model> {
    let mut m = Model {
        from: "Nastran",
        ..Model::default()
    };
    let mut b = Bulk::default();
    b.lines(text, side, &mut m, 0);
    m.title = std::mem::take(&mut b.title);
    let whole = |c: &[String], i: usize| c.get(i).and_then(|v| v.parse::<u64>().ok());
    let num = |c: &[String], i: usize| c.get(i).and_then(|v| real(v)).unwrap_or(0.0);
    // 坐标系可以叠在别的坐标系上：一遍遍放，直到放不动。
    let mut systems: HashMap<u64, System> = HashMap::new();
    let home = System {
        from: [0.0; 3],
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        kind: 'R',
    };
    systems.insert(0, home);
    let mut left: Vec<&Vec<String>> = (b.cards.iter())
        .filter(|c| c[0].starts_with("CORD2"))
        .collect();
    loop {
        let before = left.len();
        left.retain(|c| {
            let Some(base) = systems.get(&whole(c, 2).unwrap_or(0)).copied() else {
                return true;
            };
            let at = |i: usize| base.put([num(c, i), num(c, i + 1), num(c, i + 2)]);
            let kind = c[0].chars().last().unwrap_or('R');
            let own = System::new(kind, at(3), at(6), at(9));
            systems.insert(whole(c, 1).unwrap_or(0), own);
            false
        });
        if left.len() == before {
            break;
        }
    }
    let usual = (b.cards.iter())
        .find(|c| c[0] == "GRDSET")
        .and_then(|c| whole(c, 2));
    for c in b.cards.iter().filter(|c| c[0] == "GRID") {
        let Some(id) = whole(c, 1) else { continue };
        let own = whole(c, 2).or(usual).unwrap_or(0);
        let p = [num(c, 3), num(c, 4), num(c, 5)];
        let at = match systems.get(&own) {
            Some(s) => s.put(p),
            None => {
                m.strange("CORD1");
                p
            }
        };
        m.node(id, at);
    }
    for c in &b.cards {
        let Some((shape, from)) = solid(&c[0]) else {
            continue;
        };
        let at: Vec<u64> = (0..shape.corners())
            .filter_map(|i| whole(c, from + i))
            .collect();
        let part = if from == 3 {
            whole(c, 2).or(whole(c, 1)).unwrap_or(0)
        } else {
            0
        };
        let name = b
            .names
            .get(&part)
            .cloned()
            .unwrap_or_else(|| format!("PID {part}"));
        let g = m.group(&name);
        // 弹簧可以只接一个节点。
        if c[0] == "CBUSH" && at.len() == 1 {
            continue;
        }
        m.cell(shape, g, &at);
    }
    Some(m)
}
